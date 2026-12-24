#![no_std]
#![forbid(unsafe_code)]
//! The side of Files in the protocol of the confined BYUF project service.
//! No cryptography, keys, allocation or volume access. When the service has
//! ended or was never there, every call returns `Gone` and nothing else in the
//! calling program is affected.
pub mod wire;

use nieuw_os_sdk_runtime::{
    wait_storage, Outgoing, ReceiveEndpoint, SendEndpoint, Transport, MAX_PAYLOAD,
    STORAGE_REPLY_TICKS,
};
use wire::{ask, op, part, Header, Listed, Status, DATA, HEADER, TAG};

/// Longest object name in the volume.
pub const NAME: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The service refused, for this reason. `Uncertain` also when the reply
    /// to a change is missing: it may or may not have been stored.
    Refused(Status),
    /// There is no service that answers. Projects are not available.
    Gone,
    /// The caller's buffer is too small for this part.
    TooLarge,
}
pub type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub object: u64,
    pub revision: u64,
    /// One of `wire::state`. Only an open project was authenticated.
    pub state: u8,
    /// Content revision, and the older ones that can be restored.
    pub version: u64,
    pub listed: Listed,
    pub stored: u32,
    name: [u8; NAME],
    name_length: usize,
}
impl Entry {
    /// Authenticated. Empty for a damaged project.
    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_length]
    }
}

pub struct Client<T> {
    transport: T,
    service: u64,
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    budget: usize,
    request: u32,
    gone: bool,
    /// Object, handle and revision of the open project.
    open: Option<(u64, u64, u64)>,
    saving: Option<Saving>,
}

/// The service stores a project with several requests to the volume.
const SAVE_TICKS: u64 = 2 * STORAGE_REPLY_TICKS;
/// The save that was sent.
struct Saving {
    object: u64,
    h: Header,
    /// The time is over at this tick, or, without a clock, after `polls` more looks.
    deadline: Option<u64>,
    polls: usize,
}

impl<T: Transport> Client<T> {
    /// Whether the service ended or was never there.
    pub fn is_gone(&self) -> bool {
        self.gone
    }

    /// `service` is the process that init names. `budget` bounds the polls for
    /// one request; it must cover the save of the largest project.
    pub fn new(
        transport: T,
        service: u64,
        send: SendEndpoint,
        receive: ReceiveEndpoint,
        budget: usize,
    ) -> Self {
        Self {
            transport,
            service,
            send,
            receive,
            budget,
            request: 0,
            gone: service == 0,
            open: None,
            saving: None,
        }
    }
    /// Object and revision. The revision is 0 until the first save.
    pub fn open_project(&self) -> Option<(u64, u64)> {
        self.open.map(|(object, _, revision)| (object, revision))
    }
    /// `None` for a place that is free.
    pub fn list(&mut self, object: u64) -> Result<Option<Entry>> {
        let mut data = [0; DATA];
        let (r, n) = self.exchange(at(op::LIST, object, 0), &[], &mut data)?;
        if r.part == wire::state::FREE {
            return Ok(None);
        }
        let (listed, found) = Listed::decode(&data[..n]).ok_or_else(|| self.broken())?;
        let mut name = [0; NAME];
        name.get_mut(..found.len())
            .ok_or_else(|| self.broken())?
            .copy_from_slice(found);
        Ok(Some(Entry {
            object,
            revision: r.revision,
            state: r.part,
            version: r.version,
            listed,
            stored: r.total,
            name,
            name_length: found.len(),
        }))
    }
    pub fn open(&mut self, object: u64) -> Result<u64> {
        self.start(at(op::OPEN, object, 0), &[])
    }
    /// Nothing is stored until the first save.
    pub fn create(&mut self, object: u64, title: &str) -> Result<u64> {
        self.start(at(op::NEW, object, 0), title.as_bytes())
    }
    /// Out of the trash, and open.
    pub fn untrash(&mut self, object: u64, revision: u64) -> Result<u64> {
        self.start(at(op::UNTRASH, object, revision), &[])
    }
    /// Replace the unreadable current version. The user must have allowed
    /// exactly this, see `ask_recover`.
    pub fn recover(&mut self, object: u64, revision: u64, version: u64) -> Result<u64> {
        let h = Header {
            version,
            ..at(op::RECOVER, object, revision)
        };
        self.start(h, &[])
    }
    /// Make an older version of the open project the current one. The user
    /// must have allowed exactly this, see `ask`.
    pub fn restore(&mut self, version: u64) -> Result<u64> {
        let (object, h) = self.current(op::RESTORE)?;
        let (r, _) = self.exchange(Header { version, ..h }, &[], &mut [])?;
        Ok(self.follow(object, &r))
    }
    /// Have the trusted shell ask the user about the open project. `kind` is
    /// `ask::RESTORE` with a version, or `ask::EXPORT` with 0. Returns the
    /// number for `asked` without waiting for the user.
    pub fn ask(&mut self, kind: u8, version: u64) -> Result<u32> {
        let (_, h) = self.current(op::ASK)?;
        self.question(Header { version, ..h }, kind)
    }
    /// The same for a project that cannot be opened.
    pub fn ask_recover(&mut self, object: u64, revision: u64, version: u64) -> Result<u32> {
        let h = at(op::ASK, object, revision);
        self.question(Header { version, ..h }, ask::RECOVER)
    }
    fn question(&mut self, h: Header, part: u8) -> Result<u32> {
        let (r, _) = self.exchange(Header { part, ..h }, &[], &mut [])?;
        Ok(r.total)
    }
    /// One of `wire::outcome`. An allowed export is reported once.
    pub fn asked(&mut self, number: u32) -> Result<u8> {
        let h = Header {
            total: number,
            ..at(op::ASKED, 0, 0)
        };
        Ok(self.exchange(h, &[], &mut [])?.0.part)
    }
    pub fn trash(&mut self, object: u64, revision: u64) -> Result<u64> {
        self.change(op::TRASH, object, revision)
    }
    /// The encrypted bytes stay on the disk until the space is used again.
    pub fn purge(&mut self, object: u64, revision: u64) -> Result<u64> {
        self.change(op::PURGE, object, revision)
    }
    /// Read `part` of the open project into `out` and return its length.
    pub fn read(&mut self, part: u8, out: &mut [u8]) -> Result<usize> {
        self.read_version(0, part, out)
    }
    /// The same for an older `version` of the open project. 0 is the current one.
    pub fn read_version(&mut self, version: u64, part: u8, out: &mut [u8]) -> Result<usize> {
        let (_, h) = self.current(op::READ)?;
        let mut length = 0;
        loop {
            let h = Header {
                part,
                version,
                offset: length as u32,
                ..h
            };
            let mut data = [0; DATA];
            let (r, n) = self.exchange(h, &[], &mut data)?;
            let total = r.total as usize;
            if total > out.len() {
                return Err(Error::TooLarge);
            }
            // Progress on every frame and never past the announced length.
            let left = total.checked_sub(length);
            if left.is_none_or(|left| n > left || (n == 0 && left != 0)) {
                return Err(self.broken());
            }
            out[length..length + n].copy_from_slice(&data[..n]);
            length += n;
            if length == total {
                return Ok(length);
            }
        }
    }
    /// Send the piece of `part` that starts at `offset` and return where the
    /// next one starts. The part is complete at the end of `bytes`.
    pub fn put(&mut self, part: u8, bytes: &[u8], offset: usize) -> Result<usize> {
        let (_, h) = self.current(op::PUT)?;
        let end = bytes.len().min(offset.saturating_add(DATA));
        let h = Header {
            part,
            total: u32::try_from(bytes.len()).map_err(|_| Error::TooLarge)?,
            offset: offset as u32,
            ..h
        };
        let piece = bytes.get(offset..end).ok_or(Error::TooLarge)?;
        self.exchange(h, piece, &mut [])?;
        Ok(end)
    }
    /// Ask the service to store the complete parts, without waiting for it. An
    /// image that is already in the project stays when none was sent. The
    /// caller keeps its text until `committed` gives a revision. An empty
    /// `title` keeps the name. When no part was sent, only the name changes.
    pub fn commit(&mut self, title: &str) -> Result<()> {
        let (object, mut h) = self.current(op::SAVE)?;
        self.post(&mut h, title.as_bytes())?;
        let Ok(deadline) = self.transport.reply_deadline(SAVE_TICKS) else {
            return Err(self.lost(h.op));
        };
        self.saving = Some(Saving {
            object,
            h,
            deadline,
            polls: self.budget,
        });
        Ok(())
    }
    /// The new revision, or `None` while the service is still busy.
    pub fn committed(&mut self) -> Result<Option<u64>> {
        let mut saving = self.saving.take().ok_or(Error::Refused(Status::Stale))?;
        if let Some(reply) = self.answer(&saving.h, &mut []) {
            return reply.map(|(r, _)| Some(self.follow(saving.object, &r)));
        }
        let over = match saving.deadline {
            None => saving.polls == 0,
            // The deadline of a wait of no time is now.
            Some(at) => !matches!(self.transport.reply_deadline(0), Ok(Some(now)) if now < at),
        };
        if over || self.transport.yield_now().is_err() {
            return Err(self.lost(saving.h.op));
        }
        saving.polls = saving.polls.saturating_sub(1);
        self.saving = Some(saving);
        Ok(None)
    }
    /// All steps of a save at once.
    pub fn save(&mut self, markdown: &str, png: Option<&[u8]>) -> Result<u64> {
        for (part, bytes) in [
            (part::MARKDOWN, Some(markdown.as_bytes())),
            (part::PNG, png),
        ] {
            let Some(bytes) = bytes else { continue };
            let mut offset = self.put(part, bytes, 0)?;
            while offset < bytes.len() {
                offset = self.put(part, bytes, offset)?;
            }
        }
        self.commit("")?;
        self.finish()
    }
    /// Only change the name of the open project.
    pub fn rename(&mut self, title: &str) -> Result<u64> {
        self.commit(title)?;
        self.finish()
    }
    fn finish(&mut self) -> Result<u64> {
        loop {
            if let Some(revision) = self.committed()? {
                return Ok(revision);
            }
        }
    }
    /// `true` when the stored text of this project contains `query`, compared in
    /// lower case.
    pub fn search(&mut self, object: u64, query: &[u8]) -> Result<bool> {
        let h = at(op::SEARCH, object, 0);
        Ok(self.exchange(h, query, &mut [])?.0.total == 1)
    }
    /// Close without saving. Closed for the caller, whatever the service says.
    pub fn close(&mut self) {
        if let Ok((_, h)) = self.current(op::CLOSE) {
            let _ = self.exchange(h, &[], &mut []);
        }
        self.open = None;
    }

    fn start(&mut self, h: Header, data: &[u8]) -> Result<u64> {
        let (r, _) = self.exchange(h, data, &mut [])?;
        Ok(self.follow(h.object, &r))
    }
    fn change(&mut self, op: u8, object: u64, revision: u64) -> Result<u64> {
        Ok(self
            .exchange(at(op, object, revision), &[], &mut [])?
            .0
            .revision)
    }
    fn follow(&mut self, object: u64, r: &Header) -> u64 {
        self.open = Some((object, r.handle, r.revision));
        r.revision
    }
    fn current(&self, op: u8) -> Result<(u64, Header)> {
        let (object, handle, revision) = self.open.ok_or(Error::Refused(Status::Stale))?;
        let h = Header {
            handle,
            ..at(op, 0, revision)
        };
        Ok((object, h))
    }
    fn broken(&mut self) -> Error {
        self.gone = true;
        self.open = None;
        Error::Gone
    }
    /// The reply to `op` is missing or malformed. That ends the use of the
    /// service, and a change may or may not have been stored.
    #[inline(never)]
    fn lost(&mut self, op: u8) -> Error {
        let gone = self.broken();
        match op {
            op::SAVE | op::RESTORE | op::RECOVER | op::TRASH..=op::UNTRASH => {
                Error::Refused(Status::Uncertain)
            }
            _ => gone,
        }
    }
    /// Send one request. Never repeats one that was sent.
    fn post(&mut self, h: &mut Header, data: &[u8]) -> Result<()> {
        if self.gone {
            return Err(Error::Gone);
        }
        if self.saving.is_some() {
            return Err(Error::Refused(Status::Busy));
        }
        self.request = self.request.wrapping_add(1);
        h.request = self.request;
        let mut frame = [0; MAX_PAYLOAD];
        let end = HEADER + data.len();
        frame[..HEADER].copy_from_slice(&h.encode());
        frame
            .get_mut(HEADER..end)
            .ok_or(Error::TooLarge)?
            .copy_from_slice(data);
        let message = Outgoing::new(TAG, &frame[..end]).map_err(|_| Error::TooLarge)?;
        let mut polls = self.budget;
        while let Err(e) = self.transport.send(self.send, &message) {
            if !e.is_again() || self.transport.yield_now().is_err() {
                return Err(self.broken());
            }
            polls = match polls.checked_sub(1) {
                Some(left) => left,
                // Nothing was sent, so a later attempt is safe.
                None => return Err(Error::Refused(Status::Busy)),
            };
        }
        Ok(())
    }
    /// Look once for the reply to `h`.
    fn answer(&mut self, h: &Header, out: &mut [u8]) -> Option<Result<(Header, usize)>> {
        let reply = match self.transport.receive(self.receive) {
            Ok(reply) => reply,
            Err(e) if e.is_again() => return None,
            Err(_) => return Some(Err(self.lost(h.op))),
        };
        for cap in (0..reply.cap_count()).filter_map(|i| reply.cap(i)) {
            let _ = self.transport.close(cap.handle);
        }
        // Files gets the replies of the volume service on the same endpoint.
        // One that arrives late is not ours and says nothing about ours.
        if reply.sender() != self.service {
            return None;
        }
        let valid = Header::decode(reply.payload()).filter(|(r, body)| {
            reply.tag() == TAG
                && reply.cap_count() == 0
                && (r.op, r.request) == (h.op, h.request)
                && (r.status != Status::Ok as u8 || body.len() <= out.len())
        });
        let checked = valid.and_then(|(r, body)| Some((Status::from_code(r.status)?, r, body)));
        Some(match checked {
            Some((Status::Ok, r, body)) => {
                out[..body.len()].copy_from_slice(body);
                Ok((r, body.len()))
            }
            Some((status, ..)) => Err(Error::Refused(status)),
            None => Err(self.lost(h.op)),
        })
    }
    fn exchange(&mut self, mut h: Header, data: &[u8], out: &mut [u8]) -> Result<(Header, usize)> {
        self.post(&mut h, data)?;
        let Ok(deadline) = self.transport.reply_deadline(STORAGE_REPLY_TICKS) else {
            return Err(self.lost(h.op));
        };
        // The answer to CLOSE is not used.
        let changes = !matches!(h.op, op::LIST | op::READ | op::SEARCH | op::CLOSE);
        for _ in 0..self.budget {
            if let Some(reply) = self.answer(&h, out) {
                return reply;
            }
            if !matches!(
                wait_storage(&mut self.transport, self.receive, deadline, changes),
                Ok(true)
            ) {
                break;
            }
        }
        Err(self.lost(h.op))
    }
}
fn at(op: u8, object: u64, revision: u64) -> Header {
    Header {
        op,
        object,
        revision,
        ..Header::default()
    }
}

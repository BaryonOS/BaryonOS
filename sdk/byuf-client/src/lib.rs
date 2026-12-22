#![no_std]
#![forbid(unsafe_code)]
//! The side of Files in the protocol of the confined BYUF project service.
//! No cryptography, keys, allocation or volume access. When the service has
//! ended or was never there, every call returns `Gone` and nothing else in the
//! calling program is affected.
pub mod wire;

use nieuw_os_sdk_runtime::{Outgoing, ReceiveEndpoint, SendEndpoint, Transport, MAX_PAYLOAD};
use wire::{op, part, Header, Listed, Status, DATA, HEADER, TAG};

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
    /// Not authenticated, unless the project is open.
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
}

impl<T: Transport> Client<T> {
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
    /// Replace the unreadable current version. The user must have confirmed
    /// exactly these three numbers in the shell, directly before this call.
    pub fn recover(&mut self, object: u64, revision: u64, version: u64) -> Result<u64> {
        let h = Header {
            version,
            ..at(op::RECOVER, object, revision)
        };
        self.start(h, &[])
    }
    /// Make an older version of the open project the current one. Needs the
    /// same confirmation as `recover`.
    pub fn restore(&mut self, version: u64) -> Result<u64> {
        let (object, h) = self.current(op::RESTORE)?;
        let (r, _) = self.exchange(Header { version, ..h }, &[], &mut [])?;
        Ok(self.follow(object, &r))
    }
    pub fn rename(&mut self, object: u64, revision: u64, title: &str) -> Result<u64> {
        self.change(op::RENAME, object, revision, title.as_bytes())
    }
    pub fn trash(&mut self, object: u64, revision: u64) -> Result<u64> {
        self.change(op::TRASH, object, revision, &[])
    }
    /// The encrypted bytes stay on the disk until the space is used again.
    pub fn purge(&mut self, object: u64, revision: u64) -> Result<u64> {
        self.change(op::PURGE, object, revision, &[])
    }
    /// Read `part` of the open project into `out` and return its length.
    pub fn read(&mut self, part: u8, out: &mut [u8]) -> Result<usize> {
        let (_, h) = self.current(op::READ)?;
        let mut length = 0;
        loop {
            let h = Header {
                part,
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
    /// Store the text, and the image when there is a new one. An image that is
    /// already in the project stays. The caller keeps its text until `Ok`.
    pub fn save(&mut self, markdown: &str, png: Option<&[u8]>) -> Result<u64> {
        let (object, save) = self.current(op::SAVE)?;
        for (part, bytes) in [
            (part::MARKDOWN, Some(markdown.as_bytes())),
            (part::PNG, png),
        ] {
            let Some(bytes) = bytes else { continue };
            let mut offset = 0;
            loop {
                let end = bytes.len().min(offset + DATA);
                let h = Header {
                    op: op::PUT,
                    part,
                    total: u32::try_from(bytes.len()).map_err(|_| Error::TooLarge)?,
                    offset: offset as u32,
                    ..save
                };
                self.exchange(h, &bytes[offset..end], &mut [])?;
                offset = end;
                if offset == bytes.len() {
                    break;
                }
            }
        }
        let (r, _) = self.exchange(save, &[], &mut [])?;
        Ok(self.follow(object, &r))
    }
    /// `true` when the open, stored project contains this one word.
    pub fn search(&mut self, word: &str) -> Result<bool> {
        let (_, h) = self.current(op::SEARCH)?;
        Ok(self.exchange(h, word.as_bytes(), &mut [])?.0.total == 1)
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
    fn change(&mut self, op: u8, object: u64, revision: u64, data: &[u8]) -> Result<u64> {
        Ok(self
            .exchange(at(op, object, revision), data, &mut [])?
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
    /// One request and its reply. Never repeats a request. A missing or
    /// malformed reply ends the use of the service.
    fn exchange(&mut self, mut h: Header, data: &[u8], out: &mut [u8]) -> Result<(Header, usize)> {
        if self.gone {
            return Err(Error::Gone);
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
        for _ in 0..self.budget {
            let reply = match self.transport.receive(self.receive) {
                Ok(reply) => reply,
                Err(e) if e.is_again() && self.transport.yield_now().is_ok() => continue,
                Err(_) => break,
            };
            for cap in (0..reply.cap_count()).filter_map(|i| reply.cap(i)) {
                let _ = self.transport.close(cap.handle);
            }
            // Files gets the replies of the volume service on the same endpoint.
            // One that arrives late is not ours and says nothing about ours.
            if reply.sender() != self.service {
                continue;
            }
            if reply.tag() != TAG || reply.cap_count() != 0 {
                break;
            }
            let Some((r, body)) = Header::decode(reply.payload()) else {
                break;
            };
            if (r.op, r.request) != (h.op, h.request) {
                break;
            }
            if let Some(status) = Status::from_code(r.status) {
                if status != Status::Ok {
                    return Err(Error::Refused(status));
                }
                if let Some(out) = out.get_mut(..body.len()) {
                    out.copy_from_slice(body);
                    return Ok((r, body.len()));
                }
            }
            break;
        }
        let gone = self.broken();
        Err(match h.op {
            op::SAVE | op::RESTORE | op::RECOVER | op::RENAME..=op::UNTRASH => {
                Error::Refused(Status::Uncertain)
            }
            _ => gone,
        })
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

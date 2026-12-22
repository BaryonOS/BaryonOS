#![no_std]
#![forbid(unsafe_code)]
//! Request handling of the confined BYUF project service
//! (ADR-BYUF-PROJECT-SERVICE-20261222). One client, one open project, and the
//! trusted shell that confirms a restore. The process around this crate owns the endpoints, the wait loop and restarts.
extern crate alloc;
pub use byuf_client::wire;

use alloc::{string::String, vec::Vec};
use baryon_format::{Bytes, Error as Format};
use byuf_project::{file_name, Broker, Error, Part, Parts, RecoveryGrant, MAX_BYTES};
use nieuw_os_catalog_client::Transport as Volume;
use nieuw_os_document_session::{
    volume::{DocumentSession, Error as Storage, Slot},
    SaveOutcome,
};
use nieuw_os_keyring_client::Transport as Keys;
use nieuw_os_sdk_runtime::{Outgoing, Received, MAX_PAYLOAD};
use volume_core::Status as Disk;
use wire::{op, part, state, Header, Listed, Status, DATA, HEADER, LISTED, TAG};

type Core<T> = core::result::Result<T, Format>;
type Result<T> = core::result::Result<T, Status>;

/// A part under upload. The buffer has its final capacity from the start, so
/// growing it leaves no plaintext copy behind.
struct Staged {
    total: usize,
    data: Bytes,
}
struct Open {
    handle: u64,
    object: u64,
    revision: u64,
    name: String,
    /// Stored at least once.
    stored: bool,
    staged: [Option<Staged>; 2],
    /// The authenticated part that READ is returning in chunks.
    reading: Option<(u8, Bytes)>,
}

pub struct Service<'a, K: Keys, V: Volume> {
    client: u64,
    shell: u64,
    epoch: u32,
    issued: u32,
    durable: bool,
    locked: bool,
    broker: Broker<K>,
    doc: DocumentSession<'a, V>,
    open: Option<Open>,
    /// The restore that the user confirmed in the shell. The next message of
    /// the client or the shell uses it up, whatever it is.
    approval: Option<RecoveryGrant>,
}

fn readable(p: u8) -> Result<Part> {
    match p {
        part::MARKDOWN => Ok(Part::Markdown),
        part::PNG => Ok(Part::Png),
        _ => Err(Status::Invalid),
    }
}
/// Stored instead of the index when that does not fit or has no words. SEARCH
/// then reads the text. It cannot be mistaken for a word.
const NO_INDEX: &str = "-";
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}
fn lower(word: &str) -> impl Iterator<Item = char> + '_ {
    word.chars().flat_map(char::to_lowercase)
}
/// Every word of the text once, in lower case, with its number of uses.
fn index(text: &str) -> Result<Bytes> {
    // Enough for every lower case form, so growing leaves no copy behind.
    let mut all = room(text.len() * 3 / 2 + 1)?;
    for word in words(text) {
        for c in lower(word) {
            all.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        all.push(b'\n');
    }
    let all = core::str::from_utf8(&all).map_err(|_| Status::Invalid)?;
    let mut sorted: Vec<&str> = Vec::new();
    sorted
        .try_reserve_exact(all.lines().count())
        .map_err(|_| Status::Unavailable)?;
    sorted.extend(all.lines());
    sorted.sort_unstable();
    let uses = || sorted.chunk_by(|a, b| a == b);
    // A tab, at most five digits and a newline for each word.
    let mut out = room(uses().map(|w| w[0].len() + 7).sum())?;
    for w in uses() {
        out.extend_from_slice(w[0].as_bytes());
        out.extend_from_slice(alloc::format!("\t{}\n", w.len()).as_bytes());
    }
    Ok(out)
}
fn room(length: usize) -> Result<Bytes> {
    let mut b = Bytes::default();
    b.try_reserve_exact(length)
        .map_err(|_| Status::Unavailable)?;
    Ok(b)
}
fn word(data: &[u8]) -> Result<String> {
    let word = text(data)?;
    let whole = word.chars().all(char::is_alphanumeric);
    whole.then(|| lower(word).collect()).ok_or(Status::Invalid)
}
fn text(data: &[u8]) -> Result<&str> {
    core::str::from_utf8(data)
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or(Status::Invalid)
}
fn revision(outcome: SaveOutcome) -> u64 {
    match outcome {
        SaveOutcome::Unchanged { revision } | SaveOutcome::Saved { revision } => revision,
    }
}
fn status(e: Error) -> Status {
    match e {
        Error::InvalidPart => Status::Invalid,
        Error::Unsupported => Status::Unsupported,
        Error::Format(e) => match e {
            Format::Locked => Status::Locked,
            Format::Authorization => Status::Access,
            Format::Missing => Status::Missing,
            Format::TooLarge => Status::TooLarge,
            Format::Unsupported => Status::Unsupported,
            Format::Stale => Status::Stale,
            // Only the rate limit of the random service gives this.
            Format::Io => Status::Busy,
            _ => Status::Damaged,
        },
        Error::Volume(e) => match e {
            Storage::Conflict | Storage::Service(Disk::Stale) => Status::Stale,
            Storage::Uncertain => Status::Uncertain,
            Storage::NotFound { .. } | Storage::Service(Disk::NotFound) => Status::Missing,
            Storage::ContentTooLarge => Status::TooLarge,
            Storage::Busy | Storage::Service(Disk::Busy) => Status::Busy,
            Storage::Service(Disk::Full | Disk::Quota) => Status::Full,
            Storage::Service(Disk::Corrupt) => Status::Damaged,
            Storage::InvalidRequest | Storage::Service(Disk::Invalid | Disk::Range) => {
                Status::Invalid
            }
            _ => Status::Unavailable,
        },
    }
}

fn grant(object: u64, h: &Header) -> RecoveryGrant {
    RecoveryGrant {
        object,
        current: h.revision,
        version: h.version,
    }
}
/// The confirmation must be for exactly this request.
fn confirmed(approval: Option<RecoveryGrant>, object: u64, h: &Header) -> Result<RecoveryGrant> {
    approval
        .filter(|a| *a == grant(object, h))
        .ok_or(Status::NotApproved)
}
/// The stored bytes themselves are damaged or not authentic. Every other error
/// may pass, so it must never lead to a recovery.
fn unreadable(e: &Error) -> bool {
    match e {
        Error::Unsupported | Error::Volume(Storage::Service(Disk::Corrupt)) => true,
        Error::Format(e) => !matches!(e, Format::Locked | Format::Io | Format::Stale),
        _ => false,
    }
}

impl<'a, K: Keys, V: Volume> Service<'a, K, V> {
    /// `client` and `shell` are the process IDs that init names and `epoch` a
    /// number that no earlier instance used. `durable` states that key state
    /// survives a restart.
    pub fn new(
        client: u64,
        shell: u64,
        epoch: u32,
        durable: bool,
        broker: Broker<K>,
        doc: DocumentSession<'a, V>,
    ) -> Self {
        Self {
            client,
            shell,
            epoch,
            issued: 0,
            durable,
            locked: false,
            broker,
            doc,
            open: None,
            approval: None,
        }
    }

    /// The key or volume session ended. Every request fails until the process
    /// builds a new instance on new sessions.
    pub fn is_spent(&self) -> bool {
        self.locked || self.doc.is_closed() || self.doc.is_uncertain()
    }

    /// Answer one message. `None` drops a message from any other sender.
    pub fn handle(
        &mut self,
        message: &Received,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Option<Outgoing> {
        let sender = message.sender();
        let from_client = sender == self.client;
        if !(from_client || sender == self.shell)
            || message.tag() != TAG
            || message.cap_count() != 0
        {
            return None;
        }
        let approval = self.approval.take();
        let frame = message.payload();
        let (request, data) = Header::decode(frame)?;
        let mut out = [0; MAX_PAYLOAD];
        // The client cannot approve. The shell can only list and approve.
        let allowed = match request.op {
            op::LIST => true,
            op::APPROVE_RESTORE => !from_client,
            _ => from_client,
        };
        let result = if !allowed || !request.is_request(frame) {
            Err(Status::Invalid)
        } else if request.op == op::APPROVE_RESTORE {
            self.approve(&request).map(|()| (Header::default(), 0))
        } else {
            self.dispatch(&request, data, approval, &mut out[HEADER..], rng)
        };
        let (mut reply, n) = match result {
            Ok(x) => x,
            Err(status) => (
                Header {
                    status: status as u8,
                    ..Header::default()
                },
                0,
            ),
        };
        reply.op = request.op;
        reply.request = request.request;
        out[..HEADER].copy_from_slice(&reply.encode());
        Outgoing::new(TAG, &out[..HEADER + n]).ok()
    }

    fn dispatch(
        &mut self,
        h: &Header,
        data: &[u8],
        approval: Option<RecoveryGrant>,
        out: &mut [u8],
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<(Header, usize)> {
        if h.op == op::LOCK {
            return self.lock().map(|()| (Header::default(), 0));
        }
        if self.locked {
            return Err(Status::Locked);
        }
        let mut reply = Header::default();
        let mut n = 0;
        match h.op {
            op::OPEN => {
                self.vacant()?;
                self.broker.select(h.object);
                let opened = self.broker.open(&mut self.doc, h.object);
                self.done(opened)?;
                let draft = self.doc.draft().ok_or(Status::Unavailable)?;
                self.issue(h.object, draft.loaded_revision)?;
            }
            op::LIST => return self.list(h.object, out),
            op::TRASH | op::PURGE => {
                reply.revision = self.manage(h)?;
                return Ok((reply, 0));
            }
            op::UNTRASH => {
                self.vacant()?;
                self.keep()?;
                let slot = self.doc.slot(h.object);
                let deleted = match self.apart(slot)? {
                    Slot::Deleted(d) if d.revision == h.revision => d,
                    _ => return Err(Status::Stale),
                };
                self.broker.select(h.object);
                let restored = self.broker.undelete(&mut self.doc, &deleted, rng);
                let restored = self.done(restored);
                if restored.is_err() {
                    self.end();
                }
                self.issue(h.object, revision(restored?))?;
            }
            op::NEW => {
                self.vacant()?;
                self.keep()?;
                let slot = self.doc.slot(h.object);
                if self.apart(slot)? != Slot::Free {
                    return Err(Status::Occupied);
                }
                self.broker.select(h.object);
                let name = file_name(text(data)?).map_err(status)?;
                self.follow(h.object, 0, name)?;
            }
            op::PUT => {
                self.current(h)?;
                self.keep()?;
                self.put(h, data)?;
            }
            op::SAVE => {
                self.current(h)?;
                self.keep()?;
                self.save(data, rng)?;
            }
            op::READ => {
                self.stored(h)?;
                (reply.total, n) = self.read(h, out)?;
            }
            op::SEARCH => {
                self.stored(h)?;
                reply.total = self.search(&word(data)?)?.into();
            }
            op::RESTORE => {
                let object = self.stored(h)?.object;
                self.keep()?;
                let grant = confirmed(approval, object, h)?;
                // The user went back to an older text, not to an older name.
                let name = self.stored(h)?.name.clone();
                let restored = self.broker.restore(&mut self.doc, grant, Some(&name), rng);
                let revision = revision(self.done(restored)?);
                self.follow(object, revision, name)?;
            }
            op::RECOVER => {
                self.vacant()?;
                self.keep()?;
                let grant = confirmed(approval, h.object, h)?;
                self.broker.select(h.object);
                match self.broker.open(&mut self.doc, h.object) {
                    Err(e) if unreadable(&e) => {}
                    opened => {
                        self.done(opened)?;
                        self.end();
                        return Err(Status::Invalid);
                    }
                }
                // Damage in the current version must not stop its replacement.
                let restored = match self.doc.open_unread(h.object, h.revision) {
                    Ok(()) => self.broker.restore(&mut self.doc, grant, None, rng),
                    Err(e) => Err(e.into()),
                };
                let restored = self.done(restored);
                if restored.is_err() {
                    self.end();
                }
                self.issue(h.object, revision(restored?))?;
            }
            op::CLOSE => {
                self.current(h)?;
                self.end();
            }
            _ => return Err(Status::Invalid),
        }
        if let Some(open) = &self.open {
            reply.handle = open.handle;
            reply.revision = open.revision;
        }
        Ok((reply, n))
    }

    fn vacant(&self) -> Result<()> {
        if self.open.is_some() {
            return Err(Status::Busy);
        }
        Ok(())
    }
    fn keep(&self) -> Result<()> {
        if !self.durable {
            return Err(Status::NotDurable);
        }
        Ok(())
    }
    fn current(&mut self, h: &Header) -> Result<&mut Open> {
        self.open
            .as_mut()
            .filter(|o| o.handle == h.handle && o.revision == h.revision)
            .ok_or(Status::Stale)
    }
    fn stored(&mut self, h: &Header) -> Result<&mut Open> {
        let open = self.current(h)?;
        if !open.stored {
            return Err(Status::Missing);
        }
        Ok(open)
    }
    /// Follow the loaded project under the name inside it.
    fn issue(&mut self, object: u64, revision: u64) -> Result<()> {
        let name = self.broker.name(&mut self.doc);
        let name = self.done(name)?;
        self.follow(object, revision, name)
    }
    /// Replace the handle. Every new revision gets a new one.
    fn follow(&mut self, object: u64, revision: u64, name: String) -> Result<()> {
        self.open = None;
        self.issued = self.issued.checked_add(1).ok_or(Status::Unavailable)?;
        self.open = Some(Open {
            handle: u64::from(self.epoch) << 32 | u64::from(self.issued),
            object,
            revision,
            name,
            stored: revision != 0,
            staged: [None, None],
            reading: None,
        });
        Ok(())
    }
    /// Translate a result. A failure that leaves the project unusable ends it.
    fn done<T>(&mut self, result: core::result::Result<T, Error>) -> Result<T> {
        result.map_err(|e| {
            let status = if self.doc.is_uncertain() {
                Status::Uncertain
            } else {
                status(e)
            };
            if matches!(
                status,
                Status::Stale
                    | Status::Access
                    | Status::Locked
                    | Status::Damaged
                    | Status::Uncertain
                    | Status::Unavailable
            ) {
                self.end();
            }
            status
        })
    }
    /// Forget the project, its handle and all plaintext.
    /// `peer` did not get its reply, so it cannot know the current handle or
    /// whether its confirmation stands. Nothing stored changes.
    pub fn undelivered(&mut self, peer: u64) {
        self.approval = None;
        if peer == self.client {
            self.end();
        }
    }
    fn end(&mut self) {
        self.open = None;
        let _ = self.doc.discard_changes();
        let _ = self.doc.release();
    }
    fn lock(&mut self) -> Result<()> {
        self.locked = true;
        self.end();
        self.broker.lock().map_err(|_| Status::Unavailable)
    }

    fn approve(&mut self, h: &Header) -> Result<()> {
        if self.locked {
            return Err(Status::Locked);
        }
        if let Some(o) = &self.open {
            if o.object != h.object || o.revision != h.revision || !o.stored {
                return Err(Status::Stale);
            }
        }
        self.approval = Some(grant(h.object, h));
        Ok(())
    }

    /// Like `done` for a request that does not concern the open project, which
    /// ends only together with the volume session.
    fn apart<T>(&mut self, result: core::result::Result<T, Storage>) -> Result<T> {
        if self.is_spent() {
            return self.done(result.map_err(Error::from));
        }
        result.map_err(|e| status(e.into()))
    }

    fn list(&mut self, object: u64, out: &mut [u8]) -> Result<(Header, usize)> {
        let slot = self.doc.slot(object);
        let (mut reply, mut listed) = (Header::default(), Listed::default());
        let name = match self.apart(slot)? {
            Slot::Free => return Ok((reply, 0)),
            Slot::Stored(s) => {
                let open = |o: &&Open| o.object == object && o.revision == s.revision;
                let open = self.open.as_ref().filter(open).map(|o| o.name.clone());
                reply.part = match open {
                    Some(_) => state::OPEN,
                    None => state::STORED,
                };
                (reply.revision, reply.version) = (s.revision, s.version_revision);
                reply.total = s.length as u32;
                listed.modified = s.modified;
                for (to, from) in listed
                    .retained
                    .iter_mut()
                    .zip(&s.history[..s.history_count])
                {
                    *to = from.revision;
                }
                match open {
                    Some(name) => Ok(name),
                    None => self.broker.stored_name(&mut self.doc, object, &s),
                }
            }
            Slot::Deleted(d) => {
                reply.part = state::TRASH;
                (reply.revision, reply.version) = (d.revision, d.content_revision);
                listed.modified = d.deleted_at;
                self.broker.deleted_name(&mut self.doc, &d)
            }
        };
        // One damaged project must not hide the others. Any other failure is
        // about a service and says nothing about this project.
        let name = match name {
            Err(e) if unreadable(&e) => String::new(),
            Err(e) => return Err(status(e)),
            Ok(name) => name,
        };
        let n = LISTED + name.len();
        out[..LISTED].copy_from_slice(&listed.encode());
        out[LISTED..n].copy_from_slice(name.as_bytes());
        Ok((reply, n))
    }

    /// Requests on an object that is not open. Returns its new revision.
    fn manage(&mut self, h: &Header) -> Result<u64> {
        if self.open.as_ref().is_some_and(|o| o.object == h.object) {
            return Err(Status::Busy);
        }
        let changed = match h.op {
            op::TRASH => self.doc.delete_closed(h.object, h.revision),
            _ => match self.doc.slot(h.object) {
                Ok(Slot::Deleted(d)) if d.revision == h.revision => self.doc.purge(&d),
                Ok(_) => return Err(Status::Stale),
                Err(e) => Err(e),
            },
        };
        self.apart(changed)
    }

    fn put(&mut self, h: &Header, data: &[u8]) -> Result<()> {
        let slot = usize::from(h.part.checked_sub(1).ok_or(Status::Invalid)?);
        let (total, offset) = (h.total as usize, h.offset as usize);
        let staged = &mut self.open.as_mut().ok_or(Status::Stale)?.staged;
        if slot >= staged.len() || (data.is_empty() && total != 0) {
            return Err(Status::Invalid);
        }
        if offset == 0 {
            staged[slot] = None;
            let others: usize = staged.iter().flatten().map(|s| s.total).sum();
            if total > MAX_BYTES - others {
                return Err(Status::TooLarge);
            }
            let mut buffer = Bytes::default();
            buffer
                .try_reserve_exact(total)
                .map_err(|_| Status::Unavailable)?;
            staged[slot] = Some(Staged {
                total,
                data: buffer,
            });
        }
        let part = staged[slot].as_mut().ok_or(Status::Invalid)?;
        if part.total != total || part.data.len() != offset || data.len() > total - offset {
            staged[slot] = None;
            return Err(Status::Invalid);
        }
        part.data.extend_from_slice(data);
        Ok(())
    }

    /// The staged parts are used once. The client keeps its input until `Ok`.
    fn save(&mut self, data: &[u8], rng: &mut impl FnMut(&mut [u8]) -> Core<()>) -> Result<()> {
        let open = self.open.as_mut().ok_or(Status::Stale)?;
        let [markdown, png] = core::mem::take(&mut open.staged);
        let (object, stored) = (open.object, open.stored);
        let name = match data {
            [] => open.name.clone(),
            _ => file_name(text(data)?).map_err(status)?,
        };
        if stored && markdown.is_none() && png.is_none() && !data.is_empty() {
            let renamed = self.broker.rename(&mut self.doc, &name, rng);
            let revision = revision(self.done(renamed)?);
            return self.follow(object, revision, name);
        }
        let markdown = markdown.ok_or(Status::Invalid)?;
        if [Some(&markdown), png.as_ref()]
            .into_iter()
            .flatten()
            .any(|s| s.data.len() != s.total)
        {
            return Err(Status::Invalid);
        }
        let text = core::str::from_utf8(&markdown.data).map_err(|_| Status::Invalid)?;
        let png = match png {
            Some(new) => new.data,
            None if !stored => Bytes::default(),
            // An image that the client did not send stays in the project.
            None => match self.load(Part::Png) {
                Err(Status::Missing) => Bytes::default(),
                other => other?,
            },
        };
        let full = index(text)?;
        let mut store = |index: &[u8]| {
            let parts = Parts {
                markdown: &markdown.data,
                png: &png,
                index,
            };
            match stored {
                false => self.broker.create(&mut self.doc, &name, parts, rng),
                true => self.broker.save(&mut self.doc, Some(&name), parts, rng),
            }
        };
        // Nothing is written before the size is known, so a second try is safe.
        // The words of the text never make a project too large.
        let mut saved = Err(Error::Format(Format::TooLarge));
        if !full.is_empty() {
            saved = store(&full);
        }
        if matches!(saved, Err(Error::Format(Format::TooLarge))) {
            saved = store(b"-\t0\n");
        }
        let revision = revision(self.done(saved)?);
        self.follow(object, revision, name)
    }

    fn search(&mut self, word: &str) -> Result<bool> {
        for term in [word, NO_INDEX] {
            let found = self.broker.search(&mut self.doc, term);
            if self.done(found)? {
                if term == word {
                    return Ok(true);
                }
                let markdown = self.load(Part::Markdown)?;
                let text = core::str::from_utf8(&markdown).map_err(|_| Status::Damaged)?;
                return Ok(words(text).any(|w| lower(w).eq(word.chars())));
            }
        }
        Ok(false)
    }
    fn load(&mut self, part: Part) -> Result<Bytes> {
        let bytes = self
            .broker
            .with_part(&mut self.doc, part, |b| Bytes::new(b.to_vec()));
        self.done(bytes)
    }
    /// The whole part is authenticated before its first byte leaves.
    fn read(&mut self, h: &Header, out: &mut [u8]) -> Result<(u32, usize)> {
        let part = readable(h.part)?;
        if h.total != 0 {
            return Err(Status::Invalid);
        }
        if h.offset == 0 {
            let bytes = self.load(part)?;
            self.open.as_mut().ok_or(Status::Stale)?.reading = Some((h.part, bytes));
        }
        let reading = &mut self.open.as_mut().ok_or(Status::Stale)?.reading;
        let Some((_, bytes)) = reading.as_ref().filter(|(p, _)| *p == h.part) else {
            return Err(Status::Invalid);
        };
        let rest = bytes.get(h.offset as usize..).ok_or(Status::Invalid)?;
        let n = rest.len().min(DATA);
        out[..n].copy_from_slice(&rest[..n]);
        let total = bytes.len() as u32;
        if n == rest.len() {
            *reading = None;
        }
        Ok((total, n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_damage_to_the_stored_bytes_allows_a_recovery() {
        for e in [
            Error::Unsupported,
            Error::Format(Format::Authorization),
            Error::Format(Format::Bounds),
            Error::Volume(Storage::Service(Disk::Corrupt)),
        ] {
            assert!(unreadable(&e), "{e:?}");
        }
        for e in [
            Error::Format(Format::Locked),
            Error::Format(Format::Io),
            Error::Format(Format::Stale),
            Error::Volume(Storage::Closed),
            Error::Volume(Storage::Busy),
            Error::Volume(Storage::Conflict),
            Error::Volume(Storage::Service(Disk::Timeout)),
            Error::Volume(Storage::Service(Disk::NoDevice)),
            Error::Volume(Storage::Service(Disk::Unknown)),
            Error::Volume(Storage::NotFound {
                object: 0,
                revision: 1,
            }),
        ] {
            assert!(!unreadable(&e), "{e:?}");
        }
    }
}

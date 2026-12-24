#![no_std]
#![forbid(unsafe_code)]
//! Request handling of the confined BYUF project service
//! (ADR-BYUF-PROJECT-SERVICE-20261222). One client, one open project, and the
//! trusted shell that asks the user before a restore, a recovery or an export.
//! The process around this crate owns the endpoints and the wait loop.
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
use wire::{ask, op, outcome, part, state, Header, Listed, Status, DATA, HEADER, LISTED, TAG};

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
    reading: Option<(u8, u64, Bytes)>,
}
/// What the user is asked in the shell. The facts are from the volume and from
/// the project itself, never from the client.
struct Question {
    number: u32,
    kind: u8,
    grant: RecoveryGrant,
    /// How many saves the wanted version lies back.
    back: u32,
    /// Empty when it could not be authenticated.
    name: String,
    outcome: u8,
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
    /// The last question. It ends with the version that it is about.
    question: Option<Question>,
    /// The shell has not heard yet how the question stands.
    tell: bool,
    /// Number of the message that the shell has not confirmed yet. One at most,
    /// so that the client cannot fill the endpoint of the shell.
    unread: Option<u32>,
    asked: u32,
}

fn readable(p: u8) -> Result<Part> {
    match p {
        part::MARKDOWN => Ok(Part::Markdown),
        part::PNG => Ok(Part::Png),
        _ => Err(Status::Invalid),
    }
}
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
            Format::Unsupported | Format::UnknownCore(_) | Format::ForbiddenChunkType { .. } => {
                Status::Unsupported
            }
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
/// A layout or a required record that this version does not know. A newer version
/// may have written it, so an older version must never replace it.
fn newer(e: &Error) -> bool {
    matches!(
        e,
        Error::Unsupported
            | Error::Format(
                Format::Unsupported | Format::UnknownCore(_) | Format::ForbiddenChunkType { .. }
            )
    )
}
/// The stored bytes give no text here: they are damaged, not authentic or `newer`.
/// Every other error may pass.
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
            question: None,
            tell: false,
            unread: None,
            asked: 0,
        }
    }

    /// The key or volume session ended. Every request fails until the process
    /// builds a new instance on new sessions.
    pub fn is_spent(&self) -> bool {
        self.locked || self.doc.is_closed() || self.doc.is_uncertain()
    }

    /// Answer one message. `None` drops a message from any other sender, and an
    /// answer of the shell gets no reply.
    pub fn handle(
        &mut self,
        message: &Received,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Option<Outgoing> {
        let sender = message.sender();
        if message.tag() != TAG || message.cap_count() != 0 {
            return None;
        }
        let frame = message.payload();
        let (request, data) = Header::decode(frame)?;
        if sender != self.client {
            if sender == self.shell && request.op == op::ANSWER && request.is_request(frame) {
                self.answered(&request);
            }
            return None;
        }
        let mut out = [0; MAX_PAYLOAD];
        // The client cannot answer for the user: `dispatch` refuses that.
        let result = if request.is_request(frame) {
            self.dispatch(&request, data, &mut out[HEADER..], rng)
        } else {
            Err(Status::Invalid)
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
            op::ASK => {
                reply.total = self.ask(h)?;
                return Ok((reply, 0));
            }
            op::ASKED => {
                reply.part = self.outcome(h.total);
                return Ok((reply, 0));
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
                self.resume(h.object, restored)?;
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
                reply.total = self.search(h.object, text(data)?)?.into();
            }
            op::RESTORE => {
                let allowed = self.allowed(ask::RESTORE);
                let object = self.stored(h)?.object;
                self.keep()?;
                let grant = allowed
                    .filter(|a| *a == grant(object, h))
                    .ok_or(Status::NotApproved)?;
                // The user went back to an older text, not to an older name.
                let name = self.stored(h)?.name.clone();
                let restored = self.broker.restore(&mut self.doc, grant, Some(&name), rng);
                let revision = revision(self.done(restored)?);
                self.follow(object, revision, name)?;
            }
            op::RECOVER => {
                let allowed = self.allowed(ask::RECOVER);
                self.vacant()?;
                self.keep()?;
                let grant = allowed
                    .filter(|a| *a == grant(h.object, h))
                    .ok_or(Status::NotApproved)?;
                self.broker.select(h.object);
                // The directory can be good while the name or the text is not.
                let opened = self.broker.open(&mut self.doc, h.object);
                let whole = opened.and_then(|()| self.broker.verify(&mut self.doc));
                self.end();
                if !matches!(&whole, Err(e) if unreadable(e) && !newer(e)) {
                    self.done(whole)?;
                    return Err(Status::Invalid);
                }
                // Damage in the current version must not stop its replacement.
                let restored = match self.doc.open_unread(h.object, h.revision) {
                    Ok(()) => self.broker.restore(&mut self.doc, grant, None, rng),
                    Err(e) => Err(e.into()),
                };
                self.resume(h.object, restored)?;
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
    /// Follow a project that was not open and is stored again. A failure after
    /// that is uncertain: the other answers mean that nothing changed.
    fn resume(
        &mut self,
        object: u64,
        restored: core::result::Result<SaveOutcome, Error>,
    ) -> Result<()> {
        let result = match self.done(restored) {
            Ok(outcome) => self
                .issue(object, revision(outcome))
                .map_err(|_| Status::Uncertain),
            Err(e) => Err(e),
        };
        if result.is_err() {
            self.end();
        }
        result
    }
    /// Replace the handle. Every new revision gets a new one.
    fn follow(&mut self, object: u64, revision: u64, name: String) -> Result<()> {
        self.withdraw();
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
    /// `peer` did not get the last message. The client then cannot know its
    /// handle, and without the shell nobody can answer. Nothing stored changes.
    pub fn undelivered(&mut self, peer: u64) {
        if peer == self.client {
            self.end();
        } else {
            self.withdraw();
            (self.tell, self.unread) = (false, None);
        }
    }
    /// Another process is the shell from now on. It knows no question, and what
    /// the old one allowed ends with it.
    pub fn replace_shell(&mut self, shell: u64) {
        self.undelivered(self.shell);
        self.shell = shell;
    }
    /// The next message for the shell, if there is one. Look after `handle`, and
    /// again until it was sent and `told` was called. Never wait for the shell.
    pub fn question(&self) -> Option<Outgoing> {
        let news = self.tell && self.unread.is_none();
        let q = self.question.as_ref().filter(|_| news)?;
        let mut h = Header {
            op: op::QUESTION,
            total: q.number,
            ..Header::default()
        };
        let mut name = "";
        if q.outcome == outcome::WAITING {
            h.part = q.kind;
            (h.object, h.revision, h.version) = (q.grant.object, q.grant.current, q.grant.version);
            (h.offset, name) = (q.back, &q.name);
        }
        let mut out = [0; HEADER + byuf_client::NAME];
        let n = HEADER + name.len();
        out[..HEADER].copy_from_slice(&h.encode());
        out[HEADER..n].copy_from_slice(name.as_bytes());
        Outgoing::new(TAG, &out[..n]).ok()
    }
    pub fn told(&mut self) {
        self.tell = false;
        self.unread = self.question.as_ref().map(|q| q.number);
    }
    /// The number of the question that waits for the user, or 0.
    pub fn asking(&self) -> u32 {
        (self.question.as_ref())
            .filter(|q| q.outcome == outcome::WAITING)
            .map_or(0, |q| q.number)
    }
    /// Send the state of a question that still counts once more. A shell that
    /// has ended is only found by sending something. Call this some time after
    /// `told`: a shell that has confirmed nothing by then cannot answer either.
    pub fn remind(&mut self) {
        if self.unread.is_some() {
            return self.withdraw();
        }
        self.tell |= matches!(&self.question,
            Some(q) if matches!(q.outcome, outcome::WAITING | outcome::ALLOWED));
    }
    /// What the question was about has changed, or nobody can answer it.
    fn withdraw(&mut self) {
        if let Some(q) = &mut self.question {
            self.tell |= q.outcome == outcome::WAITING;
            if !matches!(q.outcome, outcome::REFUSED | outcome::LATER) {
                q.outcome = outcome::WITHDRAWN;
            }
        }
    }
    fn answered(&mut self, h: &Header) {
        if h.part == outcome::WAITING {
            self.unread.take_if(|number| *number == h.total);
        }
        let Some(q) = &mut self.question else { return };
        if q.outcome != outcome::WAITING || q.number != h.total {
            return;
        }
        if (outcome::ALLOWED..=outcome::LATER).contains(&h.part) {
            q.outcome = h.part;
            self.tell = false;
        }
    }
    fn outcome(&mut self, number: u32) -> u8 {
        let Some(q) = self.question.as_mut().filter(|q| q.number == number) else {
            return outcome::WITHDRAWN;
        };
        let now = q.outcome;
        if now == outcome::ALLOWED && q.kind == ask::EXPORT {
            q.outcome = outcome::WITHDRAWN;
        }
        now
    }
    /// What the user allowed. Every attempt uses it up, also one that asks for
    /// something else.
    fn allowed(&mut self, kind: u8) -> Option<RecoveryGrant> {
        let q = self.question.take_if(|q| q.outcome == outcome::ALLOWED)?;
        (q.kind == kind).then_some(q.grant)
    }
    fn ask(&mut self, h: &Header) -> Result<u32> {
        let object = match h.part {
            ask::RECOVER if h.handle == 0 => {
                self.vacant()?;
                h.object
            }
            ask::RESTORE | ask::EXPORT if h.object == 0 => self.stored(h)?.object,
            _ => return Err(Status::Invalid),
        };
        let export = h.part == ask::EXPORT;
        if export != (h.version == 0) {
            return Err(Status::Invalid);
        }
        if !export {
            self.keep()?;
        }
        if self.shell == 0 {
            return Err(Status::NotApproved);
        }
        // The client cannot change a question that the user is looking at.
        if matches!(&self.question, Some(q) if q.outcome == outcome::WAITING) {
            return Err(Status::Busy);
        }
        let slot = self.doc.slot(object);
        let stat = match self.apart(slot)? {
            Slot::Stored(s) if s.revision == h.revision => s,
            _ => return Err(Status::Stale),
        };
        let older = &stat.history[..stat.history_count];
        let back = match older.iter().position(|v| v.revision == h.version) {
            Some(i) => i as u32 + 1,
            None if export => 0,
            None => return Err(Status::Missing),
        };
        let name = match &self.open {
            Some(o) => o.name.clone(),
            None => match self.broker.stored_name(&mut self.doc, object, &stat) {
                Err(e) if unreadable(&e) && !newer(&e) => String::new(),
                name => name.map_err(status)?,
            },
        };
        self.asked = self.asked.checked_add(1).ok_or(Status::Unavailable)?;
        self.question = Some(Question {
            number: self.asked,
            kind: h.part,
            grant: grant(object, h),
            back,
            name,
            outcome: outcome::WAITING,
        });
        self.tell = true;
        Ok(self.asked)
    }
    /// Forget the project, its handle and all plaintext.
    fn end(&mut self) {
        self.withdraw();
        self.open = None;
        let _ = self.doc.discard_changes();
        let _ = self.doc.release();
    }
    fn lock(&mut self) -> Result<()> {
        self.locked = true;
        self.end();
        self.broker.lock().map_err(|_| Status::Unavailable)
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
        if matches!(&self.question, Some(q) if q.grant.object == h.object) {
            self.withdraw();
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
            // This cannot be mistaken for a word.
            saved = store(b"-\t0\n");
        }
        let revision = revision(self.done(saved)?);
        self.follow(object, revision, name)
    }

    /// Whether the stored text contains `query`, with every character in lower
    /// case. No project need be open, and an open one stays open.
    fn search(&mut self, object: u64, query: &str) -> Result<bool> {
        let slot = self.doc.slot(object);
        let Slot::Stored(stat) = self.apart(slot)? else {
            return Err(Status::Missing);
        };
        let text = self.broker.stored_text(&mut self.doc, object, &stat);
        // One damaged project says nothing about the others.
        let text = text.map_err(|e| {
            if unreadable(&e) {
                Status::Damaged
            } else {
                status(e)
            }
        })?;
        let text = core::str::from_utf8(&text).map_err(|_| Status::Damaged)?;
        Ok(text.char_indices().any(|(at, _)| {
            let mut rest = lower(&text[at..]);
            lower(query).all(|c| rest.next() == Some(c))
        }))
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
            let bytes = match h.version {
                0 => self.load(part)?,
                version => {
                    let doc = &mut self.doc;
                    let older = self.broker.older_part(doc, h.revision, version, part);
                    // A damaged older version says nothing about the open one.
                    if self.is_spent() {
                        self.done(older)?
                    } else {
                        older.map_err(status)?
                    }
                }
            };
            self.open.as_mut().ok_or(Status::Stale)?.reading = Some((h.part, h.version, bytes));
        }
        let reading = &mut self.open.as_mut().ok_or(Status::Stale)?.reading;
        let same = |r: &&(u8, u64, Bytes)| (r.0, r.1) == (h.part, h.version);
        let Some((_, _, bytes)) = reading.as_ref().filter(same) else {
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
            Error::Unsupported,
            Error::Format(Format::Unsupported),
            Error::Format(Format::UnknownCore(0x200)),
            Error::Format(Format::ForbiddenChunkType {
                entry: 0,
                kind: 0x8000,
            }),
        ] {
            assert!(newer(&e), "{e:?}");
        }
        for e in [
            Error::Format(Format::Authorization),
            Error::Format(Format::InvalidMagic),
            Error::Volume(Storage::Service(Disk::Corrupt)),
        ] {
            assert!(!newer(&e), "{e:?}");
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

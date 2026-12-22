#![no_std]
#![forbid(unsafe_code)]
//! Request handling of the confined BYUF project service
//! (ADR-BYUF-PROJECT-SERVICE-20261222). One client, one open project, and the
//! trusted shell that confirms a restore or a plaintext export. The
//! process around this crate owns the endpoints, the wait loop and restarts.
extern crate alloc;
pub mod wire;

use alloc::{string::String, vec::Vec};
use baryon_format::{Bytes, Error as Format};
use byuf_project::{Broker, Error, Part, Parts, RecoveryGrant, MAX_BYTES};
use nieuw_os_catalog_client::Transport as Volume;
use nieuw_os_document_session::{
    volume::{DocumentSession, Error as Storage},
    SaveOutcome,
};
use nieuw_os_keyring_client::Transport as Keys;
use nieuw_os_sdk_runtime::{Outgoing, Received, MAX_PAYLOAD};
use volume_core::Status as Disk;
use wire::{op, part, Header, Status, DATA, HEADER, TAG};

type Core<T> = core::result::Result<T, Format>;
type Result<T> = core::result::Result<T, Status>;

/// A part under upload. The buffer has its final capacity from the start, so
/// growing it leaves no plaintext copy behind.
struct Staged {
    total: usize,
    data: Bytes,
}
/// One request that the user confirmed in the shell. Bound to the open revision.
#[derive(PartialEq, Eq)]
struct Approval {
    op: u8,
    part: u8,
    /// The version to restore, or the destination object.
    target: u64,
    name: Vec<u8>,
}
struct Open {
    handle: u64,
    object: u64,
    revision: u64,
    /// Present until the first successful save.
    title: Option<String>,
    staged: [Option<Staged>; 3],
    /// The authenticated part that READ is returning in chunks.
    reading: Option<(u8, Bytes)>,
    approval: Option<Approval>,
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
    /// A confirmed restore while no project is open. The next message of the
    /// client or the shell uses it up, whatever it is.
    recovery: Option<RecoveryGrant>,
}

fn readable(p: u8) -> Result<Part> {
    match p {
        part::MARKDOWN => Ok(Part::Markdown),
        part::PNG => Ok(Part::Png),
        _ => Err(Status::Invalid),
    }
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
            recovery: None,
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
        let recovery = self.recovery.take();
        let frame = message.payload();
        let (request, data) = Header::decode(frame)?;
        let mut out = [0; MAX_PAYLOAD];
        // The client cannot approve, and the shell can do nothing else.
        let approves = matches!(request.op, op::APPROVE_RESTORE | op::APPROVE_EXPORT);
        let result = if approves == from_client || !request.is_request(frame) {
            Err(Status::Invalid)
        } else if approves {
            self.approve(&request, data)
                .map(|()| (Header::default(), 0))
        } else {
            self.dispatch(&request, data, recovery, &mut out[HEADER..], rng)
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
        recovery: Option<RecoveryGrant>,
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
                self.issue(h.object, draft.loaded_revision, None)?;
            }
            op::NEW => {
                self.vacant()?;
                self.keep()?;
                self.broker.select(h.object);
                self.issue(h.object, 0, Some(text(data)?.into()))?;
            }
            op::PUT => {
                self.current(h)?;
                self.keep()?;
                self.put(h, data)?;
            }
            op::SAVE => {
                self.current(h)?;
                self.keep()?;
                self.save(rng)?;
            }
            op::READ => {
                self.stored(h)?;
                (reply.total, n) = self.read(h, out)?;
            }
            op::SEARCH => {
                self.stored(h)?;
                let found = self.broker.search(&mut self.doc, text(data)?);
                reply.total = self.done(found)?.into();
            }
            op::EXPORT => {
                self.stored(h)?;
                reply.version = self.export(h, data)?;
            }
            op::RESTORE => {
                let object = self.stored(h)?.object;
                self.keep()?;
                self.approved(h, h.version, b"")?;
                let grant = RecoveryGrant {
                    object,
                    current: h.revision,
                    version: h.version,
                };
                let restored = self.broker.restore(&mut self.doc, grant, rng);
                let revision = revision(self.done(restored)?);
                self.issue(object, revision, None)?;
            }
            op::RECOVER => {
                self.vacant()?;
                self.keep()?;
                let grant = RecoveryGrant {
                    object: h.object,
                    current: h.revision,
                    version: h.version,
                };
                if recovery.as_ref() != Some(&grant) {
                    return Err(Status::NotApproved);
                }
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
                    Ok(()) => self.broker.restore(&mut self.doc, grant, rng),
                    Err(e) => Err(e.into()),
                };
                let restored = self.done(restored);
                if restored.is_err() {
                    self.end();
                }
                self.issue(h.object, revision(restored?), None)?;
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
        if open.title.is_some() {
            return Err(Status::Missing);
        }
        Ok(open)
    }
    /// Replace the handle. Every new revision gets a new one.
    fn issue(&mut self, object: u64, revision: u64, title: Option<String>) -> Result<()> {
        self.open = None;
        self.issued = self.issued.checked_add(1).ok_or(Status::Unavailable)?;
        self.open = Some(Open {
            handle: u64::from(self.epoch) << 32 | u64::from(self.issued),
            object,
            revision,
            title,
            staged: [None, None, None],
            reading: None,
            approval: None,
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
    /// `peer` did not get its reply, so it cannot know the current handle or
    /// whether its confirmation stands. Nothing stored changes.
    pub fn undelivered(&mut self, peer: u64) {
        self.recovery = None;
        if peer == self.client {
            self.end();
        } else if let Some(o) = &mut self.open {
            o.approval = None;
        }
    }
    /// Forget the project, its handle and all plaintext.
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

    fn approve(&mut self, h: &Header, name: &[u8]) -> Result<()> {
        if self.locked {
            return Err(Status::Locked);
        }
        if self.open.is_none() && h.op == op::APPROVE_RESTORE {
            self.recovery = Some(RecoveryGrant {
                object: h.object,
                current: h.revision,
                version: h.version,
            });
            return Ok(());
        }
        let open = self
            .open
            .as_mut()
            .filter(|o| o.object == h.object && o.revision == h.revision && o.title.is_none())
            .ok_or(Status::Stale)?;
        let op = if h.op == op::APPROVE_RESTORE {
            op::RESTORE
        } else {
            op::EXPORT
        };
        open.approval = Some(Approval {
            op,
            part: h.part,
            target: h.version,
            name: name.to_vec(),
        });
        Ok(())
    }
    /// Use up the approval, also when it is for another request.
    fn approved(&mut self, h: &Header, target: u64, name: &[u8]) -> Result<()> {
        let approval = self.open.as_mut().and_then(|o| o.approval.take());
        let wanted = Approval {
            op: h.op,
            part: h.part,
            target,
            name: name.to_vec(),
        };
        if approval != Some(wanted) {
            return Err(Status::NotApproved);
        }
        Ok(())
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
    fn save(&mut self, rng: &mut impl FnMut(&mut [u8]) -> Core<()>) -> Result<()> {
        let open = self.open.as_mut().ok_or(Status::Stale)?;
        let [markdown, png, index] = core::mem::take(&mut open.staged);
        // The index follows the text, so one cannot be stored without the other.
        let (Some(markdown), Some(index)) = (markdown, index) else {
            return Err(Status::Invalid);
        };
        if [Some(&markdown), png.as_ref(), Some(&index)]
            .into_iter()
            .flatten()
            .any(|s| s.data.len() != s.total)
        {
            return Err(Status::Invalid);
        }
        let (object, title) = (open.object, open.title.clone());
        let png = match png {
            Some(new) => new.data,
            None if title.is_some() => Bytes::default(),
            // An image that the client did not send stays in the project.
            None => match self.load(Part::Png) {
                Err(Status::Missing) => Bytes::default(),
                other => other?,
            },
        };
        let parts = Parts {
            markdown: &markdown.data,
            png: &png,
            index: &index.data,
        };
        let saved = match &title {
            Some(title) => self.broker.create(&mut self.doc, title, parts, rng),
            None => self.broker.save(&mut self.doc, parts, rng),
        };
        let revision = revision(self.done(saved)?);
        self.issue(object, revision, None)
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

    /// Store one part as an ordinary, unprotected object. Never overwrites.
    fn export(&mut self, h: &Header, name: &[u8]) -> Result<u64> {
        let part = readable(h.part)?;
        let source = self.open.as_ref().ok_or(Status::Stale)?.object;
        if h.object == source || !name.ends_with(part.suffix()) {
            return Err(Status::Invalid);
        }
        self.approved(h, h.object, name)?;
        let bytes = self.load(part)?;
        let stored = (|| {
            self.doc.release()?;
            self.doc.create_available(h.object, name)?;
            self.doc.replace_contents(&bytes)?;
            self.doc.save()
        })();
        let stored = match stored {
            Err(Storage::Conflict) => Err(Status::Occupied),
            other => self.done(other.map_err(Error::from)),
        };
        // Wipe the plaintext draft, then return to the project.
        let _ = self.doc.discard_changes();
        let _ = self.doc.release();
        if let Some(open) = &self.open {
            let expected = open.revision;
            let opened = self.broker.open(&mut self.doc, source);
            if opened.is_err() || self.doc.draft().map(|d| d.loaded_revision) != Some(expected) {
                self.end();
            }
        }
        stored.map(revision)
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

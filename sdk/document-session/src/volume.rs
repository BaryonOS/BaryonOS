//! Streaming document editing over volume v7 upload-bound envelopes.
//! The caller supplies storage for draft/original/read staging; no allocator,
//! document-sized stack allocation, block capability or new kernel ABI.
use core::ops::Range;

mod kept;
#[cfg(feature = "many-documents")]
mod many;
#[cfg(feature = "projects")]
mod projects;
pub use kept::Kept;
#[cfg(feature = "many-documents")]
pub use many::{Listing, Page};

use crate::{EditMode, SaveOutcome};
use nieuw_os_catalog_client::{Delivery, Transport, MAX_POLL_BUDGET};
use nieuw_os_sdk_runtime::{
    wait_storage, Error as RuntimeError, Outgoing, ReceiveEndpoint, SendEndpoint,
    STORAGE_REPLY_TICKS,
};
use volume_core::{client, upload, wire, NAME, PER_DOMAIN};
pub use volume_core::{
    client::{CollectionInfo, HistoryInfo, Stat},
    wire::ListEntry,
    Status, MAX_LENGTH,
};

/// Does this app know documents behind the first eight?
const MANY: bool = cfg!(feature = "many-documents");

/// Whether a personal document can have this number.
fn is_document(object: u64) -> bool {
    object < PER_DOMAIN as u64
        || MANY && (volume_core::FIRST_MORE..=u16::MAX.into()).contains(&object)
}

/// A collection is a bounded index in the already granted volume domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListFilter {
    All,
    Uncollected,
    Collection(u8),
    /// Protected projects. They are not part of the volume domain.
    Projects,
}

impl ListFilter {
    fn wire(self) -> Result<u32, Error> {
        match self {
            Self::All => Ok(0),
            Self::Uncollected => Ok(1),
            Self::Collection(index) if (1..=volume_core::COLLECTIONS as u8).contains(&index) => {
                Ok(u32::from(index) + 1)
            }
            Self::Collection(_) | Self::Projects => Err(Error::InvalidRequest),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidConfiguration,
    InvalidRequest,
    RequestIdsExhausted,
    Closed,
    NotLoaded,
    NotFound {
        object: u32,
        revision: u64,
    },
    UnsavedChanges,
    ReadOnly,
    ContentTooLarge,
    InvalidRange,
    InvalidUtf8,
    Busy,
    Conflict,
    Uncertain,
    /// RESTORE was acknowledged, but refreshing the editor failed. The old
    /// draft remains available; explicitly reopen, never repeat the restore.
    CommittedRefreshFailed {
        revision: u64,
    },
    Service(Status),
    /// RESTORE would give unchanged project bytes a new revision, which their
    /// revision-bound keys reject. Refused before anything is written.
    ProtectedProject,
    /// No project service answers. Documents are not affected.
    ProjectsUnavailable,
    /// This system cannot keep the keys of projects, so nothing is stored.
    ProjectsReadOnly,
    /// Every place is taken. Projects in the trash keep theirs.
    ProjectsFull,
    /// The user did not allow it, or could not be asked. Nothing changed.
    NotAllowed,
    /// The user was asked too often and is not asked again for some minutes.
    AskLater,
    /// The name and the suffix of a project do not fit together.
    NameTooLong,
    /// The stored project is damaged or not authentic. It was not opened.
    ProjectDamaged,
    /// A newer version may have stored it. It is never offered a recovery.
    ProjectNewer,
    Interrupted {
        delivery: Delivery,
        transport: Option<RuntimeError>,
        cleanup: Option<RuntimeError>,
    },
    Protocol {
        cleanup: Option<RuntimeError>,
    },
}

fn reads(operation: u16) -> bool {
    matches!(
        operation,
        wire::STAT
            | wire::READ
            | wire::LIST
            | wire::COLLECTION_STAT
            | wire::DOMAIN_STAT
            | wire::SPACE
            | wire::VERSION_STAT
            | wire::PROVENANCE_STAT
            | wire::SEARCH
    )
}

/// Owns a previously granted endpoint pair. A published request is never
/// resent. Transport or protocol failure closes both endpoints; a new session
/// needs fresh grants after independent service recovery.
pub struct VolumeSession<T> {
    transport: T,
    epoch: u64,
    service: u64,
    domain: usize,
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    budget: usize,
    /// The volume refused a request for lack of access; see `keep_unsaved`.
    refused: bool,
    next_id: u64,
    closed: bool,
    pending: bool,
}

impl<T: Transport> VolumeSession<T> {
    pub fn new(
        transport: T,
        epoch: u64,
        service: u64,
        domain: usize,
        send: SendEndpoint,
        receive: ReceiveEndpoint,
        budget: usize,
    ) -> Result<Self, Error> {
        if epoch == 0
            || service == 0
            || !(domain < volume_core::LEGACY_DOMAINS || domain == volume_core::PROJECT_DOMAIN)
            || send.handle() == receive.handle()
            || budget == 0
            || budget > MAX_POLL_BUDGET
        {
            return Err(Error::InvalidConfiguration);
        }
        Ok(Self {
            transport,
            epoch,
            service,
            domain,
            send,
            receive,
            budget,
            refused: false,
            next_id: 1,
            closed: false,
            pending: false,
        })
    }

    /// Hold the initial binding before any request; callers may start their local UI.
    pub fn defer_initial(&mut self) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.next_id != 1 || self.pending {
            return Err(Error::InvalidRequest);
        }
        self.pending = true;
        Ok(())
    }

    /// Activate only the held initial binding; replacement still needs fresh grants.
    pub fn activate_initial(
        &mut self,
        epoch: u64,
        service: u64,
        send: SendEndpoint,
        receive: ReceiveEndpoint,
    ) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if !self.pending
            || epoch != self.epoch
            || service != self.service
            || send != self.send
            || receive != self.receive
        {
            return Err(Error::InvalidConfiguration);
        }
        self.pending = false;
        Ok(())
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn close(&mut self) -> Result<(), RuntimeError> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let send = self.transport.close(self.send.handle());
        let receive = self.transport.close(self.receive.handle());
        send.and(receive)
    }

    fn fresh(&mut self) -> Result<u64, Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.pending {
            return Err(Error::Busy);
        }
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(Error::RequestIdsExhausted)?;
        Ok(id)
    }

    fn header(&mut self, operation: u16, object: u64) -> Result<wire::Header, Error> {
        Ok(wire::Header::new(
            operation,
            self.fresh()?,
            self.epoch,
            object,
        ))
    }

    fn interrupted(&mut self, delivery: Delivery, transport: Option<RuntimeError>) -> Error {
        Error::Interrupted {
            delivery,
            transport,
            cleanup: self.close().err(),
        }
    }

    fn protocol_with(&mut self, cleanup: Option<RuntimeError>) -> Error {
        let endpoints = self.close().err();
        Error::Protocol {
            cleanup: cleanup.or(endpoints),
        }
    }

    fn protocol(&mut self) -> Error {
        self.protocol_with(None)
    }

    fn exchange(
        &mut self,
        h: &wire::Header,
        data: &[u8],
    ) -> Result<(wire::Header, [u8; wire::SIZE]), Error> {
        self.exchange_upload(h, data, 0)
    }

    fn exchange_upload(
        &mut self,
        h: &wire::Header,
        data: &[u8],
        token: u32,
    ) -> Result<(wire::Header, [u8; wire::SIZE]), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.pending {
            return Err(Error::Busy);
        }
        self.attempt(h, data, token)
    }

    /// The exchange itself. An unknown result closes the session.
    #[inline(never)]
    fn attempt(
        &mut self,
        h: &wire::Header,
        data: &[u8],
        token: u32,
    ) -> Result<(wire::Header, [u8; wire::SIZE]), Error> {
        // Validate all app-controlled sizes before wire::encode's assertions.
        if data.len() > wire::DATA || h.length as usize != data.len() {
            return Err(Error::InvalidRequest);
        }
        let request = upload::encode(h, data, token);
        // An object of another domain never leaves the app. The service checks the rest of
        // the request and names the same error.
        let personal = volume_core::KEPT.contains(&h.object)
            || h.object >= volume_core::FIRST_MORE && is_document(h.object);
        if h.object >= volume_core::KEPT.end && !personal {
            return Err(Error::Service(Status::Range));
        }
        if personal && self.domain != 0
            || !personal && volume_core::domain_of(h.object as usize) != self.domain
        {
            return Err(Error::Service(Status::Access));
        }
        let message = Outgoing::new(upload::TAG, &request).map_err(|_| Error::InvalidRequest)?;
        let mut queued = false;
        for _ in 0..self.budget {
            match self.transport.send(self.send, &message) {
                Ok(()) => {
                    queued = true;
                    break;
                }
                Err(e) if e.is_again() => {
                    if let Err(e) = self.transport.yield_now() {
                        return Err(self.interrupted(Delivery::NotEnqueued, Some(e)));
                    }
                }
                Err(e) => {
                    let delivery = if matches!(e, RuntimeError::Kernel(code) if code < 0) {
                        Delivery::NotEnqueued
                    } else {
                        Delivery::Unknown
                    };
                    return Err(self.interrupted(delivery, Some(e)));
                }
            }
        }
        if !queued {
            return Err(self.interrupted(Delivery::NotEnqueued, None));
        }
        let deadline = match self.transport.reply_deadline(STORAGE_REPLY_TICKS) {
            Ok(deadline) => deadline,
            Err(e) => return Err(self.interrupted(Delivery::Enqueued, Some(e))),
        };
        for _ in 0..self.budget {
            match self.transport.receive(self.receive) {
                Ok(message) => {
                    let unexpected_caps = message.cap_count() != 0;
                    let mut cleanup = None;
                    for i in 0..message.cap_count() {
                        if let Some(cap) = message.cap(i) {
                            // Reject the entire envelope even after closing its
                            // unexpected delegated handles. Never strip proof.
                            if let Err(error) = self.transport.close(cap.handle) {
                                cleanup.get_or_insert(error);
                            }
                        }
                    }
                    // The kernel stamps the sender. Another service may share
                    // this endpoint, so its late answer is not a failure here.
                    if message.sender() != self.service && cleanup.is_none() {
                        continue;
                    }
                    if unexpected_caps
                        || message.sender() != self.service
                        || message.tag() != upload::TAG
                        || message.payload().len() != wire::SIZE
                    {
                        return Err(self.protocol_with(cleanup));
                    }
                    let mut body = [0; wire::SIZE];
                    body.copy_from_slice(message.payload());
                    let reply = match upload::validate_reply(h, token, &body, self.epoch) {
                        Ok(reply) => reply,
                        Err(_) => return Err(self.protocol()),
                    };
                    let status = Status::from_code(i64::from(reply.status));
                    if status != Status::Ok {
                        // A damaged chunk is a fact about one version, not
                        // about the session: other documents stay available.
                        let damaged = status == Status::Corrupt && h.operation == wire::READ;
                        if !damaged
                            && matches!(
                                status,
                                Status::Unknown
                                    | Status::Timeout
                                    | Status::NoDevice
                                    | Status::Corrupt
                                    | Status::Quarantined
                                    | Status::RemountRefused
                            )
                        {
                            let _ = self.close();
                        }
                        if status == Status::NotFound {
                            return Err(Error::NotFound {
                                object: h.object as u32,
                                revision: reply.revision,
                            });
                        }
                        // These two can be refused on a volume that may be written.
                        self.refused |= status == Status::Access
                            && !matches!(h.operation, wire::GRANT | wire::APPEND);
                        return Err(Error::Service(status));
                    }
                    return Ok((reply, body));
                }
                Err(e) if e.is_again() => {
                    let changes = !reads(h.operation);
                    let waited = wait_storage(&mut self.transport, self.receive, deadline, changes);
                    match waited {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(e) => return Err(self.interrupted(Delivery::Enqueued, Some(e))),
                    }
                }
                Err(e) => return Err(self.interrupted(Delivery::Enqueued, Some(e))),
            }
        }
        Err(self.interrupted(Delivery::Enqueued, None))
    }

    /// One mutation of exactly `revision`. Returns the new revision.
    #[inline(never)]
    fn change(
        &mut self,
        operation: u16,
        object: u64,
        revision: u64,
        aux: u64,
        name: &[u8],
    ) -> Result<u64, Error> {
        let mut h = self.header(operation, object)?;
        h.revision = revision;
        h.aux = aux;
        h.length = name.len() as u32;
        h.name_length = h.length;
        Ok(self.exchange(&h, name)?.0.revision)
    }

    #[inline(never)]
    // Share header-only requests within the native Files code budget.
    fn query(
        &mut self,
        operation: u16,
        object: u64,
    ) -> Result<(wire::Header, [u8; wire::SIZE]), Error> {
        let h = self.header(operation, object)?;
        self.exchange(&h, &[])
    }

    pub fn stat(&mut self, object: u64) -> Result<Stat, Error> {
        let (reply, body) = self.query(wire::STAT, object)?;
        let data = wire::data(&body, wire::STAT_LENGTH as usize);
        let mut name = [0; NAME];
        name.copy_from_slice(&data[..NAME]);
        let mut history = [client::HistoryInfo::default(); volume_core::HISTORY];
        let history_count = usize::from(data[71]);
        for (index, version) in history.iter_mut().enumerate().take(history_count) {
            let at = 80 + index * wire::STAT_HISTORY;
            *version = client::HistoryInfo {
                revision: volume_core::get64(data, at),
                length: volume_core::get32(data, at + 8) as usize,
                content_sum: volume_core::get64(data, at + 12),
            };
        }
        Ok(Stat {
            revision: reply.revision,
            version_revision: volume_core::get64(data, 72),
            length: reply.aux as usize,
            name_length: reply.name_length as usize,
            name,
            content_sum: volume_core::get64(data, 32),
            request_id: volume_core::get64(data, 40),
            created: volume_core::get64(data, 48),
            modified: volume_core::get64(data, 56),
            tags: volume_core::get32(data, 64),
            kind: u16::from_le_bytes([data[68], data[69]]),
            collection: data[70],
            history_count,
            history,
        })
    }

    /// Paged catalog, returned only when every page has the same domain clock.
    pub fn list(&mut self, out: &mut [ListEntry; PER_DOMAIN]) -> Result<usize, Error> {
        self.list_filtered(ListFilter::All, out)
    }

    pub fn list_filtered(
        &mut self,
        filter: ListFilter,
        out: &mut [ListEntry; PER_DOMAIN],
    ) -> Result<usize, Error> {
        self.pages(wire::LIST, filter, &[], out)
    }

    /// SEARCH (24): entries whose name or current content contains `query`
    /// (ASCII case-insensitive), paged like LIST. A domain clock change restarts
    /// once from cursor zero; another change returns `Conflict`. Other errors
    /// are returned without retrying, and only complete results replace `out`.
    pub fn search_filtered(
        &mut self,
        filter: ListFilter,
        query: &[u8],
        out: &mut [ListEntry; PER_DOMAIN],
    ) -> Result<usize, Error> {
        if query.is_empty() || query.len() > NAME {
            return Err(Error::InvalidRequest);
        }
        match self.pages(wire::SEARCH, filter, query, out) {
            Err(Error::Conflict) => self.pages(wire::SEARCH, filter, query, out),
            result => result,
        }
    }

    fn pages(
        &mut self,
        operation: u16,
        filter: ListFilter,
        query: &[u8],
        out: &mut [ListEntry; PER_DOMAIN],
    ) -> Result<usize, Error> {
        let filter = filter.wire()?;
        let mut staged = [ListEntry::EMPTY; PER_DOMAIN];
        let (mut cursor, mut count, mut generation) = (0, 0, None);
        while cursor < PER_DOMAIN as u64 {
            let mut h = self.header(operation, (self.domain * PER_DOMAIN) as u64)?;
            h.aux = cursor;
            h.count = filter;
            h.length = query.len() as u32;
            h.name_length = query.len() as u32;
            let (reply, body) = self.exchange(&h, query)?;
            if generation.is_some_and(|g| g != reply.revision) {
                return Err(Error::Conflict);
            }
            generation = Some(reply.revision);
            for i in 0..reply.count as usize {
                if count == PER_DOMAIN {
                    return Err(self.protocol());
                }
                let at = 64 + i * wire::LIST_ENTRY;
                staged[count] = wire::decode_list_entry(&body[at..at + wire::LIST_ENTRY]);
                count += 1;
            }
            cursor = reply.aux;
        }
        *out = staged;
        Ok(count)
    }

    pub fn collection_stat(&mut self, index: usize) -> Result<CollectionInfo, Error> {
        if !(1..=volume_core::COLLECTIONS).contains(&index) {
            return Err(Error::InvalidRequest);
        }
        let mut h = self.header(wire::COLLECTION_STAT, (self.domain * PER_DOMAIN) as u64)?;
        h.aux = index as u64;
        let (reply, body) = self.exchange(&h, &[])?;
        let length = reply.length as usize;
        let mut name = [0; NAME];
        name[..length].copy_from_slice(wire::data(&body, length));
        Ok(CollectionInfo {
            revision: reply.revision,
            request_id: reply.aux,
            present: reply.count == 1,
            name_length: length,
            name,
        })
    }

    fn deleted_at_revision(
        &mut self,
        object: u64,
        revision: u64,
    ) -> Result<Option<Deleted>, Error> {
        let mut h = self.header(wire::VERSION_STAT, object)?;
        h.revision = revision;
        let (stamps, body) = self.exchange(&h, &[]).map_err(stale_is_conflict)?;
        if stamps.count != 0 {
            // Present again since STAT: a concurrent change, not a protocol fault.
            return Err(Error::Conflict);
        }
        let deleted_at = volume_core::get64(wire::data(&body, 16), 8);
        let mut h = self.header(wire::VERSION_STAT, object)?;
        h.revision = revision;
        h.name_length = 1;
        let (reply, body) = match self.exchange(&h, &[]) {
            Ok(named) => named,
            // Older services hide absent names even with retained history.
            // At the maximum offset READ can return only EOF or an error.
            // Require independent evidence of absence at this exact revision.
            Err(Error::NotFound {
                revision: found, ..
            }) if found == revision => {
                let mut probe = self.header(wire::READ, object)?;
                probe.revision = revision;
                probe.name_length = 1;
                probe.count = 1;
                probe.aux = MAX_LENGTH as u64;
                return match self.exchange(&probe, &[]) {
                    Err(Error::NotFound { revision: seen, .. }) if seen == revision => Ok(None),
                    Ok(_) | Err(Error::Service(Status::Range) | Error::NotFound { .. }) => {
                        Err(Error::Conflict)
                    }
                    Err(error) => Err(stale_is_conflict(error)),
                };
            }
            Err(Error::NotFound { .. }) => return Err(Error::Conflict),
            Err(error) => return Err(stale_is_conflict(error)),
        };
        let name_length = reply.length as usize;
        let mut name = [0; NAME];
        name[..name_length].copy_from_slice(wire::data(&body, name_length));
        Ok(Some(Deleted {
            object,
            revision,
            deleted_at,
            content_revision: reply.aux,
            name_length,
            name,
        }))
    }

    fn domain_clock(&mut self, base: u64) -> Result<(u64, u64), Error> {
        let (reply, _) = self
            .query(wire::DOMAIN_STAT, base)
            .map_err(stale_is_conflict)?;
        Ok((reply.revision, reply.aux))
    }

    fn change_lost(&mut self) -> Result<bool, Error> {
        let (reply, _) = self.query(wire::DOMAIN_STAT, (self.domain * PER_DOMAIN) as u64)?;
        Ok(reply.count != 0)
    }

    fn read(&mut self, object: u64, revision: u64, out: &mut [u8]) -> Result<(), Error> {
        self.read_version(object, revision, 0, out)
    }

    fn read_version(
        &mut self,
        object: u64,
        revision: u64,
        selector: usize,
        out: &mut [u8],
    ) -> Result<(), Error> {
        self.read_chunks(
            object,
            revision,
            selector,
            0..out.len(),
            &mut |offset, bytes| {
                out[offset..offset + bytes.len()].copy_from_slice(bytes);
            },
        )
    }

    /// When this revision was made, in the order of all changes.
    fn changed_at(&mut self, entry: &ListEntry) -> Result<u64, Error> {
        let mut h = self.header(wire::VERSION_STAT, entry.object)?;
        h.revision = entry.revision;
        let (_, body) = self.exchange(&h, &[])?;
        Ok(volume_core::get64(wire::data(&body, 16), 8))
    }

    /// Refuse a version that carries the project signature. Read-only.
    fn refuse_project(&mut self, object: u64, revision: u64, selector: usize) -> Result<(), Error> {
        let mut h = self.header(wire::READ, object)?;
        h.revision = revision;
        h.count = 8;
        h.name_length = selector as u32;
        let (reply, body) = self.exchange(&h, &[])?;
        let amount = reply.length as usize;
        if amount > 8 {
            return Err(self.protocol());
        }
        if crate::byuf::is_project(wire::data(&body, amount)) {
            return Err(Error::ProtectedProject);
        }
        Ok(())
    }

    fn read_chunks(
        &mut self,
        object: u64,
        revision: u64,
        selector: usize,
        range: Range<usize>,
        consume: &mut dyn FnMut(usize, &[u8]),
    ) -> Result<(), Error> {
        let mut offset = range.start;
        while offset < range.end {
            let mut h = self.header(wire::READ, object)?;
            h.revision = revision;
            h.aux = offset as u64;
            h.count = (range.end - offset).min(wire::DATA) as u32;
            h.name_length = selector as u32;
            let (reply, body) = self.exchange(&h, &[])?;
            let amount = reply.length as usize;
            if amount == 0 || amount > range.end - offset {
                return Err(self.protocol());
            }
            consume(offset, wire::data(&body, amount));
            offset += amount;
        }
        Ok(())
    }
}

/// Three caller-owned, equally sized buffers. `staging` prevents a failed
/// multi-part read from destroying the previously loaded document.
pub struct Buffers<'a> {
    pub draft: &'a mut [u8],
    pub original: &'a mut [u8],
    pub staging: &'a mut [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draft<'a> {
    pub object: u64,
    pub loaded_revision: u64,
    pub name: &'a [u8],
    pub contents: &'a [u8],
}

/// A text preview verified against the entire retained version. `copied`
/// always ends on a UTF-8 character boundary; truncation is never implicit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryPrefix {
    pub copied: usize,
    pub total: usize,
    pub truncated: bool,
}

/// A "Recently deleted" document: an own slot whose DELETE kept the content
/// as history. `revision` is the CAS token for `undelete` and `purge`;
/// `deleted_at` is the slot's `modified` stamp (domain clock of the DELETE).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deleted {
    pub object: u64,
    pub revision: u64,
    pub deleted_at: u64,
    /// Revision that wrote the kept content.
    pub content_revision: u64,
    pub name_length: usize,
    pub name: [u8; NAME],
}

/// What one own object holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Free,
    Stored(Stat),
    Deleted(Deleted),
}

impl Deleted {
    pub const EMPTY: Self = Self {
        object: 0,
        revision: 0,
        deleted_at: 0,
        content_revision: 0,
        name_length: 0,
        name: [0; NAME],
    };

    /// The wire decoder rejects oversized names. A locally constructed
    /// entry with an invalid length has no usable display name.
    pub fn name(&self) -> &[u8] {
        self.name.get(..self.name_length).unwrap_or_default()
    }
}

/// A read or CAS against another object than the loaded one: `Stale` means
/// that object changed, so report Conflict without marking the editor.
#[inline(never)]
fn stale_is_conflict(error: Error) -> Error {
    if error == Error::Service(Status::Stale) {
        Error::Conflict
    } else {
        error
    }
}

#[derive(Clone, Copy)]
struct Loaded {
    object: u64,
    revision: u64,
    name: [u8; NAME],
    name_length: usize,
    original_name: [u8; NAME],
    original_name_length: usize,
    length: usize,
    original_length: usize,
    created: bool,
}

#[derive(Clone, Copy)]
struct Upload {
    id: u64,
    token: u32,
    offset: usize,
    /// So many bytes come before the text, and are sent by themselves.
    #[cfg(feature = "many-documents")]
    head: usize,
}

/// The commit whose reply was lost.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Sent {
    id: u64,
    revision: u64,
    length: usize,
    content_sum: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveProgress {
    Writing { completed: usize, total: usize },
    Saved { revision: u64 },
}

/// Local editor state over the real volume service, independent of UI.
/// ReadWrite is an app policy; only kernel/service capabilities grant access.
pub struct DocumentSession<'a, T> {
    #[cfg(feature = "projects")]
    projects: Option<byuf_client::Client<T>>,
    /// A change to the loaded project may or may not have been stored. That
    /// says nothing about the documents.
    #[cfg(feature = "projects")]
    unsure: bool,
    session: VolumeSession<T>,
    mode: EditMode,
    buffers: Buffers<'a>,
    loaded: Option<Loaded>,
    upload: Option<Upload>,
    /// Object, current revision and length of the verified historical text
    /// in `staging`.
    viewed: Option<(u64, u64, usize)>,
    /// The version of another writer that `viewed` shows instead.
    stored: Option<Stat>,
    /// The unchanged document of which the unsaved draft is a copy.
    copied: Option<Loaded>,
    conflict: bool,
    uncertain: bool,
    sent: Option<Sent>,
    /// The next commit leaves the history as it is.
    replace: bool,
    keeper: kept::Keeper,
}

impl<'a, T: Transport> DocumentSession<'a, T> {
    pub fn new(
        mut session: VolumeSession<T>,
        mode: EditMode,
        buffers: Buffers<'a>,
    ) -> Result<Self, Error> {
        let size = buffers.draft.len();
        if size == 0
            || size > MAX_LENGTH
            || buffers.original.len() != size
            || buffers.staging.len() != size
        {
            let _ = session.close();
            return Err(Error::InvalidConfiguration);
        }
        Ok(Self {
            #[cfg(feature = "projects")]
            projects: None,
            #[cfg(feature = "projects")]
            unsure: false,
            session,
            mode,
            buffers,
            loaded: None,
            upload: None,
            replace: false,
            keeper: kept::Keeper::default(),
            viewed: None,
            stored: None,
            copied: None,
            conflict: false,
            uncertain: false,
            sent: None,
        })
    }

    pub fn draft(&self) -> Option<Draft<'_>> {
        let loaded = self.loaded.as_ref()?;
        Some(Draft {
            object: loaded.object,
            loaded_revision: loaded.revision,
            name: &loaded.name[..loaded.name_length],
            contents: &self.buffers.draft[..loaded.length],
        })
    }

    /// A reused slot may retain a nonzero revision before its first save.
    pub fn has_saved_document(&self) -> bool {
        self.loaded.is_some_and(|loaded| !loaded.created)
    }

    pub fn is_dirty(&self) -> bool {
        self.loaded.is_some_and(|l| {
            l.created
                || l.length != l.original_length
                || self.buffers.draft[..l.length] != self.buffers.original[..l.original_length]
                || l.name != l.original_name
                || l.name_length != l.original_name_length
        })
    }
    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }
    pub fn volume_epoch(&self) -> u64 {
        self.session.epoch
    }
    pub fn is_conflicted(&self) -> bool {
        self.conflict
    }
    pub fn is_uncertain(&self) -> bool {
        #[cfg(feature = "projects")]
        if self.is_project() && self.unsure {
            return true;
        }
        self.uncertain
    }
    pub fn is_saving(&self) -> bool {
        self.upload.is_some()
    }
    /// The next `save_next` waits for the disk, which can take a minute. The caller shows
    /// first that the save runs.
    pub fn commits_next(&self) -> bool {
        matches!((self.upload, self.loaded), (Some(upload), Some(loaded))
            if upload.offset == loaded.length)
    }
    pub fn volume(&self) -> &VolumeSession<T> {
        &self.session
    }

    /// The held volume is now available; keep local edits and independent project state.
    pub fn activate_volume(
        &mut self,
        epoch: u64,
        service: u64,
        send: SendEndpoint,
        receive: ReceiveEndpoint,
    ) -> Result<(), Error> {
        self.session.activate_initial(epoch, service, send, receive)
    }

    fn available(&self) -> Result<(), Error> {
        if self.uncertain {
            Err(Error::Uncertain)
        } else if self.session.is_closed() {
            Err(Error::Closed)
        } else {
            Ok(())
        }
    }

    fn idle(&self) -> Result<(), Error> {
        if self.upload.is_some() {
            Err(Error::Busy)
        } else {
            Ok(())
        }
    }

    fn editable(&self) -> Result<(), Error> {
        self.idle()?;
        if self.mode == EditMode::ReadOnly {
            return Err(Error::ReadOnly);
        }
        Ok(())
    }

    #[inline(never)]
    fn writable(&self) -> Result<(), Error> {
        self.available()?;
        self.editable()
    }

    #[inline(never)]
    fn unconflicted(&self) -> Result<(), Error> {
        self.writable()?;
        if self.conflict {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    fn failed(&mut self, error: Error, committing: bool) -> Error {
        if error == Error::Service(Status::Stale) {
            self.conflict = true;
        }
        self.uncertain |= committing
            && matches!(
                error,
                Error::Service(
                    Status::Unknown | Status::Timeout | Status::NoDevice | Status::Corrupt
                ) | Error::Protocol { .. }
                    | Error::Interrupted {
                        delivery: Delivery::Enqueued | Delivery::Unknown,
                        ..
                    }
            );
        self.upload = None;
        if self.conflict {
            Error::Conflict
        } else {
            error
        }
    }

    pub fn open(&mut self, object: u64) -> Result<(), Error> {
        self.load(object, None)
    }

    /// Open exactly the revision selected from Files. A replaced list entry
    /// must fail the initial STAT before reading bytes or replacing a draft.
    pub fn open_listed(&mut self, entry: &ListEntry) -> Result<(), Error> {
        if matches!(entry.revision, 0 | u64::MAX) {
            return Err(Error::InvalidRequest);
        }
        self.load(entry.object, Some(entry.revision))
    }

    /// Open exactly `revision` with an empty draft, without reading its
    /// contents, so that they can be replaced when they cannot be read. The
    /// next save keeps the unread version in the history.
    pub fn open_unread(&mut self, object: u64, revision: u64) -> Result<(), Error> {
        self.available()?;
        self.idle()?;
        if self.is_dirty() {
            return Err(Error::UnsavedChanges);
        }
        let stat = self.session.stat(object)?;
        if stat.revision != revision {
            return Err(Error::Conflict);
        }
        self.unload();
        self.place(object, &stat, 0);
        Ok(())
    }

    fn stage_read(&mut self, object: u64, expected: Option<u64>) -> Result<Stat, Error> {
        self.available()?;
        self.idle()?;
        if self.is_dirty() {
            return Err(Error::UnsavedChanges);
        }
        self.stage(object, expected)
    }

    fn stage(&mut self, object: u64, expected: Option<u64>) -> Result<Stat, Error> {
        self.available()?;
        self.idle()?;
        self.read_stored(object, expected)
    }

    fn read_stored(&mut self, object: u64, expected: Option<u64>) -> Result<Stat, Error> {
        let stat = self.session.stat(object)?;
        if expected.is_some_and(|revision| stat.revision != revision) {
            return Err(Error::Conflict);
        }
        if stat.length > self.buffers.draft.len() {
            return Err(Error::ContentTooLarge);
        }
        self.forget_history();
        self.session.read(
            object,
            stat.revision,
            &mut self.buffers.staging[..stat.length],
        )?;
        // Content checksums are accidental-corruption checks, not authenticity.
        if volume_core::checksum_update(
            volume_core::FNV_OFFSET,
            &self.buffers.staging[..stat.length],
        ) != stat.content_sum
        {
            return Err(self.session.protocol());
        }
        Ok(stat)
    }

    fn load(&mut self, object: u64, expected: Option<u64>) -> Result<(), Error> {
        #[cfg(feature = "projects")]
        if self.routes(object) {
            return self.load_project(object, expected);
        }
        let stat = self.stage_read(object, expected)?;
        #[cfg(feature = "projects")]
        self.leave_project();
        self.place_staged(object, &stat);
        Ok(())
    }

    fn place_staged(&mut self, object: u64, stat: &Stat) {
        self.unload();
        self.buffers.draft[..stat.length].copy_from_slice(&self.buffers.staging[..stat.length]);
        self.buffers.original[..stat.length].copy_from_slice(&self.buffers.staging[..stat.length]);
        self.place(object, stat, stat.length);
    }

    /// Replace the draft with the stored version of the same document, but only
    /// when `accept` takes its bytes. Otherwise, and after an error, the draft
    /// stays with its old revision and its conflict.
    pub fn read_new<A, R>(
        &mut self,
        accept: impl FnOnce(&[u8]) -> Result<A, R>,
    ) -> Result<Result<A, R>, Error> {
        let object = self.loaded.ok_or(Error::NotLoaded)?.object;
        #[cfg(feature = "projects")]
        if self.routes(object) {
            return Err(Error::InvalidRequest);
        }
        let stat = self.stage(object, None)?;
        let accepted = accept(&self.buffers.staging[..stat.length]);
        if accepted.is_ok() {
            self.place_staged(object, &stat);
        }
        Ok(accepted)
    }

    /// Go on over a new endpoint pair. The draft stays, and so does the unknown
    /// result of its last save, until `settle`.
    pub fn reconnect(&mut self, session: VolumeSession<T>) {
        let _ = self.close();
        self.keeper.look_again();
        self.session = session;
        self.forget_history();
        self.uncertain &= self.loaded.is_some();
    }

    /// Read the stored document again and compare it with the draft. After
    /// `Ok` the draft is clean when these bytes are stored, under the name that
    /// the draft gave them if it changed the name, and dirty when the
    /// loaded revision is still the stored one. Any other content is a
    /// Conflict. Writes nothing and never changes the draft. Only for the lost
    /// result of a save: it says nothing about a lost delete or restore.
    pub fn settle(&mut self) -> Result<(), Error> {
        self.idle()?;
        let loaded = self.loaded.ok_or(Error::NotLoaded)?;
        #[cfg(feature = "projects")]
        if self.routes(loaded.object) {
            return Err(Error::InvalidRequest);
        }
        let stored = match self.read_stored(loaded.object, None) {
            // The draft fits, so this is not the draft.
            Err(Error::ContentTooLarge) => None,
            stat => Some(stat?),
        };
        self.uncertain = false;
        match stored {
            Some(stat)
                if self.buffers.staging[..stat.length] == self.buffers.draft[..loaded.length]
                    && (!self.renamed()
                        || stat.name[..stat.name_length] == loaded.name[..loaded.name_length]) =>
            {
                self.buffers.original.copy_from_slice(self.buffers.draft);
                self.place(loaded.object, &stat, stat.length);
                Ok(())
            }
            // The volume can issue a revision twice: after a restart from its
            // older table copy, or on a new volume. The bytes decide.
            Some(stat)
                if stat.revision == loaded.revision
                    && self.buffers.staging[..stat.length]
                        == self.buffers.original[..loaded.original_length] =>
            {
                self.conflict = false;
                Ok(())
            }
            _ => {
                self.conflict = true;
                Err(Error::Conflict)
            }
        }
    }

    /// Read the version that another writer stored while the draft stays as it
    /// is, and return its revision. `viewed_history` then holds its text, for a
    /// decision between the two. Nothing is written.
    pub fn view_stored(&mut self) -> Result<u64, Error> {
        let loaded = self.loaded.ok_or(Error::NotLoaded)?;
        #[cfg(feature = "projects")]
        if self.routes(loaded.object) {
            return Err(Error::InvalidRequest);
        }
        let stat = self.stage(loaded.object, None)?;
        if core::str::from_utf8(&self.buffers.staging[..stat.length]).is_err() {
            self.forget_history();
            return Err(Error::InvalidUtf8);
        }
        self.viewed = Some((loaded.object, loaded.revision, stat.length));
        let revision = stat.revision;
        self.stored = Some(stat);
        Ok(revision)
    }

    /// The name of the version that `view_stored` read.
    pub fn stored_name(&self) -> Option<&[u8]> {
        let stat = self.stored.as_ref()?;
        Some(&stat.name[..stat.name_length])
    }

    /// Whether the draft has a name of its own: a new one, or one that changed.
    pub fn renamed(&self) -> bool {
        self.loaded.is_some_and(|l| {
            l.created || l.name[..l.name_length] != l.original_name[..l.original_name_length]
        })
    }

    /// The decision for the draft: it becomes a change of exactly the version
    /// that `view_stored` read, so the next save puts it on top and that
    /// version stays in the history. A name that the draft did not change
    /// follows the stored one. A still newer version refuses the save again.
    pub fn keep_draft(&mut self) -> Result<(), Error> {
        self.rebase_draft(self.renamed())
    }

    fn rebase_draft(&mut self, keep_name: bool) -> Result<(), Error> {
        self.editable()?;
        let stat = self.stored.take().ok_or(Error::InvalidRequest)?;
        let loaded = self.loaded.as_mut().ok_or(Error::NotLoaded)?;
        if !keep_name {
            loaded.name = stat.name;
            loaded.name_length = stat.name_length;
        }
        loaded.original_name = stat.name;
        loaded.original_name_length = stat.name_length;
        loaded.revision = stat.revision;
        loaded.original_length = stat.length;
        loaded.created = false;
        self.copied = None;
        self.buffers.original.copy_from_slice(self.buffers.staging);
        self.conflict = false;
        self.forget_history();
        Ok(())
    }

    /// The decision for the stored version: exactly the text that
    /// `view_stored` read replaces the draft, which is gone afterwards.
    pub fn use_stored(&mut self) -> Result<(), Error> {
        self.idle()?;
        let stat = self.stored.take().ok_or(Error::InvalidRequest)?;
        let object = self.loaded.ok_or(Error::NotLoaded)?.object;
        self.place_staged(object, &stat);
        self.forget_history();
        Ok(())
    }

    /// The decision for both: the draft becomes a new, unsaved document in the
    /// free slot `object`, and the stored version is left alone.
    pub fn keep_both(&mut self, object: u64, name: &[u8]) -> Result<(), Error> {
        self.copy_to(object, name, false)
    }

    /// Start an unsaved personal copy of the complete verified text shown in
    /// history, even if the caller requested only a short preview. The target
    /// uses the usual free-slot and deletion checks and is not reserved.
    pub fn copy_viewed_history(&mut self, object: u64, name: &[u8]) -> Result<(), Error> {
        self.copy_to(object, name, true)
    }

    fn copy_to(&mut self, object: u64, name: &[u8], history: bool) -> Result<(), Error> {
        let loaded = self.loaded.ok_or(Error::NotLoaded)?;
        #[cfg(feature = "projects")]
        if self.routes(loaded.object) {
            return Err(Error::InvalidRequest);
        }
        self.writable()?;
        let unchanged = !self.conflict && !self.is_dirty();
        let length = if history {
            if self.session.domain != 0
                || !is_document(object)
                || object == loaded.object
                || self.stored.is_some()
            {
                return Err(Error::InvalidRequest);
            }
            if !unchanged {
                return Err(Error::UnsavedChanges);
            }
            let text = self.viewed_history().ok_or(Error::InvalidRequest)?;
            if crate::byuf::is_project(text.as_bytes())
                || crate::byuf::is_project(&self.buffers.draft[..loaded.length])
            {
                return Err(Error::ProtectedProject);
            }
            let length = text.len();
            if self.metadata()?.revision != loaded.revision {
                return Err(Error::Conflict);
            }
            length
        } else {
            loaded.length
        };
        // Preserve the complete current draft until all fallible checks finish.
        self.start_draft(object, name, true, loaded.length)?;
        if unchanged {
            // What `discard_copy` puts back.
            self.buffers.original.copy_from_slice(self.buffers.draft);
            self.copied = Some(loaded);
        }
        if history {
            self.buffers.draft[..length].copy_from_slice(&self.buffers.staging[..length]);
            self.buffers.draft[length..].fill(0);
            self.loaded.as_mut().unwrap().length = length;
        }
        self.forget_history();
        Ok(())
    }

    /// The unsaved draft is a copy made from a clean document or its history.
    pub fn is_copy(&self) -> bool {
        self.copied.is_some()
    }

    /// Give up that copy: the document is open again as it was. Nothing is read
    /// or written. False when there is no copy, while it is being saved, and
    /// when it may be stored: then it stays an unsaved draft.
    pub fn discard_copy(&mut self) -> bool {
        if self.is_saving() || self.uncertain {
            return false;
        }
        let Some(loaded) = self.copied.take() else {
            return false;
        };
        self.buffers.draft.copy_from_slice(self.buffers.original);
        self.loaded = Some(loaded);
        self.conflict = false;
        true
    }

    #[inline(never)]
    fn unload(&mut self) {
        self.loaded = None;
        self.copied = None;
        self.conflict = false;
        self.buffers.draft.fill(0);
        self.buffers.original.fill(0);
    }

    fn place(&mut self, object: u64, stat: &Stat, length: usize) {
        self.loaded = Some(Loaded {
            object,
            revision: stat.revision,
            name: stat.name,
            name_length: stat.name_length,
            original_name: stat.name,
            original_name_length: stat.name_length,
            length,
            original_length: length,
            created: false,
        });
        self.conflict = false;
        self.copied = None;
    }

    /// Start a local draft only after STAT proves absence and supplies the
    /// tombstone CAS revision. No disk mutation occurs until save.
    pub fn create(&mut self, object: u64, name: &[u8]) -> Result<(), Error> {
        self.create_draft(object, name, false)
    }

    /// Files reserves recoverable slots until purge. The draft's save CAS
    /// must use the exact revision checked here, even after a prior list.
    pub fn create_available(&mut self, object: u64, name: &[u8]) -> Result<(), Error> {
        self.create_draft(object, name, true)
    }

    fn create_draft(
        &mut self,
        object: u64,
        name: &[u8],
        reserve_deleted: bool,
    ) -> Result<(), Error> {
        self.writable()?;
        if self.is_dirty() {
            return Err(Error::UnsavedChanges);
        }
        self.start_draft(object, name, reserve_deleted, 0)
    }

    /// `keep` bytes of the present draft become the text of the new one.
    fn start_draft(
        &mut self,
        object: u64,
        name: &[u8],
        reserve_deleted: bool,
        keep: usize,
    ) -> Result<(), Error> {
        if name.len() > NAME || !volume_core::valid_name(name) {
            return Err(Error::InvalidRequest);
        }
        let revision = match self.session.stat(object) {
            Err(Error::NotFound { revision, .. }) => revision,
            Err(e) => return Err(e),
            Ok(_) => return Err(Error::Conflict),
        };
        if reserve_deleted
            && revision != 0
            && self
                .session
                .deleted_at_revision(object, revision)?
                .is_some()
        {
            return Err(Error::Conflict);
        }
        #[cfg(feature = "projects")]
        self.leave_project();
        let mut title = [0; NAME];
        title[..name.len()].copy_from_slice(name);
        self.copied = None;
        self.buffers.draft[keep..].fill(0);
        self.buffers.original.fill(0);
        self.loaded = Some(Loaded {
            object,
            revision,
            name: title,
            name_length: name.len(),
            original_name: title,
            original_name_length: name.len(),
            length: keep,
            original_length: 0,
            created: true,
        });
        self.conflict = false;
        Ok(())
    }

    pub fn replace_contents(&mut self, contents: &[u8]) -> Result<(), Error> {
        self.editable()?;
        if contents.len() > self.buffers.draft.len() {
            return Err(Error::ContentTooLarge);
        }
        let loaded = self.loaded.as_mut().ok_or(Error::NotLoaded)?;
        self.buffers.draft[..contents.len()].copy_from_slice(contents);
        self.buffers.draft[contents.len()..].fill(0);
        loaded.length = contents.len();
        Ok(())
    }

    pub fn replace_range(&mut self, range: Range<usize>, replacement: &[u8]) -> Result<(), Error> {
        self.editable()?;
        let loaded = self.loaded.as_mut().ok_or(Error::NotLoaded)?;
        if range.start > range.end || range.end > loaded.length {
            return Err(Error::InvalidRange);
        }
        let length = (loaded.length - (range.end - range.start))
            .checked_add(replacement.len())
            .filter(|n| *n <= self.buffers.draft.len())
            .ok_or(Error::ContentTooLarge)?;
        self.buffers
            .draft
            .copy_within(range.end..loaded.length, range.start + replacement.len());
        self.buffers.draft[range.start..range.start + replacement.len()]
            .copy_from_slice(replacement);
        self.buffers.draft[length..].fill(0);
        loaded.length = length;
        Ok(())
    }

    pub fn rename_draft(&mut self, name: &[u8]) -> Result<(), Error> {
        self.editable()?;
        if name.len() > NAME || !volume_core::valid_name(name) {
            return Err(Error::InvalidRequest);
        }
        #[cfg(feature = "projects")]
        let project = if self.is_project() {
            Some(projects::object_name(name)?)
        } else {
            None
        };
        #[cfg(feature = "projects")]
        let name = project.as_ref().map_or(name, |(n, length)| &n[..*length]);
        let loaded = self.loaded.as_mut().ok_or(Error::NotLoaded)?;
        loaded.name.fill(0);
        loaded.name[..name.len()].copy_from_slice(name);
        loaded.name_length = name.len();
        Ok(())
    }

    pub fn discard_changes(&mut self) -> Result<(), Error> {
        self.idle()?;
        let loaded = self.loaded.as_mut().ok_or(Error::NotLoaded)?;
        // Only an explicit discard gives up a draft restored to its old contents.
        self.sent = None;
        if loaded.created {
            self.unload();
            return Ok(());
        }
        self.buffers.draft.copy_from_slice(self.buffers.original);
        loaded.length = loaded.original_length;
        loaded.name = loaded.original_name;
        loaded.name_length = loaded.original_name_length;
        Ok(())
    }

    /// After the volume service was replaced: give `app` its right again, on the document
    /// as it is now. Returns that revision.
    pub fn open_in_app_again(
        &mut self,
        app: usize,
        object: u64,
        write: bool,
    ) -> Result<u64, Error> {
        self.available()?;
        self.idle()?;
        let revision = self.session.stat(object)?.revision;
        self.open_in_app(app, object, revision, write)?;
        Ok(revision)
    }

    pub fn metadata(&mut self) -> Result<Stat, Error> {
        #[cfg(feature = "projects")]
        if self.is_project() {
            return self.project_metadata();
        }
        self.available()?;
        self.idle()?;
        self.session
            .stat(self.loaded.ok_or(Error::NotLoaded)?.object)
    }

    pub fn list(&mut self, out: &mut [ListEntry; PER_DOMAIN]) -> Result<usize, Error> {
        self.list_filtered(ListFilter::All, out)
    }

    pub fn list_filtered(
        &mut self,
        filter: ListFilter,
        out: &mut [ListEntry; PER_DOMAIN],
    ) -> Result<usize, Error> {
        #[cfg(feature = "projects")]
        if filter == ListFilter::Projects {
            return self.list_projects(out);
        }
        self.available()?;
        self.idle()?;
        self.session.list_filtered(filter, out)
    }

    /// Give `take` the ordinary documents, the last changed one first, for as long as it asks
    /// for more. Leaves out what cannot be read, what changed in between, and bytes of a
    /// protected project.
    pub fn last_changed(&mut self, take: &mut dyn FnMut(&ListEntry) -> bool) -> Result<(), Error> {
        let mut all = [ListEntry::EMPTY; PER_DOMAIN];
        let count = self.list(&mut all)?;
        let mut found = [(None, 0); PER_DOMAIN];
        for (at, entry) in all[..count].iter().enumerate() {
            found[at] = (self.session.changed_at(entry).ok(), at);
        }
        found[..count].sort_unstable_by(|a, b| b.cmp(a));
        for (when, at) in &found[..count] {
            let entry = &all[*at];
            if when.is_none() {
                break;
            }
            let ordinary = self.session.refuse_project(entry.object, entry.revision, 0);
            if ordinary.is_ok() && !take(entry) {
                break;
            }
        }
        Ok(())
    }

    pub fn search_filtered(
        &mut self,
        filter: ListFilter,
        query: &[u8],
        out: &mut [ListEntry; PER_DOMAIN],
    ) -> Result<usize, Error> {
        self.available()?;
        self.idle()?;
        self.session.search_filtered(filter, query, out)
    }

    pub fn collection_stat(&mut self, index: usize) -> Result<CollectionInfo, Error> {
        self.available()?;
        self.idle()?;
        self.session.collection_stat(index)
    }

    fn clean_write(&self) -> Result<(), Error> {
        self.unconflicted()?;
        if self.is_dirty() {
            return Err(Error::UnsavedChanges);
        }
        Ok(())
    }

    fn expected_document(&self, expected: u64) -> Result<&Loaded, Error> {
        let loaded = self.loaded.as_ref().ok_or(Error::NotLoaded)?;
        if expected == u64::MAX {
            return Err(Error::InvalidRequest);
        }
        if expected != loaded.revision {
            return Err(Error::Conflict);
        }
        Ok(loaded)
    }

    /// Create/rename a collection, or delete it with an empty name. The
    /// existing service rejects deleting a non-empty collection. Selection
    /// and collection reads never call this explicit mutation.
    pub fn update_collection(
        &mut self,
        index: usize,
        expected: u64,
        name: &[u8],
    ) -> Result<u64, Error> {
        self.clean_write()?;
        if !(1..=volume_core::COLLECTIONS).contains(&index)
            || expected == u64::MAX
            || name.len() > NAME
            || !name.is_empty() && !volume_core::valid_name(name)
        {
            return Err(Error::InvalidRequest);
        }
        let base = (self.session.domain * PER_DOMAIN) as u64;
        self.session
            .change(wire::COLLECTION, base, expected, index as u64, name)
            .map_err(|error| self.failed(error, true))
    }

    /// Update the loaded object's metadata with its exact CAS revision.
    /// Content/name and the editor's clean original bytes stay unchanged.
    pub fn set_metadata(
        &mut self,
        expected_revision: u64,
        tags: u32,
        kind: u16,
        collection: u8,
    ) -> Result<u64, Error> {
        self.clean_write()?;
        let object = self.expected_document(expected_revision)?.object;
        if collection as usize > volume_core::COLLECTIONS {
            return Err(Error::InvalidRequest);
        }
        let aux = wire::meta(tags, kind, collection);
        let revision = self
            .session
            .change(wire::META, object, expected_revision, aux, &[])
            .map_err(|error| self.failed(error, true))?;
        self.loaded.as_mut().unwrap().revision = revision;
        Ok(revision)
    }

    fn history_stat(&mut self, expected: u64, selector: usize) -> Result<Stat, Error> {
        let object = self.expected_document(expected)?.object;
        if !(1..=volume_core::HISTORY).contains(&selector) {
            return Err(Error::InvalidRequest);
        }
        let stat = self.session.stat(object)?;
        if stat.revision != expected {
            return Err(self.failed(Error::Service(Status::Stale), false));
        }
        if selector > stat.history_count {
            return Err(Error::NotFound {
                object: object as u32,
                revision: stat.revision,
            });
        }
        Ok(stat)
    }

    /// Preview a retained version without modifying the draft or disk. The
    /// caller's output changes only after the entire bound read is verified.
    /// Dirty drafts may preview history, but an active upload may not.
    pub fn read_history(
        &mut self,
        expected_revision: u64,
        selector: usize,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        let info = self.load_history(expected_revision, selector, out.len())?;
        out[..info.length].copy_from_slice(&self.buffers.staging[..info.length]);
        self.buffers.staging[..info.length].fill(0);
        Ok(info.length)
    }

    /// Verify the entire historical version using the existing staging
    /// buffer, then copy a UTF-8-safe prefix. No output byte changes on any
    /// failure, including malformed UTF-8 beyond the displayed prefix. This
    /// does not write, select a new current version or discard a dirty draft.
    pub fn read_history_prefix(
        &mut self,
        expected_revision: u64,
        selector: usize,
        out: &mut [u8],
    ) -> Result<HistoryPrefix, Error> {
        let info = self.load_history(expected_revision, selector, usize::MAX)?;
        let text = core::str::from_utf8(&self.buffers.staging[..info.length])
            .map_err(|_| Error::InvalidUtf8)?;
        let mut copied = out.len().min(info.length);
        while !text.is_char_boundary(copied) {
            copied -= 1;
        }
        out[..copied].copy_from_slice(&self.buffers.staging[..copied]);
        self.viewed = self
            .loaded
            .map(|loaded| (loaded.object, expected_revision, info.length));
        Ok(HistoryPrefix {
            copied,
            total: info.length,
            truncated: copied < info.length,
        })
    }

    /// The whole text that the last `read_history_prefix` verified, to compare
    /// with the draft. `None` as soon as the loaded document or its revision is
    /// no longer the one it was read for. `restore_history` does not check that
    /// its selector is this version; the caller passes the one it showed.
    pub fn viewed_history(&self) -> Option<&str> {
        let (object, revision, length) = self.viewed?;
        self.loaded
            .filter(|loaded| loaded.object == object && loaded.revision == revision)?;
        core::str::from_utf8(&self.buffers.staging[..length]).ok()
    }

    /// Erase the historical text when it is no longer shown.
    #[inline(never)]
    pub fn forget_history(&mut self) {
        self.viewed = None;
        self.stored = None;
        self.buffers.staging.fill(0);
    }

    /// The name of a retained version, which a restore brings back with its
    /// text. `None` when the service does not name that version (it lies
    /// behind a gap in the revisions) or cannot be asked; nothing else changes.
    pub fn history_name(
        &mut self,
        expected_revision: u64,
        selector: usize,
        out: &mut [u8; NAME],
    ) -> Option<usize> {
        #[cfg(feature = "projects")]
        if self.is_project() {
            return None;
        }
        let object = self
            .loaded
            .filter(|_| (1..=volume_core::HISTORY).contains(&selector))?
            .object;
        let mut h = self.session.header(wire::VERSION_STAT, object).ok()?;
        h.revision = expected_revision;
        h.name_length = selector as _;
        let (reply, body) = self.session.exchange(&h, &[]).ok()?;
        let length = reply.length as usize;
        out.get_mut(..length)?
            .copy_from_slice(wire::data(&body, length));
        Some(length)
    }

    fn load_history(
        &mut self,
        expected_revision: u64,
        selector: usize,
        output_limit: usize,
    ) -> Result<HistoryInfo, Error> {
        self.forget_history();
        self.available()?;
        self.idle()?;
        #[cfg(feature = "projects")]
        if self.is_project() {
            let info = self.load_project_history(expected_revision, selector)?;
            if info.length > output_limit {
                return Err(Error::ContentTooLarge);
            }
            return Ok(info);
        }
        let stat = self.history_stat(expected_revision, selector)?;
        let info = stat.history[selector - 1];
        if info.length > self.buffers.staging.len() || info.length > output_limit {
            return Err(Error::ContentTooLarge);
        }
        let object = self.loaded.unwrap().object;
        if let Err(error) = self.session.read_version(
            object,
            expected_revision,
            selector,
            &mut self.buffers.staging[..info.length],
        ) {
            return Err(self.failed(error, false));
        }
        if volume_core::checksum_update(
            volume_core::FNV_OFFSET,
            &self.buffers.staging[..info.length],
        ) != info.content_sum
        {
            return Err(self.session.protocol());
        }
        Ok(info)
    }

    /// Restore history as a new durable revision, then load that exact
    /// revision. A lost mutation reply is sticky uncertainty. A known commit
    /// followed by failed reading is reported separately and blocks saving
    /// the retained old draft until an explicit successful open.
    pub fn restore_history(
        &mut self,
        expected_revision: u64,
        selector: usize,
    ) -> Result<u64, Error> {
        self.clean_write()?;
        #[cfg(feature = "projects")]
        if self.is_project() {
            return self.restore_project(expected_revision, selector);
        }
        let stat = self.history_stat(expected_revision, selector)?;
        if stat.history[selector - 1].length > self.buffers.draft.len() {
            return Err(Error::ContentTooLarge);
        }
        let object = self.loaded.unwrap().object;
        if let Err(error) = self
            .session
            .refuse_project(object, expected_revision, selector)
        {
            return Err(self.failed(error, false));
        }
        let revision = self
            .session
            .change(
                wire::RESTORE,
                object,
                expected_revision,
                selector as u64,
                &[],
            )
            .map_err(|error| self.failed(error, true))?;
        self.load_restored(object, revision)
    }

    /// Move the loaded, saved document to "Recently deleted" (DELETE). The
    /// content stays as history until `purge`; the returned revision is the
    /// CAS token for `undelete`/`purge`. The editor then holds no document.
    pub fn delete(&mut self, expected_revision: u64) -> Result<u64, Error> {
        self.clean_write()?;
        let object = self.expected_document(expected_revision)?.object;
        #[cfg(feature = "projects")]
        if self.routes(object) {
            return self.trash_project(object, expected_revision);
        }
        self.delete_revision(object, expected_revision)
    }

    /// Check a list selection without opening it over the editor's saved
    /// document. Only a confirmed DELETE may unload the previous draft.
    pub fn delete_listed(&mut self, entry: &ListEntry) -> Result<u64, Error> {
        self.clean_write()?;
        if entry.revision == u64::MAX {
            return Err(Error::InvalidRequest);
        }
        #[cfg(feature = "projects")]
        if self.routes(entry.object) {
            return self.trash_project(entry.object, entry.revision);
        }
        let stat = self.session.stat(entry.object)?;
        if stat.revision != entry.revision {
            return Err(Error::Conflict);
        }
        // Verify the exact version that DELETE will retain as history, even
        // when it is larger than the editor. Never replace the saved draft.
        let mut sum = volume_core::FNV_OFFSET;
        self.session
            .read_chunks(
                entry.object,
                entry.revision,
                0,
                0..stat.length,
                &mut |_, bytes| {
                    sum = volume_core::checksum_update(sum, bytes);
                },
            )
            .map_err(stale_is_conflict)?;
        if sum != stat.content_sum {
            return Err(self.session.protocol());
        }
        self.delete_revision(entry.object, entry.revision)
    }

    fn delete_revision(&mut self, object: u64, expected_revision: u64) -> Result<u64, Error> {
        let revision = match self
            .session
            .change(wire::DELETE, object, expected_revision, 0, &[])
        {
            Ok(revision) => revision,
            Err(error) if self.loaded.is_some_and(|loaded| loaded.object == object) => {
                return Err(self.failed(error, true));
            }
            Err(error) => return Err(self.failed_elsewhere(error)),
        };
        self.unload();
        Ok(revision)
    }

    /// Unload a clean document without any request, so a failed mutation
    /// after `open` leaves nothing loaded. Refuses while saving or dirty.
    pub fn release(&mut self) -> Result<(), Error> {
        self.idle()?;
        if self.is_dirty() {
            return Err(Error::UnsavedChanges);
        }
        #[cfg(feature = "projects")]
        self.leave_project();
        self.unload();
        Ok(())
    }

    /// Committed personal storage, including previous versions. This reserves no space.
    pub fn personal_space(&mut self) -> Result<client::Space, Error> {
        self.available()?;
        self.idle()?;
        if self.session.domain != 0 {
            return Err(Error::InvalidRequest);
        }
        let (reply, _) = self.session.query(wire::SPACE, 0)?;
        client::Space::from_reply(&reply).map_err(Error::Service)
    }

    /// The volume may show an older state than the last saved one (#1862).
    pub fn change_lost(&mut self) -> Result<bool, Error> {
        self.available()?;
        self.idle()?;
        self.session.change_lost()
    }

    /// "Recently deleted" of the own domain, in slot order. Read-only; never
    /// lists present, never-used or purged slots. All-or-nothing: `out` is
    /// unchanged on any error, and a concurrent change reports Conflict.
    pub fn deleted(&mut self, out: &mut [Deleted; PER_DOMAIN]) -> Result<usize, Error> {
        let mut staged = [Deleted::EMPTY; PER_DOMAIN];
        let (count, _) = self.scan_slots(Some(&mut staged))?;
        *out = staged;
        Ok(count)
    }

    /// Find a personal slot without probing past the first gap. Creation
    /// rechecks the revision and retained history before using it.
    pub fn first_free_object(&mut self) -> Result<Option<u64>, Error> {
        if self.session.domain != 0 {
            return Err(Error::InvalidRequest);
        }
        Ok(self.scan_slots(None)?.1)
    }

    /// With a recovery buffer, collect every tombstone. Otherwise stop at
    /// the first unused or purged slot. Neither result reserves the slot.
    #[inline(never)]
    fn scan_slots(
        &mut self,
        mut recovery: Option<&mut [Deleted; PER_DOMAIN]>,
    ) -> Result<(usize, Option<u64>), Error> {
        self.available()?;
        self.idle()?;
        let mut count = 0;
        let mut free = None;
        let base = (self.session.domain * PER_DOMAIN) as u64;
        let before = self.session.domain_clock(base)?;
        for object in base..base + PER_DOMAIN as u64 {
            let deleted = match self.session.stat(object) {
                Ok(_) => continue,
                Err(Error::NotFound { revision: 0, .. }) => None,
                Err(Error::NotFound { revision, .. }) => {
                    self.session.deleted_at_revision(object, revision)?
                }
                Err(error) => return Err(error),
            };
            match (recovery.as_mut(), deleted) {
                (Some(rows), Some(entry)) => {
                    rows[count] = entry;
                    count += 1;
                }
                (None, None) => {
                    free = Some(object);
                    break;
                }
                _ => {}
            }
        }
        // A delete or purge can change even a slot omitted from the result.
        if self.session.domain_clock(base)? != before {
            return Err(Error::Conflict);
        }
        Ok((count, free))
    }

    // RESTORE and PURGE also operate on live documents. Require a tombstone first.
    fn check_deleted(&mut self, deleted: &Deleted) -> Result<(), Error> {
        self.clean_write()?;
        if deleted.revision == 0 || deleted.revision == u64::MAX {
            return Err(Error::InvalidRequest);
        }
        match self.session.stat(deleted.object) {
            Err(Error::NotFound { revision, .. }) if revision == deleted.revision => self
                .session
                .deleted_at_revision(deleted.object, revision)?
                .map(|_| ())
                .ok_or(Error::NotFound {
                    object: deleted.object as u32,
                    revision,
                }),
            Ok(_) | Err(Error::NotFound { .. }) => Err(Error::Conflict),
            Err(error) => Err(error),
        }
    }

    /// The state of one object. Reads no contents and keeps the open document.
    pub fn slot(&mut self, object: u64) -> Result<Slot, Error> {
        self.available()?;
        self.idle()?;
        match self.session.stat(object) {
            Ok(stat) => Ok(Slot::Stored(stat)),
            Err(Error::NotFound { revision: 0, .. }) => Ok(Slot::Free),
            Err(Error::NotFound { revision, .. }) => Ok(self
                .session
                .deleted_at_revision(object, revision)?
                .map_or(Slot::Free, Slot::Deleted)),
            Err(error) => Err(error),
        }
    }

    /// Rename a document that is not open, without a new content version.
    pub fn rename_closed(&mut self, object: u64, revision: u64, name: &[u8]) -> Result<u64, Error> {
        if name.len() > NAME || !volume_core::valid_name(name) {
            return Err(Error::InvalidRequest);
        }
        self.change_closed(wire::RENAME, object, revision, name)
    }

    /// Delete a document that is not open, without reading it, so that a
    /// damaged one can go too. Its content stays as the newest history version.
    pub fn delete_closed(&mut self, object: u64, revision: u64) -> Result<u64, Error> {
        self.change_closed(wire::DELETE, object, revision, &[])
    }

    /// Whether a grant for this object must wait for the local draft.
    pub fn has_unsaved_changes(&self, object: u64) -> bool {
        self.loaded.is_some_and(|l| l.object == object) && self.is_dirty()
    }

    /// Let document app `app` read, and with `write` also save, a stored
    /// document as it is at `revision`. Only the session of Files may do this. The
    /// app keeps its right on one other document; with two of those the service
    /// says `Busy`. After a refusal nothing changed. An unknown result closes this
    /// session and asks the service to end the new right. If that request is lost
    /// as well, init ends the right when the app stops.
    pub fn open_in_app(
        &mut self,
        app: usize,
        object: u64,
        revision: u64,
        write: bool,
    ) -> Result<(), Error> {
        self.available()?;
        self.idle()?;
        if self.has_unsaved_changes(object) {
            return Err(Error::UnsavedChanges);
        }
        let mut h = self.session.header(wire::GRANT, object)?;
        h.revision = revision;
        h.aux = app as u64;
        h.count = u32::from(write);
        // Never sent, so it must not end an earlier right or this session.
        let request = upload::encode(&h, &[], 0);
        upload::validate_request(&request, self.session.epoch, self.session.domain)
            .map_err(Error::Service)?;
        let end = self.end_request(app, object, revision)?;
        // Marked as closed, the session keeps its endpoints after a failure.
        self.session.closed = true;
        let result = self.session.attempt(&h, &[], 0);
        self.session.closed = false;
        if !matches!(
            result,
            Ok(_)
                | Err(Error::NotFound { .. })
                | Err(Error::Service(
                    Status::Stale | Status::Access | Status::Busy
                ))
        ) {
            // The right may exist. The service takes the requests of Files in
            // order, so this one ends it, also when GRANT is still in the queue.
            if let Ok(message) = Outgoing::new(upload::TAG, &upload::encode(&end, &[], 0)) {
                let _ = self.session.transport.send(self.session.send, &message);
            }
            let _ = self.session.close();
        }
        result.map(drop).map_err(stale_is_conflict)
    }

    /// End the right of document app `app` on `object` that was given at `revision`.
    /// A right on another document stays, and so does a later one on this document.
    /// An app can end only its own. Also during a save, because a save of another document
    /// goes on: one that waits can then go back at once.
    pub fn end_in_app(&mut self, app: usize, object: u64, revision: u64) -> Result<(), Error> {
        let h = self.end_request(app, object, revision)?;
        self.session.exchange(&h, &[]).map(drop)
    }

    fn end_request(
        &mut self,
        app: usize,
        object: u64,
        revision: u64,
    ) -> Result<wire::Header, Error> {
        let base = (self.session.domain * PER_DOMAIN) as u64;
        let mut h = self.session.header(wire::END_GRANT, base)?;
        h.aux = app as u64;
        h.revision = revision;
        h.count = object
            .checked_add(1)
            .and_then(|named| u32::try_from(named).ok())
            .ok_or(Error::InvalidRequest)?;
        Ok(h)
    }

    fn change_closed(
        &mut self,
        operation: u16,
        object: u64,
        revision: u64,
        name: &[u8],
    ) -> Result<u64, Error> {
        self.clean_write()?;
        if self.loaded.is_some_and(|l| l.object == object) || matches!(revision, 0 | u64::MAX) {
            return Err(Error::InvalidRequest);
        }
        self.session
            .change(operation, object, revision, 0, name)
            .map_err(|error| self.failed_elsewhere(error))
    }

    /// Read a piece of a document that need not be open. The open document and
    /// its draft do not change.
    pub fn read_piece(
        &mut self,
        object: u64,
        revision: u64,
        offset: usize,
        out: &mut [u8],
    ) -> Result<(), Error> {
        self.available()?;
        self.idle()?;
        let end = offset.checked_add(out.len()).ok_or(Error::InvalidRequest)?;
        self.session
            .read_chunks(object, revision, 0, offset..end, &mut |at, bytes| {
                out[at - offset..][..bytes.len()].copy_from_slice(bytes)
            })
            .map_err(stale_is_conflict)
    }

    /// Read the content that a deletion kept. Returns its length.
    pub fn read_deleted(&mut self, deleted: &Deleted, out: &mut [u8]) -> Result<usize, Error> {
        self.check_deleted(deleted)?;
        let mut length = 0;
        loop {
            let mut h = self.session.header(wire::READ, deleted.object)?;
            h.revision = deleted.revision;
            h.aux = length as u64;
            h.count = wire::DATA as u32;
            h.name_length = 1;
            let (reply, body) = self.session.exchange(&h, &[]).map_err(stale_is_conflict)?;
            let bytes = wire::data(&body, reply.length as usize);
            if bytes.is_empty() {
                return Ok(length);
            }
            out.get_mut(length..length + bytes.len())
                .ok_or(Error::ContentTooLarge)?
                .copy_from_slice(bytes);
            length += bytes.len();
        }
    }

    /// Start an empty draft in place of a deleted document, under its name.
    /// Nothing is written until the save, which must find this same deletion.
    pub fn create_over(&mut self, deleted: &Deleted) -> Result<(), Error> {
        self.check_deleted(deleted)?;
        self.create_draft(deleted.object, deleted.name(), false)?;
        if self.loaded.map(|l| l.revision) != Some(deleted.revision) {
            self.loaded = None;
            return Err(Error::Conflict);
        }
        Ok(())
    }

    /// Bring a "Recently deleted" document back (RESTORE of the version its
    /// DELETE pushed) and load it. Like `restore_history`, a lost reply is
    /// sticky uncertainty and a failed reload is CommittedRefreshFailed.
    pub fn undelete(&mut self, deleted: &Deleted) -> Result<u64, Error> {
        #[cfg(feature = "projects")]
        if self.routes(deleted.object) {
            return self.untrash_project(deleted);
        }
        self.check_deleted(deleted)?;
        self.session
            .refuse_project(deleted.object, deleted.revision, 1)
            .map_err(stale_is_conflict)?;
        let revision = self
            .session
            .change(wire::RESTORE, deleted.object, deleted.revision, 1, &[])
            .map_err(|error| self.failed_elsewhere(error))?;
        self.load_restored(deleted.object, revision)
    }

    #[inline(never)]
    fn load_restored(&mut self, object: u64, revision: u64) -> Result<u64, Error> {
        if self.load(object, Some(revision)).is_err() {
            self.conflict = true;
            return Err(Error::CommittedRefreshFailed { revision });
        }
        Ok(revision)
    }

    /// Permanently delete a "Recently deleted" document (PURGE): its content
    /// and space are released and it can no longer be undeleted. A present
    /// object is refused, because PURGE would drop only its history.
    pub fn purge(&mut self, deleted: &Deleted) -> Result<u64, Error> {
        #[cfg(feature = "projects")]
        if self.routes(deleted.object) {
            return self.purge_project(deleted);
        }
        self.check_deleted(deleted)?;
        self.session
            .change(wire::PURGE, deleted.object, deleted.revision, 0, &[])
            .map_err(|error| self.failed_elsewhere(error))
    }

    /// `failed` for a mutation of an object other than the loaded draft:
    /// keeps the uncertainty rule but never marks the draft conflicted.
    fn failed_elsewhere(&mut self, error: Error) -> Error {
        let conflict = self.conflict;
        let error = self.failed(stale_is_conflict(error), true);
        self.conflict = conflict;
        error
    }

    pub fn begin_save(&mut self) -> Result<(), Error> {
        self.unconflicted()?;
        let loaded = self.loaded.ok_or(Error::NotLoaded)?;
        if loaded.revision == u64::MAX {
            return Err(Error::InvalidRequest);
        }
        #[cfg(feature = "projects")]
        if self.routes(loaded.object) {
            return self.begin_project_save(loaded);
        }
        match self.begin_upload(loaded.object, loaded.revision, 0) {
            Ok(upload) => {
                self.upload = Some(upload);
                Ok(())
            }
            Err(e) => Err(self.failed(e, false)),
        }
    }
    /// BEGIN of the open name and text, as `object`, with `head` bytes before the text.
    #[inline(never)]
    fn begin_upload(&mut self, object: u64, revision: u64, head: usize) -> Result<Upload, Error> {
        let loaded = self.loaded.as_ref().ok_or(Error::NotLoaded)?;
        let mut h = self.session.header(wire::BEGIN, object)?;
        h.revision = revision;
        h.length = loaded.name_length as u32;
        h.name_length = h.length;
        h.aux = (head + loaded.length) as u64;
        let (_, body) = self
            .session
            .exchange(&h, &loaded.name[..loaded.name_length])?;
        Ok(Upload {
            id: h.request_id,
            token: upload::token(&body),
            offset: 0,
            #[cfg(feature = "many-documents")]
            head,
        })
    }
    /// The next APPEND of the draft, or COMMIT after the last one. The revision in the
    /// reply, and the end of what was sent.
    #[inline(never)]
    fn upload_next(
        &mut self,
        object: u64,
        revision: u64,
        upload: &Upload,
        length: usize,
    ) -> Result<(u64, usize), Error> {
        let committing = upload.offset == length;
        let operation = if committing {
            wire::COMMIT
        } else {
            wire::APPEND
        };
        let mut h = wire::Header::new(operation, upload.id, self.session.epoch, object);
        h.revision = revision;
        h.aux = upload.offset as u64;
        if committing && self.replace {
            h.count = wire::REPLACE;
        }
        let end = (upload.offset + wire::DATA).min(length);
        #[cfg(feature = "many-documents")]
        let data = &self.buffers.draft[upload.offset - upload.head..end - upload.head];
        #[cfg(not(feature = "many-documents"))]
        let data = &self.buffers.draft[upload.offset..end];
        h.length = data.len() as u32;
        let (reply, _) = self.session.exchange_upload(&h, data, upload.token)?;
        Ok((reply.revision, end))
    }
    #[inline(never)]
    fn abort_upload(&mut self, object: u64, revision: u64, upload: &Upload) -> Result<(), Error> {
        let mut h = wire::Header::new(wire::ABORT, upload.id, self.session.epoch, object);
        h.revision = revision;
        self.session
            .exchange_upload(&h, &[], upload.token)
            .map(|_| ())
    }

    /// At most one APPEND or COMMIT per call. The caller may service input and
    /// cancel between calls. Draft edits are refused while an upload is live.
    pub fn save_next(&mut self) -> Result<SaveProgress, Error> {
        let loaded = self.loaded.ok_or(Error::NotLoaded)?;
        let upload = self.upload.ok_or(Error::InvalidRequest)?;
        // A project save has its own channel. Its reply may be pending
        // even after the plain volume has gone away.
        #[cfg(feature = "projects")]
        if self.routes(loaded.object) {
            return self.save_project_next(loaded, upload);
        }
        // Another request can have closed the plain volume. COMMIT waits
        // for its answer, so there is no plain commit in flight here.
        self.available().inspect_err(|_| self.upload = None)?;
        let committing = upload.offset == loaded.length;
        match self.upload_next(loaded.object, loaded.revision, &upload, loaded.length) {
            Ok((revision, _)) if committing => {
                let loaded = self.loaded.as_mut().unwrap();
                loaded.revision = revision;
                loaded.original_length = loaded.length;
                loaded.original_name = loaded.name;
                loaded.original_name_length = loaded.name_length;
                loaded.created = false;
                self.copied = None;
                self.buffers.original.copy_from_slice(self.buffers.draft);
                self.upload = None;
                Ok(SaveProgress::Saved { revision })
            }
            Ok((_, end)) => {
                self.upload.as_mut().unwrap().offset = end;
                Ok(SaveProgress::Writing {
                    completed: end,
                    total: loaded.length,
                })
            }
            Err(e) => {
                let error = self.failed(e, committing);
                self.sent = (committing && self.uncertain).then(|| Sent {
                    id: upload.id,
                    revision: loaded.revision + 1,
                    length: loaded.length,
                    content_sum: volume_core::checksum_update(
                        volume_core::FNV_OFFSET,
                        &self.buffers.draft[..loaded.length],
                    ),
                });
                Err(error)
            }
        }
    }

    pub fn cancel_save(&mut self) -> Result<(), Error> {
        self.available()?;
        let loaded = self.loaded.ok_or(Error::NotLoaded)?;
        let upload = self.upload.ok_or(Error::InvalidRequest)?;
        #[cfg(feature = "projects")]
        if self.routes(loaded.object) {
            return self.cancel_project_save(upload);
        }
        match self.abort_upload(loaded.object, loaded.revision, &upload) {
            Ok(()) => {
                self.upload = None;
                Ok(())
            }
            Err(e) => Err(self.failed(e, false)),
        }
    }

    /// `save` for a new version that only replaces the current one: the older
    /// versions stay, and the current one does not join them. The volume
    /// accepts this in the project domain only.
    pub fn save_in_place(&mut self) -> Result<SaveOutcome, Error> {
        self.replace = true;
        let result = self.save();
        self.replace = false;
        result
    }

    pub fn save(&mut self) -> Result<SaveOutcome, Error> {
        self.unconflicted()?;
        let loaded = self.loaded.ok_or(Error::NotLoaded)?;
        if !self.is_dirty() {
            return Ok(SaveOutcome::Unchanged {
                revision: loaded.revision,
            });
        }
        self.begin_save()?;
        loop {
            if let SaveProgress::Saved { revision } = self.save_next()? {
                return Ok(SaveOutcome::Saved { revision });
            }
        }
    }

    /// Drop only the volume connection and its unfinished upload. Keep the
    /// draft and any unknown result for reconciliation with the next service.
    pub fn disconnect_volume(&mut self) {
        let _ = self.session.close();
        self.keeper.look_again();
        #[cfg(feature = "projects")]
        let project = self.is_project();
        #[cfg(not(feature = "projects"))]
        let project = false;
        // The save of a project runs in the project service.
        if !project {
            // A retained preview belongs to this volume connection. A conflict
            // has a separate stored decision and must keep its comparison.
            if self.stored.is_none() && self.viewed.is_some() {
                self.forget_history();
            }
            // The interrupted copy survives as an editable draft. A later
            // save failure must never roll those edits back to the source.
            self.copied = None;
            self.upload = None;
        }
    }

    /// Reconcile with the replacement without sending any mutation again.
    pub fn replace_volume(&mut self, session: VolumeSession<T>) -> Result<(), Error> {
        self.disconnect_volume();
        self.session = session;
        self.settle_volume()
    }

    /// Retry the read after a service replacement without resending the mutation.
    pub fn settle_volume(&mut self) -> Result<(), Error> {
        if self.uncertain {
            self.uncertain = false;
            if let Err(error) = self.read_result() {
                self.uncertain = true;
                return Err(error);
            }
        }
        self.sent = None;
        Ok(())
    }

    fn read_result(&mut self) -> Result<(), Error> {
        let Some(loaded) = self.loaded else {
            return Ok(());
        };
        #[cfg(feature = "projects")]
        if self.is_project() {
            return Ok(());
        }
        // An undo can match the old bytes while a newer version is on disk.
        let keep = self.sent.is_some() || self.is_dirty();
        let stat = match self.stage(loaded.object, None) {
            Ok(stat) => stat,
            Err(Error::NotFound { revision, .. }) => {
                if !keep {
                    self.unload();
                } else if !loaded.created || revision != loaded.revision {
                    self.conflict = true;
                }
                return Ok(());
            }
            Err(Error::ContentTooLarge) => {
                self.conflict = true;
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if self.sent
            == Some(Sent {
                id: stat.request_id,
                revision: stat.revision,
                length: stat.length,
                content_sum: stat.content_sum,
            })
        {
            // The draft may have changed since. It is now a change of what was saved.
            self.stored = Some(stat);
            self.rebase_draft(true)?;
        } else if !keep {
            self.place_staged(loaded.object, &stat);
        } else if stat.revision != loaded.revision {
            self.conflict = true;
        }
        Ok(())
    }

    /// Explicit endpoint cleanup, retaining draft bytes. Closing an active
    /// upload does not imply rollback; no COMMIT is sent by close/drop.
    pub fn close(&mut self) -> Result<(), RuntimeError> {
        self.upload = None;
        #[cfg(feature = "projects")]
        if let Some(client) = self.projects.as_mut() {
            client.close();
        }
        self.session.close()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nieuw_os_sdk_runtime::{Handle, Received};

    struct NoSend;
    impl Transport for NoSend {
        fn send(&mut self, _: SendEndpoint, _: &Outgoing) -> Result<(), RuntimeError> {
            panic!("exhausted request IDs must not send")
        }
        fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
            panic!("exhausted request IDs must not receive")
        }
        fn yield_now(&mut self) -> Result<(), RuntimeError> {
            Ok(())
        }
        fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
            Ok(())
        }
    }

    #[test]
    fn request_id_exhaustion_never_wraps_or_publishes() {
        let mut session = VolumeSession::new(
            NoSend,
            7,
            2,
            0,
            SendEndpoint::from_handle(Handle::from_raw((1 << 32) | 1).unwrap()),
            ReceiveEndpoint::from_handle(Handle::from_raw((1 << 32) | 2).unwrap()),
            1,
        )
        .unwrap();
        session.next_id = u64::MAX;
        assert_eq!(session.stat(0), Err(Error::RequestIdsExhausted));
        assert_eq!(session.stat(0), Err(Error::RequestIdsExhausted));
        assert_eq!(session.next_id, u64::MAX);
    }

    #[test]
    fn pending_upload_never_attempts_transport_or_consumes_an_id() {
        let mut session = VolumeSession::new(
            NoSend,
            7,
            2,
            0,
            SendEndpoint::from_handle(Handle::from_raw((1 << 32) | 1).unwrap()),
            ReceiveEndpoint::from_handle(Handle::from_raw((1 << 32) | 2).unwrap()),
            1,
        )
        .unwrap();
        session.defer_initial().unwrap();
        let header = wire::Header::new(wire::BEGIN, 1, 7, 0);
        assert_eq!(session.exchange_upload(&header, &[], 0), Err(Error::Busy));
        assert_eq!(session.next_id, 1);
        assert!(!session.is_closed());
    }
}

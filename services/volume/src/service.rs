//! Pure M6e service state machine. The native adapter supplies only IPC and a
//! scoped `Disk`; all authorization below uses the kernel-bound domain index.
//!
//! Durability order for every mutation: content sectors (only into chunks the
//! durable table does not reference) -> FLUSH -> next table copy -> FLUSH ->
//! live state -> ACK. A failure before the table write is a certain abort
//! (`Io`, durable state unchanged). A failure during or after the table write
//! is `Unknown`: this instance then refuses every later request and never
//! replays the write. A fresh instance recovers from disk.
use crate::page::{self, Record, Volume};
use crate::store::{Edit, Health, Store, Upload, EDITS};
use crate::{
    checksum_update, chunks_for, pool, quota, table, wire, Disk, Status, CHUNK, CHUNK_SECTORS,
    COLLECTIONS, DATA_START, DOCUMENT_APPS, DOMAINS, FNV_OFFSET, HISTORY, LEGACY_DOMAINS,
    MAX_CHUNKS, NAME, NO_CHUNK, PER_DOMAIN, PROJECT_DOMAIN, SECTOR, SYSTEM_DOMAIN, TRANSACT_MAX,
    VOLUME_SECTORS,
};
use table::{Collection, Entry, Next, Table, Version};
#[cfg(feature = "l2-install")]
use wire::Manifest;
use wire::{Header, INSTALL_MAX, SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    /// v7 only: actual kernel-authenticated requester, never a payload field.
    pub principal: u64,
    /// v7 only: service-issued, never reused during this service instance.
    pub upload_token: u32,
    /// The `CreateOnly` or grant identifier the session was begun under
    /// (0 = `Full`).
    pub binding: u32,
    pub object: usize,
    pub expected: u64,
    pub request_id: u64,
    pub length: usize,
    pub received: usize,
    pub name: [u8; NAME],
    pub name_length: usize,
    pub chunks: [u16; MAX_CHUNKS],
    pub chunk_count: usize,
    pub sums: [u64; MAX_CHUNKS],
    pub content_sum: u64,
    sector: [u8; SECTOR],
}

/// One version of a staged install: its chunks are
/// `InstallSession::chunks[chunk_start..chunk_start + chunk_count]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallVersion {
    pub origin: u64,
    pub length: usize,
    pub received: usize,
    pub name: [u8; NAME],
    pub name_length: usize,
    pub content_sum: u64,
    pub chunk_start: usize,
    pub chunk_count: usize,
}

/// L2 install staging (S09-L2-PROVENANCE 4.2). Never ACKed until one commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallSession {
    pub principal: u64,
    pub upload_token: u32,
    /// The `CreateOnly` identifier the install was begun under (0 = `Full`).
    pub binding: u32,
    pub object: usize,
    pub request_id: u64,
    pub n: usize,
    pub tags: u32,
    pub kind: u16,
    pub collection: u8,
    pub origin_revision: u64,
    pub origin_created: u64,
    pub origin_modified: u64,
    pub versions: [InstallVersion; INSTALL_MAX],
    pub chunks: [u16; INSTALL_MAX * MAX_CHUNKS],
    pub sums: [u64; INSTALL_MAX * MAX_CHUNKS],
    pub chunk_count: usize,
    /// One buffer: the APPEND that completes a version writes its last
    /// partial sector before it replies.
    sector: [u8; SECTOR],
}

#[cfg(feature = "l2-install")]
impl InstallSession {
    fn total(&self) -> usize {
        self.versions[..self.n].iter().map(|v| v.length).sum()
    }
    /// Lowest-index incomplete version (zero-length ones are complete).
    fn target(&self) -> Option<usize> {
        self.versions[..self.n]
            .iter()
            .position(|v| v.received < v.length)
    }
}

/// At most one staged session per domain (session matrix, 4.1).
// Both variants live inline in `Service` (no allocator); the size is pinned
// by a test against the native stack budget.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Staged {
    Upload(Session),
    #[cfg(feature = "l2-install")]
    Install(InstallSession),
}

impl Staged {
    pub fn principal(&self) -> u64 {
        match self {
            Self::Upload(s) => s.principal,
            #[cfg(feature = "l2-install")]
            Self::Install(s) => s.principal,
        }
    }
    pub fn upload_token(&self) -> u32 {
        match self {
            Self::Upload(s) => s.upload_token,
            #[cfg(feature = "l2-install")]
            Self::Install(s) => s.upload_token,
        }
    }
    /// The `CreateOnly` or grant identifier the session was begun under
    /// (0 = `Full`).
    pub fn binding(&self) -> u32 {
        match self {
            Self::Upload(s) => s.binding,
            #[cfg(feature = "l2-install")]
            Self::Install(s) => s.binding,
        }
    }
    fn set_binding(&mut self, id: u32) {
        match self {
            Self::Upload(s) => s.binding = id,
            #[cfg(feature = "l2-install")]
            Self::Install(s) => s.binding = id,
        }
    }
    fn bind(&mut self, principal: u64, token: u32) {
        match self {
            Self::Upload(s) => (s.principal, s.upload_token) = (principal, token),
            #[cfg(feature = "l2-install")]
            Self::Install(s) => (s.principal, s.upload_token) = (principal, token),
        }
    }
    fn chunks(&self) -> &[u16] {
        match self {
            Self::Upload(s) => &s.chunks[..s.chunk_count],
            #[cfg(feature = "l2-install")]
            Self::Install(s) => &s.chunks[..s.chunk_count],
        }
    }
}

/// Per-endpoint authority within the endpoint's domain
/// (docs/implementation/VOLUME-ENDPOINT-BINDINGS.md). Only the trusted
/// adapter chooses it, from the ingress a request arrived on (I1); no body
/// field, request ID, token or object number selects or widens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Today's behaviour: every operation of the domain.
    Full,
    /// Export portal: the non-mutating operations only (4.1).
    ReadOnly,
    /// Restore portal: reads plus creation under the state rules of 4.2. The
    /// identifier is issued by `Service::open_create_only`.
    CreateOnly(u32),
    /// Document app `n`: the one document of its live grant, nothing without
    /// one (4.4). The number is the app that the kernel-stamped sender names.
    Object(usize),
}

/// The domain and binding of a message on `ingress` from the kernel-stamped
/// `sender` (I1); `None` when nobody may send there under that number.
/// `clients` holds the client of each domain's ingress. Document apps send on
/// `APP_INGRESS` and always work on domain 0; 0 in `apps` is an app that this
/// image does not have.
pub fn identify(
    ingress: usize,
    sender: u64,
    clients: &[u64; DOMAINS],
    apps: &[u64; DOCUMENT_APPS],
) -> Option<(usize, Binding)> {
    if sender == 0 {
        return None;
    }
    // Before the clients, so that the number of an app never gives `Full`.
    if let Some(app) = apps.iter().position(|app| *app == sender) {
        return (ingress == APP_INGRESS).then_some((0, Binding::Object(app)));
    }
    (clients.get(ingress) == Some(&sender)).then_some((ingress, Binding::Full))
}

/// The process that sends from `place`, a document app or `FILES`; 0 when the last one
/// ended. `None` for any other place.
pub fn sender_of<'a>(
    place: usize,
    clients: &'a mut [u64; DOMAINS],
    apps: &'a mut [u64; DOCUMENT_APPS],
) -> Option<&'a mut u64> {
    if place == wire::FILES {
        clients.first_mut()
    } else {
        apps.get_mut(place)
    }
}

/// Accept `sender`, the number that the kernel gives for the new process of `place`
/// (5.3). Only a place whose last process ended can take one. Again true for the same
/// number, because init repeats a request that got no answer.
pub fn accept(
    place: usize,
    sender: u64,
    clients: &mut [u64; DOMAINS],
    apps: &mut [u64; DOCUMENT_APPS],
) -> bool {
    let known = clients.contains(&sender) || apps.contains(&sender);
    match sender_of(place, clients, apps) {
        _ if sender == 0 => false,
        Some(held) if *held == 0 && !known => {
            *held = sender;
            true
        }
        held => held.is_some_and(|held| *held == sender),
    }
}

/// The ingress that the document apps share with init. The kernel keeps a
/// place in the queue for each sender (ADR-QUEUE-SHARE-20261223), so an app
/// that sends without pause cannot keep init out.
pub const APP_INGRESS: usize = 1;

/// The right of one document app on one object of domain 0 (3.4). It lives
/// only in memory, so it never outlives this service instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grant {
    /// From the same never-reused counter as the `CreateOnly` identifiers.
    id: u32,
    object: usize,
    /// The one that Files named; a save does not change it.
    revision: u64,
    write: bool,
}

/// The documents that one app can hold: the one that it still saves and the next.
const GRANTS: usize = 2;

/// Simultaneously live `CreateOnly` bindings: 2 in total (3.2).
pub const CREATE_ONLY_BINDINGS: usize = 2;

/// The non-mutating operations this build serves (4.1). An allow-list: a
/// code added later is refused until it is classified here (I5).
const fn reads(operation: u16) -> bool {
    matches!(
        operation,
        wire::STAT
            | wire::READ
            | wire::LIST
            | wire::COLLECTION_STAT
            | wire::DOMAIN_STAT
            | wire::VERSION_STAT
    ) || cfg!(feature = "l2-install") && operation == wire::PROVENANCE_STAT
        || cfg!(feature = "content-search") && operation == wire::SEARCH
}

/// The operation class of a binding (3.3 step 2), a pure function of the
/// operation code: `true` when the binding may send the operation at all.
/// For `CreateOnly` the state rules of 4.2 still apply afterwards; the
/// identifier is not checked here.
pub const fn permitted(binding: Binding, operation: u16) -> bool {
    match binding {
        Binding::Full => true,
        Binding::ReadOnly => reads(operation),
        Binding::CreateOnly(_) => {
            reads(operation)
                || matches!(
                    operation,
                    wire::BEGIN
                        | wire::APPEND
                        | wire::COMMIT
                        | wire::ABORT
                        | wire::META
                        | wire::COLLECTION
                )
                || cfg!(feature = "l2-install")
                    && matches!(
                        operation,
                        wire::INSTALL_BEGIN
                            | wire::INSTALL_APPEND
                            | wire::INSTALL_COMMIT
                            | wire::INSTALL_COLLECTION
                    )
        }
        Binding::Object(_) => matches!(
            operation,
            wire::STAT
                | wire::READ
                | wire::BEGIN
                | wire::APPEND
                | wire::COMMIT
                | wire::ABORT
                | wire::END_GRANT
        ),
    }
}

/// Operations that continue or end a staged session (4.2 session rule).
const fn continues(operation: u16) -> bool {
    matches!(
        operation,
        wire::APPEND | wire::COMMIT | wire::ABORT | wire::INSTALL_APPEND | wire::INSTALL_COMMIT
    )
}

/// What one `CreateOnly` binding did to one slot of its domain (3.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rights {
    /// Set by every own COMMIT or INSTALL_COMMIT; permits META.
    created: bool,
    /// Assigned per own COMMIT; permits a further BEGIN on a present slot.
    fresh: bool,
    /// Entry revision after the own last COMMIT, INSTALL_COMMIT or META.
    last: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CreateOnly {
    id: u32,
    domain: usize,
    slots: [Rights; PER_DOMAIN],
}

struct Cache {
    valid: bool,
    object: usize,
    version: u64,
    chunk: usize,
    bytes: [u8; CHUNK],
}

/// Monotonic evidence counters; they describe this instance only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub commits: u64,
    pub data_sectors: u64,
    pub table_writes: u64,
    pub flushes: u64,
    pub read_sectors: u64,
    pub chunk_allocations: u64,
    pub rejected: u64,
    pub aborted_sessions: u64,
    pub unknown: u64,
    pub transactions: u64,
    pub restores: u64,
}

/// Replacement objects/collections of one atomic commit.
struct Patch {
    objects: [(usize, Entry); TRANSACT_MAX],
    count: usize,
    collections: Option<[Collection; LEGACY_DOMAINS * COLLECTIONS]>,
    /// Minimum table version of the published copy (0 = keep the current).
    format: u16,
}

impl Patch {
    const fn new() -> Self {
        Self {
            objects: [(0, Entry::EMPTY); TRANSACT_MAX],
            count: 0,
            collections: None,
            format: 0,
        }
    }
    fn one(object: usize, entry: Entry) -> Self {
        let mut patch = Self::new();
        patch.push(object, entry);
        patch
    }
    fn push(&mut self, object: usize, entry: Entry) {
        self.objects[self.count] = (object, entry);
        self.count += 1;
    }
}

/// What a large volume needs besides its table.
#[derive(Clone, Copy)]
struct Large {
    sectors: u64,
    /// The random number for a volume that is not made yet.
    volume: Volume,
    /// Records of which the last state cannot be read now.
    unread: [bool; PER_DOMAIN],
}

pub struct Service {
    epoch: u64,
    /// The table of every version. On a large volume (table v7) its entries of domain 0 are a
    /// copy of the first eight records, without blocks, and the root never holds them.
    store: Store,
    large: Option<Large>,
    // One extra personal document across consecutive READs. Zero is never an extra ID.
    extra: (usize, Entry),
    /// The content of the save in domain 0 of a large volume; `sessions` has the rest.
    upload: Upload,
    sessions: [Option<Staged>; DOMAINS],
    cache: Cache,
    read_only: bool,
    format_initialized: bool,
    /// The damaged copy could not be retired yet; no save before it is.
    retire_first: bool,
    /// Something else uses the device (#1209, #1623): the scope is then never
    /// written, and no request gets an answer from it.
    refused: Option<Status>,
    /// See `expect_volume`.
    expected: bool,
    admission_checked: bool,
    /// `Store::epoch` when the upload of each domain began. A drive may drop
    /// every earlier write when a flush fails.
    begun: [u64; DOMAINS],
    uncertain: bool,
    // Separate counters avoid revealing another domain's upload activity.
    next_upload_token: [u32; DOMAINS],
    /// Live `CreateOnly` bindings; identifiers are never reused (3.1).
    bindings: [Option<CreateOnly>; CREATE_ONLY_BINDINGS],
    /// The live grant of each document app.
    grants: [[Option<Grant>; GRANTS]; DOCUMENT_APPS],
    /// The document apps and Files that ended, as init reported. Nothing starts
    /// them again yet; the step that will (5.3) clears the mark.
    ended: [bool; DOCUMENT_APPS + 1],
    next_binding: u32,
    pub counters: Counters,
}

fn reply(
    request: &Header,
    epoch: u64,
    revision: u64,
    aux: u64,
    count: u32,
    data: &[u8],
) -> [u8; SIZE] {
    let mut h = Header::new(request.operation, request.request_id, epoch, request.object);
    h.revision = revision;
    h.aux = aux;
    h.count = count;
    h.length = data.len() as u32;
    wire::encode(&h, data)
}

type Outcome = Result<[u8; SIZE], (Status, u64)>;

/// A certain device abort is Io, except a quarantined lane (-24), which the
/// caller must see as terminal. Paths with an unknowable outcome stay Unknown.
fn device(status: Status) -> Status {
    if status == Status::Quarantined {
        status
    } else {
        Status::Io
    }
}

/// A record of a large volume as the entry that the messages describe.
fn view(record: &Record) -> Entry {
    let version = |version: &page::Version| Version {
        revision: version.revision,
        length: version.length as usize,
        name_length: version.name_length,
        name: version.name,
        content_sum: version.content_sum,
        origin: version.origin,
        ..Version::EMPTY
    };
    Entry {
        revision: record.revision,
        request_id: record.request_id,
        created: record.created,
        modified: record.modified,
        tags: record.tags,
        kind: record.kind,
        present: record.present,
        collection: record.collection,
        history_count: record.history_count,
        current: version(&record.current),
        history: core::array::from_fn(|slot| version(&record.history[slot])),
        installed: record.installed,
        origin_revision: record.origin_revision,
        origin_created: record.origin_created,
        origin_modified: record.origin_modified,
    }
}

impl Service {
    /// For a program that keeps its service in static memory; `start` comes first.
    pub const EMPTY: Self = Self::with(0, Table::EMPTY, true, false);

    pub fn start(&mut self, epoch: u64, read_only: bool) {
        (self.epoch, self.read_only) = (epoch, read_only);
    }

    pub fn new(epoch: u64, table: Table, read_only: bool) -> Self {
        let format_initialized = table.generation != 0;
        Self::with(epoch, table, read_only, format_initialized)
    }

    const fn with(epoch: u64, table: Table, read_only: bool, format_initialized: bool) -> Self {
        Self {
            epoch,
            store: Store::with(table),
            large: None,
            extra: (0, Entry::EMPTY),
            upload: Upload::NONE,
            sessions: [None; DOMAINS],
            cache: Cache {
                valid: false,
                object: 0,
                version: 0,
                chunk: 0,
                bytes: [0; CHUNK],
            },
            read_only,
            format_initialized,
            retire_first: false,
            refused: None,
            expected: false,
            admission_checked: false,
            begun: [0; DOMAINS],
            uncertain: false,
            next_upload_token: [1; DOMAINS],
            bindings: [None; CREATE_ONLY_BINDINGS],
            grants: [[None; GRANTS]; DOCUMENT_APPS],
            ended: [false; DOCUMENT_APPS + 1],
            next_binding: 1,
            counters: Counters {
                commits: 0,
                data_sectors: 0,
                table_writes: 0,
                flushes: 0,
                read_sectors: 0,
                chunk_allocations: 0,
                rejected: 0,
                aborted_sessions: 0,
                unknown: 0,
                transactions: 0,
                restores: 0,
            },
        }
    }

    /// Recover the durable table, decoded directly into the new service
    /// rather than through a separate table value. (This avoids one table
    /// copy; the native stack budget is still set by the whole binary.)
    ///
    /// A writable instance flushes before it serves any request: the chosen
    /// copy may so far exist only in the device cache, while later commits
    /// may free chunks that the other, fallback copy still references. If
    /// that flush fails, the instance does not start; after a reset of the disk the
    /// copy is read again first, and may then still count. In the system domain
    /// such a chunk is wiped, so the fallback copy no longer leads to the
    /// earlier content of a record there (ADR-SYSTEM-DOMAIN-WIPE-20261222).
    pub fn recover(epoch: u64, read_only: bool, disk: &mut impl Disk) -> Result<Self, Status> {
        let mut service = Self::new(epoch, Table::EMPTY, read_only);
        service.mount(disk)?;
        Ok(service)
    }

    /// `recover` in place, for a caller on a bounded stack that must hold a
    /// single `Service`: call it once on a fresh `new(.., Table::EMPTY, ..)`.
    /// On error the instance is uncertain and refuses every request.
    pub fn mount(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        self.mount_scoped(disk, VOLUME_SECTORS)
    }

    /// Refuse the device with this answer to every request: `Foreign` when its head
    /// is not blank (`foreign::head`), `Io` when the head could not be read. Call
    /// before `mount_scoped`. No volume has a byte there, so a scope with the
    /// format marker is refused too: a partition table came later, and its
    /// entries can lie where the next commit writes.
    pub fn refuse(&mut self, status: Status) {
        self.refused = Some(status);
    }

    /// Call before mounting when this scope held a volume earlier in this boot: a
    /// blank one is then `Corrupt`, and nothing writes a new volume over it.
    pub fn expect_volume(&mut self) {
        self.expected = true;
    }

    /// Whether the scope holds a volume. A blank one becomes a volume with the first write.
    pub fn holds_volume(&self) -> bool {
        self.format_initialized
    }

    /// True when every request gets the same refusal.
    pub fn refused(&self) -> bool {
        self.refused.is_some()
    }

    /// `mount` for a disk scope of `sectors` (see
    /// `table::recover_with_state_scoped`); `mount` keeps the v2 scope.
    pub fn mount_scoped(&mut self, disk: &mut impl Disk, sectors: u64) -> Result<(), Status> {
        self.mount_checked(disk, sectors, false).map(|_| ())
    }

    /// `mount_scoped` for a caller that has classified the device head
    /// (#1209): a scope that holds data but was never ours
    /// (`table::Recovered::Unclaimed`) is refused, so nothing is written,
    /// instead of failing as `Corrupt`. True when the scope is unclaimed.
    pub fn mount_or_refuse(&mut self, disk: &mut impl Disk, sectors: u64) -> Result<bool, Status> {
        self.mount_checked(disk, sectors, true)
    }

    fn mount_checked(
        &mut self,
        disk: &mut impl Disk,
        sectors: u64,
        refuse_unclaimed: bool,
    ) -> Result<bool, Status> {
        if self.refused.is_some() {
            // A disk that does not answer has failed; it is not one of somebody else.
            disk.read(0, &mut [0; SECTOR])?;
            self.admission_checked = true;
            return Ok(false);
        }
        self.cache.valid = false;
        let expected = self.expected;
        let buffer = &mut self.cache.bytes;
        let mut read = || table::recover_or_unclaimed(disk, &mut self.store.table, sectors, buffer);
        // The bytes can have been read wrongly once. Only what is wrong twice is
        // given up below.
        let recovered = read().and_then(|recovered| match recovered {
            table::Recovered::Mounted {
                change_lost: true, ..
            } => read(),
            recovered => Ok(recovered),
        });
        let mounted = recovered.and_then(|recovered| {
            let initialized = match recovered {
                table::Recovered::Mounted {
                    initialized: false, ..
                } if expected => return Err(Status::Corrupt),
                table::Recovered::Mounted {
                    initialized,
                    change_lost,
                } => {
                    self.store.change_lost = change_lost;
                    initialized
                }
                table::Recovered::Unclaimed if refuse_unclaimed => return Ok(None),
                table::Recovered::Unclaimed | table::Recovered::Unfinished => {
                    return Err(Status::Corrupt)
                }
            };
            if !self.read_only {
                // An error must not close the documents: the next save tries again.
                self.retire_first = self.store.change_lost
                    && table::retire(disk, 1 - Table::slot(self.store.table.generation)).is_err();
                let mut flushed = self.flush(disk);
                // The disk was reset while the tables were read, so what they said may be
                // gone. The chosen copy counts when it is still there after the reset. Not
                // after a flush that failed: a drive may still show what it lost.
                if flushed == Err(Status::Stale) && self.store.table.generation != 0 {
                    // The write of `retire` may be gone too. Not again here: it reads the
                    // damaged copy, and that can be what resets the disk.
                    self.retire_first = self.store.change_lost;
                    table::read_again(disk, &mut self.store.table, &mut self.cache.bytes)?;
                    flushed = self.flush(disk);
                }
                flushed.map_err(device)?;
            }
            self.wipe_unused(disk);
            Ok(Some(initialized))
        });
        match mounted {
            Ok(found) => {
                // Unclaimed: no flush happened above, and none may follow.
                self.refused = found.is_none().then_some(Status::Foreign);
                self.format_initialized = found.unwrap_or(false);
                self.admission_checked = true;
                Ok(found.is_none())
            }
            Err(status) => {
                self.uncertain = true;
                Err(status)
            }
        }
    }

    /// Mount a range with table v7. An empty one is made with the number `volume` by the first
    /// change. `true`: the range holds something else and is refused.
    pub fn mount_large(
        &mut self,
        disk: &mut impl Disk,
        sectors: u64,
        volume: Volume,
    ) -> Result<bool, Status> {
        if self.refused.is_some() {
            return self.mount_checked(disk, sectors, true);
        }
        self.cache.valid = false;
        self.admission_checked = true;
        self.extra.0 = 0;
        self.large = Some(Large {
            sectors,
            volume,
            unread: [false; PER_DOMAIN],
        });
        match self.store.open(disk, sectors, self.read_only) {
            Ok(()) => {
                self.format_initialized = true;
                self.repair_large(disk);
                // A newer root that cannot be read now may name what looks unused.
                if !self.uncertain && self.store.health() != Health::Damaged {
                    self.wipe_unused(disk);
                }
                Ok(false)
            }
            // A blank range or an interrupted first format cannot replace
            // a volume mounted earlier in this boot.
            Err(Status::NotFound) if self.expected => {
                self.uncertain = true;
                Err(Status::Corrupt)
            }
            Err(Status::NotFound) => Ok(false),
            Err(Status::Foreign) => {
                self.refused = Some(Status::Foreign);
                Ok(true)
            }
            Err(status) => {
                self.uncertain = true;
                Err(status)
            }
        }
    }

    /// Repair a large volume that asks for it, and take over its records. What cannot be
    /// repaired now stays readable, and changes are refused.
    fn repair_large(&mut self, disk: &mut impl Disk) {
        let Some(large) = self.large else { return };
        for _ in 0..4 {
            match self.store.health() {
                // A root that does not read back, or a clean-up after an answered removal.
                Health::Uncertain => {
                    if self
                        .store
                        .open(disk, large.sectors, self.read_only)
                        .is_err()
                    {
                        self.uncertain = true;
                        return;
                    }
                }
                Health::Damaged if !self.read_only => {
                    let _ = self.store.repair(disk, &mut [[0; CHUNK]; 2], false);
                }
                _ => break,
            }
        }
        self.uncertain |= self.store.health() == Health::Uncertain;
        self.sessions[0] = None;
        for object in 0..PER_DOMAIN {
            self.refresh(object, disk);
        }
    }

    /// Take over the record of a document after it changed.
    fn refresh(&mut self, object: usize, disk: &mut impl Disk) {
        self.cache.valid = false;
        self.extra.0 = 0;
        if object >= PER_DOMAIN {
            return;
        }
        let record = self.large_entry(object, disk);
        if let Some(large) = &mut self.large {
            large.unread[object] = record.is_err();
        }
        self.store.table.entries[object] = record.unwrap_or(Entry::EMPTY);
    }

    fn large_entry(&mut self, object: usize, disk: &mut impl Disk) -> Result<Entry, Status> {
        // Without a repair an older state is all there is to rescue.
        let record = if self.read_only {
            self.store
                .record(disk, object as u32)
                .map(|(record, _)| record)
        } else {
            self.store.current_record(disk, object as u32)
        };
        record.map(|record| view(&record))
    }

    fn documents(&self, domain: usize, binding: Binding) -> u32 {
        if self.is_large(domain) && matches!(binding, Binding::Full) && self.refused.is_none() {
            self.store.layout().documents
        } else {
            crate::OBJECTS as u32
        }
    }

    fn document(&mut self, object: usize, disk: &mut impl Disk) -> Result<&Entry, (Status, u64)> {
        if object < crate::OBJECTS {
            return self.entry(object);
        }
        if self.extra.0 != object {
            let entry = if self.format_initialized {
                self.large_entry(object, disk)
                    .map_err(|_| (Status::Io, 0))?
            } else {
                Entry::EMPTY
            };
            self.extra = (object, entry);
        }
        Ok(&self.extra.1)
    }

    fn is_large(&self, domain: usize) -> bool {
        self.large.is_some() && domain == 0
    }

    /// The answer after the store refused a change or lost its outcome.
    fn store_failed(&mut self, status: Status, disk: &mut impl Disk) -> (Status, u64) {
        self.uncertain |= status == Status::Unknown;
        if !self.uncertain && self.store.health() == Health::Damaged {
            // Only this session knows what does not agree, so it is repaired now.
            self.repair_large(disk);
        }
        let known = matches!(
            status,
            Status::Unknown
                | Status::Corrupt
                | Status::Full
                | Status::Invalid
                | Status::NotFound
                | Status::Range
                | Status::Stale
        );
        (if known { status } else { device(status) }, 0)
    }

    /// The state of an object, unless its record cannot be read.
    // shortcut: LIST and SEARCH leave such a document out, and STAT says `Io`. The status
    // answer of the messages for many documents will count them.
    fn entry(&self, object: usize) -> Result<&Entry, (Status, u64)> {
        match self.large {
            Some(large) if large.unread.get(object) == Some(&true) => Err((Status::Io, 0)),
            _ => Ok(&self.store.table.entries[object]),
        }
    }

    /// Changes of documents of a large volume that write no content.
    fn change(
        &mut self,
        edits: &[(u32, u64, Edit)],
        request_id: u64,
        disk: &mut impl Disk,
    ) -> Result<u64, (Status, u64)> {
        if !self.format_initialized {
            return Err((Status::NotFound, 0));
        }
        let before = self.store.table.generation;
        let result = self.store.change(disk, edits, request_id);
        // A removal of more than one step can fail after its first one.
        if self.store.table.generation != before {
            for (document, ..) in edits {
                self.refresh(*document as usize, disk);
            }
        }
        let revision = result.map_err(|status| self.store_failed(status, disk))?;
        self.counters.commits += 1;
        Ok(revision)
    }

    pub fn table(&self) -> &Table {
        self.store.table()
    }
    pub fn uncertain(&self) -> bool {
        self.uncertain
    }
    /// The staged upload of `domain` (None while an install is staged).
    pub fn session(&self, domain: usize) -> Option<&Session> {
        match &self.sessions[domain] {
            Some(Staged::Upload(session)) => Some(session),
            _ => None,
        }
    }
    pub fn staged(&self, domain: usize) -> Option<&Staged> {
        self.sessions[domain].as_ref()
    }

    /// Handle one already sender-authenticated request. `domain` must come from
    /// the kernel-bound endpoint the request arrived on, never from the body.
    pub fn handle(&mut self, domain: usize, body: &[u8; SIZE], disk: &mut impl Disk) -> [u8; SIZE] {
        self.handle_bound(domain, Binding::Full, body, disk)
    }

    /// `handle` for an ingress with an explicit `binding`, which the trusted
    /// adapter derives from that ingress exactly like `domain` (I1).
    pub fn handle_bound(
        &mut self,
        domain: usize,
        binding: Binding,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> [u8; SIZE] {
        assert!(domain < DOMAINS);
        if let Ok(request) =
            wire::validate_for_volume(body, self.epoch, domain, self.documents(domain, binding))
        {
            // Binding class, identifier and session rule (3.3 steps 2-3)
            // before every pre-check below and before any session is taken.
            if let Err(status) = self.admit(domain, binding, &request) {
                self.counters.rejected += 1;
                return wire::error_reply(&request, self.epoch, status, 0);
            }
            // Legacy callers cannot replace, append, commit or cancel an active
            // token-bound upload, even with a colliding request ID/revision.
            if matches!(
                request.operation,
                wire::BEGIN
                    | wire::APPEND
                    | wire::COMMIT
                    | wire::ABORT
                    | wire::INSTALL_BEGIN
                    | wire::INSTALL_APPEND
                    | wire::INSTALL_COMMIT
            ) && !self.uncertain
                && self.sessions[domain]
                    .as_ref()
                    .is_some_and(|s| s.upload_token() != 0)
            {
                self.counters.rejected += 1;
                return wire::error_reply(&request, self.epoch, Status::Busy, 0);
            }
        }
        self.handle_inner(domain, binding, body, disk)
    }

    /// v7 entry point. `principal` MUST come from the kernel-delivered sender
    /// of the already domain-authorized ingress, never the untrusted payload.
    /// One domain retains its existing single staged upload. A second BEGIN
    /// is Busy; it cannot silently replace another editor's name/content.
    pub fn handle_for(
        &mut self,
        domain: usize,
        principal: u64,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> [u8; SIZE] {
        self.handle_for_bound(domain, principal, Binding::Full, body, disk)
    }

    /// `handle_for` for an ingress with an explicit `binding` (I1).
    pub fn handle_for_bound(
        &mut self,
        domain: usize,
        principal: u64,
        binding: Binding,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> [u8; SIZE] {
        use crate::upload;
        assert!(domain < DOMAINS);
        let (request, token, canonical) = match upload::validate_for_volume(
            body,
            self.epoch,
            domain,
            self.documents(domain, binding),
        ) {
            Ok(parts) => parts,
            Err(status) => {
                self.counters.rejected += 1;
                return upload::wrap(
                    wire::error_reply(&wire::header(body), self.epoch, status, 0),
                    upload::token(body),
                );
            }
        };
        let epoch = self.epoch;
        let rejected = |status| upload::wrap(wire::error_reply(&request, epoch, status, 0), token);
        // 3.3 steps 2-3: before the principal, `uncertain`, staged-session
        // and Quota checks below.
        if let Err(status) = self.admit(domain, binding, &request) {
            self.counters.rejected += 1;
            return rejected(status);
        }
        if principal == 0 {
            self.counters.rejected += 1;
            return rejected(Status::Access);
        }
        if self.uncertain {
            return rejected(Status::Unknown);
        }
        if matches!(request.operation, wire::BEGIN | wire::INSTALL_BEGIN) {
            if self.sessions[domain].is_some() {
                self.counters.rejected += 1;
                return rejected(Status::Busy);
            }
            // Tokens are never reused, so the upper half stays with Files.
            let last = match binding {
                Binding::Object(_) => u32::MAX / 2,
                _ => u32::MAX - 1,
            };
            let issued = self.next_upload_token[domain];
            if issued > last {
                self.counters.rejected += 1;
                return rejected(Status::Quota);
            }
            let response = self.handle_inner(domain, binding, &canonical, disk);
            if wire::header(&response).status != Status::Ok as i32 {
                return upload::wrap(response, 0);
            }
            self.next_upload_token[domain] = issued + 1;
            self.sessions[domain]
                .as_mut()
                .expect("successful BEGIN stages a session")
                .bind(principal, issued);
            return upload::wrap(response, issued);
        }
        if continues(request.operation)
            && !self.sessions[domain]
                .as_ref()
                .is_some_and(|s| s.principal() == principal && s.upload_token() == token)
        {
            self.counters.rejected += 1;
            return rejected(Status::Access);
        }
        upload::wrap(self.handle_inner(domain, binding, &canonical, disk), token)
    }

    /// Trusted adapter only, never a wire operation: issue a new `CreateOnly`
    /// identifier for `domain` with no rights yet (3.2). `Busy` when
    /// `CREATE_ONLY_BINDINGS` are live or the counter would wrap; identifiers
    /// are never reused within this instance.
    pub fn open_create_only(&mut self, domain: usize) -> Result<u32, Status> {
        assert!(domain < DOMAINS);
        let Some(free) = self.bindings.iter().position(Option::is_none) else {
            return Err(Status::Busy);
        };
        let Some(next) = self.next_binding.checked_add(1) else {
            return Err(Status::Busy);
        };
        let id = self.next_binding;
        self.next_binding = next;
        self.bindings[free] = Some(CreateOnly {
            id,
            domain,
            slots: [Rights::default(); PER_DOMAIN],
        });
        Ok(id)
    }

    /// Trusted adapter only: end a `CreateOnly` binding. Every session begun
    /// under `id` is discarded (counted like `detach`) and its rights are
    /// forgotten. Idempotent; returns the number of discarded sessions.
    pub fn end_binding(&mut self, id: u32) -> usize {
        if id == 0 {
            return 0;
        }
        let mut discarded = 0;
        for staged in &mut self.sessions {
            if staged.as_ref().is_some_and(|s| s.binding() == id) {
                *staged = None;
                self.counters.aborted_sessions += 1;
                discarded += 1;
            }
        }
        for live in &mut self.bindings {
            if live.as_ref().is_some_and(|b| b.id == id) {
                *live = None;
            }
        }
        discarded
    }

    /// GRANT, admitted only from Files: give document app `app` the right to read, and
    /// with `write` also to save, `object` of domain 0 as it is at `revision`
    /// (3.4). It replaces the app's grant on the same document and discards its
    /// staged upload. An app can hold `GRANTS`, so that it can save one document while
    /// the next one waits; one more is `Busy`. A refusal changes nothing.
    pub fn grant(
        &mut self,
        app: usize,
        object: usize,
        revision: u64,
        write: bool,
    ) -> Result<(), Status> {
        // Domain 0 holds the person's documents. Settings and protected
        // projects are never opened through a grant. A request that an ended app
        // left in the queue must not count.
        if app >= DOCUMENT_APPS || object >= PER_DOMAIN || self.ended[app] {
            return Err(Status::Access);
        }
        if self.uncertain {
            return Err(Status::Unknown);
        }
        let entry = self.entry(object).map_err(|(status, _)| status)?;
        if !entry.present {
            return Err(Status::NotFound);
        }
        if entry.revision != revision {
            return Err(Status::Stale);
        }
        let held = &self.grants[app];
        let place = held
            .iter()
            .position(|held| held.is_some_and(|held| held.object == object))
            .or_else(|| held.iter().position(Option::is_none))
            .ok_or(Status::Busy)?;
        let id = self.next_binding;
        self.next_binding = id.checked_add(1).ok_or(Status::Busy)?;
        self.end_grants(app, |held| held.object == object);
        self.grants[app][place] = Some(Grant {
            id,
            object,
            revision,
            write,
        });
        Ok(())
    }

    /// END_GRANT without a document: end every grant of `app` and discard its
    /// staged upload. Idempotent.
    pub fn end_grant(&mut self, app: usize) {
        self.end_grants(app, |_| true);
    }

    fn end_grants(&mut self, app: usize, which: impl Fn(&Grant) -> bool) {
        for place in 0..GRANTS {
            let held = self.grants.get_mut(app).map(|held| &mut held[place]);
            if let Some(grant) = held.and_then(|held| held.take_if(|held| which(held))) {
                self.end_binding(grant.id);
            }
        }
    }

    fn granted(&self, app: usize, object: u64) -> Option<Grant> {
        let mut held = self.grants.get(app)?.iter().flatten();
        held.find(|held| held.object as u64 == object).copied()
    }

    /// A grant ends with its document: a new document in the same slot needs
    /// a new grant.
    fn end_grants_of_deleted(&mut self) {
        let present = self
            .store
            .table
            .entries
            .each_ref()
            .map(|entry| entry.present);
        for app in 0..DOCUMENT_APPS {
            self.end_grants(app, |held| !present[held.object]);
        }
    }

    /// The live `CreateOnly` binding `id` of `domain` (I5), by position.
    fn create_only(&self, domain: usize, id: u32) -> Option<usize> {
        self.bindings
            .iter()
            .position(|b| b.as_ref().is_some_and(|b| b.id == id && b.domain == domain))
    }

    /// 3.3 steps 2 and 3. Uses no table, cache or disk state; only the
    /// session slot of `domain`, which a `Full` BEGIN may replace (4.3).
    fn admit(&mut self, domain: usize, binding: Binding, request: &Header) -> Result<(), Status> {
        let operation = request.operation;
        if !permitted(binding, operation) {
            return Err(Status::Access);
        }
        let owner = self.sessions[domain].as_ref().map(Staged::binding);
        match binding {
            Binding::ReadOnly => Ok(()),
            Binding::CreateOnly(id) => {
                if self.create_only(domain, id).is_none() {
                    return Err(Status::Access);
                }
                match operation {
                    // Never replace a session: Busy before anything is taken.
                    wire::BEGIN | wire::INSTALL_BEGIN | wire::INSTALL_COLLECTION
                        if owner.is_some_and(|owner| owner != id) =>
                    {
                        Err(Status::Busy)
                    }
                    // Access also without a session: hides another's (I6).
                    operation if continues(operation) && owner != Some(id) => Err(Status::Access),
                    _ => Ok(()),
                }
            }
            // An app can give up its own right, and nobody else's.
            Binding::Object(app) if operation == wire::END_GRANT => {
                if request.aux == app as u64 {
                    Ok(())
                } else {
                    Err(Status::Access)
                }
            }
            Binding::Object(app) => {
                let Some(grant) = self.granted(app, request.object) else {
                    return Err(Status::Access);
                };
                let own = owner == Some(grant.id);
                let writes = operation == wire::BEGIN || continues(operation);
                if writes && !grant.write
                    // Older versions are not part of the opened document.
                    || operation == wire::READ && request.name_length != 0
                    || continues(operation) && !own
                {
                    return Err(Status::Access);
                }
                if operation == wire::BEGIN && owner.is_some() && !own {
                    return Err(Status::Busy);
                }
                Ok(())
            }
            // What Files left in its queue; a BEGIN would keep the apps out.
            Binding::Full if domain == 0 && self.ended[wire::FILES] => Err(Status::Access),
            // Only Files opens a document in an app; Files and init (the
            // client of domain 1) end that right.
            Binding::Full
                if operation == wire::GRANT && domain != 0
                    || operation == wire::END_GRANT && domain >= LEGACY_DOMAINS =>
            {
                Err(Status::Access)
            }
            Binding::Full => {
                let foreign = owner.is_some_and(|owner| owner != 0);
                let app = self
                    .grants
                    .iter()
                    .flatten()
                    .flatten()
                    .any(|g| owner == Some(g.id));
                if operation == wire::BEGIN && foreign
                    || matches!(operation, wire::INSTALL_BEGIN | wire::INSTALL_COLLECTION) && app
                {
                    // Neither a portal nor an app can block the owner's
                    // endpoint (4.3).
                    self.sessions[domain] = None;
                    self.counters.aborted_sessions += 1;
                } else if continues(operation) && foreign {
                    return Err(Status::Access);
                }
                Ok(())
            }
        }
    }

    /// The create-only state rules of 4.2 (3.3 step 5), checked before the
    /// operation's own state checks. A refusal changes nothing.
    fn create_only_rule(&self, domain: usize, id: u32, request: &Header) -> Result<(), Status> {
        let rights = match self.create_only(domain, id) {
            Some(index) => self.bindings[index]
                .as_ref()
                .map_or(Rights::default(), |b| {
                    b.slots[request.object as usize - domain * PER_DOMAIN]
                }),
            None => return Err(Status::Access),
        };
        let entry = &self.store.table.entries[request.object as usize];
        let allowed = match request.operation {
            // COMMIT re-checks the BEGIN rule (defence in depth, 4.2).
            wire::BEGIN | wire::COMMIT => {
                if rights.created {
                    entry.revision == rights.last && (!entry.present || rights.fresh)
                } else {
                    !entry.present
                }
            }
            wire::META => rights.created && entry.present && entry.revision == rights.last,
            // Creation only: no rename, no removal, no present collection.
            wire::COLLECTION => {
                request.name_length != 0
                    && !self
                        .store
                        .table
                        .collection(domain, request.aux as usize)
                        .present
            }
            _ => true,
        };
        if allowed {
            Ok(())
        } else {
            Err(Status::Access)
        }
    }

    /// A save through a grant keeps the stored name (4.4); renaming stays with
    /// Files. A stale revision passes, so that BEGIN reports the conflict.
    fn object_rule(&self, request: &Header, body: &[u8; SIZE]) -> Result<(), Status> {
        let entry = &self.store.table.entries[request.object as usize];
        let current = &entry.current;
        if request.operation == wire::BEGIN
            && entry.revision == request.revision
            && wire::data(body, request.name_length as usize)
                != &current.name[..current.name_length]
        {
            return Err(Status::Access);
        }
        Ok(())
    }

    /// After a successful create-only or grant request: tag a newly staged
    /// session with its binding (I4) and record the slot rights (3.2), which
    /// only a create-only binding has.
    fn record(&mut self, domain: usize, id: u32, request: &Header) {
        let object = request.object as usize;
        let revision = self.store.table.entries[object].revision;
        if matches!(request.operation, wire::BEGIN | wire::INSTALL_BEGIN) {
            if let Some(staged) = self.sessions[domain].as_mut() {
                staged.set_binding(id);
            }
            return;
        }
        let Some(index) = self.create_only(domain, id) else {
            return;
        };
        let Some(binding) = self.bindings[index].as_mut() else {
            return;
        };
        let rights = &mut binding.slots[object - domain * PER_DOMAIN];
        match request.operation {
            wire::COMMIT => {
                // Assigned, not accumulated (3.2).
                rights.fresh =
                    request.revision == 0 || rights.fresh && request.revision == rights.last;
                rights.created = true;
                rights.last = revision;
            }
            wire::INSTALL_COMMIT => {
                rights.created = true;
                rights.fresh = true;
                rights.last = revision;
            }
            wire::META => rights.last = revision,
            _ => {}
        }
    }

    /// Trusted adapter/supervisor notification only, never a wire operation.
    /// End every staged upload of a requester proven dead, or after ALL its
    /// service grants have been authoritatively retired. Retirement of one old
    /// endpoint alone is insufficient: it could cancel a newer upload from the
    /// same living principal. Tokens are not reset/reused.
    /// Native owner-death event wiring is a separate integration requirement.
    pub fn detach(&mut self, principal: u64) -> usize {
        let mut detached = 0;
        for staged in &mut self.sessions {
            if staged
                .as_ref()
                .is_some_and(|s| s.upload_token() != 0 && s.principal() == principal)
            {
                *staged = None;
                self.counters.aborted_sessions += 1;
                detached += 1;
            }
        }
        detached
    }

    /// From the trusted adapter, or for Files from init (END_GRANT): the one
    /// client of `domain` has ended (5.3). Its unfinished save did not happen, also one without an
    /// upload token. Rights of document apps and restore bindings have ends of
    /// their own. Idempotent; `true` when a save was discarded.
    pub fn end_client(&mut self, domain: usize) -> bool {
        let staged = self.sessions.get_mut(domain);
        let ended = staged.and_then(|s| s.take_if(|s| s.binding() == 0));
        self.counters.aborted_sessions += u64::from(ended.is_some());
        ended.is_some()
    }

    fn handle_inner(
        &mut self,
        domain: usize,
        binding: Binding,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> [u8; SIZE] {
        assert!(domain < DOMAINS);
        let request = match wire::validate_for_volume(
            body,
            self.epoch,
            domain,
            self.documents(domain, binding),
        ) {
            Ok(request) => request,
            Err(status) => {
                self.counters.rejected += 1;
                return wire::error_reply(&wire::header(body), self.epoch, status, 0);
            }
        };
        // Init says what happened to a process. That is true whatever the volume does, and
        // it reads and changes nothing there.
        if domain == 1 && matches!(request.operation, wire::END_GRANT | wire::STARTED) {
            let place = request.aux as usize;
            // A new process starts without a right or an unfinished save: nobody could get
            // one for this place since the end of the last process.
            self.ended[place] = request.operation == wire::END_GRANT;
            if self.ended[place] {
                if place == wire::FILES {
                    self.end_client(0);
                } else {
                    self.end_grant(place);
                }
            }
            return reply(&request, self.epoch, 0, 0, 0, &[]);
        }
        if self.uncertain {
            // Validation first; Unknown then reveals no state and grants nothing.
            return wire::error_reply(&request, self.epoch, Status::Unknown, 0);
        }
        let mutating = !matches!(
            request.operation,
            wire::STAT
                | wire::SPACE
                | wire::READ
                | wire::LIST
                | wire::COLLECTION_STAT
                | wire::DOMAIN_STAT
                | wire::VERSION_STAT
                | wire::PROVENANCE_STAT
                | wire::SEARCH
                // Rights in memory; nothing on the volume changes.
                | wire::GRANT
                | wire::END_GRANT
        );
        let rule = match binding {
            Binding::CreateOnly(id) if mutating => self.create_only_rule(domain, id, &request),
            Binding::Object(_) => self.object_rule(&request, body),
            _ => Ok(()),
        };
        let damaged = |service: &Self| {
            mutating
                && request.operation != wire::SHUTDOWN
                && service.large.is_some()
                && service.format_initialized
                && matches!(service.store.health(), Health::Damaged | Health::Uncertain)
        };
        if rule.is_ok() && !self.read_only && damaged(self) {
            // The drive may read again.
            self.repair_large(disk);
            if self.uncertain {
                return wire::error_reply(&request, self.epoch, Status::Unknown, 0);
            }
        }
        // Also a read: an empty list would hide that the disk is refused.
        let result = if let Some(status) = self.refused {
            Err((status, 0))
        } else if mutating && self.read_only || damaged(self) {
            Err((Status::Access, 0))
        } else if let Err(status) = rule {
            Err((status, 0))
        } else {
            match request.operation {
                // Its content may be gone, and no later flush brings it back.
                operation
                    if continues(operation)
                        && operation != wire::ABORT
                        && self.begun[domain] != self.store.epoch()
                        && self.sessions[domain].take().is_some() =>
                {
                    self.counters.aborted_sessions += 1;
                    Err((Status::Io, 0))
                }
                wire::STAT => self.stat(binding, &request, disk),
                wire::BEGIN => self.begin(domain, binding, &request, body, disk),
                wire::APPEND => self.append(domain, &request, body, disk),
                wire::COMMIT => self.commit(domain, &request, disk),
                wire::ABORT => self.abort(domain, &request),
                wire::READ => self.read(&request, disk),
                wire::LIST => Ok(self.list(domain, &request)),
                #[cfg(feature = "content-search")]
                wire::SEARCH => self.search(domain, &request, body, disk),
                wire::GRANT => {
                    let (app, object) = (request.aux as usize, request.object as usize);
                    self.grant(app, object, request.revision, request.count == 1)
                        .map(|()| reply(&request, self.epoch, request.revision, 0, 0, &[]))
                        .map_err(|status| (status, 0))
                }
                wire::END_GRANT => {
                    let place = request.aux as usize;
                    if request.count == 0 {
                        self.end_grant(place);
                    } else {
                        // A later grant on the same document is another right.
                        self.end_grants(place, |held| {
                            held.object + 1 == request.count as usize
                                && held.revision == request.revision
                        });
                    }
                    Ok(reply(&request, self.epoch, request.revision, 0, 0, &[]))
                }
                wire::COLLECTION_STAT => Ok(self.collection_stat(domain, &request)),
                wire::TRANSACT => self.transact(domain, &request, body, disk),
                wire::COLLECTION => self.collection(domain, &request, body, disk),
                wire::SHUTDOWN => self.shutdown(&request, disk),
                wire::DOMAIN_STAT => Ok(self.domain_stat(domain, &request)),

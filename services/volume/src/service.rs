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
/// One LIST or SEARCH page behind the first row ends after this many records, or once this
/// many blocks of content were read: one document of the longest length.
const LIST_RECORDS: u64 = 64;
const LIST_BLOCKS: usize = crate::store::ONE_COMMIT as usize / CHUNK;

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

    /// Damage in a copy of the table may hide the last saved change.
    pub fn change_lost(&self) -> bool {
        self.store.change_lost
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
        // The other root failed to read when the volume was opened, and reads now. That failure
        // reset the disk, which the first flush reports; `open` would take it for its own. A disk
        // that cannot flush stays readable as it is.
        if !self.read_only
            && self.store.unread_root_is_back(disk)
            && self.store.read_anew(disk).is_ok()
            && self.store.open(disk, large.sectors, false).is_err()
        {
            self.uncertain = true;
            return;
        }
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
            if self.keeps_text(domain) {
                self.sessions[domain] = None;
                self.counters.aborted_sessions += 1;
            }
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

    /// END_GRANT with a document. A later grant on the same document is another right.
    fn end_named(&mut self, request: &Header) {
        self.end_grants(request.aux as usize, |held| {
            held.object + 1 == request.count as usize && held.revision == request.revision
        });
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
        let mut owner = self.sessions[domain].as_ref().map(Staged::binding);
        if matches!(operation, wire::BEGIN | wire::INSTALL_BEGIN) {
            // Files keeps unsaved text without being asked: that ends no other save, and
            // every other save goes before it.
            if crate::KEPT.contains(&request.object) && owner.is_some_and(|owner| owner != 0) {
                return Err(Status::Busy);
            }
            if self.keeps_text(domain) {
                owner = None;
            }
        }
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

    /// Whether the upload that runs in `domain` is one of `KEPT`.
    fn keeps_text(&self, domain: usize) -> bool {
        matches!(self.sessions[domain], Some(Staged::Upload(session))
            if crate::KEPT.contains(&(session.object as u64)))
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
            // One right, and the process goes on.
            if request.count != 0 {
                self.end_named(&request);
                return reply(&request, self.epoch, request.revision, 0, 0, &[]);
            }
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
        // One failed read must not hide a document for good. Not before every READ, because
        // a sector that stays bad resets the disk each time.
        if rule.is_ok()
            && self.is_large(domain)
            && matches!(request.operation, wire::STAT | wire::LIST | wire::SEARCH)
            && request.aux == 0
        {
            // Each page once: when it stays bad, its other documents fail as well.
            let mut bad = None;
            for object in 0..PER_DOMAIN {
                let page = Some(page::record_at(object as u32).0);
                if self.large.is_some_and(|large| large.unread[object])
                    && (request.operation != wire::STAT || request.object == object as u64)
                    && page != bad
                {
                    self.refresh(object, disk);
                    if self.large.is_some_and(|large| large.unread[object]) {
                        bad = page;
                    }
                }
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
                wire::LIST => self.list(domain, &request, &[], disk),
                #[cfg(feature = "content-search")]
                wire::SEARCH => {
                    let query = wire::data(body, request.length as usize);
                    self.list(domain, &request, query, disk)
                }
                wire::GRANT => {
                    let (app, object) = (request.aux as usize, request.object as usize);
                    self.grant(app, object, request.revision, request.count == 1)
                        .map(|()| reply(&request, self.epoch, request.revision, 0, 0, &[]))
                        .map_err(|status| (status, 0))
                }
                wire::END_GRANT => {
                    if request.count == 0 {
                        self.end_grant(request.aux as usize);
                    } else {
                        self.end_named(&request);
                    }
                    Ok(reply(&request, self.epoch, request.revision, 0, 0, &[]))
                }
                wire::COLLECTION_STAT => Ok(self.collection_stat(domain, &request)),
                wire::TRANSACT => self.transact(domain, &request, body, disk),
                wire::COLLECTION => self.collection(domain, &request, body, disk),
                wire::SHUTDOWN => self.shutdown(&request, disk),
                wire::DOMAIN_STAT => Ok(self.domain_stat(domain, &request)),
                wire::SPACE => self.personal_space(&request),
                wire::VERSION_STAT => self.version_stat(&request, disk),
                #[cfg(feature = "l2-install")]
                wire::INSTALL_BEGIN => self.install_begin(domain, &request, body, disk),
                #[cfg(feature = "l2-install")]
                wire::INSTALL_APPEND => self.install_append(domain, &request, body, disk),
                #[cfg(feature = "l2-install")]
                wire::INSTALL_COMMIT => self.install_commit(domain, &request, disk),
                #[cfg(feature = "l2-install")]
                wire::INSTALL_COLLECTION => self.install_collection(domain, &request, body, disk),
                #[cfg(feature = "l2-install")]
                wire::PROVENANCE_STAT => self.provenance_stat(domain, &request),
                _ => self.object_operation(domain, &request, body, disk),
            }
        };
        match result {
            Ok(body) => {
                match binding {
                    Binding::CreateOnly(id) => self.record(domain, id, &request),
                    Binding::Object(app) => {
                        if let Some(grant) = self.granted(app, request.object) {
                            self.record(domain, grant.id, &request);
                        }
                    }
                    Binding::Full | Binding::ReadOnly => {}
                }
                if mutating {
                    self.end_grants_of_deleted();
                }
                body
            }
            Err((status, revision)) => {
                if status == Status::Unknown {
                    self.counters.unknown += 1;
                } else {
                    self.counters.rejected += 1;
                }
                wire::error_reply(&request, self.epoch, status, revision)
            }
        }
    }

    fn stat(&mut self, binding: Binding, request: &Header, disk: &mut impl Disk) -> Outcome {
        let epoch = self.epoch;
        let entry = self.document(request.object as usize, disk)?;
        if !entry.present {
            return Err((Status::NotFound, entry.revision));
        }
        let mut data = [0; wire::STAT_LENGTH as usize];
        data[..NAME].copy_from_slice(&entry.current.name);
        data[32..40].copy_from_slice(&entry.current.content_sum.to_le_bytes());
        data[48..56].copy_from_slice(&entry.created.to_le_bytes());
        // A grant covers the opened document, not its older versions, how the
        // person orders it or what else happened in the domain (4.4).
        let history = if matches!(binding, Binding::Object(_)) {
            0
        } else {
            data[40..48].copy_from_slice(&entry.request_id.to_le_bytes());
            data[56..64].copy_from_slice(&entry.modified.to_le_bytes());
            data[64..68].copy_from_slice(&entry.tags.to_le_bytes());
            data[68..70].copy_from_slice(&entry.kind.to_le_bytes());
            data[70] = entry.collection;
            entry.history_count
        };
        data[71] = history as u8;
        data[72..80].copy_from_slice(&entry.current.revision.to_le_bytes());
        for (index, version) in entry.history[..history].iter().enumerate() {
            let at = 80 + index * wire::STAT_HISTORY;
            data[at..at + 8].copy_from_slice(&version.revision.to_le_bytes());
            data[at + 8..at + 12].copy_from_slice(&(version.length as u32).to_le_bytes());
            data[at + 12..at + 20].copy_from_slice(&version.content_sum.to_le_bytes());
        }
        let mut body = reply(
            request,
            epoch,
            entry.revision,
            entry.current.length as u64,
            0,
            &data,
        );
        body[48..52].copy_from_slice(&(entry.current.name_length as u32).to_le_bytes());
        Ok(body)
    }

    fn reserved(&self, chunk: u16) -> bool {
        self.sessions
            .iter()
            .flatten()
            .any(|session| session.chunks().contains(&chunk))
    }

    fn begin(
        &mut self,
        domain: usize,
        binding: Binding,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        // One upload per domain. A new BEGIN from the same kernel-bound domain
        // replaces an abandoned one (e.g. after an app restart); no other
        // domain can influence this session. A staged install is never
        // replaced: the kind is checked before anything is taken (4.1).
        if self.installing(domain) {
            return Err((Status::Busy, 0));
        }
        let object = request.object as usize;
        let large = self.is_large(domain);
        if large && !self.store.can_stage(object as u32, self.format_initialized) {
            return Err((Status::Range, 0));
        }
        if self.sessions[domain].take().is_some() {
            self.counters.aborted_sessions += 1;
        }
        if self.document(object, disk)?.revision != request.revision {
            return Err((Status::Stale, 0));
        }
        let length = request.aux as usize;
        let needed = chunks_for(length);
        // On a small volume, an app leaves room for the largest document that Files can save, so
        // no app can stop Files from saving.
        // shortcut: domain 0 holds 40 chunks, so an app saves only while at
        // most 24 are in use after it. Raise the quota of domain 0 when
        // people meet this limit.
        let spare = match binding {
            Binding::Object(_) => MAX_CHUNKS,
            // Nor may text that nobody saved take the room for a save.
            _ if crate::KEPT.contains(&request.object) => MAX_CHUNKS,
            _ => 0,
        };
        // Conservative: the replaced version stays in history, so committed
        // usage plus the new chunks bounds the usage after commit.
        if !large && self.store.table.domain_chunks(domain) + needed + spare > quota(domain) {
            return Err((Status::Quota, 0));
        }
        let mut session = Session {
            principal: 0,
            upload_token: 0,
            binding: 0,
            object,
            expected: request.revision,
            request_id: request.request_id,
            length,
            received: 0,
            name: [0; NAME],
            name_length: request.name_length as usize,
            chunks: [NO_CHUNK; MAX_CHUNKS],
            chunk_count: 0,
            sums: [0; MAX_CHUNKS],
            content_sum: FNV_OFFSET,
            sector: [0; SECTOR],
        };
        session.name[..session.name_length].copy_from_slice(wire::data(body, session.name_length));
        // Lowest free index first keeps allocation deterministic, so tests and
        // the disk oracle can observe real reuse of released chunks. Only the
        // domain's own pool.
        for chunk in pool(domain) {
            if large || session.chunk_count == needed {
                break;
            }
            if !self.store.table.references(chunk) && !self.reserved(chunk) {
                session.chunks[session.chunk_count] = chunk;
                session.sums[session.chunk_count] = FNV_OFFSET;
                session.chunk_count += 1;
            }
        }
        if !large && session.chunk_count != needed {
            return Err((Status::Full, 0));
        }
        self.ensure_format_initialized(disk)?;
        if large {
            let name = &session.name[..session.name_length];
            let target = (object as u32, session.expected);
            // Files can always save one document of the longest length after another client
            // wrote, with its unsaved text before it (#1658).
            let saves = match binding {
                Binding::Full if crate::KEPT.contains(&request.object) => 1,
                Binding::Full => 0,
                _ => 2,
            };
            self.store
                .begin_in(
                    disk,
                    &mut self.upload,
                    &[],
                    target,
                    name,
                    length as u64,
                    saves,
                )
                .map_err(|status| match status {
                    Status::Full if saves != 0 => (Status::Quota, 0),
                    _ => self.store_failed(status, disk),
                })?;
        }
        self.counters.chunk_allocations += needed as u64;
        self.sessions[domain] = Some(Staged::Upload(session));
        self.begun[domain] = self.store.epoch();
        Ok(reply(
            request,
            self.epoch,
            request.revision,
            length as u64,
            needed as u32,
            &[],
        ))
    }

    /// Is an install staged in `domain` (session matrix, 4.1)?
    fn installing(&self, domain: usize) -> bool {
        #[cfg(feature = "l2-install")]
        return matches!(self.sessions[domain], Some(Staged::Install(_)));
        #[cfg(not(feature = "l2-install"))]
        {
            let _ = domain;
            false
        }
    }

    fn matching(&self, domain: usize, request: &Header) -> Result<Session, (Status, u64)> {
        match self.sessions[domain] {
            Some(Staged::Upload(session))
                if session.object == request.object as usize
                    && session.request_id == request.request_id
                    && session.expected == request.revision =>
            {
                Ok(session)
            }
            _ => Err((Status::Invalid, 0)),
        }
    }

    fn data_sector(session: &Session, index: usize) -> u64 {
        let chunk = u64::from(session.chunks[index / CHUNK_SECTORS as usize]);
        DATA_START + chunk * CHUNK_SECTORS + (index as u64 % CHUNK_SECTORS)
    }

    fn append(
        &mut self,
        domain: usize,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        let mut session = self.matching(domain, request)?;
        let bytes = wire::data(body, request.length as usize);
        if request.aux as usize != session.received
            || session.received + bytes.len() > session.length
        {
            return Err((Status::Range, 0));
        }
        if self.is_large(domain) {
            if let Err(status) = self.store.append(disk, &mut self.upload, bytes) {
                self.sessions[domain] = None;
                self.counters.aborted_sessions += 1;
                return Err(self.store_failed(status, disk));
            }
            session.received += bytes.len();
            self.sessions[domain] = Some(Staged::Upload(session));
            let received = session.received as u64;
            return Ok(reply(
                request,
                self.epoch,
                request.revision,
                received,
                0,
                &[],
            ));
        }
        for byte in bytes {
            let offset = session.received;
            session.sector[offset % SECTOR] = *byte;
            let chunk = offset / CHUNK;
            session.sums[chunk] = checksum_update(session.sums[chunk], &[*byte]);
            session.content_sum = checksum_update(session.content_sum, &[*byte]);
            session.received += 1;
            if session.received % SECTOR == 0 {
                let sector = Self::data_sector(&session, offset / SECTOR);
                if let Err(status) = disk.write(sector, &session.sector) {
                    // Only unreferenced chunks were touched: durable state is
                    // unchanged, so this is a certain abort, not Unknown.
                    self.sessions[domain] = None;
                    self.counters.aborted_sessions += 1;
                    return Err((device(status), 0));
                }
                self.counters.data_sectors += 1;
                session.sector = [0; SECTOR];
            }
        }
        let received = session.received as u64;
        self.sessions[domain] = Some(Staged::Upload(session));
        Ok(reply(
            request,
            self.epoch,
            request.revision,
            received,
            0,
            &[],
        ))
    }

    fn abort(&mut self, domain: usize, request: &Header) -> Outcome {
        #[cfg(feature = "l2-install")]
        if self.installing(domain) {
            self.matching_install(domain, request)?;
        } else {
            self.matching(domain, request)?;
        }
        #[cfg(not(feature = "l2-install"))]
        self.matching(domain, request)?;
        self.sessions[domain] = None;
        self.counters.aborted_sessions += 1;
        Ok(reply(request, self.epoch, request.revision, 0, 0, &[]))
    }

    /// Staged uploads were never ACKed, so dropping them loses nothing durable.
    fn shutdown(&mut self, request: &Header, disk: &mut impl Disk) -> Outcome {
        for staged in &mut self.sessions {
            // Uploads and installs alike: never ACKed, nothing durable lost.
            if staged.take().is_some() {
                self.counters.aborted_sessions += 1;
            }
        }
        // The uploads that a reset may have hit have just ended. A flush that failed is
        // something else: the next one can succeed all the same.
        let settled = disk.settle();
        if settled.is_err_and(|status| status != Status::Stale) || self.flush(disk).is_err() {
            // The barrier's outcome is unknowable; never claim durability.
            self.uncertain = true;
            return Err((Status::Unknown, 0));
        }
        self.read_only = true;
        Ok(reply(request, self.epoch, 0, 0, 0, &[]))
    }

    fn commit(&mut self, domain: usize, request: &Header, disk: &mut impl Disk) -> Outcome {
        let session = self.matching(domain, request)?;
        if request.aux as usize != session.length || session.received != session.length {
            return Err((Status::Range, 0));
        }
        let replace = request.count == wire::REPLACE;
        if replace && domain != PROJECT_DOMAIN {
            return Err((Status::Access, 0));
        }
        let current = *self.document(session.object, disk)?;
        self.sessions[domain] = None;
        if current.revision != session.expected {
            self.counters.aborted_sessions += 1;
            return Err((Status::Stale, 0));
        }
        if self.is_large(domain) {
            let revision = self
                .store
                .commit(disk, &self.upload, request.request_id)
                .map_err(|status| self.store_failed(status, disk))?;
            self.refresh(session.object, disk);
            self.counters.commits += 1;
            let length = session.length as u64;
            return Ok(reply(request, self.epoch, revision, length, 0, &[]));
        }
        let staged = (|| {
            if session.received % SECTOR != 0 {
                let sector = Self::data_sector(&session, session.received / SECTOR);
                disk.write(sector, &session.sector)?;
                self.counters.data_sectors += 1;
            }
            // A chunk can still hold what an upload that never completed or
            // a failed wipe left. The record takes the whole chunk, so the
            // part behind a short record is cleared with it.
            let used = session.length.div_ceil(SECTOR);
            let rest = (used as u64) % CHUNK_SECTORS;
            if domain == SYSTEM_DOMAIN && rest != 0 {
                let next = Self::data_sector(&session, used - 1) + 1;
                self.zero(next..next + CHUNK_SECTORS - rest, disk)?;
            }
            self.flush(disk)?;
            Ok::<(), Status>(())
        })();
        if let Err(status) = staged {
            self.counters.aborted_sessions += 1;
            return Err((device(status), 0));
        }
        let clock = self.next_clock(domain)?;
        let mut entry = current;
        if !entry.present {
            // A re-created object never inherits the old incarnation's origin.
            entry.end_incarnation();
        }
        if !replace {
            entry.push_history();
        }
        entry.current = Version {
            // Rule R admits revision u64::MAX on a crafted image: fail closed.
            revision: current.revision.checked_add(1).ok_or((Status::Full, 0))?,
            length: session.length,
            chunk_count: session.chunk_count,
            name_length: session.name_length,
            name: session.name,
            content_sum: session.content_sum,
            chunks: session.chunks,
            sums: session.sums,
            origin: 0,
        };
        entry.current.chunks[session.chunk_count..].fill(NO_CHUNK);
        entry.current.sums[session.chunk_count..].fill(0);
        entry.present = true;
        self.touch(domain, &mut entry, request.request_id, clock)?;
        self.publish(
            domain,
            &Patch::one(session.object, entry),
            request.request_id,
            disk,
        )?;
        Ok(reply(
            request,
            self.epoch,
            entry.revision,
            session.length as u64,
            0,
            &[],
        ))
    }

    fn next_generation(&self) -> Result<u64, (Status, u64)> {
        self.store
            .table
            .generation
            .checked_add(1)
            .ok_or((Status::Full, 0))
    }

    /// The committing domain's clock after this commit. Object stamps use it
    /// instead of the global generation, so a domain cannot observe how many
    /// commits another domain makes. Clocks never exceed the generation.
    fn next_clock(&self, domain: usize) -> Result<u64, (Status, u64)> {
        self.next_generation()?;
        Ok(self.store.table.clocks[domain] + 1)
    }

    /// Common bookkeeping of any object mutation. Recovery bounds a deleted
    /// object's history by `revision + 1`, so a tombstone can never take
    /// revision `u64::MAX`: refused as exhausted, like the generation, before
    /// anything is published.
    /// The system domain keeps no earlier version: its records have their own
    /// second slot, and a revoked record must not stay readable.
    fn touch(
        &self,
        domain: usize,
        entry: &mut Entry,
        request_id: u64,
        clock: u64,
    ) -> Result<(), (Status, u64)> {
        if domain == SYSTEM_DOMAIN {
            Self::purge(entry);
        }
        let limit = if entry.present {
            u64::MAX
        } else {
            u64::MAX - 1
        };
        if entry.revision >= limit {
            return Err((Status::Full, 0));
        }
        entry.revision += 1;
        entry.request_id = request_id;
        if entry.created == 0 {
            entry.created = clock;
        }
        entry.modified = clock;
        Ok(())
    }

    /// DELETE, RENAME, RESTORE, PURGE and META on one object of `domain`.
    fn object_operation(
        &mut self,
        domain: usize,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        let object = request.object as usize;
        let current = *self.document(object, disk)?;
        let needs_present = matches!(request.operation, wire::DELETE | wire::RENAME | wire::META);
        if needs_present && !current.present
            || request.operation == wire::PURGE && current.revision == 0
        {
            return Err((Status::NotFound, current.revision));
        }
        if current.revision != request.revision {
            return Err((Status::Stale, 0));
        }
        if request.operation == wire::RESTORE && request.aux as usize > current.history_count {
            return Err((Status::NotFound, current.revision));
        }
        if self.is_large(domain) {
            let edit = match request.operation {
                wire::DELETE => Edit::Delete,
                wire::PURGE => Edit::Purge,
                wire::RENAME => Edit::Rename(wire::data(body, request.name_length as usize)),
                wire::RESTORE => Edit::Restore(request.aux as usize - 1),
                wire::META => {
                    let (tags, kind, collection, _) = wire::unmeta(request.aux);
                    Edit::Meta {
                        tags,
                        kind,
                        collection,
                    }
                }
                _ => return Err((Status::NoSys, 0)),
            };
            let edits = [(object as u32, request.revision, edit)];
            let revision = self.change(&edits, request.request_id, disk)?;
            self.counters.restores += u64::from(request.operation == wire::RESTORE);
            return Ok(reply(request, self.epoch, revision, 0, 0, &[]));
        }
        let clock = self.next_clock(domain)?;
        let mut entry = current;
        match request.operation {
            wire::DELETE => Self::delete(&mut entry),
            wire::PURGE => Self::purge(&mut entry),
            wire::RENAME => {
                let length = request.name_length as usize;
                entry.current.name = [0; NAME];
                entry.current.name[..length].copy_from_slice(wire::data(body, length));
                entry.current.name_length = length;
            }
            wire::RESTORE => {
                let slot = request.aux as usize - 1;
                // The restored version leaves the history and becomes the
                // current one; the replaced current version takes its place,
                // so no other history version is dropped.
                let restored = entry.take_history(slot);
                entry.push_history();
                entry.current = Version {
                    revision: current.revision.checked_add(1).ok_or((Status::Full, 0))?,
                    ..restored
                };
                entry.present = true;
            }
            wire::META => {
                let (tags, kind, collection, _) = wire::unmeta(request.aux);
                self.apply_meta(domain, &mut entry, tags, kind, collection)?;
            }
            _ => return Err((Status::NoSys, 0)),
        }
        self.touch(domain, &mut entry, request.request_id, clock)?;
        self.publish(domain, &Patch::one(object, entry), request.request_id, disk)?;
        // Count only durable restores, like transactions.
        if request.operation == wire::RESTORE {
            self.counters.restores += 1;
        }
        Ok(reply(request, self.epoch, entry.revision, 0, 0, &[]))
    }

    /// Deletion keeps the content as the newest history version, so it is
    /// undoable with RESTORE until PURGE releases the space.
    fn delete(entry: &mut Entry) {
        entry.push_history();
        entry.present = false;
        entry.current = Version::EMPTY;
        entry.collection = 0;
        entry.tags = 0;
        entry.kind = 0;
    }

    fn purge(entry: &mut Entry) {
        entry.history = [Version::EMPTY; HISTORY];
        entry.history_count = 0;
        if !entry.present {
            // Nothing of the installed incarnation is left (2.2).
            entry.end_incarnation();
        }
    }

    fn apply_meta(
        &self,
        domain: usize,
        entry: &mut Entry,
        tags: u32,
        kind: u16,
        collection: u8,
    ) -> Result<(), (Status, u64)> {
        if collection != 0
            && !self
                .store
                .table
                .collection(domain, usize::from(collection))
                .present
        {
            return Err((Status::Range, 0));
        }
        entry.tags = tags;
        entry.kind = kind;
        entry.collection = collection;
        Ok(())
    }

    /// Read-only state of one collection of `domain`: revision (the CAS
    /// token), presence, name and the request that produced the revision, so
    /// a client can show its collections and resolve an Unknown COLLECTION
    /// commit by reading state. Never reveals another domain's collections.
    fn collection_stat(&self, domain: usize, request: &Header) -> [u8; SIZE] {
        let collection = self.store.table.collection(domain, request.aux as usize);
        let mut body = reply(
            request,
            self.epoch,
            collection.revision,
            collection.request_id,
            u32::from(collection.present),
            collection.name(),
        );
        body[48..52].copy_from_slice(&(collection.name_length as u32).to_le_bytes());
        body
    }

    fn personal_space(&self, request: &Header) -> Outcome {
        if !self.is_large(0) {
            // The physical legacy pool is shared. Never disclose another domain's use.
            let used = self.store.table.domain_chunks(0);
            return Ok(reply(
                request,
                self.epoch,
                used as u64,
                quota(0) as u64,
                0,
                &[],
            ));
        }
        let (used, capacity) = if self.format_initialized {
            self.store.allocation().ok_or((Status::Io, 0))?
        } else {
            // A blank range stays unformatted until the first change.
            (0, self.store.layout().blocks)
        };
        Ok(reply(
            request,
            self.epoch,
            used.into(),
            capacity.into(),
            1,
            &[],
        ))
    }

    /// The caller's own clock and generation only: never `table.generation`,
    /// the global sum of all clocks, which would reveal other domains' commits.
    /// `count` 1: this mount may show an older state than the last saved one.
    /// The damaged copy does not tell whose change it was, so every domain
    /// gets the same answer.
    fn domain_stat(&self, domain: usize, request: &Header) -> [u8; SIZE] {
        let generation = self.store.table.domain_generation(domain);
        reply(
            request,
            self.epoch,
            generation,
            self.store.table.clocks[domain],
            u32::from(self.store.change_lost),
            &[],
        )
    }

    /// Selector 0: the stamps of any own slot (present or not). Selector
    /// `s >= 1`: the name of history version `s` of a present object, only if
    /// current, history[0], .., history[s - 1] have consecutive revisions. A
    /// gap may hide a DELETE (S09-ARCHIVE-V2 section 3), so versions behind it
    /// stay unnamed (R2). An absent slot names only `s == 1`, the version its
    /// DELETE pushed (FR-O03 "Recently deleted"); its older versions stay
    /// unnamed. Archives ask absent slots for selector 0 only.
    fn version_stat(&mut self, request: &Header, disk: &mut impl Disk) -> Outcome {
        let epoch = self.epoch;
        let entry = self.document(request.object as usize, disk)?;
        if entry.revision != request.revision {
            return if entry.revision == 0 {
                Err((Status::NotFound, 0))
            } else {
                Err((Status::Stale, 0))
            };
        }
        let selector = request.name_length as usize;
        if selector == 0 {
            let mut data = [0; 16];
            data[..8].copy_from_slice(&entry.created.to_le_bytes());
            data[8..].copy_from_slice(&entry.modified.to_le_bytes());
            let present = u32::from(entry.present);
            return Ok(reply(request, epoch, entry.revision, 0, present, &data));
        }
        let deleted = !entry.present && selector == 1 && entry.history_count > 0;
        if !deleted && (!entry.present || selector > Self::prefix(entry)) {
            return Err((Status::NotFound, entry.revision));
        }
        let version = &entry.history[selector - 1];
        let mut body = reply(
            request,
            epoch,
            entry.revision,
            version.revision,
            0,
            version.name(),
        );
        body[48..52].copy_from_slice(&(version.name_length as u32).to_le_bytes());
        Ok(body)
    }

    /// History versions of a present `entry` that follow the current version
    /// with consecutive revisions (VERSION_STAT's R2 rule).
    fn prefix(entry: &Entry) -> usize {
        let mut newer = entry.current.revision;
        entry.history[..entry.history_count]
            .iter()
            .take_while(|version| {
                let step = version.revision.checked_add(1) == Some(newer);
                newer = version.revision;
                step
            })
            .count()
    }

    /// Create, rename or delete (empty name) one collection of `domain`.
    fn collection(
        &mut self,
        domain: usize,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        let index = request.aux as usize;
        let slot = domain * COLLECTIONS + index - 1;
        let current = self.store.table.collections[slot];
        if current.revision != request.revision {
            return Err((Status::Stale, 0));
        }
        let length = request.name_length as usize;
        let mut next = current;
        if length == 0 {
            if !current.present {
                return Err((Status::NotFound, current.revision));
            }
            let in_use = if self.is_large(domain) {
                self.store
                    .collection_in_use(disk, index)
                    .map_err(|status| (status, 0))?
            } else {
                self.store.table.entries[domain * PER_DOMAIN..(domain + 1) * PER_DOMAIN]
                    .iter()
                    .any(|entry| usize::from(entry.collection) == index)
            };
            if in_use {
                return Err((Status::Busy, 0));
            }
            next.present = false;
            next.name = [0; NAME];
            next.name_length = 0;
            next.origin_revision = 0;
        } else {
            next.present = true;
            next.name = [0; NAME];
            next.name[..length].copy_from_slice(wire::data(body, length));
            next.name_length = length;
        }
        // A crafted image may hold revision u64::MAX (clock = generation).
        next.revision = next.revision.checked_add(1).ok_or((Status::Full, 0))?;
        next.request_id = request.request_id;
        let mut collections = self.store.table.collections;
        collections[slot] = next;
        let mut patch = Patch::new();
        patch.collections = Some(collections);
        self.publish(domain, &patch, request.request_id, disk)?;
        Ok(reply(
            request,
            self.epoch,
            next.revision,
            index as u64,
            0,
            &[],
        ))
    }

    /// All-or-nothing META/DELETE/PURGE over up to four distinct objects of
    /// one domain: every precondition is checked before a single table write.
    fn transact(
        &mut self,
        domain: usize,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        let clock = self.next_clock(domain)?;
        let mut patch = Patch::new();
        let mut edits = [(0, 0, Edit::Purge); EDITS];
        for index in 0..request.count as usize {
            let bytes = &body[64 + index * wire::SUBOP..64 + (index + 1) * wire::SUBOP];
            let sub = wire::decode_subop(bytes).ok_or((Status::Invalid, 0))?;
            let object = domain * PER_DOMAIN + usize::from(sub.index);
            let mut entry = *self.entry(object)?;
            match sub.op {
                wire::SUB_META | wire::SUB_DELETE if !entry.present => {
                    return Err((Status::NotFound, 0));
                }
                wire::SUB_PURGE if entry.revision == 0 => return Err((Status::NotFound, 0)),
                _ => {}
            }
            if entry.revision != sub.expected {
                return Err((Status::Stale, 0));
            }
            if self.is_large(domain) {
                let edit = match sub.op {
                    wire::SUB_META => Edit::Meta {
                        tags: sub.tags,
                        kind: sub.kind,
                        collection: sub.collection,
                    },
                    wire::SUB_DELETE => Edit::Delete,
                    _ => Edit::Purge,
                };
                edits[index] = (object as u32, sub.expected, edit);
                continue;
            }
            match sub.op {
                wire::SUB_META => {
                    self.apply_meta(domain, &mut entry, sub.tags, sub.kind, sub.collection)?
                }
                wire::SUB_DELETE => Self::delete(&mut entry),
                _ => Self::purge(&mut entry),
            }
            self.touch(domain, &mut entry, request.request_id, clock)?;
            patch.push(object, entry);
        }
        if self.is_large(domain) {
            self.change(&edits[..request.count as usize], request.request_id, disk)?;
        } else {
            self.publish(domain, &patch, request.request_id, disk)?;
        }
        self.counters.transactions += 1;
        Ok(reply(
            request,
            self.epoch,
            self.store.table.domain_generation(domain),
            0,
            request.count,
            &[],
        ))
    }

    /// Write the next table copy, a commit of `domain`, into the older slot.
    /// Never touches the slot holding the current durable generation.
    fn publish(
        &mut self,
        domain: usize,
        patch: &Patch,
        request_id: u64,
        disk: &mut impl Disk,
    ) -> Result<(), (Status, u64)> {
        self.ensure_format_initialized(disk)?;
        self.settle(disk)?;
        let generation = self.next_generation()?;
        let collections = patch.collections.unwrap_or(self.store.table.collections);
        let mut clocks = self.store.table.clocks;
        clocks[domain] += 1;
        // Its content can be gone by now. A cut among the writes below could make
        // it whole again.
        if self.retire_first {
            table::retire(disk, Table::slot(generation))
                .and_then(|()| self.flush(disk))
                .map_err(|status| (device(status), 0))?;
            self.retire_first = false;
        }
        // Every commit of domain 2 or 3 changes an own object (they have no
        // collections), so the first one upgrades the volume.
        let format = self
            .store
            .table
            .format
            .max(patch.format)
            .max(table::version_for(domain));
        let next = Next {
            format,
            generation,
            request_id,
            clocks,
            objects: &patch.objects[..patch.count],
            collections: &collections,
            change: None,
        };
        if self.large.is_some() {
            let (objects, collections) = (next.objects, Some(&collections));
            let written = self.store.ready(disk).and_then(|()| {
                self.store
                    .write_root(disk, domain, objects, collections, None, request_id)
            });
            written.map_err(|status| self.store_failed(status, disk))?;
        } else {
            self.store
                .table
                .write_next(disk, &next)
                .map_err(|status| match status {
                    // Certain: the other domains keep being served.
                    Some(status) => (device(status), 0),
                    // Close this instance; recovery on disk decides, never an automatic retry.
                    None => {
                        self.uncertain = true;
                        (Status::Unknown, 0)
                    }
                })?;
        }
        self.counters.table_writes += 1;
        self.counters.flushes += 1;
        self.store.table.format = format;
        self.store.table.generation = generation;
        self.store.table.request_id = request_id;
        self.store.table.clocks = clocks;
        self.store.table.collections = collections;
        for (object, entry) in next.objects {
            let old = core::mem::replace(&mut self.store.table.entries[*object], *entry);
            if domain == SYSTEM_DOMAIN {
                for chunk in old.versions().flat_map(Version::chunks) {
                    if !entry.references(*chunk) {
                        // The change is durable, and `Io` would tell the client
                        // that it is not. The next writable mount wipes again.
                        let _ = self.wipe(*chunk, disk);
                    }
                }
            }
        }
        self.counters.commits += 1;
        Ok(())
    }

    /// What the previous session freed but did not wipe, or uploaded
    /// but did not commit. An error must not close the documents:
    /// the next writable mount tries again.
    fn wipe_unused(&mut self, disk: &mut impl Disk) {
        if !self.read_only && self.store.table.format >= table::version_for(SYSTEM_DOMAIN) {
            for chunk in pool(SYSTEM_DOMAIN) {
                if !self.store.table.references(chunk) {
                    let _ = self.wipe(chunk, disk);
                }
            }
        }
    }

    /// The flush for every use while uploads can run: a failed one ends those of
    /// every domain, not only the one that asked for it (`Store::epoch`).
    fn flush(&mut self, disk: &mut impl Disk) -> Result<(), Status> {
        self.store.flush(disk)?;
        self.counters.flushes += 1;
        Ok(())
    }

    /// `Disk::settle`: a failure is a certain abort of this commit, and ends the uploads.
    fn settle(&mut self, disk: &mut impl Disk) -> Result<(), (Status, u64)> {
        self.store
            .settle(disk)
            .map_err(|status| (device(status), 0))
    }

    /// Zero one free chunk.
    fn wipe(&mut self, chunk: u16, disk: &mut impl Disk) -> Result<(), Status> {
        let first = DATA_START + u64::from(chunk) * CHUNK_SECTORS;
        if self.zero(first..first + CHUNK_SECTORS, disk)? {
            self.flush(disk)?;
        }
        Ok(())
    }

    /// Zero the sectors that still hold content, and tell whether one did.
    fn zero(
        &mut self,
        sectors: core::ops::Range<u64>,
        disk: &mut impl Disk,
    ) -> Result<bool, Status> {
        // Most chunks are clean. An error decides nothing here: the loop below
        // still wipes up to the sector that fails.
        self.cache.valid = false;
        let count = sectors.end - sectors.start;
        let bytes = &mut self.cache.bytes[..count as usize * SECTOR];
        if disk.read_run(sectors.start, bytes).is_ok() && bytes.iter().all(|byte| *byte == 0) {
            self.counters.read_sectors += count;
            return Ok(false);
        }
        let mut wiped = false;
        for sector in sectors {
            let mut bytes = [0; SECTOR];
            disk.read(sector, &mut bytes)?;
            self.counters.read_sectors += 1;
            if bytes != [0; SECTOR] {
                disk.write(sector, &[0; SECTOR])?;
                self.counters.data_sectors += 1;
                wiped = true;
            }
        }
        Ok(wiped)
    }

    fn ensure_format_initialized(&mut self, disk: &mut impl Disk) -> Result<(), (Status, u64)> {
        if !self.admission_checked {
            self.check_admission(disk)?;
        }
        if self.format_initialized {
            return Ok(());
        }
        if let Some(status) = self.refused {
            return Err((status, 0));
        }
        if let Some(large) = self.large {
            self.store
                .create(disk, large.sectors, large.volume)
                .map_err(|status| {
                    // What was written so far is marked as unfinished; the next mount may begin again.
                    self.uncertain = true;
                    (
                        if status == Status::Invalid {
                            status
                        } else {
                            Status::Unknown
                        },
                        0,
                    )
                })?;
            self.format_initialized = true;
            return Ok(());
        }
        self.settle(disk)?;
        if table::write_format_marker(disk).is_err() {
            self.uncertain = true;
            return Err((Status::Unknown, 0));
        }
        self.format_initialized = true;
        self.counters.flushes += 1;
        Ok(())
    }

    // Out of line: its table copy then costs stack only on the first commit of
    // an instance made with `new`, not under every request of a mounted one.
    #[inline(never)]
    fn check_admission(&mut self, disk: &mut impl Disk) -> Result<(), (Status, u64)> {
        let mut recovered = table::EMPTY_TABLE;
        self.format_initialized =
            table::recover_with_state(disk, &mut recovered).map_err(|status| (status, 0))?;
        if recovered != self.store.table {
            self.uncertain = true;
            return Err((Status::Corrupt, 0));
        }
        self.admission_checked = true;
        Ok(())
    }

    fn read(&mut self, request: &Header, disk: &mut impl Disk) -> Outcome {
        let object = request.object as usize;
        let entry = *self.document(object, disk)?;
        if entry.revision != request.revision {
            // Freshness first: the selector refers to this exact object state.
            return if entry.revision == 0 {
                Err((Status::NotFound, 0))
            } else {
                Err((Status::Stale, 0))
            };
        }
        let version = match request.name_length as usize {
            0 if entry.present => entry.current,
            0 => return Err((Status::NotFound, entry.revision)),
            slot if slot <= entry.history_count => entry.history[slot - 1],
            _ => return Err((Status::NotFound, entry.revision)),
        };
        let offset = request.aux as usize;
        if offset > version.length {
            return Err((Status::Range, 0));
        }
        if offset == version.length {
            return Ok(reply(
                request,
                self.epoch,
                entry.revision,
                offset as u64,
                0,
                &[],
            ));
        }
        let chunk = offset / CHUNK;
        if !(self.cache.valid
            && self.cache.object == object
            && self.cache.version == version.revision
            && self.cache.chunk == chunk)
        {
            self.load(&version, object, chunk, disk)?;
        }
        let end = core::cmp::min(
            core::cmp::min(version.length, (chunk + 1) * CHUNK),
            offset + request.count as usize,
        );
        let start = offset % CHUNK;
        let data = &self.cache.bytes[start..start + (end - offset)];
        Ok(reply(
            request,
            self.epoch,
            entry.revision,
            offset as u64,
            0,
            data,
        ))
    }

    /// Load and verify one content chunk. Bytes after the content inside the
    /// last written sector must be the canonical zero padding. Versions of one
    /// object have distinct version revisions, so the cache key is exact.
    fn load(
        &mut self,
        version: &Version,
        object: usize,
        chunk: usize,
        disk: &mut impl Disk,
    ) -> Result<(), (Status, u64)> {
        self.cache.valid = false;
        let used = core::cmp::min(CHUNK, version.length - chunk * CHUNK);
        let sectors = used.div_ceil(SECTOR);
        if self.is_large(object / PER_DOMAIN) || object >= crate::OBJECTS {
            self.load_large(version, object, chunk, disk)
                .map_err(|status| {
                    (
                        if status == Status::Corrupt {
                            status
                        } else {
                            device(status)
                        },
                        0,
                    )
                })?;
            self.counters.read_sectors += sectors as u64;
            self.cache.valid = true;
            self.cache.object = object;
            self.cache.version = version.revision;
            self.cache.chunk = chunk;
            return Ok(());
        }
        let base = DATA_START + u64::from(version.chunks[chunk]) * CHUNK_SECTORS;
        disk.read_run(base, &mut self.cache.bytes[..sectors * SECTOR])
            .map_err(|status| (device(status), 0))?;
        self.counters.read_sectors += sectors as u64;
        if checksum_update(FNV_OFFSET, &self.cache.bytes[..used]) != version.sums[chunk]
            || self.cache.bytes[used..sectors * SECTOR]
                .iter()
                .any(|byte| *byte != 0)
        {
            return Err((Status::Corrupt, 0));
        }
        self.cache.valid = true;
        self.cache.object = object;
        self.cache.version = version.revision;
        self.cache.chunk = chunk;
        Ok(())
    }

    /// Read a content block of a large volume; its checksum is checked on the way.
    fn load_large(
        &mut self,
        version: &Version,
        object: usize,
        chunk: usize,
        disk: &mut impl Disk,
    ) -> Result<(), Status> {
        let (record, _) = self.store.record(disk, object as u32)?;
        let stored = core::iter::once(&record.current)
            .chain(&record.history[..record.history_count])
            .find(|stored| stored.revision == version.revision)
            .ok_or(Status::Corrupt)?;
        self.store
            .read(disk, stored, chunk as u64, &mut self.cache.bytes)
            .map(|_| ())
    }

    /// Paged listing of present objects; `count` filters by collection (0 = all, `c + 1` =
    /// collection `c`, where 0 means "no collection") or asks for `DELETED` or `UNUSED`.
    /// A page with a query has the objects whose name or current content contains it:
    /// SEARCH (VOLUME-CONTENT-SEARCH.md section 3), without an index or a side copy.
    fn list(
        &mut self,
        domain: usize,
        request: &Header,
        query: &[u8],
        disk: &mut impl Disk,
    ) -> Outcome {
        let more = request.aux >= crate::FIRST_MORE;
        let (last, end) = if more {
            // Every number behind the last page of records was never used. Those that a
            // commit may add now can be the next document.
            let last = if request.count == wire::UNUSED {
                self.store.stageable()
            } else {
                self.store.table.root.records * page::RECORDS_PER_PAGE
            };
            (last.min(self.store.layout().documents), wire::LIST_END)
        } else {
            (PER_DOMAIN as u32, PER_DOMAIN as u64)
        };
        let mut data = [0; wire::LIST_ENTRY * wire::LIST_MAX];
        let (mut count, mut next, mut read) = (0, end, 0);
        for index in request.aux..u64::from(last) {
            let object = domain * PER_DOMAIN + index as usize;
            // The first row can always end in one page. Behind it, a client asks again.
            if more && (read >= LIST_BLOCKS || index - request.aux >= LIST_RECORDS) {
                next = index;
                break;
            }
            let entry = if !more {
                // It looks like a number that was never used.
                if self.is_large(domain) && self.large.is_some_and(|large| large.unread[object]) {
                    continue;
                }
                self.store.table.entries[object]
            } else if !self.format_initialized {
                Entry::EMPTY
            } else if let Ok(entry) = self.large_entry(object, disk) {
                entry
            } else {
                // As in the first row: STAT says why it is not here.
                continue;
            };
            let chosen = match request.count {
                0 => entry.present,
                wire::DELETED => !entry.present && entry.history_count != 0,
                wire::UNUSED => !entry.present && entry.history_count == 0,
                filter => entry.present && u32::from(entry.collection) + 1 == filter,
            };
            if !chosen {
                continue;
            }
            if count == wire::LIST_MAX {
                // A page may end before the next hit; the cursor resumes there.
                next = index;
                break;
            }
            let version = match request.count {
                wire::DELETED => entry.history[0],
                wire::UNUSED => Version::EMPTY,
                _ => entry.current,
            };
            if !query.is_empty() && !self.contains(query, &version, object, &mut read, disk)? {
                continue;
            }
            wire::encode_list_entry(
                &wire::ListEntry {
                    object: object as u64,
                    revision: entry.revision,
                    length: version.length,
                    name_length: version.name_length,
                    name: version.name,
                    collection: entry.collection,
                    history_count: entry.history_count as u8,
                },
                &mut data[count * wire::LIST_ENTRY..(count + 1) * wire::LIST_ENTRY],
            );
            count += 1;
        }
        let mut body = reply(
            request,
            self.epoch,
            self.store.table.domain_generation(domain),
            next,
            count as u32,
            &data[..count * wire::LIST_ENTRY],
        );
        // Echo the filter so the client can bind pages to one query.
        body[48..52].copy_from_slice(&request.count.to_le_bytes());
        Ok(body)
    }

    /// Without the feature no SEARCH gets here.
    #[cfg(not(feature = "content-search"))]
    fn contains(
        &mut self,
        _: &[u8],
        _: &Version,
        _: usize,
        _: &mut usize,
        _: &mut impl Disk,
    ) -> Result<bool, (Status, u64)> {
        Ok(false)
    }

    /// Whether the name or the content has the query in it. Adds the blocks it reads.
    #[cfg(feature = "content-search")]
    fn contains(
        &mut self,
        query: &[u8],
        version: &Version,
        object: usize,
        read: &mut usize,
        disk: &mut impl Disk,
    ) -> Result<bool, (Status, u64)> {
        let mut finder = Finder::new(query);
        let mut found = finder.feed(&version.name[..version.name_length]);
        // Name and content are separate fields; only content chunks join.
        finder.state = 0;
        let mut chunk = 0;
        while !found && chunk * CHUNK < version.length {
            // Fail closed: an unreadable or corrupt chunk is Io, never "no match".
            self.load(version, object, chunk, disk)
                .map_err(|(status, _)| (device(status), 0))?;
            let used = core::cmp::min(CHUNK, version.length - chunk * CHUNK);
            found = finder.feed(&self.cache.bytes[..used]);
            chunk += 1;
        }
        *read += chunk;
        Ok(found)
    }
}

/// ASCII case-insensitive substring matcher fed in pieces (KMP), so a match
/// may span content chunks without a second buffer.
#[cfg(feature = "content-search")]
struct Finder {
    query: [u8; NAME],
    length: usize,
    fail: [u8; NAME],
    state: usize,
}

#[cfg(feature = "content-search")]
impl Finder {
    /// `query` is 1..=NAME bytes (validated with the request).
    fn new(query: &[u8]) -> Self {
        let mut finder = Self {
            query: [0; NAME],
            length: query.len(),
            fail: [0; NAME],
            state: 0,
        };
        for (to, from) in finder.query.iter_mut().zip(query) {
            *to = from.to_ascii_lowercase();
        }
        let mut k = 0;
        for i in 1..finder.length {
            while k > 0 && finder.query[i] != finder.query[k] {
                k = usize::from(finder.fail[k - 1]);
            }
            if finder.query[i] == finder.query[k] {
                k += 1;
            }
            finder.fail[i] = k as u8;
        }
        finder
    }

    /// Feed the next bytes of one text; true once the query occurred.
    fn feed(&mut self, bytes: &[u8]) -> bool {
        for byte in bytes {
            let byte = byte.to_ascii_lowercase();
            while self.state > 0 && self.query[self.state] != byte {
                self.state = usize::from(self.fail[self.state - 1]);
            }
            if self.query[self.state] == byte {
                self.state += 1;
                if self.state == self.length {
                    return true;
                }
            }
        }
        false
    }
}

/// L2 install and provenance reads (S09-L2-PROVENANCE section 4). Without
/// the `l2-install` feature the operations stay NoSys (`wire::LAST`); the
/// native volume-docs service is built that way until its text budget and
/// an integration request allow the native stage.
#[cfg(feature = "l2-install")]
impl Service {
    fn matching_install(
        &self,
        domain: usize,
        request: &Header,
    ) -> Result<InstallSession, (Status, u64)> {
        match self.sessions[domain] {
            Some(Staged::Install(session))
                if session.object == request.object as usize
                    && session.request_id == request.request_id
                    && request.revision == 0 =>
            {
                Ok(session)
            }
            _ => Err((Status::Invalid, 0)),
        }
    }

    fn collection_ok(&self, domain: usize, collection: u8) -> bool {
        collection == 0
            || self
                .store
                .table
                .collection(domain, usize::from(collection))
                .present
    }

    /// INSTALL_BEGIN (4.3): stage fresh chunks for every manifest version of
    /// a never-used own slot. Provenance is stored as asserted; it feeds no
    /// check below except its own shape (validated in `wire`).
    fn install_begin(
        &mut self,
        domain: usize,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        // shortcut: an archive goes into a large volume with archive v3.
        if self.is_large(domain) {
            return Err((Status::NoSys, 0));
        }
        if self.sessions[domain].is_some() {
            return Err((Status::Busy, 0));
        }
        // This domain keeps one version of a record and no leftovers.
        if domain == SYSTEM_DOMAIN {
            return Err((Status::Access, 0));
        }
        let manifest = Manifest::decode(
            wire::data(body, request.length as usize),
            request.count as usize,
        )
        .ok_or((Status::Invalid, 0))?;
        let object = request.object as usize;
        if self.store.table.entries[object].revision != 0 {
            return Err((Status::Stale, 0));
        }
        let (tags, kind, collection, _) = wire::unmeta(request.aux);
        if !self.collection_ok(domain, collection) {
            return Err((Status::Range, 0));
        }
        let needed = manifest.chunks();
        if self.store.table.domain_chunks(domain) + needed > quota(domain) {
            return Err((Status::Quota, 0));
        }
        let mut session = InstallSession {
            principal: 0,
            upload_token: 0,
            binding: 0,
            object,
            request_id: request.request_id,
            n: manifest.count,
            tags,
            kind,
            collection,
            origin_revision: manifest.origin_revision,
            origin_created: manifest.origin_created,
            origin_modified: manifest.origin_modified,
            versions: [InstallVersion {
                origin: 0,
                length: 0,
                received: 0,
                name: [0; NAME],
                name_length: 0,
                content_sum: FNV_OFFSET,
                chunk_start: 0,
                chunk_count: 0,
            }; INSTALL_MAX],
            chunks: [NO_CHUNK; INSTALL_MAX * MAX_CHUNKS],
            sums: [0; INSTALL_MAX * MAX_CHUNKS],
            chunk_count: 0,
            sector: [0; SECTOR],
        };
        let mut start = 0;
        for (staged, source) in session
            .versions
            .iter_mut()
            .zip(&manifest.versions[..manifest.count])
        {
            staged.origin = source.origin;
            staged.length = source.length;
            staged.name = source.name;
            staged.name_length = source.name_length;
            staged.chunk_start = start;
            staged.chunk_count = chunks_for(source.length);
            start += staged.chunk_count;
        }
        // Fresh chunks only (never deduplicated), lowest index first; staged
        // chunks of any domain are never handed out twice. Own pool only.
        for chunk in pool(domain) {
            if session.chunk_count == needed {
                break;
            }
            if !self.store.table.references(chunk) && !self.reserved(chunk) {
                session.chunks[session.chunk_count] = chunk;
                session.sums[session.chunk_count] = FNV_OFFSET;
                session.chunk_count += 1;
            }
        }
        if session.chunk_count != needed {
            return Err((Status::Full, 0));
        }
        self.ensure_format_initialized(disk)?;
        self.counters.chunk_allocations += needed as u64;
        let total = session.total() as u64;
        self.sessions[domain] = Some(Staged::Install(session));
        self.begun[domain] = self.store.epoch();
        Ok(reply(request, self.epoch, 0, total, needed as u32, &[]))
    }

    fn install_append(
        &mut self,
        domain: usize,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        let mut session = self.matching_install(domain, request)?;
        let index = request.count as usize;
        let bytes = wire::data(body, request.length as usize);
        let Some(target) = session.target() else {
            return Err((Status::Range, 0));
        };
        let version = session.versions[target];
        if index != target
            || request.aux as usize != version.received
            || version.received + bytes.len() > version.length
        {
            return Err((Status::Range, 0));
        }
        let sector_of = |s: &InstallSession, offset: usize| {
            let chunk = u64::from(s.chunks[version.chunk_start + offset / CHUNK]);
            DATA_START + chunk * CHUNK_SECTORS + (offset / SECTOR) as u64 % CHUNK_SECTORS
        };
        for byte in bytes {
            let offset = session.versions[target].received;
            session.sector[offset % SECTOR] = *byte;
            let chunk = version.chunk_start + offset / CHUNK;
            session.sums[chunk] = checksum_update(session.sums[chunk], &[*byte]);
            let v = &mut session.versions[target];
            v.content_sum = checksum_update(v.content_sum, &[*byte]);
            v.received += 1;
            let (received, complete) = (v.received, v.received == v.length);
            // Full sectors as they fill; the last partial one when this APPEND
            // completes the version (zero padded), so one buffer suffices.
            if received % SECTOR == 0 || complete {
                let sector = sector_of(&session, offset);
                if let Err(status) = disk.write(sector, &session.sector) {
                    // Only unreferenced reserved chunks: a certain abort.
                    self.sessions[domain] = None;
                    self.counters.aborted_sessions += 1;
                    return Err((device(status), 0));
                }
                self.counters.data_sectors += 1;
                session.sector = [0; SECTOR];
            }
        }
        let received = session.versions[target].received as u64;
        self.sessions[domain] = Some(Staged::Install(session));
        Ok(reply(request, self.epoch, 0, received, request.count, &[]))
    }

    /// One commit for the whole object (rule R): revision `n`, versions
    /// `n..1`, the clock raised by exactly one, `installed = n`. No `touch`.
    fn install_commit(&mut self, domain: usize, request: &Header, disk: &mut impl Disk) -> Outcome {
        let session = self.matching_install(domain, request)?;
        if request.count as usize != session.n || request.aux as usize != session.total() {
            return Err((Status::Invalid, 0));
        }
        if session.target().is_some() {
            return Err((Status::Range, 0));
        }
        self.sessions[domain] = None;
        if self.store.table.entries[session.object].revision != 0 {
            self.counters.aborted_sessions += 1;
            return Err((Status::Stale, 0));
        }
        if !self.collection_ok(domain, session.collection) {
            self.counters.aborted_sessions += 1;
            return Err((Status::Range, 0));
        }
        if let Err(status) = self.flush(disk) {
            self.counters.aborted_sessions += 1;
            return Err((device(status), 0));
        }
        let clock = self.next_clock(domain)?;
        let n = session.n;
        let mut versions = [Version::EMPTY; INSTALL_MAX];
        for (index, (version, staged)) in
            versions.iter_mut().zip(&session.versions[..n]).enumerate()
        {
            let chunks = staged.chunk_start..staged.chunk_start + staged.chunk_count;
            *version = Version {
                revision: (n - index) as u64,
                length: staged.length,
                chunk_count: staged.chunk_count,
                name_length: staged.name_length,
                name: staged.name,
                content_sum: staged.content_sum,
                origin: staged.origin,
                ..Version::EMPTY
            };
            version.chunks[..staged.chunk_count].copy_from_slice(&session.chunks[chunks.clone()]);
            version.sums[..staged.chunk_count].copy_from_slice(&session.sums[chunks]);
        }
        let mut entry = Entry {
            revision: n as u64,
            request_id: request.request_id,
            created: clock,
            modified: clock,
            tags: session.tags,
            kind: session.kind,
            present: true,
            collection: session.collection,
            history_count: n - 1,
            current: versions[0],
            installed: n as u8,
            origin_revision: session.origin_revision,
            origin_created: session.origin_created,
            origin_modified: session.origin_modified,
            ..Entry::EMPTY
        };
        entry.history[..n - 1].copy_from_slice(&versions[1..n]);
        let mut patch = Patch::one(session.object, entry);
        patch.format = table::VERSION_V3;
        self.publish(domain, &patch, request.request_id, disk)?;
        Ok(reply(request, self.epoch, n as u64, request.aux, 0, &[]))
    }

    /// Create never-used collection `aux` with a recorded source revision.
    fn install_collection(
        &mut self,
        domain: usize,
        request: &Header,
        body: &[u8; SIZE],
        disk: &mut impl Disk,
    ) -> Outcome {
        // L2 installs collections before starting any object. Refuse the
        // same staged-session conflict as INSTALL_BEGIN before publishing
        // a collection that would make the destination permanently used.
        if self.sessions[domain].is_some() {
            return Err((Status::Busy, 0));
        }
        let index = request.aux as usize;
        let slot = domain * COLLECTIONS + index - 1;
        if self.store.table.collections[slot].revision != 0 {
            return Err((Status::Stale, 0));
        }
        let length = request.name_length as usize;
        let mut next = Collection {
            revision: 1,
            request_id: request.request_id,
            present: true,
            name_length: length,
            origin_revision: crate::get64(body, 64 + length),
            ..Collection::EMPTY
        };
        next.name[..length].copy_from_slice(wire::data(body, length));
        let mut collections = self.store.table.collections;
        collections[slot] = next;
        let mut patch = Patch::new();
        patch.collections = Some(collections);
        patch.format = table::VERSION_V3;
        self.publish(domain, &patch, request.request_id, disk)?;
        Ok(reply(request, self.epoch, 1, index as u64, 0, &[]))
    }

    /// Provenance the own domain installed (4.4), under VERSION_STAT's
    /// presence and prefix rule: an absent slot reveals no version origin.
    fn provenance_stat(&self, domain: usize, request: &Header) -> Outcome {
        let stale = |revision: u64| {
            if revision == 0 {
                (Status::NotFound, 0)
            } else {
                (Status::Stale, 0)
            }
        };
        if request.count == 1 {
            let collection = self.store.table.collection(domain, request.aux as usize);
            if collection.revision != request.revision {
                return Err(stale(collection.revision));
            }
            let origin = collection.origin_revision;
            return Ok(reply(
                request,
                self.epoch,
                collection.revision,
                origin,
                u32::from(origin != 0),
                &[],
            ));
        }
        let entry = self.entry(request.object as usize)?;
        if entry.revision != request.revision {
            return Err(stale(entry.revision));
        }
        let mut data = [0u8; 24 + 8 * INSTALL_MAX];
        let mut length = 0;
        let mut versions = 0;
        if entry.installed != 0 {
            crate::put64(&mut data, 0, entry.origin_revision);
            crate::put64(&mut data, 8, entry.origin_created);
            crate::put64(&mut data, 16, entry.origin_modified);
            length = 24;
            if entry.present {
                versions = 1 + Self::prefix(entry);
                let origins = core::iter::once(&entry.current).chain(&entry.history);
                for (index, version) in origins.take(versions).enumerate() {
                    crate::put64(&mut data, 24 + 8 * index, version.origin);
                }
                length += 8 * versions;
            }
        }
        let mut body = reply(
            request,
            self.epoch,
            entry.revision,
            0,
            u32::from(entry.installed),
            &data[..length],
        );
        body[48..52].copy_from_slice(&(versions as u32).to_le_bytes());
        Ok(body)
    }
}

#[cfg(test)]
mod upload_token_tests {
    use super::*;
    struct NoDisk;
    impl Disk for NoDisk {
        fn read(&mut self, _: u64, _: &mut [u8; SECTOR]) -> Result<(), Status> {
            panic!("no I/O before token allocation")
        }
        fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Status> {
            panic!("no I/O before token allocation")
        }
        fn flush(&mut self) -> Result<(), Status> {
            panic!("no I/O before token allocation")
        }
    }

    #[test]
    fn exhausted_token_counter_never_wraps_or_stages_a_new_upload() {
        let mut service = Service::new(7, Table::EMPTY, false);
        service.next_upload_token[0] = u32::MAX;
        let mut h = Header::new(wire::BEGIN, 1, 7, 0);
        h.length = 4;
        h.name_length = 4;
        let request = crate::upload::encode(&h, b"Name", 0);
        for _ in 0..2 {
            let response = service.handle_for(0, 10, &request, &mut NoDisk);
            let reply = crate::upload::validate_reply(&h, 0, &response, 7).unwrap();
            assert_eq!(reply.status, Status::Quota as i32);
            assert!(service.session(0).is_none());
            assert_eq!(service.next_upload_token[0], u32::MAX);
        }
    }

    #[test]
    fn an_app_cannot_use_up_the_tokens_of_files() {
        let mut table = Table::EMPTY;
        let entry = &mut table.entries[0];
        (entry.present, entry.revision) = (true, 1);
        (entry.current.name[0], entry.current.name_length) = (b'N', 1);
        let mut service = Service::new(7, table, false);
        (service.format_initialized, service.admission_checked) = (true, true);
        service.grant(0, 0, 1, true).unwrap();
        let mut begin = |binding, token| {
            service.next_upload_token[0] = token;
            service.sessions[0] = None;
            let mut h = Header::new(wire::BEGIN, 1, 7, 0);
            (h.revision, h.length, h.name_length) = (1, 1, 1);
            let request = crate::upload::encode(&h, b"N", 0);
            let reply = service.handle_for_bound(0, 21, binding, &request, &mut NoDisk);
            (wire::header(&reply).status, service.next_upload_token[0])
        };
        let (ok, quota) = (Status::Ok as i32, Status::Quota as i32);
        let half = u32::MAX / 2;
        assert_eq!(begin(Binding::Object(0), half), (ok, half + 1));
        assert_eq!(begin(Binding::Object(0), half + 1), (quota, half + 1));
        assert_eq!(begin(Binding::Full, half + 1), (ok, half + 2));
        assert_eq!(begin(Binding::Full, u32::MAX - 1), (ok, u32::MAX));
    }
}

#[cfg(all(test, feature = "l2-install"))]
mod install_commit_tests {
    use super::*;
    /// Accepts every write and reads zeros; nothing here reaches a table write.
    struct Sink;
    impl Disk for Sink {
        fn read(&mut self, _: u64, sector: &mut [u8; SECTOR]) -> Result<(), Status> {
            *sector = [0; SECTOR];
            Ok(())
        }
        fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Status> {
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Status> {
            Ok(())
        }
    }

    /// Defence in depth: no wire operation can make the slot used while an
    /// install is staged, so the INSTALL_COMMIT re-check is driven directly.
    #[test]
    fn commit_rechecks_that_the_slot_is_still_never_used() {
        let mut service = Service::new(7, Table::EMPTY, false);
        let mut manifest = Manifest {
            origin_revision: 5,
            origin_created: 1,
            origin_modified: 2,
            count: 1,
            ..Manifest::default()
        };
        manifest.versions[0].origin = 4;
        manifest.versions[0].name_length = 1;
        manifest.versions[0].name[0] = b'v';
        let mut data = [0; wire::DATA];
        manifest.encode(&mut data);
        let mut h = Header::new(wire::INSTALL_BEGIN, 3, 7, 1);
        h.count = 1;
        h.length = manifest.bytes() as u32;
        let begin = wire::encode(&h, &data[..manifest.bytes()]);
        let reply = wire::header(&service.handle(0, &begin, &mut Sink));
        assert_eq!(reply.status, Status::Ok as i32);
        service.store.table.entries[1].revision = 1;
        let mut commit = Header::new(wire::INSTALL_COMMIT, 3, 7, 1);
        commit.count = 1;
        let reply = wire::header(&service.handle(0, &wire::encode(&commit, &[]), &mut Sink));
        assert_eq!(reply.status, Status::Stale as i32);
        assert!(service.sessions[0].is_none());
        assert_eq!(service.counters.table_writes, 0);
    }
}

#[cfg(test)]
mod binding_counter_tests {
    use super::*;

    /// N20e (counter part): an exhausted identifier counter never wraps to
    /// an identifier issued before; nothing is issued.
    #[test]
    fn exhausted_binding_counter_never_wraps() {
        let mut service = Service::new(7, Table::EMPTY, false);
        service.next_binding = u32::MAX;
        for _ in 0..2 {
            assert_eq!(service.open_create_only(0), Err(Status::Busy));
            assert_eq!(service.bindings, [None; CREATE_ONLY_BINDINGS]);
            assert_eq!(service.next_binding, u32::MAX);
        }
        service.next_binding = u32::MAX - 1;
        assert_eq!(service.open_create_only(1), Ok(u32::MAX - 1));
        assert_eq!(service.open_create_only(1), Err(Status::Busy));
        assert_eq!(service.next_binding, u32::MAX);
    }

    /// The same counter serves the grants; the app keeps its old one.
    #[test]
    fn exhausted_counter_gives_no_grant() {
        let mut table = Table::EMPTY;
        table.entries[0].present = true;
        table.entries[0].revision = 1;
        let mut service = Service::new(7, table, false);
        service.grant(0, 0, 1, false).unwrap();
        let old = service.grants;
        service.next_binding = u32::MAX;
        assert_eq!(service.grant(0, 0, 1, true), Err(Status::Busy));
        assert_eq!(service.grants, old);
    }
}

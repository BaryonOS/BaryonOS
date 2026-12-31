//! M6e native volume profile (S04/S05). The kernel part is a generic scoped
//! block broker plus fixture barriers: it knows sectors, rights and tickets,
//! never the volume format, objects, names, revisions or domains. Volume
//! policy runs in the ring-3 service; acceptance of the stored bytes comes
//! from the app-reported evidence AND the independent host disk oracle.
//! Single CPU, IF0; owned snapshots, no retained userspace pointer or DMA alias.
use super::*;
// Case 34 replaces the client endpoint wiring, the only RECV/SEND users here.
#[cfg_attr(feature = "test-volume-dest-format", allow(unused_imports))]
use capability_core::{
    BlockScope, Engine, Message, BLOCK_FLUSH, BLOCK_READ, BLOCK_WRITE, RECV, SEND,
};
use virtio_blk_driver::{Device, Discovery, DmaPool, ReadPairPages};
#[cfg(feature = "native-window-session-net")]
#[path = "volume_nvme.rs"]
mod nvme;
#[cfg(feature = "native-window-session-net")]
pub(in crate::m2) use nvme::{open_nvme, stop_nvme};
#[cfg(feature = "native-window-session-try")]
#[path = "volume_memory.rs"]
mod memory;

// The system harnesses put virtio-rng on 00:06.0, and power_gate and
// broker_summary describe device 0 only.
#[cfg(all(feature = "test-volume-archive-device", feature = "native-system"))]
compile_error!(
    "test-volume-archive-device is a volume-fixture feature, never part of native-system"
);
use virtio_core::{whole_sectors, Binding, Completion, Operation, Phase, Policy, FLUSH_TICKS};

/// Completion budget in 100 Hz timer ticks for every request but a flush, which has
/// `FLUSH_TICKS`; see the M6c broker for the measured host fdatasync latency behind
/// this value.
const TIMEOUT: u64 = 500;
const RESET_TIMEOUT: u64 = 10;
/// A physical NVMe disk may take 8 s for a request, and 20 s after a reset before its contents
/// can be read (OCP Datacenter NVMe SSD Specification 2.8, CTO-3 and TTR-2).
#[cfg(feature = "native-window-session-net")]
const NVME_TIMEOUT: u64 = 1_000;
#[cfg(feature = "native-window-session-net")]
const NVME_RESET_TIMEOUT: u64 = crate::m2::nvme::START_LIMIT_MS.div_ceil(10);
/// Granted scope: four reserved canary sectors precede the volume, which is
/// 2 x 34 table sectors plus 64 x 8 content sectors (volume-core v2 geometry).
const FIRST_SECTOR: u64 = 4;
const SECTORS: u64 = 580;
/// Only used by the crash fixtures to place a cut inside a table write.
const TABLE_REGION: u64 = 68;
/// Whole-run budget in 100 Hz timer ticks; the host also bounds wall time.
const RUN_TICKS: u64 = 60_000;
/// S09 archive fixtures only: a disjoint range of the same disposable test
/// image (sectors 1000..2040), granted to the slot-1 backup portal alone. It
/// ends below the 2048-sector image so the portal's past-the-end probe hits
/// a real sector and only the capability scope can refuse it. The largest v1
/// archive (525 328 bytes) needs 1027 sectors.
const ARCHIVE_FIRST_SECTOR: u64 = 1000;
const ARCHIVE_SECTORS: u64 = 1040;
const _: () = assert!(FIRST_SECTOR + SECTORS <= ARCHIVE_FIRST_SECTOR);
/// Full-target case: the portal's archive scope is cut to fewer sectors than
/// the exported fixture archive needs (180).
const FULL_SECTORS: u64 = 100;
const _: () = assert!(FULL_SECTORS < ARCHIVE_SECTORS);
/// Test-only second disk (S09 archive device cases 13..=19, 25..=30): its one BAR is
/// mapped compactly in the free MMIO window above the device-0 BAR windows
/// (0x3f000000 + index * 64 KiB, at most 0x3f060000) and below the keyring
/// rng windows (0x3f080000..). The portal's archive scope on that disk starts
/// at sector 0 and must end below its capacity, so the past-the-end probe
/// is refused by the scope, not the device.
const DEVICE1_MMIO: u64 = 0x3f060000;
const DEVICE1_MMIO_SIZE: u64 = 0x20000;
const _: () = assert!(
    0x3f000000 + 6 * 65536 <= DEVICE1_MMIO && DEVICE1_MMIO + DEVICE1_MMIO_SIZE <= 0x3f080000
);
/// Completed archive-device writes after which the power-cut case stops the
/// guest: the header sector has landed, the archive (about 180 sectors) has not.
const ARCHIVE_CUT_WRITES: u64 = 20;
/// S09 L2 export (25): service commits of the source step S1-S5 in
/// `l2_source_step`: two WRITE COMMITs (S1), one META (S2), two COLLECTION
/// renames (S3), one COLLECTION create and one rename (S4), and a WRITE plus a
/// RESTORE on objects 1 and 5 (S5); one publish each.
const L2_SOURCE_COMMITS: u64 = 11;
/// S09 L2 restore (26): INSTALL_COLLECTION x3 plus INSTALL_COMMIT x5 (spec 3.3).
const L2_RESTORE_COMMITS: u64 = 8;
/// S09 L2 restore cut (29): the commits that land before the power cut, the
/// three collections and objects 1-3; the cut falls inside the next publish,
/// object 4's INSTALL_COMMIT table copy, after its content was appended.
const L2_CUT_COMMITS: u64 = 6;
/// Table-sector writes after which case 29 stops the guest: on the fresh
/// image the one-sector format marker, one full copy per landed commit (case
/// 26 pins the same count), then four sectors of the torn copy.
const L2_CUT_TABLE_WRITES: u64 = 1 + L2_CUT_COMMITS * (TABLE_REGION / 2) + 4;

#[derive(Clone, Copy)]
struct AppEvidence {
    exited: bool,
    code: u64,
    status: u64,
    step: u64,
    docs: u64,
    bytes: u64,
    commits: u64,
    quota: u64,
    full: u64,
    digest: u64,
    recovered_revision: u64,
    recovered_collection: u64,
    recovered_second: u64,
    phase: u64,
    ustar_bytes: u64,
    /// S09 L2 portal words 520..=568 (spec 5.2): restored, collections,
    /// committed, skipped/omitted, provenance mismatches, length, status.
    l2: [u64; 7],
}
/// Processes of the native volume profile: the service, then its clients.
/// S09 R5 dest-export (case 39, spec 4.3) adds the test-only portal as slot 3.
const SLOTS: usize = if cfg!(feature = "test-volume-dest-export") {
    4
} else {
    3
};
const APPS: usize = SLOTS - 1;

const NO_APP: AppEvidence = AppEvidence {
    exited: false,
    code: 0,
    status: 0,
    step: 0,
    docs: 0,
    bytes: 0,
    commits: 0,
    quota: 0,
    full: 0,
    digest: 0,
    recovered_revision: 0,
    recovered_collection: 0,
    recovered_second: 0,
    phase: 0,
    ustar_bytes: 0,
    l2: [0; 7],
};

/// Bytes of the longest request.
const RUN: usize = virtio_core::MAX_SECTORS as usize * 512;

/// One disk of the broker. Lane 0 normally uses virtio at 00:05.0. The
/// recorded or chosen NVMe disk takes its place. Lane 1
/// holds the read-only copy of the installation medium or the test archive.
///
/// K5 (S09 destination specification 2.7 and 4.3; owner decision O4 (a) of
/// 24 November 2026): every piece of request state is per device. Each lane
/// has its own Policy (one outstanding request per device), reset state and
/// deadline, error state, completion buffer and publication time, so a fault,
/// timeout or reset on one device never delays or refuses a request on the
/// other.
struct Lane {
    #[cfg(feature = "native-window-session-net")]
    nvme: Option<nvme::Controller>,
    info: Option<Discovery>,
    mapped: [u64; 6],
    device: Option<Device>,
    pool: DmaPool,
    // The allocator-returned second page stays pinned even after a failed reset.
    read_tail: Option<u64>,
    offline: i64,
    quarantined: bool,
    policy: Policy,
    data: [u8; 8192],
    error: Option<(virtio_core::Request, i64)>,
    resetting: bool,
    #[cfg(feature = "native-window-session")]
    checking_header: bool,
    reset_deadline: u64,
    published_at: u64,
    /// Property 3 (2.7): a read whose -13/-12 result was delivered while its
    /// reset was still running stays in the Policy until the reset completes;
    /// its ticket is held here so that a further poll returns -1 and never an
    /// Offline or stale result.
    ended_read: Option<u64>,
}
impl Lane {
    fn nvme_read(&self) -> bool {
        #[cfg(feature = "native-window-session-net")]
        if self.nvme.is_some() {
            return true;
        }
        false
    }
    fn virtio_read_pair(&self) -> bool {
        self.read_tail.is_some() && self.device.is_some()
    }
    fn read_pair(&self) -> bool {
        // Shape survives reset/failure; submit still checks operational state.
        // Do not turn a configured client's real offline error into a size error.
        self.nvme_read() || self.read_tail.is_some()
    }
    fn capacity(&self) -> Option<u64> {
        #[cfg(feature = "native-window-session-net")]
        if let Some(port) = &self.nvme {
            return Some(port.capacity);
        }
        #[cfg(feature = "native-window-session-try")]
        return Some(memory::capacity());
        #[cfg(not(feature = "native-window-session-try"))]
        self.device.as_ref().map(|d| d.capacity)
    }

    #[cfg(feature = "native-window-session")]
    fn matches_drive(&self, drive: &boot_protocol::boot_disk::Drive) -> bool {
        #[cfg(feature = "native-window-session-net")]
        if let Some(port) = &self.nvme {
            return self.offline == 0
                && !self.quarantined
                && !self.resetting
                && port.drive == Some(*drive);
        }
        let (Some(info), Some(device)) = (&self.info, &self.device) else {
            return false;
        };
        self.offline == 0
            && !self.quarantined
            && !self.resetting
            && drive.virtio_slot() == Some(info.function.slot())
            && drive.identity.size() == Some(device.capacity)
    }

    fn finish_reset(&mut self, valid: bool) {
        self.resetting = false;
        if self.policy.reset_completed(valid).is_ok() {
            self.ended_read = None;
        } else {
            self.offline = -14;
            self.quarantined = true;
        }
    }

    fn idle(&self) -> bool {
        !self.resetting && self.error.is_none() && self.policy.phase() != Phase::Published
    }
}
const NO_LANE: Lane = Lane {
    #[cfg(feature = "native-window-session-net")]
    nvme: None,
    info: None,
    mapped: [0; 6],
    device: None,
    pool: DmaPool {
        descriptors: 0,
        available: 0,
        used: 0,
        request: 0,
        bounce: 0,
    },
    read_tail: None,
    offline: 0,
    quarantined: false,
    policy: Policy::new(),
    data: [0; 8192],
    error: None,
    resetting: false,
    #[cfg(feature = "native-window-session")]
    checking_header: false,
    reset_deadline: 0,
    published_at: 0,
    ended_read: None,
};

struct Runtime {
    lanes: [Lane; 2],
    #[cfg(feature = "native-window-session-installer")]
    target_sector_mismatch: bool,
    // Only token::erase can confirm an installed disk for the initial grants.
    #[cfg(feature = "native-window-session")]
    confirmed: Option<boot_protocol::boot_disk::Drive>,
    /// Installer start: the disk on lane 0 is the one the write right was given
    /// for. The first reset of that lane ends this for good.
    target_writes: bool,
    now: u64,
    roots: [u64; 2],
    replies: [u64; 2],
    client_send: [u64; 2],
    #[cfg_attr(feature = "test-volume-dest-format", allow(dead_code))]
    client_reply: [u64; 2],
    publications: [u64; 3],
    completions: [u64; 3],
    /// Requests that ran when their process ended; see `settle`.
    abandoned: [u64; 3],
    /// Abandoned writes that are in `completions`.
    settled_writes: u64,
    max_completion_ticks: u64,
    timeouts: u64,
    table_writes: u64,
    data_writes: u64,
    cut_base: Option<(u64, u64)>,
    requests: [u64; 2],
    replies_sent: u64,
    app_device_denials: [u64; APPS],
    apps: [AppEvidence; APPS],
    service_startup: u64,
    finish: bool,
    /// Block object of the portal's archive range (archive fixtures only).
    archive_key: Option<u64>,
    archive_ops: [u64; 3],
    /// Publications per lane and operation (READ, WRITE, FLUSH).
    device_ops: [[u64; 3]; 2],
    /// Completed lane-1 writes (power-cut case).
    device1_writes: u64,
    /// Manifest-time kernel probes of the portal's device-1 handle value in
    /// the service and slot 2 that were refused (no such handle there).
    device1_denials: u64,
    /// Portal requests past the end of its archive scope, refused by the scope.
    scope_refusals: u64,
    /// Portal requests on its own archive object refused for a right the
    /// grant lacks (S09 L2: the device-1 write under READ, step 702).
    archive_rights_refusals: u64,
}
static mut RUNTIME: Runtime = Runtime {
    lanes: [NO_LANE, NO_LANE],
    #[cfg(feature = "native-window-session-installer")]
    target_sector_mismatch: false,
    #[cfg(feature = "native-window-session")]
    confirmed: None,
    target_writes: false,
    now: 0,
    roots: [0; 2],
    replies: [0; 2],
    client_send: [0; 2],
    client_reply: [0; 2],
    publications: [0; 3],
    completions: [0; 3],
    abandoned: [0; 3],
    settled_writes: 0,
    max_completion_ticks: 0,
    timeouts: 0,
    table_writes: 0,
    data_writes: 0,
    cut_base: None,
    requests: [0; 2],
    replies_sent: 0,
    app_device_denials: [0; APPS],
    apps: [NO_APP; APPS],
    service_startup: 0,
    finish: false,
    archive_key: None,
    archive_ops: [0; 3],
    device_ops: [[0; 3]; 2],
    device1_writes: 0,
    device1_denials: 0,
    scope_refusals: 0,
    archive_rights_refusals: 0,
};
fn runtime() -> &'static mut Runtime {
    // SAFETY: Entered with KERNEL held and IF0 on the permanent kernel stack.
    // Callers end each borrow before re-entry, scheduling or cleanup/detach.
    unsafe { &mut *ptr::addr_of_mut!(RUNTIME) }
}

// The power tracker below is global and its FLUSH clears `dirty` for any
// lane; that is sound only while the power profile has lane 0 alone (K5
// review O3).
#[cfg(all(
    feature = "native-system-power",
    feature = "test-volume-archive-device"
))]
compile_error!("the H05 power tracker is lane-0 only; it cannot be built with the archive device");

/// H05 power gate (ADR-076): storage durability exactly as this broker
/// observes it. `dirty` = a WRITE was published after the last successful
/// FLUSH; any failed or timed-out request keeps publications != completions.
#[cfg(feature = "native-system-power")]
struct PowerTrack {
    dirty: bool,
    injected: bool,
    hold: bool,
    io_error: bool,
}
#[cfg(feature = "native-system-power")]
static mut POWER_TRACK: PowerTrack = PowerTrack {
    dirty: false,
    injected: false,
    hold: false,
    io_error: false,
};
#[cfg(feature = "native-system-power")]
fn power_track() -> &'static mut PowerTrack {
    // SAFETY: Same single-CPU IF0 discipline as `runtime`; borrows end per call.
    unsafe { &mut *ptr::addr_of_mut!(POWER_TRACK) }
}
/// 1 = completion I/O error, 2 = timeout, on the first FLUSH published after
/// init's first power request (i.e. init's SHUTDOWN flush); never earlier.
#[cfg(feature = "native-system-power")]
const POWER_FAULT: u8 = if cfg!(feature = "test-system-power-flush-error") {
    1
} else if cfg!(feature = "test-system-power-flush-timeout") {
    2
} else {
    0
};
#[cfg(feature = "native-system-power")]
fn power_published(op: Operation) -> bool {
    let t = power_track();
    if matches!(op, Operation::Write { .. }) {
        t.dirty = true;
    }
    if POWER_FAULT == 0 || op != Operation::Flush || t.injected || !super::system::power_requested()
    {
        return false;
    }
    t.injected = true;
    t.io_error = POWER_FAULT == 1;
    t.hold = POWER_FAULT == 2;
    serial::write(if t.io_error {
        b"SYSTEM:FAULT_INJECTED:FLUSH_ERROR\n"
    } else {
        b"SYSTEM:FAULT_INJECTED:FLUSH_TIMEOUT\n"
    });
    t.hold
}
/// Ok only when nothing is in flight and every published block request
/// completed successfully, ending with a FLUSH: -8 retry later, -16 never this boot.
#[cfg(feature = "native-system-power")]
pub(super) fn power_gate() -> Result<(), i64> {
    let r = runtime();
    if r.lanes
        .iter()
        .any(|lane| lane.resetting || lane.policy.phase() == Phase::Published)
    {
        return Err(-8);
    }
    if r.lanes[0].offline != 0
        || r.lanes.iter().any(|lane| lane.error.is_some())
        || power_track().dirty
        || r.publications != r.completions
    {
        return Err(-16);
    }
    Ok(())
}
/// H05 SUSPEND gate addition (review R1): the broker holds no request at
/// all, in particular no completed result its owner has not consumed. A held
/// request would make the owner's later exit reset the device after the wake.
#[cfg(feature = "test-system-s3")]
pub(super) fn sleep_quiescent() -> bool {
    let r = runtime();
    // A lane without a device (lane 1 outside the archive fixture) never
    // admitted a request and stays Offline; it is quiescent. Every lane with
    // a device, also a quarantined one, must be Ready with nothing held.
    r.lanes.iter().all(|lane| {
        lane.policy.request().is_none()
            && lane.error.is_none()
            && !lane.resetting
            && (lane.policy.phase() == Phase::Ready
                || (lane.device.is_none() && lane.policy.phase() == Phase::Offline))
    })
}
/// H05 evidence (review R3): one count per broker access to a block
/// device (descriptor preparation, publication, used-ring poll, reset, reset
/// acknowledgement read, re-initialisation), counted at the call itself and
/// independently of the post-wake latch in front of those calls.
#[cfg(feature = "test-system-s3")]
static DEVICE_ACCESSES: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
fn device_access() {
    #[cfg(feature = "test-system-s3")]
    DEVICE_ACCESSES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}
#[cfg(feature = "test-system-s3")]
pub(super) fn device_accesses() -> u64 {
    DEVICE_ACCESSES.load(core::sync::atomic::Ordering::Relaxed)
}
/// test-system-s3-held-completion only: true exactly once, for the first
/// successful consume of a FLUSH after init's first power request (init's
/// SHUTDOWN flush, as for the power fault fixtures).
#[cfg(feature = "test-system-s3-held-completion")]
fn hold_shutdown_flush(op: Operation) -> bool {
    static HELD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    op == Operation::Flush
        && super::system::power_requested()
        && !HELD.swap(true, core::sync::atomic::Ordering::Relaxed)
}

#[cfg(any(
    feature = "test-volume-o13-latch",
    feature = "test-volume-o13-latch-0x44"
))]
fn timed_out_read(lane: &Lane) -> bool {
    lane.error
        .is_some_and(|(q, code)| code == -13 && !q.operation.is_mutating())
}

/// N38 case 31: delay observation of one READ until the broker timeout.
/// Later faults change the local status and used length of real completions.
/// The injected WRITE may still reach the disk.
#[cfg(feature = "test-volume-o13-latch")]
mod latch_test {
    use super::{
        operation_index, print_number, serial, timed_out_read, Lane, Operation, Policy, Runtime,
    };
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    static RESET_WRITE_REFUSED: AtomicBool = AtomicBool::new(false);
    static INJECTED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    /// Lane-1 0x41 calls, and their number at the last lane-1 WRITE publication.
    static POLLS: AtomicU64 = AtomicU64::new(0);
    static POLLS_AT_WRITE: AtomicU64 = AtomicU64::new(0);
    /// Lane-1 WRITEs refused by the latch; disk-1 WRITE publications at the first.
    static REFUSALS: AtomicU64 = AtomicU64::new(0);
    static WRITES_AT_REFUSAL: AtomicU64 = AtomicU64::new(0);
    /// At the latch: disk-0 WRITE, disk-1 READ and disk-1 FLUSH publications.
    static AT_LATCH: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

    fn latched(policy: &Policy) -> u64 {
        policy
            .latches()
            .iter()
            .flatten()
            .filter(|e| e.latched)
            .count() as u64
    }
    pub(super) fn errors(index: usize) -> u64 {
        INJECTED[index].load(Relaxed)
    }
    pub(super) fn polled(dev: usize) {
        if dev == 1 {
            POLLS.fetch_add(1, Relaxed);
        }
    }
    // N38(k) uses the same sector and data as the successful WRITE in (a).
    fn retry_write(op: Operation, input: Option<&[u8]>) -> bool {
        op == (Operation::Write {
            sector: 1,
            count: 1,
        }) && input.is_some_and(|bytes| bytes.iter().all(|&b| b == 0xa5))
    }
    pub(super) fn withhold_ack(lane: &Lane) -> bool {
        timed_out_read(lane) && !RESET_WRITE_REFUSED.load(Relaxed)
    }
    pub(super) fn busy(r: &Runtime, op: Operation, input: Option<&[u8]>, now: u64) {
        let lane = &r.lanes[1];
        if lane.resetting
            && now < lane.reset_deadline
            && timed_out_read(lane)
            && retry_write(op, input)
        {
            print_number(b"VOLUME:LATCH:RESET_WRITE_LATCHED:", latched(&lane.policy));
            print_number(b"VOLUME:LATCH:RESET_WRITES:", r.device_ops[1][1]);
            print_number(b"VOLUME:LATCH:RESET_POLLS:", POLLS.load(Relaxed));
            RESET_WRITE_REFUSED.store(true, Relaxed);
        }
    }
    pub(super) fn published(r: &Runtime, dev: usize, op: Operation, input: Option<&[u8]>) {
        if dev == 1 && matches!(op, Operation::Write { .. }) {
            if retry_write(op, input) {
                print_number(b"VOLUME:LATCH:RETRY_WRITES:", r.device_ops[1][1]);
            }
            POLLS_AT_WRITE.store(POLLS.load(Relaxed), Relaxed);
        }
        if dev == 1 && op == Operation::Flush && r.device_ops[1][2] == 2 {
            print_number(
                b"VOLUME:LATCH:BEFORE_FLUSH_ERROR:",
                latched(&r.lanes[1].policy),
            );
        }
    }
    pub(super) fn refused(r: &Runtime, dev: usize) {
        if dev == 1 && REFUSALS.fetch_add(1, Relaxed) == 0 {
            WRITES_AT_REFUSAL.store(r.device_ops[1][1], Relaxed);
        }
    }
    // The first READ timed out. Fail the second READ, WRITE and FLUSH.
    pub(super) fn injection(r: &Runtime, index: usize, op: Operation) -> u8 {
        let i = operation_index(op);
        if index == 1 && r.device_ops[1][i] == 2 {
            10
        } else {
            0
        }
    }
    /// Observe the Policy at the error completion, before reset or delivery.
    pub(super) fn injected(r: &Runtime, op: Operation) {
        INJECTED[operation_index(op)].fetch_add(1, Relaxed);
        let count = latched(&r.lanes[1].policy);
        match op {
            Operation::Read { .. } | Operation::Identity | Operation::Zero { .. } => {
                return print_number(b"VOLUME:LATCH:READ_ERROR_LATCHED:", count)
            }
            Operation::Flush => return print_number(b"VOLUME:LATCH:FLUSH_ERROR_LATCHED:", count),
            Operation::Write { .. } => {}
        }
        let now = [r.device_ops[0][1], r.device_ops[1][0], r.device_ops[1][2]];
        for (slot, value) in AT_LATCH.iter().zip(now) {
            slot.store(value, Relaxed);
        }
        serial::write(b"VOLUME:FAULT_INJECTED:ARCHIVE_DISK_WRITE_ERROR\n");
        print_number(b"VOLUME:LATCH:LATCHED_AT_COMPLETION:", count);
        print_number(
            b"VOLUME:LATCH:POLLS_BEFORE_MARKER:",
            POLLS.load(Relaxed) - POLLS_AT_WRITE.load(Relaxed),
        );
    }
    pub(super) fn report(r: &Runtime) {
        let policy = &r.lanes[1].policy;
        let after = |i: usize, now: u64| now.saturating_sub(AT_LATCH[i].load(Relaxed));
        for (label, value) in [
            (&b"VOLUME:LATCH:INJECTED:"[..], errors(1)),
            (
                b"VOLUME:LATCH:ENTRIES:",
                policy.latches().iter().flatten().count() as u64,
            ),
            (b"VOLUME:LATCH:LATCHED:", latched(policy)),
            (b"VOLUME:LATCH:REFUSALS:", REFUSALS.load(Relaxed)),
            (
                b"VOLUME:LATCH:WRITES_AT_REFUSAL:",
                WRITES_AT_REFUSAL.load(Relaxed),
            ),
            (
                b"VOLUME:LATCH:VOLUME_WRITES_AFTER:",
                after(0, r.device_ops[0][1]),
            ),
            (
                b"VOLUME:LATCH:ARCHIVE_READS_AFTER:",
                after(1, r.device_ops[1][0]),
            ),
            (
                b"VOLUME:LATCH:ARCHIVE_FLUSHES_AFTER:",
                after(2, r.device_ops[1][2]),
            ),
        ] {
            print_number(label, value);
        }
    }
}

// Slice 1's injection and accounting would corrupt slice 2's evidence.
#[cfg(all(
    feature = "test-volume-o13-latch",
    feature = "test-volume-o13-latch-0x44"
))]
compile_error!("the two N38 latch profiles are separate boots");

/// N38 (f/d/g/l), test-volume-o13-latch-0x44 only. The portal latches the
/// first entry during reset. A post-exit holder tests the overlap and
/// latches the second entry after polling the same WRITE twice.
#[cfg(feature = "test-volume-o13-latch-0x44")]
mod latch44_test {
    use super::{
        fail, m4, print_number, put, runtime, serial, BlockScope, Engine, Operation, Policy,
        Runtime, State, BLOCK_READ, BLOCK_WRITE,
    };
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    /// The final two ranges are outside every original portal handle.
    const ENTRIES: [(u64, u64); 4] = [(0, 10), (10, 10), (35, 2), (37, 3)];
    /// Extra READ|WRITE scopes: part of [10, 20) only, and no entry at all.
    const PARTIAL: (u64, u64) = (15, 10);
    const NONE: (u64, u64) = (25, 10);
    /// Portal startup words of the extra handles (beside the archive handle 504).
    const WORDS: [u64; 3] = [576, 584, 592];

    // Test-only exception to the one-grant rule. The dest-format (N32)
    // profile is compile-time incompatible with this boot.
    static REGRANTED: AtomicBool = AtomicBool::new(false);
    static CONSUMED: AtomicU64 = AtomicU64::new(0);
    static POLLED: AtomicBool = AtomicBool::new(false);
    static WRITE_ERRORS: AtomicU64 = AtomicU64::new(0);
    static READ_TIMEOUTS: AtomicU64 = AtomicU64::new(0);

    pub(super) fn read_timeouts() -> u64 {
        READ_TIMEOUTS.load(Relaxed)
    }

    pub(super) fn write_errors() -> u64 {
        WRITE_ERRORS.load(Relaxed)
    }

    pub(super) fn write_error(policy: &Policy, label: &[u8]) {
        WRITE_ERRORS.fetch_add(1, Relaxed);
        decimal(label, mask(policy));
        decimal(b":POLLED=", POLLED.load(Relaxed) as u64);
        serial::write(b"\n");
    }

    pub(super) fn successor(s: &State, r: &mut Runtime, gate: &mut u64) {
        if s.processes[2].status == super::Status::Dead {
            return;
        }
        if !r.apps[0].exited || s.processes[1].status != super::Status::Dead {
            *gate = (*gate).min(1);
            return;
        }
        if !REGRANTED.swap(true, Relaxed) {
            let pid = s.processes[2].pid;
            let engine = m4::engine();
            let scope = BlockScope {
                device: 1,
                first_sector: 5,
                sector_count: 35,
            };
            let handle = engine
                .create_block_device_with_rights(pid, scope, BLOCK_WRITE)
                .unwrap_or_else(|_| fail(b"LATCH_REGRANT"));
            let auth = engine
                .check_block(pid, handle, BLOCK_WRITE)
                .unwrap_or_else(|_| fail(b"LATCH_REGRANT_RIGHTS"));
            if r.archive_key == Some(auth.object_key()) {
                fail(b"LATCH_REGRANT_OBJECT");
            }
            // Count the successor's actual archive operations after the
            // old holder has gone. The lane and its latch entries survive.
            r.archive_key = Some(auth.object_key());
            put(s, 2, 504, handle);
            decimal(
                b"VOLUME:LATCH_REGRANT:EXITED:FIRST=",
                auth.scope().first_sector,
            );
            decimal(b":COUNT=", auth.scope().sector_count);
            decimal(b":MASK=", mask(&r.lanes[1].policy));
            serial::write(b"\n");
        }
        // Each negative WRITE is checked after the reset, with its error
        // still pending. No call to 0x41 is needed to advance the gate.
        *gate = if r.lanes[1].resetting {
            2
        } else {
            2 + write_errors()
        };
    }

    pub(super) fn polled(ticket: u64, result: Result<u64, i64>) {
        if !REGRANTED.load(Relaxed) {
            return;
        }
        POLLED.store(true, Relaxed);
        let current = mask(&runtime().lanes[1].policy);
        match result {
            Err(-16) => decimal(b"VOLUME:LATCH_REGRANT:POLL_ERROR:RET=-16:MASK=", current),
            Ok(_) => {
                CONSUMED.store(ticket, Relaxed);
                decimal(b"VOLUME:LATCH_REGRANT:POLL_OK:MASK=", current);
            }
            Err(-1) if ticket == CONSUMED.load(Relaxed) => {
                decimal(b"VOLUME:LATCH_REGRANT:POLL_AGAIN:RET=-1:MASK=", current);
            }
            _ => return,
        }
        serial::write(b"\n");
    }

    fn mask(policy: &Policy) -> u64 {
        policy
            .latches()
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_some_and(|e| e.latched))
            .fold(0, |mask, (index, _)| mask | 1 << index)
    }
    fn decimal(label: &[u8], value: u64) {
        let mut bytes = [0; 20];
        let mut at = bytes.len();
        let mut rest = value;
        loop {
            at -= 1;
            bytes[at] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        serial::write(label);
        serial::write(&bytes[at..]);
    }
    /// At profile creation: the entries, then the portal's extra handles.
    /// `main` is the portal's archive handle (scope [0, 15), with DERIVE).
    pub(super) fn grant(s: &State, e: &mut Engine, portal: u64, main: u64) {
        for (first, count) in ENTRIES {
            if runtime().lanes[1]
                .policy
                .register_latch(first, count)
                .is_err()
            {
                fail(b"LATCH_REGISTER");
            }
        }
        let mut handles = [0; 3];
        for (handle, (first_sector, sector_count)) in handles.iter_mut().zip([PARTIAL, NONE]) {
            let scope = BlockScope {
                device: 1,
                first_sector,
                sector_count,
            };
            *handle = e
                .create_block_device_with_rights(portal, scope, BLOCK_READ | BLOCK_WRITE)
                .unwrap_or_else(|_| fail(b"LATCH_GRANT"));
        }
        // The same object as `main`, READ only: a READ-only holder whose
        // scope wholly contains the first entry.
        handles[2] = e
            .derive(portal, main, BLOCK_READ)
            .unwrap_or_else(|_| fail(b"LATCH_GRANT"));
        let same = |h| e.check_block(portal, h, 0).map(|a| a.object_key());
        if e.check_block(portal, handles[2], BLOCK_WRITE).is_ok() || same(handles[2]) != same(main)
        {
            fail(b"LATCH_GRANT");
        }
        for (offset, handle) in WORDS.into_iter().zip(handles) {
            put(s, 1, offset, handle);
        }
    }
    /// Every 0x44, after the call: the caller's scope and WRITE right as the
    /// engine sees them, the raw return code and the disk-1 latch mask.
    pub(super) fn called(s: &State, slot: usize, handle: u64, result: Result<u64, i64>) {
        let pid = s.processes[slot].pid;
        let e = m4::engine();
        serial::write(b"VOLUME:LATCH_CALL:");
        match e.check_block(pid, handle, 0) {
            Ok(auth) => {
                let scope = auth.scope();
                decimal(b"DEVICE=", u64::from(scope.device));
                decimal(b":FIRST=", scope.first_sector);
                decimal(b":COUNT=", scope.sector_count);
                decimal(
                    b":WRITE=",
                    u64::from(e.check_block(pid, handle, BLOCK_WRITE).is_ok()),
                );
            }
            Err(_) => serial::write(b"BAD_HANDLE"),
        }
        match result {
            Ok(value) => decimal(b":RET=", value),
            Err(code) => decimal(b":RET=-", code.unsigned_abs()),
        }
        let lane = &runtime().lanes[1];
        decimal(b":MASK=", mask(&lane.policy));
        serial::write(b"\n");
        if lane.resetting && s.ticks < lane.reset_deadline && super::timed_out_read(lane) {
            serial::write(b"VOLUME:LATCH_RESET:IN_RESET\n");
        }
    }
    pub(super) fn read_timeout(policy: &Policy) {
        READ_TIMEOUTS.fetch_add(1, Relaxed);
        decimal(b"VOLUME:LATCH_RESET:READ_TIMEOUT:MASK=", mask(policy));
        serial::write(b"\n");
    }
    pub(super) fn withhold_ack(lane: &super::Lane) -> bool {
        super::timed_out_read(lane) && mask(&lane.policy) == 0
    }
    /// Disk-1 WRITEs: refused by the latch, or published to the device.
    pub(super) fn write(dev: usize, op: Operation, refused: bool) {
        if let (1, Operation::Write { sector, .. }) = (dev, op) {
            if !refused {
                POLLED.store(false, Relaxed);
            }
            decimal(b"VOLUME:LATCH_WRITE:SECTOR=", sector);
            serial::write(if refused {
                b":REFUSED\n"
            } else {
                b":PUBLISHED\n"
            });
        }
    }
    pub(super) fn report(r: &Runtime) {
        let policy = &r.lanes[1].policy;
        print_number(
            b"VOLUME:LATCH:ENTRIES:",
            policy.latches().iter().flatten().count() as u64,
        );
        print_number(b"VOLUME:LATCH:LATCHED_MASK:", mask(policy));
    }
}

#[cfg(feature = "test-volume-o13-offline")]
mod offline_test {
    use super::{
        fail, m4, print_number, put, runtime, BlockScope, Engine, Operation, Policy, Runtime,
        State, BLOCK_WRITE,
    };
    use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

    static KILLED: AtomicBool = AtomicBool::new(false);
    static REGRANTED: AtomicBool = AtomicBool::new(false);

    fn mask(policy: &Policy) -> u64 {
        policy
            .latches()
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.is_some_and(|entry| entry.latched))
            .fold(0, |mask, (index, _)| mask | 1 << index)
    }

    pub(super) fn grant(r: &mut Runtime) {
        for (first, count) in [(0, 5), (5, 5)] {
            r.lanes[1]
                .policy
                .register_latch(first, count)
                .unwrap_or_else(|_| fail(b"OFFLINE_REGISTER"));
        }
    }

    pub(super) fn timeout(r: &Runtime) {
        print_number(
            b"VOLUME:OFFLINE:RESET_START:MASK:",
            mask(&r.lanes[1].policy),
        );
    }

    pub(super) fn failed(r: &Runtime) {
        print_number(
            b"VOLUME:OFFLINE:RESET_UNACKED:MASK:",
            mask(&r.lanes[1].policy),
        );
        print_number(b"VOLUME:OFFLINE:ERROR:", r.lanes[1].offline.unsigned_abs());
    }

    pub(super) fn refused(r: &Runtime, op: Operation) {
        if let Operation::Write { sector, .. } = op {
            print_number(b"VOLUME:OFFLINE:WRITE_SECTOR:", sector);
            print_number(
                b"VOLUME:OFFLINE:AFTER_WRITE_MASK:",
                mask(&r.lanes[1].policy),
            );
        } else if op == Operation::Flush {
            print_number(b"VOLUME:OFFLINE:FLUSH:", 1);
            print_number(
                b"VOLUME:OFFLINE:AFTER_FLUSH_MASK:",
                mask(&r.lanes[1].policy),
            );
        }
    }

    pub(super) fn before(policy: &Policy, op: Operation) {
        if matches!(op, Operation::Write { .. }) {
            print_number(b"VOLUME:OFFLINE:BEFORE_WRITE_MASK:", mask(policy));
        } else if op == Operation::Flush {
            print_number(b"VOLUME:OFFLINE:BEFORE_FLUSH_MASK:", mask(policy));
        }
    }

    pub(super) fn kill(s: &mut State) {
        if KILLED.load(Relaxed) || super::word(s, 1, 456) != 2 {
            return;
        }
        if !matches!(
            s.processes[1].status,
            super::Status::Ready | super::Status::Running
        ) || runtime().lanes[1].offline != -13
        {
            fail(b"OFFLINE_KILL_STATE");
        }
        super::snapshot(s, 1);
        s.processes[1].status = super::Status::Dying;
        s.cleanup(1);
        let r = runtime();
        r.apps[0].exited = true;
        r.apps[0].code = 9; // Deliberate test kill, never an app exit code.
        KILLED.store(true, Relaxed);
        print_number(b"VOLUME:OFFLINE:AFTER_KILL_MASK:", mask(&r.lanes[1].policy));
    }

    pub(super) fn successor(s: &State, r: &mut Runtime, gate: &mut u64) {
        if !KILLED.load(Relaxed) || s.processes[1].status != super::Status::Dead {
            *gate = (*gate).min(1);
            return;
        }
        if !REGRANTED.swap(true, Relaxed) {
            let engine = m4::engine();
            let pid = s.processes[2].pid;
            let scope = BlockScope {
                device: 1,
                first_sector: 3,
                sector_count: 17,
            };
            let handle = engine
                .create_block_device_with_rights(pid, scope, BLOCK_WRITE)
                .unwrap_or_else(|_| fail(b"OFFLINE_REGRANT"));
            let auth = engine
                .check_block(pid, handle, BLOCK_WRITE)
                .unwrap_or_else(|_| fail(b"OFFLINE_REGRANT_AUTH"));
            r.archive_key = Some(auth.object_key());
            put(s, 2, 504, handle);
            print_number(b"VOLUME:OFFLINE:REGRANT_MASK:", mask(&r.lanes[1].policy));
        }
        *gate = 2;
    }
}

#[cfg(feature = "test-volume-o13-kill")]
mod kill_test {
    use super::{
        fail, m4, print_number, put, runtime, BlockScope, Engine, Operation, Phase, Policy,
        Runtime, State, BLOCK_WRITE,
    };
    use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

    static FAULTED: AtomicBool = AtomicBool::new(false);
    static KILLED: AtomicBool = AtomicBool::new(false);
    static REGRANTED: AtomicBool = AtomicBool::new(false);

    fn mask(policy: &Policy) -> u64 {
        policy
            .latches()
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.is_some_and(|entry| entry.latched))
            .fold(0, |mask, (index, _)| mask | 1 << index)
    }

    pub(super) fn grant(r: &mut Runtime) {
        for (first, count) in [(0, 5), (5, 5)] {
            r.lanes[1]
                .policy
                .register_latch(first, count)
                .unwrap_or_else(|_| fail(b"KILL_REGISTER"));
        }
    }

    pub(super) fn prepare_fault(r: &Runtime, dev: usize, op: Operation) -> bool {
        if dev == 1
            && op
                == (Operation::Write {
                    sector: 1,
                    count: 1,
                })
            && !FAULTED.swap(true, Relaxed)
        {
            print_number(
                b"VOLUME:KILL:PREPARE_BEFORE_MASK:",
                mask(&r.lanes[1].policy),
            );
            true
        } else {
            false
        }
    }

    pub(super) fn rejected(r: &Runtime, dev: usize, op: Operation) {
        if dev == 1
            && op
                == (Operation::Write {
                    sector: 1,
                    count: 1,
                })
        {
            print_number(b"VOLUME:KILL:PREPARE_AFTER_MASK:", mask(&r.lanes[1].policy));
            print_number(b"VOLUME:KILL:PREPARE_PUBLICATIONS:", r.device_ops[1][1]);
        }
    }

    pub(super) fn published(r: &Runtime, dev: usize, op: Operation) {
        if dev == 1
            && op
                == (Operation::Write {
                    sector: 6,
                    count: 1,
                })
        {
            print_number(b"VOLUME:KILL:PUBLISHED_SECTOR:", 6);
            print_number(b"VOLUME:KILL:BEFORE_KILL_MASK:", mask(&r.lanes[1].policy));
        }
    }

    pub(super) fn hold(r: &Runtime, index: usize) -> bool {
        index == 1
            && !KILLED.load(Relaxed)
            && r.lanes[1].policy.request().is_some_and(|request| {
                request.operation
                    == (Operation::Write {
                        sector: 6,
                        count: 1,
                    })
                    && request.published
            })
    }

    pub(super) fn kill(s: &mut State) {
        if KILLED.load(Relaxed) || super::word(s, 1, 456) != 2 {
            return;
        }
        let r = runtime();
        if !matches!(
            s.processes[1].status,
            super::Status::Ready | super::Status::Running
        ) || !r.lanes[1].policy.request().is_some_and(|request| {
            request.operation
                == (Operation::Write {
                    sector: 6,
                    count: 1,
                })
                && request.published
                && request.completion.is_none()
        }) {
            fail(b"KILL_NOT_PUBLISHED");
        }
        super::snapshot(s, 1);
        s.processes[1].status = super::Status::Dying;
        s.cleanup(1);
        let r = runtime();
        r.apps[0].exited = true;
        r.apps[0].code = 9;
        KILLED.store(true, Relaxed);
        print_number(b"VOLUME:KILL:AFTER_KILL_MASK:", mask(&r.lanes[1].policy));
    }

    pub(super) fn successor(s: &State, r: &mut Runtime, gate: &mut u64) {
        if !KILLED.load(Relaxed)
            || s.processes[1].status != super::Status::Dead
            || r.lanes[1].resetting
            || r.lanes[1].policy.phase() != Phase::Ready
        {
            *gate = (*gate).min(1);
            return;
        }
        if !REGRANTED.swap(true, Relaxed) {
            let engine = m4::engine();
            let scope = BlockScope {
                device: 1,
                first_sector: 3,
                sector_count: 17,
            };
            let handle = engine
                .create_block_device_with_rights(s.processes[2].pid, scope, BLOCK_WRITE)
                .unwrap_or_else(|_| fail(b"KILL_REGRANT"));
            let auth = engine
                .check_block(s.processes[2].pid, handle, BLOCK_WRITE)
                .unwrap_or_else(|_| fail(b"KILL_REGRANT_AUTH"));
            r.archive_key = Some(auth.object_key());
            put(s, 2, 504, handle);
            print_number(b"VOLUME:KILL:REGRANT_MASK:", mask(&r.lanes[1].policy));
        }
        *gate = 2;
    }
}

/// S09 K5 per-disk admission fixtures (test-volume-k5 only). The hooks only
/// postpone observation: a held lane's used ring, or a lane-1 reset
/// acknowledgement, is not read for a while. They add no device call.
/// F1: the service's first disk-0 WRITE after the portal's phase 2 stays
/// published until the portal's next disk-1 READ completes. F2: the portal's
/// following disk-1 READ is held until its TIMEOUT, and the reset
/// acknowledgement is not read before a disk-1 submission was refused with
/// the -13 already delivered and the reset still running.
#[cfg(feature = "test-volume-k5")]
mod k5_test {
    use super::{print_number, Lane, Operation, Phase, Runtime};
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    /// Per lane: 0 not yet, 2 holding, 3 released (1 is unused).
    static HOLD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    static WITHHOLD_ACK: AtomicBool = AtomicBool::new(false);
    /// Disk-1 publications and completions while a disk-0 request was published.
    static ADMITTED_DURING_DISK0: AtomicU64 = AtomicU64::new(0);
    static COMPLETED_DURING_DISK0: AtomicU64 = AtomicU64::new(0);
    /// Disk-0 completions while the disk-1 READ was held.
    static DISK0_DURING_DISK1: AtomicU64 = AtomicU64::new(0);
    static REFUSED_IN_RESET: AtomicU64 = AtomicU64::new(0);
    static ADMITTED_IN_RESET: AtomicU64 = AtomicU64::new(0);
    /// Ticks left before the reset deadline at the first such refusal.
    static RESET_MARGIN: AtomicU64 = AtomicU64::new(0);

    pub(super) fn published(r: &Runtime, dev: usize, op: Operation) {
        if dev == 1 {
            if r.lanes[0].policy.phase() == Phase::Published {
                ADMITTED_DURING_DISK0.fetch_add(1, Relaxed);
            }
            if r.lanes[1].resetting {
                ADMITTED_IN_RESET.fetch_add(1, Relaxed);
            }
            if HOLD[0].load(Relaxed) == 3 && matches!(op, Operation::Read { .. }) {
                let _ = HOLD[1].compare_exchange(0, 2, Relaxed, Relaxed);
            }
        } else if r.apps[0].phase >= 2 && matches!(op, Operation::Write { .. }) {
            let _ = HOLD[0].compare_exchange(0, 2, Relaxed, Relaxed);
        }
    }
    pub(super) fn holding(index: usize) -> bool {
        HOLD[index].load(Relaxed) == 2
    }
    /// At a successful completion, before the Policy records it.
    pub(super) fn completed(r: &Runtime, index: usize) {
        if index == 1 && HOLD[0].load(Relaxed) == 2 {
            if r.lanes[0].policy.phase() == Phase::Published {
                COMPLETED_DURING_DISK0.fetch_add(1, Relaxed);
            }
            HOLD[0].store(3, Relaxed);
        }
        if index == 0 && holding(1) {
            DISK0_DURING_DISK1.fetch_add(1, Relaxed);
        }
    }
    pub(super) fn timed_out(index: usize) {
        if HOLD[index].swap(3, Relaxed) == 2 && index == 1 {
            WITHHOLD_ACK.store(true, Relaxed);
        }
    }
    pub(super) fn withholding(index: usize) -> bool {
        index == 1 && WITHHOLD_ACK.load(Relaxed)
    }
    /// At the K5 -8 refusal of a submission.
    pub(super) fn refused(dev: usize, lane: &Lane, now: u64) {
        if dev == 1 && lane.resetting && lane.error.is_none() && WITHHOLD_ACK.load(Relaxed) {
            if REFUSED_IN_RESET.fetch_add(1, Relaxed) == 0 {
                RESET_MARGIN.store(lane.reset_deadline.saturating_sub(now), Relaxed);
            }
            WITHHOLD_ACK.store(false, Relaxed);
        }
    }
    /// Fixture ordering only: the portal waits for gate 3 (disk 0 held) and
    /// gate 5 (its disk-1 READ timed out), slot 2 for gate 4 (disk 1 held).
    /// Gates carry no authority.
    pub(super) fn gates(gates: &mut [u64; 2]) {
        if HOLD[0].load(Relaxed) >= 2 {
            gates[0] = gates[0].max(3);
        }
        if HOLD[1].load(Relaxed) >= 2 {
            gates[1] = gates[1].max(4);
        }
        if HOLD[1].load(Relaxed) == 3 {
            gates[0] = gates[0].max(5);
        }
    }
    pub(super) fn report(r: &Runtime) {
        let quarantined = r.lanes.iter().filter(|lane| lane.quarantined).count() as u64;
        for (label, value) in [
            (
                &b"VOLUME:ADMISSION:ARCHIVE_ADMITTED_DURING_VOLUME_IO:"[..],
                ADMITTED_DURING_DISK0.load(Relaxed),
            ),
            (
                b"VOLUME:ADMISSION:ARCHIVE_COMPLETED_DURING_VOLUME_IO:",
                COMPLETED_DURING_DISK0.load(Relaxed),
            ),
            (
                b"VOLUME:ADMISSION:VOLUME_COMPLETED_DURING_ARCHIVE_HOLD:",
                DISK0_DURING_DISK1.load(Relaxed),
            ),
            (
                b"VOLUME:ADMISSION:REFUSED_IN_RESET:",
                REFUSED_IN_RESET.load(Relaxed),
            ),
            (
                b"VOLUME:ADMISSION:ADMITTED_IN_RESET:",
                ADMITTED_IN_RESET.load(Relaxed),
            ),
            (
                b"VOLUME:ADMISSION:RESET_MARGIN:",
                RESET_MARGIN.load(Relaxed),
            ),
            (b"VOLUME:ADMISSION:TIMEOUTS:", r.timeouts),
            (b"VOLUME:ADMISSION:QUARANTINED:", quarantined),
        ] {
            print_number(label, value);
        }
    }
}

// The K5 holds would corrupt the N38 and power fixtures' evidence.
/// S09 R5 `dest-format` (case 34, `test-volume-dest-format` only;
/// docs/implementation/S09-R5-DEST-FORMAT.md, B's D1-D5 and SG1-SG4). Slot 1 is
/// the destination service, slot 2 the test-only dest-dialog driver. Every
/// grant of this stage is built here and nowhere else (SG1); the counters and
/// the printed `DEST:*` lines are read-only evidence that grant nothing.
#[cfg(feature = "test-volume-dest-format")]
mod dest_test {
    #[cfg(any(
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed"
    ))]
    use super::m4;
    #[cfg(not(feature = "test-volume-dest-export"))]
    use super::{fail, put};
    use super::{print_number, runtime, serial, word, State};
    #[cfg(any(
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed"
    ))]
    use capability_core::Error as CapError;
    #[cfg(not(feature = "test-volume-dest-export"))]
    use capability_core::{BlockScope, Message};
    use capability_core::{
        Engine, BLOCK_FLUSH, BLOCK_READ, BLOCK_WRITE, DERIVE, RECV, REVOKE, SEND, TRANSFER,
    };
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use kernel_core::dest_scope;
    use virtio_core::Operation;

    /// D2: the service's block handle carries exactly these rights.
    const BLOCK: u64 = BLOCK_READ | BLOCK_WRITE | BLOCK_FLUSH;
    /// The write/flush order nibbles: F a flush, 0-7 a scope sector.
    const FLUSH_NIBBLE: u64 = 0xF;
    /// Case 39 adds the export's data run and seal: a second order word.
    const ORDER_MAX: u64 = if cfg!(feature = "test-volume-dest-export") {
        32
    } else {
        16
    };

    static KEY: AtomicU64 = AtomicU64::new(u64::MAX);
    /// Service send handle, driver send handle.
    #[cfg(not(feature = "test-volume-dest-export"))]
    static SENDS: [AtomicU64; 2] = [const { AtomicU64::new(u64::MAX) }; 2];
    static OPS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    static ORDER: AtomicU64 = AtomicU64::new(0);
    static ORDER_LEN: AtomicU64 = AtomicU64::new(0);
    /// A write outside scope sectors 0-7, or more than ORDER_MAX operations.
    static ORDER_BAD: AtomicU64 = AtomicU64::new(0);
    /// Masks: service block, control, reply; driver control, reply; then the
    /// handle counts of service and driver; then the escape probes refused.
    static HANDLES: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
    #[cfg(not(feature = "test-volume-dest-export"))]
    static REPLIES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    /// Service words 600..=648, driver words 600..=616 and 648.
    static SERVICE: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
    static DRIVER: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    #[cfg(any(
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed"
    ))]
    static KERNEL_LOSS: AtomicU64 = AtomicU64::new(0);
    /// Probe code, loss transitions, last status, requests after loss,
    /// requests total, latched bit, two actual SEND results, and SEND count;
    /// untrusted service reports checked against the kernel's own SEND result.
    #[cfg(any(
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed"
    ))]
    static LOSS_REPORT: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

    fn endpoint_mask(e: &Engine, pid: u64, handle: u64) -> u64 {
        [SEND, RECV, DERIVE, TRANSFER, REVOKE]
            .into_iter()
            .filter(|bit| e.check_endpoint(pid, handle, *bit).is_ok())
            .sum()
    }
    fn block_mask(e: &Engine, pid: u64, handle: u64) -> u64 {
        [
            BLOCK_READ,
            BLOCK_WRITE,
            BLOCK_FLUSH,
            DERIVE,
            TRANSFER,
            REVOKE,
        ]
        .into_iter()
        .filter(|bit| e.check_block(pid, handle, *bit).is_ok())
        .sum()
    }
    /// The object behind a handle value in one process, endpoint or block.
    fn object(e: &Engine, pid: u64, handle: u64) -> Option<u64> {
        if let Ok(index) = e.endpoint_object(pid, handle) {
            return Some(index as u64);
        }
        e.check_block(pid, handle, 0)
            .ok()
            .map(|auth| auth.object_key() | 1 << 63)
    }

    /// FORMAT and VERIFY: the volume service's ingress and reply endpoints are its own,
    /// so no dest process holds or can be given any of them.
    #[cfg(any(
        not(feature = "test-volume-dest-export"),
        feature = "test-volume-dest-verify"
    ))]
    pub(super) fn volume_endpoints(e: &mut Engine, service: u64, r: &mut super::Runtime) {
        for domain in 0..2 {
            let ingress = e.create_endpoint(service).unwrap();
            let reply = e.create_endpoint(service).unwrap();
            r.roots[domain] = e.derive(service, ingress, RECV).unwrap();
            r.replies[domain] = e.derive(service, reply, SEND).unwrap();
            e.close(service, ingress).unwrap();
            e.close(service, reply).unwrap();
        }
    }

    /// The dest grants (B's design GO c7386559783): service block
    /// READ|WRITE|FLUSH on the D1 scope, RECV on the control endpoint it owns,
    /// SEND on the driver's reply endpoint; driver SEND on control, RECV on
    /// its reply endpoint. Nothing else, proven by counts and every rights bit.
    #[cfg(not(feature = "test-volume-dest-export"))]
    pub(super) fn grant(s: &mut State, e: &mut Engine, volume: [u64; 5]) {
        let (owner, service, driver) = (s.processes[0].pid, s.processes[1].pid, s.processes[2].pid);
        let pids = [owner, service, driver];
        let usage = |e: &Engine| pids.map(|pid| e.process_usage(pid).unwrap().handles);
        let (before, held) = (e.stats(), usage(e));
        // D1: the grant is derived from the one bound function only.
        let scope = BlockScope {
            device: dest_scope::DEVICE,
            first_sector: dest_scope::absolute(0, dest_scope::SECTORS)
                .unwrap_or_else(|| fail(b"DEST_SCOPE")),
            sector_count: dest_scope::SECTORS,
        };
        match runtime().lanes[1].device.as_ref() {
            Some(d) if scope.first_sector + scope.sector_count < d.capacity => {}
            _ => fail(b"DEST_SCOPE"),
        }
        let block = e
            .create_block_device_with_rights(service, scope, BLOCK)
            .unwrap();
        let control = e.create_endpoint(service).unwrap();
        let service_recv = e.derive(service, control, RECV).unwrap();
        let driver_send = e
            .bootstrap_delegate(service, control, driver, SEND)
            .unwrap();
        e.close(service, control).unwrap();
        let reply = e.create_endpoint(driver).unwrap();
        let driver_recv = e.derive(driver, reply, RECV).unwrap();
        let service_send = e.bootstrap_delegate(driver, reply, service, SEND).unwrap();
        e.close(driver, reply).unwrap();
        // SG2: after the originals are closed, exactly one block object, two
        // endpoints, three service handles and two driver handles were added.
        let after = e.stats();
        if (after.block_objects, after.endpoints, after.handles)
            != (
                before.block_objects + 1,
                before.endpoints + 2,
                before.handles + 5,
            )
            || usage(e) != [held[0], held[1] + 3, held[2] + 2]
        {
            fail(b"DEST_HANDLE_COUNT");
        }
        #[cfg(feature = "test-volume-dest-grant-once")]
        grant_once::baseline(&before, &after, owner);
        // D2/SG2/SG3: every rights bit probed; an exact mask refuses the rest
        // (service RECV, DERIVE, TRANSFER on reply; driver RECV, DERIVE on control).
        let masks = [
            block_mask(e, service, block),
            endpoint_mask(e, service, service_recv),
            endpoint_mask(e, service, service_send),
            endpoint_mask(e, driver, driver_send),
            endpoint_mask(e, driver, driver_recv),
        ];
        if masks != [BLOCK, RECV, SEND, SEND, RECV] {
            fail(b"DEST_HANDLE_RIGHTS");
        }
        let auth = e.check_block(service, block, BLOCK).unwrap();
        if auth.scope() != scope {
            fail(b"DEST_SCOPE");
        }
        // Who may reach which object; every other (process, handle value)
        // pair must miss it, including the volume service's endpoints (SG3).
        let control_object = object(e, service, service_recv);
        let reply_object = object(e, driver, driver_recv);
        if control_object.is_none()
            || control_object != object(e, driver, driver_send)
            || reply_object != object(e, service, service_send)
            || control_object == reply_object
        {
            fail(b"DEST_ENDPOINTS");
        }
        let guarded = [
            (object(e, service, block), [false, true, false]),
            (control_object, [false, true, true]),
            (reply_object, [false, true, true]),
            (object(e, owner, volume[0]), [true, false, false]),
            (object(e, owner, volume[1]), [true, false, false]),
            (object(e, owner, volume[2]), [true, false, false]),
            (object(e, owner, volume[3]), [true, false, false]),
            (object(e, owner, volume[4]), [true, false, false]),
        ];
        let values = [
            block,
            service_recv,
            service_send,
            driver_send,
            driver_recv,
            volume[0],
            volume[1],
            volume[2],
            volume[3],
            volume[4],
        ];
        let mut refused = 0;
        for (index, pid) in pids.into_iter().enumerate() {
            for value in values {
                let reached = object(e, pid, value);
                for (target, allowed) in guarded {
                    if target.is_some() && reached == target && !allowed[index] {
                        fail(b"DEST_ESCAPE");
                    }
                }
                refused += u64::from(reached.is_none());
            }
        }
        for (slot, value) in masks.into_iter().chain([3, 2, refused]).enumerate() {
            HANDLES[slot].store(value, Relaxed);
        }
        KEY.store(auth.object_key(), Relaxed);
        SENDS[0].store(service_send, Relaxed);
        SENDS[1].store(driver_send, Relaxed);
        for (offset, value) in [
            (48, block),
            (56, service_recv),
            (64, service_send),
            (160, driver),
        ] {
            put(s, 1, offset, value);
        }
        for (offset, value) in [(56, driver_recv), (64, driver_send), (176, service)] {
            put(s, 2, offset, value);
        }
        // TEST-only mode selector; the ordinary and red profiles leave it 0.
        #[cfg(feature = "test-volume-dest-format-revoke")]
        let negative_mode = 1;
        #[cfg(feature = "test-volume-dest-format-closed")]
        let negative_mode = 2;
        #[cfg(any(
            feature = "test-volume-dest-format-revoke",
            feature = "test-volume-dest-format-closed"
        ))]
        for slot in 1..=2 {
            put(s, slot, 472, negative_mode);
        }
    }

    /// D1: a request on the dest object maps only through `dest_scope::absolute`.
    pub(super) fn sector(key: u64, relative: u64, count: u64) -> Option<Result<u64, i64>> {
        // RED control only: the relative sector used as absolute. No broker
        // refuses this (the dest object skips auth.sector and the lane checks
        // only device capacity), so INFO's catalog read of relative 0 reaches
        // the canary at absolute sector 0 and the dialog fails at step 0 (B R1).
        #[cfg(feature = "test-volume-dest-format-red")]
        let _ = count;
        #[cfg(feature = "test-volume-dest-format-red")]
        return (key == KEY.load(Relaxed)).then_some(Ok(relative));
        #[cfg(not(feature = "test-volume-dest-format-red"))]
        (key == KEY.load(Relaxed)).then(|| dest_scope::absolute(relative, count).ok_or(-5))
    }

    pub(super) fn published(key: u64, op: Operation) {
        if key != KEY.load(Relaxed) {
            return;
        }
        let (index, nibble) = match op {
            Operation::Read { .. } | Operation::Identity | Operation::Zero { .. } => (0, None),
            Operation::Write { sector, .. } => (
                1,
                write_nibble(sector.wrapping_sub(dest_scope::FIRST_SECTOR)),
            ),
            Operation::Flush => (2, Some(Some(FLUSH_NIBBLE))),
        };
        OPS[index].fetch_add(1, Relaxed);
        if index == 0 {
            return;
        }
        match nibble {
            // A continued case-39 data run adds no nibble.
            Some(None) => {}
            Some(Some(nibble)) if ORDER_LEN.load(Relaxed) < ORDER_MAX => {
                #[cfg(not(feature = "test-volume-dest-export"))]
                {
                    ORDER_LEN.fetch_add(1, Relaxed);
                    ORDER.store(ORDER.load(Relaxed) << 4 | nibble, Relaxed);
                }
                #[cfg(feature = "test-volume-dest-export")]
                export::push(nibble, ORDER_LEN.fetch_add(1, Relaxed));
            }
            _ => {
                ORDER_BAD.store(1, Relaxed);
            }
        }
    }

    /// A write's order nibble: a catalog sector 0-7, nothing else; `None`
    /// is refused.
    #[cfg(not(feature = "test-volume-dest-export"))]
    fn write_nibble(relative: u64) -> Option<Option<u64>> {
        (relative < 8).then_some(Some(relative))
    }
    #[cfg(feature = "test-volume-dest-export")]
    use export::write_nibble;

    /// SG4: only the granted SEND handles, and never an attached handle.
    #[cfg(not(feature = "test-volume-dest-export"))]
    pub(super) fn sent(slot: usize, handle: u64, message: &Message) {
        if slot == 0 || handle != SENDS[slot - 1].load(Relaxed) {
            fail(b"DEST_SEND_HANDLE");
        }
        if message.cap_count != 0 {
            fail(b"DEST_CAP_ATTACHED");
        }
        REPLIES[slot - 1].fetch_add(1, Relaxed);
    }

    /// TEST-only actual SEND on the existing service handle, with no new
    /// client request. A successful SEND is a test failure: no message may be
    /// published after the reply facility is lost.
    #[cfg(any(
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed"
    ))]
    fn send_code(s: &State) -> i64 {
        let service = s.processes[1].pid;
        match m4::engine().send(service, SENDS[0].load(Relaxed), &Message::new()) {
            Err(error) => error.code(),
            Ok(()) => 0,
        }
    }

    /// TEST gate only: the service exits after the dialog. Closed keeps the
    /// dialog alive until the service has handled both post-loss requests.
    pub(super) fn gates(_s: &State, gates: &mut [u64; super::APPS]) {
        #[cfg(feature = "test-volume-dest-format-revoke")]
        {
            if runtime().apps[1].exited {
                if KERNEL_LOSS.load(Relaxed) == 0 {
                    let code = send_code(_s);
                    KERNEL_LOSS.store(code as u64, Relaxed);
                    if code != CapError::Revoked.code() {
                        fail(b"DEST_REVOKED_SEND");
                    }
                }
                *gates = [1, 0];
            } else {
                *gates = [0, 0];
            }
        }
        #[cfg(feature = "test-volume-dest-format-closed")]
        {
            if runtime().apps[1].exited {
                if KERNEL_LOSS.load(Relaxed) != CapError::Closed.code() as u64 {
                    fail(b"DEST_CLOSED_GATE");
                }
                *gates = [1, 0];
            } else if word(_s, 1, 720) >= 2 {
                let code = send_code(_s);
                KERNEL_LOSS.store(code as u64, Relaxed);
                if code != CapError::Closed.code()
                    || word(_s, 1, 656) as i64 != CapError::Closed.code()
                    || word(_s, 1, 664) != 1
                    || word(_s, 1, 672) as i64 != -5
                    || word(_s, 1, 680) != 2
                    || word(_s, 1, 688) != 3
                    || word(_s, 1, 696) != 1
                    || word(_s, 1, 704) as i64 != CapError::Closed.code()
                    || word(_s, 1, 712) as i64 != CapError::Closed.code()
                    || word(_s, 1, 720) != 2
                {
                    fail(b"DEST_CLOSED_LOSS");
                }
                *gates = [0, 1];
            } else {
                *gates = [0, 0];
            }
        }
        #[cfg(not(any(
            feature = "test-volume-dest-format-revoke",
            feature = "test-volume-dest-format-closed",
            feature = "test-volume-dest-export"
        )))]
        {
            *gates = [u64::from(runtime().apps[1].exited), 0];
        }
        // Case 39: the dialog waits for the portal's exit, the service for
        // the dialog's; the portal needs no gate.
        #[cfg(all(
            feature = "test-volume-dest-export",
            not(feature = "test-volume-dest-export-tail")
        ))]
        {
            let apps = &runtime().apps;
            *gates = [u64::from(apps[1].exited), u64::from(apps[2].exited), 0];
        }
        // Case 40 (tail): the dialog sees the portal's phase (1 sealed and
        // probed, 2 refused after UNBIND) or 3 once it exited; the portal sees
        // the dialog's phase (1 unbound, 2 revoked).
        #[cfg(feature = "test-volume-dest-export-tail")]
        {
            let apps = &runtime().apps;
            let portal = if apps[2].exited { 3 } else { apps[2].phase };
            if portal == 1 {
                export::check_volume_closed();
            }
            // Gate 1 releases the hand-over only after the silent denial.
            let denied = export::sender_gate(apps[0].phase);
            *gates = [u64::from(apps[1].exited), portal + denied, apps[1].phase];
        }
    }

    pub(super) fn snapshot(s: &State, slot: usize) {
        if slot == 1 {
            for (index, value) in SERVICE.iter().enumerate() {
                value.store(word(s, 1, 600 + 8 * index as u64), Relaxed);
            }
            #[cfg(any(
                feature = "test-volume-dest-format-revoke",
                feature = "test-volume-dest-format-closed"
            ))]
            for (index, value) in LOSS_REPORT.iter().enumerate() {
                value.store(word(s, 1, 656 + 8 * index as u64), Relaxed);
            }
        } else if slot == 2 {
            for (index, offset) in [600, 608, 616, 648].into_iter().enumerate() {
                DRIVER[index].store(word(s, 2, offset), Relaxed);
            }
            if DRIVER[3].load(Relaxed) != 0 {
                print_number(b"VOLUME:DEST:DIALOG_FAILURE:", DRIVER[3].load(Relaxed));
            }
        }
        #[cfg(feature = "test-volume-dest-export")]
        if slot == 3 {
            export::snapshot(s);
        }
    }

    /// Kernel-side invariants: every disk-1 operation is the service's, disk 0
    /// saw no write or flush, the order fit, and each side sent at least once.
    #[cfg(not(feature = "test-volume-dest-export"))]
    pub(super) fn io_ok(r: &super::Runtime) -> bool {
        let ops = OPS.each_ref().map(|op| op.load(Relaxed));
        let replies = REPLIES.each_ref().map(|n| n.load(Relaxed));
        let expected_replies = if cfg!(feature = "test-volume-dest-format-revoke") {
            [1, 1]
        } else if cfg!(feature = "test-volume-dest-format-closed") {
            [1, 3]
        } else {
            [3, 3]
        };
        r.device_ops[1] == ops
            && r.device_ops[0][1..] == [0, 0]
            && ORDER_BAD.load(Relaxed) == 0
            && replies == expected_replies
            && (!cfg!(any(
                feature = "test-volume-dest-format-revoke",
                feature = "test-volume-dest-format-closed"
            )) || (ops == [64, 0, 1] && ORDER.load(Relaxed) == FLUSH_NIBBLE))
    }

    /// N32 (S09-DESTINATION-SERVICE.md 2.1, owner decision O13): after both
    /// dest processes exit, no kernel path re-creates a grant on the
    /// destination scope. The census is the growth of the engine's live block
    /// objects, nodes and handles over the pre-grant baseline: a superset of
    /// those on the destination scope, so a pass also holds for the subset.
    /// Read-only evidence; it grants nothing.
    #[cfg(feature = "test-volume-dest-grant-once")]
    pub(super) mod grant_once {
        #[cfg(feature = "test-volume-dest-grant-once-red")]
        use super::{dest_scope, BlockScope, BLOCK};
        use super::{fail, print_number, Engine};
        use capability_core::Stats;
        use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

        /// Poll rounds held after both exits; the M5 restart path needs at
        /// most three (`m5.rs` poll), so every restart round is covered.
        pub(in super::super) const ROUNDS: u64 = 8;
        /// Baseline objects, nodes, handles; then the same just after the grant.
        static BASE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
        static GRANTED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
        /// Largest census seen in any held round, and the rounds held.
        static AFTER: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
        static HELD: AtomicU64 = AtomicU64::new(0);
        static OWNER: AtomicU64 = AtomicU64::new(0);

        fn triple(stats: &Stats) -> [u64; 3] {
            [stats.block_objects, stats.nodes, stats.handles].map(|n| n as u64)
        }

        pub(in super::super) fn baseline(before: &Stats, after: &Stats, owner: u64) {
            let base = triple(before);
            for (index, value) in base.into_iter().enumerate() {
                BASE[index].store(value, Relaxed);
                GRANTED[index].store(triple(after)[index].wrapping_sub(value), Relaxed);
            }
            OWNER.store(owner, Relaxed);
        }

        /// One census round after both dest exits (every later poll until
        /// the profile ends counts too); true while held rounds remain.
        pub(in super::super) fn hold(e: &mut Engine) -> bool {
            let round = HELD.fetch_add(1, Relaxed);
            // Red control: re-create the destination grant on the live
            // owner, as `m5.rs` bind_service does on a kernel-driven restart.
            #[cfg(feature = "test-volume-dest-grant-once-red")]
            if round == 0 {
                let scope = BlockScope {
                    device: dest_scope::DEVICE,
                    first_sector: dest_scope::absolute(0, dest_scope::SECTORS)
                        .unwrap_or_else(|| fail(b"DEST_SCOPE")),
                    sector_count: dest_scope::SECTORS,
                };
                e.create_block_device_with_rights(OWNER.load(Relaxed), scope, BLOCK)
                    .unwrap_or_else(|_| fail(b"DEST_GRANT_RED_SETUP"));
            }
            let now = triple(&e.stats());
            for (index, value) in now.into_iter().enumerate() {
                // A count below the baseline is no growth; it must not wrap to a huge value.
                AFTER[index].fetch_max(value.saturating_sub(BASE[index].load(Relaxed)), Relaxed);
            }
            round + 1 < ROUNDS
        }

        /// Printed once at the end; fails on any growth after the exits.
        pub(in super::super) fn report() {
            let granted = GRANTED.each_ref().map(|value| value.load(Relaxed));
            let after = AFTER.each_ref().map(|value| value.load(Relaxed));
            let rounds = HELD.load(Relaxed);
            for (label, value) in [
                (&b"DEST:GRANT:BEFORE:OBJECTS="[..], granted[0]),
                (b"DEST:GRANT:BEFORE:NODES=", granted[1]),
                (b"DEST:GRANT:BEFORE:HANDLES=", granted[2]),
                (b"DEST:GRANT:OBJECTS=", after[0]),
                (b"DEST:GRANT:NODES=", after[1]),
                (b"DEST:GRANT:HANDLES=", after[2]),
                (b"DEST:GRANT:ROUNDS=", rounds),
            ] {
                print_number(label, value);
            }
            if after != [0; 3] || rounds < ROUNDS || granted[0] != 1 || granted[2] != 5 {
                fail(b"DEST_GRANT_ONCE");
            }
        }
    }

    /// B's D4: service and driver values only as kernel-formatted fixed labels.
    pub(super) fn report() {
        #[cfg(feature = "test-volume-dest-grant-once")]
        grant_once::report();
        let service = SERVICE.each_ref().map(|value| value.load(Relaxed));
        let driver = DRIVER.each_ref().map(|value| value.load(Relaxed));
        if service[4] == 1 {
            serial::write(b"DEST:ID:TEST-ONLY\n");
        }
        let handles = HANDLES.each_ref().map(|value| value.load(Relaxed));
        let ops = OPS.each_ref().map(|op| op.load(Relaxed));
        for (label, value) in [
            (&b"DEST:CATALOG:SEQ="[..], service[0]),
            (b"DEST:ENTRIES=", service[1]),
            (b"DEST:NEXT_FREE=", service[2]),
            (b"DEST:DENIALS=", service[3]),
            (b"DEST:FORMATTED=", service[5]),
            (b"DEST:REQUESTS=", service[6]),
            (b"DEST:DIALOG:ENTRIES=", driver[0]),
            (b"DEST:DIALOG:FORMATTED=", driver[1]),
            (b"DEST:DIALOG:NEXT_FREE=", driver[2]),
            (b"DEST:IO:READS=", ops[0]),
            (b"DEST:IO:WRITES=", ops[1]),
            (b"DEST:IO:FLUSHES=", ops[2]),
            (b"DEST:IO:ORDER=", ORDER.load(Relaxed)),
            (b"DEST:HANDLES:SERVICE:BLOCK=", handles[0]),
            (b"DEST:HANDLES:SERVICE:CONTROL=", handles[1]),
            (b"DEST:HANDLES:SERVICE:REPLY=", handles[2]),
            (b"DEST:HANDLES:DRIVER:CONTROL=", handles[3]),
            (b"DEST:HANDLES:DRIVER:REPLY=", handles[4]),
            (b"DEST:HANDLES:SERVICE:COUNT=", handles[5]),
            (b"DEST:HANDLES:DRIVER:COUNT=", handles[6]),
            (b"DEST:HANDLES:ESCAPE_PROBES=", handles[7]),
        ] {
            print_number(label, value);
        }
        #[cfg(any(
            feature = "test-volume-dest-format-revoke",
            feature = "test-volume-dest-format-closed"
        ))]
        {
            let loss = LOSS_REPORT.each_ref().map(|value| value.load(Relaxed));
            print_number(b"DEST:IO:SERVICE_REPLIES=", REPLIES[0].load(Relaxed));
            print_number(b"DEST:IO:DIALOG_SENDS=", REPLIES[1].load(Relaxed));
            for (label, value) in [
                (&b"DEST:FACILITY:PROBE_CODE="[..], loss[0]),
                (b"DEST:FACILITY:TRANSITIONS=", loss[1]),
                (b"DEST:FACILITY:LAST_STATUS=", loss[2]),
                (b"DEST:FACILITY:AFTER_LOSS=", loss[3]),
                (b"DEST:FACILITY:HANDLED=", loss[4]),
                (b"DEST:FACILITY:LATCHED=", loss[5]),
                (b"DEST:FACILITY:SEND_FIRST=", loss[6]),
                (b"DEST:FACILITY:SEND_SECOND=", loss[7]),
                (b"DEST:FACILITY:SEND_COUNT=", loss[8]),
                (b"DEST:FACILITY:KERNEL_CODE=", KERNEL_LOSS.load(Relaxed)),
            ] {
                print_number(label, value);
            }
        }
        #[cfg(feature = "test-volume-dest-export")]
        export::report();
    }

    /// S09 R5 dest-export (S09-DESTINATION-SERVICE.md 4.3, 7; kernel case 39).
    /// The service owns the control endpoint and three operation lanes and
    /// holds RECV on each; the dialog holds SEND on control and
    /// SEND|TRANSFER|REVOKE on each lane; the dialog owns the control reply
    /// endpoint and the portal (slot 3) its reply endpoint and the
    /// dialog-to-portal endpoint, each with one SEND for the other side. The
    /// 4.1/4.2 exception: the portal alone holds SEND on the volume service's
    /// domain-0 ingress and RECV on its own volume reply endpoint, while the
    /// volume service holds READ for export and may write only for restore.
    /// VERIFY gets neither volume handle. Check counts, rights and reach.
    #[cfg(feature = "test-volume-dest-export")]
    pub(super) mod export {
        use super::super::{fail, m4, print_number, put, runtime, word, Runtime, State};
        use super::{
            block_mask, endpoint_mask, object, BLOCK, DRIVER, HANDLES, KEY, OPS, ORDER, ORDER_BAD,
        };
        use capability_core::{
            BlockScope, Engine, Message, BLOCK_FLUSH, BLOCK_READ, RECV, REVOKE, SEND, TRANSFER,
        };
        use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
        use kernel_core::dest_scope;

        /// The dialog's rights on each operation lane (4.3).
        const LANE: u64 = SEND | TRANSFER | REVOKE;
        const VERIFY: bool = cfg!(feature = "test-volume-dest-verify");
        /// destination_core::DATA_START: the first extent sector.
        const DATA_START: u64 = 16;
        /// The order nibble of one contiguous data run.
        const DATA_NIBBLE: u64 = 0xD;

        /// Order nibbles 17-32.
        static ORDER2: AtomicU64 = AtomicU64::new(0);
        /// The first data sector: fixed at DATA_START after FORMAT; the
        /// second export (case 41) starts where the first one ended, so its
        /// first data write sets it (MAX until then) and the host pins it.
        const FIRST: u64 = if cfg!(feature = "test-volume-dest-export-2") {
            u64::MAX
        } else {
            DATA_START
        };
        static DATA_FIRST: AtomicU64 = AtomicU64::new(FIRST);
        static DATA_NEXT: AtomicU64 = AtomicU64::new(FIRST);
        static DATA_OPEN: AtomicU64 = AtomicU64::new(0);
        #[cfg(feature = "test-volume-dest-full")]
        static APPEND_FULL: AtomicU64 = AtomicU64::new(0);
        /// Service replies to the portal by status: Access, Corrupt.
        #[cfg(any(
            feature = "test-volume-dest-restore",
            feature = "test-volume-dest-verify",
            feature = "test-volume-dest-export-tail",
            feature = "test-volume-dest-export-badseal"
        ))]
        static REFUSALS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        /// Successful dialog revokes, and disk-1 writes and flushes counted
        /// when the first one completed (MAX before).
        static REVOKES: AtomicU64 = AtomicU64::new(0);
        static AT_REVOKE: [AtomicU64; 2] = [const { AtomicU64::new(u64::MAX) }; 2];
        /// The portal's refusal probes as it reports them (word 656), and the
        /// mask of probe inputs passed (bit n: offset 184 + 8n) because their
        /// value names no portal handle.
        #[cfg(feature = "test-volume-dest-export-tail")]
        static PROBES: AtomicU64 = AtomicU64::new(0);
        #[cfg(feature = "test-volume-dest-export-tail")]
        static FOREIGN: AtomicU64 = AtomicU64::new(0);
        #[cfg(feature = "test-volume-dest-export-tail")]
        static PORTAL_REPLY: AtomicU64 = AtomicU64::new(u64::MAX);
        #[cfg(feature = "test-volume-dest-export-tail")]
        static PROBE_OPS: AtomicU64 = AtomicU64::new(u64::MAX);

        /// N22: the portal is waiting for hand-over. A valid empty RECV
        /// queue has length exactly zero. Do not infer this from reply counts.
        #[cfg(feature = "test-volume-dest-export-tail")]
        pub(super) fn sender_gate(phase: u64) -> u64 {
            if phase == 0 {
                return 0;
            }
            let before = PROBE_OPS.swap(u64::MAX, Relaxed);
            if before != u64::MAX {
                let ready = m4::engine().endpoint_queue_ready(
                    PIDS[1].load(Relaxed),
                    PORTAL_REPLY.load(Relaxed),
                    RECV,
                );
                if ready != Ok(false)
                    || COUNTS[3].load(Relaxed) != 0
                    || OPS.iter().map(|op| op.load(Relaxed)).sum::<u64>() != before
                {
                    fail(b"DEST_SENDER");
                }
                print_number(b"DEST:PORTAL:REPLYQ=", 0);
            }
            1
        }

        /// Service SEND: control reply, portal reply.
        static SERVICE_SENDS: [AtomicU64; 2] = [const { AtomicU64::new(u64::MAX) }; 2];
        /// Dialog SEND: control, hand-over; its lane-1 handle.
        static DIALOG_SENDS: [AtomicU64; 2] = [const { AtomicU64::new(u64::MAX) }; 2];
        static DIALOG_LANE: AtomicU64 = AtomicU64::new(u64::MAX);
        static LANE_OBJECT: AtomicU64 = AtomicU64::new(u64::MAX);
        /// Portal: volume ingress SEND, volume reply RECV, hand-over RECV,
        /// and the lane handle it received (MAX until then).
        static PORTAL: [AtomicU64; 4] = [const { AtomicU64::new(u64::MAX) }; 4];
        #[cfg(feature = "test-volume-dest-export-red")]
        static RED: AtomicU64 = AtomicU64::new(u64::MAX);
        /// Service control replies, service portal replies, dialog control
        /// sends, hand-overs, portal lane sends, portal volume sends, dialog lane sends.
        static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
        /// Portal words 600, 608, 616, 648, 680.
        static REPORT: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
        pub(in super::super) static VOLUME_ACCESS: AtomicU64 = AtomicU64::new(0);
        /// Rights masks of the 4.3 handles beyond HANDLES, then the portal's
        /// handle count and its received lane mask.
        static MASKS: [AtomicU64; 15] = [const { AtomicU64::new(0) }; 15];
        /// Dialog and portal PIDs, for the hand-over check.
        static PIDS: [AtomicU64; 2] = [const { AtomicU64::new(u64::MAX) }; 2];

        /// The volume endpoints: domain 0 is the portal's (the only process
        /// with SEND on the ingress and RECV on the reply endpoint, which it
        /// owns); domain 1 stays the service's own, as in case 34.
        #[cfg(not(feature = "test-volume-dest-verify"))]
        pub(in super::super) fn volume_endpoints(
            e: &mut Engine,
            service: u64,
            [_dialog, portal]: [u64; 2],
            r: &mut Runtime,
        ) {
            let ingress = e.create_endpoint(service).unwrap();
            let reply = e.create_endpoint(portal).unwrap();
            PORTAL[0].store(
                e.bootstrap_delegate(service, ingress, portal, SEND)
                    .unwrap(),
                Relaxed,
            );
            // RED control only: the exception widened to the dialog, which
            // the reach check below must refuse (DEST_ESCAPE).
            #[cfg(feature = "test-volume-dest-export-red")]
            RED.store(
                e.bootstrap_delegate(service, ingress, _dialog, SEND)
                    .unwrap(),
                Relaxed,
            );
            r.roots[0] = e.derive(service, ingress, RECV).unwrap();
            r.replies[0] = e.bootstrap_delegate(portal, reply, service, SEND).unwrap();
            PORTAL[1].store(e.derive(portal, reply, RECV).unwrap(), Relaxed);
            e.close(service, ingress).unwrap();
            e.close(portal, reply).unwrap();
            let ingress = e.create_endpoint(service).unwrap();
            let reply = e.create_endpoint(service).unwrap();
            r.roots[1] = e.derive(service, ingress, RECV).unwrap();
            r.replies[1] = e.derive(service, reply, SEND).unwrap();
            e.close(service, ingress).unwrap();
            e.close(service, reply).unwrap();
        }

        /// An endpoint `owner` creates: its RECV and one SEND for `sender`.
        fn owned(e: &mut Engine, owner: u64, sender: u64) -> (u64, u64) {
            let endpoint = e.create_endpoint(owner).unwrap();
            let recv = e.derive(owner, endpoint, RECV).unwrap();
            let send = e.bootstrap_delegate(owner, endpoint, sender, SEND).unwrap();
            e.close(owner, endpoint).unwrap();
            (recv, send)
        }

        pub(in super::super) fn grant(s: &mut State, e: &mut Engine, volume: [u64; 5]) {
            let pids = [0, 1, 2, 3].map(|slot| s.processes[slot].pid);
            let [owner, service, dialog, portal] = pids;
            let usage = |e: &Engine| pids.map(|pid| e.process_usage(pid).unwrap().handles);
            let (before, held) = (e.stats(), usage(e));
            let scope = BlockScope {
                device: dest_scope::DEVICE,
                first_sector: dest_scope::absolute(0, dest_scope::SECTORS)
                    .unwrap_or_else(|| fail(b"DEST_SCOPE")),
                sector_count: dest_scope::SECTORS,
            };
            match runtime().lanes[1].device.as_ref() {
                Some(d) if scope.first_sector + scope.sector_count < d.capacity => {}
                _ => fail(b"DEST_SCOPE"),
            }
            // Both cold readers mount the destination with one flush and no writes.
            let (source, target) = if VERIFY {
                (BLOCK_READ | BLOCK_FLUSH, BLOCK_READ)
            } else if cfg!(feature = "test-volume-dest-restore") {
                (BLOCK_READ | BLOCK_FLUSH, BLOCK)
            } else {
                (BLOCK, BLOCK_READ)
            };
            let block = e
                .create_block_device_with_rights(service, scope, source)
                .unwrap();
            // Lane 0 is control (dialog SEND); lanes 1-3 carry operations.
            let mut service_recv = [0; 4];
            let mut dialog_lanes = [0; 4];
            for lane in 0..4 {
                let endpoint = e.create_endpoint(service).unwrap();
                service_recv[lane] = e.derive(service, endpoint, RECV).unwrap();
                let rights = if lane == 0 { SEND } else { LANE };
                dialog_lanes[lane] = e
                    .bootstrap_delegate(service, endpoint, dialog, rights)
                    .unwrap();
                e.close(service, endpoint).unwrap();
            }
            let (dialog_recv, service_control) = owned(e, dialog, service);
            let (portal_recv, service_portal) = owned(e, portal, service);
            let (portal_hand, dialog_hand) = owned(e, portal, dialog);
            let masks = [
                block_mask(e, service, block),
                endpoint_mask(e, service, service_recv[0]),
                endpoint_mask(e, service, service_control),
                endpoint_mask(e, dialog, dialog_lanes[0]),
                endpoint_mask(e, dialog, dialog_recv),
            ];
            let more = [
                endpoint_mask(e, service, service_recv[1]),
                endpoint_mask(e, service, service_recv[2]),
                endpoint_mask(e, service, service_recv[3]),
                endpoint_mask(e, service, service_portal),
                endpoint_mask(e, dialog, dialog_lanes[1]),
                endpoint_mask(e, dialog, dialog_lanes[2]),
                endpoint_mask(e, dialog, dialog_lanes[3]),
                endpoint_mask(e, dialog, dialog_hand),
                endpoint_mask(e, portal, portal_recv),
                endpoint_mask(e, portal, portal_hand),
                endpoint_mask(e, portal, PORTAL[0].load(Relaxed)),
                endpoint_mask(e, portal, PORTAL[1].load(Relaxed)),
                block_mask(e, owner, volume[4]),
            ];
            let (send, receive, held_volume) = if VERIFY { (0, 0, 0) } else { (SEND, RECV, 2) };
            if masks != [source, RECV, SEND, SEND, RECV]
                || more
                    != [
                        RECV, RECV, RECV, SEND, LANE, LANE, LANE, SEND, RECV, RECV, send, receive,
                        target,
                    ]
            {
                fail(b"DEST_HANDLE_RIGHTS");
            }
            let auth = e.check_block(service, block, source).unwrap();
            if auth.scope() != scope {
                fail(b"DEST_SCOPE");
            }
            // One object per endpoint, reached by exactly its two sides.
            let lanes = [0, 1, 2, 3].map(|lane| object(e, service, service_recv[lane]));
            let pairs = [
                (lanes[0], object(e, dialog, dialog_lanes[0])),
                (lanes[1], object(e, dialog, dialog_lanes[1])),
                (lanes[2], object(e, dialog, dialog_lanes[2])),
                (lanes[3], object(e, dialog, dialog_lanes[3])),
                (
                    object(e, dialog, dialog_recv),
                    object(e, service, service_control),
                ),
                (
                    object(e, portal, portal_recv),
                    object(e, service, service_portal),
                ),
                (
                    object(e, portal, portal_hand),
                    object(e, dialog, dialog_hand),
                ),
                #[cfg(not(feature = "test-volume-dest-verify"))]
                (
                    object(e, owner, volume[0]),
                    object(e, portal, PORTAL[0].load(Relaxed)),
                ),
                #[cfg(not(feature = "test-volume-dest-verify"))]
                (
                    object(e, portal, PORTAL[1].load(Relaxed)),
                    object(e, owner, volume[2]),
                ),
            ];
            for (index, (a, b)) in pairs.iter().enumerate() {
                if a.is_none() || a != b || pairs[..index].iter().any(|(c, _)| c == a) {
                    fail(b"DEST_ENDPOINTS");
                }
            }
            // Who may reach which object, as [owner, service, dialog, portal];
            // every other (process, handle value) pair must miss it.
            const OWNER: [bool; 4] = [true, false, false, false];
            const SERVICE_DIALOG: [bool; 4] = [false, true, true, false];
            let guarded = [
                (object(e, service, block), [false, true, false, false]),
                (pairs[0].0, SERVICE_DIALOG),
                (pairs[1].0, SERVICE_DIALOG),
                (pairs[2].0, SERVICE_DIALOG),
                (pairs[3].0, SERVICE_DIALOG),
                (pairs[4].0, SERVICE_DIALOG),
                (pairs[5].0, [false, true, false, true]),
                (pairs[6].0, [false, false, true, true]),
                (object(e, owner, volume[0]), [true, false, false, !VERIFY]),
                (object(e, owner, volume[2]), [true, false, false, !VERIFY]),
                (object(e, owner, volume[1]), OWNER),
                (object(e, owner, volume[3]), OWNER),
                (object(e, owner, volume[4]), OWNER),
            ];
            let values = [
                block,
                service_recv[0],
                service_recv[1],
                service_recv[2],
                service_recv[3],
                service_control,
                service_portal,
                dialog_lanes[0],
                dialog_lanes[1],
                dialog_lanes[2],
                dialog_lanes[3],
                dialog_recv,
                dialog_hand,
                portal_recv,
                portal_hand,
                #[cfg(not(feature = "test-volume-dest-verify"))]
                PORTAL[0].load(Relaxed),
                #[cfg(not(feature = "test-volume-dest-verify"))]
                PORTAL[1].load(Relaxed),
                volume[0],
                volume[1],
                volume[2],
                volume[3],
                volume[4],
                #[cfg(feature = "test-volume-dest-export-red")]
                RED.load(Relaxed),
            ];
            let mut refused = 0;
            for (index, pid) in pids.into_iter().enumerate() {
                for value in values {
                    let reached = object(e, pid, value);
                    for (target, allowed) in guarded {
                        if target.is_some() && reached == target && !allowed[index] {
                            fail(b"DEST_ESCAPE");
                        }
                    }
                    refused += u64::from(reached.is_none());
                }
            }
            // SG2: after the originals are closed, exactly one block object,
            // seven endpoints and fifteen handles were added, and each dest
            // process holds exactly its 4.3 set. Only export and restore
            // received a volume pair before this grant.
            let after = e.stats();
            if (after.block_objects, after.endpoints, after.handles)
                != (
                    before.block_objects + 1,
                    before.endpoints + 7,
                    before.handles + 15,
                )
                || usage(e) != [held[0], 7, 6, 2 + held_volume]
                || held[1..] != [0, 0, held_volume]
            {
                fail(b"DEST_HANDLE_COUNT");
            }
            for (slot, value) in masks.into_iter().chain([7, 6, refused]).enumerate() {
                HANDLES[slot].store(value, Relaxed);
            }
            for (slot, value) in more.into_iter().chain([2 + held_volume as u64]).enumerate() {
                MASKS[slot].store(value, Relaxed);
            }
            KEY.store(auth.object_key(), Relaxed);
            SERVICE_SENDS[0].store(service_control, Relaxed);
            SERVICE_SENDS[1].store(service_portal, Relaxed);
            DIALOG_SENDS[0].store(dialog_lanes[0], Relaxed);
            DIALOG_SENDS[1].store(dialog_hand, Relaxed);
            DIALOG_LANE.store(dialog_lanes[1], Relaxed);
            LANE_OBJECT.store(lanes[1].unwrap(), Relaxed);
            PORTAL[2].store(portal_hand, Relaxed);
            #[cfg(feature = "test-volume-dest-export-tail")]
            PORTAL_REPLY.store(portal_recv, Relaxed);
            PIDS[0].store(dialog, Relaxed);
            PIDS[1].store(portal, Relaxed);
            // The volume service serves domain 0 for the portal alone.
            put(s, 0, 160, portal);
            for (offset, value) in [
                (48, block),
                (56, service_recv[0]),
                (64, service_control),
                (72, service_portal),
                (80, service_recv[1]),
                (88, service_recv[2]),
                (96, service_recv[3]),
                (160, portal),
            ] {
                put(s, 1, offset, value);
            }
            for (offset, value) in [
                (56, dialog_recv),
                (64, dialog_lanes[0]),
                (72, dialog_hand),
                (80, dialog_lanes[1]),
                (176, service),
            ] {
                put(s, 2, offset, value);
            }
            for (offset, value) in [
                (56, portal_recv),
                (64, portal_hand),
                (72, if VERIFY { 0 } else { PORTAL[0].load(Relaxed) }),
                (80, if VERIFY { 0 } else { PORTAL[1].load(Relaxed) }),
                (160, dialog),
                (168, service),
                (176, if VERIFY { 0 } else { owner }),
            ] {
                put(s, 3, offset, value);
            }
            // Case 40: the handle values that name the control lane, lanes 2
            // and 3 and the volume's domain-1 endpoints in their holders. They
            // are probe inputs, not authority: each ring-3 SEND on them must be
            // refused as a bad handle. A value that also names a portal handle
            // (tables are per process) would probe the portal's own object, so
            // it is passed as 0 (skipped); the DEST_ESCAPE reach check above
            // already proves no portal handle reaches these objects. The report
            // shows which values were probed at ring 3.
            #[cfg(feature = "test-volume-dest-export-tail")]
            for (bit, (offset, value)) in [
                (184, dialog_lanes[0]),
                (192, dialog_lanes[2]),
                (200, dialog_lanes[3]),
                (208, volume[1]),
                (216, volume[3]),
            ]
            .into_iter()
            .enumerate()
            {
                let foreign = object(e, portal, value).is_none();
                FOREIGN.fetch_or(u64::from(foreign) << bit, Relaxed);
                put(s, 3, offset, if foreign { value } else { 0 });
            }
        }

        /// SG4: each process sends only on its granted SEND handles; the one
        /// handle in flight is the dialog's single hand-over of SEND on lane 1.
        pub(in super::super) fn sent(slot: usize, handle: u64, message: &Message) {
            let counter = match slot {
                1 if handle == SERVICE_SENDS[0].load(Relaxed) => 0,
                1 if handle == SERVICE_SENDS[1].load(Relaxed) => 1,
                2 if handle == DIALOG_SENDS[0].load(Relaxed) => 2,
                2 if handle == DIALOG_SENDS[1].load(Relaxed) => 3,
                #[cfg(feature = "test-volume-dest-export-tail")]
                2 if handle == DIALOG_LANE.load(Relaxed) && COUNTS[3].load(Relaxed) == 0 => {
                    PROBE_OPS.store(OPS.iter().map(|op| op.load(Relaxed)).sum(), Relaxed);
                    6
                }
                3 if handle == PORTAL[3].load(Relaxed) => 4,
                3 if !VERIFY && handle == PORTAL[0].load(Relaxed) => 5,
                _ => fail(b"DEST_SEND_HANDLE"),
            };
            let handover = message.cap_count == 1
                && message.caps[0].handle == DIALOG_LANE.load(Relaxed)
                && message.caps[0].rights == SEND;
            if (counter == 3) != (message.cap_count != 0)
                || counter == 3 && (!handover || COUNTS[3].load(Relaxed) != 0)
            {
                fail(b"DEST_CAP_ATTACHED");
            }
            COUNTS[counter].fetch_add(1, Relaxed);
            #[cfg(feature = "test-volume-dest-full")]
            if counter == 4 || counter == 1 {
                // N15: CREATE (3), then only APPEND (4). A SEAL or any
                // request after the first Full reply invalidates this boot.
                let op = u16::from_le_bytes([message.data[2], message.data[3]]);
                let first = COUNTS[counter].load(Relaxed) == 1;
                if op != (if first { 3 } else { 4 }) || APPEND_FULL.load(Relaxed) != 0 {
                    fail(b"DEST_FULL_ORDER");
                }
                if counter == 1 && !first && message.data[44..48] == (-17i32).to_le_bytes() {
                    APPEND_FULL.fetch_add(1, Relaxed);
                }
            }
            #[cfg(any(
                feature = "test-volume-dest-restore",
                feature = "test-volume-dest-verify",
                feature = "test-volume-dest-export-tail",
                feature = "test-volume-dest-export-badseal"
            ))]
            if counter == 1 {
                // The status the service gave the portal (wire offset 44):
                // Access -5 and Corrupt -18, counted by the kernel.
                let status = [44, 45, 46, 47].map(|at| message.data[at]);
                match i32::from_le_bytes(status) {
                    -5 => REFUSALS[0].fetch_add(1, Relaxed),
                    -18 => REFUSALS[1].fetch_add(1, Relaxed),
                    _ => 0,
                };
            }
        }

        // Both handles are unique, non-derivable and non-transferable. The
        // portal must lose its volume ingress before UNBIND, not just at exit.
        #[cfg(feature = "test-volume-dest-export-tail")]
        pub(super) fn check_volume_closed() {
            let engine = m4::engine();
            let portal = PIDS[1].load(Relaxed);
            if PORTAL[..2]
                .iter()
                .any(|handle| object(engine, portal, handle.load(Relaxed)).is_some())
            {
                fail(b"DEST_VOLUME_STILL_OPEN");
            }
        }

        /// The dialog's revoke of its lane node (case 40): disk-1 writes and
        /// flushes at that moment, so that the report can show none followed.
        #[cfg(feature = "test-volume-dest-export-tail")]
        pub(in super::super) fn cap_event(slot: usize, number: u64) {
            if slot == 2 && number == 0x12 && REVOKES.fetch_add(1, Relaxed) == 0 {
                AT_REVOKE[0].store(OPS[1].load(Relaxed), Relaxed);
                AT_REVOKE[1].store(OPS[2].load(Relaxed), Relaxed);
            }
        }

        /// The portal's received lane handle is SEND only, on lane 1's object.
        pub(in super::super) fn received(slot: usize, handle: u64, message: &Message) {
            if message.cap_count == 0 {
                return;
            }
            let e = m4::engine();
            let (cap, portal) = (message.caps[0].handle, PIDS[1].load(Relaxed));
            let mask = endpoint_mask(e, portal, cap);
            if slot != 3
                || handle != PORTAL[2].load(Relaxed)
                || message.cap_count != 1
                || message.sender_pid != PIDS[0].load(Relaxed)
                || PORTAL[3].load(Relaxed) != u64::MAX
                || mask != SEND
                || object(e, portal, cap) != Some(LANE_OBJECT.load(Relaxed))
            {
                fail(b"DEST_CAP_RECEIVED");
            }
            MASKS[14].store(mask, Relaxed);
            PORTAL[3].store(cap, Relaxed);
        }

        /// Order of a write: catalog sectors 0-7, then one nibble for each
        /// contiguous data run from DATA_START (a run continues only while no
        /// other nibble came between); `None` is refused.
        pub(super) fn write_nibble(relative: u64) -> Option<Option<u64>> {
            if relative < 8 {
                return Some(Some(relative));
            }
            let mut first = DATA_FIRST.load(Relaxed);
            if first == u64::MAX {
                // Case 41 only: the first data write past the catalog area.
                if relative < DATA_START {
                    return None;
                }
                DATA_FIRST.store(relative, Relaxed);
                DATA_NEXT.store(relative, Relaxed);
                first = relative;
            }
            let next = DATA_NEXT.load(Relaxed);
            if relative != next || next != first && DATA_OPEN.load(Relaxed) == 0 {
                return None;
            }
            DATA_NEXT.store(next + 1, Relaxed);
            Some((next == first).then_some(DATA_NIBBLE))
        }

        pub(super) fn push(nibble: u64, length: u64) {
            let word = if length < 16 { &ORDER } else { &ORDER2 };
            word.store(word.load(Relaxed) << 4 | nibble, Relaxed);
            DATA_OPEN.store(u64::from(nibble == DATA_NIBBLE), Relaxed);
        }

        pub(super) fn snapshot(s: &State) {
            for (index, offset) in [600, 608, 616, 648, 680].into_iter().enumerate() {
                REPORT[index].store(word(s, 3, offset), Relaxed);
            }
            #[cfg(feature = "test-volume-dest-export-tail")]
            PROBES.store(word(s, 3, 656), Relaxed);
            if REPORT[3].load(Relaxed) != 0 {
                print_number(b"VOLUME:DEST:PORTAL_FAILURE:", REPORT[3].load(Relaxed));
                // The kernel's own count of Corrupt replies to the portal, so
                // SEAL and VERIFY refusals have independent service evidence.
                #[cfg(any(
                    feature = "test-volume-dest-export-badseal",
                    feature = "test-volume-dest-verify"
                ))]
                print_number(
                    b"VOLUME:DEST:PORTAL_CORRUPT_REPLIES:",
                    REFUSALS[1].load(Relaxed),
                );
            }
        }

        /// Only the designated target may be written, the order fit, and every exchange was answered: control
        /// requests by control replies, lane requests by portal replies.
        pub(in super::super) fn io_ok(r: &Runtime) -> bool {
            let ops = OPS.each_ref().map(|op| op.load(Relaxed));
            let counts = COUNTS.each_ref().map(|n| n.load(Relaxed));
            // Control exchanges: INFO, FORMAT, INFO, BIND, INFO; the tail adds
            // UNBIND; the second export and restore skip FORMAT (INFO, BIND, INFO).
            let control = if cfg!(feature = "test-volume-dest-export-tail") {
                6
            } else if cfg!(any(
                feature = "test-volume-dest-export-2",
                feature = "test-volume-dest-restore",
                feature = "test-volume-dest-verify"
            )) {
                3
            } else {
                5
            };
            // The tail: exactly one revoke, and no disk-1 write or flush after it.
            let revoked = !cfg!(feature = "test-volume-dest-export-tail")
                || REVOKES.load(Relaxed) == 1
                    && AT_REVOKE[0].load(Relaxed) == ops[1]
                    && AT_REVOKE[1].load(Relaxed) == ops[2];
            let disks = if VERIFY {
                ops[0] > 0 && ops[1..] == [0, 1] && r.device_ops[0][1..] == [0, 0]
            } else if cfg!(feature = "test-volume-dest-restore") {
                ops[0] > 0 && ops[1..] == [0, 1] && r.device_ops[0][1..].iter().all(|n| *n > 0)
            } else {
                r.device_ops[0][1..] == [0, 0]
            };
            let volume_refusals = if VERIFY { 0 } else { 3 };
            r.device_ops[1] == ops
                && disks
                && ORDER_BAD.load(Relaxed) == 0
                && revoked
                && counts[0] == control
                && counts[2] == control
                && counts[3] == 1
                && counts[1] == counts[4]
                && counts[4] >= 3
                && (counts[5] == 0) == VERIFY
                && PORTAL[3].load(Relaxed) != u64::MAX
                && DRIVER[3].load(Relaxed) == 0
                && REPORT[3].load(Relaxed) == 0
                && REPORT[4].load(Relaxed) == volume_refusals
                && VOLUME_ACCESS.load(Relaxed) == volume_refusals
        }

        pub(super) fn report() {
            let counts = COUNTS.each_ref().map(|n| n.load(Relaxed));
            let masks = MASKS.each_ref().map(|n| n.load(Relaxed));
            let portal = REPORT.each_ref().map(|n| n.load(Relaxed));
            for (label, value) in [
                (&b"DEST:IO:ORDER2="[..], ORDER2.load(Relaxed)),
                (
                    b"DEST:IO:DATA_SECTORS=",
                    DATA_NEXT.load(Relaxed) - DATA_FIRST.load(Relaxed),
                ),
                (b"DEST:IO:SERVICE_REPLIES=", counts[0]),
                (b"DEST:IO:PORTAL_REPLIES=", counts[1]),
                (b"DEST:IO:DIALOG_SENDS=", counts[2]),
                (b"DEST:IO:HANDOVERS=", counts[3]),
                (b"DEST:IO:PORTAL_LANE_SENDS=", counts[4]),
                (b"DEST:IO:PORTAL_VOLUME_SENDS=", counts[5]),
                (
                    b"DEST:IO:VOLUME_ACCESS_REPLIES=",
                    VOLUME_ACCESS.load(Relaxed),
                ),
                (b"DEST:PORTAL:VOLUME_REFUSALS=", portal[4]),
                (b"DEST:HANDLES:SERVICE:LANE1=", masks[0]),
                (b"DEST:HANDLES:SERVICE:LANE2=", masks[1]),
                (b"DEST:HANDLES:SERVICE:LANE3=", masks[2]),
                (b"DEST:HANDLES:SERVICE:PORTAL_REPLY=", masks[3]),
                (b"DEST:HANDLES:DRIVER:LANE1=", masks[4]),
                (b"DEST:HANDLES:DRIVER:LANE2=", masks[5]),
                (b"DEST:HANDLES:DRIVER:LANE3=", masks[6]),
                (b"DEST:HANDLES:DRIVER:HANDOVER=", masks[7]),
                (b"DEST:HANDLES:PORTAL:REPLY=", masks[8]),
                (b"DEST:HANDLES:PORTAL:HANDOVER=", masks[9]),
                (b"DEST:HANDLES:PORTAL:VOLUME_SEND=", masks[10]),
                (b"DEST:HANDLES:PORTAL:VOLUME_REPLY=", masks[11]),
                (b"DEST:HANDLES:VOLUME:BLOCK=", masks[12]),
                (b"DEST:HANDLES:PORTAL:COUNT=", masks[13]),
                (b"DEST:HANDLES:PORTAL:LANE=", masks[14]),
                #[cfg(not(any(
                    feature = "test-volume-dest-restore",
                    feature = "test-volume-dest-full",
                    feature = "test-volume-dest-verify"
                )))]
                (b"DEST:EXPORT:ENTRY=", portal[0]),
                #[cfg(not(any(
                    feature = "test-volume-dest-restore",
                    feature = "test-volume-dest-full",
                    feature = "test-volume-dest-verify"
                )))]
                (b"DEST:EXPORT:LENGTH=", portal[1]),
                #[cfg(not(any(
                    feature = "test-volume-dest-restore",
                    feature = "test-volume-dest-full",
                    feature = "test-volume-dest-verify"
                )))]
                (b"DEST:EXPORT:TRAILER=", portal[2]),
            ] {
                print_number(label, value);
            }
            #[cfg(feature = "test-volume-dest-full")]
            {
                print_number(b"DEST:PORTAL:APPEND_STATUS=", portal[0]);
                print_number(b"DEST:IO:APPEND_FULL_REPLIES=", APPEND_FULL.load(Relaxed));
            }
            #[cfg(feature = "test-volume-dest-restore")]
            {
                print_number(b"DEST:RESTORE:ENTRY=", portal[0]);
                print_number(b"DEST:RESTORE:RESTORED=", portal[1]);
                print_number(b"DEST:RESTORE:CONFLICTS=", portal[2]);
                print_number(b"DEST:IO:PORTAL_ACCESS_REPLIES=", REFUSALS[0].load(Relaxed));
            }
            #[cfg(feature = "test-volume-dest-verify")]
            {
                print_number(b"DEST:VERIFY:ENTRY=", portal[0]);
                print_number(b"DEST:VERIFY:GENERATION=", portal[1]);
                print_number(b"DEST:VERIFY:OBJECTS=", portal[2]);
                print_number(b"DEST:IO:PORTAL_ACCESS_REPLIES=", REFUSALS[0].load(Relaxed));
            }
            // Case 40: the revoke point and what followed it (kernel counts),
            // the kernel's count of Access replies to the portal and the
            // portal's own count of refused probes.
            #[cfg(feature = "test-volume-dest-export-tail")]
            {
                let ops = OPS.each_ref().map(|op| op.load(Relaxed));
                for (label, value) in [
                    (&b"DEST:IO:DIALOG_REVOKES="[..], REVOKES.load(Relaxed)),
                    (b"DEST:IO:DIALOG_LANE_SENDS=", counts[6]),
                    (
                        b"DEST:IO:WRITES_AFTER_REVOKE=",
                        ops[1].wrapping_sub(AT_REVOKE[0].load(Relaxed)),
                    ),
                    (
                        b"DEST:IO:FLUSHES_AFTER_REVOKE=",
                        ops[2].wrapping_sub(AT_REVOKE[1].load(Relaxed)),
                    ),
                    (b"DEST:IO:PORTAL_ACCESS_REPLIES=", REFUSALS[0].load(Relaxed)),
                    (b"DEST:PORTAL:PROBES=", PROBES.load(Relaxed)),
                    (b"DEST:PORTAL:FOREIGN_MASK=", FOREIGN.load(Relaxed)),
                ] {
                    print_number(label, value);
                }
            }
            #[cfg(feature = "test-volume-dest-export-2")]
            print_number(b"DEST:IO:DATA_FIRST=", DATA_FIRST.load(Relaxed));
        }
    }
}

#[cfg(all(
    feature = "test-volume-dest-format",
    any(
        feature = "test-volume-k5",
        feature = "test-volume-o13-latch",
        feature = "test-volume-o13-latch-0x44",
        feature = "native-system-power"
    )
))]
compile_error!("test-volume-dest-format is a separate boot");

#[cfg(any(
    all(
        feature = "test-volume-dest-format-red",
        feature = "test-volume-dest-format-revoke"
    ),
    all(
        feature = "test-volume-dest-format-red",
        feature = "test-volume-dest-format-closed"
    ),
    all(
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed"
    ),
))]
compile_error!("dest-format red, revoke and closed are separate TEST boots");

#[cfg(all(
    feature = "test-volume-dest-grant-once",
    any(
        feature = "test-volume-dest-format-red",
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed"
    )
))]
compile_error!("dest-grant-once is a separate TEST boot");

#[cfg(all(
    feature = "test-volume-dest-export",
    any(
        feature = "test-volume-dest-format-red",
        feature = "test-volume-dest-format-revoke",
        feature = "test-volume-dest-format-closed",
        feature = "test-volume-dest-grant-once"
    )
))]
compile_error!("dest-export is a separate TEST boot");

#[cfg(any(
    all(
        feature = "test-volume-dest-restore",
        feature = "test-volume-dest-verify"
    ),
    all(
        any(
            feature = "test-volume-dest-restore",
            feature = "test-volume-dest-verify"
        ),
        any(
            feature = "test-volume-dest-export-tail",
            feature = "test-volume-dest-export-2",
            feature = "test-volume-dest-export-red",
            feature = "test-volume-dest-export-badseal"
        )
    ),
    all(
        feature = "test-volume-dest-export-tail",
        any(
            feature = "test-volume-dest-export-red",
            feature = "test-volume-dest-export-badseal",
            feature = "test-volume-dest-export-2"
        )
    ),
    all(
        feature = "test-volume-dest-export-2",
        any(
            feature = "test-volume-dest-export-red",
            feature = "test-volume-dest-export-badseal"
        )
    ),
    all(
        feature = "test-volume-dest-export-red",
        feature = "test-volume-dest-export-badseal"
    )
))]
compile_error!("each dest-export stage is a separate TEST boot");

#[cfg(all(
    feature = "test-volume-k5",
    any(
        feature = "test-volume-o13-latch",
        feature = "test-volume-o13-latch-0x44",
        feature = "native-system-power"
    )
))]
compile_error!("test-volume-k5 is a separate boot");

fn case() -> u64 {
    if cfg!(feature = "test-volume-recover") {
        1
    } else if cfg!(feature = "test-volume-cut-data") || cfg!(feature = "test-volume-reset-data") {
        2
    } else if cfg!(feature = "test-volume-cut-table") {
        3
    } else if cfg!(feature = "test-volume-recover-cut") {
        4
    } else if cfg!(feature = "test-volume-corrupt") || cfg!(feature = "test-volume-foreign") {
        5
    } else if cfg!(feature = "test-volume-cut-txn") {
        6
    } else if cfg!(feature = "test-volume-archive-export") {
        7
    } else if cfg!(feature = "test-volume-archive-restore") {
        8
    } else if cfg!(feature = "test-volume-archive-corrupt") {
        9
    } else if cfg!(feature = "test-volume-archive-conflict") {
        10
    } else if cfg!(feature = "test-volume-archive-full") {
        11
    } else if cfg!(feature = "test-volume-archive-ustar") {
        12
    } else if cfg!(feature = "test-volume-archive-disk-export") {
        13
    } else if cfg!(feature = "test-volume-archive-disk-restore") {
        14
    } else if cfg!(feature = "test-volume-archive-disk-absent") {
        15
    } else if cfg!(feature = "test-volume-archive-disk-small") {
        16
    } else if cfg!(feature = "test-volume-archive-disk-wrong") {
        17
    } else if cfg!(feature = "test-volume-archive-disk-cut") {
        18
    } else if cfg!(feature = "test-volume-archive-disk-verify") {
        19
    } else if cfg!(feature = "test-volume-install") {
        // S09 L2 install cases: outside archive_case(), so no archive grant or I/O.
        20
    } else if cfg!(feature = "test-volume-install-recover") {
        21
    } else if cfg!(feature = "test-volume-install-cut") {
        22
    } else if cfg!(feature = "test-volume-settings") {
        23
    } else if cfg!(feature = "test-volume-settings-recover") {
        24
    } else if cfg!(feature = "test-volume-l2-export") {
        // S09 phase 3 L2 cases on the device-1 archive disk; flow == case.
        25
    } else if cfg!(feature = "test-volume-l2-restore") {
        26
    } else if cfg!(feature = "test-volume-l2-corrupt") {
        27
    } else if cfg!(feature = "test-volume-l2-used") {
        28
    } else if cfg!(feature = "test-volume-l2-restore-cut") {
        29
    } else if cfg!(feature = "test-volume-recover-l2-cut") {
        30
    } else if cfg!(feature = "test-volume-o13-latch") {
        // S09 O13 N38 slice 1 on the device-1 disk; flow == case.
        31
    } else if cfg!(feature = "test-volume-o13-latch-0x44") {
        // S09 O13 N38 (f/d/g/l) on the device-1 disk. The flow equals the case.
        32
    } else if cfg!(feature = "test-volume-o13-offline") {
        44
    } else if cfg!(feature = "test-volume-o13-kill") {
        45
    } else if cfg!(feature = "test-volume-k5") {
        // S09 K5 per-disk admission on the device-1 disk; flow == case.
        33
    } else if cfg!(feature = "test-volume-dest-format-revoke") {
        35
    } else if cfg!(feature = "test-volume-dest-format-closed") {
        36
    } else if cfg!(feature = "test-volume-search") {
        // Native case 37 for wire opcode SEARCH (24): A's app in both slots
        // (VOLUME-CONTENT-SEARCH.md); results judged by tools/run_search.py.
        37
    } else if cfg!(feature = "test-volume-dest-export-tail") {
        // S09 R5 dest-export-tail: case 39, then UNBIND, revoke and probes.
        40
    } else if cfg!(feature = "test-volume-dest-export-2") {
        // S09 R5 dest-export-2: a second export into the same destination.
        41
    } else if cfg!(feature = "test-volume-dest-restore") {
        42
    } else if cfg!(feature = "test-volume-dest-verify") {
        43
    } else if cfg!(feature = "test-volume-dest-export") {
        // S09 R5 dest-export: dest-format, then the portal's sealed export.
        39
    } else if cfg!(feature = "test-volume-dest-grant-once") {
        // S09 R5 N32: the dest-format flow, then the post-exit grant census.
        38
    } else if cfg!(feature = "test-volume-dest-format") {
        // S09 R5 dest-format: the destination service on the device-1 disk.
        34
    } else {
        0
    }
}
/// Device-level read-only mount (emulator, virtio negotiation and service).
fn read_only() -> bool {
    cfg!(feature = "test-system-recover") || matches!(case(), 1 | 4 | 5 | 21 | 24 | 28 | 30 | 43)
}
/// Archive export (also into a too-small target, or followed by the ustar
/// export) writes only the archive range: the device stays writable, but the
/// volume service receives READ alone.
fn service_read_only() -> bool {
    read_only() || matches!(case(), 7 | 11 | 12 | 13 | 15 | 16 | 34..=36 | 38..=41)
}
/// Portal flow for word 112: the archive-device cases reuse the device-0
/// flows (the portal addresses its scope relatively); absent (15) and the
/// power cut (18) have flows of their own.
fn flow() -> u64 {
    match case() {
        13 => 7,
        14 => 8,
        16 => 11,
        17 | 19 => 9,
        other => other,
    }
}
/// Archive-device cases: the portal's grant is on device 1, except the
/// wrong-device case (17), where device 1 holds the archive but the portal
/// is granted the device-0 archive range.
fn archive_device() -> bool {
    matches!(case(), 13..=16 | 18 | 19 | 25..=33 | 44..=45)
}
/// Cases with an archive grant to the portal: the S09 v1 archive cases and
/// the L2 cases; the install and settings cases (20..=24) keep zero archive I/O.
fn archive_case() -> bool {
    matches!(case(), 7..=19 | 25..=33 | 44..=45)
}
/// Device 1 negotiates writes in the export, too-small, power-cut and L2
/// export cases. Destination boots also require FLUSH at mount. The archive
/// restore, wrong-device, verify and L2 26..=30 cases attach it read-only.
fn device1_writable() -> bool {
    !installing() && matches!(case(), 13 | 15 | 16 | 18 | 25 | 31 | 32 | 34..=36 | 38..=45)
}
fn marker() -> &'static [u8] {
    match case() {
        0 => b"VOLUME:CASE:NORMAL:PASS\n",
        1 => b"VOLUME:CASE:RECOVER:PASS\n",
        4 => b"VOLUME:CASE:RECOVER_CUT:PASS\n",
        5 => b"VOLUME:CASE:CORRUPT:PASS\n",
        7 => b"VOLUME:CASE:ARCHIVE_EXPORT:PASS\n",
        8 => b"VOLUME:CASE:ARCHIVE_RESTORE:PASS\n",
        9 => b"VOLUME:CASE:ARCHIVE_CORRUPT:PASS\n",
        10 => b"VOLUME:CASE:ARCHIVE_CONFLICT:PASS\n",
        11 => b"VOLUME:CASE:ARCHIVE_FULL:PASS\n",
        12 => b"VOLUME:CASE:ARCHIVE_USTAR:PASS\n",
        13 => b"VOLUME:CASE:ARCHIVE_DISK_EXPORT:PASS\n",
        14 => b"VOLUME:CASE:ARCHIVE_DISK_RESTORE:PASS\n",
        15 => b"VOLUME:CASE:ARCHIVE_DISK_ABSENT:PASS\n",
        16 => b"VOLUME:CASE:ARCHIVE_DISK_SMALL:PASS\n",
        17 => b"VOLUME:CASE:ARCHIVE_DISK_WRONG:PASS\n",
        19 => b"VOLUME:CASE:ARCHIVE_DISK_VERIFY:PASS\n",
        20 => b"VOLUME:CASE:INSTALL:PASS\n",
        21 => b"VOLUME:CASE:INSTALL_RECOVER:PASS\n",
        23 => b"VOLUME:CASE:SETTINGS:PASS\n",
        24 => b"VOLUME:CASE:SETTINGS_RECOVER:PASS\n",
        25 => b"VOLUME:CASE:L2_EXPORT:PASS\n",
        26 => b"VOLUME:CASE:L2_RESTORE:PASS\n",
        27 => b"VOLUME:CASE:L2_CORRUPT:PASS\n",
        28 => b"VOLUME:CASE:L2_USED:PASS\n",
        30 => b"VOLUME:CASE:RECOVER_L2_CUT:PASS\n",
        31 => b"VOLUME:CASE:O13_LATCH:PASS\n",
        32 => b"VOLUME:CASE:O13_LATCH_0X44:PASS\n",
        33 => b"VOLUME:CASE:K5:PASS\n",
        44 => b"VOLUME:CASE:O13_OFFLINE:PASS\n",
        45 => b"VOLUME:CASE:O13_KILL:PASS\n",
        34 => b"DEST:CASE:dest-format:PASS\n",
        35 => b"DEST:CASE:dest-format-revoke:PASS\n",
        36 => b"DEST:CASE:dest-format-closed:PASS\n",
        37 => b"VOLUME:CASE:SEARCH:PASS\n",
        38 => b"DEST:CASE:dest-grant-once:PASS\n",
        39 => b"DEST:CASE:dest-export:PASS\n",
        40 => b"DEST:CASE:dest-export-tail:PASS\n",
        41 if cfg!(feature = "test-volume-dest-full") => b"DEST:CASE:dest-full:PASS\n",
        41 => b"DEST:CASE:dest-export-2:PASS\n",
        42 => b"DEST:CASE:dest-restore:PASS\n",
        43 if cfg!(feature = "test-volume-dest-full-verify") => {
            b"DEST:CASE:dest-full-verify:PASS\n"
        }
        43 => b"DEST:CASE:dest-verify:PASS\n",
        _ => b"VOLUME:FAIL:CUT_NOT_OBSERVED\n",
    }
}
fn fail(reason: &[u8]) -> ! {
    serial::write(b"VOLUME:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}
/// Diagnostic only: completion latency and timeout counters of the broker, so
/// a failing run shows whether a missed deadline preceded the failure. Printed
/// on success and before the run-level failures that user behaviour can cause.
fn broker_diagnostic(r: &Runtime) {
    print_number(
        b"VOLUME:BROKER:MAX_COMPLETION_TICKS:",
        r.max_completion_ticks,
    );
    print_number(b"VOLUME:BROKER:TIMEOUTS:", r.timeouts);
    for (index, lane) in r.lanes.iter().enumerate() {
        if lane.policy.phase() == Phase::Published {
            print_number(
                if index == 0 {
                    b"VOLUME:BROKER:OUTSTANDING_TICKS:"
                } else {
                    b"VOLUME:BROKER:OUTSTANDING_TICKS_DISK1:"
                },
                r.now.saturating_sub(lane.published_at),
            );
        }
    }
}
fn put(s: &State, slot: usize, offset: u64, value: u64) {
    write_word(s.processes[slot].physical(DATA + offset), value);
}
fn word(s: &State, slot: usize, offset: u64) -> u64 {
    read_word(s.processes[slot].physical(DATA + offset))
}

fn dma_pool(
    frames: &mut Frames<FRAME_COUNT>,
    kernel: &mut Paging,
    paired: bool,
) -> (DmaPool, Option<u64>) {
    let mut pages = [0; 4];
    for page in &mut pages {
        *page = frames
            .allocate(Owner::Kernel, paging::zero_dynamic)
            .unwrap();
        kernel.map(frames, *page, *page, true, false);
    }
    let (bounce, tail) = if paired {
        let [first, second] = frames
            .allocate_kernel_pair(paging::zero_dynamic)
            .expect("virtio read pages");
        (first, Some(second))
    } else {
        (
            frames
                .allocate(Owner::Kernel, paging::zero_dynamic)
                .unwrap(),
            None,
        )
    };
    for page in [Some(bounce), tail].into_iter().flatten() {
        kernel.map(frames, page, page, true, false);
    }
    let pool = DmaPool {
        descriptors: pages[0],
        available: pages[1],
        used: pages[2],
        request: pages[3],
        bounce,
    };
    pool.validate(PAGE * FRAME_COUNT as u64).unwrap();
    (pool, tail)
}
fn pool_pages(pool: DmaPool, tail: Option<u64>) -> impl Iterator<Item = u64> {
    [
        Some(pool.descriptors),
        Some(pool.available),
        Some(pool.used),
        Some(pool.request),
        Some(pool.bounce),
        tail,
    ]
    .into_iter()
    .flatten()
}
/// Called only after reset0 and BME-off. Keep the legacy five-page Device
/// available for its existing failure/quarantine stop path.
fn drop_pair_witness(lane: &mut Lane) {
    if lane.read_tail.is_some() {
        lane.device = None;
    }
}
/// # Safety
/// The validated endpoint mappings and every pool page are exclusively kernel-owned
/// and pinned to reboot. The optional tail is the allocator-returned adjacent frame,
/// identity-mapped supervisor writable/NX. Any previous paired Device has been dropped
/// only after status0 and BME-off, so no old pair witness remains live.
unsafe fn initialize_device(
    info: Discovery,
    mapped: [u64; 6],
    pool: DmaPool,
    tail: Option<u64>,
    writable: bool,
) -> Result<Device, virtio_core::Error> {
    if let Some(second) = tail {
        // SAFETY: The caller retains both real frame allocations and mappings;
        // the witness checks layout, never substitutes pointer arithmetic for ownership.
        let pages = unsafe { ReadPairPages::from_owned_pages(pool, pool.bounce, second, second) }?;
        // SAFETY: Same endpoint, permanent mappings and retained six-page reservation.
        unsafe { Device::initialize_profile_read_pair(info, mapped, pool, pages, writable, false) }
    } else {
        // SAFETY: Same existing five-page initialization contract.
        unsafe { Device::initialize_profile(info, mapped, pool, writable, false) }
    }
}
fn paired_read(op: Operation) -> bool {
    matches!(
        op,
        Operation::Read {
            offset: 0,
            length: 8192,
            ..
        }
    )
}
/// Map the validated BAR subregions one page at a time, supervisor NX/UC.
fn map_regions(
    frames: &mut Frames<FRAME_COUNT>,
    kernel: &mut Paging,
    info: &Discovery,
    mapped: &[u64; 6],
) {
    for region in [
        info.regions.common,
        info.regions.notify,
        info.regions.isr,
        info.regions.device,
    ] {
        let index = region.bar as usize;
        let bar = info.bars[index];
        let first = u64::from(region.offset) & !(PAGE - 1);
        let end = (u64::from(region.offset) + u64::from(region.length) + PAGE - 1) & !(PAGE - 1);
        for offset in (first..end).step_by(PAGE as usize) {
            let va = mapped[index] + offset;
            let pa = bar.base + offset;
            if kernel.leaf(va) == 0 {
                kernel.map_mmio(frames, va, pa).unwrap();
            }
            assert_eq!(kernel.leaf(va) & (4 | NX | 8 | 16), NX | 8 | 16);
        }
    }
}

pub fn prepare(frames: &mut Frames<FRAME_COUNT>, kernel: &mut Paging) {
    #[cfg(feature = "native-window-session-try")]
    if cfg!(feature = "native-window-session-try") {
        return memory::prepare(&mut runtime().lanes[0]);
    }
    #[cfg(feature = "native-window-session-installer")]
    if installing() {
        install::prepare_copy(&mut runtime().lanes[1]);
        // Never substitute a different disk for the refused NVMe target.
        if runtime().target_sector_mismatch {
            return;
        }
    }
    #[cfg(feature = "native-window-session-net")]
    if runtime().lanes[0].nvme.is_some() {
        return;
    }
    let (pool, tail) = dma_pool(frames, kernel, cfg!(feature = "native-window-session-net"));
    runtime().lanes[0].pool = pool;
    runtime().lanes[0].read_tail = tail;
    if cfg!(feature = "test-volume-archive-device") && !installing() {
        prepare_second_device(frames, kernel, virtio_blk_driver::Function::Archive);
    }
    let info = match virtio_blk_driver::discover() {
        Ok(i) => i,
        Err(_) => {
            runtime().lanes[0].offline = -14;
            return;
        }
    };
    let mut mapped = [0u64; 6];
    for region in [
        info.regions.common,
        info.regions.notify,
        info.regions.isr,
        info.regions.device,
    ] {
        let index = region.bar as usize;
        let bar = info.bars[index];
        assert!(bar.base >= 0x80000000 && bar.size <= 65536);
        mapped[index] = 0x3f000000 + index as u64 * 65536;
    }
    map_regions(frames, kernel, &info, &mapped);
    // SAFETY: All validated BAR subregions have permanent supervisor UC/NX
    // mappings; distinct owned kernel RAM pages, including the allocated tail,
    // remain pinned to reboot.
    let device = unsafe { initialize_device(info, mapped, pool, tail, !read_only()) };
    let r = runtime();
    r.lanes[0].info = Some(info);
    r.lanes[0].mapped = mapped;
    match device {
        Ok(d) => {
            r.lanes[0].device = Some(d);
            r.lanes[0].policy.reset_completed(true).unwrap();
        }
        Err(_) => {
            r.lanes[0].offline = -14;
            r.lanes[0].quarantined = true;
        }
    }
    #[cfg(feature = "native-window-session")]
    {
        let confirmed = token::erase();
        runtime().confirmed = confirmed;
    }
}

/// Lane 1 exists: the copy of the medium of an installer start, or the test archive disk.
fn second_lane() -> bool {
    cfg!(feature = "test-volume-archive-device") || installing()
}
/// The system started from an installation medium.
fn installing() -> bool {
    #[cfg(feature = "native-window-session-installer")]
    if crate::m2::from_medium() {
        return true;
    }
    false
}

/// Second disk. Absence or any failure sets lane 1
/// offline (-14) and never touches lane 0. Lane 1 has its own Policy (K5),
/// brought up here on a successful initialisation.
fn prepare_second_device(
    frames: &mut Frames<FRAME_COUNT>,
    kernel: &mut Paging,
    function: virtio_blk_driver::Function,
) {
    let (pool, tail) = dma_pool(frames, kernel, false);
    let zero = &runtime().lanes[0];
    for page in pool_pages(pool, tail) {
        assert!(
            !pool_pages(zero.pool, zero.read_tail).any(|other| other == page),
            "device DMA pools overlap"
        );
    }
    let lane = &mut runtime().lanes[1];
    lane.pool = pool;
    lane.read_tail = tail;
    lane.offline = -14;
    let Ok(info) = virtio_blk_driver::discover_function(function) else {
        return;
    };
    // One compact window: every needed region in a single BAR that fits it.
    let index = info.regions.common.bar as usize;
    let bar = info.bars[index];
    let regions = [
        info.regions.common,
        info.regions.notify,
        info.regions.isr,
        info.regions.device,
    ];
    if bar.base < 0x80000000
        || bar.size > DEVICE1_MMIO_SIZE
        || regions.iter().any(|region| {
            region.bar as usize != index
                || u64::from(region.offset) + u64::from(region.length) > DEVICE1_MMIO_SIZE
        })
    {
        return;
    }
    // The window must be unmapped: never reuse a leaf another device left.
    let mut va = DEVICE1_MMIO;
    while va < DEVICE1_MMIO + DEVICE1_MMIO_SIZE {
        if kernel.leaf(va) != 0 {
            return;
        }
        va += PAGE;
    }
    let mut mapped = [0u64; 6];
    mapped[index] = DEVICE1_MMIO;
    map_regions(frames, kernel, &info, &mapped);
    // SAFETY: The single validated BAR's subregions have permanent supervisor
    // UC/NX mappings in a window no other device uses; five distinct owned
    // kernel RAM pages, disjoint from lane 0's pool, remain pinned to reboot.
    let device = unsafe { initialize_device(info, mapped, pool, tail, device1_writable()) };
    let lane = &mut runtime().lanes[1];
    lane.info = Some(info);
    lane.mapped = mapped;
    match device {
        Ok(d) => {
            lane.device = Some(d);
            lane.policy.reset_completed(true).unwrap();
            lane.offline = 0;
        }
        Err(_) => lane.quarantined = true,
    }
}

fn releasable_frames(s: &State) -> usize {
    let mut total = 0usize;
    for process in &s.processes[..s.amount] {
        if process.status == Status::Dead {
            continue;
        }
        let Some(paging) = process.paging.as_ref() else {
            fail(b"MISSING_ADDRESS_SPACE");
        };
        total = total
            .checked_add(process.count)
            .and_then(|value| value.checked_add(process.kernel_frames.len()))
            .and_then(|value| value.checked_add(paging.owned_table_count()))
            .unwrap_or_else(|| fail(b"FRAME_COUNT_OVERFLOW"));
    }
    total
}

pub fn manifest(s: &mut State) {
    if s.amount != SLOTS {
        fail(b"PROCESS_COUNT");
    }
    let e = m4::engine();
    for slot in 0..SLOTS {
        e.register(s.processes[slot].pid).unwrap();
    }
    let service = s.processes[0].pid;
    let clients = [s.processes[1].pid, s.processes[2].pid];
    let r = runtime();
    // FORMAT and VERIFY: no destination process may reach the volume service (SG3).
    #[cfg(all(
        feature = "test-volume-dest-format",
        any(
            not(feature = "test-volume-dest-export"),
            feature = "test-volume-dest-verify"
        )
    ))]
    dest_test::volume_endpoints(e, service, r);
    // Case 39: the 4.1/4.2 exception, domain 0 for the portal alone.
    #[cfg(all(
        feature = "test-volume-dest-export",
        not(feature = "test-volume-dest-verify")
    ))]
    dest_test::export::volume_endpoints(e, service, [s.processes[2].pid, s.processes[3].pid], r);
    #[cfg(not(feature = "test-volume-dest-format"))]
    for (domain, client) in clients.into_iter().enumerate() {
        let ingress = e.create_endpoint(service).unwrap();
        let reply = e.create_endpoint(client).unwrap();
        r.client_send[domain] = e
            .bootstrap_delegate(service, ingress, client, SEND)
            .unwrap();
        r.roots[domain] = e.derive(service, ingress, RECV).unwrap();
        r.replies[domain] = e.bootstrap_delegate(client, reply, service, SEND).unwrap();
        r.client_reply[domain] = e.derive(client, reply, RECV).unwrap();
        e.close(service, ingress).unwrap();
        e.close(client, reply).unwrap();
    }
    // Recovery fixtures mount the same image read-only at the emulator, the
    // virtio feature negotiation and this capability; only READ is granted.
    let rights = if service_read_only() {
        BLOCK_READ
    } else {
        BLOCK_READ | BLOCK_WRITE | BLOCK_FLUSH
    };
    let block = e
        .create_block_device_with_rights(
            service,
            BlockScope {
                device: 0,
                first_sector: FIRST_SECTOR,
                sector_count: SECTORS,
            },
            rights,
        )
        .unwrap();
    for slot in 0..SLOTS {
        for (offset, value) in [
            (0, slot as u64),
            (32, 1),
            (40, 0),
            (112, flow()),
            (160, clients[0]),
            (168, clients[1]),
            (176, service),
            (456, 0),
            (464, 0),
        ] {
            put(s, slot, offset, value);
        }
    }
    for (offset, value) in [
        (48, block),
        (56, r.roots[0]),
        (80, r.roots[1]),
        (88, r.replies[0]),
        (72, r.replies[1]),
        // Bit 1 requires the restricted R5 service even on a read-only mount.
        (
            120,
            u64::from(service_read_only())
                | (u64::from(cfg!(feature = "test-volume-dest-export")) << 1),
        ),
        (192, 0),
        (232, 0),
    ] {
        put(s, 0, offset, value);
    }
    #[cfg(not(feature = "test-volume-dest-format"))]
    for domain in 0..2 {
        put(s, domain + 1, 56, r.client_reply[domain]);
        put(s, domain + 1, 64, r.client_send[domain]);
        // Apps hold endpoint handles only: no block right of any kind.
        for handle in [r.client_send[domain], r.client_reply[domain]] {
            if e.check_block(clients[domain], handle, BLOCK_READ).is_ok() {
                fail(b"APP_BLOCK_RIGHT");
            }
        }
        if e.check_endpoint(clients[domain], r.client_send[domain], RECV)
            .is_ok()
        {
            fail(b"APP_RECV_ON_SEND");
        }
    }
    if service_read_only()
        && (e.check_block(service, block, BLOCK_WRITE).is_ok()
            || e.check_block(service, block, BLOCK_FLUSH).is_ok())
    {
        fail(b"READONLY_RIGHTS");
    }
    if archive_case() {
        archive_grant(s, e, service, clients, block);
    }
    #[cfg(all(
        feature = "test-volume-dest-format",
        not(feature = "test-volume-dest-export")
    ))]
    dest_test::grant(
        s,
        e,
        [r.roots[0], r.roots[1], r.replies[0], r.replies[1], block],
    );
    #[cfg(feature = "test-volume-dest-export")]
    dest_test::export::grant(
        s,
        e,
        [r.roots[0], r.roots[1], r.replies[0], r.replies[1], block],
    );
    if !e.check_invariants() {
        fail(b"MANIFEST_ENGINE");
    }
    s.free_baseline = s
        .free_count()
        .checked_add(releasable_frames(s))
        .unwrap_or_else(|| fail(b"FRAME_BASELINE_OVERFLOW"));
    serial::write(b"VOLUME:MANIFEST:PASS\n");
}

/// S09 fixture grant: the slot-1 portal alone receives the archive range;
/// export READ|WRITE|FLUSH; restore, corrupt and conflict READ only; the
/// full-target export READ|WRITE|FLUSH on the first FULL_SECTORS only; the
/// ustar export READ|WRITE|FLUSH on the same range as export. The service and
/// slot 2 keep exactly their earlier authority.
///
/// Archive-device cases (13..=19 except 17) grant a range of device 1 from
/// sector 0 instead and never the device-0 archive range; the wrong-device
/// case (17) grants the device-0 range while device 1 holds the archive.
fn archive_grant(s: &mut State, e: &mut Engine, service: u64, clients: [u64; 2], block: u64) {
    let writes = matches!(
        case(),
        7 | 11 | 12 | 13 | 15 | 16 | 18 | 25 | 31 | 32 | 44..=45
    );
    let device = u32::from(archive_device());
    let scope = BlockScope {
        device,
        first_sector: if device == 1 { 0 } else { ARCHIVE_FIRST_SECTOR },
        sector_count: match case() {
            11 | 16 => FULL_SECTORS,
            // N38 (f): the mixed-overlap scope [0, 15) over entries [0, 10), [10, 20).
            32 => 15,
            _ => ARCHIVE_SECTORS,
        },
    };
    // The scope must end below the disk so the portal's probe past it is a
    // scope refusal. An absent device 1 has no capacity: its grant stays,
    // so the portal meets the device error itself.
    if let Some(d) = runtime().lanes[device as usize].device.as_ref() {
        if scope.first_sector + scope.sector_count >= d.capacity {
            fail(b"ARCHIVE_DEVICE_SCOPE");
        }
    }
    let rights = if writes {
        BLOCK_READ | BLOCK_WRITE | BLOCK_FLUSH
    } else {
        BLOCK_READ
    };
    // N38 (f): DERIVE only so the kernel can give the portal a READ-only node
    // of this object below (latch44_test::grant); the portal never derives.
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    let rights = rights | capability_core::DERIVE;
    let handles = |e: &Engine| {
        [service, clients[0], clients[1]].map(|pid| e.process_usage(pid).unwrap().handles)
    };
    let (before, held) = (e.stats(), handles(e));
    let handle = e
        .create_block_device_with_rights(clients[0], scope, rights)
        .unwrap();
    // No handle enumeration exists, so count instead: exactly one new block
    // object, node and handle, and that handle sits in the portal; service
    // and slot 2 hold exactly what they held, so neither can reach it.
    let after = e.stats();
    if (after.block_objects, after.nodes, after.handles)
        != (
            before.block_objects + 1,
            before.nodes + 1,
            before.handles + 1,
        )
        || handles(e) != [held[0], held[1] + 1, held[2]]
    {
        fail(b"ARCHIVE_ESCAPE");
    }
    let auth = e.check_block(clients[0], handle, rights).unwrap();
    if auth.scope() != scope {
        fail(b"ARCHIVE_SCOPE");
    }
    if !writes
        && (e.check_block(clients[0], handle, BLOCK_WRITE).is_ok()
            || e.check_block(clients[0], handle, BLOCK_FLUSH).is_ok())
    {
        fail(b"ARCHIVE_READONLY_RIGHTS");
    }
    if e.check_block(service, block, 0)
        .is_ok_and(|volume| volume.object_key() == auth.object_key() || volume.scope().device != 0)
    {
        fail(b"ARCHIVE_ESCAPE");
    }
    // The portal's handle value used by the service or slot 2 must not reach
    // the archive object: handles are per process. Count the refusals.
    if device == 1 {
        for pid in [service, clients[1]] {
            match e.check_block(pid, handle, 0) {
                Ok(other)
                    if other.object_key() == auth.object_key() || other.scope().device != 0 =>
                {
                    fail(b"ARCHIVE_ESCAPE")
                }
                Ok(_) => {}
                Err(_) => runtime().device1_denials += 1,
            }
        }
    }
    // N38 (g): the WRITE error covers only the first range. The sectorless
    // FLUSH error must fence both untouched ranges as well.
    #[cfg(feature = "test-volume-o13-latch")]
    for (first, count) in [(0, 5), (5, 1), (6, ARCHIVE_SECTORS - 6)] {
        if runtime().lanes[1]
            .policy
            .register_latch(first, count)
            .is_err()
        {
            fail(b"LATCH_REGISTER");
        }
    }
    // N38 (f): test-scripted entries and the portal's extra handle shapes,
    // after the escape count above (which covers the archive object only).
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    latch44_test::grant(s, e, clients[0], handle);
    #[cfg(feature = "test-volume-o13-offline")]
    offline_test::grant(runtime());
    #[cfg(feature = "test-volume-o13-kill")]
    kill_test::grant(runtime());
    runtime().archive_key = Some(auth.object_key());
    put(s, 1, 504, handle);
}

fn err(e: virtio_core::Error) -> i64 {
    use virtio_core::Error::*;
    match e {
        Busy | Pending => -8,
        Range | Invalid | WrongTicket | StaleEpoch => -1,
        Protocol => -15,
        Io | Unsupported => -12,
        Timeout => -13,
        Offline | Exhausted => -14,
    }
}
fn operation_index(op: Operation) -> usize {
    match op {
        Operation::Read { .. } | Operation::Identity | Operation::Zero { .. } => 0,
        Operation::Write { .. } => 1,
        Operation::Flush => 2,
    }
}
fn required(op: Operation) -> u64 {
    match op {
        Operation::Read { .. } | Operation::Identity | Operation::Zero { .. } => BLOCK_READ,
        Operation::Write { .. } => BLOCK_WRITE,
        Operation::Flush => BLOCK_FLUSH,
    }
}
/// Whole sectors of the caller's own memory, validated before any copy.
fn block_plan(
    s: &State,
    slot: usize,
    pointer: u64,
    length: u64,
    output: bool,
) -> Result<user::CopyPlan, i64> {
    let p = &s.processes[slot];
    user::block_plan(pointer, length, p.pid, output, |va| {
        let (physical, writable, _, user) = p.paging.as_ref()?.permissions(va)?;
        let page = physical & !(PAGE - 1);
        let Owner::User(owner, _) = s.frames.owner(page).ok()? else {
            return None;
        };
        Some(user::PageAccess {
            physical: page,
            owner,
            user,
            writable,
        })
    })
    .map_err(|_| -3)
}
fn block_read_plan(
    s: &State,
    slot: usize,
    pointer: u64,
    length: u64,
) -> Result<user::ChunkPlan<3>, i64> {
    let p = &s.processes[slot];
    p.paging
        .as_ref()
        .ok_or(-3)?
        .block_read_plan(&s.frames, pointer, length, p.pid)
        .map_err(|_| -3)
}
fn input_bytes(s: &State, slot: usize, pointer: u64, length: u64) -> Result<&'static [u8], i64> {
    // Static: a page is too much for the kernel stack.
    static mut INPUT: [u8; RUN] = [0; RUN];
    let plan = block_plan(s, slot, pointer, length, false)?;
    // SAFETY: As `runtime`: KERNEL held and IF0, and `device_call`, the only
    // caller, ends its use before the next system call can come here.
    let bytes = unsafe { &mut (&mut *ptr::addr_of_mut!(INPUT))[..length as usize] };
    m4::read_plan_into(&plan, bytes);
    Ok(bytes)
}

pub fn syscall(s: &mut State, slot: usize, n: u64, a: [u64; 6]) -> (i64, u64) {
    let result = quarantine_code(device_call(s, slot, n, a));
    #[cfg(feature = "test-system-s3")]
    super::system::after_wake(slot, n, result.err().unwrap_or(0));
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    if n == 0x44 {
        latch44_test::called(s, slot, a[0], result);
    } else if n == 0x41 && slot == 2 && on_archive(s, slot, a[0]) {
        latch44_test::polled(a[1], result);
    }
    match result {
        Ok(v) => (0, v),
        Err(code) => {
            // Apps hold no volume block capability: every app call to it
            // fails at the authority check before any device effect. Calls
            // on the S09 portal's own archive object (pending polls, its
            // scope probe) are not authority denials and are not counted.
            #[cfg(not(feature = "native-system"))]
            if slot > 0 && !on_archive(s, slot, a[0]) {
                runtime().app_device_denials[slot - 1] += 1;
            }
            (code, 0)
        }
    }
}

#[cfg(not(feature = "native-system"))]
fn on_archive(s: &State, slot: usize, handle: u64) -> bool {
    runtime().archive_key.is_some_and(|key| {
        m4::engine()
            .check_block(s.processes[slot].pid, handle, 0)
            .is_ok_and(|auth| auth.object_key() == key)
    })
}

/// Transfer hint only; the broker still validates the lane and request shape.
pub(super) fn read_limit() -> u64 {
    // shortcut: 4096-byte namespaces keep 4KiB batches until scope alignment is advertised.
    #[cfg(feature = "native-window-session-net")]
    if runtime().lanes[0]
        .nvme
        .as_mut()
        .and_then(|port| port.disk.device())
        .and_then(|device| device.disk())
        .is_some_and(|disk| disk.sector_bytes == 512)
    {
        return 8192;
    }
    if runtime().lanes[0].virtio_read_pair() {
        return 8192;
    }
    RUN as u64
}

/// Most bytes of one 0x46. 0: this start or this disk has no such call.
pub(super) fn zero_limit() -> u64 {
    #[cfg(feature = "native-window-session-installer")]
    if let Some(device) = runtime().lanes[0]
        .nvme
        .as_mut()
        .and_then(|port| port.disk.device())
    {
        return device.zero_limit() * 512;
    }
    0
}

/// 0x40 scalar checks: length 1..=128, 1..=8 whole sectors, or exactly
/// 8192 bytes on an admitted paired-read lane (-11 otherwise); whole sectors require offset 0 (-1).
fn read_range(a: [u64; 6], read_pair: bool) -> Result<(), i64> {
    if whole_sectors(a[3]) || read_pair && a[3] == 8192 {
        return if a[2] == 0 { Ok(()) } else { Err(-1) };
    }
    if a[3] == 0 || a[3] > 128 {
        return Err(-11);
    }
    if a[2].checked_add(a[3]).filter(|v| *v <= 512).is_none() {
        return Err(-1);
    }
    Ok(())
}

/// O13 syscall 0x44 (S09 2.7, L2): a WRITE holder latches every destination
/// entry wholly inside its scope. Shape, authority and range only: it ignores
/// the lane's offline, reset, error and phase state (the service calls it when
/// the lane is stuck) and performs no device access. Idempotent.
fn latch(s: &State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    if a[1..].iter().any(|v| *v != 0) {
        return Err(-1);
    }
    let auth = m4::engine()
        .check_block(s.processes[slot].pid, a[0], BLOCK_WRITE)
        .map_err(|e| e.code())?;
    let scope = auth.scope();
    let dev = match scope.device {
        0 => 0,
        1 if second_lane() => 1,
        _ => return Err(-5),
    };
    // Range (no whole entry inside the scope) is -5 here, not err()'s -1.
    runtime().lanes[dev]
        .policy
        .latch_scope(scope.first_sector, scope.sector_count)
        .map(|()| 0)
        .map_err(|_| -5)
}

/// Generic broker: authority, scope, ticket binding and bounded copies only.
fn device_call(s: &mut State, slot: usize, n: u64, a: [u64; 6]) -> Result<u64, i64> {
    if n == 0x44 {
        return latch(s, slot, a);
    }
    if !(matches!(n, 0x40..=0x43) || matches!(n, 0x45 | 0x46) && installing()) {
        return Err(-2);
    }
    if n == 0x45 && (a[2] != install::DRIVE as u64 || a[3] != 0)
        || a[4] != 0
        || a[5] != 0
        || n == 0x46 && a[2] != 0
        || n == 0x43 && a[1..4].iter().any(|v| *v != 0)
    {
        return Err(-1);
    }
    // A poll names the 320-byte envelope, or the exact buffer of a READ of whole
    // sectors, which gets the bytes without an envelope.
    if matches!(n, 0x41 | 0x42)
        && !whole_sectors(a[3])
        && !(n == 0x41 && a[3] == 8192)
        && !(n == 0x41 && (a[3] == 320 || a[3] == install::DRIVE as u64 && installing()))
    {
        return Err(-11);
    }
    // ADR-H05-S3-SYSTEM-20261123: the wake reset the device. Every later
    // request is refused after the shape checks, before authority, policy,
    // copies or device access; the storage gate left no block authority.
    // After the wake the scalar 0x40 checks keep their codes without an
    // authority check; before the wake they run after authority, unchanged.
    #[cfg(feature = "test-system-s3")]
    if n == 0x40 && device_lost() {
        read_range(a, false)?;
    }
    #[cfg(feature = "test-system-s3")]
    if device_lost() {
        return Err(-14);
    }
    let pid = s.processes[slot].pid;
    let rights = match n {
        0x40 | 0x45 | 0x46 => BLOCK_READ,
        0x42 => BLOCK_WRITE,
        0x43 => BLOCK_FLUSH,
        _ => 0,
    };
    let auth = m4::engine().check_block(pid, a[0], rights).map_err(|e| {
        // Test-profile count only: a right the portal's archive grant lacks.
        #[cfg(all(feature = "test-volume-archive-device", not(feature = "native-system")))]
        if on_archive(s, slot, a[0]) {
            runtime().archive_rights_refusals += 1;
        }
        e.code()
    })?;
    let dev = match auth.scope().device {
        0 => 0,
        1 if second_lane() => 1,
        _ => return Err(-5),
    };
    // The medium is memory, and says nothing about itself.
    if n == 0x45 && dev == 1 {
        return Err(-5);
    }
    // Only the NVMe target has pages for it. For every other disk the installer reads.
    if n == 0x46 {
        let limit = if dev == 0 { zero_limit() } else { 0 };
        if limit == 0 {
            return Err(-5);
        }
        if a[3] == 0 || a[3] > limit || !a[3].is_multiple_of(virtio_core::ZERO_UNIT * 512) {
            return Err(-11);
        }
    }
    // Whatever the rights say: the medium takes no write, and the target only
    // while it is the disk that was checked.
    if matches!(n, 0x42 | 0x43) && installing() && (dev == 1 || !runtime().target_writes) {
        return Err(-5);
    }
    let binding = Binding {
        pid,
        object_key: auth.object_key(),
    };
    if n == 0x41 {
        #[cfg(feature = "test-volume-o13-latch")]
        latch_test::polled(dev);
        // Otherwise the next request would get -8 and end the upload before its flush.
        #[cfg(feature = "test-volume-reset-data")]
        if runtime().lanes[dev].resetting {
            return Err(-8);
        }
        let lane = &runtime().lanes[dev];
        let pending = lane.policy.request();
        let pending = pending.filter(|q| lane.ended_read != Some(q.ticket));
        let request = lane.error.map(|(q, _)| q).or(pending).ok_or(-1)?;
        m4::engine()
            .check_block(pid, a[0], required(request.operation))
            .map_err(|e| e.code())?;
        if request.binding != binding || request.ticket != a[1] {
            return Err(-1);
        }
        // A wrong length or pointer leaves the request for the right poll.
        let whole = matches!(request.operation, Operation::Read { length, .. } if whole_sectors(length) || length == 8192);
        let block_output = if whole {
            if a[3] != u64::from(request.length) {
                return Err(-11);
            }
            Some(block_read_plan(s, slot, a[2], a[3])?)
        } else {
            None
        };
        let output = if whole {
            None
        } else {
            let length = match request.operation {
                Operation::Identity => install::DRIVE as u64,
                _ => 320,
            };
            if a[3] != length {
                return Err(-11);
            }
            Some(m4::plan(s, slot, a[2], length, true).map_err(|e| e.code())?)
        };
        let lane = &mut runtime().lanes[dev];
        if let Some((_, code)) = lane.error.take() {
            #[cfg(feature = "test-volume-o13-latch")]
            if dev == 1 && code == -13 && !request.operation.is_mutating() {
                print_number(b"VOLUME:LATCH:READ_TIMEOUT_POLL:", code.unsigned_abs());
            }
            if lane.policy.peek(binding, a[1]).is_ok() {
                let _ = lane.policy.consume(binding, a[1]);
            } else if !request.operation.is_mutating() {
                // Property 3: the read was ended by a reset that is still
                // running (the Policy drops it at reset completion) or that
                // failed (a quarantined Policy keeps it). Either way a
                // further poll must see no request (-1), never -14.
                lane.ended_read = Some(request.ticket);
            }
            return Err(code);
        }
        let request = lane.policy.peek(binding, a[1]).map_err(err)?;
        if request.completion == Some(Completion::Unknown) {
            lane.policy.consume(binding, a[1]).map_err(err)?;
            return Err(-16);
        }
        if request.completion != Some(Completion::Success) {
            return Err(-8);
        }
        if whole {
            m4::write_plan(
                &block_output.unwrap(),
                &lane.data[..usize::from(request.length)],
            );
            lane.policy.consume(binding, a[1]).map_err(err)?;
            // Once the reader has its bytes, because a reset drops a read that waits.
            #[cfg(feature = "test-volume-reset-data")]
            if runtime().apps[0].phase == 2 {
                use core::sync::atomic::{AtomicBool, Ordering};
                static DONE: AtomicBool = AtomicBool::new(false);
                if !DONE.swap(true, Ordering::Relaxed) {
                    serial::write(b"VOLUME:RESET:READ\n");
                    reset(runtime(), dev, s.ticks);
                }
            }
            return request.receipt(request.length.into()).ok_or(-14);
        }
        let output = output.unwrap();
        if request.operation == Operation::Identity {
            let drive = install::Drive::of(lane).ok_or(-14)?;
            m4::write_plan(&output, &drive.encode());
            lane.policy.consume(binding, a[1]).map_err(err)?;
            #[cfg(feature = "native-window-session-installer")]
            super::window_session::installer::looked(dev, drive.capacity);
            return request.receipt(install::DRIVE as u32).ok_or(-14);
        }
        let mut message = Message::new();
        message.tag = a[1];
        // The answer to `Operation::Zero` is one byte.
        if matches!(
            request.operation,
            Operation::Read { .. } | Operation::Zero { .. }
        ) {
            message.len = u32::from(request.length);
            let start = usize::from(request.offset);
            let end = start + usize::from(request.length);
            message.data[..usize::from(request.length)].copy_from_slice(&lane.data[start..end]);
        }
        let bytes = message.encode();
        m4::write_plan(&output, &bytes);
        assert_eq!(m4::read_plan(&output), bytes);
        // Labelled fixture: the owner receives the normal success reply for
        // init's SHUTDOWN flush, but the broker keeps the completed request
        // exactly as if the owner had never consumed it (review R1 state).
        #[cfg(feature = "test-system-s3-held-completion")]
        if hold_shutdown_flush(request.operation) {
            return request.receipt(message.len).ok_or(-14);
        }
        lane.policy.consume(binding, a[1]).map_err(err)?;
        return request.receipt(message.len).ok_or(-14);
    }
    let op = if n == 0x43 {
        Operation::Flush
    } else if n == 0x45 {
        m4::plan(s, slot, a[1], a[2], true).map_err(|e| e.code())?;
        Operation::Identity
    } else {
        if n == 0x40 {
            read_range(a, runtime().lanes[dev].read_pair())?;
        }
        // READ: a slice counts as its sector. WRITE: checked whole above.
        let count = a[3].div_ceil(512);
        if a[1]
            .checked_add(count)
            .is_none_or(|end| end > auth.scope().sector_count)
        {
            let r = runtime();
            if r.archive_key == Some(auth.object_key()) {
                r.scope_refusals += 1;
            }
            return Err(-5);
        }
        // S09 R5 D1: the dest object maps only through dest_scope::absolute.
        #[cfg(feature = "test-volume-dest-format")]
        let mapped = dest_test::sector(auth.object_key(), a[1], count);
        #[cfg(not(feature = "test-volume-dest-format"))]
        let mapped: Option<Result<u64, i64>> = None;
        let sector = match mapped {
            Some(sector) => sector?,
            None => auth.sector(a[1]).map_err(|e| e.code())?,
        };
        // O13 enforcement: before the input copy, the Policy and any device
        // access, so a latched WRITE changes no counter (N38 (i): -5, not -3).
        if n == 0x42 && (0..count).any(|i| runtime().lanes[dev].policy.write_latched(sector + i)) {
            #[cfg(feature = "test-volume-o13-latch")]
            latch_test::refused(runtime(), dev);
            #[cfg(feature = "test-volume-o13-latch-0x44")]
            latch44_test::write(dev, Operation::Write { sector, count }, true);
            return Err(-5);
        }
        if n == 0x40 {
            Operation::Read {
                sector,
                offset: a[2],
                length: a[3],
            }
        } else if n == 0x46 {
            Operation::Zero { sector, count }
        } else {
            Operation::Write { sector, count }
        }
    };
    let input = if n == 0x42 {
        Some(input_bytes(s, slot, a[2], a[3])?)
    } else {
        None
    };
    submit(s, dev, binding, op, input)
}

/// Give one checked request to the device; the ticket comes back.
fn submit(
    s: &State,
    dev: usize,
    binding: Binding,
    op: Operation,
    input: Option<&[u8]>,
) -> Result<u64, i64> {
    // Also for a request that does not come from `device_call`.
    #[cfg(feature = "test-system-s3")]
    if device_lost() {
        return Err(-14);
    }
    let r = runtime();
    // O13 L1b: from here a device-side refusal of a WRITE or FLUSH latches
    // (latch_operation ignores READ); the lane's own transient -8 does not.
    if r.lanes[dev].offline != 0 {
        #[cfg(feature = "test-volume-o13-offline")]
        if dev == 1 {
            offline_test::before(&r.lanes[dev].policy, op);
        }
        r.lanes[dev].policy.latch_operation(op);
        #[cfg(feature = "test-volume-o13-offline")]
        if dev == 1 {
            offline_test::refused(r, op);
        }
        return Err(r.lanes[dev].offline);
    }
    // K5: only this device's own state can refuse the submission.
    let lane = &mut r.lanes[dev];
    if lane.resetting || lane.error.is_some() || lane.policy.phase() != Phase::Ready {
        #[cfg(feature = "test-volume-o13-latch")]
        if dev == 1 {
            latch_test::busy(r, op, input, s.ticks);
        }
        #[cfg(feature = "test-volume-k5")]
        k5_test::refused(dev, lane, s.ticks);
        return Err(-8);
    }
    #[cfg(feature = "native-window-session-installer")]
    if dev == 1 && installing() {
        return install::read_medium(lane, binding, op, s.ticks);
    }
    #[cfg(feature = "native-window-session-try")]
    if dev == 0 {
        return memory::copy_request(r, binding, op, input, s.ticks);
    }
    let Some(capacity) = lane.capacity() else {
        lane.policy.latch_operation(op);
        return Err(-14);
    };
    let timeout = match op {
        Operation::Flush => FLUSH_TICKS,
        #[cfg(feature = "native-window-session-net")]
        _ if lane.nvme.is_some() => NVME_TIMEOUT,
        Operation::Read { .. }
        | Operation::Write { .. }
        | Operation::Identity
        | Operation::Zero { .. } => TIMEOUT,
    };
    let prepared = if lane.read_pair() {
        lane.policy
            .prepare_nvme_read(binding, op, capacity, s.ticks, timeout)
    } else {
        lane.policy.prepare(binding, op, capacity, s.ticks, timeout)
    };
    let request = match prepared {
        Ok(request) => request,
        // Range is a caller-shape error; every other arm fails closed.
        Err(e @ virtio_core::Error::Range) => return Err(err(e)),
        Err(e) => {
            lane.policy.latch_operation(op);
            return Err(err(e));
        }
    };
    #[cfg(feature = "test-volume-o13-kill")]
    let bad_descriptor = kill_test::prepare_fault(r, dev, op);
    #[cfg(not(feature = "test-volume-o13-kill"))]
    let bad_descriptor = false;
    let prepared = match &mut r.lanes[dev] {
        #[cfg(feature = "native-window-session-net")]
        Lane {
            nvme: Some(port), ..
        } => {
            device_access();
            port.device().and_then(|d| d.prepare_operation(op, input))
        }
        lane => lane
            .device
            .as_mut()
            .ok_or(virtio_core::Error::Offline)
            .and_then(|device| {
                if paired_read(op) {
                    if input.is_some() {
                        return Err(virtio_core::Error::Invalid);
                    }
                    if bad_descriptor {
                        return Err(virtio_core::Error::Protocol);
                    }
                    let Operation::Read { sector, .. } = op else {
                        unreachable!()
                    };
                    device_access();
                    device.prepare_read_pair(sector)
                } else {
                    device_access();
                    device.prepare_operation(op, input, bad_descriptor)
                }
            }),
    };
    if let Err(error) = prepared {
        r.lanes[dev]
            .policy
            .reject_prepared(binding, request.ticket)
            .unwrap();
        r.lanes[dev].policy.latch_operation(op);
        #[cfg(feature = "test-volume-o13-kill")]
        kill_test::rejected(r, dev, op);
        return Err(err(error));
    }
    r.lanes[dev]
        .policy
        .publish(request.epoch, request.ticket)
        .unwrap();
    #[cfg(feature = "native-system-power")]
    let suppress = power_published(op);
    #[cfg(not(feature = "native-system-power"))]
    let suppress = false;
    if let Some(device) = r.lanes[dev].device.as_mut() {
        device_access();
        device.publish_prepared(suppress).unwrap();
    }
    // These two counts are about the volume: what its service wrote, and whether the disk
    // keeps it.
    #[cfg(feature = "native-sign-in")]
    let counts = binding != recovery_request::BINDING;
    #[cfg(not(feature = "native-sign-in"))]
    let counts = true;
    r.publications[operation_index(op)] += u64::from(counts);
    r.device_ops[dev][operation_index(op)] += 1;
    #[cfg(feature = "test-volume-o13-kill")]
    kill_test::published(r, dev, op);
    #[cfg(feature = "test-volume-o13-latch")]
    latch_test::published(r, dev, op, input);
    #[cfg(feature = "test-volume-k5")]
    k5_test::published(r, dev, op);
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    latch44_test::write(dev, op, false);
    if r.archive_key == Some(binding.object_key) {
        r.archive_ops[operation_index(op)] += 1;
    }
    #[cfg(feature = "test-volume-dest-format")]
    dest_test::published(binding.object_key, op);
    r.lanes[dev].published_at = s.ticks;
    // The policy must already count the request as published before the
    // doorbell write. Deliver even an immediate failure on its own ticket.
    #[cfg(feature = "native-window-session-net")]
    if let Some(port) = &mut r.lanes[dev].nvme {
        let now = port.clock.now();
        device_access();
        if let Err(error) = port.device().and_then(|d| d.publish_prepared(now)) {
            let code = if op.is_mutating() { -16 } else { err(error) };
            r.lanes[dev].error = Some((request, code));
            reset(r, dev, s.ticks);
        }
    }
    Ok(request.ticket)
}

/// Reset one lane's device only (K5): its own Policy, deadline and state. A
/// failed reset quarantines that lane alone; the other lane keeps working.
fn reset(r: &mut Runtime, index: usize, now: u64) {
    let lane = &mut r.lanes[index];
    if lane.quarantined {
        return;
    }
    // Review R1: after a validated S3 wake the platform already reset the
    // device; nothing may touch its MMIO or PCI config space again. Owner
    // teardown (`detach`) is the only caller left there (`advance` returns
    // first). The Policy keeps what `exit` left: a completed request is gone
    // (Ready); a published, uncompleted one (never admitted by the SUSPEND
    // gate) leaves publications != completions, so the S5 gate fails closed
    // (-16).
    #[cfg(feature = "test-system-s3")]
    if device_lost() {
        super::system::device_access_suppressed();
        return;
    }
    if index == 0 {
        r.target_writes = false;
    }
    lane.policy.start_reset().unwrap();
    lane.resetting = true;
    #[cfg(feature = "native-window-session")]
    {
        lane.checking_header = false;
    }
    lane.reset_deadline = now + RESET_TIMEOUT;
    // The disk in memory has no device that could acknowledge a reset.
    #[cfg(feature = "native-window-session-try")]
    if index == 0 {
        return lane.finish_reset(true);
    }
    #[cfg(feature = "native-window-session-net")]
    if let Some(port) = &mut lane.nvme {
        if port.drive.is_none() {
            device_access();
            port.disk.close(port.clock.now());
            return lane.finish_reset(false);
        }
        device_access();
        port.disk.restart(port.clock.now());
        lane.reset_deadline = now + NVME_RESET_TIMEOUT;
    }
    if let Some(device) = lane.device.as_mut() {
        device_access();
        device.begin_reset();
    }
}
pub fn detach(pid: u64) {
    let r = runtime();
    let now = r.now;
    for index in 0..r.lanes.len() {
        let lane = &mut r.lanes[index];
        if lane.error.is_some_and(|(q, _)| q.binding.pid == pid) {
            lane.error = None;
        }
        // Not one that failed: that stays a failure of the disk.
        let running = lane.policy.phase() == Phase::Published;
        let exited = lane.policy.exit(pid);
        if let Some(request) = exited.as_ref().filter(|_| running) {
            r.abandoned[operation_index(request.operation)] += 1;
        }
        if exited.is_some_and(|q| lane.ended_read == Some(q.ticket)) {
            lane.ended_read = None;
        }
        if exited.is_some() && !lane.quarantined {
            reset(r, index, now);
        }
    }
}

fn cut(label: &[u8]) -> ! {
    serial::write(label);
    loop {
        // SAFETY: Deliberate IF0 test rendezvous on the kernel stack. No PASS
        // is emitted; the harness must kill this live QEMU child process.
        unsafe {
            asm!("cli; hlt", options(nomem, nostack));
        }
    }
}

fn advance(s: &State) {
    let r = runtime();
    let now = s.ticks;
    r.now = now;
    for index in 0..r.lanes.len() {
        advance_lane(r, index, now);
    }
}

/// K5: one device's reset, timeout and completion progress. A lane never
/// reads or changes the other lane's request state.
fn advance_lane(r: &mut Runtime, index: usize, now: u64) {
    // Review R1: no reset acknowledgement read, re-initialisation or used-ring
    // poll after the S3 wake. Nothing can be active here: the SUSPEND gate
    // admitted only a quiescent broker, every submission since returned -14,
    // and `reset` is latched off the device.
    #[cfg(feature = "test-system-s3")]
    if device_lost() {
        return;
    }
    if r.lanes[index].resetting {
        #[cfg(feature = "native-window-session-net")]
        if let Some(port) = &mut r.lanes[index].nvme {
            let time = port.clock.now();
            if now < r.lanes[index].reset_deadline {
                device_access();
                match port.disk.poll(time) {
                    Ok(false) => return,
                    Ok(true) => return r.lanes[index].finish_reset(true),
                    Err(_) => {}
                }
            }
            device_access();
            port.disk.close(time);
            return r.lanes[index].finish_reset(false);
        }
        #[cfg(feature = "native-window-session")]
        if r.lanes[index].checking_header {
            token::check_after_reset(&mut r.lanes[index], now);
            return;
        }
        // N38(k/f): allow the portal's WRITE or 0x44 before observing the ACK.
        // The broker's actual reset deadline remains in force.
        #[cfg(feature = "test-volume-o13-latch")]
        if index == 1
            && now < r.lanes[index].reset_deadline
            && latch_test::withhold_ack(&r.lanes[index])
        {
            return;
        }
        #[cfg(feature = "test-volume-o13-latch-0x44")]
        if index == 1
            && now < r.lanes[index].reset_deadline
            && latch44_test::withhold_ack(&r.lanes[index])
        {
            return;
        }
        // QEMU acknowledges at once; a slower device lets the service meet the reset.
        #[cfg(feature = "test-window-session-net-settings-fault")]
        if index == 0 && now + RESET_TIMEOUT / 2 < r.lanes[index].reset_deadline {
            return;
        }
        // K5 F2: the acknowledgement is only read later, never earlier.
        #[cfg(feature = "test-volume-k5")]
        if k5_test::withholding(index) && now < r.lanes[index].reset_deadline {
            return;
        }
        let writable = if index == 0 {
            !read_only()
        } else {
            device1_writable()
        };
        let lane = &mut r.lanes[index];
        if lane.device.is_some() {
            device_access();
        }
        if !(cfg!(feature = "test-volume-o13-offline") && index == 1)
            && lane.device.as_ref().is_some_and(Device::reset_acknowledged)
        {
            device_access();
            let before = lane.device.as_ref().unwrap().negotiated();
            // Drop the stopped pair witness before constructing its successor.
            drop_pair_witness(lane);
            // SAFETY: Real reset acknowledgement permits reuse of the same
            // pinned owned RAM pages and permanent validated supervisor MMIO.
            let initialized = unsafe {
                initialize_device(
                    lane.info.unwrap(),
                    lane.mapped,
                    lane.pool,
                    lane.read_tail,
                    writable,
                )
            }
            .and_then(|mut device| {
                // The grants were made for the disk of before the reset.
                virtio_blk_driver::negotiated_matches(before, device.negotiated())
                    .inspect_err(|_| {
                        device_access();
                        device.begin_reset();
                    })
                    .map(|()| device)
            });
            match initialized {
                Ok(device) => {
                    lane.device = Some(device);
                    #[cfg(feature = "native-window-session")]
                    if index == 0
                        && matches!(
                            crate::m2::disk(),
                            boot_protocol::boot_disk::BootDisk::Captured { .. }
                        )
                    {
                        token::check_after_reset(lane, now);
                        return;
                    }
                    lane.finish_reset(true);
                    #[cfg(feature = "test-volume-o13-latch")]
                    if index == 1 && timed_out_read(lane) {
                        serial::write(b"VOLUME:LATCH:RESET_ACK\n");
                    }
                    #[cfg(feature = "test-volume-o13-latch-0x44")]
                    if index == 1 && timed_out_read(lane) {
                        serial::write(b"VOLUME:LATCH_RESET:ACK\n");
                    }
                }
                Err(_) => lane.finish_reset(false),
            }
        } else if now >= lane.reset_deadline {
            let _ = lane.policy.reset_completed(false);
            lane.resetting = false;
            lane.quarantined = true;
            lane.offline = -13;
            #[cfg(feature = "test-volume-o13-offline")]
            if index == 1 {
                offline_test::failed(r);
            }
        }
        return;
    }
    if r.lanes[index].offline != 0 || r.lanes[index].policy.phase() != Phase::Published {
        // Closes a disk that reached for other memory while nobody asked it anything.
        #[cfg(feature = "native-window-session-net")]
        if let Some(port) = &mut r.lanes[index].nvme {
            let _ = port.disk.device();
        }
        return;
    }
    #[cfg(feature = "test-volume-o13-kill")]
    if kill_test::hold(r, index) {
        return;
    }
    let request = r.lanes[index].policy.request().unwrap();
    // Fixtures withhold observation of a completion until the real deadline.
    #[allow(unused_mut)]
    let mut held = false;
    #[cfg(any(
        feature = "test-volume-o13-latch",
        feature = "test-volume-o13-latch-0x44",
        feature = "test-volume-o13-offline"
    ))]
    {
        held |= index == 1
            && r.device_ops[1][0] == 1
            && matches!(request.operation, Operation::Read { .. });
    }
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    {
        held |= index == 1
            && request.operation
                == (Operation::Write {
                    sector: 35,
                    count: 1,
                });
    }
    #[cfg(feature = "native-system-power")]
    {
        held |= power_track().hold;
    }
    #[cfg(feature = "test-volume-k5")]
    {
        held |= k5_test::holding(index);
    }
    #[cfg(feature = "native-system-power")]
    let injection = if power_track().io_error { 10 } else { 0 };
    #[cfg(feature = "test-volume-o13-latch")]
    let injection = latch_test::injection(r, index, request.operation);
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    let injection = if index == 1
        && request.operation
            == (Operation::Write {
                sector: 37,
                count: 1,
            }) {
        20 // Local snapshot only: two used bytes instead of the WRITE status byte.
    } else {
        0
    };
    #[cfg(not(any(
        feature = "native-system-power",
        feature = "test-volume-o13-latch",
        feature = "test-volume-o13-latch-0x44"
    )))]
    let injection = 0;
    // Poll before judging the deadline: ticks advance in batches, so a
    // completion already in the used ring must not be counted as a timeout.
    let completion = if held {
        Ok(None)
    } else {
        match &mut r.lanes[index] {
            #[cfg(feature = "native-window-session-net")]
            Lane {
                nvme: Some(port),
                data,
                ..
            } => {
                device_access();
                port.poll(data)
            }
            lane => {
                let op = request.operation;
                let data = &mut lane.data;
                lane.device
                    .as_mut()
                    .ok_or(virtio_core::Error::Offline)
                    .and_then(|device| {
                        if paired_read(op) {
                            device_access();
                            device.poll_read_pair_into(injection, data)
                        } else {
                            device_access();
                            device.poll_into(injection, data)
                        }
                    })
            }
        }
    };
    if matches!(&completion, Ok(None)) && r.lanes[index].policy.timeout(now) {
        r.timeouts += 1;
        if let Some(device) = r.lanes[index].device.as_ref() {
            block_timeout_diagnostic(
                &request,
                now.saturating_sub(r.lanes[index].published_at),
                device,
            );
        }
        let code = if request.operation.is_mutating() {
            -16
        } else {
            -13
        };
        r.lanes[index].error = Some((request, code));
        #[cfg(feature = "native-system-power")]
        {
            power_track().hold = false;
        }
        #[cfg(feature = "test-volume-k5")]
        k5_test::timed_out(index);
        reset(r, index, now);
        #[cfg(feature = "test-volume-o13-offline")]
        if index == 1 && matches!(request.operation, Operation::Read { .. }) {
            offline_test::timeout(r);
        }
        #[cfg(feature = "test-volume-o13-latch")]
        if index == 1 && timed_out_read(&r.lanes[index]) {
            print_number(
                b"VOLUME:LATCH:READ_TIMEOUT_TICKS:",
                now - r.lanes[index].published_at,
            );
        }
        #[cfg(feature = "test-volume-o13-latch-0x44")]
        if index == 1 && timed_out_read(&r.lanes[index]) {
            latch44_test::read_timeout(&r.lanes[index].policy);
        } else if index == 1
            && request.operation
                == (Operation::Write {
                    sector: 35,
                    count: 1,
                })
        {
            latch44_test::write_error(
                &r.lanes[index].policy,
                b"VOLUME:LATCH_REGRANT:WRITE_TIMEOUT:MASK=",
            );
        }
        return;
    }
    // The injection applies only to an observed used-ring advance.
    #[cfg(feature = "native-system-power")]
    if !matches!(&completion, Ok(None)) {
        power_track().io_error = false;
    }
    // Err also follows an observed used-ring advance (malformed completion).
    // Only Ok(None) means that no completion arrived.
    if !matches!(&completion, Ok(None)) {
        r.max_completion_ticks = r
            .max_completion_ticks
            .max(now.saturating_sub(r.lanes[index].published_at));
    }
    match completion {
        Ok(Some(Completion::Success)) => {
            #[cfg(feature = "test-volume-k5")]
            k5_test::completed(r, index);
            #[cfg(feature = "native-sign-in")]
            let counts = request.binding != recovery_request::BINDING;
            #[cfg(not(feature = "native-sign-in"))]
            let counts = true;
            r.completions[operation_index(request.operation)] += u64::from(counts);
            #[cfg(feature = "native-system-power")]
            if request.operation == Operation::Flush {
                power_track().dirty = false;
            }
            r.lanes[index]
                .policy
                .complete(request.epoch, request.ticket, Completion::Success)
                .unwrap();
            // The counters below are about a volume.
            if installing() {
                return;
            }
            if !counts {
                return;
            }
            if let Operation::Write { sector, .. } = request.operation {
                // Archive sectors are neither volume table nor content writes;
                // device-1 sectors start at 0 and must never reach the
                // FIRST_SECTOR subtraction below.
                if index == 1 {
                    r.device1_writes += 1;
                    // Power cut: stop mid-export, after the new header landed
                    // over the older archive but long before the new end.
                    if case() == 18 && r.device1_writes >= ARCHIVE_CUT_WRITES {
                        cut(b"VOLUME:CUT:ARCHIVE\n");
                    }
                    return;
                }
                if r.archive_key == Some(request.binding.object_key) {
                    return;
                }
                let relative = sector - FIRST_SECTOR;
                if relative < TABLE_REGION {
                    r.table_writes += 1;
                } else {
                    r.data_writes += 1;
                }
                // S09 L2 restore cut: inside object 4's INSTALL_COMMIT copy.
                if case() == 29 && r.table_writes >= L2_CUT_TABLE_WRITES {
                    cut(b"VOLUME:CUT:L2_RESTORE\n");
                }
                // Crash fixtures: once app A started its second upload, kill
                // after completed content writes or inside the table write.
                if matches!(case(), 2 | 3 | 6 | 22) && r.apps[0].phase >= 1 {
                    let base = *r.cut_base.get_or_insert((r.data_writes, r.table_writes));
                    #[cfg(feature = "test-volume-reset-data")]
                    if r.data_writes == base.0 + 40 {
                        // The writer still gets the success of this write, as when another
                        // program made its own request fail.
                        serial::write(b"VOLUME:RESET:DATA\n");
                        reset(r, index, now);
                        return;
                    }
                    #[cfg(not(feature = "test-volume-reset-data"))]
                    if case() == 2 && r.data_writes >= base.0 + 40 {
                        cut(b"VOLUME:CUT:DATA\n");
                    }
                    if case() == 3 && r.table_writes >= base.1 + 4 {
                        cut(b"VOLUME:CUT:TABLE\n");
                    }
                    if case() == 6 && r.table_writes >= base.1 + 4 {
                        cut(b"VOLUME:CUT:TXN\n");
                    }
                    // S09 L2: phase 1 follows the durable INSTALL_COLLECTION,
                    // so the base latches on an INSTALL_APPEND data sector and
                    // the only later table writes are the INSTALL_COMMIT copy.
                    if case() == 22 && r.table_writes >= base.1 + 4 {
                        cut(b"VOLUME:CUT:INSTALL\n");
                    }
                }
            }
        }
        Ok(Some(_)) => {
            r.lanes[index]
                .policy
                .complete(request.epoch, request.ticket, Completion::Io)
                .unwrap();
            #[cfg(feature = "test-volume-o13-latch")]
            if injection != 0 {
                latch_test::injected(r, request.operation);
            }
            let code = if request.operation.is_mutating() {
                -16
            } else {
                -12
            };
            r.lanes[index].error = Some((request, code));
            reset(r, index, now);
        }
        Ok(None) => {}
        Err(error) => {
            let code = if request.operation.is_mutating() {
                -16
            } else {
                err(error)
            };
            r.lanes[index].error = Some((request, code));
            reset(r, index, now);
            #[cfg(feature = "test-volume-o13-latch-0x44")]
            if injection == 20 && error == virtio_core::Error::Protocol {
                latch44_test::write_error(
                    &r.lanes[index].policy,
                    b"VOLUME:LATCH_REGRANT:MALFORMED:MASK=",
                );
            }
        }
    }
}

pub fn sent(_s: &State, slot: usize, handle: u64, _message: &Message) {
    #[cfg(all(
        feature = "test-volume-dest-format",
        not(feature = "test-volume-dest-export")
    ))]
    if slot > 0 {
        return dest_test::sent(slot, handle, _message);
    }
    #[cfg(feature = "test-volume-dest-export")]
    if slot > 0 {
        return dest_test::export::sent(slot, handle, _message);
    }
    let r = runtime();
    if slot == 0 {
        if handle != r.replies[0] && handle != r.replies[1] {
            fail(b"SERVICE_SEND_HANDLE");
        }
        // Count Access on the kernel-owned domain-0 reply path independently
        // of the portal report. This fixture uses ordinary volume v6 messages.
        #[cfg(feature = "test-volume-dest-export")]
        if handle == r.replies[0]
            && _message.tag == 0x4d36_454c_4b00_0006
            && _message.len == 224
            && _message.data[44..48] == (-5i32).to_le_bytes()
        {
            dest_test::export::VOLUME_ACCESS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
        r.replies_sent += 1;
    } else if handle == r.client_send[slot - 1] {
        r.requests[slot - 1] += 1;
    }
}
pub fn received(_s: &State, _slot: usize, _handle: u64, _message: &Message) {
    // Case 39: only the portal's one hand-over may carry a handle (4.3).
    #[cfg(feature = "test-volume-dest-export")]
    dest_test::export::received(_slot, _handle, _message);
}
pub fn cap_event(_slot: usize, _number: u64) {
    #[cfg(feature = "test-volume-dest-export-tail")]
    dest_test::export::cap_event(_slot, _number);
}

fn snapshot(s: &State, slot: usize) {
    let r = runtime();
    let app = &mut r.apps[slot - 1];
    app.status = word(s, slot, 40);
    app.step = word(s, slot, 240);
    app.docs = word(s, slot, 400);
    app.bytes = word(s, slot, 408);
    app.commits = word(s, slot, 416);
    app.quota = word(s, slot, 424);
    app.full = word(s, slot, 432);
    app.digest = word(s, slot, 448);
    app.phase = word(s, slot, 456);
    app.recovered_revision = word(s, slot, 480);
    app.recovered_collection = word(s, slot, 488);
    app.recovered_second = word(s, slot, 496);
    app.ustar_bytes = word(s, slot, 512);
    for (index, value) in app.l2.iter_mut().enumerate() {
        *value = word(s, slot, 520 + 8 * index as u64);
    }
}

pub fn observe_exit(s: &mut State, slot: usize) {
    if slot == 0 {
        broker_diagnostic(runtime());
        fail(b"SERVICE_EXIT");
    }
    snapshot(s, slot);
    #[cfg(feature = "test-volume-dest-format")]
    dest_test::snapshot(s, slot);
    let r = runtime();
    let app = &mut r.apps[slot - 1];
    app.exited = true;
    app.code = s.last_event.code;
    let (code, status, step) = (app.code, app.status, app.step);
    if code != 0 || status != 1 {
        print_number(b"VOLUME:APP_SLOT:", slot as u64);
        print_number(b"VOLUME:APP_STEP:", step);
        broker_diagnostic(r);
        fail(b"APP_RESULT");
    }
}
pub fn observe_fault(_s: &mut State, slot: usize, _context: &[u64; 22]) {
    print_number(b"VOLUME:FAULT_SLOT:", slot as u64);
    broker_diagnostic(runtime());
    fail(b"UNEXPECTED_FAULT");
}

fn barriers(s: &State) {
    // Fixture-only ordering of the quota/full phases, and in the S09 archive
    // cases of slot 2 after the portal's archive I/O. Gates carry no
    // authority: the service still authorizes every request by endpoint.
    for slot in 1..SLOTS {
        if s.processes[slot].status != Status::Dead {
            runtime().apps[slot - 1].phase = word(s, slot, 456);
        }
    }
    let r = runtime();
    let (a, b) = (r.apps[0].phase, r.apps[1].phase);
    let mut gates = [0u64; APPS];
    if a >= 1 && b >= 1 {
        gates[..2].fill(1);
    }
    if a >= 2 && gates[1] >= 1 {
        gates[1] = 2;
    }
    if b >= 2 && gates[0] >= 1 {
        gates[0] = 2;
    }
    if a >= 3 && gates[1] >= 2 {
        gates[1] = 3;
    }
    #[cfg(feature = "test-volume-k5")]
    k5_test::gates(&mut gates);
    #[cfg(any(
        feature = "test-volume-o13-latch",
        feature = "test-volume-o13-latch-0x44"
    ))]
    if timed_out_read(&r.lanes[1]) {
        gates[0] = if r.lanes[1].resetting { 3 } else { 4 };
    }
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    latch44_test::successor(s, r, &mut gates[1]);
    #[cfg(feature = "test-volume-o13-offline")]
    {
        if r.lanes[1].offline == -13 {
            gates[0] = 4;
        }
        offline_test::successor(s, r, &mut gates[1]);
    }
    #[cfg(feature = "test-volume-o13-kill")]
    kill_test::successor(s, r, &mut gates[1]);
    #[cfg(feature = "test-volume-dest-format")]
    dest_test::gates(s, &mut gates);
    for slot in 1..SLOTS {
        if s.processes[slot].status != Status::Dead {
            put(s, slot, 464, gates[slot - 1]);
        }
    }
}

pub fn poll(s: &mut State) -> Option<*const u64> {
    advance(s);
    #[cfg(feature = "test-volume-o13-offline")]
    offline_test::kill(s);
    #[cfg(feature = "test-volume-o13-kill")]
    kill_test::kill(s);
    if s.unexpected || s.fault {
        broker_diagnostic(runtime());
        fail(b"USER_OR_PROTOCOL");
    }
    if s.ticks >= RUN_TICKS {
        for slot in 1..SLOTS {
            if s.processes[slot].status != Status::Dead {
                print_number(b"VOLUME:APP_SLOT:", slot as u64);
                print_number(b"VOLUME:APP_PHASE:", word(s, slot, 456));
            }
        }
        broker_diagnostic(runtime());
        fail(b"TIMEOUT");
    }
    if s.processes[0].status == Status::Dead {
        broker_diagnostic(runtime());
        fail(b"SERVICE_GONE");
    }
    let state = word(s, 0, 192);
    runtime().service_startup = state;
    if state == 9 && case() != 5 {
        print_number(b"VOLUME:SERVICE_ERROR:", word(s, 0, 232));
        broker_diagnostic(runtime());
        fail(b"SERVICE_STARTUP");
    }
    barriers(s);
    let done = runtime().apps.iter().all(|app| app.exited) && (case() != 5 || state == 9);
    if !done {
        return None;
    }
    // N32: hold the profile for its census rounds after both dest exits.
    #[cfg(feature = "test-volume-dest-grant-once")]
    if dest_test::grant_once::hold(m4::engine()) {
        return None;
    }
    {
        let r = runtime();
        if !r.finish {
            // Let the service drain one more scheduling round.
            r.finish = true;
            return None;
        }
        if !r.lanes.iter().all(Lane::idle) {
            return None;
        }
    }
    finish(s)
}

fn finish(s: &mut State) -> ! {
    let r = runtime();
    // Include the broker state even when a final acceptance check fails.
    broker_diagnostic(r);
    let service_error = word(s, 0, 232) as i64;
    if case() == 5 {
        // Corrupt image: refused before READY with Corrupt; no write rights
        // were granted and no mutation, flush or app reply happened.
        if service_error != -18 || r.publications[1..] != [0, 0] || r.replies_sent != 0 {
            fail(b"CORRUPT_RESULT");
        }
    } else {
        if service_error != 0 || word(s, 0, 376) != 0 {
            fail(b"SERVICE_STATE");
        }
        // Each simulated I/O error and the one timed-out READ consume a
        // publication without a success. The host checks both counts.
        #[cfg(feature = "test-volume-o13-latch")]
        let completions = [
            r.completions[0] + latch_test::errors(0) + r.timeouts,
            r.completions[1] + latch_test::errors(1),
            r.completions[2] + latch_test::errors(2),
        ];
        // N38(f/g): one READ timeout. Count the WRITE timeout and
        // malformed WRITE separately, after each actual fault.
        #[cfg(feature = "test-volume-o13-latch-0x44")]
        let completions = [
            r.completions[0] + latch44_test::read_timeouts(),
            r.completions[1] + latch44_test::write_errors(),
            r.completions[2],
        ];
        // K5 F2: one disk-1 READ timed out without a completion.
        #[cfg(feature = "test-volume-k5")]
        let completions = [
            r.completions[0] + r.timeouts,
            r.completions[1],
            r.completions[2],
        ];
        #[cfg(feature = "test-volume-o13-offline")]
        let completions = [
            r.completions[0] + r.timeouts,
            r.completions[1],
            r.completions[2],
        ];
        #[cfg(feature = "test-volume-o13-kill")]
        let completions = [r.completions[0], r.completions[1] + 1, r.completions[2]];
        #[cfg(not(any(
            feature = "test-volume-o13-latch",
            feature = "test-volume-o13-latch-0x44",
            feature = "test-volume-o13-offline",
            feature = "test-volume-o13-kill",
            feature = "test-volume-k5"
        )))]
        let completions = r.completions;
        if r.publications != completions {
            fail(b"IO_ACCOUNTING");
        }
        // These counters cover both devices. Only VERIFY mounts disk 1 with a FLUSH.
        if read_only() && r.publications[1..] != [0, u64::from(case() == 43)] {
            fail(b"READONLY_MUTATED");
        }
        // Export: every write and flush went to the archive range and the
        // portal read the archive back; restore, corrupt and conflict only
        // read it. Full target: as many archive writes as the cut scope has
        // sectors, no flush, and at least one archive read (the portal's
        // verify reads the header and refuses it); the host compares the
        // written sectors byte for byte.
        let (a, d) = (r.archive_ops, r.device_ops);
        let archive = match case() {
            7 => a[0] > 0 && a[1] > 0 && a[2] > 0 && r.publications[1..] == a[1..],
            8..=10 => a[0] > 0 && a[1..] == [0, 0],
            11 => a[0] > 0 && a[1..] == [FULL_SECTORS, 0] && r.publications[1..] == a[1..],
            // ustar: the export's flush and the ustar stream's flush; the host
            // checks that the writes are exactly both streams' sectors.
            12 => a[0] > 0 && a[1] > 0 && a[2] == 2 && r.publications[1..] == a[1..],
            // Archive device: every archive operation went to device 1 and
            // nothing else did. Export and too-small leave device 0 without
            // a write or flush; absent leaves device 1 untouched.
            13 => a[0] > 0 && a[1] > 0 && a[2] > 0 && d[1] == a && d[0][1..] == [0, 0],
            14 | 19 => a[0] > 0 && a[1..] == [0, 0] && d[1] == a,
            15 => a == [0; 3] && d[1] == [0; 3] && d[0][1..] == [0, 0] && r.lanes[1].offline == -14,
            16 => a[0] > 0 && a[1..] == [FULL_SECTORS, 0] && d[1] == a && d[0][1..] == [0, 0],
            17 => a[0] > 0 && a[1..] == [0, 0] && d[1] == [0; 3],
            // S09 L2 (spec 5.3). Every L2 archive operation went to device 1;
            // 26..=28 and 30 add exactly the portal's refused device-1 write (702).
            25 => {
                a[0] > 0
                    && a[1] > 0
                    && a[2] > 0
                    && d[1] == a
                    && word(s, 0, 304) == L2_SOURCE_COMMITS
                    && r.archive_rights_refusals == 0
            }
            // The service installs into the fresh image: the one-sector format
            // marker plus one full table copy per publish (as check_install).
            26 => {
                a[0] > 0
                    && a[1..] == [0, 0]
                    && d[1] == a
                    && word(s, 0, 304) == L2_RESTORE_COMMITS
                    && word(s, 0, 328) == L2_RESTORE_COMMITS
                    && r.table_writes == 1 + L2_RESTORE_COMMITS * (TABLE_REGION / 2)
                    && r.archive_rights_refusals == 1
            }
            // Refused before any service request: lane 0 sees only the startup
            // flush of the writable Service::recover (no SHUTDOWN is sent).
            27 => {
                a[0] > 0
                    && a[1..] == [0, 0]
                    && d[1] == a
                    && d[0][1..] == [0, 1]
                    && word(s, 0, 304) == 0
                    && word(s, 0, 328) == 0
                    && r.archive_rights_refusals == 1
            }
            28 | 30 => {
                a[0] > 0
                    && a[1..] == [0, 0]
                    && d[1] == a
                    && d[0][1..] == [0, 0]
                    && r.archive_rights_refusals == 1
            }
            // N38: every disk-1 operation belongs to the archive holder,
            // including the successor in case 32. The host checks counts.
            31 | 32 => d[1] == a,
            44 => {
                d[1] == a && a == [1, 0, 0] && r.lanes[1].offline == -13 && r.lanes[1].quarantined
            }
            45 => {
                d[1] == a
                    && a == [0, 1, 0]
                    && r.lanes[1].offline == 0
                    && !r.lanes[1].quarantined
                    && r.lanes[1].policy.phase() == Phase::Ready
            }
            // K5: the portal's disk-1 READs only; the host checks the K5 counts.
            33 => d[1] == a && a[1..] == [0, 0],
            _ => a == [0; 3],
        };
        if !archive {
            fail(b"ARCHIVE_IO");
        }
        // Destination profiles' slots hold their own grants; SG3 is proven at the manifest.
        if !matches!(case(), 34..=36 | 38..=43)
            && r.app_device_denials.iter().any(|count| *count == 0)
        {
            fail(b"APP_DEVICE_DENIAL_NOT_OBSERVED");
        }
    }
    if case() == 0 {
        let (a, b) = (r.apps[0], r.apps[1]);
        if a.quota != 1
            || b.full != 1
            || word(s, 0, 304) < 64
            || word(s, 0, 312) <= 64
            || word(s, 0, 384) != 1
            || word(s, 0, 392) != 2
        {
            fail(b"NORMAL_RESULT");
        }
    }
    // S09 L2 install: exactly the INSTALL_COLLECTION and INSTALL_COMMIT
    // publishes; the Range and Stale INSTALL_BEGIN refusals wrote no table.
    if case() == 20 && (word(s, 0, 304) != 2 || r.apps[0].recovered_revision != 3) {
        fail(b"INSTALL_RESULT");
    }
    // S09 L2 portal words (spec 3.3, 5.2): [restored, collections, committed,
    // skipped/omitted, mismatches, length, status]. Status codes from
    // services/volume/src/lib.rs: Stale = -10, Corrupt = -18.
    let l2 = r.apps[0].l2;
    let status = l2[6] as i64;
    let l2_result = match case() {
        // ExportV2.omitted: S1's version 1 lies behind a revision gap.
        25 => l2[3] == 1 && l2[5] != 0,
        26 => l2[..5] == [0b0011_1110, 0b111, L2_RESTORE_COMMITS, 0, 0] && status == 0,
        27 => status == -18 && l2[2] == 0,
        28 => status == -10 && l2[2] == 0 && l2[4] == 0,
        // After the cut: collections and objects 1-3 fully installed with
        // their provenance, objects 4 and 5 never-used (words 520/528 are the
        // portal's observed masks); a second restore is Stale.
        30 => l2[..3] == [0b0000_1110, 0b111, 0] && l2[4] == 0 && status == -10,
        _ => true,
    };
    if !l2_result {
        fail(b"L2_RESULT");
    }
    serial::write(b"VOLUME:READY\n");
    // The A and B lines cover slots 1 and 2; case 39's portal reports its own.
    for (index, app) in r.apps.iter().take(2).enumerate() {
        let prefix: [&[u8]; 6] = if index == 0 {
            [
                b"VOLUME:A:DOCS:",
                b"VOLUME:A:BYTES:",
                b"VOLUME:A:COMMITS:",
                b"VOLUME:A:DIGEST:",
                b"VOLUME:A:REQUESTS:",
                b"VOLUME:A:RECOVERED_REVISION:",
            ]
        } else {
            [
                b"VOLUME:B:DOCS:",
                b"VOLUME:B:BYTES:",
                b"VOLUME:B:COMMITS:",
                b"VOLUME:B:DIGEST:",
                b"VOLUME:B:REQUESTS:",
                b"VOLUME:B:RECOVERED_REVISION:",
            ]
        };
        print_number(prefix[0], app.docs);
        print_number(prefix[1], app.bytes);
        print_number(prefix[2], app.commits);
        print_number(prefix[3], app.digest);
        print_number(prefix[4], r.requests[index]);
        print_number(prefix[5], app.recovered_revision);
        if index == 0 {
            print_number(b"VOLUME:A:RECOVERED_COLLECTION:", app.recovered_collection);
            print_number(b"VOLUME:A:RECOVERED_SECOND:", app.recovered_second);
        } else if matches!(case(), 23 | 24 | 37) {
            // Settings and search cases: slot B's result words.
            print_number(b"VOLUME:B:RECOVERED_COLLECTION:", app.recovered_collection);
            print_number(b"VOLUME:B:RECOVERED_SECOND:", app.recovered_second);
        }
    }
    for (label, offset) in [
        (&b"VOLUME:SERVICE:GENERATION:"[..], 128u64),
        (b"VOLUME:SERVICE:COMMITS:", 304),
        (b"VOLUME:SERVICE:CHUNK_ALLOCATIONS:", 312),
        (b"VOLUME:SERVICE:DATA_SECTORS:", 320),
        (b"VOLUME:SERVICE:TABLE_WRITES:", 328),
        (b"VOLUME:SERVICE:FLUSHES:", 336),
        (b"VOLUME:SERVICE:READ_SECTORS:", 344),
        (b"VOLUME:SERVICE:REJECTED:", 352),
        (b"VOLUME:SERVICE:ABORTED:", 360),
        (b"VOLUME:SERVICE:UNKNOWN:", 368),
        (b"VOLUME:SERVICE:TRANSACTIONS:", 384),
        (b"VOLUME:SERVICE:RESTORES:", 392),
    ] {
        print_number(label, word(s, 0, offset));
    }
    print_number(b"VOLUME:BROKER:READS:", r.publications[0]);
    print_number(b"VOLUME:BROKER:WRITES:", r.publications[1]);
    print_number(b"VOLUME:BROKER:FLUSHES:", r.publications[2]);
    print_number(b"VOLUME:BROKER:TABLE_SECTOR_WRITES:", r.table_writes);
    print_number(b"VOLUME:BROKER:DATA_SECTOR_WRITES:", r.data_writes);
    if archive_case() {
        print_number(b"VOLUME:ARCHIVE:READS:", r.archive_ops[0]);
        print_number(b"VOLUME:ARCHIVE:WRITES:", r.archive_ops[1]);
        print_number(b"VOLUME:ARCHIVE:FLUSHES:", r.archive_ops[2]);
    }
    if matches!(case(), 13..=19 | 25..=28 | 30..=33) {
        print_number(b"VOLUME:ARCHIVE:DEVICE:", u64::from(archive_device()));
        print_number(
            b"VOLUME:ARCHIVE:DISK_FOUND:",
            u64::from(r.lanes[1].info.is_some()),
        );
        print_number(b"VOLUME:ARCHIVE:SCOPE_REFUSALS:", r.scope_refusals);
        print_number(
            b"VOLUME:ARCHIVE:DISK_OFFLINE:",
            r.lanes[1].offline.unsigned_abs(),
        );
        print_number(b"VOLUME:ARCHIVE:ESCAPE_DENIALS:", r.device1_denials);
        print_number(b"VOLUME:BROKER:VOLUME_DISK_WRITES:", r.device_ops[0][1]);
        print_number(b"VOLUME:BROKER:VOLUME_DISK_FLUSHES:", r.device_ops[0][2]);
        print_number(b"VOLUME:BROKER:ARCHIVE_DISK_READS:", r.device_ops[1][0]);
        print_number(b"VOLUME:BROKER:ARCHIVE_DISK_WRITES:", r.device_ops[1][1]);
        print_number(b"VOLUME:BROKER:ARCHIVE_DISK_FLUSHES:", r.device_ops[1][2]);
    }
    if case() == 12 {
        print_number(b"VOLUME:ARCHIVE:USTAR_BYTES:", r.apps[0].ustar_bytes);
    }
    if matches!(case(), 25..=28 | 30) {
        // RESULT is the raw i64 status word as u64 (two's complement).
        for (label, value) in [
            (&b"VOLUME:ARCHIVE:RESTORED:"[..], l2[0]),
            (b"VOLUME:ARCHIVE:COLLECTIONS:", l2[1]),
            (b"VOLUME:ARCHIVE:COMMITTED:", l2[2]),
            (b"VOLUME:ARCHIVE:SKIPPED:", l2[3]),
            (b"VOLUME:ARCHIVE:PROVENANCE_MISMATCHES:", l2[4]),
            (b"VOLUME:ARCHIVE:LENGTH:", l2[5]),
            (b"VOLUME:ARCHIVE:RESULT:", l2[6]),
            (
                b"VOLUME:ARCHIVE:RIGHTS_REFUSALS:",
                r.archive_rights_refusals,
            ),
        ] {
            print_number(label, value);
        }
    }
    #[cfg(feature = "test-volume-o13-latch")]
    latch_test::report(r);
    #[cfg(feature = "test-volume-o13-latch-0x44")]
    latch44_test::report(r);
    #[cfg(feature = "test-volume-k5")]
    k5_test::report(r);
    print_number(
        b"VOLUME:APP_DEVICE_DENIALS:",
        r.app_device_denials.iter().sum::<u64>(),
    );
    #[cfg(feature = "test-volume-dest-format")]
    {
        #[cfg(not(feature = "test-volume-dest-export"))]
        let io = dest_test::io_ok(r);
        #[cfg(feature = "test-volume-dest-export")]
        let io = dest_test::export::io_ok(r);
        if !io {
            fail(b"DEST_IO");
        }
        dest_test::report();
    }
    serial::write(marker());
    // Resource accounting: release the still-live service, then require the
    // exact frame baseline and an empty capability engine.
    s.audit_process(0);
    let released = releasable_frames(s);
    if s.free_count().checked_add(released) != Some(s.free_baseline) {
        fail(b"FRAME_BASELINE_CHANGED");
    }
    for lane in &mut r.lanes {
        if !lane.quarantined {
            if let Some(device) = lane.device.as_mut() {
                device.begin_reset();
                if !device.reset_acknowledged() {
                    fail(b"FINAL_RESET");
                }
            }
        }
    }
    let pools = [
        (r.lanes[0].pool, r.lanes[0].read_tail),
        (r.lanes[1].pool, r.lanes[1].read_tail),
    ];
    s.processes[0].status = Status::Dying;
    s.cleanup(0);
    let stats = m4::engine().stats();
    if s.free_count() != s.free_baseline
        || (
            stats.processes,
            stats.handles,
            stats.nodes,
            stats.endpoints,
            stats.block_objects,
            stats.queued_messages,
        ) != (0, 0, 0, 0, 0, 0)
    {
        fail(b"CLEANUP");
    }
    // Lane 1 has a pool only under the archive-device feature.
    for page in pools
        .into_iter()
        .filter(|(pool, _)| pool.descriptors != 0)
        .flat_map(|(pool, tail)| pool_pages(pool, tail))
    {
        if s.frames.owner(page) != Ok(Owner::Kernel) || s.kernel.leaf(page) & (4 | NX | 2) != NX | 2
        {
            fail(b"DMA_POOL");
        }
    }
    serial::write(b"VOLUME:RESOURCES:PASS\nVOLUME:PASS\nM1:PASS\n");
    serial::exit(0x10)
}

#[path = "volume_install.rs"]
pub(super) mod install;
#[cfg(feature = "native-sign-in")]
#[path = "volume_recovery_request.rs"]
pub(super) mod recovery_request;
#[cfg(feature = "native-window-session")]
#[path = "volume_token.rs"]
mod token;

/// Device progress only; volume fixture barriers/observers are not product policy.
#[cfg(feature = "native-system")]
pub(super) fn broker_tick(s: &State) {
    advance(s);
    #[cfg(feature = "native-sign-in")]
    recovery_request::proceed(s);
}
/// The loader looks for partitions on this disk before it allows absolute sectors.
#[cfg(feature = "native-system")]
const _: () =
    assert!(virtio_blk_driver::Function::Primary.slot() == boot_protocol::disk::KERNEL_SLOT);
/// Only an installed disk that completed the boot check may supply a partition.
#[cfg(feature = "native-window-session")]
pub(super) fn confirmed_drive() -> Option<boot_protocol::boot_disk::Drive> {
    let r = runtime();
    r.confirmed.filter(|drive| r.lanes[0].matches_drive(drive))
}
/// 0: a disk request runs. 1: the disk confirmed every write and flush, or there was no
/// disk. 2: it did not, or the disk failed, and nothing in this boot will change that.
/// A failed read changes nothing that is stored.
#[cfg(feature = "native-system")]
pub(super) fn storage_state() -> u64 {
    // Also between two of its steps, or the computer could stop before the flush.
    #[cfg(feature = "native-sign-in")]
    if recovery_request::active() {
        return 0;
    }
    let r = runtime();
    let runs = |lane: &Lane| lane.resetting || lane.policy.phase() == Phase::Published;
    let failed =
        r.publications[1..] != r.completions[1..] || r.lanes.iter().any(|lane| lane.quarantined);
    match (r.lanes.iter().any(runs), failed) {
        (true, _) => 0,
        (false, false) => 1,
        (false, true) => 2,
    }
}
/// TEST: the disk has a write and did not answer yet.
#[cfg(feature = "test-window-session-net-recovery")]
pub(super) fn write_runs() -> bool {
    {
        let r = runtime();
        r.publications[1] > r.completions[1] + r.abandoned[1]
    }
}
/// Whether the disk can serve a new storage service: -8 while its reset still runs.
#[cfg(feature = "native-window-session-net")]
pub(super) fn reusable() -> Result<(), i64> {
    let lane = &runtime().lanes[0];
    if lane.quarantined || lane.capacity().is_none() {
        return Err(-14);
    }
    if lane.resetting || lane.policy.phase() != Phase::Ready {
        return Err(-8);
    }
    Ok(())
}
/// A new storage service read the tables after the reset of the disk, and a flush
/// succeeded. So the requests that ran when the old one ended are over: what they
/// wrote is on the disk or counts for nothing.
#[cfg(feature = "native-system")]
pub(super) fn settle() {
    let r = runtime();
    r.settled_writes += r.abandoned[1];
    for (completions, abandoned) in r.completions.iter_mut().zip(&mut r.abandoned) {
        *completions += core::mem::take(abandoned);
    }
}
/// The disk completed a write.
#[cfg(feature = "native-window-session-net")]
pub(super) fn wrote() -> bool {
    runtime().completions[1] > runtime().settled_writes
}
#[cfg(feature = "native-system")]
pub(super) fn broker_summary() -> ([u64; 3], [u64; 3], bool) {
    let r = runtime();
    (
        r.publications,
        r.completions,
        // An installer start may have no second disk.
        (r.lanes[0].offline == 0 || installing()) && r.lanes.iter().all(Lane::idle),
    )
}

// H05-T5c slice 1 (ADR-H05-S3-SYSTEM-20261123, amendment H05-T5c): the
// post-wake latch, the kernel-driven virtio-blk re-init of lane 0 and its
// quarantine. Every item of this slice sits in this block.

// The held-completion fixture sleeps with a held request; re-init requires
// a quiescent lane, so the two profiles can never be combined.
#[cfg(all(
    feature = "test-system-s3-blk-reinit",
    feature = "test-system-s3-held-completion"
))]
compile_error!(
    "test-system-s3-blk-reinit and test-system-s3-held-completion are mutually exclusive"
);
#[cfg(all(
    feature = "test-system-s3-blk-reinit",
    feature = "test-volume-archive-device"
))]
compile_error!("the H05-T5c re-init is lane-0 (00:05.0) only");

/// Refusal of every block request once lane 0 is quarantined after a wake
/// (owner Q4 with the lead's distinct-code decision of 25 Nov 2026). No other
/// kernel or service status uses -24; -13 and -14 keep their meaning.
pub(super) const QUARANTINED: i64 = -24;

/// Post-wake latch (review R1, H05-T5c I10): the wake reset the device, so no
/// broker path may touch it until the validated re-init (test-system-s3-blk-reinit
/// only) lifted the latch. A quarantined lane stays latched until reboot.
#[cfg(feature = "test-system-s3")]
fn device_lost() -> bool {
    super::system::resumed() && !blk_reinitialised()
}
/// Every S3 profile without blk re-init: the device stays lost.
#[cfg(all(feature = "test-system-s3", not(feature = "test-system-s3-blk-reinit")))]
fn blk_reinitialised() -> bool {
    false
}

/// The latch refusal of a quarantined lane carries its own code; every other
/// result (shape checks, authority, pre-wake broker codes) is unchanged.
fn quarantine_code(result: Result<u64, i64>) -> Result<u64, i64> {
    #[cfg(feature = "test-system-s3-blk-reinit")]
    if result == Err(-14) && blk_state().stage == BLK_QUARANTINED {
        return Err(QUARANTINED);
    }
    result
}

/// Accounted subset (review R3, H05-T5c I11): device accesses of the re-init
/// stages. Broker paths are never accounted, so any broker device access
/// after the wake still breaks `io_after == 0`.
#[cfg(feature = "test-system-s3")]
pub(super) fn reinit_accounted() -> u64 {
    #[cfg(feature = "test-system-s3-blk-reinit")]
    let accounted = BLK_ACCOUNTED.load(core::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "test-system-s3-blk-reinit"))]
    let accounted = 0;
    accounted
}
#[cfg(feature = "test-system-s3-blk-reinit")]
static BLK_ACCOUNTED: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
/// A device access of the re-init stages (`blk_reinit_poll`, `blk_reinit_quarantine`).
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_reinit_access() {
    DEVICE_ACCESSES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    BLK_ACCOUNTED.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

/// Labelled test-only fault injections (owner Q6). Each corrupts an input of a
/// real check, so only that check can refuse; none fabricates device success.
#[cfg(feature = "test-system-s3-blk-reinit")]
const INJECT_BUSY: bool = cfg!(feature = "test-system-s3-blk-reinit-busy");
#[cfg(feature = "test-system-s3-blk-reinit")]
const INJECT_IDENTITY: bool = cfg!(feature = "test-system-s3-blk-reinit-identity");
#[cfg(feature = "test-system-s3-blk-reinit")]
const INJECT_CAPACITY: bool = cfg!(feature = "test-system-s3-blk-reinit-capacity");
#[cfg(feature = "test-system-s3-blk-reinit")]
const INJECT_NO_RESET_ACK: bool = cfg!(feature = "test-system-s3-blk-reinit-no-reset-ack");
#[cfg(feature = "test-system-s3-blk-reinit")]
const _: () = assert!(
    INJECT_BUSY as u8 + INJECT_IDENTITY as u8 + INJECT_CAPACITY as u8 + INJECT_NO_RESET_ACK as u8
        <= 1
);

/// Reserved canary sector of the self-test READ: below FIRST_SECTOR, never
/// granted, its bytes discarded (I12).
#[cfg(feature = "test-system-s3-blk-reinit")]
const CANARY_SECTOR: u64 = 0;
#[cfg(feature = "test-system-s3-blk-reinit")]
const _: () = assert!(CANARY_SECTOR < FIRST_SECTOR);

/// Stages: 0 quiescence + rediscover + reset, 1 acknowledgement + ownership +
/// initialize + negotiated-state and epoch checks + self-test READ,
/// 2 self-test answer, then done or quarantined (both terminal).
// One-shot: never reset after BLK_DONE/BLK_QUARANTINED. Safe only because
// SUSPEND is granted once per boot; a multi-cycle S3 slice must reset this
// state on each wake.
#[cfg(feature = "test-system-s3-blk-reinit")]
struct BlkReinit {
    stage: u8,
    deadline: u64,
    bars: Option<virtio_blk_driver::BarState>,
    saved: Option<virtio_blk_driver::Negotiated>,
    epoch: u64,
    /// Every pre-sleep ticket is below this; the sequence continues here.
    floor: u64,
    stale: i64,
    pic: [u8; 3],
    /// O13 carryover: the lane-0 latch table right after the test-only latch
    /// was registered and latched, before any reset; `None` if that failed.
    latches: Option<[Option<virtio_core::LatchEntry>; virtio_core::LATCH_ENTRIES]>,
}
#[cfg(feature = "test-system-s3-blk-reinit")]
static mut BLK_REINIT: BlkReinit = BlkReinit {
    stage: 0,
    deadline: 0,
    bars: None,
    saved: None,
    epoch: 0,
    floor: 0,
    stale: 0,
    pic: [0; 3],
    latches: None,
};
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_state() -> &'static mut BlkReinit {
    // SAFETY: KERNEL held, IF=0, one CPU; each borrow ends before scheduling.
    unsafe { &mut *ptr::addr_of_mut!(BLK_REINIT) }
}
#[cfg(feature = "test-system-s3-blk-reinit")]
const BLK_DONE: u8 = 3;
#[cfg(feature = "test-system-s3-blk-reinit")]
const BLK_QUARANTINED: u8 = 4;
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_reinitialised() -> bool {
    blk_state().stage == BLK_DONE
}
/// Re-init reached a terminal state: validated, or lane 0 quarantined.
#[cfg(feature = "test-system-s3-blk-reinit")]
pub(super) fn blk_reinit_settled() -> bool {
    blk_state().stage >= BLK_DONE
}
/// (quarantined, stale-ticket result, PIC master mask, PIC slave mask,
/// interrupt line, O13 latch carried) once settled.
#[cfg(feature = "test-system-s3-blk-reinit")]
pub(super) fn blk_reinit_evidence() -> Option<(bool, i64, [u8; 3], bool)> {
    let p = blk_state();
    (p.stage >= BLK_DONE).then(|| {
        (
            p.stage == BLK_QUARANTINED,
            p.stale,
            p.pic,
            blk_latch_carried(),
        )
    })
}

/// O13 carryover (S09 2.7): re-init and quarantine keep the same lane Policy,
/// so the latch table is unchanged and the canary sector is still latched.
/// A replaced (freshly constructed) Policy has an empty table and fails this.
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_latch_carried() -> bool {
    let policy = &runtime().lanes[0].policy;
    blk_state().latches == Some(policy.latches()) && policy.write_latched(CANARY_SECTOR)
}

/// The next ticket of `policy`, observed on a copy; the lane Policy itself is
/// never replaced, reassigned or advanced by the observation.
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_next_ticket(policy: &Policy, capacity: u64, now: u64) -> Option<u64> {
    let mut probe = *policy;
    probe
        .prepare(
            blk_probe_binding(),
            blk_probe_read(),
            capacity,
            now,
            TIMEOUT,
        )
        .ok()
        .map(|request| request.ticket)
}
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_probe_binding() -> Binding {
    Binding {
        pid: u64::MAX,
        object_key: u64::MAX,
    }
}
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_probe_read() -> Operation {
    Operation::Read {
        sector: CANARY_SECTOR,
        offset: 0,
        length: 1,
    }
}

/// 8259 interrupt mask registers (OCW1 read), master and slave.
#[cfg(feature = "test-system-s3-blk-reinit")]
fn pic_masks() -> [u8; 2] {
    let mut masks = [0u8; 2];
    for (mask, port) in masks.iter_mut().zip([0x21u16, 0xa1]) {
        // SAFETY: CPL0 read of the fixed legacy PIC mask register; no state
        // change, no memory operand.
        unsafe {
            asm!("in al,dx", in("dx") port, out("al") *mask, options(nomem, nostack, preserves_flags));
        }
    }
    masks
}

/// Owner Q4: a refused re-init quarantines lane 0 and the system continues.
/// Before `rediscover` validated the function no MMIO is issued; afterwards
/// the device is stopped (status 0, bus mastering off). The lane Policy is
/// quarantined (`reset_completed(false)`), never replaced; no retry, no
/// re-init, no acknowledgement is claimed. `lane.offline` is left as is: it
/// feeds the S5 durability gate, and the data was durable before SUSPEND.
// SAFETY: blk_state() and runtime() are re-taken here rather than passed in:
// one CPU, IF=0, and every caller has ended its own borrows before this call,
// so no other `&'static mut` to BLK_REINIT or the runtime is live.
#[cfg(feature = "test-system-s3-blk-reinit")]
fn blk_reinit_quarantine(reason: &[u8]) {
    let validated = blk_state().bars.is_some();
    let lane = &mut runtime().lanes[0];
    if let Some(device) = lane.device.as_mut().filter(|_| validated) {
        blk_reinit_access();
        device.begin_reset();
    }
    if lane.policy.phase() != Phase::Quarantined {
        if lane.policy.phase() != Phase::Resetting {
            let _ = lane.policy.start_reset();
        }
        let _ = lane.policy.reset_completed(false);
    }
    lane.quarantined = true;
    serial::write(b"VOLUME:S3:REINIT:QUARANTINE:");
    serial::write(reason);
    serial::write(b"\n");
    blk_state().stage = BLK_QUARANTINED;
}

/// One step per poll after a validated wake and the virtio-rng re-init
/// (`system::poll` calls this only then).
#[cfg(feature = "test-system-s3-blk-reinit")]
pub(super) fn blk_reinit_poll(s: &State) {
    let p = blk_state();
    match p.stage {
        0 => {
            for (injected, label) in [
                (INJECT_BUSY, &b"BUSY"[..]),
                (INJECT_IDENTITY, b"IDENTITY"),
                (INJECT_CAPACITY, b"CAPACITY"),
                (INJECT_NO_RESET_ACK, b"NO_RESET_ACK"),
            ] {
                if injected {
                    serial::write(b"SYSTEM:FAULT_INJECTED:S3_BLK_");
                    serial::write(label);
                    serial::write(b"\n");
                }
            }
            let lane = &mut runtime().lanes[0];
            // O13 carryover, test-only: latch the never-granted canary sector
            // before any check or reset, so every outcome (re-init or each
            // quarantine) must carry it. No device access.
            p.latches = (lane.policy.register_latch(CANARY_SECTOR, 1).is_ok()
                && lane.policy.latch_scope(CANARY_SECTOR, 1).is_ok())
            .then(|| lane.policy.latches());
            // I1: the storage gate admitted the suspend only with this state.
            let quiescent = lane.policy.request().is_none()
                && lane.policy.phase() == Phase::Ready
                && lane.error.is_none()
                && !lane.resetting
                && !lane.quarantined
                && lane.offline == 0
                && lane.info.is_some()
                && lane.device.as_ref().is_some_and(|device| !device.pending());
            if !quiescent || INJECT_BUSY {
                return blk_reinit_quarantine(b"BROKER_BUSY");
            }
            let device = lane.device.as_ref().unwrap();
            let capacity = device.capacity;
            p.saved = Some(device.negotiated());
            p.epoch = lane.policy.epoch();
            // At least one pre-sleep ticket exists (init's block I/O).
            p.floor = match blk_next_ticket(&lane.policy, capacity, s.ticks) {
                Some(floor) if floor > 1 => floor,
                _ => return blk_reinit_quarantine(b"NO_PRESLEEP_TICKET"),
            };
            if lane.policy.start_reset().is_err() {
                return blk_reinit_quarantine(b"POLICY");
            }
            let mut saved = lane.info.unwrap();
            if INJECT_IDENTITY {
                // Subsystem ID as recorded before the sleep, one bit off.
                saved.config[0x2c] ^= 1;
            }
            blk_reinit_access();
            let Ok(bars) = virtio_blk_driver::rediscover(&saved) else {
                return blk_reinit_quarantine(b"REDISCOVER");
            };
            p.bars = Some(bars);
            blk_reinit_access();
            lane.device.as_mut().unwrap().begin_reset();
            p.deadline = s.ticks + RESET_TIMEOUT;
            p.stage = 1;
        }
        1 => {
            let lane = &mut runtime().lanes[0];
            blk_reinit_access();
            let acknowledged = lane.device.as_ref().is_some_and(Device::reset_acknowledged);
            if !acknowledged || INJECT_NO_RESET_ACK {
                if s.ticks < p.deadline {
                    return;
                }
                return blk_reinit_quarantine(b"RESET_ACK");
            }
            if pool_pages(lane.pool, lane.read_tail)
                .any(|page| s.frames.owner(page) != Ok(Owner::Kernel))
            {
                return blk_reinit_quarantine(b"POOL_OWNER");
            }
            blk_reinit_access();
            // The acknowledged reset ended the old pair witness; frames remain pinned.
            drop_pair_witness(lane);
            // SAFETY: The mappings from `prepare` are permanent supervisor UC/NX
            // and `rediscover` proved the identity, BARs and regions they cover
            // unchanged; every reserved pool page is still exclusively kernel-owned
            // and the reset was acknowledged (status 0, bus mastering off).
            // The driver clears its base pool; paired preparation clears both data pages.
            let initialized = unsafe {
                initialize_device(
                    lane.info.unwrap(),
                    lane.mapped,
                    lane.pool,
                    lane.read_tail,
                    !read_only(),
                )
            };
            let Ok(device) = initialized else {
                return blk_reinit_quarantine(b"INITIALIZE");
            };
            let mut expected = p.saved.unwrap();
            if INJECT_CAPACITY {
                expected.capacity += 1;
            }
            let compared = virtio_blk_driver::negotiated_matches(expected, device.negotiated());
            // From here the new device value is the one to stop on refusal.
            lane.device = Some(device);
            match compared {
                Ok(()) => {}
                Err(virtio_core::Error::Range) => return blk_reinit_quarantine(b"CAPACITY"),
                Err(virtio_core::Error::Unsupported) => return blk_reinit_quarantine(b"QUEUE"),
                Err(_) => return blk_reinit_quarantine(b"NEGOTIATED"),
            }
            let device = lane.device.as_mut().unwrap();
            blk_reinit_access();
            if device.status() != 15 || device.pending() || device.pool() != lane.pool {
                return blk_reinit_quarantine(b"DEVICE_STATE");
            }
            // I9: the same Policy object, epoch + 1, the ticket sequence kept.
            if lane.policy.reset_completed(true).is_err() || lane.policy.epoch() != p.epoch + 1 {
                return blk_reinit_quarantine(b"EPOCH");
            }
            let capacity = device.capacity;
            if blk_next_ticket(&lane.policy, capacity, s.ticks) != Some(p.floor) {
                return blk_reinit_quarantine(b"TICKET_FLOOR");
            }
            // A pre-sleep ticket and the pre-sleep epoch are both refused (-1).
            let stale = lane
                .policy
                .peek(blk_probe_binding(), p.floor - 1)
                .err()
                .map_or(0, err);
            let mut probe = lane.policy;
            let old_epoch = probe
                .prepare(
                    blk_probe_binding(),
                    blk_probe_read(),
                    capacity,
                    s.ticks,
                    TIMEOUT,
                )
                .ok()
                .and_then(|request| probe.publish(p.epoch, request.ticket).err())
                .map_or(0, err);
            if stale != -1 || old_epoch != -1 {
                return blk_reinit_quarantine(b"STALE_TICKET");
            }
            p.stale = stale;
            // I13: INTx disabled at the function; the post-wake `timer_init`
            // masked every 8259 line but the timer. Record and check the line.
            let [master, slave] = pic_masks();
            let line = lane.info.unwrap().config[0x3c];
            let masked = match line {
                0..=7 => master & (1 << line) != 0,
                8..=15 => slave & (1 << (line - 8)) != 0,
                _ => true,
            };
            p.pic = [master, slave, line];
            if !masked {
                return blk_reinit_quarantine(b"PIC_UNMASKED");
            }
            blk_reinit_access();
            if device.submit(CANARY_SECTOR, false, false).is_err() {
                return blk_reinit_quarantine(b"SELFTEST_REQUEST");
            }
            p.deadline = s.ticks + TIMEOUT;
            p.stage = 2;
        }
        2 => {
            let lane = &mut runtime().lanes[0];
            let device = lane.device.as_mut().unwrap();
            blk_reinit_access();
            match device.poll(0) {
                Ok(Some((mut data, Completion::Success))) => data.fill(0),
                Ok(None) if s.ticks < p.deadline => return,
                _ => return blk_reinit_quarantine(b"SELFTEST"),
            }
            blk_reinit_access();
            let status = device.status();
            if status != 15 || device.pending() {
                return blk_reinit_quarantine(b"SELFTEST_STATE");
            }
            let bars: &[u8] = match p.bars {
                Some(virtio_blk_driver::BarState::Kept) => b"KEPT",
                _ => b"RESTORED",
            };
            let mut capacity = [b'0'; 20];
            let mut value = device.capacity;
            for byte in capacity.iter_mut().rev() {
                *byte = b'0' + (value % 10) as u8;
                value /= 10;
            }
            serial::write(b"VOLUME:S3:REINIT:BARS=");
            serial::write(bars);
            serial::write(b":STATUS=15:CAPACITY=");
            serial::write(&capacity);
            serial::write(b":SELFTEST=READ\n");
            p.stage = BLK_DONE;
        }
        _ => {}
    }
}

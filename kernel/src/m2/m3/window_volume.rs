//! The links of the volume service: its disk ranges, and the channels with Files, init,
//! the settings service and the document apps. A replacement (window_services.rs) gets
//! the same ranges and rights as the first service (SERVICE-STATE-CONTRACT.md, Volume).
use super::*;
use boot_protocol::disk::Range;

// Volume table v4 adds the system-domain extension (#1198), v5 the project
// domain.
pub(in crate::m2::m3) const SECTORS: u64 = if cfg!(feature = "test-window-session-projects") {
    3908
} else if SETTINGS_LINK == 1 {
    676
} else {
    580
};

struct Record {
    /// Confirmed data range, including the four read-only head sectors.
    data: Option<Range>,
    /// Only this instance can exchange its read grant. The chosen limit
    /// survives service replacement and cannot grow or shrink on restart.
    probe: Option<u64>,
    selected: Option<u64>,
    /// Requests that the disk got before the service of now.
    before: [u64; 3],
    /// The disk held a volume when a service of this session mounted it.
    volume: bool,
    epoch: u64,
    /// The handles of each client on its link, for a service that ends.
    held: [(usize, [u64; 2]); CLIENTS],
    publication_pending: bool,
}
/// Files, init, the settings service and at most two document apps.
const CLIENTS: usize = 5;
static mut RECORD: Record = Record {
    data: None,
    probe: None,
    selected: None,
    epoch: 1,
    before: [0; 3],
    volume: false,
    held: [(0, [0; 2]); CLIENTS],
    publication_pending: false,
};
fn record() -> &'static mut Record {
    // SAFETY: KERNEL held, IF=0, nonreentrant manifest/poll/syscall paths; no borrow
    // survives scheduling.
    unsafe { &mut *ptr::addr_of_mut!(RECORD) }
}

pub(super) fn alive(s: &State) -> bool {
    lives(s, VOLUME)
}
fn lives(s: &State, slot: usize) -> bool {
    !matches!(s.processes[slot].status, Status::Dead | Status::Dying)
}

/// The disk requests of the service of now.
pub(super) fn submitted() -> [u64; 3] {
    let all = m5::broker_summary().0;
    core::array::from_fn(|i| all[i] - record().before[i])
}

/// It mounted the volume with a flush. `report` is its word 224.
pub(super) fn serves(report: u64) {
    record().volume |= report >> 40 & 1 == 1;
    m5::settle();
}

const READ_ONLY: bool = cfg!(any(
    feature = "test-system-recover",
    feature = "test-window-session-readonly",
    feature = "test-window-session-readonly-mode"
));

fn rights() -> u64 {
    if READ_ONLY {
        BLOCK_READ
    } else {
        BLOCK_READ | BLOCK_WRITE | BLOCK_FLUSH
    }
}

/// Only the live service can exchange its initial range once. The service
/// recognises the format. Neither the device nor the starting sector is input.
pub(in crate::m2::m3) fn select_volume(s: &State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    let [handle, count, 0, 0, 0, 0] = a else {
        return Err(-1);
    };
    if slot != VOLUME || !alive(s) || record().probe != Some(handle) {
        return Err(-5);
    }
    let data = record().data.ok_or(-5i64)?;
    let scope = BlockScope {
        device: 0,
        first_sector: data.first + 4,
        sector_count: data.count - 4,
    };
    if (count != SECTORS && count != scope.sector_count)
        || record().selected.is_some_and(|size| size != count)
    {
        return Err(-5);
    }
    let pid = s.processes[slot].pid;
    let e = m4::engine();
    if e.check_block(pid, handle, BLOCK_READ)
        .map_err(|e| e.code())?
        .scope()
        != scope
    {
        return Err(-5);
    }
    let selected = e
        .create_block_device_with_rights(
            pid,
            BlockScope {
                sector_count: count,
                ..scope
            },
            rights(),
        )
        .map_err(|e| e.code())?;
    // The checked handle cannot change while the kernel holds the engine.
    e.close(pid, handle).unwrap();
    record().probe = None;
    record().selected = Some(count);
    // A replacement on the short scope no longer needs the larger read probe.
    record().data = Some(Range {
        first: data.first,
        count: count + 4,
    });
    Ok(selected)
}

/// The disk ranges and the link with Files.
pub(super) fn link(s: &State, data: Option<Range>, epoch: u64) {
    record().data = data;
    record().epoch = epoch;
    let [init, volume, app] = [INIT, VOLUME, MATERIAL].map(|i| s.processes[i].pid);
    // Files can have ended before the service. Then nobody sends or listens there.
    let files = if lives(s, MATERIAL) { app } else { volume };
    let (doc_reply, volume_reply) = channel(m4::engine(), files, volume);
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    let (doc_ingress, app_document) = documents::files_channel(s, files);
    #[cfg(not(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    )))]
    let (doc_ingress, app_document) = channel(m4::engine(), volume, files);
    let e = m4::engine();
    let root = e.create_endpoint(volume).unwrap();
    let other_doc = e.derive(volume, root, RECV).unwrap();
    e.close(volume, root).unwrap();
    // U03-T3: the read-only profile downgrades only the service and block grant;
    // Material stays EditMode::ReadWrite so a real save reaches the service.
    // The separate client read-only mode leaf keeps this same grant and also
    // starts Material in EditMode::ReadOnly (word 112 below).
    let mut grant = |first, sector_count, rights| {
        data.map_or(0, |range| {
            let scope = BlockScope {
                device: 0,
                first_sector: range.first + first,
                sector_count,
            };
            e.create_block_device_with_rights(volume, scope, rights)
                .unwrap()
        })
    };
    // Only installed data ranges of at least 64 MiB use the large layout.
    // The absolute-sector fallback covers exactly the original service scope.
    let large = data.filter(|range| range.count >= 64 * 2048);
    let sectors = large.map_or(SECTORS, |range| range.count - 4);
    let block = grant(
        4,
        sectors,
        if large.is_some() {
            BLOCK_READ
        } else {
            rights()
        },
    );
    record().probe = large.map(|_| block);
    // #1209: sectors 0 to 3 of the device or partition lie outside the volume
    // scope. A separate read-only grant lets the service see a partition table
    // or file system there and refuse to format; it can never write them.
    let probe = grant(0, 4, BLOCK_READ);
    #[cfg(any(
        feature = "test-window-session-readonly",
        feature = "test-window-session-readonly-mode"
    ))]
    require(
        e.check_block(volume, block, BLOCK_READ).is_ok()
            && e.check_block(volume, block, BLOCK_WRITE).is_err()
            && e.check_block(volume, block, BLOCK_FLUSH).is_err(),
        b"READONLY_GRANT",
    );
    require(
        data.is_none()
            || e.check_block(volume, probe, BLOCK_READ).is_ok()
                && e.check_block(volume, probe, BLOCK_WRITE).is_err()
                && e.check_block(volume, probe, BLOCK_FLUSH).is_err(),
        b"FOREIGN_PROBE_GRANT",
    );
    // A public identifier for creating a volume. Existing roots carry their own.
    let id = large.map_or(0, |_| u128::from_le_bytes(crate::m2::volume_id()));
    if large.is_some() && id == 0 {
        serial::write(b"WINDOW:VOLUME:NEW_ID:UNAVAILABLE\n");
    }
    for (at, value) in [
        (32, epoch),
        (48, block),
        (56, doc_ingress),
        (80, other_doc),
        (88, volume_reply),
        (72, volume_reply),
        (120, u64::from(READ_ONLY)),
        // The service takes no 0 for a client. No process has this number.
        (160, if app == files { app } else { u64::MAX }),
        (168, init),
        (176, volume),
        (216, probe),
        (432, large.map_or(0, |_| sectors)),
        (440, id as u64),
        (448, (id >> 64) as u64),
        // A missing Settings client does not change the partition layout.
        (456, SECTORS),
        // A batching hint, never a grant. Older manifests leave this zero.
        (464, m5::read_limit()),
    ] {
        put(s, VOLUME, at, value);
    }
    if lives(s, MATERIAL) {
        for (at, value) in [
            (32, epoch),
            (72, doc_reply),
            (80, app_document),
            (168, volume),
        ] {
            put(s, MATERIAL, at, value);
        }
    }
}

/// Of each client: its startup words with the send and the receive handle, and where it
/// looks for a new service (`peer::Storage` of the SDK runtime). The settings service
/// has incidents at 960.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
fn clients() -> impl Iterator<Item = (usize, [u64; 2], u64)> {
    [
        (MATERIAL, [80, 72], 960),
        (INIT, [608, 616], 960),
        (settings::SLOT, [64, 56], 200),
    ]
    .into_iter()
    .chain(documents::slots().map(|slot| (slot, [720, 728], 960)))
}

#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn epoch() -> u64 {
    record().epoch
}

/// Register only the fresh process. The other clients can write their own startup words.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn reopened(s: &State, slot: usize) {
    let epoch = epoch();
    let peer = receiving_pid(s);
    if peer == 0 {
        record().publication_pending = true;
    }
    for (held, (client, words, base)) in record().held.iter_mut().zip(clients()) {
        if slot == client {
            let handles = words.map(|at| word(s, slot, at));
            *held = (slot, handles);
            put(s, slot, 32, epoch);
            publish_link(s, slot, base, handles, 2 * (epoch - 1), peer);
            return;
        }
    }
    fail(b"UNKNOWN_VOLUME_CLIENT");
}

/// Publish every link, including the first one. Files and Sheets use this
/// descriptor to confirm which document is open before a replacement.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn hold(s: &State, epoch: u64) {
    record().held = [(0, [0; 2]); CLIENTS];
    for (held, (slot, words, _)) in record().held.iter_mut().zip(clients()) {
        if lives(s, slot) {
            *held = (slot, words.map(|at| word(s, slot, at)));
        }
    }
    record().publication_pending = true;
    publish(s, 2 * (epoch - 1), 0);
    publish_ready(s);
    #[cfg(feature = "test-window-session-net-recovery")]
    for (slot, [send, receive], base) in clients() {
        if lives(s, slot) && word(s, slot, send) != 0 {
            require(
                word(s, slot, base) == 2 * (epoch - 1)
                    && word(s, slot, base + 8) == receiving_pid(s)
                    && word(s, slot, base + 16) == word(s, slot, send)
                    && word(s, slot, base + 24) == word(s, slot, receive),
                b"STORAGE_BINDING",
            );
        }
    }
}

/// A failed mount still serves its existing refusal, without exposing volume data.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn receiving_pid(s: &State) -> u64 {
    if alive(s) && matches!(word(s, VOLUME, 192), 1 | 9) {
        s.processes[VOLUME].pid
    } else {
        0
    }
}

/// Publish retained kernel-owned handles only after mount has reached its receive loop.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn publish_ready(s: &State) {
    if !record().publication_pending {
        return;
    }
    let peer = receiving_pid(s);
    if peer != 0 {
        publish(s, 2 * (epoch() - 1), peer);
        record().publication_pending = false;
    }
}
/// Observation only: absent/offline, pending publication, or a receiving service.
pub(super) fn publication_state(_s: &State) -> u64 {
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    {
        if record().publication_pending {
            1
        } else if receiving_pid(_s) != 0 {
            2
        } else {
            0
        }
    }
    #[cfg(not(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    )))]
    {
        0
    }
}

/// The disk answers again, and there is room for every link. The display group can
/// still be replaced afterwards.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn ready(s: &State) -> Result<(), i64> {
    m5::reusable()?;
    let e = m4::engine();
    // Each client: two endpoints and at most eight nodes, and one more endpoint of the
    // general manifest. The ranges take two nodes.
    let room = e.available_endpoints() > 2 * CLIENTS + GROUP_ENDPOINTS
        && e.available_nodes() >= 8 * CLIENTS + 8 + GROUP_NODES
        && clients()
            .filter(|(slot, ..)| lives(s, *slot))
            .all(|(slot, ..)| e.available_slots(s.processes[slot].pid) >= 3);
    room.then_some(()).ok_or(-7)
}

/// The links of a new service, from the manifest of the session and not from the old one.
/// `ready` was checked: after that a failure is a kernel bug.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn start(s: &mut State, epoch: u64) -> Result<(), i64> {
    drop_links(s);
    record().before = m5::broker_summary().0;
    link(s, record().data, epoch);
    // It must not take a blank disk for a new one after a volume was there.
    // A write that did not finish may have left it blank.
    let volume = record().volume || m5::wrote();
    put(s, VOLUME, 240, u64::from(volume));
    if lives(s, settings::SLOT) {
        settings::manifest(s);
    }
    documents::manifest(s);
    hold(s, epoch);
    Ok(())
}

/// A client that waits for an answer of the old service stops waiting.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
fn drop_links(s: &State) {
    for (slot, handles) in record().held {
        if handles != [0; 2] && lives(s, slot) {
            for handle in handles {
                close_recorded(m4::engine(), s.processes[slot].pid, handle);
            }
        }
    }
}

/// Tell each client who the service is now; 0: nobody.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
fn publish(s: &State, change: u64, pid: u64) {
    let waiting = record().publication_pending;
    for ((slot, [send, receive]), (_, _, base)) in record().held.into_iter().zip(clients()) {
        if send != 0 && lives(s, slot) {
            // A terminally closed link must not look like a mount still in progress.
            let handles = if pid != 0 || waiting {
                [send, receive]
            } else {
                [0; 2]
            };
            publish_link(s, slot, base, handles, change, pid);
        }
    }
}

#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
fn publish_link(
    s: &State,
    slot: usize,
    base: u64,
    [send, receive]: [u64; 2],
    change: u64,
    pid: u64,
) {
    // The number is odd while the words change.
    for (at, value) in [
        (0, change | 1),
        (8, pid),
        (16, send),
        (24, receive),
        (0, change),
    ] {
        put(s, slot, base + at, value);
    }
}

/// No service comes any more: every client hears that at once, and keeps its work.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
pub(super) fn stay_off(s: &State, epoch: u64) {
    record().publication_pending = false;
    drop_links(s);
    // The number that the next service would have had.
    publish(s, 2 * epoch, 0);
}

//! Document apps (ADR-OPEN-DOCUMENT-20261222). They send to the volume service
//! on the ingress of init, which ends the right of an app that ended and closes
//! the volume. The service tells them apart by the sender that the kernel
//! stamps. A link gives no right to a document. Only Files can give one, for
//! one document at a time.
use super::*;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The document apps in the order in which the volume service numbers them, as
/// places in `APPS`: Sheets. The image viewer cannot open a document yet.
#[cfg(not(feature = "test-window-session-documents"))]
const PLACES: &[usize] = &[3];
#[cfg(feature = "test-window-session-documents")]
const PLACES: &[usize] = &[3, 2];

/// The volume service knows the process of this app.
pub(super) fn linked(place: usize) -> bool {
    PLACES.contains(&place)
}

/// The slots of the document apps.
pub(super) fn slots() -> impl Iterator<Item = usize> {
    PLACES.iter().map(|&place| APPS[place])
}

static CLOSED: AtomicBool = AtomicBool::new(false);

/// Call after the VOLUME words. The general manifest leaves the second ingress
/// without a sender, so that one is replaced.
pub(super) fn manifest(s: &State) {
    let [init, volume] = [INIT, VOLUME].map(|slot| s.processes[slot].pid);
    let epoch = word(s, VOLUME, 32);
    let e = m4::engine();
    let closed = e.close(volume, word(s, VOLUME, 80));
    require(closed.is_ok(), b"DOCUMENT_REWIRE");
    let shared = e.create_endpoint(volume).unwrap();
    let ingress = e.derive(volume, shared, RECV).unwrap();
    let request = e.bootstrap_delegate(volume, shared, init, SEND).unwrap();
    let (receive, reply) = channel(e, init, volume);
    settings::least_privilege(e, init, &[request, receive]);
    for (slot, at, value) in [
        (VOLUME, 80, ingress),
        (VOLUME, 72, reply),
        // The one domain that may close the volume, plus one.
        (VOLUME, 104, 2),
        (INIT, 608, request),
        (INIT, 616, receive),
        (INIT, 624, volume),
        (INIT, 664, epoch),
    ] {
        put(s, slot, at, value);
    }
    let mut offered = 0;
    for (app, &place) in (0..).zip(PLACES) {
        let slot = APPS[place];
        // A new volume service has no link with an app that ended before it.
        if matches!(s.processes[slot].status, Status::Dead | Status::Dying) {
            continue;
        }
        let pid = s.processes[slot].pid;
        let request = e.bootstrap_delegate(volume, shared, pid, SEND).unwrap();
        let (receive, reply) = channel(e, pid, volume);
        settings::least_privilege(e, pid, &[request, receive]);
        for (slot, at, value) in [
            (VOLUME, 400 + 16 * app, reply),
            (VOLUME, 408 + 16 * app, pid),
            (INIT, 704 + 8 * app, place as u64 + 1),
            (slot, 720, request),
            (slot, 728, receive),
            (slot, 736, volume),
            (slot, 744, epoch),
            (slot, 752, app),
        ] {
            put(s, slot, at, value);
        }
        offered |= 1 << app;
    }
    e.close(volume, shared).unwrap();
    // Files offers only the document apps of this image, one bit for each.
    if !matches!(s.processes[MATERIAL].status, Status::Dead | Status::Dying) {
        put(s, MATERIAL, 720, offered);
    }
}

pub(super) fn poll(s: &State) {
    #[cfg(feature = "test-window-session-documents")]
    probe::poll(s);
    if s.processes[VOLUME].status != Status::Dead
        && word(s, VOLUME, 192) == 2
        && !CLOSED.swap(true, Relaxed)
    {
        serial::write(b"WINDOW:VOLUME:CLOSED\n");
    }
}

/// TEST: one fixture (sdk/examples/volume-docs, document-probe) runs in the
/// place of Files and of both document apps. The kernel shows each of them how
/// far the others are, and reports; the fixture does every check itself.
#[cfg(feature = "test-window-session-documents")]
pub(super) mod probe {
    use super::*;

    pub(in super::super) const ELF: &[u8] = include_bytes!(env!("NOS_DOCUMENT_PROBE_ELF"));
    pub(in super::super) const ROLES: [usize; 3] = [MATERIAL, APPS[PLACES[0]], APPS[PLACES[1]]];
    /// A change of one of the first `STEPS` words reports them all.
    const STEPS: usize = 8;
    const WORDS: [(&[u8], usize, u64); 13] = [
        (b"WINDOW:DOCUMENTS:FILES:", ROLES[0], 480),
        (b"WINDOW:DOCUMENTS:FIRST:", ROLES[1], 480),
        (b"WINDOW:DOCUMENTS:SECOND:", ROLES[2], 480),
        (b"WINDOW:DOCUMENTS:FILES_FAILED:", ROLES[0], 488),
        (b"WINDOW:DOCUMENTS:FIRST_FAILED:", ROLES[1], 488),
        (b"WINDOW:DOCUMENTS:SECOND_FAILED:", ROLES[2], 488),
        (b"WINDOW:DOCUMENTS:RIGHTS_ENDED:", INIT, 720),
        (b"WINDOW:DOCUMENTS:CLOSE:", INIT, 728),
        (b"WINDOW:DOCUMENTS:INIT_TICKS:", INIT, 736),
        (b"WINDOW:DOCUMENTS:SAVE_TICKS:", ROLES[0], 496),
        (b"WINDOW:DOCUMENTS:SENT:", ROLES[1], 496),
        (b"WINDOW:DOCUMENTS:FULL:", ROLES[1], 504),
        (b"WINDOW:DOCUMENTS:DROPPED_SAVES:", VOLUME, 360),
    ];
    static mut REPORT: [u64; WORDS.len()] = [0; WORDS.len()];

    pub(super) fn poll(s: &State) {
        // SAFETY: KERNEL held, IF=0, nonreentrant poll; the borrow ends before
        // any scheduling.
        let last = unsafe { &mut *ptr::addr_of_mut!(REPORT) };
        let alive = |slot: usize| s.processes[slot].status != Status::Dead;
        let mut now = *last;
        for (value, (_, slot, at)) in now.iter_mut().zip(WORDS) {
            // The dropped saves as they were before init closed the volume.
            if alive(slot) && (slot != VOLUME || last[6] == 0) {
                *value = word(s, slot, at);
            }
        }
        if alive(INIT) {
            put(s, INIT, 744, now[6]);
        }
        for slot in ROLES.into_iter().filter(|slot| alive(*slot)) {
            for (at, value) in [(800, now[0]), (808, now[1]), (816, now[2]), (824, now[7])] {
                put(s, slot, at, value);
            }
        }
        if now[..STEPS] != last[..STEPS] {
            for ((label, ..), value) in WORDS.into_iter().zip(now) {
                print_number(label, value);
            }
            *last = now;
        }
    }
}

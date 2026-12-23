//! Document apps (ADR-OPEN-DOCUMENT-20261222). Each has its own link to the
//! volume service. Init has the second ingress there: it ends the right of an
//! app that ended, and it closes the volume. A link gives no right to a
//! document. Only Files can give one, for one document at a time.
use super::*;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[cfg(feature = "native-window-session-keystate")]
compile_error!("the volume service has no endpoint left for document apps and the key state");
// The project service needs two endpoints of the volume service as well, so its TEST profiles
// have no document apps (window_session.rs) until one process may own more than four.

/// The document apps in the order in which the volume service numbers them, as
/// places in `APPS`: Sheets. The image viewer cannot open a document yet.
#[cfg(not(feature = "test-window-session-documents"))]
const PLACES: &[usize] = &[3];
#[cfg(feature = "test-window-session-documents")]
const PLACES: &[usize] = &[3, 2];

static CLOSED: AtomicBool = AtomicBool::new(false);

/// Call after the VOLUME words. The general manifest leaves the second ingress
/// without a sender, so that one is replaced.
pub(super) fn manifest(s: &State) {
    let [init, volume] = [INIT, VOLUME].map(|slot| s.processes[slot].pid);
    let epoch = word(s, VOLUME, 32);
    let e = m4::engine();
    let closed = e.close(volume, word(s, VOLUME, 80));
    require(closed.is_ok(), b"DOCUMENT_REWIRE");
    let (ingress, request) = channel(e, volume, init);
    let (receive, reply) = channel(e, init, volume);
    settings::least_privilege(e, init, &[request, receive]);
    let apps = e.create_endpoint(volume).unwrap();
    let from_apps = e.derive(volume, apps, RECV).unwrap();
    for (slot, at, value) in [
        (VOLUME, 80, ingress),
        (VOLUME, 72, reply),
        // The one domain that may close the volume, plus one.
        (VOLUME, 104, 2),
        (VOLUME, 432, from_apps),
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
        let pid = s.processes[slot].pid;
        let request = e.bootstrap_delegate(volume, apps, pid, SEND).unwrap();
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
    e.close(volume, apps).unwrap();
    // Files offers only the document apps of this image, one bit for each.
    put(s, MATERIAL, 720, offered);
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
            if alive(slot) {
                *value = word(s, slot, at);
            }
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

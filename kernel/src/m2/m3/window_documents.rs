//! Document apps (ADR-OPEN-DOCUMENT-20261222). They send to the volume service
//! on the ingress of init, which ends the right of an app that ended and closes
//! the volume. The service tells them apart by the sender that the kernel
//! stamps. A link gives no right to a document. Only Files can give one, for
//! one document at a time.
use super::*;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// The document apps in the order in which the volume service numbers them, as
/// places in `APPS`: Sheets. The image viewer cannot open a document yet.
#[cfg(not(feature = "test-window-session-documents"))]
const PLACES: &[usize] = &[3];
#[cfg(feature = "test-window-session-documents")]
const PLACES: &[usize] = &[3, 2];

/// The slots of the document apps.
pub(super) fn slots() -> impl Iterator<Item = usize> {
    PLACES.iter().map(|&place| APPS[place])
}

/// Files, as a place in `APPS`.
const FILES: usize = 0;

/// The volume service knows the process of this app.
pub(super) fn linked(place: usize) -> bool {
    place == FILES || PLACES.contains(&place)
}

/// The words on the page of the volume service with the reply endpoint and the process of
/// this app; the service reads them as `PLACES`.
fn words(place: usize) -> Option<[u64; 2]> {
    if place == FILES {
        return Some([88, 160]);
    }
    let app = PLACES.iter().position(|&other| other == place)? as u64;
    Some([400 + 16 * app, 408 + 16 * app])
}

/// The send rights on the ingress of Files and on that of the document apps. The volume
/// service keeps them, only so that the kernel can give them to the next process of an app.
static OWN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn own(place: usize) -> u64 {
    OWN[usize::from(place != FILES)].load(Relaxed)
}
/// A new ingress of the volume service. `at` is its word there, and `OWN` its send right.
fn ingress(s: &State, own: usize, at: u64) {
    let (e, volume) = (m4::engine(), s.processes[VOLUME].pid);
    let root = e.create_endpoint(volume).unwrap();
    put(s, VOLUME, at, e.derive(volume, root, RECV).unwrap());
    let send = e.derive(volume, root, SEND | capability_core::TRANSFER);
    OWN[own].store(send.unwrap(), Relaxed);
    e.close(volume, root).unwrap();
}

/// Keep a send right for subsequent Files processes.
pub(super) fn files_channel(s: &State, files: u64) -> (u64, u64) {
    ingress(s, 0, 56);
    let send = m4::engine()
        .bootstrap_delegate(s.processes[VOLUME].pid, own(FILES), files, SEND)
        .unwrap();
    (word(s, VOLUME, 56), send)
}

/// What `connect` needs of the volume service, which can close its own handles and write
/// its own page: a living process with that send right, a free slot, and both words of the
/// place 0. It sets them to 0 when init reports the end of the old process.
pub(super) fn vacant(s: &State, e: &Engine, place: usize) -> bool {
    let volume = &s.processes[VOLUME];
    words(place).is_some_and(|words| {
        !matches!(volume.status, Status::Dead | Status::Dying)
            && words.iter().all(|&at| word(s, VOLUME, at) == 0)
            && e.check_delegation(volume.pid, own(place), SEND).is_ok()
            && e.available_slots(volume.pid) >= 1
    })
}

/// Link the process in `place` with the volume service, at its first start or a later one.
/// The service reads its words at its own start, or when init sends STARTED.
pub(super) fn connect(s: &State, place: usize) {
    let Some([reply_word, sender_word]) = words(place) else {
        return;
    };
    let (slot, e) = (APPS[place], m4::engine());
    let [pid, volume] = [slot, VOLUME].map(|slot| s.processes[slot].pid);
    let request = e.bootstrap_delegate(volume, own(place), pid, SEND).unwrap();
    let (receive, reply) = channel(e, pid, volume);
    settings::least_privilege(e, pid, &[request, receive]);
    put(s, VOLUME, reply_word, reply);
    put(s, VOLUME, sender_word, pid);
    let page = if place == FILES {
        // Files offers only the document apps of this image, one bit for each.
        let offered = (1 << PLACES.len()) - 1;
        let mode = u64::from(CLIENT_READ_ONLY);
        [
            (72, receive),
            (80, request),
            (112, mode),
            (168, volume),
            (720, offered),
        ]
    } else {
        let app = (reply_word - 400) / 16;
        let epoch = volume::epoch();
        [
            (720, request),
            (728, receive),
            (736, volume),
            (744, epoch),
            (752, app),
        ]
    };
    for (at, value) in page {
        put(s, slot, at, value);
    }
}

static CLOSED: AtomicBool = AtomicBool::new(false);
static LOOKED: AtomicU64 = AtomicU64::new(u64::MAX);

/// Replace the unused second ingress with one shared by init and the document apps.
pub(super) fn manifest(s: &State) {
    let [init, volume] = [INIT, VOLUME].map(|slot| s.processes[slot].pid);
    let epoch = volume::epoch();
    let closed = m4::engine().close(volume, word(s, VOLUME, 80));
    require(closed.is_ok(), b"DOCUMENT_REWIRE");
    ingress(s, 1, 80);
    let e = m4::engine();
    let request = e
        .bootstrap_delegate(volume, OWN[1].load(Relaxed), init, SEND)
        .unwrap();
    let (receive, reply) = channel(e, init, volume);
    settings::least_privilege(e, init, &[request, receive]);
    for (slot, at, value) in [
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
    if !matches!(s.processes[MATERIAL].status, Status::Dead | Status::Dying) {
        put(s, MATERIAL, 720, (1 << PLACES.len()) - 1);
    }
    for (app, &place) in (0..).zip(PLACES) {
        if matches!(
            s.processes[APPS[place]].status,
            Status::Dead | Status::Dying
        ) {
            continue;
        }
        connect(s, place);
        put(s, INIT, 704 + 8 * app, place as u64 + 1);
    }
}

pub(super) fn poll(s: &State) {
    #[cfg(feature = "test-window-session-documents")]
    probe::poll(s);
    // At every kernel entry, so only after the volume service itself ran or a tick passed.
    if (LOOKED.swap(s.ticks, Relaxed) != s.ticks || s.current == VOLUME)
        && s.processes[VOLUME].status != Status::Dead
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

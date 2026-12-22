//! Document apps (ADR-OPEN-DOCUMENT-20261222). Each has its own link to the
//! volume service. Init has the second ingress there: it ends the right of an
//! app that ended, and it closes the volume. A link gives no right to a
//! document. Only Files can give one, for one document at a time.
use super::*;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[cfg(feature = "native-window-session-keystate")]
compile_error!("the volume service has no endpoint left for document apps and the key state");

/// The document apps in the order in which the volume service numbers them, as
/// places in `APPS`: Sheets. The image viewer cannot open a document yet.
const PLACES: &[usize] = &[3];

static CLOSED: AtomicBool = AtomicBool::new(false);

/// Call after the VOLUME words. The general manifest leaves the second ingress
/// without a sender, so that one is replaced.
pub(super) fn manifest(s: &State) {
    let [init, volume] = [INIT, VOLUME].map(|slot| s.processes[slot].pid);
    let epoch = word(s, VOLUME, 32);
    let e = m4::engine();
    let closed = e.close(volume, word(s, VOLUME, 80));
    require(closed.is_ok(), b"DOCUMENT_REWIRE");
    let (ingress, request) = plain_channel(e, volume, init);
    let (receive, reply) = plain_channel(e, init, volume);
    settings::least_privilege(e, init, &[request, receive]);
    let apps = e.create_capless_endpoint(volume).unwrap();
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
        let (receive, reply) = plain_channel(e, pid, volume);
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
    if s.processes[VOLUME].status != Status::Dead
        && word(s, VOLUME, 192) == 2
        && !CLOSED.swap(true, Relaxed)
    {
        serial::write(b"WINDOW:VOLUME:CLOSED\n");
    }
}

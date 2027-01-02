#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
#[cfg(any(feature = "project-keys", feature = "document-apps"))]
#[path = "init_link.rs"]
mod link;
#[cfg(feature = "project-keys")]
#[path = "init_projects.rs"]
mod projects;
#[cfg(feature = "sign-in")]
#[path = "init_sign_in.rs"]
mod sign_in;
#[path = "../../system/src/support.rs"]
mod support;
#[cfg(feature = "document-apps")]
use nieuw_os_sdk_runtime::peer::Storage;
use nieuw_os_sdk_runtime::{
    app_control, native,
    process::{ChildProcess, LaunchImage, ProcessStatus},
    Handle, Outgoing, ReceiveEndpoint, SendEndpoint,
};
use nieuw_os_window_session::{
    app_exit::{self, Stop, APP_CLOSE_REQUEST, APP_ENDED, SHOW_APP, STOP_ANSWERED, STOP_CHECK},
    apps::MAX_APPS,
    boot::CONTROL,
    consent::Consent,
    idle::{Idle, InitState, NativeIdle, Quiet},
    install,
    quantum::{self, Jobs},
    recovery::{
        app_mask, ready_bit_with_apps, ready_mask, Bond, Bonds, Group, Recovery, ANSWER_TICKS,
        READY_TICKS,
    },
    starts::{self, Starts},
    window_size::{self, APP_RESIZE},
};
#[cfg(feature = "document-apps")]
use nieuw_os_window_session::{
    app_questions::{From as Asked, News, Questions},
    documents::{Documents, EXCHANGE_TICKS},
};
use system_journal::ServiceIdentity;
#[derive(Clone, Copy)]
struct Boot {
    generation: u64,
    registry: ReceiveEndpoint,
    apps: [SendEndpoint; MAX_APPS],
    app_count: usize,
    comp: SendEndpoint,
    pids: [u64; MAX_APPS + 3],
    surface_epoch: u64,
    input_epoch: u64,
    launch: LaunchImage,
    process: ChildProcess,
    /// OBSERVE-only status handles for `apps`, startup words 192 + 8 * i.
    observe: [ChildProcess; MAX_APPS],
}
impl Boot {
    fn app_mask(&self) -> u8 {
        app_mask(self.app_count).unwrap_or_else(|| fail(3))
    }
    fn ready_mask(&self) -> u16 {
        ready_mask(self.app_count).unwrap_or_else(|| fail(3))
    }
    fn group(self) -> Group {
        Group {
            generation: self.generation,
            surface_epoch: self.surface_epoch,
            input_epoch: self.input_epoch,
        }
    }
}
#[cfg(feature = "installer-test")]
#[path = "installer_test.rs"]
mod installer_test;
fn fail(code: u64) -> ! {
    support::put(488, code);
    native::exit(code)
}
fn handle(at: u64) -> Handle {
    Handle::from_raw(support::word(at)).unwrap_or_else(|_| fail(1))
}
fn read() -> Boot {
    if support::word(32) != u64::from_le_bytes(*b"WININIT1") {
        fail(2);
    }
    let app_count = match support::word(176) {
        0 => 2, // Legacy two-app image.
        n if (2..=MAX_APPS as u64).contains(&n) => n as usize,
        _ => fail(3),
    };
    let boot = Boot {
        generation: support::word(40),
        registry: ReceiveEndpoint::from_handle(handle(48)),
        apps: core::array::from_fn(|i| {
            let at = if i >= app_count {
                56
            } else if i < 2 {
                56 + 8 * i as u64
            } else {
                256 + 8 * (i as u64 - 2)
            };
            SendEndpoint::from_handle(handle(at))
        }),
        app_count,
        comp: SendEndpoint::from_handle(handle(72)),
        pids: core::array::from_fn(|i| {
            if i < app_count {
                support::word(if i < 2 {
                    80 + 8 * i as u64
                } else {
                    304 + 8 * (i as u64 - 2)
                })
            } else if i < app_count + 3 {
                support::word(96 + 8 * (i - app_count) as u64)
            } else {
                0
            }
        }),
        surface_epoch: support::word(120),
        input_epoch: support::word(128),
        launch: LaunchImage::from_handle(handle(136)),
        process: ChildProcess::from_handle(handle(144)),
        observe: core::array::from_fn(|i| {
            ChildProcess::from_handle(handle(192 + 8 * if i < app_count { i as u64 } else { 0 }))
        }),
    };
    if boot.generation == 0
        || boot.surface_epoch == 0
        || boot.input_epoch == 0
        || boot.pids[..app_count + 3].contains(&0)
        || boot.pids[..app_count + 3]
            .iter()
            .enumerate()
            .any(|(i, p)| boot.pids[..i].contains(p))
    {
        fail(3);
    }
    boot
}
/// How often init looks at its processes while nothing happens.
const REST_TICKS: u64 = 5;
fn tick() -> u64 {
    native::monotonic_ticks().unwrap_or_else(|_| fail(4))
}
/// `false` when the peer refused or stayed full; the caller decides whether
/// that is fatal.
fn try_send(to: SendEndpoint, payload: &[u8]) -> bool {
    let m = Outgoing::new(CONTROL, payload).unwrap_or_else(|_| fail(5));
    retry_send(|| native::send(to, &m))
}
fn retry_send(mut send: impl FnMut() -> Result<(), nieuw_os_sdk_runtime::Error>) -> bool {
    let start = tick();
    loop {
        match send() {
            Ok(()) => return true,
            Err(e) if e.is_again() && tick() - start < app_exit::CONTROL_TICKS => {
                let _ = native::yield_now();
            }
            Err(_) => return false,
        }
    }
}
/// Start app `slot` again. `None`: ask later. Only what belongs to this app may change
/// on the startup page.
fn start_app(boot: &mut Boot, slot: usize) -> Option<bool> {
    let process = match native::restart_app(boot.launch, boot.observe[slot]) {
        Ok(process) => process,
        Err(error) if error.is_again() => return None,
        Err(_) => return Some(false),
    };
    let updated = read();
    let others = |i: &usize| *i != slot;
    if updated.observe[slot] != process
        || updated.pids[slot] == boot.pids[slot]
        || updated.apps[slot] == boot.apps[slot]
        || updated.app_count != boot.app_count
        || updated.group() != boot.group()
        || updated.process != boot.process
        || (0..boot.app_count + 3)
            .filter(others)
            .any(|i| updated.pids[i] != boot.pids[i])
        || (0..boot.app_count)
            .filter(others)
            .any(|i| updated.apps[i] != boot.apps[i] || updated.observe[i] != boot.observe[i])
    {
        fail(23);
    }
    *boot = updated;
    Some(true)
}
/// The compositor kind (0 clean, 1 abnormal) once app `i` has ended.
fn ended(boot: &Boot, i: usize) -> Option<u8> {
    app_exit::kind(native::status(boot.observe[i]).unwrap_or_else(|_| fail(19)))
}
#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}
/// Only the opt-in shutdown profile supplies this init-only handle. A busy
/// broker is the sole retryable refusal. Never report a successful exit on error.
fn lock_before_exit() {
    if support::word(160) == 0 {
        return;
    }
    let power = handle(160);
    let locked = app_exit::lock_for_shutdown(
        || native::lock_keyring(power),
        native::monotonic_ticks,
        native::yield_now,
    );
    locked.unwrap_or_else(|_| fail(20));
}

#[cfg(feature = "document-apps")]
fn store(link: link::Link, epoch: u64) -> volume_core::client::Client<link::Volume> {
    // Protected projects number their requests on this link from 1. A late answer
    // to one of those can never pass for an answer to one of these.
    volume_core::client::Client::new(link::Volume(link), epoch, 1 << 32)
}
/// Startup words 608 to 624 and 664: the link to the volume service. 704 and
/// 712: the place of each document app in the list of apps, plus one.
#[cfg(feature = "document-apps")]
fn documents() -> Documents<link::Volume> {
    let tag = volume_core::wire::TAG;
    Documents::new(
        store(
            link::Link::read(608, tag, EXCHANGE_TICKS),
            support::word(664),
        ),
        core::array::from_fn(|app| match support::word(704 + 8 * app as u64) {
            0 => 0,
            place @ 1..=8 => 1 << (place - 1),
            _ => fail(3),
        }),
    )
}

fn send_once(to: SendEndpoint, payload: &[u8]) -> bool {
    let message = Outgoing::new(CONTROL, payload).unwrap_or_else(|_| fail(5));
    native::send(to, &message).is_ok()
}

fn expire_job(jobs: &mut Jobs, local: &mut Option<SendEndpoint>) {
    if jobs.expire(tick()).is_some() {
        // Stop accepting work before the kernel retires this fixed pair.
        // The terminal notification can still wait for compositor space.
        *local = None;
        support::put(584, 1);
    }
}

#[inline(never)]
fn run() -> ! {
    // TEST only: syscall 0x94 refuses every process but AUTH.
    #[cfg(feature = "auth-tpm-test")]
    if native::auth_tpm_submit(1, &[]) != Err(nieuw_os_sdk_runtime::Error::Kernel(-5)) {
        fail(60);
    }
    #[cfg(feature = "auth-principal")]
    if native::auth_lock_epoch() != Err(nieuw_os_sdk_runtime::Error::Kernel(-1)) {
        fail(98);
    }
    let mut idle =
        Idle::new(native::abi_info().unwrap_or_else(|_| fail(7))).unwrap_or_else(|_| fail(7));
    let mut quiet = Quiet::default();
    let mut boot = read();
    #[cfg(feature = "project-keys")]
    let mut projects: Option<projects::Projects> = None;
    #[cfg(feature = "installer-test")]
    let mut install = installer_test::Test::default();
    #[cfg(feature = "document-apps")]
    // An installer start (word 752) has no volume service to link to.
    let mut documents = (support::word(752) == 0).then(documents);
    #[cfg(feature = "sign-in")]
    let mut sign_in = sign_in::SignIn::start();
    #[cfg(feature = "document-apps")]
    let mut storage = Storage::read(support::word);
    // What an app may have, asked of the person (ADR-APP-QUESTIONS-20261224).
    #[cfg(feature = "document-apps")]
    let mut questions = Questions::default();
    #[cfg(all(feature = "document-apps", feature = "sign-in"))]
    let mut account = sign_in.account();
    // With protected projects a windowless client holds the place of Files.
    // The desktop does not wait for it, or for the service behind it.
    let mut mask = u16::from(cfg!(feature = "project-keys"));
    let mut running = false;
    let mut recovering = false;
    let mut recovery: Option<Recovery> = None;
    let mut bonds = Bonds::default();
    // Every new display is locked until it hears that the session is open. Without sign-in
    // it always is; with sign-in only `sign_in` tells it.
    let mut opened = cfg!(feature = "sign-in");
    let mut stopping = false;
    let mut refusal = app_exit::Refusal::default();
    // The app that the compositor still has to bring to the front.
    let mut show = None;
    let mut sizes = window_size::Changes::default();
    let mut starts = Starts::default();
    let mut restart = false;
    let mut asked_at = 0;
    let mut stop_from = 0;
    // The person goes on without an app that does not close, and the apps that did not.
    let (mut anyway, mut left) = (false, 0u8);
    // The screen says that the stop waits for the disk.
    let mut told = false;
    let mut asked = 0u8;
    // What Files answered before the first app of this stop ended, see `next_stop`.
    let mut checked = None;
    // The app that asks the person something first, and the stop that goes on after it.
    let mut declined = None;
    let mut answered = None;
    let mut was_signed_in = false;
    // Apps that ended on their own, and those the current compositor was told.
    let mut gone = 0u8;
    let mut reported = 0u8;
    let mut start = tick();
    // How long there is no display group that works. A second replacement gets no new time.
    let mut waiting = start;
    let mut again = false;
    let mut restarts = 0u64;
    // Zero in every start but one from an installation medium. The kernel compares the
    // disk that the person agreed to with the disk itself and gives the right once.
    let installer = Handle::from_raw(support::word(752))
        .ok()
        .map(ChildProcess::from_handle);
    let mut consent = Consent::default();
    // An absent service leaves its own word zero. AUTH and the Key Service
    // have separate lifecycles and never enter this restart loop.
    let mut services = [ServiceIdentity::Network, ServiceIdentity::ObjectStore].map(|service| {
        Handle::from_raw(support::word(service.init_process_word().unwrap()))
            .ok()
            .filter(|_| service == ServiceIdentity::Network || !cfg!(feature = "project-keys"))
            .map(ChildProcess::from_handle)
    });
    let mut rejected = 0u64;
    let caller = support::word(568);
    let mut jobs = Jobs::default();
    let mut local = if caller != 0 && boot.app_count == 5 {
        Some(SendEndpoint::from_handle(handle(560)))
    } else {
        None
    };
    loop {
        #[cfg(feature = "installer-test")]
        install.step(tick().wrapping_sub(start));
        // TEST only: the kernel sets this word while AUTH has a key in the
        // TPM. A busy broker refuses; the next pass asks again.
        #[cfg(feature = "auth-tpm-test")]
        if support::word(704) == 1 && native::lock_keyring(handle(160)).is_ok() {
            support::put(704, 0);
        }
        if !opened && send_once(boot.comp, &app_exit::SESSION_OPEN) {
            opened = true;
            refusal.clear();
        }
        #[cfg(feature = "sign-in")]
        sign_in.turn(boot.launch, !stopping, |bytes| send_once(boot.comp, bytes));
        // An app starts only while somebody is signed in, and no request outlives a lock: the
        // pass below reads a whole queue before the next session can open.
        #[cfg(feature = "sign-in")]
        let signed_in = sign_in.is_open();
        #[cfg(not(feature = "sign-in"))]
        let signed_in = true;
        if !signed_in {
            starts.stop();
            // A stop asked for before the lock ends with it; one asked for under it stays.
            if was_signed_in {
                (declined, answered) = (None, None);
            }
        }
        was_signed_in = signed_in;
        // Before any message is read: an answer from before this moment gives nothing.
        #[cfg(feature = "document-apps")]
        let asking = {
            #[cfg(feature = "sign-in")]
            if account != sign_in.account() {
                account = sign_in.account();
                questions.person_changed(tick());
            }
            let asking = running
                && signed_in
                && !recovering
                && !stopping
                && gone & 1 == 0
                && storage.there.is_some()
                && Storage::read(support::word) == storage;
            if !asking {
                questions.stop(tick());
            }
            asking
        };
        if jobs.pending() {
            let active = running && !recovering && !stopping;
            if let Some(run) = local.filter(|_| active) {
                if jobs.dispatch(tick(), |payload| {
                    native::send(run, &Outgoing::new(CONTROL, payload)?)
                }) {
                    // The kernel already reclaimed the pair; never advertise it again.
                    local = None;
                }
            }
            expire_job(&mut jobs, &mut local);
            jobs.deliver(boot.generation, active, |bytes| send_once(boot.comp, bytes));
        }
        let mut registry_empty = false;
        let mut received_this_pass = false;
        for _ in 0..16 {
            let m = match native::receive(boot.registry) {
                Ok(m) => m,
                Err(e) if e.is_again() => {
                    registry_empty = true;
                    break;
                }
                Err(_) => fail(8),
            };
            received_this_pass = true;
            if m.cap_count() != 0 {
                let _ = native::close_received_caps(&m);
                rejected += 1;
                continue;
            }
            #[cfg(feature = "project-keys")]
            if projects.as_mut().is_some_and(|p| p.take(&m)) {
                continue;
            }
            let index = boot.pids[..boot.app_count + 3]
                .iter()
                .position(|p| *p == m.sender());
            if let (Some(_), install::TAG) = (installer, m.tag()) {
                // Only the current screen speaks for the person, and for one disk at a time.
                match install::Message::decode(m.payload()) {
                    Some(install::Message::Install(disk)) if index == Some(boot.app_count) => {
                        // No installation starts while the computer is about to stop.
                        let taken = if stopping {
                            consent.deny(boot.generation)
                        } else {
                            consent.ask(disk, boot.generation)
                        };
                        rejected += u64::from(!taken);
                    }
                    _ => rejected += 1,
                }
                continue;
            }
            if local.is_some() {
                let active = running && !recovering && !stopping;
                if m.sender() == caller {
                    // Time can cross the deadline while draining earlier registry messages.
                    expire_job(&mut jobs, &mut local);
                    if m.tag() == CONTROL && jobs.finish(m.payload(), boot.generation).is_some() {
                        continue;
                    }
                    rejected += 1;
                    continue;
                }
                if index == Some(boot.app_count)
                    && !recovering
                    && m.tag() == CONTROL
                    && m.payload() == [quantum::RUN]
                    && jobs.advertised_to(boot.generation)
                {
                    // A duplicate must not cancel an in-flight job or replace its result.
                    if jobs.pending() {
                        rejected += 1;
                        continue;
                    }
                    let start = tick();
                    // Read-only observation of the same monotonic start as the deadline.
                    support::put(576, start);
                    if !active || jobs.queue(boot.generation, start).is_none() {
                        jobs.fail(boot.generation);
                    }
                    continue;
                }
            }
            #[cfg(feature = "document-apps")]
            if let (true, Some(documents)) = (
                m.tag() == CONTROL && m.payload().len() == volume_core::question::Message::SIZE,
                &mut documents,
            ) {
                let from = match index {
                    Some(0) => Some(Asked::Files),
                    Some(i) if i == boot.app_count => Some(Asked::Display),
                    Some(i) if i < boot.app_count => documents.app(i).map(Asked::App),
                    _ => None,
                };
                let lives = |i: usize| {
                    i >= boot.app_count || gone & (1 << i) == 0 && ended(&boot, i).is_none()
                };
                let from = from.filter(|_| index.is_some_and(lives));
                let may = asking && !stopping && lives(0) && documents.can_ask();
                let news = from.map(|from| questions.receive(from, m.payload(), may, tick()));
                match news {
                    Some(News::Taken) => {}
                    Some(News::Open(right)) => {
                        if !documents.opened(&right.encode(), gone) {
                            documents.end_right(right);
                        }
                    }
                    Some(News::End(right)) => documents.end_right(right),
                    Some(News::Foreign) | None => rejected += 1,
                }
                continue;
            }
            // Files, the first in the list, opened a document in another app.
            #[cfg(feature = "document-apps")]
            if m.tag() == CONTROL
                && documents.as_mut().is_some_and(|d| {
                    (index == Some(0) && gone & 1 == 0 && d.opened(m.payload(), gone))
                        || d.confirm(index, m.payload(), gone)
                })
            {
                continue;
            }
            if let Some(slot) = app_exit::close_request(
                index,
                m.tag(),
                m.payload(),
                boot.app_count,
                running && !recovering && !stopping,
            ) {
                if gone & (1 << slot) == 0 && ended(&boot, slot).is_none() {
                    // A close request that the app does not take is dropped.
                    let _ = send_once(boot.apps[slot], &[APP_CLOSE_REQUEST]);
                    // From here on the person closes a window and stops nothing.
                    declined.take_if(|(app, _)| *app == slot);
                }
                continue;
            }
            if let Some((slot, fits)) =
                window_size::accept(index, m.tag(), m.payload(), boot.app_count)
            {
                let may = fits
                    && running
                    && !recovering
                    && !stopping
                    && gone & (1 << slot) == 0
                    && ended(&boot, slot).is_none()
                    && bonds.mask(&[Bond::Bound]) & (1 << slot) != 0;
                sizes.ask(slot, may, || send_once(boot.apps[slot], &[APP_RESIZE]));
                continue;
            }
            if let Some(slot) = starts::request(
                index == Some(boot.app_count) && m.tag() == CONTROL,
                m.payload(),
                boot.app_count,
            ) {
                starts.ask(slot, running && !stopping && signed_in, gone, tick());
                continue;
            }
            if m.tag() == CONTROL && m.payload().len() == 1 {
                match (index, m.payload()[0]) {
                    (Some(i), APP_RESIZE) if i < boot.app_count && sizes.done(i) => {}
                    (Some(i), op @ (1 | 7 | 8)) if i < boot.app_count => {
                        let dead = recovery.as_ref().is_some_and(Recovery::awaiting_pause);
                        if !bonds.answer(i, op, dead) {
                            rejected += 1;
                        } else if op == 1 {
                            mask |= 1 << i;
                        }
                    }
                    // DONE precedes exit. Wait for the process handle below.
                    (Some(i), 3) if i < boot.app_count && asked & (1 << i) != 0 => {}
                    (Some(0), STOP_CHECK) if stopping && checked == Some(false) => {
                        checked = Some(true);
                    }
                    // The storage service bounds each wait, and `STOP_LIMIT` all of them.
                    (Some(0), op) if app_control::disk_busy(op) => {
                        let now = tick();
                        if stopping
                            && !anyway
                            && (asked & 1 != 0 || checked == Some(false))
                            && now.saturating_sub(stop_from) < app_exit::STOP_LIMIT
                        {
                            asked_at = now;
                            if !core::mem::replace(&mut told, true) {
                                refusal.waits();
                            }
                        }
                    }
                    (Some(i), 6)
                        if i < boot.app_count
                            && stopping
                            && (asked & (1 << i) != 0 || i == 0 && checked == Some(false)) =>
                    {
                        declined = Some((i, if restart { 10 } else { 9 }));
                        stopping = false;
                        restart = false;
                        support::put(496, 1);
                        refusal.declined();
                        show = Some(i as u8);
                    }
                    // The compositor asks again: it knows whether the disk still writes.
                    (Some(i), STOP_ANSWERED) if i < boot.app_count => {
                        let own = declined.take_if(|(app, _)| *app == i && !stopping);
                        answered = own.map(|(_, op)| op).or(answered);
                    }
                    // [10] restarts: the same save/discard/cancel flow as [9].
                    (Some(i), sent)
                        if matches!(sent & !app_exit::ANYWAY, 9 | 10)
                            && i == boot.app_count
                            && running
                            && !recovering
                            && !stopping =>
                    {
                        refusal.clear();
                        support::put(496, 0);
                        show = None;
                        restart = sent & !app_exit::ANYWAY == 10;
                        (anyway, left) = (sent & app_exit::ANYWAY != 0, 0);
                        stopping = true;
                        told = false;
                        stop_from = tick();
                        starts.stop();
                        // In an installer start Files is not the first app, and nothing is unsaved.
                        checked = installer.map(|_| true);
                        (asked, declined, answered) = (0, None, None);
                    }
                    _ => rejected += 1,
                }
                continue;
            }
            // Old readiness cannot prefill the replacement mask while waiting
            // for app pause or rebind acknowledgements.
            if recovering && !recovery.as_ref().is_some_and(Recovery::awaiting_ready) {
                rejected += 1;
                continue;
            }
            let Some(bit) =
                ready_bit_with_apps(boot.group(), index, m.tag(), m.payload(), boot.app_count)
            else {
                rejected += 1;
                continue;
            };
            mask |= bit;
        }
        if let (Some(installer), Some(disk)) = (installer, &consent.asked) {
            match native::grant_install(installer, disk.as_bytes()) {
                // The kernel still asks the disk.
                Err(e) if e.is_again() => {}
                // -17: the right was given before. Any other error: nobody has it.
                result => consent.answered(matches!(
                    result,
                    Ok(_) | Err(nieuw_os_sdk_runtime::Error::Kernel(-17))
                )),
            }
        }
        // An installer that ended before it had the right wrote nothing and never will.
        let refuse = installer.is_some_and(|installer| {
            consent.refuse(boot.generation, || {
                !matches!(native::status(installer), Ok(ProcessStatus::Running))
            })
        });
        if refuse {
            let answer = install::Message::Refused.encode();
            let answer = Outgoing::new(install::TAG, &answer).unwrap_or_else(|_| fail(5));
            if native::send(boot.comp, &answer).is_ok() {
                consent.heard(boot.generation);
            }
        }
        for i in 0..boot.app_count {
            if gone & 1 << i == 0 && ended(&boot, i).is_some() {
                gone |= 1 << i;
                // Before anything of a new process of this app is read.
                #[cfg(feature = "document-apps")]
                if let Some(app) = documents.as_ref().and_then(|d| d.app(i)) {
                    questions.app_ended(app, tick());
                }
            }
        }
        // Ending a right can take as long as an app gets to stop. An exit seen in
        // time stays in time.
        let seen = tick();
        #[cfg(feature = "test-document-close")]
        let before = tick();
        // Also for an app that never reported ready. A display replacement waits for
        // no other service (recovery contract), so the right ends after it.
        #[cfg(feature = "document-apps")]
        if let Some(documents) = documents.as_mut().filter(|_| !recovering) {
            let now = Storage::read(support::word);
            if now != storage {
                storage = now;
                if let Some((peer, send, receive)) = now.there {
                    let link = link::Link {
                        send,
                        receive,
                        peer,
                        tag: volume_core::wire::TAG,
                        ticks: EXCHANGE_TICKS,
                    };
                    documents.rebind(store(link, now.epoch()));
                }
            }
            // The first link can already have handles while the volume is
            // mounting. Even an early app exit must not start an exchange yet.
            if now.there.is_some() {
                documents.end_rights(gone, seen);
            }
            if running && !stopping {
                // One that does not fit goes again after the next tick.
                documents.pass_on(gone, |place, bytes| {
                    let sent = send_once(boot.apps[place], bytes);
                    if sent
                        && volume_core::notice::Notice::decode(bytes)
                            .is_some_and(|notice| !notice.again)
                    {
                        show = Some(place as u8);
                    }
                    sent
                });
                questions.poll(seen);
                questions.pass_on(|to, bytes| match to {
                    Asked::Files => gone & 1 != 0 || send_once(boot.apps[0], bytes),
                    Asked::Display => send_once(boot.comp, bytes),
                    Asked::App(app) => (0..boot.app_count)
                        .find(|i| documents.app(*i) == Some(app))
                        .is_none_or(|i| gone & (1 << i) != 0 || send_once(boot.apps[i], bytes)),
                });
            }
        }
        #[cfg(feature = "test-document-close")]
        if let Some(documents) = documents
            .as_mut()
            .filter(|documents| documents.ended() != 0 && support::word(728) == 0)
        {
            // For the kernel's report: the ended rights, how closing went and
            // how long both exchanges took. In between the kernel reads how many
            // saves were dropped, because closing drops them too.
            let ending = tick() - before;
            support::put(720, u64::from(documents.ended()));
            while support::word(744) == 0 {
                let _ = native::yield_now();
            }
            let before = tick();
            let closed = documents.close();
            support::put(736, ending + tick() - before);
            support::put(728, if closed { 1 } else { 2 });
        }
        // Apps that are not ready yet will find [2] in their queues.
        let group = boot.ready_mask() & !u16::from(boot.app_mask());
        if !running && !recovering && mask & group == group {
            for app in &boot.apps[..boot.app_count] {
                let _ = send_once(*app, &[2]);
            }
            running = true;
            support::put(440, 1);
        }
        // Restoring project keys needs the volume. Starting the desktop does not.
        #[cfg(feature = "project-keys")]
        if running && !recovering && !stopping && projects.is_none() {
            #[cfg(feature = "document-apps")]
            let ready = storage.there.is_some();
            #[cfg(not(feature = "document-apps"))]
            let ready = true;
            if ready {
                projects = Some(projects::Projects::start());
            }
        } else if let Some(projects) = projects.as_mut().filter(|_| !stopping && !recovering) {
            projects.poll(tick());
        }
        // Waiting for Files is itself a stop notification; a full queue retries next pass.
        if stopping {
            refusal.send(|bytes| send_once(boot.comp, bytes));
        }
        if !stopping && recovery.as_ref().map_or(running, Recovery::awaiting_ready) {
            match native::status(boot.process).unwrap_or_else(|_| fail(9)) {
                ProcessStatus::Running if recovering => {}
                ProcessStatus::Running => {
                    // A full queue must not lose the notice. Retry only the
                    // notification, once per pass, for this compositor.
                    // The display must know of a refusal before the app that asks.
                    if refusal.send(|bytes| send_once(boot.comp, bytes)) {
                        show.take_if(|app| send_once(boot.comp, &[SHOW_APP, *app]));
                        // A display that is not ready yet would ask init too early.
                        answered.take_if(|op| {
                            !recovering && send_once(boot.comp, &[STOP_ANSWERED, *op])
                        });
                    }
                    sizes.send(|bytes| send_once(boot.comp, bytes));
                    // The new process draws only after the compositor knows it: both write
                    // to the same queue, so the answer comes first.
                    starts.send(|bytes| {
                        send_once(boot.comp, bytes) && {
                            starts::go(bytes, |slot| send_once(boot.apps[slot], &[2]));
                            true
                        }
                    });
                    if local.is_some() {
                        jobs.advertise(boot.generation, tick(), |bytes| {
                            send_once(boot.comp, bytes)
                        });
                    }
                }
                ProcessStatus::Faulted(_) | ProcessStatus::Exited(_) => {
                    // Init observes the loss even if the kernel's next sample
                    // sees a replacement. A normal stop never enters recovery.
                    refusal.clear();
                    show = None;
                    sizes.clear();
                    #[cfg(feature = "document-apps")]
                    questions.display_replaced(tick());
                    // The answer is void, but a started process still waits for its go.
                    starts.send(|bytes| {
                        starts::go(bytes, |slot| send_once(boot.apps[slot], &[2]));
                        true
                    });
                    if jobs.retire_compositor() {
                        support::put(584, 1);
                        local = None;
                    }
                    // App-owned reply endpoints survive peer death. Retire
                    // their exact old presentation leaves before waiting for
                    // app control: an in-flight RPC must return to its owner.
                    native::retire_service_group_presentation(boot.launch, boot.process)
                        .unwrap_or_else(|_| fail(17));
                    // A new group that ends before it is ready is one more failure of the
                    // display. The kernel counts them.
                    again = recovering;
                    recovering = true;
                    recovery = Some(
                        Recovery::begin_with_apps(boot.group(), boot.app_count)
                            .unwrap_or_else(|_| fail(18)),
                    );
                    mask = u16::from(boot.app_mask());
                    bonds.fault();
                    start = tick();
                }
                ProcessStatus::Killed => fail(10),
            }
        }
        // One message per app and pass. A full queue is tried again on the next one.
        let ready = recovery
            .as_ref()
            .map_or(running, Recovery::awaiting_rebind_ack)
            && matches!(native::status(boot.process), Ok(ProcessStatus::Running));
        for (i, app) in boot.apps.into_iter().enumerate().take(boot.app_count) {
            if gone & 1 << i == 0 && bonds.due(i, ready).is_some_and(|op| send_once(app, &[op])) {
                bonds.sent(i);
            }
        }
        // A step ends when no living app in one of these states is left, or in time.
        let all = boot.app_mask();
        let late = |start: u64| tick().saturating_sub(start) > ANSWER_TICKS;
        let settled = move |open: &[Bond], start: u64| {
            if late(start) {
                all
            } else {
                all & !(bonds.mask(open) & !gone)
            }
        };
        // The answers in the registry are read before the installation, but an app that
        // keeps the registry full does not hold it up. The kernel counts and delays the
        // attempts (recovery contract, rule 7). Past the limit init ends, and the
        // machine restarts.
        let paused = if recovery.is_some() {
            settled(&[Bond::Stale, Bond::Pausing], start)
        } else {
            0
        };
        let replaced = recovery
            .as_ref()
            .is_some_and(|state| (registry_empty || late(start)) && state.can_restart(paused))
            .then(|| native::restart_service_group(boot.launch, boot.process));
        if let Some(process) = match replaced {
            Some(Ok(process)) => Some(process),
            Some(Err(error)) if !error.is_again() => fail(11),
            _ => None,
        } {
            let updated = read();
            if updated.process != process
                || updated.generation <= boot.generation
                || updated.app_count != boot.app_count
                || updated.pids[..boot.app_count] != boot.pids[..boot.app_count]
                || updated.pids[boot.app_count..boot.app_count + 3]
                    .iter()
                    .any(|p| boot.pids[boot.app_count..boot.app_count + 3].contains(p))
                || updated.surface_epoch == boot.surface_epoch
                || updated.input_epoch == boot.input_epoch
                || updated.observe != boot.observe
            {
                fail(12);
            }
            recovery
                .as_mut()
                .unwrap_or_else(|| fail(18))
                .installed(updated.group(), paused)
                .unwrap_or_else(|_| fail(18));
            boot = updated;
            // A request that the old display left behind gets no answer from the new one.
            sizes.clear();
            opened = cfg!(feature = "sign-in");
            #[cfg(feature = "sign-in")]
            sign_in.screen_replaced();
            starts.clear();
            start = tick();
            if !again {
                waiting = start;
            }
            // Reconcile all ends, including exits after the kernel snapshot.
            reported = 0;
            mask = u16::from(boot.app_mask());
            restarts = restarts.checked_add(1).unwrap_or_else(|| fail(14));
        }
        if let Some(state) = recovery.as_mut() {
            if state.rebind_sent(boot.group(), mask, 0).is_ok() {
                start = tick();
            } else if state.complete(settled(&[Bond::Paused, Bond::Asked], start)) {
                recovering = false;
                recovery = None;
            }
        }
        if restarts != 0 && !recovering {
            // An app that answers later than the limit counts from then on.
            support::put(432, u64::from(bonds.mask(&[Bond::Bound])));
            support::put(480, restarts);
        }
        if recovery.as_ref().map_or(!running, Recovery::awaiting_ready) {
            // At the first start there is no session to bring back.
            if !running && !matches!(native::status(boot.process), Ok(ProcessStatus::Running)) {
                fail(22);
            }
            // A group that does not report ready is a failure of the step itself.
            if tick().saturating_sub(waiting) > READY_TICKS {
                fail(15);
            }
        }
        // Past the limit the session stays offline or saves nothing, with everything
        // else working.
        for service in &mut services {
            let Some(old) = service.filter(|old| {
                !stopping && !matches!(native::status(*old), Ok(ProcessStatus::Running))
            }) else {
                continue;
            };
            match native::restart_service(boot.launch, old) {
                Ok(process) => *service = Some(process),
                Err(error) if error.is_again() => {}
                Err(_) => *service = None,
            }
        }
        if let Some(slot) = starts.due().filter(|_| running && !recovering && !stopping) {
            let bit = 1 << slot;
            // The right of the old process on its document ends before a new one starts.
            #[cfg(feature = "document-apps")]
            let free = documents.as_ref().is_none_or(|d| d.is_free(bit));
            #[cfg(not(feature = "document-apps"))]
            let free = true;
            let may = Starts::may_start(slot, free, reported);
            match may.then(|| start_app(&mut boot, slot)).flatten() {
                None => starts.wait(slot, tick()),
                Some(false) => starts.finish(slot, None),
                Some(true) => {
                    starts.finish(slot, Some(tick()));
                    gone &= !bit;
                    reported &= !bit;
                    bonds.started(slot);
                    sizes.started(slot);
                    #[cfg(feature = "document-apps")]
                    if let Some(documents) = &mut documents {
                        documents.started(bit, tick());
                    }
                }
            }
        }
        if running && !recovering && !stopping {
            for i in 0..boot.app_count {
                if !starts.tells_end(i, gone, reported) {
                    continue;
                }
                let kind = ended(&boot, i).unwrap_or_else(|| fail(19));
                // A full queue or a dead compositor: the notice stays owed and
                // goes again on a later pass, or to the replacement.
                if send_once(boot.comp, &[APP_ENDED, i as u8, kind]) {
                    reported |= 1 << i;
                }
            }
        }
        if stopping {
            #[cfg(feature = "document-apps")]
            let first = documents.as_ref().map_or(0, Documents::apps);
            #[cfg(not(feature = "document-apps"))]
            let first = 0;
            let elapsed = seen.saturating_sub(asked_at);
            let mut action =
                app_exit::next_stop(gone | left, asked, checked, boot.app_count, first, elapsed);
            let ask = match action {
                Stop::Check => Some(0),
                Stop::Ask(i) => Some(i),
                _ => None,
            };
            if let Some(i) = ask {
                let check = action == Stop::Check;
                let request = if check {
                    app_exit::stop_check
                } else {
                    app_exit::stop_request
                };
                let mut sent = 0;
                if retry_send(|| {
                    sent = tick();
                    let m = Outgoing::new(CONTROL, &request(sent)).unwrap_or_else(|_| fail(5));
                    native::send(boot.apps[i], &m)
                }) {
                    if check {
                        checked = Some(false);
                    } else {
                        asked |= 1 << i;
                    }
                    asked_at = sent;
                } else if ended(&boot, i).is_none() {
                    action = Stop::Refuse;
                }
            }
            let late = app_exit::next_app(gone | left, checked, boot.app_count, first);
            match action {
                // The kernel ends this app when the session is over.
                Stop::Refuse if anyway => {
                    left |= late.map_or(0, |i| 1 << i);
                    asked_at = tick();
                }
                Stop::Refuse => {
                    stopping = false;
                    restart = false;
                    // The kernel names the app that did not close.
                    support::put(496, late.map_or(1, |i| 2 + i as u64));
                    refusal.timed_out();
                }
                Stop::Check | Stop::Ask(_) | Stop::Wait => {}
                Stop::Done => {
                    // Preserve the requested restart through the app-stop sequence.
                    support::put(544, u64::from(restart));
                    let sent = try_send(boot.comp, &[5]);
                    if !app_exit::compositor_stop_complete(sent, || native::status(boot.process))
                        .unwrap_or_else(|_| fail(9))
                    {
                        fail(6)
                    }
                    #[cfg(feature = "document-apps")]
                    if let Some(documents) = documents.as_mut().filter(|_| storage.there.is_some())
                    {
                        documents.close();
                    }
                    lock_before_exit();
                    support::put(504, 1);
                    native::exit(0);
                }
            }
        }
        for (at, v) in [
            (400, u64::from(mask)),
            (408, restarts),
            (416, rejected),
            (424, u64::from(recovering)),
        ] {
            support::put(at, v);
        }
        let quiescent = InitState {
            registry_empty,
            received: received_this_pass,
            running,
            // No app holds the supervisor awake.
            ready_mask: mask | u16::from(boot.app_mask()),
            recovering,
            recovery_pending: recovery.is_some(),
            stopping,
        }
        .quiescent_with_apps(boot.app_count)
            && starts.due().is_none();
        #[cfg(feature = "document-apps")]
        let quiescent = quiescent && !questions.is_busy();
        #[cfg(feature = "sign-in")]
        let (busy, from) = (
            sign_in.is_busy(),
            [boot.registry, sign_in::SignIn::messages()],
        );
        #[cfg(not(feature = "sign-in"))]
        let (busy, from) = (false, [boot.registry]);
        let resting = quiet.follow(quiescent && !busy, tick());
        // A message wakes init at once; the end of a process shows at the next look.
        let ticks = if resting { REST_TICKS } else { 1 };
        idle.rest(quiescent, &from, ticks, &mut NativeIdle)
            .unwrap_or_else(|_| fail(16));
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}

//! The links of the sign-in service with the screen, init and the settings service,
//! and its restart. The orders of the runner and the reports to it are TEST only.
//!
//! AUTH gets entropy, three receive handles of its own and one send handle to each of
//! the three. It never holds the right to open a session: only init does, and the
//! kernel compares the lock epoch of the sign-in in the same step.
//!
//! Every process here can close its own handles or fill its table. The function that
//! notices it returns an error: the service then stays away and nobody signs in.
use super::*;

/// AUTH words (`auth.rs`). The place words are number, process and send handle.
const ENTROPY: u64 = 48;
/// The start as the loader handed it over: 1 is ordinary, 2 is the trial of an update,
/// also after its confirmation, 3 a recovery copy because no installed copy verifies,
/// and 4 the recovery environment. AUTH only uses it to refuse first use before it shows a
/// recovery key; the TPM decides.
const BRANCH: u64 = 56;
const FROM_SCREEN: u64 = 64;
const SCREEN: u64 = 72;
const FROM_INIT: u64 = 96;
const TO_INIT: u64 = 104;
const INIT_PID: u64 = 112;
const FROM_STORE: u64 = 120;
const TO_STORE: u64 = 128;
const STORE_PID: u64 = 136;
const AUTH_LINK: u64 = 144;
/// 1 when the enrolled key is of RSA-2048. Only for the advice at a new password.
const OLDER_CHIP: u64 = 152;
/// Compositor words: the place of AUTH. It answers on the endpoint for all services.
const COMP_AUTH: u64 = 896;
/// Init words: the place of AUTH, the receive handle for its requests, the right to
/// open sessions and the lock epoch.
const INIT_AUTH: u64 = 776;
const INIT_RECEIVE: u64 = 800;
const INIT_ISSUE: u64 = 808;
const INIT_EPOCH: u64 = 816;
/// Settings words: receive, send, AUTH and the number of the link, which comes last.
const STORE_RECEIVE: u64 = 88;
const STORE_SEND: u64 = 96;
const STORE_AUTH: u64 = 104;
const STORE_LINK: u64 = 112;

/// AUTH says that it read the accounts and that the TPM answers it: 1 with an account, 2
/// without one. A new AUTH starts at 0.
const AUTH_WORKS: u64 = 984;
/// The page of the screen, and whether everything of it is drawn.
const PAGE: u64 = 520;
const DRAWN: u64 = 528;
/// `shell::Page::Desktop`.
const DESKTOP: u64 = 4;
// The kernel writes the start records of the apps, 64 bytes each from 160, below them.
const _: () = assert!(160 + 64 * super::APP_COUNT as u64 <= PAGE);
/// For an update on trial. First: people can sign in. The accounts are read again at each
/// sign-in, nothing starts the settings service again, and this screen drew a whole page.
/// Second: somebody signed in and the desktop was drawn. A computer without an account
/// cannot make one in this start, so there the first alone counts; not when the volume
/// says that damage may hide the last change, because that can be the account.
pub(super) fn trial(s: &State) -> [bool; 2] {
    let link = linked();
    let screen = s.processes[COMP].pid;
    let drawn = alive(s, COMP) && word(s, COMP, DRAWN) == 1;
    #[cfg(feature = "test-window-session-sign-in")]
    let drawn = drawn && !link.blank;
    if drawn {
        link.drew = screen;
    }
    // A later page or a notice does not undo what the person saw.
    link.arrived = signed_in(s) && (link.arrived || drawn && word(s, COMP, PAGE) == DESKTOP);
    // An ended process has no words to read.
    let read = |slot, at| if alive(s, slot) { word(s, slot, at) } else { 0 };
    let auth = read(AUTH_SLOT, AUTH_WORKS);
    let works =
        alive(s, settings::SLOT) && alive(s, COMP) && matches!(auth, 1 | 2) && link.drew == screen;
    // For the whole start: a later volume process can find that a save hid the damage.
    link.damaged |= read(VOLUME, 224) >> 41 & 1 != 0;
    [works, link.arrived || auth == 2 && !link.damaged]
}

struct Link {
    /// `SEND | TRANSFER` of init on the endpoint for requests of AUTH.
    init: u64,
    /// The same of the compositor on its endpoint for service messages.
    comp: u64,
    /// The same of AUTH on its endpoint for the screen, for a new compositor.
    screen: u64,
    /// Process and handle of each end that another process than AUTH holds. A new AUTH
    /// closes them, and the settings service then loses the unread requests of the old one.
    held: [(u64, u64); 4],
    /// The handle of AUTH to the compositor.
    to_screen: u64,
    #[cfg(feature = "test-window-session-sign-in")]
    /// The object of the endpoint on which the compositor gets the answers.
    answers: usize,
    /// The lock epoch in which the last session was opened.
    opened: u64,
    /// That session was not locked or retired since.
    active: bool,
    /// Init asked for a LOCK that is not complete.
    lock_waits: bool,
    /// The process that drew a whole page.
    drew: u64,
    /// The desktop was drawn in this session.
    arrived: bool,
    /// The volume said in this start that damage may hide the last change.
    damaged: bool,
    #[cfg(feature = "test-window-session-sign-in")]
    /// The runner asked for a screen that never reports a page.
    blank: bool,
    #[cfg(feature = "test-window-session-sign-in")]
    /// The calls that asked to open a session.
    openings: u64,
    #[cfg(feature = "test-window-session-sign-in")]
    /// The last printed page of the screen.
    page: u64,
    #[cfg(feature = "test-window-session-sign-in")]
    /// The last printed report of AUTH.
    report: [u64; 7],
    #[cfg(feature = "test-window-session-sign-in")]
    /// The most stack that AUTH used, in bytes.
    stack: u64,
    #[cfg(feature = "test-window-session-sign-in")]
    /// The marks for calls of AUTH, and for those of others on an endpoint of it.
    marks: [u64; 2],
}
static mut LINK: Link = Link {
    init: 0,
    comp: 0,
    screen: 0,
    held: [(0, 0); 4],
    to_screen: 0,
    #[cfg(feature = "test-window-session-sign-in")]
    answers: usize::MAX,
    opened: 0,
    active: false,
    lock_waits: false,
    drew: 0,
    arrived: false,
    damaged: false,
    #[cfg(feature = "test-window-session-sign-in")]
    blank: false,
    #[cfg(feature = "test-window-session-sign-in")]
    openings: 0,
    #[cfg(feature = "test-window-session-sign-in")]
    page: u64::MAX,
    #[cfg(feature = "test-window-session-sign-in")]
    report: [0; 7],
    #[cfg(feature = "test-window-session-sign-in")]
    stack: 0,
    #[cfg(feature = "test-window-session-sign-in")]
    marks: [0; 2],
};
fn linked() -> &'static mut Link {
    // SAFETY: KERNEL held, IF=0, nonreentrant manifest, restart and syscall paths; no
    // borrow survives scheduling.
    unsafe { &mut *ptr::addr_of_mut!(LINK) }
}
fn alive(s: &State, slot: usize) -> bool {
    s.processes[slot].status != Status::Dead
}

/// Once per boot, after the first display group and before the service table. A refusal
/// stops the start: no process has run yet, so only this profile itself can cause one, such
/// as a process past its six endpoints. The table holds six for every process.
pub(super) fn manifest(s: &mut State) {
    let init = s.processes[INIT].pid;
    let e = m4::engine();
    let root = e.create_endpoint(init).unwrap();
    let receive = e.derive(init, root, RECV).unwrap();
    linked().init = e
        .derive(init, root, SEND | capability_core::TRANSFER)
        .unwrap();
    e.close(init, root).unwrap();
    let issue = e.create_session_issue(init).unwrap();
    super::super::session::set_issuer(INIT, init);
    super::preferences::issuer(init, issue);
    put(s, INIT, INIT_RECEIVE, receive);
    put(s, INIT, INIT_ISSUE, issue);
    epoch(s);
    connect(s, 1).unwrap();
}

/// For init, to refuse an old sign-in early. The decision is that of [`current`].
pub(in crate::m2::m3) fn epoch(s: &State) {
    super::preferences::epoch(s);
    if alive(s, INIT) {
        put(s, INIT, INIT_EPOCH, s.auth.epoch());
    }
}

/// TEST: what the runner asks for through the memory of the guest. The mark is how it finds
/// the number: 1 ends AUTH, 2 raises the lock epoch as a lock does; with 256 * op added:
/// not now, but while AUTH handles that request. 3 ends AUTH and 4 ends the settings
/// service while a request `op` of AUTH to the store has no answer; `op` has 256 more for the
/// last part of a write. 5 ends the screen. The others stop the whole machine at once, for a
/// power cut at that place: 6 as 3, 7 when `op` is the last operation that the TPM did for
/// AUTH, 8 as 6 when the answer of the store is there and AUTH has not read it. 9: from now
/// on the kernel does not see that the screen drew a page. 10: four calls of ASK_RECOVERY,
/// see `recovery_request::probe`. 11 stops the machine as 6 does, while the disk has the write of a
/// request for a recovery start. 13 ends the reader of the screen. 14: the next reader of
/// the screen starts without the right to read it. 12: it sees
/// a drawn page again, after 9. 15: how often `text` is in the writable pages of each process.
#[cfg(feature = "test-window-session-sign-in")]
#[repr(C)]
struct Order {
    mark: [u8; 24],
    number: u64,
    text: [u8; 16],
}
#[cfg(feature = "test-window-session-sign-in")]
static mut ORDER: Order = Order {
    mark: *b"TEST:SIGN_IN:ORDER:HERE:",
    number: 0,
    text: [0; 16],
};
#[cfg(feature = "test-window-session-sign-in")]
fn find_text(s: &State) {
    // SAFETY: KERNEL held, IF=0. Volatile, because only the runner writes it.
    let text = unsafe { ptr::addr_of!(ORDER.text).read_volatile() };
    for (slot, process) in s.processes.iter().enumerate() {
        if process.status == Status::Dead {
            continue;
        }
        let mut count = 0;
        // A text over the edge of two pages does not count; the runner also reads all memory.
        // `PAGE` of this file is a place in the state words, not the size of a page.
        for page in process.mappings().iter().filter(|page| page.writable) {
            paging::physical(page.pa, |bytes| {
                // SAFETY: One whole page of this process, which does not run now.
                let bytes =
                    unsafe { core::slice::from_raw_parts(bytes, kernel_core::PAGE as usize) };
                count += bytes.windows(text.len()).filter(|at| **at == text).count() as u64;
            });
        }
        super::print_number(b"WINDOW:TEXT:SLOT:", slot as u64);
        super::print_number(b"WINDOW:TEXT:COUNT:", count);
    }
    serial::write(b"WINDOW:TEXT:END\n");
}
#[cfg(feature = "test-window-session-sign-in")]
fn obey(s: &mut State) {
    // SAFETY: KERNEL held, IF=0. Volatile, because only the runner writes the number.
    let (mark, order) = unsafe {
        let order = ptr::addr_of_mut!(ORDER);
        (
            ptr::addr_of!((*order).mark).read_volatile(),
            ptr::addr_of_mut!((*order).number),
        )
    };
    // SAFETY: as above.
    let number = unsafe { order.read_volatile() };
    // The highest bit: only in the middle of the derivation of a key.
    if number >> 63 != 0 && !super::super::derivation::watch::halfway() {
        return;
    }
    let number = number & !(1 << 63);
    // Requests with the last operation, and the answers, of the screen or of the store.
    let [asked, last, answered] = match number & 255 {
        3 | 4 | 6 | 8 => [528, 536, 496],
        // Nobody writes the third: the operation stays the last one until the next.
        7 => [544, 552, 560],
        _ => [512, 520, 480],
    }
    .map(|at| word(s, AUTH_SLOT, at));
    let (op, busy) = (number >> 8, asked != answered);
    if number == 11 && !super::super::m5::recovery_request::writes() {
        return;
    }
    if mark[0] != b'T'
        || !matches!(number & 255, 1..=15)
        || !alive(s, AUTH_SLOT)
        || op != 0 && !(busy && op == last)
        || number == 13 && !alive(s, ASSIST_SLOT)
        || number & 255 == 8
            && m4::engine().endpoint_queue_ready(
                s.processes[AUTH_SLOT].pid,
                word(s, AUTH_SLOT, FROM_STORE),
                RECV,
            ) != Ok(true)
    {
        return;
    }
    // SAFETY: as above.
    unsafe { order.write_volatile(0) };
    if number & 255 == 2 {
        s.auth.lock();
        epoch(s);
        return serial::write(b"WINDOW:SIGN_IN:EPOCH_RAISED\n");
    }
    if number & 255 == 15 {
        return find_text(s);
    }
    if number & 255 == 9 {
        linked().drew = 0;
        linked().blank = true;
        return serial::write(b"WINDOW:SIGN_IN:NO_PAGE\n");
    }
    if number & 255 == 14 {
        super::reader::without_right();
        return serial::write(b"WINDOW:SIGN_IN:READER_WITHOUT_RIGHT\n");
    }
    if number & 255 == 12 {
        linked().blank = false;
        return serial::write(b"WINDOW:SIGN_IN:LATE_PAGE\n");
    }
    if number & 255 == 10 {
        return super::super::m5::recovery_request::probe(s, COMP, AUTH_SLOT);
    }
    if matches!(number & 255, 6..=8 | 11) {
        serial::write(b"WINDOW:SIGN_IN:CUT\n");
        loop {
            // SAFETY: IF=0 for good: no process and no device handler runs any more.
            unsafe { asm!("cli", "hlt", options(nomem, nostack)) };
        }
    }
    let (slot, line) = match number & 255 {
        4 => (settings::SLOT, b"WINDOW:SIGN_IN:STORE_ENDED\n".as_slice()),
        5 => (COMP, b"WINDOW:SIGN_IN:SCREEN_ENDED\n".as_slice()),
        13 => (ASSIST_SLOT, b"WINDOW:SIGN_IN:READER_FAULTS\n".as_slice()),
        _ => (AUTH_SLOT, b"WINDOW:SIGN_IN:AUTH_ENDED\n".as_slice()),
    };
    serial::write(line);
    // An unmapped address, so it ends as after a fault of its own.
    s.processes[slot].context[17] = 0;
}

/// TEST: a message of AUTH or to it went through the kernel, or was refused. The mark must
/// go with the copies of that message; see [`poll`].
#[cfg(feature = "test-window-session-sign-in")]
pub(in crate::m2::m3) fn passed(s: &State, slot: usize, handle: u64) {
    let pid = s.processes[slot].pid;
    if slot == AUTH_SLOT
        || linked().held.contains(&(pid, handle))
        || slot == COMP && m4::engine().endpoint_object(pid, handle) == Ok(linked().answers)
    {
        super::super::system::mark_stack(2);
        let other = usize::from(slot != AUTH_SLOT);
        let marks = &mut linked().marks[other];
        *marks += 1;
        // The runner needs to know that there were marks, not each of them.
        if marks.is_power_of_two() {
            let label = [
                b"WINDOW:SIGN_IN:MARKS_FROM_AUTH:".as_slice(),
                b"WINDOW:SIGN_IN:MARKS_OF_OTHERS:",
            ];
            super::print_number(label[other], *marks);
        }
    }
}

/// TEST: the page numbers of `shell::Page`, for the runner, and what AUTH says of itself:
/// counts and status codes, nothing of a message.
#[cfg(feature = "test-window-session-sign-in")]
pub(super) fn poll(s: &mut State) {
    // 1: at the end of a process, 2: after a message of AUTH or to it.
    let left = super::super::system::mark_left();
    if left != 0 {
        super::print_number(b"WINDOW:SIGN_IN:STACK_KEPT:", left);
    }
    if alive(s, AUTH_SLOT) {
        super::super::derivation::watch::poll(s.ticks);
        obey(s);
        let now = [40, 480, 488, 496, 504, 512, 520].map(|at| word(s, AUTH_SLOT, at));
        let last = core::mem::replace(&mut linked().report, now);
        for (index, label) in [
            b"WINDOW:SIGN_IN:AUTH_RUNS:".as_slice(),
            b"WINDOW:SIGN_IN:REPLIES:",
            b"WINDOW:SIGN_IN:REPLY_STATUS:",
            b"WINDOW:SIGN_IN:STORE_ANSWERS:",
            b"WINDOW:SIGN_IN:STORE_STATUS:",
            b"WINDOW:SIGN_IN:REQUESTS:",
            b"WINDOW:SIGN_IN:REQUEST:",
        ]
        .into_iter()
        .enumerate()
        {
            // Every reply has its status, also when it is that of the one before.
            if now[index] != last[index] || index == 2 && now[1] != last[1] {
                super::print_number(label, now[index]);
            }
        }
        if now != last {
            // A new process starts with a stack of zeros.
            let untouched = (STACK..STACK_END)
                .step_by(8)
                .take_while(|va| read_word(s.processes[AUTH_SLOT].physical(*va)) == 0)
                .count() as u64;
            let used = STACK_END - STACK - untouched * 8;
            if used > linked().stack {
                linked().stack = used;
                super::print_number(b"WINDOW:SIGN_IN:STACK:", used);
            }
        }
    }
    if alive(s, COMP) && word(s, COMP, 528) == 1 {
        let page = word(s, COMP, 520);
        if page != linked().page {
            linked().page = page;
            super::print_number(b"WINDOW:SIGN_IN:PAGE:", page);
        }
    }
}

/// TEST: a lock exactly between the check of init and its call, at the second opening of
/// each boot. The sign-in that began before it must then be refused.
#[cfg(feature = "test-window-session-sign-in")]
pub(in crate::m2::m3) fn lock_in_call(s: &mut State) {
    linked().openings += 1;
    if linked().openings == 2 {
        s.auth.lock();
        epoch(s);
        serial::write(b"WINDOW:SIGN_IN:LOCK_IN_CALL\n");
    }
}

/// Whether a sign-in that began in `epoch` can still open its session.
pub(in crate::m2::m3) fn current(s: &State, epoch: u64) -> bool {
    epoch != 0 && epoch == s.auth.epoch()
}
/// [`current`] for the call that opens a session, with a line for the runner. The desktop
/// alone does not show this refusal: AUTH also drops a sign-in from before a lock.
pub(in crate::m2::m3) fn may_open(s: &State, epoch: u64) -> bool {
    // A new password is the only thing that a recovery environment gives.
    let current = current(s, epoch) && !super::RECOVERY;
    if !current && cfg!(feature = "test-window-session-sign-in") {
        serial::write(b"WINDOW:SIGN_IN:LATE_SESSION_REFUSED\n");
    }
    current
}
pub(in crate::m2::m3) fn opened(s: &State) {
    (linked().opened, linked().active) = (s.auth.epoch(), true);
}
/// The session was locked or retired. `opened` stays: a new AUTH still needs a LOCK.
pub(in crate::m2::m3) fn closed() {
    linked().active = false;
}
/// Init called LOCK with this answer; -8 means that it has to ask again.
pub(in crate::m2::m3) fn lock_asked(code: i64) {
    if matches!(code, 0 | -8) {
        linked().lock_waits = code != 0;
        if code == 0 && cfg!(feature = "test-window-session-sign-in") {
            serial::write(b"WINDOW:SIGN_IN:LOCKED\n");
        }
    }
}
/// For the start of an app, in the same KERNEL hold as that start.
pub(in crate::m2::m3) fn signed_in(s: &State) -> bool {
    let link = linked();
    kernel_core::keylock::signed_in(kernel_core::keylock::Session {
        opened: link.opened,
        epoch: s.auth.epoch(),
        active: link.active,
        lock_waits: link.lock_waits,
        service: alive(s, AUTH_SLOT),
    })
}

/// A new AUTH takes the session for locked, so a LOCK comes first.
pub(super) fn ready(s: &State) -> Result<(), i64> {
    if current(s, linked().opened) {
        return Err(-9);
    }
    // The memory in which the last one worked with a password is not wiped yet.
    if !super::derivation::clean() {
        return Err(-8);
    }
    Ok(())
}

/// An endpoint of `owner`: its receive handle and its right to pass on send handles.
pub(super) fn ingress(e: &mut Engine, owner: u64) -> Result<(u64, u64), Error> {
    let root = e.create_endpoint(owner)?;
    let receive = e.derive(owner, root, RECV)?;
    let grant = e.derive(owner, root, SEND | capability_core::TRANSFER)?;
    e.close(owner, root)?;
    Ok((receive, grant))
}

/// Everything of the fresh process in `AUTH_SLOT`; the rest of an error is undone by the
/// end of that process, and by the next start.
pub(super) fn start(s: &mut State, number: u64) -> Result<(), i64> {
    // A restart binds no role by itself. Without this the new AUTH may read no epoch and
    // use no TPM, so it ends at once. The end of the old one already took its roles back.
    let auth = s.processes[AUTH_SLOT].pid;
    // `true` would mean that an unlock of the old one is still half done.
    require(!s.auth.launched(AUTH_SLOT, auth), b"SIGN_IN_LAUNCH");
    super::super::tpm_fixture::auth::launched(auth);
    connect(s, number).map_err(|error| error.code())
}
fn connect(s: &State, number: u64) -> Result<(), Error> {
    let [auth, init, comp, store] =
        [AUTH_SLOT, INIT, COMP, settings::SLOT].map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    for (pid, handle) in core::mem::replace(&mut linked().held, [(0, 0); 4]) {
        if handle != 0 {
            // Refused when that process ended or closed it.
            let _ = e.close(pid, handle);
        }
    }
    (linked().to_screen, linked().screen) = (0, 0);
    let entropy = e.create_entropy(auth)?;
    let (from_screen, grant) = ingress(e, auth)?;
    linked().screen = grant;

    let (from_init, answer) = ingress(e, auth)?;
    let to_auth = e.bootstrap_delegate(auth, answer, init, SEND)?;
    e.close(auth, answer)?;
    linked().held[0] = (init, to_auth);
    let to_init = e.bootstrap_delegate(init, linked().init, auth, SEND)?;
    for (at, value) in [
        (ENTROPY, entropy),
        (
            BRANCH,
            match super::RECOVERY {
                true => 4,
                false if super::super::tpm_fixture::trial::is_damaged() => 3,
                false => 1 + u64::from(super::super::tpm_fixture::trial::is_trial()),
            },
        ),
        (
            OLDER_CHIP,
            // RSA: SHA-256, and no mark of a P-384 key behind it.
            u64::from(
                matches!(crate::m2::endorsement(), [0, 0x0b, rest @ ..] if rest.get(32..) == Some(&[0; 16])),
            ),
        ),
        (FROM_SCREEN, from_screen),
        (FROM_INIT, from_init),
        (TO_INIT, to_init),
        (INIT_PID, init),
    ] {
        put(s, AUTH_SLOT, at, value);
    }
    place_at(s, INIT, INIT_AUTH, auth, to_auth);

    // Without the settings service the words stay 0: AUTH reports that it cannot read.
    if alive(s, settings::SLOT) {
        let (from_store, answer) = ingress(e, auth)?;
        let to_auth = e.bootstrap_delegate(auth, answer, store, SEND)?;
        e.close(auth, answer)?;
        linked().held[1] = (store, to_auth);
        let (receive, grant) = ingress(e, store)?;
        linked().held[2] = (store, receive);
        let to_store = e.bootstrap_delegate(store, grant, auth, SEND)?;
        e.close(store, grant)?;
        for (at, value) in [
            (FROM_STORE, from_store),
            (TO_STORE, to_store),
            (STORE_PID, store),
            (AUTH_LINK, number),
        ] {
            put(s, AUTH_SLOT, at, value);
        }
        for (at, value) in [
            (STORE_RECEIVE, receive),
            (STORE_SEND, to_auth),
            (STORE_AUTH, auth),
            (STORE_LINK, number),
        ] {
            put(s, settings::SLOT, at, value);
        }
        settings::least_privilege(e, store, &[receive, to_auth]);
        settings::least_privilege(e, auth, &[from_store, to_store]);
    }
    settings::least_privilege(e, auth, &[from_screen, from_init, to_init]);
    if alive(s, COMP) && linked().comp != 0 {
        connect_screen(s, auth, comp)?;
    }
    Ok(())
}

/// Lets the present AUTH and the present compositor find each other.
fn connect_screen(s: &State, auth: u64, comp: u64) -> Result<(), Error> {
    let e = m4::engine();
    let to_auth = e.bootstrap_delegate(auth, linked().screen, comp, SEND)?;
    linked().held[3] = (comp, to_auth);
    let to_screen = e.bootstrap_delegate(comp, linked().comp, auth, SEND)?;
    linked().to_screen = to_screen;
    settings::least_privilege(e, comp, &[to_auth]);
    settings::least_privilege(e, auth, &[to_screen]);
    place_at(s, COMP, COMP_AUTH, auth, to_auth);
    place_at(s, AUTH_SLOT, SCREEN, comp, to_screen);
    Ok(())
}

/// For a fresh compositor. `answers` is its endpoint for the messages of all services.
/// AUTH can close its own handles; then this compositor finds no service.
pub(super) fn link(s: &State, comp: u64, answers: u64) {
    let e = m4::engine();
    #[cfg(feature = "test-window-session-sign-in")]
    {
        linked().answers = e.endpoint_object(comp, answers).unwrap_or(usize::MAX);
    }
    let grant = e.derive(comp, answers, SEND | capability_core::TRANSFER);
    // 0 is no handle, so an AUTH that starts later finds no screen either.
    linked().comp = grant.unwrap_or(0);
    let connected = grant.and_then(|_| {
        if alive(s, AUTH_SLOT) && linked().screen != 0 {
            return connect_screen(s, s.processes[AUTH_SLOT].pid, comp);
        }
        Ok(())
    });
    if connected.is_err() {
        serial::write(b"WINDOW:SIGN_IN:NO_SCREEN\n");
    }
}

/// The object of the endpoint for the messages of all services to the compositor.
#[cfg(feature = "test-window-session-sign-in")]
pub(super) fn services() -> usize {
    linked().answers
}

/// The display group is replaced: no message goes to the one that ended.
pub(super) fn unlink(s: &State) {
    if alive(s, AUTH_SLOT) {
        let old = core::mem::take(&mut linked().to_screen);
        let _ = m4::engine().close(s.processes[AUTH_SLOT].pid, old);
        place_at(s, AUTH_SLOT, SCREEN, 0, 0);
    }
    linked().held[3] = (0, 0);
}

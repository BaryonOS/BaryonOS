//! TEST profile: the resident project service and its key state. The service
//! is the only client of the project volume domain and the only KEY1 client
//! (key domain 2), with RANDOM in the same domain. Init alone holds the Key
//! Service's management ingress and the second volume domain. The probe runs
//! in the place of Files, with a link to the service and the general links of
//! that slot: init, the compositor and the first volume domain.
//! An end of the service makes only projects unavailable
//! (WINDOW:PROJECTS:ENDED).
use super::*;

#[cfg(feature = "native-window-session-keystate")]
compile_error!("the project service and the volume service both use the first key ingress");

const WATERMARK: u64 = 0xa57c_3be1_c369_5a87;

/// Before the settings slot, which stays last.
pub(super) const SLOT: usize = SLOTS - 2;
pub(super) const ELF: &[u8] = include_bytes!(env!("NOS_PROJECT_SERVICE_ELF"));
#[cfg(not(feature = "test-window-session-projects-files"))]
pub(super) const PROBE_ELF: &[u8] = include_bytes!(env!("NOS_PROJECT_PROBE_ELF"));
const KEY_DOMAIN: u64 = 2;
/// The request epoch that the service echoes to its client.
const SERVICE_EPOCH: u64 = 1;
/// Init's report word: 1 making keys, 2 stored or restored, 3 unavailable.
const KEY_STATE: u64 = 656;

/// A receiver of the service: its slot, and its index in `Link::own`. Each one keeps
/// its own ingress when the service is replaced, and learns of it by `place`.
const RECEIVERS: [(usize, usize); 2] = [(VOLUME, 0), (MATERIAL, 1)];
const SHELL: usize = 2;
#[cfg(feature = "native-key-gates")]
pub(super) const KEY_SLOTS: usize = 5;
#[cfg(feature = "native-key-gates")]
pub(super) const KEY_ENDPOINTS: usize = 2;

/// Handles that are not on a startup page or change there.
struct Link {
    /// `SEND | TRANSFER` of each receiver on its own ingress, so that the next
    /// service can get a send handle. It reaches only the queue of its holder,
    /// where the stamped sender PID decides who is heard.
    own: [u64; 3],
    /// The same for the service on its own request endpoint, for a new compositor.
    grant: u64,
    /// The service's send handle to the compositor (word 80).
    to_shell: u64,
    /// The compositor's receive handle, for its page once there is a service.
    shell_receive: u64,
    /// The generation of the group that `link` saw last.
    generation: u64,
}
static mut LINK: Link = Link {
    own: [0; 3],
    grant: 0,
    to_shell: 0,
    shell_receive: 0,
    generation: 0,
};
fn linked() -> &'static mut Link {
    // SAFETY: KERNEL held, IF=0, nonreentrant manifest/restart/end callbacks;
    // no borrow survives scheduling.
    unsafe { &mut *ptr::addr_of_mut!(LINK) }
}
/// Whether `pid` still holds `grant` unchanged and has room for one more handle. A
/// process can close its own handles and fill its own table.
pub(super) fn usable(e: &Engine, pid: u64, grant: u64) -> bool {
    let others = [RECV, capability_core::DERIVE, capability_core::REVOKE];
    e.check_endpoint(pid, grant, SEND | capability_core::TRANSFER)
        .is_ok()
        && others.map(|right| e.check_endpoint(pid, grant, right).is_err()) == [true; 3]
        && e.available_slots(pid) >= 1
}

/// Init's links for key management, as the kernel made them.
static mut ADMIN: [u64; 2] = [0; 2];

/// The last reported (key state, serving, answered, dropped, asking) words.
static mut REPORT: [u64; 5] = [u64::MAX; 5];

fn alive(s: &State) -> bool {
    s.processes[SLOT].status != Status::Dead
}

fn watermark(s: &State, slot: usize) {
    for va in (STACK..STACK_END).step_by(8) {
        write_word(s.processes[slot].physical(va), WATERMARK);
    }
}
/// Each pair: the callee's receive and send handles, then the caller's.
fn pair(e: &mut Engine, callee: u64, caller: u64) -> [u64; 4] {
    let (ingress, request) = channel(e, callee, caller);
    let (receive, reply) = channel(e, caller, callee);
    [ingress, reply, request, receive]
}

/// After every other manifest: the general one connects Files to the volume
/// and gives the Key Service an unused ingress, so those handles are replaced.
/// The one of the document apps made the link of init to the volume service,
/// which init also uses for the sealed keys.
pub(super) fn manifest(s: &State) {
    watermark(s, VOLUME);
    let [volume, files] = [VOLUME, MATERIAL].map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    for (slot, at) in [(VOLUME, 88), (MATERIAL, 72)] {
        let closed = e.close(s.processes[slot].pid, word(s, slot, at));
        require(closed.is_ok(), b"PROJECT_REWIRE");
        put(s, slot, at, 0);
    }
    // One that calls two services in turn gets both answers on one endpoint,
    // through separate handles.
    let root = e.create_endpoint(files).unwrap();
    let [documents, projects] = [(); 2].map(|()| e.derive(files, root, RECV).unwrap());
    let volume_reply = e.bootstrap_delegate(files, root, volume, SEND).unwrap();
    let transfer = SEND | capability_core::TRANSFER;
    linked().own[1] = e.derive(files, root, transfer).unwrap();
    e.close(files, root).unwrap();
    let root = e.create_endpoint(volume).unwrap();
    let requests = e.derive(volume, root, RECV).unwrap();
    linked().own[0] = e.derive(volume, root, transfer).unwrap();
    e.close(volume, root).unwrap();
    for (slot, at, value) in [(VOLUME, 88, volume_reply), (MATERIAL, 72, documents)] {
        put(s, slot, at, value);
    }
    put(s, VOLUME, 264, requests);
    put(s, MATERIAL, 56, projects);
    // The probe keeps the volume connection of Files, which it never uses.
    let held = [projects, documents, word(s, MATERIAL, 80), linked().own[1]];
    settings::least_privilege(e, files, &held);
    // Behind the gates both services start with an unlock (window_keys.rs).
    #[cfg(not(feature = "native-key-gates"))]
    {
        let key = s.processes[KEY].pid;
        let closed = e.close(key, word(s, KEY, 80));
        require(closed.is_ok(), b"PROJECT_REWIRE");
        let init = s.processes[INIT].pid;
        let admin = pair(e, key, init);
        // SAFETY: KERNEL held, IF=0, nonreentrant manifest; no other borrow exists.
        unsafe { ADMIN = [admin[2], admin[3]] };
        for (slot, at, value) in [
            (KEY, 96, admin[0]),
            (KEY, 104, admin[1]),
            (KEY, 168, init),
            (INIT, 632, admin[2]),
            (INIT, 640, admin[3]),
            (INIT, 648, key),
        ] {
            put(s, slot, at, value);
        }
        connect(s);
    }
}

/// Connects the fresh process in `SLOT` with its receivers, init and the Key
/// Service, whose word 160 comes last. Returns what others hold on its endpoints:
/// the volume service, Files and init. The compositor follows in `connect_shell`.
pub(super) fn connect(s: &State) -> [(u64, u64); 3] {
    watermark(s, SLOT);
    let [init, key, volume, files, service] =
        [INIT, KEY, VOLUME, MATERIAL, SLOT].map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    let root = e.create_endpoint(service).unwrap();
    let ingress = e.derive(service, root, RECV).unwrap();
    // Files can end or close its own handles, and nothing starts it again. Then the
    // service is its own only client here: it asks itself nothing, so nobody does.
    let with_files = receives(s, RECEIVERS[1]);
    let (request, to_files, client) = if with_files {
        let request = e.bootstrap_delegate(service, root, files, SEND).unwrap();
        let own = linked().own[RECEIVERS[1].1];
        let to_files = e.bootstrap_delegate(files, own, service, SEND).unwrap();
        (request, to_files, files)
    } else {
        (0, e.derive(service, root, SEND).unwrap(), service)
    };
    let grant = e
        .derive(service, root, SEND | capability_core::TRANSFER)
        .unwrap();
    e.close(service, root).unwrap();
    linked().grant = grant;
    let to_volume = e
        .bootstrap_delegate(volume, linked().own[RECEIVERS[0].1], service, SEND)
        .unwrap();
    let (from_volume, volume_reply) = channel(e, service, volume);
    let root = e.create_endpoint(service).unwrap();
    let [keys, random] = [(); 2].map(|()| {
        let receive = e.derive(service, root, RECV).unwrap();
        let reply = e.bootstrap_delegate(service, root, key, SEND).unwrap();
        let (ingress, request) = channel(e, key, service);
        [ingress, reply, request, receive]
    });
    e.close(service, root).unwrap();
    let (from_init, to_service) = channel(e, service, init);
    let to_init = e
        .bootstrap_delegate(init, runtime().registry_root, service, SEND)
        .unwrap();
    for (slot, at, value) in [
        (KEY, 80, keys[0]),
        (KEY, 88, keys[1]),
        (KEY, 184, KEY_DOMAIN),
        (KEY, 120, u64::from_le_bytes(*b"BOSRNG01")),
        (KEY, 128, random[0]),
        (KEY, 136, random[1]),
        (KEY, 144, service),
        (KEY, 152, KEY_DOMAIN),
        (INIT, 592, service),
        (INIT, 600, to_service),
        (SLOT, 0, KEY_DOMAIN),
        (SLOT, 32, word(s, VOLUME, 32)),
        (SLOT, 56, ingress),
        (SLOT, 64, to_files),
        (SLOT, 88, to_volume),
        (SLOT, 96, from_volume),
        (SLOT, 104, keys[2]),
        (SLOT, 112, keys[3]),
        (SLOT, 120, random[2]),
        (SLOT, 128, random[3]),
        (SLOT, 136, from_init),
        (SLOT, 144, to_init),
        (SLOT, 152, client),
        (SLOT, 168, init),
        (SLOT, 176, volume),
        (SLOT, 184, key),
        (SLOT, 192, SERVICE_EPOCH),
    ] {
        put(s, slot, at, value);
    }
    place(s, VOLUME, service, volume_reply);
    if with_files {
        place(s, MATERIAL, service, request);
        settings::least_privilege(e, files, &[request]);
    }
    put(s, KEY, 160, service);
    let held = [56, 64, 88, 96, 104, 112, 120, 128, 136, 144].map(|at| word(s, SLOT, at));
    settings::least_privilege(e, service, &held);
    settings::least_privilege(e, service, &[grant]);
    [(volume, volume_reply), (files, request), (init, to_service)]
}

fn receives(s: &State, (slot, index): (usize, usize)) -> bool {
    s.processes[slot].status != Status::Dead
        && usable(m4::engine(), s.processes[slot].pid, linked().own[index])
}

/// Whether `connect` has all that it needs from processes that can close their own
/// handles or fill their own table: the volume service, and in the Key Service room
/// for two endpoints, their four handles and the root that `channel` holds for a
/// moment. Files is not needed.
#[cfg(feature = "native-key-gates")]
pub(super) fn ready(s: &State) -> bool {
    let (e, key) = (m4::engine(), s.processes[KEY].pid);
    receives(s, RECEIVERS[0])
        && e.available_slots(key) >= KEY_SLOTS
        && e.process_usage(key)
            .is_ok_and(|usage| usage.remaining_owned_endpoint_quota >= KEY_ENDPOINTS)
}

/// The service is gone: nobody is in its place any more.
pub(super) fn vacate(s: &State) {
    for (slot, _) in RECEIVERS {
        if s.processes[slot].status != Status::Dead {
            place(s, slot, 0, 0);
        }
    }
    if s.processes[COMP].status != Status::Dead {
        place(s, COMP, 0, 0);
    }
    (linked().grant, linked().to_shell) = (0, 0);
}

/// A fresh compositor gets a fresh link for the questions to the user: a send
/// handle to the service and the service's send handle to `answers`, the
/// compositor's endpoint for service messages. The service reads words 80 and
/// 160 again when word 200 (the group generation) changes, so that comes last.
///
/// Both sides may close their own handles or fill their table. That costs only the
/// questions: neither side gets a link, and nothing can be allowed.
pub(super) fn link(s: &State, comp: u64, answers: u64, generation: u64) {
    let e = m4::engine();
    let transfer = SEND | capability_core::TRANSFER;
    linked().own[SHELL] = e.derive(comp, answers, transfer).unwrap();
    linked().shell_receive = e.derive(comp, answers, RECV).unwrap();
    linked().generation = generation;
    put(s, COMP, 728, linked().shell_receive);
    // Without a service the fresh compositor page names none (no questions).
    if linked().grant != 0 {
        let _held = connect_shell(s);
        #[cfg(feature = "native-key-gates")]
        keys::shell_linked(_held);
    }
}
/// Returns what the compositor holds on an endpoint of the service.
pub(super) fn connect_shell(s: &State) -> (u64, u64) {
    let [service, comp] = [SLOT, COMP].map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    let (grant, own) = (linked().grant, linked().own[SHELL]);
    let generation = linked().generation;
    if s.processes[COMP].status == Status::Dead
        || !usable(e, service, grant)
        || !usable(e, comp, own)
    {
        for (at, value) in [(80, 0), (160, 0), (200, generation)] {
            put(s, SLOT, at, value);
        }
        linked().to_shell = 0;
        print_number(b"WINDOW:PROJECTS:NO_QUESTIONS:", generation);
        return (0, 0);
    }
    let request = e.bootstrap_delegate(service, grant, comp, SEND).unwrap();
    let to_shell = e.bootstrap_delegate(comp, own, service, SEND).unwrap();
    let receive = linked().shell_receive;
    place(s, COMP, service, request);
    for (at, value) in [(80, to_shell), (160, comp), (200, generation)] {
        put(s, SLOT, at, value);
    }
    linked().to_shell = to_shell;
    settings::least_privilege(e, service, &[grant, to_shell]);
    settings::least_privilege(e, comp, &[request, receive, own]);
    (comp, request)
}

/// Restart commit: the service outlives the group; drop its old link.
pub(super) fn unlink(s: &State) {
    if alive(s) {
        close_recorded(m4::engine(), s.processes[SLOT].pid, linked().to_shell);
    }
}

pub(super) fn poll(s: &State) {
    // SAFETY: KERNEL held, IF=0, nonreentrant poll and end callbacks; the
    // borrow ends before any scheduling.
    let last = unsafe { &mut *ptr::addr_of_mut!(REPORT) };
    let mut now = *last;
    if s.processes[INIT].status != Status::Dead {
        now[0] = word(s, INIT, KEY_STATE);
    }
    if alive(s) {
        for (value, at) in now[1..].iter_mut().zip([40, 480, 488, 496]) {
            *value = word(s, SLOT, at);
        }
    }
    for (index, label) in [
        b"WINDOW:PROJECTS:KEY_STATE:".as_slice(),
        b"WINDOW:PROJECTS:SERVING:",
        b"WINDOW:PROJECTS:ANSWERED:",
        b"WINDOW:PROJECTS:DROPPED:",
        b"WINDOW:PROJECTS:ASKING:",
    ]
    .into_iter()
    .enumerate()
    {
        if now[index] != last[index] {
            print_number(label, now[index]);
        }
    }
    if now[0] != last[0] && matches!(now[0], 2 | 3) {
        // SAFETY: as above.
        let admin = unsafe { ADMIN };
        let e = m4::engine();
        let init = s.processes[INIT].pid;
        let held = e.check_endpoint(init, admin[0], SEND).is_ok()
            || e.check_endpoint(init, admin[1], RECV).is_ok();
        print_number(b"WINDOW:PROJECTS:ADMIN_HELD:", u64::from(held));
    }
    *last = now;
}

/// The probe's result: status, then the revision it found and the one it
/// saved. Numbers only, never project content. Then the stack use of the
/// project and the volume service: everything above the lowest changed word.
#[cfg(not(feature = "test-window-session-projects-files"))]
pub(super) fn probe_exit(s: &State) {
    for (label, at) in [
        (b"WINDOW:PROJECTS:PROBE:STATUS:".as_slice(), 496),
        (b"WINDOW:PROJECTS:PROBE:FOUND:", 480),
        (b"WINDOW:PROJECTS:PROBE:SAVED:", 488),
    ] {
        print_number(label, word(s, MATERIAL, at));
    }
    for (label, slot) in [
        (b"WINDOW:PROJECTS:STACK:".as_slice(), SLOT),
        (b"WINDOW:PROJECTS:VOLUME_STACK:", VOLUME),
    ] {
        if s.processes[slot].status != Status::Dead {
            let untouched = (STACK..STACK_END)
                .step_by(8)
                .take_while(|va| read_word(s.processes[slot].physical(*va)) == WATERMARK)
                .count() as u64;
            print_number(label, STACK_END - STACK - untouched * 8);
        }
    }
}

pub(super) fn ended(s: &State) {
    poll(s);
    print_number(b"WINDOW:PROJECTS:ENDED:", word(s, SLOT, 240));
    // Cleanup closes every handle that the service owned.
    vacate(s);
}

pub(super) fn finish(s: &mut State) {
    if !alive(s) {
        return;
    }
    poll(s);
    print_number(b"WINDOW:PROJECTS:FINAL_STEP:", word(s, SLOT, 240));
    m4::engine().process_died(s.processes[SLOT].pid, PROCESS_KILLED, 0);
    s.processes[SLOT].status = Status::Dying;
    s.cleanup(SLOT);
}

/// Send the service to an unmapped address, in the middle of a save: it has answered a
/// NEW, which only the first save of a project sends, and the text that follows is in its
/// queue. So it faults before it takes the text, and its client gets no answer. This runs
/// at every kernel entry, also at the one that sends the text, and after the entry has
/// saved the registers of the service.
#[cfg(feature = "test-window-session-projects-end")]
pub(super) fn fault(s: &mut State) {
    /// `op::NEW` of the project service.
    const NEW: u64 = 2;
    if !alive(s) || word(s, SLOT, 504) != NEW {
        return;
    }
    let (pid, requests) = (s.processes[SLOT].pid, word(s, SLOT, 56));
    if m4::engine().endpoint_queue_ready(pid, requests, RECV) == Ok(true) {
        s.processes[SLOT].context[17] = 0;
    }
}

/// Disturb the questions to the user, each once it has waited two seconds, in the
/// name of the process that could do the same:
/// 1. the service withdraws it from the screen, and both endpoints of the link
///    are full; the messages for the service allow a question of another number;
/// 2. the compositor allows the first question once more, and ends;
/// 3. nothing;
/// 4. the service ends.
///
/// With `-closed` the service closes its handle for new links during the first
/// one, and the compositor ends.
#[cfg(feature = "test-window-session-projects-files-shell")]
pub(super) fn disturb(s: &mut State) {
    /// The question, and when it was first seen; no time once it was disturbed.
    static mut SEEN: (u64, Option<u64>) = (0, None);
    // SAFETY: KERNEL held, IF=0, nonreentrant poll callback; the borrow ends
    // before any scheduling.
    let seen = unsafe { &mut *ptr::addr_of_mut!(SEEN) };
    if !alive(s) {
        return;
    }
    let asking = word(s, SLOT, 496);
    if asking != seen.0 {
        *seen = (asking, Some(s.ticks));
    }
    if asking == 0 || seen.1.is_none_or(|since| s.ticks - since < 200) {
        return;
    }
    // Only a waiting process can be ended by its saved registers.
    if [SLOT, COMP].map(|slot| s.processes[slot].status) != [Status::Waiting; 2] {
        return;
    }
    // `byuf_client::wire`: operation, kind or outcome, and the number.
    let message = |operation: u8, part: u8, number: u8| {
        let mut m = capability_core::Message::new();
        (m.tag, m.len) = (u64::from_le_bytes(*b"BYUFSV01"), 48);
        (m.data[0], m.data[1], m.data[32]) = (operation, part, number);
        m
    };
    let [service, comp] = [SLOT, COMP].map(|slot| s.processes[slot].pid);
    let to_shell = linked().to_shell;
    let e = m4::engine();
    let end = match asking {
        1 if cfg!(feature = "test-window-session-projects-files-closed") => {
            require(e.close(service, linked().grant).is_ok(), b"PROJECT_CLOSE");
            Some(COMP)
        }
        1 => {
            let to_service = word(s, COMP, PLACE + 16);
            require(
                e.send(service, to_shell, &message(21, 0, 1)).is_ok(),
                b"PROJECT_WITHDRAW",
            );
            for (from, to) in [(service, to_shell), (comp, to_service)] {
                let mut sent = 0;
                while e.send(from, to, &message(22, 1, 0)).is_ok() {
                    sent += 1;
                }
                print_number(b"WINDOW:PROJECTS:FILLED:", sent);
            }
            None
        }
        2 => {
            let old = message(22, 1, 1);
            require(
                e.send(comp, word(s, COMP, PLACE + 16), &old).is_ok(),
                b"PROJECT_OLD",
            );
            Some(COMP)
        }
        4 => Some(SLOT),
        _ => None,
    };
    if let Some(slot) = end {
        s.processes[slot].context[17] = 0;
    }
    seen.1 = None;
    print_number(b"WINDOW:PROJECTS:DISTURBED:", asking);
}

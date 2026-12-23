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
/// Files keeps its own PID in word 176, so the service has another word there.
const CLIENT_SERVICE: u64 = if cfg!(feature = "test-window-session-projects-files") {
    696
} else {
    176
};
/// Init's report word: 1 making keys, 2 stored or restored, 3 unavailable.
const KEY_STATE: u64 = 656;

/// Two handles of the service that are not on its startup page or change there:
/// - `SEND | TRANSFER` on its own request endpoint, so that a new compositor can
///   get a send handle. It reaches only the queue of the service itself, where
///   the stamped sender PID decides who is heard.
/// - the send handle to the compositor (word 80), closed before a new link.
static mut LINK: [u64; 2] = [0; 2];
fn linked() -> &'static mut [u64; 2] {
    // SAFETY: KERNEL held, IF=0, nonreentrant manifest/restart/end callbacks;
    // no borrow survives scheduling.
    unsafe { &mut *ptr::addr_of_mut!(LINK) }
}

/// Init's links for key management, as the kernel made them.
static mut ADMIN: [u64; 2] = [0; 2];

/// The last reported (key state, serving, answered, dropped, asking) words.
static mut REPORT: [u64; 5] = [u64::MAX; 5];

fn alive(s: &State) -> bool {
    s.processes[SLOT].status != Status::Dead
}

/// After every other manifest: the general one connects Files to the volume
/// and gives the Key Service an unused ingress, so those handles are replaced.
/// The one of the document apps made the link of init to the volume service,
/// which init also uses for the sealed keys.
pub(super) fn manifest(s: &State, registry_root: u64) {
    for va in (STACK..STACK_END).step_by(8) {
        for slot in [SLOT, VOLUME] {
            write_word(s.processes[slot].physical(va), WATERMARK);
        }
    }
    let [init, key, volume, probe, service] =
        [INIT, KEY, VOLUME, MATERIAL, SLOT].map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    for (slot, at) in [(KEY, 80), (VOLUME, 88), (MATERIAL, 72)] {
        let closed = e.close(s.processes[slot].pid, word(s, slot, at));
        require(closed.is_ok(), b"PROJECT_REWIRE");
        put(s, slot, at, 0);
    }
    // Each pair: the callee's receive and the caller's send, then the answer.
    let pair = |e: &mut Engine, callee: u64, caller: u64| {
        let (ingress, request) = channel(e, callee, caller);
        let (receive, reply) = channel(e, caller, callee);
        [ingress, reply, request, receive]
    };
    // One that calls two services in turn gets both answers on one endpoint,
    // through separate handles.
    let answers = |e: &mut Engine, owner: u64, callees: [u64; 2]| {
        let root = e.create_endpoint(owner).unwrap();
        let links = callees.map(|callee| {
            let receive = e.derive(owner, root, RECV).unwrap();
            let reply = e.bootstrap_delegate(owner, root, callee, SEND).unwrap();
            [receive, reply]
        });
        e.close(owner, root).unwrap();
        links
    };
    let root = e.create_endpoint(service).unwrap();
    let ingress = e.derive(service, root, RECV).unwrap();
    let request = e.bootstrap_delegate(service, root, probe, SEND).unwrap();
    let grant = e
        .derive(service, root, SEND | capability_core::TRANSFER)
        .unwrap();
    e.close(service, root).unwrap();
    *linked() = [grant, 0];
    let [files, client] = answers(e, probe, [volume, service]);
    let client = [ingress, client[1], request, client[0]];
    let documents = pair(e, volume, service);
    let [keys, random] = answers(e, service, [key, key]).map(|[receive, reply]| {
        let (ingress, request) = channel(e, key, service);
        [ingress, reply, request, receive]
    });
    let admin = pair(e, key, init);
    // SAFETY: KERNEL held, IF=0, nonreentrant manifest; no other borrow exists.
    unsafe { ADMIN = [admin[2], admin[3]] };
    let (from_init, to_service) = channel(e, service, init);
    let to_init = e
        .bootstrap_delegate(init, registry_root, service, SEND)
        .unwrap();
    let epoch = word(s, VOLUME, 32);
    for (slot, at, value) in [
        (VOLUME, 88, files[1]),
        (VOLUME, 264, documents[0]),
        (VOLUME, 272, documents[1]),
        (VOLUME, 280, service),
        (KEY, 80, keys[0]),
        (KEY, 88, keys[1]),
        (KEY, 160, service),
        (KEY, 184, KEY_DOMAIN),
        (KEY, 96, admin[0]),
        (KEY, 104, admin[1]),
        (KEY, 168, init),
        (KEY, 120, u64::from_le_bytes(*b"BOSRNG01")),
        (KEY, 128, random[0]),
        (KEY, 136, random[1]),
        (KEY, 144, service),
        (KEY, 152, KEY_DOMAIN),
        (INIT, 592, service),
        (INIT, 600, to_service),
        (INIT, 632, admin[2]),
        (INIT, 640, admin[3]),
        (INIT, 648, key),
        (SLOT, 0, KEY_DOMAIN),
        (SLOT, 32, epoch),
        (SLOT, 56, client[0]),
        (SLOT, 64, client[1]),
        (SLOT, 88, documents[2]),
        (SLOT, 96, documents[3]),
        (SLOT, 104, keys[2]),
        (SLOT, 112, keys[3]),
        (SLOT, 120, random[2]),
        (SLOT, 128, random[3]),
        (SLOT, 136, from_init),
        (SLOT, 144, to_init),
        (SLOT, 152, probe),
        (SLOT, 168, init),
        (SLOT, 176, volume),
        (SLOT, 184, key),
        (SLOT, 192, SERVICE_EPOCH),
        (MATERIAL, 72, files[0]),
        (MATERIAL, 56, client[3]),
        (MATERIAL, 64, client[2]),
        (MATERIAL, CLIENT_SERVICE, service),
    ] {
        put(s, slot, at, value);
    }
    let held = [56, 64, 88, 96, 104, 112, 120, 128, 136, 144].map(|at| word(s, SLOT, at));
    settings::least_privilege(e, service, &held);
    settings::least_privilege(e, service, &[grant]);
    // The probe keeps the volume connection of Files, which it never uses.
    let held = [56, 64, 72, 80].map(|at| word(s, MATERIAL, at));
    settings::least_privilege(e, probe, &held);
}

/// A fresh compositor gets a fresh link for the questions to the user: a send
/// handle to the service and the service's send handle to `answers`, the
/// compositor's endpoint for service messages. The service reads words 80 and
/// 160 again when word 200 (the group generation) changes, so that comes last.
///
/// The service may close its own handles or fill its table. That costs only the
/// questions: neither side gets a link, and nothing can be allowed.
pub(super) fn link(s: &State, comp: u64, answers: u64, generation: u64) {
    // Ended: the fresh compositor page keeps 720..744 zero (no questions).
    if !alive(s) {
        return;
    }
    let service = s.processes[SLOT].pid;
    let e = m4::engine();
    let grant = linked()[0];
    let transfer = capability_core::TRANSFER;
    let others = [RECV, capability_core::DERIVE, capability_core::REVOKE];
    let usable = e.check_endpoint(service, grant, SEND | transfer).is_ok()
        && others.map(|right| e.check_endpoint(service, grant, right).is_err()) == [true; 3]
        && e.available_slots(service) >= 1;
    if !usable {
        for (at, value) in [(80, 0), (160, 0), (200, generation)] {
            put(s, SLOT, at, value);
        }
        linked()[1] = 0;
        print_number(b"WINDOW:PROJECTS:NO_QUESTIONS:", generation);
        return;
    }
    let request = e.bootstrap_delegate(service, grant, comp, SEND).unwrap();
    let receive = e.derive(comp, answers, RECV).unwrap();
    let to_shell = e.bootstrap_delegate(comp, answers, service, SEND).unwrap();
    for (at, value) in [(720, request), (728, receive), (736, service)] {
        put(s, COMP, at, value);
    }
    for (at, value) in [(80, to_shell), (160, comp), (200, generation)] {
        put(s, SLOT, at, value);
    }
    linked()[1] = to_shell;
    settings::least_privilege(e, service, linked());
    settings::least_privilege(e, comp, &[request, receive]);
}

/// Restart commit: the service outlives the group; drop its old link.
pub(super) fn unlink(s: &State) {
    if alive(s) {
        close_recorded(m4::engine(), s.processes[SLOT].pid, linked()[1]);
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
    // Cleanup closes these with every other handle the service owned.
    *linked() = [0; 2];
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

/// Send the waiting service to an unmapped address, in the middle of a save. It
/// faults when the next request wakes it, and its client gets no answer.
#[cfg(feature = "test-window-session-projects-end")]
pub(super) fn fault(s: &mut State) {
    // Files first lists (8 answers), makes a file and hands over its text.
    let answered = if cfg!(feature = "test-window-session-projects-files") {
        10
    } else {
        4
    };
    if s.processes[SLOT].status == Status::Waiting && word(s, SLOT, 480) >= answered {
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
    let to_shell = linked()[1];
    let e = m4::engine();
    let end = match asking {
        1 if cfg!(feature = "test-window-session-projects-files-closed") => {
            require(e.close(service, linked()[0]).is_ok(), b"PROJECT_CLOSE");
            Some(COMP)
        }
        1 => {
            let to_service = word(s, COMP, 720);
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
                e.send(comp, word(s, COMP, 720), &old).is_ok(),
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

//! Starting an ended app again (issue #1758, NATIVE-WINDOW-SESSION.md). Init asks with
//! syscall 0x53, phase 4, and names the app only by the process handle that the kernel
//! gave it. The image and the rights are those of the fixed table. A living app, another
//! process or another caller changes nothing, and a locked session starts nothing.
//!
//! The kernel does not count the starts. Init asks only after an action of the person, for
//! one app at a time, and never by itself after a crash.
use super::{
    retirement::{authorize, Authority},
    *,
};

/// Eight words on the startup page of the running compositor: the new process, its two
/// reply endpoints, the epochs for picture and input, the input number, zero, and the place
/// plus one. The compositor clears the last word when it has read them.
const STARTED: u64 = 752;

/// What one start needs at most while it runs.
const ENDPOINTS: usize = 4;
const NODES: usize = 20;

/// shortcut: with the project service, Files (place 0) does not start again until that service
/// accepts its new process too. The test image with the assist broker uses `STARTED` on the
/// page of the compositor itself.
fn reopens(place: usize) -> bool {
    (!matches!(place, 0 | 3)
        || cfg!(all(
            feature = "native-window-session-net",
            not(feature = "test-window-session-net-resolve")
        )))
        && (place != 0 || !cfg!(feature = "test-window-session-projects"))
        && !cfg!(feature = "test-window-session-assist")
}

/// TEST only: the time that each part of a start takes.
fn clock(_part: usize) {
    #[cfg(feature = "test-window-session-key-gates")]
    key_gates::app_clock(_part);
}

/// Caller checked: a live init that has not finished the session.
pub(super) fn restart(s: &mut State, a: [u64; 6]) -> Result<u64, i64> {
    let r = *runtime();
    let init = s.processes[INIT].pid;
    let place = (0..installer::app_count())
        .find(|&place| r.app_process[place] == a[1])
        .ok_or(-5)?;
    let slot = APPS[place];
    // From the first LOCK call on, also while it waits. Without the gates nothing ends a
    // lock before the next start of the machine; with them only Gate 2 does.
    #[cfg(all(
        feature = "keyring-lock-core",
        not(feature = "test-window-session-sign-in")
    ))]
    if system::lock_asked(KEY) {
        return Err(-28);
    }
    // Behind a sign-in the Key Service does not start again, so its lock says nothing about
    // the next session. The kernel takes the answer from the session that it opened itself.
    #[cfg(feature = "test-window-session-sign-in")]
    if !sign_in::signed_in(s) {
        return Err(-28);
    }
    #[cfg(feature = "native-key-gates")]
    if !keys::unlocked(s) {
        return Err(-28);
    }
    let e = m4::engine();
    authorize(
        e,
        init,
        &Authority::<0> {
            init,
            launch: r.group_launch,
            image: GROUP_IMAGE,
            process: r.app_process[place],
            compositor: r.app_pids[place],
            apps: [],
            gated: false,
        },
        a,
    )?;
    if !APP_ENDS_SURVIVABLE || !reopens(place) {
        return Err(-1);
    }
    // The screen has to take the new process, so its group must be whole.
    let whole = GROUP.iter().zip(r.pids).all(|(&role, pid)| {
        s.processes[role].status != Status::Dead && s.processes[role].pid == pid
    });
    if installer::installing() || r.presentation_retired || r.group_end.is_some() || !whole {
        return Err(-9);
    }
    // The old process is not cleaned up yet, or the screen has not read its startup page
    // (word 472 is 1 afterwards) or the last start.
    if r.app_ends[place] == 0
        || word(s, COMP, 472) != 1
        || s.processes[slot].status != Status::Dead
        || word(s, COMP, STARTED + 56) != 0
    {
        return Err(-8);
    }
    // The volume service still has the old process of a document app, or cannot take one.
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    if documents::linked(place)
        && (volume::receiving_pid(s) == 0 || !documents::vacant(s, e, place))
    {
        return Err(-8);
    }
    let image = user::parse(process_elf(slot)).unwrap_or_else(|_| fail(b"EMBEDDED_IMAGE"));
    let comp = r.pids[0];
    for from in [r.registry_root, r.compositor_control] {
        e.check_delegation(init, from, SEND).map_err(|v| v.code())?;
    }
    // Other epochs than any process of this app had. A replaced group goes on from here.
    let surface_epoch = r.surface_epoch.checked_add(1).ok_or(-7)?;
    let input_epoch = r.input_epoch.checked_add(1).ok_or(-7)?;
    // Afterwards the whole group can still be replaced, as `manifest` requires.
    if user::issue_pid(s.next_pid).is_err()
        || s.free_count() < image.pages + SPAWN_FRAME_MARGIN
        || e.available_processes() < 1
        || e.available_process_objects() < 1
        || e.available_endpoints() < ENDPOINTS + GROUP_ENDPOINTS
        || e.available_nodes() < NODES + GROUP_NODES
        || e.available_slots(init) < 2
        || e.available_slots(comp) < 2
    {
        return Err(-7);
    }
    // Commit: after these checks a failure is a kernel bug, as in `restart_checked`.
    close_recorded(e, init, r.app_process[place]);
    close_recorded(e, init, r.app_control[place]);
    for reply in r.app_replies[place] {
        close_recorded(e, comp, reply);
    }
    s.spawn_process_from(slot, process_elf(slot));
    clock(0);
    let pid = s.processes[slot].pid;
    e.register(pid).unwrap();
    let registry = e
        .bootstrap_delegate(init, r.registry_root, pid, SEND)
        .unwrap();
    let (control, init_control) = channel(e, pid, init);
    let sends: [u64; 2] = core::array::from_fn(|_| {
        e.bootstrap_delegate(init, r.compositor_control, pid, SEND)
            .unwrap()
    });
    let replies = [channel(e, pid, comp), channel(e, pid, comp)];
    let process = observe_app(e, init, pid);
    let state = runtime();
    state.surface_epoch = surface_epoch;
    state.input_epoch = input_epoch;
    state.app_pids[place] = pid;
    state.app_ends[place] = 0;
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    if let Some(seen) = state.app_generations.get_mut(place) {
        *seen = u64::MAX;
        state.input_progress[place] = [u64::MAX; 2];
    }
    state.app_process[place] = process;
    state.app_control[place] = init_control;
    state.app_replies[place] = replies.map(|(_, reply)| reply);
    state.app_graphics[place] = [sends[0], replies[0].0, sends[1], replies[1].0];
    app_page(s, place, registry, control);
    app_picture(s, place);
    app_authority(place);
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    if documents::linked(place) {
        documents::connect(s, place);
        volume::reopened(s, slot);
    }
    let (control_at, pid_at) = init_words(place);
    for (at, value) in [
        (control_at, init_control),
        (pid_at, pid),
        (INIT_APP_PROCESS + place as u64 * 8, process),
    ] {
        put(s, INIT, at, value);
    }
    for (word, value) in [
        pid,
        replies[0].1,
        replies[1].1,
        surface_epoch,
        input_epoch,
        place as u64 + 1,
        0,
        place as u64 + 1,
    ]
    .into_iter()
    .enumerate()
    {
        put(s, COMP, STARTED + word as u64 * 8, value);
    }
    clock(1);
    require(m4::engine().check_invariants(), b"APP_START_ENGINE");
    clock(2);
    // The processes that this start changed. All of them would hold the interrupts off for
    // too long, so only images for tests do that. The product image is tested as it is.
    for changed in [slot, INIT, COMP] {
        s.audit_process(changed);
    }
    clock(3);
    print_number(b"WINDOW:APP_START_SLOT:", slot as u64);
    print_number(b"WINDOW:APP_START_PID:", pid);
    clock(4);
    if cfg!(any(
        feature = "session-xhci-hid",
        feature = "test-window-session-documents",
        feature = "test-window-session-key-gates",
        feature = "test-window-session-net-recovery",
        feature = "test-window-session-projects"
    )) {
        s.audit();
    }
    Ok(process)
}

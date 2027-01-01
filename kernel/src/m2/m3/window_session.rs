//! U01 fixed isolated window-service group. User init owns readiness, pause,
//! rebind and restart policy. The kernel owns only bounded process/capability
//! construction and teardown; it never renders, authenticates or restarts from
//! an observer. All callbacks run on one CPU with IF=0.
use super::*;
use boot_protocol::boot_disk::BootDisk;
use capability_core::{
    BlockScope, Engine, Error, BLOCK_FLUSH, BLOCK_READ, BLOCK_WRITE, KILL, OBSERVE, PROCESS_EXITED,
    PROCESS_FAULTED, PROCESS_KILLED, RECV, SEND,
};
use system_journal::ServiceIdentity;
#[cfg(feature = "test-window-session-assist")]
#[path = "window_assist.rs"]
mod assist;
#[cfg(feature = "test-window-session-console")]
#[path = "window_console.rs"]
pub(super) mod console;
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
#[path = "window_documents.rs"]
mod documents;
#[cfg(any(
    feature = "test-window-session-sign-in",
    feature = "test-window-session-key-gates"
))]
#[path = "window_erased_stacks.rs"]
mod erased_stacks;
#[cfg(feature = "test-window-session-net-recovery")]
#[path = "window_faults.rs"]
mod faults;
#[cfg(feature = "usb-input")]
#[path = "window_input.rs"]
mod input;
#[path = "window_installer.rs"]
pub(super) mod installer;
#[cfg(feature = "test-window-session-key-gates")]
#[path = "window_key_gates.rs"]
mod key_gates;
#[cfg(feature = "native-key-gates")]
#[path = "window_keys.rs"]
mod keys;
#[cfg(feature = "native-window-session-net")]
#[path = "window_language.rs"]
pub(super) mod language;
#[cfg(feature = "native-window-session-net")]
#[path = "window_net.rs"]
mod net;
#[cfg(feature = "native-sign-in")]
#[path = "window_preferences.rs"]
pub(super) mod preferences;
#[cfg(feature = "test-window-session-projects")]
#[path = "window_projects.rs"]
mod projects;
#[cfg(feature = "native-window-session-qsim")]
#[path = "window_qsim.rs"]
mod qsim;
#[cfg(feature = "native-sign-in")]
#[path = "window_reader.rs"]
pub(super) mod reader;
#[path = "window_reopen.rs"]
mod reopen;
#[path = "window_retirement.rs"]
mod retirement;
#[path = "window_services.rs"]
mod services;
#[cfg(feature = "native-window-session-settings")]
#[path = "window_settings.rs"]
mod settings;
#[cfg(feature = "native-sign-in")]
#[path = "window_sign_in.rs"]
pub(super) mod sign_in;
/// The project service, which a LOCK ends too, and what follows every LOCK.
#[cfg(feature = "test-window-session-projects")]
pub(super) const PROJECTS: usize = projects::SLOT;
#[cfg(feature = "native-key-gates")]
pub(super) fn keys_ended(s: &State) {
    #[cfg(feature = "native-sign-in")]
    preferences::locked(s);
    keys::ended(s);
}
#[cfg(feature = "native-window-session-net")]
#[path = "window_silence.rs"]
pub(super) mod silence;
#[path = "window_volume.rs"]
mod volume;
pub(super) use volume::select_volume;
#[cfg(feature = "native-window-session-try")]
pub(super) use volume::SECTORS as VOLUME_SECTORS;

/// This kernel is the recovery environment (issue #1832).
pub(super) const RECOVERY: bool = cfg!(feature = "native-window-session-recovery");
const INIT: usize = 0;
const KEY: usize = 1;
const VOLUME: usize = 2;
const MATERIAL: usize = 3;
const COMP: usize = 4;
const SOURCE: usize = 5;
const POLICY: usize = 6;
const CALC: usize = 7;
/// The eight roles, plus the resident network service when enabled.
const BASE: usize = if cfg!(feature = "native-window-session-net") {
    9 + 2 * (cfg!(feature = "test-window-session-net-resolve") as usize)
} else {
    8
};
/// Photos, Sheets and Diagnostics follow the roles and the network service, in
/// the compositor slot order after Files and Calculator. The two network test
/// clients need these slots for themselves.
const EXTRA_APPS: usize = if cfg!(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
)) {
    3
} else {
    0
};
/// The AUTH executable has no app, input, display or storage grant.
#[cfg(feature = "native-auth-signal")]
pub(super) const AUTH_SLOT: usize = BASE + EXTRA_APPS;
// AUTH follows the product apps, so it never has the slot of an app.
#[cfg(feature = "native-auth-signal")]
const _: () = assert!(
    AUTH_SLOT
        == kernel_core::auth_signal::auth_slot(cfg!(feature = "native-window-session-net"))
            + EXTRA_APPS
);
#[cfg(all(
    feature = "native-auth-signal",
    any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "native-window-session-qsim"
    )
))]
compile_error!("AUTH requires its dedicated window session");

pub(super) const SLOTS: usize = BASE
    + EXTRA_APPS
    + cfg!(feature = "native-auth-signal") as usize
    + 2 * cfg!(feature = "native-window-session-qsim") as usize
    + cfg!(feature = "test-window-session-projects") as usize
    + cfg!(feature = "native-window-session-settings") as usize
    + cfg!(feature = "test-window-session-assist") as usize
    + CONSOLE as usize;
/// The last slot: the process that asks for secrets (window_console.rs).
const CONSOLE: bool = cfg!(feature = "test-window-session-console");
#[cfg(feature = "test-window-session-console")]
const ENTRY: usize = SLOTS - 1;
/// U04 S3 TEST leaf (#1309): the resident ASSIST broker is the last slot, so
/// its PID is the highest in the boot manifest. Behind a sign-in it starts with
/// the session, in the first slot after that manifest (window_reader.rs).
/// `usize::MAX` matches no slot.
const ASSIST_SLOT: usize = if cfg!(feature = "test-window-session-assist") {
    SLOTS - 1
} else if cfg!(feature = "native-sign-in") {
    SLOTS
} else {
    usize::MAX
};
// tools/run_window_session.py ASSIST_SLOT hard-codes this slot for its PID-leak scan.
#[cfg(feature = "test-window-session-assist")]
const _: () = assert!(ASSIST_SLOT == 8);
// session.rs is single-CPU (synchronous reap) and probe_log would record the
// 0xD5 record, so the leaf excludes SMP and every probe-logging profile.
#[cfg(all(
    feature = "test-window-session-assist",
    any(
        feature = "native-auth-signal",
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "native-window-session-net",
        feature = "native-smp",
        feature = "test-session-principal",
        feature = "native-task-grant-volume",
        feature = "native-system-nas-probe"
    )
))]
compile_error!("the ASSIST broker requires its dedicated window-session TEST leaf");
const APP_COUNT: usize = 2 + EXTRA_APPS;
const APPS: [usize; APP_COUNT] = {
    let mut apps = [MATERIAL; APP_COUNT];
    apps[1] = CALC;
    let mut i = 0;
    while i < EXTRA_APPS {
        apps[2 + i] = BASE + i;
        i += 1;
    }
    apps
};
const GROUP: [usize; 3 + CONSOLE as usize] = [
    COMP,
    SOURCE,
    POLICY,
    #[cfg(feature = "test-window-session-console")]
    ENTRY,
];
const GROUP_IMAGE: u32 = 0x5749_4e31;
/// INIT report word: 1 = restart after cleanup, any other value = power off.
#[cfg(not(any(
    feature = "native-window-session-probe",
    feature = "native-session-route",
    feature = "native-smp",
)))]
const INIT_RESTART_INTENT: u64 = 544;

static FOREIGN_REPORTED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// #1209 evidence, once per run: the probe outcome (volume word 224: 1
/// refused foreign device, 2 ours), and for a refused device that the block
/// broker has submitted no write and no flush so far. After the report every
/// poll and the teardown keep requiring zero writes and flushes.
fn foreign_evidence(foreign: u64, report: u64, submitted: [u64; 3]) {
    if FOREIGN_REPORTED.swap(true, core::sync::atomic::Ordering::Relaxed) {
        if foreign == 1 {
            require(submitted[1..] == [0, 0], b"FOREIGN_DEVICE_WRITTEN");
        }
        return;
    }
    // HEAD and SCOPE first: the harness reads them once FOREIGN has appeared.
    print_number(b"WINDOW:VOLUME:HEAD:", (report >> 8) & 0xffff);
    let scope = (report >> 24) & 0xffff;
    if scope != 0 {
        print_number(b"WINDOW:VOLUME:SCOPE:", scope);
    }
    print_number(b"WINDOW:VOLUME:FOREIGN:", u64::from(foreign == 1));
    if foreign == 1 {
        print_number(b"WINDOW:BLOCK:WRITES:", submitted[1]);
        print_number(b"WINDOW:BLOCK:FLUSHES:", submitted[2]);
        require(submitted[1..] == [0, 0], b"FOREIGN_DEVICE_WRITTEN");
        serial::write(b"WINDOW:FOREIGN:REFUSED:PASS\n");
    }
}
// U03 keeps two separate read-only legs: the word-112=0 service-refusal leaf
// and the word-112=1 client read-only mode leaf. One build is one leg.
#[cfg(all(
    feature = "test-window-session-readonly",
    feature = "test-window-session-readonly-mode"
))]
compile_error!("the U03 service-refusal and client read-only mode leaves are separate profiles");
const SURFACE_EPOCH: u64 = 0x5355_5200_0000_0001;
const INPUT_EPOCH: u64 = 0x494e_5000_0000_0001;
// Includes a temporary endpoint root during construction. No budget depends on
// reusing nodes/frames reclaimed by teardown. Each extra app adds two reply
// channels (two endpoints) and at most eight nodes; the settings link adds two
// channels (window_settings.rs), and the project link four handles on
// endpoints that exist by then (window_projects.rs). With a sign-in the compositor has one
// endpoint for the reader of the screen (window_reader.rs): its two handles and the root
// that they keep.
const SETTINGS_LINK: usize = cfg!(feature = "native-window-session-settings") as usize;
const GROUP_NODES: usize = 48
    + 8 * EXTRA_APPS
    + 6 * SETTINGS_LINK
    + cfg!(any(
        feature = "test-window-session-assist",
        feature = "native-sign-in"
    )) as usize
    + 3 * cfg!(feature = "native-sign-in") as usize
    + 8 * CONSOLE as usize
    + 4 * cfg!(feature = "test-window-session-projects") as usize;
const GROUP_ENDPOINTS: usize = 12
    + 2 * EXTRA_APPS
    + 2 * SETTINGS_LINK
    + CONSOLE as usize
    + cfg!(feature = "native-sign-in") as usize;
/// Init's startup words 192 + 8 * i: one OBSERVE-only Process handle for app
/// `APPS[i]`, so init polls an app's status as it polls the compositor (#614,
/// app self-exit path). 256 + 8 * j and 304 + 8 * j: extra app j's control
/// SEND and kernel PID. The kernel never reads these words back.
const INIT_APP_PROCESS: u64 = 192;
const INIT_EXTRA_CONTROL: u64 = 256;
const INIT_EXTRA_PID: u64 = 304;
const SPAWN_FRAME_MARGIN: usize = 64;

#[derive(Clone, Copy)]
struct Runtime {
    /// Captured boot-role identity; group/service/app replacement never replaces INIT.
    #[cfg(not(feature = "native-smp-m3"))]
    init_pid: u64,
    generation: u64,
    surface_epoch: u64,
    input_epoch: u64,
    registry_root: u64,
    group_launch: u64,
    compositor_process: u64,
    compositor_control: u64,
    presentation_retired: bool,
    /// How the input source or the input policy ended, until poll ends the compositor.
    group_end: Option<(usize, u8, u64)>,
    /// The member whose end the next replacement of the group records.
    group_cause: usize,
    // Actual kernel-issued identities. Startup pages are writable user data
    // and cannot choose what the kernel closes or whom it terminates.
    pids: [u64; GROUP.len()],
    /// Cleanup clears a dead process slot, so keep app identities separately.
    app_pids: [u64; APP_COUNT],
    app_graphics: [[u64; 4]; APP_COUNT],
    /// What init holds of each app: its process and the way to its control endpoint.
    app_process: [u64; APP_COUNT],
    app_control: [u64; APP_COUNT],
    /// The two reply endpoints of each app that the compositor holds.
    app_replies: [[u64; 2]; APP_COUNT],
    /// Kernel-observed end: 0 live, 1 clean exit, 2 abnormal end. Never read
    /// from a mutable app page.
    app_ends: [u8; APP_COUNT],
    baseline: usize,
    kernel_tables: usize,
    init_done: bool,
    stop_tick: u64,
    sample_tick: u64,
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    files_state: [u64; 5],
    last_mask: u64,
    last_started: u64,
    last_late: u64,
    last_storage: u64,
    #[cfg(feature = "test-window-session-net-recovery")]
    recovery_display: [u64; 2],
    last_recovery: u64,
    last_bound: u64,
    restarts: u64,
    /// Material PID and SAVE_ACKS of the last SAVE:ACK record.
    save_ack: [u64; 2],
    #[cfg(not(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "native-smp",
    )))]
    restart_intent: bool,
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    app_generations: [u64; 2],
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    compositor_commits: u64,
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    compositor_sample_tick: u64,
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    compositor_activity: [u64; 14],
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    input_progress: [[u64; 2]; 2],
}
static mut RUNTIME: Runtime = Runtime {
    #[cfg(not(feature = "native-smp-m3"))]
    init_pid: 0,
    generation: 1,
    surface_epoch: SURFACE_EPOCH,
    input_epoch: INPUT_EPOCH,
    registry_root: 0,
    group_launch: 0,
    compositor_process: 0,
    compositor_control: 0,
    presentation_retired: false,
    group_end: None,
    group_cause: COMP,
    pids: [0; GROUP.len()],
    app_pids: [0; APP_COUNT],
    app_graphics: [[0; 4]; APP_COUNT],
    app_process: [0; APP_COUNT],
    app_control: [0; APP_COUNT],
    app_replies: [[0; 2]; APP_COUNT],
    app_ends: [0; APP_COUNT],
    baseline: 0,
    kernel_tables: 0,
    init_done: false,
    stop_tick: 0,
    sample_tick: u64::MAX,
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    files_state: [u64::MAX; 5],
    last_mask: u64::MAX,
    last_started: u64::MAX,
    last_late: 0,
    last_storage: u64::MAX,
    #[cfg(feature = "test-window-session-net-recovery")]
    recovery_display: [u64::MAX; 2],
    last_recovery: u64::MAX,
    last_bound: u64::MAX,
    restarts: 0,
    save_ack: [0; 2],
    #[cfg(not(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "native-smp",
    )))]
    restart_intent: false,
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    app_generations: [u64::MAX; 2],
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    compositor_commits: u64::MAX,
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    compositor_sample_tick: u64::MAX,
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    compositor_activity: [u64::MAX; 14],
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    input_progress: [[u64::MAX; 2]; 2],
};
fn runtime() -> &'static mut Runtime {
    // SAFETY: KERNEL held, IF=0, nonreentrant scheduler/syscall callbacks. Every
    // borrow ends before cleanup, a nested accessor or scheduling. No user
    // pointer/reference is retained in this kernel-owned bookkeeping.
    unsafe { &mut *ptr::addr_of_mut!(RUNTIME) }
}
/// Init ended, so the computer stops or restarts as soon as the disk is done.
#[cfg(feature = "native-sign-in")]
pub(super) fn ending() -> bool {
    runtime().init_done
}
fn fail(reason: &[u8]) -> ! {
    serial::fail_in(b"WINDOW", reason)
}
fn require(ok: bool, reason: &[u8]) {
    if !ok {
        fail(reason)
    }
}
fn put(s: &State, slot: usize, offset: u64, value: u64) {
    write_word(s.processes[slot].physical(DATA + offset), value);
}
fn word(s: &State, slot: usize, offset: u64) -> u64 {
    read_word(s.processes[slot].physical(DATA + offset))
}
#[cfg(feature = "test-window-session-projects")]
const PLACE: u64 = 1000;
/// The place of a service that can be replaced, on the page of a process that uses
/// it (B01-KEYRING-LOCK.md, "Places"): a change number, the process, or 0 for
/// nobody, and the send handle to it. The number is odd while the words change.
/// The receiver reads number, words and number, and takes only an equal even pair.
#[cfg(feature = "test-window-session-projects")]
fn place(s: &State, slot: usize, pid: u64, send: u64) {
    place_at(s, slot, PLACE, pid, send);
}
#[cfg(any(feature = "test-window-session-projects", feature = "native-sign-in"))]
fn place_at(s: &State, slot: usize, at: u64, pid: u64, send: u64) {
    let changing = word(s, slot, at) | 1;
    put(s, slot, at, changing);
    put(s, slot, at + 8, pid);
    put(s, slot, at + 16, send);
    // Wrapping: the process can write its own page.
    put(s, slot, at, changing.wrapping_add(1));
}
pub(super) fn process_elf(slot: usize) -> &'static [u8] {
    match slot {
        #[cfg(feature = "native-auth-signal")]
        AUTH_SLOT => include_bytes!(env!("NOS_WINDOW_AUTH_ELF")),
        #[cfg(feature = "test-window-session-assist")]
        ASSIST_SLOT => assist::ELF,
        INIT => include_bytes!(env!("NOS_WINDOW_INIT_ELF")),
        KEY => KEYRING_SERVICE_ELF,
        VOLUME if installer::installing() => installer::ELF,
        // Files needs the volume service.
        MATERIAL if installer::installing() || RECOVERY => {
            include_bytes!(env!("NOS_CALCULATOR_ELF"))
        }
        VOLUME => VOLUME_SERVICE_ELF,
        #[cfg(all(
            feature = "test-window-session-projects",
            not(feature = "test-window-session-projects-files")
        ))]
        MATERIAL => projects::PROBE_ELF,
        #[cfg(feature = "test-window-session-projects")]
        projects::SLOT => projects::ELF,
        #[cfg(feature = "test-window-session-documents")]
        n if documents::probe::ROLES.contains(&n) => documents::probe::ELF,
        #[cfg(any(
            not(feature = "test-window-session-projects"),
            feature = "test-window-session-projects-files"
        ))]
        MATERIAL => include_bytes!(env!("NOS_MATERIAAL_ELF")),
        COMP => include_bytes!(env!("NOS_WINDOW_COMPOSITOR_ELF")),
        #[cfg(feature = "test-window-session-console")]
        ENTRY => console::ELF,
        SOURCE => include_bytes!(env!("NOS_INPUT_SOURCE_ELF")),
        POLICY => include_bytes!(env!("NOS_INPUT_POLICY_ELF")),
        CALC => include_bytes!(env!("NOS_CALCULATOR_ELF")),
        #[cfg(all(
            feature = "native-window-session-net",
            not(feature = "native-window-session-recovery")
        ))]
        net::NET..=net::LAST => net::elf(slot),
        #[cfg(all(
            feature = "native-window-session-net",
            not(any(
                feature = "test-window-session-net-resolve",
                feature = "native-window-session-recovery"
            ))
        ))]
        BASE => include_bytes!(env!("NOS_IMAGE_VIEWER_ELF")),
        #[cfg(all(
            feature = "native-window-session-net",
            not(any(
                feature = "test-window-session-net-resolve",
                feature = "native-window-session-recovery"
            ))
        ))]
        n if n == BASE + 1 => include_bytes!(env!("NOS_TABLE_EDITOR_ELF")),
        #[cfg(all(
            feature = "native-window-session-net",
            not(any(
                feature = "test-window-session-net-resolve",
                feature = "native-window-session-recovery"
            ))
        ))]
        n if n == BASE + 2 => include_bytes!(env!("NOS_DIAGNOSTICS_HELP_ELF")),
        #[cfg(feature = "native-window-session-qsim")]
        qsim::SERVICE | qsim::CALLER => include_bytes!(env!("NOS_QSIM_JOB_ELF")),
        #[cfg(feature = "native-window-session-settings")]
        settings::SLOT => settings::ELF,
        _ => panic!("window manifest image outside fixed roles"),
    }
}
fn channel(e: &mut Engine, owner: u64, sender: u64) -> (u64, u64) {
    let root = e
        .create_endpoint(owner)
        .expect("preflighted window endpoint");
    let rx = e.derive(owner, root, RECV).unwrap();
    let tx = e.bootstrap_delegate(owner, root, sender, SEND).unwrap();
    e.close(owner, root).unwrap();
    (rx, tx)
}
/// ADR-U04-ASSIST-RIGHTS C5: the broker's PID never reaches the serial log.
fn shown_pid(s: &State, slot: usize) -> u64 {
    if slot == ASSIST_SLOT {
        0
    } else {
        s.processes[slot].pid
    }
}
fn close_recorded(e: &mut Engine, pid: u64, handle: u64) {
    match e.close(pid, handle) {
        Ok(()) | Err(Error::BadHandle) => {}
        Err(_) => fail(b"RECORDED_HANDLE_CLOSE"),
    }
}

const CLIENT_READ_ONLY: bool = cfg!(any(
    feature = "test-system-recover",
    feature = "test-window-session-readonly-mode"
));

/// The volume service with its disk ranges, the key service, and Files as their client.
fn storage(s: &State) {
    // Issue 1623: on a disk that also holds the update store, both grants lie in
    // the data partition. Without a range that can be trusted there is no grant,
    // so the service reports no storage and no process can reach the disk.
    let disk = crate::m2::disk();
    let data = disk.volume_range(m5::confirmed_drive(), 4 + volume::SECTORS);
    if disk != BootDisk::Unavailable {
        serial::write(match (disk, data) {
            (_, Some(_)) => b"DISK:CAPTURED\n",
            // The loader has written its reason.
            (BootDisk::Rejected, None) => b"DISK:REJECTED\n",
            // Another device than the recorded disk, or too few sectors.
            _ => b"DISK:REJECTED:MISMATCH\n",
        });
    }
    volume::link(s, data, 1);
    if RECOVERY {
        return; // No Key Service, and no app that reads files.
    }
    let [key, volume, app] = [KEY, VOLUME, MATERIAL].map(|i| s.processes[i].pid);
    let e = m4::engine();
    let entropy = e.create_entropy(key).unwrap();
    // Unconnected legacy key endpoints stay wholly within the key principal.
    let unused_key_ingress = |e: &mut Engine| {
        let root = e.create_endpoint(key).unwrap();
        let rx = e.derive(key, root, RECV).unwrap();
        e.close(key, root).unwrap();
        rx
    };
    // K1 (B02 route #610): with the key-state feature the volume principal is
    // the only KEY1 client. It holds the sole SEND on the domain-0 ingress and
    // receives the replies; the Key Service accepts only the kernel-stamped
    // sender named in its word 160. Without the feature nothing changes.
    let keystate = cfg!(feature = "native-window-session-keystate");
    let (key_ingress, volume_key_send) = if keystate {
        let (ingress, send) = channel(e, key, volume);
        (ingress, Some(send))
    } else {
        (unused_key_ingress(e), None)
    };
    let key_other = unused_key_ingress(e);
    let (key_reply, volume_key_receive) = if keystate {
        let (receive, reply) = channel(e, volume, key);
        (reply, Some(receive))
    } else if cfg!(feature = "test-window-session-projects") {
        (0, None) // `projects::manifest` connects the reply to its client.
    } else {
        let unused_reply = e.create_endpoint(key).unwrap();
        let _unused_receive = e.derive(key, unused_reply, RECV).unwrap();
        let reply = e.derive(key, unused_reply, SEND).unwrap();
        e.close(key, unused_reply).unwrap();
        (reply, None)
    };
    for (at, value) in [
        (32, 1),
        (48, entropy),
        (56, key_ingress),
        (80, key_other),
        (88, key_reply),
        (160, if keystate { volume } else { app }),
        (176, key),
    ] {
        put(s, KEY, at, value);
    }
    // Volume words 96/136 are unused by the volume service today (R2-S reads them).
    if let (Some(send), Some(receive)) = (volume_key_send, volume_key_receive) {
        put(s, VOLUME, 96, send);
        put(s, VOLUME, 136, receive);
    }
    put(s, MATERIAL, 112, u64::from(CLIENT_READ_ONLY));
    // Read both mode words back from the live process images, not from the
    // manifest constants. Material refuses a word 112 above 1 at bootstrap.
    #[cfg(feature = "test-window-session-readonly-mode")]
    {
        let client = word(s, MATERIAL, 112);
        let service = word(s, VOLUME, 120);
        print_number(b"WINDOW:CLIENT_MODE:MATERIAL_READ_ONLY:", client);
        print_number(b"WINDOW:CLIENT_MODE:SERVICE_READ_ONLY:", service);
        require(client == 1 && service == 1, b"READONLY_MODE_BOOTSTRAP");
        serial::write(b"WINDOW:CLIENT_MODE:BOOTSTRAP:PASS\n");
    }
}

/// Never KILL: init may learn that an app ended, not end it.
fn observe_app(e: &mut Engine, init: u64, pid: u64) -> u64 {
    let observe = e.create_process_with(init, pid, OBSERVE).unwrap();
    require(
        e.check_process(init, observe, OBSERVE).is_ok()
            && e.check_process(init, observe, KILL).is_err(),
        b"APP_PROCESS_RIGHTS",
    );
    observe
}
/// Where init finds the control endpoint and the PID of the app at this place.
fn init_words(place: usize) -> (u64, u64) {
    match place {
        0 => (56, 80),
        1 => (64, 88),
        _ => {
            let extra = (place as u64 - 2) * 8;
            (INIT_EXTRA_CONTROL + extra, INIT_EXTRA_PID + extra)
        }
    }
}
/// The part of the startup page of an app that every start gets.
fn app_page(s: &State, place: usize, registry: u64, control: u64) {
    let slot = APPS[place];
    for (at, value) in [
        (32, 1),
        (88, registry),
        (96, control),
        (176, s.processes[slot].pid),
        (184, s.processes[INIT].pid),
        (648, 0),
        (656, 1),
        (
            664,
            u64::from(cfg!(feature = "native-window-session-probe")),
        ),
    ] {
        put(s, slot, at, value);
    }
}
/// The link of a living app with the running compositor, from the kernel's own record.
fn app_picture(s: &State, place: usize) {
    let r = runtime();
    let handles = r.app_graphics[place];
    for (at, value) in [
        (544, handles[0]),
        (552, handles[1]),
        (560, r.pids[0]),
        (568, r.surface_epoch),
        (576, handles[2]),
        (584, handles[3]),
        (592, r.pids[0]),
        (600, r.input_epoch),
        (608, place as u64 + 1),
        (616, display_scale()),
        (648, 0),
        (656, 1),
        (
            664,
            u64::from(cfg!(feature = "native-window-session-probe")),
        ),
    ] {
        put(s, APPS[place], at, value);
    }
}
fn app_authority(place: usize) {
    let r = runtime();
    let (pid, e) = (r.app_pids[place], m4::engine());
    for handle in r.app_graphics[place].into_iter().filter(|h| *h != 0) {
        require(
            e.check_display(pid, handle).is_err()
                && e.check_input(pid, handle).is_err()
                && e.check_entropy(pid, handle).is_err()
                && e.check_network(pid, handle).is_err()
                && e.check_block(pid, handle, BLOCK_READ).is_err()
                && e.check_launch(pid, handle).is_err(),
            b"APP_AUTHORITY",
        );
    }
}
fn display_scale() -> u64 {
    let geometry = crate::framebuffer::descriptor();
    // shortcut: the 200% preference comes from the hidpi profile; it moves to
    // the user's display setting once Settings stores one.
    let preferred = if cfg!(feature = "native-window-session-hidpi") {
        2
    } else {
        1
    };
    kernel_core::display::display_scale(geometry.width, geometry.height, preferred)
}

/// Scheduling only: INIT validates the group and queues GO before publishing 440.
/// No app READY is required for GO. Never inspect a dead or replaced INIT page.
#[cfg(not(feature = "native-smp-m3"))]
pub(super) fn initial_apps_ready(s: &State) -> bool {
    let pid = runtime().init_pid;
    if pid == 0 {
        return true; // No window-session manifest is active.
    }
    let init = &s.processes[INIT];
    init.pid == pid
        && !matches!(init.status, Status::Dead | Status::Dying)
        && word(s, INIT, 440) == 1
}
#[cfg(not(feature = "native-smp-m3"))]
pub(super) fn initial_app_admitted(slot: usize, selected: u64, go: bool) -> bool {
    !APPS.contains(&slot) || !RECOVERY && (selected != 0 || go)
}
pub(super) fn manifest(s: &mut State) {
    require(!RECOVERY || !installer::installing(), b"RECOVERY_MEDIUM");
    require(
        s.amount == MAX
            && s.processes[..SLOTS]
                .iter()
                .enumerate()
                .all(|(slot, p)| (p.status != Status::Dead) == installer::starts(slot)),
        b"BOOT_PROCESSES",
    );
    let [init, app, calc] = [INIT, MATERIAL, CALC].map(|i| s.processes[i].pid);
    #[cfg(not(feature = "native-smp-m3"))]
    {
        runtime().init_pid = init;
    }
    let e = m4::engine();
    // Engine identities are monotonic. Register the whole boot manifest in
    // slot/PID order before any role-specific grants, including NET before
    // additional apps and the optional C4 clients. The ASSIST broker (last,
    // highest PID) registers into its FIXTURE session instead.
    for (slot, p) in s.processes[..SLOTS - usize::from(ASSIST_SLOT < SLOTS)]
        .iter()
        .enumerate()
    {
        if installer::starts(slot) {
            e.register(p.pid).unwrap();
        }
    }
    #[cfg(feature = "test-window-session-assist")]
    assist::manifest(s, e);
    let pids = APPS.map(|slot| s.processes[slot].pid);
    runtime().app_pids = pids;
    // An app that this start leaves out is an app that has ended.
    let count = installer::app_count();
    for ended in &mut runtime().app_ends[count..] {
        *ended = 1;
    }
    let registry_root = e.create_endpoint(init).unwrap();
    let registry = e.derive(init, registry_root, RECV).unwrap();
    // Retain the manifest root only in init for replacement group delegations.
    let app_registry: [u64; APP_COUNT] = core::array::from_fn(|i| {
        if i >= count {
            return 0;
        }
        e.bootstrap_delegate(init, registry_root, pids[i], SEND)
            .unwrap()
    });
    let (material_control, init_material) = channel(e, app, init);
    let (calc_control, init_calc) = channel(e, calc, init);
    let extra_controls: [(u64, u64); EXTRA_APPS] = core::array::from_fn(|i| {
        if 2 + i >= count {
            return (0, 0);
        }
        channel(e, pids[2 + i], init)
    });
    let app_controls: [u64; APP_COUNT] = core::array::from_fn(|i| match i {
        0 => material_control,
        1 => calc_control,
        _ => extra_controls[i - 2].0,
    });
    // One OBSERVE-only leaf per app, never KILL: init may learn that an app
    // ended, not end it.
    let app_processes: [u64; APP_COUNT] = core::array::from_fn(|i| {
        if i >= count {
            return 0;
        }
        observe_app(e, init, pids[i])
    });
    runtime().app_process = app_processes;
    runtime().app_control = core::array::from_fn(|i| match i {
        0 => init_material,
        1 => init_calc,
        _ => extra_controls[i - 2].1,
    });
    if installer::installing() {
        installer::manifest(s);
    } else {
        storage(s);
    }
    // Both took the engine themselves: take it again, never keep it across them.
    let e = m4::engine();
    for index in 0..count {
        app_page(s, index, app_registry[index], app_controls[index]);
    }
    let launch = e.create_launch(init, GROUP_IMAGE).unwrap();
    let process = e.create_process(init, s.processes[COMP].pid).unwrap();
    runtime().registry_root = registry_root;
    runtime().group_launch = launch;
    runtime().compositor_process = process;
    for (at, value) in [
        (32, u64::from_le_bytes(*b"WININIT1")),
        (40, 1),
        (48, registry),
        (136, launch),
        (144, process),
        (152, registry_root),
        (176, count as u64),
    ] {
        put(s, INIT, at, value);
    }
    for index in 0..count {
        let (control, pid) = init_words(index);
        put(s, INIT, control, runtime().app_control[index]);
        put(s, INIT, pid, pids[index]);
        let process = INIT_APP_PROCESS + index as u64 * 8;
        put(s, INIT, process, runtime().app_process[index]);
    }
    // WININIT1 word 160 belongs only to init. This profile has neither the
    // POWER_OFF nor SUSPEND syscall. The kernel retains the final S5 decision.
    #[cfg(feature = "native-window-session-keylock")]
    {
        let power = e.create_power(init).unwrap();
        let invalid = capability_core::Error::Invalid;
        require(
            e.derive(init, power, capability_core::POWER) == Err(invalid)
                && e.bootstrap_delegate(init, power, app, capability_core::POWER) == Err(invalid)
                && e.check_delegation(init, power, capability_core::POWER) == Err(invalid)
                && e.create_power(init).is_err(),
            b"POWER_DELEGATION",
        );
        put(s, INIT, 160, power);
    }
    #[cfg(feature = "native-window-session-qsim")]
    qsim::manifest(s, registry_root);
    #[cfg(feature = "native-window-session-settings")]
    if !installer::installing() {
        settings::manifest(s);
        settings::report_previous(s);
        #[cfg(all(
            feature = "native-window-session-net",
            not(feature = "test-window-session-net-resolve")
        ))]
        {
            documents::manifest(s);
        }
    }
    #[cfg(feature = "test-window-session-projects")]
    projects::manifest(s);
    #[cfg(feature = "native-key-gates")]
    keys::manifest(s);
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    if !installer::installing() {
        // Projects and key setup may replace client reply handles before M3 starts.
        volume::hold(s, 1);
    }
    // The product gate asserts the loader's selected mode, so a fallback to
    // another approved mode can never pass silently. Printed once here, after
    // the boot handoff (runners refuse loader output before it) and outside
    // construct_group, which a compositor restart runs again.
    #[cfg(feature = "native-window-session-net")]
    {
        let geometry = crate::framebuffer::descriptor();
        print_number(b"WINDOW:DISPLAY:WIDTH:", u64::from(geometry.width));
        print_number(b"WINDOW:DISPLAY:HEIGHT:", u64::from(geometry.height));
    }
    construct_group(s);
    if !installer::installing() {
        #[cfg(feature = "native-window-session-net")]
        if !RECOVERY {
            net::start(s, net::EPOCH).unwrap();
        }
        #[cfg(feature = "native-sign-in")]
        sign_in::manifest(s);
        services::manifest(s);
    }
    require(m4::engine().check_invariants(), b"MANIFEST_ENGINE");
    if EXTRA_APPS + SETTINGS_LINK > 0 {
        // Measured capacity after the full manifest (#614 c7582210881): the
        // group restart reserve must still be free beside the live group.
        let e = m4::engine();
        let free = [
            e.available_processes(),
            e.available_process_objects(),
            e.available_endpoints(),
            e.available_nodes(),
        ];
        print_number(b"WINDOW:CAPACITY:PROCESSES_FREE:", free[0] as u64);
        print_number(b"WINDOW:CAPACITY:PROCESS_OBJECTS_FREE:", free[1] as u64);
        print_number(b"WINDOW:CAPACITY:ENDPOINTS_FREE:", free[2] as u64);
        print_number(b"WINDOW:CAPACITY:NODES_FREE:", free[3] as u64);
        require(
            free[1] >= 1 && free[2] >= GROUP_ENDPOINTS && free[3] >= GROUP_NODES,
            b"APP_CAPACITY",
        );
    }
    runtime().baseline = s.free_count()
        + s.processes[..SLOTS]
            .iter()
            .filter(|p| p.status != Status::Dead)
            .map(|p| {
                p.count + p.kernel_frames.len() + p.paging.as_ref().unwrap().owned_table_count()
            })
            .sum::<usize>();
    runtime().kernel_tables = s.kernel.owned_table_count();
    #[cfg(feature = "native-key-gates")]
    system::lock_at_boot(s);
    // The TPM window stays supervisor-only in every process (fail-stop: isolation, not a TPM fault).
    #[cfg(feature = "tpm-crb-core")]
    super::tpm_fixture::manifest(s);
    serial::write(b"WINDOW:MANIFEST:PASS\n");
    #[cfg(feature = "test-window-session-assist")]
    assist::verify(s);
}

/// All group leaves are created from manifest roots. Only the compositor has
/// display/raw-policy access; apps share the ingress object but have separate
/// leaf handles and private reply endpoints. Real sender PIDs select clients.
fn construct_group(s: &State) {
    let r = *runtime();
    let init = s.processes[INIT].pid;
    let [comp, source, policy] = [COMP, SOURCE, POLICY].map(|slot| s.processes[slot].pid);
    let apps = r.app_pids;
    let e = m4::engine();
    let registry = [comp, source, policy].map(|pid| {
        e.bootstrap_delegate(init, r.registry_root, pid, SEND)
            .unwrap()
    });
    let root = e.create_endpoint(comp).unwrap();
    let ingress = e.derive(comp, root, RECV).unwrap();
    // Init can hand exactly this right on, to an app that starts again (window_reopen.rs).
    let control = e
        .bootstrap_delegate(comp, root, init, SEND | capability_core::TRANSFER)
        .unwrap();
    let app_sends: [[u64; 2]; APP_COUNT] = core::array::from_fn(|index| {
        if r.app_ends[index] != 0 {
            return [0; 2];
        }
        let pid = apps[index];
        [
            e.bootstrap_delegate(comp, root, pid, SEND).unwrap(),
            e.bootstrap_delegate(comp, root, pid, SEND).unwrap(),
        ]
    });
    e.close(comp, root).unwrap();
    let app_replies: [[(u64, u64); 2]; APP_COUNT] = core::array::from_fn(|index| {
        if r.app_ends[index] != 0 {
            [(0, 0); 2]
        } else {
            let pid = apps[index];
            [channel(e, pid, comp), channel(e, pid, comp)]
        }
    });
    let (source_rx, source_tx) = channel(e, policy, source);
    let (source_reply_rx, source_reply_tx) = channel(e, source, policy);
    let (focus_rx, focus_tx) = channel(e, policy, comp);
    let (focus_reply_rx, focus_reply_tx) = channel(e, comp, policy);
    let (lifecycle_rx, unused_lifecycle_tx) = channel(e, policy, init);
    // The role contract reserves this RX; init has no lifecycle RPC. Avoid
    // leaking an invalidated SEND leaf in init on every replacement.
    e.close(init, unused_lifecycle_tx).unwrap();
    #[cfg(not(feature = "test-window-session-console"))]
    let (lowlevel_rx, lowlevel_tx) = channel(e, policy, comp);
    #[cfg(feature = "test-window-session-console")]
    let (lowlevel_rx, [lowlevel_tx, entry_tx]) =
        console::shared(e, policy, [comp, s.processes[ENTRY].pid]);
    let (lowlevel_reply_rx, lowlevel_reply_tx) = channel(e, comp, policy);
    let display = e.create_display(comp).unwrap();
    let input = e.create_input(source).unwrap();
    let geometry = crate::framebuffer::descriptor();
    let scale = display_scale();
    print_number(b"WINDOW:SCALE:", scale);
    runtime().pids = GROUP.map(|slot| s.processes[slot].pid);
    runtime().compositor_control = control;
    for index in 0..installer::app_count() {
        runtime().app_graphics[index] = [
            app_sends[index][0],
            app_replies[index][0].0,
            app_sends[index][1],
            app_replies[index][1].0,
        ];
        runtime().app_replies[index] = app_replies[index].map(|(_, reply)| reply);
        // An ended process has no mapped startup page. Retain its slot and
        // identity for the new compositor, but never touch or recreate it.
        if r.app_ends[index] == 0 {
            app_picture(s, index);
        }
        app_authority(index);
        let at = 160 + index as u64 * 64;
        for (offset, value) in [
            (0, apps[index]),
            (8, app_replies[index][0].1),
            (16, app_replies[index][1].1),
            (24, r.surface_epoch),
            (32, r.input_epoch),
            (40, index as u64 + 1),
            (48, u64::from(r.app_ends[index])),
            (56, 0),
        ] {
            put(s, COMP, at + offset, value);
        }
    }
    for (at, value) in [
        (32, u64::from_le_bytes(*b"WINCOMP1")),
        (40, r.generation),
        (48, display),
        (56, ingress),
        (64, focus_tx),
        (72, focus_reply_rx),
        (80, policy),
        (88, r.input_epoch),
        (96, lowlevel_tx),
        (104, lowlevel_reply_rx),
        (112, registry[0]),
        (120, init),
        (128, comp),
        (136, scale),
    ] {
        put(s, COMP, at, value);
    }
    // App records stay at 160 + 64 * index; with app slots, word 144 carries
    // their count (today's compositor requires 144 and the words after the
    // second record to be zero, so only the app-slot profile writes them).
    if EXTRA_APPS > 0 {
        put(s, COMP, 144, installer::app_count() as u64);
    }
    #[cfg(feature = "native-window-session-settings")]
    {
        // One endpoint for the messages of all services; the sender tells them apart.
        let answers = e.create_endpoint(comp).unwrap();
        settings::link(s, comp, answers, r.generation);
        #[cfg(feature = "test-window-session-projects")]
        projects::link(s, comp, answers, r.generation);
        #[cfg(feature = "native-sign-in")]
        sign_in::link(s, comp, answers);
        #[cfg(feature = "native-sign-in")]
        reader::observer(s, comp);
        // The links took the engine themselves.
        m4::engine().close(comp, answers).unwrap();
    }
    #[cfg(feature = "test-window-session-assist")]
    assist::link(s, m4::engine(), comp);
    installer::link(s, comp, r.generation);
    for (at, value) in [
        (32, u64::from_le_bytes(*b"NOSISRC1")),
        (40, r.generation),
        (48, input),
        (56, source_tx),
        (64, source_reply_rx),
        (72, policy),
        (80, r.input_epoch),
        (88, registry[1]),
        (96, init),
    ] {
        put(s, SOURCE, at, value);
    }
    for (at, value) in [
        (32, u64::from_le_bytes(*b"NOSIPOL1")),
        (40, r.generation),
        (48, source_rx),
        (56, focus_rx),
        (64, lifecycle_rx),
        (72, lowlevel_rx),
        (80, source),
        (88, comp),
        (96, init),
        (104, r.input_epoch),
        (112, u64::from(geometry.width)),
        (120, u64::from(geometry.height)),
        (128, source_reply_tx),
        (136, focus_reply_tx),
        (144, registry[2]),
        (152, registry[2]),
        (160, 1),
        (168, 100),
        (176, comp),
        (184, lowlevel_reply_tx),
    ] {
        put(s, POLICY, at, value);
    }
    #[cfg(feature = "test-window-session-console")]
    console::start(
        s,
        [focus_rx, focus_reply_rx, lowlevel_rx, lowlevel_reply_rx],
        entry_tx,
    );
    for (at, value) in [
        (40, r.generation),
        (72, control),
        (96, comp),
        (104, source),
        (112, policy),
        (120, r.surface_epoch),
        (128, r.input_epoch),
        (144, r.compositor_process),
    ] {
        put(s, INIT, at, value);
    }
}

/// Only the exact manifest init + its typed group Launch and dead current
/// compositor Process can request replacement. Old/stale/foreign caps never
/// select a PID, slot, image, root or app channel. All rejection is read-only.
pub(super) fn restart(s: &mut State, slot: usize, a: [u64; 6]) -> (i64, u64) {
    // The reader of a screen that ended goes first: its place counts for the new group. This
    // follows the state of the session, as each tick does, and not what is asked here.
    #[cfg(feature = "native-sign-in")]
    reader::follow(s);
    match restart_checked(s, slot, a) {
        Ok(cap) => (0, cap),
        Err(code) => (code, 0),
    }
}
fn restart_checked(s: &mut State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    let r = *runtime();
    let init = s.processes[INIT].pid;
    if slot != INIT || s.processes[INIT].status == Status::Dead || r.init_done {
        return Err(-5);
    }
    match a[2] {
        2 => return services::restart(s, a),
        3 if cfg!(feature = "native-key-gates") => return services::restart(s, a),
        4 => return reopen::restart(s, a),
        _ => {}
    }
    let authority = retirement::Authority::<APP_COUNT> {
        init,
        launch: r.group_launch,
        image: GROUP_IMAGE,
        process: r.compositor_process,
        compositor: r.pids[0],
        apps: core::array::from_fn(|i| (r.app_pids[i], r.app_graphics[i])),
        gated: false,
    };
    let e = m4::engine();
    let phase = retirement::authorize(e, init, &authority, a)?;
    if s.processes[COMP].status != Status::Dead {
        return Err(-9);
    }
    if APPS.iter().enumerate().any(|(i, slot)| {
        let status = s.processes[*slot].status;
        if r.app_ends[i] == 0 {
            matches!(status, Status::Dead | Status::Dying)
                || s.processes[*slot].pid != r.app_pids[i]
        } else {
            status != Status::Dead
        }
    }) || GROUP[1..].iter().enumerate().any(|(i, slot)| {
        // Their own end may be the reason for the replacement.
        s.processes[*slot].status != Status::Dead && s.processes[*slot].pid != r.pids[i + 1]
    }) {
        return Err(-9);
    }
    if phase == retirement::Phase::Retire {
        retirement::retire(e, &authority)?;
        runtime().presentation_retired = true;
        print_number(b"WINDOW:PRESENTATION_RETIRED:", r.generation);
        return Ok(0);
    }
    // Init issues this phase after the pause answers, or without those that do not
    // come in time: every living app loses its old handles here either way.
    // Requiring the prior retirement prevents a blocked old RPC from keeping
    // its caller from ever reaching the control handler.
    if !r.presentation_retired {
        return Err(-9);
    }
    services::permit_group(s.ticks)?;
    e.check_delegation(init, r.registry_root, SEND)
        .map_err(|v| v.code())?;
    let generation = r.generation.checked_add(1).ok_or(-7)?;
    let surface_epoch = r.surface_epoch.checked_add(1).ok_or(-7)?;
    let input_epoch = r.input_epoch.checked_add(1).ok_or(-7)?;
    let mut next = s.next_pid;
    let mut frames = 0usize;
    for role in GROUP {
        let (_, after) = user::issue_pid(next).map_err(|_| -7)?;
        next = after;
        let parsed = user::parse(process_elf(role)).unwrap_or_else(|_| fail(b"EMBEDDED_IMAGE"));
        frames = frames
            .checked_add(parsed.pages + SPAWN_FRAME_MARGIN)
            .ok_or(-7)?;
    }
    // These end below, before their successors start.
    let leaving = GROUP[1..]
        .iter()
        .filter(|role| s.processes[**role].status != Status::Dead)
        .count();
    if s.free_count() < frames
        || e.available_processes() + leaving < GROUP.len()
        || e.available_process_objects() < 1
        || e.available_endpoints() < GROUP_ENDPOINTS
        || e.available_nodes() < GROUP_NODES
        || e.available_slots(init) < 3
        || !e.can_create_display_after_exit(r.pids[0])
        || !display::can_bind_fresh()
        || !e.can_create_input_after_exit(r.pids[1])
        || CONSOLE && !e.can_create_display_after_exit(r.pids[GROUP.len() - 1])
        || APPS.iter().enumerate().any(|(i, slot)| {
            if r.app_ends[i] != 0 {
                return false;
            }
            let pid = s.processes[*slot].pid;
            e.available_slots(pid) < 4
                || !e.can_create_owned_endpoints_after_closing(pid, &r.app_graphics[i], 2, &r.pids)
        })
        || !relink_ready(s, &r.pids)
    {
        return Err(-7);
    }
    // Commit. Fresh identities/epochs are written only after all old group
    // objects are closed. Ordinary allocation failures after complete preflight
    // are kernel bugs and stop the VM; no partial success escapes to init.
    let fault = services::fault(s, a[1]);
    let outcome = services::record_group(s.ticks);
    for role in GROUP.into_iter().skip(1) {
        if s.processes[role].status == Status::Dead {
            continue;
        }
        let pid = s.processes[role].pid;
        m4::engine().process_died(pid, PROCESS_KILLED, 0);
        s.processes[role].status = Status::Dying;
        s.cleanup(role);
    }
    let e = m4::engine();
    for (i, role) in APPS.into_iter().enumerate() {
        if r.app_ends[i] != 0 {
            continue;
        }
        for handle in r.app_graphics[i] {
            close_recorded(e, s.processes[role].pid, handle);
        }
    }
    #[cfg(feature = "native-window-session-settings")]
    settings::unlink(s);
    installer::unlink(s);
    #[cfg(feature = "test-window-session-projects")]
    projects::unlink(s);
    #[cfg(feature = "native-sign-in")]
    sign_in::unlink(s);
    // The unlinks took the engine themselves: take it again.
    let e = m4::engine();
    close_recorded(e, init, r.compositor_control);
    close_recorded(e, init, r.compositor_process);
    for role in GROUP {
        s.spawn_process_from(role, process_elf(role));
        e.register(s.processes[role].pid).unwrap();
    }
    let process = e.create_process(init, s.processes[COMP].pid).unwrap();
    runtime().generation = generation;
    runtime().surface_epoch = surface_epoch;
    runtime().input_epoch = input_epoch;
    runtime().compositor_process = process;
    runtime().presentation_retired = false;
    // An end that was not handled yet belongs to the group that is gone.
    runtime().group_end = None;
    let cause = core::mem::replace(&mut runtime().group_cause, COMP);
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    {
        runtime().app_generations = [u64::MAX; 2];
        runtime().compositor_commits = u64::MAX;
        runtime().compositor_sample_tick = u64::MAX;
        runtime().compositor_activity = [u64::MAX; 14];
    }
    runtime().restarts = r
        .restarts
        .checked_add(1)
        .unwrap_or_else(|| fail(b"RESTART_COUNTER"));
    construct_group(s);
    #[cfg(feature = "tpm-crb-core")]
    super::tpm_fixture::manifest(s);
    require(m4::engine().check_invariants(), b"RESTART_ENGINE");
    s.audit();
    let ended = match cause {
        SOURCE => ServiceIdentity::Input,
        POLICY => ServiceIdentity::Policy,
        _ => ServiceIdentity::Compositor,
    };
    services::report(s, ended, fault, outcome);
    print_number(b"WINDOW:RESTART_GENERATION:", generation);
    print_number(b"WINDOW:COMPOSITOR_PID:", s.processes[COMP].pid);
    Ok(process)
}

fn record_app_end(_s: &State, slot: usize, kind: u8) {
    if slot == VOLUME && installer::installing() {
        return installer::ended(_s);
    }
    #[cfg(feature = "test-window-session-projects")]
    if slot == projects::SLOT {
        return projects::ended(_s);
    }
    #[cfg(feature = "native-window-session-settings")]
    if slot == settings::SLOT {
        return settings::ended(_s);
    }
    if let Some(index) = APPS.iter().position(|candidate| *candidate == slot) {
        runtime().app_ends[index] = kind;
        // State::cleanup follows the observer and closes all process-owned
        // authority. Restart also requires Status::Dead and an unregistered
        // Engine identity before accepting this ended-slot record.
        runtime().app_graphics[index] = [0; 4];
    }
}

/// U04 S3: session.rs reports every dispatched session call here.
#[cfg(feature = "test-window-session-assist")]
pub(super) fn assist_seen(
    s: &State,
    slot: usize,
    number: u64,
    args: [u64; 6],
    rax: i64,
    record: [u64; 5],
) {
    assist::seen(s, slot, number, args, rax, record);
}
/// The reader of the screen went away by itself: nothing else stops, and no line of the
/// product says so (ADR-U04-ASSIST-RIGHTS C5).
fn reader_left(s: &State, slot: usize, how: u8, code: u64) -> bool {
    if slot != ASSIST_SLOT || !cfg!(feature = "native-sign-in") {
        return false;
    }
    #[cfg(feature = "native-sign-in")]
    reader::gone(s, how, code);
    #[cfg(feature = "test-window-session-sign-in")]
    serial::write(b"WINDOW:READER:ENDED\n");
    true
}
pub(super) fn observe_exit(s: &State, slot: usize, _: u64) {
    if reader_left(s, slot, PROCESS_EXITED, s.last_event.code) {
        return;
    }
    print_number(b"WINDOW:EXIT_SLOT:", slot as u64);
    print_number(b"WINDOW:EXIT_PID:", shown_pid(s, slot));
    print_number(b"WINDOW:EXIT_CODE:", s.last_event.code);
    print_number(b"WINDOW:EXIT_STEP:", word(s, slot, 240));
    #[cfg(all(
        feature = "test-window-session-projects",
        not(feature = "test-window-session-projects-files")
    ))]
    if slot == MATERIAL {
        projects::probe_exit(s);
    }
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    if let Some(index) = APPS[..2].iter().position(|candidate| *candidate == slot) {
        // Preserve the final complete app-reported snapshot in the serial
        // transcript before cleanup destroys its private pages.
        runtime().app_generations[index] = u64::MAX;
        snapshots(s);
    }
    m4::engine().process_died(s.processes[slot].pid, PROCESS_EXITED, s.last_event.code);
    match slot {
        INIT => {
            require(
                s.last_event.code == 0 && word(s, INIT, 504) == 1,
                b"INIT_EXIT",
            );
            runtime().init_done = true;
            runtime().stop_tick = s.ticks;
            // Cleanup scrubs and unmaps init's page right after this observer,
            // so the one read of its restart intent is here; poll acts on it
            // only after WINDOW:CLEANUP:PASS.
            #[cfg(not(any(
                feature = "native-window-session-probe",
                feature = "native-session-route",
                feature = "native-smp",
            )))]
            {
                runtime().restart_intent = word(s, INIT, INIT_RESTART_INTENT) == 1;
            }
        }
        // Product: an app may end on its own with any code; init reports it
        // to the compositor. Probe builds keep the strict check.
        slot if APPS.contains(&slot) => {
            require(s.last_event.code == 0 || APP_ENDS_SURVIVABLE, b"APP_EXIT");
            record_app_end(s, slot, if s.last_event.code == 0 { 1 } else { 2 });
        }
        VOLUME if installer::installing() => record_app_end(s, slot, 0),
        COMP => {} // Only init may decide whether/when to replace this group.
        slot if GROUP[1..].contains(&slot) && APP_ENDS_SURVIVABLE => {
            runtime().group_end = Some((slot, PROCESS_EXITED, s.last_event.code));
        }
        // Owner rule: a settings end degrades to local defaults, never a stop.
        #[cfg(feature = "native-window-session-settings")]
        settings::SLOT => record_app_end(s, slot, 0),
        #[cfg(feature = "test-window-session-projects")]
        projects::SLOT => record_app_end(s, slot, 0),
        _ => other_exit(s, slot),
    }
}
pub(super) fn observe_fault(s: &State, slot: usize, context: &[u64; 22], _: u64) {
    if reader_left(s, slot, PROCESS_FAULTED, context[15]) {
        return;
    }
    print_number(b"WINDOW:FAULT_SLOT:", slot as u64);
    print_number(b"WINDOW:FAULT_PID:", shown_pid(s, slot));
    print_number(b"WINDOW:FAULT_VECTOR:", context[15]);
    print_number(b"WINDOW:FAULT_RIP:", context[17]);
    // ProcessStatus::Faulted carries the vector, not the exception error code.
    m4::engine().process_died(s.processes[slot].pid, PROCESS_FAULTED, context[15]);
    require(survivable_fault(slot), b"CRITICAL_SERVICE_FAULT");
    record_app_end(s, slot, 2);
    record_group_end(slot, context[15]);
}
/// The product profile survives an app's own exit, fault or invalid return;
/// probe and session-route builds keep app ends fatal so their tests stay
/// strict. A service of the fixed table is replaced (window_services.rs), and
/// the input source and input policy are replaced with the compositor;
/// every other service fault stays critical.
const APP_ENDS_SURVIVABLE: bool = !cfg!(any(
    feature = "native-window-session-probe",
    feature = "native-session-route"
));
fn record_group_end(slot: usize, vector: u64) {
    if GROUP[1..].contains(&slot) {
        runtime().group_end = Some((slot, PROCESS_FAULTED, vector));
    }
}
/// The display group lives and ends together. Init only holds the compositor, so the
/// end of the input source or the input policy becomes the end of the compositor.
fn end_group(s: &mut State) {
    if let Some((slot, state, code)) = runtime().group_end.take() {
        if m4::engine().process_died(s.processes[COMP].pid, state, code) {
            runtime().group_cause = slot;
            s.processes[COMP].status = Status::Dying;
            s.cleanup(COMP);
        }
    }
}
/// The screen and init are made for at least two apps. A recovery environment gives them two
/// that never ran an instruction, and ends those as soon as both know them.
fn end_apps(s: &mut State) {
    if !RECOVERY || s.processes[INIT].status == Status::Dead || word(s, INIT, 440) != 1 {
        return;
    }
    for slot in [MATERIAL, CALC] {
        if s.processes[slot].status != Status::Dead {
            require(s.processes[slot].cpu_ticks == 0, b"RECOVERY_APP_RAN");
            record_app_end(s, slot, 1);
            let pid = s.processes[slot].pid;
            require(
                m4::engine().process_died(pid, PROCESS_EXITED, 0),
                b"RECOVERY_APP_END",
            );
            s.processes[slot].status = Status::Dying;
            s.cleanup(slot);
            print_number(b"RECOVERY:APP_LEFT_OUT:", slot as u64);
        }
    }
}
fn survivable_fault(slot: usize) -> bool {
    // The sign-in service is replaced (window_services.rs), or ends between the gates (TEST).
    #[cfg(any(feature = "test-window-session-key-gates", feature = "native-sign-in"))]
    if slot == AUTH_SLOT {
        return true;
    }
    if slot == VOLUME && installer::installing() {
        return true;
    }
    #[cfg(feature = "test-window-session-projects")]
    if slot == projects::SLOT {
        return APP_ENDS_SURVIVABLE;
    }
    #[cfg(feature = "native-window-session-settings")]
    if slot == settings::SLOT {
        return APP_ENDS_SURVIVABLE;
    }
    #[cfg(feature = "native-window-session-qsim")]
    if matches!(slot, qsim::SERVICE | qsim::CALLER) {
        return APP_ENDS_SURVIVABLE;
    }
    slot == COMP
        || services::survives(slot)
        || APP_ENDS_SURVIVABLE && (APPS.contains(&slot) || GROUP[1..].contains(&slot))
}
#[inline(always)]
fn relink_ready(_s: &State, _exiting: &[u64]) -> bool {
    if installer::installing() {
        return installer::can_relink(_s, _exiting);
    }
    #[cfg(feature = "native-window-session-settings")]
    return settings::can_relink(_s, _exiting);
    #[cfg(not(feature = "native-window-session-settings"))]
    true
}
/// Kernel return-layout validation rejected saved user registers before iret.
/// Classify this as a general-protection failure (13) for the typed process
/// ABI, while the distinct diagnostic identifies that no CPU exception ran.
pub(super) fn observe_invalid_return(s: &State, slot: usize) {
    if reader_left(s, slot, PROCESS_FAULTED, 13) {
        return;
    }
    print_number(b"WINDOW:INVALID_RETURN_SLOT:", slot as u64);
    print_number(b"WINDOW:INVALID_RETURN_PID:", shown_pid(s, slot));
    print_number(b"WINDOW:INVALID_RETURN_RIP:", s.last_event.rip);
    m4::engine().process_died(s.processes[slot].pid, PROCESS_FAULTED, 13);
    require(survivable_fault(slot), b"CRITICAL_INVALID_RETURN");
    record_app_end(s, slot, 2);
    record_group_end(slot, 13);
}

/// Diagnostic observations are app-reported counters, never authority, a
/// framebuffer oracle, or evidence that a task has succeeded. No text/keys are
/// copied. Only probe and session-route builds print these counters; the
/// normal product profile omits them.
#[cfg(any(
    feature = "native-window-session-probe",
    feature = "native-session-route",
    feature = "session-xhci-hid"
))]
fn snapshots(s: &State) {
    for (index, (slot, generation_at, prefix, fields)) in [
        (
            MATERIAL,
            624,
            b"WINDOW:MATERIAL:".as_slice(),
            &[
                (400, b"READY".as_slice()),
                (624, b"GEN"),
                (408, b"FRAMES"),
                (480, b"SAVE_ACKS"),
                (440, b"REVISION"),
                (448, b"SAVED_BYTES"),
                (456, b"SAVED_SUM"),
                (504, b"SCREEN"),
                (512, b"DIRTY"),
                (520, b"DRAFT_BYTES"),
                (528, b"DRAFT_SUM"),
                (536, b"OBJECT"),
                (632, b"SCALE"),
                (472, b"ERRORS"),
                (672, b"PROBES"),
                (680, b"BATCH_TICKS"),
            ][..],
        ),
        (
            CALC,
            456,
            b"WINDOW:CALCULATOR:".as_slice(),
            &[
                (400, b"READY".as_slice()),
                (456, b"GEN"),
                (408, b"FRAMES"),
                (464, b"EVALUATIONS"),
                (472, b"FAILURES"),
                (480, b"EXPRESSION_BYTES"),
                (680, b"EXPRESSION_SUM"),
                (488, b"CURRENT"),
                (504, b"CARET"),
                (512, b"ACTIVE"),
                (520, b"ANSWER_LOW"),
                (528, b"ANSWER_HIGH"),
                (536, b"HAS_ANSWER"),
                (632, b"SCALE"),
                (448, b"ERRORS"),
                (672, b"PROBES"),
            ][..],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if s.processes[slot].status == Status::Dead {
            continue;
        }
        let progress = [
            word(s, slot, 424),
            word(s, slot, if index == 0 { 464 } else { 440 }),
        ];
        if progress != runtime().input_progress[index] {
            runtime().input_progress[index] = progress;
            for (label, value) in [
                (b"KEYS".as_slice(), progress[0]),
                (b"INPUT_ACKS".as_slice(), progress[1]),
            ] {
                serial::write(prefix);
                serial::write(label);
                print_number(b":", value);
            }
        }
        if word(s, slot, 400) != 1 {
            continue;
        }
        let generation = word(s, slot, generation_at);
        if generation == runtime().app_generations[index] {
            continue;
        }
        runtime().app_generations[index] = generation;
        serial::write(prefix);
        serial::write(b"SNAPSHOT:BEGIN\n");
        let r = *runtime();
        for (label, value) in [
            (b"PID".as_slice(), s.processes[slot].pid),
            (b"SERVICE_GENERATION", r.generation),
            (b"SURFACE_EPOCH", r.surface_epoch),
            (b"INPUT_EPOCH", r.input_epoch),
        ] {
            serial::write(prefix);
            serial::write(label);
            print_number(b":", value);
        }
        for &(at, label) in fields {
            serial::write(prefix);
            serial::write(label);
            print_number(b":", word(s, slot, at));
        }
        serial::write(prefix);
        serial::write(b"SNAPSHOT:END\n");
    }
    if s.processes[COMP].status != Status::Dead && word(s, COMP, 400) == 1 {
        let commits = word(s, COMP, 416);
        let activity = [
            word(s, COMP, 424),
            word(s, COMP, 432),
            word(s, COMP, 440),
            word(s, COMP, 448),
            word(s, COMP, 456),
            // Completed Material/Calculator frames can finish on a RETAIN
            // without a commit, so they must trigger a sample themselves.
            word(s, COMP, 464),
            word(s, COMP, 480),
            word(s, COMP, 496),
            word(s, COMP, 504),
            word(s, COMP, 512),
            word(s, COMP, 520),
            word(s, COMP, 528),
            // #589: observational leaf-retirement mask (bit per app leaf).
            word(s, COMP, 536),
            // Drawn cursor role (cursor slice 6).
            word(s, COMP, 544),
        ];
        let previous = *runtime();
        if previous.compositor_sample_tick == u64::MAX
            || activity != previous.compositor_activity
            || (commits != previous.compositor_commits
                && s.ticks.saturating_sub(previous.compositor_sample_tick) >= 100)
        {
            runtime().compositor_commits = commits;
            runtime().compositor_sample_tick = s.ticks;
            runtime().compositor_activity = activity;
            serial::write(b"WINDOW:COMPOSITOR:SNAPSHOT:BEGIN\n");
            print_number(b"WINDOW:COMPOSITOR:GENERATION:", runtime().generation);
            print_number(b"WINDOW:COMPOSITOR:PID:", s.processes[COMP].pid);
            for (at, label) in [
                (416, b"WINDOW:COMPOSITOR:COMMITS:".as_slice()),
                (424, b"WINDOW:COMPOSITOR:INPUT:"),
                (432, b"WINDOW:COMPOSITOR:REJECTED:"),
                (440, b"WINDOW:COMPOSITOR:FOCUSED:"),
                (448, b"WINDOW:COMPOSITOR:MOVES:"),
                (456, b"WINDOW:COMPOSITOR:SWITCHES:"),
                (464, b"WINDOW:COMPOSITOR:MATERIAL:"),
                (480, b"WINDOW:COMPOSITOR:CALCULATOR:"),
                (488, b"WINDOW:COMPOSITOR:FATAL:"),
                (496, b"WINDOW:COMPOSITOR:POINTER_X:"),
                (504, b"WINDOW:COMPOSITOR:POINTER_Y:"),
                (512, b"WINDOW:COMPOSITOR:BUTTONS:"),
                (520, b"WINDOW:COMPOSITOR:SHELL:"),
                (528, b"WINDOW:COMPOSITOR:SHELL_READY:"),
                (536, b"WINDOW:COMPOSITOR:RETIRED:"),
                (544, b"WINDOW:COMPOSITOR:POINTER_ROLE:"),
            ] {
                print_number(label, word(s, COMP, at));
            }
            serial::write(b"WINDOW:COMPOSITOR:SNAPSHOT:END\n");
        }
    }
}
/// R02 soak evidence (#1036), product image only (same predicate as RES):
/// probe gates compare exact serial transcripts. Metadata of the newest
/// guest-confirmed Material save, after READY so the words are one published
/// set. App-reported words only, never authority; no name, content or content
/// fingerprint (B, #1035 c7581745213: an unkeyed FNV is guessable offline).
/// At most one record per sample tick; COUNT exposes coalesced acks.
fn save_ack(s: &State) {
    if cfg!(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "native-smp"
    )) || s.processes[MATERIAL].status == Status::Dead
        || word(s, MATERIAL, 400) != 1
    {
        return;
    }
    let pid = s.processes[MATERIAL].pid;
    let acks = word(s, MATERIAL, 480);
    let [last_pid, last] = runtime().save_ack;
    let last = if last_pid == pid { last } else { 0 };
    // High-water mark per PID: an app that lowers word 480 cannot retrigger records.
    runtime().save_ack = [pid, last.max(acks)];
    if acks > last {
        print_number(b"SAVE:ACK:COUNT:", acks);
        print_number(b"SAVE:ACK:OBJECT:", word(s, MATERIAL, 688));
        print_number(b"SAVE:ACK:LENGTH:", word(s, MATERIAL, 448));
    }
}
/// Non-content observation only. The app cannot choose its PID or the expected
/// storage incarnation, and this result grants no permission or IPC authority.
#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
fn files_state(s: &State, expected_pid: u64, epoch: u64) -> [u64; 5] {
    let app = &s.processes[MATERIAL];
    if matches!(app.status, Status::Dead | Status::Dying)
        || expected_pid == 0
        || app.pid != expected_pid
    {
        return [0, epoch, 0, 0, 0];
    }
    if epoch == 0
        || word(s, MATERIAL, 712) != epoch
        || word(s, MATERIAL, 704) != 1
        || word(s, MATERIAL, 400) != 1
    {
        return [app.pid, epoch, 0, 0, 0];
    }
    let screen = word(s, MATERIAL, 504);
    let generation = word(s, MATERIAL, 624);
    if screen == 0 || generation == 0 {
        return [app.pid, epoch, 0, 0, 0];
    }
    [app.pid, epoch, 1, screen, generation]
}

#[cfg(all(
    feature = "native-window-session-net",
    not(feature = "test-window-session-net-resolve")
))]
fn files_snapshot(s: &State) {
    let expected = if installer::installing() {
        0
    } else {
        runtime().app_pids[0]
    };
    let seen = files_state(s, expected, volume::epoch());
    if seen == runtime().files_state {
        return;
    }
    runtime().files_state = seen;
    serial::write(b"WINDOW:FILES:SNAPSHOT:BEGIN\n");
    for (name, value) in [
        b"PID".as_slice(),
        b"BINDING_EPOCH",
        b"READY",
        b"SCREEN",
        b"PRESENTED_GENERATION",
    ]
    .into_iter()
    .zip(seen)
    {
        serial::write(b"WINDOW:FILES:");
        serial::write(name);
        print_number(b":", value);
    }
    serial::write(b"WINDOW:FILES:SNAPSHOT:END\n");
}

pub(super) fn poll(s: &mut State) {
    // Before the brokers, which take a finished request off the pending list.
    #[cfg(feature = "test-window-session-net-recovery")]
    faults::poll(s);
    end_group(s);
    #[cfg(feature = "test-window-session-console")]
    console::poll(s);
    keyring::broker_tick(s);
    m5::broker_tick(s);
    installer::poll(s);
    #[cfg(feature = "native-window-session-net")]
    net::poll(s);
    #[cfg(feature = "usb-input")]
    input::poll(s);
    #[cfg(feature = "native-window-session-net")]
    silence::poll(s);
    #[cfg(feature = "native-window-session-net")]
    language::poll(s);
    #[cfg(feature = "native-window-session-settings")]
    settings::poll(s);
    #[cfg(feature = "native-sign-in")]
    {
        preferences::poll(s);
        reader::follow(s);
    }
    end_apps(s);
    #[cfg(feature = "test-window-session-sign-in")]
    sign_in::poll(s);
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    if !installer::installing() {
        volume::publish_ready(s);
        documents::poll(s);
    }
    #[cfg(feature = "test-window-session-projects")]
    projects::poll(s);
    #[cfg(feature = "test-window-session-projects-end")]
    projects::fault(s);
    #[cfg(feature = "test-window-session-projects-files-shell")]
    projects::disturb(s);
    #[cfg(feature = "native-key-gates")]
    system::settle(s);
    // Only a later kernel entry can observe m3_restore's verified stack scrub.
    #[cfg(feature = "native-window-session-keylock")]
    system::latch();
    #[cfg(feature = "test-window-session-key-gates")]
    key_gates::poll(s);
    #[cfg(any(
        feature = "test-window-session-sign-in",
        feature = "test-window-session-key-gates"
    ))]
    erased_stacks::poll(s);
    require(!s.unexpected, b"UNEXPECTED_EVENT");
    let r = *runtime();
    if r.sample_tick != s.ticks {
        runtime().sample_tick = s.ticks;
        #[cfg(any(
            feature = "native-window-session-probe",
            feature = "native-session-route",
            feature = "session-xhci-hid"
        ))]
        snapshots(s);
        save_ack(s);
        // WINCOMP1 requires a zero tail until the compositor signals readiness.
        // This advisory can prevent a premature stop, never authorize power.
        if !matches!(s.processes[COMP].status, Status::Dead | Status::Dying)
            && word(s, COMP, 472) == 1
        {
            put(s, COMP, 936, m5::storage_state());
        }
        // REL-05 section 9.1, HEALTH-LIST-2: every service has reported ready and
        // none is being recovered, the first frame is drawn, the volume serves.
        #[cfg(feature = "native-window-session-net")]
        if !installer::installing() && !RECOVERY {
            let up =
                |slot: usize| !matches!(s.processes[slot].status, Status::Dead | Status::Dying);
            let healthy = [INIT, COMP, VOLUME, net::NET].into_iter().all(up)
                && word(s, INIT, 440) == 1
                && word(s, INIT, 424) == 0
                && word(s, COMP, 472) == 1
                && word(s, net::NET, net::STARTED) == 1
                && word(s, VOLUME, 192) == 1
                // `foreign::Content::Unreadable`: the disk did not answer, so no trial passes.
                && word(s, VOLUME, 224) >> 8 & 0xff != 5;
            // Otherwise an update that turns the input of this computer off is kept, and nobody
            // can choose the old one (#1854). A keyboard that is not connected is no fault of it.
            let healthy = healthy && matches!(ps2::missing(), 0 | ps2::NOTHING_CONNECTED);
            // The same for an update that nobody can sign in to.
            #[cfg(feature = "native-sign-in")]
            let [healthy, person] = {
                let [works, person] = sign_in::trial(s);
                [healthy && works, person]
            };
            #[cfg(not(feature = "native-sign-in"))]
            let person = true;
            super::tpm_fixture::trial::observe(s.ticks, healthy, person);
        }
        // #1209: once the volume serves, report the probe outcome once and
        // keep a refused device free of writes and flushes on every poll.
        // Serving without a probe result would mean an unprobed mount.
        if !installer::installing() && volume::alive(s) && word(s, VOLUME, 192) == 1 {
            let report = word(s, VOLUME, 224);
            let foreign = report & 0xff;
            require(foreign == 1 || foreign == 2, b"FOREIGN_PROBE_MISSING");
            if foreign == 2 {
                volume::serves(report);
            }
            foreign_evidence(foreign, report, volume::submitted());
        }
        #[cfg(feature = "native-window-session-qsim")]
        qsim::observe(s);
        // TEST-only counts after the compositor has replaced its bootstrap words.
        #[cfg(feature = "test-window-session-net-recovery")]
        if !matches!(s.processes[COMP].status, Status::Dead | Status::Dying)
            && word(s, COMP, 528) == 1
        {
            let seen = [word(s, COMP, 424), word(s, COMP, 528)];
            if seen != r.recovery_display {
                runtime().recovery_display = seen;
                print_number(b"RECOVERY:INPUT:", seen[0]);
                print_number(b"RECOVERY:DISPLAY_READY:", seen[1]);
            }
        }
        if s.processes[INIT].status != Status::Dead {
            // Init gave up a shutdown: 2 and up is the place of the app that did not close in time.
            let late = word(s, INIT, 496);
            if late != r.last_late {
                runtime().last_late = late;
                if let Some(slot) = late.checked_sub(2).and_then(|i| APPS.get(i as usize)) {
                    print_number(b"WINDOW:APP_NOT_CLOSED:", *slot as u64);
                }
            }
            let mask = word(s, INIT, 400);
            let started = word(s, INIT, 440);
            let storage = volume::publication_state(s);
            let completed = word(s, INIT, 480);
            let bound = word(s, INIT, 432);
            if mask != r.last_mask
                || started != r.last_started
                || storage != r.last_storage
                || completed != r.last_recovery
                || bound != r.last_bound
            {
                runtime().last_mask = mask;
                runtime().last_started = started;
                runtime().last_storage = storage;
                runtime().last_recovery = completed;
                runtime().last_bound = bound;
                serial::write(b"WINDOW:INIT:SNAPSHOT:BEGIN\n");
                print_number(b"WINDOW:INIT_PID:", s.processes[INIT].pid);
                for (label, value) in [
                    (b"WINDOW:INITMASK:".as_slice(), mask),
                    (b"WINDOW:INIT_STARTED:", started),
                    (b"WINDOW:STORAGE_STATE:", storage),
                    (b"WINDOW:GENERATION:", word(s, INIT, 40)),
                    (b"WINDOW:RECOVERIES:", completed),
                    (b"WINDOW:REBIND_ACKS:", bound),
                ] {
                    print_number(label, value);
                }
                serial::write(b"WINDOW:INIT:SNAPSHOT:END\n");
                // Emit the current Files state after this new INIT observation,
                // even if Files itself completed its first frame earlier.
                #[cfg(all(
                    feature = "native-window-session-net",
                    not(feature = "test-window-session-net-resolve")
                ))]
                {
                    runtime().files_state = [u64::MAX; 5];
                }
            }
        }
        #[cfg(all(
            feature = "native-window-session-net",
            not(feature = "test-window-session-net-resolve")
        ))]
        files_snapshot(s);
        // FR-R02 readout for release verifier R: one sample per 1000 ticks of
        // the 100 Hz PIT (10 s). Product image only, by the S5 power-off
        // predicate below: probe gates compare exact serial transcripts.
        if !cfg!(any(
            feature = "native-window-session-probe",
            feature = "native-session-route",
            feature = "native-smp"
        )) && r.sample_tick != u64::MAX
            && s.ticks / 1000 != r.sample_tick / 1000
        {
            // Full frame-table scan once per sample; a cached counter would
            // need a hook in every Frames allocate/release path.
            let free = s.free_count() as u64;
            // The kernel keeps its page tables, and takes one more at the first use of
            // another 2 MiB. Without them a rise in use is a leak (#2350).
            let used = FRAME_COUNT as u64 - free - s.kernel.owned_table_count() as u64;
            for (slot, p) in s.processes[..s.amount].iter().enumerate() {
                // C5: no resource line names the ASSIST broker.
                if p.status == Status::Dead || slot == ASSIST_SLOT {
                    continue;
                }
                // Same per-process slot count that sums to WINDOW:LIVE_HANDLES.
                let handles = m4::engine()
                    .process_usage(p.pid)
                    .map_or(0, |usage| usage.handles);
                let mut line = serial::Line::new();
                line.push(b"RES:")
                    .decimal(s.ticks)
                    .push(b":")
                    .decimal(free)
                    .push(b":")
                    .decimal(used)
                    .push(b":")
                    .decimal(slot as u64)
                    .push(b":")
                    .decimal(p.pid)
                    .push(b":")
                    .decimal(p.cpu_ticks)
                    .push(b":")
                    .decimal(handles as u64)
                    .push(b"\n");
                serial::write(line.as_bytes());
            }
        }
    }
    if !r.init_done {
        return;
    }
    // The end of init asked for a wipe of this stack, which runs on the way back to ring 3.
    #[cfg(feature = "native-window-session-auth")]
    if system::wipe_waits() && s.ticks.saturating_sub(r.stop_tick) < 300 {
        return;
    }
    #[cfg(feature = "native-window-session-keylock")]
    require(
        (installer::installing() || system::erased()) && s.processes[KEY].status == Status::Dead,
        b"KEY_NOT_ERASED",
    );
    if APPS
        .iter()
        .any(|slot| s.processes[*slot].status != Status::Dead)
    {
        if s.ticks.saturating_sub(r.stop_tick) < 300 {
            return;
        }
        require(APP_ENDS_SURVIVABLE, b"APP_STOP_TIMEOUT");
        // Init is done, so the person went on without these. They end like the services below.
        for slot in APPS {
            if s.processes[slot].status != Status::Dead {
                m4::engine().process_died(s.processes[slot].pid, PROCESS_KILLED, 0);
                s.processes[slot].status = Status::Dying;
                s.cleanup(slot);
                print_number(b"WINDOW:APP_ENDED_AT_STOP:", slot as u64);
            }
        }
    }
    #[cfg(feature = "tpm-crb-core")]
    if !super::tpm_fixture::stopped(s.ticks) {
        return;
    }
    #[cfg(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "session-xhci-hid"
    ))]
    {
        runtime().compositor_sample_tick = u64::MAX;
        snapshots(s);
    }
    // After a LOCK `erased` was required above: no bytes for an ended process. A
    // request of a process that lives until the end does not hold the end up.
    let entropy_idle =
        cfg!(feature = "native-window-session-keylock") || keyring::broker_summary().2;
    let (submitted, completed, block_idle) = m5::broker_summary();
    if APP_ENDS_SURVIVABLE {
        // A failed disk does not keep the machine on: the compositor told the user (word
        // 936), unless it failed after that. Every runner takes this record for a failure.
        let storage = m5::storage_state();
        if storage == 0 {
            // A service wrote when the last app ended. The driver limits every request.
            return;
        }
        require(entropy_idle, b"BROKERS_NOT_IDLE");
        if storage != 1 || submitted != completed {
            serial::write(b"WINDOW:FAIL:DISK_REQUEST\n");
        }
    } else {
        require(
            entropy_idle && block_idle && submitted == completed,
            b"BROKERS_NOT_IDLE",
        );
    }
    // #1209: the probe must have run. 2 = not foreign; 1 = foreign, and then
    // the final counts show the unmarked volume was never flushed or written.
    // A mount that failed at startup (word 192 = 9) reports no outcome, and
    // then nothing was served, so the device must not have been written. A
    // mount flush carries no data and may have been submitted before the
    // failure.
    // Bits 8..24 carry the head and bits 24..40 the unclaimed-scope
    // classification, reported as given.
    // A service that ended and was not replaced reports nothing any more.
    // Nor does its replacement while that still mounts: the disk was probed at the start.
    if !installer::installing()
        && volume::alive(s)
        && (word(s, VOLUME, 32) == 1 || word(s, VOLUME, 192) != 0)
    {
        let report = word(s, VOLUME, 224);
        let foreign = report & 0xff;
        let submitted = volume::submitted();
        if word(s, VOLUME, 192) != 9 || foreign != 0 {
            require(foreign == 1 || foreign == 2, b"FOREIGN_PROBE_MISSING");
            foreign_evidence(foreign, report, submitted);
        } else {
            require(submitted[1] == 0, b"UNMOUNTED_DEVICE_WRITTEN");
        }
    }
    // Read the volume evidence words before the service is torn down.
    #[cfg(any(
        feature = "test-window-session-readonly",
        feature = "test-window-session-readonly-mode"
    ))]
    {
        require(
            s.processes[VOLUME].status != Status::Dead,
            b"READONLY_VOLUME_DEAD",
        );
        // Word 120 is read back from the live VOLUME image, not the manifest constant.
        let read_only = word(s, VOLUME, 120);
        let commits = word(s, VOLUME, 304);
        for (label, value) in [
            (b"WINDOW:VOLUME:READ_ONLY:".as_slice(), read_only),
            (b"WINDOW:VOLUME:REJECTED:", word(s, VOLUME, 352)),
            (b"WINDOW:VOLUME:COMMITS:", commits),
            (b"WINDOW:VOLUME:UNKNOWN:", word(s, VOLUME, 368)),
            (b"WINDOW:VOLUME:UNCERTAIN:", word(s, VOLUME, 376)),
            (b"WINDOW:BLOCK:WRITES:", submitted[1]),
            (b"WINDOW:BLOCK:FLUSHES:", submitted[2]),
        ] {
            print_number(label, value);
        }
        require(
            read_only == 1 && commits == 0 && submitted[1..] == [0, 0],
            b"READONLY_MUTATED",
        );
        // A client in EditMode::ReadOnly refuses mutations locally, so no
        // mutating request may reach the service. Block reads show that the
        // BLOCK_READ grant was actually exercised by the live service.
        #[cfg(feature = "test-window-session-readonly-mode")]
        {
            print_number(b"WINDOW:BLOCK:READS:", submitted[0]);
            require(
                word(s, VOLUME, 352) == 0 && submitted[0] > 0,
                b"READONLY_MODE_REQUESTS",
            );
            serial::write(b"WINDOW:CLIENT_MODE:READ_ONLY:PASS\n");
        }
    }
    #[cfg(feature = "native-window-session-net")]
    if !installer::installing() && !RECOVERY {
        net::finish(s);
    }
    #[cfg(feature = "native-window-session-qsim")]
    qsim::finish(s);
    #[cfg(feature = "native-window-session-settings")]
    settings::finish(s);
    #[cfg(feature = "test-window-session-projects")]
    projects::finish(s);
    #[cfg(feature = "test-window-session-assist")]
    assist::finish(s);
    for role in [
        COMP,
        SOURCE,
        POLICY,
        KEY,
        VOLUME,
        #[cfg(feature = "native-auth-signal")]
        AUTH_SLOT,
        #[cfg(feature = "test-window-session-console")]
        ENTRY,
    ] {
        if s.processes[role].status != Status::Dead {
            let pid = s.processes[role].pid;
            m4::engine().process_died(pid, PROCESS_KILLED, 0);
            s.processes[role].status = Status::Dying;
            s.cleanup(role);
        }
    }
    #[cfg(feature = "native-auth-tpm")]
    derivation::finish();
    let stats = m4::engine().stats();
    require(
        stats.processes == 0
            && stats.handles == 0
            && stats.queued_messages == 0
            && m4::engine().check_invariants(),
        b"ENGINE_CLEANUP",
    );
    let grown = s
        .kernel
        .owned_table_count()
        .checked_sub(r.kernel_tables)
        .unwrap();
    require(
        s.free_count().checked_add(grown) == Some(r.baseline),
        b"FRAME_CLEANUP",
    );
    print_number(b"WINDOW:RESTARTS:", r.restarts);
    print_number(b"WINDOW:LIVE_PROCESSES:", stats.processes as u64);
    print_number(b"WINDOW:LIVE_HANDLES:", stats.handles as u64);
    serial::write(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n");
    // Product images carry no isa-debug-exit device (R #995): power off through
    // the validated S5 plan once every process and broker is gone. Gate profiles
    // keep the raw-33 debug exit; a missing plan falls through to it as well.
    #[cfg(not(any(
        feature = "native-window-session-probe",
        feature = "native-session-route",
        feature = "native-smp"
    )))]
    {
        // SAFETY: Terminal path on the only CPU; power::off requires IF=0 so
        // nothing runs between its PM1 read and write.
        unsafe { core::arch::asm!("cli", options(nomem, nostack)) };
        #[cfg(feature = "automatic-reset")]
        crate::m2::session::end(boot_protocol::session::State::Ordered, b"");
        #[cfg(feature = "native-window-session-net")]
        super::m5::stop_nvme(r.restart_intent);
        if r.restart_intent {
            crate::m2::power::reset();
        }
        crate::m2::power::off();
    }
    serial::exit(0x10)
}

/// Exit of a slot outside the fixed roles. Only the C4 TEST profiles have
/// network slots that may exit (window_net.rs); otherwise it is critical.
#[inline(always)]
fn other_exit(_s: &State, _slot: usize) {
    #[cfg(feature = "native-window-session-qsim")]
    if matches!(_slot, qsim::SERVICE | qsim::CALLER) {
        require(_s.last_event.code == 0 || APP_ENDS_SURVIVABLE, b"QSIM_EXIT");
        return;
    }
    #[cfg(feature = "test-window-session-net-resolve")]
    if net::exit(_s, _slot) {
        return;
    }
    // TEST: AUTH ends during its last operation.
    #[cfg(feature = "test-window-session-auth-tpm")]
    if _slot == AUTH_SLOT && _s.last_event.code == 0 {
        return;
    }
    require(services::survives(_slot), b"CRITICAL_SERVICE_EXIT")
}

//! Local NAS acceptance manifest, not a network/E2EE or release manifest.
use super::*;
use capability_core::{
    BlockScope, Error, BLOCK_FLUSH, BLOCK_READ, BLOCK_WRITE, MAX_PROCESSES, MAX_SLOTS,
    PROCESS_EXITED, RECV, SEND, SESSION_ACTIVE, SESSION_ISSUE, SESSION_LOCKED, SESSION_OBSERVE,
};

// P04 box 1: the NAS (slot 0) is the bootstrap session issuer, so it registers
// before the administrator it binds; PIDs rise with the slot. Slots 0, 1 and 3
// load the same probe ELF, whose role is startup word 120.
const NAS: usize = 0;
const ADMIN: usize = 1;
const VOLUME: usize = 2;
const GUEST: usize = 3;
const RECOVER: bool = cfg!(feature = "test-system-nas-recover");
/// P04-T1 (LP-25): the NAS dies after evict's WRITE ACK, before its PURGE.
const INTERRUPT: bool = cfg!(feature = "test-system-nas-interrupt");
/// P04-T1: writable boot on the interrupted image; explicit history repair.
const REPAIR: bool = cfg!(feature = "test-system-nas-repair");
/// P02-T3: boot 1 stops the NAS after the guest's first commit and tells the
/// guest only after the exit; boot 2 recovers that disk writable.
const OFFLINE: bool = cfg!(feature = "test-system-nas-offline");
const RESUME: bool = cfg!(feature = "test-system-nas-resume");
/// P04 (LP-25) revoke window, TEST-only: the NAS dies after revoke's WRITE ACK,
/// before its history PURGE; the repair boot works on that exact image.
const REVOKE_INTERRUPT: bool = cfg!(feature = "test-system-nas-revoke-interrupt");
const REVOKE_REPAIR: bool = cfg!(feature = "test-system-nas-revoke-repair");
#[cfg(all(
    feature = "test-system-nas-revoke-interrupt",
    any(
        feature = "test-system-nas-revoke-repair",
        feature = "test-system-nas-recover",
        feature = "test-system-nas-interrupt",
        feature = "test-system-nas-repair",
        feature = "test-system-nas-offline",
        feature = "test-system-nas-resume",
        feature = "test-system-nas-fault-purge",
        feature = "test-system-nas-fault-commit"
    )
))]
compile_error!("test-system-nas-revoke-interrupt excludes every other NAS stage feature");
#[cfg(all(
    feature = "test-system-nas-revoke-repair",
    any(
        feature = "test-system-nas-recover",
        feature = "test-system-nas-interrupt",
        feature = "test-system-nas-repair",
        feature = "test-system-nas-offline",
        feature = "test-system-nas-resume",
        feature = "test-system-nas-revoke-interrupt",
        feature = "test-system-nas-fault-purge",
        feature = "test-system-nas-fault-commit"
    )
))]
compile_error!("test-system-nas-revoke-repair excludes every other NAS stage feature");
/// P04 box 5, TEST-only: on the passing offline image the volume service
/// answers the first PURGE (revoke's history purge) or the first COMMIT
/// (revoke's snapshot write) with `Io`, before any device or store access.
const FAULT_PURGE: bool = cfg!(feature = "test-system-nas-fault-purge");
const FAULT_COMMIT: bool = cfg!(feature = "test-system-nas-fault-commit");
#[cfg(all(
    feature = "test-system-nas-fault-purge",
    any(
        feature = "test-system-nas-fault-commit",
        feature = "test-system-nas-recover",
        feature = "test-system-nas-interrupt",
        feature = "test-system-nas-repair",
        feature = "test-system-nas-offline",
        feature = "test-system-nas-resume",
        feature = "test-system-nas-revoke-interrupt",
        feature = "test-system-nas-revoke-repair"
    )
))]
compile_error!("test-system-nas-fault-purge excludes every other NAS stage feature");
#[cfg(all(
    feature = "test-system-nas-fault-commit",
    any(
        feature = "test-system-nas-fault-purge",
        feature = "test-system-nas-recover",
        feature = "test-system-nas-interrupt",
        feature = "test-system-nas-repair",
        feature = "test-system-nas-offline",
        feature = "test-system-nas-resume",
        feature = "test-system-nas-revoke-interrupt",
        feature = "test-system-nas-revoke-repair"
    )
))]
compile_error!("test-system-nas-fault-commit excludes every other NAS stage feature");
/// P04 box 1, TEST-only refusal stages on the normal image, read-only: the
/// administrator is unbound (10), in a `Locked` session (11), or in an
/// `Active` session of FIXTURE user 2 on a store administered by user 1 (12).
const ADMIN_UNBOUND: bool = cfg!(feature = "test-system-nas-admin-unbound");
const ADMIN_LOCKED: bool = cfg!(feature = "test-system-nas-admin-locked");
const OTHER_USER: bool = cfg!(feature = "test-system-nas-recover-other-user");
const REFUSAL: bool = ADMIN_UNBOUND || ADMIN_LOCKED || OTHER_USER;
/// P04 box 2, TEST-only (LP-21; B RB1-RB5, K c7386214864): the normal flow
/// plus the read-only screen in slot 4, bound to the administrator session
/// (13) or registered with no session (14). Only these stages have slot 4.
const OVERVIEW: bool = cfg!(feature = "test-system-nas-overview");
const OVERVIEW_UNBOUND: bool = cfg!(feature = "test-system-nas-overview-unbound");
const SCREEN_STAGE: bool = OVERVIEW || OVERVIEW_UNBOUND;
const SCREEN: usize = 4;
/// ADR-P02-GUEST-VOLUME-20261209 item 4, every stage: the queue-only Key
/// Service instance (unmodified Key Service ELF) and the user-side recovery
/// principal (probe role 5) follow the probe roles, so existing slots and
/// PIDs keep their numbers. Neither exits; both are reaped like the volume.
pub(super) const KEYS: usize = if SCREEN_STAGE { 5 } else { 4 };
pub(super) const RECOVERY: usize = KEYS + 1;
const SLOTS: usize = RECOVERY + 1;
/// The probe roles in expectation order; the volume service is not one.
const ROLES: [usize; 4] = [ADMIN, NAS, GUEST, SCREEN];
const ROLE_COUNT: usize = if SCREEN_STAGE { 4 } else { 3 };
/// Step 3b, guest words 576 (KEY1 replies accepted) and 584..608 (dropped
/// unknown-sender, wrong-shape, extra-blob and stale messages on the shared
/// RECV). Only the stages whose guest runs the main flow send one KEY1 STATUS.
const KEY1_WORDS: [u64; 5] = [576, 584, 592, 600, 608];
const GUEST_KEY1: bool = NORMAL || RECOVER || REPAIR || REVOKE_REPAIR || SCREEN_STAGE;
/// Step 3b (b), repair stage: the recovery principal queues blobs on the
/// guest's shared RECV outside any custody operation before the KEY1 reply;
/// the guest must still accept that reply and drop at least one blob.
const KEY1_FLOOD: bool = REPAIR;
/// Step 3b (c), revoke-repair stage: the kernel reaps the waiting recovery
/// principal, then writes guest word 568 (`NAS_EXITED` semantics); the guest
/// must refuse the KEY1 reply as stale.
const RECOVERY_EXIT: bool = REVOKE_REPAIR;
const RECOVERY_EXITED: u64 = 568;
/// TEST handshake: 1 after the guest submits STATUS in an open operation,
/// 2 only after the stale reply is refused and the record cannot reopen.
const RECOVERY_OPERATION: u64 = 640;
/// Step 3b (a2), K #592 addendum 15a, TEST-only: the normal flow plus one
/// extra SEND on the guest's shared RECV, delegated to the administrator
/// before that RECV's root closes. The administrator sends one KEY1-shaped
/// message on it; the guest must drop it as an unknown sender and still accept
/// the Key Service's reply. Only this feature changes the custody holder set.
const SPOOF: bool = cfg!(feature = "test-system-nas-key1-spoof");
/// Administrator startup word: the spoof SEND, 0 in every other stage.
const SPOOF_SEND_WORD: u64 = 624;
/// B N3: guest word 616, 1 once its domain-0 STAT came back `Access`.
const DOMAIN0_REFUSED: u64 = 616;
/// K/B N3 (#592 add. 17): guest word 632, 1 once a read-only pass over every
/// domain-1 object and collection on its own pair was served and empty.
const DOMAIN1_SERVED: u64 = 632;
/// Recovery principal word 40 while it waits on its blob channel.
const RECOVERY_WAITING: u64 = 5;
/// Key Service evidence words (its own layout): state (1 = Ready) and the
/// administrative requests it has seen.
const KEY_STATE: u64 = 192;
const KEY_ADMIN_SEEN: u64 = 384;
#[cfg(all(
    feature = "test-system-nas-overview",
    any(
        feature = "test-system-nas-recover",
        feature = "test-system-nas-interrupt",
        feature = "test-system-nas-repair",
        feature = "test-system-nas-offline",
        feature = "test-system-nas-resume",
        feature = "test-system-nas-revoke-interrupt",
        feature = "test-system-nas-revoke-repair",
        feature = "test-system-nas-fault-purge",
        feature = "test-system-nas-fault-commit",
        feature = "test-system-nas-admin-unbound",
        feature = "test-system-nas-admin-locked",
        feature = "test-system-nas-recover-other-user",
        feature = "test-system-nas-overview-unbound",
        feature = "test-system-nas-invite-refusal"
    )
))]
compile_error!("test-system-nas-overview excludes every other NAS stage feature");
#[cfg(all(
    feature = "test-system-nas-overview-unbound",
    any(
        feature = "test-system-nas-recover",
        feature = "test-system-nas-interrupt",
        feature = "test-system-nas-repair",
        feature = "test-system-nas-offline",
        feature = "test-system-nas-resume",
        feature = "test-system-nas-revoke-interrupt",
        feature = "test-system-nas-revoke-repair",
        feature = "test-system-nas-fault-purge",
        feature = "test-system-nas-fault-commit",
        feature = "test-system-nas-admin-unbound",
        feature = "test-system-nas-admin-locked",
        feature = "test-system-nas-recover-other-user",
        feature = "test-system-nas-overview",
        feature = "test-system-nas-invite-refusal"
    )
))]
compile_error!("test-system-nas-overview-unbound excludes every other NAS stage feature");
/// R41/FR-P01-S1, TEST-only (15): native invitation refusals on a writable
/// image. Not a `REFUSAL` stage: those are read-only administrator refusals.
const INVITE_REFUSAL: bool = cfg!(feature = "test-system-nas-invite-refusal");
#[cfg(all(
    feature = "test-system-nas-invite-refusal",
    any(
        feature = "test-system-nas-recover",
        feature = "test-system-nas-interrupt",
        feature = "test-system-nas-repair",
        feature = "test-system-nas-offline",
        feature = "test-system-nas-resume",
        feature = "test-system-nas-revoke-interrupt",
        feature = "test-system-nas-revoke-repair",
        feature = "test-system-nas-fault-purge",
        feature = "test-system-nas-fault-commit",
        feature = "test-system-nas-admin-unbound",
        feature = "test-system-nas-admin-locked",
        feature = "test-system-nas-recover-other-user",
        feature = "test-system-nas-overview",
        feature = "test-system-nas-overview-unbound"
    )
))]
compile_error!("test-system-nas-invite-refusal excludes every other NAS stage feature");
const _: () = assert!(
    RECOVER as u8
        + INTERRUPT as u8
        + REPAIR as u8
        + OFFLINE as u8
        + RESUME as u8
        + REVOKE_INTERRUPT as u8
        + REVOKE_REPAIR as u8
        + FAULT_PURGE as u8
        + FAULT_COMMIT as u8
        + ADMIN_UNBOUND as u8
        + ADMIN_LOCKED as u8
        + OTHER_USER as u8
        + OVERVIEW as u8
        + OVERVIEW_UNBOUND as u8
        + INVITE_REFUSAL as u8
        + SPOOF as u8
        <= 1,
    "each NAS stage feature excludes every other NAS stage feature"
);
/// FIXTURE `user_id`s (no authentication claim): user 1 administers every
/// store; the other-user stage boots its administrator as user 2.
const ADMIN_USER: u64 = 1;
const SESSION_USER: u64 = if OTHER_USER { 2 } else { ADMIN_USER };
/// NAS startup words: its `SESSION_OBSERVE` handle, and the FIXTURE
/// administrator user that `initialize` stores.
const OBSERVE_WORD: u64 = 480;
const ADMIN_USER_WORD: u64 = 488;
/// Screen stages, NAS startup words: the overview ingress RECV, the SEND to
/// the screen's reply endpoint, and the one screen PID it binds (B RB3).
const OVERVIEW_WORD: u64 = 496;
const SCREEN_REPLY_WORD: u64 = 504;
const SCREEN_PID_WORD: u64 = 512;
/// Fixture-only flag word: 1 once the kernel lets the reader go on. The
/// screen waits on it for the guest exit, the administrator for the screen.
const GO_WORD: u64 = 200;
/// A stage in which the volume service injects one `Io` reply.
const FAULT: bool = FAULT_PURGE || FAULT_COMMIT;
/// A fixture stage in which the NAS process must die at its crash point.
const CRASH: bool = INTERRUPT || REVOKE_INTERRUPT;
/// A fixture stage that must run the explicit history repair.
const FIXUP: bool = REPAIR || REVOKE_REPAIR;
const NORMAL: bool = !(RECOVER
    || REFUSAL
    || INTERRUPT
    || REPAIR
    || OFFLINE
    || RESUME
    || REVOKE_INTERRUPT
    || REVOKE_REPAIR
    || FAULT
    || SCREEN_STAGE
    || INVITE_REFUSAL);
/// Role startup word 112: 0 normal, 1 cold, 2 interrupt, 3 repair,
/// 4 offline, 5 resume, 6 revoke interrupt, 7 revoke repair, 8 purge fault,
/// 9 commit fault, 10 unbound admin, 11 locked admin, 12 other user,
/// 13 overview screen, 14 unbound overview screen, 15 invite refusal.
const STAGE: u64 = if RECOVER {
    1
} else if INTERRUPT {
    2
} else if REPAIR {
    3
} else if OFFLINE {
    4
} else if RESUME {
    5
} else if REVOKE_INTERRUPT {
    6
} else if REVOKE_REPAIR {
    7
} else if FAULT_PURGE {
    8
} else if FAULT_COMMIT {
    9
} else if ADMIN_UNBOUND {
    10
} else if ADMIN_LOCKED {
    11
} else if OTHER_USER {
    12
} else if OVERVIEW {
    13
} else if OVERVIEW_UNBOUND {
    14
} else if INVITE_REFUSAL {
    15
} else {
    0
};
/// VOLUME startup word 112, read only by a `test-volume-fault` nas-volume:
/// 0 disarmed, 1 first PURGE, 2 first COMMIT. Every stage writes it.
const VOLUME_ARM: u64 = if FAULT_PURGE {
    1
} else if FAULT_COMMIT {
    2
} else {
    0
};
/// VOLUME word 200: armed-operation requests the volume service received.
const VOLUME_ATTEMPTS: u64 = 200;
/// Guest startup word 216: 1 only after the kernel observed the NAS exit.
const NAS_EXITED: u64 = 216;
/// NAS startup word 208: 1 only after its explicit repair.
const REPAIRED: u64 = 208;
/// Probe exit code and word 40 for the fixture interruption, never success.
const INTERRUPTED_EXIT: u64 = 3;
const INTERRUPTED: u64 = 2;
/// Fault-stage probe exit code and word 40: the NAS saw the injected `Io`,
/// answered `Unknown`, then the administrator's Shutdown `ReopenRequired`.
const FAULTED_EXIT: u64 = 4;
const FAULTED: u64 = 3;
/// Refusal stages: administrator word 40 once its request is out (10, 11)
/// or its `Denied` reply checked (12). It then waits to be reaped.
const REFUSED: u64 = 4;
/// NAS word that names the error behind a failed startup step: its position in
/// the NAS core `Error`, counted from 1. Printed on failure, never judged.
const ERROR_DETAIL: u64 = 248;
const WORDS: [u64; 8] = [40, 240, 400, 408, 416, 424, 448, 192];

/// Exact boot-1 token replay (#110): private test handoff, never a product
/// interface. Token bytes leave the normal VM only on a dedicated
/// `isa-debugcon` port that the runner binds to a private 0600 file outside
/// the checkout, and enter the cold VM only as a QEMU `fw_cfg` file that the
/// runner creates read-only from the validated handoff. COM1 serial, reports
/// and CI artifacts never carry token bytes. No process gets port I/O or a new
/// capability; only this kernel acceptance harness touches these ports.
mod replay {
    use core::arch::asm;

    /// Guest startup bytes 256..336: exact session (40) and upload (40).
    pub const OFFSET: u64 = 256;
    pub const BYTES: usize = 80;
    /// Private output frame: magic, then exactly 80 payload bytes.
    pub const MAGIC: &[u8; 8] = b"BOSRPL01";
    /// Dedicated debugcon port; firmware has no device or driver there.
    const OUT_PORT: u16 = 0x4f8;
    const FW_CFG_SELECTOR: u16 = 0x510;
    const FW_CFG_DATA: u16 = 0x511;
    const FW_CFG_SIGNATURE: u16 = 0x0000;
    const FW_CFG_FILE_DIR: u16 = 0x0019;
    /// QEMU `-fw_cfg name=...`; the guest kernel only reads it.
    pub const FW_CFG_NAME: &[u8] = b"opt/baryon-os/nas-replay";

    fn out8(port: u16, value: u8) {
        // SAFETY: CPL0 acceptance kernel, KERNEL held with IF=0. The debugcon
        // port is a write-only byte sink; no memory is accessed.
        unsafe {
            asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
        }
    }
    fn out16(port: u16, value: u16) {
        // SAFETY: Same contract; selects a QEMU fw_cfg item, no memory access.
        unsafe {
            asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack, preserves_flags));
        }
    }
    fn in8(port: u16) -> u8 {
        let value: u8;
        // SAFETY: Same contract; reads one fw_cfg data byte, no memory access.
        unsafe {
            asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
        }
        value
    }
    fn read_into(out: &mut [u8]) {
        for byte in out {
            *byte = in8(FW_CFG_DATA);
        }
    }

    /// Publish the exact pair on the private channel.
    pub fn publish(payload: &[u8; BYTES]) {
        for byte in MAGIC.iter().chain(payload.iter()) {
            out8(OUT_PORT, *byte);
        }
    }

    /// Locate the replay file. `Ok(None)`: absent. `Err`: no QEMU fw_cfg or a
    /// malformed directory. Sizes other than exactly 80 bytes are returned so
    /// the caller can reject them.
    fn find() -> Result<Option<(u16, u32)>, ()> {
        out16(FW_CFG_SELECTOR, FW_CFG_SIGNATURE);
        let mut signature = [0; 4];
        read_into(&mut signature);
        if &signature != b"QEMU" {
            return Err(());
        }
        out16(FW_CFG_SELECTOR, FW_CFG_FILE_DIR);
        let mut count = [0; 4];
        read_into(&mut count);
        let count = u32::from_be_bytes(count);
        if count > 4096 {
            return Err(());
        }
        let mut found = None;
        for _ in 0..count {
            let mut entry = [0; 64];
            read_into(&mut entry);
            let size = u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]);
            let select = u16::from_be_bytes([entry[4], entry[5]]);
            let name = &entry[8..];
            let length = name.iter().position(|b| *b == 0).ok_or(())?;
            if &name[..length] == FW_CFG_NAME {
                if found.is_some() {
                    return Err(());
                }
                found = Some((select, size));
            }
        }
        Ok(found)
    }

    /// Present: exactly 80 bytes read. Absent: `Ok(None)`.
    pub fn read() -> Result<Option<[u8; BYTES]>, ()> {
        let Some((select, size)) = find()? else {
            return Ok(None);
        };
        if size as usize != BYTES {
            return Err(());
        }
        out16(FW_CFG_SELECTOR, select);
        let mut payload = [0; BYTES];
        read_into(&mut payload);
        Ok(Some(payload))
    }
}

struct Evidence {
    roles: [Option<[u64; 8]>; 5],
    kernel_tables: usize,
    repaired: u64,
    /// The NAS's observe handle and the administrator's session key.
    session: [u64; 2],
    /// Set only at the end of `refusal`; a refusal case PASS requires it.
    refused: bool,
    /// Spoof stage: the administrator's injected SEND, revoked at its exit.
    spoof: u64,
}
static mut EVIDENCE: Evidence = Evidence {
    roles: [None; 5],
    kernel_tables: 0,
    repaired: 0,
    session: [0; 2],
    refused: false,
    spoof: 0,
};
fn evidence() -> &'static mut Evidence {
    // SAFETY: KERNEL held, interrupts disabled; borrow ends before scheduling.
    unsafe { &mut *ptr::addr_of_mut!(EVIDENCE) }
}
fn fail(reason: &[u8]) -> ! {
    serial::write(b"NAS:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}
fn require(ok: bool, reason: &[u8]) {
    if !ok {
        fail(reason);
    }
}
fn put(s: &State, slot: usize, offset: u64, value: u64) {
    write_word(s.processes[slot].physical(DATA + offset), value);
}
fn word(s: &State, slot: usize, offset: u64) -> u64 {
    read_word(s.processes[slot].physical(DATA + offset))
}
pub(super) fn image_elf(_: u32) -> Option<&'static [u8]> {
    None
}
fn channel(e: &mut capability_core::Engine, owner: u64, sender: u64) -> (u64, u64) {
    let root = e.create_endpoint(owner).unwrap();
    let receive = e.derive(owner, root, RECV).unwrap();
    let send = e.bootstrap_delegate(owner, root, sender, SEND).unwrap();
    e.close(owner, root).unwrap();
    (receive, send)
}
/// P04 box 1 (K2, B1): no process and no queued message holds
/// `SESSION_ISSUE`, and `nas` alone holds `SESSION_OBSERVE` (`None` once it
/// has ended).
fn holders_ok(nas: Option<u64>) -> bool {
    let e = m4::engine();
    let mut pids = [0u64; MAX_PROCESSES];
    let issue = e.right_holders(SESSION_ISSUE, &mut pids);
    let (holders, nodes) = e.right_holders(SESSION_OBSERVE, &mut pids);
    issue == (0, 0) && nodes == holders && pids[..holders] == *nas.as_slice()
}
pub(super) fn manifest(s: &mut State) {
    require(
        s.amount == MAX
            && s.processes[..SLOTS]
                .iter()
                .all(|p| p.status != Status::Dead)
            && s.processes[SLOTS..]
                .iter()
                .all(|p| p.status == Status::Dead),
        b"MANIFEST_STATE",
    );
    let [admin, nas, volume, guest, keys, recovery] = [
        s.processes[ADMIN].pid,
        s.processes[NAS].pid,
        s.processes[VOLUME].pid,
        s.processes[GUEST].pid,
        s.processes[KEYS].pid,
        s.processes[RECOVERY].pid,
    ];
    let e = m4::engine();
    // K2 decision (#667 c7384111209): the issuer registers before the admin.
    require(admin > nas, b"SESSION_PID_ORDER");
    let screen = s.processes[SCREEN].pid;
    require(!SCREEN_STAGE || screen > guest, b"SCREEN_PID_ORDER");
    // P04 box 1 (K2): the NAS opens the FIXTURE stand-in for sign-in and binds
    // the administrator, then closes SESSION_ISSUE before any ring-3
    // instruction. The administrator holds no session right.
    e.register(nas).unwrap();
    let issue = e
        .create_session_issue(nas)
        .unwrap_or_else(|_| fail(b"SESSION_ISSUE"));
    let key = if ADMIN_UNBOUND {
        e.register(admin).unwrap();
        0
    } else {
        let key = e
            .session_open(nas, issue, SESSION_USER)
            .unwrap_or_else(|_| fail(b"SESSION_OPEN"));
        e.register_in_session(admin, nas, issue, key)
            .unwrap_or_else(|_| fail(b"SESSION_BIND"));
        if ADMIN_LOCKED {
            // Engine session state only; keyring LOCK is untouched (K3).
            e.session_set_state(nas, issue, key, SESSION_LOCKED)
                .unwrap_or_else(|_| fail(b"SESSION_LOCK"));
        }
        key
    };
    for pid in [volume, guest] {
        e.register(pid).unwrap();
    }
    e.close(nas, issue)
        .unwrap_or_else(|_| fail(b"SESSION_ISSUE_CLOSE"));
    require(
        e.session_open(nas, issue, ADMIN_USER) == Err(Error::BadHandle),
        b"SESSION_ISSUE_CLOSED",
    );
    // P04 box 2 (K): the session launches the screen, modelled by
    // register_child, which needs no SESSION_ISSUE; PIDs must rise, so the
    // screen (slot 4) registers last, after the closure. The unbound stage
    // registers it with no session (RB2's "outside the session").
    let screen_slots = if SCREEN_STAGE {
        if OVERVIEW {
            e.register_child(screen, admin)
        } else {
            e.register(screen)
        }
        .unwrap_or_else(|_| fail(b"SCREEN_REGISTER"));
        e.available_slots(screen)
    } else {
        0
    };
    // ADR-P02-GUEST-VOLUME item 4: no session; their PIDs follow the screen's.
    for pid in [keys, recovery] {
        e.register(pid).unwrap();
    }
    let (admin_ingress, admin_send) = channel(e, nas, admin);
    let (guest_ingress, guest_send) = channel(e, nas, guest);
    let (admin_reply, nas_admin_reply) = channel(e, admin, nas);
    let (guest_reply, nas_guest_reply) = channel(e, guest, nas);
    let (admin_coord, guest_coord_send) = channel(e, admin, guest);
    let (guest_coord, admin_coord_send) = channel(e, guest, admin);
    let (volume_ingress, nas_volume) = channel(e, volume, nas);
    let (volume_reply, volume_reply_send) = channel(e, nas, volume);
    let (volume_other, guest_volume) = channel(e, volume, guest); // ADR-P02-GUEST-VOLUME
    let (guest_volume_reply, volume_other_reply) = channel(e, guest, volume);
    let ends = [volume_other, volume_ingress];
    guest_volume_authority(
        e,
        [guest, volume],
        [guest_volume, guest_volume_reply],
        ends,
        volume_other_reply,
    );
    // ADR-P02-GUEST-VOLUME item 4: the guest is the queue-only Key Service's
    // single `app` PID (domain-0 ingress); its domain-1 ingress has no sender.
    // Only the recovery principal holds the administrative SEND. K/B option
    // (b), #592 addenda 2 and 4: one guest-owned RECV takes both the KEY1
    // reply and the wrapped key-state blob; its only SEND holders are the Key
    // Service and the recovery principal, so the guest demultiplexes on the
    // kernel-stamped sender PID (words 536/560) and message shape.
    let (key_app, guest_key) = channel(e, keys, guest);
    let (guest_key_reply, key_reply, recovery_blob_send, spoof_send) = {
        let root = e.create_endpoint(guest).unwrap();
        let receive = e.derive(guest, root, RECV).unwrap();
        let keys_send = e.bootstrap_delegate(guest, root, keys, SEND).unwrap();
        let recovery_send = e.bootstrap_delegate(guest, root, recovery, SEND).unwrap();
        // (a2) conditions 3 and 5: the labelled injection, keyed on the
        // administrator's slot and launch PID, before the custody check.
        let spoof = if SPOOF {
            e.bootstrap_delegate(guest, root, admin, SEND).unwrap()
        } else {
            0
        };
        e.close(guest, root).unwrap();
        (receive, keys_send, recovery_send, spoof)
    };
    let key_unused = {
        let root = e.create_endpoint(keys).unwrap();
        let receive = e.derive(keys, root, RECV).unwrap();
        e.close(keys, root).unwrap();
        receive
    };
    let (key_admin, recovery_admin) = channel(e, keys, recovery);
    let (recovery_reply, key_admin_reply) = channel(e, recovery, keys);
    let (recovery_blob, guest_blob_send) = channel(e, recovery, guest);
    // P04 box 2 (B RB1, RB3; K): the NAS's third RECV ingress. The screen
    // holds SEND only, so derive and transfer fail their right checks.
    let [overview_ingress, overview_send, screen_reply, nas_screen_reply] = if SCREEN_STAGE {
        let (overview_ingress, overview_send) = channel(e, nas, screen);
        let (screen_reply, nas_screen_reply) = channel(e, screen, nas);
        let admin_object = e.endpoint_object(nas, admin_ingress);
        require(
            admin_object.is_ok()
                && e.derive(screen, overview_send, SEND).is_err()
                && e.bootstrap_delegate(screen, overview_send, admin, SEND)
                    .is_err()
                && [overview_send, screen_reply].iter().all(|h| {
                    e.endpoint_object(screen, *h)
                        .is_ok_and(|o| Ok(o) != admin_object)
                })
                && e.available_slots(screen) == screen_slots - 2
                && e.check_invariants(),
            b"OVERVIEW_GRANT",
        );
        serial::write(b"NAS:OVERVIEW_GRANT:PASS\n");
        [
            overview_ingress,
            overview_send,
            screen_reply,
            nas_screen_reply,
        ]
    } else {
        [0; 4]
    };
    let entropy = e.create_entropy(nas).unwrap();
    let block = e
        .create_block_device_with_rights(
            volume,
            BlockScope {
                device: 0,
                first_sector: 4,
                sector_count: 580,
            },
            if RECOVER || REFUSAL {
                BLOCK_READ
            } else {
                BLOCK_READ | BLOCK_WRITE | BLOCK_FLUSH
            },
        )
        .unwrap();
    for (offset, value) in [
        (32, 1),
        (48, entropy),
        (56, admin_ingress),
        (64, guest_ingress),
        (72, nas_admin_reply),
        (80, nas_guest_reply),
        (88, nas_volume),
        (96, volume_reply),
        (112, STAGE),
        (120, 1),
        (160, admin),
        (168, guest),
        (176, nas),
        (184, volume),
        (ADMIN_USER_WORD, ADMIN_USER),
    ] {
        put(s, NAS, offset, value);
    }
    if SCREEN_STAGE {
        for (offset, value) in [
            (OVERVIEW_WORD, overview_ingress),
            (SCREEN_REPLY_WORD, nas_screen_reply),
            (SCREEN_PID_WORD, screen),
        ] {
            put(s, NAS, offset, value);
        }
        // The screen: role 4, nothing but its two handles (K).
        for (offset, value) in [
            (32, 1),
            (56, overview_send),
            (64, screen_reply),
            (112, STAGE),
            (120, 4),
            (160, nas),
            (176, screen),
        ] {
            put(s, SCREEN, offset, value);
        }
        for handle in [overview_send, screen_reply] {
            require(
                e.check_entropy(screen, handle).is_err()
                    && e.check_block(screen, handle, BLOCK_READ).is_err()
                    && e.check_launch(screen, handle).is_err()
                    && e.check_network(screen, handle).is_err(),
                b"CLIENT_AUTHORITY",
            );
        }
    }
    if SPOOF {
        put(s, ADMIN, SPOOF_SEND_WORD, spoof_send);
        evidence().spoof = spoof_send;
    }
    for (slot, role, send, reply, coord_send, coord_recv, peer) in [
        (
            ADMIN,
            0,
            admin_send,
            admin_reply,
            admin_coord_send,
            admin_coord,
            guest,
        ),
        (
            GUEST,
            3,
            guest_send,
            guest_reply,
            guest_coord_send,
            guest_coord,
            admin,
        ),
    ] {
        for (offset, value) in [
            (32, 1),
            (56, send),
            (64, reply),
            (72, coord_send),
            (80, coord_recv),
            (112, STAGE),
            (120, role),
            (160, nas),
            (168, peer),
            (176, s.processes[slot].pid),
        ] {
            put(s, slot, offset, value);
        }
        let spoof = if SPOOF && slot == ADMIN {
            spoof_send
        } else {
            send
        };
        for handle in [send, reply, coord_send, coord_recv, spoof] {
            let pid = s.processes[slot].pid;
            require(
                e.check_entropy(pid, handle).is_err()
                    && e.check_block(pid, handle, BLOCK_READ).is_err()
                    && e.check_launch(pid, handle).is_err()
                    && e.check_network(pid, handle).is_err(),
                b"CLIENT_AUTHORITY",
            );
        }
    }
    guest_volume_words(s, [guest_volume, guest_volume_reply, volume]);
    // #110: the cold guest receives the exact boot-1 pair; a normal guest
    // must start without one, so a normal run can never be fed tokens.
    match (RECOVER, replay::read()) {
        (true, Ok(Some(payload))) => {
            require(payload.iter().any(|b| *b != 0), b"REPLAY_INPUT_ZERO");
            for (index, chunk) in payload.chunks_exact(8).enumerate() {
                let mut word = [0; 8];
                word.copy_from_slice(chunk);
                put(
                    s,
                    GUEST,
                    replay::OFFSET + index as u64 * 8,
                    u64::from_le_bytes(word),
                );
            }
            serial::write(b"NAS:REPLAY_INPUT:PASS\n");
        }
        (false, Ok(None)) => {}
        (true, _) => fail(b"REPLAY_INPUT"),
        (false, _) => fail(b"REPLAY_INPUT_IN_NORMAL"),
    }
    for (offset, value) in [
        (32, 1),
        (48, block),
        (56, volume_ingress),
        (80, volume_other),
        (88, volume_reply_send),
        (72, volume_other_reply),
        (112, VOLUME_ARM),
        (120, u64::from(RECOVER || REFUSAL)),
        (160, nas),
        (168, guest),
        (176, volume),
    ] {
        put(s, VOLUME, offset, value);
    }
    domain1_identity(e, s, [guest_volume, volume_other]);
    let key_entropy = e.create_entropy(keys).unwrap();
    // The Key Service's own unmodified layout: word 112 stays 0 (never its
    // requester-crash case), word 120 stays 0 (no RANDOM ingress).
    for (offset, value) in [
        (32, 1),
        (48, key_entropy),
        (56, key_app),
        (80, key_unused),
        (88, key_reply),
        (96, key_admin),
        (104, key_admin_reply),
        (160, guest),
        (168, recovery),
        (176, keys),
    ] {
        put(s, KEYS, offset, value);
    }
    // Role 5 mirrors the administrator/guest layout: KEY1 admin pair at
    // 56/64, blob pair at 72/80.
    let recovery_held = [
        recovery_admin,
        recovery_reply,
        recovery_blob_send,
        recovery_blob,
    ];
    for (offset, value) in [
        (32, 1),
        (56, recovery_admin),
        (64, recovery_reply),
        (72, recovery_blob_send),
        (80, recovery_blob),
        (112, STAGE),
        (120, 5),
        (160, keys),
        (168, guest),
        (176, recovery),
    ] {
        put(s, RECOVERY, offset, value);
    }
    for (offset, value) in [
        (520, guest_key),
        (528, guest_key_reply),
        (536, keys),
        (544, guest_blob_send),
        (560, recovery),
    ] {
        put(s, GUEST, offset, value);
    }
    let held: [(u64, &[u64]); 7] = [
        (
            nas,
            &[
                entropy,
                admin_ingress,
                guest_ingress,
                nas_admin_reply,
                nas_guest_reply,
                nas_volume,
                volume_reply,
                overview_ingress,
                nas_screen_reply,
            ][..if SCREEN_STAGE { 9 } else { 7 }],
        ),
        (
            admin,
            &[
                admin_send,
                admin_reply,
                admin_coord_send,
                admin_coord,
                spoof_send,
            ][..if SPOOF { 5 } else { 4 }],
        ),
        (
            volume,
            &[
                block,
                volume_ingress,
                volume_reply_send,
                volume_other,
                volume_other_reply,
            ],
        ),
        (
            guest,
            &[
                guest_send,
                guest_reply,
                guest_coord_send,
                guest_coord,
                guest_volume,
                guest_volume_reply,
                guest_key,
                guest_key_reply,
                guest_blob_send,
            ],
        ),
        (
            keys,
            &[
                key_entropy,
                key_app,
                key_unused,
                key_reply,
                key_admin,
                key_admin_reply,
            ],
        ),
        (recovery, &recovery_held),
        (screen, &[overview_send, screen_reply]),
    ];
    key_custody_authority(
        e,
        &held[..if SCREEN_STAGE { 7 } else { 6 }],
        [keys, recovery, guest],
        [key_admin, key_app, key_unused],
        recovery_held,
        [guest_key, guest_key_reply, guest_blob_send, key_reply],
        SPOOF.then_some((admin, spoof_send)),
    );
    // Strictly after the closure: the NAS never holds both session rights.
    let observe =
        session::grant_observe(s, NAS, OBSERVE_WORD).unwrap_or_else(|_| fail(b"SESSION_OBSERVE"));
    // It takes the engine itself, so before the engine is taken here.
    let holders = holders_ok(Some(nas));
    let e = m4::engine();
    let state = if ADMIN_LOCKED {
        SESSION_LOCKED
    } else {
        SESSION_ACTIVE
    };
    require(
        e.session_of(nas, observe, admin).map(|r| (r.key, r.user, r.state))
            == if ADMIN_UNBOUND {
                Err(Error::Type)
            } else {
                Ok((key, SESSION_USER, state))
            }
            // B2: the observer itself is an unbound system principal.
            && e.session_of(nas, observe, nas) == Err(Error::Type)
            && e.live_sessions() == usize::from(!ADMIN_UNBOUND)
            && holders
            // K: the screen joins the administrator's session (no second
            // session), or holds none in the unbound stage.
            && (!SCREEN_STAGE
                || e.session_of(nas, observe, screen).map(|r| (r.key, r.user, r.state))
                    == if OVERVIEW {
                        Ok((key, SESSION_USER, SESSION_ACTIVE))
                    } else {
                        Err(Error::Type)
                    }),
        b"SESSION_BOOTSTRAP",
    );
    // B5: from here every NAS session call must be session_of on a permitted
    // target: the administrator, and in the screen stages the screen.
    if SCREEN_STAGE {
        session::probe_log::watch(&[admin, screen]);
    } else {
        session::probe_log::watch(&[admin]);
    }
    evidence().session = [observe, key];
    serial::write(b"NAS:SESSION_BOOTSTRAP:PASS\n");
    require(e.check_invariants(), b"MANIFEST_ENGINE");
    let releasable: usize = s.processes[..SLOTS]
        .iter()
        .map(|p| p.count + p.kernel_frames.len() + p.paging.as_ref().unwrap().owned_table_count())
        .sum();
    s.free_baseline = s.free_count().checked_add(releasable).unwrap();
    evidence().kernel_tables = s.kernel.owned_table_count();
    print_number(b"NAS:ADMIN_PID:", admin);
    print_number(b"NAS:GUEST_PID:", guest);
    serial::write(b"NAS:MANIFEST:PASS\n");
}
pub(super) fn observe_exit(s: &mut State, slot: usize, _: u64) {
    require(
        [ADMIN, NAS, GUEST].contains(&slot) || (OVERVIEW && slot == SCREEN),
        b"UNEXPECTED_EXIT",
    );
    let words = WORDS.map(|offset| word(s, slot, offset));
    if slot == GUEST {
        // K conditions 1-5, B-P02-1..3: exactly one KEY1 reply accepted on
        // the shared RECV and, with no fault injected, nothing dropped.
        let key1 = KEY1_WORDS.map(|offset| word(s, GUEST, offset));
        let [accepted, unknown, shape, blob, stale] = key1;
        require(
            word(s, GUEST, RECOVERY_OPERATION) == if RECOVERY_EXIT { 2 } else { 0 },
            b"RECOVERY_EXIT_ORDER",
        );
        require(
            if KEY1_FLOOD {
                accepted == 1 && unknown == 0 && shape == 0 && blob >= 1 && stale == 0
            } else if RECOVERY_EXIT {
                key1 == [0, 0, 0, 0, 1] && word(s, GUEST, RECOVERY_EXITED) == 1
            } else if SPOOF {
                key1 == [1, 1, 0, 0, 0]
            } else {
                key1 == [u64::from(GUEST_KEY1), 0, 0, 0, 0]
            },
            b"KEY1_DEMUX",
        );
        require(
            word(s, GUEST, DOMAIN0_REFUSED) == u64::from(NORMAL),
            b"DOMAIN0_REFUSAL",
        );
        require(
            word(s, GUEST, DOMAIN1_SERVED) == u64::from(NORMAL),
            b"DOMAIN1_SERVED",
        );
    }
    if FAULT && slot == NAS {
        // Only the fixture exit after exactly one injected volume `Io`; a NAS
        // success, retry or missing fault fails here, never below.
        if s.last_event.code != FAULTED_EXIT
            || words[0] != FAULTED
            || words[1] != 0
            || word(s, VOLUME, VOLUME_ATTEMPTS) != 1
        {
            print_number(b"NAS:ERROR:SLOT:", slot as u64);
            print_number(b"NAS:ERROR:STEP:", words[1]);
            fail(b"VOLUME_FAULT_RESULT");
        }
        serial::write(b"NAS:VOLUME_FAULT:PASS\n");
    } else if CRASH && slot == NAS {
        // Only the exact fixture crash point counts; any other NAS exit fails.
        if s.last_event.code != INTERRUPTED_EXIT || words[0] != INTERRUPTED || words[1] != 0 {
            print_number(b"NAS:ERROR:SLOT:", slot as u64);
            print_number(b"NAS:ERROR:STEP:", words[1]);
            fail(b"INTERRUPT_RESULT");
        }
        serial::write(if REVOKE_INTERRUPT {
            b"NAS:REVOKE_INTERRUPTED:PASS\n"
        } else {
            b"NAS:PURGE_INTERRUPTED:PASS\n"
        });
    } else if s.last_event.code != 0 || words[0] != 1 {
        print_number(b"NAS:ERROR:SLOT:", slot as u64);
        print_number(b"NAS:ERROR:STEP:", words[1]);
        if slot == NAS {
            print_number(b"NAS:ERROR:DETAIL:", word(s, slot, ERROR_DETAIL));
        }
        fail(b"ROLE_RESULT");
    }
    require(evidence().roles[slot].is_none(), b"DUPLICATE_EXIT");
    if slot == NAS {
        evidence().repaired = word(s, slot, REPAIRED);
    }
    if SPOOF && slot == ADMIN {
        // (a2) condition 4: the administrator still holds the injected SEND
        // (counted in the free-slot equation since the manifest); the kernel
        // revokes it before the exit cleanup. The guest has exited by now, so
        // only the slot, not the endpoint object, is required to be live.
        let e = m4::engine();
        let admin = s.processes[ADMIN].pid;
        let spoof = evidence().spoof;
        require(
            e.close(admin, spoof).is_ok()
                && e.close(admin, spoof).is_err()
                && e.check_endpoint(admin, spoof, SEND).is_err()
                && e.check_invariants(),
            b"SPOOF_REVOKE",
        );
        serial::write(b"NAS:INJECT:KEY1_SPOOF_REVOKED:PASS\n");
    }
    if slot == GUEST && NORMAL && !SPOOF {
        // Snapshot before process cleanup: the guest's own published pair.
        let mut payload = [0; replay::BYTES];
        for (index, chunk) in payload.chunks_exact_mut(8).enumerate() {
            chunk.copy_from_slice(&word(s, slot, replay::OFFSET + index as u64 * 8).to_le_bytes());
        }
        require(
            payload[..40].iter().any(|b| *b != 0) && payload[40..].iter().any(|b| *b != 0),
            b"REPLAY_EXPORT",
        );
        replay::publish(&payload);
        serial::write(b"NAS:REPLAY_EXPORT:PASS\n");
    }
    evidence().roles[slot] = Some(words);
    m4::engine().process_died(s.processes[slot].pid, PROCESS_EXITED, 0);
    if OFFLINE && slot == NAS {
        // Fixture-only: the NAS endpoints are revoked before the guest learns
        // of the exit, so its next request cannot be delivered.
        require(
            evidence().roles[GUEST].is_none() && word(s, GUEST, NAS_EXITED) == 0,
            b"NAS_EXIT_FLAG",
        );
        put(s, GUEST, NAS_EXITED, 1);
        serial::write(b"NAS:NAS_OFFLINE:PASS\n");
    }
    if slot == GUEST && (NORMAL || SCREEN_STAGE) {
        // Fixture-only observation; a userland readiness message is not exit.
        // Screen stages: the screen reads the rows after the guest's commit,
        // and the administrator's revoke and evict wait for the screen.
        let reader = if SCREEN_STAGE { SCREEN } else { ADMIN };
        require(word(s, reader, GO_WORD) == 0, b"OFFLINE_FLAG");
        put(s, reader, GO_WORD, 1);
        serial::write(b"NAS:GUEST_OFFLINE:PASS\n");
    }
    if slot == SCREEN {
        screen_done(s);
    }
}
pub(super) fn observe_fault(_: &mut State, slot: usize, _: &[u64; 22], _: u64) {
    print_number(b"NAS:ERROR:SLOT:", slot as u64);
    fail(b"PROCESS_FAULT")
}
pub(super) fn poll(s: &mut State) -> Option<*const u64> {
    keyring::broker_tick(s);
    m5::broker_tick(s);
    require(!s.unexpected, b"UNEXPECTED_EVENT");
    if s.ticks >= 20_000 {
        for slot in 0..SLOTS {
            if s.processes[slot].status != Status::Dead {
                print_number(b"NAS:TIMEOUT:SLOT:", slot as u64);
                print_number(b"NAS:TIMEOUT:STEP:", word(s, slot, 240));
            }
        }
        fail(b"TIMEOUT");
    }
    if CRASH
        && [NAS, GUEST]
            .iter()
            .all(|slot| evidence().roles[*slot].is_some())
    {
        // The administrator still waits for the reply the dead NAS never
        // sent. Record its words, then reap it like the volume service.
        require(evidence().roles[ADMIN].is_none(), b"ADMIN_EXITED");
        let words = WORDS.map(|offset| word(s, ADMIN, offset));
        require(words[0] == INTERRUPTED, b"ADMIN_NOT_WAITING");
        evidence().roles[ADMIN] = Some(words);
        s.processes[ADMIN].status = Status::Dying;
        s.cleanup(ADMIN);
    }
    if REFUSAL
        && evidence().roles[GUEST].is_some()
        && evidence().roles[ADMIN].is_none()
        && word(s, ADMIN, 40) == REFUSED
        && word(s, NAS, if OTHER_USER { 408 } else { 416 }) != 0
    {
        refusal(s);
    }
    if OVERVIEW_UNBOUND
        && evidence().roles[GUEST].is_some()
        && evidence().roles[SCREEN].is_none()
        && word(s, SCREEN, 40) == REFUSED
        && word(s, NAS, 416) != 0
    {
        // The NAS answered the session-less screen with no reply (box 1
        // behaviour); record its words and reap it like refusal() does.
        evidence().roles[SCREEN] = Some(WORDS.map(|offset| word(s, SCREEN, offset)));
        s.processes[SCREEN].status = Status::Dying;
        s.cleanup(SCREEN);
        serial::write(b"NAS:SCREEN_REFUSED:PASS\n");
        screen_done(s);
    }
    if RECOVERY_EXIT
        && s.processes[RECOVERY].status != Status::Dead
        && word(s, RECOVERY, 40) == RECOVERY_WAITING
        && word(s, GUEST, RECOVERY_OPERATION) == 1
    {
        // Both the pending guest operation and the live recovery principal
        // must precede the injected exit.
        require(
            word(s, RECOVERY, 240) == 0
                && word(s, GUEST, RECOVERY_EXITED) == 0
                && evidence().roles[GUEST].is_none(),
            b"RECOVERY_EXIT_ORDER",
        );
        serial::write(b"NAS:RECOVERY_PENDING:PASS\n");
        s.processes[RECOVERY].status = Status::Dying;
        s.cleanup(RECOVERY);
        put(s, GUEST, RECOVERY_EXITED, 1);
        serial::write(b"NAS:RECOVERY_OFFLINE:PASS\n");
    }
    if ROLES[..ROLE_COUNT]
        .iter()
        .any(|slot| evidence().roles[*slot].is_none())
    {
        return None;
    }
    require(evidence().repaired == u64::from(FIXUP), b"REPAIR_STATE");
    // Cold: the guest's exact-token COMMIT replay adds one Stale reply.
    // Interrupt: the evict request is never answered. Repair: no replay.
    let expected = if RECOVER {
        [(4, 0), (4, 5), (0, 5), (0, 0)]
    } else if FAULT {
        // Admin: UsageAt; Revoke Unknown, Usage and Shutdown ReopenRequired.
        // Guest: two Denied rights probes before the fault.
        [(1, 3), (1, 5), (0, 2), (0, 0)]
    } else if REFUSAL {
        // One UsageAt: no reply for an unbound or Locked administrator, a
        // canonical Denied reply for an Active session of another user.
        let other = u64::from(OTHER_USER);
        [(0, other), (0, other), (0, 0), (0, 0)]
    } else if CRASH {
        // Revoke interrupt: the same requests, the revoke is never answered.
        [(2, 0), (6, 2), (4, 2), (0, 0)]
    } else if FIXUP {
        // Revoke repair: the administrator's Evict now writes, same counts.
        [(4, 0), (4, 3), (0, 3), (0, 0)]
    } else if OFFLINE {
        // Guest: Accept, Open, Stage, Commit, Close; its offline edit is
        // never delivered. Resume: two head reconciles, then one commit.
        [(3, 0), (8, 2), (5, 2), (0, 0)]
    } else if RESUME {
        [(3, 0), (15, 2), (12, 2), (0, 0)]
    } else if INVITE_REFUSAL {
        // Derived from the stage-15 probe script (K c7546261938 condition 1).
        // Admin ok 16: Invite A, Invite B, UsageAt 0 and 1 (snapshots),
        // S5's Invite C, UsageAt 2, Revoke C and UsageAt 2 (withdrawn),
        // UsageAt 0 after its own wrong-ingress Accept, UsageAt 0 and 2
        // after the forged nonce and C refusals, UsageAt 0 after the replay,
        // UsageAt 0, 1 and 2 after the expiry, Shutdown. Admin errors 1: the
        // wrong-ingress Accept, canonical Denied. Guest ok 1: Accept A. Guest
        // errors 9: UsageAt and Revoke rights probes, forged nonce, S4's A
        // invitation on B's namespace, S5's Accept and Open of the withdrawn
        // C, replay (all Denied), S4's unknown namespace (NotFound), and B
        // Expired. NAS: the sum of both, (17, 10).
        [(16, 1), (17, 10), (1, 9), (0, 0)]
    } else if OVERVIEW {
        // The normal flow, plus the screen's 4 UsageAt (2 rows, 2 NotFound),
        // 13 Denied ingress refusals (RB1), then 2 UsageAt and 1 Usage that
        // must equal the first rows: nothing changed.
        [(16, 1), (32, 22), (11, 6), (5, 15)]
    } else {
        // Normal; the unbound screen's one request gets no reply (RB2).
        [(16, 1), (27, 7), (11, 6), (0, 0)]
    };
    for (slot, (ok, errors)) in ROLES[..ROLE_COUNT].iter().copied().zip(expected) {
        let words = evidence().roles[slot].unwrap();
        require(
            words[1] == 0
                && words[2] == ok
                && words[3] == errors
                && words[4]
                    == if REFUSAL {
                        // Only the NAS's ingress refusal, never a guest probe.
                        u64::from(slot == NAS && !OTHER_USER)
                    } else {
                        // The unbound screen adds the NAS's one refusal.
                        // Stage 15 (K condition 2): the guest's 1 is its
                        // kernel-refused RECV on the administrator ingress;
                        // the administrator's wrong-ingress Accept passes the
                        // sender and session checks and is a canonical Denied
                        // reply from `accept`, so it counts in `errors`, never
                        // as a NAS rights refusal.
                        u64::from(slot == GUEST || (OVERVIEW_UNBOUND && slot == NAS))
                    }
                && words[5] == 0
                && (1..=65536).contains(&words[6]),
            b"ROLE_EVIDENCE",
        );
        print_number(b"NAS:ROLE_SLOT:", slot as u64);
        print_number(b"NAS:RPC_OK:", words[2]);
        print_number(b"NAS:RPC_ERRORS:", words[3]);
        print_number(b"NAS:RIGHTS_DENIED:", words[4]);
        print_number(b"NAS:STACK_TOUCHED:", words[6]);
    }
    require(evidence().roles[NAS].unwrap()[7] == 1, b"NAS_READY");
    require(
        s.processes[VOLUME].status != Status::Dead
            && word(s, VOLUME, 192) == 1
            && word(s, VOLUME, 376) == 0
            && word(s, VOLUME, VOLUME_ATTEMPTS) == u64::from(FAULT),
        b"VOLUME_STATE",
    );
    // ADR-P02-GUEST-VOLUME item 4: both started and wait. The guest's step 3b
    // STATUS is a domain-0 request, so the Key Service has seen no
    // administrative one.
    require(
        s.processes[KEYS].status != Status::Dead
            && word(s, KEYS, KEY_STATE) == 1
            && word(s, KEYS, KEY_ADMIN_SEEN) == 0
            && if RECOVERY_EXIT {
                s.processes[RECOVERY].status == Status::Dead
            } else {
                s.processes[RECOVERY].status != Status::Dead
                    && word(s, RECOVERY, 40) == RECOVERY_WAITING
                    && word(s, RECOVERY, 240) == 0
            },
        b"KEY_SERVICE_STATE",
    );
    let (entropy, _, entropy_idle) = keyring::broker_summary();
    let (published, completed, block_idle) = m5::broker_summary();
    require(
        entropy > 0 && entropy_idle && block_idle && published == completed && published[0] > 0,
        b"BROKER_STATE",
    );
    require(
        if RECOVER || REFUSAL {
            published[1..] == [0, 0]
        } else {
            published[1] > 0 && published[2] > 0
        },
        b"DISK_MODE",
    );
    for (label, value) in [
        (&b"NAS:ENTROPY_BYTES:"[..], entropy),
        (b"NAS:DISK_READS:", published[0]),
        (b"NAS:DISK_WRITES:", published[1]),
        (b"NAS:DISK_FLUSHES:", published[2]),
    ] {
        print_number(label, value);
    }
    serial::write(b"NAS:BROKERS:PASS\n");
    let (_, _, calls) = session::probe_log::of(NAS);
    require(
        calls > 0 && session::probe_log::foreign() == 0,
        b"SESSION_TARGET",
    );
    if SCREEN_STAGE {
        // K, B n2: the screen was queried on every request it sent, as the
        // kernel answered: 20 times in its Active session (the same key and
        // user as the administrator), once and refused when unbound.
        let (hits, first) = session::probe_log::hits(1);
        require(
            hits == if OVERVIEW { 20 } else { 1 }
                && first
                    == Some(if OVERVIEW {
                        (
                            0,
                            [
                                evidence().session[1],
                                SESSION_USER,
                                u64::from(SESSION_ACTIVE),
                            ],
                        )
                    } else {
                        (Error::Type.code(), [0; 3])
                    })
                && session::probe_log::foreign_of(NAS) == 0,
            b"SCREEN_SESSION",
        );
        serial::write(b"NAS:SCREEN_SESSION:PASS\n");
    }
    serial::write(b"NAS:SESSION_TARGET:PASS\n");
    for slot in [VOLUME, KEYS, RECOVERY] {
        if s.processes[slot].status != Status::Dead {
            s.processes[slot].status = Status::Dying;
            s.cleanup(slot);
        }
    }
    let stats = m4::engine().stats();
    require(
        stats.processes == 0
            && stats.handles == 0
            && stats.nodes == 0
            && stats.endpoints == 0
            && stats.queued_messages == 0
            && stats.block_objects == 0
            && stats.entropy_objects == 0
            && stats.launch_objects == 0
            && stats.process_objects == 0
            && stats.network_objects == 0
            && m4::engine().check_invariants()
            && m4::engine().session_orphans(&mut [0; MAX_PROCESSES]) == 0
            && m4::engine().live_sessions() == 0
            && holders_ok(None),
        b"ENGINE_CLEANUP",
    );
    let grown = s
        .kernel
        .owned_table_count()
        .checked_sub(evidence().kernel_tables)
        .unwrap();
    require(
        s.free_count().checked_add(grown) == Some(s.free_baseline),
        b"FRAME_CLEANUP",
    );
    serial::write(b"NAS:CLEANUP:PASS\n");
    // K note 1 on #815: a refusal case passes only after its verdict ran.
    require(!REFUSAL || evidence().refused, b"REFUSAL_UNRUN");
    if INVITE_REFUSAL {
        // K condition 4: the measured margin to the 20,000-tick stage limit,
        // which also bounds the guest's 6000-tick expiry wait.
        print_number(b"NAS:STAGE_TICKS:", s.ticks);
    }
    serial::write(if RECOVER {
        b"NAS:CASE:RECOVER:PASS\n"
    } else if INTERRUPT {
        b"NAS:CASE:INTERRUPT:PASS\n"
    } else if REPAIR {
        b"NAS:CASE:REPAIR:PASS\n"
    } else if OFFLINE {
        b"NAS:CASE:OFFLINE:PASS\n"
    } else if RESUME {
        b"NAS:CASE:RESUME:PASS\n"
    } else if REVOKE_INTERRUPT {
        b"NAS:CASE:REVOKE_INTERRUPT:PASS\n"
    } else if REVOKE_REPAIR {
        b"NAS:CASE:REVOKE_REPAIR:PASS\n"
    } else if FAULT_PURGE {
        b"NAS:CASE:FAULT_PURGE:PASS\n"
    } else if FAULT_COMMIT {
        b"NAS:CASE:FAULT_COMMIT:PASS\n"
    } else if ADMIN_UNBOUND {
        b"NAS:CASE:ADMIN_UNBOUND:PASS\n"
    } else if ADMIN_LOCKED {
        b"NAS:CASE:ADMIN_LOCKED:PASS\n"
    } else if OTHER_USER {
        b"NAS:CASE:RECOVER_OTHER_USER:PASS\n"
    } else if OVERVIEW {
        b"NAS:CASE:OVERVIEW:PASS\n"
    } else if OVERVIEW_UNBOUND {
        b"NAS:CASE:OVERVIEW_UNBOUND:PASS\n"
    } else if INVITE_REFUSAL {
        b"NAS:CASE:INVITE_REFUSAL:PASS\n"
    } else if SPOOF {
        b"NAS:CASE:KEY1_SPOOF:PASS\n"
    } else {
        b"NAS:CASE:NORMAL:PASS\n"
    });
    serial::write(b"M1:PASS\n");
    serial::exit(0x10)
}
/// P04 box 2: the screen has exited (bound) or been reaped (unbound), its
/// words recorded; only now may the administrator revoke and evict.
fn screen_done(s: &mut State) {
    let words = evidence().roles[SCREEN].unwrap();
    require(
        words[0] == if OVERVIEW { 1 } else { REFUSED } && word(s, ADMIN, GO_WORD) == 0,
        b"SCREEN_RESULT",
    );
    put(s, ADMIN, GO_WORD, 1);
    serial::write(b"NAS:SCREEN_DONE:PASS\n");
}
/// P04 box 1 refusal verdict (K3, K5, B5). The NAS and the waiting
/// administrator are reaped like the crash stages' administrator; the PASS
/// rests on the kernel's own record of the NAS's one session call, never on
/// what ring 3 reports about it. The read-only disk pins the unchanged state.
fn refusal(s: &mut State) {
    let admin = s.processes[ADMIN].pid;
    for slot in [NAS, ADMIN] {
        require(evidence().roles[slot].is_none(), b"REFUSAL_EXITED");
        evidence().roles[slot] = Some(WORDS.map(|offset| word(s, slot, offset)));
        s.processes[slot].status = Status::Dying;
        s.cleanup(slot);
    }
    let [observe, key] = evidence().session;
    let (log, count, total) = session::probe_log::of(NAS);
    let call = log[0];
    let (rax, head) = if ADMIN_UNBOUND {
        (Error::Type.code(), [0; 3])
    } else {
        let state = if ADMIN_LOCKED {
            SESSION_LOCKED
        } else {
            SESSION_ACTIVE
        };
        (0, [key, SESSION_USER, u64::from(state)])
    };
    require(
        total == 1
            && count == 1
            && call.number == session::SESSION_OF
            && call.args == [observe, admin]
            && call.rax == rax
            && call.record[..3] == head
            && session::probe_log::foreign() == 0,
        b"SESSION_REFUSAL",
    );
    serial::write(b"NAS:ADMIN_REFUSED:PASS\n");
    evidence().refused = true;
}
/// ADR-P02-GUEST-VOLUME-20261209 item 1, guest `CLIENT_AUTHORITY`: the guest's
/// only new pair reaches the domain-1 volume ingress, never the NAS's domain-0
/// ingress, its reply RECV is the volume's domain-1 reply target, and neither
/// handle carries an entropy, block, launch or network right.
fn guest_volume_authority(
    e: &capability_core::Engine,
    [guest, volume]: [u64; 2],
    [send, reply]: [u64; 2],
    [domain1, domain0]: [u64; 2],
    volume_reply: u64,
) {
    let target = e.endpoint_object(guest, send).ok();
    let paired = e.endpoint_object(guest, reply).ok();
    require(
        target.is_some()
            && target == e.endpoint_object(volume, domain1).ok()
            && target != e.endpoint_object(volume, domain0).ok()
            // B N1 (#1025 c7581593457): the volume's replies reach exactly
            // the guest's reply RECV.
            && paired.is_some()
            && paired == e.endpoint_object(volume, volume_reply).ok()
            && [send, reply].iter().all(|&h| {
                e.check_entropy(guest, h).is_err()
                    && e.check_block(guest, h, BLOCK_READ).is_err()
                    && e.check_launch(guest, h).is_err()
                    && e.check_network(guest, h).is_err()
            }),
        b"CLIENT_AUTHORITY",
    );
}
/// K/B N3 conditions (b) and (c), #592 add. 17: VOLUME word 168, the domain-1
/// client identity `serve` binds root 1 to, must be the PID that holds a SEND
/// reaching the domain-1 ingress (`guest_volume_authority` already proved that
/// handle is the guest's only one and targets no other ingress), and must
/// differ from the domain-0 client in word 160. Identity and channel can then
/// not drift apart; the service's own `clients[0] != clients[1]` refusal stays.
fn domain1_identity(e: &capability_core::Engine, s: &State, [send, domain1]: [u64; 2]) {
    let client = word(s, VOLUME, 168);
    let target = e.endpoint_object(client, send).ok();
    require(
        client != 0
            && client != word(s, VOLUME, 160)
            && e.check_endpoint(client, send, SEND).is_ok()
            && target.is_some()
            && target == e.endpoint_object(word(s, VOLUME, 176), domain1).ok(),
        b"CLIENT_AUTHORITY",
    );
}
/// ADR-P02-GUEST-VOLUME-20261209 item 1: guest words 88/96/184 mirror the NAS's
/// volume client layout (SEND, reply RECV, volume PID), here for domain 1.
fn guest_volume_words(s: &State, [send, reply, volume]: [u64; 3]) {
    for (offset, value) in [(88, send), (96, reply), (184, volume)] {
        put(s, GUEST, offset, value);
    }
}
/// ADR-P02-GUEST-VOLUME-20261209 item 5(d), both directions. `held` lists the
/// manifest handles of every process; the free-slot equation proves each list
/// complete. Only the recovery principal holds a SEND to the administrative
/// KEY1 ingress (the Key Service holds its RECV, nobody else any handle). The
/// recovery principal holds exactly that SEND, its own reply RECV and the blob
/// pair with the guest. The guest holds exactly its NAS, coordination and
/// domain-1 volume handles, the KEY1 `app` SEND (domain 0, never the unused
/// domain-1 or the administrative ingress), one shared RECV for the KEY1 reply
/// and the blob (option b) and its blob SEND. That shared RECV has exactly two
/// SEND holders, the Key Service and the recovery principal, which are
/// distinct processes (K condition 4); only the spoof stage adds `spoof`.
fn key_custody_authority(
    e: &capability_core::Engine,
    held: &[(u64, &[u64])],
    [keys, recovery, guest]: [u64; 3],
    [admin_recv, app_recv, unused_recv]: [u64; 3],
    [admin_send, reply, blob_send, blob_recv]: [u64; 4],
    [guest_key, shared, guest_blob_send, key_reply]: [u64; 4],
    spoof: Option<(u64, u64)>,
) {
    let object = |pid, handle| e.endpoint_object(pid, handle).ok();
    let admin = object(keys, admin_recv);
    let functional = |pid, h| {
        e.check_entropy(pid, h).is_ok()
            || e.check_block(pid, h, BLOCK_READ).is_ok()
            || e.check_launch(pid, h).is_ok()
            || e.check_network(pid, h).is_ok()
    };
    let mut admin_senders = 0;
    let shared_object = object(guest, shared);
    let mut shared_senders = 0;
    let mut complete = admin.is_some() && shared_object.is_some();
    for &(pid, handles) in held {
        complete &= e.available_slots(pid) == MAX_SLOTS - 1 - handles.len();
        for &h in handles {
            if object(pid, h) == shared_object && e.check_endpoint(pid, h, SEND).is_ok() {
                // (a2) condition 2: the spoof holder exists only when its
                // feature selected it at compile time.
                complete &= (pid == keys && h == key_reply)
                    || (pid == recovery && h == blob_send)
                    || spoof == Some((pid, h));
                shared_senders += 1;
            }
            if object(pid, h) == admin {
                let send = e.check_endpoint(pid, h, SEND).is_ok();
                complete &= (pid == recovery && h == admin_send && send)
                    || (pid == keys && h == admin_recv && !send);
                admin_senders += usize::from(send);
            }
        }
        if pid == recovery || pid == guest {
            complete &= handles.iter().all(|&h| !functional(pid, h));
        }
    }
    let app = object(keys, app_recv);
    require(
        complete
            && admin_senders == 1
            && held.iter().any(|&(pid, h)| pid == recovery && h.len() == 4)
            && object(recovery, reply).is_some()
            && e.check_endpoint(recovery, reply, SEND).is_err()
            && object(recovery, blob_send).is_some()
            && shared_senders == 2 + usize::from(spoof.is_some())
            && keys != recovery
            && e.check_endpoint(guest, shared, SEND).is_err()
            && object(recovery, blob_send) == shared_object
            && object(keys, key_reply) == shared_object
            && object(recovery, blob_recv) == object(guest, guest_blob_send)
            && e.check_endpoint(recovery, blob_send, SEND).is_ok()
            && e.check_endpoint(recovery, blob_recv, SEND).is_err()
            && app.is_some()
            && object(guest, guest_key) == app
            && app != admin
            && app != object(keys, unused_recv),
        b"KEY_CUSTODY",
    );
    if spoof.is_some() {
        serial::write(b"NAS:INJECT:KEY1_SPOOF:PASS\n");
    }
    serial::write(b"NAS:KEY_CUSTODY:PASS\n");
}

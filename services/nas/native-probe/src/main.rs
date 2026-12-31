#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! One acceptance ELF, isolated manifest roles. Code possession is not
//! authority: only the role-specific kernel-granted endpoints authorize use.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("native NAS probe requires Baryon OS, never host int80");

#[path = "../../../../sdk/examples/system/src/support.rs"]
mod support;

use core::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use nieuw_os_nas_client::{Client as SyncClient, State};
use nieuw_os_nas_core::{
    Entropy, Error as NasError, NamespaceStatus, Service, Session, Upload, Workspace, TOKEN_BYTES,
};
use nieuw_os_nas_probe::shared_recv::{
    Accepted, Dropped, SharedRecv, BLOB_BYTES, BLOB_TAG, KEY1_SIZE, KEY1_TAG,
};
use nieuw_os_nas_probe::{
    dispatch, user_principal, volume_transport, Delivery, Frame, Ingress, LocalBinding, NaspRemote,
    Op, RequestContext, SIZE, TAG,
};
use nieuw_os_nas_volume::VolumeStorage;
use nieuw_os_sdk_runtime::{
    clock::{self, TimerCancellation, TimerRegistration, WaitOutcome},
    entropy::EntropySource,
    memory, native, Error, Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition,
};
use volume_core::{client::Client, client::Transport, wire, Status};

const COORD: u64 = TAG + 1;
/// P04 box 1, NAS words written by the kernel manifest: the NAS's
/// `SESSION_OBSERVE` handle, and the FIXTURE administrator `user_id` that
/// `initialize` stores (never taken from whichever process calls first).
const OBSERVE: u64 = 480;
const ADMIN_USER: u64 = 488;
// Written only by the fixture kernel after observing the normal guest exit.
const GUEST_EXITED: u64 = 200;
const LIMIT: usize = 500_000;
const STACK_BASE: u64 = 0x7ffef000;
const STACK_END: u64 = 0x7ffff000;
const CANARY: u64 = 0xa55ac33ca55ac33c;
// Startup word 112: the fixture stage chosen by the kernel manifest.
const COLD: u64 = 1;
const INTERRUPT: u64 = 2;
const REPAIR: u64 = 3;
/// P02-T3: boot 1 commits, then edits offline after the NAS exits; boot 2
/// recovers the NAS on the same disk and reconciles through Head.
const OFFLINE: u64 = 4;
const RESUME: u64 = 5;
/// P04 LP-25 revoke window: boot 1 dies after revoke's volume WRITE and before
/// its history PURGE; boot 2 repairs that image and completes the eviction.
const REVOKE_INTERRUPT: u64 = 6;
const REVOKE_REPAIR: u64 = 7;
/// P04 box 5: on the offline image, a `test-volume-fault` volume service
/// answers revoke's history PURGE (8) or snapshot COMMIT (9) with `Io`.
const FAULT_PURGE: u64 = 8;
const FAULT_COMMIT: u64 = 9;
/// P04 box 1, on the normal image, read-only: the administrator is unbound
/// (10), `Locked` (11) or an `Active` session of another FIXTURE user (12).
const ADMIN_UNBOUND: u64 = 10;
const ADMIN_LOCKED: u64 = 11;
const OTHER_USER: u64 = 12;
/// P04 box 2 (LP-21; B RB1-RB3, K c7386214864): the normal flow plus the
/// read-only screen (role 4) in the administrator session (13), or
/// registered with no session (14).
const OVERVIEW: u64 = 13;
const OVERVIEW_UNBOUND: u64 = 14;
/// R41/FR-P01-S1 (B c7545472773): native invitation refusals on a fresh
/// writable store: forged nonce, wrong ingress, replay and expiry.
const INVITE_REFUSAL: u64 = 15;
/// Invite-refusal stage: the absolute bound on one coordination wait, in
/// monotonic ticks. It covers the 6000-tick product invitation lifetime;
/// the kernel stage timeout (20,000 ticks) fails the boot before it.
const REFUSAL_WAIT: u64 = 9000;
/// Screen stages, NAS words written by the kernel manifest: the overview
/// ingress RECV, the SEND to the screen's reply endpoint, the screen PID.
const OVERVIEW_RECV: u64 = 496;
const SCREEN_REPLY: u64 = 504;
const SCREEN_PID: u64 = 512;
/// Refusal stages: administrator word 40 while it waits to be reaped.
const REFUSED: u64 = 4;
/// Recovery principal (role 5) word 40 once its startup handles are checked.
const RECOVERY_WAITING: u64 = 5;
/// Word 40 = 3 and exit 4: the fixture exit of a NAS that saw the injected
/// `Io` and is poisoned. Never 0 (success), 1 (step failure) or 2/3.
const FAULTED: u64 = 3;
/// Fault stages only: the volume operation whose `Io` reply the NAS must see.
static FAULT_OPERATION: AtomicU16 = AtomicU16::new(0);
static FAULT_SEEN: AtomicBool = AtomicBool::new(false);
// Guest word 216 = 1 only after the fixture kernel observed the NAS exit.
const NAS_EXITED: u64 = 216;
// NAS word 208 = 1 only after the repair boot saw `ReopenRequired`, purged the
// retained history and recovered. Word 40 = 2 marks the fixture interruption.
const REPAIRED: u64 = 208;
const INTERRUPTED: u64 = 2;
/// NAS word that names the error behind a failed startup step.
const ERROR_DETAIL: u64 = 248;
/// Interrupt stages only: PURGE requests left before the NAS process dies.
/// P04-T1 arms 2 on an Evict of an Active namespace (revoke's PURGE, then
/// evict's), so the process exits after evict's WRITE ACK and before its PURGE.
/// The revoke-window stage arms 1 on the administrator's Revoke of an Active
/// namespace, so the process exits after revoke's WRITE ACK and before its PURGE.
static PURGES_BEFORE_EXIT: AtomicUsize = AtomicUsize::new(0);

// SAFETY: This acceptance manifest maps exactly this private 64-KiB RW/NX
// stack before entry, with no arguments on it. No Rust frame exists yet.
// The probe never returns through the initial unused return word.
core::arch::global_asm!(
    r#"
.section .text.entry,"ax",@progbits
.global _start
.type _start,@function
_start:
    cld
    mov rdi, 0x7ffef000
    mov rcx, 8192
    mov rax, 0xa55ac33ca55ac33c
    rep stosq
    jmp nas_main
.size _start, .-_start
"#
);

fn finish() -> ! {
    stack_mark();
    support::put(40, 1);
    native::exit(0)
}

/// Fixture crash point: the NAS process exits with a distinct code and word
/// 40 = 2, never 1, so the kernel cannot mistake it for success or failure.
fn interrupted() -> ! {
    stack_mark();
    support::put(40, INTERRUPTED);
    native::exit(3)
}

/// Fault stages only: the NAS saw the injected volume `Io`, answered the
/// revoke `Unknown` and the administrator's Shutdown `ReopenRequired`. The
/// poisoned core can never shut down; this fixture exit ends the boot.
fn volume_faulted() -> ! {
    stack_mark();
    support::put(40, FAULTED);
    native::exit(4)
}

#[inline(never)]
fn stack_mark() {
    let stack: u64;
    // SAFETY: Read the current stack register only; no memory or flags changed.
    unsafe {
        core::arch::asm!("mov {}, rsp", out(reg) stack, options(nomem, nostack, preserves_flags));
    }
    let limit = stack & !7;
    check((STACK_BASE..STACK_END).contains(&limit), 101);
    let mut at = STACK_BASE;
    while at < limit {
        // SAFETY: The entry initialized every word. Only inactive stack below
        // current RSP is inspected, never a live Rust frame/borrow. All crates
        // are built with no-redzone; no allocator uses this range.
        if unsafe { (at as *const u64).read_volatile() } != CANARY {
            break;
        }
        at += 8;
    }
    support::put(448, STACK_END - at);
}

fn fail(step: u64) -> ! {
    support::put(240, step);
    native::exit(1)
}
/// As [`fail`], and keeps why: word 248 is the position of the NAS error in
/// `nieuw_os_nas_core::Error`, counted from 1. 0 means that no error was kept.
fn fail_with(step: u64, error: NasError) -> ! {
    support::put(ERROR_DETAIL, error as u64 + 1);
    fail(step)
}
fn check(ok: bool, step: u64) {
    if !ok {
        fail(step);
    }
}
#[inline(never)]
fn bump(at: u64) {
    support::put(
        at,
        support::word(at).checked_add(1).unwrap_or_else(|| fail(90)),
    );
}
#[inline(never)]
fn handle(at: u64) -> Handle {
    Handle::from_raw(support::word(at)).unwrap_or_else(|_| fail(91))
}
/// Startup bytes 256..296 and 296..336: the exact boot-1 session and upload
/// handles (see CONTRACT.md). The normal guest publishes them here for the
/// kernel's private test handoff; the cold guest receives them here from it.
const REPLAY_SESSION: u64 = 256;
const REPLAY_UPLOAD: u64 = 296;
fn cold_replay_token(offset: u64) -> [u8; TOKEN_BYTES] {
    check(
        offset.is_multiple_of(8) && offset + TOKEN_BYTES as u64 <= 1024,
        102,
    );
    let mut token = [0; TOKEN_BYTES];
    for word in 0..TOKEN_BYTES / 8 {
        let start = word * 8;
        token[start..start + 8]
            .copy_from_slice(&support::word(offset + start as u64).to_le_bytes());
    }
    token
}
fn publish_replay_token(offset: u64, token: &[u8; TOKEN_BYTES]) {
    check(
        offset.is_multiple_of(8) && offset + TOKEN_BYTES as u64 <= 1024,
        105,
    );
    for word in 0..TOKEN_BYTES / 8 {
        let start = word * 8;
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&token[start..start + 8]);
        support::put(offset + start as u64, u64::from_le_bytes(bytes));
    }
}
#[inline(never)]
fn send(to: SendEndpoint, tag: u64, bytes: &[u8]) -> Result<(), Error> {
    let message = Outgoing::new(tag, bytes)?;
    for _ in 0..LIMIT {
        bump(8);
        match native::send(to, &message) {
            Ok(()) => return Ok(()),
            Err(error) if error.is_again() => native::yield_now()?,
            Err(error) => return Err(error),
        }
    }
    Err(Error::Kernel(-13))
}
#[inline(never)]
fn receive<const N: usize>(from: ReceiveEndpoint, peer: u64, tag: u64) -> Result<[u8; N], Error> {
    for _ in 0..LIMIT {
        bump(8);
        match native::receive(from) {
            Ok(message) => {
                if message.cap_count() != 0 {
                    native::close_received_caps(&message)?;
                    return Err(Error::InvalidReturn);
                }
                if message.sender() != peer || message.tag() != tag || message.payload().len() != N
                {
                    return Err(Error::InvalidReturn);
                }
                let mut bytes = [0; N];
                bytes.copy_from_slice(message.payload());
                return Ok(bytes);
            }
            Err(error) if error.is_again() => native::yield_now()?,
            Err(error) => return Err(error),
        }
    }
    Err(Error::Kernel(-13))
}

struct Rpc {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    peer: u64,
    next: u64,
}
impl Rpc {
    fn new(send_at: u64, receive_at: u64, peer_at: u64) -> Self {
        Self {
            send: SendEndpoint::from_handle(handle(send_at)),
            receive: ReceiveEndpoint::from_handle(handle(receive_at)),
            peer: support::word(peer_at),
            next: 1,
        }
    }
    fn exchange<const N: usize>(&mut self, tag: u64, bytes: &[u8; N]) -> Result<[u8; N], Error> {
        send(self.send, tag, bytes)?;
        receive(self.receive, self.peer, tag)
    }
    #[inline(never)]
    fn call(&mut self, mut request: Frame, status: Option<NasError>) -> Frame {
        request.request = self.next;
        self.next = self.next.checked_add(1).unwrap_or_else(|| fail(92));
        let bytes = request.encode(false).unwrap_or_else(|_| fail(93));
        let bytes = self.exchange(TAG, &bytes).unwrap_or_else(|_| fail(94));
        let reply = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(95));
        check(
            reply.op == request.op && reply.request == request.request && reply.status == status,
            96,
        );
        bump(if status.is_none() { 400 } else { 408 });
        reply
    }
}
impl Transport for Rpc {
    fn call(&mut self, bytes: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        if wire::header(bytes).operation == wire::PURGE {
            match PURGES_BEFORE_EXIT.load(Ordering::Relaxed) {
                0 => {}
                1 => interrupted(),
                left => PURGES_BEFORE_EXIT.store(left - 1, Ordering::Relaxed),
            }
        }
        let reply = volume_transport::exchange(
            || send(self.send, wire::TAG, bytes),
            || receive(self.receive, self.peer, wire::TAG),
        );
        let armed = FAULT_OPERATION.load(Ordering::Relaxed);
        if let Ok(body) = &reply {
            if armed != 0
                && wire::header(bytes).operation == armed
                && wire::header(body).status == Status::Io as i32
            {
                FAULT_SEEN.store(true, Ordering::Relaxed);
            }
        }
        reply
    }
}

struct NativeEntropy(EntropySource);
impl Entropy for NativeEntropy {
    fn fill(&mut self, out: &mut [u8; 32]) -> Result<(), NasError> {
        let ticket = nieuw_os_nas_probe::request_entropy_ticket(
            LIMIT,
            || native::entropy_request(self.0, out.len()),
            native::yield_now,
        )?;
        native::entropy_wait(self.0, ticket, out, LIMIT).map_err(|_| NasError::Entropy)
    }
}

fn volume_storage(first_request: u64) -> VolumeStorage<Rpc> {
    VolumeStorage::new(Client::new(Rpc::new(88, 96, 184), 1, first_request), 0)
        .unwrap_or_else(|_| fail(3))
}

fn server(mode: u64) -> ! {
    let recover = matches!(
        mode,
        COLD | REPAIR
            | RESUME
            | REVOKE_REPAIR
            | FAULT_PURGE
            | FAULT_COMMIT
            | ADMIN_UNBOUND
            | ADMIN_LOCKED
            | OTHER_USER
    );
    FAULT_OPERATION.store(
        match mode {
            FAULT_PURGE => wire::PURGE,
            FAULT_COMMIT => wire::COMMIT,
            _ => 0,
        },
        Ordering::Relaxed,
    );
    let binding =
        LocalBinding::new(support::word(160), support::word(168)).unwrap_or_else(|_| fail(1));
    // RB1: the overview ingress is a third RECV of this process; the endpoint
    // a request arrived on, never a request field, selects its op set.
    let viewer = matches!(mode, OVERVIEW | OVERVIEW_UNBOUND);
    let binding = if viewer {
        // Bound in the unbound stage too, so the refusal there is the
        // kernel's session answer, not the PID pin.
        binding
            .with_viewer(support::word(SCREEN_PID))
            .unwrap_or_else(|_| fail(14))
    } else {
        binding
    };
    let ingresses = [
        (Ingress::Administrator, 56, 72),
        (Ingress::Guest, 64, 80),
        (Ingress::Viewer, OVERVIEW_RECV, SCREEN_REPLY),
    ];
    let ingresses = &ingresses[..if viewer { 3 } else { 2 }];
    check(
        core::mem::size_of::<Workspace>() <= memory::INITIAL_HEAP_BYTES as usize
            && memory::HEAP_BASE.is_multiple_of(core::mem::align_of::<Workspace>() as u64),
        2,
    );
    // SAFETY: This manifest maps the initial 64-KiB private RW/NX heap for
    // this single-thread process. No allocator or other heap user exists in
    // this ELF. Called once; the exclusive reference lives until process exit.
    // `write` constructs a valid Workspace, not a zero-bit-layout assumption.
    let work = unsafe {
        let pointer = memory::HEAP_BASE as *mut Workspace;
        pointer.write(Workspace::new());
        &mut *pointer
    };
    let storage = volume_storage(1);
    let mut entropy = NativeEntropy(EntropySource::from_handle(handle(48)));
    let mut service = if matches!(mode, REPAIR | REVOKE_REPAIR) {
        // Explicit startup repair, never an implicit retry: plain recovery
        // must refuse the retained history first. Cleanup validates the
        // current snapshot before purging, so it cannot pick older authority.
        match Service::recover(storage, &mut entropy, &mut *work) {
            Err(NasError::ReopenRequired) => {}
            Err(error) => fail_with(11, error),
            Ok(_) => fail(11),
        }
        volume_storage(1 << 20)
            .finish_cleanup()
            .unwrap_or_else(|error| fail_with(12, error));
        support::put(REPAIRED, 1);
        Service::recover(volume_storage(2 << 20), &mut entropy, work)
    } else if recover {
        Service::recover(storage, &mut entropy, work)
    } else {
        Service::initialize(
            storage,
            user_principal(support::word(ADMIN_USER)).unwrap_or_else(|_| fail(13)),
            &mut entropy,
            work,
        )
    }
    .unwrap_or_else(|error| fail_with(4, error));
    support::put(192, 1);
    // A refusal stage reaps this process, so record the stack depth now too.
    stack_mark();
    let observe = support::word(OBSERVE);
    // The kernel record of the kernel-supplied sender; any refusal is `None`.
    let session = |sender| native::session_of(observe, sender).ok();
    loop {
        for &(ingress, root, reply) in ingresses {
            bump(8);
            let message = match native::receive(ReceiveEndpoint::from_handle(handle(root))) {
                Ok(message) => message,
                Err(error) if error.is_again() => continue,
                Err(_) => fail(5),
            };
            if message.cap_count() != 0 {
                native::close_received_caps(&message).unwrap_or_else(|_| fail(6));
                bump(424);
                continue;
            }
            if message.tag() != TAG || message.payload().len() != SIZE {
                bump(424);
                continue;
            }
            let mut bytes = [0; SIZE];
            bytes.copy_from_slice(message.payload());
            if mode == INTERRUPT && bytes[6..8] == (Op::Evict as u16).to_le_bytes() {
                PURGES_BEFORE_EXIT.store(2, Ordering::Relaxed);
            }
            // Only the administrator's Revoke: the guest's own Revoke attempt is
            // denied without a publication and must not arm a later PURGE.
            if mode == REVOKE_INTERRUPT
                && matches!(ingress, Ingress::Administrator)
                && bytes[6..8] == (Op::Revoke as u16).to_le_bytes()
            {
                PURGES_BEFORE_EXIT.store(1, Ordering::Relaxed);
            }
            let now = native::monotonic_ticks().unwrap_or_else(|_| fail(7));
            let context = RequestContext {
                binding: &binding,
                ingress,
                sender: message.sender(),
                now,
                recover,
                session: &session,
            };
            match dispatch(&mut service, &context, &bytes, &mut entropy) {
                Ok((bytes, shutdown)) => {
                    let frame = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(8));
                    bump(if frame.status.is_none() { 400 } else { 408 });
                    send(SendEndpoint::from_handle(handle(reply)), TAG, &bytes)
                        .unwrap_or_else(|_| fail(9));
                    if shutdown {
                        finish();
                    }
                    if FAULT_SEEN.load(Ordering::Relaxed)
                        && matches!(ingress, Ingress::Administrator)
                        && frame.op == Op::Shutdown
                        && frame.status == Some(NasError::ReopenRequired)
                    {
                        volume_faulted();
                    }
                }
                Err(NasError::Denied) => bump(416),
                Err(_) => bump(424),
            }
        }
        native::yield_now().unwrap_or_else(|_| fail(10));
    }
}

#[inline(never)]
fn notify(op: u8) {
    send(SendEndpoint::from_handle(handle(72)), COORD, &[op]).unwrap_or_else(|_| fail(20));
}
#[inline(never)]
fn wait(op: u8) {
    let bytes: [u8; 1] = receive(
        ReceiveEndpoint::from_handle(handle(80)),
        support::word(168),
        COORD,
    )
    .unwrap_or_else(|_| fail(21));
    check(bytes == [op], 22);
}
#[inline(never)]
fn named(op: Op, namespace: [u8; 32]) -> Frame {
    let mut frame = Frame::new(op, 1);
    frame.namespace = namespace;
    frame
}
/// Step 3b (a2), spoof stage only: the kernel-delegated SEND on the guest's
/// shared KEY1 RECV (administrator word 624, 0 in every other stage).
const SPOOF_SEND: u64 = 624;

// KEY1 STATUS (request 1) before any key allocation. Even a blocked
// service replies Ok, so check the body and canonical padding as well.
const INITIAL_STATUS: [u8; KEY1_SIZE] = {
    let mut reply = [0; KEY1_SIZE];
    reply[0] = 0x81;
    reply[2] = 18;
    reply[4] = 1;
    reply[16] = 1; // Ready, no health failure, zero keys in all four domains.
    reply[27] = 4; // 1024 startup entropy bytes, little-endian at 26..34.
    reply
};

fn admin(recover: bool) -> ! {
    if support::word(SPOOF_SEND) != 0 {
        // Before the invitation, so the message is queued ahead of the guest's
        // KEY1 STATUS. It copies the Key Service's STATUS reply exactly, so
        // only the kernel-stamped sender PID can make the guest drop it.
        send(
            SendEndpoint::from_handle(handle(SPOOF_SEND)),
            KEY1_TAG,
            &INITIAL_STATUS,
        )
        .unwrap_or_else(|_| fail(191));
    }
    let mut rpc = Rpc::new(56, 64, 160);
    let invitation = if recover {
        let usage = rpc.call(Frame::new(Op::UsageAt, 1), None);
        // The repaired revoke-window image is still Revoked with the guest's
        // 96-byte ciphertext copy; the evict below removes it.
        let (status, used) = if support::word(112) == REVOKE_REPAIR {
            (NamespaceStatus::Revoked, 96)
        } else {
            (NamespaceStatus::Evicted, 0)
        };
        check(
            usage.data[0] == status as u8
                && usage.data[4..12] == [used, 0, 0, 0, 0, 0, 0, 0]
                && usage.revision == 2,
            30,
        );
        usage
    } else {
        let mut create = Frame::new(Op::Invite, 1);
        create.value = 128;
        rpc.call(create, None)
    };
    let namespace = invitation.namespace;
    send(
        SendEndpoint::from_handle(handle(72)),
        COORD,
        &invitation.encode(true).unwrap_or_else(|_| fail(31)),
    )
    .unwrap_or_else(|_| fail(32));
    if !recover {
        wait(1);
        let usage = rpc.call(named(Op::Usage, namespace), None);
        check(
            usage.data[0] == NamespaceStatus::Active as u8
                && u32::from_le_bytes(usage.data[4..8].try_into().unwrap()) == 96
                && u32::from_le_bytes(usage.data[8..12].try_into().unwrap()) == 32,
            33,
        );
        notify(4);
        wait(5);
        let usage = rpc.call(named(Op::Usage, namespace), None);
        check(usage.data[4..12] == [96, 0, 0, 0, 0, 0, 0, 0], 35);
        notify(6);
        wait(7);
        let usage = rpc.call(named(Op::Usage, namespace), None);
        check(usage.data[4..12] == [96, 0, 0, 0, 32, 0, 0, 0], 36);
        let mut quota = named(Op::SetQuota, namespace);
        quota.value = 127;
        rpc.call(quota, Some(NasError::Quota));
        let mut quota = named(Op::SetQuota, namespace);
        quota.value = 256;
        rpc.call(quota, None);
        let usage = rpc.call(named(Op::Usage, namespace), None);
        check(
            usage.value == 256 && usage.data[4..12] == [96, 0, 0, 0, 32, 0, 0, 0],
            37,
        );
        rpc.call(named(Op::Revoke, namespace), None);
        notify(2);
    }
    wait(3);
    rpc.call(named(Op::Evict, namespace), None);
    let usage = rpc.call(named(Op::Usage, namespace), None);
    check(
        usage.data[0] == NamespaceStatus::Evicted as u8 && usage.data[4..12] == [0; 8],
        34,
    );
    if !recover {
        let mut create = Frame::new(Op::Invite, 1);
        create.value = 128;
        let invitation = rpc.call(create, None);
        check(invitation.namespace != namespace, 38);
        send(
            SendEndpoint::from_handle(handle(72)),
            COORD,
            &invitation.encode(true).unwrap_or_else(|_| fail(31)),
        )
        .unwrap_or_else(|_| fail(32));
        // Readiness is only coordination. Only the kernel exit observation
        // permits the offline revoke/evict below; no yield count proves death.
        wait(8);
        let mut exited = false;
        for _ in 0..LIMIT {
            if support::word(GUEST_EXITED) == 1 {
                exited = true;
                break;
            }
            native::yield_now().unwrap_or_else(|_| fail(39));
        }
        check(exited, 39);
        let namespace = invitation.namespace;
        let usage = rpc.call(named(Op::Usage, namespace), None);
        check(
            usage.data[0] == NamespaceStatus::Active as u8
                && usage.data[4..12] == [0, 0, 0, 0, 32, 0, 0, 0],
            50,
        );
        rpc.call(named(Op::Revoke, namespace), None);
        let usage = rpc.call(named(Op::Usage, namespace), None);
        check(
            usage.data[0] == NamespaceStatus::Revoked as u8 && usage.data[4..12] == [0; 8],
            51,
        );
        rpc.call(named(Op::Evict, namespace), None);
        let usage = rpc.call(named(Op::Usage, namespace), None);
        check(
            usage.data[0] == NamespaceStatus::Evicted as u8 && usage.data[4..12] == [0; 8],
            52,
        );
    }
    rpc.call(Frame::new(Op::Shutdown, 1), None);
    finish()
}

/// Step 3b: guest evidence words. 576 = KEY1 replies accepted; 584..608 =
/// dropped unknown-sender, wrong-shape, extra-blob and stale messages.
const KEY1_ACCEPTED: u64 = 576;
const KEY1_DROPPED: [(u64, Dropped); 4] = [
    (584, Dropped::Unknown),
    (592, Dropped::Shape),
    (600, Dropped::Blob),
    (608, Dropped::Stale),
];

/// Step 3b (c): kernel-written guest word once it has reaped the recovery
/// principal (`NAS_EXITED` semantics); only the revoke-repair stage sets it.
const RECOVERY_EXITED: u64 = 568;
/// TEST handshake: 1 after the guest submits STATUS in an open operation,
/// 2 only after the stale reply is refused and the record cannot reopen.
const RECOVERY_OPERATION: u64 = 640;
/// Step 3b (b): blobs the recovery principal queues in the repair stage.
const FLOOD: usize = 4;
/// B N3: guest word set to 1 once a domain-0 object id on its domain-1 volume
/// pair came back `Access`, before any disk access (normal stage only).
const DOMAIN0_REFUSED: u64 = 616;

/// K/B N3: guest word set to 1 once its own domain 1 was served and empty.
const DOMAIN1_SERVED: u64 = 632;

/// B N3: STAT of domain-0 object 1 through the guest's domain-1 pair (words
/// 88/96, peer 184). The volume service binds the domain to the ingress the
/// request arrived on, so the id must be refused, never served. Then the
/// positive case on the same pair: every domain-1 object and collection is
/// served, read-only, and never used, so domain 1 stays untouched on disk.
fn domain1_pair() {
    let mut client = Client::new(Rpc::new(88, 96, 184), 1, 1);
    check(matches!(client.stat(1), Err((Status::Access, 0))), 189);
    support::put(DOMAIN0_REFUSED, 1);
    check(
        volume_core::archive::never_used(&mut client, 1) == Ok(true),
        192,
    );
    support::put(DOMAIN1_SERVED, 1);
}

/// Receives one message on the shared RECV and classifies it on the
/// kernel-stamped sender PID and the shape only.
fn next(shared: &mut SharedRecv, from: ReceiveEndpoint) -> Result<Accepted, Dropped> {
    for _ in 0..LIMIT {
        bump(8);
        match native::receive(from) {
            Ok(message) => {
                let caps = message.cap_count();
                if caps != 0 {
                    native::close_received_caps(&message).unwrap_or_else(|_| fail(182));
                }
                let payload = message.payload();
                let kind = shared.classify(message.sender(), message.tag(), payload.len(), caps);
                if kind == Ok(Accepted::Key1) {
                    check(payload == INITIAL_STATUS, 183);
                }
                return kind;
            }
            Err(error) if error.is_again() => native::yield_now().unwrap_or_else(|_| fail(184)),
            Err(_) => fail(185),
        }
    }
    fail(186)
}

/// One KEY1 STATUS round trip. The reply arrives on the shared RECV (word
/// 528) and is demultiplexed on the kernel-stamped sender PID and the shape
/// only; the expected PIDs are the kernel-written words 536 and 560.
fn key_status() {
    let mut shared =
        SharedRecv::new(support::word(536), support::word(560)).unwrap_or_else(|| fail(180));
    let from = ReceiveEndpoint::from_handle(handle(528));
    let mode = support::word(112);
    if mode == REPAIR {
        // The first queued blob, outside any custody operation, is dropped.
        check(next(&mut shared, from) == Err(Dropped::Blob), 187);
    }
    let exited = mode == REVOKE_REPAIR;
    if exited {
        check(shared.begin(), 197);
    }
    let mut request = [0u8; KEY1_SIZE];
    request[0] = 1; // STATUS, empty body
    request[4..12].copy_from_slice(&1u64.to_le_bytes());
    send(SendEndpoint::from_handle(handle(520)), KEY1_TAG, &request).unwrap_or_else(|_| fail(181));
    if exited {
        support::put(RECOVERY_OPERATION, 1);
        let mut seen = false;
        for _ in 0..LIMIT {
            if support::word(RECOVERY_EXITED) == 1 {
                seen = true;
                break;
            }
            native::yield_now().unwrap_or_else(|_| fail(184));
        }
        check(seen, 188);
        shared.exited(support::word(560));
    }
    loop {
        let kind = next(&mut shared, from);
        if kind == Ok(Accepted::Key1) {
            support::put(KEY1_ACCEPTED, 1);
            break;
        }
        // Fail closed: after the exit the record is stale, so the reply is
        // refused and no further message is awaited.
        if exited && kind == Err(Dropped::Stale) {
            check(!shared.live() && !shared.begin(), 198);
            support::put(RECOVERY_OPERATION, 2);
            break;
        }
    }
    for (at, kind) in KEY1_DROPPED {
        support::put(at, shared.dropped(kind));
    }
}

fn guest(recover: bool) -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let bytes = receive(
        ReceiveEndpoint::from_handle(handle(80)),
        support::word(168),
        COORD,
    )
    .unwrap_or_else(|_| fail(40));
    let invitation = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(41));
    check(
        invitation.op == if recover { Op::UsageAt } else { Op::Invite },
        42,
    );
    key_status();
    if support::word(112) == 0 {
        domain1_pair();
    }
    let namespace = invitation.namespace;
    rpc.call(Frame::new(Op::UsageAt, 1), Some(NasError::Denied));
    rpc.call(named(Op::Revoke, namespace), Some(NasError::Denied));
    check(
        matches!(
            native::receive(ReceiveEndpoint::from_handle(handle(56))),
            Err(Error::Kernel(-5))
        ),
        44,
    );
    bump(416);
    if recover {
        rpc.call(named(Op::Open, namespace), Some(NasError::Denied));
    }
    if recover && support::word(112) == COLD {
        // Exact boot-1 handles from the kernel's private handoff; absent, zero
        // or non-canonical input fails here before any replay request.
        let session = cold_replay_token(REPLAY_SESSION);
        let upload = cold_replay_token(REPLAY_UPLOAD);
        check(Session::from_bytes(&session).is_ok(), 47);
        check(Upload::from_bytes(&upload).is_ok(), 48);
        let mut read = Frame::new(Op::Read, 1);
        read.session = session;
        read.revision = 1;
        rpc.call(read, Some(NasError::Stale));
        let mut replay = Frame::new(Op::Commit, 1);
        replay.session = session;
        replay.upload = upload;
        rpc.call(replay, Some(NasError::Stale));
    } else if recover {
        // Repair boot: no token handoff exists for this image.
        check(cold_replay_token(REPLAY_SESSION) == [0; TOKEN_BYTES], 106);
        check(cold_replay_token(REPLAY_UPLOAD) == [0; TOKEN_BYTES], 107);
    } else {
        check(cold_replay_token(REPLAY_SESSION) == [0; TOKEN_BYTES], 103);
        check(cold_replay_token(REPLAY_UPLOAD) == [0; TOKEN_BYTES], 104);
        let mut accept = named(Op::Accept, namespace);
        accept.value = invitation.value;
        accept.length = 32;
        accept.data[..32].copy_from_slice(&invitation.data[..32]);
        rpc.call(accept, None);
        let session = rpc.call(named(Op::Open, namespace), None).session;
        let mut stage = Frame::new(Op::Stage, 1);
        stage.session = session;
        stage.length = 96;
        for (i, byte) in stage.data[..96].iter_mut().enumerate() {
            *byte = (i * 17 + 9) as u8; // Synthetic opaque bytes, not E2EE proof.
        }
        let upload = rpc.call(stage, None).upload;
        let mut commit = Frame::new(Op::Commit, 1);
        commit.session = session;
        commit.upload = upload;
        check(rpc.call(commit, None).revision == 1, 45);
        let mut read = Frame::new(Op::Read, 1);
        read.session = session;
        read.revision = 1;
        let reply = rpc.call(read, None);
        check(
            reply.length == 96
                && reply.data[..96]
                    .iter()
                    .enumerate()
                    .all(|(i, b)| *b == (i * 17 + 9) as u8),
            46,
        );
        let mut pending = Frame::new(Op::Stage, 1);
        pending.session = session;
        pending.revision = 1;
        pending.length = 32;
        pending.data[..32].fill(0x55);
        let pending = rpc.call(pending, None).upload;
        let mut extra = Frame::new(Op::Stage, 1);
        extra.session = session;
        extra.revision = 1;
        extra.length = 1;
        extra.data[0] = 0x55;
        rpc.call(extra, Some(NasError::Quota));
        notify(1);
        wait(4);
        let mut cancel = Frame::new(Op::Cancel, 1);
        cancel.session = session;
        cancel.upload = pending;
        rpc.call(cancel, None);
        notify(5);
        wait(6);
        let mut retry = Frame::new(Op::Stage, 1);
        retry.session = session;
        retry.revision = 1;
        retry.length = 32;
        retry.data[..32].fill(0x55);
        let pending = rpc.call(retry, None).upload;
        // The exact Stage-reply pair of this boot, published for the private
        // handoff only after both handles were issued by the real NAS core.
        publish_replay_token(REPLAY_SESSION, &session);
        publish_replay_token(REPLAY_UPLOAD, &pending);
        notify(7);
        wait(2);
        let mut old = Frame::new(Op::Commit, 1);
        old.session = session;
        old.upload = pending;
        rpc.call(old, Some(NasError::Stale));
        let mut read = Frame::new(Op::Read, 1);
        read.session = session;
        read.revision = 1;
        rpc.call(read, Some(NasError::Stale));
        rpc.call(named(Op::Open, namespace), Some(NasError::Denied));
    }
    notify(3);
    if !recover {
        let bytes = receive(
            ReceiveEndpoint::from_handle(handle(80)),
            support::word(168),
            COORD,
        )
        .unwrap_or_else(|_| fail(53));
        let invitation = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(54));
        check(
            invitation.op == Op::Invite && invitation.namespace != namespace,
            55,
        );
        let mut accept = named(Op::Accept, invitation.namespace);
        accept.value = invitation.value;
        accept.length = 32;
        accept.data[..32].copy_from_slice(&invitation.data[..32]);
        rpc.call(accept, None);
        let session = rpc
            .call(named(Op::Open, invitation.namespace), None)
            .session;
        let mut held = Frame::new(Op::Stage, 1);
        held.session = session;
        held.length = 32;
        held.data[..32].fill(0x66);
        rpc.call(held, None);
        notify(8);
    }
    finish()
}

/// Interrupt stages: one guest commits synthetic opaque bytes and exits. In
/// P04-T1 the administrator evicts the Active namespace and the NAS dies
/// before evict's history PURGE; in the revoke-window stage it revokes and the
/// NAS dies before revoke's history PURGE. The reply never comes.
fn admin_interrupt(revoke: bool) -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let mut create = Frame::new(Op::Invite, 1);
    create.value = 128;
    let invitation = rpc.call(create, None);
    let namespace = invitation.namespace;
    send(
        SendEndpoint::from_handle(handle(72)),
        COORD,
        &invitation.encode(true).unwrap_or_else(|_| fail(31)),
    )
    .unwrap_or_else(|_| fail(32));
    wait(1);
    let usage = rpc.call(named(Op::Usage, namespace), None);
    check(
        usage.data[0] == NamespaceStatus::Active as u8
            && usage.data[4..12] == [96, 0, 0, 0, 0, 0, 0, 0],
        60,
    );
    let mut cut = named(if revoke { Op::Revoke } else { Op::Evict }, namespace);
    cut.request = rpc.next;
    let bytes = cut.encode(false).unwrap_or_else(|_| fail(61));
    // Publish the waiting marker before the request: the NAS may exit, and the
    // kernel check word 40, before this process runs again after the send.
    stack_mark();
    support::put(40, INTERRUPTED);
    send(rpc.send, TAG, &bytes).unwrap_or_else(|_| fail(62));
    // No reply is expected. The kernel closes the case on the NAS exit and
    // reaps this process; it never reaches the bounded failure below.
    for _ in 0..LIMIT {
        native::yield_now().unwrap_or_else(|_| fail(63));
    }
    fail(64)
}

fn guest_interrupt() -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let bytes = receive(
        ReceiveEndpoint::from_handle(handle(80)),
        support::word(168),
        COORD,
    )
    .unwrap_or_else(|_| fail(40));
    let invitation = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(41));
    check(invitation.op == Op::Invite, 42);
    let namespace = invitation.namespace;
    rpc.call(Frame::new(Op::UsageAt, 1), Some(NasError::Denied));
    rpc.call(named(Op::Revoke, namespace), Some(NasError::Denied));
    check(
        matches!(
            native::receive(ReceiveEndpoint::from_handle(handle(56))),
            Err(Error::Kernel(-5))
        ),
        44,
    );
    bump(416);
    check(cold_replay_token(REPLAY_SESSION) == [0; TOKEN_BYTES], 103);
    check(cold_replay_token(REPLAY_UPLOAD) == [0; TOKEN_BYTES], 104);
    let mut accept = named(Op::Accept, namespace);
    accept.value = invitation.value;
    accept.length = 32;
    accept.data[..32].copy_from_slice(&invitation.data[..32]);
    rpc.call(accept, None);
    let session = rpc.call(named(Op::Open, namespace), None).session;
    let mut stage = Frame::new(Op::Stage, 1);
    stage.session = session;
    stage.length = 96;
    for (i, byte) in stage.data[..96].iter_mut().enumerate() {
        *byte = (i * 17 + 9) as u8; // Synthetic opaque bytes, not E2EE proof.
    }
    let upload = rpc.call(stage, None).upload;
    let mut commit = Frame::new(Op::Commit, 1);
    commit.session = session;
    commit.upload = upload;
    check(rpc.call(commit, None).revision == 1, 45);
    notify(1);
    finish()
}

/// P04 box 5 administrator on the offline image: the namespace is Active with
/// the guest's 96 bytes. Revoke meets the injected volume `Io` and must come
/// back `Unknown`, never success; the poisoned NAS then refuses everything,
/// including Shutdown, with `ReopenRequired`.
fn admin_fault() -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let usage = rpc.call(Frame::new(Op::UsageAt, 1), None);
    check(
        usage.data[0] == NamespaceStatus::Active as u8
            && usage.data[4..12] == [96, 0, 0, 0, 0, 0, 0, 0]
            && usage.revision == 1,
        120,
    );
    let namespace = usage.namespace;
    send(
        SendEndpoint::from_handle(handle(72)),
        COORD,
        &usage.encode(true).unwrap_or_else(|_| fail(121)),
    )
    .unwrap_or_else(|_| fail(122));
    wait(1);
    rpc.call(named(Op::Revoke, namespace), Some(NasError::Unknown));
    rpc.call(named(Op::Usage, namespace), Some(NasError::ReopenRequired));
    rpc.call(Frame::new(Op::Shutdown, 1), Some(NasError::ReopenRequired));
    finish()
}

/// The guest's rights probes run before the fault and change nothing.
fn guest_fault() -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let bytes = receive(
        ReceiveEndpoint::from_handle(handle(80)),
        support::word(168),
        COORD,
    )
    .unwrap_or_else(|_| fail(40));
    let announce = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(41));
    check(announce.op == Op::UsageAt, 42);
    rpc.call(Frame::new(Op::UsageAt, 1), Some(NasError::Denied));
    rpc.call(
        named(Op::Revoke, announce.namespace),
        Some(NasError::Denied),
    );
    check(
        matches!(
            native::receive(ReceiveEndpoint::from_handle(handle(56))),
            Err(Error::Kernel(-5))
        ),
        44,
    );
    bump(416);
    notify(1);
    finish()
}

/// P04 box 1: one administrator request on the recovered store. Unbound or
/// `Locked`, the NAS refuses at ingress and never replies; as another user,
/// the core answers `Denied`. The kernel judges from its own session call log
/// and reaps this process; it never reaches the bounded failure below.
/// Screen stages: the kernel sets word 200 only after it observed the guest
/// exit, so the guest's commit is in the rows and, since the administrator's
/// revoke and evict wait for this process, no row changes meanwhile.
fn wait_guest_exit(step: u64) {
    for _ in 0..LIMIT {
        if support::word(GUEST_EXITED) == 1 {
            return;
        }
        native::yield_now().unwrap_or_else(|_| fail(step));
    }
    fail(step)
}
#[inline(never)]
fn usage_at(rpc: &mut Rpc, index: u64, status: Option<NasError>) -> Frame {
    let mut request = Frame::new(Op::UsageAt, 1);
    request.value = index;
    rpc.call(request, status)
}
#[inline(never)]
fn same_row(a: &Frame, b: &Frame) -> bool {
    (a.namespace, a.revision, a.value, a.length, a.data)
        == (b.namespace, b.revision, b.value, b.length, b.data)
}

/// Invite-refusal stage: wait for the peer's one-byte coordination message on
/// handle 80 with `ipc_wait`, never by yield count, since the guest's expiry
/// wait outlasts `receive`'s yield bound. Each chunk stays within the kernel
/// wait horizon (`clock::wait_until`).
fn wait_long(op: u8) {
    let endpoint = ReceiveEndpoint::from_handle(handle(80));
    let now = native::monotonic_ticks().unwrap_or_else(|_| fail(150));
    let cancellation = TimerCancellation::new();
    let timer = TimerRegistration::at(
        now.checked_add(REFUSAL_WAIT).unwrap_or_else(|| fail(150)),
        &cancellation,
    );
    match clock::wait_until(&[WaitCondition::receive(endpoint)], &timer) {
        Ok(WaitOutcome::Ready(_)) => wait(op),
        _ => fail(151),
    }
}
/// The guest's `Accept` of `invitation`, as it was delivered to it.
#[inline(never)]
fn accept_of(invitation: &Frame) -> Frame {
    let mut accept = named(Op::Accept, invitation.namespace);
    accept.value = invitation.value;
    accept.length = 32;
    accept.data[..32].copy_from_slice(&invitation.data[..32]);
    accept
}
#[inline(never)]
fn offered(row: &Frame, invitation: &Frame) -> bool {
    row.namespace == invitation.namespace
        && row.data[0] == NamespaceStatus::Offered as u8
        && row.data[4..12] == [0; 8]
}
/// One 128-byte offer to the guest (the code budget keeps this out of line).
#[inline(never)]
fn invite(rpc: &mut Rpc) -> Frame {
    let mut create = Frame::new(Op::Invite, 1);
    create.value = 128;
    rpc.call(create, None)
}
/// Row `index` still equals its snapshot `row`, or the stage fails at `step`.
#[inline(never)]
fn unchanged(rpc: &mut Rpc, index: u64, row: &Frame, step: u64) {
    check(same_row(&usage_at(rpc, index, None), row), step);
}

/// R41/FR-P01-S1, administrator: offers to the guest, A (accepted, then
/// replayed), B (left to expire) and, R41/FR-P01-S5, C (withdrawn before the
/// guest sees it). After each refusal the row is compared with its snapshot:
/// nothing changed (B condition: status and state).
fn admin_invite_refusal() -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let a = invite(&mut rpc);
    let b = invite(&mut rpc);
    check(
        a.namespace != b.namespace && a.data[..32] != b.data[..32],
        152,
    );
    let row_a = usage_at(&mut rpc, 0, None);
    let row_b = usage_at(&mut rpc, 1, None);
    check(offered(&row_a, &a) && offered(&row_b, &b), 153);
    // S5: offer C, then withdraw it while it is still `Offered`.
    let c = invite(&mut rpc);
    let mut row_c = usage_at(&mut rpc, 2, None);
    check(offered(&row_c, &c), 171);
    rpc.call(named(Op::Revoke, c.namespace), None);
    // Withdrawn: exactly the offered row with the epoch one higher and
    // `Revoked`; the quota and the empty usage do not move.
    row_c.revision = 2;
    row_c.data[0] = NamespaceStatus::Revoked as u8;
    unchanged(&mut rpc, 2, &row_c, 172);
    // Wrong ingress: the guest's exact invite on the administrator ingress.
    // The caller is the administrator user, not the owner: canonical Denied.
    rpc.call(accept_of(&a), Some(NasError::Denied));
    unchanged(&mut rpc, 0, &row_a, 154);
    for invitation in [&a, &b, &c] {
        send(
            SendEndpoint::from_handle(handle(72)),
            COORD,
            &invitation.encode(true).unwrap_or_else(|_| fail(155)),
        )
        .unwrap_or_else(|_| fail(155));
    }
    // 1: the guest's forged-nonce Accept was refused, and its Accept and
    // Open of the withdrawn C.
    wait(1);
    unchanged(&mut rpc, 0, &row_a, 156);
    unchanged(&mut rpc, 2, &row_c, 173);
    notify(2);
    // 3: the guest accepted A once, and its replay was refused.
    wait(3);
    let active = usage_at(&mut rpc, 0, None);
    check(
        active.namespace == a.namespace
            && active.revision == row_a.revision
            && active.value == row_a.value
            && active.data[0] == NamespaceStatus::Active as u8
            && active.data[4..12] == [0; 8],
        157,
    );
    // 4: B expired; only then are the final rows read.
    wait_long(4);
    unchanged(&mut rpc, 0, &active, 158);
    unchanged(&mut rpc, 1, &row_b, 159);
    unchanged(&mut rpc, 2, &row_c, 174);
    rpc.call(Frame::new(Op::Shutdown, 1), None);
    finish()
}

/// One invitation the administrator forwarded on the coordination channel,
/// exactly as delivered; `step` names which one did not arrive.
#[inline(never)]
fn delivered(step: u64) -> Frame {
    let bytes = receive(
        ReceiveEndpoint::from_handle(handle(80)),
        support::word(168),
        COORD,
    )
    .unwrap_or_else(|_| fail(step));
    let invitation = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(162));
    check(invitation.op == Op::Invite, 163);
    invitation
}

/// R41/FR-P01-S1, guest: the forged nonce, the one valid Accept, its replay,
/// and the expiry of the separate invite B on the kernel monotonic clock.
/// R41/FR-P01-S5: the withdrawn C, intact, opens no authority.
/// R41/FR-P01-S4: A's invitation presented for B's or an unknown namespace.
fn guest_invite_refusal() -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let a = delivered(160);
    let b = delivered(161);
    let c = delivered(168);
    // The guest rights probes of every guest: no administrator authority.
    rpc.call(Frame::new(Op::UsageAt, 1), Some(NasError::Denied));
    rpc.call(named(Op::Revoke, a.namespace), Some(NasError::Denied));
    check(
        matches!(
            native::receive(ReceiveEndpoint::from_handle(handle(56))),
            Err(Error::Kernel(-5))
        ),
        164,
    );
    bump(416);
    // Forged nonce: one byte flipped, the same namespace and expiry.
    let mut forged = accept_of(&a);
    forged.data[0] ^= 1;
    rpc.call(forged, Some(NasError::Denied));
    // S4: A's exact nonce and expiry on B's namespace bind to nothing (host
    // twin: #914); an unknown namespace is NotFound. B's row is re-read at
    // the end (159): no durable write.
    forged = accept_of(&a);
    forged.namespace = b.namespace;
    rpc.call(forged, Some(NasError::Denied));
    forged = accept_of(&a);
    forged.namespace = [0xEE; 32];
    rpc.call(forged, Some(NasError::NotFound));
    // S5: the withdrawn offer, presented exactly as delivered: no Accept and
    // no Open turns it back into authority (host twin: #899).
    rpc.call(accept_of(&c), Some(NasError::Denied));
    rpc.call(named(Op::Open, c.namespace), Some(NasError::Denied));
    notify(1);
    wait(2);
    rpc.call(accept_of(&a), None);
    // Replay of the accepted invite: the row is Active, so Denied.
    rpc.call(accept_of(&a), Some(NasError::Denied));
    notify(3);
    // Expiry (B option b): sleep on the same monotonic clock the NAS reads,
    // then present B intact. `accept` checks `now >= expires`.
    let cancellation = TimerCancellation::new();
    match clock::sleep_until(&TimerRegistration::at(b.value, &cancellation)) {
        Ok(WaitOutcome::TimedOut) => {}
        _ => fail(165),
    }
    let observed = native::monotonic_ticks().unwrap_or_else(|_| fail(166));
    check(observed >= b.value, 167);
    rpc.call(accept_of(&b), Some(NasError::Expired));
    notify(4);
    finish()
}

/// P04 box 2 (LP-21): the read-only screen in the administrator session. Its
/// only handles are SEND on the overview ingress and its reply RECV (K).
fn screen() -> ! {
    wait_guest_exit(140);
    let mut rpc = Rpc::new(56, 64, 160);
    // The 16-byte rows (U P-1): the evicted first namespace, the guest's
    // committed one (quota 128), and two empty slots.
    let rows = [usage_at(&mut rpc, 0, None), usage_at(&mut rpc, 1, None)];
    for index in 2..4 {
        usage_at(&mut rpc, index, Some(NasError::NotFound));
    }
    check(
        rows.iter().all(|row| row.length == 16)
            && rows[0].data[0] == NamespaceStatus::Evicted as u8
            && rows[0].data[4..12] == [0; 8]
            && rows[1].data[0] == NamespaceStatus::Active as u8
            && rows[1].value == 128
            && rows[1].data[4..12] == [0, 0, 0, 0, 32, 0, 0, 0],
        141,
    );
    // RB1: every other op, each well formed, is refused by the ingress.
    let namespace = rows[1].namespace;
    let token: [u8; TOKEN_BYTES] = synthetic(7, 1);
    for op in [
        Op::Invite,
        Op::Accept,
        Op::Open,
        Op::Stage,
        Op::Commit,
        Op::Read,
        Op::SetQuota,
        Op::Revoke,
        Op::Evict,
        Op::Shutdown,
        Op::Close,
        Op::Cancel,
        Op::Head,
    ] {
        let mut request = Frame::new(op, 1);
        if matches!(
            op,
            Op::Accept | Op::Open | Op::SetQuota | Op::Revoke | Op::Evict
        ) {
            request.namespace = namespace;
        }
        if matches!(
            op,
            Op::Stage | Op::Commit | Op::Read | Op::Close | Op::Cancel | Op::Head
        ) {
            request.session = token;
        }
        if matches!(op, Op::Commit | Op::Cancel) {
            request.upload = token;
        }
        if matches!(op, Op::Invite | Op::SetQuota) {
            request.value = 64;
        }
        if matches!(op, Op::Accept | Op::Stage) {
            request.length = 32;
            request.data[..32].fill(0x5a);
        }
        rpc.call(request, Some(NasError::Denied));
    }
    // Nothing changed: the same rows, and the single-row Usage agrees.
    check(
        same_row(&usage_at(&mut rpc, 0, None), &rows[0])
            && same_row(&usage_at(&mut rpc, 1, None), &rows[1])
            && same_row(&rpc.call(named(Op::Usage, namespace), None), &rows[1]),
        142,
    );
    finish()
}

/// P04 box 2 (RB2): the same SEND outside any session gets no reply; the
/// kernel reaps this process once the NAS has refused it.
fn screen_unbound() -> ! {
    wait_guest_exit(143);
    let rpc = Rpc::new(56, 64, 160);
    stack_mark();
    let mut request = Frame::new(Op::UsageAt, 1);
    request.request = rpc.next;
    let bytes = request.encode(false).unwrap_or_else(|_| fail(144));
    // Publish the waiting marker first, as `admin_refused` does.
    support::put(40, REFUSED);
    send(rpc.send, TAG, &bytes).unwrap_or_else(|_| fail(145));
    for _ in 0..LIMIT {
        native::yield_now().unwrap_or_else(|_| fail(146));
    }
    fail(147)
}

fn admin_refused(other_user: bool) -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    stack_mark();
    if other_user {
        rpc.call(Frame::new(Op::UsageAt, 1), Some(NasError::Denied));
        support::put(40, REFUSED);
    } else {
        let mut request = Frame::new(Op::UsageAt, 1);
        request.request = rpc.next;
        let bytes = request.encode(false).unwrap_or_else(|_| fail(130));
        // Publish the waiting marker first: the kernel may judge as soon as
        // the NAS has refused, before this process runs again.
        support::put(40, REFUSED);
        send(rpc.send, TAG, &bytes).unwrap_or_else(|_| fail(131));
    }
    for _ in 0..LIMIT {
        native::yield_now().unwrap_or_else(|_| fail(132));
    }
    fail(133)
}

/// Synthetic opaque bytes, not E2EE proof: revision 1 (boot 1), the edit
/// queued while the NAS is down, and a stale edit from an older base.
fn synthetic<const N: usize>(mul: usize, add: usize) -> [u8; N] {
    core::array::from_fn(|i| (i * mul + add) as u8)
}
const FIRST: (usize, usize) = (17, 9);
const EDIT: (usize, usize) = (29, 3);

type NaspReply = Result<[u8; SIZE], Delivery>;

/// The guest's `native-client` over NASP. A send that queued nothing is
/// `NotSent`; once queued, a missing or bad reply is `Sent` (`Unknown`).
/// `receive` gives up after `LIMIT` yields: that is the reply timeout. `None`
/// receives only, so `NaspRemote` can drop a late reply without resending.
fn client_remote(rpc: &Rpc) -> NaspRemote<impl FnMut(Option<&[u8; SIZE]>) -> NaspReply + '_> {
    NaspRemote::new(LocalBinding::principal(support::word(176)), move |bytes| {
        if let Some(bytes) = bytes {
            send(rpc.send, TAG, bytes).map_err(|_| Delivery::NotSent(NasError::Io))?;
        }
        let reply: [u8; SIZE] = receive(rpc.receive, rpc.peer, TAG).map_err(|_| Delivery::Sent)?;
        bump(if reply[16..20] == [0; 4] { 400 } else { 408 });
        Ok(reply)
    })
}

/// P02-T3 administrator. Boot 1 creates the namespace and stops the NAS
/// after the guest's first commit; boot 2 finds the namespace through the
/// recovered core and checks the guest's reconciled commit.
fn admin_resume(resume: bool) -> ! {
    let mut rpc = Rpc::new(56, 64, 160);
    let announce = if resume {
        let usage = rpc.call(Frame::new(Op::UsageAt, 1), None);
        check(
            usage.data[0] == NamespaceStatus::Active as u8
                && usage.data[4..12] == [96, 0, 0, 0, 0, 0, 0, 0]
                && usage.revision == 1,
            70,
        );
        usage
    } else {
        let mut create = Frame::new(Op::Invite, 1);
        create.value = 128;
        rpc.call(create, None)
    };
    let namespace = announce.namespace;
    send(
        SendEndpoint::from_handle(handle(72)),
        COORD,
        &announce.encode(true).unwrap_or_else(|_| fail(71)),
    )
    .unwrap_or_else(|_| fail(72));
    wait(1);
    let usage = rpc.call(named(Op::Usage, namespace), None);
    let used: u8 = if resume { 32 } else { 96 };
    check(
        usage.data[0] == NamespaceStatus::Active as u8
            && usage.data[4..12] == [used, 0, 0, 0, 0, 0, 0, 0],
        73,
    );
    rpc.call(Frame::new(Op::Shutdown, 1), None);
    finish()
}

fn guest_resume(resume: bool) -> ! {
    let rpc = Rpc::new(56, 64, 160);
    let bytes = receive(
        ReceiveEndpoint::from_handle(handle(80)),
        support::word(168),
        COORD,
    )
    .unwrap_or_else(|_| fail(40));
    let announce = Frame::decode(&bytes, true).unwrap_or_else(|_| fail(41));
    check(
        announce.op == if resume { Op::UsageAt } else { Op::Invite },
        42,
    );
    let namespace = announce.namespace;
    let mut rights = Rpc::new(56, 64, 160);
    rights.call(Frame::new(Op::UsageAt, 1), Some(NasError::Denied));
    rights.call(named(Op::Revoke, namespace), Some(NasError::Denied));
    check(
        matches!(
            native::receive(ReceiveEndpoint::from_handle(handle(56))),
            Err(Error::Kernel(-5))
        ),
        44,
    );
    bump(416);
    let mut client = SyncClient::new();
    // `Rpc::call` fails the boot on any missing or mismatched reply, so no
    // request is outstanding on this endpoint when `NaspRemote` takes it over.
    let mut remote = client_remote(&rpc);
    // 32 bytes: the core's copy-on-write reservation counts the old 96-byte
    // revision too, and 96 + 32 is exactly the 128-byte quota.
    let edit: [u8; 32] = synthetic(EDIT.0, EDIT.1);
    if resume {
        // An edit from an older base meets revision 1: a conflict, no write.
        let stale = client
            .enqueue(namespace, 0, 0, &[0x77; 40])
            .unwrap_or_else(|_| fail(80));
        check(
            client.reconcile_latest_via(stale, &mut remote) == Ok(State::Conflict),
            81,
        );
        client.take(stale).unwrap_or_else(|_| fail(82));
        // The edit queued in boot 1, re-created from the probe constants:
        // this probe has no client persistence (an OWNER question).
        let slot = client
            .enqueue(namespace, 0, 1, &edit)
            .unwrap_or_else(|_| fail(83));
        check(
            client.reconcile_latest_via(slot, &mut remote) == Ok(State::Ready),
            84,
        );
        client
            .prepare_via(slot, &mut remote)
            .unwrap_or_else(|_| fail(85));
        check(client.commit_via(slot, &mut remote) == Ok(2), 86);
        notify(1);
        finish()
    }
    let mut accept = named(Op::Accept, namespace);
    accept.value = announce.value;
    accept.length = 32;
    accept.data[..32].copy_from_slice(&announce.data[..32]);
    rights.call(accept, None);
    let first: [u8; 96] = synthetic(FIRST.0, FIRST.1);
    let slot = client
        .enqueue(namespace, 0, 0, &first)
        .unwrap_or_else(|_| fail(87));
    client
        .prepare_via(slot, &mut remote)
        .unwrap_or_else(|_| fail(88));
    check(client.commit_via(slot, &mut remote) == Ok(1), 89);
    client.take(slot).unwrap_or_else(|_| fail(110));
    notify(1);
    // Only the kernel's exit observation proves the NAS is down.
    let mut exited = false;
    for _ in 0..LIMIT {
        if support::word(NAS_EXITED) == 1 {
            exited = true;
            break;
        }
        native::yield_now().unwrap_or_else(|_| fail(111));
    }
    check(exited, 111);
    let slot = client
        .enqueue(namespace, 0, 1, &edit)
        .unwrap_or_else(|_| fail(112));
    check(
        client
            .prepare_via(slot, &mut remote)
            .map_err(|f| f.operation)
            == Err(NasError::Io),
        113,
    );
    check(
        client.edit(slot).map(|e| e.state()) == Ok(State::NeedsReconcile),
        114,
    );
    finish()
}

/// Role 5, the user-side recovery principal (ADR-P02-GUEST-VOLUME-20261209
/// item 4): words 56/64 its KEY1 administrative SEND and reply RECV, 72/80
/// its blob SEND to the guest and blob RECV. No custody operation is
/// outstanding in this stage. Unexpected data must fail the probe.
fn recovery() -> ! {
    for at in [56, 64] {
        handle(at);
    }
    let to_guest = SendEndpoint::from_handle(handle(72));
    if support::word(112) == REPAIR {
        // Step 3b (b): blobs outside any custody operation, queued before the
        // guest's KEY1 STATUS; FLOOD stays below the queue capacity of 16.
        for _ in 0..FLOOD {
            send(to_guest, BLOB_TAG, &[0u8; BLOB_BYTES]).unwrap_or_else(|_| fail(190));
        }
    }
    let blob = ReceiveEndpoint::from_handle(handle(80));
    support::put(40, RECOVERY_WAITING);
    loop {
        let now = native::monotonic_ticks().unwrap_or_else(|_| fail(193));
        let cancellation = TimerCancellation::new();
        let timer = TimerRegistration::at(
            now.checked_add(REFUSAL_WAIT).unwrap_or_else(|| fail(193)),
            &cancellation,
        );
        match clock::wait_until(&[WaitCondition::receive(blob)], &timer) {
            Ok(WaitOutcome::TimedOut) => continue,
            Ok(WaitOutcome::Ready(_)) => {
                let message = native::receive(blob).unwrap_or_else(|_| fail(194));
                native::close_received_caps(&message).unwrap_or_else(|_| fail(195));
                fail(196);
            }
            _ => fail(193),
        }
    }
}

#[no_mangle]
pub extern "C" fn nas_main() -> ! {
    native::check_abi().unwrap_or_else(|_| fail(97));
    let mode = support::word(112);
    if mode > INVITE_REFUSAL {
        fail(98);
    }
    let recover = matches!(mode, COLD | REPAIR | REVOKE_REPAIR);
    match (support::word(120), mode) {
        (0, INTERRUPT | REVOKE_INTERRUPT) => admin_interrupt(mode == REVOKE_INTERRUPT),
        (3, INTERRUPT | REVOKE_INTERRUPT) => guest_interrupt(),
        (0, OFFLINE | RESUME) => admin_resume(mode == RESUME),
        (3, OFFLINE | RESUME) => guest_resume(mode == RESUME),
        (0, FAULT_PURGE | FAULT_COMMIT) => admin_fault(),
        (0, ADMIN_UNBOUND | ADMIN_LOCKED | OTHER_USER) => admin_refused(mode == OTHER_USER),
        // The guest has no part in the administrator refusal.
        (3, ADMIN_UNBOUND | ADMIN_LOCKED | OTHER_USER) => finish(),
        (3, FAULT_PURGE | FAULT_COMMIT) => guest_fault(),
        (4, OVERVIEW) => screen(),
        (4, OVERVIEW_UNBOUND) => screen_unbound(),
        (0, INVITE_REFUSAL) => admin_invite_refusal(),
        (3, INVITE_REFUSAL) => guest_invite_refusal(),
        (0, _) => admin(recover),
        (1, _) => server(mode),
        (3, _) => guest(recover),
        (5, _) => recovery(),
        _ => fail(99),
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    fail(100)
}

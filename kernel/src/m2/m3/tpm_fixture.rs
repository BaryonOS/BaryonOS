//! Fixed QEMU CRB bootstrap: the native-tpm-crb TEST fixture, and the product
//! window session's TPM presence path (tpm-crb-core without native-tpm-crb).
//! Not a product TPM grant or key policy: no process holds a TPM capability.
//! The only TPM change of the product is the trial confirmation (`trial`).
//! `clear` tells the TPM that the power may go, each time it has nothing to do.
//! `auth` serves the AUTH process in profiles with `native-auth-tpm`.
//!
//! Product faults degrade safely (ADR-OWNER-BUILDER-20261216 item 6): a fault
//! quarantines the adapter, so every later TPM access fails closed, and the OS
//! keeps running. TEST profiles keep their fail-stop exit.
use super::{print_number, serial, Frames, Paging, State, FRAME_COUNT};
#[cfg(feature = "native-tpm-s7-anchor")]
use capability_core::anchor_completion::{
    Authority, Completion, Failure as AnchorFailure, Mailboxes, Operation,
    Request as AnchorRequest, Work,
};
#[cfg(feature = "native-tpm-s7-anchor")]
use capability_core::Error;
use core::{
    arch::asm,
    ptr,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use nieuw_os_tpm_crb::{
    codec::{self, Request, Response},
    orderly::{self, Orderly},
    transport::{self, Effect, Failure, Fault, Io, IoError, Poll, Register, Ticket, Transport},
};
#[cfg(feature = "test-tpm-s7-anchor-extend")]
use update_core::anchor;
#[cfg(feature = "native-window-session-net")]
#[path = "tpm_trial.rs"]
pub mod trial;

#[cfg(feature = "native-window-session-net")]
#[path = "tpm_random.rs"]
pub mod random;

#[cfg(feature = "native-auth-tpm")]
#[path = "tpm_auth.rs"]
pub mod auth;

const WINDOW: u64 = 0x3f180000;
/// REL-05 S7 domain 0 (`anchor_domain(0)`) after genesis. Kernel copies of the
/// update-core values; the slice 1 source tests pin them.
#[cfg(feature = "native-tpm-s7-anchor")]
const ANCHOR0: u32 = 0x0100_b310;
#[cfg(feature = "native-tpm-s7-anchor")]
const ANCHOR_WRITTEN_ATTRIBUTES: u32 = 0x2204_0044;
#[cfg(feature = "native-tpm-s7-anchor")]
const ANCHOR_WRITTEN_NAME: [u8; 34] = [
    0x00, 0x0b, 0x44, 0x2b, 0x22, 0xe4, 0xb5, 0x4d, 0x20, 0x0b, 0x29, 0xad, 0xf9, 0xce, 0x09, 0x9a,
    0x38, 0x97, 0x54, 0x07, 0x83, 0x00, 0x34, 0x0b, 0xdc, 0xb3, 0x76, 0x4d, 0x0b, 0x51, 0x60, 0x8d,
    0x1f, 0x6d,
];
/// Anchor operations the selected S7 TEST probe sends to the TPM per boot.
#[cfg(all(
    feature = "native-tpm-s7-anchor",
    not(feature = "test-tpm-s7-anchor-ambiguous")
))]
const SERVE_PLAN: u64 = 1;
/// The ambiguous extend, the caller's naive retry and one fresh read.
#[cfg(feature = "test-tpm-s7-anchor-ambiguous")]
const SERVE_PLAN: u64 = 3;
/// Fault injection is armed for the first NV_Extend of the boot only.
#[cfg(feature = "test-tpm-s7-anchor-ambiguous")]
static AMBIGUOUS_ARMED: AtomicBool = AtomicBool::new(true);
/// The injected extend is not polled before this tick, so a scheduler pass in
/// its submit tick cannot collect the response ahead of the timeout path.
#[cfg(feature = "test-tpm-s7-anchor-ambiguous")]
static AMBIGUOUS_DEADLINE: AtomicU64 = AtomicU64::new(0);
/// Revocation is injected once, at the first extend's mutation boundary.
#[cfg(feature = "test-tpm-s7-anchor-revoke")]
static REVOKE_ARMED: AtomicBool = AtomicBool::new(true);
#[cfg(all(
    feature = "test-tpm-s7-anchor-ambiguous",
    feature = "test-tpm-s7-anchor-revoke"
))]
compile_error!("choose one S7 TEST fault injection: ambiguous or revoke");
/// Fail-closed backstop for the serve exit, well below the wait fixture's 2000 ticks.
#[cfg(feature = "native-tpm-s7-anchor")]
const SERVE_TICK_CAP: u64 = 1_500;
/// TCG TPM 2.0 Part 2: TPM_RC_NV_RATE = RC_WARN (0x900) + 0x020.
#[cfg(feature = "test-tpm-s7-anchor-extend")]
const TPM_RC_NV_RATE: u32 = 0x920;
const LIMIT: u64 = orderly::COMMAND;
/// The product window session, as opposed to the native-tpm-crb TEST fixture.
const PRODUCT: bool = !cfg!(feature = "native-tpm-crb");
static CLAIMED: AtomicBool = AtomicBool::new(false);
static QUARANTINED: AtomicBool = AtomicBool::new(false);
static WRITES: AtomicU64 = AtomicU64::new(0);
static mut RUNTIME: Option<Runtime> = None;

struct NativeIo;

/// Before every write to the TPM. The start that tries the desktop sends it nothing, whoever
/// asks, so a write there is a fault of the kernel and ends the start.
fn send() {
    if cfg!(feature = "native-window-session-try") {
        fail(b"TRY_WRITE");
    }
}

fn barrier() {
    // SAFETY: x86-64/QEMU supports MFENCE. No stack/register operands; the
    // implicit compiler memory clobber and CPU fence order volatile UC accesses.
    unsafe { asm!("mfence", options(nostack, preserves_flags)) }
}

impl NativeIo {
    fn buffer(offset: usize, len: usize) -> Result<u64, IoError> {
        if QUARANTINED.load(Ordering::Acquire)
            || len > 128
            || offset
                .checked_add(len)
                .is_none_or(|end| end > transport::BUFFER_SIZE)
        {
            return Err(IoError);
        }
        Ok(WINDOW + transport::BUFFER_OFFSET as u64 + offset as u64)
    }
}

impl Io for NativeIo {
    fn read32(&mut self, register: Register) -> Result<u32, IoError> {
        if QUARANTINED.load(Ordering::Acquire) {
            return Err(IoError);
        }
        barrier();
        // SAFETY: prepare exclusively pins the exact supervisor RW/NX/UC page
        // for the VM lifetime. Typed offsets are aligned 32-bit registers in
        // that page. No references or user/device-supplied pointers are formed.
        let value = unsafe { ((WINDOW + register as u64) as *const u32).read_volatile() };
        barrier();
        Ok(u32::from_le(value))
    }

    fn write32(&mut self, register: Register, value: u32) -> Result<(), IoError> {
        if QUARANTINED.load(Ordering::Acquire)
            || !matches!(
                register,
                Register::LocalityControl
                    | Register::ControlRequest
                    | Register::Cancel
                    | Register::Start
            )
        {
            return Err(IoError);
        }
        send();
        barrier();
        // SAFETY: Same permanent, exclusive aligned mapping as read32. Only
        // four writable control registers can pass the whitelist above.
        unsafe { ((WINDOW + register as u64) as *mut u32).write_volatile(value.to_le()) };
        barrier();
        WRITES.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn read_buffer(&mut self, offset: usize, out: &mut [u8]) -> Result<(), IoError> {
        let address = Self::buffer(offset, out.len())?;
        barrier();
        for (i, byte) in out.iter_mut().enumerate() {
            // SAFETY: Full relative range checked before any access; each byte
            // stays in the permanently mapped hardware buffer. out is owned
            // kernel RAM, not an alias or user buffer, and no borrow is retained.
            *byte = unsafe { ((address + i as u64) as *const u8).read_volatile() };
        }
        barrier();
        Ok(())
    }

    fn write_buffer(&mut self, offset: usize, bytes: &[u8]) -> Result<(), IoError> {
        let address = Self::buffer(offset, bytes.len())?;
        send();
        barrier();
        for (i, byte) in bytes.iter().enumerate() {
            // SAFETY: Same complete bounded MMIO range as read_buffer; no
            // references to device memory. Ordered exact copy, no DMA/RAM alias.
            unsafe { ((address + i as u64) as *mut u8).write_volatile(*byte) };
        }
        barrier();
        WRITES.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        Ok(())
    }

    fn quarantine(&mut self) {
        QUARANTINED.store(true, Ordering::Release);
    }
}

#[derive(Clone, Copy)]
enum Step {
    Fresh,
    Acquire(Ticket),
    Execute(Ticket),
    Release(Ticket),
    Complete,
    Absent,
    /// Product only: family verified, locality released, adapter kept for later use.
    Ready,
    /// Product only: quarantined after a fault; all access fails closed.
    Unavailable,
    /// Product only: `Shutdown(CLEAR)`, after the last use.
    Clear(Ticket, Clear),
    /// The decided trial: locality requested, then one command at a time.
    #[cfg(feature = "native-window-session-net")]
    TrialAcquire(Ticket),
    #[cfg(feature = "native-window-session-net")]
    Trial(Ticket, trial::Stage),
    /// Random bytes for the entropy broker.
    #[cfg(feature = "native-window-session-net")]
    Random(Ticket, random::Stage),
    /// An operation of the AUTH process: the locality or one command.
    #[cfg(feature = "native-auth-tpm")]
    Auth(Ticket, auth::Stage),
    /// Locality held and Ready between anchor operations.
    #[cfg(feature = "native-tpm-s7-anchor")]
    Serve,
    #[cfg(feature = "native-tpm-s7-anchor")]
    AnchorPublic(Ticket, Work),
    #[cfg(feature = "native-tpm-s7-anchor")]
    AnchorValue(Ticket, Work),
    #[cfg(feature = "test-tpm-s7-anchor-extend")]
    AnchorExtend(Ticket, Work),
    #[cfg(feature = "test-tpm-s7-anchor-extend")]
    AnchorReadback(Ticket, Work),
}

#[derive(Clone, Copy)]
enum Clear {
    Acquire,
    Command,
    /// Whether the TPM accepted the command.
    Release(bool),
}

struct Runtime {
    transport: Transport<NativeIo>,
    step: Step,
    orderly: Orderly,
    #[cfg(feature = "native-tpm-s7-anchor")]
    mailboxes: Mailboxes,
    #[cfg(feature = "native-tpm-s7-anchor")]
    served: u64,
}

fn runtime() -> &'static mut Runtime {
    // SAFETY: Initialized once by prepare; KERNEL held, IF=0 during each bounded
    // selection hook or S7 syscall. Borrows end before scheduling/idle; ISR
    // never uses this state.
    unsafe {
        (&mut *ptr::addr_of_mut!(RUNTIME))
            .as_mut()
            .expect("TPM prepared")
    }
}

fn fail(reason: &[u8]) -> ! {
    serial::fail_in(b"TPMCRB", reason)
}

fn failure(error: Failure) -> ! {
    print_number(b"TPMCRB:EFFECT:", error.effect as u64);
    let reason: &[u8] = match error.fault {
        Fault::Input => b"INPUT",
        Fault::State => b"STATE",
        Fault::Ticket => b"TICKET",
        Fault::Exhausted => b"EXHAUSTED",
        Fault::Clock => b"CLOCK",
        Fault::Unsupported => b"UNSUPPORTED",
        Fault::Locality => b"LOCALITY",
        Fault::Device => b"DEVICE",
        Fault::Busy => b"BUSY",
        Fault::Buffer => b"BUFFER",
        Fault::Io => b"IO",
        Fault::Timeout => b"TIMEOUT",
        Fault::Cancelled => b"CANCELLED",
        Fault::CancelTimeout => b"CANCEL_TIMEOUT",
        Fault::Protocol => b"PROTOCOL",
        Fault::Quarantined => b"QUARANTINED",
        Fault::Tpm(code) => {
            print_number(b"TPMCRB:TPM_RC:", u64::from(code));
            b"TPM_RESPONSE"
        }
    };
    fail(reason)
}

/// Product: quarantine and report instead of ending the VM. No caller can
/// obtain TPM service afterwards, so a fault never widens access.
fn refuse(reason: &[u8]) -> Step {
    if !PRODUCT {
        fail(reason)
    }
    QUARANTINED.store(true, Ordering::Release);
    serial::write(b"TPMCRB:UNAVAILABLE:");
    serial::write(reason);
    serial::write(b"\n");
    Step::Unavailable
}

/// Names what waited too long, also when the TPM stays in use.
fn report_late(r: &mut Runtime) {
    if let Some(code) = r.transport.take_late() {
        print_number(b"TPMCRB:TIMEOUT:", u64::from(code));
    }
}

fn fault(error: Failure) -> Step {
    if !PRODUCT {
        failure(error)
    }
    print_number(b"TPMCRB:EFFECT:", error.effect as u64);
    refuse(match error.fault {
        Fault::Unsupported => b"UNSUPPORTED",
        Fault::Timeout | Fault::CancelTimeout => b"TIMEOUT",
        Fault::Tpm(_) => b"TPM_RESPONSE",
        _ => b"FAULT",
    })
}

pub fn prepare(frames: &mut Frames<FRAME_COUNT>, kernel: &mut Paging) {
    if CLAIMED.swap(true, Ordering::AcqRel) {
        fail(b"ALREADY_CLAIMED");
    }
    kernel.map_tpm_crb(frames).expect("fixed TPM UC mapping");
    assert_eq!(
        kernel.leaf(WINDOW) & (0x000f_ffff_ffff_f000 | (1 << 63) | 31),
        transport::BASE | (1 << 63) | 27
    );
    assert_eq!(
        kernel.permissions(WINDOW),
        Some((transport::BASE, true, false, false))
    );
    let mut io = NativeIo;
    let mut bytes = [0u8; 129];
    if io.write_buffer(usize::MAX, &[1]) != Err(IoError)
        || io.write_buffer(transport::BUFFER_SIZE, &[1]) != Err(IoError)
        || io.write_buffer(0, &bytes) != Err(IoError)
        || io.read_buffer(usize::MAX, &mut bytes[..1]) != Err(IoError)
        || io.read_buffer(transport::BUFFER_SIZE, &mut bytes[..1]) != Err(IoError)
        || io.read_buffer(0, &mut bytes) != Err(IoError)
        || io.write32(Register::InterfaceId, 1) != Err(IoError)
        || WRITES.load(Ordering::Relaxed) != 0
    {
        fail(b"ADAPTER_BOUNDS");
    }
    // SAFETY: Exclusive bootstrap initializes once, after pinning the mapping;
    // the non-Copy adapter moves into its sole transport. No detach/regrant API.
    unsafe {
        ptr::addr_of_mut!(RUNTIME).write(Some(Runtime {
            transport: Transport::new(io),
            // The start that tries the desktop sends the TPM nothing.
            step: if cfg!(feature = "native-window-session-try") {
                Step::Absent
            } else {
                Step::Fresh
            },
            orderly: Orderly::new(),
            #[cfg(feature = "native-tpm-s7-anchor")]
            mailboxes: Mailboxes::new(),
            #[cfg(feature = "native-tpm-s7-anchor")]
            served: 0,
        }));
    }
    serial::write(b"TPMCRB:BOUNDS:PASS\n");
}

pub fn manifest(state: &State) {
    // A retired process has no address space left to map the window into.
    for paging in state.processes[..state.amount]
        .iter()
        .filter_map(|process| process.paging.as_ref())
    {
        if paging.permissions(WINDOW) != Some((transport::BASE, true, false, false)) {
            fail(b"USER_MAPPING");
        }
    }
    serial::write(b"TPMCRB:MAPPING:PASS\n");
}

pub fn poll(now: u64) {
    let r = runtime();
    let deadline = now
        .checked_add(LIMIT)
        .unwrap_or_else(|| fail(b"CLOCK_OVERFLOW"));
    let outcome = match r.step {
        Step::Fresh => match r.transport.acquire(now, deadline) {
            Ok(ticket) => Ok(Step::Acquire(ticket)),
            Err(error)
                if (cfg!(feature = "test-tpm-crb-absent") || PRODUCT)
                    && error.fault == Fault::Unsupported
                    && error.effect == Effect::NotStarted
                    && r.transport.is_quarantined()
                    && WRITES.load(Ordering::Relaxed) == 0 =>
            {
                if PRODUCT {
                    serial::write(b"TPMCRB:ABSENT\n");
                }
                Ok(Step::Absent)
            }
            Err(error) => Err(error),
        },
        Step::Acquire(ticket) => r.transport.poll_ready(ticket, now).map(|ready| {
            if ready {
                let mut bytes = [0u8; codec::MAX_COMMAND];
                let command = codec::encode(
                    Request::Properties {
                        first: 0x100,
                        count: 1,
                    },
                    &mut bytes,
                )
                .unwrap_or_else(|_| fail(b"ENCODE"));
                match r.transport.execute(&command, now, deadline, LIMIT) {
                    Ok(ticket) => Step::Execute(ticket),
                    Err(error) => fault(error),
                }
            } else {
                Step::Acquire(ticket)
            }
        }),
        Step::Execute(ticket) => r.transport.poll(ticket, now).map(|poll| match poll {
            Poll::Pending => Step::Execute(ticket),
            Poll::Complete(Response::Properties {
                count: 1, values, ..
            }) if values[0].property == 0x100 && values[0].value == 0x322e3000 => {
                print_number(b"TPMCRB:FAMILY:", u64::from(values[0].value));
                #[cfg(feature = "native-tpm-s7-anchor")]
                let next = Step::Serve;
                #[cfg(not(feature = "native-tpm-s7-anchor"))]
                let next = match r.transport.release(now, deadline) {
                    Ok(ticket) => Step::Release(ticket),
                    Err(error) => fault(error),
                };
                next
            }
            Poll::Complete(_) => refuse(b"FAMILY_RESPONSE"),
        }),
        Step::Release(ticket) => r.transport.poll_released(ticket, now).map(|released| {
            if released && PRODUCT {
                serial::write(b"TPMCRB:READY\n");
                Step::Ready
            } else if released {
                let _io = r.transport.detach().unwrap_or_else(|error| failure(error));
                Step::Complete
            } else {
                Step::Release(ticket)
            }
        }),
        #[cfg(feature = "native-window-session-net")]
        Step::Absent | Step::Ready | Step::Unavailable if trial::decided() => {
            Ok(trial::begin(r, now, deadline))
        }
        #[cfg(feature = "native-window-session-net")]
        Step::TrialAcquire(ticket) => Ok(match r.transport.poll_ready(ticket, now) {
            Ok(true) => trial::first(r, now, deadline),
            Ok(false) => Step::TrialAcquire(ticket),
            Err(error) => {
                report_late(r);
                trial::unavailable(fault(error))
            }
        }),
        #[cfg(feature = "native-window-session-net")]
        Step::Trial(ticket, stage) => Ok(trial::advance(r, ticket, stage, now, deadline)),
        #[cfg(feature = "native-auth-tpm")]
        Step::Absent | Step::Ready | Step::Unavailable if auth::queued() => {
            Ok(auth::begin(r, now, deadline))
        }
        #[cfg(feature = "native-auth-tpm")]
        Step::Auth(ticket, stage) => Ok(auth::advance(r, ticket, stage, now, deadline)),
        #[cfg(feature = "native-window-session-net")]
        Step::Absent | Step::Ready | Step::Unavailable if random::queued() => {
            Ok(random::begin(r, now, deadline))
        }
        #[cfg(feature = "native-window-session-net")]
        Step::Random(ticket, stage) => Ok(random::advance(r, ticket, stage, now, deadline)),
        // After every other user of the TPM: they go first.
        Step::Ready if r.orderly.due(now) => r
            .transport
            .acquire(now, deadline)
            .map(|ticket| Step::Clear(ticket, Clear::Acquire)),
        Step::Clear(ticket, stage) => Ok(clear(r, ticket, stage, now, deadline)),
        Step::Complete | Step::Absent | Step::Ready | Step::Unavailable => return,
        #[cfg(feature = "native-tpm-s7-anchor")]
        Step::Serve => Ok(serve(r, now, deadline)),
        #[cfg(feature = "native-tpm-s7-anchor")]
        Step::AnchorPublic(ticket, work) => Ok(anchor_public(r, ticket, work, now, deadline)),
        #[cfg(feature = "native-tpm-s7-anchor")]
        Step::AnchorValue(ticket, work) => Ok(anchor_value(r, ticket, work, now)),
        #[cfg(feature = "test-tpm-s7-anchor-extend")]
        Step::AnchorExtend(ticket, work) => Ok(anchor_extended(r, ticket, work, now, deadline)),
        #[cfg(feature = "test-tpm-s7-anchor-extend")]
        Step::AnchorReadback(ticket, work) => Ok(anchor_readback(r, ticket, work, now)),
    };
    report_late(r);
    r.step = outcome.unwrap_or_else(fault);
    if !matches!(
        r.step,
        Step::Clear(..) | Step::Complete | Step::Absent | Step::Ready | Step::Unavailable
    ) {
        r.orderly.used(now);
    }
}

fn clear(r: &mut Runtime, ticket: Ticket, stage: Clear, now: u64, deadline: u64) -> Step {
    let step = match stage {
        Clear::Acquire => r.transport.poll_ready(ticket, now).and_then(|ready| {
            if !ready {
                return Ok(Step::Clear(ticket, stage));
            }
            let mut bytes = [0u8; codec::MAX_COMMAND];
            let command = codec::encode(Request::Shutdown(codec::Startup::Clear), &mut bytes)
                .unwrap_or_else(|_| fail(b"ENCODE"));
            let ticket = r.transport.execute(&command, now, deadline, LIMIT)?;
            Ok(Step::Clear(ticket, Clear::Command))
        }),
        Clear::Command => match r.transport.poll(ticket, now) {
            Ok(Poll::Pending) => Ok(Step::Clear(ticket, stage)),
            answer => {
                let accepted = answer.is_ok();
                match answer {
                    Ok(_) => serial::write(b"TPMCRB:CLEAR\n"),
                    // The TPM still works: a sign-in must not end over this.
                    Err(Failure {
                        fault: Fault::Tpm(_) | Fault::Timeout,
                        ..
                    }) if !r.transport.is_quarantined() => {
                        r.orderly.refused(now);
                        serial::write(b"TPMCRB:CLEAR_REFUSED\n");
                    }
                    Err(error) => return fault(error),
                }
                r.transport
                    .release(now, deadline)
                    .map(|ticket| Step::Clear(ticket, Clear::Release(accepted)))
            }
        },
        // At rest only without the locality, so a stop waits for the release too.
        Clear::Release(accepted) => r.transport.poll_released(ticket, now).map(|released| {
            if released {
                if accepted {
                    r.orderly.accepted();
                }
                Step::Ready
            } else {
                Step::Clear(ticket, stage)
            }
        }),
    };
    step.unwrap_or_else(fault)
}

/// Whether the power may go. Every tick until then, with interrupts on; the
/// caller ends the machine in the same tick, so nothing uses the TPM after it.
/// A fatal path does not ask: it never touches the TPM.
#[cfg(feature = "native-window-session")]
pub fn stopped(now: u64) -> bool {
    use orderly::Stop;
    let r = runtime();
    let reason: &[u8] = match (r.step, r.orderly.stop(now, matches!(r.step, Step::Ready))) {
        (Step::Absent, _) => b"TPMCRB:STOP:ABSENT\n",
        (Step::Unavailable, _) => b"TPMCRB:STOP:UNAVAILABLE\n",
        (_, Stop::Orderly) => b"TPMCRB:STOP:ORDERLY\n",
        (_, Stop::Withheld) => b"TPMCRB:STOP:WITHHELD\n",
        (_, Stop::Late) => b"TPMCRB:STOP:LATE\n",
        _ => return false,
    };
    serial::write(reason);
    true
}

#[cfg(feature = "native-tpm-s7-anchor")]
fn anchor_index() -> codec::NvIndex {
    codec::NvIndex::new(ANCHOR0).unwrap_or_else(|_| fail(b"ANCHOR_INDEX"))
}

/// Delivery ends with the PID or the anchor object (contract §4, S7).
#[cfg(feature = "native-tpm-s7-anchor")]
fn is_live(authority: Authority) -> bool {
    super::m4::engine().check_anchor(authority.pid, authority.handle)
        == Ok((authority.domain, authority.object_key))
}

/// Slice 1's only public anchor operation. No user pointer or engine borrow
/// survives the call; completion state retains only resolved scalar authority.
#[cfg(feature = "native-tpm-s7-anchor")]
pub(super) fn anchor_read(state: &State, slot: usize, args: [u64; 6]) -> (i64, u64) {
    let result = anchor_read_checked(state, slot, args);
    match result {
        Ok(value) => (0, value),
        Err(error) => (error.code(), 0),
    }
}

#[cfg(feature = "native-tpm-s7-anchor")]
fn anchor_read_checked(state: &State, slot: usize, args: [u64; 6]) -> Result<u64, Error> {
    let phase = args[4];
    if args[5] != 0 || phase > 1 || phase == 0 && args[1..4].iter().any(|arg| *arg != 0) {
        return Err(Error::Invalid);
    }
    if phase == 1 && args[3] != 32 {
        return Err(Error::MessageSize);
    }

    let pid = state.processes[slot].pid;
    let (domain, object_key) = super::m4::engine().check_anchor(pid, args[0])?;
    // The TEST profile provisions domain 0 only. No caller-supplied domain is
    // accepted, even when future profiles create other ANCHOR objects.
    if domain != 0 {
        return Err(Error::Access);
    }
    let authority = Authority {
        pid,
        handle: args[0],
        domain,
        object_key,
    };
    let now = state.ticks;
    let r = runtime();
    if phase == 0 {
        if r.served >= SERVE_PLAN
            || matches!(r.step, Step::Release(_) | Step::Complete | Step::Absent)
        {
            return Err(Error::Closed);
        }
        r.mailboxes.reap(now, is_live);
        r.mailboxes.submit(authority, AnchorRequest::Read, now)
    } else {
        // Check the whole output range before collection; a pending result or
        // failed operation cannot write through an unchecked user pointer.
        let plan = super::m4::plan(state, slot, args[2], 32, true)?;
        r.mailboxes
            .collect(authority, Operation::Read, args[1], now, |digest| {
                let mut bytes = [0u8; 320];
                bytes[..32].copy_from_slice(digest);
                super::m4::write_plan(&plan, &bytes);
                Ok(())
            })
    }
}

/// TEST-only domain-0 compare-and-extend. Phase 0 copies the contiguous
/// 64-byte input after resolving the live ANCHOR capability; phase 1 consumes
/// only a ticket.
#[cfg(feature = "test-tpm-s7-anchor-extend")]
pub(super) fn anchor_extend(state: &State, slot: usize, args: [u64; 6]) -> (i64, u64) {
    match anchor_extend_checked(state, slot, args) {
        Ok(value) => (0, value),
        Err(error) => (error.code(), 0),
    }
}

#[cfg(feature = "test-tpm-s7-anchor-extend")]
fn anchor_extend_checked(state: &State, slot: usize, args: [u64; 6]) -> Result<u64, Error> {
    let phase = args[4];
    if args[5] != 0 || phase > 1 {
        return Err(Error::Invalid);
    }
    if phase == 0 {
        if args[3] != 0 {
            return Err(Error::Invalid);
        }
        if args[2] != 64 {
            return Err(Error::MessageSize);
        }
    }
    if phase == 1 && (args[2] != 0 || args[3] != 0) {
        return Err(Error::Invalid);
    }
    let pid = state.processes[slot].pid;
    let (domain, object_key) = super::m4::engine().check_anchor(pid, args[0])?;
    if domain != 0 {
        return Err(Error::Access);
    }
    let authority = Authority {
        pid,
        handle: args[0],
        domain,
        object_key,
    };
    let now = state.ticks;
    if phase == 1 {
        return runtime()
            .mailboxes
            .collect(authority, Operation::Extend, args[1], now, |_| Ok(()));
    }

    let r = runtime();
    if r.served >= SERVE_PLAN || matches!(r.step, Step::Release(_) | Step::Complete | Step::Absent)
    {
        return Err(Error::Closed);
    }

    // The entire range must be caller-owned and readable before either digest
    // enters the private mailbox. No user pointer survives this call.
    let input_plan = super::m4::plan(state, slot, args[1], 64, false)?;
    let input = super::m4::read_plan(&input_plan);
    let mut expected = [0u8; 32];
    let mut store = [0u8; 32];
    expected.copy_from_slice(&input[..32]);
    store.copy_from_slice(&input[32..64]);
    r.mailboxes.reap(now, is_live);
    r.mailboxes
        .submit(authority, AnchorRequest::Extend { expected, store }, now)
}

/// The exit follows the plan, not the apps' exits; the tick cap fails closed in finish().
#[cfg(feature = "native-tpm-s7-anchor")]
fn serve(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    if r.served == SERVE_PLAN || now >= SERVE_TICK_CAP {
        return Step::Release(
            r.transport
                .release(now, deadline)
                .unwrap_or_else(|error| failure(error)),
        );
    }
    r.mailboxes.reap(now, is_live);
    let Some(work) = r.mailboxes.begin(0, now, is_live) else {
        return Step::Serve;
    };
    // Only read, or the opt-in TEST compare-and-extend, reaches the TPM.
    if !matches!(work.request, AnchorRequest::Read)
        && !(cfg!(feature = "test-tpm-s7-anchor-extend")
            && matches!(work.request, AnchorRequest::Extend { .. }))
    {
        fail(b"ANCHOR_OPERATION");
    }
    let mut bytes = [0u8; codec::MAX_COMMAND];
    let command = codec::encode(
        Request::NvReadPublicArea {
            index: anchor_index(),
        },
        &mut bytes,
    )
    .unwrap_or_else(|_| fail(b"ENCODE"));
    Step::AnchorPublic(
        r.transport
            .execute(&command, now, deadline, LIMIT)
            .unwrap_or_else(|error| failure(error)),
        work,
    )
}

#[cfg(feature = "native-tpm-s7-anchor")]
fn anchor_public(r: &mut Runtime, ticket: Ticket, work: Work, now: u64, deadline: u64) -> Step {
    match r.transport.poll(ticket, now) {
        Ok(Poll::Pending) => Step::AnchorPublic(ticket, work),
        Ok(Poll::Complete(Response::NvPublicArea(area)))
            if area.attributes == ANCHOR_WRITTEN_ATTRIBUTES
                && area.size == 32
                && area.auth_policy().is_empty()
                && area.name == ANCHOR_WRITTEN_NAME =>
        {
            let mut bytes = [0u8; codec::MAX_COMMAND];
            let auth = codec::Password::new(&[]).unwrap_or_else(|_| fail(b"ENCODE"));
            let command = codec::encode(
                Request::NvRead {
                    index: anchor_index(),
                    auth,
                    size: 32,
                    offset: 0,
                },
                &mut bytes,
            )
            .unwrap_or_else(|_| fail(b"ENCODE"));
            Step::AnchorValue(
                r.transport
                    .execute(&command, now, deadline, LIMIT)
                    .unwrap_or_else(|error| failure(error)),
                work,
            )
        }
        // The TPM answered for the handle, but not with the written anchor: squatted or unwritten.
        Ok(Poll::Complete(_)) => settle(r, work, now, Completion::Failed(AnchorFailure::Corrupt)),
        Err(error) => settle(r, work, now, unavailable(error)),
    }
}

#[cfg(feature = "native-tpm-s7-anchor")]
fn anchor_value(r: &mut Runtime, ticket: Ticket, work: Work, now: u64) -> Step {
    match r.transport.poll(ticket, now) {
        Ok(Poll::Pending) => Step::AnchorValue(ticket, work),
        Ok(Poll::Complete(Response::Data { len: 32, bytes })) => {
            let mut value = [0u8; 32];
            value.copy_from_slice(&bytes[..32]);
            #[cfg(feature = "test-tpm-s7-anchor-extend")]
            if let AnchorRequest::Extend { expected, store } = work.request {
                if value != expected {
                    return settle(r, work, now, Completion::Failed(AnchorFailure::Conflict));
                }
                // TEST fault injection: the holder's handle closes after the
                // compare read, at the last point where revocation must still
                // stop the write.
                #[cfg(feature = "test-tpm-s7-anchor-revoke")]
                revoke_before_write(work);
                // KERNEL/IF0 remains held from the compare through command
                // submission. Charge the per-domain budget before this one
                // irreversible attempt, never on a stale expected value.
                if let Err(error) = r.mailboxes.may_submit_extend(work, now, is_live) {
                    return settle(r, work, now, Completion::Failed(error));
                }
                let event = anchor::extend_event(0, &store);
                let mut bytes = [0u8; codec::MAX_COMMAND];
                let auth = codec::Password::new(&[]).unwrap_or_else(|_| fail(b"ENCODE"));
                let command = codec::encode(
                    Request::NvExtend {
                        index: anchor_index(),
                        auth,
                        data: &event,
                    },
                    &mut bytes,
                )
                .unwrap_or_else(|_| fail(b"ENCODE"));
                // TEST fault injection: a one-tick deadline lets the transport's
                // own timeout path discard the response of an executed command.
                let armed = cfg!(feature = "test-tpm-s7-anchor-ambiguous") && ambiguous_armed();
                let ticks = if armed { 1 } else { LIMIT };
                let deadline = now
                    .checked_add(ticks)
                    .unwrap_or_else(|| fail(b"CLOCK_OVERFLOW"));
                #[cfg(feature = "test-tpm-s7-anchor-ambiguous")]
                if armed {
                    AMBIGUOUS_DEADLINE.store(deadline, Ordering::Release);
                }
                return Step::AnchorExtend(
                    r.transport
                        .execute(&command, now, deadline, LIMIT)
                        .unwrap_or_else(|error| failure(error)),
                    work,
                );
            }
            settle(r, work, now, Completion::Value(value))
        }
        Ok(Poll::Complete(_)) => settle(r, work, now, Completion::Failed(AnchorFailure::Corrupt)),
        Err(error) => settle(r, work, now, unavailable(error)),
    }
}

/// A lost or ambiguous NV_Extend response is never retried. The next explicit
/// read determines whether the TPM advanced; success requires a second read.
#[cfg(feature = "test-tpm-s7-anchor-extend")]
fn anchor_extended(r: &mut Runtime, ticket: Ticket, work: Work, now: u64, deadline: u64) -> Step {
    #[cfg(feature = "test-tpm-s7-anchor-ambiguous")]
    if now < AMBIGUOUS_DEADLINE.load(Ordering::Acquire) {
        return Step::AnchorExtend(ticket, work);
    }
    match r.transport.poll(ticket, now) {
        Ok(Poll::Pending) => Step::AnchorExtend(ticket, work),
        Ok(Poll::Complete(Response::Empty)) => {
            let mut bytes = [0u8; codec::MAX_COMMAND];
            let auth = codec::Password::new(&[]).unwrap_or_else(|_| fail(b"ENCODE"));
            let command = codec::encode(
                Request::NvRead {
                    index: anchor_index(),
                    auth,
                    size: 32,
                    offset: 0,
                },
                &mut bytes,
            )
            .unwrap_or_else(|_| fail(b"ENCODE"));
            Step::AnchorReadback(
                r.transport
                    .execute(&command, now, deadline, LIMIT)
                    .unwrap_or_else(|error| failure(error)),
                work,
            )
        }
        Ok(Poll::Complete(_)) => settle(r, work, now, Completion::Failed(AnchorFailure::Corrupt)),
        Err(error)
            if error.effect == Effect::Completed && error.fault == Fault::Tpm(TPM_RC_NV_RATE) =>
        {
            settle(r, work, now, Completion::Failed(AnchorFailure::RateLimited))
        }
        // A run-time timeout or cancellation leaves the transport ready but the
        // TPM effect unknown: the extend may have been applied. Report
        // Unavailable and never resubmit; the caller's next read reconciles.
        Err(error)
            if error.effect == Effect::Unknown
                && matches!(error.fault, Fault::Timeout | Fault::Cancelled) =>
        {
            serial::write(b"TPMCRB:ANCHOR_EXTEND_UNKNOWN\n");
            settle(r, work, now, Completion::Failed(AnchorFailure::Unavailable))
        }
        Err(error) => settle(r, work, now, unavailable(error)),
    }
}

#[cfg(feature = "test-tpm-s7-anchor-extend")]
fn ambiguous_armed() -> bool {
    #[cfg(feature = "test-tpm-s7-anchor-ambiguous")]
    {
        AMBIGUOUS_ARMED.swap(false, Ordering::AcqRel)
    }
    #[cfg(not(feature = "test-tpm-s7-anchor-ambiguous"))]
    {
        false
    }
}

/// Closes the caller's ANCHOR handle through the same engine call as its own
/// close, once. The live-authority check that follows must refuse the write.
#[cfg(feature = "test-tpm-s7-anchor-revoke")]
fn revoke_before_write(work: Work) {
    if REVOKE_ARMED.swap(false, Ordering::AcqRel) {
        super::m4::engine()
            .close(work.authority.pid, work.authority.handle)
            .unwrap_or_else(|_| fail(b"ANCHOR_REVOKE"));
        serial::write(b"TPMCRB:ANCHOR_REVOKED\n");
    }
}

#[cfg(feature = "test-tpm-s7-anchor-extend")]
fn anchor_readback(r: &mut Runtime, ticket: Ticket, work: Work, now: u64) -> Step {
    match r.transport.poll(ticket, now) {
        Ok(Poll::Pending) => Step::AnchorReadback(ticket, work),
        Ok(Poll::Complete(Response::Data { len: 32, bytes })) => {
            let AnchorRequest::Extend { expected, store } = work.request else {
                fail(b"ANCHOR_OPERATION");
            };
            let expected_after = anchor::chain_after(0, &expected, &store);
            let completion = if bytes[..32] == expected_after[..] {
                Completion::Extended
            } else {
                Completion::Failed(AnchorFailure::Corrupt)
            };
            settle(r, work, now, completion)
        }
        Ok(Poll::Complete(_)) => settle(r, work, now, Completion::Failed(AnchorFailure::Corrupt)),
        Err(error) => settle(r, work, now, unavailable(error)),
    }
}

/// Only a TPM response code is an operation result; any other fault stops the fixture.
#[cfg(feature = "native-tpm-s7-anchor")]
fn unavailable(error: Failure) -> Completion {
    match error.fault {
        Fault::Tpm(_) if error.effect == Effect::Completed => {
            Completion::Failed(AnchorFailure::Unavailable)
        }
        _ => failure(error),
    }
}

/// Exactly once per begun Work, also when reap made it Draining.
#[cfg(feature = "native-tpm-s7-anchor")]
fn settle(r: &mut Runtime, work: Work, now: u64, completion: Completion) -> Step {
    if r.mailboxes
        .complete(work.authority.domain, work.ticket, now, completion)
        .is_err()
    {
        fail(b"ANCHOR_COMPLETE");
    }
    r.served += 1;
    Step::Serve
}

#[cfg(feature = "native-tpm-crb")]
pub fn finish() {
    print_number(b"TPMCRB:WRITES:", WRITES.load(Ordering::Relaxed));
    print_number(b"TPMCRB:BOUNDS_REJECTED:", 7);
    print_number(
        b"TPMCRB:QUARANTINED:",
        u64::from(QUARANTINED.load(Ordering::Acquire)),
    );
    #[cfg(feature = "native-tpm-s7-anchor")]
    {
        let served = runtime().served;
        print_number(b"TPMCRB:ANCHOR_SERVED:", served);
        if served != SERVE_PLAN {
            fail(b"ANCHOR_PLAN");
        }
    }
    match runtime().step {
        Step::Complete
            if !cfg!(feature = "test-tpm-crb-absent")
                && !QUARANTINED.load(Ordering::Acquire)
                && WRITES.load(Ordering::Relaxed) > 0 =>
        {
            serial::write(b"TPMCRB:RELEASED:PASS\nTPMCRB:PASS\n");
        }
        Step::Absent if cfg!(feature = "test-tpm-crb-absent") => {
            serial::write(b"TPMCRB:ABSENT:PASS\n");
        }
        _ => fail(b"INCOMPLETE_OR_WRONG_CASE"),
    }
}

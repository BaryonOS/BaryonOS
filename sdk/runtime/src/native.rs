//! Native-only syscall boundary. This module is unavailable on the host, so a
//! host test cannot accidentally issue Linux int80 syscalls with the OS ABI.
use core::arch::asm;
use zeroize::Zeroizing;

use crate::{
    block::{self, BlockDevice, DRIVE_SIZE, READ_MAX, READ_RUN_MAX, SECTOR_SIZE},
    decode_return,
    entropy::{EntropyOrigin, EntropySource, EntropySources, ENTROPY_MAX, ENTROPY_TPM_MAX},
    network::{NetworkSource, NET_FRAME_MAX},
    process::{spawn_cap_words, ChildProcess, LaunchImage, ProcessStatus},
    validate_abi, zero_return, Capability, Error, Handle, Outgoing, ReceiveEndpoint, Received,
    Rights, SendEndpoint, MESSAGE_SIZE,
};

/// The lowest address of the stack of a process (`STACK` in `kernel/src/m2/m3.rs`). Of the
/// larger stack that some TEST profiles have, only the upper part of this size is erased.
const STACK: u64 = 0x7ffe_f000;

/// Overwrites the unused part of the stack, where earlier calls can have left secrets: a
/// value that moves leaves its bytes behind, and what is dropped later is only the new copy.
///
/// Call it from the outer loop, after a turn that can have handled a secret. The frame of
/// the caller stays as it is, so the functions that do handle one must not be inlined there.
#[inline(always)]
pub fn erase_stack() {
    // SAFETY: from the lowest address of this process's only stack to the stack pointer, where
    // nothing is in use: the code has no red zone, and the kernel saves no context there. The
    // instructions themselves use registers only.
    unsafe {
        asm!(
            "cmp rdi, rsp",
            "jae 2f",
            // Words that are still zero were never used. They stay, so that the kernel can
            // see how deep the stack went; the others become ones.
            "mov rcx, rsp",
            "sub rcx, rdi",
            "shr rcx, 3",
            "xor eax, eax",
            "repe scasq",
            "sub rdi, 8",
            "mov rcx, rsp",
            "sub rcx, rdi",
            "shr rcx, 3",
            "dec rax",
            "rep stosq",
            "2:",
            inout("rdi") STACK => _,
            out("rax") _,
            out("rcx") _,
        );
    }
}

fn raw_call(number: u64, args: [u64; 6]) -> (i64, u64) {
    let mut primary = number;
    let mut secondary = args[2];
    // SAFETY: Baryon OS ABI 1.0–1.11 preserves every GPR except RAX/RDX; int80 enters
    // a checked kernel gate. No Rust references cross this boundary. Callers
    // below keep local message buffers live for the complete synchronous copy.
    // No nomem/readonly flag: IPC can read or write the supplied memory.
    unsafe {
        asm!("int 0x80", inout("rax") primary,
             in("rdi") args[0], in("rsi") args[1], inout("rdx") secondary,
             in("r10") args[3], in("r8") args[4], in("r9") args[5],
             options(nostack));
    }
    (primary as i64, secondary)
}

fn call(number: u64, args: [u64; 6]) -> Result<u64, Error> {
    let (primary, secondary) = raw_call(number, args);
    decode_return(primary, secondary)
}

/// AUTH_SIGNAL query only. This opt-in syscall returns the positive epoch
/// in RAX, unlike the usual zero status and value in RDX.
pub fn auth_lock_epoch() -> Result<u64, Error> {
    match raw_call(0x93, [0; 6]) {
        (epoch, 0) if epoch > 0 => Ok(epoch as u64),
        (code, 0) if code < 0 => Err(Error::kernel(code)),
        _ => Err(Error::InvalidReturn),
    }
}

/// AUTH_SIGNAL of the Key Service: it is open and can serve. The kernel starts the
/// clients of the keys only after this signal, and only in the epoch `epoch`.
pub fn auth_unlock_ready(epoch: u64) -> Result<(), Error> {
    zero_return(call(0x93, [2, epoch, 0, 0, 0, 0]))
}

/// AUTH_TPM: hands one fixed TPM operation of the AUTH process to the kernel.
pub fn auth_tpm_submit(op: u64, request: &[u8]) -> Result<(), Error> {
    let args = [op, request.as_ptr() as u64, request.len() as u64, 0, 0, 0];
    match raw_call(0x94, args) {
        (0, 0) => Ok(()),
        (code, 0) if code < 0 => Err(Error::kernel(code)),
        _ => Err(Error::InvalidReturn),
    }
}

/// Answers question `number` of the operation. An answer without bytes ends it.
pub fn auth_tpm_answer(op: u64, number: u64, answer: &[u8]) -> Result<(), Error> {
    let args = [
        op,
        answer.as_ptr() as u64,
        answer.len() as u64,
        number,
        2,
        0,
    ];
    match raw_call(0x94, args) {
        (0, 0) => Ok(()),
        (code, 0) if code < 0 => Err(Error::kernel(code)),
        _ => Err(Error::InvalidReturn),
    }
}

/// The next question of the operation or its end, or the response code of a TPM that
/// refused. The kernel error -8 means: the TPM still works, look again.
pub fn auth_tpm_look(op: u64, reply: &mut [u8]) -> Result<Result<(), u32>, Error> {
    let args = [op, reply.as_mut_ptr() as u64, reply.len() as u64, 0, 1, 0];
    match raw_call(0x94, args) {
        (0, 0) => Ok(Ok(())),
        (code, 0) if code < 0 => Err(Error::kernel(code)),
        (code, 0) => u32::try_from(code)
            .map(Err)
            .map_err(|_| Error::InvalidReturn),
        _ => Err(Error::InvalidReturn),
    }
}

/// ASK_RECOVERY of the AUTH process: asks for one start of the recovery image. `Ok`: the
/// disk holds the request. The kernel error -8 means: not finished, call again.
pub fn ask_recovery() -> Result<(), Error> {
    zero_return(call(0x95, [0; 6]))
}

pub fn check_abi() -> Result<(), Error> {
    validate_abi(abi_info()?)
}

pub fn abi_info() -> Result<u64, Error> {
    call(0, [0; 6])
}

/// ABI 1.6: monotone PIT interrupt count since this boot, nominally 100 Hz.
/// Available only with the explicit clock feature; older profiles return ENOSYS.
/// This is not a wall clock and cannot validate TLS certificate dates.
pub fn monotonic_ticks() -> Result<u64, Error> {
    call(3, [0; 6])
}

/// ABI 1.9 opt-in profile: return a current UTC Unix timestamp read from CMOS.
/// The result is explicitly unauthenticated and must not validate TLS
/// certificates, authorize expiry, or replace a trusted time provider.
pub fn wall_clock_utc() -> Result<crate::clock::WallClockReading, Error> {
    let raw = call(0x73, [0; 6])?;
    Ok(crate::clock::WallClockReading::unauthenticated_rtc(
        raw as i64,
    ))
}

/// ABI1.7: atomically grow this process's private, zeroed RW/NX heap suffix.
/// Physical exhaustion returns Kernel(memory::OUT_OF_MEMORY); quota/metadata
/// exhaustion returns Kernel(-7). Normal errors allocate nothing. InvalidReturn
/// signals a kernel ABI violation: do not automatically retry an uncertain call.
/// Older profiles return ENOSYS. No shrink, delegation or implicit allocator.
pub fn heap_grow(pages: u64) -> Result<crate::memory::OwnedHeapPages, Error> {
    crate::memory::decode_growth(call(4, [pages, 0, 0, 0, 0, 0])?, pages)
}

/// Grow a contiguous heap extent through bounded atomic calls, yielding between
/// them. On failure, the error reports any prefix that remains mapped.
pub fn heap_grow_chunked(
    pages: u64,
) -> Result<crate::memory::OwnedHeapPages, crate::memory::HeapGrowthError> {
    crate::memory::grow_chunked(pages, heap_grow, yield_now)
}

pub fn yield_now() -> Result<(), Error> {
    zero_return(call(1, [0; 6]))
}

/// ABI 1.10: wait for authorized IPC queue conditions or an absolute PIT tick.
/// The kernel copies at most sixteen scalar conditions before scheduling; no
/// pointer is dereferenced on wake. Ready bits reserve/consume nothing. Zero
/// means the deadline elapsed without a ready condition. Empty conditions are
/// a timed sleep, not a raw device/IRQ wait. The future horizon is at most
/// IPC_WAIT_HORIZON_TICKS; callers retain their own protocol deadlines.
pub fn ipc_wait(conditions: &[crate::WaitCondition], deadline: u64) -> Result<u16, Error> {
    let bytes = crate::encode_wait(conditions)?;
    let pointer = if conditions.is_empty() {
        0
    } else {
        bytes.as_ptr() as u64
    };
    let mask = call(0x22, [pointer, conditions.len() as u64, deadline, 0, 0, 0])?;
    crate::decode_wait_mask(mask, conditions.len())
}

/// `ipc_wait` for a deadline that may be further away than the kernel accepts at once.
pub fn ipc_wait_until(conditions: &[crate::WaitCondition], deadline: u64) -> Result<u16, Error> {
    loop {
        let part = crate::wait_part(monotonic_ticks()?, deadline);
        let ready = ipc_wait(conditions, part)?;
        if ready != 0 || part == deadline {
            return Ok(ready);
        }
    }
}

pub fn exit(code: u64) -> ! {
    let _ = call(2, [code, 0, 0, 0, 0, 0]);
    // SAFETY: Exit may not return. An unexpected return terminates this user
    // process through the kernel's existing #UD boundary; never continue an app.
    unsafe {
        asm!("ud2", options(noreturn));
    }
}

pub fn close(handle: Handle) -> Result<(), Error> {
    zero_return(call(0x10, [handle.raw(), 0, 0, 0, 0, 0]))
}

pub fn derive(handle: Handle, reduced: Rights) -> Result<Handle, Error> {
    Handle::from_raw(call(0x11, [handle.raw(), reduced.bits(), 0, 0, 0, 0])?)
}

pub fn revoke(handle: Handle) -> Result<(), Error> {
    zero_return(call(0x12, [handle.raw(), 0, 0, 0, 0, 0]))
}

/// One nonblocking send. Success means queued, not acknowledged or durable.
/// No retry or inference about the peer's later behavior occurs here.
pub fn send(endpoint: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
    zero_return(call(
        0x20,
        [
            endpoint.handle().raw(),
            message.as_bytes().as_ptr() as u64,
            MESSAGE_SIZE as u64,
            0,
            0,
            0,
        ],
    ))
}

/// One nonblocking receive into a private stack buffer. The kernel validates
/// every output page and copies all bytes before returning to this process.
pub fn receive(endpoint: ReceiveEndpoint) -> Result<Received, Error> {
    let mut bytes = Zeroizing::new([0; MESSAGE_SIZE]);
    let length = call(
        0x21,
        [
            endpoint.handle().raw(),
            bytes.as_mut_ptr() as u64,
            MESSAGE_SIZE as u64,
            0,
            0,
            0,
        ],
    )?;
    match Received::from_bytes_mut(&mut bytes, length) {
        Ok(message) => Ok(message),
        Err(error) => {
            // A successful kernel receive may have installed up to two caps.
            // Do not leak them if a future ABI mismatch rejects the envelope.
            // Read only the two bounded descriptor positions from kernel output.
            let count = u32::from_le_bytes(bytes[20..24].try_into().unwrap());
            for i in 0..core::cmp::min(count as usize, 2) {
                if let Ok(handle) = Handle::from_raw(crate::message::get64(&bytes, 32 + i * 16)) {
                    let _ = close(handle);
                }
            }
            Err(error)
        }
    }
}

/// Explicitly discard delegated capabilities after protocol validation. The
/// original envelope is preserved for that validation and evidence. Attempts
/// every close, returning the first error. Call once per received message.
pub fn close_received_caps(message: &Received) -> Result<(), Error> {
    let mut first_error = None;
    for i in 0..message.cap_count() {
        if let Some(cap) = message.cap(i) {
            if let Err(error) = close(cap.handle) {
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Submit a READ of `length` (1..=128) bytes at `offset` within the scoped
/// `sector`, or of 1 to 8 whole sectors from offset 0 (native-volume broker).
/// NVMe also accepts exactly 16 sectors at a namespace-aligned absolute start.
/// Returns the broker ticket; data arrives through `block_wait`.
pub fn block_read(
    device: BlockDevice,
    sector: u64,
    offset: u64,
    length: u64,
) -> Result<u64, Error> {
    call(0x40, [device.handle().raw(), sector, offset, length, 0, 0])
}

/// Submit a WRITE of whole sectors: one, or up to 8 with the native-volume
/// broker, which refuses other lengths. The kernel copies all bytes from this live
/// buffer before returning; completion does not imply durability (FLUSH).
pub fn block_write(device: BlockDevice, sector: u64, data: &[u8]) -> Result<u64, Error> {
    call(
        0x42,
        [
            device.handle().raw(),
            sector,
            data.as_ptr() as u64,
            data.len() as u64,
            0,
            0,
        ],
    )
}

pub fn block_flush(device: BlockDevice) -> Result<u64, Error> {
    call(0x43, [device.handle().raw(), 0, 0, 0, 0, 0])
}

/// Exchange the window volume service's initial read handle for its selected
/// scope. On success the probe handle is closed. Read-only policy still applies.
pub fn select_volume(probe: BlockDevice, sectors: u64) -> Result<BlockDevice, Error> {
    let raw = call(0x55, [probe.handle().raw(), sectors, 0, 0, 0, 0])?;
    Handle::from_raw(raw).map(BlockDevice::from_handle)
}

/// S09 O13 syscall 0x44 (native-volume broker only; other profiles answer
/// ENOSYS): latch every kernel write-latch entry wholly inside this handle's
/// scope. Needs the WRITE right; no device access; idempotent.
pub fn block_latch(device: BlockDevice) -> Result<u64, Error> {
    call(0x44, [device.handle().raw(), 0, 0, 0, 0, 0])
}

/// Ask whether `length` bytes from `sector` on hold only zero (installer start and NVMe target
/// only, needs READ). The kernel tells in the start page how much it takes at once. `block_wait`
/// with one byte gives the answer: 1 for yes, 0 for no.
pub fn block_zero(device: BlockDevice, sector: u64, length: u64) -> Result<u64, Error> {
    call(0x46, [device.handle().raw(), sector, 0, length, 0, 0])
}

/// Ask the disk behind this handle who it is (installer start only, needs READ).
/// `out` is only checked here; `block_described` with the ticket fills it.
pub fn block_describe(device: BlockDevice, out: &mut [u8; DRIVE_SIZE]) -> Result<u64, Error> {
    call(
        0x45,
        [
            device.handle().raw(),
            out.as_mut_ptr() as u64,
            DRIVE_SIZE as u64,
            0,
            0,
            0,
        ],
    )
}
/// One poll for the answer: 0 capacity in sectors of 512 bytes, 8 flags (1: the
/// disk has such sectors, 2: it has an identity), 12 length of the identity,
/// 16 identity, 80 name.
pub fn block_described(
    device: BlockDevice,
    ticket: u64,
    out: &mut [u8; DRIVE_SIZE],
) -> Result<(), Error> {
    call(
        0x41,
        [
            device.handle().raw(),
            ticket,
            out.as_mut_ptr() as u64,
            DRIVE_SIZE as u64,
            0,
            0,
        ],
    )
    .map(|_| ())
}
/// Only init, in an installer start: let this installer write the disk that says to
/// be `identity`. While the kernel asks the disk, the error `is_again`: call again.
/// -17: the right was given already, so never show a refusal. Every other error
/// means that no right was given; do not ask again.
pub fn grant_install(installer: ChildProcess, identity: &[u8]) -> Result<(), Error> {
    call(
        0x54,
        [
            installer.handle().raw(),
            identity.as_ptr() as u64,
            identity.len() as u64,
            0,
            0,
            0,
        ],
    )
    .map(|_| ())
}

/// Poll one ticket until completion, yielding while the broker reports
/// EAGAIN, for at most `limit` polls. Copies READ data into `out`; whole
/// sectors go there directly, so its length is that of the request. A kernel
/// error is returned unchanged; the caller decides whether it is uncertain.
/// The answer is how often the disk was reset before this request: `block::Unflushed`.
pub fn block_wait(
    device: BlockDevice,
    ticket: u64,
    out: &mut [u8],
    limit: usize,
) -> Result<u32, Error> {
    let whole = !out.is_empty() && out.len().is_multiple_of(SECTOR_SIZE);
    if out.len() > if whole { READ_RUN_MAX } else { READ_MAX } {
        return Err(Error::MessageSize);
    }
    for _ in 0..limit {
        let mut bytes = [0; MESSAGE_SIZE];
        let target: &mut [u8] = if whole { out } else { &mut bytes };
        match call(
            0x41,
            [
                device.handle().raw(),
                ticket,
                target.as_mut_ptr() as u64,
                target.len() as u64,
                0,
                0,
            ],
        ) {
            Ok(value) if whole => {
                let (returned, resets) = block::receipt(value);
                return if returned == out.len() as u64 {
                    Ok(resets)
                } else {
                    Err(Error::InvalidMessage)
                };
            }
            Ok(value) => {
                let (returned, resets) = block::receipt(value);
                let data = block::completion(&bytes, returned, ticket, out.len())?;
                out.copy_from_slice(data);
                return Ok(resets);
            }
            Err(error) if error.is_again() => yield_now()?,
            Err(error) => return Err(error),
        }
    }
    Err(Error::Kernel(-13))
}

/// K05 (ABI 1.3): create an endpoint this process owns. The returned root
/// handle carries all endpoint rights; the kernel enforces the quota of four
/// owned endpoints per process and 64 in total.
pub fn endpoint_create() -> Result<Handle, Error> {
    Handle::from_raw(call(0x30, [0; 6])?)
}

/// K05 (ABI 1.3): start the image named by `image`, passing `arg` as startup
/// word 0 and at most two reduced capabilities (never RECV). Success returns
/// the only handle to the child's `Process` object.
pub fn spawn(image: LaunchImage, arg: u64, caps: &[Capability]) -> Result<ChildProcess, Error> {
    if caps.len() > 2 {
        return Err(Error::MessageSize);
    }
    let (h0, r0) = spawn_cap_words(caps.first().copied())?;
    let (h1, r1) = spawn_cap_words(caps.get(1).copied())?;
    Handle::from_raw(call(0x50, [image.handle().raw(), arg, h0, r0, h1, r1])?)
        .map(ChildProcess::from_handle)
}

/// K05 (ABI 1.3): end a running child. The kernel reclaims its memory,
/// closes its endpoints and revokes what it delegated before returning.
pub fn kill(child: ChildProcess) -> Result<(), Error> {
    zero_return(call(0x51, [child.handle().raw(), 0, 0, 0, 0, 0]))
}

/// K05 (ABI 1.3): read the lifecycle state of a child.
pub fn status(child: ChildProcess) -> Result<ProcessStatus, Error> {
    ProcessStatus::decode(call(0x52, [child.handle().raw(), 0, 0, 0, 0, 0])?)
}

/// ABI 1.11: replay one fixed UI service-group manifest after its compositor
/// has died. Only the manifest supervisor owns the matching Launch/Process
/// grants. Retire old presentation leaves first, then give each app a limited time
/// for its pause answer before requesting this allocation/installation phase;
/// fresh bindings are read from private startup metadata after success. The
/// kernel consumes the old Process handle; callers must not close it again.
pub fn restart_service_group(image: LaunchImage, old: ChildProcess) -> Result<ChildProcess, Error> {
    Handle::from_raw(call(
        0x53,
        [image.handle().raw(), old.handle().raw(), 0, 0, 0, 0],
    )?)
    .map(ChildProcess::from_handle)
}

/// ABI 1.11 unreleased window profile: replace one ended service of the kernel's
/// fixed table. Only the manifest supervisor holds the two grants. `is_again`
/// means ask later; after any other error the service stays off. On success the
/// kernel consumes the old Process handle.
pub fn restart_service(image: LaunchImage, old: ChildProcess) -> Result<ChildProcess, Error> {
    Handle::from_raw(call(
        0x53,
        [image.handle().raw(), old.handle().raw(), 2, 0, 0, 0],
    )?)
    .map(ChildProcess::from_handle)
}

/// ABI 1.11 unreleased window profile: start an app of the kernel's fixed table again
/// after its process ended. Only the manifest supervisor holds the two grants.
/// `is_again` means the old process is not down yet; ask later. On success the kernel
/// consumes the old Process handle and has rewritten the caller's startup page.
pub fn restart_app(image: LaunchImage, old: ChildProcess) -> Result<ChildProcess, Error> {
    Handle::from_raw(call(
        0x53,
        [image.handle().raw(), old.handle().raw(), 4, 0, 0, 0],
    )?)
    .map(ChildProcess::from_handle)
}

/// ABI 1.11 unreleased window profile: retire only the recorded old app
/// presentation leaves after the exact current compositor has died. No process
/// is started and no PID, epoch, storage/control grant or Process cap changes.
/// This wakes blocked old RPCs before init requests/awaits app pause. The old
/// Process handle remains owned for restart_service_group.
pub fn retire_service_group_presentation(
    image: LaunchImage,
    old: ChildProcess,
) -> Result<(), Error> {
    zero_return(call(
        0x53,
        [image.handle().raw(), old.handle().raw(), 1, 0, 0, 0],
    ))
}

/// Which sources a seed must have. It does not say that they work: a request does.
pub fn entropy_sources(source: EntropySource) -> Result<EntropySources, Error> {
    EntropySources::from_raw(call(0x62, [source.handle().raw(), 0, 0, 0, 0, 0])?)
        .ok_or(Error::InvalidReturn)
}

/// [`entropy_request`] for one named source, for a holder that tests and combines the
/// sources itself.
pub fn entropy_request_from(
    source: EntropySource,
    origin: EntropyOrigin,
    length: usize,
) -> Result<u64, Error> {
    let most = match origin {
        EntropyOrigin::Tpm => ENTROPY_TPM_MAX,
        _ => ENTROPY_MAX,
    };
    if length == 0 || length > most {
        return Err(Error::MessageSize);
    }
    call(
        0x60,
        [source.handle().raw(), length as u64, origin as u64, 0, 0, 0],
    )
}

/// Bytes for a number that only has to differ, such as the name of a disk. On a computer
/// they come from the processor alone, so they never go into a key, a nonce or a token, nor
/// into a number that protects something, such as the port of a network request.
pub fn identifier_request(source: EntropySource, length: usize) -> Result<u64, Error> {
    entropy_request_from(source, entropy_sources(source)?.first(), length)
}

/// B01 (ABI 1.4): ask the kernel entropy broker for `length` (1..=256) raw
/// bytes of the random device of a virtual machine; a computer has none and refuses. Returns the broker ticket; the bytes arrive through
/// `entropy_wait`. The kernel serializes requests: a second outstanding
/// request fails with EAGAIN.
pub fn entropy_request(source: EntropySource, length: usize) -> Result<u64, Error> {
    entropy_request_from(source, EntropyOrigin::Platform, length)
}

/// B01: poll one entropy ticket until the device answered, yielding on
/// EAGAIN, for at most `limit` polls. `out.len()` must equal the requested
/// length; the kernel writes exactly that many bytes or returns an error and
/// leaves `out` untouched. A short or empty device answer is an error, never
/// padded.
pub fn entropy_wait(
    source: EntropySource,
    ticket: u64,
    out: &mut [u8],
    limit: usize,
) -> Result<(), Error> {
    if out.is_empty() || out.len() > ENTROPY_MAX {
        return Err(Error::MessageSize);
    }
    for _ in 0..limit {
        match call(
            0x61,
            [
                source.handle().raw(),
                ticket,
                out.as_mut_ptr() as u64,
                out.len() as u64,
                0,
                0,
            ],
        ) {
            Ok(written) if written == out.len() as u64 => return Ok(()),
            Ok(_) => return Err(Error::InvalidReturn),
            Err(error) if error.is_again() => yield_now()?,
            Err(error) => return Err(error),
        }
    }
    Err(Error::Kernel(-13))
}

/// One whole request to one source. The broker serves one request at a time, so another
/// holder may keep it busy: that is waited for. On a computer an answer that came too late
/// is asked for again. No request begins after `busy_ticks`, and the kernel bounds each.
pub fn entropy_read(
    source: EntropySource,
    origin: EntropyOrigin,
    out: &mut [u8],
    busy_ticks: u64,
) -> Result<(), Error> {
    let until = monotonic_ticks()?.saturating_add(busy_ticks);
    loop {
        let result = entropy_request_from(source, origin, out.len())
            .and_then(|ticket| entropy_wait(source, ticket, out, usize::MAX));
        match result {
            Err(error)
                if (error.is_again()
                    || (error.is_timeout() && !matches!(origin, EntropyOrigin::Platform)))
                    && monotonic_ticks()? < until =>
            {
                yield_now()?
            }
            result => return result,
        }
    }
}

/// Whether a request for a seed failed only because a source of a computer was too slow or in
/// use. The device of a virtual machine gets no new attempt.
pub fn seed_late(source: EntropySource, error: Error) -> bool {
    (error.is_again() || error.is_timeout())
        && entropy_sources(source) == Ok(EntropySources::ProcessorAndTpm)
}

/// The share of the first source in a seed.
pub fn seed_first(source: EntropySource, out: &mut [u8], busy_ticks: u64) -> Result<(), Error> {
    entropy_read(source, entropy_sources(source)?.first(), out, busy_ticks)
}

/// The share of the TPM in a seed. `false`: a seed in this machine needs none.
pub fn seed_second(
    source: EntropySource,
    out: &mut [u8; ENTROPY_TPM_MAX],
    busy_ticks: u64,
) -> Result<bool, Error> {
    match entropy_sources(source)? {
        EntropySources::Platform => Ok(false),
        EntropySources::ProcessorAndTpm => {
            entropy_read(source, EntropyOrigin::Tpm, out, busy_ticks).map(|()| true)
        }
    }
}

/// Publish one raw Ethernet frame. Success is a ticket, not device completion
/// or peer delivery. The timeout is 1..=500 monotone 100 Hz ticks; never replay
/// a failed/uncertain transmission automatically.
pub fn net_send(source: NetworkSource, frame: &[u8], timeout_ticks: u64) -> Result<u64, Error> {
    if !(14..=NET_FRAME_MAX).contains(&frame.len()) {
        return Err(Error::MessageSize);
    }
    if !(1..=500).contains(&timeout_ticks) {
        return Err(Error::Kernel(-1));
    }
    let ticket = call(
        0x70,
        [
            source.handle().raw(),
            frame.as_ptr() as u64,
            frame.len() as u64,
            timeout_ticks,
            0,
            0,
        ],
    )?;
    if ticket == 0 {
        Err(Error::InvalidReturn)
    } else {
        Ok(ticket)
    }
}

/// Poll a previously published TX ticket. EAGAIN leaves it pending; completion
/// confirms only device processing, never acknowledgement by a remote peer.
pub fn net_poll_tx(source: NetworkSource, ticket: u64) -> Result<usize, Error> {
    let count = call(0x71, [source.handle().raw(), ticket, 0, 0, 0, 0])?;
    if !(14..=NET_FRAME_MAX as u64).contains(&count) {
        Err(Error::InvalidReturn)
    } else {
        Ok(count as usize)
    }
}

/// Receive at most one complete raw frame. EAGAIN means no frame is queued.
/// The kernel validates the complete writable output before consumption or
/// copying; errors leave it untouched. Caller supplies its own bounded wait.
pub fn net_receive(source: NetworkSource, out: &mut [u8]) -> Result<usize, Error> {
    if !(14..=NET_FRAME_MAX).contains(&out.len()) {
        return Err(Error::MessageSize);
    }
    let count = call(
        0x72,
        [
            source.handle().raw(),
            out.as_mut_ptr() as u64,
            out.len() as u64,
            0,
            0,
            0,
        ],
    )?;
    if count < 14 || count > out.len() as u64 {
        Err(Error::InvalidReturn)
    } else {
        Ok(count as usize)
    }
}

/// Link-watch refusal (kernel feature `native-net-link`, H04-T3): the NIC
/// link is down or not yet observed. Distinct from Offline (-14), which
/// means the device itself is unusable, and from Again (-8).
pub const NET_LINK_DOWN: i16 = -23;

/// Link-watch TX result (kernel feature `native-net-link`, H04-TXDOWN):
/// returned only by `net_poll_tx` (0x71) when the kernel observed a link edge
/// between publication and collection. The device completed the descriptor,
/// but the frame may or may not have left it. It is a completion, not a
/// refusal, and carries no length: never read it as a length-0 success.
pub const NET_TX_EDGE: i16 = -27;

/// Syscall 0x74 (kernel feature `native-net-link`, product and H04-T3 test
/// profiles): the kernel-owned `(epoch, up)` of the NIC link for the
/// NetworkSource owner. Read-only; it returns no device
/// registers, MAC or rights. Kernels without the profile return NoSys; a
/// device without VIRTIO_NET_F_STATUS returns -15 (link assumed active).
pub fn net_link(source: NetworkSource) -> Result<(u64, bool), Error> {
    let value = call(0x74, [source.handle().raw(), 0, 0, 0, 0, 0])?;
    // The kernel encodes `epoch << 1 | up`; epoch 0 is never handed out.
    match value >> 1 {
        0 => Err(Error::InvalidReturn),
        epoch => Ok((epoch, value & 1 != 0)),
    }
}

/// ABI1.8: public geometry only; a Handle value never grants display authority.
pub fn display_info(source: Handle, out: &mut [u8; 32]) -> Result<u64, Error> {
    let count = call(0x80, [source.raw(), out.as_mut_ptr() as u64, 32, 0, 0, 0])?;
    if count == 32 {
        Ok(count)
    } else {
        Err(Error::InvalidReturn)
    }
}

/// Synchronous bounded tile transfer, without a vsync/presentation guarantee.
pub fn display_blit(source: Handle, descriptor: &[u8; 32], pixels: &[u8]) -> Result<u64, Error> {
    if pixels.is_empty() || pixels.len() > 1024 || !pixels.len().is_multiple_of(4) {
        return Err(Error::MessageSize);
    }
    let count = call(
        0x81,
        [
            source.raw(),
            descriptor.as_ptr() as u64,
            pixels.as_ptr() as u64,
            pixels.len() as u64,
            0,
            0,
        ],
    )?;
    if count == pixels.len() as u64 / 4 {
        Ok(count)
    } else {
        Err(Error::InvalidReturn)
    }
}

/// Start an opt-in dirty batch in the current display epoch, without new rights.
pub fn display_begin_frame(source: Handle, epoch: u64) -> Result<u64, Error> {
    if epoch == 0 {
        return Err(Error::InvalidMessage);
    }
    match call(0x86, [source.raw(), epoch, 0, 0, 0, 0])? {
        0 => Err(Error::InvalidReturn),
        token => Ok(token),
    }
}
/// Stage one bounded tile; successful return is its exact pixel count.
pub fn display_stage_tile(
    source: Handle,
    descriptor: &[u8; 32],
    pixels: &[u8],
) -> Result<u64, Error> {
    if pixels.is_empty() || pixels.len() > 1024 || !pixels.len().is_multiple_of(4) {
        return Err(Error::MessageSize);
    }
    let count = call(
        0x87,
        [
            source.raw(),
            descriptor.as_ptr() as u64,
            pixels.as_ptr() as u64,
            pixels.len() as u64,
            0,
            0,
        ],
    )?;
    if count == pixels.len() as u64 / 4 {
        Ok(count)
    } else {
        Err(Error::InvalidReturn)
    }
}
/// Commit staged tiles; no physical scanout or vblank guarantee.
pub fn display_present_frame(source: Handle, epoch: u64, token: u64) -> Result<u64, Error> {
    if epoch == 0 || token == 0 {
        return Err(Error::InvalidMessage);
    }
    zero_return(call(0x88, [source.raw(), epoch, token, 0, 0, 0]))?;
    Ok(0)
}
/// Idempotent same-owner/epoch cleanup, including after a revoked batch.
pub fn display_abort_frame(source: Handle, epoch: u64) -> Result<u64, Error> {
    if epoch == 0 {
        return Err(Error::InvalidMessage);
    }
    zero_return(call(0x89, [source.raw(), epoch, 0, 0, 0, 0]))?;
    Ok(0)
}

/// Start the fixed polled PS/2 initialization. A ticket is not Ready.
pub fn input_reset_begin(source: Handle) -> Result<u64, Error> {
    let ticket = call(0x82, [source.raw(), 0, 0, 0, 0, 0])?;
    if ticket != 0 {
        Ok(ticket)
    } else {
        Err(Error::InvalidReturn)
    }
}

/// One bounded reset step. EAGAIN leaves the output unchanged and is not Ready.
pub fn input_reset_poll(source: Handle, ticket: u64, out: &mut [u8; 32]) -> Result<u64, Error> {
    let count = call(
        0x83,
        [source.raw(), ticket, out.as_mut_ptr() as u64, 32, 0, 0],
    )?;
    if count == 32 {
        Ok(count)
    } else {
        Err(Error::InvalidReturn)
    }
}

/// One raw status/data sample. Only the isolated source service owns this cap.
pub fn input_read(source: Handle, out: &mut [u8; 32]) -> Result<u64, Error> {
    let count = call(0x84, [source.raw(), out.as_mut_ptr() as u64, 32, 0, 0, 0])?;
    if count == 32 {
        Ok(count)
    } else {
        Err(Error::InvalidReturn)
    }
}

/// One change of a USB keyboard or mouse, for the holder of the same cap.
pub fn input_change(source: Handle, out: &mut [u8; 4]) -> Result<u64, Error> {
    let count = call(0x85, [source.raw(), out.as_mut_ptr() as u64, 4, 0, 0, 0])?;
    if count == 4 {
        Ok(count)
    } else {
        Err(Error::InvalidReturn)
    }
}

/// H05 native-system-power: ask the kernel for S5. Returns only on refusal;
/// profiles without this call answer ENOSYS (-2).
pub fn power_off(power: Handle) -> Error {
    match call(0x90, [power.raw(), 0, 0, 0, 0, 0]) {
        Ok(_) => Error::InvalidReturn,
        Err(error) => error,
    }
}

/// H05-T4 test-system-s3 only (ADR-H05-S3-SYSTEM-20261123), not a published
/// ABI: one S3 suspend with the POWER handle. `Ok` means a validated wake;
/// other profiles answer ENOSYS (-2).
pub fn suspend(power: Handle) -> Result<(), Error> {
    zero_return(call(0x91, [power.raw(), 0, 0, 0, 0, 0]))
}

/// B01 internal LOCK. Only init's POWER handle authorizes Key Service teardown.
/// The kernel verifies erasure separately before completing shutdown.
pub fn lock_keyring(power: Handle) -> Result<(), Error> {
    zero_return(call(0x92, [power.raw(), 0, 0, 0, 0, 0]))
}

/// Who has the screen and the keyboard (ADR-SECRET-ENTRY-20261231), for the desktop, the
/// process that asks for secrets and the two input processes. Others get an error.
pub fn console() -> Result<crate::console::Console, Error> {
    call(0x97, [0; 6]).map(crate::console::Console::from_word)
}
/// An input process holds nothing more from before `number`.
pub fn console_clean(number: u64) -> Result<(), Error> {
    zero_return(call(0x97, [1, number, 0, 0, 0, 0]))
}
/// The input policy saw Ctrl+Alt+Delete.
pub fn console_attention() -> Result<(), Error> {
    zero_return(call(0x97, [2, 0, 0, 0, 0, 0]))
}
/// TEST: a program of the screen group ends at one point of a change of the console.
pub fn console_end_test(plan: u64) -> Result<(), Error> {
    zero_return(call(0x97, [4, plan, 0, 0, 0, 0]))
}
/// TEST only, for the process that asks for secrets: opens the session without a sign-in.
pub fn console_open_test() -> Result<(), Error> {
    zero_return(call(0x97, [3, 0, 0, 0, 0, 0]))
}

// A03 session principal, `test-session-principal` profile only
// (docs/implementation/A03-SESSION-KERNEL-FIXTURE.md), not a published ABI.
// Handles are passed as raw values so refusal tests can present forged ones;
// a raw value never grants session authority. Older profiles answer ENOSYS (-2).

/// The 40-byte record `[key, user_id, state, unlock_epoch, switch_epoch]` of
/// the session `pid` is bound to, read with a `SESSION_OBSERVE` handle. A
/// refused call writes nothing.
pub fn session_of(observe: u64, pid: u64) -> Result<[u64; 5], Error> {
    session_record(0xD0, observe, pid)
}

/// U04 S3b `0xD5`: the record `[assist_mask, key, state, unlock_epoch,
/// switch_epoch]` of `pid`'s bound session, read with a `SESSION_OBSERVE`
/// handle. The mask holds only `ASSIST_READ`/`ASSIST_ACT`. A product with a
/// sign-in has it, and the TEST profiles for assistive technology; others
/// answer ENOSYS (-2).
pub fn assist_of(observe: u64, pid: u64) -> Result<[u64; 5], Error> {
    session_record(0xD5, observe, pid)
}

/// The record `[key, user_id, state, unlock_epoch, switch_epoch]` of a live
/// session `key`.
pub fn session_query(observe: u64, key: u64) -> Result<[u64; 5], Error> {
    session_record(0xD1, observe, key)
}

fn session_record(number: u64, observe: u64, selector: u64) -> Result<[u64; 5], Error> {
    // Five little-endian words (40 bytes), the native layout of `[u64; 5]`.
    let mut out = [0u64; 5];
    zero_return(call(
        number,
        [observe, selector, out.as_mut_ptr() as u64, 0, 0, 0],
    ))?;
    Ok(out)
}

/// Open a session for `user` with a `SESSION_ISSUE` handle; returns its key.
pub fn session_open(issue: u64, user: u64) -> Result<u64, Error> {
    match call(0xD2, [issue, user, 0, 0, 0, 0])? {
        // Key 0 is never issued; treat it as a kernel ABI violation.
        0 => Err(Error::InvalidReturn),
        key => Ok(key),
    }
}

/// Move `key` to `state` (1 Active, 2 Locked); returns the unlock epoch.
pub fn session_set_state(issue: u64, key: u64, state: u64) -> Result<u64, Error> {
    call(0xD3, [issue, key, state, 0, 0, 0])
}

/// [`session_open`] of the sign-in profile: the kernel opens only while `epoch`, in which
/// the sign-in began, is still the lock epoch.
pub fn session_open_in(issue: u64, user: u64, epoch: u64) -> Result<u64, Error> {
    match call(0xD2, [issue, user, epoch, 0, 0, 0])? {
        0 => Err(Error::InvalidReturn),
        key => Ok(key),
    }
}

/// The same for a locked session: makes `key` active.
pub fn session_unlock_in(issue: u64, key: u64, epoch: u64) -> Result<u64, Error> {
    call(0xD3, [issue, key, 1, epoch, 0, 0])
}

/// Retire `key`; returns the number of bound processes the kernel ended.
pub fn session_retire(issue: u64, key: u64) -> Result<u64, Error> {
    call(0xD4, [issue, key, 0, 0, 0, 0])
}

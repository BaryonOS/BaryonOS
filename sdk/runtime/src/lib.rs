#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
//! Allocation-free userspace bindings for the common Baryon OS int80 ABI 1.x.
//!
//! A numeric handle is meaningful only in the calling process. These wrappers
//! check representation; only the kernel checks authority and object lifetime.
//! Message policy and automatic retries are deliberately left to the caller.

pub mod app_control;
pub mod block;
pub mod console;
mod message;
pub mod process;
pub use block::BlockDevice;
pub use entropy::{EntropyOrigin, EntropySource, EntropySources, ENTROPY_MAX, ENTROPY_TPM_MAX};
pub use message::{Outgoing, Received, MAX_CAPS, MAX_PAYLOAD, MESSAGE_SIZE};
pub use process::{ChildProcess, LaunchImage, ProcessStatus};
pub mod clock;
pub mod entropy;
pub mod memory;
pub mod network;
pub mod peer;
// Host codecs stay available; bare consumers explicitly select the PPR API.
#[cfg(any(not(target_os = "none"), feature = "personal-preferences"))]
pub mod preferences;
pub mod tls_time;
pub use network::{NetworkSource, NET_FRAME_MAX};

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub mod native;

/// Syscall seam for request/reply clients. EAGAIN on send must guarantee that
/// nothing was enqueued; a successful receive owns the kernel-delivered cap
/// handles in `Received` until the client closes them.
pub trait Transport {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), Error>;
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, Error>;
    fn yield_now(&mut self) -> Result<(), Error>;
    fn close(&mut self, handle: Handle) -> Result<(), Error>;
    /// Absolute monotonic tick `ticks` from now for one reply wait, computed
    /// once per reply. `None` (default) keeps nonblocking `yield_now` polling.
    fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, Error> {
        let _ = ticks;
        Ok(None)
    }
    /// Wait until `endpoint` may hold a message or `deadline` passes. `false`
    /// means the deadline elapsed; `true` is only a hint to retry `receive`.
    fn wait_receive(&mut self, endpoint: ReceiveEndpoint, deadline: u64) -> Result<bool, Error> {
        let _ = (endpoint, deadline);
        self.yield_now().map(|()| true)
    }
    /// `wait_receive` for a request that changes nothing. A caller may end this wait
    /// early, because no result can be lost.
    fn wait_read(&mut self, endpoint: ReceiveEndpoint, deadline: u64) -> Result<bool, Error> {
        self.wait_receive(endpoint, deadline)
    }
}

/// 75 s for one answer of a storage service. The kernel ends one command to a disk after
/// at most 10 s and a flush after 30 s, and a save needs two flushes. A read waits as long, because
/// it can stand behind the save of another app.
pub const STORAGE_REPLY_TICKS: u64 = 7_500;
/// The same for a record of the system: the volume wipes the version that a save replaces
/// before it answers, which takes a third flush.
pub const SYSTEM_REPLY_TICKS: u64 = 10_500;

/// One turn of a wait for a storage service. `false`: the time is over. Without a clock
/// (`deadline` is `None`) the caller counts its turns.
pub fn wait_storage<T: Transport>(
    transport: &mut T,
    endpoint: ReceiveEndpoint,
    deadline: Option<u64>,
    changes: bool,
) -> Result<bool, Error> {
    match deadline {
        None => transport.yield_now().map(|()| true),
        Some(at) if changes => transport.wait_receive(endpoint, at),
        Some(at) => transport.wait_read(endpoint, at),
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub struct NativeTransport;

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl Transport for NativeTransport {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
        native::send(endpoint, message)
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, Error> {
        native::receive(endpoint)
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        native::yield_now()
    }
    fn close(&mut self, handle: Handle) -> Result<(), Error> {
        native::close(handle)
    }
}

/// `NativeTransport` whose reply waits block in ABI 1.10 `ipc_wait` on the
/// caller's own receive endpoint. Other ABI profiles keep `yield_now` polling.
/// The wait grants no authority; the kernel still checks the endpoint handle.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub struct NativeReplyWait {
    wait: bool,
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl NativeReplyWait {
    pub const fn new(abi: u64) -> Self {
        Self {
            wait: supports_ipc_wait(abi),
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl Transport for NativeReplyWait {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
        native::send(endpoint, message)
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, Error> {
        native::receive(endpoint)
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        native::yield_now()
    }
    fn close(&mut self, handle: Handle) -> Result<(), Error> {
        native::close(handle)
    }
    fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, Error> {
        if !self.wait {
            return Ok(None);
        }
        clock::now_monotonic()?
            .checked_add(ticks)
            .map(Some)
            .ok_or(Error::InvalidReturn)
    }
    fn wait_receive(&mut self, endpoint: ReceiveEndpoint, deadline: u64) -> Result<bool, Error> {
        if !self.wait {
            return self.yield_now().map(|()| true);
        }
        Ok(native::ipc_wait_until(&[WaitCondition::receive(endpoint)], deadline)? != 0)
    }
}

pub const ABI_MAJOR: u64 = 1;
pub const ABI_MAX_MINOR: u64 = 11;

/// Known profiles that implement syscall 0x22. Compatibility with the common
/// ABI alone does not imply this optional feature; unknown revisions remain
/// unsupported until reviewed. This pure query grants no endpoint authority.
pub const fn supports_ipc_wait(version: u64) -> bool {
    matches!(version, 0x1_0000_000a | 0x1_0000_000b)
}

/// ABI 1.10 bounded IPC queue wait. Representations do not grant authority.
pub const IPC_WAIT_MAX: usize = 16;
pub const IPC_WAIT_HORIZON_TICKS: u64 = 1000;

/// The end of the next part of a wait until `deadline`. The kernel refuses a deadline
/// beyond its horizon.
#[cfg(any(test, all(target_arch = "x86_64", target_os = "none")))]
const fn wait_part(now: u64, deadline: u64) -> u64 {
    let horizon = now.saturating_add(IPC_WAIT_HORIZON_TICKS);
    if deadline < horizon {
        deadline
    } else {
        horizon
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitCondition {
    handle: Handle,
    interest: u64,
}
impl WaitCondition {
    pub const fn send(endpoint: SendEndpoint) -> Self {
        Self {
            handle: endpoint.handle(),
            interest: 1,
        }
    }
    pub const fn receive(endpoint: ReceiveEndpoint) -> Self {
        Self {
            handle: endpoint.handle(),
            interest: 2,
        }
    }
}

#[cfg(any(test, all(target_arch = "x86_64", target_os = "none")))]
fn encode_wait(conditions: &[WaitCondition]) -> Result<[u8; 256], Error> {
    if conditions.len() > IPC_WAIT_MAX {
        return Err(Error::MessageSize);
    }
    let mut bytes = [0; 256];
    for (condition, entry) in conditions
        .iter()
        .zip(bytes.as_chunks_mut::<16>().0.iter_mut())
    {
        entry[..8].copy_from_slice(&condition.handle.raw().to_le_bytes());
        entry[8..].copy_from_slice(&condition.interest.to_le_bytes());
    }
    Ok(bytes)
}

#[cfg(any(test, all(target_arch = "x86_64", target_os = "none")))]
fn decode_wait_mask(value: u64, count: usize) -> Result<u16, Error> {
    if count > IPC_WAIT_MAX || value >> count != 0 {
        return Err(Error::InvalidReturn);
    }
    Ok(value as u16)
}

/// The common syscall contract is unchanged across the existing 1.0–1.11
/// profiles (1.3 adds process management, 1.4 entropy, 1.5 raw NIC,
/// 1.6 monotonic ticks, 1.7 private heap growth, 1.8 display/input,
/// 1.9 opt-in unauthenticated RTC UTC, 1.10 opt-in IPC wait, and 1.11 fixed service-group replacement).
/// Unknown revisions require a separate compatibility check.
pub fn validate_abi(version: u64) -> Result<(), Error> {
    if version >> 32 == ABI_MAJOR && version as u32 as u64 <= ABI_MAX_MINOR {
        Ok(())
    } else {
        Err(Error::UnsupportedAbi)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidHandle,
    InvalidRights,
    MessageSize,
    InvalidMessage,
    InvalidReturn,
    UnsupportedAbi,
    /// The negative code of a refusal. In 16 bits, because every error of a client
    /// holds up to three of these and each `?` copies them.
    Kernel(i16),
}

impl Error {
    /// The error for the negative first result `code` of a system call. A code that
    /// does not fit is no known refusal of the kernel.
    pub(crate) fn kernel(code: i64) -> Self {
        i16::try_from(code).map_or(Self::InvalidReturn, Self::Kernel)
    }
    /// The current kernel guarantees that EAGAIN publishes/receives nothing.
    pub const fn is_again(self) -> bool {
        matches!(self, Self::Kernel(-8))
    }
    /// The kernel ended the request because its time was over.
    pub const fn is_timeout(self) -> bool {
        matches!(self, Self::Kernel(-13))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(u64);

impl Handle {
    /// Validate the ABI representation, without claiming that the slot is live
    /// or that the caller owns any particular right.
    pub const fn from_raw(raw: u64) -> Result<Self, Error> {
        let slot = raw as u32;
        if slot == 0 || slot >= 256 || raw >> 32 == 0 {
            Err(Error::InvalidHandle)
        } else {
            Ok(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendEndpoint(Handle);

impl SendEndpoint {
    pub const fn from_handle(handle: Handle) -> Self {
        Self(handle)
    }
    pub const fn handle(self) -> Handle {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiveEndpoint(Handle);

impl ReceiveEndpoint {
    pub const fn from_handle(handle: Handle) -> Self {
        Self(handle)
    }
    pub const fn handle(self) -> Handle {
        self.0
    }
}

/// The currently defined endpoint, block, launch and process right bits.
/// Rights are requested reductions; constructing this value never installs
/// or enlarges authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights(u64);

impl Rights {
    pub const NONE: Self = Self(0);
    pub const SEND: Self = Self(1);
    pub const RECV: Self = Self(2);
    pub const DERIVE: Self = Self(4);
    pub const TRANSFER: Self = Self(8);
    pub const REVOKE: Self = Self(16);
    pub const BLOCK_READ: Self = Self(1);
    pub const BLOCK_WRITE: Self = Self(32);
    pub const BLOCK_FLUSH: Self = Self(64);
    /// K05: start the image a `Launch` object names.
    pub const LAUNCH: Self = Self(128);
    /// K05: read the lifecycle state of a spawned child.
    pub const OBSERVE: Self = Self(256);
    /// K05: end a spawned child.
    pub const KILL: Self = Self(512);
    /// B01: read raw bytes from the kernel entropy broker (Key Service only).
    pub const ENTROPY: Self = Self(1024);
    /// Raw NIC transport for the isolated network service, not an app grant.
    pub const NETWORK: Self = Self(2048);
    /// Manifest-only display transport; this representation grants no authority.
    pub const DISPLAY: Self = Self(4096);
    /// Manifest-only raw input transport for the isolated source service.
    pub const INPUT: Self = Self(8192);
    /// Manifest-only system power request for init; never delegable.
    pub const POWER: Self = Self(16384);
    /// L01: map one sealed, verified, read-only artifact; manifest-only.
    pub const ARTIFACT_MAP: Self = Self(32768);
    /// L01: read sealed artifact bytes and report a digest; manifest-only.
    pub const ARTIFACT_VERIFY: Self = Self(65536);
    /// One manifest-bound cold-freshness domain. This bit grants no authority.
    pub const ANCHOR: Self = Self(1 << 17);
    /// A03: open, lock, unlock and retire sessions; manifest-only, session
    /// service only, never delegable.
    pub const SESSION_ISSUE: Self = Self(1 << 18);
    /// A03: read a sender's kernel session record; manifest-only, never delegable.
    pub const SESSION_OBSERVE: Self = Self(1 << 19);
    /// L01: fill one artifact generation and seal it; manifest-only, never
    /// held with `ARTIFACT_MAP` or `ARTIFACT_VERIFY` by one process.
    pub const ARTIFACT_FILL: Self = Self(1 << 20);
    /// H03-T3b: audio output transport; manifest-only, ring-3 audio broker
    /// only, never delegable.
    pub const AUDIO: Self = Self(1 << 21);
    /// U04 S3: read one session's semantic view; manifest-only, first-party
    /// accessibility broker only, never delegable.
    pub const ASSIST_READ: Self = Self(1 << 22);
    /// U04 S3: request advertised actions in that session; never implied by
    /// `ASSIST_READ`.
    pub const ASSIST_ACT: Self = Self(1 << 23);
    pub const KNOWN_MASK: u64 = (1 << 24) - 1;

    pub const fn from_bits(bits: u64) -> Result<Self, Error> {
        if bits & !Self::KNOWN_MASK != 0 {
            Err(Error::InvalidRights)
        } else {
            Ok(Self(bits))
        }
    }
    pub const fn bits(self) -> u64 {
        self.0
    }
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability {
    pub handle: Handle,
    pub rights: Rights,
}

/// Validate the register result before exposing a kernel result to safe code.
/// Unknown negative error codes of 16 bits are preserved for future service extensions.
pub fn decode_return(primary: i64, secondary: u64) -> Result<u64, Error> {
    match (primary, secondary) {
        (0, value) => Ok(value),
        (code, 0) if code < 0 => Err(Error::kernel(code)),
        _ => Err(Error::InvalidReturn),
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub(crate) fn zero_return(result: Result<u64, Error>) -> Result<(), Error> {
    match result? {
        0 => Ok(()),
        _ => Err(Error::InvalidReturn),
    }
}

#[cfg(test)]
mod wait_tests {
    use super::*;
    #[test]
    fn no_part_of_a_wait_is_longer_than_the_kernel_accepts() {
        let deadline = 50 + STORAGE_REPLY_TICKS;
        let (mut now, mut parts) = (50, 0);
        while now != deadline {
            let part = wait_part(now, deadline);
            assert!(part > now && part - now <= IPC_WAIT_HORIZON_TICKS);
            now = part;
            parts += 1;
        }
        assert_eq!(parts, 8);
        assert_eq!(wait_part(80, 70), 70);
    }

    #[test]
    fn wait_support_includes_known_minor_eleven_and_rejects_other_profiles() {
        const KNOWN: [bool; 2] = [
            supports_ipc_wait(0x1_0000_000a),
            supports_ipc_wait(0x1_0000_000b),
        ];
        assert_eq!(KNOWN, [true, true]);
        for minor in 0..10 {
            assert!(!supports_ipc_wait((1 << 32) | minor));
        }
        for minor in [12, 255, u64::from(u32::MAX)] {
            assert!(!supports_ipc_wait((1 << 32) | minor));
        }
        for major in [0, 2, u64::from(u32::MAX)] {
            for minor in [10, 11] {
                assert!(!supports_ipc_wait((major << 32) | minor));
            }
        }
        // RTC/common ABI compatibility must never accidentally select wait.
        assert_eq!(validate_abi(0x1_0000_0009), Ok(()));
        assert!(!supports_ipc_wait(0x1_0000_0009));
    }

    fn send(raw: u64) -> WaitCondition {
        WaitCondition::send(SendEndpoint::from_handle(Handle::from_raw(raw).unwrap()))
    }
    #[test]
    fn all_full_handle_bits_and_interests_are_encoded_without_padding() {
        let first = send(0x1234567800000001);
        let last = WaitCondition::receive(ReceiveEndpoint::from_handle(
            Handle::from_raw(0xffffffff000000ff).unwrap(),
        ));
        let bytes = encode_wait(&[first, last]).unwrap();
        assert_eq!(&bytes[..8], &0x1234567800000001u64.to_le_bytes());
        assert_eq!(&bytes[8..16], &1u64.to_le_bytes());
        assert_eq!(&bytes[16..24], &0xffffffff000000ffu64.to_le_bytes());
        assert_eq!(&bytes[24..32], &2u64.to_le_bytes());
        assert!(bytes[32..].iter().all(|byte| *byte == 0));
        assert_eq!(encode_wait(&[]), Ok([0; 256]));
        assert!(encode_wait(&[first; 16]).is_ok());
        assert_eq!(encode_wait(&[first; 17]), Err(Error::MessageSize));
    }
    #[test]
    fn returned_mask_is_bounded_by_count_including_empty_sleep() {
        for count in 0..=16 {
            let allowed = (1u64 << count) - 1;
            assert_eq!(decode_wait_mask(0, count), Ok(0));
            assert_eq!(decode_wait_mask(allowed, count), Ok(allowed as u16));
            assert_eq!(
                decode_wait_mask(1 << count, count),
                Err(Error::InvalidReturn)
            );
        }
        assert_eq!(decode_wait_mask(0, 17), Err(Error::InvalidReturn));
        assert_eq!(decode_wait_mask(u64::MAX, 16), Err(Error::InvalidReturn));
    }
    #[test]
    fn minor_eleven_preserves_old_abi_and_return_rules() {
        for minor in 0..=11 {
            assert_eq!(validate_abi((1 << 32) | minor), Ok(()));
        }
        assert_eq!(validate_abi((1 << 32) | 12), Err(Error::UnsupportedAbi));
        assert_eq!(decode_return(0, 0xffff), Ok(0xffff));
        assert_eq!(decode_return(-10, 0), Err(Error::Kernel(-10)));
        assert_eq!(decode_return(-10, 1), Err(Error::InvalidReturn));
    }
}

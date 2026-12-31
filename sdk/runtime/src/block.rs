//! Representation and completion checks for the existing scoped block ABI
//! (syscalls 0x40-0x43). A `BlockDevice` value is only a handle number; the
//! kernel checks scope, rights, binding and ticket on every call.
use crate::{Error, Handle, MESSAGE_SIZE};

pub const SECTOR_SIZE: usize = 512;
/// What the kernel says about a disk (`native::block_describe`).
pub const DRIVE_SIZE: usize = 128;
/// The broker returns at most this many bytes per READ completion envelope.
pub const READ_MAX: usize = 128;
/// Most bytes of a WRITE request for whole sectors (native-volume broker only).
pub const RUN_MAX: usize = 8 * SECTOR_SIZE;
/// Maximum whole-sector READ: exactly 16 sectors on namespace-aligned NVMe;
/// other batches contain at most 8 sectors.
pub const READ_RUN_MAX: usize = 16 * SECTOR_SIZE;

/// Use the larger supported batch only when it is complete.
pub fn read_batch(maximum: usize, remaining: usize) -> usize {
    if maximum == READ_RUN_MAX && remaining >= READ_RUN_MAX {
        READ_RUN_MAX
    } else {
        remaining.min(RUN_MAX)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockDevice(Handle);

impl BlockDevice {
    pub const fn from_handle(handle: Handle) -> Self {
        Self(handle)
    }
    pub const fn handle(self) -> Handle {
        self.0
    }
}

/// The value of a successful poll: the length, and how often the disk was reset before the request.
pub const fn receipt(value: u64) -> (u64, u32) {
    (value & u32::MAX as u64, (value >> 32) as u32)
}

/// The flush itself succeeded, but the disk was reset since the oldest use before it. The
/// block broker never answers a flush with this code.
pub const RESET: Error = Error::Kernel(-10);

/// The oldest read or write of one user of a disk since its last confirmed flush. After a reset
/// the drive may have lost what it accepted before, also when another program caused the reset,
/// and a later flush succeeds all the same.
///
/// It cannot see a request that still runs: finish and record each read or write before the
/// flush that has to cover it.
#[derive(Debug, Default)]
pub struct Unflushed(Option<u32>);

impl Unflushed {
    /// A read or write succeeded, after so many resets.
    pub fn used(&mut self, resets: u32) {
        self.0.get_or_insert(resets);
    }

    /// Nothing was used since the last confirmed flush.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The result of a flush, which is only a success for everything that was used before it when
    /// the disk was not reset in between. An error ends what was running, so the count begins again.
    pub fn flushed(&mut self, result: Result<u32, Error>) -> Result<(), Error> {
        match result {
            // The disk was busy, so there was no flush.
            Err(error) if error.is_again() => Err(error),
            Err(error) => {
                self.0 = None;
                Err(error)
            }
            Ok(resets) if self.0.take().is_some_and(|oldest| oldest != resets) => Err(RESET),
            Ok(_) => Ok(()),
        }
    }
}

/// Validate a poll (0x41) completion envelope for `ticket`. Returns the data
/// bytes (empty for WRITE/FLUSH). Any non-canonical envelope is rejected so
/// a caller never interprets bytes that the broker did not define.
pub fn completion(
    bytes: &[u8; MESSAGE_SIZE],
    returned: u64,
    ticket: u64,
    expected: usize,
) -> Result<&[u8], Error> {
    let get64 = |at: usize| {
        let mut word = [0; 8];
        word.copy_from_slice(&bytes[at..at + 8]);
        u64::from_le_bytes(word)
    };
    let get32 =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    if expected > READ_MAX
        || returned != expected as u64
        || get64(0) != 0
        || get64(8) != ticket
        || get32(16) as usize != expected
        || get32(20) != 0
        || bytes[24..64].iter().any(|byte| *byte != 0)
        || bytes[64 + expected..].iter().any(|byte| *byte != 0)
    {
        return Err(Error::InvalidMessage);
    }
    Ok(&bytes[64..64 + expected])
}

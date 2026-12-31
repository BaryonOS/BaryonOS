#![forbid(unsafe_code)]
//! Representation for the B01 entropy broker ABI (syscalls 0x60 to 0x62, ABI
//! 1.4). The value is a handle number; only the kernel checks that it is a
//! live `Entropy` capability of the calling process.
use crate::Handle;

/// Largest number of raw bytes one request may ask for.
pub const ENTROPY_MAX: usize = 256;

/// Largest number of bytes one request to the TPM may ask for.
pub const ENTROPY_TPM_MAX: usize = 64;

/// Where the bytes of one request come from (ADR-ENTROPY-SOURCES-20261230).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum EntropyOrigin {
    /// The random device of the virtual machine.
    Platform = 0,
    Processor = 1,
    Tpm = 2,
}

/// The sources that a seed must have, all of them, as the kernel names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntropySources {
    Platform,
    /// One of the two alone never makes a key.
    ProcessorAndTpm,
}

impl EntropySources {
    /// Nothing for a set that this program does not know: it then makes no key.
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            1 => Some(Self::Platform),
            6 => Some(Self::ProcessorAndTpm),
            _ => None,
        }
    }
    /// The source of the large share.
    pub const fn first(self) -> EntropyOrigin {
        match self {
            Self::Platform => EntropyOrigin::Platform,
            Self::ProcessorAndTpm => EntropyOrigin::Processor,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropySource(Handle);

impl EntropySource {
    pub const fn from_handle(handle: Handle) -> Self {
        Self(handle)
    }
    pub const fn handle(self) -> Handle {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_set_of_sources_and_a_single_physical_source_make_no_seed() {
        for raw in (0..64).chain([u64::MAX]) {
            let known = EntropySources::from_raw(raw).map(EntropySources::first);
            assert_eq!(
                known,
                match raw {
                    1 => Some(EntropyOrigin::Platform),
                    6 => Some(EntropyOrigin::Processor),
                    _ => None,
                }
            );
        }
    }
}

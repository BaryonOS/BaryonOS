#![allow(unsafe_code)]
#![allow(unused)]

use chacha20::ChaCha20Rng;
use chacha20::rand_core::{Rng, SeedableRng};

#[cfg(all(target_os = "none", not(chacha20_backend = "soft")))]
compile_error!("Baryon OS processes require --cfg chacha20_backend=\"soft\"; no SIMD fallback");

/// Baryon OS: a ChaCha20 stream in place of sPCG32, whose state follows from a
/// few outputs. TCP sequence numbers are outputs that everyone on the path sees.
#[derive(Debug)]
pub(crate) struct Rand {
    stream: ChaCha20Rng,
}

impl Rand {
    pub(crate) fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            stream: ChaCha20Rng::from_seed(seed),
        }
    }

    #[cfg(test)]
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            stream: ChaCha20Rng::seed_from_u64(seed),
        }
    }

    pub(crate) fn rand_u32(&mut self) -> u32 {
        self.stream.next_u32()
    }

    pub(crate) fn rand_u16(&mut self) -> u16 {
        let n = self.rand_u32();
        (n ^ (n >> 16)) as u16
    }

    pub(crate) fn rand_source_port(&mut self) -> u16 {
        loop {
            let res = self.rand_u16();
            if res > 1024 {
                return res;
            }
        }
    }
}

//! From the password to the key that the TPM compares and that masks `U` (#2401,
//! ADR-PASSWORD-DERIVATION-20261231). The TPM limits the guesses; this makes each guess dear for
//! somebody who no longer needs the TPM.
use argon2::{Algorithm, Argon2, Block, Params, Version};
use keyring_core::KEY_BYTES;
use zeroize::Zeroizing;

/// `O2SEAL05` stands for these numbers, so a change of one needs a new version of that record.
const MEMORY_KIB: u32 = 64 << 10;
const PASSES: u32 = 3;
/// Our own choice: the recommendation of RFC 9106 has four. This service runs on one processor,
/// so more lanes would only let an attacker divide the work.
const LANES: u32 = 1;
/// The blocks of 1 KiB that a derivation fills.
pub const BLOCKS: usize = MEMORY_KIB as usize;
pub type Memory = [Block];

/// The key of `secret` with the `salt` of one sealed object. `None` when `memory` is not exactly
/// [`BLOCKS`] long: there is no weaker setting. `memory` is empty again afterwards.
pub fn key(
    secret: &[u8],
    salt: &[u8; KEY_BYTES],
    memory: &mut Memory,
) -> Option<Zeroizing<[u8; KEY_BYTES]>> {
    if memory.len() != BLOCKS {
        return None;
    }
    let memory = Wiped(memory);
    let params = Params::new(MEMORY_KIB, PASSES, LANES, Some(KEY_BYTES)).ok()?;
    let mut key = Zeroizing::new([0; KEY_BYTES]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(secret, salt, &mut key[..], &mut *memory.0)
        .ok()?;
    Some(key)
}

/// The library leaves its work in the memory. This wipes it on every way out.
struct Wiped<'a>(&'a mut Memory);
impl Drop for Wiped<'_> {
    fn drop(&mut self) {
        self.0.fill(Block::new());
        core::hint::black_box(&mut *self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// RFC 9106, section 5.3.
    #[test]
    fn the_library_gives_the_answer_of_the_standard() {
        let params = argon2::ParamsBuilder::new()
            .m_cost(32)
            .t_cost(3)
            .p_cost(4)
            .data(argon2::AssociatedData::new(&[4; 12]).unwrap())
            .build()
            .unwrap();
        let argon2 =
            Argon2::new_with_secret(&[3; 8], Algorithm::Argon2id, Version::V0x13, params).unwrap();
        let (mut out, mut memory) = ([0; 32], [Block::new(); 32]);
        argon2
            .hash_password_into_with_memory(&[1; 32], &[2; 16], &mut out, &mut memory[..])
            .unwrap();
        assert_eq!(
            hex(&out),
            "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659"
        );
    }
    /// The same numbers with the C reference library (argon2-cffi):
    /// `hash_secret_raw(b"public TEST passphrase", bytes(range(32)), 3, 65536, 1, 32, Type.ID)`.
    #[test]
    fn our_own_numbers_give_the_answer_of_the_reference_library() {
        let salt = core::array::from_fn(|index| index as u8);
        let mut memory = vec![Block::new(); BLOCKS];
        let key = key(b"public TEST passphrase", &salt, &mut memory).unwrap();
        assert_eq!(
            hex(&key[..]),
            "8c27a231e8bca5eca39bbed843d20707a5704d9a708633ed0b4c627b0c2d4d2c"
        );
        assert!(memory
            .iter()
            .all(|block| block.as_ref().iter().all(|word| *word == 0)));
    }
    #[test]
    fn another_size_of_memory_is_refused() {
        let salt = core::array::from_fn(|index| index as u8);
        for blocks in [0, 8, BLOCKS - 1, BLOCKS + 1] {
            let mut memory = vec![Block::new(); blocks];
            assert!(key(b"public TEST passphrase", &salt, &mut memory).is_none());
        }
    }
}

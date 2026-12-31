//! The two things that an RSA-2048 endorsement key needs here: RSAES-OAEP with the public key
//! (RFC 8017, 7.1.1) and the recognition of a key that can be factored. There is no operation
//! with a private key.
use nieuw_os_tpm_crb::codec::{DIGEST, EK_MODULUS};
use p384::elliptic_curve::bigint::modular::{FixedMontyForm, FixedMontyParams};
use p384::elliptic_curve::bigint::{Odd, SquareAssign, U2048};
use zeroize::{Zeroize, Zeroizing};

use crate::sha256;

const LIMBS: usize = U2048::LIMBS;

/// The label of a salt with its terminating zero byte (Part 1, B.10.3 and annex B.4).
const LABEL: &[u8] = b"SECRET\0";

/// XORs MGF1 of `seed` with SHA-256 (RFC 8017, B.2.1) into `out`.
fn mask(seed: &[u8], out: &mut [u8]) {
    for (block, counter) in out.chunks_mut(DIGEST).zip(0u32..) {
        let mask = Zeroizing::new(sha256(&[seed, &counter.to_be_bytes()]));
        for (byte, mask) in block.iter_mut().zip(&*mask) {
            *byte ^= mask;
        }
    }
}

/// OAEP with SHA-256, the nameAlg of the key, and the exponent 65537. `None` unless `modulus`
/// is odd and has 2048 bits. The time does not depend on `message` or `seed`. In `out`, because
/// the sign-in service has little stack left here.
pub fn encrypt(
    modulus: &[u8; EK_MODULUS],
    message: &[u8; DIGEST],
    seed: &[u8; DIGEST],
    out: &mut [u8; EK_MODULUS],
) -> Option<()> {
    if modulus[0] & 0x80 == 0 || modulus[EK_MODULUS - 1] & 1 == 0 {
        return None;
    }
    // 0 ‖ seed ‖ lHash ‖ zeros ‖ 1 ‖ message.
    out.fill(0);
    let (masked_seed, data) = out[1..].split_at_mut(DIGEST);
    masked_seed.copy_from_slice(seed);
    data[..DIGEST].copy_from_slice(&sha256(&[LABEL]));
    let end = data.len() - DIGEST;
    data[end - 1] = 1;
    data[end..].copy_from_slice(message);
    mask(masked_seed, data);
    mask(data, masked_seed);
    raise(&params(modulus), out);
    Some(())
}

/// The numbers for this odd modulus. Apart from [`raise`], so that the stack never holds both.
#[inline(never)]
fn params(modulus: &[u8; EK_MODULUS]) -> FixedMontyParams<LIMBS> {
    FixedMontyParams::new_vartime(Odd::new(U2048::from_be_slice(modulus)).expect("odd"))
}

/// `block` to the power 65537.
#[inline(never)]
fn raise(params: &FixedMontyParams<LIMBS>, block: &mut [u8; EK_MODULUS]) {
    let number = Zeroizing::new(U2048::from_be_slice(block));
    let mut base = FixedMontyForm::new(&number, params);
    let mut power = base;
    for _ in 0..16 {
        power.square_assign();
    }
    power *= &base;
    block.copy_from_slice(&power.retrieve().to_be_bytes()[..]);
    base.zeroize();
    power.zeroize();
}

/// Primes below 168. The faulty generator made every prime factor as a power of 65537 modulo
/// their product (Nemec et al., "The Return of Coppersmith's Attack", CCS 2017, section 2),
/// so its modulus is one too, modulo each of them.
const PRIMES: [u32; 38] = [
    3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
    101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163, 167,
];

/// Whether the key has the fingerprint of the faulty generator. A good key has it with a
/// chance below 1 in 100 million.
pub fn weak(modulus: &[u8; EK_MODULUS]) -> bool {
    PRIMES.iter().all(|&prime| {
        let rest = modulus
            .iter()
            .fold(0, |rest, byte| (rest << 8 | u32::from(*byte)) % prime);
        let mut power = 1;
        (0..prime).any(|_| {
            power = power * 65537 % prime;
            power == rest
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A modulus, the ciphertext of 32 bytes 0x42 with a seed of 32 bytes 0x42, and a modulus
    /// with the structure of the faulty generator. Made with Python; OpenSSL decrypted the
    /// ciphertext with this label. The keys are public TEST values.
    fn vectors() -> [[u8; EK_MODULUS]; 3] {
        let mut lines = include_str!("../tests/rsa.txt").lines();
        std::array::from_fn(|_| {
            let line = lines.next().unwrap();
            std::array::from_fn(|i| u8::from_str_radix(&line[2 * i..2 * i + 2], 16).unwrap())
        })
    }

    #[test]
    fn the_ciphertext_is_the_one_that_openssl_opens() {
        let [modulus, sealed, _] = vectors();
        let encrypt = |modulus: &_, message: &_, seed: &_| {
            let mut out = [0; EK_MODULUS];
            encrypt(modulus, message, seed, &mut out).map(|()| out)
        };
        assert_eq!(encrypt(&modulus, &[0x42; 32], &[0x42; 32]), Some(sealed));
        assert_ne!(encrypt(&modulus, &[0x42; 32], &[0x43; 32]), Some(sealed));
        let (mut even, mut short) = (modulus, modulus);
        even[255] &= 0xfe;
        short[0] &= 0x7f;
        for bad in [even, short, [0; 256]] {
            assert_eq!(encrypt(&bad, &[0x42; 32], &[0x42; 32]), None);
        }
    }

    #[test]
    fn a_key_of_the_faulty_generator_is_recognised() {
        let [good, other, faulty] = vectors();
        assert!(weak(&faulty));
        assert!(!weak(&good) && !weak(&other));
    }
}

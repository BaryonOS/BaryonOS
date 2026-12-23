//! Recovery key `RK` (ADR item 5): 128 random bits plus a 32-bit check value
//! for typing errors only, shown as 32 Crockford base32 symbols in 8 groups
//! of 4. The check value is no secret and no verifier: `RK` itself has 128
//! bits of entropy.

use super::sha256;
use crate::Drbg;
use zeroize::{Zeroize, Zeroizing};

pub const RK_BYTES: usize = 16;
pub const SYMBOLS: usize = 32;
pub const GROUPS: usize = 8;
const GROUP: usize = SYMBOLS / GROUPS;
/// 8 groups of 4 symbols joined by 7 `-`.
pub const TEXT_BYTES: usize = SYMBOLS + GROUPS - 1;
const CODED: usize = RK_BYTES + 4;
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECK: &[u8] = b"baryon-rk-check-v1";
const BAD: u8 = 0xFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RkError {
    /// A character outside Crockford base32 (including `U`).
    Symbol,
    /// Not exactly 32 symbols.
    Length,
    /// Well formed, but the check value does not match: a typing error.
    Check,
}

pub struct RecoveryKey([u8; RK_BYTES]);

impl RecoveryKey {
    pub fn generate(drbg: &mut Drbg) -> Self {
        // Fill the wiped struct directly: no plain copy of the key on the stack.
        let mut rk = Self([0u8; RK_BYTES]);
        drbg.fill(&mut rk.0);
        rk
    }

    pub fn from_bytes(bytes: [u8; RK_BYTES]) -> Self {
        Self(bytes)
    }

    pub(crate) fn bytes(&self) -> &[u8; RK_BYTES] {
        &self.0
    }

    /// Erases it in place, before the end of its owner.
    pub fn wipe(&mut self) {
        self.0.zeroize();
    }

    /// `XXXX-XXXX-…` for the trusted display surface only.
    pub fn encode(&self) -> Zeroizing<[u8; TEXT_BYTES]> {
        let mut coded = Zeroizing::new([0u8; CODED]);
        self.coded(&mut coded);
        let mut text = Zeroizing::new([b'-'; TEXT_BYTES]);
        let mut acc = 0u32;
        let mut bits = 0;
        let mut symbol = 0;
        for &byte in coded.iter() {
            acc = (acc << 8) | u32::from(byte);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                text[symbol + symbol / GROUP] = ALPHABET[((acc >> bits) & 31) as usize];
                acc &= (1 << bits) - 1;
                symbol += 1;
            }
        }
        text
    }

    /// Accepts any case, ignores `-` and spaces, reads `O` as 0 and `I`/`L`
    /// as 1, and refuses `U` and every other character.
    pub fn decode(text: &[u8]) -> Result<Self, RkError> {
        let (values, count) = symbols(text);
        if values[..count].contains(&BAD) {
            return Err(RkError::Symbol);
        }
        if count != SYMBOLS {
            return Err(RkError::Length);
        }
        let mut coded = Zeroizing::new([0u8; CODED]);
        let mut acc = 0u32;
        let mut bits = 0;
        let mut byte = 0;
        for &value in values.iter().take(SYMBOLS) {
            acc = (acc << 5) | u32::from(value);
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                coded[byte] = (acc >> bits) as u8;
                acc &= (1 << bits) - 1;
                byte += 1;
            }
        }
        let mut rk = Self([0u8; RK_BYTES]);
        rk.0.copy_from_slice(&coded[..RK_BYTES]);
        let mut check = Zeroizing::new([0u8; CODED]);
        rk.coded(&mut check);
        if check[RK_BYTES..] != coded[RK_BYTES..] {
            return Err(RkError::Check);
        }
        Ok(rk)
    }

    /// The re-entry check of the installer: `None` when `typed` is this key,
    /// otherwise the first group (1..=8) that differs, is incomplete or holds
    /// an invalid character. Local display only; never sent or logged.
    pub fn first_mismatch(&self, typed: &[u8]) -> Option<usize> {
        let shown = self.encode();
        let (want, _) = symbols(&shown[..]);
        let (got, count) = symbols(typed);
        for group in 0..GROUPS {
            let range = group * GROUP..(group + 1) * GROUP;
            if count < range.end || got[range.clone()] != want[range] {
                return Some(group + 1);
            }
        }
        (count != SYMBOLS).then_some(GROUPS)
    }

    /// Writes into the caller's wiped buffer, so no unwiped copy of the key is
    /// returned by value (Graphify r4876026252 on #1085).
    fn coded(&self, out: &mut [u8; CODED]) {
        out[..RK_BYTES].copy_from_slice(&self.0);
        out[RK_BYTES..].copy_from_slice(&sha256(&[CHECK, &self.0])[..4]);
    }
}

impl Drop for RecoveryKey {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// Up to 33 symbol values (`BAD` for an invalid character) and the number of
/// symbols seen, capped at 33 so that "too long" stays visible.
fn symbols(text: &[u8]) -> (Zeroizing<[u8; SYMBOLS + 1]>, usize) {
    let mut values = Zeroizing::new([0u8; SYMBOLS + 1]);
    let mut count = 0;
    for &c in text {
        if c == b'-' || c == b' ' {
            continue;
        }
        if count == SYMBOLS + 1 {
            break;
        }
        values[count] = value(c.to_ascii_uppercase());
        count += 1;
    }
    (values, count)
}

fn value(c: u8) -> u8 {
    match c {
        b'O' => 0,
        b'I' | b'L' => 1,
        _ => ALPHABET
            .iter()
            .position(|&a| a == c)
            .map_or(BAD, |v| v as u8),
    }
}

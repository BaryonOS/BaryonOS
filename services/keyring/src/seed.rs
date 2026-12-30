//! One seed from every source that the kernel requires (ADR-ENTROPY-SOURCES-20261230).
//!
//! The shares stand one after the other, each with a fixed length, in the input of the
//! HKDF-SHA-256 step of [`Drbg`]. A share that is known or chosen by someone else then
//! takes nothing away from the other one.
use crate::{Drbg, EntropySource, Health, HealthFailure, KEY_BYTES, SECOND_ENTROPY};
use zeroize::Zeroizing;

/// Puts the share of the second source at the start of `out`. The length is 0 where a seed
/// needs none.
pub(crate) fn second(
    source: &mut impl EntropySource,
    out: &mut [u8],
) -> Result<usize, HealthFailure> {
    let mut share = Zeroizing::new([0; SECOND_ENTROPY]);
    if !source
        .second(&mut share)
        .map_err(|_| HealthFailure::SecondSource)?
    {
        return Ok(0);
    }
    // Too few bytes for the proportion test, so the halves are compared as well.
    let halves = share.split_at(SECOND_ENTROPY / 2);
    if Health::new().feed(&share[..]).is_err() || halves.0 == halves.1 {
        return Err(HealthFailure::SecondRepetition);
    }
    out[..SECOND_ENTROPY].copy_from_slice(&share[..]);
    Ok(SECOND_ENTROPY)
}

/// Makes the generator of a service that keeps no pool of its own, or mixes a new seed
/// into it. On a failure the generator stays as it was, and there is none if there was none.
pub fn seed(source: &mut impl EntropySource, drbg: &mut Option<Drbg>) -> Result<(), HealthFailure> {
    let mut raw = Zeroizing::new([0; KEY_BYTES + SECOND_ENTROPY]);
    let (first, last) = raw.split_at_mut(KEY_BYTES);
    source.read(first).map_err(|_| HealthFailure::Source)?;
    Health::new().feed(first)?;
    let used = KEY_BYTES + second(source, last)?;
    match drbg {
        Some(drbg) => drbg.reseed(&raw[..used]),
        empty => *empty = Some(Drbg::from_entropy(&raw[..used])),
    }
    Ok(())
}

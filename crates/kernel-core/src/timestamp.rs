//! K5 compositor timestamp: whole milliseconds from invariant-TSC readings.
//! The kernel latches the clock unavailable on any `None` and never falls
//! back to the 10 ms IRQ0 tick.

/// Plausible calibrated TSC rates, 100 MHz to 10 GHz, in ticks per ms.
pub const MIN_PER_MS: u64 = 100_000;
pub const MAX_PER_MS: u64 = 10_000_000;

pub fn plausible(per_ms: u64) -> bool {
    (MIN_PER_MS..=MAX_PER_MS).contains(&per_ms)
}

/// Whole milliseconds from `epoch` to `now`. `None` when the rate is
/// implausible or the TSC went backwards (below the previous read `last`,
/// or below `epoch`).
pub fn millis(epoch: u64, last: u64, now: u64, per_ms: u64) -> Option<u64> {
    if !plausible(per_ms) || now < last || now < epoch {
        return None;
    }
    Some((now - epoch) / per_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u64 = 3_000_000;

    #[test]
    fn whole_milliseconds_since_epoch() {
        assert_eq!(millis(1_000, 1_000, 1_000, RATE), Some(0));
        assert_eq!(millis(1_000, 1_000, 1_000 + RATE - 1, RATE), Some(0));
        assert_eq!(millis(1_000, 1_000, 1_000 + RATE, RATE), Some(1));
        assert_eq!(millis(0, 5, 7 * RATE + 5, RATE), Some(7));
    }

    #[test]
    fn backwards_tsc_is_refused() {
        assert_eq!(millis(1_000, 2_000, 1_999, RATE), None);
        assert_eq!(millis(1_000, 0, 999, RATE), None);
    }

    #[test]
    fn implausible_rates_are_refused() {
        for rate in [0, 1, MIN_PER_MS - 1, MAX_PER_MS + 1, u64::MAX] {
            assert_eq!(millis(0, 0, u64::MAX, rate), None, "{rate}");
        }
        assert!(plausible(MIN_PER_MS) && plausible(MAX_PER_MS));
    }

    #[test]
    fn full_range_does_not_overflow() {
        assert_eq!(
            millis(0, 0, u64::MAX, MIN_PER_MS),
            Some(u64::MAX / MIN_PER_MS)
        );
        assert_eq!(millis(u64::MAX, u64::MAX, u64::MAX, RATE), Some(0));
    }
}

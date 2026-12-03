//! FR-R02 broker baseline verdict (docs/implementation/NET-BROKER-BASELINE-MARKER.md).
//! The decision only: the kernel samples, prints and stops.

/// Broker counts at one sample point. `handles` is `None` when the engine
/// record was unreadable; `sockets` is the service's untrusted report word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub handles: Option<u64>,
    pub sockets: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// No BASE, no AFTER (the service was gone) or an unreadable count.
    Missing,
    /// AFTER was taken after the service started shutdown (word 528 != 0).
    LateAfter,
    Leak,
}

impl Verdict {
    pub const fn marker(self) -> &'static [u8] {
        match self {
            Self::Pass => b"NETSVC:BASELINE:PASS\n",
            Self::Missing => b"NETSVC:FAIL:BASELINE_MISSING\n",
            Self::LateAfter => b"NETSVC:FAIL:BASELINE_LATE_AFTER\n",
            Self::Leak => b"NETSVC:FAIL:BASELINE_LEAK\n",
        }
    }
}

/// Verdict at the designated step-(4) client's exit, in R's order (#749):
/// a missing sample, then a late sample, then strict equality of both counts.
pub fn verdict(base: Option<Counts>, after: Option<Counts>, shutdown: u64) -> Verdict {
    let (Some(base), Some(after)) = (base, after) else {
        return Verdict::Missing;
    };
    let (Some(base_handles), Some(after_handles)) = (base.handles, after.handles) else {
        return Verdict::Missing;
    };
    if shutdown != 0 {
        Verdict::LateAfter
    } else if after_handles == base_handles && after.sockets == base.sockets {
        Verdict::Pass
    } else {
        Verdict::Leak
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: Counts = Counts {
        handles: Some(9),
        sockets: 0,
    };

    #[test]
    fn equal_counts_pass_and_any_difference_leaks() {
        assert_eq!(verdict(Some(BASE), Some(BASE), 0), Verdict::Pass);
        for after in [
            Counts {
                handles: Some(10),
                sockets: 0,
            },
            Counts {
                handles: Some(8),
                sockets: 0,
            },
            Counts {
                handles: Some(9),
                sockets: 1,
            },
        ] {
            assert_eq!(verdict(Some(BASE), Some(after), 0), Verdict::Leak);
        }
    }

    #[test]
    fn a_missing_or_unreadable_sample_never_passes() {
        let unreadable = Counts {
            handles: None,
            sockets: 0,
        };
        assert_eq!(verdict(None, Some(BASE), 0), Verdict::Missing);
        assert_eq!(verdict(Some(BASE), None, 0), Verdict::Missing);
        // Two unreadable records must not compare equal.
        assert_eq!(
            verdict(Some(unreadable), Some(unreadable), 0),
            Verdict::Missing
        );
        assert_eq!(verdict(Some(BASE), Some(unreadable), 0), Verdict::Missing);
    }

    #[test]
    fn a_sample_after_shutdown_started_fails_even_when_equal() {
        assert_eq!(verdict(Some(BASE), Some(BASE), 1), Verdict::LateAfter);
        // Missing takes precedence over late.
        assert_eq!(verdict(Some(BASE), None, 1), Verdict::Missing);
    }
}

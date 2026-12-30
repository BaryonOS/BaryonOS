//! Which sources of random bytes count, and when their bytes are refused
//! (ADR-ENTROPY-SOURCES-20261230). The kernel hands every source on by itself:
//! it mixes and stores nothing. A holder tests and combines them.

/// Bits of the answer to "which sources must a seed have".
pub const PLATFORM: u64 = 1 << Source::Platform as u64;
pub const PROCESSOR: u64 = 1 << Source::Processor as u64;
pub const TPM: u64 = 1 << Source::Tpm as u64;

/// Most bytes of one request to the TPM.
pub const TPM_MAX: usize = 64;
/// Tries for one word of the processor, with a pause after each failure.
pub const TRIES: u32 = 128;
/// Commands for one request to the TPM, which may answer with fewer bytes than asked.
pub const ROUNDS: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Source {
    /// virtio-rng, which only a hypervisor offers.
    Platform = 0,
    /// RDSEED.
    Processor = 1,
    /// `TPM2_GetRandom`.
    Tpm = 2,
}

impl Source {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Platform),
            1 => Some(Self::Processor),
            2 => Some(Self::Tpm),
            _ => None,
        }
    }
}

/// The sources that a seed must have, all of them. A device that calls itself virtio-rng
/// counts only under a hypervisor: on a computer anyone can plug one in.
pub const fn required(hypervisor: bool, platform: bool) -> u64 {
    if hypervisor && platform {
        PLATFORM
    } else {
        PROCESSOR | TPM
    }
}

/// Whether a request for `source` may be served where `required` is the set. The others are
/// refused also when they work, so no holder can make a seed of its own choice.
pub const fn allowed(required: u64, source: Source) -> bool {
    required & (1 << source as u64) != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No answer within the bound. A later request may succeed.
    Exhausted,
    /// The source repeats itself or gives a constant. It is not asked again.
    Stuck,
}

/// Fills `out` from `read`, which gives one 64-bit word or none yet. After a fault `out`
/// holds only zeros. A right source is refused once in 2^62 words.
pub fn processor(mut read: impl FnMut() -> Option<u64>, out: &mut [u8]) -> Result<(), Fault> {
    let mut last = 0;
    for at in (0..out.len()).step_by(8) {
        let word = (0..TRIES).find_map(|_| read()).ok_or(Fault::Exhausted);
        let word = word.and_then(|word| match word {
            0 | u64::MAX => Err(Fault::Stuck),
            word if word == last => Err(Fault::Stuck),
            word => Ok(word),
        });
        match word {
            Ok(word) => {
                let part = &mut out[at..];
                let length = part.len().min(8);
                part[..length].copy_from_slice(&word.to_le_bytes()[..length]);
                last = word;
            }
            Err(fault) => {
                out.fill(0);
                return Err(fault);
            }
        }
    }
    Ok(())
}

/// The answers of the TPM to one request.
pub struct Gather {
    bytes: [u8; TPM_MAX],
    wanted: usize,
    filled: usize,
    rounds: u8,
}

impl Gather {
    pub fn new(wanted: usize) -> Option<Self> {
        (1..=TPM_MAX).contains(&wanted).then_some(Self {
            bytes: [0; TPM_MAX],
            wanted,
            filled: 0,
            rounds: ROUNDS,
        })
    }

    /// The bytes still to ask for, at most `most` in one command.
    pub fn ask(&self, most: usize) -> usize {
        (self.wanted - self.filled).min(most)
    }

    /// Takes one answer. `true`: complete.
    pub fn answer(&mut self, bytes: &[u8]) -> Result<bool, Fault> {
        self.rounds = self.rounds.checked_sub(1).ok_or(Fault::Exhausted)?;
        let end = self.filled + bytes.len();
        if end > self.wanted {
            return Err(Fault::Stuck);
        }
        self.bytes[self.filled..end].copy_from_slice(bytes);
        self.filled = end;
        if end < self.wanted {
            return if self.rounds == 0 {
                Err(Fault::Exhausted)
            } else {
                Ok(false)
            };
        }
        let whole = &self.bytes[..end];
        let half = end / 2;
        if whole.iter().all(|byte| *byte == whole[0])
            || (end >= 16 && whole[..half] == whole[half..2 * half])
        {
            // A refused answer cannot be read, whatever the caller does with the error.
            self.wipe();
            return Err(Fault::Stuck);
        }
        Ok(true)
    }

    /// The bytes of a complete request.
    pub fn bytes(&self) -> Option<&[u8]> {
        (self.filled == self.wanted).then_some(&self.bytes[..self.filled])
    }

    /// Erases the bytes where they are. There is no complete request afterwards.
    pub fn wipe(&mut self) {
        self.bytes.fill(0);
        core::hint::black_box(&self.bytes);
        self.filled = 0;
    }
}

impl Drop for Gather {
    fn drop(&mut self) {
        self.wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(seed: u64) -> impl FnMut() -> Option<u64> {
        let mut word = seed;
        move || {
            word = word
                .wrapping_mul(0x5851_f42d_4c95_7f2d)
                .wrapping_add(0x1405_7b7e_f767_814f);
            Some(word)
        }
    }

    #[test]
    fn only_a_hypervisor_makes_the_platform_device_count_and_one_source_is_never_enough() {
        assert_eq!(required(true, true), PLATFORM);
        for (hypervisor, platform) in [(false, true), (false, false), (true, false)] {
            assert_eq!(required(hypervisor, platform), PROCESSOR | TPM);
        }
        assert_eq!([PLATFORM, PROCESSOR, TPM], [1, 2, 4]);
        for source in [Source::Platform, Source::Processor, Source::Tpm] {
            let device = matches!(source, Source::Platform);
            assert_eq!(allowed(PLATFORM, source), device);
            assert_eq!(allowed(PROCESSOR | TPM, source), !device);
        }
        for raw in 0..3 {
            assert_eq!(Source::from_raw(raw).map(|source| source as u64), Some(raw));
        }
        assert_eq!(Source::from_raw(3), None);
        assert_eq!(Source::from_raw(u64::MAX), None);
    }

    #[test]
    fn a_processor_that_fails_at_any_word_leaves_nothing_behind() {
        for length in [1, 7, 8, 9, 64, 256] {
            let mut good = [0xa5; 256];
            assert_eq!(processor(words(1), &mut good[..length]), Ok(()));
            assert!(good[length..].iter().all(|byte| *byte == 0xa5));
            for at in 0..usize::div_ceil(length, 8) {
                for (bad, fault) in [
                    (None, Fault::Exhausted),
                    (Some(0), Fault::Stuck),
                    (Some(u64::MAX), Fault::Stuck),
                ] {
                    let (mut next, mut count) = (words(1), 0);
                    let mut out = [0xa5; 256];
                    let result = processor(
                        || {
                            count += 1;
                            if count > at {
                                bad
                            } else {
                                next()
                            }
                        },
                        &mut out[..length],
                    );
                    assert_eq!(result, Err(fault));
                    assert!(out[..length].iter().all(|byte| *byte == 0));
                }
            }
        }
    }

    #[test]
    fn a_busy_processor_gets_a_bounded_number_of_tries() {
        for (busy, result) in [(TRIES - 1, Ok(())), (TRIES, Err(Fault::Exhausted))] {
            let mut calls = 0;
            let mut out = [0; 8];
            let read = || {
                calls += 1;
                (calls > busy).then_some(7)
            };
            assert_eq!(processor(read, &mut out), result);
            assert_eq!(calls, TRIES);
        }
    }

    #[test]
    fn a_processor_that_repeats_a_word_is_stuck() {
        assert_eq!(processor(|| Some(7), &mut [0; 8]), Ok(()));
        assert_eq!(processor(|| Some(7), &mut [0; 16]), Err(Fault::Stuck));
    }

    #[test]
    fn short_answers_of_the_tpm_are_gathered_and_only_a_whole_request_is_given() {
        assert!(Gather::new(0).is_none() && Gather::new(TPM_MAX + 1).is_none());
        let data: [u8; 64] = core::array::from_fn(|at| at as u8);
        let mut gather = Gather::new(64).unwrap();
        let mut at = 0;
        for part in [32, 0, 1, 20, 11] {
            assert_eq!(gather.ask(32), (64 - at).min(32));
            assert_eq!(gather.bytes(), None);
            assert_eq!(gather.answer(&data[at..at + part]), Ok(at + part == 64));
            at += part;
        }
        assert_eq!(gather.bytes(), Some(&data[..]));
    }

    #[test]
    fn a_tpm_that_stops_halfway_repeats_itself_or_gives_too_much_is_refused() {
        let mut stops = Gather::new(64).unwrap();
        assert_eq!(stops.answer(&[1; 32]), Ok(false));
        for _ in 2..ROUNDS {
            assert_eq!(stops.answer(&[]), Ok(false));
        }
        assert_eq!(stops.answer(&[]), Err(Fault::Exhausted));
        assert_eq!(stops.answer(&[2; 32]), Err(Fault::Exhausted));
        assert_eq!(stops.bytes(), None);

        let half: [u8; 32] = core::array::from_fn(|at| at as u8);
        let mut repeats = Gather::new(64).unwrap();
        assert_eq!(repeats.answer(&half), Ok(false));
        assert_eq!(repeats.answer(&half), Err(Fault::Stuck));
        assert_eq!((repeats.bytes(), repeats.bytes), (None, [0; 64]));
        // An odd length has a last byte that belongs to neither half.
        let odd: [u8; 17] = core::array::from_fn(|at| at as u8 % 8);
        assert_eq!(Gather::new(17).unwrap().answer(&odd), Err(Fault::Stuck));
        assert_eq!(Gather::new(32).unwrap().answer(&[0; 32]), Err(Fault::Stuck));
        assert_eq!(Gather::new(8).unwrap().answer(&[1; 9]), Err(Fault::Stuck));
    }
}

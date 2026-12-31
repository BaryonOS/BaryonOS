//! Ending a trial installation (issue #2398). Only the medium of a trial does this, for its own
//! registration, on the one TPM that the image names, after the person there confirmed it.
//!
//! Everything is looked at first. Anything unclear is a refusal before the first removal.

use crate::{
    enroll::EK_NAME_LEN,
    registration::{Registered, TokenHash, Variable},
};

/// The update indices of the TPM, then its account counters.
pub const UPDATE: usize = 4;
pub const ACCOUNTS: usize = 8;

/// The token of a trial that is being ended. The disk no longer starts, and the medium goes on.
/// No hash of a request is this value.
pub const ENDING: TokenHash = [0; 32];

/// One index of the closed list. `Foreign`: another public area than ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Absent,
    Ours,
    Foreign,
}

/// What the loader read. `proven`: the name that the TPM proved, never one that it only stated.
/// `other`: an index of ours that a trial never makes. `floor`: the firmware variable.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub registered: Variable<Registered>,
    pub proven: Option<[u8; EK_NAME_LEN]>,
    pub update: [Slot; UPDATE],
    pub accounts: [Slot; ACCOUNTS],
    pub other: bool,
    pub floor: Variable<u64>,
}

/// Why nothing is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// No finished registration of a trial. Records in the TPM alone say not whose they are.
    NoTrial,
    /// The TPM proved no name, or another one than the image or the registration has.
    OtherComputer,
    /// An index that is not of a trial, or not as a trial makes it.
    OtherRecords,
    /// The version floor is not the one of this trial.
    Floor,
}

/// May the trial be ended here? `bound`: the name in the image. Part of the indices may be gone:
/// a power cut left the registration, which goes last, and the person is asked again.
pub fn allowed(bound: &[u8; EK_NAME_LEN], found: &Found) -> Result<(), Keep> {
    let Variable::Is(record) = found.registered else {
        return Err(Keep::NoTrial);
    };
    if found.proven != Some(*bound) || record.ek_name != *bound {
        return Err(Keep::OtherComputer);
    }
    if found.other
        || found
            .update
            .iter()
            .chain(&found.accounts)
            .any(|s| *s == Slot::Foreign)
    {
        return Err(Keep::OtherRecords);
    }
    match found.floor {
        Variable::Absent => Ok(()),
        Variable::Is(floor) if floor == record.minimum => Ok(()),
        _ => Err(Keep::Floor),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: [u8; EK_NAME_LEN] = [7; EK_NAME_LEN];
    const OTHER: [u8; EK_NAME_LEN] = [8; EK_NAME_LEN];

    fn trial() -> Found {
        Found {
            registered: Variable::Is(Registered {
                token: [1; 32],
                minimum: 3,
                ek_name: NAME,
            }),
            proven: Some(NAME),
            update: [Slot::Ours; UPDATE],
            accounts: [Slot::Absent; ACCOUNTS],
            other: false,
            floor: Variable::Is(3),
        }
    }

    #[test]
    fn a_trial_ends_on_its_own_computer_also_after_a_power_cut() {
        assert_eq!(allowed(&NAME, &trial()), Ok(()));
        let mut cut = trial();
        cut.update = [Slot::Absent, Slot::Ours, Slot::Absent, Slot::Ours];
        assert_eq!(allowed(&NAME, &cut), Ok(()));
        cut.update = [Slot::Absent; UPDATE];
        cut.floor = Variable::Absent;
        assert_eq!(allowed(&NAME, &cut), Ok(()));
    }

    #[test]
    fn records_without_a_trial_registration_stay() {
        for registered in [Variable::Absent, Variable::Bad] {
            assert_eq!(
                allowed(
                    &NAME,
                    &Found {
                        registered,
                        ..trial()
                    }
                ),
                Err(Keep::NoTrial)
            );
        }
    }

    #[test]
    fn the_image_the_tpm_and_the_record_must_name_the_same_computer() {
        assert_eq!(allowed(&OTHER, &trial()), Err(Keep::OtherComputer));
        for proven in [None, Some(OTHER)] {
            assert_eq!(
                allowed(&NAME, &Found { proven, ..trial() }),
                Err(Keep::OtherComputer)
            );
        }
        let record = Registered {
            token: [1; 32],
            minimum: 3,
            ek_name: OTHER,
        };
        let found = Found {
            registered: Variable::Is(record),
            ..trial()
        };
        assert_eq!(allowed(&NAME, &found), Err(Keep::OtherComputer));
        // The image and the record agree, and the TPM is another one.
        assert_eq!(allowed(&OTHER, &found), Err(Keep::OtherComputer));
    }

    #[test]
    fn one_unknown_record_keeps_everything() {
        for at in 0..UPDATE {
            let mut found = trial();
            found.update[at] = Slot::Foreign;
            assert_eq!(allowed(&NAME, &found), Err(Keep::OtherRecords));
        }
        for at in 0..ACCOUNTS {
            let mut found = trial();
            found.accounts[at] = Slot::Foreign;
            assert_eq!(allowed(&NAME, &found), Err(Keep::OtherRecords));
        }
        assert_eq!(
            allowed(
                &NAME,
                &Found {
                    other: true,
                    ..trial()
                }
            ),
            Err(Keep::OtherRecords)
        );
    }

    #[test]
    fn a_floor_of_something_else_keeps_everything() {
        for floor in [Variable::Is(2), Variable::Is(4), Variable::Bad] {
            assert_eq!(
                allowed(&NAME, &Found { floor, ..trial() }),
                Err(Keep::Floor)
            );
        }
    }
}

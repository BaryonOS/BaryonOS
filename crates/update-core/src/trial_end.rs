//! Ending a trial installation (issue #2398). Only the medium of a trial does this, for its own
//! registration, on the one TPM that the image names, after the person there confirmed it.
//!
//! Everything is looked at first. Anything unclear is a refusal before the first removal.

use crate::{
    enroll::EK_NAME_LEN,
    registration::{Pending, Registered, TokenHash, Variable},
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

/// What the loader read. `proven`: the name that the TPM proved, never one that it only stated; only
/// for a key without any record is it the name of the key that the TPM keeps.
/// `other`: an index of ours that a trial never makes. `floor`: the firmware variable. `owner`: the
/// TPM has an owner password, so nothing can be removed with the empty one.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub pending: Variable<Pending>,
    pub registered: Variable<Registered>,
    pub proven: Option<[u8; EK_NAME_LEN]>,
    pub update: [Slot; UPDATE],
    pub accounts: [Slot; ACCOUNTS],
    pub other: bool,
    pub floor: Variable<u64>,
    pub owner: bool,
    /// The TPM keeps the RSA key with the name of the image at our own place.
    pub key: bool,
    /// The firmware switched the owner hierarchy off for this start. Every index is then hidden,
    /// so `Absent` says nothing.
    pub hidden: bool,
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
    /// The end would begin and could never be completed.
    OwnerPassword,
    Hidden,
}

/// May the trial be ended here? `bound`: the name in the image. Part of the indices may be gone:
/// a power cut left the registration, which goes last, and the person is asked again. A trial
/// whose disk never started has only `pending`, and then nothing else may exist. An installer that
/// stopped before `pending` can leave `key` alone: it is its own record, and only it goes.
pub fn allowed(bound: &[u8; EK_NAME_LEN], found: &Found) -> Result<(), Keep> {
    let minimum = match (found.registered, found.pending) {
        (Variable::Is(record), Variable::Is(_) | Variable::Absent) => {
            if record.ek_name != *bound {
                return Err(Keep::OtherComputer);
            }
            Some(record.minimum)
        }
        (Variable::Absent, Variable::Is(_)) => None,
        (Variable::Absent, Variable::Absent) if found.key => None,
        _ => return Err(Keep::NoTrial),
    };
    if found.proven != Some(*bound) {
        return Err(Keep::OtherComputer);
    }
    if found.hidden {
        return Err(Keep::Hidden);
    }
    if found.owner && found.key {
        return Err(Keep::OwnerPassword);
    }
    if (found.registered, found.pending) == (Variable::Absent, Variable::Absent) {
        return Ok(());
    }
    let slots = || found.update.iter().chain(&found.accounts);
    let some = slots().any(|s| *s != Slot::Absent);
    if found.other || slots().any(|s| *s == Slot::Foreign) || (minimum.is_none() && some) {
        return Err(Keep::OtherRecords);
    }
    match found.floor {
        Variable::Absent => {}
        Variable::Is(floor) if Some(floor) == minimum => {}
        _ => return Err(Keep::Floor),
    }
    if found.owner && some {
        return Err(Keep::OwnerPassword);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: [u8; EK_NAME_LEN] = [7; EK_NAME_LEN];
    const OTHER: [u8; EK_NAME_LEN] = [8; EK_NAME_LEN];

    fn trial() -> Found {
        Found {
            pending: Variable::Absent,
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
            owner: false,
            key: false,
            hidden: false,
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

    #[test]
    fn an_owner_password_stops_the_end_before_it_begins() {
        let mut found = trial();
        found.owner = true;
        assert_eq!(allowed(&NAME, &found), Err(Keep::OwnerPassword));
        found.update = [Slot::Absent; UPDATE];
        assert_eq!(allowed(&NAME, &found), Ok(()));
        found.key = true;
        assert_eq!(allowed(&NAME, &found), Err(Keep::OwnerPassword));
    }

    #[test]
    fn a_key_that_an_installer_left_can_go_whatever_else_is_there() {
        let left = Found {
            registered: Variable::Absent,
            floor: Variable::Bad,
            other: true,
            key: true,
            ..trial()
        };
        assert_eq!(allowed(&NAME, &left), Ok(()));
        for (found, keep) in [
            (Found { key: false, ..left }, Keep::NoTrial),
            (
                Found {
                    proven: None,
                    ..left
                },
                Keep::OtherComputer,
            ),
            (
                Found {
                    owner: true,
                    ..left
                },
                Keep::OwnerPassword,
            ),
            (
                Found {
                    hidden: true,
                    ..left
                },
                Keep::Hidden,
            ),
            (
                Found {
                    registered: Variable::Bad,
                    ..left
                },
                Keep::NoTrial,
            ),
            (
                Found {
                    pending: Variable::Bad,
                    ..left
                },
                Keep::NoTrial,
            ),
        ] {
            assert_eq!(allowed(&NAME, &found), Err(keep));
        }
    }

    #[test]
    fn hidden_indices_stop_the_end_also_when_none_is_seen() {
        let mut found = trial();
        found.hidden = true;
        for slot in [Slot::Ours, Slot::Absent] {
            found.update = [slot; UPDATE];
            assert_eq!(allowed(&NAME, &found), Err(Keep::Hidden));
        }
    }

    #[test]
    fn a_trial_that_never_started_ends_only_without_other_records() {
        let pending = Variable::Is(Pending {
            token: [1; 32],
            minimum: 3,
            unfinished: false,
        });
        let never = Found {
            pending,
            registered: Variable::Absent,
            update: [Slot::Absent; UPDATE],
            floor: Variable::Absent,
            ..trial()
        };
        assert_eq!(allowed(&NAME, &never), Ok(()));
        assert_eq!(allowed(&OTHER, &never), Err(Keep::OtherComputer));
        let mut found = never;
        found.update[0] = Slot::Ours;
        assert_eq!(allowed(&NAME, &found), Err(Keep::OtherRecords));
        found = never;
        found.floor = Variable::Is(3);
        assert_eq!(allowed(&NAME, &found), Err(Keep::Floor));
        for (pending, registered) in [
            (Variable::Absent, Variable::Absent),
            (Variable::Bad, Variable::Absent),
            (pending, Variable::Bad),
            (Variable::Bad, trial().registered),
        ] {
            let found = Found {
                pending,
                registered,
                ..never
            };
            assert_eq!(allowed(&NAME, &found), Err(Keep::NoTrial));
        }
        // Its first start was cut after the registration.
        let found = Found { pending, ..trial() };
        assert_eq!(allowed(&NAME, &found), Ok(()));
    }
}

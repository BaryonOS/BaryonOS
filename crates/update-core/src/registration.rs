//! The first registration of a computer and its TPM
//! (ADR-B03-PRODUCT-TPM-20261217, amendment of 23 December 2026): the two
//! firmware variables, what the loader of an installation medium may do, and the
//! one registration at the first start of the new disk.
//! Both variables are NV and boot services only, like the version floor.
use crate::enroll::EK_NAME_LEN;
use crate::trial::{FloorRecord, TrialRecord, RECORD_LEN};

/// A trial (issue #2398) has records of its own, so neither loader takes those of the other.
const TRIAL: bool = cfg!(feature = "trial-installation");

/// `SHA-256(token)`; the token itself is never in a variable.
pub type TokenHash = [u8; 32];

/// `PENDING`: a medium was started here and may have installed a system.
/// Together with a [`Registered`] of the same token it means that the
/// registration is unfinished and that no system has run yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub token: TokenHash,
    /// The version that the medium installs, and the only one that is registered.
    pub minimum: u64,
    /// The TPM may hold the indices of an unfinished registration.
    pub unfinished: bool,
}

/// `REGISTERED`: the computer has its one registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registered {
    pub token: TokenHash,
    pub minimum: u64,
    /// Name of the endorsement key (`nameAlg ‖ digest`): of P-384 with SHA-384 or
    /// SHA-256, or of RSA-2048. Behind a SHA-256 come 1 for P-384 or 0, and 15 zeros.
    pub ek_name: [u8; EK_NAME_LEN],
}

impl Pending {
    pub const LEN: usize = 56;
    /// A trial has its own type, so each kind of loader reads the other one as `Variable::Bad`.
    const MAGIC: [u8; 8] = if TRIAL { *b"BOSPNT01" } else { *b"BOSPND01" };

    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0; Self::LEN];
        b[..8].copy_from_slice(&Self::MAGIC);
        b[8..40].copy_from_slice(&self.token);
        b[40..48].copy_from_slice(&self.minimum.to_le_bytes());
        b[48] = self.unfinished.into();
        b
    }

    /// `None` unless these are exactly the bytes of a record.
    pub fn decode(b: &[u8; Self::LEN]) -> Option<Self> {
        let record = Self {
            token: b[8..40].try_into().unwrap(),
            minimum: u64::from_le_bytes(b[40..48].try_into().unwrap()),
            unfinished: b[48] == 1,
        };
        (record.minimum != 0 && record.encode() == *b).then_some(record)
    }
}

impl Registered {
    pub const LEN: usize = 104;
    /// `BOSREG01` held the Name of a P-256 key. It is no record any more, so it is
    /// `Variable::Bad` and never an absent registration.
    const MAGIC: [u8; 8] = if TRIAL { *b"BOSRGT01" } else { *b"BOSREG02" };
    /// The record of an RSA-2048 key, which a release from before that key refuses.
    const MAGIC_RSA: [u8; 8] = if TRIAL { *b"BOSRGT02" } else { *b"BOSREG03" };
    /// The record of a P-384 key with SHA-256.
    const MAGIC_SHA256: [u8; 8] = if TRIAL { *b"BOSRGT03" } else { *b"BOSREG04" };

    /// The record for this kind of key, `None` for anything else.
    fn magic(name: &[u8; EK_NAME_LEN]) -> Option<[u8; 8]> {
        match name {
            [0, 0x0c, ..] => Some(Self::MAGIC),
            [0, 0x0b, rest @ ..] if rest[33..] == [0; 15] => match rest[32] {
                0 => Some(Self::MAGIC_RSA),
                1 => Some(Self::MAGIC_SHA256),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0; Self::LEN];
        // Without a kind it is no record.
        b[..8].copy_from_slice(&Self::magic(&self.ek_name).unwrap_or_default());
        b[8..40].copy_from_slice(&self.token);
        b[40..48].copy_from_slice(&self.minimum.to_le_bytes());
        b[48..98].copy_from_slice(&self.ek_name);
        b
    }

    /// `None` unless these are exactly the bytes of a record.
    pub fn decode(b: &[u8; Self::LEN]) -> Option<Self> {
        let record = Self {
            token: b[8..40].try_into().unwrap(),
            minimum: u64::from_le_bytes(b[40..48].try_into().unwrap()),
            ek_name: b[48..98].try_into().unwrap(),
        };
        let kind = Self::magic(&record.ek_name).is_some();
        (kind && record.minimum != 0 && record.encode() == *b).then_some(record)
    }
}

/// A firmware variable. `Bad`: it cannot be read, or has other attributes,
/// another size or other content than a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variable<T> {
    Absent,
    Is(T),
    Bad,
}

/// One update index of the TPM. `Foreign`: it has another public area than ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Index {
    Absent,
    Unwritten,
    Written([u8; RECORD_LEN]),
    Foreign,
}

/// Our indices in the TPM. `other`: any further index of ours, so one of an
/// account or of the TEST owner secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indices {
    pub trial: Index,
    pub confirm: Index,
    pub floor: Index,
    /// Its value says nothing: a TPM chooses where a counter starts.
    pub generation: Index,
    pub other: bool,
}

/// What the update indices say, if a valid [`Pending`] exists. Without one a
/// finished registration that never had an update looks the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    None,
    /// Only what an unfinished registration can have left; the floor, if written.
    Unfinished(Option<u64>),
    Records,
}

impl Indices {
    pub fn content(&self) -> Content {
        let all = [self.trial, self.confirm, self.floor, self.generation];
        if self.other || all.contains(&Index::Foreign) {
            return Content::Records;
        }
        if all == [Index::Absent; 4] {
            return Content::None;
        }
        let trial = match self.trial {
            Index::Written(b) => b == TrialRecord::provisioned().encode(),
            _ => true,
        };
        let floor = match self.floor {
            Index::Written(b) => match FloorRecord::decode(&b) {
                Some(record) if record == first_floor(record.floor) => Some(record.floor),
                _ => return Content::Records,
            },
            _ => None,
        };
        if trial && !matches!(self.confirm, Index::Written(_)) {
            Content::Unfinished(floor)
        } else {
            Content::Records
        }
    }
}

/// `FLOOR` as a registration writes it.
pub const fn first_floor(version: u64) -> FloorRecord {
    FloorRecord {
        revision: 0,
        floor: version,
        last_generation: 0,
        last_digest: [0; 32],
    }
}

/// Why the installer cannot install. The numbers go to the installer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Refusal {
    NoTpm = 1,
    NoRandom = 2,
    /// The variables cannot be read or written.
    Store = 3,
    /// The computer has a finished registration.
    Registered = 4,
    /// The TPM holds records of an earlier installation.
    TpmRecords = 5,
    /// No release that can be verified on the medium.
    Release = 6,
    /// That release is below a floor of this computer.
    ReleaseOld = 7,
    /// The TPM does not accept new records: it has an owner password, its owner
    /// hierarchy is off, or it has too little space. 8 is no valid loader record.
    TpmRefuses = 9,
    /// The TPM does not make or prove its endorsement key, as with an endorsement
    /// password. The first start needs that.
    TpmKey = 10,
    /// The TPM can make no kind of that key, or it hides that it has P-384.
    TpmOld = 11,
    /// The TPM is locked out, or [`Limits::hold`] is false for it.
    TpmLimits = 12,
    /// The TPM makes keys that can be broken, and a new version of its firmware does not.
    TpmWeak = 13,
    /// The sign-in service would have no memory in which a password becomes a key (#2401), so
    /// nobody could ever sign in.
    LittleMemory = 14,
}

/// What the TPM does with wrong attempts, which is all that limits guessing a password
/// (ADR-TRIAL-INSTALLATION-20261231 item 4). The answers are not authenticated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// `TPM_PT_MAX_AUTH_FAIL`: with 0 the TPM is always locked out.
    pub attempts: u32,
    /// `TPM_PT_LOCKOUT_INTERVAL`: seconds to forget one attempt. With 0 none counts.
    pub seconds: u32,
}
impl Limits {
    pub fn hold(self) -> bool {
        (1..=32).contains(&self.attempts) && self.seconds >= 600
    }
}

/// Everything that the loader of a medium looked at. `release`: the version of
/// the verified release on it, `installer` that of the installer that starts.
/// `uefi_floor`: 0 when there is none.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub pending: Variable<Pending>,
    pub registered: Variable<Registered>,
    pub indices: Indices,
    pub uefi_floor: u64,
    pub release: Option<u64>,
    pub installer: u64,
}

/// The only writes of an installer start: first delete `REGISTERED` when
/// `clear` says so, then replace `PENDING` in one write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    pub clear: bool,
    pub minimum: u64,
    pub unfinished: bool,
}

/// May this medium install here? A finished registration is never cleared: only
/// a `PENDING` of the same token shows that one is unfinished.
pub fn medium(found: &Found) -> Result<Start, Refusal> {
    let pending = match found.pending {
        Variable::Absent => None,
        Variable::Is(pending) => Some(pending),
        Variable::Bad => return Err(Refusal::Store),
    };
    let clear = match found.registered {
        Variable::Absent => false,
        Variable::Is(r) if pending.is_some_and(|p| p.token == r.token) => true,
        Variable::Is(_) => return Err(Refusal::Registered),
        Variable::Bad => return Err(Refusal::Store),
    };
    let (unfinished, floor) = match found.indices.content() {
        Content::None => (false, 0),
        Content::Unfinished(floor) => {
            let floor = floor.unwrap_or(0);
            // The registration that `pending` allowed writes no higher floor.
            if pending.is_none_or(|p| floor > p.minimum) {
                return Err(Refusal::TpmRecords);
            }
            (true, floor)
        }
        Content::Records => return Err(Refusal::TpmRecords),
    };
    let minimum = found.release.ok_or(Refusal::Release)?;
    // A new computer has no floor, so an old release beside a newer installer shows
    // that somebody changed the medium.
    if minimum < found.uefi_floor.max(floor).max(found.installer) {
        return Err(Refusal::ReleaseOld);
    }
    Ok(Start {
        clear,
        minimum,
        unfinished,
    })
}

/// In front of the token in the first sector of the update inbox of a new disk
/// (`install_plan::TOKEN_MAGIC`); no version of a manifest starts like this.
pub const REQUEST_MAGIC: [u8; 16] = *b"BARYON-INSTALL-1";

/// The token that the installer left, if this is such a sector.
pub fn request(sector: &[u8; 512]) -> Option<&[u8; 32]> {
    (sector[..16] == REQUEST_MAGIC && sector[48..] == [0; 464])
        .then(|| sector[16..].first_chunk().unwrap())
}

/// Why a start with a `PENDING` stops. Every one of them keeps `PENDING`. Only `Token`
/// says that this start wrote nothing: the others can also follow a write, because the
/// registration looks again before each one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stop {
    /// A variable cannot be read or is no record.
    Store = 1,
    /// This disk has no request, or the request of another start of a medium.
    Token = 2,
    /// `REGISTERED` is of another registration or another TPM.
    Registered = 3,
    /// The disk has not exactly the one release that the medium installed, or a
    /// floor is above it.
    Release = 4,
    /// The TPM holds more than this registration can have left.
    TpmRecords = 5,
    /// No TPM, one that fails, or PCR 13 is in use.
    Tpm = 6,
    /// A write did not arrive.
    Write = 7,
    /// The proven session reads something else than what was written.
    Proof = 8,
}

/// Does this start register? `None`: there is no `PENDING`, so a request on the
/// disk counts for nothing. `token`: hash of the request. `releases`: the
/// versions of the verified releases in both slots.
pub fn begin(
    pending: Variable<Pending>,
    registered: Variable<Registered>,
    token: Option<TokenHash>,
    releases: [Option<u64>; 2],
) -> Result<Option<Pending>, Stop> {
    let pending = match (pending, registered) {
        (Variable::Bad, _) | (_, Variable::Bad) => return Err(Stop::Store),
        (Variable::Absent, _) => return Ok(None),
        (Variable::Is(pending), _) => pending,
    };
    if token != Some(pending.token) {
        return Err(Stop::Token);
    }
    if releases != [Some(pending.minimum), None] {
        return Err(Stop::Release);
    }
    Ok(Some(pending))
}

/// What the registration looks at before each write.
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub registered: Variable<Registered>,
    pub uefi_floor: u64,
    pub indices: Indices,
}

/// The writes in their order. After a cut the next start goes on at the first
/// one that is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Registered(Registered),
    UefiFloor(u64),
    DefineTrial,
    DefineConfirm,
    DefineFloor,
    DefineGeneration,
    Trial,
    Floor(FloorRecord),
    Generation,
    /// Prove it all in one session, and then delete `PENDING`.
    Finish(Registered),
}

/// The next write of the registration that `pending` allows on the TPM with
/// this endorsement key.
pub fn next(pending: &Pending, ek_name: [u8; EK_NAME_LEN], found: &Progress) -> Result<Step, Stop> {
    let ours = Registered {
        token: pending.token,
        minimum: pending.minimum,
        ek_name,
    };
    let started = match found.registered {
        Variable::Absent => false,
        Variable::Is(registered) if registered == ours => true,
        Variable::Is(_) => return Err(Stop::Registered),
        Variable::Bad => return Err(Stop::Store),
    };
    let floor = match found.indices.content() {
        Content::None => None,
        // Without `REGISTERED` only the medium can say that these are left over.
        Content::Unfinished(floor) if started || pending.unfinished => floor,
        _ => return Err(Stop::TpmRecords),
    };
    if found.uefi_floor > pending.minimum || floor > Some(pending.minimum) {
        return Err(Stop::Release);
    }
    let Indices {
        trial,
        confirm,
        floor: floor_index,
        generation,
        ..
    } = found.indices;
    Ok(if !started {
        Step::Registered(ours)
    } else if found.uefi_floor != pending.minimum {
        Step::UefiFloor(pending.minimum)
    } else if trial == Index::Absent {
        Step::DefineTrial
    } else if confirm == Index::Absent {
        Step::DefineConfirm
    } else if floor_index == Index::Absent {
        Step::DefineFloor
    } else if generation == Index::Absent {
        Step::DefineGeneration
    } else if trial == Index::Unwritten {
        Step::Trial
    } else if floor != Some(pending.minimum) {
        Step::Floor(first_floor(pending.minimum))
    } else if generation == Index::Unwritten {
        Step::Generation
    } else {
        Step::Finish(ours)
    })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    const PENDING: Pending = Pending {
        token: [7; 32],
        minimum: 4,
        unfinished: true,
    };
    /// Of a P-384 key.
    const NAME: [u8; EK_NAME_LEN] = {
        let mut name = [9; EK_NAME_LEN];
        name[0] = 0;
        name[1] = 0x0c;
        name
    };
    const REGISTERED: Registered = Registered {
        token: [7; 32],
        minimum: 4,
        ek_name: NAME,
    };
    const NONE: Indices = Indices {
        trial: Index::Absent,
        confirm: Index::Absent,
        floor: Index::Absent,
        generation: Index::Absent,
        other: false,
    };
    #[test]
    fn a_tpm_must_limit_wrong_attempts() {
        for (attempts, seconds, holds) in [
            (1, 600, true),
            (32, 600, true),
            (32, u32::MAX, true),
            (0, 600, false),
            (33, 600, false),
            (32, 599, false),
            (32, 0, false),
        ] {
            assert_eq!(
                Limits { attempts, seconds }.hold(),
                holds,
                "{attempts} {seconds}"
            );
        }
    }

    /// A registration after its last write to the TPM.
    fn written() -> Indices {
        Indices {
            trial: Index::Written(TrialRecord::provisioned().encode()),
            confirm: Index::Unwritten,
            floor: Index::Written(first_floor(4).encode()),
            generation: Index::Written([1; RECORD_LEN]),
            other: false,
        }
    }
    fn blank() -> Found {
        Found {
            pending: Variable::Absent,
            registered: Variable::Absent,
            indices: NONE,
            uefi_floor: 0,
            release: Some(4),
            installer: 4,
        }
    }
    fn start(clear: bool, unfinished: bool) -> Result<Start, Refusal> {
        Ok(Start {
            clear,
            minimum: 4,
            unfinished,
        })
    }

    #[test]
    fn a_trial_and_an_ordinary_installation_refuse_each_others_records() {
        let mut pending = Pending {
            token: [1; 32],
            minimum: 3,
            unfinished: false,
        }
        .encode();
        let mut registered = Registered {
            token: [1; 32],
            minimum: 3,
            ek_name: REGISTERED.ek_name,
        }
        .encode();
        assert!(Pending::decode(&pending).is_some() && Registered::decode(&registered).is_some());
        let (p, r) = if TRIAL {
            (b"BOSPND01", b"BOSREG02")
        } else {
            (b"BOSPNT01", b"BOSRGT01")
        };
        pending[..8].copy_from_slice(p);
        registered[..8].copy_from_slice(r);
        assert!(Pending::decode(&pending).is_none() && Registered::decode(&registered).is_none());
    }

    #[test]
    fn every_changed_byte_of_a_record_is_refused_or_another_record() {
        assert_eq!(Pending::decode(&PENDING.encode()), Some(PENDING));
        assert_eq!(Registered::decode(&REGISTERED.encode()), Some(REGISTERED));
        for at in 0..Pending::LEN {
            let mut b = PENDING.encode();
            b[at] ^= 2;
            assert_ne!(Pending::decode(&b), Some(PENDING), "{at}");
            assert_eq!(Pending::decode(&b).is_some(), (8..48).contains(&at), "{at}");
        }
        for at in 0..Registered::LEN {
            let mut b = REGISTERED.encode();
            b[at] ^= 2;
            assert_ne!(Registered::decode(&b), Some(REGISTERED), "{at}");
            let known = (8..98).contains(&at) && !(48..50).contains(&at);
            assert_eq!(Registered::decode(&b).is_some(), known, "{at}");
        }
        assert_eq!(Pending::decode(&[0; Pending::LEN]), None);
        assert_eq!(Registered::decode(&[0; Registered::LEN]), None);
    }

    #[test]
    fn each_kind_of_key_has_its_own_record() {
        let [sha384, rsa2048, sha256] = if TRIAL {
            [b"BOSRGT01", b"BOSRGT02", b"BOSRGT03"]
        } else {
            [b"BOSREG02", b"BOSREG03", b"BOSREG04"]
        };
        let mut rsa = REGISTERED;
        rsa.ek_name[1] = 0x0b;
        // Something behind the 32 bytes of SHA-256.
        assert_eq!(Registered::decode(&rsa.encode()), None);
        rsa.ek_name[34..].fill(0);
        let record = rsa.encode();
        assert_eq!(Registered::decode(&record), Some(rsa));
        assert_eq!(
            (&record[..8], &REGISTERED.encode()[..8]),
            (&rsa2048[..], &sha384[..])
        );
        // The mark behind the 32 bytes says that it is a P-384 key.
        let mut curve = rsa;
        curve.ek_name[34] = 1;
        assert_eq!(curve.encode()[..8], *sha256);
        assert_eq!(Registered::decode(&curve.encode()), Some(curve));
        curve.ek_name[34] = 2;
        assert_eq!(Registered::decode(&curve.encode()), None);
        for (mut record, magic) in [
            (record, sha384),
            (record, sha256),
            (REGISTERED.encode(), rsa2048),
        ] {
            record[..8].copy_from_slice(magic);
            assert_eq!(Registered::decode(&record), None);
        }
        for at in 0..Registered::LEN {
            let mut b = record;
            b[at] ^= 2;
            let known = (8..48).contains(&at) || (50..82).contains(&at);
            assert_eq!(Registered::decode(&b).is_some(), known, "{at}");
        }
    }

    #[test]
    fn a_blank_computer_and_a_second_start_of_the_medium() {
        assert_eq!(medium(&blank()), start(false, false));
        let again = Found {
            pending: Variable::Is(PENDING),
            ..blank()
        };
        assert_eq!(medium(&again), start(false, false));
    }

    #[test]
    fn only_a_pending_of_the_same_token_makes_a_registration_unfinished() {
        for indices in [NONE, written()] {
            let found = |pending| Found {
                pending,
                registered: Variable::Is(REGISTERED),
                indices,
                ..blank()
            };
            let unfinished = indices != NONE;
            assert_eq!(
                medium(&found(Variable::Is(PENDING))),
                start(true, unfinished)
            );
            let other = Pending {
                token: [8; 32],
                ..PENDING
            };
            for pending in [Variable::Absent, Variable::Is(other)] {
                assert_eq!(medium(&found(pending)), Err(Refusal::Registered));
            }
            assert_eq!(medium(&found(Variable::Bad)), Err(Refusal::Store));
        }
    }

    #[test]
    fn our_indices_without_a_pending_stop() {
        let mut found = Found {
            indices: written(),
            ..blank()
        };
        assert_eq!(medium(&found), Err(Refusal::TpmRecords));
        // After a cut between the two writes of a medium.
        found.pending = Variable::Is(PENDING);
        assert_eq!(medium(&found), start(false, true));
        // A floor that the registration of this PENDING cannot have written.
        found.pending = Variable::Is(Pending {
            minimum: 3,
            ..PENDING
        });
        assert_eq!(medium(&found), Err(Refusal::TpmRecords));
    }

    #[test]
    fn every_cut_of_a_registration_is_unfinished_and_anything_else_is_not() {
        let full = written();
        for cut in 0..=7 {
            let mut now = NONE;
            let mut steps = 0;
            let mut step = |to: &mut Index, value| {
                steps += 1;
                if steps <= cut {
                    *to = value;
                }
            };
            step(&mut now.trial, Index::Unwritten);
            step(&mut now.confirm, Index::Unwritten);
            step(&mut now.floor, Index::Unwritten);
            step(&mut now.generation, Index::Unwritten);
            step(&mut now.trial, full.trial);
            step(&mut now.floor, full.floor);
            step(&mut now.generation, full.generation);
            let floor = (cut >= 6).then_some(4);
            let expected = if cut == 0 {
                Content::None
            } else {
                Content::Unfinished(floor)
            };
            assert_eq!(now.content(), expected, "{cut}");
        }
        let trial = TrialRecord {
            generation: 1,
            ..TrialRecord::provisioned()
        };
        let floor = FloorRecord {
            revision: 1,
            ..first_floor(4)
        };
        let spoilt: [fn(&mut Indices); 5] = [
            |i| i.other = true,
            |i| i.trial = Index::Foreign,
            |i| i.confirm = Index::Written([0; RECORD_LEN]),
            |i| i.generation = Index::Foreign,
            |i| i.floor = Index::Written([0; RECORD_LEN]),
        ];
        for spoil in spoilt {
            let mut indices = written();
            spoil(&mut indices);
            assert_eq!(indices.content(), Content::Records);
        }
        for (trial, floor) in [
            (Index::Written(trial.encode()), full.floor),
            (full.trial, Index::Written(floor.encode())),
        ] {
            let indices = Indices {
                trial,
                floor,
                ..full
            };
            assert_eq!(indices.content(), Content::Records);
        }
        // An account alone, without any update index.
        let account = Indices {
            other: true,
            ..NONE
        };
        assert_eq!(account.content(), Content::Records);
    }

    #[test]
    fn a_release_below_a_floor_or_without_a_signature_is_refused() {
        let mut found = blank();
        found.uefi_floor = 4;
        assert_eq!(medium(&found), start(false, false));
        found.uefi_floor = 5;
        assert_eq!(medium(&found), Err(Refusal::ReleaseOld));
        found = Found {
            pending: Variable::Is(PENDING),
            indices: written(),
            release: Some(3),
            ..blank()
        };
        assert_eq!(medium(&found), Err(Refusal::ReleaseOld));
        found = blank();
        found.installer = 5;
        assert_eq!(medium(&found), Err(Refusal::ReleaseOld));
        found.installer = 3;
        assert_eq!(medium(&found), start(false, false));
        found.release = None;
        assert_eq!(medium(&found), Err(Refusal::Release));
        found = blank();
        found.registered = Variable::Bad;
        assert_eq!(medium(&found), Err(Refusal::Store));
    }

    /// A computer that does what a step says, as the loader does.
    fn take(found: &mut Progress, step: Step) {
        match step {
            Step::Registered(r) => found.registered = Variable::Is(r),
            Step::UefiFloor(version) => found.uefi_floor = version,
            Step::DefineTrial => found.indices.trial = Index::Unwritten,
            Step::DefineConfirm => found.indices.confirm = Index::Unwritten,
            Step::DefineFloor => found.indices.floor = Index::Unwritten,
            Step::DefineGeneration => found.indices.generation = Index::Unwritten,
            Step::Trial => {
                found.indices.trial = Index::Written(TrialRecord::provisioned().encode())
            }
            Step::Floor(record) => found.indices.floor = Index::Written(record.encode()),
            Step::Generation => found.indices.generation = Index::Written([1; RECORD_LEN]),
            Step::Finish(_) => unreachable!(),
        }
    }
    const NEW: Progress = Progress {
        registered: Variable::Absent,
        uefi_floor: 0,
        indices: NONE,
    };
    /// Every state from here to the end, the first one included.
    fn states(pending: &Pending, mut found: Progress) -> std::vec::Vec<Progress> {
        let mut all = std::vec![found];
        loop {
            match next(pending, NAME, &found).unwrap() {
                Step::Finish(ours) => {
                    assert_eq!(ours, REGISTERED);
                    return all;
                }
                step => take(&mut found, step),
            }
            all.push(found);
            assert!(all.len() < 12);
        }
    }

    #[test]
    fn a_registration_goes_on_after_a_cut_at_every_write() {
        let marks = [false, true].map(|unfinished| Pending {
            unfinished,
            ..PENDING
        });
        for pending in marks {
            let all = states(&pending, NEW);
            assert_eq!(all.len(), 10);
            assert_eq!(all[9].indices, written());
            assert_eq!(all[9].uefi_floor, 4);
            for (done, cut) in all.iter().enumerate() {
                assert_eq!(states(&pending, *cut).len(), 10 - done);
                // Another TPM, or another registration, at any moment.
                let other = next(&pending, [8; EK_NAME_LEN], cut);
                assert_eq!(other.is_err(), done > 0, "{done}");
                // A medium that starts now makes the same end possible again.
                let again = medium(&Found {
                    pending: Variable::Is(pending),
                    registered: cut.registered,
                    indices: cut.indices,
                    uefi_floor: cut.uefi_floor,
                    release: Some(4),
                    installer: 4,
                })
                .unwrap();
                assert_eq!(again.clear, done > 0);
                let pending = Pending {
                    unfinished: again.unfinished,
                    ..PENDING
                };
                let rest = Progress {
                    registered: Variable::Absent,
                    ..*cut
                };
                assert_eq!(states(&pending, rest).last().unwrap().indices, written());
            }
        }
    }

    #[test]
    fn a_newer_medium_raises_what_an_older_one_left_and_never_lowers() {
        let left = Progress {
            registered: Variable::Absent,
            uefi_floor: 3,
            indices: Indices {
                floor: Index::Written(first_floor(3).encode()),
                ..written()
            },
        };
        let end = *states(&PENDING, left).last().unwrap();
        assert_eq!((end.uefi_floor, end.indices), (4, written()));
        for (uefi_floor, floor) in [(5, 4), (4, 5)] {
            let mut found = left;
            found.uefi_floor = uefi_floor;
            found.indices.floor = Index::Written(first_floor(floor).encode());
            assert_eq!(next(&PENDING, NAME, &found), Err(Stop::Release));
        }
    }

    #[test]
    fn records_in_the_tpm_need_the_mark_or_the_same_registration() {
        let unmarked = Pending {
            unfinished: false,
            ..PENDING
        };
        let mut found = Progress {
            indices: written(),
            ..NEW
        };
        assert_eq!(next(&unmarked, NAME, &found), Err(Stop::TpmRecords));
        assert!(next(&PENDING, NAME, &found).is_ok());
        found.registered = Variable::Is(REGISTERED);
        assert!(next(&unmarked, NAME, &found).is_ok());
        let foreign: [fn(&mut Indices); 5] = [
            |i| i.other = true,
            |i| i.generation = Index::Foreign,
            |i| i.confirm = Index::Written([0; RECORD_LEN]),
            |i| i.trial = Index::Written([1; RECORD_LEN]),
            |i| i.floor = Index::Written([1; RECORD_LEN]),
        ];
        for change in foreign {
            let mut found = found;
            change(&mut found.indices);
            assert_eq!(next(&PENDING, NAME, &found), Err(Stop::TpmRecords));
        }
        for registered in [
            Registered {
                token: [8; 32],
                ..REGISTERED
            },
            Registered {
                minimum: 3,
                ..REGISTERED
            },
        ] {
            found.registered = Variable::Is(registered);
            assert_eq!(next(&PENDING, NAME, &found), Err(Stop::Registered));
        }
        found.registered = Variable::Bad;
        assert_eq!(next(&PENDING, NAME, &found), Err(Stop::Store));
    }

    #[test]
    fn only_a_pending_with_the_token_of_this_disk_starts_a_registration() {
        let (is, known) = (Variable::Is(PENDING), Variable::Is(REGISTERED));
        let (token, one) = (Some([7; 32]), [Some(4), None]);
        assert_eq!(begin(is, Variable::Absent, token, one), Ok(Some(PENDING)));
        assert_eq!(begin(is, known, token, one), Ok(Some(PENDING)));
        // Without `PENDING` a request counts for nothing, whatever else is there.
        for registered in [Variable::Absent, known] {
            for token in [None, token] {
                assert_eq!(begin(Variable::Absent, registered, token, one), Ok(None));
            }
            for token in [None, Some([8; 32])] {
                assert_eq!(begin(is, registered, token, one), Err(Stop::Token));
            }
            for releases in [
                [None, None],
                [Some(3), None],
                [Some(5), None],
                [Some(4), Some(4)],
                [None, Some(4)],
            ] {
                let refused = begin(is, registered, token, releases);
                assert_eq!(refused, Err(Stop::Release));
            }
            assert_eq!(
                begin(Variable::Bad, registered, token, one),
                Err(Stop::Store)
            );
        }
        for pending in [Variable::Absent, is] {
            assert_eq!(begin(pending, Variable::Bad, token, one), Err(Stop::Store));
        }
    }

    #[test]
    fn a_request_is_exactly_its_sector() {
        let mut sector = [0; 512];
        assert_eq!(request(&sector), None);
        sector[..16].copy_from_slice(&REQUEST_MAGIC);
        sector[16..48].fill(7);
        assert_eq!(request(&sector), Some(&[7; 32]));
        for at in [0, 15, 48, 511] {
            let mut other = sector;
            other[at] ^= 1;
            assert_eq!(request(&other), None, "{at}");
        }
    }
}

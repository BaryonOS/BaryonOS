//! The proof that a recovery key opened an account on a TPM without a registration, and what a
//! loader does with it (ADR-TPM-RECOVERY-PROOF-20270101). A kernel writes the proof
//! once a loader hands over a checked PCR 7, which none does; no loader reads it yet. Nothing here touches a variable or a TPM.
use crate::enroll::EK_NAME_LEN;
use crate::policy::u64_at;
use crate::product_policy::{Rank, Record};
use crate::registration::{first_floor, Index, Indices, Pending, Registered, Variable};
use crate::sha256;
use crate::trial::{
    confirmed, install_target, pick, FloorRecord, SlotView, TrialRecord, TrialState, MAX_ATTEMPTS,
    TRIAL_DIGEST_LEN,
};
use crate::trial_tpm::{
    NvSpec, ATTR_UPDATE_ORDINARY, NV_FLOOR, NV_PUBLIC_MAX, P_RECOVERY, TPMA_NV_WRITTEN,
    TPM_ALG_SHA256, TPM_CC_NV_WRITE, TPM_CC_POLICY_COMMAND_CODE, TPM_CC_POLICY_PCR,
};

pub const HANDLE: u32 = 0x0100_B307;
pub const MAGIC: [u8; 8] = *b"BOSRPF01";
pub const LEN: usize = 160;
/// Numbers for the epoch index of an account.
pub const EPOCHS: usize = 8;
/// `nameAlg ‖ SHA-256` of a public area.
pub type Name = [u8; 34];

/// The index of the proof while PCR 7 has this value: only a recovery start writes it.
pub fn index(pcr7: &[u8; 32]) -> NvSpec {
    let mut pcrs = [0; 64];
    pcrs[..32].copy_from_slice(pcr7);
    pcrs[32..].copy_from_slice(&P_RECOVERY);
    // The policy before, the command, {one bank, SHA-256, three bytes: PCR 7 and 13}, the values.
    let mut pcr = [0; 78];
    pcr[32..36].copy_from_slice(&TPM_CC_POLICY_PCR.to_be_bytes());
    pcr[36..46].copy_from_slice(&[0, 0, 0, 1, 0x00, 0x0b, 3, 0x80, 0x20, 0x00]);
    pcr[46..].copy_from_slice(&sha256(&pcrs));
    let mut code = [0; 40];
    code[..32].copy_from_slice(&sha256(&pcr));
    code[32..36].copy_from_slice(&TPM_CC_POLICY_COMMAND_CODE.to_be_bytes());
    code[36..].copy_from_slice(&TPM_CC_NV_WRITE.to_be_bytes());
    NvSpec {
        handle: HANDLE,
        attributes: ATTR_UPDATE_ORDINARY,
        auth_policy: Some(sha256(&code)),
        size: LEN as u16,
    }
}

/// The policy record, which [`FloorRecord`] is the other half of. ADR-KEPT-DISK-FORMAT-20261231
/// gives it everything of that index but the handle.
pub const POLICY_RECORD: NvSpec = NvSpec {
    handle: 0x0100_B306,
    ..NV_FLOOR
};

/// The Name that the TPM must prove for [`index`] after its one write.
pub fn name(pcr7: &[u8; 32]) -> Name {
    written(index(pcr7))
}

/// The Name of an index after its first write.
pub fn written(mut spec: NvSpec) -> Name {
    spec.attributes |= TPMA_NV_WRITTEN;
    let (public, len): ([u8; NV_PUBLIC_MAX], usize) = spec.encode_public();
    let mut name = [0; 34];
    name[..2].copy_from_slice(&TPM_ALG_SHA256.to_be_bytes());
    name[2..].copy_from_slice(&sha256(&public[..len]));
    name
}

/// Everything in it comes from the kernel of the recovery start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proof {
    pub ek_name: [u8; EK_NAME_LEN],
    /// Of the recovery image that ran.
    pub version: u64,
    /// In force during that start.
    pub policy: Record,
    /// The account: the number below [`EPOCHS`] of its index, and the Name of it.
    pub epoch: u8,
    pub epoch_name: Name,
}

impl Proof {
    pub fn encode(&self) -> [u8; LEN] {
        let mut b = [0; LEN];
        b[..8].copy_from_slice(&MAGIC);
        b[8..58].copy_from_slice(&self.ek_name);
        b[58] = self.epoch;
        b[64..72].copy_from_slice(&self.version.to_le_bytes());
        b[72..80].copy_from_slice(&self.policy.rank.root_number.to_le_bytes());
        b[80..88].copy_from_slice(&self.policy.rank.version.to_le_bytes());
        b[88..120].copy_from_slice(&self.policy.digest);
        b[120..154].copy_from_slice(&self.epoch_name);
        b
    }

    /// `None` unless these are exactly the bytes of a proof.
    pub fn decode(b: &[u8; LEN]) -> Option<Self> {
        let proof = Self {
            ek_name: b[8..58].try_into().unwrap(),
            version: u64_at(b, 64),
            policy: Record {
                rank: Rank {
                    root_number: u64_at(b, 72),
                    version: u64_at(b, 80),
                },
                digest: b[88..120].try_into().unwrap(),
            },
            epoch: b[58],
            epoch_name: b[120..154].try_into().unwrap(),
        };
        let sound = proof.version != 0
            && usize::from(proof.epoch) < EPOCHS
            && Record::decode(&proof.policy.encode()).is_some();
        (sound && proof.encode() == *b).then_some(proof)
    }
}

/// What the loader read at [`HANDLE`], in one proven session with PCR 7.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Absent,
    /// Never written, or its Name is not [`name`] for the PCR 7 of now.
    Foreign,
    Written([u8; LEN]),
}

/// Everything that the loader looks at before each write, each answer of the TPM from a proven
/// session: after an error it asks nothing here. An installation that a medium left for this
/// disk goes first.
#[derive(Clone, Copy, Debug)]
pub struct Found<'a> {
    pub proof: Seen,
    /// PCR 7 of now passed the check of ADR-O2-RECOVERY-20261210.
    pub pcr7: bool,
    /// Of the TPM, which proved that it has this key.
    pub ek_name: [u8; EK_NAME_LEN],
    pub pending: Variable<Pending>,
    pub registered: Variable<Registered>,
    /// 0 when there is none.
    pub uefi_floor: u64,
    /// A variable that is no record counts as missing.
    pub policy_variable: Option<Record>,
    /// `other`: an index of ours that is not an epoch index, the policy record or the proof.
    pub indices: Indices,
    /// The value of the counter, when it was written.
    pub generation: Option<u64>,
    pub policy: Index,
    /// The Name of each epoch index that exists.
    pub epochs: [Option<Name>; EPOCHS],
    /// The policies that verify and are not below the lowest one of this loader.
    pub policies: &'a [Record],
    /// The releases that verify under [`policy`].
    pub slots: [Option<SlotView>; 2],
    /// The recovery images that verify under it, and the one in their inbox.
    pub recovery: [Option<SlotView>; 2],
    pub recovery_inbox: Option<SlotView>,
    pub health_list: u16,
    /// The lowest version that this loader starts.
    pub minimum: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Trial,
    Confirm,
    Floor,
    Generation,
    Policy,
}

/// One write, in this order. The next look shows whether it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The recovery image of the inbox goes to this slot. Without one nothing could start.
    RecoveryImage(u8),
    /// First of the records, so that no later write can complete a registration.
    RemoveRegistered,
    /// Of a medium that was once started here. It would stop every later start.
    RemovePending,
    /// The variables before the TPM, so that a cut loses no value.
    PolicyVariable(Record),
    UefiFloor(u64),
    /// Every index that [`Found::indices`] calls `other`.
    RemoveOthers,
    Remove(Place),
    Define(Place),
    Generation,
    Trial(TrialRecord),
    Policy(Record),
    /// The last one in the TPM: until it is there, no other account may be.
    Floor(FloorRecord),
    /// Makes the registration complete.
    Registered(Registered),
    RemoveProof,
}

/// The most writes that one start can need. After more of them the TPM or the firmware does not
/// keep what it gets, and the start stops.
pub const STEPS: usize = 22;

/// Why nothing is written. A recovery image may start, and the person can begin again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Pcr7,
    /// Of another TPM, another PCR 7, never written, or no proof at all.
    Proof,
    /// Another account is still in the TPM, or the one of the proof is not.
    Account,
    /// The policy that counts is not here, or two different ones claim its place.
    Policy,
    /// No release that could start. It needs this version, or a later one that was not refused.
    Release(u64),
    /// No recovery image of this version or a later one.
    RecoveryImage(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// There is no proof.
    Ordinary,
    /// No image starts before this is done and [`next`] was asked again.
    Do(Step),
    Recovery(Reason),
}

/// The policy under which this registration happens: the highest that is left or in the proof.
/// The loader checks the releases under it before it asks [`next`].
pub fn policy(found: &Found) -> Result<Record, Reason> {
    let Seen::Written(bytes) = found.proof else {
        return Err(Reason::Proof);
    };
    let proof = Proof::decode(&bytes).ok_or(Reason::Proof)?;
    let left = [
        Some(proof.policy),
        found.policy_variable,
        record(found.policy),
    ];
    let left = || left.iter().flatten();
    let highest = *left().max_by_key(|r| r.rank).ok_or(Reason::Proof)?;
    if left().any(|r| r.rank == highest.rank && *r != highest) {
        return Err(Reason::Policy);
    }
    if found.policies.contains(&highest) {
        Ok(highest)
    } else {
        Err(Reason::Policy)
    }
}

fn record(index: Index) -> Option<Record> {
    match index {
        Index::Written(bytes) => Record::decode(&bytes),
        _ => None,
    }
}

/// The records in the TPM that are valid. One that is damaged counts as missing.
struct Left {
    floor: Option<FloorRecord>,
    trial: Option<TrialRecord>,
    /// Its system confirmed itself.
    confirmed: bool,
}

impl Left {
    /// The highest refused version. A trial that used all its attempts is refused too: the
    /// loader would write that only at the next ordinary start.
    fn refused(&self) -> u64 {
        self.trial.map_or(0, |t| {
            let failed =
                t.state == TrialState::Pending && t.attempts >= MAX_ATTEMPTS && !self.confirmed;
            t.max_rejected.max(if failed { t.version } else { 0 })
        })
    }
}

fn left(found: &Found) -> Left {
    // The same rules as in `trial::step`.
    let past = |generation| found.generation.is_none_or(|now| generation <= now);
    let written = |index| match index {
        Index::Written(bytes) => Some(bytes),
        _ => None,
    };
    let trial = written(found.indices.trial)
        .and_then(|b| TrialRecord::decode(&b))
        .filter(|t| past(t.generation) && (t.state != TrialState::Pending || t.attempts != 0));
    let confirm = written(found.indices.confirm);
    Left {
        floor: written(found.indices.floor)
            .and_then(|b| FloorRecord::decode(&b))
            .filter(|f| f.floor != 0 && f.revision != u64::MAX && past(f.last_generation)),
        trial,
        confirmed: trial.is_some_and(|t| confirmed(&t, confirm, &found.slots, found.health_list)),
    }
}

/// `REGISTERED` names this TPM, no medium left it unfinished, and every record that it needs is
/// there, valid and not behind.
fn complete(found: &Found, left: &Left) -> bool {
    let i = &found.indices;
    let (Some(floor), Some(trial)) = (left.floor, left.trial) else {
        return false;
    };
    // A raise of the floor that was cut: the next ordinary start ends it.
    let raising = left.confirmed && trial.version == found.uefi_floor;
    matches!(found.registered, Variable::Is(r) if r.ek_name == found.ek_name)
        && found.uefi_floor != 0
        && (found.uefi_floor <= floor.floor || raising)
        && !matches!(i.confirm, Index::Absent | Index::Foreign)
        && matches!(i.generation, Index::Written(_))
        && found.pending == Variable::Absent
        && record(found.policy).is_some()
}

/// The next write, or why there is none.
pub fn next(found: &Found) -> Next {
    if found.proof == Seen::Absent {
        return Next::Ordinary;
    }
    let left = left(found);
    if complete(found, &left) {
        // Also the end of this registration. Whatever the proof says, it has no use here.
        return Next::Do(Step::RemoveProof);
    }
    match registration(found, &left) {
        Ok(step) => Next::Do(step),
        Err(reason) => Next::Recovery(reason),
    }
}

fn registration(found: &Found, left: &Left) -> Result<Step, Reason> {
    let Seen::Written(bytes) = found.proof else {
        return Err(Reason::Proof);
    };
    let proof = Proof::decode(&bytes).ok_or(Reason::Proof)?;
    if proof.ek_name != found.ek_name {
        return Err(Reason::Proof);
    }
    if !found.pcr7 {
        return Err(Reason::Pcr7);
    }
    let policy_record = record(found.policy);
    // FLOOR and the policy record. Who removes one of them could otherwise get a lower floor or
    // an older policy while the account of the owner still opens.
    let base = left.floor.is_some() && policy_record.is_some();
    if found.epochs[usize::from(proof.epoch)] != Some(proof.epoch_name)
        || (!base && found.epochs.iter().flatten().count() != 1)
    {
        return Err(Reason::Account);
    }
    let policy = policy(found)?;
    let kept = found.uefi_floor.max(left.floor.map_or(0, |f| f.floor));
    let refused = left.refused();
    // Without the base a false low variable must not help.
    let ran = if base { 0 } else { proof.version };
    let mut floor = kept.max(ran).max(found.minimum);
    // The firmware says that a version worked only when the TPM cannot.
    let worked = left.floor.map_or(found.uefi_floor, |f| f.floor);
    if floor > worked && floor <= refused {
        // As the floor this version would start again.
        floor = (found.slots.iter().flatten())
            .map(|s| s.version)
            .filter(|version| *version > refused)
            .min()
            .or(refused.checked_add(1))
            .ok_or(Reason::Release(refused))?;
    }
    // As `trial::step` chooses: at the floor only the release that the TPM remembers.
    let known = left
        .floor
        .filter(|f| base && f.floor == floor && f.last_generation != 0)
        .map(|f| f.last_digest);
    let at_floor =
        |s: &SlotView| s.version == floor && known.is_none_or(|digest| digest == s.digest);
    let releases = || found.slots.iter().flatten();
    let first = if releases().any(at_floor) {
        floor
    } else {
        // Only as a trial: the highest one, and never without a recovery image of its version.
        // An open trial that stays refuses everything up to its version, except itself.
        let open = (left.trial).filter(|t| base && t.state == TrialState::Pending);
        let above = |s: &SlotView| s.version > floor.max(refused);
        pick(&found.slots, above, 0, false, true)
            .map(|(_, s)| s)
            .filter(|_| found.generation != Some(u64::MAX))
            .filter(|s| {
                open.is_none_or(|t| {
                    s.version > t.version
                        || (s.version == t.version && s.digest[..TRIAL_DIGEST_LEN] == t.digest)
                })
            })
            .map(|s| s.version)
            .ok_or(Reason::Release(floor))?
    };
    let enough = |s: &SlotView| s.version >= first;
    if !found.recovery.iter().flatten().any(enough) {
        // Not over the image that runs until the floor is raised.
        let uefi_floor = (found.uefi_floor != 0).then_some(found.uefi_floor);
        return (found.recovery_inbox.filter(enough))
            .and_then(|s| install_target(&found.recovery, uefi_floor, found.minimum, s.version))
            .map(Step::RecoveryImage)
            .ok_or(Reason::RecoveryImage(first));
    }

    // Here it is not complete, so a registration that is there is an old or a wrong one.
    if found.registered != Variable::Absent {
        return Ok(Step::RemoveRegistered);
    }
    if found.pending != Variable::Absent {
        return Ok(Step::RemovePending);
    }
    if found.policy_variable != Some(policy) {
        return Ok(Step::PolicyVariable(policy));
    }
    if found.uefi_floor != floor {
        return Ok(Step::UefiFloor(floor));
    }
    let i = &found.indices;
    // With the base every valid index stays. Without it each index goes, or gets exactly
    // the content that a new one gets; the highest refused version is all that is kept, and a
    // counter has no content. So a start after a cut needs no memory of what it did.
    let new = TrialRecord {
        max_rejected: refused,
        ..TrialRecord::provisioned()
    };
    let trial_stays = if base {
        left.trial.is_some()
    } else {
        left.trial == Some(new)
    };
    let old_confirm = !base && matches!(i.confirm, Index::Written(_));
    let places = [
        (Place::Trial, i.trial),
        (Place::Confirm, i.confirm),
        (Place::Floor, i.floor),
        (Place::Generation, i.generation),
        (Place::Policy, found.policy),
    ];
    let first = |index| {
        places
            .iter()
            .find(|(_, is)| *is == index)
            .map(|(at, _)| *at)
    };
    Ok(if left.trial.is_some() && !trial_stays {
        // Before the confirmation goes: without that the version would count as refused.
        Step::Trial(new)
    } else if !base && left.floor.is_some() {
        // Before the policy record comes back: the base stays broken until the last write.
        Step::Remove(Place::Floor)
    } else if !base && i.other {
        Step::RemoveOthers
    } else if let Some(place) = first(Index::Foreign) {
        Step::Remove(place)
    } else if old_confirm {
        Step::Remove(Place::Confirm)
    } else if let Some(place) = first(Index::Absent) {
        Step::Define(place)
    } else if i.generation == Index::Unwritten {
        Step::Generation
    } else if !trial_stays {
        Step::Trial(new)
    } else if policy_record != Some(policy) {
        Step::Policy(policy)
    } else if left.floor.is_none_or(|f| f.floor != floor) {
        Step::Floor(FloorRecord {
            // The highest number is not valid.
            revision: left.floor.map_or(0, |f| (f.revision + 1).min(u64::MAX - 1)),
            ..first_floor(floor)
        })
    } else {
        Step::Registered(Registered {
            // No medium has a token with this hash, so none ends this registration.
            token: [0; 32],
            minimum: floor,
            ek_name: found.ek_name,
        })
    })
}

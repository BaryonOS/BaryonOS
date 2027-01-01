//! REL-05 trial-boot decision model (B03-REL05 step S1, ADR-B03-REL05-TPM-20261125).
//!
//! Pure model of the loader's per-boot decision in
//! `docs/implementation/B03-REL05-TRIAL-BOOT-TPM.md` section 7: the three
//! 64-byte TPM records (`TRIAL`, `CONFIRM`, `FLOOR`) and [`step`], which maps
//! one boot's observations to the ordered persistent writes, the markers and
//! the handover. No TPM, UEFI or disk I/O happens here and nothing calls it
//! yet (the loader integration is step S6; `signed-boot` keeps ADR-049).
//!
//! Executor contract (S6): perform `Plan::writes` in order, each followed by
//! the read-back of section 7.2/7.3; `IncrementGen` must read back `expect`.
//! Any failed write or read-back stops the plan. A failed `UefiFloor` write
//! halts ([`Plan::uefi_write_failed`]); any other failure re-reads the state
//! and calls [`step`] again with the TPM classified as [`Tpm::Fault`]. Then extend PCR 13
//! with `Handover::extend`; if that fails call [`Plan::extend_failed`].
//!
//! [`step`] is the TEST mode (REL-05 halt profile). [`product_step`] is the
//! product mode of ADR-B03-PRODUCT-TPM-20261217 item 2: a Verified TPM runs
//! [`step`] unchanged; every other class writes nothing and boots the floor
//! slot or a restricted recovery image ([`select_recovery`]), or halts.
use core::fmt;

use crate::{sha256, Manifest, Reject};

pub const RECORD_LEN: usize = 64;
pub const TRIAL_MAGIC: [u8; 8] = *b"BOSTRL01";
pub const CONFIRM_MAGIC: [u8; 8] = *b"NOSCNF01";
pub const FLOOR_MAGIC: [u8; 8] = *b"BOSFLR01";
pub const LREC_MAGIC: [u8; 8] = *b"BOSLRC01";
/// `LREC` keeps the first 16 bytes of `SHA-256(HAUTH)` (section 6.2).
pub const LREC_BINDING_LEN: usize = 16;
pub const CONFIRM_FORMAT: u8 = 1;
/// "PASS", the only verdict that confirms.
pub const VERDICT_PASS: u32 = 0x5041_5353;
/// `HEALTH-LIST-1` (section 9.1).
pub const HEALTH_LIST_1: u16 = 1;
/// O3: trial boots per candidate.
pub const MAX_ATTEMPTS: u8 = 3;
/// `TRIAL` keeps a 24-byte digest prefix (U10); `CONFIRM` the full digest.
pub const TRIAL_DIGEST_LEN: usize = 24;

fn u16_at(b: &[u8; RECORD_LEN], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}
fn u32_at(b: &[u8; RECORD_LEN], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8; RECORD_LEN], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrialState {
    Idle = 0,
    Pending = 1,
    Rejected = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrialReason {
    None = 0,
    Exhausted = 1,
    Abandoned = 2,
}

/// `TRIAL` (section 6.2): loader-only, written only while PCR 13 is zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrialRecord {
    pub state: TrialState,
    pub slot: u8,
    pub attempts: u8,
    pub reason: TrialReason,
    pub health_list: u16,
    pub generation: u64,
    pub version: u64,
    /// Monotonic: no version at or below it is ever trialled again.
    pub max_rejected: u64,
    pub digest: [u8; TRIAL_DIGEST_LEN],
}

impl TrialRecord {
    /// The record the TEST provisioning tool writes (section 10.3).
    pub const fn provisioned() -> Self {
        Self {
            state: TrialState::Idle,
            slot: 0,
            attempts: 0,
            reason: TrialReason::None,
            health_list: 0,
            generation: 0,
            version: 0,
            max_rejected: 0,
            digest: [0; TRIAL_DIGEST_LEN],
        }
    }

    pub fn encode(&self) -> [u8; RECORD_LEN] {
        let mut b = [0u8; RECORD_LEN];
        b[..8].copy_from_slice(&TRIAL_MAGIC);
        b[8] = self.state as u8;
        b[9] = self.slot;
        b[10] = self.attempts;
        b[11] = self.reason as u8;
        b[12..14].copy_from_slice(&self.health_list.to_le_bytes());
        b[16..24].copy_from_slice(&self.generation.to_le_bytes());
        b[24..32].copy_from_slice(&self.version.to_le_bytes());
        b[32..40].copy_from_slice(&self.max_rejected.to_le_bytes());
        b[40..].copy_from_slice(&self.digest);
        b
    }

    /// Strict decode; any deviation is `None` (anchor loss for the caller).
    pub fn decode(b: &[u8; RECORD_LEN]) -> Option<Self> {
        let state = match b[8] {
            0 => TrialState::Idle,
            1 => TrialState::Pending,
            2 => TrialState::Rejected,
            _ => return None,
        };
        let reason = match b[11] {
            0 => TrialReason::None,
            1 => TrialReason::Exhausted,
            2 => TrialReason::Abandoned,
            _ => return None,
        };
        if b[..8] != TRIAL_MAGIC || b[9] > 1 || b[10] > MAX_ATTEMPTS || b[14..16] != [0, 0] {
            return None;
        }
        Some(Self {
            state,
            slot: b[9],
            attempts: b[10],
            reason,
            health_list: u16_at(b, 12),
            generation: u64_at(b, 16),
            version: u64_at(b, 24),
            max_rejected: u64_at(b, 32),
            digest: b[40..].try_into().unwrap(),
        })
    }
}

/// `CONFIRM` (section 6.2): written by the trial kernel from the BootInfo binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConfirmRecord {
    pub slot: u8,
    pub health_list: u16,
    pub verdict: u32,
    pub generation: u64,
    pub version: u64,
    pub digest: [u8; 32],
}

impl ConfirmRecord {
    pub fn encode(&self) -> [u8; RECORD_LEN] {
        let mut b = [0u8; RECORD_LEN];
        b[..8].copy_from_slice(&CONFIRM_MAGIC);
        b[8] = CONFIRM_FORMAT;
        b[9] = self.slot;
        b[10..12].copy_from_slice(&self.health_list.to_le_bytes());
        b[12..16].copy_from_slice(&self.verdict.to_le_bytes());
        b[16..24].copy_from_slice(&self.generation.to_le_bytes());
        b[24..32].copy_from_slice(&self.version.to_le_bytes());
        b[32..].copy_from_slice(&self.digest);
        b
    }

    pub fn decode(b: &[u8; RECORD_LEN]) -> Option<Self> {
        if b[..8] != CONFIRM_MAGIC || b[8] != CONFIRM_FORMAT || b[9] > 1 {
            return None;
        }
        Some(Self {
            slot: b[9],
            health_list: u16_at(b, 10),
            verdict: u32_at(b, 12),
            generation: u64_at(b, 16),
            version: u64_at(b, 24),
            digest: b[32..].try_into().unwrap(),
        })
    }
}

/// `FLOOR` (section 6.2): the authoritative floor; the UEFI variable is a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FloorRecord {
    pub revision: u64,
    pub floor: u64,
    pub last_generation: u64,
    pub last_digest: [u8; 32],
}

impl FloorRecord {
    pub fn encode(&self) -> [u8; RECORD_LEN] {
        let mut b = [0u8; RECORD_LEN];
        b[..8].copy_from_slice(&FLOOR_MAGIC);
        b[8..16].copy_from_slice(&self.revision.to_le_bytes());
        b[16..24].copy_from_slice(&self.floor.to_le_bytes());
        b[24..32].copy_from_slice(&self.last_generation.to_le_bytes());
        b[32..].copy_from_slice(&self.last_digest);
        b
    }

    pub fn decode(b: &[u8; RECORD_LEN]) -> Option<Self> {
        if b[..8] != FLOOR_MAGIC {
            return None;
        }
        Some(Self {
            revision: u64_at(b, 8),
            floor: u64_at(b, 16),
            last_generation: u64_at(b, 24),
            last_digest: b[32..].try_into().unwrap(),
        })
    }
}

/// Accepted pair of U13c: serial and SHA-256 of the signed `ENROLL` or
/// recovery record (section 10.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AcceptedPair {
    pub serial: u32,
    pub digest: [u8; 32],
}

/// `LREC` (section 6.2, U26): binds `HAUTH`; `None` is BOUND, `Some` is
/// ACCEPTED with the TPM copy of the accepted pair. The caller trusts it only
/// with the written Name (COLD-FRESHNESS-ANCHOR.md); a written record that
/// fails [`LoaderRecord::decode`] halts as corrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoaderRecord {
    pub accepted: Option<AcceptedPair>,
    pub binding: [u8; LREC_BINDING_LEN],
}

impl LoaderRecord {
    pub fn encode(&self) -> [u8; RECORD_LEN] {
        let mut b = [0u8; RECORD_LEN];
        b[..8].copy_from_slice(&LREC_MAGIC);
        if let Some(p) = self.accepted {
            b[8] = 1;
            b[12..16].copy_from_slice(&p.serial.to_le_bytes());
            b[16..48].copy_from_slice(&p.digest);
        }
        b[48..].copy_from_slice(&self.binding);
        b
    }

    /// Strict decode: magic, state 0 or 1, zero reserved bytes, and a BOUND
    /// record with zero serial and digest; anything else is `None`.
    pub fn decode(b: &[u8; RECORD_LEN]) -> Option<Self> {
        if b[..8] != LREC_MAGIC || b[9..12] != [0; 3] {
            return None;
        }
        let accepted = match b[8] {
            0 if b[12..48].iter().all(|&x| x == 0) => None,
            1 => Some(AcceptedPair {
                serial: u32_at(b, 12),
                digest: b[16..48].try_into().unwrap(),
            }),
            _ => return None,
        };
        Some(Self {
            accepted,
            binding: b[48..].try_into().unwrap(),
        })
    }
}

/// `LREC` binding of the 64 `HAUTH` bytes. The SHA-256 working state on the
/// stack then holds the secret, so the loader must wipe it with the rest of
/// its memory before the PCR 13 extend (COLD-FRESHNESS-ANCHOR.md, hygiene).
pub fn hauth_binding(hauth: &[u8; 64]) -> [u8; LREC_BINDING_LEN] {
    sha256(hauth)[..LREC_BINDING_LEN].try_into().unwrap()
}

/// What the loader read from the TPM during `INIT` (section 7.1 step 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorRead {
    /// Every `NV_ReadPublic` matched the frozen constants.
    pub public_ok: bool,
    /// `None`: `TPMA_NV_WRITTEN` clear.
    pub trial: Option<[u8; RECORD_LEN]>,
    pub confirm: Option<[u8; RECORD_LEN]>,
    pub floor: Option<[u8; RECORD_LEN]>,
    /// `None`: `GEN` unreadable.
    pub generation: Option<u64>,
    /// U13 TPM identity binding (owner decision C665, section 10.5).
    pub identity: Identity,
}

/// Result of the U13 identity check, performed before any record is trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    /// A valid enrollment record (signed under the update trust anchors) names
    /// this TPM's endorsement key, and the TPM proved possession of it.
    Verified,
    /// No enrollment record. The ESP file's existence is not protected (a
    /// deleted record looks like a never-enrolled device), so this halts like
    /// [`Identity::Mismatch`]: enrollment or recovery only.
    Unenrolled,
    /// An enrollment record exists but the proof failed or names another key:
    /// unknown, replaced or unverifiable TPM. Normal boot is blocked.
    Mismatch,
}

/// `Absent`, `Fault` and `PcrDirty` carry no verified identity, so [`step`]
/// halts on them without a write: C665 takes precedence over ADR decision 6
/// (project owner, 26 November 2026). There is no `DEGRADED` boot (section 7.9).
// No allocator in the loader; one value per boot, so the size is irrelevant.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tpm {
    /// No TCG2 protocol and no ACPI `TPM2` table: no TPM, no extend possible.
    Absent,
    /// TCG2 present and anything failed (including `GetCapability`), or an
    /// ACPI `TPM2` table without TCG2. In [`step`] no kernel runs, so no
    /// extend is needed; [`product_step`] plans a `CLOSED` extend, which the
    /// executor reports as failed when TCG2 is missing.
    Fault,
    /// `PCR_Read(13) != 0` at loader start.
    PcrDirty,
    Ready(AnchorRead),
}

/// A slot whose manifest and image verified (`verify_manifest`), pre-hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlotView {
    pub version: u64,
    /// SHA-256 over the 84 signed manifest bytes.
    pub digest: [u8; 32],
}

impl SlotView {
    pub fn of(manifest: &Manifest) -> Self {
        Self {
            version: manifest.version,
            digest: sha256(&manifest.signed_bytes()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub tpm: Tpm,
    pub uefi_floor: u64,
    /// `None`: the slot did not verify.
    pub slots: [Option<SlotView>; 2],
    /// Header `active`; used only to break a tie between equal slots.
    pub hint: u8,
}

impl AnchorRead {
    /// What a read must return once `write` has succeeded.
    pub fn apply(&mut self, write: Write) {
        match write {
            Write::UefiFloor(_) => {}
            Write::Floor(floor) => self.floor = Some(floor.encode()),
            Write::IncrementGen { expect } => self.generation = Some(expect),
            Write::Trial(trial) => self.trial = Some(trial.encode()),
        }
    }
}

/// One persistent write, in plan order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    /// `SetVariable(BaryonOsMinVersion)` (heal or F1); never lower.
    UefiFloor(u64),
    /// F2.
    Floor(FloorRecord),
    /// T1: `NV_Increment(GEN)`; `NV_Read(GEN)` must return `expect`.
    IncrementGen { expect: u64 },
    /// T2, E1, F3 or abandonment.
    Trial(TrialRecord),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Init,
    Finalize,
    Abandon,
    Exhausted,
    IdleSelect,
    TrialStart,
    HandoverTrial,
    HandoverKnownGood,
    /// Product mode: hand over to the restricted recovery image.
    HandoverRecovery,
    Halt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpmClass {
    Absent,
    Fault,
    PcrDirty,
    AnchorLost,
    AnchorBehind,
    /// Product mode only: no TPM, but an enrollment record on the ESP.
    AbsentEnrolled,
    /// Product mode only, in [`Handover::class`]: [`Identity::Unenrolled`].
    /// The marker is `BOOT:FAIL:TPM_UNENROLLED`, as in REL-05.
    Unenrolled,
    /// Product mode only, in [`Handover::class`]: [`Identity::Mismatch`].
    /// The marker is `BOOT:FAIL:TPM_IDENTITY`, as in REL-05.
    Mismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmReject {
    Malformed,
    Verdict,
    Generation,
    Binding,
    /// Valid binding, but the trial version is no longer above the floor.
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Open,
    Closed,
    /// A recovery image.
    Recovery,
}

/// BootInfo trial extension contents (section 8), copied by the kernel into `CONFIRM`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrialBinding {
    pub generation: u64,
    pub version: u64,
    pub slot: u8,
    pub attempt: u8,
    pub health_list: u16,
    pub digest: [u8; 32],
}

impl TrialBinding {
    /// The record a healthy trial kernel writes (K2).
    pub fn confirmation(&self) -> ConfirmRecord {
        ConfirmRecord {
            slot: self.slot,
            health_list: self.health_list,
            verdict: VERDICT_PASS,
            generation: self.generation,
            version: self.version,
            digest: self.digest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    KnownGood,
    Trial(TrialBinding),
    /// Product mode: `slot`, `version` and `digest` name a recovery slot and
    /// the restricted recovery environment runs.
    Recovery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handover {
    pub slot: u8,
    pub version: u64,
    pub digest: [u8; 32],
    pub mode: Mode,
    /// [`step`]: always set, every handover has a verified TPM (sections 7.8,
    /// 7.9). [`product_step`]: `None` only for [`Tpm::Absent`].
    pub extend: Option<Phase>,
    /// `None`: a Verified TPM with an intact anchor. Otherwise the product
    /// class (BootInfo, ADR item 2: "the kernel learns the class").
    pub class: Option<TpmClass>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    NoValidSlot,
    TpmExtend,
    /// [`Identity::Mismatch`], or no verified identity at all ([`Tpm::Absent`],
    /// [`Tpm::Fault`], [`Tpm::PcrDirty`]): only authenticated recovery proceeds.
    TpmIdentity,
    /// [`Identity::Unenrolled`]: authenticated enrollment or recovery only.
    TpmUnenrolled,
    /// Verified TPM, `FLOOR` above zero, but the UEFI floor variable is
    /// absent (NVRAM reset): C665 allows no automatic heal; authenticated
    /// recovery only.
    UefiFloorMissing,
    /// A `UefiFloor` write failed; see [`Plan::uefi_write_failed`].
    UefiFloorWrite,
    /// Verified identity, but the anchor is lost (cleared, squatted or
    /// inconsistent) or behind the UEFI copy: a matching EK proves identity,
    /// not continuity of the protected state. Authenticated recovery only
    /// (project-owner decision REL-05 §7.9, 26 November 2026).
    TpmAnchor,
}

impl Halt {
    /// The reason as its `BOOT:FAIL:` marker names it.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::NoValidSlot => "NO_VALID_SLOT",
            Self::TpmExtend => "TPM_EXTEND",
            Self::TpmIdentity => "TPM_IDENTITY",
            Self::TpmUnenrolled => "TPM_UNENROLLED",
            Self::UefiFloorMissing => "UEFI_FLOOR_MISSING",
            Self::UefiFloorWrite => "UEFI_FLOOR_WRITE",
            Self::TpmAnchor => "TPM_ANCHOR",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Handover(Handover),
    Halt(Halt),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Tpm(TpmClass),
    ModeKnownGood,
    ModeTrial,
    ConfirmFinalized {
        generation: u64,
        version: u64,
    },
    ConfirmRejected(ConfirmReject),
    TrialAbandoned(u64),
    TrialExhausted(u64),
    TrialRefused(u64),
    TrialStart {
        generation: u64,
        slot: u8,
        version: u64,
        attempt: u8,
    },
    Floor(u64),
    Slot {
        slot: u8,
        version: u64,
    },
    FailNoValidSlot,
    FailTpmExtend,
    FailTpmIdentity,
    FailTpmUnenrolled,
    FailUefiFloorMissing,
    FailUefiFloorWrite,
    FailTpmAnchor,
    /// Printed with every halt that only authenticated recovery resolves:
    /// identity mismatch, unenrolled, NVRAM reset and anchor loss.
    RecoveryRequired,
    /// Product mode: a floor raise or trial to this version is held until a
    /// recovery image qualifies at it (owner decision 4).
    RecoveryNotInstalled(u64),
    /// The same hold, because the disk did not confirm that what it returns
    /// survives a power failure.
    RecoveryUnconfirmed(u64),
    /// Somebody asked for the recovery image that this start runs.
    RecoveryRequested,
    /// Product mode: the restricted recovery image in this recovery slot runs.
    Recovery {
        slot: u8,
        version: u64,
    },
}

fn slot_name(slot: u8) -> char {
    if slot == 0 {
        'A'
    } else {
        'B'
    }
}

impl fmt::Display for Marker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Marker::Tpm(class) => f.write_str(match class {
                TpmClass::Absent => "BOOT:TPM:ABSENT",
                TpmClass::Fault => "BOOT:TPM:FAULT",
                TpmClass::PcrDirty => "BOOT:TPM:FAULT:PCR_DIRTY",
                TpmClass::AnchorLost => "BOOT:TPM:ANCHOR_LOST",
                TpmClass::AnchorBehind => "BOOT:TPM:ANCHOR_BEHIND",
                TpmClass::AbsentEnrolled => "BOOT:TPM:ABSENT:ENROLLED",
                TpmClass::Unenrolled => "BOOT:TPM:UNENROLLED",
                TpmClass::Mismatch => "BOOT:TPM:MISMATCH",
            }),
            Marker::ModeKnownGood => f.write_str("BOOT:MODE:KNOWN_GOOD"),
            Marker::ModeTrial => f.write_str("BOOT:MODE:TRIAL"),
            Marker::ConfirmFinalized {
                generation,
                version,
            } => write!(f, "BOOT:CONFIRM:FINALIZED:{generation}:{version}"),
            Marker::ConfirmRejected(reason) => f.write_str(match reason {
                ConfirmReject::Malformed => "BOOT:CONFIRM:REJECTED:MALFORMED",
                ConfirmReject::Verdict => "BOOT:CONFIRM:REJECTED:VERDICT",
                ConfirmReject::Generation => "BOOT:CONFIRM:REJECTED:GENERATION",
                ConfirmReject::Binding => "BOOT:CONFIRM:REJECTED:BINDING",
                ConfirmReject::Stale => "BOOT:CONFIRM:REJECTED:STALE",
            }),
            Marker::TrialAbandoned(v) => write!(f, "BOOT:TRIAL:ABANDONED:{v}"),
            Marker::TrialExhausted(v) => write!(f, "BOOT:TRIAL:EXHAUSTED:{v}"),
            Marker::TrialRefused(v) => write!(f, "BOOT:TRIAL:REFUSED:{v}"),
            Marker::TrialStart {
                generation,
                slot,
                version,
                attempt,
            } => write!(
                f,
                "BOOT:TRIAL:START:{generation}:{}:{version}:{attempt}",
                slot_name(slot)
            ),
            Marker::Floor(v) => write!(f, "BOOT:FLOOR:{v}"),
            Marker::Slot { slot, version } => {
                write!(f, "BOOT:SLOT:{}:VERSION:{version}", slot_name(slot))
            }
            Marker::FailNoValidSlot => f.write_str("BOOT:FAIL:NO_VALID_SLOT"),
            Marker::FailTpmExtend => f.write_str("BOOT:FAIL:TPM_EXTEND"),
            Marker::FailTpmIdentity => f.write_str("BOOT:FAIL:TPM_IDENTITY"),
            Marker::FailTpmUnenrolled => f.write_str("BOOT:FAIL:TPM_UNENROLLED"),
            Marker::FailUefiFloorMissing => f.write_str("BOOT:FAIL:UEFI_FLOOR_MISSING"),
            Marker::FailUefiFloorWrite => f.write_str("BOOT:FAIL:UEFI_FLOOR_WRITE"),
            Marker::FailTpmAnchor => f.write_str("BOOT:FAIL:TPM_ANCHOR"),
            Marker::RecoveryRequired => f.write_str("BOOT:RECOVERY:REQUIRED"),
            Marker::RecoveryRequested => f.write_str("BOOT:RECOVERY:REQUESTED"),
            Marker::RecoveryNotInstalled(v) => write!(f, "BOOT:RECOVERY:NOT_INSTALLED:{v}"),
            Marker::RecoveryUnconfirmed(v) => write!(f, "BOOT:RECOVERY:UNCONFIRMED:{v}"),
            Marker::Recovery { slot, version } => {
                write!(f, "BOOT:MODE:RECOVERY:SLOT:{slot}:VERSION:{version}")
            }
        }
    }
}

/// Fixed-capacity list (no allocator in the loader). Capacities are proven by
/// the exhaustive tests; overflow panics, which in the loader is a halt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct List<T: Copy, const N: usize> {
    items: [Option<T>; N],
    len: usize,
}

impl<T: Copy, const N: usize> List<T, N> {
    const fn new() -> Self {
        Self {
            items: [None; N],
            len: 0,
        }
    }
    fn push(&mut self, item: T) {
        self.items[self.len] = Some(item);
        self.len += 1;
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items[..self.len].iter().flatten()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub path: List<State, 8>,
    pub writes: List<Write, 8>,
    pub markers: List<Marker, 12>,
    /// Effective floor after confirmation processing (`BOOT:FLOOR`).
    pub floor: u64,
    pub outcome: Outcome,
}

impl Plan {
    /// Section 7.1 step 9: TCG2 present but the PCR 13 extend failed. The
    /// writes already performed stay; no kernel runs.
    pub fn extend_failed(&mut self) {
        if let Outcome::Handover(Handover {
            extend: Some(_), ..
        }) = self.outcome
        {
            self.outcome = Outcome::Halt(Halt::TpmExtend);
            self.path.push(State::Halt);
            self.markers.push(Marker::FailTpmExtend);
        }
    }

    /// A planned `UefiFloor` write failed. Halt with this reason instead of
    /// re-stepping: the UEFI copy would then lie below `FLOOR` after a failed
    /// heal (review finding C686).
    pub fn uefi_write_failed(&mut self) {
        self.outcome = Outcome::Halt(Halt::UefiFloorWrite);
        self.path.push(State::Halt);
        self.markers.push(Marker::FailUefiFloorWrite);
    }
}

#[derive(PartialEq)]
enum ConfirmCheck {
    Absent,
    Valid,
    Rejected(ConfirmReject),
}

fn check_confirm(
    trial: &TrialRecord,
    confirm: Option<[u8; RECORD_LEN]>,
    slots: &[Option<SlotView>; 2],
    health_list: u16,
) -> ConfirmCheck {
    let Some(bytes) = confirm else {
        return ConfirmCheck::Absent;
    };
    let Some(c) = ConfirmRecord::decode(&bytes) else {
        return ConfirmCheck::Rejected(ConfirmReject::Malformed);
    };
    if c.verdict != VERDICT_PASS {
        return ConfirmCheck::Rejected(ConfirmReject::Verdict);
    }
    if c.generation != trial.generation {
        return ConfirmCheck::Rejected(ConfirmReject::Generation);
    }
    let slot_ok = slots[usize::from(trial.slot)]
        .is_some_and(|s| s.version == trial.version && s.digest == c.digest);
    if c.slot != trial.slot
        || c.version != trial.version
        || c.health_list != trial.health_list
        || c.health_list != health_list
        || c.digest[..TRIAL_DIGEST_LEN] != trial.digest
        || !slot_ok
    {
        return ConfirmCheck::Rejected(ConfirmReject::Binding);
    }
    ConfirmCheck::Valid
}

/// Whether the system of the open trial `trial` confirmed itself, so that the next start ends it.
pub(crate) fn confirmed(
    trial: &TrialRecord,
    confirm: Option<[u8; RECORD_LEN]>,
    slots: &[Option<SlotView>; 2],
    health_list: u16,
) -> bool {
    trial.state == TrialState::Pending
        && check_confirm(trial, confirm, slots, health_list) == ConfirmCheck::Valid
}

/// Pick between two qualifying slots: `lowest` or highest version first;
/// equal versions use `prefer`, except that for a trial candidate (`strict`)
/// equal versions with different digests are ambiguous and select nothing
/// (fail closed; release versions are never reused).
pub(crate) fn pick(
    slots: &[Option<SlotView>; 2],
    qualifies: impl Fn(&SlotView) -> bool,
    prefer: u8,
    lowest: bool,
    strict: bool,
) -> Option<(u8, SlotView)> {
    let a = slots[0].filter(&qualifies);
    let b = slots[1].filter(&qualifies);
    match (a, b) {
        (Some(a), None) => Some((0, a)),
        (None, Some(b)) => Some((1, b)),
        (Some(a), Some(b)) if a.version == b.version => {
            if strict && a.digest != b.digest {
                None
            } else if prefer == 1 {
                Some((1, b))
            } else {
                Some((0, a))
            }
        }
        (Some(a), Some(b)) => {
            if (a.version < b.version) == lowest {
                Some((0, a))
            } else {
                Some((1, b))
            }
        }
        (None, None) => None,
    }
}

fn prefix(digest: &[u8; 32]) -> [u8; TRIAL_DIGEST_LEN] {
    digest[..TRIAL_DIGEST_LEN].try_into().unwrap()
}

fn handover(
    plan: &mut Plan,
    slot: u8,
    view: SlotView,
    mode: Mode,
    extend: Option<Phase>,
    state: State,
) {
    plan.path.push(state);
    plan.markers.push(Marker::Slot {
        slot,
        version: view.version,
    });
    plan.outcome = Outcome::Handover(Handover {
        slot,
        version: view.version,
        digest: view.digest,
        mode,
        extend,
        class: None,
    });
}

fn halt_no_slot(plan: &mut Plan) {
    plan.path.push(State::Halt);
    plan.markers.push(Marker::FailNoValidSlot);
    plan.outcome = Outcome::Halt(Halt::NoValidSlot);
}

/// A TPM-related halt: no write, no kernel, all floors kept. Owner decisions
/// of 26 November 2026: C665 prevails over ADR decision 6 (an unverified TPM
/// never boots, section 7.8) and REL-05 §7.9 (a verified TPM with a lost or
/// behind anchor never boots, section 7.9); there is no `DEGRADED` boot.
fn tpm_halt(mut plan: Plan, class: Option<TpmClass>, fail: Marker, halt: Halt) -> Plan {
    plan.path.push(State::Halt);
    if let Some(class) = class {
        plan.markers.push(Marker::Tpm(class));
    }
    plan.markers.push(fail);
    plan.outcome = Outcome::Halt(halt);
    plan
}

/// A halt that only authenticated recovery (section 10.5) resolves, with the
/// recovery message.
fn recovery_halt(plan: Plan, class: Option<TpmClass>, fail: Marker, halt: Halt) -> Plan {
    let mut plan = tpm_halt(plan, class, fail, halt);
    plan.markers.push(Marker::RecoveryRequired);
    plan
}

/// Absent, faulty or dirty-PCR TPM: no verified identity, so halt. The
/// enrolled TPM back, a power cycle or service may resolve it, so this halt
/// does not claim that recovery is required.
fn unverified(plan: Plan, class: TpmClass) -> Plan {
    tpm_halt(
        plan,
        Some(class),
        Marker::FailTpmIdentity,
        Halt::TpmIdentity,
    )
}

fn anchor_lost(plan: Plan, class: TpmClass) -> Plan {
    recovery_halt(plan, Some(class), Marker::FailTpmAnchor, Halt::TpmAnchor)
}

/// One boot's decision (section 7.1). Pure and total.
pub fn step(obs: &Observation, health_list: u16) -> Plan {
    let mut plan = Plan {
        path: List::new(),
        writes: List::new(),
        markers: List::new(),
        floor: 0,
        outcome: Outcome::Halt(Halt::NoValidSlot),
    };
    plan.path.push(State::Init);
    let anchor = match obs.tpm {
        Tpm::Absent => return unverified(plan, TpmClass::Absent),
        Tpm::Fault => return unverified(plan, TpmClass::Fault),
        Tpm::PcrDirty => return unverified(plan, TpmClass::PcrDirty),
        Tpm::Ready(anchor) => anchor,
    };
    // C665/U13: no record of an unidentified TPM is trusted or written.
    match anchor.identity {
        Identity::Verified => {}
        Identity::Unenrolled => {
            return recovery_halt(plan, None, Marker::FailTpmUnenrolled, Halt::TpmUnenrolled)
        }
        Identity::Mismatch => {
            return recovery_halt(plan, None, Marker::FailTpmIdentity, Halt::TpmIdentity)
        }
    }
    let floor_rec = anchor.floor.as_ref().and_then(FloorRecord::decode);
    let trial_rec = anchor.trial.as_ref().and_then(TrialRecord::decode);
    let (Some(fr), Some(mut t), Some(gen)) = (floor_rec, trial_rec, anchor.generation) else {
        return anchor_lost(plan, TpmClass::AnchorLost);
    };
    // Unspecified inconsistencies, all fail closed as anchor loss: a record
    // generation from the future, a PENDING record without a counted attempt,
    // and a FLOOR revision that can no longer be incremented.
    if !anchor.public_ok
        || t.generation > gen
        || fr.last_generation > gen
        || (t.state == TrialState::Pending && t.attempts == 0)
        || fr.revision == u64::MAX
    {
        return anchor_lost(plan, TpmClass::AnchorLost);
    }

    let check = if t.state == TrialState::Pending {
        check_confirm(&t, anchor.confirm, &obs.slots, health_list)
    } else {
        ConfirmCheck::Absent
    };
    let valid = matches!(check, ConfirmCheck::Valid);
    // C665: floors are provisioned >= 1, so 0 means the UEFI variable is gone
    // (NVRAM reset). That is healed only by authenticated recovery, never here.
    if obs.uefi_floor == 0 && fr.floor > 0 {
        return recovery_halt(
            plan,
            None,
            Marker::FailUefiFloorMissing,
            Halt::UefiFloorMissing,
        );
    }
    let mut uefi = obs.uefi_floor;
    // Step 2: UEFI ahead of FLOOR is only the interrupted finalization (F1 done).
    if uefi > fr.floor && !(valid && t.version == uefi) {
        return anchor_lost(plan, TpmClass::AnchorBehind);
    }
    if fr.floor > uefi {
        plan.writes.push(Write::UefiFloor(fr.floor));
        uefi = fr.floor;
    }
    let mut floor = uefi.max(fr.floor);
    // M2: the known-good manifest is the one recorded at finalization.
    let mut known = (fr.last_generation != 0).then_some(fr.last_digest);

    // Step 4: confirmation before anything else.
    match check {
        ConfirmCheck::Valid if t.version >= floor => {
            plan.path.push(State::Finalize);
            if uefi < t.version {
                plan.writes.push(Write::UefiFloor(t.version)); // F1, commit point
            }
            if fr.floor < t.version {
                plan.writes.push(Write::Floor(FloorRecord {
                    revision: fr.revision + 1,
                    floor: t.version,
                    last_generation: t.generation,
                    last_digest: obs.slots[usize::from(t.slot)].map_or([0; 32], |s| s.digest),
                })); // F2
            }
            t.state = TrialState::Idle;
            plan.writes.push(Write::Trial(t)); // F3
            plan.markers.push(Marker::ConfirmFinalized {
                generation: t.generation,
                version: t.version,
            });
            floor = t.version;
            known = obs.slots[usize::from(t.slot)].map(|s| s.digest);
        }
        ConfirmCheck::Valid => plan
            .markers
            .push(Marker::ConfirmRejected(ConfirmReject::Stale)),
        ConfirmCheck::Rejected(reason) => plan.markers.push(Marker::ConfirmRejected(reason)),
        ConfirmCheck::Absent => {}
    }

    // Step 5: classify. A candidate needs a fresh generation.
    let candidate = |t: &TrialRecord| {
        let above = floor.max(t.max_rejected);
        let prefer = if t.state == TrialState::Pending {
            t.slot
        } else {
            u8::from(obs.hint == 1)
        };
        if gen == u64::MAX {
            return None;
        }
        pick(&obs.slots, |s| s.version > above, prefer, false, true)
    };
    let same =
        |t: &TrialRecord, c: &SlotView| c.version == t.version && prefix(&c.digest) == t.digest;
    let mut c = candidate(&t);

    // Steps 6-7: abandonment, then exhaustion. Both raise max_rejected, so C
    // is recomputed (a lower replacement must not become eligible).
    if t.state == TrialState::Pending {
        if let Some((_, view)) = c {
            if !same(&t, &view) {
                plan.path.push(State::Abandon);
                t.state = TrialState::Rejected;
                t.reason = TrialReason::Abandoned;
                t.max_rejected = t.max_rejected.max(t.version);
                plan.writes.push(Write::Trial(t));
                plan.markers.push(Marker::TrialAbandoned(t.version));
                c = candidate(&t);
            } else if t.attempts >= MAX_ATTEMPTS {
                plan.path.push(State::Exhausted);
                t.state = TrialState::Rejected;
                t.reason = TrialReason::Exhausted;
                t.max_rejected = t.max_rejected.max(t.version);
                plan.writes.push(Write::Trial(t));
                plan.markers.push(Marker::TrialExhausted(t.version));
                c = candidate(&t);
            }
        }
    }
    for s in obs.slots.iter().flatten() {
        if s.version > floor && s.version <= t.max_rejected {
            plan.markers.push(Marker::TrialRefused(s.version));
        }
    }
    plan.floor = floor;
    plan.markers.push(Marker::Floor(floor));

    // Step 8.
    if let Some((slot, view)) = c {
        plan.path.push(State::TrialStart);
        let attempt = if t.state == TrialState::Pending && same(&t, &view) {
            t.attempts + 1
        } else {
            1
        };
        let generation = gen + 1;
        plan.writes.push(Write::IncrementGen { expect: generation }); // T1
        plan.writes.push(Write::Trial(TrialRecord {
            state: TrialState::Pending,
            slot,
            attempts: attempt,
            reason: TrialReason::None,
            health_list,
            generation,
            version: view.version,
            max_rejected: t.max_rejected,
            digest: prefix(&view.digest),
        })); // T2
        plan.markers.push(Marker::ModeTrial);
        plan.markers.push(Marker::TrialStart {
            generation,
            slot,
            version: view.version,
            attempt,
        });
        let binding = TrialBinding {
            generation,
            version: view.version,
            slot,
            attempt,
            health_list,
            digest: view.digest,
        };
        handover(
            &mut plan,
            slot,
            view,
            Mode::Trial(binding),
            Some(Phase::Open),
            State::HandoverTrial,
        );
    } else {
        plan.path.push(State::IdleSelect);
        plan.markers.push(Marker::ModeKnownGood);
        match pick(
            &obs.slots,
            |s| s.version == floor && known.is_none_or(|d| d == s.digest),
            u8::from(obs.hint == 1),
            true,
            false,
        ) {
            Some((slot, view)) => handover(
                &mut plan,
                slot,
                view,
                Mode::KnownGood,
                Some(Phase::Closed),
                State::HandoverKnownGood,
            ),
            None => halt_no_slot(&mut plan),
        }
    }
    plan
}

/// Recovery floor: max(UEFI floor, compiled-in minimum, 1); an absent UEFI
/// floor falls back to the minimum (ADR-B03-PRODUCT-TPM-20261217 item 2).
/// Release versions start at 1, so a version-0 image never qualifies, even
/// with a compiled-in minimum of 0.
fn recovery_floor(uefi_floor: Option<u64>, minimum: u64) -> u64 {
    uefi_floor.unwrap_or(0).max(minimum).max(1)
}

/// The recovery slot that runs: of the slots that qualify (`Some`: signature,
/// digest and loader compatibility verified; version at or above the recovery
/// floor), the one with the lowest version, ties to the lower slot index. A
/// newer image written before the floor raise is therefore not selected.
pub fn select_recovery(
    slots: &[Option<SlotView>; 2],
    uefi_floor: Option<u64>,
    minimum: u64,
) -> Option<(u8, SlotView)> {
    let floor = recovery_floor(uefi_floor, minimum);
    pick(slots, |s| s.version >= floor, 0, true, false)
}

/// The recovery slot a floor-raising step writes the image of `version` to:
/// never the selected one. `None` (refused) unless `version` is strictly
/// above the selected version: a qualifying slot then already has a version
/// at or above `version` (for an equal version, it is already installed).
/// With no qualifying slot, both slots fail to qualify and the target is
/// slot 0.
pub fn install_target(
    slots: &[Option<SlotView>; 2],
    uefi_floor: Option<u64>,
    minimum: u64,
    version: u64,
) -> Option<u8> {
    match select_recovery(slots, uefi_floor, minimum) {
        Some((slot, view)) => (version > view.version).then_some(slot ^ 1),
        None => Some(0),
    }
}

/// Retire, right after F1 in every class: a slot that verifies but lies below
/// the UEFI floor (the old image, or a retire a power cut left unfinished) is
/// erased, so an NVRAM reset cannot select it again, but only while the other
/// slot verifies at or above that floor. A slot below the UEFI floor never
/// qualifies (the recovery floor is at least the UEFI floor), so a qualifying
/// slot is never named; with no UEFI floor nothing is retired.
pub fn retire_target(slots: &[Option<SlotView>; 2], uefi_floor: Option<u64>) -> Option<u8> {
    let floor = uefi_floor?;
    let at = |i: u8| slots[usize::from(i)];
    (0..2u8).find(|&i| {
        at(i).is_some_and(|s| s.version < floor) && at(i ^ 1).is_some_and(|s| s.version >= floor)
    })
}

/// The confirmed state of a start that writes no record: a proven TPM, one floor in the
/// TPM and the firmware, and no held trial, raise or heal. The trial record may still be
/// open. That of an image that got lost never closes. That of an image which only this start
/// cannot read or skips goes on at a later one, and what happens in between does not touch it.
pub(crate) fn settled(obs: &Observation, plan: &Plan) -> Option<FloorRecord> {
    let Tpm::Ready(anchor) = obs.tpm else {
        return None;
    };
    let record = FloorRecord::decode(&anchor.floor?)?;
    let held = plan.markers.iter().any(|m| {
        matches!(
            m,
            Marker::RecoveryNotInstalled(_) | Marker::RecoveryUnconfirmed(_)
        )
    });
    (anchor.identity == Identity::Verified
        && !held
        && plan.writes.is_empty()
        && obs.uefi_floor != 0
        && record.floor == obs.uefi_floor)
        .then_some(record)
}

/// The slot that takes a missing recovery image back from the inbox
/// (ADR-B03-RECOVERY-SLOTS-20261222, item 10), or `None` when this start restores
/// nothing: a slot qualifies, or something is not [`settled`].
///
/// `slots` holds what verification said of each slot. One that cannot be read is
/// unknown and stays; two of them are the error.
pub fn restore_target(
    obs: &Observation,
    plan: &Plan,
    slots: &[core::result::Result<SlotView, Reject>; 2],
    minimum: u64,
) -> Option<core::result::Result<u8, Reject>> {
    let ordinary = matches!(
        plan.outcome,
        Outcome::Halt(Halt::NoValidSlot)
            | Outcome::Handover(Handover {
                mode: Mode::KnownGood,
                ..
            })
    );
    let floor = settled(obs, plan)?.floor;
    if !ordinary || select_recovery(&slots.map(|s| s.ok()), Some(floor), minimum).is_some() {
        return None;
    }
    Some(
        (0..2u8)
            .find(|&i| slots[usize::from(i)] != Err(Reject::Read))
            .ok_or(Reject::Read),
    )
}

/// The slot that takes a second copy of the release this start hands over to
/// (issue #1845), or `None`. Only a confirmed release is copied: a proven TPM
/// names it in `FLOOR` (the digest only after the first confirmed update), the
/// UEFI floor equals it, and this start writes no record. So no abandon or
/// raise of the floor is open. A trial is open as long as `TRIAL` says so, also
/// when its slot does not verify now: that can be one bad read.
///
/// `slots` holds what verification said of each slot before any was skipped.
/// An unreadable slot is unknown and stays. A verified release at or above the
/// floor stays too: it is this copy, or one the update service would install
/// again after every start.
pub fn copy_target(
    obs: &Observation,
    plan: &Plan,
    slots: &[core::result::Result<SlotView, Reject>; 2],
) -> Option<u8> {
    let Outcome::Handover(Handover {
        slot,
        version,
        digest,
        mode: Mode::KnownGood,
        ..
    }) = plan.outcome
    else {
        return None;
    };
    let record = settled(obs, plan)?;
    let Tpm::Ready(anchor) = obs.tpm else {
        return None;
    };
    let trial = anchor.trial.as_ref().and_then(TrialRecord::decode);
    let open = trial.is_some_and(|t| t.state == TrialState::Pending && t.version > version);
    let confirmed = !open
        && record.floor == version
        && (record.last_generation == 0 || record.last_digest == digest);
    let target = slot ^ 1;
    let free = match slots[usize::from(target)] {
        Ok(view) => view.version < version,
        Err(reject) => reject != Reject::Read,
    };
    (confirmed && free).then_some(target)
}

/// The UEFI floor may be raised to `to` (F1) only without lowering it and only
/// when a recovery slot qualifies at the new floor.
pub fn may_raise_floor(
    slots: &[Option<SlotView>; 2],
    uefi_floor: Option<u64>,
    minimum: u64,
    to: u64,
) -> bool {
    uefi_floor.is_none_or(|f| to >= f) && select_recovery(slots, Some(to), minimum).is_some()
}

/// Product restricted recovery: the class's failure marker says why, then
/// hand over to the selected recovery image, or halt with
/// `BOOT:RECOVERY:REQUIRED`. No write.
fn restricted(
    class: Option<TpmClass>,
    extend: Option<Phase>,
    fail: Marker,
    halt: Halt,
    uefi_floor: Option<u64>,
    recovery: &[Option<SlotView>; 2],
    minimum: u64,
) -> Plan {
    let mut plan = Plan {
        path: List::new(),
        writes: List::new(),
        markers: List::new(),
        floor: 0,
        outcome: Outcome::Halt(halt),
    };
    plan.path.push(State::Init);
    if let Some(c) = class.filter(|c| !matches!(c, TpmClass::Unenrolled | TpmClass::Mismatch)) {
        plan.markers.push(Marker::Tpm(c));
    }
    plan.markers.push(fail);
    // ADR residual: without a UEFI floor the recovery floor is only the
    // compiled-in minimum, so every class says so.
    if uefi_floor.is_none() && fail != Marker::FailUefiFloorMissing {
        plan.markers.push(Marker::FailUefiFloorMissing);
    }
    match select_recovery(recovery, uefi_floor, minimum) {
        Some((slot, view)) => {
            plan.path.push(State::HandoverRecovery);
            plan.floor = recovery_floor(uefi_floor, minimum);
            plan.markers.push(Marker::Recovery {
                slot,
                version: view.version,
            });
            plan.outcome = Outcome::Handover(Handover {
                slot,
                version: view.version,
                digest: view.digest,
                mode: Mode::Recovery,
                extend: extend.and(Some(Phase::Recovery)),
                class,
            });
        }
        None => {
            plan.path.push(State::Halt);
            plan.markers.push(Marker::RecoveryRequired);
        }
    }
    plan
}

/// Product mode of one boot (ADR-B03-PRODUCT-TPM-20261217 item 2). A Verified
/// TPM identity runs [`step`] unchanged, including its halts, with two
/// exceptions: a floor raise or trial start without a qualifying recovery image
/// is held (`gate`, owner decision 4), and when no release may run a qualifying
/// recovery image starts (ADR-AUTOMATIC-RESET-20261222, rule 4). Unenrolled,
/// mismatched, lost or behind anchors boot the restricted recovery image. An
/// absent, faulty or dirty-PCR TPM boots only the slot at the UEFI floor,
/// never one above it, else restricted recovery. Outside the Verified class
/// nothing is written and no trial starts, and every handover except
/// [`Tpm::Absent`] extends PCR 13, a release with `CLOSED` and a recovery image
/// with `RECOVERY`; a failed extend is reported
/// with [`Plan::extend_failed`]. `enrolled`: an enrollment record is on the
/// ESP. `recovery`: the two recovery slots, `None` when a check failed.
/// `confirmed`: the disk confirmed a flush in this start, before both slots were
/// read. Without that a floor raise or trial start is held as well, and nothing
/// else changes: a copy that is only in the write cache of the disk may still start.
pub fn product_step(
    obs: &Observation,
    health_list: u16,
    enrolled: bool,
    recovery: &[Option<SlotView>; 2],
    min_recovery: u64,
    confirmed: bool,
) -> Plan {
    let uefi = (obs.uefi_floor != 0).then_some(obs.uefi_floor);
    let closed = Some(Phase::Closed);
    let class = match obs.tpm {
        Tpm::Ready(_) => {
            let plan = step(obs, health_list);
            let (class, fail, halt) = match plan.outcome {
                Outcome::Halt(Halt::TpmUnenrolled) => (
                    TpmClass::Unenrolled,
                    Marker::FailTpmUnenrolled,
                    Halt::TpmUnenrolled,
                ),
                Outcome::Halt(Halt::TpmIdentity) => (
                    TpmClass::Mismatch,
                    Marker::FailTpmIdentity,
                    Halt::TpmIdentity,
                ),
                Outcome::Halt(Halt::TpmAnchor) => {
                    let class = plan
                        .markers
                        .iter()
                        .find_map(|m| match m {
                            Marker::Tpm(c) => Some(*c),
                            _ => None,
                        })
                        .unwrap_or(TpmClass::AnchorLost);
                    (class, Marker::FailTpmAnchor, Halt::TpmAnchor)
                }
                _ => {
                    return gate(
                        obs,
                        health_list,
                        plan,
                        uefi,
                        recovery,
                        min_recovery,
                        confirmed,
                    )
                }
            };
            return restricted(
                Some(class),
                closed,
                fail,
                halt,
                uefi,
                recovery,
                min_recovery,
            );
        }
        Tpm::Absent if enrolled => TpmClass::AbsentEnrolled,
        Tpm::Absent => TpmClass::Absent,
        Tpm::Fault => TpmClass::Fault,
        Tpm::PcrDirty => TpmClass::PcrDirty,
    };
    let extend = if matches!(obs.tpm, Tpm::Absent) {
        None
    } else {
        closed
    };
    let Some(floor) = uefi else {
        return restricted(
            Some(class),
            extend,
            Marker::FailUefiFloorMissing,
            Halt::UefiFloorMissing,
            uefi,
            recovery,
            min_recovery,
        );
    };
    // Version equality only (FLOOR.last_digest is unreadable); two different
    // manifests at the floor version are ambiguous and boot neither.
    let Some((slot, view)) = pick(
        &obs.slots,
        |s| s.version == floor,
        u8::from(obs.hint == 1),
        true,
        true,
    ) else {
        return restricted(
            Some(class),
            extend,
            Marker::FailNoValidSlot,
            Halt::NoValidSlot,
            uefi,
            recovery,
            min_recovery,
        );
    };
    let mut plan = Plan {
        path: List::new(),
        writes: List::new(),
        markers: List::new(),
        floor,
        outcome: Outcome::Halt(Halt::NoValidSlot),
    };
    plan.path.push(State::Init);
    plan.markers.push(Marker::Tpm(class));
    // Updates are held: a slot above the floor may be a rejected trial.
    for s in obs.slots.iter().flatten() {
        if s.version > floor {
            plan.markers.push(Marker::TrialRefused(s.version));
        }
    }
    plan.markers.push(Marker::Floor(floor));
    plan.path.push(State::IdleSelect);
    plan.markers.push(Marker::ModeKnownGood);
    handover(
        &mut plan,
        slot,
        view,
        Mode::KnownGood,
        extend,
        State::HandoverKnownGood,
    );
    if let Outcome::Handover(h) = &mut plan.outcome {
        h.class = Some(class);
    }
    plan
}

/// Owner decision 4 for a Verified TPM: a new floor (an F1 raise above
/// max(UEFI, `FLOOR`)) or a trial start to version `v` needs a recovery image
/// that qualifies at `v` ([`may_raise_floor`]), on a disk that `confirmed` it.
/// Otherwise the boot is replanned with that step hidden from [`step`] and
/// `BOOT:RECOVERY:NOT_INSTALLED:<v>` or `BOOT:RECOVERY:UNCONFIRMED:<v>` is added:
/// - a held raise finalizes nothing and starts no trial; only the heal of an
///   already committed `FLOOR` is written, and the known-good release at
///   max(UEFI, `FLOOR`) boots;
/// - a held trial keeps a finalization whose raise is allowed, and starts no
///   trial;
/// - a replan without a bootable slot runs a recovery image that qualifies at
///   that floor; its only write is the heal.
///
/// The heal restores a committed floor and is never held. Neither is the F2
/// resume after F1 (UEFI already at the confirmed version): the recovery floor
/// follows the UEFI floor, so this assumes F1 itself passed this gate on an
/// earlier boot.
fn gate(
    obs: &Observation,
    health_list: u16,
    plan: Plan,
    uefi: Option<u64>,
    recovery: &[Option<SlotView>; 2],
    minimum: u64,
    confirmed: bool,
) -> Plan {
    let Tpm::Ready(mut anchor) = obs.tpm else {
        return plan;
    };
    let tpm_floor = anchor.floor.as_ref().and_then(FloorRecord::decode);
    let committed = obs.uefi_floor.max(tpm_floor.map_or(0, |f| f.floor));
    let held = |v: u64| !confirmed || !may_raise_floor(recovery, uefi, minimum, v);
    let raise = plan.writes.iter().find_map(|w| match *w {
        Write::UefiFloor(v) if v > committed && held(v) => Some(v),
        _ => None,
    });
    let trial = match plan.outcome {
        Outcome::Handover(Handover {
            mode: Mode::Trial(b),
            ..
        }) if held(b.version) => Some(b.version),
        _ => None,
    };
    let Some(v) = raise.or(trial) else {
        // No release may run: the recovery image starts, as it does without a
        // TPM. What `step` planned and reported stays, as before its halt: an
        // abandoned trial follows from the slots of this start and is not found
        // again.
        return if plan.outcome == Outcome::Halt(Halt::NoValidSlot) {
            let rec = without_release(obs, plan.floor, committed, recovery, minimum);
            let mut plan = Plan {
                path: rec.path,
                floor: rec.floor,
                outcome: rec.outcome,
                ..plan
            };
            let decided = |m: &&Marker| **m != Marker::FailNoValidSlot;
            for marker in rec.markers.iter().filter(decided) {
                plan.markers.push(*marker);
            }
            plan
        } else {
            plan
        };
    };
    let mut floor = plan.floor;
    if raise.is_some() {
        anchor.confirm = None;
        floor = committed;
    }
    let held = Observation {
        tpm: Tpm::Ready(anchor),
        uefi_floor: obs.uefi_floor,
        slots: obs.slots.map(|s| s.filter(|s| s.version <= floor)),
        hint: obs.hint,
    };
    let mut plan = step(&held, health_list);
    if plan.outcome == Outcome::Halt(Halt::NoValidSlot) {
        plan = without_release(obs, floor, committed, recovery, minimum);
    }
    plan.markers.push(if confirmed {
        Marker::RecoveryNotInstalled(v)
    } else {
        Marker::RecoveryUnconfirmed(v)
    });
    plan
}

/// A recovery start in place of the confirmed release at `floor`, for
/// [`crate::recovery_request`]: no write, and `None` when no image qualifies.
pub(crate) fn requested_plan(
    floor: u64,
    recovery: &[Option<SlotView>; 2],
    minimum: u64,
) -> Option<Plan> {
    let plan = restricted(
        None,
        Some(Phase::Closed),
        Marker::RecoveryRequested,
        Halt::NoValidSlot,
        Some(floor),
        recovery,
        minimum,
    );
    matches!(plan.outcome, Outcome::Handover(_)).then_some(plan)
}

/// A verified TPM and no release that may run: the recovery image at or above
/// `floor`, else the halt, with the heal of the UEFI floor as its only write.
/// A held raise or trial start is decided again without the held image and
/// records nothing else. The caller without a hold keeps the writes and markers
/// of `step` instead.
fn without_release(
    obs: &Observation,
    floor: u64,
    committed: u64,
    recovery: &[Option<SlotView>; 2],
    minimum: u64,
) -> Plan {
    let mut plan = restricted(
        None,
        Some(Phase::Closed),
        Marker::FailNoValidSlot,
        Halt::NoValidSlot,
        Some(floor),
        recovery,
        minimum,
    );
    if obs.uefi_floor < committed {
        plan.writes.push(Write::UefiFloor(committed)); // the heal is never held
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_round_trip_and_reject_bad_bytes() {
        let t = TrialRecord {
            state: TrialState::Pending,
            slot: 1,
            attempts: 2,
            reason: TrialReason::None,
            health_list: HEALTH_LIST_1,
            generation: 7,
            version: 3,
            max_rejected: 2,
            digest: [9; TRIAL_DIGEST_LEN],
        };
        let bytes = t.encode();
        assert_eq!(TrialRecord::decode(&bytes), Some(t));
        for (at, value) in [(0, b'X'), (8, 3), (9, 2), (10, 4), (11, 3), (14, 1)] {
            let mut bad = bytes;
            bad[at] = value;
            assert_eq!(TrialRecord::decode(&bad), None, "byte {at}");
        }
        let c = ConfirmRecord {
            slot: 1,
            health_list: 1,
            verdict: VERDICT_PASS,
            generation: 7,
            version: 3,
            digest: [5; 32],
        };
        assert_eq!(ConfirmRecord::decode(&c.encode()), Some(c));
        let mut bad = c.encode();
        bad[8] = 2;
        assert_eq!(ConfirmRecord::decode(&bad), None);
        let f = FloorRecord {
            revision: 1,
            floor: 2,
            last_generation: 3,
            last_digest: [1; 32],
        };
        assert_eq!(FloorRecord::decode(&f.encode()), Some(f));
        assert_eq!(FloorRecord::decode(&[0; RECORD_LEN]), None);
        assert_eq!(TrialRecord::decode(&[0; RECORD_LEN]), None);
        assert_eq!(ConfirmRecord::decode(&[0; RECORD_LEN]), None);
    }

    #[test]
    fn trial_and_floor_records_start_with_their_literal_marks() {
        let floor = FloorRecord {
            revision: 0,
            floor: 1,
            last_generation: 0,
            last_digest: [0; 32],
        };
        assert_eq!(&TrialRecord::provisioned().encode()[..8], b"BOSTRL01");
        assert_eq!(&floor.encode()[..8], b"BOSFLR01");
    }

    #[test]
    fn loader_record_layout_is_frozen_and_strict() {
        let bound = LoaderRecord {
            accepted: None,
            binding: hauth_binding(&[7; 64]),
        };
        let pair = AcceptedPair {
            serial: 0x0102_0304,
            digest: [0xaa; 32],
        };
        let accepted = LoaderRecord {
            accepted: Some(pair),
            ..bound
        };
        assert_eq!(bound.binding, sha256(&[7; 64])[..16]);
        let b = accepted.encode();
        assert_eq!(&b[..8], b"BOSLRC01");
        assert_eq!(b[8..16], [1, 0, 0, 0, 4, 3, 2, 1]);
        assert_eq!(b[16..48], [0xaa; 32]);
        assert_eq!(b[48..], bound.binding);
        for r in [bound, accepted] {
            assert_eq!(LoaderRecord::decode(&r.encode()), Some(r));
        }
        // Bad magic, state, reserved bytes, and a BOUND record naming a pair.
        for (at, value) in [(0, b'X'), (8, 2), (9, 1), (11, 1)] {
            let mut bad = b;
            bad[at] = value;
            assert_eq!(LoaderRecord::decode(&bad), None, "byte {at}");
        }
        for at in [12, 47] {
            let mut bad = bound.encode();
            bad[at] = 1;
            assert_eq!(LoaderRecord::decode(&bad), None, "BOUND byte {at}");
        }
        assert_eq!(LoaderRecord::decode(&[0; RECORD_LEN]), None);
    }

    #[test]
    fn verdict_bytes_spell_pass() {
        assert_eq!(&VERDICT_PASS.to_be_bytes(), b"PASS");
    }
}

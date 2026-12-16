#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! Installer slice S1: a pure installation-plan model over a read-only disk
//! inventory (IN-01 and IN-02 of the installer specification, and the
//! VM-level storage rules of FR-O08). The caller reads and classifies disks;
//! this crate only decides and binds consent to an exact plan. It performs no
//! I/O and exposes no mutation API, so it cannot write to any disk.

/// Longest accepted target identity, in bytes.
pub const MAX_IDENTITY: usize = 64;

/// Smallest target that can hold a volume. Mirrors the current geometry: the
/// kernel grants the volume from sector 4 (four reserved canary sectors,
/// `FIRST_SECTOR` in the kernel volume harness) and services/volume
/// `VOLUME_SECTORS_V4` is 676 sectors, so the volume needs sectors 0..680.
/// Copied by value because this crate has no dependencies; change it together
/// with the volume geometry.
pub const MIN_TARGET_SECTORS: u64 = 4 + 676;

/// Opaque, caller-supplied target identity (for example bus path, capacity
/// and a serial digest). Compared byte for byte; never parsed or hashed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskIdentity {
    len: usize,
    bytes: [u8; MAX_IDENTITY],
}

impl DiskIdentity {
    /// `None` for an empty or over-long identity: neither names a target.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > MAX_IDENTITY {
            return None;
        }
        let mut copy = [0; MAX_IDENTITY];
        copy[..bytes.len()].copy_from_slice(bytes);
        Some(Self {
            len: bytes.len(),
            bytes: copy,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// What a read-only scan found on a target. `Unknown` (unreadable or partial
/// scan) and `Corrupt` are distinct states and are never planned as `Blank`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classification {
    /// The scan covered the target and every scanned sector was zero.
    Blank,
    /// A recognised Baryon OS volume of the given format version.
    BaryonVolume { version: u32 },
    /// Readable, non-zero content that is not a Baryon OS volume.
    Foreign,
    /// A Baryon OS volume marker whose structure does not validate.
    Corrupt,
    /// The scan could not read the target or did not finish.
    Unknown,
}

/// One target of a read-only inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskEntry {
    pub identity: DiskIdentity,
    pub capacity_sectors: u64,
    pub classification: Classification,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Anything but `Blank`. Migration and erasure need an owner decision and
    /// are deliberately not offered by this model.
    NotBlank,
    /// Blank, but smaller than `MIN_TARGET_SECTORS`.
    TooSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    FormatBlank,
    Refuse(Refusal),
}

/// The decision for one target. Only `plan` constructs it, so the action
/// always follows from the recorded entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    target: DiskEntry,
    action: Action,
}

impl Plan {
    pub fn target(&self) -> &DiskEntry {
        &self.target
    }

    pub fn action(&self) -> Action {
        self.action
    }

    /// Records consent to exactly this plan; `None` for a refused plan.
    pub fn confirm(&self) -> Option<Confirmation> {
        (self.action == Action::FormatBlank).then_some(Confirmation { plan: *self })
    }
}

/// Consent bound to one plan by exact field equality. It authorises nothing
/// by itself: `execute_allowed` re-checks it against the current inventory.
#[derive(Debug)]
pub struct Confirmation {
    plan: Plan,
}

impl Confirmation {
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
}

fn decide(entry: &DiskEntry) -> Action {
    match entry.classification {
        Classification::Blank if entry.capacity_sectors >= MIN_TARGET_SECTORS => {
            Action::FormatBlank
        }
        Classification::Blank => Action::Refuse(Refusal::TooSmall),
        Classification::BaryonVolume { .. }
        | Classification::Foreign
        | Classification::Corrupt
        | Classification::Unknown => Action::Refuse(Refusal::NotBlank),
    }
}

/// Plans the inventory entry named by `target`. `None` when no entry, or more
/// than one entry, carries that identity: an ambiguous destination is never
/// planned.
pub fn plan(inventory: &[DiskEntry], target: &DiskIdentity) -> Option<Plan> {
    let mut matches = inventory.iter().filter(|entry| entry.identity == *target);
    let entry = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(Plan {
        target: *entry,
        action: decide(entry),
    })
}

/// True only if re-planning the confirmed identity against the current
/// inventory yields the identical `FormatBlank` plan: same identity, capacity
/// and classification. Removal, duplication, resizing or reclassification of
/// the target after confirmation all invalidate it.
///
/// The confirmation is consumed, so one consent authorises at most one
/// execution, even against a stale inventory that still lists the disk as
/// blank. `Confirmation` is neither `Clone` nor `Copy`:
///
/// ```compile_fail,E0382
/// use install_plan::{execute_allowed, Confirmation, DiskEntry};
/// fn twice(inventory: &[DiskEntry], consent: Confirmation) {
///     execute_allowed(inventory, consent);
///     execute_allowed(inventory, consent); // use of moved value
/// }
/// ```
pub fn execute_allowed(inventory_now: &[DiskEntry], confirmation: Confirmation) -> bool {
    let confirmed = confirmation.plan;
    confirmed.action == Action::FormatBlank
        && plan(inventory_now, &confirmed.target.identity) == Some(confirmed)
}

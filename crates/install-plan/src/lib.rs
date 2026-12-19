#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! Installation plans over a read-only disk
//! inventory (IN-01 and IN-02 of the installer specification, and the
//! VM-level storage rules of FR-O08). The caller provides read access and
//! a stable target identity. There is no disk mutation API.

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

/// Check an unclassified target for a blank installation plan. Bind the
/// reader to the same stable, full target as the identity and capacity.
/// Use [`revalidate_target`] to repeat the scan against an open handle.
///
/// The reader returns the exact byte count or `None` on error or cancellation.
/// Stop on the first inconclusive sector. Nonzero bytes rule out a blank
/// target but cannot identify its format. Leave that to the volume detector.
pub fn scan_for_blank(
    identity: DiskIdentity,
    capacity_sectors: u64,
    mut read: impl FnMut(u64, &mut [u8; 512]) -> Option<usize>,
) -> DiskEntry {
    let blank = capacity_sectors != 0
        && (0..capacity_sectors).all(|sector| {
            // A partial fill must not inherit zeros from the preceding read.
            let mut bytes = [0xff; 512];
            read(sector, &mut bytes) == Some(bytes.len()) && bytes == [0; 512]
        });
    DiskEntry {
        identity,
        capacity_sectors,
        classification: if blank {
            Classification::Blank
        } else {
            Classification::Unknown
        },
    }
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
/// This checks only inventory data. Use [`revalidate_target`] to check the
/// actual device as well.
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

/// A read-only view of one open device. The identity must distinguish media
/// replacements, including reconnection at the same path. Return `None` if
/// the binding is lost or cannot be verified.
pub trait ReadOnlyTarget {
    /// Current identity and whole-device capacity in 512-byte sectors.
    fn binding(&self) -> Option<(DiskIdentity, u64)>;

    /// Read from that device under the byte-count contract of `scan_for_blank`.
    fn read_sector(&mut self, sector: u64, out: &mut [u8; 512]) -> Option<usize>;
}

/// Recheck consent against the current inventory and the actual open handle.
/// Return that same handle only after a fresh blank scan with unchanged binding.
/// The caller must keep the binding stable through use and never reopen by path.
pub fn revalidate_target<T: ReadOnlyTarget>(
    inventory_now: &[DiskEntry],
    confirmation: Confirmation,
    mut target: T,
) -> Option<T> {
    let entry = confirmation.plan.target;
    let expected = (entry.identity, entry.capacity_sectors);
    if !execute_allowed(inventory_now, confirmation) || target.binding()? != expected {
        return None;
    }
    let scanned = scan_for_blank(entry.identity, entry.capacity_sectors, |sector, out| {
        target.read_sector(sector, out)
    });
    (scanned == entry && target.binding()? == expected).then_some(target)
}

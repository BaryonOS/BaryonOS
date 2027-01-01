#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! Installation plans over a read-only disk inventory (IN-01 and IN-02 of the
//! installer specification, and the VM-level storage rules of FR-O08), and the
//! installation on the disk of a confirmed plan. The caller provides access to the
//! disk and a stable identity of it. Nothing writes to a disk without [`Approved`],
//! which only [`revalidate_target`] makes.

mod layout;
pub mod parts;
#[cfg(test)]
mod power_cuts;
pub mod wire;
mod write;

pub use layout::{
    packed, pieces, table_guid, Ids, Medium, Part, FIRMWARE_SECTORS, INBOX, MIN_DATA_SECTORS,
    MIN_TARGET_SECTORS, RECOVERY_INBOX, STORE_SECTORS, TOKEN_MAGIC,
};
pub use write::{install, Failure, Left, Progress, Stage, Stopped, WritableTarget};

/// The licence that a person accepts before a disk is chosen: one paragraph on each line,
/// `# ` before a heading. The installed disk names it by its version and SHA-256.
pub const LICENCE: &str = include_str!("../licence/public-preview.txt");
pub(crate) const LICENCE_VERSION: &str = "0.1-draft";
pub(crate) const LICENCE_SHA256: [u8; 32] = [
    0x42, 0xc2, 0xdb, 0xa6, 0x1d, 0x77, 0x12, 0x42, 0x71, 0x12, 0xfb, 0x0c, 0x25, 0x42, 0x07, 0x7a,
    0xc4, 0xb4, 0xf8, 0x8c, 0x02, 0x78, 0xf7, 0x9e, 0xb5, 0x20, 0x31, 0xb5, 0x9d, 0x0d, 0x2d, 0x9a,
];
const _: () = assert!(LICENCE_VERSION.len() <= 16);

pub const SECTOR: usize = 512;
/// Most sectors in one WRITE or medium READ; also the default target READ.
pub const CHUNK: usize = 8;

/// Longest accepted target identity, in bytes.
pub const MAX_IDENTITY: usize = 64;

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
    /// Every sector that the scan reads is zero.
    Blank,
    /// Each of those bytes is zero or what the installation from this medium writes there,
    /// and the partition table is not complete: a power cut stopped it. The disk
    /// is still free. The complete reading does not recognise a copy that another
    /// version of the medium began.
    ///
    /// Also a complete installation, of any version, that never ran: it has its token,
    /// its own partition table, and nothing outside the copy. Its first start removes
    /// the token before any system can run.
    Interrupted,
    /// A recognised Baryon OS volume of the given format version.
    BaryonVolume { version: u32 },
    /// Readable, non-zero content that is not a Baryon OS volume.
    Foreign,
    /// A Baryon OS volume marker whose structure does not validate.
    Corrupt,
    /// The scan could not read the target, or cannot say what it holds: also an
    /// installation that ever ran.
    Unknown,
}

/// One target of a read-only inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskEntry {
    pub identity: DiskIdentity,
    pub capacity_sectors: u64,
    pub classification: Classification,
}

/// A short look for the list of disks: the first and the last MiB. A disk that is
/// `Blank` or `Interrupted` here can still hold content in between; only the complete
/// reading of [`revalidate_target`] tells, and this look offers such a disk again. Any other content is `Unknown`: this cannot
/// identify its format. Leave that to the volume detector. `None` when the disk has no
/// identity, or another one after the look.
pub fn scan<T: ReadOnlyTarget, M: Medium>(target: &mut T, medium: &mut M) -> Option<DiskEntry> {
    let (identity, capacity_sectors) = target.binding()?;
    let ends = layout::ends(capacity_sectors);
    let found = layout::classify(capacity_sectors, ends, target, medium, |_| true);
    (target.binding()? == (identity, capacity_sectors)).then_some(DiskEntry {
        identity,
        capacity_sectors,
        classification: found.unwrap_or(Classification::Unknown),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Anything but `Blank` and `Interrupted`. Migration and erasure need an owner decision and
    /// are deliberately not offered by this model.
    NotBlank,
    /// Empty, but smaller than `MIN_TARGET_SECTORS`.
    TooSmall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Install on a disk without content of its own.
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
        Classification::Blank | Classification::Interrupted
            if entry.capacity_sectors >= MIN_TARGET_SECTORS =>
        {
            Action::FormatBlank
        }
        Classification::Blank | Classification::Interrupted => Action::Refuse(Refusal::TooSmall),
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
    /// A device whose logical sectors are not 512 bytes must return `None`:
    /// every address here counts 512-byte sectors, so on 4,096-byte sectors
    /// the firmware would not find the table that a `Complete` run wrote.
    fn binding(&self) -> Option<(DiskIdentity, u64)>;

    /// Largest supported bulk READ in bytes; this grants no write permission.
    /// Values below 8192 retain the default; larger values are capped at 8192.
    fn read_limit(&self) -> usize {
        CHUNK * SECTOR
    }

    /// Most sectors of one [`Self::zero`]; 0: the target has no such question.
    fn zero_limit(&self) -> u64 {
        0
    }

    /// Whether `count` sectors from `first` on hold only zero, without their bytes. `count` is a
    /// multiple of 8 and at most [`Self::zero_limit`]. `None` on error. `Some(true)` must mean
    /// what a complete read of these sectors would have shown.
    fn zero(&mut self, _first: u64, _count: u64) -> Option<bool> {
        None
    }

    /// Read whole sectors, up to the supported bulk limit, from `first` on.
    /// Large requests are exactly 8192 bytes; shorter requests remain at most 4096.
    /// The exact byte count,
    /// or `None` on error.
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize>;
}

/// A disk whose installation was confirmed and that was still the same, without
/// content of its own, a moment ago. Only [`install`] can use it.
#[derive(Debug)]
pub struct Approved<T> {
    target: T,
    entry: DiskEntry,
}

/// Recheck consent against the current inventory and the actual open handle, and read
/// that disk completely. Nothing is written. The caller must keep the binding stable
/// through use and never reopen by path. `go_on` is that of [`install`].
pub fn revalidate_target<T: ReadOnlyTarget, M: Medium>(
    inventory_now: &[DiskEntry],
    confirmation: Confirmation,
    mut target: T,
    medium: &mut M,
    mut go_on: impl FnMut(Progress) -> bool,
) -> Result<Approved<T>, Failure> {
    let entry = confirmation.plan.target;
    let total = entry.capacity_sectors;
    let expected = Some((entry.identity, total));
    if !execute_allowed(inventory_now, confirmation) || target.binding() != expected {
        return Err(Failure::Changed);
    }
    let found = layout::classify(total, [0..total, 0..0], &mut target, medium, |done| {
        go_on(Progress {
            stage: Stage::Scan,
            done,
            total,
        })
    });
    if target.binding() != expected {
        return Err(Failure::Changed);
    }
    let classification = found?;
    match classification {
        Classification::Blank | Classification::Interrupted => Ok(Approved {
            target,
            entry: DiskEntry {
                classification,
                ..entry
            },
        }),
        _ => Err(Failure::NotBlank),
    }
}

//! The boot disk, an extension of the BootInfo page: the ranges of the update store and the
//! data volume, where the disk is, also behind PCI bridges, and which disk it is (issues 1623
//! and 1755).
//!
//! The product loader takes all of it from the firmware and the disk. Every other loader
//! leaves these bytes zero, which reads as [`BootDisk::Unavailable`]. Any other doubt, also
//! version 1 of this record, reads as [`BootDisk::Rejected`] and never as unavailable: without
//! a record the kernel uses absolute sectors, and those would reach the partition table of a
//! shared disk.
use crate::{
    disk::{Range, DISK_OFFSET, KERNEL_SLOT, MIN_DATA_SECTORS, MIN_STORE_SECTORS},
    PAGE_SIZE,
};
use core::fmt;

/// Bytes of the record, at [`DISK_OFFSET`].
pub const BOOT_DISK_SIZE: usize = 88;
const MAGIC: [u8; 8] = *b"BOSDISK\0";
const VERSION: u16 = 2;
const _: () = assert!(DISK_OFFSET + BOOT_DISK_SIZE as u64 <= PAGE_SIZE);

/// Optional 16-byte identifier for a new volume, after the installation medium record.
/// It is public, grants no authority and is all zero when unavailable.
#[cfg(not(feature = "smp-legacy-wire"))]
pub const VOLUME_ID_OFFSET: u64 = crate::medium::MEDIUM_OFFSET + crate::medium::MEDIUM_SIZE as u64;
#[cfg(not(feature = "smp-legacy-wire"))]
const _: () = assert!(VOLUME_ID_OFFSET + 16 <= PAGE_SIZE);

/// Bytes of the sectors that a [`Range`] counts, whatever the disk uses.
const SECTOR: u64 = 512;
/// Least bytes that a partition table keeps for its entries. The ranges come from the firmware,
/// which checks the entries and their checksum; the loader itself checks only the header.
const TABLE: u64 = 16_384;

/// Where the disk is: `device << 3 | function` of each bridge from the first root bus, and
/// then of the disk itself. This is a place and not an identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Path {
    steps: [u8; Self::MAX],
    count: u8,
}

impl Path {
    /// Most steps, as in `pci_core::bridge`.
    pub const MAX: usize = 8;

    /// `None` without a step or with more than [`Self::MAX`].
    pub fn new(steps: &[u8]) -> Option<Self> {
        let mut path = Self {
            steps: [0; Self::MAX],
            count: u8::try_from(steps.len()).ok()?,
        };
        path.steps.get_mut(..steps.len())?.copy_from_slice(steps);
        (!steps.is_empty()).then_some(path)
    }

    pub fn steps(&self) -> &[u8] {
        &self.steps[..usize::from(self.count)]
    }
}

/// The driver that the disk needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Only directly on the first root bus.
    Virtio,
    Nvme {
        namespace: u32,
    },
}

/// Place and kind of the disk with this device path of the firmware, without its end node.
/// `None` for every other kind of path, which makes the record [`BootDisk::Rejected`]. The
/// path may hold an identifier of the namespace; that is not returned.
///
/// Pass only the path of the Block I/O protocol of a whole disk. `Virtio` stands for any
/// function without a node behind it, also the NVMe controller itself, and unit 0 is taken
/// for root bus 0. The kernel checks both: it looks at the class of the function that it finds
/// at this place, and at the identity of the disk.
pub fn locate(path: &[u8]) -> Option<(Path, Kind)> {
    // An ACPI node, PNP0A03 or PNP0A08 with UID 0: the first root bus.
    let [2, 1, 12, 0, 0xd0, 0x41, 0x03 | 0x08, 0x0a, 0, 0, 0, 0, nodes @ ..] = path else {
        return None;
    };
    let mut rest = nodes;
    let mut steps = [0; Path::MAX];
    let mut count = 0;
    while let [1, 1, 6, 0, function @ 0..8, device @ 0..32, more @ ..] = rest {
        *steps.get_mut(count)? = device << 3 | function;
        count += 1;
        rest = more;
    }
    let kind = match *rest {
        [] => Kind::Virtio,
        // A messaging node of 16 bytes: the namespace and its 8-byte identifier.
        [3, 23, 16, 0, a, b, c, d, _, _, _, _, _, _, _, _] => Kind::Nvme {
            namespace: u32::from_le_bytes([a, b, c, d]),
        },
        _ => return None,
    };
    let path = Path::new(&steps[..count])?;
    drives(path, kind).then_some((path, kind))
}

/// The last bus of the first root bus, from the `resources` that the firmware gives for it: QWORD
/// address space descriptors with their end tag (UEFI 2.11, section 14.2, `Configuration`).
/// 0, so that no bridge is followed, unless exactly one bus range starts at 0 and agrees with
/// its own length. The caller checks that they belong to PCI segment 0.
pub fn last_bus(resources: &[u8]) -> u8 {
    let mut rest = resources;
    let mut found = None;
    loop {
        match rest {
            [0x8a, 0x2b, 0, kind, ..] if rest.len() >= DESCRIPTOR => {
                let word = |at: usize| u64::from_le_bytes(rest[at..at + 8].try_into().unwrap());
                let (first, last, length) = (word(14), word(22), word(38));
                if *kind == 2 {
                    let whole = first == 0 && last.checked_add(1) == Some(length);
                    let Ok(last) = u8::try_from(last) else {
                        return 0;
                    };
                    if !whole || found.replace(last).is_some() {
                        return 0;
                    }
                }
                rest = &rest[DESCRIPTOR..];
            }
            [0x79, _] => return found.unwrap_or(0),
            _ => return 0,
        }
    }
}
/// Bytes of one descriptor for [`last_bus`].
pub const DESCRIPTOR: usize = 46;

/// The kernel has a driver for this kind of disk at this place.
fn drives(path: Path, kind: Kind) -> bool {
    match kind {
        Kind::Virtio => path.count == 1,
        // 0 names no namespace and the highest value names all of them.
        Kind::Nvme { namespace } => !matches!(namespace, 0 | u32::MAX),
    }
}

/// The identifier of the disk in its partition table. It identifies a computer: it must never
/// reach a log or the serial port, so its bytes stay in the boot and installer records.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid([u8; 16]);

impl Guid {
    /// `None` for zeros, which identify nothing.
    pub fn new(bytes: [u8; 16]) -> Option<Self> {
        (bytes != [0; 16]).then_some(Self(bytes))
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Guid")
    }
}

/// What the kernel compares with the disk itself before the first write, and again after a
/// reset. Every value there comes from the disk and none from the record. It does not tell two
/// copies of one disk apart: the loader refuses a disk when it sees another one with the same
/// answer (issue 1755).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    /// Bytes of one logical sector: 512 or 4096.
    pub sector_bytes: u32,
    /// The size of the disk in those logical sectors, for every kind of disk. A virtio device
    /// reports its size in units of 512 bytes, so whoever reads it there converts it first.
    pub sectors: u64,
    pub guid: Guid,
}

impl Identity {
    /// Compare a live disk with the boot record. Capacity counts 512-byte units.
    /// The primary GPT header must fill one logical sector of the reported size.
    pub fn matches_disk(&self, sector_bytes: u32, capacity: u64, header: &[u8]) -> bool {
        self.sector_bytes == sector_bytes
            && self.size() == Some(capacity)
            && header.len() == sector_bytes as usize
            && crate::gpt::disk_guid(header, self.sectors) == Ok(Some(self.guid))
    }

    /// The range of a partition from its table, which counts logical sectors. `None` for a
    /// sector size that is not supported.
    pub fn range(&self, first: u64, count: u64) -> Option<Range> {
        if !matches!(self.sector_bytes, 512 | 4096) {
            return None;
        }
        let unit = u64::from(self.sector_bytes) / SECTOR;
        Some(Range {
            first: first.checked_mul(unit)?,
            count: count.checked_mul(unit)?,
        })
    }

    /// The size of the disk in sectors of 512 bytes, as [`Range`] counts them.
    pub fn size(&self) -> Option<u64> {
        self.range(0, self.sectors).map(|range| range.count)
    }

    /// Both ranges are whole logical sectors between the partition tables, are large enough
    /// and share nothing.
    fn fits(&self, store: Range, other: Range, minimum: u64) -> bool {
        if !matches!(self.sector_bytes, 512 | 4096) {
            return false;
        }
        let bytes = u64::from(self.sector_bytes);
        let Some(size) = self.size() else {
            return false;
        };
        // The table ends the disk too, there without the protective MBR.
        let backup = (bytes + TABLE) / SECTOR;
        let first = bytes / SECTOR + backup;
        let inside = |range: Range, minimum: u64| {
            range.first >= first
                && range.count >= minimum
                && range.first.is_multiple_of(bytes / SECTOR)
                && range.count.is_multiple_of(bytes / SECTOR)
                && range
                    .end()
                    .is_some_and(|end| end <= size.saturating_sub(backup))
        };
        inside(store, MIN_STORE_SECTORS) && inside(other, minimum) && !store.overlaps(other)
    }
}

/// One disk: where it is, what drives it and which one it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drive {
    pub path: Path,
    pub kind: Kind,
    pub identity: Identity,
}

impl Drive {
    /// `device << 3 | function` on the first root bus of a virtio disk.
    pub fn virtio_slot(&self) -> Option<u8> {
        match (self.kind, self.path.steps()) {
            (Kind::Virtio, &[slot]) => Some(slot),
            _ => None,
        }
    }

    /// There is a driver, and at least one bus for each bridge in the path.
    fn reachable(&self, last_bus: u8) -> bool {
        drives(self.path, self.kind) && self.path.count <= last_bus.saturating_add(1)
    }
}

/// The record; the state byte is 0, 1, 3 and 2 in the order of this list. Every [`Range`]
/// counts sectors of 512 bytes, also on a disk with larger ones: see [`Identity::range`].
/// The kernel uses only a value from [`BootDisk::decode`], which has passed every check.
///
/// `last_bus` is the last bus number of the first root bus, from the firmware description of
/// that root. The kernel follows no bridge beyond it; 0 means none at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootDisk {
    /// The store is not in a partition: a separate drive for each purpose. The kernel then
    /// uses absolute sectors of the virtio disk at [`KERNEL_SLOT`] and of no other, so the
    /// loader gives this answer only when neither that disk nor the disk of the store has a
    /// partition.
    Unavailable,
    /// The system starts from `drive`, which also holds the volume.
    Captured {
        store: Range,
        data: Range,
        drive: Drive,
        last_bus: u8,
    },
    /// The loader read this medium through the firmware. Keep the route when
    /// known to exclude its controller before attempting target discovery.
    Installer {
        store: Range,
        firmware: Range,
        identity: Identity,
        route: Option<(Path, Kind)>,
        last_bus: u8,
    },
    /// The ranges, the disk or the absence of partitions cannot be trusted.
    Rejected,
}

impl BootDisk {
    /// `Captured` only when every check passes.
    pub fn new(store: Range, data: Range, drive: Drive, last_bus: u8) -> Self {
        if !drive.reachable(last_bus) || !drive.identity.fits(store, data, MIN_DATA_SECTORS) {
            return Self::Rejected;
        }
        Self::Captured {
            store,
            data,
            drive,
            last_bus,
        }
    }

    /// The record of a start from an installation medium. A virtio disk at [`KERNEL_SLOT`] is
    /// the one that is installed to, so a medium there is refused. The kernel itself compares any
    /// other disk to install to with `drive`.
    pub fn installer(store: Range, firmware: Range, drive: Drive, last_bus: u8) -> Self {
        let target = drive.kind == Kind::Virtio && drive.path.steps() == [KERNEL_SLOT];
        if target || !drive.reachable(last_bus) {
            return Self::Rejected;
        }
        Self::medium(
            store,
            firmware,
            drive.identity,
            Some((drive.path, drive.kind)),
            last_bus,
        )
    }

    /// The firmware can read a partition even without a native storage driver.
    pub fn firmware_medium(
        store: Range,
        firmware: Range,
        identity: Identity,
        last_bus: u8,
    ) -> Self {
        Self::medium(store, firmware, identity, None, last_bus)
    }

    fn medium(
        store: Range,
        firmware: Range,
        identity: Identity,
        route: Option<(Path, Kind)>,
        last_bus: u8,
    ) -> Self {
        if !identity.fits(store, firmware, 1) {
            return Self::Rejected;
        }
        Self::Installer {
            store,
            firmware,
            identity,
            route,
            last_bus,
        }
    }

    /// Only the installer receives the source GUID, for comparison with the target.
    pub fn medium_guid(self) -> Option<[u8; 16]> {
        match self {
            Self::Installer { identity, .. } => Some(identity.guid.0),
            _ => None,
        }
    }

    /// The only disk that may hold the volume of this start. `None`: there is no volume.
    pub fn volume_disk(&self) -> Option<(Path, Kind)> {
        match *self {
            Self::Unavailable => Some((Path::new(&[KERNEL_SLOT])?, Kind::Virtio)),
            Self::Captured { drive, .. } => Some((drive.path, drive.kind)),
            _ => None,
        }
    }

    /// The entire data partition in 512-byte sectors when the kernel confirms
    /// the exact recorded drive and the partition holds at least `needed` sectors.
    /// With no boot record and no partition table, return only `needed` sectors at zero.
    /// A failed read or damaged table must never be reported as `found = None`.
    pub fn volume_range(&self, found: Option<Drive>, needed: u64) -> Option<Range> {
        match *self {
            Self::Unavailable if found.is_none() => Some(Range {
                first: 0,
                count: needed,
            }),
            Self::Captured { data, drive, .. } if found == Some(drive) && needed <= data.count => {
                Some(data)
            }
            _ => None,
        }
    }

    /// The first 512-byte sector of [`Self::volume_range`] on [`Self::volume_disk`].
    pub fn volume_start(&self, found: Option<Drive>, needed: u64) -> Option<u64> {
        self.volume_range(found, needed).map(|data| data.first)
    }

    /// As [`Self::volume_start`], for the slot and the size in sectors of 512 bytes of a virtio
    /// disk that works.
    // shortcut: does not compare the GUID, and passes `None` for an `Unavailable` record
    // without a reading of the disk, as before this record. Use `volume_start` when the kernel
    // reads the partition table of its virtio disk (issue 1755).
    pub fn virtio_start(&self, device: Option<(u8, u64)>, needed: u64) -> Option<u64> {
        let found = match *self {
            Self::Captured { drive, .. } => Some(drive).filter(|drive| {
                let place = device.map(|(slot, _)| slot);
                drive.virtio_slot() == place && drive.identity.size() == device.map(|(_, n)| n)
            }),
            _ => None,
        };
        self.volume_start(found, needed)
    }

    /// The exact bytes that the loader writes at [`DISK_OFFSET`].
    pub fn to_bytes(&self) -> [u8; BOOT_DISK_SIZE] {
        let (state, content) = match *self {
            Self::Unavailable => (0, None),
            Self::Captured {
                store,
                data,
                drive,
                last_bus,
            } => (
                1,
                Some((
                    store,
                    data,
                    drive.identity,
                    Some((drive.path, drive.kind)),
                    last_bus,
                )),
            ),
            Self::Rejected => (2, None),
            Self::Installer {
                store,
                firmware,
                identity,
                route,
                last_bus,
            } => (3, Some((store, firmware, identity, route, last_bus))),
        };
        let mut b = [0; BOOT_DISK_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..10].copy_from_slice(&VERSION.to_le_bytes());
        b[10..12].copy_from_slice(&(BOOT_DISK_SIZE as u16).to_le_bytes());
        b[12] = state;
        let Some((store, other, identity, route, last_bus)) = content else {
            return b;
        };
        b[15] = last_bus;
        if let Some((path, kind)) = route {
            let (kind, namespace) = match kind {
                Kind::Virtio => (1, 0),
                Kind::Nvme { namespace } => (2, namespace),
            };
            b[13] = kind;
            b[14] = path.count;
            b[16..24].copy_from_slice(&path.steps);
            b[24..28].copy_from_slice(&namespace.to_le_bytes());
        }
        b[28..32].copy_from_slice(&identity.sector_bytes.to_le_bytes());
        b[32..48].copy_from_slice(&identity.guid.0);
        let words = [
            identity.sectors,
            store.first,
            store.count,
            other.first,
            other.count,
        ];
        for (to, word) in b[48..].as_chunks_mut::<8>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
        b
    }

    /// Validates a local copy of the record, all checks of the constructors included.
    pub fn decode(b: &[u8; BOOT_DISK_SIZE]) -> Self {
        if *b == [0; BOOT_DISK_SIZE] || *b == Self::Unavailable.to_bytes() {
            return Self::Unavailable;
        }
        // Whatever this misreads, such as an unused step, gives other bytes below.
        match Self::read(b) {
            Some(disk) if disk.to_bytes() == *b => disk,
            _ => Self::Rejected,
        }
    }

    fn read(b: &[u8; BOOT_DISK_SIZE]) -> Option<Self> {
        let half = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let word = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let range = |at: usize| Range {
            first: word(at),
            count: word(at + 8),
        };
        let identity = Identity {
            sector_bytes: half(28),
            sectors: word(48),
            guid: Guid::new(b[32..48].try_into().unwrap())?,
        };
        if b[12] == 3 && b[13] == 0 {
            return Some(Self::firmware_medium(range(56), range(72), identity, b[15]));
        }
        let drive = Drive {
            path: Path::new(b[16..24].get(..usize::from(b[14]))?)?,
            kind: match b[13] {
                1 => Kind::Virtio,
                2 => Kind::Nvme {
                    namespace: half(24),
                },
                _ => return None,
            },
            identity,
        };
        let make = if b[12] == 3 {
            Self::installer
        } else {
            Self::new
        };
        Some(make(range(56), range(72), drive, b[15]))
    }
}

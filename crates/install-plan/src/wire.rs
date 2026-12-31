//! The messages between the installer screen, init and the service that writes.
//!
//! Every message has one length and one spelling: `decode` refuses an unknown
//! value, a byte that should be zero, and a list that cannot be complete.
//! No message gives a right. `Install` only names the disk; the kernel must
//! compare that identity itself before anything may be written.
use crate::{
    Classification, DiskEntry, DiskIdentity, Failure, Left, Progress, Stage, Stopped, MAX_IDENTITY,
};

pub const LEN: usize = 128;
/// The largest list of disks. A service that finds more sends `TooMany`.
pub const MAX_DISKS: u8 = 32;

/// What a disk is called on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name {
    len: usize,
    bytes: [u8; Self::MAX],
}
impl Name {
    pub const MAX: usize = 24;

    /// `None` for an empty or long name, or one that can look like another name:
    /// with a character outside visible ASCII or a space too many. Also for one
    /// that ends in a bracket: the screen puts a number in brackets behind the
    /// name when two disks have the same one.
    pub fn new(name: &str) -> Option<Self> {
        if name.trim() != name
            || name.is_empty()
            || name.len() > Self::MAX
            || name.contains(|c: char| c != ' ' && !c.is_ascii_graphic())
            || name.split(' ').any(str::is_empty)
            || name.ends_with(')')
        {
            return None;
        }
        let mut bytes = [0; Self::MAX];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        Some(Self {
            len: name.len(),
            bytes,
        })
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

/// One disk of the list, whether it can be used or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drive {
    pub name: Name,
    pub capacity_sectors: u64,
    /// The installer runs from this disk.
    pub medium: bool,
    /// `None`: no unique identity, or it does not read. With an entry, its capacity
    /// is that of the disk.
    pub entry: Option<DiskEntry>,
}

/// The place of a disk in one list. A list counts when all its places are there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub list: u32,
    pub index: u8,
    pub total: u8,
}

/// Kernel refusal, outside the range of loader registration reasons.
pub const SECTOR_SIZE: u8 = 128;

/// Why nothing can be installed in this start of the computer. The codes are those of issue
/// 1854, and a code never changes its meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cannot {
    Unknown,
    /// The firmware offers no TPM 2.0.
    NoChip,
    /// This computer has a finished registration.
    Installed,
    /// The TPM holds records of another installation.
    Records,
    /// The TPM takes no records, or does not prove its key.
    Chip,
    Firmware,
    /// The medium has no release that may be installed here.
    Medium,
    NoDrive,
    SectorSize,
    /// The drive list contains only the installation drive and matching copies.
    MatchingMedia,
    /// The TPM cannot make the key that Baryon OS needs (issue 2351).
    ChipOld,
    /// The TPM is locked out, or does not limit wrong attempts enough.
    ChipLimits,
    /// The TPM makes keys that can be broken (CVE-2017-15361).
    ChipWeak,
}
impl Cannot {
    /// From the loader registration reason or a kernel refusal.
    pub fn from_reason(reason: u8) -> Self {
        match reason {
            1 => Self::NoChip,
            2 | 3 => Self::Firmware,
            4 => Self::Installed,
            5 => Self::Records,
            6 | 7 => Self::Medium,
            9 | 10 => Self::Chip,
            11 => Self::ChipOld,
            12 => Self::ChipLimits,
            13 => Self::ChipWeak,
            SECTOR_SIZE => Self::SectorSize,
            _ => Self::Unknown,
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Self::Unknown => "C0",
            Self::NoChip => "C1",
            Self::Installed => "C2",
            Self::Records => "C3",
            Self::Chip => "C4",
            Self::Firmware => "C5",
            Self::Medium => "C6",
            Self::ChipOld => "C7",
            Self::ChipLimits => "C8",
            Self::ChipWeak => "C9",
            Self::NoDrive => "D1",
            Self::SectorSize => "D2",
            Self::MatchingMedia => "D3",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// A message is made, encoded and gone.
#[allow(clippy::large_enum_variant)]
pub enum Message {
    /// Screen to service: make a new list.
    Look,
    /// Screen to service: stop the work.
    Stop,
    /// Screen to init: the person agreed to install on this disk.
    Install(DiskIdentity),
    /// Init to screen: the right to write was not given, so nothing was written.
    Refused,
    /// Service to screen: there is no disk; the number of the list.
    NoDrives(u32),
    /// Service to screen: there are more than `MAX_DISKS`; the number of the list.
    TooMany(u32),
    Drive(Place, Drive),
    /// Service to screen, in the place of a list: nothing can be installed in this start.
    /// The loader or kernel refusal number, or zero when unknown.
    Cannot(u8),
    /// `total` is never 0, and `done` is never more.
    Working(Progress),
    Stopped(Stopped),
    Complete,
}

struct Out {
    bytes: [u8; LEN],
    at: usize,
}
impl Out {
    fn put(&mut self, bytes: &[u8]) {
        self.bytes[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }
    fn identity(&mut self, identity: &DiskIdentity) {
        let own = identity.as_bytes();
        let mut bytes = [0; MAX_IDENTITY];
        bytes[..own.len()].copy_from_slice(own);
        self.put(&[own.len() as u8]);
        self.put(&bytes);
    }
}

struct In<'a>(&'a [u8]);
impl In<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (own, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*own)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take().map(|[byte]| byte)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }
    fn identity(&mut self) -> Option<DiskIdentity> {
        let len = usize::from(self.byte()?);
        let bytes: [u8; MAX_IDENTITY] = self.take()?;
        DiskIdentity::new(bytes.get(..len)?)
    }
}

impl Message {
    pub fn encode(&self) -> [u8; LEN] {
        let mut out = Out {
            bytes: [0; LEN],
            at: 0,
        };
        match self {
            Self::Look => out.put(&[1]),
            Self::Stop => out.put(&[2]),
            Self::Install(identity) => {
                out.put(&[3]);
                out.identity(identity);
            }
            Self::Refused => out.put(&[4]),
            Self::NoDrives(list) => {
                out.put(&[5]);
                out.put(&list.to_le_bytes());
            }
            Self::Drive(place, drive) => {
                out.put(&[6]);
                out.put(&place.list.to_le_bytes());
                out.put(&[place.index, place.total, drive.medium.into()]);
                out.put(&[drive.name.len as u8]);
                out.put(&drive.name.bytes);
                let capacity = drive
                    .entry
                    .map_or(drive.capacity_sectors, |entry| entry.capacity_sectors);
                out.put(&capacity.to_le_bytes());
                if let Some(entry) = drive.entry {
                    let (kind, version) = match entry.classification {
                        Classification::Blank => (1, 0),
                        Classification::Interrupted => (2, 0),
                        Classification::BaryonVolume { version } => (3, version),
                        Classification::Foreign => (4, 0),
                        Classification::Corrupt => (5, 0),
                        Classification::Unknown => (6, 0),
                    };
                    out.put(&[kind]);
                    out.put(&version.to_le_bytes());
                    out.identity(&entry.identity);
                }
            }
            Self::Working(progress) => {
                let stage = match progress.stage {
                    Stage::Scan => 1,
                    Stage::Write => 2,
                    Stage::Check => 3,
                    Stage::Finish => 4,
                };
                out.put(&[7, stage]);
                out.put(&progress.done.to_le_bytes());
                out.put(&progress.total.to_le_bytes());
            }
            Self::Stopped(stopped) => {
                let why = match stopped.why {
                    Failure::Changed => 1,
                    Failure::Medium => 2,
                    Failure::Disk => 3,
                    Failure::Differs => 4,
                    Failure::NotBlank => 5,
                    Failure::Cancelled => 6,
                };
                let left = match stopped.left {
                    Left::Unchanged => 1,
                    Left::Incomplete => 2,
                    Left::Unclear => 3,
                };
                out.put(&[8, why, left]);
            }
            Self::Complete => out.put(&[9]),
            Self::TooMany(list) => {
                out.put(&[10]);
                out.put(&list.to_le_bytes());
            }
            Self::Cannot(reason) => out.put(&[11, *reason]),
        }
        out.bytes
    }

    /// `None` for every message that `encode` does not make.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut read = In(bytes);
        let message = match read.byte()? {
            1 => Self::Look,
            2 => Self::Stop,
            3 => Self::Install(read.identity()?),
            4 => Self::Refused,
            5 => Self::NoDrives(read.u32()?),
            6 => {
                let place = Place {
                    list: read.u32()?,
                    index: read.byte()?,
                    total: read.byte()?,
                };
                if place.index >= place.total || place.total > MAX_DISKS {
                    return None;
                }
                let medium = read.byte()? == 1;
                let len = usize::from(read.byte()?);
                let name: [u8; Name::MAX] = read.take()?;
                let name = Name::new(core::str::from_utf8(name.get(..len)?).ok()?)?;
                let capacity_sectors = read.u64()?;
                let (kind, version) = (read.byte()?, read.u32()?);
                let classification = match kind {
                    0 => None,
                    1 => Some(Classification::Blank),
                    2 => Some(Classification::Interrupted),
                    3 => Some(Classification::BaryonVolume { version }),
                    4 => Some(Classification::Foreign),
                    5 => Some(Classification::Corrupt),
                    6 => Some(Classification::Unknown),
                    _ => return None,
                };
                let entry = match classification {
                    Some(classification) => Some(DiskEntry {
                        identity: read.identity()?,
                        capacity_sectors,
                        classification,
                    }),
                    None => None,
                };
                Self::Drive(
                    place,
                    Drive {
                        name,
                        capacity_sectors,
                        medium,
                        entry,
                    },
                )
            }
            7 => Self::Working(Progress {
                stage: match read.byte()? {
                    1 => Stage::Scan,
                    2 => Stage::Write,
                    3 => Stage::Check,
                    4 => Stage::Finish,
                    _ => return None,
                },
                done: read.u64()?,
                total: read.u64()?,
            }),
            8 => Self::Stopped(Stopped {
                why: match read.byte()? {
                    1 => Failure::Changed,
                    2 => Failure::Medium,
                    3 => Failure::Disk,
                    4 => Failure::Differs,
                    5 => Failure::NotBlank,
                    6 => Failure::Cancelled,
                    _ => return None,
                },
                left: match read.byte()? {
                    1 => Left::Unchanged,
                    2 => Left::Incomplete,
                    3 => Left::Unclear,
                    _ => return None,
                },
            }),
            9 => Self::Complete,
            10 => Self::TooMany(read.u32()?),
            11 => Self::Cannot(read.byte()?),
            _ => return None,
        };
        if matches!(message, Self::Working(p) if p.total == 0 || p.done > p.total) {
            return None;
        }
        // One spelling: the length, the unused bytes and every flag.
        (message.encode() == bytes).then_some(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn drive(entry: Option<DiskEntry>) -> Message {
        let place = Place {
            list: 7,
            index: 2,
            total: 3,
        };
        let drive = Drive {
            name: Name::new("Schijf in dit apparaat").unwrap(),
            capacity_sectors: 1 << 40,
            medium: false,
            entry,
        };
        Message::Drive(place, drive)
    }
    fn every_message() -> Vec<Message> {
        let identity = DiskIdentity::new(&[0xa5; MAX_IDENTITY]).unwrap();
        let mut all = std::vec![
            Message::Look,
            Message::Stop,
            Message::Install(identity),
            Message::Install(DiskIdentity::new(&[0]).unwrap()),
            Message::Refused,
            Message::NoDrives(u32::MAX),
            Message::TooMany(u32::MAX),
            Message::Cannot(0),
            Message::Cannot(u8::MAX),
            Message::Complete,
            drive(None),
        ];
        for classification in [
            Classification::Blank,
            Classification::Interrupted,
            Classification::BaryonVolume { version: u32::MAX },
            Classification::Foreign,
            Classification::Corrupt,
            Classification::Unknown,
        ] {
            all.push(drive(Some(DiskEntry {
                identity,
                capacity_sectors: 1 << 40,
                classification,
            })));
        }
        for stage in [Stage::Scan, Stage::Write, Stage::Check, Stage::Finish] {
            all.push(Message::Working(Progress {
                stage,
                done: 1,
                total: u64::MAX,
            }));
        }
        for why in [
            Failure::Changed,
            Failure::Medium,
            Failure::Disk,
            Failure::Differs,
            Failure::NotBlank,
            Failure::Cancelled,
        ] {
            for left in [Left::Unchanged, Left::Incomplete, Left::Unclear] {
                all.push(Message::Stopped(Stopped { why, left }));
            }
        }
        all
    }

    #[test]
    fn every_message_comes_back_and_no_two_are_alike() {
        let all = every_message();
        for (n, message) in all.iter().enumerate() {
            let bytes = message.encode();
            assert_eq!(Message::decode(&bytes), Some(*message));
            assert!(all[n + 1..].iter().all(|other| other.encode() != bytes));
        }
    }

    /// Whatever arrives: nothing panics, and what is accepted has one spelling.
    #[test]
    fn a_changed_byte_is_another_message_or_none() {
        for message in every_message() {
            let good = message.encode();
            for at in 0..LEN {
                for value in 0..=255 {
                    let mut bytes = good;
                    bytes[at] = value;
                    if let Some(read) = Message::decode(&bytes) {
                        assert_eq!(read.encode(), bytes);
                        assert_eq!(read == message, bytes == good);
                    }
                }
            }
        }
    }

    #[test]
    fn another_length_is_no_message() {
        for message in every_message() {
            let bytes = message.encode();
            for len in 0..LEN {
                assert_eq!(Message::decode(&bytes[..len]), None);
            }
            let mut long = bytes.to_vec();
            long.push(0);
            assert_eq!(Message::decode(&long), None);
        }
    }

    #[test]
    fn a_place_outside_its_list_is_refused() {
        let good = drive(None).encode();
        for (index, total, valid) in [
            (0, 0, false),
            (3, 3, false),
            (2, 3, true),
            (31, MAX_DISKS, true),
            (0, MAX_DISKS + 1, false),
        ] {
            let mut bytes = good;
            (bytes[5], bytes[6]) = (index, total);
            assert_eq!(Message::decode(&bytes).is_some(), valid, "{index}/{total}");
        }
    }

    #[test]
    fn progress_is_a_part_of_something() {
        for (done, total, valid) in [(0, 0, false), (5, 0, false), (9, 3, false), (3, 3, true)] {
            let message = Message::Working(Progress {
                stage: Stage::Write,
                done,
                total,
            });
            assert_eq!(Message::decode(&message.encode()).is_some(), valid);
        }
    }

    #[test]
    fn a_name_is_short_and_shows_all_its_characters() {
        for bad in [
            "",
            "  ",
            " a",
            "a\nb",
            "\u{7f}",
            "Drive (2)",
            "Disk 2 ",
            " Disk",
            "Disk  2",
            "Диск",
            "é",
            "Disk 2\u{200b}",
            "a\u{202e}b",
            "a\u{2028}b",
            "\u{3164}",
            &"x".repeat(25),
        ] {
            assert!(Name::new(bad).is_none(), "{bad:?}");
        }
        for good in ["Disk 2", "Vendor SSD 980", "A-1_b.c/d"] {
            assert_eq!(Name::new(good).unwrap().as_str(), good);
        }
    }
}

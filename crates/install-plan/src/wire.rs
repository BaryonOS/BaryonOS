//! The messages between the installer screen, init and the service that writes.
//!
//! Every message has one length and one spelling: `decode` refuses an unknown
//! value, a byte that should be zero, and a list that cannot be complete.
//! No message gives a right. `Install` only names the disk; the kernel must
//! compare that identity itself before anything may be written.
use crate::parts::{Kind, Row, MAX_PARTS};
use crate::{
    Classification, DiskEntry, DiskIdentity, Failure, Left, Progress, Stage, Stopped, MAX_IDENTITY,
};

pub const LEN: usize = 128;
/// The largest list of disks. A service that finds more sends `TooMany`.
pub const MAX_DISKS: u8 = 16;
/// The most rows that answer one [`Message::Inside`].
pub const ROWS: usize = 8;
/// Every partition, and the space before, between and behind them.
const MAX_ROWS: u16 = 2 * MAX_PARTS as u16 + 1;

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

/// The last characters of the number that a disk gives about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tail {
    len: usize,
    bytes: [u8; Self::MAX],
}
impl Tail {
    pub const MAX: usize = 8;

    /// `None` when it is empty or long, or has more than visible ASCII.
    pub fn new(tail: &str) -> Option<Self> {
        if tail.is_empty()
            || tail.len() > Self::MAX
            || tail.contains(|c: char| !c.is_ascii_graphic())
        {
            return None;
        }
        let mut bytes = [0; Self::MAX];
        bytes[..tail.len()].copy_from_slice(tail.as_bytes());
        Some(Self {
            len: tail.len(),
            bytes,
        })
    }
    /// At most `count` characters, from the end.
    pub fn last(&self, count: usize) -> &str {
        let from = self.len.saturating_sub(count);
        core::str::from_utf8(&self.bytes[from..self.len]).unwrap_or_default()
    }
}

/// How a disk is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    /// The kernel does not say it. It then says nothing about the number of the disk.
    Unknown,
    Nvme,
    Sata,
    Virtual,
}

/// Why the kernel gives no access to a disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unusable {
    Silent,
    WrongAnswer,
    SectorSize,
    /// Its access to memory cannot be limited, so it was not asked anything.
    Unprotected,
    /// It is healthy, but of a form that has no support.
    Form,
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
    pub port: Port,
    /// `None`: the disk gives no number, or `port` is unknown.
    pub tail: Option<Tail>,
    /// With a reason there is no entry.
    pub unusable: Option<Unusable>,
}

/// The place of a disk in one list. A list counts when all its places are there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub list: u32,
    pub index: u8,
    pub total: u8,
}

/// Why there are no rows for a disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRows {
    /// The disk does not answer, or is no longer the one of the list.
    Unreadable,
    /// The other three are those of `parts::Table`.
    None,
    Other,
    Damaged,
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
    /// Too little memory to turn a password into a key.
    Memory,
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
            14 => Self::Memory,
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
            Self::Memory => "C10",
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
    /// Service to screen: there are more than the list has room for; the number of the list.
    TooMany(u32),
    Drive(Place, Drive),
    /// Service to screen, in the place of a list: nothing can be installed in this start.
    /// The loader or kernel refusal number, or zero when unknown.
    Cannot(u8),
    /// `total` is never 0, and `done` is never more.
    Working(Progress),
    Stopped(Stopped),
    Complete,
    /// Screen to service: what does the table of this disk say, from this row on? The
    /// service answers with at most [`ROWS`] rows, or with [`Self::NoRows`].
    Inside {
        list: u32,
        index: u8,
        first: u16,
    },
    Row {
        list: u32,
        index: u8,
        at: u16,
        total: u16,
        row: Row,
    },
    NoRows {
        list: u32,
        index: u8,
        why: NoRows,
    },
    /// Screen to service: open this disk again before the consent goes to init. The service
    /// answers with the same message when it is still what the list said, and otherwise with
    /// a new list.
    Again {
        list: u32,
        index: u8,
    },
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
    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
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
                out.put(&[
                    drive.port as u8,
                    drive.unusable.map_or(0, |why| why as u8 + 1),
                ]);
                let tail = drive
                    .tail
                    .map_or((0, [0; Tail::MAX]), |tail| (tail.len, tail.bytes));
                out.put(&[tail.0 as u8]);
                out.put(&tail.1);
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
            Self::Inside { list, index, first } => {
                out.put(&[12]);
                out.put(&list.to_le_bytes());
                out.put(&[*index]);
                out.put(&first.to_le_bytes());
            }
            Self::Row {
                list,
                index,
                at,
                total,
                row,
            } => {
                out.put(&[13]);
                out.put(&list.to_le_bytes());
                out.put(&[*index]);
                out.put(&at.to_le_bytes());
                out.put(&total.to_le_bytes());
                out.put(&[match row.kind {
                    None => 0,
                    Some(Kind::Start) => 1,
                    Some(Kind::Reserved) => 2,
                    Some(Kind::Recovery) => 3,
                    Some(Kind::Content) => 4,
                    Some(Kind::Member) => 5,
                    Some(Kind::Baryon) => 6,
                    Some(Kind::Unknown) => 7,
                }]);
                out.put(&row.sectors.to_le_bytes());
                for letter in row.name {
                    out.put(&letter.to_le_bytes());
                }
            }
            Self::NoRows { list, index, why } => {
                out.put(&[14]);
                out.put(&list.to_le_bytes());
                let why = match why {
                    NoRows::Unreadable => 1,
                    NoRows::None => 2,
                    NoRows::Other => 3,
                    NoRows::Damaged => 4,
                };
                out.put(&[*index, why]);
            }
            Self::Again { list, index } => {
                out.put(&[15]);
                out.put(&list.to_le_bytes());
                out.put(&[*index]);
            }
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
                let port = match read.byte()? {
                    0 => Port::Unknown,
                    1 => Port::Nvme,
                    2 => Port::Sata,
                    3 => Port::Virtual,
                    _ => return None,
                };
                let unusable = match read.byte()? {
                    0 => None,
                    1 => Some(Unusable::Silent),
                    2 => Some(Unusable::WrongAnswer),
                    3 => Some(Unusable::SectorSize),
                    4 => Some(Unusable::Unprotected),
                    5 => Some(Unusable::Form),
                    _ => return None,
                };
                let len = usize::from(read.byte()?);
                let tail: [u8; Tail::MAX] = read.take()?;
                let tail = match len {
                    0 => None,
                    _ => Some(Tail::new(core::str::from_utf8(tail.get(..len)?).ok()?)?),
                };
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
                if unusable.is_some() && entry.is_some() {
                    return None;
                }
                Self::Drive(
                    place,
                    Drive {
                        name,
                        capacity_sectors,
                        medium,
                        entry,
                        port,
                        tail,
                        unusable,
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
            12 => Self::Inside {
                list: read.u32()?,
                index: read.byte()?,
                first: read.u16()?,
            },
            13 => Self::Row {
                list: read.u32()?,
                index: read.byte()?,
                at: read.u16()?,
                total: read.u16()?,
                row: Row {
                    kind: match read.byte()? {
                        0 => None,
                        1 => Some(Kind::Start),
                        2 => Some(Kind::Reserved),
                        3 => Some(Kind::Recovery),
                        4 => Some(Kind::Content),
                        5 => Some(Kind::Member),
                        6 => Some(Kind::Baryon),
                        7 => Some(Kind::Unknown),
                        _ => return None,
                    },
                    sectors: read.u64()?,
                    name: {
                        let mut name = [0; 36];
                        for letter in &mut name {
                            *letter = read.u16()?;
                        }
                        name
                    },
                },
            },
            14 => Self::NoRows {
                list: read.u32()?,
                index: read.byte()?,
                why: match read.byte()? {
                    1 => NoRows::Unreadable,
                    2 => NoRows::None,
                    3 => NoRows::Other,
                    4 => NoRows::Damaged,
                    _ => return None,
                },
            },
            15 => Self::Again {
                list: read.u32()?,
                index: read.byte()?,
            },
            _ => return None,
        };
        if matches!(message, Self::Working(p) if p.total == 0 || p.done > p.total) {
            return None;
        }
        if matches!(message, Self::Row { at, total, .. } if at >= total || total > MAX_ROWS) {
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
            port: Port::Nvme,
            tail: Tail::new("0001A2B"),
            unusable: None,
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
        for (port, tail, unusable) in [
            (Port::Unknown, None, None),
            (Port::Nvme, Tail::new("12345678"), Some(Unusable::Silent)),
            (Port::Sata, Tail::new("7"), Some(Unusable::WrongAnswer)),
            (Port::Virtual, None, Some(Unusable::SectorSize)),
            (Port::Nvme, None, Some(Unusable::Unprotected)),
            (Port::Nvme, None, Some(Unusable::Form)),
        ] {
            let Message::Drive(place, drive) = drive(None) else {
                unreachable!()
            };
            all.push(Message::Drive(
                place,
                Drive {
                    port,
                    tail,
                    unusable,
                    ..drive
                },
            ));
        }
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
        let (list, index) = (7, 2);
        for kind in [
            None,
            Some(Kind::Start),
            Some(Kind::Reserved),
            Some(Kind::Recovery),
            Some(Kind::Content),
            Some(Kind::Member),
            Some(Kind::Baryon),
            Some(Kind::Unknown),
        ] {
            all.push(Message::Row {
                list,
                index,
                at: MAX_ROWS - 1,
                total: MAX_ROWS,
                row: Row {
                    kind,
                    sectors: u64::MAX,
                    name: [0xd800; 36],
                },
            });
        }
        for why in [
            NoRows::Unreadable,
            NoRows::None,
            NoRows::Other,
            NoRows::Damaged,
        ] {
            all.push(Message::NoRows { list, index, why });
        }
        all.push(Message::Again { list, index });
        all.push(Message::Inside {
            list,
            index,
            first: u16::MAX,
        });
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
            (15, MAX_DISKS, true),
            (0, MAX_DISKS + 1, false),
        ] {
            let mut bytes = good;
            (bytes[5], bytes[6]) = (index, total);
            assert_eq!(Message::decode(&bytes).is_some(), valid, "{index}/{total}");
        }
    }

    #[test]
    fn a_row_outside_its_table_is_refused() {
        for (at, total, valid) in [(0, 0, false), (4, 4, false), (3, 4, true), (0, 258, false)] {
            let row = Row {
                kind: None,
                sectors: 1,
                name: [0; 36],
            };
            let message = Message::Row {
                list: 1,
                index: 1,
                at,
                total,
                row,
            };
            assert_eq!(Message::decode(&message.encode()).is_some(), valid);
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
    fn the_end_of_a_number_is_short_and_visible() {
        for bad in ["", "123456789", "12 34", "12\n", "\u{7f}", "é"] {
            assert!(Tail::new(bad).is_none(), "{bad:?}");
        }
        let tail = Tail::new("0001A2B").unwrap();
        assert_eq!((tail.last(4), tail.last(8)), ("1A2B", "0001A2B"));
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

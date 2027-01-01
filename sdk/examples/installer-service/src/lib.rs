#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! The work of the installer process (issue #1623): it lists the disks for the screen
//! and, after the kernel gave the right to write, installs on the confirmed disk. It
//! decides nothing about consent or rights. `install_plan` decides what may be written.
use install_plan::parts::{Parts, Table};
use install_plan::{
    install, plan, revalidate_target, scan, table_guid, wire, wire::Message, DiskEntry,
    DiskIdentity, Failure, Ids, Left, Medium, Progress, ReadOnlyTarget, Stage, Stopped,
    WritableTarget, SECTOR,
};

/// The messages between the screen, the installer and init carry this tag.
pub const TAG: u64 = 0x494e_5354_414c_0001;

/// A long stage tells the screen this often, in ticks of 10 ms, that it still works.
pub const REPORT_TICKS: u64 = 25;

/// How many disks the kernel shows. The medium is not one of them.
pub const PLACES: u8 = 8;
/// Every disk and the medium.
const LIST: usize = PLACES as usize + 1;
const _: () = assert!(LIST >= wire::ROWS && LIST <= wire::MAX_DISKS as usize);

/// The disks of the computer. One at a time can be read.
pub trait Disks {
    /// A clone is another handle to the same device.
    type Disk: WritableTarget + Clone;
    /// Opens the disk at this place, which ends the use of the one before it. It gives what
    /// the disk says about itself, without `medium` and `entry`, and the disk when it can be
    /// read. `None` behind the last place.
    fn open(&mut self, place: u8) -> Option<(wire::Drive, Option<Self::Disk>)>;
}

/// The rest of the system.
pub trait Host {
    fn ticks(&self) -> u64;
    /// The next message of the screen, without waiting.
    fn receive(&mut self) -> Option<Message>;
    /// False when it could not be sent now.
    fn send(&mut self, message: &Message) -> bool;
    /// The state of the work, also when no screen listens.
    fn report(&mut self, state: &Message);
}

pub struct Installer<D: Disks, M> {
    disks: D,
    /// The disk that was opened last. The right to write is only for that one.
    target: Option<D::Disk>,
    /// What the table of a disk says. Too large for the stack of the service.
    parts: &'static mut Parts,
    medium: M,
    /// How the medium is shown: a disk that cannot be chosen.
    medium_drive: wire::Drive,
    /// In the partition table of the medium. Two drives with the same image share it.
    medium_guid: [u8; 16],
    /// Or why the loader gave no token: then no disk is looked at.
    ids: Result<Ids, u8>,
    list: u32,
    /// The disks as the last list showed them. The person agreed to one of these.
    shown: [Option<DiskEntry>; PLACES as usize],
    /// The one that is open and was still the same when the screen asked for it again.
    again: Option<DiskEntry>,
    /// Asked to stop after the last `Look`.
    stop: bool,
    outbox: [Option<Message>; LIST],
    end: Option<Message>,
}

impl<D: Disks, M: Medium> Installer<D, M> {
    pub fn new(
        disks: D,
        parts: &'static mut Parts,
        medium: M,
        name: wire::Name,
        sectors: u64,
        guid: [u8; 16],
        ids: Result<Ids, u8>,
    ) -> Self {
        Self {
            disks,
            target: None,
            parts,
            medium,
            medium_drive: wire::Drive {
                name,
                capacity_sectors: sectors,
                medium: true,
                entry: None,
                port: wire::Port::Unknown,
                tail: None,
                unusable: None,
            },
            medium_guid: guid,
            ids,
            list: 0,
            shown: [None; PLACES as usize],
            again: None,
            stop: false,
            outbox: [None; LIST],
            end: None,
        }
    }

    /// Answer the screen while no installation runs.
    pub fn poll(&mut self, host: &mut impl Host) {
        let mut ask = None;
        while let Some(message) = host.receive() {
            match message {
                Message::Look | Message::Inside { .. } | Message::Again { .. } => {
                    ask = Some(message)
                }
                // It can overtake the right to write, which comes from the kernel and
                // only once in a start. So it holds until the next start.
                Message::Stop => self.stop = true,
                _ => {}
            }
        }
        if let Some(ask) = ask {
            self.outbox = [None; LIST];
            match (self.end, self.ids, ask) {
                (Some(end), ..) => self.outbox[0] = Some(end),
                (None, Err(reason), _) => self.outbox[0] = Some(Message::Cannot(reason)),
                (None, Ok(_), Message::Inside { list, index, first }) => {
                    self.inside(list, index, first);
                }
                (None, Ok(_), Message::Again { list, index }) => self.again(list, index),
                (None, Ok(_), _) => self.look(),
            }
        }
        for message in &mut self.outbox {
            if message.is_some_and(|message| !host.send(&message)) {
                return;
            }
            *message = None;
        }
    }

    fn look(&mut self) {
        self.shown = [None; PLACES as usize];
        self.list = self.list.wrapping_add(1);
        let mut drives = [None; PLACES as usize];
        let mut count = 0;
        while let Some(drive) = self.open(count) {
            let Some(own) = drives.get_mut(usize::from(count)) else {
                self.outbox[0] = Some(Message::TooMany(self.list));
                self.shown = [None; PLACES as usize];
                return;
            };
            *own = Some(drive);
            self.shown[usize::from(count)] = drive.entry;
            count += 1;
        }
        let list = (0..).zip([Some(self.medium_drive)].into_iter().chain(drives));
        for (out, (index, drive)) in self.outbox.iter_mut().zip(list) {
            let place = wire::Place {
                list: self.list,
                index,
                total: 1 + count,
            };
            *out = drive.map(|drive| Message::Drive(place, drive));
        }
    }
    /// Opens the disk at this place and looks at its ends.
    fn open(&mut self, place: u8) -> Option<wire::Drive> {
        (self.target, self.again) = (None, None);
        let (drive, disk) = self.disks.open(place)?;
        let mut drive = wire::Drive {
            medium: false,
            entry: None,
            ..drive
        };
        let Some(mut disk) = disk.filter(|_| drive.unusable.is_none()) else {
            return Some(drive);
        };
        // No binding can mean the disk rejects 512-byte reads. Show it as
        // unavailable without probing either partition table.
        if let Some(found) = scan(&mut disk, &mut self.medium) {
            drive.entry = (found.capacity_sectors == drive.capacity_sectors).then_some(found);
        }
        if drive.entry.is_some() {
            for at in [1, drive.capacity_sectors.saturating_sub(1)] {
                let mut header = [0; SECTOR];
                if disk.read(at, &mut header) != Some(SECTOR) {
                    drive.entry = None;
                    break;
                }
                drive.medium |= table_guid(&header) == Some(self.medium_guid);
            }
        }
        drive.entry = drive.entry.filter(|_| !drive.medium);
        self.target = Some(disk);
        Some(drive)
    }

    /// The entry of this disk in the last list.
    fn shown(&self, list: u32, index: u8) -> Option<(u8, DiskEntry)> {
        let place = index.checked_sub(1).filter(|_| list == self.list)?;
        Some((place, (*self.shown.get(usize::from(place))?)?))
    }
    /// Only an empty disk or a stopped installation can be chosen, and these are read
    /// completely before the first write. So the ends are enough here.
    fn again(&mut self, list: u32, index: u8) {
        let same = self.shown(list, index).filter(|(place, shown)| {
            self.open(*place).and_then(|drive| drive.entry) == Some(*shown)
        });
        match same {
            Some((_, shown)) => {
                self.again = Some(shown);
                self.outbox[0] = Some(Message::Again { list, index });
            }
            None => self.look(),
        }
    }

    /// The table is read again for each question. This is only for the screen: what may be
    /// written stays with [`revalidate_target`].
    fn inside(&mut self, list: u32, index: u8, first: u16) {
        let why = match self.table(list, index) {
            Some(Table::Read) => {
                let total = self.parts.rows().count() as u16;
                let rows = (0..).zip(self.parts.rows()).skip(first.into());
                for (out, (at, row)) in self.outbox[..wire::ROWS].iter_mut().zip(rows) {
                    *out = Some(Message::Row {
                        list,
                        index,
                        at,
                        total,
                        row,
                    });
                }
                if self.outbox[0].is_some() {
                    return;
                }
                // The table changed since the first rows, or has no room at all.
                wire::NoRows::Unreadable
            }
            Some(Table::None) => wire::NoRows::None,
            Some(Table::Other) => wire::NoRows::Other,
            Some(Table::Damaged) => wire::NoRows::Damaged,
            None => wire::NoRows::Unreadable,
        };
        self.outbox[0] = Some(Message::NoRows { list, index, why });
    }
    /// Only the disk that the last list showed.
    fn table(&mut self, list: u32, index: u8) -> Option<Table> {
        let (place, shown) = self.shown(list, index)?;
        self.again = None;
        self.target = self.disks.open(place)?.1;
        let target = self.target.as_mut()?;
        let same = target.binding()? == (shown.identity, shown.capacity_sectors);
        same.then(|| self.parts.read(target)).flatten()
    }

    /// The kernel gave the right to write to the disk with this identity. That happens
    /// once per start, so a second call does nothing.
    pub fn install(&mut self, confirmed: &DiskIdentity, host: &mut impl Host) {
        if self.end.is_some() {
            return;
        }
        let mut work = Work {
            host,
            stop: self.stop,
            last: None,
        };
        let end = match self.run(confirmed, &mut work) {
            Ok(()) => Message::Complete,
            Err(stopped) => Message::Stopped(stopped),
        };
        host.report(&end);
        self.end = Some(end);
        self.outbox = [None; LIST];
        self.outbox[0] = self.end;
    }

    fn run(&mut self, confirmed: &DiskIdentity, work: &mut Work<impl Host>) -> Result<(), Stopped> {
        let unchanged = |why| Stopped {
            why,
            left: Left::Unchanged,
        };
        let shown = self.again.ok_or(unchanged(Failure::Changed))?;
        let target = self.target.clone().ok_or(unchanged(Failure::Changed))?;
        let consent = plan(&[shown], confirmed)
            .and_then(|plan| plan.confirm())
            .ok_or(unchanged(Failure::Changed))?;
        let ids = self.ids.map_err(|_| unchanged(Failure::Changed))?;
        let medium = &mut self.medium;
        let approved = revalidate_target(&[shown], consent, target, medium, |at| work.go_on(at))
            .map_err(unchanged)?;
        install(approved, medium, ids, |at| work.go_on(at))
    }
}

struct Work<'a, H> {
    host: &'a mut H,
    stop: bool,
    /// The stage and time of the last message that the screen got.
    last: Option<(Stage, u64)>,
}

impl<H: Host> Work<'_, H> {
    fn go_on(&mut self, progress: Progress) -> bool {
        while let Some(message) = self.host.receive() {
            match message {
                // A new screen does not know that the work runs.
                Message::Look => self.last = None,
                Message::Stop => self.stop = true,
                _ => {}
            }
        }
        let now = self.host.ticks();
        let state = Message::Working(progress);
        self.host.report(&state);
        let due = self.last.is_none_or(|(stage, at)| {
            stage != progress.stage || now.saturating_sub(at) >= REPORT_TICKS
        });
        if due && self.host.send(&state) {
            self.last = Some((progress.stage, now));
        }
        !self.stop
    }
}

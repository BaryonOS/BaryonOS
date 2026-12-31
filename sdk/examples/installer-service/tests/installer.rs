//! The installer against disks in memory of the real size.
use baryon_os_installer_service::{Host, Installer, Target};
use install_plan::{
    parts::{Kind, Parts},
    scan,
    wire::Message,
    wire::Name,
    wire::NoRows,
    Classification, DiskIdentity, Failure, Ids, Left, Medium, Part, ReadOnlyTarget, Stage, Stopped,
    WritableTarget, FIRMWARE_SECTORS, INBOX, MIN_TARGET_SECTORS, RECOVERY_INBOX, SECTOR,
    TOKEN_MAGIC,
};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
};

const CAPACITY: u64 = MIN_TARGET_SECTORS;
const MEDIUM: [u8; 16] = [7; 16];

struct Disk {
    sectors: HashMap<u64, [u8; SECTOR]>,
    identity: &'static [u8],
    gone: bool,
    broken_read: Option<u64>,
    /// The disk goes away after this many writes.
    writes_left: u64,
    written: u64,
}

#[derive(Clone)]
struct Handle(Rc<RefCell<Disk>>);

impl ReadOnlyTarget for Handle {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        let disk = self.0.borrow();
        if disk.gone {
            return None;
        }
        Some((DiskIdentity::new(disk.identity)?, CAPACITY))
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        let disk = self.0.borrow();
        assert!(!disk.identity.is_empty(), "sector read without a binding");
        for (at, out) in (first..).zip(out.as_chunks_mut::<SECTOR>().0) {
            if disk.gone || disk.broken_read == Some(at) {
                return None;
            }
            out.copy_from_slice(disk.sectors.get(&at).unwrap_or(&[0; SECTOR]));
        }
        Some(out.len())
    }
}

impl WritableTarget for Handle {
    fn write(&mut self, first: u64, bytes: &[u8]) -> Option<()> {
        let mut disk = self.0.borrow_mut();
        if disk.gone {
            return None;
        }
        disk.written += 1;
        disk.writes_left -= 1;
        disk.gone = disk.writes_left == 0;
        for (at, bytes) in (first..).zip(bytes.as_chunks::<SECTOR>().0) {
            if bytes.iter().all(|byte| *byte == 0) {
                disk.sectors.remove(&at);
            } else {
                disk.sectors.insert(at, *bytes);
            }
        }
        Some(())
    }
    fn flush(&mut self) -> Option<()> {
        (!self.0.borrow().gone).then_some(())
    }
}

impl Target for Handle {
    fn name(&self) -> Option<(Name, u64)> {
        (!self.0.borrow().gone).then_some((Name::new("Test disk").unwrap(), CAPACITY))
    }
}

/// A firmware volume and a store with some content, the rest is zero.
struct Stick;
impl Medium for Stick {
    fn images(&self) -> [u32; 2] {
        [2000, 5000]
    }
    fn read(&mut self, part: Part, first: u64, out: &mut [u8]) -> Option<usize> {
        // As in the copy of the loader: nothing is there behind an image.
        install_plan::packed(self.images(), part, first, (out.len() / SECTOR) as u64)?;
        for (at, out) in (first..).zip(out.as_chunks_mut::<SECTOR>().0) {
            out.fill(0);
            if at % 1000 == 0 {
                out[0] = 1 + part as u8;
            }
            if part == Part::Firmware && at == 0 {
                out[82..90].copy_from_slice(b"FAT32   ");
                out[510..].copy_from_slice(&[0x55, 0xaa]);
            }
        }
        Some(out.len())
    }
}

/// The screen: `script` says what it sends when it sees a message.
#[derive(Default)]
struct Screen {
    now: u64,
    inbox: VecDeque<Message>,
    seen: Vec<Message>,
    full: bool,
    stop_in: Option<Stage>,
    look_in: Option<Stage>,
    last_report: Option<Message>,
}
impl Host for Screen {
    fn ticks(&self) -> u64 {
        self.now
    }
    fn receive(&mut self) -> Option<Message> {
        self.inbox.pop_front()
    }
    fn send(&mut self, message: &Message) -> bool {
        if self.full {
            return false;
        }
        self.seen.push(*message);
        true
    }
    fn report(&mut self, state: &Message) {
        self.last_report = Some(*state);
        if let Message::Working(at) = state {
            if self.stop_in == Some(at.stage) {
                self.stop_in = None;
                self.inbox.push_back(Message::Stop);
            }
            if self.look_in == Some(at.stage) {
                self.look_in = None;
                self.inbox.push_back(Message::Look);
            }
        }
    }
}

fn setup() -> (Handle, Installer<Handle, Stick>, Screen) {
    let random = std::array::from_fn(|i| i as u8);
    setup_with(Ok(Ids::from_random(random, [9; 32]).unwrap()))
}

fn setup_with(ids: Result<Ids, u8>) -> (Handle, Installer<Handle, Stick>, Screen) {
    let disk = Handle(Rc::new(RefCell::new(Disk {
        sectors: HashMap::new(),
        identity: b"disk-1",
        gone: false,
        broken_read: None,
        writes_left: u64::MAX,
        written: 0,
    })));
    let installer = Installer::new(
        Some(disk.clone()),
        Box::leak(Box::new(Parts::new())),
        Stick,
        Name::new("Stick").unwrap(),
        400_000,
        MEDIUM,
        ids,
    );
    (disk, installer, Screen::default())
}

fn look(installer: &mut Installer<Handle, Stick>, screen: &mut Screen) {
    screen.inbox.push_back(Message::Look);
    installer.poll(screen);
}

fn confirmed() -> DiskIdentity {
    DiskIdentity::new(b"disk-1").unwrap()
}

fn stopped(why: Failure, left: Left) -> Option<Message> {
    Some(Message::Stopped(Stopped { why, left }))
}

#[test]
fn without_a_token_the_screen_gets_the_reason_and_nothing_is_installed() {
    let (disk, mut installer, mut screen) = setup_with(Err(5));
    look(&mut installer, &mut screen);
    // Not a drive that does not answer: nobody asked it anything.
    assert_eq!(screen.seen, [Message::Cannot(5)]);
    installer.install(&confirmed(), &mut screen);
    installer.poll(&mut screen);
    assert_eq!(
        screen.seen.last().copied(),
        stopped(Failure::Changed, Left::Unchanged)
    );
    assert_eq!(disk.0.borrow().written, 0);
}

#[test]
fn the_medium_and_a_copy_of_it_are_no_target() {
    // The checksum is that of this header, by another implementation (zlib).
    let mut header = [0; SECTOR];
    header[..8].copy_from_slice(b"EFI PART");
    header[12] = 92;
    header[56..72].copy_from_slice(&MEDIUM);
    header[16..20].copy_from_slice(&0x833eb109u32.to_le_bytes());
    for place in [1, CAPACITY - 1] {
        let (disk, mut installer, mut screen) = setup();
        disk.0.borrow_mut().sectors.insert(place, header);
        look(&mut installer, &mut screen);
        let Some(Message::Drive(_, target)) = screen.seen.last() else {
            panic!("{:?}", screen.seen);
        };
        assert!(target.medium && target.entry.is_none(), "{place}");
        installer.install(&confirmed(), &mut screen);
        assert_eq!(
            screen.last_report,
            stopped(Failure::Changed, Left::Unchanged)
        );
        assert_eq!(disk.0.borrow().written, 0);
    }
}

#[test]
fn either_unreadable_table_keeps_the_disk_visible_but_revokes_the_previous_choice() {
    for at in [1, CAPACITY - 1] {
        let (disk, mut installer, mut screen) = setup();
        look(&mut installer, &mut screen);
        screen.seen.clear();
        disk.0.borrow_mut().broken_read = Some(at);
        look(&mut installer, &mut screen);
        let [Message::Drive(_, _), Message::Drive(place, target)] = screen.seen[..] else {
            panic!("missing drive after a read failure at {at}");
        };
        assert_eq!(
            (place.index, place.total, target.capacity_sectors),
            (1, 2, CAPACITY)
        );
        assert!(!target.medium && target.entry.is_none());
        disk.0.borrow_mut().broken_read = None;
        installer.install(&confirmed(), &mut screen);
        assert_eq!(
            screen.last_report,
            stopped(Failure::Changed, Left::Unchanged)
        );
        assert_eq!(disk.0.borrow().written, 0);
    }
}

#[test]
fn an_empty_disk_is_shown_and_installed() {
    let (disk, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    let [Message::Drive(first, medium), Message::Drive(second, target)] = screen.seen[..] else {
        panic!("{:?}", screen.seen);
    };
    assert_eq!((first.index, second.index, first.total), (0, 1, 2));
    assert_eq!(first.list, second.list);
    assert!(medium.medium && medium.entry.is_none() && !target.medium);
    assert_eq!(target.entry.unwrap().classification, Classification::Blank);
    assert_eq!(disk.0.borrow().written, 0);

    installer.install(&confirmed(), &mut screen);
    installer.poll(&mut screen);
    assert_eq!(screen.seen.last(), Some(&Message::Complete));
    assert_eq!(screen.last_report, Some(Message::Complete));
    let mut stages: Vec<_> = screen.seen[2..]
        .iter()
        .filter_map(|message| match message {
            Message::Working(at) => Some(at.stage),
            _ => None,
        })
        .collect();
    stages.dedup();
    assert_eq!(
        stages,
        [Stage::Scan, Stage::Write, Stage::Check, Stage::Finish]
    );
    let sectors = &disk.0.borrow().sectors;
    assert_eq!(&sectors[&1][..8], b"EFI PART");
    assert_eq!(&sectors[&2048][82..90], b"FAT32   ");
    let store = 2048 + FIRMWARE_SECTORS;
    assert_eq!(sectors[&store][0], 2);
    // Each image and its manifest, and zeros in the rest of its place.
    for (source, place, count) in [(INBOX, 8, 2008), (RECOVERY_INBOX, RECOVERY_INBOX, 5008)] {
        let copied: Vec<_> = (0..INBOX / 2 - 4)
            .filter(|at| {
                let sector = sectors.get(&(store + place + at));
                sector.is_some_and(|bytes| bytes[..16] != TOKEN_MAGIC)
            })
            .collect();
        let wanted: Vec<_> = (0..count).filter(|at| (source + at) % 1000 == 0).collect();
        assert_eq!(copied, wanted);
        assert!(copied.len() > 1);
    }
}

#[test]
fn one_right_gives_one_installation_and_a_new_screen_gets_the_end() {
    let (disk, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    installer.install(&confirmed(), &mut screen);
    let written = disk.0.borrow().written;
    installer.install(&confirmed(), &mut screen);
    assert_eq!(disk.0.borrow().written, written);

    let mut fresh = Screen {
        full: true,
        ..Screen::default()
    };
    look(&mut installer, &mut fresh);
    assert!(fresh.seen.is_empty());
    // The end is not lost when the queue is full.
    fresh.full = false;
    installer.poll(&mut fresh);
    assert_eq!(fresh.seen, [Message::Complete]);
}

#[test]
fn a_new_screen_hears_about_running_work_at_once() {
    let (_, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    screen.look_in = Some(Stage::Write);
    installer.install(&confirmed(), &mut screen);
    let writing =
        |message: &&Message| matches!(message, Message::Working(at) if at.stage == Stage::Write);
    assert_eq!(screen.seen.iter().filter(writing).count(), 2);
}

#[test]
fn nothing_is_written_without_the_disk_that_the_person_saw() {
    type Change = fn(&Handle, &mut Screen);
    let cases: [(Change, Failure); 5] = [
        (|disk, _| disk.0.borrow_mut().gone = true, Failure::Changed),
        (
            |disk, _| disk.0.borrow_mut().identity = b"disk-2",
            Failure::Changed,
        ),
        (
            |disk, _| {
                disk.0.borrow_mut().sectors.insert(200_000, [7; SECTOR]);
            },
            Failure::NotBlank,
        ),
        (
            |disk, _| disk.0.borrow_mut().broken_read = Some(200_000),
            Failure::Disk,
        ),
        (
            |_, screen| screen.stop_in = Some(Stage::Scan),
            Failure::Cancelled,
        ),
    ];
    for (change, why) in cases {
        let (disk, mut installer, mut screen) = setup();
        look(&mut installer, &mut screen);
        change(&disk, &mut screen);
        installer.install(&confirmed(), &mut screen);
        assert_eq!(screen.last_report, stopped(why, Left::Unchanged));
        assert_eq!(disk.0.borrow().written, 0, "{why:?}");
    }
}

#[test]
fn a_right_for_another_disk_or_without_a_list_writes_nothing() {
    let (disk, mut installer, mut screen) = setup();
    installer.install(&confirmed(), &mut screen);
    assert_eq!(
        screen.last_report,
        stopped(Failure::Changed, Left::Unchanged)
    );
    assert_eq!(disk.0.borrow().written, 0);

    let (disk, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    installer.install(&DiskIdentity::new(b"disk-2").unwrap(), &mut screen);
    assert_eq!(
        screen.last_report,
        stopped(Failure::Changed, Left::Unchanged)
    );
    assert_eq!(disk.0.borrow().written, 0);
}

#[test]
fn a_stop_that_overtakes_the_right_still_counts_also_after_a_new_list() {
    let (disk, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    screen.inbox.push_back(Message::Stop);
    installer.poll(&mut screen);
    installer.install(&confirmed(), &mut screen);
    assert_eq!(
        screen.last_report,
        stopped(Failure::Cancelled, Left::Unchanged)
    );
    assert_eq!(disk.0.borrow().written, 0);

    let (disk, mut installer, mut screen) = setup();
    screen.inbox.push_back(Message::Stop);
    look(&mut installer, &mut screen);
    installer.install(&confirmed(), &mut screen);
    assert_eq!(
        screen.last_report,
        stopped(Failure::Cancelled, Left::Unchanged)
    );
    assert_eq!(disk.0.borrow().written, 0);
}

#[test]
fn a_stop_or_a_lost_disk_halfway_leaves_a_disk_that_can_be_tried_again() {
    let (disk, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    screen.stop_in = Some(Stage::Write);
    installer.install(&confirmed(), &mut screen);
    assert_eq!(
        screen.last_report,
        stopped(Failure::Cancelled, Left::Incomplete)
    );
    let found = scan(&mut disk.clone(), &mut Stick).unwrap().classification;
    assert!(matches!(
        found,
        Classification::Blank | Classification::Interrupted
    ));

    let (disk, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    disk.0.borrow_mut().writes_left = 100;
    installer.install(&confirmed(), &mut screen);
    assert_eq!(
        screen.last_report,
        stopped(Failure::Changed, Left::Incomplete)
    );
}

#[test]
fn the_last_step_does_not_stop() {
    let (_, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    screen.stop_in = Some(Stage::Finish);
    installer.install(&confirmed(), &mut screen);
    assert_eq!(screen.last_report, Some(Message::Complete));
}

#[test]
fn a_disk_that_is_gone_or_says_no_identity_cannot_be_chosen() {
    let (disk, mut installer, mut screen) = setup();
    disk.0.borrow_mut().identity = b"";
    look(&mut installer, &mut screen);
    let Message::Drive(_, target) = screen.seen[1] else {
        panic!("{:?}", screen.seen);
    };
    assert!(target.entry.is_none());

    disk.0.borrow_mut().gone = true;
    screen.seen.clear();
    look(&mut installer, &mut screen);
    let [Message::Drive(place, medium)] = screen.seen[..] else {
        panic!("{:?}", screen.seen);
    };
    assert_eq!((place.total, medium.medium), (1, true));
}

/// Ask what stands on the disk at `index` of the last list, and give the answer.
fn inside(
    installer: &mut Installer<Handle, Stick>,
    screen: &mut Screen,
    (index, first): (u8, u16),
) -> Vec<Message> {
    let list = (screen.seen.iter().rev())
        .find_map(|message| match message {
            Message::Drive(place, _) => Some(place.list),
            _ => None,
        })
        .unwrap();
    let before = screen.seen.len();
    screen
        .inbox
        .push_back(Message::Inside { list, index, first });
    installer.poll(screen);
    screen.seen[before..].to_vec()
}

#[test]
fn the_table_of_an_installed_disk_is_told_and_nothing_is_written() {
    let (disk, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    installer.install(&confirmed(), &mut screen);
    let sectors = disk.0.borrow().sectors.clone();

    let (disk, mut installer, mut screen) = setup();
    disk.0.borrow_mut().sectors = sectors;
    look(&mut installer, &mut screen);
    let kinds = |answer: Vec<Message>| -> Vec<_> {
        (answer.iter())
            .map(|message| match message {
                Message::Row { at, total, row, .. } => {
                    (*at, *total, row.kind, row.name().collect::<String>())
                }
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let all = [
        (0, 3, Some(Kind::Start), "Firmware".to_string()),
        (1, 3, Some(Kind::Baryon), "Update store".to_string()),
        (2, 3, Some(Kind::Baryon), "Data".to_string()),
    ];
    let answer = inside(&mut installer, &mut screen, (1, 0));
    assert_eq!(kinds(answer), all);
    let answer = inside(&mut installer, &mut screen, (1, 2));
    assert_eq!(kinds(answer), all[2..]);
    let none = |answer: Vec<Message>, expected| {
        assert!(
            matches!(answer[..], [Message::NoRows { why, .. }] if why == expected),
            "{answer:?}"
        );
    };
    // Behind the end, the installation drive, and a place that is not in the list.
    for ask in [(1, 3), (0, 0), (2, 0)] {
        none(inside(&mut installer, &mut screen, ask), NoRows::Unreadable);
    }
    let table = disk.0.borrow_mut().sectors.remove(&1).unwrap();
    none(inside(&mut installer, &mut screen, (1, 0)), NoRows::Damaged);
    disk.0.borrow_mut().sectors.insert(1, table);
    // Another disk in the same place: the list no longer tells what is there.
    disk.0.borrow_mut().identity = b"disk-2";
    none(
        inside(&mut installer, &mut screen, (1, 0)),
        NoRows::Unreadable,
    );
    assert_eq!(disk.0.borrow().written, 0);
}

#[test]
fn a_disk_without_a_table_says_so_and_an_old_question_gets_no_rows() {
    let (_, mut installer, mut screen) = setup();
    look(&mut installer, &mut screen);
    let answer = inside(&mut installer, &mut screen, (1, 0));
    assert!(matches!(
        answer[..],
        [Message::NoRows {
            why: NoRows::None,
            ..
        }]
    ));
    screen.inbox.push_back(Message::Inside {
        list: 99,
        index: 1,
        first: 0,
    });
    installer.poll(&mut screen);
    assert!(matches!(
        screen.seen.last(),
        Some(Message::NoRows {
            list: 99,
            why: NoRows::Unreadable,
            ..
        })
    ));
}

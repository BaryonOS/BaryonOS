//! The installation on a small disk in memory: a power cut, a fault and an exchange
//! of the disk at every request.
use crate::{layout::*, *};
use sha2::Digest;

const CAPACITY: u64 = MIN_TARGET_SECTORS + 5;

fn id(name: &[u8]) -> DiskIdentity {
    DiskIdentity::new(name).unwrap()
}
fn ids(seed: u8) -> Ids {
    let names = core::array::from_fn(|i| seed ^ (i as u8).wrapping_mul(37));
    Ids::from_random(names, [seed | 1; 32]).unwrap()
}

/// Every byte tells its place, and none is zero.
struct Usb {
    reads_left: usize,
    version: u8,
    wrong: u8,
}
impl Medium for Usb {
    /// The small layout has room for a manifest only.
    fn images(&self) -> [u32; 2] {
        [0; 2]
    }
    fn read(&mut self, part: Part, first: u64, out: &mut [u8]) -> Option<usize> {
        self.reads_left = self.reads_left.checked_sub(1)?;
        assert!(out.len() <= CHUNK * SECTOR && out.len().is_multiple_of(SECTOR));
        let salt = self.version + if part == Part::Store { 101 } else { 0 };
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = ((first as usize * SECTOR + i) * 7 / 3 % 251) as u8 ^ salt | 1;
        }
        if (part, first) == (Part::Firmware, 0) {
            out[82..90].copy_from_slice(b"FAT32   ");
            out[510..512].copy_from_slice(&[0x55, 0xaa - self.wrong]);
        }
        Some(out.len())
    }
}
fn usb() -> Usb {
    Usb {
        wrong: 0,
        reads_left: usize::MAX,
        version: 2,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Request {
    Read,
    Write,
    Flush,
}
/// What goes wrong at the request with that number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    None,
    Refuse,
    Exchange,
    /// This request still succeeds; the next one has another disk.
    ExchangeAfter,
    /// The disk says yes and keeps the old content.
    Lie,
}
struct Disk {
    bytes: Vec<u8>,
    /// Writes since the last flush: a power cut keeps any part of them.
    pending: Vec<(usize, Vec<u8>)>,
    log: Vec<Request>,
    fault: (usize, Fault),
    name: &'static [u8],
    /// The disk after a power cut in each request, in several ways.
    cuts: Option<Vec<Vec<u8>>>,
    read_limit: usize,
    read_sizes: Vec<usize>,
    /// Most sectors of one question whether a range is zero.
    zero_limit: u64,
    refuse_firmware_reads: bool,
}
impl Disk {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            pending: vec![],
            log: vec![],
            fault: (usize::MAX, Fault::None),
            name: b"vm",
            cuts: None,
            read_limit: CHUNK * SECTOR,
            read_sizes: vec![],
            zero_limit: 0,
            refuse_firmware_reads: false,
        }
    }
    fn blank() -> Self {
        Self::new(vec![0; CAPACITY as usize * SECTOR])
    }
    fn next(&mut self, request: Request) -> Fault {
        self.log.push(request);
        if self.log.len() - 1 == self.fault.0 {
            if matches!(self.fault.1, Fault::Exchange | Fault::ExchangeAfter) {
                self.name = b"other";
            }
            return self.fault.1;
        }
        // The right to use the approved disk ends when that goes away.
        if self.name == b"vm" {
            Fault::None
        } else {
            Fault::Refuse
        }
    }
    /// Without a flush a disk may have kept any of these writes, and half of one.
    fn cut(&mut self) {
        let Some(cuts) = &mut self.cuts else { return };
        let keep = |parts: &dyn Fn(usize, usize) -> core::ops::Range<usize>| {
            let mut disk = self.bytes.clone();
            for (i, (at, bytes)) in self.pending.iter().enumerate() {
                let part = parts(i, bytes.len());
                disk[at + part.start..at + part.end].copy_from_slice(&bytes[part]);
            }
            disk
        };
        let last = self.pending.len().saturating_sub(1);
        cuts.push(keep(&|_, len| 0..len));
        cuts.push(keep(&|i, len| {
            if i == last {
                0..len - 256
            } else {
                0..len
            }
        }));
        cuts.push(keep(&|i, len| if i == last { 256..len } else { 0..len }));
        cuts.push(keep(&|i, len| if i == last { 0..256 } else { 0..len }));
        cuts.push(keep(&|i, len| if i == last { 0..len } else { 0..0 }));
        cuts.push(keep(&|i, len| if i % 2 == 0 { 0..len } else { 0..0 }));
    }
}
impl ReadOnlyTarget for Disk {
    fn read_limit(&self) -> usize {
        self.read_limit
    }
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        Some((id(self.name), (self.bytes.len() / SECTOR) as u64))
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        self.read_sizes.push(out.len());
        let end = first + (out.len() / SECTOR) as u64;
        if self.refuse_firmware_reads && first < STORE_AT && end > FIRMWARE_AT {
            return None;
        }
        if matches!(self.next(Request::Read), Fault::Refuse | Fault::Exchange) {
            return None;
        }
        assert!(self.pending.is_empty(), "read back what is on the disk");
        let at = first as usize * SECTOR;
        out.copy_from_slice(&self.bytes[at..at + out.len()]);
        Some(out.len())
    }
    fn zero_limit(&self) -> u64 {
        self.zero_limit
    }
    fn zero(&mut self, first: u64, count: u64) -> Option<bool> {
        assert!(count.is_multiple_of(8) && (8..=self.zero_limit).contains(&count));
        let end = first + count;
        if self.refuse_firmware_reads && first < STORE_AT && end > FIRMWARE_AT {
            return None;
        }
        if self.next(Request::Read) != Fault::None {
            return None;
        }
        let bytes = &self.bytes[first as usize * SECTOR..end as usize * SECTOR];
        Some(bytes.iter().all(|byte| *byte == 0))
    }
}
impl WritableTarget for &mut Disk {
    fn write(&mut self, first: u64, bytes: &[u8]) -> Option<()> {
        assert!(!bytes.is_empty() && bytes.len() <= CHUNK * SECTOR);
        assert!((first as usize * SECTOR + bytes.len()) <= self.bytes.len());
        let fault = self.next(Request::Write);
        if matches!(fault, Fault::Refuse | Fault::Exchange) {
            return None;
        }
        if fault != Fault::Lie {
            self.pending.push((first as usize * SECTOR, bytes.to_vec()));
            let waiting: usize = self.pending.iter().map(|(_, bytes)| bytes.len()).sum();
            assert!(
                waiting <= FLUSH_SECTORS as usize * SECTOR,
                "too much for one flush"
            );
            self.cut();
        }
        Some(())
    }
    fn flush(&mut self) -> Option<()> {
        if matches!(self.next(Request::Flush), Fault::Refuse | Fault::Exchange) {
            return None;
        }
        for (at, bytes) in core::mem::take(&mut self.pending) {
            self.bytes[at..at + bytes.len()].copy_from_slice(&bytes);
        }
        self.cut();
        Some(())
    }
}
impl ReadOnlyTarget for &mut Disk {
    fn read_limit(&self) -> usize {
        (**self).read_limit()
    }
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        (**self).binding()
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        (**self).read(first, out)
    }
    fn zero_limit(&self) -> u64 {
        ReadOnlyTarget::zero_limit(&**self)
    }
    fn zero(&mut self, first: u64, count: u64) -> Option<bool> {
        (**self).zero(first, count)
    }
}

fn kind(bytes: &[u8], medium: &mut Usb) -> Classification {
    let mut disk = Disk::new(bytes.to_vec());
    classify(CAPACITY, [0..CAPACITY, 0..0], &mut disk, medium, |_| true).unwrap()
}
/// The way to a disk that may be written: scan, plan, consent, scan again.
fn approve<'a>(disk: &'a mut Disk, medium: &mut Usb) -> Approved<&'a mut Disk> {
    let entry = scan(disk, medium).unwrap();
    let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
    let approved = revalidate_target(&[entry], consent, disk, medium, |_| true).unwrap();
    approved.target.log.clear();
    approved
}
/// The whole installation. `after` prepares the disk right before the first write.
fn run(
    disk: &mut Disk,
    seed: u8,
    medium: &mut Usb,
    after: impl FnOnce(&mut Disk),
) -> Result<(), Failure> {
    let approved = approve(disk, medium);
    after(&mut *approved.target);
    install(approved, medium, ids(seed), |_| true).map_err(|stopped| stopped.why)
}
fn installed(seed: u8) -> Vec<u8> {
    let mut disk = Disk::blank();
    run(&mut disk, seed, &mut usb(), |_| ()).unwrap();
    disk.bytes
}

#[test]
fn an_installed_disk_holds_the_medium_and_an_empty_data_partition() {
    let bytes = installed(1);
    let mut want = vec![0; bytes.len()];
    for (first, out) in want.chunks_mut(SECTOR).enumerate() {
        content(CAPACITY, &ids(1), &mut usb(), first as u64, out).unwrap();
    }
    assert!(bytes == want);
    let data = DATA_AT as usize * SECTOR..(CAPACITY as usize - 33) * SECTOR;
    assert!(bytes[data].iter().all(|byte| *byte == 0));
    // The licence is behind the 104 sectors of the store, and alone in the rest of its partition.
    let record = &bytes[184 * SECTOR..192 * SECTOR];
    assert_eq!(record[..32], *b"BARYON-LICENCE-10.1-draft\0\0\0\0\0\0\0");
    assert_eq!(record[32..64], sha2::Sha256::digest(LICENCE)[..]);
    assert!(record[64..].iter().all(|byte| *byte == 0));
    assert!(bytes[34 * SECTOR..40 * SECTOR]
        .iter()
        .all(|byte| *byte == 0));
    let version = format!("Version [{LICENCE_VERSION}]");
    assert!(LICENCE.contains(&version));
}

#[test]
fn a_complete_disk_is_offered_again_only_while_it_never_ran() {
    let complete = installed(1);
    // Every byte of its copy is another one; with 3 the firmware part would be the same.
    let newer = || Usb {
        version: 4,
        ..usb()
    };
    assert_eq!(kind(&complete, &mut usb()), Classification::Interrupted);
    // The consent is for a full new copy, so the release on the disk may be another one.
    assert_eq!(kind(&complete, &mut newer()), Classification::Interrupted);
    let token = (STORE_AT + INBOX) as usize * SECTOR;
    let refused = |name, change: &dyn Fn(&mut [u8])| {
        let mut bytes = complete.clone();
        change(&mut bytes);
        assert_eq!(kind(&bytes, &mut usb()), Classification::Unknown, "{name}");
    };
    refused("started", &|bytes| bytes[token..token + SECTOR].fill(0));
    refused("no token", &|bytes| bytes[token + 16..token + 48].fill(0));
    refused("no marker", &|bytes| bytes[token] = 0);
    let data = DATA_AT as usize * SECTOR;
    let end = (CAPACITY as usize - 33) * SECTOR;
    for at in [
        data,
        data + SECTOR * 4,
        end - 1,
        0,
        SECTOR * 40,
        end,
        end + 32 * SECTOR,
    ] {
        if !(FIRMWARE_AT as usize * SECTOR..data).contains(&at) {
            refused("changed", &|bytes| bytes[at] ^= 1);
        }
    }
    // The licence that was accepted for the old copy may be another one, or none at all.
    let licence = LICENCE_AT as usize * SECTOR;
    for (from, fill) in [(16, 0x39), (0, 0)] {
        let mut bytes = complete.clone();
        bytes[licence + from..licence + 64].fill(fill);
        assert_eq!(kind(&bytes, &mut newer()), Classification::Interrupted);
        let mut disk = Disk::new(bytes);
        run(&mut disk, 9, &mut usb(), |disk| disk.cuts = Some(vec![])).unwrap();
        assert!(disk.bytes == installed(9));
        for cut in disk.cuts.take().unwrap() {
            assert_ne!(kind(&cut, &mut usb()), Classification::Unknown);
            let table = [SECTOR, cut.len() - SECTOR]
                .iter()
                .any(|at| cut[*at..].starts_with(b"EFI PART"));
            // The new table never stands on a disk without the new record.
            let new = table && cut[SECTOR + 56..][..16] == disk.bytes[SECTOR + 56..][..16];
            assert!(!new || cut[licence..][..SECTOR] == disk.bytes[licence..][..SECTOR]);
        }
    }

    // The old copy goes first, then the headers, the entries and the token, and only then
    // comes the new copy. So the medium that installs recognises the disk after every cut,
    // and the older medium until the new copy begins.
    let mut disk = Disk::new(complete.clone());
    run(&mut disk, 9, &mut newer(), |disk| disk.cuts = Some(vec![])).unwrap();
    let copy = |bytes: &[u8]| {
        let mut copy = bytes[FIRMWARE_AT as usize * SECTOR..data].to_vec();
        copy[token - FIRMWARE_AT as usize * SECTOR..][..SECTOR].fill(0);
        copy
    };
    let old_copy = copy(&complete);
    let (mut clearing, mut headers, mut copying, mut unknown_to_old) = (0, 0, 0, 0);
    for bytes in disk.cuts.take().unwrap() {
        assert_ne!(kind(&bytes, &mut newer()), Classification::Unknown);
        let old_medium = kind(&bytes, &mut usb());
        let copy = copy(&bytes);
        let begun = copy
            .iter()
            .zip(&old_copy)
            .any(|(now, old)| *now != 0 && now != old);
        let same = |range: core::ops::Range<usize>| bytes[range.clone()] == complete[range];
        let token_there = same(token..token + SECTOR);
        let (first, last) = (
            same(SECTOR..2 * SECTOR),
            same(end + 32 * SECTOR..complete.len()),
        );
        if !begun {
            assert_ne!(old_medium, Classification::Unknown);
            assert!(copy.iter().all(|byte| *byte == 0) || first && last && token_there);
            clearing += usize::from(first && token_there && copy != old_copy);
            let some_left =
                |range: core::ops::Range<usize>| bytes[range].iter().any(|byte| *byte != 0);
            let left =
                some_left(SECTOR..2 * SECTOR) || some_left(end + 32 * SECTOR..complete.len());
            headers += usize::from(left && !(first && last));
            continue;
        }
        copying += 1;
        unknown_to_old += usize::from(old_medium == Classification::Unknown);
        for old in [
            SECTOR..34 * SECTOR,
            end..complete.len(),
            token..token + SECTOR,
        ] {
            for (now, old) in bytes[old.clone()]
                .chunks(SECTOR)
                .zip(complete[old].chunks(SECTOR))
            {
                assert!(now != old || old.iter().all(|byte| *byte == 0));
            }
        }
    }
    assert!(clearing > 20 && headers > 0 && copying > 50 && unknown_to_old > 20);
}

#[test]
fn a_power_cut_at_every_write_leaves_a_disk_that_can_be_installed_or_is_complete() {
    let complete = installed(1);
    let mut disk = Disk::blank();
    run(&mut disk, 1, &mut usb(), |disk| disk.cuts = Some(vec![])).unwrap();
    let mut cuts = disk.cuts.take().unwrap();
    cuts.dedup();
    let mut seen = [0; 3];
    for bytes in &cuts {
        match kind(bytes, &mut usb()) {
            Classification::Blank => seen[0] += 1,
            Classification::Interrupted => seen[1 + usize::from(*bytes == complete)] += 1,
            other => panic!("{other:?}"),
        }
    }
    assert!(seen[0] > 0 && seen[1] > 50 && seen[2] > 0, "{seen:?}");

    // The second try, with other names, can be cut too. A few moments of the first
    // one stand for all: its copies, and every state of its table.
    let states = cuts.len();
    let few = cuts.iter().enumerate();
    for (_, bytes) in few.filter(|(i, _)| i % 25 == 0 || i + 60 > states) {
        if kind(bytes, &mut usb()) != Classification::Interrupted {
            continue;
        }
        let mut disk = Disk::new(bytes.clone());
        run(&mut disk, 9, &mut usb(), |disk| disk.cuts = Some(vec![])).unwrap();
        assert!(disk.bytes == installed(9));
        for again in disk.cuts.take().unwrap() {
            assert_ne!(kind(&again, &mut usb()), Classification::Unknown);
        }
    }
}

#[test]
fn one_byte_that_is_not_ours_makes_the_disk_someone_elses() {
    // Stopped right before the first header, so everything else is there.
    let mut writes = installed(1);
    writes[SECTOR..2 * SECTOR].fill(0);
    assert_eq!(kind(&writes, &mut usb()), Classification::Interrupted);
    for sector in 0..CAPACITY as usize {
        for at in [0, 17, 300, 511] {
            // A byte of the token, which is as random as a name.
            if (sector, at) == (104, 17) {
                continue;
            }
            let mut bytes = writes.clone();
            let byte = &mut bytes[sector * SECTOR + at];
            *byte = if *byte == 0x5a { 0x5b } else { 0x5a };
            assert_eq!(
                kind(&bytes, &mut usb()),
                Classification::Unknown,
                "{sector} {at}"
            );
        }
    }
    // Something in the place of a name counts only behind our own bytes.
    for (sector, at) in [(1, 56), (2, 16), (2, 144), (2, 272), (CAPACITY - 1, 56)] {
        let mut bytes = vec![0; CAPACITY as usize * SECTOR];
        bytes[sector as usize * SECTOR + at..][..16].fill(b'x');
        assert_eq!(kind(&bytes, &mut usb()), Classification::Unknown);
    }
    // Another version of the medium does not recognise it either, and an empty disk
    // with a single byte is not ours.
    let mut other = usb();
    other.version = 4;
    assert_eq!(kind(&writes, &mut other), Classification::Unknown);
    let mut single = vec![0; CAPACITY as usize * SECTOR];
    single[DATA_AT as usize * SECTOR + 5000] = 1;
    assert_eq!(kind(&single, &mut usb()), Classification::Unknown);
}

#[test]
fn a_fault_at_every_request_stops_and_the_next_try_succeeds() {
    let mut whole = Disk::blank();
    run(&mut whole, 1, &mut usb(), |_| ()).unwrap();
    for (at, request) in whole.log.iter().enumerate() {
        for fault in [
            Fault::Refuse,
            Fault::Exchange,
            Fault::ExchangeAfter,
            Fault::Lie,
        ] {
            if fault == Fault::Lie && *request != Request::Write {
                continue;
            }
            let mut disk = Disk::blank();
            let result = run(&mut disk, 1, &mut usb(), |disk| disk.fault = (at, fault));
            match (fault, result) {
                (Fault::Refuse, result) => assert_eq!(result, Err(Failure::Disk), "{at}"),
                (Fault::Exchange | Fault::ExchangeAfter, result) => {
                    assert_eq!(result, Err(Failure::Changed), "{at}")
                }
                // Zeros over zeros: nothing was lost.
                (_, Ok(())) => assert!(disk.bytes == whole.bytes, "{at}"),
                (_, result) => assert_eq!(result, Err(Failure::Differs), "{at}"),
            }
            if fault == Fault::Refuse {
                disk.fault = (usize::MAX, Fault::None);
                // What was not flushed may still arrive.
                for (at, bytes) in core::mem::take(&mut disk.pending) {
                    disk.bytes[at..at + bytes.len()].copy_from_slice(&bytes);
                }
                if disk.bytes != whole.bytes {
                    run(&mut disk, 3, &mut usb(), |_| ()).unwrap();
                }
            }
        }
    }
}

#[test]
fn the_caller_hears_the_progress_and_can_stop_until_the_table() {
    let mut heard = vec![];
    let mut disk = Disk::blank();
    let all = |now: Progress| {
        heard.push(now);
        now.stage != Stage::Finish
    };
    install(approve(&mut disk, &mut usb()), &mut usb(), ids(1), all).unwrap();
    assert!(disk.bytes == installed(1));
    for stage in [Stage::Write, Stage::Check, Stage::Finish] {
        let of_stage: Vec<_> = heard.iter().filter(|now| now.stage == stage).collect();
        assert!(of_stage.windows(2).all(|two| two[0].done < two[1].done));
        let last = of_stage.last().unwrap();
        assert_eq!(last.done, last.total, "{stage:?}");
    }
    let before = heard.iter().filter(|now| now.stage != Stage::Finish);
    for calls in 1..=before.count() {
        let mut disk = Disk::blank();
        let mut left = calls;
        let stop = |_: Progress| {
            left -= 1;
            left > 0
        };
        let result = install(approve(&mut disk, &mut usb()), &mut usb(), ids(1), stop);
        let (why, left) = (Failure::Cancelled, Left::Incomplete);
        assert_eq!(result, Err(Stopped { why, left }));
        assert_ne!(kind(&disk.bytes, &mut usb()), Classification::Unknown);
    }
}

#[test]
fn content_between_the_ends_is_found_after_the_consent() {
    // The short look sees both ends to their last byte, and nothing else.
    let mut disk = Disk::blank();
    for sector in 0..CAPACITY {
        let at = sector as usize * SECTOR + 511;
        disk.bytes[at] = 1;
        let entry = scan(&mut disk, &mut usb()).unwrap();
        // 40 sectors stand for the MiB.
        if !(40..CAPACITY - 40).contains(&sector) {
            assert_eq!(entry.classification, Classification::Unknown, "{sector}");
        } else {
            assert_eq!(entry.classification, Classification::Blank, "{sector}");
            let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
            let all = |_| true;
            let found = revalidate_target(&[entry], consent, &mut disk, &mut usb(), all);
            assert_eq!(found.err(), Some(Failure::NotBlank), "{sector}");
        }
        disk.bytes[at] = 0;
    }
    assert!(!disk.log.contains(&Request::Write));
    for capacity in 0..3 * CAPACITY {
        let [front, back] = ends(capacity);
        assert!(front.start == 0 && front.end <= back.start && back.end == capacity);
    }
}

#[test]
fn the_complete_reading_tells_its_progress_and_why_it_stopped() {
    let read = |disk: &mut Disk, stop_at| {
        let entry = scan(disk, &mut usb()).unwrap();
        let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
        disk.log.clear();
        let mut heard = vec![];
        let go_on = |now: Progress| {
            assert_eq!((now.stage, now.total), (Stage::Scan, CAPACITY));
            heard.push(now.done);
            now.done < stop_at
        };
        let why = revalidate_target(&[entry], consent, disk, &mut usb(), go_on).err();
        (why, heard)
    };
    let (why, heard) = read(&mut Disk::blank(), u64::MAX);
    assert_eq!((why, heard.last()), (None, Some(&CAPACITY)));
    assert!(heard.windows(2).all(|two| two[0] < two[1]));
    assert_eq!(read(&mut Disk::blank(), 1).0, Some(Failure::Cancelled));
    for (fault, why) in [
        (Fault::Refuse, Failure::Disk),
        (Fault::Exchange, Failure::Changed),
        (Fault::ExchangeAfter, Failure::Changed),
    ] {
        for at in 0..heard.len() {
            let mut disk = Disk::blank();
            let entry = scan(&mut disk, &mut usb()).unwrap();
            let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
            (disk.fault, disk.log) = ((at, fault), vec![]);
            let all = |_| true;
            let found = revalidate_target(&[entry], consent, &mut disk, &mut usb(), all);
            assert_eq!(found.err(), Some(why), "{at}");
        }
    }
}

#[test]
fn a_stop_tells_what_is_on_the_disk() {
    // An empty disk, and one that already has its second table.
    let mut second = installed(1);
    second[SECTOR..2 * SECTOR].fill(0);
    for start in [vec![0; second.len()], second] {
        let used = start.iter().any(|byte| *byte != 0);
        let mut whole = Disk::new(start.clone());
        run(&mut whole, 2, &mut usb(), |_| ()).unwrap();
        let requests = whole.log.len();
        // The headers are gone after the first flush, or after the four of the old copy.
        let mut flushes = (0..requests).filter(|i| whole.log[*i] == Request::Flush);
        let cleared = flushes.nth(if used { 4 } else { 0 }).unwrap();
        for at in 0..=2 * requests {
            let mut disk = Disk::new(start.clone());
            let approved = approve(&mut disk, &mut usb());
            // Half of the rounds stop at a progress call, the others at a fault. One
            // round has a disk that is another one from the start.
            let mut calls = 0;
            let mut stop_at = usize::MAX;
            if at == requests {
                approved.target.name = b"other";
            } else if at < requests {
                approved.target.fault = (at, Fault::Refuse);
            } else {
                stop_at = at - requests;
            }
            let go_on = |_| {
                calls += 1;
                calls < stop_at
            };
            let Err(stopped) = install(approved, &mut usb(), ids(2), go_on) else {
                assert!(at > requests);
                continue;
            };
            let wrote = disk.log.contains(&Request::Write);
            assert_eq!(stopped.left == Left::Unchanged, at == requests);
            assert!(wrote || at == 0 || at == requests);
            // The writes that wait may still arrive, or not.
            let mut later = disk.bytes.clone();
            for (at, bytes) in &disk.pending {
                later[*at..at + bytes.len()].copy_from_slice(bytes);
            }
            let has_table = |bytes: &[u8]| {
                [1, CAPACITY as usize - 1].iter().any(|sector| {
                    let header = &bytes[sector * SECTOR..][..SECTOR];
                    header.starts_with(b"EFI PART")
                })
            };
            if has_table(&disk.bytes) || has_table(&later) {
                assert_ne!(stopped.left, Left::Incomplete, "{at}");
            }
            // The last two steps are eight requests.
            if at < requests {
                let unclear = at + 8 >= requests || used && at <= cleared;
                assert_eq!(stopped.left == Left::Unclear, unclear, "{at}");
            }
        }
    }
}

#[test]
fn a_medium_that_fails_stops_before_the_table() {
    let mut count = usb();
    run(&mut Disk::blank(), 1, &mut count, |_| ()).unwrap();
    let reads = usize::MAX - count.reads_left;
    assert!(reads > 0);
    // A medium without a firmware volume in its place.
    let (mut medium, mut disk) = (usb(), Disk::blank());
    medium.wrong = 1;
    let result = run(&mut disk, 1, &mut medium, |_| ());
    assert_eq!(result, Err(Failure::Medium));
    assert!(!disk.log.contains(&Request::Write));
    for reads_left in 0..reads {
        let mut medium = usb();
        medium.reads_left = reads_left;
        let mut disk = Disk::blank();
        let result = run(&mut disk, 1, &mut medium, |_| ());
        assert_eq!(result, Err(Failure::Medium));
        for sector in [0, 1, 2, CAPACITY as usize - 33, CAPACITY as usize - 1] {
            let bytes = &disk.bytes[sector * SECTOR..][..SECTOR];
            assert!(bytes.iter().all(|byte| *byte == 0));
        }
    }
}

#[test]
fn a_disk_that_changes_after_the_consent_is_never_written() {
    for stale in [b"other" as &'static [u8], b"v"] {
        let mut disk = Disk::blank();
        let result = run(&mut disk, 1, &mut usb(), |disk| disk.name = stale);
        assert_eq!(result, Err(Failure::Changed));
        assert!(!disk.log.contains(&Request::Write));
    }
    // Content that appears in the place of the volume is not made into a partition.
    let mut disk = Disk::blank();
    let at = (DATA_AT + MIN_DATA_SECTORS) as usize * SECTOR - 1;
    let result = run(&mut disk, 1, &mut usb(), |disk| disk.bytes[at] = 1);
    assert_eq!(result, Err(Failure::Differs));
    let mut disk = Disk::blank();
    let result = run(&mut disk, 1, &mut usb(), |disk| {
        disk.bytes.truncate((CAPACITY as usize - 1) * SECTOR)
    });
    assert_eq!(result, Err(Failure::Changed));
    assert!(!disk.log.contains(&Request::Write));
}

#[test]
fn names_that_are_not_random_are_refused() {
    assert_eq!(Ids::from_random([0; 64], [1; 32]), None);
    assert_eq!(Ids::from_random([7; 64], [1; 32]), None);
    assert!(Ids::from_random(core::array::from_fn(|i| i as u8), [1; 32]).is_some());
}

#[test]
fn the_store_has_the_release_recovery_and_token_and_nothing_of_the_installer() {
    let (mut disk, mut medium) = (Disk::blank(), usb());
    run(&mut disk, 1, &mut medium, |_| ()).unwrap();
    // The store of the small layout: a header, four slots, the policy inbox, the request
    // for a recovery start, the confirmation, two policies, two slots and a header, of 8
    // sectors each. What the medium has in a place that no installation reads is not copied.
    let store = 80 * SECTOR;
    let mut source = vec![0; 104 * SECTOR];
    for (i, sector) in source.chunks_mut(SECTOR).enumerate() {
        medium.read(Part::Store, i as u64, sector).unwrap();
    }
    let mut want = vec![0; 104 * SECTOR];
    want[..8 * SECTOR].copy_from_slice(&source[..8 * SECTOR]);
    want[8 * SECTOR..16 * SECTOR].copy_from_slice(&source[24 * SECTOR..32 * SECTOR]);
    want[32 * SECTOR..40 * SECTOR].copy_from_slice(&source[32 * SECTOR..40 * SECTOR]);
    want[24 * SECTOR..][..16].copy_from_slice(b"BARYON-INSTALL-1");
    want[24 * SECTOR + 16..][..32].fill(1);
    want[96 * SECTOR..].copy_from_slice(&source[96 * SECTOR..]);
    assert!(disk.bytes[store..store + 104 * SECTOR] == want);
    assert_eq!(
        Ids::from_random(core::array::from_fn(|i| i as u8), [0; 32]),
        None
    );
    assert!(!format!("{:?}", ids(0xa7)).contains("167, 167"));
}

#[test]
fn bulk_target_reads_preserve_interrupted_copy_and_medium_write_bounds() {
    let expected = installed(9);
    let complete = installed(1);
    let mut partial = complete.clone();
    partial[SECTOR..2 * SECTOR].fill(0);
    let at = FIRMWARE_AT as usize * SECTOR + SECTOR;
    partial[at..at + 128].fill(0);
    for initial in [vec![0; CAPACITY as usize * SECTOR], complete, partial] {
        let mut disk = Disk::new(initial);
        disk.read_limit = 8192;
        run(&mut disk, 9, &mut usb(), |_| {}).unwrap();
        assert_eq!(disk.bytes, expected);
        assert!(disk.read_sizes.contains(&8192));
        assert!(disk
            .read_sizes
            .iter()
            .all(|n| *n <= CHUNK * SECTOR || *n == 8192));
        // Usb::read and WritableTarget::write assert their unchanged CHUNK bounds.
    }
}

#[test]
fn complete_old_copy_is_skipped_before_an_eight_kib_read_crosses_its_boundary() {
    let complete = installed(1);
    let mut outcomes = vec![];
    for limit in [4096, 8192] {
        for refuse in [false, true] {
            let mut disk = Disk::new(complete.clone());
            disk.read_limit = limit;
            disk.refuse_firmware_reads = refuse;
            let mut newer = Usb {
                version: 4,
                ..usb()
            };
            outcomes.push((
                limit,
                refuse,
                classify(CAPACITY, [0..CAPACITY, 0..0], &mut disk, &mut newer, |_| {
                    true
                }),
            ));
            assert!(!disk.log.contains(&Request::Write));
            assert_eq!(disk.bytes, complete);
        }
    }
    assert_eq!(
        outcomes,
        [
            (4096, false, Ok(Classification::Interrupted)),
            (4096, true, Ok(Classification::Interrupted)),
            (8192, false, Ok(Classification::Interrupted)),
            (8192, true, Ok(Classification::Interrupted)),
        ]
    );
}

#[test]
fn recovery_inbox_is_copied_but_recovery_slots_are_loader_owned() {
    let bytes = installed(1);
    let (_, source, count) = pieces([0; 2])[3];
    assert_eq!(source, RECOVERY_INBOX);
    for number in 0..count {
        let mut expected = [0; SECTOR];
        usb()
            .read(Part::Store, source + number, &mut expected)
            .unwrap();
        let at = (STORE_AT + RECOVERY_INBOX + number) as usize * SECTOR;
        assert_eq!(bytes[at..at + SECTOR], expected);
    }
    let slots = (STORE_AT + RECOVERY_INBOX + count) as usize * SECTOR;
    let end = (STORE_AT + STORE_SECTORS - HEADER) as usize * SECTOR;
    assert!(bytes[slots..end].iter().all(|byte| *byte == 0));
}

#[test]
fn interrupted_recovery_copy_accepts_zero_and_rejects_foreign_bytes() {
    let mut bytes = installed(1);
    bytes[SECTOR..2 * SECTOR].fill(0);
    let at = (STORE_AT + RECOVERY_INBOX) as usize * SECTOR + 255;
    let expected = bytes[at];
    assert_ne!(expected, 0);
    bytes[at] = 0;
    assert_eq!(kind(&bytes, &mut usb()), Classification::Interrupted);
    bytes[at] = if expected == 2 { 4 } else { 2 };
    assert_eq!(kind(&bytes, &mut usb()), Classification::Unknown);
}

/// The outcome of a full look at this disk, with questions about ranges of `limit` sectors.
fn looked(bytes: &[u8], limit: u64) -> (Result<Classification, Failure>, usize) {
    let mut disk = Disk::new(bytes.to_vec());
    disk.read_limit = 8192;
    disk.zero_limit = limit;
    let mut done = 0;
    let found = classify(
        CAPACITY,
        [0..CAPACITY, 0..0],
        &mut disk,
        &mut usb(),
        |now| {
            assert!(done < now && now <= CAPACITY);
            done = now;
            true
        },
    );
    assert!(!disk.log.contains(&Request::Write));
    if matches!(
        found,
        Ok(Classification::Blank | Classification::Interrupted)
    ) {
        assert_eq!(done, CAPACITY);
    }
    (found, disk.read_sizes.len())
}

#[test]
fn a_question_about_a_range_gives_what_reading_gives() {
    const LIMITS: [u64; 4] = [24, 32, 64, 256];
    let same = |bytes: &[u8]| {
        let (read, _) = looked(bytes, 0);
        for limit in LIMITS {
            assert_eq!(looked(bytes, limit).0, read, "{limit}");
        }
        read.unwrap()
    };
    let blank = Disk::blank().bytes;
    assert_eq!(same(&blank), Classification::Blank);
    assert!(looked(&blank, 256).1 * 4 < looked(&blank, 0).1);
    assert!(looked(&blank, 64).1 * 4 < looked(&blank, 0).1);
    let complete = installed(1);
    assert_eq!(same(&complete), Classification::Interrupted);

    let mut disk = Disk::blank();
    run(&mut disk, 1, &mut usb(), |disk| disk.cuts = Some(vec![])).unwrap();
    let cuts = disk.cuts.take().unwrap();
    assert!(cuts.len() > 100);
    for cut in &cuts {
        same(cut);
    }

    // One foreign byte at the first and the last place of a range, on an empty disk, on one
    // with half a copy and on a complete one.
    for start in [&blank, &cuts[cuts.len() / 2], &complete] {
        for sector in (0..CAPACITY).step_by(8) {
            for at in [
                sector as usize * SECTOR,
                (sector as usize + 256) * SECTOR - 1,
            ] {
                let mut other = start.clone();
                let Some(byte) = other.get_mut(at) else {
                    continue;
                };
                *byte ^= 0x40;
                same(&other);
            }
        }
    }
    let mut last = blank.clone();
    *last.last_mut().unwrap() = 1;
    assert_eq!(same(&last), Classification::Unknown);
}

#[test]
fn a_disk_that_fails_or_stops_during_a_question_is_not_empty() {
    let mut disk = Disk::blank();
    disk.zero_limit = 64;
    for at in 0..3 {
        disk.log.clear();
        disk.fault = (at, Fault::Refuse);
        let found = classify(CAPACITY, [0..CAPACITY, 0..0], &mut disk, &mut usb(), |_| {
            true
        });
        assert_eq!(found, Err(Failure::Disk));
    }
    disk.fault = (usize::MAX, Fault::None);
    disk.log.clear();
    let mut asked = 0;
    let found = classify(CAPACITY, [0..CAPACITY, 0..0], &mut disk, &mut usb(), |_| {
        asked += 1;
        asked < 2
    });
    assert_eq!((found, disk.log.len()), (Err(Failure::Cancelled), 2));
    // The second full look, before the first write, asks too.
    let mut disk = Disk::blank();
    disk.zero_limit = 256;
    run(&mut disk, 1, &mut usb(), |_| ()).unwrap();
    assert!(disk.bytes == installed(1));
}

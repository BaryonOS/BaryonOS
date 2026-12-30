//! A damaged newest table copy leaves the state before it. The mount must say
//! so (#1862), and must stay silent when nothing that was saved can be missing.
mod common;

use common::{fill, Local, SimDisk};
use volume_core::{
    client::Client,
    service::Service,
    table::{self, Table},
    Disk, Status, PER_DOMAIN, SECTOR, SYSTEM_DOMAIN, TABLE_SECTORS, VOLUME_SECTORS_V4,
};

const EPOCH: u64 = 5;
type Image = Vec<[u8; SECTOR]>;

fn first_sector(generation: u64) -> usize {
    (Table::slot(generation) * TABLE_SECTORS) as usize
}

fn client<'a>(service: &'a mut Service, disk: &'a mut SimDisk, domain: usize) -> Client<Local<'a>> {
    Client::new(
        Local {
            service,
            disk,
            domain,
        },
        EPOCH,
        1000 * (domain as u64 + 1),
    )
}

fn save(service: &mut Service, disk: &mut SimDisk, domain: usize, revision: u64) {
    client(service, disk, domain)
        .write(
            (domain * PER_DOMAIN) as u64,
            revision,
            b"note",
            700,
            fill(0, revision),
        )
        .unwrap();
}

/// The disk after each of `saves` saves; index 0 is the empty one.
fn images(saves: u64) -> Vec<Image> {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.mount(&mut disk).unwrap();
    let mut images = vec![disk.settled()];
    for revision in 0..saves {
        save(&mut service, &mut disk, 0, revision);
        images.push(disk.settled());
    }
    images
}

/// Generation after a mount of `image`, and what every domain is told.
fn mounted(image: Image) -> Result<(u64, bool), Status> {
    let mut disk = SimDisk::from_image(image);
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.mount(&mut disk)?;
    let lost = client(&mut service, &mut disk, 0).change_lost(0).unwrap();
    for domain in 1..volume_core::DOMAINS {
        assert_eq!(
            client(&mut service, &mut disk, domain).change_lost(domain),
            Ok(lost)
        );
    }
    Ok((service.table().generation, lost))
}

fn damaged(image: &Image, sectors: &[usize]) -> Image {
    let mut image = image.clone();
    for sector in sectors {
        image[*sector][100] ^= 0x40;
    }
    image
}

#[test]
fn a_damaged_newest_copy_is_reported() {
    let images = images(4);
    for generation in 1..=4u64 {
        let image = &images[generation as usize];
        assert_eq!(mounted(image.clone()), Ok((generation, false)));
        let first = first_sector(generation);
        let all: Vec<usize> = (first..first + TABLE_SECTORS as usize).collect();
        // Any single sector, and all of them.
        for sectors in all.chunks(1).chain([&all[..]]) {
            assert_eq!(
                mounted(damaged(image, sectors)),
                Ok((generation - 1, true)),
                "generation {generation}, sectors {sectors:?}"
            );
        }
    }
}

/// Gives one sector wrong bytes at its first read only.
struct Misread(SimDisk, Option<u64>);

impl Disk for Misread {
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        self.0.read(sector, buffer)?;
        if self.1.take_if(|wrong| *wrong == sector).is_some() {
            buffer[100] ^= 1;
        }
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        self.0.write(sector, buffer)
    }
    fn flush(&mut self) -> Result<(), Status> {
        self.0.flush()
    }
}

#[test]
fn a_copy_that_was_read_wrongly_once_is_not_given_up() {
    let images = images(4);
    let first = first_sector(4) as u64;
    for sector in first..first + TABLE_SECTORS {
        let mut disk = Misread(SimDisk::from_image(images[4].clone()), Some(sector));
        let service = Service::recover(EPOCH, false, &mut disk).unwrap();
        assert_eq!(disk.1, None);
        assert_eq!(service.table().generation, 4, "sector {sector}");
        assert_eq!(mounted(disk.0.settled()), Ok((4, false)));
    }
}

#[test]
fn damage_in_the_older_copy_is_not_a_lost_change() {
    let images = images(4);
    for generation in 2..=4u64 {
        let first = first_sector(generation - 1);
        for sector in first..first + TABLE_SECTORS as usize {
            assert_eq!(
                mounted(damaged(&images[generation as usize], &[sector])),
                Ok((generation, false)),
                "generation {generation}, sector {sector}"
            );
        }
        // With no sector of it left, nothing tells it from a later copy.
        let all: Vec<usize> = (first..first + TABLE_SECTORS as usize).collect();
        assert_eq!(
            mounted(damaged(&images[generation as usize], &all)),
            Ok((generation, true))
        );
    }
}

/// A save that stopped while a sector of the older state remained was never
/// reported as saved. Only one that stopped in its last sector looks like damage.
#[test]
fn an_interrupted_save_is_reported_only_when_it_may_have_finished() {
    let images = images(4);
    let count = TABLE_SECTORS as usize;
    for generation in 1..=4u64 {
        let new = &images[generation as usize];
        let first = first_sector(generation);
        // The first save starts from a disk that has only the format marker.
        let mut old = if generation == 1 {
            new.clone()
        } else {
            images[generation as usize - 1].clone()
        };
        if generation == 1 {
            old[first..first + count].fill([0; SECTOR]);
        }
        for written in 0..count {
            for torn in [false, true] {
                let mut image = old.clone();
                image[first..first + written].copy_from_slice(&new[first..first + written]);
                if torn {
                    image[first + written][..256].copy_from_slice(&new[first + written][..256]);
                    if image[first + written] == old[first + written] {
                        continue;
                    }
                }
                let last = torn && written + 1 == count;
                assert_eq!(
                    mounted(image),
                    Ok((generation - 1, last)),
                    "generation {generation}, {written} sectors, torn {torn}"
                );
            }
        }
    }
}

/// The first save after the damage overwrites the evidence on the disk, also
/// when another domain makes it. The running service keeps the answer.
#[test]
fn a_save_of_another_domain_does_not_hide_a_lost_change() {
    let images = images(4);
    let mut disk = SimDisk::from_image(damaged(&images[4], &[first_sector(4) + 1]));
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.mount(&mut disk).unwrap();
    save(&mut service, &mut disk, 1, 0);
    assert_eq!(client(&mut service, &mut disk, 0).change_lost(0), Ok(true));
    assert_eq!(mounted(disk.settled()), Ok((4, false)));
}

/// Another program can have the disk reset while a mount reads it. That neither hides the
/// lost change nor closes the volume, because everything read is on the disk already.
#[test]
fn a_reset_during_the_mount_does_not_hide_a_lost_change() {
    let image = damaged(&images(4)[4], &[first_sector(4) + 1]);
    let start = |at| {
        let mut disk = SimDisk::from_image(image.clone());
        disk.shared = true;
        disk.reset_at_read = at;
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        service.mount(&mut disk).unwrap();
        let lost = client(&mut service, &mut disk, 0).change_lost(0).unwrap();
        assert_eq!(
            (service.table().generation, lost),
            (3, true),
            "reset at {at:?}"
        );
        disk.ops
    };
    for at in 0..start(None) {
        start(Some(at));
    }
}

/// The sectors of the extension belong to the copy, wherever they lie.
#[test]
fn damage_in_an_extension_sector_counts_like_the_rest_of_its_copy() {
    let mut disk = SimDisk::v4();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    service.mount_scoped(&mut disk, VOLUME_SECTORS_V4).unwrap();
    for revision in 0..3 {
        save(&mut service, &mut disk, SYSTEM_DOMAIN, revision);
    }
    let image = disk.settled();
    for (written, expected) in [(3, (2, true)), (2, (3, false))] {
        let sector = table::address(Table::slot(written), TABLE_SECTORS) as usize;
        let mut disk = SimDisk::from_image(damaged(&image, &[sector]));
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        service.mount_scoped(&mut disk, VOLUME_SECTORS_V4).unwrap();
        let lost = client(&mut service, &mut disk, 0).change_lost(0).unwrap();
        assert_eq!((service.table().generation, lost), expected);
    }
}

/// Whether a mount of `image` finds the first document, and the second one as it
/// was, as it was saved again, or not at all.
fn whole(image: Image, domain: usize, first: u64) -> bool {
    let mut disk = SimDisk::from_image(image);
    let mut service = Service::recover(EPOCH, false, &mut disk).unwrap();
    let mut client = client(&mut service, &mut disk, domain);
    let mut read = |object| {
        let stat = client.stat(object).map_err(|(status, _)| status)?;
        let mut bytes = Vec::new();
        client.read_version(object, stat.revision, 0, 700, |_, part| {
            bytes.extend_from_slice(part)
        })?;
        Ok::<_, Status>(bytes)
    };
    let content = |object, seed| {
        let mut bytes = vec![0; 700];
        fill(object, seed)(0, &mut bytes);
        Ok(bytes)
    };
    let second = read(first + 1);
    read(first) == content(first, 0)
        && [
            content(first + 1, 0),
            content(first + 1, 9),
            Err(Status::NotFound),
        ]
        .contains(&second)
}

/// The next save reuses the space of the lost change, and then writes over the
/// damaged copy. A cut there can put back exactly the damaged bytes. That copy
/// must not count again: its content is gone.
#[test]
fn a_damaged_copy_does_not_come_back_without_its_content() {
    for domain in [0, SYSTEM_DOMAIN] {
        let first = (domain * PER_DOMAIN) as u64;
        let write = |service: &mut Service, disk: &mut SimDisk, object, seed| {
            client(service, disk, domain).write(object, 0, b"note", 700, fill(object, seed))
        };
        let mut disk = SimDisk::v5();
        let mut service = Service::recover(EPOCH, false, &mut disk).unwrap();
        write(&mut service, &mut disk, first, 0).unwrap();
        // This one is lost. It is new, because the system domain wipes a
        // replaced record at once.
        write(&mut service, &mut disk, first + 1, 0).unwrap();
        let generation = service.table().generation;
        let mut wrong = Vec::new();
        // Keep one verified image per domain. A tear can leave every byte unchanged.
        let mut verified = None;
        let last = table::copy_sectors(service.table().format) - 1;
        // The first extension sector is written before the base; domain 0 has none.
        for index in [0, TABLE_SECTORS.min(last)] {
            let sector = table::address(Table::slot(generation), index) as usize;
            let start = SimDisk::from_image(damaged(&disk.settled(), &[sector]));
            let base = table::address(Table::slot(generation), 0);
            // Making the copy invalid works, fails once, never works, or is lost in a
            // reset by another program just before (0) or after (1) its write.
            for (once, never, reset) in [
                (None, None, None),
                (Some(0), None, None),
                (None, Some(base), None),
                (None, None, Some(0)),
                (None, None, Some(1)),
            ] {
                // Every write and flush of the mount and of the save after it.
                for crash_at in 0.. {
                    let mut disk = start.clone();
                    (disk.fail_once_at, disk.unwritable) = (once, never);
                    (disk.shared, disk.reset_at) = (reset.is_some(), reset);
                    disk.crash_at = Some(crash_at);
                    if let Ok(mut service) = Service::recover(EPOCH, false, &mut disk) {
                        assert_eq!(service.table().generation, generation - 1);
                        let saved = write(&mut service, &mut disk, first + 1, 9);
                        if !disk.crashed {
                            let expected = never.map_or(Ok(()), |_| Err(Status::Io));
                            assert_eq!(saved.map(|_| ()), expected);
                            assert!(!service.uncertain());
                        }
                    }
                    if !disk.crashed {
                        break;
                    }
                    for keep in 0..=disk.pending.len() {
                        // 101 is just past the damaged byte.
                        for tear in [None, Some(101)] {
                            let image = disk.crash_image(keep, tear);
                            if verified.as_ref() == Some(&image) {
                                continue;
                            }
                            if whole(image.clone(), domain, first) {
                                verified = Some(image);
                            } else {
                                wrong.push((index, once, never, reset, crash_at, keep, tear));
                            }
                        }
                    }
                }
            }
            // The mount alone changes nothing about the warning.
            let mut disk = start.clone();
            Service::recover(EPOCH, false, &mut disk).unwrap();
            let mut lost = Service::recover(EPOCH, false, &mut disk).unwrap();
            assert_eq!(lost.table().generation, generation - 1);
            assert_eq!(
                client(&mut lost, &mut disk, domain).change_lost(domain),
                Ok(true)
            );
        }
        assert!(wrong.is_empty(), "{} {:?}", wrong.len(), wrong.first());
    }
}

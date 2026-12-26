//! A damaged newest table copy leaves the state before it. The mount must say
//! so (#1862), and must stay silent when nothing that was saved can be missing.
mod common;

use common::{fill, Local, SimDisk};
use volume_core::{
    client::Client,
    service::Service,
    table::{self, Table},
    Status, PER_DOMAIN, SECTOR, SYSTEM_DOMAIN, TABLE_SECTORS, VOLUME_SECTORS_V4,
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

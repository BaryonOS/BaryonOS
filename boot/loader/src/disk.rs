//! The sector ranges of the update store and the data volume, for the kernel
//! (issue 1623, decision items 2 and 4).
//!
//! Only the firmware reads the partition table. This file compares what it
//! offers for each partition: Block I/O, the Hard Drive node that ends the
//! device path, and the EFI Partition Information Protocol (UEFI, chapters
//! "Protocols - Device Path Protocol" and "Protocols - Media Access").
use super::{aligned, check, serial, Failure, Firmware, Result};
use boot_protocol::disk::{Disk, Range, MIN_STORE_SECTORS};
use core::{mem::size_of, ptr, slice};
use r_efi::{
    efi,
    protocols::{block_io, device_path, partition_info},
};
use update_core::{SECTOR, STORE_SECTORS};

const _: () = assert!(MIN_STORE_SECTORS == STORE_SECTORS as u64);

/// 631a289b-50fb-4104-9a79-1d4ccc867fd9
const STORE_TYPE: efi::Guid = efi::Guid::from_fields(
    0x631a_289b,
    0x50fb,
    0x4104,
    0x9a,
    0x79,
    &[0x1d, 0x4c, 0xcc, 0x86, 0x7f, 0xd9],
);
/// 15348463-c8c8-4571-8db1-66969b99edfd
const DATA_TYPE: efi::Guid = efi::Guid::from_fields(
    0x1534_8463,
    0xc8c8,
    0x4571,
    0x8d,
    0xb1,
    &[0x66, 0x96, 0x9b, 0x99, 0xed, 0xfd],
);
/// Bytes of the longest device path that is followed.
const MAX_PATH: usize = 1024;

/// The record for the kernel. `store` is the handle that the store was found on.
pub fn find(fw: &Firmware, store: efi::Handle) -> Disk {
    ranges(fw, store).unwrap_or_else(|reason| {
        serial::write(b"BOOT:DISK:REJECTED:");
        serial::write(reason);
        serial::write(b"\n");
        Disk::Rejected
    })
}

fn ranges(fw: &Firmware, store: efi::Handle) -> Result<Disk> {
    let Some((disk, node)) = path(fw, store).and_then(hard_drive) else {
        return if media(fw, store)?.logical_partition {
            Err(b"DEVICE_PATH")
        } else {
            Ok(Disk::Unavailable)
        };
    };
    let (kind, store) = partition(fw, store, &node)?;
    if kind != STORE_TYPE {
        return Err(b"STORE_TYPE");
    }
    let mut guid = block_io::PROTOCOL_GUID;
    let mut count = 0usize;
    let mut handles: *mut efi::Handle = ptr::null_mut();
    // SAFETY: Live boot services; outputs are valid locals, search key is null for BY_PROTOCOL.
    let status = unsafe {
        (fw.services().locate_handle_buffer)(
            efi::BY_PROTOCOL,
            &mut guid,
            ptr::null_mut(),
            &mut count,
            &mut handles,
        )
    };
    check(status, b"LOCATE_BLOCK_IO")?;
    if !aligned(handles) {
        return Err(b"LOCATE_BLOCK_IO");
    }
    // SAFETY: The firmware filled `count` handles into the aligned pool buffer,
    // which nothing changes before it is freed below.
    let found = scan(fw, unsafe { slice::from_raw_parts(handles, count) }, disk);
    // SAFETY: Pool buffer came from LocateHandleBuffer; freed exactly once, after its last use.
    let _ = unsafe { (fw.services().free_pool)(handles.cast()) };
    let (data, sectors) = found?;
    match Disk::new(store, data, sectors) {
        Disk::Rejected => Err(b"RANGES"),
        disk => Ok(disk),
    }
}

/// The only data partition directly on the disk with this device path, and the
/// size of that disk.
fn scan(fw: &Firmware, handles: &[efi::Handle], disk: &[u8]) -> Result<(Range, u64)> {
    let (mut data, mut size) = (None, None);
    for &handle in handles {
        let Some(path) = path(fw, handle) else {
            continue;
        };
        if path.0 == disk {
            size = Some(sectors(fw, handle, false)?);
        } else if let Some((_, node)) = hard_drive(path).filter(|(parent, _)| *parent == disk) {
            let (kind, range) = partition(fw, handle, &node)?;
            if kind == DATA_TYPE && data.replace(range).is_some() {
                return Err(b"DATA_COUNT");
            }
        }
    }
    match (data, size) {
        (Some(data), Some(size)) => Ok((data, size)),
        (None, _) => Err(b"DATA_COUNT"),
        (_, None) => Err(b"DISK"),
    }
}

/// The device path of a handle without its end node, and where its last node
/// starts. `None` also for a path with a malformed node, with more than one
/// instance or without an end within `MAX_PATH`.
fn path(fw: &Firmware, handle: efi::Handle) -> Option<(&[u8], usize)> {
    const HEADER: usize = size_of::<device_path::Protocol>();
    let start = fw.protocol::<u8>(handle, device_path::PROTOCOL_GUID).ok()?;
    let (mut at, mut last) = (0, 0);
    while at <= MAX_PATH - HEADER {
        // SAFETY: Live firmware path. Every node before `at` has a valid length and is not the
        // end, so another header follows them. The header is four bytes without alignment.
        let node = unsafe { start.add(at).cast::<device_path::Protocol>().read() };
        let length = usize::from(u16::from_le_bytes(node.length));
        if node.r#type == device_path::TYPE_END {
            // SAFETY: The nodes before the end are `at` contiguous bytes of the live path, which
            // no driver replaces while this loader runs.
            let nodes = unsafe { slice::from_raw_parts(start, at) };
            return (node.sub_type == device_path::End::SUBTYPE_ENTIRE).then_some((nodes, last));
        }
        if length < HEADER {
            return None;
        }
        last = at;
        at += length;
    }
    None
}

/// Splits the path of a partition into the path of its disk and its own node.
fn hard_drive((path, last): (&[u8], usize)) -> Option<(&[u8], device_path::HardDriveMedia)> {
    let (disk, node) = path.split_at(last);
    if node.len() != size_of::<device_path::HardDriveMedia>()
        || node[0] != device_path::TYPE_MEDIA
        || node[1] != device_path::Media::SUBTYPE_HARDDRIVE
    {
        return None;
    }
    // SAFETY: Exactly the size of this packed type, which has no invalid values.
    Some((disk, unsafe {
        node.as_ptr().cast::<device_path::HardDriveMedia>().read()
    }))
}

/// Type and range of a partition, when its node, its table entry and its block
/// device agree on the range.
fn partition(
    fw: &Firmware,
    handle: efi::Handle,
    node: &device_path::HardDriveMedia,
) -> Result<(efi::Guid, Range)> {
    const ABSENT: Failure = b"PARTITION_INFO";
    let info = fw
        .protocol::<partition_info::Protocol>(handle, partition_info::PROTOCOL_GUID)
        .map_err(|_| ABSENT)?;
    // SAFETY: GUID-bound protocol data of the live driver; packed, without invalid values.
    let info = unsafe { *info };
    if info.r#type != partition_info::TYPE_GPT {
        return Err(ABSENT);
    }
    // SAFETY: The type says that the union holds an entry of a GUID partition table.
    let entry = unsafe { info.info.gpt };
    let range = Range {
        first: node.partition_start,
        count: node.partition_size,
    };
    let last = range
        .count
        .checked_sub(1)
        .and_then(|more| range.first.checked_add(more));
    if entry.starting_lba != range.first
        || Some(entry.ending_lba) != last
        || sectors(fw, handle, true)? != range.count
    {
        return Err(b"PARTITION_RANGE");
    }
    Ok((entry.partition_type_guid, range))
}

/// The size of a partition or of a whole disk that is fixed and has the block
/// size of the store.
fn sectors(fw: &Firmware, handle: efi::Handle, partition: bool) -> Result<u64> {
    let media = media(fw, handle)?;
    if !media.media_present
        || media.removable_media
        || media.block_size != SECTOR as u32
        || media.logical_partition != partition
    {
        return Err(b"MEDIA");
    }
    media.last_block.checked_add(1).ok_or(b"MEDIA")
}

fn media(fw: &Firmware, handle: efi::Handle) -> Result<block_io::Media> {
    let protocol = fw.protocol::<block_io::Protocol>(handle, block_io::PROTOCOL_GUID)?;
    // SAFETY: GUID-bound protocol instance; media pointer validated before the read.
    let media = unsafe { (*protocol).media };
    if !aligned(media) {
        return Err(b"MEDIA");
    }
    // SAFETY: Non-null aligned media description owned by the live driver.
    Ok(unsafe { *media })
}

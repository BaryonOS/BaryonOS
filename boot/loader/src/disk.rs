//! The sector ranges of the update store and the data volume, for the kernel
//! (issue 1623, decision items 2 and 4).
//!
//! Only the firmware reads the partition table. This file compares what it
//! offers for each partition: Block I/O, the Hard Drive node that ends the
//! device path, and the EFI Partition Information Protocol (UEFI, chapters
//! "Protocols - Device Path Protocol" and "Protocols - Media Access").
use super::{
    aligned, check, serial,
    signed::{connect_all, media},
    Failure, Firmware, Result,
};
use boot_protocol::disk::{pci_slot, Disk, Range, KERNEL_SLOT, MIN_STORE_SECTORS};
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
/// 508d6e8c-a345-42a9-b9eb-a61f90317d6f, the store on an installation medium.
const MEDIUM_STORE_TYPE: efi::Guid = efi::Guid::from_fields(
    0x508d_6e8c,
    0xa345,
    0x42a9,
    0xb9,
    0xeb,
    &[0xa6, 0x1f, 0x90, 0x31, 0x7d, 0x6f],
);
/// c12a7328-f81f-11d2-ba4b-00a0c93ec93b, the EFI system partition.
const FIRMWARE_TYPE: efi::Guid = efi::Guid::from_fields(
    0xc12a_7328,
    0xf81f,
    0x11d2,
    0xba,
    0x4b,
    &[0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b],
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

/// The record for the kernel. `store` is the handle that the store was found
/// on, `boot` the one that this loader was read from.
pub fn find(fw: &Firmware, store: efi::Handle, boot: efi::Handle) -> Disk {
    // A store outside a partition also needs an answer about the kernel's disk,
    // which a firmware that starts quickly may not have connected.
    let connected = match path(fw, store).and_then(hard_drive) {
        Some(_) => Ok(()),
        None => connect_all(fw),
    };
    // SAFETY: Live boot services at application level. Events at TPL_CALLBACK, where
    // firmware usually handles a device that comes or goes, wait until the data is
    // read. Events at TPL_NOTIFY and above still run.
    let level = unsafe { (fw.services().raise_tpl)(efi::TPL_CALLBACK) };
    let disk = connected.and_then(|()| ranges(fw, store, boot));
    // SAFETY: Restores the level that the call above returned.
    unsafe { (fw.services().restore_tpl)(level) };
    disk.unwrap_or_else(|reason| {
        serial::write(b"BOOT:DISK:REJECTED:");
        serial::write(reason);
        serial::write(b"\n");
        Disk::Rejected
    })
}

fn ranges(fw: &Firmware, store: efi::Handle, boot: efi::Handle) -> Result<Disk> {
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
    let disk = scan(
        fw,
        unsafe { slice::from_raw_parts(handles, count) },
        store,
        boot,
    );
    // SAFETY: Pool buffer came from LocateHandleBuffer; freed exactly once, after its last use.
    let _ = unsafe { (fw.services().free_pool)(handles.cast()) };
    disk
}

fn scan(
    fw: &Firmware,
    handles: &[efi::Handle],
    store: efi::Handle,
    boot: efi::Handle,
) -> Result<Disk> {
    let whole = path(fw, store).ok_or(b"DEVICE_PATH" as Failure)?;
    let Some((disk, node)) = hard_drive(whole) else {
        return if media(fw, store)?.logical_partition {
            Err(b"DEVICE_PATH")
        } else if handles.iter().any(|&handle| {
            path(fw, handle)
                .and_then(hard_drive)
                .is_some_and(|(disk, _)| disk == whole.0 || pci_slot(disk) == Some(KERNEL_SLOT))
        }) {
            // An old store on a disk that has a partition table since, or a kernel's disk
            // whose absolute sectors belong to its partitions.
            Err(b"PARTITIONED")
        } else {
            Ok(Disk::Unavailable)
        };
    };
    let whole = *handles
        .iter()
        .find(|&&handle| path(fw, handle).is_some_and(|path| path.0 == disk))
        .ok_or(b"DISK" as Failure)?;
    let (kind, store) = partition(fw, store, &node)?;
    match kind {
        MEDIUM_STORE_TYPE => {}
        // Only an installation medium may be a disk that a person takes out.
        STORE_TYPE if !media(fw, whole)?.removable_media => {}
        STORE_TYPE => return Err(b"MEDIA"),
        _ => return Err(b"STORE_TYPE"),
    }
    // Both partitions are on the disk that the system starts from.
    let (_, boot_node) = path(fw, boot)
        .and_then(hard_drive)
        .filter(|(parent, _)| *parent == disk)
        .ok_or(b"BOOT_DISK" as Failure)?;
    let mut data = None;
    for entry in partitions(fw, handles, disk) {
        let (kind, range) = entry?;
        if kind == DATA_TYPE && data.replace(range).is_some() {
            return Err(b"DATA_COUNT");
        }
    }
    let other = match (kind == STORE_TYPE, data) {
        (true, Some(data)) => data,
        // An installation medium has no data partition; it is told apart by its own type.
        (false, None) => match partition(fw, boot, &boot_node)? {
            (FIRMWARE_TYPE, range) => range,
            _ => return Err(b"FIRMWARE_TYPE"),
        },
        _ => return Err(b"DATA_COUNT"),
    };
    // Each of the two shares no sector with any other partition.
    for own in [store, other] {
        let shares = |entry: &Result<(_, Range)>| entry.is_ok_and(|(_, range)| range.overlaps(own));
        if partitions(fw, handles, disk).filter(shares).count() != 1 {
            return Err(b"OVERLAP");
        }
    }
    let count = sectors(fw, whole, false)?;
    let record = if kind == STORE_TYPE {
        // The kernel drives this disk itself, so it has to find it.
        Disk::new(store, other, count, pci_slot(disk).ok_or(b"SLOT" as Failure)?)
    } else {
        Disk::installer(store, other, count, guid(fw, whole)?)
    };
    match record {
        Disk::Rejected => Err(b"RANGES"),
        disk => Ok(disk),
    }
}

/// The GUID in the header of the partition table of this disk.
fn guid(fw: &Firmware, disk: efi::Handle) -> Result<[u8; 16]> {
    #[repr(align(4096))]
    struct Buffer([u8; SECTOR]);
    let mut buffer = Buffer([0; SECTOR]);
    let media = media(fw, disk)?;
    let protocol = fw.protocol::<block_io::Protocol>(disk, block_io::PROTOCOL_GUID)?;
    // SAFETY: Live Block I/O protocol of this handle; the buffer has one sector of the size
    // that `sectors` checked, and more than the alignment that a driver may ask.
    let status = unsafe {
        ((*protocol).read_blocks)(
            protocol,
            media.media_id,
            1,
            SECTOR,
            buffer.0.as_mut_ptr().cast(),
        )
    };
    check(status, b"PARTITION_TABLE")?;
    if buffer.0[..8] != *b"EFI PART" {
        return Err(b"PARTITION_TABLE");
    }
    let mut guid = [0; 16];
    guid.copy_from_slice(&buffer.0[56..72]);
    Ok(guid)
}

/// Type and range of every partition directly on the disk with this path.
fn partitions<'a>(
    fw: &'a Firmware,
    handles: &'a [efi::Handle],
    disk: &'a [u8],
) -> impl Iterator<Item = Result<(efi::Guid, Range)>> + 'a {
    handles.iter().filter_map(move |&handle| {
        let (parent, node) = hard_drive(path(fw, handle)?)?;
        (parent == disk).then(|| partition(fw, handle, &node))
    })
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
            // SAFETY: The nodes before the end are `at` contiguous bytes of the live path. The
            // firmware frees it only with its device, and this loader removes none.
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

/// By its type this partition holds an update store, whatever its sectors say.
pub fn is_store(fw: &Firmware, handle: efi::Handle) -> bool {
    kind(fw, handle).is_some_and(|kind| kind == STORE_TYPE || kind == MEDIUM_STORE_TYPE)
}

/// By its type this partition is the store of an installation medium. The type
/// is not signed: it only takes away what another store may start.
#[cfg(feature = "product-boot-test")]
pub fn is_medium(fw: &Firmware, handle: efi::Handle) -> bool {
    kind(fw, handle) == Some(MEDIUM_STORE_TYPE)
}

fn kind(fw: &Firmware, handle: efi::Handle) -> Option<efi::Guid> {
    let Ok(info) = fw.protocol::<partition_info::Protocol>(handle, partition_info::PROTOCOL_GUID)
    else {
        return None;
    };
    // SAFETY: GUID-bound protocol data of the live driver; packed, without invalid values.
    let info = unsafe { *info };
    if info.r#type != partition_info::TYPE_GPT {
        return None;
    }
    // SAFETY: The type says that the union holds an entry of a GUID partition table.
    let kind = unsafe { info.info.gpt }.partition_type_guid;
    Some(kind)
}

/// Both are partitions of the same disk.
pub fn together(fw: &Firmware, one: efi::Handle, other: efi::Handle) -> bool {
    let disk = |handle| Some(hard_drive(path(fw, handle)?)?.0);
    disk(one).is_some_and(|one| disk(other) == Some(one))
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

/// The size of a partition or of a whole disk that has the block size of the store.
fn sectors(fw: &Firmware, handle: efi::Handle, partition: bool) -> Result<u64> {
    let media = media(fw, handle)?;
    if !media.media_present
        || media.block_size != SECTOR as u32
        || media.logical_partition != partition
    {
        return Err(b"MEDIA");
    }
    media.last_block.checked_add(1).ok_or(b"MEDIA")
}

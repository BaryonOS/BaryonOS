//! The boot disk for the kernel: the sector ranges of the update store and the data
//! volume (issue 1623, decision items 2 and 4), its place and which disk it is
//! (issue 1755).
//!
//! Only the firmware reads the partitions. This file compares what it offers for
//! each one: Block I/O, the Hard Drive node that ends the device path, and the EFI
//! Partition Information Protocol (UEFI, chapters "Protocols - Device Path
//! Protocol" and "Protocols - Media Access"). It reads the header of the table
//! itself, for the GUID of the disk. That GUID is never printed.
use super::{
    aligned, check, serial,
    signed::media,
    Failure, Firmware, Result,
};
use boot_protocol::{
    boot_disk::{last_bus, locate, BootDisk, Drive, Guid, Identity, Kind, DESCRIPTOR},
    disk::{Range, KERNEL_SLOT, MIN_STORE_SECTORS},
    gpt,
};
use core::{ffi::c_void, mem::size_of, ptr, slice};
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
/// Bytes of the longest list of resources of a root bridge that is read.
const MAX_RESOURCES: usize = 1024;

/// 2f707ebb-4a1a-11d4-9a38-0090273fc14d
const ROOT_BRIDGE_GUID: efi::Guid = efi::Guid::from_fields(
    0x2f70_7ebb,
    0x4a1a,
    0x11d4,
    0x9a,
    0x38,
    &[0x00, 0x90, 0x27, 0x3f, 0xc1, 0x4d],
);
/// EFI_PCI_ROOT_BRIDGE_IO_PROTOCOL (UEFI 2.11, section 14.2), which `r-efi` does not have.
#[repr(C)]
struct RootBridge {
    parent: efi::Handle,
    /// PollMem up to and including SetAttributes; Mem, Io and Pci are two each.
    others: [*mut c_void; 16],
    configuration: extern "efiapi" fn(*mut Self, *mut *mut c_void) -> efi::Status,
    segment: u32,
}

/// Firmware observations for the preview only. No handle or identifier crosses the handoff.
#[derive(Default)]
pub struct OtherStorage {
    nvme: bool,
    sata: bool,
}

impl OtherStorage {
    fn observe(&mut self, nodes: &[u8], last: usize) {
        // UEFI 2.11 section 10.3, SATA messaging device path. Keep this
        // separate from locate: the kernel cannot open a SATA drive yet.
        if matches!(&nodes[last..], [device_path::TYPE_MESSAGING, 18, 10, 0, _, _, _, _, _, _]) {
            self.sata = true;
        } else if matches!(locate(nodes), Some((_, Kind::Nvme { .. }))) {
            self.nvme = true;
        }
    }

    pub fn label(&self) -> Option<&'static [u8]> {
        match (self.nvme, self.sata) {
            (true, true) => Some(b"NVMe and SATA"),
            (true, false) => Some(b"NVMe"),
            (false, true) => Some(b"SATA"),
            (false, false) => None,
        }
    }
}

/// The record for the kernel. `store` is the handle that the store was found
/// on, `boot` the one that this loader was read from, `scratch` one page of our own.
/// The caller has offered every device to every driver, so that a copy of this disk is seen
/// when the firmware can use it.
pub fn find(fw: &Firmware, store: efi::Handle, boot: efi::Handle, scratch: u64) -> Result<(BootDisk, OtherStorage)> {
    // SAFETY: Live boot services at application level. Events at TPL_CALLBACK, where
    // firmware usually handles a device that comes or goes, wait until the data is
    // read. Events at TPL_NOTIFY and above still run.
    let level = unsafe { (fw.services().raise_tpl)(efi::TPL_CALLBACK) };
    let disk = ranges(fw, store, boot, scratch);
    // SAFETY: Restores the level that the call above returned.
    unsafe { (fw.services().restore_tpl)(level) };
    if let Err(reason) = disk {
        // Stop only after restoring the firmware priority and releasing the handles.
        if matches!(reason, b"COPY" | b"OTHER_UNREAD") {
            return Err(reason);
        }
        serial::write(b"BOOT:DISK:REJECTED:");
        serial::write(reason);
        serial::write(b"\n");
        return Ok((BootDisk::Rejected, OtherStorage::default()));
    }
    disk
}

fn ranges(
    fw: &Firmware,
    store: efi::Handle,
    boot: efi::Handle,
    scratch: u64,
) -> Result<(BootDisk, OtherStorage)> {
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
        scratch,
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
    scratch: u64,
) -> Result<(BootDisk, OtherStorage)> {
    let whole = path(fw, store).ok_or(b"DEVICE_PATH" as Failure)?;
    let Some((disk, node)) = hard_drive(whole) else {
        return if media(fw, store)?.logical_partition {
            Err(b"DEVICE_PATH")
        } else if handles.iter().any(|&handle| {
            path(fw, handle)
                .and_then(hard_drive)
                .is_some_and(|(disk, _)| disk == whole.0 || is_kernel_disk(disk))
        }) {
            // An old store on a disk that has a partition table since, or a kernel's disk
            // whose absolute sectors belong to its partitions.
            Err(b"PARTITIONED")
        } else {
            Ok((BootDisk::Unavailable, OtherStorage::default()))
        };
    };
    let (kind, store) = partition(fw, store, &node)?;
    if kind != STORE_TYPE && kind != MEDIUM_STORE_TYPE {
        return Err(b"STORE_TYPE");
    }
    // The boot and store partitions must have the same parent.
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
    let whole = *handles
        .iter()
        .find(|&&handle| path(fw, handle).is_some_and(|path| path.0 == disk))
        .ok_or(b"DISK" as Failure)?;
    if kind == STORE_TYPE && media(fw, whole)?.removable_media {
        return Err(b"MEDIA");
    }
    let sectors = sectors(&media(fw, whole)?, false)?;
    let guid = match guid(fw, whole, scratch)? {
        Some(guid) => guid,
        None => return Err(b"TABLE"),
    };
    // A missing or invalid GPT cannot match. A failed read leaves identity unknown.
    // A confirmed copy takes priority regardless of the firmware's enumeration order.
    let mut unreadable = false;
    let mut storage = OtherStorage::default();
    for &handle in handles {
        if handle == whole {
            continue;
        }
        let route = path(fw, handle);
        if route.is_some_and(|(nodes, _)| nodes == disk) {
            continue;
        }
        let Ok(info) = media(fw, handle) else { continue };
        if kind == MEDIUM_STORE_TYPE && info.media_present && !info.logical_partition {
            if let Some((nodes, last)) = route {
                storage.observe(nodes, last);
            }
        }
        if self::sectors(&info, false) != Ok(sectors) {
            continue;
        }
        match self::guid(fw, handle, scratch) {
            Ok(Some(other)) if other == guid => return Err(b"COPY"),
            Ok(_) | Err(b"TABLE") => {}
            Err(_) => unreadable = true,
        }
    }
    if unreadable {
        return Err(b"OTHER_UNREAD");
    }
    let identity = Identity { sector_bytes: SECTOR as u32, sectors, guid };
    let last_bus = root_buses(fw, whole);
    let record = match locate(disk) {
        Some((path, driver)) => {
            let drive = Drive { path, kind: driver, identity };
            if kind == STORE_TYPE {
                BootDisk::new(store, other, drive, last_bus)
            } else {
                BootDisk::installer(store, other, drive, last_bus)
            }
        }
        None if kind == MEDIUM_STORE_TYPE => BootDisk::firmware_medium(store, other, identity, last_bus),
        None => return Err(b"SLOT"),
    };
    match record {
        BootDisk::Rejected => Err(b"RANGES"),
        disk => Ok((disk, storage)),
    }
}

/// The virtio disk whose absolute sectors the kernel uses without a record.
fn is_kernel_disk(disk: &[u8]) -> bool {
    locate(disk).is_some_and(|(place, kind)| kind == Kind::Virtio && place.steps() == [KERNEL_SLOT])
}

/// The GUID in the partition table of a whole disk with the block size of the store. `None`:
/// the disk was read and has no table.
fn guid(fw: &Firmware, handle: efi::Handle, scratch: u64) -> Result<Option<Guid>> {
    let media = media(fw, handle)?;
    let sectors = sectors(&media, false)?;
    let protocol = fw.protocol::<block_io::Protocol>(handle, block_io::PROTOCOL_GUID)?;
    // SAFETY: Live protocol of this handle; `sectors` checked that a block is one sector, and
    // the scratch page is our own and larger than that.
    let status = unsafe {
        ((*protocol).read_blocks)(protocol, media.media_id, 1, SECTOR, scratch as *mut c_void)
    };
    check(status, b"TABLE_READ")?;
    // SAFETY: The firmware wrote this one sector. Nothing changes it while it is borrowed.
    let header = unsafe { slice::from_raw_parts(scratch as *const u8, SECTOR) };
    gpt::disk_guid(header, sectors).map_err(|_| b"TABLE" as Failure)
}

/// The last bus of the first root bus. 0 without a clear answer of the firmware: then only a
/// disk directly on that bus can be recorded.
fn root_buses(fw: &Firmware, disk: efi::Handle) -> u8 {
    /// The ACPI node of the root bus, which `locate` checked.
    const ROOT_NODE: usize = 12;
    let Ok(start) = fw.protocol::<device_path::Protocol>(disk, device_path::PROTOCOL_GUID) else {
        return 0;
    };
    let mut protocol = ROOT_BRIDGE_GUID;
    let (mut rest, mut handle) = (start, ptr::null_mut());
    // SAFETY: Live boot services and device path; the outputs are valid locals.
    let status =
        unsafe { (fw.services().locate_device_path)(&mut protocol, &mut rest, &mut handle) };
    if status != efi::Status::SUCCESS || rest as usize != start as usize + ROOT_NODE {
        return 0;
    }
    let Ok(bridge) = fw.protocol::<RootBridge>(handle, ROOT_BRIDGE_GUID) else {
        return 0;
    };
    let mut list = ptr::null_mut();
    // SAFETY: Live protocol of the layout that its GUID names. Bus numbers of another PCI
    // segment say nothing about the one that the kernel uses.
    let known = unsafe {
        (*bridge).segment == 0
            && ((*bridge).configuration)(bridge, &mut list) == efi::Status::SUCCESS
    };
    let list = list.cast::<u8>();
    if !known || !aligned(list) {
        return 0;
    }
    let mut at = 0;
    while at + DESCRIPTOR <= MAX_RESOURCES {
        // SAFETY: Every descriptor before `at` is complete and is not the end tag, so another
        // one follows. The end tag has two bytes, and only its first is read here.
        match unsafe { list.add(at).read() } {
            // SAFETY: The two bytes after this tag are always its length.
            0x8a if unsafe { list.add(at + 1).cast::<[u8; 2]>().read() } == [0x2b, 0] => {
                at += DESCRIPTOR
            }
            // SAFETY: The descriptors before the end tag and its two bytes are one list of the
            // firmware, which the caller does not free and nothing changes here.
            0x79 => return last_bus(unsafe { slice::from_raw_parts(list, at + 2) }),
            _ => return 0,
        }
    }
    0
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
        || sectors(&media(fw, handle)?, true)? != range.count
    {
        return Err(b"PARTITION_RANGE");
    }
    Ok((entry.partition_type_guid, range))
}

/// The size of a partition or of a whole disk that has the block
/// size of the store.
fn sectors(media: &block_io::Media, partition: bool) -> Result<u64> {
    if !media.media_present
        || media.block_size != SECTOR as u32
        || media.logical_partition != partition
    {
        return Err(b"MEDIA");
    }
    media.last_block.checked_add(1).ok_or(b"MEDIA")
}

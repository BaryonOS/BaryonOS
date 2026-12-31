//! What only the firmware can tell or give for devices behind bridges: the last bus of root
//! bus 0, and 2 MiB in one piece for the device table of an AMD IOMMU. Without an answer the
//! kernel follows no bridge, and keeps USB off.
use super::{aligned, Firmware};
use boot_protocol::{
    acpi::{root_has, Error, PhysicalRead, MAX_TABLE_SIZE},
    boot_disk::{last_bus, DESCRIPTOR},
    pci_root::{PciRoot, AMD_TABLE_PAGES},
};
use core::{ffi::c_void, ptr, slice};
use r_efi::efi;

/// Bytes of the longest list of resources of a root bridge that is read.
const MAX_RESOURCES: usize = 1024;

/// 2f707ebb-4a1a-11d4-9a38-0090273fc14d
pub const ROOT_BRIDGE_GUID: efi::Guid = efi::Guid::from_fields(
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

/// Identity-mapped physical reads of firmware ACPI tables before EBS.
pub struct Physical;
impl PhysicalRead for Physical {
    fn read(&mut self, address: u64, output: &mut [u8]) -> Result<(), Error> {
        if address == 0 || address.checked_add(output.len() as u64).is_none() {
            return Err(Error::Address);
        }
        // SAFETY: Before EBS, UEFI identity-maps memory and the firmware's ACPI
        // tables are trusted like its protocol pointers (M1); the span does not
        // wrap and is copied into a live caller buffer of that length.
        unsafe {
            ptr::copy_nonoverlapping(
                address as usize as *const u8,
                output.as_mut_ptr(),
                output.len(),
            )
        };
        Ok(())
    }
}

pub fn collect(fw: &Firmware) -> PciRoot {
    let mut root = [0u8; MAX_TABLE_SIZE];
    let amd = root_has(&fw.acpi_handoff, &mut Physical, &mut root, b"IVRS") == Ok(true);
    let table = if amd {
        fw.pages(AMD_TABLE_PAGES as usize, efi::LOADER_DATA, None)
            .unwrap_or(0)
    } else {
        0
    };
    PciRoot::new(first_root(fw), table).unwrap_or_default()
}

/// The last bus of the only root that starts at bus 0. 0 without a clear answer.
fn first_root(fw: &Firmware) -> u8 {
    let (mut guid, mut count, mut handles) = (ROOT_BRIDGE_GUID, 0, ptr::null_mut());
    // SAFETY: Live boot services; the outputs are valid locals.
    let status = unsafe {
        (fw.services().locate_handle_buffer)(
            efi::BY_PROTOCOL,
            &mut guid,
            ptr::null_mut(),
            &mut count,
            &mut handles,
        )
    };
    if status != efi::Status::SUCCESS || !aligned(handles) {
        return 0;
    }
    let mut last = 0;
    for index in 0..count {
        // SAFETY: The firmware filled `count` handles into this aligned pool buffer.
        let found = buses(fw, unsafe { handles.add(index).read() });
        if found != 0 && last != 0 {
            last = 0;
            break;
        }
        last = last.max(found);
    }
    // SAFETY: The buffer came from the pool above, and nothing uses it after this. It stays
    // behind when the firmware refuses.
    let _ = unsafe { (fw.services().free_pool)(handles.cast()) };
    last
}

/// The last bus of this root bridge. 0 unless it starts at bus 0 of PCI segment 0.
pub fn buses(fw: &Firmware, handle: efi::Handle) -> u8 {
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

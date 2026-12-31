//! Optional BAR5 observation before the final memory map. PCI configuration
//! and firmware resource descriptions only. The kernel must revalidate both
//! the PCI function and the mapping before use.
use super::{aligned, Firmware};
use boot_protocol::pci_bar::{Abar, Function, RESOURCE_SIZE};
use core::{mem::size_of, ptr, slice};
use r_efi::{efi, protocols::pci_io};

/// # Safety
/// On SUCCESS, a non-null buffer must be a live UEFI pool allocation belonging
/// to the caller. The callback may only return values independent of the pool.
unsafe fn with_pool<T, R>(
    status: efi::Status,
    buffer: *mut T,
    free: efi::BootFreePool,
    inspect: impl FnOnce(*mut T) -> Option<R>,
) -> Option<R> {
    // Even a non-null Resources output can already have been freed on error.
    if status != efi::Status::SUCCESS || buffer.is_null() {
        return None;
    }
    let result = inspect(buffer);
    // SAFETY: Ownership transferred on success. No data in result borrows this allocation.
    let released = unsafe { free(buffer.cast()) };
    if released == efi::Status::SUCCESS {
        result
    } else {
        None
    }
}

/// # Safety
/// A successful GetBarAttributes returned this complete resource list
/// (UEFI 2.10A tables 14.37 and 14.38). No byte count accompanies the pointer.
unsafe fn copy_resource(p: *const u8) -> Option<[u8; RESOURCE_SIZE]> {
    // SAFETY: A list starts with a descriptor tag. Even an End Tag can be shorter
    // than a large descriptor's three-byte header.
    if unsafe { p.read() } != 0x8a {
        return None;
    }
    // SAFETY: The QWORD descriptor has a three-byte header, with unaligned bytes.
    let header = unsafe { p.cast::<[u8; 3]>().read() };
    if header != [0x8a, 0x2b, 0] {
        return None;
    }
    // SAFETY: The advertised 43 payload bytes are followed by at least the
    // two-byte End Tag or another QWORD descriptor. The parser rejects the latter.
    Some(unsafe { p.cast::<[u8; RESOURCE_SIZE]>().read() })
}

struct Controller(*mut pci_io::Protocol);

impl Controller {
    fn config(&self) -> Option<[u32; 10]> {
        let mut words = [0u32; 10];
        // SAFETY: Live PCI I/O instance from HandleProtocol, reading ten
        // consecutive DWORDs from configuration offset zero into aligned storage.
        let status = unsafe {
            ((*self.0).pci.read)(
                self.0,
                pci_io::WIDTH_UINT32,
                0,
                words.len(),
                words.as_mut_ptr().cast(),
            )
        };
        (status == efi::Status::SUCCESS).then_some(words)
    }

    fn location(&self) -> Option<(u16, u8, u8)> {
        let (mut segment, mut bus, mut device, mut function) = (0, 0, 0, 0);
        // SAFETY: Same live protocol instance. Four separate UINTN outputs.
        let status = unsafe {
            ((*self.0).get_location)(self.0, &mut segment, &mut bus, &mut device, &mut function)
        };
        if status != efi::Status::SUCCESS || device >= 32 || function >= 8 {
            return None;
        }
        Some((
            segment.try_into().ok()?,
            bus.try_into().ok()?,
            (device << 3 | function) as u8,
        ))
    }

    fn window(&self, fw: &Firmware, function: Function) -> Option<Abar> {
        let mut resources = ptr::null_mut();
        // SAFETY: Live PCI I/O instance, BAR index 5. Supports is optional
        // and the Resources out-pointer is valid until the call returns.
        let status =
            unsafe { ((*self.0).get_bar_attributes)(self.0, 5, ptr::null_mut(), &mut resources) };
        // SAFETY: Only a successful call transfers a complete pool-allocated
        // descriptor list. Copy before releasing it, including on parse failure.
        let bytes = unsafe {
            with_pool(
                status,
                resources.cast::<u8>(),
                fw.services().free_pool,
                |p| copy_resource(p),
            )
        }?;
        Abar::from_uefi(function, &bytes)
    }
}

/// Require a type-zero AHCI function with memory decoding enabled. Step over
/// 64-bit BAR pairs so BAR4's upper half can never be mistaken for BAR5.
fn snapshot(words: &[u32; 10], (segment, bus, devfn): (u16, u8, u8)) -> Option<(Function, u64)> {
    let command = words[1] as u16;
    if words[2] >> 8 != 0x010601
        || words[3] & 0x007f_0000 != 0
        || command == u16::MAX
        || command & 2 == 0
    {
        return None;
    }
    let mut index = 4;
    while index < 9 {
        index += match words[index] & 7 {
            4 => 2,
            6 => return None,
            _ => 1,
        };
    }
    let base = words[9];
    if index != 9 || base == 0 || base & 15 != 0 {
        return None;
    }
    let function = Function {
        segment,
        bus,
        devfn,
        vendor_id: words[0] as u16,
        device_id: (words[0] >> 16) as u16,
    };
    Some((function, base.into()))
}

fn scan(fw: &Firmware, handles: &[efi::Handle]) -> Option<Abar> {
    let mut result = None;
    for &handle in handles {
        if handle.is_null() {
            return None;
        }
        let controller = Controller(fw.protocol(handle, pci_io::PROTOCOL_GUID).ok()?);
        let config = controller.config()?;
        if matches!(config[0] as u16, 0 | u16::MAX) {
            return None;
        }
        if config[2] >> 8 != 0x010601 {
            continue;
        }
        if result.is_some() {
            return None;
        }
        let (function, base) = snapshot(&config, controller.location()?)?;
        let bar = controller.window(fw, function)?;
        if bar.window().start != base
            || fw.protocol(handle, pci_io::PROTOCOL_GUID).ok()? != controller.0
            || snapshot(&controller.config()?, controller.location()?)? != (function, base)
        {
            return None;
        }
        result = Some(bar);
    }
    result
}

pub(super) fn collect(fw: &Firmware) -> Option<Abar> {
    let mut guid = pci_io::PROTOCOL_GUID;
    let mut count = 0;
    let mut handles: *mut efi::Handle = ptr::null_mut();
    // SAFETY: Live services and writable output locals. BY_PROTOCOL needs no search key.
    let status = unsafe {
        (fw.services().locate_handle_buffer)(
            efi::BY_PROTOCOL,
            &mut guid,
            ptr::null_mut(),
            &mut count,
            &mut handles,
        )
    };
    // SAFETY: On success, the firmware transfers a pool buffer of count handles.
    // The aligned, bounded slice is borrowed only for this scan.
    unsafe {
        with_pool(status, handles, fw.services().free_pool, |p| {
            let bytes = count.checked_mul(size_of::<efi::Handle>())?;
            if !aligned(p) || bytes > isize::MAX as usize || p.addr().checked_add(bytes).is_none() {
                return None;
            }
            scan(fw, slice::from_raw_parts(p, count))
        })
    }
}

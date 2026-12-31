
#[cfg(all(feature = "signed-boot", not(feature = "signed-boot-test")))]
compile_error!(
    "signed-boot requires an explicit signing policy; TEST anchors require signed-boot-test"
);

// The HAUTH TEST paths write TPM NV and hierarchy auth; the product loader must never.
#[cfg(all(feature = "product-boot-test", feature = "tpm-hauth-verify-test"))]
compile_error!("product-boot-test cannot be combined with any tpm-hauth-*-test feature");
#[cfg(all(feature = "product-boot-test", feature = "desktop-phase-test"))]
compile_error!("product-boot-test extends PCR 13 itself, after its decision");
// The product loader writes no floor; policy ingress raises the policy floor.
#[cfg(all(feature = "product-boot-test", feature = "policy-ingress-test"))]
compile_error!("product-boot-test cannot be combined with policy-ingress-test");

#[cfg(feature = "product-boot-test")]
mod abar;
#[cfg(feature = "product-boot-test")]
mod disk;
#[cfg(feature = "framebuffer")]
mod graphics;
#[cfg(feature = "hw-inventory")]
mod inventory_screen;
mod memory;
mod pci_root;
#[cfg(feature = "product-boot-test")]
mod random;
#[cfg(feature = "product-boot-test")]
mod screen;
mod serial;
mod session;
mod watchdog;
#[cfg(feature = "signed-boot-test")]
mod signed;
#[cfg(feature = "tpm-hauth-verify-test")]
mod tpm_hauth;
#[cfg(any(
    feature = "tpm-loader-probe-test",
    feature = "product-boot-test",
    feature = "desktop-phase-test"
))]
mod tpm_probe;

use boot_protocol::{
    acpi::{AcpiHandoff, HANDOFF_OFFSET, SOURCE_ACPI_10, SOURCE_ACPI_20},
    BootInfo, ABI_MAJOR, ABI_MINOR, ALLOCATION_LIMIT, KERNEL_LEN, LOADER_LIMIT, KERNEL_START, MAGIC, MAP_LIMIT,
    PAGE_SIZE, STACK_LEN,
};
use core::{
    arch::{asm, global_asm},
    ffi::c_void,
    mem::{align_of, size_of},
    ptr,
};
use r_efi::{
    efi,
    protocols::{file, loaded_image, simple_file_system},
};

/// "\kernel.elf" as a terminated UTF-16 path.
const KERNEL_PATH: [u16; 12] = [92, 107, 101, 114, 110, 101, 108, 46, 101, 108, 102, 0];
const _: () = assert!(KERNEL_PATH[KERNEL_PATH.len() - 1] == 0);

// A returning kernel ends with QEMU exit 0x11 in a virtual machine. On a physical PC, and in
// the hw-inventory loader, it only halts (H06-T5).
global_asm!(
    include_str!("handoff.S"),
    halt_only = const cfg!(feature = "hw-inventory") as u8
);
extern "efiapi" {
    fn handoff(entry: u64, info: u64, stack_top: u64) -> !;
}

type Failure = &'static [u8];
type Result<T> = core::result::Result<T, Failure>;

fn check(status: efi::Status, code: Failure) -> Result<()> {
    if status == efi::Status::SUCCESS {
        Ok(())
    } else {
        Err(code)
    }
}
fn aligned<T>(p: *const T) -> bool {
    !p.is_null() && (p as usize).is_multiple_of(align_of::<T>())
}
fn page_round(n: u64) -> Result<u64> {
    n.checked_add(PAGE_SIZE - 1)
        .map(|v| v & !(PAGE_SIZE - 1))
        .ok_or(b"RANGE_OVERFLOW")
}

/// Present only before finalization. No Drop implementation or global service pointer.
struct Firmware {
    services: *mut efi::BootServices,
    acpi_handoff: AcpiHandoff,
    #[cfg(feature = "product-boot-test")]
    table: *const efi::SystemTable,
    #[cfg_attr(
        not(any(feature = "signed-boot", feature = "hw-inventory")),
        allow(dead_code)
    )]
    runtime: *mut efi::RuntimeServices,
}

const FILE_ABSENT: &[u8] = b"KERNEL_OPEN";

impl Firmware {
    /// # Safety
    /// `table` must be the live UEFI entry argument, valid for SystemTable reads.
    /// The firmware and its service/protocol function pointers are trusted in M1.
    unsafe fn new(image: efi::Handle, table: *mut efi::SystemTable) -> Result<Self> {
        if image.is_null() || !aligned(table) {
            return Err(b"FIRMWARE_POINTER");
        }
        // SAFETY: UEFI supplies a live aligned SystemTable; checked null/alignment.
        let table = unsafe { &*table };
        if table.hdr.signature != efi::SYSTEM_TABLE_SIGNATURE
            || table.hdr.revision < efi::SYSTEM_TABLE_REVISION_2_00
            || (table.hdr.header_size as usize) < size_of::<efi::SystemTable>()
            || !aligned(table.boot_services)
            || !aligned(table.runtime_services)
        {
            return Err(b"SYSTEM_TABLE");
        }
        // SAFETY: Live firmware owns this runtime table; only its header is read here.
        let runtime = unsafe { &*table.runtime_services };
        if runtime.hdr.signature != efi::RUNTIME_SERVICES_SIGNATURE
            || (runtime.hdr.header_size as usize) < size_of::<efi::RuntimeServices>()
        {
            return Err(b"RUNTIME_SERVICES_TABLE");
        }
        // SAFETY: Live firmware owns this complete services table before EBS.
        let services = unsafe { &*table.boot_services };
        if services.hdr.signature != efi::BOOT_SERVICES_SIGNATURE
            || services.hdr.revision < efi::SYSTEM_TABLE_REVISION_2_00
            || (services.hdr.header_size as usize) < size_of::<efi::BootServices>()
        {
            return Err(b"BOOT_SERVICES_TABLE");
        }
        let fw = Self {
            services: table.boot_services,
            acpi_handoff: capture_acpi_handoff(table),
            #[cfg(feature = "product-boot-test")]
            table,
            runtime: table.runtime_services,
        };
        #[cfg(feature = "product-boot-test")]
        // SAFETY: The live system table names it, and `freeze` closes it.
        unsafe {
            screen::open(table.con_out);
        }
        #[cfg(feature = "hw-inventory")]
        // SAFETY: The live system table names it, and `transfer` closes it.
        unsafe {
            inventory_screen::open(table.con_out);
        }
        // SAFETY: Live service, disable watchdog; zero data size permits null data.
        check(
            unsafe { (services.set_watchdog_timer)(0, 0, 0, ptr::null_mut()) },
            b"WATCHDOG",
        )?;
        Ok(fw)
    }

    /// Offers every device to every driver. A driver that starts here may add an ACPI table,
    /// so the place of the tables is read again.
    #[cfg(feature = "product-boot-test")]
    fn connected(mut self) -> Result<Self> {
        signed::connect_all(&self)?;
        // SAFETY: `new` validated this live table; boot services have not ended.
        self.acpi_handoff = capture_acpi_handoff(unsafe { &*self.table });
        Ok(self)
    }

    fn services(&self) -> &efi::BootServices {
        // SAFETY: Firmware exists only in live preparatory phase; freeze consumes it.
        unsafe { &*self.services }
    }

    /// Variable services, used before ExitBootServices only (version floor,
    /// HW-INV SecureBoot observation, language).
    fn runtime(&self) -> &efi::RuntimeServices {
        // SAFETY: Validated at construction; the live phase ends at freeze.
        unsafe { &*self.runtime }
    }

    fn pages(&self, pages: usize, kind: efi::MemoryType, address: Option<u64>) -> Result<u64> {
        let length = (pages as u64)
            .checked_mul(PAGE_SIZE)
            .ok_or(b"ALLOC_RANGE" as Failure)?;
        let mut base = address.unwrap_or(ALLOCATION_LIMIT - 1);
        let allocation = if address.is_some() {
            efi::ALLOCATE_ADDRESS
        } else {
            efi::ALLOCATE_MAX_ADDRESS
        };
        // SAFETY: Live service, valid mutable output; no Rust references point into new allocation.
        let status =
            unsafe { (self.services().allocate_pages)(allocation, kind, pages, &mut base) };
        if status != efi::Status::SUCCESS {
            self.diagnose_allocation(status, address.unwrap_or(ALLOCATION_LIMIT - 1), length, kind);
            return Err(if address.is_some() {
                b"KERNEL_RESERVATION"
            } else {
                b"ALLOC_PAGES"
            });
        }
        if base == 0
            || !base.is_multiple_of(PAGE_SIZE)
            || base
                .checked_add(length)
                .filter(|end| *end <= ALLOCATION_LIMIT)
                .is_none()
            || address.is_some_and(|wanted| wanted != base)
        {
            return Err(b"ALLOC_RANGE");
        }
        Ok(base)
    }

    /// Terminal diagnostics only: fixed numeric guest metadata, no allocation or contents.
    fn diagnose_allocation(&self, status: efi::Status, address: u64, length: u64, kind: u32) {
        serial::init();
        serial::write(b"DIAG:ALLOC status=");
        serial::hex(status.as_usize() as u64);
        serial::write(b" address=");
        serial::hex(address);
        serial::write(b" length=");
        serial::hex(length);
        serial::write(b" type=");
        serial::hex(u64::from(kind));
        serial::write(b"\n");
        static mut DIAG_MAP: [u64; 8192] = [0; 8192];
        let buffer = ptr::addr_of_mut!(DIAG_MAP).cast::<efi::MemoryDescriptor>();
        let mut size = 65536;
        let (mut key, mut stride, mut version) = (0, 0, 0);
        // SAFETY: Single-threaded terminal path before EBS. Static u64 backing
        // provides alignment and 64 KiB exclusive capacity; no Rust reference aliases it.
        let result = unsafe {
            (self.services().get_memory_map)(&mut size, buffer, &mut key, &mut stride, &mut version)
        };
        if result != efi::Status::SUCCESS || size > 65536 || stride > u32::MAX as usize {
            serial::write(b"DIAG:MAP_UNAVAILABLE\n");
            return;
        }
        // SAFETY: Firmware returned initialized bytes within the fixed capacity.
        // No later firmware write or concurrent diagnostic can mutate this buffer.
        let bytes = unsafe { core::slice::from_raw_parts(buffer.cast::<u8>(), size) };
        let Ok(map) = boot_protocol::MemoryMap::new(bytes, stride as u32, version) else {
            serial::write(b"DIAG:MAP_INVALID\n");
            return;
        };
        let mut shown = 0;
        for index in 0..map.len() {
            let descriptor = map.descriptor(index).unwrap();
            if descriptor.physical_start >= 64 * 1024 * 1024 {
                continue;
            }
            if shown == 64 {
                serial::write(b"DIAG:MAP_TRUNCATED\n");
                break;
            }
            serial::write(b"DIAG:MAP type=");
            serial::hex(u64::from(descriptor.memory_type));
            serial::write(b" start=");
            serial::hex(descriptor.physical_start);
            serial::write(b" pages=");
            serial::hex(descriptor.number_of_pages);
            serial::write(b" attributes=");
            serial::hex(descriptor.attributes);
            serial::write(b"\n");
            shown += 1;
        }
    }

    fn free_pages(&self, address: u64, pages: usize) -> Result<()> {
        // SAFETY: Callers supply exact previously allocated pages, after all views expire.
        check(
            unsafe { (self.services().free_pages)(address, pages) },
            b"FREE_PAGES",
        )
    }

    fn protocol<T>(&self, handle: efi::Handle, mut guid: efi::Guid) -> Result<*mut T> {
        let mut result: *mut c_void = ptr::null_mut();
        // SAFETY: Live firmware handle; GUID and output pointer exist through call.
        // HandleProtocol does not establish a BY_DRIVER relationship to later close.
        check(
            unsafe { (self.services().handle_protocol)(handle, &mut guid, &mut result) },
            b"PROTOCOL",
        )?;
        // The null check is written out so that the code scan can follow it.
        if result.is_null() || !aligned(result.cast::<T>()) {
            return Err(b"PROTOCOL_POINTER");
        }
        Ok(result.cast())
    }

    fn loaded_image(&self, image: efi::Handle) -> Result<(efi::Handle, u64, u64)> {
        let p = self.protocol::<loaded_image::Protocol>(image, loaded_image::PROTOCOL_GUID)?;
        // SAFETY: GUID binds the firmware result to LoadedImage; read only during live phase.
        let li = unsafe { &*p };
        if li.revision < loaded_image::REVISION || li.device_handle.is_null() || li.image_size == 0
        {
            return Err(b"LOADED_IMAGE");
        }
        let base = (li.image_base as u64) & !(PAGE_SIZE - 1);
        let end = page_round(
            (li.image_base as u64)
                .checked_add(li.image_size)
                .ok_or(b"IMAGE_RANGE" as Failure)?,
        )?;
        if base == 0 || end > LOADER_LIMIT || end <= base {
            return Err(b"IMAGE_RANGE");
        }
        Ok((li.device_handle, base, end - base))
    }

    #[cfg_attr(feature = "signed-boot", allow(dead_code))]
    fn open_kernel(
        &self,
        device: efi::Handle,
    ) -> Result<(*mut file::Protocol, *mut file::Protocol)> {
        self.open_file(device, KERNEL_PATH)
    }

    /// Open a root-directory file of the boot volume read-only; `name` is a
    /// terminated UTF-16 path. Returns (root, file); the caller closes both.
    #[cfg_attr(
        all(
            feature = "signed-boot",
            not(any(feature = "policy-ingress-test", feature = "product-boot-test"))
        ),
        allow(dead_code)
    )]
    /// `FILE_ABSENT` only when the firmware says that the file does not exist.
    fn open_file<const N: usize>(
        &self,
        device: efi::Handle,
        mut name: [u16; N],
    ) -> Result<(*mut file::Protocol, *mut file::Protocol)> {
        // Name constants are asserted at compile time; this also covers any caller.
        if name.last() != Some(&0) {
            return Err(b"FILE_NAME");
        }
        let fs = self
            .protocol::<simple_file_system::Protocol>(device, simple_file_system::PROTOCOL_GUID)?;
        let mut root = ptr::null_mut();
        // SAFETY: Protocol came from same boot device and live firmware; output is valid.
        check(
            unsafe { ((*fs).open_volume)(fs, &mut root) },
            b"OPEN_VOLUME",
        )?;
        if !aligned(root) {
            return Err(b"FILE_POINTER");
        }
        let mut kernel = ptr::null_mut();
        // SAFETY: Root handle is live; `name` is an owned UTF-16 array whose NUL
        // terminator was checked above, and the mode is read-only.
        let status =
            unsafe { ((*root).open)(root, &mut kernel, name.as_mut_ptr(), file::MODE_READ, 0) };
        if status == efi::Status::NOT_FOUND {
            // A missing optional file is normal, so its volume handle must not stay open.
            self.close(root)?;
            return Err(FILE_ABSENT);
        }
        check(status, b"FILE_OPEN")?;
        if !aligned(kernel) {
            return Err(b"FILE_POINTER");
        }
        Ok((root, kernel))
    }

    #[cfg_attr(feature = "signed-boot", allow(dead_code))]
    fn read_kernel(&self, kernel: *mut file::Protocol, address: u64) -> Result<usize> {
        let capacity = elf_loader_core::MAX_FILE_SIZE;
        let mut used = 0;
        loop {
            let request = core::cmp::min(capacity - used, 65536);
            if request == 0 {
                let mut extra = 0u8;
                let mut amount = 1;
                // SAFETY: Live file; one writable stack byte proves EOF at exact capacity.
                check(
                    unsafe {
                        ((*kernel).read)(kernel, &mut amount, ptr::addr_of_mut!(extra).cast())
                    },
                    b"KERNEL_READ",
                )?;
                if amount != 0 {
                    return Err(b"KERNEL_TOO_LARGE");
                }
                return Ok(used);
            }
            let mut amount = request;
            // SAFETY: address is a dedicated capacity-sized allocation; offset and
            // request stay in range. Firmware may short-read; no view exists concurrently.
            check(
                unsafe {
                    ((*kernel).read)(kernel, &mut amount, (address as *mut u8).add(used).cast())
                },
                b"KERNEL_READ",
            )?;
            if amount > request {
                return Err(b"KERNEL_READ_SIZE");
            }
            if amount == 0 {
                return Ok(used);
            }
            used = used
                .checked_add(amount)
                .ok_or(b"KERNEL_READ_SIZE" as Failure)?;
        }
    }

    fn close(&self, file: *mut file::Protocol) -> Result<()> {
        // SAFETY: Caller passes its live open handle exactly once, before freeze.
        check(unsafe { ((*file).close)(file) }, b"FILE_CLOSE")
    }

    fn map_size(&self) -> Result<(usize, usize)> {
        let mut size = 0;
        let (mut key, mut stride, mut version) = (0, 0, 0);
        // SAFETY: Zero capacity query permits a null map buffer; other outputs live.
        let status = unsafe {
            (self.services().get_memory_map)(
                &mut size,
                ptr::null_mut(),
                &mut key,
                &mut stride,
                &mut version,
            )
        };
        if status != efi::Status::BUFFER_TOO_SMALL
            || !(40..=4096).contains(&stride)
            || !stride.is_multiple_of(8)
            || version != 1
        {
            return Err(b"MAP_QUERY");
        }
        Ok((size, stride))
    }

    fn freeze(self) -> Frozen {
        Frozen {
            get_map: self.services().get_memory_map,
            exit: self.services().exit_boot_services,
        }
    }
}

#[derive(Clone, Copy)]
struct MapState {
    length: usize,
    key: usize,
    stride: usize,
    version: u32,
}

/// After freeze, only these two firmware functions can be reached, and until the first
/// attempt to leave the text output for a stop (`screen`). No allocator,
/// file/protocol handle, other console, runtime pointer or firmware destructor is retained.
struct Frozen {
    get_map: efi::BootGetMemoryMap,
    exit: efi::BootExitBootServices,
}

impl Frozen {
    fn read_map(
        &self,
        address: u64,
        capacity: usize,
    ) -> core::result::Result<MapState, (efi::Status, usize)> {
        let mut state = MapState {
            length: capacity,
            key: 0,
            stride: 0,
            version: 0,
        };
        // SAFETY: Dedicated page allocation survives until terminal exit; length
        // is reset to its full capacity on every call, including EBS retries.
        let status = unsafe {
            (self.get_map)(
                &mut state.length,
                address as *mut efi::MemoryDescriptor,
                &mut state.key,
                &mut state.stride,
                &mut state.version,
            )
        };
        if status != efi::Status::SUCCESS {
            return Err((status, state.length));
        }
        if state.length > capacity {
            return Err((efi::Status::BAD_BUFFER_SIZE, state.length));
        }
        Ok(state)
    }

    fn transfer(
        self,
        image: efi::Handle,
        info_address: u64,
        entry: u64,
        initial: Option<MapState>,
    ) -> ! {
        // SAFETY: info_address is an initialized dedicated BootInfo allocation.
        // Copying avoids holding a mutable reference while inspecting the map.
        let mut info = unsafe { (info_address as *const BootInfo).read() };
        let capacity = info.memory_map_capacity as usize;
        let mut retried = false;
        for attempt in 0..3 {
            let state = if attempt == 0 {
                initial.or_else(|| self.read_map(info.memory_map_addr, capacity).ok())
            } else {
                self.read_map(info.memory_map_addr, capacity).ok()
            };
            let state = state.unwrap_or_else(|| serial::fail(b"FINAL_MEMORY_MAP"));
            info.memory_map_len = state.length as u64;
            info.descriptor_size =
                u32::try_from(state.stride).unwrap_or_else(|_| serial::fail(b"MAP_STRIDE"));
            info.descriptor_version = state.version;
            let mut candidate = info;
            candidate.flags = if cfg!(feature = "framebuffer") { 15 } else { 7 };
            #[cfg(feature = "framebuffer")]
            let valid_header = candidate.validate_graphics_header(info_address);
            #[cfg(not(feature = "framebuffer"))]
            let valid_header = candidate.validate_header(info_address);
            if valid_header.is_err() {
                serial::fail(b"BOOTINFO_HEADER");
            }
            // SAFETY: Returned length <= allocated capacity, checked before slice;
            // this immutable view ends before the next firmware map write.
            let map = unsafe {
                core::slice::from_raw_parts(info.memory_map_addr as *const u8, state.length)
            };
            #[cfg(feature = "framebuffer")]
            let valid_map = boot_protocol::graphics::validate_graphics_memory_map(&candidate, map);
            #[cfg(not(feature = "framebuffer"))]
            let valid_map = boot_protocol::validate_memory_map(&candidate, map);
            if valid_map.is_err() {
                serial::fail(b"MEMORY_MAP");
            }
            #[cfg(feature = "framebuffer")]
            {
                // SAFETY: Header binds the initialized 64-byte extension to our
                // retained BootInfo page; it cannot overlap the separate map.
                let framebuffer = unsafe {
                    (candidate.reserved0 as *const boot_protocol::graphics::FramebufferInfo).read()
                };
                let view = boot_protocol::MemoryMap::new(
                    map,
                    candidate.descriptor_size,
                    candidate.descriptor_version,
                )
                .unwrap_or_else(|_| serial::fail(b"GOP_MAP"));
                if framebuffer.validate_memory_map(&view).is_err() {
                    serial::fail(b"GOP_RAM_OVERLAP");
                }
            }
            // SAFETY: Own aligned page and valid plain fixed-width value. The map is
            // a disjoint allocation; CPU-only writes do not invalidate its map key.
            unsafe {
                (info_address as *mut BootInfo).write(info);
            }
            #[cfg(feature = "product-boot-test")]
            screen::close();
            #[cfg(feature = "hw-inventory")]
            inventory_screen::close();
            // SAFETY: Original entry image handle and immediately captured key.
            // After first attempt the only allowed firmware calls are this and GetMemoryMap.
            let status = unsafe { (self.exit)(image, state.key) };
            if status == efi::Status::SUCCESS {
                static EMPTY_IDT: [u8; 10] = [0; 10];
                // SAFETY: EBS succeeded at CPL0; disable firmware interrupt paths
                // immediately and install a fail-closed empty IDT before further Rust calls.
                unsafe {
                    asm!("cli", "cld", "lidt [{}]", in(reg) EMPTY_IDT.as_ptr(), options(nostack));
                }
                info.flags = if cfg!(feature = "framebuffer") { 15 } else { 7 };
                // SAFETY: Reserved page remains mapped and owned after EBS.
                unsafe {
                    (info_address as *mut BootInfo).write(info);
                }
                serial::init();
                #[cfg(feature = "test-ebs-retry")]
                if !retried {
                    serial::fail(b"EBS_RETRY_NOT_OBSERVED");
                }
                serial::write(b"BOOT:EBS_OK\n");
                if retried {
                    serial::write(b"BOOT:EBS_RETRY\n");
                }
                // SAFETY: Validated ELF entry points to loaded RX-intent bytes;
                // all retained ranges are disjoint and covered by LoaderCode/Data.
                // Shim translates EFIAPI registers into SysV and installs own stack.
                unsafe {
                    handoff(entry, info_address, info.stack_start + info.stack_len);
                }
            }
            if status != efi::Status::INVALID_PARAMETER {
                serial::fail(b"EXIT_BOOT_SERVICES");
            }
            retried = true;
        }
        serial::fail(b"EBS_RETRY_LIMIT")
    }
}

fn prepare(fw: Firmware, image: efi::Handle) -> Result<()> {
    let (device, loader_start, loader_len) = fw.loaded_image(image)?;
    let session = session::Session::claim(&fw);
    // A firmware that starts quickly connects only the disk that it boots from. `disk::find`
    // must see them all. A display that starts here may change the mode, so this comes first.
    #[cfg(feature = "product-boot-test")]
    let fw = fw.connected()?;
    #[cfg(all(feature = "framebuffer", not(feature = "product-boot-test")))]
    let framebuffer = graphics::prepare(&fw)?;
    fw.pages(
        (KERNEL_LEN / PAGE_SIZE) as usize,
        efi::LOADER_CODE,
        Some(KERNEL_START),
    )?;
    let file_pages = elf_loader_core::MAX_FILE_SIZE / PAGE_SIZE as usize;
    let file_address = fw.pages(file_pages, efi::LOADER_DATA, None)?;
    // B03: with `signed-boot-test` only a slot store with a verified, loadable,
    // floor-respecting image supplies the kernel; no ESP kernel file is read.
    #[cfg(feature = "signed-boot-test")]
    let signed::Loaded {
        length: file_length,
        trial,
        recovery,
        image: image_id,
        disk,
        endorsement,
        install,
        medium,
        #[cfg(all(feature = "product-boot-test", feature = "framebuffer"))]
        framebuffer,
    } = signed::load(&fw, device, file_address, &session)?;
    #[cfg(not(feature = "signed-boot-test"))]
    let (file_length, image_id) = {
        let (root, kernel) = fw.open_kernel(device)?;
        let length = fw.read_kernel(kernel, file_address)?;
        fw.close(kernel)?;
        fw.close(root)?;
        (length, 0)
    };
    let entry;
    {
        // SAFETY: Dedicated allocation holds exactly file_length initialized bytes;
        // firmware read bounded it to capacity, and both file handles are closed.
        let bytes = unsafe { core::slice::from_raw_parts(file_address as *const u8, file_length) };
        let plan = elf_loader_core::parse(bytes).map_err(|_| b"ELF_INVALID" as Failure)?;
        entry = plan.entry;
        // SAFETY: Exact 16 MiB fixed span was exclusively reserved before loading.
        // No typed values or aliases exist within the destination yet.
        unsafe {
            ptr::write_bytes(KERNEL_START as *mut u8, 0, KERNEL_LEN as usize);
        }
        for segment in plan.segments() {
            // SAFETY: Full parser validated all source bounds, distinct destination
            // page intervals and inclusion in reserved span before the first write.
            // UEFI gives disjoint allocations for the source buffer and destination.
            unsafe {
                ptr::copy_nonoverlapping(
                    bytes.as_ptr().add(segment.offset),
                    segment.physical_address as *mut u8,
                    segment.file_size,
                );
            }
        }
    }
    fw.free_pages(file_address, file_pages)?;
    let stack_start = fw.pages((STACK_LEN / PAGE_SIZE) as usize, efi::LOADER_DATA, None)?;
    let info_address = fw.pages(1, efi::LOADER_DATA, None)?;
    // SAFETY: Own dedicated page with no references yet; initialize padding and remainder too.
    unsafe {
        ptr::write_bytes(info_address as *mut u8, 0, PAGE_SIZE as usize);
    }
    #[cfg(feature = "framebuffer")]
    // SAFETY: Our disjoint, zero-initialized page has 3968 bytes after its
    // 128-byte header. The copied scalar extension uses only the first 64.
    unsafe {
        ((info_address + 128) as *mut boot_protocol::graphics::FramebufferInfo).write(framebuffer);
    }
    // SAFETY: The zeroed, retained BootInfo page has room for this fixed-size
    // extension at offset 192, after the optional 64-byte graphics extension.
    unsafe {
        ((info_address + HANDOFF_OFFSET) as *mut AcpiHandoff).write(fw.acpi_handoff);
    }
    {
        use boot_protocol::pci_root::{PCI_ROOT_OFFSET, PCI_ROOT_SIZE};
        let root = pci_root::collect(&fw).to_bytes();
        // SAFETY: The zeroed, retained BootInfo page has room for this 24-byte extension at
        // offset 688, after the last other one (checked there).
        unsafe {
            ((info_address + PCI_ROOT_OFFSET) as *mut [u8; PCI_ROOT_SIZE]).write(root);
        }
    }
    #[cfg(all(feature = "desktop-phase-test", not(feature = "product-boot-test")))]
    let endorsement = tpm_probe::test_endorsement(&fw);
    #[cfg(any(feature = "signed-boot-test", feature = "desktop-phase-test"))]
    {
        use boot_protocol::endorsement::{ENDORSEMENT_OFFSET, ENDORSEMENT_SIZE};
        // SAFETY: The zeroed, retained BootInfo page has room for this 88-byte extension after
        // the last other one (checked there).
        unsafe {
            ((info_address + ENDORSEMENT_OFFSET) as *mut [u8; ENDORSEMENT_SIZE])
                .write(endorsement.to_bytes());
        }
    }
    {
        use boot_protocol::language::{LANGUAGE_OFFSET, LANGUAGE_SIZE};
        let language = platform_language(&fw).to_bytes();
        // SAFETY: The zeroed, retained BootInfo page has room for this 16-byte extension after
        // the last other one (checked there).
        unsafe {
            ((info_address + LANGUAGE_OFFSET) as *mut [u8; LANGUAGE_SIZE]).write(language);
        }
    }
    #[cfg(feature = "hw-inventory")]
    {
        use boot_protocol::firmware::{encode, FACTS_OFFSET, FACTS_SIZE};
        let facts = encode(capture_secure_boot(&fw));
        // SAFETY: The zeroed, retained BootInfo page has room for this 16-byte
        // extension at offset 256, after the ACPI extension (192..256).
        unsafe {
            ((info_address + FACTS_OFFSET) as *mut [u8; FACTS_SIZE]).write(facts);
        }
        if let Some(picture) = inventory_screen::picture(&fw) {
            use boot_protocol::picture::{PICTURE_OFFSET, PICTURE_SIZE};
            // SAFETY: As above, for the extension after it (the protocol checks its bounds).
            unsafe {
                ((info_address + PICTURE_OFFSET) as *mut [u8; PICTURE_SIZE])
                    .write(picture.encode());
            }
        }
    }

    #[cfg(feature = "signed-boot-test")]
    if let Some(trial) = trial {
        use boot_protocol::trial::{TRIAL_OFFSET, TRIAL_SIZE};
        // SAFETY: The zeroed, retained BootInfo page has room for this 64-byte
        // extension at offset 352, clear of every other one (checked there).
        unsafe {
            ((info_address + TRIAL_OFFSET) as *mut [u8; TRIAL_SIZE]).write(trial.to_bytes());
        }
    }
    #[cfg(feature = "signed-boot-test")]
    if let Some(reason) = recovery {
        use boot_protocol::recovery::{RECOVERY_OFFSET, RECOVERY_SIZE};
        // SAFETY: The zeroed, retained BootInfo page has room for this record after
        // every other one (checked there).
        unsafe {
            ((info_address + RECOVERY_OFFSET) as *mut [u8; RECOVERY_SIZE]).write(reason.to_bytes());
        }
    }
    #[cfg(feature = "signed-boot-test")]
    if let Some(disk) = disk {
        use boot_protocol::{boot_disk::BOOT_DISK_SIZE, disk::DISK_OFFSET};
        // SAFETY: The zeroed, retained BootInfo page has room for this 88-byte
        // extension at offset 480, clear of every other one (checked there).
        unsafe {
            ((info_address + DISK_OFFSET) as *mut [u8; BOOT_DISK_SIZE]).write(disk.to_bytes());
        }
        #[cfg(feature = "product-boot-test")]
        if matches!(disk, boot_protocol::boot_disk::BootDisk::Captured { .. }) {
            use boot_protocol::boot_disk::VOLUME_ID_OFFSET;
            let mut id = [0; 16];
            // A failed firmware call may have filled only part of the buffer.
            if random::identifier(&fw, &mut id).is_ok() {
                // SAFETY: The protocol bounds these 16 bytes in our retained page,
                // after the medium record. The kernel has not received it yet.
                unsafe {
                    ((info_address + VOLUME_ID_OFFSET) as *mut [u8; 16]).write(id);
                }
            }
        }
    }
    #[cfg(feature = "signed-boot-test")]
    if let Some(install) = install {
        use boot_protocol::install::{INSTALL_OFFSET, INSTALL_SIZE};
        // SAFETY: The zeroed, retained BootInfo page has room for this 48-byte
        // extension at offset 568, clear of every other one (checked there).
        unsafe {
            ((info_address + INSTALL_OFFSET) as *mut [u8; INSTALL_SIZE]).write(install.to_bytes());
        }
    }

    #[cfg(feature = "signed-boot-test")]
    if let Some(medium) = medium {
        use boot_protocol::medium::{MEDIUM_OFFSET, MEDIUM_SIZE};
        // SAFETY: The zeroed, retained BootInfo page has room for this 24-byte
        // extension at offset 616, clear of every other one (checked there).
        unsafe {
            ((info_address + MEDIUM_OFFSET) as *mut [u8; MEDIUM_SIZE]).write(medium.to_bytes());
        }
    }

    #[cfg(feature = "product-boot-test")]
    if let Some(window) = abar::collect(&fw) {
        use boot_protocol::pci_bar::{ABAR_OFFSET, ABAR_SIZE};
        // SAFETY: The zeroed BootInfo page is still ours. The protocol checks the
        // record bounds at compile time, leaving 640..656 for the volume ID.
        unsafe {
            ((info_address + ABAR_OFFSET) as *mut [u8; ABAR_SIZE]).write(window.to_bytes());
        }
    }

    if let Some(session) = &session {
        session.begin(image_id, info_address);
    }

    #[cfg(feature = "tpm-loader-probe-test")]
    tpm_probe::probe(&fw);
    #[cfg(feature = "tpm-hauth-verify-test")]
    tpm_hauth::run(&fw);
    #[cfg(feature = "desktop-phase-test")]
    tpm_probe::close_phase(&fw);

    let (needed, stride) = fw.map_size()?;
    let mut capacity = map_capacity(needed, stride)?;
    let mut map_address = fw.pages(capacity / PAGE_SIZE as usize, efi::LOADER_DATA, None)?;
    // Preparatory map reads may grow the buffer; no EBS has yet been attempted.
    let mut prepared = false;
    for _ in 0..3 {
        let reader = Frozen {
            get_map: fw.services().get_memory_map,
            exit: fw.services().exit_boot_services,
        };
        match reader.read_map(map_address, capacity) {
            #[cfg_attr(not(feature = "hw-inventory"), allow(unused_variables))]
            Ok(state) => {
                #[cfg(feature = "hw-inventory")]
                // SAFETY: The firmware just wrote these bytes of our map buffer. The record
                // lies in our BootInfo page. Nothing else refers to either of them.
                unsafe {
                    use boot_protocol::{picture::PICTURE_OFFSET, MemoryMap};
                    let bytes = core::slice::from_raw_parts(map_address as *const u8, state.length);
                    inventory_screen::check(
                        &mut *((info_address + PICTURE_OFFSET) as *mut _),
                        MemoryMap::new(bytes, state.stride as u32, state.version).ok(),
                    );
                }
                prepared = true;
                break;
            }
            Err((status, length)) if status == efi::Status::BUFFER_TOO_SMALL => {
                let new_capacity = map_capacity(length, stride)?;
                fw.free_pages(map_address, capacity / PAGE_SIZE as usize)?;
                capacity = new_capacity;
                map_address = fw.pages(capacity / PAGE_SIZE as usize, efi::LOADER_DATA, None)?;
            }
            _ => return Err(b"PREPARE_MAP"),
        }
    }
    if !prepared {
        return Err(b"PREPARE_MAP_LIMIT");
    }
    let info = BootInfo {
        magic: MAGIC,
        abi_major: ABI_MAJOR,
        abi_minor: if cfg!(feature = "framebuffer") {
            2
        } else {
            ABI_MINOR
        },
        header_size: 128,
        flags: if cfg!(feature = "framebuffer") { 14 } else { 6 },
        memory_map_addr: map_address,
        memory_map_len: 0,
        descriptor_size: 0,
        descriptor_version: 0,
        kernel_reserved_start: KERNEL_START,
        kernel_reserved_len: KERNEL_LEN,
        stack_start,
        stack_len: STACK_LEN,
        bootinfo_start: info_address,
        bootinfo_len: PAGE_SIZE,
        loader_start,
        loader_len,
        memory_map_capacity: capacity as u64,
        reserved0: if cfg!(feature = "framebuffer") {
            info_address + 128
        } else {
            0
        },
    };
    // SAFETY: Own aligned page, initialized and disjoint from every other live object.
    unsafe {
        (info_address as *mut BootInfo).write(info);
    }

    #[cfg(feature = "test-ebs-retry")]
    let initial = {
        let reader = Frozen {
            get_map: fw.services().get_memory_map,
            exit: fw.services().exit_boot_services,
        };
        let old = reader
            .read_map(map_address, capacity)
            .map_err(|_| b"INJECT_MAP" as Failure)?;
        // Deliberate stale-key injection exists only in the explicitly enabled test build.
        // The extra page stays reserved; no allocation occurs after freeze/first EBS.
        fw.pages(1, efi::LOADER_DATA, None)?;
        Some(old)
    };
    #[cfg(not(feature = "test-ebs-retry"))]
    let initial = None;
    fw.freeze().transfer(image, info_address, entry, initial)
}

/// The language of the firmware, from the UEFI global `PlatformLang` variable. Anything
/// but a short, well-formed value is no language; it never stops the start.
fn platform_language(fw: &Firmware) -> boot_protocol::language::Language {
    use boot_protocol::language::{Language, VARIABLE_MAX};
    let mut name = [0; 13];
    for (to, from) in name.iter_mut().zip(b"PlatformLang") {
        *to = efi::Char16::from(*from);
    }
    let mut guid = efi::GLOBAL_VARIABLE;
    let mut attributes = 0;
    let mut value = [0; VARIABLE_MAX];
    let mut size = value.len();
    // SAFETY: Live runtime services before EBS; `name` ends with a zero, all outputs are valid
    // locals and `size` bounds the firmware's write into `value`.
    let status = unsafe {
        (fw.runtime().get_variable)(
            name.as_mut_ptr(),
            &mut guid,
            &mut attributes,
            &mut size,
            value.as_mut_ptr().cast(),
        )
    };
    if status != efi::Status::SUCCESS {
        return Language::NONE;
    }
    value.get(..size).map_or(Language::NONE, Language::from_variable)
}

/// Reads the UEFI global `SecureBoot` variable before ExitBootServices. A value
/// that is not exactly one byte of 0 or 1 is reported as unreadable, never guessed.
#[cfg(any(
    feature = "hw-inventory",
    feature = "secure-boot-rule-test",
    all(feature = "signed-boot", not(feature = "signed-boot-test"))
))]
fn capture_secure_boot(fw: &Firmware) -> boot_protocol::firmware::SecureBoot {
    use boot_protocol::firmware::SecureBoot;
    let mut name: [efi::Char16; 11] = [
        b'S' as u16, b'e' as u16, b'c' as u16, b'u' as u16, b'r' as u16, b'e' as u16,
        b'B' as u16, b'o' as u16, b'o' as u16, b't' as u16, 0,
    ];
    let mut guid = efi::GLOBAL_VARIABLE;
    let mut attributes = 0u32;
    // Two bytes, so an oversized one-byte variable is detected rather than truncated.
    let mut value = [0u8; 2];
    let mut size = value.len();
    // SAFETY: Live runtime services before EBS; all outputs are valid locals and
    // `size` bounds the firmware's write into `value`.
    let status = unsafe {
        (fw.runtime().get_variable)(
            name.as_mut_ptr(),
            &mut guid,
            &mut attributes,
            &mut size,
            value.as_mut_ptr().cast(),
        )
    };
    if status == efi::Status::NOT_FOUND {
        return SecureBoot::Absent;
    }
    let success = status == efi::Status::SUCCESS;
    SecureBoot::from_variable(true, success, value.get(..size).unwrap_or(&[]))
}

fn capture_acpi_handoff(table: &efi::SystemTable) -> AcpiHandoff {
    const MAX_CONFIG_TABLES: usize = 256;
    if table.number_of_table_entries == 0 {
        return AcpiHandoff::unavailable();
    }
    if table.number_of_table_entries > MAX_CONFIG_TABLES
        || table.configuration_table.is_null()
        || !(table.configuration_table as usize)
            .is_multiple_of(align_of::<efi::ConfigurationTable>())
    {
        return AcpiHandoff::rejected();
    }

    // SAFETY: Firmware::new validated the live SystemTable and its header. UEFI
    // owns this aligned, fixed-count configuration-table array until ExitBootServices.
    let entries = unsafe {
        core::slice::from_raw_parts(table.configuration_table, table.number_of_table_entries)
    };
    let acpi20 = find_acpi_table(entries, efi::ACPI_20_TABLE_GUID);
    let selected = match acpi20 {
        ConfigTableMatch::One(address) => (address, SOURCE_ACPI_20),
        ConfigTableMatch::Many | ConfigTableMatch::Invalid => return AcpiHandoff::rejected(),
        ConfigTableMatch::None => match find_acpi_table(entries, efi::ACPI_10_TABLE_GUID) {
            ConfigTableMatch::One(address) => (address, SOURCE_ACPI_10),
            ConfigTableMatch::None => return AcpiHandoff::unavailable(),
            ConfigTableMatch::Many | ConfigTableMatch::Invalid => return AcpiHandoff::rejected(),
        },
    };
    let (address, source) = selected;
    let mut rsdp = [0u8; 36];
    // SAFETY: UEFI's matching ACPI configuration entry provides a live RSDP
    // address until ExitBootServices. Address arithmetic was checked; byte-wise
    // copies are valid even when the firmware-provided pointer is unaligned.
    unsafe {
        ptr::copy_nonoverlapping(address as *const u8, rsdp.as_mut_ptr(), 20);
    }
    let length = if source == SOURCE_ACPI_10 {
        20
    } else {
        // SAFETY: Same live UEFI configuration-table RSDP; the fixed four-byte
        // length field immediately follows the legacy 20-byte prefix.
        unsafe {
            ptr::copy_nonoverlapping((address + 20) as *const u8, rsdp.as_mut_ptr().add(20), 4);
        }
        let declared = u32::from_le_bytes([rsdp[20], rsdp[21], rsdp[22], rsdp[23]]);
        if declared != 36 {
            return AcpiHandoff::rejected();
        }
        // SAFETY: The UEFI ACPI 2.0 configuration entry points to the standard
        // fixed 36-byte RSDP; its declared length was checked before this read.
        unsafe {
            ptr::copy_nonoverlapping((address + 24) as *const u8, rsdp.as_mut_ptr().add(24), 12);
        }
        36
    };
    AcpiHandoff::captured(source, &rsdp[..length]).unwrap_or_else(|_| AcpiHandoff::rejected())
}

enum ConfigTableMatch {
    None,
    One(u64),
    Many,
    Invalid,
}

fn find_acpi_table(entries: &[efi::ConfigurationTable], guid: efi::Guid) -> ConfigTableMatch {
    let mut found = None;
    for entry in entries.iter().filter(|entry| entry.vendor_guid == guid) {
        let address = entry.vendor_table as u64;
        // The UEFI-supplied table pointer may be unaligned; copying bytes uses
        // alignment-1 accesses and the kernel validates the RSDP contents.
        if address == 0 || address.checked_add(36).is_none() {
            return ConfigTableMatch::Invalid;
        }
        if found.replace(address).is_some() {
            return ConfigTableMatch::Many;
        }
    }
    found.map_or(ConfigTableMatch::None, ConfigTableMatch::One)
}

fn map_capacity(needed: usize, stride: usize) -> Result<usize> {
    let slack = stride.checked_mul(8).ok_or(b"MAP_CAPACITY" as Failure)?;
    let required = needed
        .checked_add(slack)
        .ok_or(b"MAP_CAPACITY" as Failure)?;
    let capacity = page_round(core::cmp::max(256 * 1024, required) as u64)?;
    if capacity > MAP_LIMIT {
        return Err(b"MAP_CAPACITY");
    }
    Ok(capacity as usize)
}

#[no_mangle]
/// # Safety
/// UEFI must supply its live image handle and SystemTable entry arguments.
pub unsafe extern "efiapi" fn efi_main(
    image: efi::Handle,
    table: *mut efi::SystemTable,
) -> efi::Status {
    // SAFETY: UEFI invokes this exact entry ABI with live firmware-owned arguments.
    let result = unsafe { Firmware::new(image, table) }.and_then(|fw| prepare(fw, image));
    match result {
        Err(code) => serial::fail(code),
        Ok(()) => serial::fail(b"LOADER_RETURN"),
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    serial::fail(b"LOADER_PANIC")
}

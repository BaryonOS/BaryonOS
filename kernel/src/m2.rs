//! M2 bootstrap owns all state; single CPU, IF clear, no allocator/scheduler locks.
//! Copies boot input before any frame reuse. The old loader allocations are retained.
mod acpi;
mod arch;
#[cfg(any(
    feature = "virtio-snd-transport",
    feature = "native-hda",
    feature = "nvme-disk",
    feature = "native-xhci-probe",
    feature = "native-acpi-s5",
    feature = "native-system-power",
    feature = "native-tpm-measure",
    feature = "acpi-s5-core"
))]
mod clock;
#[cfg(any(feature = "native-nvme-look", feature = "trial-computer"))]
mod computer;
#[cfg(feature = "native-hda")]
pub(crate) mod hda;
#[cfg(feature = "native-hda")]
// The trial of the sound service only takes its cases and hooks.
#[cfg_attr(feature = "test-h03-audio-hda", allow(dead_code))]
mod hda_probe;
#[cfg(feature = "native-hw-inventory")]
mod hw_inventory;
#[cfg(any(feature = "native-window-session", feature = "native-nvme-probe"))]
mod install_token;
#[cfg(any(
    feature = "native-xhci-probe",
    feature = "nvme-disk",
    feature = "native-hda"
))]
mod iommu;
#[cfg(any(feature = "native-smp", feature = "milestone-m3"))]
pub(crate) mod lock;
#[cfg(feature = "native-nvme-look")]
mod look;
#[cfg(feature = "milestone-m3")]
mod m3;
#[cfg(feature = "nvme-disk")]
// The first look has no record of a disk.
#[cfg_attr(feature = "native-nvme-look", allow(dead_code))]
mod nvme;
#[cfg(feature = "native-nvme-probe")]
mod nvme_probe;
pub(crate) mod paging;
#[cfg(feature = "nvme-disk")]
mod ports;
#[cfg(any(
    feature = "native-acpi-s5",
    feature = "native-system-power",
    feature = "acpi-s3-core",
    feature = "acpi-s5-core"
))]
pub(crate) mod power;
#[cfg(any(feature = "native-window-session", feature = "native-hw-inventory"))]
mod protections;
#[cfg(any(feature = "native-rtc", feature = "native-system-clock"))]
mod rtc;
#[cfg(feature = "second-clock")]
mod second_clock;
#[cfg(feature = "automatic-reset")]
pub(crate) mod session;
#[cfg(feature = "acpi-s3-core")]
mod sleep;
#[cfg(feature = "native-smp")]
pub(crate) mod smp;
#[cfg(feature = "virtio-snd-transport")]
#[cfg_attr(feature = "test-h03-audio-hda", path = "m2/hda_service.rs")]
mod snd;
#[cfg(feature = "native-tpm-measure")]
mod tpm_measure;
#[cfg(feature = "native-xhci-probe")]
// The first look only takes USB from the firmware and never starts it.
#[cfg_attr(feature = "native-nvme-look", allow(dead_code))]
mod xhci;
use crate::serial;
#[cfg(feature = "native-auth-tpm")]
use boot_protocol::endorsement::{Endorsement, ENDORSEMENT_OFFSET, ENDORSEMENT_SIZE};
#[cfg(feature = "native-window-session")]
use boot_protocol::install::{Install, INSTALL_OFFSET, INSTALL_SIZE, NO_RECORD};
#[cfg(feature = "native-window-session")]
use boot_protocol::language::{Language, LANGUAGE_OFFSET, LANGUAGE_SIZE};
#[cfg(feature = "native-window-session-installer")]
use boot_protocol::medium::{Medium, MEDIUM_OFFSET, MEDIUM_SIZE};
#[cfg(any(
    feature = "native-xhci-probe",
    feature = "nvme-disk",
    feature = "native-hda"
))]
use boot_protocol::pci_root::{PciRoot, PCI_ROOT_OFFSET, PCI_ROOT_SIZE};
#[cfg(feature = "native-sign-in")]
use boot_protocol::recovery_start::{RecoveryStart, RECOVERY_START_OFFSET};
#[cfg(feature = "native-window-session")]
use boot_protocol::{
    boot_disk::{BootDisk, BOOT_DISK_SIZE, VOLUME_ID_OFFSET},
    disk::DISK_OFFSET,
};
use boot_protocol::{BootInfo, MemoryMap, MAP_LIMIT};
use core::{arch::asm, mem::MaybeUninit, ptr};
use kernel_core::{Frames, Kind, Owner, Range, PAGE, USER_QUOTA};
pub const FRAME_COUNT: usize = 65536; // 256-MiB fixed QEMU profile; higher RAM retained.
static mut FRAMES: Frames<FRAME_COUNT> = Frames::new();
static mut INFO: MaybeUninit<BootInfo> = MaybeUninit::uninit();
static mut MAP: [u8; MAP_LIMIT as usize] = [0; MAP_LIMIT as usize];
/// What the loader recorded about the disk that it started from. Every window
/// session reads it before it grants sectors of the volume disk.
#[cfg(feature = "native-window-session")]
static mut DISK: BootDisk = BootDisk::Rejected;
#[cfg(feature = "native-window-session")]
static mut VOLUME_ID: [u8; 16] = [0; 16];
#[cfg(any(
    feature = "native-xhci-probe",
    feature = "nvme-disk",
    feature = "native-hda"
))]
static mut PCI_ROOT: PciRoot = PciRoot::NONE;
#[cfg(feature = "native-auth-tpm")]
static mut ENDORSEMENT: Endorsement = Endorsement::NONE;
#[cfg(feature = "native-sign-in")]
static mut RECOVERY_START: Option<RecoveryStart> = None;
#[cfg(feature = "native-window-session")]
static mut LANGUAGE: Language = Language::NONE;
/// The token of an installer start, or why there is none; taken once.
#[cfg(feature = "native-window-session")]
static mut INSTALL: Install = Install(Err(NO_RECORD));
/// The copy of the installation medium in memory, which no frame of the kernel overlaps.
#[cfg(feature = "native-window-session-installer")]
static mut MEDIUM: Option<Medium> = None;
static mut QUOTA_FRAMES: [u64; USER_QUOTA] = [0; USER_QUOTA];
#[repr(align(4096))]
struct Probe([u8; 4096]);
static mut NX_PROBE: Probe = Probe([0xc3; 4096]);
extern "C" {
    static __kernel_start: u8;
    static __text_end: u8;
    static __rodata_end: u8;
    static __kernel_end: u8;
}
pub fn text_start() -> u64 {
    ptr::addr_of!(__kernel_start) as u64
}
pub fn nx_probe() -> u64 {
    // SAFETY: Forms only a raw address into a permanent static; no read, write,
    // reference or concurrent access is performed by this address calculation.
    unsafe { ptr::addr_of!(NX_PROBE.0) as u64 }
}

pub fn zero(address: u64) {
    assert_eq!(address % PAGE, 0);
    assert!(address != 0 && address < PAGE * FRAME_COUNT as u64);
    // SAFETY: Frame allocator supplies a validated normal ConventionalMemory frame
    // with exclusive Free/old owner and no aliases on free. Firmware identitymaps
    // candidate RAM until CR3 switch; post-switch caller must retain its mapping.
    // Raw writes do not create aliased references; exactly one whole aligned page.
    unsafe {
        ptr::write_bytes(address as *mut u8, 0, PAGE as usize);
    }
}
pub fn start(info: BootInfo, map: &[u8]) -> ! {
    // SAFETY: Single bootstrap owner. Static buffers are inside retained kernel
    // image, distinct from source boot allocations. Length was validated by M1.
    unsafe {
        ptr::addr_of_mut!(INFO).write(MaybeUninit::new(info));
        ptr::copy_nonoverlapping(map.as_ptr(), ptr::addr_of_mut!(MAP).cast::<u8>(), map.len());
        let stack = arch::stack_top();
        // Discard loader stack only after boot inputs have been copied. The own
        // stack is 16-KiB and both guards will be absent under the new CR3.
        asm!("mov rsp, {stack}","xor rbp,rbp","call {entry}",stack=in(reg) stack,entry=sym run,options(noreturn));
    }
}
/// The Name of the endorsement key that the loader proved or enrolled; empty without one.
#[cfg(feature = "native-auth-tpm")]
fn endorsement() -> &'static [u8] {
    // SAFETY: Nothing writes this value after the start of `run`.
    unsafe { &*ptr::addr_of!(ENDORSEMENT) }.name()
}
/// What the loader says of a recovery start whose PCR 7 it checked.
#[cfg(feature = "native-sign-in")]
fn recovery_start() -> Option<RecoveryStart> {
    // SAFETY: Copies a value that nothing writes after the start of `run`.
    unsafe { RECOVERY_START }
}
#[cfg(feature = "native-window-session")]
fn disk() -> BootDisk {
    // SAFETY: Copies a value that nothing writes after the start of `run`.
    unsafe { DISK }
}
/// What the loader learned from the firmware for devices behind bridges.
#[cfg(any(
    feature = "native-xhci-probe",
    feature = "nvme-disk",
    feature = "native-hda"
))]
fn pci_root() -> PciRoot {
    // SAFETY: Copies a value that nothing writes after the start of `run`.
    unsafe { PCI_ROOT }
}
/// What the firmware of the computer is set to; only the desktop gets it.
#[cfg(feature = "native-window-session")]
fn language() -> Language {
    // SAFETY: Copies a value that nothing writes after the start of `run`.
    unsafe { LANGUAGE }
}
#[cfg(feature = "native-window-session")]
pub(crate) fn volume_id() -> [u8; 16] {
    // SAFETY: As for DISK, only the boot processor writes this before scheduling.
    unsafe { VOLUME_ID }
}
#[cfg(feature = "native-window-session-installer")]
fn medium() -> Option<Medium> {
    // SAFETY: Copies a value that nothing writes after the start of `run`.
    unsafe { MEDIUM }
}
/// Erases the static with the token; `run` erased the record of the loader.
/// The copies on the kernel stack and in registers are not erased.
#[cfg(feature = "native-window-session")]
fn take_install() -> Install {
    // SAFETY: Only the start of the installer calls this, on the boot processor
    // after `run` has written the value; no reference to it is ever made.
    unsafe {
        let install = ptr::addr_of!(INSTALL).read();
        ptr::addr_of_mut!(INSTALL).write_volatile(Install(Err(NO_RECORD)));
        install
    }
}

/// Whether the loader came from an installation medium, also in a kernel without
/// the installer.
#[cfg(feature = "native-window-session")]
fn from_medium() -> bool {
    matches!(disk(), BootDisk::Installer { .. })
}
extern "C" fn run() -> ! {
    arch::install();
    // SAFETY: INFO and MAP were initialized once before stack transfer and are
    // now immutable. FRAMES has this one exclusive bootstrap borrow, IF=0.
    let (info, map_bytes, frames) = unsafe {
        let info = (&*ptr::addr_of!(INFO)).assume_init_ref();
        (
            info,
            core::slice::from_raw_parts(
                ptr::addr_of!(MAP).cast::<u8>(),
                info.memory_map_len as usize,
            ),
            &mut *ptr::addr_of_mut!(FRAMES),
        )
    };
    #[cfg(feature = "native-window-session")]
    // SAFETY: The loader's retained BootInfo page, identity mapped here, has
    // both extensions in bounds. Any bytes are valid arrays. Nothing else runs
    // yet, and this is the only write of DISK and VOLUME_ID.
    unsafe {
        let bytes = ((info.bootinfo_start + DISK_OFFSET) as *const [u8; BOOT_DISK_SIZE]).read();
        DISK = BootDisk::decode(&bytes);
        if matches!(DISK, BootDisk::Captured { .. }) {
            VOLUME_ID = ((info.bootinfo_start + VOLUME_ID_OFFSET) as *const [u8; 16]).read();
        }
    }
    #[cfg(feature = "native-window-session-net")]
    let choosing;
    #[cfg(feature = "native-window-session")]
    // SAFETY: As above, for the record after it. The bytes are cleared because
    // they can hold the token.
    unsafe {
        let record = (info.bootinfo_start + INSTALL_OFFSET) as *mut [u8; INSTALL_SIZE];
        let decoded = Install::decode(&record.read());
        #[cfg(feature = "native-window-session-net")]
        {
            choosing = decoded.0.is_ok();
        }
        INSTALL = decoded;
        record.write_volatile([0; INSTALL_SIZE]);
    }
    #[cfg(feature = "automatic-reset")]
    session::adopt(info);
    // The start that tries the desktop belongs to a loader without a disk record.
    #[cfg(feature = "native-window-session-try")]
    if disk() != BootDisk::Unavailable {
        serial::fail_in(b"WINDOW", b"TRY_WITH_DISK");
    }
    // An installer start has no sign-in, key or project service: an image with
    // one of them stops before it makes any process.
    #[cfg(any(feature = "native-sign-in", feature = "test-window-session-projects"))]
    if from_medium() {
        serial::fail_in(b"WINDOW", b"SERVICES_ON_MEDIUM");
    }
    // The sign-in runs only in a virtual machine. This stop may go when the conditions for a
    // physical TPM in docs/contracts/TPM2-CRB.md are met. There is no screen here yet. The trial
    // installation on one computer has `computer::admit` instead, for this and for the disk.
    #[cfg(all(feature = "native-sign-in", not(feature = "trial-computer")))]
    if !arch::hypervisor_bit() {
        serial::fail_in(b"WINDOW", b"NOT_A_VIRTUAL_MACHINE");
    }
    #[cfg(feature = "framebuffer")]
    boot_protocol::graphics::validate_graphics_memory_map(info, map_bytes)
        .expect("copied graphics map");
    #[cfg(not(feature = "framebuffer"))]
    boot_protocol::validate_memory_map(info, map_bytes).expect("copied map");
    let map = MemoryMap::new(map_bytes, info.descriptor_size, info.descriptor_version).unwrap();
    let retained = info.retained_ranges().unwrap().map(|r| Range {
        start: r.start,
        end: r.end,
    });
    #[cfg(feature = "native-window-session-installer")]
    let retained = {
        // SAFETY: As for DISK; this is the only write of MEDIUM.
        let medium = unsafe {
            let bytes = ((info.bootinfo_start + MEDIUM_OFFSET) as *const [u8; MEDIUM_SIZE]).read();
            MEDIUM = Medium::decode(&bytes, &map, &info.retained_ranges().unwrap());
            MEDIUM
        };
        // The record reserves the copy, wherever it lies, until the restart.
        let copy = medium.map_or(Range { start: 0, end: 0 }, |medium| Range {
            start: medium.pages().start,
            end: medium.pages().end,
        });
        let mut all = [copy; 6];
        all[..5].copy_from_slice(&retained);
        all
    };
    #[cfg(feature = "native-auth-tpm")]
    // SAFETY: The loader's retained BootInfo page, identity mapped here, has these bytes, and
    // this is the only write of ENDORSEMENT.
    unsafe {
        let bytes = (info.bootinfo_start + ENDORSEMENT_OFFSET) as *const [u8; ENDORSEMENT_SIZE];
        ENDORSEMENT = Endorsement::decode(&bytes.read());
    }
    #[cfg(feature = "native-sign-in")]
    // SAFETY: The loader's retained BootInfo page, identity mapped here, has these bytes, and
    // this is the only write of RECOVERY_START.
    unsafe {
        let bytes = (info.bootinfo_start + RECOVERY_START_OFFSET) as *const _;
        RECOVERY_START = RecoveryStart::decode(&ptr::read(bytes));
    }
    #[cfg(feature = "native-window-session")]
    // SAFETY: The loader's retained BootInfo page, identity mapped here, has these bytes, and
    // this is the only write of LANGUAGE.
    unsafe {
        let bytes = (info.bootinfo_start + LANGUAGE_OFFSET) as *const [u8; LANGUAGE_SIZE];
        LANGUAGE = Language::decode(&bytes.read());
    }
    #[cfg(any(
        feature = "native-xhci-probe",
        feature = "nvme-disk",
        feature = "native-hda"
    ))]
    // SAFETY: The loader's retained BootInfo page, identity mapped here, has these bytes, and
    // this is the only write of PCI_ROOT.
    unsafe {
        let bytes = ((info.bootinfo_start + PCI_ROOT_OFFSET) as *const [u8; PCI_ROOT_SIZE]).read();
        // The pages of the table are memory of the loader, so `admit` never gives them away.
        PCI_ROOT =
            PciRoot::decode(&bytes, &map, &info.retained_ranges().unwrap()).unwrap_or_default();
    }
    for i in 0..map.len() {
        let d = map.descriptor(i).unwrap();
        let range = Range::pages(d.physical_start, d.number_of_pages).expect("descriptor range");
        frames.admit(range, d.memory_type, d.attributes, &retained);
    }
    frames
        .retain_kernel(Range {
            start: info.kernel_reserved_start,
            end: info.kernel_reserved_start + info.kernel_reserved_len,
        })
        .unwrap();
    check_map_rejections();
    for range in &retained {
        for page in (range.start..range.end).step_by(PAGE as usize) {
            if page < PAGE * FRAME_COUNT as u64 {
                assert_ne!(frames.owner(page).unwrap(), Owner::Free);
            }
        }
    }
    serial::write(b"KS-01:PASS\n");
    check_frames(frames);
    serial::write(b"KS-02:PASS\n");
    // First-fit before any table allocation: the lowest free frame is the SIPI page.
    #[cfg(feature = "native-smp")]
    let trampoline = smp::reserve_trampoline(frames);
    #[cfg(feature = "acpi-s3-core")]
    let wake_page = sleep::reserve_wake_page(frames);
    let mut paging = paging::Paging::new(frames);
    let text_end = ptr::addr_of!(__text_end) as u64;
    let rodata_end = ptr::addr_of!(__rodata_end) as u64;
    let kernel_end = ptr::addr_of!(__kernel_end) as u64;
    for page in (text_start()..kernel_end).step_by(PAGE as usize) {
        #[cfg(feature = "native-smp")]
        if smp::is_guard(page) {
            continue;
        }
        if !arch::is_guard(page) {
            paging.map(frames, page, page, page >= rodata_end, page < text_end);
        }
    }
    for range in [retained[1], retained[2], retained[4]] {
        for page in (range.start..range.end).step_by(PAGE as usize) {
            paging.map(
                frames,
                page,
                page,
                page >= info.stack_start && page < info.stack_start + info.stack_len,
                false,
            );
        }
    }
    // Creates the shared scratch PT; `begin_scratch` unmaps it again.
    #[cfg(any(
        feature = "milestone-m3",
        feature = "native-smp",
        feature = "if0-device-window"
    ))]
    paging.map(frames, paging::SCRATCH, nx_probe(), true, false);
    #[cfg(feature = "framebuffer")]
    crate::framebuffer::map(&mut paging, frames, &map);
    #[cfg(feature = "firmware-screen")]
    crate::screen::map(&mut paging, frames);
    // Needs the firmware identity map: may zero a new PT and writes the SIPI page.
    #[cfg(feature = "native-smp")]
    let smp_prepared = smp::prepare(frames, &mut paging, trampoline);
    // Same constraint as the SIPI page: written through the firmware identity map.
    #[cfg(feature = "acpi-s3-core")]
    let s3_prepared = sleep::prepare(frames, &mut paging, wake_page);
    // Pinned DMA pages are mapped while new tables are still identity-accessible.
    #[cfg(all(feature = "virtio-snd-transport", not(feature = "test-h03-audio-hda")))]
    let snd_pool = snd::prepare(frames, &mut paging);
    #[cfg(feature = "native-window-session-net")]
    let nvme_disk = match disk() {
        BootDisk::Installer {
            route, last_bus, ..
        } if choosing && !nvme::held() => {
            nvme::target_place(last_bus, route.as_ref().map(|(path, _)| path.steps()))
        }
        BootDisk::Captured { drive, .. }
            if matches!(drive.kind, boot_protocol::boot_disk::Kind::Nvme { .. })
                && !nvme::held() =>
        {
            Ok(nvme::place(drive.path.steps()))
        }
        _ => Ok(None),
    };
    paging.prepare_firmware_scratch(frames);
    #[cfg(feature = "if0-device-window")]
    paging.prepare_native_devices(frames);
    paging.map_tables(frames);
    #[cfg(feature = "test-m3-stray-interrupt")]
    arch::stray_interrupt();
    #[cfg(feature = "test-m3-syscall")]
    arch::leave_syscall_on();
    #[cfg(any(
        feature = "test-m3-user-read",
        feature = "test-m3-user-write",
        feature = "test-m3-user-exec"
    ))]
    arch::open_firmware_tables();
    arch::protection();
    arch::activate(paging.root);
    arch::page_protection();
    #[cfg(feature = "framebuffer")]
    crate::framebuffer::activated();
    #[cfg(feature = "firmware-screen")]
    {
        crate::screen::moved();
        serial::require();
    }
    #[cfg(any(feature = "native-window-session", feature = "native-hw-inventory"))]
    protections::report();
    let _discovery = acpi::discover(info, map_bytes, &mut paging);
    // The pool was filled from the memory map alone: reading these tables already needs pages.
    let devices = _discovery.device_memory().into_iter().flatten();
    if devices.fold(0, |taken, (start, end)| {
        taken + frames.withdraw(Range { start, end })
    }) > 0
    {
        serial::write(b"M2:POOL:DEVICE_MEMORY_TAKEN_OUT\n");
    }
    #[cfg(feature = "native-auth-tpm")]
    m3::derivation::choose(&map, &retained, _discovery);
    // The screen and the restart work from here. No disk was opened and USB was not started yet.
    #[cfg(feature = "native-window-session-net")]
    let nvme_disk = nvme_disk.unwrap_or_else(|code| nvme::stop(code));
    #[cfg(feature = "trial-computer")]
    computer::admit(&_discovery, nvme_disk.as_ref(), choosing);
    #[cfg(feature = "native-window-session-net")]
    m3::take_trial(info);
    #[cfg(feature = "native-xhci-probe")]
    {
        // Single BSP, IF=0. Activate the existing bounded RAM scratch mapping
        // before allocating native IOMMU tables under the new CR3.
        paging.begin_scratch(frames);
        #[cfg(not(any(feature = "usb-input", feature = "native-nvme-look")))]
        xhci::run(_discovery, &map, frames, &mut paging);
        // The trial of the disk chooses which of the two starts first.
        #[cfg(all(feature = "usb-input", not(feature = "native-nvme-probe")))]
        {
            #[cfg(feature = "native-window-session-net")]
            let disk = nvme_disk;
            #[cfg(not(feature = "native-window-session-net"))]
            let disk = None;
            // USB asks what the ports above the disk do, so they come first.
            #[cfg(feature = "native-window-session-net")]
            if let Some(disk) = &disk {
                nvme::check_ports(_discovery, disk, &map, frames, &mut paging);
            }
            xhci::start_session(_discovery, disk, &map, frames, &mut paging);
            #[cfg(feature = "trial-computer")]
            if nvme_disk.is_some() && !xhci::kept_off() {
                nvme::stop(b"USB_NOT_KEPT_OFF");
            }
        }
    }
    #[cfg(all(feature = "virtio-snd-transport", not(feature = "test-h03-audio-hda")))]
    {
        // Single BSP, IF=0: the same bounded scratch activation as above.
        paging.begin_scratch(frames);
        snd::run(frames, &mut paging, snd_pool);
    }
    #[cfg(feature = "native-nvme-probe")]
    {
        // Single BSP, IF=0: the same bounded scratch activation as above.
        paging.begin_scratch(frames);
        nvme_probe::run(_discovery, frames, &mut paging, &map);
    }
    // Beside the disk, the trial of the disk starts it.
    #[cfg(all(feature = "native-hda", not(feature = "native-hda-beside")))]
    {
        // Single BSP, IF=0: the same bounded scratch activation as above.
        paging.begin_scratch(frames);
        #[cfg(feature = "test-h03-audio-hda")]
        snd::run(_discovery, &map, frames, &mut paging);
        #[cfg(not(feature = "test-h03-audio-hda"))]
        if let Some(opened) = hda_probe::open(_discovery, &map, frames, &mut paging) {
            hda_probe::run(opened, |_| {});
        }
    }
    #[cfg(feature = "native-window-session-net")]
    if let Some(disk) = &nvme_disk {
        paging.begin_scratch(frames);
        m3::open_nvme(_discovery, &disk.path, frames, &mut paging, &map);
    }
    paging.audit(frames);
    assert_eq!(paging.leaf(text_start()) & (2 | (1 << 63)), 0);
    assert_eq!(paging.leaf(nx_probe()) & (2 | (1 << 63)), 2 | (1 << 63));
    assert_eq!(
        paging.leaf(arch::stack_top() - PAGE) & (2 | (1 << 63)),
        2 | (1 << 63)
    );
    for guard in arch::guard_pages() {
        assert_eq!(paging.leaf(guard), 0);
    }
    #[cfg(feature = "native-smp")]
    for guard in smp::guard_pages() {
        assert_eq!(paging.leaf(guard), 0);
    }
    serial::write(b"KS-03:PASS\n");
    #[cfg(feature = "native-smp")]
    smp::start(smp_prepared, &_discovery.madt, frames, &mut paging);
    #[cfg(feature = "native-smp")]
    smp::margins();
    #[cfg(feature = "native-smp")]
    lock::selftest();
    #[cfg(feature = "native-rtc")]
    rtc::run();
    if cfg!(feature = "test-m2-ro") {
        // SAFETY: Deliberate fault probe through an integer address; no Rust
        // reference is created to immutable text. Hardware WP must reject store.
        unsafe {
            asm!("mov byte ptr [{0}], 0",in(reg) text_start(),options(nostack));
        }
        serial::fail(b"M2_RO_DID_NOT_FAULT");
    }
    if cfg!(feature = "test-m2-nx") {
        // SAFETY: Deliberate execution probe; valid mapped data begins with ret,
        // but hardware NX must fault BEFORE any data is executed.
        unsafe {
            asm!("call {0}",in(reg) nx_probe());
        }
        serial::fail(b"M2_NX_DID_NOT_FAULT");
    }
    if cfg!(feature = "test-m2-absent") {
        // SAFETY: Test-only deliberate unmapped access uses assembly, avoiding a
        // Rust null dereference (which would be UB independently of hardware).
        unsafe {
            asm!("mov rax, [0]",out("rax") _,options(nostack));
        }
        serial::fail(b"M2_ABSENT_DID_NOT_FAULT");
    }
    if cfg!(feature = "test-m2-kernel-fault") {
        // SAFETY: Test-only architected #UD; own IDT must stop with raw exit35.
        unsafe {
            asm!("ud2", options(noreturn));
        }
    }
    if cfg!(feature = "test-m2-double-fault") {
        arch::double_fault_probe();
    }
    #[cfg(feature = "native-dispi-probe")]
    crate::dispi::run();
    #[cfg(all(feature = "graphics-g0", not(feature = "native-dispi-probe")))]
    crate::graphics::run();
    #[cfg(feature = "milestone-m3")]
    {
        serial::write(b"M2:PASS\n");
        #[cfg(feature = "test-system-s3")]
        sleep::stash(s3_prepared);
        m3::start(frames, paging);
    }
    #[cfg(all(not(feature = "milestone-m3"), not(feature = "graphics-g0")))]
    {
        serial::write(b"M2:PASS\nM1:PASS\n");
        #[cfg(feature = "native-acpi-s3")]
        sleep::run(frames, &mut paging, s3_prepared);
        #[cfg(feature = "native-acpi-s5")]
        power::off();
        // Halts instead of using the isa-debug-exit port (undefined on physical PCs).
        #[cfg(feature = "native-hw-inventory")]
        hw_inventory::run(info, _discovery, &map, frames, &mut paging);
        #[cfg(feature = "native-tpm-measure")]
        tpm_measure::run(info, _discovery, frames, &mut paging);
        #[cfg(feature = "native-nvme-look")]
        look::run(_discovery, &map, frames, &mut paging);
        #[cfg(not(feature = "firmware-screen"))]
        serial::exit(0x10)
    }
}

fn check_map_rejections() {
    let mut bytes = [0u8; 96];
    bytes[..4].copy_from_slice(&7u32.to_le_bytes());
    bytes[8..16].copy_from_slice(&PAGE.to_le_bytes());
    bytes[24..32].copy_from_slice(&2u64.to_le_bytes());
    let (first, second) = bytes.split_at_mut(48);
    second.copy_from_slice(first);
    assert!(MemoryMap::new(&bytes, 48, 1).is_err());
    bytes[24..32].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(MemoryMap::new(&bytes[..48], 48, 1).is_err());
    let mut small = Frames::<8>::new();
    small.admit(
        Range::pages(0, 8).unwrap(),
        7,
        8,
        &[Range::pages(2 * PAGE, 1).unwrap()],
    );
    let mut seen = [false; 8];
    while let Ok(address) = small.allocate(Owner::Kernel, |_| {}) {
        assert_ne!(address, 2 * PAGE);
        let i = (address / PAGE) as usize;
        assert!(!seen[i]);
        seen[i] = true;
    }
    assert_eq!(seen.iter().filter(|x| **x).count(), 6);
}
fn check_frames(frames: &mut Frames<FRAME_COUNT>) {
    let old = Owner::User(1, Kind::Data);
    let new = Owner::User(2, Kind::Data);
    let address = frames.allocate(old, zero).unwrap();
    // SAFETY: Exclusive allocated frame, firmware identitymapped; no aliases or
    // Rust references. Full-page pattern tests actual zeroing across ownership.
    unsafe {
        ptr::write_bytes(address as *mut u8, 0xa5, PAGE as usize);
    }
    assert!(frames
        .free(address, new, |_| panic!("wrong-owner zero"))
        .is_err());
    frames.free(address, old, zero).unwrap();
    assert!(is_zero(address));
    let again = frames.allocate(new, zero).unwrap();
    assert_eq!(again, address);
    assert!(is_zero(again));
    frames.free(again, new, zero).unwrap();
    // SAFETY: Exclusive scratch, static rather than 16-KiB stack allocation.
    let quota = unsafe { &mut *ptr::addr_of_mut!(QUOTA_FRAMES) };
    let mut previous = 0;
    for slot in quota.iter_mut() {
        *slot = frames.allocate(old, zero).unwrap();
        assert!(is_zero(*slot));
        // First-fit plus ownership assertion checks every success is unique.
        assert_eq!(frames.owner(*slot).unwrap(), old);
        assert!(*slot != 0 && *slot > previous);
        previous = *slot;
    }
    assert_eq!(
        frames.allocate(old, |_| panic!("quota must precede mutation")),
        Err(kernel_core::Error::Quota)
    );
    for &address in quota.iter() {
        frames.free(address, old, zero).unwrap();
    }
}
fn is_zero(address: u64) -> bool {
    for i in 0..PAGE as usize {
        // SAFETY: Exclusive allocated/freed-yet-unreused page with firmware
        // identity mapping; volatile makes this a physical zeroing observation.
        if unsafe { (address as *const u8).add(i).read_volatile() } != 0 {
            return false;
        }
    }
    true
}
// Every retained loader range M2 identity-maps must be trackable by `Frames`.
const _: () = assert!(FRAME_COUNT as u64 * PAGE == boot_protocol::ALLOCATION_LIMIT);

/// Copies and validates the loader's firmware-facts extension.
#[cfg(any(feature = "native-hw-inventory", feature = "native-tpm-measure"))]
fn secure_boot(info: &BootInfo) -> Option<boot_protocol::firmware::SecureBoot> {
    use boot_protocol::firmware::{self, FACTS_OFFSET, FACTS_SIZE};
    let address = info.bootinfo_start.checked_add(FACTS_OFFSET)?;
    let end = address.checked_add(FACTS_SIZE as u64)?;
    if end > info.bootinfo_start.checked_add(info.bootinfo_len)? {
        return None;
    }
    // SAFETY: BootInfo validation established an aligned, retained, identity-
    // mapped one-page handoff allocation; the 16 bytes lie within it and are
    // copied by value before parsing. A loader without the extension left them zero.
    let bytes = unsafe { core::ptr::read_unaligned(address as *const [u8; FACTS_SIZE]) };
    firmware::decode(&bytes).ok()
}

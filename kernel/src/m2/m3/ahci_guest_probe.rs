//! TEST-only host-prepared hotplug HBA. No product or physical device authority.
use super::*;
use baryon_os_ahci::{
    command::Range,
    reader::{Access, Error as AhciError, Page, Reader, WriteAccess, WriteError, Writer},
};
use core::sync::atomic::{fence, AtomicBool, Ordering};
use pci_core::{Mechanism1, PciAddress, PciConfigAccess};

#[path = "../../../../experiments/hardware/ahci-guest-probe/contract.rs"]
mod contract;

const BRIDGE: PciAddress = PciAddress {
    segment: 0,
    bus: 0,
    device: 6,
    function: 0,
};
const MMIO: u64 = 0x3f06_0000;
const WAIT_POLLS: u32 = 1024;
static GRANT: AtomicBool = AtomicBool::new(false);
static mut PROBE: Option<Probe> = None;
// Separate TEST-only CPU scratch; never exposed in the four-page DMA aperture.
static mut SNAPSHOT: [u8; 16384] = [0; 16384];

struct Probe {
    window: contract::BridgeWindow,
    pages: [u64; 4],
    polls: u32,
}

impl Probe {
    fn snapshot(&self) {
        fence(Ordering::SeqCst);
        for (index, &page) in self.pages.iter().enumerate() {
            for offset in 0..4096 {
                // SAFETY: Exact mapped, pinned page; only called between completed
                // synchronous requests. TEST IF0 exclusively owns separate BSS scratch.
                unsafe {
                    let byte = ((page + offset as u64) as *const u8).read_volatile();
                    core::ptr::addr_of_mut!(SNAPSHOT)
                        .cast::<u8>()
                        .add(index * 4096 + offset)
                        .write(byte);
                }
            }
        }
    }
    fn assert_unchanged(&self) {
        fence(Ordering::SeqCst);
        for (index, &page) in self.pages.iter().enumerate() {
            for offset in 0..4096 {
                // SAFETY: Same exact idle DMA pages and initialized, distinct
                // TEST-only BSS snapshot, without aliasing Rust references.
                unsafe {
                    let byte = ((page + offset as u64) as *const u8).read_volatile();
                    let expected = core::ptr::addr_of!(SNAPSHOT)
                        .cast::<u8>()
                        .add(index * 4096 + offset)
                        .read();
                    assert_eq!(byte, expected);
                }
            }
        }
    }
}

fn config() -> Mechanism1 {
    let flags: u64;
    // SAFETY: Balanced stack access only captures flags; this does not change IF.
    unsafe {
        core::arch::asm!("pushfq", "pop {}", out(reg) flags, options(preserves_flags));
    }
    assert_eq!(
        flags & 0x200,
        0,
        "AHCI fixture requires exclusive IF0 PCI access"
    );
    // SAFETY: TEST is single-core, at CPL0 with IF0. This adapter is used only
    // synchronously; no other code accesses CF8/CFC while each call executes.
    unsafe { Mechanism1::new() }
}

fn read(address: PciAddress, offset: u8) -> u32 {
    config().read_u32(address, offset).unwrap()
}

fn window() -> Option<contract::BridgeWindow> {
    contract::bridge_window(
        read(BRIDGE, 0),
        read(BRIDGE, 8),
        read(BRIDGE, 0xc),
        read(BRIDGE, 4),
        read(BRIDGE, 0x18),
        read(BRIDGE, 0x20),
    )
}

fn target(bus: u8) -> PciAddress {
    PciAddress {
        segment: 0,
        bus,
        device: 1,
        function: 0,
    }
}

fn fail(marker: &'static [u8]) -> ! {
    // The host owns VM power separately. No retained DMA allocation is freed.
    serial::fail(marker)
}

fn assert_pages(probe: &Probe, frames: &Frames<FRAME_COUNT>, kernel: &Paging) {
    for (i, &page) in probe.pages.iter().enumerate() {
        assert_eq!(page, probe.pages[0] + i as u64 * PAGE);
        assert_eq!(frames.owner(page), Ok(Owner::Kernel));
        let leaf = kernel.leaf(page);
        assert_eq!(leaf & (1 | 2 | 4 | NX), 1 | 2 | NX);
        assert_eq!(leaf & 0x000f_ffff_ffff_f000, page);
    }
    let leaf = kernel.leaf(MMIO);
    assert_eq!(leaf & (1 | 2 | 4 | 8 | 16 | NX), 1 | 2 | 8 | 16 | NX);
    assert_eq!(leaf & 0x000f_ffff_ffff_f000, probe.window.base);
}

pub fn prepare(frames: &mut Frames<FRAME_COUNT>, kernel: &mut Paging) {
    let window = window().unwrap_or_else(|| fail(b"AHCI:GUEST:FAIL:APERTURE\n"));
    if read(target(window.bus), 0) != u32::MAX {
        serial::write(b"AHCI:GUEST:REFUSED:PREEXISTING\n");
        serial::exit(0x11);
    }
    // The reserved downstream bus must be completely empty before readiness.
    // Numeric BAR bounds alone cannot establish that its window is unoccupied.
    for device in 0..32 {
        for function in 0..8 {
            let address = PciAddress {
                segment: 0,
                bus: window.bus,
                device,
                function,
            };
            if read(address, 0) != u32::MAX {
                fail(b"AHCI:GUEST:FAIL:BRIDGE_NOT_EMPTY\n");
            }
        }
    }
    let mut pages = [0; 4];
    for page in &mut pages {
        *page = frames
            .allocate(Owner::Kernel, paging::zero_dynamic)
            .unwrap();
    }
    // Allocate the complete pool before mapping can consume page-table frames.
    // Actual adjacency and ownership are still checked, never inferred.
    for (index, &page) in pages.iter().enumerate() {
        assert_eq!(page, pages[0] + index as u64 * PAGE);
        assert_eq!(frames.owner(page), Ok(Owner::Kernel));
        kernel.map(frames, page, page, true, false);
    }
    assert_eq!(kernel.leaf(MMIO), 0);
    kernel.map_mmio(frames, MMIO, window.base).unwrap();
    let probe = Probe {
        window,
        pages,
        polls: 0,
    };
    assert_pages(&probe, frames, kernel);
    assert_eq!(self::window(), Some(window));
    assert_eq!(read(target(window.bus), 0), u32::MAX);
    // SAFETY: Exact TEST-only single-core IF0 initialization, once before STATE
    // exists. Frames stay Owner::Kernel and are never returned before VM poweroff.
    unsafe {
        assert!((*core::ptr::addr_of!(PROBE)).is_none());
        *core::ptr::addr_of_mut!(PROBE) = Some(probe);
    }
    serial::write(b"AHCI:GUEST:ABSENT\nAHCI:GUEST:READY\n");
}

struct Adapter {
    window: contract::BridgeWindow,
    pages: [u64; 4],
}

impl Adapter {
    fn address(&self) -> PciAddress {
        target(self.window.bus)
    }
    fn matches(&self) -> bool {
        window() == Some(self.window)
            && read(self.address(), 0) == 0x2922_8086
            && read(self.address(), 0x24) == self.window.base as u32
    }
    fn page(&self, page: Page) -> u64 {
        self.pages[match page {
            Page::List => 0,
            Page::Fis => 1,
            Page::Table => 2,
            Page::Data => 3,
        }]
    }
}

impl Access for Adapter {
    fn mapped_bytes(&self) -> u64 {
        PAGE
    }
    fn aperture(&self) -> Range {
        Range {
            start: self.pages[0],
            bytes: 4 * PAGE,
        }
    }
    fn physical(&self, page: Page) -> u64 {
        self.page(page)
    }
    fn command(&mut self) -> Option<u16> {
        self.matches().then(|| read(self.address(), 4) as u16)
    }
    fn set_command(&mut self, value: u16) -> bool {
        self.matches() && config().write_u16(self.address(), 4, value).is_ok()
    }
    fn read32(&mut self, offset: u32) -> Option<u32> {
        if offset & 3 != 0 || offset > 4092 || !self.matches() {
            return None;
        }
        // SAFETY: Stable exclusive one-page HBA mapping, supervisor UC/NX,
        // aligned validated offset; the fixture alone owns this fresh function.
        Some(unsafe { ((MMIO + u64::from(offset)) as *const u32).read_volatile() })
    }
    fn write32(&mut self, offset: u32, value: u32) -> bool {
        if offset & 3 != 0 || offset > 4092 || !self.matches() {
            return false;
        }
        // SAFETY: Same exclusive bounded UC/NX mapping as read32.
        unsafe {
            ((MMIO + u64::from(offset)) as *mut u32).write_volatile(value);
        }
        true
    }
    fn zero(&mut self, page: Page) -> bool {
        for offset in 0..4096 {
            // SAFETY: The named page is an exact owned 4096-byte allocation,
            // permanently mapped and pinned; no Rust reference aliases it.
            unsafe {
                ((self.page(page) + offset) as *mut u8).write_volatile(0);
            }
        }
        true
    }
    fn load(&mut self, page: Page, offset: usize, out: &mut [u8]) -> bool {
        if offset.checked_add(out.len()).is_none_or(|end| end > 4096) {
            return false;
        }
        for (i, byte) in out.iter_mut().enumerate() {
            // SAFETY: Checked exact page range; DMA publication ordering occurs
            // before completed data is read, and output is a separate Rust slice.
            *byte =
                unsafe { ((self.page(page) + (offset + i) as u64) as *const u8).read_volatile() };
        }
        true
    }
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]) -> bool {
        if offset.checked_add(bytes.len()).is_none_or(|end| end > 4096) {
            return false;
        }
        for (i, &byte) in bytes.iter().enumerate() {
            // SAFETY: Exact owned page and validated range; source is copied
            // synchronously before publication and cannot alias fixture pages.
            unsafe {
                ((self.page(page) + (offset + i) as u64) as *mut u8).write_volatile(byte);
            }
        }
        true
    }
    fn publish(&mut self) {
        // Coherent x86 QEMU fixture only; not an IOMMU or noncoherent-DMA claim.
        fence(Ordering::SeqCst);
    }
}
impl WriteAccess for Adapter {
    fn write_authorized(&self) -> bool {
        GRANT.load(Ordering::SeqCst) && self.matches()
    }
}

fn exercise(probe: &Probe, state: &State) -> ! {
    assert_pages(probe, &state.frames, &state.kernel);
    assert_eq!(window(), Some(probe.window));
    let address = target(probe.window.bus);
    assert_eq!(read(address, 0), 0x2922_8086);
    assert_eq!(read(address, 8) >> 8, 0x010601);
    assert_eq!(read(address, 0xc) >> 16 & 0x7f, 0);
    assert_eq!(
        read(address, 4) & 7,
        0,
        "fresh HBA must have decoding and BME off"
    );
    assert_eq!(
        read(address, 0x24),
        0,
        "fresh BAR must not be firmware configured"
    );
    assert!(probe.window.base + PAGE <= probe.window.end);
    config()
        .write_u32(address, 0x24, probe.window.base as u32)
        .unwrap();
    config().write_u16(address, 4, 0x402).unwrap();
    let mut pci = [0u8; 256];
    for offset in (0..256).step_by(4) {
        pci[offset..offset + 4].copy_from_slice(&read(address, offset as u8).to_le_bytes());
    }
    let descriptor =
        baryon_os_ahci::validate_abar(address, &pci, probe.window.base..probe.window.base + PAGE)
            .unwrap();
    let mut adapter = Adapter {
        window: probe.window,
        pages: probe.pages,
    };
    assert_eq!(
        adapter.read32(4),
        Some(0),
        "cold GHC only; no reset or ownership bypass"
    );
    assert!(adapter.write32(4, 1 << 31));
    assert_eq!(adapter.command().unwrap() & 4, 0);
    let mut reader = match Reader::attach(adapter, descriptor, 0) {
        Ok(reader) => reader,
        Err(_) => fail(b"AHCI:GUEST:FAIL:ATTACH\n"),
    };
    let geometry = reader.identify().unwrap();
    assert_eq!(geometry.sector_bytes(), 512);
    assert_eq!(geometry.sectors(), 16384);
    serial::write(b"AHCI:GUEST:IDENTIFY\n");
    // No clone/downgrade: the same retained Reader is returned on denied admission.
    probe.snapshot();
    let mut reader = match Writer::from_identified(reader) {
        Err((WriteError::Denied, reader)) => reader,
        _ => fail(b"AHCI:GUEST:FAIL:DENIED_CONVERSION\n"),
    };
    probe.assert_unchanged();
    let mut output = [0u8; 514];
    output[0] = 0x6d;
    output[513] = 0x97;
    reader.read(7, 1, &mut output[1..513]).unwrap();
    for i in 0..512 {
        assert_eq!(output[i + 1], contract::original_byte(7 * 512 + i));
    }
    assert_eq!((output[0], output[513]), (0x6d, 0x97));
    serial::write(b"AHCI:GUEST:READ\n");
    GRANT.store(true, Ordering::SeqCst);
    let mut writer = match Writer::from_identified(reader) {
        Ok(writer) => writer,
        Err(_) => fail(b"AHCI:GUEST:FAIL:WRITE_ADMISSION\n"),
    };
    let mut input = [0u8; 512];
    for (i, byte) in input.iter_mut().enumerate() {
        *byte = contract::written_byte(i);
    }
    probe.snapshot();
    assert_eq!(
        writer.write(8, 1, &input[..511]),
        Err(WriteError::Refused(AhciError::Request))
    );
    probe.assert_unchanged();
    writer.write(8, 1, &input).unwrap();
    writer.flush().unwrap();
    writer.read(8, 1, &mut output[1..513]).unwrap();
    assert_eq!(output[1..513], input);
    assert_eq!((output[0], output[513]), (0x6d, 0x97));
    probe.snapshot();
    GRANT.store(false, Ordering::SeqCst);
    assert_eq!(writer.write(8, 1, &input), Err(WriteError::Denied));
    assert_eq!(writer.flush(), Err(WriteError::Denied));
    probe.assert_unchanged();
    serial::write(b"AHCI:GUEST:WRITE_FLUSH_READBACK\n");
    let mut adapter = match writer.finish() {
        Ok(adapter) => adapter,
        Err((_, retained)) => {
            core::mem::forget(retained);
            fail(b"AHCI:GUEST:FAIL:QUIESCE\n");
        }
    };
    assert_eq!(adapter.command().unwrap() & 4, 0);
    assert_eq!(adapter.read32(0x118).unwrap() & 0xc011, 0);
    assert_eq!(adapter.read32(0x134), Some(0));
    assert_eq!(adapter.read32(0x138), Some(0));
    assert_pages(probe, &state.frames, &state.kernel);
    serial::write(b"AHCI:GUEST:QUIESCED\nAHCI:GUEST:PASS\nM1:PASS\n");
    serial::exit(0x10)
}

pub fn poll(state: &mut State) -> Option<*const u64> {
    let _ = config();
    // SAFETY: Exact single-core IF0 TEST dispatch; no nested probe callback or
    // other access to PROBE exists. Allocations outlive this borrow and the VM.
    let probe = unsafe { (*core::ptr::addr_of_mut!(PROBE)).as_mut().unwrap() };
    probe.polls += 1;
    if window() != Some(probe.window) || probe.polls > WAIT_POLLS {
        fail(b"AHCI:GUEST:FAIL:WAIT_OR_APERTURE\n");
    }
    if read(target(probe.window.bus), 0) == u32::MAX {
        return None;
    }
    exercise(probe, state)
}

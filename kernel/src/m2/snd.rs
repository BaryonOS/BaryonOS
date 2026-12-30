//! H03-T3a: kernel-only virtio-snd PCM output fixture. QEMU 8.2
//! `virtio-sound-pci` at the fixture address 00:08.0 only; IF=0, one CPU,
//! polling with TSC deadlines, no interrupt of any kind.
//!
//! In T3a the kernel generates a fixed stereo S16 48 kHz pattern and the host
//! compares the WAV output exactly. T3b row 6 reuses this transport for an
//! isolated broker submit fixture. Neither profile enables the capture queue
//! or supplies a production audio interface.
//!
//! Trust model (`drivers/virtio-snd/TRANSPORT.md` §2): trusted QEMU kernel
//! transport without an IOMMU. Descriptors point only into six Kernel-owned,
//! identity-mapped RW/NX pages that stay pinned until VM exit, also after a
//! fence or quarantine; that bounds what this driver asks for, it is not DMA
//! isolation. Device-writable data is limited to the control response, event
//! buffers and TX status words; PCM is device-readable only.
use super::clock::{rdtsc, Clock};
use super::{paging, zero, FRAME_COUNT};
use crate::serial;
#[cfg(feature = "native-virtio-snd-probe")]
use core::hint::spin_loop;
use core::sync::atomic::{fence, Ordering};
use kernel_core::{Frames, Owner, PAGE};
use nieuw_os_virtio_snd::controller::{
    Access, Barrier, Controller, Fault, Region as MappedRegion, Regions as MappedRegions,
};
#[cfg(feature = "native-virtio-snd-probe")]
use nieuw_os_virtio_snd::queue::{
    Pattern, FIXTURE_PERIOD_BYTES, FIXTURE_PERIOD_FRAMES, FIXTURE_TOTAL_PERIODS, STATUS_LIVE,
    STATUS_NEEDS_RESET,
};
use nieuw_os_virtio_snd::{
    pcm,
    queue::{self, Phase, Pool, ACTIVE, TX_SLOTS},
    VIRTIO_SND_PCI_DEVICE_ID,
};
use pci_core::{Mechanism1, PciAddress, PciConfigAccess};
use virtio_core::{parse_capabilities_for, Bar, Region};

/// IF0 fixture MMIO window (`if0-device-window`); xHCI is excluded here.
const WINDOW: u64 = super::paging::SND_MMIO;
const WINDOW_PAGES: u64 = super::paging::SND_PAGES;
/// Provisional fixture address (B4); not a VM-FR inventory reservation.
const FIXTURE: PciAddress = PciAddress {
    segment: 0,
    bus: 0,
    device: 8,
    function: 0,
};
const VIRTIO_VENDOR: u16 = 0x1af4;
const IO: u16 = 1;
const MEMORY: u16 = 2;
const BUS_MASTER: u16 = 4;
const INT_DISABLE: u16 = 1 << 10;
// Ring indices into `ACTIVE`.
const CONTROL: usize = 0;
const TX: usize = 2;
// Deadlines in milliseconds of the PIT-calibrated TSC (virtual time under
// `-icount`). The drain lets QEMU's audio timer write the accepted samples.
const TX_PROGRESS_MS: u64 = 500;
const DRAIN_MS: u64 = 200;
const FENCE_MS: u64 = 100;
/// Fence and quarantine fixtures interrupt pattern A after this many periods.
#[cfg(feature = "native-virtio-snd-probe")]
const FENCE_AFTER: u32 = 10;
#[cfg(feature = "native-virtio-snd-probe")]
const LEAF_MASK: u64 = 0x000f_ffff_ffff_f000 | 1 | 2 | 4 | (1 << 63);

fn decimal(label: &[u8], value: u64, suffix: &[u8]) {
    serial::write(label);
    serial::decimal(value);
    serial::write(suffix);
}

fn hex_byte(label: &[u8], value: u8) {
    let digit = |nibble: u8| {
        if nibble < 10 {
            b'0' + nibble
        } else {
            b'a' + nibble - 10
        }
    };
    serial::write(label);
    serial::write(&[digit(value >> 4), digit(value & 15), b'\n']);
}

/// The counter value `ms` from now.
fn after(clock: Clock, ms: u64) -> u64 {
    rdtsc().saturating_add(ms.saturating_mul(clock.per_ms))
}

fn past(deadline: u64) -> bool {
    rdtsc() >= deadline
}

/// One validated virtio capability region inside the mapped fixture BAR.
#[derive(Clone, Copy)]
struct Window {
    base: u64,
    length: u32,
}

impl Window {
    fn at(self, offset: u32, width: u32) -> u64 {
        assert!(
            offset.is_multiple_of(width)
                && offset
                    .checked_add(width)
                    .is_some_and(|end| end <= self.length),
            "virtio-snd MMIO access outside its capability region"
        );
        self.base + u64::from(offset)
    }
    fn r8(self, offset: u32) -> u8 {
        let address = self.at(offset, 1);
        // SAFETY: `address` lies inside a validated capability region of the
        // fixture BAR, mapped supervisor UC/NX in the audited IF0 window; the
        // access is bounded and naturally aligned. No Rust reference exists.
        unsafe { (address as *const u8).read_volatile() }
    }
    fn r16(self, offset: u32) -> u16 {
        let address = self.at(offset, 2);
        // SAFETY: As `r8`; aligned 16-bit register.
        unsafe { (address as *const u16).read_volatile() }
    }
    fn r32(self, offset: u32) -> u32 {
        let address = self.at(offset, 4);
        // SAFETY: As `r8`; aligned 32-bit register.
        unsafe { (address as *const u32).read_volatile() }
    }
    fn w8(self, offset: u32, value: u8) {
        let address = self.at(offset, 1);
        // SAFETY: As `r8`; the kernel is the only writer of this function.
        unsafe { (address as *mut u8).write_volatile(value) }
    }
    fn w16(self, offset: u32, value: u16) {
        let address = self.at(offset, 2);
        // SAFETY: As `w8`; aligned 16-bit register.
        unsafe { (address as *mut u16).write_volatile(value) }
    }
    fn w32(self, offset: u32, value: u32) {
        let address = self.at(offset, 4);
        // SAFETY: As `w8`; aligned 32-bit register.
        unsafe { (address as *mut u32).write_volatile(value) }
    }
}

/// Volatile access to the pinned identity-mapped DMA pool only.
#[derive(Clone, Copy)]
struct Dma {
    pages: [u64; Pool::PAGES],
}

impl Dma {
    fn check(self, address: u64, width: u64) -> u64 {
        assert!(
            address.is_multiple_of(width)
                && self
                    .pages
                    .iter()
                    .any(|page| *page <= address && address + width <= *page + PAGE),
            "virtio-snd DMA access outside the pinned pool"
        );
        address
    }
    fn r8(self, address: u64) -> u8 {
        let address = self.check(address, 1);
        // SAFETY: Kernel-owned pool page, identity-mapped RW/NX and pinned for
        // the boot; the device may write it concurrently, so only volatile
        // integer accesses are used and no Rust reference is formed.
        unsafe { (address as *const u8).read_volatile() }
    }
    fn r16(self, address: u64) -> u16 {
        let address = self.check(address, 2);
        // SAFETY: As `r8`; aligned.
        unsafe { (address as *const u16).read_volatile() }
    }
    fn r32(self, address: u64) -> u32 {
        let address = self.check(address, 4);
        // SAFETY: As `r8`; aligned.
        unsafe { (address as *const u32).read_volatile() }
    }
    fn w8(self, address: u64, value: u8) {
        let address = self.check(address, 1);
        // SAFETY: As `r8`; only this single-CPU driver writes the pool.
        unsafe { (address as *mut u8).write_volatile(value) }
    }
    fn w16(self, address: u64, value: u16) {
        let address = self.check(address, 2);
        // SAFETY: As `w8`; aligned.
        unsafe { (address as *mut u16).write_volatile(value) }
    }
    fn w32(self, address: u64, value: u32) {
        let address = self.check(address, 4);
        // SAFETY: As `w8`; aligned.
        unsafe { (address as *mut u32).write_volatile(value) }
    }
    fn w64(self, address: u64, value: u64) {
        let address = self.check(address, 8);
        // SAFETY: As `w8`; aligned.
        unsafe { (address as *mut u64).write_volatile(value) }
    }
}

/// Configuration access bound to the fixture function.
struct Pci(Mechanism1);

impl Pci {
    fn read(&mut self, offset: u8) -> Result<u32, Fault> {
        self.0.read_u32(FIXTURE, offset).map_err(|_| Fault::Pci)
    }
    fn write(&mut self, offset: u8, value: u32) -> Result<(), Fault> {
        self.0
            .write_u32(FIXTURE, offset, value)
            .map_err(|_| Fault::Pci)
    }
    fn command(&mut self) -> Result<u16, Fault> {
        Ok(self.read(4)? as u16)
    }
    /// 16-bit write (keeps the W1C status bits) plus exact read-back.
    fn set_command(&mut self, value: u16) -> Result<(), Fault> {
        self.0
            .write_u16(FIXTURE, 4, value)
            .map_err(|_| Fault::Pci)?;
        if self.command()? & (IO | MEMORY | BUS_MASTER | INT_DISABLE) != value {
            return Err(Fault::Pci);
        }
        Ok(())
    }
    /// MSI enable off and MSI-X off plus function mask, each read back. INTx is
    /// already disabled by command bit 10; IF stays 0 throughout.
    fn mask_interrupts(&mut self) -> Result<(), Fault> {
        if self.read(4)? & (1 << 20) == 0 {
            return Ok(());
        }
        let mut next = (self.read(0x34)? & 0xff) as u8;
        let mut visited = [false; 64];
        for _ in 0..48 {
            if next == 0 {
                return Ok(());
            }
            if next < 0x40 || next & 3 != 0 || visited[usize::from(next / 4)] {
                return Err(Fault::Profile);
            }
            visited[usize::from(next / 4)] = true;
            let cap = self.read(next)?;
            let control = (cap >> 16) as u16;
            let wanted = match cap as u8 {
                5 => Some(control & !1),
                0x11 => Some((control & !(1 << 15)) | (1 << 14)),
                _ => None,
            };
            if let Some(value) = wanted {
                self.0
                    .write_u16(FIXTURE, next + 2, value)
                    .map_err(|_| Fault::Pci)?;
                if (self.read(next)? >> 16) as u16 != value {
                    return Err(Fault::Pci);
                }
            }
            next = (cap >> 8) as u8;
        }
        Err(Fault::Profile)
    }
    /// Sizes the memory BARs with decoding disabled; every BAR is restored
    /// and read back. I/O BARs are never used.
    fn size_bars(&mut self) -> Result<[Bar; 6], Fault> {
        let mut bars = [Bar::NONE; 6];
        let mut index = 0u8;
        while index < 6 {
            let offset = 0x10 + index * 4;
            let low = self.read(offset)?;
            if low & 1 != 0 {
                index += 1;
                continue;
            }
            let wide = low & 6 == 4;
            if low & 6 != 0 && !wide || wide && index == 5 {
                return Err(Fault::Profile);
            }
            let high = if wide { self.read(offset + 4)? } else { 0 };
            self.write(offset, u32::MAX)?;
            if wide {
                self.write(offset + 4, u32::MAX)?;
            }
            let mask_low = self.read(offset)?;
            let mask_high = if wide {
                self.read(offset + 4)?
            } else {
                u32::MAX
            };
            self.write(offset, low)?;
            if wide {
                self.write(offset + 4, high)?;
            }
            if self.read(offset)? != low || wide && self.read(offset + 4)? != high {
                return Err(Fault::Pci);
            }
            let base = u64::from(low & !15) | u64::from(high) << 32;
            let mask = u64::from(mask_low & !15) | u64::from(mask_high) << 32;
            let size = (!mask).wrapping_add(1);
            if base != 0 && mask_low & !15 != 0 {
                if !size.is_power_of_two() || size < PAGE || base & (size - 1) != 0 {
                    return Err(Fault::Profile);
                }
                bars[usize::from(index)] = Bar {
                    base,
                    size,
                    is_memory: true,
                };
            }
            index += if wide { 2 } else { 1 };
        }
        Ok(bars)
    }
}

/// Before `map_tables`: six Kernel-owned frames, zeroed through the firmware
/// identity map and mapped identity RW/NX. They are never freed.
pub fn prepare(frames: &mut Frames<FRAME_COUNT>, paging: &mut paging::Paging) -> Pool {
    let mut pages = [0u64; Pool::PAGES];
    for page in &mut pages {
        *page = frames
            .allocate(Owner::Kernel, zero)
            .unwrap_or_else(|_| serial::fail(b"SND_POOL"));
        paging.map(frames, *page, *page, true, false);
    }
    Pool::new(pages, PAGE * FRAME_COUNT as u64).unwrap_or_else(|_| serial::fail(b"SND_POOL"))
}

enum Located {
    Fixture,
    Absent,
    Elsewhere,
}

fn locate(pci: &mut Pci) -> Located {
    let mut found = 0u32;
    let mut at_fixture = false;
    pci_core::enumerate(&mut pci.0, |device| {
        if device.vendor_id == VIRTIO_VENDOR && device.device_id == VIRTIO_SND_PCI_DEVICE_ID {
            found += 1;
            at_fixture |= device.address == FIXTURE;
        }
    })
    .unwrap_or_else(|_| serial::fail(b"SND_PCI_SCAN"));
    match (found, at_fixture) {
        (0, _) => Located::Absent,
        (1, true) => Located::Fixture,
        _ => Located::Elsewhere,
    }
}

/// Bound by attach to the same fixed function, validated mapped windows and pinned pool.
struct Hardware {
    pci: Pci,
    windows: [Window; 3],
    pool: Pool,
    dma: Dma,
}
impl Hardware {
    fn mmio(&self, address: u64) -> (Window, u32) {
        let window = self
            .windows
            .iter()
            .copied()
            .find(|window| {
                address
                    .checked_sub(window.base)
                    .is_some_and(|offset| offset < u64::from(window.length))
            })
            .expect("virtio-snd MMIO address outside mapped capability regions");
        (window, (address - window.base) as u32)
    }
}
impl Access for Hardware {
    fn pci_command(&mut self) -> Result<u16, Fault> {
        self.pci.read(4).map(|value| value as u16)
    }
    fn pci_write_command(&mut self, value: u16) -> Result<(), Fault> {
        self.pci
            .0
            .write_u16(FIXTURE, 4, value)
            .map_err(|_| Fault::Pci)
    }
    fn read8(&self, address: u64) -> u8 {
        let (window, offset) = self.mmio(address);
        window.r8(offset)
    }
    fn read16(&self, address: u64) -> u16 {
        let (window, offset) = self.mmio(address);
        window.r16(offset)
    }
    fn read32(&self, address: u64) -> u32 {
        let (window, offset) = self.mmio(address);
        window.r32(offset)
    }
    fn write8(&self, address: u64, value: u8) {
        let (window, offset) = self.mmio(address);
        window.w8(offset, value);
    }
    fn write16(&self, address: u64, value: u16) {
        let (window, offset) = self.mmio(address);
        window.w16(offset, value);
    }
    fn write32(&self, address: u64, value: u32) {
        let (window, offset) = self.mmio(address);
        window.w32(offset, value);
    }
    fn dma_read8(&self, address: u64) -> u8 {
        self.dma.r8(address)
    }
    fn dma_read16(&self, address: u64) -> u16 {
        self.dma.r16(address)
    }
    fn dma_read32(&self, address: u64) -> u32 {
        self.dma.r32(address)
    }
    fn dma_write8(&self, address: u64, value: u8) {
        self.dma.w8(address, value);
    }
    fn dma_write16(&self, address: u64, value: u16) {
        self.dma.w16(address, value);
    }
    fn dma_write32(&self, address: u64, value: u32) {
        self.dma.w32(address, value);
    }
    fn dma_write64(&self, address: u64, value: u64) {
        self.dma.w64(address, value);
    }
    fn barrier(&self, ordering: Barrier) {
        fence(match ordering {
            Barrier::Acquire => Ordering::Acquire,
            Barrier::SeqCst => Ordering::SeqCst,
        });
    }
    fn ticks(&self) -> u64 {
        rdtsc()
    }
    fn used_snapshot(&self, used_page: u64, offsets: [u64; 3]) -> [u16; 3] {
        assert_eq!(used_page, self.pool.used_page());
        assert_eq!(
            offsets,
            ACTIVE.map(|queue| Pool::used_index_offset(queue).expect("fixed active queue"))
        );
        let mut used = [0; 3];
        paging::physical_read(used_page, |page| {
            for (value, offset) in used.iter_mut().zip(offsets) {
                // SAFETY: exact owned used page and fixed aligned u16 offsets were checked.
                // The independent supervisor RO/NX alias lives only in this IF0 callback;
                // Controller brackets this snapshot with SeqCst fences as before.
                *value = unsafe { page.add(offset as usize).cast::<u16>().read_volatile() };
            }
        });
        used
    }
    fn trace(&self, bytes: &[u8]) {
        serial::write(bytes);
    }
    fn trace_decimal(&self, value: u64) {
        serial::decimal(value);
    }
    fn trace_hex(&self, label: &[u8], value: u64) {
        serial::hex(label, value);
    }
}

struct Device {
    controller: Controller<Hardware>,
    #[cfg(feature = "native-virtio-snd-probe")]
    pool: Pool,
    #[cfg(feature = "native-virtio-snd-probe")]
    dma: Dma,
    clock: Clock,
}

impl Device {
    fn attach(
        mut pci: Pci,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut paging::Paging,
        pool: Pool,
        clock: Clock,
    ) -> Result<Self, Fault> {
        // Decoding, DMA and INTx off before anything is sized or mapped.
        pci.set_command(INT_DISABLE)?;
        pci.mask_interrupts()?;
        let bars = pci.size_bars()?;
        let mut config = [0u8; 256];
        for offset in (0..256usize).step_by(4) {
            config[offset..offset + 4].copy_from_slice(&pci.read(offset as u8)?.to_le_bytes());
        }
        let regions = parse_capabilities_for(&config, &bars, VIRTIO_SND_PCI_DEVICE_ID)
            .map_err(|_| Fault::Profile)?;
        let index = regions.common.bar;
        let bar = bars[usize::from(index)];
        if [regions.notify, regions.isr, regions.device]
            .iter()
            .any(|region| region.bar != index)
            || !bar.is_memory
            || bar.base < 0x8000_0000
            || bar.size > WINDOW_PAGES * PAGE
            || regions.device.length < queue::CONFIG_BYTES as u32
        {
            return Err(Fault::Profile);
        }
        serial::hex(b"SND:BAR_BASE:", bar.base);
        serial::hex(b"SND:BAR_SIZE:", bar.size);
        // Only the pages of the three regions the driver uses; ISR stays
        // unmapped (polling never reads it).
        let mut mapped = [false; WINDOW_PAGES as usize];
        let mut count = 0;
        for region in [regions.common, regions.notify, regions.device] {
            let first = u64::from(region.offset) & !(PAGE - 1);
            let end = (u64::from(region.offset) + u64::from(region.length)).next_multiple_of(PAGE);
            for page in (first..end).step_by(PAGE as usize) {
                let slot = (page / PAGE) as usize;
                if !mapped[slot] {
                    paging
                        .map_native_device(frames, WINDOW + page, bar.base + page)
                        .map_err(|_| Fault::Mapping)?;
                    mapped[slot] = true;
                    count += 1;
                }
            }
        }
        decimal(b"SND:MMIO_PAGES:", count, b"\n");
        pci.set_command(MEMORY | INT_DISABLE)?;
        let window = |region: Region| Window {
            base: WINDOW + u64::from(region.offset),
            length: region.length,
        };
        let windows = [
            window(regions.common),
            window(regions.notify),
            window(regions.device),
        ];
        let mapped = |window: Window| MappedRegion {
            base: window.base,
            length: window.length,
        };
        let dma = Dma {
            pages: pool.pages(),
        };
        let controller = Controller::new(
            Hardware {
                pci,
                windows,
                pool,
                dma,
            },
            MappedRegions {
                common: mapped(windows[0]),
                notify: mapped(windows[1]),
                device: mapped(windows[2]),
                notify_multiplier: regions.notify_multiplier,
            },
            pool,
            clock.per_ms,
        )?;
        Ok(Self {
            controller,
            #[cfg(feature = "native-virtio-snd-probe")]
            pool,
            #[cfg(feature = "native-virtio-snd-probe")]
            dma,
            clock,
        })
    }

    /// One period of `pattern` into `slot`, published on the TX queue.
    #[cfg(feature = "native-virtio-snd-probe")]
    fn publish_tx(
        &mut self,
        stream: &pcm::Stream,
        slot: u16,
        pattern: Pattern,
        period: u32,
    ) -> Result<(), Fault> {
        let first = period * FIXTURE_PERIOD_FRAMES;
        self.controller
            .publish_tx(stream, slot, FIXTURE_PERIOD_BYTES as usize, |offset| {
                u32::from_le_bytes(pattern.frame(first + offset as u32 / 4))
            })
    }

    /// Pre-queues while Prepared, STARTs, then refills each completed slot
    /// until `submit` periods are published; returns after `until` completions.
    #[cfg(feature = "native-virtio-snd-probe")]
    fn play(
        &mut self,
        stream: &mut pcm::Stream,
        pattern: Pattern,
        submit: u32,
        until: u32,
    ) -> Result<(), Fault> {
        let mut free: u8 = (1 << TX_SLOTS) - 1;
        let mut submitted = 0;
        let mut completed = 0;
        while submitted < submit && free != 0 {
            let slot = free.trailing_zeros() as u16;
            free &= !(1 << slot);
            self.publish_tx(stream, slot, pattern, submitted)?;
            submitted += 1;
        }
        self.controller.start_stream(stream)?;
        serial::write(b"SND:START:OK\n");
        let mut deadline = after(self.clock, TX_PROGRESS_MS);
        while completed < until {
            self.controller.check_device()?;
            self.controller.poll_events(Some(stream))?;
            while completed < until {
                let Some(slot) = self.controller.poll_tx(stream)? else {
                    break;
                };
                completed += 1;
                free |= 1 << slot;
                deadline = after(self.clock, TX_PROGRESS_MS);
            }
            while completed < until && submitted < submit && free != 0 {
                let slot = free.trailing_zeros() as u16;
                free &= !(1 << slot);
                self.publish_tx(stream, slot, pattern, submitted)?;
                submitted += 1;
            }
            if completed < until && past(deadline) {
                return Err(Fault::Timeout(b"TX_TIMEOUT"));
            }
            spin_loop();
        }
        let frames = |periods: u32| u64::from(periods) * u64::from(FIXTURE_PERIOD_FRAMES);
        decimal(b"SND:SUBMITTED_FRAMES:", frames(submitted), b"\n");
        decimal(b"SND:FRAMES:", frames(completed), b"\n");
        decimal(b"SND:TX_COMPLETIONS:", completed.into(), b"\n");
        Ok(())
    }

    /// Bounded idle window: nothing outstanding, nothing may complete.
    #[cfg(feature = "native-virtio-snd-probe")]
    fn idle(&mut self, stream: &mut pcm::Stream) -> Result<(), Fault> {
        if self.controller.rings()[TX].outstanding() != 0
            || self.controller.rings()[CONTROL].outstanding() != 0
        {
            return Err(Fault::State);
        }
        let end = after(self.clock, DRAIN_MS);
        while !past(end) {
            self.controller.check_device()?;
            self.controller.poll_events(Some(stream))?;
            spin_loop();
        }
        Ok(())
    }

    /// Drain, STOP, quiet window, RELEASE, and the refused second RELEASE.
    #[cfg(feature = "native-virtio-snd-probe")]
    fn finish(&mut self, stream: &mut pcm::Stream) -> Result<(), Fault> {
        // A TX completion only means QEMU accepted the samples; its WAV
        // backend writes them on the virtual-clock audio timer, and QEMU 8.2
        // drops what is still buffered once STOP disables the voice (first
        // exploratory run: the last period was missing). So the stream first
        // stays RUNNING without TX for a bounded drain, then STOP, then a
        // bounded window in which the device must stay quiet.
        self.idle(stream)?;
        decimal(b"SND:DRAIN:", DRAIN_MS, b"MS:RUNNING\n");
        self.controller.stop_stream(stream)?;
        serial::write(b"SND:STOP:OK\n");
        self.idle(stream)?;
        decimal(b"SND:IDLE:", DRAIN_MS, b"MS:STOPPED\n");
        self.controller.release_stream(stream)?;
        serial::write(b"SND:RELEASE:OK\n");
        // F19: refused by the driver state machine before encoding; nothing is
        // sent. The refusal is the driver's own contract: QEMU 8.2.2 never
        // clears a released stream (its virtio_error path covers only unknown
        // stream ids), so the device itself would not catch the duplicate.
        let published = self.controller.rings()[CONTROL].available_index();
        match stream.release() {
            Err(pcm::Error::DoubleRelease) => {}
            _ => return Err(Fault::State),
        }
        let in_memory = self.dma.r16(self.pool.available(ACTIVE[CONTROL])? + 2);
        let status = self.controller.status();
        if self.controller.rings()[CONTROL].available_index() != published
            || in_memory != published
            || status & STATUS_NEEDS_RESET != 0
            || status != STATUS_LIVE
        {
            return Err(Fault::Status(status));
        }
        serial::write(b"SND:RELEASE_TWICE:REFUSED:NOT_SENT\n");
        hex_byte(b"SND:DEVICE_STATUS:0x", status);
        decimal(
            b"SND:EVENTS:INVALID=",
            self.controller.invalid_events().into(),
            b"\n",
        );
        Ok(())
    }

    /// Every pool page is still Kernel-owned and mapped identity RW/NX.
    #[cfg(feature = "native-virtio-snd-probe")]
    fn check_pages(
        &self,
        frames: &Frames<FRAME_COUNT>,
        paging: &paging::Paging,
    ) -> Result<(), Fault> {
        for page in self.pool.pages() {
            if frames.owner(page) != Ok(Owner::Kernel)
                || paging.leaf(page) & LEAF_MASK != page | 1 | 2 | (1 << 63)
            {
                return Err(Fault::Mapping);
            }
        }
        serial::write(b"SND:PAGES:RETAINED\n");
        Ok(())
    }

    fn abort(&mut self, fault: Fault) -> ! {
        serial::write(b"SND:FAULT:");
        serial::write(fault.code());
        serial::write(b"\n");
        if let Fault::Status(status) = fault {
            hex_byte(b"SND:FAULT:DEVICE_STATUS:0x", status);
        }
        if !matches!(self.controller.life().phase(), Phase::Quarantined) {
            let _ = self.controller.fence(FENCE_MS, b"");
        }
        serial::fail(b"SND")
    }
}

#[cfg(feature = "native-virtio-snd-probe")]
fn normal(
    device: &mut Device,
    frames: &Frames<FRAME_COUNT>,
    paging: &paging::Paging,
) -> Result<(), Fault> {
    let mut stream = device.controller.open_stream()?;
    device.controller.configure(&mut stream)?;
    device.play(
        &mut stream,
        Pattern::A,
        FIXTURE_TOTAL_PERIODS,
        FIXTURE_TOTAL_PERIODS,
    )?;
    device.finish(&mut stream)?;
    device.controller.fence(FENCE_MS, b"SND:QUIESCE:ACK\n")?;
    device.check_pages(frames, paging)
}

/// Pattern A is interrupted by a fence with no TX outstanding: QEMU 8.2.2's
/// `virtio_snd_reset` drains only the control queue, so already popped TX
/// elements are played and completed into the re-initialised rings
/// (`TRANSPORT.md` §10; an exploratory in-flight run failed closed on exactly
/// that). Then epoch 1 and a complete re-initialisation play pattern B in full.
#[cfg(feature = "native-virtio-snd-probe")]
fn fence_reinit(
    device: &mut Device,
    frames: &Frames<FRAME_COUNT>,
    paging: &paging::Paging,
) -> Result<(), Fault> {
    let mut stream = device.controller.open_stream()?;
    device.controller.configure(&mut stream)?;
    device.play(&mut stream, Pattern::A, FENCE_AFTER, FENCE_AFTER)?;
    let epoch = device.controller.fence(FENCE_MS, b"SND:FENCE:ACK\n")?;
    decimal(b"SND:EPOCH:", epoch, b"\n");
    if !device.controller.initialize()? {
        return Err(Fault::Profile);
    }
    let mut stream = device.controller.open_stream()?;
    device.controller.configure(&mut stream)?;
    device.play(
        &mut stream,
        Pattern::B,
        FIXTURE_TOTAL_PERIODS,
        FIXTURE_TOTAL_PERIODS,
    )?;
    device.finish(&mut stream)?;
    device.controller.fence(FENCE_MS, b"SND:QUIESCE:ACK\n")?;
    device.check_pages(frames, paging)
}

/// A fence with a zero deadline during playback must quarantine: no
/// acknowledgement, no publication or MMIO afterwards, and the pool stays
/// pinned and mapped. At least one TX period must still be driver-outstanding
/// (published, not reclaimed) when it starts, so pool slots the device may
/// still read are what the quarantine retains; that is checked, not assumed.
/// It does not prove device-side DMA was in flight: QEMU 8.2.2 does not drain
/// its TX queue on the status-0 write.
#[cfg(feature = "native-virtio-snd-probe")]
fn quarantine(
    device: &mut Device,
    frames: &Frames<FRAME_COUNT>,
    paging: &paging::Paging,
) -> Result<(), Fault> {
    let mut stream = device.controller.open_stream()?;
    device.controller.configure(&mut stream)?;
    device.play(&mut stream, Pattern::A, FIXTURE_TOTAL_PERIODS, FENCE_AFTER)?;
    if device.controller.rings()[TX].outstanding() == 0 {
        return Err(Fault::State);
    }
    match device.controller.fence(0, b"SND:FENCE:ACK\n") {
        Err(Fault::Quarantined) if device.controller.life().phase() == Phase::Quarantined => {}
        _ => return Err(Fault::State),
    }
    serial::write(b"SND:QUARANTINED\n");
    let mut published = [0u16; 3];
    for (index, value) in published.iter_mut().enumerate() {
        *value = device.controller.rings()[index].available_index();
    }
    let refused_tx = matches!(
        device.publish_tx(&stream, 0, Pattern::A, 0),
        Err(Fault::State)
    );
    // A valid same-stream STOP reaches the controller's lifecycle refusal before I/O.
    let refused_control = matches!(
        device.controller.stop_stream(&mut stream),
        Err(Fault::State)
    );
    let mut unchanged = true;
    for (index, value) in published.iter().enumerate() {
        let available = device.pool.available(ACTIVE[index])?;
        unchanged &= device.controller.rings()[index].available_index() == *value
            && device.dma.r16(available + 2) == *value;
    }
    if !(refused_tx && refused_control && unchanged) {
        return Err(Fault::State);
    }
    serial::write(b"SND:PUBLISH:REFUSED\n");
    device.check_pages(frames, paging)
}

pub fn run(frames: &mut Frames<FRAME_COUNT>, paging: &mut paging::Paging, pool: Pool) {
    serial::write(b"SND:BEGIN\n");
    let clock = Clock::calibrate().unwrap_or_else(|| serial::fail(b"SND_PIT"));
    decimal(b"SND:TSC_PER_MS:", clock.per_ms, b"\n");
    // SAFETY: CPL0, one CPU with IF=0. The profile guards in main.rs and
    // m3.rs exclude concurrent PCI users. No userspace process has started.
    let mut pci = Pci(unsafe { Mechanism1::new() });
    match locate(&mut pci) {
        Located::Absent => {
            serial::write(b"SND:ABSENT\n");
            return;
        }
        Located::Elsewhere => {
            serial::write(b"SND:ABSENT:PROFILE\n");
            return;
        }
        Located::Fixture => serial::write(b"SND:DEVICE:1af4:1059:00:08.0\n"),
    }
    let mut device = Device::attach(pci, frames, paging, pool, clock).unwrap_or_else(|fault| {
        serial::write(b"SND:FAULT:");
        serial::write(fault.code());
        serial::write(b"\n");
        serial::fail(b"SND")
    });
    match device.controller.initialize() {
        Ok(true) => {}
        Ok(false) => return,
        Err(fault) => device.abort(fault),
    }
    #[cfg(feature = "test-h03-audio-pcm")]
    retain_pcm(device);
    #[cfg(feature = "native-virtio-snd-probe")]
    {
        let result = if cfg!(feature = "test-snd-quarantine") {
            quarantine(&mut device, frames, paging)
        } else if cfg!(feature = "test-snd-fence-reinit") {
            fence_reinit(&mut device, frames, paging)
        } else {
            normal(&mut device, frames, paging)
        };
        match result {
            Ok(()) => serial::write(b"SND:PASS\n"),
            Err(fault) => device.abort(fault),
        }
    }
}

/// Row 6 (`test-h03-audio-pcm`): the device and its Prepared output stream,
/// handed to the M3 `0xC1` arm. Empty without the fixture.
#[cfg(feature = "test-h03-audio-pcm")]
struct Pcm {
    device: Device,
    stream: pcm::Stream,
    free: u8,
    reclaim_pending: bool,
    deadline: Option<u64>,
}

#[cfg(feature = "test-h03-audio-pcm")]
static mut PCM: Option<Pcm> = None;

/// Retain the output stream for the broker instead of playing the T3a pattern.
#[cfg(feature = "test-h03-audio-pcm")]
fn retain_pcm(mut device: Device) {
    let mut stream = match device.controller.open_stream() {
        Ok(stream) => stream,
        Err(fault) => device.abort(fault),
    };
    if let Err(fault) = device.controller.configure(&mut stream) {
        device.abort(fault);
    }
    // SAFETY: single CPU, IF=0, before `m3::start`: no other access exists.
    unsafe {
        core::ptr::addr_of_mut!(PCM).write(Some(Pcm {
            device,
            stream,
            free: (1 << TX_SLOTS) - 1,
            reclaim_pending: false,
            deadline: None,
        }))
    };
    serial::write(b"SND:PCM:READY\n");
}

#[cfg(feature = "test-h03-audio-pcm")]
fn pcm_state() -> Option<&'static mut Pcm> {
    // SAFETY: one CPU, IF=0 (B1-c); callers hold the reference only for the
    // duration of one non-reentrant kernel operation, never over a switch.
    unsafe { (*core::ptr::addr_of_mut!(PCM)).as_mut() }
}

/// The fixture remains attached after fencing, even though it cannot publish.
#[cfg(feature = "test-h03-audio-pcm")]
pub fn attached() -> bool {
    pcm_state().is_some()
}

#[cfg(feature = "test-h03-audio-pcm")]
fn live_pcm() -> Option<&'static mut Pcm> {
    pcm_state().filter(|pcm| pcm.device.controller.life().may_publish())
}

/// Row 6 timer-tick drain: the same bounded reclaim as `0xC1` (at most
/// `TX_SLOTS` completions and `EVENTS_PER_POLL` events), so slots and events
/// do not wait for the next submit. Runs from the M3 tick with IF=0, never
/// inside a syscall; a fault aborts the profile like `submit`.
#[cfg(feature = "test-h03-audio-pcm")]
pub fn drain() {
    if let Some(pcm) = live_pcm() {
        if let Err(fault) = pcm.reclaim() {
            pcm.device.abort(fault);
        }
    }
}

/// Keep the TEST script running until its one TX completes and QEMU's audio
/// timer has had the same running drain as T3a. Polling never waits in 0xC1.
#[cfg(feature = "test-h03-audio-pcm")]
pub fn take_drain() -> bool {
    let Some(pcm) = live_pcm() else {
        return false;
    };
    if !pcm.deadline.is_some_and(past) {
        return false;
    }
    let tx = &pcm.device.controller.rings()[TX];
    if tx.outstanding() != 0 {
        pcm.device.abort(Fault::Timeout(b"TX_TIMEOUT"));
    }
    if tx.available_index() != 1
        || tx.used_index() != 1
        || pcm.device.controller.rings()[CONTROL].outstanding() != 0
        || pcm.stream.state() != pcm::State::Running
    {
        pcm.device.abort(Fault::State);
    }
    pcm.deadline = None;
    decimal(b"SND:TX_COMPLETIONS:", tx.used_index().into(), b"\n");
    decimal(b"SND:DRAIN:", DRAIN_MS, b"MS:RUNNING\n");
    true
}

#[cfg(feature = "test-h03-audio-pcm")]
pub enum Submit {
    Queued,
    Again,
    Invalid,
}

/// The broker supplies its own mapped window page. Check the range here,
/// before reclaiming a slot or accessing the page through the scratch map.
#[cfg(feature = "test-h03-audio-pcm")]
pub fn submit(pa: u64, offset: u64, len: u64) -> Submit {
    let Some(pcm) = live_pcm() else {
        return Submit::Invalid;
    };
    let Some(params) = pcm.stream.params() else {
        return Submit::Invalid;
    };
    if pcm::submit_window(offset, len, params.period_bytes()).is_err() {
        return Submit::Invalid;
    }
    match pcm.submit(pa, offset, len) {
        Ok(true) => Submit::Queued,
        Ok(false) => Submit::Again,
        Err(fault) => pcm.device.abort(fault),
    }
}

#[cfg(feature = "test-h03-audio-pcm")]
impl Pcm {
    /// Bounded: at most `TX_SLOTS` TX completions and `EVENTS_PER_POLL`
    /// events per call.
    fn reclaim(&mut self) -> Result<(), Fault> {
        self.device.controller.check_device()?;
        self.device.controller.poll_events(Some(&mut self.stream))?;
        for _ in 0..TX_SLOTS {
            let Some(slot) = self.device.controller.poll_tx(&mut self.stream)? else {
                break;
            };
            self.free |= 1 << slot;
            // A successful TX status acknowledges consumption, not WAV output.
            self.deadline = Some(after(self.device.clock, DRAIN_MS));
        }
        Ok(())
    }

    /// Reclaim, then a free slot or `Ok(false)` (`Again`); one read of each
    /// user word through a supervisor RO/NX alias of `pa` (no TOCTOU: nothing
    /// reads user memory afterwards), publish, and START after the first period.
    fn submit(&mut self, pa: u64, offset: u64, len: u64) -> Result<bool, Fault> {
        self.reclaim()?;
        if self.free == 0 {
            return Ok(false);
        }
        if !self.device.controller.life().may_publish() {
            return Err(Fault::State);
        }
        let slot = self.free.trailing_zeros() as u16;
        let length = len as usize;
        paging::physical_read(pa, |page| {
            self.device
                .controller
                .publish_tx(&self.stream, slot, length, |at| {
                    // SAFETY: submit_window checked 4-byte alignment and offset+len <= PAGE.
                    // The caller supplies its mapped broker page; the supervisor RO/NX alias
                    // lives only for this synchronous IF0 operation, with one read per word.
                    unsafe { page.add(offset as usize + at).cast::<u32>().read_volatile() }
                })
        })?;
        self.free &= !(1 << slot);
        if self.stream.state() == pcm::State::Prepared {
            self.device.controller.start_stream(&mut self.stream)?;
            serial::write(b"SND:START:OK\n");
        }
        self.deadline = Some(after(self.device.clock, TX_PROGRESS_MS));
        Ok(true)
    }
}

/// B2: fence before broker cleanup. The lifecycle blocks further publication
/// as soon as fencing starts. A failed fence leaves every slot pinned.
#[cfg(feature = "test-h03-audio-pcm")]
pub fn exit_fence() {
    let Some(pcm) = live_pcm() else {
        return;
    };
    pcm.reclaim_pending = pcm
        .device
        .controller
        .fence(FENCE_MS, b"SND:EXIT:FENCE:ACK\n")
        .is_ok();
    if !pcm.reclaim_pending {
        serial::write(b"SND:EXIT:QUARANTINED\n");
    }
}

/// B2: release slots once, after AUDIO revocation and an acknowledged fence.
/// The transport pool itself stays pinned until VM exit.
#[cfg(feature = "test-h03-audio-pcm")]
pub fn exit_reclaim() {
    if let Some(pcm) = pcm_state().filter(|pcm| pcm.reclaim_pending) {
        pcm.free = (1 << TX_SLOTS) - 1;
        pcm.reclaim_pending = false;
        serial::write(b"SND:EXIT:RECLAIM\n");
    }
}

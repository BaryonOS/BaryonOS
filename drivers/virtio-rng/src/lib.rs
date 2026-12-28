#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
//! Exact QEMU 00:06.0 modern virtio-rng transport (B01, ADR-043). One queue,
//! one outstanding request, one device-writable bounce page. No user address
//! enters here; the kernel keeps the three DMA pages pinned until reboot. A
//! protocol-conforming QEMU is trusted; this is not a malicious-device IOMMU.
//! The driver hands raw device bytes to the kernel broker and never mixes,
//! caches or reuses them.
//! The default transport uses x86 PCI ports. An opt-in bare AArch64 fixture
//! owns one fixed ECAM function and three exact pinned pages. Other targets
//! can validate pool layouts, features, completions and saved BAR values.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use core::arch::asm;
#[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
mod guest;
#[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
use guest::{cfg_read, cfg_write, command};
#[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
pub use guest::{discover, rediscover};
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
/// Discover the fixed x86 endpoint with bus mastering disabled.
pub fn discover() -> Result<Discovery, Error> {
    probe()
}
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
/// Revalidate the fixed endpoint after reset, without sizing BARs again.
pub fn rediscover(saved: &Discovery) -> Result<BarState, Error> {
    revalidate(saved)
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
use core::{
    ptr,
    sync::atomic::{fence, Ordering},
};
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
use virtio_core::{parse_capabilities_for, DEVICE_ID_ENTROPY, WRITE};
pub use virtio_core::{Bar, Error, Regions};
use virtio_core::{ACCESS_PLATFORM, VERSION_1};

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
const BDF: u32 = 6 << 11;
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    test,
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
const RAM_END: u64 = if cfg!(all(
    feature = "arm64-guest",
    target_arch = "aarch64",
    target_os = "none"
)) {
    0x4800_0000
} else {
    256 * 1024 * 1024
};
pub const QUEUE_SIZE: u16 = 8;
/// Largest request: one IPC payload worth of bytes.
pub const MAX_REQUEST: u32 = 256;

#[derive(Clone, Copy)]
pub struct Discovery {
    pub config: [u8; 256],
    pub bars: [Bar; 6],
    pub regions: Regions,
}

/// Three exclusive, identity-mapped kernel RAM pages: descriptor table plus
/// available ring (page 0), used ring (page 1) and the bounce buffer (page 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RngPool {
    pub rings: u64,
    pub used: u64,
    pub bounce: u64,
}
impl RngPool {
    pub fn validate(self, ram_end: u64) -> Result<(), Error> {
        let pages = [self.rings, self.used, self.bounce];
        for (i, page) in pages.iter().enumerate() {
            if *page == 0
                || page % 4096 != 0
                || page.checked_add(4096).ok_or(Error::Range)? > ram_end
                || pages[..i].contains(page)
            {
                return Err(Error::Range);
            }
        }
        Ok(())
    }
    /// Available ring lives after the 8 × 16-byte descriptors on the same page.
    pub const fn available(self) -> u64 {
        self.rings + 256
    }
}

/// The only features this driver accepts: VERSION_1 without ACCESS_PLATFORM.
pub fn negotiate_rng_features(offered: u64) -> Result<u64, Error> {
    if offered & VERSION_1 == 0 || offered & ACCESS_PLATFORM != 0 {
        return Err(Error::Unsupported);
    }
    Ok(VERSION_1)
}

/// Validate a used-ring element for the single outstanding request.
pub fn validate_used(
    requested: u32,
    old_idx: u16,
    new_idx: u16,
    used_id: u32,
    used_len: u32,
) -> Result<u32, Error> {
    let delta = new_idx.wrapping_sub(old_idx);
    if delta == 0 {
        return Err(Error::Pending);
    }
    if delta != 1 || used_id != 0 || used_len > requested {
        return Err(Error::Protocol);
    }
    if used_len == 0 {
        return Err(Error::Io);
    }
    Ok(used_len)
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn cfg_read(offset: u16) -> u32 {
    let value: u32;
    // SAFETY: CPL0 single-CPU initialization/transport, exact fixed PCI BDF.
    unsafe {
        asm!("out dx,eax",in("dx") 0xcf8u16,in("eax") 0x80000000|BDF|u32::from(offset&0xfc),options(nomem,nostack));
        asm!("in eax,dx",in("dx") 0xcfcu16,out("eax") value,options(nomem,nostack));
    }
    value
}
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn cfg_write(offset: u16, value: u32) {
    // SAFETY: Same fixed-device exclusive config-I/O contract as cfg_read.
    unsafe {
        asm!("out dx,eax",in("dx") 0xcf8u16,in("eax") 0x80000000|BDF|u32::from(offset&0xfc),options(nomem,nostack));
        asm!("out dx,eax",in("dx") 0xcfcu16,in("eax") value,options(nomem,nostack));
    }
}
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn command(value: u16) {
    // SAFETY: CPL0, fixed BDF command register only; 16-bit write keeps W1C status bits.
    unsafe {
        asm!("out dx,eax",in("dx") 0xcf8u16,in("eax") 0x80000000|BDF|4,options(nomem,nostack));
        asm!("out dx,ax",in("dx") 0xcfcu16,in("ax") value,options(nomem,nostack));
    }
}

#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
fn probe() -> Result<Discovery, Error> {
    if cfg_read(0) != (u32::from(DEVICE_ID_ENTROPY) << 16) | 0x1af4 {
        return Err(Error::Offline);
    }
    let original = cfg_read(4) as u16;
    command((original & !7) | (1 << 10));
    let mut bars = [Bar::NONE; 6];
    let mut i = 0;
    while i < 6 {
        let offset = 0x10 + i as u16 * 4;
        let low = cfg_read(offset);
        if low & 1 != 0 {
            i += 1;
            continue;
        }
        let wide = low & 6 == 4;
        if low & 6 != 0 && !wide || wide && i == 5 {
            return Err(Error::Unsupported);
        }
        let high = if wide { cfg_read(offset + 4) } else { 0 };
        cfg_write(offset, u32::MAX);
        if wide {
            cfg_write(offset + 4, u32::MAX);
        }
        let mask_low = cfg_read(offset);
        let mask_high = if wide { cfg_read(offset + 4) } else { u32::MAX };
        cfg_write(offset, low);
        if wide {
            cfg_write(offset + 4, high);
        }
        let base = u64::from(low & !15) | (u64::from(high) << 32);
        let mask = u64::from(mask_low & !15) | (u64::from(mask_high) << 32);
        let size = (!mask).wrapping_add(1);
        if base != 0 && size != 0 {
            if !size.is_power_of_two() || size > 65536 || base % 4096 != 0 {
                return Err(Error::Range);
            }
            bars[i] = Bar {
                base,
                size,
                is_memory: true,
            };
        }
        i += if wide { 2 } else { 1 };
    }
    command((original & !5) | 2 | (1 << 10));
    let mut config = [0u8; 256];
    for offset in (0..256).step_by(4) {
        config[offset..offset + 4].copy_from_slice(&cfg_read(offset as u16).to_le_bytes());
    }
    let regions = parse_capabilities_for(&config, &bars, DEVICE_ID_ENTROPY)?;
    quiesce_interrupts(&config)?;
    Ok(Discovery {
        config,
        bars,
        regions,
    })
}

/// Disable MSI and MSI-X (function-masked) along the bounded capability list.
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
fn quiesce_interrupts(config: &[u8; 256]) -> Result<(), Error> {
    let mut at = config[0x34] as usize;
    let mut count = 0;
    while at != 0 && count < 48 {
        if !(0x40..=0xfc).contains(&at) || !at.is_multiple_of(4) {
            return Err(Error::Protocol);
        }
        let word = cfg_read(at as u16);
        if config[at] == 5 {
            cfg_write(at as u16, word & !(1 << 16));
        }
        if config[at] == 0x11 {
            cfg_write(at as u16, (word & !(1 << 31)) | (1 << 30));
        }
        at = config[at + 1] as usize;
        count += 1;
    }
    if at != 0 {
        return Err(Error::Protocol);
    }
    Ok(())
}

/// How the six BAR dwords of the fixed function compare with discovery after
/// an S3 wake (H05-T5b). No BAR is ever sized again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarState {
    /// Every BAR dword still equals the discovered value.
    Kept,
    /// Every BAR lost its address (only read-only type bits remain); the
    /// discovered values were written back and read back equal.
    Restored,
}

/// Classify the current BAR dwords against the discovered ones. Accepted are
/// exactly two states: all unchanged, or all addresses cleared with the
/// read-only type bits intact. Anything else (a mixture, a different non-zero
/// base, changed type bits) is refused: the device then stays offline.
pub fn classify_bars(saved: [u32; 6], now: [u32; 6]) -> Result<BarState, Error> {
    if now == saved {
        return Ok(BarState::Kept);
    }
    let mut i = 0;
    while i < 6 {
        let low = saved[i];
        let (type_bits, wide) = if low & 1 != 0 {
            (3, false)
        } else {
            (15, low & 6 == 4)
        };
        if now[i] != low & type_bits {
            return Err(Error::Range);
        }
        if wide {
            if i == 5 || now[i + 1] != 0 {
                return Err(Error::Range);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    Ok(BarState::Restored)
}

#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
fn saved_dword(config: &[u8; 256], offset: usize) -> u32 {
    u32::from_le_bytes([
        config[offset],
        config[offset + 1],
        config[offset + 2],
        config[offset + 3],
    ])
}

/// Re-validate the fixed function after an S3 wake without sizing any BAR:
/// identity, then the six BAR dwords (restored only from the all-cleared
/// state and read back), memory decode without bus mastering, the capability
/// regions (must equal `saved` exactly) and the interrupt quiesce of
/// `discover`. DMA stays impossible until `Device::initialize`.
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
fn revalidate(saved: &Discovery) -> Result<BarState, Error> {
    let id = (u32::from(DEVICE_ID_ENTROPY) << 16) | 0x1af4;
    if cfg_read(0) != id || saved_dword(&saved.config, 0) != id {
        return Err(Error::Offline);
    }
    // Decode and bus mastering off while the BARs may change.
    command((cfg_read(4) as u16 & !7) | (1 << 10));
    let mut old = [0u32; 6];
    let mut now = [0u32; 6];
    for i in 0..6 {
        old[i] = saved_dword(&saved.config, 0x10 + i * 4);
        now[i] = cfg_read(0x10 + i as u16 * 4);
    }
    let state = classify_bars(old, now)?;
    if state == BarState::Restored {
        for (i, value) in old.iter().enumerate() {
            cfg_write(0x10 + i as u16 * 4, *value);
        }
        for (i, value) in old.iter().enumerate() {
            if cfg_read(0x10 + i as u16 * 4) != *value {
                return Err(Error::Range);
            }
        }
    }
    // The discovery state: memory decode, INTx disabled, no bus mastering.
    command((cfg_read(4) as u16 & !7) | 2 | (1 << 10));
    if cfg_read(4) & 7 != 2 {
        return Err(Error::Protocol);
    }
    let mut config = [0u8; 256];
    for offset in (0..256).step_by(4) {
        config[offset..offset + 4].copy_from_slice(&cfg_read(offset as u16).to_le_bytes());
    }
    if parse_capabilities_for(&config, &saved.bars, DEVICE_ID_ENTROPY)? != saved.regions {
        return Err(Error::Protocol);
    }
    quiesce_interrupts(&config)?;
    Ok(state)
}

#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
pub struct Device {
    common: u64,
    notify: u64,
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    pub pool: RngPool,
    #[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
    pool: RngPool,
    available: u16,
    used: u16,
    pending: Option<u32>,
    ready: bool,
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
impl Device {
    /// # Safety
    /// `mapped` must hold the permanent supervisor-only UC mappings of the BAR
    /// regions validated in `info`, and every page of `pool` must be an
    /// exclusive pinned normal-RAM page owned by this device until reboot.
    /// In the ARM fixture, the caller also retains exclusive identity-mapped
    /// access to the verified ECAM page of 00:06.0 for that lifetime.
    pub unsafe fn initialize(
        info: Discovery,
        mapped: [u64; 6],
        pool: RngPool,
    ) -> Result<Self, Error> {
        pool.validate(RAM_END)?;
        #[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
        if [pool.rings, pool.used, pool.bounce] != [0x4200_0000, 0x4200_1000, 0x4200_2000] {
            return Err(Error::Range);
        }
        let address = |region: virtio_core::Region| -> Result<u64, Error> {
            let base = mapped[region.bar as usize];
            if base == 0 {
                return Err(Error::Range);
            }
            base.checked_add(u64::from(region.offset))
                .ok_or(Error::Range)
        };
        let common = address(info.regions.common)?;
        if common % 8 != 0 {
            return Err(Error::Range);
        }
        let mut result = Self {
            common,
            notify: 0,
            pool,
            available: 0,
            used: 0,
            pending: None,
            ready: false,
        };
        // SAFETY: All addresses come from validated supervisor UC BAR mappings
        // and the caller's pinned pool pages.
        unsafe {
            write8(common + 20, 0);
            if read8(common + 20) != 0 {
                return Err(Error::Timeout);
            }
            write8(common + 20, 1);
            write8(common + 20, 3);
            write32(common, 0);
            let low = read32(common + 4);
            write32(common, 1);
            let high = read32(common + 4);
            let features = negotiate_rng_features(u64::from(low) | (u64::from(high) << 32))?;
            write32(common + 8, 0);
            write32(common + 12, features as u32);
            write32(common + 8, 1);
            write32(common + 12, (features >> 32) as u32);
            write8(common + 20, 11);
            if read8(common + 20) & 8 == 0 {
                return Err(Error::Unsupported);
            }
            if read16(common + 18) == 0 {
                return Err(Error::Protocol);
            }
            write16(common + 22, 0);
            if read16(common + 24) < QUEUE_SIZE {
                return Err(Error::Unsupported);
            }
            write16(common + 24, QUEUE_SIZE);
            write16(common + 16, 0xffff);
            write16(common + 26, 0xffff);
            for page in [pool.rings, pool.used, pool.bounce] {
                ptr::write_bytes(page as *mut u8, 0, 4096);
            }
            // avail.flags = 1 (no interrupt); the driver polls.
            write16(pool.available(), 1);
            write64(common + 32, pool.rings);
            write64(common + 40, pool.available());
            write64(common + 48, pool.used);
            let queue_offset = read16(common + 30);
            let relative = info.regions.notify_address(&info.bars, queue_offset)?
                - info.bars[info.regions.notify.bar as usize].base;
            result.notify = mapped[info.regions.notify.bar as usize]
                .checked_add(relative)
                .ok_or(Error::Range)?;
            if !result.notify.is_multiple_of(2) {
                return Err(Error::Range);
            }
            write16(common + 28, 1);
            if read16(common + 28) != 1 {
                return Err(Error::Protocol);
            }
            fence(Ordering::SeqCst);
            command((cfg_read(4) as u16) | 6 | (1 << 10));
            write8(common + 20, 15);
            if read8(common + 20) != 15 {
                write8(common + 20, 0);
                command((cfg_read(4) as u16 & !4) | (1 << 10));
                return Err(Error::Protocol);
            }
        }
        result.ready = true;
        Ok(result)
    }
    #[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
    pub fn pool(&self) -> RngPool {
        self.pool
    }

    /// Publish one device-writable request of `length` bytes (1..=256).
    pub fn request(&mut self, length: u32) -> Result<(), Error> {
        if !self.ready {
            return Err(Error::Offline);
        }
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if length == 0 || length > MAX_REQUEST {
            return Err(Error::Range);
        }
        let descriptor = virtio_core::Descriptor {
            address: self.pool.bounce,
            length,
            flags: WRITE,
            next: 0,
        };
        // SAFETY: Exclusive pinned pages; no outstanding request; the chain is
        // published once and never altered until the used element is consumed.
        unsafe {
            ptr::write_bytes(self.pool.bounce as *mut u8, 0, 4096);
            for (j, byte) in descriptor.encode().into_iter().enumerate() {
                write8(self.pool.rings + j as u64, byte);
            }
            write16(
                self.pool.available() + 4 + u64::from(self.available % QUEUE_SIZE) * 2,
                0,
            );
            fence(Ordering::SeqCst);
            self.available = self.available.wrapping_add(1);
            write16(self.pool.available() + 2, self.available);
            fence(Ordering::SeqCst);
            self.pending = Some(length);
            write16(self.notify, 0);
        }
        Ok(())
    }
    /// Completed bytes, if the device has answered. `Err(Io)` for an empty
    /// answer: the device had nothing, which is never silently padded.
    pub fn poll(&mut self, out: &mut [u8; 256]) -> Result<Option<u32>, Error> {
        let Some(requested) = self.pending else {
            return Ok(None);
        };
        // SAFETY: The device writes used/bounce concurrently; read volatile
        // integers and bytes, then acquire ordering. No shared Rust references.
        unsafe {
            let next = read16(self.pool.used + 2);
            if next == self.used {
                return Ok(None);
            }
            fence(Ordering::SeqCst);
            let ring = self.pool.used + 4 + u64::from(self.used % QUEUE_SIZE) * 8;
            let id = read32(ring);
            let length = read32(ring + 4);
            let result = validate_used(requested, self.used, next, id, length);
            self.used = next;
            self.pending = None;
            let length = result?;
            for (i, byte) in out.iter_mut().enumerate().take(length as usize) {
                *byte = read8(self.pool.bounce + i as u64);
            }
            ptr::write_bytes(self.pool.bounce as *mut u8, 0, 4096);
            Ok(Some(length))
        }
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    /// The device status register as the device reports it.
    pub fn status(&self) -> u8 {
        // SAFETY: Own UC common-configuration register from a validated mapping.
        unsafe { read8(self.common + 20) }
    }
    pub fn begin_reset(&mut self) {
        self.ready = false;
        self.pending = None;
        // SAFETY: Fixed owned device; stop DMA authorization and request reset.
        unsafe {
            write8(self.common + 20, 0);
        }
        command((cfg_read(4) as u16 & !4) | (1 << 10));
    }
    pub fn reset_acknowledged(&self) -> bool {
        // SAFETY: Own UC status register; BME read confirms the disable.
        unsafe { read8(self.common + 20) == 0 && cfg_read(4) & 4 == 0 }
    }
}

#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
unsafe fn read8(a: u64) -> u8 {
    unsafe { (a as *const u8).read_volatile() }
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
unsafe fn read16(a: u64) -> u16 {
    unsafe { (a as *const u16).read_volatile() }
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
unsafe fn read32(a: u64) -> u32 {
    unsafe { (a as *const u32).read_volatile() }
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
unsafe fn write8(a: u64, v: u8) {
    unsafe {
        (a as *mut u8).write_volatile(v);
    }
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
unsafe fn write16(a: u64, v: u16) {
    unsafe {
        (a as *mut u16).write_volatile(v);
    }
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
unsafe fn write32(a: u64, v: u32) {
    unsafe {
        (a as *mut u32).write_volatile(v);
    }
}
#[cfg(any(
    target_arch = "x86",
    target_arch = "x86_64",
    all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none")
))]
unsafe fn write64(a: u64, v: u64) {
    unsafe {
        (a as *mut u64).write_volatile(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn features_accept_only_version_1_without_platform_access() {
        assert_eq!(negotiate_rng_features(VERSION_1), Ok(VERSION_1));
        assert_eq!(negotiate_rng_features(VERSION_1 | (1 << 9)), Ok(VERSION_1));
        assert_eq!(negotiate_rng_features(0), Err(Error::Unsupported));
        assert_eq!(
            negotiate_rng_features(VERSION_1 | ACCESS_PLATFORM),
            Err(Error::Unsupported)
        );
    }
    #[test]
    fn used_elements_are_validated_and_empty_answers_are_io_errors() {
        assert_eq!(validate_used(256, 3, 3, 0, 256), Err(Error::Pending));
        assert_eq!(validate_used(256, 3, 4, 0, 256), Ok(256));
        assert_eq!(validate_used(256, 3, 4, 0, 17), Ok(17));
        assert_eq!(validate_used(256, 3, 4, 0, 0), Err(Error::Io));
        assert_eq!(validate_used(256, 3, 4, 0, 257), Err(Error::Protocol));
        assert_eq!(validate_used(256, 3, 4, 1, 256), Err(Error::Protocol));
        assert_eq!(validate_used(256, 3, 5, 0, 256), Err(Error::Protocol));
        assert_eq!(validate_used(16, u16::MAX, 0, 0, 16), Ok(16));
    }
    #[test]
    fn every_request_size_preserves_short_reply_lengths_and_rejects_overruns() {
        for requested in 1..=MAX_REQUEST {
            for old in [0u16, QUEUE_SIZE - 1, u16::MAX] {
                let next = old.wrapping_add(1);
                for length in 0..=MAX_REQUEST + 1 {
                    let expected = if length == 0 {
                        Err(Error::Io)
                    } else if length > requested {
                        Err(Error::Protocol)
                    } else {
                        Ok(length)
                    };
                    assert_eq!(
                        validate_used(requested, old, next, 0, length),
                        expected,
                        "requested={requested} old={old} length={length}"
                    );
                }
                assert_eq!(
                    validate_used(requested, old, next, 0, u32::MAX),
                    Err(Error::Protocol)
                );
                for id in [
                    1,
                    u32::from(QUEUE_SIZE - 1),
                    u32::from(QUEUE_SIZE),
                    u32::MAX,
                ] {
                    for length in [0, 1, requested, requested + 1, u32::MAX] {
                        assert_eq!(
                            validate_used(requested, old, next, id, length),
                            Err(Error::Protocol),
                            "requested={requested} old={old} id={id} length={length}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_wrapping_index_delta_accepts_only_one_completion() {
        for old in [0u16, QUEUE_SIZE - 1, u16::MAX] {
            for delta in 0..=u16::MAX {
                let next = old.wrapping_add(delta);
                let expected = match delta {
                    0 => Err(Error::Pending),
                    1 => Ok(MAX_REQUEST),
                    _ => Err(Error::Protocol),
                };
                assert_eq!(
                    validate_used(MAX_REQUEST, old, next, 0, MAX_REQUEST),
                    expected,
                    "old={old} delta={delta}"
                );
                if delta == 0 {
                    assert_eq!(
                        validate_used(MAX_REQUEST, old, next, u32::MAX, u32::MAX),
                        Err(Error::Pending)
                    );
                }
            }
        }
    }

    /// QEMU 10.2.1 q35, 00:06.0 before and after an S3 wake (H05-T5b probe):
    /// BAR1 32-bit at 0x80001000, BAR4 64-bit prefetchable at 0xc0_0000_8000.
    const DISCOVERED: [u32; 6] = [0, 0x8000_1000, 0, 0, 0x0000_800c, 0xc0];
    const WOKEN: [u32; 6] = [0, 0, 0, 0, 0xc, 0];

    #[test]
    fn bars_are_kept_or_restored_only_from_the_cleared_state() {
        assert_eq!(classify_bars(DISCOVERED, DISCOVERED), Ok(BarState::Kept));
        assert_eq!(classify_bars(DISCOVERED, WOKEN), Ok(BarState::Restored));
        assert_eq!(classify_bars([0; 6], [0; 6]), Ok(BarState::Kept));
        let io = [0xc001, 0, 0, 0, 0, 0];
        assert_eq!(
            classify_bars(io, [1, 0, 0, 0, 0, 0]),
            Ok(BarState::Restored)
        );
        for now in [
            // Mixed: BAR1 kept, BAR4 cleared, and the reverse.
            [0, 0x8000_1000, 0, 0, 0xc, 0],
            [0, 0, 0, 0, 0x0000_800c, 0xc0],
            // A different non-zero base, low or high dword.
            [0, 0x8000_2000, 0, 0, 0x0000_800c, 0xc0],
            [0, 0, 0, 0, 0xc, 0xc1],
            [0, 0, 0, 0, 0x0000_900c, 0],
            // Read-only type bits changed (prefetch lost, 32-bit, I/O).
            [0, 0, 0, 0, 0x4, 0],
            [0, 0, 0, 0, 0x0, 0],
            [0, 1, 0, 0, 0xc, 0],
            // A BAR that discovery saw empty now decodes something.
            [0x1000, 0, 0, 0, 0xc, 0],
            [0, 0, 0, 0x8, 0xc, 0],
            // The device no longer answers config reads.
            [u32::MAX; 6],
        ] {
            assert_eq!(
                classify_bars(DISCOVERED, now),
                Err(Error::Range),
                "{now:x?}"
            );
        }
        // A 64-bit BAR cannot start in the last slot: type bits match, so
        // only the slot-5 check refuses it.
        assert_eq!(
            classify_bars([0x1000, 0, 0, 0, 0, 4], [0, 0, 0, 0, 0, 4]),
            Err(Error::Range)
        );
    }

    #[test]
    fn pool_pages_must_be_distinct_aligned_ram_pages() {
        let pool = RngPool {
            rings: 0x1000,
            used: 0x2000,
            bounce: 0x3000,
        };
        assert_eq!(pool.validate(RAM_END), Ok(()));
        assert_eq!(pool.available(), 0x1100);
        for bad in [
            RngPool { rings: 0, ..pool },
            RngPool {
                used: 0x1000,
                ..pool
            },
            RngPool {
                bounce: 0x1001,
                ..pool
            },
            RngPool {
                bounce: RAM_END,
                ..pool
            },
        ] {
            assert_eq!(bad.validate(RAM_END), Err(Error::Range));
        }
    }
}

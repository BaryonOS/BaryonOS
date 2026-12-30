//! Opt-in QEMU virt fixture only; numeric checks do not establish ownership.
use super::{Discovery, Error, NetPool, DEVICE_ID_NET};
use virtio_core::{parse_capabilities_for, Bar};

fn validate_pool(pool: NetPool) -> Result<(), Error> {
    pool.validate(0x4200_4000)?;
    if [pool.rx_ring, pool.tx_ring, pool.rx_bounce, pool.tx_bounce]
        .iter()
        .any(|page| *page < 0x4200_0000)
    {
        return Err(Error::Range);
    }
    Ok(())
}

pub(super) fn validate_snapshot(
    info: &Discovery,
    mapped: [u64; 6],
    pool: NetPool,
    current: &[u8; 256],
    status: u8,
) -> Result<(), Error> {
    validate_pool(pool)?;
    if &info.config != current
        || u16::from_le_bytes([current[4], current[5]]) & 7 != 2
        || status != 0
        || parse_capabilities_for(current, &info.bars, DEVICE_ID_NET)? != info.regions
    {
        return Err(Error::Protocol);
    }
    for (index, bar) in info.bars.iter().enumerate() {
        if *bar == Bar::NONE {
            if mapped[index] != 0 {
                return Err(Error::Range);
            }
            continue;
        }
        let offset = 0x10 + index * 4;
        let low = u32::from_le_bytes(current[offset..offset + 4].try_into().unwrap());
        let wide = low & 6 == 4;
        if low & 1 != 0 || (low & 6 != 0 && !wide) || (wide && index == 5) {
            return Err(Error::Protocol);
        }
        let high = if wide {
            u32::from_le_bytes(current[offset + 4..offset + 8].try_into().unwrap())
        } else {
            0
        };
        if !bar.is_memory
            || bar.size == 0
            || !bar.size.is_power_of_two()
            || bar.size > 65536
            || !bar.base.is_multiple_of(4096)
            || bar.base != u64::from(low & !15) | u64::from(high) << 32
            || mapped[index] != bar.base
            || bar.base < 0x1000_0000
            || bar
                .base
                .checked_add(bar.size)
                .is_none_or(|end| end > 0x3eff_0000)
        {
            return Err(Error::Range);
        }
    }
    Ok(())
}

#[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
mod hardware {
    use super::*;

    fn address(offset: u16) -> usize {
        assert!(offset < 256 && offset.is_multiple_of(4));
        0x40_1000_0000 + (7 << 15) + usize::from(offset)
    }

    pub(crate) fn cfg_read(offset: u16) -> u32 {
        // SAFETY: caller owns this fixed, aligned ECAM function until poweroff.
        unsafe { (address(offset) as *const u32).read_volatile() }
    }

    pub(crate) fn cfg_write(offset: u16, value: u32) {
        // SAFETY: same exclusive mapped function as cfg_read, serialized I/O.
        unsafe { (address(offset) as *mut u32).write_volatile(value) }
    }

    pub(crate) fn command(value: u16) {
        // SAFETY: command halfword only; adjacent PCI status W1C bits untouched.
        unsafe { (address(4) as *mut u16).write_volatile(value) }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    }

    /// Discover only QEMU virt's modern virtio-net function 00:07.0.
    ///
    /// # Safety
    /// Caller exclusively owns the mapped device-bound ECAM function at
    /// 0x4010038000 until poweroff, with no prior DMA or other live driver.
    /// Discovery does not grant BAR mappings or authorize any DMA page.
    pub unsafe fn discover() -> Result<Discovery, Error> {
        super::super::pci::discover()
    }

    pub(crate) fn preflight(
        info: &Discovery,
        mapped: [u64; 6],
        pool: NetPool,
    ) -> Result<(), Error> {
        // Reject malformed supplied values before even reading their MMIO.
        validate_snapshot(info, mapped, pool, &info.config, 0)?;
        let mut current = [0; 256];
        for offset in (0..256).step_by(4) {
            current[offset..offset + 4].copy_from_slice(&cfg_read(offset as u16).to_le_bytes());
        }
        validate_snapshot(info, mapped, pool, &current, 0)?;
        let common = mapped[info.regions.common.bar as usize]
            .checked_add(u64::from(info.regions.common.offset))
            .ok_or(Error::Range)?;
        // SAFETY: unchanged discovered BAR and caller's exclusive permanent
        // device-bound mapping, validated before access; this read mutates none.
        let status = unsafe { ((common + 20) as *const u8).read_volatile() };
        validate_snapshot(info, mapped, pool, &current, status)
    }
}

#[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
pub use hardware::discover;
#[cfg(all(feature = "arm64-guest", target_arch = "aarch64", target_os = "none"))]
pub(super) use hardware::{cfg_read, cfg_write, command, preflight};

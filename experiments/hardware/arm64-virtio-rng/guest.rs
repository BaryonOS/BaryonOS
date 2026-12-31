use core::arch::{asm, global_asm};

// QEMU virt raw Image at EL1. Reserve a stack in guest RAM and allow SIMD.
global_asm!(
    ".section .text.start, \"ax\"",
    ".global _start",
    "_start:",
    "mov x0, #0x41000000",
    "mov sp, x0",
    "mov x0, #0x300000",
    "msr cpacr_el1, x0",
    "isb",
    "bl check",
    "b .",
);

pub fn report(bytes: &[u8]) {
    for &byte in bytes {
        // SAFETY: PL011 FR and DR on QEMU virt, single CPU with MMU off.
        unsafe {
            while (0x09000018 as *const u32).read_volatile() & (1 << 5) != 0 {}
            (0x09000000 as *mut u32).write_volatile(byte as u32);
        }
    }
}

pub fn poweroff() -> ! {
    // SAFETY: PSCI SYSTEM_OFF through the QEMU virt HVC conduit.
    unsafe { asm!("hvc #0", "b .", in("x0") 0x84000008u64, options(noreturn)) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    report(b"FAIL\n");
    poweroff()
}

use virtio_rng_driver::*;
fn cfg(o: usize) -> *mut u32 {
    assert!(o.is_multiple_of(4) && o < 256);
    (0x4010000000usize + (6 << 15) + o) as *mut u32
}
fn rd(o: usize) -> u32 {
    // SAFETY: the single CPU owns this fixed FDT-verified ECAM function.
    unsafe { cfg(o).read_volatile() }
}
fn snapshot(pool: RngPool) -> [u8; 3 * 4096] {
    let mut bytes = [0; 3 * 4096];
    for (i, page) in [pool.rings, pool.used, pool.bounce].into_iter().enumerate() {
        for offset in 0..4096 {
            // SAFETY: pinned guest pages, no outstanding request, raw volatile bytes.
            bytes[i * 4096 + offset] = unsafe { (page as *const u8).add(offset).read_volatile() };
        }
    }
    bytes
}
fn indices(pool: RngPool) -> (u16, u16) {
    // SAFETY: aligned counters inside the fixture's reserved ring pages.
    unsafe {
        (
            (pool.available() as *const u16).add(1).read_volatile(),
            (pool.used as *const u16).add(1).read_volatile(),
        )
    }
}
fn transfer(d: &mut Device, length: u32, at: &mut u32) {
    d.request(length).unwrap();
    assert_eq!(d.request(1), Err(Error::Busy));
    let mut out = [0xa5; 256];
    for _ in 0..5_000_000 {
        if let Some(got) = d.poll(&mut out).unwrap() {
            assert_eq!(got, length);
            for i in 0..length {
                let offset = *at + i;
                assert_eq!(out[i as usize], (offset ^ (offset >> 8)) as u8);
            }
            assert!(out[length as usize..].iter().all(|b| *b == 0xa5));
            // SAFETY: completed request; driver has consumed and wiped the bounce page.
            for i in 0..4096 {
                assert_eq!(
                    unsafe { (d.pool().bounce as *const u8).add(i).read_volatile() },
                    0
                );
            }
            assert!(!d.pending());
            *at += length;
            return;
        }
        core::hint::spin_loop();
    }
    panic!()
}
fn reset(d: &mut Device) {
    assert!(!d.pending());
    d.begin_reset();
    assert!(d.reset_acknowledged() && d.status() == 0 && rd(4) & 0x407 == 0x402);
    assert_eq!(d.request(1), Err(Error::Offline));
}
#[no_mangle]
pub extern "C" fn check() -> ! {
    report(b"BOOT\n");
    if rd(0) == u32::MAX {
        // SAFETY: exclusive FDT-verified ECAM page of the empty fixed slot until poweroff.
        assert!(matches!(unsafe { discover() }, Err(Error::Offline)));
        report(b"ABSENT\n");
        poweroff()
    }
    assert_eq!(
        rd(0),
        (u32::from(virtio_core::DEVICE_ID_ENTROPY) << 16) | 0x1af4
    );
    assert_eq!(rd(4) & 7, 0);
    for (offset, base) in [(0x14, 0x10000000), (0x20, 0x10010000)] {
        assert_eq!(rd(offset) & !15, 0);
        // SAFETY: sole unassigned endpoint with BME and address decoding disabled.
        unsafe { cfg(offset).write_volatile(base) };
    }
    report(b"ECAM\n");
    // SAFETY: guest retains exclusive ECAM access to 00:06.0 until poweroff, no DMA pending.
    let info = unsafe { discover() }.unwrap();
    let mapped = info.bars.map(|b| b.base);
    assert_eq!(mapped, [0, 0x10000000, 0, 0, 0x10010000, 0]);
    assert!(info.bars[1].size <= 65536 && info.bars[4].size <= 65536);
    assert_eq!(rd(4) & 0x407, 0x402);
    report(b"DISCOVER\n");
    let pool = RngPool {
        rings: 0x42000000,
        used: 0x42001000,
        bounce: 0x42002000,
    };
    let wrong = RngPool {
        bounce: 0x42003000,
        ..pool
    };
    // SAFETY: all four pages are exclusive pinned guest RAM. The spare fourth
    // page is valid memory, but must be refused as outside the fixture DMA pool.
    assert!(matches!(
        unsafe { Device::initialize(info, mapped, wrong) },
        Err(Error::Range)
    ));
    assert_eq!(rd(4) & 0x407, 0x402);
    report(b"POOL_REJECTED\n");
    let mut at = 0;
    {
        // SAFETY: guest owns the machine, exclusive ECAM and validated MMIO mappings.
        // Only these three pinned pages are authorized for the trusted endpoint.
        // Retain every page until poweroff, including on any reset failure.
        let mut d = unsafe { Device::initialize(info, mapped, pool) }.unwrap();
        assert_eq!(d.pool(), pool);
        assert_eq!(indices(pool), (0, 0));
        assert_eq!(rd(4) & 0x407, 0x406);
        report(b"INIT\n");
        let before = snapshot(pool);
        for length in [0, 257, u32::MAX] {
            assert_eq!(d.request(length), Err(Error::Range));
            assert!(!d.pending());
            assert_eq!(snapshot(pool), before);
        }
        report(b"LENGTHS_REFUSED\n");
        for i in 0..32 {
            transfer(&mut d, [1, 17, 32, 256][i % 4], &mut at);
        }
        assert_eq!(indices(pool), (32, 32));
        report(b"TRANSFER_REUSE\n");
        reset(&mut d);
        report(b"RESET\n");
    }
    // SAFETY: old handle ended after acknowledged reset; ECAM and all original
    // mappings/pages remain exclusive and pinned. No reuse after a failed reset.
    assert_eq!(unsafe { rediscover(&info) }.unwrap(), BarState::Kept);
    report(b"REDISCOVER\n");
    // SAFETY: same retained device-bound mappings and DMA grant, reset acknowledged.
    let mut d = unsafe { Device::initialize(info, mapped, pool) }.unwrap();
    assert_eq!(indices(pool), (0, 0));
    report(b"REINIT\n");
    transfer(&mut d, 37, &mut at);
    assert_eq!(indices(pool), (1, 1));
    report(b"TRANSFER2\n");
    reset(&mut d);
    report(b"RESET2\n");
    poweroff()
}

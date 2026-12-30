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

use virtio_blk_driver::*;
use virtio_core::Operation;
fn cfg(o: usize) -> *mut u32 {
    assert!(o.is_multiple_of(4) && o < 256);
    (0x4010000000usize + (5 << 15) + o) as *mut u32
}
// SAFETY: FDT-verified ECAM, single vCPU.
fn rd(o: usize) -> u32 {
    unsafe { cfg(o).read_volatile() }
}
fn done(d: &mut Device) -> [u8; 512] {
    for _ in 0..5_000_000 {
        if let Some((bytes, result)) = d.poll(0).unwrap() {
            assert_eq!(result, Completion::Success);
            return bytes;
        }
        core::hint::spin_loop();
    }
    panic!()
}
#[no_mangle]
pub extern "C" fn check() -> ! {
    report(b"BOOT\n");
    if rd(0) == u32::MAX {
        // SAFETY: single CPU owns this identity-mapped, FDT-verified empty slot until poweroff.
        assert!(matches!(unsafe { discover() }, Err(Error::Offline)));
        report(b"ABSENT\n");
        poweroff()
    }
    assert_eq!(rd(0), 0x10421af4);
    assert_eq!(rd(4) & 7, 0);
    // SAFETY: only unassigned QEMU BARs with BME and decode disabled.
    for (o, b) in [(0x14, 0x10000000), (0x20, 0x10010000)] {
        assert_eq!(rd(o) & !15, 0);
        // SAFETY: fixed exclusive endpoint with decoding disabled.
        unsafe { cfg(o).write_volatile(b) };
        assert_eq!(rd(o) & !15, b);
    }
    report(b"ECAM\n");
    // SAFETY: isolated guest owns the sole endpoint and its ECAM page. No pending DMA.
    let info = unsafe { discover() }.unwrap();
    let mapped = info.bars.map(|b| b.base);
    assert_eq!(mapped, [0, 0x10000000, 0, 0, 0x10010000, 0]);
    assert!(info.bars[1].size <= 65536 && info.bars[4].size <= 65536);
    assert_eq!(rd(4) & 0x407, 0x402);
    report(b"DISCOVER\n");
    let pool = DmaPool {
        descriptors: 0x42000000,
        available: 0x42001000,
        used: 0x42002000,
        request: 0x42003000,
        bounce: 0x42004000,
    };
    let wrong = DmaPool {
        bounce: 0x4200_5000,
        ..pool
    };
    // SAFETY: valid exclusive mappings remain held. The mismatched fixture pool
    // must be rejected before bus mastering or any DMA access.
    assert!(matches!(
        unsafe { Device::initialize_profile(info, mapped, wrong, true, false) },
        Err(Error::Range)
    ));
    assert_eq!(rd(4) & 0x407, 0x402);
    report(b"POOL_REJECTED\n");
    let (saved, pool) = {
        // SAFETY: five disjoint identity mapped guest pages outside image and stack.
        // The guest retains exclusive ECAM access to 00:05.0 until poweroff.
        // This guest alone owns the full synthetic machine. The trusted endpoint
        // is authorized to DMA only to this dedicated pool until poweroff.
        let mut d = match unsafe { Device::initialize_profile(info, mapped, pool, true, false) } {
            Ok(device) => device,
            Err(Error::Unsupported) => readonly(info, mapped, pool),
            Err(_) => panic!(),
        };
        assert!(d.unchanged() && d.capacity == 16384 && rd(4) & 0x407 == 0x406);
        report(b"INIT\n");
        let before = pool_bytes(pool);
        assert_eq!(d.prepare_read_pair(32), Err(Error::Unsupported));
        assert_eq!(pool_bytes(pool), before);
        assert_eq!(d.queue_indices(), [0; 3]);
        assert!(!d.pending());
        assert_eq!(d.publish_prepared(false), Err(Error::Invalid));
        report(b"PAIR_DEFAULT_REFUSED\n");
        d.submit(7, false, false).unwrap();
        assert!(done(&mut d) == [0x6d; 512]);
        report(b"READ\n");
        d.prepare_operation(
            Operation::Write {
                sector: 8,
                count: 1,
            },
            Some(&[0xa6; 512]),
            false,
        )
        .unwrap();
        d.publish_prepared(false).unwrap();
        done(&mut d);
        report(b"WRITE\n");
        d.prepare_operation(Operation::Flush, None, false).unwrap();
        d.publish_prepared(false).unwrap();
        done(&mut d);
        report(b"FLUSH\n");
        d.submit(8, false, false).unwrap();
        assert!(done(&mut d) == [0xa6; 512]);
        report(b"READBACK\n");
        // A three-sector cycle changes the data expected at each reused ring slot.
        assert_eq!(d.queue_indices(), [4; 3]);
        for i in 0..64 {
            let sector = 7 + i % 3;
            let byte = match sector {
                7 => 0x6d,
                8 => 0xa6,
                _ => 0,
            };
            d.submit(sector, false, false).unwrap();
            assert!(done(&mut d) == [byte; 512]);
        }
        assert_eq!(d.queue_indices(), [68; 3]);
        report(b"REUSE\n");
        let saved = (d.negotiated(), d.pool());
        reset(&mut d);
        report(b"RESET\n");
        saved
    };
    // SAFETY: reset acknowledged, exclusive original discovery and mappings retained.
    assert!(unsafe { rediscover(&info) }.is_ok());
    assert_eq!(rd(4) & 0x407, 0x402);
    report(b"REDISCOVER\n");
    // SAFETY: the previous device is gone after acknowledged reset. The same
    // exclusive ECAM, validated mappings and pinned DMA pages remain reserved.
    let mut d = unsafe { Device::initialize_profile(info, mapped, pool, true, false) }.unwrap();
    negotiated_matches(saved, d.negotiated()).unwrap();
    assert!(d.unchanged() && rd(4) & 0x407 == 0x406);
    assert_eq!(d.queue_indices(), [0; 3]);
    report(b"REINIT\n");
    d.submit(8, false, false).unwrap();
    assert!(done(&mut d) == [0xa6; 512]);
    assert_eq!(d.queue_indices(), [1; 3]);
    report(b"READ2\n");
    reset(&mut d);
    report(b"RESET2\n");
    drop(d);
    read_pair(info, mapped, pool);
    poweroff()
}

fn reset(d: &mut Device) {
    assert!(!d.pending());
    d.begin_reset();
    assert!(d.reset_acknowledged() && d.status() == 0 && rd(4) & 0x407 == 0x402);
}
fn pool_bytes(pool: DmaPool) -> [u8; 5 * 4096] {
    let mut bytes = [0; 5 * 4096];
    for (i, page) in [
        pool.descriptors,
        pool.available,
        pool.used,
        pool.request,
        pool.bounce,
    ]
    .into_iter()
    .enumerate()
    {
        for offset in 0..4096 {
            // SAFETY: the fixture owns these pinned pages and has no outstanding request.
            bytes[i * 4096 + offset] = unsafe { (page as *const u8).add(offset).read_volatile() };
        }
    }
    bytes
}
fn readonly(info: Discovery, mapped: [u64; 6], pool: DmaPool) -> ! {
    assert_eq!(rd(4) & 0x407, 0x402);
    report(b"WRITABLE_REJECTED\n");
    // SAFETY: the failed writable negotiation never enabled DMA. The fixture
    // retains its exclusive ECAM, validated mappings and pinned DMA pages.
    let mut d = unsafe { Device::initialize_profile(info, mapped, pool, false, false) }.unwrap();
    assert_ne!(d.negotiated().features & virtio_core::READ_ONLY, 0);
    report(b"READONLY_INIT\n");
    d.submit(7, false, false).unwrap();
    assert_eq!(done(&mut d), [0x6d; 512]);
    report(b"READONLY_READ\n");
    let before = pool_bytes(pool);
    for (operation, input) in [
        (
            Operation::Write {
                sector: 8,
                count: 1,
            },
            Some(&[0xa6; 512][..]),
        ),
        (Operation::Flush, None),
    ] {
        assert_eq!(
            d.prepare_operation(operation, input, false),
            Err(Error::Unsupported)
        );
        assert_eq!(d.queue_indices(), [1; 3]);
        assert_eq!(pool_bytes(pool), before);
        assert!(!d.pending());
        assert_eq!(d.publish_prepared(false), Err(Error::Invalid));
    }
    report(b"READONLY_REFUSED\n");
    reset(&mut d);
    report(b"READONLY_RESET\n");
    poweroff()
}

// One owned allocation provides both identity-mapped bounce pages; its tail is not DMA-authorized.
#[repr(C, align(4096))]
struct BouncePair {
    bytes: [u8; 8192],
    guard: [u8; 4096],
}
#[repr(C)]
struct PairOutput {
    before: [u8; 16],
    bytes: [u8; 8192],
    after: [u8; 16],
}
fn pair_read(d: &mut Device, pool: DmaPool) {
    let mut output = PairOutput {
        before: [0x51; 16],
        bytes: [0xcc; 8192],
        after: [0x72; 16],
    };
    d.prepare_read_pair(32).unwrap();
    // Preparation clears request memory; canaries measure only the subsequent published DMA.
    pair_canaries(pool);
    d.publish_prepared(false).unwrap();
    let mut completed = false;
    for _ in 0..5_000_000 {
        if let Some(result) = d.poll_read_pair_into(0, &mut output.bytes).unwrap() {
            assert_eq!(result, Completion::Success);
            completed = true;
            break;
        }
        core::hint::spin_loop();
    }
    assert!(completed);
    for (i, &byte) in output.bytes.iter().enumerate() {
        assert_eq!(byte, (i * 17 + (i / 512) * 29 + 0x3b) as u8);
    }
    assert_eq!(output.before, [0x51; 16]);
    assert_eq!(output.after, [0x72; 16]);
    for page in [pool.descriptors, pool.available, pool.used, pool.request] {
        for offset in 4080..4096 {
            // SAFETY: owned pinned page tails lie beyond every queue/request field; completion acquired.
            assert_eq!(
                unsafe { ((page + offset) as *const u8).read_volatile() },
                0x93
            );
        }
    }
    for offset in 0..4096 {
        // SAFETY: owned guard page follows the bounce allocation, outside the granted DMA aperture.
        assert_eq!(
            unsafe { ((pool.bounce + 8192 + offset) as *const u8).read_volatile() },
            0x94
        );
    }
    assert_eq!(d.queue_indices(), [1; 3]);
}
fn pair_canaries(pool: DmaPool) {
    for page in [pool.descriptors, pool.available, pool.used, pool.request] {
        for offset in 4080..4096 {
            // SAFETY: no pending operation; these owned page tails contain no transport fields.
            unsafe { ((page + offset) as *mut u8).write_volatile(0x93) };
        }
    }
}
fn read_pair(info: Discovery, mapped: [u64; 6], pool: DmaPool) {
    let allocation = pool.bounce as *mut BouncePair;
    // SAFETY: the sole guest reserves the complete aligned object at 0x42004000..0x42007000,
    // outside image and stack; no old DMA remains after RESET2. Both bounce pages and the
    // ungranted guard remain owned and pinned through poweroff, including any panic/reset failure.
    unsafe {
        allocation.write(BouncePair {
            bytes: [0xcc; 8192],
            guard: [0x94; 4096],
        })
    };
    for second in [false, true] {
        // SAFETY: reset acknowledged before each initialization; the same sole ECAM, device,
        // disjoint queue pages and whole bounce allocation remain owned through poweroff.
        let pages = unsafe {
            ReadPairPages::from_owned_pages(
                pool,
                allocation as u64,
                pool.bounce + 4096,
                allocation as u64 + 4096,
            )
        }
        .unwrap();
        // SAFETY: both checked identity mappings belong to that single pinned allocation;
        // only its first two pages are granted to the endpoint, with no external devices.
        let mut d =
            unsafe { Device::initialize_profile_read_pair(info, mapped, pool, pages, true, false) }
                .unwrap();
        assert!(d.unchanged() && rd(4) & 0x407 == 0x406);
        assert_eq!(d.queue_indices(), [0; 3]);
        report(if second {
            b"PAIR_REINIT\n"
        } else {
            b"PAIR_INIT\n"
        });
        pair_read(&mut d, pool);
        report(if second {
            b"PAIR_READ2\n"
        } else {
            b"PAIR_READ\n"
        });
        if !second {
            report(b"PAIR_CANARIES\n");
        }
        reset(&mut d);
        report(if second {
            b"PAIR_RESET2\n"
        } else {
            b"PAIR_RESET\n"
        });
        drop(d);
        // SAFETY: reset acknowledged, exclusive original discovery and mappings retained.
        assert!(unsafe { rediscover(&info) }.is_ok());
        assert_eq!(rd(4) & 0x407, 0x402);
    }
}

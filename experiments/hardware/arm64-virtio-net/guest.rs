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
fn panic(info: &core::panic::PanicInfo) -> ! {
    report(b"FAIL:");
    if let Some(location) = info.location() {
        let mut n = location.line();
        let mut b = [b'0'; 10];
        for digit in b.iter_mut().rev() {
            *digit += (n % 10) as u8;
            n /= 10;
        }
        report(&b);
    }
    report(b"\n");
    poweroff()
}

use virtio_net_driver::*;
const MAC: [u8; 6] = [2, 0, 0, 0, 0, 7];
const PEER: [u8; 6] = [2, 0, 0, 0, 0, 1];
const POOL: NetPool = NetPool {
    rx_ring: 0x42000000,
    tx_ring: 0x42001000,
    rx_bounce: 0x42002000,
    tx_bounce: 0x42003000,
};
static mut SNAPSHOT: [u8; 16640] = [0; 16640];
fn rd(o: usize) -> u32 {
    assert!(o < 256 && o.is_multiple_of(4));
    // SAFETY: Aligned dword within the exclusive FDT-verified ECAM function.
    unsafe { ((0x4010000000usize + (7 << 15) + o) as *const u32).read_volatile() }
}
fn wr(o: usize, v: u32) {
    // SAFETY: Fixed BAR dwords before initialization, exclusive ECAM and no DMA.
    unsafe { ((0x4010000000usize + (7 << 15) + o) as *mut u32).write_volatile(v) }
}
fn command(v: u16) {
    // SAFETY: Exclusive command halfword only; adjacent PCI W1C status untouched.
    unsafe { ((0x4010000000usize + (7 << 15) + 4) as *mut u16).write_volatile(v) }
}
fn byte(a: u64) -> u8 {
    // SAFETY: Callers bound reads to retained private pages or the verified BAR.
    unsafe { (a as *const u8).read_volatile() }
}
fn now() -> u64 {
    let t: u64;
    let f: u64;
    // SAFETY: EL1 read-only architectural counters; QEMU supplies nonzero frequency.
    unsafe {
        asm!("mrs {},cntpct_el0",out(reg)t);
        asm!("mrs {},cntfrq_el0",out(reg)f);
    }
    t / (f / 1000)
}
fn guard() {
    for i in 0..4096 {
        assert_eq!(byte(0x42004000 + i), 0x5a);
    }
}
fn frame(n: usize, rx: bool) -> [u8; 1514] {
    let mut b = [0; 1514];
    b[..6].copy_from_slice(if rx { &MAC } else { &PEER });
    b[6..12].copy_from_slice(if rx { &PEER } else { &MAC });
    b[12..14].copy_from_slice(&[0x88, 0xb5]);
    for (i, v) in b[14..n].iter_mut().enumerate() {
        *v = (i * 17 + n) as u8;
    }
    b
}
fn transfer(d: &mut Device, n: usize) {
    let tx = frame(n, false);
    let expected = frame(n, true);
    let mut out = [0xa6; 1516];
    if !d.rx_posted() {
        d.post_rx().unwrap();
    }
    d.send(&tx[..n], now(), 1000).unwrap();
    let (mut sent, mut rx) = (false, false);
    for _ in 0..5_000_000 {
        if !sent {
            if let Some(v) = d.poll_tx(now()).unwrap() {
                assert_eq!(v, n);
                sent = true;
            }
        }
        if !rx {
            if let Some(v) = d.poll_rx(&mut out[1..1515]).unwrap() {
                assert_eq!(v, n);
                rx = true;
            }
        }
        if sent && rx {
            break;
        }
        core::hint::spin_loop();
    }
    assert!(sent && rx);
    assert_eq!(&out[1..1 + n], &expected[..n]);
    assert_eq!(out[0], 0xa6);
    assert!(out[1 + n..].iter().all(|v| *v == 0xa6));
    guard();
}
fn wait_link(d: &Device, want: bool) {
    for _ in 0..5_000_000 {
        if d.link_up().unwrap() == want {
            return;
        }
        core::hint::spin_loop();
    }
    panic!()
}
fn refusal(info: Discovery, mapped: [u64; 6], pool: NetPool) {
    let common =
        info.bars[info.regions.common.bar as usize].base + u64::from(info.regions.common.offset);
    // SAFETY: Sole serialized bootstrap; static snapshot is never a DMA target.
    let s = unsafe { &mut *core::ptr::addr_of_mut!(SNAPSHOT) };
    for (i, v) in s.iter_mut().enumerate() {
        *v = byte(if i < 16384 {
            0x42000000 + i as u64
        } else {
            common + (i - 16384) as u64
        });
    }
    assert!(
        // SAFETY: Numeric preflight refusal precedes transport access; real resources stay retained.
        unsafe { Device::initialize(info, mapped, pool) }.is_err()
    );
    for (i, v) in s.iter().enumerate() {
        assert_eq!(
            *v,
            byte(if i < 16384 {
                0x42000000 + i as u64
            } else {
                common + (i - 16384) as u64
            })
        );
    }
    guard();
}
#[no_mangle]
pub extern "C" fn check() -> ! {
    report(b"BOOT\n");
    if rd(0) == u32::MAX {
        assert!(
            // SAFETY: Sole guest owns the FDT-verified empty ECAM slot until poweroff.
            unsafe { discover() }.is_err()
        );
        report(b"ABSENT\n");
        poweroff();
    }
    assert_eq!(rd(0), 0x10411af4);
    assert_eq!(rd(4) & 7, 0);
    for (o, b) in [(0x14, 0x10000000), (0x20, 0x10010000)] {
        assert_eq!(rd(o) & !15, 0);
        wr(o, b);
        assert_eq!(rd(o) & !15, b);
    }
    assert_eq!(rd(0x24), 0);
    report(b"ECAM\n");
    // SAFETY: Exclusive ECAM with BME clear and no prior DMA; discovery may size BARs.
    let info = unsafe { discover() }.unwrap();
    let mapped = info.bars.map(|b| b.base);
    assert_eq!(mapped, [0, 0x10000000, 0, 0, 0x10010000, 0]);
    assert!(info.bars[1].size <= 65536 && info.bars[4].size <= 65536);
    assert_eq!(rd(4) & 0x407, 0x402);
    // The sole VM owns these four DMA pages plus a separate ungranted CPU guard;
    // all five remain reserved until poweroff, including failed init/reset.
    // SAFETY: Five aligned guest-owned pages are disjoint from image/stack and retained.
    unsafe {
        core::ptr::write_bytes(0x42000000 as *mut u8, 0, 16384);
        core::ptr::write_bytes(0x42004000 as *mut u8, 0x5a, 4096);
    }
    for pool in [
        NetPool {
            rx_ring: 0x41fff000,
            ..POOL
        },
        NetPool {
            tx_bounce: 0x42004000,
            ..POOL
        },
        NetPool {
            tx_ring: POOL.rx_ring,
            ..POOL
        },
    ] {
        refusal(info, mapped, pool);
        assert_eq!(rd(4) & 0x407, 0x402);
    }
    let mut bad = mapped;
    bad[1] += 4096;
    refusal(info, bad, POOL);
    let mut stale = info;
    stale.config[0] ^= 1;
    refusal(stale, mapped, POOL);
    // No queue exists: prior-BME state cannot start queued DMA. Restore only command halfword.
    command(0x406);
    let before_config: [u32; 64] = core::array::from_fn(|i| rd(i * 4));
    // SAFETY: Sole ECAM owner, no queue or DMA exists; BME-on must fail before BAR probing.
    assert!(matches!(unsafe { discover() }, Err(Error::Busy)));
    assert_eq!(before_config, core::array::from_fn(|i| rd(i * 4)));
    refusal(info, mapped, POOL);
    assert_eq!(rd(4) & 0x407, 0x406);
    command(0x402);
    report(b"PREFLIGHT\n");
    // SAFETY: Exclusive verified ECAM/BARs and four pinned DMA pages retained to poweroff.
    let mut d = unsafe { Device::initialize(info, mapped, POOL) }.unwrap();
    assert_eq!(d.mac(), MAC);
    assert_eq!(
        d.negotiated_features(),
        (1 << 32) | FEATURE_MAC | FEATURE_STATUS
    );
    assert!(d.link_up().unwrap());
    let p = d.publications();
    // SAFETY: No queue has been posted yet; the static snapshot is private CPU memory.
    let saved = unsafe { &mut *core::ptr::addr_of_mut!(SNAPSHOT) };
    for (i, value) in saved[..16384].iter_mut().enumerate() {
        *value = byte(0x42000000 + i as u64);
    }
    for n in [0, 13, 1515] {
        assert!(d.send(&[0; 1515][..n], now(), 1000).is_err());
        assert_eq!(d.publications(), p);
        for (i, value) in saved[..16384].iter().enumerate() {
            assert_eq!(*value, byte(0x42000000 + i as u64));
        }
    }
    report(b"INIT\n");
    transfer(&mut d, 60);
    report(b"FRAME60\n");
    transfer(&mut d, 1514);
    report(b"FRAME1514\n");
    report(b"LINK_WAIT_DOWN\n");
    wait_link(&d, false);
    report(b"LINK_DOWN\nLINK_WAIT_UP\n");
    wait_link(&d, true);
    report(b"LINK_UP\n");
    d.begin_reset();
    for _ in 0..5_000_000 {
        if d.reset_acknowledged() {
            break;
        }
        core::hint::spin_loop();
    }
    assert!(d.reset_acknowledged());
    assert_eq!(rd(4) & 4, 0);
    guard();
    report(b"RESET\n");
    d.restart().unwrap();
    assert_eq!(d.mac(), MAC);
    let mut empty = [0xa6; 1514];
    assert_eq!(d.poll_rx(&mut empty), Ok(None));
    assert_eq!(d.poll_tx(now()), Ok(None));
    assert_eq!(empty, [0xa6; 1514]);
    report(b"RESTART\n");
    transfer(&mut d, 60);
    report(b"FRESH\n");
    d.begin_reset();
    assert!(d.reset_acknowledged());
    assert_eq!(rd(4) & 4, 0);
    guard();
    report(b"RESET2\n");
    poweroff()
}

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicBool, Ordering};
use pci_core::inventory_ecam;
static MASTER: AtomicBool = AtomicBool::new(false);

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

fn report(bytes: &[u8]) {
    for &byte in bytes {
        // SAFETY: PL011 FR and DR on QEMU virt, single CPU with MMU off.
        unsafe {
            while (0x09000018 as *const u32).read_volatile() & (1 << 5) != 0 {}
            (0x09000000 as *mut u32).write_volatile(byte as u32);
        }
    }
}

fn poweroff() -> ! {
    // SAFETY: PSCI SYSTEM_OFF through the QEMU virt HVC conduit.
    unsafe { asm!("hvc #0", "b .", in("x0") 0x84000008u64, options(noreturn)) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    if MASTER.load(Ordering::SeqCst) {
        set_command(2);
    }
    report(b"FAIL\n");
    poweroff()
}

const BUS_BYTES: u64 = 1 << 20;
const ECAM: u64 = 0x40_1000_0000;

fn read(offset: u64) -> u32 {
    assert!(offset < BUS_BYTES && offset & 3 == 0);
    // SAFETY: QEMU virt DT-verified bus 0 ECAM, aligned dword, MMU off.
    unsafe { ((ECAM + offset) as *const u32).read_volatile() }
}

use nieuw_os_xhci_probe::is_controller;

const CFG: u64 = 3 << 15;
const BAR0: u64 = ECAM + CFG + 0x10;
const BASE: u64 = 0x1000_0000;

#[no_mangle]
pub extern "C" fn check() -> ! {
    let mut found = false;
    let count = inventory_ecam(
        0,
        0,
        0,
        BUS_BYTES,
        |o| Ok(read(o)),
        |f| {
            assert!(f.address.segment == 0 && f.address.bus == 0 && f.address.function == 0);
            if f.address.device == 0 {
                assert!((f.class, f.subclass) == (6, 0));
                return;
            }
            assert!(!found && f.address.device == 3 && f.header_type == 0 && is_controller(&f));
            assert!((f.vendor, f.device) == (0x1b36, 0x000d));
            found = true;
        },
    )
    .unwrap();
    assert!(found && count == 2);
    let command = || read(CFG + 4) & 0xffff;
    let low = || read(CFG + 0x10);
    let high = || read(CFG + 0x14);
    assert!(command() == 0 && high() == 0 && low() == 4);
    // SAFETY: single disposable 64-bit BAR0 on QEMU xHCI with decode disabled.
    unsafe {
        (BAR0 as *mut u32).write_volatile(u32::MAX);
        ((BAR0 + 4) as *mut u32).write_volatile(u32::MAX);
    }
    let mask = (u64::from(high()) << 32) | u64::from(low() & !15);
    let size = (!mask).checked_add(1).unwrap();
    assert_eq!(size, Guest.register_bytes());
    assert_eq!(command(), 0);
    // SAFETY: DT-verified PCI memory range with no other endpoint. Set only memory decode.
    unsafe {
        ((BAR0 + 4) as *mut u32).write_volatile(0);
        (BAR0 as *mut u32).write_volatile(BASE as u32);
        assert!(high() == 0 && low() == BASE as u32 | 4);
    }
    set_command(2);
    assert!(command() == 2);
    run();
    poweroff()
}

use nieuw_os_xhci_probe::controller::{
    pages_needed, Access, Controller, Event, Takeover, PAGE_BYTES,
};
use nieuw_os_xhci_probe::input::{Queue, BUTTON, KEY, MOVE};

struct Guest;
const DMA: u64 = 0x42000000;
fn word(base: u64, len: u64, offset: u64) -> *mut u32 {
    assert!(offset < len && offset & 3 == 0);
    (base + offset) as *mut u32
}
impl Access for Guest {
    fn register_bytes(&self) -> u64 {
        0x4000
    }
    fn read32(&self, o: u64) -> u32 {
        // SAFETY: checked aligned access in the guest-only validated xHCI BAR.
        unsafe { word(BASE, self.register_bytes(), o).read_volatile() }
    }
    fn write32(&mut self, o: u64, v: u32) {
        // SAFETY: same checked xHCI window, one guest CPU.
        unsafe { word(BASE, self.register_bytes(), o).write_volatile(v) }
    }
    fn pages(&self) -> usize {
        64
    }
    fn address(&self, p: usize) -> u64 {
        assert!(p < self.pages());
        let addr = DMA + (p * PAGE_BYTES * 2) as u64;
        assert!(addr + PAGE_BYTES as u64 <= 0x4800_0000);
        addr
    }
    fn load32(&self, p: usize, o: usize) -> u32 {
        // SAFETY: guest RAM reserved above the linker's stack, never reused.
        unsafe { word(self.address(p), PAGE_BYTES as u64, o as u64).read_volatile() }
    }
    fn store32(&mut self, p: usize, o: usize, v: u32) {
        // SAFETY: checked page index and aligned word within private guest RAM.
        unsafe { word(self.address(p), PAGE_BYTES as u64, o as u64).write_volatile(v) }
    }
    fn barrier(&self) {
        // SAFETY: order the emulated coherent DMA and MMIO on the guest CPU.
        unsafe { asm!("dsb sy", options(nostack)) }
    }
}

fn set_command(val: u16) {
    Guest.barrier();
    // SAFETY: this is the only validated QEMU PCI endpoint, no passthrough.
    unsafe { ((ECAM + CFG + 4) as *mut u16).write_volatile(val) }
    Guest.barrier();
}
fn master(on: bool) {
    if on {
        MASTER.store(true, Ordering::SeqCst);
    }
    let val = if on { 6 } else { 2 };
    set_command(val);
    assert_eq!(read(CFG + 4) as u16, val);
    if !on {
        MASTER.store(false, Ordering::SeqCst);
    }
}
fn ms() -> u64 {
    let (ticks, hz): (u64, u64);
    // SAFETY: read the guest EL1 virtual counter and frequency.
    unsafe {
        asm!("isb","mrs {},cntvct_el0","mrs {},cntfrq_el0",out(reg) ticks,out(reg) hz,options(nostack))
    }
    ticks * 1000 / hz
}
fn run() {
    let mut dev = Guest;
    assert!(pages_needed(&dev).unwrap() <= dev.pages());
    let start = ms();
    let mut owner = Takeover::start(&mut dev, start).unwrap();
    while !owner.poll(&mut dev, ms()).unwrap() {
        assert!(ms() - start < 2000);
    }
    report(b"OWNED\n");
    let mut c = Controller::start(dev, 1, ms()).unwrap();
    let mut q = Queue::NEW;
    let mut enabled = false;
    let mut id = None;
    let mut edges = 0;
    let mut previous = None;
    let mut stage = 0;
    type Edge = ([u8; 4], &'static [u8]);
    let expected: [&[Edge]; 3] = [
        &[([KEY, 4, 1, 0], b"PRESS\n"), ([KEY, 4, 0, 0], b"RELEASE\n")],
        &[
            ([KEY, 5, 1, 0], b"PRESS2\n"),
            ([KEY, 5, 0, 0], b"RELEASE2\n"),
        ],
        &[
            ([MOVE, (-7i8) as u8, 5, 0], b"MOVE\n"),
            ([BUTTON, 0, 1, 0], b"DOWN\n"),
            ([BUTTON, 0, 0, 0], b"UP\n"),
        ],
    ];
    while ms() - start < 10000 {
        if c.prepared() && !enabled {
            master(true);
            enabled = true;
            report(b"PREPARED\n");
        }
        match c.poll(ms()).unwrap() {
            None => continue,
            Some(Event::Ready(d)) => {
                assert!(enabled && id.replace(d).is_none());
                if let Some((device, generation)) = previous {
                    assert_eq!(d.device, device);
                    assert!(d.generation > generation);
                }
                report([b"READY\n".as_slice(), b"READY2\n", b"MOUSE\n"][stage]);
            }
            Some(Event::Input {
                device,
                changes,
                key,
            }) => {
                assert_eq!(id, Some(device));
                q.change(changes, key);
                while let Some(r) = q.pop() {
                    let (record, marker) = expected[stage][edges];
                    assert_eq!(r, record);
                    report(marker);
                    edges += 1;
                }
            }
            Some(Event::Removed(d)) => {
                assert_eq!(id.take(), Some(d));
                assert_eq!(edges, expected[stage].len());
                report([b"DETACH\n".as_slice(), b"DETACH2\n", b"GONE\n"][stage]);
                stage += 1;
                if stage == expected.len() {
                    break;
                }
                previous = Some((d.device, d.generation));
                edges = 0;
            }
            Some(Event::Refused { .. }) => panic!(),
        }
    }
    c.begin_stop(ms());
    while !c.poll_stop(ms()).unwrap() {
        assert!(ms() - start < 12000);
    }
    master(false);
    assert!(stage == expected.len() && id.is_none());
    report(b"STOP\n");
}

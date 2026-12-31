//! Fixed QEMU COM1 diagnostic endpoint; no firmware services or allocation.
use core::arch::asm;

// In a virtual machine diagnostics are optional only on the ordinary product route; evidence
// profiles stay terminal there.
const OPTIONAL_UART: bool = cfg!(all(
    feature = "desktop-product",
    not(feature = "product-boot-test"),
    not(feature = "signed-boot-test")
));
/// The inventory can also be read from the picture that the kernel gets.
fn optional() -> bool {
    #[cfg(feature = "hw-inventory")]
    if super::inventory_screen::handed_over() {
        return true;
    }
    OPTIONAL_UART || !cfg!(feature = "hw-inventory") && !virtual_machine()
}
/// Whether a hypervisor runs this. A physical computer need not have a serial port, and the
/// device behind port 0xF4 exists only in QEMU.
fn virtual_machine() -> bool {
    core::arch::x86_64::__cpuid(1).ecx & 1 << 31 != 0
}
static DEAD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn out8(port: u16, value: u8) {
    // SAFETY: M1 runs at CPL0 in the documented QEMU profile. These ports are
    // exclusively used by this single-threaded bootstrap; no memory is accessed.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
    }
}

fn in8(port: u16) -> u8 {
    let value: u8;
    // SAFETY: Same CPL0/profile contract as out8. UART status is only read.
    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
    }
    value
}

pub fn init() {
    if DEAD.load(core::sync::atomic::Ordering::Relaxed) && optional() {
        return;
    }
    out8(0x3f9, 0);
    out8(0x3fb, 0x80);
    out8(0x3f8, 1);
    out8(0x3f9, 0);
    out8(0x3fb, 3);
    out8(0x3fa, 0xc7);
    out8(0x3fc, 0x0b);
}

pub fn write(bytes: &[u8]) {
    if DEAD.load(core::sync::atomic::Ordering::Relaxed) && optional() {
        return;
    }
    for &byte in bytes {
        let mut ready = false;
        for _ in 0..1_000_000 {
            if in8(0x3fd) & 0x20 != 0 {
                ready = true;
                break;
            }
        }
        if !ready {
            if optional() {
                DEAD.store(true, core::sync::atomic::Ordering::Relaxed);
                return;
            }
            exit(0x11);
        }
        out8(0x3f8, byte);
    }
}

pub fn hex(value: u64) {
    let mut bytes = [b'0'; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        let digit = ((value >> ((15 - index) * 4)) & 15) as u8;
        *byte = if digit < 10 {
            b'0' + digit
        } else {
            b'a' + digit - 10
        };
    }
    write(&bytes);
}

/// Lowercase hex of public bytes such as PCR digests; never secrets.
#[cfg_attr(not(feature = "tpm-hauth-verify-test"), allow(dead_code))]
pub fn bytes_hex(bytes: &[u8]) {
    for byte in bytes {
        let pair = [byte >> 4, byte & 15].map(|digit| {
            if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            }
        });
        write(&pair);
    }
}

/// Decimal without leading zeros; evidence lines carry plain versions.
#[cfg_attr(
    any(not(feature = "signed-boot"), feature = "product-boot-test"),
    allow(dead_code)
)]
pub fn decimal(mut value: u64) {
    let mut digits = [b'0'; 20];
    let mut index = digits.len();
    loop {
        index -= 1;
        digits[index] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    write(&digits[index..]);
}

pub fn fail(code: &'static [u8]) -> ! {
    // First, because a serial port that never gets ready ends the loader.
    #[cfg(feature = "product-boot-test")]
    super::screen::stopped(code);
    #[cfg(feature = "hw-inventory")]
    super::inventory_screen::stopped(code);
    init();
    write(b"M1:FAIL:");
    write(code);
    write(b"\n");
    exit(0x11)
}

pub fn exit(value: u32) -> ! {
    // HW-INV may boot physical PCs, where port 0xF4 is undefined: every terminal
    // path of the hw-inventory loader (M1:FAIL, serial timeout) only halts (H06-T5).
    #[cfg(feature = "hw-inventory")]
    let _ = value;
    #[cfg(not(feature = "hw-inventory"))]
    if virtual_machine() {
        // SAFETY: Dedicated isa-debug-exit QEMU device. This never returns to firmware.
        unsafe {
            asm!("out dx, eax", in("dx") 0xf4u16, in("eax") value, options(nomem, nostack));
        }
    }
    halt()
}

pub fn halt() -> ! {
    loop {
        // SAFETY: Terminal CPL0 path; do not resume with potentially invalid firmware state.
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

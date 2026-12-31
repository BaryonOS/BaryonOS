//! Generic AArch64 early-boot sign of life for the QEMU `virt` machine.
//!
//! The program runs as a bare-metal AArch64 Linux Image. The previous boot stage leaves a
//! flattened device tree pointer in x0. The program:
//!   * installs exception vectors that cleanly PSCI-reset on any fault,
//!   * sets up a stack and runs from either EL1 or EL2,
//!   * finds the PL011 UART from the device tree (`arm,pl011`), falling back to the QEMU
//!     `virt` base when the tree is missing or unusable,
//!   * writes exactly one boot marker line, and
//!   * powers the machine off with PSCI SYSTEM_OFF so the emulator exits cleanly.
//!
//! No storage, interrupts, MMU or device state beyond the UART is touched. The only memory
//! written is this program's own stack and the memory-mapped UART registers. The image is
//! linked at 0 but runs at its load address, so only PC-relative data may be referenced.
#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

#[allow(dead_code)] // the bounds-checked reader is shared verbatim with the entry path
mod fdt;

use core::arch::{asm, global_asm};

/// QEMU `virt` PL011 base, used when the device tree does not name a usable one.
const UART_FALLBACK: u64 = 0x0900_0000;

// PL011 register offsets.
const UART_DR: u64 = 0x00; // data register
const UART_FR: u64 = 0x18; // flag register; TXFF is bit 5
const UART_CR: u64 = 0x30; // control register
const UART_TXFF: u32 = 1 << 5;
const UART_CR_ENABLE: u32 = 0x301; // UARTEN | TXE | RXE

/// The one line this program exists to print.
const MARKER: &[u8] = b"BaryonOS AArch64 boot: OK\n";

/// PSCI SYSTEM_OFF (SMC Calling Convention, 32-bit function id).
const PSCI_SYSTEM_OFF: u64 = 0x8400_0008;

global_asm!(
    r#"
.section .head,"ax"
.global _start
_start:
    b       1f
    .long   0
    .quad   0                       // text offset
    .quad   __image_size            // image size, including the stack
    .quad   0xa                     // flags: little endian, 4 KiB pages, any 2 MiB base
    .quad   0, 0, 0
    .ascii  "ARM\x64"
    .long   0
1:  msr     daifset, #15            // mask all interrupts
    mov     x19, x0                 // keep the device tree pointer
    adr     x1, vectors
    mrs     x0, CurrentEL
    cmp     x0, #8                  // EL2?
    b.ne    2f
    msr     vbar_el2, x1
    b       3f
2:  msr     vbar_el1, x1
3:  isb
    msr     spsel, #1
    adrp    x0, __stack_start       // no stale cache line may land on the live stack
    adrp    x1, __stack_end
    mov     sp, x1
4:  dc      civac, x0
    add     x0, x0, #16             // the smallest line the architecture permits
    cmp     x0, x1
    b.lo    4b
    dsb     sy
    adrp    x0, _start
    adrp    x1, __stack_end
    mov     x2, x19
    bl      start
.balign 2048
vectors:
.rept 16
    .balign 128
    mrs     x1, CurrentEL
    movz    w0, #0x8400, lsl #16    // any fault: PSCI SYSTEM_RESET at once
    movk    w0, #0x0009
    cmp     x1, #8                  // EL2 uses smc; a lower EL reaches PSCI through hvc
    b.eq    5f
    hvc     #0
    b       .                       // if PSCI itself refuses the call we fall through to a
                                    // hang; acceptable for a sign-of-life, a documented limit
5:  smc     #0
    b       .                       // (same documented limit on the smc conduit)
.endr
"#
);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: `brk` raises a synchronous exception with no memory effect; the vectors
    // PSCI-reset and never return, so the single reset path lives in the vectors alone.
    unsafe { asm!("brk #0", options(noreturn)) }
}

struct Boot {
    uart: u64,
    /// Whether PSCI is reached through `hvc` (true) or `smc` (false).
    hypervisor_call: bool,
}

/// True at EL2. `CurrentEL` holds the exception level in bits [3:2]; EL2 encodes as 0b1000.
fn current_el_is_hyp() -> bool {
    let el: u64;
    // SAFETY: reads a system register only; no memory effect.
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack)) };
    el == 0x8
}

fn overlaps(a: u64, a_end: u64, b: u64, b_end: u64) -> bool {
    a < b_end && b < a_end
}

/// Read the UART base and PSCI conduit from the untrusted device tree, keeping the QEMU
/// `virt` defaults for anything missing or unusable. Every tree access is bounds-checked by
/// `fdt`; a malformed tree leaves the fallbacks in place.
fn discover(tree_ptr: u64, image: u64, image_end: u64) -> Boot {
    let mut boot = Boot {
        uart: UART_FALLBACK,
        hypervisor_call: !current_el_is_hyp(),
    };
    let _ = (|| -> Result<(), fdt::Error> {
        if tree_ptr == 0 || tree_ptr % 8 != 0 {
            return Err(fdt::Error::Header);
        }
        // SAFETY: the boot protocol passes a readable device tree; its header is checked first.
        let len = fdt::claimed_size(unsafe { &*(tree_ptr as *const [u8; 8]) })? as u64;
        // SAFETY: as above; the length is bounded by `claimed_size`.
        let blob = unsafe { core::slice::from_raw_parts(tree_ptr as *const u8, len as usize) };
        let tree = fdt::Fdt::new(blob)?;
        let tree_end = tree_ptr + len;
        let mut uart: Option<u64> = None;
        let mut hvc: Option<bool> = None;
        tree.visit(|node| {
            if node.depth == 1 && node.name == b"psci" {
                hvc = Some(node.property(b"method")? == Some(b"hvc\0"));
            }
            // First identity-mapped PL011 with a sane, non-overlapping register base.
            if uart.is_none() && node.identity && node.compatible(b"arm,pl011")? {
                if let Some((base, _)) = node.reg(0)? {
                    if base != 0
                        && base % 4 == 0
                        && !overlaps(base, base + 0x1000, image, image_end)
                        && !overlaps(base, base + 0x1000, tree_ptr, tree_end)
                    {
                        uart = Some(base);
                    }
                }
            }
            Ok(())
        })?;
        if let Some(base) = uart {
            boot.uart = base;
        }
        if let Some(hvc) = hvc {
            boot.hypervisor_call = hvc;
        }
        Ok(())
    })();
    boot
}

fn uart_init(base: u64) {
    // SAFETY: `base` is a validated PL011 register block; device MMIO write.
    unsafe { ((base + UART_CR) as *mut u32).write_volatile(UART_CR_ENABLE) };
}

fn uart_put(base: u64, byte: u8) {
    // Bounded wait for room in the transmit FIFO, so a wedged UART cannot hang the boot.
    for _ in 0..1_000_000u32 {
        // SAFETY: reads the PL011 flag register; device MMIO read.
        let full = unsafe { ((base + UART_FR) as *const u32).read_volatile() } & UART_TXFF;
        if full == 0 {
            break;
        }
    }
    // SAFETY: writes the PL011 data register; device MMIO write.
    unsafe { ((base + UART_DR) as *mut u32).write_volatile(byte as u32) };
}

/// PSCI SYSTEM_OFF (or any id passed): does not return on success.
fn psci(function: u64, hypervisor_call: bool) -> ! {
    // SAFETY: PSCI call with no memory operands; SYSTEM_OFF does not return. x0 is clobbered
    // with any error status, which we do not read.
    unsafe {
        if hypervisor_call {
            asm!("hvc #0", inout("x0") function => _, clobber_abi("C"));
        } else {
            asm!("smc #0", inout("x0") function => _, clobber_abi("C"));
        }
    }
    // SYSTEM_OFF should never return; if it does (e.g. refused), trap into the vectors, which
    // PSCI-reset, so the whole reset path lives in one place.
    // SAFETY: `brk` raises a synchronous exception with no memory effect and never returns.
    unsafe { asm!("brk #0", options(noreturn)) }
}

#[no_mangle]
unsafe extern "C" fn start(image: u64, image_end: u64, tree_ptr: u64) -> ! {
    let boot = discover(tree_ptr, image, image_end);
    uart_init(boot.uart);
    for &byte in MARKER {
        uart_put(boot.uart, byte);
    }
    psci(PSCI_SYSTEM_OFF, boot.hypervisor_call)
}

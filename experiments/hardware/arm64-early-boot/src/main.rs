//! Generic AArch64 early-boot sign of life for the QEMU `virt` machine.
//!
//! The program runs as a bare-metal AArch64 Linux Image. The previous boot stage leaves a
//! flattened device tree pointer in x0. The program:
//!   * installs exception vectors that cleanly PSCI-reset on any fault, trying both PSCI
//!     conduits so a refused one cannot hang the reset,
//!   * sets up a stack and runs from either EL1 or EL2,
//!   * finds the PL011 UART from the device tree (`arm,pl011`); when the tree names no usable
//!     one it stops silently, writing to no guessed address,
//!   * writes exactly one boot marker line when a UART was found,
//!   * draws one fixed picture when the tree names a framebuffer that passes every check in
//!     `Screen::find`, and
//!   * powers the machine off with PSCI SYSTEM_OFF so the emulator exits cleanly.
//!
//! The device-tree parsing, UART-address validation and the validated [`Uart`] handle live in
//! the crate library so host `cargo test` can exercise them; this file is only the bare-metal
//! entry. Storage, interrupts and the MMU are not touched. The only memory written is this
//! program's own stack, the memory-mapped UART registers and the visible pixels of that
//! framebuffer. The image is linked at 0 but runs at its load address, so only PC-relative data
//! may be referenced.
#![cfg_attr(target_os = "none", no_std, no_main)]
#![deny(unsafe_op_in_unsafe_fn)]

// Host builds (`cargo test`, `cargo check` without the firmware target) only run the library
// tests; the image itself is built for aarch64-unknown-none-softfloat via tools/build.py.
#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("arm64-early-boot is a bare-metal image; build it with `tools/build.py --aarch64`.");
}

#[cfg(target_os = "none")]
mod firmware {
    use arm64_early_boot::{
        discover, fdt,
        map::{self, Kind, Map, Table},
        screen::Screen,
    };
    use core::arch::{asm, global_asm};

    /// The one line this program exists to print. "Baryon OS" is the product display name.
    const MARKER: &[u8] = b"Baryon OS AArch64 boot: OK\n";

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
    msr     tpidr_el0, xzr          // zero the reset-conduit attempt counter used by the vectors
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
    adrp    x1, __tables_end
    mov     x2, x19
    adrp    x3, __stack_start
    bl      start
.balign 2048
vectors:
.rept 16
    .balign 128
    // Any fault: PSCI SYSTEM_RESET. A refused conduit re-enters this same vector, so a
    // per-attempt counter in tpidr_el0 advances hvc -> smc -> give up instead of looping.
    mrs     x1, tpidr_el0
    add     x1, x1, #1
    msr     tpidr_el0, x1
    cmp     x1, #3
    b.hs    7f                      // both conduits already tried: stop rather than loop forever
    movz    w0, #0x8400, lsl #16
    movk    w0, #0x0009             // SYSTEM_RESET
    cmp     x1, #2
    b.eq    6f                      // second entry: hvc was refused, go straight to smc
    hvc     #0                      // first entry: try hvc; on return (refused) fall through to smc
6:  smc     #0
7:  b       .
.endr
"#
    );

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        // SAFETY: `brk` raises a synchronous exception with no memory effect; the vectors
        // PSCI-reset and never return, so the single reset path lives in the vectors alone.
        unsafe { asm!("brk #0", options(noreturn)) }
    }

    /// True at EL2. `CurrentEL` holds the exception level in bits [3:2]; EL2 encodes as 0b1000.
    fn current_el_is_hyp() -> bool {
        let el: u64;
        // SAFETY: reads a system register only; no memory effect.
        unsafe { asm!("mrs {}, CurrentEL", out(reg) el, options(nomem, nostack)) };
        el == 0x8
    }

    /// Turn the raw device-tree pointer into a bounded slice, or an empty one when the pointer
    /// or header is unusable. Also returns the blob's physical range to keep clear of the UART.
    ///
    /// # Safety
    /// `tree_ptr` must be the value the boot protocol left in `x0`: either null, or the address of
    /// a device-tree blob readable for the length its header claims (at most `fdt::MAX_BLOB`). The
    /// function dereferences `tree_ptr` to read that header and span, so a non-null pointer that
    /// does not satisfy this is undefined behaviour. Null and misaligned pointers are rejected
    /// here and need no guarantee from the caller.
    unsafe fn read_blob(tree_ptr: u64) -> (&'static [u8], (u64, u64)) {
        if tree_ptr == 0 || tree_ptr % 8 != 0 {
            return (&[], (0, 0));
        }
        // SAFETY: the caller's contract guarantees a readable device tree at `tree_ptr`; the first
        // eight bytes are its header, which `claimed_size` validates before the span is trusted.
        let head = unsafe { &*(tree_ptr as *const [u8; 8]) };
        let len = match fdt::claimed_size(head) {
            Ok(len) => len as u64,
            Err(_) => return (&[], (0, 0)),
        };
        // SAFETY: as above; `claimed_size` bounded the length to at most `fdt::MAX_BLOB`, and the
        // caller guarantees that whole span is readable.
        let blob = unsafe { core::slice::from_raw_parts(tree_ptr as *const u8, len as usize) };
        (blob, (tree_ptr, tree_ptr + len))
    }

    /// PSCI call: tries the chosen conduit, then the other if it returns (a refused call),
    /// before trapping into the vectors, so a wrong conduit cannot silently hang.
    fn psci(function: u64, hypervisor_call: bool) -> ! {
        // SAFETY: PSCI call with no memory operands; SYSTEM_OFF does not return on success. x0
        // is clobbered with any error status, which we do not read. A conduit that faults (not
        // returns) hands control to the vectors instead of the next line.
        unsafe {
            if hypervisor_call {
                asm!("hvc #0", inout("x0") function => _, clobber_abi("C"));
                asm!("smc #0", inout("x0") function => _, clobber_abi("C"));
            } else {
                asm!("smc #0", inout("x0") function => _, clobber_abi("C"));
                asm!("hvc #0", inout("x0") function => _, clobber_abi("C"));
            }
        }
        // SAFETY: `brk` raises a synchronous exception with no memory effect and never returns;
        // the vectors reset, so the whole reset path lives in one place.
        unsafe { asm!("brk #0", options(noreturn)) }
    }

    /// Turn on the caches with an identity map of this image and the picture, and nothing else.
    /// When that cannot be done, translation stays off: drawing still works, only slowly.
    ///
    /// # Safety
    /// Translation is off and this is the only running processor. `image..stack` holds this code,
    /// `stack..image_end` its stack and then `map::TABLES` unused pages, all page-aligned. The
    /// caller uses nothing outside the image and `picture` from here on.
    unsafe fn map_memory(image: u64, stack: u64, image_end: u64, picture: (u64, u64)) {
        let el2 = current_el_is_hyp();
        if el2 {
            let control: u64;
            // SAFETY: reads a system register that exists at EL2; no memory effect.
            unsafe { asm!("mrs {}, hcr_el2", out(reg) control, options(nomem, nostack)) };
            if control >> 34 & 1 == 1 {
                return; // host mode (E2H) lays out the registers below in another way
            }
        }
        let base = image_end - map::TABLES as u64 * map::PAGE;
        for at in (base..image_end).step_by(16) {
            // SAFETY: cache maintenance on this image's own unused pages.
            unsafe { asm!("dc civac, {}", in(reg) at) };
        }
        // SAFETY: a barrier; no older line can cover the tables after it.
        unsafe { asm!("dsb sy") };
        for at in (base..image_end).step_by(8) {
            // SAFETY: aligned and inside those pages.
            unsafe { (at as *mut u64).write_volatile(0) };
        }
        // SAFETY: page-aligned, zeroed just now, and per the contract used by nothing else.
        let tables = unsafe { &mut *(base as *mut [Table; map::TABLES]) };
        let mut map = Map::new(tables, base, el2);
        if map.add(image, stack, Kind::Code).is_none()
            || map.add(stack, image_end, Kind::Data).is_none()
            || map.add(picture.0, picture.1, Kind::Picture).is_none()
        {
            return;
        }
        let size: u64;
        // SAFETY: reads a system register only; no memory effect.
        unsafe { asm!("mrs {}, id_aa64mmfr0_el1", out(reg) size, options(nomem, nostack)) };
        let size = (size & 0xF).min(5); // physical address size; at most 48 bits
        let walk = 25 | 1 << 8 | 1 << 10 | 3 << 12; // 39-bit addresses, 4 KiB pages, cached walks
                                                    // SAFETY: the map names all memory used from here on, at unchanged addresses. The control
                                                    // registers are written whole, so nothing the firmware left decides how it is read.
        unsafe {
            if el2 {
                asm!(
                    "dsb sy", "msr mair_el2, {mair}", "msr tcr_el2, {tcr}",
                    "msr ttbr0_el2, {root}", "isb",
                    "tlbi alle2", "ic iallu", "dsb sy", "isb",
                    "msr sctlr_el2, {on}", "isb",
                    mair = in(reg) map::ATTRIBUTES,
                    tcr = in(reg) walk | size << 16 | 1 << 23 | 1u64 << 31,
                    root = in(reg) base,
                    on = in(reg) 0x30C5_0830u64 | 0x1005, // reserved ones; I, C and M
                );
            } else {
                asm!(
                    "dsb sy", "msr mair_el1, {mair}", "msr tcr_el1, {tcr}",
                    "msr ttbr0_el1, {root}", "isb",
                    "tlbi vmalle1", "ic iallu", "dsb sy", "isb",
                    "msr sctlr_el1, {on}", "isb",
                    mair = in(reg) map::ATTRIBUTES,
                    tcr = in(reg) walk | 1 << 23 | size << 32,
                    root = in(reg) base,
                    on = in(reg) 0x30D0_0800u64 | 0x1005, // reserved ones; I, C and M
                );
            }
        }
    }

    #[no_mangle]
    unsafe extern "C" fn start(image: u64, image_end: u64, tree_ptr: u64, stack: u64) -> ! {
        // SAFETY: `tree_ptr` is x0 exactly as the previous boot stage left it -- null or a readable
        // DTB per the AArch64 Linux Image boot protocol -- which is `read_blob`'s precondition; it
        // validates the header and bounds the span before returning any slice.
        let (blob, tree) = unsafe { read_blob(tree_ptr) };
        let found = discover(blob, (image, image_end), tree);
        if let Some(uart) = found.uart {
            uart.init();
            for &byte in MARKER {
                uart.put(byte);
            }
        }
        // SAFETY: the boot stage handed over this tree for this machine, the MMU is off, and the
        // two ranges are the linker's image bounds and the blob that was just read.
        if let Some(screen) = unsafe { Screen::find(blob, (image, image_end), tree) } {
            for at in screen.lines() {
                // SAFETY: cache maintenance on the validated buffer: no stale dirty line may be
                // written back over the pixels, which bypass the cache.
                unsafe { asm!("dc civac, {}", in(reg) at) };
            }
            // SAFETY: a barrier; it orders the eviction before the pixels.
            unsafe { asm!("dsb sy") };
            // SAFETY: the bounds come from the linker script, the boot protocol starts one
            // processor with translation off, and the tree and the UART are not used again.
            unsafe { map_memory(image, stack, image_end, screen.range()) };
            screen.sign_of_life();
            // SAFETY: a barrier; the pixels reach memory before the power-off call.
            unsafe { asm!("dsb sy") };
        }
        let hypervisor_call = found
            .hypervisor_call
            .unwrap_or_else(|| !current_el_is_hyp());
        psci(PSCI_SYSTEM_OFF, hypervisor_call)
    }
}

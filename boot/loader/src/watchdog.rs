//! The TCO timer of the ICH9 chipset (Intel 316972, 13.9 and 10.1.75), made
//! ready for the kernel (ADR-AUTOMATIC-RESET-20261222). The timer itself needs
//! only ports. Whether it may reset the machine is a bit in chipset memory,
//! which the loader can still reach without a mapping of its own.
use core::arch::asm;

/// Function 0 of device 31 on bus 0.
const LPC: u32 = 0x8000_f800;
const ICH9: u32 = 0x2918_8086;
const PM_BASE: u32 = 0x40;
const ACPI_CONTROL: u32 = 0x44;
const ROOT_COMPLEX_BASE: u32 = 0xf0;
const GENERAL_CONTROL: u64 = 0x3410;
const NO_REBOOT: u32 = 1 << 5;
const TCO: u16 = 0x60;
const TCO_CONTROL: u16 = 8;
const HALT: u16 = 1 << 11;

fn config(register: u32) -> u32 {
    let value;
    // SAFETY: Mechanism 1 in boot services on one CPU; reads of a fixed
    // chipset function have no side effect.
    unsafe {
        asm!("out dx, eax", in("dx") 0xcf8u16, in("eax") LPC | register, options(nomem, nostack));
        asm!("in eax, dx", in("dx") 0xcfcu16, out("eax") value, options(nomem, nostack));
    }
    value
}

/// The stopped timer's first port, or `None` when it cannot reset this machine.
pub fn prepare() -> Option<u16> {
    let (pm, root) = (config(PM_BASE), config(ROOT_COMPLEX_BASE));
    if config(0) != ICH9 || config(ACPI_CONTROL) & (1 << 7) == 0 || root & 1 == 0 {
        return None;
    }
    let port = (pm & 0xff80) as u16 + TCO;
    let control = (u64::from(root & 0xffff_c000) + GENERAL_CONTROL) as *mut u32;
    // SAFETY: The identified ICH9 decodes both ranges, as their enable bits
    // say. The registers belong to nobody else in boot services, and only the
    // timer's halt bit and the reboot permission change.
    unsafe {
        let mut state: u16;
        asm!("in ax, dx", in("dx") port + TCO_CONTROL, out("ax") state, options(nomem, nostack));
        // The chipset has the ports, but nothing answers there.
        if state == u16::MAX {
            return None;
        }
        state |= HALT;
        asm!("out dx, ax", in("dx") port + TCO_CONTROL, in("ax") state, options(nomem, nostack));
        control.write_volatile(control.read_volatile() & !NO_REBOOT);
        (control.read_volatile() & NO_REBOOT == 0).then_some(port)
    }
}

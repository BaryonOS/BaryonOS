//! Milliseconds from the time-stamp counter, measured against the PIT or from CPUID. For profiles with
//! one CPU and IF=0, where no timer interrupt counts.
use core::{arch::asm, hint::spin_loop};

pub fn rdtsc() -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: RDTSC only reads the time-stamp counter into EDX:EAX.
    unsafe { asm!("rdtsc", out("eax") low, out("edx") high, options(nomem, nostack)) };
    u64::from(high) << 32 | u64::from(low)
}

fn inb(port: u16) -> u8 {
    let value: u8;
    // SAFETY: CPL0 IF=0 access to the PIT/port-B timer ports only; the profiles
    // with this module have no other PIT user (compile_error in main.rs).
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack)) };
    value
}

fn outb(port: u16, value: u8) {
    // SAFETY: Same exclusive PIT/port-B contract as `inb`.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack)) };
}

/// One-shot PIT channel 2 wait (the native-smp profile has its own calibration).
/// A spin bound turns a missing PIT into a failure instead of a hang.
fn wait_us(us: u32) -> bool {
    let ticks = (u64::from(us) * 1_193_182)
        .div_ceil(1_000_000)
        .clamp(2, 0xffff) as u16;
    let control = inb(0x61) & 0x0c;
    outb(0x61, control);
    outb(0x43, 0xb0);
    outb(0x42, ticks as u8);
    outb(0x42, (ticks >> 8) as u8);
    if inb(0x61) & 0x20 != 0 {
        return false;
    }
    outb(0x61, control | 0x01);
    let expired = (0..20_000_000u32).any(|_| {
        spin_loop();
        inb(0x61) & 0x20 != 0
    });
    outb(0x61, control);
    expired
}

#[derive(Clone, Copy)]
pub struct Clock {
    pub per_ms: u64,
}

impl Clock {
    /// Keep the measured rate when available. Without a PIT, never guess a crystal frequency.
    pub fn calibrate() -> Option<Self> {
        Self::measured().or_else(|| {
            use core::arch::x86_64::__cpuid;
            if __cpuid(0).eax < 0x15 {
                return None;
            }
            let rate = __cpuid(0x15);
            let per_ms = kernel_core::tsc_ticks_per_ms(rate.eax, rate.ebx, rate.ecx)?;
            Some(Self { per_ms })
        })
    }

    /// Minimum of ten 10 ms PIT samples: delays only lengthen a sample.
    fn measured() -> Option<Self> {
        let mut per_ms = u64::MAX;
        for _ in 0..10 {
            let start = rdtsc();
            if !wait_us(10_000) {
                return None;
            }
            per_ms = per_ms.min(rdtsc().wrapping_sub(start) / 10);
        }
        Some(Self {
            per_ms: per_ms.max(1),
        })
    }

    /// Milliseconds since the counter started.
    #[cfg(feature = "native-nvme-probe")]
    pub fn now(self) -> u64 {
        rdtsc() / self.per_ms
    }
}

//! Milliseconds from the time-stamp counter, measured against the PIT or from CPUID. For profiles with
//! one CPU and IF=0, where no timer interrupt counts.
use core::{
    arch::asm,
    hint::spin_loop,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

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
/// A bound turns a missing PIT into a failure instead of a hang: 1.4 s at 6 GHz.
fn wait_us(us: u32) -> bool {
    const LIMIT: u64 = 1 << 33;
    let start = rdtsc();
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
    let expired = loop {
        if inb(0x61) & 0x20 != 0 {
            break true;
        }
        if rdtsc().wrapping_sub(start) > LIMIT {
            break false;
        }
        spin_loop();
    };
    outb(0x61, control);
    expired
}

#[derive(Clone, Copy)]
pub struct Clock {
    pub per_ms: u64,
}

impl Clock {
    /// Keep the measured rate when available. Without a PIT, never guess a crystal frequency.
    /// Measured once: the drivers of USB and NVMe both ask, and it takes 100 ms.
    pub fn calibrate() -> Option<Self> {
        static KNOWN: AtomicU64 = AtomicU64::new(0);
        let per_ms = KNOWN.load(Relaxed);
        if per_ms != 0 {
            return Some(Self { per_ms });
        }
        let found = Self::measured().or_else(Self::told);
        #[cfg(feature = "second-clock")]
        let found = found.or_else(Self::by_power_timer);
        KNOWN.store(found?.per_ms, Relaxed);
        found
    }

    /// What the processor says about itself. Many leave it out.
    pub fn told() -> Option<Self> {
        use core::arch::x86_64::__cpuid;
        if __cpuid(0).eax < 0x15 {
            return None;
        }
        let rate = __cpuid(0x15);
        let per_ms = kernel_core::tsc_ticks_per_ms(rate.eax, rate.ebx, rate.ecx)?;
        Some(Self { per_ms })
    }

    /// Against the power management timer of ACPI, over 50 ms.
    #[cfg(feature = "second-clock")]
    pub fn by_power_timer() -> Option<Self> {
        use boot_protocol::pm_timer::{port, HZ, MASK};
        const STEPS: u32 = (HZ / 20) as u32;
        /// Cycles for 50 ms, and for the first step: 0.7 s and 11 ms at 6 GHz.
        const LIMIT: u64 = 1 << 32;
        const FIRST: u64 = 1 << 26;
        let port = port(super::power::fadt())?;
        let read = || {
            let value: u32;
            // SAFETY: CPL0 read of the counter that the FADT names; reading changes nothing.
            unsafe { asm!("in eax, dx", in("dx") port, out("eax") value, options(nomem, nostack)) };
            value & MASK
        };
        let (start, first) = (rdtsc(), read());
        loop {
            let steps = read().wrapping_sub(first) & MASK;
            let cycles = rdtsc().wrapping_sub(start);
            if steps >= STEPS {
                let per_ms = u128::from(cycles) * u128::from(HZ) / (u128::from(steps) * 1000);
                return Some(Self {
                    per_ms: per_ms as u64,
                });
            }
            if cycles > LIMIT || steps == 0 && cycles > FIRST {
                return None;
            }
            spin_loop();
        }
    }

    /// Minimum of ten 10 ms PIT samples: delays only lengthen a sample.
    pub fn measured() -> Option<Self> {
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

    /// Microseconds since the counter started.
    #[cfg(feature = "native-hda")]
    pub fn now_us(self) -> u64 {
        let cycles = rdtsc();
        cycles / self.per_ms * 1_000 + cycles % self.per_ms * 1_000 / self.per_ms
    }

    /// Milliseconds since the counter started.
    #[cfg(any(feature = "nvme-disk", feature = "native-xhci-probe"))]
    pub fn now(self) -> u64 {
        rdtsc() / self.per_ms
    }
}

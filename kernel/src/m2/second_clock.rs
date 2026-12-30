//! The second clock: the timer of this processor's own interrupt controller, for a computer
//! whose timer chip gives no interrupts (#2287). Its interrupt only wakes; how many ticks
//! passed comes from the time stamp counter (`kernel_core::second_clock`). A device that
//! writes to memory can send the same interrupt, and then only wakes the kernel too early. One
//! that never stops sending takes the turns of all processes; that needs the interrupt
//! remapping of issue 1857.
//!
//! One processor, IF=0 in every function here. Off, all of it does nothing.
//!
//! Sleep (S3) clears the registers and can set the counter to zero. The product has no sleep
//! yet; whoever adds it must start this clock again after the wake.
use super::{
    arch,
    clock::{rdtsc, Clock},
    paging::{self, Paging},
    FRAME_COUNT,
};
use core::arch::{asm, x86_64::__cpuid};
use kernel_core::{second_clock::Ticks, Frames};

const CONFIRM: u32 = 0xb0;
const SPURIOUS: u32 = 0xf0;
const IN_SERVICE: u32 = 0x100;
const TIMER: u32 = 0x320;
const START_COUNT: u32 = 0x380;
const COUNT: u32 = 0x390;
const DIVIDE: u32 = 0x3e0;
const MASKED: u32 = 1 << 16;
/// The first vector above the priority of `arch::hold_message_interrupts`. The gates of all
/// sixteen lead to the clock, so the vector does not matter for what happens.
const VECTOR: u32 = 0xf0;

struct SecondClock {
    /// The registers are processor registers, not memory.
    x2: bool,
    ticks: Ticks,
    /// Steps of the timer in one tick.
    per_tick: u32,
    #[cfg(feature = "test-window-session-net-second-clock")]
    false_wakes: u64,
    /// The time of the kernel in the last report.
    #[cfg(feature = "test-window-session-net-second-clock")]
    reported: u64,
}
static mut CLOCK: Option<SecondClock> = None;

fn msr(register: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: CPL0 read of IA32_APIC_BASE or of a controller register in x2APIC mode.
    unsafe {
        asm!("rdmsr", in("ecx") register, out("eax") low, out("edx") high, options(nomem, nostack))
    };
    u64::from(high) << 32 | u64::from(low)
}
fn read(x2: bool, register: u32) -> u32 {
    if x2 {
        return msr(0x800 + (register >> 4)) as u32;
    }
    // SAFETY: Aligned register in the page that `start` mapped uncached; no other user.
    unsafe { ((paging::LOCAL_MMIO + u64::from(register)) as *const u32).read_volatile() }
}
fn write(x2: bool, register: u32, value: u32) {
    // SAFETY: As in `read`. The registers that this module writes concern only the
    // interrupts of this processor, never memory.
    unsafe {
        if x2 {
            asm!("wrmsr", in("ecx") 0x800 + (register >> 4), in("eax") value, in("edx") 0,
                options(nostack));
        } else {
            ((paging::LOCAL_MMIO + u64::from(register)) as *mut u32).write_volatile(value);
        }
    }
}

/// Confirms every interrupt from vector `first` that is in service, so that none holds back
/// the timer. A spurious one is not in service and must not be confirmed.
fn confirm(x2: bool, first: u32) {
    // No more than one of each priority can be in service.
    for _ in 0..16 {
        if (first / 32..8).all(|part| read(x2, IN_SERVICE + part * 16) == 0) {
            return;
        }
        write(x2, CONFIRM, 0);
    }
}

/// Starts the second clock, or says why there is none. The caller has turned the lines of
/// the timer chip's controller off, and afterwards checks that ticks come.
pub fn start(
    frames: &mut Frames<FRAME_COUNT>,
    kernel: &mut Paging,
    entry: u64,
) -> Result<(), &'static [u8]> {
    // The counter runs at a constant rate, and the timer goes on while the processor waits:
    // one that stops then would never wake it again.
    let steady = __cpuid(0x8000_0000).eax >= 0x8000_0007
        && __cpuid(0x8000_0007).edx & 1 << 8 != 0
        && __cpuid(0).eax >= 6
        && __cpuid(6).eax & 1 << 2 != 0;
    if !steady && !cfg!(feature = "test-window-session-net-second-clock") {
        return Err(b"NO_CLOCK_TICK");
    }
    let speed = |clock: Option<Clock>| clock.map(|clock| clock.per_ms);
    let measured = [
        Clock::measured(),
        Clock::by_power_timer(),
        // Once more: a pause of the whole computer would give a wrong speed.
        Clock::by_power_timer(),
    ]
    .map(speed);
    let told = speed(Clock::told());
    let per_ms = kernel_core::second_clock::agreed(told, &measured).map_err(|refused| {
        use kernel_core::second_clock::Refused;
        match refused {
            Refused::Unknown => b"NO_CLOCK_SPEED".as_slice(),
            Refused::Disagree => b"CLOCKS_DISAGREE",
        }
    })?;

    #[cfg(feature = "test-window-session-net-second-clock")]
    if __cpuid(1).ecx & 1 << 21 != 0 {
        let on = msr(0x1b) | 1 << 10;
        // SAFETY: The controller is on, and this processor has the mode in which its registers
        // are processor registers. Firmware of a virtual machine leaves that to the kernel.
        unsafe {
            asm!("wrmsr", in("ecx") 0x1b, in("eax") on as u32, in("edx") (on >> 32) as u32,
                options(nostack));
        }
    }
    let base = msr(0x1b);
    if base & 1 << 11 == 0 {
        return Err(b"NO_CLOCK_CONTROLLER");
    }
    let x2 = base & 1 << 10 != 0;
    if !x2 {
        kernel
            .map_native_device(frames, paging::LOCAL_MMIO, base & 0x000f_ffff_ffff_f000)
            .map_err(|_| b"NO_CLOCK_REGISTERS".as_slice())?;
    }
    for vector in 0xf0..=0xff {
        arch::user_gate(vector, entry, false);
    }
    write(x2, TIMER, MASKED | VECTOR);
    // On, with the last vector for an interrupt that went away before it was taken.
    write(x2, SPURIOUS, 0x1ff);
    confirm(x2, 0);
    // One step in sixteen of its clock.
    write(x2, DIVIDE, 3);
    let mut ticks = Ticks::new(rdtsc(), per_ms).ok_or(b"NO_CLOCK_SPEED".as_slice())?;
    // The lowest of five: a pause only makes one longer, and too few steps only wake early.
    let per_tick = [(); 5]
        .map(|()| {
            write(x2, START_COUNT, u32::MAX);
            let start = rdtsc();
            while rdtsc().wrapping_sub(start) < ticks.period() {
                core::hint::spin_loop();
            }
            u32::MAX - read(x2, COUNT)
        })
        .into_iter()
        .fold(u32::MAX, u32::min);
    if per_tick < 64 {
        return Err(b"NO_CLOCK_TICK");
    }
    write(x2, TIMER, VECTOR);
    ticks.take(rdtsc());
    write(x2, START_COUNT, ticks.wait(rdtsc(), per_tick));
    // SAFETY: IF=0 on the only processor, before the first process; no reference is live.
    unsafe {
        core::ptr::addr_of_mut!(CLOCK).write(Some(SecondClock {
            x2,
            ticks,
            per_tick,
            #[cfg(feature = "test-window-session-net-second-clock")]
            false_wakes: 0,
            #[cfg(feature = "test-window-session-net-second-clock")]
            reported: 0,
        }));
    }
    Ok(())
}

/// After each interrupt of the clock, or when the wait for one ended: the ticks that passed.
/// Without the second clock those are the `interrupts` of the timer chip.
pub fn ticks(interrupts: u64) -> u64 {
    // SAFETY: IF=0 on the only processor. The entry of the interrupt does not touch this, and
    // no other function keeps a reference.
    let Some(clock) = (unsafe { &mut *core::ptr::addr_of_mut!(CLOCK) }) else {
        return interrupts;
    };
    confirm(clock.x2, VECTOR);
    let now = rdtsc();
    let ticks = clock.ticks.take(now);
    write(clock.x2, START_COUNT, clock.ticks.wait(now, clock.per_tick));
    #[cfg(feature = "test-window-session-net-second-clock")]
    {
        clock.false_wakes += u64::from(ticks == 0);
    }
    ticks
}

/// After each tick one more interrupt, of another vector than that of the timer, as a device
/// could send it. Every ten seconds the time of the kernel goes to the runner, which compares
/// it with its own clock, with the number of wakes that brought no tick.
#[cfg(feature = "test-window-session-net-second-clock")]
pub fn report(kernel: u64) {
    use crate::serial;
    // SAFETY: As in `ticks`; the caller holds no reference.
    let Some(clock) = (unsafe { &mut *core::ptr::addr_of_mut!(CLOCK) }) else {
        return;
    };
    const SEND: u32 = 0x300;
    /// To this processor itself.
    const SELF: u32 = 0x4_4000;
    write(clock.x2, SEND, SELF | 0xf7);
    if kernel / 1000 == clock.reported / 1000 {
        return;
    }
    clock.reported = kernel;
    let mut line = [b'0'; 41];
    line[20] = b':';
    for (mut value, end) in [(kernel, 20), (clock.false_wakes, 41)] {
        for digit in line[end - 20..end].iter_mut().rev() {
            *digit = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }
    serial::write(b"TEST:SECOND_CLOCK:");
    serial::write(&line);
    serial::write(b"\n");
}

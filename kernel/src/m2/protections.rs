//! Reads what the processor says about its own protections and prints the plan that follows from
//! it (`kernel_core::protections`). It changes nothing: no measure is on because of this.

use crate::serial;
use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count};
use kernel_core::protections::{plan, Answer, Maker, Processor, LEAKS};

fn register(at: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: ring 0; the callers ask only for registers that this processor says it has.
    unsafe {
        asm!("rdmsr", in("ecx") at, out("eax") low, out("edx") high, options(nomem, nostack));
    }
    u64::from(high) << 32 | u64::from(low)
}

fn microcode(maker: Maker) -> u32 {
    const REVISION: u32 = 0x8B;
    match maker {
        Maker::Intel => {
            // SAFETY: Intel SDM: write zero, CPUID leaf 1, then the high half is the revision.
            unsafe {
                asm!("wrmsr", in("ecx") REVISION, in("eax") 0, in("edx") 0, options(nomem, nostack));
            }
            __cpuid(1);
            (register(REVISION) >> 32) as u32
        }
        Maker::Amd => register(REVISION) as u32,
        Maker::Other => 0,
    }
}

fn read() -> (Processor, bool) {
    let zero = __cpuid(0);
    let (one, leaf) = (__cpuid(1), |at: u32| {
        let last = __cpuid(at & 0x8000_0000).eax;
        (at <= last).then(|| __cpuid_count(at, 0))
    });
    let maker = match [zero.ebx, zero.edx, zero.ecx].map(u32::to_le_bytes) {
        [a, b, c] if [&a, &b, &c] == [b"Genu", b"ineI", b"ntel"] => Maker::Intel,
        [a, b, c] if [&a, &b, &c] == [b"Auth", b"enti", b"cAMD"] => Maker::Amd,
        _ => Maker::Other,
    };
    let base = one.eax >> 8 & 0xF;
    let wide = if matches!(base, 6 | 0xF) {
        one.eax >> 12 & 0xF0
    } else {
        0
    };
    let seven = leaf(7);
    let features = seven.map_or([0, 0], |l| [l.ebx, l.edx]);
    let extended = leaf(0x8000_0021);
    let control: u64;
    // SAFETY: reads CR4 in ring 0.
    unsafe { asm!("mov {}, cr4", out(reg) control, options(nomem, nostack)) };
    let processor = Processor {
        maker,
        family: (base + if base == 0xF { one.eax >> 20 & 0xFF } else { 0 }) as u8,
        model: (wide | one.eax >> 4 & 0xF) as u8,
        stepping: (one.eax & 0xF) as u8,
        microcode: microcode(maker),
        features,
        controls: seven
            .filter(|l| l.eax >= 2)
            .map_or(0, |_| __cpuid_count(7, 2).edx),
        barriers: leaf(0x8000_0008).map_or(0, |l| l.ebx),
        extended: extended.map_or([0, 0], |l| [l.eax, l.ecx]),
        capabilities: if features[1] & 1 << 29 != 0 {
            register(0x10A)
        } else {
            0
        },
        vectors: control & 1 << 18 != 0,
    };
    (processor, one.ecx & 1 << 31 != 0)
}

/// One line with the processor, then one for each kind of answer with the leaks it holds for.
pub fn report() {
    let (p, guest) = read();
    serial::write(match p.maker {
        Maker::Intel => b"CPU:INTEL\n",
        Maker::Amd => b"CPU:AMD\n",
        Maker::Other => b"CPU:OTHER\n",
    });
    let version = [p.family, p.model, p.stepping].map(u64::from);
    serial::hex(
        b"CPU:VERSION:",
        version[0] << 16 | version[1] << 8 | version[2],
    );
    serial::hex(b"CPU:MICROCODE:", u64::from(p.microcode));
    if guest {
        // The answers are then those of the host, not of the computer.
        serial::write(b"CPU:GUEST\n");
    }
    let plan = plan(&p);
    for (answer, label) in [
        (Answer::NotOpen, &b"CPU:NOT_OPEN"[..]),
        (Answer::Closed, b"CPU:CLOSED"),
        (Answer::Measure, b"CPU:MEASURE_NOT_ON"),
        (Answer::Microcode, b"CPU:MICROCODE_TOO_OLD"),
        (Answer::Tables, b"CPU:NEEDS_TABLES"),
        (Answer::Limit, b"CPU:LIMIT"),
        (Answer::Unknown, b"CPU:UNKNOWN"),
    ] {
        if plan.contains(&answer) {
            serial::write(label);
            for (name, _) in LEAKS.iter().zip(&plan).filter(|(_, a)| **a == answer) {
                serial::write(b":");
                serial::write(name.as_bytes());
            }
            serial::write(b"\n");
        }
    }
}

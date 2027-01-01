//! What a processor says about its own protections, and what the kernel then has to do.
//!
//! One pure function decides, so host tests can feed it processors that nobody here has. No
//! answer counts as open. Under a hypervisor the plan is only what the host reports. Bits:
//! Intel's list of CPUID and architectural MSRs (version 8.0), Linux `cpufeatures.h`,
//! `scattered.c` and `msr-index.h`; models: the tables in Linux
//! `cpu/common.c` and `cpu/amd.c`, compared on 1 January 2027 with versions 7.0 to 7.2.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Maker {
    Intel,
    Amd,
    #[default]
    Other,
}

/// The raw answers. A leaf or register that the processor does not have is zero.
#[derive(Clone, Copy, Default)]
pub struct Processor {
    pub maker: Maker,
    pub family: u8,
    pub model: u8,
    pub stepping: u8,
    pub microcode: u32,
    /// CPUID 7.0: EBX, EDX.
    pub features: [u32; 2],
    /// CPUID 7.2 EDX.
    pub controls: u32,
    /// CPUID 8000_0008h EBX.
    pub barriers: u32,
    /// CPUID 8000_0021h: EAX, ECX.
    pub extended: [u32; 2],
    /// IA32_ARCH_CAPABILITIES, only where CPUID 7.0 EDX bit 29 says that it exists.
    pub capabilities: u64,
    /// Programs can use the wide vector registers (CR4.OSXSAVE).
    pub vectors: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// The processor says so, or its maker does for this model.
    NotOpen,
    /// Open, but programs cannot reach it here.
    Closed,
    /// The kernel can take the measure that the maker prescribes.
    Measure,
    /// The measure needs newer microcode.
    Microcode,
    /// The measure is a set of page tables of its own for programs.
    Tables,
    /// A part stays open: this kernel has no measure for it.
    Limit,
    /// A maker that this table does not know.
    Unknown,
}
use Answer::*;

pub const LEAKS: [&str; 12] = [
    "KERNEL_MEMORY",
    "BUFFERS",
    "BETWEEN_PROGRAMS",
    "KERNEL_BRANCHES",
    "BRANCH_HISTORY",
    "RETURNS",
    "TARGETS_IN_LINE",
    "STORE_BYPASS",
    "VECTOR_REGISTERS",
    "RANDOM_NUMBERS",
    "DIVISION",
    "LFENCE",
];
pub type Plan = [Answer; LEAKS.len()];

/// A measure waits for newer microcode, or nobody knows: the person gets one notice.
pub fn notice(plan: &Plan) -> bool {
    plan.iter()
        .any(|answer| matches!(answer, Microcode | Unknown))
}

/// Programs may be able to read the kernel's memory: no installation that stays.
pub fn kernel_memory_open(plan: &Plan) -> bool {
    plan[0] != NotOpen
}

const fn bit(value: u32, at: u32) -> bool {
    value >> at & 1 == 1
}
fn when(measure: bool) -> Answer {
    if measure {
        Measure
    } else {
        Microcode
    }
}

/// Core models of before the ones with RFDS or ITS, by CPUID model number.
const OLDER_CORE: [u8; 15] = [
    0x2A, 0x2D, 0x3A, 0x3E, 0x3C, 0x3F, 0x45, 0x46, 0x3D, 0x47, 0x4F, 0x56, 0x4E, 0x5E, 0x66,
];
/// Later Core models that are not open to RFDS and do not always say so.
const NO_RFDS: [u8; 12] = [
    0x55, 0x8E, 0x9E, 0xA5, 0xA6, 0x6A, 0x6C, 0x7D, 0x7E, 0xA7, 0x8C, 0x8D,
];
/// Small cores without ITS.
const NO_ITS_SMALL: [u8; 7] = [0x5C, 0x5F, 0x7A, 0x86, 0x96, 0x9C, 0x8A];
const SRBDS: [u8; 17] = [
    0x3A, 0x3C, 0x45, 0x46, 0x47, 0x3D, 0x4E, 0x5E, 0x8E, 0x9E, 0x7E, 0xA5, 0xA6, 0x8A, 0x96, 0x9C,
    0xA7,
];
/// AMD family 19h: (model, stepping, first microcode whose VERW clears the buffers).
const VERW_CLEARS: [(u8, u8, u32); 16] = [
    (0x01, 1, 0x0A00_11D7),
    (0x01, 2, 0x0A00_123B),
    (0x08, 2, 0x0A00_820D),
    (0x11, 1, 0x0A10_114C),
    (0x11, 2, 0x0A10_124C),
    (0x18, 1, 0x0A10_8109),
    (0x21, 0, 0x0A20_102E),
    (0x21, 2, 0x0A20_1211),
    (0x44, 1, 0x0A40_4108),
    (0x50, 0, 0x0A50_0012),
    (0x61, 2, 0x0A60_120A),
    (0x74, 1, 0x0A70_4108),
    (0x75, 2, 0x0A70_5208),
    (0x78, 0, 0x0A70_8008),
    (0x7C, 0, 0x0A70_C008),
    (0xA0, 2, 0x0AA0_0216),
];

pub fn plan(p: &Processor) -> Plan {
    let mut plan = match p.maker {
        Maker::Intel => intel(p),
        Maker::Amd => amd(p),
        Maker::Other => [Unknown; LEAKS.len()],
    };
    if !p.vectors {
        plan[8] = Closed;
    }
    plan
}

fn intel(p: &Processor) -> Plan {
    let [ebx, edx] = p.features;
    let says = |at: u32| p.capabilities >> at & 1 == 1;
    let core = p.family == 6;
    let (branches, clears) = (bit(edx, 26), bit(edx, 10));
    let mds = !says(5);
    let taa = !says(8) && (bit(ebx, 11) || says(7));
    let mmio = !(says(13) && says(14) && says(15));
    let older = core && (OLDER_CORE.contains(&p.model) || NO_RFDS.contains(&p.model));
    let rfds = !says(27) && (says(28) || !older);
    let buffers = if !(mds || taa || mmio || rfds) {
        NotOpen
    } else {
        when(
            (clears || !(mds || taa))
                && (!mmio || says(17) || mds && clears)
                && (!rfds || says(28)),
        )
    };
    let no_its = says(62)
        || bit(p.controls, 4)
        || core
            && (OLDER_CORE.contains(&p.model)
                || NO_ITS_SMALL.contains(&p.model)
                || matches!(
                    (p.model, p.stepping),
                    (0x55, ..=5) | (0x8E, ..=0xB) | (0x9E, ..=0xC)
                ));
    [
        if says(0) { NotOpen } else { Tables },
        buffers,
        when(branches),
        when(branches || says(1)),
        // The sequence that clears the history needs no microcode.
        if says(20) { NotOpen } else { Measure },
        when(branches || says(1)),
        if no_its { NotOpen } else { Limit },
        if says(4) { NotOpen } else { when(bit(edx, 31)) },
        if says(26) { NotOpen } else { Microcode },
        if bit(edx, 9) {
            Closed // the microcode does it by itself
        } else if core && SRBDS.contains(&p.model) {
            Microcode
        } else {
            NotOpen
        },
        NotOpen,
        NotOpen,
    ]
}

fn amd(p: &Processor) -> Plan {
    let [eax, ecx] = p.extended;
    let barrier = bit(p.barriers, 12);
    let buffers =
        if p.family < 0x19 || bit(ecx, 1) && bit(ecx, 2) && (p.family == 0x19 || bit(ecx, 7)) {
            NotOpen
        } else {
            when(
                bit(eax, 5)
                    || p.family == 0x19
                        && VERW_CLEARS.iter().any(|&(model, stepping, first)| {
                            (model, stepping) == (p.model, p.stepping) && p.microcode >= first
                        }),
            )
        };
    // Retbleed up to family 18h, Inception from 17h.
    let retbleed = (0x15..=0x18).contains(&p.family) && !bit(p.barriers, 29);
    let inception = p.family >= 0x17 && !bit(eax, 29) && !bit(eax, 30);
    let first_zen = p.family == 0x17 && matches!(p.model, 0..=0x2F | 0x50..=0x5F);
    [
        NotOpen,
        buffers,
        when(barrier),
        when(bit(eax, 8) || bit(p.barriers, 14) || barrier),
        NotOpen,
        if retbleed || inception {
            // From family 19h the barrier forgets returns only where the microcode says so.
            when(barrier && (p.family < 0x19 || bit(eax, 28)))
        } else {
            NotOpen
        },
        NotOpen,
        if bit(p.barriers, 26) {
            NotOpen
        } else {
            when(p.barriers >> 24 & 3 != 0 || (0x15..=0x17).contains(&p.family))
        },
        if p.family == 0x17 { Measure } else { NotOpen },
        NotOpen,
        if first_zen || p.family == 0x18 {
            Measure
        } else {
            NotOpen
        },
        if bit(eax, 2) { NotOpen } else { Measure },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &Processor, leak: &str) -> Answer {
        plan(p)[LEAKS.iter().position(|name| *name == leak).unwrap()]
    }
    /// A Coffee Lake with its last microcode.
    fn coffee_lake() -> Processor {
        Processor {
            maker: Maker::Intel,
            family: 6,
            model: 0x9E,
            stepping: 0xA,
            features: [0, 1 << 9 | 1 << 10 | 1 << 26 | 1 << 29 | 1 << 31],
            ..Default::default()
        }
    }
    /// A later one that says everything it can say.
    fn answers_all() -> Processor {
        Processor {
            maker: Maker::Intel,
            family: 6,
            model: 0xC6,
            features: [0, 1 << 10 | 1 << 26 | 1 << 29 | 1 << 31],
            controls: 1 << 4,
            capabilities: [0, 1, 4, 5, 8, 13, 14, 15, 20, 26, 27]
                .iter()
                .fold(0, |all, at| all | 1 << at),
            ..Default::default()
        }
    }
    fn zen(family: u8, model: u8, stepping: u8) -> Processor {
        Processor {
            maker: Maker::Amd,
            family,
            model,
            stepping,
            barriers: 1 << 12 | 1 << 14 | 1 << 24,
            extended: [1 << 2, 0],
            ..Default::default()
        }
    }

    #[test]
    fn no_answer_counts_as_open() {
        let silent = plan(&Processor::default());
        assert!(notice(&silent) && kernel_memory_open(&silent));
        assert!(silent
            .iter()
            .enumerate()
            .all(|(i, a)| *a == if i == 8 { Closed } else { Unknown }));
        // An Intel model that nobody has listed, without one answer.
        let new = Processor {
            maker: Maker::Intel,
            family: 6,
            model: 0xFE,
            ..Default::default()
        };
        assert_eq!(
            plan(&new)[..8],
            [Tables, Microcode, Microcode, Microcode, Measure, Microcode, Limit, Microcode]
        );
        // The same for a later AMD family.
        let new = Processor {
            maker: Maker::Amd,
            family: 0x1B,
            ..Default::default()
        };
        assert_eq!(plan(&new)[..4], [NotOpen, Microcode, Microcode, Microcode]);
        assert_eq!(at(&new, "RETURNS"), Microcode);
    }

    #[test]
    fn known_processors() {
        use Answer::*;
        assert_eq!(
            plan(&coffee_lake()),
            [
                Tables, Measure, Measure, Measure, Measure, Measure, NotOpen, Measure, Closed,
                Closed, NotOpen, NotOpen
            ]
        );
        assert!(!notice(&plan(&coffee_lake())) && kernel_memory_open(&plan(&coffee_lake())));
        assert_eq!(
            plan(&answers_all()),
            [
                NotOpen, NotOpen, Measure, Measure, NotOpen, Measure, NotOpen, NotOpen, Closed,
                NotOpen, NotOpen, NotOpen
            ]
        );
        assert_eq!(
            plan(&zen(0x17, 0x01, 1)),
            [
                NotOpen, NotOpen, Measure, Measure, NotOpen, Measure, NotOpen, Measure, Closed,
                NotOpen, Measure, NotOpen
            ]
        );
        assert!(!kernel_memory_open(&plan(&zen(0x19, 0x21, 2))));
    }

    /// A wrong "the measure is there" is the worst fault: each bit that it rests on goes once.
    #[test]
    fn without_its_bit_a_measure_is_missing() {
        for (at_bit, leaks) in [
            (10, &["BUFFERS"][..]),
            (26, &["BETWEEN_PROGRAMS", "KERNEL_BRANCHES", "RETURNS"]),
            (31, &["STORE_BYPASS"]),
            (9, &["RANDOM_NUMBERS"]),
        ] {
            let mut p = coffee_lake();
            p.features[1] &= !(1 << at_bit);
            for leak in leaks {
                assert_eq!(at(&p, leak), Microcode, "{leak}");
            }
            assert!(notice(&plan(&p)));
        }
        let mut p = zen(0x17, 0x31, 0);
        p.barriers &= !(1 << 12);
        assert_eq!(
            (at(&p, "BETWEEN_PROGRAMS"), at(&p, "RETURNS")),
            (Microcode, Microcode)
        );
        // Family 19h: the barrier is there, but does not forget returns.
        let mut p = zen(0x19, 0x21, 2);
        assert_eq!(at(&p, "RETURNS"), Microcode);
        p.extended[0] |= 1 << 28;
        assert_eq!(at(&p, "RETURNS"), Measure);
        p.extended[0] |= 1 << 29;
        assert_eq!(at(&p, "RETURNS"), NotOpen);
    }

    #[test]
    fn each_open_buffer_needs_its_own_bit() {
        for no in [5, 8, 13, 14, 15, 27] {
            let mut p = answers_all();
            p.features[0] = 1 << 11; // transactions, for bit 8
            p.features[1] &= !(1 << 10);
            p.capabilities &= !(1 << no);
            assert_eq!(at(&p, "BUFFERS"), Microcode, "{no}");
            match no {
                5 | 8 => p.features[1] |= 1 << 10,
                27 => p.capabilities |= 1 << 28,
                _ => p.capabilities |= 1 << 17,
            }
            assert_eq!(at(&p, "BUFFERS"), Measure, "{no}");
        }
        let mut p = answers_all();
        p.capabilities &= !(1 << 8);
        assert_eq!(
            at(&p, "BUFFERS"),
            NotOpen,
            "no transactions, so nothing to abort"
        );
    }

    #[test]
    fn amd_buffers_follow_the_microcode() {
        let mut p = zen(0x19, 0x21, 2);
        p.microcode = 0x0A20_1210;
        assert_eq!(at(&p, "BUFFERS"), Microcode);
        p.microcode += 1;
        assert_eq!(at(&p, "BUFFERS"), Measure);
        p.stepping = 1; // not in the list
        assert_eq!(at(&p, "BUFFERS"), Microcode);
        p.extended[1] = 1 << 1 | 1 << 2;
        assert_eq!(at(&p, "BUFFERS"), NotOpen);
        p.family = 0x1A;
        assert_eq!(
            at(&p, "BUFFERS"),
            Microcode,
            "here the third bit counts too"
        );
        p.extended[1] |= 1 << 7;
        assert_eq!(at(&p, "BUFFERS"), NotOpen);
        assert_eq!(at(&zen(0x18, 0, 0), "BUFFERS"), NotOpen);
    }

    #[test]
    fn targets_in_a_line_stay_a_limit_where_they_are_open() {
        for (model, stepping, answer) in [
            (0x9E, 0xC, NotOpen),
            (0x9E, 0xD, Limit),
            (0x8E, 0xC, Limit),
            (0x55, 5, NotOpen),
            (0x55, 7, Limit),
            (0xA5, 0, Limit),
            (0x8C, 1, Limit),
            (0x5E, 3, NotOpen),
        ] {
            let p = Processor {
                model,
                stepping,
                ..coffee_lake()
            };
            assert_eq!(at(&p, "TARGETS_IN_LINE"), answer, "{model:x} {stepping:x}");
        }
    }

    #[test]
    fn wide_registers_bring_their_measures_back() {
        for (mut p, answer) in [
            (coffee_lake(), Microcode),
            (answers_all(), NotOpen),
            (zen(0x17, 0x71, 0), Measure),
            (zen(0x19, 0x21, 2), NotOpen),
        ] {
            assert_eq!(at(&p, "VECTOR_REGISTERS"), Closed);
            p.vectors = true;
            assert_eq!(at(&p, "VECTOR_REGISTERS"), answer);
        }
    }
}

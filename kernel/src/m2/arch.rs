//! x86-64 entry ABI: 15 GPRs, vector, error, CPU iret frame. IF stays clear in M2.
//! Intel SDM vol.3 ch.4-7: CR0.WP, EFER.NXE, IDT/GDT/TSS and IST.
use crate::serial;
use core::{
    arch::{asm, global_asm},
    ptr,
};

/// GS discipline (audit F8, ADR-076 GS-1..GS-10). Entry prologue of an
/// IRQ/IPI stub, `cs` = offset of the CPU frame's CS from RSP: `swapgs` iff
/// that frame came from CPL3 (GS-2), then `lfence` on the join so a
/// mispredicted branch cannot reach a GS-relative load (GS-5). Nothing that
/// uses GS, calls or enters Rust may precede it (GS-4). A gate keeps the AC flag
/// of the program, and with AC set SMAP is off: the flags start clean here.
#[cfg(feature = "native-smp")]
macro_rules! gs_entry {
    ($cs:literal) => {
        concat!(
            "test byte ptr [rsp+",
            $cs,
            "], 3\n",
            "jz 7f\n",
            "swapgs\n",
            "7:\n",
            "lfence\n",
            "push 2\n",
            "popfq\n"
        )
    };
}
/// Exit epilogue directly before `iretq` (RSP at the CPU frame): `swapgs`
/// iff the frame being restored is CPL3 (GS-2), IF=0 up to `iretq` (GS-8).
/// `$label` marks the `iretq` for the GS-7 fixup in `m2_exception_common`.
#[cfg(any(feature = "native-smp", feature = "milestone-m3"))]
macro_rules! gs_exit {
    ($label:literal) => {
        concat!(
            "test byte ptr [rsp+8], 3\n",
            "jz 7f\n",
            "swapgs\n",
            "7:\n",
            ".globl ",
            $label,
            "\n",
            $label,
            ":\n",
            "iretq\n"
        )
    };
}
#[cfg(feature = "native-smp")]
pub(super) use {gs_entry, gs_exit};

/// The measurement runs the TPM code of the sign-in on this stack.
const STACK: usize = if cfg!(feature = "native-tpm-measure") {
    128 * 1024
} else {
    32 * 1024
};
const TOP: u64 = 4096 + STACK as u64;
#[repr(C, align(4096))]
pub struct Stack {
    lower: [u8; 4096],
    data: [u8; STACK],
    upper: [u8; 4096],
}
impl Stack {
    const fn new() -> Self {
        Self {
            lower: [0; 4096],
            data: [0; STACK],
            upper: [0; 4096],
        }
    }
}
static mut MAIN: Stack = Stack::new();
static mut DOUBLE: Stack = Stack::new();
static mut NMI: Stack = Stack::new();
pub fn stack_top() -> u64 {
    ptr::addr_of!(MAIN) as u64 + TOP
}
pub fn guard_pages() -> [u64; 6] {
    let main = ptr::addr_of!(MAIN) as u64;
    let double = ptr::addr_of!(DOUBLE) as u64;
    let nmi = ptr::addr_of!(NMI) as u64;
    [main, main + TOP, double, double + TOP, nmi, nmi + TOP]
}
pub fn is_guard(address: u64) -> bool {
    guard_pages().contains(&address)
}
pub fn double_fault_probe() -> ! {
    let guard = guard_pages()[0] + 2048;
    // SAFETY: Explicit destructive test-only terminal path. RSP is set inside an
    // unmapped MAIN guard, then an actual push faults. #PF cannot push its CPU
    // frame there, requiring #DF on the separate IST1 stack. No Rust execution
    // may resume on the invalid stack. The feature handler exits the VM.
    unsafe {
        asm!("mov rsp, {guard}","push 0","ud2",guard=in(reg) guard,options(noreturn));
    }
}
#[repr(C, packed)]
struct Pointer {
    limit: u16,
    base: u64,
}
#[repr(C, packed)]
struct Tss {
    reserved: u32,
    rsp: [u64; 3],
    reserved1: u64,
    ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    io: u16,
}
static mut TSS: Tss = Tss {
    reserved: 0,
    rsp: [0; 3],
    reserved1: 0,
    ist: [0; 7],
    reserved2: 0,
    reserved3: 0,
    io: 104,
};
static mut GDT: [u64; 7] = [0; 7];
#[derive(Clone, Copy)]
#[repr(C, packed)]
struct Gate {
    lo: u16,
    cs: u16,
    ist: u8,
    flags: u8,
    mid: u16,
    hi: u32,
    reserved: u32,
}
const EMPTY: Gate = Gate {
    lo: 0,
    cs: 0,
    ist: 0,
    flags: 0,
    mid: 0,
    hi: 0,
    reserved: 0,
};
static mut IDT: [Gate; 256] = [EMPTY; 256];
extern "C" {
    static exception_addresses: [u64; 32];
}

pub fn install() {
    // SAFETY: Exclusive single-CPU bootstrap, IF=0, static tables are aligned and
    // live forever. Packed TSS fields use unaligned raw writes. All gate addresses
    // originate in our executable stubs. No user/GDT writes after initialization.
    unsafe {
        ptr::addr_of_mut!(TSS.rsp)
            .cast::<u64>()
            .write_unaligned(stack_top());
        ptr::addr_of_mut!(TSS.ist)
            .cast::<u64>()
            .write_unaligned(ptr::addr_of!(DOUBLE) as u64 + TOP);
        ptr::addr_of_mut!(TSS.ist)
            .cast::<u64>()
            .add(1)
            .write_unaligned(ptr::addr_of!(NMI) as u64 + TOP);
        let base = ptr::addr_of!(TSS) as u64;
        let low = 103 | ((base & 0xffffff) << 16) | (0x89 << 40) | (((base >> 24) & 0xff) << 56);
        ptr::addr_of_mut!(GDT).write([
            0,
            0x00af9a000000ffff,
            0x00cf92000000ffff,
            0x00cff2000000ffff,
            0x00affa000000ffff,
            low,
            base >> 32,
        ]);
        for i in 0..32 {
            let a = ptr::addr_of!(exception_addresses)
                .cast::<u64>()
                .add(i)
                .read();
            let gate = Gate {
                lo: a as u16,
                cs: 8,
                ist: if i == 8 {
                    1
                } else if i == 2 {
                    2
                } else {
                    0
                },
                flags: 0x8e,
                mid: (a >> 16) as u16,
                hi: (a >> 32) as u32,
                reserved: 0,
            };
            ptr::addr_of_mut!(IDT).cast::<Gate>().add(i).write(gate);
        }
    }
    load_tables();
}

/// Loads the permanent BSP GDT, segments, TR and IDT and zeroes the FS/GS/
/// KERNEL_GS bases. Shared by `install` and the S3 resume path so the GS
/// discipline (GS-9) keeps exactly one BSP selector load and one base reset.
fn load_tables() {
    // SAFETY: Single CPU, IF=0. GDT/IDT/TSS are the permanent statics that
    // `install` initialized before its first call; the TSS descriptor is
    // available (never busy) whenever this runs.
    unsafe {
        let gdtr = Pointer {
            limit: 55,
            base: ptr::addr_of!(GDT) as u64,
        };
        let idtr = Pointer {
            limit: 4095,
            base: ptr::addr_of!(IDT) as u64,
        };
        asm!("lgdt [{}]",in(reg) &gdtr,options(readonly,nostack));
        asm!("push 8","lea rax, [rip + 2f]","push rax","retfq","2:","mov ax, 16","mov ds, ax","mov es, ax","mov ss, ax","xor eax,eax","mov fs, ax","mov gs, ax",out("rax") _);
        asm!("ltr ax",in("ax") 0x28u16,options(nostack));
        asm!("lidt [{}]",in(reg) &idtr,options(readonly,nostack));
        // Clear FS/GS/KERNEL_GS base; user code cannot set FSGSBASE in this profile.
        // SYSENTER_CS 0: `sysenter` is a fault of the program, whatever the firmware left.
        for msr in [0xc0000100u32, 0xc0000101, 0xc0000102, 0x174] {
            asm!("wrmsr",in("ecx") msr,in("eax") 0u32,in("edx") 0u32,options(nostack));
        }
    }
}

/// After an ACPI S3 wake the CPU comes out of reset: reload the unchanged
/// kernel GDT/IDT/TR exactly as `install` left them. The only table write is
/// clearing the TSS descriptor's busy bit that the boot-time `ltr` set, since
/// `ltr` faults on a busy descriptor. Descriptor contents are otherwise
/// untouched (no new gates, stacks or privileges).
#[cfg(feature = "acpi-s3-core")]
pub fn reload_after_resume() {
    // SAFETY: Single BSP with IF=0 on the dedicated wake stack, before any
    // other kernel code runs after the wake. GDT/IDT/TSS are the permanent
    // statics initialized by `install`; entry 5 is the 64-bit TSS descriptor
    // and only its type nibble changes from busy (0xb) back to available (0x9).
    unsafe {
        let tss = ptr::addr_of_mut!(GDT).cast::<u64>().add(5);
        let descriptor = tss.read_volatile();
        assert_eq!(
            (descriptor >> 40) & 0xfd,
            0x89,
            "TSS descriptor type before resume reload"
        );
        tss.write_volatile(descriptor & !(0x2 << 40));
    }
    load_tables();
}

/// One AP's private descriptor tables: a GDT with the kernel's code/data
/// descriptors and this CPU's own TSS descriptor, plus that TSS. A busy TSS
/// may be loaded by exactly one CPU, so every AP needs its own. 256-byte
/// alignment keeps the 160-byte payload (56-byte GDT + 104-byte packed TSS,
/// padded to 256 bytes) inside one page.
#[cfg(feature = "native-smp")]
#[repr(C, align(256))]
pub struct CpuTables {
    gdt: [u64; 7],
    tss: Tss,
}
#[cfg(feature = "native-smp")]
const _: () = assert!(
    size_of::<Tss>() == 104
        && core::mem::offset_of!(CpuTables, tss) == 56
        && size_of::<CpuTables>() == 256
        && core::mem::align_of::<CpuTables>() == 256
);
#[cfg(feature = "native-smp")]
impl CpuTables {
    pub const fn new() -> Self {
        Self {
            gdt: [0; 7],
            tss: Tss {
                reserved: 0,
                rsp: [0; 3],
                reserved1: 0,
                ist: [0; 7],
                reserved2: 0,
                reserved3: 0,
                io: 104,
            },
        }
    }
}

/// AP half of `install`: own GDT/TSS (RSP0, IST1=#DF, IST2=NMI exactly as the
/// BSP's gates expect) and the shared permanent IDT. Called once per AP on
/// its own stack with IF=0; `tables` is that AP's exclusive static slot.
#[cfg(feature = "native-smp")]
pub fn install_ap(tables: *mut CpuTables, rsp0: u64, double_top: u64, nmi_top: u64) {
    // SAFETY: `tables` is a permanent, 256-byte aligned static slot owned by this
    // AP alone (selected by the claim CAS); no other CPU reads or writes it. The
    // BSP's GDT descriptors are read-only after install(). Packed TSS fields use
    // unaligned raw writes. The IDT is permanent and complete before any AP runs.
    unsafe {
        let tss = ptr::addr_of_mut!((*tables).tss);
        ptr::addr_of_mut!((*tss).rsp)
            .cast::<u64>()
            .write_unaligned(rsp0);
        let ist = ptr::addr_of_mut!((*tss).ist).cast::<u64>();
        ist.write_unaligned(double_top);
        ist.add(1).write_unaligned(nmi_top);
        let base = tss as u64;
        let low = 103 | ((base & 0xffffff) << 16) | (0x89 << 40) | (((base >> 24) & 0xff) << 56);
        let kernel = ptr::addr_of!(GDT).cast::<u64>();
        let gdt = ptr::addr_of_mut!((*tables).gdt).cast::<u64>();
        for i in 0..5 {
            gdt.add(i).write(kernel.add(i).read());
        }
        gdt.add(5).write(low);
        gdt.add(6).write(base >> 32);
        let gdtr = Pointer {
            limit: 55,
            base: gdt as u64,
        };
        let idtr = Pointer {
            limit: 4095,
            base: ptr::addr_of!(IDT) as u64,
        };
        asm!("lgdt [{}]",in(reg) &gdtr,options(readonly,nostack));
        asm!("push 8","lea rax, [rip + 2f]","push rax","retfq","2:","mov ax, 16","mov ds, ax","mov es, ax","mov ss, ax","xor eax,eax","mov fs, ax","mov gs, ax",out("rax") _);
        asm!("ltr ax",in("ax") 0x28u16,options(nostack));
        asm!("lidt [{}]",in(reg) &idtr,options(readonly,nostack));
        for msr in [0xc0000100u32, 0xc0000101, 0xc0000102, 0x174] {
            asm!("wrmsr",in("ecx") msr,in("eax") 0u32,in("edx") 0u32,options(nostack));
        }
    }
}

/// RSP0 of one AP's own TSS (the stack a CPL3 interrupt lands on). Only the
/// owning AP calls this, with IF=0, for its exclusive `tables` slot.
#[cfg(feature = "native-smp")]
pub fn ap_rsp0(tables: *mut CpuTables, rsp0: u64) {
    // SAFETY: `tables` is the caller's own permanent CpuTables slot (see
    // install_ap); the packed field is written unaligned. The CPU reads RSP0
    // only on the next privilege change, which cannot happen while IF=0 here.
    unsafe {
        ptr::addr_of_mut!((*tables).tss.rsp)
            .cast::<u64>()
            .write_unaligned(rsp0);
    }
}

/// BSP-only, before any AP starts: supervisor interrupt gate for the SMP IPI
/// (0xf0), spurious (0xff), shootdown (0xe0), timer (0xd0), reschedule
/// (0xe8), or the PIC's clock IRQ0 (0x20) and spurious IRQ7 (0x27) vector
/// (step 5c-2). Never a user-callable gate.
#[cfg(feature = "native-smp")]
pub fn smp_gate(vector: usize, address: u64) {
    assert!(matches!(
        vector,
        0x20 | 0x27 | 0xd0 | 0xe0 | 0xe8 | 0xf0 | 0xff
    ));
    let gate = Gate {
        lo: address as u16,
        cs: 8,
        ist: 0,
        flags: 0x8e,
        mid: (address >> 16) as u16,
        hi: (address >> 32) as u32,
        reserved: 0,
    };
    // SAFETY: Exclusive IF=0 BSP initialization of the permanent IDT before any
    // AP has loaded it; the address is our own executable stub.
    unsafe {
        ptr::addr_of_mut!(IDT)
            .cast::<Gate>()
            .add(vector)
            .write(gate);
    }
}

/// Keeps every fixed or lowest-priority message interrupt harmless, whatever its vector.
/// Without a table that checks where such a message comes from, any device that may write
/// to memory can send one, and a vector without a gate would end the system. The clock of
/// this profile is an external interrupt of the 8259, which goes past this priority. So do
/// messages of the kinds NMI, SMI, INIT and external: only the interrupt remapping of
/// issue 1857 can stop those.
/// The priority is 14, not 15: a virtual machine on an AMD processor asks for its turn to
/// deliver the clock with priority 15, and at 15 that turn never comes. The vectors 0xf0
/// to 0xff that 14 lets through get a gate that only returns. It confirms nothing, so the
/// first of them stays in service and holds back all others. `second_clock` replaces those
/// gates when the 8259 brings no clock; its handler confirms, and such a message then wakes.
#[cfg(all(feature = "milestone-m3", not(feature = "native-smp")))]
pub fn hold_message_interrupts(returns: u64) {
    for vector in 0xf0..=0xff {
        user_gate(vector, returns, false);
    }
    // SAFETY: CPL0 with IF=0. CR8 is the task priority of this CPU's own controller, and
    // only `second_clock` uses an interrupt of that controller, above this priority.
    unsafe {
        asm!("mov cr8, {}", in(reg) 14u64, options(nomem, nostack, preserves_flags));
    }
}

/// Leaves two interrupts waiting, as a device could: one of a vector without a gate and
/// one that the priority lets through.
#[cfg(feature = "test-m3-stray-interrupt")]
pub fn stray_interrupt() {
    const HELD: u32 = 0x55;
    const PASSES: u32 = 0xf7;
    // SAFETY: CPL0 with IF=0 under the page tables of the loader, which map the registers
    // of this CPU's controller one to one. Bit 8 of 0xf0 turns it on, 0x300 sends to this
    // CPU itself. 0x220 and 0x270 hold the waiting vectors from 0x40 and from 0xe0.
    let waiting = unsafe {
        let (low, high): (u32, u32);
        asm!("rdmsr", in("ecx") 0x1bu32, out("eax") low, out("edx") high, options(nomem, nostack));
        // The registers are on and at their usual place, not in processor registers.
        if low & 0xffff_fc00 != 0xfee0_0800 || high != 0 {
            serial::fail(b"M3_STRAY_CONTROLLER");
        }
        let register = |offset: u64| (0xfee0_0000 + offset) as *mut u32;
        let on = register(0xf0).read_volatile() | 0x100;
        register(0xf0).write_volatile(on);
        register(0x300).write_volatile(0x4_4000 | HELD);
        register(0x300).write_volatile(0x4_4000 | PASSES);
        register(0x220).read_volatile() & 1 << (HELD % 32) != 0
            && register(0x270).read_volatile() & 1 << (PASSES % 32) != 0
    };
    if !waiting {
        serial::fail(b"M3_STRAY_NOT_WAITING");
    }
    serial::write(b"M3:STRAY:WAITING\n");
}

/// Switches the instruction `syscall` on, as the program before the kernel could leave it.
#[cfg(feature = "test-m3-syscall")]
pub fn leave_syscall_on() {
    // SAFETY: CPL0 with IF=0. Bit 0 of EFER changes only `syscall` and `sysret`, and no program runs yet.
    unsafe {
        let (low, high): (u32, u32);
        asm!("rdmsr", in("ecx") 0xc0000080u32, out("eax") low, out("edx") high, options(nomem, nostack));
        asm!("wrmsr", in("ecx") 0xc0000080u32, in("eax") low | 1, in("edx") high, options(nomem, nostack));
        let now: u32;
        asm!("rdmsr", in("ecx") 0xc0000080u32, out("eax") now, out("edx") _, options(nomem, nostack));
        assert_eq!(now & 1, 1);
    }
    serial::write(b"M3:SYSCALL_LEFT_ON\n");
}

/// Marks all memory in the firmware's page tables as reachable for programs, as a firmware may leave it.
#[cfg(any(
    feature = "test-m3-user-read",
    feature = "test-m3-user-write",
    feature = "test-m3-user-exec"
))]
pub fn open_firmware_tables() {
    fn open(table: u64, level: u32) {
        for index in 0..512 {
            let entry = (table + index * 8) as *mut u64;
            // SAFETY: the firmware maps its own tables at their physical address; IF=0 and one processor.
            unsafe {
                let value = entry.read_volatile();
                if value & 1 == 0 {
                    continue;
                }
                entry.write_volatile(value | 1 << 2);
                if level > 1 && value & 1 << 7 == 0 {
                    open(value & 0x000f_ffff_ffff_f000, level - 1);
                }
            }
        }
    }
    // SAFETY: CPL0 with IF=0. Write protection is off only while the firmware's own tables change, and the
    // same root is loaded again so that no older translation stays.
    unsafe {
        let (root, control, levels): (u64, u64, u64);
        asm!("mov {}, cr3", "mov {}, cr0", "mov {}, cr4", out(reg) root, out(reg) control, out(reg) levels, options(nomem, nostack));
        assert_eq!(levels & 1 << 12, 0);
        asm!("mov cr0, {}", in(reg) control & !(1 << 16), options(nostack));
        open(root & 0x000f_ffff_ffff_f000, 4);
        asm!("mov cr0, {}", in(reg) control, options(nostack));
        asm!("mov cr3, {}", in(reg) root, options(nostack));
    }
    serial::write(b"M3:FIRMWARE_TABLES_OPEN\n");
}

pub fn protection() {
    // SAFETY: CPUID has no memory effects; own scalar-only kernel target. All CR
    // and MSR operations execute at CPL0 with IF clear. NX checked before NXE.
    unsafe {
        let ext = core::arch::x86_64::__cpuid(0x80000000);
        if ext.eax < 0x80000001 || core::arch::x86_64::__cpuid(0x80000001).edx & (1 << 20) == 0 {
            serial::fail(b"M2_NX_UNAVAILABLE");
        }
        let (mut lo, hi): (u32, u32);
        asm!("rdmsr",in("ecx") 0xc0000080u32,out("eax") lo,out("edx") hi,options(nostack));
        lo |= 1 << 11;
        // The only entry is the interrupt gate: without SCE `syscall` is a fault of the program.
        lo &= !1;
        #[cfg(feature = "fpu-context")]
        {
            lo &= !(1 << 14);
        } // AMD EFER.FFXSR must not skip XMM at CPL0.
        asm!("wrmsr",in("ecx") 0xc0000080u32,in("eax") lo,in("edx") hi,options(nostack));
        let actual: u32;
        asm!("rdmsr",in("ecx") 0xc0000080u32,out("eax") actual,out("edx") _,options(nostack));
        assert_eq!(actual & 1, 0);
        #[cfg(feature = "fpu-context")]
        assert_eq!(actual & (1 << 14), 0);
        let mut cr0: u64;
        let mut cr4: u64;
        asm!("mov {}, cr0",out(reg) cr0,options(nomem,nostack));
        asm!("mov {}, cr4",out(reg) cr4,options(nomem,nostack));
        cr0 |= (1 << 16) | (1 << 1) | (1 << 2) | (1 << 3);
        #[cfg(feature = "fpu-context")]
        {
            // Intel SDM CPUID.01H:EDX: FPU, FXSR, SSE and SSE2. Check before
            // touching OSFXSR or executing an FXSAVE-family instruction.
            let required = (1 << 0) | (1 << 24) | (1 << 25) | (1 << 26);
            if core::arch::x86_64::__cpuid(1).edx & required != required {
                serial::fail(b"M3_FPU_UNAVAILABLE");
            }
            cr0 = (cr0 | (1 << 5)) & !((1 << 2) | (1 << 3));
        }
        cr4 &= !((1 << 7) | (1 << 9) | (1 << 10) | (1 << 16) | (1 << 17) | (1 << 18));
        #[cfg(feature = "fpu-context")]
        {
            // Eager context switching: no lazy TS trap, no XSAVE/AVX state.
            cr4 |= (1 << 9) | (1 << 10);
        }
        asm!("push 2", "popfq");
        asm!("mov cr4, {}",in(reg) cr4,options(nostack));
        asm!("mov cr0, {}",in(reg) cr0,options(nostack));
    }
}
pub fn activate(root: u64) {
    // SAFETY: paging builder validates/retains own aligned tables and maps current
    // code, stacks, GDT, IDT, TSS and all metadata before this serializing switch.
    unsafe {
        asm!("mov cr3, {}",in(reg) root,options(nostack));
    }
    let actual: u64;
    // SAFETY: Read-only CPL0 register query; verifies real switch, not metadata.
    unsafe {
        asm!("mov {}, cr3",out(reg) actual,options(nomem,nostack));
    }
    assert_eq!(actual, root);
}
/// SMEP, SMAP and UMIP, where the processor has them. Only on the kernel's own tables: a firmware may mark
/// its memory as reachable for programs, and then the next instruction would fault. The kernel reaches a
/// program's page only through its own scratch alias, so nothing here ever needs AC set.
pub fn page_protection() {
    // SAFETY: CPUID has no memory effects. CPL0 with IF=0; the active tables mark all that the kernel uses
    // as its own, and `protection` cleared AC. Only bits that the processor reports are set.
    unsafe {
        let (features, more) = if core::arch::x86_64::__cpuid(0).eax >= 7 {
            let leaf = core::arch::x86_64::__cpuid_count(7, 0);
            (leaf.ebx, leaf.ecx)
        } else {
            (0, 0)
        };
        let mut wanted: u64;
        asm!("mov {}, cr4", out(reg) wanted, options(nomem, nostack));
        for (reported, bit) in [(features >> 7, 20), (features >> 20, 21), (more >> 2, 11)] {
            wanted = wanted & !(1 << bit) | u64::from(reported & 1) << bit;
        }
        asm!("mov cr4, {}", in(reg) wanted, options(nostack));
        let actual: u64;
        asm!("mov {}, cr4", out(reg) actual, options(nomem, nostack));
        assert_eq!(actual, wanted);
    }
}
#[cfg(feature = "milestone-m3")]
pub fn service_stack() -> u64 {
    stack_top()
}
#[cfg(feature = "milestone-m3")]
pub fn process_stack(top: u64) {
    // SAFETY: Single-CPU IF=0; caller supplies mapped supervisor stack with guards.
    unsafe {
        ptr::addr_of_mut!(TSS.rsp)
            .cast::<u64>()
            .write_unaligned(top);
    }
}
#[cfg(feature = "milestone-m3")]
pub fn reset_debug() {
    // SAFETY: CPL0, IF=0. No debugger API exists. Disable all breakpoints first,
    // then clear addresses and status; users cannot write these registers.
    unsafe {
        asm!("mov dr7, {control}","mov dr0, {zero}","mov dr1, {zero}","mov dr2, {zero}","mov dr3, {zero}","mov dr6, {status}",control=in(reg) 0x400u64,zero=in(reg) 0u64,status=in(reg) 0xffff0ff0u64,options(nostack));
    }
}
#[cfg(feature = "milestone-m3")]
pub fn user_gate(vector: usize, address: u64, user: bool) {
    assert!(matches!(vector, 0x20 | 0x27 | 0x80 | 0xf0..=0xff));
    let gate = Gate {
        lo: address as u16,
        cs: 8,
        ist: 0,
        flags: if user { 0xee } else { 0x8e },
        mid: (address >> 16) as u16,
        hi: (address >> 32) as u32,
        reserved: 0,
    };
    // SAFETY: Exclusive IF=0 initialization of own permanent IDT, valid text stub.
    unsafe {
        ptr::addr_of_mut!(IDT)
            .cast::<Gate>()
            .add(vector)
            .write(gate);
    }
}

#[no_mangle]
extern "C" fn m2_exception(frame: *const u64) -> ! {
    // SAFETY: Stub saves 15 GPRs and normalizes vector/error before CPU frame;
    // it passes its live, aligned kernel/IST stack and never returns. No scheduler
    // or allocator mutation, including NMI/DF paths. Only fixed metadata read.
    let (vector, error, rip, cs) = unsafe {
        (
            frame.add(15).read(),
            frame.add(16).read(),
            frame.add(17).read(),
            frame.add(18).read(),
        )
    };
    let cr2: u64;
    // SAFETY: CPL0 read of fault address; no pointed-to data is followed/logged.
    unsafe {
        asm!("mov {}, cr2",out(reg) cr2,options(nomem,nostack));
    }
    // Test-only AP IST probes: accepted solely on that AP's own IST stack.
    #[cfg(feature = "native-smp")]
    if let Some(marker) = super::smp::ist_fault_marker(vector, error, rip, cs, cr2, frame) {
        serial::write_terminal(marker);
        serial::exit(0x10);
    }
    if cfg!(feature = "test-m2-double-fault") && vector == 8 && error == 0 && cs == 8 {
        let double = ptr::addr_of!(DOUBLE) as u64;
        let main = ptr::addr_of!(MAIN) as u64;
        let rsp: u64;
        // SAFETY: CPL0 metadata query on the current handler stack; CPU supplied
        // the 64-bit IST frame, whose saved old RSP is at the normalized offset.
        let old_rsp = unsafe {
            asm!("mov {}, rsp",out(reg) rsp,options(nomem,nostack));
            frame.add(20).read()
        };
        let start = frame as u64;
        if rsp >= double + 4096
            && rsp < double + TOP
            && start >= double + 4096
            && start
                .checked_add(22 * 8)
                .is_some_and(|end| end <= double + TOP)
            && old_rsp >= main
            && old_rsp < main + 4096
        {
            serial::write_terminal(b"M2:FAULT:DF_IST:PASS\n");
            serial::exit(0x11);
        }
    }
    let supervisor = cs == 8 && error & 4 == 0;
    if cfg!(feature = "test-m2-kernel-fault") && vector == 6 && error == 0 && cs == 8 {
        serial::write_terminal(b"M2:FAULT:KERNEL_UD:PASS\n");
    }
    if vector == 14 && supervisor {
        let expected = if cfg!(feature = "test-m3-user-read") {
            1
        } else if cfg!(feature = "test-m3-user-write") {
            3
        } else if cfg!(feature = "test-m3-user-exec") {
            17
        } else {
            0
        };
        // The page is present, so the program owns it and only the protection refuses.
        if expected != 0 && (1 << 30..1 << 31).contains(&cr2) && error == expected {
            serial::write_terminal(b"M3:FAULT:USER_PAGE:PASS\n");
            serial::exit(0x10);
        }
        if cfg!(feature = "test-m2-ro") && cr2 == super::text_start() && error & 0x1f == 3 {
            serial::write_terminal(b"M2:FAULT:RO:PASS\n");
            serial::exit(0x10);
        }
        if cfg!(feature = "test-m2-nx")
            && cr2 == super::nx_probe()
            && rip == cr2
            && error & 0x1f == 17
        {
            serial::write_terminal(b"M2:FAULT:NX:PASS\n");
            serial::exit(0x10);
        }
        if cfg!(feature = "test-m2-absent") && cr2 == 0 && error & 0x1f == 0 {
            serial::write_terminal(b"M2:FAULT:ABSENT:PASS\n");
            serial::exit(0x10);
        }
    }
    serial::write_terminal(b"M2:FAIL:KERNEL_EXCEPTION\n");
    #[cfg(feature = "automatic-reset")]
    super::session::end(boot_protocol::session::State::Failed, b"KERNEL_EXCEPTION");
    serial::exit(0x11)
}

// All GPRs are saved before entering Rust. The call stack is SysV aligned and DF
// cleared. No floating point context is used. Non-returning M2 failure path.
// GS (audit F8): every vector except NMI (2), #DF (8) and #MC (18) runs the
// prologue in `m2_exception_common` (CS at +24 after EX normalized the frame).
// A faulting `iretq` to CPL3 reports CS=8 with the user GS already loaded, so
// a frame RIP equal to one of the `nos_iret_user_*` labels also swaps (GS-7).
// The paranoid vectors never swap or use GS and stay terminal (GS-6).
global_asm!(
    r#"
.section .text
.macro EX n, err=0, path=m2_exception_common
.global m2_exc_\n
m2_exc_\n:
.if \err == 0
 push 0
.endif
 push \n
 jmp \path
.endm
EX 0
EX 1
EX 2,0,m2_exception_paranoid
EX 3
EX 4
EX 5
EX 6
EX 7
EX 8,1,m2_exception_paranoid
EX 9
EX 10,1
EX 11,1
EX 12,1
EX 13,1
EX 14,1
EX 15
EX 16
EX 17,1
EX 18,0,m2_exception_paranoid
EX 19
EX 20
EX 21,1
EX 22
EX 23
EX 24
EX 25
EX 26
EX 27
EX 28
EX 29,1
EX 30,1
EX 31
m2_exception_common:
 test byte ptr [rsp+24],3
 jnz 7f
.if {smp}
 cmp qword ptr [rsp+16],offset nos_iret_user_timer
 je 7f
 cmp qword ptr [rsp+16],offset nos_iret_user_ipi
 je 7f
 cmp qword ptr [rsp+16],offset nos_iret_user_shootdown
 je 7f
.endif
.if {m3}
 cmp qword ptr [rsp+16],offset nos_iret_user_m3
 je 7f
.endif
 jmp 8f
7:
 swapgs
8:
 lfence
m2_exception_paranoid:
 // The program's AC flag would switch SMAP off. IF is already 0 and DF becomes 0.
 push 2
 popfq
 push rax
 push rcx
 push rdx
 push rbx
 push rbp
 push rsi
 push rdi
 push r8
 push r9
 push r10
 push r11
 push r12
 push r13
 push r14
 push r15
 jmp m2_dispatch
.section .rodata
.align 8
.global exception_addresses
exception_addresses:
.quad m2_exc_0,m2_exc_1,m2_exc_2,m2_exc_3,m2_exc_4,m2_exc_5,m2_exc_6,m2_exc_7
.quad m2_exc_8,m2_exc_9,m2_exc_10,m2_exc_11,m2_exc_12,m2_exc_13,m2_exc_14,m2_exc_15
.quad m2_exc_16,m2_exc_17,m2_exc_18,m2_exc_19,m2_exc_20,m2_exc_21,m2_exc_22,m2_exc_23
.quad m2_exc_24,m2_exc_25,m2_exc_26,m2_exc_27,m2_exc_28,m2_exc_29,m2_exc_30,m2_exc_31
"#,
    smp = const cfg!(feature = "native-smp") as u8,
    m3 = const cfg!(feature = "milestone-m3") as u8,
);

#[cfg(not(feature = "milestone-m3"))]
global_asm!(
    r#"
.section .text
m2_dispatch:
 mov rdi,rsp
 and rsp,-16
 call m2_exception
 ud2
"#
);
#[cfg(feature = "milestone-m3")]
global_asm!(
    concat!(
        r#"
.section .text
.global m3_timer
m3_timer:
 push 0
 push 32
 jmp m2_exception_common
// IRQ7 of the 8259 without a request: its answer when a line fell before it was asked.
// It has no bit in service, so nothing is confirmed. Touches neither memory nor GS.
.global m3_spurious
m3_spurious:
 iretq
.global m3_syscall
m3_syscall:
 push 0
 push 128
 jmp m2_exception_common
 .if {smp_m3}
// Step 5d-2: an AP's M3 tick (LAPIC 0xd0). From CPL3 the full M3 entry; from
// CPL0 (idle hlt or a KERNEL wait window) only EOI, no GS, stack or Rust,
// then the reviewed `iretq` of the spurious stub (like the 5c-2 clock stub).
.global m3_ap_timer
m3_ap_timer:
 test byte ptr [rsp+8],3
 jz 1f
 push 0
 push 0xd0
 jmp m2_exception_common
1:
 push rax
 mov rax,gs:[0]
 inc dword ptr [rax+{m3_deferred}]
 movabs rax,{lapic_eoi}
 mov dword ptr [rax],0
 pop rax
 jmp nos_smp_spurious_entry
.global m3_reschedule
m3_reschedule:
 test byte ptr [rsp+8],3
 jz 1f
 push 0
 push 0xe8
 jmp m2_exception_common
1:
 // A KERNEL waiter or idle CPU must not borrow M3 state from an IRQ.
 push rax
 mov rax,gs:[0]
 inc dword ptr [rax+{m3_resched}]
 movabs rax,{lapic_eoi}
 mov dword ptr [rax],0
 pop rax
 jmp nos_smp_spurious_entry
 .endif
m2_dispatch:
 cmp qword ptr [rsp+120],2
 je m3_terminal
 cmp qword ptr [rsp+120],8
 je m3_terminal
 cmp qword ptr [rsp+120],18
 je m3_terminal
 cmp qword ptr [rsp+120],32
 jne m3_user_entry
 cmp qword ptr [rsp+144],8
 jne m3_user_entry
 .if {smp_m3}
 // Step 5d-2: a BSP waiting for KERNEL opens its IF window (5b), so IRQ0 may
 // arrive in any CPL0 wait; it is counted and folded into ticks under KERNEL.
 .else
 cmp byte ptr [rip+m3_idle_active],1
 jne m3_terminal
 .endif
 inc qword ptr [rip+m3_idle_wakeups]
 .if {smp_m3}
 mov rax,gs:[0]
 inc dword ptr [rax+{m3_deferred}]
 .endif
 mov al,0x20
 out 0x20,al
 // The frame of the idle loop is on the service stack: a scrub that waits stays
 // for the next return to ring 3.
 mov rax,rsp
 jmp m3_unscrubbed
m3_user_entry:
 mov rax,[rsp+144]
 and eax,3
 cmp eax,3
 jne m3_terminal
 .if {fpu_context}
 // GPRs already saved. The current owned aligned image is supervisor-only
 // mapped in every user CR3. Save before any Rust or another process runs.
 .if {smp_m3}
 // R3-3: this CPU's current image (GS anchor, after the entry swapgs).
 call nos_smp_m3_fpu
 fxsave64 [rax]
 lock inc qword ptr [rip+m3_fpu_saves]
 .else
 mov rax,[rip+m3_fpu_current]
 fxsave64 [rax]
 inc qword ptr [rip+m3_fpu_saves]
 .endif
 .endif
 mov rdi,rsp
 .if {smp_m3}
 // R3-4: this CPU's service stack (GS anchor, after the entry swapgs).
 call nos_smp_m3_stack
 mov rsp,rax
 .else
 mov rsp,[rip+m3_service_stack]
 .endif
 and rsp,-16
 call m3_event
.global m3_restore
m3_restore:
 .if {lock_scrub}
 // B01-LOCK KL4: after a LOCK, zero the whole service stack before the next
 // ring-3 instruction. Every path here has finished all Rust on that stack,
 // and RAX points to the saved context in STATE, not into the stack. The idle
 // loop is the one user of that stack that returns to ring 0: it goes past this.
 cmp byte ptr [rip+m3_scrub_pending],0
 je m3_unscrubbed
 mov rdx,rax
 mov rdi,[rip+m3_service_stack]
 sub rdi,{scrub_bytes}
 mov rcx,{scrub_bytes}
 xor eax,eax
 rep stosb
 mov rdi,[rip+m3_service_stack]
 sub rdi,{scrub_bytes}
 mov rcx,{scrub_bytes}/8
 repe scasq
 je 6f
 inc qword ptr [rip+m3_scrub_residue]
6:
 mov byte ptr [rip+m3_scrub_pending],0
 inc qword ptr [rip+m3_scrubs]
 mov rax,rdx
 .endif
m3_unscrubbed:
 mov rsp,rax
 .if {fpu_context}
 cmp qword ptr [rsp+144],0x23
 jne 9f
 // Final restore occurs after ALL Rust, under the selected user root. These
 // pages are supervisor-only and permanent; only GPR pops/iret follow it.
 .if {smp_m3}
 // RSP is the saved context in STATE, not a stack: no call. The helper reads
 // this CPU's image through GS (still the kernel anchor) and jumps back.
 jmp nos_smp_m3_fxrstor
.global m3_fxrstor_done
m3_fxrstor_done:
 lock inc qword ptr [rip+m3_fpu_restores]
 .else
 mov rax,[rip+m3_fpu_current]
 fxrstor64 [rax]
 inc qword ptr [rip+m3_fpu_restores]
 .endif
9:
 .endif
 pop r15
 pop r14
 pop r13
 pop r12
 pop r11
 pop r10
 pop r9
 pop r8
 pop rdi
 pop rsi
 pop rbp
 pop rbx
 pop rdx
 pop rcx
 pop rax
 add rsp,16
"#,
        gs_exit!("nos_iret_user_m3"),
        r#"
m3_terminal:
 mov rdi,rsp
 and rsp,-16
 call m2_exception
 ud2
"#
    ),
    fpu_context = const cfg!(feature = "fpu-context") as u8,
    smp_m3 = const cfg!(feature = "native-smp-m3") as u8,
    lock_scrub = const cfg!(feature = "keyring-lock-core") as u8,
    scrub_bytes = const STACK,
    lapic_eoi = const LAPIC_EOI,
    m3_deferred = const M3_DEFERRED_OFFSET,
    m3_resched = const M3_RESCHED_OFFSET,
);
#[cfg(feature = "native-smp-m3")]
const LAPIC_EOI: u64 = super::paging::LAPIC_WINDOW + 0xb0;
#[cfg(all(feature = "milestone-m3", not(feature = "native-smp-m3")))]
const LAPIC_EOI: u64 = 0;
#[cfg(feature = "native-smp-m3")]
const M3_DEFERRED_OFFSET: usize = super::smp::M3_DEFERRED_OFFSET;
#[cfg(all(feature = "milestone-m3", not(feature = "native-smp-m3")))]
const M3_DEFERRED_OFFSET: usize = 0;
#[cfg(feature = "native-smp-m3")]
const M3_RESCHED_OFFSET: usize = super::smp::M3_RESCHED_OFFSET;
#[cfg(all(feature = "milestone-m3", not(feature = "native-smp-m3")))]
const M3_RESCHED_OFFSET: usize = 0;

/// CPUID.1:ECX[31], set by hypervisors for their guests.
#[cfg(any(
    feature = "native-hw-inventory",
    feature = "native-sign-in",
    feature = "native-keyring",
    feature = "native-window-session-net"
))]
pub(super) fn hypervisor_bit() -> bool {
    let leaf = core::arch::x86_64::__cpuid(1);
    leaf.ecx & (1 << 31) != 0
}

/// CPUID.(EAX=7,ECX=0):EBX[18].
#[cfg(feature = "native-keyring")]
pub(super) fn has_rdseed() -> bool {
    use core::arch::x86_64::{__cpuid, __cpuid_count};
    __cpuid(0).eax >= 7 && __cpuid_count(7, 0).ebx & (1 << 18) != 0
}

/// One word of the processor's entropy source, or none yet. Only the 64-bit form.
///
/// # Safety
/// [`has_rdseed`] must have been true.
#[cfg(feature = "native-keyring")]
pub(super) unsafe fn rdseed() -> Option<u64> {
    let (word, valid): (u64, u8);
    // SAFETY: The caller checked that the processor has the instruction. It changes only
    // the output register and the flags.
    unsafe {
        core::arch::asm!("rdseed {}", "setc {}", out(reg) word, out(reg_byte) valid,
            options(nomem, nostack));
    }
    if valid == 0 {
        core::hint::spin_loop();
        return None;
    }
    Some(word)
}

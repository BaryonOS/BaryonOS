//! Restart after a failure (ADR-AUTOMATIC-RESET-20261222).
//!
//! Every failure of the kernel or of a critical service ends in `serial::fail`
//! or `serial::exit`. The product then writes why into the session page and
//! resets the machine, unless this image did so too often. All functions here
//! also run while the kernel fails: no lock, no allocation, no panic.
use super::{paging, power, FRAME_COUNT};
use crate::serial::{self, Line};
use boot_protocol::session::{
    beat, Code, Handoff, Record, State, BEAT_OFFSET, CODE_SIZE, PAGE, SESSION_OFFSET, SESSION_SIZE,
};
use boot_protocol::{
    acpi::PhysicalRead,
    wdat::{self, Action, Program, Register, Registers},
    BootInfo,
};
use core::{
    arch::asm,
    ptr,
    sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed},
};
use kernel_core::Frames;
use system_journal::{FaultClass, Incident, RestartOutcome};

/// The loader reserved the page and counted this start.
static ADOPTED: AtomicBool = AtomicBool::new(false);
static MAPPED: AtomicBool = AtomicBool::new(false);
/// The first end counts; a failure while failing only halts.
static ENDED: AtomicBool = AtomicBool::new(false);
static ENDED_WITH: [AtomicU64; CODE_SIZE / 8] = [const { AtomicU64::new(0) }; CODE_SIZE / 8];
static RESETTING: AtomicBool = AtomicBool::new(false);
static RESTARTS: AtomicU8 = AtomicU8::new(0);
static TOTAL: AtomicU8 = AtomicU8::new(0);
static IMAGE: AtomicU64 = AtomicU64::new(0);
static SECOND: AtomicU64 = AtomicU64::new(0);
/// Seconds and code of the previous session, unless the user ended it.
static PREVIOUS: [AtomicU64; 5] = [const { AtomicU64::new(NONE) }; 5];
const NONE: u64 = u64::MAX;
/// The running watchdog: the first port of the ICH9 TCO timer, `TABLE`, or 0.
static WATCHDOG: AtomicU16 = AtomicU16::new(0);
/// The same watchdog while a failure must leave the machine stopped.
static WITHHELD: AtomicU16 = AtomicU16::new(0);
const TCO_CONTROL: u16 = 8;
const TCO_TIME: u16 = 0x12;
const TCO_HALT: u16 = 1 << 11;
/// Seconds until the watchdog resets the machine. Until the first tick, a slow
/// start gets more; `Program` refuses a timer that cannot do that.
const HANG: u32 = 20;
const SLOW_START: u32 = 120;
/// Marks the watchdog that the firmware describes in `PROGRAM`; no timer has
/// this port.
const TABLE: u16 = 1;
/// Written once by `find_watchdog`, before any other CPU or user code runs.
static mut PROGRAM: Option<Program> = None;
/// The time that runs in the watchdog of `PROGRAM`, or 0 while it stands still.
static TABLE_TIME: AtomicU32 = AtomicU32::new(0);

/// First thing in the kernel. A failure before the power tables are read still
/// stops the machine: there is no validated reset register yet.
pub fn adopt(info: &BootInfo) {
    // The line of the trial loader, so that `tools/release_image_gate.py` refuses this kernel
    // too and the medium cannot mix the two kinds.
    #[cfg(feature = "trial-installation")]
    serial::write(b"BOOT:TRIAL_INSTALLATION:NOT_A_RELEASE\n");
    #[cfg(feature = "trial-computer")]
    serial::write(b"BOOT:TRIAL_COMPUTER:NOT_A_RELEASE\n");
    // SAFETY: The loader's retained BootInfo page, identity mapped here, has
    // this extension in bounds; any bytes are a valid array.
    let bytes =
        unsafe { ((info.bootinfo_start + SESSION_OFFSET) as *const [u8; SESSION_SIZE]).read() };
    let Some(handoff) = Handoff::decode(&bytes) else {
        return serial::write(b"SESSION:NO_PAGE\n");
    };
    RESTARTS.store(handoff.current.restarts, Relaxed);
    TOTAL.store(handoff.current.total, Relaxed);
    IMAGE.store(handoff.current.image, Relaxed);
    ADOPTED.store(true, Relaxed);
    if let Some((state, seconds, code)) = handoff.previous {
        if state != State::Ordered {
            PREVIOUS[0].store(seconds.into(), Relaxed);
            for (to, from) in PREVIOUS[1..].iter().zip(code.as_words()) {
                to.store(from, Relaxed);
            }
        }
    }
    // A hang must not restart a machine that a failure may not restart.
    if handoff.current.exhausted() {
        WITHHELD.store(handoff.watchdog, Relaxed);
    } else if handoff.watchdog != 0 {
        WATCHDOG.store(handoff.watchdog, Relaxed);
        watch(SLOW_START);
    }
    let mut line = Line::new();
    line.push(b"SESSION:RESTARTS=")
        .decimal(handoff.current.restarts.into())
        .push(b":TOTAL=")
        .decimal(handoff.current.total.into())
        .push(b":PREVIOUS=");
    match handoff.previous {
        None => line.push(b"NONE"),
        Some((state, seconds, code)) => line
            .push(match state {
                State::Running => b"UNFINISHED".as_slice(),
                State::Ordered => b"ORDERED",
                State::Failed => b"FAILED",
            })
            .push(b":CODE=")
            .push(code.as_bytes())
            .push(b":SECONDS=")
            .decimal(seconds.into()),
    };
    serial::write(line.push(b"\n").as_bytes());
}

/// Keep the watchdog that the firmware describes, when its table is usable and no
/// other device has the registers. `is_device` tells whether the map lists a page
/// as registers. Only reports, see `prepare`.
pub fn find_watchdog(reader: &mut impl PhysicalRead, table: u64, is_device: impl Fn(u64) -> bool) {
    if table == 0 {
        return;
    }
    // SAFETY: CPL0 on the only CPU with IF=0, and no other user of the
    // configuration ports exists yet.
    let mut pci = unsafe { pci_core::Mechanism1::new() };
    let mut free = |program: &Program| {
        let registers = program.registers();
        !registers
            .iter()
            .any(|&(memory, start, end)| wdat::firmware_uses(power::fadt(), memory, start, end))
            && pci_core::windows::in_use(&mut pci, registers) == Ok(false)
    };
    match Program::read(table, reader) {
        Ok(program) if program.memory.is_none_or(is_device) && free(&program) => {
            // SAFETY: The single BSP writes this once, with IF=0, before `prepare`
            // makes the first reference to it.
            unsafe { ptr::addr_of_mut!(PROGRAM).write(Some(program)) };
            serial::write(b"WATCHDOG:TABLE_FOUND\n");
        }
        _ => serial::write(b"WATCHDOG:TABLE_REJECTED\n"),
    }
}

fn program() -> Option<&'static Program> {
    // SAFETY: Read-only since `find_watchdog`, see there.
    unsafe { (*ptr::addr_of!(PROGRAM)).as_ref() }
}

pub fn prepare(frames: &mut Frames<FRAME_COUNT>, kernel: &mut paging::Paging) {
    if !ADOPTED.load(Relaxed) {
        return;
    }
    kernel.map_session(frames, PAGE).expect("session page");
    MAPPED.store(true, Relaxed);
    if WATCHDOG.load(Relaxed) | WITHHELD.load(Relaxed) != 0 {
        return; // The timer of the chipset; the table may describe the same one.
    }
    // The table is used only where it was tested. That is in the TEST images; there
    // is no list of computers, because the loader does not pass on the model.
    let usable = |program: &&Program| {
        cfg!(feature = "test-watchdog-table")
            && program
                .memory
                .is_none_or(|page| kernel.map_watchdog(frames, page).is_ok())
    };
    let Some(program) = program().filter(usable) else {
        // A failure still restarts the machine; a complete hang does not.
        return serial::write(b"SESSION:NO_WATCHDOG\n");
    };
    for action in [Action::Stop, Action::ClearStatus, Action::AllowReset] {
        program.run(action, 0, &mut Hardware);
    }
    serial::write(b"WATCHDOG:TABLE\n");
    if current(State::Running, Code::NONE).exhausted() {
        WITHHELD.store(TABLE, Relaxed);
    } else {
        WATCHDOG.store(TABLE, Relaxed);
        watch(SLOW_START);
    }
}

/// With the 100 Hz clock; renews the length of the session every second.
pub fn tick(ticks: u64) {
    let second = ticks / 100;
    if SECOND.swap(second, Relaxed) == second {
        return;
    }
    let seconds = second.try_into().unwrap_or(u32::MAX);
    if MAPPED.load(Relaxed) {
        write(BEAT_OFFSET, &beat(seconds));
    }
    let record = current(State::Running, Code::NONE);
    let (restarts, total) = record.counts(seconds);
    if (restarts, total) != (record.restarts, record.total) {
        // The loader counts the next start in the same way.
        RESTARTS.store(restarts, Relaxed);
        TOTAL.store(total, Relaxed);
        let port = WITHHELD.swap(0, Relaxed);
        if port != 0 {
            WATCHDOG.store(port, Relaxed);
        }
    }
    watch(HANG);
    #[cfg(feature = "test-window-session-net-failure")]
    // Long enough to store the previous failure on a slow machine.
    if second == 15 {
        fail_for_test();
    }
}

/// One start for each way in which a session can end by itself.
#[cfg(feature = "test-window-session-net-failure")]
fn fail_for_test() {
    match TOTAL.load(Relaxed) {
        0 => panic!("test"),
        // SAFETY: Ends in the kernel's exception handler, which never returns.
        1 => unsafe { asm!("ud2", options(noreturn)) },
        2 => serial::fail(b"TEST_FAILURE"),
        // SAFETY: Stops this CPU for good; only the watchdog ends it.
        3 => unsafe { asm!("cli", "2: jmp 2b", options(noreturn)) },
        _ => serial::fail(b"TEST_FAILURE"),
    }
}

pub fn image() -> u64 {
    IMAGE.load(Relaxed)
}

/// How the previous session ended, unless the user ended it. A session without
/// a code just stopped: a hang, the watchdog or the reset button.
pub fn previous() -> Option<Incident> {
    let seconds = u32::try_from(PREVIOUS[0].load(Relaxed)).ok()?;
    let mut code = [0; 32];
    for (to, from) in code.as_chunks_mut::<8>().0.iter_mut().zip(&PREVIOUS[1..]) {
        *to = from.load(Relaxed).to_le_bytes();
    }
    Some(Incident {
        fault: if code[0] == 0 {
            FaultClass::Timeout
        } else {
            FaultClass::KernelPanic
        },
        service: None,
        restart: RestartOutcome::Restarted(TOTAL.load(Relaxed).into()),
        seconds,
        // Unknown when the loader chose another image: the handoff does not
        // name the one that failed.
        image: if RESTARTS.load(Relaxed) == 0 {
            0
        } else {
            image()
        },
        code,
    })
}

fn current(state: State, code: Code) -> Record {
    Record {
        state,
        restarts: RESTARTS.load(Relaxed),
        total: TOTAL.load(Relaxed),
        image: IMAGE.load(Relaxed),
        code,
    }
}

/// Start the watchdog again with this time.
fn watch(seconds: u32) {
    match (WATCHDOG.load(Relaxed), program()) {
        (0, _) => {}
        (TABLE, Some(program)) => {
            let count = program.count(seconds);
            if TABLE_TIME.swap(count, Relaxed) != count {
                program.run(Action::SetCount, count, &mut Hardware);
                program.run(Action::Start, count, &mut Hardware);
            }
            program.run(Action::Serve, count, &mut Hardware);
        }
        (port, _) => {
            // In units of 0.6 s; the timer resets the machine when it runs out
            // twice.
            power::out16(port + TCO_TIME, (seconds * 10).div_ceil(12) as u16);
            power::out16(
                port + TCO_CONTROL,
                power::in16(port + TCO_CONTROL) & !TCO_HALT,
            );
            power::out16(port, 1);
        }
    }
}

/// The machine may stay off or stopped from here.
fn unwatch() {
    WITHHELD.store(0, Relaxed);
    match (WATCHDOG.swap(0, Relaxed), program()) {
        (0, _) => {}
        (TABLE, Some(program)) => {
            program.run(Action::Stop, 0, &mut Hardware);
            TABLE_TIME.store(0, Relaxed);
        }
        (port, _) => power::out16(
            port + TCO_CONTROL,
            power::in16(port + TCO_CONTROL) | TCO_HALT,
        ),
    }
}

/// The registers of `PROGRAM`.
struct Hardware;

impl Registers for Hardware {
    fn read(&mut self, register: Register, width: u8) -> u32 {
        // SAFETY: `Program` passes only its own registers, aligned to their
        // width: ports outside the fixed devices of a PC, and offsets in the
        // page that `prepare` mapped uncached before the first use.
        unsafe {
            match (register, width) {
                (Register::Port(port), 1) => {
                    let value: u8;
                    asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
                    value.into()
                }
                (Register::Port(port), 2) => power::in16(port).into(),
                (Register::Port(port), _) => {
                    let value: u32;
                    asm!("in eax, dx", in("dx") port, out("eax") value, options(nomem, nostack, preserves_flags));
                    value
                }
                (Register::Memory(offset), 1) => window::<u8>(offset).read_volatile().into(),
                (Register::Memory(offset), 2) => window::<u16>(offset).read_volatile().into(),
                (Register::Memory(offset), _) => window::<u32>(offset).read_volatile(),
            }
        }
    }

    fn write(&mut self, register: Register, width: u8, value: u32) {
        // SAFETY: As in `read`.
        unsafe {
            match (register, width) {
                (Register::Port(port), 1) => {
                    asm!("out dx, al", in("dx") port, in("al") value as u8, options(nomem, nostack, preserves_flags));
                }
                (Register::Port(port), 2) => power::out16(port, value as u16),
                (Register::Port(port), _) => {
                    asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags));
                }
                (Register::Memory(offset), 1) => window::<u8>(offset).write_volatile(value as u8),
                (Register::Memory(offset), 2) => window::<u16>(offset).write_volatile(value as u16),
                (Register::Memory(offset), _) => window::<u32>(offset).write_volatile(value),
            }
        }
    }
}

fn window<T>(offset: u16) -> *mut T {
    (paging::WATCHDOG_WINDOW + u64::from(offset)) as *mut T
}

/// Record how the session ends.
pub fn end(state: State, code: &[u8]) {
    if state == State::Ordered {
        unwatch();
    }
    if ENDED.swap(true, Relaxed) {
        return;
    }
    let code = Code::new(code);
    for (to, from) in ENDED_WITH.iter().zip(code.as_words()) {
        to.store(from, Relaxed);
    }
    if MAPPED.load(Relaxed) {
        write(0, &current(state, code).encode());
    }
}

/// Give `show` the code with which the session ended.
#[cfg(feature = "native-window-session")]
pub fn with_code(show: fn(&[u8])) {
    let mut text = [0; CODE_SIZE];
    for (to, from) in text.as_chunks_mut::<8>().0.iter_mut().zip(&ENDED_WITH) {
        *to = from.load(Relaxed).to_le_bytes();
    }
    show(&text[..text.iter().position(|b| *b == 0).unwrap_or(CODE_SIZE)]);
}

pub fn resetting() -> bool {
    RESETTING.load(Relaxed)
}

/// Reset after a failure. Returns when the machine must stay stopped: no page
/// or too many restarts. Without a usable reset register it returns as well,
/// and the watchdog follows.
pub fn restart() {
    // SAFETY: Terminal CPL0 path; `power::reset` needs IF=0.
    unsafe { asm!("cli", options(nomem, nostack)) };
    end(State::Failed, b"UNNAMED");
    // The start that tries the desktop stays stopped with the reason on the screen. A restart
    // would hide it, and can start the system of the computer instead.
    // A trial installation is on such a computer too, and a disk that does not start will not
    // start at the next try either.
    if cfg!(any(
        feature = "native-window-session-try",
        feature = "trial-installation"
    )) {
        return unwatch();
    }
    if !ADOPTED.load(Relaxed) || RESETTING.swap(true, Relaxed) {
        return;
    }
    if current(State::Failed, Code::NONE).exhausted() {
        return serial::write_terminal(b"SESSION:STOPPED:RESTART_LIMIT\n");
    }
    serial::write_terminal(b"SESSION:RESTART\n");
    power::reset();
}

/// Uncached, so the bytes are in memory before the reset.
fn write(offset: usize, bytes: &[u8]) {
    for (i, byte) in bytes.iter().enumerate() {
        // SAFETY: `MAPPED` holds: a kernel-only device mapping of the reserved
        // page, and both callers stay within `PAGE_USED`.
        unsafe {
            ((paging::SESSION_WINDOW + (offset + i) as u64) as *mut u8).write_volatile(*byte)
        };
    }
}

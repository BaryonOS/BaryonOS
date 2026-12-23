//! Restart after a failure (ADR-AUTOMATIC-RESET-20261222).
//!
//! Every failure of the kernel or of a critical service ends in `serial::fail`
//! or `serial::exit`. The product then writes why into the session page and
//! resets the machine, unless this image did so too often. All functions here
//! also run while the kernel fails: no lock, no allocation, no panic.
use super::{paging, power, FRAME_COUNT};
use crate::serial::{self, Line};
use boot_protocol::session::{
    beat, Code, Handoff, Record, State, BEAT_OFFSET, PAGE, SESSION_OFFSET, SESSION_SIZE,
};
use boot_protocol::BootInfo;
use core::{
    arch::asm,
    sync::atomic::{AtomicBool, AtomicU16, AtomicU64, AtomicU8, Ordering::Relaxed},
};
use kernel_core::Frames;
use system_journal::{FaultClass, Incident, RestartOutcome};

/// The loader reserved the page and counted this start.
static ADOPTED: AtomicBool = AtomicBool::new(false);
static MAPPED: AtomicBool = AtomicBool::new(false);
/// The first end counts; a failure while failing only halts.
static ENDED: AtomicBool = AtomicBool::new(false);
static RESETTING: AtomicBool = AtomicBool::new(false);
static RESTARTS: AtomicU8 = AtomicU8::new(0);
static TOTAL: AtomicU8 = AtomicU8::new(0);
static IMAGE: AtomicU64 = AtomicU64::new(0);
static SECOND: AtomicU64 = AtomicU64::new(0);
/// Seconds and code of the previous session, unless the user ended it.
static PREVIOUS: [AtomicU64; 5] = [const { AtomicU64::new(NONE) }; 5];
const NONE: u64 = u64::MAX;
/// First port of the running ICH9 TCO timer, or 0.
static WATCHDOG: AtomicU16 = AtomicU16::new(0);
/// The port of the watchdog while a failure must leave the machine stopped.
static WITHHELD: AtomicU16 = AtomicU16::new(0);
const TCO_CONTROL: u16 = 8;
const TCO_TIME: u16 = 0x12;
const TCO_HALT: u16 = 1 << 11;
/// In units of 0.6 s. The timer resets the machine when it runs out twice, so
/// after 20 s. Until the first tick, a slow start gets 120 s.
const HANG: u16 = 17;
const SLOW_START: u16 = 100;

/// First thing in the kernel. A failure before the power tables are read still
/// stops the machine: there is no validated reset register yet.
pub fn adopt(info: &BootInfo) {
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
    if handoff.watchdog == 0 {
        // A failure still restarts the machine; a complete hang does not.
        serial::write(b"SESSION:NO_WATCHDOG\n");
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

pub fn prepare(frames: &mut Frames<FRAME_COUNT>, kernel: &mut paging::Paging) {
    if ADOPTED.load(Relaxed) {
        kernel.map_session(frames, PAGE).expect("session page");
        MAPPED.store(true, Relaxed);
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
fn watch(time: u16) {
    let port = WATCHDOG.load(Relaxed);
    if port != 0 {
        power::out16(port + TCO_TIME, time);
        power::out16(
            port + TCO_CONTROL,
            power::in16(port + TCO_CONTROL) & !TCO_HALT,
        );
        power::out16(port, 1);
    }
}

/// The machine may stay off or stopped from here.
fn unwatch() {
    WITHHELD.store(0, Relaxed);
    let port = WATCHDOG.swap(0, Relaxed);
    if port != 0 {
        power::out16(
            port + TCO_CONTROL,
            power::in16(port + TCO_CONTROL) | TCO_HALT,
        );
    }
}

/// Record how the session ends.
pub fn end(state: State, code: &[u8]) {
    if state == State::Ordered {
        unwatch();
    }
    if MAPPED.load(Relaxed) && !ENDED.swap(true, Relaxed) {
        write(0, &current(state, Code::new(code)).encode());
    }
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

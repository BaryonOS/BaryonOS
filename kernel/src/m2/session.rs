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
    sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed},
};
use kernel_core::Frames;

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
    if MAPPED.load(Relaxed) {
        write(BEAT_OFFSET, &beat(second.try_into().unwrap_or(u32::MAX)));
    }
    #[cfg(feature = "test-window-session-net-failure")]
    if second == 10 {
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
        // SAFETY: Without an interrupt table the exception resets the CPU, like
        // a fault that the kernel cannot handle or record.
        3 => unsafe { asm!("lidt [{}]", "ud2", in(reg) &[0u8; 10], options(noreturn)) },
        _ => serial::fail(b"TEST_FAILURE"),
    }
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

/// Record how the session ends.
pub fn end(state: State, code: &[u8]) {
    if MAPPED.load(Relaxed) && !ENDED.swap(true, Relaxed) {
        write(0, &current(state, Code::new(code)).encode());
    }
}

pub fn resetting() -> bool {
    RESETTING.load(Relaxed)
}

/// Reset after a failure. Returns when the machine must stay stopped: no page,
/// too many restarts, no usable reset register, or a failure in here.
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

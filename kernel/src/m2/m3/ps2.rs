//! Capability/usercopy boundary for the fixed, polled PS/2 controller profile.
//! No scan decoding, focus, text or application policy belongs here.
use super::*;
use nieuw_os_display_client::wire::{self, SIZE};
use nieuw_os_ps2::{Controller, Fault, Ports, Progress};

#[cfg(feature = "test-window-session-ps2-late")]
static LATE_BLOCK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "test-window-session-ps2-late")]
struct LateProbe {
    owner: Option<(u64, u64)>,
    first_ticket: u64,
    absent_epoch: u64,
    retried: bool,
    ready: bool,
    key: bool,
}
#[cfg(feature = "test-window-session-ps2-late")]
fn late_fail() -> i64 {
    serial::write(b"PS2:TEST_LATE:FAIL\n");
    -15
}
struct Hardware;
impl Ports for Hardware {
    fn status(&mut self) -> u8 {
        #[cfg(feature = "test-window-session-ps2-late")]
        if LATE_BLOCK.load(core::sync::atomic::Ordering::Relaxed) {
            return 2;
        }
        let value: u8;
        // SAFETY: CPL0, fixed i8042 status port, serialized IF0 broker call.
        // Retain a compiler memory barrier around prevalidated usercopy.
        unsafe {
            asm!("in al, 0x64",out("al")value,options(nostack,preserves_flags));
        }
        value
    }
    fn read_data(&mut self) -> u8 {
        let value: u8;
        // SAFETY: Same fixed port pair; core checked OBF before consuming FIFO.
        unsafe {
            asm!("in al, 0x60",out("al")value,options(nostack,preserves_flags));
        }
        value
    }
    fn command(&mut self, value: u8) {
        // SAFETY: Fixed control port; core checked IBF and bounds every command.
        unsafe {
            asm!("out 0x64, al",in("al")value,options(nostack,preserves_flags));
        }
    }
    fn data(&mut self, value: u8) {
        // SAFETY: Fixed data port; only the core's closed initialization plan
        // supplies this byte. No user-provided command or data byte reaches it.
        unsafe {
            asm!("out 0x60, al",in("al")value,options(nostack,preserves_flags));
        }
    }
}
enum InputState {
    Resetting,
    Absent,
    Ready,
}
struct Runtime {
    #[cfg(feature = "test-window-session-ps2-late")]
    late: LateProbe,
    prepared: bool,
    owner: Option<(u64, u64)>,
    controller: Controller,
    started: u64,
    ready: u64,
    last_ready: u64,
    ps2: InputState,
    /// The last completed reset found no PS/2 keyboard. The next one changes that only when it
    /// completes too.
    without: bool,
    samples: u64,
    denied: u64,
    discarded: u64,
}
static mut INPUT: Runtime = Runtime {
    #[cfg(feature = "test-window-session-ps2-late")]
    late: LateProbe {
        owner: None,
        first_ticket: 0,
        absent_epoch: 0,
        retried: false,
        ready: false,
        key: false,
    },
    prepared: false,
    owner: None,
    controller: Controller::new(),
    started: 0,
    ready: 0,
    last_ready: 0,
    ps2: InputState::Resetting,
    without: false,
    samples: 0,
    denied: 0,
    discarded: 0,
};
fn runtime() -> &'static mut Runtime {
    // SAFETY: KERNEL held, IF0, serialized syscall lifecycle. No references escape
    // into scheduling and no caller buffer or pointer is retained here.
    unsafe { &mut *ptr::addr_of_mut!(INPUT) }
}
/// Does not touch ports or fabricate readiness. Reset starts only on authority.
pub fn prepare() {
    runtime().prepared = true;
}
/// Process death/full principal retirement; not delayed single-grant teardown.
pub fn detach(pid: u64) {
    let r = runtime();
    if r.owner.is_some_and(|o| o.0 == pid) {
        r.owner = None;
        r.controller.detach();
        #[cfg(feature = "usb-input")]
        crate::m2::xhci::forget();
    }
}
#[cfg(any(
    feature = "native-display-probe",
    feature = "native-system-materiaal-probe"
))]
pub fn counts() -> [u64; 5] {
    let r = runtime();
    [r.started, r.ready, r.samples, r.denied, r.discarded]
}
/// USB starts or runs, and nothing usable is connected.
#[cfg(feature = "native-window-session-net")]
pub const NOTHING_CONNECTED: u64 = 0x100 | 12;
/// Zero while a keyboard or mouse works or can still turn up at the start; otherwise 256 and
/// why USB gives no input.
#[cfg(feature = "usb-input")]
pub fn missing() -> u64 {
    if runtime().without && !crate::m2::xhci::input_ready() {
        0x100 | u64::from(crate::m2::xhci::missing())
    } else {
        0
    }
}
fn error(f: Fault) -> i64 {
    match f {
        Fault::Busy => -8,
        Fault::WrongTicket => -1,
        Fault::CounterExhausted => -7,
        Fault::NeedsReset => -14,
        _ => -15,
    }
}
fn call(s: &mut State, slot: usize, number: u64, a: [u64; 6]) -> Result<u64, i64> {
    let pid = s.processes[slot].pid;
    let key = m4::engine().check_input(pid, a[0]).map_err(|e| e.code())?;
    if !runtime().prepared {
        return Err(-14);
    }
    match number {
        0x82 => {
            if a[1..].iter().any(|n| *n != 0) {
                return Err(-1);
            }
            let r = runtime();
            // A new globally sole object proves the old object/grant retired.
            // It may not inherit old pending commands or a previous Ready.
            if r.owner != Some((pid, key)) {
                r.controller.detach();
                r.owner = Some((pid, key));
                #[cfg(feature = "usb-input")]
                crate::m2::xhci::forget();
            }
            let ticket = r.controller.begin_reset(s.ticks).map_err(error)?;
            #[cfg(feature = "test-window-session-ps2-late")]
            {
                if r.late.owner.is_none() {
                    r.late.owner = Some((pid, key));
                    r.late.first_ticket = ticket;
                    LATE_BLOCK.store(true, core::sync::atomic::Ordering::Relaxed);
                    serial::write(b"PS2:TEST_LATE:BEGIN\n");
                } else {
                    if r.late.owner != Some((pid, key))
                        || ticket == r.late.first_ticket
                        || r.late.absent_epoch == 0
                        || r.late.retried
                    {
                        return Err(late_fail());
                    }
                    r.late.retried = true;
                    LATE_BLOCK.store(false, core::sync::atomic::Ordering::Relaxed);
                    serial::write(b"PS2:TEST_LATE:RETRY\n");
                }
            }
            r.started = r.started.saturating_add(1);
            r.ps2 = InputState::Resetting;
            Ok(ticket)
        }
        0x83 | 0x84 => {
            let (pointer, length) = if number == 0x83 {
                if a[1] == 0 || a[4] != 0 || a[5] != 0 {
                    return Err(-1);
                }
                (a[2], a[3])
            } else {
                if a[3..].iter().any(|n| *n != 0) {
                    return Err(-1);
                }
                (a[1], a[2])
            };
            if length != SIZE as u64 {
                return Err(-1);
            }
            if runtime().owner != Some((pid, key)) {
                return Err(-5);
            }
            // All writable pages/owner/effective rights validated before the
            // first status read, FIFO consumption or reset-progress command.
            let output = m4::plan(s, slot, pointer, SIZE as u64, true).map_err(|_| -3)?;
            let r = runtime();
            let mut hardware = Hardware;
            let bytes = if number == 0x83 {
                let progress = r.controller.poll_reset(a[1], s.ticks, &mut hardware);
                // The session continues without any input: the screen says why (#1854), and
                // both kinds are still looked for.
                #[cfg(feature = "usb-input")]
                let progress = progress.or_else(|fault| {
                    if r.controller.try_again(a[1], s.ticks) || crate::m2::xhci::starting() {
                        return Ok(Progress::Pending);
                    }
                    let report = r.controller.go_without(a[1]).map_err(|_| fault)?;
                    serial::write(b"PS2:ABSENT\n");
                    Ok(Progress::Absent(report))
                });
                let progress = progress.map_err(error)?;
                let (report, absent) = match progress {
                    Progress::Pending => return Err(-8),
                    Progress::Ready(report) => (report, false),
                    Progress::Absent(report) => (report, true),
                };
                #[cfg(feature = "test-window-session-ps2-late")]
                if absent {
                    if r.late.owner != Some((pid, key))
                        || report.ticket != r.late.first_ticket
                        || r.late.absent_epoch != 0
                        || r.late.retried
                        || !crate::m2::xhci::running()
                    {
                        return Err(late_fail());
                    }
                    r.late.absent_epoch = report.epoch;
                    serial::write(b"PS2:TEST_LATE:ABSENT\n");
                }
                r.without = absent;
                r.ps2 = if absent {
                    InputState::Absent
                } else {
                    InputState::Ready
                };
                #[cfg(feature = "test-window-session-ps2-late")]
                if !absent {
                    if r.late.owner != Some((pid, key))
                        || !r.late.retried
                        || report.ticket == r.late.first_ticket
                        || r.late.absent_epoch == 0
                        || report.epoch <= r.late.absent_epoch
                    {
                        return Err(late_fail());
                    }
                    if !r.late.ready {
                        r.late.ready = true;
                        serial::write(b"PS2:TEST_LATE:READY\n");
                    }
                }
                if !absent && r.last_ready != report.ticket {
                    r.last_ready = report.ticket;
                    r.ready = r.ready.saturating_add(1);
                    r.discarded = r.discarded.saturating_add(u64::from(report.discarded));
                    if !report.mouse {
                        serial::write(b"PS2:NO_MOUSE\n");
                    }
                }
                wire::Reset {
                    ticket: report.ticket,
                    epoch: report.epoch,
                    absent,
                    discarded: report.discarded,
                    operations: report.operations,
                }
                .encode()
                .map_err(|_| -15)?
            } else {
                let sample = r
                    .controller
                    .read_sample(&mut hardware)
                    .map_err(error)?
                    .ok_or(-8)?;
                #[cfg(feature = "test-window-session-ps2-late")]
                if sample.status & 0xe0 == 0 && sample.byte == 0x02 {
                    if r.late.owner != Some((pid, key))
                        || !r.late.ready
                        || sample.epoch <= r.late.absent_epoch
                    {
                        return Err(late_fail());
                    }
                    if !r.late.key {
                        r.late.key = true;
                        serial::write(b"PS2:TEST_LATE:KEY\n");
                    }
                }
                r.samples = r.samples.saturating_add(1);
                wire::Sample {
                    epoch: sample.epoch,
                    sequence: sample.sequence,
                    status: sample.status,
                    byte: sample.byte,
                }
                .encode()
                .map_err(|_| -15)?
            };
            let mut out = [0; 320];
            out[..SIZE].copy_from_slice(&bytes);
            m4::write_plan(&output, &out);
            Ok(SIZE as u64)
        }
        // One change of a USB keyboard or mouse for the same input owner, -8 when there is none.
        0x85 => {
            const LENGTH: usize = 4;
            if a[2] != LENGTH as u64 || a[3..].iter().any(|n| *n != 0) {
                return Err(-1);
            }
            if runtime().owner != Some((pid, key)) {
                return Err(-5);
            }
            let output = m4::plan(s, slot, a[1], LENGTH as u64, true).map_err(|_| -3)?;
            let mut out = [0; 320];
            // A stopped controller still owes the reader its release-all record.
            #[cfg(feature = "usb-input")]
            let change = crate::m2::xhci::next();
            #[cfg(not(feature = "usb-input"))]
            let change = None::<[u8; LENGTH]>;
            #[cfg(feature = "usb-input")]
            let ready = match runtime().ps2 {
                InputState::Resetting => crate::m2::xhci::input_ready(),
                InputState::Absent => crate::m2::xhci::input_ready(),
                InputState::Ready => true,
            };
            #[cfg(not(feature = "usb-input"))]
            let ready = matches!(runtime().ps2, InputState::Ready);
            out[..LENGTH].copy_from_slice(&change.ok_or(if ready { -8 } else { -14 })?);
            m4::write_plan(&output, &out);
            Ok(LENGTH as u64)
        }
        _ => Err(-2),
    }
}
pub fn syscall(s: &mut State, slot: usize, number: u64, args: [u64; 6]) -> (i64, u64) {
    match call(s, slot, number, args) {
        Ok(value) => (0, value),
        Err(error) => {
            if error != -8 {
                let r = runtime();
                r.denied = r.denied.saturating_add(1);
            }
            (error, 0)
        }
    }
}

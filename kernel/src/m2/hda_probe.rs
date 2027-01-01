//! The trial of the sound card: start, two seconds of sound, stop, and what goes wrong. The
//! machine says with a test device `edu` at a place of its own which case this is. Everything that
//! only a trial does to the card is here; `hda` calls it. With `native-hda-beside` the trial of the
//! disk runs it, beside a disk and USB that work.
use super::{
    clock::Clock,
    hda::{self, Refused, Sound},
    iommu, paging, power, FRAME_COUNT,
};
use crate::serial;
use baryon_os_hda::{card::Status, codec::Kind};
use boot_protocol::{acpi::Discovery, MemoryMap};
use core::{
    hint::spin_loop,
    sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
};
use kernel_core::{Frames, Owner, PAGE};
use pci_core::{Mechanism1, PciAddress, PciConfigAccess};

/// The device `edu`.
const EDU: u32 = 0x11e8_1234;
/// Places of it on bus 0, from this one on, in the order of the cases.
const FIRST: u8 = if cfg!(feature = "native-hda-beside") {
    20
} else {
    16
};
/// The IOMMU records what the card does wrong.
const RECORDS: u32 = 1;
/// The firmware left the card running.
const USED: u32 = 1 << 1;
/// The codec at address 0 never answers.
const SILENT_CODEC: u32 = 1 << 2;
/// The card writes its answers to a page that is not its own.
const ASTRAY: u32 = 1 << 3;
/// Bus mastering reads as on after the stop.
const STAYS_ON: u32 = 1 << 4;
const FAULT: u32 = 1 << 5;
const POWER_OFF: u32 = 1 << 6;
/// A stop halfway the sound.
const HALFWAY: u32 = 1 << 7;
/// A restart halfway the sound.
const RESTART: u32 = 1 << 8;
/// The sound is cut while the card starts, and the kernel goes on.
const CUT_EARLY: u32 = 1 << 9;
/// The sound service ends while its sound plays.
#[cfg(feature = "test-h03-audio-hda")]
const SERVICE_GONE: u32 = 1 << 10;
/// No page is free when the card gets its entry in the IOMMU.
#[cfg(feature = "native-hda-beside")]
const NO_MEMORY: u32 = 1 << 11;
static CASE: AtomicU32 = AtomicU32::new(0);
static GUARD: AtomicU64 = AtomicU64::new(0);

/// 200 periods of 10 ms.
const PERIODS: u32 = 200;
const FRAMES_IN_PERIOD: u32 = 480;
const TICK_US: u64 = 10_000;
const LIMIT_US: u64 = 10_000_000;
const FILL: u8 = 0x3c;

fn is(case: u32) -> bool {
    CASE.load(Relaxed) & case != 0
}
#[cfg(feature = "test-h03-audio-hda")]
pub fn service_gone() -> bool {
    is(SERVICE_GONE)
}
#[cfg(feature = "native-hda-beside")]
pub fn no_memory() -> bool {
    is(NO_MEMORY)
}
/// Nothing gives these pages back: the disk and USB have all that they need.
#[cfg(feature = "native-hda-beside")]
pub fn use_up(frames: &mut Frames<FRAME_COUNT>) {
    if is(NO_MEMORY) {
        let mut pages = [0; 256];
        while frames
            .allocate_many(Owner::Kernel, &mut pages, |_| {})
            .is_ok()
        {}
        while frames.allocate(Owner::Kernel, |_| {}).is_ok() {}
    }
}
/// Whether a card that got no entry reaches nothing. Its place is the one in tools/run_nvme.py.
#[cfg(feature = "native-hda-beside")]
pub fn kept_off() -> bool {
    let place = PciAddress {
        segment: 0,
        bus: 0,
        device: 27,
        function: 0,
    };
    // SAFETY: CPL0 on the one CPU, IF=0, and the value is dropped here.
    let command = unsafe { Mechanism1::new() }.read_u32(place, 4);
    matches!(iommu::state(27 << 3), Some((false, Ok(None))))
        && command.is_ok_and(|command| command & 6 == 0)
}
/// How the computer ends halfway the sound, when the trial of the disk does that.
#[cfg(feature = "native-hda-beside")]
pub fn ending() -> Option<fn()> {
    if is(POWER_OFF) {
        Some(power::off)
    } else if is(RESTART) {
        Some(power::reset)
    } else {
        None
    }
}
pub fn records() -> bool {
    is(RECORDS)
}
static STOPPING: AtomicU32 = AtomicU32::new(0);
pub fn stuck() -> u16 {
    if is(STAYS_ON) && STOPPING.load(Relaxed) != 0 {
        4
    } else {
        0
    }
}
/// Address of the page for answers.
const ANSWERS: u64 = 0x50;
pub fn write(offset: u64, value: u32) -> u32 {
    if is(ASTRAY) && offset == ANSWERS {
        GUARD.load(Relaxed) as u32
    } else {
        value
    }
}
pub fn read(offset: u64, value: u32) -> u32 {
    if is(ASTRAY) && offset == ANSWERS {
        iommu::IOVA_BASE as u32
    } else {
        value
    }
}
/// Sends the commands for the codec at address 0 to one that does not exist.
pub fn command(address: u64, value: u32) -> u32 {
    let commands = iommu::IOVA_BASE + PAGE..iommu::IOVA_BASE + 2 * PAGE;
    if is(SILENT_CODEC) && commands.contains(&address) && value != 0 && value >> 28 == 0 {
        value | 14 << 28
    } else {
        value
    }
}
/// After a cut: 300 ms more for the recording, which shows whether the sound goes on.
pub fn listen() {
    if let Some(clock) = Clock::calibrate() {
        let end = clock.now_us() + 300_000;
        while clock.now_us() < end {
            spin_loop();
        }
        say(if hda::runs() {
            b"CUT:STILL_RUNS"
        } else {
            b"CUT"
        });
    }
}

/// Never 0, and no frame looks like the one before or a period earlier.
fn frame(number: u32) -> u32 {
    (number + 1).wrapping_mul(0x9e37_79b1) | 0x0001_0001
}

fn stop(reason: &[u8]) -> ! {
    serial::fail_in(b"HDA", reason)
}
fn say(name: &[u8]) {
    serial::write(b"HDA:");
    serial::write(name);
    serial::write(b"\n");
}

pub struct Opened {
    sound: Sound,
    clock: Clock,
    /// A page of the kernel, filled, that the card must not change.
    guard: u64,
}
struct Trial<F> {
    sound: Sound,
    clock: Clock,
    next: u64,
    longest: u64,
    halfway: bool,
    /// What else the computer does after each tick. True: half of the sound was given.
    beside: F,
}
impl<F: FnMut(bool)> Trial<F> {
    /// The next tick of the kernel.
    fn tick(&mut self) -> Option<Status> {
        while self.clock.now_us() < self.next {
            spin_loop();
        }
        // As a timer: a tick that was missed does not come later.
        let before = self.clock.now_us();
        self.next = before + TICK_US;
        let status = self.sound.tick();
        self.longest = self.longest.max(self.clock.now_us() - before);
        (self.beside)(self.halfway);
        status
    }
    fn until(&mut self, wanted: impl Fn(Status) -> bool) -> Option<Status> {
        let end = self.clock.now_us() + LIMIT_US;
        loop {
            let status = self.tick()?;
            if wanted(status) {
                return Some(status);
            }
            if self.clock.now_us() > end {
                stop(b"TIME");
            }
        }
    }
    fn play(&mut self) {
        let mut sent = 0;
        while sent < PERIODS {
            // As many as fit, so that a late tick leaves no silence in between.
            loop {
                let first = sent * FRAMES_IN_PERIOD;
                match self.sound.card().submit(|at| frame(first + at as u32)) {
                    Ok(true) => sent += 1,
                    Ok(false) => break,
                    Err(_) => stop(b"SUBMIT"),
                }
                if sent == PERIODS / 2 || sent == PERIODS {
                    break;
                }
            }
            self.halfway = sent == PERIODS / 2;
            #[cfg(feature = "native-hda-beside")]
            if self.halfway && (is(FAULT) || ending().is_some()) {
                // One more: a silent period that still plays is not counted yet.
                let silent = self.sound.card().counts().silent;
                serial::hex(b"HDA:SILENT:", u64::from(silent) + 1);
            }
            if self.tick().is_none() {
                stop(b"SOUND_LOST");
            }
            if sent == PERIODS / 2 {
                if is(FAULT) {
                    say(b"FAULT");
                    // SAFETY: An invalid instruction; the handler of the kernel never returns.
                    unsafe { core::arch::asm!("ud2", options(noreturn)) }
                }
                if is(POWER_OFF) {
                    say(b"POWER_OFF");
                    power::off();
                    stop(b"STILL_ON");
                }
                if is(RESTART) {
                    say(b"RESTART");
                    power::reset();
                    stop(b"STILL_ON");
                }
                if is(HALFWAY) {
                    return;
                }
            }
        }
        while self.sound.card().queued() != 0 {
            if self.tick().is_none() {
                stop(b"SOUND_LOST");
            }
        }
        // Before the ticks below, whose silence is not a pause.
        #[cfg(feature = "native-hda-beside")]
        let silent = self.sound.card().counts().silent;
        // The codec of QEMU keeps up to 20 ms that the card already gave, and a stop loses them.
        for _ in 0..5 {
            if self.tick().is_none() {
                stop(b"SOUND_LOST");
            }
        }
        let counts = self.sound.card().counts();
        serial::hex(b"HDA:PLAYED:", counts.played.into());
        serial::hex(b"HDA:STARVED:", counts.starved.into());
        serial::hex(b"HDA:LATE:", counts.late.into());
        // A disk that is slow on the host can leave the card without sound for a period.
        #[cfg(feature = "native-hda-beside")]
        serial::hex(b"HDA:SILENT:", silent.into());
    }
}

fn marks() -> u32 {
    (0..11).fold(0, |marks, bit| {
        let place = PciAddress {
            segment: 0,
            bus: 0,
            device: FIRST + bit,
            function: 0,
        };
        // SAFETY: CPL0 on the one CPU, IF=0, and the value is dropped here.
        let id = unsafe { Mechanism1::new() }.read_u32(place, 0);
        let flag = 1 << bit;
        // Keep the existing beside fixture's device 30, without aliasing SERVICE_GONE.
        #[cfg(feature = "native-hda-beside")]
        let flag = if bit == 10 { NO_MEMORY } else { flag };
        marks | if id == Ok(EDU) { flag } else { 0 }
    })
}

/// Reads which case this is.
pub fn choose() {
    CASE.store(marks(), Relaxed);
}

pub fn open(
    discovery: &Discovery,
    memory: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
) -> Option<Opened> {
    say(b"BEGIN");
    choose();
    let clock = Clock::calibrate().unwrap_or_else(|| stop(b"NO_CLOCK"));
    let guard = frames
        .allocate(Owner::Kernel, |page| {
            paging::physical(page, |bytes| {
                // SAFETY: This page is ours alone, and this is its length.
                unsafe { bytes.write_bytes(FILL, PAGE as usize) }
            })
        })
        .unwrap_or_else(|_| stop(b"GUARD"));
    GUARD.store(guard, Relaxed);
    let sound = match hda::open(discovery, frames, paging, memory) {
        Ok(sound) => sound,
        Err(refused) => {
            match refused {
                Refused::Absent => say(b"ABSENT"),
                Refused::Isolation => say(b"REFUSED:ISOLATION"),
                _ => serial::hex(b"HDA:REFUSED:", refused as u64),
            }
            return None;
        }
    };
    say(b"CONTAINED");
    Some(Opened {
        sound,
        clock,
        guard,
    })
}

pub fn run(opened: Opened, beside: impl FnMut(bool)) {
    let Opened {
        sound,
        clock,
        guard,
    } = opened;
    if is(USED) {
        hda::left_running();
    }
    let mut trial = Trial {
        sound,
        clock,
        next: clock.now_us(),
        longest: 0,
        halfway: false,
        beside,
    };
    if is(CUT_EARLY) {
        for _ in 0..7 {
            trial.tick();
        }
        hda::cut();
    }
    let ready = trial.until(|status| status != Status::Starting);
    if is(CUT_EARLY) {
        if ready.is_some() {
            stop(b"STARTED_AGAIN");
        }
        return closed();
    }
    if is(ASTRAY) {
        if ready.is_some() {
            stop(b"ASTRAY_WORKS");
        }
        let untouched = paging::physical_read(guard, |bytes| {
            // SAFETY: Reads exactly this page.
            (0..PAGE as usize).all(|at| unsafe { bytes.add(at).read_volatile() } == FILL)
        });
        say(match (untouched, hda::recorded()) {
            (false, _) => stop(b"GUARD_TOUCHED"),
            (true, Ok(None)) => b"ASTRAY:REFUSED",
            (true, Ok(Some(fault))) if fault.address == guard && fault.write == Some(true) => {
                b"ASTRAY:RECORDED"
            }
            _ => stop(b"OTHER_FAULT"),
        });
        return closed();
    }
    if ready != Some(Status::Closed) {
        stop(b"NOT_READY");
    }
    say(b"READY");
    if trial.sound.card().open().is_err() {
        stop(b"OPEN");
    }
    match trial.until(|status| status != Status::Busy) {
        Some(Status::Open(Kind::Line)) => say(b"OUTPUT:LINE"),
        Some(Status::Open(Kind::Speaker)) => say(b"OUTPUT:SPEAKER"),
        Some(Status::Open(Kind::Headphones)) => say(b"OUTPUT:HEADPHONES"),
        _ => stop(b"NO_OUTPUT"),
    }
    trial.play();
    STOPPING.store(1, Relaxed);
    let asked = trial.sound.card().stop();
    // At once, whatever the card says about it.
    if hda::translated() {
        stop(b"OPEN_AFTER_STOP");
    }
    let stopped = trial.until(|status| status == Status::Stopped);
    match (asked.is_ok(), stopped) {
        (true, Some(_)) => say(b"STOPPED"),
        _ => say(b"STOP:NOT_CONFIRMED"),
    }
    STOPPING.store(0, Relaxed);
    if hda::recorded() != Ok(None) {
        stop(b"RECORDED");
    }
    serial::hex(b"HDA:LONGEST_US:", trial.longest);
    closed();
}

/// It no longer reaches memory or answers, and it stays so.
fn closed() {
    if hda::reaches() {
        stop(b"STILL_REACHES");
    }
    if !hda::wiped() {
        stop(b"SOUND_LEFT");
    }
    say(b"CLOSED");
}

//! The sound card of `hda` in the place of `snd`, for the trial of the sound service: calls 0xC0 and
//! 0xC1 and the end of the service are those of `snd`, and only this file knows the card.
//! TEST only (`test-h03-audio-hda`).
use super::{
    clock::Clock,
    hda::{self, Sound},
    hda_probe, paging, FRAME_COUNT,
};
use crate::serial;
use baryon_os_hda::{
    card::Status,
    codec::Kind,
    stream::{PERIOD_BYTES, QUEUE},
};
use boot_protocol::{acpi::Discovery, MemoryMap};
use core::{hint::spin_loop, ptr::addr_of_mut};
use kernel_core::Frames;

const TICK_US: u64 = 10_000;
const LIMIT_US: u64 = 10_000_000;
/// The service sends nothing for this long after its last sound, and the card runs on.
const LATE_US: u64 = 200_000;

struct Service {
    sound: Sound,
    clock: Clock,
    /// The time of the last look at which sound still waited.
    busy: Option<u64>,
    /// Stands for a service that sends on and on, until it ends.
    feeds: bool,
    told: bool,
    ended: bool,
}
static mut SERVICE: Option<Service> = None;

fn service() -> Option<&'static mut Service> {
    // SAFETY: One processor with IF=0. Each caller keeps the reference for one operation of the
    // kernel, which calls no other function here.
    unsafe { (*addr_of_mut!(SERVICE)).as_mut() }
}
fn stop(reason: &[u8]) -> ! {
    serial::fail_in(b"SND", reason)
}

impl Service {
    fn until(&mut self, wanted: Status) {
        let end = self.clock.now_us() + LIMIT_US;
        loop {
            let now = self.clock.now_us();
            match self.sound.tick() {
                Some(status) if status == wanted => return,
                Some(_) if now < end => {}
                _ => stop(b"CARD"),
            }
            while self.clock.now_us() < now + TICK_US {
                spin_loop();
            }
        }
    }
    fn open(&mut self) {
        if self.sound.card().open().is_err() {
            stop(b"OPEN");
        }
        self.until(Status::Open(Kind::Line));
    }
}

pub fn run(
    discovery: &Discovery,
    memory: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
) {
    hda_probe::choose();
    let (sound, clock) = match hda::open(discovery, frames, paging, memory) {
        Ok(sound) => (
            sound,
            Clock::calibrate().unwrap_or_else(|| stop(b"NO_CLOCK")),
        ),
        Err(hda::Refused::Absent) => return serial::write(b"SND:ABSENT\n"),
        Err(_) => stop(b"REFUSED"),
    };
    // SAFETY: One processor with IF=0, before `m3::start`: nothing else uses it yet.
    let service = unsafe { &mut *addr_of_mut!(SERVICE) }.insert(Service {
        sound,
        clock,
        busy: None,
        feeds: false,
        told: false,
        ended: false,
    });
    service.until(Status::Closed);
    service.open();
    serial::write(b"SND:PCM:READY\n");
}

pub fn attached() -> bool {
    service().is_some()
}

/// Every tick of the kernel, whatever the service does.
pub fn drain() {
    let Some(service) = service() else { return };
    if service.sound.tick().is_none() {
        stop(b"CARD");
    }
    // No more rounds than the card takes, whatever position it reports.
    for _ in 0..if service.feeds { QUEUE } else { 0 } {
        match service.sound.card().submit(|at| at as u32 | 1 << 16) {
            Ok(true) => {}
            Ok(false) => break,
            Err(_) => stop(b"SUBMIT"),
        }
    }
    if service.sound.card().queued() != 0 {
        service.busy = Some(service.clock.now_us());
    }
}

/// Lets the service end: with sound that still waits, or long after the last of it.
pub fn take_drain() -> bool {
    let Some(service) = service() else {
        return false;
    };
    let Some(busy) = service.busy.filter(|_| !service.told) else {
        return false;
    };
    let gone = hda_probe::service_gone();
    if gone != (service.sound.card().queued() != 0)
        || !gone && service.clock.now_us() < busy + LATE_US
    {
        return false;
    }
    let counts = service.sound.card().counts();
    serial::hex(b"SND:LATE:", counts.late.into());
    serial::write(if gone {
        b"SND:SERVICE:ENDS_WITH_SOUND\n"
    } else {
        b"SND:SERVICE:LATE\n"
    });
    service.told = true;
    true
}

pub enum Submit {
    Queued,
    Again,
    Invalid,
}

/// The page is the window that the service mapped. Nothing of it is read before the range is right.
pub fn submit(page: u64, offset: u64, length: u64) -> Submit {
    let Some(service) = service() else {
        return Submit::Invalid;
    };
    if nieuw_os_virtio_snd::pcm::submit_window(offset, length, PERIOD_BYTES as u32).is_err() {
        return Submit::Invalid;
    }
    match service.sound.card().status() {
        Status::Open(_) => {}
        Status::Busy => return Submit::Again,
        _ => return Submit::Invalid,
    }
    let sent = paging::physical_read(page, |page| {
        service.sound.card().submit(|at| {
            // SAFETY: `submit_window` checked the alignment and that all of it is in this page. The
            // read-only alias of the page lives for this call only, and each word is read once.
            unsafe {
                page.add(offset as usize + at * 4)
                    .cast::<u32>()
                    .read_volatile()
            }
        })
    });
    match sent {
        Ok(true) => {}
        Ok(false) => return Submit::Again,
        Err(_) => stop(b"SUBMIT"),
    }
    service.feeds = hda_probe::service_gone();
    service.busy = Some(service.clock.now_us());
    Submit::Queued
}

/// A card may take 40 us to stop its stream (specification, 4.5.4).
const STOP_US: u64 = 100;

/// The service ends: its sound stops in this call.
pub fn exit_fence() {
    let Some(service) = service() else { return };
    if service.sound.card().close().is_err() {
        stop(b"CLOSE");
    }
    let end = service.clock.now_us() + STOP_US;
    while hda::plays() {
        if service.clock.now_us() > end {
            stop(b"STILL_PLAYS");
        }
    }
    service.feeds = false;
    service.ended = true;
    serial::write(b"SND:EXIT:SILENT\n");
}

/// After the end of the service, a next one can play.
pub fn exit_reclaim() {
    let Some(service) = service().filter(|service| service.ended) else {
        return;
    };
    service.ended = false;
    service.until(Status::Closed);
    if service.sound.card().queued() != 0 {
        stop(b"SOUND_LEFT");
    }
    service.open();
    serial::write(b"SND:EXIT:READY_AGAIN\n");
}

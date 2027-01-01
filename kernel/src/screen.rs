//! HW-INV on the picture of the firmware (issue 2286): most computers have no serial
//! port, and then nobody saw the result. Every byte for the port also comes here.
//!
//! This is no display driver. The firmware chose the mode, nothing reads the picture and
//! only text is drawn. One processor with interrupts off runs this profile.
use crate::m2::{paging::Paging, FRAME_COUNT};
use boot_protocol::{
    graphics::FRAMEBUFFER_WINDOW,
    picture::{Picture, MAX_PICTURE, PICTURE_OFFSET, PICTURE_SIZE},
    BootInfo, MemoryMap,
};
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};
use kernel_core::Frames;
use ui_core::transcript::{rows, Page, HEADER};

const _: () = assert!(FRAMEBUFFER_WINDOW + MAX_PICTURE <= 1 << 30);

/// Room for the markers of the start and 1024 functions of 45 bytes.
const LOG: usize = 64 * 1024;
#[cfg(feature = "native-hw-inventory")]
mod text {
    pub const TITLE: &[u8] = b"Baryon OS hardware inventory";
    pub const BUSY: &[u8] =
        b"Busy. If this stays longer than two minutes: take a photo, then turn the computer off.";
    pub const DONE: &[u8] =
        b"Complete. Nothing was written to a disk. Take a photo, then turn the computer off.";
    pub const STOPPED: &[u8] =
        b"Stopped early. Nothing was written to a disk. Take a photo, then turn the computer off.";
}
#[cfg(feature = "native-nvme-look")]
mod text {
    pub const TITLE: &[u8] = b"Baryon OS first look at the disk";
    pub const BUSY: &[u8] =
        b"Busy. If a step takes longer than it says: take a photo, then hold the power button.";
    pub const DONE: &[u8] =
        b"Complete. This program sent no write command. Take a photo, then hold the power button.";
    pub const STOPPED: &[u8] =
        b"Stopped. This program sent no write command. Take a photo, then hold the power button.";
}
#[cfg(feature = "native-tpm-measure")]
mod text {
    pub const TITLE: &[u8] = b"Baryon OS measurement of the security chip";
    pub const BUSY: &[u8] =
        b"Busy. This can stand still for minutes. Nothing new for ten minutes: hold the power button.";
    pub const DONE: &[u8] =
        b"This part is complete. No disk was used. Take a photo, then hold the power button.";
    pub const STOPPED: &[u8] =
        b"Stopped early. No disk was used. Take a photo, then hold the power button.";
}
use text::{BUSY as BUSY_TEXT, DONE, STOPPED, TITLE};
const REFUSED: &[u8] = b"This display cannot show the result. Only the serial port gets it.";
const TOO_SMALL: &[u8] =
    b"This screen is too small: the rows just before the last one are not shown.";

struct State {
    log: [u8; LOG],
    length: usize,
    /// Start of the line that is not complete yet, and the row where it comes.
    line: usize,
    row: usize,
    picture: Option<Picture>,
}
struct Shared(UnsafeCell<State>);
// SAFETY: `with` gives the only access, and refuses one within another.
unsafe impl Sync for Shared {}
static STATE: Shared = Shared(UnsafeCell::new(State {
    log: [0; LOG],
    length: 0,
    line: 0,
    row: 0,
    picture: None,
}));
static BUSY: AtomicBool = AtomicBool::new(false);
/// Where the picture is now. Zero: there is none.
static WINDOW: AtomicU64 = AtomicU64::new(0);
/// `open` looked for a picture.
static OPENED: AtomicBool = AtomicBool::new(false);

/// A fault while drawing comes back here through its own report, and then gets nothing.
fn with(action: impl FnOnce(&mut State)) {
    if BUSY.swap(true, Relaxed) {
        return;
    }
    // SAFETY: One processor with interrupts off, and BUSY refuses a second borrow.
    action(unsafe { &mut *STATE.0.get() });
    BUSY.store(false, Relaxed);
}

fn shown() -> bool {
    WINDOW.load(Relaxed) != 0
}

/// Where the firmware put the picture. Zero: there is none.
#[cfg(any(feature = "native-nvme-look", feature = "native-tpm-measure"))]
pub fn base() -> u64 {
    let mut base = 0;
    with(|state| base = state.picture.map_or(0, |picture| picture.base));
    base
}

/// Whether the run can do without the serial port: there is a picture, or that is not known yet.
pub fn replaces_serial() -> bool {
    shown() || !OPENED.load(Relaxed)
}

/// Starts on the picture that the loader recorded. The page tables are still those of the
/// firmware. They are assumed to map the picture at its own address, as the firmware needs
/// for its own text; nothing confirms that. `map` is the memory map of the firmware.
pub fn open(info: &BootInfo, map: &[u8]) {
    OPENED.store(true, Relaxed);
    let address = info.bootinfo_start + PICTURE_OFFSET;
    // SAFETY: The checked header names the retained, mapped BootInfo page. The record lies
    // in it, any bytes are a valid array, and nothing else has a reference to it.
    let bytes = unsafe { (address as *const [u8; PICTURE_SIZE]).read() };
    let Some(picture) = Picture::decode(&bytes) else {
        return;
    };
    let clear = MemoryMap::new(map, info.descriptor_size, info.descriptor_version)
        .is_ok_and(|map| picture.is_clear_of(&map));
    if !clear {
        crate::serial::write(b"SCREEN:REFUSED:MEMORY_MAP\n");
        return;
    }
    with(|state| state.picture = Some(picture));
    WINDOW.store(picture.base, Relaxed);
    with(|state| compose(state, BUSY_TEXT));
}

/// Reserves the place of the picture in the page tables of the kernel.
pub fn map(paging: &mut Paging, frames: &mut Frames<FRAME_COUNT>) {
    let mut picture = None;
    with(|state| picture = state.picture);
    // Outside `with`, so that a failure in here can still reach the screen.
    if picture.is_some_and(|picture| paging.map_picture(frames, &picture).is_err()) {
        crate::serial::write(b"SCREEN:REFUSED:MAPPING\n");
        // The place of the firmware still works here, so the screen can say it first.
        with(|state| {
            compose(state, REFUSED);
            state.picture = None;
        });
    }
}

/// The page tables of the kernel are in use.
pub fn moved() {
    with(|state| {
        let window = state.picture.map_or(0, |_| FRAMEBUFFER_WINDOW);
        WINDOW.store(window, Relaxed);
    });
}

/// Keeps `bytes` and draws every line that they complete.
pub fn write(bytes: &[u8]) {
    with(|state| {
        for &byte in bytes {
            let Some(place) = state.log.get_mut(state.length) else {
                return;
            };
            *place = byte;
            state.length += 1;
            if byte == b'\n' {
                draw_line(state);
                state.line = state.length;
            }
        }
    });
}

/// Draws the line that just ended. After a full screen the next line starts at the top.
fn draw_line(state: &mut State) {
    let Some(picture) = state.picture.filter(|_| shown()) else {
        return;
    };
    let Some(page) = Page::fit(picture.width, picture.height, 0) else {
        return;
    };
    for row in rows(&state.log[state.line..state.length]) {
        if state.row >= page.capacity() {
            state.row = 0;
            clear(&picture, &page);
            status(&picture, &page, BUSY_TEXT);
        }
        page.row(state.row, &row, |x, y, lit| put(&picture, x, y, lit));
        state.row += 1;
    }
}

/// Leaves only the title.
fn clear(picture: &Picture, page: &Page) {
    for y in 0..picture.height {
        for x in 0..picture.width {
            put(picture, x, y, false);
        }
    }
    page.header(0, TITLE, |x, y, lit| put(picture, x, y, lit));
}

fn status(picture: &Picture, page: &Page, text: &[u8]) {
    page.header(1, text, |x, y, lit| put(picture, x, y, lit));
}

/// The whole log in text that is as large as fits. The computer stops after this.
pub fn finish(complete: bool) {
    with(|state| compose(state, if complete { DONE } else { STOPPED }));
}

fn compose(state: &mut State, text: &[u8]) {
    let Some(picture) = state.picture.filter(|_| shown()) else {
        return;
    };
    let log = &state.log[..state.length];
    let count = rows(log).count();
    let Some(page) = Page::fit(picture.width, picture.height, count) else {
        return;
    };
    clear(&picture, &page);
    let draw = |x, y, lit| put(&picture, x, y, lit);
    const _: () = assert!(HEADER >= 3);
    // The end says how it went, so rows before it are left out when all do not fit.
    let last = page.capacity() - 1;
    if count > page.capacity() {
        page.header(2, TOO_SMALL, draw);
    }
    for (index, row) in rows(log).enumerate() {
        if index < last {
            page.row(index, &row, draw);
        } else if index == count - 1 {
            page.row(last, &row, draw);
        }
    }
    // Last, so that it never stands above a log that is not complete yet.
    status(&picture, &page, text);
}

fn put(picture: &Picture, x: u32, y: u32, lit: bool) {
    let window = WINDOW.load(Relaxed);
    let Some(offset) = picture.offset(x, y).filter(|_| window != 0) else {
        return;
    };
    // SAFETY: `Picture` keeps every offset within `mapped_len`. WINDOW is the
    // place of those bytes: the address of the firmware under its page tables, and under
    // those of the kernel the pages of `map_picture`. The memory map gave them to nothing
    // else, and no reference to them exists.
    unsafe {
        ((window + offset) as *mut u32).write_volatile(if lit { 0x00ff_ffff } else { 0 });
    }
}

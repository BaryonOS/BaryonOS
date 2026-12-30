//! What a person sees of the HW-INV loader (issue 2286), and the picture for the kernel.
//! The firmware writes the text. This start never asks for another display mode.
use super::{aligned, Firmware};
use boot_protocol::{display_modes::gop_pixel_format, picture::{Picture, PICTURE_SIZE}, MemoryMap};
use core::{
    mem::size_of,
    ptr,
    sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed},
};
use r_efi::{
    efi,
    protocols::{graphics_output as gop, simple_text_output::Protocol},
};

// Every product loader has one of these.
#[cfg(any(feature = "framebuffer", feature = "signed-boot", feature = "smp-handoff"))]
compile_error!("hw-inventory is a loader of its own, never part of a product loader");

static CONSOLE: AtomicPtr<Protocol> = AtomicPtr::new(ptr::null_mut());
const NO_PICTURE: &[u8] =
    b"This display cannot show the result. Only the serial port gets it.\r\n";
static HANDED_OVER: AtomicBool = AtomicBool::new(false);

/// # Safety
/// `console` comes from the live system table. `close` follows before the firmware is first
/// asked to leave.
pub unsafe fn open(console: *mut Protocol) {
    if aligned(console) {
        CONSOLE.store(console, Relaxed);
        write(b"\r\nBaryon OS hardware inventory\r\nNothing is written to a disk.\r\n\
            If this text stays longer than two minutes, the start failed.\r\n");
    }
}

pub fn close() {
    CONSOLE.store(ptr::null_mut(), Relaxed);
}

pub fn stopped(code: &[u8]) {
    write(b"\r\nStopped before the inventory began: ");
    write(code);
    write(b"\r\nTake a photo, then turn the computer off.\r\n");
}

fn write(text: &[u8]) {
    let console = CONSOLE.load(Relaxed);
    if console.is_null() {
        return;
    }
    for &byte in text {
        let mut character = [u16::from(byte), 0];
        // SAFETY: `open` promises a live protocol until `close`. The text ends with a zero
        // and outlives the call. A display that refuses it leaves the serial markers.
        let _ = unsafe { ((*console).output_string)(console, character.as_mut_ptr()) };
    }
}

/// Whether the kernel gets a picture.
pub fn handed_over() -> bool {
    HANDED_OVER.load(Relaxed)
}

/// The first picture that can be drawn on, in the mode that the firmware chose. Call this
/// after the last text: writing it may change the mode.
pub fn picture(fw: &Firmware) -> Option<Picture> {
    let (mut picture, count) = find(fw);
    if count > 1 {
        write(b"The result comes on one screen. Look at every screen of this computer.\r\n");
        picture = find(fw).0;
    }
    HANDED_OVER.store(picture.is_some(), Relaxed);
    if picture.is_none() {
        write(NO_PICTURE);
    }
    picture
}

/// Takes the picture back when the memory map gives its pages to something else.
/// `record` is the place of the picture in the BootInfo page, which nothing else uses yet.
pub fn check(record: &mut [u8; PICTURE_SIZE], map: Option<MemoryMap<'_>>) {
    let Some(picture) = Picture::decode(record) else {
        return;
    };
    if !map.is_some_and(|map| picture.is_clear_of(&map)) {
        *record = [0; PICTURE_SIZE];
        HANDED_OVER.store(false, Relaxed);
        write(NO_PICTURE);
    }
}

/// The first picture that can be drawn on, and how many there are. The firmware can offer
/// one picture more than once.
fn find(fw: &Firmware) -> (Option<Picture>, usize) {
    let mut guid = gop::PROTOCOL_GUID;
    let (mut count, mut handles) = (0, ptr::null_mut());
    // SAFETY: Live boot services with valid output slots. The firmware allocates the list.
    let status = unsafe {
        (fw.services().locate_handle_buffer)(
            efi::BY_PROTOCOL,
            &mut guid,
            ptr::null_mut(),
            &mut count,
            &mut handles,
        )
    };
    if status != efi::Status::SUCCESS || !aligned(handles) {
        return (None, 0);
    }
    let pictures = (0..count).filter_map(|index| {
        let mut protocol = ptr::null_mut();
        // SAFETY: The firmware returned `count` handles, and the output slot is valid.
        let status = unsafe {
            (fw.services().handle_protocol)(*handles.add(index), &mut guid, &mut protocol)
        };
        (status == efi::Status::SUCCESS)
            .then(|| current(protocol.cast()))
            .flatten()
    });
    let found = pictures.fold((None, 0), |(first, count), picture| {
        let other = first != Some(picture);
        (first.or(Some(picture)), count + usize::from(other))
    });
    // SAFETY: This is the list from above, and nothing refers to it any more.
    let _ = unsafe { (fw.services().free_pool)(handles.cast()) };
    found
}

fn current(protocol: *const gop::Protocol) -> Option<Picture> {
    if !aligned(protocol) {
        return None;
    }
    // SAFETY: The GUID identifies GOP. The firmware owns these live records; each pointer is
    // checked before it is read, and only numbers are copied.
    let (mode, info) = unsafe {
        let mode = (*protocol).mode;
        if !aligned(mode) || (*mode).size_of_info < size_of::<gop::ModeInformation>() {
            return None;
        }
        let info = (*mode).info;
        if !aligned(info) {
            return None;
        }
        (*mode, *info)
    };
    let mask = info.pixel_information;
    gop_pixel_format(
        info.pixel_format,
        [
            mask.red_mask,
            mask.green_mask,
            mask.blue_mask,
            mask.reserved_mask,
        ],
    )?;
    Picture::new(
        mode.frame_buffer_base,
        mode.frame_buffer_size as u64,
        [
            info.horizontal_resolution,
            info.vertical_resolution,
            info.pixels_per_scan_line,
        ],
    )
}

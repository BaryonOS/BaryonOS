//! The screen of the firmware, for a person. A computer without a screen has only the
//! serial markers.
use core::{
    ptr,
    sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed},
};
use r_efi::protocols::simple_text_output::Protocol;

/// Null before the system table is checked, after the last text, and from the first call
/// of ExitBootServices: from then on UEFI allows no console.
static CONSOLE: AtomicPtr<Protocol> = AtomicPtr::new(ptr::null_mut());
/// The loader tried to write to the disk with the store.
static WRITTEN: AtomicBool = AtomicBool::new(false);

pub fn open(console: *mut Protocol) {
    CONSOLE.store(console, Relaxed);
}

pub fn close() {
    open(ptr::null_mut());
}

pub fn disk_written() {
    WRITTEN.store(true, Relaxed);
}

/// Writes ASCII text on a cleared screen.
pub fn show(text: &[&[u8]]) {
    let address = CONSOLE.load(Relaxed);
    if !super::aligned(address) {
        return;
    }
    // SAFETY: The live system table named this protocol; checked null/alignment,
    // and no other reference to it exists.
    let console = unsafe { &*address };
    // SAFETY: Live protocol of the firmware, before ExitBootServices.
    let _ = unsafe { (console.clear_screen)(address) };
    for &byte in text.iter().copied().flatten() {
        let mut character = [u16::from(byte), 0];
        // SAFETY: As above; the text ends with a zero and outlives the call.
        let _ = unsafe { (console.output_string)(address, character.as_mut_ptr()) };
    }
}

/// The text of a start that stops. No later one replaces it.
pub fn last(text: &[&[u8]]) {
    show(text);
    close();
}

/// Every end of the loader comes here. An end with its own text showed it before.
pub fn end(code: &[u8]) {
    let (wrong, advice): (&[u8], &[u8]) = match code {
        b"NO_STORE" => (
            b"Baryon OS was not found on a disk of this computer.\r\n",
            b"Check that the disk is connected, and switch the computer off and on again.\r\n",
        ),
        b"NO_VALID_SLOT" => (
            b"No system on this disk is whole and allowed to start.\r\n",
            b"Start the computer from the installation medium to see if it can install again.\r\n",
        ),
        _ => (
            b"Something went wrong before the system could start.\r\n",
            b"Switch the computer off and on again. If this text comes back, start the\r\n\
              computer from a new installation medium to see if it can install again.\r\n",
        ),
    };
    let disk: &[u8] = if WRITTEN.load(Relaxed) {
        b""
    } else {
        b"Nothing on the disk was changed.\r\n"
    };
    last(&[
        b"Baryon OS did not start.\r\n\r\n",
        wrong,
        disk,
        advice,
        b"\r\nReason: ",
        code,
        b"\r\n",
    ]);
}

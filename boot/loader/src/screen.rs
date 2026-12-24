//! The text a person sees when the loader stops. It says what happened and what to do,
//! and names the same reason as the serial line. It never changes the decision to stop.
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use r_efi::{efi, protocols::simple_text_output::Protocol};

/// The console of the firmware, as long as firmware services may be used and nothing
/// has been said.
static CONSOLE: AtomicPtr<Protocol> = AtomicPtr::new(core::ptr::null_mut());
/// The loader itself chose a mode of the display.
pub static RESIZED: AtomicBool = AtomicBool::new(false);

/// # Safety
/// `console` comes from the live system table. `close` follows before the firmware is
/// first asked to leave.
pub unsafe fn open(console: *mut Protocol) {
    if super::aligned(console) {
        CONSOLE.store(console, Relaxed);
    }
}

pub fn close() {
    CONSOLE.store(core::ptr::null_mut(), Relaxed);
}

/// Writes ASCII text on a cleared screen. Only the first call does, so that a general
/// reason does not replace an exact one. A computer without a screen has only the serial
/// markers.
pub fn show(text: &[&[u8]]) {
    let console = CONSOLE.swap(core::ptr::null_mut(), Relaxed);
    if console.is_null() {
        return;
    }
    // SAFETY: `open` promises a live protocol until `close`; the loader is single-threaded
    // and holds no other reference to it.
    let functions = unsafe { &*console };
    // In a smaller display mode the place of the text can lie outside the picture. The
    // firmware sets its own display mode again only when the text mode really changes.
    if RESIZED.load(Relaxed) && super::aligned(functions.mode) {
        // SAFETY: The firmware owns this live record; no reference to it is kept.
        let (count, current) = unsafe { ((*functions.mode).max_mode, (*functions.mode).mode) };
        for mode in (0..count.min(32)).filter(|mode| *mode != current) {
            // SAFETY: Live protocol of the firmware, before ExitBootServices.
            if unsafe { (functions.set_mode)(console, mode as usize) } == efi::Status::SUCCESS {
                break;
            }
        }
        // SAFETY: As above. Without it the text stands in the other mode.
        let _ = unsafe { (functions.set_mode)(console, current as usize) };
    }
    // SAFETY: Live protocol of the firmware, before ExitBootServices.
    let _ = unsafe { (functions.clear_screen)(console) };
    for &byte in text.iter().copied().flatten() {
        let mut character = [u16::from(byte), 0];
        // SAFETY: As above; the text ends with a zero and outlives the call.
        let _ = unsafe { (functions.output_string)(console, character.as_mut_ptr()) };
    }
}

/// The text for a reason, as the serial line names it: what happened, and what to do.
fn text(reason: &[u8]) -> [&'static [u8]; 2] {
    match reason {
        b"NO_STORE" | b"NO_VALID_SLOT" => [
            b"This disk has no copy of Baryon OS that can start.",
            b"Start the computer again. If this text returns, keep the disk as it is and\r\n\
              look for help: your files may still be on it.",
        ],
        b"TPM_UNENROLLED" | b"TPM_IDENTITY" | b"TPM_ANCHOR" | b"UEFI_FLOOR_MISSING" => [
            b"The security chip or the firmware of this computer does not have what Baryon OS\r\n\
              stored there. It may have been cleared, replaced or switched off.",
            b"If you changed a setting of the security chip (TPM), change it back and start\r\n\
              again. Do not clear the chip: it may hold keys that you need.",
        ],
        b"TPM_EXTEND" | b"INSTALLER_TPM" | b"INSTALLER_PCR" => [
            b"The security chip (TPM) of this computer did not answer as expected.",
            b"Switch the computer off, wait ten seconds and start it again.",
        ],
        b"MEDIUM_LAYOUT" | b"NO_INSTALLER" => [
            b"This computer cannot start from this installation medium.",
            b"Make the medium again with the newest version of Baryon OS. If this text returns,\r\n\
              this computer cannot use this kind of medium yet.",
        ],
        _ => [
            b"The computer could not prepare the start.",
            b"Switch the computer off, wait ten seconds and start it again.",
        ],
    }
}

pub fn stopped(reason: &[u8]) {
    let [happened, action] = text(reason);
    show(&[
        b"Baryon OS did not start.\r\n\r\n",
        happened,
        b"\r\n\r\n",
        action,
        b"\r\n\r\nReason: ",
        reason,
        b"\r\n",
    ]);
}

//! Progress during registration and the text shown when the loader stops. A stop explains what to do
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
fn show(text: &[&[u8]]) {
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
    write(console, functions, text);
}

/// Leave the console available for a later stop. Changing its mode here could
/// invalidate the framebuffer already selected for the kernel.
pub fn note(text: &[&[u8]]) -> bool {
    let console = CONSOLE.load(Relaxed);
    // SAFETY: As in show, while the console is live.
    !console.is_null() && write(console, unsafe { &*console }, text)
}

fn write(console: *mut Protocol, functions: &Protocol, text: &[&[u8]]) -> bool {
    // Start at the origin even if the firmware left its cursor at the bottom.
    // SAFETY: Live protocol of the firmware, before ExitBootServices.
    let mut shown = unsafe { (functions.clear_screen)(console) } == efi::Status::SUCCESS;
    for &byte in text.iter().copied().flatten() {
        let mut character = [u16::from(byte), 0];
        // SAFETY: Live protocol of the firmware, as both callers know; the text ends with a
        // zero and outlives the call.
        shown &= unsafe { (functions.output_string)(console, character.as_mut_ptr()) }
            == efi::Status::SUCCESS;
    }
    shown
}

/// The code to read out, what happened and what to do, for a reason of the serial line.
/// Issue 1854 holds the list of codes; a code never gets another meaning. A line has at
/// most 60 characters, and no text names a cause that is not known.
fn text(reason: &[u8]) -> [&'static [u8]; 3] {
    match reason {
        b"GOP_REQUESTED_MODE" => [
            b"L3",
            b"The screen offers no picture size that Baryon OS can use.",
            b"Connect another screen if you can, and start the computer\r\n\
              again.",
        ],
        b"MEDIUM_LAYOUT" | b"NO_INSTALLER" => [
            b"L4",
            b"This computer cannot start from this installation drive.",
            b"Make the installation drive again with the newest version of\r\n\
              Baryon OS. If this text returns, Baryon OS does not support\r\n\
              this kind of drive in this computer yet.",
        ],
        b"MEDIUM_READ" => [
            b"L4",
            b"The installation drive could not be read.",
            b"Connect the drive to another port and start again. If this\r\n\
              text returns, use another drive.",
        ],
        b"MEDIUM_MEMORY" => [
            b"L4",
            b"This computer has too little memory for the installation.",
            b"Baryon OS needs a computer with more memory.",
        ],
        b"TPM_UNENROLLED" | b"TPM_IDENTITY" | b"TPM_ANCHOR" | b"UEFI_FLOOR_MISSING" => [
            b"L5",
            b"The security chip or the firmware of this computer does not\r\n\
              have what Baryon OS stored there. It may have been cleared,\r\n\
              replaced or turned off.",
            b"If you changed a setting of the security chip (TPM), change\r\n\
              it back and start again. Do not clear the chip: it may hold\r\n\
              keys that you need.",
        ],
        b"TPM_EXTEND" | b"TPM_LIMITS_UNREAD" | b"INSTALLER_TPM" | b"INSTALLER_PCR" => [
            b"L6",
            b"The security chip (TPM) did not answer as expected.",
            AGAIN,
        ],
        b"TPM_LIMITS" => [
            b"L11",
            b"The limits of the security chip (TPM) on wrong passwords\r\n\
              have changed, so signing in is not safe or not possible.",
            b"Another system may have changed the limits of the chip.\r\n\
              Restore them there: at most 32 attempts, and at least 10\r\n\
              minutes to forget one. Do not clear the chip.",
        ],
        b"SECURE_BOOT" => [
            b"L12",
            b"Secure Boot is off or can't be checked. Until it is on,\r\n\
              Baryon OS won't unlock your data, even with a recovery key.",
            b"Turn on Secure Boot in the firmware settings and restart.",
        ],
        b"NO_STORE" | b"NO_VALID_SLOT" => [
            b"L7",
            b"This disk has no copy of Baryon OS that can start.",
            b"Start the computer again. If this text returns, keep the\r\n\
              disk as it is and look for help: your files may still be on\r\n\
              it.",
        ],
        b"COPY" | b"OTHER_UNREAD" => [
            b"L9",
            if reason == b"COPY" {
                b"Two drives have the same identity."
            } else {
                b"The identity of another drive could not be read."
            },
            b"Turn off the computer. If you connected a copy of the boot\r\n\
              drive, disconnect the copy and start again. If you are not\r\n\
              sure which drive to use, leave both alone and get help.",
        ],
        b"SECTOR_SIZE" => [
            b"L10",
            b"Baryon OS cannot start from this drive. It needs a drive\r\n\
              that reads and writes in units of 512 bytes.",
            b"Keep this drive as it is. Do not format it. If you have\r\n\
              another drive with Baryon OS, start from that drive.",
        ],
        b"OLD_STORE" => [
            b"L13",
            b"Another version of Baryon OS installed this disk, and this\r\n\
              version cannot use it. Nothing was changed.",
            b"To use this version, Baryon OS must be installed again.\r\n\
              That erases the disk, so save your files first with the\r\n\
              version that installed it.",
        ],
        _ => [b"L0", b"The reason is not known.", AGAIN],
    }
}

const AGAIN: &[u8] = b"Turn the computer off completely, wait a moment and start it\r\n\
                       again.";

pub fn stopped(reason: &[u8]) {
    let [code, happened, action] = text(reason);
    show(&[
        TITLE, happened, b"\r\n\r\n", action, b"\r\n\r\nReason: ", code, b" (", reason, b")\r\n",
    ]);
}

/// How far the installation medium is read. The line is written again in its own place.
pub fn reading(percent: u64) {
    let digits = [percent / 100, percent / 10 % 10, percent % 10].map(|digit| b'0' + digit as u8);
    let skip = usize::from(percent < 100) + usize::from(percent < 10);
    let end: &[u8] = if percent < 100 { b" %" } else { b" %\r\n" };
    note(&[b"\rReading the installation drive: ", &digits[skip..], end]);
}

/// The registration of an installation did not finish; `number` is that of the serial line.
/// `again`: the next start can go better.
pub fn unregistered(number: u8, again: bool) {
    show(&[
        TITLE,
        b"The installation on this disk could not be completed on this\r\n\
          computer.\r\n\r\n",
        if again {
            b"Turn the computer off completely, wait a moment and start it\r\n\
              again. If this text returns, start from the installation\r\n\
              drive. It shows what you can do."
        } else {
            b"Start the computer from the installation drive. It shows\r\n\
              what you can do."
        },
        b"\r\n\r\n\
          Reason: L8 (REGISTRATION_",
        &[b'0' + number],
        b")\r\n",
    ]);
}

const TITLE: &[u8] = b"Baryon OS did not start.\r\n\r\n";

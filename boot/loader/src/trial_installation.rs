//! The trial installation on one computer (issue #2398): it starts only with the TPM that the
//! image names, and its medium can end it again. No other profile contains this file.

use super::{
    super::{screen, serial, tpm_probe, Firmware},
    cut,
    installer::{choose, read, write, PENDING_NAME, REGISTERED_NAME},
    FLOOR_NAME,
};
use update_core::{
    enroll::EK_NAME_LEN,
    registration::{Pending, Registered, Variable},
    trial_end::{allowed, Found, Keep, ENDING},
};

/// The name of the endorsement key of the one computer. `tools/build.py` gives the file, which
/// lies outside the repository. Nothing prints this value.
const BOUND: [u8; EK_NAME_LEN] = *include_bytes!(env!("NOS_TRIAL_EK_NAME"));

/// Printed at every start, so it is in every image. `tools/release_image_gate.py` refuses it.
pub(super) fn mark() {
    serial::write(b"BOOT:TRIAL_INSTALLATION:NOT_A_RELEASE\n");
}

/// `proven`: a name that `prove` accepted. Returns only on the computer of this trial.
pub(super) fn require(proven: Option<&[u8; EK_NAME_LEN]>) {
    if proven != Some(&BOUND) {
        stop(b"OTHER_COMPUTER", b"This trial belongs to another computer.\r\n");
    }
}

/// An installed disk of a trial starts only with its own finished registration and only with the
/// TPM of that computer. An ordinary disk also starts without its TPM, but then without sign-in.
pub(super) fn finished(fw: &Firmware, registered: &Variable<Registered>) {
    match registered {
        Variable::Is(record) if record.token == ENDING => {
            stop(b"ENDING", b"This trial is being ended. Start from the installation drive.\r\n")
        }
        Variable::Is(record) => require(Some(&record.ek_name)),
        _ => stop(b"NOT_REGISTERED", b"This trial has ended, or it was never completed.\r\n"),
    }
    match tpm_probe::Tpm::present(fw) {
        Ok(Some(tpm)) if tpm_probe::prove(fw, tpm.protocol(), &BOUND).is_ok() => {}
        _ => require(None),
    }
}

/// On the medium, before the first write and before the graphics. A computer with another TPM
/// stops here. One with this trial on it can end it, and then this start ends too.
pub(super) fn medium(fw: &Firmware) {
    // Without a TPM, or with one that fails, the installer says so itself.
    let Ok(Some(tpm)) = tpm_probe::Tpm::present(fw) else {
        return;
    };
    let proven = tpm
        .endorsement()
        .ok()
        .filter(|name| tpm_probe::prove(fw, tpm.protocol(), name).is_ok());
    require(proven.as_ref());
    let registered = read(fw, REGISTERED_NAME, Registered::decode);
    // An installation that did not finish goes on in the installer.
    if registered == Variable::Absent || read(fw, PENDING_NAME, Pending::decode) != Variable::Absent {
        return;
    }
    let look = || {
        let (update, accounts, other) = tpm.trial_slots()?;
        Ok::<_, tpm_probe::Fail>(Found { registered, proven, update, accounts, other, floor: floor(fw) })
    };
    let Ok(found) = look() else {
        stop(b"TPM", b"The security chip did not answer. Nothing was changed.\r\n")
    };
    if let Err(reason) = allowed(&BOUND, &found) {
        serial::write(b"BOOT:TRIAL_END:REFUSED:");
        serial::write(match reason {
            Keep::NoTrial => b"NO_TRIAL\n",
            Keep::OtherComputer => b"OTHER_COMPUTER\n",
            Keep::OtherRecords => b"OTHER_RECORDS\n",
            Keep::Floor => b"FLOOR\n",
        });
        stop(b"KEPT", b"This computer has records that are not of this trial.\r\nNothing was changed.\r\n")
    }
    // F9; Esc changes nothing.
    let choice = choose(
        fw,
        &[
            b"This computer has a trial of Baryon OS.\r\n\r\n",
            b"F9   End the trial on this computer\r\n",
            b"Esc  Change nothing and stop\r\n\r\n",
            b"Ending it cannot be undone. The sign-in of the trial can then never\r\n",
            b"be opened again. This does not erase the disk.\r\n",
        ],
        0x13,
        1_000_000,
        || serial::write(b"BOOT:TRIAL_END:READY\n"),
    );
    if choice != Some(true) {
        stop(b"CANCELLED", b"Nothing was changed.\r\n");
    }
    let Variable::Is(record) = registered else {
        stop(b"KEPT", b"Nothing was changed.\r\n")
    };
    if end(fw, &tpm, record) {
        stop(b"ENDED", b"The trial has ended. The disk was not erased.\r\n");
    }
    stop(b"UNFINISHED", b"The trial could not be ended completely. Start this drive again.\r\n")
}

/// The accounts, then the update indices, then the version floor, and the registration last. After
/// a power cut `ENDING` stops the disk, and the medium offers the rest again.
fn end(fw: &Firmware, tpm: &tpm_probe::Tpm, record: Registered) -> bool {
    let ending = Registered { token: ENDING, ..record };
    write(fw, REGISTERED_NAME, &mut ending.encode());
    if read(fw, REGISTERED_NAME, Registered::decode) != Variable::Is(ending) {
        return false;
    }
    cut();
    if tpm.remove_trial(cut).is_err() {
        return false;
    }
    write(fw, FLOOR_NAME, &mut []);
    if floor(fw) != Variable::Absent {
        return false;
    }
    cut();
    write(fw, REGISTERED_NAME, &mut []);
    let gone = read(fw, REGISTERED_NAME, Registered::decode) == Variable::Absent;
    cut();
    gone
}

fn floor(fw: &Firmware) -> Variable<u64> {
    read(fw, FLOOR_NAME, |bytes: &[u8; 8]| Some(u64::from_le_bytes(*bytes)))
}

fn stop(word: &[u8], text: &'static [u8]) -> ! {
    screen::note(&[b"\r\n", text, b"Turn off the computer.\r\n"]);
    serial::write(b"BOOT:TRIAL_INSTALLATION:");
    serial::write(word);
    serial::write(b"\n");
    serial::halt()
}

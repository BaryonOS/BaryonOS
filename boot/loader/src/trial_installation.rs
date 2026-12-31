//! The trial installation on one computer (issue #2398): it starts only with the TPM that the
//! image names, and its medium can end it again. No other profile contains this file.

use super::{
    super::{screen, serial, tpm_probe, Firmware},
    cut,
    installer::{choose, read, write, PENDING_NAME, REGISTERED_NAME},
    Manifest, FLOOR_NAME,
};
use update_core::{
    enroll::EK_NAME_LEN,
    registration::{Pending, Registered, Variable},
    trial_end::{allowed, Found, Keep, ENDING},
};

/// The name of the endorsement key of the one computer. `tools/build.py` gives the file, which
/// lies outside the repository. Nothing prints this value.
const BOUND: [u8; EK_NAME_LEN] = *include_bytes!(env!("BARYON_TRIAL_EK_NAME"));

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

/// Only a trial names its release, so an update cannot replace it with a system that is no trial.
pub(super) fn only_release(manifest: &mut Option<Manifest>, minimum: u64) {
    if manifest.is_some_and(|m| m.version != minimum) {
        *manifest = None;
        serial::write(b"BOOT:TRIAL_INSTALLATION:OTHER_VERSION\n");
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
        Variable::Absent => {
            stop(b"NOT_REGISTERED", b"This trial has ended, or it was never completed.\r\n")
        }
        Variable::Bad => stop(b"BAD_RECORD", b"The record of this trial cannot be read.\r\n"),
    }
    match tpm_probe::Tpm::present(fw) {
        Ok(Some(tpm)) => match tpm_probe::prove(fw, tpm.protocol(), &BOUND, false) {
            Ok(_) => {}
            Err(reason) => unproven(reason),
        },
        Ok(None) => stop(b"NO_TPM", b"The security chip was not found.\r\n"),
        Err(reason) => silent(reason),
    }
}

/// On the medium, before the first write and before the graphics. A computer with another TPM
/// stops here. One with this trial on it can end it, and then this start ends too.
pub(super) fn medium(fw: &Firmware) {
    // Without a TPM, or with one that fails, the installer says so itself.
    let Ok(Some(tpm)) = tpm_probe::Tpm::present(fw) else {
        return;
    };
    // Directly the name of the image: a TPM with another key keeps nothing of this.
    if let Err(reason) = tpm_probe::prove(fw, tpm.protocol(), &BOUND, true) {
        unproven(reason);
    }
    let proven = Some(BOUND);
    let registered = read(fw, REGISTERED_NAME, Registered::decode);
    let pending = read(fw, PENDING_NAME, Pending::decode);
    if registered == Variable::Absent && pending == Variable::Absent {
        return;
    }
    let look = || {
        let (update, accounts, other) = tpm.trial_slots()?;
        let (owner, hidden) = (tpm.owner_password()?, tpm.owner_off()?);
        Ok::<_, tpm_probe::Fail>(Found {
            pending,
            registered,
            proven,
            update,
            accounts,
            other,
            floor: floor(fw),
            owner,
            hidden,
        })
    };
    let found = look().unwrap_or_else(|reason| silent(reason));
    if let Err(reason) = allowed(&BOUND, &found) {
        serial::write(b"BOOT:TRIAL_END:REFUSED:");
        serial::write(match reason {
            Keep::NoTrial => b"NO_TRIAL\n",
            Keep::OtherComputer => b"OTHER_COMPUTER\n",
            Keep::OtherRecords => b"OTHER_RECORDS\n",
            Keep::Floor => b"FLOOR\n",
            Keep::OwnerPassword => b"OWNER_PASSWORD\n",
            Keep::Hidden => b"OWNER_OFF\n",
        });
        // The installer goes on with its own installation, or refuses it itself.
        if pending != Variable::Absent {
            return;
        }
        stop(
            b"KEPT",
            match reason {
                Keep::OwnerPassword => {
                    b"Another system set an owner password on the security chip, so this\r\ntrial cannot be ended. Nothing was changed.\r\n"
                }
                Keep::Hidden => {
                    b"The firmware switched a part of the security chip off, so this trial\r\ncannot be ended now. Nothing was changed.\r\n"
                }
                _ => b"This computer has records that are not of this trial.\r\nNothing was changed.\r\n",
            },
        )
    }
    // F9. Esc changes nothing: it stops, or goes on to the installer when one did not finish.
    let unfinished = pending != Variable::Absent;
    let choice = choose(
        fw,
        &[
            if unfinished {
                b"A trial of Baryon OS was not completed on this computer.\r\n\r\n" as &[u8]
            } else {
                b"This computer has a trial of Baryon OS.\r\n\r\n"
            },
            b"F9   End the trial on this computer (some keyboards need Fn+F9)\r\n",
            if unfinished {
                b"Esc  Go on to the installation\r\n\r\n"
            } else {
                b"Esc  Change nothing and stop\r\n\r\n"
            },
            b"Ending it cannot be undone. The sign-in of the trial can then never\r\n",
            b"be opened again. This does not erase the disk.\r\n",
        ],
        0x13,
        1_000_000,
        || serial::write(b"BOOT:TRIAL_END:READY\n"),
    );
    match choice {
        Some(true) => {}
        Some(false) if unfinished => return,
        _ => stop(b"CANCELLED", b"Nothing was changed.\r\n"),
    }
    if end(fw, &tpm, &found) {
        stop(b"ENDED", b"The trial has ended. The disk was not erased.\r\nRemove this drive now.\r\n");
    }
    stop(b"UNFINISHED", b"The trial could not be ended completely. Start this drive again.\r\n")
}

/// The pending record, the accounts, the update indices, the stored key, the version floor, and the
/// registration last. After a power cut `ENDING` stops the disk, and the medium offers the rest
/// again. The pending record goes first, because the disk would go on with its registration. Where the
/// disk never started, the key goes before that record.
fn end(fw: &Firmware, tpm: &tpm_probe::Tpm, found: &Found) -> bool {
    // A trial whose disk never started has only the pending record and the stored key. The key goes
    // first: with the record still there, the medium offers the end again.
    if found.registered == Variable::Absent {
        if tpm.remove_key(&BOUND).is_err() {
            return false;
        }
        cut();
    }
    if found.pending != Variable::Absent {
        write(fw, PENDING_NAME, &mut []);
        if read(fw, PENDING_NAME, Pending::decode) != Variable::Absent {
            return false;
        }
        cut();
    }
    // Without a registration `allowed` found nothing else.
    let Variable::Is(record) = found.registered else {
        return true;
    };
    let ending = Registered { token: ENDING, ..record };
    write(fw, REGISTERED_NAME, &mut ending.encode());
    if read(fw, REGISTERED_NAME, Registered::decode) != Variable::Is(ending) {
        return false;
    }
    cut();
    if tpm.remove_trial(cut).is_err() {
        return false;
    }
    // After a cut the medium makes the key again before it gets here, and removes it again.
    if tpm.remove_key(&record.ek_name).is_err() {
        return false;
    }
    cut();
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

/// A proven other key, or a TPM that cannot have this key, is another computer. Every other failure says what failed.
fn unproven(reason: tpm_session::Error<tpm_probe::Fail>) -> ! {
    if matches!(reason, tpm_session::Error::OtherKey | tpm_session::Error::NoTemplate) {
        require(None);
    }
    silent(tpm_probe::session_fail(reason))
}

fn silent((step, number): tpm_probe::Fail) -> ! {
    let mut code = *b"0000000000000000";
    for (at, digit) in code.iter_mut().enumerate() {
        *digit = b"0123456789ABCDEF"[(number >> (60 - 4 * at)) as usize & 15];
    }
    serial::write(b"BOOT:TRIAL_INSTALLATION:TPM:");
    serial::write(step);
    serial::write(b":");
    serial::write(&code);
    serial::write(b"\n");
    halt(b"TPM", &[b"The security chip did not answer as expected. Nothing was changed.\r\nCode ", step, b" ", &code])
}

fn stop(word: &[u8], text: &'static [u8]) -> ! {
    halt(word, &[text])
}

fn halt(word: &[u8], text: &[&[u8]]) -> ! {
    let mut lines: [&[u8]; 6] = [b"\r\n", b"", b"", b"", b"", b"\r\nTurn off the computer.\r\n"];
    for (line, part) in lines[1..5].iter_mut().zip(text) {
        *line = part;
    }
    screen::note(&lines);
    serial::write(b"BOOT:TRIAL_INSTALLATION:");
    serial::write(word);
    serial::write(b"\n");
    serial::halt()
}

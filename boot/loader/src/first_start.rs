//! The one registration of a computer and its TPM, at the first start of a disk
//! that an installation medium wrote (ADR-B03-PRODUCT-TPM-20261217, amendment of
//! 23 December 2026). `update_core::registration` names each write from what is
//! really there, so a start after a cut goes on where the last one stopped. The
//! disk is only read.
use super::{
    super::{serial, tpm_probe, Firmware, Result},
    cut, fail,
    installer::{read, write, PENDING_NAME, REGISTERED_NAME},
    raise_floor, read_floor, Store, FLOOR_NAME,
};
use r_efi::efi;
use update_core::{
    enroll::Enrollment,
    registration::{
        begin, first_floor, next, request, Pending, Progress, Registered, Step, Stop, Variable,
    },
    sha256,
    trial::{AnchorRead, Identity, TrialRecord, Write},
    trial_tpm::{NV_CONFIRM, NV_FLOOR, NV_GEN, NV_TRIAL, PCR_ZERO},
    INBOX_MANIFEST, SECTOR,
};

/// The registration of this computer as the record that the TPM must prove, or
/// `None` when it has none. A `PENDING` is finished first, or the start stops.
/// `releases`: the versions of the verified releases in both slots.
pub fn registered(
    fw: &Firmware,
    store: &Store,
    releases: [Option<u64>; 2],
    scratch: u64,
) -> Result<Option<Enrollment>> {
    let known = || read(fw, REGISTERED_NAME, Registered::decode);
    let pending = read(fw, PENDING_NAME, Pending::decode);
    let token = store.read(INBOX_MANIFEST, 1, scratch).ok().and_then(|()| {
        // SAFETY: The read above filled this sector of the caller's own buffer.
        let token = request(unsafe { &*(scratch as *const [u8; SECTOR]) }).map(|token| sha256(token));
        // SAFETY: The same sector, and nothing refers to it any more.
        unsafe { core::ptr::write_volatile(scratch as *mut [u8; SECTOR], [0; SECTOR]) };
        token
    });
    match begin(pending, known(), token, releases) {
        Ok(None) => {}
        Ok(Some(pending)) => match register(fw, &pending) {
            Ok(()) => serial::write(b"BOOT:REGISTRATION:DONE\n"),
            Err(reason) => stop(reason),
        },
        Err(reason) => stop(reason),
    }
    Ok(match known() {
        Variable::Is(record) => Some(Enrollment {
            serial: 0,
            min_floor: record.minimum,
            ek_name: record.ek_name,
            ed25519_key_id: [0; 8],
            mldsa_key_id: [0; 8],
        }),
        Variable::Absent => None,
        Variable::Bad => stop(Stop::Store),
    })
}

/// No system and no recovery image starts; `PENDING` stays.
fn stop(reason: Stop) -> ! {
    crate::screen::last(&[
        b"Baryon OS did not start.\r\n\r\n\
          The installation on this disk could not be completed on this computer.\r\n",
        // Often only this start, so the person does not install again at once.
        match reason {
            Stop::Tpm => b"The TPM could not be used. ",
            _ => b"",
        },
        match reason {
            Stop::Tpm | Stop::Write | Stop::Proof => {
                b"Switch the computer off and on again first.\r\n"
            }
            _ => b"",
        },
        b"Start the computer from the installation medium to see if it can install again.\r\n\r\n\
          Reason: ",
        &[b'0' + reason as u8],
        b"\r\n",
    ]);
    serial::write(b"BOOT:REGISTRATION:STOPPED:");
    serial::decimal(reason as u64);
    serial::write(b"\n");
    fail(b"REGISTRATION")
}

/// Names on the serial port which step of the TPM failed and its answer, no secret.
fn tpm_stop(place: &[u8], (step, number): tpm_probe::Fail) -> Stop {
    serial::write(b"BOOT:REGISTRATION:TPM:");
    serial::write(place);
    serial::write(b":");
    serial::write(step);
    serial::write(b":");
    serial::hex(number);
    serial::write(b"\n");
    Stop::Tpm
}

fn register(fw: &Firmware, pending: &Pending) -> core::result::Result<(), Stop> {
    // The firmware may need minutes for a TPM that does not answer.
    crate::screen::show(&[b"Setting up this computer. This can take a few minutes.\r\n"]);
    // Before the first write: a TPM that has this endorsement key, in the phase
    // before any image.
    let tpm = match tpm_probe::Tpm::present(fw) {
        Ok(Some(tpm)) => tpm,
        Ok(None) => return Err(tpm_stop(b"PRESENT", (b"ABSENT", 0))),
        Err(reason) => return Err(tpm_stop(b"PRESENT", reason)),
    };
    let ek_name = match tpm.endorsement() {
        Ok(name) => name,
        Err(reason) => return Err(tpm_stop(b"KEY", reason)),
    };
    let prove = || tpm_probe::prove(fw, tpm.protocol, &ek_name);
    match prove() {
        Ok((PCR_ZERO, _)) => {}
        Ok(_) => return Err(tpm_stop(b"PROOF", (b"PCR_DIRTY", 0))),
        Err(error) => return Err(tpm_stop(b"PROOF", tpm_probe::session_fail(error))),
    }
    let mut last = None;
    loop {
        let indices = match tpm.indices() {
            Ok(indices) => indices,
            Err(reason) => return Err(tpm_stop(b"INDICES", reason)),
        };
        let Ok(uefi_floor) = read_floor(fw, FLOOR_NAME) else {
            serial::write(b"BOOT:REGISTRATION:FLOOR_READ\n");
            return Err(Stop::Store);
        };
        let found = Progress {
            registered: read(fw, REGISTERED_NAME, Registered::decode),
            uefi_floor,
            indices,
        };
        let step = match next(pending, ek_name, &found) {
            Ok(step) if last == Some(step) => return Err(Stop::Write),
            Ok(step) => step,
            Err(reason) => return Err(reason),
        };
        // A second start of the medium that was cut can have left them, and they take the
        // space that this needs. What is not from there stays and does not matter here.
        if last.is_none() {
            if let Err(reason) = tpm.clear_probes() {
                return Err(tpm_stop(b"PROBES", reason));
            }
        }
        last = Some(step);
        let index = |write| match super::tpm_write_fault(b'L') {
            true => Ok(()),
            false => tpm_probe::write_index(fw, tpm.protocol, write),
        };
        // Whether it arrived shows in the next look.
        let done = match step {
            Step::Registered(record) => {
                write(fw, REGISTERED_NAME, &mut record.encode());
                Ok(())
            }
            Step::UefiFloor(version) => {
                let written = match super::tpm_write_fault(b'L') {
                    true => Err(efi::Status::WRITE_PROTECTED),
                    false => raise_floor(fw, FLOOR_NAME, version),
                };
                if let Err(status) = written {
                    serial::write(b"BOOT:REGISTRATION:FIRMWARE:FLOOR_WRITE:");
                    serial::hex(status.as_usize() as u64);
                    serial::write(b"\n");
                }
                Ok(())
            }
            Step::DefineTrial => tpm.define(&NV_TRIAL),
            Step::DefineConfirm => tpm.define(&NV_CONFIRM),
            Step::DefineFloor => tpm.define(&NV_FLOOR),
            Step::DefineGeneration => tpm.define(&NV_GEN),
            Step::Trial => index(Write::Trial(TrialRecord::provisioned())),
            Step::Floor(record) => index(Write::Floor(record)),
            Step::Generation => index(Write::IncrementGen { expect: 0 }),
            Step::Finish(record) => {
                let complete = |anchor: AnchorRead| {
                    anchor
                        == AnchorRead {
                            public_ok: true,
                            trial: Some(TrialRecord::provisioned().encode()),
                            confirm: None,
                            floor: Some(first_floor(record.minimum).encode()),
                            generation: anchor.generation,
                            identity: Identity::Verified,
                        }
                        && anchor.generation.is_some()
                };
                match prove() {
                    Ok((PCR_ZERO, anchor)) if complete(anchor) => {}
                    Ok(_) => return Err(Stop::Proof),
                    Err(error) => {
                        tpm_stop(b"FINISH", tpm_probe::session_fail(error));
                        return Err(Stop::Proof);
                    }
                }
                write(fw, PENDING_NAME, &mut []);
                if read(fw, PENDING_NAME, Pending::decode) != Variable::Absent {
                    return Err(Stop::Write);
                }
                cut();
                return Ok(());
            }
        };
        if let Err(reason) = done {
            tpm_stop(b"WRITE", reason);
        }
        cut();
    }
}

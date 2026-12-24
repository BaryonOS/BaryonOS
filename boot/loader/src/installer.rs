//! The start of an installation medium (ADR-B03-PRODUCT-TPM-20261217, amendment
//! of 23 December 2026). It starts only an installer image, writes nothing to
//! the medium. In the TPM it extends PCR 13, and it defines and removes the indices
//! that a registration needs, to learn if the TPM accepts them. Its only other
//! writes are `PENDING`, and before that the removal of the `REGISTERED` of a
//! registration that this `PENDING` shows to be unfinished.
use super::{
    super::{serial, tpm_probe, Firmware, Result},
    cut, fail, floor, image, manifest, report_recovery, Loaded, Store, FLOOR_ATTRIBUTES,
    FLOOR_GUID, FLOOR_NAME, MIN_RECOVERY_VERSION,
};
use boot_protocol::{boot_disk::BootDisk, install::Install, session::image_name};
use r_efi::efi;
use update_core::{
    recovery_image_sector, recovery_manifest_sector,
    registration::{medium, Found, Pending, Refusal, Registered, Variable},
    sha256,
    test_policy::{verify_installer, verify_manifest},
    trial_tpm::{EVENT_INSTALL, P_INSTALL},
    INBOX_IMAGE, INBOX_MANIFEST,
};

pub(super) const PENDING_NAME: [u16; 16] = super::utf16(b"BaryonOsPending\0");
pub(super) const REGISTERED_NAME: [u16; 19] = super::utf16(b"BaryonOsRegistered\0");

pub fn start(
    fw: &Firmware,
    store: &Store,
    disk: BootDisk,
    scratch: u64,
    file_address: u64,
) -> Result<Loaded> {
    // The kernel reads the release only from a virtio medium, so another one stops here,
    // before the first write to the TPM or the firmware (issue 1755).
    if !matches!(disk, BootDisk::Installer { drive, .. } if drive.virtio_slot().is_some()) {
        fail(b"MEDIUM_LAYOUT");
    }
    let uefi_floor = floor(fw, FLOOR_NAME)?;
    // The file buffer holds one image: first the release that will be copied,
    // and last the installer that starts.
    let release = manifest(store, INBOX_MANIFEST, scratch, verify_manifest)
        .and_then(|m| image(store, INBOX_IMAGE, &m, file_address).map(|_| m.version))
        .ok();
    let least = uefi_floor.max(MIN_RECOVERY_VERSION);
    let mut printed = [false; 2];
    let installer = (0..2u8).find_map(|slot| {
        manifest(store, recovery_manifest_sector(slot), scratch, verify_installer)
            .and_then(|m| {
                let length = image(store, recovery_image_sector(slot), &m, file_address)?;
                Ok((m, length))
            })
            .map_err(|reject| report_recovery(slot, reject, &mut printed))
            .ok()
            .filter(|(m, _)| m.version >= least)
    });
    let Some((installer, length)) = installer else {
        fail(b"NO_INSTALLER");
    };
    let tpm = match tpm_probe::Tpm::present(fw) {
        Ok(tpm) => tpm,
        Err(reason) => tpm_failed(fw, reason),
    };
    let found = match &tpm {
        None => Err(Refusal::NoTpm),
        Some(tpm) => match tpm.pristine().and_then(|()| tpm.indices()) {
            Ok(indices) => Ok(Found {
                pending: read(fw, PENDING_NAME, Pending::decode),
                registered: read(fw, REGISTERED_NAME, Registered::decode),
                indices,
                uefi_floor,
                release,
                installer: installer.version,
            }),
            Err(reason) => tpm_failed(fw, reason),
        },
    };
    // Also without a token, so that no seal of an account opens for an installer.
    // Before the first write: a TPM that fails here leaves the token of an earlier
    // copy as it was.
    if tpm.as_ref().is_some_and(|tpm| tpm.enter(EVENT_INSTALL, P_INSTALL).is_err()) {
        unusable(fw);
        fail(b"INSTALLER_PCR");
    }
    let token = found.and_then(|found| prepare(fw, tpm.as_ref(), &found));
    serial::write(b"BOOT:INSTALLER:");
    match token {
        Ok(_) => serial::write(b"TOKEN\n"),
        // The number only; the token itself is never printed.
        Err(reason) => {
            serial::write(b"NO_TOKEN:");
            serial::decimal(reason as u64);
            serial::write(b"\n");
        }
    }
    serial::write(b"BOOT:SIGNED:OK\n");
    Ok(Loaded {
        length,
        trial: None,
        image: image_name(&installer.image_sha256, true),
        disk: Some(disk),
        install: Some(Install(token.map_err(|reason| reason as u64))),
    })
}

/// The computer has a TPM, but what it holds is unknown, so nothing starts and nothing
/// was written. The serial port names the step and its number, no secret.
fn tpm_failed(fw: &Firmware, reason: tpm_probe::Fail) -> ! {
    unusable(fw);
    tpm_step(reason);
    fail(b"INSTALLER_TPM")
}

fn unusable(fw: &Firmware) {
    fw.show(&[
        b"Baryon OS did not start.\r\n\r\n\
          The TPM of this computer could not be used. Nothing was written.\r\n\
          Switch the computer off and on again.\r\n",
    ]);
}

fn tpm_step((step, number): tpm_probe::Fail) {
    serial::write(b"BOOT:INSTALLER_TPM:");
    serial::write(step);
    serial::write(b":");
    serial::hex(number);
    serial::write(b"\n");
}

/// The token, once `PENDING` holds its hash. No refusal before the first write
/// changes anything.
fn prepare(
    fw: &Firmware,
    tpm: Option<&tpm_probe::Tpm>,
    found: &Found,
) -> core::result::Result<[u8; 32], Refusal> {
    let start = medium(found)?;
    let tpm = tpm.ok_or(Refusal::NoTpm)?;
    let mut token = [0; 32];
    tpm_probe::random(fw, &mut token).map_err(|_| Refusal::NoRandom)?;
    // The first start of the new disk needs both, and by then the disk is erased.
    tpm.endorsement()
        .and_then(|name| {
            tpm_probe::prove(fw, tpm.protocol, &name).map_err(tpm_probe::session_fail)
        })
        .map_err(|reason| {
            tpm_step(reason);
            Refusal::TpmKey
        })?;
    tpm.accepts(&found.indices, cut).map_err(|reason| {
        tpm_step(reason);
        Refusal::TpmRefuses
    })?;
    if start.clear {
        write(fw, REGISTERED_NAME, &mut []);
        if read(fw, REGISTERED_NAME, Registered::decode) != Variable::Absent {
            return Err(Refusal::Store);
        }
        cut();
    }
    let pending = Pending {
        token: sha256(&token),
        minimum: start.minimum,
        unfinished: start.unfinished,
    };
    write(fw, PENDING_NAME, &mut pending.encode());
    if read(fw, PENDING_NAME, Pending::decode) != Variable::Is(pending) {
        return Err(Refusal::Store);
    }
    cut();
    Ok(token)
}

pub(super) fn read<const N: usize, const LEN: usize, T>(
    fw: &Firmware,
    mut name: [u16; N],
    decode: fn(&[u8; LEN]) -> Option<T>,
) -> Variable<T> {
    let mut guid = FLOOR_GUID;
    let mut attributes = 0u32;
    let mut size = LEN;
    let mut value = [0u8; LEN];
    // SAFETY: Live runtime services before EBS; all outputs are valid locals and
    // `size` is the length of the buffer.
    let status = unsafe {
        (fw.runtime().get_variable)(
            name.as_mut_ptr(),
            &mut guid,
            &mut attributes,
            &mut size,
            value.as_mut_ptr().cast(),
        )
    };
    if status == efi::Status::NOT_FOUND {
        return Variable::Absent;
    }
    if status != efi::Status::SUCCESS || attributes != FLOOR_ATTRIBUTES || size != LEN {
        return Variable::Bad;
    }
    decode(&value).map_or(Variable::Bad, Variable::Is)
}

/// Replaces the variable in one write; no bytes delete it. The caller reads it
/// back, so the status is not needed.
pub(super) fn write<const N: usize>(fw: &Firmware, mut name: [u16; N], value: &mut [u8]) {
    let mut guid = FLOOR_GUID;
    // SAFETY: Live runtime services before EBS; NV + BS attributes, and the
    // firmware reads exactly the bytes of the live slice.
    let _ = unsafe {
        (fw.runtime().set_variable)(
            name.as_mut_ptr(),
            &mut guid,
            FLOOR_ATTRIBUTES,
            value.len(),
            value.as_mut_ptr().cast(),
        )
    };
}

//! The start of an installation medium (ADR-B03-PRODUCT-TPM-20261217, amendment
//! of 23 December 2026). It starts only an installer image, writes nothing to
//! the medium. In the TPM it extends PCR 13, and it defines and removes the indices
//! that a registration needs, to learn if the TPM accepts them. Its only other
//! writes are `PENDING`, and before that the removal of the `REGISTERED` of a
//! registration that this `PENDING` shows to be unfinished.
use super::{
    super::{disk::OtherStorage, pci_root, screen, serial, tpm_probe, Firmware, Result},
    cut, fail, floor, image, loadable, manifest, media, report_recovery, Loaded, Store,
    FLOOR_ATTRIBUTES, FLOOR_GUID, FLOOR_NAME, MIN_RECOVERY_VERSION,
};
use boot_protocol::{
    acpi::{self, PhysicalRead},
    boot_disk::BootDisk,
    endorsement::Endorsement,
    install::Install,
    medium::{Medium, MEDIUM_BASE, MEDIUM_IMAGE},
    session::image_name,
    ALLOCATION_LIMIT, PAGE_SIZE,
};
use core::slice;
use install_plan::{packed, pieces, Part, FIRMWARE_SECTORS, INBOX, RECOVERY_INBOX};
use r_efi::{efi, protocols::block_io};
use update_core::{
    recovery_image_sector, recovery_manifest_sector,
    registration::{medium, Found, Pending, Refusal, Registered, Variable},
    sha256,
    test_policy::{verify_installer, verify_manifest, verify_medium, verify_recovery},
    trial_tpm::{EVENT_INSTALL, P_INSTALL},
    verify_image, Manifest, Reject, HEADER_SECTORS, INBOX_IMAGE, INBOX_MANIFEST, MANIFEST_SECTORS,
    MAX_IMAGE_LEN, RECOVERY_INBOX_IMAGE, RECOVERY_INBOX_MANIFEST, SECTOR, SLOT_A_MANIFEST,
};

const _: () = assert!(
    MEDIUM_BASE == FIRMWARE_SECTORS + 2 * MANIFEST_SECTORS as u64 + 2 * HEADER_SECTORS as u64
        && MEDIUM_IMAGE == copied_sectors(MAX_IMAGE_LEN)
        && INBOX == INBOX_MANIFEST as u64
        && RECOVERY_INBOX == RECOVERY_INBOX_MANIFEST as u64
);
/// Bytes of one manifest in the scratch pages.
const MANIFEST_ROOM: u64 = MANIFEST_SECTORS as u64 * SECTOR as u64;
/// Sectors of one read, so that the progress moves and no request is too long for a
/// slow drive.
const STEP: u64 = 2048;

pub(super) const PENDING_NAME: [u16; 16] = super::utf16(b"BaryonOsPending\0");
pub(super) const REGISTERED_NAME: [u16; 19] = super::utf16(b"BaryonOsRegistered\0");

pub fn start(
    fw: &Firmware,
    store: &Store,
    boot: efi::Handle,
    disk: BootDisk,
    storage: OtherStorage,
    scratch: u64,
    file_address: u64,
) -> Result<Loaded> {
    if !matches!(disk, BootDisk::Installer { .. }) {
        fail(b"MEDIUM_LAYOUT");
    }
    let uefi_floor = floor(fw, FLOOR_NAME)?;
    let least = uefi_floor.max(MIN_RECOVERY_VERSION);
    let mut printed = [false; 2];
    let installer = (0..2u8).find_map(|slot| {
        manifest(
            store,
            recovery_manifest_sector(slot),
            scratch,
            verify_installer,
        )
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
    // Before anything is written to this computer.
    // Slot A on installation media is outside the copy and cannot boot as a release.
    let proof = manifest(store, SLOT_A_MANIFEST, scratch, verify_medium).ok();
    let medium = copy(fw, store, boot, scratch)?;
    let release = proof.and_then(|proof| release(&medium, &proof));
    // Even the test of available TPM space temporarily creates indices.
    match preview(fw, storage) {
        Some(true) => {
            // An older TPM needs up to some minutes for its key.
            screen::note(&[b"Checking this computer. This can take a few minutes.\r\n"]);
            serial::write(b"BOOT:INSTALLER_PREVIEW:CONTINUE\n")
        }
        choice => {
            if choice.is_none() {
                screen::note(&[
                    b"Cannot use the screen or keyboard.\r\nTurn off the computer.\r\n",
                ]);
                serial::write(b"BOOT:INSTALLER_PREVIEW:UNAVAILABLE\n");
            } else {
                screen::note(&[b"Installation cancelled. Turn off the computer.\r\n"]);
                serial::write(b"BOOT:INSTALLER_PREVIEW:CANCELLED\n");
            }
            serial::halt()
        }
    }
    #[cfg(feature = "trial-installation")]
    super::trial_installation::medium(fw);
    // A GOP mode change can invalidate the firmware text console. Keep it
    // until the choice, then validate the graphics handoff before any write.
    #[cfg(feature = "framebuffer")]
    let framebuffer = super::super::graphics::prepare(fw)?;
    let tpm = match tpm_probe::Tpm::present(fw) {
        Ok(tpm) => tpm,
        Err(reason) => tpm_failed(reason),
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
            Err(reason) => tpm_failed(reason),
        },
    };
    // Also without a token, so that no seal of an account opens for an installer.
    // Before the first write: a TPM that fails here leaves the token of an earlier
    // copy as it was.
    if tpm
        .as_ref()
        .is_some_and(|tpm| tpm.enter(EVENT_INSTALL, P_INSTALL).is_err())
    {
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
        recovery: None,
        image: image_name(&installer.image_sha256, true),
        disk: Some(disk),
        endorsement: Endorsement::NONE,
        install: Some(Install(token.map_err(|reason| reason as u64))),
        medium: Some(medium),
        #[cfg(feature = "framebuffer")]
        framebuffer,
    })
}

/// The part of an image that is copied, with the padding of its last block.
const fn copied_sectors(length: u32) -> u32 {
    length.div_ceil(4096) * 8
}

/// Reads each inbox manifest once, into the scratch pages, and takes the lengths of the
/// images from it. A length counts only after the signature, the role and the limit of an
/// image that can start. Without two good manifests no image is copied, and then
/// `release` finds nothing to install.
fn images(store: &Store, scratch: u64) -> [u32; 2] {
    let system = manifest(store, INBOX_MANIFEST, scratch, verify_manifest);
    let recovery = manifest(
        store,
        RECOVERY_INBOX_MANIFEST,
        scratch + MANIFEST_ROOM,
        verify_recovery,
    );
    match (system, recovery) {
        (Err(Reject::Read), _) | (_, Err(Reject::Read)) => fail(b"MEDIUM_READ"),
        (Ok(system), Ok(recovery)) => {
            [system.image_length, recovery.image_length].map(copied_sectors)
        }
        _ => [0; 2],
    }
}

/// Everything that an installation reads of the medium, in memory that the record
/// for the kernel reserves. The medium itself is not read again after this.
fn copy(fw: &Firmware, store: &Store, boot: efi::Handle, scratch: u64) -> Result<Medium> {
    let description = media(fw, boot)?;
    if description
        .last_block
        .checked_add(1)
        .is_none_or(|sectors| sectors < FIRMWARE_SECTORS)
    {
        fail(b"MEDIUM_LAYOUT");
    }
    let firmware = Store {
        protocol: fw.protocol::<block_io::Protocol>(boot, block_io::PROTOCOL_GUID)?,
        media_id: description.media_id,
        handle: boot,
        writable: false,
    };
    let images = images(store, scratch);
    let Some(pages) = Medium::page_count(images) else {
        fail(b"MEDIUM_LAYOUT");
    };
    let mut start = 0;
    // SAFETY: Live boot services and a valid output. The pages stay ours until the kernel
    // takes over, and it reads the memory map, which names the loader as their owner.
    let status = unsafe {
        (fw.services().allocate_pages)(
            efi::ALLOCATE_ANY_PAGES,
            efi::LOADER_DATA,
            pages as usize,
            &mut start,
        )
    };
    // Above everything that the kernel uses today, so that the copy takes nothing from it.
    let usable = status == efi::Status::SUCCESS && start >= ALLOCATION_LIMIT;
    let Some(medium) = Medium::new(start, images).filter(|_| usable) else {
        fail(b"MEDIUM_MEMORY");
    };
    let (mut done, mut shown) = (0, None);
    for (part, mut first, mut count) in pieces(images) {
        let source = match part {
            Part::Firmware => &firmware,
            Part::Store => store,
        };
        // These very bytes gave the length, so the medium is not asked for them again.
        let inbox = [INBOX, RECOVERY_INBOX]
            .iter()
            .position(|sector| part == Part::Store && *sector == first);
        if let Some(inbox) = inbox {
            let Some((_, destination)) = medium.transfer(done, MANIFEST_SECTORS.into()) else {
                fail(b"MEDIUM_LAYOUT");
            };
            // SAFETY: `images` filled both manifests in the scratch pages, and `transfer`
            // checked the target, which is in our own allocation beside them.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (scratch + inbox as u64 * MANIFEST_ROOM) as *const u8,
                    destination as *mut u8,
                    MANIFEST_ROOM as usize,
                );
            }
            first += u64::from(MANIFEST_SECTORS);
            count -= u64::from(MANIFEST_SECTORS);
            done += u64::from(MANIFEST_SECTORS);
        }
        for at in (first..first + count).step_by(STEP as usize) {
            let step = STEP.min(first + count - at);
            let percent = done * 100 / medium.sectors() / 10 * 10;
            if shown.replace(percent) != Some(percent) {
                screen::reading(percent);
            }
            let Some((buffer, destination)) = medium.transfer(done, step) else {
                fail(b"MEDIUM_LAYOUT");
            };
            if source.read(at as u32, step as u32, buffer).is_err() {
                fail(b"MEDIUM_READ");
            }
            if buffer != destination {
                // SAFETY: Both spans fit in our allocation. The aligned firmware
                // read just filled the source. Shifting it down may overlap.
                unsafe {
                    core::ptr::copy(
                        buffer as *const u8,
                        destination as *mut u8,
                        step as usize * SECTOR,
                    );
                }
            }
            done += step;
        }
    }
    screen::reading(100);
    serial::write(b"BOOT:MEDIUM:");
    serial::decimal(pages * PAGE_SIZE);
    serial::write(b"\n");
    Ok(medium)
}

/// The version of the release that will be installed, checked in the copy that the
/// installer reads.
fn release(medium: &Medium, proof: &Manifest) -> Option<u64> {
    let images = medium.images();
    let (_, start) = medium.transfer(0, medium.sectors())?;
    // SAFETY: transfer checked the whole contiguous range. The loader owns it,
    // copy filled it, and there are no further writes to the reserved pages.
    let copy =
        unsafe { slice::from_raw_parts(start as *const u8, medium.sectors() as usize * SECTOR) };
    verify_image(proof, &sha256(copy)).ok()?;
    let bytes = |sector: u32, sectors: u32| {
        let at =
            packed(images, Part::Store, u64::from(sector), u64::from(sectors))? as usize * SECTOR;
        copy.get(at..at + sectors as usize * SECTOR)
    };
    let manifest = bytes(INBOX_MANIFEST, MANIFEST_SECTORS)?;
    let image = bytes(INBOX_IMAGE, images[0])?;
    let check = || -> core::result::Result<u64, Reject> {
        let manifest = verify_manifest(manifest.first_chunk().ok_or(Reject::Format)?)?;
        let image = image
            .get(..manifest.image_length as usize)
            .ok_or(Reject::Format)?;
        loadable(&manifest, image)?;
        let recovery = verify_recovery(
            bytes(RECOVERY_INBOX_MANIFEST, MANIFEST_SECTORS)
                .and_then(|bytes| bytes.first_chunk())
                .ok_or(Reject::Format)?,
        )?;
        let recovery_image = bytes(RECOVERY_INBOX_IMAGE, images[1])
            .and_then(|image| image.get(..recovery.image_length as usize))
            .ok_or(Reject::Format)?;
        loadable(&recovery, recovery_image)?;
        let lengths = [manifest.image_length, recovery.image_length];
        if recovery.version < manifest.version || lengths.map(copied_sectors) != images {
            return Err(Reject::Format);
        }
        Ok(manifest.version)
    };
    check().ok().filter(|version| *version == proof.version)
}

fn preview(fw: &Firmware, storage: OtherStorage) -> Option<bool> {
    let label = storage.label();
    if let Some(name) = label {
        serial::write(b"BOOT:STORAGE:");
        serial::write(name);
        serial::write(b"\n");
    }
    choose(
        fw,
        &[
            b"Baryon OS installation drive\r\n\r\n",
            if label.is_some() {
                b"Firmware also reports "
            } else {
                b""
            },
            label.unwrap_or_default(),
            if label.is_some() {
                b" drives.\r\n\r\n"
            } else {
                b""
            },
            b"F8   Prepare installation\r\n",
            b"Esc  Cancel and stop\r\n\r\n",
            b"Preparation can change firmware and TPM settings.\r\n",
            b"You will choose and confirm a disk separately.\r\n",
        ],
        0x12,
        0,
        || serial::write(b"BOOT:INSTALLER_PREVIEW:READY\n"),
    )
}

/// True at the key with scan code `yes`, false at Esc. Wait in firmware without a timeout. No
/// input or console failure can choose.
/// The page takes keys only after no key came for `pause` microseconds with the text on the screen,
/// so a key that is held down or still on its way is no answer.
pub(super) fn choose(fw: &Firmware, text: &[&[u8]], yes: u16, pause: usize, ready: impl FnOnce()) -> Option<bool> {
    // SAFETY: Firmware::new validated the live table. Boot services are still active.
    let input = unsafe { (*fw.table).con_in };
    if !super::super::aligned(input) {
        return None;
    }
    // SAFETY: The firmware owns this live console protocol until ExitBootServices.
    let (read, mut event) = unsafe { ((*input).read_key_stroke, (*input).wait_for_key) };
    if event.is_null() || !screen::note(text) {
        return None;
    }
    // Discard buffered keys without resetting every device of a combined console.
    let mut key = r_efi::protocols::simple_text_input::InputKey::default();
    let mut settled = false;
    loop {
        let mut quiet = true;
        for n in 0..=64 {
            // SAFETY: The live input protocol receives one writable key record.
            match unsafe { read(input, &mut key) } {
                efi::Status::NOT_READY => break,
                efi::Status::SUCCESS if n < 64 => quiet = false,
                _ => return None,
            }
        }
        if pause == 0 || (settled && quiet) {
            break;
        }
        settled = true;
        // SAFETY: Boot services are still active; a wait has no other effect.
        let _ = unsafe { (fw.services().stall)(pause) };
    }
    ready();
    loop {
        let mut index = usize::MAX;
        // SAFETY: One live console event and a writable index at application TPL.
        if unsafe { (fw.services().wait_for_event)(1, &mut event, &mut index) }
            != efi::Status::SUCCESS
            || index != 0
        {
            return None;
        }
        let mut key = r_efi::protocols::simple_text_input::InputKey::default();
        // SAFETY: The live input protocol receives one writable key record.
        match unsafe { read(input, &mut key) } {
            efi::Status::NOT_READY => continue,
            efi::Status::SUCCESS => match (key.scan_code, key.unicode_char) {
                (code, 0) if code == yes => return Some(true),
                (0x17, 0) => return Some(false), // Esc
                _ => {}
            },
            _ => return None,
        }
    }
}

/// The computer has a TPM, but what it holds is unknown, so nothing starts and nothing
/// was written. The serial port names the step and its number, no secret.
fn tpm_failed(reason: tpm_probe::Fail) -> ! {
    tpm_step(reason);
    fail(b"INSTALLER_TPM")
}

fn tpm_step((step, number): tpm_probe::Fail) {
    serial::write(b"BOOT:INSTALLER_TPM:");
    serial::write(step);
    serial::write(b":");
    serial::hex(number);
    serial::write(b"\n");
}

/// Reads only the tables that the kernel reads too.
struct Tables<'a>(&'a boot_protocol::MemoryMap<'a>);
impl PhysicalRead for Tables<'_> {
    fn read(&mut self, address: u64, output: &mut [u8]) -> core::result::Result<(), acpi::Error> {
        if !acpi::readable(self.0, address, output.len()) {
            return Err(acpi::Error::Address);
        }
        pci_root::Physical.read(address, output)
    }
}

/// Whether the installed system has the memory in which a password becomes a key (#2401), by
/// the rule of its kernel. What this loader holds now counts as taken, so a later start has at
/// least as much. It reads the tables with the code of the kernel: memory that the firmware
/// reserved for a device does not count, and without readable tables there is none. `None`: the
/// firmware gives no usable map.
fn derives(fw: &Firmware) -> Option<bool> {
    const CAPACITY: usize = 65536;
    static mut MAP: [u64; CAPACITY / 8] = [0; CAPACITY / 8];
    let buffer = core::ptr::addr_of_mut!(MAP).cast::<efi::MemoryDescriptor>();
    let mut size = CAPACITY;
    let (mut key, mut stride, mut version) = (0, 0, 0);
    // SAFETY: Before EBS, one thread and one call of this function. The static backing gives
    // alignment and the whole capacity, and no Rust reference to it exists.
    let status = unsafe {
        (fw.services().get_memory_map)(&mut size, buffer, &mut key, &mut stride, &mut version)
    };
    if status != efi::Status::SUCCESS || size > CAPACITY {
        return None;
    }
    // SAFETY: The firmware wrote `size` bytes there, and nothing writes them later.
    let bytes = unsafe { core::slice::from_raw_parts(buffer.cast::<u8>(), size) };
    let map = boot_protocol::MemoryMap::new(bytes, u32::try_from(stride).ok()?, version).ok()?;
    let ranges = (0..map.len()).filter_map(|index| {
        let d = map.descriptor(index)?;
        let range = kernel_core::Range::pages(d.physical_start, d.number_of_pages).ok()?;
        Some((range, d.memory_type, d.attributes))
    });
    let discovery = acpi::discover(&fw.acpi_handoff, &mut Tables(&map));
    let place = |devices| kernel_core::derivation::place(ranges, devices);
    Some(discovery.device_memory().is_some_and(|devices| {
        place(devices.map(|(start, end)| kernel_core::Range { start, end })).is_some()
    }))
}

/// The token, once `PENDING` holds its hash. No refusal before the first write
/// changes anything.
fn prepare(
    fw: &Firmware,
    tpm: Option<&tpm_probe::Tpm>,
    found: &Found,
) -> core::result::Result<[u8; 32], Refusal> {
    let start = medium(found)?;
    if !derives(fw).ok_or(Refusal::Store)? {
        return Err(Refusal::LittleMemory);
    }
    let tpm = tpm.ok_or(Refusal::NoTpm)?;
    let mut token = [0; 32];
    tpm_probe::random(fw, b"baryon-os loader install token v1", &mut token).map_err(|_| Refusal::NoRandom)?;
    let (locked, limits) = tpm.limits().map_err(|reason| {
        tpm_step(reason);
        Refusal::TpmRefuses
    })?;
    if locked || !limits.hold() {
        tpm_step((b"LIMITS", u64::from(limits.attempts) << 32 | u64::from(limits.seconds)));
        return Err(Refusal::TpmLimits);
    }
    // A TPM without P-384 keeps the key that is made next, so what can refuse goes first.
    let owned = tpm.owner_password().and_then(|set| Ok(set || tpm.owner_off()?));
    if owned.map_err(|reason| {
        tpm_step(reason);
        Refusal::TpmRefuses
    })? {
        tpm_step((b"OWNER", 0));
        return Err(Refusal::TpmRefuses);
    }
    // The first start of the new disk needs both, and by then the disk is erased.
    #[cfg(feature = "trial-installation")]
    let name = Ok(super::trial_installation::BOUND);
    #[cfg(not(feature = "trial-installation"))]
    let name = tpm.endorsement();
    name.and_then(|name| tpm_probe::prove(fw, tpm.protocol, &name, true))
        .map_err(|error| {
            let refusal = match error {
                tpm_session::Error::NoTemplate | tpm_session::Error::Hidden => Refusal::TpmOld,
                tpm_session::Error::Weak => Refusal::TpmWeak,
                tpm_session::Error::Full => Refusal::TpmRefuses,
                _ => Refusal::TpmKey,
            };
            tpm_step(tpm_probe::session_fail(error));
            refusal
        })?;
    // After the key, which takes room in the TPM too.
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

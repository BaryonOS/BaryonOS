//! B03 signed boot (ADR-049). Before ExitBootServices the loader looks for a
//! `NOSSLOT1` store on a Block I/O device, verifies each slot manifest with
//! BOTH pinned anchors (Ed25519 and ML-DSA-65), applies the firmware-held
//! version floor, reads and hashes the chosen image into the caller's file
//! buffer, raises the floor and only then returns the image length to the
//! existing ELF path. The store header is a hint for slot order, never an
//! authority; a failing slot falls back to the other; two failing slots stop
//! the boot with `BOOT:FAIL:NO_VALID_SLOT`; no store at all stops it with
//! `BOOT:FAIL:NO_STORE`. A `signed-boot` loader never falls back to the
//! unsigned ESP kernel of the other profiles.
//! With `policy-ingress-test` (B04, TEST only) the signer table comes from a
//! root-signed `\policy.bin` on the ESP instead of the compiled-in TEST table.
use super::{aligned, check, serial, Firmware, Result, PAGE_SIZE};
use core::{arch::asm, ffi::c_void, ptr};
use r_efi::{efi, protocols::block_io};
#[cfg(not(feature = "product-boot-test"))]
use update_core::{choose, Choice};
use update_core::{
    image_sector, image_sectors, manifest_sector, verify_image,
    Header, Manifest, Reject, SlotResult, HEADER_SECTOR, MANIFEST_LEN, MANIFEST_SECTORS, SECTOR,
    STORE_MAGIC, STORE_SECTORS,
};

const MAX_HANDLES: usize = 32;
/// Vendor GUID of the non-volatile variable `NieuwOsMinVersion`.
const FLOOR_GUID: efi::Guid = efi::Guid::from_fields(
    0x5040_2e54,
    0xa387,
    0x47bc,
    0x8f,
    0x75,
    &[0xdc, 0xd7, 0x9c, 0xd0, 0xa6, 0x03],
);
/// "NieuwOsMinVersion" as a terminated UTF-16 string.
const FLOOR_NAME: [u16; 18] = [
    78, 105, 101, 117, 119, 79, 115, 77, 105, 110, 86, 101, 114, 115, 105, 111, 110, 0,
];
/// B04 TEST: the policy-version floor, under the same vendor GUID.
#[cfg(feature = "policy-ingress-test")]
const POLICY_FLOOR_NAME: [u16; 19] = utf16(b"NieuwOsPolicyFloor\0");
/// B04 TEST: the signed policy envelope in the ESP root.
#[cfg(feature = "policy-ingress-test")]
const POLICY_PATH: [u16; 12] = utf16(b"\\policy.bin\0");

#[cfg(feature = "policy-ingress-test")]
const fn utf16<const N: usize>(ascii: &[u8; N]) -> [u16; N] {
    let mut out = [0u16; N];
    let mut index = 0;
    while index < N {
        out[index] = ascii[index] as u16;
        index += 1;
    }
    out
}

struct Store {
    protocol: *mut block_io::Protocol,
    media_id: u32,
}

impl Store {
    /// Read `count` whole sectors into our own allocation of at least that size.
    fn read(&self, lba: u32, count: u32, buffer: u64) -> core::result::Result<(), Reject> {
        // SAFETY: Live Block I/O protocol from the firmware handle; the caller's
        // buffer is a dedicated page allocation of at least count * 512 bytes.
        let status = unsafe {
            ((*self.protocol).read_blocks)(
                self.protocol,
                self.media_id,
                u64::from(lba),
                count as usize * SECTOR,
                buffer as *mut c_void,
            )
        };
        if status == efi::Status::SUCCESS {
            Ok(())
        } else {
            Err(Reject::Read)
        }
    }
}

fn locate(fw: &Firmware, scratch: u64) -> Result<Option<Store>> {
    let mut guid = block_io::PROTOCOL_GUID;
    let mut count = 0usize;
    let mut handles: *mut efi::Handle = ptr::null_mut();
    // SAFETY: Live boot services; outputs are valid locals, search key is null for BY_PROTOCOL.
    let status = unsafe {
        (fw.services().locate_handle_buffer)(
            efi::BY_PROTOCOL,
            &mut guid,
            ptr::null_mut(),
            &mut count,
            &mut handles,
        )
    };
    if status == efi::Status::NOT_FOUND {
        return Ok(None);
    }
    check(status, b"LOCATE_BLOCK_IO")?;
    if handles.is_null() {
        return Err(b"LOCATE_BLOCK_IO");
    }
    let mut found = None;
    for index in 0..count.min(MAX_HANDLES) {
        // SAFETY: The firmware filled `count` handles into the pool buffer.
        let handle = unsafe { *handles.add(index) };
        let Ok(protocol) = fw.protocol::<block_io::Protocol>(handle, block_io::PROTOCOL_GUID)
        else {
            continue;
        };
        // SAFETY: GUID-bound protocol instance; media pointer validated before the read.
        let media = unsafe { (*protocol).media };
        if !aligned(media) {
            continue;
        }
        // SAFETY: Non-null aligned media description owned by the live driver.
        let media = unsafe { *media };
        if !media.media_present
            || media.block_size != SECTOR as u32
            || media.last_block < u64::from(STORE_SECTORS) - 1
        {
            continue;
        }
        let store = Store {
            protocol,
            media_id: media.media_id,
        };
        if store.read(HEADER_SECTOR, 1, scratch).is_err() {
            continue;
        }
        // SAFETY: The firmware wrote one sector into our scratch page.
        let magic = unsafe { core::slice::from_raw_parts(scratch as *const u8, 8) };
        if magic == STORE_MAGIC {
            found = Some(store);
            break;
        }
    }
    // SAFETY: Pool buffer came from LocateHandleBuffer; freed exactly once.
    let _ = unsafe { (fw.services().free_pool)(handles.cast()) };
    Ok(found)
}

/// Read one floor variable; absent reads as 0.
fn floor<const N: usize>(fw: &Firmware, mut name: [u16; N]) -> Result<u64> {
    let mut guid = FLOOR_GUID;
    let mut attributes = 0u32;
    let mut size = 8usize;
    let mut value = [0u8; 8];
    // SAFETY: Live runtime services before EBS; all outputs are valid locals.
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
        return Ok(0);
    }
    check(status, b"FLOOR_READ")?;
    if size != 8 {
        return Err(b"FLOOR_SIZE");
    }
    Ok(u64::from_le_bytes(value))
}

#[cfg(not(feature = "product-boot-test"))]
fn raise_floor<const N: usize>(fw: &Firmware, mut name: [u16; N], version: u64) -> Result<()> {
    let mut guid = FLOOR_GUID;
    let mut value = version.to_le_bytes();
    // SAFETY: Live runtime services before EBS; NV + BS attributes, 8 data bytes.
    let status = unsafe {
        (fw.runtime().set_variable)(
            name.as_mut_ptr(),
            &mut guid,
            efi::VARIABLE_NON_VOLATILE | efi::VARIABLE_BOOTSERVICE_ACCESS,
            8,
            value.as_mut_ptr().cast(),
        )
    };
    check(status, b"FLOOR_WRITE")
}

/// The store header is a hint only; a bad one reads as slot A first.
fn header(scratch: u64) -> Header {
    // SAFETY: `locate` left the matching header sector in the scratch page.
    let header_bytes = unsafe { &*(scratch as *const [u8; SECTOR]) };
    Header::decode(header_bytes).unwrap_or_else(|_| {
        serial::write(b"BOOT:HEADER:REJECTED:FORMAT\n");
        Header {
            active: 0,
            generation: 0,
        }
    })
}

fn manifest(
    store: &Store,
    slot: u8,
    scratch: u64,
    verify: impl Fn(&[u8; MANIFEST_LEN]) -> SlotResult,
) -> SlotResult {
    store.read(manifest_sector(slot), MANIFEST_SECTORS, scratch)?;
    // SAFETY: Seven sectors (3584 bytes) were written into our 4 KiB scratch page.
    let bytes = unsafe { &*(scratch as *const [u8; MANIFEST_LEN]) };
    verify(bytes)
}

fn image(
    store: &Store,
    slot: u8,
    manifest: &Manifest,
    file_address: u64,
) -> core::result::Result<usize, Reject> {
    let sectors = image_sectors(manifest.image_length);
    store.read(image_sector(slot), sectors, file_address)?;
    let length = manifest.image_length as usize;
    // SAFETY: The file buffer is a dedicated MAX_FILE_SIZE allocation (>= 2 MiB);
    // the firmware wrote sectors * 512 >= length bytes; no other view exists.
    let bytes = unsafe { core::slice::from_raw_parts(file_address as *const u8, length) };
    verify_image(manifest, bytes)?;
    // A correctly signed image the loader cannot load is still not a valid
    // slot: reject it here so the other slot is tried and the floor is only
    // raised for an image that will actually run.
    elf_loader_core::parse(bytes).map_err(|_| Reject::Format)?;
    Ok(length)
}

fn slot_name(slot: u8) -> &'static [u8] {
    if slot == 0 {
        b"A"
    } else {
        b"B"
    }
}

fn reject_name(reject: Reject) -> &'static [u8] {
    match reject {
        Reject::Format => b"FORMAT",
        Reject::UnknownKey => b"UNKNOWN_KEY",
        Reject::Signature => b"SIGNATURE",
        Reject::Digest => b"DIGEST",
        Reject::Downgrade => b"DOWNGRADE",
        Reject::Read => b"READ",
        Reject::KeyRevoked => b"KEY_REVOKED",
        Reject::KeyExpired => b"KEY_EXPIRED",
        Reject::KeyNotYetValid => b"KEY_NOT_YET_VALID",
        Reject::KeyPolicy => b"KEY_POLICY",
    }
}

fn report(slot: u8, reject: Reject, printed: &mut [bool; 2]) {
    if printed[usize::from(slot)] {
        return;
    }
    printed[usize::from(slot)] = true;
    serial::write(b"BOOT:SLOT:");
    serial::write(slot_name(slot));
    serial::write(b":REJECTED:");
    serial::write(reject_name(reject));
    serial::write(b"\n");
}

fn fail(code: &[u8]) -> ! {
    serial::write(b"BOOT:FAIL:");
    serial::write(code);
    serial::write(b"\n");
    serial::exit(0x11)
}

/// ML-DSA-65 verification keeps about 200 KiB of live stack frames; the
/// firmware stack is not guaranteed to be that deep (OVMF: 128 KiB), so the
/// selection runs on a dedicated 1 MiB allocation.
const STACK_PAGES: usize = 256;

struct Context {
    fw: *const Firmware,
    device: efi::Handle,
    scratch: u64,
    file_address: u64,
    result: Result<usize>,
}

extern "efiapi" fn trampoline(context: *mut Context) {
    // SAFETY: `load` passes its live, exclusively borrowed context for the
    // duration of this single call and reads the result afterwards.
    let context = unsafe { &mut *context };
    // SAFETY: The firmware handle outlives `load`; no other reference is live.
    let fw = unsafe { &*context.fw };
    #[cfg(not(feature = "product-boot-test"))]
    let selected = select(fw, context.device, context.scratch, context.file_address);
    #[cfg(feature = "product-boot-test")]
    let selected = {
        let _ = context.device;
        product(fw, context.scratch, context.file_address)
    };
    context.result = selected;
}

/// `Ok(len)`: a verified, loadable image of `len` bytes is in the file
/// buffer and the floor covers its version. Every other outcome stops the
/// boot: structural firmware errors propagate, missing or invalid stores
/// end in `BOOT:FAIL:*`.
pub fn load(fw: &Firmware, device: efi::Handle, file_address: u64) -> Result<usize> {
    let scratch = fw.pages(1, efi::LOADER_DATA, None)?;
    let stack = fw.pages(STACK_PAGES, efi::LOADER_DATA, None)?;
    let mut context = Context {
        fw,
        device,
        scratch,
        file_address,
        result: Err(b"SIGNED_SELECT"),
    };
    let top = stack + STACK_PAGES as u64 * PAGE_SIZE;
    // SAFETY: Switch to the fresh page-aligned allocation for exactly one
    // efiapi (Win64) call: 32 bytes of shadow space are reserved, RSP stays
    // 16-byte aligned at the call, r12 (callee-saved, declared clobbered)
    // carries the old RSP back, and every caller-saved register is clobbered.
    unsafe {
        asm!(
            "mov r12, rsp",
            "mov rsp, {top}",
            "sub rsp, 32",
            "call {f}",
            "mov rsp, r12",
            top = in(reg) top,
            f = sym trampoline,
            in("rcx") ptr::addr_of_mut!(context),
            out("r12") _,
            clobber_abi("efiapi"),
        );
    }
    fw.free_pages(stack, STACK_PAGES)?;
    fw.free_pages(scratch, 1)?;
    context.result
}

#[cfg(not(feature = "product-boot-test"))]
fn select(fw: &Firmware, device: efi::Handle, scratch: u64, file_address: u64) -> Result<usize> {
    serial::init();
    #[cfg(feature = "signed-policy-probe-test")]
    {
        // Public immutable TEST inputs only. The probe has no I/O interface and
        // does not select or install a policy, image, root or firmware floor.
        let report = update_core::policy_envelope::probe::run();
        serial::write(b"BOOT:POLICY_PROBE:COUNT:");
        serial::decimal(report.cases);
        serial::write(b"\nBOOT:POLICY_PROBE:MASK:");
        serial::decimal(report.passed_mask);
        serial::write(b"\n");
        if !report.passed() {
            fail(b"POLICY_PROBE");
        }
        serial::write(b"BOOT:POLICY_PROBE:PASS\n");
    }
    // B04 TEST: the authenticated policy, not the compiled-in table, names the
    // signers. It is checked before the store is read; nothing is written yet.
    #[cfg(feature = "policy-ingress-test")]
    let policy = ingress(fw, device, file_address)?;
    #[cfg(feature = "policy-ingress-test")]
    let trust = update_core::policy::TrustPolicy::new(&policy.table[..policy.count])
        .unwrap_or_else(|_| fail(b"POLICY_INVALID"));
    #[cfg(feature = "policy-ingress-test")]
    let verify = |bytes: &[u8; MANIFEST_LEN]| trust.verify_manifest(bytes);
    #[cfg(not(feature = "policy-ingress-test"))]
    let verify = {
        let _ = device;
        update_core::test_policy::verify_manifest
    };
    let Some(store) = locate(fw, scratch)? else {
        // An unsigned ESP kernel is never an alternative for this loader.
        fail(b"NO_STORE");
    };
    let header = header(scratch);
    let floor = floor(fw, FLOOR_NAME)?;
    serial::write(b"BOOT:FLOOR:");
    serial::decimal(floor);
    serial::write(b"\n");
    #[cfg(feature = "policy-ingress-test")]
    let effective = core::cmp::max(floor, policy.min_image);
    #[cfg(not(feature = "policy-ingress-test"))]
    let effective = floor;
    let mut slots: [SlotResult; 2] = [
        manifest(&store, 0, scratch, verify),
        manifest(&store, 1, scratch, verify),
    ];
    let mut printed = [false; 2];
    loop {
        let (choice, reasons) = choose(&header, slots, effective);
        let Some(Choice { slot, manifest }) = choice else {
            for (index, reason) in reasons.into_iter().enumerate() {
                if let Some(reject) = reason {
                    report(index as u8, reject, &mut printed);
                }
            }
            fail(b"NO_VALID_SLOT");
        };
        match image(&store, slot, &manifest, file_address) {
            Ok(length) => {
                if let Some(reject) = reasons[usize::from(update_core::other(slot))] {
                    report(update_core::other(slot), reject, &mut printed);
                }
                serial::write(b"BOOT:SLOT:");
                serial::write(slot_name(slot));
                serial::write(b":VERSION:");
                serial::decimal(manifest.version);
                serial::write(b"\n");
                if manifest.version > floor {
                    raise_floor(fw, FLOOR_NAME, manifest.version)?;
                }
                // Only after a verified, loadable image under this policy.
                #[cfg(feature = "policy-ingress-test")]
                if policy.version > policy.floor {
                    raise_floor(fw, POLICY_FLOOR_NAME, policy.version)?;
                    serial::write(b"BOOT:POLICY:FLOOR_RAISED:");
                    serial::decimal(policy.version);
                    serial::write(b"\n");
                }
                serial::write(b"BOOT:SIGNED:OK\n");
                return Ok(length);
            }
            Err(reject) => {
                report(slot, reject, &mut printed);
                slots[usize::from(slot)] = Err(reject);
            }
        }
    }
}

/// B03 P1 (ADR-B03-PRODUCT-TPM-20261217 item 7): classify the TPM, decide with
/// `trial::product_step` and run only what it plans. This loader writes
/// nothing: no UEFI floor (it has no `SetVariable` call), no TPM NV and no
/// store. Its only TPM change is the PCR 13 `CLOSED` extend the plan requires
/// before handover; a failed extend halts (`BOOT:FAIL:TPM_EXTEND`).
/// Recovery slots arrive with P2: both are `None`, so every restricted row
/// halts with `BOOT:RECOVERY:REQUIRED` and the compiled-in minimum is unused.
#[cfg(feature = "product-boot-test")]
fn product(fw: &Firmware, scratch: u64, file_address: u64) -> Result<usize> {
    use core::fmt::Write;
    use update_core::trial::{
        product_step, Handover, Mode, Observation, Outcome, Phase, SlotView, HEALTH_LIST_1,
    };
    struct Serial;
    impl Write for Serial {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            serial::write(text.as_bytes());
            Ok(())
        }
    }

    serial::init();
    let Some(store) = locate(fw, scratch)? else {
        fail(b"NO_STORE");
    };
    let header = header(scratch);
    let uefi_floor = floor(fw, FLOOR_NAME)?;
    let (tpm, tcg2) = super::tpm_probe::classify(fw);
    // `SlotView` means manifest and image verified, so verify both images.
    let mut manifests = [None; 2];
    let mut printed = [false; 2];
    for slot in 0..2u8 {
        let verified = manifest(&store, slot, scratch, update_core::test_policy::verify_manifest)
            .and_then(|m| image(&store, slot, &m, file_address).map(|_| m));
        match verified {
            Ok(m) => manifests[usize::from(slot)] = Some(m),
            Err(reject) => report(slot, reject, &mut printed),
        }
    }
    loop {
        let observation = Observation {
            tpm,
            uefi_floor,
            slots: manifests.map(|m| m.as_ref().map(SlotView::of)),
            hint: header.active,
        };
        let mut plan = product_step(&observation, HEALTH_LIST_1, false, &[None, None], 0);
        if !plan.writes.is_empty() {
            fail(b"PRODUCT_WRITE"); // unreachable without a verified identity
        }
        let mut length = 0;
        if let Outcome::Handover(Handover {
            slot, mode, extend, ..
        }) = plan.outcome
        {
            if mode != Mode::KnownGood {
                fail(b"PRODUCT_MODE"); // trials and recovery images arrive with P2
            }
            let Some(m) = manifests[usize::from(slot)] else {
                fail(b"PRODUCT_SLOT");
            };
            // The file buffer holds the last slot verified: read and verify again.
            match image(&store, slot, &m, file_address) {
                Ok(len) => length = len,
                Err(reject) => {
                    report(slot, reject, &mut printed);
                    manifests[usize::from(slot)] = None;
                    continue;
                }
            }
            let closed = match extend {
                None => true,
                Some(Phase::Closed) if !cfg!(feature = "product-tpm-fault-test") => {
                    tcg2.is_some_and(|p| super::tpm_probe::extend_closed(p).is_ok())
                }
                Some(_) => false,
            };
            if !closed {
                plan.extend_failed();
            }
        }
        for marker in plan.markers.iter() {
            let _ = writeln!(Serial, "{marker}");
        }
        if let Outcome::Halt(_) = plan.outcome {
            serial::exit(0x11);
        }
        serial::write(b"BOOT:SIGNED:OK\n");
        return Ok(length);
    }
}

/// The authenticated signer table and versions of one B04 TEST policy.
#[cfg(feature = "policy-ingress-test")]
struct Ingress {
    table: [update_core::policy::Signer; update_core::policy::MAX_SIGNERS],
    count: usize,
    version: u64,
    floor: u64,
    min_image: u64,
}

/// B04 TEST ingress: read `\policy.bin` from the boot volume into the file
/// buffer, authenticate it with the pinned synthetic TEST root and refuse a
/// version below the stored policy floor. Writes nothing; every refusal stops
/// the boot with its own `BOOT:FAIL:*`. The signers are copied out, so the
/// file buffer is free for the image afterwards.
#[cfg(feature = "policy-ingress-test")]
fn ingress(fw: &Firmware, device: efi::Handle, buffer: u64) -> Result<Ingress> {
    use update_core::policy_envelope::{verify_policy, PolicyReject};
    let Ok((root, file)) = fw.open_file(device, POLICY_PATH) else {
        fail(b"POLICY_MISSING");
    };
    let length = fw.read_kernel(file, buffer);
    fw.close(file)?;
    fw.close(root)?;
    let Ok(length) = length else {
        fail(b"POLICY_READ");
    };
    // SAFETY: The firmware wrote `length` <= MAX_FILE_SIZE bytes into the
    // dedicated file buffer; this view ends before any image is read into it.
    let bytes = unsafe { core::slice::from_raw_parts(buffer as *const u8, length) };
    let policy = match verify_policy(bytes, &update_core::test_policy::POLICY_ROOT) {
        Ok(policy) => policy,
        Err(reject) => {
            serial::write(b"BOOT:POLICY:REJECTED:");
            serial::write(match reject {
                PolicyReject::Format => b"FORMAT",
                PolicyReject::Target => b"TARGET",
                PolicyReject::Root => b"ROOT",
                PolicyReject::Role => b"ROLE",
                PolicyReject::SignerTable => b"SIGNER_TABLE",
                PolicyReject::Successor => b"SUCCESSOR",
                PolicyReject::Revocation => b"REVOCATION",
                PolicyReject::Binding => b"BINDING",
                PolicyReject::Core(reject) => reject_name(reject),
            });
            serial::write(b"\n");
            fail(b"POLICY_INVALID");
        }
    };
    let floor = floor(fw, POLICY_FLOOR_NAME)?;
    serial::write(b"BOOT:POLICY:VERSION:");
    serial::decimal(policy.version());
    serial::write(b"\nBOOT:POLICY:FLOOR:");
    serial::decimal(floor);
    serial::write(b"\n");
    if policy.version() < floor {
        fail(b"POLICY_ROLLBACK");
    }
    // verify_policy guarantees 1..=MAX_SIGNERS entries.
    let first = policy
        .signer(0)
        .unwrap_or_else(|| fail(b"POLICY_INVALID"));
    let mut table = [first; update_core::policy::MAX_SIGNERS];
    for (index, entry) in table.iter_mut().enumerate().take(policy.signer_count()) {
        *entry = policy
            .signer(index)
            .unwrap_or_else(|| fail(b"POLICY_INVALID"));
    }
    Ok(Ingress {
        table,
        count: policy.signer_count(),
        version: policy.version(),
        floor,
        min_image: policy.minimum_image_version(),
    })
}

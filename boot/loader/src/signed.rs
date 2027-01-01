//! B03 signed boot (ADR-049). Before ExitBootServices the loader looks for a
//! `BOSSLOT2` store on a Block I/O device, verifies each slot manifest with
//! BOTH pinned anchors (Ed25519 and ML-DSA-65), applies the firmware-held
//! version floor, reads and hashes the chosen image into the caller's file
//! buffer, raises the floor and only then returns the image length to the
//! existing ELF path. The store header is a hint for slot order, never an
//! authority; a failing slot falls back to the other; two failing slots stop
//! the boot with `BOOT:FAIL:NO_VALID_SLOT`; no store at all stops it with
//! `BOOT:FAIL:NO_STORE`, and one on sectors of another size than 512 bytes with
//! `BOOT:FAIL:SECTOR_SIZE`. A store of an older version on the start disk stops with
//! `BOOT:FAIL:OLD_STORE`. A `signed-boot` loader never falls back to the
//! unsigned ESP kernel of the other profiles.
//! With `policy-ingress-test` (B04, TEST only) the signer table comes from a
//! root-signed `\policy.bin` on the ESP instead of the compiled-in TEST table.
//! The policy is decided against a stored `PolicyAnchor` (version + body
//! digest): only the pinned bootstrap policy without an anchor, the exact
//! anchored body at the same version, or a `validate_successor` transition from
//! the anchored predecessor (`\policy-prev.bin`). The chosen image must be
//! bound to the policy (`\bind-a.bin`/`\bind-b.bin`, `verify_bound_image`).
//! A verified bootstrap or newer policy is anchored on sight, before any slot
//! is tried; the image floor is raised only after a verified, bound, loadable
//! image.
use super::{aligned, check, serial, session::Session, Firmware, Result, PAGE_SIZE};
#[cfg(feature = "product-boot-test")]
use boot_protocol::trial::HEALTH_LIST_DESKTOP;
#[cfg(not(feature = "smp-handoff"))]
use boot_protocol::{endorsement::Endorsement, medium::Medium, recovery::Reason};
use boot_protocol::{boot_disk::BootDisk, install::Install, session::image_name, trial::TrialHandoff};
#[cfg(feature = "product-boot-test")]
use core::sync::atomic::{AtomicI32, AtomicU8, Ordering};
use core::{
    arch::asm,
    ffi::c_void,
    mem::{offset_of, MaybeUninit},
    ptr,
};
use r_efi::{efi, protocols::block_io};
#[cfg(not(feature = "product-boot-test"))]
use update_core::{choose, Choice};
#[cfg(feature = "product-boot-test")]
use update_core::{
    recovery_image_sector, recovery_manifest_sector, RECOVERY_INBOX_IMAGE, RECOVERY_INBOX_MANIFEST,
    RECOVERY_REQUEST, REQUEST_SECTORS,
};
use update_core::{
    image_sector, image_sectors, manifest_in, manifest_sector, verify_image,
    Header, Manifest, Reject, SlotResult, HEADER_COPY_SECTOR, HEADER_SECTOR, MANIFEST_LEN, MANIFEST_SECTORS, SECTOR,
    OLD_STORE_MAGIC, STORE_MAGIC, STORE_SECTORS,
};

#[cfg(feature = "product-boot-test")]
#[path = "first_start.rs"]
mod first_start;
#[cfg(feature = "product-boot-test")]
#[path = "installer.rs"]
mod installer;
#[cfg(feature = "trial-installation")]
#[path = "trial_installation.rs"]
mod trial_installation;

const MAX_HANDLES: usize = 32;
/// Vendor GUID of the non-volatile variable `BaryonOsMinVersion`.
const FLOOR_GUID: efi::Guid = efi::Guid::from_fields(
    0x5040_2e54,
    0xa387,
    0x47bc,
    0x8f,
    0x75,
    &[0xdc, 0xd7, 0x9c, 0xd0, 0xa6, 0x03],
);
/// The release check reads this in the file: it wants the second text and refuses the first. A static that is
/// printed through `black_box` stays in one piece; the compiler splits a plain text into single characters.
#[used]
static KIND: [u8; 20] = *if cfg!(feature = "signed-boot-test") {
    b"TEST:LOADER_ANCHORS\n"
} else {
    b"RULE:SECURE_BOOT_ON\n"
};
const FLOOR_NAME: [u16; 19] = utf16(b"BaryonOsMinVersion\0");
/// The only attributes a trusted floor or anchor variable may carry: firmware
/// writes it, nothing after ExitBootServices can (no runtime access).
const FLOOR_ATTRIBUTES: u32 = efi::VARIABLE_NON_VOLATILE | efi::VARIABLE_BOOTSERVICE_ACCESS;
/// B04 TEST: the committed policy anchor (canonical 120-byte `PolicyAnchor`
/// encoding: version, body digest, image floor, last transition), under the
/// same vendor GUID.
#[cfg(feature = "policy-ingress-test")]
const POLICY_ANCHOR_NAME: [u16; 21] = utf16(b"BaryonOsPolicyAnchor\0");
/// B04 TEST: the signed policy envelope in the ESP root.
#[cfg(feature = "policy-ingress-test")]
const POLICY_PATH: [u16; 12] = utf16(b"\\policy.bin\0");
/// B04 TEST: the anchored predecessor envelope, read only for a newer policy.
#[cfg(feature = "policy-ingress-test")]
const PREDECESSOR_PATH: [u16; 17] = utf16(b"\\policy-prev.bin\0");
/// B04 TEST: per-slot image bindings (`B03BND01`) to the active policy.
#[cfg(feature = "policy-ingress-test")]
const BINDING_PATHS: [[u16; 12]; 2] = [utf16(b"\\bind-a.bin\0"), utf16(b"\\bind-b.bin\0")];

const fn utf16<const N: usize>(ascii: &[u8; N]) -> [u16; N] {
    // Every name constant is built here at compile time: refuse a missing NUL.
    assert!(N > 0 && ascii[N - 1] == 0, "UTF-16 name without NUL terminator");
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
    #[cfg(feature = "product-boot-test")]
    handle: efi::Handle,
    /// Only after the disk layout was accepted.
    #[cfg(feature = "product-boot-test")]
    writable: bool,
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

#[cfg(feature = "product-boot-test")]
impl Store {
    /// Write `count` whole sectors from our own allocation and flush them. Every
    /// write of this loader to a disk is here.
    fn write(&self, lba: u32, count: u32, buffer: u64) -> bool {
        if !self.writable {
            return false;
        }
        // SAFETY: Live Block I/O protocol from the firmware handle; the caller's
        // buffer is a dedicated page allocation of at least count * 512 bytes.
        let status = unsafe {
            ((*self.protocol).write_blocks)(
                self.protocol,
                self.media_id,
                u64::from(lba),
                count as usize * SECTOR,
                buffer as *mut c_void,
            )
        };
        status == efi::Status::SUCCESS && self.flush()
    }

    /// The disk confirms that everything written before is on its medium.
    fn flush(&self) -> bool {
        // SAFETY: Live Block I/O protocol from the firmware handle.
        self.writable
            && unsafe { ((*self.protocol).flush_blocks)(self.protocol) } == efi::Status::SUCCESS
    }
}

/// A firmware that starts quickly connects only the disk that it boots from, so
/// the search is repeated once after every driver was offered every device. The
/// product loader did that before it recorded the display, and does not repeat it.
fn locate(fw: &Firmware, boot: efi::Handle, scratch: u64) -> Result<Option<Store>> {
    if let Some(store) = search(fw, boot, scratch)? {
        return Ok(Some(store));
    }
    if cfg!(feature = "product-boot-test") {
        return Ok(None);
    }
    connect_all(fw)?;
    search(fw, boot, scratch)
}

/// Offers every device to every driver.
pub fn connect_all(fw: &Firmware) -> Result<()> {
    let mut count = 0usize;
    let mut handles: *mut efi::Handle = ptr::null_mut();
    // SAFETY: Live boot services; outputs are valid locals, all handles need no search key.
    let status = unsafe {
        (fw.services().locate_handle_buffer)(
            efi::ALL_HANDLES,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut count,
            &mut handles,
        )
    };
    check(status, b"LOCATE_HANDLES")?;
    if handles.is_null() {
        return Err(b"LOCATE_HANDLES");
    }
    for index in 0..count {
        // SAFETY: The firmware filled `count` handles; it refuses a handle that is gone or no
        // controller, and the caller looks at what is there afterwards.
        let _ = unsafe {
            (fw.services().connect_controller)(
                *handles.add(index),
                ptr::null_mut(),
                ptr::null_mut(),
                true.into(),
            )
        };
    }
    // SAFETY: Pool buffer came from LocateHandleBuffer; freed exactly once.
    let _ = unsafe { (fw.services().free_pool)(handles.cast()) };
    Ok(())
}

/// The media description of a block device. The firmware fills its `bool` fields,
/// and Rust allows only 0 and 1 there, so any other value becomes 1 first.
pub fn media(fw: &Firmware, handle: efi::Handle) -> Result<block_io::Media> {
    type Media = block_io::Media;
    const FLAGS: [usize; 5] = [
        offset_of!(Media, removable_media),
        offset_of!(Media, media_present),
        offset_of!(Media, logical_partition),
        offset_of!(Media, read_only),
        offset_of!(Media, write_caching),
    ];
    let protocol = fw.protocol::<block_io::Protocol>(handle, block_io::PROTOCOL_GUID)?;
    // SAFETY: GUID-bound protocol instance; the media pointer is checked before its use.
    let source = unsafe { (*protocol).media };
    if !aligned(source) {
        return Err(b"MEDIA");
    }
    let mut media = MaybeUninit::<Media>::uninit();
    // SAFETY: The source is a non-null aligned description owned by the live driver, and the
    // target our own of the same type. Bytes are copied, so no `bool` is read before the five
    // flags, one byte each, are 0 or 1. Every bit pattern is valid for the other fields.
    unsafe {
        let bytes = media.as_mut_ptr().cast::<u8>();
        ptr::copy_nonoverlapping(source.cast::<u8>(), bytes, size_of::<Media>());
        for flag in FLAGS {
            let flag = bytes.add(flag);
            flag.write(u8::from(flag.read() != 0));
        }
        Ok(media.assume_init())
    }
}

/// The first store on the disk that this loader was read from. Only when that disk
/// has no partition for a store, the first one on any other disk: an installation
/// medium never starts what is on the disk to install on, also when it is damaged. A trial never
/// looks at another disk, so it cannot write to one either.
fn search(fw: &Firmware, boot: efi::Handle, scratch: u64) -> Result<Option<Store>> {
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
    let mut own_store = false;
    // Every device is tried for the first header before any for the copy.
    let headers = [HEADER_SECTOR, HEADER_COPY_SECTOR];
    let count = count.min(MAX_HANDLES);
    let order = headers
        .into_iter()
        .flat_map(|s| (0..count).map(move |i| (s, i)));
    for (own, (sector, index)) in [true, false]
        .into_iter()
        .flat_map(|own| order.clone().map(move |at| (own, at)))
    {
        // SAFETY: The firmware filled `count` handles into the pool buffer.
        let handle = unsafe { *handles.add(index) };
        if !own && (own_store || cfg!(feature = "trial-installation")) {
            break;
        }
        if own != on_disk(fw, handle, boot) {
            continue;
        }
        own_store |= own && is_store(fw, handle);
        let Ok(protocol) = fw.protocol::<block_io::Protocol>(handle, block_io::PROTOCOL_GUID)
        else {
            continue;
        };
        let Ok(media) = media(fw, handle) else {
            continue;
        };
        // The store counts sectors of 512 bytes.
        if own && media.media_present && media.block_size != SECTOR as u32 && is_store(fw, handle) {
            fail(b"SECTOR_SIZE");
        }
        if !media.media_present || media.block_size != SECTOR as u32 {
            continue;
        }
        let store = Store {
            protocol,
            media_id: media.media_id,
            #[cfg(feature = "product-boot-test")]
            handle,
            #[cfg(feature = "product-boot-test")]
            writable: false,
        };
        let starts_with = |magic: [u8; 8]| {
            store.read(sector, 1, scratch).is_ok()
                // SAFETY: The firmware wrote one sector into our scratch pages.
                && unsafe { core::slice::from_raw_parts(scratch as *const u8, 8) } == magic
        };
        // An older store is also smaller, so this comes before the size.
        if own && sector == HEADER_SECTOR && is_store(fw, handle) && starts_with(OLD_STORE_MAGIC) {
            fail(b"OLD_STORE");
        }
        if media.last_block < u64::from(STORE_SECTORS) - 1
            // Only the product loader tells the kernel about partitions.
            || (cfg!(not(feature = "product-boot-test")) && media.logical_partition)
        {
            continue;
        }
        if starts_with(STORE_MAGIC) {
            found = Some(store);
            break;
        }
    }
    // SAFETY: Pool buffer came from LocateHandleBuffer; freed exactly once.
    let _ = unsafe { (fw.services().free_pool)(handles.cast()) };
    Ok(found)
}

/// This partition is on the disk of `boot`.
#[cfg(feature = "product-boot-test")]
use crate::disk::{is_store, together as on_disk};
#[cfg(not(feature = "product-boot-test"))]
fn on_disk(_: &Firmware, _: efi::Handle, _: efi::Handle) -> bool {
    false
}
#[cfg(not(feature = "product-boot-test"))]
fn is_store(_: &Firmware, _: efi::Handle) -> bool {
    false
}

/// Read one floor variable; absent reads as 0. A floor with any attributes
/// other than NV + BS (for example runtime access, which an OS could rewrite)
/// is untrusted and stops the boot with `BOOT:FAIL:FLOOR_ATTRIBUTES`.
fn floor<const N: usize>(fw: &Firmware, name: [u16; N]) -> Result<u64> {
    let value = read_floor(fw, name);
    if value == Err(b"FLOOR_ATTRIBUTES") {
        fail(b"FLOOR_ATTRIBUTES");
    }
    value
}

/// The same, for a caller that stops with a text of its own.
fn read_floor<const N: usize>(fw: &Firmware, mut name: [u16; N]) -> Result<u64> {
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
    if attributes != FLOOR_ATTRIBUTES {
        return Err(b"FLOOR_ATTRIBUTES");
    }
    if size != 8 {
        return Err(b"FLOOR_SIZE");
    }
    Ok(u64::from_le_bytes(value))
}

fn raise_floor<const N: usize>(fw: &Firmware, mut name: [u16; N], version: u64) -> Result<()> {
    let mut guid = FLOOR_GUID;
    let mut value = version.to_le_bytes();
    // SAFETY: Live runtime services before EBS; NV + BS attributes, 8 data bytes.
    let status = unsafe {
        (fw.runtime().set_variable)(
            name.as_mut_ptr(),
            &mut guid,
            FLOOR_ATTRIBUTES,
            8,
            value.as_mut_ptr().cast(),
        )
    };
    check(status, b"FLOOR_WRITE")
}

/// The store header is a hint only; a bad or unreadable one reads as slot A first.
fn header(store: &Store, scratch: u64) -> Header {
    let read = store.read(HEADER_SECTOR, 1, scratch);
    // SAFETY: One sector of our own scratch page, initialised by `locate`.
    let header_bytes = unsafe { &*(scratch as *const [u8; SECTOR]) };
    read.and_then(|()| Header::decode(header_bytes)).unwrap_or_else(|reject| {
        serial::write(b"BOOT:HEADER:REJECTED:");
        serial::write(reject_name(reject));
        serial::write(b"\n");
        Header {
            active: 0,
            generation: 0,
        }
    })
}

/// Two manifests with their padding, for the inboxes of an installation medium. Everything
/// else uses the first part.
const SCRATCH_PAGES: usize = (2 * MANIFEST_SECTORS as usize * SECTOR).div_ceil(4096);

fn manifest(
    store: &Store,
    sector: u32,
    scratch: u64,
    verify: impl Fn(&[u8; MANIFEST_LEN]) -> SlotResult,
) -> SlotResult {
    store.read(sector, MANIFEST_SECTORS, scratch)?;
    // SAFETY: `SCRATCH_PAGES` has room for two manifests with their padding, and the firmware
    // wrote one of them here.
    let bytes = unsafe {
        core::slice::from_raw_parts(scratch as *const u8, MANIFEST_SECTORS as usize * SECTOR)
    };
    verify(manifest_in(bytes)?)
}

fn image(
    store: &Store,
    sector: u32,
    manifest: &Manifest,
    file_address: u64,
) -> core::result::Result<usize, Reject> {
    let sectors = image_sectors(manifest.image_length);
    store.read(sector, sectors, file_address)?;
    let length = manifest.image_length as usize;
    // SAFETY: The file buffer is a dedicated MAX_FILE_SIZE allocation (at least
    // MAX_IMAGE_LEN, asserted below); the firmware wrote sectors * 512 >= length bytes; no other view exists.
    let bytes = unsafe { core::slice::from_raw_parts(file_address as *const u8, length) };
    loadable(manifest, bytes)?;
    Ok(length)
}

fn loadable(manifest: &Manifest, bytes: &[u8]) -> core::result::Result<(), Reject> {
    verify_image(manifest, bytes)?;
    // A correctly signed image the loader cannot load is still not a valid
    // slot: reject it here so the other slot is tried and the floor is only
    // raised for an image that will actually run.
    elf_loader_core::parse(bytes).map_err(|_| Reject::Format)?;
    Ok(())
}

const _: () = assert!(update_core::MAX_IMAGE_LEN as usize <= elf_loader_core::MAX_FILE_SIZE);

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
    #[cfg(feature = "product-boot-test")]
    super::screen::stopped(code);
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
    #[cfg(feature = "product-boot-test")]
    session: *const Option<Session>,
    result: Result<Loaded>,
}

/// A verified image in the file buffer, and what the kernel hears about it.
// The old wire profile passes only the length on.
#[cfg_attr(feature = "smp-handoff", allow(dead_code))]
pub struct Loaded {
    /// Bytes of the image.
    pub length: usize,
    pub trial: Option<TrialHandoff>,
    /// Why this is a recovery start; `None` in every other start.
    #[cfg(not(feature = "smp-handoff"))]
    pub recovery: Option<Reason>,
    /// Its name in the session record.
    pub image: u64,
    /// Only from the product path.
    pub disk: Option<BootDisk>,
    /// The enrolled endorsement key; only from the product path.
    #[cfg(not(feature = "smp-handoff"))]
    pub endorsement: Endorsement,
    /// Only from an installation medium.
    pub install: Option<Install>,
    #[cfg(not(feature = "smp-handoff"))]
    pub medium: Option<Medium>,
    #[cfg(all(feature = "product-boot-test", feature = "framebuffer"))]
    pub framebuffer: boot_protocol::graphics::FramebufferInfo,
}

extern "efiapi" fn trampoline(context: *mut Context) {
    // SAFETY: `load` passes its live, exclusively borrowed context for the
    // duration of this single call and reads the result afterwards.
    let context = unsafe { &mut *context };
    // SAFETY: The firmware handle outlives `load`; no other reference is live.
    let fw = unsafe { &*context.fw };
    #[cfg(not(feature = "product-boot-test"))]
    let selected = select(fw, context.device, context.scratch, context.file_address)
        .map(|(length, image)| Loaded {
            length,
            trial: None,
            image,
            disk: None,
            #[cfg(not(feature = "smp-handoff"))]
            endorsement: Endorsement::NONE,
            install: None,
            #[cfg(not(feature = "smp-handoff"))]
            recovery: None,
            #[cfg(not(feature = "smp-handoff"))]
            medium: None,
        });
    #[cfg(feature = "product-boot-test")]
    // SAFETY: Like the firmware handle, it outlives `load` and is not written.
    let session = unsafe { &*context.session }.as_ref();
    #[cfg(feature = "product-boot-test")]
    let selected = product(fw, context.device, context.scratch, context.file_address, session);
    context.result = selected;
}

/// `Ok(len)`: a verified, loadable image of `len` bytes is in the file
/// buffer and the floor covers its version. Every other outcome stops the
/// boot: structural firmware errors propagate, missing or invalid stores
/// end in `BOOT:FAIL:*`.
pub fn load(
    fw: &Firmware,
    device: efi::Handle,
    file_address: u64,
    _session: &Option<Session>,
) -> Result<Loaded> {
    serial::init();
    serial::write(core::hint::black_box(&KIND));
    #[cfg(feature = "trial-installation")]
    trial_installation::mark();
    // Before the first read of a store or a request and before any write, so that nothing starts. The
    // anchors decide it, never a setting or a file. A replaced loader can leave this out; against that one the TPM stands.
    #[cfg(any(not(feature = "signed-boot-test"), feature = "secure-boot-rule-test"))]
    if super::capture_secure_boot(fw) != boot_protocol::firmware::SecureBoot::Enabled {
        fail(b"SECURE_BOOT");
    }
    let scratch = fw.pages(SCRATCH_PAGES, efi::LOADER_DATA, None)?;
    let stack = fw.pages(STACK_PAGES, efi::LOADER_DATA, None)?;
    let mut context = Context {
        fw,
        device,
        scratch,
        file_address,
        #[cfg(feature = "product-boot-test")]
        session: _session,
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
    fw.free_pages(scratch, SCRATCH_PAGES)?;
    context.result
}

#[cfg(not(feature = "product-boot-test"))]
fn select(fw: &Firmware, device: efi::Handle, scratch: u64, file_address: u64) -> Result<(usize, u64)> {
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
    // The image floor (and its attributes) is checked first, so an untrusted
    // floor stops the boot before the B04 policy anchor can be committed.
    let floor = floor(fw, FLOOR_NAME)?;
    // B04 TEST: the authenticated policy, not the compiled-in table, names the
    // signers. It is checked before the store is read; its anchor commit is the
    // only write before a slot is chosen.
    #[cfg(feature = "policy-ingress-test")]
    let mut envelope = [0u8; update_core::policy_envelope::MAX_POLICY_ENVELOPE_LEN];
    #[cfg(feature = "policy-ingress-test")]
    let policy = ingress(fw, device, file_address, &mut envelope)?;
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
    let Some(store) = locate(fw, device, scratch)? else {
        // An unsigned ESP kernel is never an alternative for this loader.
        fail(b"NO_STORE");
    };
    let header = header(&store, scratch);
    serial::write(b"BOOT:FLOOR:");
    serial::decimal(floor);
    serial::write(b"\n");
    #[cfg(feature = "policy-ingress-test")]
    let effective = core::cmp::max(floor, policy.image_floor());
    #[cfg(not(feature = "policy-ingress-test"))]
    let effective = floor;
    let mut slots: [SlotResult; 2] = [
        manifest(&store, manifest_sector(0), scratch, verify),
        manifest(&store, manifest_sector(1), scratch, verify),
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
        match image(&store, image_sector(slot), &manifest, file_address) {
            Ok(length) => {
                // B04 TEST: the chosen image must also be bound to this policy.
                #[cfg(feature = "policy-ingress-test")]
                if let Err(reject) =
                    bound(&policy, &store, &manifest, slot, scratch, (file_address, length), effective)
                {
                            printed[usize::from(slot)] = true;
                            serial::write(b"BOOT:SLOT:");
                            serial::write(slot_name(slot));
                            match reject {
                                None => serial::write(b":REJECTED:UNBOUND\n"),
                                Some(reject) => {
                                    serial::write(b":REJECTED:BINDING:");
                                    serial::write(policy_reject_name(reject));
                                    serial::write(b"\n");
                                }
                            }
                            slots[usize::from(slot)] = Err(Reject::KeyPolicy);
                            continue;
                }
                if let Some(reject) = reasons[usize::from(update_core::other(slot))] {
                    report(update_core::other(slot), reject, &mut printed);
                }
                serial::write(b"BOOT:SLOT:");
                serial::write(slot_name(slot));
                serial::write(b":VERSION:");
                serial::decimal(manifest.version);
                serial::write(b"\n");
                // Write order (B04 TEST): the policy anchor was committed on
                // sight in `ingress`; the image floor follows only here, after a
                // verified, bound, loadable image. If this second write fails,
                // only the more restrictive policy anchor is raised, and the
                // error still ends in `M1:FAIL:FLOOR_WRITE` (raw 35), never in
                // a handover.
                if manifest.version > floor {
                    raise_floor(fw, FLOOR_NAME, manifest.version)?;
                }
                serial::write(b"BOOT:SIGNED:OK\n");
                return Ok((length, image_name(&manifest.image_sha256, false)));
            }
            Err(reject) => {
                report(slot, reject, &mut printed);
                slots[usize::from(slot)] = Err(reject);
            }
        }
    }
}

/// B03 P1 and P2 (ADR-B03-PRODUCT-TPM-20261217 item 7): classify the TPM, decide
/// with `trial::product_step` and run only what it plans, in the planned order.
///
/// - The recovery slots are read only when the plan needs them: no release slot
///   may run, a floor raise, a trial, or a Retire that a power cut left open.
/// - A plan that is held for want of a recovery image gets one Install from the
///   recovery inbox and is then made again.
/// - Each write of a TPM index is checked with a read in a new proven session. A
///   failed or different one makes the TPM a `Fault` for the rest of this boot
///   (REL-05 sections 7.2 and 7.3).
/// - PCR 13 is extended last; a failed extend halts (`BOOT:FAIL:TPM_EXTEND`).
#[cfg(feature = "product-boot-test")]
fn product(
    fw: &Firmware,
    device: efi::Handle,
    scratch: u64,
    file_address: u64,
    session: Option<&Session>,
) -> Result<Loaded> {
    use core::fmt::Write;
    use update_core::test_policy::verify_recovery;
    use update_core::recovery_request::requested;
    use update_core::trial::{
        product_step, restore_target, select_recovery, Handover, Identity, Marker, Mode, Observation, Outcome, Phase, Tpm,
        Write as Step,
    };
    use update_core::trial_tpm::{
        EVENT_CLOSED, EVENT_OPEN, EVENT_RECOVERY, PCR_ZERO, P_CLOSED, P_OPEN, P_RECOVERY, untouched,
    };
    struct Serial;
    impl Write for Serial {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            serial::write(text.as_bytes());
            Ok(())
        }
    }

    serial::init();
    let Some(mut store) = locate(fw, device, scratch)? else {
        fail(b"NO_STORE");
    };
    let (disk, storage) = super::disk::find(fw, store.handle, device, scratch).unwrap_or_else(|reason| fail(reason));
    // Never an installation medium, also not to retire a recovery image on it.
    store.writable = matches!(disk, BootDisk::Unavailable | BootDisk::Captured { .. });
    if cfg!(feature = "product-cut-test") {
        plan_cut(fw, device, file_address)?;
    }
    // By its type alone, so a medium with a wrong layout starts nothing.
    if super::disk::is_medium(fw, store.handle) {
        return installer::start(fw, &store, device, disk, storage, scratch, file_address);
    }
    #[cfg(feature = "framebuffer")]
    let framebuffer = super::graphics::prepare(fw)?;
    let header = header(&store, scratch);
    // `SlotView` means manifest and image verified, so verify both images.
    let mut manifests = [None; 2];
    let mut printed = [false; 2];
    // What each slot held before any was skipped, for the second copy.
    let mut found = [Err(Reject::Read); 2];
    for slot in 0..2u8 {
        let result = verified(&store, slot, false, scratch, file_address);
        found[usize::from(slot)] = result.map(|m| update_core::trial::SlotView::of(&m));
        match result {
            Ok(m) => manifests[usize::from(slot)] = Some(m),
            Err(reject) => report(slot, reject, &mut printed),
        }
    }
    // Only the registration of an installation; a test build also takes a signed
    // `ENROLL` when there is none.
    let releases = manifests.map(|m| m.map(|m| m.version));
    let enrollment = match first_start::registered(fw, &store, releases, scratch, file_address)? {
        Some(record) => Some(Ok(record)),
        #[cfg(feature = "enroll-file-test")]
        None => enrollment(fw, device, file_address)?,
        #[cfg(not(feature = "enroll-file-test"))]
        None => None::<core::result::Result<_, Reject>>,
    };
    #[cfg(feature = "trial-installation")]
    let only = match &enrollment {
        Some(Ok(record)) => record.min_floor,
        // `finished` ran before this, so a trial always has its registration here.
        _ => fail(b"TRIAL_REGISTRATION"),
    };
    #[cfg(feature = "trial-installation")]
    for manifest in &mut manifests {
        trial_installation::only_release(manifest, only);
    }
    let mut uefi_floor = floor(fw, FLOOR_NAME)?;
    let (mut tpm, tcg2) = super::tpm_probe::classify(fw, enrollment.as_ref());
    // A release that failed soon after every automatic restart: prefer the other
    // release or recovery, and come back to it when neither can start.
    let mut exhausted = [None; 2];
    for slot in 0..2 {
        let id = manifests[slot]
            .as_ref()
            .map(|m| image_name(&m.image_sha256, false));
        if id.is_some_and(|id| session.is_some_and(|s| s.exhausted(id))) {
            exhausted[slot] = manifests[slot].take();
            serial::write(b"BOOT:SLOT:");
            serial::write(slot_name(slot as u8));
            serial::write(b":SKIPPED:RESTART_LIMIT\n");
        }
    }
    let mut recovery: Option<[Option<Manifest>; 2]> = None;
    let mut recovery_printed = [false; 2];
    let mut confirmed = false;
    let mut install_open = true;
    let mut copy_open = true;
    let mut restore_open = true;
    // Asked for a recovery start; `asked` is that request after the disk lost it.
    let mut request = recovery_request(&store, scratch);
    let mut asked = None;
    let known = [0, 1].map(|slot| {
        manifest(&store, recovery_manifest_sector(slot), scratch, verify_recovery).ok()
    });
    // A verified recovery manifest below the floor: a Retire is unfinished.
    let mut retire_open = known.iter().flatten().any(|m| m.version < uefi_floor);
    // No recovery manifest that counts: an ordinary start also looks at the slots.
    let missing = select_recovery(&views(&known), Some(uefi_floor), MIN_RECOVERY_VERSION).is_none();
    let mut recovery_found = [Err(Reject::Format); 2];
    // What a new proven session reads: PCR 13 and the anchors.
    let proven = |pcr: [u8; 32], anchor: Option<Tpm>| match (tcg2, &enrollment) {
        (Some(p), Some(Ok(record))) => super::tpm_probe::prove(fw, p, &record.ek_name, false)
            .is_ok_and(|(d, a)| d == pcr && anchor.is_none_or(|expected| Tpm::Ready(a) == expected)),
        _ => false,
    };
    loop {
        // Also after an installation from the inbox.
        #[cfg(feature = "trial-installation")]
        for slot in recovery.iter_mut().flatten() {
            trial_installation::only_release(slot, only);
        }
        let observation = Observation {
            tpm,
            uefi_floor,
            slots: views(&manifests),
            hint: header.active,
        };
        let mut plan = product_step(
            &observation,
            HEALTH_LIST_DESKTOP,
            enrollment.is_some(),
            &views(&recovery.unwrap_or_default()),
            MIN_RECOVERY_VERSION,
            confirmed,
        );
        let recovery_views = views(&recovery.unwrap_or_default());
        let wanted = |plan: &_, block: &_| {
            requested(block, header.generation, &observation, plan, &recovery_views, MIN_RECOVERY_VERSION)
        };
        if let Some(start) = asked.as_ref().and_then(|block| wanted(&plan, block)) {
            plan = start;
        }
        let held = plan.markers.iter().find_map(|marker| match *marker {
            Marker::RecoveryNotInstalled(version) => Some(version),
            _ => None,
        });
        let waits = plan.markers.iter().any(|m| matches!(m, Marker::RecoveryUnconfirmed(_)));
        let raises = plan.writes.iter().any(|w| matches!(w, Step::UefiFloor(_)));
        let halts = matches!(plan.outcome, Outcome::Halt(_));
        let restores = |slots: &_| restore_target(&observation, &plan, slots, MIN_RECOVERY_VERSION);
        let missing = missing && restores(&recovery_found).is_some();
        if recovery.is_none() && (halts || raises || waits || retire_open || request.is_some() || missing) {
            // An earlier start may have left a copy only in the write cache of the disk
            // (issue #2270). So the flush comes first, and only what is read after it
            // lets the floor rise or a trial start. After a refusal a release at the
            // floor or an installed recovery image starts; nothing is installed.
            confirmed = store.flush();
            let mut slots = [None; 2];
            for slot in 0..2u8 {
                let result = verified(&store, slot, true, scratch, file_address);
                recovery_found[usize::from(slot)] = result.map(|m| update_core::trial::SlotView::of(&m));
                match result {
                    Ok(m) => slots[usize::from(slot)] = Some(m),
                    Err(reject) => report_recovery(slot, reject, &mut recovery_printed),
                }
            }
            recovery = Some(slots);
            continue;
        }
        // Before a release that kept failing gets another turn and before a request is
        // answered, so both can use the image that comes back.
        if let (true, Some(target), Some(slots)) = (restore_open, restores(&recovery_found), recovery.as_mut()) {
            restore_open = false;
            let restored = match target {
                Ok(slot) if confirmed => {
                    let mut started = false;
                    let restored = restore(&store, slots, slot, uefi_floor, scratch, file_address, &mut started);
                    // A slot that cannot keep an image must not keep the other one from its turn.
                    if restored.is_err() && started {
                        recovery_found[usize::from(slot)] = Err(Reject::Read);
                        restore_open = recovery_found != [Err(Reject::Read); 2];
                    }
                    restored.map(|()| slot)
                }
                Ok(_) => Err(b"WRITE" as &[u8]),
                Err(reject) => Err(reject_name(reject)),
            };
            serial::write(b"BOOT:RECOVERY:");
            match restored {
                Ok(slot) => {
                    serial::decimal(slot.into());
                    serial::write(b":RESTORED\n");
                }
                Err(reason) => {
                    serial::write(b"NOT_RESTORED:");
                    serial::write(reason);
                    serial::write(b"\n");
                }
            }
            continue;
        }
        if halts && exhausted.iter().any(Option::is_some) {
            for (slot, exhausted) in manifests.iter_mut().zip(&mut exhausted) {
                *slot = slot.take().or(exhausted.take());
            }
            continue;
        }
        if let (true, Some(version), Some(slots)) = (install_open, held, recovery.as_mut()) {
            install_open = false;
            match install(&store, slots, uefi_floor, version, scratch, file_address) {
                Ok(slot) => {
                    serial::write(b"BOOT:RECOVERY:");
                    serial::decimal(slot.into());
                    serial::write(b":INSTALLED\n");
                }
                Err(reason) => {
                    serial::write(b"BOOT:RECOVERY:INBOX:REJECTED:");
                    serial::write(reason);
                    serial::write(b"\n");
                }
            }
            continue;
        }
        // Not before a recovery start that was asked for: that one changes no release.
        let ordinary = request.as_ref().is_none_or(|block| wanted(&plan, block).is_none());
        if let (true, true, Some(slot)) = (
            ordinary,
            core::mem::take(&mut copy_open),
            update_core::trial::copy_target(&observation, &plan, &found),
        ) {
            let copied = second_copy(&store, slot, scratch, file_address);
            // The slot that was chosen is untouched and starts, whatever the result.
            manifests[usize::from(slot)] = None;
            serial::write(b"BOOT:SLOT:");
            serial::write(slot_name(slot));
            match copied {
                Ok(()) => serial::write(b":COPIED\n"),
                Err(reason) => {
                    serial::write(b":COPY_FAILED:");
                    serial::write(reason);
                    serial::write(b"\n");
                }
            }
            continue;
        }
        // Everything that the start needs is known, so the request goes before the
        // handover: it counts once, or never.
        if let Some(block) = request.take() {
            let start = wanted(&plan, &block).is_some();
            if !erase_request(&store, scratch) {
                serial::write(b"BOOT:RECOVERY:REQUEST:ERASE_FAILED\n");
            } else if start {
                asked = Some(block);
            } else {
                serial::write(b"BOOT:RECOVERY:REQUEST:IGNORED\n");
            }
            continue;
        }
        let mut length = 0;
        let mut trial = None;
        let mut reason = None;
        let mut id = 0;
        if let Outcome::Handover(Handover {
            slot, mode, ..
        }) = plan.outcome
        {
            if let Mode::Trial(binding) = mode {
                trial = Some(TrialHandoff {
                    slot: binding.slot,
                    attempt: binding.attempt,
                    health_list: binding.health_list,
                    generation: binding.generation,
                    version: binding.version,
                    digest: binding.digest,
                });
            }
            let from_recovery = mode == Mode::Recovery;
            let (slots, sector) = if from_recovery {
                (recovery.get_or_insert([None; 2]), recovery_image_sector(slot))
            } else {
                (&mut manifests, image_sector(slot))
            };
            let Some(m) = slots[usize::from(slot)] else {
                fail(b"PRODUCT_SLOT");
            };
            // The file buffer holds the last slot verified: read and verify again.
            match image(&store, sector, &m, file_address) {
                Ok(len) => (length, id) = (len, image_name(&m.image_sha256, from_recovery)),
                Err(reject) => {
                    slots[usize::from(slot)] = None;
                    if from_recovery {
                        recovery_found[usize::from(slot)] = Err(reject);
                        report_recovery(slot, reject, &mut recovery_printed);
                    } else {
                        found[usize::from(slot)] = Err(reject);
                        report(slot, reject, &mut printed);
                    }
                    continue;
                }
            }
            reason = from_recovery.then(|| {
                if found.iter().all(|slot| slot.is_err()) {
                    Reason::Damaged
                } else if asked.is_some() {
                    Reason::Requested
                } else {
                    Reason::Other
                }
            });
            if core::mem::take(&mut retire_open) {
                retire(&store, recovery.get_or_insert([None; 2]), uefi_floor, scratch);
            }
        }
        // These phases offer the sign-in, also when the TPM did not prove itself. A TPM that is
        // only locked out starts: the page shows the wait. A recovery start guesses nothing.
        if let (Outcome::Handover(Handover { extend: Some(Phase::Open | Phase::Closed), .. }), Some(_)) =
            (plan.outcome, tcg2)
        {
            match super::tpm_probe::Tpm::present(fw).and_then(|tpm| tpm.map(|tpm| tpm.limits()).transpose()) {
                Ok(Some((_, limits))) if limits.hold() => {}
                Ok(Some(_)) => fail(b"TPM_LIMITS"),
                _ => fail(b"TPM_LIMITS_UNREAD"),
            }
        }
        let mut expected = tpm;
        let mut written = true;
        let steps = plan.writes;
        for step in steps.iter().copied() {
            if let Step::UefiFloor(version) = step {
                // F1, the commit point, or the heal of a floor below `FLOOR`.
                if raise_floor(fw, FLOOR_NAME, version).is_err() || floor(fw, FLOOR_NAME)? != version
                {
                    plan.uefi_write_failed();
                    break;
                }
                uefi_floor = version;
                cut();
                retire(&store, recovery.get_or_insert([None; 2]), uefi_floor, scratch);
                continue;
            }
            written = !tpm_write_fault(b'F')
                && (tpm_write_fault(b'L')
                    || tcg2.is_some_and(|p| super::tpm_probe::write_index(fw, p, step).is_ok()));
            if !written {
                break;
            }
            cut();
            if let Tpm::Ready(anchor) = &mut expected {
                anchor.apply(step);
            }
        }
        if !written || (expected != tpm && !proven(PCR_ZERO, Some(expected))) {
            tpm = Tpm::Fault;
            continue;
        }
        if let Outcome::Handover(Handover {
            extend: Some(phase), ..
        }) = plan.outcome
        {
            let (event, pcr) = match phase {
                Phase::Open => (EVENT_OPEN, P_OPEN),
                Phase::Closed => (EVENT_CLOSED, P_CLOSED),
                Phase::Recovery => (EVENT_RECOVERY, P_RECOVERY),
            };
            let verified = matches!(tpm, Tpm::Ready(a) if a.identity == Identity::Verified);
            // The extend is outside the proven session, so only an authenticated
            // read shows that it arrived. A recovery start also reads it back from a
            // TPM that did not prove itself, unless PCR 13 was not zero before.
            let clean = untouched(match phase {
                Phase::Recovery => super::tpm_probe::Tpm::present(fw).and_then(|tpm| {
                    tpm.map(|tpm| tpm.phase().map(|pcr13| (tpm, pcr13)))
                        .transpose()
                }),
                _ => Ok(None),
            });
            let extended = !cfg!(feature = "product-tpm-fault-test")
                && match clean {
                    Err(_) => false,
                    Ok(Some(tpm)) => tpm.enter(event, pcr).is_ok(),
                    Ok(None) => tcg2.is_some_and(|p| super::tpm_probe::extend(p, event).is_ok()),
                }
                && (!verified || proven(pcr, None));
            if !extended {
                plan.extend_failed();
            }
        }
        if let Outcome::Halt(halt) = plan.outcome {
            super::screen::stopped(halt.reason().as_bytes());
        }
        for marker in plan.markers.iter() {
            let _ = writeln!(Serial, "{marker}");
        }
        if let Outcome::Halt(_) = plan.outcome {
            serial::exit(0x11);
        }
        serial::write(b"BOOT:SIGNED:OK\n");
        return Ok(Loaded {
            length,
            trial,
            recovery: reason,
            image: id,
            disk: Some(disk),
            #[cfg(not(feature = "smp-handoff"))]
            endorsement: match &enrollment {
                Some(Ok(record)) => Endorsement::new(&record.ek_name).unwrap_or(Endorsement::NONE),
                _ => Endorsement::NONE,
            },
            install: None,
            medium: None,
            #[cfg(feature = "framebuffer")]
            framebuffer,
        });
    }
}

/// Lowest recovery image this TEST loader accepts, whatever the UEFI floor says
/// (REL-05 step S9). 2, so the native cases can show both sides of it.
#[cfg(feature = "product-boot-test")]
const MIN_RECOVERY_VERSION: u64 = 2;

#[cfg(feature = "product-boot-test")]
fn views(slots: &[Option<Manifest>; 2]) -> [Option<update_core::trial::SlotView>; 2] {
    slots.map(|m| m.as_ref().map(update_core::trial::SlotView::of))
}

/// A pending first registration cannot complete without a recovery image at its
/// floor. A cut leaves PENDING intact, so the verified copy is reused on retry.
/// An earlier start may have ended between the write and its flush, with the copy
/// only in the write cache of the disk. So the flush comes first, and a copy counts
/// only as it reads after that. A refused flush leaves PENDING.
#[cfg(feature = "product-boot-test")]
fn first_recovery(
    store: &Store,
    minimum: u64,
    scratch: u64,
    file_address: u64,
) -> core::result::Result<(), &'static [u8]> {
    if !store.flush() {
        return Err(b"WRITE");
    }
    let minimum = minimum.max(MIN_RECOVERY_VERSION);
    let mut slots = [None; 2];
    for slot in 0..2u8 {
        match verified(store, slot, true, scratch, file_address) {
            Ok(manifest) => slots[usize::from(slot)] = Some(manifest),
            Err(Reject::Read) => return Err(b"READ"),
            Err(_) => {}
        }
    }
    if update_core::trial::select_recovery(&views(&slots), Some(minimum), MIN_RECOVERY_VERSION)
        .is_none()
    {
        let slot = install(store, &mut slots, minimum, minimum, scratch, file_address)?;
        serial::write(b"BOOT:RECOVERY:");
        serial::decimal(slot.into());
        serial::write(b":INSTALLED\n");
    }
    Ok(())
}

/// Install (ADR-B03-PRODUCT-TPM-20261217 item 2): copy the signed recovery image
/// of at least `version` from the inbox to the slot that is not selected, image
/// before manifest, and accept it only as it reads back.
#[cfg(feature = "product-boot-test")]
fn install(
    store: &Store,
    slots: &mut [Option<Manifest>; 2],
    uefi_floor: u64,
    version: u64,
    scratch: u64,
    file_address: u64,
) -> core::result::Result<u8, &'static [u8]> {
    use update_core::{test_policy::verify_recovery, trial::install_target};
    let m = manifest(store, RECOVERY_INBOX_MANIFEST, scratch, verify_recovery)
        .map_err(reject_name)?;
    let floor = (uefi_floor != 0).then_some(uefi_floor);
    let slot = install_target(&views(slots), floor, MIN_RECOVERY_VERSION, m.version)
        .filter(|_| m.version >= version)
        .ok_or(b"DOWNGRADE" as &[u8])?;
    image(store, RECOVERY_INBOX_IMAGE, &m, file_address).map_err(reject_name)?;
    put_recovery(store, slots, slot, &m, scratch, file_address)?;
    Ok(slot)
}

/// Write the image in the file buffer and the manifest in the scratch page, which both
/// verified, to a recovery slot. The copy counts only as it reads back.
#[cfg(feature = "product-boot-test")]
fn put_recovery(
    store: &Store,
    slots: &mut [Option<Manifest>; 2],
    slot: u8,
    m: &Manifest,
    scratch: u64,
    file_address: u64,
) -> core::result::Result<(), &'static [u8]> {
    slots[usize::from(slot)] = None;
    let sectors = image_sectors(m.image_length);
    if !store.write(recovery_image_sector(slot), sectors, file_address) {
        return Err(b"WRITE");
    }
    cut();
    if !store.write(recovery_manifest_sector(slot), MANIFEST_SECTORS, scratch) {
        return Err(b"WRITE");
    }
    cut();
    read_back(store, slot, true, m, scratch, file_address)?;
    slots[usize::from(slot)] = Some(*m);
    Ok(())
}

/// Whether a slot that was just written holds this manifest and its image.
#[cfg(feature = "product-boot-test")]
fn read_back(
    store: &Store,
    slot: u8,
    recovery: bool,
    m: &Manifest,
    scratch: u64,
    file_address: u64,
) -> core::result::Result<(), &'static [u8]> {
    // A read that transfers nothing must not look like the copy.
    // SAFETY: Our own scratch page and file buffer, which held this manifest and an image of
    // this many bytes; no view of either exists.
    unsafe {
        core::ptr::write_bytes(scratch as *mut u8, 0xFF, MANIFEST_SECTORS as usize * SECTOR);
        core::ptr::write_bytes(file_address as *mut u8, 0xFF, image_sectors(m.image_length) as usize * SECTOR);
    }
    let copy = verified(store, slot, recovery, scratch, file_address).map_err(reject_name)?;
    (copy == *m).then_some(()).ok_or(b"DIGEST")
}

/// Give a slot without a usable recovery image the signed copy from the inbox
/// (ADR-B03-RECOVERY-SLOTS-20261222, item 10). The old manifest goes first: above an
/// image that was written in part it would look whole to an ordinary start. `started`: the
/// inbox is good and the slot was touched, so a failure is one of the slot.
#[cfg(feature = "product-boot-test")]
fn restore(
    store: &Store,
    slots: &mut [Option<Manifest>; 2],
    slot: u8,
    uefi_floor: u64,
    scratch: u64,
    file_address: u64,
    started: &mut bool,
) -> core::result::Result<(), &'static [u8]> {
    use update_core::{test_policy::verify_recovery, trial::select_recovery};
    let inbox = || manifest(store, RECOVERY_INBOX_MANIFEST, scratch, verify_recovery);
    let m = inbox().map_err(|reject| {
        // SAFETY: Our own scratch memory, just filled by the read that `Format` follows.
        let bytes = unsafe {
            core::slice::from_raw_parts(scratch as *const u8, MANIFEST_SECTORS as usize * SECTOR)
        };
        match reject {
            Reject::Format if bytes.iter().all(|byte| *byte == 0) => b"EMPTY" as &[u8],
            reject => reject_name(reject),
        }
    })?;
    if select_recovery(&views(&[Some(m), None]), Some(uefi_floor), MIN_RECOVERY_VERSION).is_none() {
        return Err(b"DOWNGRADE");
    }
    image(store, RECOVERY_INBOX_IMAGE, &m, file_address).map_err(reject_name)?;
    *started = true;
    if !erase(store, recovery_manifest_sector(slot), MANIFEST_SECTORS, scratch) {
        return Err(b"WRITE");
    }
    cut();
    // The erasure used the scratch page.
    if inbox().map_err(reject_name)? != m {
        return Err(b"DIGEST");
    }
    put_recovery(store, slots, slot, &m, scratch, file_address).inspect_err(|_| {
        // For the same reason: the next ordinary start has to look again.
        if !erase(store, recovery_manifest_sector(slot), MANIFEST_SECTORS, scratch) {
            serial::write(b"BOOT:RECOVERY:");
            serial::decimal(slot.into());
            serial::write(b":ERASE_FAILED\n");
        }
    })
}

/// Give the release of the other slot a second copy in `target` (issue #1845). The
/// source is only read. Its old manifest goes first, so a power cut leaves a slot
/// without a release and never the manifest of one with the image of another.
#[cfg(feature = "product-boot-test")]
fn second_copy(
    store: &Store,
    target: u8,
    scratch: u64,
    file_address: u64,
) -> core::result::Result<(), &'static [u8]> {
    let write = |lba, count, buffer| {
        let written = store.write(lba, count, buffer);
        cut();
        written.then_some(()).ok_or(b"WRITE" as &[u8])
    };
    let source = target ^ 1;
    let sector = manifest_sector(target);
    // SAFETY: Our own scratch pages; the view ends before the next read into it.
    unsafe { core::ptr::write_bytes(scratch as *mut u8, 0, MANIFEST_SECTORS as usize * SECTOR) };
    write(sector, MANIFEST_SECTORS, scratch)?;
    // This leaves the image in the file buffer and the manifest in the scratch page.
    let m = verified(store, source, false, scratch, file_address).map_err(reject_name)?;
    write(image_sector(target), image_sectors(m.image_length), file_address)?;
    write(sector, MANIFEST_SECTORS, scratch)?;
    read_back(store, target, false, &m, scratch, file_address)
}

/// Retire (the same item): erase the verified manifest of a recovery image below
/// the committed floor, once the other slot qualifies. A failure is reported and
/// the next boot tries again: the slot is below the floor and never selected.
#[cfg(feature = "product-boot-test")]
fn retire(store: &Store, slots: &mut [Option<Manifest>; 2], uefi_floor: u64, scratch: u64) {
    let floor = (uefi_floor != 0).then_some(uefi_floor);
    // A damaged image is no entry in `slots`; its verified manifest is enough to erase it.
    let known = core::array::from_fn(|i| {
        slots[i].or_else(|| {
            let verify = update_core::test_policy::verify_recovery;
            manifest(store, recovery_manifest_sector(i as u8), scratch, verify)
                .ok()
                .filter(|m| m.version < uefi_floor)
        })
    });
    let Some(slot) = update_core::trial::retire_target(&views(&known), floor) else {
        return;
    };
    let sector = recovery_manifest_sector(slot);
    let erased = erase(store, sector, MANIFEST_SECTORS, scratch);
    serial::write(b"BOOT:RECOVERY:");
    serial::decimal(slot.into());
    if erased {
        slots[usize::from(slot)] = None;
        serial::write(b":RETIRED\n");
        cut();
    } else {
        serial::write(b":RETIRE_FAILED\n");
    }
}

/// The block of a request for a recovery start (issue #1832), unless it is empty. One
/// that cannot be read asks nothing, and is erased like every other.
#[cfg(feature = "product-boot-test")]
fn recovery_request(store: &Store, scratch: u64) -> Option<[u8; SECTOR]> {
    if store.read(RECOVERY_REQUEST, 1, scratch).is_err() {
        return Some([0; SECTOR]);
    }
    // SAFETY: One sector of our own scratch page, just read; copied before any other use.
    let block = unsafe { *(scratch as *const [u8; SECTOR]) };
    block.iter().any(|byte| *byte != 0).then_some(block)
}

/// Whether the disk confirmed that the request is gone, and reads back that it is.
#[cfg(feature = "product-boot-test")]
fn erase_request(store: &Store, scratch: u64) -> bool {
    let erased = erase(store, RECOVERY_REQUEST, REQUEST_SECTORS, scratch);
    if erased {
        cut();
    }
    erased
}

/// Writes zeros over a part of the store, at most the scratch pages long, and reads them back.
#[cfg(feature = "product-boot-test")]
fn erase(store: &Store, sector: u32, sectors: u32, scratch: u64) -> bool {
    let len = sectors as usize * SECTOR;
    if len > SCRATCH_PAGES * 4096 {
        return false;
    }
    let page = scratch as *mut u8;
    // SAFETY: At most our own scratch pages, and no view of them exists.
    unsafe { page.write_bytes(0, len) };
    if !store.write(sector, sectors, scratch) {
        return false;
    }
    // A read that transfers nothing must not look like zeros on the disk.
    // SAFETY: As above.
    unsafe { page.write_bytes(0xFF, len) };
    if store.read(sector, sectors, scratch).is_err() {
        return false;
    }
    // SAFETY: As above; the read is over, and this view ends before the next one.
    let bytes = unsafe { core::slice::from_raw_parts(page, len) };
    bytes.iter().all(|byte| *byte == 0)
}

/// TEST fault injection (`product-cut-test`): persistent writes left before the
/// fault, and its kind: `P` power cut, `F` a refused TPM write, `L` a TPM write
/// that is lost although it reports success.
#[cfg(feature = "product-boot-test")]
static CUT: AtomicI32 = AtomicI32::new(0);
#[cfg(feature = "product-boot-test")]
static CUT_KIND: AtomicU8 = AtomicU8::new(0);

/// `\CUT` on the ESP: one character, the count above `0`, and the kind.
#[cfg(feature = "product-boot-test")]
fn plan_cut(fw: &Firmware, device: efi::Handle, buffer: u64) -> Result<()> {
    if let EspFile::Read(2..) = esp_file(fw, device, utf16(b"\\CUT\0"), buffer)? {
        // SAFETY: `esp_file` wrote at least two bytes into the dedicated file buffer.
        let [digit, kind] = unsafe { *(buffer as *const [u8; 2]) };
        CUT.store(i32::from(digit) - 48, Ordering::Relaxed);
        CUT_KIND.store(kind, Ordering::Relaxed);
    }
    Ok(())
}

/// Called after every persistent write.
#[cfg(feature = "product-boot-test")]
fn cut() {
    if cfg!(feature = "product-cut-test")
        && CUT.fetch_sub(1, Ordering::Relaxed) == 1
        && CUT_KIND.load(Ordering::Relaxed) == b'P'
    {
        serial::write(b"BOOT:CUT\n");
        serial::exit(0x12);
    }
}

#[cfg(feature = "product-boot-test")]
fn tpm_write_fault(kind: u8) -> bool {
    cfg!(feature = "product-cut-test")
        && CUT_KIND.load(Ordering::Relaxed) == kind
        && CUT.load(Ordering::Relaxed) <= 0
}

/// The signed `ENROLL` record in the ESP root. `None` when it cannot be opened:
/// a deleted record looks like a device that was never enrolled (REL-05 §10.5).
#[cfg(feature = "enroll-file-test")]
fn enrollment(
    fw: &Firmware,
    device: efi::Handle,
    buffer: u64,
) -> Result<Option<core::result::Result<update_core::enroll::Enrollment, Reject>>> {
    let record = match esp_file(fw, device, utf16(b"\\ENROLL\0"), buffer)? {
        EspFile::Missing => return Ok(None),
        EspFile::Unreadable => Err(Reject::Read),
        EspFile::Read(length) => {
            // SAFETY: `esp_file` wrote `length` bytes into the caller's dedicated
            // file buffer, which nothing else uses before the slots are read.
            let bytes = unsafe { core::slice::from_raw_parts(buffer as *const u8, length) };
            update_core::test_policy::verify_enrollment(bytes)
        }
    };
    if let Err(reject) = record {
        serial::write(b"BOOT:ENROLL:REJECTED:");
        serial::write(reject_name(reject));
        serial::write(b"\n");
    }
    Ok(Some(record))
}

/// One slot whose manifest, signed role, signer and image all verify.
#[cfg(feature = "product-boot-test")]
fn verified(store: &Store, slot: u8, recovery: bool, scratch: u64, file_address: u64) -> SlotResult {
    use update_core::test_policy::{verify_manifest, verify_recovery};
    let (m, sector) = if recovery {
        let sector = recovery_manifest_sector(slot);
        (manifest(store, sector, scratch, verify_recovery)?, recovery_image_sector(slot))
    } else {
        let sector = manifest_sector(slot);
        (manifest(store, sector, scratch, verify_manifest)?, image_sector(slot))
    };
    image(store, sector, &m, file_address).map(|_| m)
}

#[cfg(feature = "product-boot-test")]
fn report_recovery(slot: u8, reject: Reject, printed: &mut [bool; 2]) {
    if !core::mem::replace(&mut printed[usize::from(slot)], true) {
        serial::write(b"BOOT:RECOVERY:");
        serial::decimal(slot.into());
        serial::write(b":REJECTED:");
        serial::write(reject_name(reject));
        serial::write(b"\n");
    }
}

/// Map a policy-envelope refusal to its marker word.
#[cfg(feature = "policy-ingress-test")]
fn policy_reject_name(reject: update_core::policy_envelope::PolicyReject) -> &'static [u8] {
    use update_core::policy_envelope::PolicyReject;
    match reject {
        PolicyReject::Format => b"FORMAT",
        PolicyReject::Target => b"TARGET",
        PolicyReject::Root => b"ROOT",
        PolicyReject::Role => b"ROLE",
        PolicyReject::SignerTable => b"SIGNER_TABLE",
        PolicyReject::Successor => b"SUCCESSOR",
        PolicyReject::Revocation => b"REVOCATION",
        PolicyReject::Binding => b"BINDING",
        PolicyReject::Core(reject) => reject_name(reject),
    }
}

#[cfg(any(feature = "policy-ingress-test", feature = "product-boot-test"))]
enum EspFile {
    Missing,
    Unreadable,
    Read(usize),
}

/// Read one ESP root file into the dedicated MAX_FILE_SIZE file buffer.
#[cfg(any(feature = "policy-ingress-test", feature = "product-boot-test"))]
fn esp_file<const N: usize>(
    fw: &Firmware,
    device: efi::Handle,
    path: [u16; N],
    buffer: u64,
) -> Result<EspFile> {
    let (root, file) = match fw.open_file(device, path) {
        Ok(opened) => opened,
        Err(error) if error == super::FILE_ABSENT => return Ok(EspFile::Missing),
        Err(_) => return Ok(EspFile::Unreadable),
    };
    let length = fw.read_kernel(file, buffer);
    fw.close(file)?;
    fw.close(root)?;
    Ok(length.map_or(EspFile::Unreadable, EspFile::Read))
}

/// The stored policy anchor: `None` only when the variable does not exist.
/// Any other unreadable, wrong-size or non-canonical value stops the boot.
#[cfg(feature = "policy-ingress-test")]
fn read_anchor(fw: &Firmware) -> Result<Option<update_core::policy_anchor::PolicyAnchor>> {
    use update_core::policy_anchor::{PolicyAnchor, ANCHOR_LEN};
    let mut name = POLICY_ANCHOR_NAME;
    let mut guid = FLOOR_GUID;
    let mut attributes = 0u32;
    let mut size = ANCHOR_LEN;
    let mut value = [0u8; ANCHOR_LEN];
    // SAFETY: Live runtime services before EBS; all outputs are valid locals
    // and `size` is the capacity of `value`.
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
        return Ok(None);
    }
    if status != efi::Status::SUCCESS || size != ANCHOR_LEN {
        fail(b"POLICY_ANCHOR");
    }
    if attributes != FLOOR_ATTRIBUTES {
        fail(b"POLICY_ANCHOR_ATTRIBUTES");
    }
    match PolicyAnchor::decode(&value) {
        Ok(anchor) => Ok(Some(anchor)),
        Err(_) => fail(b"POLICY_ANCHOR"),
    }
}

/// One B04 TEST policy accepted for this boot: the authenticated envelope
/// (borrowed from the caller's frame), its signer table, the committed anchor
/// and the per-slot image bindings.
#[cfg(feature = "policy-ingress-test")]
struct Ingress<'a> {
    policy: update_core::policy_envelope::VerifiedPolicy<'a>,
    table: [update_core::policy::Signer; update_core::policy::MAX_SIGNERS],
    count: usize,
    anchor: update_core::policy_anchor::PolicyAnchor,
    bindings: [Option<[u8; update_core::policy_envelope::BINDING_ENVELOPE_LEN]>; 2],
}

#[cfg(feature = "policy-ingress-test")]
impl Ingress<'_> {
    /// Image floor of the committed anchor (it covers the policy minimum).
    fn image_floor(&self) -> u64 {
        self.anchor.image_floor()
    }
}

/// B04 TEST ingress: read `\policy.bin` into the file buffer, copy it into
/// `envelope`, authenticate it with the pinned synthetic TEST root and decide
/// it against the stored policy anchor (`BaryonOsPolicyAnchor`, the canonical
/// 120-byte `PolicyAnchor` encoding):
/// - no anchor: only the pinned bootstrap policy (`BOOTSTRAP_POLICY_DIGEST`);
/// - older version: `POLICY_ROLLBACK`;
/// - same version: the exact anchored body digest, else `POLICY_EQUIVOCATION`;
/// - newer version: `\policy-prev.bin` must be the anchored policy (version
///   and digest) and `validate_successor(prev, policy)` must pass, else
///   `POLICY_LINEAGE`.
///
/// A verified bootstrap or newer policy is authoritative on sight: its anchor
/// is committed here, before any slot is tried, so a revocation that refuses
/// every slot cannot be undone by replaying the older envelope. That commit is
/// this function's only write. Also reads the per-slot bindings `\bind-a.bin`
/// and `\bind-b.bin`.
#[cfg(feature = "policy-ingress-test")]
fn ingress<'a>(
    fw: &Firmware,
    device: efi::Handle,
    buffer: u64,
    envelope: &'a mut [u8; update_core::policy_envelope::MAX_POLICY_ENVELOPE_LEN],
) -> Result<Ingress<'a>> {
    use update_core::policy_envelope::{verify_policy, PolicyReject, BINDING_ENVELOPE_LEN};
    use update_core::test_policy::{BOOTSTRAP_POLICY_DIGEST, POLICY_ROOT};
    let length = match esp_file(fw, device, POLICY_PATH, buffer)? {
        EspFile::Missing => fail(b"POLICY_MISSING"),
        EspFile::Unreadable => fail(b"POLICY_READ"),
        EspFile::Read(length) => length,
    };
    let rejected = |reject: PolicyReject| -> ! {
        serial::write(b"BOOT:POLICY:REJECTED:");
        serial::write(policy_reject_name(reject));
        serial::write(b"\n");
        fail(b"POLICY_INVALID");
    };
    if length > envelope.len() {
        rejected(PolicyReject::Format);
    }
    // SAFETY: The firmware wrote `length` <= MAX_POLICY_ENVELOPE_LEN bytes into
    // the dedicated file buffer; the view ends with this copy.
    envelope[..length]
        .copy_from_slice(unsafe { core::slice::from_raw_parts(buffer as *const u8, length) });
    let envelope: &'a [u8] = &envelope[..length];
    let policy = verify_policy(envelope, &POLICY_ROOT).unwrap_or_else(|reject| rejected(reject));
    let anchor = read_anchor(fw)?;
    serial::write(b"BOOT:POLICY:VERSION:");
    serial::decimal(policy.version());
    serial::write(b"\nBOOT:POLICY:FLOOR:");
    serial::decimal(anchor.map_or(0, |anchor| anchor.policy_version()));
    serial::write(b"\n");
    let anchor = match anchor {
        None if policy.digest() != BOOTSTRAP_POLICY_DIGEST => fail(b"POLICY_BOOTSTRAP"),
        None => commit_anchor(fw, None, &policy)?,
        Some(anchor) if policy.version() < anchor.policy_version() => fail(b"POLICY_ROLLBACK"),
        Some(anchor) if policy.version() == anchor.policy_version() => {
            if policy.digest() != anchor.policy_digest() {
                fail(b"POLICY_EQUIVOCATION");
            }
            anchor
        }
        Some(anchor) => {
            lineage(fw, device, buffer, &anchor, &policy)?;
            commit_anchor(fw, Some(anchor), &policy)?
        }
    };
    let mut bindings = [None; 2];
    for (slot, binding) in bindings.iter_mut().enumerate() {
        *binding = match esp_file(fw, device, BINDING_PATHS[slot], buffer)? {
            EspFile::Missing => None,
            // An all-zero envelope fails `verify_bound_image` with FORMAT.
            EspFile::Unreadable => Some([0; BINDING_ENVELOPE_LEN]),
            EspFile::Read(length) => {
                let mut bytes = [0; BINDING_ENVELOPE_LEN];
                if length == BINDING_ENVELOPE_LEN {
                    // SAFETY: The firmware wrote exactly `length` bytes into
                    // the dedicated file buffer; the view ends with this copy.
                    bytes.copy_from_slice(unsafe {
                        core::slice::from_raw_parts(buffer as *const u8, length)
                    });
                }
                Some(bytes)
            }
        };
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
        policy,
        table,
        count: policy.signer_count(),
        anchor,
        bindings,
    })
}

/// A newer policy must succeed the anchored one: `\policy-prev.bin` is the
/// exact anchored policy and `validate_successor` accepts the transition.
#[cfg(feature = "policy-ingress-test")]
fn lineage(
    fw: &Firmware,
    device: efi::Handle,
    buffer: u64,
    anchor: &update_core::policy_anchor::PolicyAnchor,
    policy: &update_core::policy_envelope::VerifiedPolicy<'_>,
) -> Result<()> {
    use update_core::policy_anchor::{validate_anchored_successor, LineageReject};
    use update_core::policy_envelope::verify_policy;
    let reason: Option<&[u8]> = match esp_file(fw, device, PREDECESSOR_PATH, buffer)? {
        EspFile::Missing => Some(b"MISSING"),
        EspFile::Unreadable => Some(b"READ"),
        EspFile::Read(length) => {
            // SAFETY: The firmware wrote `length` bytes into the dedicated file
            // buffer; this view ends with this function, before any other read.
            let bytes = unsafe { core::slice::from_raw_parts(buffer as *const u8, length) };
            match verify_policy(bytes, &update_core::test_policy::POLICY_ROOT) {
                Err(reject) => Some(policy_reject_name(reject)),
                Ok(previous) => match validate_anchored_successor(anchor, &previous, policy) {
                    Ok(()) => None,
                    Err(LineageReject::Anchor) => Some(b"ANCHOR"),
                    Err(LineageReject::Policy(reject)) => Some(policy_reject_name(reject)),
                },
            }
        }
    };
    if let Some(reason) = reason {
        serial::write(b"BOOT:POLICY:LINEAGE:");
        serial::write(reason);
        serial::write(b"\n");
        fail(b"POLICY_LINEAGE");
    }
    Ok(())
}

/// The chosen slot's image must be bound to the active policy digest by its
/// own release pair. `Err(None)` means no binding file, `Err(Some(reject))` a
/// refused binding.
#[cfg(feature = "policy-ingress-test")]
fn bound(
    ingress: &Ingress<'_>,
    store: &Store,
    chosen: &Manifest,
    slot: u8,
    scratch: u64,
    image: (u64, usize),
    floor: u64,
) -> core::result::Result<(), Option<update_core::policy_envelope::PolicyReject>> {
    let binding = ingress.bindings[usize::from(slot)].ok_or(None)?;
    store
        .read(manifest_sector(slot), MANIFEST_SECTORS, scratch)
        .map_err(|reject| Some(reject.into()))?;
    // SAFETY: These sectors were just written into our scratch pages; nothing else
    // reads them until this check returns.
    let manifest = unsafe {
        core::slice::from_raw_parts(scratch as *const u8, MANIFEST_SECTORS as usize * SECTOR)
    };
    let manifest = manifest_in(manifest).map_err(|reject| Some(reject.into()))?;
    // SAFETY: `image` is the verified image `image()` left in the dedicated
    // file buffer (address, length); no other view of it is live.
    let bytes = unsafe { core::slice::from_raw_parts(image.0 as *const u8, image.1) };
    ingress
        .policy
        .verify_bound_image(&binding, manifest, bytes, floor)
        .map_err(Some)
        // The re-read manifest must still be the one `choose` selected.
        .and_then(|bound| {
            (bound == *chosen)
                .then_some(())
                .ok_or(Some(update_core::policy_envelope::PolicyReject::Binding))
        })
}

/// Commit the anchor of an accepted bootstrap or successor policy: re-read
/// the anchor and check it with the `compare_and_swap` oracle against the one
/// this boot decided on, write the canonical encoding with NV + BS attributes
/// and read it back. The `SetVariable` write itself is neither an atomic CAS
/// nor rollback-resistant, and the variable is not authenticated. The anchor
/// image floor is `max(previous anchor floor, policy minimum)`. Any mismatch or
/// write failure stops the boot with `BOOT:FAIL:POLICY_ANCHOR_WRITE`.
#[cfg(feature = "policy-ingress-test")]
fn commit_anchor(
    fw: &Firmware,
    expected: Option<update_core::policy_anchor::PolicyAnchor>,
    policy: &update_core::policy_envelope::VerifiedPolicy<'_>,
) -> Result<update_core::policy_anchor::PolicyAnchor> {
    use update_core::policy_anchor::{
        compare_and_swap, policy_transition_identity, AnchorReject, PolicyAnchor,
    };
    let (version, digest) = (policy.version(), policy.digest());
    let floor = core::cmp::max(
        expected.map_or(0, |anchor| anchor.image_floor()),
        policy.minimum_image_version(),
    );
    let current = read_anchor(fw)?;
    let next = match expected {
        None if current.is_none() => PolicyAnchor::test_bootstrap(version, digest, floor),
        None => Err(AnchorReject::Predecessor),
        Some(expected) => policy_transition_identity(&expected, version, digest)
            .and_then(|transition| expected.successor(version, digest, floor, transition))
            .and_then(|next| {
                compare_and_swap(&current.ok_or(AnchorReject::Predecessor)?, &expected, &next)
            }),
    };
    let Ok(next) = next else {
        fail(b"POLICY_ANCHOR_WRITE");
    };
    let mut name = POLICY_ANCHOR_NAME;
    let mut guid = FLOOR_GUID;
    let mut value = next.encode();
    // SAFETY: Live runtime services before EBS; NV + BS attributes, the
    // complete 120-byte canonical anchor from a valid local.
    let status = unsafe {
        (fw.runtime().set_variable)(
            name.as_mut_ptr(),
            &mut guid,
            FLOOR_ATTRIBUTES,
            value.len(),
            value.as_mut_ptr().cast(),
        )
    };
    if status != efi::Status::SUCCESS || read_anchor(fw)? != Some(next) {
        fail(b"POLICY_ANCHOR_WRITE");
    }
    serial::write(b"BOOT:POLICY:FLOOR_RAISED:");
    serial::decimal(version);
    serial::write(b"\n");
    Ok(next)
}

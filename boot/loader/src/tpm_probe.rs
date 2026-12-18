//! TEST-only REL-05 loader probe (B03 S6 step 1): firmware TCG2 `SubmitCommand`
//! and `EFI_RNG_PROTOCOL` before ExitBootServices. Read-only TPM commands, no
//! NV, PCR or hierarchy change; RNG output is checked, wiped and never printed.
//! Also the shared TCG2 access of the HAUTH and product loaders: the PCR 13
//! `CLOSED` extend and the product TPM classification (REL-05 §10.1).
#![cfg_attr(not(feature = "tpm-loader-probe-test"), allow(dead_code))]
use super::{aligned, Firmware};
use crate::serial;
use core::{ffi::c_void, ptr};
use nieuw_os_tpm_crb::codec::{encode, Request, Response, MAX_COMMAND, MAX_RESPONSE};
use r_efi::{efi, protocols::rng};

pub(super) const TCG2_GUID: efi::Guid = efi::Guid::from_fields(
    0x607f_766c,
    0x7455,
    0x42be,
    0x93,
    0x0b,
    &[0xe4, 0xd7, 0x6d, 0xb2, 0x72, 0x0f],
);
const TPM_PT_PERMANENT: u32 = 0x200;

pub(super) type Submit =
    unsafe extern "efiapi" fn(*mut Tcg2, u32, *mut u8, u32, *mut u8) -> efi::Status;
/// `HashLogExtendEvent(This, Flags, DataToHash, DataToHashLen, EfiTcgEvent)`.
pub(super) type Extend =
    unsafe extern "efiapi" fn(*mut Tcg2, u64, u64, u64, *mut c_void) -> efi::Status;
/// `GetEventLog(This, EventLogFormat, *EventLogLocation, *EventLogLastEntry,
/// *EventLogTruncated)`; `EFI_PHYSICAL_ADDRESS` outputs, a `BOOLEAN` flag.
pub(super) type EventLog =
    unsafe extern "efiapi" fn(*mut Tcg2, u32, *mut u64, *mut u64, *mut u8) -> efi::Status;
type Banks = unsafe extern "efiapi" fn(*mut Tcg2, *mut u32) -> efi::Status;

/// `EFI_TCG2_PROTOCOL` (TCG EFI Protocol Specification for TPM 2.0). r-efi
/// 7.2.0 has no binding (U19); only the members called by the loader are typed.
#[repr(C)]
pub(super) struct Tcg2 {
    get_capability: *const c_void,
    pub(super) get_event_log: Option<EventLog>,
    pub(super) hash_log_extend_event: Option<Extend>,
    pub(super) submit_command: Option<Submit>,
    get_active_pcr_banks: Option<Banks>,
    set_active_pcr_banks: *const c_void,
    get_result_of_set_active_pcr_banks: *const c_void,
}

pub(super) type Fail = (&'static [u8], u64);

pub fn probe(fw: &Firmware) {
    serial::init();
    serial::write(b"\n");
    if let Err((code, detail)) = tcg2(fw) {
        serial::write(b"LOADER-TPM:FAIL:");
        serial::write(code);
        serial::write(b":");
        serial::hex(detail);
        serial::write(b"\n");
    }
    serial::write(b"LOADER-TPM:RNG:");
    serial::write(random(fw));
    serial::write(b"\n");
}

/// `Ok(None)` only for NOT_FOUND; any other failure or a bad pointer is an error.
pub(super) fn locate<T>(fw: &Firmware, guid: efi::Guid) -> Result<Option<*mut T>, Fail> {
    let mut guid = guid;
    let mut raw: *mut c_void = ptr::null_mut();
    // SAFETY: Live BootServices before EBS; valid GUID and output slot. Firmware
    // owns the protocol and is trusted for its function pointers until EBS.
    let status = unsafe { (fw.services().locate_protocol)(&mut guid, ptr::null_mut(), &mut raw) };
    if status == efi::Status::NOT_FOUND {
        return Ok(None);
    }
    let protocol = raw.cast::<T>();
    if status != efi::Status::SUCCESS || !aligned(protocol) {
        return Err((b"LOCATE", status.as_usize() as u64));
    }
    Ok(Some(protocol))
}

/// `GetActivePcrBanks`: the firmware bitmap of active PCR banks.
pub(super) fn active_banks(protocol: *mut Tcg2) -> Result<u32, Fail> {
    // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
    let banks =
        unsafe { (*protocol).get_active_pcr_banks }.ok_or((b"TCG2_TABLE" as &[u8], 0))?;
    let mut active = 0u32;
    // SAFETY: Firmware TCG2 call before EBS with a valid local output.
    let status = unsafe { banks(protocol, &mut active) };
    if status != efi::Status::SUCCESS {
        return Err((b"BANKS", status.as_usize() as u64));
    }
    Ok(active)
}

fn tcg2(fw: &Firmware) -> Result<(), Fail> {
    let Some(protocol) = locate::<Tcg2>(fw, TCG2_GUID)? else {
        serial::write(b"LOADER-TPM:TCG2:ABSENT\n");
        return Ok(());
    };
    serial::write(b"LOADER-TPM:TCG2:PRESENT\n");
    // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
    let submit = unsafe { (*protocol).submit_command }.ok_or((b"TCG2_TABLE" as &[u8], 0))?;
    let active = active_banks(protocol)?;
    serial::write(b"LOADER-TPM:BANKS:");
    serial::hex(u64::from(active));
    serial::write(b"\n");

    let request = Request::Properties {
        first: TPM_PT_PERMANENT,
        count: 1,
    };
    match command(protocol, submit, request)? {
        Response::Properties {
            count: 1, values, ..
        } if values[0].property == TPM_PT_PERMANENT => {
            serial::write(b"LOADER-TPM:PERMANENT:");
            serial::hex(u64::from(values[0].value));
            serial::write(b"\n");
        }
        _ => return Err((b"PERMANENT", 0)),
    }
    match command(protocol, submit, Request::PcrRead { pcr: 13 })? {
        Response::Pcr { digest, .. } => serial::write(if digest == [0; 32] {
            b"LOADER-TPM:PCR13:ZERO\n"
        } else {
            b"LOADER-TPM:PCR13:NONZERO\n"
        }),
        _ => return Err((b"PCR13", 0)),
    }
    serial::write(b"LOADER-TPM:PASS\n");
    Ok(())
}

/// One read-only command through firmware `SubmitCommand`, decoded by the codec.
fn command(protocol: *mut Tcg2, submit: Submit, request: Request) -> Result<Response, Fail> {
    let mut buffer = [0u8; MAX_COMMAND];
    let command = encode(request, &mut buffer).map_err(|_| (b"ENCODE" as &[u8], 0))?;
    let mut response = [0u8; MAX_RESPONSE];
    let size = exchange(protocol, submit, command.bytes(), &mut response)?;
    command.decode(&response[..size]).map_err(codec_fail)
}

/// Submit `bytes` through firmware `SubmitCommand`; returns the response size
/// from its header, bounded by `response` (the codec checks it again).
pub(super) fn exchange(
    protocol: *mut Tcg2,
    submit: Submit,
    bytes: &[u8],
    response: &mut [u8; MAX_RESPONSE],
) -> Result<usize, Fail> {
    // SAFETY: Firmware TCG2 call before EBS. The input block is only read
    // (`IN UINT8 *`); both lengths bound live caller buffers.
    let status = unsafe {
        submit(
            protocol,
            bytes.len() as u32,
            bytes.as_ptr().cast_mut(),
            response.len() as u32,
            response.as_mut_ptr(),
        )
    };
    if status != efi::Status::SUCCESS {
        return Err((b"SUBMIT", status.as_usize() as u64));
    }
    let size = u32::from_be_bytes([response[2], response[3], response[4], response[5]]) as usize;
    if size > MAX_RESPONSE {
        return Err((b"RESPONSE_SIZE", size as u64));
    }
    Ok(size)
}

pub(super) fn codec_fail(error: nieuw_os_tpm_crb::codec::Error) -> Fail {
    match error {
        nieuw_os_tpm_crb::codec::Error::Tpm(rc) => (b"TPM_RC", u64::from(rc)),
        _ => (b"DECODE", 0),
    }
}

/// U25 observation: does firmware supply EFI_RNG_PROTOCOL in this profile?
fn random(fw: &Firmware) -> &'static [u8] {
    let protocol = match locate::<rng::Protocol>(fw, rng::PROTOCOL_GUID) {
        Ok(Some(protocol)) => protocol,
        Ok(None) => return b"ABSENT",
        Err(_) => return b"FAIL",
    };
    let mut bytes = [0u8; 32];
    // SAFETY: Firmware RNG call before EBS; null selects the default algorithm
    // and the length bounds the live local buffer.
    let status = unsafe {
        ((*protocol).get_rng)(protocol, ptr::null_mut(), bytes.len(), bytes.as_mut_ptr())
    };
    let filled = status == efi::Status::SUCCESS && bytes.iter().any(|byte| *byte != 0);
    for byte in &mut bytes {
        // SAFETY: Valid exclusive byte of a live local; volatile keeps the wipe.
        unsafe { ptr::write_volatile(byte, 0) };
    }
    if filled {
        b"PASS"
    } else {
        b"FAIL"
    }
}

/// `EV_IPL` (TCG PC Client Platform Firmware Profile, OS-loader measurements).
#[cfg(any(feature = "tpm-hauth-verify-test", feature = "product-boot-test"))]
pub(super) const EV_IPL: u32 = 0x0d;

/// `EFI_TCG2_EVENT` with its 14-byte packed header and the event string.
#[cfg(any(feature = "tpm-hauth-verify-test", feature = "product-boot-test"))]
#[repr(C, packed)]
struct Event {
    size: u32,
    header_size: u32,
    header_version: u16,
    pcr_index: u32,
    event_type: u32,
    data: [u8; 22],
}

/// `HashLogExtendEvent(13, CLOSED)`: firmware hashes the event string in
/// every active bank and logs it (U2; the HAUTH loader reads every active
/// bank back).
#[cfg(any(feature = "tpm-hauth-verify-test", feature = "product-boot-test"))]
pub(super) fn extend_closed(protocol: *mut Tcg2) -> Result<(), Fail> {
    use update_core::trial_tpm as rel05;
    // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
    let extend = unsafe { (*protocol).hash_log_extend_event }.ok_or((b"TCG2_TABLE" as &[u8], 1))?;
    let mut event = Event {
        size: core::mem::size_of::<Event>() as u32,
        header_size: 14,
        header_version: 1,
        pcr_index: rel05::PCR_PHASE,
        event_type: EV_IPL,
        data: [0; 22],
    };
    event.data.copy_from_slice(rel05::EVENT_CLOSED);
    // SAFETY: Firmware TCG2 call before EBS. Both pointers reference live
    // locals of the stated lengths; firmware only reads them.
    let status = unsafe {
        extend(
            protocol,
            0,
            rel05::EVENT_CLOSED.as_ptr() as u64,
            rel05::EVENT_CLOSED.len() as u64,
            ptr::addr_of_mut!(event).cast::<c_void>(),
        )
    };
    if status != efi::Status::SUCCESS {
        return Err((b"EXTEND", status.as_usize() as u64));
    }
    Ok(())
}

/// Identity-mapped physical reads of firmware ACPI tables before EBS.
#[cfg(feature = "product-boot-test")]
struct Physical;

#[cfg(feature = "product-boot-test")]
impl boot_protocol::acpi::PhysicalRead for Physical {
    fn read(&mut self, address: u64, output: &mut [u8]) -> Result<(), boot_protocol::acpi::Error> {
        if address == 0 || address.checked_add(output.len() as u64).is_none() {
            return Err(boot_protocol::acpi::Error::Address);
        }
        // SAFETY: Before EBS, UEFI identity-maps memory and the firmware's ACPI
        // tables are trusted like its protocol pointers (M1); the span does not
        // wrap and is copied into a live caller buffer of that length.
        unsafe {
            ptr::copy_nonoverlapping(
                address as usize as *const u8,
                output.as_mut_ptr(),
                output.len(),
            )
        };
        Ok(())
    }
}

/// REL-05 §10.1 detection for the product loader (ADR-B03-PRODUCT-TPM-20261217
/// item 2), read-only, plus the TCG2 instance for the PCR 13 extend:
/// - no TCG2 and an ACPI root without `TPM2`: `Absent`;
/// - an ACPI `TPM2` table without TCG2, unreadable ACPI, or any TCG2 failure:
///   `Fault` (absence is never inferred);
/// - `PCR_Read(13) != 0`: `PcrDirty`;
/// - otherwise `Ready` with `Identity::Unenrolled`: the `ENROLL` reader and the
///   EK proof (REL-05 §10.5, step S3b) do not exist yet, so no identity is
///   verified. `trial::step` decides on the identity before it reads any
///   anchor field, so the anchor fields stay "not read".
///
/// `product-tpm-fault-test` injects a malfunctioning TPM: TCG2 is present and
/// every command fails.
#[cfg(feature = "product-boot-test")]
pub(super) fn classify(fw: &Firmware) -> (update_core::trial::Tpm, Option<*mut Tcg2>) {
    use update_core::trial::{AnchorRead, Identity, Tpm};
    let protocol = match locate::<Tcg2>(fw, TCG2_GUID) {
        Ok(Some(protocol)) => protocol,
        Ok(None) => {
            let mut root = [0u8; boot_protocol::acpi::MAX_TABLE_SIZE];
            let table =
                boot_protocol::acpi::root_has(&fw.acpi_handoff, &mut Physical, &mut root, b"TPM2");
            let tpm = if table == Ok(false) {
                Tpm::Absent
            } else {
                Tpm::Fault
            };
            return (tpm, None);
        }
        Err(_) => return (Tpm::Fault, None),
    };
    if cfg!(feature = "product-tpm-fault-test") {
        return (Tpm::Fault, Some(protocol));
    }
    // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
    let Some(submit) = (unsafe { (*protocol).submit_command }) else {
        return (Tpm::Fault, Some(protocol));
    };
    let tpm = match command(protocol, submit, Request::PcrRead { pcr: 13 }) {
        Ok(Response::Pcr { digest, .. }) if digest == [0; 32] => Tpm::Ready(AnchorRead {
            public_ok: false,
            trial: None,
            confirm: None,
            floor: None,
            generation: None,
            identity: Identity::Unenrolled,
        }),
        Ok(Response::Pcr { .. }) => Tpm::PcrDirty,
        _ => Tpm::Fault,
    };
    (tpm, Some(protocol))
}

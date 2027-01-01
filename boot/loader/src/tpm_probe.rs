//! TEST-only REL-05 loader probe (B03 S6 step 1): firmware TCG2 `SubmitCommand`
//! and `EFI_RNG_PROTOCOL` before ExitBootServices. Read-only TPM commands, no
//! NV, PCR or hierarchy change; RNG output is checked, wiped and never printed.
//! Also the shared TCG2 access of the HAUTH and product loaders: the PCR 13
//! `CLOSED` extend and the product TPM classification (REL-05 §10.1).
#![cfg_attr(not(feature = "tpm-loader-probe-test"), allow(dead_code))]
use super::{aligned, Firmware};
use crate::serial;
use core::{ffi::c_void, ptr};
use nieuw_os_tpm_crb::codec::{encode, until_answered, Request, Response, MAX_COMMAND, MAX_RESPONSE};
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
#[cfg(feature = "product-boot-test")]
const TPM_PT_MAX_AUTH_FAIL: u32 = 0x20f;
#[cfg(feature = "product-boot-test")]
const TPM_PT_LOCKOUT_INTERVAL: u32 = 0x210;

type SubmitCommand =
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
    pub(super) submit_command: Option<SubmitCommand>,
    get_active_pcr_banks: Option<Banks>,
    set_active_pcr_banks: *const c_void,
    get_result_of_set_active_pcr_banks: *const c_void,
}

pub(super) type Fail = (&'static [u8], u64);

/// The command entry of the firmware TPM, and the wait before a command is sent again.
#[derive(Clone, Copy)]
pub(super) struct Submit {
    send: SubmitCommand,
    stall: efi::BootStall,
}

impl Submit {
    /// Microseconds. With `until_answered` the TPM gets about five seconds in all.
    const PAUSE: usize = 50_000;

    fn new(fw: &Firmware, protocol: *mut Tcg2) -> Result<Self, Fail> {
        // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
        let send = unsafe { (*protocol).submit_command }.ok_or((b"TCG2_TABLE" as &[u8], 0))?;
        Ok(Self { send, stall: fw.services().stall })
    }
}

/// The last trial index stands for the epoch counter of an account.
#[cfg(feature = "product-boot-test")]
const _: () = {
    use nieuw_os_tpm_crb::codec::EPOCH_ATTRIBUTES;
    let probe = update_core::trial_tpm::PROBES[4];
    assert!(probe.attributes == EPOCH_ATTRIBUTES && probe.auth_policy.is_some() && probe.size == 8);
};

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
    serial::write(random_marker(fw));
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
    let submit = Submit::new(fw, protocol)?;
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

/// Submit `bytes` through firmware `SubmitCommand`, again while the TPM asks for that; returns
/// the response size from its header, bounded by `response` (the codec checks it again).
pub(super) fn exchange(
    protocol: *mut Tcg2,
    submit: Submit,
    bytes: &[u8],
    response: &mut [u8; MAX_RESPONSE],
) -> Result<usize, Fail> {
    #[cfg(feature = "product-boot-test")]
    if tpm_session::takes_minutes(bytes) {
        super::screen::note(&[
            b"Preparing the security chip. This can take a few minutes.\r\n",
            b"Do not turn off the computer.\r\n",
        ]);
    }
    until_answered(
        || {
            // SAFETY: Firmware TCG2 call before EBS. The input block is only read
            // (`IN UINT8 *`); both lengths bound live caller buffers.
            let status = unsafe {
                (submit.send)(
                    protocol,
                    bytes.len() as u32,
                    bytes.as_ptr().cast_mut(),
                    response.len() as u32,
                    response.as_mut_ptr(),
                )
            };
            if status != efi::Status::SUCCESS {
                return Err((b"SUBMIT" as &[u8], status.as_usize() as u64));
            }
            Ok(u32::from_be_bytes([response[6], response[7], response[8], response[9]]))
        },
        // SAFETY: Boot services are still active; a wait has no other effect.
        || unsafe {
            let _ = (submit.stall)(Submit::PAUSE);
        },
    )?;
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

#[cfg(feature = "product-boot-test")]
pub(super) fn session_fail(error: tpm_session::Error<Fail>) -> Fail {
    use tpm_session::Error;
    match error {
        Error::Transport(fail) => fail,
        Error::Tpm(error) => codec_fail(error),
        Error::Entropy => (b"ENTROPY", 0),
        Error::NoTemplate => (b"NO_KEY", 0),
        Error::Key => (b"KEY", 0),
        Error::Weak => (b"WEAK", 0),
        Error::Hidden => (b"HIDDEN", 0),
        Error::Full => (b"FULL", 0),
        Error::OtherKey => (b"OTHER_KEY", 0),
        Error::Proof => (b"HMAC", 0),
    }
}

/// Zeroed with volatile writes when dropped, on every exit path.
pub(super) struct Wiped<const N: usize>(pub(super) [u8; N]);
impl<const N: usize> Drop for Wiped<N> {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: Valid exclusive byte of a live local; volatile keeps the wipe.
            unsafe { ptr::write_volatile(byte, 0) };
        }
    }
}

/// The product loader draws on every source that this machine must have.
#[cfg(feature = "product-boot-test")]
pub(super) use super::random::secret as random;
/// The TEST loaders run on QEMU only.
#[cfg(all(feature = "tpm-hauth-verify-test", not(feature = "product-boot-test")))]
pub(super) fn random(fw: &Firmware, _purpose: &[u8], out: &mut [u8]) -> Result<(), Fail> {
    firmware_random(fw, out)
}

#[cfg(feature = "product-boot-test")]
pub(super) fn has_firmware_random(fw: &Firmware) -> bool {
    matches!(locate::<rng::Protocol>(fw, rng::PROTOCOL_GUID), Ok(Some(_)))
}

/// Firmware `EFI_RNG_PROTOCOL` (U25); all-zero output is refused.
pub(super) fn firmware_random(fw: &Firmware, out: &mut [u8]) -> Result<(), Fail> {
    let protocol = locate::<rng::Protocol>(fw, rng::PROTOCOL_GUID)?.ok_or((b"RNG_ABSENT" as &[u8], 0))?;
    // SAFETY: Firmware RNG call before EBS; null selects the default algorithm
    // and the length bounds the caller's live buffer.
    let status =
        unsafe { ((*protocol).get_rng)(protocol, ptr::null_mut(), out.len(), out.as_mut_ptr()) };
    if status != efi::Status::SUCCESS {
        return Err((b"RNG", status.as_usize() as u64));
    }
    if out.iter().all(|byte| *byte == 0) {
        return Err((b"RNG_ZERO", 0));
    }
    Ok(())
}

/// The firmware TPM and its command entry.
#[cfg(any(
    feature = "tpm-hauth-verify-test",
    feature = "product-boot-test",
    feature = "desktop-phase-test"
))]
pub(super) struct Tpm {
    pub(super) protocol: *mut Tcg2,
    pub(super) submit: Submit,
}

/// The places of the measurement of a TPM. What it left there goes with its own drive.
#[cfg(feature = "product-boot-test")]
const MEASURED: core::ops::RangeInclusive<u32> = 0x0100_B3F0..=0x0100_B3F8;

#[cfg(any(
    feature = "tpm-hauth-verify-test",
    feature = "product-boot-test",
    feature = "desktop-phase-test"
))]
impl Tpm {
    pub(super) fn locate(fw: &Firmware) -> Result<Option<Self>, Fail> {
        let Some(protocol) = locate::<Tcg2>(fw, TCG2_GUID)? else {
            return Ok(None);
        };
        let submit = Submit::new(fw, protocol)?;
        Ok(Some(Self { protocol, submit }))
    }

    /// One command; both buffers are wiped because some frames carry secrets.
    pub(super) fn command(&self, request: Request) -> Result<Response, Fail> {
        let mut buffer = Wiped([0u8; MAX_COMMAND]);
        let command = encode(request, &mut buffer.0).map_err(|_| (b"ENCODE" as &[u8], 0))?;
        let mut response = Wiped([0u8; MAX_RESPONSE]);
        let size = exchange(self.protocol, self.submit, command.bytes(), &mut response.0)?;
        command.decode(&response.0[..size]).map_err(codec_fail)
    }

    pub(super) fn property(&self, id: u32) -> Result<u32, Fail> {
        match self.command(Request::Properties { first: id, count: 1 })? {
            Response::Properties {
                count: 1, values, ..
            } if values[0].property == id => Ok(values[0].value),
            _ => Err((b"PROPERTY", u64::from(id))),
        }
    }

    /// A policy-authorised command; a failure leaves the session loaded.
    pub(super) fn authorized(&self, session: nieuw_os_tpm_crb::codec::PolicySession, request: Request) -> Result<Response, Fail> {
        self.command(request).inspect_err(|_| self.flush(session))
    }

    pub(super) fn flush(&self, session: nieuw_os_tpm_crb::codec::PolicySession) {
        let _ = self.command(Request::FlushContext { session });
    }

    #[cfg(any(feature = "tpm-hauth-verify-test", feature = "product-boot-test"))]
    pub(super) fn session(&self, fw: &Firmware) -> Result<nieuw_os_tpm_crb::codec::PolicySession, Fail> {
        let mut nonce = [0u8; 16];
        random(fw, b"baryon-os loader policy nonce v1", &mut nonce)?;
        match self.command(Request::StartPolicySession {
            nonce_caller: &nonce,
        })? {
            Response::Session { handle, .. } => Ok(handle),
            _ => Err((b"SESSION", 0)),
        }
    }

    #[cfg(any(feature = "tpm-hauth-verify-test", feature = "product-boot-test"))]
    /// `PolicyPCR(13)` with the current value plus `PolicyCommandCode(code)`.
    pub(super) fn policy(&self, fw: &Firmware, code: u32) -> Result<nieuw_os_tpm_crb::codec::PolicySession, Fail> {
        let handle = self.session(fw)?;
        self.authorized(handle, Request::PolicyPcr { session: handle, pcr: 13 })?;
        self.authorized(handle, Request::PolicyCommandCode { session: handle, code })?;
        Ok(handle)
    }
}

/// U25 observation: does firmware supply EFI_RNG_PROTOCOL in this profile?
fn random_marker(fw: &Firmware) -> &'static [u8] {
    match firmware_random(fw, &mut Wiped([0u8; 32]).0) {
        Ok(()) => b"PASS",
        Err((b"RNG_ABSENT", _)) => b"ABSENT",
        Err(_) => b"FAIL",
    }
}

/// `EV_IPL` (TCG PC Client Platform Firmware Profile, OS-loader measurements).
#[cfg(any(
    feature = "tpm-hauth-verify-test",
    feature = "product-boot-test",
    feature = "desktop-phase-test"
))]
pub(super) const EV_IPL: u32 = 0x0d;

/// `EFI_TCG2_EVENT` with its 14-byte packed header and the event string.
#[cfg(any(
    feature = "tpm-hauth-verify-test",
    feature = "product-boot-test",
    feature = "desktop-phase-test"
))]
#[repr(C, packed)]
struct Event {
    size: u32,
    header_size: u32,
    header_version: u16,
    pcr_index: u32,
    event_type: u32,
    data: [u8; 22],
}

/// `HashLogExtendEvent(13, event)`, one of the `EVENT_*`: firmware
/// hashes the event string in every active bank and logs it (U2; the HAUTH
/// loader reads every active bank back).
#[cfg(any(
    feature = "tpm-hauth-verify-test",
    feature = "product-boot-test",
    feature = "desktop-phase-test"
))]
pub(super) fn extend(protocol: *mut Tcg2, text: &'static [u8]) -> Result<(), Fail> {
    // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
    let extend = unsafe { (*protocol).hash_log_extend_event }.ok_or((b"TCG2_TABLE" as &[u8], 1))?;
    let mut event = Event {
        size: (core::mem::size_of::<Event>() - 22 + text.len()) as u32,
        header_size: 14,
        header_version: 1,
        pcr_index: update_core::trial_tpm::PCR_PHASE,
        event_type: EV_IPL,
        data: [0; 22],
    };
    event.data[..text.len()].copy_from_slice(text);
    // SAFETY: Firmware TCG2 call before EBS. Both pointers reference live
    // locals of the stated lengths; firmware only reads them.
    let status = unsafe {
        extend(
            protocol,
            0,
            text.as_ptr() as u64,
            text.len() as u64,
            ptr::addr_of_mut!(event).cast::<c_void>(),
        )
    };
    if status != efi::Status::SUCCESS {
        return Err((b"EXTEND", status.as_usize() as u64));
    }
    Ok(())
}

/// The extend of an ordinary start without the decision before it. Without a TPM
/// there is nothing to do; the kernel's cases show a failed extend, because no
/// account can be made then.
#[cfg(feature = "desktop-phase-test")]
pub(super) fn close_phase(fw: &Firmware) {
    if let Ok(Some(protocol)) = locate::<Tcg2>(fw, TCG2_GUID) {
        let _ = extend(protocol, update_core::trial_tpm::EVENT_CLOSED);
    }
}

/// TEST only: this loader enrols nothing, so it names the key that the TPM has now.
#[cfg(all(feature = "desktop-phase-test", not(feature = "product-boot-test")))]
pub(super) fn test_endorsement(fw: &Firmware) -> boot_protocol::endorsement::Endorsement {
    use boot_protocol::endorsement::Endorsement;
    let tpm = Tpm::locate(fw).ok().flatten();
    let name = tpm.and_then(|tpm| tpm.endorsement().ok());
    name.and_then(|name| Endorsement::new(&name))
        .unwrap_or(Endorsement::NONE)
}

/// REL-05 §10.1 detection for the product loader (ADR-B03-PRODUCT-TPM-20261217
/// item 2), read-only, plus the TCG2 instance for the PCR 13 extend:
/// - no TCG2 and an ACPI root without `TPM2`: `Absent`;
/// - an ACPI `TPM2` table without TCG2, unreadable ACPI, or any TCG2 failure:
///   `Fault` (absence is never inferred);
/// - `PCR_Read(13) != 0`: `PcrDirty`;
/// - no `ENROLL` record: `Ready` with `Identity::Unenrolled`;
/// - a record that is unreadable or not signed, or a TPM that does not prove
///   that it holds the recorded endorsement key: `Identity::Mismatch`;
/// - an enrolled device without firmware entropy: `Fault`. The proof needs a
///   fresh secret, and there is no fallback (ADR-B03-TPM-IDENTITY-20261222);
/// - a proven TPM: `Identity::Verified` with the update indices, read in the
///   proven session.
///
/// `trial::step` decides on the identity before it reads any anchor field.
///
/// `product-tpm-fault-test` injects a malfunctioning TPM: TCG2 is present and
/// every command fails.
#[cfg(feature = "product-boot-test")]
pub(super) fn classify(
    fw: &Firmware,
    enrollment: Option<&core::result::Result<update_core::enroll::Enrollment, update_core::Reject>>,
) -> (update_core::trial::Tpm, Option<*mut Tcg2>) {
    use tpm_session::Error;
    use update_core::trial::{Identity, Tpm};
    let protocol = match protocol(fw) {
        Ok(Some(protocol)) => protocol,
        Ok(None) => return (Tpm::Absent, None),
        Err(_) => return (Tpm::Fault, None),
    };
    if cfg!(feature = "product-tpm-fault-test") {
        return (Tpm::Fault, Some(protocol));
    }
    let Ok(submit) = Submit::new(fw, protocol) else {
        return (Tpm::Fault, Some(protocol));
    };
    let tpm = match command(protocol, submit, Request::PcrRead { pcr: 13 }) {
        Ok(Response::Pcr { digest, .. }) if digest == [0; 32] => match enrollment {
            None => unproven(Identity::Unenrolled),
            Some(Err(_)) => unproven(Identity::Mismatch),
            Some(Ok(record)) => match prove(fw, protocol, &record.ek_name, false) {
                Ok((digest, anchor)) if digest == [0; 32] => Tpm::Ready(anchor),
                Ok(_) => Tpm::PcrDirty,
                Err(Error::Transport(_) | Error::Entropy) => Tpm::Fault,
                Err(_) => unproven(Identity::Mismatch),
            },
        },
        Ok(Response::Pcr { .. }) => Tpm::PcrDirty,
        _ => Tpm::Fault,
    };
    (tpm, Some(protocol))
}

/// `Ok(None)` only when the firmware tables name no TPM either: one that the
/// firmware cannot offer is a fault.
#[cfg(feature = "product-boot-test")]
fn protocol(fw: &Firmware) -> Result<Option<*mut Tcg2>, Fail> {
    if let Some(protocol) = locate::<Tcg2>(fw, TCG2_GUID)? {
        return Ok(Some(protocol));
    }
    let mut root = [0u8; boot_protocol::acpi::MAX_TABLE_SIZE];
    match boot_protocol::acpi::root_has(&fw.acpi_handoff, &mut super::pci_root::Physical, &mut root, b"TPM2") {
        Ok(false) => Ok(None),
        _ => Err((b"TPM2_TABLE", 0)),
    }
}

/// A counter protects each account. `measure-index` would make it an index that can go back.
#[cfg(feature = "product-boot-test")]
const _: () = assert!(nieuw_os_tpm_crb::o2::EPOCH_FIRST == 0x0100_B320);
#[cfg(feature = "trial-installation")]
use nieuw_os_tpm_crb::o2::EPOCH_FIRST;
#[cfg(feature = "trial-installation")]
const TRIAL_UPDATE: [update_core::trial_tpm::NvSpec; 4] = {
    use update_core::trial_tpm::{NV_CONFIRM, NV_FLOOR, NV_GEN, NV_TRIAL};
    [NV_TRIAL, NV_CONFIRM, NV_FLOOR, NV_GEN]
};

#[cfg(any(feature = "product-boot-test", feature = "desktop-phase-test"))]
impl Tpm {
    /// Name of the endorsement key for a new record. It proves nothing before [`prove`].
    pub(super) fn endorsement(&self) -> Result<tpm_session::EkName, tpm_session::Error<Fail>> {
        let mut submit = |command: &[u8], response: &mut [u8; MAX_RESPONSE]| {
            exchange(self.protocol, self.submit, command, response)
        };
        tpm_session::enrol(&mut submit)
    }

    /// Does the TPM keep the key that [`Self::remove_key`] would remove? This makes no key.
    #[cfg(feature = "trial-installation")]
    pub(super) fn keeps_key(
        &self,
        name: &tpm_session::EkName,
    ) -> Result<bool, tpm_session::Error<Fail>> {
        let mut submit = |command: &[u8], response: &mut [u8; MAX_RESPONSE]| {
            exchange(self.protocol, self.submit, command, response)
        };
        tpm_session::kept(&mut submit, name)
    }

    /// The key that this trial stored, which a TPM without P-384 has.
    #[cfg(feature = "trial-installation")]
    pub(super) fn remove_key(
        &self,
        name: &tpm_session::EkName,
    ) -> Result<(), tpm_session::Error<Fail>> {
        let mut submit = |command: &[u8], response: &mut [u8; MAX_RESPONSE]| {
            exchange(self.protocol, self.submit, command, response)
        };
        tpm_session::remove(&mut submit, name)
    }
}

/// What the start of an installation medium does with a TPM. Its identity is
/// not proven here: that is part of the registration.
#[cfg(feature = "product-boot-test")]
impl Tpm {
    pub(super) fn present(fw: &Firmware) -> Result<Option<Self>, Fail> {
        protocol(fw)?.map_or(Ok(None), |_| Self::locate(fw))
    }

    pub(super) fn phase(&self) -> Result<[u8; 32], Fail> {
        match self.command(Request::PcrRead { pcr: 13 })? {
            Response::Pcr { digest, .. } => Ok(digest),
            _ => Err((b"PCR_READ", 0)),
        }
    }

    /// If the TPM is locked out now, and what it does with wrong attempts.
    pub(super) fn limits(&self) -> Result<(bool, update_core::registration::Limits), Fail> {
        const IN_LOCKOUT: u32 = 1 << 9;
        Ok((
            self.property(TPM_PT_PERMANENT)? & IN_LOCKOUT != 0,
            update_core::registration::Limits {
                attempts: self.property(TPM_PT_MAX_AUTH_FAIL)?,
                seconds: self.property(TPM_PT_LOCKOUT_INTERVAL)?,
            },
        ))
    }

    /// Nothing has extended PCR 13 since the computer started.
    pub(super) fn pristine(&self) -> Result<(), Fail> {
        if self.phase()? == update_core::trial_tpm::PCR_ZERO {
            Ok(())
        } else {
            Err((b"PCR_DIRTY", 0))
        }
    }

    /// Extends PCR 13, which must then read exactly `value`.
    pub(super) fn enter(&self, event: &'static [u8], value: [u8; 32]) -> Result<(), Fail> {
        extend(self.protocol, event)?;
        if self.phase()? == value {
            Ok(())
        } else {
            Err((b"PCR_VALUE", 0))
        }
    }

    pub(super) fn indices(&self) -> Result<update_core::registration::Indices, Fail> {
        use nieuw_os_tpm_crb::codec::NvIndex;
        use update_core::trial_tpm::{NV_CONFIRM, NV_FLOOR, NV_GEN, NV_TRIAL};
        let mut other = false;
        // Every index of this system but the four: HAUTH, LREC, anchors, accounts, and the measurement of a TPM.
        for handle in (NV_GEN.handle + 1..=0x0100_B327).chain(MEASURED) {
            let index = NvIndex::new(handle).map_err(codec_fail)?;
            other |= self.has(index)?;
        }
        Ok(update_core::registration::Indices {
            trial: self.index(&NV_TRIAL)?,
            confirm: self.index(&NV_CONFIRM)?,
            floor: self.index(&NV_FLOOR)?,
            generation: self.index(&NV_GEN)?,
            other,
        })
    }

    /// One update index, with the empty owner password of a new TPM.
    pub(super) fn define(&self, spec: &update_core::trial_tpm::NvSpec) -> Result<(), Fail> {
        use nieuw_os_tpm_crb::codec::{NvDefinition, NvIndex, Password};
        self.command(Request::NvDefineSpace {
            owner_auth: Password::new(&[]).map_err(codec_fail)?,
            public: NvDefinition {
                index: NvIndex::new(spec.handle).map_err(codec_fail)?,
                attributes: spec.attributes,
                auth_policy: spec.auth_policy.as_ref(),
                size: spec.size,
            },
        })
        .map(drop)
    }

    /// Defines every index that the registration of this computer still needs and the
    /// counter of a first account, all at once at numbers for this only, and removes
    /// them. Nothing writes them: a written counter that is deleted raises the first
    /// value of every later counter.
    pub(super) fn accepts(
        &self,
        indices: &update_core::registration::Indices,
        cut: fn(),
    ) -> Result<(), Fail> {
        use update_core::registration::Index;
        let clear = || match self.clear_probes() {
            Ok(false) => Err((b"NV_PROBE" as &[u8], 0)),
            result => result.map(drop),
        };
        // A cut can have left them.
        clear()?;
        let present = [
            indices.trial,
            indices.confirm,
            indices.floor,
            indices.generation,
            // No account exists before the first start of the new disk.
            Index::Absent,
        ];
        let defined = update_core::trial_tpm::PROBES
            .iter()
            .zip(present)
            .filter(|(_, present)| *present == Index::Absent)
            .try_for_each(|(probe, _)| self.define(probe));
        cut();
        clear().and(defined)
    }

    /// Removes what [`Self::accepts`] left at a power cut. False: something at these
    /// numbers is not from there, and it stays.
    #[expect(clippy::manual_try_fold, reason = "a try_fold would stop at the first error")]
    pub(super) fn clear_probes(&self) -> Result<bool, Fail> {
        use update_core::registration::Index;
        // Also after an error, so that as little as possible stays behind.
        update_core::trial_tpm::PROBES.iter().fold(Ok(true), |result, probe| {
            let gone = match self.index(probe) {
                Ok(Index::Absent) => Ok(true),
                Ok(Index::Unwritten) => self.remove(probe).map(|()| true),
                Ok(_) => Ok(false),
                Err(error) => Err(error),
            };
            Ok(result? & gone?)
        })
    }

    fn remove(&self, spec: &update_core::trial_tpm::NvSpec) -> Result<(), Fail> {
        use nieuw_os_tpm_crb::codec::{NvIndex, Password};
        self.command(Request::NvUndefineSpace {
            index: NvIndex::new(spec.handle).map_err(codec_fail)?,
            owner_auth: Password::new(&[]).map_err(codec_fail)?,
        })
        .map(drop)
    }

    #[cfg(feature = "trial-installation")]
    pub(super) fn protocol(&self) -> *mut Tcg2 {
        self.protocol
    }

    /// Another system may have set an owner password; everything here uses the empty one.
    #[cfg(feature = "product-boot-test")]
    pub(super) fn owner_password(&self) -> Result<bool, Fail> {
        const OWNER_AUTH_SET: u32 = 1;
        Ok(self.property(TPM_PT_PERMANENT)? & OWNER_AUTH_SET != 0)
    }

    /// The firmware can switch the owner hierarchy off until the next start.
    #[cfg(feature = "product-boot-test")]
    pub(super) fn owner_off(&self) -> Result<bool, Fail> {
        const TPM_PT_STARTUP_CLEAR: u32 = 0x201;
        const SH_ENABLE: u32 = 1 << 1;
        Ok(self.property(TPM_PT_STARTUP_CLEAR)? & SH_ENABLE == 0)
    }

    /// The four update indices, the eight account counters, and whether any other index of this
    /// system exists.
    #[cfg(feature = "trial-installation")]
    pub(super) fn trial_slots(
        &self,
    ) -> Result<([update_core::trial_end::Slot; 4], [update_core::trial_end::Slot; 8], bool), Fail> {
        use nieuw_os_tpm_crb::codec::NvIndex;
        use update_core::{registration::Index, trial_end::Slot, trial_tpm::NV_GEN};
        let mut update = [Slot::Absent; 4];
        for (slot, spec) in update.iter_mut().zip(&TRIAL_UPDATE) {
            *slot = match self.index(spec)? {
                Index::Absent => Slot::Absent,
                Index::Foreign => Slot::Foreign,
                Index::Unwritten | Index::Written(_) => Slot::Ours,
            };
        }
        let mut accounts = [Slot::Absent; 8];
        for (slot, handle) in accounts.iter_mut().zip(EPOCH_FIRST..) {
            *slot = self.account(handle)?;
        }
        let mut other = false;
        for handle in (NV_GEN.handle + 1..EPOCH_FIRST).chain(MEASURED) {
            other |= self.has(NvIndex::new(handle).map_err(codec_fail)?)?;
        }
        Ok((update, accounts, other))
    }

    /// A counter of an account: its policy differs per account, the rest of its form does not.
    #[cfg(feature = "trial-installation")]
    fn account(&self, handle: u32) -> Result<update_core::trial_end::Slot, Fail> {
        use nieuw_os_tpm_crb::codec::{NvIndex, EPOCH_ATTRIBUTES};
        use update_core::{trial_end::Slot, trial_tpm::TPMA_NV_WRITTEN};
        let index = NvIndex::new(handle).map_err(codec_fail)?;
        if !self.has(index)? {
            return Ok(Slot::Absent);
        }
        let Response::NvPublicArea(area) = self.command(Request::NvReadPublicArea { index })? else {
            return Err((b"NV_PUBLIC", 0));
        };
        let ours = area.attributes & !TPMA_NV_WRITTEN == EPOCH_ATTRIBUTES
            && area.size == 8
            && area.auth_policy().len() == 32;
        Ok(if ours { Slot::Ours } else { Slot::Foreign })
    }

    /// Removes the closed list, accounts first. Each index is looked at again just before, and
    /// must be gone after.
    #[cfg(feature = "trial-installation")]
    pub(super) fn remove_trial(&self, cut: fn()) -> Result<(), Fail> {
        use nieuw_os_tpm_crb::codec::{NvIndex, EPOCH_ATTRIBUTES};
        use update_core::{registration::Index, trial_end::Slot, trial_tpm::NvSpec};
        let remove = |spec: &NvSpec, slot: Slot| {
            match slot {
                Slot::Absent => return Ok(()),
                Slot::Foreign => return Err((b"NV_FOREIGN" as &[u8], 0)),
                Slot::Ours => self.remove(spec)?,
            }
            if self.has(NvIndex::new(spec.handle).map_err(codec_fail)?)? {
                return Err((b"NV_REMOVE", 0));
            }
            cut();
            Ok(())
        };
        for handle in (EPOCH_FIRST..).take(8) {
            let spec = NvSpec { handle, attributes: EPOCH_ATTRIBUTES, auth_policy: None, size: 8 };
            remove(&spec, self.account(handle)?)?;
        }
        TRIAL_UPDATE.iter().try_for_each(|spec| {
            let slot = match self.index(spec)? {
                Index::Absent => Slot::Absent,
                Index::Foreign => Slot::Foreign,
                Index::Unwritten | Index::Written(_) => Slot::Ours,
            };
            remove(spec, slot)
        })
    }

    fn has(&self, index: nieuw_os_tpm_crb::codec::NvIndex) -> Result<bool, Fail> {
        match self.command(Request::NvIndexPresent { index })? {
            Response::NvIndexPresent(present) => Ok(present),
            _ => Err((b"NV_PRESENT", 0)),
        }
    }

    fn index(
        &self,
        spec: &update_core::trial_tpm::NvSpec,
    ) -> Result<update_core::registration::Index, Fail> {
        use nieuw_os_tpm_crb::codec::{NvIndex, Password, ALG_SHA256};
        use update_core::{registration::Index, trial::RECORD_LEN, trial_tpm::TPMA_NV_WRITTEN};
        let index = NvIndex::new(spec.handle).map_err(codec_fail)?;
        if !self.has(index)? {
            return Ok(Index::Absent);
        }
        let Response::NvPublicArea(area) = self.command(Request::NvReadPublicArea { index })? else {
            return Err((b"NV_PUBLIC", 0));
        };
        if !spec.matches(ALG_SHA256, area.attributes, area.auth_policy(), area.size) {
            return Ok(Index::Foreign);
        }
        if area.attributes & TPMA_NV_WRITTEN == 0 {
            return Ok(Index::Unwritten);
        }
        let mut record = [0; RECORD_LEN];
        let size = usize::from(area.size);
        match self.command(Request::NvRead {
            index,
            auth: Password::new(&[]).map_err(codec_fail)?,
            size: area.size,
            offset: 0,
        })? {
            Response::Data { len, bytes } if usize::from(len) == size && size <= RECORD_LEN => {
                record[..size].copy_from_slice(&bytes[..size]);
                Ok(Index::Written(record))
            }
            _ => Err((b"NV_READ", 0)),
        }
    }
}

/// A TPM whose identity is not proven: no anchor is read.
#[cfg(feature = "product-boot-test")]
const fn unproven(identity: update_core::trial::Identity) -> update_core::trial::Tpm {
    update_core::trial::Tpm::Ready(update_core::trial::AnchorRead {
        public_ok: false,
        trial: None,
        confirm: None,
        floor: None,
        generation: None,
        identity,
    })
}

/// The EK proof: PCR 13 and the anchors, read in one session of the enrolled TPM.
/// `new`: the key is not recorded yet, so it must be the strongest that this TPM has.
#[cfg(feature = "product-boot-test")]
pub(super) fn prove(
    fw: &Firmware,
    protocol: *mut Tcg2,
    ek_name: &tpm_session::EkName,
    new: bool,
) -> Result<([u8; 32], update_core::trial::AnchorRead), tpm_session::Error<Fail>> {
    use tpm_session::{identify, Error, ENTROPY};
    use update_core::trial_tpm::PCR_PHASE;
    let submit = Submit::new(fw, protocol).map_err(Error::Transport)?;
    let mut bytes = [0u8; ENTROPY];
    random(fw, b"baryon-os loader TPM proof v1", &mut bytes).map_err(|_| Error::Entropy)?;
    let mut submit = |command: &[u8], response: &mut [u8; MAX_RESPONSE]| {
        exchange(protocol, submit, command, response)
    };
    // `identify` wipes the entropy.
    identify(&mut submit, &mut bytes, ek_name, PCR_PHASE as u8, |session| {
        if new {
            session.strongest(ek_name)?;
        }
        anchors(session)
    })
}

/// One planned write of an update index. Only the loader phase may do it:
/// `PolicyPCR(13 = 0)` and the command code.
#[cfg(feature = "product-boot-test")]
pub(super) fn write_index(
    fw: &Firmware,
    protocol: *mut Tcg2,
    write: update_core::trial::Write,
) -> Result<(), Fail> {
    use nieuw_os_tpm_crb::codec::{Auth, NvIndex};
    use update_core::trial::Write;
    use update_core::trial_tpm::{
        NV_FLOOR, NV_GEN, NV_TRIAL, TPM_CC_NV_INCREMENT, TPM_CC_NV_WRITE,
    };
    let (spec, record) = match write {
        Write::Floor(floor) => (&NV_FLOOR, Some(floor.encode())),
        Write::Trial(trial) => (&NV_TRIAL, Some(trial.encode())),
        Write::IncrementGen { .. } => (&NV_GEN, None),
        Write::UefiFloor(_) => return Err((b"NOT_AN_INDEX", 0)),
    };
    let submit = Submit::new(fw, protocol)?;
    let tpm = Tpm { protocol, submit };
    let code = if record.is_some() { TPM_CC_NV_WRITE } else { TPM_CC_NV_INCREMENT };
    let session = tpm.policy(fw, code)?;
    let (index, auth) = (
        NvIndex::new(spec.handle).map_err(codec_fail)?,
        Auth::Policy(session),
    );
    let request = match &record {
        Some(data) => Request::NvWrite { index, auth, data, offset: 0 },
        None => Request::NvIncrement { index, auth },
    };
    tpm.authorized(session, request).map(drop)
}

/// The update indices of the proven TPM. One that is missing, has another
/// public area or refuses the read makes `public_ok` false: anchor loss.
#[cfg(feature = "product-boot-test")]
fn anchors<F>(
    session: &mut tpm_session::Session<'_, F>,
) -> Result<update_core::trial::AnchorRead, tpm_session::Error<Fail>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, Fail>,
{
    use nieuw_os_tpm_crb::codec::{NvIndex, ALG_SHA256};
    use update_core::trial::{AnchorRead, Identity};
    use update_core::trial_tpm::{NvSpec, NV_CONFIRM, NV_FLOOR, NV_GEN, NV_TRIAL};
    let mut public_ok = true;
    let mut read = |spec: &NvSpec| match session.index(NvIndex::new(spec.handle)?) {
        Ok((area, data))
            if spec.matches(ALG_SHA256, area.attributes, area.auth_policy(), area.size) =>
        {
            Ok(data.map(|(bytes, _)| bytes))
        }
        Ok(_) | Err(tpm_session::Error::Tpm(_)) => {
            public_ok = false;
            Ok(None)
        }
        Err(error) => Err(error),
    };
    let trial = read(&NV_TRIAL)?;
    let confirm = read(&NV_CONFIRM)?;
    let floor = read(&NV_FLOOR)?;
    let generation = read(&NV_GEN)?.map(|b| u64::from_be_bytes(b[..8].try_into().unwrap()));
    Ok(AnchorRead {
        public_ok,
        trial,
        confirm,
        floor,
        generation,
        identity: Identity::Verified,
    })
}

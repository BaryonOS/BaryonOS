//! TEST-only REL-05 M1-HAUTH BOUND provisioning (B03, ADR-B03-REL05-TPM-20261125,
//! owner decision option 1): QEMU/swtpm only. First provisioning is
//! unauthorised here because S3b (EK, signed `ENROLL`), genesis, ACCEPTED and
//! the UEFI copy are out of scope. With ownerAuth unset a cleared TPM looks
//! exactly like a never-provisioned one, so only the separate enrollment build
//! (`tpm-hauth-provision-test`, a TEST stand-in for S3b) provisions; the
//! verify-only build halts `TPM_UNENROLLED` with a recovery marker (REL-05
//! §7.9, section 10.1). With ownerAuth already set the loader only
//! reads and verifies, and halts on anything it cannot bind. PCR 13 is
//! extended (`CLOSED`, every active bank through firmware) on every path that
//! reached the TPM, before the loader continues or stops; on the pass path the
//! firmware event log must show that extend as its only PCR 13 entry. Markers
//! carry results only, never secret bytes.
use super::tpm_probe::{
    active_banks, codec_fail, exchange, locate, Fail, Submit, Tcg2, TCG2_GUID,
};
use super::Firmware;
use crate::serial;
use core::{ffi::c_void, mem::size_of, ptr, slice};
use nieuw_os_tpm_crb::codec::{
    encode, Hierarchy, NvIndex, Password, PolicySession, Request, Response,
    ALG_SHA1, ALG_SHA256, ALG_SHA384, ALG_SHA512, MAX_COMMAND, MAX_NV_DATA, MAX_RESPONSE,
};
use nieuw_os_tpm_crb::event_log::{self, Log};
use nieuw_os_tpm_crb::transport::{BASE, BUFFER_OFFSET, BUFFER_SIZE};
use r_efi::{efi, protocols::rng};
use update_core::trial::{hauth_binding, LoaderRecord};
use update_core::trial_tpm::{self as rel05, NvSpec};

/// `TPMA_PERMANENT` (Part 2, 8.6).
const OWNER_AUTH_SET: u32 = 1 << 0;
const LOCKOUT_AUTH_SET: u32 = 1 << 2;
/// Exact "not defined" answer to an owner undefine: `TPM_RC_HANDLE` on handle 2.
#[cfg(feature = "tpm-hauth-provision-test")]
const RC_UNDEFINED: u64 = 0x28b;
/// `TPM_RC_POLICY_FAIL` on session 1 (probe U1).
const RC_POLICY_FAIL: u64 = 0x99d;
/// `TPM_RC_BAD_AUTH` on session 1: a hierarchy authValue failure; the loader
/// reads the DA lockout counter around it.
const RC_BAD_AUTH: u64 = 0x9a2;
/// `TPM_PT_PERMANENT` and `TPM_PT_LOCKOUT_COUNTER`: `PT_VAR + 0` and `PT_VAR + 14`
/// (Part 2 `TPM_PT`; libtpms 0.10 `src/tpm2/TpmTypes.h`).
const PT_PERMANENT: u32 = 0x200;
const PT_LOCKOUT_COUNTER: u32 = 0x20e;
/// `TPM_PT_MAX_AUTH_FAIL`, `TPM_PT_LOCKOUT_INTERVAL`, `TPM_PT_LOCKOUT_RECOVERY`:
/// `PT_VAR + 15..=17`.
const PT_DA: [u32; 3] = [0x20f, 0x210, 0x211];
/// HAUTH DA parameters (B, #564 ADR item 7): maxTries 32, recoveryTime 600 s,
/// lockoutRecovery 86400 s. Other profiles keep the TPM's own values.
const DA_PARAMETERS: [u32; 3] = [32, 600, 86_400];
/// `EV_IPL` (TCG PC Client Platform Firmware Profile, OS-loader measurements).
const EV_IPL: u32 = 0x0d;
/// `EFI_TCG2_EVENT_LOG_FORMAT_TCG_2`: the crypto-agile log.
const LOG_FORMAT_TCG_2: u32 = 2;
/// Upper bound on the log bytes before the last entry (OVMF reserves 64 KiB).
const MAX_LOG: u64 = 1 << 20;

/// Zeroed with volatile writes when dropped, on every exit path.
struct Wiped<const N: usize>([u8; N]);
impl<const N: usize> Drop for Wiped<N> {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: Valid exclusive byte of a live local; volatile keeps the wipe.
            unsafe { ptr::write_volatile(byte, 0) };
        }
    }
}

/// `EFI_TCG2_EVENT` with its 14-byte packed header and the event string.
#[repr(C, packed)]
struct Event {
    size: u32,
    header_size: u32,
    header_version: u16,
    pcr_index: u32,
    event_type: u32,
    data: [u8; 22],
}

struct Tpm {
    protocol: *mut Tcg2,
    submit: Submit,
}

pub fn run(fw: &Firmware) {
    serial::write(b"LOADER-HAUTH:BEGIN\n");
    let Some(tpm) = Tpm::locate(fw).unwrap_or_else(|f| fail(f)) else {
        fail((b"TCG2_ABSENT", 0));
    };
    let mut secret = Wiped([0u8; MAX_NV_DATA]);
    let bound = bind(fw, &tpm, &mut secret.0);
    // Close the loader window first, whatever happened above.
    let extended = tpm.extend_closed();
    let result = extended
        .and(bound)
        .and_then(|()| after(fw, &tpm, &secret.0));
    drop(secret);
    if let Err(f) = result {
        if extended.is_ok() {
            // Observation only: the original failure is reported either way.
            let line: &[u8] = match tpm.pcr13() {
                Ok(digest) if digest == rel05::P_CLOSED => b"LOADER-HAUTH:HALT:PCR13:CLOSED\n",
                Ok(_) => b"LOADER-HAUTH:HALT:PCR13:OTHER\n",
                Err(_) => b"LOADER-HAUTH:HALT:PCR13:UNREADABLE\n",
            };
            serial::write(line);
        }
        fail(f);
    }
    serial::write(b"LOADER-HAUTH:PASS\n");
}

fn fail((code, detail): Fail) -> ! {
    serial::write(b"LOADER-HAUTH:FAIL:");
    serial::write(code);
    serial::write(b":");
    serial::hex(detail);
    serial::write(b"\n");
    if code == b"TPM_UNENROLLED" {
        serial::write(b"LOADER-HAUTH:RECOVERY:REQUIRED\n");
    }
    serial::exit(0x11)
}

fn bind(fw: &Firmware, tpm: &Tpm, secret: &mut [u8; MAX_NV_DATA]) -> Result<(), Fail> {
    let permanent = tpm.property(PT_PERMANENT)?;
    serial::write(b"LOADER-HAUTH:PERMANENT:");
    serial::hex(u64::from(permanent));
    serial::write(b"\n");
    if tpm.pcr13()? != rel05::PCR_ZERO {
        return Err((b"PCR13_NONZERO", 0));
    }
    let hauth = index(&rel05::NV_HAUTH)?;
    let lrec = index(&rel05::NV_LREC)?;
    let none = Password::new(&[]).map_err(codec_fail)?;
    if permanent & OWNER_AUTH_SET == 0 {
        // §7.9: a matching EK is identity, not continuity; nothing is written here.
        #[cfg(not(feature = "tpm-hauth-provision-test"))]
        return Err((b"TPM_UNENROLLED", 0));
        #[cfg(feature = "tpm-hauth-provision-test")]
        provision(fw, tpm, secret, hauth, lrec)?;
    } else {
        serial::write(b"LOADER-HAUTH:MODE:EXISTING\n");
    }
    // Every boot: a squatted HAUTH is never read into an authorisation.
    tpm.check_public(&rel05::NV_HAUTH, &rel05::NAME_HAUTH_WRITTEN)?;
    let session = tpm.policy(fw, rel05::TPM_CC_NV_READ)?;
    tpm.read_secret(session, hauth, secret)?;
    tpm.check_public(&rel05::NV_LREC, &rel05::NAME_LREC_WRITTEN)?;
    let Response::Data { len: 64, bytes } = tpm.command(Request::NvRead {
        index: lrec,
        auth: none,
        size: 64,
        offset: 0,
    })?
    else {
        return Err((b"LREC_READ", 0));
    };
    match LoaderRecord::decode(&bytes) {
        Some(LoaderRecord {
            accepted: None,
            binding,
        }) if binding == hauth_binding(secret) => {}
        _ => return Err((b"UNBOUND", 0)),
    }
    // Matching indexes and LREC can be planted by any owner: only bind if this
    // secret also controls the owner hierarchy, before any lockout change.
    tpm.owner_proof(fw, &secret[..32])?;
    serial::write(b"LOADER-HAUTH:BOUND\n");
    if permanent & LOCKOUT_AUTH_SET == 0 {
        // The current lockout authorization is known to be empty. Verify the
        // policy before committing the new secret so a cut remains resumable.
        tpm.da_parameters(Some(none))?;
        tpm.command(Request::HierarchyChangeAuth {
            hierarchy: Hierarchy::Lockout,
            auth: none,
            new_auth: Password::new(&secret[32..]).map_err(codec_fail)?,
        })?;
        serial::write(b"LOADER-HAUTH:LOCKOUT:SET\n");
    } else {
        serial::write(b"LOADER-HAUTH:LOCKOUT:KEPT\n");
        tpm.da_parameters(None)?;
    }
    Ok(())
}

/// The TEST enrollment step: fresh `HAUTH`, a bound `LREC`, then ownerAuth.
#[cfg(feature = "tpm-hauth-provision-test")]
fn provision(
    fw: &Firmware,
    tpm: &Tpm,
    secret: &mut [u8; MAX_NV_DATA],
    hauth: NvIndex,
    lrec: NvIndex,
) -> Result<(), Fail> {
    let none = Password::new(&[]).map_err(codec_fail)?;
    serial::write(b"LOADER-HAUTH:MODE:PROVISION\n");
    // Leftovers of a cut and owner squats; only "not defined" is tolerated.
    for index in [hauth, lrec] {
        match tpm.command(Request::NvUndefineSpace {
            index,
            owner_auth: none,
        }) {
            Err(f) if f == (&b"TPM_RC"[..], RC_UNDEFINED) => {}
            other => {
                other?;
            }
        }
    }
    random(fw, secret)?;
    tpm.command(define(&rel05::NV_HAUTH)?)?;
    tpm.check_public(&rel05::NV_HAUTH, &rel05::NAME_HAUTH)?;
    tpm.command(Request::NvWriteOwner {
        index: hauth,
        owner_auth: none,
        data: secret,
    })?;
    tpm.command(define(&rel05::NV_LREC)?)?;
    let record = LoaderRecord {
        accepted: None,
        binding: hauth_binding(secret),
    }
    .encode();
    let session = tpm.policy(fw, rel05::TPM_CC_NV_WRITE)?;
    tpm.authorized(
        session,
        Request::NvWrite {
            index: lrec,
            auth: nieuw_os_tpm_crb::codec::Auth::Policy(session),
            data: &record,
            offset: 0,
        },
    )?;
    tpm.command(Request::HierarchyChangeAuth {
        hierarchy: Hierarchy::Owner,
        auth: none,
        new_auth: Password::new(&secret[..32]).map_err(codec_fail)?,
    })?;
    Ok(())
}

/// After the extend: the window is closed and nothing secret is left behind.
fn after(fw: &Firmware, tpm: &Tpm, secret: &[u8; MAX_NV_DATA]) -> Result<(), Fail> {
    if tpm.pcr13()? != rel05::P_CLOSED {
        return Err((b"PCR13_NOT_CLOSED", 0));
    }
    serial::write(b"LOADER-HAUTH:PCR13:CLOSED\n");
    // Public read-back of every bank (U2); the runner checks each value. A bank
    // the firmware reports inactive is not read. Before the 0x20E reads below,
    // so the residue check still sees that answer last.
    let active = active_banks(tpm.protocol)?;
    for (bit, alg) in [(1, ALG_SHA1), (2, ALG_SHA256), (4, ALG_SHA384), (8, ALG_SHA512)] {
        let bank = if active & bit == 0 {
            None
        } else {
            match tpm.command(Request::PcrReadBank { pcr: 13, alg })? {
                Response::PcrBank { len, digest, .. } => Some((len, digest)),
                _ => return Err((b"PCR13_BANK", u64::from(alg))),
            }
        };
        serial::write(b"LOADER-HAUTH:PCR13:BANK:");
        serial::hex(u64::from(alg));
        serial::write(b":");
        match bank {
            Some((len, digest)) => serial::bytes_hex(&digest[..usize::from(len)]),
            None => serial::write(b"INACTIVE"),
        }
        serial::write(b"\n");
    }
    // No TPM command: the CRB buffer still holds the last bank read.
    tpm.closed_event()?;
    let hauth = index(&rel05::NV_HAUTH)?;
    let session = tpm.policy(fw, rel05::TPM_CC_NV_READ)?;
    let mut scratch = Wiped([0u8; MAX_NV_DATA]);
    match tpm.read_secret(session, hauth, &mut scratch.0) {
        Err(f) if f == (&b"TPM_RC"[..], RC_POLICY_FAIL) => {}
        Err(f) => return Err(f),
        Ok(()) => return Err((b"READ_ALLOWED", 0)),
    }
    serial::write(b"LOADER-HAUTH:READ:REFUSED\n");
    let failures = tpm.property(PT_LOCKOUT_COUNTER)?;
    match tpm.command(Request::NvUndefineSpace {
        index: hauth,
        owner_auth: Password::new(&[]).map_err(codec_fail)?,
    }) {
        Err(f) if f == (&b"TPM_RC"[..], RC_BAD_AUTH) => {}
        Err(f) => return Err(f),
        Ok(_) => return Err((b"OWNER_ALLOWED", 0)),
    }
    serial::write(b"LOADER-HAUTH:OWNER:REFUSED\n");
    let counted = tpm.property(PT_LOCKOUT_COUNTER)?;
    serial::write(b"LOADER-HAUTH:DA:");
    serial::hex(u64::from(failures));
    serial::write(b":");
    serial::hex(u64::from(counted));
    serial::write(b"\n");
    if counted != failures {
        return Err((b"DA_COUNTED", u64::from(counted)));
    }
    // The scan must see the real buffer: it still holds the last response, the
    // one-property `GetCapability` answer for 0x20E (byte 10 is moreData).
    const LAST: [u8; 23] = [
        0x80, 0x01, 0, 0, 0, 0x1b, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0, 0, 1, 0, 0, 0x02, 0x0e,
    ];
    if (0..LAST.len()).any(|at| at != 10 && crb_byte(at) != LAST[at]) {
        return Err((b"RESIDUE_UNREADABLE", 0));
    }
    if residue(secret) {
        return Err((b"RESIDUE", 0));
    }
    serial::write(b"LOADER-HAUTH:RESIDUE:NONE\n");
    Ok(())
}

/// TEST QEMU CRB only: does either 32-byte half of the secret survive in the
/// shared command/response buffer after the loader's last TPM command?
fn residue(secret: &[u8; MAX_NV_DATA]) -> bool {
    secret.chunks(32).any(|half| {
        (0..=BUFFER_SIZE - half.len())
            .any(|at| (0..half.len()).all(|i| crb_byte(at + i) == half[i]))
    })
}

fn crb_byte(at: usize) -> u8 {
    assert!(at < BUFFER_SIZE);
    let buffer = (BASE as usize + BUFFER_OFFSET) as *const u8;
    // SAFETY: Read-only access inside the fixed QEMU CRB data buffer (bounded
    // above), identity mapped by firmware before EBS; no device side effect.
    unsafe { ptr::read_volatile(buffer.add(at)) }
}

fn index(spec: &NvSpec) -> Result<NvIndex, Fail> {
    NvIndex::new(spec.handle).map_err(codec_fail)
}

#[cfg(feature = "tpm-hauth-provision-test")]
fn define(spec: &'static NvSpec) -> Result<Request<'static>, Fail> {
    Ok(Request::NvDefineSpace {
        owner_auth: Password::new(&[]).map_err(codec_fail)?,
        public: nieuw_os_tpm_crb::codec::NvDefinition {
            index: index(spec)?,
            attributes: spec.attributes,
            auth_policy: spec.auth_policy.as_ref(),
            size: spec.size,
        },
    })
}

/// Firmware `EFI_RNG_PROTOCOL` (U25); all-zero output is refused.
fn random(fw: &Firmware, out: &mut [u8]) -> Result<(), Fail> {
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

impl Tpm {
    fn locate(fw: &Firmware) -> Result<Option<Self>, Fail> {
        let Some(protocol) = locate::<Tcg2>(fw, TCG2_GUID)? else {
            return Ok(None);
        };
        // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
        let submit = unsafe { (*protocol).submit_command }.ok_or((b"TCG2_TABLE" as &[u8], 0))?;
        Ok(Some(Self { protocol, submit }))
    }

    /// One command; both buffers are wiped because some frames carry secrets.
    fn command(&self, request: Request) -> Result<Response, Fail> {
        let mut buffer = Wiped([0u8; MAX_COMMAND]);
        let command = encode(request, &mut buffer.0).map_err(|_| (b"ENCODE" as &[u8], 0))?;
        let mut response = Wiped([0u8; MAX_RESPONSE]);
        let size = exchange(self.protocol, self.submit, command.bytes(), &mut response.0)?;
        command.decode(&response.0[..size]).map_err(codec_fail)
    }

    /// A policy-authorised command; a failure leaves the session loaded.
    fn authorized(&self, session: PolicySession, request: Request) -> Result<Response, Fail> {
        self.command(request).inspect_err(|_| self.flush(session))
    }

    fn flush(&self, session: PolicySession) {
        let _ = self.command(Request::FlushContext { session });
    }

    fn session(&self, fw: &Firmware) -> Result<PolicySession, Fail> {
        let mut nonce = [0u8; 16];
        random(fw, &mut nonce)?;
        match self.command(Request::StartPolicySession {
            nonce_caller: &nonce,
        })? {
            Response::Session { handle, .. } => Ok(handle),
            _ => Err((b"SESSION", 0)),
        }
    }

    /// `PolicySecret(TPM_RH_OWNER)` in a fresh session: changes no TPM state, and
    /// a wrong ownerAuth is `TPM_RC_BAD_AUTH`, not DA-counted (`after` checks).
    fn owner_proof(&self, fw: &Firmware, owner_auth: &[u8]) -> Result<(), Fail> {
        let session = self.session(fw)?;
        let proof = self.authorized(
            session,
            Request::PolicySecret {
                session,
                owner_auth: Password::new(owner_auth).map_err(codec_fail)?,
            },
        );
        match proof {
            Err(f) if f == (&b"TPM_RC"[..], RC_BAD_AUTH) => Err((b"OWNER_MISMATCH", 0)),
            Err(f) => Err(f),
            // Fail closed: a loaded session that satisfied the owner secret is an authorisation.
            Ok(_) => self.command(Request::FlushContext { session }).map(drop),
        }
    }

    /// `PolicyPCR(13)` with the current value plus `PolicyCommandCode(code)`.
    fn policy(&self, fw: &Firmware, code: u32) -> Result<PolicySession, Fail> {
        let handle = self.session(fw)?;
        self.authorized(handle, Request::PolicyPcr { session: handle, pcr: 13 })?;
        self.authorized(handle, Request::PolicyCommandCode { session: handle, code })?;
        Ok(handle)
    }

    fn read_secret(
        &self,
        session: PolicySession,
        index: NvIndex,
        out: &mut [u8; MAX_NV_DATA],
    ) -> Result<(), Fail> {
        let mut buffer = Wiped([0u8; MAX_COMMAND]);
        let command = encode(Request::NvReadSecret { index, session }, &mut buffer.0)
            .map_err(|_| (b"ENCODE" as &[u8], 0))?;
        let mut response = Wiped([0u8; MAX_RESPONSE]);
        let size = exchange(self.protocol, self.submit, command.bytes(), &mut response.0)
            .inspect_err(|_| self.flush(session))?;
        command
            .decode_secret(&response.0[..size], out)
            .map_err(codec_fail)
            .inspect_err(|_| self.flush(session))
    }

    /// Fail-closed public area: frozen Name and the `NvSpec` fields.
    fn check_public(&self, spec: &NvSpec, name: &[u8; 34]) -> Result<(), Fail> {
        match self.command(Request::NvReadPublicArea { index: index(spec)? })? {
            Response::NvPublicArea(p)
                if p.name == *name
                    && spec.matches(
                        rel05::TPM_ALG_SHA256,
                        p.attributes,
                        p.auth_policy(),
                        p.size,
                    ) =>
            {
                Ok(())
            }
            _ => Err((b"PUBLIC", u64::from(spec.handle))),
        }
    }

    fn property(&self, id: u32) -> Result<u32, Fail> {
        match self.command(Request::Properties { first: id, count: 1 })? {
            Response::Properties {
                count: 1, values, ..
            } if values[0].property == id => Ok(values[0].value),
            _ => Err((b"PROPERTY", u64::from(id))),
        }
    }

    fn da(&self) -> Result<[u32; 3], Fail> {
        Ok([
            self.property(PT_DA[0])?,
            self.property(PT_DA[1])?,
            self.property(PT_DA[2])?,
        ])
    }

    /// Pin only while lockoutAuth is known. A matching policy needs no NV write.
    fn da_parameters(&self, lockout: Option<Password<'_>>) -> Result<(), Fail> {
        if self.da()? == DA_PARAMETERS {
            serial::write(b"LOADER-HAUTH:DAPARAMS:KEPT\n");
            return Ok(());
        }
        // The owner proof does not establish an existing lockoutAuth. Do not
        // spend a lockout attempt on a guess, including after a power cut.
        let lockout = lockout.ok_or((&b"DA_UNVERIFIED"[..], 0))?;
        let [max_tries, recovery_time, lockout_recovery] = DA_PARAMETERS;
        self.command(Request::DictionaryAttackParameters {
            lockout_auth: lockout,
            max_tries,
            recovery_time,
            lockout_recovery,
        })?;
        if self.da()? != DA_PARAMETERS {
            return Err((b"DA_PARAMS", 0));
        }
        serial::write(b"LOADER-HAUTH:DAPARAMS:SET\n");
        Ok(())
    }

    fn pcr13(&self) -> Result<[u8; 32], Fail> {
        match self.command(Request::PcrRead { pcr: 13 })? {
            Response::Pcr { digest, .. } => Ok(digest),
            _ => Err((b"PCR13", 0)),
        }
    }

    /// `HashLogExtendEvent(13, CLOSED)`: firmware hashes the event string in
    /// every active bank and logs it (U2; `after` reads every active bank back).
    fn extend_closed(&self) -> Result<(), Fail> {
        // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
        let extend =
            unsafe { (*self.protocol).hash_log_extend_event }.ok_or((b"TCG2_TABLE" as &[u8], 1))?;
        let mut event = Event {
            size: size_of::<Event>() as u32,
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
                self.protocol,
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

    /// The firmware crypto-agile log must explain PCR 13: no earlier entry for
    /// it, and the last entry is this loader's `EV_IPL` `CLOSED` with one digest
    /// per logged bank (printed; the runner checks them against the banks).
    fn closed_event(&self) -> Result<(), Fail> {
        // SAFETY: Aligned, firmware-owned TCG2 instance; one pointer is copied.
        let get = unsafe { (*self.protocol).get_event_log }.ok_or((b"TCG2_TABLE" as &[u8], 2))?;
        let (mut location, mut last, mut truncated) = (0u64, 0u64, 0u8);
        // SAFETY: Firmware TCG2 call before EBS with valid local outputs.
        let status =
            unsafe { get(self.protocol, LOG_FORMAT_TCG_2, &mut location, &mut last, &mut truncated) };
        if status != efi::Status::SUCCESS {
            return Err((b"EVENTLOG", status.as_usize() as u64));
        }
        if truncated != 0 {
            return Err((b"EVENTLOG_TRUNCATED", 0));
        }
        let before = last
            .checked_sub(location)
            .filter(|len| location != 0 && (1..=MAX_LOG).contains(len))
            .ok_or((b"EVENTLOG_BOUNDS" as &[u8], last))?;
        // SAFETY: Firmware-owned log memory, identity mapped before EBS and not
        // written while the loader parses it; read only, length capped above.
        let before = unsafe { slice::from_raw_parts(location as usize as *const u8, before as usize) };
        let fail = |e: event_log::Error| (b"EVENTLOG_PARSE" as &[u8], e as u64);
        let log = Log::parse(before, rel05::PCR_PHASE).map_err(fail)?;
        let len = log.entry_len(rel05::EVENT_CLOSED.len()).ok_or((b"EVENTLOG_BOUNDS" as &[u8], 0))?;
        // SAFETY: As above, at `EventLogLastEntry`: at most 16 + 8 * 66 + 22
        // bytes, the exact size of the expected entry; any other is refused.
        let entry = unsafe { slice::from_raw_parts(last as usize as *const u8, len) };
        let digests = log
            .last_event(entry, rel05::PCR_PHASE, EV_IPL, rel05::EVENT_CLOSED)
            .map_err(fail)?;
        for (alg, digest) in digests.iter() {
            serial::write(b"LOADER-HAUTH:EVENTLOG:DIGEST:");
            serial::hex(u64::from(alg));
            serial::write(b":");
            serial::bytes_hex(digest);
            serial::write(b"\n");
        }
        if digests.get(ALG_SHA256) != Some(&rel05::DIGEST_CLOSED[..]) {
            return Err((b"EVENTLOG_DIGEST", 0));
        }
        serial::write(b"LOADER-HAUTH:EVENTLOG:CLOSED\n");
        Ok(())
    }
}

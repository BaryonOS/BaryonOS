//! O2 round trip of the `codec` against a disposable local swtpm (TEST only).
//!
//! Usage: `cargo run --example o2_swtpm -- <swtpm binary> <empty state dir>`.
//! Every command is encoded and every response decoded by the crate's codec;
//! the only raw bytes are the swtpm control-channel power cycle. The authValue
//! and sealed data are fixed public TEST bytes and are never printed. Output:
//! one `STEP` line per command with the TPM response code, `CHECK` lines for
//! the asserted outcomes, then `O2:PASS`, or `O2:FAIL:` and exit status 1.
use nieuw_os_tpm_crb::codec::{
    self, refusal, Auth, Error, Name, NvDefinition, NvIndex, ObjectHandle, Password, PolicySession,
    Refusal, Request, Response, Startup, VerifiedTicket, DIGEST, EAO_PUBLIC, MAX_COMMAND,
    MAX_PRIVATE, MAX_SEALED, PAK_PUBLIC, SEALED_PUBLIC,
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};

const AV: [u8; DIGEST] = [0x31; DIGEST];
const WRONG_AV: [u8; DIGEST] = [0x32; DIGEST];
const SECRET: [u8; DIGEST] = [0x53; DIGEST];
const PCRS: u32 = 1 << 7 | 1 << 13;
// TEST indices for B's lockout question (#1060): empty authValue, ordinary,
// AUTHREAD | AUTHWRITE, NO_DA clear and set.
const IDX_DA: u32 = 0x0100_B3D0;
const IDX_NODA: u32 = 0x0100_B3D1;
const NV_ATTRIBUTES: u32 = 1 << 2 | 1 << 18;
const NO_DA: u32 = 1 << 25;
const RC_RETRY: u32 = 0x922;
const RC_INITIALIZE: u32 = 0x100;
const MAX_WRONG: usize = 40;
// O2 recovery (#1060): the epoch counter and a digest to sign. The PAK's
// TEST authValue is drawn per run (`pak_av`).
const IDX_EPOCH: u32 = 0x0100_B3D2;
const SIGNED: [u8; DIGEST] = [0x44; DIGEST];
const CC_NV_INCREMENT: u32 = 0x134;
const RC_NV_UNINITIALIZED: u32 = 0x14a;

type Step<T> = Result<T, String>;

struct Tpm {
    data: UnixStream,
    ctrl: UnixStream,
    child: Child,
}

impl Drop for Tpm {
    /// swtpm control-channel CMD_SHUTDOWN: a sandbox may refuse signals, and
    /// a refused kill would leave `wait` blocked.
    fn drop(&mut self) {
        let mut result = [0u8; 4];
        let stopped =
            self.ctrl.write_all(&[0, 0, 0, 3]).is_ok() && self.ctrl.read_exact(&mut result).is_ok();
        if !stopped {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn connect(path: &Path) -> Step<UnixStream> {
    let start = Instant::now();
    loop {
        match UnixStream::connect(path) {
            Ok(s) => {
                s.set_read_timeout(Some(Duration::from_secs(10)))
                    .map_err(|e| e.to_string())?;
                return Ok(s);
            }
            Err(_) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            Err(e) => return Err(format!("connect: {e}")),
        }
    }
}

impl Tpm {
    fn start(binary: &str, dir: &Path) -> Step<Self> {
        std::fs::create_dir_all(dir.join("state")).map_err(|e| e.to_string())?;
        let mut child = Command::new(binary)
            .current_dir(dir)
            .args([
                "socket",
                "--tpm2",
                "--tpmstate",
                "dir=state",
                "--server",
                "type=unixio,path=o2.sock",
                "--ctrl",
                "type=unixio,path=o2-ctrl.sock,mode=0600",
                "--flags",
                "not-need-init,startup-clear",
            ])
            .spawn()
            .map_err(|e| format!("swtpm: {e}"))?;
        let sockets = connect(&dir.join("o2.sock"))
            .and_then(|data| Ok((data, connect(&dir.join("o2-ctrl.sock"))?)));
        let (data, ctrl) = match sockets {
            Ok(s) => s,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        Ok(Self { data, ctrl, child })
    }

    /// Raw response to one command, resent on TPM_RC_RETRY (libtpms answers
    /// the first DA-checked authorization after Startup that way).
    fn submit(&mut self, command: &[u8]) -> Step<Vec<u8>> {
        for _ in 0..3 {
            self.data.write_all(command).map_err(|e| e.to_string())?;
            let mut response = vec![0u8; 10];
            self.data
                .read_exact(&mut response)
                .map_err(|e| e.to_string())?;
            let size = u32::from_be_bytes(response[2..6].try_into().unwrap()) as usize;
            if !(10..=4096).contains(&size) {
                return Err(format!("response size {size}"));
            }
            response.resize(size, 0);
            self.data
                .read_exact(&mut response[10..])
                .map_err(|e| e.to_string())?;
            if rc(&response) != RC_RETRY {
                return Ok(response);
            }
        }
        Err("TPM_RC_RETRY three times".into())
    }

    /// Encode `request`, submit it, print a STEP line and hand the command
    /// and raw response to `decode`.
    fn run<T>(
        &mut self,
        name: &str,
        request: Request<'_>,
        decode: impl FnOnce(&codec::Command<'_>, &[u8]) -> Result<T, Error>,
    ) -> Step<Result<T, Error>> {
        let mut buf = [0u8; MAX_COMMAND];
        let command = codec::encode(request, &mut buf).map_err(|e| format!("{name}: {e:?}"))?;
        let response = self.submit(command.bytes())?;
        let out = decode(&command, &response);
        println!(
            "STEP {name} cmd={}B rsp={}B rc=0x{:03X} decode={}",
            command.bytes().len(),
            response.len(),
            rc(&response),
            match &out {
                Ok(_) => "ok".to_string(),
                Err(e) => format!("{e:?}"),
            }
        );
        buf.fill(0);
        // Diagnostics only: never for Unseal, whose response carries the secret.
        if out.is_err() && !name.starts_with("Unseal") && std::env::var_os("O2_DUMP").is_some() {
            let hex: String = response.iter().map(|b| format!("{b:02x}")).collect();
            eprintln!("DUMP {name} {hex}");
        }
        Ok(out)
    }

    fn ok(&mut self, name: &str, request: Request<'_>) -> Step<Response> {
        self.run(name, request, |c, r| c.decode(r))?
            .map_err(|e| format!("{name}: {e:?}"))
    }

    /// An orderly restart: `TPM2_Shutdown(Clear)`, which a newer swtpm would send
    /// itself, CMD_INIT on the control channel, then `TPM2_Startup(Clear)`.
    fn power_cycle(&mut self) -> Step<()> {
        let shutdown = Request::Shutdown(Startup::Clear);
        self.run("Shutdown(Clear)", shutdown, |c, r| c.decode(r))?
            .map_err(|e| format!("Shutdown: {e:?}"))?;
        self.ctrl
            .write_all(&[0, 0, 0, 2, 0, 0, 0, 0])
            .map_err(|e| e.to_string())?;
        let mut result = [0u8; 4];
        self.ctrl
            .read_exact(&mut result)
            .map_err(|e| e.to_string())?;
        if result != [0; 4] {
            return Err(format!("CMD_INIT result {result:?}"));
        }
        let startup = Request::Startup(Startup::Clear);
        match self.run("Startup(Clear)", startup, |c, r| c.decode(r))? {
            Ok(_) | Err(Error::Tpm(RC_INITIALIZE)) => Ok(()),
            Err(e) => Err(format!("Startup: {e:?}")),
        }
    }

    fn policy_session(&mut self, name: &str, trial: bool) -> Step<PolicySession> {
        let nonce = [0x4e; 32];
        let request = if trial {
            Request::StartTrialSession {
                nonce_caller: &nonce,
            }
        } else {
            Request::StartPolicySession {
                nonce_caller: &nonce,
            }
        };
        match self.ok(name, request)? {
            Response::Session { handle, .. } => Ok(handle),
            other => Err(format!("{name}: {other:?}")),
        }
    }

    /// PolicyPCR {7,13} (current values), the `assertion`,
    /// then PolicyOR if `or` is given. Returns the first TPM refusal, if any.
    fn policy_steps(
        &mut self,
        session: PolicySession,
        assertion: Assertion,
        or: Option<&[[u8; DIGEST]]>,
    ) -> Step<Result<(), Error>> {
        let pcr = Request::PolicyPcrSet {
            session,
            pcrs: PCRS,
            digest: None,
        };
        let auth = match assertion {
            Assertion::PolicyPassword => ("PolicyPassword", Request::PolicyPassword { session }),
            Assertion::PolicyAuthValue => ("PolicyAuthValue", Request::PolicyAuthValue { session }),
        };
        let mut steps = vec![("PolicyPCR{7,13}", pcr), auth];
        if let Some(branches) = or {
            steps.push(("PolicyOR", Request::PolicyOr { session, branches }));
        }
        for (name, request) in steps {
            if let Err(e) = self.run(name, request, |c, r| c.decode(r))? {
                return Ok(Err(e));
            }
        }
        Ok(Ok(()))
    }

    /// Trial policyDigest of `policy_steps`.
    fn trial(&mut self, assertion: Assertion, or: Option<&[[u8; DIGEST]]>) -> Step<[u8; DIGEST]> {
        let s = self.policy_session("StartAuthSession(trial)", true)?;
        self.policy_steps(s, assertion, or)?
            .map_err(|e| format!("trial policy: {e:?}"))?;
        let digest = match self.ok("PolicyGetDigest", Request::PolicyGetDigest { session: s })? {
            Response::PolicyDigest(d) => d,
            other => return Err(format!("PolicyGetDigest: {other:?}")),
        };
        self.ok("FlushContext(trial)", Request::FlushContext { session: s })?;
        Ok(digest)
    }

    fn create_srk(&mut self) -> Step<(ObjectHandle, [u8; 34])> {
        match self.ok(
            "CreatePrimary(SRK)",
            Request::CreateSrk { owner_auth: pw() },
        )? {
            Response::Object { handle, name } => Ok((handle, name)),
            other => Err(format!("CreatePrimary: {other:?}")),
        }
    }

    fn load(
        &mut self,
        name: &str,
        parent: ObjectHandle,
        private: &[u8],
        public: &[u8; SEALED_PUBLIC],
    ) -> Step<Result<ObjectHandle, Error>> {
        let request = Request::LoadSealed {
            parent,
            private,
            public,
        };
        let out = self.run(name, request, |c, r| c.decode(r))?;
        Ok(out.and_then(|r| match r {
            Response::Object { handle, .. } => Ok(handle),
            _ => Err(Error::Protocol),
        }))
    }

    /// Policy session (PolicyPassword branch) and Unseal; the session is
    /// flushed when any step fails. Unsealed bytes are compared and wiped.
    fn unseal(
        &mut self,
        name: &str,
        item: ObjectHandle,
        auth_value: &[u8; DIGEST],
        branches: Option<&[[u8; DIGEST]]>,
    ) -> Step<Result<(), Error>> {
        self.unseal_with(name, item, auth_value, |tpm, session| {
            tpm.policy_steps(session, Assertion::PolicyPassword, branches)
        })
    }

    fn unseal_with(
        &mut self,
        name: &str,
        item: ObjectHandle,
        auth_value: &[u8; DIGEST],
        steps: impl FnOnce(&mut Self, PolicySession) -> Step<Result<(), Error>>,
    ) -> Step<Result<(), Error>> {
        let session = self.policy_session("StartAuthSession(policy)", false)?;
        let mut plain = [0u8; MAX_SEALED];
        let out = steps(self, session).and_then(|result| match result {
            Err(e) => Ok(Err(e)),
            Ok(()) => {
                let request = Request::Unseal {
                    item,
                    session,
                    auth_value,
                };
                self.run(name, request, |c, r| c.decode_unsealed(r, &mut plain))
            }
        });
        finish_unseal(name, &mut plain, out, || {
            self.ok("FlushContext(policy)", Request::FlushContext { session })
                .map(drop)
        })
    }
}

/// A successful Unseal consumes the session, even if the fixture differs.
/// A transport error leaves the session state unknown. Attempt cleanup once.
fn finish_unseal(
    name: &str,
    plain: &mut [u8; MAX_SEALED],
    out: Step<Result<usize, Error>>,
    flush: impl FnOnce() -> Step<()>,
) -> Step<Result<(), Error>> {
    let matches = matches!(out, Ok(Ok(n)) if plain.get(..n) == Some(SECRET.as_slice()));
    plain.fill(0);
    match out {
        Ok(Ok(_)) if matches => Ok(Ok(())),
        Ok(Ok(_)) => Err(format!("{name}: unsealed data differs")),
        Ok(Err(e)) => {
            // A failed flush must never satisfy an expected-refusal check.
            if let Err(cleanup) = flush() {
                let cause = match e {
                    Error::Tpm(rc) => format!("refused rc=0x{rc:03X} class={:?}", refusal(rc)),
                    other => format!("{other:?}"),
                };
                return Err(format!("{name}: {cause}, flush: {cleanup}"));
            }
            Ok(Err(e))
        }
        Err(e) => {
            if let Err(cleanup) = flush() {
                return Err(format!("{e}, flush: {cleanup}"));
            }
            Err(e)
        }
    }
}

/// Which authValue assertion a policy uses; both yield the same digest.
#[derive(Clone, Copy)]
enum Assertion {
    PolicyAuthValue,
    PolicyPassword,
}

fn pw() -> Password<'static> {
    Password::new(&[]).unwrap()
}

fn rc(response: &[u8]) -> u32 {
    u32::from_be_bytes(response[6..10].try_into().unwrap())
}

fn expect_refusal<T>(what: &str, out: Result<T, Error>, want: Refusal) -> Step<u32> {
    match out {
        Err(Error::Tpm(rc)) if refusal(rc) == want => {
            println!("CHECK {what} refused rc=0x{rc:03X} class={want:?}");
            Ok(rc)
        }
        Err(e) => Err(format!("{what}: {e:?}, wanted {want:?}")),
        Ok(_) => Err(format!("{what}: accepted, wanted {want:?}")),
    }
}

fn nv_setup(tpm: &mut Tpm) -> Step<()> {
    for (index, attributes) in [(IDX_DA, NV_ATTRIBUTES), (IDX_NODA, NV_ATTRIBUTES | NO_DA)] {
        let index = NvIndex::new(index).unwrap();
        let public = NvDefinition {
            index,
            attributes,
            auth_policy: None,
            size: 8,
        };
        let define = Request::NvDefineSpace {
            owner_auth: pw(),
            public,
        };
        tpm.ok("NV_DefineSpace", define)?;
        let write = Request::NvWrite {
            index,
            auth: Auth::Password(pw()),
            data: &[7; 8],
            offset: 0,
        };
        tpm.ok("NV_Write", write)?;
    }
    Ok(())
}

fn nv_read_rc(tpm: &mut Tpm, index: u32) -> Step<u32> {
    let request = Request::NvRead {
        index: NvIndex::new(index).unwrap(),
        auth: pw(),
        size: 8,
        offset: 0,
    };
    match tpm.run("NV_Read", request, |c, r| c.decode(r))? {
        Ok(_) => Ok(0),
        Err(Error::Tpm(rc)) => Ok(rc),
        Err(e) => Err(format!("NV_Read: {e:?}")),
    }
}

/// 32 bytes from the OS RNG.
fn random() -> [u8; DIGEST] {
    let mut v = [0; DIGEST];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut v))
        .expect("/dev/urandom");
    v
}
fn pak_av() -> &'static [u8; DIGEST] {
    static AV: std::sync::OnceLock<[u8; DIGEST]> = std::sync::OnceLock::new();
    AV.get_or_init(random)
}
fn pak_pw() -> Password<'static> {
    Password::new(pak_av()).unwrap()
}
fn eao_av() -> &'static [u8; DIGEST] {
    static AV: std::sync::OnceLock<[u8; DIGEST]> = std::sync::OnceLock::new();
    AV.get_or_init(random)
}
/// B #1060 @797ac0c4: the epoch write policy is PolicySecret(EAO) followed
/// by PolicyCommandCode(NV_Increment).
fn increment_policy(tpm: &mut Tpm, session: PolicySession, eao: ObjectHandle) -> Step<()> {
    let secret = Request::PolicySecretObject {
        session,
        key: eao,
        auth: Password::new(eao_av()).unwrap(),
    };
    tpm.ok("PolicySecret(EAO)", secret)?;
    policy_command_code(tpm, session)
}
/// Create and Load of the epoch authority object; also returns the stored
/// blobs for a later reload.
type EaoBlobs = (Vec<u8>, [u8; EAO_PUBLIC]);
fn eao(tpm: &mut Tpm, srk: ObjectHandle) -> Step<(ObjectHandle, EaoBlobs)> {
    let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; EAO_PUBLIC]);
    let create = Request::CreateEao {
        parent: srk,
        auth_value: Password::new(eao_av()).unwrap(),
    };
    let len = tpm
        .run("Create(EAO)", create, |c, r| {
            c.decode_eao(r, &mut private, &mut public)
        })?
        .map_err(|e| format!("Create(EAO): {e:?}"))?;
    println!("CHECK Create(EAO) with data 0x00 accepted: {len} B private area, template echoed");
    let blobs = (private[..len].to_vec(), public);
    Ok((load_eao(tpm, srk, &blobs)?, blobs))
}
fn load_eao(tpm: &mut Tpm, srk: ObjectHandle, blobs: &EaoBlobs) -> Step<ObjectHandle> {
    let load = Request::LoadEao {
        parent: srk,
        private: &blobs.0,
        public: &blobs.1,
    };
    match tpm.ok("Load(EAO)", load)? {
        Response::Object { handle, .. } => Ok(handle),
        other => Err(format!("Load(EAO): {other:?}")),
    }
}
/// B's policyRef: "baryon-o2-u" followed by the generation, u32 LE.
fn approval_ref(generation: u32) -> [u8; 15] {
    let mut r = [0; 15];
    r[..11].copy_from_slice(b"baryon-o2-u");
    r[11..].copy_from_slice(&generation.to_le_bytes());
    r
}
/// PolicyGetDigest of a trial session, then its flush.
fn trial_digest(tpm: &mut Tpm, session: PolicySession) -> Step<[u8; DIGEST]> {
    let digest = match tpm.ok("PolicyGetDigest", Request::PolicyGetDigest { session })? {
        Response::PolicyDigest(d) => d,
        other => return Err(format!("PolicyGetDigest: {other:?}")),
    };
    tpm.ok("FlushContext(trial)", Request::FlushContext { session })?;
    Ok(digest)
}
/// The PAK-approved part of the O2 policy: PolicyPCR {7,13}, then PolicyNV
/// (epoch <= `bound`). Returns the first TPM refusal, if any.
fn approved_steps(tpm: &mut Tpm, session: PolicySession, bound: u64) -> Step<Result<(), Error>> {
    let pcr = Request::PolicyPcrSet {
        session,
        pcrs: PCRS,
        digest: None,
    };
    let nv = Request::PolicyNvCounterAtMost {
        session,
        index: NvIndex::new(IDX_EPOCH).unwrap(),
        bound,
    };
    for (name, request) in [("PolicyPCR{7,13}", pcr), ("PolicyNV(epoch <= bound)", nv)] {
        if let Err(e) = tpm.run(name, request, |c, r| c.decode(r))? {
            return Ok(Err(e));
        }
    }
    Ok(Ok(()))
}
/// A PAK approval: approvedPolicy, policyRef, the PAK name and the ticket.
struct Approval {
    policy: [u8; DIGEST],
    reference: [u8; 15],
    key: Name,
    ticket: VerifiedTicket,
}
/// The full O2 policy (#1060): the approved steps, PolicyAuthorize with the
/// approval, then PolicyPassword (same digest as PolicyAuthValue).
fn authorized_steps(
    tpm: &mut Tpm,
    session: PolicySession,
    bound: u64,
    approval: &Approval,
) -> Step<Result<(), Error>> {
    if let Err(e) = approved_steps(tpm, session, bound)? {
        return Ok(Err(e));
    }
    let authorize = Request::PolicyAuthorize {
        session,
        approved_policy: &approval.policy,
        policy_ref: &approval.reference,
        key_sign: &approval.key,
        ticket: &approval.ticket,
    };
    if let Err(e) = tpm.run("PolicyAuthorize(PAK approval)", authorize, |c, r| {
        c.decode(r)
    })? {
        return Ok(Err(e));
    }
    tpm.run(
        "PolicyPassword",
        Request::PolicyPassword { session },
        |c, r| c.decode(r),
    )
    .map(|out| out.map(drop))
}
/// Unseal of `item` through `authorized_steps`; the session is flushed when a
/// step fails, and the unsealed bytes are compared and wiped.
fn authorized_unseal(
    tpm: &mut Tpm,
    name: &str,
    item: ObjectHandle,
    bound: u64,
    approval: &Approval,
) -> Step<Result<(), Error>> {
    tpm.unseal_with(name, item, &AV, |tpm, session| {
        authorized_steps(tpm, session, bound, approval)
    })
}
/// PolicyNV (8 B value <= `bound`) in a fresh policy session, flushed either
/// way. Returns 0 or the TPM response code.
fn policy_nv(tpm: &mut Tpm, name: &str, index: u32, bound: u64) -> Step<u32> {
    let session = tpm.policy_session("StartAuthSession(policy)", false)?;
    let request = Request::PolicyNvCounterAtMost {
        session,
        index: NvIndex::new(index).unwrap(),
        bound,
    };
    let rc = match tpm.run(name, request, |c, r| c.decode(r))? {
        Ok(_) => 0,
        Err(Error::Tpm(rc)) => rc,
        Err(e) => return Err(format!("{name}: {e:?}")),
    };
    tpm.ok("FlushContext(policy)", Request::FlushContext { session })?;
    Ok(rc)
}
fn policy_command_code(tpm: &mut Tpm, session: PolicySession) -> Step<()> {
    let request = Request::PolicyCommandCode {
        session,
        code: CC_NV_INCREMENT,
    };
    tpm.ok("PolicyCommandCode(NV_Increment)", request).map(drop)
}
/// Recovery commands of #1060 c7583190128 against the loaded SRK: the epoch
/// counter with PolicyNV, the PAK with Sign, VerifySignature, PolicySecret
/// and a refused PolicyAuthorize. Returns the loaded PAK.
fn recovery(tpm: &mut Tpm, srk: ObjectHandle) -> Step<ObjectHandle> {
    let (eao, eao_blobs) = eao(tpm, srk)?;
    let s = tpm.policy_session("StartAuthSession(trial)", true)?;
    increment_policy(tpm, s, eao)?;
    let increment = match tpm.ok("PolicyGetDigest", Request::PolicyGetDigest { session: s })? {
        Response::PolicyDigest(d) => d,
        other => return Err(format!("PolicyGetDigest: {other:?}")),
    };
    tpm.ok("FlushContext(trial)", Request::FlushContext { session: s })?;
    let epoch = NvIndex::new(IDX_EPOCH).unwrap();
    let define = Request::NvDefineEpoch {
        index: epoch,
        auth_policy: &increment,
    };
    tpm.ok("NV_DefineSpace(epoch)", define)?;
    let rc = policy_nv(tpm, "PolicyNV(epoch, unwritten)", IDX_EPOCH, 1)?;
    if rc != RC_NV_UNINITIALIZED {
        return Err(format!("PolicyNV on an unwritten epoch: rc 0x{rc:03X}"));
    }
    println!("CHECK PolicyNV on the unwritten epoch refused rc=0x{rc:03X}");
    // Without PolicySecret(EAO) the policy digest differs: refused.
    let s = tpm.policy_session("StartAuthSession(policy)", false)?;
    policy_command_code(tpm, s)?;
    let increment = Request::NvIncrement {
        index: epoch,
        auth: Auth::Policy(s),
    };
    match tpm.run("NV_Increment(epoch, no PolicySecret)", increment, |c, r| {
        c.decode(r)
    })? {
        Err(Error::Tpm(rc)) => {
            println!("CHECK NV_Increment without PolicySecret(EAO) refused rc=0x{rc:03X}")
        }
        other => return Err(format!("NV_Increment without PolicySecret: {other:?}")),
    }
    tpm.ok("FlushContext(policy)", Request::FlushContext { session: s })?;
    let s = tpm.policy_session("StartAuthSession(policy)", false)?;
    increment_policy(tpm, s, eao)?;
    let increment = Request::NvIncrement {
        index: epoch,
        auth: Auth::Policy(s),
    };
    tpm.ok("NV_Increment(epoch)", increment)?;
    println!("CHECK NV_Increment under PolicySecret(EAO) + PolicyCommandCode accepted");
    // A wrong EAO authValue fails PolicySecret; the EAO is noDA, so
    // TPM_RC_BAD_AUTH, not counted towards lockout. The epoch must not move.
    let read = Request::NvReadCounter {
        index: epoch,
        auth: pw(),
    };
    let before = match tpm.ok("NV_Read(epoch, before wrong authValue)", read)? {
        Response::Counter(v) if v > 0 => v,
        other => return Err(format!("epoch read: {other:?}")),
    };
    let wrong = random();
    assert_ne!(&wrong, eao_av());
    let s = tpm.policy_session("StartAuthSession(policy)", false)?;
    let secret = Request::PolicySecretObject {
        session: s,
        key: eao,
        auth: Password::new(&wrong).unwrap(),
    };
    match tpm.run("PolicySecret(EAO, wrong authValue)", secret, |c, r| {
        c.decode(r)
    })? {
        Err(Error::Tpm(rc)) if rc & 0x8bf == 0x8a2 => {
            println!("CHECK PolicySecret(EAO) with a wrong authValue refused rc=0x{rc:03X} TPM_RC_BAD_AUTH")
        }
        other => return Err(format!("PolicySecret(EAO, wrong authValue): {other:?}")),
    }
    tpm.ok("FlushContext(policy)", Request::FlushContext { session: s })?;
    tpm.ok("FlushContext(EAO)", Request::FlushObject { handle: eao })?;
    let read = Request::NvReadCounter {
        index: epoch,
        auth: pw(),
    };
    let value = match tpm.ok("NV_Read(epoch)", read)? {
        Response::Counter(v) if v > 0 => v,
        other => return Err(format!("epoch read: {other:?}")),
    };
    if value != before {
        return Err(format!(
            "epoch moved after a wrong EAO authValue: {before} -> {value}"
        ));
    }
    println!("CHECK epoch unchanged after a wrong EAO authValue ({value})");
    if policy_nv(tpm, "PolicyNV(epoch <= value)", IDX_EPOCH, value)? != 0 {
        return Err("PolicyNV at the epoch value refused".into());
    }
    let rc = policy_nv(tpm, "PolicyNV(epoch <= value - 1)", IDX_EPOCH, value - 1)?;
    if rc == 0 {
        return Err("PolicyNV below the epoch value accepted".into());
    }
    println!("CHECK PolicyNV epoch <= value passes, <= value - 1 refused rc=0x{rc:03X}");
    let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; PAK_PUBLIC]);
    let create = Request::CreatePak {
        parent: srk,
        auth_value: pak_pw(),
    };
    let len = tpm
        .run("Create(PAK)", create, |c, r| {
            c.decode_pak(r, &mut private, &mut public)
        })?
        .map_err(|e| format!("Create(PAK): {e:?}"))?;
    println!("CHECK Create(PAK) returned a {len} B private area and the HMAC public area");
    let load = Request::LoadPak {
        parent: srk,
        private: &private[..len],
        public: &public,
    };
    let (pak, name) = match tpm.ok("Load(PAK)", load)? {
        Response::Object { handle, name } => {
            (handle, Name::new(name).map_err(|e| format!("{e:?}"))?)
        }
        other => return Err(format!("Load(PAK): {other:?}")),
    };
    let sign = Request::Sign {
        key: pak,
        auth: pak_pw(),
        digest: &SIGNED,
    };
    let signature = match tpm.ok("Sign(PAK)", sign)? {
        Response::Signature(s) => s,
        other => return Err(format!("Sign: {other:?}")),
    };
    let verify = Request::VerifySignature {
        key: pak,
        digest: &SIGNED,
        signature: &signature,
    };
    let ticket = match tpm.ok("VerifySignature", verify)? {
        Response::Verified(t) => t,
        other => return Err(format!("VerifySignature: {other:?}")),
    };
    println!(
        "CHECK VerifySignature returned a ticket, hierarchy 0x{:08X}",
        ticket.hierarchy()
    );
    let other = [0x45; DIGEST];
    let verify = Request::VerifySignature {
        key: pak,
        digest: &other,
        signature: &signature,
    };
    match tpm.run("VerifySignature(other digest)", verify, |c, r| c.decode(r))? {
        Err(Error::Tpm(rc)) => {
            println!("CHECK signature over another digest refused rc=0x{rc:03X}")
        }
        other => return Err(format!("VerifySignature(other digest): {other:?}")),
    }
    // Match the fresh session's zero policy digest first. Only the ticket
    // (parameter 4) covers SIGNED instead of H(approvedPolicy || policyRef).
    let s = tpm.policy_session("StartAuthSession(policy)", false)?;
    let policy_ref = *b"baryon-o2-u\x01\x00\x00\x00";
    let authorize = Request::PolicyAuthorize {
        session: s,
        approved_policy: &[0; DIGEST],
        policy_ref: &policy_ref,
        key_sign: &name,
        ticket: &ticket,
    };
    match tpm.run(
        "PolicyAuthorize(ticket for another digest)",
        authorize,
        |c, r| c.decode(r),
    )? {
        Err(Error::Tpm(rc @ 0x4C4)) => {
            println!("CHECK PolicyAuthorize with a mismatched ticket refused rc=0x{rc:03X}")
        }
        other => return Err(format!("PolicyAuthorize: {other:?}")),
    }
    tpm.ok("FlushContext(policy)", Request::FlushContext { session: s })?;
    let wrong = random();
    assert_ne!(&wrong, pak_av());
    let sign = Request::Sign {
        key: pak,
        auth: Password::new(&wrong).unwrap(),
        digest: &SIGNED,
    };
    // An object without DA protection answers TPM_RC_BAD_AUTH, not AUTH_FAIL.
    match tpm.run("Sign(wrong PAK authValue)", sign, |c, r| c.decode(r))? {
        Err(Error::Tpm(rc)) if rc & 0x8bf == 0x8a2 => {
            println!("CHECK wrong PAK authValue (noDA) refused rc=0x{rc:03X} TPM_RC_BAD_AUTH")
        }
        other => return Err(format!("Sign(wrong PAK authValue): {other:?}")),
    }
    // Positive chain (#1060): the PAK signs aHash = SHA-256(approvedPolicy ||
    // policyRef), host-hashed as in the auth service; the sealed object's
    // authPolicy is PolicyAuthorize(PAK, policyRef) then PolicyPassword.
    let s = tpm.policy_session("StartAuthSession(trial)", true)?;
    approved_steps(tpm, s, value)?.map_err(|e| format!("trial approved: {e:?}"))?;
    let approved = trial_digest(tpm, s)?;
    let reference = approval_ref(1);
    let a_hash: [u8; DIGEST] = Sha256::new()
        .chain_update(approved)
        .chain_update(reference)
        .finalize()
        .into();
    let sign = Request::Sign {
        key: pak,
        auth: pak_pw(),
        digest: &a_hash,
    };
    let signature = match tpm.ok("Sign(aHash)", sign)? {
        Response::Signature(s) => s,
        other => return Err(format!("Sign(aHash): {other:?}")),
    };
    let verify = Request::VerifySignature {
        key: pak,
        digest: &a_hash,
        signature: &signature,
    };
    let ticket = match tpm.ok("VerifySignature(aHash)", verify)? {
        Response::Verified(t) => t,
        other => return Err(format!("VerifySignature(aHash): {other:?}")),
    };
    let approval = Approval {
        policy: approved,
        reference,
        key: name,
        ticket,
    };
    let s = tpm.policy_session("StartAuthSession(trial)", true)?;
    authorized_steps(tpm, s, value, &approval)?.map_err(|e| format!("trial authorized: {e:?}"))?;
    let auth_policy = trial_digest(tpm, s)?;
    // swtpm holds three transient objects (SRK, the O2 item and one more)
    // and Create needs a free one.
    tpm.ok("FlushContext(PAK)", Request::FlushObject { handle: pak })?;
    // Another key with the same template and authValue: the TPM drew its bits.
    let (mut other_private, mut other_public) = ([0u8; MAX_PRIVATE], [0u8; PAK_PUBLIC]);
    let create = Request::CreatePak {
        parent: srk,
        auth_value: pak_pw(),
    };
    let n = tpm
        .run("Create(other PAK)", create, |c, r| {
            c.decode_pak(r, &mut other_private, &mut other_public)
        })?
        .map_err(|e| format!("Create(other PAK): {e:?}"))?;
    let load = Request::LoadPak {
        parent: srk,
        private: &other_private[..n],
        public: &other_public,
    };
    let foreign = match tpm.ok("Load(other PAK)", load)? {
        Response::Object { handle, .. } => handle,
        other => return Err(format!("Load(other PAK): {other:?}")),
    };
    let verify = Request::VerifySignature {
        key: foreign,
        digest: &a_hash,
        signature: &signature,
    };
    match tpm.run("VerifySignature(other PAK)", verify, |c, r| c.decode(r))? {
        Err(Error::Tpm(rc)) => {
            println!("CHECK another key does not accept the signature rc=0x{rc:03X}")
        }
        other => return Err(format!("VerifySignature(other PAK): {other:?}")),
    }
    tpm.ok(
        "FlushContext(other PAK)",
        Request::FlushObject { handle: foreign },
    )?;
    // The private area of one key with the public area of the other.
    let load = Request::LoadPak {
        parent: srk,
        private: &other_private[..n],
        public: &public,
    };
    match tpm.run("Load(mixed PAK)", load, |c, r| c.decode(r))? {
        Err(Error::Tpm(rc)) => println!("CHECK a mixed PAK does not load rc=0x{rc:03X}"),
        other => return Err(format!("Load(mixed PAK): {other:?}")),
    }
    let (mut sealed_private, mut sealed_public) = ([0u8; MAX_PRIVATE], [0u8; SEALED_PUBLIC]);
    let create = Request::CreateSealed {
        parent: srk,
        auth_value: &AV,
        auth_policy: &auth_policy,
        data: &SECRET,
    };
    let n = tpm
        .run("Create(authorized sealed)", create, |c, r| {
            c.decode_create(r, &mut sealed_private, &mut sealed_public)
        })?
        .map_err(|e| format!("Create(authorized sealed): {e:?}"))?;
    let load_sealed = |tpm: &mut Tpm| -> Step<ObjectHandle> {
        tpm.load(
            "Load(authorized sealed)",
            srk,
            &sealed_private[..n],
            &sealed_public,
        )?
        .map_err(|e| format!("Load(authorized sealed): {e:?}"))
    };
    let item = load_sealed(tpm)?;
    authorized_unseal(tpm, "Unseal(authorized)", item, value, &approval)?
        .map_err(|e| format!("Unseal(authorized): {e:?}"))?;
    println!("CHECK PolicyPCR + PolicyNV + PolicyAuthorize(PAK over host aHash) + PolicyPassword unsealed the data");
    tpm.ok(
        "FlushContext(authorized sealed)",
        Request::FlushObject { handle: item },
    )?;
    let eao = load_eao(tpm, srk, &eao_blobs)?;
    let s = tpm.policy_session("StartAuthSession(policy)", false)?;
    increment_policy(tpm, s, eao)?;
    let increment = Request::NvIncrement {
        index: epoch,
        auth: Auth::Policy(s),
    };
    tpm.ok("NV_Increment(epoch past the bound)", increment)?;
    tpm.ok("FlushContext(EAO)", Request::FlushObject { handle: eao })?;
    let item = load_sealed(tpm)?;
    match authorized_unseal(
        tpm,
        "Unseal(authorized, epoch past bound)",
        item,
        value,
        &approval,
    )? {
        Err(Error::Tpm(rc)) => {
            println!("CHECK the same approval after one more epoch increment refused rc=0x{rc:03X}")
        }
        other => return Err(format!("approval past the epoch bound: {other:?}")),
    }
    tpm.ok(
        "FlushContext(authorized sealed)",
        Request::FlushObject { handle: item },
    )?;
    let load = Request::LoadPak {
        parent: srk,
        private: &private[..len],
        public: &public,
    };
    let pak = match tpm.ok("Load(PAK) again", load)? {
        Response::Object { handle, .. } => handle,
        other => return Err(format!("Load(PAK) again: {other:?}")),
    };
    Ok(pak)
}
fn extend13(tpm: &mut Tpm, fill: u8) -> Step<()> {
    let request = Request::PcrExtend {
        pcr: 13,
        auth: pw(),
        digest: &[fill; DIGEST],
    };
    tpm.ok("PCR_Extend(13)", request).map(drop)
}

fn o2(tpm: &mut Tpm) -> Step<()> {
    let (srk, srk_name) = tpm.create_srk()?;
    nv_setup(tpm)?;
    // PCR 13 at its reset value stands for the "open" state.
    let open = tpm.trial(Assertion::PolicyAuthValue, None)?;
    if tpm.trial(Assertion::PolicyPassword, None)? != open {
        return Err("PolicyPassword digest differs from PolicyAuthValue".into());
    }
    println!("CHECK PolicyPassword digest equals PolicyAuthValue digest");
    extend13(tpm, 0xc1)?;
    let closed = tpm.trial(Assertion::PolicyAuthValue, None)?;
    let branches = [closed, open];
    let policy = tpm.trial(Assertion::PolicyAuthValue, Some(&branches))?;
    let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; SEALED_PUBLIC]);
    let request = Request::CreateSealed {
        parent: srk,
        auth_value: &AV,
        auth_policy: &policy,
        data: &SECRET,
    };
    let len = tpm
        .run("Create(sealed)", request, |c, r| {
            c.decode_create(r, &mut private, &mut public)
        })?
        .map_err(|e| format!("Create: {e:?}"))?;
    let private = &private[..len];
    println!("CHECK Create returned a {len} B private area and the sent template");
    let item = tpm
        .load("Load(sealed)", srk, private, &public)?
        .map_err(|e| format!("Load: {e:?}"))?;
    tpm.unseal("Unseal(closed)", item, &AV, Some(&branches))?
        .map_err(|e| format!("Unseal closed: {e:?}"))?;
    println!("CHECK Unseal in the closed state returned the sealed data");
    // A session without PolicyOR holds a branch digest, not the authPolicy.
    let no_or = tpm.unseal("Unseal(policy without PolicyOR)", item, &AV, None)?;
    expect_refusal(
        "policy digest differs from authPolicy",
        no_or,
        Refusal::PolicyFail,
    )?;
    let wrong = tpm.unseal("Unseal(wrong authValue)", item, &WRONG_AV, Some(&branches))?;
    expect_refusal("wrong authValue", wrong, Refusal::AuthFail)?;
    let mut tampered = private.to_vec();
    *tampered.last_mut().unwrap() ^= 1;
    let loaded = tpm.load("Load(tampered)", srk, &tampered, &public)?;
    expect_refusal("tampered private area", loaded, Refusal::Integrity)?;
    extend13(tpm, 0xc2)?;
    match tpm.unseal("Unseal(neither state)", item, &AV, Some(&branches))? {
        Err(Error::Tpm(rc)) => println!("CHECK neither PCR state refused rc=0x{rc:03X}"),
        other => return Err(format!("neither state: {other:?}")),
    }
    // TPM Reset: PCR 13 back to its reset value (open), transient objects gone.
    tpm.power_cycle()?;
    let (srk, name_again) = tpm.create_srk()?;
    if name_again != srk_name {
        return Err("SRK name changed across a TPM Reset".into());
    }
    println!("CHECK SRK name is stable across a TPM Reset");
    let item = tpm
        .load("Load(after reset)", srk, private, &public)?
        .map_err(|e| format!("Load after reset: {e:?}"))?;
    tpm.unseal("Unseal(open)", item, &AV, Some(&branches))?
        .map_err(|e| format!("Unseal open: {e:?}"))?;
    println!("CHECK Unseal in the open state returned the sealed data");
    let pak = recovery(tpm, srk)?;
    // Dictionary-attack lockout through wrong authValues.
    let mut tries = 0;
    loop {
        tries += 1;
        match tpm.unseal("Unseal(wrong authValue)", item, &WRONG_AV, Some(&branches))? {
            Err(Error::Tpm(rc)) if refusal(rc) == Refusal::Lockout => break,
            Err(Error::Tpm(rc)) if refusal(rc) == Refusal::AuthFail && tries < MAX_WRONG => {}
            other => return Err(format!("lockout loop at {tries}: {other:?}")),
        }
    }
    println!("CHECK lockout reached after {tries} further wrong-authValue attempts");
    let right = tpm.unseal(
        "Unseal(right authValue, lockout)",
        item,
        &AV,
        Some(&branches),
    )?;
    expect_refusal("correct authValue during lockout", right, Refusal::Lockout)?;
    let da = nv_read_rc(tpm, IDX_DA)?;
    let noda = nv_read_rc(tpm, IDX_NODA)?;
    println!("CHECK lockout: empty-auth NV_Read, NO_DA clear: rc=0x{da:03X}");
    println!("CHECK lockout: empty-auth NV_Read, NO_DA set: rc=0x{noda:03X}");
    if noda != 0 {
        return Err("NO_DA index unreadable during lockout".into());
    }
    // B's #1060 question: PolicyNV with the empty index auth during lockout.
    let da = policy_nv(tpm, "PolicyNV(NO_DA clear, lockout)", IDX_DA, u64::MAX)?;
    let noda = policy_nv(tpm, "PolicyNV(NO_DA set, lockout)", IDX_NODA, u64::MAX)?;
    let epoch = policy_nv(tpm, "PolicyNV(epoch, lockout)", IDX_EPOCH, u64::MAX)?;
    println!("CHECK lockout: PolicyNV, NO_DA clear: rc=0x{da:03X}");
    println!("CHECK lockout: PolicyNV, NO_DA set: rc=0x{noda:03X}");
    println!("CHECK lockout: PolicyNV, epoch (EPOCH_ATTRIBUTES): rc=0x{epoch:03X}");
    if noda != 0 || epoch != 0 {
        return Err("a NO_DA index failed PolicyNV during lockout".into());
    }
    let sign = Request::Sign {
        key: pak,
        auth: pak_pw(),
        digest: &SIGNED,
    };
    tpm.ok("Sign(PAK, lockout)", sign)?;
    println!("CHECK lockout: Sign with the noDA PAK accepted");
    tpm.ok("FlushContext(PAK)", Request::FlushObject { handle: pak })?;
    tpm.ok("FlushContext(item)", Request::FlushObject { handle: item })?;
    tpm.ok("FlushContext(SRK)", Request::FlushObject { handle: srk })?;
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let [_, binary, dir] = &args[..] else {
        eprintln!("usage: o2_swtpm <swtpm binary> <empty state dir>");
        return ExitCode::from(2);
    };
    let result = Tpm::start(binary, Path::new(dir)).and_then(|mut tpm| o2(&mut tpm));
    match result {
        Ok(()) => {
            println!("O2:PASS");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("O2:FAIL:{e}");
            ExitCode::from(1)
        }
    }
}

#[test]
fn transport_error_wipes_and_attempts_cleanup_once() {
    for failed in [false, true] {
        let mut plain = [0x5a; MAX_SEALED];
        let mut calls = 0;
        let err = finish_unseal("fixture", &mut plain, Err("transport".into()), || {
            calls += 1;
            if failed {
                Err("cleanup".into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(plain.iter().all(|&b| b == 0));
        assert!(err.contains("transport"));
        assert_eq!(err.contains("cleanup"), failed);
    }
}

#[test]
fn consumed_session_wipes_without_another_flush() {
    for (byte, len, valid) in [
        (SECRET[0], DIGEST, true),
        (SECRET[0] ^ 0xff, DIGEST, false),
        (SECRET[0], usize::MAX, false),
    ] {
        let mut plain = [byte; MAX_SEALED];
        plain[..DIGEST].copy_from_slice(&SECRET);
        plain[0] = byte;
        let result = finish_unseal("fixture", &mut plain, Ok(Ok(len)), || {
            panic!("session already consumed")
        });
        if valid {
            assert!(matches!(result, Ok(Ok(()))));
        } else {
            assert!(result.is_err());
        }
        assert!(plain.iter().all(|&b| b == 0));
    }
}

#[test]
fn protocol_error_flushes_once_and_preserves_refusal() {
    for failed in [false, true] {
        let mut plain = [0x5a; MAX_SEALED];
        let mut calls = 0;
        let result = finish_unseal("fixture", &mut plain, Ok(Err(Error::Protocol)), || {
            calls += 1;
            if failed {
                Err("cleanup".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(calls, 1);
        assert!(plain.iter().all(|&b| b == 0));
        if failed {
            assert!(result.is_err());
        } else {
            assert!(matches!(result, Ok(Err(Error::Protocol))));
        }
    }
}

#[test]
fn refused_unseal_with_failed_flush_cannot_pass_as_expected_refusal() {
    let mut plain = [0x5a; MAX_SEALED];
    let mut calls = 0;
    let err = finish_unseal("fixture", &mut plain, Ok(Err(Error::Tpm(0x98e))), || {
        calls += 1;
        Err("cleanup".into())
    })
    .unwrap_err();
    assert_eq!(calls, 1);
    assert!(plain.iter().all(|&b| b == 0));
    assert!(err.contains("refused rc=0x98E class=AuthFail"), "{err}");
    assert!(err.contains("flush: cleanup"));
}

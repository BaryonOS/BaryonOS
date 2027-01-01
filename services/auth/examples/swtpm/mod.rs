//! A disposable local swtpm (TEST only) as the kernel drives a TPM. Also used by
//! `sdk/examples/window-session/tests/auth_service.rs`, which needs only a part.
#![allow(dead_code)]
use auth_core::derive;
use auth_core::keyed::{Keyed, Link};
use auth_core::protector::{Derive, Fault, Secret, Tpm};
use keyring_core::o2::policy;
use nieuw_os_tpm_crb::codec::{self, Password, Request, MAX_COMMAND, PAK_PUBLIC};
use nieuw_os_tpm_crb::o2::{Answer, Exchange, Look, Op};
use nieuw_os_tpm_crb::orderly::{Orderly, Stop, IDLE};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

pub struct Swtpm {
    child: Child,
    dir: PathBuf,
    data: UnixStream,
    pub commands: usize,
    /// The signatures that the TPM made.
    pub signs: usize,
    /// Answers this command number as if the power had failed.
    pub cut: Option<usize>,
    /// The kernel confirms the trial before this command number: it ends the running
    /// exchange first.
    pub confirm: Option<usize>,
    orderly: Orderly,
    /// The next starts are the trial of an update.
    pub trial: bool,
    /// The next starts are recovery starts.
    pub recovery: bool,
    /// How often the firmware changed its Secure Boot state: another PCR 7 in every start.
    pub updates: u8,
    /// The PCR 7 that the loader checked. No loader makes that check yet: TEST only.
    pub checked: Option<[u8; 32]>,
    /// The ticks of the kernel. They pass only where the harness says so.
    now: u64,
    /// The Name of the PAK and the epoch number that the kernel saw made in this start.
    pub made: (Option<[u8; 34]>, Option<u8>),
    derived: std::collections::HashMap<(Vec<u8>, [u8; 32]), Secret>,
    /// The name of its endorsement key, once [`Swtpm::enrolled`] was called.
    ek: Option<tpm_session::EkName>,
    /// Somebody else's object is in the first place for a stored endorsement key.
    pub occupied: bool,
    /// The phase register closes at the end of the running exchange.
    sealed: bool,
    /// Every command and answer of the operations, as on the connection of a real TPM.
    pub traffic: Vec<u8>,
    /// Someone on that connection: gets a command and may change its answer.
    #[allow(clippy::type_complexity)]
    pub change: Option<Box<dyn FnMut(&[u8], &mut Vec<u8>)>>,
}
/// SHA-256 of `BARYON-RECOVERY-V1`.
const DIGEST_RECOVERY: [u8; 32] = [
    0x69, 0x9e, 0xa9, 0xdc, 0x53, 0x33, 0x6f, 0x5d, 0xff, 0x0e, 0x75, 0x5a, 0x7c, 0xe0, 0xdd, 0xb2,
    0x2e, 0x74, 0x44, 0x24, 0x2a, 0xac, 0xb4, 0x13, 0x77, 0x02, 0x84, 0xb4, 0xd8, 0xb1, 0x34, 0x3d,
];
/// The SHA-256 of `BARYON-TRIAL-OPEN-V1`, `-CLOSED-V1` and `-SEAL-V1`.
const DIGEST_OPEN: [u8; 32] = [
    0x91, 0x71, 0xe0, 0xbe, 0xb8, 0x29, 0x64, 0x79, 0x6f, 0xce, 0x19, 0x8e, 0xa6, 0xbe, 0x30, 0x82,
    0x54, 0x2e, 0x47, 0xac, 0x93, 0x41, 0x3b, 0x26, 0x0c, 0xa7, 0x38, 0x02, 0x5b, 0x10, 0x58, 0x7e,
];
const DIGEST_CLOSED: [u8; 32] = [
    0x04, 0x5f, 0x89, 0x0d, 0x15, 0x9c, 0xf5, 0x79, 0xea, 0xc9, 0x41, 0xeb, 0xf1, 0xa9, 0x7e, 0xd6,
    0x42, 0xa3, 0xc1, 0xa1, 0x86, 0x7e, 0xff, 0xea, 0xa4, 0x17, 0x07, 0x9b, 0x1a, 0x52, 0x21, 0xb2,
];
const DIGEST_SEAL: [u8; 32] = [
    0xcc, 0x80, 0x1f, 0x70, 0xad, 0x6a, 0xa6, 0x5b, 0x1f, 0x61, 0x9d, 0x2f, 0xe3, 0xf5, 0xdc, 0x94,
    0x73, 0x4e, 0x24, 0x36, 0xfc, 0xa9, 0x44, 0xe9, 0xcb, 0x97, 0xd2, 0xad, 0xf5, 0x17, 0x76, 0xb3,
];
fn connect(path: &Path) -> UnixStream {
    for _ in 0..200 {
        if let Ok(stream) = UnixStream::connect(path) {
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            return stream;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("no swtpm socket");
}
/// Whether this swtpm sends `TPM2_Shutdown` itself before a reset unless a flag
/// forbids it. That would hide a power cut. Older versions never send it.
fn hides_power_cuts(binary: &str) -> bool {
    let output = Command::new(binary)
        .args(["socket", "--tpm2", "--print-capabilities"])
        .output()
        .expect("swtpm capabilities");
    String::from_utf8_lossy(&output.stdout).contains("flags-opt-disable-auto-shutdown")
}
impl Swtpm {
    pub fn start(binary: &str, dir: &Path) -> Self {
        let socket = |name: &str| format!("type=unixio,path={}", dir.join(name).display());
        let child = Command::new(binary)
            .args([
                "socket",
                "--tpm2",
                "--terminate",
                "--flags",
                if hides_power_cuts(binary) {
                    "not-need-init,startup-clear,disable-auto-shutdown"
                } else {
                    "not-need-init,startup-clear"
                },
            ])
            .args(["--tpmstate", &format!("dir={}", dir.display())])
            .args(["--server", &socket("data"), "--ctrl", &socket("ctrl")])
            .spawn()
            .expect("swtpm starts");
        let data = connect(&dir.join("data"));
        let mut tpm = Self {
            child,
            dir: dir.into(),
            data,
            commands: 0,
            signs: 0,
            cut: None,
            confirm: None,
            orderly: Orderly::new(),
            trial: false,
            recovery: false,
            updates: 0,
            checked: None,
            now: 0,
            made: (None, None),
            derived: Default::default(),
            ek: None,
            occupied: false,
            sealed: false,
            traffic: Vec::new(),
            change: None,
        };
        tpm.hand_over();
        tpm
    }
    pub fn control(&self, message: &[u8]) {
        let mut control = connect(&self.dir.join("ctrl"));
        control.write_all(message).unwrap();
        let mut status = [0; 4];
        control.read_exact(&mut status).unwrap();
        assert_eq!(status, [0; 4], "swtpm control command");
    }
    pub fn submit(&mut self, command: &[u8]) -> Vec<u8> {
        self.data.write_all(command).unwrap();
        let mut head = [0; 10];
        self.data.read_exact(&mut head).unwrap();
        let mut response = head.to_vec();
        response.resize(
            u32::from_be_bytes(head[2..6].try_into().unwrap()) as usize,
            0,
        );
        self.data.read_exact(&mut response[10..]).unwrap();
        response
    }
    /// One command outside an exchange: the loader's part.
    pub fn plain(&mut self, request: Request) {
        let mut bytes = [0; MAX_COMMAND];
        let command = codec::encode(request, &mut bytes).unwrap();
        let response = self.submit(command.bytes());
        command.decode(&response).expect("accepted");
        self.orderly.used(self.now);
    }
    /// The power fails now: CMD_INIT without deleting volatile state, then the
    /// `TPM2_Startup` of the firmware.
    pub fn power_cut(&mut self, startup: codec::Startup) {
        self.control(&[0, 0, 0, 2, 0, 0, 0, 0]);
        self.plain(Request::Startup(startup));
        self.cut = None;
        // A resume keeps the PCRs and does not run the loader.
        if startup == codec::Startup::Clear {
            self.hand_over();
        }
    }
    /// What the kernel does in each tick without another operation.
    pub fn idle(&mut self) {
        if self.orderly.due(self.now) {
            self.plain(Request::Shutdown(codec::Startup::Clear));
            self.orderly.accepted();
        }
    }
    /// The system rests, then the power fails or a fatal error resets it.
    pub fn rest_and_cut(&mut self) {
        self.now += IDLE;
        self.idle();
        self.power_cut(codec::Startup::Clear);
    }
    /// A power-off or a restart straight after the last operation.
    pub fn power_off(&mut self) {
        if self.orderly.stop(self.now, true) == Stop::Wait {
            self.idle();
            assert_eq!(self.orderly.stop(self.now, true), Stop::Orderly);
        }
        self.power_cut(codec::Startup::Clear);
    }
    /// No profile of the kernel suspends with a TPM yet: only the commands.
    pub fn suspend(&mut self) {
        self.plain(Request::Shutdown(codec::Startup::State));
        self.power_cut(codec::Startup::State);
    }
    /// TEST only: `TPM2_DictionaryAttackLockReset` with the empty lockoutAuth.
    pub fn forget_tries(&mut self) {
        let response = self.submit(&[
            0x80, 2, 0, 0, 0, 27, 0, 0, 1, 0x39, 0x40, 0, 0, 0x0A, 0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0,
            0, 0, 0,
        ]);
        assert_eq!(response[6..10], [0; 4], "lock reset");
        assert_eq!(self.limits()[0], 0);
    }
    /// failedTries, maxTries, and the seconds of the interval and the recovery.
    pub fn limits(&mut self) -> [u32; 4] {
        let mut bytes = [0; MAX_COMMAND];
        let request = Request::Properties {
            first: 0x20E,
            count: 4,
        };
        let command = codec::encode(request, &mut bytes).unwrap();
        let response = self.submit(command.bytes());
        self.orderly.used(self.now);
        match command.decode(&response) {
            Ok(codec::Response::Properties {
                count: 4, values, ..
            }) => core::array::from_fn(|i| values[i].value),
            other => panic!("properties: {other:?}"),
        }
    }
    /// The loader's extend: PCR 13 becomes `Branch::Open` or `Branch::Closed`.
    fn hand_over(&mut self) {
        for _ in 0..self.updates {
            self.change_pcr7();
        }
        self.extend(if self.recovery {
            &DIGEST_RECOVERY
        } else if self.trial {
            &DIGEST_OPEN
        } else {
            &DIGEST_CLOSED
        });
        self.orderly = Orderly::new();
        self.made = (None, None);
    }
    /// What the kernel keeps about an operation that succeeded, for [`Op::Adopt`]
    /// and [`Op::Replace`].
    fn keep(&mut self, op: Op, request: &[u8], reply: &[u8]) {
        match op {
            Op::CreatePak => self.made = (Some(policy::name(&reply[..PAK_PUBLIC])), None),
            Op::DefineEpoch => self.made.1 = request.last().copied(),
            _ => {}
        }
    }
    /// What the kernel tells an exchange before it starts.
    fn tell(&mut self, exchange: &mut Exchange) {
        if let Some(pcr7) = self.checked {
            exchange.checked(pcr7);
        }
        if self.recovery {
            exchange.only_new();
        }
        if matches!(exchange.op(), Op::Adopt | Op::Replace) {
            if let (Some(pak), number) = core::mem::take(&mut self.made) {
                exchange.made(pak, number);
            }
        }
    }
    /// The kernel's extend at the end of a trial: `Branch::Open` becomes `Confirmed`.
    pub fn seal_phase(&mut self) {
        self.extend(&DIGEST_SEAL);
    }
    /// Another start than those that an approval can name.
    pub fn extend_phase(&mut self) {
        self.extend(&[0x5A; 32]);
    }
    /// Another Secure Boot state: PCR 7 changes until the next start.
    pub fn change_pcr7(&mut self) {
        self.extend_pcr(7, &[0x5A; 32]);
    }
    fn extend(&mut self, digest: &[u8; 32]) {
        self.extend_pcr(13, digest);
    }
    fn extend_pcr(&mut self, pcr: u8, digest: &[u8; 32]) {
        let auth = Password::new(&[]).unwrap();
        self.plain(Request::PcrExtend { pcr, auth, digest });
    }
}
impl Drop for Swtpm {
    fn drop(&mut self) {
        // Keep the socket open for the four-byte CMD_SHUTDOWN reply until swtpm exits.
        let control = UnixStream::connect(self.dir.join("ctrl")).and_then(|mut c| {
            c.write_all(&[0, 0, 0, 3])?;
            Ok(c)
        });
        if let Err(error) = &control {
            let _ = writeln!(std::io::stderr(), "swtpm shutdown failed: {error}");
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        drop(control);
    }
}
impl Swtpm {
    /// The commands until the exchange has ended or asks the service something.
    fn drive(&mut self, exchange: &mut Exchange) -> Result<(), Fault> {
        let op = exchange.op();
        let mut bytes = Zeroizing::new([0; MAX_COMMAND]);
        while !exchange.waiting() {
            let Some(command) = exchange.command(&mut bytes[..]) else {
                return Ok(());
            };
            if self.confirm.take_if(|at| *at <= self.commands).is_some() {
                self.sealed = true;
                if !exchange.ended() {
                    exchange.abort();
                    continue;
                }
            }
            self.commands += 1;
            if self.cut.is_some_and(|cut| self.commands > cut) {
                return Err(Fault::Unavailable);
            }
            let Ok(command) = command else {
                exchange.abort();
                continue;
            };
            let mut response = self.submit(command.bytes());
            if let Some(change) = &mut self.change {
                change(command.bytes(), &mut response);
            }
            self.traffic.extend_from_slice(command.bytes());
            self.traffic.extend_from_slice(&response);
            self.orderly.used(self.now);
            let rc = u32::from_be_bytes(response[6..10].try_into().unwrap());
            self.signs += usize::from(rc == 0 && command.bytes()[6..10] == [0, 0, 1, 0x5d]);
            let answer = if rc != 0 {
                self.orderly.failed(Some(op), Some(rc));
                Answer::Refused(rc)
            } else if exchange.raw() {
                // What the transport of the kernel does; there a refusal gives the TPM up.
                let checked = command.check(&response);
                assert!(
                    checked.is_ok() || self.change.is_some(),
                    "{op:?}: {checked:?}"
                );
                Answer::Raw(&response)
            } else {
                let decoded = command.decode(&response);
                if decoded.is_err() && self.change.is_some() {
                    exchange.abort();
                    continue;
                }
                Answer::Decoded(decoded.unwrap_or_else(|error| {
                    panic!(
                        "{op:?} command {:02x?}: {error:?}, {} bytes",
                        &command.bytes()[6..10],
                        response.len()
                    )
                }))
            };
            // Only a changed answer can break the protocol here.
            let accepted = exchange.accept(answer);
            assert!(
                accepted.is_ok() || self.change.is_some(),
                "protocol: {accepted:?}"
            );
            response[..].zeroize();
        }
        Ok(())
    }
    fn end(&mut self, exchange: &Exchange) -> Result<(), Fault> {
        if std::mem::take(&mut self.sealed) {
            self.seal_phase();
        }
        exchange
            .outcome()
            .map_err(|rc| rc.map_or(Fault::Unavailable, Fault::Refused))?;
        self.orderly.succeeded(exchange.op());
        Ok(())
    }
    /// From now on every operation runs in a session that is salted to this TPM.
    pub fn enrolled(&mut self, kind: codec::EkKind) {
        let mut submit = |command: &[u8], response: &mut [u8; codec::MAX_RESPONSE]| {
            let answer = self.submit(command);
            response[..answer.len()].copy_from_slice(&answer);
            Ok::<_, ()>(answer.len())
        };
        // Somebody else's object in the first place for a stored key: it stays, and the key of
        // this TPM goes to the second. A TPM without P-384 uses the first place.
        if kind == codec::EkKind::Rsa2048 {
            if let Ok((key, _)) = tpm_session::create_ek(&mut submit, codec::EkKind::P384) {
                let place = codec::EkPlace::Common;
                self.plain(Request::StoreEk { key, place });
                self.plain(Request::FlushObject { handle: key });
                self.occupied = true;
            }
        }
        let mut submit = |command: &[u8], response: &mut [u8; codec::MAX_RESPONSE]| {
            let answer = self.submit(command);
            response[..answer.len()].copy_from_slice(&answer);
            Ok::<_, ()>(answer.len())
        };
        let (handle, public) = tpm_session::create_ek(&mut submit, kind).expect("endorsement key");
        let ek = tpm_session::ek_name(&public);
        // The first proof stores an RSA key, as the loader does.
        let mut entropy = [0x42; tpm_session::ENTROPY];
        self.plain(Request::FlushObject { handle });
        let mut submit = |command: &[u8], response: &mut [u8; codec::MAX_RESPONSE]| {
            let answer = self.submit(command);
            response[..answer.len()].copy_from_slice(&answer);
            Ok::<_, ()>(answer.len())
        };
        tpm_session::identify(&mut submit, &mut entropy, &ek, 13, |_| Ok(())).expect("proof");
        self.ek = Some(ek);
    }
    /// The end of a trial installation takes the key away, and only that one.
    pub fn removed(&mut self) {
        let ek = self.ek.take().expect("enrolled");
        let mut submit = |command: &[u8], response: &mut [u8; codec::MAX_RESPONSE]| {
            let answer = self.submit(command);
            response[..answer.len()].copy_from_slice(&answer);
            Ok::<_, ()>(answer.len())
        };
        tpm_session::remove(&mut submit, &ek).expect("removed");
        let mut there = |place: codec::EkPlace| {
            let handle = place.raw().to_be_bytes();
            let read = [&[0x80, 1, 0, 0, 0, 14, 0, 0, 1, 0x73][..], &handle].concat();
            self.submit(&read)[6..10] == [0; 4]
        };
        assert!(!there(codec::EkPlace::Own), "our own place is empty");
        // Without P-384 the key went to the first place, which other systems use too.
        assert!(there(codec::EkPlace::Common), "the other place stays");
        println!("CHECK the end of a trial removes only the key at our own place");
    }
}
impl Derive for Swtpm {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        // The same password hundreds of times: only the TPM matters here, so each once.
        let known = (secret.to_vec(), *salt);
        if let Some(key) = self.derived.get(&known) {
            return Ok(key.clone());
        }
        let mut memory = vec![Default::default(); derive::BLOCKS];
        let key = derive::key(secret, salt, &mut memory).ok_or(Fault::LittleMemory)?;
        self.derived.insert(known, key.clone());
        Ok(key)
    }
}
impl Tpm for Swtpm {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if let Some(ek) = self.ek {
            let mut exchange = Exchange::keyed(op, &ek);
            self.tell(&mut exchange);
            let mut link = Wire {
                tpm: self,
                exchange,
            };
            link.tpm.traffic.clear();
            let result = Keyed(&mut link).run(op, request, reply);
            let pak = link.exchange.new_pak();
            if result.is_ok() {
                self.keep(op, request, reply);
                // The kernel has only the answer that it passed on.
                assert!(op != Op::CreatePak || pak == self.made.0);
            }
            // What must stay between the service and the TPM. An authValue is the first part.
            let whole = !matches!(
                op,
                Op::Pcrs
                    | Op::EpochRead
                    | Op::DefineEpoch
                    | Op::Check
                    | Op::Interval
                    | Op::SealShare
                    | Op::Share
            );
            let mut secrets = Vec::from_iter(whole.then(|| &request[..32]));
            if op == Op::Seal {
                secrets.push(&request[64..]);
            } else if op == Op::SealShare {
                secrets.push(&request[32..]);
            } else if matches!(op, Op::Unseal | Op::Share) && result.is_ok() {
                secrets.push(reply);
            }
            if op == Op::Replace {
                secrets.push(&request[request.len() - 32..]);
            }
            for secret in secrets {
                let mut windows = self.traffic.windows(secret.len());
                assert!(!windows.any(|part| part == secret), "{op:?}: a secret");
            }
            return result;
        }
        let mut exchange = Exchange::new(op);
        self.tell(&mut exchange);
        exchange.request_mut().copy_from_slice(request);
        exchange.start().expect("well-formed request");
        self.drive(&mut exchange)?;
        self.end(&exchange)?;
        reply.copy_from_slice(exchange.outcome().expect("just checked"));
        self.keep(op, request, reply);
        Ok(())
    }
}

/// The kernel's part of an operation in a salted session.
struct Wire<'a> {
    tpm: &'a mut Swtpm,
    exchange: Exchange,
}
impl Link for &mut Wire<'_> {
    fn begin(&mut self, _: Op, request: &[u8]) -> Result<(), Fault> {
        self.exchange.request_mut().copy_from_slice(request);
        self.exchange.start().expect("well-formed request");
        Ok(())
    }
    fn next(&mut self, look: &mut Look) -> Result<(), Fault> {
        self.tpm.drive(&mut self.exchange)?;
        if !self.exchange.waiting() {
            self.tpm.end(&self.exchange)?;
        }
        let ek = self.tpm.ek.expect("enrolled");
        self.exchange
            .look(&ek, &mut look.0)
            .expect("question or end");
        Ok(())
    }
    fn answer(&mut self, number: u64, bytes: &[u8]) -> Result<(), Fault> {
        self.exchange.answer(number, bytes).expect("answer");
        Ok(())
    }
    fn abandon(&mut self) {
        self.exchange.abort();
        let _ = self.tpm.drive(&mut self.exchange);
    }
    fn entropy(&mut self) -> Result<Zeroizing<[u8; tpm_session::ENTROPY]>, Fault> {
        let mut random = Zeroizing::new([0; tpm_session::ENTROPY]);
        let mut source = std::fs::File::open("/dev/urandom").unwrap();
        source.read_exact(&mut random[..]).unwrap();
        Ok(random)
    }
}

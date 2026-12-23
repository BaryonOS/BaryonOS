//! The identity proof against a disposable local swtpm (TEST only).
//!
//! Usage: `cargo run -p tpm-session --example swtpm -- <swtpm> <empty dir>
//! [transcript] [sessions]`.
//! Prints one `CHECK` line per outcome, the EK Name for comparison with an
//! independent tool, then `IDENTITY:PASS`; exits 1 on the first difference.
//! `transcript` receives the exchange that `tests/transcript.rs` replays, and
//! `sessions` the one with authorized and encrypted commands that
//! `tests/sessions.rs` checks. All entropy is a fixed public TEST value.
use nieuw_os_tpm_crb::codec::{
    encode, Auth, NvDefinition, NvIndex, Password, Request, Response, Trailer, MAX_COMMAND,
    MAX_RESPONSE,
};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};
use tpm_session::{cp_hash, create_ek, ek_name, identify, name, salt};
use tpm_session::{AuthValue, Error, Name, SessionKey, ENTROPY};

const PCR: u8 = 13;
/// AUTHWRITE | AUTHREAD | NO_DA, empty authValue; ordinary.
const ATTRIBUTES: u32 = 1 << 2 | 1 << 18 | 1 << 25;
const WRITTEN: u32 = 0x0100_B3E0;
const UNWRITTEN: u32 = 0x0100_B3E1;
const VALUE: [u8; 64] = [0x5c; 64];

type Io = Result<usize, String>;

struct Tpm {
    socket: UnixStream,
    control: UnixStream,
    child: Child,
}
impl Drop for Tpm {
    /// Control-channel CMD_SHUTDOWN: a sandbox may refuse signals, and `wait`
    /// after a refused kill never returns.
    fn drop(&mut self) {
        let mut result = [0; 4];
        let sent = self.control.write_all(&[0, 0, 0, 3]).is_ok();
        if sent && self.control.read_exact(&mut result).is_ok() || self.child.kill().is_ok() {
            let _ = self.child.wait();
        }
    }
}
fn connect(path: &Path) -> Result<UnixStream, String> {
    let start = Instant::now();
    loop {
        match UnixStream::connect(path) {
            Ok(socket) => {
                let wait = Some(Duration::from_secs(10));
                socket.set_read_timeout(wait).map_err(|e| e.to_string())?;
                return Ok(socket);
            }
            Err(e) if start.elapsed() > Duration::from_secs(5) => {
                return Err(format!("connect: {e}"))
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}
impl Tpm {
    fn start(binary: &str, dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir.join("state")).map_err(|e| e.to_string())?;
        let mut child = Command::new(binary)
            .current_dir(dir)
            .args(["socket", "--tpm2", "--tpmstate", "dir=state"])
            .args(["--server", "type=unixio,path=tpm.sock"])
            .args(["--ctrl", "type=unixio,path=ctrl.sock,mode=0600"])
            .args(["--flags", "not-need-init,startup-clear"])
            .spawn()
            .map_err(|e| format!("swtpm: {e}"))?;
        let sockets = connect(&dir.join("ctrl.sock"))
            .and_then(|control| Ok((control, connect(&dir.join("tpm.sock"))?)));
        match sockets {
            Ok((control, socket)) => Ok(Self {
                socket,
                control,
                child,
            }),
            Err(e) => {
                // Some hosts refuse signals to swtpm; waiting for it would then never end.
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
                Err(e)
            }
        }
    }
    fn submit(&mut self, command: &[u8], response: &mut [u8; MAX_RESPONSE]) -> Io {
        self.socket.write_all(command).map_err(|e| e.to_string())?;
        let mut read = |b: &mut [u8]| self.socket.read_exact(b).map_err(|e| e.to_string());
        read(&mut response[..10])?;
        let size = u32::from_be_bytes(response[2..6].try_into().unwrap()) as usize;
        read(response.get_mut(10..size).ok_or("response size")?)?;
        Ok(size)
    }
    fn ok(&mut self, request: Request<'_>) -> Result<Response, String> {
        let mut buffer = [0; MAX_COMMAND];
        let command = encode(request, &mut buffer).map_err(|e| format!("{e:?}"))?;
        let mut response = [0; MAX_RESPONSE];
        let size = self.submit(command.bytes(), &mut response)?;
        command
            .decode(&response[..size])
            .map_err(|e| format!("{e:?}"))
    }
    fn define(&mut self, index: u32) -> Result<(), String> {
        let empty = Password::new(&[]).unwrap();
        self.ok(Request::NvDefineSpace {
            owner_auth: empty,
            public: NvDefinition {
                index: NvIndex::new(index).unwrap(),
                attributes: ATTRIBUTES,
                auth_policy: None,
                size: 64,
            },
        })
        .map(drop)
    }
    fn name(&mut self) -> Result<([u8; 122], Name), String> {
        let (handle, public) = create_ek(&mut |c: &[u8], r: &mut _| self.submit(c, r))
            .map_err(|e| format!("{e:?}"))?;
        self.ok(Request::FlushObject { handle })?;
        Ok((public, ek_name(&public)))
    }
}

/// The complete read sequence the loader needs: PCR 13, a written index and an
/// unwritten one. `change` sees and may alter every exchange.
fn run(
    tpm: &mut Tpm,
    enrolled: &Name,
    mut change: impl FnMut(usize, &mut Vec<u8>, &mut Vec<u8>),
) -> Result<(), Error<String>> {
    let mut entropy = [0x42; ENTROPY];
    let mut at = 0;
    let mut submit = |command: &[u8], response: &mut [u8; MAX_RESPONSE]| -> Io {
        let mut command = command.to_vec();
        change(at, &mut command, &mut Vec::new());
        let size = tpm.submit(&command, response)?;
        let mut answer = response[..size].to_vec();
        change(at, &mut command, &mut answer);
        at += 1;
        response[..answer.len()].copy_from_slice(&answer);
        Ok(answer.len())
    };
    let (pcr, (written, unwritten)) = identify(&mut submit, &mut entropy, enrolled, PCR, |s| {
        Ok((
            s.index(NvIndex::new(WRITTEN).unwrap())?,
            s.index(NvIndex::new(UNWRITTEN).unwrap())?,
        ))
    })?;
    assert_eq!(entropy, [0; ENTROPY], "entropy not wiped");
    assert_eq!(pcr, [0; 32]);
    assert_eq!(written.1, Some((VALUE, 64)));
    assert_eq!((unwritten.0.attributes, unwritten.1), (ATTRIBUTES, None));
    Ok(())
}

/// Index with an authValue that ends in zeros. Its authPolicy is the digest of
/// a new policy session, so such a session satisfies it without a policy step.
const SEALED: u32 = 0x0100_B3E2;
const AUTH: AuthValue = {
    let mut auth = [0xa7; 32];
    (auth[29], auth[30], auth[31]) = (0, 0, 0);
    auth
};
const NO_AUTH: AuthValue = [0; 32];
const OWNER: u32 = 0x4000_0001;
const CONTINUE: u8 = 1;
const DECRYPT: u8 = 0x20;
const ENCRYPT: u8 = 0x40;

fn sealed_area(written: bool) -> Vec<u8> {
    // AUTHWRITE | AUTHREAD | POLICYREAD | NO_DA, and WRITTEN.
    let attributes = ATTRIBUTES | 1 << 19 | u32::from(written) << 29;
    let mut area = SEALED.to_be_bytes().to_vec();
    area.extend([0, 0x0b]);
    area.extend(attributes.to_be_bytes());
    area.extend([0, 32]);
    area.extend([0; 32]);
    area.extend([0, 64]);
    area
}

/// One salted session, driven with the public functions only. The commands are
/// put together here, so that the TPM judges every rule of the crate.
struct Live {
    key: SessionKey,
    handle: [u8; 4],
    nonce_tpm: [u8; 32],
    count: u8,
}
struct Call<'a> {
    code: u32,
    handles: &'a [u32],
    names: &'a [&'a [u8]],
    hmac_auth: &'a AuthValue,
    mask_auth: &'a AuthValue,
    attributes: u8,
    /// The first one is sized, and encrypted with `DECRYPT`.
    parameters: Vec<u8>,
}
impl Live {
    fn start(tpm: &mut Tpm, policy: bool, log: &mut String) -> Result<Self, String> {
        let mut exchange = |command: &[u8], answer: &mut [u8; MAX_RESPONSE]| -> Io {
            let size = tpm.submit(command, answer)?;
            record(log, command, &answer[..size]);
            Ok(size)
        };
        let (ek, public) = create_ek(&mut exchange).map_err(|e| format!("{e:?}"))?;
        let (salt, ephemeral) =
            salt::<()>(&[0x42; 32], &public, &ek_name(&public)).map_err(|e| format!("{e:?}"))?;
        let nonce_caller = [0x10; 32];
        let request = Request::StartSaltedSession {
            key: ek,
            nonce_caller: &nonce_caller,
            ephemeral: &ephemeral,
        };
        let mut buffer = [0; MAX_COMMAND];
        let command = encode(request, &mut buffer).map_err(|e| format!("{e:?}"))?;
        let mut command = command.bytes().to_vec();
        // Session type, XOR with SHA-256 instead of no algorithm, and the hash.
        command.truncate(command.len() - 5);
        command.extend([u8::from(policy), 0, 0x0a, 0, 0x0b, 0, 0x0b]);
        let size = command.len() as u32;
        command[2..6].copy_from_slice(&size.to_be_bytes());
        let mut answer = [0; MAX_RESPONSE];
        if exchange(&command, &mut answer)? != 48 {
            return Err(format!("start: {:02x?}", &answer[..10]));
        }
        tpm.ok(Request::FlushObject { handle: ek })?;
        let nonce_tpm = answer[16..48].try_into().unwrap();
        Ok(Self {
            key: SessionKey::new(&salt, &nonce_tpm, &nonce_caller),
            handle: answer[10..14].try_into().unwrap(),
            nonce_tpm,
            count: 0x10,
        })
    }

    /// The answer's parameters, or its response code.
    fn call(&mut self, tpm: &mut Tpm, log: &mut String, call: Call<'_>) -> Result<Vec<u8>, String> {
        self.count += 1;
        let caller = [self.count; 32];
        let mut parameters = call.parameters;
        if call.attributes & DECRYPT != 0 {
            let end = 2 + usize::from(u16::from_be_bytes([parameters[0], parameters[1]]));
            self.key.obfuscate(
                call.mask_auth,
                &caller,
                &self.nonce_tpm,
                &mut parameters[2..end],
            );
        }
        let hash = cp_hash(call.code, call.names, &parameters);
        let hmac = self.key.command(
            call.hmac_auth,
            &hash,
            &caller,
            &self.nonce_tpm,
            call.attributes,
        );
        let mut command = vec![0x80, 2, 0, 0, 0, 0];
        command.extend(call.code.to_be_bytes());
        command.extend(call.handles.iter().flat_map(|h| h.to_be_bytes()));
        command.extend([0, 0, 0, 73]);
        command.extend(self.handle);
        command.extend([0, 32]);
        command.extend(caller);
        command.extend([call.attributes, 0, 32]);
        command.extend(hmac);
        command.extend(&parameters);
        let size = command.len() as u32;
        command[2..6].copy_from_slice(&size.to_be_bytes());
        let mut answer = [0; MAX_RESPONSE];
        let size = tpm.submit(&command, &mut answer)?;
        if size < 14 + 69 {
            return Err(format!("{:02x?}", &answer[6..size]));
        }
        record(log, &command, &answer[..size]);
        let (parameters, tail) = answer[14..size].split_at_mut(size - 14 - 69);
        let trailer = Trailer {
            command_code: call.code,
            parameters,
            nonce_tpm: tail[2..34].try_into().unwrap(),
            attributes: tail[34],
            hmac: tail[37..69].try_into().unwrap(),
        };
        if !self.key.accepts(call.hmac_auth, &trailer, &caller) {
            return Err("answer HMAC".into());
        }
        self.nonce_tpm = *trailer.nonce_tpm;
        if call.attributes & ENCRYPT != 0 {
            self.key.obfuscate(
                call.mask_auth,
                &self.nonce_tpm,
                &caller,
                &mut parameters[2..],
            );
        }
        Ok(parameters.to_vec())
    }
}

fn record(log: &mut String, command: &[u8], answer: &[u8]) {
    for bytes in [command, answer] {
        log.extend(bytes.iter().map(|b| format!("{b:02x}")));
        log.push('\n');
    }
}

/// Define, write and read of an index whose authValue and contents cross the
/// interface only encrypted.
fn sessions(tpm: &mut Tpm) -> Result<String, String> {
    let mut log = String::new();
    let (empty, full) = (name(&sealed_area(false)), name(&sealed_area(true)));
    // The authorization handle and the index are the same entity.
    let (empty, full): ([&[u8]; 2], [&[u8]; 2]) = ([&empty; 2], [&full; 2]);
    let mut session = Live::start(tpm, false, &mut log)?;
    let mut parameters = vec![0, 32];
    parameters.extend(AUTH);
    parameters.extend([0, sealed_area(false).len() as u8]);
    parameters.extend(sealed_area(false));
    let define = Call {
        code: 0x12a,
        handles: &[OWNER],
        names: &[&OWNER.to_be_bytes()],
        hmac_auth: &NO_AUTH,
        mask_auth: &NO_AUTH,
        attributes: CONTINUE | DECRYPT,
        parameters,
    };
    let got = session.call(tpm, &mut log, define);
    check("define with an encrypted authValue", got.is_ok(), &got)?;
    let write = |auth| {
        let mut parameters = vec![0, 64];
        parameters.extend(VALUE);
        parameters.extend([0, 0]);
        Call {
            code: 0x137,
            handles: &[SEALED, SEALED],
            names: &empty,
            hmac_auth: auth,
            mask_auth: auth,
            attributes: CONTINUE | DECRYPT,
            parameters,
        }
    };
    let mut other = AUTH;
    other[28] ^= 1;
    let got = session.call(tpm, &mut log, write(&other));
    check("write with another authValue", got.is_err(), &got)?;
    let got = session.call(tpm, &mut log, write(&AUTH));
    check("write with encrypted data", got.is_ok(), &got)?;

    let read = |hmac_auth, attributes| Call {
        code: 0x14e,
        handles: &[SEALED, SEALED],
        names: &full,
        hmac_auth,
        mask_auth: &AUTH,
        attributes,
        parameters: vec![0, 64, 0, 0],
    };
    let good = |got: &Result<Vec<u8>, String>| got.as_ref().is_ok_and(|p| p[2..] == VALUE);
    let got = session.call(tpm, &mut log, read(&AUTH, ENCRYPT));
    check("read with encrypted data", good(&got), &got)?;
    // A policy without PolicyAuthValue: the HMAC leaves the authValue out, the
    // mask does not.
    let mut session = Live::start(tpm, true, &mut log)?;
    let got = session.call(tpm, &mut log, read(&AUTH, ENCRYPT));
    check("policy HMAC with the authValue", got.is_err(), &got)?;
    let got = session.call(tpm, &mut log, read(&NO_AUTH, ENCRYPT));
    check("read in a policy session", good(&got), &got)?;

    // The TPM holds what was meant, and the authValue has 29 bytes.
    let got = tpm.ok(Request::NvRead {
        index: NvIndex::new(SEALED).unwrap(),
        auth: Password::new(&AUTH[..29]).unwrap(),
        size: 64,
        offset: 0,
    });
    let same = matches!(&got, Ok(Response::Data { bytes, .. }) if bytes[..64] == VALUE);
    check("read with the password", same, &same)?;
    Ok(log)
}

fn check(name: &str, good: bool, got: &dyn std::fmt::Debug) -> Result<(), String> {
    println!("CHECK {name}: {got:?}");
    good.then_some(()).ok_or(format!("{name}: {got:?}"))
}

fn all(
    binary: &str,
    dir: &Path,
    transcript: Option<&String>,
    log: Option<&String>,
) -> Result<(), String> {
    let mut tpm = Tpm::start(binary, &dir.join("enrolled"))?;
    let (public, enrolled) = tpm.name()?;
    let hex: String = enrolled.iter().map(|b| format!("{b:02x}")).collect();
    println!("EK-NAME {hex}");
    tpm.define(WRITTEN)?;
    tpm.define(UNWRITTEN)?;
    tpm.ok(Request::NvWrite {
        index: NvIndex::new(WRITTEN).unwrap(),
        auth: Auth::Password(Password::new(&[]).unwrap()),
        data: &VALUE,
        offset: 0,
    })?;

    // More runs than the TPM has object or session slots: nothing may leak.
    let mut lines = String::new();
    for round in 0..8 {
        lines.clear();
        let got = run(&mut tpm, &enrolled, |_, command, answer| {
            if !answer.is_empty() {
                for bytes in [command, answer] {
                    lines.extend(bytes.iter().map(|b| format!("{b:02x}")));
                    lines.push('\n');
                }
            }
        });
        check(&format!("enrolled TPM, round {round}"), got.is_ok(), &got)?;
    }
    if let Some(path) = transcript {
        std::fs::write(path, &lines).map_err(|e| e.to_string())?;
    }

    // A command changed on its way: the TPM itself refuses it.
    let got = run(&mut tpm, &enrolled, |at, command, answer| {
        if at == 2 && answer.is_empty() {
            *command.last_mut().unwrap() ^= 1; // another PCR selection
        }
    });
    check("changed command", matches!(got, Err(Error::Tpm(_))), &got)?;
    let mut other = enrolled;
    other[33] ^= 1;
    let got = run(&mut tpm, &other, |_, _, _| {});
    check("other enrolled Name", got == Err(Error::OtherKey), &got)?;
    let got = run(&mut tpm, &enrolled, |_, _, _| {});
    check("enrolled TPM after the refusals", got.is_ok(), &got)?;

    let lines = sessions(&mut tpm)?;
    if let Some(path) = log {
        std::fs::write(path, &lines).map_err(|e| e.to_string())?;
    }

    // A replacement TPM, first honest, then showing the enrolled public area.
    let mut replaced = Tpm::start(binary, &dir.join("replaced"))?;
    let got = run(&mut replaced, &enrolled, |_, _, _| {});
    check("replaced TPM", got == Err(Error::OtherKey), &got)?;
    let got = run(&mut replaced, &enrolled, |at, _, answer| {
        if at == 0 && !answer.is_empty() {
            answer[20..142].copy_from_slice(&public);
        }
    });
    check(
        "replaced TPM with the enrolled public area",
        matches!(got, Err(Error::Tpm(_))),
        &got,
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (Some(binary), Some(dir)) = (args.get(1), args.get(2)) else {
        eprintln!("usage: swtpm <swtpm binary> <empty dir> [transcript] [sessions]");
        return ExitCode::from(2);
    };
    match all(binary, Path::new(dir), args.get(3), args.get(4)) {
        Ok(()) => {
            println!("IDENTITY:PASS");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("IDENTITY:FAIL:{e}");
            ExitCode::FAILURE
        }
    }
}

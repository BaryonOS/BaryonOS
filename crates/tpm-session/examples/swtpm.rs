//! The identity proof against a disposable local swtpm (TEST only).
//!
//! Usage: `cargo run -p tpm-session --example swtpm -- <swtpm> <empty dir> [transcript]`.
//! Prints one `CHECK` line per outcome, the EK Name for comparison with an
//! independent tool, then `IDENTITY:PASS`; exits 1 on the first difference.
//! `transcript` receives the exchange that `tests/transcript.rs` replays. All
//! entropy is a fixed public TEST value.
use nieuw_os_tpm_crb::codec::{
    encode, Auth, NvDefinition, NvIndex, Password, Request, Response, MAX_COMMAND, MAX_RESPONSE,
};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};
use tpm_session::{create_ek, ek_name, identify, Error, Name, ENTROPY};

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

fn check(name: &str, good: bool, got: &dyn std::fmt::Debug) -> Result<(), String> {
    println!("CHECK {name}: {got:?}");
    good.then_some(()).ok_or(format!("{name}: {got:?}"))
}

fn all(binary: &str, dir: &Path, transcript: Option<&String>) -> Result<(), String> {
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
        eprintln!("usage: swtpm <swtpm binary> <empty dir> [transcript]");
        return ExitCode::from(2);
    };
    match all(binary, Path::new(dir), args.get(3)) {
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

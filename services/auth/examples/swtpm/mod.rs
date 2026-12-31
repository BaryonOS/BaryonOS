//! A disposable local swtpm (TEST only) as the kernel drives a TPM. Also used by
//! `sdk/examples/window-session/tests/auth_service.rs`, which needs only a part.
#![allow(dead_code)]
use auth_core::protector::{Fault, Tpm};
use nieuw_os_tpm_crb::codec::{self, Password, Request, MAX_COMMAND};
use nieuw_os_tpm_crb::o2::{Answer, Exchange, Op};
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
    /// The ticks of the kernel. They pass only where the harness says so.
    now: u64,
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
            now: 0,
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
        self.extend(if self.recovery {
            &DIGEST_RECOVERY
        } else if self.trial {
            &DIGEST_OPEN
        } else {
            &DIGEST_CLOSED
        });
        self.orderly = Orderly::new();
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
impl Tpm for Swtpm {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        let mut exchange = Exchange::new(op);
        exchange.request_mut().copy_from_slice(request);
        exchange.start().expect("well-formed request");
        let mut bytes = Zeroizing::new([0; MAX_COMMAND]);
        let mut sealed = false;
        while let Some(command) = exchange.command(&mut bytes[..]) {
            if self.confirm.take_if(|at| *at <= self.commands).is_some() {
                sealed = true;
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
            self.orderly.used(self.now);
            let rc = u32::from_be_bytes(response[6..10].try_into().unwrap());
            self.signs += usize::from(rc == 0 && command.bytes()[6..10] == [0, 0, 1, 0x5d]);
            let answer = if rc != 0 {
                self.orderly.failed(Some(op), Some(rc));
                Answer::Refused(rc)
            } else if exchange.raw() {
                Answer::Raw(&response)
            } else {
                Answer::Decoded(command.decode(&response).unwrap_or_else(|error| {
                    panic!(
                        "{op:?} command {:02x?}: {error:?}, {} bytes",
                        &command.bytes()[6..10],
                        response.len()
                    )
                }))
            };
            exchange.accept(answer).expect("protocol");
            response[..].zeroize();
        }
        if sealed {
            self.seal_phase();
        }
        let out = exchange
            .outcome()
            .map_err(|rc| rc.map_or(Fault::Unavailable, Fault::Refused))?;
        self.orderly.succeeded(op);
        reply.copy_from_slice(out);
        Ok(())
    }
}

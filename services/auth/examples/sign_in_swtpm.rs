//! Enrolment and unlock against a disposable local swtpm (TEST only).
//!
//! Usage: `cargo run --example sign_in_swtpm -- <swtpm binary> <empty state dir>`.
//! Every TPM command comes from `nieuw_os_tpm_crb::o2::Exchange`, the code that
//! the kernel drives, and `orderly::Orderly` decides here as in the kernel when
//! `TPM2_Shutdown` follows. No secret is printed. Output: `CHECK` lines, then
//! `SIGNIN:PASS`, or a panic and a non-zero exit status.
use auth_core::protector::{enrol, unlock, Account, Error, Fault, Set, Tpm};
use auth_core::Name;
use keyring_core::o2::records::{Approval, Approvals, Blob, Branch, Seal, State, RECORD_MAX};
use keyring_core::o2::rk::RecoveryKey;
use keyring_core::o2::sets::{select, Pending, Side};
use keyring_core::o2::{policy, recovery, O2Error};
use keyring_core::Drbg;
use nieuw_os_tpm_crb::codec::{self, Password, Request, MAX_COMMAND};
use nieuw_os_tpm_crb::o2::{Answer, Exchange, Op};
use nieuw_os_tpm_crb::orderly::{Orderly, Stop, IDLE};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

const ACCOUNT: u64 = 7;
const SECRET: &[u8] = b"public TEST passphrase";

struct Swtpm {
    child: Child,
    dir: PathBuf,
    data: UnixStream,
    commands: usize,
    /// Answers this command number as if the power had failed.
    cut: Option<usize>,
    orderly: Orderly,
    /// The ticks of the kernel. They pass only where the harness says so.
    now: u64,
}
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
    fn start(binary: &str, dir: &Path) -> Self {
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
        Self {
            child,
            dir: dir.into(),
            data,
            commands: 0,
            cut: None,
            orderly: Orderly::new(),
            now: 0,
        }
    }
    fn control(&self, message: &[u8]) {
        let mut control = connect(&self.dir.join("ctrl"));
        control.write_all(message).unwrap();
        let mut status = [0; 4];
        control.read_exact(&mut status).unwrap();
        assert_eq!(status, [0; 4], "swtpm control command");
    }
    fn submit(&mut self, command: &[u8]) -> Vec<u8> {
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
    fn plain(&mut self, request: Request) {
        let mut bytes = [0; MAX_COMMAND];
        let command = codec::encode(request, &mut bytes).unwrap();
        let response = self.submit(command.bytes());
        command.decode(&response).expect("accepted");
        self.orderly.used(self.now);
    }
    /// The power fails now: CMD_INIT without deleting volatile state, then the
    /// `TPM2_Startup` of the firmware.
    fn power_cut(&mut self, startup: codec::Startup) {
        self.control(&[0, 0, 0, 2, 0, 0, 0, 0]);
        self.plain(Request::Startup(startup));
        self.cut = None;
        self.orderly = Orderly::new();
    }
    /// What the kernel does in each tick without another operation.
    fn idle(&mut self) {
        if self.orderly.due(self.now) {
            self.plain(Request::Shutdown(codec::Startup::Clear));
            self.orderly.accepted();
        }
    }
    /// The system rests, then the power fails or a fatal error resets it.
    fn rest_and_cut(&mut self) {
        self.now += IDLE;
        self.idle();
        self.power_cut(codec::Startup::Clear);
    }
    /// A power-off or a restart straight after the last operation.
    fn power_off(&mut self) {
        if self.orderly.stop(self.now, true) == Stop::Wait {
            self.idle();
            assert_eq!(self.orderly.stop(self.now, true), Stop::Orderly);
        }
        self.power_cut(codec::Startup::Clear);
    }
    /// No profile of the kernel suspends with a TPM yet: only the commands.
    fn suspend(&mut self) {
        self.plain(Request::Shutdown(codec::Startup::State));
        self.power_cut(codec::Startup::State);
    }
    /// TEST only: `TPM2_DictionaryAttackLockReset` with the empty lockoutAuth.
    fn forget_tries(&mut self) {
        let response = self.submit(&[
            0x80, 2, 0, 0, 0, 27, 0, 0, 1, 0x39, 0x40, 0, 0, 0x0A, 0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0,
            0, 0, 0,
        ]);
        assert_eq!(response[6..10], [0; 4], "lock reset");
        assert_eq!(self.limits()[0], 0);
    }
    /// failedTries, maxTries, and the seconds of the interval and the recovery.
    fn limits(&mut self) -> [u32; 4] {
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
    fn extend_phase(&mut self) {
        let auth = Password::new(&[]).unwrap();
        self.plain(Request::PcrExtend {
            pcr: 13,
            auth,
            digest: &[0x5A; 32],
        });
    }
}
impl Drop for Swtpm {
    fn drop(&mut self) {
        // CMD_SHUTDOWN: a sandbox may refuse signals.
        let _ =
            UnixStream::connect(self.dir.join("ctrl")).and_then(|mut c| c.write_all(&[0, 0, 0, 3]));
        let _ = self.child.wait();
    }
}
impl Tpm for Swtpm {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        let mut exchange = Exchange::new(op);
        exchange.request_mut().copy_from_slice(request);
        exchange.start().expect("well-formed request");
        let mut bytes = Zeroizing::new([0; MAX_COMMAND]);
        while let Some(command) = exchange.command(&mut bytes[..]) {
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
        let out = exchange
            .outcome()
            .map_err(|rc| rc.map_or(Fault::Unavailable, Fault::Refused))?;
        self.orderly.succeeded(op);
        reply.copy_from_slice(out);
        Ok(())
    }
}

/// Reports success for every increment without making it, and reads the counter
/// one too low.
struct Stuck<'a>(&'a mut Swtpm);
impl Tpm for Stuck<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if op == Op::EpochAdvance {
            return Ok(());
        }
        self.0.run(op, request, reply)?;
        if op == Op::EpochRead {
            reply[0] -= 1;
        }
        Ok(())
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (binary, dir) = (
        args.next().expect("swtpm binary"),
        args.next().expect("state dir"),
    );
    let mut tpm = Swtpm::start(&binary, Path::new(&dir));
    let mut drbg = Drbg::from_entropy(b"public TEST entropy, never a product seed");
    let rk = RecoveryKey::generate(&mut drbg);
    let mut add = |tpm: &mut Swtpm, number: u64, secret: &[u8], taken: &[u32]| {
        let name = Name::new(b"Ada").unwrap();
        let account = Account {
            number,
            name,
            taken,
            branch: Branch::Closed,
        };
        enrol(tpm, &mut drbg, &account, secret, (1, &rk))
    };
    let mut enrolment = |tpm: &mut Swtpm| add(tpm, ACCOUNT, SECRET, &[]);

    // A power cut at every command of an enrolment: the next one still works.
    let start = tpm.commands;
    enrolment(&mut tpm).expect("enrolment");
    let total = tpm.commands - start;
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let cut_off = enrolment(&mut tpm).err();
        assert_eq!(cut_off, Some(Error::Tpm(Fault::Unavailable)), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
    }
    // An enrolment uses no key with dictionary attack protection.
    assert_eq!(tpm.limits()[0], 0);
    println!("CHECK an enrolment after each of {total} power cuts, none of them counted");

    let (set, u) = enrolment(&mut tpm).expect("enrolment");
    let selected = select(&set.slots(), &[None; 4], ACCOUNT, 0).expect("a complete set");
    assert_eq!((selected.side, selected.pending), (Side::A, Pending::None));
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    tpm.rest_and_cut();
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    println!("CHECK the same key before and after a restart");
    let rcv = set.slots()[3].unwrap();
    assert!(*recovery::open(rcv, ACCOUNT, &rk).expect("recovery") == *u);
    println!("CHECK the recovery key opens the same key without the TPM");

    let refused =
        |out: Result<_, Error>| out.map(|_: auth_core::protector::Secret| ()).unwrap_err();
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), b"wrong")),
        Error::WrongSecret
    );
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), b"")),
        Error::Records(O2Error::EmptySecret)
    );
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    println!("CHECK a wrong and an empty secret are refused, and nothing stays loaded");

    assert_eq!(
        refused(unlock(&mut Stuck(&mut tpm), &set.slots(), SECRET)),
        Error::Tpm(Fault::Unavailable)
    );
    println!("CHECK an increment that did not happen is refused with the right secret");

    tpm.extend_phase();
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), SECRET)),
        Error::NotApproved
    );
    println!("CHECK another system state is refused with the right secret");
    tpm.rest_and_cut();

    let epoch = |tpm: &mut Swtpm| {
        let mut reply = [0; Op::EpochRead.reply_len()];
        tpm.run(Op::EpochRead, &[0], &mut reply).expect("epoch");
        u64::from_le_bytes(reply[..8].try_into().unwrap())
    };
    let mut record = [0; RECORD_MAX];
    let genuine = Approvals::decode(set.slots()[2].unwrap())
        .unwrap()
        .entries()[0];
    let forged = Approval {
        bound: epoch(&mut tpm) + 2,
        approved_policy: [0xA5; 32],
        r: [0xA5; 32],
        s: [0xA5; 32],
        ..genuine
    };
    let length = Approvals::new(&[genuine, forged])
        .unwrap()
        .encode(&mut record);
    let mut slots = set.slots();
    slots[2] = Some(&record[..length]);
    assert!(*unlock(&mut tpm, &slots, SECRET).expect("unlock") == *u);
    assert_eq!(epoch(&mut tpm), genuine.bound);
    println!("CHECK a forged approval does not move the counter");

    // The same with the policy digest that fits the running state: the TPM
    // sees this approval and refuses its signature.
    let mut reply = [0; Op::EpochRead.reply_len()];
    tpm.run(Op::EpochRead, &[0], &mut reply).expect("epoch");
    let mut pcrs = [0; Op::Pcrs.reply_len()];
    tpm.run(Op::Pcrs, &[], &mut pcrs).expect("pcrs");
    let (pcr7, pcr13) = (
        pcrs[..32].try_into().unwrap(),
        pcrs[32..].try_into().unwrap(),
    );
    let fitting = Approval {
        approved_policy: policy::approved(
            &pcr7,
            &pcr13,
            reply[8..].try_into().unwrap(),
            forged.bound,
        ),
        ..forged
    };
    let length = Approvals::new(&[genuine, fitting])
        .unwrap()
        .encode(&mut record);
    let mut slots = set.slots();
    slots[2] = Some(&record[..length]);
    // TPM_RC_SIGNATURE for parameter 2 of VerifySignature: no attempt is spent.
    assert_eq!(
        refused(unlock(&mut tpm, &slots, SECRET)),
        Error::Tpm(Fault::Refused(0x2DB))
    );
    assert_eq!(epoch(&mut tpm), genuine.bound);
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    println!("CHECK a forged approval that fits the state blocks the unlock and nothing else");

    let long = Blob::new(&[0xA5; 128]).unwrap();
    let state = State::decode(set.slots()[0].unwrap()).unwrap();
    let seal = Seal::decode(set.slots()[1].unwrap()).unwrap();
    let long_pak = State {
        pak_public: long,
        pak_name: policy::name(long.as_slice()),
        ..state
    };
    let long_blob = Seal {
        blob_public: long,
        ..seal
    };
    let long_eao = Seal {
        eao_public: long,
        ..seal
    };
    for (slot, area) in ["PAK", "sealed object", "EAO"].into_iter().enumerate() {
        let mut record = [0; RECORD_MAX];
        let length = match slot {
            0 => long_pak.encode(&mut record),
            1 => long_blob.encode(&mut record),
            _ => long_eao.encode(&mut record),
        };
        let mut slots = set.slots();
        slots[slot.min(1)] = Some(&record[..length]);
        assert_eq!(
            refused(unlock(&mut tpm, &slots, SECRET)),
            Error::Records(O2Error::Format),
            "{area}"
        );
    }
    println!("CHECK an over-long public area is a format error");

    let mut damaged = [0; RECORD_MAX];
    let seal = set.slots()[1].unwrap();
    damaged[..seal.len()].copy_from_slice(seal);
    damaged[200] ^= 1; // inside the private area of the sealed object
    let mut slots = set.slots();
    slots[1] = Some(&damaged[..seal.len()]);
    let error = refused(unlock(&mut tpm, &slots, SECRET));
    assert!(
        matches!(error, Error::TpmChanged | Error::Tpm(Fault::Refused(_))),
        "{error:?}"
    );
    println!("CHECK an altered record is refused: {error:?}");

    // A second enrolment replaces the counter, whose name covers the new EAO.
    let (second, _) = enrolment(&mut tpm).expect("second enrolment");
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), SECRET)),
        Error::TpmChanged
    );
    unlock(&mut tpm, &second.slots(), SECRET).expect("unlock of the second set");
    println!("CHECK a replaced enrolment no longer opens");

    // Issue 1741: every account has its own counter.
    let index = |set: &Set| State::decode(set.slots()[0].unwrap()).unwrap().epoch_index;
    let mut taken = vec![index(&second)];
    let other = b"another TEST passphrase";
    let start = tpm.commands;
    let (guest, guest_u) = add(&mut tpm, 8, other, &taken).expect("another account");
    let total = tpm.commands - start;
    assert_ne!(index(&guest), taken[0]);
    tpm.rest_and_cut();
    tpm.forget_tries();
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let cut_off = add(&mut tpm, 8, other, &taken).err();
        assert_eq!(cut_off, Some(Error::Tpm(Fault::Unavailable)), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
        unlock(&mut tpm, &second.slots(), SECRET).expect("the first account");
        tpm.rest_and_cut();
    }
    assert_eq!(tpm.limits()[0], 0);
    println!("CHECK {total} power cuts while an account is added leave the first one able to open");
    // The last of those enrolments replaced the index of `guest`, which no
    // stored set named.
    assert_eq!(
        refused(unlock(&mut tpm, &guest.slots(), other)),
        Error::TpmChanged
    );
    let (guest, new_u) = add(&mut tpm, 8, other, &taken).expect("another account");
    assert!(*new_u != *guest_u);
    taken.push(index(&guest));
    assert!(*unlock(&mut tpm, &guest.slots(), other).expect("unlock") == *new_u);
    for (set, secret) in [(&second, &other[..]), (&guest, SECRET)] {
        assert_eq!(
            refused(unlock(&mut tpm, &set.slots(), secret)),
            Error::WrongSecret
        );
    }
    println!("CHECK two accounts open with their own secret and not with the other one");
    for number in 9..15 {
        let (set, _) = add(&mut tpm, number, other, &taken).expect("up to eight accounts");
        assert!(!taken.contains(&index(&set)));
        taken.push(index(&set));
    }
    let before = tpm.commands;
    assert_eq!(add(&mut tpm, 15, other, &taken).err(), Some(Error::Full));
    assert_eq!(tpm.commands, before);
    unlock(&mut tpm, &second.slots(), SECRET).expect("the first account");
    unlock(&mut tpm, &guest.slots(), other).expect("the second account");
    println!("CHECK eight accounts have their own counter, and a ninth is refused");

    // Issue 1675: more stops than the TPM allows failed attempts, each straight
    // after an unlock with the right secret.
    let allowed = tpm.limits()[1];
    type StopKind = fn(&mut Swtpm);
    let stops: [(&str, StopKind); 3] = [
        ("power cuts or automatic resets", Swtpm::rest_and_cut),
        ("power-offs or restarts", Swtpm::power_off),
        ("suspends", Swtpm::suspend),
    ];
    for (name, stop) in stops {
        tpm.forget_tries();
        for round in 0..=allowed {
            unlock(&mut tpm, &second.slots(), SECRET).expect(name);
            stop(&mut tpm);
            assert_eq!(tpm.limits()[0], 0, "{name}, round {round}");
        }
        unlock(&mut tpm, &second.slots(), SECRET).expect(name);
        println!(
            "CHECK the right secret opens after {} {name}, {allowed} attempts allowed",
            allowed + 1
        );
    }

    // No command after a wrong secret, so the stop counts as well. After the
    // right one it is sent again.
    let cut: StopKind = |tpm| tpm.power_cut(codec::Startup::Clear);
    for (name, stop) in [
        ("rest", Swtpm::rest_and_cut as StopKind),
        ("cut", cut),
        stops[1],
    ] {
        for (right_after, tries) in [(false, 2), (true, if name == "cut" { 2 } else { 1 })] {
            tpm.forget_tries();
            assert_eq!(
                refused(unlock(&mut tpm, &second.slots(), b"wrong")),
                Error::WrongSecret
            );
            if right_after {
                unlock(&mut tpm, &second.slots(), SECRET).expect(name);
            }
            stop(&mut tpm);
            assert_eq!(tpm.limits()[0], tries, "{name}, then right: {right_after}");
        }
    }
    println!(
        "CHECK a wrong secret and the stop after it count, and after the right one only the wrong"
    );

    // Control: the same cuts without the command lock the right secret out.
    tpm.forget_tries();
    let mut cuts = 0;
    let lockout = loop {
        match unlock(&mut tpm, &second.slots(), SECRET) {
            Ok(_) if cuts <= allowed => cuts += 1,
            other => break refused(other),
        }
        tpm.power_cut(codec::Startup::Clear);
    };
    assert_eq!((lockout, cuts), (Error::Lockout, allowed));
    println!("CHECK control: without the command {cuts} power cuts lock the right secret out");
    tpm.forget_tries();

    let mut tries = 0;
    let lockout = loop {
        match refused(unlock(&mut tpm, &second.slots(), b"guess")) {
            Error::WrongSecret if tries < 100 => tries += 1,
            other => break other,
        }
    };
    assert_eq!(lockout, Error::Lockout);
    assert_eq!(
        refused(unlock(&mut tpm, &second.slots(), SECRET)),
        Error::Lockout
    );
    println!("CHECK the TPM locks out after {tries} wrong secrets, also for the right one");
    println!("SIGNIN:PASS");
}

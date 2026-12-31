//! The keyed exchange of `nieuw_os_tpm_crb::o2` against a disposable local
//! swtpm (TEST only), with the principal's side made from this crate.
//!
//! Usage: `cargo run -p tpm-session --example exchange -- <swtpm> <empty dir>`.
//! Prints one `CHECK` line per outcome, then `EXCHANGE:PASS`; exits 1 on the
//! first difference. Every key, nonce and secret is a public TEST value.
use nieuw_os_tpm_crb::codec::{
    encode, EkKind, EkPublic, KeyedCommand, Request, EAO_PUBLIC, EPOCH_ATTRIBUTES, MAX_COMMAND,
    MAX_RESPONSE, PAK_PUBLIC, SEALED_PUBLIC,
};
use nieuw_os_tpm_crb::o2::{wrapped, Answer, Exchange, Op, EPOCH_FIRST, PHASES};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::ExitCode;
use tpm_session::{cp_hash, create_ek, ek_kind, ek_name, identify, name, salt};
use tpm_session::{AuthValue, EkName, Error, Name, Role, Sent, SessionKey, ENTROPY, SECRET};

mod common;
use common::Tpm;

const NO_AUTH: D32 = [0; 32];
const OWNER: [u8; 4] = [0x40, 0, 0, 1];
const DECRYPT: u8 = 0x20;
const ENCRYPT: u8 = 0x40;
const RETRY: u32 = 0x922;
/// The epoch counter of one account; not the first, which a zero would name.
const EPOCH: u8 = 5;

type D32 = [u8; 32];

fn sha(parts: &[&[u8]]) -> D32 {
    let mut hash = Sha256::new();
    parts.iter().for_each(|part| hash.update(part));
    hash.finalize().into()
}
/// `PolicyUpdate` (Part 3, 23.2.3).
fn extend(old: D32, code: u32, a: &[u8], b: Option<&[u8]>) -> D32 {
    let one = sha(&[&old, &code.to_be_bytes(), a]);
    b.map_or(one, |b| sha(&[&one, b]))
}

/// What the principal knows before an operation.
struct Principal<'a> {
    ek: EkName,
    op: Op,
    /// The request without secrets, for the kernel.
    request: &'a [u8],
    /// The authValue of the object that the operation creates or uses.
    auth: D32,
    /// Data to seal; for `CreateEao` its fixed data.
    data: &'a [u8],
    /// Name of the key, sealed object or index that the operation uses.
    name: Name,
}

/// Every command passes here on its way to the TPM and back.
type Bus<'a> = dyn FnMut(&mut Tpm, usize, &[u8]) -> Vec<u8> + 'a;

fn direct(tpm: &mut Tpm, _: usize, command: &[u8]) -> Vec<u8> {
    let mut answer = [0; MAX_RESPONSE];
    let size = tpm.submit(command, &mut answer).expect("swtpm");
    answer[..size].to_vec()
}
fn code(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[6..10].try_into().unwrap())
}
/// Takes the first of several complete answers.
fn split<'a>(heard: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let size = heard.get(2..6).ok_or("no answer")?;
    let size = u32::from_be_bytes(size.try_into().unwrap()) as usize;
    let (first, rest) = heard.split_at_checked(size).ok_or("short answer")?;
    *heard = rest;
    Ok(first)
}
/// The contents of the first sized field at `at`.
fn sized(bytes: &[u8], at: usize) -> Result<&[u8], String> {
    let field = bytes.get(at..).and_then(|b| b.split_first_chunk::<2>());
    let (size, rest) = field.ok_or("no field")?;
    let size = usize::from(u16::from_be_bytes(*size));
    Ok(rest.get(..size).ok_or("short field")?)
}

impl Principal<'_> {
    /// The parameters of the last answer, or of every signature, or `U`. `stop` ends the operation at
    /// that question, as a power-off or the end of the process does.
    fn run(&self, tpm: &mut Tpm, stop: usize, bus: &mut Bus) -> Result<Vec<u8>, String> {
        let mut exchange = Exchange::keyed(self.op, &self.ek);
        exchange.request_mut().copy_from_slice(self.request);
        exchange.start().map_err(|e| format!("{e:?}"))?;
        let mut at = 0;
        let mut turn = |tpm: &mut Tpm, exchange: &mut Exchange| -> Result<(), String> {
            let mut buffer = [0; MAX_COMMAND];
            while !exchange.waiting() {
                let Some(command) = exchange.command(&mut buffer) else {
                    break;
                };
                let command = command.map_err(|e| format!("{e:?}"))?;
                let answer = bus(tpm, at, command.bytes());
                at += 1;
                let rc = code(&answer);
                let answer = if rc != 0 {
                    Ok(Answer::Refused(rc))
                } else if exchange.raw() {
                    // The transport of the kernel does this check.
                    command.check(&answer).map(|()| Answer::Raw(&answer))
                } else {
                    command.decode(&answer).map(Answer::Decoded)
                };
                let accepted = answer.and_then(|answer| exchange.accept(answer));
                if let Err(e) = accepted {
                    exchange.abort();
                    return Err(format!("{e:?}"));
                }
            }
            Ok(())
        };
        let result = self.talk(tpm, &mut exchange, stop, &mut turn);
        if result.is_err() {
            exchange.abort();
            // The flushes; an answer that is no use ends them as well.
            while exchange.command(&mut [0; MAX_COMMAND]).is_some() {
                let _ = turn(tpm, &mut exchange);
            }
        }
        result
    }

    fn talk(
        &self,
        tpm: &mut Tpm,
        exchange: &mut Exchange,
        stop: usize,
        turn: &mut dyn FnMut(&mut Tpm, &mut Exchange) -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        let mut buffer = [0; MAX_COMMAND];
        let first_nonce = [0x10; 32];
        turn(tpm, exchange)?;
        // The endorsement key: only its enrolled Name makes it one.
        let (number, heard, _) = exchange
            .question(&mut buffer)
            .ok_or("no first question")?
            .map_err(|e| format!("{e:?}"))?;
        // `ReadPublic` of a stored RSA key names no handle before it.
        let at = if ek_kind(&self.ek) != Some(EkKind::Rsa2048) {
            18
        } else {
            10
        };
        let public = EkPublic::new(sized(heard, at)?).map_err(|e| format!("{e:?}"))?;
        let (salt, opening) =
            salt::<()>([0x42; SECRET].into(), &public, &self.ek).map_err(|e| format!("{e:?}"))?;
        if stop == 0 {
            return Err("stopped".into());
        }
        exchange
            .answer(number, &[opening.bytes(), &first_nonce].concat())
            .map_err(|e| format!("{e:?}"))?;
        turn(tpm, exchange)?;

        let auth = AuthValue::new(&self.auth);
        let empty = AuthValue::EMPTY;
        let nonce = {
            let shown = exchange.question(&mut buffer).ok_or("no session")?;
            let (_, heard, _) = shown.map_err(|e| format!("{e:?}"))?;
            heard.get(16..48).ok_or("start size")?.try_into().unwrap()
        };
        let mut key = SessionKey::new(salt, &nonce, &first_nonce);
        let mut srk = Vec::new();
        let mut index = self.name;
        let mut sent: Option<(Sent<'_>, Vec<u8>)> = None;
        let (mut result, mut signatures) = (Vec::new(), Vec::new());
        for question in 1.. {
            let shown = exchange.question(&mut buffer);
            let (mut heard, command) = match shown {
                Some(shown) => {
                    let (number, heard, command) = shown.map_err(|e| format!("{e:?}"))?;
                    (heard, Some((number, command)))
                }
                None => (exchange.outcome().map_err(|rc| format!("{rc:x?}"))?, None),
            };
            if question == 1 {
                split(&mut heard)?;
            }
            if let Some((sent, command)) = sent.take() {
                let answer = split(&mut heard)?;
                let command = KeyedCommand::new(&command).map_err(|e| format!("{e:?}"))?;
                let trailer = command.answer(answer).map_err(|e| format!("{e:?}"))?;
                let accepted = sent.accept(&trailer).map_err(|e| format!("{e:?}"))?;
                result = if command.attributes & ENCRYPT != 0 {
                    accepted.open::<32>().ok_or("answer size")?.to_vec()
                } else if command.code == 0x15d {
                    signatures.extend(accepted.parameters());
                    signatures.clone()
                } else {
                    accepted.parameters().to_vec()
                };
                if command.code == 0x131 {
                    srk = name(sized(&result, 0)?).to_vec();
                }
            }
            if !heard.is_empty() {
                // Not authentic by itself: the TPM refuses the next command
                // when the Name in its cpHash is another one.
                index = name(sized(split(&mut heard)?, 10)?);
            }
            let Some((number, command)) = command else {
                return Ok(result);
            };
            if question == stop {
                return Err("stopped".into());
            }
            let mut bytes = command.bytes().to_vec();
            let shown = KeyedCommand::new(command.bytes()).map_err(|e| format!("{e:?}"))?;
            let (names, role): (Vec<&[u8]>, _) = match shown.code {
                0x17e | 0x17a => (vec![], Role::Audit),
                0x177 => (vec![&self.name], Role::Audit),
                0x14e => (vec![&index, &index], Role::Value(&empty)),
                0x122 => (vec![&OWNER, &index], Role::Value(&empty)),
                0x12a | 0x131 => (vec![&OWNER], Role::Value(&empty)),
                0x153 => (vec![&srk], Role::Value(&empty)),
                0x151 => (vec![&self.name, &shown.handles[4..]], Role::Value(&auth)),
                0x15d | 0x15e => (vec![&self.name], Role::Value(&auth)),
                other => return Err(format!("command {other:x}")),
            };
            let mut parameters = shown.parameters.to_vec();
            let secret = if shown.attributes & DECRYPT != 0 {
                let sensitive = [
                    &[0, 32][..],
                    &self.auth,
                    &(self.data.len() as u16).to_be_bytes(),
                    self.data,
                ]
                .concat();
                let place = &mut parameters[2..2 + sensitive.len()];
                place.copy_from_slice(&sensitive);
                Some(place)
            } else {
                None
            };
            let size = secret.as_ref().map_or(0, |place| place.len());
            let turn_key = key.turn(role, secret);
            let nonce = turn_key.nonce();
            let hash = cp_hash(shown.code, &names, &parameters);
            let (hmac, waits) = turn_key
                .sign(&hash, shown.attributes)
                .ok_or("a secret in clear")?;
            let secret = parameters.get(2..2 + size).unwrap_or(&[]);
            let answer = [&nonce[..], &hmac, secret].concat();
            // The parts that the answer covers do not depend on these fields.
            let tail = bytes.len() - parameters.len();
            bytes[tail..].copy_from_slice(&parameters);
            sent = Some((waits, bytes));
            exchange
                .answer(number, &answer)
                .map_err(|e| format!("{e:?}"))?;
            turn(tpm, exchange)?;
        }
        unreachable!()
    }
}

/// Handles of loaded objects and sessions (Part 3, 30.2).
fn loaded(tpm: &mut Tpm) -> Vec<u32> {
    let mut all = Vec::new();
    for first in [0x8000_0000u32, 0x0200_0000, 0x0300_0000] {
        let mut command = vec![0x80, 1, 0, 0, 0, 22, 0, 0, 1, 0x7a, 0, 0, 0, 1];
        command.extend(first.to_be_bytes());
        command.extend([0, 0, 0, 16]);
        let answer = direct(tpm, 0, &command);
        all.extend(
            answer[19..]
                .chunks(4)
                .map(|h| u32::from_be_bytes(h.try_into().unwrap())),
        );
    }
    all
}
fn flush_all(tpm: &mut Tpm) {
    for handle in loaded(tpm) {
        let mut command = vec![0x80, 1, 0, 0, 0, 14, 0, 0, 1, 0x65];
        command.extend(handle.to_be_bytes());
        direct(tpm, 0, &command);
    }
}
/// `DictionaryAttackLockReset` with the empty lockoutAuth.
fn reset_attempts(tpm: &mut Tpm) -> Result<(), String> {
    let mut command = vec![0x80, 2, 0, 0, 0, 27, 0, 0, 1, 0x39, 0x40, 0, 0, 0x0a];
    command.extend([0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 0, 0, 0]);
    let answer = direct(tpm, 0, &command);
    (code(&answer) == 0)
        .then_some(())
        .ok_or("lock reset".into())
}
/// `PCR_Extend` of PCR 13, the loader's part.
fn hand_over(tpm: &mut Tpm, event: &[u8]) -> Result<(), String> {
    let mut command = vec![0x80, 2, 0, 0, 0, 65, 0, 0, 1, 0x82, 0, 0, 0, 13];
    command.extend([0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 0, 0, 0]);
    command.extend([0, 0, 0, 1, 0, 0x0b]);
    command.extend(sha(&[event]));
    let answer = direct(tpm, 0, &command);
    (code(&answer) == 0).then_some(()).ok_or("extend".into())
}
/// An unbound, unsalted HMAC session (Part 3, 11.1).
fn foreign_session(tpm: &mut Tpm) -> [u8; 4] {
    let mut command = vec![0x80, 1, 0, 0, 0, 45, 0, 0, 1, 0x76];
    command.extend([0x40, 0, 0, 7, 0x40, 0, 0, 7, 0, 16]);
    command.extend([0x77; 16]);
    command.extend([0, 0, 0, 0, 0x0a, 0, 0x0b, 0, 0x0b]);
    let answer = direct(tpm, 0, &command);
    answer[10..14].try_into().expect("session")
}
/// The TPM itself has to refuse the command: 0x9A2 (`TPM_RC_BAD_AUTH`) by its HMAC, or
/// 0x12F (`TPM_RC_AUTH_UNAVAILABLE`), because only a policy opens a sealed object.
fn good_refusal(label: &str, got: &Result<Vec<u8>, String>) -> Result<(), String> {
    let code = if label == "Unseal" { "12f" } else { "9a2" };
    (*got == Err(format!("Some({code})")))
        .then_some(())
        .ok_or(format!("{label}: {got:02x?}"))
}
fn check(name: &str, good: bool, got: &dyn std::fmt::Debug) -> Result<(), String> {
    println!("CHECK {name}: {got:02x?}");
    good.then_some(()).ok_or(format!("failed: {name}"))
}

/// The wrapped form of `o2` from the parameters of `Create`.
fn wrap(parameters: &[u8], public: usize) -> Result<Vec<u8>, String> {
    let private = sized(parameters, 0)?;
    let area = sized(parameters, 2 + private.len())?;
    let mut out = area.to_vec();
    out.extend((private.len() as u16).to_le_bytes());
    out.extend(private);
    out.resize(wrapped(public), 0);
    (area.len() == public)
        .then_some(out)
        .ok_or("public size".into())
}

/// The Name of the endorsement key, after a proof that also stores an RSA key in the TPM.
fn enrol(
    submit: &mut impl FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, String>,
    kind: EkKind,
) -> Result<EkName, String> {
    let (handle, public) = create_ek(submit, kind).map_err(|e| format!("{e:?}"))?;
    let mut buffer = [0; MAX_COMMAND];
    let flush = encode(Request::FlushObject { handle }, &mut buffer).unwrap();
    submit(flush.bytes(), &mut [0; MAX_RESPONSE])?;
    let ek = ek_name(&public);
    let p384 = create_ek(submit, EkKind::P384).map(|(handle, _)| handle);
    if let Ok(handle) = p384 {
        let flush = encode(Request::FlushObject { handle }, &mut buffer).unwrap();
        submit(flush.bytes(), &mut [0; MAX_RESPONSE])?;
    }
    let proof = identify(submit, &mut [0x42; ENTROPY], &ek, 13, |session| {
        // The weaker kind is only for a TPM that says in the session that it has no P-384.
        match session.strongest(&ek) {
            Err(Error::Hidden) if kind == EkKind::Rsa2048 && p384.is_ok() => Ok(true),
            Ok(()) => Ok(kind != EkKind::Rsa2048 || p384.is_err()),
            other => other.map(|()| false),
        }
    });
    let (_, right) = proof.map_err(|e| format!("{e:?}"))?;
    check(
        "the TPM names its strongest key in the session",
        right,
        &kind,
    )?;
    Ok(ek)
}

fn all(binary: &str, dir: &Path, kind: EkKind) -> Result<(), String> {
    let mut tpm = Tpm::start(binary, dir)?;
    let tpm = &mut tpm;
    let ek = {
        let mut submit = |c: &[u8], r: &mut [u8; MAX_RESPONSE]| tpm.submit(c, r);
        enrol(&mut submit, kind)?
    };
    flush_all(tpm);
    // Each authValue ends in zeros, which a TPM leaves out (Part 1, 19.6.5).
    let secret = |byte| {
        let mut auth = [byte; 32];
        auth[30..].fill(0);
        auth
    };
    let (pak_auth, eao_auth, item_auth, u) = (secret(0xa1), secret(0xa2), secret(0xa3), [0xa4; 32]);
    let mut traffic = Vec::new();
    let mut listen = |tpm: &mut Tpm, _: usize, command: &[u8]| {
        let answer = direct(tpm, 0, command);
        traffic.extend_from_slice(command);
        traffic.extend_from_slice(&answer);
        answer
    };
    let plain = |op, request, auth, name| Principal {
        ek,
        op,
        request,
        auth,
        data: &[],
        name,
    };
    const ON: usize = usize::MAX;
    let none = [0; 34];

    let mut create = plain(Op::CreateEao, &[], eao_auth, none);
    create.data = &[0];
    let eao = wrap(&create.run(tpm, ON, &mut listen)?, EAO_PUBLIC)?;
    let eao_name = name(&eao[..EAO_PUBLIC]);
    let pak = wrap(
        &plain(Op::CreatePak, &[], pak_auth, none).run(tpm, ON, &mut listen)?,
        PAK_PUBLIC,
    )?;
    let pak_name = name(&pak[..PAK_PUBLIC]);

    // The epoch index, twice: an interrupted enrolment left the first one.
    let secret = extend([0; 32], 0x151, &eao_name, Some(&[]));
    let policy = extend(secret, 0x16c, &0x134u32.to_be_bytes(), None);
    let index = |written: u32| {
        let mut area = (EPOCH_FIRST + u32::from(EPOCH)).to_be_bytes().to_vec();
        area.extend([0, 0x0b]);
        area.extend((EPOCH_ATTRIBUTES | written << 29).to_be_bytes());
        area.extend([0, 32]);
        area.extend(policy);
        area.extend([0, 8]);
        name(&area)
    };
    let request = [&policy[..], &[EPOCH]].concat();
    let define = plain(Op::DefineEpoch, &request, NO_AUTH, none);
    let request = [&eao[..], &[EPOCH]].concat();
    let advance = plain(Op::EpochAdvance, &request, eao_auth, eao_name);
    define.run(tpm, ON, &mut listen)?;
    advance.run(tpm, ON, &mut listen)?;
    define.run(tpm, ON, &mut listen)?;
    advance.run(tpm, ON, &mut listen)?;
    let read = plain(Op::EpochRead, &[EPOCH], NO_AUTH, none);
    let count = |got: &[u8]| u64::from_be_bytes(got[2..10].try_into().unwrap());
    let before = count(&read.run(tpm, ON, &mut listen)?);
    advance.run(tpm, ON, &mut listen)?;
    let epoch = count(&read.run(tpm, ON, &mut listen)?);
    check("epoch counts by one", epoch == before + 1, &(before, epoch))?;

    let request = [&3u32.to_le_bytes()[..], &pak, &[EPOCH]].concat();
    let approve = plain(Op::Approve, &request, pak_auth, pak_name);
    let got = approve.run(tpm, ON, &mut listen);
    check(
        "no approval before an ordinary start",
        got == Err("None".into()),
        &got,
    )?;
    hand_over(tpm, b"BARYON-TRIAL-CLOSED-V1")?;
    let pcrs = plain(Op::Pcrs, &[], NO_AUTH, none).run(tpm, ON, &mut listen)?;
    let (pcr7, pcr13) = (&pcrs[20..52], &pcrs[54..86]);
    let state = extend(
        [0; 32],
        0x17f,
        &[
            &[0, 0, 0, 1, 0, 0x0b, 3, 0x80, 0x20, 0],
            &sha(&[pcr7, pcr13])[..],
        ]
        .concat(),
        None,
    );
    let operand = sha(&[&epoch.to_be_bytes(), &[0, 0, 0, 9]]);
    let approved = extend(state, 0x149, &[&operand[..], &index(1)].concat(), None);
    check("an ordinary start", pcr13 == PHASES[0], &pcr13)?;
    let reference = [&b"baryon-o2-u"[..], &3u32.to_le_bytes()].concat();
    let key = extend([0; 32], 0x16a, &pak_name, Some(&reference));
    let item_policy = extend(key, 0x16b, &[], None);

    let mut seal = plain(Op::Seal, &item_policy, item_auth, none);
    seal.data = &u;
    let item = wrap(&seal.run(tpm, ON, &mut listen)?, SEALED_PUBLIC)?;
    let digest = sha(&[&approved, &reference]);
    let signature = approve.run(tpm, ON, &mut listen)?;
    check(
        "three approvals",
        signature.len() == 3 * 36,
        &signature.len(),
    )?;
    let mac = &signature[4..36];
    let request = [
        &approved[..],
        &digest,
        mac,
        &epoch.to_le_bytes(),
        &reference,
        &pak,
        &item,
        &[EPOCH],
    ]
    .concat();
    let unseal = plain(
        Op::Unseal,
        &request,
        item_auth,
        name(&item[..SEALED_PUBLIC]),
    );
    let mut steps = 0;
    let got = unseal.run(tpm, ON, &mut |tpm, at, command| {
        steps = at + 1;
        listen(tpm, at, command)
    });
    check("unseal", got == Ok(u.to_vec()), &(steps, &got))?;
    check("nothing stays loaded", loaded(tpm).is_empty(), &loaded(tpm))?;

    // Leak rule: no secret is in the traffic. The control shows that the search
    // finds one: the encrypted form differs from the password form only there.
    let found = |traffic: &[u8], secret: &[u8]| traffic.windows(30).any(|w| w == &secret[..30]);
    let all = [&pak_auth, &eao_auth, &item_auth, &u];
    let bad = all.iter().filter(|s| found(&traffic, &s[..])).count();
    check("no secret in the traffic", bad == 0, &(traffic.len(), bad))?;
    let mut control = Exchange::new(Op::Seal);
    control
        .request_mut()
        .copy_from_slice(&[item_auth, item_policy, u].concat());
    control.start().unwrap();
    let mut open = Vec::new();
    let mut buffer = [0; MAX_COMMAND];
    while let Some(command) = control.command(&mut buffer) {
        let command = command.unwrap();
        let answer = direct(tpm, 0, command.bytes());
        open.extend_from_slice(command.bytes());
        let answer = if control.raw() {
            Answer::Raw(&answer)
        } else {
            Answer::Decoded(command.decode(&answer).unwrap())
        };
        control.accept(answer).unwrap();
    }
    let both = found(&open, &item_auth) && found(&open, &u);
    check("the search finds a password", both, &both)?;

    let pcrs = plain(Op::Pcrs, &[], NO_AUTH, none);
    let create_pak = plain(Op::CreatePak, &[], pak_auth, none);

    // `TPM_RC_RETRY` once at each command, as a TPM gives after a rest: the same
    // bytes go again, without another question.
    for refused in 0..steps {
        let mut first: Option<Vec<u8>> = None;
        let got = unseal.run(tpm, ON, &mut |tpm, at, command| {
            if at == refused {
                first = Some(command.to_vec());
                return [&[0x80, 1, 0, 0, 0, 10][..], &RETRY.to_be_bytes()].concat();
            }
            let same = at != refused + 1 || first.as_deref() == Some(command);
            assert!(same, "another command after the refusal");
            direct(tpm, at, command)
        });
        if got != Ok(u.to_vec()) || !loaded(tpm).is_empty() {
            return Err(format!("retry at {refused}: {got:?}"));
        }
    }
    check("a retry at every command of an unlock", true, &steps)?;

    let operations: [(&str, &Principal); 8] = [
        ("Pcrs", &pcrs),
        ("EpochRead", &read),
        ("CreatePak", &create_pak),
        ("CreateEao", &create),
        ("Seal", &seal),
        ("Approve", &approve),
        ("Unseal", &unseal),
        ("EpochAdvance", &advance),
    ];

    // Another TPM.
    let mut other = plain(Op::Pcrs, &[], NO_AUTH, none);
    other.ek[33] ^= 1;
    let got = other.run(tpm, ON, &mut direct);
    check(
        "another endorsement key",
        // A stored key with another Name is not even used by the kernel.
        got == Err(match kind {
            EkKind::P384 | EkKind::P384Sha256 => "OtherKey".into(),
            EkKind::Rsa2048 => "no first question".into(),
        }),
        &got,
    )?;

    // Another parent for a new object: a key whose private part someone knows.
    let got = seal.run(tpm, ON, &mut |tpm, at, command| {
        let mut answer = direct(tpm, at, command);
        if let (0x131, Ok(shown)) = (code(command), KeyedCommand::new(command)) {
            // The same template under the null hierarchy, by password.
            let mut other = vec![0x80, 2, 0, 0, 0, 0, 0, 0, 1, 0x31];
            other.extend([0x40, 0, 0, 7, 0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 1, 0, 0]);
            other.extend(shown.parameters);
            let size = other.len() as u32;
            other[2..6].copy_from_slice(&size.to_be_bytes());
            let other = direct(tpm, at, &other);
            assert_eq!(code(&other), 0);
            answer[10..14].copy_from_slice(&other[10..14]);
        }
        answer
    });
    check("another parent", got == Err("Some(9a2)".into()), &got)?;
    flush_all(tpm);

    // The right answer to the same command of an earlier session.
    for (label, operation, asked) in [("Pcrs", &pcrs, 0x17e), ("EpochRead", &read, 0x14e)] {
        let mut old = Vec::new();
        operation.run(tpm, ON, &mut |tpm, at, command| {
            let answer = direct(tpm, at, command);
            if code(command) == asked {
                old = answer.clone();
            }
            answer
        })?;
        let got = operation.run(tpm, ON, &mut |tpm, at, command| {
            let answer = direct(tpm, at, command);
            if code(command) == asked {
                old.clone()
            } else {
                answer
            }
        });
        let good = got == Err("Unauthentic".into());
        check(&format!("{label}: a replayed answer"), good, &got)?;
    }

    // Every authorized command, moved to the session of someone else.
    for (label, operation) in operations {
        let got = operation.run(tpm, ON, &mut |tpm, at, command| {
            let mut command = command.to_vec();
            if let Ok(shown) = KeyedCommand::new(&command) {
                let at = 10 + shown.handles.len() + 4;
                command[at..at + 4].copy_from_slice(&foreign_session(tpm));
            }
            direct(tpm, at, &command)
        });
        good_refusal(label, &got)?;
        flush_all(tpm);
        reset_attempts(tpm)?;
    }
    check("the session of someone else", true, &operations.len())?;

    // The one step without proof: the read afterwards shows it.
    let before = count(&read.run(tpm, ON, &mut direct)?);
    let told = advance.run(tpm, ON, &mut |tpm, at, command| {
        if code(command) != 0x134 {
            return direct(tpm, at, command);
        }
        let mut answer = vec![0x80, 2, 0, 0, 0, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, 16];
        answer.extend([0x55; 16]);
        answer.extend([0; 3]);
        answer
    });
    flush_all(tpm);
    let after = count(&read.run(tpm, ON, &mut direct)?);
    check(
        "a dropped increment",
        told.is_ok() && after == before,
        &(before, after, &told),
    )?;

    // An index that is there, reported as absent.
    let got = define.run(tpm, ON, &mut |tpm, at, command| {
        let mut answer = direct(tpm, at, command);
        if code(command) == 0x17a && command[command.len() - 12..][..4] == [0, 0, 0, 1] {
            answer[23..27].copy_from_slice(&(EPOCH_FIRST + u32::from(EPOCH) + 1).to_be_bytes());
        }
        answer
    });
    let kept = count(&read.run(tpm, ON, &mut direct)?) == after;
    check(
        "a hidden index stays",
        got == Err("Unauthentic".into()) && kept,
        &got,
    )?;

    // A stop at every question.
    // How many questions each has, in the order of `operations`.
    let questions = [2, 2, 3, 3, 3, 2, 2, 2];
    for ((label, operation), questions) in operations.into_iter().zip(questions) {
        stops(tpm, label, operation, questions)?;
    }

    // Every byte of every answer, changed on its way. `EpochAdvance` is the last
    // of them, because the epoch of the sealed object is over after it.
    for (label, operation) in operations {
        let mut sizes = Vec::new();
        let right = operation.run(tpm, ON, &mut |tpm, at, command| {
            let answer = direct(tpm, at, command);
            sizes.push(answer.len());
            answer
        })?;
        let (mut harmless, mut total) = (0, 0);
        for (target, size) in sizes.iter().enumerate() {
            for byte in 0..*size {
                let mut keyed = false;
                let got = operation.run(tpm, ON, &mut |tpm, at, command| {
                    let mut answer = direct(tpm, at, command);
                    if at == target {
                        keyed = KeyedCommand::new(command).is_ok();
                        answer[byte] ^= 1;
                    }
                    answer
                });
                total += 1;
                harmless += usize::from(got.is_ok());
                // Only a read or the unlock has a value that has to be the same.
                let fixed = matches!(label, "Pcrs" | "EpochRead" | "Unseal");
                if got
                    .as_ref()
                    .is_ok_and(|got| keyed || fixed && *got != right)
                {
                    return Err(format!("{label}: answer {target}, byte {byte}: {got:02x?}"));
                }
                // The change can hide a handle from the kernel.
                flush_all(tpm);
                reset_attempts(tpm)?;
            }
        }
        check(
            &format!("{label}: changed answers"),
            true,
            &(total, harmless),
        )?;
    }

    // Last: it removes the index of the others.
    stops(tpm, "DefineEpoch", &define, 4)?;
    check("a stop at every question leaves nothing", true, &9)?;
    Ok(())
}

/// `Op::Renew` (ADR-O2-RECOVERY, D3): an account, a restart into recovery, and what
/// someone between the processor and the TPM can do there.
fn renewal(binary: &str, dir: &Path, kind: EkKind) -> Result<(), String> {
    const ON: usize = usize::MAX;
    let mut tpm = Tpm::start(binary, dir)?;
    let ek = {
        let mut submit = |c: &[u8], r: &mut [u8; MAX_RESPONSE]| tpm.submit(c, r);
        enrol(&mut submit, kind)?
    };
    flush_all(&mut tpm);
    let plain = |op, request, auth, name| Principal {
        ek,
        op,
        request,
        auth,
        data: &[],
        name,
    };
    let (pak_auth, eao_auth, none) = ([0xb1; 32], [0xb2; 32], [0; 34]);
    hand_over(&mut tpm, b"BARYON-TRIAL-CLOSED-V1")?;
    let mut create = plain(Op::CreateEao, &[], eao_auth, none);
    create.data = &[0];
    let eao = wrap(&create.run(&mut tpm, ON, &mut direct)?, EAO_PUBLIC)?;
    let eao_name = name(&eao[..EAO_PUBLIC]);
    let create = plain(Op::CreatePak, &[], pak_auth, none);
    let pak = wrap(&create.run(&mut tpm, ON, &mut direct)?, PAK_PUBLIC)?;
    let pak_name = name(&pak[..PAK_PUBLIC]);
    let secret = extend([0; 32], 0x151, &eao_name, Some(&[]));
    let policy = extend(secret, 0x16c, &0x134u32.to_be_bytes(), None);
    let request = [&policy[..], &[EPOCH]].concat();
    plain(Op::DefineEpoch, &request, NO_AUTH, none).run(&mut tpm, ON, &mut direct)?;
    let request = [&eao[..], &[EPOCH]].concat();
    plain(Op::EpochAdvance, &request, eao_auth, eao_name).run(&mut tpm, ON, &mut direct)?;
    let generation = 3u32.to_le_bytes();
    let state = [&42u64.to_le_bytes()[..], &6u64.to_le_bytes(), &[0x5d; 32]].concat();
    let request = [&generation[..], &pak, &[EPOCH]].concat();
    let approvals =
        plain(Op::Approve, &request, pak_auth, pak_name).run(&mut tpm, ON, &mut direct)?;
    let request = [&state[..], &pak, &[EPOCH]].concat();
    let mark = plain(Op::Mark, &request, pak_auth, pak_name).run(&mut tpm, ON, &mut direct)?;
    drop(tpm);

    let mut tpm = Tpm::start(binary, dir)?;
    let tpm = &mut tpm;
    hand_over(tpm, b"BARYON-RECOVERY-V1")?;
    let ask = |approval: &[u8], mark: &[u8]| {
        [&generation[..], &state, approval, mark, &pak, &[EPOCH]].concat()
    };
    let request = ask(&approvals[4..36], &mark[4..36]);
    let renew = plain(Op::Renew, &request, pak_auth, pak_name);
    let mut verified = Vec::new();
    let right = renew.run(tpm, ON, &mut |tpm, at, command| {
        let answer = direct(tpm, at, command);
        if code(command) == 0x177 {
            verified.push(answer.clone());
        }
        answer
    })?;
    // The proof, the approvals and the mark.
    let good = right.len() == 5 * 36 && verified.len() == 2 && loaded(tpm).is_empty();
    check("a renewal", good, &right.len())?;

    // A made-up approval or mark. Then someone on the bus says that the TPM accepted it, with
    // the answer to a right one and with one that has no session: nothing is signed.
    let no_session = {
        let mut answer = vec![0x80, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        answer.extend(&verified[0][14..verified[0].len() - 69]);
        let size = answer.len() as u32;
        answer[2..6].copy_from_slice(&size.to_be_bytes());
        answer
    };
    for wrong in [0, 1] {
        let mut macs = [&approvals[4..36], &mark[4..36]];
        macs[wrong] = &[0xa5; 32];
        let request = ask(macs[0], macs[1]);
        let forged = Principal {
            request: &request,
            ..renew
        };
        for (label, told, expected) in [
            ("refused", None, "Some(2db)"),
            ("an earlier answer", Some(&verified[wrong]), "Unauthentic"),
            ("without a session", Some(&no_session), "Protocol"),
        ] {
            let mut signs = 0;
            let got = forged.run(tpm, ON, &mut |tpm, at, command| {
                let answer = direct(tpm, at, command);
                signs += usize::from(code(command) == 0x15d);
                match told {
                    Some(told) if code(command) == 0x177 && code(&answer) != 0 => told.clone(),
                    _ => answer,
                }
            });
            let good = got == Err(expected.into()) && signs == 1;
            check(
                &format!("a made-up signature {wrong}, {label}"),
                good,
                &(signs, &got),
            )?;
            flush_all(tpm);
        }
    }
    let mut foreign = plain(Op::Renew, &request, [0xb3; 32], pak_name);
    let got = foreign.run(tpm, ON, &mut direct);
    check(
        "a PAK of someone else",
        got == Err("Some(9a2)".into()),
        &got,
    )?;
    foreign.auth = pak_auth;
    stops(tpm, "Renew", &foreign, 10)?;

    // Every byte of every answer, changed on its way.
    let mut sizes = Vec::new();
    renew.run(tpm, ON, &mut |tpm, at, command| {
        let answer = direct(tpm, at, command);
        sizes.push(answer.len());
        answer
    })?;
    let mut total = 0;
    for (target, size) in sizes.iter().enumerate() {
        for byte in 0..*size {
            let mut keyed = false;
            let got = renew.run(tpm, ON, &mut |tpm, at, command| {
                let mut answer = direct(tpm, at, command);
                if at == target {
                    keyed = KeyedCommand::new(command).is_ok();
                    answer[byte] ^= 1;
                }
                answer
            });
            total += 1;
            if got.as_ref().is_ok_and(|got| keyed || *got != right) {
                return Err(format!("Renew: answer {target}, byte {byte}: {got:02x?}"));
            }
            flush_all(tpm);
            reset_attempts(tpm)?;
        }
    }
    check("Renew: changed answers", true, &total)
}

fn stops(
    tpm: &mut Tpm,
    label: &str,
    operation: &Principal,
    questions: usize,
) -> Result<(), String> {
    for stop in 0..questions {
        let got = operation.run(tpm, stop, &mut direct);
        let good = got == Err("stopped".into()) && loaded(tpm).is_empty();
        good.then_some(())
            .ok_or(format!("{label} stop {stop}: {got:?}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [binary, dir] = &args[..] else {
        eprintln!("usage: exchange <swtpm> <empty dir>");
        return ExitCode::from(2);
    };
    let dir = Path::new(dir);
    let done = [
        (EkKind::P384, "p384"),
        (EkKind::P384Sha256, "sha256"),
        (EkKind::Rsa2048, "rsa"),
    ]
    .into_iter()
    .try_for_each(|(kind, name)| {
        println!("KEY {name}");
        let dir = dir.join(name);
        all(binary, &dir.join("all"), kind)?;
        renewal(binary, &dir.join("renewal"), kind)
    });
    match done {
        Ok(()) => {
            println!("EXCHANGE:PASS");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

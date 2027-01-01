//! The O2 operations in a TPM session that is salted to the endorsement key (#2380):
//! whoever reads or changes the traffic between processor and TPM gets no authValue and
//! no `U`, and cannot give this service a wrong value. The kernel sends the commands; the
//! secrets stay here, and here every answer is checked before anything of it is used.
//! The duties are in `docs/contracts/TPM2-CRB.md`, "Exchange authorized by the principal".
use crate::protector::{Fault, Tpm};
use nieuw_os_tpm_crb::codec::{
    EkKind, EkPublic, Error, KeyedCommand, DECRYPT, DIGEST, EAO_PUBLIC, ENCRYPT, MAX_COMMAND,
    PAK_PUBLIC, SEALED_PUBLIC,
};
pub use nieuw_os_tpm_crb::o2::Look;
use nieuw_os_tpm_crb::o2::{wrapped, Op, ANSWER_MAX, CHANGE_AT, EPOCH_FIRST, PHASES};
pub use tpm_session::ENTROPY;
use tpm_session::{cp_hash, ek_kind, ek_name, name, salt, AuthValue, Name, Role, SessionKey};
use zeroize::Zeroizing;

const OWNER: [u8; 4] = [0x40, 0, 0, 1];
/// The largest first parameter with a secret: the size and the value of an authValue and of `U`.
const SENSITIVE: usize = 2 * (2 + DIGEST);
/// The longest answer to a question: nonce, HMAC and an encrypted parameter, or the first one.
pub const ANSWER: usize = ANSWER_MAX;
const _: () = assert!(ANSWER >= 2 * DIGEST + SENSITIVE);

/// The kernel's side. Nothing that passes here is secret.
pub trait Link {
    /// `request` is [`Op::keyed_request`] of the whole one.
    fn begin(&mut self, op: Op, request: &[u8]) -> Result<(), Fault>;
    /// Waits for the next question or the end.
    fn next(&mut self, look: &mut Look) -> Result<(), Fault>;
    fn answer(&mut self, number: u64, bytes: &[u8]) -> Result<(), Fault>;
    /// Ends the operation at a question. The kernel removes what it loaded.
    fn abandon(&mut self);
    /// An ephemeral secret and the first nonce, from the generator of this service. Asked
    /// before [`Self::begin`]: the source can need the TPM itself, which then works for us.
    fn entropy(&mut self) -> Result<Zeroizing<[u8; ENTROPY]>, Fault>;
}

/// The TPM with the enrolled endorsement key and no other, over the link.
pub struct Keyed<L>(pub L);
impl<L: Link> Tpm for Keyed<L> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if request.len() != op.request_len() || reply.len() != op.reply_len() {
            return Err(Fault::Unavailable);
        }
        let random = self.0.entropy()?;
        self.0.begin(op, &request[op.keyed_request()])?;
        match talk(&mut self.0, &random, op, request, reply) {
            Ok(()) => Ok(()),
            Err(Stop::Ended(fault)) => {
                reply.fill(0);
                Err(fault)
            }
            // Not the enrolled TPM, a changed or an old answer, or no use to us.
            Err(Stop::Distrust) => {
                reply.fill(0);
                self.0.abandon();
                Err(Fault::Unavailable)
            }
        }
    }
}

enum Stop {
    /// The kernel has ended the operation.
    Ended(Fault),
    Distrust,
}
impl From<Fault> for Stop {
    fn from(fault: Fault) -> Self {
        Self::Ended(fault)
    }
}
impl From<Error> for Stop {
    fn from(_: Error) -> Self {
        Self::Distrust
    }
}

/// Takes the first of several complete answers.
fn split<'a>(heard: &mut &'a [u8]) -> Result<&'a [u8], Stop> {
    let size = heard.get(2..6).ok_or(Stop::Distrust)?;
    let size = size
        .iter()
        .fold(0, |size, byte| size << 8 | usize::from(*byte));
    let (first, rest) = heard.split_at_checked(size).ok_or(Stop::Distrust)?;
    *heard = rest;
    Ok(first)
}
/// The contents of the sized field at `at`, and where the next one starts.
fn sized(bytes: &[u8], at: usize) -> Result<(&[u8], usize), Stop> {
    let field = bytes.get(at..).and_then(|b| b.split_first_chunk::<2>());
    let (size, rest) = field.ok_or(Stop::Distrust)?;
    let size = usize::from(u16::from_be_bytes(*size));
    Ok((rest.get(..size).ok_or(Stop::Distrust)?, at + 2 + size))
}

/// The Name of the key or object of the request that the operation uses.
fn target(op: Op, request: &[u8]) -> Name {
    let (public, after) = match op {
        Op::EpochAdvance => (EAO_PUBLIC, 0),
        Op::Approve | Op::Mark | Op::Renew | Op::Reapprove | Op::Adopt | Op::Change => {
            (PAK_PUBLIC, 0)
        }
        // It uses the PAK and only loads the object behind it.
        Op::Check => (PAK_PUBLIC, wrapped(SEALED_PUBLIC)),
        Op::Unseal | Op::Share => (SEALED_PUBLIC, 0),
        Op::Replace => (PAK_PUBLIC, wrapped(PAK_PUBLIC)),
        _ => return [0; 34],
    };
    let at = op.number_at() - after - wrapped(public);
    name(&request[at..at + public])
}

/// The signatures that an [`Op::Change`] or [`Op::Replace`] has to make and to verify.
fn asks(request: &[u8]) -> Option<(usize, usize)> {
    let (made, right) = (PHASES.len() + 1, 2);
    match *request.get(CHANGE_AT)? >> 1 {
        0 => Some((made, right)),
        1 => Some((made + PHASES.len(), right)),
        2 => Some((made + PHASES.len(), right + 1)),
        _ => None,
    }
}

fn talk(
    link: &mut impl Link,
    random: &[u8; ENTROPY],
    op: Op,
    request: &[u8],
    reply: &mut [u8],
) -> Result<(), Stop> {
    let mut look = Look::new();
    link.next(&mut look)?;
    if matches!(op, Op::MakeRoom | Op::Prove) {
        // The kernel does these for itself: nothing to authorize and nothing to read.
        let over = look.number() == 0 && look.command().is_empty() && look.heard().is_empty();
        return over.then_some(()).ok_or(Stop::Distrust);
    }
    if op == Op::Interval {
        // Not signed, so only for a text. The kernel checked that it is this property.
        let (_, value) = look.heard().split_last_chunk::<4>().ok_or(Stop::Distrust)?;
        reply.copy_from_slice(&u32::from_be_bytes(*value).to_le_bytes());
        return Ok(());
    }
    // The endorsement key. Only its enrolled Name makes it one: the salt goes to its holder.
    // The Name also says which kind of key it is, so the answer of the TPM chooses nothing.
    let enrolled = look.name().try_into().map_err(|_| Stop::Distrust)?;
    let at = match ek_kind(enrolled).ok_or(Stop::Distrust)? {
        EkKind::P384 | EkKind::P384Sha256 => 18,
        // The TPM has it stored, so no new handle comes first.
        EkKind::Rsa2048 => 10,
    };
    let public = EkPublic::new(sized(look.heard(), at)?.0)?;
    if ek_name(&public) != *enrolled {
        return Err(Stop::Distrust);
    }
    let (secret, nonce) = random.split_first_chunk().ok_or(Stop::Distrust)?;
    let nonce: &[u8; DIGEST] = nonce.try_into().map_err(|_| Stop::Distrust)?;
    let secret = Zeroizing::new(*secret);
    let (salt, opening) = salt::<()>(secret, &public, enrolled).map_err(|_| Stop::Distrust)?;
    let mut answer = [0; ANSWER];
    let opening = opening.bytes();
    answer[..opening.len()].copy_from_slice(opening);
    answer[opening.len()..][..DIGEST].copy_from_slice(nonce);
    link.answer(look.number(), &answer[..opening.len() + DIGEST])?;

    link.next(&mut look)?;
    let start = look.heard();
    let nonce_tpm = start.get(16..16 + DIGEST).and_then(|n| n.try_into().ok());
    let mut key = SessionKey::new(salt, nonce_tpm.ok_or(Stop::Distrust)?, nonce);
    // The rest of these answers comes after that of `StartAuthSession`.
    let mut first = true;
    let empty = AuthValue::EMPTY;
    let auth = match op {
        Op::Pcrs | Op::EpochRead | Op::DefineEpoch | Op::Check => AuthValue::EMPTY,
        // The share has none.
        Op::SealShare | Op::Share => AuthValue::EMPTY,
        _ => AuthValue::new(request[..DIGEST].try_into().map_err(|_| Stop::Distrust)?),
    };
    let mut auth = auth;
    let mut target = target(op, request);
    let (mut srk, mut index) = ([0; 34], [0; 34]);
    let (mut signatures, mut verified) = (0, 0);
    let mut proved = false;
    let mut sent = None;
    let (mut asked, mut asked_len) = ([0; MAX_COMMAND], 0);
    loop {
        let mut heard = look.heard();
        if core::mem::take(&mut first) {
            split(&mut heard)?;
        }
        if let Some(waits) = sent.take() {
            let waits: tpm_session::Sent<'_> = waits;
            let command = KeyedCommand::new(&asked[..asked_len])?;
            let trailer = command.answer(split(&mut heard)?)?;
            let accepted = waits.accept(&trailer).map_err(|_| Stop::Distrust)?;
            let got = accepted.parameters();
            match (op, command.code) {
                (_, 0x131) => srk = name(sized(got, 0)?.0),
                (Op::Pcrs, 0x17e) => pcrs(got, reply)?,
                (Op::EpochRead, 0x14e) => {
                    let (value, end) = sized(got, 0)?;
                    if value.len() != 8 || end != got.len() {
                        return Err(Stop::Distrust);
                    }
                    reply[..8].copy_from_slice(value);
                    reply[..8].reverse();
                    reply[8..].copy_from_slice(&index);
                }
                (Op::CreatePak, 0x153) => wrap(got, PAK_PUBLIC, reply)?,
                (Op::CreateEao, 0x153) => wrap(got, EAO_PUBLIC, reply)?,
                (Op::Seal | Op::SealShare, 0x153) => {
                    let (item, parent) = reply.split_at_mut(wrapped(SEALED_PUBLIC));
                    wrap(got, SEALED_PUBLIC, item)?;
                    parent.copy_from_slice(&srk);
                }
                // It only proves that the PAK takes this authValue, before the TPM verifies.
                (Op::Renew | Op::Reapprove | Op::Change | Op::Replace, 0x15d)
                    if !core::mem::replace(&mut proved, true) => {}
                (
                    Op::Approve
                    | Op::Mark
                    | Op::Renew
                    | Op::Reapprove
                    | Op::Adopt
                    | Op::Change
                    | Op::Replace,
                    0x15d,
                ) => {
                    // `TPMT_SIGNATURE` with an HMAC of SHA-256.
                    let mac = got.strip_prefix(&[0, 5, 0, 0x0b]).ok_or(Stop::Distrust)?;
                    let place = reply.get_mut(DIGEST * signatures..DIGEST * (signatures + 1));
                    let place = place.filter(|place| place.len() == mac.len());
                    place.ok_or(Stop::Distrust)?.copy_from_slice(mac);
                    signatures += 1;
                }
                (Op::Renew | Op::Reapprove | Op::Check | Op::Change, 0x177) => verified += 1,
                // From here on the new PAK signs, and the old one nothing more.
                (Op::Replace, 0x177) => {
                    verified += 1;
                    if verified == 2 {
                        let (rest, value) = request.split_last_chunk().ok_or(Stop::Distrust)?;
                        let at = op.number_at() - wrapped(PAK_PUBLIC);
                        target = name(&rest[at..at + PAK_PUBLIC]);
                        auth = AuthValue::new(value);
                    }
                }
                (Op::Unseal | Op::Share, 0x15e) if command.attributes & ENCRYPT != 0 => {
                    let u = accepted.open::<DIGEST>().ok_or(Stop::Distrust)?;
                    reply.copy_from_slice(&u[..]);
                }
                (Op::Unseal | Op::Share, 0x15e) => return Err(Stop::Distrust),
                _ => {}
            }
        }
        if !heard.is_empty() {
            // Not proved by itself: when the Name in the hash of the next command is not
            // the one of the index, the TPM refuses it. It has to be the index of this
            // account, or the traffic could lead to another one.
            let answer = split(&mut heard)?;
            let (area, end) = sized(answer, 10)?;
            let number =
                EPOCH_FIRST + u32::from(*request.get(op.number_at()).ok_or(Stop::Distrust)?);
            if !area.starts_with(&number.to_be_bytes()) || !heard.is_empty() {
                return Err(Stop::Distrust);
            }
            index = name(area);
            // The kernel takes the Name for what the PAK signs from the field after the area.
            if sized(answer, end)? != (&index[..], answer.len()) {
                return Err(Stop::Distrust);
            }
        }
        if look.command().is_empty() {
            // The kernel says so only at the end of its program.
            return match (op, signatures, verified) {
                (Op::Approve, 3, 0)
                | (Op::Mark, 1, 0)
                | (Op::Renew, 4, 2)
                | (Op::Adopt, 4, 0)
                | (Op::Check, 0, 3) => Ok(()),
                // What was asked decides how much of it there has to be.
                (Op::Reapprove | Op::Change | Op::Replace, made, right)
                    if asks(request) == Some((made, right)) =>
                {
                    reply[DIGEST * made..].fill(0);
                    Ok(())
                }
                (
                    Op::Approve
                    | Op::Mark
                    | Op::Renew
                    | Op::Reapprove
                    | Op::Adopt
                    | Op::Check
                    | Op::Change
                    | Op::Replace,
                    ..,
                ) => Err(Stop::Ended(Fault::Unavailable)),
                _ => Ok(()),
            };
        }
        asked_len = look.command().len();
        asked[..asked_len].copy_from_slice(look.command());
        let command = KeyedCommand::new(&asked[..asked_len])?;
        let (names, role): (&[&[u8]], _) = match command.code {
            0x17e | 0x17a => (&[], Role::Audit),
            0x14e => (&[&index, &index], Role::Value(&empty)),
            0x122 => (&[&OWNER, &index], Role::Value(&empty)),
            0x12a | 0x131 => (&[&OWNER], Role::Value(&empty)),
            0x153 => (&[&srk], Role::Value(&empty)),
            0x151 => (&[&target, &command.handles[4..]], Role::Value(&auth)),
            0x15d | 0x15e => (&[&target], Role::Value(&auth)),
            0x177 => (&[&target], Role::Audit),
            _ => return Err(Stop::Distrust),
        };
        let mut parameters = Zeroizing::new([0; MAX_COMMAND]);
        let parameters = &mut parameters[..command.parameters.len()];
        parameters.copy_from_slice(command.parameters);
        let mut size = 0;
        if command.attributes & DECRYPT != 0 {
            let data: &[u8] = match op {
                Op::Seal => &request[2 * DIGEST..],
                Op::CreateEao => &[0],
                _ => &[],
            };
            let (value, data): (&[u8], _) = match op {
                Op::SealShare => (&[], &request[DIGEST..]),
                _ => (&request[..DIGEST], data),
            };
            size = 2 + value.len() + 2 + data.len();
            if size > SENSITIVE || !parameters.starts_with(&(size as u16).to_be_bytes()) {
                return Err(Stop::Distrust);
            }
            let place = parameters.get_mut(2..2 + size).ok_or(Stop::Distrust)?;
            place[..2].copy_from_slice(&(value.len() as u16).to_be_bytes());
            let (sent, rest) = place[2..].split_at_mut(value.len());
            sent.copy_from_slice(value);
            rest[..2].copy_from_slice(&(data.len() as u16).to_be_bytes());
            rest[2..].copy_from_slice(data);
        }
        let secret = (size > 0).then(|| &mut parameters[2..2 + size]);
        let turn = key.turn(role, secret);
        answer[..DIGEST].copy_from_slice(&turn.nonce());
        let hash = cp_hash(command.code, names, parameters);
        let (hmac, waits) = turn.sign(&hash, command.attributes).ok_or(Stop::Distrust)?;
        answer[DIGEST..2 * DIGEST].copy_from_slice(&hmac);
        if size > 0 {
            answer[2 * DIGEST..][..size].copy_from_slice(&parameters[2..2 + size]);
        }
        sent = Some(waits);
        link.answer(look.number(), &answer[..2 * DIGEST + size])?;
        link.next(&mut look)?;
    }
}

/// PCR 7 and PCR 13 from the parameters of `PCR_Read`, which has to have read both.
fn pcrs(got: &[u8], reply: &mut [u8]) -> Result<(), Stop> {
    const SELECTION: [u8; 14] = [0, 0, 0, 1, 0, 0x0b, 3, 0x80, 0x20, 0, 0, 0, 0, 2];
    let (seven, next) = sized(got, 18)?;
    let (thirteen, end) = sized(got, next)?;
    if got[4..18] != SELECTION || [seven.len(), thirteen.len()] != [DIGEST; 2] || end != got.len() {
        return Err(Stop::Distrust);
    }
    reply[..DIGEST].copy_from_slice(seven);
    reply[DIGEST..].copy_from_slice(thirteen);
    Ok(())
}

/// The wrapped form of `o2` from the parameters of `Create`: private area, public area.
fn wrap(got: &[u8], public: usize, reply: &mut [u8]) -> Result<(), Stop> {
    let (private, next) = sized(got, 0)?;
    let area = sized(got, next)?.0;
    if area.len() != public || public + 2 + private.len() > reply.len() {
        return Err(Stop::Distrust);
    }
    reply[..public].copy_from_slice(area);
    reply[public..public + 2].copy_from_slice(&(private.len() as u16).to_le_bytes());
    reply[public + 2..].fill(0);
    reply[public + 2..][..private.len()].copy_from_slice(private);
    Ok(())
}

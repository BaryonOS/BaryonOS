//! The kernel-composed O2 operations (ADR-O2-RECOVERY-20261210 item 7).
//!
//! A principal names one [`Op`] and supplies its data. The commands, their
//! order, every handle, the templates, the PCR selection and the epoch index
//! are fixed here, so no caller chooses a command code. An [`Exchange`] only
//! produces commands and takes answers: the kernel drives it over the CRB
//! transport, and `services/auth/examples/sign_in_swtpm.rs` over a disposable swtpm.
//!
//! Sessions are password sessions: a virtual TPM under TEST only (item 8).
use crate::codec::{
    self, Auth, Command, EcdsaP256, Error, Name, NvIndex, ObjectHandle, Password, PolicySession,
    Request, Response, VerifiedTicket, DIGEST, EAO_PUBLIC, MAX_PRIVATE, MAX_SEALED, PAK_PUBLIC,
    SEALED_PUBLIC,
};
use zeroize::Zeroizing;

/// The one epoch counter of the device (condition C5): owner range, directly
/// after the indices of B03 REL-05 (0x0100_B300 to 0x0100_B31F).
pub const EPOCH_INDEX: u32 = 0x0100_B320;
pub const REFERENCE: usize = 15;
/// A wrapped area on the wire: public area, u16 LE length, private area.
pub const fn wrapped(public: usize) -> usize {
    public + 2 + MAX_PRIVATE
}
const UNSEAL_PAK: usize = 5 * DIGEST + 8 + REFERENCE;
const UNSEAL_ITEM: usize = UNSEAL_PAK + wrapped(PAK_PUBLIC);
pub const REQUEST_MAX: usize = UNSEAL_ITEM + wrapped(SEALED_PUBLIC);
const NAME: usize = 34;
pub const REPLY_MAX: usize = wrapped(SEALED_PUBLIC) + NAME;

const PCRS: u32 = 1 << 7 | 1 << 13;
const CC_NV_INCREMENT: u32 = 0x134;
/// A policy session without a key or a binding: its nonce protects nothing.
const NONCE: [u8; 16] = [0; 16];
/// Warnings after which the same command is sent again: NV_RATE, RETRY.
const AGAIN: [u32; 2] = [0x920, 0x922];
const RETRIES: u8 = 100;

/// Request and reply are concatenations in the order given. Digests,
/// authValues, `U` and signature halves have 32 bytes; integers are LE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    /// → PCR 7, PCR 13.
    Pcrs = 1,
    /// PAK authValue → wrapped PAK.
    CreatePak,
    /// EAO authValue → wrapped EAO.
    CreateEao,
    /// Write policy → nothing. Replaces an index that an interrupted
    /// enrolment left; a TPM never starts a counter below an earlier one.
    /// It also removes the index of a complete enrolment: the caller must
    /// have established that no complete set exists.
    DefineEpoch,
    /// EAO authValue, wrapped EAO → nothing.
    EpochAdvance,
    /// → counter u64, name of the index.
    EpochRead,
    /// Sealed-object authValue, authPolicy, `U` → wrapped sealed object, name
    /// of the SRK.
    Seal,
    /// PAK authValue, digest, wrapped PAK → r, s.
    Approve,
    /// Sealed-object authValue, approvedPolicy, aHash, r, s, bound u64,
    /// policyRef, wrapped PAK, wrapped sealed object → `U`.
    Unseal,
}
impl Op {
    pub fn from_raw(value: u64) -> Option<Self> {
        [
            Self::Pcrs,
            Self::CreatePak,
            Self::CreateEao,
            Self::DefineEpoch,
            Self::EpochAdvance,
            Self::EpochRead,
            Self::Seal,
            Self::Approve,
            Self::Unseal,
        ]
        .into_iter()
        .find(|op| *op as u64 == value)
    }
    pub const fn request_len(self) -> usize {
        match self {
            Self::Pcrs | Self::EpochRead => 0,
            Self::CreatePak | Self::CreateEao | Self::DefineEpoch => DIGEST,
            Self::EpochAdvance => DIGEST + wrapped(EAO_PUBLIC),
            Self::Seal => 3 * DIGEST,
            Self::Approve => 2 * DIGEST + wrapped(PAK_PUBLIC),
            Self::Unseal => REQUEST_MAX,
        }
    }
    pub const fn reply_len(self) -> usize {
        match self {
            Self::DefineEpoch | Self::EpochAdvance => 0,
            Self::Pcrs | Self::Approve => 2 * DIGEST,
            Self::CreatePak => wrapped(PAK_PUBLIC),
            Self::CreateEao => wrapped(EAO_PUBLIC),
            Self::EpochRead => 8 + NAME,
            Self::Seal => wrapped(SEALED_PUBLIC) + NAME,
            Self::Unseal => DIGEST,
        }
    }
    const fn program(self) -> &'static [Do] {
        match self {
            Self::Pcrs => &[Do::Pcr(7), Do::Pcr(13)],
            Self::CreatePak => &[Do::Srk, Do::CreatePak],
            Self::CreateEao => &[Do::Srk, Do::CreateEao],
            Self::DefineEpoch => &[Do::Undefine, Do::Define],
            Self::EpochAdvance => &[
                Do::Srk,
                Do::LoadEao,
                Do::Session,
                Do::Secret,
                Do::IncrementOnly,
                Do::Increment,
            ],
            Self::EpochRead => &[Do::EpochName, Do::EpochValue],
            Self::Seal => &[Do::Srk, Do::Seal],
            Self::Approve => &[Do::Srk, Do::LoadPak, Do::Sign],
            Self::Unseal => &[
                Do::Srk,
                Do::LoadPak,
                Do::LoadSealed,
                Do::Session,
                Do::State,
                Do::Bound,
                Do::Verify,
                Do::Authorize,
                Do::Password,
                Do::Unseal,
            ],
        }
    }
}

#[derive(Clone, Copy)]
enum Do {
    Pcr(u8),
    Srk,
    CreatePak,
    CreateEao,
    Seal,
    Undefine,
    Define,
    LoadPak,
    LoadEao,
    LoadSealed,
    Session,
    Secret,
    IncrementOnly,
    Increment,
    EpochName,
    EpochValue,
    Sign,
    State,
    Bound,
    Verify,
    Authorize,
    Password,
    Unseal,
    /// Cleanup, after the program or a refusal.
    FlushSession,
    FlushObject(usize),
}

pub enum Answer<'a> {
    Decoded(Response),
    /// The raw response of a command for which [`Exchange::raw`] holds.
    Raw(&'a [u8]),
    /// The TPM executed nothing and returned this code.
    Refused(u32),
}

/// SRK, then the PAK or the EAO, then the sealed object: three transient
/// objects, the least that a TPM 2.0 must hold.
const SRK: usize = 0;
const KEY: usize = 1;
const ITEM: usize = 2;

/// Holds authValues and `U`; dropping it wipes them. Fill [`Self::request_mut`]
/// in place, then call [`Self::start`]: moving a filled value leaves a copy.
pub struct Exchange {
    op: Op,
    input: Zeroizing<[u8; REQUEST_MAX]>,
    reply: Zeroizing<[u8; REPLY_MAX]>,
    signature: EcdsaP256,
    at: usize,
    objects: [Option<ObjectHandle>; 3],
    session: Option<PolicySession>,
    key: Option<Name>,
    ticket: Option<VerifiedTicket>,
    refused: Option<u32>,
    aborted: bool,
    retries: u8,
}

impl Exchange {
    pub fn new(op: Op) -> Self {
        Self {
            op,
            input: Zeroizing::new([0; REQUEST_MAX]),
            reply: Zeroizing::new([0; REPLY_MAX]),
            signature: EcdsaP256 {
                r: [0; DIGEST],
                s: [0; DIGEST],
            },
            at: 0,
            objects: [None; 3],
            session: None,
            key: None,
            ticket: None,
            refused: None,
            aborted: false,
            retries: RETRIES,
        }
    }

    /// The request, exactly [`Op::request_len`] bytes.
    pub fn request_mut(&mut self) -> &mut [u8] {
        &mut self.input[..self.op.request_len()]
    }

    /// Refuses an impossible private area before any TPM traffic.
    pub fn start(&mut self) -> Result<(), Error> {
        match self.op {
            Op::EpochAdvance => self.area::<EAO_PUBLIC>(DIGEST).map(drop),
            Op::Approve => self.area::<PAK_PUBLIC>(2 * DIGEST).map(drop),
            Op::Unseal => {
                self.signature.r = *self.array(3 * DIGEST);
                self.signature.s = *self.array(4 * DIGEST);
                self.area::<PAK_PUBLIC>(UNSEAL_PAK)
                    .and(self.area::<SEALED_PUBLIC>(UNSEAL_ITEM).map(drop))
            }
            _ => Ok(()),
        }
    }

    /// The command to send now; `None` when the exchange has ended and no
    /// handle is left in the TPM. `out` then holds authValues and `U`, and so
    /// does the response to it: the caller must erase both buffers. After an
    /// error the caller calls [`Self::abort`] and goes on, or objects stay loaded.
    pub fn command<'b>(&self, out: &'b mut [u8]) -> Option<Result<Command<'b>, Error>> {
        let step = self.pending()?;
        Some(
            self.request(step)
                .and_then(|request| codec::encode(request, out)),
        )
    }

    /// Whether the answer to the current command must be taken raw.
    pub fn raw(&self) -> bool {
        matches!(
            self.pending(),
            Some(Do::CreatePak | Do::CreateEao | Do::Seal | Do::Unseal)
        )
    }

    /// Takes the answer to the current command. An error is a protocol fault
    /// of the TPM or the driver, never a refusal. It aborts the exchange.
    pub fn accept(&mut self, answer: Answer) -> Result<(), Error> {
        let step = self.pending();
        let accepted = self.advance(answer);
        if accepted.is_err() {
            // A flush with an unusable answer is not sent again, so the exchange always ends.
            if let Some(step @ (Do::FlushSession | Do::FlushObject(_))) = step {
                self.forget(step);
            }
            self.aborted = true;
        }
        accepted
    }

    /// Gives up the program: after a command without a readable answer, or
    /// when [`Self::command`] returned an error. `command` then yields only
    /// the flushes of what is loaded; a flush that the TPM already carried
    /// out is refused and dropped.
    pub fn abort(&mut self) {
        // shortcut: a handle in an unreadable answer is unknown and stays loaded until a TPM reset, list the TPM's handles when a TPM shows this
        self.aborted = true;
    }

    fn advance(&mut self, answer: Answer) -> Result<(), Error> {
        let step = self.pending().ok_or(Error::Input)?;
        match answer {
            Answer::Refused(rc) if AGAIN.contains(&rc) && self.retries > 0 => self.retries -= 1,
            Answer::Refused(rc) => match step {
                // No index to replace is the normal case. If the TPM refused
                // for another reason, the definition that follows fails.
                Do::Undefine => self.at += 1,
                Do::FlushSession | Do::FlushObject(_) => {
                    self.forget(step);
                    self.refused.get_or_insert(rc);
                }
                _ => self.refused = Some(rc),
            },
            answer => {
                self.take(step, answer)?;
                match step {
                    Do::FlushSession | Do::FlushObject(_) => self.forget(step),
                    _ => self.at += 1,
                }
            }
        }
        Ok(())
    }

    /// The reply after a successful end; otherwise the response code of the
    /// refused command, or `None` for an exchange that was aborted or has not
    /// ended.
    pub fn outcome(&self) -> Result<&[u8], Option<u32>> {
        if self.aborted || self.refused.is_some() || self.pending().is_some() {
            return Err(self.refused.filter(|_| !self.aborted));
        }
        Ok(&self.reply[..self.op.reply_len()])
    }

    fn pending(&self) -> Option<Do> {
        let program = self.op.program();
        if !self.aborted && self.refused.is_none() && self.at < program.len() {
            return Some(program[self.at]);
        }
        if self.session.is_some() {
            return Some(Do::FlushSession);
        }
        let object = self.objects.iter().position(Option::is_some)?;
        Some(Do::FlushObject(object))
    }

    fn forget(&mut self, step: Do) {
        match step {
            Do::FlushObject(object) => self.objects[object] = None,
            _ => self.session = None,
        }
    }

    fn array<const N: usize>(&self, at: usize) -> &[u8; N] {
        self.input[at..at + N].try_into().expect("fixed layout")
    }

    fn area<const P: usize>(&self, at: usize) -> Result<(&[u8; P], &[u8]), Error> {
        let len = usize::from(u16::from_le_bytes(*self.array(at + P)));
        if len == 0 || len > MAX_PRIVATE {
            return Err(Error::Input);
        }
        Ok((self.array(at), &self.input[at + P + 2..][..len]))
    }

    fn object(&self, object: usize) -> Result<ObjectHandle, Error> {
        self.objects[object].ok_or(Error::Input)
    }

    fn request(&self, step: Do) -> Result<Request<'_>, Error> {
        let empty = Password::new(&[])?;
        let first = self.array::<DIGEST>(0);
        let index = NvIndex::new(EPOCH_INDEX)?;
        let parent = || self.object(SRK);
        let session = || self.session.ok_or(Error::Input);
        Ok(match step {
            Do::Pcr(pcr) => Request::PcrRead { pcr },
            Do::Srk => Request::CreateSrk { owner_auth: empty },
            Do::CreatePak => Request::CreatePak {
                parent: parent()?,
                auth_value: Password::new(first)?,
            },
            Do::CreateEao => Request::CreateEao {
                parent: parent()?,
                auth_value: Password::new(first)?,
            },
            Do::Seal => Request::CreateSealed {
                parent: parent()?,
                auth_value: first,
                auth_policy: self.array(DIGEST),
                data: self.array::<DIGEST>(2 * DIGEST),
            },
            Do::Undefine => Request::NvUndefineSpace {
                index,
                owner_auth: empty,
            },
            Do::Define => Request::NvDefineEpoch {
                index,
                auth_policy: first,
            },
            Do::LoadPak => {
                let at = match self.op {
                    Op::Approve => 2 * DIGEST,
                    _ => UNSEAL_PAK,
                };
                let (public, private) = self.area(at)?;
                Request::LoadPak {
                    parent: parent()?,
                    private,
                    public,
                }
            }
            Do::LoadEao => {
                let (public, private) = self.area(DIGEST)?;
                Request::LoadEao {
                    parent: parent()?,
                    private,
                    public,
                }
            }
            Do::LoadSealed => {
                let (public, private) = self.area(UNSEAL_ITEM)?;
                Request::LoadSealed {
                    parent: parent()?,
                    private,
                    public,
                }
            }
            Do::Session => Request::StartPolicySession {
                nonce_caller: &NONCE,
            },
            Do::Secret => Request::PolicySecretObject {
                session: session()?,
                key: self.object(KEY)?,
                auth: Password::new(first)?,
            },
            Do::IncrementOnly => Request::PolicyCommandCode {
                session: session()?,
                code: CC_NV_INCREMENT,
            },
            Do::Increment => Request::NvIncrement {
                index,
                auth: Auth::Policy(session()?),
            },
            Do::EpochName => Request::NvReadPublicArea { index },
            Do::EpochValue => Request::NvReadCounter { index, auth: empty },
            Do::Sign => Request::Sign {
                key: self.object(KEY)?,
                auth: Password::new(first)?,
                digest: self.array(DIGEST),
            },
            Do::State => Request::PolicyPcrSet {
                session: session()?,
                pcrs: PCRS,
                digest: None,
            },
            Do::Bound => Request::PolicyNvCounterAtMost {
                session: session()?,
                index,
                bound: u64::from_le_bytes(*self.array(5 * DIGEST)),
            },
            Do::Verify => Request::VerifySignature {
                key: self.object(KEY)?,
                digest: self.array(2 * DIGEST),
                signature: &self.signature,
            },
            Do::Authorize => Request::PolicyAuthorize {
                session: session()?,
                approved_policy: self.array(DIGEST),
                policy_ref: self.array::<REFERENCE>(5 * DIGEST + 8),
                key_sign: self.key.as_ref().ok_or(Error::Input)?,
                ticket: self.ticket.as_ref().ok_or(Error::Input)?,
            },
            Do::Password => Request::PolicyPassword {
                session: session()?,
            },
            Do::Unseal => Request::Unseal {
                item: self.object(ITEM)?,
                session: session()?,
                auth_value: first,
            },
            Do::FlushSession => Request::FlushContext {
                session: session()?,
            },
            Do::FlushObject(object) => Request::FlushObject {
                handle: self.object(object)?,
            },
        })
    }

    fn take(&mut self, step: Do, answer: Answer) -> Result<(), Error> {
        let response = match answer {
            Answer::Raw(bytes) => return self.take_raw(step, bytes),
            Answer::Decoded(response) => response,
            Answer::Refused(_) => return Err(Error::Input),
        };
        match (step, response) {
            (Do::Pcr(pcr), Response::Pcr { digest, .. }) => {
                let at = if pcr == 7 { 0 } else { DIGEST };
                self.reply[at..at + DIGEST].copy_from_slice(&digest);
            }
            (Do::Srk, Response::Object { handle, name }) => {
                self.objects[SRK] = Some(handle);
                if self.op == Op::Seal {
                    self.reply[wrapped(SEALED_PUBLIC)..].copy_from_slice(&name);
                }
            }
            (Do::LoadEao, Response::Object { handle, .. }) => self.objects[KEY] = Some(handle),
            (Do::LoadPak, Response::Object { handle, name }) => {
                self.objects[KEY] = Some(handle);
                self.key = Some(Name::new(name)?);
            }
            (Do::LoadSealed, Response::Object { handle, .. }) => self.objects[ITEM] = Some(handle),
            (Do::Session, Response::Session { handle, .. }) => self.session = Some(handle),
            // A policy session ends with the command that it authorized.
            (Do::Increment, Response::Empty) => self.session = None,
            // Not recomputed: with a false name the TPM's own policy check fails.
            (Do::EpochName, Response::NvPublicArea(area)) => {
                self.reply[8..8 + NAME].copy_from_slice(&area.name);
            }
            (Do::EpochValue, Response::Counter(value)) => {
                self.reply[..8].copy_from_slice(&value.to_le_bytes());
            }
            (Do::Sign, Response::Signature(EcdsaP256 { r, s })) => {
                self.reply[..DIGEST].copy_from_slice(&r);
                self.reply[DIGEST..2 * DIGEST].copy_from_slice(&s);
            }
            (Do::Verify, Response::Verified(ticket)) => self.ticket = Some(ticket),
            (
                Do::Undefine
                | Do::Define
                | Do::Secret
                | Do::IncrementOnly
                | Do::State
                | Do::Bound
                | Do::Authorize
                | Do::Password
                | Do::FlushSession
                | Do::FlushObject(_),
                Response::Empty,
            ) => {}
            _ => return Err(Error::Protocol),
        }
        Ok(())
    }

    /// The four commands that carry an authValue or `U`.
    fn take_raw(&mut self, step: Do, bytes: &[u8]) -> Result<(), Error> {
        let mut buffer = Zeroizing::new([0; codec::MAX_COMMAND]);
        let mut reply = self.reply.clone();
        let command = codec::encode(self.request(step)?, &mut buffer[..])?;
        decode(step, &command, bytes, &mut reply)?;
        self.reply.copy_from_slice(&reply[..]);
        if matches!(step, Do::Unseal) {
            self.session = None;
        }
        Ok(())
    }
}

fn decode(
    step: Do,
    command: &Command,
    bytes: &[u8],
    reply: &mut [u8; REPLY_MAX],
) -> Result<(), Error> {
    let mut private = [0; MAX_PRIVATE];
    let mut put = |public: &[u8], private: &[u8; MAX_PRIVATE], length: usize| {
        let (head, tail) = reply.split_at_mut(public.len());
        head.copy_from_slice(public);
        tail[..2].copy_from_slice(&(length as u16).to_le_bytes());
        tail[2..2 + MAX_PRIVATE].copy_from_slice(private);
    };
    match step {
        Do::CreatePak => {
            let mut public = [0; PAK_PUBLIC];
            let length = command.decode_pak(bytes, &mut private, &mut public)?;
            put(&public, &private, length);
        }
        Do::CreateEao => {
            let mut public = [0; EAO_PUBLIC];
            let length = command.decode_eao(bytes, &mut private, &mut public)?;
            put(&public, &private, length);
        }
        Do::Seal => {
            let mut public = [0; SEALED_PUBLIC];
            let length = command.decode_create(bytes, &mut private, &mut public)?;
            put(&public, &private, length);
        }
        Do::Unseal => {
            let mut plain = Zeroizing::new([0; MAX_SEALED]);
            if command.decode_unsealed(bytes, &mut plain)? != DIGEST {
                return Err(Error::Protocol);
            }
            reply[..DIGEST].copy_from_slice(&plain[..DIGEST]);
        }
        _ => return Err(Error::Protocol),
    }
    Ok(())
}

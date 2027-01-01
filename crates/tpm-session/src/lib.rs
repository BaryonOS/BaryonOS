//! Proof that the TPM behind a transport holds the enrolled endorsement key
//! (EK), and TPM reads bound to that proof (REL-05 section 10.5, S3b,
//! ADR-B03-TPM-IDENTITY-20261222).
//!
//! A session is salted to the EK: its key depends on a secret that only the holder of
//! the EK private key can compute, by ECDH on P-384. A TPM without P-384 gets an RSA-2048
//! key and OAEP instead ([`EkKind`]). Which kind a computer has is in its Name, so nothing
//! is chosen here. Every accepted response
//! carries an HMAC under that key over the response and a fresh caller nonce,
//! so a replaced TPM, a changed response and a replayed one are refused.
//!
//! The proof is worth exactly as much as `entropy`: whoever can predict the
//! ephemeral secret can forge every response. The caller passes bytes from a
//! real entropy source and has no fallback; the TPM's own `GetRandom` is not
//! one, because the TPM is the party being checked.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use hmac::{Hmac, KeyInit, Mac};
use nieuw_os_tpm_crb::codec::{
    self, encode, encode_audited, AuditedRead, EkHandle, EkKind, EkPlace, EkPublic, Error as Codec,
    HmacSession, NvIndex, NvPublicArea, ObjectHandle, Request, Response, Trailer, AUDIT_EXCLUSIVE,
    AUDIT_SESSION, DECRYPT, DIGEST, EK_COORDINATE, EK_CURVE, EK_MODULUS, EK_POINT, ENCRYPT,
    MAX_COMMAND, MAX_NV_DATA, MAX_RESPONSE,
};
use p384::elliptic_curve::{point::AffineCoordinates, sec1::ToSec1Point};
use p384::{PublicKey, SecretKey};
use sha2::{Digest, Sha256, Sha384};
use zeroize::{Zeroize, Zeroizing};

/// `nameAlg` SHA-256 followed by the digest of a public area.
pub type Name = [u8; 34];
/// Name of the EK: `nameAlg` and the digest of its public area. SHA-384 for the P-384 key;
/// SHA-256 and 16 zeros for the RSA key. SHA-256, [`EK_CURVE`] and 15 zeros for a P-384 key in a
/// TPM without SHA-384.
pub type EkName = [u8; 2 + EK_COORDINATE];
/// The kind of the EK with this Name; `None` for any other Name.
pub fn ek_kind(name: &EkName) -> Option<EkKind> {
    let (alg, digest) = name.split_first_chunk()?;
    match (u16::from_be_bytes(*alg), &digest[DIGEST..]) {
        (codec::ALG_SHA384, _) => Some(EkKind::P384),
        (codec::ALG_SHA256, [EK_CURVE, rest @ ..]) if rest == [0; 15] => Some(EkKind::P384Sha256),
        (codec::ALG_SHA256, rest) if rest == [0; 16] => Some(EkKind::Rsa2048),
        _ => None,
    }
}
/// Random bytes for one [`salt`]: the ephemeral scalar of P-384, or the salt and the seed of
/// OAEP.
pub const SECRET: usize = 2 * DIGEST;
/// A secret for [`salt`] and the first caller nonce.
pub const ENTROPY: usize = SECRET + DIGEST;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error<E> {
    /// The transport failed.
    Transport(E),
    /// The TPM refused a command, or a response is malformed.
    Tpm(Codec),
    /// The entropy bytes are not a valid ephemeral secret.
    Entropy,
    /// This TPM cannot make an EK of the template, as one without P-384.
    NoTemplate,
    /// The EK is not a point of the curve, or no modulus of 2048 bits.
    Key,
    /// The RSA EK can be factored: it has the structure of the faulty generator that is
    /// known as ROCA (CVE-2017-15361).
    Weak,
    /// Without a session this TPM said that it cannot make the P-384 EK, and in the proven
    /// session that it has the curve. Someone may have changed the first answer, so the weaker
    /// key is not taken.
    Hidden,
    /// Neither place for the RSA EK in the TPM is free.
    Full,
    /// The TPM has another EK than the enrolled one.
    OtherKey,
    /// A response HMAC is wrong: the TPM does not hold the EK private key, or
    /// the response is not its answer to this command.
    Proof,
}

impl<E> From<Codec> for Error<E> {
    fn from(error: Codec) -> Self {
        match error {
            Codec::Unauthenticated => Self::Proof,
            error => Self::Tpm(error),
        }
    }
}

fn sha256(parts: &[&[u8]]) -> [u8; DIGEST] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac
}

/// XORs KDFa (Part 1, 11.4.10.2) into `out`; on zeros that is KDFa itself.
/// `label` includes its terminating zero byte.
fn kdfa(key: &[u8], label: &[u8], context: [&[u8]; 2], out: &mut [u8]) {
    let bits = (8 * out.len() as u32).to_be_bytes();
    for (block, counter) in out.chunks_mut(DIGEST).zip(1u32..) {
        let counter = counter.to_be_bytes();
        let mac = mac(key, &[&counter, label, context[0], context[1], &bits]);
        let mask: Zeroizing<[u8; DIGEST]> = Zeroizing::new(mac.finalize().into_bytes().into());
        for (byte, mask) in block.iter_mut().zip(&*mask) {
            *byte ^= mask;
        }
    }
}

/// `cpHash` (Part 1, 18.7). The Name of a session or a hierarchy is its handle.
pub fn cp_hash(code: u32, names: &[&[u8]], parameters: &[u8]) -> [u8; DIGEST] {
    let mut hash = Sha256::new();
    hash.update(code.to_be_bytes());
    for name in names {
        hash.update(name);
    }
    hash.update(parameters);
    hash.finalize().into()
}

/// The authValue of an entity, wiped when it is dropped. All zeros is the empty
/// one.
pub struct AuthValue([u8; DIGEST]);

impl AuthValue {
    pub const EMPTY: Self = Self([0; DIGEST]);

    pub fn new(value: &[u8; DIGEST]) -> Self {
        Self(*value)
    }
}
impl Drop for AuthValue {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// What a session does for a command. It decides where the authValue counts, in
/// the HMAC and in the mask, because a wrong choice can cost an attempt.
#[derive(Clone, Copy)]
pub enum Role<'a> {
    /// Authorizes nothing: an audit session.
    Audit,
    /// Authorizes with this value: an HMAC session, or a policy session after
    /// `PolicyAuthValue` (Part 1, 19.6.5).
    Value(&'a AuthValue),
    /// A policy session without `PolicyAuthValue`: the value of the entity
    /// counts in the mask only (Part 1, 21.1, note 1).
    Policy(&'a AuthValue),
}

impl<'a> Role<'a> {
    fn hmac(self) -> &'a AuthValue {
        static EMPTY: AuthValue = AuthValue::EMPTY;
        match self {
            Self::Value(auth) => auth,
            Self::Audit | Self::Policy(_) => &EMPTY,
        }
    }
    fn mask(self) -> &'a AuthValue {
        match self {
            Self::Policy(auth) => auth,
            other => other.hmac(),
        }
    }
}

/// The key of an unbound SHA-256 session that is salted to the EK. A second use
/// of a `nonce_caller` repeats the mask of [`Self::obfuscate`] and lets an old
/// answer pass, so only [`SessionKey`] uses this.
struct Key(Zeroizing<[u8; DIGEST]>);

impl Key {
    /// Part 1, 19.6.8, with the nonces of `StartAuthSession`.
    fn new(salt: &Salt, nonce_tpm: &[u8; DIGEST], nonce_caller: &[u8; DIGEST]) -> Self {
        let mut key = Zeroizing::new([0; DIGEST]);
        kdfa(
            &salt.value[..salt.length],
            b"ATH\0",
            [nonce_tpm, nonce_caller],
            &mut *key,
        );
        Self(key)
    }

    /// `sessionKey ‖ authValue`. The trailing zeros of an authValue do not count
    /// (Part 1, 19.6.5). They need no removal here: the value fills one block of
    /// SHA-256, to which HMAC pads a shorter key with zeros.
    fn value(&self, auth: &AuthValue) -> Zeroizing<[u8; 2 * DIGEST]> {
        let mut value = Zeroizing::new([0; 2 * DIGEST]);
        value[..DIGEST].copy_from_slice(&*self.0);
        value[DIGEST..].copy_from_slice(&auth.0);
        value
    }

    /// The HMAC of a command (Part 1, 19.6.5) with the TPM's last nonce. In a
    /// policy session `auth` counts only after `PolicyAuthValue`.
    fn command(
        &self,
        auth: &AuthValue,
        cp_hash: &[u8; DIGEST],
        nonce_caller: &[u8; DIGEST],
        nonce_tpm: &[u8; DIGEST],
        attributes: u8,
    ) -> [u8; DIGEST] {
        mac(
            &*self.value(auth),
            &[cp_hash, nonce_caller, nonce_tpm, &[attributes]],
        )
        .finalize()
        .into_bytes()
        .into()
    }

    /// Whether this is the TPM's success answer to the command that carried
    /// `nonce_caller`. Check it before the parameters are used or recovered.
    fn accepts(&self, auth: &AuthValue, answer: &Trailer<'_>, nonce_caller: &[u8; DIGEST]) -> bool {
        let code = answer.command_code.to_be_bytes();
        let rp_hash = sha256(&[&[0; 4], &code, answer.parameters]);
        mac(
            &*self.value(auth),
            &[
                &rp_hash,
                answer.nonce_tpm,
                nonce_caller,
                &[answer.attributes],
            ],
        )
        .verify_slice(answer.hmac)
        .is_ok()
    }

    /// XOR obfuscation (Part 1, 21.2) of the first parameter without its size
    /// field, in place; the same call recovers it. The newer nonce is
    /// `nonce_caller` in a command and `nonce_tpm` in an answer. In a policy
    /// session `auth` always counts (Part 1, 21.1, note 1).
    fn obfuscate(
        &self,
        auth: &AuthValue,
        nonce_newer: &[u8; DIGEST],
        nonce_older: &[u8; DIGEST],
        parameter: &mut [u8],
    ) {
        kdfa(
            &*self.value(auth),
            b"XOR\0",
            [nonce_newer, nonce_older],
            parameter,
        );
    }
}

/// A salted session: its key, the last nonce of each side, and the only way to
/// use them. [`Self::turn`] takes the nonce of a command, [`Turn::sign`] uses it
/// up, and [`Sent::accept`] gives an answer only after its HMAC was right.
///
/// ```compile_fail,E0382
/// fn twice(turn: tpm_session::Turn<'_>) {
///     turn.sign(&[0; 32], 1);
///     turn.sign(&[1; 32], 1);
/// }
/// ```
pub struct SessionKey {
    key: Key,
    nonce_caller: [u8; DIGEST],
    nonce_tpm: [u8; DIGEST],
}

impl SessionKey {
    /// With the nonces of `StartAuthSession`. Takes the salt, which is for one
    /// session:
    ///
    /// ```compile_fail,E0382
    /// fn twice(salt: tpm_session::Salt) {
    ///     tpm_session::SessionKey::new(salt, &[0; 32], &[0; 32]);
    ///     tpm_session::SessionKey::new(salt, &[0; 32], &[0; 32]);
    /// }
    /// ```
    pub fn new(salt: Salt, nonce_tpm: &[u8; DIGEST], nonce_caller: &[u8; DIGEST]) -> Self {
        Self {
            key: Key::new(&salt, nonce_tpm, nonce_caller),
            nonce_caller: *nonce_caller,
            nonce_tpm: *nonce_tpm,
        }
    }

    /// Start a command. `secret` is its first parameter without the size field,
    /// and is encrypted in place (`decrypt`). The nonce never comes back, also
    /// not when the command fails or is not sent.
    pub fn turn<'a>(&'a mut self, role: Role<'a>, secret: Option<&mut [u8]>) -> Turn<'a> {
        // The key is new per session, so a nonce only has to differ within it.
        for byte in self.nonce_caller.iter_mut().rev() {
            *byte = byte.wrapping_add(1);
            if *byte != 0 {
                break;
            }
        }
        let encrypted = secret.is_some();
        if let Some(secret) = secret {
            self.key
                .obfuscate(role.mask(), &self.nonce_caller, &self.nonce_tpm, secret);
        }
        Turn {
            session: self,
            role,
            encrypted,
        }
    }
}

/// One command before it has its HMAC.
pub struct Turn<'a> {
    session: &'a mut SessionKey,
    role: Role<'a>,
    encrypted: bool,
}

impl<'a> Turn<'a> {
    pub fn nonce(&self) -> [u8; DIGEST] {
        self.session.nonce_caller
    }

    /// The HMAC of the command, over its parameters as they are sent. `None` when
    /// `DECRYPT` in `attributes` does not say whether [`SessionKey::turn`] encrypted
    /// a secret: the command would hold it in clear.
    pub fn sign(self, cp_hash: &[u8; DIGEST], attributes: u8) -> Option<([u8; DIGEST], Sent<'a>)> {
        let Self {
            session,
            role,
            encrypted,
        } = self;
        if encrypted != (attributes & DECRYPT != 0) {
            return None;
        }
        let hmac = session.key.command(
            role.hmac(),
            cp_hash,
            &session.nonce_caller,
            &session.nonce_tpm,
            attributes,
        );
        let sent = Sent {
            session,
            role,
            attributes,
        };
        Some((hmac, sent))
    }
}

/// One command that waits for its answer.
pub struct Sent<'a> {
    session: &'a mut SessionKey,
    role: Role<'a>,
    attributes: u8,
}

/// The answer is not the TPM's success answer to this command.
#[derive(Debug)]
pub struct Unauthentic;

impl<'a> Sent<'a> {
    /// Only the TPM's success answer to this command is accepted, and only then
    /// do its parameters mean anything.
    pub fn accept<'b>(self, answer: &Trailer<'b>) -> Result<Accepted<'a, 'b>, Unauthentic> {
        let Self {
            session,
            role,
            attributes,
        } = self;
        // The TPM alone sets auditExclusive in an answer (Part 2, 8.4).
        if answer.attributes & !AUDIT_EXCLUSIVE != attributes & !AUDIT_EXCLUSIVE
            || !session
                .key
                .accepts(role.hmac(), answer, &session.nonce_caller)
        {
            return Err(Unauthentic);
        }
        session.nonce_tpm = *answer.nonce_tpm;
        Ok(Accepted {
            session,
            role,
            encrypted: attributes & ENCRYPT != 0,
            parameters: answer.parameters,
        })
    }
}

/// An answer that the TPM gave to this command.
pub struct Accepted<'a, 'b> {
    session: &'a SessionKey,
    role: Role<'a>,
    encrypted: bool,
    parameters: &'b [u8],
}

impl<'b> Accepted<'_, 'b> {
    /// As they were sent, so the first one can still be encrypted.
    pub fn parameters(&self) -> &'b [u8] {
        self.parameters
    }

    /// The first parameter, decrypted (`encrypt`). It has to be the only one and
    /// to have exactly `N` bytes.
    pub fn open<const N: usize>(self) -> Option<Zeroizing<[u8; N]>> {
        let (size, bytes) = self.parameters.split_first_chunk()?;
        if !self.encrypted || usize::from(u16::from_be_bytes(*size)) != N {
            return None;
        }
        let mut value = Zeroizing::new(<[u8; N]>::try_from(bytes).ok()?);
        let SessionKey {
            key,
            nonce_caller,
            nonce_tpm,
        } = self.session;
        key.obfuscate(self.role.mask(), nonce_tpm, nonce_caller, &mut *value);
        Some(value)
    }
}

/// The Name of an object or an NV index with nameAlg SHA-256 (Part 1, clause 16).
pub fn name(public: &[u8]) -> Name {
    let mut name = [0; 34];
    name[..2].copy_from_slice(&codec::ALG_SHA256.to_be_bytes());
    name[2..].copy_from_slice(&sha256(&[public]));
    name
}

/// Name of the EK with this public area, as `ENROLL` and `REGISTERED` hold it.
pub fn ek_name(public: &EkPublic) -> EkName {
    let mut ek = [0; 2 + EK_COORDINATE];
    match public.kind() {
        EkKind::P384 => {
            ek[..2].copy_from_slice(&codec::ALG_SHA384.to_be_bytes());
            ek[2..].copy_from_slice(&Sha384::digest(public.area()));
        }
        kind => {
            ek[..2 + DIGEST].copy_from_slice(&name(public.area()));
            if kind == EkKind::P384Sha256 {
                ek[2 + DIGEST] = EK_CURVE;
            }
        }
    }
    ek
}

/// Name of an NV index with this public area (Part 1, "Names").
fn nv_name(area: &NvPublicArea) -> Name {
    let policy = area.auth_policy();
    let mut b = [0u8; 14 + DIGEST];
    b[..4].copy_from_slice(&area.index.raw().to_be_bytes());
    b[4..6].copy_from_slice(&codec::ALG_SHA256.to_be_bytes());
    b[6..10].copy_from_slice(&area.attributes.to_be_bytes());
    b[10..12].copy_from_slice(&(policy.len() as u16).to_be_bytes());
    b[12..12 + policy.len()].copy_from_slice(policy);
    let end = 14 + policy.len();
    b[end - 2..end].copy_from_slice(&area.size.to_be_bytes());
    name(&b[..end])
}

/// The secret of one session, as long as the digest of the EK's nameAlg.
pub struct Salt {
    value: Zeroizing<[u8; EK_COORDINATE]>,
    length: usize,
}

/// What the TPM gets to compute the [`Salt`] from, `encryptedSalt`. It is public.
pub struct Opening {
    bytes: [u8; EK_MODULUS],
    length: usize,
}
impl Opening {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}

/// A new salt for the holder of `ek`, and what to send for it. [`Error::Entropy`]: `secret` is
/// no scalar of the curve. [`Error::Key`]: the EK is no usable key. [`Error::OtherKey`]: the
/// EK is not the enrolled one. Takes `secret`, which is for one session. The strength of the
/// session is at most that of `secret`.
pub fn salt<E>(
    secret: Zeroizing<[u8; SECRET]>,
    ek: &EkPublic,
    enrolled: &EkName,
) -> Result<(Salt, Opening), Error<E>> {
    if ek_name(ek) != *enrolled {
        return Err(Error::OtherKey);
    }
    if let Some((x, y)) = ek.point() {
        return match ek.kind() {
            EkKind::P384 => agree::<Sha384, E>(&secret, x, y),
            _ => agree::<Sha256, E>(&secret, x, y),
        };
    }
    let modulus = ek.modulus().ok_or(Error::Key)?;
    let (value, seed) = secret.split_first_chunk().ok_or(Error::Entropy)?;
    let seed = seed.try_into().map_err(|_| Error::Entropy)?;
    let mut salt = Salt {
        value: Zeroizing::new([0; EK_COORDINATE]),
        length: DIGEST,
    };
    salt.value[..DIGEST].copy_from_slice(value);
    let mut opening = Opening {
        bytes: [0; EK_MODULUS],
        length: EK_MODULUS,
    };
    rsa::encrypt(modulus, value, seed, &mut opening.bytes).ok_or(Error::Key)?;
    Ok((salt, opening))
}

/// ECDH with the EK and KDFe with the nameAlg of the EK (Part 1, "KDFe for ECDH").
fn agree<H: Digest, E>(
    secret: &[u8; SECRET],
    ek_x: &[u8],
    ek_y: &[u8],
) -> Result<(Salt, Opening), Error<E>> {
    let secret = &secret[..EK_COORDINATE];
    let mut point = [4u8; 1 + 2 * EK_COORDINATE];
    point[1..=EK_COORDINATE].copy_from_slice(ek_x);
    point[1 + EK_COORDINATE..].copy_from_slice(ek_y);
    // Refuses a point that is not on the curve.
    let ek = PublicKey::from_sec1_bytes(&point).map_err(|_| Error::Key)?;
    let secret = SecretKey::from_slice(secret).map_err(|_| Error::Entropy)?;
    let public = secret.public_key().to_sec1_point(false);
    let (x, y) = public.as_bytes()[1..].split_at(EK_COORDINATE);
    // The body of `p384::ecdh::diffie_hellman`; neither factor is zero.
    let shared = Zeroizing::new((ek.to_projective() * *secret.to_nonzero_scalar()).to_affine());
    let shared = Zeroizing::new(shared.x());
    let mut hash = H::new();
    hash.update(1u32.to_be_bytes());
    hash.update(shared.as_slice());
    hash.update(b"SECRET\0");
    hash.update(x);
    hash.update(ek_x);
    let mut digest = hash.finalize();
    let mut salt = Salt {
        value: Zeroizing::new([0; EK_COORDINATE]),
        length: digest.len(),
    };
    salt.value[..digest.len()].copy_from_slice(&digest);
    digest.as_mut_slice().zeroize();
    let mut opening = Opening {
        bytes: [0; EK_MODULUS],
        length: EK_POINT,
    };
    // `TPMS_ECC_POINT`: two sized coordinates.
    for (place, coordinate) in opening.bytes.chunks_mut(2 + EK_COORDINATE).zip([x, y]) {
        place[..2].copy_from_slice(&(EK_COORDINATE as u16).to_be_bytes());
        place[2..].copy_from_slice(coordinate);
    }
    Ok((salt, opening))
}

/// An open session salted to the verified EK.
pub struct Session<'a, F> {
    submit: &'a mut F,
    handle: HmacSession,
    key: SessionKey,
}

impl<F, E> Session<'_, F>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    fn read(&mut self, read: AuditedRead, name: &Name) -> Result<Response, Error<E>> {
        let turn = self.key.turn(Role::Audit, None);
        let mut sent = None;
        let mut buffer = [0; MAX_COMMAND];
        let command = encode_audited(
            read,
            self.handle,
            &turn.nonce(),
            |code, handles, parameters| {
                let hash = cp_hash(code, &[&name[..]; 2][..handles], parameters);
                // Without a signature the TPM refuses the zeros.
                turn.sign(&hash, AUDIT_SESSION)
                    .map_or([0; DIGEST], |(hmac, waiting)| {
                        sent = Some(waiting);
                        hmac
                    })
            },
            &mut buffer,
        )?;
        let mut response = [0; MAX_RESPONSE];
        let size = (self.submit)(command.bytes(), &mut response).map_err(Error::Transport)?;
        let response = response.get(..size).ok_or(Codec::Length)?;
        Ok(command.decode(response, |t: &Trailer<'_>| {
            sent.is_some_and(|sent| sent.accept(t).is_ok())
        })?)
    }

    /// Once, before the EK `name` of [`enrol`] is recorded: this TPM has no stronger kind.
    /// Someone on the connection can hide that before the session. P-384 with SHA-256 needs no
    /// question: the curve is the same, and the session itself uses SHA-256 with every kind.
    pub fn strongest(&mut self, name: &EkName) -> Result<(), Error<E>> {
        if ek_kind(name) != Some(EkKind::Rsa2048) {
            return Ok(());
        }
        match self.read(AuditedRead::P384, &[0; 34])? {
            Response::Curve(false) => Ok(()),
            Response::Curve(true) => Err(Error::Hidden),
            _ => Err(Codec::Protocol.into()),
        }
    }

    /// Public area of an NV index and its contents, `None` when it was never
    /// written. The first, unprotected `NV_ReadPublic` only supplies the Name;
    /// the TPM executes the protected read only if that is the real Name.
    /// `TPM_RC_HANDLE` for an absent index is an error without a session, so
    /// absence is never proven: treat it as missing state.
    #[allow(clippy::type_complexity)]
    pub fn index(
        &mut self,
        index: NvIndex,
    ) -> Result<(NvPublicArea, Option<([u8; MAX_NV_DATA], usize)>), Error<E>> {
        const WRITTEN: u32 = 1 << 29;
        let request = Request::NvReadPublicArea { index };
        let Response::NvPublicArea(area) = plain(self.submit, request)? else {
            return Err(Codec::Protocol.into());
        };
        let name = nv_name(&area);
        if name != area.name {
            return Err(Codec::Protocol.into());
        }
        if area.attributes & WRITTEN == 0 {
            return match self.read(AuditedRead::NvPublic { index }, &name)? {
                Response::NvPublicArea(proven) if proven == area => Ok((area, None)),
                _ => Err(Codec::Protocol.into()),
            };
        }
        let size = area.size;
        match self.read(AuditedRead::Nv { index, size }, &name)? {
            Response::Data { len, bytes } => Ok((area, Some((bytes, len.into())))),
            _ => Err(Codec::Protocol.into()),
        }
    }
}

fn plain<F, E>(submit: &mut F, request: Request<'_>) -> Result<Response, Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    let mut buffer = [0; MAX_COMMAND];
    let command = encode(request, &mut buffer)?;
    let mut response = [0; MAX_RESPONSE];
    let size = submit(command.bytes(), &mut response).map_err(Error::Transport)?;
    Ok(command.decode(response.get(..size).ok_or(Codec::Length)?)?)
}

/// Recreate the EK and return its handle and public area. The caller flushes
/// the handle. Enrollment tools use this too. The template is fixed, so a TPM
/// that refuses it (a format-one code for parameter 2, Part 2, 6.6) cannot make this key.
pub fn create_ek<F, E>(submit: &mut F, kind: EkKind) -> Result<(ObjectHandle, EkPublic), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    match plain(submit, Request::CreateEk { kind }) {
        Ok(Response::Endorsement { handle, public }) => Ok((handle, public)),
        Err(Error::Tpm(Codec::Tpm(rc))) if rc & 0xfc0 == 0x2c0 => Err(Error::NoTemplate),
        Err(error) => Err(error),
        _ => Err(Codec::Protocol.into()),
    }
}

/// Whether this command makes an RSA EK. That can take minutes, so the caller first says so on
/// the screen: a person must not switch the computer off.
pub fn takes_minutes(command: &[u8]) -> bool {
    // `TPM_CC_CreatePrimary`, and `TPM_ALG_RSA` as the type of the template.
    command.get(6..10) == Some(&[0, 0, 1, 0x31]) && command.get(35..37) == Some(&[0, 1])
}

/// `TPM_RC_HANDLE` for the first handle: nothing is there.
const EMPTY: u32 = 0x18b;

/// Where a new key may go. At the first place nobody can tell later who stored it.
const PLACES: &[EkPlace] = if cfg!(feature = "own-place") {
    &[EkPlace::Own]
} else {
    &EkPlace::ALL
};

/// The place where the TPM has the RSA EK with this Name. What else is there does not matter.
fn stored<F, E>(submit: &mut F, name: &EkName) -> Result<Option<(EkPlace, EkPublic)>, Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    for place in EkPlace::ALL {
        match plain(submit, Request::ReadEk { place }) {
            Ok(Response::EndorsementStored(public)) if ek_name(&public) == *name => {
                return Ok(Some((place, public)))
            }
            Err(Error::Transport(error)) => return Err(Error::Transport(error)),
            _ => {}
        }
    }
    Ok(None)
}

/// Is the RSA EK with this Name at our own place? What [`remove`] would take out. It makes no key.
pub fn kept<F, E>(submit: &mut F, name: &EkName) -> Result<bool, Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    match plain(
        submit,
        Request::ReadEk {
            place: EkPlace::Own,
        },
    ) {
        Ok(Response::EndorsementStored(public)) => Ok(ek_name(&public) == *name),
        Ok(_) | Err(Error::Tpm(Codec::Protocol | Codec::Tpm(EMPTY))) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Takes the RSA EK with this Name out of our own place. Anything else there, and the same key at
/// the place of other systems, stays.
pub fn remove<F, E>(submit: &mut F, name: &EkName) -> Result<(), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    if !kept(submit, name)? {
        return Ok(());
    }
    plain(submit, Request::RemoveOwnEk)?;
    match plain(
        submit,
        Request::ReadEk {
            place: EkPlace::Own,
        },
    ) {
        Err(Error::Tpm(Codec::Tpm(EMPTY))) => Ok(()),
        Err(error) => Err(error),
        Ok(_) => Err(Codec::Protocol.into()),
    }
}

/// Makes the RSA EK, which can take minutes, and keeps it in the TPM unless it is there
/// already. The TPM makes the same key again after a loss, also after `TPM2_Clear`: that renews
/// the seed of the storage keys, not the one of the endorsement keys.
/// `wanted`: only the EK with this Name is kept.
fn store<F, E>(submit: &mut F, wanted: Option<&EkName>) -> Result<(EkPlace, EkPublic), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    let (key, public) = create_ek(submit, EkKind::Rsa2048)?;
    let name = ek_name(&public);
    let result = (|| {
        if wanted.is_some_and(|wanted| *wanted != name) {
            return Err(Error::OtherKey);
        }
        if public.modulus().is_none_or(rsa::weak) {
            return Err(Error::Weak);
        }
        if let Some(found) = stored(submit, &name)? {
            return Ok(found);
        }
        for &place in PLACES {
            match plain(submit, Request::ReadEk { place }) {
                Err(Error::Tpm(Codec::Tpm(EMPTY))) => {
                    plain(submit, Request::StoreEk { key, place })?;
                    return Ok((place, public));
                }
                Err(Error::Transport(error)) => return Err(Error::Transport(error)),
                // Somebody else's: it stays.
                _ => {}
            }
        }
        Err(Error::Full)
    })();
    let flushed = plain(submit, Request::FlushObject { handle: key });
    result.and_then(|found| flushed.map(|_| found))
}

/// The Name of the EK that this TPM gets at its registration: P-384 with SHA-384 or else SHA-256,
/// or RSA-2048 when it says that it cannot make those. Then [`Session::strongest`] must confirm
/// that in the proven session, or someone on the connection chose the weaker key.
pub fn enrol<F, E>(submit: &mut F) -> Result<EkName, Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    for kind in [EkKind::P384, EkKind::P384Sha256] {
        match create_ek(submit, kind) {
            Ok((handle, public)) => {
                plain(submit, Request::FlushObject { handle })?;
                return Ok(ek_name(&public));
            }
            Err(Error::NoTemplate) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(ek_name(&store(submit, None)?.1))
}

/// Prove that the TPM holds the EK named `enrolled`, then run `reads` in the
/// proven session. Returns the authenticated value of SHA-256 PCR `pcr` with
/// the result of `reads`. The proof itself is that PCR read, so it needs no NV
/// index and also holds for a TPM that was cleared. `entropy` is wiped. The EK
/// and the session are flushed on every path; a failed flush is an error.
pub fn identify<F, E, R>(
    submit: &mut F,
    entropy: &mut [u8; ENTROPY],
    enrolled: &EkName,
    pcr: u8,
    reads: impl FnOnce(&mut Session<'_, F>) -> Result<R, Error<E>>,
) -> Result<([u8; DIGEST], R), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    let result = match ek_kind(enrolled) {
        Some(kind @ (EkKind::P384 | EkKind::P384Sha256)) => {
            create_ek(submit, kind).and_then(|(handle, public)| {
                let ek = EkHandle::Loaded(handle);
                let result = prove(submit, entropy, enrolled, pcr, ek, &public, reads);
                let flushed = plain(submit, Request::FlushObject { handle });
                result.and_then(|value| flushed.map(|_| value))
            })
        }
        Some(EkKind::Rsa2048) => stored(submit, enrolled)
            .and_then(|found| found.map_or_else(|| store(submit, Some(enrolled)), Ok))
            .and_then(|(place, public)| {
                let ek = EkHandle::Stored(place);
                prove(submit, entropy, enrolled, pcr, ek, &public, reads)
            }),
        None => Err(Error::OtherKey),
    };
    entropy.zeroize();
    result
}

fn prove<F, E, R>(
    submit: &mut F,
    entropy: &[u8; ENTROPY],
    enrolled: &EkName,
    pcr: u8,
    ek: EkHandle,
    public: &EkPublic,
    reads: impl FnOnce(&mut Session<'_, F>) -> Result<R, Error<E>>,
) -> Result<([u8; DIGEST], R), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    let (secret, nonce) = entropy.split_first_chunk().expect("half of ENTROPY");
    let nonce_caller: [u8; DIGEST] = nonce.try_into().expect("half of ENTROPY");
    let (salt, opening) = salt(Zeroizing::new(*secret), public, enrolled)?;
    let request = Request::StartSaltedSession {
        key: ek,
        nonce_caller: &nonce_caller,
        secret: opening.bytes(),
    };
    let Response::Salted { handle, nonce_tpm } = plain(submit, request)? else {
        return Err(Codec::Protocol.into());
    };
    let mut session = Session {
        submit,
        handle,
        key: SessionKey::new(salt, &nonce_tpm, &nonce_caller),
    };
    let result = session
        .read(AuditedRead::Pcr { pcr }, &[0; 34])
        .and_then(|response| match response {
            Response::Pcr { digest, .. } => Ok(digest),
            _ => Err(Codec::Protocol.into()),
        })
        .and_then(|digest| Ok((digest, reads(&mut session)?)));
    let flushed = plain(session.submit, Request::FlushSalted { session: handle });
    result.and_then(|value| flushed.map(|_| value))
}

mod rsa;

#[cfg(test)]
mod recorded;
#[cfg(test)]
mod vectors;

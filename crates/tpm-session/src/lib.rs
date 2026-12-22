//! Proof that the TPM behind a transport holds the enrolled endorsement key
//! (EK), and TPM reads bound to that proof (REL-05 section 10.5, S3b,
//! ADR-B03-TPM-IDENTITY-20261222).
//!
//! A session is salted to the EK: its key depends on an ECDH secret that only
//! the holder of the EK private key can compute. Every accepted response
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
    self, ek_point, encode, encode_audited, AuditedRead, Error as Codec, HmacSession, NvIndex,
    NvPublicArea, ObjectHandle, Request, Response, Trailer, AUDIT_SESSION, DIGEST, EK_PUBLIC,
    MAX_COMMAND, MAX_NV_DATA, MAX_RESPONSE,
};
use p256::elliptic_curve::{point::AffineCoordinates, sec1::ToSec1Point};
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

/// `nameAlg` SHA-256 followed by the digest of a public area.
pub type Name = [u8; 34];
/// An ephemeral secret and the first caller nonce.
pub const ENTROPY: usize = 2 * DIGEST;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error<E> {
    /// The transport failed.
    Transport(E),
    /// The TPM refused a command, or a response is malformed.
    Tpm(Codec),
    /// The entropy bytes are not a valid ephemeral secret.
    Entropy,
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

fn mac(key: &[u8; DIGEST], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac
}

fn name(public: &[u8]) -> Name {
    let mut name = [0; 34];
    name[..2].copy_from_slice(&codec::ALG_SHA256.to_be_bytes());
    name[2..].copy_from_slice(&sha256(&[public]));
    name
}

/// Name of the EK with this public area, as `ENROLL` holds it.
pub fn ek_name(public: &[u8; EK_PUBLIC]) -> Name {
    name(public)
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

/// ECDH with the EK and KDFe (Part 1, "KDFe for ECDH"): the salt, and the
/// ephemeral public point to send.
#[allow(clippy::type_complexity)]
fn salt(
    secret: &[u8],
    ek: &[u8; EK_PUBLIC],
) -> Option<(Zeroizing<[u8; DIGEST]>, ([u8; DIGEST], [u8; DIGEST]))> {
    let (ek_x, ek_y) = ek_point(ek);
    let mut point = [4u8; 1 + 2 * DIGEST];
    point[1..=DIGEST].copy_from_slice(&ek_x);
    point[1 + DIGEST..].copy_from_slice(&ek_y);
    // Refuses a point that is not on the curve.
    let ek = PublicKey::from_sec1_bytes(&point).ok()?;
    let secret = SecretKey::from_slice(secret).ok()?;
    let public = secret.public_key().to_sec1_point(false);
    let (x, y) = public.as_bytes()[1..].split_at(DIGEST);
    let (x, y): ([u8; DIGEST], [u8; DIGEST]) = (x.try_into().ok()?, y.try_into().ok()?);
    // The body of `p256::ecdh::diffie_hellman`; neither factor is zero.
    let shared = Zeroizing::new((ek.to_projective() * *secret.to_nonzero_scalar()).to_affine());
    let shared = Zeroizing::new(shared.x());
    let salt = sha256(&[
        &1u32.to_be_bytes(),
        shared.as_slice(),
        b"SECRET\0",
        &x,
        &ek_x,
    ]);
    Some((Zeroizing::new(salt), (x, y)))
}

/// An open session salted to the verified EK.
pub struct Session<'a, F> {
    submit: &'a mut F,
    handle: HmacSession,
    key: Zeroizing<[u8; DIGEST]>,
    nonce_caller: [u8; DIGEST],
    nonce_tpm: [u8; DIGEST],
}

impl<F, E> Session<'_, F>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    fn read(&mut self, read: AuditedRead, name: &Name) -> Result<Response, Error<E>> {
        // The key is new per session, so a nonce only has to differ within it.
        for byte in self.nonce_caller.iter_mut().rev() {
            *byte = byte.wrapping_add(1);
            if *byte != 0 {
                break;
            }
        }
        let (key, caller, tpm) = (&*self.key, &self.nonce_caller, &mut self.nonce_tpm);
        let mut buffer = [0; MAX_COMMAND];
        let command = encode_audited(
            read,
            self.handle,
            caller,
            |code, handles, parameters| {
                let code = code.to_be_bytes();
                let names = [&name[..], &name[..]];
                let hash = match handles {
                    0 => sha256(&[&code, parameters]),
                    1 => sha256(&[&code, names[0], parameters]),
                    _ => sha256(&[&code, names[0], names[1], parameters]),
                };
                mac(key, &[&hash, caller, &*tpm, &[AUDIT_SESSION]])
                    .finalize()
                    .into_bytes()
                    .into()
            },
            &mut buffer,
        )?;
        let mut response = [0; MAX_RESPONSE];
        let size = (self.submit)(command.bytes(), &mut response).map_err(Error::Transport)?;
        let response = response.get(..size).ok_or(Codec::Length)?;
        Ok(command.decode(response, |t: &Trailer<'_>| {
            let hash = sha256(&[&[0; 4], &t.command_code.to_be_bytes(), t.parameters]);
            let good = mac(key, &[&hash, t.nonce_tpm, caller, &[t.attributes]])
                .verify_slice(t.hmac)
                .is_ok();
            if good {
                *tpm = *t.nonce_tpm;
            }
            good
        })?)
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
/// the handle. Enrollment tools use this too.
pub fn create_ek<F, E>(submit: &mut F) -> Result<(ObjectHandle, [u8; EK_PUBLIC]), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    match plain(submit, Request::CreateEk)? {
        Response::Endorsement { handle, public } => Ok((handle, public)),
        _ => Err(Codec::Protocol.into()),
    }
}

/// Prove that the TPM holds the EK named `enrolled`, then run `reads` in the
/// proven session. Returns the authenticated value of SHA-256 PCR `pcr` with
/// the result of `reads`. The proof itself is that PCR read, so it needs no NV
/// index and also holds for a TPM that was cleared. `entropy` is wiped. The EK
/// and the session are flushed on every path; a failed flush is an error.
pub fn identify<F, E, R>(
    submit: &mut F,
    entropy: &mut [u8; ENTROPY],
    enrolled: &Name,
    pcr: u8,
    reads: impl FnOnce(&mut Session<'_, F>) -> Result<R, Error<E>>,
) -> Result<([u8; DIGEST], R), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    let result = create_ek(submit).and_then(|(ek, public)| {
        let result = prove(submit, entropy, enrolled, pcr, ek, &public, reads);
        let flushed = plain(submit, Request::FlushObject { handle: ek });
        result.and_then(|value| flushed.map(|_| value))
    });
    entropy.zeroize();
    result
}

fn prove<F, E, R>(
    submit: &mut F,
    entropy: &[u8; ENTROPY],
    enrolled: &Name,
    pcr: u8,
    ek: ObjectHandle,
    public: &[u8; EK_PUBLIC],
    reads: impl FnOnce(&mut Session<'_, F>) -> Result<R, Error<E>>,
) -> Result<([u8; DIGEST], R), Error<E>>
where
    F: FnMut(&[u8], &mut [u8; MAX_RESPONSE]) -> Result<usize, E>,
{
    if ek_name(public) != *enrolled {
        return Err(Error::OtherKey);
    }
    let (secret, nonce) = entropy.split_at(DIGEST);
    let nonce_caller: [u8; DIGEST] = nonce.try_into().expect("half of ENTROPY");
    let (salt, ephemeral) = salt(secret, public).ok_or(Error::Entropy)?;
    let request = Request::StartSaltedSession {
        key: ek,
        nonce_caller: &nonce_caller,
        ephemeral: &ephemeral,
    };
    let Response::Salted { handle, nonce_tpm } = plain(submit, request)? else {
        return Err(Codec::Protocol.into());
    };
    // KDFa (Part 1, "KDFa"): counter, label, both nonces, 256 bits.
    let parts: [&[u8]; 5] = [
        &1u32.to_be_bytes(),
        b"ATH\0",
        &nonce_tpm,
        &nonce_caller,
        &256u32.to_be_bytes(),
    ];
    let mut session = Session {
        submit,
        handle,
        key: Zeroizing::new(mac(&salt, &parts).finalize().into_bytes().into()),
        nonce_caller,
        nonce_tpm,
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

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Sign-in's side of the exchange with a security key (CTAP 2.3, 6.5 and 12.7). See README.md.
//!
//! The key and the key service are not trusted here. The caller brings fresh random bytes for every
//! `secret`, `vector`, challenge and salt; there is no fallback.

use aes::Aes256;
use cbc::cipher::{block_padding::NoPadding, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use core::ops::Deref;
use ctap_core::message::{Data, PinProtocol, Point};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use p256::elliptic_curve::point::AffineCoordinates;
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::{PublicKey, Sec1Point, SecretKey};
use security_key_core::ask::{Answer, MAX_DATA, NAME};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

/// The standard allows a PIN of 4 characters up to 63 bytes (6.5.1).
pub const MIN_PIN: usize = 4;
pub const MAX_PIN: usize = 63;
const BLOCK: usize = 16;
const SECRET: usize = 32;
const MAX_SEALED: usize = BLOCK + 2 * SECRET;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The random bytes are no secret number of the curve. The caller draws again.
    Random,
    /// A point of the key is not on the curve.
    Curve,
    /// No key accepts a PIN of this form, so none is asked.
    Pin,
    /// Another answer than the one to this question, or a field with a wrong length.
    Answer,
    /// The answer is for another name.
    Name,
    /// Nobody touched the key.
    Touch,
    /// The key did not check the PIN, or says that it did when none was given.
    Verification,
    /// The credential can be copied to another device.
    Copyable,
    /// The key cannot keep this credential as sign-in needs it.
    Unfit,
    Signature,
    /// The secrets do not differ, or are zero. Such a key opens without its PIN.
    Secrets,
}

/// Encrypted bytes, or a proof. Neither is a secret.
#[derive(Clone, Copy)]
pub struct Bytes {
    data: [u8; MAX_SEALED],
    length: usize,
}

impl Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.data[..self.length]
    }
}

fn prove(protocol: PinProtocol, key: &[u8], message: &[u8]) -> Bytes {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("every length is a key");
    mac.update(message);
    let mut data = [0; MAX_SEALED];
    data[..SECRET].copy_from_slice(&mac.finalize().into_bytes());
    let length = match protocol {
        PinProtocol::One => 16,
        PinProtocol::Two => 32,
    };
    Bytes { data, length }
}

/// The right to one request, which the key gave for the PIN.
pub struct Token {
    protocol: PinProtocol,
    value: Zeroizing<[u8; MAX_SEALED]>,
    length: usize,
}

impl Token {
    /// Proves the PIN for the question with this challenge.
    pub fn prove(self, hash: &[u8; 32]) -> Bytes {
        prove(self.protocol, &self.value[..self.length], hash)
    }
}

/// What the key gave for each salt.
pub struct Secrets {
    value: Zeroizing<[u8; MAX_SEALED]>,
    length: usize,
}

impl Secrets {
    pub fn iter(&self) -> impl Iterator<Item = &[u8; SECRET]> {
        self.value[..self.length].as_chunks().0.iter()
    }
}

/// The keys for one PIN or one secret.
pub struct Exchange {
    protocol: PinProtocol,
    point: Point,
    mac: Zeroizing<[u8; 32]>,
    cipher: Zeroizing<[u8; 32]>,
}

impl Exchange {
    /// `key` is what the key answered to `Agree`. `secret` is wiped.
    pub fn agree(protocol: PinProtocol, key: &Point, secret: &mut [u8; 32]) -> Result<Self, Error> {
        let own = SecretKey::from_slice(secret);
        secret.zeroize();
        let own = own.map_err(|_| Error::Random)?;
        let public = own.public_key().to_sec1_point(false);
        let point = Point {
            x: (*public.x().ok_or(Error::Random)?).into(),
            y: (*public.y().ok_or(Error::Random)?).into(),
        };
        // The body of `p256::ecdh::diffie_hellman`; neither factor is zero.
        let shared = Zeroizing::new(
            (public_key(key)?.to_projective() * *own.to_nonzero_scalar()).to_affine(),
        );
        let z = Zeroizing::new(<[u8; 32]>::from(shared.x()));
        let mut mac = Zeroizing::new([0; 32]);
        let mut cipher = Zeroizing::new([0; 32]);
        match protocol {
            PinProtocol::One => {
                mac.copy_from_slice(&Zeroizing::new(<[u8; 32]>::from(Sha256::digest(*z)))[..]);
                *cipher = *mac;
            }
            PinProtocol::Two => {
                // Without a salt it is 32 zeros, as the protocol asks (RFC 5869, 2.2).
                let expand = Hkdf::<Sha256>::new(None, &*z);
                expand
                    .expand(b"CTAP2 HMAC key", &mut *mac)
                    .and_then(|()| expand.expand(b"CTAP2 AES key", &mut *cipher))
                    .expect("32 bytes");
            }
        }
        Ok(Self {
            protocol,
            point,
            mac,
            cipher,
        })
    }

    /// Goes with every question that uses this exchange.
    pub fn point(&self) -> Point {
        self.point
    }

    /// `plain` has whole blocks. Protocol one has no vector of its own: all zero (6.5.6).
    fn seal(&self, plain: &[u8], vector: &[u8; BLOCK]) -> Bytes {
        let mut data = [0; MAX_SEALED];
        let start = match self.protocol {
            PinProtocol::One => 0,
            PinProtocol::Two => BLOCK,
        };
        data[..start].copy_from_slice(&vector[..start]);
        let mut used = [0; BLOCK];
        used[..start].copy_from_slice(&vector[..start]);
        let length = start + plain.len();
        data[start..length].copy_from_slice(plain);
        cbc::Encryptor::<Aes256>::new((&*self.cipher).into(), &used.into())
            .encrypt_padded::<NoPadding>(&mut data[start..length], plain.len())
            .expect("whole blocks");
        Bytes { data, length }
    }

    fn open(&self, sealed: &[u8]) -> Result<(Zeroizing<[u8; MAX_SEALED]>, usize), Error> {
        let (vector, sealed) = match self.protocol {
            PinProtocol::One => ([0; BLOCK], sealed),
            PinProtocol::Two => {
                let (vector, sealed) = sealed.split_first_chunk().ok_or(Error::Answer)?;
                (*vector, sealed)
            }
        };
        let mut plain = Zeroizing::new([0; MAX_SEALED]);
        let length = sealed.len();
        let part = plain.get_mut(..length).ok_or(Error::Answer)?;
        part.copy_from_slice(sealed);
        cbc::Decryptor::<Aes256>::new((&*self.cipher).into(), &vector.into())
            .decrypt_padded::<NoPadding>(part)
            .map_err(|_| Error::Answer)?;
        Ok((plain, length))
    }

    /// The field `pin_hash` of the question for a token. A wrong PIN costs the owner an attempt,
    /// and so does a right one in another form: the caller brings it in Unicode normalisation form C (6.5.1).
    pub fn pin(&self, pin: &str, vector: &[u8; BLOCK]) -> Result<Bytes, Error> {
        if pin.chars().count() < MIN_PIN || pin.len() > MAX_PIN || pin.contains('\0') {
            return Err(Error::Pin);
        }
        let hash = Zeroizing::new(<[u8; 32]>::from(Sha256::digest(pin)));
        Ok(self.seal(&hash[..BLOCK], vector))
    }

    pub fn token(&self, answer: &Answer<'_>) -> Result<Token, Error> {
        let Answer::Token(sealed) = answer else {
            return Err(Error::Answer);
        };
        let (value, length) = self.open(sealed)?;
        match (self.protocol, length) {
            (PinProtocol::One, 16 | 32) | (PinProtocol::Two, 32) => Ok(Token {
                protocol: self.protocol,
                value,
                length,
            }),
            _ => Err(Error::Answer),
        }
    }

    /// The fields `salts` and `mac` of the question for a secret.
    pub fn salts(&self, salts: Salts<'_>, vector: &[u8; BLOCK]) -> (Bytes, Bytes) {
        let sealed = self.seal(salts.bytes(), vector);
        let mac = prove(self.protocol, &*self.mac, &sealed);
        (sealed, mac)
    }

    /// The secrets of a registered key, after every check. `pin` says whether the question had a proof of it.
    pub fn secrets(
        &self,
        public_key: &Point,
        hash: &[u8; 32],
        salts: Salts<'_>,
        pin: bool,
        answer: &Answer<'_>,
    ) -> Result<Secrets, Error> {
        let (data, sealed) = asserted(public_key, hash, answer)?;
        if !data.touched {
            return Err(Error::Touch);
        }
        if data.verified != pin {
            return Err(Error::Verification);
        }
        let (value, length) = self.open(sealed)?;
        if length != salts.bytes().len() {
            return Err(Error::Answer);
        }
        Ok(Secrets { value, length })
    }
}

/// A key gives one secret for each salt.
#[derive(Clone, Copy)]
pub enum Salts<'a> {
    One(&'a [u8; SECRET]),
    /// For the test at registration.
    Two(&'a [u8; 2 * SECRET]),
}

impl Salts<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::One(salt) => *salt,
            Self::Two(salts) => *salts,
        }
    }
}

fn public_key(point: &Point) -> Result<PublicKey, Error> {
    let point = Sec1Point::from_affine_coordinates(&point.x.into(), &point.y.into(), false);
    Option::from(PublicKey::from_sec1_point(&point)).ok_or(Error::Curve)
}

fn is_name(hash: &[u8; 32]) -> Result<(), Error> {
    if Sha256::digest(NAME)[..] == hash[..] {
        Ok(())
    } else {
        Err(Error::Name)
    }
}

/// What sign-in keeps of a new credential.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registered<'a> {
    pub credential: &'a [u8],
    pub public_key: Point,
}

/// Checks the answer to `Make`. It has no signature that says something: [`recognised`] comes next.
pub fn registered<'a>(answer: &Answer<'a>) -> Result<Registered<'a>, Error> {
    let Answer::Made {
        name_hash,
        touched,
        verified,
        copyable,
        hmac_secret,
        protect,
        public_key: point,
        credential,
    } = *answer
    else {
        return Err(Error::Answer);
    };
    is_name(name_hash)?;
    if !touched {
        return Err(Error::Touch);
    }
    if !verified {
        return Err(Error::Verification);
    }
    if copyable {
        return Err(Error::Copyable);
    }
    // Level 3 hides the credential until the PIN, so it could not be recognised before.
    if !hmac_secret || protect != 2 || credential.is_empty() {
        return Err(Error::Unfit);
    }
    public_key(&point)?;
    Ok(Registered {
        credential,
        public_key: point,
    })
}

/// The checks of every signed answer. Gives what the key signed, and the encrypted secret in it.
fn asserted<'a>(
    key: &Point,
    hash: &[u8; 32],
    answer: &Answer<'a>,
) -> Result<(Data<'a>, &'a [u8]), Error> {
    let Answer::Asserted {
        data,
        signature,
        secret,
    } = *answer
    else {
        return Err(Error::Answer);
    };
    let mut signed = [0; MAX_DATA + 32];
    let whole = signed
        .get_mut(..data.len() + hash.len())
        .ok_or(Error::Answer)?;
    whole[..data.len()].copy_from_slice(data);
    whole[data.len()..].copy_from_slice(hash);
    let signature = Signature::from_der(signature).map_err(|_| Error::Signature)?;
    VerifyingKey::from(public_key(key)?)
        .verify(whole, &signature)
        .map_err(|_| Error::Signature)?;
    let (data, sealed) = Data::signed(data).map_err(|_| Error::Answer)?;
    is_name(data.name_hash)?;
    if data.copyable {
        return Err(Error::Copyable);
    }
    // The key service also brings the secret apart; the signature covers only the one in the data.
    let sealed = sealed.unwrap_or(&[]);
    if sealed != secret {
        return Err(Error::Signature);
    }
    Ok((data, sealed))
}

/// Checks that the registered key itself answered `Recognise` for this challenge. The PIN goes only to a key
/// that passed this.
pub fn recognised(public_key: &Point, hash: &[u8; 32], answer: &Answer<'_>) -> Result<(), Error> {
    match asserted(public_key, hash, answer)? {
        (_, []) => Ok(()),
        _ => Err(Error::Answer),
    }
}

/// The test at registration: two salts with the PIN, and the same two without it when the key answers that.
pub fn differ(with_pin: &Secrets, without: Option<&Secrets>) -> Result<(), Error> {
    let all = || {
        with_pin
            .iter()
            .chain(without.into_iter().flat_map(Secrets::iter))
    };
    let same = all().enumerate().any(|(nth, secret)| {
        *secret == [0; SECRET] || all().skip(nth + 1).any(|other| other == secret)
    });
    let two = |secrets: &Secrets| secrets.length == 2 * SECRET;
    if same || !two(with_pin) || !without.is_none_or(two) {
        return Err(Error::Secrets);
    }
    Ok(())
}

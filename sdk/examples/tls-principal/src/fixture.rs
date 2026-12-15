//! TEST-only fixture identity and signed TEST time (K and B decisions on
//! #1017). The blob is read-only data embedded at build time in this
//! principal's own rodata, so the image hash covers it; the layout is written
//! by services/net-tls/examples/tls1_test_fixture.rs. Never compiled into a
//! product image: the whole module exists only with `test-tls1-fixture`.
//!
//! Length and TAG are checked before any field is parsed; every malformed,
//! truncated, oversized or trailing input is refused. The time field feeds
//! only the certificate check of this principal's TLS sessions (B a3) and is
//! TEST time, never T1 (B a4).

// Keep the verification key out of other profiles even if the module
// declaration is accidentally made unconditional.
#[cfg(not(feature = "test-tls1-fixture"))]
compile_error!("TLS1 fixture verification requires the explicit TEST profile");

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::{num::NonZeroU64, time::Duration};
use ed25519_dalek::{Signature, Signer as _, SigningKey as DalekKey, VerifyingKey};
use nieuw_os_net_tls::{profile::p3::PeerPin, tls1::Authorised};
use rustls::{
    pki_types::{alg_id, CertificateDer, DnsName, SubjectPublicKeyInfoDer, UnixTime},
    sign::{public_key_to_spki, CertifiedKey, Signer, SigningKey},
    time_provider::TimeProvider,
    SignatureAlgorithm, SignatureScheme,
};
use zeroize::Zeroizing;

use crate::link::Identity;

/// Fixed constant bound on the embedded blob (K condition).
pub const MAX: usize = 2048;
pub const TAG: &[u8; 8] = b"BTLS1FX1";
pub const VERSION: u32 = 1;
/// Domain separation of the TEST time signature; it signs seconds and record.
pub const TIME_CONTEXT: &[u8] = b"BARYON-OS TEST-ONLY TLS1 TIME FIXTURE V1\0";
const HEADER: usize = 16;
// Dedicated TEST time key, independent of both the TLS CA and update anchors.
const TIME_KEY: &[u8; 32] = include_bytes!("../fixtures/TEST-tls1-time-ed25519.pub");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Length,
    Tag,
    Version,
    Field,
    Trailing,
}

/// Why no certificate time is available; every case refuses `open`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeError {
    Missing,
    Signature,
}

pub struct Fixture<'a> {
    pub record: NonZeroU64,
    pub generation: NonZeroU64,
    pub role: u8,
    pub pin: [u8; 32],
    pub name: &'a str,
    pub alpn: &'a [u8],
    pub ca: &'a [u8],
    pub leaf: &'a [u8],
    seed: Zeroizing<[u8; 32]>,
    time: Option<(u64, [u8; 64])>,
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.0.len() {
            return Err(Error::Field);
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().unwrap_or([0; N]))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn nonzero(&mut self) -> Result<NonZeroU64, Error> {
        NonZeroU64::new(self.u64()?).ok_or(Error::Field)
    }
    fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let n = u16::from_le_bytes(self.array()?) as usize;
        match self.take(n)? {
            [] => Err(Error::Field),
            bytes => Ok(bytes),
        }
    }
}

/// Validates length and TAG first, then parses every field exactly once.
pub fn parse(blob: &[u8]) -> Result<Fixture<'_>, Error> {
    if blob.len() < HEADER || blob.len() > MAX {
        return Err(Error::Length);
    }
    if &blob[..8] != TAG {
        return Err(Error::Tag);
    }
    let length = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]);
    if length as usize != blob.len() {
        return Err(Error::Length);
    }
    if u32::from_le_bytes([blob[12], blob[13], blob[14], blob[15]]) != VERSION {
        return Err(Error::Version);
    }
    let mut c = Cursor(&blob[HEADER..]);
    let record = c.nonzero()?;
    let generation = c.nonzero()?;
    let role = c.array::<1>()?[0];
    let pin = c.array()?;
    let name = core::str::from_utf8(c.bytes()?).map_err(|_| Error::Field)?;
    let alpn = c.bytes()?;
    let ca = c.bytes()?;
    let leaf = c.bytes()?;
    let seed = Zeroizing::new(c.array()?);
    let time = match c.array::<1>()?[0] {
        0 => None,
        1 => Some((c.u64()?, c.array()?)),
        _ => return Err(Error::Field),
    };
    if !c.0.is_empty() {
        return Err(Error::Trailing);
    }
    Ok(Fixture {
        record,
        generation,
        role,
        pin,
        name,
        alpn,
        ca,
        leaf,
        seed,
        time,
    })
}

impl Fixture<'_> {
    /// The fixture's peer record and its authorised role and pin.
    pub fn authorised(&self) -> (NonZeroU64, Authorised) {
        (
            self.record,
            Authorised {
                role: self.role,
                pin: PeerPin::new(self.generation, self.pin),
            },
        )
    }

    /// Verifies the signed TEST time with the dedicated TEST-only key.
    pub fn certificate_time(&self) -> Result<FixtureTime, TimeError> {
        self.verify_time(TIME_KEY)
    }

    fn verify_time(&self, key: &[u8; 32]) -> Result<FixtureTime, TimeError> {
        let (seconds, signature) = self.time.ok_or(TimeError::Missing)?;
        let key = VerifyingKey::from_bytes(key).map_err(|_| TimeError::Signature)?;
        let mut message = TIME_CONTEXT.to_vec();
        message.extend_from_slice(&seconds.to_le_bytes());
        message.extend_from_slice(&self.record.get().to_le_bytes());
        key.verify_strict(&message, &Signature::from_bytes(&signature))
            .map_err(|_| TimeError::Signature)?;
        Ok(FixtureTime(UnixTime::since_unix_epoch(
            Duration::from_secs(seconds),
        )))
    }

    /// The principal's TEST identity; `Identity::new` requires `keys_match`.
    pub fn identity(&self) -> Option<Identity> {
        let name = DnsName::try_from(self.name).ok()?.to_owned();
        let signer = LeafSigner(Arc::new(DalekKey::from_bytes(&self.seed)));
        let leaf = CertifiedKey::new(
            vec![CertificateDer::from(self.leaf.to_vec())],
            Arc::new(signer),
        );
        Identity::new(
            self.record,
            self.alpn,
            CertificateDer::from(self.ca.to_vec()),
            name,
            leaf,
        )
        .ok()
    }
}

/// Verified TEST fixture time; the only certificate clock of the TEST profile.
#[derive(Debug)]
pub struct FixtureTime(UnixTime);

impl TimeProvider for FixtureTime {
    fn current_time(&self) -> Option<UnixTime> {
        Some(self.0)
    }
}

/// The TEST leaf signer, private to the principal's certificate resolver.
#[derive(Clone)]
struct LeafSigner(Arc<DalekKey>);

impl core::fmt::Debug for LeafSigner {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LeafSigner").finish_non_exhaustive()
    }
}

impl SigningKey for LeafSigner {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        offered
            .contains(&SignatureScheme::ED25519)
            .then(|| Box::new(self.clone()) as Box<dyn Signer>)
    }

    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(public_key_to_spki(
            &alg_id::ED25519,
            self.0.verifying_key().as_bytes(),
        ))
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::ED25519
    }
}

impl Signer for LeafSigner {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rustls::Error> {
        Ok(self.0.sign(message).to_bytes().to_vec())
    }

    fn scheme(&self) -> SignatureScheme {
        SignatureScheme::ED25519
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOB: &[u8] = include_bytes!("../fixtures/TEST-tls1-fixture.bin");
    const NO_TIME: &[u8] = include_bytes!("../fixtures/TEST-tls1-fixture-no-time.bin");
    const FIXTURE_TIME: u64 = 1_796_126_400;

    fn with_length(mut blob: Vec<u8>) -> Vec<u8> {
        let length = (blob.len() as u32).to_le_bytes();
        blob[8..12].copy_from_slice(&length);
        blob
    }

    #[test]
    fn the_committed_blob_parses_and_its_signed_time_verifies() {
        assert!(BLOB.len() <= MAX);
        let fixture = parse(BLOB).unwrap();
        assert_eq!((fixture.record.get(), fixture.generation.get()), (1, 1));
        assert_eq!(fixture.name, "peer.tls1.qemu-only.test");
        assert_eq!(
            fixture
                .certificate_time()
                .unwrap()
                .current_time()
                .unwrap()
                .as_secs(),
            FIXTURE_TIME
        );
        assert!(fixture.identity().is_some());
    }

    #[test]
    fn length_and_tag_are_checked_before_any_field() {
        assert_eq!(parse(&[]).err(), Some(Error::Length));
        assert_eq!(parse(&vec![0; MAX + 1]).err(), Some(Error::Length));
        let mut tag = BLOB.to_vec();
        tag[0] ^= 1;
        assert_eq!(parse(&tag).err(), Some(Error::Tag));
        assert_eq!(parse(&BLOB[..BLOB.len() - 1]).err(), Some(Error::Length));
        let mut version = BLOB.to_vec();
        version[12] = 2;
        assert_eq!(parse(&version).err(), Some(Error::Version));
        // A consistent length field still refuses truncation and trailing data.
        let truncated = with_length(BLOB[..BLOB.len() - 1].to_vec());
        assert_eq!(parse(&truncated).err(), Some(Error::Field));
        let mut trailing = BLOB.to_vec();
        trailing.push(0);
        assert_eq!(parse(&with_length(trailing)).err(), Some(Error::Trailing));
    }

    #[test]
    fn missing_unsigned_tampered_or_foreign_time_is_refused() {
        assert_eq!(
            parse(NO_TIME).unwrap().certificate_time().err(),
            Some(TimeError::Missing)
        );
        let end = BLOB.len();
        let mut unsigned = BLOB.to_vec();
        unsigned[end - 64..].fill(0);
        assert_eq!(
            parse(&unsigned).unwrap().certificate_time().err(),
            Some(TimeError::Signature)
        );
        let mut tampered = BLOB.to_vec();
        tampered[end - 72] ^= 1;
        assert_eq!(
            parse(&tampered).unwrap().certificate_time().err(),
            Some(TimeError::Signature)
        );
        let mut record = BLOB.to_vec();
        record[16] = 2;
        assert_eq!(
            parse(&record).unwrap().certificate_time().err(),
            Some(TimeError::Signature)
        );
        let other = DalekKey::from_bytes(&[7; 32]).verifying_key().to_bytes();
        assert_eq!(
            parse(BLOB).unwrap().verify_time(&other).err(),
            Some(TimeError::Signature)
        );
    }

    #[test]
    fn a_leaf_key_that_does_not_match_its_certificate_is_not_published() {
        let mut fixture = parse(BLOB).unwrap();
        assert!(fixture.identity().is_some());
        fixture.seed = Zeroizing::new([9; 32]);
        assert!(fixture.identity().is_none());
    }
}

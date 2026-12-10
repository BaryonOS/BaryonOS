//! Reproducible generator of the public TEST-only TLS1 fixture (N03 slice A,
//! B decision on #1017). QEMU acceptance only: every key below is derived from
//! a public label, so nothing here is secret and nothing may enter a product
//! trust store, image or update anchor. It does not reuse tools/update-keys.
//!
//! `--out DIR` writes the files; `--check DIR` regenerates them in memory and
//! fails unless every committed file is byte-identical.

use ed25519_dalek::{Signer as _, SigningKey};
use rcgen::{
    date_time_ymd, BasicConstraints, CertificateParams, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyUsagePurpose, PublicKeyData, SerialNumber,
    SignatureAlgorithm, PKCS_ED25519,
};
use sha2::{Digest, Sha256};
use std::{path::Path, process::ExitCode, time::Duration};

/// TEST fixture time 2026-12-01T12:00:00Z. Labelled TEST time: never T1.
const FIXTURE_TIME: u64 = 1_796_126_400;
const RECORD: u64 = 1;
const GENERATION: u64 = 1;
const ROLE: u8 = 1;
const PEER_NAME: &str = "peer.tls1.qemu-only.test";
const PRINCIPAL_NAME: &str = "principal.tls1.qemu-only.test";
const ALPN: &[u8] = b"baryon-tls1-test/1";
/// Must match `TAG`, `VERSION` and `TIME_CONTEXT` in the TLS principal.
const TAG: &[u8; 8] = b"BTLS1FX1";
const VERSION: u32 = 1;
const TIME_CONTEXT: &[u8] = b"BARYON-OS TEST-ONLY TLS1 TIME FIXTURE V1\0";
const SEED_CONTEXT: &str = "BARYON-OS TEST-ONLY TLS1 QEMU SEED V1/";

/// Public, label-derived Ed25519 seed: reproducible and deliberately not secret.
fn seed(label: &str) -> [u8; 32] {
    Sha256::digest(format!("{SEED_CONTEXT}{label}")).into()
}

struct Key(SigningKey, Vec<u8>);

impl Key {
    fn new(label: &str) -> Self {
        let key = SigningKey::from_bytes(&seed(label));
        let public = key.verifying_key().to_bytes().to_vec();
        Self(key, public)
    }
}

impl PublicKeyData for Key {
    fn der_bytes(&self) -> &[u8] {
        &self.1
    }
    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ED25519
    }
}

impl rcgen::SigningKey for Key {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        Ok(self.0.sign(message).to_bytes().to_vec())
    }
}

fn base(common_name: &str, serial: u64) -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, common_name);
    params.serial_number = Some(SerialNumber::from(serial));
    // Valid only around the TEST fixture time: 11:00Z..13:00Z.
    let day = date_time_ymd(2026, 12, 1);
    params.not_before = day + Duration::from_secs(11 * 3600);
    params.not_after = day + Duration::from_secs(13 * 3600);
    params
}

fn ca(common_name: &str, serial: u64, key: Key) -> (Vec<u8>, Issuer<'static, Key>) {
    let mut params = base(common_name, serial);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let der = params.self_signed(&key).unwrap().der().to_vec();
    (der, Issuer::new(params, key))
}

fn leaf(
    common_name: &str,
    serial: u64,
    name: &str,
    usage: ExtendedKeyUsagePurpose,
    key: &Key,
    issuer: &Issuer<'_, Key>,
) -> Vec<u8> {
    let mut params = base(common_name, serial);
    params.subject_alt_names = vec![rcgen::SanType::DnsName(name.try_into().unwrap())];
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![usage];
    params.signed_by(key, issuer).unwrap().der().to_vec()
}

fn put(blob: &mut Vec<u8>, bytes: &[u8]) {
    blob.extend_from_slice(&u16::try_from(bytes.len()).unwrap().to_le_bytes());
    blob.extend_from_slice(bytes);
}

/// The principal's read-only fixture blob; layout mirrors `fixture::parse`.
fn blob(
    ca: &[u8],
    principal: &[u8],
    principal_seed: &[u8; 32],
    pin: [u8; 32],
    time: Option<&Key>,
) -> Vec<u8> {
    let mut blob = TAG.to_vec();
    blob.extend_from_slice(&[0; 4]);
    blob.extend_from_slice(&VERSION.to_le_bytes());
    blob.extend_from_slice(&RECORD.to_le_bytes());
    blob.extend_from_slice(&GENERATION.to_le_bytes());
    blob.push(ROLE);
    blob.extend_from_slice(&pin);
    put(&mut blob, PEER_NAME.as_bytes());
    put(&mut blob, ALPN);
    put(&mut blob, ca);
    put(&mut blob, principal);
    blob.extend_from_slice(principal_seed);
    match time {
        // Missing time field: the principal must refuse every open.
        None => blob.push(0),
        Some(key) => {
            blob.push(1);
            let mut message = TIME_CONTEXT.to_vec();
            message.extend_from_slice(&FIXTURE_TIME.to_le_bytes());
            message.extend_from_slice(&RECORD.to_le_bytes());
            blob.extend_from_slice(&FIXTURE_TIME.to_le_bytes());
            blob.extend_from_slice(&key.0.sign(&message).to_bytes());
        }
    }
    let length = u32::try_from(blob.len()).unwrap().to_le_bytes();
    blob[8..12].copy_from_slice(&length);
    blob
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    let (ca_der, issuer) = ca(
        "TEST QEMU-only Baryon OS TLS1 fixture CA (never in a product trust store)",
        1,
        Key::new("ca"),
    );
    let (other_der, other_issuer) = ca(
        "TEST QEMU-only unrelated TLS1 CA (wrong-certificate negative only)",
        2,
        Key::new("other-ca"),
    );
    let peer_key = Key::new("peer");
    let principal_key = Key::new("principal");
    let time_key = Key::new("time");
    let peer = leaf(
        "TEST QEMU-only TLS1 host peer",
        3,
        PEER_NAME,
        ExtendedKeyUsagePurpose::ServerAuth,
        &peer_key,
        &issuer,
    );
    // Same key and name as the genuine peer, so only the trust anchor differs.
    let other_peer = leaf(
        "TEST QEMU-only TLS1 host peer (unrelated CA)",
        4,
        PEER_NAME,
        ExtendedKeyUsagePurpose::ServerAuth,
        &peer_key,
        &other_issuer,
    );
    let principal = leaf(
        "TEST QEMU-only TLS1 principal",
        5,
        PRINCIPAL_NAME,
        ExtendedKeyUsagePurpose::ClientAuth,
        &principal_key,
        &issuer,
    );
    let pin: [u8; 32] = Sha256::digest(peer_key.subject_public_key_info()).into();
    let principal_seed = seed("principal");
    vec![
        ("TEST-tls1-ca.crt", ca_der.clone()),
        ("TEST-tls1-other-ca.crt", other_der),
        ("TEST-tls1-peer.crt", peer),
        ("TEST-tls1-other-peer.crt", other_peer),
        ("TEST-tls1-peer-ed25519.seed", seed("peer").to_vec()),
        ("TEST-tls1-principal.crt", principal.clone()),
        ("TEST-tls1-time-ed25519.pub", time_key.1.clone()),
        (
            "TEST-tls1-fixture.bin",
            blob(&ca_der, &principal, &principal_seed, pin, Some(&time_key)),
        ),
        (
            "TEST-tls1-fixture-no-time.bin",
            blob(&ca_der, &principal, &principal_seed, pin, None),
        ),
    ]
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, dir) = match args.as_slice() {
        [mode, dir] if mode == "--out" || mode == "--check" => (mode.as_str(), Path::new(dir)),
        _ => {
            eprintln!("usage: tls1_test_fixture (--out|--check) DIR");
            return ExitCode::from(2);
        }
    };
    let mut ok = true;
    for (name, bytes) in files() {
        let path = dir.join(name);
        if mode == "--out" {
            if let Err(error) = std::fs::write(&path, &bytes) {
                eprintln!("write {name}: {error}");
                ok = false;
            }
        } else if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
            eprintln!("differs: {name}");
            ok = false;
        }
    }
    println!(
        "{{\"mode\":\"{}\",\"fixture_time\":{FIXTURE_TIME},\"passed\":{ok}}}",
        &mode[2..]
    );
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

//! The session functions against values of OpenSSL 4.1.1, which shares no code
//! with this crate: `pkeyutl -derive`, `kdf SSKDF` (KDFe), `kdf KBKDF` (KDFa),
//! `mac HMAC`. The EK is the one of `transcript.txt`; every secret is a public
//! TEST value.
use crate::{cp_hash, ek_name, salt, AuthValue, Error, Key, Role};
use nieuw_os_tpm_crb::codec::Trailer;

const SECRET: [u8; 32] = [0x42; 32];
const NONCE_TPM: [u8; 32] = [0x51; 32];
const CODE: u32 = 0x12a;

fn hex<const N: usize>(text: &str) -> [u8; N] {
    std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
}

fn ek() -> [u8; 122] {
    let answer = include_str!("../tests/transcript.txt")
        .lines()
        .nth(1)
        .unwrap();
    hex(&answer[40..])
}

fn key() -> Key {
    let salt = salt::<()>(SECRET.into(), &ek(), &ek_name(&ek())).unwrap().0;
    Key::new(&salt, &NONCE_TPM, &[0x62; 32])
}

/// 29 bytes and three zeros. OpenSSL got the 29 bytes.
fn auth() -> AuthValue {
    AuthValue::new(&std::array::from_fn(
        |i| if i < 29 { i as u8 + 1 } else { 0 },
    ))
}

fn parameters() -> [u8; 40] {
    std::array::from_fn(|i| 200 + i as u8)
}

#[test]
fn the_salt_and_the_ephemeral_point() {
    let (salt, (x, y)) = salt::<()>(SECRET.into(), &ek(), &ek_name(&ek())).unwrap();
    assert_eq!(
        *salt,
        hex("72a81827dfe9b86153efcf44122d67c5528ceffd07eab7d140ec1e40e287bec6")
    );
    assert_eq!(
        (x, y),
        (
            hex("3ad3861a95621392516bb593ef05583ed2e5866f5cb6260a3017237fd89b90af"),
            hex("d0961c7e37075a6791a39c61f56295b02b6d26567b615e60aa41ee1c8e83388d")
        )
    );
}

#[test]
fn a_salt_goes_only_to_the_enrolled_key() {
    for at in 0..34 {
        let mut other = ek_name(&ek());
        other[at] ^= 1;
        assert_eq!(
            salt::<()>(SECRET.into(), &ek(), &other),
            Err(Error::OtherKey)
        );
    }
    // No point of the curve, and no scalar of it.
    let mut bad = ek();
    bad[121] ^= 1;
    let result = salt::<()>(SECRET.into(), &bad, &ek_name(&bad));
    assert_eq!(result, Err(Error::Curve));
    for secret in [[0; 32], [0xff; 32]] {
        let result = salt::<()>(secret.into(), &ek(), &ek_name(&ek()));
        assert_eq!(result, Err(Error::Entropy));
    }
}

#[test]
fn the_hmac_of_a_command() {
    let mut name = [0x71; 34];
    name[..2].copy_from_slice(&[0, 0x0b]);
    let hash = cp_hash(CODE, &[&name, &[0x40, 0, 0, 1]], &parameters());
    assert_eq!(
        hash,
        hex("475f34e8f07d5723dd0ed32cac76c2a3135e2f04ec696acebd57940708893a9b")
    );
    for (auth, mac) in [
        (
            auth(),
            "e8595bb4a1c624443038641f9119259dea5162e63d810f31d2a2492d9854978a",
        ),
        (
            AuthValue::EMPTY,
            "35950826c7c6f0f1703757ed081f9419a253ee928f51a28df84f09179ddfe4cc",
        ),
    ] {
        let got = key().command(&auth, &hash, &[0x63; 32], &NONCE_TPM, 0x61);
        assert_eq!(got, hex(mac));
    }
}

#[test]
fn only_the_exact_answer_is_accepted() {
    let (parameters, nonce_tpm, caller) = (parameters(), [0x52; 32], [0x63; 32]);
    let hmac = hex("a4581602ef8db04730b3c0542bc2523b41661029e38f47662133e882255649c2");
    let good = Trailer {
        command_code: CODE,
        parameters: &parameters,
        nonce_tpm: &nonce_tpm,
        attributes: 0x41,
        hmac: &hmac,
    };
    assert!(key().accepts(&auth(), &good, &caller));
    // Another nonce: the answer to an earlier command.
    assert!(!key().accepts(&auth(), &good, &[0x62; 32]));
    assert!(!key().accepts(&AuthValue::EMPTY, &good, &caller));
    let refused = |change: Trailer<'_>| assert!(!key().accepts(&auth(), &change, &caller));
    refused(Trailer {
        command_code: CODE + 1,
        ..good
    });
    refused(Trailer {
        attributes: 0x40,
        ..good
    });
    refused(Trailer {
        parameters: &parameters[..39],
        ..good
    });
    for at in 0..32 {
        let (mut nonce, mut mac) = (nonce_tpm, hmac);
        nonce[at] ^= 1;
        mac[at] ^= 1;
        refused(Trailer {
            nonce_tpm: &nonce,
            ..good
        });
        refused(Trailer { hmac: &mac, ..good });
    }
    for at in 0..40 {
        let mut other = parameters;
        other[at] ^= 1;
        refused(Trailer {
            parameters: &other,
            ..good
        });
    }
}

/// Two full blocks and six bytes: KDFa is the KBKDF of OpenSSL in counter mode
/// with HMAC-SHA-256, a zero byte after the label and the length in 32 bits.
#[test]
fn the_mask_of_a_parameter() {
    let mut parameter = [0; 70];
    key().obfuscate(&auth(), &[0x63; 32], &NONCE_TPM, &mut parameter);
    assert_eq!(parameter, hex("eddf2cdcb0aa3a6870e76c8f6ea6afc8f727c19af0e90d9ba5b3056fd5d70077af604d00f8ccb3cfc3bc8e258225613a12a5e9ea6141cfdad0c661c1be09920d52231e5d9a19"));
    key().obfuscate(&auth(), &[0x63; 32], &NONCE_TPM, &mut parameter);
    assert_eq!(parameter, [0; 70]);
}

/// A turn that is dropped, and an answer that is refused, use up their nonce.
#[test]
fn a_nonce_never_comes_back() {
    let mut session = crate::SessionKey::new(SECRET.into(), &NONCE_TPM, &[0xff; 32]);
    let mut masks = std::collections::BTreeSet::new();
    let mut nonces = std::collections::BTreeSet::new();
    let auth = auth();
    for round in 0..600 {
        let mut secret = [0; 32];
        let turn = session.turn(Role::Value(&auth), Some(&mut secret));
        assert!(nonces.insert(turn.nonce()) && masks.insert(secret));
        if round % 2 == 0 {
            let (hmac, sent) = turn.sign(&[0; 32], 0x21).unwrap();
            let answer = Trailer {
                command_code: CODE,
                parameters: &[],
                nonce_tpm: &[0x52; 32],
                attributes: 0x21,
                hmac: &hmac,
            };
            assert!(sent.accept(&answer).is_err());
        }
    }
}

/// A secret that was not encrypted is not signed as encrypted, nor the other way round.
#[test]
fn a_forgotten_secret_is_not_signed() {
    let mut session = crate::SessionKey::new(SECRET.into(), &NONCE_TPM, &[0x62; 32]);
    for (attributes, encrypted) in [(0x01, false), (0x21, true), (0x41, false), (0x61, true)] {
        let plain = session.turn(Role::Audit, None);
        assert_eq!(plain.sign(&[0; 32], attributes).is_some(), !encrypted);
        let secret = session.turn(Role::Audit, Some(&mut [0; 32]));
        assert_eq!(secret.sign(&[0; 32], attributes).is_some(), encrypted);
    }
}

/// The empty authValue is that of an audit session; a policy leaves the value
/// out of the HMAC and not out of the mask.
#[test]
fn the_role_chooses_where_the_value_counts() {
    let auth = auth();
    let is = |role: Role<'_>| (role.hmac().0 == auth.0, role.mask().0 == auth.0);
    assert_eq!(is(Role::Audit), (false, false));
    assert_eq!(is(Role::Value(&auth)), (true, true));
    assert_eq!(is(Role::Policy(&auth)), (false, true));
    assert_eq!(Role::Audit.mask().0, [0; 32]);
    assert_eq!(Role::Policy(&auth).hmac().0, [0; 32]);
}

/// `open` gives the value of the right answer and nothing of any other.
#[test]
fn only_an_accepted_answer_is_opened() {
    let nonce_tpm = [0x52; 32];
    // The TPM's side of one answer, with the attributes and the size it states.
    let open = |attributes: u8, asked: u8, size: u8, extra: usize, flip: bool| {
        let mut session = crate::SessionKey::new(SECRET.into(), &NONCE_TPM, &[0x62; 32]);
        let auth = auth();
        let turn = session.turn(Role::Value(&auth), None);
        let caller = turn.nonce();
        let (_, sent) = turn.sign(&[0; 32], asked)?;
        let mut parameters = vec![0x33; 34 + extra];
        parameters[..2].copy_from_slice(&[0, size]);
        let tpm = Key::new(&SECRET, &NONCE_TPM, &[0x62; 32]);
        tpm.obfuscate(&auth, &nonce_tpm, &caller, &mut parameters[2..34]);
        let rp_hash = crate::sha256(&[&[0; 4], &CODE.to_be_bytes(), &parameters]);
        let mut hmac = tpm.command(&auth, &rp_hash, &nonce_tpm, &caller, attributes);
        hmac[31] ^= u8::from(flip);
        let answer = Trailer {
            command_code: CODE,
            parameters: &parameters,
            nonce_tpm: &nonce_tpm,
            attributes,
            hmac: &hmac,
        };
        Some(*sent.accept(&answer).ok()?.open::<32>()?)
    };
    assert_eq!(open(0x41, 0x41, 32, 0, false), Some([0x33; 32]));
    assert_eq!(open(0x41, 0x41, 32, 0, true), None);
    // An answer that was not asked for encrypted, or that says it is not.
    assert_eq!(open(0x01, 0x01, 32, 0, false), None);
    assert_eq!(open(0x01, 0x41, 32, 0, false), None);
    assert_eq!(open(0x41, 0x41, 31, 0, false), None);
    assert_eq!(open(0x41, 0x41, 32, 1, false), None);
    assert_eq!(open(0x41, 0x41, 33, 1, false), None);
}

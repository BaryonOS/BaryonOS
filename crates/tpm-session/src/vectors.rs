//! The session functions against values of OpenSSL 3.0.13, which shares no code
//! with this crate: `pkeyutl -derive`, `kdf SSKDF` (KDFe), `kdf KBKDF` (KDFa),
//! `mac HMAC`. The EK is the one of `transcript.txt`; every secret is a public
//! TEST value.
use crate::{cp_hash, ek_name, salt, AuthValue, Error, Key, Role, Session, SessionKey};
use nieuw_os_tpm_crb::codec::{EkPublic, HmacSession, Trailer, MAX_RESPONSE};

const SECRET: [u8; crate::SECRET] = [0x42; crate::SECRET];
const NONCE_TPM: [u8; 32] = [0x51; 32];
const CODE: u32 = 0x12a;

fn hex<const N: usize>(text: &str) -> [u8; N] {
    std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
}

fn ek() -> EkPublic {
    let answer = include_str!("../tests/transcript.txt")
        .lines()
        .nth(1)
        .unwrap();
    EkPublic::new(&hex::<170>(&answer[40..])).unwrap()
}

/// A salt without its origin.
fn bare() -> crate::Salt {
    crate::Salt {
        value: [0x42; 48].into(),
        length: 48,
    }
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
    let (salt, opening) = salt::<()>(SECRET.into(), &ek(), &ek_name(&ek())).unwrap();
    assert_eq!(
        *salt.value,
        hex("74a1b816afe9a6ecf9def6e02a93d4857347ff0fd0b2ca687932ba706861f74fff2a24557fc36275b28654092348aaf6")
    );
    let bytes = opening.bytes();
    assert_eq!([&bytes[..2], &bytes[50..52]], [[0, 48]; 2]);
    assert_eq!(
        (bytes[2..50].try_into().unwrap(), bytes[52..].try_into().unwrap()),
        (
            hex::<48>("72ccde33753762245e015da92e48fa028495522dc42356c7e3df51dcf56a5e19de742acd3a19f79af372dc9705f560d8"),
            hex::<48>("57b90511a0406ac137be61b69599ce4c86c1c5310aedcc4ff0b04abc93ae5c63d15e4a0157cf6ae7ba5fac85e7de6662")
        )
    );
}

/// The value comes from OpenSSL (ECDH) and Python (SHA-256), which also give the value above
/// with SHA-384.
#[test]
fn the_salt_for_a_key_with_sha256() {
    let mut area = [0; 154];
    area[..54].copy_from_slice(&hex::<54>("0023000b000300b20020837197674484b3f81a90cc8d46a5d724fd52d76e06520b64f2a1da1b331469aa000600800043001000040010"));
    area[54..].copy_from_slice(&ek().area()[70..]);
    let ek = EkPublic::new(&area).unwrap();
    let (salt, _) = salt::<()>(SECRET.into(), &ek, &ek_name(&ek)).unwrap();
    assert_eq!(salt.length, 32);
    assert_eq!(
        salt.value[..32],
        hex::<32>("bcb15320fe9043902447c55fa7b43d0bb2bd541bf6b57e03a1684840f78bc993")
    );
}

#[test]
fn a_salt_goes_only_to_the_enrolled_key() {
    for at in 0..50 {
        let mut other = ek_name(&ek());
        other[at] ^= 1;
        assert_eq!(
            salt::<()>(SECRET.into(), &ek(), &other).err(),
            Some(Error::OtherKey)
        );
    }
    // No point of the curve, and no scalar of it.
    let mut bad: [u8; 170] = ek().area().try_into().unwrap();
    bad[169] ^= 1;
    let bad = EkPublic::new(&bad).unwrap();
    let result = salt::<()>(SECRET.into(), &bad, &ek_name(&bad));
    assert_eq!(result.err(), Some(Error::Key));
    for secret in [[0; crate::SECRET], [0xff; crate::SECRET]] {
        let result = salt::<()>(secret.into(), &ek(), &ek_name(&ek()));
        assert_eq!(result.err(), Some(Error::Entropy));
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
            "a46b3854c70becfaf1586b8383a4f9852e99fac830a9369f3ea5945bf1b05256",
        ),
        (
            AuthValue::EMPTY,
            "971ec5e8e93f7760523cf9a95d1dd770e59998320a8039c5e2de497b2225e178",
        ),
    ] {
        let got = key().command(&auth, &hash, &[0x63; 32], &NONCE_TPM, 0x61);
        assert_eq!(got, hex(mac));
    }
}

#[test]
fn only_the_exact_answer_is_accepted() {
    let (parameters, nonce_tpm, caller) = (parameters(), [0x52; 32], [0x63; 32]);
    let hmac = hex("f25101b6d9d9e3b7ab07f462b830a455e8aced9be37b4932b8d5a89839b97270");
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
    assert_eq!(parameter, hex("8bf89d9dbcc96f66a3859e1cd45b0f87da870cfa06ba9629a889c248bad2b0fc22fb0dd4ec404b0022b0f6ac11e2542da3ddcf8f07def111a3ca5cfac64a9125a35f9f937487"));
    key().obfuscate(&auth(), &[0x63; 32], &NONCE_TPM, &mut parameter);
    assert_eq!(parameter, [0; 70]);
}

/// A turn that is dropped, and an answer that is refused, use up their nonce.
#[test]
fn a_nonce_never_comes_back() {
    let mut session = crate::SessionKey::new(bare(), &NONCE_TPM, &[0xff; 32]);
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
    let mut session = crate::SessionKey::new(bare(), &NONCE_TPM, &[0x62; 32]);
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
        let mut session = crate::SessionKey::new(bare(), &NONCE_TPM, &[0x62; 32]);
        let auth = auth();
        let turn = session.turn(Role::Value(&auth), None);
        let caller = turn.nonce();
        let (_, sent) = turn.sign(&[0; 32], asked)?;
        let mut parameters = vec![0x33; 34 + extra];
        parameters[..2].copy_from_slice(&[0, size]);
        let tpm = Key::new(&bare(), &NONCE_TPM, &[0x62; 32]);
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

/// Without the check someone on the connection chooses the weaker key by hiding P-384.
#[test]
fn an_rsa_key_is_refused_when_the_session_says_that_the_tpm_has_p384() {
    let mut rsa = [7; 50];
    rsa[..2].copy_from_slice(&[0, 0x0b]);
    rsa[34..].fill(0);
    for (curves, expected) in [
        (&[][..], Ok(())),
        (&[0, 5], Ok(())),
        (&[0, 4], Err(Error::<()>::Hidden)),
    ] {
        let own = Key::new(&bare(), &NONCE_TPM, &[0x62; 32]);
        let mut submit = |command: &[u8], out: &mut [u8; MAX_RESPONSE]| {
            let caller = command[20..52].try_into().unwrap();
            let mut parameters = vec![0, 0, 0, 0, 8, 0, 0, 0, curves.len() as u8 / 2];
            parameters.extend(curves);
            let hash = crate::sha256(&[&[0; 4], &command[6..10], &parameters]);
            let mac = own.command(&AuthValue::EMPTY, &hash, &[3; 32], caller, command[52]);
            let size = 14 + parameters.len() + 69;
            let answer = [
                &[0x80, 2, 0, 0, 0, size as u8, 0, 0, 0, 0][..],
                &[0, 0, 0, parameters.len() as u8],
                &parameters,
                &[0, 32],
                &[3; 32],
                &[command[52], 0, 32],
                &mac,
            ]
            .concat();
            out[..size].copy_from_slice(&answer);
            Ok(size)
        };
        let mut session = Session {
            submit: &mut submit,
            handle: HmacSession::new(0x0200_0000).unwrap(),
            key: SessionKey::new(bare(), &NONCE_TPM, &[0x62; 32]),
        };
        assert_eq!(session.strongest(&rsa), expected, "{curves:?}");
    }
}

//! Sign-in's side against a simulated key, and against answers that are wrong in one point.

use baryon_os_security_key_session::{
    differ, recognised, registered, Error, Exchange, Registered, Salts, Secrets, Token,
};
use ctap_core::cbor::Writer;
use ctap_core::hid::{self, Channel, Progress, Receiver};
use ctap_core::message::{self, status, Info, Permission, PinProtocol, Point};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use p256::elliptic_curve::sec1::ToSec1Point;
use security_key_core::ask::{Answer, Ask, NAME};
use security_key_simulator::{Faults, SecurityKey};
use sha2::{Digest, Sha256};
use std::hash::{BuildHasher, RandomState};

const PIN: &str = "271828";

fn random<const N: usize>() -> [u8; N] {
    std::array::from_fn(|_| RandomState::new().hash_one(0) as u8)
}

struct Key {
    key: SecurityKey,
    channel: Channel,
    info: Info,
}

fn talk(key: &mut SecurityKey, packets: hid::Packets<'_>, mut receiver: Receiver) -> Receiver {
    packets.for_each(|packet| key.push(&packet));
    if key.waits_for_touch() {
        key.touch();
    }
    while let Some(packet) = key.receive() {
        if receiver.push(&packet).unwrap() == Progress::Complete {
            return receiver;
        }
    }
    panic!("no answer")
}

impl Key {
    fn with(faults: Faults) -> Self {
        let mut key = SecurityKey::new(random(), Some(PIN), faults);
        let nonce = random();
        let opened = talk(&mut key, hid::open(&nonce).unwrap(), Receiver::opening());
        let channel = opened.channel(&nonce).unwrap().unwrap();
        let request = message::get_info().unwrap();
        let packets = hid::request(channel, request.as_bytes()).unwrap();
        let answer = talk(&mut key, packets, Receiver::answer(channel));
        let info = Info::read(answer.message().unwrap()).unwrap();
        Self { key, channel, info }
    }

    fn ask<T>(
        &mut self,
        ask: &Ask<'_>,
        read: impl FnOnce(&Answer<'_>) -> T,
    ) -> Result<T, message::Error> {
        let request = ask.command(&self.info)?;
        let packets = hid::request(self.channel, request.as_bytes()).unwrap();
        let answer = talk(&mut self.key, packets, Receiver::answer(self.channel));
        ask.answer(answer.message().unwrap())
            .map(|answer| read(&answer))
    }

    fn agree(&mut self) -> Exchange {
        let protocol = self.info.protocol().unwrap();
        let point = self.ask(&Ask::Agree { protocol }, |answer| match answer {
            Answer::Agree(point) => *point,
            other => panic!("{other:?}"),
        });
        Exchange::agree(protocol, &point.unwrap(), &mut random()).unwrap()
    }

    fn token(&mut self, permission: Permission, pin: &str) -> Result<Token, message::Error> {
        let exchange = self.agree();
        let ask = Ask::Token {
            protocol: self.info.protocol().unwrap(),
            permission,
            point: exchange.point(),
            pin_hash: &exchange.pin(pin, &random()).unwrap(),
        };
        self.ask(&ask, |answer| exchange.token(answer).unwrap())
    }

    fn register(&mut self) -> (Vec<u8>, Point) {
        let hash = random();
        let token = self.token(Permission::MakeCredential, PIN).unwrap();
        let ask = Ask::Make {
            protocol: self.info.protocol().unwrap(),
            hash: &hash,
            user: &random(),
            mac: &token.prove(&hash),
        };
        self.ask(&ask, |answer| {
            let Registered {
                credential,
                public_key,
            } = registered(answer).unwrap();
            (credential.to_vec(), public_key)
        })
        .unwrap()
    }

    fn recognise(&mut self, credential: &[u8], public: &Point) -> Result<(), Error> {
        let hash = random();
        let ask = Ask::Recognise {
            hash: &hash,
            credential,
        };
        self.ask(&ask, |answer| recognised(public, &hash, answer))
            .unwrap()
    }

    fn secrets(
        &mut self,
        (credential, public): &(Vec<u8>, Point),
        salts: Salts<'_>,
        pin: bool,
    ) -> Secrets {
        let hash = random();
        let proof = pin.then(|| {
            let token = self.token(Permission::GetAssertion, PIN).unwrap();
            token.prove(&hash)
        });
        let exchange = self.agree();
        let (sealed, mac) = exchange.salts(salts, &random());
        let ask = Ask::Secret {
            protocol: self.info.protocol().unwrap(),
            hash: &hash,
            credential,
            point: exchange.point(),
            salts: &sealed,
            mac: &mac,
            proof: proof.as_deref().unwrap_or(&[]),
        };
        self.ask(&ask, |answer| {
            exchange.secrets(public, &hash, salts, pin, answer).unwrap()
        })
        .unwrap()
    }
}

#[test]
fn a_good_key_registers_is_recognised_and_opens() {
    for only_protocol_one in [false, true] {
        for old_token in [false, true] {
            let mut key = Key::with(Faults {
                only_protocol_one,
                old_token,
                ..Faults::default()
            });
            let made = key.register();
            assert_eq!(key.recognise(&made.0, &made.1), Ok(()));
            let salts: [u8; 64] = random();
            let first = key.secrets(&made, Salts::Two(&salts), true);
            let without = key.secrets(&made, Salts::Two(&salts), false);
            assert_eq!(differ(&first, Some(&without)), Ok(()));
            assert_eq!(differ(&first, None), Ok(()), "it refused without the PIN");
            assert_eq!(differ(&first, Some(&first)), Err(Error::Secrets));

            // Each start gives the same secret for one salt.
            let one = salts.first_chunk().unwrap();
            let again = key.secrets(&made, Salts::One(one), true);
            assert_eq!(again.iter().count(), 1);
            assert_eq!(again.iter().next(), first.iter().next());
            assert_eq!(differ(&again, None), Err(Error::Secrets), "one is too few");
            let single = key.secrets(&made, Salts::One(one), false);
            let too_few = differ(&first, Some(&single));
            assert_eq!(too_few, Err(Error::Secrets), "also without the PIN");
        }
    }
}

#[test]
fn bad_keys_are_refused() {
    let mut key = Key::with(Faults {
        one_secret: true,
        ..Faults::default()
    });
    let made = key.register();
    let salts = random();
    let first = key.secrets(&made, Salts::Two(&salts), true);
    let without = key.secrets(&made, Salts::Two(&salts), false);
    assert_eq!(differ(&first, Some(&without)), Err(Error::Secrets));
    let same = [7; 64];
    let same = key.secrets(&made, Salts::Two(&same), true);
    assert_eq!(differ(&same, None), Err(Error::Secrets));

    let mut key = Key::with(Faults {
        false_signature: true,
        ..Faults::default()
    });
    let public = Forger::new().public;
    let claimed = key.recognise(&[1; 32], &public);
    assert_eq!(claimed, Err(Error::Signature));
}

#[test]
fn a_wrong_pin_is_refused_by_the_key_and_an_impossible_one_is_never_sent() {
    let mut key = Key::with(Faults::default());
    let wrong = key.token(Permission::GetAssertion, "999999").err();
    assert_eq!(wrong, Some(message::Error::Status(status::PIN_INVALID)));
    let exchange = key.agree();
    let long = "x".repeat(64);
    // Three characters of two bytes, and a zero that the standard drops.
    for pin in ["", "123", "ééé", "1234\0", &long] {
        assert_eq!(exchange.pin(pin, &random()).err(), Some(Error::Pin));
    }
    assert!(exchange.pin(&long[1..], &random()).is_ok());
}

/// A key that signs whatever the test wants.
struct Forger {
    key: SigningKey,
    public: Point,
    hash: [u8; 32],
}

const TOUCHED: u8 = 1;
const VERIFIED: u8 = 4;
const COPYABLE: u8 = 8;
const CREDENTIAL: u8 = 64;
const EXTENSIONS: u8 = 128;

impl Forger {
    fn new() -> Self {
        let key = loop {
            if let Ok(key) = SigningKey::from_slice(&random::<32>()) {
                break key;
            }
        };
        let point = key.verifying_key().as_affine().to_sec1_point(false);
        let public = Point {
            x: (*point.x().unwrap()).into(),
            y: (*point.y().unwrap()).into(),
        };
        Self {
            key,
            public,
            hash: random(),
        }
    }

    fn data(name: &str, flags: u8, rest: &[u8]) -> Vec<u8> {
        [&Sha256::digest(name)[..], &[flags, 0, 0, 0, 0], rest].concat()
    }

    fn sign(&self, data: &[u8]) -> Vec<u8> {
        let signature: Signature = self.key.sign(&[data, &self.hash].concat());
        signature.to_der().as_bytes().to_vec()
    }

    fn recognised(&self, data: &[u8], signature: &[u8]) -> Result<(), Error> {
        let secret = &[];
        recognised(
            &self.public,
            &self.hash,
            &Answer::Asserted {
                data,
                signature,
                secret,
            },
        )
    }
}

fn signed_secret(flags: u8, secret: &[u8]) -> Vec<u8> {
    let mut map = [0; 128];
    let mut writer = Writer::new(&mut map);
    writer.map(1).text("hmac-secret").bytes(secret);
    let length = writer.finish().unwrap();
    Forger::data(NAME, flags | EXTENSIONS, &map[..length])
}

#[test]
fn a_signed_answer_is_refused_for_each_wrong_point() {
    let forger = Forger::new();
    let good = Forger::data(NAME, 0, &[]);
    let signature = forger.sign(&good);
    assert_eq!(forger.recognised(&good, &signature), Ok(()));

    for (data, error) in [
        (Forger::data("example.com", 0, &[]), Error::Name),
        (Forger::data(NAME, COPYABLE, &[]), Error::Copyable),
        (good[..36].to_vec(), Error::Answer),
        // A new credential, and bytes that no flag announces.
        (Forger::data(NAME, CREDENTIAL, &[]), Error::Answer),
        (Forger::data(NAME, 0, &[0xa0]), Error::Answer),
    ] {
        assert_eq!(forger.recognised(&data, &forger.sign(&data)), Err(error));
    }
    // Another challenge, another key, one changed bit, and no signature at all.
    let wrong = Err(Error::Signature);
    let mut other = Forger::new();
    assert_eq!(forger.recognised(&good, &other.sign(&good)), wrong);
    other.public = forger.public;
    assert_eq!(other.recognised(&good, &signature), wrong);
    let mut changed = good.clone();
    changed[36] ^= 1;
    assert_eq!(forger.recognised(&changed, &signature), wrong);
    assert_eq!(forger.recognised(&good, &[]), wrong);
    // A point that is not on the curve, and an answer to another question.
    other.public.y[31] ^= 1;
    assert_eq!(
        other.recognised(&good, &signature),
        Err(Error::Curve),
        "before the signature"
    );
    let retries = Answer::Token(&[]);
    assert_eq!(
        recognised(&forger.public, &forger.hash, &retries),
        Err(Error::Answer)
    );
}

#[test]
fn a_secret_needs_the_touch_the_pin_and_the_field_of_the_signed_data() {
    let forger = Forger::new();
    let peer = Forger::new();
    for protocol in [PinProtocol::One, PinProtocol::Two] {
        let exchange = Exchange::agree(protocol, &peer.public, &mut random()).unwrap();
        let salts = random();
        let salts = Salts::Two(&salts);
        // Any bytes of the right length decrypt to something.
        let sealed = exchange.salts(salts, &random()).0;
        let check = |flags, inside: &[u8], beside: &[u8], pin| {
            let data = signed_secret(flags, inside);
            let answer = Answer::Asserted {
                data: &data,
                signature: &forger.sign(&data),
                secret: beside,
            };
            let result = exchange.secrets(&forger.public, &forger.hash, salts, pin, &answer);
            result.map(|secrets| secrets.iter().count())
        };
        let both = TOUCHED | VERIFIED;
        assert_eq!(check(both, &sealed, &sealed, true), Ok(2));
        assert_eq!(check(TOUCHED, &sealed, &sealed, false), Ok(2));
        assert_eq!(check(VERIFIED, &sealed, &sealed, true), Err(Error::Touch));
        for (flags, pin) in [(TOUCHED, true), (both, false)] {
            let result = check(flags, &sealed, &sealed, pin);
            assert_eq!(result, Err(Error::Verification));
        }
        let mut other = sealed.to_vec();
        other[0] ^= 1;
        assert_eq!(check(both, &sealed, &other, true), Err(Error::Signature));
        assert_eq!(check(both, &sealed, &[], true), Err(Error::Signature));
        // A part of the field, also when it has the right form.
        let short = &sealed[..sealed.len() - 32];
        assert_eq!(check(both, &sealed, short, true), Err(Error::Signature));
        assert_eq!(check(both, short, short, true), Err(Error::Answer));
        let part = &sealed[..sealed.len() - 1];
        assert_eq!(check(both, part, part, true), Err(Error::Answer));
        // The bytes are signed, but not as the secret. The first case starts one byte early.
        let early = [&[sealed.len() as u8], part].concat();
        assert_eq!(check(both, &sealed, &early, true), Err(Error::Signature));
        let longer = [&[0; 16], &sealed[..]].concat();
        assert_eq!(check(both, &longer, &sealed, true), Err(Error::Signature));
    }
}

#[test]
fn secrets_of_zeros_are_refused() {
    let forger = Forger::new();
    let exchange = Exchange::agree(PinProtocol::Two, &forger.public, &mut random()).unwrap();
    // What a key gives when its answer decrypts to `plain`.
    let given = |plain: &[u8; 64]| {
        let salts = Salts::Two(plain);
        let sealed = exchange.salts(salts, &random()).0;
        let data = signed_secret(TOUCHED | VERIFIED, &sealed);
        let answer = Answer::Asserted {
            data: &data,
            signature: &forger.sign(&data),
            secret: &sealed,
        };
        let secrets = exchange.secrets(&forger.public, &forger.hash, salts, true, &answer);
        secrets.unwrap()
    };
    let good: [u8; 64] = random();
    let mut half = good;
    half[32..].fill(0);
    assert_eq!(differ(&given(&good), None), Ok(()));
    assert_eq!(differ(&given(&half), None), Err(Error::Secrets));
    let without = differ(&given(&good), Some(&given(&half)));
    assert_eq!(without, Err(Error::Secrets));
}

#[test]
fn a_new_credential_is_refused_for_each_wrong_point() {
    let public = Forger::new().public;
    let name: [u8; 32] = Sha256::digest(NAME).into();
    let other: [u8; 32] = Sha256::digest("example.com").into();
    let mut off = public;
    off.y[0] ^= 1;

    type Made<'a> = (&'a [u8; 32], [bool; 4], u8, Point, &'a [u8]);
    let check = |(name_hash, flags, protect, public_key, credential): Made<'_>| {
        let [touched, verified, copyable, hmac_secret] = flags;
        registered(&Answer::Made {
            name_hash,
            touched,
            verified,
            copyable,
            hmac_secret,
            protect,
            public_key,
            credential,
        })
        .map(|made| made.credential.len())
    };
    let good = [true, true, false, true];
    assert_eq!(check((&name, good, 2, public, &[1])), Ok(1));
    let flags = |nth: usize| {
        let mut flags = good;
        flags[nth] ^= true;
        flags
    };
    for (made, error) in [
        ((&other, good, 2, public, &[1][..]), Error::Name),
        ((&name, flags(0), 2, public, &[1]), Error::Touch),
        ((&name, flags(1), 2, public, &[1]), Error::Verification),
        ((&name, flags(2), 2, public, &[1]), Error::Copyable),
        ((&name, flags(3), 2, public, &[1]), Error::Unfit),
        ((&name, good, 0, public, &[1]), Error::Unfit),
        ((&name, good, 1, public, &[1]), Error::Unfit),
        ((&name, good, 3, public, &[1]), Error::Unfit),
        ((&name, good, 2, public, &[]), Error::Unfit),
        ((&name, good, 2, off, &[1]), Error::Curve),
    ] {
        assert_eq!(check(made), Err(error));
    }
    assert_eq!(registered(&Answer::Token(&[])), Err(Error::Answer));
}

#[test]
fn an_exchange_needs_a_point_a_good_number_and_the_right_lengths() {
    let peer = Forger::new().public;
    let two = PinProtocol::Two;
    let mut off = peer;
    off.y[31] ^= 1;
    let curve = Exchange::agree(two, &off, &mut random()).err();
    assert_eq!(curve, Some(Error::Curve));
    // Zero, and more than the order of the curve.
    for mut bad in [[0; 32], [0xff; 32]] {
        let error = Exchange::agree(two, &peer, &mut bad).err();
        assert_eq!(error, Some(Error::Random));
    }
    let mut secret = random();
    assert!(Exchange::agree(two, &peer, &mut secret).is_ok());
    assert_eq!(secret, [0; 32], "wiped");

    for (protocol, good) in [(PinProtocol::One, &[16, 32][..]), (two, &[48])] {
        let exchange = Exchange::agree(protocol, &peer, &mut random()).unwrap();
        for length in 0..=255 {
            let token = exchange.token(&Answer::Token(&vec![0; length]));
            assert_eq!(token.is_ok(), good.contains(&length), "{length}");
        }
        assert!(exchange.token(&Answer::Agree(peer)).is_err());
    }
}

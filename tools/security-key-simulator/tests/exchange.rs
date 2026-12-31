//! The computer's side with `ctap-core`, against the simulated key.

use aes::cipher::{block_padding::NoPadding, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use ctap_core::hid::{self, Progress, Receiver};
use ctap_core::message::*;
use hmac::{Hmac, KeyInit, Mac};
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::{PublicKey, Sec1Point, SecretKey};
use security_key_simulator::{Faults, SecurityKey};
use sha2::{Digest, Sha256};
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

const NAME: &str = "baryon-os:sign-in";
const PIN: &str = "271828";
const HASH: [u8; 32] = [0x5a; 32];
const USER: [u8; 32] = [3; 32];
const PLATFORM: [u8; 32] = [0x21; 32];
/// The same key in each test, and another one in each run.
static SEED: LazyLock<[u8; 32]> = LazyLock::new(|| Sha256::digest(random()).into());

fn random() -> [u8; 8] {
    RandomState::new().hash_one(0).to_be_bytes()
}

struct Computer {
    key: SecurityKey,
    channel: hid::Channel,
    protocol: PinProtocol,
}

struct Shared {
    protocol: PinProtocol,
    mac: [u8; 32],
    cipher: [u8; 32],
}

fn mac(protocol: PinProtocol, key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
    mac.update(message);
    let length = if protocol == PinProtocol::Two { 32 } else { 16 };
    mac.finalize().into_bytes()[..length].to_vec()
}

fn public(point: &Point) -> PublicKey {
    let point = Sec1Point::from_affine_coordinates(&point.x.into(), &point.y.into(), false);
    Option::from(PublicKey::from_sec1_point(&point)).unwrap()
}

fn platform() -> Point {
    let point = SecretKey::from_slice(&PLATFORM)
        .unwrap()
        .public_key()
        .to_sec1_point(false);
    Point {
        x: (*point.x().unwrap()).into(),
        y: (*point.y().unwrap()).into(),
    }
}

impl Shared {
    fn encrypt(&self, plain: &[u8]) -> Vec<u8> {
        let vector = match self.protocol {
            PinProtocol::One => Default::default(),
            PinProtocol::Two => *Sha256::digest(random()).first_chunk().unwrap(),
        };
        let mut data = plain.to_vec();
        cbc::Encryptor::<aes::Aes256>::new(&self.cipher.into(), &vector.into())
            .encrypt_padded::<NoPadding>(&mut data, plain.len())
            .unwrap();
        match self.protocol {
            PinProtocol::One => data,
            PinProtocol::Two => [&vector[..], &data].concat(),
        }
    }

    fn decrypt(&self, data: &[u8]) -> Vec<u8> {
        let (vector, data) = match self.protocol {
            PinProtocol::One => (&Default::default(), data),
            PinProtocol::Two => data.split_first_chunk().unwrap(),
        };
        let mut plain = data.to_vec();
        cbc::Decryptor::<aes::Aes256>::new(&self.cipher.into(), &(*vector).into())
            .decrypt_padded::<NoPadding>(&mut plain)
            .unwrap();
        plain
    }
}

impl Computer {
    fn new(faults: Faults) -> Self {
        let mut key = SecurityKey::new(*SEED, Some(PIN), faults);
        let channel = open(&mut key);
        let mut computer = Self {
            key,
            channel,
            protocol: PinProtocol::One,
        };
        computer.protocol = computer.info().protocol().unwrap();
        computer
    }

    fn replug(&mut self) {
        self.key.plug_in();
        self.channel = open(&mut self.key);
    }

    /// Sends a command and touches the key when it asks.
    fn ask(&mut self, request: Result<Request, Error>) -> Vec<u8> {
        for packet in hid::request(self.channel, request.unwrap().as_bytes()).unwrap() {
            self.key.push(&packet);
        }
        let mut receiver = Receiver::answer(self.channel);
        loop {
            let packet = self.key.receive().expect("an answer");
            match receiver.push(&packet).unwrap() {
                Progress::Complete => return receiver.message().unwrap().to_vec(),
                Progress::Touch => self.key.touch(),
                _ => {}
            }
        }
    }

    fn info(&mut self) -> Info {
        Info::read(&self.ask(get_info())).unwrap()
    }

    fn retries(&mut self) -> PinRetries {
        PinRetries::read(&self.ask(get_pin_retries())).unwrap()
    }

    fn agree(&mut self) -> Shared {
        let answer = self.ask(get_key_agreement(self.protocol));
        let peer = public(&read_key_agreement(&answer).unwrap());
        let own = SecretKey::from_slice(&PLATFORM).unwrap();
        let secret = p256::ecdh::diffie_hellman(own.to_nonzero_scalar(), peer.as_affine());
        let z = secret.raw_secret_bytes();
        let expand = |label: &[u8]| {
            let mut key = <[u8; 32]>::default();
            hkdf::Hkdf::<Sha256>::new(None, z)
                .expand(label, &mut key)
                .unwrap();
            key
        };
        let (mac, cipher) = match self.protocol {
            PinProtocol::One => (Sha256::digest(z).into(), Sha256::digest(z).into()),
            PinProtocol::Two => (expand(b"CTAP2 HMAC key"), expand(b"CTAP2 AES key")),
        };
        Shared {
            protocol: self.protocol,
            mac,
            cipher,
        }
    }

    fn token(&mut self, pin: &str, permission: Permission) -> Result<Vec<u8>, Error> {
        let scope = self.info().pin_uv_auth_token.then_some((permission, NAME));
        let shared = self.agree();
        let hash = shared.encrypt(&Sha256::digest(pin)[..16]);
        let answer = self.ask(get_pin_token(self.protocol, &platform(), &hash, scope));
        Ok(shared.decrypt(read_pin_token(&answer, self.protocol)?))
    }

    fn register(&mut self) -> (Vec<u8>, Point) {
        let token = self.token(PIN, Permission::MakeCredential).unwrap();
        let proof = mac(self.protocol, &token, &HASH);
        let proof = PinProof {
            protocol: self.protocol,
            mac: &proof,
        };
        let answer = self.ask(make_credential(NAME, &HASH, &USER, true, proof));
        let made = Made::read(&answer).unwrap();
        assert_eq!(made.data.name_hash[..], Sha256::digest(NAME)[..]);
        assert!(made.data.touched && made.data.verified);
        assert_eq!(made.protect, Some(2));
        (made.credential.to_vec(), made.public_key)
    }

    fn recognises(&mut self, credential: &[u8], key: &Point) -> Result<bool, Error> {
        let answer = self.ask(get_assertion(NAME, &HASH, credential, Assertion::Recognise));
        let asserted = Asserted::read(&answer, credential, None)?;
        assert!(!asserted.data.touched && !asserted.data.verified);
        Ok(signed(&asserted, key))
    }

    fn secret(&mut self, credential: &[u8], key: &Point, pin: bool) -> Vec<u8> {
        let proof = pin.then(|| {
            let token = self.token(PIN, Permission::GetAssertion).unwrap();
            mac(self.protocol, &token, &HASH)
        });
        let shared = self.agree();
        let encrypted = shared.encrypt(&[[1; 32], [2; 32]].concat());
        let salts = Salts {
            protocol: self.protocol,
            platform: &platform(),
            encrypted: &encrypted,
            mac: &mac(self.protocol, &shared.mac, &encrypted),
        };
        let proof = proof.as_deref().map(|mac| PinProof {
            protocol: self.protocol,
            mac,
        });
        let kind = Assertion::Secret { salts, proof };
        let answer = self.ask(get_assertion(NAME, &HASH, credential, kind));
        let asserted = Asserted::read(&answer, credential, Some(encrypted.len())).unwrap();
        assert!(asserted.data.touched && asserted.data.verified == pin && signed(&asserted, key));
        shared.decrypt(asserted.secret.unwrap())
    }
}

fn signed(asserted: &Asserted<'_>, key: &Point) -> bool {
    let signature = Signature::from_der(asserted.signature).unwrap();
    VerifyingKey::from(public(key))
        .verify(&[asserted.data.raw, &HASH].concat(), &signature)
        .is_ok()
}

fn open(key: &mut SecurityKey) -> hid::Channel {
    let nonce = random();
    for packet in hid::open(&nonce).unwrap() {
        key.push(&packet);
    }
    let mut receiver = Receiver::opening();
    assert_eq!(
        receiver.push(&key.receive().unwrap()),
        Ok(Progress::Complete)
    );
    receiver.channel(&nonce).unwrap().unwrap()
}

#[test]
fn a_key_gives_the_same_secret_after_it_was_taken_out() {
    for only_protocol_one in [false, true] {
        for old_token in [false, true] {
            let mut computer = Computer::new(Faults {
                only_protocol_one,
                old_token,
                ..Faults::default()
            });
            let info = computer.info();
            assert!(info.ctap2 && info.hmac_secret && info.cred_protect);
            assert_eq!(info.client_pin, Some(true));
            let (credential, key) = computer.register();
            assert_eq!(computer.recognises(&credential, &key), Ok(true));
            let secret = computer.secret(&credential, &key, true);
            assert_eq!(secret.len(), 64);
            assert_ne!(secret[..32], secret[32..]);
            // Without the PIN it is another secret.
            assert_ne!(computer.secret(&credential, &key, false), secret);
            computer.replug();
            assert_eq!(computer.recognises(&credential, &key), Ok(true));
            assert_eq!(computer.secret(&credential, &key, true), secret);
            // After a reset the key knows nothing any more.
            computer.key.reset(Some(PIN));
            computer.channel = open(&mut computer.key);
            assert_eq!(
                computer.recognises(&credential, &key),
                Err(Error::Status(status::NO_CREDENTIALS))
            );
        }
    }
}

#[test]
fn wrong_pins_block_until_replug_and_then_for_good() {
    let mut computer = Computer::new(Faults::default());
    let (credential, key) = computer.register();
    let wrong = |computer: &mut Computer| {
        computer
            .token("000000", Permission::GetAssertion)
            .unwrap_err()
    };
    let mut left = 8;
    for round in 0..3 {
        for attempt in 0..3 {
            left -= 1;
            let expected = match (left, attempt) {
                (0, _) => status::PIN_BLOCKED,
                (_, 2) => status::PIN_AUTH_BLOCKED,
                _ => status::PIN_INVALID,
            };
            assert_eq!(
                wrong(&mut computer),
                Error::Status(expected),
                "{round} {attempt}"
            );
            assert_eq!(computer.retries().left, left);
            if left == 0 {
                break;
            }
        }
        if left != 0 {
            assert!(computer.retries().reinsert);
            // The right PIN does not help now, and costs nothing.
            let right = computer.token(PIN, Permission::GetAssertion);
            assert_eq!(right, Err(Error::Status(status::PIN_AUTH_BLOCKED)));
            assert_eq!(computer.retries().left, left);
        }
        computer.replug();
    }
    let right = computer.token(PIN, Permission::GetAssertion);
    assert_eq!(right, Err(Error::Status(status::PIN_BLOCKED)));
    // It still says that it knows this computer.
    assert_eq!(computer.recognises(&credential, &key), Ok(true));
}

#[test]
fn the_right_pin_gives_all_attempts_back() {
    let mut computer = Computer::new(Faults::default());
    assert!(computer.token("1", Permission::GetAssertion).is_err());
    assert_eq!(computer.retries().left, 7);
    assert!(computer.token(PIN, Permission::GetAssertion).is_ok());
    assert_eq!(computer.retries().left, 8);
}

#[test]
fn a_token_works_once_and_only_for_its_purpose() {
    let mut computer = Computer::new(Faults::default());
    let token = computer.token(PIN, Permission::GetAssertion).unwrap();
    let proof = mac(computer.protocol, &token, &HASH);
    let proof = PinProof {
        protocol: computer.protocol,
        mac: &proof,
    };
    let answer = computer.ask(make_credential(NAME, &HASH, &USER, true, proof));
    let refused = Err(Error::Status(status::PIN_AUTH_INVALID));
    assert_eq!(Made::read(&answer).map(drop), refused);

    let token = computer.token(PIN, Permission::MakeCredential).unwrap();
    let proof = mac(computer.protocol, &token, &HASH);
    let proof = PinProof {
        protocol: computer.protocol,
        mac: &proof,
    };
    let first = computer.ask(make_credential(NAME, &HASH, &USER, true, proof));
    assert!(Made::read(&first).is_ok());
    let second = computer.ask(make_credential(NAME, &HASH, &USER, true, proof));
    assert_eq!(Made::read(&second).map(drop), refused);
}

#[test]
fn the_computer_can_stop_waiting_for_a_touch() {
    let mut computer = Computer::new(Faults::default());
    let (credential, _) = computer.register();
    let shared = computer.agree();
    let encrypted = shared.encrypt(&[1; 32]);
    let salts = Salts {
        protocol: computer.protocol,
        platform: &platform(),
        encrypted: &encrypted,
        mac: &mac(computer.protocol, &shared.mac, &encrypted),
    };
    let kind = Assertion::Secret { salts, proof: None };
    let request = get_assertion(NAME, &HASH, &credential, kind).unwrap();
    for packet in hid::request(computer.channel, request.as_bytes()).unwrap() {
        computer.key.push(&packet);
    }
    let mut receiver = Receiver::answer(computer.channel);
    let waiting = computer.key.receive().unwrap();
    assert_eq!(receiver.push(&waiting), Ok(Progress::Touch));
    assert!(computer.key.waits_for_touch() && computer.key.receive().is_none());
    for packet in hid::cancel(computer.channel).unwrap() {
        computer.key.push(&packet);
    }
    let answer = computer.key.receive().unwrap();
    assert_eq!(receiver.push(&answer), Ok(Progress::Complete));
    assert_eq!(receiver.message(), Some(&[status::KEEPALIVE_CANCEL][..]));
    assert!(!computer.key.waits_for_touch());
}

#[test]
fn keys_that_do_not_fit_show_it() {
    // One secret for both, as the first version of the standard allowed.
    let mut computer = Computer::new(Faults {
        one_secret: true,
        ..Faults::default()
    });
    let (credential, key) = computer.register();
    assert_eq!(
        computer.secret(&credential, &key, true),
        computer.secret(&credential, &key, false)
    );

    let mut computer = Computer::new(Faults {
        no_secret: true,
        ..Faults::default()
    });
    assert!(!computer.info().hmac_secret);

    // It claims a credential of another key: only the signature shows the lie.
    let (credential, key) = Computer::new(Faults::default()).register();
    let mut computer = Computer::new(Faults {
        false_signature: true,
        ..Faults::default()
    });
    assert_eq!(computer.recognises(&credential, &key), Ok(false));

    let mut key = SecurityKey::new(*SEED, None, Faults::default());
    let channel = open(&mut key);
    let mut computer = Computer {
        key,
        channel,
        protocol: PinProtocol::Two,
    };
    assert_eq!(computer.info().client_pin, Some(false));
    let none = computer.token(PIN, Permission::GetAssertion);
    assert_eq!(none, Err(Error::Status(status::PIN_NOT_SET)));
}

#![forbid(unsafe_code)]

//! A security key in software, for tests only. See README.md.
//!
//! Everything it makes comes from a seed that the test gives, so it protects nothing. It follows CTAP 2.3
//! where sign-in uses it, and it can be told to misbehave.

use aes::cipher::{block_padding::NoPadding, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use ctap_core::cbor::{self, Item, Reader, Writer};
use ctap_core::hid::PACKET;
use ctap_core::message::{PinProtocol, Point};
use hmac::{Hmac, KeyInit, Mac};
use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature, SigningKey, VerifyingKey,
};
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::{PublicKey, Sec1Point, SecretKey};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

const BROADCAST: u32 = 0xffff_ffff;

mod code {
    pub const INVALID_COMMAND: u8 = 0x01;
    pub const INVALID_PARAMETER: u8 = 0x02;
    pub const INVALID_CBOR: u8 = 0x12;
    pub const MISSING_PARAMETER: u8 = 0x14;
    pub const UNSUPPORTED_ALGORITHM: u8 = 0x26;
    pub const UNSUPPORTED_OPTION: u8 = 0x2b;
    pub const KEEPALIVE_CANCEL: u8 = 0x2d;
    pub const NO_CREDENTIALS: u8 = 0x2e;
    pub const PIN_INVALID: u8 = 0x31;
    pub const PIN_BLOCKED: u8 = 0x32;
    pub const PIN_AUTH_INVALID: u8 = 0x33;
    pub const PIN_AUTH_BLOCKED: u8 = 0x34;
    pub const PIN_NOT_SET: u8 = 0x35;
}

/// How this key differs from a good one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Faults {
    /// Gives the same secret without the PIN, as the first version of the standard allowed.
    pub one_secret: bool,
    /// Knows no `hmac-secret`.
    pub no_secret: bool,
    /// Claims every credential, with a signature that is not of that credential.
    pub false_signature: bool,
    /// Knows only the older command for a PIN token.
    pub old_token: bool,
    /// Knows only PIN protocol one.
    pub only_protocol_one: bool,
}

struct Credential {
    id: Vec<u8>,
    name: String,
    key: SigningKey,
    protect: u64,
    with_pin: [u8; 32],
    without_pin: [u8; 32],
}

/// A PIN token and what it is still good for.
struct Token {
    value: [u8; 32],
    permissions: u64,
    name: Option<String>,
    verified: bool,
}

struct Incoming {
    channel: u32,
    command: u8,
    length: usize,
    data: Vec<u8>,
    next: u8,
}

/// A checked request that waits for the touch.
enum Pending {
    Make {
        name: String,
        hash: Vec<u8>,
        verified: bool,
        protect: Option<u64>,
        secret: bool,
    },
    Get {
        credential: usize,
        hash: Vec<u8>,
        verified: bool,
        salts: Option<Salts>,
    },
}

struct Salts {
    shared: Shared,
    plain: Vec<u8>,
}

/// The two keys of one exchange. Protocol one uses the same for both.
pub struct Shared {
    protocol: u64,
    mac: [u8; 32],
    cipher: [u8; 32],
}

pub struct SecurityKey {
    seed: [u8; 32],
    drawn: u64,
    faults: Faults,
    pin: Option<[u8; 16]>,
    retries: u8,
    /// Wrong PINs since the key was plugged in.
    mismatches: u8,
    credentials: Vec<Credential>,
    agreement: SecretKey,
    token: Option<Token>,
    channels: u32,
    incoming: Option<Incoming>,
    pending: Option<(u32, Pending)>,
    out: VecDeque<[u8; PACKET]>,
    signatures: u32,
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("every length is a key");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

fn point(writer: &mut Writer<'_>, key: &PublicKey, algorithm: u64) {
    let point = key.to_sec1_point(false);
    writer.map(5).unsigned(1).unsigned(2).unsigned(3);
    writer.negative(algorithm).negative(0).unsigned(1);
    writer
        .negative(1)
        .bytes(point.x().expect("not the identity"));
    writer
        .negative(2)
        .bytes(point.y().expect("not the identity"));
}

impl Shared {
    fn agree(protocol: u64, own: &SecretKey, peer: &PublicKey) -> Self {
        let secret = p256::ecdh::diffie_hellman(own.to_nonzero_scalar(), peer.as_affine());
        let z = secret.raw_secret_bytes();
        let expand = |label: &[u8]| {
            let mut key = <[u8; 32]>::default();
            // Without a salt it is 32 zeros, as the protocol asks (RFC 5869, 2.2).
            hkdf::Hkdf::<Sha256>::new(None, z)
                .expand(label, &mut key)
                .expect("32 bytes");
            key
        };
        let (mac, cipher) = match protocol {
            1 => (Sha256::digest(z).into(), Sha256::digest(z).into()),
            _ => (expand(b"CTAP2 HMAC key"), expand(b"CTAP2 AES key")),
        };
        Self {
            protocol,
            mac,
            cipher,
        }
    }

    /// The computer's side, for tests of the parts that use a key. Gives the point for the key too.
    pub fn with(protocol: PinProtocol, key: &Point) -> (Self, Point) {
        let own = SecretKey::from_slice(&[0x21; 32]).expect("a small number");
        let point = own.public_key().to_sec1_point(false);
        let point = Point {
            x: (*point.x().expect("not the identity")).into(),
            y: (*point.y().expect("not the identity")).into(),
        };
        let peer = public_key(key).expect("a point of a key");
        (Self::agree(protocol as u64, &own, &peer), point)
    }

    pub fn authenticate(&self, message: &[u8]) -> Vec<u8> {
        mac_of(self.protocol, &self.mac, message)
    }

    pub fn encrypt(&self, plain: &[u8], random: [u8; 32]) -> Vec<u8> {
        // Protocol one has no vector of its own: all zero (6.5.6).
        let mut vector = <[u8; 16]>::default();
        let mut result = Vec::new();
        if self.protocol == 2 {
            vector.copy_from_slice(&random[..16]);
            result.extend(vector);
        }
        let encryptor = cbc::Encryptor::<aes::Aes256>::new(&self.cipher.into(), &vector.into());
        let mut data = plain.to_vec();
        let length = data.len();
        encryptor
            .encrypt_padded::<NoPadding>(&mut data, length)
            .expect("whole blocks");
        result.extend(data);
        result
    }

    pub fn decrypt(&self, data: &[u8]) -> Option<Vec<u8>> {
        let (vector, data) = match self.protocol {
            2 => data.split_first_chunk::<16>()?,
            _ => (&Default::default(), data),
        };
        let mut plain = data.to_vec();
        cbc::Decryptor::<aes::Aes256>::new(&self.cipher.into(), &(*vector).into())
            .decrypt_padded::<NoPadding>(&mut plain)
            .ok()?;
        Some(plain)
    }
}

fn public_key(point: &Point) -> Option<PublicKey> {
    let point = Sec1Point::from_affine_coordinates(&point.x.into(), &point.y.into(), false);
    Option::from(PublicKey::from_sec1_point(&point))
}

/// Whether the key signed `data` and `hash`.
pub fn signed(point: &Point, data: &[u8], hash: &[u8; 32], signature: &[u8]) -> bool {
    let signature = Signature::from_der(signature);
    let (Some(key), Ok(signature)) = (public_key(point), signature) else {
        return false;
    };
    VerifyingKey::from(key)
        .verify(&[data, hash].concat(), &signature)
        .is_ok()
}

/// Proves the PIN for `hash` with the token.
pub fn prove(protocol: PinProtocol, token: &[u8], hash: &[u8; 32]) -> Vec<u8> {
    mac_of(protocol as u64, token, hash)
}

/// What a computer sends of a PIN, before it is encrypted.
pub fn half_hash(pin: &str) -> [u8; 16] {
    Sha256::digest(pin)[..16].try_into().expect("16 of 32")
}

fn mac_of(protocol: u64, key: &[u8], message: &[u8]) -> Vec<u8> {
    let mac = hmac(key, &[message]);
    mac[..if protocol == 2 { 32 } else { 16 }].to_vec()
}

/// The parameters of a command: number and value.
struct Fields<'a>(Vec<(u64, Reader<'a>)>);

impl<'a> Fields<'a> {
    fn read(input: &'a [u8]) -> Result<Self, u8> {
        let mut fields = Vec::new();
        let mut reader = cbor::single(input).map_err(|_| code::INVALID_CBOR)?;
        for _ in 0..reader.map().map_err(|_| code::INVALID_CBOR)? {
            let key = reader.unsigned().map_err(|_| code::INVALID_CBOR)?;
            fields.push((key, reader));
            reader.skip().map_err(|_| code::INVALID_CBOR)?;
        }
        Ok(Self(fields))
    }

    fn get<T>(
        &self,
        key: u64,
        read: impl FnOnce(&mut Reader<'a>) -> Result<T, cbor::Error>,
    ) -> Result<Option<T>, u8> {
        let found = self.0.iter().find(|(found, _)| *found == key);
        found
            .map(|(_, reader)| read(&mut reader.clone()).map_err(|_| code::INVALID_CBOR))
            .transpose()
    }

    fn need<T>(
        &self,
        key: u64,
        read: impl FnOnce(&mut Reader<'a>) -> Result<T, cbor::Error>,
    ) -> Result<T, u8> {
        self.get(key, read)?.ok_or(code::MISSING_PARAMETER)
    }
}

/// Reads a map with text keys, calling `field` for each. It must read the value.
fn named<'a>(
    reader: &mut Reader<'a>,
    mut field: impl FnMut(&str, &mut Reader<'a>) -> Result<(), cbor::Error>,
) -> Result<(), cbor::Error> {
    for _ in 0..reader.map()? {
        let name = reader.text()?;
        field(name, reader)?;
    }
    Ok(())
}

fn read_point(reader: &mut Reader<'_>) -> Result<Option<PublicKey>, cbor::Error> {
    let (mut x, mut y) = (None, None);
    for _ in 0..reader.map()? {
        match reader.item()? {
            Item::Negative(1) => x = Some(reader.bytes()?),
            Item::Negative(2) => y = Some(reader.bytes()?),
            _ => reader.skip()?,
        }
    }
    let coordinate = |bytes: Option<&[u8]>| <[u8; 32]>::try_from(bytes?).ok();
    let (Some(x), Some(y)) = (coordinate(x), coordinate(y)) else {
        return Ok(None);
    };
    Ok(public_key(&Point { x, y }))
}

impl SecurityKey {
    /// A key with this PIN, or without one. The same seed always gives the same key.
    pub fn new(seed: [u8; 32], pin: Option<&str>, faults: Faults) -> Self {
        let mut key = Self {
            seed,
            drawn: 0,
            faults,
            pin: pin.map(half_hash),
            retries: 8,
            mismatches: 0,
            credentials: Vec::new(),
            agreement: SecretKey::from_slice(&[1; 32]).expect("a small number"),
            token: None,
            channels: 0,
            incoming: None,
            pending: None,
            out: VecDeque::new(),
            signatures: 0,
        };
        key.plug_in();
        key
    }

    /// Takes the key out and puts it back.
    pub fn plug_in(&mut self) {
        self.agreement = self.draw_key();
        self.token = None;
        self.mismatches = 0;
        self.channels = 0;
        self.incoming = None;
        self.pending = None;
        self.out.clear();
    }

    /// What the maker's own tool can do: wipes everything on the key.
    pub fn reset(&mut self, pin: Option<&str>) {
        self.pin = pin.map(half_hash);
        self.retries = 8;
        self.credentials.clear();
        self.plug_in();
    }

    pub fn retries(&self) -> u8 {
        self.retries
    }

    pub fn waits_for_touch(&self) -> bool {
        self.pending.is_some()
    }

    fn draw(&mut self) -> [u8; 32] {
        self.drawn += 1;
        hmac(&self.seed, &[&self.drawn.to_be_bytes()])
    }

    fn draw_key(&mut self) -> SecretKey {
        loop {
            if let Ok(key) = SecretKey::from_slice(&self.draw()) {
                return key;
            }
        }
    }

    // Packets.

    /// The next packet for the computer.
    pub fn receive(&mut self) -> Option<[u8; PACKET]> {
        self.out.pop_front()
    }

    fn send(&mut self, channel: u32, command: u8, message: &[u8]) {
        let mut packet = [0; PACKET];
        packet[..4].copy_from_slice(&channel.to_be_bytes());
        packet[4] = 0x80 | command;
        packet[5..7].copy_from_slice(&(message.len() as u16).to_be_bytes());
        let (first, rest) = message.split_at(message.len().min(PACKET - 7));
        packet[7..7 + first.len()].copy_from_slice(first);
        self.out.push_back(packet);
        for (sequence, part) in rest.chunks(PACKET - 5).enumerate() {
            packet[4..].fill(0);
            packet[4] = sequence as u8;
            packet[5..5 + part.len()].copy_from_slice(part);
            self.out.push_back(packet);
        }
    }

    fn error(&mut self, channel: u32, code: u8) {
        self.send(channel, 0x3f, &[code]);
    }

    /// A packet from the computer.
    pub fn push(&mut self, packet: &[u8; PACKET]) {
        let channel = u32::from_be_bytes(packet[..4].try_into().expect("four bytes"));
        if packet[4] & 0x80 == 0 {
            match &mut self.incoming {
                Some(incoming) if incoming.channel == channel => {
                    if packet[4] != incoming.next {
                        self.incoming = None;
                        return self.error(channel, 0x04);
                    }
                    incoming.next += 1;
                    incoming.data.extend(&packet[5..]);
                }
                _ => return,
            }
        } else {
            let command = packet[4] & 0x7f;
            let length = usize::from(u16::from_be_bytes([packet[5], packet[6]]));
            if command == 0x06 {
                self.incoming = None;
                self.pending = None;
            } else if channel == 0 || channel > self.channels {
                return self.error(channel, 0x0b);
            } else if command == 0x11 {
                if let Some((waiting, _)) = self.pending.take_if(|(waiting, _)| *waiting == channel)
                {
                    self.send(waiting, 0x10, &[code::KEEPALIVE_CANCEL]);
                }
                return;
            } else if self.incoming.is_some() || self.pending.is_some() {
                return self.error(channel, 0x06);
            }
            self.incoming = Some(Incoming {
                channel,
                command,
                length,
                data: packet[7..].to_vec(),
                next: 0,
            });
        }
        if let Some(mut whole) = self.incoming.take_if(|i| i.data.len() >= i.length) {
            whole.data.truncate(whole.length);
            self.message(whole);
        }
    }

    fn message(&mut self, message: Incoming) {
        let Incoming {
            channel,
            command,
            data,
            ..
        } = message;
        match command {
            0x06 if data.len() == 8 => {
                let given = if channel == BROADCAST {
                    self.channels += 1;
                    self.channels
                } else {
                    channel
                };
                let mut answer = data;
                answer.extend(given.to_be_bytes());
                answer.extend([2, 0, 0, 0, 0x04 | 0x08]);
                self.send(channel, 0x06, &answer);
            }
            0x01 => self.send(channel, 0x01, &data),
            0x10 => match self.command(channel, &data) {
                Ok(Some(answer)) => self.send(channel, 0x10, &[&[0], &answer[..]].concat()),
                Ok(None) => self.keep_waiting(),
                Err(code) => self.send(channel, 0x10, &[code]),
            },
            _ => self.error(channel, 0x01),
        }
    }

    /// Tells the computer that the key waits for a touch, as a real one does ten times in a second.
    pub fn keep_waiting(&mut self) {
        if let Some((channel, _)) = self.pending {
            self.send(channel, 0x3b, &[2]);
        }
    }

    /// The owner touches the key. Without a request that waits, nothing happens.
    pub fn touch(&mut self) {
        let Some((channel, pending)) = self.pending.take() else {
            return;
        };
        // One touch uses the token up (6.2.2, step 9).
        if let Some(token) = &mut self.token {
            (token.verified, token.permissions) = (false, 0);
        }
        let answer = match pending {
            Pending::Make {
                name,
                hash,
                verified,
                protect,
                secret,
            } => self.make(name, &hash, verified, protect, secret),
            Pending::Get {
                credential,
                hash,
                verified,
                salts,
            } => self.assert(credential, &hash, true, verified, salts),
        };
        self.send(channel, 0x10, &[&[0], &answer[..]].concat());
    }

    // Commands. `None` means that the answer comes after a touch.

    fn command(&mut self, channel: u32, data: &[u8]) -> Result<Option<Vec<u8>>, u8> {
        let (command, data) = data.split_first().ok_or(code::INVALID_COMMAND)?;
        let pending = match command {
            0x04 => return Ok(Some(self.info())),
            0x06 => return self.client_pin(&Fields::read(data)?).map(Some),
            0x01 => self.check_make(&Fields::read(data)?)?,
            0x02 => match self.check_get(&Fields::read(data)?)? {
                Ok(answer) => return Ok(Some(answer)),
                Err(pending) => pending,
            },
            _ => return Err(code::INVALID_COMMAND),
        };
        self.pending = Some((channel, pending));
        Ok(None)
    }

    fn info(&self) -> Vec<u8> {
        write(|writer| {
            writer.map(6);
            writer.unsigned(1).array(1);
            writer.text(if self.faults.old_token {
                "FIDO_2_0"
            } else {
                "FIDO_2_1"
            });
            writer.unsigned(2);
            if self.faults.no_secret {
                writer.array(1).text("credProtect");
            } else {
                writer.array(2).text("credProtect").text("hmac-secret");
            }
            writer.unsigned(3).bytes(&[0; 16]);
            writer
                .unsigned(4)
                .map(if self.faults.old_token { 3 } else { 4 });
            writer.text("rk").bool(false).text("up").bool(true);
            writer.text("clientPin").bool(self.pin.is_some());
            if !self.faults.old_token {
                writer.text("pinUvAuthToken").bool(true);
            }
            writer.unsigned(5).unsigned(1024);
            writer.unsigned(6);
            if self.faults.only_protocol_one {
                writer.array(1).unsigned(1);
            } else {
                writer.array(2).unsigned(2).unsigned(1);
            }
        })
    }

    fn protocol(&self, protocol: u64) -> Result<u64, u8> {
        match protocol {
            1 => Ok(1),
            2 if !self.faults.only_protocol_one => Ok(2),
            _ => Err(code::INVALID_PARAMETER),
        }
    }

    fn shared(&self, protocol: u64, peer: Option<PublicKey>) -> Result<Shared, u8> {
        let peer = peer.ok_or(code::INVALID_PARAMETER)?;
        Ok(Shared::agree(protocol, &self.agreement, &peer))
    }

    fn client_pin(&mut self, fields: &Fields<'_>) -> Result<Vec<u8>, u8> {
        let command = fields.need(2, Reader::unsigned)?;
        match command {
            1 => {
                let stuck = self.mismatches >= 3;
                Ok(write(|writer| {
                    writer.map(2).unsigned(3).unsigned(self.retries.into());
                    writer.unsigned(4).bool(stuck);
                }))
            }
            2 => {
                self.protocol(fields.need(1, Reader::unsigned)?)?;
                Ok(write(|writer| {
                    writer.map(1).unsigned(1);
                    point(writer, &self.agreement.public_key(), 24);
                }))
            }
            5 => self.pin_token(fields, None),
            9 if !self.faults.old_token => {
                let permissions = fields.need(9, Reader::unsigned)?;
                if permissions == 0 {
                    return Err(code::INVALID_PARAMETER);
                }
                self.pin_token(fields, Some(permissions))
            }
            _ => Err(code::INVALID_PARAMETER),
        }
    }

    fn pin_token(&mut self, fields: &Fields<'_>, permissions: Option<u64>) -> Result<Vec<u8>, u8> {
        let protocol = self.protocol(fields.need(1, Reader::unsigned)?)?;
        let peer = fields.need(3, read_point)?;
        let hash = fields.need(6, Reader::bytes)?;
        let name = fields.get(10, Reader::text)?.map(str::to_owned);
        let expected = self.pin.ok_or(code::PIN_NOT_SET)?;
        if self.retries == 0 {
            return Err(code::PIN_BLOCKED);
        }
        if self.mismatches >= 3 {
            return Err(code::PIN_AUTH_BLOCKED);
        }
        let shared = self.shared(protocol, peer)?;
        self.retries -= 1;
        if shared.decrypt(hash).as_deref() != Some(&expected) {
            self.agreement = self.draw_key();
            self.mismatches += 1;
            return Err(if self.retries == 0 {
                code::PIN_BLOCKED
            } else if self.mismatches >= 3 {
                code::PIN_AUTH_BLOCKED
            } else {
                code::PIN_INVALID
            });
        }
        (self.retries, self.mismatches) = (8, 0);
        let value = self.draw();
        self.token = Some(Token {
            value,
            // The older command gives both (6.5.5.7.1).
            permissions: permissions.unwrap_or(3),
            name,
            verified: true,
        });
        let sealed = shared.encrypt(&value, self.draw());
        Ok(write(|writer| {
            writer.map(1).unsigned(2).bytes(&sealed);
        }))
    }

    /// Whether the request proves the PIN. A wrong proof is an error.
    fn verified(
        &mut self,
        proof: Option<&[u8]>,
        protocol: Option<u64>,
        hash: &[u8],
        name: &str,
        permission: u64,
    ) -> Result<bool, u8> {
        let Some(proof) = proof else {
            return Ok(false);
        };
        let protocol = self.protocol(protocol.ok_or(code::MISSING_PARAMETER)?)?;
        let token = self.token.as_mut().ok_or(code::PIN_AUTH_INVALID)?;
        if !token.verified
            || token.permissions & permission == 0
            || token.name.as_deref().is_some_and(|bound| bound != name)
            || mac_of(protocol, &token.value, hash) != proof
        {
            return Err(code::PIN_AUTH_INVALID);
        }
        token.name = Some(name.to_owned());
        Ok(true)
    }

    fn check_make(&mut self, fields: &Fields<'_>) -> Result<Pending, u8> {
        let hash = fields.need(1, Reader::bytes)?.to_vec();
        let mut name = None;
        fields.need(2, |reader| {
            named(reader, |key, reader| {
                if key == "id" {
                    name = Some(reader.text()?.to_owned());
                    return Ok(());
                }
                reader.skip()
            })
        })?;
        let name = name.ok_or(code::MISSING_PARAMETER)?;
        fields.need(3, Reader::map)?;
        let mut known = false;
        fields.need(4, |reader| {
            for _ in 0..reader.array()? {
                named(reader, |key, reader| {
                    if key == "alg" {
                        known |= reader.item()? == Item::Negative(6);
                        return Ok(());
                    }
                    reader.skip()
                })?;
            }
            Ok(())
        })?;
        if !known {
            return Err(code::UNSUPPORTED_ALGORITHM);
        }
        let (mut protect, mut secret) = (None, false);
        fields.get(6, |reader| {
            named(reader, |key, reader| {
                match key {
                    "credProtect" => protect = Some(reader.unsigned()?),
                    "hmac-secret" => secret = reader.bool()?,
                    _ => reader.skip()?,
                }
                Ok(())
            })
        })?;
        let proof = fields.get(8, Reader::bytes)?;
        let protocol = fields.get(9, Reader::unsigned)?;
        let verified = self.verified(proof, protocol, &hash, &name, 1)?;
        if self.pin.is_some() && !verified {
            return Err(0x36);
        }
        Ok(Pending::Make {
            name,
            hash,
            verified,
            protect,
            secret: secret && !self.faults.no_secret,
        })
    }

    fn check_get(&mut self, fields: &Fields<'_>) -> Result<Result<Vec<u8>, Pending>, u8> {
        let name = fields.need(1, Reader::text)?;
        let hash = fields.need(2, Reader::bytes)?.to_vec();
        let mut asked = Vec::new();
        fields.need(3, |reader| {
            for _ in 0..reader.array()? {
                named(reader, |key, reader| {
                    if key == "id" {
                        asked.push(reader.bytes()?.to_vec());
                        return Ok(());
                    }
                    reader.skip()
                })?;
            }
            Ok(())
        })?;
        let mut touch = true;
        fields.get(5, |reader| {
            named(reader, |key, reader| {
                let value = reader.bool()?;
                if key == "up" {
                    touch = value;
                }
                Ok(())
            })
        })?;
        let proof = fields.get(6, Reader::bytes)?;
        let protocol = fields.get(7, Reader::unsigned)?;
        let verified = self.verified(proof, protocol, &hash, name, 2)?;
        let salts = match fields.get(4, |reader| self.salts(reader))? {
            Some(salts) if !self.faults.no_secret => salts.transpose()?,
            _ => None,
        };
        if !touch && salts.is_some() {
            return Err(code::UNSUPPORTED_OPTION);
        }
        if self.faults.false_signature && self.credentials.is_empty() {
            let key = SigningKey::from(self.draw_key());
            self.credentials.push(Credential {
                id: asked.first().cloned().unwrap_or_default(),
                name: name.to_owned(),
                key,
                protect: 1,
                with_pin: [1; 32],
                without_pin: [2; 32],
            });
        }
        let credential = self
            .credentials
            .iter()
            .position(|credential| {
                credential.name == name
                    && asked.contains(&credential.id)
                    && (credential.protect < 3 || verified)
            })
            .ok_or(code::NO_CREDENTIALS)?;
        Ok(if touch {
            Err(Pending::Get {
                credential,
                hash,
                verified,
                salts,
            })
        } else {
            Ok(self.assert(credential, &hash, false, verified, None))
        })
    }

    /// The salts of `hmac-secret` (12.7), when the request has them.
    #[allow(clippy::type_complexity)]
    fn salts(&self, reader: &mut Reader<'_>) -> Result<Option<Result<Salts, u8>>, cbor::Error> {
        let mut found = None;
        named(reader, |key, reader| {
            if key != "hmac-secret" {
                return reader.skip();
            }
            let (mut peer, mut sealed, mut mac, mut protocol) = (None, &[][..], &[][..], 1);
            for _ in 0..reader.map()? {
                match reader.unsigned()? {
                    1 => peer = read_point(reader)?,
                    2 => sealed = reader.bytes()?,
                    3 => mac = reader.bytes()?,
                    4 => protocol = reader.unsigned()?,
                    _ => reader.skip()?,
                }
            }
            found = Some(self.open_salts(protocol, peer, sealed, mac));
            Ok(())
        })?;
        Ok(found)
    }

    fn open_salts(
        &self,
        protocol: u64,
        peer: Option<PublicKey>,
        sealed: &[u8],
        mac: &[u8],
    ) -> Result<Salts, u8> {
        let shared = self.shared(self.protocol(protocol)?, peer)?;
        if shared.authenticate(sealed) != mac {
            return Err(code::PIN_AUTH_INVALID);
        }
        match shared.decrypt(sealed) {
            Some(plain) if matches!(plain.len(), 32 | 64) => Ok(Salts { shared, plain }),
            _ => Err(code::INVALID_PARAMETER),
        }
    }

    // Answers.

    fn head(&mut self, name: &str, flags: u8) -> Vec<u8> {
        self.signatures += 1;
        let mut data = Sha256::digest(name).to_vec();
        data.push(flags);
        data.extend(self.signatures.to_be_bytes());
        data
    }

    fn make(
        &mut self,
        name: String,
        hash: &[u8],
        verified: bool,
        protect: Option<u64>,
        secret: bool,
    ) -> Vec<u8> {
        let private = self.draw_key();
        let public = private.public_key();
        let key = SigningKey::from(private);
        let id = [self.draw(), self.draw()].concat();
        let extensions = u64::from(protect.is_some()) + u64::from(secret);
        let flags = 0x41 | u8::from(verified) << 2 | u8::from(extensions != 0) << 7;
        let mut data = self.head(&name, flags);
        data.extend([0; 16]);
        data.extend((id.len() as u16).to_be_bytes());
        data.extend(&id);
        data.extend(write(|writer| point(writer, &public, 6)));
        if extensions != 0 {
            data.extend(write(|writer| {
                writer.map(extensions);
                if let Some(level) = protect {
                    writer.text("credProtect").unsigned(level);
                }
                if secret {
                    writer.text("hmac-secret").bool(true);
                }
            }));
        }
        let signature: Signature = key.sign(&[&data[..], hash].concat());
        let with_pin = self.draw();
        let without_pin = if self.faults.one_secret {
            with_pin
        } else {
            self.draw()
        };
        self.credentials.push(Credential {
            id,
            name,
            key,
            protect: protect.unwrap_or(1),
            with_pin,
            without_pin,
        });
        write(|writer| {
            writer.map(3).unsigned(1).text("packed");
            writer.unsigned(2).bytes(&data);
            writer.unsigned(3).map(2).text("alg").negative(6);
            writer.text("sig").bytes(signature.to_der().as_bytes());
        })
    }

    fn assert(
        &mut self,
        credential: usize,
        hash: &[u8],
        touched: bool,
        verified: bool,
        salts: Option<Salts>,
    ) -> Vec<u8> {
        let random = self.draw();
        let name = self.credentials[credential].name.clone();
        let flags = u8::from(touched) | u8::from(verified) << 2 | u8::from(salts.is_some()) << 7;
        let mut data = self.head(&name, flags);
        let credential = &self.credentials[credential];
        if let Some(salts) = salts {
            let secret = if verified {
                &credential.with_pin
            } else {
                &credential.without_pin
            };
            let outputs: Vec<u8> = salts
                .plain
                .chunks(32)
                .flat_map(|salt| hmac(secret, &[salt]))
                .collect();
            let sealed = salts.shared.encrypt(&outputs, random);
            data.extend(write(|writer| {
                writer.map(1).text("hmac-secret").bytes(&sealed);
            }));
        }
        let signature: Signature = credential.key.sign(&[&data[..], hash].concat());
        write(|writer| {
            writer.map(3).unsigned(1).map(2);
            writer.text("id").bytes(&credential.id);
            writer.text("type").text("public-key");
            writer.unsigned(2).bytes(&data);
            writer.unsigned(3).bytes(signature.to_der().as_bytes());
        })
    }
}

fn write(fill: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    let mut buffer = vec![0; 2048];
    let mut writer = Writer::new(&mut buffer);
    fill(&mut writer);
    let length = writer.finish().expect("no answer is this long");
    buffer.truncate(length);
    buffer
}

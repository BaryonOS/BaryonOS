//! The CTAP2 commands that sign-in needs, and strict readers for their answers.
//!
//! What is encrypted or signed stays opaque here: the process that holds the secrets checks it.

use crate::cbor::{self, Item, Reader, Writer};
use crate::hid::MAX_SEND;

/// A longer credential id does not fit in a key slot.
pub const MAX_CREDENTIAL_ID: usize = 255;
/// An ECDSA signature for P-256 in DER form.
pub const MAX_SIGNATURE: usize = 72;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Cbor(cbor::Error),
    /// The key refused the command, with the code of section 8.2.
    Status(u8),
    Empty,
    /// A field that this command needs is not in the answer.
    Missing,
    /// A field has a length or value that the protocol does not allow.
    Value,
}

impl From<cbor::Error> for Error {
    fn from(error: cbor::Error) -> Self {
        Self::Cbor(error)
    }
}

/// Codes of section 8.2 that the caller handles by name.
pub mod status {
    pub const KEEPALIVE_CANCEL: u8 = 0x2d;
    pub const NO_CREDENTIALS: u8 = 0x2e;
    pub const USER_ACTION_TIMEOUT: u8 = 0x2f;
    pub const PIN_INVALID: u8 = 0x31;
    pub const PIN_BLOCKED: u8 = 0x32;
    pub const PIN_AUTH_INVALID: u8 = 0x33;
    /// The key works again after it was taken out.
    pub const PIN_AUTH_BLOCKED: u8 = 0x34;
    pub const PIN_NOT_SET: u8 = 0x35;
    pub const PIN_REQUIRED: u8 = 0x36;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PinProtocol {
    One = 1,
    Two = 2,
}

impl PinProtocol {
    /// Encrypted data starts with a random block in protocol two.
    const fn prefix(self) -> usize {
        match self {
            Self::One => 0,
            Self::Two => 16,
        }
    }

    const fn authentication(self) -> usize {
        match self {
            Self::One => 16,
            Self::Two => 32,
        }
    }
}

/// A point on P-256. This crate does not check that it is on the curve.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Point {
    pub x: [u8; 32],
    pub y: [u8; 32],
}

/// The answer after its status byte.
fn body(answer: &[u8]) -> Result<Reader<'_>, Error> {
    match answer {
        [] => Err(Error::Empty),
        [0, body @ ..] => Ok(cbor::single(body)?),
        [code, ..] => Err(Error::Status(*code)),
    }
}

/// Calls `field` for every number key. Section 8: keys that are not known "MUST be ignored".
fn fields<'a>(
    reader: &mut Reader<'a>,
    mut field: impl FnMut(u64, &mut Reader<'a>) -> Result<bool, Error>,
) -> Result<(), Error> {
    for _ in 0..reader.map()? {
        let known = match reader.item()? {
            Item::Unsigned(key) => field(key, reader)?,
            _ => false,
        };
        if !known {
            reader.skip()?;
        }
    }
    Ok(())
}

// Commands.

/// A command for the key, ready for [`crate::hid::request`].
pub struct Request {
    buffer: [u8; MAX_SEND],
    length: usize,
}

impl Request {
    fn build(command: u8, write: impl FnOnce(&mut Writer<'_>)) -> Result<Self, Error> {
        let mut buffer = [0; MAX_SEND];
        let mut writer = Writer::new(&mut buffer);
        writer.raw(&[command]);
        write(&mut writer);
        let length = writer.finish().ok_or(Error::Value)?;
        Ok(Self { buffer, length })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buffer[..self.length]
    }
}

fn write_point(writer: &mut Writer<'_>, point: &Point) {
    // {1: 2 (EC2), 3: -25, -1: 1 (P-256), -2: x, -3: y}
    writer.map(5).unsigned(1).unsigned(2).unsigned(3);
    writer.negative(24).negative(0).unsigned(1);
    writer.negative(1).bytes(&point.x);
    writer.negative(2).bytes(&point.y);
}

pub fn get_info() -> Result<Request, Error> {
    Request::build(0x04, |_| {})
}

pub fn get_pin_retries() -> Result<Request, Error> {
    Request::build(0x06, |writer| {
        writer.map(1).unsigned(2).unsigned(1);
    })
}

pub fn get_key_agreement(protocol: PinProtocol) -> Result<Request, Error> {
    Request::build(0x06, |writer| {
        writer.map(2).unsigned(1).unsigned(protocol as u64);
        writer.unsigned(2).unsigned(2);
    })
}

/// What the token may be used for (6.5.5.7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Permission {
    MakeCredential = 1,
    GetAssertion = 2,
}

/// Sends the encrypted half hash of the PIN. A wrong one costs the owner an attempt.
///
/// `scope` limits the token to one use and one name. A key without the option `pinUvAuthToken` does not
/// know that form; it gets the older command, without a limit.
pub fn get_pin_token(
    protocol: PinProtocol,
    platform: &Point,
    pin_hash: &[u8],
    scope: Option<(Permission, &str)>,
) -> Result<Request, Error> {
    if pin_hash.len() != 16 + protocol.prefix() {
        return Err(Error::Value);
    }
    Request::build(0x06, |writer| {
        writer.map(if scope.is_some() { 6 } else { 4 });
        writer.unsigned(1).unsigned(protocol as u64);
        writer
            .unsigned(2)
            .unsigned(if scope.is_some() { 9 } else { 5 });
        writer.unsigned(3);
        write_point(writer, platform);
        writer.unsigned(6).bytes(pin_hash);
        if let Some((permission, name)) = scope {
            writer.unsigned(9).unsigned(permission as u64);
            writer.unsigned(10).text(name);
        }
    })
}

/// Proof of the PIN for one request: a MAC with the token over the client data hash.
#[derive(Clone, Copy)]
pub struct PinProof<'a> {
    pub protocol: PinProtocol,
    pub mac: &'a [u8],
}

impl PinProof<'_> {
    fn check(&self) -> Result<(), Error> {
        if self.mac.len() == self.protocol.authentication() {
            Ok(())
        } else {
            Err(Error::Value)
        }
    }
}

/// Makes a credential that is not listed on the key, with `hmac-secret` and, when asked, `credProtect` level 2.
pub fn make_credential(
    name: &str,
    client_data_hash: &[u8; 32],
    user: &[u8; 32],
    protect: bool,
    proof: PinProof<'_>,
) -> Result<Request, Error> {
    proof.check()?;
    Request::build(0x01, |writer| {
        writer.map(7);
        writer.unsigned(1).bytes(client_data_hash);
        writer.unsigned(2).map(1).text("id").text(name);
        writer.unsigned(3).map(1).text("id").bytes(user);
        // ES256 only.
        writer.unsigned(4).array(1).map(2);
        writer
            .text("alg")
            .negative(6)
            .text("type")
            .text("public-key");
        writer.unsigned(6).map(if protect { 2 } else { 1 });
        if protect {
            writer.text("credProtect").unsigned(2);
        }
        writer.text("hmac-secret").bool(true);
        writer.unsigned(8).bytes(proof.mac);
        writer.unsigned(9).unsigned(proof.protocol as u64);
    })
}

/// One or two encrypted salts of 32 bytes for `hmac-secret` (12.7).
#[derive(Clone, Copy)]
pub struct Salts<'a> {
    pub protocol: PinProtocol,
    pub platform: &'a Point,
    pub encrypted: &'a [u8],
    pub mac: &'a [u8],
}

#[derive(Clone, Copy)]
pub enum Assertion<'a> {
    /// Asks without a touch whether the key has this credential.
    Recognise,
    /// Asks for the secret, with a touch. Without the proof the key must answer with another secret.
    Secret {
        salts: Salts<'a>,
        proof: Option<PinProof<'a>>,
    },
}

pub fn get_assertion(
    name: &str,
    client_data_hash: &[u8; 32],
    credential: &[u8],
    kind: Assertion<'_>,
) -> Result<Request, Error> {
    if credential.is_empty() || credential.len() > MAX_CREDENTIAL_ID {
        return Err(Error::Value);
    }
    let (salts, proof) = match kind {
        Assertion::Recognise => (None, None),
        Assertion::Secret { salts, proof } => (Some(salts), proof),
    };
    if let Some(proof) = &proof {
        proof.check()?;
    }
    if let Some(salts) = &salts {
        let plain = salts.encrypted.len().checked_sub(salts.protocol.prefix());
        if !matches!(plain, Some(32 | 64)) || salts.mac.len() != salts.protocol.authentication() {
            return Err(Error::Value);
        }
    }
    Request::build(0x02, |writer| {
        writer.map(4 + if proof.is_some() { 2 } else { 0 });
        writer.unsigned(1).text(name);
        writer.unsigned(2).bytes(client_data_hash);
        writer.unsigned(3).array(1).map(2);
        writer.text("id").bytes(credential);
        writer.text("type").text("public-key");
        match salts {
            Some(salts) => {
                writer.unsigned(4).map(1).text("hmac-secret").map(4);
                writer.unsigned(1);
                write_point(writer, salts.platform);
                writer.unsigned(2).bytes(salts.encrypted);
                writer.unsigned(3).bytes(salts.mac);
                writer.unsigned(4).unsigned(salts.protocol as u64);
            }
            None => {
                writer.unsigned(5).map(1).text("up").bool(false);
            }
        }
        if let Some(proof) = proof {
            writer.unsigned(6).bytes(proof.mac);
            writer.unsigned(7).unsigned(proof.protocol as u64);
        }
    })
}

// Answers.

/// What a key says about itself. Only a test at registration shows that it is true.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Info {
    /// `FIDO_2_0`, `FIDO_2_1` or a later `FIDO_2_` version.
    pub ctap2: bool,
    pub hmac_secret: bool,
    pub cred_protect: bool,
    /// Nothing when the key knows no PIN, and false when none is set.
    pub client_pin: Option<bool>,
    /// The key knows tokens with a limited use.
    pub pin_uv_auth_token: bool,
    /// The PIN gives no right to use a credential (6.4).
    pub no_pin_for_credentials: bool,
    pub pin_change_forced: bool,
    pub protocol_one: bool,
    pub protocol_two: bool,
}

impl Info {
    pub fn read(answer: &[u8]) -> Result<Self, Error> {
        let mut info = Self::default();
        let mut versions = false;
        fields(&mut body(answer)?, |key, reader| {
            match key {
                1 => {
                    versions = true;
                    for _ in 0..reader.array()? {
                        info.ctap2 |= reader.text()?.starts_with("FIDO_2_");
                    }
                }
                2 => {
                    for _ in 0..reader.array()? {
                        match reader.text()? {
                            "hmac-secret" => info.hmac_secret = true,
                            "credProtect" => info.cred_protect = true,
                            _ => {}
                        }
                    }
                }
                4 => {
                    for _ in 0..reader.map()? {
                        let name = reader.text()?;
                        let value = reader.bool()?;
                        match name {
                            "clientPin" => info.client_pin = Some(value),
                            "pinUvAuthToken" => info.pin_uv_auth_token = value,
                            "noMcGaPermissionsWithClientPin" => info.no_pin_for_credentials = value,
                            _ => {}
                        }
                    }
                }
                6 => {
                    for _ in 0..reader.array()? {
                        match reader.unsigned()? {
                            1 => info.protocol_one = true,
                            2 => info.protocol_two = true,
                            _ => {}
                        }
                    }
                }
                12 => info.pin_change_forced = reader.bool()?,
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        if versions {
            Ok(info)
        } else {
            Err(Error::Missing)
        }
    }

    /// Protocol two where the key knows it.
    pub fn protocol(&self) -> Option<PinProtocol> {
        if self.protocol_two {
            Some(PinProtocol::Two)
        } else if self.protocol_one {
            Some(PinProtocol::One)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PinRetries {
    pub left: u8,
    /// The key accepts a PIN only after it was taken out.
    pub reinsert: bool,
}

impl PinRetries {
    pub fn read(answer: &[u8]) -> Result<Self, Error> {
        let (mut left, mut reinsert) = (None, false);
        fields(&mut body(answer)?, |key, reader| {
            match key {
                3 => left = Some(reader.unsigned()?),
                4 => reinsert = reader.bool()?,
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        let left = left.ok_or(Error::Missing)?;
        // "Authenticators MUST allow no more than 8 retries" (6.5.2.3).
        match u8::try_from(left) {
            Ok(left) if left <= 8 => Ok(Self { left, reinsert }),
            _ => Err(Error::Value),
        }
    }
}

/// Reads {1: 2, 3: algorithm, -1: 1, -2: x, -3: y} and nothing else.
fn read_point(reader: &mut Reader<'_>, algorithm: Item<'_>) -> Result<Point, Error> {
    let expected = [
        (Item::Unsigned(1), Item::Unsigned(2)),
        (Item::Unsigned(3), algorithm),
        (Item::Negative(0), Item::Unsigned(1)),
    ];
    if reader.map()? != 5 {
        return Err(Error::Value);
    }
    for (key, value) in expected {
        if reader.item()? != key || reader.item()? != value {
            return Err(Error::Value);
        }
    }
    let mut coordinate = |key| {
        if reader.item()? != Item::Negative(key) {
            return Err(Error::Value);
        }
        reader.bytes()?.try_into().map_err(|_| Error::Value)
    };
    Ok(Point {
        x: coordinate(1)?,
        y: coordinate(2)?,
    })
}

pub fn read_key_agreement(answer: &[u8]) -> Result<Point, Error> {
    let mut point = None;
    fields(&mut body(answer)?, |key, reader| {
        if key == 1 {
            point = Some(read_point(reader, Item::Negative(24))?);
        }
        Ok(key == 1)
    })?;
    point.ok_or(Error::Missing)
}

/// The token, encrypted with the shared secret.
pub fn read_pin_token(answer: &[u8], protocol: PinProtocol) -> Result<&[u8], Error> {
    let mut token = None;
    fields(&mut body(answer)?, |key, reader| {
        if key == 2 {
            token = Some(reader.bytes()?);
        }
        Ok(key == 2)
    })?;
    let token = token.ok_or(Error::Missing)?;
    match (protocol, token.len()) {
        (PinProtocol::One, 16 | 32) | (PinProtocol::Two, 48) => Ok(token),
        _ => Err(Error::Value),
    }
}

/// The part of the authenticator data that every answer has (WebAuthn, section 6.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Data<'a> {
    /// The signature covers these bytes, followed by the client data hash.
    pub raw: &'a [u8],
    pub name_hash: &'a [u8; 32],
    pub touched: bool,
    pub verified: bool,
    /// The credential may be copied to another device, so having it does not show that this key is here.
    pub copyable: bool,
}

impl<'a> Data<'a> {
    /// For sign-in, which gets these bytes with the signature. Also gives the answer of `hmac-secret` in them.
    pub fn signed(raw: &'a [u8]) -> Result<(Self, Option<&'a [u8]>), Error> {
        let (data, flags, rest) = read_data(raw)?;
        if flags & CREDENTIAL != 0 {
            return Err(Error::Value);
        }
        let mut secret = None;
        if flags & EXTENSIONS != 0 {
            let mut extensions = cbor::single(rest)?;
            for _ in 0..extensions.map()? {
                match extensions.item()? {
                    Item::Text("hmac-secret") => secret = Some(extensions.bytes()?),
                    _ => extensions.skip()?,
                }
            }
        } else if !rest.is_empty() {
            return Err(Error::Value);
        }
        Ok((data, secret))
    }
}

const TOUCHED: u8 = 0x01;
const VERIFIED: u8 = 0x04;
const COPYABLE: u8 = 0x08;
const COPIED: u8 = 0x10;
const CREDENTIAL: u8 = 0x40;
const EXTENSIONS: u8 = 0x80;

fn read_data(raw: &[u8]) -> Result<(Data<'_>, u8, &[u8]), Error> {
    let (name_hash, rest) = raw.split_first_chunk::<32>().ok_or(Error::Value)?;
    // One byte of flags and a counter of four bytes, which many keys keep at zero.
    let (&[flags, ..], rest) = rest.split_first_chunk::<5>().ok_or(Error::Value)?;
    // WebAuthn, 7.1: "If the BE bit of the flags in authData is not set, verify that the BS bit is not set."
    if flags & (COPYABLE | COPIED) == COPIED {
        return Err(Error::Value);
    }
    let data = Data {
        raw,
        name_hash,
        touched: flags & TOUCHED != 0,
        verified: flags & VERIFIED != 0,
        copyable: flags & COPYABLE != 0,
    };
    Ok((data, flags, rest))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Made<'a> {
    pub data: Data<'a>,
    pub credential: &'a [u8],
    pub public_key: Point,
    pub hmac_secret: bool,
    /// The level that the key gave, where it says so.
    pub protect: Option<u8>,
}

impl<'a> Made<'a> {
    /// The attestation, a certificate of the maker, is not read.
    pub fn read(answer: &'a [u8]) -> Result<Self, Error> {
        let mut raw = None;
        fields(&mut body(answer)?, |key, reader| {
            if key == 2 {
                raw = Some(reader.bytes()?);
            }
            Ok(key == 2)
        })?;
        let (data, flags, rest) = read_data(raw.ok_or(Error::Missing)?)?;
        if flags & CREDENTIAL == 0 {
            return Err(Error::Missing);
        }
        // The model number of 16 bytes and the length of the id.
        let (head, rest) = rest.split_first_chunk::<18>().ok_or(Error::Value)?;
        let length = usize::from(u16::from_be_bytes([head[16], head[17]]));
        if length == 0 || length > MAX_CREDENTIAL_ID {
            return Err(Error::Value);
        }
        let (credential, rest) = rest.split_at_checked(length).ok_or(Error::Value)?;
        let (mut key, rest) = cbor::split(rest)?;
        let mut made = Self {
            data,
            credential,
            public_key: read_point(&mut key, Item::Negative(6))?,
            hmac_secret: false,
            protect: None,
        };
        if flags & EXTENSIONS == 0 {
            return if rest.is_empty() {
                Ok(made)
            } else {
                Err(Error::Value)
            };
        }
        let mut extensions = cbor::single(rest)?;
        for _ in 0..extensions.map()? {
            match extensions.item()? {
                Item::Text("hmac-secret") => made.hmac_secret = extensions.bool()?,
                Item::Text("credProtect") => {
                    let level = extensions.unsigned()?;
                    if !matches!(level, 1..=3) {
                        return Err(Error::Value);
                    }
                    made.protect = Some(level as u8);
                }
                _ => extensions.skip()?,
            }
        }
        Ok(made)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Asserted<'a> {
    pub data: Data<'a>,
    /// Not checked here.
    pub signature: &'a [u8],
    /// The answer of `hmac-secret`, encrypted with the shared secret.
    pub secret: Option<&'a [u8]>,
}

impl<'a> Asserted<'a> {
    /// `credential` is the one that was asked for. `salts` is set when a secret was asked: the length of the
    /// encrypted salts, which the answer must have too.
    pub fn read(answer: &'a [u8], credential: &[u8], salts: Option<usize>) -> Result<Self, Error> {
        let (mut raw, mut signature) = (None, None);
        fields(&mut body(answer)?, |key, reader| {
            match key {
                1 => {
                    // A key may leave this out when it was asked for one credential.
                    let (mut id, mut kind) = (false, false);
                    for _ in 0..reader.map()? {
                        match reader.item()? {
                            Item::Text("id") => id = reader.bytes()? == credential,
                            Item::Text("type") => kind = reader.text()? == "public-key",
                            _ => reader.skip()?,
                        }
                    }
                    if !id || !kind {
                        return Err(Error::Value);
                    }
                }
                2 => raw = Some(reader.bytes()?),
                3 => signature = Some(reader.bytes()?),
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        let (data, secret) = Data::signed(raw.ok_or(Error::Missing)?)?;
        let signature = signature.ok_or(Error::Missing)?;
        if signature.is_empty() || signature.len() > MAX_SIGNATURE {
            return Err(Error::Value);
        }
        if secret.map(<[u8]>::len) != salts {
            return Err(if secret.is_none() {
                Error::Missing
            } else {
                Error::Value
            });
        }
        Ok(Self {
            data,
            signature,
            secret,
        })
    }
}

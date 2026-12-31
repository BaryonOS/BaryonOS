//! What sign-in may ask of a key, and the fields of the answer.
//!
//! One layout for each kind: fixed fields, and fields of a varying length after one byte with that length.
//! The PIN and the secret of the key are encrypted for the other end in every field.

use ctap_core::message::{
    self, Asserted, Assertion, Made, Permission, PinProof, PinProtocol, PinRetries, Point, Salts,
    MAX_CREDENTIAL_ID, MAX_SIGNATURE,
};

/// The only name that this process uses at a key. No website can have it.
pub const NAME: &str = "baryon-os:sign-in";
/// The longest question or answer.
pub const MAX: usize = 512;
/// The part of an answer that the key signed.
pub const MAX_DATA: usize = 160;
const MAX_SECRET: usize = 80;
const _: () = assert!(3 + MAX_DATA + MAX_SIGNATURE + MAX_SECRET < MAX);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ask<'a> {
    Retries,
    Agree {
        protocol: PinProtocol,
    },
    /// A wrong PIN costs the owner an attempt.
    Token {
        protocol: PinProtocol,
        permission: Permission,
        point: Point,
        pin_hash: &'a [u8],
    },
    /// Needs a touch.
    Make {
        protocol: PinProtocol,
        hash: &'a [u8; 32],
        user: &'a [u8; 32],
        mac: &'a [u8],
    },
    Recognise {
        hash: &'a [u8; 32],
        credential: &'a [u8],
    },
    /// Needs a touch. An empty `proof` asks what the key gives without the PIN.
    Secret {
        protocol: PinProtocol,
        hash: &'a [u8; 32],
        credential: &'a [u8],
        point: Point,
        salts: &'a [u8],
        mac: &'a [u8],
        proof: &'a [u8],
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer<'a> {
    Retries(PinRetries),
    Agree(Point),
    Token(&'a [u8]),
    Made {
        name_hash: &'a [u8; 32],
        touched: bool,
        verified: bool,
        copyable: bool,
        hmac_secret: bool,
        /// Zero when the key does not say it.
        protect: u8,
        public_key: Point,
        credential: &'a [u8],
    },
    /// For `Recognise` and `Secret`. Sign-in checks the signature and what `data` says.
    Asserted {
        data: &'a [u8],
        signature: &'a [u8],
        secret: &'a [u8],
    },
}

/// Writes fields one after another. After the first that does not fit it gives nothing.
struct Put<'a> {
    out: &'a mut [u8; MAX],
    length: Option<usize>,
}

impl Put<'_> {
    fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.length = self.length.and_then(|start| {
            let end = start + bytes.len();
            self.out.get_mut(start..end)?.copy_from_slice(bytes);
            Some(end)
        });
        self
    }

    fn field(&mut self, bytes: &[u8]) -> &mut Self {
        match u8::try_from(bytes.len()) {
            Ok(length) => self.raw(&[length]).raw(bytes),
            Err(_) => {
                self.length = None;
                self
            }
        }
    }

    fn point(&mut self, point: &Point) -> &mut Self {
        self.raw(&point.x).raw(&point.y)
    }
}

struct Take<'a>(&'a [u8]);

impl<'a> Take<'a> {
    fn raw<const N: usize>(&mut self) -> Option<&'a [u8; N]> {
        let (head, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.raw::<1>().map(|byte| byte[0])
    }

    fn bool(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn field(&mut self, most: usize) -> Option<&'a [u8]> {
        let length = usize::from(self.byte()?);
        if length > most {
            return None;
        }
        let (head, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(head)
    }

    fn point(&mut self) -> Option<Point> {
        Some(Point {
            x: *self.raw()?,
            y: *self.raw()?,
        })
    }

    fn protocol(&mut self) -> Option<PinProtocol> {
        match self.byte()? {
            1 => Some(PinProtocol::One),
            2 => Some(PinProtocol::Two),
            _ => None,
        }
    }
}

impl<'a> Ask<'a> {
    pub fn write(&self, out: &mut [u8; MAX]) -> Option<usize> {
        let mut put = Put {
            out,
            length: Some(0),
        };
        match self {
            Self::Retries => put.raw(&[1]),
            Self::Agree { protocol } => put.raw(&[2, *protocol as u8]),
            Self::Token {
                protocol,
                permission,
                point,
                pin_hash,
            } => put
                .raw(&[3, *protocol as u8, *permission as u8])
                .point(point)
                .field(pin_hash),
            Self::Make {
                protocol,
                hash,
                user,
                mac,
            } => put
                .raw(&[4, *protocol as u8])
                .raw(*hash)
                .raw(*user)
                .field(mac),
            Self::Recognise { hash, credential } => put.raw(&[5]).raw(*hash).field(credential),
            Self::Secret {
                protocol,
                hash,
                credential,
                point,
                salts,
                mac,
                proof,
            } => put
                .raw(&[6, *protocol as u8])
                .raw(*hash)
                .field(credential)
                .point(point)
                .field(salts)
                .field(mac)
                .field(proof),
        };
        put.length
    }

    /// Checks the layout. [`Ask::command`] checks the lengths that depend on the protocol.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut take = Take(bytes);
        let ask = match take.byte()? {
            1 => Self::Retries,
            2 => Self::Agree {
                protocol: take.protocol()?,
            },
            3 => Self::Token {
                protocol: take.protocol()?,
                permission: match take.byte()? {
                    1 => Permission::MakeCredential,
                    2 => Permission::GetAssertion,
                    _ => return None,
                },
                point: take.point()?,
                pin_hash: take.field(32)?,
            },
            4 => Self::Make {
                protocol: take.protocol()?,
                hash: take.raw()?,
                user: take.raw()?,
                mac: take.field(32)?,
            },
            5 => Self::Recognise {
                hash: take.raw()?,
                credential: take.field(MAX_CREDENTIAL_ID)?,
            },
            6 => Self::Secret {
                protocol: take.protocol()?,
                hash: take.raw()?,
                credential: take.field(MAX_CREDENTIAL_ID)?,
                point: take.point()?,
                salts: take.field(MAX_SECRET)?,
                mac: take.field(32)?,
                proof: take.field(32)?,
            },
            _ => return None,
        };
        take.0.is_empty().then_some(ask)
    }

    /// The command for a key that said `info` about itself.
    pub fn command(&self, info: &message::Info) -> Result<message::Request, message::Error> {
        match *self {
            Self::Retries => message::get_pin_retries(),
            Self::Agree { protocol } => message::get_key_agreement(protocol),
            Self::Token {
                protocol,
                permission,
                point,
                pin_hash,
            } => {
                let scope = info.pin_uv_auth_token.then_some((permission, NAME));
                message::get_pin_token(protocol, &point, pin_hash, scope)
            }
            Self::Make {
                protocol,
                hash,
                user,
                mac,
            } => {
                let proof = PinProof { protocol, mac };
                message::make_credential(NAME, hash, user, info.cred_protect, proof)
            }
            Self::Recognise { hash, credential } => {
                message::get_assertion(NAME, hash, credential, Assertion::Recognise)
            }
            Self::Secret {
                protocol,
                hash,
                credential,
                ref point,
                salts,
                mac,
                proof,
            } => {
                let salts = Salts {
                    protocol,
                    platform: point,
                    encrypted: salts,
                    mac,
                };
                let proof = (!proof.is_empty()).then_some(PinProof {
                    protocol,
                    mac: proof,
                });
                message::get_assertion(NAME, hash, credential, Assertion::Secret { salts, proof })
            }
        }
    }

    /// Reads what the key answered to this question.
    pub fn answer<'b>(&self, bytes: &'b [u8]) -> Result<Answer<'b>, message::Error> {
        let asserted = |credential, salts| {
            let asserted = Asserted::read(bytes, credential, salts)?;
            if asserted.data.raw.len() > MAX_DATA {
                return Err(message::Error::Value);
            }
            Ok(Answer::Asserted {
                data: asserted.data.raw,
                signature: asserted.signature,
                secret: asserted.secret.unwrap_or(&[]),
            })
        };
        Ok(match *self {
            Self::Retries => Answer::Retries(PinRetries::read(bytes)?),
            Self::Agree { .. } => Answer::Agree(message::read_key_agreement(bytes)?),
            Self::Token { protocol, .. } => {
                Answer::Token(message::read_pin_token(bytes, protocol)?)
            }
            Self::Make { .. } => {
                let made = Made::read(bytes)?;
                Answer::Made {
                    name_hash: made.data.name_hash,
                    touched: made.data.touched,
                    verified: made.data.verified,
                    copyable: made.data.copyable,
                    hmac_secret: made.hmac_secret,
                    protect: made.protect.unwrap_or(0),
                    public_key: made.public_key,
                    credential: made.credential,
                }
            }
            Self::Recognise { credential, .. } => asserted(credential, None)?,
            Self::Secret {
                credential, salts, ..
            } => asserted(credential, Some(salts.len()))?,
        })
    }
}

impl<'a> Answer<'a> {
    pub fn write(&self, out: &mut [u8; MAX]) -> Option<usize> {
        let mut put = Put {
            out,
            length: Some(0),
        };
        match self {
            Self::Retries(retries) => put.raw(&[1, retries.left, retries.reinsert.into()]),
            Self::Agree(point) => put.raw(&[2]).point(point),
            Self::Token(token) => put.raw(&[3]).field(token),
            Self::Made {
                name_hash,
                touched,
                verified,
                copyable,
                hmac_secret,
                protect,
                public_key,
                credential,
            } => put
                .raw(&[
                    4,
                    (*touched).into(),
                    (*verified).into(),
                    (*copyable).into(),
                    (*hmac_secret).into(),
                    *protect,
                ])
                .raw(*name_hash)
                .point(public_key)
                .field(credential),
            Self::Asserted {
                data,
                signature,
                secret,
            } => put.raw(&[5]).field(data).field(signature).field(secret),
        };
        put.length
    }

    /// For sign-in, which does not trust this process either.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut take = Take(bytes);
        let answer = match take.byte()? {
            1 => Self::Retries(PinRetries {
                left: take.byte().filter(|left| *left <= 8)?,
                reinsert: take.bool()?,
            }),
            2 => Self::Agree(take.point()?),
            3 => Self::Token(take.field(48)?),
            4 => Self::Made {
                touched: take.bool()?,
                verified: take.bool()?,
                copyable: take.bool()?,
                hmac_secret: take.bool()?,
                protect: take.byte().filter(|level| *level <= 3)?,
                name_hash: take.raw()?,
                public_key: take.point()?,
                credential: take.field(MAX_CREDENTIAL_ID)?,
            },
            5 => Self::Asserted {
                data: take.field(MAX_DATA)?,
                signature: take.field(MAX_SIGNATURE)?,
                secret: take.field(MAX_SECRET)?,
            },
            _ => return None,
        };
        take.0.is_empty().then_some(answer)
    }
}

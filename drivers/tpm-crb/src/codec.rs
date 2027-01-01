//! TPM2 command codecs, separate from CRB register I/O. Passwords are explicit
//! caller borrows; the encoder has no default credentials or crypto primitive.
/// Largest command this codec encodes. O2 sealing (B #564 c7581921528) needs
/// `Create` and `Load` with a full sealed-object public and private area,
/// which do not fit in the earlier 128 B; the QEMU CRB buffer is 3968 B.
use zeroize::Zeroizing;

pub const MAX_COMMAND: usize = 512;
/// Largest response accepted: `CreatePrimary`/`Create` return a public area,
/// creation data, creation hash and ticket.
pub const MAX_RESPONSE: usize = 1024;
pub const MAX_PROPERTIES: usize = 16;
pub const NO_SESSIONS: u16 = 0x8001;
pub const SESSIONS: u16 = 0x8002;
pub const COUNTER_ATTRIBUTES: u32 = 0x0004_0014;
/// Largest NV payload any REL-05 index carries (section 6.1: 64-byte records).
pub const MAX_NV_DATA: usize = 64;
/// The most that one `NV_Write` takes, and the size of the largest ordinary index: the proof of
/// a recovery, which has to be written in one command.
pub const MAX_NV_WRITE: usize = 160;
/// SHA-256 digest size; the only hash this codec speaks, except that
/// `PcrReadBank` reads (never extends) the SHA-1, SHA-384 and SHA-512 banks.
pub const DIGEST: usize = 32;
/// Largest bank digest `PcrReadBank` returns (SHA-512).
pub const MAX_DIGEST: usize = 64;
/// Highest PCR index addressable by the 3-byte selection (PC client: 24 PCRs).
pub const MAX_PCR: u8 = 23;
pub const ALG_SHA1: u16 = 0x0004;
pub const ALG_SHA256: u16 = 0x000b;
pub const ALG_SHA384: u16 = 0x000c;
pub const ALG_SHA512: u16 = 0x000d;
const ALG_NULL: u16 = 0x0010;
const RH_NULL: u32 = 0x4000_0007;
const RH_OWNER: u32 = 0x4000_0001;
const RH_LOCKOUT: u32 = 0x4000_000a;
const RH_ENDORSEMENT: u32 = 0x4000_000b;
const SE_HMAC: u8 = 0x00;
const SE_POLICY: u8 = 0x01;
const ALG_XOR: u16 = 0x000a;
const SE_TRIAL: u8 = 0x03;
const ALG_KEYEDHASH: u16 = 0x0008;
const ST_CREATION: u16 = 0x8021;
/// Largest secret `Create` seals and `Unseal` returns (O2: one 32 B key).
pub const MAX_SEALED: usize = 64;
/// Most random bytes one `GetRandom` asks for: every TPM 2.0 with SHA-256 can
/// give a whole digest in one answer.
pub const MAX_RANDOM: usize = DIGEST;
/// Largest `TPM2B_PRIVATE` body `Create` may return and `Load` accepts.
pub const MAX_PRIVATE: usize = 256;
/// `TPMT_PUBLIC` of an O2 sealed object: keyedHash, SHA-256, NULL scheme,
/// 32 B authPolicy and 32 B unique.
pub const SEALED_PUBLIC: usize = 78;
/// O2 sealed object (B #564 c7581921528): fixedTPM | fixedParent |
/// adminWithPolicy; userWithAuth and noDA clear, so Unseal needs the policy
/// and a wrong authValue counts against dictionary-attack protection.
pub const SEALED_ATTRIBUTES: u32 = 0x0000_0092;
/// The same with `noDA`: no secret of a person opens the share of the security keys, so
/// there is nothing to guess, and wrong passwords do not lock it.
pub const SHARE_ATTRIBUTES: u32 = SEALED_ATTRIBUTES | 1 << 10;
/// TCG ECC P-256 storage primary (SRK) template head: ECC, SHA-256,
/// fixedTPM | fixedParent | sensitiveDataOrigin | userWithAuth | noDA |
/// restricted | decrypt, empty authPolicy, AES-128-CFB, NULL scheme,
/// NIST P-256, NULL KDF. The unique field follows as two 32 B zero
/// coordinates.
const SRK_HEAD: [u8; 22] = [
    0x00, 0x23, 0x00, 0x0b, 0x00, 0x03, 0x04, 0x72, 0x00, 0x00, 0x00, 0x06, 0x00, 0x80, 0x00, 0x43,
    0x00, 0x10, 0x00, 0x03, 0x00, 0x10,
];
const SRK_PUBLIC: usize = 90;
/// TCG EK Credential Profile 2.5, B.4.6, template H-3 (ECC NIST P-384):
/// SHA-384, fixedTPM | fixedParent | sensitiveDataOrigin | userWithAuth |
/// adminWithPolicy | restricted | decrypt, authPolicy PolicyB (B.6.5),
/// AES-256-CFB, NULL scheme and KDF. The unique field follows as two empty
/// coordinates.
const EK_HEAD: [u8; 70] = [
    0x00, 0x23, 0x00, 0x0c, 0x00, 0x03, 0x00, 0xf2, 0x00, 0x30, 0xb2, 0x6e, 0x7d, 0x28, 0xd1, 0x1a,
    0x50, 0xbc, 0x53, 0xd8, 0x82, 0xbc, 0xf5, 0xfd, 0x3a, 0x1a, 0x07, 0x41, 0x48, 0xbb, 0x35, 0xd3,
    0xb4, 0xe4, 0xcb, 0x1c, 0x0a, 0xd9, 0xbd, 0xe4, 0x19, 0xca, 0xcb, 0x47, 0xba, 0x09, 0x69, 0x96,
    0x46, 0x15, 0x0f, 0x9f, 0xc0, 0x00, 0xf3, 0xf8, 0x0e, 0x12, 0x00, 0x06, 0x01, 0x00, 0x00, 0x43,
    0x00, 0x10, 0x00, 0x04, 0x00, 0x10,
];
/// TCG EK Credential Profile 2.5, B.3.3, template L-1 (RSA 2048), for a TPM without P-384:
/// SHA-256, fixedTPM | fixedParent | sensitiveDataOrigin | adminWithPolicy | restricted |
/// decrypt, authPolicy PolicyA (B.6.2), AES-128-CFB, NULL scheme, 2048 bits, the default
/// exponent. The unique field follows: 256 zeros in the template.
const EK_RSA_HEAD: [u8; 58] = [
    0x00, 0x01, 0x00, 0x0b, 0x00, 0x03, 0x00, 0xb2, 0x00, 0x20, 0x83, 0x71, 0x97, 0x67, 0x44, 0x84,
    0xb3, 0xf8, 0x1a, 0x90, 0xcc, 0x8d, 0x46, 0xa5, 0xd7, 0x24, 0xfd, 0x52, 0xd7, 0x6e, 0x06, 0x52,
    0x0b, 0x64, 0xf2, 0xa1, 0xda, 0x1b, 0x33, 0x14, 0x69, 0xaa, 0x00, 0x06, 0x00, 0x80, 0x00, 0x43,
    0x00, 0x10, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
];
/// For a TPM with P-384 and without SHA-384: template L-2 of the same profile (B.3.4, SHA-256,
/// PolicyA, AES-128-CFB) with P-384 as its curve. The session encrypts by itself, so nothing
/// is encrypted with the AES of this key. The unique field follows as two empty coordinates.
const EK_SHA256_HEAD: [u8; 54] = [
    0x00, 0x23, 0x00, 0x0b, 0x00, 0x03, 0x00, 0xb2, 0x00, 0x20, 0x83, 0x71, 0x97, 0x67, 0x44, 0x84,
    0xb3, 0xf8, 0x1a, 0x90, 0xcc, 0x8d, 0x46, 0xa5, 0xd7, 0x24, 0xfd, 0x52, 0xd7, 0x6e, 0x06, 0x52,
    0x0b, 0x64, 0xf2, 0xa1, 0xda, 0x1b, 0x33, 0x14, 0x69, 0xaa, 0x00, 0x06, 0x00, 0x80, 0x00, 0x43,
    0x00, 0x10, 0x00, 0x04, 0x00, 0x10,
];
/// A coordinate of the P-384 endorsement key, and the length of its SHA-384.
pub const EK_COORDINATE: usize = 48;
/// What follows a SHA-256 in the stored Name of a P-384 key. After that of an RSA key it is 0.
pub const EK_CURVE: u8 = 1;
/// The modulus of the RSA endorsement key.
pub const EK_MODULUS: usize = 256;
/// `TPMT_PUBLIC` of the P-384 endorsement key.
pub const EK_PUBLIC: usize = EK_HEAD.len() + 2 * (2 + EK_COORDINATE);
/// `TPMT_PUBLIC` of the RSA endorsement key.
pub const EK_RSA_PUBLIC: usize = EK_RSA_HEAD.len() + EK_MODULUS;
/// `TPMS_ECC_POINT` of an ephemeral P-384 key, what a session with that key starts from.
pub const EK_POINT: usize = 2 * (2 + EK_COORDINATE);
/// The kind of an endorsement key. A computer has one, fixed at its registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EkKind {
    P384,
    /// Only for a TPM with P-384 and without SHA-384.
    P384Sha256,
    /// Only for a TPM without P-384.
    Rsa2048,
}
/// Public area of an endorsement key of one of the templates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EkPublic {
    kind: EkKind,
    bytes: [u8; EK_RSA_PUBLIC],
}
impl EkKind {
    /// The template up to its unique field.
    const fn head(self) -> &'static [u8] {
        match self {
            Self::P384 => &EK_HEAD,
            Self::P384Sha256 => &EK_SHA256_HEAD,
            Self::Rsa2048 => &EK_RSA_HEAD,
        }
    }
    /// The unique field of the template: empty coordinates, or a modulus of zeros.
    const fn blank(self) -> usize {
        match self {
            Self::P384 | Self::P384Sha256 => 4,
            Self::Rsa2048 => EK_MODULUS,
        }
    }
}
impl EkPublic {
    /// Refuses every area that is not exactly one of the templates with a key in it.
    pub fn new(area: &[u8]) -> Result<Self, Error> {
        let kind = [EkKind::P384, EkKind::P384Sha256, EkKind::Rsa2048]
            .into_iter()
            .find(|kind| {
                area.strip_prefix(kind.head())
                    .is_some_and(|key| match kind {
                        EkKind::Rsa2048 => key.len() == EK_MODULUS,
                        _ => {
                            key.len() == EK_POINT
                                && u16at(key, 0) == EK_COORDINATE as u16
                                && u16at(key, EK_POINT / 2) == EK_COORDINATE as u16
                        }
                    })
            })
            .ok_or(Error::Protocol)?;
        let mut bytes = [0; EK_RSA_PUBLIC];
        bytes[..area.len()].copy_from_slice(area);
        Ok(Self { kind, bytes })
    }
    pub const fn kind(&self) -> EkKind {
        self.kind
    }
    pub fn area(&self) -> &[u8] {
        let key = match self.kind {
            EkKind::Rsa2048 => EK_MODULUS,
            _ => EK_POINT,
        };
        &self.bytes[..self.kind.head().len() + key]
    }
    /// The coordinates of a P-384 key.
    pub fn point(&self) -> Option<(&[u8], &[u8])> {
        let (_, point) = self.area().split_last_chunk::<EK_POINT>()?;
        let (x, y) = point.split_at(EK_POINT / 2);
        (self.kind != EkKind::Rsa2048).then_some((&x[2..], &y[2..]))
    }
    /// The modulus of the RSA key, big endian.
    pub fn modulus(&self) -> Option<&[u8; EK_MODULUS]> {
        (self.kind == EkKind::Rsa2048)
            .then(|| self.bytes.last_chunk())
            .flatten()
    }
}
/// Where a TPM keeps the RSA endorsement key, which takes it too long to make at every start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EkPlace {
    /// Where other systems keep this very key.
    Common,
    /// For when that place holds something else.
    Own,
}
impl EkPlace {
    pub const ALL: [Self; 2] = [Self::Common, Self::Own];
    pub const fn raw(self) -> u32 {
        match self {
            Self::Common => 0x8101_0001,
            Self::Own => 0x8101_b320,
        }
    }
}
/// An endorsement key that a session can start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EkHandle {
    Loaded(ObjectHandle),
    Stored(EkPlace),
}
impl EkHandle {
    const fn raw(self) -> u32 {
        match self {
            Self::Loaded(handle) => handle.0,
            Self::Stored(place) => place.raw(),
        }
    }
}
/// Session attributes of an audited read: continueSession | audit.
pub const AUDIT_SESSION: u8 = 0x81;
/// `auditExclusive`, which only the TPM sets, in a response.
pub const AUDIT_EXCLUSIVE: u8 = 0x02;
/// The first parameter of the command, or of the answer, is encrypted.
pub const DECRYPT: u8 = 0x20;
pub const ENCRYPT: u8 = 0x40;
pub const CONTINUE: u8 = 0x01;
/// O2 epoch counter (#1060 @afcee9a3: K C5 with B's NO_DA amendment, K GO
/// #1080 c7584774170): TPM_NT_COUNTER | POLICYWRITE | AUTHREAD | NO_DA. The
/// index authValue stays empty and writes stay policy-only (K's condition).
pub const EPOCH_ATTRIBUTES: u32 = if cfg!(feature = "measure-index") {
    // An ordinary index: a counter leaves a trace in the TPM after its removal.
    0x0204_0008
} else {
    0x0204_0018
};
/// O2 PAK template head: keyedHash, SHA-256, fixedTPM | fixedParent |
/// sensitiveDataOrigin | userWithAuth | noDA | sign (restricted and decrypt
/// clear), empty authPolicy, HMAC-SHA-256. The TPM makes the key and never
/// gives it out. The unique digest follows: empty in `Create`, 32 B in the
/// returned area.
const PAK_HEAD: [u8; 14] = [
    0x00, 0x08, 0x00, 0x0b, 0x00, 0x04, 0x04, 0x72, 0x00, 0x00, 0x00, 0x05, 0x00, 0x0b,
];
/// `TPMT_PUBLIC` of the PAK as `Create` returns it and `LoadPak` takes it.
pub const PAK_PUBLIC: usize = 48;
/// O2 epoch authority object template head (B, #1060 @797ac0c4): keyedHash,
/// SHA-256, fixedTPM | fixedParent | userWithAuth | noDA (sign, decrypt and
/// sensitiveDataOrigin clear), empty authPolicy, NULL scheme. The unique
/// digest follows: empty in `Create`, 32 B in the returned area.
const EAO_HEAD: [u8; 12] = [
    0x00, 0x08, 0x00, 0x0b, 0x00, 0x00, 0x04, 0x52, 0x00, 0x00, 0x00, 0x10,
];
/// `TPMT_PUBLIC` of the EAO as `Create` returns it and `LoadEao` takes it.
pub const EAO_PUBLIC: usize = 46;
/// Fixed non-secret EAO data (B, #1060 @b9b7b9f4): a keyedHash data object
/// needs non-empty data with sensitiveDataOrigin clear (swtpm 0.10.1 refuses
/// empty data with TPM_RC_ATTRIBUTES); only the authValue matters.
pub(crate) const EAO_DATA: [u8; 1] = [0x00];
const ALG_HMAC: u16 = 0x0005;
const ST_VERIFIED: u16 = 0x8022;
const ST_HASHCHECK: u16 = 0x8024;
const EO_UNSIGNED_LE: u16 = 0x0009;
const NT_ORDINARY: u32 = 0;
const NT_COUNTER: u32 = 1;
const NT_EXTEND: u32 = 4;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Input,
    Length,
    Protocol,
    Tpm(u32),
    /// The caller refused the HMAC of an audited response.
    Unauthenticated,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvIndex(u32);
impl NvIndex {
    pub fn new(value: u32) -> Result<Self, Error> {
        if (0x0100_0000..0x0200_0000).contains(&value) {
            Ok(Self(value))
        } else {
            Err(Error::Input)
        }
    }
    pub const fn raw(self) -> u32 {
        self.0
    }
}
/// No Debug/Default: the bytes must not be logged or silently chosen. The
/// caller retains responsibility for entropy, protection and wiping its RAM.
#[derive(Clone, Copy)]
pub struct Password<'a>(&'a [u8]);
impl<'a> Password<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() <= 32 {
            Ok(Self(bytes))
        } else {
            Err(Error::Input)
        }
    }
}
/// Handle of a policy session returned by `StartAuthSession` (Part 2:
/// HR_POLICY_SESSION) plus its nonce size, which the TPM fixes at the caller's
/// initial nonce size (Part 1, 16.6.3.2) and echoes in every response trailer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicySession(u32, u8);
impl PolicySession {
    pub fn new(value: u32, nonce_len: u8) -> Result<Self, Error> {
        if value >> 24 == 0x03 && (16..=DIGEST as u8).contains(&nonce_len) {
            Ok(Self(value, nonce_len))
        } else {
            Err(Error::Input)
        }
    }
    pub const fn raw(self) -> u32 {
        self.0
    }
    pub const fn nonce_len(self) -> u8 {
        self.1
    }
}
/// Transient object handle (Part 2: TPM_HT_TRANSIENT) returned by
/// `CreatePrimary` or `Load`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectHandle(u32);
impl ObjectHandle {
    pub fn new(value: u32) -> Result<Self, Error> {
        if value >> 24 == 0x80 {
            Ok(Self(value))
        } else {
            Err(Error::Input)
        }
    }
    pub const fn raw(self) -> u32 {
        self.0
    }
}
/// HMAC session handle (Part 2: HR_HMAC_SESSION) returned by
/// `StartSaltedSession`; its nonces are always 32 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HmacSession(u32);
impl HmacSession {
    pub fn new(value: u32) -> Result<Self, Error> {
        if value >> 24 == 0x02 {
            Ok(Self(value))
        } else {
            Err(Error::Input)
        }
    }
    pub const fn raw(self) -> u32 {
        self.0
    }
}
/// SHA-256 object name: nameAlg `0x000b` followed by the 32 B digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name([u8; 34]);
impl Name {
    pub fn new(bytes: [u8; 34]) -> Result<Self, Error> {
        if u16at(&bytes, 0) == ALG_SHA256 {
            Ok(Self(bytes))
        } else {
            Err(Error::Input)
        }
    }
    pub const fn bytes(&self) -> &[u8; 34] {
        &self.0
    }
}
/// `TPMT_TK_VERIFIED` from `VerifySignature`, passed unchanged to
/// `PolicyAuthorize`. Only the decoder creates one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VerifiedTicket {
    hierarchy: u32,
    digest: [u8; MAX_DIGEST],
    len: u8,
}
impl VerifiedTicket {
    pub const fn hierarchy(&self) -> u32 {
        self.hierarchy
    }
}
impl core::fmt::Debug for VerifiedTicket {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VerifiedTicket")
            .field("hierarchy", &self.hierarchy)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}
/// Class of a TPM response code from [`Error::Tpm`] that an O2 caller must
/// tell apart; everything else is `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// TPM_RC_AUTH_FAIL: wrong authValue on a DA-protected object.
    AuthFail,
    /// TPM_RC_LOCKOUT: dictionary-attack lockout is active.
    Lockout,
    /// TPM_RC_INTEGRITY: a private area failed its integrity check on Load.
    Integrity,
    /// TPM_RC_POLICY_FAIL: the policy session does not match authPolicy.
    PolicyFail,
    Other,
}
pub const fn refusal(rc: u32) -> Refusal {
    if rc == 0x921 {
        return Refusal::Lockout;
    }
    // Format-one codes (bit 7) carry the error number in bits 0..=5; the
    // handle, session or parameter number in the upper bits is ignored.
    if rc & 0x80 == 0 {
        return Refusal::Other;
    }
    match rc & 0x3f {
        0x0e => Refusal::AuthFail,
        0x1f => Refusal::Integrity,
        0x1d => Refusal::PolicyFail, // TPM_RC_POLICY_FAIL = RC_FMT1 + 0x01D
        _ => Refusal::Other,
    }
}
/// Authorization for one command. A policy session is sent with an empty
/// nonce, empty HMAC and `continueSession` clear, so the TPM flushes it after
/// this single use; REL-05 policies contain no PolicyAuthValue/PolicyPassword.
#[derive(Clone, Copy)]
pub enum Auth<'a> {
    Password(Password<'a>),
    Policy(PolicySession),
}
impl Auth<'_> {
    const fn len(&self) -> usize {
        match self {
            Self::Password(p) => 13 + p.0.len(),
            Self::Policy(_) => 13,
        }
    }
    const fn tail(&self) -> Tail {
        match self {
            Self::Password(_) => Tail::Password,
            Self::Policy(s) => Tail::Policy(s.1),
        }
    }
}
/// `TPMS_NV_PUBLIC` input for `NV_DefineSpace` (nameAlg SHA-256, empty index
/// authValue). Type comes from the TPM_NT field of `attributes`: ordinary
/// (1..=64 bytes), counter (exactly 8) or extend (exactly the SHA-256 digest);
/// anything else is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvDefinition<'a> {
    pub index: NvIndex,
    pub attributes: u32,
    pub auth_policy: Option<&'a [u8; DIGEST]>,
    pub size: u16,
}
/// Hierarchies whose authValue `HierarchyChangeAuth` may set. Endorsement and
/// platform are deliberately absent (REL-05 M1-HAUTH: owner and lockout only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hierarchy {
    Owner,
    Lockout,
}
/// `TPM_SU` of `Startup` and `Shutdown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Startup {
    Clear = 0,
    State = 1,
}
pub enum Request<'a> {
    Startup(Startup),
    /// Makes the stop that may follow an orderly one (Part 3, 9.4). Any later
    /// command may undo that, so it is the last one before the power goes.
    /// `State` is for a suspend, after which the firmware sends
    /// `Startup(State)`.
    Shutdown(Startup),
    SelfTest {
        full: bool,
    },
    Properties {
        first: u32,
        count: u8,
    },
    /// `count` is 1..=[`MAX_RANDOM`]. The TPM may answer with fewer bytes.
    GetRandom {
        count: u8,
    },
    NvReadPublic {
        index: NvIndex,
    },
    NvDefineCounter {
        index: NvIndex,
        owner_auth: Password<'a>,
        index_auth: Password<'a>,
    },
    NvReadCounter {
        index: NvIndex,
        auth: Password<'a>,
    },
    /// `NV_Increment` with `authHandle` = the index: AUTHWRITE password, or a
    /// policy session for POLICYWRITE counters such as REL-05 `GEN`.
    NvIncrement {
        index: NvIndex,
        auth: Auth<'a>,
    },
    /// Policy session, unsalted (`tpmKey` = NULL) and unbound (`bind` = NULL),
    /// no parameter encryption, SHA-256. `nonce_caller` is 16..=32 caller bytes;
    /// their entropy is the caller's responsibility.
    StartPolicySession {
        nonce_caller: &'a [u8],
    },
    /// `PolicyPCR` with an empty `pcrDigest`: the TPM uses the current value of
    /// the one selected SHA-256 PCR.
    PolicyPcr {
        session: PolicySession,
        pcr: u8,
    },
    PolicyCommandCode {
        session: PolicySession,
        code: u32,
    },
    /// `PolicySecret` with `authHandle` = `TPM_RH_OWNER` (password session):
    /// proves knowledge of ownerAuth without changing it. Empty nonceTPM,
    /// cpHashA and policyRef and expiration 0, so the TPM returns an empty
    /// timeout and a NULL ticket. The password is written into the command
    /// buffer in clear; the caller wipes that buffer and flushes the session.
    PolicySecret {
        session: PolicySession,
        owner_auth: Password<'a>,
    },
    /// Owner-authorized `NV_DefineSpace` with an explicit public area.
    NvDefineSpace {
        owner_auth: Password<'a>,
        public: NvDefinition<'a>,
    },
    /// `NV_Write` with `authHandle` = the index (policy or AUTHWRITE password).
    NvWrite {
        index: NvIndex,
        auth: Auth<'a>,
        data: &'a [u8],
        offset: u16,
    },
    /// Owner-authorized `NV_Write` (`authHandle` = `TPM_RH_OWNER`) at offset 0
    /// for OWNERWRITE indices such as `HAUTH` (WRITEALL: one full write). The
    /// password and `data` are written into the command buffer in clear; the
    /// caller wipes that buffer after submission.
    NvWriteOwner {
        index: NvIndex,
        owner_auth: Password<'a>,
        data: &'a [u8],
    },
    /// `NV_Read` of 1..=64 bytes with `authHandle` = the index (AUTHREAD
    /// password). Policy reads exist only as [`Request::NvReadSecret`].
    NvRead {
        index: NvIndex,
        auth: Password<'a>,
        size: u16,
        offset: u16,
    },
    /// Policy-session `NV_Read` of a 64-byte POLICYREAD secret (REL-05
    /// `HAUTH`) at offset 0. Its response decodes only through
    /// [`Command::decode_secret`]; [`Command::decode`] and the CRB transport
    /// refuse it, so the secret never reaches a `Copy`/`Debug` [`Response`].
    NvReadSecret {
        index: NvIndex,
        session: PolicySession,
    },
    PcrRead {
        pcr: u8,
    },
    /// `PCR_Read` of one PCR in one bank: `ALG_SHA1`, `ALG_SHA256`,
    /// `ALG_SHA384` or `ALG_SHA512`; an unallocated bank is refused.
    PcrReadBank {
        pcr: u8,
        alg: u16,
    },
    /// `PCR_Extend` with exactly one SHA-256 digest.
    PcrExtend {
        pcr: u8,
        auth: Password<'a>,
        digest: &'a [u8; DIGEST],
    },
    /// `NV_Extend` of one SHA-256 digest with `authHandle` = the index
    /// (AUTHWRITE password): the anchor chain step `H(old ‖ data)`.
    NvExtend {
        index: NvIndex,
        auth: Password<'a>,
        data: &'a [u8; DIGEST],
    },
    /// Owner-authorized `NV_UndefineSpace` (authorised anchor recovery).
    NvUndefineSpace {
        index: NvIndex,
        owner_auth: Password<'a>,
    },
    /// `HierarchyChangeAuth`: `auth` is the hierarchy's current authValue,
    /// `new_auth` its replacement. Both are written into the command buffer in
    /// clear; the caller wipes that buffer after submission.
    HierarchyChangeAuth {
        hierarchy: Hierarchy,
        auth: Password<'a>,
        new_auth: Password<'a>,
    },
    /// `DictionaryAttackParameters` on `TPM_RH_LOCKOUT`: `lockout_auth` is the
    /// lockout authValue (in clear in the buffer, as above); times in seconds.
    DictionaryAttackParameters {
        lockout_auth: Password<'a>,
        max_tries: u32,
        recovery_time: u32,
        lockout_recovery: u32,
    },
    /// `NV_ReadPublic` decoded into type, attributes, size and `authPolicy`.
    NvReadPublicArea {
        index: NvIndex,
    },
    /// `FlushContext` of a policy session that a failed command left loaded
    /// (`continueSession` clear flushes it only on success).
    FlushContext {
        session: PolicySession,
    },
    /// `StartAuthSession` of a trial session (TPM_SE_TRIAL), otherwise as
    /// [`Request::StartPolicySession`]: it only accumulates a policyDigest for
    /// `PolicyGetDigest` and authorizes nothing.
    StartTrialSession {
        nonce_caller: &'a [u8],
    },
    /// `PolicyPCR` over a SHA-256 PCR set (bit n = PCR n, n <= `MAX_PCR`).
    /// `digest` None: the TPM uses the current values; Some: the expected
    /// `H(PCR values)`, for a trial session computing an O2 branch digest.
    PolicyPcrSet {
        session: PolicySession,
        pcrs: u32,
        digest: Option<&'a [u8; DIGEST]>,
    },
    PolicyAuthValue {
        session: PolicySession,
    },
    /// `PolicyPassword` extends the same policyDigest as `PolicyAuthValue`
    /// (Part 3, 23.18), but [`Request::Unseal`] then carries the authValue in
    /// clear in the authorization HMAC field. vTPM/TEST only: on hardware it
    /// would put the authValue on the bus.
    PolicyPassword {
        session: PolicySession,
    },
    /// `PolicyOR` of 2..=8 branch digests.
    PolicyOr {
        session: PolicySession,
        branches: &'a [[u8; DIGEST]],
    },
    PolicyGetDigest {
        session: PolicySession,
    },
    /// Owner-authorized `CreatePrimary` of the TCG ECC P-256 storage primary
    /// (empty userAuth, no outsideInfo, no creation PCRs). The response public
    /// area must match the template; the handle and name are returned.
    CreateSrk {
        owner_auth: Password<'a>,
    },
    /// `CreatePrimary` of an endorsement key of [`EkKind`] with an empty
    /// endorsementAuth. The response public area must match the template and
    /// is returned whole: the caller computes the Name from it. A TPM can need
    /// minutes for the RSA key.
    CreateEk {
        kind: EkKind,
    },
    /// `ReadPublic` of a stored endorsement key. [`Error::Protocol`] when another
    /// object is there. The Name the TPM reports is not returned.
    ReadEk {
        place: EkPlace,
    },
    /// `EvictControl`: keep a loaded RSA endorsement key at `place`, with an empty ownerAuth.
    /// The TPM refuses it when anything is there, so this never removes a key.
    StoreEk {
        key: ObjectHandle,
        place: EkPlace,
    },
    /// `EvictControl` the other way: take the key at [`EkPlace::Own`] out of the TPM, with an empty
    /// ownerAuth. The caller first read that it is the one it stored. No request does this at the
    /// place of other systems.
    RemoveOwnEk,
    /// `StartAuthSession` of an HMAC session salted to `key`, unbound, without
    /// parameter encryption, SHA-256. `secret` is the contents of `encryptedSalt`:
    /// the caller's public point ([`EK_POINT`]) or the salt under the RSA key. Its origin
    /// and `nonce_caller` need real entropy.
    StartSaltedSession {
        key: EkHandle,
        nonce_caller: &'a [u8; DIGEST],
        secret: &'a [u8],
    },
    /// [`Request::StartSaltedSession`] with XOR obfuscation of parameters
    /// (Part 1, 21.2; Part 3, 11.1), as an HMAC or as a policy session.
    StartKeyedSession {
        key: EkHandle,
        nonce_caller: &'a [u8; DIGEST],
        secret: &'a [u8],
        policy: bool,
    },
    /// `PCR_Read` of two SHA-256 PCRs in one command (Part 3, 22.4), so that
    /// both digests are of one moment.
    PcrReadPair {
        pcrs: [u8; 2],
    },
    /// `GetCapability(TPM_CAP_HANDLES)` for one handle from `index` on (Part 3,
    /// 30.2). An absent index is an answer here and not an error, which an
    /// attacker on the bus could make up.
    NvIndexPresent {
        index: NvIndex,
    },
    /// `FlushContext` of a salted session.
    FlushSalted {
        session: HmacSession,
    },
    /// `Create` of an O2 sealed keyedHash object under `parent` (empty parent
    /// authValue): `auth_value` and `data` are written into the command buffer
    /// in clear, so the caller wipes it. The response decodes only through
    /// [`Command::decode_create`].
    CreateSealed {
        parent: ObjectHandle,
        auth_value: &'a [u8; DIGEST],
        auth_policy: &'a [u8; DIGEST],
        data: &'a [u8],
    },
    /// [`Self::CreateSealed`] with [`SHARE_ATTRIBUTES`] and an empty authValue.
    CreateShare {
        parent: ObjectHandle,
        auth_policy: &'a [u8; DIGEST],
        data: &'a [u8; DIGEST],
    },
    /// `Load` of a stored sealed object (empty parent authValue). The TPM
    /// checks the private area's integrity against the public area.
    LoadSealed {
        parent: ObjectHandle,
        private: &'a [u8],
        public: &'a [u8; SEALED_PUBLIC],
    },
    /// `Unseal` with a policy session that ran `PolicyPassword`; `auth_value`
    /// travels in clear in the HMAC field (TEST/vTPM, see `PolicyPassword`).
    /// The response decodes only through [`Command::decode_unsealed`]; the
    /// caller wipes the command and response buffers.
    Unseal {
        item: ObjectHandle,
        session: PolicySession,
        auth_value: &'a [u8; DIGEST],
    },
    /// `FlushContext` of a transient object.
    FlushObject {
        handle: ObjectHandle,
    },
    /// `Sign` of a SHA-256 digest with the PAK (HMAC-SHA-256, NULL hashcheck
    /// ticket). The password is in the command buffer in clear (vTPM only;
    /// hardware needs a salted HMAC session, #1060 item 2): the caller wipes it.
    Sign {
        key: ObjectHandle,
        auth: Password<'a>,
        digest: &'a [u8; DIGEST],
    },
    /// `VerifySignature` (HMAC-SHA-256). It needs no authValue: the TPM only
    /// says whether the MAC is right. A bad one stays `Error::Tpm`.
    VerifySignature {
        key: ObjectHandle,
        digest: &'a [u8; DIGEST],
        signature: &'a [u8; DIGEST],
    },
    /// `PolicyAuthorize` with a 0..=32 B `policy_ref`.
    PolicyAuthorize {
        session: PolicySession,
        approved_policy: &'a [u8; DIGEST],
        policy_ref: &'a [u8],
        key_sign: &'a Name,
        ticket: &'a VerifiedTicket,
    },
    /// `PolicyNV` with `authHandle` = `nvIndex` = `index` (empty AUTHREAD
    /// password), offset 0: the 8 B index value, unsigned, is at most `bound`.
    PolicyNvCounterAtMost {
        session: PolicySession,
        index: NvIndex,
        bound: u64,
    },
    /// `PolicySecret` with `authHandle` = a loaded object (the EAO, #1060
    /// @b9b7b9f4), otherwise
    /// as [`Request::PolicySecret`]; the password is in the buffer in clear.
    PolicySecretObject {
        session: PolicySession,
        key: ObjectHandle,
        auth: Password<'a>,
    },
    /// Owner-authorized (empty ownerAuth, K C5) `NV_DefineSpace` of the O2
    /// epoch: an 8 B counter with [`EPOCH_ATTRIBUTES`] and `auth_policy`.
    NvDefineEpoch {
        index: NvIndex,
        auth_policy: &'a [u8; DIGEST],
    },
    /// `Create` of the PAK under `parent` (empty parent authValue) with the
    /// fixed K C4 template; `auth_value` is in the buffer in clear. The
    /// response decodes only through [`Command::decode_pak`].
    CreatePak {
        parent: ObjectHandle,
        auth_value: Password<'a>,
    },
    /// `Load` of the stored PAK (empty parent authValue).
    LoadPak {
        parent: ObjectHandle,
        private: &'a [u8],
        public: &'a [u8; PAK_PUBLIC],
    },
    /// `Create` of the epoch authority object under `parent` (empty parent
    /// authValue, data [`EAO_DATA`]) with the fixed template; `auth_value` is in the
    /// buffer in clear. Decodes only through [`Command::decode_eao`].
    CreateEao {
        parent: ObjectHandle,
        auth_value: Password<'a>,
    },
    /// `Load` of the stored EAO (empty parent authValue).
    LoadEao {
        parent: ObjectHandle,
        private: &'a [u8],
        public: &'a [u8; EAO_PUBLIC],
    },
}
/// Response authorization trailer the decoder demands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tail {
    None,
    /// TPM_RS_PW: empty nonce, continueSession=1, empty HMAC.
    Password,
    /// Policy session sent with continueSession=0: nonceTPM of the session's
    /// nonce size, attributes 0, empty HMAC (swtpm transcript
    /// `docs/verification/b03-rel05-probe-20261125/transcript-u1u7.txt`).
    Policy(u8),
    /// Salted session: 32 B nonceTPM, the sent attributes with or without
    /// `auditExclusive`, 32 B HMAC, which only the holder of the key can check.
    Hmac(u8),
}
#[derive(Clone, Copy)]
pub(crate) enum Expectation {
    Empty,
    Properties {
        first: u32,
        count: u8,
    },
    Random {
        count: u8,
    },
    Public {
        index: NvIndex,
    },
    SessionEmpty,
    Counter,
    Session {
        nonce_len: u8,
    },
    Salted,
    Endorsement {
        kind: EkKind,
    },
    EndorsementStored,
    NullTicket,
    Data {
        size: u16,
    },
    Secret,
    Pcr {
        pcr: u8,
    },
    PcrPair {
        pcrs: [u8; 2],
    },
    NvIndexPresent {
        index: NvIndex,
    },
    Curve,
    PcrBank {
        pcr: u8,
        alg: u16,
    },
    PublicArea {
        index: NvIndex,
    },
    Digest,
    Object {
        primary: bool,
    },
    Created {
        policy: [u8; DIGEST],
        attributes: u32,
    },
    Unsealed,
    Signature,
    Verified,
    PakCreated,
    EaoCreated,
}
pub struct Command<'a> {
    bytes: &'a [u8],
    pub(crate) expect: Expectation,
    pub(crate) sessions: Tail,
    mutating: bool,
    /// Completes only through [`crate::transport::Transport::poll_raw`].
    pub(crate) raw: bool,
}
impl Command<'_> {
    /// The TPM_CC in the header.
    pub(crate) fn code(&self) -> u32 {
        self.bytes[6..10]
            .iter()
            .fold(0, |code, byte| code << 8 | u32::from(*byte))
    }
    /// Hand the answer over unchanged, for a holder of a session key.
    pub(crate) fn keep_raw(self) -> Self {
        Self { raw: true, ..self }
    }
    /// The checks of `decode` and `decode_*` without any output.
    pub fn check(&self, response: &[u8]) -> Result<(), Error> {
        check_raw(self.expect, self.sessions, response)
    }
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
    /// True for NV define/undefine/write/increment/extend and hierarchy-auth
    /// changes; false does not mean a command has no other TPM state or
    /// authorization side effects. Never replay
    /// automatically after an Unknown result.
    pub const fn is_nv_mutation(&self) -> bool {
        self.mutating
    }
    /// Decode a complete response to this command (for transports other than
    /// [`crate::transport`], e.g. a firmware TCG2 SubmitCommand). Same checks
    /// as the CRB path; nothing is returned on error.
    pub fn decode(&self, response: &[u8]) -> Result<Response, Error> {
        validate(self.expect, self.sessions, response)
    }
    /// Decode the response to [`Request::NvReadSecret`] straight into `out`,
    /// which is written only after every check passed (any other command:
    /// `Error::Input`). The caller wipes `out` and `response` after use.
    pub fn decode_secret(&self, response: &[u8], out: &mut [u8; MAX_NV_DATA]) -> Result<(), Error> {
        if !matches!(self.expect, Expectation::Secret) {
            return Err(Error::Input);
        }
        let body = envelope(self.sessions, response)?;
        if body.len() != 2 + MAX_NV_DATA || usize::from(u16at(body, 0)) != MAX_NV_DATA {
            return Err(Error::Length);
        }
        out.copy_from_slice(&body[2..]);
        Ok(())
    }
    /// Decode the response to [`Request::CreateSealed`] into `private` and
    /// `public` (TPM2B bodies, to store and pass to [`Request::LoadSealed`]);
    /// returns the private length. The public area must be the template that
    /// was sent plus a 32 B unique. Outputs are written only after every check.
    pub fn decode_create(
        &self,
        response: &[u8],
        private: &mut [u8; MAX_PRIVATE],
        public: &mut [u8; SEALED_PUBLIC],
    ) -> Result<usize, Error> {
        let Expectation::Created { policy, attributes } = self.expect else {
            return Err(Error::Input);
        };
        let (wrapped, area) = created(&policy, attributes, self.sessions, response)?;
        private[..wrapped.len()].copy_from_slice(wrapped);
        public.copy_from_slice(area);
        Ok(wrapped.len())
    }
    /// Decode the response to [`Request::CreatePak`] into `private` and
    /// `public` (to store and pass to [`Request::LoadPak`]); returns the
    /// private length. Outputs are written only after every check.
    pub fn decode_pak(
        &self,
        response: &[u8],
        private: &mut [u8; MAX_PRIVATE],
        public: &mut [u8; PAK_PUBLIC],
    ) -> Result<usize, Error> {
        if !matches!(self.expect, Expectation::PakCreated) {
            return Err(Error::Input);
        }
        let (wrapped, area) = pak_created(self.sessions, response)?;
        private[..wrapped.len()].copy_from_slice(wrapped);
        public.copy_from_slice(area);
        Ok(wrapped.len())
    }
    /// Decode the response to [`Request::CreateEao`] into `private` and
    /// `public` (for [`Request::LoadEao`]); returns the private length.
    /// Outputs are written only after every check.
    pub fn decode_eao(
        &self,
        response: &[u8],
        private: &mut [u8; MAX_PRIVATE],
        public: &mut [u8; EAO_PUBLIC],
    ) -> Result<usize, Error> {
        if !matches!(self.expect, Expectation::EaoCreated) {
            return Err(Error::Input);
        }
        let (wrapped, area) = eao_created(self.sessions, response)?;
        private[..wrapped.len()].copy_from_slice(wrapped);
        public.copy_from_slice(area);
        Ok(wrapped.len())
    }
    /// Decode the response to [`Request::Unseal`] into `out`; returns the
    /// secret length. `out` is written only after every check; the caller
    /// wipes it and `response` after use.
    pub fn decode_unsealed(
        &self,
        response: &[u8],
        out: &mut [u8; MAX_SEALED],
    ) -> Result<usize, Error> {
        if !matches!(self.expect, Expectation::Unsealed) {
            return Err(Error::Input);
        }
        let data = unsealed(self.sessions, response)?;
        out[..data.len()].copy_from_slice(data);
        Ok(data.len())
    }
    /// The bytes of a [`Request::GetRandom`] response, after every check. An
    /// answer can be shorter than the request, also empty. The caller wipes
    /// `response` after use.
    pub fn decode_random<'r>(&self, response: &'r [u8]) -> Result<&'r [u8], Error> {
        match self.expect {
            Expectation::Random { count } => random(count, self.sessions, response),
            _ => Err(Error::Input),
        }
    }
}
/// outPrivate and outPublic of a CreateSealed response, after every check.
fn created<'r>(
    policy: &[u8; DIGEST],
    attributes: u32,
    sessions: Tail,
    response: &'r [u8],
) -> Result<(&'r [u8], &'r [u8]), Error> {
    let mut r = Reader::new(envelope(sessions, response)?);
    let wrapped = r.tpm2b()?;
    let area = r.tpm2b()?;
    if wrapped.is_empty() || wrapped.len() > MAX_PRIVATE || area.len() != SEALED_PUBLIC {
        return Err(Error::Length);
    }
    if area[..44] != sealed_template(policy, attributes)[..44] || u16at(area, 44) != DIGEST as u16 {
        return Err(Error::Protocol);
    }
    r.tpm2b()?;
    creation_tail(&mut r, DIGEST, RH_OWNER)?;
    r.end()?;
    Ok((wrapped, area))
}
/// outPrivate and outPublic of a CreatePak response, after every check.
fn pak_created(sessions: Tail, response: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    template_created(sessions, response, PAK_PUBLIC, check_pak_public)
}
/// outPrivate and outPublic of a CreateEao response, after every check.
fn eao_created(sessions: Tail, response: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    template_created(sessions, response, EAO_PUBLIC, check_eao_public)
}
fn template_created(
    sessions: Tail,
    response: &[u8],
    public_len: usize,
    check: fn(&[u8]) -> Result<(), Error>,
) -> Result<(&[u8], &[u8]), Error> {
    let mut r = Reader::new(envelope(sessions, response)?);
    let wrapped = r.tpm2b()?;
    let area = r.tpm2b()?;
    if wrapped.is_empty() || wrapped.len() > MAX_PRIVATE || area.len() != public_len {
        return Err(Error::Length);
    }
    check(area)?;
    r.tpm2b()?;
    creation_tail(&mut r, DIGEST, RH_OWNER)?;
    r.end()?;
    Ok((wrapped, area))
}
pub(crate) fn check_eao_public(area: &[u8]) -> Result<(), Error> {
    if area[..12] != EAO_HEAD || u16at(area, 12) != DIGEST as u16 {
        return Err(Error::Protocol);
    }
    Ok(())
}
pub(crate) fn check_pak_public(area: &[u8]) -> Result<(), Error> {
    if area[..14] != PAK_HEAD || u16at(area, 14) != DIGEST as u16 {
        return Err(Error::Protocol);
    }
    Ok(())
}
/// outData of an Unseal response, after every check.
fn unsealed(sessions: Tail, response: &[u8]) -> Result<&[u8], Error> {
    let mut r = Reader::new(envelope(sessions, response)?);
    let data = r.tpm2b()?;
    r.end()?;
    if data.is_empty() || data.len() > MAX_SEALED {
        return Err(Error::Length);
    }
    Ok(data)
}
/// TPM_RC_YIELDED, TPM_RC_TESTING and TPM_RC_RETRY: the TPM did nothing yet and asks for the
/// same command again. Every other code is an answer.
pub const fn asks_again(code: u32) -> bool {
    matches!(code, 0x908 | 0x90a | 0x922)
}
/// `asks_again`, or TPM_RC_NV_RATE: the TPM spares its memory and did nothing.
pub const fn did_nothing(code: u32) -> bool {
    asks_again(code) || code == 0x920
}
/// How often `until_answered` sends one command again.
pub const RESENDS: u32 = 100;
/// Send one command until the TPM answers it, with `wait` before each repeat. `send` gives the
/// response code. After `RESENDS` repeats the last code is the answer, so a TPM that keeps asking is a failure.
pub fn until_answered<E>(
    mut send: impl FnMut() -> Result<u32, E>,
    mut wait: impl FnMut(),
) -> Result<u32, E> {
    let mut code = send()?;
    for _ in 0..RESENDS {
        if !did_nothing(code) {
            break;
        }
        wait();
        code = send()?;
    }
    Ok(code)
}
/// randomBytes of a GetRandom response, after every check.
fn random(count: u8, sessions: Tail, response: &[u8]) -> Result<&[u8], Error> {
    let mut r = Reader::new(envelope(sessions, response)?);
    let data = r.tpm2b()?;
    r.end()?;
    if data.len() > usize::from(count) {
        return Err(Error::Length);
    }
    Ok(data)
}
/// Responses the transport hands over raw, for the caller's `decode_create`,
/// `decode_unsealed` or `decode_random`.
const fn raw(expect: Expectation) -> bool {
    matches!(
        expect,
        Expectation::Created { .. }
            | Expectation::Unsealed
            | Expectation::Random { .. }
            | Expectation::PakCreated
            | Expectation::EaoCreated
    )
}
/// outPublic of a ReadPublic response, of any object.
fn stored_public(body: &[u8]) -> Result<&[u8], Error> {
    let mut r = Reader::new(body);
    let public = r.tpm2b()?;
    r.tpm2b()?;
    r.tpm2b()?;
    r.end()?;
    Ok(public)
}
/// The checks of `decode_create`/`decode_unsealed` without any output.
pub(crate) fn check_raw(expect: Expectation, sessions: Tail, bytes: &[u8]) -> Result<(), Error> {
    match expect {
        Expectation::Created { policy, attributes } => {
            created(&policy, attributes, sessions, bytes).map(drop)
        }
        Expectation::Unsealed => unsealed(sessions, bytes).map(drop),
        Expectation::Random { count } => random(count, sessions, bytes).map(drop),
        Expectation::PakCreated => pak_created(sessions, bytes).map(drop),
        Expectation::EaoCreated => eao_created(sessions, bytes).map(drop),
        // Somebody else's object may be in this place. That is no fault of the TPM.
        Expectation::EndorsementStored => stored_public(envelope(sessions, bytes)?).map(drop),
        _ => validate(expect, sessions, bytes).map(drop),
    }
}
/// Bounds-checked cursor over response parameters.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let end = end.ok_or(Error::Length)?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }
    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16at(self.take(2)?, 0))
    }
    fn tpm2b(&mut self) -> Result<&'a [u8], Error> {
        let n = self.u16()?;
        self.take(n.into())
    }
    fn end(&self) -> Result<(), Error> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err(Error::Length)
        }
    }
}
/// The contents of `encryptedSalt` for a point or an RSA key.
fn check_salt(secret: &[u8]) -> Result<(), Error> {
    if [EK_POINT, EK_MODULUS].contains(&secret.len()) {
        Ok(())
    } else {
        Err(Error::Input)
    }
}
/// creationHash (`hash` bytes, by the nameAlg) and the creation ticket of `hierarchy`, whose
/// HMAC uses the TPM's own context hash (libtpms: SHA-512, 64 B).
fn creation_tail(r: &mut Reader<'_>, hash: usize, hierarchy: u32) -> Result<(), Error> {
    if r.tpm2b()?.len() != hash
        || r.u16()? != ST_CREATION
        || u32at(r.take(4)?, 0) != hierarchy
        || !(1..=MAX_DIGEST).contains(&r.tpm2b()?.len())
    {
        return Err(Error::Protocol);
    }
    Ok(())
}
/// `TPMT_PUBLIC` of an O2 sealed object as sent to `Create` (empty unique).
fn sealed_template(policy: &[u8; DIGEST], attributes: u32) -> [u8; 46] {
    let mut t = [0; 46];
    t[..4].copy_from_slice(&[0x00, 0x08, 0x00, 0x0b]);
    t[4..8].copy_from_slice(&attributes.to_be_bytes());
    t[8..10].copy_from_slice(&(DIGEST as u16).to_be_bytes());
    t[10..42].copy_from_slice(policy);
    t[42..44].copy_from_slice(&ALG_NULL.to_be_bytes());
    t
}
/// The stored public area `LoadSealed` sends: same header as the template,
/// any 32 B unique. The TPM binds it to the private area's integrity.
pub(crate) fn check_sealed_public(
    public: &[u8; SEALED_PUBLIC],
    attributes: u32,
) -> Result<(), Error> {
    if u16at(public, 0) != ALG_KEYEDHASH
        || u16at(public, 2) != ALG_SHA256
        || u32at(public, 4) != attributes
        || u16at(public, 8) != DIGEST as u16
        || u16at(public, 42) != ALG_NULL
        || u16at(public, 44) != DIGEST as u16
    {
        return Err(Error::Input);
    }
    Ok(())
}
struct Writer<'a> {
    bytes: &'a mut [u8],
    at: usize,
}
impl Writer<'_> {
    fn put(&mut self, data: &[u8]) {
        self.bytes[self.at..self.at + data.len()].copy_from_slice(data);
        self.at += data.len();
    }
    fn u16(&mut self, v: u16) {
        self.put(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.put(&v.to_be_bytes());
    }
    fn auth(&mut self, p: Password<'_>) {
        self.u32(9 + p.0.len() as u32);
        self.u32(0x4000_0009);
        self.u16(0);
        self.put(&[0]);
        self.u16(p.0.len() as u16);
        self.put(p.0);
    }
    fn authorize(&mut self, a: Auth<'_>) {
        match a {
            Auth::Password(p) => self.auth(p),
            Auth::Policy(s) => {
                self.u32(9);
                self.u32(s.0);
                self.u16(0);
                self.put(&[0]);
                self.u16(0);
            }
        }
    }
    fn tpm2b(&mut self, data: &[u8]) {
        self.u16(data.len() as u16);
        self.put(data);
    }
    fn selection(&mut self, pcr: u8) {
        self.put(&selection(pcr, ALG_SHA256));
    }
    fn public(&mut self, index: NvIndex) {
        self.u16(14);
        self.u32(index.0);
        self.u16(0x000b);
        self.u32(COUNTER_ATTRIBUTES);
        self.u16(0);
        self.u16(8);
    }
}
/// All input/output bounds are checked before any output byte is changed.
/// The returned command borrows only the exact initialized request prefix.
pub fn encode<'a>(request: Request<'_>, out: &'a mut [u8]) -> Result<Command<'a>, Error> {
    let request = match request {
        Request::NvDefineEpoch { index, auth_policy } => Request::NvDefineSpace {
            owner_auth: Password(&[]),
            public: NvDefinition {
                index,
                attributes: EPOCH_ATTRIBUTES,
                auth_policy: Some(auth_policy),
                size: 8,
            },
        },
        other => other,
    };
    let (len, cc, sessions, expect, mutating) = match &request {
        Request::Startup(_) => (12, 0x144, Tail::None, Expectation::Empty, false),
        Request::Shutdown(_) => (12, 0x145, Tail::None, Expectation::Empty, false),
        Request::SelfTest { .. } => (11, 0x143, Tail::None, Expectation::Empty, false),
        Request::Properties { first, count } => {
            if *count == 0
                || usize::from(*count) > MAX_PROPERTIES
                || !(0x100..0x300).contains(first)
            {
                return Err(Error::Input);
            }
            (
                22,
                0x17a,
                Tail::None,
                Expectation::Properties {
                    first: *first,
                    count: *count,
                },
                false,
            )
        }
        Request::GetRandom { count } => {
            if !(1..=MAX_RANDOM).contains(&usize::from(*count)) {
                return Err(Error::Input);
            }
            let expect = Expectation::Random { count: *count };
            (12, 0x17b, Tail::None, expect, false)
        }
        Request::NvReadPublic { index } => (
            14,
            0x169,
            Tail::None,
            Expectation::Public { index: *index },
            false,
        ),
        Request::NvDefineCounter {
            owner_auth,
            index_auth,
            ..
        } => (
            45 + owner_auth.0.len() + index_auth.0.len(),
            0x12a,
            Tail::Password,
            Expectation::SessionEmpty,
            true,
        ),
        Request::NvReadCounter { auth, .. } => (
            35 + auth.0.len(),
            0x14e,
            Tail::Password,
            Expectation::Counter,
            false,
        ),
        Request::NvIncrement { auth, .. } => (
            18 + auth.len(),
            0x134,
            auth.tail(),
            Expectation::SessionEmpty,
            true,
        ),
        Request::StartPolicySession { nonce_caller } => {
            if !(16..=DIGEST).contains(&nonce_caller.len()) {
                return Err(Error::Input);
            }
            (
                27 + nonce_caller.len(),
                0x176,
                Tail::None,
                Expectation::Session {
                    nonce_len: nonce_caller.len() as u8,
                },
                false,
            )
        }
        Request::PolicyPcr { pcr, .. } => {
            check_pcr(*pcr)?;
            (26, 0x17f, Tail::None, Expectation::Empty, false)
        }
        Request::PolicyCommandCode { .. } => (18, 0x16c, Tail::None, Expectation::Empty, false),
        Request::PolicySecret { owner_auth, .. } => (
            41 + owner_auth.0.len(),
            0x151,
            Tail::Password,
            Expectation::NullTicket,
            false,
        ),
        Request::NvDefineSpace { owner_auth, public } => {
            let size_ok = match (public.attributes >> 4) & 0xf {
                NT_ORDINARY => (1..=MAX_NV_WRITE as u16).contains(&public.size),
                NT_COUNTER => public.size == 8,
                NT_EXTEND => public.size == DIGEST as u16,
                _ => false,
            };
            if !size_ok {
                return Err(Error::Input);
            }
            (
                45 + owner_auth.0.len() + public.auth_policy.map_or(0, |_| DIGEST),
                0x12a,
                Tail::Password,
                Expectation::SessionEmpty,
                true,
            )
        }
        Request::NvWrite { auth, data, .. } => {
            if data.is_empty() || data.len() > MAX_NV_WRITE {
                return Err(Error::Input);
            }
            (
                22 + auth.len() + data.len(),
                0x137,
                auth.tail(),
                Expectation::SessionEmpty,
                true,
            )
        }
        Request::NvWriteOwner {
            owner_auth, data, ..
        } => {
            if data.is_empty() || data.len() > MAX_NV_DATA {
                return Err(Error::Input);
            }
            (
                35 + owner_auth.0.len() + data.len(),
                0x137,
                Tail::Password,
                Expectation::SessionEmpty,
                true,
            )
        }
        Request::NvRead { auth, size, .. } => {
            if !(1..=MAX_NV_DATA as u16).contains(size) {
                return Err(Error::Input);
            }
            (
                35 + auth.0.len(),
                0x14e,
                Tail::Password,
                Expectation::Data { size: *size },
                false,
            )
        }
        Request::NvReadSecret { session, .. } => (
            35,
            0x14e,
            Tail::Policy(session.1),
            Expectation::Secret,
            false,
        ),
        Request::NvExtend { auth, .. } => (
            65 + auth.0.len(),
            0x136,
            Tail::Password,
            Expectation::SessionEmpty,
            true,
        ),
        Request::NvUndefineSpace { owner_auth, .. } => (
            31 + owner_auth.0.len(),
            0x122,
            Tail::Password,
            Expectation::SessionEmpty,
            true,
        ),
        Request::HierarchyChangeAuth { auth, new_auth, .. } => (
            29 + auth.0.len() + new_auth.0.len(),
            0x129,
            Tail::Password,
            Expectation::SessionEmpty,
            true,
        ),
        Request::DictionaryAttackParameters { lockout_auth, .. } => (
            39 + lockout_auth.0.len(),
            0x13a,
            Tail::Password,
            Expectation::SessionEmpty,
            true,
        ),
        Request::PcrRead { pcr } => {
            check_pcr(*pcr)?;
            (20, 0x17e, Tail::None, Expectation::Pcr { pcr: *pcr }, false)
        }
        Request::PcrReadBank { pcr, alg } => {
            check_pcr(*pcr)?;
            digest_size(*alg)?;
            let expect = Expectation::PcrBank {
                pcr: *pcr,
                alg: *alg,
            };
            (20, 0x17e, Tail::None, expect, false)
        }
        Request::PcrExtend { pcr, auth, .. } => {
            check_pcr(*pcr)?;
            (
                65 + auth.0.len(),
                0x182,
                Tail::Password,
                Expectation::SessionEmpty,
                false,
            )
        }
        Request::NvReadPublicArea { index } => (
            14,
            0x169,
            Tail::None,
            Expectation::PublicArea { index: *index },
            false,
        ),
        Request::FlushContext { .. }
        | Request::FlushObject { .. }
        | Request::FlushSalted { .. } => (14, 0x165, Tail::None, Expectation::Empty, false),
        Request::StartTrialSession { nonce_caller } => {
            if !(16..=DIGEST).contains(&nonce_caller.len()) {
                return Err(Error::Input);
            }
            let expect = Expectation::Session {
                nonce_len: nonce_caller.len() as u8,
            };
            (27 + nonce_caller.len(), 0x176, Tail::None, expect, false)
        }
        Request::PolicyPcrSet { pcrs, digest, .. } => {
            if *pcrs == 0 || *pcrs >> (MAX_PCR + 1) != 0 {
                return Err(Error::Input);
            }
            let d = if digest.is_some() { DIGEST } else { 0 };
            (26 + d, 0x17f, Tail::None, Expectation::Empty, false)
        }
        Request::PolicyAuthValue { .. } => (14, 0x16b, Tail::None, Expectation::Empty, false),
        Request::PolicyPassword { .. } => (14, 0x18c, Tail::None, Expectation::Empty, false),
        Request::PolicyOr { branches, .. } => {
            if !(2..=8).contains(&branches.len()) {
                return Err(Error::Input);
            }
            let len = 18 + branches.len() * (2 + DIGEST);
            (len, 0x171, Tail::None, Expectation::Empty, false)
        }
        Request::PolicyGetDigest { .. } => (14, 0x189, Tail::None, Expectation::Digest, false),
        Request::CreateEk { kind } => (
            41 + kind.head().len() + kind.blank(),
            0x131,
            Tail::Password,
            Expectation::Endorsement { kind: *kind },
            false,
        ),
        Request::ReadEk { .. } => (14, 0x173, Tail::None, Expectation::EndorsementStored, false),
        Request::StoreEk { .. } | Request::RemoveOwnEk => {
            (35, 0x120, Tail::Password, Expectation::Empty, false)
        }
        Request::StartSaltedSession { secret, .. } => {
            check_salt(secret)?;
            (
                59 + secret.len(),
                0x176,
                Tail::None,
                Expectation::Salted,
                false,
            )
        }
        Request::StartKeyedSession { policy, secret, .. } => {
            check_salt(secret)?;
            let expect = if *policy {
                Expectation::Session {
                    nonce_len: DIGEST as u8,
                }
            } else {
                Expectation::Salted
            };
            (61 + secret.len(), 0x176, Tail::None, expect, false)
        }
        Request::PcrReadPair { pcrs } => {
            check_pcr(pcrs[0])?;
            check_pcr(pcrs[1])?;
            if pcrs[0] >= pcrs[1] {
                return Err(Error::Input);
            }
            let expect = Expectation::PcrPair { pcrs: *pcrs };
            (20, 0x17e, Tail::None, expect, false)
        }
        Request::NvIndexPresent { index } => {
            let expect = Expectation::NvIndexPresent { index: *index };
            (22, 0x17a, Tail::None, expect, false)
        }
        Request::CreateSrk { owner_auth } => (
            131 + owner_auth.0.len(),
            0x131,
            Tail::Password,
            Expectation::Object { primary: true },
            false,
        ),
        Request::CreateSealed {
            data, auth_policy, ..
        } => {
            if data.is_empty() || data.len() > MAX_SEALED {
                return Err(Error::Input);
            }
            let expect = Expectation::Created {
                policy: **auth_policy,
                attributes: SEALED_ATTRIBUTES,
            };
            (119 + data.len(), 0x153, Tail::Password, expect, false)
        }
        Request::CreateShare { auth_policy, .. } => {
            let expect = Expectation::Created {
                policy: **auth_policy,
                attributes: SHARE_ATTRIBUTES,
            };
            (87 + DIGEST, 0x153, Tail::Password, expect, false)
        }
        Request::LoadSealed {
            private, public, ..
        } => {
            if private.is_empty() || private.len() > MAX_PRIVATE {
                return Err(Error::Input);
            }
            check_sealed_public(public, SEALED_ATTRIBUTES)
                .or_else(|_| check_sealed_public(public, SHARE_ATTRIBUTES))?;
            let expect = Expectation::Object { primary: false };
            (109 + private.len(), 0x157, Tail::Password, expect, false)
        }
        Request::Unseal { session, .. } => (
            59,
            0x15e,
            Tail::Policy(session.1),
            Expectation::Unsealed,
            false,
        ),
        Request::Sign { auth, .. } => (
            73 + auth.0.len(),
            0x15d,
            Tail::Password,
            Expectation::Signature,
            false,
        ),
        Request::VerifySignature { .. } => (84, 0x177, Tail::None, Expectation::Verified, false),
        Request::PolicyAuthorize {
            policy_ref, ticket, ..
        } => {
            if policy_ref.len() > DIGEST {
                return Err(Error::Input);
            }
            let len = 94 + policy_ref.len() + usize::from(ticket.len);
            (len, 0x16a, Tail::None, Expectation::Empty, false)
        }
        Request::PolicyNvCounterAtMost { .. } => {
            (49, 0x149, Tail::Password, Expectation::SessionEmpty, false)
        }
        Request::PolicySecretObject { auth, .. } => (
            41 + auth.0.len(),
            0x151,
            Tail::Password,
            Expectation::NullTicket,
            false,
        ),
        // Rewritten to NvDefineSpace above.
        Request::NvDefineEpoch { .. } => return Err(Error::Input),
        Request::CreatePak { auth_value, .. } => (
            57 + auth_value.0.len(),
            0x153,
            Tail::Password,
            Expectation::PakCreated,
            false,
        ),
        Request::LoadPak {
            private, public, ..
        } => {
            if private.is_empty() || private.len() > MAX_PRIVATE {
                return Err(Error::Input);
            }
            check_pak_public(&public[..])?;
            let expect = Expectation::Object { primary: false };
            (79 + private.len(), 0x157, Tail::Password, expect, false)
        }
        Request::CreateEao { auth_value, .. } => (
            56 + auth_value.0.len(),
            0x153,
            Tail::Password,
            Expectation::EaoCreated,
            false,
        ),
        Request::LoadEao {
            private, public, ..
        } => {
            if private.is_empty() || private.len() > MAX_PRIVATE {
                return Err(Error::Input);
            }
            check_eao_public(&public[..])?;
            let expect = Expectation::Object { primary: false };
            (77 + private.len(), 0x157, Tail::Password, expect, false)
        }
    };
    if len > MAX_COMMAND || out.len() < len {
        return Err(Error::Length);
    }
    let mut w = Writer {
        bytes: &mut out[..len],
        at: 0,
    };
    w.u16(if sessions == Tail::None {
        NO_SESSIONS
    } else {
        SESSIONS
    });
    w.u32(len as u32);
    w.u32(cc);
    match request {
        Request::Startup(mode) | Request::Shutdown(mode) => w.u16(mode as u16),
        Request::SelfTest { full } => w.put(&[u8::from(full)]),
        Request::Properties { first, count } => {
            w.u32(6);
            w.u32(first);
            w.u32(count.into());
        }
        Request::GetRandom { count } => w.u16(count.into()),
        Request::NvReadPublic { index } => w.u32(index.0),
        Request::NvDefineCounter {
            index,
            owner_auth,
            index_auth,
        } => {
            w.u32(0x4000_0001);
            w.auth(owner_auth);
            w.u16(index_auth.0.len() as u16);
            w.put(index_auth.0);
            w.public(index);
        }
        Request::NvReadCounter { index, auth } => {
            w.u32(index.0);
            w.u32(index.0);
            w.auth(auth);
            w.u16(8);
            w.u16(0);
        }
        Request::NvIncrement { index, auth } => {
            w.u32(index.0);
            w.u32(index.0);
            w.authorize(auth);
        }
        Request::StartPolicySession { nonce_caller } => {
            w.u32(RH_NULL);
            w.u32(RH_NULL);
            w.tpm2b(nonce_caller);
            w.u16(0);
            w.put(&[SE_POLICY]);
            w.u16(ALG_NULL);
            w.u16(ALG_SHA256);
        }
        Request::PolicyPcr { session, pcr } => {
            w.u32(session.0);
            w.u16(0);
            w.selection(pcr);
        }
        Request::PolicyCommandCode { session, code } => {
            w.u32(session.0);
            w.u32(code);
        }
        Request::PolicySecret {
            session,
            owner_auth,
        } => {
            w.u32(RH_OWNER);
            w.u32(session.0);
            w.auth(owner_auth);
            w.u16(0);
            w.u16(0);
            w.u16(0);
            w.u32(0);
        }
        Request::NvDefineSpace { owner_auth, public } => {
            w.u32(RH_OWNER);
            w.auth(owner_auth);
            w.u16(0);
            let policy = public.auth_policy.map_or(&[][..], |p| &p[..]);
            w.u16(14 + policy.len() as u16);
            w.u32(public.index.0);
            w.u16(ALG_SHA256);
            w.u32(public.attributes);
            w.tpm2b(policy);
            w.u16(public.size);
        }
        Request::NvWrite {
            index,
            auth,
            data,
            offset,
        } => {
            w.u32(index.0);
            w.u32(index.0);
            w.authorize(auth);
            w.tpm2b(data);
            w.u16(offset);
        }
        Request::NvWriteOwner {
            index,
            owner_auth,
            data,
        } => {
            w.u32(RH_OWNER);
            w.u32(index.0);
            w.auth(owner_auth);
            w.tpm2b(data);
            w.u16(0);
        }
        Request::NvRead {
            index,
            auth,
            size,
            offset,
        } => {
            w.u32(index.0);
            w.u32(index.0);
            w.auth(auth);
            w.u16(size);
            w.u16(offset);
        }
        Request::NvReadSecret { index, session } => {
            w.u32(index.0);
            w.u32(index.0);
            w.authorize(Auth::Policy(session));
            w.u16(MAX_NV_DATA as u16);
            w.u16(0);
        }
        Request::NvExtend { index, auth, data } => {
            w.u32(index.0);
            w.u32(index.0);
            w.auth(auth);
            w.tpm2b(data);
        }
        Request::NvUndefineSpace { index, owner_auth } => {
            w.u32(RH_OWNER);
            w.u32(index.0);
            w.auth(owner_auth);
        }
        Request::HierarchyChangeAuth {
            hierarchy,
            auth,
            new_auth,
        } => {
            w.u32(match hierarchy {
                Hierarchy::Owner => RH_OWNER,
                Hierarchy::Lockout => RH_LOCKOUT,
            });
            w.auth(auth);
            w.tpm2b(new_auth.0);
        }
        Request::DictionaryAttackParameters {
            lockout_auth,
            max_tries,
            recovery_time,
            lockout_recovery,
        } => {
            w.u32(RH_LOCKOUT);
            w.auth(lockout_auth);
            w.u32(max_tries);
            w.u32(recovery_time);
            w.u32(lockout_recovery);
        }
        Request::PcrRead { pcr } => w.selection(pcr),
        Request::PcrReadBank { pcr, alg } => w.put(&selection(pcr, alg)),
        Request::PcrExtend { pcr, auth, digest } => {
            w.u32(pcr.into());
            w.auth(auth);
            w.u32(1);
            w.u16(ALG_SHA256);
            w.put(digest);
        }
        Request::NvReadPublicArea { index } => w.u32(index.0),
        Request::FlushContext { session } => w.u32(session.0),
        Request::FlushObject { handle } => w.u32(handle.0),
        Request::FlushSalted { session } => w.u32(session.0),
        Request::ReadEk { place } => w.u32(place.raw()),
        Request::StoreEk { key, place } => {
            w.u32(RH_OWNER);
            w.u32(key.0);
            w.auth(Password(&[]));
            w.u32(place.raw());
        }
        Request::RemoveOwnEk => {
            w.u32(RH_OWNER);
            w.u32(EkPlace::Own.raw());
            w.auth(Password(&[]));
            w.u32(EkPlace::Own.raw());
        }
        Request::CreateEk { kind } => {
            w.u32(RH_ENDORSEMENT);
            w.auth(Password(&[]));
            w.put(&[0, 4, 0, 0, 0, 0]);
            w.u16((kind.head().len() + kind.blank()) as u16);
            w.put(kind.head());
            w.put(&[0; EK_MODULUS][..kind.blank()]);
            w.u16(0);
            w.u32(0);
        }
        Request::StartSaltedSession {
            key,
            nonce_caller,
            secret,
        } => {
            w.u32(key.raw());
            w.u32(RH_NULL);
            w.tpm2b(nonce_caller);
            w.tpm2b(secret);
            w.put(&[SE_HMAC]);
            w.u16(ALG_NULL);
            w.u16(ALG_SHA256);
        }
        Request::StartKeyedSession {
            key,
            nonce_caller,
            secret,
            policy,
        } => {
            w.u32(key.raw());
            w.u32(RH_NULL);
            w.tpm2b(nonce_caller);
            w.tpm2b(secret);
            w.put(&[if policy { SE_POLICY } else { SE_HMAC }]);
            w.u16(ALG_XOR);
            w.u16(ALG_SHA256);
            w.u16(ALG_SHA256);
        }
        Request::PcrReadPair { pcrs } => w.put(&selection_pair(pcrs)),
        Request::NvIndexPresent { index } => {
            w.u32(1);
            w.u32(index.0);
            w.u32(1);
        }
        Request::StartTrialSession { nonce_caller } => {
            w.u32(RH_NULL);
            w.u32(RH_NULL);
            w.tpm2b(nonce_caller);
            w.u16(0);
            w.put(&[SE_TRIAL]);
            w.u16(ALG_NULL);
            w.u16(ALG_SHA256);
        }
        Request::PolicyPcrSet {
            session,
            pcrs,
            digest,
        } => {
            w.u32(session.0);
            w.tpm2b(digest.map_or(&[][..], |d| &d[..]));
            let [_, high, mid, low] = pcrs.to_be_bytes();
            w.put(&[0, 0, 0, 1, 0x00, 0x0b, 3, low, mid, high]);
        }
        Request::PolicyAuthValue { session }
        | Request::PolicyPassword { session }
        | Request::PolicyGetDigest { session } => w.u32(session.0),
        Request::PolicyOr { session, branches } => {
            w.u32(session.0);
            w.u32(branches.len() as u32);
            for branch in branches {
                w.tpm2b(branch);
            }
        }
        Request::CreateSrk { owner_auth } => {
            w.u32(RH_OWNER);
            w.auth(owner_auth);
            w.put(&[0, 4, 0, 0, 0, 0]);
            w.u16(SRK_PUBLIC as u16);
            w.put(&SRK_HEAD);
            w.put(&[0, DIGEST as u8]);
            w.put(&[0; DIGEST]);
            w.put(&[0, DIGEST as u8]);
            w.put(&[0; DIGEST]);
            w.u16(0);
            w.u32(0);
        }
        Request::CreateSealed {
            parent,
            auth_value,
            auth_policy,
            data,
        } => {
            w.u32(parent.0);
            w.auth(Password(&[]));
            w.u16((4 + DIGEST + data.len()) as u16);
            w.tpm2b(auth_value);
            w.tpm2b(data);
            w.tpm2b(&sealed_template(auth_policy, SEALED_ATTRIBUTES));
            w.u16(0);
            w.u32(0);
        }
        Request::CreateShare {
            parent,
            auth_policy,
            data,
        } => {
            w.u32(parent.0);
            w.auth(Password(&[]));
            w.u16(4 + DIGEST as u16);
            w.tpm2b(&[]);
            w.tpm2b(data);
            w.tpm2b(&sealed_template(auth_policy, SHARE_ATTRIBUTES));
            w.u16(0);
            w.u32(0);
        }
        Request::LoadSealed {
            parent,
            private,
            public,
        } => {
            w.u32(parent.0);
            w.auth(Password(&[]));
            w.tpm2b(private);
            w.tpm2b(public);
        }
        Request::Unseal {
            item,
            session,
            auth_value,
        } => {
            w.u32(item.0);
            w.u32(9 + DIGEST as u32);
            w.u32(session.0);
            w.u16(0);
            w.put(&[0]);
            w.tpm2b(auth_value);
        }
        Request::Sign { key, auth, digest } => {
            w.u32(key.0);
            w.auth(auth);
            w.tpm2b(digest);
            w.u16(ALG_HMAC);
            w.u16(ALG_SHA256);
            w.u16(ST_HASHCHECK);
            w.u32(RH_NULL);
            w.u16(0);
        }
        Request::VerifySignature {
            key,
            digest,
            signature,
        } => {
            w.u32(key.0);
            w.tpm2b(digest);
            w.u16(ALG_HMAC);
            w.u16(ALG_SHA256);
            w.put(signature);
        }
        Request::PolicyAuthorize {
            session,
            approved_policy,
            policy_ref,
            key_sign,
            ticket,
        } => {
            w.u32(session.0);
            w.tpm2b(approved_policy);
            w.tpm2b(policy_ref);
            w.tpm2b(&key_sign.0);
            w.u16(ST_VERIFIED);
            w.u32(ticket.hierarchy);
            w.tpm2b(&ticket.digest[..usize::from(ticket.len)]);
        }
        Request::PolicyNvCounterAtMost {
            session,
            index,
            bound,
        } => {
            w.u32(index.0);
            w.u32(index.0);
            w.u32(session.0);
            w.auth(Password(&[]));
            w.tpm2b(&bound.to_be_bytes());
            w.u16(0);
            w.u16(EO_UNSIGNED_LE);
        }
        Request::PolicySecretObject { session, key, auth } => {
            w.u32(key.0);
            w.u32(session.0);
            w.auth(auth);
            w.u16(0);
            w.u16(0);
            w.u16(0);
            w.u32(0);
        }
        Request::NvDefineEpoch { .. } => {}
        Request::CreatePak { parent, auth_value } => {
            w.u32(parent.0);
            w.auth(Password(&[]));
            w.u16((4 + auth_value.0.len()) as u16);
            w.tpm2b(auth_value.0);
            w.u16(0);
            w.u16(PAK_HEAD.len() as u16 + 2);
            w.put(&PAK_HEAD);
            w.u16(0);
            w.u16(0);
            w.u32(0);
        }
        Request::LoadPak {
            parent,
            private,
            public,
        } => {
            w.u32(parent.0);
            w.auth(Password(&[]));
            w.tpm2b(private);
            w.tpm2b(public);
        }
        Request::CreateEao { parent, auth_value } => {
            w.u32(parent.0);
            w.auth(Password(&[]));
            w.u16((4 + EAO_DATA.len() + auth_value.0.len()) as u16);
            w.tpm2b(auth_value.0);
            w.tpm2b(&EAO_DATA);
            w.u16(EAO_HEAD.len() as u16 + 2);
            w.put(&EAO_HEAD);
            w.u16(0);
            w.u16(0);
            w.u32(0);
        }
        Request::LoadEao {
            parent,
            private,
            public,
        } => {
            w.u32(parent.0);
            w.auth(Password(&[]));
            w.tpm2b(private);
            w.tpm2b(public);
        }
    }
    debug_assert_eq!(w.at, len);
    Ok(Command {
        bytes: &out[..len],
        raw: raw(expect),
        expect,
        sessions,
        mutating,
    })
}
fn check_pcr(pcr: u8) -> Result<(), Error> {
    if pcr <= MAX_PCR {
        Ok(())
    } else {
        Err(Error::Input)
    }
}
/// `TPML_PCR_SELECTION` {count 1, `alg`, sizeofSelect 3, one bit}.
fn selection(pcr: u8, alg: u16) -> [u8; 10] {
    let [high, low] = alg.to_be_bytes();
    let mut s = [0, 0, 0, 1, high, low, 3, 0, 0, 0];
    s[7 + usize::from(pcr / 8)] = 1 << (pcr % 8);
    s
}
fn selection_pair(pcrs: [u8; 2]) -> [u8; 10] {
    let (mut both, other) = (
        selection(pcrs[0], ALG_SHA256),
        selection(pcrs[1], ALG_SHA256),
    );
    for at in 7..10 {
        both[at] |= other[at];
    }
    both
}
/// Digest size of a bank `PcrReadBank` may read.
fn digest_size(alg: u16) -> Result<usize, Error> {
    match alg {
        ALG_SHA1 => Ok(20),
        ALG_SHA256 => Ok(32),
        ALG_SHA384 => Ok(48),
        ALG_SHA512 => Ok(MAX_DIGEST),
        _ => Err(Error::Input),
    }
}
fn u16at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes(b[at..at + 2].try_into().unwrap())
}
fn u32at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Property {
    pub property: u32,
    pub value: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    Empty,
    Properties {
        more: bool,
        count: u8,
        values: [Property; MAX_PROPERTIES],
    },
    /// The digests in the order of the request.
    PcrPair([[u8; DIGEST]; 2]),
    NvIndexPresent(bool),
    /// [`AuditedRead::P384`].
    Curve(bool),
    NvPublic {
        index: NvIndex,
        attributes: u32,
        name: [u8; 34],
    },
    Counter(u64),
    /// `nonce_tpm[..handle.nonce_len()]` is the nonce; the rest is zero.
    Session {
        handle: PolicySession,
        nonce_tpm: [u8; DIGEST],
    },
    Salted {
        handle: HmacSession,
        nonce_tpm: [u8; DIGEST],
    },
    /// `CreateEk`; the Name the TPM reports is not returned.
    Endorsement {
        handle: ObjectHandle,
        public: EkPublic,
    },
    /// `ReadEk`.
    EndorsementStored(EkPublic),
    Data {
        len: u8,
        bytes: [u8; MAX_NV_DATA],
    },
    Pcr {
        update_counter: u32,
        digest: [u8; DIGEST],
    },
    PcrBank {
        update_counter: u32,
        len: u8,
        digest: [u8; MAX_DIGEST],
    },
    NvPublicArea(NvPublicArea),
    /// The same command, for an index whose nameAlg is another one than SHA-256.
    NvOtherArea,
    /// `PolicyGetDigest`.
    PolicyDigest([u8; DIGEST]),
    /// `CreatePrimary`/`Load`: the transient handle and the object's name
    /// (nameAlg SHA-256 ‖ digest, returned unverified).
    Object {
        handle: ObjectHandle,
        name: [u8; 34],
    },
    /// `Sign`.
    Signature([u8; DIGEST]),
    /// `VerifySignature`.
    Verified(VerifiedTicket),
}
/// Decoded `NV_ReadPublic`. nameAlg is SHA-256 by construction; the name is
/// returned unverified (this codec has no hash), so a caller that relies on
/// it must recompute `nameAlg ‖ H(nvPublic)` itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvPublicArea {
    pub index: NvIndex,
    pub attributes: u32,
    pub size: u16,
    auth_policy: [u8; DIGEST],
    auth_policy_len: u8,
    pub name: [u8; 34],
}
impl NvPublicArea {
    /// TPM_NT field of the attributes (0 ordinary, 1 counter, ...).
    pub const fn nv_type(&self) -> u32 {
        (self.attributes >> 4) & 0xf
    }
    /// Empty or exactly 32 bytes.
    pub fn auth_policy(&self) -> &[u8] {
        &self.auth_policy[..usize::from(self.auth_policy_len)]
    }
}
/// The wire size is trusted only after bounding it against both the device
/// buffer and our private response arena. No output is exposed on error.
pub(crate) fn response_size(header: &[u8], device_size: usize) -> Result<usize, Error> {
    if header.len() != 10 {
        return Err(Error::Length);
    }
    let size = u32at(header, 2) as usize;
    if !(10..=MAX_RESPONSE).contains(&size) || size > device_size {
        return Err(Error::Length);
    }
    Ok(size)
}
pub(crate) fn validate(
    expect: Expectation,
    sessions: Tail,
    bytes: &[u8],
) -> Result<Response, Error> {
    if matches!(
        expect,
        Expectation::Secret
            | Expectation::Created { .. }
            | Expectation::Unsealed
            | Expectation::Random { .. }
            | Expectation::PakCreated
            | Expectation::EaoCreated
    ) {
        return Err(Error::Input);
    }
    let handles = usize::from(matches!(
        expect,
        Expectation::Object { .. } | Expectation::Endorsement { .. }
    ));
    let body = envelope_at(sessions, handles, bytes)?;
    parameters(expect, bytes, body)
}
/// Decode the response parameters `body` of the complete response `bytes`.
fn parameters(expect: Expectation, bytes: &[u8], body: &[u8]) -> Result<Response, Error> {
    match expect {
        Expectation::Empty | Expectation::SessionEmpty => {
            if !body.is_empty() {
                return Err(Error::Length);
            }
            Ok(Response::Empty)
        }
        Expectation::Secret
        | Expectation::Created { .. }
        | Expectation::Unsealed
        | Expectation::Random { .. }
        | Expectation::PakCreated
        | Expectation::EaoCreated => Err(Error::Input),
        Expectation::Signature => {
            let mut r = Reader::new(body);
            if r.u16()? != ALG_HMAC || r.u16()? != ALG_SHA256 {
                return Err(Error::Protocol);
            }
            let mut mac = [0; DIGEST];
            mac.copy_from_slice(r.take(DIGEST)?);
            r.end()?;
            Ok(Response::Signature(mac))
        }
        Expectation::Verified => {
            let mut r = Reader::new(body);
            if r.u16()? != ST_VERIFIED {
                return Err(Error::Protocol);
            }
            let hierarchy = u32at(r.take(4)?, 0);
            let d = r.tpm2b()?;
            r.end()?;
            if !(DIGEST..=MAX_DIGEST).contains(&d.len()) {
                return Err(Error::Protocol);
            }
            let mut digest = [0; MAX_DIGEST];
            digest[..d.len()].copy_from_slice(d);
            Ok(Response::Verified(VerifiedTicket {
                hierarchy,
                digest,
                len: d.len() as u8,
            }))
        }
        Expectation::Digest => {
            if body.len() != 2 + DIGEST || usize::from(u16at(body, 0)) != DIGEST {
                return Err(Error::Length);
            }
            let mut digest = [0; DIGEST];
            digest.copy_from_slice(&body[2..]);
            Ok(Response::PolicyDigest(digest))
        }
        Expectation::Object { primary } => {
            let handle = ObjectHandle::new(u32at(bytes, 10)).map_err(|_| Error::Protocol)?;
            let mut r = Reader::new(body);
            if primary {
                let public = r.tpm2b()?;
                if public.len() != SRK_PUBLIC
                    || public[..22] != SRK_HEAD
                    || u16at(public, 22) != DIGEST as u16
                    || u16at(public, 56) != DIGEST as u16
                {
                    return Err(Error::Protocol);
                }
                r.tpm2b()?;
                creation_tail(&mut r, DIGEST, RH_OWNER)?;
            }
            let name = r.tpm2b()?;
            r.end()?;
            if name.len() != 34 || u16at(name, 0) != ALG_SHA256 {
                return Err(Error::Protocol);
            }
            let mut out = [0; 34];
            out.copy_from_slice(name);
            Ok(Response::Object { handle, name: out })
        }
        Expectation::Endorsement { kind } => {
            let handle = ObjectHandle::new(u32at(bytes, 10)).map_err(|_| Error::Protocol)?;
            let mut r = Reader::new(body);
            let public = EkPublic::new(r.tpm2b()?)?;
            if public.kind != kind {
                return Err(Error::Protocol);
            }
            r.tpm2b()?;
            let hash = match kind {
                EkKind::P384 => EK_COORDINATE,
                EkKind::P384Sha256 | EkKind::Rsa2048 => DIGEST,
            };
            creation_tail(&mut r, hash, RH_ENDORSEMENT)?;
            r.tpm2b()?;
            r.end()?;
            Ok(Response::Endorsement { handle, public })
        }
        Expectation::EndorsementStored => Ok(Response::EndorsementStored(EkPublic::new(
            stored_public(body)?,
        )?)),
        Expectation::Salted => {
            if body.len() != 6 + DIGEST || u16at(body, 4) != DIGEST as u16 {
                return Err(Error::Length);
            }
            let handle = HmacSession::new(u32at(body, 0)).map_err(|_| Error::Protocol)?;
            let mut nonce_tpm = [0; DIGEST];
            nonce_tpm.copy_from_slice(&body[6..]);
            Ok(Response::Salted { handle, nonce_tpm })
        }
        Expectation::Counter => {
            if body.len() != 10 || u16at(body, 0) != 8 {
                return Err(Error::Length);
            }
            Ok(Response::Counter(u64::from_be_bytes(
                body[2..10].try_into().unwrap(),
            )))
        }
        Expectation::Properties { first, count } => {
            if body.len() < 9 || body[0] > 1 || u32at(body, 1) != 6 {
                return Err(Error::Protocol);
            }
            let actual = u32at(body, 5) as usize;
            if actual > usize::from(count)
                || actual > MAX_PROPERTIES
                || body.len() != 9 + actual * 8
                || (actual == 0 && body[0] != 0)
            {
                return Err(Error::Length);
            }
            let mut values = [Property::default(); MAX_PROPERTIES];
            let mut last = None;
            for (i, value) in values.iter_mut().enumerate().take(actual) {
                let p = u32at(body, 9 + i * 8);
                if p < first || p >= 0x300 || last.is_some_and(|v| p <= v) {
                    return Err(Error::Protocol);
                }
                *value = Property {
                    property: p,
                    value: u32at(body, 13 + i * 8),
                };
                last = Some(p);
            }
            Ok(Response::Properties {
                more: body[0] != 0,
                count: actual as u8,
                values,
            })
        }
        Expectation::Public { index } => {
            if body.len() != 52
                || u16at(body, 0) != 14
                || u32at(body, 2) != index.0
                || u16at(body, 6) != 0x000b
                || u32at(body, 8) & !0x2000_0000 != COUNTER_ATTRIBUTES
                || u16at(body, 12) != 0
                || u16at(body, 14) != 8
                || u16at(body, 16) != 34
                || u16at(body, 18) != 0x000b
            {
                return Err(Error::Protocol);
            }
            let mut name = [0; 34];
            name.copy_from_slice(&body[18..52]);
            Ok(Response::NvPublic {
                index,
                attributes: u32at(body, 8),
                name,
            })
        }
        Expectation::Session { nonce_len } => {
            let n = usize::from(nonce_len);
            if body.len() != 6 + n || u16at(body, 4) != u16::from(nonce_len) {
                return Err(Error::Length);
            }
            let handle =
                PolicySession::new(u32at(body, 0), nonce_len).map_err(|_| Error::Protocol)?;
            let mut nonce_tpm = [0; DIGEST];
            nonce_tpm[..n].copy_from_slice(&body[6..]);
            Ok(Response::Session { handle, nonce_tpm })
        }
        // Empty timeout, then the NULL ticket {TPM_ST_AUTH_SECRET, TPM_RH_NULL, empty digest}.
        Expectation::NullTicket => {
            if body != [0, 0, 0x80, 0x23, 0x40, 0, 0, 7, 0, 0] {
                return Err(Error::Protocol);
            }
            Ok(Response::Empty)
        }
        Expectation::Data { size } => {
            if body.len() != 2 + usize::from(size) || u16at(body, 0) != size {
                return Err(Error::Length);
            }
            let mut bytes = [0; MAX_NV_DATA];
            bytes[..usize::from(size)].copy_from_slice(&body[2..]);
            Ok(Response::Data {
                len: size as u8,
                bytes,
            })
        }
        Expectation::Pcr { pcr } => {
            if body.len() != 20 + DIGEST {
                return Err(Error::Length);
            }
            // An unallocated bank comes back as an empty selection: refuse it.
            if body[4..14] != selection(pcr, ALG_SHA256)
                || u32at(body, 14) != 1
                || u16at(body, 18) != DIGEST as u16
            {
                return Err(Error::Protocol);
            }
            let mut digest = [0; DIGEST];
            digest.copy_from_slice(&body[20..]);
            Ok(Response::Pcr {
                update_counter: u32at(body, 0),
                digest,
            })
        }
        Expectation::PcrPair { pcrs } => {
            if body.len() != 18 + 2 * (2 + DIGEST) {
                return Err(Error::Length);
            }
            if body[4..14] != selection_pair(pcrs)
                || u32at(body, 14) != 2
                || u16at(body, 18) != DIGEST as u16
                || u16at(body, 20 + DIGEST) != DIGEST as u16
            {
                return Err(Error::Protocol);
            }
            let mut digests = [[0; DIGEST]; 2];
            digests[0].copy_from_slice(&body[20..20 + DIGEST]);
            digests[1].copy_from_slice(&body[22 + DIGEST..]);
            Ok(Response::PcrPair(digests))
        }
        Expectation::Curve => {
            // `TPM_CAP_ECC_CURVES` and at most the one curve that was asked for.
            if body.len() < 9 || body[0] > 1 || u32at(body, 1) != 8 {
                return Err(Error::Protocol);
            }
            match (u32at(body, 5), body.len()) {
                // Nothing from P-384 on, so also nothing more.
                (0, 9) if body[0] == 0 => Ok(Response::Curve(false)),
                // The first curve from P-384 on.
                (1, 11) if u16at(body, 9) >= 4 => Ok(Response::Curve(u16at(body, 9) == 4)),
                _ => Err(Error::Protocol),
            }
        }
        Expectation::NvIndexPresent { index } => {
            if body.len() < 9 || body[0] > 1 || u32at(body, 1) != 1 {
                return Err(Error::Protocol);
            }
            match (u32at(body, 5), body.len()) {
                // Nothing at or after the index, so also nothing more.
                (0, 9) if body[0] == 0 => Ok(Response::NvIndexPresent(false)),
                // The first handle at or after the asked one.
                (1, 13) if u32at(body, 9) >= index.0 && body[9] == 0x01 => {
                    Ok(Response::NvIndexPresent(u32at(body, 9) == index.0))
                }
                _ => Err(Error::Protocol),
            }
        }
        Expectation::PcrBank { pcr, alg } => {
            let size = digest_size(alg)?;
            if body.len() != 20 + size {
                return Err(Error::Length);
            }
            if body[4..14] != selection(pcr, alg)
                || u32at(body, 14) != 1
                || usize::from(u16at(body, 18)) != size
            {
                return Err(Error::Protocol);
            }
            let mut digest = [0; MAX_DIGEST];
            digest[..size].copy_from_slice(&body[20..]);
            Ok(Response::PcrBank {
                update_counter: u32at(body, 0),
                len: size as u8,
                digest,
            })
        }
        Expectation::PublicArea { index } => {
            if body.len() < 16 {
                return Err(Error::Length);
            }
            let public = usize::from(u16at(body, 0));
            let policy = usize::from(u16at(body, 12));
            let other = match u16at(body, 6) {
                ALG_SHA1 => Some(20),
                ALG_SHA384 => Some(48),
                ALG_SHA512 => Some(64),
                _ => None,
            };
            if let Some(size) = other {
                let end = 2 + 14 + policy;
                if (policy != 0 && policy != size)
                    || public != 14 + policy
                    || body.len() != end + 4 + size
                    || u32at(body, 2) != index.0
                    || usize::from(u16at(body, end)) != 2 + size
                    || u16at(body, end + 2) != u16at(body, 6)
                {
                    return Err(Error::Protocol);
                }
                return Ok(Response::NvOtherArea);
            }
            if (policy != 0 && policy != DIGEST)
                || public != 14 + policy
                || body.len() != 2 + public + 2 + 34
            {
                return Err(Error::Length);
            }
            let name = &body[2 + public..];
            if u32at(body, 2) != index.0
                || u16at(body, 6) != ALG_SHA256
                || u16at(name, 0) != 34
                || u16at(name, 2) != ALG_SHA256
            {
                return Err(Error::Protocol);
            }
            let mut auth_policy = [0; DIGEST];
            auth_policy[..policy].copy_from_slice(&body[14..14 + policy]);
            let mut out = [0; 34];
            out.copy_from_slice(&name[2..]);
            Ok(Response::NvPublicArea(NvPublicArea {
                index,
                attributes: u32at(body, 8),
                size: u16at(body, 14 + policy),
                auth_policy,
                auth_policy_len: policy as u8,
                name: out,
            }))
        }
    }
}
/// A read whose response the TPM authenticates in a salted HMAC session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditedRead {
    /// `PCR_Read` of one PCR in the SHA-256 bank.
    Pcr { pcr: u8 },
    /// `NV_ReadPublic`.
    NvPublic { index: NvIndex },
    /// `NV_Read` of 1..=64 bytes at offset 0 with `authHandle` = the index
    /// (AUTHREAD, empty authValue).
    Nv { index: NvIndex, size: u16 },
    /// `GetCapability(TPM_CAP_ECC_CURVES)` for P-384 (Part 3, 30.2).
    P384,
}
/// What the response HMAC covers, plus the HMAC itself. This codec has no
/// crypto primitive, so the caller checks it. **Until then `parameters` are the
/// words of anyone on the bus**: take them from what the check returns, not from here.
pub struct Trailer<'a> {
    pub command_code: u32,
    pub parameters: &'a [u8],
    pub nonce_tpm: &'a [u8; DIGEST],
    pub attributes: u8,
    pub hmac: &'a [u8; DIGEST],
}
/// An encoded [`AuditedRead`]. Its response decodes only through
/// [`AuditedCommand::decode`], which demands the HMAC verdict.
pub struct AuditedCommand<'a> {
    bytes: &'a [u8],
    command_code: u32,
    expect: Expectation,
}
/// Encode `read` in `session`. `hmac` gets the command code, the number of
/// handles (each the index) and the parameters, and returns the command HMAC.
pub fn encode_audited<'a>(
    read: AuditedRead,
    session: HmacSession,
    nonce_caller: &[u8; DIGEST],
    hmac: impl FnOnce(u32, usize, &[u8]) -> [u8; DIGEST],
    out: &'a mut [u8],
) -> Result<AuditedCommand<'a>, Error> {
    let (command_code, index, handles, expect) = match read {
        AuditedRead::Pcr { pcr } => {
            check_pcr(pcr)?;
            (0x17e, 0, 0, Expectation::Pcr { pcr })
        }
        AuditedRead::NvPublic { index } => (0x169, index.0, 1, Expectation::PublicArea { index }),
        AuditedRead::Nv { index, size } => {
            if !(1..=MAX_NV_DATA as u16).contains(&size) {
                return Err(Error::Input);
            }
            (0x14e, index.0, 2, Expectation::Data { size })
        }
        AuditedRead::P384 => (0x17a, 0, 0, Expectation::Curve),
    };
    let mut parameters = [0; 12];
    let parameters: &[u8] = match read {
        AuditedRead::Pcr { pcr } => {
            parameters[..10].copy_from_slice(&selection(pcr, ALG_SHA256));
            &parameters[..10]
        }
        AuditedRead::NvPublic { .. } => &[],
        AuditedRead::Nv { size, .. } => {
            parameters[..2].copy_from_slice(&size.to_be_bytes());
            &parameters[..4]
        }
        AuditedRead::P384 => &[0, 0, 0, 8, 0, 0, 0, 4, 0, 0, 0, 1],
    };
    let len = 10 + 4 * handles + 4 + 73 + parameters.len();
    if out.len() < len {
        return Err(Error::Length);
    }
    let mut w = Writer {
        bytes: &mut out[..len],
        at: 0,
    };
    w.u16(SESSIONS);
    w.u32(len as u32);
    w.u32(command_code);
    for _ in 0..handles {
        w.u32(index);
    }
    w.u32(73);
    w.u32(session.0);
    w.tpm2b(nonce_caller);
    w.put(&[AUDIT_SESSION]);
    w.tpm2b(&hmac(command_code, handles, parameters));
    w.put(parameters);
    debug_assert_eq!(w.at, len);
    Ok(AuditedCommand {
        bytes: &out[..len],
        command_code,
        expect,
    })
}
impl AuditedCommand<'_> {
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
    /// Decode a complete response. Nothing is returned, and no parameter is
    /// interpreted, unless `verify` accepted the HMAC. A TPM error carries no
    /// session, so [`Error::Tpm`] is never authenticated.
    pub fn decode(
        &self,
        response: &[u8],
        verify: impl FnOnce(&Trailer<'_>) -> bool,
    ) -> Result<Response, Error> {
        let trailer = trailer(self.command_code, 0, AUDIT_SESSION, response)?;
        if !verify(&trailer) {
            return Err(Error::Unauthenticated);
        }
        parameters(self.expect, response, trailer.parameters)
    }
}
fn trailer(code: u32, handles: usize, sent: u8, response: &[u8]) -> Result<Trailer<'_>, Error> {
    let parameters = envelope_at(Tail::Hmac(sent), handles, response)?;
    let t: &[u8; HMAC_TRAILER] = response[response.len() - HMAC_TRAILER..]
        .try_into()
        .unwrap();
    Ok(Trailer {
        command_code: code,
        parameters,
        nonce_tpm: t[2..34].try_into().unwrap(),
        attributes: t[34],
        hmac: t[37..].try_into().unwrap(),
    })
}
/// The one session of a command whose HMAC the holder of the session key made.
pub struct Keyed<'a> {
    /// Handle of the HMAC or policy session.
    pub session: u32,
    pub attributes: u8,
    pub nonce_caller: &'a [u8; DIGEST],
    pub hmac: &'a [u8; DIGEST],
    /// With [`DECRYPT`]: the encrypted contents of the first parameter, which
    /// must have exactly the size of those that `request` has there.
    pub secret: Option<&'a [u8]>,
}
/// The size of a session area with one nonce and one HMAC of 32 bytes.
const KEYED_AREA: usize = 4 + 2 + DIGEST + 1 + 2 + DIGEST;
/// Number of handles of the commands that may run in a keyed session (Part 3).
/// At most the first of them needs an authorization, so one session suffices.
const fn keyed_handles(code: u32) -> Option<usize> {
    match code {
        // GetCapability, PCR_Read.
        0x17a | 0x17e => Some(0),
        // CreatePrimary, Create, Sign, Unseal, NV_DefineSpace, VerifySignature.
        0x131 | 0x153 | 0x15d | 0x15e | 0x12a | 0x177 => Some(1),
        // PolicySecret, NV_Read, NV_UndefineSpace.
        0x151 | 0x14e | 0x122 => Some(2),
        _ => None,
    }
}
/// Encode `request` with one session that has an HMAC (Part 1, 18.6 and 19.6)
/// instead of its password, or, for a read, instead of no session. Any
/// authValue inside `request` that is not the first parameter is dropped.
pub fn encode_keyed<'a>(
    request: Request<'_>,
    keyed: &Keyed<'_>,
    out: &'a mut [u8],
) -> Result<Command<'a>, Error> {
    let mut buffer = Zeroizing::new([0; MAX_COMMAND]);
    let plain = encode(request, &mut buffer[..])?;
    let (expect, mutating, from) = (plain.expect, plain.mutating, plain.bytes);
    let code = u32at(from, 6);
    let handles = keyed_handles(code).ok_or(Error::Input)?;
    let area = 10 + 4 * handles;
    let start = match u16at(from, 0) {
        SESSIONS => area + 4 + u32at(from, area) as usize,
        _ => area,
    };
    let parameters = from.get(start..).ok_or(Error::Length)?;
    let len = area + 4 + KEYED_AREA + parameters.len();
    if (keyed.attributes & DECRYPT != 0) != keyed.secret.is_some()
        || keyed.secret.is_some_and(|secret| {
            parameters.len() < 2 + secret.len() || usize::from(u16at(parameters, 0)) != secret.len()
        })
    {
        return Err(Error::Input);
    }
    if len > MAX_COMMAND || out.len() < len {
        return Err(Error::Length);
    }
    let mut w = Writer {
        bytes: &mut out[..len],
        at: 0,
    };
    w.u16(SESSIONS);
    w.u32(len as u32);
    w.put(&from[6..area]);
    w.u32(KEYED_AREA as u32);
    w.u32(keyed.session);
    w.tpm2b(keyed.nonce_caller);
    w.put(&[keyed.attributes]);
    w.tpm2b(keyed.hmac);
    match keyed.secret {
        Some(secret) => {
            w.tpm2b(secret);
            w.put(&parameters[2 + secret.len()..]);
        }
        None => w.put(parameters),
    }
    debug_assert_eq!(w.at, len);
    Ok(Command {
        bytes: &out[..len],
        expect,
        sessions: Tail::Hmac(keyed.attributes),
        mutating,
        raw: true,
    })
}
/// The parts of a command of [`encode_keyed`] that its cpHash covers besides
/// the Names, and its attributes.
pub struct KeyedCommand<'a> {
    pub code: u32,
    pub handles: &'a [u8],
    pub attributes: u8,
    pub parameters: &'a [u8],
}
impl<'a> KeyedCommand<'a> {
    pub fn new(command: &'a [u8]) -> Result<Self, Error> {
        if command.len() < 10
            || u16at(command, 0) != SESSIONS
            || u32at(command, 2) as usize != command.len()
        {
            return Err(Error::Length);
        }
        let code = u32at(command, 6);
        let area = 10 + 4 * keyed_handles(code).ok_or(Error::Input)?;
        let start = area + 4 + KEYED_AREA;
        if command.len() < start || u32at(command, area) as usize != KEYED_AREA {
            return Err(Error::Length);
        }
        Ok(Self {
            code,
            handles: &command[10..area],
            attributes: command[area + 4 + 4 + 2 + DIGEST],
            parameters: &command[start..],
        })
    }
    /// The parts of its success answer. Nothing in them is proved before the
    /// HMAC was checked.
    pub fn answer<'b>(&self, response: &'b [u8]) -> Result<Trailer<'b>, Error> {
        // Of these commands only CreatePrimary returns a handle.
        let handles = usize::from(self.code == 0x131);
        trailer(self.code, handles, self.attributes, response)
    }
}
/// nonceTPM, attributes and HMAC of one salted-session response.
const HMAC_TRAILER: usize = 2 + DIGEST + 1 + 2 + DIGEST;
/// Header, response code and authorization trailer; returns the parameters.
fn envelope(sessions: Tail, bytes: &[u8]) -> Result<&[u8], Error> {
    envelope_at(sessions, 0, bytes)
}
/// As [`envelope`] for a response with `handles` handles before the
/// parameters (read by the caller from offset 10).
fn envelope_at(sessions: Tail, handles: usize, bytes: &[u8]) -> Result<&[u8], Error> {
    if bytes.len() < 10 || bytes.len() > MAX_RESPONSE || u32at(bytes, 2) as usize != bytes.len() {
        return Err(Error::Length);
    }
    let tag = u16at(bytes, 0);
    let rc = u32at(bytes, 6);
    if rc != 0 {
        if tag != NO_SESSIONS || bytes.len() != 10 {
            return Err(Error::Protocol);
        }
        return Err(Error::Tpm(rc));
    }
    if tag
        != if sessions == Tail::None {
            NO_SESSIONS
        } else {
            SESSIONS
        }
    {
        return Err(Error::Protocol);
    }
    let trailer = match sessions {
        Tail::None => 0,
        Tail::Password => 5,
        Tail::Policy(n) => 5 + usize::from(n),
        Tail::Hmac(_) => HMAC_TRAILER,
    };
    let start = 10 + 4 * handles;
    let body = if trailer == 0 {
        if bytes.len() < start {
            return Err(Error::Length);
        }
        &bytes[start..]
    } else {
        if bytes.len() < start + 4 + trailer {
            return Err(Error::Length);
        }
        let parameters = u32at(bytes, start) as usize;
        let end = (start + 4).checked_add(parameters).ok_or(Error::Length)?;
        if end.checked_add(trailer) != Some(bytes.len()) {
            return Err(Error::Protocol);
        }
        let t = &bytes[end..];
        let ok = match sessions {
            // TPM_RS_PW responses have empty nonce/HMAC and continueSession=1.
            Tail::Password => t == [0, 0, 1, 0, 0],
            Tail::Policy(n) => u16at(t, 0) == u16::from(n) && t[2 + usize::from(n)..] == [0, 0, 0],
            Tail::Hmac(sent) => {
                u16at(t, 0) == DIGEST as u16
                    && t[34] & !AUDIT_EXCLUSIVE == sent & !AUDIT_EXCLUSIVE
                    && u16at(t, 35) == DIGEST as u16
            }
            Tail::None => false,
        };
        if !ok {
            return Err(Error::Protocol);
        }
        &bytes[start + 4..end]
    };
    Ok(body)
}

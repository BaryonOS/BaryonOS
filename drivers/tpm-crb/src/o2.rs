//! The kernel-composed O2 operations (ADR-O2-RECOVERY-20261210 item 7).
//!
//! A principal names one [`Op`] and supplies its data. The commands, their
//! order, every handle, the templates, the PCR selection and the range of the
//! epoch indices are fixed here, so no caller chooses a command code. An
//! [`Exchange`] only produces commands and takes answers: the kernel drives it over the CRB
//! transport, and `services/auth/examples/sign_in_swtpm.rs` over a disposable swtpm.
//!
//! [`Exchange::new`] uses password sessions: a virtual TPM under TEST only (item
//! 8). [`Exchange::keyed`] uses a session that is salted to the endorsement key,
//! whose key only the principal has. The exchange then asks it for every HMAC
//! ([`Exchange::question`], [`Exchange::answer`]): the principal sees each command
//! and each answer, and fills only fixed fields of it.
use crate::codec::{
    self, Auth, Command, EkHandle, EkKind, EkPlace, Error, HmacSession, Keyed, Name, NvIndex,
    ObjectHandle, Password, PolicySession, Request, Response, VerifiedTicket, AUDIT_SESSION,
    CONTINUE, DECRYPT, DIGEST, EAO_PUBLIC, EK_CURVE, EK_MODULUS, EK_POINT, ENCRYPT, MAX_PRIVATE,
    MAX_RESPONSE, MAX_SEALED, PAK_PUBLIC, SEALED_PUBLIC,
};
use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

/// The epoch counters, one for each account (condition C5): owner range,
/// directly after the indices of B03 REL-05 (0x0100_B300 to 0x0100_B31F). A
/// request names one by its number, 0 to [`EPOCHS`] - 1, in its last byte.
#[cfg(not(feature = "measure-index"))]
pub const EPOCH_FIRST: u32 = 0x0100_B320;
#[cfg(feature = "measure-index")]
pub const EPOCH_FIRST: u32 = MEASURE_FIRST;
/// The two indices of the TPM measurement: its stand-in for a counter, and its note. No product
/// makes them, and the installer refuses a TPM that still has one.
pub const MEASURE_FIRST: u32 = 0x0100_B3F0;
pub const MEASURE_NOTE: u32 = MEASURE_FIRST + EPOCHS as u32;
pub const EPOCHS: u8 = 8;
pub const REFERENCE: usize = 15;
/// A wrapped area on the wire: public area, u16 LE length, private area.
pub const fn wrapped(public: usize) -> usize {
    public + 2 + MAX_PRIVATE
}
const APPROVE_PAK: usize = DIGEST + 4;
const MARK_PAK: usize = DIGEST + MARK_STATE;
/// Account, trust-state sequence and digest of the trust state.
const MARK_STATE: usize = 2 * 8 + DIGEST;
const RENEW_STATE: usize = DIGEST + 4;
const RENEW_MACS: usize = RENEW_STATE + MARK_STATE;
const RENEW_PAK: usize = RENEW_MACS + 2 * DIGEST;
/// The stored signatures of a renewal are not there: nothing signed for this TPM yet.
const ADOPT_PAK: usize = RENEW_MACS;
const CHECK_PAK: usize = 4 + PHASES.len() * DIGEST;
const CHECK_ITEM: usize = CHECK_PAK + wrapped(PAK_PUBLIC);
const UNSEAL_PAK: usize = 4 * DIGEST + 8 + REFERENCE;
const UNSEAL_ITEM: usize = UNSEAL_PAK + wrapped(PAK_PUBLIC);
/// [`Op::Share`] is [`Op::Unseal`] with a longer reference.
const SHARE_PAK: usize = UNSEAL_PAK - REFERENCE + SHARE_ID;
const SHARE_ITEM: usize = SHARE_PAK + wrapped(PAK_PUBLIC);
/// Where the [`Change`] of an [`Op::Change`] is, after the fields of [`Op::Renew`]. Then come the id
/// of the share and the stored signature of its approval.
pub const CHANGE_AT: usize = RENEW_PAK;
const CHANGE_ID: usize = CHANGE_AT + 1;
const CHANGE_MAC: usize = CHANGE_ID + SHARE_ID;
const CHANGE_PAK: usize = CHANGE_MAC + DIGEST;
/// Only in an [`Op::Reapprove`], which has the fields of [`Op::Change`] before it: the PCR 7 that
/// the stored signatures name.
const REAPPROVE_PCR7: usize = CHANGE_PAK;
const REAPPROVE_PAK: usize = REAPPROVE_PCR7 + DIGEST;
/// Only in an [`Op::Replace`], which has the fields of [`Op::Change`] before it: the new PAK.
const REPLACE_PAK: usize = CHANGE_PAK + wrapped(PAK_PUBLIC);
pub const REQUEST_MAX: usize = Op::Replace.request_len();
const _: () = assert!(REQUEST_MAX >= Op::Share.request_len());
/// Names one share of the security keys: fresh random bytes, made with it.
pub const SHARE_ID: usize = 16;
const NAME: usize = 34;
pub const REPLY_MAX: usize = wrapped(SEALED_PUBLIC) + NAME;

/// An answer to a question: the start of the session (a point, or a salt under an RSA key)
/// and the first nonce, or a nonce, an HMAC and the encrypted sensitive area of an object to
/// create.
pub const ANSWER_MAX: usize = EK_MODULUS + DIGEST;
const _: () = assert!(ANSWER_MAX >= 2 * DIGEST + SENSITIVE + DIGEST);
/// `TPMS_SENSITIVE_CREATE`: a sized authValue of 32 bytes and sized data.
const SENSITIVE: usize = 2 + DIGEST + 2;
/// `TPM_PT_LOCKOUT_INTERVAL` (same table).
const LOCKOUT_INTERVAL: u32 = 0x210;

/// PCR 13 in a recovery start: `SHA-256(0³² ‖ SHA-256(EVENT_RECOVERY))`, the value of
/// `P_RECOVERY` in `update-core`. Never one of [`PHASES`].
pub const RECOVERY: [u8; DIGEST] = [
    0xcb, 0xaa, 0xe2, 0x2f, 0xe0, 0x88, 0x23, 0x17, 0xab, 0xaf, 0x46, 0x17, 0xc3, 0x7b, 0xc3, 0x16,
    0x26, 0x74, 0x49, 0xf9, 0x06, 0x00, 0x37, 0x2b, 0x3e, 0x2c, 0xcf, 0xa5, 0xed, 0x6a, 0xdc, 0x49,
];
/// The values of PCR 13 for which [`Op::Approve`] signs, always all of them: an
/// ordinary start, a trial start, and the rest of that start after the kernel ended
/// the window of the trial. `services/auth` compares them with `Branch::pcr13`.
pub const PHASES: [[u8; DIGEST]; 3] = [
    [
        0x6c, 0x3b, 0xbe, 0x55, 0xb4, 0xef, 0xb9, 0xb7, 0x5a, 0xd3, 0x47, 0xf6, 0xc2, 0xe1, 0xd1,
        0x4a, 0x23, 0x23, 0x5d, 0xfd, 0xa8, 0x02, 0x75, 0x99, 0x61, 0x4e, 0x8e, 0xf0, 0xfa, 0xae,
        0x57, 0xa2,
    ],
    [
        0x50, 0x1c, 0x19, 0x6a, 0xbc, 0x9e, 0x73, 0x2e, 0xc3, 0x47, 0x1e, 0xdd, 0x88, 0x26, 0x39,
        0xbf, 0x73, 0x68, 0xb1, 0x68, 0xfd, 0x55, 0x80, 0xb6, 0x75, 0x47, 0xf4, 0xdc, 0x1a, 0x36,
        0x96, 0xc0,
    ],
    [
        0x4d, 0x9a, 0xc8, 0x4b, 0x07, 0x9b, 0xcb, 0x32, 0x9d, 0xe2, 0xef, 0x44, 0x9e, 0x6d, 0x5f,
        0x43, 0x9f, 0x0e, 0x2a, 0x80, 0x05, 0x22, 0x77, 0xda, 0x16, 0x44, 0x17, 0xd2, 0x5a, 0x5f,
        0xb5, 0x0b,
    ],
];
/// `approvedPolicy` as the TPM computes it (Part 3, 23.7 and 23.9): PCR 7 and PCR 13,
/// while the epoch counter is at most `bound`.
fn approved(running: &Running, pcr13: &[u8; DIGEST], bound: u64) -> [u8; DIGEST] {
    const SELECTION: [u8; 10] = [0, 0, 0, 1, 0, 0x0b, 3, 0x80, 0x20, 0];
    // Offset 0 and `TPM_EO_UNSIGNED_LE`.
    const AT_MOST: [u8; 4] = [0, 0, 0, 9];
    let code = |code: u32| code.to_be_bytes();
    let state = sha256(&[
        &[0; DIGEST],
        &code(0x17f),
        &SELECTION,
        &sha256(&[&running.pcr7, pcr13]),
    ]);
    let operand = sha256(&[&bound.to_be_bytes(), &AT_MOST]);
    sha256(&[&state, &code(0x149), &operand, &running.name])
}
/// `aHash` of the approval for `pcr13` and this blob generation.
fn approval(running: &Running, pcr13: &[u8; DIGEST], bound: u64, generation: u32) -> [u8; DIGEST] {
    let policy = approved(running, pcr13, bound);
    sha256(&[&policy, b"baryon-o2-u", &generation.to_le_bytes()])
}
/// `aHash` of the approval of a share for `pcr13`.
fn share_approval(running: &Running, pcr13: &[u8; DIGEST], bound: u64, id: &[u8]) -> [u8; DIGEST] {
    sha256(&[&approved(running, pcr13, bound), SHARE_REFERENCE, id])
}
const SHARE_REFERENCE: &[u8; 11] = b"baryon-o2-k";
/// What the PAK signs for the mark of an account at `counter`.
fn mark(state: &[u8], counter: u64) -> [u8; DIGEST] {
    sha256(&[b"baryon-o2-mark-v1", state, &counter.to_le_bytes()])
}
/// [`Op::Renew`] has the PAK sign the digest of this first. It is neither an approval nor
/// a mark, and says only that the caller has the authValue of the loaded PAK.
const PROOF: &[u8] = b"baryon-o2-pak-proof-v1";
/// The Name of a public area.
fn name(public: &[u8]) -> [u8; NAME] {
    let mut name = [0; NAME];
    name[1] = 0x0B;
    name[2..].copy_from_slice(&sha256(&[public]));
    name
}
fn sha256(parts: &[&[u8]]) -> [u8; DIGEST] {
    let mut hash = Sha256::new();
    parts.iter().for_each(|part| hash.update(part));
    hash.finalize().into()
}

const PCRS: u32 = 1 << 7 | 1 << 13;
const CC_NV_WRITE: u32 = 0x137;
/// One `NV_Read` of the proof.
const READ: usize = codec::MAX_NV_DATA;
const CC_NV_INCREMENT: u32 = if cfg!(feature = "measure-index") {
    0x137 // NV_Write: only a counter can be incremented.
} else {
    0x134
};
/// A policy session without a key or a binding: its nonce protects nothing.
const NONCE: [u8; 16] = [0; 16];
/// Where `Present` is in the program of [`Op::MakeRoom`].
const MAKE_ROOM: usize = 8;
/// How often a command is sent again. The kernel waits before each: see `auth_tpm::AGAIN_TICKS`.
const RETRIES: u8 = 100;
/// The bit of a response code that names a parameter, a handle or a session.
const FORMAT_ONE: u32 = 1 << 7;

/// Request and reply are concatenations in the order given. Digests,
/// authValues, `U` and signatures (MACs of the PAK) have 32 bytes; integers are LE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    /// → PCR 7, PCR 13.
    Pcrs = 1,
    /// PAK authValue → wrapped PAK.
    CreatePak,
    /// EAO authValue → wrapped EAO.
    CreateEao,
    /// Write policy, epoch number → nothing. Replaces an index that an
    /// interrupted enrolment left; a TPM never starts a counter below an
    /// earlier one. It also removes the index of a complete enrolment: the
    /// caller must have established that no stored set names this number.
    DefineEpoch,
    /// EAO authValue, wrapped EAO, epoch number → nothing.
    EpochAdvance,
    /// Epoch number → counter u64, name of the index.
    EpochRead,
    /// Sealed-object authValue, authPolicy, `U` → wrapped sealed object, name
    /// of the SRK.
    Seal,
    /// PAK authValue, blob generation u32, wrapped PAK, epoch number → signature for each
    /// of [`PHASES`]. What the PAK signs is computed here, from PCR 7 and the epoch
    /// counter as they are now, so the caller cannot have another state or a later
    /// bound approved. Nothing is signed outside an ordinary start.
    Approve,
    /// Sealed-object authValue, approvedPolicy, aHash, signature, bound u64,
    /// policyRef, wrapped PAK, wrapped sealed object, epoch number → `U`.
    Unseal,
    /// PAK authValue, account u64, trust-state sequence u64, digest of the trust
    /// state, wrapped PAK, epoch number → signature for the mark at the counter of now.
    Mark,
    /// PAK authValue, blob generation u32, account u64, trust-state sequence u64, digest of
    /// the trust state, stored signature of the approval for `PHASES[0]`, stored signature
    /// of the mark, wrapped PAK, epoch number → signature for each of [`PHASES`] and for
    /// the mark, for the next generation and the next value of the epoch counter.
    ///
    /// Only in a recovery start. There nothing else proved the stored records, so the TPM
    /// first verifies both signatures, for PCR 7 and the counter as they are now. Before
    /// that, a signature that is discarded proves that the PAK is the one of the caller:
    /// it comes from the disk, and a foreign one verifies approvals of its own. The caller
    /// chooses neither the next generation nor the next counter.
    Renew,
    /// Blob generation u32, signature for each of [`PHASES`], wrapped PAK, wrapped sealed
    /// object, epoch number → nothing. Before a renewed or changed set is stored: the TPM loads its
    /// sealed object and verifies its approvals, for the next value of the epoch counter.
    /// It opens nothing. Only in a recovery start or an ordinary one.
    Check,
    /// Nothing → the seconds after which a TPM that is locked out takes one attempt again,
    /// u32. Nobody signs the answer, so it is for a text and never for a decision. Zero:
    /// the TPM counts no failures.
    Interval,
    /// authPolicy, `T` → wrapped share of the security keys, name of the SRK. This and the
    /// next two only as a keyed exchange: nothing of them passes the TPM interface in clear.
    SealShare,
    /// [`Self::Unseal`] of a share: 32 zeros for the authValue that it does not have, and its
    /// id in place of the policyRef → `T`. No person proved anything by that.
    Share,
    /// The fields of [`Self::Renew`] up to the stored signature of the mark, [`Change`] u8,
    /// id of the share, stored signature of its approval for `PHASES[0]`, wrapped PAK, epoch
    /// number → what [`Self::Renew`] gives, and the signature of the share for each of
    /// [`PHASES`], or zeros without a share. All for the next value of the epoch counter.
    ///
    /// Only in an ordinary start, in which [`Self::Renew`] never works. As there the TPM first
    /// proves the PAK and verifies what is stored, also of a share that stays. The caller
    /// chooses neither the next generation nor the next counter, and both objects are always
    /// approved together, so none stays behind. That the id of a new share is new is the word
    /// of the caller.
    Change,
    /// As [`Self::Renew`], but the stored signatures name another PCR 7 than that of now: the
    /// fields of [`Self::Change`] up to the wrapped PAK, that PCR 7, wrapped PAK, epoch number
    /// → what [`Self::Change`] gives, for PCR 7 as it is now.
    ///
    /// A false PCR 7 in the request has no signature that verifies. The new one is signed only
    /// when it is the one of [`Exchange::checked`], because the TPM cannot tell which start
    /// has it. Without a new password the sealed object and its generation stay. A share stays
    /// or is absent, never new: a recovery makes no keys. One that stays only in a keyed exchange.
    Reapprove = 17,
    /// For a new `U` (ADR-O2-RECOVERY-20261210 item 6). The fields of [`Self::Change`] up to
    /// the wrapped PAK, the new wrapped PAK, epoch number, authValue of the new PAK → what
    /// [`Self::Change`] gives, signed by the new PAK. The password object is always a new one,
    /// and so is a share; the stored signature of a share is not read.
    ///
    /// The old PAK proves itself and the TPM verifies what it signed, as in [`Self::Change`].
    /// Then it leaves the TPM, and only after that the new one is loaded. It signs only with a new
    /// PAK that the kernel saw made in this same start ([`Exchange::made`]).
    Replace = 18,
    /// PAK authValue, blob generation u32, account u64, trust-state sequence u64, digest of the
    /// trust state, wrapped PAK, epoch number → signature for each of [`PHASES`] and for the
    /// mark, for this generation and the next value of the epoch counter.
    ///
    /// For an account that exists and gets new keys in another TPM, in a recovery start. No
    /// stored signature says anything here, so it signs only with a PAK and for an epoch index
    /// that the kernel saw made in this same start ([`Exchange::made`]), and only for a PCR 7
    /// of [`Exchange::checked`]. No older set can be approved with it.
    Adopt = 19,
    /// Nothing → nothing. Makes room in a TPM without a registration: when the TPM says that one of
    /// the two records of [`Exchange::base`] is not there, or it is not what it must be, every
    /// epoch index goes (ADR-TPM-RECOVERY-PROOF-20270101, item 6). With both in place it removes
    /// nothing and succeeds too. An error of the TPM ends it where it is.
    ///
    /// Only in a recovery start with the PCR 7 of [`Exchange::checked`], and only as
    /// [`Exchange::new`]: the kernel reads for itself. Whoever can change those answers on the
    /// way can also remove the indices, because the owner password is empty.
    MakeRoom = 20,
    /// Nothing → nothing. Writes what [`Exchange::proof`] got in an index of its own and reads it
    /// back. The same conditions as [`Self::MakeRoom`]. An earlier proof goes first. The TPM
    /// itself checks that this is a recovery start with that PCR 7.
    Prove = 21,
}
/// A record that the loader keeps in the TPM.
#[derive(Clone, Copy)]
pub struct BaseRecord {
    pub index: NvIndex,
    /// Of its public area after it was written.
    pub name: [u8; NAME],
    /// Whether these bytes are such a record.
    pub valid: fn(&[u8; codec::MAX_NV_DATA]) -> bool,
}
pub const PROOF_LEN: usize = codec::MAX_NV_WRITE;
/// The index of [`Op::Prove`]; its size is [`PROOF_LEN`].
#[derive(Clone, Copy)]
pub struct ProofIndex {
    pub index: NvIndex,
    pub attributes: u32,
    pub policy: [u8; DIGEST],
    /// Of its public area after it was written.
    pub name: [u8; NAME],
}
/// What [`Op::Change`] changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// The password object gets the next generation.
    pub password: bool,
    pub share: Share,
}
/// The share after an [`Op::Change`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Share {
    /// There is none any more, or there was none.
    None = 0,
    /// The id names a new one. An earlier one ends.
    New = 1,
    /// The id names the present one.
    Kept = 2,
}
impl Change {
    pub const fn raw(self) -> u8 {
        (self.share as u8) << 1 | self.password as u8
    }
    fn from_raw(value: u8) -> Option<Self> {
        let share = [Share::None, Share::New, Share::Kept]
            .into_iter()
            .find(|share| *share as u8 == value >> 1)?;
        Some(Self {
            password: value & 1 == 1,
            share,
        })
    }
}
impl Op {
    pub fn from_raw(value: u64) -> Option<Self> {
        [
            Self::Pcrs,
            Self::CreatePak,
            Self::CreateEao,
            Self::DefineEpoch,
            Self::EpochAdvance,
            Self::EpochRead,
            Self::Seal,
            Self::Approve,
            Self::Unseal,
            Self::Mark,
            Self::Renew,
            Self::Check,
            Self::Interval,
            Self::Reapprove,
            Self::Adopt,
            Self::MakeRoom,
            Self::Prove,
            #[cfg(feature = "security-key")]
            Self::SealShare,
            #[cfg(feature = "security-key")]
            Self::Share,
            #[cfg(feature = "security-key")]
            Self::Change,
            #[cfg(feature = "security-key")]
            Self::Replace,
        ]
        .into_iter()
        .find(|op| *op as u64 == value)
    }
    pub const fn request_len(self) -> usize {
        match self {
            Self::Pcrs | Self::Interval | Self::MakeRoom | Self::Prove => 0,
            Self::EpochRead => 1,
            Self::CreatePak | Self::CreateEao => DIGEST,
            Self::DefineEpoch => DIGEST + 1,
            Self::EpochAdvance => DIGEST + wrapped(EAO_PUBLIC) + 1,
            Self::Seal => 3 * DIGEST,
            Self::Approve => APPROVE_PAK + wrapped(PAK_PUBLIC) + 1,
            Self::Mark => MARK_PAK + wrapped(PAK_PUBLIC) + 1,
            Self::Renew => RENEW_PAK + wrapped(PAK_PUBLIC) + 1,
            Self::Reapprove => REAPPROVE_PAK + wrapped(PAK_PUBLIC) + 1,
            Self::Adopt => ADOPT_PAK + wrapped(PAK_PUBLIC) + 1,
            Self::Check => CHECK_ITEM + wrapped(SEALED_PUBLIC) + 1,
            Self::Unseal => UNSEAL_ITEM + wrapped(SEALED_PUBLIC) + 1,
            Self::SealShare => 2 * DIGEST,
            Self::Share => SHARE_ITEM + wrapped(SEALED_PUBLIC) + 1,
            Self::Change => CHANGE_PAK + wrapped(PAK_PUBLIC) + 1,
            Self::Replace => REPLACE_PAK + wrapped(PAK_PUBLIC) + 1 + DIGEST,
        }
    }
    pub const fn reply_len(self) -> usize {
        match self {
            Self::DefineEpoch | Self::EpochAdvance | Self::Check | Self::MakeRoom | Self::Prove => {
                0
            }
            Self::Pcrs => 2 * DIGEST,
            Self::Interval => 4,
            Self::Mark => DIGEST,
            Self::Approve => PHASES.len() * DIGEST,
            Self::Renew | Self::Adopt => RENEWED * DIGEST,
            Self::CreatePak => wrapped(PAK_PUBLIC),
            Self::CreateEao => wrapped(EAO_PUBLIC),
            Self::EpochRead => 8 + NAME,
            Self::Seal | Self::SealShare => wrapped(SEALED_PUBLIC) + NAME,
            Self::Unseal | Self::Share => DIGEST,
            Self::Reapprove | Self::Change | Self::Replace => (RENEWED + PHASES.len()) * DIGEST,
        }
    }
    /// The part of the password request that a keyed request has: without the
    /// authValues and `U`, which never leave the principal in clear.
    pub const fn keyed_request(self) -> Range<usize> {
        match self {
            Self::Pcrs
            | Self::CreatePak
            | Self::CreateEao
            | Self::Interval
            | Self::MakeRoom
            | Self::Prove => 0..0,
            Self::DefineEpoch | Self::EpochRead | Self::Check => 0..self.request_len(),
            Self::Seal => DIGEST..2 * DIGEST,
            Self::SealShare => 0..DIGEST,
            Self::EpochAdvance
            | Self::Approve
            | Self::Unseal
            | Self::Mark
            | Self::Renew
            | Self::Reapprove
            | Self::Adopt
            | Self::Share
            | Self::Change => DIGEST..self.request_len(),
            Self::Replace => DIGEST..self.request_len() - DIGEST,
        }
    }
    /// Where a request that names an epoch index has its number.
    pub const fn number_at(self) -> usize {
        self.keyed_request().end - 1
    }
    /// The program in a session salted to the endorsement key.
    const fn keyed_program(self) -> &'static [Do] {
        match self {
            // `start` refuses them.
            Self::MakeRoom | Self::Prove => &[],
            Self::Pcrs => &[Do::Ek, Do::Start, Do::FlushEk, Do::PcrPair],
            // No session: whoever changes the answer changes a text.
            Self::Interval => &[Do::Interval],
            Self::EpochRead => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::EpochName,
                Do::EpochValue,
            ],
            Self::CreatePak => &[Do::Ek, Do::Start, Do::FlushEk, Do::Srk, Do::CreatePak],
            Self::CreateEao => &[Do::Ek, Do::Start, Do::FlushEk, Do::Srk, Do::CreateEao],
            Self::Seal => &[Do::Ek, Do::Start, Do::FlushEk, Do::Srk, Do::Seal],
            // Without an index `Present` skips the two steps after it.
            Self::DefineEpoch => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::Present,
                Do::EpochName,
                Do::Undefine,
                Do::Define,
            ],
            Self::EpochAdvance => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::Srk,
                Do::LoadEao,
                Do::Session,
                Do::Secret,
                Do::IncrementOnly,
                Do::Increment,
            ],
            Self::Approve => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::PcrPair,
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
            ],
            Self::Mark => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(0),
            ],
            Self::Renew => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::PcrPair,
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(PROVES),
                Do::Check(0),
                Do::Check(1),
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
                Do::Sign(3),
            ],
            Self::Adopt => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::PcrPair,
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
                Do::Sign(3),
            ],
            Self::Check => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::PcrPair,
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::LoadSealed,
                Do::Check(0),
                Do::Check(1),
                Do::Check(2),
            ],
            Self::Unseal => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::Srk,
                Do::LoadPak,
                Do::LoadSealed,
                Do::State,
                Do::Bound,
                Do::Verify,
                Do::Authorize,
                Do::AuthValue,
                Do::Unseal,
            ],
            Self::SealShare => &[Do::Ek, Do::Start, Do::FlushEk, Do::Srk, Do::SealShare],
            // `Unseal` without `AuthValue`.
            Self::Share => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::Srk,
                Do::LoadPak,
                Do::LoadSealed,
                Do::State,
                Do::Bound,
                Do::Verify,
                Do::Authorize,
                Do::Unseal,
            ],
            // `Renew` with the steps for the share, which `skips` leaves out without one.
            Self::Change | Self::Reapprove => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::PcrPair,
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(PROVES),
                Do::Check(0),
                Do::Check(1),
                Do::CheckShare,
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
                Do::Sign(3),
                Do::SignShare(0),
                Do::SignShare(1),
                Do::SignShare(2),
            ],
            // One PAK at a time: a TPM needs room for three objects only.
            Self::Replace => &[
                Do::Ek,
                Do::Start,
                Do::FlushEk,
                Do::PcrPair,
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(PROVES),
                Do::Check(0),
                Do::Check(1),
                Do::FlushPak,
                Do::LoadNewPak,
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
                Do::Sign(3),
                Do::SignShare(0),
                Do::SignShare(1),
                Do::SignShare(2),
            ],
        }
    }
    /// Session attributes of a step that the principal authorizes (Part 2, 8.4).
    const fn attributes(self, step: Do) -> Option<u8> {
        match step {
            // Without the session anyone on the bus could answer that a signature is right.
            Do::PcrPair | Do::EpochValue | Do::Present | Do::Check(_) | Do::CheckShare => {
                Some(AUDIT_SESSION)
            }
            Do::Srk
                if matches!(
                    self,
                    Self::CreatePak | Self::CreateEao | Self::Seal | Self::SealShare
                ) =>
            {
                Some(CONTINUE)
            }
            Do::CreatePak | Do::CreateEao | Do::Seal | Do::SealShare => Some(CONTINUE | DECRYPT),
            Do::Undefine | Do::Define | Do::Secret | Do::Sign(_) | Do::SignShare(_) => {
                Some(CONTINUE)
            }
            Do::Unseal => Some(CONTINUE | ENCRYPT),
            _ => None,
        }
    }
    const fn program(self) -> &'static [Do] {
        match self {
            Self::Pcrs => &[Do::Pcr(7), Do::Pcr(13)],
            Self::Interval => &[Do::Interval],
            // `start` refuses them.
            Self::SealShare | Self::Share | Self::Change | Self::Replace => &[],
            // The last three again for every number, see `take`.
            Self::MakeRoom => &[
                Do::Pcr(7),
                Do::Pcr(13),
                Do::BaseThere(0),
                Do::BaseName(0),
                Do::BaseValue(0),
                Do::BaseThere(1),
                Do::BaseName(1),
                Do::BaseValue(1),
                Do::Present,
                Do::Undefine,
                Do::Gone,
            ],
            Self::Prove => &[
                Do::Pcr(7),
                Do::Pcr(13),
                Do::ProofThere,
                Do::ProofUndefine,
                Do::ProofDefine,
                Do::Session,
                Do::State,
                Do::WriteOnly,
                Do::ProofWrite,
                Do::ProofName,
                Do::ProofValue(0),
                Do::ProofValue(1),
                Do::ProofValue(2),
            ],
            Self::CreatePak => &[Do::Srk, Do::CreatePak],
            Self::CreateEao => &[Do::Srk, Do::CreateEao],
            Self::DefineEpoch => &[Do::Undefine, Do::Define],
            Self::EpochAdvance => &[
                Do::Srk,
                Do::LoadEao,
                Do::Session,
                Do::Secret,
                Do::IncrementOnly,
                Do::Increment,
            ],
            Self::EpochRead => &[Do::EpochName, Do::EpochValue],
            Self::Seal => &[Do::Srk, Do::Seal],
            Self::Approve => &[
                Do::Pcr(7),
                Do::Pcr(13),
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
            ],
            Self::Mark => &[Do::EpochValue, Do::Srk, Do::LoadPak, Do::Sign(0)],
            Self::Renew | Self::Reapprove => &[
                Do::Pcr(7),
                Do::Pcr(13),
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(PROVES),
                Do::Check(0),
                Do::Check(1),
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
                Do::Sign(3),
            ],
            Self::Adopt => &[
                Do::Pcr(7),
                Do::Pcr(13),
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::Sign(0),
                Do::Sign(1),
                Do::Sign(2),
                Do::Sign(3),
            ],
            Self::Check => &[
                Do::Pcr(7),
                Do::Pcr(13),
                Do::EpochName,
                Do::EpochValue,
                Do::Srk,
                Do::LoadPak,
                Do::LoadSealed,
                Do::Check(0),
                Do::Check(1),
                Do::Check(2),
            ],
            Self::Unseal => &[
                Do::Srk,
                Do::LoadPak,
                Do::LoadSealed,
                Do::Session,
                Do::State,
                Do::Bound,
                Do::Verify,
                Do::Authorize,
                Do::Password,
                Do::Unseal,
            ],
        }
    }
}

#[derive(Clone, Copy)]
enum Do {
    Pcr(u8),
    Srk,
    CreatePak,
    CreateEao,
    Seal,
    SealShare,
    Undefine,
    Define,
    LoadPak,
    /// Of an [`Op::Replace`], after [`Self::FlushPak`].
    LoadNewPak,
    LoadEao,
    LoadSealed,
    Session,
    Secret,
    IncrementOnly,
    Increment,
    EpochName,
    EpochValue,
    /// Of the digest with this number.
    Sign(usize),
    /// The stored signature with this number, of the digest after those of the reply.
    Check(usize),
    /// The same two for the share of an [`Op::Change`].
    SignShare(usize),
    CheckShare,
    State,
    Bound,
    Verify,
    Authorize,
    Password,
    Unseal,
    Interval,
    /// Of the record with this number, in an [`Op::MakeRoom`].
    BaseThere(usize),
    BaseName(usize),
    BaseValue(usize),
    /// After `Undefine`: the index is not there.
    Gone,
    ProofThere,
    ProofUndefine,
    ProofDefine,
    WriteOnly,
    ProofWrite,
    ProofName,
    /// This part of [`READ`] bytes.
    ProofValue(usize),
    /// Only in a keyed program.
    Ek,
    Start,
    FlushEk,
    FlushPak,
    PcrPair,
    Present,
    AuthValue,
    /// Cleanup, after the program or a refusal.
    FlushSession,
    FlushSalted,
    FlushObject(usize),
}
impl Do {
    /// The answer is the only place where the new handle is named.
    const fn loads(self) -> bool {
        matches!(
            self,
            Self::Srk
                | Self::LoadPak
                | Self::LoadNewPak
                | Self::LoadEao
                | Self::LoadSealed
                | Self::Session
                | Self::Ek
                | Self::Start
        )
    }
    const fn cleans(self) -> bool {
        matches!(
            self,
            Self::FlushSession | Self::FlushSalted | Self::FlushObject(_)
        )
    }
    /// Contents of the first parameter that the principal encrypts.
    const fn secret(self) -> usize {
        match self {
            Self::CreatePak => SENSITIVE,
            Self::CreateEao => SENSITIVE + codec::EAO_DATA.len(),
            Self::Seal => SENSITIVE + DIGEST,
            Self::SealShare => SENSITIVE,
            _ => 0,
        }
    }
}

// No allocator: one at a time, on the stack of the caller.
#[allow(clippy::large_enum_variant)]
pub enum Answer<'a> {
    Decoded(Response),
    /// The raw response of a command for which [`Exchange::raw`] holds.
    Raw(&'a [u8]),
    /// The TPM executed nothing and returned this code.
    Refused(u32),
}

/// The signatures in the reply of [`Op::Renew`]: the approvals, then the mark.
const RENEWED: usize = PHASES.len() + 1;
const LOOK_HEAD: usize = 16;
/// The Name of an endorsement key: at most the algorithm and a SHA-512, and zeros.
pub const NAME_MAX: usize = 72;
/// Bytes of a [`Look`].
pub const LOOK: usize = LOOK_HEAD + NAME_MAX + MAX_RESPONSE + codec::MAX_COMMAND;

/// What the principal of a keyed exchange reads: a question, or the end without a command.
pub struct Look(pub [u8; LOOK]);
impl Look {
    pub const fn new() -> Self {
        Self([0; LOOK])
    }
    fn field(&self, length: usize, start: usize, most: usize) -> &[u8] {
        let length = usize::from(u16::from_le_bytes([self.0[length], self.0[length + 1]]));
        &self.0[start..start + length.min(most)]
    }
    /// Of the question; the answer has to name it.
    pub fn number(&self) -> u64 {
        self.0[..8]
            .iter()
            .rev()
            .fold(0, |number, byte| number << 8 | u64::from(*byte))
    }
    /// The enrolled Name of the endorsement key.
    pub fn name(&self) -> &[u8] {
        self.field(8, LOOK_HEAD, NAME_MAX)
    }
    /// The complete answers of the TPM since the last question, one after the other.
    pub fn heard(&self) -> &[u8] {
        self.field(10, LOOK_HEAD + NAME_MAX, MAX_RESPONSE)
    }
    /// The command to authorize; empty when the operation has ended.
    pub fn command(&self) -> &[u8] {
        self.field(12, LOOK_HEAD + NAME_MAX + MAX_RESPONSE, codec::MAX_COMMAND)
    }
}
impl Default for Look {
    fn default() -> Self {
        Self::new()
    }
}

/// The digest of [`PROOF`], after those of the two stored signatures.
const PROVES: usize = RENEWED + 2;

/// SRK, then the PAK or the EAO, then the sealed object: three transient
/// objects, the least that a TPM 2.0 must hold.
const SRK: usize = 0;
const KEY: usize = 1;
const ITEM: usize = 2;
/// The endorsement key is flushed before the first of them is loaded.
const EK: usize = 0;

/// The number of the next question. Unique over all exchanges, so an answer that
/// was made for one question fits no other. It is no secret.
static NUMBER: AtomicU64 = AtomicU64::new(1);

fn number() -> u64 {
    NUMBER.fetch_add(1, Ordering::Relaxed)
}

/// What the TPM said of the running state in an operation that signs.
struct Running {
    pcr7: [u8; DIGEST],
    pcr13: [u8; DIGEST],
    name: [u8; NAME],
    counter: u64,
}

/// What the kernel of a recovery start remembers of the operations of the sign-in service, so
/// that it signs and proves only for what it saw itself. Another holder, which is an instance of
/// the service between two locks, starts with nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Witness<H = ()> {
    holder: Option<H>,
    /// Of the last collected CreatePak, and optionally the epoch defined after it.
    made: Option<([u8; NAME], Option<u8>)>,
    /// What the last operation signed for, before the [`Op::Check`] of it.
    signed: Option<(u8, [u8; NAME])>,
    opened: Option<(u8, [u8; NAME])>,
    /// A start proves one account, whoever asks.
    proven: Option<(u8, [u8; NAME])>,
}
impl<H: Copy + PartialEq> Witness<H> {
    pub const fn new() -> Self {
        Self {
            holder: None,
            made: None,
            signed: None,
            opened: None,
            proven: None,
        }
    }
    fn forget(&mut self, holder: H) {
        *self = Self {
            holder: Some(holder),
            proven: self.proven,
            ..Self::new()
        };
    }
    /// Before an exchange starts, whatever becomes of it: what it replaces counts no longer, and
    /// a new PAK signs once.
    pub fn begins(&mut self, holder: H, exchange: &mut Exchange) {
        if self.holder != Some(holder) {
            self.forget(holder);
        }
        match exchange.op() {
            // The proof names a counter that would go.
            Op::MakeRoom if self.proven.is_some() => exchange.abort(),
            Op::CreatePak | Op::MakeRoom => self.forget(holder),
            // Also when it fails: the TPM can have written by then.
            Op::Prove => self.proven = self.proven.or(self.opened),
            Op::DefineEpoch => {
                if let Some((_, number)) = &mut self.made {
                    *number = None;
                }
            }
            Op::Replace | Op::Adopt | Op::Renew | Op::Reapprove => {
                (self.signed, self.opened) = (None, None);
                let made = self.made.take();
                if matches!(exchange.op(), Op::Replace | Op::Adopt) {
                    if let Some((pak, number)) = made {
                        exchange.made(pak, number);
                    }
                }
            }
            _ => {}
        }
    }
    /// When the service collects the result of an exchange, good or bad.
    pub fn ended(&mut self, exchange: &Exchange) {
        if let Some(pak) = exchange.pak() {
            self.made = Some((pak, None));
        }
        if let Some(number) = exchange.defined() {
            if let Some((_, epoch)) = &mut self.made {
                *epoch = Some(number);
            }
        }
        match (exchange.op(), exchange.account()) {
            (_, None) => {}
            (Op::Check, account) => self.opened = self.signed.filter(|_| self.signed == account),
            (_, account) => self.signed = account,
        }
    }
    /// The account that [`Op::Prove`] may name, after [`Self::begins`]: the number of its epoch index
    /// and the Name. After `Renew` and `Reapprove` the TPM verified the stored approval. After
    /// `Adopt` it is an account with keys of this start. That the recovery key opened it is then
    /// the word of the sign-in service, which alone holds that key.
    pub fn opened(&self) -> Option<(u8, [u8; NAME])> {
        self.opened
            .filter(|_| self.proven.is_none_or(|one| self.opened == Some(one)))
    }
}

/// Holds authValues and `U`; dropping it wipes them. Fill [`Self::request_mut`]
/// in place, then call [`Self::start`]: moving a filled value leaves a copy.
pub struct Exchange {
    op: Op,
    input: Zeroizing<[u8; REQUEST_MAX]>,
    reply: Zeroizing<[u8; REPLY_MAX]>,
    running: Running,
    /// See [`Self::checked`].
    checked: Option<[u8; DIGEST]>,
    /// See [`Self::made`].
    made: Option<([u8; NAME], Option<u8>)>,
    /// See [`Self::only_new`].
    only_new: bool,
    /// See [`Self::base`] and [`Self::proof`].
    base: Option<[BaseRecord; 2]>,
    proof: Option<ProofIndex>,
    /// The epoch number of an [`Op::MakeRoom`].
    room: u8,
    /// What the PAK signs or has signed.
    digests: [[u8; DIGEST]; PROVES + 1],
    /// The same for a share: of its stored approval, then for each of [`PHASES`].
    share: [[u8; DIGEST]; 1 + PHASES.len()],
    at: usize,
    /// Of every operation with a [`Change`]: 0 with a share that stays, 1 without `CheckShare`, 4 without any step
    /// for a share.
    skips: usize,
    /// policyRef of the share of an [`Op::Share`].
    reference: [u8; SHARE_REFERENCE.len() + SHARE_ID],
    objects: [Option<ObjectHandle>; 3],
    session: Option<PolicySession>,
    salted: Option<HmacSession>,
    keyed: bool,
    /// Of the current question, or else of the next one; 0 without questions.
    number: u64,
    /// The answer to the last question, as long as its command may be sent
    /// again. All zero in a command that is only shown.
    given: Option<Zeroizing<[u8; ANSWER_MAX]>>,
    /// The kind of the endorsement key.
    kind: EkKind,
    /// The digest of the enrolled RSA endorsement key, which the TPM has stored, and where it
    /// is looked for. Without it a P-384 key is made in each exchange.
    stored: Option<([u8; DIGEST], EkPlace)>,
    /// What the session starts from, before the first nonce in the first answer.
    salt: [u8; EK_MODULUS],
    /// The TPM's answers since the last question that the principal must see.
    heard: Zeroizing<[u8; MAX_RESPONSE]>,
    heard_len: usize,
    key: Option<Name>,
    ticket: Option<VerifiedTicket>,
    refused: Option<u32>,
    aborted: bool,
    discarded: bool,
    leaked: bool,
    retries: u8,
    /// Of the flushes, so that a program that used all its own costs no TPM.
    flush_retries: u8,
}

impl Exchange {
    pub fn new(op: Op) -> Self {
        Self {
            op,
            input: Zeroizing::new([0; REQUEST_MAX]),
            reply: Zeroizing::new([0; REPLY_MAX]),
            running: Running {
                pcr7: [0; DIGEST],
                pcr13: [0; DIGEST],
                name: [0; NAME],
                counter: 0,
            },
            checked: None,
            made: None,
            only_new: false,
            base: None,
            proof: None,
            room: 0,
            digests: [[0; DIGEST]; PROVES + 1],
            share: [[0; DIGEST]; 1 + PHASES.len()],
            skips: 0,
            reference: [0; SHARE_REFERENCE.len() + SHARE_ID],
            at: 0,
            objects: [None; 3],
            session: None,
            salted: None,
            keyed: false,
            number: 0,
            given: None,
            kind: EkKind::P384,
            stored: None,
            salt: [0; EK_MODULUS],
            heard: Zeroizing::new([0; MAX_RESPONSE]),
            heard_len: 0,
            key: None,
            ticket: None,
            refused: None,
            aborted: false,
            discarded: false,
            leaked: false,
            retries: RETRIES,
            flush_retries: RETRIES,
        }
    }
    /// An exchange in a session that is salted to the endorsement key with this Name. The
    /// principal compares the Name; here it only says which kind of key to use.
    pub fn keyed(op: Op, name: &[u8]) -> Self {
        let digest = name
            .strip_prefix(&codec::ALG_SHA256.to_be_bytes())
            .and_then(|rest| rest.split_first_chunk());
        let (kind, stored) = match digest {
            None => (EkKind::P384, None),
            Some((_, [EK_CURVE, ..])) => (EkKind::P384Sha256, None),
            Some((digest, _)) => (EkKind::Rsa2048, Some((*digest, EkPlace::Common))),
        };
        Self {
            keyed: true,
            kind,
            stored,
            number: number(),
            ..Self::new(op)
        }
    }
    /// The PCR 7 of this start, after the check of the loader that ADR-O2-RECOVERY describes
    /// (amendment of 1 January 2027). Without it, or when the TPM has another one, [`Op::Reapprove`] and [`Op::Adopt`] sign nothing.
    /// It comes from the loader and never from the caller of the operation.
    pub fn checked(&mut self, pcr7: [u8; DIGEST]) {
        self.checked = Some(pcr7);
    }
    /// The Name of the PAK that [`Op::CreatePak`] returned and the number that
    /// [`Op::DefineEpoch`] took, both in this start and for the same holder. Without them, or
    /// for others, [`Op::Adopt`] signs nothing. [`Op::Replace`] needs the Name alone. They come
    /// from the kernel and never from the caller of the operation.
    pub fn made(&mut self, pak: [u8; NAME], number: Option<u8>) {
        self.made = Some((pak, number));
    }
    /// The Name of the PAK that an [`Op::CreatePak`] in a session made, for the kernel to keep.
    pub fn new_pak(&self) -> Option<[u8; NAME]> {
        let (pak, _) = self.made.filter(|_| self.op == Op::CreatePak)?;
        self.outcome().is_ok().then_some(pak)
    }
    /// [`Op::DefineEpoch`] removes no index that is there: the exchange then ends, or the TPM
    /// refuses. For a recovery start, in which the index can be of an account on another disk.
    pub fn only_new(&mut self) {
        self.only_new = true;
    }
    /// The two records without which [`Op::MakeRoom`] removes the epoch indices.
    pub fn base(&mut self, records: [BaseRecord; 2]) {
        self.base = Some(records);
    }
    /// The index of [`Op::Prove`] and its content. All of it comes from the kernel.
    pub fn proof(&mut self, index: ProofIndex, bytes: &[u8; PROOF_LEN]) {
        self.proof = Some(index);
        self.input[..PROOF_LEN].copy_from_slice(bytes);
    }
    /// After an operation that signs or an [`Op::Check`] ended well: the epoch number that it
    /// named and the Name of that index.
    pub fn account(&self) -> Option<(u8, [u8; NAME])> {
        let signs = matches!(self.op, Op::Renew | Op::Reapprove | Op::Adopt | Op::Check);
        (signs && self.outcome().is_ok())
            .then(|| (self.input[self.op.number_at()], self.running.name))
    }
    /// After [`Op::CreatePak`] ended well: the Name of the PAK that it returned.
    pub fn pak(&self) -> Option<[u8; NAME]> {
        (self.op == Op::CreatePak && self.outcome().is_ok()).then_some(self.running.name)
    }
    /// After [`Op::DefineEpoch`] ended well: its number.
    pub fn defined(&self) -> Option<u8> {
        (self.op == Op::DefineEpoch && self.outcome().is_ok())
            .then(|| self.input[self.op.number_at()])
    }
    pub const fn op(&self) -> Op {
        self.op
    }

    /// The request, exactly [`Op::request_len`] bytes; in a keyed exchange
    /// without the authValues and `U`.
    pub fn request_mut(&mut self) -> &mut [u8] {
        let part = if self.keyed {
            self.op.keyed_request()
        } else {
            0..self.op.request_len()
        };
        &mut self.input[part]
    }

    fn attributes(&self, step: Do) -> Option<u8> {
        self.op.attributes(step).filter(|_| self.keyed)
    }

    /// Whether the principal needs the raw answer to `step`.
    fn hears(&self, step: Do) -> bool {
        self.keyed
            && (matches!(step, Do::Ek | Do::Start | Do::EpochName | Do::Interval)
                || self.attributes(step).is_some())
    }

    /// Whether the exchange waits for the principal. No command is under way
    /// then, so whoever ends it calls [`Self::abort`] at once.
    pub fn waiting(&self) -> bool {
        !self.discarded
            && self.given.is_none()
            && self.pending().is_some_and(|step| {
                self.keyed && (matches!(step, Do::Start) || self.attributes(step).is_some())
            })
    }

    /// What the principal must see while [`Self::waiting`]: the number that its
    /// answer has to name, the answers since
    /// its last question, one after the other, and the next command with zeros
    /// in the fields that it fills.
    #[allow(clippy::type_complexity)]
    pub fn question<'b>(
        &self,
        out: &'b mut [u8],
    ) -> Option<Result<(u64, &[u8], Command<'b>), Error>> {
        let step = self.pending().filter(|_| self.waiting())?;
        let command = self.encode(step, out);
        Some(command.map(|command| (self.number, &self.heard[..self.heard_len], command)))
    }

    /// Writes a question or the end of a keyed exchange as the principal reads it, see
    /// [`Look`]. `name`: the enrolled Name of the endorsement key, at most [`NAME_MAX`] bytes.
    /// An error when there is neither.
    pub fn look(&self, name: &[u8], out: &mut [u8; LOOK]) -> Result<(), Error> {
        out.fill(0);
        let (head, texts) = out.split_at_mut(LOOK_HEAD);
        let (names, texts) = texts.split_at_mut(NAME_MAX);
        let (heard_at, command_at) = texts.split_at_mut(MAX_RESPONSE);
        names
            .get_mut(..name.len())
            .ok_or(Error::Length)?
            .copy_from_slice(name);
        let (number, heard, command) = match self.question(command_at) {
            Some(question) => {
                let (number, heard, command) = question?;
                (number, heard, command.bytes().len())
            }
            // The two without a session have nothing to tell.
            None if self.keyed || matches!(self.op, Op::MakeRoom | Op::Prove) => {
                (0, self.outcome().map_err(|_| Error::Input)?, 0)
            }
            None => return Err(Error::Input),
        };
        heard_at[..heard.len()].copy_from_slice(heard);
        head[..8].copy_from_slice(&number.to_le_bytes());
        for (at, length) in [(8, name.len()), (10, heard.len()), (12, command)] {
            head[at..at + 2].copy_from_slice(&(length as u16).to_le_bytes());
        }
        Ok(())
    }

    /// The only size that [`Self::answer`] takes now; 0 without a question.
    pub fn answer_len(&self) -> usize {
        match self.pending().filter(|_| self.waiting()) {
            Some(Do::Start) => self.salt_len() + DIGEST,
            Some(step) => 2 * DIGEST + step.secret(),
            None => 0,
        }
    }

    const fn salt_len(&self) -> usize {
        match self.stored {
            Some(_) => EK_MODULUS,
            None => EK_POINT,
        }
    }

    fn given(&self) -> &[u8; ANSWER_MAX] {
        self.given.as_deref().unwrap_or(&[0; ANSWER_MAX])
    }

    /// Takes the principal's answer to question `number`. An answer to any other
    /// question than the open one is refused and changes nothing. Any other
    /// length aborts the exchange.
    pub fn answer(&mut self, number: u64, bytes: &[u8]) -> Result<(), Error> {
        if !self.waiting() || number != self.number {
            return Err(Error::Input);
        }
        if bytes.len() != self.answer_len() {
            self.abort();
            return Err(Error::Input);
        }
        let mut rest = bytes;
        if matches!(self.pending(), Some(Do::Start)) {
            let (salt, nonce) = bytes.split_at(self.salt_len());
            self.salt[..salt.len()].copy_from_slice(salt);
            rest = nonce;
        }
        self.given.insert(Zeroizing::new([0; ANSWER_MAX]))[..rest.len()].copy_from_slice(rest);
        self.number = self::number();
        self.heard.zeroize();
        self.heard_len = 0;
        Ok(())
    }

    /// Refuses an epoch number out of range, and a wrapped area with an
    /// impossible private length or with another public area than its template,
    /// before any TPM traffic.
    pub fn start(&mut self) -> Result<(), Error> {
        if !self.keyed
            && matches!(
                self.op,
                Op::SealShare | Op::Share | Op::Change | Op::Replace
            )
        {
            self.abort();
            return Err(Error::Input);
        }
        let ready = match self.op {
            _ if self.aborted => false,
            Op::MakeRoom => !self.keyed && self.base.is_some() && self.checked.is_some(),
            Op::Prove => !self.keyed && self.proof.is_some() && self.checked.is_some(),
            _ => true,
        };
        if !ready {
            self.abort();
            return Err(Error::Input);
        }
        if matches!(
            self.op,
            Op::DefineEpoch
                | Op::EpochAdvance
                | Op::EpochRead
                | Op::Approve
                | Op::Unseal
                | Op::Mark
                | Op::Renew
                | Op::Reapprove
                | Op::Adopt
                | Op::Check
                | Op::Share
                | Op::Change
                | Op::Replace
        ) {
            self.epoch()?;
        }
        if self.only_new && !self.keyed && self.op == Op::DefineEpoch {
            // Past `Undefine`: the TPM refuses to define one that is there.
            self.at = 1;
        }
        match self.op {
            Op::EpochAdvance => codec::check_eao_public(self.area::<EAO_PUBLIC>(DIGEST)?.0),
            Op::Approve => codec::check_pak_public(self.area::<PAK_PUBLIC>(APPROVE_PAK)?.0),
            Op::Mark => codec::check_pak_public(self.area::<PAK_PUBLIC>(MARK_PAK)?.0),
            Op::Renew => codec::check_pak_public(self.area::<PAK_PUBLIC>(RENEW_PAK)?.0),
            Op::Adopt => codec::check_pak_public(self.area::<PAK_PUBLIC>(ADOPT_PAK)?.0),
            Op::Check => {
                codec::check_pak_public(self.area::<PAK_PUBLIC>(CHECK_PAK)?.0)?;
                codec::check_sealed_public(
                    self.area::<SEALED_PUBLIC>(CHECK_ITEM)?.0,
                    codec::SEALED_ATTRIBUTES,
                )
            }
            Op::Unseal => {
                codec::check_pak_public(self.area::<PAK_PUBLIC>(UNSEAL_PAK)?.0)?;
                codec::check_sealed_public(
                    self.area::<SEALED_PUBLIC>(UNSEAL_ITEM)?.0,
                    codec::SEALED_ATTRIBUTES,
                )
            }
            Op::Share => {
                let (fixed, id) = self.reference.split_at_mut(SHARE_REFERENCE.len());
                fixed.copy_from_slice(SHARE_REFERENCE);
                id.copy_from_slice(&self.input[4 * DIGEST + 8..SHARE_PAK]);
                codec::check_pak_public(self.area::<PAK_PUBLIC>(SHARE_PAK)?.0)?;
                codec::check_sealed_public(
                    self.area::<SEALED_PUBLIC>(SHARE_ITEM)?.0,
                    codec::SHARE_ATTRIBUTES,
                )
            }
            Op::Reapprove => {
                match self.change()?.share {
                    Share::None => self.skips = 1 + PHASES.len(),
                    Share::Kept if self.keyed => {}
                    _ => return Err(Error::Input),
                }
                codec::check_pak_public(self.area::<PAK_PUBLIC>(REAPPROVE_PAK)?.0)
            }
            Op::Change | Op::Replace => {
                let change = self.change()?;
                if self.op == Op::Replace {
                    if !change.password || change.share == Share::Kept {
                        return Err(Error::Input);
                    }
                    codec::check_pak_public(self.area::<PAK_PUBLIC>(REPLACE_PAK)?.0)?;
                }
                self.skips = match change.share {
                    Share::None => 1 + PHASES.len(),
                    Share::New => 1,
                    Share::Kept => 0,
                };
                codec::check_pak_public(self.area::<PAK_PUBLIC>(CHANGE_PAK)?.0)
            }
            _ => Ok(()),
        }
    }

    /// The command to send now; `None` when the exchange has ended and no
    /// handle is left in the TPM. `out` then holds authValues and `U`, and so
    /// does the response to it: the caller must erase both buffers. After an
    /// error the caller calls [`Self::abort`] and goes on, or objects stay loaded.
    pub fn command<'b>(&self, out: &'b mut [u8]) -> Option<Result<Command<'b>, Error>> {
        let step = self.pending()?;
        if self.discarded && !self.aborted || self.waiting() {
            // The request is gone: only the flushes after an abort are left. Or
            // the principal did not authorize this command yet.
            return Some(Err(Error::Input));
        }
        Some(self.encode(step, out))
    }

    fn encode<'b>(&self, step: Do, out: &'b mut [u8]) -> Result<Command<'b>, Error> {
        let request = self.request(step)?;
        let Some(attributes) = self.attributes(step) else {
            let command = codec::encode(request, out)?;
            return Ok(if self.hears(step) {
                command.keep_raw()
            } else {
                command
            });
        };
        let session = match step {
            Do::Unseal => self.session.map(PolicySession::raw),
            _ => self.salted.map(HmacSession::raw),
        };
        let (nonce_caller, rest) = self.given().split_first_chunk().ok_or(Error::Length)?;
        let (hmac, secret) = rest.split_first_chunk().ok_or(Error::Length)?;
        let keyed = Keyed {
            session: session.ok_or(Error::Input)?,
            attributes,
            nonce_caller,
            hmac,
            secret: (attributes & DECRYPT != 0).then_some(&secret[..step.secret()]),
        };
        codec::encode_keyed(request, &keyed, out)
    }

    /// Whether the answer to the current command must be taken raw.
    pub fn raw(&self) -> bool {
        self.pending().is_some_and(|step| {
            self.hears(step)
                || matches!(step, Do::CreatePak | Do::CreateEao | Do::Seal | Do::Unseal)
        })
    }

    /// Whether the answer to the current command names a new handle. Without
    /// that answer nothing can flush it: the caller gives the TPM up.
    pub fn loading(&self) -> bool {
        self.pending().is_some_and(|step| self.loads(step))
    }

    /// A stored endorsement key is only read.
    fn loads(&self, step: Do) -> bool {
        step.loads() && !(matches!(step, Do::Ek) && self.stored.is_some())
    }

    /// Whether an object or session can stay loaded that this exchange cannot
    /// flush. The caller then gives the TPM up, so that it cannot fill up.
    pub const fn leaked(&self) -> bool {
        self.leaked
    }

    /// Takes the answer to the current command. An error is a protocol fault
    /// of the TPM or the driver, never a refusal. It aborts the exchange.
    pub fn accept(&mut self, answer: Answer) -> Result<(), Error> {
        let step = self.pending();
        let accepted = self.advance(answer);
        if accepted.is_err() {
            self.leaked |= step.is_some_and(|step| self.loads(step));
            // A flush with an unusable answer is not sent again, so the exchange always ends.
            if let Some(step) = step.filter(|step| step.cleans()) {
                self.forget(step);
                self.leaked = true;
            }
        }
        if accepted.is_err() || self.discarded {
            self.abort();
        }
        accepted
    }

    /// Gives up the program: after a command without a readable answer, or
    /// when [`Self::command`] returned an error. `command` then yields only
    /// the flushes of what is loaded; a flush that the TPM already carried
    /// out is refused and dropped.
    pub fn abort(&mut self) {
        self.aborted = true;
        self.wipe();
    }

    /// The program is over: only flushes are left, or nothing. The result then stands,
    /// also a refusal that the TPM counted, so a stop that can wait should not
    /// [`Self::abort`] it away.
    pub fn ended(&self) -> bool {
        self.pending().is_none_or(Do::cleans)
    }

    /// Nobody waits for the reply any more: wipes request and reply at once,
    /// also while a command is under way. Its answer is still due, but only a
    /// handle in it is kept. A question has no command under way, so it aborts.
    pub fn discard(&mut self) {
        if self.waiting() {
            self.abort();
        }
        if !self.discarded {
            self.discarded = true;
            self.wipe();
        }
    }

    fn wipe(&mut self) {
        self.input.zeroize();
        self.reply.zeroize();
        self.given = None;
        self.heard.zeroize();
        self.heard_len = 0;
        self.key = None;
        self.ticket = None;
    }

    fn advance(&mut self, answer: Answer) -> Result<(), Error> {
        let step = self.pending().ok_or(Error::Input)?;
        if matches!(step, Do::Ek) && self.elsewhere(&answer) {
            return Ok(());
        }
        let retries = match step {
            step if step.cleans() => &mut self.flush_retries,
            _ => &mut self.retries,
        };
        match answer {
            Answer::Refused(rc) if codec::did_nothing(rc) && *retries > 0 => *retries -= 1,
            Answer::Refused(rc) => match step {
                // No index to replace is the normal case. If the TPM refused
                // for another reason, the definition that follows fails.
                Do::Undefine if self.op == Op::DefineEpoch && !self.keyed => self.at += 1,
                // The result of the program stands. Only a format-one code is
                // about the handle and says that nothing is loaded there.
                step if step.cleans() => {
                    self.forget(step);
                    self.leaked |= rc & FORMAT_ONE == 0;
                }
                _ => self.refused = Some(rc),
            },
            answer => {
                self.take(step, answer)?;
                match step {
                    step if step.cleans() => self.forget(step),
                    _ => self.at += 1,
                }
                self.skip();
                self.given = None;
            }
        }
        Ok(())
    }

    /// Whether the enrolled key is not at the place that `Do::Ek` read, and there is another
    /// place to look for it.
    fn elsewhere(&mut self, answer: &Answer) -> bool {
        let Some((digest, place @ EkPlace::Common)) = &mut self.stored else {
            return false;
        };
        let here = match answer {
            Answer::Refused(rc) => codec::did_nothing(*rc),
            Answer::Raw(bytes) => bytes
                .get(12..12 + codec::EK_RSA_PUBLIC)
                .is_some_and(|area| sha256(&[area]) == *digest),
            Answer::Decoded(_) => true,
        };
        if !here {
            *place = EkPlace::Own;
        }
        !here
    }

    /// The reply after a successful end, in a keyed exchange the raw answers
    /// since the last question; otherwise the response code of the
    /// refused command, or `None` for an exchange that was aborted or has not
    /// ended.
    pub fn outcome(&self) -> Result<&[u8], Option<u32>> {
        if self.aborted || self.refused.is_some() || self.pending().is_some() {
            return Err(self.refused.filter(|_| !self.aborted));
        }
        if self.keyed {
            return Ok(&self.heard[..self.heard_len]);
        }
        Ok(&self.reply[..self.op.reply_len()])
    }

    fn pending(&self) -> Option<Do> {
        let program = if self.keyed {
            self.op.keyed_program()
        } else {
            self.op.program()
        };
        if !self.aborted && self.refused.is_none() && self.at < program.len() {
            return Some(program[self.at]);
        }
        if self.session.is_some() {
            return Some(Do::FlushSession);
        }
        if self.salted.is_some() {
            return Some(Do::FlushSalted);
        }
        let object = self.objects.iter().position(Option::is_some)?;
        Some(Do::FlushObject(object))
    }

    /// Past the steps of [`Op::Change`] for a share that is new, or that there is not.
    fn skip(&mut self) {
        while !self.aborted
            && match self.pending() {
                Some(Do::CheckShare) => self.skips > 0,
                Some(Do::SignShare(_)) => self.skips > 1,
                _ => false,
            }
        {
            self.at += 1;
        }
    }

    fn change(&self) -> Result<Change, Error> {
        Change::from_raw(self.input[CHANGE_AT]).ok_or(Error::Input)
    }

    fn forget(&mut self, step: Do) {
        match step {
            Do::FlushObject(object) => self.objects[object] = None,
            Do::FlushSalted => self.salted = None,
            _ => self.session = None,
        }
    }

    fn array<const N: usize>(&self, at: usize) -> &[u8; N] {
        self.input[at..at + N].try_into().expect("fixed layout")
    }

    fn area<const P: usize>(&self, at: usize) -> Result<(&[u8; P], &[u8]), Error> {
        let len = usize::from(u16::from_le_bytes(*self.array(at + P)));
        if len == 0 || len > MAX_PRIVATE {
            return Err(Error::Input);
        }
        Ok((self.array(at), &self.input[at + P + 2..][..len]))
    }

    /// The epoch index that the last byte of the request names.
    fn epoch(&self) -> Result<NvIndex, Error> {
        let number = match self.op {
            Op::MakeRoom => self.room,
            op => self.input[op.number_at()],
        };
        match number {
            number @ 0..EPOCHS => NvIndex::new(EPOCH_FIRST + u32::from(number)),
            _ => Err(Error::Input),
        }
    }

    /// Whether the PAK that signs, and for an [`Op::Adopt`] the number, are those of
    /// [`Self::made`]. The Name comes from the request: nobody signs the one that the TPM gives
    /// for a loaded object, and the TPM loads no other area.
    fn made_here(&self) -> bool {
        let at = match self.op {
            Op::Adopt => ADOPT_PAK,
            _ => REPLACE_PAK,
        };
        let pak = pak_name(self.array(at));
        self.made.is_some_and(|(made, number)| {
            made == pak && (self.op != Op::Adopt || number == Some(self.input[self.op.number_at()]))
        })
    }

    fn record(&self, number: usize) -> Result<&BaseRecord, Error> {
        self.base
            .as_ref()
            .map(|base| &base[number])
            .ok_or(Error::Input)
    }

    fn proof_index(&self) -> Result<&ProofIndex, Error> {
        self.proof.as_ref().ok_or(Error::Input)
    }

    /// Where the part of the proof with this number is.
    fn proof_part(part: usize) -> Range<usize> {
        part * READ..PROOF_LEN.min((part + 1) * READ)
    }

    fn object(&self, object: usize) -> Result<ObjectHandle, Error> {
        self.objects[object].ok_or(Error::Input)
    }

    fn request(&self, step: Do) -> Result<Request<'_>, Error> {
        let empty = Password::new(&[])?;
        let first = self.array::<DIGEST>(0);
        let parent = || self.object(SRK);
        let session = || self.session.ok_or(Error::Input);
        Ok(match step {
            Do::Pcr(pcr) => Request::PcrRead { pcr },
            Do::Srk => Request::CreateSrk { owner_auth: empty },
            Do::CreatePak => Request::CreatePak {
                parent: parent()?,
                auth_value: Password::new(first)?,
            },
            Do::CreateEao => Request::CreateEao {
                parent: parent()?,
                auth_value: Password::new(first)?,
            },
            Do::Seal => Request::CreateSealed {
                parent: parent()?,
                auth_value: first,
                auth_policy: self.array(DIGEST),
                data: self.array::<DIGEST>(2 * DIGEST),
            },
            Do::SealShare => Request::CreateShare {
                parent: parent()?,
                auth_policy: first,
                data: self.array(DIGEST),
            },
            Do::Undefine => Request::NvUndefineSpace {
                index: self.epoch()?,
                owner_auth: empty,
            },
            Do::Define => Request::NvDefineEpoch {
                index: self.epoch()?,
                auth_policy: first,
            },
            Do::LoadPak | Do::LoadNewPak => {
                let at = match self.op {
                    Op::Replace if matches!(step, Do::LoadNewPak) => REPLACE_PAK,
                    Op::Approve => APPROVE_PAK,
                    Op::Mark => MARK_PAK,
                    Op::Renew => RENEW_PAK,
                    Op::Reapprove => REAPPROVE_PAK,
                    Op::Adopt => ADOPT_PAK,
                    Op::Check => CHECK_PAK,
                    Op::Share => SHARE_PAK,
                    Op::Change | Op::Replace => CHANGE_PAK,
                    _ => UNSEAL_PAK,
                };
                let (public, private) = self.area(at)?;
                Request::LoadPak {
                    parent: parent()?,
                    private,
                    public,
                }
            }
            Do::LoadEao => {
                let (public, private) = self.area(DIGEST)?;
                Request::LoadEao {
                    parent: parent()?,
                    private,
                    public,
                }
            }
            Do::LoadSealed => {
                let (public, private) = self.area(match self.op {
                    Op::Check => CHECK_ITEM,
                    Op::Share => SHARE_ITEM,
                    _ => UNSEAL_ITEM,
                })?;
                Request::LoadSealed {
                    parent: parent()?,
                    private,
                    public,
                }
            }
            Do::Session => Request::StartPolicySession {
                nonce_caller: &NONCE,
            },
            Do::Secret => Request::PolicySecretObject {
                session: session()?,
                key: self.object(KEY)?,
                auth: Password::new(first)?,
            },
            Do::IncrementOnly => Request::PolicyCommandCode {
                session: session()?,
                code: CC_NV_INCREMENT,
            },
            #[cfg(feature = "measure-index")]
            Do::Increment => Request::NvWrite {
                index: self.epoch()?,
                auth: Auth::Policy(session()?),
                data: &[0, 0, 0, 0, 0, 0, 0, 1],
                offset: 0,
            },
            #[cfg(not(feature = "measure-index"))]
            Do::Increment => Request::NvIncrement {
                index: self.epoch()?,
                auth: Auth::Policy(session()?),
            },
            Do::EpochName => Request::NvReadPublicArea {
                index: self.epoch()?,
            },
            Do::EpochValue => Request::NvReadCounter {
                index: self.epoch()?,
                auth: empty,
            },
            Do::Sign(at) => Request::Sign {
                key: self.object(KEY)?,
                auth: Password::new(first)?,
                digest: &self.digests[at],
            },
            Do::Check(at) => Request::VerifySignature {
                key: self.object(KEY)?,
                digest: &self.digests[RENEWED + at],
                signature: self.array(match self.op {
                    Op::Check => 4 + at * DIGEST,
                    _ => RENEW_MACS + at * DIGEST,
                }),
            },
            Do::SignShare(at) => Request::Sign {
                key: self.object(KEY)?,
                auth: Password::new(first)?,
                digest: &self.share[1 + at],
            },
            Do::CheckShare => Request::VerifySignature {
                key: self.object(KEY)?,
                digest: &self.share[0],
                signature: self.array(CHANGE_MAC),
            },
            Do::State => Request::PolicyPcrSet {
                session: session()?,
                pcrs: PCRS,
                digest: None,
            },
            Do::Bound => Request::PolicyNvCounterAtMost {
                session: session()?,
                index: self.epoch()?,
                bound: u64::from_le_bytes(*self.array(4 * DIGEST)),
            },
            Do::Verify => Request::VerifySignature {
                key: self.object(KEY)?,
                digest: self.array(2 * DIGEST),
                signature: self.array(3 * DIGEST),
            },
            Do::Authorize => Request::PolicyAuthorize {
                session: session()?,
                approved_policy: self.array(DIGEST),
                policy_ref: match self.op {
                    Op::Share => &self.reference[..],
                    _ => self.array::<REFERENCE>(4 * DIGEST + 8),
                },
                key_sign: self.key.as_ref().ok_or(Error::Input)?,
                ticket: self.ticket.as_ref().ok_or(Error::Input)?,
            },
            Do::Password => Request::PolicyPassword {
                session: session()?,
            },
            Do::Unseal => Request::Unseal {
                item: self.object(ITEM)?,
                session: session()?,
                auth_value: first,
            },
            Do::Ek => match self.stored {
                Some((_, place)) => Request::ReadEk { place },
                None => Request::CreateEk { kind: self.kind },
            },
            Do::Start => Request::StartKeyedSession {
                key: match self.stored {
                    Some((_, place)) => EkHandle::Stored(place),
                    None => EkHandle::Loaded(self.object(EK)?),
                },
                secret: &self.salt[..self.salt_len()],
                nonce_caller: self.given().first_chunk().ok_or(Error::Length)?,
                policy: matches!(self.op, Op::Unseal | Op::Share),
            },
            Do::FlushEk => Request::FlushObject {
                handle: self.object(EK)?,
            },
            Do::FlushPak => Request::FlushObject {
                handle: self.object(KEY)?,
            },
            Do::PcrPair => Request::PcrReadPair { pcrs: [7, 13] },
            Do::Interval => Request::Properties {
                first: LOCKOUT_INTERVAL,
                count: 1,
            },
            Do::Present => Request::NvIndexPresent {
                index: self.epoch()?,
            },
            Do::AuthValue => Request::PolicyAuthValue {
                session: session()?,
            },
            Do::Gone => Request::NvIndexPresent {
                index: self.epoch()?,
            },
            Do::BaseThere(at) => Request::NvIndexPresent {
                index: self.record(at)?.index,
            },
            Do::BaseName(at) => Request::NvReadPublicArea {
                index: self.record(at)?.index,
            },
            Do::BaseValue(at) => Request::NvRead {
                index: self.record(at)?.index,
                auth: empty,
                size: codec::MAX_NV_DATA as u16,
                offset: 0,
            },
            Do::ProofThere => Request::NvIndexPresent {
                index: self.proof_index()?.index,
            },
            Do::ProofUndefine => Request::NvUndefineSpace {
                index: self.proof_index()?.index,
                owner_auth: empty,
            },
            Do::ProofDefine => {
                let proof = self.proof_index()?;
                Request::NvDefineSpace {
                    owner_auth: empty,
                    public: codec::NvDefinition {
                        index: proof.index,
                        attributes: proof.attributes,
                        auth_policy: Some(&proof.policy),
                        size: PROOF_LEN as u16,
                    },
                }
            }
            Do::WriteOnly => Request::PolicyCommandCode {
                session: session()?,
                code: CC_NV_WRITE,
            },
            Do::ProofWrite => Request::NvWrite {
                index: self.proof_index()?.index,
                auth: Auth::Policy(session()?),
                data: &self.input[..PROOF_LEN],
                offset: 0,
            },
            Do::ProofName => Request::NvReadPublicArea {
                index: self.proof_index()?.index,
            },
            Do::ProofValue(part) => {
                let range = Self::proof_part(part);
                Request::NvRead {
                    index: self.proof_index()?.index,
                    auth: empty,
                    size: range.len() as u16,
                    offset: range.start as u16,
                }
            }
            Do::FlushSalted => Request::FlushSalted {
                session: self.salted.ok_or(Error::Input)?,
            },
            Do::FlushSession => Request::FlushContext {
                session: session()?,
            },
            Do::FlushObject(object) => Request::FlushObject {
                handle: self.object(object)?,
            },
        })
    }

    fn take(&mut self, step: Do, answer: Answer) -> Result<(), Error> {
        let response = match answer {
            Answer::Raw(bytes) if self.hears(step) => return self.hear(step, bytes),
            Answer::Raw(_) if self.discarded => return Ok(()),
            Answer::Raw(bytes) => return self.take_raw(step, bytes),
            Answer::Decoded(response) => response,
            Answer::Refused(_) => return Err(Error::Input),
        };
        match (step, response) {
            (Do::Pcr(pcr), Response::Pcr { digest, .. }) => {
                *if pcr == 7 {
                    &mut self.running.pcr7
                } else {
                    &mut self.running.pcr13
                } = digest;
                self.ran(step);
            }
            (Do::Srk, Response::Object { handle, name }) => {
                self.objects[SRK] = Some(handle);
                if self.op == Op::Seal {
                    self.reply[wrapped(SEALED_PUBLIC)..].copy_from_slice(&name);
                }
            }
            (Do::LoadEao, Response::Object { handle, .. }) => self.objects[KEY] = Some(handle),
            (Do::LoadPak | Do::LoadNewPak, Response::Object { handle, name }) => {
                self.objects[KEY] = Some(handle);
                self.key = Some(Name::new(name)?);
            }
            (Do::LoadSealed, Response::Object { handle, .. }) => self.objects[ITEM] = Some(handle),
            (Do::Session, Response::Session { handle, .. }) => self.session = Some(handle),
            // A policy session ends with the command that it authorized.
            (Do::Increment | Do::ProofWrite, Response::Empty) => self.session = None,
            // A record that is not there, or not what it must be: on to the epoch indices.
            (Do::BaseThere(_), Response::NvIndexPresent(true)) => {}
            (Do::BaseThere(_), Response::NvIndexPresent(false)) => self.make_room(),
            (Do::BaseName(at), Response::NvPublicArea(area)) => {
                if area.name != self.record(at)?.name {
                    self.make_room();
                }
            }
            (Do::BaseName(_), Response::NvOtherArea) => self.make_room(),
            (Do::BaseValue(at), Response::Data { len, bytes }) => {
                if usize::from(len) != bytes.len() {
                    return Err(Error::Protocol);
                }
                if !(self.record(at)?.valid)(&bytes) {
                    self.make_room();
                } else if at == 1 {
                    // Both are in place: `advance` adds the last one.
                    self.at = self.op.program().len() - 1;
                }
            }
            (Do::Present, Response::NvIndexPresent(true)) => {}
            // Past `Undefine` and `Gone`.
            (Do::Present, Response::NvIndexPresent(false)) => {
                self.at += 2;
                self.next_room();
            }
            (Do::Gone, Response::NvIndexPresent(false)) => self.next_room(),
            (Do::ProofThere, Response::NvIndexPresent(there)) => self.at += usize::from(!there),
            (Do::ProofName, Response::NvPublicArea(area))
                if area.name == self.proof_index()?.name => {}
            (Do::ProofValue(part), Response::Data { len, bytes })
                if bytes.get(..usize::from(len)) == Some(&self.input[Self::proof_part(part)]) => {}
            // Not recomputed. In a keyed exchange the principal compares it with the area; in
            // the other one nobody notices a false name, which then ends up in an approval.
            (Do::EpochName, Response::NvPublicArea(area)) => {
                self.running.name = area.name;
            }
            (Do::EpochValue, Response::Counter(value)) => {
                self.running.counter = value;
                self.ran(step);
            }
            // Neither the proof nor a ticket is of use to anybody.
            (Do::Sign(PROVES), Response::Signature(_)) | (Do::Check(_), Response::Verified(_)) => {}
            (Do::Sign(at), Response::Signature(mac)) => {
                self.reply[DIGEST * at..][..DIGEST].copy_from_slice(&mac);
            }
            (Do::Interval, response) => {
                self.reply[..4].copy_from_slice(&interval(&response)?.to_le_bytes());
            }
            (Do::FlushEk, Response::Empty) => self.objects[EK] = None,
            (Do::FlushPak, Response::Empty) => self.objects[KEY] = None,
            (Do::Verify, Response::Verified(ticket)) => self.ticket = Some(ticket),
            (
                Do::Undefine
                | Do::Define
                | Do::Secret
                | Do::IncrementOnly
                | Do::State
                | Do::Bound
                | Do::Authorize
                | Do::Password
                | Do::AuthValue
                | Do::ProofUndefine
                | Do::ProofDefine
                | Do::WriteOnly
                | Do::FlushSession
                | Do::FlushSalted
                | Do::FlushObject(_),
                Response::Empty,
            ) => {}
            _ => return Err(Error::Protocol),
        }
        Ok(())
    }

    /// To `Present`, which `advance` adds one to.
    fn make_room(&mut self) {
        self.at = MAKE_ROOM - 1;
    }

    /// The same three steps for the next number, if there is one.
    fn next_room(&mut self) {
        self.room += 1;
        if self.room < EPOCHS {
            self.make_room();
        }
    }

    /// Takes over what a step told of the running state: into the reply, or into what
    /// the PAK signs. Those digests exist before the PAK is loaded.
    fn ran(&mut self, step: Do) {
        let running = &self.running;
        match (self.op, step) {
            (Op::Pcrs, _) => {
                self.reply[..DIGEST].copy_from_slice(&running.pcr7);
                self.reply[DIGEST..2 * DIGEST].copy_from_slice(&running.pcr13);
            }
            (Op::EpochRead, _) => {
                self.reply[..8].copy_from_slice(&running.counter.to_le_bytes());
                self.reply[8..8 + NAME].copy_from_slice(&running.name);
            }
            (Op::Approve | Op::Change | Op::Replace, Do::Pcr(13) | Do::PcrPair)
                if running.pcr13 != PHASES[0] || self.op == Op::Replace && !self.made_here() =>
            {
                self.abort();
            }
            (Op::Approve, Do::EpochValue) => {
                let generation = u32::from_le_bytes(*self.array(DIGEST));
                for (digest, pcr13) in self.digests.iter_mut().zip(&PHASES) {
                    *digest = approval(running, pcr13, running.counter, generation);
                }
            }
            (Op::Mark, Do::EpochValue) => {
                self.digests[0] = mark(&self.input[DIGEST..MARK_PAK], running.counter);
            }
            (Op::Renew | Op::Check | Op::Reapprove | Op::Adopt, Do::Pcr(13) | Do::PcrPair)
                if running.pcr13 != RECOVERY
                    && (self.op != Op::Check || running.pcr13 != PHASES[0])
                    || self.op == Op::Adopt && !self.made_here()
                    || matches!(self.op, Op::Reapprove | Op::Adopt)
                        && self.checked != Some(running.pcr7) =>
            {
                self.abort();
            }
            (Op::MakeRoom | Op::Prove, Do::Pcr(13))
                if running.pcr13 != RECOVERY || self.checked != Some(running.pcr7) =>
            {
                self.abort();
            }
            (Op::Check, Do::EpochValue) => {
                let generation = u32::from_le_bytes(*self.array(0));
                let Some(next) = running.counter.checked_add(1) else {
                    return self.abort();
                };
                for (digest, pcr13) in self.digests[RENEWED..].iter_mut().zip(&PHASES) {
                    *digest = approval(running, pcr13, next, generation);
                }
            }
            (Op::Adopt, Do::EpochValue) => {
                let generation = u32::from_le_bytes(*self.array(DIGEST));
                let state = &self.input[RENEW_STATE..RENEW_MACS];
                let Some(next) = running.counter.checked_add(1) else {
                    return self.abort();
                };
                for (digest, pcr13) in self.digests.iter_mut().zip(&PHASES) {
                    *digest = approval(running, pcr13, next, generation);
                }
                self.digests[PHASES.len()] = mark(state, next);
            }
            (Op::Renew | Op::Reapprove | Op::Change | Op::Replace, Do::EpochValue) => {
                let old = u32::from_le_bytes(*self.array(DIGEST));
                let state = &self.input[RENEW_STATE..RENEW_MACS];
                let now = running.counter;
                let stored = Running {
                    pcr7: match self.op {
                        Op::Reapprove => *self.array(REAPPROVE_PCR7),
                        _ => running.pcr7,
                    },
                    ..*running
                };
                // `start` took the byte already.
                let same = self.op != Op::Renew && !self.change().is_ok_and(|c| c.password);
                let new = old.checked_add(u32::from(!same));
                let (Some(new), Some(next)) = (new, now.checked_add(1)) else {
                    return self.abort();
                };
                if self.op != Op::Renew {
                    let id = &self.input[CHANGE_ID..CHANGE_MAC];
                    self.share[0] = share_approval(&stored, &PHASES[0], now, id);
                    for (digest, pcr13) in self.share[1..].iter_mut().zip(&PHASES) {
                        *digest = share_approval(running, pcr13, next, id);
                    }
                }
                let renewed = |phase| approval(running, phase, next, new);
                let [first, second, third] = &PHASES;
                self.digests = [
                    renewed(first),
                    renewed(second),
                    renewed(third),
                    mark(state, next),
                    approval(&stored, first, now, old),
                    mark(state, now),
                    sha256(&[PROOF]),
                ];
            }
            _ => {}
        }
    }

    /// An answer for the principal. Here only its form is checked, and what
    /// this exchange itself needs is read from it: the principal alone can tell
    /// whether the TPM made it. A made-up answer can stop the operation, no more.
    fn hear(&mut self, step: Do, bytes: &[u8]) -> Result<(), Error> {
        if self.discarded && !self.loads(step) {
            return Ok(());
        }
        let mut buffer = [0; codec::MAX_COMMAND];
        let command = self.encode(step, &mut buffer)?;
        if matches!(
            step,
            Do::CreatePak | Do::CreateEao | Do::Seal | Do::SealShare | Do::Unseal
        ) {
            command.check(bytes)?;
            if matches!(step, Do::CreatePak) {
                let mut public = [0; PAK_PUBLIC];
                command.decode_pak(bytes, &mut [0; MAX_PRIVATE], &mut public)?;
                self.running.name = pak_name(&public);
                self.made = Some((self.running.name, None));
            }
        } else {
            match (step, command.decode(bytes)?) {
                (Do::Ek, Response::Endorsement { handle, .. }) => self.objects[EK] = Some(handle),
                (Do::Start, response) => {
                    match response {
                        Response::Salted { handle, .. } => self.salted = Some(handle),
                        Response::Session { handle, .. } => self.session = Some(handle),
                        _ => return Err(Error::Protocol),
                    }
                    // A stored key stays: past `FlushEk`.
                    self.at += usize::from(self.stored.is_some());
                }
                (Do::Srk, Response::Object { handle, .. }) => self.objects[SRK] = Some(handle),
                (Do::Present, Response::NvIndexPresent(false)) => self.at += 2,
                (Do::Present, _) if self.only_new => self.abort(),
                // The principal sees what it authorizes in the command `Sign`.
                (Do::PcrPair, Response::PcrPair([pcr7, pcr13])) => {
                    (self.running.pcr7, self.running.pcr13) = (pcr7, pcr13);
                    self.ran(step);
                }
                (Do::EpochName, Response::NvPublicArea(area)) => self.running.name = area.name,
                (Do::EpochValue, Response::Counter(value)) => {
                    self.running.counter = value;
                    self.ran(step);
                }
                (Do::Interval, response) => {
                    interval(&response)?;
                }
                _ => {}
            }
        }
        if self.discarded || self.aborted {
            return Ok(());
        }
        let to = self.heard_len + bytes.len();
        self.heard
            .get_mut(self.heard_len..to)
            .ok_or(Error::Length)?
            .copy_from_slice(bytes);
        self.heard_len = to;
        Ok(())
    }

    /// The four commands that carry an authValue or `U`.
    fn take_raw(&mut self, step: Do, bytes: &[u8]) -> Result<(), Error> {
        let mut buffer = Zeroizing::new([0; codec::MAX_COMMAND]);
        let mut reply = self.reply.clone();
        let command = codec::encode(self.request(step)?, &mut buffer[..])?;
        decode(step, &command, bytes, &mut reply)?;
        self.reply.copy_from_slice(&reply[..]);
        if matches!(step, Do::CreatePak) {
            self.running.name = name(&self.reply[..PAK_PUBLIC]);
        }
        if matches!(step, Do::Unseal) {
            self.session = None;
        }
        Ok(())
    }
}

fn pak_name(public: &[u8; PAK_PUBLIC]) -> [u8; NAME] {
    let mut name = [0; NAME];
    name[1] = 0x0B;
    name[2..].copy_from_slice(&sha256(&[public]));
    name
}

/// Without that property a TPM answers with the next one.
fn interval(response: &Response) -> Result<u32, Error> {
    match response {
        Response::Properties {
            count: 1, values, ..
        } if values[0].property == LOCKOUT_INTERVAL => Ok(values[0].value),
        _ => Err(Error::Protocol),
    }
}

fn decode(
    step: Do,
    command: &Command,
    bytes: &[u8],
    reply: &mut [u8; REPLY_MAX],
) -> Result<(), Error> {
    let mut private = [0; MAX_PRIVATE];
    let mut put = |public: &[u8], private: &[u8; MAX_PRIVATE], length: usize| {
        let (head, tail) = reply.split_at_mut(public.len());
        head.copy_from_slice(public);
        tail[..2].copy_from_slice(&(length as u16).to_le_bytes());
        tail[2..2 + MAX_PRIVATE].copy_from_slice(private);
    };
    match step {
        Do::CreatePak => {
            let mut public = [0; PAK_PUBLIC];
            let length = command.decode_pak(bytes, &mut private, &mut public)?;
            put(&public, &private, length);
        }
        Do::CreateEao => {
            let mut public = [0; EAO_PUBLIC];
            let length = command.decode_eao(bytes, &mut private, &mut public)?;
            put(&public, &private, length);
        }
        Do::Seal => {
            let mut public = [0; SEALED_PUBLIC];
            let length = command.decode_create(bytes, &mut private, &mut public)?;
            put(&public, &private, length);
        }
        Do::Unseal => {
            let mut plain = Zeroizing::new([0; MAX_SEALED]);
            if command.decode_unsealed(bytes, &mut plain)? != DIGEST {
                return Err(Error::Protocol);
            }
            reply[..DIGEST].copy_from_slice(&plain[..DIGEST]);
        }
        _ => return Err(Error::Protocol),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wiped(exchange: &Exchange) -> bool {
        exchange
            .input
            .iter()
            .chain(&exchange.reply[..])
            .all(|byte| *byte == 0)
            && exchange.key.is_none()
    }
    /// An exchange at `step`, with something in every buffer.
    fn filled(op: Op, step: usize) -> Exchange {
        let mut exchange = Exchange::new(op);
        exchange.input.fill(0x5a);
        exchange.reply.fill(0x5a);
        let mut name = [0x5a; NAME];
        name[..2].copy_from_slice(&[0, 0x0b]);
        exchange.key = Some(Name::new(name).unwrap());
        exchange.at = step;
        exchange
    }

    /// The owner goes while the TPM unseals.
    #[test]
    fn a_discard_wipes_at_once_and_the_late_answer_is_not_decoded() {
        let mut exchange = filled(Op::Unseal, 9);
        exchange.objects[SRK] = Some(ObjectHandle::new(0x8000_0000).unwrap());
        exchange.session = Some(PolicySession::new(0x0300_0000, 32).unwrap());
        exchange.discard();
        assert!(wiped(&exchange));
        assert!(exchange.raw(), "the answer is still due");
        let mut out = [0; codec::MAX_COMMAND];
        assert!(matches!(exchange.command(&mut out), Some(Err(_))));
        assert_eq!(exchange.accept(Answer::Raw(&[0x5a; 70])), Ok(()));
        assert!(wiped(&exchange) && !exchange.leaked());
        assert_eq!(exchange.outcome(), Err(None));
        assert!(matches!(exchange.pending(), Some(Do::FlushSession)));
        assert_eq!(exchange.accept(Answer::Refused(0x1cb)), Ok(()));
        assert!(matches!(exchange.pending(), Some(Do::FlushObject(SRK))));
        assert!(!exchange.leaked());
    }

    /// The owner goes while the TPM creates the storage root key.
    #[test]
    fn a_discard_keeps_the_handle_of_the_late_answer_only() {
        let mut exchange = filled(Op::Seal, 0);
        exchange.discard();
        let mut out = [0; codec::MAX_COMMAND];
        assert!(matches!(exchange.command(&mut out), Some(Err(_))));
        let handle = ObjectHandle::new(0x8000_0000).unwrap();
        let name = [0x5a; NAME];
        assert_eq!(
            exchange.accept(Answer::Decoded(Response::Object { handle, name })),
            Ok(())
        );
        assert!(wiped(&exchange), "the name was part of the reply");
        assert!(matches!(exchange.pending(), Some(Do::FlushObject(SRK))));
    }

    #[test]
    fn an_abort_wipes() {
        let mut exchange = filled(Op::Approve, 0);
        exchange.abort();
        assert!(wiped(&exchange));
    }
}

#[cfg(test)]
mod witness {
    use super::*;

    #[test]
    fn what_a_holder_did_ends_with_it_and_a_start_proves_one_account() {
        let (one, other) = (Some((1, [1; NAME])), Some((2, [2; NAME])));
        let seen = Witness {
            holder: Some(7),
            made: Some(([3; NAME], Some(1))),
            signed: one,
            opened: one,
            proven: None,
        };
        let after = |mut witness: Witness<u8>, holder, op| {
            witness.begins(holder, &mut Exchange::new(op));
            witness
        };
        assert_eq!(after(seen, 7, Op::Check), seen);
        for gone in [
            after(seen, 8, Op::Check),
            after(seen, 7, Op::CreatePak),
            after(seen, 7, Op::MakeRoom),
        ] {
            let holder = gone.holder;
            assert_eq!(
                gone,
                Witness {
                    holder,
                    ..Witness::new()
                }
            );
        }
        for op in [Op::Adopt, Op::Renew, Op::Reapprove] {
            let signs = after(seen, 7, op);
            assert_eq!((signs.made, signs.opened()), (None, None), "{op:?}");
        }
        // From its first try, and also for the next instance of the service.
        let mut proves = after(seen, 7, Op::Prove);
        assert_eq!(after(proves, 7, Op::MakeRoom), proves);
        assert_eq!(proves.opened(), one);
        proves = after(proves, 8, Op::Check);
        proves.opened = other;
        assert_eq!(after(proves, 8, Op::Prove).opened(), None);
        proves.opened = one;
        assert_eq!(after(proves, 8, Op::Prove).opened(), one);
    }

    #[test]
    fn a_check_opens_only_the_account_that_was_signed_for() {
        let over = |op: Op, number, name: u8| {
            let mut exchange = Exchange::new(op);
            exchange.at = op.program().len();
            exchange.input[op.number_at()] = number;
            exchange.running.name = [name; NAME];
            assert!(exchange.outcome().is_ok());
            exchange
        };
        for op in [Op::Adopt, Op::Renew, Op::Reapprove] {
            let mut seen = Witness::<u8>::new();
            seen.ended(&over(Op::Check, 1, 1));
            assert_eq!(seen.opened(), None, "nothing signed");
            seen.ended(&over(op, 1, 1));
            assert_eq!(seen.opened(), None, "not checked");
            for (number, name) in [(1, 2), (2, 1)] {
                seen.ended(&over(Op::Check, number, name));
                assert_eq!(seen.opened(), None, "another account");
            }
            let mut refused = over(Op::Check, 1, 1);
            refused.refused = Some(1);
            seen.ended(&refused);
            assert_eq!(seen.opened(), None, "refused");
            seen.ended(&over(Op::Check, 1, 1));
            assert_eq!(seen.opened(), Some((1, [1; NAME])));
        }
    }

    /// A TPM that lies, or somebody on its wires. `swtpm` never answers like this.
    #[test]
    fn a_false_answer_ends_the_change_of_the_records() {
        const SEVEN: [u8; DIGEST] = [7; DIGEST];
        const PROOF: [u8; NAME] = {
            let mut name = [0x33; NAME];
            (name[0], name[1]) = (0, 0x0b);
            name
        };
        let index = |number| NvIndex::new(number).unwrap();
        let base = |number| BaseRecord {
            index: index(number),
            name: [0x22; NAME],
            valid: |_| false,
        };
        let ready = |op: Op| {
            let mut exchange = Exchange::new(op);
            exchange.base([base(EPOCH_FIRST), base(EPOCH_FIRST + 1)]);
            exchange.proof(
                ProofIndex {
                    index: index(EPOCH_FIRST),
                    attributes: 0,
                    policy: [0; DIGEST],
                    name: PROOF,
                },
                &[0x44; PROOF_LEN],
            );
            exchange
        };
        for op in [Op::MakeRoom, Op::Prove] {
            assert_eq!(ready(op).start(), Err(Error::Input), "no PCR 7");
            let mut checked = ready(op);
            checked.checked(SEVEN);
            assert_eq!(checked.start(), Ok(()));
        }
        // What one step makes of one answer, and what the TPM is asked after it.
        let after = |op: Op, step: usize, answer: Response| {
            let mut exchange = ready(op);
            exchange.checked(SEVEN);
            exchange.start().unwrap();
            exchange.at = step;
            let taken = exchange.accept(Answer::Decoded(answer));
            let goes_on = exchange.pending().is_some();
            assert!(taken.is_ok() || (!goes_on && exchange.outcome().is_err()));
            (taken.is_ok(), goes_on)
        };
        let at = |op: Op, is: fn(&Do) -> bool| op.program().iter().position(is).unwrap();
        // The index is still there after its removal.
        let removed = at(Op::MakeRoom, |step| matches!(step, Do::Gone));
        let gone = |there| after(Op::MakeRoom, removed, Response::NvIndexPresent(there));
        assert_eq!(gone(false), (true, true));
        assert_eq!(gone(true), (false, false));
        // The Name of the proof is another one.
        let step = at(Op::Prove, |step| matches!(step, Do::ProofName));
        let named = |name: [u8; NAME]| {
            let mut out = [0; codec::MAX_COMMAND];
            let command = codec::encode(
                Request::NvReadPublicArea {
                    index: index(EPOCH_FIRST),
                },
                &mut out,
            )
            .unwrap();
            // Header, TPM2B_NV_PUBLIC without a policy, TPM2B_NAME.
            let mut reply = [0; 62];
            reply[..2].copy_from_slice(&codec::NO_SESSIONS.to_be_bytes());
            reply[5] = 62;
            reply[11] = 14;
            reply[12..16].copy_from_slice(&EPOCH_FIRST.to_be_bytes());
            reply[17] = 0x0b;
            reply[25] = 8;
            reply[27] = NAME as u8;
            reply[28..].copy_from_slice(&name);
            after(Op::Prove, step, command.decode(&reply).unwrap())
        };
        assert_eq!(named(PROOF), (true, true));
        let mut other = PROOF;
        other[NAME - 1] ^= 1;
        assert_eq!(named(other), (false, false));
        // Each part of the value, with its last byte changed or missing.
        for part in 0..3 {
            let len = Exchange::proof_part(part).len();
            let value = |len: usize, last: u8| {
                let mut bytes = [0x44; codec::MAX_NV_DATA];
                bytes[len - 1] = last;
                let len = len as u8;
                after(Op::Prove, step + 1 + part, Response::Data { len, bytes })
            };
            assert_eq!(value(len, 0x44), (true, part < 2), "{part}");
            assert_eq!(value(len, 0x45), (false, false), "{part}");
            assert_eq!(value(len - 1, 0x44), (false, false), "{part}");
        }
    }

    #[test]
    fn collected_keys_are_shared_by_replace_and_adopt_and_consumed_on_failure() {
        let completed = |op| {
            let mut exchange = Exchange::new(op);
            exchange.at = op.program().len();
            exchange.running.name = [3; NAME];
            if op == Op::DefineEpoch {
                exchange.input[op.number_at()] = 1;
            }
            assert!(exchange.outcome().is_ok());
            exchange
        };
        let prepare = || {
            let mut seen = Witness::new();
            let mut pak = completed(Op::CreatePak);
            seen.begins(7, &mut pak);
            // A successful TPM result alone does not count before collection.
            let mut uncollected = seen;
            let mut attempt = Exchange::new(Op::Replace);
            uncollected.begins(7, &mut attempt);
            assert_eq!(attempt.made, None);
            seen.ended(&pak);
            assert_eq!(seen.made, Some(([3; NAME], None)));
            let mut epoch = completed(Op::DefineEpoch);
            seen.begins(7, &mut epoch);
            seen.ended(&epoch);
            assert_eq!(seen.made, Some(([3; NAME], Some(1))));
            seen
        };
        for (first, second) in [(Op::Replace, Op::Adopt), (Op::Adopt, Op::Replace)] {
            let mut seen = prepare();
            let mut first = Exchange::new(first);
            seen.begins(7, &mut first);
            assert_eq!(first.made, Some(([3; NAME], Some(1))));
            first.abort();
            seen.ended(&first);
            let mut second = Exchange::new(second);
            seen.begins(7, &mut second);
            assert_eq!(
                second.made, None,
                "a failed first use cannot restore the key"
            );
        }
        for op in [Op::Replace, Op::Adopt] {
            let mut seen = prepare();
            let mut other = Exchange::new(op);
            seen.begins(8, &mut other);
            assert_eq!(other.made, None, "another holder has no collected key");
        }
    }

    /// One collected key goes to either Replace or Adopt, never both.
    #[test]
    fn a_made_key_goes_to_replace_or_adopt_once() {
        let made = Some(([3; NAME], Some(1)));
        for op in [Op::Replace, Op::Adopt, Op::Renew, Op::Reapprove] {
            let mut seen = Witness {
                holder: Some(7),
                made,
                ..Witness::new()
            };
            let mut exchange = Exchange::new(op);
            seen.begins(7, &mut exchange);
            assert_eq!(
                exchange.made,
                made.filter(|_| matches!(op, Op::Replace | Op::Adopt)),
                "{op:?}"
            );
            assert_eq!(seen.made, None, "used once");
        }
    }
}

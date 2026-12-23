//! The domain-2 records of ADR item 6 (`O2RCV01` is in [`super::recovery`]).
//! Every record has a fixed layout: the magic, fixed fields and `u16` LE
//! length prefixes for the TPM blobs. Decoding refuses a wrong magic, an
//! out-of-range field, a short buffer and trailing bytes, so each record has
//! exactly one encoding. All little-endian; at most [`RECORD_MAX`] bytes.
//! The TPM blobs are opaque here: the TPM checks them when it loads them.

use super::epoch::SEALED_E_BYTES;
use super::{policy, sha256, O2Error, DIGEST_BYTES};

pub const RECORD_MAX: usize = 1024;
pub const PUBLIC_MAX: usize = 128;
pub const PRIVATE_MAX: usize = 256;
/// `TPM2B_NAME` of a SHA-256 object: nameAlg `TPM_ALG_SHA256` ‖ digest.
pub const NAME_BYTES: usize = 2 + DIGEST_BYTES;
/// Every [`Branch`] of the current and of the next state.
pub const APPROVALS_MAX: usize = 2 * Branch::ALL.len();
const SHA256_ALG: [u8; 2] = [0x00, 0x0B];
/// The epoch indices of the accounts, one each (condition C5).
pub const EPOCH_INDICES: core::ops::RangeInclusive<u32> = 0x0100_B320..=0x0100_B327;
pub const NAME_MAX: usize = 32;

/// Version 02 has the account name. Version 01 was never released: refused.
pub const STATE_MAGIC: &[u8; 9] = b"O2STATE02";
pub const SEAL_MAGIC: &[u8; 8] = b"O2SEAL02";
pub const APPROVALS_MAGIC: &[u8; 8] = b"O2APPR01";

/// 1..=`N` opaque bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blob<const N: usize> {
    len: u16,
    bytes: [u8; N],
}

impl<const N: usize> Blob<N> {
    pub fn new(data: &[u8]) -> Result<Self, O2Error> {
        if data.is_empty() || data.len() > N {
            return Err(O2Error::Format);
        }
        let len = u16::try_from(data.len()).map_err(|_| O2Error::Format)?;
        let mut bytes = [0u8; N];
        bytes[..data.len()].copy_from_slice(data);
        Ok(Self { len, bytes })
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

/// The display name of an account: one line of 1..=[`NAME_MAX`] UTF-8 bytes that
/// shows in the order in which it is stored ([`misleads`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name {
    len: u8,
    /// Zero after the name.
    bytes: [u8; NAME_MAX],
}

/// Control characters, line and paragraph separators, and the characters that change
/// the direction of the text: with them one name can look like another. A NUL would
/// also be the same text as the zeros after a shorter name.
fn misleads(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

impl Name {
    pub fn new(name: &[u8]) -> Option<Self> {
        let text = core::str::from_utf8(name).ok()?;
        if name.is_empty() || name.len() > NAME_MAX || text.chars().any(misleads) {
            return None;
        }
        let mut bytes = [0; NAME_MAX];
        bytes[..name.len()].copy_from_slice(name);
        Some(Self {
            len: name.len() as u8,
            bytes,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

/// The high-water mark (ADR item 3.5): the newest completed transition, bound
/// to the counter value `c_m` at which the operation that wrote it ends, and
/// the PAK signature over [`super::mark_hash`]. The mark is current only when
/// `MARK_VERIFY` passes under the set's PAK and `c_m` equals the counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub tss_seq: u64,
    pub tss_digest: [u8; DIGEST_BYTES],
    pub c_m: u64,
    pub r: [u8; 32],
    pub s: [u8; 32],
}

/// `O2STATE02`, the publication marker of a slot set (ADR item 6).
/// `pak_name` must be the SHA-256 name of `pak_public` (a marshalled
/// `TPMT_PUBLIC`), so a record cannot pair one PAK's public area with another
/// key's name; `epoch_name` must be a SHA-256 name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// Local to this computer: never a staff number or an identity on a network.
    pub account: u64,
    /// For display only. Like every field here it is not authenticated: whoever
    /// can write the disk can change it, so it decides nothing.
    pub name: Name,
    /// One above the other set's; the higher complete set is the newer one.
    pub set_seq: u64,
    pub epoch_index: u32,
    /// `NV_ReadPublic` name of the written epoch index: recovery compares it
    /// to tell "TPM changed" from a rollback (ADR item 5).
    pub epoch_name: [u8; NAME_BYTES],
    pub last_epoch: u64,
    pub generation: u32,
    pub rk_id: u64,
    /// Domain-1 key-state revision this protector set opens; selects between
    /// the A/B slot sets during a rotation of `U` (S answer to #1056, Q3).
    pub d1_revision: u64,
    /// Enrolment salt of the PAK and EAO authValues and of the `E` wrap key.
    pub enrol_salt: [u8; 32],
    pub pak_name: [u8; NAME_BYTES],
    pub pak_public: Blob<PUBLIC_MAX>,
    pub pak_private: Blob<PRIVATE_MAX>,
    pub mark: Mark,
    /// SHA-256 of the exact encoded `O2SEAL02`, `O2APPR01` and `O2RCV01` of the
    /// same set, in that order ([`set_digests`]).
    pub set_digests: [[u8; DIGEST_BYTES]; 3],
}

/// `O2SEAL02`: the sealed object, the EAO and `E` sealed under `U`
/// ([`super::epoch`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seal {
    pub generation: u32,
    /// Salt of the sealed object's authValue.
    pub salt: [u8; 32],
    pub srk_name: [u8; NAME_BYTES],
    pub blob_public: Blob<PUBLIC_MAX>,
    pub blob_private: Blob<PRIVATE_MAX>,
    pub eao_public: Blob<PUBLIC_MAX>,
    pub eao_private: Blob<PRIVATE_MAX>,
    pub sealed_e: [u8; SEALED_E_BYTES],
}

/// The three set digests of ADR item 6, over the exact encodings.
pub fn set_digests(seal: &[u8], approvals: &[u8], rcv: &[u8]) -> [[u8; DIGEST_BYTES]; 3] {
    [sha256(&[seal]), sha256(&[approvals]), sha256(&[rcv])]
}

/// PCR 13 branch of an approval (ADR item 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Branch {
    Closed = 0,
    Open = 1,
    Confirmed = 2,
}
impl Branch {
    /// Whoever approves a state signs all of them in one write.
    pub const ALL: [Self; 3] = [Self::Closed, Self::Open, Self::Confirmed];
    /// `P_CLOSED`, `P_OPEN` and `P_CONFIRMED` of `update_core::trial_tpm`. The loader
    /// leaves the first in PCR 13 after an ordinary start and the second after a
    /// trial start. The third is what the kernel makes of the second when it ends
    /// the window of the trial, also when the release could not be recorded as
    /// confirmed: the value proves no confirmation. An approval holds for one of these and for no other
    /// value, so whoever signs one takes the value from here.
    pub const fn pcr13(self) -> [u8; DIGEST_BYTES] {
        match self {
            Self::Closed => [
                0x6c, 0x3b, 0xbe, 0x55, 0xb4, 0xef, 0xb9, 0xb7, 0x5a, 0xd3, 0x47, 0xf6, 0xc2, 0xe1,
                0xd1, 0x4a, 0x23, 0x23, 0x5d, 0xfd, 0xa8, 0x02, 0x75, 0x99, 0x61, 0x4e, 0x8e, 0xf0,
                0xfa, 0xae, 0x57, 0xa2,
            ],
            Self::Open => [
                0x50, 0x1c, 0x19, 0x6a, 0xbc, 0x9e, 0x73, 0x2e, 0xc3, 0x47, 0x1e, 0xdd, 0x88, 0x26,
                0x39, 0xbf, 0x73, 0x68, 0xb1, 0x68, 0xfd, 0x55, 0x80, 0xb6, 0x75, 0x47, 0xf4, 0xdc,
                0x1a, 0x36, 0x96, 0xc0,
            ],
            Self::Confirmed => [
                0x4d, 0x9a, 0xc8, 0x4b, 0x07, 0x9b, 0xcb, 0x32, 0x9d, 0xe2, 0xef, 0x44, 0x9e, 0x6d,
                0x5f, 0x43, 0x9f, 0x0e, 0x2a, 0x80, 0x05, 0x22, 0x77, 0xda, 0x16, 0x44, 0x17, 0xd2,
                0x5a, 0x5f, 0xb5, 0x0b,
            ],
        }
    }
}
impl Branch {
    /// `P_CLOSED` or `P_OPEN` of `update_core::trial_tpm`, what the loader leaves
    /// in PCR 13 after an ordinary start and a trial start. An approval holds for
    /// one of these two and for no other value, so whoever signs one takes the value
    /// from here.
    pub const fn pcr13(self) -> [u8; DIGEST_BYTES] {
        match self {
            Self::Closed => [
                0x6c, 0x3b, 0xbe, 0x55, 0xb4, 0xef, 0xb9, 0xb7, 0x5a, 0xd3, 0x47, 0xf6, 0xc2, 0xe1,
                0xd1, 0x4a, 0x23, 0x23, 0x5d, 0xfd, 0xa8, 0x02, 0x75, 0x99, 0x61, 0x4e, 0x8e, 0xf0,
                0xfa, 0xae, 0x57, 0xa2,
            ],
            Self::Open => [
                0x50, 0x1c, 0x19, 0x6a, 0xbc, 0x9e, 0x73, 0x2e, 0xc3, 0x47, 0x1e, 0xdd, 0x88, 0x26,
                0x39, 0xbf, 0x73, 0x68, 0xb1, 0x68, 0xfd, 0x55, 0x80, 0xb6, 0x75, 0x47, 0xf4, 0xdc,
                0x1a, 0x36, 0x96, 0xc0,
            ],
        }
    }
}

/// One PAK-signed approval: valid while the epoch counter is at most `bound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Approval {
    pub branch: Branch,
    pub generation: u32,
    pub bound: u64,
    pub pcr7: [u8; DIGEST_BYTES],
    pub approved_policy: [u8; DIGEST_BYTES],
    /// ECDSA P-256 signature over `a_hash(approved_policy, generation)`.
    pub r: [u8; 32],
    pub s: [u8; 32],
}
const APPROVAL_BYTES: usize = 1 + 4 + 8 + 4 * 32;

/// `O2APPR01`: 1..=6 approvals, no two with the same (branch, pcr7,
/// generation, bound). An abandonment keeps `A_k` beside `A'_k`, the same
/// state signed again with a higher bound (ADR item 4 step 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Approvals {
    count: u8,
    entries: [Approval; APPROVALS_MAX],
}

impl Approvals {
    pub fn new(entries: &[Approval]) -> Result<Self, O2Error> {
        if entries.is_empty() || entries.len() > APPROVALS_MAX {
            return Err(O2Error::Format);
        }
        for (i, a) in entries.iter().enumerate() {
            let same = |b: &Approval| {
                (b.branch, b.pcr7, b.generation, b.bound)
                    == (a.branch, a.pcr7, a.generation, a.bound)
            };
            if entries[..i].iter().any(same) {
                return Err(O2Error::Format);
            }
        }
        let mut all = [entries[0]; APPROVALS_MAX];
        all[..entries.len()].copy_from_slice(entries);
        Ok(Self {
            count: entries.len() as u8,
            entries: all,
        })
    }

    pub fn entries(&self) -> &[Approval] {
        &self.entries[..usize::from(self.count)]
    }
}

impl State {
    pub fn new(fields: State) -> Result<Self, O2Error> {
        if !EPOCH_INDICES.contains(&fields.epoch_index)
            || fields.epoch_name[..2] != SHA256_ALG
            || fields.pak_name != policy::name(fields.pak_public.as_slice())
        {
            return Err(O2Error::Format);
        }
        Ok(fields)
    }

    /// A set is complete only if this record names exactly these records.
    /// Integrity and completeness only: authenticity stays with AEAD and the
    /// TPM policy.
    pub fn completes(&self, seal: &[u8], approvals: &[u8], rcv: &[u8]) -> bool {
        self.set_digests == set_digests(seal, approvals, rcv)
    }

    pub fn encode(&self, out: &mut [u8; RECORD_MAX]) -> usize {
        let mut w = Writer::new(out, STATE_MAGIC);
        w.put(&self.account.to_le_bytes());
        w.put(&[self.name.len]);
        w.put(&self.name.bytes);
        w.put(&self.set_seq.to_le_bytes());
        w.put(&self.epoch_index.to_le_bytes());
        w.put(&self.epoch_name);
        w.put(&self.last_epoch.to_le_bytes());
        w.put(&self.generation.to_le_bytes());
        w.put(&self.rk_id.to_le_bytes());
        w.put(&self.d1_revision.to_le_bytes());
        w.put(&self.enrol_salt);
        w.put(&self.pak_name);
        let m = &self.mark;
        w.put(&m.tss_seq.to_le_bytes());
        w.put(&m.tss_digest);
        w.put(&m.c_m.to_le_bytes());
        w.put(&m.r);
        w.put(&m.s);
        for digest in &self.set_digests {
            w.put(digest);
        }
        w.blob(self.pak_public.as_slice());
        w.blob(self.pak_private.as_slice());
        w.at
    }

    pub fn decode(data: &[u8]) -> Result<Self, O2Error> {
        let mut r = Reader::new(data, STATE_MAGIC)?;
        let state = State {
            account: r.u64()?,
            name: name(&mut r)?,
            set_seq: r.u64()?,
            epoch_index: r.u32()?,
            epoch_name: r.array()?,
            last_epoch: r.u64()?,
            generation: r.u32()?,
            rk_id: r.u64()?,
            d1_revision: r.u64()?,
            enrol_salt: r.array()?,
            pak_name: r.array()?,
            mark: Mark {
                tss_seq: r.u64()?,
                tss_digest: r.array()?,
                c_m: r.u64()?,
                r: r.array()?,
                s: r.array()?,
            },
            set_digests: [r.array()?, r.array()?, r.array()?],
            pak_public: Blob::new(r.blob()?)?,
            pak_private: Blob::new(r.blob()?)?,
        };
        r.end()?;
        State::new(state)
    }
}

impl Seal {
    pub fn new(fields: Seal) -> Result<Self, O2Error> {
        if fields.srk_name[..2] != SHA256_ALG {
            return Err(O2Error::Format);
        }
        Ok(fields)
    }

    pub fn encode(&self, out: &mut [u8; RECORD_MAX]) -> usize {
        let mut w = Writer::new(out, SEAL_MAGIC);
        w.put(&self.generation.to_le_bytes());
        w.put(&self.salt);
        w.put(&self.srk_name);
        w.blob(self.blob_public.as_slice());
        w.blob(self.blob_private.as_slice());
        w.blob(self.eao_public.as_slice());
        w.blob(self.eao_private.as_slice());
        w.put(&self.sealed_e);
        w.at
    }

    pub fn decode(data: &[u8]) -> Result<Self, O2Error> {
        let mut r = Reader::new(data, SEAL_MAGIC)?;
        let seal = Seal {
            generation: r.u32()?,
            salt: r.array()?,
            srk_name: r.array()?,
            blob_public: Blob::new(r.blob()?)?,
            blob_private: Blob::new(r.blob()?)?,
            eao_public: Blob::new(r.blob()?)?,
            eao_private: Blob::new(r.blob()?)?,
            sealed_e: r.array()?,
        };
        r.end()?;
        Seal::new(seal)
    }
}

impl Approvals {
    pub fn encode(&self, out: &mut [u8; RECORD_MAX]) -> usize {
        let mut w = Writer::new(out, APPROVALS_MAGIC);
        w.put(&[self.count]);
        for a in self.entries() {
            w.put(&[a.branch as u8]);
            w.put(&a.generation.to_le_bytes());
            w.put(&a.bound.to_le_bytes());
            for field in [&a.pcr7, &a.approved_policy, &a.r, &a.s] {
                w.put(field);
            }
        }
        w.at
    }

    pub fn decode(data: &[u8]) -> Result<Self, O2Error> {
        let mut r = Reader::new(data, APPROVALS_MAGIC)?;
        let count = usize::from(r.take(1)?[0]);
        if count == 0 || count > APPROVALS_MAX || r.left() != count * APPROVAL_BYTES {
            return Err(O2Error::Format);
        }
        let mut list = [approval(&mut r)?; APPROVALS_MAX];
        for slot in list.iter_mut().take(count).skip(1) {
            *slot = approval(&mut r)?;
        }
        r.end()?;
        Approvals::new(&list[..count])
    }
}

fn name(r: &mut Reader<'_>) -> Result<Name, O2Error> {
    let len = r.take(1)?[0];
    let bytes: [u8; NAME_MAX] = r.array()?;
    let name = bytes.get(..usize::from(len)).and_then(Name::new);
    name.filter(|name| name.bytes == bytes)
        .ok_or(O2Error::Format)
}

fn approval(r: &mut Reader<'_>) -> Result<Approval, O2Error> {
    let branch = r.take(1)?[0];
    let branch = Branch::ALL.into_iter().find(|b| *b as u8 == branch);
    let branch = branch.ok_or(O2Error::Format)?;
    Ok(Approval {
        branch,
        generation: r.u32()?,
        bound: r.u64()?,
        pcr7: r.array()?,
        approved_policy: r.array()?,
        r: r.array()?,
        s: r.array()?,
    })
}

struct Writer<'a> {
    out: &'a mut [u8; RECORD_MAX],
    at: usize,
}

impl<'a> Writer<'a> {
    fn new(out: &'a mut [u8; RECORD_MAX], magic: &[u8]) -> Self {
        let mut w = Self { out, at: 0 };
        w.put(magic);
        w
    }

    // The largest record (O2SEAL02, 926 bytes) fits RECORD_MAX by construction.
    fn put(&mut self, bytes: &[u8]) {
        self.out[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }

    fn blob(&mut self, bytes: &[u8]) {
        self.put(&(bytes.len() as u16).to_le_bytes());
        self.put(bytes);
    }
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], magic: &[u8]) -> Result<Self, O2Error> {
        if data.len() > RECORD_MAX {
            return Err(O2Error::Format);
        }
        let mut r = Self { data, at: 0 };
        if r.take(magic.len())? != magic {
            return Err(O2Error::Format);
        }
        Ok(r)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], O2Error> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len());
        let end = end.ok_or(O2Error::Format)?;
        let out = &self.data[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], O2Error> {
        self.take(N)?.try_into().map_err(|_| O2Error::Format)
    }

    fn u32(&mut self) -> Result<u32, O2Error> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, O2Error> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn blob(&mut self) -> Result<&'a [u8], O2Error> {
        let len = u16::from_le_bytes(self.array()?);
        self.take(usize::from(len))
    }

    fn left(&self) -> usize {
        self.data.len() - self.at
    }

    fn end(self) -> Result<(), O2Error> {
        if self.at == self.data.len() {
            Ok(())
        } else {
            Err(O2Error::Format)
        }
    }
}

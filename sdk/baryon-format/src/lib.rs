//! BYUF private profile. The caller supplies immutable or exclusively locked storage
//! and a trusted, durable head. All multi-byte fields are little endian.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use chacha20poly1305::{aead::AeadInOut, ChaCha20Poly1305, KeyInit, Nonce, Tag};
use core::ops::Range;
use miniz_oxide::{
    deflate::core::{compress, CompressorOxide, TDEFLFlush, TDEFLStatus},
    inflate::{
        core::{
            decompress, inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF, DecompressorOxide,
        },
        TINFLStatus,
    },
    DataFormat,
};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 8] = b"BYUF\r\n\x1a\n";
pub const TEXT: u16 = 0x100;
pub const IMAGE: u16 = 0x101;
pub const TABLE: u16 = 0x105;
pub const INDEX: u16 = 5;
pub const PAGE: usize = 512;
pub const BLOCK: usize = 65536 - 28;
pub const MAX_ROWS: usize = 4096;
const ROW: usize = 64;
const P: u64 = PAGE as u64;
pub type Secret = Zeroizing<[u8; 32]>;
pub type Bytes = Zeroizing<Vec<u8>>;
pub type Envelope = [u8; 72];
type Hash = [u8; 32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io,
    Locked,
    Rollback,
    InvalidMagic,
    Unsupported,
    Bounds,
    Integrity,
    Authorization,
    Missing,
    ForbiddenChunkType {
        entry: usize,
        kind: u16,
    },
    UnknownCore(u16),
    InvalidIndex,
    Stale,
    TooLarge,
    /// The file holds a complete later save than the trusted head names.
    Later(Head),
    /// A footer of this file follows the trusted head, but no complete save. Either a
    /// save was interrupted, or a finished later save has been damaged since.
    Damaged,
}
pub type Result<T> = core::result::Result<T, Error>;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Head {
    pub revision: u64,
    pub end: u64,
    pub root: Hash,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Content,
    Metadata,
    Search,
}
pub trait Storage {
    fn extent(&self) -> Result<u64>;
    fn read(&mut self, at: u64, out: &mut [u8]) -> Result<()>;
    fn write(&mut self, at: u64, data: &[u8]) -> Result<()>;
    fn trim(&mut self, end: u64) -> Result<()>;
    fn flush(&mut self) -> Result<()>;
}
pub trait Keyring {
    fn random(&mut self, out: &mut [u8]) -> Result<()>;
    fn wrap_new(&mut self, id: &[u8; 16]) -> Result<Vec<Envelope>>;
    fn key(&mut self, id: &[u8; 16], env: &[Envelope], domain: Domain) -> Result<Secret>;
    fn current(&self) -> Result<Option<Head>>;
    /// Compare-and-publish. A failure after replacement requires reopening.
    fn publish(&mut self, old: Option<Head>, new: Head) -> Result<()>;
    /// Compare-and-publish a version that a person chose, also when its revision does
    /// not follow the old one. `publish` may refuse such a step. A keyring has to
    /// allow this on purpose.
    fn adopt(&mut self, _old: Option<Head>, _new: Head) -> Result<()> {
        Err(Error::Unsupported)
    }
}
pub fn derive(master: &Secret, domain: Domain) -> Secret {
    let label = match domain {
        Domain::Content => "Baryon Universal Format private v1 content",
        Domain::Metadata => "Baryon Universal Format private v1 metadata",
        Domain::Search => "Baryon Universal Format private v1 search index",
    };
    Zeroizing::new(blake3::derive_key(label, master.as_ref()))
}

fn check(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Bounds)
    }
}
fn hash(data: &[u8]) -> Hash {
    blake3::hash(data).into()
}
// Accessors only operate on complete fixed-size fields after length checks.
fn bytes<const N: usize>(d: &[u8], i: usize) -> [u8; N] {
    let mut v = [0; N];
    v.copy_from_slice(&d[i..i + N]);
    v
}
fn u16at(d: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(bytes(d, i))
}
fn u32at(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(bytes(d, i))
}
fn u64at(d: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(bytes(d, i))
}
fn check_kind(i: usize, k: u16) -> Result<()> {
    match k {
        0x1001..=0x1003 | 0x8000..=0xffff => Err(Error::ForbiddenChunkType { entry: i, kind: k }),
        0x100..=0x108 | INDEX | 0x1004..=0x7fff => Ok(()),
        _ => Err(Error::UnknownCore(k)),
    }
}
const LEVEL: u8 = 3;
// High collision entropy in three separated 512-byte samples. This is
// a speed heuristic only. It never changes authentication or fidelity.
/// Raw deflate. Empty when the result is longer than the data. The level is no part of
/// the format: every reader unpacks every level. Level 3 makes long text about 29%
/// smaller than level 1 and takes about 1.7 times as long.
/// The compressor holds a 64 KiB buffer by value, and `compress_to_vec` builds
/// it on the stack, which is all the stack a native process has. Here the
/// optimised native build constructs it in its heap allocation. The language
/// does not guarantee that, so `sdk/examples/project-service/build.py` checks it.
#[inline(never)]
fn deflate(data: &[u8]) -> Vec<u8> {
    let mut state = Box::<CompressorOxide>::default();
    state.set_format_and_level(DataFormat::Raw, LEVEL);
    let mut out = vec![0; data.len()];
    match compress(&mut state, data, &mut out, TDEFLFlush::Finish) {
        (TDEFLStatus::Done, _, n) => out.truncate(n),
        _ => out.clear(),
    }
    out
}
fn try_deflate(kind: u16, d: &[u8]) -> bool {
    if matches!(kind, IMAGE | 0x103 | 0x104) || d.len() < 128 {
        return false;
    }
    if d.len() < 1536 {
        return true;
    }
    [0, (d.len() - 512) / 2, d.len() - 512].iter().any(|&off| {
        let mut counts = [0u32; 256];
        for &b in &d[off..off + 512] {
            counts[b as usize] += 1;
        }
        counts.iter().map(|n| n * n).sum::<u32>() > 1850
    })
}
fn domain(k: u16) -> Domain {
    if k == INDEX {
        Domain::Search
    } else {
        Domain::Content
    }
}
fn span(n: usize, rs: bool) -> usize {
    let sectors = n.div_ceil(PAGE);
    (sectors + if rs { sectors.div_ceil(16) } else { 0 }) * PAGE
}
// Interleaved systematic shortened RS(k+1,k), k <= 16 over GF(256).
// Each byte column has one check symbol. Recover a contiguous erased
// sector range by trying placements and matching the authenticated hash.
fn parity(data: &[u8], width: usize) -> Vec<u8> {
    let mut p = vec![0; width];
    for part in data.chunks(width) {
        for (a, b) in p.iter_mut().zip(part) {
            *a ^= *b;
        }
    }
    p
}
fn repair(d: &mut [u8], digest: Hash, n: usize) -> Result<()> {
    let base = span(n, false);
    let stride = d.len() - base;
    let mut delta = parity(d, stride);
    for pos in (0..=base).step_by(PAGE) {
        for (a, b) in d[pos..pos + stride].iter_mut().zip(&delta) {
            *a ^= *b;
        }
        if hash(d) == digest {
            return Ok(());
        }
        for (a, b) in d[pos..pos + stride].iter_mut().zip(&delta) {
            *a ^= *b;
        }
        delta.rotate_left(PAGE);
    }
    Err(Error::Integrity)
}
fn encrypt(
    key: &Secret,
    k: &mut impl Keyring,
    aad: &[u8],
    plain: &[u8],
    rs: bool,
) -> Result<Vec<u8>> {
    let n = plain.len() + 28;
    let mut d = vec![0; span(n, rs)];
    k.random(&mut d[..12])?;
    let nonce = Nonce::from(bytes::<12>(&d, 0));
    d[12..n - 16].copy_from_slice(plain);
    let tag = ChaCha20Poly1305::new((&**key).into())
        .encrypt_inout_detached(&nonce, aad, (&mut d[12..n - 16]).into())
        .map_err(|_| Error::Integrity)?;
    d[n - 16..n].copy_from_slice(&tag);
    if rs {
        let i = span(n, false);
        let mut p = parity(&d[..i], d.len() - i);
        let rotate = i % p.len();
        p.rotate_left(rotate);
        d[i..].copy_from_slice(&p);
    }
    Ok(d)
}
// Exactly `n` bytes from the whole input. Bytes after the final block are an error.
fn inflate(d: &[u8], n: usize) -> Result<Bytes> {
    let mut out = Zeroizing::new(vec![0; n]);
    let flags = TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
    let end = decompress(&mut DecompressorOxide::new(), d, &mut out, 0, flags);
    if end != (TINFLStatus::Done, d.len(), n) {
        return Err(Error::Integrity);
    }
    Ok(out)
}
// Borrow only from zeroizing storage, including on authentication failure.
fn decrypt_in_place<'a>(key: &Secret, aad: &[u8], d: &'a mut [u8], n: usize) -> Result<&'a [u8]> {
    // Unused bytes in the final sector must be zero, so nothing can be hidden there.
    check(d[n..d.len().min(span(n, false))].iter().all(|&b| b == 0))?;
    let nonce = Nonce::from(bytes::<12>(d, 0));
    let tag = Tag::from(bytes::<16>(d, n - 16));
    ChaCha20Poly1305::new((&**key).into())
        .decrypt_inout_detached(&nonce, aad, (&mut d[12..n - 16]).into(), &tag)
        .map_err(|_| Error::Integrity)?;
    Ok(&d[12..n - 16])
}

#[derive(Clone)]
struct Row([u8; ROW]);
impl Row {
    fn kind(&self) -> u16 {
        u16at(&self.0, 0)
    }
    fn seq(&self) -> u32 {
        u32at(&self.0, 4)
    }
    fn plain(&self) -> usize {
        u32at(&self.0, 8) as usize
    }
    fn stored(&self) -> usize {
        u32at(&self.0, 12) as usize
    }
    fn born(&self) -> u64 {
        u64at(&self.0, 16)
    }
    fn at(&self) -> u64 {
        u64at(&self.0, 24)
    }
    fn digest(&self) -> Hash {
        bytes(&self.0, 32)
    }
}
// Canonical CBOR: [1, [ + bstr .size 64 ]]. Only this grammar is accepted.
fn manifest(rows: &[Row]) -> Bytes {
    let n = rows.len();
    let mut b = Zeroizing::new(Vec::with_capacity(n * 66 + 5));
    b.extend_from_slice(&[0x82, 1]);
    if n < 24 {
        b.push(0x80 + n as u8)
    } else if n < 256 {
        b.extend_from_slice(&[0x98, n as u8])
    } else {
        b.push(0x99);
        b.extend_from_slice(&(n as u16).to_be_bytes());
    }
    for r in rows {
        b.extend_from_slice(&[0x58, 64]);
        b.extend_from_slice(&r.0);
    }
    b
}
fn decode_manifest(data: &[u8]) -> Result<Vec<Row>> {
    let (n, body) = match data {
        [0x82, 1, k @ 0x81..=0x97, rest @ ..] => ((k - 0x80) as usize, rest),
        [0x82, 1, 0x98, k @ 24..=255, rest @ ..] => (*k as usize, rest),
        [0x82, 1, 0x99, h @ 1..=255, l, rest @ ..] => (u16::from_be_bytes([*h, *l]) as usize, rest),
        _ => return Err(Error::Bounds),
    };
    check(n <= MAX_ROWS && body.len() == n * 66)?;
    body.as_chunks::<66>()
        .0
        .iter()
        .map(|d| {
            check(d[..2] == [0x58, 64])?;
            Ok(Row(bytes(d, 2)))
        })
        .collect()
}
fn validate(rows: &[Row], rs: bool, revision: u64, limit: u64) -> Result<()> {
    check(!rows.is_empty() && rows.len() <= MAX_ROWS)?;
    for (i, r) in rows.iter().enumerate() {
        check_kind(i, r.kind())?;
    }
    let mut end = P;
    let mut next = BTreeMap::<u16, u32>::new();
    for r in rows {
        let seq = next.entry(r.kind()).or_default();
        check(r.seq() == *seq && r.born() > 0 && r.born() <= revision)?;
        *seq += 1;
        check(
            r.at() >= end
                && (revision > 1 || r.at() == end)
                && r.at().is_multiple_of(P)
                && r.plain() <= BLOCK
                && (28..=BLOCK + 28).contains(&r.stored()),
        )?;
        check(match u16at(&r.0, 2) {
            0 => r.stored() == r.plain() + 28,
            1 => r.stored() < r.plain() + 28,
            _ => false,
        })?;
        end = r
            .at()
            .checked_add(span(r.stored(), rs) as u64)
            .ok_or(Error::Bounds)?;
        check(end <= limit)?;
    }
    // A first revision has no superseded records, so unlisted bytes are an error.
    check(revision > 1 || end == limit)
}

pub struct Input<'a> {
    pub kind: u16,
    pub data: &'a [u8],
}
pub struct Project {
    head: Head,
    header: Hash,
    id: [u8; 16],
    env: Vec<Envelope>,
    rs: bool,
    rows: Vec<Row>,
}
impl Project {
    pub fn head(&self) -> Head {
        self.head
    }
    pub fn has_parity(&self) -> bool {
        self.rs
    }
    /// Count all validated records, including unrecognised optional extensions.
    pub fn record_count(&self) -> usize {
        self.rows.len()
    }
    pub fn blocks(&self, kind: u16) -> usize {
        self.rows.iter().filter(|r| r.kind() == kind).count()
    }
    pub fn location(&self, kind: u16, seq: u32) -> Result<(u64, usize)> {
        let r = self.find(kind, seq)?;
        Ok((r.at(), span(r.stored(), self.rs)))
    }
    fn find(&self, kind: u16, seq: u32) -> Result<&Row> {
        self.rows
            .iter()
            .find(|r| r.kind() == kind && r.seq() == seq)
            .ok_or(Error::Missing)
    }
    fn live(&self, k: &impl Keyring) -> Result<()> {
        if k.current()? != Some(self.head) {
            Err(Error::Stale)
        } else {
            Ok(())
        }
    }
    pub fn create(
        s: &mut impl Storage,
        k: &mut impl Keyring,
        rs: bool,
        mut next: impl FnMut(&mut [u8]) -> Result<Option<(u16, usize)>>,
    ) -> Result<Self> {
        check(s.extent()? == 0 && k.current()?.is_none())?;
        let mut id = [0; 16];
        k.random(&mut id)?;
        let env = k.wrap_new(&id)?;
        let mut h = [0; PAGE];
        h[..8].copy_from_slice(MAGIC);
        h[8..12].copy_from_slice(b"PRV1");
        h[12] = u8::from(rs);
        h[16..32].copy_from_slice(&id);
        check((1..=6).contains(&env.len()))?;
        h[13] = env.len() as u8;
        for (i, e) in env.iter().enumerate() {
            h[32 + 72 * i..104 + 72 * i].copy_from_slice(e);
        }
        s.write(0, &h)?;
        let mut project = Self {
            header: hash(&h),
            id,
            env,
            rs,
            head: Head {
                revision: 0,
                end: P,
                root: [0; 32],
            },
            rows: Vec::new(),
        };
        let mut tx = Tx::new(P, 1);
        let mut buf = Zeroizing::new(vec![0; BLOCK]);
        let mut sequences = BTreeMap::<u16, u32>::new();
        while let Some((kind, n)) = next(&mut buf)? {
            check(n <= BLOCK)?;
            let seq = sequences.entry(kind).or_default();
            tx.append(
                &mut project,
                s,
                k,
                Input {
                    kind,
                    data: &buf[..n],
                },
                *seq,
            )?;
            *seq += 1;
        }
        tx.commit(&mut project, s, k, None)?;
        Ok(project)
    }
    pub fn open(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Self> {
        let head = k.current()?.ok_or(Error::Locked)?;
        Self::open_inner(s, k, head, false)
    }
    fn open_inner(
        s: &mut impl Storage,
        k: &mut impl Keyring,
        trusted: Head,
        fix: bool,
    ) -> Result<Self> {
        let mut h = [0; PAGE];
        s.read(0, &mut h)?;
        if &h[..8] != MAGIC {
            return Err(Error::InvalidMagic);
        }
        if &h[8..12] != b"PRV1" {
            return Err(Error::Unsupported);
        }
        check(h[12] <= 1)?;
        if s.extent()? != trusted.end {
            return Err(Error::Rollback);
        }
        let f = footer(s, trusted)?;
        let header = hash(&h);
        if f[8..40] != header {
            return Err(Error::Integrity);
        }
        let rs = h[12] != 0;
        let id = bytes(&h, 16);
        let nenv = h[13] as usize;
        check(
            (1..=6).contains(&nenv)
                && h[14..16] == [0; 2]
                && h[32 + 72 * nenv..].iter().all(|&b| b == 0),
        )?;
        let env: Vec<Envelope> = (0..nenv).map(|i| bytes(&h, 32 + 72 * i)).collect();
        let at = u64at(&f, 88);
        let n = u32at(&f, 96) as usize;
        check(
            (97..=MAX_ROWS * 66 + 33).contains(&n)
                && f[100..104] == [0; 4]
                && f[168..].iter().all(|&b| b == 0)
                && at >= P
                && at.is_multiple_of(P),
        )?;
        let len = span(n, rs);
        check(trusted.end.checked_sub(P + len as u64) == Some(at))?;
        let mut d = Zeroizing::new(vec![0; len]);
        s.read(at, &mut d)?;
        let digest = bytes::<32>(&f, 104);
        if hash(&d) != digest {
            if !fix || !rs {
                return Err(Error::Integrity);
            }
            repair(&mut d, digest, n)?;
            s.write(at, &d)?;
        }
        let m = decrypt_in_place(&k.key(&id, &env, Domain::Metadata)?, &f[..104], &mut d, n)?;
        let rows = decode_manifest(m)?;
        drop(d);
        validate(&rows, rs, trusted.revision, at)?;
        Ok(Self {
            head: trusted,
            id,
            env,
            header,
            rows,
            rs,
        })
    }
    /// Open the last confirmed version at once, before the check that `verify` or
    /// `settle` does. This authenticates the header, the last footer and the
    /// directory, and writes nothing. `Unchecked::rest` tells whether bytes follow:
    /// they may be a newer version, so a program that shows the file must say so.
    pub fn resume(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Unchecked> {
        let head = k.current()?.ok_or(Error::Locked)?;
        let rest = s.extent()?.checked_sub(head.end).ok_or(Error::Rollback)?;
        let project = Self::open(&mut Prefix(s, head.end), k)?;
        Ok(Unchecked {
            rest,
            check: Check::new(&project),
            project,
        })
    }
    /// Only discard an interrupted append under external exclusive ownership.
    /// Every confirmed byte is compared with the trusted head before truncation. An
    /// old head, or a save that was never confirmed, leaves a complete later save in
    /// the file: that is `Error::Later`, and nothing is removed. The caller chooses:
    /// accept what `last_complete` returns, or trim the file to its own head.
    /// `Error::Damaged` removes nothing either: a finished save may have been damaged
    /// later. Only bytes without any footer of this file are removed unasked.
    pub fn recover(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Self> {
        let open = Self::resume(s, k)?;
        if s.extent()? == open.head().end {
            return Ok(open.project);
        }
        open.settle(s, k)
    }
    /// Find the last complete save when the trusted head is lost or old. This needs
    /// the key and writes nothing. It searches from the end and compares the bytes
    /// of that save only, so `Proposal::check` must follow.
    pub fn last_complete(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Proposal> {
        let mut h = [0; PAGE];
        s.read(0, &mut h)?;
        if &h[..8] != MAGIC {
            return Err(Error::InvalidMagic);
        }
        if &h[8..12] != b"PRV1" {
            return Err(Error::Unsupported);
        }
        let last = last_save(s, k, hash(&h), P)?;
        let project = last.project.ok_or(last.unread.unwrap_or(Error::Missing))?;
        let recorded = k.current()?;
        let conflict = match recorded {
            Some(r) if !project.follows(s, r)? => Some(r),
            _ => None,
        };
        Ok(Proposal {
            conflict,
            damaged: last.damaged,
            unread: last.unread.is_some(),
            rest: s.extent()? - project.head.end,
            recorded,
            project,
        })
    }
    /// Whether `old` is this version or one before it in the same file.
    fn follows(&self, s: &mut impl Storage, old: Head) -> Result<bool> {
        let mut h = self.head;
        while h.revision > old.revision && h.revision > 1 {
            h = match footer(s, h) {
                Ok(f) => Head {
                    revision: h.revision - 1,
                    end: u64at(&f, 48),
                    root: bytes(&f, 56),
                },
                // Damage: the file cannot show it.
                Err(Error::Bounds | Error::Rollback) => return Ok(false),
                Err(e) => return Err(e),
            };
        }
        Ok(h == old)
    }
    /// The authenticated payload of one record, still compressed if the row says so.
    fn payload<'a>(&self, k: &mut impl Keyring, r: &Row, data: &'a mut [u8]) -> Result<&'a [u8]> {
        let key = k.key(&self.id, &self.env, domain(r.kind()))?;
        let mut aad = [0; 64];
        aad[..32].copy_from_slice(&self.header);
        aad[32..].copy_from_slice(&r.0[..32]);
        decrypt_in_place(&key, &aad, data, r.stored())
    }
    fn decode(&self, k: &mut impl Keyring, r: &Row, mut data: Bytes) -> Result<Bytes> {
        let payload = self.payload(k, r, &mut data)?;
        let out = if r.0[2] == 1 {
            inflate(payload, r.plain())?
        } else {
            Zeroizing::new(payload.to_vec())
        };
        check(out.len() == r.plain())?;
        Ok(out)
    }
    pub fn read(
        &self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        kind: u16,
        seq: u32,
    ) -> Result<Bytes> {
        self.live(k)?;
        let r = self.find(kind, seq)?;
        self.read_row(s, k, r)
    }
    /// The bytes of one record, exactly as the directory names them.
    fn record(&self, s: &mut impl Storage, r: &Row) -> Result<Bytes> {
        let mut d = Zeroizing::new(vec![0; span(r.stored(), self.rs)]);
        s.read(r.at(), &mut d)?;
        if hash(&d) != r.digest() {
            return Err(Error::Integrity);
        }
        Ok(d)
    }
    fn read_row(&self, s: &mut impl Storage, k: &mut impl Keyring, r: &Row) -> Result<Bytes> {
        let d = self.record(s, r)?;
        self.decode(k, r, d)
    }
    pub fn search(&self, s: &mut impl Storage, k: &mut impl Keyring, term: &str) -> Result<bool> {
        if term.is_empty() || self.blocks(INDEX) != 1 {
            return Err(Error::InvalidIndex);
        }
        let index = self.read(s, k, INDEX, 0)?;
        let text = core::str::from_utf8(&index).map_err(|_| Error::InvalidIndex)?;
        Ok(text
            .lines()
            .any(|line| line.split_once('\t').is_some_and(|(key, _)| key == term)))
    }
    /// Replace a part in one transaction. Other parts keep their original bytes.
    pub fn replace(
        self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        input: Input<'_>,
    ) -> Result<Self> {
        let mut data = Some(input.data);
        self.replace_stream(s, k, input.kind, |dst| match data.take() {
            None => Ok(None),
            Some(bytes) if bytes.len() <= BLOCK => {
                dst[..bytes.len()].copy_from_slice(bytes);
                Ok(Some(bytes.len()))
            }
            _ => Err(Error::TooLarge),
        })
    }
    pub fn replace_stream(
        self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        kind: u16,
        next: impl FnMut(&mut [u8]) -> Result<Option<usize>>,
    ) -> Result<Self> {
        let all = 0..self.blocks(kind) as u32;
        self.replace_blocks(s, k, kind, all, next)
    }
    /// Replace the blocks `range` of a part by the blocks that `next` gives: more, fewer
    /// or none. An empty range inserts. The blocks before the range stay where they are.
    /// Records of a kind have to follow each other in the file, so the blocks after the
    /// range are checked and sealed again behind the new ones, without compressing them
    /// again. If one of those is damaged the save fails and the confirmed version stays,
    /// also when parity could repair the block: repair first, or replace the whole part.
    pub fn replace_blocks(
        mut self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        kind: u16,
        range: Range<u32>,
        mut next: impl FnMut(&mut [u8]) -> Result<Option<usize>>,
    ) -> Result<Self> {
        self.live(k)?;
        let blocks = self.blocks(kind) as u32;
        check(s.extent()? == self.head.end && blocks > 0)?;
        check(range.start <= range.end && range.end <= blocks)?;
        let old = self.head;
        let mut tx = Tx::new(old.end, old.revision.checked_add(1).ok_or(Error::Bounds)?);
        let mut after = Vec::new();
        self.rows.retain(|r| {
            let keep = r.kind() != kind || r.seq() < range.start;
            if !keep && r.seq() >= range.end {
                after.push(r.clone());
            }
            keep
        });
        let mut buf = Zeroizing::new(vec![0; BLOCK]);
        let mut seq = range.start;
        while let Some(n) = next(&mut buf)? {
            check(n <= BLOCK)?;
            tx.append(
                &mut self,
                s,
                k,
                Input {
                    kind,
                    data: &buf[..n],
                },
                seq,
            )?;
            seq += 1;
        }
        for old in after {
            let mut d = self.record(s, &old)?;
            let payload = self.payload(k, &old, &mut d)?;
            tx.put(&mut self, s, k, old, payload, seq)?;
            seq += 1;
        }
        check(seq > 0)?;
        tx.commit(&mut self, s, k, Some(old))?;
        Ok(self)
    }
    /// Verify every historical byte plus every active AEAD tag. No plaintext leaves this call.
    pub fn verify(&self, s: &mut impl Storage, k: &mut impl Keyring) -> Result<()> {
        self.verify_and_read(s, k, []).map(|_| ())
    }
    /// Verify the entire project and retain a small selection of blocks from this pass.
    /// Coordinates must be distinct. Missing blocks return None in request order.
    /// No selected bytes leave the call if any check fails, even on an unselected block.
    pub fn verify_and_read<const N: usize>(
        &self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        wanted: [(u16, u32); N],
    ) -> Result<[Option<Bytes>; N]> {
        self.live(k)?;
        for (i, key) in wanted.iter().enumerate() {
            check(!wanted[..i].contains(key))?;
        }
        check(s.extent()? == self.head.end)?;
        Check::new(self).run(s, usize::MAX)?;
        let mut selected = core::array::from_fn(|_| None);
        for r in &self.rows {
            self.live(k)?;
            let bytes = self.read_row(s, k, r)?;
            if let Some(i) = wanted.iter().position(|&key| key == (r.kind(), r.seq())) {
                selected[i] = Some(bytes);
            }
        }
        self.live(k)?;
        Ok(selected)
    }
    /// Call on a private copy. Repair only after the trusted directory, digest and AEAD agree.
    pub fn repair_copy(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Self> {
        let head = k.current()?.ok_or(Error::Locked)?;
        let project = Self::open_inner(s, k, head, true)?;
        project.live(k)?;
        if !project.rs {
            return Err(Error::Unsupported);
        }

        for r in &project.rows {
            let mut d = Zeroizing::new(vec![0; span(r.stored(), true)]);
            s.read(r.at(), &mut d)?;
            if hash(&d) != r.digest() {
                repair(&mut d, r.digest(), r.stored())?;
                project.decode(k, r, Zeroizing::new(d.to_vec()))?;
                s.write(r.at(), &d)?;
            }
        }
        s.flush()?;
        project.verify(s, k)?;
        Ok(project)
    }
}

/// The last confirmed version before its bytes are compared with the trusted head.
/// Every part is authenticated when it is read. Saving needs `settle` first.
pub struct Unchecked {
    /// The bytes after this version. They may hold a newer one, or the remains of an
    /// interrupted save: `settle` finds out. A viewer must show that they are there.
    pub rest: u64,
    project: Project,
    check: Check,
}
impl Unchecked {
    pub fn head(&self) -> Head {
        self.project.head
    }
    pub fn blocks(&self, kind: u16) -> usize {
        self.project.blocks(kind)
    }
    pub fn read(
        &self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        kind: u16,
        seq: u32,
    ) -> Result<Bytes> {
        self.project.read(s, k, kind, seq)
    }
    /// Compare at most `pages` more pages, so that a service can answer other requests
    /// between two calls. True when every confirmed byte agrees. The caller keeps the
    /// file locked for as long as it keeps this value. After a read error the
    /// next call tries the same place again. Damage is reported by every later call.
    pub fn check_some(&mut self, s: &mut impl Storage, pages: usize) -> Result<bool> {
        self.check.run(s, pages)
    }
    /// The bytes compared so far and the bytes to compare in total.
    pub fn progress(&self) -> (u64, u64) {
        (self.check.done, self.project.head.end)
    }
    /// Compare what `check_some` has not compared yet, then remove an unfinished save.
    /// That last part reads the unfinished save in one call. On damage, a read
    /// error or a complete later save nothing is removed; `resume` still works then,
    /// and every whole part can still be read. After `Error::Damaged` the person can
    /// give those bytes up with `last_complete` and `accept`.
    pub fn settle(mut self, s: &mut impl Storage, k: &mut impl Keyring) -> Result<Project> {
        let project = self.project;
        project.live(k)?;
        self.check.run(s, usize::MAX)?;
        let end = project.head.end;
        if s.extent()? > end {
            let last = last_save(s, k, project.header, end)?;
            // What cannot be read could be a complete save.
            if let Some(e) = last.unread {
                return Err(e);
            }
            if let Some(later) = last.project {
                return Err(Error::Later(later.head));
            }
            // An interrupted save whose footer reached the disk first looks the same
            // as a finished one that was damaged later.
            if last.damaged {
                return Err(Error::Damaged);
            }
            s.trim(end)?;
            s.flush()?;
        }
        Ok(project)
    }
}

/// Compares every confirmed byte with the trusted head, without any key. The head
/// fixes the last footer. Each footer fixes its own save and the footer before it.
struct Check {
    header: Hash,
    /// The save that is being compared, from the newest to the first.
    save: Head,
    /// Its footer, the next place to read and the digest up to there.
    part: Option<([u8; PAGE], u64, blake3::Hasher)>,
    done: u64,
    complete: bool,
}
impl Check {
    fn new(p: &Project) -> Self {
        Self {
            header: p.header,
            save: p.head,
            part: None,
            done: 0,
            complete: false,
        }
    }
    fn run(&mut self, s: &mut impl Storage, pages: usize) -> Result<bool> {
        let mut left = pages.max(1);
        let mut buf = vec![0; left.min(16) * PAGE];
        while !self.complete {
            if left == 0 {
                return Ok(false);
            }
            let Some((f, pos, hasher)) = &mut self.part else {
                if self.done == 0 {
                    s.read(0, &mut buf[..PAGE])?;
                    if hash(&buf[..PAGE]) != self.header {
                        return Err(Error::Integrity);
                    }
                }
                let f = footer(s, self.save)?;
                let from = u64at(&f, 48);
                check(from >= P && from.is_multiple_of(P) && from < self.save.end - P)?;
                self.part = Some((f, from, blake3::Hasher::new()));
                // The footer, and once the header.
                self.done += if self.done == 0 { 2 * P } else { P };
                left -= 1;
                continue;
            };
            let stop = self.save.end - P;
            if *pos < stop {
                let n = (stop - *pos).min((left.min(16) * PAGE) as u64) as usize;
                s.read(*pos, &mut buf[..n])?;
                hasher.update(&buf[..n]);
                *pos += n as u64;
                self.done += n as u64;
                left -= n / PAGE;
            }
            if *pos < stop {
                continue;
            }
            if hasher.finalize().as_bytes() != &f[136..168] {
                return Err(Error::Integrity);
            }
            let (end, root) = (u64at(f, 48), bytes(f, 56));
            if self.save.revision == 1 {
                check(end == P && root == [0; 32])?;
                self.complete = true;
            } else {
                self.save = Head {
                    revision: self.save.revision - 1,
                    end,
                    root,
                };
                self.part = None;
            }
        }
        Ok(true)
    }
}

/// A version that only the file itself names. Nobody can tell whether a newer one
/// existed: whoever can write the file can also shorten it. A person must accept it.
pub struct Proposal {
    project: Project,
    recorded: Option<Head>,
    /// The trusted head names a version that this one does not follow. A newer version
    /// was confirmed once and this file does not hold it whole, or the file was put
    /// back and changed since. Accepting gives that version up.
    pub conflict: Option<Head>,
    /// A footer after this version does not belong to a complete save: a damaged later
    /// save, or an interrupted one. `accept` removes it only when told to.
    pub damaged: bool,
    /// Part of the file after this version could not be read. It may hold a complete
    /// later save, so `accept` refuses. Try again, or save the parts as a new file.
    pub unread: bool,
    /// The bytes after this version, which `accept` removes.
    pub rest: u64,
}
impl Proposal {
    pub fn head(&self) -> Head {
        self.project.head
    }
    pub fn blocks(&self, kind: u16) -> usize {
        self.project.blocks(kind)
    }
    pub fn read(
        &self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        kind: u16,
        seq: u32,
    ) -> Result<Bytes> {
        self.project
            .read(s, &mut Named(k, self.project.head), kind, seq)
    }
    /// The full check. Comparing bytes is not enough here: no key protects the digests
    /// in the footer that the search started from.
    pub fn check(&self, s: &mut impl Storage, k: &mut impl Keyring) -> Result<()> {
        let head = self.project.head;
        self.project
            .verify(&mut Prefix(s, head.end), &mut Named(k, head))
    }
    /// Call only after a person has accepted this version. `give_up` must repeat
    /// `conflict`, so that nobody replaces a newer version by accident. In the same way
    /// `drop_damaged` confirms that a later save seen as `damaged` is lost. This checks
    /// the version in full, makes it the trusted one and only then removes what follows.
    pub fn accept(
        self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        give_up: Option<Head>,
        drop_damaged: bool,
    ) -> Result<Project> {
        if give_up != self.conflict {
            return Err(Error::Rollback);
        }
        let head = self.project.head;
        self.check(s, k)?;
        // The search again: a part may be readable now, or the file may have changed.
        let last = last_save(s, k, self.project.header, P)?;
        if let Some(e) = last.unread {
            return Err(e);
        }
        match last.project {
            Some(p) if p.head == head => {}
            Some(p) => return Err(Error::Later(p.head)),
            None => return Err(Error::Stale),
        }
        if last.damaged && !drop_damaged {
            return Err(Error::Damaged);
        }
        if k.current()? != self.recorded {
            return Err(Error::Stale);
        }
        // The process that wrote this save may have stopped before its flush.
        s.flush()?;
        if self.recorded != Some(head) {
            k.adopt(self.recorded, head)?;
        }
        if s.extent()? > head.end {
            s.trim(head.end)?;
            s.flush()?;
        }
        Ok(self.project)
    }
}
/// Reads with the keys of `K`, for a version that the file itself names.
struct Named<'a, K>(&'a mut K, Head);
impl<K: Keyring> Keyring for Named<'_, K> {
    fn random(&mut self, _: &mut [u8]) -> Result<()> {
        Err(Error::Authorization)
    }
    fn wrap_new(&mut self, _: &[u8; 16]) -> Result<Vec<Envelope>> {
        Err(Error::Authorization)
    }
    fn key(&mut self, id: &[u8; 16], env: &[Envelope], domain: Domain) -> Result<Secret> {
        self.0.key(id, env, domain)
    }
    fn current(&self) -> Result<Option<Head>> {
        Ok(Some(self.1))
    }
    fn publish(&mut self, _: Option<Head>, _: Head) -> Result<()> {
        Err(Error::Authorization)
    }
}

struct Last {
    project: Option<Project>,
    /// A footer after it does not belong to a whole save.
    damaged: bool,
    /// The last error of a read after it.
    unread: Option<Error>,
}
/// Search back from the end, down to `above`, for a complete save: its directory is
/// authentic and its own bytes match its footer.
fn last_save(s: &mut impl Storage, k: &mut impl Keyring, header: Hash, above: u64) -> Result<Last> {
    // Each candidate costs at most one directory and one save. A hostile file could
    // hold a footer in every sector.
    let mut left = 64u8;
    let mut last = Last {
        project: None,
        damaged: false,
        unread: None,
    };
    let mut buf = vec![0; 16 * PAGE];
    let mut top = s.extent()? / P * P;
    while top > above {
        let from = top.saturating_sub(buf.len() as u64).max(above);
        let part = &mut buf[..(top - from) as usize];
        if s.read(from, part).is_err() {
            // One bad sector must not hide the others.
            for (i, f) in part.chunks_mut(PAGE).enumerate() {
                if let Err(e) = s.read(from + (i * PAGE) as u64, f) {
                    f.fill(0);
                    last.unread = Some(e);
                }
            }
        }
        for (i, f) in part.chunks(PAGE).enumerate().rev() {
            // One of the two is enough: the other may be damaged.
            if &f[..8] != b"BYUFCMT1" && f[8..40] != header {
                continue;
            }
            left = left.checked_sub(1).ok_or(Error::TooLarge)?;
            let f: [u8; PAGE] = bytes(f, 0);
            let at = from + (i * PAGE) as u64;
            let head = Head {
                revision: u64at(&f, 40),
                end: at + P,
                root: hash(&f),
            };
            // The footer can reach the disk before the parts it describes.
            let found = Project::open_inner(&mut Prefix(s, head.end), k, head, false)
                .and_then(|p| own_bytes(s, &f, at).map(|()| p));
            match found {
                Ok(project) => {
                    last.project = Some(project);
                    return Ok(last);
                }
                Err(Error::Bounds | Error::Integrity | Error::Rollback) => last.damaged = true,
                Err(Error::Io) => last.unread = Some(Error::Io),
                Err(e) => return Err(e),
            }
        }
        top = from;
    }
    Ok(last)
}

/// Compare the bytes of one save, up to its footer at `stop`, with that footer.
fn own_bytes(s: &mut impl Storage, f: &[u8; PAGE], stop: u64) -> Result<()> {
    let mut pos = u64at(f, 48);
    check(pos >= P && pos.is_multiple_of(P) && pos < stop)?;
    let mut buf = vec![0; 16 * PAGE];
    let mut hasher = blake3::Hasher::new();
    while pos < stop {
        let len = (stop - pos).min(buf.len() as u64) as usize;
        s.read(pos, &mut buf[..len])?;
        hasher.update(&buf[..len]);
        pos += len as u64;
    }
    if hasher.finalize().as_bytes() != &f[136..168] {
        return Err(Error::Integrity);
    }
    Ok(())
}
fn footer(s: &mut impl Storage, h: Head) -> Result<[u8; PAGE]> {
    check(h.end >= P * 3 && h.end.is_multiple_of(P) && h.revision > 0)?;
    let mut f = [0; PAGE];
    s.read(h.end - P, &mut f)?;
    if hash(&f) != h.root || &f[..8] != b"BYUFCMT1" || u64at(&f, 40) != h.revision {
        return Err(Error::Rollback);
    }
    Ok(f)
}
pub(crate) struct Prefix<'a, S>(&'a mut S, u64);
impl<S: Storage> Storage for Prefix<'_, S> {
    fn extent(&self) -> Result<u64> {
        Ok(self.1)
    }
    fn read(&mut self, a: u64, d: &mut [u8]) -> Result<()> {
        check(a.checked_add(d.len() as u64).is_some_and(|e| e <= self.1))?;
        self.0.read(a, d)
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<()> {
        Err(Error::Authorization)
    }
    fn trim(&mut self, _: u64) -> Result<()> {
        Err(Error::Authorization)
    }
    fn flush(&mut self) -> Result<()> {
        Err(Error::Authorization)
    }
}
struct Tx {
    pos: u64,
    revision: u64,
    digest: blake3::Hasher,
}
impl Tx {
    fn new(pos: u64, revision: u64) -> Self {
        Self {
            pos,
            revision,
            digest: blake3::Hasher::new(),
        }
    }
    fn append(
        &mut self,
        p: &mut Project,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        input: Input<'_>,
        seq: u32,
    ) -> Result<()> {
        let Input { kind, data } = input;
        check_kind(p.rows.len(), kind)?;
        if data.len() > BLOCK {
            return Err(Error::TooLarge);
        }
        let mut r = Row([0; ROW]);
        let compressed = Zeroizing::new(if try_deflate(kind, data) {
            deflate(data)
        } else {
            Vec::new()
        });
        let payload = if !compressed.is_empty() && compressed.len() < data.len() {
            r.0[2] = 1;
            &compressed[..]
        } else {
            data
        };
        r.0[..2].copy_from_slice(&kind.to_le_bytes());
        r.0[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        self.put(p, s, k, r, payload, seq)
    }
    /// Seal a payload at the end of the file. The row brings kind, length and compression.
    fn put(
        &mut self,
        p: &mut Project,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        mut r: Row,
        payload: &[u8],
        seq: u32,
    ) -> Result<()> {
        if p.rows.len() >= MAX_ROWS {
            return Err(Error::TooLarge);
        }
        r.0[4..8].copy_from_slice(&seq.to_le_bytes());
        r.0[12..16].copy_from_slice(&((payload.len() + 28) as u32).to_le_bytes());
        r.0[16..24].copy_from_slice(&self.revision.to_le_bytes());
        r.0[24..32].copy_from_slice(&self.pos.to_le_bytes());
        let mut aad = [0; 64];
        aad[..32].copy_from_slice(&p.header);
        aad[32..].copy_from_slice(&r.0[..32]);
        let key = k.key(&p.id, &p.env, domain(r.kind()))?;
        let d = encrypt(&key, k, &aad, payload, p.rs)?;
        r.0[32..].copy_from_slice(&hash(&d));
        s.write(self.pos, &d)?;
        self.digest.update(&d);
        self.pos = self.pos.checked_add(d.len() as u64).ok_or(Error::Bounds)?;
        p.rows.push(r);
        Ok(())
    }
    fn commit(
        mut self,
        p: &mut Project,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        old: Option<Head>,
    ) -> Result<()> {
        validate(&p.rows, p.rs, self.revision, self.pos)?;
        let m = manifest(&p.rows);
        let mut f = [0; PAGE];
        f[..8].copy_from_slice(b"BYUFCMT1");
        f[8..40].copy_from_slice(&p.header);
        f[40..48].copy_from_slice(&self.revision.to_le_bytes());
        f[48..56].copy_from_slice(&p.head.end.to_le_bytes());
        f[56..88].copy_from_slice(&p.head.root);
        f[88..96].copy_from_slice(&self.pos.to_le_bytes());
        f[96..100].copy_from_slice(&((m.len() + 28) as u32).to_le_bytes());
        let d = encrypt(
            &k.key(&p.id, &p.env, Domain::Metadata)?,
            k,
            &f[..104],
            &m,
            p.rs,
        )?;
        self.digest.update(&d);
        f[104..136].copy_from_slice(&hash(&d));
        f[136..168].copy_from_slice(self.digest.finalize().as_bytes());
        let foot = self.pos.checked_add(d.len() as u64).ok_or(Error::Bounds)?;
        let new = Head {
            revision: self.revision,
            end: foot.checked_add(P).ok_or(Error::Bounds)?,
            root: hash(&f),
        };
        s.write(self.pos, &d)?;
        // A footer never reaches the disk before the save it describes. Without this an
        // ordinary power cut could look like `Error::Damaged`, which asks a person.
        if old.is_some() {
            s.flush()?;
        }
        s.write(foot, &f)?;
        s.flush()?;
        k.publish(old, new)?;
        p.head = new;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

pub mod snapshot;

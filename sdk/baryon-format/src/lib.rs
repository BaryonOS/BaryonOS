//! BYUF private profile. The caller supplies immutable or exclusively locked storage
//! and a trusted, durable head. All multi-byte fields are little endian.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use chacha20poly1305::{aead::AeadInOut, ChaCha20Poly1305, KeyInit, Nonce, Tag};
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
// High collision entropy in three separated 512-byte samples. This is
// a speed heuristic only. It never changes authentication or fidelity.
/// Raw deflate at level 1. Empty when the result is longer than the data.
/// The compressor holds a 64 KiB buffer by value, and `compress_to_vec` builds
/// it on the stack, which is all the stack a native process has. Here the
/// optimised native build constructs it in its heap allocation. The language
/// does not guarantee that, so `sdk/examples/project-service/build.py` checks it.
#[inline(never)]
fn deflate(data: &[u8]) -> Vec<u8> {
    let mut state = Box::<CompressorOxide>::default();
    state.set_format_and_level(DataFormat::Raw, 1);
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
fn decrypt(key: &Secret, aad: &[u8], mut d: Bytes, n: usize) -> Result<Bytes> {
    // Unused bytes in the final sector must be zero, so nothing can be hidden there.
    check(d[n..d.len().min(span(n, false))].iter().all(|&b| b == 0))?;
    let nonce = Nonce::from(bytes::<12>(&d, 0));
    let tag = Tag::from(bytes::<16>(&d, n - 16));
    ChaCha20Poly1305::new((&**key).into())
        .decrypt_inout_detached(&nonce, aad, (&mut d[12..n - 16]).into(), &tag)
        .map_err(|_| Error::Integrity)?;
    Ok(Zeroizing::new(d[12..n - 16].to_vec()))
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
        let m = decrypt(&k.key(&id, &env, Domain::Metadata)?, &f[..104], d, n)?;
        let rows = decode_manifest(&m)?;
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
    /// directory, and writes nothing. An unfinished save may follow.
    pub fn resume(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Unchecked> {
        let head = k.current()?.ok_or(Error::Locked)?;
        if s.extent()? < head.end {
            return Err(Error::Rollback);
        }
        Self::open(&mut Prefix(s, head.end), k).map(Unchecked)
    }
    /// Only discard an interrupted append under external exclusive ownership.
    /// Every confirmed byte is compared with the trusted head before truncation. An
    /// old head, or a save that was never confirmed, leaves a complete later save in
    /// the file: that is `Error::Later`, and nothing is removed. The caller chooses:
    /// accept what `last_complete` returns, or trim the file to its own head.
    pub fn recover(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Self> {
        let open = Self::resume(s, k)?;
        if s.extent()? == open.0.head.end {
            return Ok(open.0);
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
        let mut unread = None;
        let (project, later_seen) = last_save(s, k, hash(&h), P, &mut unread)?;
        Ok(Proposal {
            project: project.ok_or(unread.unwrap_or(Error::Missing))?,
            later_seen,
        })
    }
    /// Compare every confirmed byte with the trusted head, without any key. The head
    /// fixes the last footer. Each footer fixes its own save and the footer before it.
    fn confirmed_bytes(&self, s: &mut impl Storage) -> Result<()> {
        let mut h = [0; PAGE];
        s.read(0, &mut h)?;
        if hash(&h) != self.header {
            return Err(Error::Integrity);
        }
        let mut expected = self.head;
        loop {
            let f = footer(s, expected)?;
            own_bytes(s, &f, expected.end - P)?;
            if expected.revision == 1 {
                return check(u64at(&f, 48) == P && f[56..88] == [0; 32]);
            }
            expected = Head {
                revision: expected.revision - 1,
                end: u64at(&f, 48),
                root: bytes(&f, 56),
            };
        }
    }
    fn decode(&self, k: &mut impl Keyring, r: &Row, data: Bytes) -> Result<Bytes> {
        let key = k.key(&self.id, &self.env, domain(r.kind()))?;
        let mut aad = [0; 64];
        aad[..32].copy_from_slice(&self.header);
        aad[32..].copy_from_slice(&r.0[..32]);
        let d = decrypt(&key, &aad, data, r.stored())?;
        let out = if r.0[2] == 1 {
            inflate(&d, r.plain())?
        } else {
            d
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
        let mut d = Zeroizing::new(vec![0; span(r.stored(), self.rs)]);
        s.read(r.at(), &mut d)?;
        if hash(&d) != r.digest() {
            return Err(Error::Integrity);
        }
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
        mut self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        kind: u16,
        mut next: impl FnMut(&mut [u8]) -> Result<Option<usize>>,
    ) -> Result<Self> {
        self.live(k)?;
        check(s.extent()? == self.head.end && self.blocks(kind) > 0)?;
        let old = self.head;
        let mut tx = Tx::new(old.end, old.revision.checked_add(1).ok_or(Error::Bounds)?);
        self.rows.retain(|r| r.kind() != kind);
        let mut buf = Zeroizing::new(vec![0; BLOCK]);
        let mut seq = 0;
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
        check(seq > 0)?;
        tx.commit(&mut self, s, k, Some(old))?;
        Ok(self)
    }
    /// Verify every historical byte plus every active AEAD tag. No plaintext leaves this call.
    pub fn verify(&self, s: &mut impl Storage, k: &mut impl Keyring) -> Result<()> {
        self.live(k)?;
        check(s.extent()? == self.head.end)?;
        self.confirmed_bytes(s)?;
        for r in &self.rows {
            self.read(s, k, r.kind(), r.seq())?;
        }
        Ok(())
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
pub struct Unchecked(Project);
impl Unchecked {
    pub fn head(&self) -> Head {
        self.0.head
    }
    pub fn blocks(&self, kind: u16) -> usize {
        self.0.blocks(kind)
    }
    pub fn read(
        &self,
        s: &mut impl Storage,
        k: &mut impl Keyring,
        kind: u16,
        seq: u32,
    ) -> Result<Bytes> {
        self.0.read(s, k, kind, seq)
    }
    /// Compare every confirmed byte, then remove an unfinished save. On damage, a read
    /// error or a complete later save nothing is removed; `resume` still works then,
    /// and every whole part can still be read.
    pub fn settle(self, s: &mut impl Storage, k: &mut impl Keyring) -> Result<Project> {
        let project = self.0;
        project.live(k)?;
        project.confirmed_bytes(s)?;
        let end = project.head.end;
        if s.extent()? > end {
            let mut unread = None;
            if let (Some(later), _) = last_save(s, k, project.header, end, &mut unread)? {
                return Err(Error::Later(later.head));
            }
            // What cannot be read could be a complete save.
            if let Some(e) = unread {
                return Err(e);
            }
            s.trim(end)?;
            s.flush()?;
        }
        Ok(project)
    }
}

/// A version that only the file itself names. Nobody can tell whether a newer one
/// existed: whoever can write the file can also shorten it. A person must accept it.
pub struct Proposal {
    project: Project,
    /// A later save was seen that is damaged, or part of the file could not be read.
    pub later_seen: bool,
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
    /// Call only after a person has accepted this version. Checks it in full, makes it
    /// the trusted version and only then removes what follows it.
    pub fn accept(self, s: &mut impl Storage, k: &mut impl Keyring) -> Result<Project> {
        self.check(s, k)?;
        let head = self.project.head;
        let old = k.current()?;
        if old != Some(head) {
            k.publish(old, head)?;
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

/// Search back from the end, down to `above`, for a complete save: its directory is
/// authentic and its own bytes match its footer. Also tells whether something after
/// it was damaged or unreadable; the last read error is left in `unread`.
fn last_save(
    s: &mut impl Storage,
    k: &mut impl Keyring,
    header: Hash,
    above: u64,
    unread: &mut Option<Error>,
) -> Result<(Option<Project>, bool)> {
    // Each candidate costs at most one directory and one save. A hostile file could
    // hold a footer in every sector.
    let mut left = 64u8;
    let mut damaged = false;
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
                    *unread = Some(e);
                }
            }
        }
        for (i, f) in part.chunks(PAGE).enumerate().rev() {
            if &f[..8] != b"BYUFCMT1" || f[8..40] != header {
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
                Ok(project) => return Ok((Some(project), damaged || unread.is_some())),
                Err(Error::Bounds | Error::Integrity | Error::Rollback) => damaged = true,
                Err(Error::Io) => *unread = Some(Error::Io),
                Err(e) => return Err(e),
            }
        }
        top = from;
    }
    Ok((None, damaged || unread.is_some()))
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
        if data.len() > BLOCK || p.rows.len() >= MAX_ROWS {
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
        r.0[4..8].copy_from_slice(&seq.to_le_bytes());
        r.0[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        r.0[12..16].copy_from_slice(&((payload.len() + 28) as u32).to_le_bytes());
        r.0[16..24].copy_from_slice(&self.revision.to_le_bytes());
        r.0[24..32].copy_from_slice(&self.pos.to_le_bytes());
        let mut aad = [0; 64];
        aad[..32].copy_from_slice(&p.header);
        aad[32..].copy_from_slice(&r.0[..32]);
        let d = encrypt(&k.key(&p.id, &p.env, domain(kind))?, k, &aad, payload, p.rs)?;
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

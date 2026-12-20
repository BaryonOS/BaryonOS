#![no_std]
#![forbid(unsafe_code)]
//! Baryon Universal Format (.byuf) v1 research reader and writer.
//! Digests detect inconsistent data. They are not signatures or access grants.
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};
pub use zeroize::Zeroizing;
pub const EXTENSION: &str = "byuf";
pub const MAGIC: [u8; 8] = *b"BYUF\r\n\x1a\n";
pub const MAX_CHUNKS: usize = 64;
pub const MAX_BYTES: usize = 64 * 1024;
const DIR: [u8; 8] = *b"BYUFDIR1";
pub const REQUIRED: u16 = 1;

#[repr(C, align(64))]
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
pub struct SuperHeader {
    pub magic: [u8; 8],
    pub major: [u8; 2],
    pub minor: [u8; 2],
    pub profile: [u8; 4],
    pub bytes: [u8; 8],
    pub schema: [u8; 4],
    pub reserved: [u8; 4],
    pub digest: [u8; 32],
}
#[repr(C, align(64))]
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
pub struct ChunkDirectory {
    pub magic: [u8; 8],
    pub count: [u8; 4],
    pub stride: [u8; 4],
    pub table_offset: [u8; 8],
    pub data_offset: [u8; 8],
    pub reserved: [u8; 32],
}
#[repr(C, align(64))]
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
pub struct ChunkEntry {
    pub kind: [u8; 2],
    pub flags: [u8; 2],
    pub ordinal: [u8; 4],
    pub offset: [u8; 8],
    pub size: [u8; 8],
    pub reserved: [u8; 8],
    pub digest: [u8; 32],
}
const _: () = {
    assert!(core::mem::size_of::<SuperHeader>() == 64);
    assert!(core::mem::size_of::<ChunkDirectory>() == 64);
    assert!(core::mem::size_of::<ChunkEntry>() == 64);
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum ChunkType {
    BasePayload = 1,
    CdcHistory = 2,
    ZeroTrustCrypto = 3,
    HolographicParity = 4,
    SemanticIndex = 5,
    MetabolicHints = 6,
    LivePointer = 7,
    Text = 0x100,
    Image = 0x101,
    Vector = 0x102,
    Audio = 0x103,
    Video = 0x104,
    Dataset = 0x105,
    Layout = 0x106,
    Timeline = 0x107,
    Scene = 0x108,
}
impl ChunkType {
    pub fn from_id(id: u16) -> Option<Self> {
        use ChunkType::*;
        Some(match id {
            1 => BasePayload,
            2 => CdcHistory,
            3 => ZeroTrustCrypto,
            4 => HolographicParity,
            5 => SemanticIndex,
            6 => MetabolicHints,
            7 => LivePointer,
            0x100 => Text,
            0x101 => Image,
            0x102 => Vector,
            0x103 => Audio,
            0x104 => Video,
            0x105 => Dataset,
            0x106 => Layout,
            0x107 => Timeline,
            0x108 => Scene,
            _ => return None,
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Profile {
    PublicBase = 0,
    Locked = 1,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Bounds,
    InvalidMagic,
    ForbiddenChunkType { entry_index: u16, chunk_type: u16 },
    UnknownCoreType { entry_index: u16, chunk_type: u16 },
    OutOfOrderOrOverlap { entry_index: u16, chunk_type: u16 },
    MisalignedChunk { entry_index: u16, chunk_type: u16 },
    ChunkOutOfBounds { entry_index: u16, chunk_type: u16 },
    Encoding,
    UnsupportedVersion { major: u16, minor: u16 },
    HeaderChecksumMismatch,
    InvalidEntry { entry_index: u16, chunk_type: u16 },
    Integrity { entry_index: u16, chunk_type: u16 },
    Mandatory { entry_index: u16, chunk_type: u16 },
    Locked,
    Denied,
    Unavailable,
}
type Result<T> = core::result::Result<T, Error>;
pub struct Part<'a> {
    pub id: u16,
    pub data: &'a [u8],
}
impl<'a> Part<'a> {
    pub fn new(kind: ChunkType, data: &'a [u8]) -> Self {
        Self {
            id: kind as u16,
            data,
        }
    }
}
fn aligned(n: usize) -> Result<usize> {
    Ok(n.checked_add(63).ok_or(Error::Bounds)? & !63)
}
fn length(raw: [u8; 8]) -> Result<usize> {
    usize::try_from(u64::from_le_bytes(raw)).map_err(|_| Error::Bounds)
}
fn flags(i: usize, mode: Profile) -> u16 {
    if i == 0 || mode == Profile::Locked {
        REQUIRED
    } else {
        0
    }
}
fn valid_entry(chunk_type: u16, f: u16, i: usize, mode: Profile, size: usize) -> Result<()> {
    let entry_index = i as u16;
    match chunk_type {
        0x1001..=0x1003 | 0x8000..=0xffff => {
            return Err(Error::ForbiddenChunkType {
                entry_index,
                chunk_type,
            })
        }
        0..=0x0fff if ChunkType::from_id(chunk_type).is_none() => {
            return Err(Error::UnknownCoreType {
                entry_index,
                chunk_type,
            })
        }
        _ => {}
    }
    let invalid = Error::InvalidEntry {
        entry_index,
        chunk_type,
    };
    let mandatory = Error::Mandatory {
        entry_index,
        chunk_type,
    };
    if size == 0 {
        return Err(invalid);
    }
    if f != flags(i, mode) {
        return Err(mandatory);
    }
    match (mode, i, chunk_type) {
        (Profile::Locked, _, 3) if size > 28 => Ok(()),
        (Profile::Locked, _, _) => Err(invalid),
        (Profile::PublicBase, 0, 1) => Ok(()),
        (_, 0, _) | (_, _, 1) => Err(mandatory),
        (_, _, 3) if size <= 28 => Err(invalid),
        (_, _, 7) if size != 32 => Err(invalid),
        _ => Ok(()),
    }
}
fn valid_text(bytes: &[u8]) -> Result<&str> {
    let invalid = Error::InvalidEntry {
        entry_index: 0,
        chunk_type: ChunkType::BasePayload as u16,
    };
    let s = core::str::from_utf8(bytes).map_err(|_| invalid)?;
    if s.chars().any(|c| c.is_control() && c != '\t' && c != '\n') {
        return Err(invalid);
    }
    Ok(s)
}
fn root(bytes: &[u8], start: usize) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&bytes[..32]);
    hash.update(&[0; 32]);
    hash.update(&bytes[64..start]);
    *hash.finalize().as_bytes()
}
pub struct Writer;
impl Writer {
    pub fn write<'a>(
        out: &'a mut [u8],
        profile: Profile,
        schema: u32,
        parts: &[Part<'_>],
    ) -> Result<&'a [u8]> {
        let n = parts.len();
        if !(1..=MAX_CHUNKS).contains(&n) || (profile == Profile::Locked && schema != 0) {
            return Err(Error::Encoding);
        }
        let start = 128 + 64 * n;
        let mut end = start;
        for (i, p) in parts.iter().enumerate() {
            valid_entry(p.id, flags(i, profile), i, profile, p.data.len())?;
            end = aligned(end)?
                .checked_add(p.data.len())
                .ok_or(Error::Bounds)?;
            if end > MAX_BYTES || end > out.len() {
                return Err(Error::Bounds);
            }
        }
        if profile == Profile::PublicBase {
            valid_text(parts[0].data)?;
        }
        let out = &mut out[..end];
        out.fill(0);
        let head = SuperHeader {
            magic: MAGIC,
            major: 1u16.to_le_bytes(),
            minor: [0; 2],
            profile: (profile as u32).to_le_bytes(),
            bytes: (end as u64).to_le_bytes(),
            schema: schema.to_le_bytes(),
            reserved: [0; 4],
            digest: [0; 32],
        };
        let directory = ChunkDirectory {
            magic: DIR,
            count: (n as u32).to_le_bytes(),
            stride: 64u32.to_le_bytes(),
            table_offset: 128u64.to_le_bytes(),
            data_offset: (start as u64).to_le_bytes(),
            reserved: [0; 32],
        };
        out[..64].copy_from_slice(head.as_bytes());
        out[64..128].copy_from_slice(directory.as_bytes());
        let mut at = start;
        for (i, p) in parts.iter().enumerate() {
            at = aligned(at)?;
            let info = ChunkEntry {
                kind: p.id.to_le_bytes(),
                flags: flags(i, profile).to_le_bytes(),
                ordinal: (i as u32).to_le_bytes(),
                offset: (at as u64).to_le_bytes(),
                size: (p.data.len() as u64).to_le_bytes(),
                reserved: [0; 8],
                digest: *blake3::hash(p.data).as_bytes(),
            };
            out[128 + i * 64..192 + i * 64].copy_from_slice(info.as_bytes());
            out[at..at + p.data.len()].copy_from_slice(p.data);
            at += p.data.len();
        }
        let digest = root(out, start);
        out[32..64].copy_from_slice(&digest);
        Ok(out)
    }
}

fn read_record<T: FromBytes + KnownLayout + Immutable + Copy>(bytes: &[u8]) -> Result<T> {
    if let Ok(v) = T::ref_from_bytes(bytes) {
        return Ok(*v);
    }
    T::read_from_bytes(bytes).map_err(|_| Error::Encoding)
}
pub struct Reader<'a> {
    raw: &'a [u8],
    count: usize,
    profile: Profile,
    schema: u32,
}
impl<'a> Reader<'a> {
    /// Check framing and the entire directory. Each borrowed payload is verified on demand.
    pub fn indexed(raw: &'a [u8]) -> Result<Self> {
        if raw.get(..8).ok_or(Error::Bounds)? != MAGIC {
            return Err(Error::InvalidMagic);
        }
        if !(192..=MAX_BYTES).contains(&raw.len()) {
            return Err(Error::Bounds);
        }
        let h: SuperHeader = read_record(&raw[..64])?;
        let d: ChunkDirectory = read_record(&raw[64..128])?;
        if d.magic != DIR {
            return Err(Error::InvalidMagic);
        }
        if h.major != 1u16.to_le_bytes() || h.minor != [0; 2] {
            return Err(Error::UnsupportedVersion {
                major: u16::from_le_bytes(h.major),
                minor: u16::from_le_bytes(h.minor),
            });
        }
        let schema = u32::from_le_bytes(h.schema);
        let profile = match u32::from_le_bytes(h.profile) {
            0 => Profile::PublicBase,
            1 if schema == 0 => Profile::Locked,
            _ => return Err(Error::Encoding),
        };
        let count = usize::try_from(u32::from_le_bytes(d.count)).map_err(|_| Error::Bounds)?;
        if !(1..=MAX_CHUNKS).contains(&count)
            || length(h.bytes)? != raw.len()
            || d.stride != 64u32.to_le_bytes()
            || length(d.table_offset)? != 128
            || h.reserved != [0; 4]
            || d.reserved != [0; 32]
        {
            return Err(Error::Encoding);
        }
        let start = 128 + 64 * count;
        if length(d.data_offset)? != start || start > raw.len() {
            return Err(Error::Bounds);
        }
        if h.digest != root(raw, start) {
            return Err(Error::HeaderChecksumMismatch);
        }
        let result = Self {
            raw,
            count,
            profile,
            schema,
        };
        // Check the entire bounded directory before inspecting even the public base.
        let mut end = start;
        for i in 0..count {
            let row = result.row(i)?;
            let entry_index = i as u16;
            let chunk_type = u16::from_le_bytes(row.kind);
            let bounds = Error::ChunkOutOfBounds {
                entry_index,
                chunk_type,
            };
            let off = length(row.offset).map_err(|_| bounds)?;
            let size = length(row.size).map_err(|_| bounds)?;
            valid_entry(chunk_type, u16::from_le_bytes(row.flags), i, profile, size)?;
            if off < start || off > raw.len() {
                return Err(bounds);
            }
            if off < end {
                return Err(Error::OutOfOrderOrOverlap {
                    entry_index,
                    chunk_type,
                });
            }
            if off % 64 != 0 {
                return Err(Error::MisalignedChunk {
                    entry_index,
                    chunk_type,
                });
            }
            if off != aligned(end)?
                || row.ordinal != (i as u32).to_le_bytes()
                || row.reserved != [0; 8]
            {
                return Err(Error::InvalidEntry {
                    entry_index,
                    chunk_type,
                });
            }
            end = off
                .checked_add(size)
                .filter(|n| *n <= raw.len())
                .ok_or(bounds)?;
        }
        if end != raw.len() {
            return Err(Error::Bounds);
        }
        // Only now inspect padding and the digest-checked public text.
        for i in 0..count - 1 {
            let row = result.row(i)?;
            let end = length(row.offset)?
                .checked_add(length(row.size)?)
                .ok_or(Error::Bounds)?;
            if raw
                .get(end..aligned(end)?)
                .ok_or(Error::Bounds)?
                .iter()
                .any(|&byte| byte != 0)
            {
                return Err(Error::InvalidEntry {
                    entry_index: i as u16,
                    chunk_type: u16::from_le_bytes(row.kind),
                });
            }
        }
        if profile == Profile::PublicBase {
            result.base()?;
        }
        Ok(result)
    }
    pub fn open(raw: &'a [u8]) -> Result<Self> {
        let r = Self::indexed(raw)?;
        for i in usize::from(r.profile == Profile::PublicBase)..r.count {
            r.part(i)?;
        }
        Ok(r)
    }
    fn row(&self, i: usize) -> Result<ChunkEntry> {
        if i >= self.count {
            return Err(Error::Bounds);
        }
        read_record(&self.raw[128 + i * 64..192 + i * 64])
    }
    pub fn aligned_entries(&self) -> Option<&'a [ChunkEntry]> {
        <[ChunkEntry]>::ref_from_bytes(&self.raw[128..128 + self.count * 64]).ok()
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn schema(&self) -> u32 {
        self.schema
    }
    pub fn profile(&self) -> Profile {
        self.profile
    }
    pub fn part(&self, i: usize) -> Result<Part<'a>> {
        let row = self.row(i)?;
        let off = length(row.offset)?;
        let end = off.checked_add(length(row.size)?).ok_or(Error::Bounds)?;
        let data = self.raw.get(off..end).ok_or(Error::Bounds)?;
        if *blake3::hash(data).as_bytes() != row.digest {
            return Err(Error::Integrity {
                entry_index: i as u16,
                chunk_type: u16::from_le_bytes(row.kind),
            });
        }
        Ok(Part {
            id: u16::from_le_bytes(row.kind),
            data,
        })
    }
    pub fn base(&self) -> Result<&'a str> {
        if self.profile == Profile::Locked {
            return Err(Error::Locked);
        }
        valid_text(self.part(0)?.data)
    }
}

/// Service boundaries. A file never supplies executable handlers or authority.
pub trait Decryptable {
    fn open_into(&mut self, ordinal: u32, sealed: &[u8], out: &mut [u8]) -> Result<usize>;
}
pub trait SelfHealing {
    fn restore(&self, missing: u32, survivors: &[&[u8]], out: &mut [u8]) -> Result<usize>;
}
pub trait AiSearchable {
    fn local_match(&self, edition: u64, index: &[u8], query: &[i16]) -> Result<bool>;
}
pub trait Metabolic {
    fn placement_hint(&self, declared: &[u8]) -> Result<u32>;
}
pub trait History {
    fn proposal(&self, base: u64, delta: &[u8]) -> Result<u64>;
}
pub trait LivePointer {
    fn approved_revision(&self, digest: &[u8; 32]) -> Result<u64>;
}
/// Scratch survives only for one call. External services must verify authority first.
pub fn with_plaintext<const N: usize, R>(
    provider: &mut impl Decryptable,
    index: u32,
    sealed: &[u8],
    consume: impl FnOnce(&[u8]) -> R,
) -> Result<R> {
    let mut memory = Zeroizing::new([0u8; N]);
    let size = provider.open_into(index, sealed, &mut memory[..])?;
    Ok(consume(memory.get(..size).ok_or(Error::Bounds)?))
}

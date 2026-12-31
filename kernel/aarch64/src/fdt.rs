//! Bounded reader for a flattened device tree (Devicetree Specification v0.4, chapter 5).
//!
//! The blob comes from the previous boot stage and is untrusted: every offset and length is
//! checked and a malformed blob is refused as a whole. The code uses no trait objects or
//! function tables, because the entry code also runs it before relocation.

pub const MAGIC: u32 = 0xd00d_feed;
pub const MAX_BLOB: usize = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 16;
const BEGIN_NODE: u32 = 1;
const END_NODE: u32 = 2;
const PROP: u32 = 3;
const NOP: u32 = 4;
const END: u32 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Header,
    Bounds,
    Structure,
    Cells,
    Missing,
    Capacity,
    Range,
}

fn be32(bytes: &[u8], at: usize) -> Result<u32, Error> {
    let end = at.checked_add(4).ok_or(Error::Bounds)?;
    let b = bytes.get(at..end).ok_or(Error::Bounds)?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn section(bytes: &[u8], offset: u32, len: u32) -> Result<&[u8], Error> {
    let start = offset as usize;
    let end = start.checked_add(len as usize).ok_or(Error::Bounds)?;
    bytes.get(start..end).ok_or(Error::Bounds)
}

/// The NUL-terminated string at `at`, without its terminator.
fn string(bytes: &[u8], at: usize) -> Result<&[u8], Error> {
    let tail = bytes.get(at..).ok_or(Error::Bounds)?;
    let len = tail.iter().position(|b| *b == 0).ok_or(Error::Bounds)?;
    Ok(&tail[..len])
}

/// Total size claimed by the first eight bytes, for sizing the slice before parsing.
pub fn claimed_size(head: &[u8; 8]) -> Result<usize, Error> {
    let size = be32(head, 4)? as usize;
    if be32(head, 0)? != MAGIC || !(40..=MAX_BLOB).contains(&size) {
        return Err(Error::Header);
    }
    Ok(size)
}

#[derive(Clone, Copy)]
pub struct Fdt<'a> {
    structure: &'a [u8],
    strings: &'a [u8],
    reservations: &'a [u8],
}

#[derive(Clone, Copy)]
pub struct Node<'a> {
    /// The root has depth 0.
    pub depth: usize,
    pub name: &'a [u8],
    /// Name of the parent node; empty for the root and its children.
    pub parent: &'a [u8],
    /// Whether a `reg` address of this node is a CPU physical address.
    pub identity: bool,
    address_cells: u32,
    size_cells: u32,
    properties: &'a [u8],
    strings: &'a [u8],
}

#[derive(Clone, Copy)]
struct Level<'a> {
    name: &'a [u8],
    address_cells: u32,
    size_cells: u32,
    identity: bool,
}

impl<'a> Fdt<'a> {
    pub fn new(blob: &'a [u8]) -> Result<Self, Error> {
        let total = be32(blob, 4)?;
        if be32(blob, 0)? != MAGIC
            || total as usize != blob.len()
            || blob.len() > MAX_BLOB
            || be32(blob, 20)? < 17
            || be32(blob, 24)? > 17
        {
            return Err(Error::Header);
        }
        let (structure, reserve) = (be32(blob, 8)?, be32(blob, 16)?);
        if !structure.is_multiple_of(4) || !reserve.is_multiple_of(8) {
            return Err(Error::Header);
        }
        Ok(Self {
            structure: section(blob, structure, be32(blob, 36)?)?,
            strings: section(blob, be32(blob, 12)?, be32(blob, 32)?)?,
            reservations: blob.get(reserve as usize..).ok_or(Error::Bounds)?,
        })
    }

    /// Entry `index` of the memory reservation block, or `None` at its terminator.
    pub fn reservation(&self, index: usize) -> Result<Option<(u64, u64)>, Error> {
        let at = index.checked_mul(16).ok_or(Error::Bounds)?;
        let start = cells(self.reservations, at, 2)?;
        let len = cells(self.reservations, at + 8, 2)?;
        Ok((start != 0 || len != 0).then_some((start, len)))
    }

    /// Visit every node in order. The complete structure block is validated on the way.
    pub fn visit(&self, mut f: impl FnMut(&Node<'a>) -> Result<(), Error>) -> Result<(), Error> {
        let s = self.structure;
        let root = Level {
            name: b"",
            address_cells: 2,
            size_cells: 1,
            identity: true,
        };
        let mut levels = [root; MAX_DEPTH + 1];
        let (mut at, mut depth, mut seen_root) = (0usize, 0usize, false);
        loop {
            let token = be32(s, at)?;
            at += 4;
            match token {
                NOP => {}
                BEGIN_NODE => {
                    if depth == MAX_DEPTH || (depth == 0 && seen_root) {
                        return Err(Error::Structure);
                    }
                    seen_root = true;
                    let name = string(s, at)?;
                    at = align4(at + name.len() + 1);
                    let start = at;
                    at = self.skip_properties(at)?;
                    let parent = levels[depth];
                    let node = Node {
                        depth,
                        name,
                        parent: parent.name,
                        identity: parent.identity,
                        address_cells: parent.address_cells,
                        size_cells: parent.size_cells,
                        properties: s.get(start..at).ok_or(Error::Bounds)?,
                        strings: self.strings,
                    };
                    f(&node)?;
                    let bus = match node.property(b"ranges")? {
                        // shortcut: only an empty `ranges` counts as identity; a bus with an
                        // explicit translation needs real translation code before it is used.
                        Some(value) => value.is_empty(),
                        None => depth == 0,
                    };
                    depth += 1;
                    levels[depth] = Level {
                        name,
                        address_cells: node.cell_count(b"#address-cells", 2)?,
                        size_cells: node.cell_count(b"#size-cells", 1)?,
                        identity: parent.identity && bus,
                    };
                }
                END_NODE => depth = depth.checked_sub(1).ok_or(Error::Structure)?,
                END if depth == 0 && seen_root => return Ok(()),
                _ => return Err(Error::Structure),
            }
        }
    }

    fn skip_properties(&self, mut at: usize) -> Result<usize, Error> {
        loop {
            match be32(self.structure, at)? {
                NOP => at += 4,
                PROP => {
                    let len = be32(self.structure, at + 4)?;
                    string(self.strings, be32(self.structure, at + 8)? as usize)?;
                    let end = (at + 12).checked_add(len as usize).ok_or(Error::Bounds)?;
                    if end > self.structure.len() {
                        return Err(Error::Bounds);
                    }
                    at = align4(end);
                }
                _ => return Ok(at),
            }
        }
    }
}

fn align4(value: usize) -> usize {
    (value + 3) & !3
}

/// `count` big-endian cells at byte offset `at`; more than two cells never fit an address.
fn cells(bytes: &[u8], at: usize, count: u32) -> Result<u64, Error> {
    match count {
        0 => Ok(0),
        1 => Ok(u64::from(be32(bytes, at)?)),
        2 => Ok(u64::from(be32(bytes, at)?) << 32 | u64::from(be32(bytes, at + 4)?)),
        _ => Err(Error::Cells),
    }
}

impl<'a> Node<'a> {
    pub fn property(&self, name: &[u8]) -> Result<Option<&'a [u8]>, Error> {
        let mut at = 0;
        while at < self.properties.len() {
            if be32(self.properties, at)? == NOP {
                at += 4;
                continue;
            }
            let len = be32(self.properties, at + 4)? as usize;
            let key = string(self.strings, be32(self.properties, at + 8)? as usize)?;
            let value = self.properties.get(at + 12..at + 12 + len);
            if key == name {
                return value.map(Some).ok_or(Error::Bounds);
            }
            at = align4(at + 12 + len);
        }
        Ok(None)
    }

    fn cell_count(&self, name: &[u8], default: u32) -> Result<u32, Error> {
        match self.property(name)? {
            Some(value) if value.len() == 4 => be32(value, 0),
            Some(_) => Err(Error::Cells),
            None => Ok(default),
        }
    }

    pub fn compatible(&self, wanted: &[u8]) -> Result<bool, Error> {
        Ok(self
            .property(b"compatible")?
            .is_some_and(|list| list.split(|b| *b == 0).any(|entry| entry == wanted)))
    }

    /// Range `index` of `reg`, or `None` past its end.
    pub fn reg(&self, index: usize) -> Result<Option<(u64, u64)>, Error> {
        let Some(value) = self.property(b"reg")? else {
            return Ok(None);
        };
        if self.address_cells > 2 || self.size_cells > 2 {
            return Err(Error::Cells);
        }
        let address = self.address_cells as usize * 4;
        let stride = address + self.size_cells as usize * 4;
        if stride == 0 || !value.len().is_multiple_of(stride) {
            return Err(Error::Cells);
        }
        let at = index.checked_mul(stride).ok_or(Error::Bounds)?;
        if at >= value.len() {
            return Ok(None);
        }
        Ok(Some((
            cells(value, at, self.address_cells)?,
            cells(value, at + address, self.size_cells)?,
        )))
    }
}

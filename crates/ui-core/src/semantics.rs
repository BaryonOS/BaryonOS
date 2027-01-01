//! SEM1 semantic node model, snapshot codec and chunk assembler (U04 slice S1).
//!
//! Pure data: no capability, syscall, IPC, allocation or `unsafe`. The design is
//! `docs/implementation/U04-ACCESSIBILITY-BROKER.md` sections 5 and 6. A decoded
//! snapshot proves no identity; the transport binding (sender, surface epoch) is S3.
//!
//! # Snapshot body (little-endian)
//!
//! ```text
//! u16 node_count, then node_count nodes:
//!   off  size  field
//!    0    4    id
//!    4    4    parent (0 only for the first node, the root)
//!    8    4    states bit set (unknown bits refused)
//!   12    1    role (table 5.2, 1..=37)
//!   13    1    actions bit set (unknown bits refused)
//!   14    1    live (0 off, 1 polite, 2 assertive)
//!   15    2    presence bit set (unknown bits refused)
//!   17   16    bounds x, y, width, height (u32 each, surface-local)
//!   33    2    label length, then label UTF-8
//!   then, only for each presence bit that is set, in bit order:
//!   bit 0  description: u16 length + UTF-8
//!   bit 1  value:       u16 length + UTF-8
//!   bit 2  selection:   u32 start, u32 end (byte offsets into value)
//!   bit 3  range:       i64 current, i64 min, i64 max
//!   bit 4  labelled_by: u32
//!   bit 5  described_by: u32
//!   bit 6  controls:    u32
//!   bit 7  level:       u8
//!   bit 8  position:    u32 index, u32 set size
//! ```
//!
//! Every [`Node`] value has exactly one encoding. Decoding is exact: truncation,
//! trailing bytes and unknown role, live, state, action or presence values are
//! refused. [`encode`] and [`decode`] share one validator, so the encoder never
//! produces a snapshot the decoder refuses.

use core::ops::BitOr;

pub const MAX_NODES: usize = 512;
pub const MAX_LABEL: usize = 256;
pub const MAX_DESCRIPTION: usize = 256;
pub const MAX_VALUE: usize = 1024;
/// Sum of all label, description and value bytes in one snapshot.
pub const MAX_SNAPSHOT_TEXT: usize = 256 * 1024;
/// Body bytes per SEM1 message, as SUR1 (`ui/surface-protocol`).
pub const CHUNK: usize = 208;

const NODE_FIXED: usize = 35;
const NODE_OPTIONAL: usize = 2 + 2 + 8 + 24 + 4 + 4 + 4 + 1 + 8;
/// Largest valid snapshot body: the count, every node with every optional field
/// present, and the whole text budget. Text is counted once in
/// `MAX_SNAPSHOT_TEXT`; the length prefixes are in the per-node bytes. A larger
/// `byte_count` cannot carry a valid snapshot, so `begin` refuses it up front.
pub const MAX_SNAPSHOT_BYTES: usize =
    2 + MAX_NODES * (NODE_FIXED + NODE_OPTIONAL) + MAX_SNAPSHOT_TEXT;

const PRESENCE_ALL: u16 = (1 << 9) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Encode output buffer too small.
    Buffer,
    /// Decode output node slice too small.
    Capacity,
    Truncated,
    Trailing,
    Presence,
    Utf8,
    Role,
    States,
    Actions,
    Live,
    NodeCount,
    Id,
    DuplicateId,
    Root,
    Parent,
    Relation,
    Label,
    Description,
    Value,
    TotalText,
    Bounds,
    Range,
    Selection,
    Position,
    Level,
    /// INV-7: a sensitive node carries a value, selection or range, or
    /// advertises set-value; a secure field lacks the sensitive state; or
    /// has-content is set on a non-sensitive node.
    Sensitive,
    Focus,
    /// Assembler: generation 0.
    Generation,
    /// Assembler: generation not newer than the active or committed one, or a
    /// chunk or commit for another generation.
    Stale,
    /// Assembler: chunk or commit without an active transfer.
    Sequence,
    Offset,
    Chunk,
    Incomplete,
    Size,
}

fn ensure(ok: bool, error: Error) -> Result<(), Error> {
    if ok {
        Ok(())
    } else {
        Err(error)
    }
}

/// Roles of design table 5.2, numbered from 1 in table order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Role {
    Window = 1,
    Dialog,
    AlertDialog,
    Region,
    #[default]
    Group,
    Toolbar,
    MenuBar,
    Heading,
    Separator,
    Button,
    ToggleButton,
    CheckBox,
    Radio,
    Switch,
    Link,
    MenuItem,
    Tab,
    Slider,
    SpinButton,
    Text,
    TextField,
    SecureTextField,
    TextEditor,
    Document,
    List,
    ListItem,
    Tree,
    TreeItem,
    Grid,
    Row,
    Cell,
    TabList,
    Status,
    Alert,
    ProgressBar,
    Log,
    Timer,
}
impl Role {
    pub const ALL: [Role; 37] = [
        Role::Window,
        Role::Dialog,
        Role::AlertDialog,
        Role::Region,
        Role::Group,
        Role::Toolbar,
        Role::MenuBar,
        Role::Heading,
        Role::Separator,
        Role::Button,
        Role::ToggleButton,
        Role::CheckBox,
        Role::Radio,
        Role::Switch,
        Role::Link,
        Role::MenuItem,
        Role::Tab,
        Role::Slider,
        Role::SpinButton,
        Role::Text,
        Role::TextField,
        Role::SecureTextField,
        Role::TextEditor,
        Role::Document,
        Role::List,
        Role::ListItem,
        Role::Tree,
        Role::TreeItem,
        Role::Grid,
        Role::Row,
        Role::Cell,
        Role::TabList,
        Role::Status,
        Role::Alert,
        Role::ProgressBar,
        Role::Log,
        Role::Timer,
    ];
    pub fn from_u8(value: u8) -> Result<Self, Error> {
        let index = usize::from(value).wrapping_sub(1);
        Self::ALL.get(index).copied().ok_or(Error::Role)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct States(u32);
impl States {
    pub const NONE: Self = Self(0);
    pub const FOCUSED: Self = Self(1 << 0);
    pub const ENABLED: Self = Self(1 << 1);
    pub const READ_ONLY: Self = Self(1 << 2);
    pub const SELECTED: Self = Self(1 << 3);
    pub const CHECKED: Self = Self(1 << 4);
    pub const MIXED: Self = Self(1 << 5);
    pub const EXPANDED: Self = Self(1 << 6);
    pub const COLLAPSED: Self = Self(1 << 7);
    pub const PRESSED: Self = Self(1 << 8);
    pub const BUSY: Self = Self(1 << 9);
    pub const INVALID: Self = Self(1 << 10);
    pub const REQUIRED: Self = Self(1 << 11);
    pub const MODAL: Self = Self(1 << 12);
    pub const SENSITIVE: Self = Self(1 << 13);
    /// A sensitive field holds input, without its value, characters or length
    /// (INV-7). Valid only together with [`States::SENSITIVE`]; elsewhere the
    /// value itself shows whether there is content.
    pub const HAS_CONTENT: Self = Self(1 << 14);
    const ALL: u32 = (1 << 15) - 1;
    pub fn from_bits(bits: u32) -> Result<Self, Error> {
        ensure(bits & !Self::ALL == 0, Error::States)?;
        Ok(Self(bits))
    }
    pub const fn bits(self) -> u32 {
        self.0
    }
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}
impl BitOr for States {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions(u8);
impl Actions {
    pub const NONE: Self = Self(0);
    pub const ACTIVATE: Self = Self(1 << 0);
    pub const SET_VALUE: Self = Self(1 << 1);
    pub const INCREMENT: Self = Self(1 << 2);
    pub const DECREMENT: Self = Self(1 << 3);
    pub const EXPAND: Self = Self(1 << 4);
    pub const COLLAPSE: Self = Self(1 << 5);
    pub const SCROLL_INTO_VIEW: Self = Self(1 << 6);
    const ALL: u8 = (1 << 7) - 1;
    pub fn from_bits(bits: u8) -> Result<Self, Error> {
        ensure(bits & !Self::ALL == 0, Error::Actions)?;
        Ok(Self(bits))
    }
    pub const fn bits(self) -> u8 {
        self.0
    }
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}
impl BitOr for Actions {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Live {
    #[default]
    Off = 0,
    Polite = 1,
    Assertive = 2,
}
impl Live {
    pub fn from_u8(value: u8) -> Result<Self, Error> {
        match value {
            0 => Ok(Live::Off),
            1 => Ok(Live::Polite),
            2 => Ok(Live::Assertive),
            _ => Err(Error::Live),
        }
    }
}

/// Surface-local rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// One SEM1 node (design table 5.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Node<'a> {
    pub id: u32,
    pub parent: u32,
    pub role: Role,
    pub states: States,
    pub actions: Actions,
    pub label: &'a str,
    pub description: Option<&'a str>,
    pub value: Option<&'a str>,
    pub bounds: Rect,
    /// Byte offsets into `value`, on character boundaries.
    pub selection: Option<(u32, u32)>,
    /// (current, min, max).
    pub range: Option<(i64, i64, i64)>,
    pub live: Live,
    pub labelled_by: Option<u32>,
    pub described_by: Option<u32>,
    pub controls: Option<u32>,
    pub level: Option<u8>,
    /// (index, set size).
    pub position: Option<(u32, u32)>,
}

/// The single validator behind [`encode`], [`decode`] and [`check`].
pub fn validate(nodes: &[Node], surface: (u32, u32)) -> Result<(), Error> {
    rules(nodes.len(), nodes.iter().copied(), surface)
}

fn rules<'a>(
    count: usize,
    nodes: impl Iterator<Item = Node<'a>> + Clone,
    surface: (u32, u32),
) -> Result<(), Error> {
    ensure((1..=MAX_NODES).contains(&count), Error::NodeCount)?;
    let mut ids = [0; MAX_NODES];
    for (id, node) in ids.iter_mut().zip(nodes.clone()) {
        *id = node.id;
    }
    let ids = &ids[..count];
    let mut text = 0;
    let mut focused = false;
    for (index, node) in nodes.enumerate() {
        let earlier = &ids[..index];
        ensure(node.id != 0, Error::Id)?;
        ensure(!earlier.contains(&node.id), Error::DuplicateId)?;
        if index == 0 {
            ensure(node.parent == 0, Error::Root)?;
        } else {
            ensure(node.parent != 0, Error::Root)?;
            // Parent precedes child, which also makes the tree acyclic.
            ensure(earlier.contains(&node.parent), Error::Parent)?;
        }
        let relations = [node.labelled_by, node.described_by, node.controls];
        for target in relations.into_iter().flatten() {
            ensure(target != node.id, Error::Relation)?;
            ensure(ids.contains(&target), Error::Relation)?;
        }
        let description = node.description.map_or(0, str::len);
        let value = node.value.map_or(0, str::len);
        ensure(node.label.len() <= MAX_LABEL, Error::Label)?;
        ensure(description <= MAX_DESCRIPTION, Error::Description)?;
        ensure(value <= MAX_VALUE, Error::Value)?;
        text += node.label.len() + description + value;
        let b = node.bounds;
        let right = b.x.checked_add(b.width);
        let bottom = b.y.checked_add(b.height);
        let inside =
            right.is_some_and(|r| r <= surface.0) && bottom.is_some_and(|r| r <= surface.1);
        ensure(inside, Error::Bounds)?;
        if let Some((current, min, max)) = node.range {
            ensure(min <= current && current <= max, Error::Range)?;
        }
        let sensitive = node.states.contains(States::SENSITIVE);
        let has_content = node.states.contains(States::HAS_CONTENT);
        ensure(sensitive || !has_content, Error::Sensitive)?;
        if sensitive {
            ensure(node.value.is_none(), Error::Sensitive)?;
            ensure(node.selection.is_none(), Error::Sensitive)?;
            // A range would expose a length; set-value has no provenance rules
            // until S3 (B on #824, K1 and K2), so both fail closed.
            ensure(node.range.is_none(), Error::Sensitive)?;
            ensure(!node.actions.contains(Actions::SET_VALUE), Error::Sensitive)?;
        }
        ensure(
            node.role != Role::SecureTextField || sensitive,
            Error::Sensitive,
        )?;
        if let Some((start, end)) = node.selection {
            let value = node.value.ok_or(Error::Selection)?;
            ensure(start <= end, Error::Selection)?;
            let on_boundary = |offset: u32| value.is_char_boundary(offset as usize);
            ensure(on_boundary(start) && on_boundary(end), Error::Selection)?;
        }
        if let Some((index, size)) = node.position {
            ensure(index < size, Error::Position)?;
        }
        if let Some(level) = node.level {
            ensure((1..=9).contains(&level), Error::Level)?;
        }
        if node.states.contains(States::FOCUSED) {
            ensure(!focused, Error::Focus)?;
            focused = true;
        }
    }
    ensure(text <= MAX_SNAPSHOT_TEXT, Error::TotalText)
}

struct Writer<'o> {
    out: &'o mut [u8],
    pos: usize,
}
impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let end = self.pos + bytes.len();
        let slot = self.out.get_mut(self.pos..end).ok_or(Error::Buffer)?;
        slot.copy_from_slice(bytes);
        self.pos = end;
        Ok(())
    }
    fn u32(&mut self, value: u32) -> Result<(), Error> {
        self.put(&value.to_le_bytes())
    }
    fn text(&mut self, text: &str) -> Result<(), Error> {
        // Validated lengths are at most MAX_VALUE, so they fit a u16.
        self.put(&(text.len() as u16).to_le_bytes())?;
        self.put(text.as_bytes())
    }
}

/// Validates `nodes` against a `surface` of (width, height) and writes the
/// snapshot body to `out`. Returns the number of bytes written.
pub fn encode(nodes: &[Node], surface: (u32, u32), out: &mut [u8]) -> Result<usize, Error> {
    validate(nodes, surface)?;
    let mut w = Writer { out, pos: 0 };
    w.put(&(nodes.len() as u16).to_le_bytes())?;
    for n in nodes {
        let presence = [
            n.description.is_some(),
            n.value.is_some(),
            n.selection.is_some(),
            n.range.is_some(),
            n.labelled_by.is_some(),
            n.described_by.is_some(),
            n.controls.is_some(),
            n.level.is_some(),
            n.position.is_some(),
        ]
        .iter()
        .enumerate()
        .fold(0u16, |bits, (bit, &set)| bits | (u16::from(set) << bit));
        w.u32(n.id)?;
        w.u32(n.parent)?;
        w.u32(n.states.bits())?;
        w.put(&[n.role as u8, n.actions.bits(), n.live as u8])?;
        w.put(&presence.to_le_bytes())?;
        for v in [n.bounds.x, n.bounds.y, n.bounds.width, n.bounds.height] {
            w.u32(v)?;
        }
        w.text(n.label)?;
        if let Some(text) = n.description {
            w.text(text)?;
        }
        if let Some(text) = n.value {
            w.text(text)?;
        }
        if let Some((start, end)) = n.selection {
            w.u32(start)?;
            w.u32(end)?;
        }
        if let Some(range) = n.range {
            for v in [range.0, range.1, range.2] {
                w.put(&v.to_le_bytes())?;
            }
        }
        for id in [n.labelled_by, n.described_by, n.controls]
            .into_iter()
            .flatten()
        {
            w.u32(id)?;
        }
        if let Some(level) = n.level {
            w.put(&[level])?;
        }
        if let Some((index, size)) = n.position {
            w.u32(index)?;
            w.u32(size)?;
        }
    }
    Ok(w.pos)
}

#[derive(Clone)]
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + n)
            .ok_or(Error::Truncated)?;
        self.pos += n;
        Ok(slice)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        self.array().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        self.array().map(u32::from_le_bytes)
    }
    fn i64(&mut self) -> Result<i64, Error> {
        self.array().map(i64::from_le_bytes)
    }
    fn text(&mut self) -> Result<&'a str, Error> {
        let length = usize::from(self.u16()?);
        core::str::from_utf8(self.take(length)?).map_err(|_| Error::Utf8)
    }
}

fn read_node<'a>(r: &mut Reader<'a>) -> Result<Node<'a>, Error> {
    let id = r.u32()?;
    let parent = r.u32()?;
    let states = States::from_bits(r.u32()?)?;
    let role = Role::from_u8(r.u8()?)?;
    let actions = Actions::from_bits(r.u8()?)?;
    let live = Live::from_u8(r.u8()?)?;
    let presence = r.u16()?;
    ensure(presence & !PRESENCE_ALL == 0, Error::Presence)?;
    let has = |bit: u16| presence & (1 << bit) != 0;
    let bounds = Rect {
        x: r.u32()?,
        y: r.u32()?,
        width: r.u32()?,
        height: r.u32()?,
    };
    let label = r.text()?;
    let description = if has(0) { Some(r.text()?) } else { None };
    let value = if has(1) { Some(r.text()?) } else { None };
    let selection = if has(2) {
        Some((r.u32()?, r.u32()?))
    } else {
        None
    };
    let range = if has(3) {
        Some((r.i64()?, r.i64()?, r.i64()?))
    } else {
        None
    };
    let labelled_by = if has(4) { Some(r.u32()?) } else { None };
    let described_by = if has(5) { Some(r.u32()?) } else { None };
    let controls = if has(6) { Some(r.u32()?) } else { None };
    let level = if has(7) { Some(r.u8()?) } else { None };
    let position = if has(8) {
        Some((r.u32()?, r.u32()?))
    } else {
        None
    };
    Ok(Node {
        id,
        parent,
        role,
        states,
        actions,
        label,
        description,
        value,
        bounds,
        selection,
        range,
        live,
        labelled_by,
        described_by,
        controls,
        level,
        position,
    })
}

/// Decodes and validates a snapshot body for a `surface` of (width, height)
/// into `out`. Returns the node count. On error the contents of `out` are
/// unspecified and must be discarded.
pub fn decode<'a>(
    bytes: &'a [u8],
    surface: (u32, u32),
    out: &mut [Node<'a>],
) -> Result<usize, Error> {
    let mut r = Reader { bytes, pos: 0 };
    let count = usize::from(r.u16()?);
    ensure(count <= out.len(), Error::Capacity)?;
    for slot in &mut out[..count] {
        *slot = read_node(&mut r)?;
    }
    ensure(r.pos == bytes.len(), Error::Trailing)?;
    validate(&out[..count], surface)?;
    Ok(count)
}

/// What [`decode`] says of `bytes` with room for [`MAX_NODES`] nodes, without that room.
pub fn check(bytes: &[u8], surface: (u32, u32)) -> Result<usize, Error> {
    let mut r = Reader { bytes, pos: 0 };
    let count = usize::from(r.u16()?);
    ensure(count <= MAX_NODES, Error::Capacity)?;
    let mut again = r.clone();
    for _ in 0..count {
        read_node(&mut r)?;
    }
    ensure(r.pos == bytes.len(), Error::Trailing)?;
    // Every node was readable just now.
    let nodes = (0..count).map_while(move |_| read_node(&mut again).ok());
    rules(count, nodes, surface)?;
    Ok(count)
}

/// Reassembles one snapshot body from ordered chunks into a caller buffer,
/// following the SUR1 chunk rules. A refused call changes no state.
pub struct Assembler<'b> {
    buffer: &'b mut [u8],
    retired: u64,
    active: u64,
    length: usize,
    received: usize,
}
impl<'b> Assembler<'b> {
    pub fn new(buffer: &'b mut [u8]) -> Self {
        Self {
            buffer,
            retired: 0,
            active: 0,
            length: 0,
            received: 0,
        }
    }
    /// Cancel any unfinished snapshot without allowing its generation to be replayed.
    /// Nothing is left in the buffer, also not of a complete one. An empty buffer costs nothing,
    /// so a flood costs one erasure.
    pub fn discard(&mut self) {
        self.retired = self.retired.max(self.active);
        self.restart();
    }
    /// As [`Self::discard`], but the unfinished generation may come again: for a reader that
    /// asks for it again, from a side that it trusts. A complete one stays refused.
    pub fn restart(&mut self) {
        if self.length == 0 {
            return;
        }
        self.buffer.fill(0);
        self.active = 0;
        self.length = 0;
        self.received = 0;
    }
    /// Starts `generation`; a newer generation replaces an unfinished one.
    pub fn begin(&mut self, generation: u64, byte_count: u32) -> Result<(), Error> {
        ensure(generation != 0, Error::Generation)?;
        ensure(generation > self.retired, Error::Stale)?;
        ensure(generation > self.active, Error::Stale)?;
        let length = byte_count as usize;
        ensure(length != 0, Error::Size)?;
        ensure(length <= MAX_SNAPSHOT_BYTES, Error::Size)?;
        ensure(length <= self.buffer.len(), Error::Size)?;
        self.active = generation;
        self.length = length;
        self.received = 0;
        Ok(())
    }
    /// Accepts exactly `min(CHUNK, remaining)` bytes at the next offset.
    pub fn chunk(&mut self, generation: u64, offset: u32, data: &[u8]) -> Result<(), Error> {
        ensure(self.active != 0, Error::Sequence)?;
        ensure(generation == self.active, Error::Stale)?;
        ensure(offset as usize == self.received, Error::Offset)?;
        let remaining = self.length - self.received;
        ensure(remaining != 0, Error::Chunk)?;
        ensure(data.len() == remaining.min(CHUNK), Error::Chunk)?;
        self.buffer[self.received..self.received + data.len()].copy_from_slice(data);
        self.received += data.len();
        Ok(())
    }
    /// Returns the complete body; later generations must be newer.
    pub fn commit(&mut self, generation: u64) -> Result<&[u8], Error> {
        ensure(self.active != 0, Error::Sequence)?;
        ensure(generation == self.active, Error::Stale)?;
        ensure(self.received == self.length, Error::Incomplete)?;
        self.retired = generation;
        self.active = 0;
        Ok(&self.buffer[..self.length])
    }
}

pub mod store;
pub mod wire;

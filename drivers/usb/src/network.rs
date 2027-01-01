#![forbid(unsafe_code)]

//! Talks to a USB network adapter of the open class: NCM, many frames in one transfer, or ECM,
//! one frame in each.
//!
//! No I/O: [`Adapter`] says what to send next and judges the answers. Everything from the device
//! is untrusted. Section numbers refer to "Network Control Model Devices", revision 1.0 with
//! errata 1, or with the letter E to "Ethernet Control Model Devices", revision 1.2.
//!
//! The adapter gets an address that the computer chose, and nothing here reads its own one. One
//! that cannot take another address is asked for every frame, and [`Adapter::frame`] leaves out
//! those for others.
//!
//! Limits:
//! - Only the 16-bit form of NCM, without checksums, and one frame in each block that is sent.
//! - An adapter that is also something else, for example a card reader, is not used.
//! - Not the endpoints of USB 3.

use crate::boot_interface::{endpoint_mask, Speed};
use crate::DescriptorIter;
use core::ops::Range;

pub const MIN_FRAME_BYTES: usize = 14;
/// Longest frame, without its checksum.
pub const MAX_FRAME_BYTES: usize = 1514;
/// Room that [`Adapter::pack`] needs.
pub const SEND_BYTES: usize = 4096;
/// Least room for what one transfer receives. NCM needs this much (6.2.7).
pub const MIN_RECEIVE_BYTES: u16 = 2048;
/// Most bytes of an answer to a [`Control`].
pub const ANSWER_BYTES: usize = PARAMETER_BYTES;
/// Most frames from one transfer. The ones after it are dropped.
pub const MAX_FRAMES: u8 = 64;

/// Shortest frame on the wire without its checksum. Shorter ones are filled up with zeros.
const WIRE_BYTES: usize = 60;
const PARAMETER_BYTES: usize = 28;
const HEADER: usize = 12;
/// A table with one frame and the empty entry that ends it.
const TABLE: usize = 16;
/// Most tables in one block.
const MAX_TABLES: u8 = 16;
/// Frames for everybody and for groups. NCM and ECM share the numbers (E 6.2.4).
const FILTER_OWN: u8 = 1 << 3 | 1 << 2 | 1 << 1;
const FILTER_ALL: u8 = FILTER_OWN | 1;

// What an NCM adapter can do (table 5-2).
const CAN_FILTER: u8 = 1;
const CAN_ADDRESS: u8 = 1 << 1;
const CAN_DATAGRAM: u8 = 1 << 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Model {
    Ncm,
    Ecm,
}

/// The network function of a device that is nothing else.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Network {
    pub model: Model,
    pub configuration_value: u8,
    /// Gets every [`Control`], and its interrupt endpoint reports about the cable.
    pub control_interface: u8,
    pub data_interface: u8,
    /// The setting of the data interface that has endpoints. Setting 0 has none.
    pub alternate: u8,
    /// Interrupt endpoint, with bit 7 set.
    pub notify: u8,
    pub notify_packet: u16,
    pub notify_interval: u8,
    /// Bulk endpoint to the computer, with bit 7 set.
    pub input: u8,
    /// Bulk endpoint to the device.
    pub output: u8,
    /// Packet of both bulk endpoints.
    pub packet: u16,
    capabilities: u8,
}

/// Where [`select`] is in the configuration.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Part {
    Before,
    Control,
    /// Setting 0 of the data interface.
    Idle,
    /// The setting with the endpoints.
    Data,
    /// A later setting, which is not used.
    Other,
}

/// Finds the network function in one whole configuration. Adapters often have more than one
/// configuration and put the open class in a later one, so the caller asks for each.
pub fn select(bytes: &[u8], speed: Speed) -> Option<Network> {
    let (head, rest) = bytes.split_first_chunk::<9>()?;
    let &[9, 2, low, high, 2, configuration_value, _, _, _] = head else {
        return None;
    };
    if usize::from(u16::from_le_bytes([low, high])) != bytes.len() || configuration_value == 0 {
        return None;
    }
    let mut part = Part::Before;
    let mut expected = 0;
    let mut addresses = 0;
    let mut control = None;
    let mut data = None;
    let mut alternate = None;
    let (mut notify, mut input, mut output) = (None, None, None);
    let (mut ethernet, mut capabilities) = (false, None);
    for descriptor in DescriptorIter::new(rest) {
        let raw = descriptor.ok()?.raw_bytes();
        match raw[1] {
            2 => return None,
            4 => {
                let &[9, _, number, setting, endpoints, class, subclass, protocol, _] = raw else {
                    return None;
                };
                if expected != 0 {
                    return None;
                }
                expected = endpoints;
                part = match (class, subclass, part) {
                    (2, 6 | 13, Part::Before) if setting == 0 && protocol == 0 => {
                        let model = if subclass == 13 {
                            Model::Ncm
                        } else {
                            Model::Ecm
                        };
                        control = Some((number, model));
                        Part::Control
                    }
                    // The default setting has no endpoints, so nothing moves before the start
                    // (5.3, E 3.3).
                    (10, _, Part::Control) if setting == 0 && endpoints == 0 => {
                        data = Some(number).filter(|data| control.is_some_and(|(c, _)| c != *data));
                        Part::Idle
                    }
                    (10, _, Part::Idle) if setting != 0 && data == Some(number) => {
                        alternate = Some(setting);
                        Part::Data
                    }
                    (10, _, Part::Data | Part::Other) if data == Some(number) => Part::Other,
                    _ => return None,
                };
            }
            // Functional descriptors: Ethernet (E 5.4) and NCM (5.2.1).
            0x24 if part == Part::Control => match raw {
                [13, _, 0x0f, _, _, _, _, _, low, high, ..] => {
                    let longest = usize::from(u16::from_le_bytes([*low, *high]));
                    if ethernet || longest < MAX_FRAME_BYTES {
                        return None;
                    }
                    ethernet = true;
                }
                [6, _, 0x1a, 0, 1, can] => {
                    if capabilities.replace(*can).is_some() {
                        return None;
                    }
                }
                _ => {}
            },
            5 => {
                expected = expected.checked_sub(1)?;
                if part == Part::Other {
                    continue;
                }
                let &[7, _, address, attributes, low, high, interval] = raw else {
                    return None;
                };
                let mask = endpoint_mask(address, attributes);
                let packet = u16::from_le_bytes([low, high]);
                if address & 15 == 0 || address & 0x70 != 0 || addresses & mask != 0 {
                    return None;
                }
                addresses |= mask;
                let inward = address & 0x80 != 0;
                // USB 2.0, 5.7.3, 5.8.3 and table 9-13.
                let twice = match (part, attributes & 3, speed) {
                    (Part::Control, 3, Speed::Full | Speed::High) if inward => {
                        let most = if speed == Speed::High { 1024 } else { 64 };
                        // A notification starts with eight bytes.
                        if !(8..=most).contains(&packet) || interval == 0 {
                            return None;
                        }
                        notify.replace((address, packet, interval)).is_some()
                    }
                    (Part::Data, 2, Speed::High) if packet == 512 => {
                        let place = if inward { &mut input } else { &mut output };
                        place.replace((address, packet)).is_some()
                    }
                    (Part::Data, 2, Speed::Full) if matches!(packet, 8 | 16 | 32 | 64) => {
                        let place = if inward { &mut input } else { &mut output };
                        place.replace((address, packet)).is_some()
                    }
                    _ => return None,
                };
                if twice {
                    return None;
                }
            }
            _ => {}
        }
    }
    let (control_interface, model) = control?;
    let (notify, notify_packet, notify_interval) = notify?;
    let ((input, packet), (output, other)) = (input?, output?);
    let network = Network {
        model,
        configuration_value,
        control_interface,
        data_interface: data?,
        alternate: alternate?,
        notify,
        notify_packet,
        notify_interval,
        input,
        output,
        packet,
        capabilities: match model {
            Model::Ncm => capabilities?,
            Model::Ecm => CAN_FILTER,
        },
    };
    (expected == 0 && ethernet && packet == other).then_some(network)
}

/// A control request for the adapter, one of those that [`Adapter`] makes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Control {
    setup: [u8; 8],
    data: [u8; 6],
}

impl Control {
    pub const fn setup(&self) -> [u8; 8] {
        self.setup
    }

    /// What to send after it. Nothing when the adapter answers, with at most [`ANSWER_BYTES`].
    pub fn data(&self) -> &[u8] {
        let length = usize::from(self.setup[6]);
        self.data.get(..length).unwrap_or(&[])
    }
}

/// What to do next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// Send this, then call [`Adapter::finished`].
    Control(Control),
    /// Choose the setting [`Network::alternate`] of the data interface and get its endpoints
    /// ready, then call [`Adapter::finished`].
    Open,
    /// The cable came out. Stop both bulk endpoints, let the packets in them go and choose
    /// setting 0 of the data interface, then call [`Adapter::finished`]. That empties the
    /// adapter, so that no frame of one network arrives in another.
    Close,
    /// Nothing: frames can go both ways.
    Run,
}

/// How a step ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome<'a> {
    /// It is done, with this answer. It must be a copy that the device cannot change any more.
    Done(&'a [u8]),
    /// The adapter refused the request.
    Stalled,
    /// Another error, or no end within the limit of the caller.
    Failed,
}

/// Why an adapter is not used any more. It stays so until it is set up from the beginning.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gone {
    /// It failed, or refused what every adapter must do.
    Broken,
    /// It asks for blocks that do not fit.
    Blocks,
    /// The caller did something that was not asked.
    Order,
}

/// What is known about the cable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Link {
    /// The adapter said nothing yet. Some never do, so frames can go.
    Unknown,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Task {
    Parameters,
    Size,
    Datagram,
    Address,
    Open,
    Filter,
    Run,
    Close,
    Gone(Gone),
}

/// Where the next frame of a block is described.
#[derive(Clone, Copy, Debug, Default)]
struct Cursor {
    /// End of the block.
    end: usize,
    /// Next entry, and the end of its table.
    entry: usize,
    table_end: usize,
    /// Next table, or 0.
    table: usize,
    tables: u8,
    frames: u8,
}

/// One adapter, from the moment that its configuration is set.
#[derive(Debug)]
pub struct Adapter {
    network: Network,
    address: [u8; 6],
    receive: u16,
    task: Task,
    link: Link,
    /// The adapter took our address.
    named: bool,
    /// Frames for our address come.
    reachable: bool,
    /// The cable came out while a request was under way.
    lost: bool,
    /// The next notification is the rest of the one before it.
    rest: bool,
    sequence: u16,
    /// Where the table and the frame go in a block that is sent.
    table_at: usize,
    frame_at: usize,
    /// Greatest block that the adapter takes.
    send_max: usize,
    cursor: Cursor,
    dropped: u64,
}

impl Adapter {
    /// `receive` is the room for one transfer. Nothing when it is too small, or when `address`
    /// is not one that a computer may choose for itself.
    pub fn new(network: Network, address: [u8; 6], receive: u16) -> Option<Self> {
        if receive < MIN_RECEIVE_BYTES || address[0] & 3 != 2 {
            return None;
        }
        let mut adapter = Self {
            network,
            address,
            receive,
            task: Task::Run,
            link: Link::Unknown,
            named: false,
            reachable: false,
            lost: false,
            rest: false,
            sequence: 0,
            table_at: 0,
            frame_at: 0,
            send_max: SEND_BYTES,
            cursor: Cursor::default(),
            dropped: 0,
        };
        adapter.begin();
        Some(adapter)
    }

    fn begin(&mut self) {
        self.task = match self.network.model {
            Model::Ncm => Task::Parameters,
            Model::Ecm => Task::Open,
        };
        self.link = Link::Unknown;
        self.named = false;
        self.reachable = false;
        self.lost = false;
        self.rest = false;
        self.sequence = 0;
        self.cursor = Cursor::default();
    }

    /// Room to offer for one transfer from the adapter.
    pub fn receive_bytes(&self) -> u16 {
        self.receive
    }

    pub fn link(&self) -> Link {
        self.link
    }

    /// Whether the adapter promised to pass on frames for our address. When it did not, answers
    /// may never arrive.
    pub fn reachable(&self) -> bool {
        self.reachable
    }

    /// Frames and blocks that were left out because they were wrong, too many or for others.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    fn can(&self, what: u8) -> bool {
        self.network.capabilities & what != 0
    }

    pub fn step(&self) -> Result<Step, Gone> {
        let control = |kind: u8, request: u8, value: u8, length: u8, data: [u8; 6]| {
            let interface = self.network.control_interface;
            Step::Control(Control {
                setup: [kind, request, value, 0, interface, 0, length, 0],
                data,
            })
        };
        Ok(match self.task {
            Task::Parameters => control(0xa1, 0x80, 0, PARAMETER_BYTES as u8, [0; 6]),
            Task::Size => {
                let [low, high] = self.receive.to_le_bytes();
                control(0x21, 0x86, 0, 4, [low, high, 0, 0, 0, 0])
            }
            Task::Datagram => {
                let [low, high] = (MAX_FRAME_BYTES as u16).to_le_bytes();
                control(0x21, 0x88, 0, 2, [low, high, 0, 0, 0, 0])
            }
            Task::Address => control(0x21, 0x82, 0, 6, self.address),
            Task::Open => Step::Open,
            Task::Filter => {
                let filter = if self.named { FILTER_OWN } else { FILTER_ALL };
                control(0x21, 0x43, filter, 0, [0; 6])
            }
            Task::Run => Step::Run,
            Task::Close => Step::Close,
            Task::Gone(gone) => return Err(gone),
        })
    }

    /// Gives the end of the step that [`Self::step`] asked for.
    pub fn finished(&mut self, outcome: Outcome) -> Result<(), Gone> {
        let done = match outcome {
            Outcome::Done(_) => true,
            Outcome::Stalled => false,
            Outcome::Failed => return Err(self.give_up(Gone::Broken)),
        };
        match (self.task, outcome) {
            (Task::Gone(gone), _) => return Err(gone),
            (Task::Run, _) => return Err(self.give_up(Gone::Order)),
            (Task::Parameters, Outcome::Done(answer)) => {
                if let Err(gone) = self.measure(answer) {
                    return Err(self.give_up(gone));
                }
                self.task = Task::Size;
            }
            (Task::Size, Outcome::Done(_)) => self.task = Task::Datagram,
            // Without this, longer frames are left out when they come.
            (Task::Datagram, _) => self.task = Task::Address,
            (Task::Address, _) => {
                self.named = done;
                self.task = Task::Open;
            }
            (Task::Open, Outcome::Done(_)) => {
                self.reachable = self.named;
                self.task = Task::Filter;
            }
            (Task::Filter, _) => {
                self.reachable |= done;
                self.task = if self.lost { Task::Close } else { Task::Run };
            }
            (Task::Close, Outcome::Done(_)) => {
                self.begin();
                self.link = Link::Down;
            }
            _ => return Err(self.give_up(Gone::Broken)),
        }
        // Not every adapter knows these.
        if self.task == Task::Datagram && !self.can(CAN_DATAGRAM) {
            self.task = Task::Address;
        }
        if self.task == Task::Address && !self.can(CAN_ADDRESS) {
            self.task = Task::Open;
        }
        if self.task == Task::Filter && !self.can(CAN_FILTER) {
            self.task = Task::Run;
        }
        Ok(())
    }

    fn give_up(&mut self, gone: Gone) -> Gone {
        self.task = Task::Gone(gone);
        self.link = Link::Down;
        gone
    }

    /// Reads the sizes and places that the adapter asks for (table 6-3).
    fn measure(&mut self, answer: &[u8]) -> Result<(), Gone> {
        let answer: &[u8; PARAMETER_BYTES] = answer.try_into().map_err(|_| Gone::Broken)?;
        let word = |at: usize| u16::from_le_bytes([answer[at], answer[at + 1]]);
        let long = |at: usize| u32::from(word(at)) | u32::from(word(at + 2)) << 16;
        let (divisor, remainder) = (usize::from(word(20)), usize::from(word(22)));
        let alignment = usize::from(word(24));
        if usize::from(word(0)) != PARAMETER_BYTES || word(2) & 1 == 0 {
            return Err(Gone::Broken);
        }
        if long(4) < u32::from(MIN_RECEIVE_BYTES)
            || alignment < 4
            || !alignment.is_power_of_two()
            || remainder >= divisor
        {
            return Err(Gone::Blocks);
        }
        self.receive = self.receive.min(u16::try_from(long(4)).unwrap_or(u16::MAX));
        self.send_max = long(16) as usize;
        self.table_at = HEADER.next_multiple_of(alignment);
        // The data after the Ethernet header is what must be in the right place (3.3.4).
        let least = self.table_at + TABLE + MIN_FRAME_BYTES;
        let wait = (divisor + remainder - least % divisor) % divisor;
        self.frame_at = least + wait - MIN_FRAME_BYTES;
        let end = self.frame_at + MAX_FRAME_BYTES;
        if end > self.send_max || end >= SEND_BYTES {
            return Err(Gone::Blocks);
        }
        Ok(())
    }

    /// Takes one packet of the interrupt endpoint (CDC 1.2, 6.3).
    pub fn notified(&mut self, packet: &[u8]) {
        if core::mem::take(&mut self.rest) {
            return;
        }
        let Some((&[0xa1, code, value, _, interface, _, length, _], rest)) =
            packet.split_first_chunk::<8>()
        else {
            return;
        };
        // The speed does not fit in a small packet, so it comes in the next one.
        self.rest = code == 0x2a && length != 0 && rest.is_empty();
        if code != 0 || interface != self.network.control_interface {
            return;
        }
        match (self.task, value) {
            (Task::Filter | Task::Run, 0) => {
                if self.link == Link::Up {
                    self.lost = true;
                    if self.task == Task::Run {
                        self.task = Task::Close;
                    }
                }
                self.link = Link::Down;
                self.cursor = Cursor::default();
            }
            (Task::Filter | Task::Run, 1) => self.link = Link::Up,
            _ => {}
        }
    }

    fn running(&self) -> bool {
        self.task == Task::Run && self.link != Link::Down
    }

    /// Puts a frame in `output` and says how many bytes of it to send in one transfer. Nothing
    /// when it cannot go now, or has a wrong length. No transfer needs an empty packet after it.
    pub fn pack(&mut self, frame: &[u8], output: &mut [u8; SEND_BYTES]) -> Option<usize> {
        if !self.running() || !(MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&frame.len()) {
            return None;
        }
        let at = match self.network.model {
            Model::Ncm => self.frame_at,
            Model::Ecm => 0,
        };
        let length = frame.len().max(WIRE_BYTES);
        let mut end = at + length;
        // A transfer ends with a packet that is not full. One more zero does that, except in a
        // block of the greatest size, which ends by itself (table 3-1).
        if end.is_multiple_of(usize::from(self.network.packet)) && end < self.send_max {
            end += 1;
        }
        output[..end].fill(0);
        output[at..][..frame.len()].copy_from_slice(frame);
        if self.network.model == Model::Ncm {
            let mut put =
                |at: usize, bytes: &[u8]| output[at..][..bytes.len()].copy_from_slice(bytes);
            // All of these are below `SEND_BYTES`.
            put(0, b"NCMH");
            put(4, &(HEADER as u16).to_le_bytes());
            put(6, &self.sequence.to_le_bytes());
            put(8, &(end as u16).to_le_bytes());
            put(10, &(self.table_at as u16).to_le_bytes());
            put(self.table_at, b"NCM0");
            put(self.table_at + 4, &(TABLE as u16).to_le_bytes());
            put(self.table_at + 8, &(at as u16).to_le_bytes());
            put(self.table_at + 10, &(length as u16).to_le_bytes());
            self.sequence = self.sequence.wrapping_add(1);
        }
        Some(end)
    }

    /// Takes one whole transfer from the adapter. Ask [`Self::frame`] with the same bytes until
    /// there is nothing more, before the next transfer.
    pub fn received(&mut self, bytes: &[u8]) {
        self.cursor = Cursor::default();
        if !self.running() || bytes.is_empty() {
            return;
        }
        let cursor = match self.network.model {
            Model::Ecm => Some(Cursor {
                end: bytes.len(),
                ..Cursor::default()
            }),
            Model::Ncm => header(bytes),
        };
        match cursor {
            Some(cursor) => self.cursor = cursor,
            None => self.drop_one(),
        }
    }

    fn drop_one(&mut self) {
        self.dropped = self.dropped.saturating_add(1);
    }

    /// Where the next frame for this computer is in the bytes of [`Self::received`], which must
    /// be a copy that the device cannot change any more.
    pub fn frame(&mut self, bytes: &[u8]) -> Option<Range<usize>> {
        loop {
            let range = match self.network.model {
                Model::Ecm => 0..core::mem::take(&mut self.cursor).end,
                Model::Ncm => match self.cursor.next(bytes) {
                    Some(range) => range,
                    None => {
                        // The rest of a wrong block is not used.
                        self.cursor = Cursor::default();
                        self.drop_one();
                        return None;
                    }
                },
            };
            if range.is_empty() {
                return None;
            }
            let wanted = bytes.get(range.clone()).is_some_and(|frame| {
                (MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&frame.len())
                    && (frame[0] & 1 != 0 || frame.starts_with(&self.address))
            });
            if wanted {
                return Some(range);
            }
            self.drop_one();
        }
    }
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..)?.first_chunk()?;
    Some(usize::from(u16::from_le_bytes(*bytes)))
}

/// Reads the head of a block (table 3-1).
fn header(bytes: &[u8]) -> Option<Cursor> {
    let length = word(bytes, 8)?;
    if !bytes.starts_with(b"NCMH") || word(bytes, 4)? != HEADER || length > bytes.len() {
        return None;
    }
    Some(Cursor {
        // Zero: the transfer itself says where the block ends.
        end: if length == 0 { bytes.len() } else { length },
        table: word(bytes, 10)?,
        ..Cursor::default()
    })
}

impl Cursor {
    /// The next frame, or an empty range at the end of the block. Nothing when the block is
    /// wrong. Each call ends, because tables and frames are counted.
    fn next(&mut self, bytes: &[u8]) -> Option<Range<usize>> {
        let bytes = bytes.get(..self.end)?;
        loop {
            if self.entry < self.table_end {
                let (start, length) = (word(bytes, self.entry)?, word(bytes, self.entry + 2)?);
                self.entry += 4;
                if start != 0 && length != 0 {
                    self.frames += 1;
                    let end = start + length;
                    let right = start >= HEADER && end <= self.end && self.frames <= MAX_FRAMES;
                    return right.then_some(start..end);
                }
                // An empty entry ends its table (3.7).
            }
            self.entry = self.table_end;
            if self.table == 0 {
                self.end = 0;
                return Some(0..0);
            }
            let at = core::mem::take(&mut self.table);
            let length = word(bytes, at + 4)?;
            self.tables += 1;
            if at < HEADER
                || at % 4 != 0
                || !bytes.get(at..)?.starts_with(b"NCM0")
                || length < TABLE
                || length % 4 != 0
                || at + length > self.end
                || self.tables > MAX_TABLES
            {
                return None;
            }
            self.entry = at + 8;
            self.table_end = at + length;
            self.table = word(bytes, at + 6)?;
        }
    }
}

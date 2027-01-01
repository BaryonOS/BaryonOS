#![forbid(unsafe_code)]

//! Talks to a USB network adapter of the open class: NCM, many frames in one transfer, or ECM,
//! one frame in each.
//!
//! No I/O. [`Adapter`] says which request to send next, judges the answers and follows the cable.
//! [`Blocks`] packs and unpacks the frames. They share only the sizes that were agreed, so they
//! can run in different processes. Everything from the device is untrusted.
//!
//! Section numbers refer to "Network Control Model Devices", revision 1.0 with errata 1, or with
//! the letter E to "Ethernet Control Model Devices", revision 1.2.
//!
//! The adapter gets an address that the computer chose, and nothing here reads its own one. One
//! that cannot take another address is asked for every frame, and [`Blocks::frame`] leaves out
//! those for others.
//!
//! Limits:
//! - Only the 16-bit form of NCM, without checksums, and one frame in each block that is sent.
//! - An adapter that is also something else, for example a card reader, is not used.
//! - Not the endpoints of USB 3.
//! - NCM was compared with its text only. No real adapter was tried.
//! - After the cable came out, only an adapter that does what it is told is really empty.

use crate::boot_interface::{endpoint_mask, Speed};
use crate::DescriptorIter;
use core::ops::Range;

pub const MIN_FRAME_BYTES: usize = 14;
/// Longest frame, without its checksum.
pub const MAX_FRAME_BYTES: usize = 1514;
/// Room that [`Blocks::pack`] needs.
pub const SEND_BYTES: usize = 4096;
/// Least room for what one transfer receives. NCM needs this much (6.2.7).
pub const MIN_RECEIVE_BYTES: u16 = 2048;
/// Most bytes that an adapter is asked to send in one transfer.
pub const MAX_RECEIVE_BYTES: u16 = 16 * 1024;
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
const CAN_CHECKSUM: u8 = 1 << 4;
const CAN_COUNT: u8 = 1 << 5;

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
    /// As in [`BootInterface`](crate::boot_interface::BootInterface).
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
                        let interval = match speed {
                            Speed::High if interval > 16 => 7, // 8 ms
                            _ => interval,
                        };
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
    data: [u8; 8],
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
    /// The cable came out. Stop both bulk endpoints, throw away what is in them and the
    /// [`Blocks`], and choose setting 0 of the data interface. Then call [`Adapter::finished`].
    /// That empties the adapter, so that no frame of one network arrives in another. A device
    /// can cause this again and again, so the caller limits how often.
    Close,
    /// Nothing. Frames can go both ways when [`Adapter::blocks`] gives something.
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
    /// The 16-bit form, when the adapter also knows another.
    Format,
    /// No checksums.
    Checksum,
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

/// The sizes and places that were agreed.
#[derive(Clone, Copy, Debug)]
struct Sizes {
    model: Model,
    address: [u8; 6],
    packet: u16,
    receive: u16,
    /// Where the table and the frame go in a block that is sent.
    table_at: usize,
    frame_at: usize,
    /// Greatest block that the adapter takes.
    send_max: usize,
}

/// The control side of one adapter, from the moment that its configuration is set.
#[derive(Debug)]
pub struct Adapter {
    network: Network,
    sizes: Sizes,
    task: Task,
    link: Link,
    /// The adapter knows more than the 16-bit form.
    forms: bool,
    /// The adapter took our address.
    named: bool,
    /// Frames for our address come.
    reachable: bool,
    /// The cable came out while a request was under way.
    lost: bool,
    /// The next notification is the rest of the one before it.
    rest: bool,
}

impl Adapter {
    /// `receive` is the room for one transfer. Nothing when it is too small, or when `address`
    /// is not one that a computer may choose for itself.
    pub fn new(network: Network, address: [u8; 6], receive: u16) -> Option<Self> {
        if receive < MIN_RECEIVE_BYTES || address[0] & 3 != 2 {
            return None;
        }
        let model = network.model;
        let mut adapter = Self {
            network,
            sizes: Sizes {
                model,
                address,
                packet: network.packet,
                receive: match model {
                    Model::Ncm => receive.min(MAX_RECEIVE_BYTES),
                    // More than the longest frame, and a whole number of packets.
                    Model::Ecm => MIN_RECEIVE_BYTES,
                },
                table_at: 0,
                frame_at: 0,
                send_max: SEND_BYTES,
            },
            task: Task::Run,
            link: Link::Unknown,
            forms: false,
            named: false,
            reachable: false,
            lost: false,
            rest: false,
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
        self.lost = false;
        self.rest = false;
    }

    /// Room to offer for each transfer from the adapter.
    pub fn receive_bytes(&self) -> u16 {
        self.sizes.receive
    }

    /// The other side, once for each [`Step::Open`]. Nothing while no frames can go. It is of no
    /// use any more after [`Step::Close`] or a [`Gone`].
    pub fn blocks(&self) -> Option<Blocks> {
        (self.task == Task::Run && self.link != Link::Down).then_some(Blocks {
            sizes: self.sizes,
            sequence: 0,
            cursor: Cursor::default(),
            long: false,
            dropped: 0,
        })
    }

    pub fn link(&self) -> Link {
        self.link
    }

    /// Whether the adapter promised to pass on frames for our address. When it did not, answers
    /// may never arrive.
    pub fn reachable(&self) -> bool {
        self.reachable
    }

    fn can(&self, what: u8) -> bool {
        self.network.capabilities & what != 0
    }

    pub fn step(&self) -> Result<Step, Gone> {
        let control = |kind: u8, request: u8, value: u8, length: u8, data: [u8; 8]| {
            let interface = self.network.control_interface;
            Step::Control(Control {
                setup: [kind, request, value, 0, interface, 0, length, 0],
                data,
            })
        };
        Ok(match self.task {
            Task::Parameters => control(0xa1, 0x80, 0, PARAMETER_BYTES as u8, [0; 8]),
            Task::Size => {
                let [low, high] = self.sizes.receive.to_le_bytes();
                let length = if self.can(CAN_COUNT) { 8 } else { 4 };
                control(
                    0x21,
                    0x86,
                    0,
                    length,
                    [low, high, 0, 0, MAX_FRAMES, 0, 0, 0],
                )
            }
            Task::Datagram => {
                let [low, high] = (MAX_FRAME_BYTES as u16).to_le_bytes();
                control(0x21, 0x88, 0, 2, [low, high, 0, 0, 0, 0, 0, 0])
            }
            Task::Format => control(0x21, 0x84, 0, 0, [0; 8]),
            Task::Checksum => control(0x21, 0x8a, 0, 0, [0; 8]),
            Task::Address => {
                let [a, b, c, d, e, f] = self.sizes.address;
                control(0x21, 0x82, 0, 6, [a, b, c, d, e, f, 0, 0])
            }
            Task::Open => Step::Open,
            Task::Filter => {
                let filter = if self.named { FILTER_OWN } else { FILTER_ALL };
                control(0x21, 0x43, filter, 0, [0; 8])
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
            (Task::Size, Outcome::Done(_)) => self.task = Task::Format,
            // Both are also the state after setting 0, and a block of another kind is dropped.
            (Task::Format, _) => self.task = Task::Checksum,
            (Task::Checksum, _) => self.task = Task::Datagram,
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
                self.task = Task::Run;
            }
            (Task::Close, Outcome::Done(_)) => {
                self.begin();
                self.link = Link::Down;
            }
            _ => return Err(self.give_up(Gone::Broken)),
        }
        // Not every adapter knows these.
        if self.task == Task::Format && !self.forms {
            self.task = Task::Checksum;
        }
        if self.task == Task::Checksum && !self.can(CAN_CHECKSUM) {
            self.task = Task::Datagram;
        }
        if self.task == Task::Datagram && !self.can(CAN_DATAGRAM) {
            self.task = Task::Address;
        }
        if self.task == Task::Address && !self.can(CAN_ADDRESS) {
            self.task = Task::Open;
        }
        if self.task == Task::Filter && !self.can(CAN_FILTER) {
            self.task = Task::Run;
        }
        if self.task == Task::Run && self.lost {
            self.task = Task::Close;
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
        self.forms = word(2) & 2 != 0;
        let sizes = &mut self.sizes;
        sizes.receive = sizes
            .receive
            .min(u16::try_from(long(4)).unwrap_or(u16::MAX));
        sizes.send_max = long(16) as usize;
        sizes.table_at = HEADER.next_multiple_of(alignment);
        // The data after the Ethernet header is what must be in the right place (3.3.4).
        let least = sizes.table_at + TABLE + MIN_FRAME_BYTES;
        let wait = (divisor + remainder - least % divisor) % divisor;
        sizes.frame_at = least + wait - MIN_FRAME_BYTES;
        let end = sizes.frame_at + MAX_FRAME_BYTES;
        if end > sizes.send_max || end >= SEND_BYTES {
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
        self.rest =
            code == 0x2a && length != 0 && rest.is_empty() && self.network.notify_packet < 16;
        if code != 0 || interface != self.network.control_interface {
            return;
        }
        match (self.task, value) {
            (Task::Close | Task::Gone(_), _) => {}
            (_, 1) => self.link = Link::Up,
            (_, 0) => {
                if self.link != Link::Down {
                    match self.task {
                        Task::Run => self.task = Task::Close,
                        // The adapter can already have frames.
                        Task::Open | Task::Filter => self.lost = true,
                        _ => {}
                    }
                }
                self.link = Link::Down;
            }
            _ => {}
        }
    }
}

/// Packs and unpacks the frames of one adapter between two cables.
#[derive(Debug)]
pub struct Blocks {
    sizes: Sizes,
    sequence: u16,
    cursor: Cursor,
    /// A frame that is too long goes on in the next transfer.
    long: bool,
    dropped: u64,
}

impl Blocks {
    /// Frames and blocks that were left out because they were wrong, too many or for others.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Puts a frame in `output` and says how many bytes of it to send in one transfer. Nothing
    /// when it has a wrong length. The caller never sends an empty packet after it: a transfer
    /// that would end with a full packet gets one more zero here.
    pub fn pack(&mut self, frame: &[u8], output: &mut [u8; SEND_BYTES]) -> Option<usize> {
        if !(MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&frame.len()) {
            return None;
        }
        let at = match self.sizes.model {
            Model::Ncm => self.sizes.frame_at,
            Model::Ecm => 0,
        };
        let length = frame.len().max(WIRE_BYTES);
        let mut end = at + length;
        // Only a block of the greatest size ends with a full packet (table 3-1).
        if end.is_multiple_of(usize::from(self.sizes.packet)) && end < self.sizes.send_max {
            end += 1;
        }
        output[..end].fill(0);
        output[at..][..frame.len()].copy_from_slice(frame);
        if self.sizes.model == Model::Ncm {
            let mut put =
                |at: usize, bytes: &[u8]| output[at..][..bytes.len()].copy_from_slice(bytes);
            // All of these are below `SEND_BYTES`.
            put(0, b"NCMH");
            put(4, &(HEADER as u16).to_le_bytes());
            put(6, &self.sequence.to_le_bytes());
            put(8, &(end as u16).to_le_bytes());
            put(10, &(self.sizes.table_at as u16).to_le_bytes());
            put(self.sizes.table_at, b"NCM0");
            put(self.sizes.table_at + 4, &(TABLE as u16).to_le_bytes());
            put(self.sizes.table_at + 8, &(at as u16).to_le_bytes());
            put(self.sizes.table_at + 10, &(length as u16).to_le_bytes());
            self.sequence = self.sequence.wrapping_add(1);
        }
        Some(end)
    }

    /// Takes one whole transfer from the adapter. Ask [`Self::frame`] with the same bytes until
    /// there is nothing more, before the next transfer.
    pub fn received(&mut self, bytes: &[u8]) {
        self.cursor = Cursor::default();
        if bytes.is_empty() {
            // It can still be the end of a long frame.
            self.long = false;
            return;
        }
        let cursor = match self.sizes.model {
            // One frame, so what comes after a full transfer is not a new one.
            Model::Ecm if self.long | (bytes.len() >= usize::from(self.sizes.receive)) => {
                self.long = bytes.len() >= usize::from(self.sizes.receive);
                None
            }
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
            let range = match self.sizes.model {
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
                    && (frame[0] & 1 != 0 || frame.starts_with(&self.sizes.address))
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

#![forbid(unsafe_code)]

//! Reads the blocks of a USB stick or USB disk: SCSI commands over Bulk-Only Transport.
//!
//! No I/O: [`Disk`] says what to transfer next and judges the result. Everything from the device
//! is untrusted. Section numbers refer to "USB Mass Storage Class, Bulk-Only Transport",
//! revision 1.0.
//!
//! Baryon OS sends no command that writes: only this file can make a [`Command`]. What the
//! device itself does with its memory is not known.
//!
//! Limits:
//! - Only high speed, and only the first logical unit.
//! - A card that is put in a reader later is not seen until the reader is plugged in again.
//! - A disk that gives all bytes and then a wrong count of them is not used.
//! - A disk that wants a command before it starts to turn is not used.
//! - A card reader that reports a change after each reset is given up at the first error.

use crate::boot_interface::endpoint_mask;
use crate::DescriptorIter;

/// Packet of a bulk endpoint at high speed, the only one that is allowed (USB 2.0, 5.8.3).
pub const PACKET: u16 = 512;
/// Most bytes that one read can ask for.
pub const MAX_READ: u32 = 64 * 1024;
/// What [`Step::Pause`] asks for.
pub const PAUSE_MS: u64 = 100;
/// The caller gives a disk up when it is not ready after this time. Only the caller has a clock;
/// without it, a disk that answers every step slowly could take minutes.
pub const START_LIMIT_MS: u64 = 20_000;
/// Pauses before a disk that is not ready is given up.
const PAUSES: u8 = 100;
/// How many of them follow a reset without a command between them: some sticks need a second before they answer.
const RESET_PAUSES: u8 = 10;
/// Reads in a row that fail for another reason than a bad place on the disk. After that the
/// disk is given up.
const FAILURES: u8 = 3;

const COMMAND_BYTES: usize = 31;
const STATUS_BYTES: usize = 13;
const INQUIRY_BYTES: u8 = 36;
const SENSE_BYTES: u8 = 18;
/// The part of it that is used.
const SENSE_USED: u32 = 13;
const CAPACITY_BYTES: u8 = 8;

/// The only interface of a device that stores blocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Storage {
    pub configuration_value: u8,
    pub interface_number: u8,
    /// Bulk endpoint to the computer, with bit 7 set.
    pub input: u8,
    /// Bulk endpoint to the device.
    pub output: u8,
}

/// Finds the storage interface in one whole configuration of a high-speed device (4.3 to 4.5).
///
/// Nothing when the device is also something else: a stick that can type is no stick. Whoever
/// uses its keyboard is not hindered by that.
/// Other alternate settings are ignored, because newer disks offer a second protocol there.
pub fn select(bytes: &[u8]) -> Option<Storage> {
    let (head, rest) = bytes.split_first_chunk::<9>()?;
    let &[9, 2, low, high, 1, configuration_value, _, _, _] = head else {
        return None;
    };
    if usize::from(u16::from_le_bytes([low, high])) != bytes.len() || configuration_value == 0 {
        return None;
    }
    let mut interface = None;
    let mut default = false;
    let mut expected = 0;
    let mut addresses = 0;
    let (mut input, mut output) = (None, None);
    for descriptor in DescriptorIter::new(rest) {
        let raw = descriptor.ok()?.raw_bytes();
        match raw[1] {
            2 => return None,
            4 => {
                let &[9, _, number, alternate, endpoints, class, subclass, protocol, _] = raw
                else {
                    return None;
                };
                default = alternate == 0;
                if default {
                    if interface.is_some() || (class, subclass, protocol) != (8, 6, 0x50) {
                        return None;
                    }
                    interface = Some(number);
                    expected = endpoints;
                } else if interface != Some(number) {
                    return None;
                }
            }
            5 if default => {
                let &[7, _, address, attributes, low, high, _] = raw else {
                    return None;
                };
                let mask = endpoint_mask(address, attributes);
                expected = expected.checked_sub(1)?;
                if address & 15 == 0 || address & 0x70 != 0 || addresses & mask != 0 {
                    return None;
                }
                addresses |= mask;
                if attributes & 3 != 2 {
                    continue;
                }
                if u16::from_le_bytes([low, high]) != PACKET {
                    return None;
                }
                // The first of each direction counts (4).
                let place = if address & 0x80 != 0 {
                    &mut input
                } else {
                    &mut output
                };
                place.get_or_insert(address);
            }
            _ => {}
        }
    }
    let storage = Storage {
        configuration_value,
        interface_number: interface?,
        input: input?,
        output: output?,
    };
    (expected == 0).then_some(storage)
}

/// A command for the device, one of those that [`Disk`] makes. None of them writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Command([u8; COMMAND_BYTES]);
impl Command {
    /// What to send.
    pub const fn bytes(&self) -> &[u8; COMMAND_BYTES] {
        &self.0
    }
}

/// What to do next. Each step has one answer, which goes to [`Disk::finished`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// Send this to the bulk endpoint of the device.
    Send(Command),
    /// Ask the other bulk endpoint for at most so many bytes, at most 36, and answer with
    /// [`Outcome::Bytes`].
    Receive(u8),
    /// Ask it for at most so many bytes of blocks and answer with [`Outcome::Blocks`].
    /// Nobody may see them before [`Event::Read`] says that they are right, and then only as a
    /// copy that the device cannot change any more.
    ReceiveBlocks(u32),
    /// Clear the halt of this endpoint, in the controller and in the device.
    ClearHalt(u8),
    /// Send this control request, which has no data.
    Control([u8; 8]),
    /// Wait [`PAUSE_MS`].
    Pause,
}

/// How a step ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome<'a> {
    /// It is done. For [`Step::Send`]: every byte went.
    Done,
    /// These bytes came. They must be a copy that the device cannot change any more.
    Bytes(&'a [u8]),
    /// So many bytes of blocks came.
    Blocks(u32),
    /// The endpoint halted, by a stall or an error on the bus.
    Stalled,
    /// Another error, or no end within the limit of the caller.
    Failed,
}

/// The size of a disk, as it said at the start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Size {
    pub blocks: u32,
    /// 512 or 4096.
    pub block_bytes: u32,
}

/// Why a disk is not used, or not any more. It stays so until it is plugged in again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gone {
    /// It is another kind of device, for example a CD drive.
    Kind,
    /// It is a reader without a card.
    Empty,
    /// It did not get ready in time.
    NotReady,
    /// It has too many blocks, or blocks of another size.
    Size,
    /// The card was changed, or that is not certain. What was read before may belong to another
    /// disk.
    Changed,
    /// It broke the protocol and a reset did not help, or it failed too often.
    Broken,
}

/// What [`Disk::finished`] reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// Reads can begin.
    Ready(Size),
    /// The read ended. Only `true` means that all its blocks came and are right.
    Read(bool),
    /// The disk is not used any more. A read that was under way failed.
    Gone(Gone),
}

/// The command under way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Task {
    Inquiry,
    Ready,
    /// Why the command before it failed.
    Sense,
    Capacity,
    Read {
        first: u32,
        count: u16,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Idle,
    /// So many pauses are left.
    Pause(u8),
    Command,
    Data,
    /// The data ended with a halt.
    ClearData,
    Status,
    /// The first try for the status ended with a halt (figure 2).
    ClearStatus,
    StatusAgain,
    // Reset Recovery (5.3.4), in this order.
    Reset,
    ClearInput,
    ClearOutput,
    Gone,
}

/// One disk, of which only the first logical unit is used.
#[derive(Debug)]
pub struct Disk {
    storage: Storage,
    phase: Phase,
    task: Task,
    /// Known once the disk is ready.
    size: Option<Size>,
    /// Number of the command, which its status must repeat.
    tag: u32,
    received: u32,
    /// The answer to a command other than a read.
    answer: [u8; INQUIRY_BYTES as usize],
    pauses: u8,
    failures: u8,
    /// The read ended with a reset, so nothing told yet why.
    reset: bool,
}

impl Disk {
    /// A device whose configuration was set.
    pub const fn new(storage: Storage) -> Self {
        Self {
            storage,
            phase: Phase::Command,
            task: Task::Inquiry,
            size: None,
            tag: 1,
            received: 0,
            answer: [0; INQUIRY_BYTES as usize],
            pauses: 0,
            failures: 0,
            reset: false,
        }
    }

    /// Begins a read. False, without any effect, when the disk is busy or gone, or when the
    /// blocks are not all on the disk or are more than [`MAX_READ`].
    pub fn read(&mut self, first: u32, count: u16) -> bool {
        let Some(size) = self.size.filter(|_| self.phase == Phase::Idle) else {
            return false;
        };
        let count_bytes = u32::from(count) * size.block_bytes;
        let end = first.checked_add(u32::from(count));
        if count == 0 || count_bytes > MAX_READ || end.is_none_or(|end| end > size.blocks) {
            return false;
        }
        self.reset = false;
        self.begin(Task::Read { first, count });
        true
    }

    /// What to do now. Nothing when the disk waits for a read or is gone.
    pub fn step(&self) -> Option<Step> {
        Some(match self.phase {
            Phase::Idle | Phase::Gone => return None,
            Phase::Pause(_) => Step::Pause,
            Phase::Command => Step::Send(self.command()),
            Phase::Data => match self.task {
                Task::Read { .. } => Step::ReceiveBlocks(self.length()),
                _ => Step::Receive(self.length() as u8),
            },
            Phase::Status | Phase::StatusAgain => Step::Receive(STATUS_BYTES as u8),
            Phase::ClearData | Phase::ClearStatus | Phase::ClearInput => {
                Step::ClearHalt(self.storage.input)
            }
            Phase::ClearOutput => Step::ClearHalt(self.storage.output),
            // 3.1.
            Phase::Reset => {
                Step::Control([0x21, 0xff, 0, 0, self.storage.interface_number, 0, 0, 0])
            }
        })
    }

    /// The result of the last [`Self::step`].
    pub fn finished(&mut self, outcome: Outcome) -> Option<Event> {
        self.phase = match (self.phase, outcome) {
            (Phase::Idle | Phase::Gone, _) => return None,
            (Phase::Pause(left @ 2..), _) => Phase::Pause(left - 1),
            (Phase::Pause(_), _) => {
                self.begin(Task::Inquiry);
                return None;
            }
            (Phase::Command, Outcome::Done) if self.length() == 0 => Phase::Status,
            (Phase::Command, Outcome::Done) => Phase::Data,
            (Phase::Data, Outcome::Blocks(length))
                if matches!(self.task, Task::Read { .. }) && length <= self.length() =>
            {
                self.received = length;
                Phase::Status
            }
            (Phase::Data, Outcome::Bytes(bytes))
                if !matches!(self.task, Task::Read { .. })
                    && bytes.len() <= self.length() as usize =>
            {
                self.answer[..bytes.len()].copy_from_slice(bytes);
                self.received = bytes.len() as u32;
                Phase::Status
            }
            (Phase::Data, Outcome::Stalled) => Phase::ClearData,
            (Phase::ClearData, Outcome::Done) => Phase::Status,
            (Phase::Status, Outcome::Stalled) => Phase::ClearStatus,
            // Some sticks end their data with an empty packet.
            (Phase::Status, Outcome::Bytes([])) => Phase::StatusAgain,
            (Phase::ClearStatus, Outcome::Done) => Phase::StatusAgain,
            (Phase::Status | Phase::StatusAgain, Outcome::Bytes(status)) => {
                match self.passed(status) {
                    Some(passed) => return self.ended(passed),
                    None => Phase::Reset,
                }
            }
            (Phase::Reset, Outcome::Done) => Phase::ClearInput,
            (Phase::ClearInput, Outcome::Done) => Phase::ClearOutput,
            (Phase::ClearOutput, Outcome::Done) => {
                // A change of the card can be the reason, so that is asked first.
                if matches!(self.task, Task::Read { .. }) {
                    self.reset = true;
                    self.begin(Task::Sense);
                    return None;
                }
                return self.unexplained();
            }
            (Phase::Reset | Phase::ClearInput | Phase::ClearOutput, _) => {
                return self.gone(Gone::Broken)
            }
            _ => Phase::Reset,
        };
        None
    }

    fn begin(&mut self, task: Task) {
        self.task = task;
        self.phase = Phase::Command;
        self.tag = self.tag.wrapping_add(1);
        self.received = 0;
        self.answer = [0; INQUIRY_BYTES as usize];
    }

    /// Bytes that the command under way must give.
    fn length(&self) -> u32 {
        match self.task {
            Task::Inquiry => INQUIRY_BYTES.into(),
            Task::Ready => 0,
            Task::Sense => SENSE_BYTES.into(),
            Task::Capacity => CAPACITY_BYTES.into(),
            Task::Read { count, .. } => {
                u32::from(count) * self.size.map_or(0, |size| size.block_bytes)
            }
        }
    }

    /// The Command Block Wrapper (5.1).
    fn command(&self) -> Command {
        let mut block = [0; 10];
        let used = match self.task {
            Task::Inquiry => {
                (block[0], block[4]) = (0x12, INQUIRY_BYTES);
                6
            }
            Task::Ready => 6,
            Task::Sense => {
                (block[0], block[4]) = (0x03, SENSE_BYTES);
                6
            }
            Task::Capacity => {
                block[0] = 0x25;
                10
            }
            Task::Read { first, count } => {
                block[0] = 0x28;
                block[2..6].copy_from_slice(&first.to_be_bytes());
                block[7..9].copy_from_slice(&count.to_be_bytes());
                10
            }
        };
        let mut command = [0; COMMAND_BYTES];
        command[..4].copy_from_slice(b"USBC");
        command[4..8].copy_from_slice(&self.tag.to_le_bytes());
        command[8..12].copy_from_slice(&self.length().to_le_bytes());
        command[12] = 0x80; // from the device
        command[14] = used;
        command[15..25].copy_from_slice(&block);
        Command(command)
    }

    /// Whether the command passed, from the Command Status Wrapper (5.2 and 6.3).
    /// Nothing when the status is invalid, and then only a reset helps.
    fn passed(&self, status: &[u8]) -> Option<bool> {
        let status: &[u8; STATUS_BYTES] = status.try_into().ok()?;
        let word = |at: usize| [status[at], status[at + 1], status[at + 2], status[at + 3]];
        if word(0) != *b"USBS" || word(4) != self.tag.to_le_bytes() {
            return None;
        }
        let rest = u32::from_le_bytes(word(8));
        // Only so many bytes mean something (6.7.2).
        let relevant = self.length().checked_sub(rest)?.min(self.received);
        let needed = match self.task {
            Task::Inquiry => 1,
            Task::Sense => SENSE_USED,
            _ => self.length(),
        };
        match status[12] {
            0 if relevant >= needed => Some(true),
            1 => Some(false),
            _ => None,
        }
    }

    /// The command ended in order.
    fn ended(&mut self, passed: bool) -> Option<Event> {
        match self.task {
            Task::Sense if passed => return self.explained(),
            Task::Sense => return self.unexplained(),
            _ if !passed => self.begin(Task::Sense),
            // 0 is a disk, in use at this logical unit (SPC, INQUIRY).
            Task::Inquiry if self.answer[0] != 0 => return self.gone(Gone::Kind),
            Task::Inquiry => self.begin(Task::Ready),
            Task::Ready => self.begin(Task::Capacity),
            Task::Capacity => {
                let word = |at: usize| {
                    let answer = &self.answer;
                    u32::from_be_bytes([answer[at], answer[at + 1], answer[at + 2], answer[at + 3]])
                };
                let (last, block_bytes) = (word(0), word(4));
                // The highest number means that the disk has more blocks than fit here.
                let (Some(blocks), 512 | 4096) = (last.checked_add(1), block_bytes) else {
                    return self.gone(Gone::Size);
                };
                let size = Size {
                    blocks,
                    block_bytes,
                };
                self.size = Some(size);
                self.phase = Phase::Idle;
                return Some(Event::Ready(size));
            }
            Task::Read { .. } => {
                self.failures = 0;
                self.phase = Phase::Idle;
                return Some(Event::Read(true));
            }
        }
        None
    }

    /// Judges the sense data of the command that failed (SPC, fixed format).
    fn explained(&mut self) -> Option<Event> {
        let (key, code) = (self.answer[2] & 15, self.answer[12]);
        if !matches!(self.answer[0] & 0x7f, 0x70 | 0x71) {
            return self.unexplained();
        }
        match key {
            // After a reset there may be nothing to tell.
            0 if !self.reset => self.unexplained(),
            2 if code == 0x3a && self.size.is_none() => self.gone(Gone::Empty),
            // Not ready, or something changed: normal at the start only.
            2 | 6 if self.size.is_some() => self.gone(Gone::Changed),
            _ if self.size.is_none() => self.again(1),
            _ => {
                // A bad place on the disk says nothing about the other blocks.
                self.failures += u8::from(key != 3);
                if self.failures >= FAILURES {
                    return self.gone(Gone::Broken);
                }
                self.phase = Phase::Idle;
                Some(Event::Read(false))
            }
        }
    }

    /// A command failed and the disk does not say why. Once it is in use, another card can be
    /// the reason, and the disk tells that only once.
    fn unexplained(&mut self) -> Option<Event> {
        if self.size.is_some() {
            return self.gone(Gone::Changed);
        }
        self.again(RESET_PAUSES)
    }

    /// Begins the start again after this many pauses.
    fn again(&mut self, cost: u8) -> Option<Event> {
        self.pauses += cost;
        if self.pauses > PAUSES {
            return self.gone(Gone::NotReady);
        }
        self.phase = Phase::Pause(cost);
        None
    }

    fn gone(&mut self, reason: Gone) -> Option<Event> {
        self.phase = Phase::Gone;
        Some(Event::Gone(reason))
    }
}

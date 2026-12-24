//! The ACPI watchdog action table (WDAT, "Hardware Watchdog Timers Design
//! Specification"): how the firmware says its watchdog is operated. It serves
//! chipsets for which there is no driver of our own.
//!
//! The table names registers that the kernel then writes, so `Program` keeps
//! only complete, simple tables whose registers cannot be those of a device
//! that every PC has at a fixed place. `firmware_uses` and the kernel refuse the
//! places that differ per machine. That is no proof that a register belongs to a
//! watchdog: for that the firmware is trusted, as for power-off.
use crate::acpi::{read_u16, read_u32, read_u64, validate_table, Error, PhysicalRead};

const HEADER: usize = 68;
const ENTRY: usize = 24;
const MAX_ENTRIES: usize = 32;
pub const MAX_SIZE: usize = HEADER + MAX_ENTRIES * ENTRY;
const MAX_STEPS: usize = 12;
const PAGE: u64 = 4096;
const ENABLED: u8 = 1;
/// Milliseconds that the kernel gives a slow start: the longest time must reach
/// that, or such a machine would be reset for ever.
const LONGEST_NEEDED: u64 = 120_000;
/// A hang must still end the session soon.
const SHORTEST_ALLOWED: u64 = 60_000;

/// What the kernel asks of the watchdog, with the number of the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Action {
    Serve = 1,
    SetCount = 6,
    Start = 9,
    Stop = 11,
    AllowReset = 17,
    ClearStatus = 33,
}

impl Action {
    fn from(number: u8) -> Option<Self> {
        [
            Self::Serve,
            Self::SetCount,
            Self::Start,
            Self::Stop,
            Self::AllowReset,
            Self::ClearStatus,
        ]
        .into_iter()
        .find(|action| *action as u8 == number)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Register {
    Port(u16),
    /// Offset in the page `Program::memory`.
    Memory(u16),
}

/// Access to a register of 1, 2 or 4 bytes, aligned to its width.
pub trait Registers {
    fn read(&mut self, register: Register, width: u8) -> u32;
    fn write(&mut self, register: Register, width: u8, value: u32);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    action: Action,
    register: Register,
    width: u8,
    shift: u8,
    /// `None` writes the count.
    value: Option<u32>,
    mask: u32,
    preserve: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program {
    steps: [Option<Step>; MAX_STEPS],
    /// Page of the registers in memory; the caller checks that no RAM is there.
    pub memory: Option<u64>,
    /// Milliseconds per count.
    period: u32,
    minimum: u32,
    maximum: u32,
}

impl Program {
    pub fn read(address: u64, reader: &mut impl PhysicalRead) -> Result<Self, Error> {
        let mut table = [0; MAX_SIZE];
        reader.read(address, &mut table[..HEADER])?;
        let length = read_u32(&table, 4)? as usize;
        if !(HEADER..=MAX_SIZE).contains(&length) {
            return Err(Error::TableLength);
        }
        reader.read(address, &mut table[..length])?;
        Self::parse(&table[..length])
    }

    pub fn parse(table: &[u8]) -> Result<Self, Error> {
        validate_table(table, b"WDAT")?;
        if table.len() < HEADER {
            return Err(Error::TableLength);
        }
        // A device on the PCI bus needs a driver of its own.
        let no_device = matches!(read_u16(table, 40)?, 0xff | 0xffff) && table[42..45] == [0xff; 3];
        let entries = read_u32(table, 64)? as usize;
        let (_, entry_bytes) = table.split_at(HEADER);
        if read_u32(table, 36)? != 32
            || !no_device
            || table[60] & ENABLED == 0
            || entries > MAX_ENTRIES
            || entry_bytes.len() != entries * ENTRY
        {
            return Err(Error::TableHeader);
        }
        let mut program = Self {
            steps: [None; MAX_STEPS],
            memory: None,
            period: read_u32(table, 48)?,
            maximum: read_u32(table, 52)?,
            minimum: read_u32(table, 56)?,
        };
        let mut count = 0;
        for entry in entry_bytes.as_chunks::<ENTRY>().0 {
            // The other actions only ask for a state.
            let Some(action) = Action::from(entry[0]) else {
                continue;
            };
            let step = program.step(action, entry)?;
            *program.steps.get_mut(count).ok_or(Error::TableLength)? = Some(step);
            count += 1;
        }
        let complete = [Action::Serve, Action::SetCount, Action::Start, Action::Stop]
            .iter()
            .all(|action| program.of(*action).next().is_some());
        // A count that never reaches the timer would leave the time unknown.
        let counted = program
            .of(Action::SetCount)
            .any(|step| step.value.is_none());
        let time = |count| u64::from(program.period) * u64::from(count);
        let suitable = time(program.maximum) >= LONGEST_NEEDED
            && time(program.minimum.max(1)) <= SHORTEST_ALLOWED
            && program.minimum <= program.maximum;
        (complete && counted && suitable)
            .then_some(program)
            .ok_or(Error::TableHeader)
    }

    fn step(&mut self, action: Action, entry: &[u8]) -> Result<Step, Error> {
        let width = match entry[7] {
            code @ 1..=3 => 1u8 << (code - 1),
            _ => return Err(Error::Address),
        };
        let (address, shift, mask) = (read_u64(entry, 8)?, entry[6], read_u32(entry, 20)?);
        let end = address.checked_add(width.into()).ok_or(Error::Address)?;
        let register = match entry[4] {
            0 if free_memory(address) => {
                let page = address & !(PAGE - 1);
                if *self.memory.get_or_insert(page) != page {
                    return Err(Error::Address);
                }
                Register::Memory((address - page) as u16)
            }
            // Below 0x400 are the devices of every PC, and 0xcf8 opens the
            // configuration of all others.
            1 if address >= 0x400 && end <= 1 << 16 && (end <= 0xcf8 || address >= 0xd00) => {
                Register::Port(address as u16)
            }
            _ => return Err(Error::Address),
        };
        let value = match entry[1] & 0x7f {
            2 => Some(read_u32(entry, 16)?),
            3 => None,
            _ => return Err(Error::TableHeader),
        };
        if !address.is_multiple_of(width.into())
            || shift >= 8 * width
            || mask == 0
            || u64::from(mask) << shift >= 1 << (8 * width)
        {
            return Err(Error::Address);
        }
        if value.is_none() {
            // A larger count would lose its high bits.
            if mask & mask.wrapping_add(1) != 0 {
                return Err(Error::TableHeader);
            }
            self.maximum = self.maximum.min(mask);
        }
        Ok(Step {
            action,
            register,
            width,
            shift,
            value,
            mask,
            preserve: entry[1] & 0x80 != 0,
        })
    }

    /// Every register that `run` can touch: in memory (`true`) or a port, first
    /// address, and the address after it. The last one repeats to fill the list.
    pub fn registers(&self) -> [(bool, u64, u64); MAX_STEPS] {
        let mut last = (false, 0, 0);
        self.steps.map(|step| {
            if let Some(step) = step {
                let (memory, start) = match step.register {
                    Register::Port(port) => (false, port.into()),
                    Register::Memory(offset) => {
                        (true, self.memory.unwrap_or(0) + u64::from(offset))
                    }
                };
                last = (memory, start, start + u64::from(step.width));
            }
            last
        })
    }

    fn of(&self, action: Action) -> impl Iterator<Item = &Step> {
        self.steps
            .iter()
            .flatten()
            .filter(move |step| step.action == action)
    }

    /// The count for at least this time, within the limits of the timer.
    pub fn count(&self, seconds: u32) -> u32 {
        let count = (u64::from(seconds) * 1000).div_ceil(self.period.into());
        count.clamp(self.minimum.into(), self.maximum.into()) as u32
    }

    /// Every step of `action`, in the order of the table. An action that the
    /// table leaves out does nothing; `parse` requires the necessary ones.
    pub fn run(&self, action: Action, count: u32, registers: &mut impl Registers) {
        for step in self.of(action) {
            let mut value = (step.value.unwrap_or(count) & step.mask) << step.shift;
            if step.preserve {
                value |= registers.read(step.register, step.width) & !(step.mask << step.shift);
            }
            registers.write(step.register, step.width, value);
        }
    }
}

/// Whether the FADT, one whole table, names a register block that overlaps this
/// range. Also true when the table cannot be read: unknown is in use.
pub fn firmware_uses(fadt: &[u8], memory: bool, start: u64, end: u64) -> bool {
    /// The command port of the system management mode.
    const SMI_COMMAND: usize = 48;
    /// Both PM1 event, both PM1 control, PM2 control, PM timer and both GPE blocks:
    /// the port, the same as a generic address, and the length in bytes.
    const BLOCKS: [(usize, usize, usize); 8] = [
        (56, 148, 88),
        (60, 160, 88),
        (64, 172, 89),
        (68, 184, 89),
        (72, 196, 90),
        (76, 208, 91),
        (80, 220, 92),
        (84, 232, 93),
    ];
    /// Reset, sleep control and sleep status.
    const REGISTERS: [usize; 3] = [116, 244, 256];

    if validate_table(fadt, b"FACP").is_err() || fadt.len() < REGISTERS[0] {
        return true;
    }
    let overlaps =
        |base: u64, bytes: u64| base != 0 && start < base.saturating_add(bytes) && base < end;
    // An older, shorter table ends before the later fields.
    let port = |at, bytes: u8| {
        !memory && read_u32(fadt, at).is_ok_and(|base| overlaps(base.into(), bytes.max(1).into()))
    };
    let generic = |at: usize, bytes: u8| {
        fadt.get(at..at + 12).is_some_and(|field| {
            let base = read_u64(field, 4).unwrap_or(0);
            field[0] == u8::from(!memory)
                && overlaps(base, bytes.max(field[1].div_ceil(8)).max(1).into())
        })
    };
    port(SMI_COMMAND, 1)
        || BLOCKS
            .iter()
            .any(|&(old, new, length)| port(old, fadt[length]) || generic(new, fadt[length]))
        || REGISTERS.iter().any(|&at| generic(at, 1))
}

/// Device memory below 4 GiB, without the interrupt controllers, the HPET, the
/// TPM and the flash. The kernel knows the places that differ per machine.
fn free_memory(address: u64) -> bool {
    matches!(address, 0x8000_0000..0xff00_0000)
        && !matches!(
            address,
            0xfec0_0000..0xfed0_1000 | 0xfed4_0000..0xfed4_5000 | 0xfee0_0000..0xfef0_0000
        )
}

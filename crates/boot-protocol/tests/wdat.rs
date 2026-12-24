use boot_protocol::acpi::{Error, PhysicalRead};
use boot_protocol::wdat::*;

const WRITE: u8 = 2;
const COUNT: u8 = 3;
const KEEP: u8 = 0x80;

fn entry(
    action: u8,
    instruction: u8,
    space: u8,
    width: u8,
    address: u64,
    value: u32,
    mask: u32,
) -> [u8; 24] {
    let mut b = [0; 24];
    b[0] = action;
    b[1] = instruction;
    b[4] = space;
    b[7] = width;
    b[8..16].copy_from_slice(&address.to_le_bytes());
    b[16..20].copy_from_slice(&value.to_le_bytes());
    b[20..].copy_from_slice(&mask.to_le_bytes());
    b
}
/// The timer of an ICH9 at port 0x660, and one register in memory.
fn entries() -> Vec<[u8; 24]> {
    vec![
        entry(1, WRITE, 1, 2, 0x660, 1, 0x1ff),
        entry(8, 0, 1, 2, 0x668, 0, 0x800),
        entry(9, WRITE | KEEP, 1, 2, 0x668, 0, 0x800),
        entry(11, WRITE | KEEP, 1, 2, 0x668, 0x800, 0x800),
        entry(6, COUNT, 1, 2, 0x672, 0, 0x3ff),
        entry(17, WRITE | KEEP, 0, 3, 0xfed1_f410, 0, 0x20),
        entry(33, WRITE | KEEP, 1, 2, 0x666, 2, 2),
        entry(33, WRITE | KEEP, 1, 2, 0x666, 4, 4),
    ]
}
fn seal(b: &mut [u8]) {
    b[9] = 0;
    b[9] = b.iter().fold(0u8, |sum, byte| sum.wrapping_sub(*byte));
}
fn table(entries: &[[u8; 24]]) -> Vec<u8> {
    let mut b = vec![0; 68];
    b[..4].copy_from_slice(b"WDAT");
    b[4..8].copy_from_slice(&(68 + 24 * entries.len() as u32).to_le_bytes());
    b[36] = 32;
    b[40] = 0xff;
    b[42..45].fill(0xff);
    b[48..52].copy_from_slice(&600u32.to_le_bytes());
    b[52..56].copy_from_slice(&0x3ffu32.to_le_bytes());
    b[56] = 4;
    b[60] = 1;
    b[64] = entries.len() as u8;
    b.extend(entries.concat());
    seal(&mut b);
    b
}
/// The usable table with one entry replaced.
fn with(index: usize, new: [u8; 24]) -> Result<Program, Error> {
    let mut entries = entries();
    entries[index] = new;
    Program::parse(&table(&entries))
}

#[derive(Default)]
struct Log(Vec<(Register, u8, u32)>);
impl Registers for Log {
    fn read(&mut self, _: Register, width: u8) -> u32 {
        u32::MAX >> (32 - 8 * u32::from(width))
    }
    fn write(&mut self, register: Register, width: u8, value: u32) {
        self.0.push((register, width, value));
    }
}

#[test]
fn every_action_writes_what_the_table_says() {
    let program = Program::parse(&table(&entries())).unwrap();
    assert_eq!(program.memory, Some(0xfed1_f000));
    let mut log = Log::default();
    for action in [
        Action::Stop,
        Action::ClearStatus,
        Action::AllowReset,
        Action::SetCount,
        Action::Start,
        Action::Serve,
    ] {
        program.run(action, 34, &mut log);
    }
    use Register::*;
    assert_eq!(
        log.0,
        [
            (Port(0x668), 2, 0xffff),
            (Port(0x666), 2, 0xffff),
            (Port(0x666), 2, 0xffff),
            (Memory(0x410), 4, 0xffff_ffdf),
            (Port(0x672), 2, 34),
            (Port(0x668), 2, 0xf7ff),
            (Port(0x660), 2, 1),
        ]
    );
}

#[test]
fn a_field_inside_a_register_keeps_the_other_bits() {
    let mut field = entry(9, WRITE | KEEP, 1, 1, 0x668, 1, 3);
    field[6] = 4;
    let mut log = Log::default();
    with(2, field).unwrap().run(Action::Start, 0, &mut log);
    assert_eq!(log.0, [(Register::Port(0x668), 1, 0xdf)]);
}

#[test]
fn the_time_stays_within_the_limits_of_the_timer() {
    let program = Program::parse(&table(&entries())).unwrap();
    assert_eq!(
        [0, 1, 20, 120, u32::MAX].map(|s| program.count(s)),
        [4, 4, 34, 200, 0x3ff]
    );
    // Fewer bits than the stated maximum: never a count that loses its top.
    let narrow = with(4, entry(6, COUNT, 1, 2, 0x672, 0, 0xff)).unwrap();
    assert_eq!(narrow.count(u32::MAX), 0xff);
    assert!(with(4, entry(6, COUNT, 1, 2, 0x672, 0, 0x7f)).is_err());
    assert!(with(4, entry(6, COUNT, 1, 2, 0x672, 0, 0x3f0)).is_err());
}

#[test]
fn registers_of_other_devices_are_refused() {
    // PIC, timer, keyboard, clock, configuration space, past the last port.
    for port in [
        0x20,
        0x43,
        0x64,
        0x70,
        0x3fe,
        0xcf8,
        0xcfc,
        0xcf6 + 1,
        0xffff,
        0x1_0000,
        u64::MAX,
    ] {
        assert!(
            with(0, entry(1, WRITE, 1, 2, port, 1, 1)).is_err(),
            "{port:#x}"
        );
    }
    for port in [0x400, 0xcf6, 0xd00, 0xfffe] {
        assert!(
            with(0, entry(1, WRITE, 1, 2, port, 1, 1)).is_ok(),
            "{port:#x}"
        );
    }
    // RAM, interrupt controllers, HPET, TPM, flash, above 4 GiB.
    for address in [
        0,
        0x10_0000,
        0x7fff_fffc,
        0xfec0_0000,
        0xfed0_00f0,
        0xfed4_0000,
        0xfed4_4ffc,
        0xfee0_00b0,
        0xff00_0000,
        0xffff_fffc,
        0x1_0000_0000,
        u64::MAX - 3,
    ] {
        assert!(
            with(5, entry(17, WRITE, 0, 3, address, 0, 1)).is_err(),
            "{address:#x}"
        );
    }
    for address in [0x8000_0000, 0xfeb0_0000, 0xfed8_0b00] {
        assert!(
            with(5, entry(17, WRITE, 0, 3, address, 0, 1)).is_ok(),
            "{address:#x}"
        );
    }
    // PCI configuration space, unaligned, two pages, bits outside the register.
    assert!(with(5, entry(17, WRITE, 2, 3, 0xfeb0_0000, 0, 1)).is_err());
    assert!(with(5, entry(17, WRITE, 0, 3, 0xfeb0_0002, 0, 1)).is_err());
    assert!(with(0, entry(1, WRITE, 0, 3, 0xfeb0_0000, 1, 1)).is_err());
    assert!(with(0, entry(1, WRITE, 1, 1, 0x660, 1, 0x100)).is_err());
    assert!(with(0, entry(1, WRITE, 1, 1, 0x660, 1, 0)).is_err());
    for width in [0, 4, 0xff] {
        assert!(with(0, entry(1, WRITE, 1, width, 0x660, 1, 1)).is_err());
    }
    let mut shifted = entry(1, WRITE, 1, 1, 0x660, 1, 1);
    for (shift, usable) in [(7, true), (8, false), (32, false), (255, false)] {
        shifted[6] = shift;
        assert_eq!(with(0, shifted).is_ok(), usable, "{shift}");
    }
}

#[test]
fn an_incomplete_or_disabled_table_is_refused() {
    let good = table(&entries());
    for index in [0, 2, 3, 4] {
        let mut entries = entries();
        entries.remove(index);
        assert!(Program::parse(&table(&entries)).is_err(), "{index}");
    }
    // An unknown instruction, and a count that the table fixes itself.
    assert!(with(0, entry(1, 0, 1, 2, 0x660, 1, 1)).is_err());
    assert!(with(4, entry(6, WRITE, 1, 2, 0x672, 9, 0x3ff)).is_err());
    // Header length, PCI device, period 0, too short, minimum, disabled, number of entries.
    for (offset, value) in [
        (36, 33),
        (40, 0),
        (42, 0),
        (43, 0),
        (44, 0),
        (57, 9),
        (60, 0x80),
        (64, 7),
        (67, 1),
    ] {
        let mut bad = good.clone();
        bad[offset] = value;
        seal(&mut bad);
        assert!(Program::parse(&bad).is_err(), "{offset}");
    }
    // None, too short for a slow start, too long after a hang.
    for period in [0u32, 117, 15_001, u32::MAX] {
        let mut bad = good.clone();
        bad[48..52].copy_from_slice(&period.to_le_bytes());
        seal(&mut bad);
        assert!(Program::parse(&bad).is_err());
    }
    for period in [118u32, 15_000] {
        let mut usable = good.clone();
        usable[48..52].copy_from_slice(&period.to_le_bytes());
        seal(&mut usable);
        assert!(Program::parse(&usable).is_ok());
    }
    let mut damaged = good.clone();
    damaged[90] ^= 1;
    assert_eq!(Program::parse(&damaged), Err(Error::Checksum));
    for length in 0..good.len() {
        assert!(Program::parse(&good[..length]).is_err());
    }
    let many = vec![entries()[0]; 33];
    assert!(Program::parse(&table(&many)).is_err());
}

struct Memory(Vec<u8>);
impl PhysicalRead for Memory {
    fn read(&mut self, address: u64, output: &mut [u8]) -> Result<(), Error> {
        let start = address as usize - 0x1000;
        output.copy_from_slice(self.0.get(start..start + output.len()).ok_or(Error::Read)?);
        Ok(())
    }
}

#[test]
fn the_stated_length_is_checked_before_the_table_is_read() {
    let good = table(&entries());
    assert!(Program::read(0x1000, &mut Memory(good.clone())).is_ok());
    for length in [0u32, 67, MAX_SIZE as u32 + 1, u32::MAX] {
        let mut bad = good.clone();
        bad[4..8].copy_from_slice(&length.to_le_bytes());
        bad.resize(2 * MAX_SIZE, 0);
        assert_eq!(
            Program::read(0x1000, &mut Memory(bad)),
            Err(Error::TableLength)
        );
    }
}

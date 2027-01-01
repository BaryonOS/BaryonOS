//! Own tables, compiled with `iasl -oa` from the `.asl` file beside them.
use aml_reader::{Answer, Battery, Error, Flow, Limit, Machine, Reader, Refused, Space, Unit};
use std::{cell::RefCell, rc::Rc, time::Instant};

const LAPTOP: &[u8] = include_bytes!("tables/laptop.aml");
const HOSTILE: &[u8] = include_bytes!("tables/hostile.aml");
const LANGUAGE: &[u8] = include_bytes!("tables/language.aml");

const REFUSED: &[u8] = include_bytes!("tables/refused.aml");

/// Firmware memory of 256 bytes, an embedded controller and a clock. No ports.
struct Fake {
    memory: [u8; 256],
    controller: [u8; 256],
    now: u64,
    /// Real time on top of `now`.
    since: Option<Instant>,
    locks: i32,
    locked_out: bool,
    asked: Vec<(Space, u64, u8)>,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Fake>>);

const NVS: u64 = 0x7f00_0000;
/// From here on the memory belongs to a device.
const REGISTERS: u64 = NVS + 0xf0;

fn sure<T>(value: T) -> Answer<T> {
    Answer {
        value,
        started: true,
    }
}

impl Machine for Shared {
    fn read(&mut self, space: Space, address: u64, width: u8) -> Result<u64, Refused> {
        let mut fake = self.0.borrow_mut();
        fake.asked.push((space, address, width));
        let (bytes, start) = match space {
            Space::Memory => (
                &fake.memory,
                address.checked_sub(NVS).ok_or(Refused)? as usize,
            ),
            Space::Controller => (&fake.controller, address as usize),
            Space::Port => return Err(Refused),
        };
        let bytes = bytes
            .get(start..start + usize::from(width))
            .ok_or(Refused)?;
        Ok(bytes
            .iter()
            .rev()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)))
    }

    fn is_plain_memory(&mut self, address: u64, width: u8) -> bool {
        address + u64::from(width) <= REGISTERS
    }

    fn lock_firmware(&mut self, take: bool) -> Result<(), Refused> {
        let mut fake = self.0.borrow_mut();
        if fake.locked_out {
            return Err(Refused);
        }
        fake.locks += if take { 1 } else { -1 };
        assert!(
            (0..=1).contains(&fake.locks),
            "only the outermost call may arrive"
        );
        Ok(())
    }

    fn now_ns(&mut self) -> u64 {
        let mut fake = self.0.borrow_mut();
        fake.now += 1_000;
        fake.now
            + fake
                .since
                .map_or(0, |since| since.elapsed().as_nanos() as u64)
    }

    fn sleep_ms(&mut self, milliseconds: u64) {
        self.0.borrow_mut().now += milliseconds * 1_000_000;
    }
}

fn machine() -> Shared {
    let mut controller = [0; 256];
    controller[0x10] = 0b0111; // charger, lid open, first battery
    controller[0x20] = 1;
    controller[0x21..0x23].copy_from_slice(&(-800i16).to_le_bytes());
    controller[0x23..0x25].copy_from_slice(&3000u16.to_le_bytes());
    controller[0x25..0x27].copy_from_slice(&11_500u16.to_le_bytes());
    controller[0x27..0x29].copy_from_slice(&4000u16.to_le_bytes());
    controller[0x29..0x2b].copy_from_slice(&5000u16.to_le_bytes());
    controller[0x40..0x48].copy_from_slice(b"SECRET01");
    Shared(Rc::new(RefCell::new(Fake {
        memory: [0; 256],
        controller,
        now: 0,
        since: None,
        locks: 0,
        locked_out: false,
        asked: Vec::new(),
    })))
}

/// Change a table and make its checksum right again.
fn changed(table: &[u8], change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut table = table.to_vec();
    change(&mut table);
    let length = (table.len() as u32).to_le_bytes();
    table[4..8].copy_from_slice(&length);
    table[9] = 0;
    table[9] = table.iter().fold(0u8, |sum, byte| sum.wrapping_sub(*byte));
    table
}

#[test]
fn a_laptop() {
    let fake = machine();
    let mut reader = Reader::new(&[LAPTOP], fake.clone()).unwrap();
    let counts = reader.counts();
    assert_eq!(
        (counts.incomplete, counts.failed_starts, counts.refused),
        (0, 0, 0),
        "{counts:?}"
    );
    let first = Battery {
        unit: Unit::MilliWatt,
        flow: Flow::Discharging,
        critical: false,
        design: Some(50_000),
        full: Some(40_000),
        remaining: Some(30_000),
        rate: Some(8_000),
        millivolt: Some(11_500),
    };
    assert_eq!(reader.batteries(), [Ok(sure(first))]);
    assert_eq!(first.percent(), Some(75));
    assert_eq!(reader.charger(), Ok(Some(sure(true))));
    assert_eq!(reader.lid_open(), Ok(Some(sure(true))));

    // The same program again, with other answers of the controller.
    fake.0.borrow_mut().controller[0x10] = 0b1100;
    let both: Vec<_> = reader
        .batteries()
        .into_iter()
        .map(|b| b.unwrap().value)
        .collect();
    assert_eq!(both.len(), 2);
    assert_eq!(
        (both[1].unit, both[1].flow),
        (Unit::MilliAmpere, Flow::Charging)
    );
    assert_eq!(
        (both[1].remaining, both[1].percent()),
        (None, None),
        "unknown stays unknown"
    );
    assert_eq!(reader.charger(), Ok(Some(sure(false))));
    assert_eq!(reader.lid_open(), Ok(Some(sure(false))));
    assert_eq!(fake.0.borrow().locks, 0);
}

#[test]
fn firmware_memory_is_never_written() {
    let fake = machine();
    let reader = Reader::new(&[LAPTOP], fake.clone()).unwrap();
    // `_INI` wrote 2015 there; only the private copy has it, and `_BST` in `a_laptop` reads it.
    assert!(reader.counts().kept >= 1);
    assert_eq!(fake.0.borrow().memory, [0; 256]);
}

#[test]
fn a_broken_program_costs_only_its_answer() {
    let fake = machine();
    let mut reader = Reader::new(&[HOSTILE], fake.clone()).unwrap();
    // CHSE is an EC region without a controller: initialization is explicitly incomplete,
    // while each later bounded question still reports its own error independently.
    assert_eq!(reader.counts().incomplete, 1);
    assert_eq!(reader.counts().failed_starts, 1);
    let expected = [
        ("endless loop", Error::Limit(Limit::Steps)),
        ("endless calls", Error::Limit(Limit::Steps)),
        ("a minute of sleep", Error::Limit(Limit::Sleep)),
        ("text that doubles", Error::Limit(Limit::Size)),
        ("buffer of 2 GB", Error::Limit(Limit::Size)),
        ("circle of references", Error::Answer),
        ("write to the SMI port", Error::Refused),
        ("ordinary memory", Error::Refused),
        ("PCI configuration", Error::Refused),
        ("behind its own region", Error::Answer),
        ("around the end of memory", Error::Answer),
        ("division by zero", Error::Answer),
        ("fault while it holds the lock", Error::Answer),
        ("field over the end of a buffer", Error::Answer),
        ("text instead of a list", Error::Answer),
    ];
    for (case, (name, error)) in expected.into_iter().enumerate() {
        fake.0.borrow_mut().controller[0] = case as u8;
        assert_eq!(reader.batteries(), [Err(error)], "{name}");
        assert_eq!(fake.0.borrow().locks, 0, "{name}");
        // The next question is answered as if nothing happened.
        fake.0.borrow_mut().controller[0] = 99;
        assert!(matches!(reader.batteries()[..], [Ok(_)]), "after: {name}");
    }
    let fake = fake.0.borrow();
    assert!(
        fake.asked.iter().all(|(space, _, _)| *space != Space::Port),
        "the write was never passed on"
    );
}

#[test]
fn time_ends_a_loop_when_the_steps_do_not() {
    struct Slow(Shared);
    impl Machine for Slow {
        fn read(&mut self, space: Space, address: u64, width: u8) -> Result<u64, Refused> {
            self.0.read(space, address, width)
        }
        fn is_plain_memory(&mut self, address: u64, width: u8) -> bool {
            self.0.is_plain_memory(address, width)
        }
        fn lock_firmware(&mut self, take: bool) -> Result<(), Refused> {
            self.0.lock_firmware(take)
        }
        fn now_ns(&mut self) -> u64 {
            self.0.sleep_ms(1);
            self.0.now_ns()
        }
        fn sleep_ms(&mut self, milliseconds: u64) {
            self.0.sleep_ms(milliseconds);
        }
    }
    let mut reader = Reader::new(&[HOSTILE], Slow(machine())).unwrap();
    assert_eq!(reader.batteries(), [Err(Error::Limit(Limit::Time))]);
}

#[test]
fn a_lock_that_the_firmware_keeps() {
    let fake = machine();
    let mut reader = Reader::new(&[LAPTOP], fake.clone()).unwrap();
    fake.0.borrow_mut().locked_out = true;
    assert_eq!(reader.charger(), Err(Error::Limit(Limit::FirmwareLock)));
}

#[test]
fn a_lock_that_cannot_be_given_back_is_tried_again() {
    struct Stuck(Shared, Rc<RefCell<bool>>);
    impl Machine for Stuck {
        fn read(&mut self, space: Space, address: u64, width: u8) -> Result<u64, Refused> {
            self.0.read(space, address, width)
        }
        fn is_plain_memory(&mut self, address: u64, width: u8) -> bool {
            self.0.is_plain_memory(address, width)
        }
        fn lock_firmware(&mut self, take: bool) -> Result<(), Refused> {
            if !take && *self.1.borrow() {
                return Err(Refused);
            }
            self.0.lock_firmware(take)
        }
        fn now_ns(&mut self) -> u64 {
            self.0.now_ns()
        }
        fn sleep_ms(&mut self, milliseconds: u64) {
            self.0.sleep_ms(milliseconds);
        }
    }
    let (fake, stuck) = (machine(), Rc::new(RefCell::new(false)));
    let mut reader = Reader::new(&[LAPTOP], Stuck(fake.clone(), stuck.clone())).unwrap();
    *stuck.borrow_mut() = true;
    assert_eq!(reader.charger(), Err(Error::Limit(Limit::FirmwareLock)));
    assert_eq!(fake.0.borrow().locks, 1);
    *stuck.borrow_mut() = false;
    assert_eq!(reader.charger(), Ok(Some(sure(true))));
    assert_eq!(fake.0.borrow().locks, 0);
}

#[test]
fn tables_are_checked_before_they_run() {
    let new = |tables: &[&[u8]]| Reader::new(tables, machine()).map(drop);
    let other = changed(LAPTOP, |table| table[..4].copy_from_slice(b"SSDT"));
    assert_eq!(new(&[LAPTOP, &other]), Ok(()));
    assert_eq!(new(&[]), Err(Error::Table));
    assert_eq!(new(&[&other]), Err(Error::Table), "the first is the DSDT");
    assert_eq!(
        new(&[LAPTOP, LAPTOP]),
        Err(Error::Table),
        "only the first is one"
    );
    assert_eq!(
        new(&[&LAPTOP[..LAPTOP.len() - 1]]),
        Err(Error::Table),
        "length"
    );
    assert_eq!(new(&[&LAPTOP[..8]]), Err(Error::Table));
    let mut wrong = LAPTOP.to_vec();
    wrong[40] ^= 1;
    assert_eq!(new(&[&wrong]), Err(Error::Table), "checksum");
    let empty = changed(&other, |table| table.truncate(36));
    let mut many = vec![&empty[..]; 32];
    many[0] = LAPTOP;
    assert_eq!(new(&many), Ok(()));
    many.push(&empty);
    assert_eq!(new(&many), Err(Error::Table));
    let large = changed(&other, |table| table.resize(2 * 1024 * 1024, 0xa3));
    assert_eq!(new(&[LAPTOP, &large]), Err(Error::Table));
}

#[test]
fn a_table_that_stops_halfway_is_told_apart_from_no_battery() {
    let half = changed(LAPTOP, |table| table.truncate(300));
    let mut reader = Reader::new(&[&half], machine()).unwrap();
    assert_eq!(reader.counts().incomplete, 1);
    assert_eq!(reader.lid_open(), Ok(None));
    let none = changed(LAPTOP, |table| table.truncate(36));
    let mut reader = Reader::new(&[&none], machine()).unwrap();
    assert_eq!(
        (reader.counts().incomplete, reader.batteries()),
        (0, vec![])
    );
}

#[test]
fn numbers_that_contradict_each_other_give_no_percentage() {
    let battery = |full, remaining| Battery {
        unit: Unit::MilliWatt,
        flow: Flow::Idle,
        critical: false,
        design: None,
        full,
        remaining,
        rate: None,
        millivolt: None,
    };
    for (full, remaining, percent) in [
        (Some(1000), Some(0), Some(0)),
        (Some(1000), Some(999), Some(99)),
        (Some(1000), Some(1050), Some(100)),
        (Some(1000), Some(1051), None),
        (Some(0), Some(0), None),
        (None, Some(5), None),
        (Some(u32::MAX - 1), Some(u32::MAX - 1), Some(100)),
    ] {
        assert_eq!(
            battery(full, remaining).percent(),
            percent,
            "{full:?} {remaining:?}"
        );
    }
}

/// Runs the checks in `language.asl`, which ACPICA's own interpreter also passes.
#[test]
fn the_language() {
    use aml_interpreter::aml::{namespace::AmlName, object::Object, Interpreter};
    let interpreter = Interpreter::new(Free, LANGUAGE[8]);
    interpreter.load_table(&LANGUAGE[36..]).unwrap();
    let call = |name: &str| {
        interpreter
            .evaluate(name.parse::<AmlName>().unwrap(), vec![])
            .unwrap()
    };
    let failed = call("\\TEST").as_integer().unwrap();
    let package = call("\\BAD");
    let object_guard = package.try_read().unwrap();
    let Object::Package(ref list) = *object_guard else {
        panic!("no list")
    };
    let numbers: Vec<_> = list[..failed as usize]
        .iter()
        .map(|number| number.as_integer().unwrap())
        .collect();
    assert_eq!(numbers, [], "these checks failed");
}

/// A table of our own with `code` in it.
fn table(code: &[u8]) -> Vec<u8> {
    changed(LAPTOP, |table| {
        table.truncate(36);
        table.extend_from_slice(code);
    })
}

/// An operation, the length of what follows in the form of four bytes, and what follows.
fn package(operation: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let parts = parts.concat();
    let length = parts.len() + 4;
    let lengths = [
        0xc0 | (length & 15) as u8,
        (length >> 4) as u8,
        (length >> 12) as u8,
        (length >> 20) as u8,
    ];
    [operation, &lengths, &parts].concat()
}

/// A lid whose `_LID` has this code.
fn lid(code: &[u8]) -> Vec<u8> {
    let method = package(&[0x14], &[b"_LID\0", code]);
    package(
        &[0x5b, 0x82],
        &[b"LID0", b"\x08_HID\x0c\x41\xd0\x0c\x0d", &method],
    )
}

fn in_real_time() -> (Shared, Instant) {
    let (fake, start) = (machine(), Instant::now());
    fake.0.borrow_mut().since = Some(start);
    (fake, start)
}

#[test]
fn a_long_list_of_fields_counts_as_many_steps() {
    // OperationRegion (REGX, SystemMemory, ...), and in an endless loop a Field of 1.5 MB.
    let region = b"\x5b\x80REGX\x00\x0c\x00\x00\x00\x7f\x0a\x10";
    let entries = [0, 1].repeat(750_000);
    let field = package(&[0x5b, 0x81], &[b"REGX\0", &entries]);
    let code = package(&[0xa2], &[&[1], &field]);
    let table = table(&[&region[..], &lid(&code)].concat());
    let (fake, _) = in_real_time();
    let mut reader = Reader::new(&[&table], fake).unwrap();
    let start = Instant::now();
    assert!(matches!(reader.lid_open(), Err(Error::Limit(_))));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn accesses_at_the_edges() {
    // Four bytes at once, from two below the progress codes.
    let region = b"\x5b\x80PRTY\x01\x0a\x7e\x0a\x04";
    let field = package(&[0x5b, 0x81], &[b"PRTY\x03PRTZ\x20"]);
    let table_of =
        |region: &[u8], field: &[u8], code: &[u8]| table(&[region, field, &lid(code)].concat());
    let fake = machine();
    let code = b"\xa4PRTZ";
    let mut reader = Reader::new(&[&table_of(region, &field, code)], fake.clone()).unwrap();
    assert_eq!(reader.lid_open(), Err(Error::Refused));
    let asked = |fake: &Shared| {
        fake.0
            .borrow()
            .asked
            .iter()
            .any(|(space, ..)| *space == Space::Port)
    };
    assert!(!asked(&fake));
    // The last four bytes that there are: their end does not fit in 64 bits.
    let region = b"\x5b\x80TOPR\x00\x0e\xf8\xff\xff\xff\xff\xff\xff\xff\x0a\x08";
    let field = package(&[0x5b, 0x81], &[b"TOPR\x03\x00\x20TOPF\x20"]);
    let code = b"\x70\x01TOPF\xa4\x01";
    let mut reader = Reader::new(&[&table_of(region, &field, code)], machine()).unwrap();
    assert_eq!(reader.lid_open(), Err(Error::Refused));
}

#[test]
fn a_start_method_that_never_ends_leaves_time_for_the_rest() {
    let start = package(&[0x14], &[b"_INI\0", &package(&[0xa2], &[&[1]])]);
    let table = table(&[start, lid(&[0xa4, 1])].concat());
    let mut reader = Reader::new(&[&table], machine()).unwrap();
    assert_eq!(reader.counts().incomplete, 0);
    let open = Answer {
        value: true,
        started: false,
    };
    assert_eq!(reader.lid_open(), Ok(Some(open)));
}

#[test]
fn devices_deep_inside_each_other_are_refused() {
    let nest = |depth| {
        (0..depth).fold(vec![], |inner, _| {
            package(&[0x5b, 0x82], &[b"DEEP", &inner])
        })
    };
    for (depth, incomplete) in [(50, 0), (100, 1), (5_000, 1)] {
        let (fake, start) = in_real_time();
        let reader = Reader::new(&[&table(&nest(depth))], fake).unwrap();
        assert_eq!(reader.counts().incomplete, incomplete, "{depth}");
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    }
}

#[test]
fn what_follows_a_failed_statement_lands_where_it_belongs() {
    use aml_interpreter::aml::{namespace::AmlName, Interpreter};
    const BREAK: u8 = 0xa5;
    let stray = package(&[0xa0], &[&[1, BREAK]]);
    let device = package(&[0x5b, 0x82], &[b"XXXX", &stray, b"\x08VALB\x01"]);
    let code = [&device[..], b"\x08VALA\x01"].concat();
    let interpreter = Interpreter::new(Free, 2);
    assert_eq!(interpreter.load_table(&code).unwrap(), 1);
    for name in ["\\VALA", "\\XXXX.VALB"] {
        let value = interpreter.evaluate(name.parse::<AmlName>().unwrap(), vec![]);
        assert_eq!(value.unwrap().as_integer().unwrap(), 1, "{name}");
    }
}

#[test]
fn a_method_that_fails_leaves_no_names() {
    use aml_interpreter::aml::{
        namespace::{AmlName, NamespaceLevelKind},
        object::Object,
        Interpreter,
    };
    let interpreter = Interpreter::new(Free, REFUSED[8]);
    interpreter.load_table(&REFUSED[36..]).unwrap();
    let ask = |name: &str| interpreter.evaluate(name.parse::<AmlName>().unwrap(), vec![]);
    assert!(ask("\\_SB.BAT1._BIF").is_err());
    assert!(ask("\\_SB.BAT1._BIF.TMP0").is_err());
    // Not text any more: an error, not other text.
    assert!(ask("\\TEXT").is_err());
    let argument = vec![Object::Integer(1).wrap()];
    assert!(interpreter
        .evaluate("\\DEEP".parse().unwrap(), argument)
        .is_err());
    let mut space = interpreter.namespace.lock();
    let left = space.traverse(|_, level| {
        assert_ne!(level.kind, NamespaceLevelKind::MethodLocals);
        Ok(true)
    });
    left.unwrap();
}

struct Free;

impl aml_interpreter::Handler for Free {
    fn step(&self) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
    fn read(
        &self,
        space: aml_interpreter::RegionSpace,
        _: u64,
        _: u8,
    ) -> Result<u64, aml_interpreter::AmlError> {
        Err(aml_interpreter::AmlError::Refused(space))
    }
    fn write(
        &self,
        space: aml_interpreter::RegionSpace,
        _: u64,
        _: u8,
        _: u64,
    ) -> Result<(), aml_interpreter::AmlError> {
        Err(aml_interpreter::AmlError::Refused(space))
    }
    fn nanos_since_boot(&self) -> u64 {
        0
    }
    fn stall(&self, _: u64) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
    fn sleep(&self, _: u64) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
    fn lock_firmware(&self, _: bool) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
}

#[test]
fn a_refused_statement_does_not_take_the_rest_of_the_table() {
    let mut reader = Reader::new(&[REFUSED], machine()).unwrap();
    let counts = reader.counts();
    // Three times `If`, the region, the field in it, and a device without a readable name.
    assert_eq!((counts.incomplete, counts.skipped), (0, 6), "{counts:?}");
    // `_LID` also writes a progress code, which costs nothing.
    assert_eq!(reader.lid_open(), Ok(Some(sure(true))));
}

#[test]
fn a_newer_value_of_the_firmware_wins_from_the_private_copy() {
    let fake = machine();
    let mut reader = Reader::new(&[LAPTOP], fake.clone()).unwrap();
    let remaining = |reader: &mut Reader<Shared>| reader.batteries()[0].unwrap().value.remaining;
    assert_eq!(remaining(&mut reader), Some(30_000), "`_INI` wrote 2015");
    // Now the firmware writes 1 there, and `_BST` takes its other branch.
    fake.0.borrow_mut().memory[0] = 1;
    assert_eq!(remaining(&mut reader), Some(50));
    fake.0.borrow_mut().memory[0] = 0;
    assert_eq!(
        remaining(&mut reader),
        Some(50),
        "the copy is gone for good"
    );
}

#[test]
fn a_device_register_in_memory_gets_no_private_copy() {
    let fake = machine();
    fake.0.borrow_mut().memory[0xf1] = 1;
    let mut reader = Reader::new(&[REFUSED], fake.clone()).unwrap();
    assert_eq!(reader.charger(), Err(Error::Refused));
    assert_eq!(fake.0.borrow().memory[0xf0], 0);
}

#[test]
fn each_battery_answers_for_itself() {
    let fake = machine();
    let mut reader = Reader::new(&[REFUSED], fake.clone()).unwrap();
    assert_eq!(reader.counts().failed_starts, 1);
    let first = reader.batteries();
    assert!(
        matches!(
            first[..],
            [Err(Error::Refused), Ok(Answer { started: false, .. })]
        ),
        "{first:?}"
    );
    assert_eq!(reader.batteries(), first, "nothing is left of a failure");
    // The bays that were empty at the start are asked again. The first has a start method that never
    // ran, the second has none.
    fake.0.borrow_mut().memory[0x80] = 0x1f;
    let later = reader.batteries();
    let (Ok(missed), Ok(good)) = (later[1], later[2]) else {
        panic!("{later:?}");
    };
    assert_eq!((missed.started, good.started), (false, true));
    assert_eq!(good.value.percent(), Some(75));
    assert_eq!(reader.counts().failed_starts, 1);
}

/// Damaged tables give an answer or an error, within the limits. `AML_ROUNDS` makes it longer.
#[test]
fn damaged_tables_end() {
    let rounds = std::env::var("AML_ROUNDS").map_or(200, |text| text.parse().unwrap());
    let seed = std::env::var("AML_SEED").map_or(1, |text| text.parse().unwrap());
    let mut state: u64 = seed;
    let mut random = |below: usize| {
        // xorshift64
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 16) as usize % below
    };
    for round in 0..rounds {
        let source = [LAPTOP, HOSTILE, LANGUAGE, REFUSED][round % 4];
        let table = changed(source, |table| {
            for _ in 0..=random(8) {
                let at = 36 + random(table.len() - 36);
                match random(6) {
                    0 => table[at] = random(256) as u8,
                    1 => table[at] ^= 1 << random(8),
                    2 => table[at] = [0, 1, 0xff, 0x5b, 0x0a, 0x0e, 0x12, 0xa0][random(8)],
                    3 => table.truncate(at.max(40)),
                    4 => {
                        let end = (at + 1 + random(16)).min(table.len());
                        table.drain(at..end);
                    }
                    _ => {
                        let end = (at + 1 + random(32)).min(table.len());
                        let part = table[at..end].to_vec();
                        let to = 36 + random(table.len() - 36);
                        table.splice(to..to, part);
                    }
                }
                if table.len() < 40 {
                    table.resize(40, 0);
                }
            }
        });
        let (fake, start) = in_real_time();
        if let Ok(mut reader) = Reader::new(&[&table], fake) {
            let _ = (reader.batteries(), reader.charger(), reader.lid_open());
        }
        // Loading and starting have 5 seconds each, and each of 32 devices half a second.
        let time = start.elapsed().as_secs();
        assert!(time < 30, "round {round} of seed {seed} took {time} s");
    }
}

fn review_interpreter(revision: u8) -> aml_interpreter::aml::Interpreter<Free> {
    let table = include_bytes!("tables/review2572.aml");
    let interpreter = aml_interpreter::aml::Interpreter::new(Free, revision);
    interpreter.load_table(&table[36..]).unwrap();
    interpreter
}

#[test]
fn reviewed_match_resolves_names_and_propagates_errors() {
    let interpreter = review_interpreter(2);
    let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
    // The second element is missing: the successful first match must not resolve it.
    assert_eq!(ask("\\MTCH").unwrap().as_integer().unwrap(), 0);
    assert!(ask("\\MERR").is_err(), "missing package element propagates");
}

#[test]
fn reviewed_method_aliases_keep_the_defining_scope() {
    let interpreter = review_interpreter(2);
    for name in ["\\_SB.DEV1.ALIS", "\\_SB.DEV1.ALI2", "\\_SB.DEV1.CALL"] {
        assert_eq!(
            interpreter
                .evaluate(name.parse().unwrap(), vec![])
                .unwrap()
                .as_integer()
                .unwrap(),
            7,
            "{name}"
        );
    }
}

#[test]
fn reviewed_invocation_names_expire_on_return_eof_and_nested_error() {
    use aml_interpreter::aml::{namespace::NamespaceLevelKind, object::Object};
    let interpreter = review_interpreter(2);
    // A pre-existing subtree below a method name belongs to the table, not the invocation.
    {
        let mut space = interpreter.namespace.lock();
        space
            .add_level("\\TEMP".parse().unwrap(), NamespaceLevelKind::Scope)
            .unwrap();
        space
            .insert("\\TEMP.KEEP".parse().unwrap(), Object::Integer(42).wrap())
            .unwrap();
    }
    let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
    for (name, value) in [
        ("\\TEMP", 3),
        ("\\TEMP", 3),
        ("\\TEMP.KEEP", 42),
        ("\\PRES", 8),
        ("\\KEEP", 8),
    ] {
        assert_eq!(ask(name).unwrap().as_integer().unwrap(), value, "{name}");
    }
    ask("\\EOF0").unwrap();
    for _ in 0..2 {
        assert!(ask("\\NEST").is_err());
        for name in ["\\TMP0", "\\TMP1", "\\TMP2", "\\TMP3", "\\TMP4"] {
            assert!(ask(name).is_err(), "temporary name survived: {name}");
        }
        assert_eq!(ask("\\KEEP").unwrap().as_integer().unwrap(), 8);
        assert_eq!(ask("\\TEMP").unwrap().as_integer().unwrap(), 3);
    }
}

#[test]
fn implicit_integer_stores_use_the_dsdt_revision() {
    use aml_interpreter::aml::object::Object;
    for (revision, expected) in [(1, 0), (2, 0x1_0000_0000)] {
        let interpreter = review_interpreter(revision);
        assert_eq!(
            interpreter
                .evaluate("\\WIDT".parse().unwrap(), vec![])
                .unwrap()
                .as_integer()
                .unwrap(),
            expected
        );
        assert_eq!(
            interpreter
                .evaluate(
                    "\\ISTR".parse().unwrap(),
                    vec![Object::Integer(0x1_0000_0000).wrap()]
                )
                .unwrap()
                .as_integer()
                .unwrap(),
            expected
        );
    }
}

#[test]
fn reviewed_alias_sources_search_ancestor_scopes() {
    let interpreter = review_interpreter(2);
    let answer = interpreter.evaluate("\\_SB.LIDA._LID".parse().unwrap(), vec![]);
    assert!(
        matches!(answer.as_ref().map(|value| value.as_integer()), Ok(Ok(7))),
        "{answer:?}"
    );
    let table = include_bytes!("tables/review2572.aml");
    let mut reader = Reader::new(&[table], machine()).unwrap();
    assert_eq!(reader.lid_open(), Ok(Some(sure(true))));
}

#[test]
fn reviewed_implicit_string_stores_use_hexadecimal_width_and_stopping_rules() {
    use aml_interpreter::aml::object::Object;
    for (revision, long, tail) in [
        (1, 0x1234_5678, 0xffff_ffff),
        (2, 0x1234_5678_9abc_def0, u64::MAX),
    ] {
        let interpreter = review_interpreter(revision);
        for (text, expected) in [
            ("0", 0),
            ("10", 16),
            ("aBcDrest", 0xabcd),
            ("0x10", 0),
            ("not hex", 0),
            ("12\0FF", 0x12),
            ("123456789ABCDEF01", long),
            ("FFFFFFFFFFFFFFFFF", tail),
        ] {
            let answer = interpreter.evaluate(
                "\\SSTR".parse().unwrap(),
                vec![Object::String(text.into()).wrap()],
            );
            assert!(
                matches!(answer.as_ref().map(|value| value.as_integer()), Ok(Ok(value)) if value == expected),
                "revision {revision}, {text:?}: {answer:?}"
            );
        }
        let before = interpreter
            .evaluate("\\WORD".parse().unwrap(), vec![])
            .unwrap()
            .as_integer()
            .unwrap();
        assert!(interpreter
            .evaluate(
                "\\SSTR".parse().unwrap(),
                vec![Object::String(String::new()).wrap()]
            )
            .is_err());
        assert_eq!(
            interpreter
                .evaluate("\\WORD".parse().unwrap(), vec![])
                .unwrap()
                .as_integer()
                .unwrap(),
            before
        );
    }
}

#[test]
fn reviewed_string_store_preserves_non_integer_destinations() {
    use aml_interpreter::aml::{object::Object, IntegerSize};
    for width in [IntegerSize::FourBytes, IntegerSize::EightBytes] {
        let mut buffer = Object::Buffer(vec![0; 4]);
        buffer
            .replace_with_implicit_casting(Object::String("10".into()), width)
            .unwrap();
        assert_eq!(buffer.as_buffer().unwrap(), &[b'1', b'0', 0, 0]);
        let mut string = Object::String("old".into());
        string
            .replace_with_implicit_casting(Object::String("10".into()), width)
            .unwrap();
        assert!(matches!(string, Object::String(ref value) if value == "10"));
    }
}

#[test]
fn reviewed_buffer_initializers_set_the_minimum_size_and_obey_the_limit() {
    use aml_interpreter::aml::{object::Object, AmlError, Interpreter, Limit, MAX_OBJECT};
    let interpreter = review_interpreter(2);
    for size in [0, 2, 4, 6] {
        let answer = interpreter
            .evaluate(
                "\\BUFR".parse().unwrap(),
                vec![Object::Integer(size).wrap()],
            )
            .unwrap();
        let mut expected = vec![0x11, 0x22, 0x33, 0x44];
        expected.resize(usize::max(size as usize, 4), 0);
        assert_eq!(answer.try_read().unwrap().as_buffer().unwrap(), &expected);
    }
    assert!(matches!(
        interpreter.evaluate(
            "\\BUFR".parse().unwrap(),
            vec![Object::Integer(MAX_OBJECT as u64 + 1).wrap()]
        ),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    // An undersized declaration must not bypass the limit via a longer initializer.
    let initializer = vec![0x11; MAX_OBJECT + 1];
    let code = package(&[0x11], &[&[0], &initializer]);
    let method = package(&[0x14], &[b"BIGB\0", &[0xa4], &code]);
    let interpreter = Interpreter::new(Free, 2);
    interpreter.load_table(&method).unwrap();
    assert!(matches!(
        interpreter.evaluate("\\BIGB".parse().unwrap(), vec![]),
        Err(AmlError::TooMuch(Limit::Size))
    ));
}

#[test]
fn reviewed_scalar_argument_stores_rebind_without_changing_caller_objects() {
    use aml_interpreter::aml::object::Object;
    let interpreter = review_interpreter(2);
    let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
    let assigned = ask("\\SCAL");
    assert!(
        matches!(assigned.as_ref().map(|value| value.as_integer()), Ok(Ok(1))),
        "{assigned:?}"
    );
    let caller = ask("\\FLAG");
    assert!(
        matches!(caller.as_ref().map(|value| value.as_integer()), Ok(Ok(0))),
        "{caller:?}"
    );
    for (name, value) in [("\\LOCL", 0), ("\\AREF", 1), ("\\LREF", 1), ("\\ISST", 1)] {
        assert_eq!(ask(name).unwrap().as_integer().unwrap(), value, "{name}");
    }
    assert!(
        matches!(&*ask("\\ASTR").unwrap().try_read().unwrap(), Object::String(value) if value == "orig")
    );
    // Whole-buffer/package assignment rebinds ArgX; element mutation still shares the object.
    assert_eq!(
        ask("\\IBUF")
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        &[3, 4]
    );
    let package = ask("\\IPKG").unwrap();
    let object_guard = package.try_read().unwrap();
    let Object::Package(ref elements) = *object_guard else {
        panic!("not a package")
    };
    assert_eq!(elements[0].as_integer().unwrap(), 3);
    ask("\\IMUT").unwrap();
    assert_eq!(
        ask("\\ABUF")
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        &[9, 4]
    );
    assert_eq!(elements[0].as_integer().unwrap(), 9);
    assert_eq!(
        interpreter
            .resolve_name_path(ask("\\IREF").unwrap())
            .unwrap()
            .as_integer()
            .unwrap(),
        1
    );
    assert_eq!(elements[1].as_integer().unwrap(), 1);
}

#[test]
fn reviewed_returned_packages_keep_local_objects_without_eager_io() {
    use aml_interpreter::aml::object::Object;
    let interpreter = review_interpreter(2);
    let returned = interpreter
        .evaluate("\\RETP".parse().unwrap(), vec![])
        .unwrap();
    let object_guard = returned.try_read().unwrap();
    let Object::Package(ref elements) = *object_guard else {
        panic!("not a package")
    };
    let rate = interpreter.resolve_name_path(elements[1].clone());
    assert!(
        matches!(rate.as_ref().map(|value| value.as_integer()), Ok(Ok(100))),
        "{rate:?}"
    );
    let object_guard = elements[4].try_read().unwrap();
    let Object::Package(ref nested) = *object_guard else {
        panic!("not nested")
    };
    assert_eq!(
        interpreter
            .resolve_name_path(nested[0].clone())
            .unwrap()
            .as_integer()
            .unwrap(),
        100
    );
    assert!(interpreter
        .evaluate("\\RETP.RATE".parse().unwrap(), vec![])
        .is_err());
    let field_package = interpreter
        .evaluate("\\FLDP".parse().unwrap(), vec![])
        .unwrap();
    let object_guard = field_package.try_read().unwrap();
    let Object::Package(ref field_elements) = *object_guard else {
        panic!("not a field package")
    };
    // Free refuses I/O; construction must retain the field object without reading it.
    assert!(matches!(
        &*interpreter
            .resolve_name_path(field_elements[0].clone())
            .unwrap()
            .try_read()
            .unwrap(),
        Object::FieldUnit(_)
    ));
    let forward = interpreter
        .evaluate("\\FRET".parse().unwrap(), vec![])
        .unwrap();
    let object_guard = forward.try_read().unwrap();
    let Object::Package(ref forward_elements) = *object_guard else {
        panic!("not a forward package")
    };
    assert!(interpreter
        .resolve_name_path(forward_elements[0].clone())
        .is_err());
    interpreter.load_table(b"\x08LATR\x0a\x4d").unwrap();
    assert_eq!(
        interpreter
            .resolve_name_path(forward_elements[0].clone())
            .unwrap()
            .as_integer()
            .unwrap(),
        77
    );
    let static_forward = interpreter
        .evaluate("\\FWD0".parse().unwrap(), vec![])
        .unwrap();
    let object_guard = static_forward.try_read().unwrap();
    let Object::Package(ref static_elements) = *object_guard else {
        panic!("not a forward package")
    };
    assert_eq!(
        interpreter
            .resolve_name_path(static_elements[0].clone())
            .unwrap()
            .as_integer()
            .unwrap(),
        55
    );
    let table = include_bytes!("tables/review2572.aml");
    let mut reader = Reader::new(&[table], machine()).unwrap();
    assert_eq!(reader.batteries()[0].unwrap().value.rate, Some(100));
}

#[test]
fn reviewed_scope_uses_existing_ancestor_and_exact_qualified_levels() {
    use aml_interpreter::aml::namespace::AmlName;
    let interpreter = review_interpreter(2);
    for (name, expected) in [
        ("\\_SB.PCX0.BAT0.VAL0", 7),
        ("\\_SB.PCX0.BAT0.VAL1", 8),
        ("\\_SB.PCX0.BAT0.VAL2", 9),
        ("\\ROOT", 9),
    ] {
        let answer = interpreter.evaluate(name.parse().unwrap(), vec![]);
        assert!(
            matches!(answer.as_ref().map(|value| value.as_integer()), Ok(Ok(value)) if value == expected),
            "{name}: {answer:?}"
        );
    }
    let root = AmlName::root();
    assert!(interpreter
        .namespace
        .lock()
        .search_for_level(&"\\_SB.PCX0.DEV0.BAT0".parse().unwrap(), &root)
        .is_err());
    let current = "\\_SB.PCX0.DEV0".parse().unwrap();
    assert!(interpreter
        .namespace
        .lock()
        .search_for_level(&"BAT0.SUB0".parse().unwrap(), &current)
        .is_err());
    // Missing absolute scopes must not be manufactured by loading another block.
    let missing = package(&[0x10], &[b"\\MIS0", b"\x08DATA\x01"]);
    assert_eq!(interpreter.load_table(&missing).unwrap(), 1);
    assert!(interpreter
        .namespace
        .lock()
        .search_for_level(&"\\MIS0".parse().unwrap(), &root)
        .is_err());
}

#[test]
fn reviewed_explicit_conversions_replace_supported_target_types() {
    use aml_interpreter::aml::object::Object;
    for revision in [1, 2] {
        let interpreter = review_interpreter(revision);
        let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
        let integer = ask("\\XINT");
        assert!(
            matches!(integer.as_ref().map(|value| value.as_integer()), Ok(Ok(42))),
            "{integer:?}"
        );
        let stored = ask("\\CNTI");
        assert!(
            matches!(stored.as_ref().map(|value| value.as_integer()), Ok(Ok(42))),
            "{stored:?}"
        );
        let buffer = ask("\\XBUF").unwrap();
        let mut bytes = vec![2, 1];
        bytes.resize(if revision == 1 { 4 } else { 8 }, 0);
        assert_eq!(buffer.try_read().unwrap().as_buffer().unwrap(), &bytes);
        assert_eq!(
            ask("\\CNBF")
                .unwrap()
                .try_read()
                .unwrap()
                .as_buffer()
                .unwrap(),
            &bytes
        );
        for (method, target, expected) in [
            ("\\XSTR", "\\CNST", Some("ok")),
            ("\\XDEC", "\\CNDC", Some("42")),
            ("\\XHEX", "\\CNHX", None),
        ] {
            let result = ask(method).unwrap();
            let stored = ask(target).unwrap();
            let result_guard = result.try_read().unwrap();
            let stored_guard = stored.try_read().unwrap();
            let (Object::String(actual), Object::String(saved)) = (&*result_guard, &*stored_guard)
            else {
                panic!("{method}: result {result:?}, stored {stored:?}")
            };
            assert_eq!(actual, saved);
            if let Some(expected) = expected {
                assert_eq!(actual, expected);
            }
        }
        assert_eq!(ask("\\XALS").unwrap().as_integer().unwrap(), 42);
        assert_eq!(ask("\\CNAL").unwrap().as_integer().unwrap(), 42);
    }
}

#[test]
fn reviewed_explicit_conversion_targets_keep_references_fields_and_refusals() {
    use aml_interpreter::aml::{
        object::{Object, ObjectType},
        AmlError, Operation,
    };
    let interpreter = review_interpreter(2);
    let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
    assert_eq!(ask("\\XREF").unwrap().as_integer().unwrap(), 42);
    assert_eq!(ask("\\CNRF").unwrap().as_integer().unwrap(), 42);
    assert_eq!(
        ask("\\XIND")
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        &[0x11, 42, 0x33]
    );
    let returned_package = ask("\\XIPK").unwrap();
    let object_guard = returned_package.try_read().unwrap();
    let Object::Package(ref elements) = *object_guard else {
        panic!("not a package")
    };
    assert!(matches!(&*elements[0].try_read().unwrap(), Object::String(value) if value == "ok"));
    assert!(matches!(ask("\\XFLD"), Err(AmlError::Refused(_))));
    for name in ["\\XNUL", "\\XDBG"] {
        assert_eq!(ask(name).unwrap().as_integer().unwrap(), 42);
    }
    assert!(ask("\\XERR").is_err());
    assert_eq!(ask("\\CNER").unwrap().as_integer().unwrap(), 11);
    // A type converter does not grant permission to replace a control method.
    let bad = package(&[0x14], &[b"BADT\0", b"\x99\x0d0x2A\0ASGN"]);
    interpreter.load_table(&bad).unwrap();
    assert!(matches!(
        ask("\\BADT"),
        Err(AmlError::InvalidOperationOnObject {
            op: Operation::Store,
            typ: ObjectType::Method
        })
    ));
    assert_eq!(ask("\\SCAL").unwrap().as_integer().unwrap(), 1);
}

#[test]
fn reviewed_implicit_integer_strings_use_full_dsdt_hex_width() {
    use aml_interpreter::aml::object::Object;
    for (revision, one, number, ones, zero) in [
        (1, "00000001", "55667788", "FFFFFFFF", "00000000"),
        (
            2,
            "0000000000000001",
            "1122334455667788",
            "FFFFFFFFFFFFFFFF",
            "0000000000000000",
        ),
    ] {
        let interpreter = review_interpreter(revision);
        for (value, expected) in [
            (1, one),
            (0x1122_3344_5566_7788, number),
            (u64::MAX, ones),
            (0, zero),
        ] {
            let result = interpreter
                .evaluate(
                    "\\IHEX".parse().unwrap(),
                    vec![Object::Integer(value).wrap()],
                )
                .unwrap();
            assert!(
                matches!(&*result.try_read().unwrap(), Object::String(actual) if actual == expected),
                "revision {revision}, {value:X}: {result:?}"
            );
        }
        // BCD changes number format; it is not one of the five explicit data-type converters.
        for (name, value) in [("\\XBCD", 0x2a), ("\\XTBC", 0x42)] {
            let result = interpreter.evaluate(name.parse().unwrap(), vec![]).unwrap();
            let expected = if revision == 1 {
                format!("{value:08X}")
            } else {
                format!("{value:016X}")
            };
            assert!(
                matches!(&*result.try_read().unwrap(), Object::String(actual) if actual == &expected),
                "{name}: {result:?}"
            );
        }
    }
}

#[test]
fn reviewed_native_integer_results_use_dsdt_width_at_both_entry_points() {
    use aml_interpreter::aml::object::Object;
    for (revision, ones, shifted) in [(1, 0xffff_ffff, 0), (2, u64::MAX, 0xffff_ffff)] {
        let interpreter = review_interpreter(revision);
        let answer = interpreter.evaluate(
            "\\_OSI".parse().unwrap(),
            vec![Object::String("Windows 2015".into()).wrap()],
        );
        assert!(
            matches!(answer.as_ref().map(|value| value.as_integer()), Ok(Ok(value)) if value == ones),
            "revision {revision}: {answer:?}"
        );
        assert_eq!(
            interpreter
                .evaluate("\\NOSI".parse().unwrap(), vec![])
                .unwrap()
                .as_integer()
                .unwrap(),
            shifted
        );
        assert_eq!(
            interpreter
                .evaluate(
                    "\\_OSI".parse().unwrap(),
                    vec![Object::String("not supported".into()).wrap()]
                )
                .unwrap()
                .as_integer()
                .unwrap(),
            0
        );
        assert!(interpreter
            .evaluate("\\_OSI".parse().unwrap(), vec![])
            .is_err());
        interpreter
            .namespace
            .lock()
            .insert(
                "\\NSTR".parse().unwrap(),
                Object::native_method(0, |_| Ok(Object::String("kept".into()).wrap())).wrap(),
            )
            .unwrap();
        let text = interpreter
            .evaluate("\\NSTR".parse().unwrap(), vec![])
            .unwrap();
        assert!(matches!(&*text.try_read().unwrap(), Object::String(value) if value == "kept"));
    }
}

#[test]
fn reviewed_named_package_data_and_copies_have_independent_storage() {
    use aml_interpreter::aml::object::Object;
    let interpreter = review_interpreter(2);
    let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
    let source = ask("\\PISO");
    assert!(
        matches!(source.as_ref().map(|value| value.as_integer()), Ok(Ok(7))),
        "{source:?}"
    );
    let modified = ask("\\PKGN").unwrap();
    let object_guard = modified.try_read().unwrap();
    let Object::Package(ref elements) = *object_guard else {
        panic!("not a package")
    };
    assert_eq!(
        interpreter
            .resolve_name_path(elements[0].clone())
            .unwrap()
            .as_integer()
            .unwrap(),
        9
    );
    let copied = ask("\\PCPY").unwrap();
    let object_guard = copied.try_read().unwrap();
    let Object::Package(ref copied) = *object_guard else {
        panic!("not a copy")
    };
    assert_eq!(copied[0].as_integer().unwrap(), 9);
    assert_eq!(
        interpreter
            .resolve_name_path(copied[1].clone())
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        &[9, 2]
    );
    let nested_copy = interpreter.resolve_name_path(copied[2].clone()).unwrap();
    let object_guard = nested_copy.try_read().unwrap();
    let Object::Package(ref nested_copy) = *object_guard else {
        panic!("not nested")
    };
    let leaf_copy = interpreter
        .resolve_name_path(nested_copy[1].clone())
        .unwrap();
    let object_guard = leaf_copy.try_read().unwrap();
    let Object::Package(ref leaf_copy) = *object_guard else {
        panic!("not a leaf")
    };
    assert_eq!(leaf_copy[0].as_integer().unwrap(), 9);
    assert_eq!(ask("\\NUM0").unwrap().as_integer().unwrap(), 7);
    assert_eq!(
        ask("\\NB00")
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        &[1, 2]
    );
    let original = ask("\\ISOP").unwrap();
    let object_guard = original.try_read().unwrap();
    let Object::Package(ref original) = *object_guard else {
        panic!("not original")
    };
    assert_eq!(
        interpreter
            .resolve_name_path(original[0].clone())
            .unwrap()
            .as_integer()
            .unwrap(),
        7
    );
    assert_eq!(
        interpreter
            .resolve_name_path(original[1].clone())
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        &[1, 2]
    );
    let nested_original = interpreter.resolve_name_path(original[2].clone()).unwrap();
    let object_guard = nested_original.try_read().unwrap();
    let Object::Package(ref nested_original) = *object_guard else {
        panic!("not original nested")
    };
    let leaf_original = interpreter
        .resolve_name_path(nested_original[1].clone())
        .unwrap();
    let object_guard = leaf_original.try_read().unwrap();
    let Object::Package(ref leaf_original) = *object_guard else {
        panic!("not original leaf")
    };
    assert_eq!(leaf_original[0].as_integer().unwrap(), 2);
    // Deliberate AML RefOf elements keep reference semantics across CopyObject.
    assert_eq!(ask("\\PREF").unwrap().as_integer().unwrap(), 9);
}

#[test]
fn reviewed_named_package_data_copies_share_the_existing_budget() {
    use aml_interpreter::aml::{object::Object, AmlError, Interpreter, Limit};
    let interpreter = Interpreter::new(Free, 2);
    let large = package(&[0x11], &[b"\x0c\x00\x00\x01\x00"]); // 65536 zero bytes
    interpreter
        .load_table(&[&b"\x08BIGD"[..], &large].concat())
        .unwrap();
    for count in [16, 17] {
        let names = b"BIGD".repeat(count);
        let code = package(&[0x12], &[&[count as u8], &names]);
        let method = package(&[0x14], &[b"BUDG\0", &[0xa4], &code]);
        interpreter.load_table(&method).unwrap();
        let answer = interpreter.evaluate("\\BUDG".parse().unwrap(), vec![]);
        if count == 16 {
            let answer = answer.unwrap();
            assert!(
                matches!(&*answer.try_read().unwrap(), Object::Package(elements) if elements.len() == 16)
            );
        } else {
            assert!(
                matches!(answer, Err(AmlError::TooMuch(Limit::Size))),
                "{answer:?}"
            );
        }
    }
    let names = b"BIGD".repeat(17);
    let code = package(&[0x13], &[&[0x68], &names]); // VarPackage count from Arg0
    let method = package(&[0x14], &[b"VBUD\x01", &[0xa4], &code]);
    interpreter.load_table(&method).unwrap();
    assert!(matches!(
        interpreter.evaluate("\\VBUD".parse().unwrap(), vec![Object::Integer(17).wrap()]),
        Err(AmlError::TooMuch(Limit::Size))
    ));
}

struct WaitHost {
    sleeps: RefCell<Vec<u64>>,
    sleep_limit: u64,
    signal: RefCell<Option<(std::sync::Arc<std::sync::atomic::AtomicU64>, u64)>>,
}

impl aml_interpreter::Handler for WaitHost {
    fn step(&self) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
    fn read(
        &self,
        space: aml_interpreter::RegionSpace,
        address: u64,
        width: u8,
    ) -> Result<u64, aml_interpreter::AmlError> {
        aml_interpreter::Handler::read(&Free, space, address, width)
    }
    fn write(
        &self,
        space: aml_interpreter::RegionSpace,
        address: u64,
        width: u8,
        value: u64,
    ) -> Result<(), aml_interpreter::AmlError> {
        aml_interpreter::Handler::write(&Free, space, address, width, value)
    }
    fn nanos_since_boot(&self) -> u64 {
        0
    }
    fn stall(&self, _: u64) -> Result<(), aml_interpreter::AmlError> {
        unreachable!("Wait must use sleep")
    }
    fn sleep(&self, milliseconds: u64) -> Result<(), aml_interpreter::AmlError> {
        self.sleeps.borrow_mut().push(milliseconds);
        if milliseconds > self.sleep_limit {
            Err(aml_interpreter::AmlError::TooMuch(
                aml_interpreter::aml::Limit::Sleep,
            ))
        } else {
            if let Some((counter, count)) = self.signal.borrow_mut().take() {
                counter.fetch_add(count, std::sync::atomic::Ordering::Release);
            }
            Ok(())
        }
    }
    fn lock_firmware(&self, _: bool) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
}

#[test]
fn reviewed_wait_evaluates_local_and_argument_timeouts_without_changing_bounds() {
    use aml_interpreter::aml::{object::Object, AmlError, Interpreter, Limit};
    let table = include_bytes!("tables/review2572.aml");
    for (revision, timed_out) in [(1, 0xffff_ffff), (2, u64::MAX)] {
        let interpreter = Interpreter::new(
            WaitHost {
                sleeps: RefCell::new(Vec::new()),
                sleep_limit: 10,
                signal: RefCell::new(None),
            },
            revision,
        );
        interpreter.load_table(&table[36..]).unwrap();
        let wait = |name: &str, value| {
            interpreter.evaluate(name.parse().unwrap(), vec![Object::Integer(value).wrap()])
        };
        let local = wait("\\WLOC", 5);
        assert!(
            matches!(local.as_ref().map(|value| value.as_integer()), Ok(Ok(value)) if value == timed_out),
            "{local:?}"
        );
        assert_eq!(*interpreter.handler.sleeps.borrow(), [5]);
        assert_eq!(wait("\\WSIG", 2).unwrap().as_integer().unwrap(), 0);
        assert_eq!(wait("\\WWAI", 3).unwrap().as_integer().unwrap(), timed_out);
        assert_eq!(*interpreter.handler.sleeps.borrow(), [5, 3]);
        for _ in 0..2 {
            interpreter
                .evaluate("\\WSIN".parse().unwrap(), vec![])
                .unwrap();
        }
        for _ in 0..2 {
            assert_eq!(wait("\\WWAI", 0).unwrap().as_integer().unwrap(), 0);
        }
        assert_eq!(wait("\\WWAI", 0).unwrap().as_integer().unwrap(), timed_out);
        interpreter
            .evaluate("\\WSIN".parse().unwrap(), vec![])
            .unwrap();
        assert!(interpreter
            .evaluate(
                "\\WWAI".parse().unwrap(),
                vec![Object::String("bad".into()).wrap()]
            )
            .is_err());
        assert_eq!(
            wait("\\WWAI", 0).unwrap().as_integer().unwrap(),
            0,
            "invalid timeout must not consume a signal"
        );
        assert!(wait("\\WINV", 0).is_err());
        assert_eq!(*interpreter.handler.sleeps.borrow(), [5, 3, 0]);
        assert!(matches!(
            wait("\\WLOC", u64::MAX),
            Err(AmlError::TooMuch(Limit::Sleep))
        ));
        assert_eq!(
            *interpreter.handler.sleeps.borrow(),
            [5, 3, 0],
            "unsupported infinite waits must not be clamped to a finite sleep"
        );
    }
}

#[test]
fn reviewed_implicit_buffer_strings_format_all_bytes_and_preserve_limits() {
    use aml_interpreter::aml::{object::Object, AmlError, IntegerSize, Limit, MAX_OBJECT};
    for revision in [1, 2] {
        let interpreter = review_interpreter(revision);
        for (bytes, expected) in [
            (vec![], ""),
            (vec![0, 1, 0x7f, 0x80, 0xff], "00 01 7F 80 FF"),
            (vec![b'a', 0, b'b'], "61 00 62"),
            (
                vec![1, 2, 3, 4, 5, 6, 7, 8, 9],
                "01 02 03 04 05 06 07 08 09",
            ),
        ] {
            let answer = interpreter
                .evaluate(
                    "\\B2ST".parse().unwrap(),
                    vec![Object::Buffer(bytes).wrap()],
                )
                .unwrap();
            assert!(
                matches!(&*answer.try_read().unwrap(), Object::String(value) if value == expected),
                "{answer:?}"
            );
        }
        let count = (MAX_OBJECT + 1) / 3;
        let accepted = interpreter
            .evaluate(
                "\\B2ST".parse().unwrap(),
                vec![Object::Buffer(vec![0xff; count]).wrap()],
            )
            .unwrap();
        let object_guard = accepted.try_read().unwrap();
        let Object::String(ref accepted) = *object_guard else {
            panic!("not a string")
        };
        assert_eq!(accepted.len(), count * 3 - 1);
        assert_eq!(accepted, &vec!["FF"; count].join(" "));
        // The size-limit probe below needs to release this earlier view of its destination.
        // While the view is alive, checked mutation is refused before implicit conversion.
        let conflict = interpreter.evaluate(
            "\\B2ST".parse().unwrap(),
            vec![Object::Buffer(vec![0xff; count + 1]).wrap()],
        );
        assert!(
            matches!(conflict, Err(AmlError::BorrowConflict)),
            "{conflict:?}"
        );
        let accepted = accepted.clone();
        drop(object_guard);
        assert!(matches!(
            interpreter.evaluate(
                "\\B2ST".parse().unwrap(),
                vec![Object::Buffer(vec![0xff; count + 1]).wrap()]
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        let stored = interpreter
            .evaluate("\\BHEX".parse().unwrap(), vec![])
            .unwrap();
        assert!(
            matches!(&*stored.try_read().unwrap(), Object::String(value) if value == &accepted)
        );
    }
    // String-to-String keeps its separate existing text behavior.
    let mut text = Object::String("old".into());
    text.replace_with_implicit_casting(
        Object::String("same\0tail".into()),
        IntegerSize::EightBytes,
    )
    .unwrap();
    assert!(matches!(text, Object::String(ref value) if value == "same"));
    let interpreter = review_interpreter(2);
    assert!(
        matches!(&*interpreter.evaluate("\\XSTR".parse().unwrap(), vec![]).unwrap().try_read().unwrap(), Object::String(value) if value == "ok")
    );
    assert!(
        interpreter
            .evaluate("\\XERR".parse().unwrap(), vec![])
            .is_err(),
        "explicit ToString still validates text"
    );
}

#[test]
fn reviewed_to_buffer_checks_the_final_terminated_string_size() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    let interpreter = review_interpreter(2);
    let accepted = interpreter
        .evaluate(
            "\\TBUF".parse().unwrap(),
            vec![Object::String("x".repeat(MAX_OBJECT - 1)).wrap()],
        )
        .unwrap();
    let accepted_guard = accepted.try_read().unwrap();
    let bytes = accepted_guard.as_buffer().unwrap();
    assert_eq!(bytes.len(), MAX_OBJECT);
    assert!(bytes[..MAX_OBJECT - 1].iter().all(|byte| *byte == b'x'));
    assert_eq!(bytes[MAX_OBJECT - 1], 0);
    let over = interpreter.evaluate(
        "\\TBUF".parse().unwrap(),
        vec![Object::String("x".repeat(MAX_OBJECT)).wrap()],
    );
    assert!(
        matches!(over, Err(AmlError::TooMuch(Limit::Size))),
        "{over:?}"
    );
    assert_eq!(
        interpreter
            .evaluate("\\CNBF".parse().unwrap(), vec![])
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        bytes
    );
}

#[test]
fn reviewed_expanded_buffer_strings_use_exact_final_length() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    let interpreter = review_interpreter(2);
    let mut decimal = vec![255; 16_385];
    decimal[0] = 0;
    decimal[1] = 10;
    let answer = interpreter.evaluate(
        "\\DSTR".parse().unwrap(),
        vec![Object::Buffer(decimal.clone()).wrap()],
    );
    assert!(
        answer.is_ok(),
        "exact MAX_OBJECT output must fit: {answer:?}"
    );
    let answer = answer.unwrap();
    let object_guard = answer.try_read().unwrap();
    let Object::String(ref accepted) = *object_guard else {
        panic!("not a string")
    };
    assert_eq!(accepted.len(), MAX_OBJECT);
    assert_eq!(
        accepted,
        &decimal
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    decimal[1] = 255;
    assert!(matches!(
        interpreter.evaluate(
            "\\DSTR".parse().unwrap(),
            vec![Object::Buffer(decimal).wrap()]
        ),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    let saved = interpreter
        .evaluate("\\CNDC".parse().unwrap(), vec![])
        .unwrap();
    assert!(matches!(&*saved.try_read().unwrap(), Object::String(value) if value == accepted));
    let count = (MAX_OBJECT + 1) / 5;
    let answer = interpreter
        .evaluate(
            "\\HSTR".parse().unwrap(),
            vec![Object::Buffer(vec![255; count]).wrap()],
        )
        .unwrap();
    let object_guard = answer.try_read().unwrap();
    let Object::String(ref accepted) = *object_guard else {
        panic!("not a string")
    };
    assert_eq!(accepted, &vec!["0xFF"; count].join(","));
    assert!(matches!(
        interpreter.evaluate(
            "\\HSTR".parse().unwrap(),
            vec![Object::Buffer(vec![255; count + 1]).wrap()]
        ),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    let saved = interpreter
        .evaluate("\\CNHX".parse().unwrap(), vec![])
        .unwrap();
    assert!(matches!(&*saved.try_read().unwrap(), Object::String(value) if value == accepted));
}

#[test]
fn reviewed_implicit_numeric_operands_share_hex_rules_but_explicit_stays_decimal() {
    use aml_interpreter::aml::object::Object;
    for (revision, long, ones) in [
        (1, 0x1234_5678, 0xffff_ffff),
        (2, 0x1234_5678_9abc_def0, u64::MAX),
    ] {
        let interpreter = review_interpreter(revision);
        let binary = |name: &str, a: Object, b: Object| {
            interpreter.evaluate(name.parse().unwrap(), vec![a.wrap(), b.wrap()])
        };
        let answer = binary("\\AMIX", Object::String("10".into()), Object::Integer(1));
        assert!(
            matches!(answer.as_ref().map(|value| value.as_integer()), Ok(Ok(17))),
            "{answer:?}"
        );
        for (text, expected) in [
            ("aFtail", 0xaf),
            ("0x10", 0),
            ("123456789ABCDEF01", long),
            ("é", 0),
            ("FZ", 15),
        ] {
            for (a, b) in [
                (Object::String(text.into()), Object::Integer(0)),
                (Object::Integer(0), Object::String(text.into())),
            ] {
                assert_eq!(
                    binary("\\AMIX", a, b).unwrap().as_integer().unwrap(),
                    expected,
                    "revision {revision}: {text}"
                );
            }
        }
        assert_eq!(
            binary("\\ADIV", Object::String("10".into()), Object::Integer(2))
                .unwrap()
                .as_integer()
                .unwrap(),
            8
        );
        assert_eq!(
            interpreter
                .evaluate(
                    "\\ANOT".parse().unwrap(),
                    vec![Object::String("A".into()).wrap()]
                )
                .unwrap()
                .as_integer()
                .unwrap(),
            ones ^ 10
        );
        assert_eq!(
            interpreter
                .evaluate("\\AINC".parse().unwrap(), vec![])
                .unwrap()
                .as_integer()
                .unwrap(),
            17
        );
        assert_eq!(
            interpreter
                .evaluate("\\ADEC".parse().unwrap(), vec![])
                .unwrap()
                .as_integer()
                .unwrap(),
            16
        );
        for (name, left, right, expected) in [
            ("\\LGAN", "A", 1, ones),
            ("\\LGAN", "0", 1, 0),
            ("\\LGOR", "A", 0, ones),
        ] {
            assert_eq!(
                binary(name, Object::String(left.into()), Object::Integer(right))
                    .unwrap()
                    .as_integer()
                    .unwrap(),
                expected
            );
            assert_eq!(
                binary(name, Object::Integer(right), Object::String(left.into()))
                    .unwrap()
                    .as_integer()
                    .unwrap(),
                expected
            );
        }
        assert_eq!(
            interpreter
                .evaluate(
                    "\\LGNT".parse().unwrap(),
                    vec![Object::String("A".into()).wrap()]
                )
                .unwrap()
                .as_integer()
                .unwrap(),
            0
        );
        assert_eq!(
            interpreter
                .evaluate(
                    "\\LGNT".parse().unwrap(),
                    vec![Object::String("0".into()).wrap()]
                )
                .unwrap()
                .as_integer()
                .unwrap(),
            ones
        );
        for name in ["\\AMIX", "\\LGAN", "\\LGOR"] {
            for (a, b) in [
                (Object::String(String::new()), Object::Integer(0)),
                (Object::Integer(0), Object::String(String::new())),
            ] {
                assert!(binary(name, a, b).is_err());
            }
        }
        let reference = Object::Reference {
            kind: aml_interpreter::aml::object::ReferenceKind::RefOf,
            inner: Object::Integer(16).wrap(),
        };
        assert_eq!(
            binary("\\AMIX", reference, Object::Integer(1))
                .unwrap()
                .as_integer()
                .unwrap(),
            17,
            "ArgX reads its ObjectReference; Local/Named reference controls remain separate"
        );
        for (text, expected) in [("10", 10), ("0x10", 16)] {
            assert_eq!(
                interpreter
                    .evaluate(
                        "\\XNUM".parse().unwrap(),
                        vec![Object::String(text.into()).wrap()]
                    )
                    .unwrap()
                    .as_integer()
                    .unwrap(),
                expected
            );
        }
        assert_eq!(
            interpreter
                .evaluate(
                    "\\MBIN".parse().unwrap(),
                    vec![Object::String("10".into()).wrap()]
                )
                .unwrap()
                .as_integer()
                .unwrap(),
            0x16
        );
        let joined = binary("\\MCAT", Object::Integer(1), Object::String("10".into())).unwrap();
        let mut expected = vec![0; if revision == 1 { 8 } else { 16 }];
        expected[0] = 1;
        expected[if revision == 1 { 4 } else { 8 }] = 16;
        assert_eq!(joined.try_read().unwrap().as_buffer().unwrap(), &expected);
    }
}

#[test]
fn reviewed_resource_concatenation_evaluates_argument_and_local_buffers() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    let interpreter = review_interpreter(2);
    let first = vec![0x22, 0x20, 0, 0x79, 0];
    let second = vec![0x22, 0x40, 0, 0x79, 0];
    let answer = interpreter.evaluate(
        "\\RARG".parse().unwrap(),
        vec![
            Object::Buffer(first.clone()).wrap(),
            Object::Buffer(second.clone()).wrap(),
        ],
    );
    assert!(answer.is_ok(), "{answer:?}");
    let expected = [0x22, 0x20, 0, 0x22, 0x40, 0, 0x79, 0];
    assert_eq!(
        answer.unwrap().try_read().unwrap().as_buffer().unwrap(),
        &expected
    );
    assert_eq!(
        interpreter
            .evaluate("\\RLOC".parse().unwrap(), vec![])
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        &expected
    );
    // Small vendor descriptors provide framing-valid padding with the original exact size bound.
    let mut full = [0x71, 0].repeat((MAX_OBJECT - 2) / 2);
    full.extend_from_slice(&[0x79, 0]);
    let call = |a: Object, b: Object| {
        interpreter.evaluate("\\RARG".parse().unwrap(), vec![a.wrap(), b.wrap()])
    };
    let answer = call(Object::Buffer(full.clone()), Object::Buffer(vec![0x79, 0])).unwrap();
    assert_eq!(answer.try_read().unwrap().as_buffer().unwrap(), &full);
    let retained = interpreter
        .evaluate("\\RCAT".parse().unwrap(), vec![])
        .unwrap();
    assert_eq!(
        retained.try_read().unwrap().as_buffer().unwrap(),
        &full[..8],
        "existing nonempty buffer keeps its length on ordinary Store"
    );
    assert!(matches!(
        call(
            Object::Buffer(full.clone()),
            Object::Buffer(vec![0x71, 1, 0x79, 0])
        ),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    for (a, b) in [
        (Object::String("bad".into()), Object::Buffer(second)),
        (Object::Buffer(first), Object::String("bad".into())),
    ] {
        assert!(call(a, b).is_err());
    }
    let retained_after = interpreter
        .evaluate("\\RCAT".parse().unwrap(), vec![])
        .unwrap();
    assert_eq!(
        retained_after.try_read().unwrap().as_buffer().unwrap(),
        retained.try_read().unwrap().as_buffer().unwrap()
    );
}

#[test]
fn reviewed_buffer_comparison_orders_bytes_before_length() {
    use aml_interpreter::aml::object::Object;
    for (revision, truth) in [(1, 0xffff_ffff), (2, u64::MAX)] {
        let interpreter = review_interpreter(revision);
        for (left, right) in [
            (vec![0xff], vec![0, 0]),
            (vec![], vec![0]),
            (vec![1], vec![1, 0]),
            (vec![1, 0], vec![1]),
            (vec![0, 255], vec![1]),
            (vec![0, 255], vec![0, 254, 0]),
            (vec![0x80], vec![0x7f]),
            (vec![1, 2], vec![1, 2]),
        ] {
            for (method, relation) in [
                ("\\GCMP", left > right),
                ("\\LCMP", left < right),
                ("\\ECMP", left == right),
            ] {
                let answer = interpreter.evaluate(
                    method.parse().unwrap(),
                    vec![
                        Object::Buffer(left.clone()).wrap(),
                        Object::Buffer(right.clone()).wrap(),
                    ],
                );
                assert!(
                    matches!(answer.as_ref().map(|value| value.as_integer()), Ok(Ok(value)) if value == if relation { truth } else { 0 }),
                    "revision {revision}, {method}: {left:?} vs {right:?}: {answer:?}"
                );
            }
        }
    }
}

#[test]
fn reviewed_string_left_relations_implicitly_convert_only_the_right_data() {
    use aml_interpreter::aml::{
        object::{Object, ReferenceKind},
        AmlError, Limit, MAX_OBJECT,
    };
    for (revision, truth, one, number) in [
        (1, 0xffff_ffff, "00000001", "55667788"),
        (2, u64::MAX, "0000000000000001", "1122334455667788"),
    ] {
        let interpreter = review_interpreter(revision);
        let compare = |method: &str, a: Object, b: Object| {
            interpreter.evaluate(method.parse().unwrap(), vec![a.wrap(), b.wrap()])
        };
        let equal = compare("\\ECMP", Object::String(one.into()), Object::Integer(1));
        assert!(
            matches!(equal.as_ref().map(|value| value.as_integer()), Ok(Ok(value)) if value == truth),
            "revision {revision}: {equal:?}"
        );
        for (text, right, converted) in [
            (number, Object::Integer(0x1122_3344_5566_7788), number),
            ("00 80 FF", Object::Buffer(vec![0, 0x80, 0xff]), "00 80 FF"),
            ("", Object::Buffer(vec![]), ""),
            (
                "same\0tail",
                Object::String("same\0tail".into()),
                "same\0tail",
            ),
            ("", Object::String(String::new()), ""),
        ] {
            for (method, relation) in [
                ("\\ECMP", text == converted),
                ("\\GCMP", text > converted),
                ("\\LCMP", text < converted),
            ] {
                assert_eq!(
                    compare(method, Object::String(text.into()), right.clone())
                        .unwrap()
                        .as_integer()
                        .unwrap(),
                    if relation { truth } else { 0 }
                );
            }
        }
        assert_eq!(
            compare(
                "\\GCMP",
                Object::String(format!("{one}F")),
                Object::Integer(1)
            )
            .unwrap()
            .as_integer()
            .unwrap(),
            truth
        );
        assert_eq!(
            compare(
                "\\LCMP",
                Object::String("00 80 FE".into()),
                Object::Buffer(vec![0, 0x80, 0xff])
            )
            .unwrap()
            .as_integer()
            .unwrap(),
            truth
        );
        let count = (MAX_OBJECT + 1) / 3;
        let expected = vec!["FF"; count].join(" ");
        assert_eq!(
            compare(
                "\\ECMP",
                Object::String(expected.clone()),
                Object::Buffer(vec![255; count])
            )
            .unwrap()
            .as_integer()
            .unwrap(),
            truth
        );
        assert!(matches!(
            compare(
                "\\ECMP",
                Object::String(expected),
                Object::Buffer(vec![255; count + 1])
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        let reference = Object::Reference {
            kind: ReferenceKind::RefOf,
            inner: Object::Integer(1).wrap(),
        };
        assert_eq!(
            compare("\\ECMP", Object::String(one.into()), reference)
                .unwrap()
                .as_integer()
                .unwrap(),
            truth,
            "ArgX reads its ObjectReference before relational conversion"
        );
        // Integer-left behavior stays implicit hex, independently of String-left formatting.
        assert_eq!(
            compare("\\ECMP", Object::Integer(16), Object::String("10".into()))
                .unwrap()
                .as_integer()
                .unwrap(),
            truth
        );
    }
}

#[test]
fn reviewed_buffer_left_relations_include_nonempty_string_terminators() {
    use aml_interpreter::aml::{
        object::{Object, ReferenceKind},
        AmlError, Limit, MAX_OBJECT,
    };
    for (revision, truth) in [(1, 0xffff_ffff), (2, u64::MAX)] {
        let interpreter = review_interpreter(revision);
        let compare = |method: &str, a: Object, b: Object| {
            interpreter.evaluate(method.parse().unwrap(), vec![a.wrap(), b.wrap()])
        };
        let equal = compare(
            "\\ECMP",
            Object::Buffer(vec![b'a', b'b', 0]),
            Object::String("ab".into()),
        );
        assert!(
            matches!(equal.as_ref().map(|value| value.as_integer()), Ok(Ok(value)) if value == truth),
            "revision {revision}: {equal:?}"
        );
        for text in ["", "a\0b", "é", "ab"] {
            let mut converted = text.as_bytes().to_vec();
            if !text.is_empty() {
                converted.push(0);
            }
            assert_eq!(
                compare(
                    "\\ECMP",
                    Object::Buffer(converted.clone()),
                    Object::String(text.into())
                )
                .unwrap()
                .as_integer()
                .unwrap(),
                truth
            );
            let mut larger = converted.clone();
            larger.push(0);
            assert_eq!(
                compare(
                    "\\GCMP",
                    Object::Buffer(larger),
                    Object::String(text.into())
                )
                .unwrap()
                .as_integer()
                .unwrap(),
                truth
            );
            if !converted.is_empty() {
                converted.pop();
                assert_eq!(
                    compare(
                        "\\LCMP",
                        Object::Buffer(converted),
                        Object::String(text.into())
                    )
                    .unwrap()
                    .as_integer()
                    .unwrap(),
                    truth
                );
            }
        }
        let mut full = vec![b'x'; MAX_OBJECT - 1];
        full.push(0);
        assert_eq!(
            compare(
                "\\ECMP",
                Object::Buffer(full),
                Object::String("x".repeat(MAX_OBJECT - 1))
            )
            .unwrap()
            .as_integer()
            .unwrap(),
            truth
        );
        assert!(matches!(
            compare(
                "\\ECMP",
                Object::Buffer(vec![]),
                Object::String("x".repeat(MAX_OBJECT))
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        let reference = Object::Reference {
            kind: ReferenceKind::RefOf,
            inner: Object::String("ab".into()).wrap(),
        };
        assert_eq!(
            compare("\\ECMP", Object::Buffer(vec![b'a', b'b', 0]), reference)
                .unwrap()
                .as_integer()
                .unwrap(),
            truth,
            "ArgX reads its ObjectReference before relational conversion"
        );
    }
}

#[test]
fn reviewed_argument_reference_value_reads_cover_scalar_buffer_package_and_slots() {
    use aml_interpreter::aml::object::{Object, ReferenceKind};
    for (revision, wrapped) in [(1, 0), (2, 0x1_0000_0000)] {
        let interpreter = review_interpreter(revision);
        let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
        let scalar = ask("\\RSC0");
        assert!(
            matches!(scalar.as_ref().map(|value| value.as_integer()), Ok(Ok(6))),
            "{scalar:?}"
        );
        assert_eq!(ask("\\FLAG").unwrap().as_integer().unwrap(), 5);
        let reference = |name: &str| {
            Object::Reference {
                kind: ReferenceKind::RefOf,
                inner: interpreter
                    .namespace
                    .lock()
                    .get(name.parse().unwrap())
                    .unwrap(),
            }
            .wrap()
        };
        let call = |method: &str, value| interpreter.evaluate(method.parse().unwrap(), vec![value]);
        for (number, expected) in [(0xffff_ffff, wrapped), (u64::MAX, 0)] {
            let arg = Object::Reference {
                kind: ReferenceKind::RefOf,
                inner: Object::Integer(number).wrap(),
            }
            .wrap();
            assert_eq!(call("\\RSUM", arg).unwrap().as_integer().unwrap(), expected);
        }
        assert_eq!(
            call("\\RVAL", reference("\\FLAG"))
                .unwrap()
                .as_integer()
                .unwrap(),
            5
        );
        assert_eq!(
            call("\\RDRA", reference("\\FLAG"))
                .unwrap()
                .as_integer()
                .unwrap(),
            5
        );
        assert_eq!(ask("\\RBC0").unwrap().as_integer().unwrap(), 3);
        assert_eq!(ask("\\RPC0").unwrap().as_integer().unwrap(), 3);
        for name in ["\\ABUF", "\\APKG"] {
            assert_eq!(
                call("\\RMUT", reference(name))
                    .unwrap()
                    .as_integer()
                    .unwrap(),
                9
            );
        }
        assert_eq!(
            ask("\\ABUF")
                .unwrap()
                .try_read()
                .unwrap()
                .as_buffer()
                .unwrap(),
            &[3, 9]
        );
        let package = ask("\\APKG").unwrap();
        assert!(
            matches!(&*package.try_read().unwrap(), Object::Package(values) if values[1].as_integer().unwrap() == 9)
        );
        assert_eq!(
            call("\\RCPY", reference("\\FLAG"))
                .unwrap()
                .as_integer()
                .unwrap(),
            5
        );
        assert_eq!(
            ask("\\FLAG").unwrap().as_integer().unwrap(),
            5,
            "copy source is an argument value"
        );
        assert_eq!(
            call("\\RFWD", reference("\\FLAG"))
                .unwrap()
                .as_integer()
                .unwrap(),
            1
        );
        assert_eq!(
            ask("\\FLAG").unwrap().as_integer().unwrap(),
            5,
            "forwarded ArgX is a read value"
        );
        assert_eq!(
            call("\\RSTO", reference("\\FLAG"))
                .unwrap()
                .as_integer()
                .unwrap(),
            7
        );
        assert_eq!(ask("\\FLAG").unwrap().as_integer().unwrap(), 7);
        assert_eq!(
            call("\\RCOP", reference("\\FLAG"))
                .unwrap()
                .as_integer()
                .unwrap(),
            8
        );
        assert_eq!(ask("\\FLAG").unwrap().as_integer().unwrap(), 8);
        assert_eq!(
            call("\\RSLO", Object::Integer(5).wrap())
                .unwrap()
                .as_integer()
                .unwrap(),
            8
        );
        assert_eq!(
            ask("\\FLAG").unwrap().as_integer().unwrap(),
            8,
            "ordinary argument target stays local"
        );
        let slot = call("\\RARS", Object::Integer(17).wrap()).unwrap();
        let slot_guard = slot.try_read().unwrap();
        let Object::Reference {
            kind: ReferenceKind::RefOf,
            inner,
        } = &*slot_guard
        else {
            panic!("lost RefOf(ArgX)")
        };
        assert!(
            matches!(
                &*inner.try_read().unwrap(),
                Object::Reference {
                    kind: ReferenceKind::Arg,
                    ..
                }
            ),
            "reference must retain slot identity"
        );
        assert_eq!(
            inner
                .clone()
                .unwrap_transparent_reference()
                .unwrap()
                .as_integer()
                .unwrap(),
            17,
            "the returned slot remains alive after method exit"
        );
    }
}

#[test]
fn reviewed_argument_read_dereferences_once_without_granting_local_named_or_field_reads() {
    use aml_interpreter::aml::{
        object::{Object, ObjectType, ReferenceKind},
        AmlError,
    };
    let interpreter = review_interpreter(2);
    let ask = |name: &str| interpreter.evaluate(name.parse().unwrap(), vec![]);
    for name in ["\\LVRF", "\\NVRF", "\\ROER"] {
        assert!(
            ask(name).is_err(),
            "{name} must not implicitly dereference an ordinary true reference"
        );
    }
    for name in ["\\RONC", "\\RDON"] {
        let result = ask(name).unwrap();
        assert!(
            matches!(
                &*result.try_read().unwrap(),
                Object::Reference {
                    kind: ReferenceKind::RefOf,
                    inner
                } if matches!(&*inner.try_read().unwrap(), Object::Reference { kind: ReferenceKind::Named, .. })
            ),
            "{name} must retain the target's reference contents, not a reference to its Local slot: {result:?}"
        );
    }
    let field = interpreter
        .namespace
        .lock()
        .get("\\REG0".parse().unwrap())
        .unwrap();
    let reference = Object::Reference {
        kind: ReferenceKind::RefOf,
        inner: field,
    }
    .wrap();
    let result = interpreter.evaluate("\\RSUM".parse().unwrap(), vec![reference.clone()]);
    assert!(
        matches!(
            result,
            Err(AmlError::InvalidOperationOnObject {
                typ: ObjectType::FieldUnit,
                ..
            })
        ),
        "implicit Arg read must not add field-handler I/O: {result:?}"
    );
    assert!(
        matches!(
            interpreter.evaluate("\\RDRA".parse().unwrap(), vec![reference]),
            Err(AmlError::Refused(_))
        ),
        "explicit DerefOf still delegates to the existing guarded field read"
    );
    let invalid = Object::Reference {
        kind: ReferenceKind::Unresolved,
        inner: Object::String("missing".into()).wrap(),
    }
    .wrap();
    assert!(interpreter
        .evaluate("\\RSUM".parse().unwrap(), vec![invalid])
        .is_err());
}

#[test]
fn reviewed_string_concatenation_uses_implicit_data_formats_and_combined_bound() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    for (revision, one) in [(1, "00000001"), (2, "0000000000000001")] {
        let interpreter = review_interpreter(revision);
        let concat = |method: &str, a: Object, b: Object| {
            interpreter.evaluate(method.parse().unwrap(), vec![a.wrap(), b.wrap()])
        };
        let answer = concat("\\MCAT", Object::String("x".into()), Object::Integer(1)).unwrap();
        assert!(
            matches!(&*answer.try_read().unwrap(), Object::String(value) if value == &format!("x{one}")),
            "{answer:?}"
        );
        for (right, expected) in [
            (Object::Buffer(vec![0x31, 0, 0xff]), "x31 00 FF"),
            (Object::Buffer(vec![]), "x"),
            (Object::String("ab\0tail".into()), "xab\0tail"),
            (Object::Package(vec![]), "x[Package]"),
            (Object::Device, "x[Device]"),
        ] {
            let answer = concat("\\MCAT", Object::String("x".into()), right).unwrap();
            assert!(
                matches!(&*answer.try_read().unwrap(), Object::String(value) if value == expected),
                "{answer:?}"
            );
        }
        let first = "a".repeat(MAX_OBJECT - one.len());
        let answer = concat("\\CMST", Object::String(first.clone()), Object::Integer(1)).unwrap();
        let expected = format!("{first}{one}");
        assert!(
            matches!(&*answer.try_read().unwrap(), Object::String(value) if value == &expected)
        );
        drop(answer);
        assert!(matches!(
            concat(
                "\\CMST",
                Object::String(format!("{first}a")),
                Object::Integer(1)
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        let saved = interpreter
            .evaluate("\\CTGT".parse().unwrap(), vec![])
            .unwrap()
            .try_read()
            .unwrap()
            .as_string()
            .unwrap()
            .into_owned();
        assert_eq!(saved, expected);
        let count = (MAX_OBJECT + 1) / 3;
        let answer = concat(
            "\\CMST",
            Object::String("ab".into()),
            Object::Buffer(vec![255; count]),
        )
        .unwrap();
        let expected = format!("ab{}", vec!["FF"; count].join(" "));
        assert!(
            matches!(&*answer.try_read().unwrap(), Object::String(value) if value == &expected)
        );
        drop(answer);
        assert!(matches!(
            concat(
                "\\CMST",
                Object::String("abc".into()),
                Object::Buffer(vec![255; count])
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        assert!(matches!(
            concat(
                "\\CMST",
                Object::String(String::new()),
                Object::Buffer(vec![255; count + 1])
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        let saved = interpreter
            .evaluate("\\CTGT".parse().unwrap(), vec![])
            .unwrap()
            .try_read()
            .unwrap()
            .as_string()
            .unwrap()
            .into_owned();
        assert_eq!(saved, expected);
    }
}

#[test]
fn reviewed_buffer_concatenation_uses_terminated_strings_without_changing_raw_conversion() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    for revision in [1, 2] {
        let interpreter = review_interpreter(revision);
        let concat = |method: &str, a: Object, b: Object| {
            interpreter.evaluate(method.parse().unwrap(), vec![a.wrap(), b.wrap()])
        };
        let answer = concat(
            "\\MCAT",
            Object::Buffer(vec![1]),
            Object::String("ab".into()),
        )
        .unwrap();
        assert_eq!(
            answer.try_read().unwrap().as_buffer().unwrap(),
            &[1, b'a', b'b', 0]
        );
        for text in ["", "a\0b", "é"] {
            let mut expected = vec![1];
            expected.extend_from_slice(text.as_bytes());
            if !text.is_empty() {
                expected.push(0);
            }
            assert_eq!(
                concat(
                    "\\MCAT",
                    Object::Buffer(vec![1]),
                    Object::String(text.into())
                )
                .unwrap()
                .try_read()
                .unwrap()
                .as_buffer()
                .unwrap(),
                &expected
            );
        }
        assert_eq!(
            concat(
                "\\MCAT",
                Object::Buffer(vec![1]),
                Object::Buffer(vec![2, 3])
            )
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
            &[1, 2, 3]
        );
        let mut expected = vec![1];
        expected.extend_from_slice(&1u64.to_le_bytes()[..if revision == 1 { 4 } else { 8 }]);
        assert_eq!(
            concat("\\MCAT", Object::Buffer(vec![1]), Object::Integer(1))
                .unwrap()
                .try_read()
                .unwrap()
                .as_buffer()
                .unwrap(),
            &expected
        );
        let answer = concat(
            "\\CMBF",
            Object::Buffer(vec![1]),
            Object::String("x".repeat(MAX_OBJECT - 2)),
        )
        .unwrap();
        let saved = answer.try_read().unwrap().as_buffer().unwrap().to_vec();
        assert_eq!(saved.len(), MAX_OBJECT);
        assert_eq!(saved[0], 1);
        assert_eq!(saved[MAX_OBJECT - 1], 0);
        drop(answer);
        assert!(matches!(
            concat(
                "\\CMBF",
                Object::Buffer(vec![1]),
                Object::String("x".repeat(MAX_OBJECT - 1))
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        assert!(matches!(
            concat(
                "\\CMBF",
                Object::Buffer(vec![]),
                Object::String("x".repeat(MAX_OBJECT))
            ),
            Err(AmlError::TooMuch(Limit::Size))
        ));
        assert_eq!(
            interpreter
                .evaluate("\\CBTG".parse().unwrap(), vec![])
                .unwrap()
                .try_read()
                .unwrap()
                .as_buffer()
                .unwrap(),
            &saved
        );
        let width = if revision == 1 {
            aml_interpreter::aml::IntegerSize::FourBytes
        } else {
            aml_interpreter::aml::IntegerSize::EightBytes
        };
        assert_eq!(
            Object::String("ab".into()).to_buffer(width).unwrap(),
            b"ab",
            "raw field conversion remains separate"
        );
    }
}

#[test]
fn reviewed_bankfield_selection_evaluates_local_and_argument_without_io_grants() {
    use aml_interpreter::aml::{
        object::{FieldUnitKind, Object},
        AmlError,
    };
    let interpreter = review_interpreter(2);
    for method in ["\\BLCL", "\\BARG"] {
        for bank in [0, 7, 255] {
            let answer =
                interpreter.evaluate(method.parse().unwrap(), vec![Object::Integer(bank).wrap()]);
            assert!(
                answer.is_ok(),
                "declaration must not access the refused I/O region: {method}: {answer:?}"
            );
            let descriptor = interpreter.resolve_name_path(answer.unwrap()).unwrap();
            assert!(
                matches!(&*descriptor.try_read().unwrap(), Object::FieldUnit(field) if matches!(&field.kind, FieldUnitKind::Bank { bank_value, .. } if *bank_value == bank))
            );
        }
        assert!(interpreter
            .evaluate(
                method.parse().unwrap(),
                vec![Object::String("bad".into()).wrap()]
            )
            .is_err());
    }
    assert!(
        matches!(
            interpreter.evaluate("\\BRED".parse().unwrap(), vec![Object::Integer(7).wrap()]),
            Err(AmlError::Refused(_))
        ),
        "banked access still uses the existing refused field-handler path"
    );
    assert!(interpreter
        .evaluate("\\BLCL.BVLL".parse().unwrap(), vec![])
        .is_err());
}

#[test]
fn reviewed_string_literals_reject_invalid_utf8_before_destination_mutation() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    let interpreter = review_interpreter(2);
    let literal = |raw: Vec<u8>| {
        let code = [b"\x70\x0d".as_slice(), &raw, b"\0LTGT\xa4LTGT"].concat();
        let method = package(&[0x14], &[b"LUTF\0", &code]);
        interpreter.load_table(&method).unwrap();
        interpreter.evaluate("\\LUTF".parse().unwrap(), vec![])
    };
    for raw in [
        vec![b'x'; MAX_OBJECT],
        "é".repeat(MAX_OBJECT / 2).into_bytes(),
    ] {
        let expected = String::from_utf8(raw.clone()).unwrap();
        let answer = literal(raw).unwrap();
        assert!(
            matches!(&*answer.try_read().unwrap(), Object::String(value) if value == &expected)
        );
    }
    let saved = "é".repeat(MAX_OBJECT / 2);
    let mut exact = vec![0xff; MAX_OBJECT / 3];
    exact.push(b'x');
    for invalid in [vec![0xff], exact, vec![0xff; MAX_OBJECT / 3 + 1]] {
        let answer = literal(invalid);
        assert!(matches!(answer, Err(AmlError::Malformed)), "{answer:?}");
    }
    assert!(matches!(
        literal(vec![b'x'; MAX_OBJECT + 1]),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    let retained = interpreter
        .evaluate("\\LTGT".parse().unwrap(), vec![])
        .unwrap()
        .try_read()
        .unwrap()
        .as_string()
        .unwrap()
        .into_owned();
    assert_eq!(retained, saved);
}

#[test]
fn shared_read_guards_refuse_aml_replacement_until_dropped() {
    use aml_interpreter::aml::{
        object::{Object, ReferenceKind},
        AmlError,
    };
    let interpreter = review_interpreter(2);
    for object in [
        Object::Integer(3),
        Object::Buffer(vec![3, 4]),
        Object::Package(vec![Object::Integer(3).wrap()]),
    ] {
        let object = object.wrap();
        let alias = object.clone();
        let reference = || {
            Object::Reference {
                kind: ReferenceKind::RefOf,
                inner: alias.clone(),
            }
            .wrap()
        };
        let guard = object.try_read().unwrap();
        let answer = interpreter.evaluate("\\RCOP".parse().unwrap(), vec![reference()]);
        assert!(
            matches!(answer, Err(AmlError::BorrowConflict)),
            "{answer:?}"
        );
        match &*guard {
            Object::Integer(value) => assert_eq!(*value, 3),
            Object::Buffer(value) => assert_eq!(value, &[3, 4]),
            Object::Package(value) => {
                assert_eq!(value.len(), 1);
                assert_eq!(value[0].as_integer().unwrap(), 3);
            }
            _ => panic!("backing changed under read guard"),
        }
        drop(guard);
        interpreter
            .evaluate("\\RCOP".parse().unwrap(), vec![reference()])
            .unwrap();
        assert_eq!(object.as_integer().unwrap(), 8);
    }
}

#[test]
fn nested_package_handles_share_the_child_borrow_state() {
    use aml_interpreter::aml::{object::Object, AmlError};
    let interpreter = review_interpreter(2);
    let child = Object::Integer(3).wrap();
    let package = Object::Package(vec![Object::Integer(1).wrap(), child.clone()]).wrap();
    let nested_alias = {
        let package_guard = package.try_read().unwrap();
        let Object::Package(values) = &*package_guard else {
            panic!("not a package")
        };
        values[1].clone()
    };
    let guard = nested_alias.try_read().unwrap();
    let answer = interpreter.evaluate("\\RMUT".parse().unwrap(), vec![package.clone()]);
    assert!(
        matches!(answer, Err(AmlError::BorrowConflict)),
        "{answer:?}"
    );
    assert_eq!(guard.as_integer().unwrap(), 3);
    assert_eq!(child.as_integer().unwrap(), 3);
    drop(guard);
    let answer = interpreter
        .evaluate("\\RMUT".parse().unwrap(), vec![package])
        .unwrap();
    assert_eq!(answer.as_integer().unwrap(), 9);
    assert_eq!(child.as_integer().unwrap(), 9);
}

#[derive(Clone)]
struct IndexHost(Rc<RefCell<IndexRegisters>>);
struct IndexRegisters {
    bytes: [u8; 32],
    selected: usize,
    selectors: Vec<usize>,
    data_reads: Vec<(usize, u8)>,
    data_writes: Vec<(usize, u8, u64)>,
    deny: bool,
    steps_left: Option<usize>,
    stop_after_first: bool,
    fail_after: Option<usize>,
    locks: Vec<bool>,
    unlock_fails: bool,
    action: Option<Rc<dyn Fn() -> Result<(), aml_interpreter::AmlError>>>,
}
impl aml_interpreter::Handler for IndexHost {
    fn step(&self) -> Result<(), aml_interpreter::AmlError> {
        let mut state = self.0.borrow_mut();
        if let Some(left) = &mut state.steps_left {
            *left = left
                .checked_sub(1)
                .ok_or(aml_interpreter::AmlError::TooMuch(
                    aml_interpreter::aml::Limit::Steps,
                ))?;
        }
        Ok(())
    }
    fn read(
        &self,
        space: aml_interpreter::RegionSpace,
        address: u64,
        width: u8,
    ) -> Result<u64, aml_interpreter::AmlError> {
        use aml_interpreter::{AmlError, RegionSpace};
        let mut state = self.0.borrow_mut();
        if state.deny
            || space != RegionSpace::SystemMemory
            || address != 0x1008
            || ![1, 2, 4, 8].contains(&width)
        {
            return Err(AmlError::Refused(space));
        }
        let start = state.selected;
        let bytes = state
            .bytes
            .get(start..start + usize::from(width))
            .ok_or(AmlError::Refused(space))?;
        let value = bytes
            .iter()
            .rev()
            .fold(0, |value, byte| value << 8 | u64::from(*byte));
        state.data_reads.push((start, width));
        Ok(value)
    }
    fn write(
        &self,
        space: aml_interpreter::RegionSpace,
        address: u64,
        width: u8,
        value: u64,
    ) -> Result<(), aml_interpreter::AmlError> {
        use aml_interpreter::{AmlError, RegionSpace};
        let action = self.0.borrow_mut().action.take();
        if let Some(action) = action {
            action()?;
        }
        let mut state = self.0.borrow_mut();
        if state.deny || space != RegionSpace::SystemMemory {
            return Err(AmlError::Refused(space));
        }
        if address == 0x1000 && width == 8 {
            let index = usize::try_from(value).map_err(|_| AmlError::Refused(space))?;
            if index >= state.bytes.len() {
                return Err(AmlError::Refused(space));
            }
            state.selected = index;
            state.selectors.push(index);
        } else if address == 0x1008 && [1, 2, 4, 8].contains(&width) {
            if state.fail_after == Some(state.data_writes.len()) {
                return Err(AmlError::Refused(space));
            }
            let start = state.selected;
            let bytes = state
                .bytes
                .get_mut(start..start + usize::from(width))
                .ok_or(AmlError::Refused(space))?;
            bytes.copy_from_slice(&value.to_le_bytes()[..usize::from(width)]);
            state.data_writes.push((start, width, value));
            if state.stop_after_first {
                state.steps_left = Some(0);
            }
        } else {
            return Err(AmlError::Refused(space));
        }
        Ok(())
    }
    fn nanos_since_boot(&self) -> u64 {
        0
    }
    fn stall(&self, _: u64) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
    fn sleep(&self, _: u64) -> Result<(), aml_interpreter::AmlError> {
        Ok(())
    }
    fn lock_firmware(&self, take: bool) -> Result<(), aml_interpreter::AmlError> {
        let mut state = self.0.borrow_mut();
        state.locks.push(take);
        if !take && state.unlock_fails {
            return Err(aml_interpreter::AmlError::TooMuch(
                aml_interpreter::aml::Limit::FirmwareLock,
            ));
        }
        Ok(())
    }
}
fn index_interpreter() -> (aml_interpreter::aml::Interpreter<IndexHost>, IndexHost) {
    let host = IndexHost(Rc::new(RefCell::new(IndexRegisters {
        bytes: core::array::from_fn(|i| 0x30 + i as u8),
        selected: 0,
        selectors: Vec::new(),
        data_reads: Vec::new(),
        data_writes: Vec::new(),
        deny: false,
        steps_left: None,
        stop_after_first: false,
        fail_after: None,
        locks: Vec::new(),
        unlock_fails: false,
        action: None,
    })));
    let interpreter = aml_interpreter::aml::Interpreter::new(host.clone(), 2);
    let fixture = include_bytes!("tables/review2572.aml");
    interpreter.load_table(&fixture[36..]).unwrap();
    (interpreter, host)
}
#[test]
fn reviewed_index_fields_align_selectors_before_reading_and_writing_upper_bytes() {
    use aml_interpreter::aml::object::Object;
    for (tag, width) in [('B', 1usize), ('W', 2), ('D', 4), ('Q', 8)] {
        for crossing in [false, true] {
            let (interpreter, host) = index_interpreter();
            let offset = width.saturating_sub(1).max(1);
            let size = if crossing { 2 } else { 1 };
            let expected = {
                let bytes = host.0.borrow().bytes;
                u64::from(bytes[offset])
                    | if crossing {
                        u64::from(bytes[offset + 1]) << 8
                    } else {
                        0
                    }
            };
            let suffix = u8::from(crossing);
            let read = format!("\\IR{tag}{suffix}");
            assert_eq!(
                interpreter
                    .evaluate(read.parse().unwrap(), vec![])
                    .unwrap()
                    .as_integer()
                    .unwrap(),
                expected,
                "{tag}/{crossing}"
            );
            let first = offset / width * width;
            let expected_selectors: Vec<_> = (0..(size + offset % width).div_ceil(width))
                .map(|i| first + i * width)
                .collect();
            assert_eq!(host.0.borrow().selectors, expected_selectors);
            assert_eq!(
                host.0.borrow().data_reads,
                expected_selectors
                    .iter()
                    .map(|&at| (at, width as u8))
                    .collect::<Vec<_>>()
            );
            let original = host.0.borrow().bytes;
            {
                let mut state = host.0.borrow_mut();
                state.selectors.clear();
                state.data_reads.clear();
            }
            let value = if crossing { 0xbbaa } else { 0xaa };
            let write = format!("\\IW{tag}{suffix}");
            assert_eq!(
                interpreter
                    .evaluate(write.parse().unwrap(), vec![Object::Integer(value).wrap()])
                    .unwrap()
                    .as_integer()
                    .unwrap(),
                1
            );
            let mut expected = original;
            expected[offset..offset + size].copy_from_slice(&value.to_le_bytes()[..size]);
            let state = host.0.borrow();
            assert_eq!(
                state.bytes, expected,
                "surrounding bits must be preserved: {tag}/{crossing}"
            );
            assert_eq!(state.selectors, expected_selectors);
            assert_eq!(
                state
                    .data_writes
                    .iter()
                    .map(|&(at, width, _)| (at, width))
                    .collect::<Vec<_>>(),
                expected_selectors
                    .iter()
                    .map(|&at| (at, width as u8))
                    .collect::<Vec<_>>()
            );
        }
    }
}
#[test]
fn reviewed_index_fields_preserve_range_space_and_handler_refusals() {
    use aml_interpreter::{aml::object::Object, AmlError, Handler, RegionSpace};
    let (interpreter, host) = index_interpreter();
    let original = host.0.borrow().bytes;
    assert!(matches!(
        interpreter.evaluate("\\IROR".parse().unwrap(), vec![]),
        Err(AmlError::Refused(RegionSpace::SystemMemory))
    ));
    assert!(matches!(
        interpreter.evaluate("\\IWOR".parse().unwrap(), vec![Object::Integer(1).wrap()]),
        Err(AmlError::Refused(RegionSpace::SystemMemory))
    ));
    assert_eq!(host.0.borrow().bytes, original);
    assert!(host.0.borrow().data_reads.is_empty());
    assert!(host.0.borrow().data_writes.is_empty());
    assert!(matches!(
        host.read(RegionSpace::SystemIO, 0x1008, 2),
        Err(AmlError::Refused(RegionSpace::SystemIO))
    ));
    assert!(matches!(
        host.write(RegionSpace::SystemIO, 0x1000, 8, 0),
        Err(AmlError::Refused(RegionSpace::SystemIO))
    ));
    host.0.borrow_mut().deny = true;
    assert!(matches!(
        interpreter.evaluate("\\IRW0".parse().unwrap(), vec![]),
        Err(AmlError::Refused(RegionSpace::SystemMemory))
    ));
    assert!(matches!(
        interpreter.evaluate("\\IWW0".parse().unwrap(), vec![Object::Integer(1).wrap()]),
        Err(AmlError::Refused(RegionSpace::SystemMemory))
    ));
    assert_eq!(host.0.borrow().bytes, original);
    assert!(host.0.borrow().data_reads.is_empty());
    assert!(host.0.borrow().data_writes.is_empty());
    let refused = review_interpreter(2);
    assert!(matches!(
        refused.evaluate("\\IRW0".parse().unwrap(), vec![]),
        Err(AmlError::Refused(RegionSpace::SystemMemory))
    ));
}

#[test]
fn reviewed_string_field_stores_write_each_byte_to_the_same_field() {
    use aml_interpreter::aml::object::Object;
    for (name, width, expected_writes, expected_bytes) in [
        ("\\SS08", 1, vec![0x41, 0x42], vec![0x42]),
        ("\\SS16", 2, vec![0x41, 0x42], vec![0x42, 0]),
        ("\\SS03", 1, vec![0x31, 0x32], vec![0x32]),
    ] {
        let (interpreter, host) = index_interpreter();
        let original = host.0.borrow().bytes;
        let result = interpreter.evaluate(
            name.parse().unwrap(),
            vec![Object::String("AB".into()).wrap()],
        );
        assert!(
            result.is_ok(),
            "String field Store must succeed: {result:?}"
        );
        assert_eq!(result.unwrap().as_integer().unwrap(), 1);
        let state = host.0.borrow();
        assert_eq!(
            state
                .data_writes
                .iter()
                .map(|&(_, _, v)| v)
                .collect::<Vec<_>>(),
            expected_writes
        );
        assert!(state
            .data_writes
            .iter()
            .all(|&(at, w, _)| at == 0 && w == width));
        assert_eq!(&state.bytes[..expected_bytes.len()], expected_bytes);
        assert_eq!(
            &state.bytes[expected_bytes.len()..],
            &original[expected_bytes.len()..]
        );
        assert_eq!(state.locks, [true, false]);
        drop(state);
        host.0.borrow_mut().data_writes.clear();
        assert_eq!(
            interpreter
                .evaluate(
                    name.parse().unwrap(),
                    vec![Object::String(String::new()).wrap()]
                )
                .unwrap()
                .as_integer()
                .unwrap(),
            1
        );
        assert!(host.0.borrow().data_writes.is_empty());
        assert_eq!(
            &host.0.borrow().bytes[..expected_bytes.len()],
            expected_bytes
        );
    }
}
#[test]
fn reviewed_string_field_stores_bound_work_and_stop_after_the_first_error() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    let (interpreter, host) = index_interpreter();
    let original = host.0.borrow().bytes;
    assert!(matches!(
        interpreter.evaluate(
            "\\SS08".parse().unwrap(),
            vec![Object::String("a".repeat(MAX_OBJECT + 1)).wrap()]
        ),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    assert!(host.0.borrow().data_writes.is_empty());
    assert!(host.0.borrow().locks.is_empty());
    assert_eq!(host.0.borrow().bytes, original);
    for budget_failure in [false, true] {
        let (interpreter, host) = index_interpreter();
        if budget_failure {
            host.0.borrow_mut().stop_after_first = true;
        } else {
            host.0.borrow_mut().fail_after = Some(1);
        }
        let result = interpreter.evaluate(
            "\\SS08".parse().unwrap(),
            vec![Object::String("ABC".into()).wrap()],
        );
        if budget_failure {
            assert!(matches!(result, Err(AmlError::TooMuch(Limit::Steps))));
        } else {
            assert!(matches!(result, Err(AmlError::Refused(_))));
        }
        let state = host.0.borrow();
        assert_eq!(state.data_writes, [(0, 1, 0x41)]);
        assert_eq!(
            state.bytes[0], 0x41,
            "an earlier character write is not rolled back"
        );
        assert_eq!(state.locks, [true, false]);
    }
    let (interpreter, host) = index_interpreter();
    assert!(matches!(
        interpreter.evaluate(
            "\\SSIO".parse().unwrap(),
            vec![Object::String("A".into()).wrap()]
        ),
        Err(AmlError::Refused(_))
    ));
    assert!(host.0.borrow().data_writes.is_empty());
    assert_eq!(host.0.borrow().locks, [true, false]);
    host.0.borrow_mut().selected = 31;
    assert!(matches!(
        interpreter.evaluate(
            "\\SS16".parse().unwrap(),
            vec![Object::String("A".into()).wrap()]
        ),
        Err(AmlError::Refused(_))
    ));
    assert!(host.0.borrow().data_writes.is_empty());
    assert_eq!(host.0.borrow().bytes, original);
    let refused = review_interpreter(2);
    assert!(matches!(
        refused.evaluate(
            "\\SS08".parse().unwrap(),
            vec![Object::String("A".into()).wrap()]
        ),
        Err(AmlError::Refused(_))
    ));
}
#[test]
fn reviewed_string_field_stores_release_source_guards_before_handler_callbacks() {
    use aml_interpreter::aml::object::{Object, ReferenceKind};
    let (interpreter, host) = index_interpreter();
    let interpreter = Rc::new(interpreter);
    let weak = Rc::downgrade(&interpreter);
    let source = Object::String("AB".into()).wrap();
    let alias = source.clone();
    host.0.borrow_mut().action = Some(Rc::new(move || {
        let reference = Object::Reference {
            kind: ReferenceKind::RefOf,
            inner: alias.clone(),
        }
        .wrap();
        weak.upgrade()
            .unwrap()
            .evaluate("\\RCOP".parse().unwrap(), vec![reference])
            .map(|_| ())
    }));
    interpreter
        .evaluate("\\SS08".parse().unwrap(), vec![source.clone()])
        .unwrap();
    assert_eq!(
        source.as_integer().unwrap(),
        8,
        "callback must have been able to mutate the source"
    );
    assert_eq!(
        host.0.borrow().data_writes,
        [(0, 1, 0x41), (0, 1, 0x42)],
        "detached original characters remain stable"
    );
}
#[test]
fn reviewed_copy_object_fields_keep_integer_buffer_sources_and_refuse_strings() {
    use aml_interpreter::aml::{object::Object, AmlError};
    let interpreter = review_interpreter(2);
    assert!(matches!(
        interpreter.evaluate(
            "\\CBF0".parse().unwrap(),
            vec![Object::String("AB".into()).wrap()]
        ),
        Err(AmlError::ObjectNotOfExpectedType { .. })
    ));
    let snapshot = interpreter
        .evaluate("\\CBDT".parse().unwrap(), vec![])
        .unwrap();
    assert_eq!(
        snapshot.try_read().unwrap().as_buffer().unwrap(),
        [0xaa, 0xbb]
    );
    for (source, expected) in [
        (Object::Integer(0x4344), vec![0x44, 0x43]),
        (Object::Buffer(vec![0x45, 0x46]), vec![0x45, 0x46]),
    ] {
        let result = interpreter
            .evaluate("\\CBF0".parse().unwrap(), vec![source.wrap()])
            .unwrap();
        assert_eq!(result.try_read().unwrap().as_buffer().unwrap(), expected);
    }
    let result = interpreter
        .evaluate(
            "\\SBF0".parse().unwrap(),
            vec![Object::String("AB".into()).wrap()],
        )
        .unwrap();
    assert_eq!(result.try_read().unwrap().as_buffer().unwrap(), b"AB");
    let (interpreter, host) = index_interpreter();
    let original = host.0.borrow().bytes;
    assert!(matches!(
        interpreter.evaluate(
            "\\SC08".parse().unwrap(),
            vec![Object::String("A".into()).wrap()]
        ),
        Err(AmlError::ObjectNotOfExpectedType { .. })
    ));
    assert_eq!(host.0.borrow().bytes, original);
    assert!(host.0.borrow().data_writes.is_empty());
    assert!(host.0.borrow().locks.is_empty());
    for source in [Object::Integer(0x41), Object::Buffer(vec![0x42])] {
        interpreter
            .evaluate("\\SC08".parse().unwrap(), vec![source.wrap()])
            .unwrap();
    }
    assert_eq!(host.0.borrow().data_writes, [(0, 1, 0x41), (0, 1, 0x42)]);
}

#[test]
fn reviewed_resource_concatenation_walks_descriptor_boundaries_and_refuses_bad_framing() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    let interpreter = review_interpreter(2);
    let concat = |a: Vec<u8>, b: Vec<u8>| {
        interpreter.evaluate(
            "\\RARG".parse().unwrap(),
            vec![Object::Buffer(a).wrap(), Object::Buffer(b).wrap()],
        )
    };
    let end = vec![0x79, 0];
    // Small/large vendor payloads contain 0x79 bytes which are not EndTag headers.
    let small = vec![0x71, 0x79, 0x79, 0];
    let large = vec![0x84, 3, 0, 0x79, 0, 0x79, 0x79, 0];
    let result = concat(small.clone(), large.clone());
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        result.unwrap().try_read().unwrap().as_buffer().unwrap(),
        [0x71, 0x79, 0x84, 3, 0, 0x79, 0, 0x79, 0x79, 0]
    );
    assert_eq!(
        concat(end.clone(), end.clone())
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        end
    );
    assert_eq!(
        concat(large.clone(), end.clone())
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        large
    );
    let saved = interpreter
        .evaluate("\\RCAT".parse().unwrap(), vec![])
        .unwrap()
        .try_read()
        .unwrap()
        .as_buffer()
        .unwrap()
        .to_vec();
    for invalid in [
        vec![0x79],
        vec![0x71],
        vec![0x71, 0x79],
        vec![0x12, 0x79, 0],
        vec![0x84],
        vec![0x84, 1],
        vec![0x84, 1, 0],
        vec![0x84, 2, 0, 0x79],
        vec![0x79, 0, 0],
        vec![0x79, 0, 0x79, 0],
    ] {
        for (a, b) in [(invalid.clone(), end.clone()), (end.clone(), invalid)] {
            let answer = concat(a.clone(), b.clone());
            assert!(
                matches!(answer, Err(AmlError::Malformed)),
                "bad framing {a:x?}/{b:x?}: {answer:?}"
            );
        }
    }
    assert!(matches!(
        concat(vec![0; MAX_OBJECT + 1], end),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    assert_eq!(
        interpreter
            .evaluate("\\RCAT".parse().unwrap(), vec![])
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        saved
    );
}
#[test]
fn reviewed_resource_concatenation_checks_nonzero_checksums_and_emits_the_zero_convention() {
    use aml_interpreter::aml::{object::Object, AmlError};
    let interpreter = review_interpreter(2);
    let concat = |a: Vec<u8>, b: Vec<u8>| {
        interpreter.evaluate(
            "\\RARG".parse().unwrap(),
            vec![Object::Buffer(a).wrap(), Object::Buffer(b).wrap()],
        )
    };
    let valid = vec![0x71, 0, 0x79, 0x16];
    assert_eq!(
        valid.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)),
        0
    );
    let result = concat(valid.clone(), valid.clone()).unwrap();
    assert_eq!(
        result.try_read().unwrap().as_buffer().unwrap(),
        [0x71, 0, 0x71, 0, 0x79, 0]
    );
    // Zero disables input checksum checking, even if the whole-template sum is nonzero.
    assert_eq!(
        concat(vec![0x71, 0, 0x79, 0], vec![0x79, 0])
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        [0x71, 0, 0x79, 0]
    );
    let saved = interpreter
        .evaluate("\\RCAT".parse().unwrap(), vec![])
        .unwrap()
        .try_read()
        .unwrap()
        .as_buffer()
        .unwrap()
        .to_vec();
    for (a, b) in [
        (vec![0x71, 0, 0x79, 0x17], valid.clone()),
        (valid, vec![0x71, 0, 0x79, 0x17]),
    ] {
        let result = concat(a, b);
        assert!(
            matches!(result, Err(AmlError::Malformed)),
            "nonzero corrupt checksum: {result:?}"
        );
    }
    assert_eq!(
        interpreter
            .evaluate("\\RCAT".parse().unwrap(), vec![])
            .unwrap()
            .try_read()
            .unwrap()
            .as_buffer()
            .unwrap(),
        saved
    );
}
fn finite_wait_interpreter(
    revision: u8,
) -> (
    aml_interpreter::aml::Interpreter<WaitHost>,
    std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    use aml_interpreter::aml::{object::Object, Interpreter};
    let interpreter = Interpreter::new(
        WaitHost {
            sleeps: RefCell::new(Vec::new()),
            sleep_limit: 10,
            signal: RefCell::new(None),
        },
        revision,
    );
    let fixture = include_bytes!("tables/review2572.aml");
    interpreter.load_table(&fixture[36..]).unwrap();
    let object = interpreter
        .evaluate("\\EVNT".parse().unwrap(), vec![])
        .unwrap();
    let counter = match &*object.try_read().unwrap() {
        Object::Event(counter) => counter.clone(),
        _ => panic!("fixture Event missing"),
    };
    (interpreter, counter)
}
#[test]
fn reviewed_finite_wait_rechecks_signals_after_one_sleep_and_consumes_only_one() {
    use aml_interpreter::aml::object::Object;
    use std::sync::atomic::Ordering;
    for (revision, expired) in [(1, 0xffff_ffff), (2, u64::MAX)] {
        let (interpreter, counter) = finite_wait_interpreter(revision);
        *interpreter.handler.signal.borrow_mut() = Some((counter.clone(), 2));
        let wait = |timeout| {
            interpreter.evaluate(
                "\\WWAI".parse().unwrap(),
                vec![Object::Integer(timeout).wrap()],
            )
        };
        assert_eq!(
            wait(5).unwrap().as_integer().unwrap(),
            0,
            "signal during the successful sleep must be observed"
        );
        assert_eq!(counter.load(Ordering::Acquire), 1);
        assert_eq!(*interpreter.handler.sleeps.borrow(), [5]);
        assert_eq!(wait(0).unwrap().as_integer().unwrap(), 0);
        assert_eq!(counter.load(Ordering::Acquire), 0);
        assert_eq!(*interpreter.handler.sleeps.borrow(), [5]);
        assert_eq!(wait(0).unwrap().as_integer().unwrap(), expired);
        assert_eq!(*interpreter.handler.sleeps.borrow(), [5, 0]);
        assert_eq!(counter.load(Ordering::Acquire), 0);
    }
}
#[test]
fn reviewed_wait_preserves_sleep_budget_and_refuses_unbounded_waits_without_clamping() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit};
    use std::sync::atomic::Ordering;
    for revision in [1, 2] {
        let (interpreter, counter) = finite_wait_interpreter(revision);
        let wait = |timeout| {
            interpreter.evaluate(
                "\\WWAI".parse().unwrap(),
                vec![Object::Integer(timeout).wrap()],
            )
        };
        *interpreter.handler.signal.borrow_mut() = Some((counter.clone(), 2));
        assert!(matches!(wait(11), Err(AmlError::TooMuch(Limit::Sleep))));
        assert_eq!(
            counter.load(Ordering::Acquire),
            0,
            "refused sleep cannot consume a signal"
        );
        assert_eq!(*interpreter.handler.sleeps.borrow(), [11]);
        interpreter.handler.signal.borrow_mut().take();
        interpreter.handler.sleeps.borrow_mut().clear();
        for infinite in [0xffff, 0x1_0000, u64::MAX] {
            counter.store(2, Ordering::Release);
            assert_eq!(wait(infinite).unwrap().as_integer().unwrap(), 0);
            assert_eq!(counter.load(Ordering::Acquire), 1);
            assert_eq!(wait(infinite).unwrap().as_integer().unwrap(), 0);
            assert_eq!(counter.load(Ordering::Acquire), 0);
            assert!(matches!(
                wait(infinite),
                Err(AmlError::TooMuch(Limit::Sleep))
            ));
            assert!(
                interpreter.handler.sleeps.borrow().is_empty(),
                "an unsupported infinite wait is not a finite timeout"
            );
        }
    }
}
#[test]
fn reviewed_osi_wrong_type_is_a_string_type_error_not_a_borrow_conflict() {
    use aml_interpreter::aml::{
        object::{Object, ObjectType},
        AmlError,
    };
    let interpreter = review_interpreter(2);
    let result = interpreter.evaluate("\\_OSI".parse().unwrap(), vec![Object::Integer(1).wrap()]);
    assert!(
        matches!(
            result,
            Err(AmlError::ObjectNotOfExpectedType {
                expected: ObjectType::String,
                got: ObjectType::Integer
            })
        ),
        "{result:?}"
    );
}

#[test]
fn reviewed_string_field_cleanup_failure_keeps_existing_error_priority_and_partial_writes() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit};
    for step_failure in [false, true] {
        let (interpreter, host) = index_interpreter();
        let original = host.0.borrow().bytes;
        {
            let mut state = host.0.borrow_mut();
            state.unlock_fails = true;
            if step_failure {
                state.stop_after_first = true;
            } else {
                state.fail_after = Some(1);
            }
        }
        let answer = interpreter.evaluate(
            "\\SS08".parse().unwrap(),
            vec![Object::String("ABC".into()).wrap()],
        );
        assert!(
            matches!(answer, Err(AmlError::TooMuch(Limit::FirmwareLock))),
            "cleanup error has existing priority: {answer:?}"
        );
        let state = host.0.borrow();
        assert_eq!(state.data_writes, [(0, 1, 0x41)]);
        assert_eq!(
            state.locks,
            [true, false],
            "one cleanup attempt, no later characters"
        );
        assert_eq!(state.bytes[0], 0x41);
        assert_eq!(&state.bytes[1..], &original[1..]);
    }
}

#[test]
fn reviewed_resource_concatenation_treats_empty_operands_as_endtag_only_templates() {
    use aml_interpreter::aml::object::Object;
    let interpreter = review_interpreter(2);
    let concat = |a: Vec<u8>, b: Vec<u8>| {
        interpreter.evaluate(
            "\\RARG".parse().unwrap(),
            vec![Object::Buffer(a).wrap(), Object::Buffer(b).wrap()],
        )
    };
    let empty = concat(vec![], vec![]);
    assert!(
        empty.is_ok(),
        "ACPI permits two empty ResourceTemplate operands: {empty:?}"
    );
    assert_eq!(
        empty.unwrap().try_read().unwrap().as_buffer().unwrap(),
        [0x79, 0]
    );
    for template in [
        vec![0x79, 0],
        vec![0x71, 0x79, 0x79, 0],
        vec![0x84, 3, 0, 0x79, 0, 0x79, 0x79, 0],
        vec![0x71, 0, 0x79, 0x16],
    ] {
        let mut expected = template.clone();
        *expected.last_mut().unwrap() = 0; // Existing canonical output checksum convention.
        for (a, b) in [(vec![], template.clone()), (template, vec![])] {
            let answer = concat(a.clone(), b.clone());
            assert!(
                answer.is_ok(),
                "empty plus valid template {a:x?}/{b:x?}: {answer:?}"
            );
            assert_eq!(
                answer.unwrap().try_read().unwrap().as_buffer().unwrap(),
                expected
            );
        }
    }
}

fn install_test_unit_writer(
    interpreter: &aml_interpreter::aml::Interpreter<IndexHost>,
    bits: usize,
    access: u8,
) {
    use aml_interpreter::aml::{
        object::{FieldFlags, FieldUnit, FieldUnitKind, Object},
        op_region::{OpRegion, RegionSpace},
    };
    let region = Object::OpRegion(OpRegion {
        space: RegionSpace::SystemMemory,
        base: 0x1000,
        length: 0x10,
    })
    .wrap();
    let field = Object::FieldUnit(FieldUnit {
        kind: FieldUnitKind::Normal { region },
        flags: FieldFlags(access | 0x10),
        bit_index: 64,
        bit_length: bits,
    })
    .wrap();
    interpreter
        .namespace
        .lock()
        .insert("\\BFT0".parse().unwrap(), field)
        .unwrap();
    let method = package(&[0x14], &[b"BFST\x01", b"\x70\x68BFT0\xa4\x01"]);
    interpreter.load_table(&method).unwrap();
}
#[test]
fn reviewed_buffer_field_units_write_the_whole_source_and_zero_extend_final_chunks() {
    use aml_interpreter::aml::object::Object;
    for (method, bytes, width, expected) in [
        ("\\SS08", vec![1, 2], 1, vec![1, 2]),
        ("\\SC08", vec![1, 2], 1, vec![1, 2]),
        ("\\SS16", vec![0x11, 0x22, 0x33], 2, vec![0x2211, 0x33]),
    ] {
        let (interpreter, host) = index_interpreter();
        let original = host.0.borrow().bytes;
        let answer =
            interpreter.evaluate(method.parse().unwrap(), vec![Object::Buffer(bytes).wrap()]);
        assert!(answer.is_ok(), "{method}: {answer:?}");
        assert_eq!(answer.unwrap().as_integer().unwrap(), 1);
        let state = host.0.borrow();
        assert_eq!(
            state
                .data_writes
                .iter()
                .map(|&(_, _, value)| value)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(state
            .data_writes
            .iter()
            .all(|&(at, w, _)| at == 0 && w == width));
        let final_bytes = expected.last().unwrap().to_le_bytes();
        assert_eq!(
            &state.bytes[..usize::from(width)],
            &final_bytes[..usize::from(width)]
        );
        assert_eq!(
            &state.bytes[usize::from(width)..],
            &original[usize::from(width)..]
        );
        assert_eq!(state.locks, [true, false]);
    }
    let (interpreter, host) = index_interpreter();
    install_test_unit_writer(&interpreter, 64, 4);
    interpreter
        .evaluate(
            "\\BFST".parse().unwrap(),
            vec![Object::Buffer((1..=9).collect()).wrap()],
        )
        .unwrap();
    assert_eq!(
        host.0.borrow().data_writes,
        [(0, 8, 0x0807_0605_0403_0201), (0, 8, 9)]
    );
    assert_eq!(&host.0.borrow().bytes[..8], &9u64.to_le_bytes());
    let (interpreter, host) = index_interpreter();
    interpreter
        .evaluate(
            "\\SS08".parse().unwrap(),
            vec![Object::Integer(0x0201).wrap()],
        )
        .unwrap();
    assert_eq!(
        host.0.borrow().data_writes,
        [(0, 1, 1)],
        "Integer writes retain their single truncated field write"
    );
}
#[test]
fn reviewed_buffer_field_units_split_nonbyte_widths_and_preserve_zero_width_empty_behavior() {
    use aml_interpreter::aml::object::Object;
    for (bits, access, source, width, expected) in [
        (3, 1, vec![0xab], 1, vec![0x33, 0x35, 0x32]),
        (12, 2, vec![0x21, 0x43, 0x65], 2, vec![0x3321, 0x3654]),
    ] {
        let (interpreter, host) = index_interpreter();
        install_test_unit_writer(&interpreter, bits, access);
        let original = host.0.borrow().bytes;
        interpreter
            .evaluate(
                "\\BFST".parse().unwrap(),
                vec![Object::Buffer(source).wrap()],
            )
            .unwrap();
        let state = host.0.borrow();
        assert_eq!(
            state
                .data_writes
                .iter()
                .map(|&(_, _, v)| v)
                .collect::<Vec<_>>(),
            expected
        );
        assert!(state
            .data_writes
            .iter()
            .all(|&(at, w, _)| at == 0 && w == width));
        let value = expected.last().unwrap().to_le_bytes();
        assert_eq!(
            &state.bytes[..usize::from(width)],
            &value[..usize::from(width)]
        );
        assert_eq!(
            &state.bytes[usize::from(width)..],
            &original[usize::from(width)..]
        );
        assert_eq!(state.locks, [true, false]);
    }
    let (interpreter, host) = index_interpreter();
    interpreter
        .evaluate(
            "\\SS16".parse().unwrap(),
            vec![Object::Buffer(vec![]).wrap()],
        )
        .unwrap();
    assert_eq!(host.0.borrow().data_writes, [(0, 2, 0)]);
    let (interpreter, host) = index_interpreter();
    let original = host.0.borrow().bytes;
    install_test_unit_writer(&interpreter, 0, 1);
    interpreter
        .evaluate(
            "\\BFST".parse().unwrap(),
            vec![Object::Buffer(vec![1, 2]).wrap()],
        )
        .unwrap();
    assert!(host.0.borrow().data_reads.is_empty());
    assert!(host.0.borrow().data_writes.is_empty());
    assert_eq!(host.0.borrow().bytes, original);
    assert_eq!(host.0.borrow().locks, [true, false]);
}
#[test]
fn reviewed_buffer_field_units_preserve_bounds_refusals_and_partial_error_cleanup() {
    use aml_interpreter::aml::{object::Object, AmlError, Limit, MAX_OBJECT};
    let (interpreter, host) = index_interpreter();
    assert!(matches!(
        interpreter.evaluate(
            "\\SS08".parse().unwrap(),
            vec![Object::Buffer(vec![1; MAX_OBJECT + 1]).wrap()]
        ),
        Err(AmlError::TooMuch(Limit::Size))
    ));
    assert!(host.0.borrow().data_writes.is_empty());
    assert!(host.0.borrow().locks.is_empty());
    for step_failure in [false, true] {
        for unlock_failure in [false, true] {
            let (interpreter, host) = index_interpreter();
            {
                let mut state = host.0.borrow_mut();
                state.unlock_fails = unlock_failure;
                if step_failure {
                    state.stop_after_first = true;
                } else {
                    state.fail_after = Some(1);
                }
            }
            let result = interpreter.evaluate(
                "\\SS08".parse().unwrap(),
                vec![Object::Buffer(vec![1, 2, 3]).wrap()],
            );
            if unlock_failure {
                assert!(matches!(
                    result,
                    Err(AmlError::TooMuch(Limit::FirmwareLock))
                ));
            } else if step_failure {
                assert!(matches!(result, Err(AmlError::TooMuch(Limit::Steps))));
            } else {
                assert!(matches!(result, Err(AmlError::Refused(_))));
            }
            assert_eq!(host.0.borrow().data_writes, [(0, 1, 1)]);
            assert_eq!(
                host.0.borrow().bytes[0],
                1,
                "earlier chunks are not rolled back"
            );
            assert_eq!(host.0.borrow().locks, [true, false]);
        }
    }
    let (interpreter, host) = index_interpreter();
    let original = host.0.borrow().bytes;
    assert!(matches!(
        interpreter.evaluate(
            "\\SSIO".parse().unwrap(),
            vec![Object::Buffer(vec![1, 2]).wrap()]
        ),
        Err(AmlError::Refused(_))
    ));
    assert!(host.0.borrow().data_writes.is_empty());
    host.0.borrow_mut().selected = 31;
    assert!(matches!(
        interpreter.evaluate(
            "\\SS16".parse().unwrap(),
            vec![Object::Buffer(vec![1, 2]).wrap()]
        ),
        Err(AmlError::Refused(_))
    ));
    assert!(host.0.borrow().data_writes.is_empty());
    assert_eq!(host.0.borrow().bytes, original);
    let refused = review_interpreter(2);
    assert!(matches!(
        refused.evaluate(
            "\\SS08".parse().unwrap(),
            vec![Object::Buffer(vec![1, 2]).wrap()]
        ),
        Err(AmlError::Refused(_))
    ));
}
#[test]
fn reviewed_buffer_field_units_detach_sources_before_handler_callbacks() {
    use aml_interpreter::aml::object::{Object, ReferenceKind};
    let (interpreter, host) = index_interpreter();
    let interpreter = Rc::new(interpreter);
    let weak = Rc::downgrade(&interpreter);
    let source = Object::Buffer(vec![1, 2, 3]).wrap();
    let alias = source.clone();
    host.0.borrow_mut().action = Some(Rc::new(move || {
        let reference = Object::Reference {
            kind: ReferenceKind::RefOf,
            inner: alias.clone(),
        }
        .wrap();
        weak.upgrade()
            .unwrap()
            .evaluate("\\RCOP".parse().unwrap(), vec![reference])
            .map(|_| ())
    }));
    interpreter
        .evaluate("\\SS08".parse().unwrap(), vec![source.clone()])
        .unwrap();
    assert_eq!(source.as_integer().unwrap(), 8);
    assert_eq!(
        host.0.borrow().data_writes,
        [(0, 1, 1), (0, 1, 2), (0, 1, 3)]
    );
    assert_eq!(host.0.borrow().locks, [true, false]);
}

#[derive(Clone, Copy)]
enum RegBody {
    Good,
    Missing,
    Alias,
    Error,
    Deadline,
    Write,
    WrongType,
    WrongArity,
}
#[derive(Clone, Copy)]
enum EcProviders {
    None,
    Single,
    Multiple,
    Nested,
    LateSingle,
    LateSecond,
}
fn reg_scope_fixture(
    providers: EcProviders,
    regions: bool,
    body: RegBody,
    extra: usize,
    bad_range: bool,
) -> Vec<u8> {
    fn num(n: u8) -> Vec<u8> {
        match n {
            0 => vec![0],
            1 => vec![1],
            _ => vec![0x0a, n],
        }
    }
    fn name(path: &str) -> Vec<u8> {
        let root = path.starts_with('\\');
        let parts: Vec<_> = path.trim_start_matches('\\').split('.').collect();
        let mut result = if root { vec![b'\\'] } else { vec![] };
        if parts.len() == 2 {
            result.push(0x2e);
        } else if parts.len() > 2 {
            result.extend_from_slice(&[0x2f, parts.len() as u8]);
        }
        for part in parts {
            assert_eq!(part.len(), 4);
            result.extend_from_slice(part.as_bytes());
        }
        result
    }
    fn method(id: &str, args: u8, code: &[u8]) -> Vec<u8> {
        package(&[0x14], &[id.as_bytes(), &[args], code])
    }
    fn device(id: &str, code: &[u8]) -> Vec<u8> {
        package(&[0x5b, 0x82], &[id.as_bytes(), code])
    }
    fn sum() -> Vec<u8> {
        b"\x72CHCNPCNT\0".to_vec()
    }
    fn equal(a: Vec<u8>, b: Vec<u8>) -> Vec<u8> {
        [vec![0x93], a, b].concat()
    }
    fn conjunction(a: Vec<u8>, b: Vec<u8>) -> Vec<u8> {
        [vec![0x90], a, b].concat()
    }
    fn region(space: u8, bad: bool) -> Vec<u8> {
        [
            b"\x5b\x80ERAM".as_slice(),
            &[space],
            if bad { b"\x0b\x00\x01" } else { b"\0" },
            b"\x01",
        ]
        .concat()
    }
    fn reg(counter: &str, body: RegBody) -> Vec<u8> {
        if matches!(body, RegBody::Missing) {
            return vec![];
        }
        if matches!(body, RegBody::Alias) {
            return b"\x06\\REGM_REG".to_vec();
        }
        if matches!(body, RegBody::WrongType) {
            return b"\x08_REG\0".to_vec();
        }
        let prefix: Vec<u8> = match body {
            RegBody::Error => b"\x78\x01\0\0\0".to_vec(),
            RegBody::Deadline => b"\x5b\x22\x0b\xf4\x01".to_vec(),
            RegBody::Write => b"\x70\x01REGV".to_vec(),
            _ => vec![],
        };
        let code = [prefix, vec![0x75], counter.as_bytes().to_vec()].concat();
        let condition = b"\x90\x93\x68\x0a\x03\x93\x69\x01";
        let conditional = package(&[0xa0], &[condition, &code]);
        method(
            "_REG",
            if matches!(body, RegBody::WrongArity) {
                1
            } else {
                2
            },
            &conditional,
        )
    }
    fn hid(dynamic: bool) -> Vec<u8> {
        if dynamic {
            method("_HID", 0, b"\xa4DYNH")
        } else {
            b"\x08_HID\x0dPNP0C09\0".to_vec()
        }
    }
    let mut prefix = vec![];
    for id in ["CHCN", "PCNT", "PARN", "ACNT", "OCNT", "ROOT", "DEPD"] {
        prefix.extend_from_slice(&[vec![0x08], id.as_bytes().to_vec(), vec![0]].concat());
    }
    prefix.extend_from_slice(b"\x08DYNH\x0d\0");
    let good_method = reg("CHCN", RegBody::Good);
    let mut shared = good_method.clone();
    shared[5..9].copy_from_slice(b"REGM"); // package uses four-byte PkgLength.
    prefix.extend(shared);
    let mut child = vec![];
    if regions {
        child.extend(region(3, bad_range));
        child.extend_from_slice(b"\x5b\x80RAM2\x03\x0a\x02\x01");
        child.extend(package(&[0x5b, 0x81], &[b"ERAM\x01REGV\x08"]));
    }
    child.extend(reg("CHCN", body));
    let child = device("CHLD", &child);
    let mut ec = vec![];
    if !matches!(providers, EcProviders::None) {
        ec.extend(hid(matches!(providers, EcProviders::LateSingle)));
    }
    ec.extend(reg("PARN", RegBody::Good));
    ec.extend(child);
    let second = device("EC01", &hid(matches!(providers, EcProviders::LateSecond)));
    if matches!(providers, EcProviders::Nested) {
        ec.extend(second.clone());
    }
    prefix.extend(device("EC00", &ec));
    if matches!(providers, EcProviders::Multiple | EcProviders::LateSecond) {
        prefix.extend(second);
    }
    let peer = [
        if regions { region(3, false) } else { vec![] },
        reg("PCNT", RegBody::Good),
    ]
    .concat();
    prefix.extend(device("PEER", &peer));
    let alias = if regions {
        [vec![0x06], name("\\EC00.CHLD.ERAM"), b"COPY".to_vec()].concat()
    } else {
        vec![]
    };
    prefix.extend(device(
        "ALIA",
        &[alias, reg("ACNT", RegBody::Good)].concat(),
    ));
    prefix.extend(device(
        "OSPC",
        &[region(0, false), reg("OCNT", RegBody::Good)].concat(),
    ));
    for index in 0..extra {
        prefix.extend(device(
            &format!("R{index:03}"),
            &[region(3, false), reg("CHCN", RegBody::Good)].concat(),
        ));
    }
    let mut root_ini = [vec![0x70], sum(), b"ROOT".to_vec()].concat();
    if matches!(providers, EcProviders::LateSingle | EcProviders::LateSecond) {
        root_ini.extend_from_slice(b"\x70\x0dPNP0C09\0DYNH");
    }
    prefix.extend(method("_INI", 0, &root_ini));
    let expected_child = if !regions || matches!(body, RegBody::Missing) {
        0
    } else {
        1
    };
    let expected_peer = u8::from(regions);
    let total = expected_child + expected_peer;
    let initial = if matches!(providers, EcProviders::LateSingle) {
        0
    } else {
        total
    };
    let mut condition = equal(name("CHCN"), num(expected_child));
    for (id, value) in [
        ("PCNT", expected_peer),
        ("PARN", 0),
        ("ACNT", 0),
        ("OCNT", 0),
        ("ROOT", initial),
        ("DEPD", total),
    ] {
        condition = conjunction(condition, equal(name(id), num(value)));
    }
    let dep_ini = method("_INI", 0, &[vec![0x70], sum(), b"DEPD".to_vec()].concat());
    let lid_method = method("_LID", 0, &[vec![0xa4], condition].concat());
    prefix.extend(device(
        "LID0",
        &[b"\x08_HID\x0dPNP0C0D\0".to_vec(), dep_ini, lid_method].concat(),
    ));
    table(&prefix)
}
#[test]
fn reviewed_ec_reg_notifies_exact_child_and_peer_defining_scopes_once_before_initializers() {
    for body in [RegBody::Good, RegBody::Alias, RegBody::Missing] {
        let input = reg_scope_fixture(EcProviders::Single, true, body, 0, false);
        let fake = machine();
        let mut reader = Reader::new(&[&input], fake.clone()).unwrap();
        let answer = reader.lid_open();
        assert_eq!(
            answer,
            Ok(Some(sure(true))),
            "{answer:?}: {:?}",
            reader.counts()
        );
        let counts = reader.counts();
        assert_eq!(
            (counts.incomplete, counts.skipped, counts.failed_starts),
            (0, 0, 0)
        );
        assert!(
            fake.0.borrow().asked.is_empty(),
            "notification names/metadata must not perform device I/O"
        );
    }
}
#[test]
fn reviewed_ec_reg_requires_single_binding_but_does_not_penalize_absent_ec_regions() {
    for providers in [
        EcProviders::None,
        EcProviders::Multiple,
        EcProviders::Nested,
    ] {
        let input = reg_scope_fixture(providers, true, RegBody::Good, 0, false);
        let mut reader = Reader::new(&[&input], machine()).unwrap();
        let answer = reader.lid_open().unwrap().unwrap();
        assert!(!answer.started);
        assert!(!answer.value);
        assert!(reader.counts().incomplete > 0);
        assert!(reader.counts().failed_starts > 0);
    }
    for providers in [
        EcProviders::None,
        EcProviders::Single,
        EcProviders::Multiple,
    ] {
        let input = reg_scope_fixture(providers, false, RegBody::Good, 0, false);
        let mut reader = Reader::new(&[&input], machine()).unwrap();
        assert_eq!(reader.lid_open(), Ok(Some(sure(true))));
        assert_eq!(reader.counts().incomplete, 0);
        assert_eq!(reader.counts().failed_starts, 0);
    }
}
#[test]
fn reviewed_ec_reg_second_pass_deduplicates_and_marks_late_controller_ambiguity() {
    let input = reg_scope_fixture(EcProviders::LateSingle, true, RegBody::Good, 0, false);
    let mut reader = Reader::new(&[&input], machine()).unwrap();
    assert_eq!(
        reader.lid_open(),
        Ok(Some(sure(true))),
        "late singleton binds only after root initialization"
    );
    let input = reg_scope_fixture(EcProviders::LateSecond, true, RegBody::Good, 0, false);
    let mut reader = Reader::new(&[&input], machine()).unwrap();
    assert_eq!(
        reader.lid_open(),
        Ok(Some(Answer {
            value: true,
            started: false
        })),
        "earlier once-only notifications do not prove final binding"
    );
    assert!(reader.counts().incomplete > 0);
    assert!(reader.counts().failed_starts > 0);
}
#[test]
fn reviewed_ec_reg_failures_bounds_and_deadlines_never_claim_success() {
    for body in [
        RegBody::Error,
        RegBody::Deadline,
        RegBody::Write,
        RegBody::WrongType,
        RegBody::WrongArity,
    ] {
        let input = reg_scope_fixture(EcProviders::Single, true, body, 0, false);
        let fake = machine();
        let before = fake.0.borrow().controller;
        let mut reader = Reader::new(&[&input], fake.clone()).unwrap();
        let answer = reader.lid_open().unwrap().unwrap();
        assert!(!answer.started);
        assert!(reader.counts().failed_starts > 0);
        assert_eq!(fake.0.borrow().controller, before);
        if matches!(body, RegBody::Write) {
            assert!(reader.counts().refused > 0);
        }
        if matches!(body, RegBody::Deadline) {
            assert!(fake.0.borrow().now >= 500_000_000);
            assert!(fake.0.borrow().now < 5_000_000_000);
        }
    }
    for (extra, bad_range) in [(33, false), (0, true)] {
        let input = reg_scope_fixture(EcProviders::Single, true, RegBody::Good, extra, bad_range);
        let mut reader = Reader::new(&[&input], machine()).unwrap();
        assert!(!reader.lid_open().unwrap().unwrap().started);
        assert!(reader.counts().incomplete > 0);
        assert!(reader.counts().failed_starts > 0);
    }
}

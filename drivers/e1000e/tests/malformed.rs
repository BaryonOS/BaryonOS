//! A card, a driver process and a clock that do everything wrong. No hardware and no emulator.
use e1000e_driver::*;
use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

const POOL: Pool = Pool {
    rings: 0x10_0000,
    receive: 0x10_1000,
    transmit: 0x10_9000,
};
const ADDRESS: [u8; 6] = [2, 0, 0, 0, 0, 7];
const TRANSMIT: usize = 2048;

/// Registers that keep what is written, except for the faults of the card.
#[derive(Default)]
struct Chip {
    words: BTreeMap<u32, u32>,
    writes: Vec<(u32, u32)>,
    gone: bool,
    never_quiet: bool,
    never_reset: bool,
    never_loaded: bool,
    /// A register that ignores writes.
    stuck: Option<u32>,
}
#[derive(Clone, Default)]
struct Bus(Rc<RefCell<Chip>>);
impl Registers for Bus {
    fn read(&self, at: u32) -> u32 {
        assert!(
            at % 4 == 0 && REGISTER_PAGES.contains(&(at & !0xfff)),
            "{at:#x}"
        );
        let chip = self.0.borrow();
        if chip.gone {
            return u32::MAX;
        }
        *chip.words.get(&at).unwrap_or(&0)
    }
    fn write(&mut self, at: u32, value: u32) {
        assert!(
            at % 4 == 0 && REGISTER_PAGES.contains(&(at & !0xfff)),
            "{at:#x}"
        );
        let mut chip = self.0.borrow_mut();
        // The permanent memory and the link chip: EEC, EERD, FLA and MDIC.
        assert!(![0x10, 0x14, 0x1c, 0x20].contains(&at), "{at:#x}");
        chip.writes.push((at, value));
        if chip.stuck == Some(at) {
            return;
        }
        chip.words.insert(at, value);
        if at == 0 {
            let quiet = value & 4 != 0 && !chip.never_quiet;
            let reset = value & 1 << 26 != 0;
            chip.words.insert(8, if quiet { 0 } else { 1 << 19 });
            if reset && !chip.never_reset {
                // Everything that the driver does not set is wrong.
                let loaded = if chip.never_loaded { 0 } else { 1 << 9 };
                chip.words = BTreeMap::from([(0x10, loaded), (0x5400, 0xdead_beef)]);
                chip.words.extend([(0x3840, 0x403), (0x5b00, 0x0680_0200)]);
            }
        }
    }
}
fn ready(bus: &Bus) -> Control<Bus> {
    let mut control = Control::new(bus.clone());
    control.begin_reset(0).unwrap();
    assert_eq!(control.reset(0), Err(Error::Invalid), "not quiet yet");
    assert_eq!(control.quiet(0), Ok(true));
    control.reset(0).unwrap();
    assert_eq!(
        control.reset_acknowledged(1),
        Ok(false),
        "pause after the reset"
    );
    assert_eq!(control.reset_acknowledged(2), Ok(true));
    control
}
fn running(bus: &Bus) -> Control<Bus> {
    let mut control = ready(bus);
    control.start(ADDRESS, POOL).unwrap();
    control
}

#[test]
fn a_start_sets_the_address_and_rings_and_enables_reception_last() {
    let bus = Bus::default();
    let mut control = ready(&bus);
    assert_eq!(
        bus.0.borrow_mut().writes.split_off(0),
        [
            (0xd8, u32::MAX),
            (0, 0x10_004d),
            (0, 0x410_004d),
            (0xd8, u32::MAX)
        ]
    );
    control.start(ADDRESS, POOL).unwrap();
    let mut expected = vec![(0, 0x10_0049), (0x5b00, 0x06c0_0200)];
    expected.extend([0x28, 0x2c, 0x30, 0x170].map(|at| (at, 0)));
    expected.extend([0x5800, 0x5808, 0x5000, 0x5008].map(|at| (at, 0)));
    expected.extend((0x5200..0x5400).step_by(4).map(|at| (at, 0)));
    // Entry 15, for the management firmware, is left alone.
    expected.extend((0x540c..0x547c).step_by(8).map(|at| (at, 0)));
    expected.extend([(0x5400, 2), (0x5404, 1 << 31 | 7 << 8)]);
    expected.extend([(0x2800, 0x10_0000), (0x2804, 0), (0x2808, 256)]);
    expected.extend([(0x2810, 0), (0x2818, 0)]);
    expected.extend([(0x3800, 0x10_0800), (0x3804, 0), (0x3808, 128)]);
    expected.extend([(0x3810, 0), (0x3818, 0)]);
    expected.extend([(0x2828, 0x101_0000), (0x3828, 0x101_0000)]);
    expected.extend([(0x3840, 0x400_0403), (0x0410, 0x00a0_0808)]);
    expected.extend([(0x0400, 0x3_f0fa), (0x0100, 0x0440_8002)]);
    assert_eq!(bus.0.borrow().writes, expected);
    for (status, megabits) in [(0x03, 10), (0x43, 100), (0x83, 1000), (0xc3, 1000)] {
        bus.0.borrow_mut().words.insert(8, status);
        let link = control.link().unwrap();
        assert_eq!(
            link,
            Link {
                up: true,
                full_duplex: true,
                megabits
            }
        );
    }
    bus.0.borrow_mut().words.insert(8, 0x80);
    assert!(!control.link().unwrap().up);
}

#[test]
fn the_driver_process_moves_only_two_tails_within_their_ring() {
    let bus = Bus::default();
    let mut control = ready(&bus);
    assert_eq!(
        control.tail(Ring::Receive, 0),
        Err(Error::Offline),
        "before the start"
    );
    control.start(ADDRESS, POOL).unwrap();
    bus.0.borrow_mut().writes.clear();
    for (ring, register, entries) in [
        (Ring::Receive, 0x2818, RECEIVE_ENTRIES),
        (Ring::Transmit, 0x3818, TRANSMIT_ENTRIES),
    ] {
        control.tail(ring, entries - 1).unwrap();
        for index in [entries, entries + 1, 0x1_0000, u32::MAX] {
            assert_eq!(control.tail(ring, index), Err(Error::Range));
        }
        assert_eq!(
            bus.0.borrow_mut().writes.split_off(0),
            [(register, entries - 1)]
        );
    }
    control.begin_reset(9).unwrap();
    assert_eq!(
        control.tail(Ring::Receive, 0),
        Err(Error::Offline),
        "during a reset"
    );
}

#[test]
fn a_start_refuses_what_the_kernel_must_not_give() {
    for address in [[0; 6], [1, 0, 0, 0, 0, 7], [0xff; 6]] {
        assert_eq!(
            ready(&Bus::default()).start(address, POOL),
            Err(Error::Invalid)
        );
    }
    for pool in [
        Pool { rings: 0, ..POOL },
        Pool {
            rings: POOL.rings + 128,
            ..POOL
        },
        Pool {
            transmit: POOL.rings,
            ..POOL
        },
        Pool {
            transmit: POOL.receive + 7 * 4096,
            ..POOL
        },
        Pool {
            rings: POOL.receive + 4096,
            ..POOL
        },
        Pool {
            receive: !0xfff,
            ..POOL
        },
    ] {
        let bus = Bus::default();
        let mut control = ready(&bus);
        let before = bus.0.borrow().writes.len();
        assert_eq!(control.start(ADDRESS, pool), Err(Error::Range), "{pool:x?}");
        assert_eq!(bus.0.borrow().writes.len(), before);
    }
    let mut control = Control::new(Bus::default());
    assert_eq!(
        control.start(ADDRESS, POOL),
        Err(Error::Invalid),
        "no reset"
    );
}

#[test]
fn a_card_that_keeps_another_address_or_ring_stays_closed() {
    for stuck in [0x5400, 0x5404, 0x2800, 0x2808, 0x3800, 0x3808] {
        let bus = Bus::default();
        let mut control = ready(&bus);
        bus.0.borrow_mut().stuck = Some(stuck);
        assert_eq!(control.start(ADDRESS, POOL), Err(Error::Io), "{stuck:#x}");
        assert!(!bus
            .0
            .borrow()
            .writes
            .iter()
            .any(|w| w.0 == 0x0100 || w.0 == 0x0400));
        assert_eq!(control.begin_reset(9), Err(Error::Io));
        assert_eq!(control.link(), Err(Error::Io));
    }
}

#[test]
fn a_reset_without_an_answer_ends_in_quarantine() {
    let bus = Bus::default();
    bus.0.borrow_mut().never_quiet = true;
    let mut control = Control::new(bus.clone());
    control.begin_reset(50).unwrap();
    assert_eq!(control.begin_reset(50), Err(Error::Pending));
    assert_eq!(control.quiet(149), Ok(false));
    assert_eq!(control.quiet(150), Err(Error::Timeout));
    assert!(
        !bus.0
            .borrow()
            .writes
            .iter()
            .any(|w| w.0 == 0 && w.1 & 1 << 26 != 0),
        "no reset while busy"
    );
    bus.0.borrow_mut().never_quiet = false;
    assert_eq!(control.quiet(151), Err(Error::Timeout));
    assert_eq!(control.reset(151), Err(Error::Timeout));
    assert_eq!(control.begin_reset(151), Err(Error::Timeout));

    for loads in [true, false] {
        let bus = Bus::default();
        bus.0.borrow_mut().never_reset = loads;
        bus.0.borrow_mut().never_loaded = !loads;
        let mut control = Control::new(bus);
        control.begin_reset(0).unwrap();
        control.quiet(0).unwrap();
        control.reset(0).unwrap();
        assert_eq!(control.reset_acknowledged(999), Ok(false));
        // A clock that goes back gives no answer and no end.
        assert_eq!(control.reset_acknowledged(0), Ok(false));
        assert_eq!(control.reset_acknowledged(1_000), Err(Error::Timeout));
    }
}

#[test]
fn a_card_that_is_gone_is_seen_at_every_step() {
    let bus = Bus::default();
    bus.0.borrow_mut().gone = true;
    assert_eq!(
        Control::new(bus.clone()).begin_reset(0),
        Err(Error::Offline)
    );
    bus.0.borrow_mut().gone = false;

    let mut control = Control::new(bus.clone());
    control.begin_reset(0).unwrap();
    bus.0.borrow_mut().gone = true;
    assert_eq!(control.quiet(0), Err(Error::Offline));
    bus.0.borrow_mut().gone = false;

    let mut control = Control::new(bus.clone());
    control.begin_reset(0).unwrap();
    control.quiet(0).unwrap();
    control.reset(0).unwrap();
    bus.0.borrow_mut().gone = true;
    assert_eq!(control.reset_acknowledged(5), Ok(false));
    assert_eq!(control.reset_acknowledged(1_000), Err(Error::Timeout));
    bus.0.borrow_mut().gone = false;

    let mut control = ready(&bus);
    bus.0.borrow_mut().gone = true;
    assert_eq!(control.start(ADDRESS, POOL), Err(Error::Io));
    bus.0.borrow_mut().gone = false;

    let mut control = running(&bus);
    bus.0.borrow_mut().gone = true;
    assert_eq!(control.link(), Err(Error::Offline));
    bus.0.borrow_mut().gone = false;
    assert_eq!(control.link(), Err(Error::Offline), "it stays closed");
}

#[test]
fn the_kernel_checks_a_reported_frame_itself() {
    assert_eq!(received_frame(0, 14), Some(0..14));
    assert_eq!(received_frame(15, 1514), Some(30_720..32_234));
    for (slot, length) in [
        (16, 64),
        (u32::MAX, 64),
        (0, 13),
        (0, 0),
        (0, 1515),
        (0, usize::MAX),
    ] {
        assert_eq!(received_frame(slot, length), None);
    }
}

/// The ring page as the card and the driver share it.
#[derive(Clone)]
struct Shared(Rc<RefCell<Memory>>);
struct Memory {
    words: [u32; 1024],
    tails: Vec<(Ring, u32)>,
    cleared: Vec<Range<usize>>,
    refuse: Option<Error>,
    /// Loads (L), stores (S), barriers (B) and tails (T), each run of one kind as one letter.
    order: RefCell<String>,
}
impl Memory {
    fn note(&self, kind: char) {
        let mut order = self.order.borrow_mut();
        if kind == 'B' || !order.ends_with(kind) {
            order.push(kind);
        }
    }
}
impl Card for Shared {
    fn load(&self, offset: usize) -> u32 {
        assert_eq!(offset % 4, 0);
        self.0.borrow().note('L');
        self.0.borrow().words[offset / 4]
    }
    fn store(&mut self, offset: usize, value: u32) {
        assert_eq!(offset % 4, 0);
        self.0.borrow().note('S');
        self.0.borrow_mut().words[offset / 4] = value;
    }
    fn clear(&mut self, bytes: Range<usize>) {
        assert!(bytes.end <= BUFFER_BYTES);
        self.0.borrow_mut().cleared.push(bytes);
    }
    fn barrier(&self) {
        self.0.borrow().note('B');
    }
    fn tail(&mut self, ring: Ring, index: u32) -> Result<(), Error> {
        let mut memory = self.0.borrow_mut();
        memory.note('T');
        memory.tails.push((ring, index));
        memory.refuse.map_or(Ok(()), Err)
    }
}
impl Shared {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(Memory {
            words: [u32::MAX; 1024],
            tails: vec![],
            cleared: vec![],
            refuse: None,
            order: RefCell::default(),
        })))
    }
    fn write(&self, at: usize, value: u32) {
        self.0.borrow_mut().words[at / 4] = value;
    }
    /// The card fills a receive descriptor.
    fn fill(&self, slot: u32, length: u32, status: u32) {
        self.write(slot as usize * 16 + 8, length);
        self.write(slot as usize * 16 + 12, status);
    }
    fn words(&self, at: usize) -> [u32; 4] {
        self.0.borrow().words[at / 4..at / 4 + 4]
            .try_into()
            .unwrap()
    }
    fn tails(&self) -> Vec<(Ring, u32)> {
        std::mem::take(&mut self.0.borrow_mut().tails)
    }
}
fn rings() -> (Rings<Shared>, Shared) {
    let shared = Shared::new();
    (Rings::start(shared.clone(), POOL).unwrap(), shared)
}

/// The card sees a descriptor whole before the tail that gives it away, and the driver reads a
/// length or reuses a buffer only after the status.
#[test]
fn memory_is_ordered_around_each_hand_over() {
    let (mut rings, shared) = rings();
    let order = || shared.0.borrow().order.take();
    assert_eq!(order(), "SBT");
    shared.fill(0, 60, 3);
    rings.received().unwrap().unwrap();
    assert_eq!(order(), "LBL");
    rings.release().unwrap();
    assert_eq!(order(), "SBT");
    rings.send(60, 0, 5).unwrap();
    assert_eq!(order(), "SBT");
    shared.write(TRANSMIT + 12, 1);
    assert_eq!(rings.sent(0), Ok(true));
    assert_eq!(order(), "LB");
}

#[test]
fn a_start_overwrites_what_another_driver_left() {
    let (mut rings, shared) = rings();
    for slot in 0..16 {
        let address = 0x10_1000 + slot * 2048;
        assert_eq!(shared.words(slot as usize * 16), [address, 0, 0, 0]);
    }
    for entry in 0..8 {
        assert_eq!(shared.words(TRANSMIT + entry * 16), [0; 4]);
    }
    assert_eq!(shared.tails(), [(Ring::Receive, 15)]);
    assert_eq!(rings.received(), Ok(None));
    assert_eq!(rings.release(), Err(Error::Invalid));
    assert_eq!(rings.sent(0), Err(Error::Invalid));
    assert!(Rings::start(Shared::new(), Pool { rings: 1, ..POOL }).is_err());
}

#[test]
fn frames_arrive_in_order_past_the_end_of_the_ring() {
    let (mut rings, shared) = rings();
    shared.tails();
    for n in 0..40u32 {
        let slot = n % 16;
        // The next one being done first changes nothing.
        shared.fill((slot + 1) % 16, 99, 3);
        assert_eq!(rings.received(), Ok(None));
        shared.fill((slot + 1) % 16, 0, 0);
        let length = if n % 2 == 0 { 14 } else { 1514 };
        shared.fill(slot, length, 3);
        let frame = Some(Received {
            slot,
            length: length as usize,
        });
        assert_eq!(rings.received(), Ok(frame));
        // The card changes its mind: the length that was checked stays.
        shared.fill(slot, 0xffff, 0xffff_ffff);
        assert_eq!(rings.received(), Ok(frame));
        rings.release().unwrap();
        assert_eq!(
            shared.words(slot as usize * 16),
            [0x10_1000 + slot * 2048, 0, 0, 0]
        );
        assert_eq!(shared.tails(), [(Ring::Receive, slot)]);
    }
    assert_eq!(rings.dropped(), 0);
}

#[test]
fn a_bad_frame_is_dropped_and_an_impossible_one_closes() {
    for (length, status) in [
        (0, 3),
        (13, 3),
        (1515, 3),
        (2048, 3),
        (64, 3 | 1 << 8),
        (64, 3 | 1 << 15),
        (64, 3 | 0xff << 8),
    ] {
        let (mut rings, shared) = rings();
        shared.fill(0, length, status);
        shared.fill(1, 60, 3);
        assert_eq!(
            rings.received(),
            Ok(Some(Received {
                slot: 1,
                length: 60
            }))
        );
        assert_eq!(rings.dropped(), 1);
    }
    for (length, status) in [(64, 1), (2049, 3), (0xffff, 3), (0xffff, 1)] {
        let (mut rings, shared) = rings();
        shared.fill(0, length, status);
        assert_eq!(rings.received(), Err(Error::Protocol));
        shared.fill(0, 60, 3);
        assert_eq!(rings.received(), Err(Error::Protocol), "it stays closed");
        assert_eq!(rings.send(60, 0, 1), Err(Error::Protocol));
    }
}

#[test]
fn a_flood_of_bad_frames_ends_after_one_ring() {
    struct Flood(Shared);
    impl Card for Flood {
        fn load(&self, offset: usize) -> u32 {
            if offset % 16 == 12 {
                3 | 1 << 8
            } else {
                64
            }
        }
        fn store(&mut self, offset: usize, value: u32) {
            self.0.store(offset, value);
        }
        fn clear(&mut self, _: Range<usize>) {}
        fn barrier(&self) {}
        fn tail(&mut self, _: Ring, _: u32) -> Result<(), Error> {
            Ok(())
        }
    }
    let mut rings = Rings::start(Flood(Shared::new()), POOL).unwrap();
    assert_eq!(rings.received(), Ok(None));
    assert_eq!(rings.dropped(), 16);
}

#[test]
fn one_frame_is_sent_at_a_time_and_a_late_one_closes() {
    let (mut rings, shared) = rings();
    shared.tails();
    for length in [0, 13, 1515, usize::MAX] {
        assert_eq!(rings.send(length, 0, 5), Err(Error::Range));
    }
    assert_eq!(rings.send(60, u64::MAX, 1), Err(Error::Range));
    for n in 0..20usize {
        let at = TRANSMIT + n % 8 * 16;
        let length = [14, 59, 60, 1514][n % 4];
        rings.send(length, 10, 5).unwrap();
        assert_eq!(rings.send(60, 10, 5), Err(Error::Busy));
        let word = 0x0b00_0000 | length.max(60) as u32;
        assert_eq!(shared.words(at), [0x10_9000, 0, word, 0]);
        assert_eq!(shared.tails(), [(Ring::Transmit, (n as u32 + 1) % 8)]);
        let cleared = std::mem::take(&mut shared.0.borrow_mut().cleared);
        assert_eq!(cleared.len(), usize::from(length < 60));
        assert!(cleared.iter().all(|bytes| *bytes == (length..60)));
        // Done in another entry is not done in this one.
        shared.write(TRANSMIT + (n + 1) % 8 * 16 + 12, 1);
        assert_eq!(rings.sent(14), Ok(false));
        // Done wins over the limit.
        shared.write(at + 12, 1);
        assert_eq!(rings.sent(99), Ok(true));
        assert_eq!(rings.sent(99), Err(Error::Invalid));
    }
    rings.send(60, 10, 5).unwrap();
    assert_eq!(rings.sent(15), Err(Error::Timeout));
    shared.write(TRANSMIT + 4 * 16 + 12, 1);
    assert_eq!(rings.sent(15), Err(Error::Timeout));
    assert_eq!(rings.send(60, 20, 5), Err(Error::Timeout));
}

#[test]
fn a_kernel_that_refuses_closes_the_rings() {
    let (mut sending, shared) = rings();
    shared.0.borrow_mut().refuse = Some(Error::Offline);
    assert_eq!(sending.send(60, 0, 5), Err(Error::Offline));
    shared.0.borrow_mut().refuse = None;
    assert_eq!(sending.sent(0), Err(Error::Offline));

    let (mut receiving, shared) = rings();
    shared.fill(0, 60, 3);
    receiving.received().unwrap().unwrap();
    shared.0.borrow_mut().refuse = Some(Error::Offline);
    assert_eq!(receiving.release(), Err(Error::Offline));
    assert_eq!(receiving.received(), Err(Error::Offline));
}

/// Random words in the ring page after every step: no panic, no frame outside the limits, and a
/// closed half stays closed.
#[test]
fn random_memory_never_gives_an_impossible_frame() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u32
    };
    let (mut frames, mut closings) = (0, 0);
    for _ in 0..2_000 {
        let (mut rings, shared) = rings();
        let mut closed = None;
        for now in 0..50 {
            for _ in 0..8 {
                // Half of the values look like something that the card could write.
                let value = match random() % 4 {
                    0 => 3,
                    1 => random() % 2_100,
                    _ => random(),
                };
                shared.write((random() % 1024 * 4) as usize, value);
                shared.fill(random() % 16, random() % 1_600, value);
            }
            let result = match random() % 4 {
                0 => rings.send((random() % 1_600) as usize, now, 3),
                1 => rings.sent(now).map(|_| ()),
                2 => rings.release(),
                _ => rings.received().map(|frame| {
                    if let Some(frame) = frame {
                        assert!(received_frame(frame.slot, frame.length).is_some());
                        frames += 1;
                    }
                }),
            };
            if let Some(error) = closed {
                assert_eq!(result, Err(error));
            } else if let Err(error @ (Error::Protocol | Error::Timeout)) = result {
                closed = Some(error);
                closings += 1;
            }
            for (ring, index) in shared.tails() {
                assert!(index < if ring == Ring::Receive { 16 } else { 8 });
            }
        }
    }
    assert!(frames > 1_000 && closings > 1_000, "{frames} {closings}");
}

//! A card, a caller and a clock that do everything wrong. No hardware and no emulator.
use e1000e_driver::*;
use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

const POOL: Pool = Pool {
    rings: 0x1_0010_0000,
    receive: 0x2_0010_1000,
    transmit: 0x3_0010_9000,
};
const ADDRESS: [u8; 6] = [2, 0, 0, 0, 0, 7];
const TRANSMIT: usize = 2048;

/// Registers and memory that keep what is written, except for the faults of the card.
struct Chip {
    words: BTreeMap<u32, u32>,
    writes: Vec<(u32, u32)>,
    ring: [u32; 1024],
    cleared: Vec<Range<usize>>,
    /// A reset was asked and the pause after it did not come yet.
    pause: bool,
    /// The cable changes between two reads: what STATUS is after its next read.
    next_status: Option<u32>,
    /// Loads (L), stores (S), barriers (B) and tails (T), each run of one kind as one letter.
    order: String,
    gone: bool,
    never_quiet: bool,
    never_reset: bool,
    never_loaded: bool,
    /// A register that ignores writes.
    stuck: Option<u32>,
}
impl Chip {
    fn note(&mut self, kind: char) {
        if kind == 'B' || !self.order.ends_with(kind) {
            self.order.push(kind);
        }
    }
}
#[derive(Clone)]
struct Bus(Rc<RefCell<Chip>>);
impl Default for Bus {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Chip {
            words: BTreeMap::new(),
            writes: vec![],
            ring: [u32::MAX; 1024],
            cleared: vec![],
            pause: false,
            next_status: None,
            order: String::new(),
            gone: false,
            never_quiet: false,
            never_reset: false,
            never_loaded: false,
            stuck: None,
        })))
    }
}
impl Hardware for Bus {
    fn read(&self, at: u32) -> u32 {
        assert!(
            at % 4 == 0 && REGISTER_PAGES.contains(&(at & !0xfff)),
            "{at:#x}"
        );
        let mut chip = self.0.borrow_mut();
        assert!(!chip.pause, "access without the pause after a reset");
        if chip.gone {
            return u32::MAX;
        }
        let value = *chip.words.get(&at).unwrap_or(&0);
        if at == 8 {
            if let Some(status) = chip.next_status.take() {
                chip.words.extend([(8, status), (0xc0, 1 << 2)]);
            }
        }
        if at == 0xc0 {
            // A read clears the causes.
            chip.words.insert(at, 0);
        }
        value
    }
    fn write(&mut self, at: u32, value: u32) {
        assert!(
            at % 4 == 0 && REGISTER_PAGES.contains(&(at & !0xfff)),
            "{at:#x}"
        );
        let mut chip = self.0.borrow_mut();
        // The permanent memory and the link chip: EEC, EERD, FLA and MDIC.
        assert!(![0x10, 0x14, 0x1c, 0x20].contains(&at), "{at:#x}");
        if [0x2818, 0x3818].contains(&at) {
            chip.note('T');
        }
        chip.writes.push((at, value));
        if chip.stuck == Some(at) {
            return;
        }
        chip.words.insert(at, value);
        if at == 0 {
            let quiet = value & 4 != 0 && !chip.never_quiet;
            let reset = value & 1 << 26 != 0;
            chip.pause = reset;
            chip.words.insert(8, if quiet { 0 } else { 1 << 19 });
            if reset && !chip.never_reset {
                // Everything that the driver does not set is wrong.
                let loaded = if chip.never_loaded { 0 } else { 1 << 9 };
                chip.words = BTreeMap::from([(0x10, loaded), (0x5400, 0xdead_beef)]);
                chip.words.extend([(0x3840, 0x403), (0x5b00, 0x0680_0200)]);
            }
        }
    }
    fn load(&self, offset: usize) -> u32 {
        assert_eq!(offset % 4, 0);
        self.0.borrow_mut().note('L');
        self.0.borrow().ring[offset / 4]
    }
    fn store(&mut self, offset: usize, value: u32) {
        assert_eq!(offset % 4, 0);
        self.0.borrow_mut().note('S');
        self.0.borrow_mut().ring[offset / 4] = value;
    }
    fn clear(&mut self, bytes: Range<usize>) {
        assert!(bytes.end <= BUFFER_BYTES);
        self.0.borrow_mut().cleared.push(bytes);
    }
    fn barrier(&self) {
        self.0.borrow_mut().note('B');
    }
    fn pause(&self) {
        self.0.borrow_mut().pause = false;
    }
}
impl Bus {
    fn set(&self, at: usize, value: u32) {
        self.0.borrow_mut().ring[at / 4] = value;
    }
    /// The card fills a receive descriptor.
    fn fill(&self, slot: u32, length: u32, status: u32) {
        self.set(slot as usize * 16 + 8, length);
        self.set(slot as usize * 16 + 12, status);
    }
    fn descriptor(&self, at: usize) -> [u32; 4] {
        self.0.borrow().ring[at / 4..at / 4 + 4].try_into().unwrap()
    }
    /// The register writes since the last call.
    fn writes(&self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.0.borrow_mut().writes)
    }
    /// The cable as it is now, and whether that changed.
    fn cable(&self, up: bool, changed: bool) {
        let mut chip = self.0.borrow_mut();
        chip.words.insert(8, 0x81 | u32::from(up) << 1);
        if changed {
            chip.words.insert(0xc0, 1 << 2);
        }
    }
}
fn new(bus: &Bus) -> Card<Bus> {
    Card::new(bus.clone(), POOL).unwrap()
}
fn ready(bus: &Bus) -> Card<Bus> {
    let mut card = new(bus);
    card.begin_reset(0).unwrap();
    assert_eq!(card.reset(0), Err(Error::Invalid), "not quiet yet");
    assert_eq!(card.quiet(0), Ok(true));
    card.reset(0).unwrap();
    assert_eq!(card.reset_acknowledged(0), Ok(true));
    card
}
fn running(bus: &Bus) -> Card<Bus> {
    let mut card = ready(bus);
    card.start(ADDRESS).unwrap();
    assert_eq!(card.send(60, 0, 5), Err(Error::Invalid), "not open yet");
    card.open().unwrap();
    bus.cable(true, true);
    assert!(!card.link().unwrap().up, "it just changed");
    assert!(card.link().unwrap().up);
    bus.writes();
    bus.0.borrow_mut().order.clear();
    card
}

#[test]
fn a_start_sets_the_address_and_rings_and_enables_reception_last() {
    let bus = Bus::default();
    let mut card = ready(&bus);
    assert_eq!(
        bus.writes(),
        [
            (0xd8, u32::MAX),
            (0x400, 0x3_f0f8),
            (0, 0x10_004d),
            (0, 0x410_004d),
            (0xd8, u32::MAX)
        ]
    );
    card.start(ADDRESS).unwrap();
    let mut expected = vec![(0, 0x10_0049), (0x5b00, 0x06c0_0200)];
    expected.extend([0x28, 0x2c, 0x30, 0x170].map(|at| (at, 0)));
    expected.extend([0x5800, 0x5808, 0x5000, 0x5008].map(|at| (at, 0)));
    expected.extend((0x5200..0x5400).step_by(4).map(|at| (at, 0)));
    // Entry 15, for the management firmware, is left alone.
    expected.extend((0x540c..0x547c).step_by(8).map(|at| (at, 0)));
    expected.extend([(0x5400, 2), (0x5404, 1 << 31 | 7 << 8)]);
    expected.extend([(0x2800, 0x10_0000), (0x2804, 1), (0x2808, 256)]);
    expected.extend([(0x2810, 0), (0x2818, 0)]);
    expected.extend([(0x3800, 0x10_0800), (0x3804, 1), (0x3808, 128)]);
    expected.extend([(0x3810, 0), (0x3818, 0)]);
    expected.extend([(0x2828, 0x101_0000), (0x3828, 0x101_0000)]);
    expected.extend([(0x3840, 0x400_0403), (0x0410, 0x00a0_0808)]);
    expected.extend([(0x0400, 0x3_f0fa), (0x0100, 0x0440_8002)]);
    assert_eq!(bus.writes(), expected);
    assert_eq!(card.link(), Err(Error::Invalid), "not open yet");
    card.open().unwrap();
    assert_eq!(bus.writes(), [(0x2818, 15)]);
    assert_eq!(card.open(), Err(Error::Invalid));
    for (status, megabits) in [(0x03, 10), (0x43, 100), (0x83, 1000), (0xc3, 1000)] {
        bus.0.borrow_mut().words.insert(8, status);
        let link = card.link().unwrap();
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
    assert_eq!(card.link(), Err(Error::Offline), "lost");
}

#[test]
fn a_start_refuses_what_the_kernel_must_not_give() {
    for address in [[0; 6], [1, 0, 0, 0, 0, 7], [0xff; 6]] {
        assert_eq!(ready(&Bus::default()).start(address), Err(Error::Invalid));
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
        assert!(
            matches!(Card::new(Bus::default(), pool), Err(Error::Range)),
            "{pool:x?}"
        );
    }
    let mut card = new(&Bus::default());
    assert_eq!(card.start(ADDRESS), Err(Error::Invalid), "no reset");
}

#[test]
fn a_card_that_keeps_another_address_or_ring_stays_closed() {
    for stuck in [0x5400, 0x5404, 0x2800, 0x2808, 0x3800, 0x3808] {
        let bus = Bus::default();
        let mut card = ready(&bus);
        bus.0.borrow_mut().stuck = Some(stuck);
        assert_eq!(card.start(ADDRESS), Err(Error::Io), "{stuck:#x}");
        assert!(!bus
            .0
            .borrow()
            .writes
            .iter()
            .any(|w| [0x100, 0x400].contains(&w.0) && w.1 & 2 != 0));
        assert_eq!(card.begin_reset(9), Err(Error::Io));
        assert_eq!(card.link(), Err(Error::Io));
    }
}

#[test]
fn a_reset_without_an_answer_ends_in_quarantine() {
    let bus = Bus::default();
    bus.0.borrow_mut().never_quiet = true;
    let mut card = new(&bus);
    card.begin_reset(50).unwrap();
    assert_eq!(card.begin_reset(50), Err(Error::Pending));
    assert_eq!(card.quiet(149), Ok(false));
    assert_eq!(card.quiet(150), Err(Error::Timeout));
    assert!(
        !bus.0
            .borrow()
            .writes
            .iter()
            .any(|w| w.0 == 0 && w.1 & 1 << 26 != 0),
        "no reset while busy"
    );
    bus.0.borrow_mut().never_quiet = false;
    assert_eq!(card.quiet(151), Err(Error::Timeout));
    assert_eq!(card.reset(151), Err(Error::Timeout));
    assert_eq!(card.begin_reset(151), Err(Error::Timeout));

    for loads in [true, false] {
        let bus = Bus::default();
        bus.0.borrow_mut().never_reset = loads;
        bus.0.borrow_mut().never_loaded = !loads;
        let mut card = new(&bus);
        card.begin_reset(0).unwrap();
        card.quiet(0).unwrap();
        card.reset(0).unwrap();
        assert_eq!(card.reset_acknowledged(999), Ok(false));
        // A clock that goes back gives no answer and no end.
        assert_eq!(card.reset_acknowledged(0), Ok(false));
        assert_eq!(card.reset_acknowledged(1_000), Err(Error::Timeout));
    }
}

#[test]
fn a_card_that_is_gone_is_seen_at_every_step() {
    let bus = Bus::default();
    bus.0.borrow_mut().gone = true;
    assert_eq!(new(&bus).begin_reset(0), Err(Error::Offline));
    bus.0.borrow_mut().gone = false;

    let mut card = new(&bus);
    card.begin_reset(0).unwrap();
    bus.0.borrow_mut().gone = true;
    assert_eq!(card.quiet(0), Err(Error::Offline));
    bus.0.borrow_mut().gone = false;

    let mut card = new(&bus);
    card.begin_reset(0).unwrap();
    card.quiet(0).unwrap();
    card.reset(0).unwrap();
    bus.0.borrow_mut().gone = true;
    assert_eq!(card.reset_acknowledged(5), Ok(false));
    assert_eq!(card.reset_acknowledged(1_000), Err(Error::Timeout));
    bus.0.borrow_mut().gone = false;

    let mut card = ready(&bus);
    bus.0.borrow_mut().gone = true;
    assert_eq!(card.start(ADDRESS), Err(Error::Io));
    bus.0.borrow_mut().gone = false;

    let mut card = running(&bus);
    bus.0.borrow_mut().gone = true;
    assert_eq!(card.link(), Err(Error::Offline));
    bus.0.borrow_mut().gone = false;
    assert_eq!(card.link(), Err(Error::Offline), "it stays closed");
}

/// The card sees a descriptor whole before the tail that gives it away, and a length is read or a
/// buffer reused only after the status.
#[test]
fn memory_is_ordered_around_each_hand_over() {
    let bus = Bus::default();
    let order = || std::mem::take(&mut bus.0.borrow_mut().order);
    let mut card = ready(&bus);
    order();
    card.start(ADDRESS).unwrap();
    card.open().unwrap();
    // The start writes both tails once as zero, before the card is turned on.
    assert_eq!(order(), "STBT");
    let mut card = running(&bus);
    bus.fill(0, 60, 3);
    card.received().unwrap().unwrap();
    assert_eq!(order(), "LBL");
    card.release().unwrap();
    assert_eq!(order(), "SBT");
    card.send(60, 0, 5).unwrap();
    assert_eq!(order(), "SBT");
    bus.set(TRANSMIT + 12, 1);
    assert_eq!(card.sent(0), Ok(true));
    assert_eq!(order(), "LB");
}

#[test]
fn a_start_overwrites_what_was_left() {
    let bus = Bus::default();
    let mut card = running(&bus);
    for round in 0..2 {
        for slot in 0..16 {
            let address = 0x10_1000 + slot * 2048;
            assert_eq!(bus.descriptor(slot as usize * 16), [address, 2, 0, 0]);
        }
        for entry in 0..8 {
            assert_eq!(bus.descriptor(TRANSMIT + entry * 16), [0; 4]);
        }
        assert_eq!(card.received(), Ok(None), "round {round}");
        assert_eq!(card.release(), Err(Error::Invalid));
        assert_eq!(card.sent(0), Err(Error::Invalid));
        // A frame held and one under way are gone after a reset.
        bus.fill(0, 60, 3);
        card.received().unwrap().unwrap();
        card.release().unwrap();
        bus.fill(1, 60, 3);
        card.received().unwrap().unwrap();
        bus.cable(true, false);
        card.send(60, 0, 5).unwrap();
        card.begin_reset(0).unwrap();
        assert_eq!(card.received(), Err(Error::Invalid), "during a reset");
        card.quiet(0).unwrap();
        card.reset(0).unwrap();
        assert!(card.reset_acknowledged(2).unwrap());
        card.start(ADDRESS).unwrap();
        card.open().unwrap();
    }
}

#[test]
fn frames_arrive_in_order_past_the_end_of_the_ring() {
    let bus = Bus::default();
    let mut card = running(&bus);
    for n in 0..40u32 {
        let slot = n % 16;
        // The next one being done first changes nothing.
        bus.fill((slot + 1) % 16, 99, 3);
        assert_eq!(card.received(), Ok(None));
        bus.fill((slot + 1) % 16, 0, 0);
        let length = if n % 2 == 0 { 14 } else { 1514 };
        bus.fill(slot, length, 3);
        let start = slot as usize * 2048;
        let frame = Some(start..start + length as usize);
        assert_eq!(card.received(), Ok(frame.clone()));
        // The card changes its mind: the length that was checked stays.
        bus.fill(slot, 0xffff, 0xffff_ffff);
        assert_eq!(card.received(), Ok(frame));
        card.release().unwrap();
        let address = 0x10_1000 + slot * 2048;
        assert_eq!(bus.descriptor(slot as usize * 16), [address, 2, 0, 0]);
        assert_eq!(bus.writes(), [(0x2818, slot)]);
        // The same buffer twice: refused, and nothing is written.
        let before = bus.0.borrow().ring;
        assert_eq!(card.release(), Err(Error::Invalid));
        assert_eq!(bus.writes(), []);
        assert_eq!(bus.0.borrow().ring, before);
    }
    assert_eq!(card.dropped(), 0);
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
        let bus = Bus::default();
        let mut card = running(&bus);
        bus.fill(0, length, status);
        bus.fill(1, 60, 3);
        // One descriptor for each call, so a flood costs the caller a fixed amount of work.
        assert_eq!(card.received(), Ok(None));
        assert_eq!(card.dropped(), 1);
        assert_eq!(bus.writes(), [(0x2818, 0)]);
        assert_eq!(card.received(), Ok(Some(2048..2108)));
        assert_eq!(card.dropped(), 1);
    }
    for (length, status) in [(64, 1), (2049, 3), (0xffff, 3), (0xffff, 1)] {
        let bus = Bus::default();
        let mut card = running(&bus);
        bus.fill(0, length, status);
        assert_eq!(card.received(), Err(Error::Protocol));
        bus.fill(0, 60, 3);
        assert_eq!(card.received(), Err(Error::Protocol), "it stays closed");
        assert_eq!(card.send(60, 0, 1), Err(Error::Protocol));
        assert_eq!(card.link(), Err(Error::Protocol));
        card.begin_reset(0).unwrap();
    }
}

#[test]
fn one_frame_is_sent_at_a_time_and_a_late_one_closes() {
    let bus = Bus::default();
    let mut card = running(&bus);
    for length in [0, 13, 1515, usize::MAX] {
        assert_eq!(card.send(length, 0, 5), Err(Error::Range));
    }
    assert_eq!(card.send(60, u64::MAX, 1), Err(Error::Range));
    assert_eq!(bus.writes(), []);
    for n in 0..20usize {
        let at = TRANSMIT + n % 8 * 16;
        let length = [14, 59, 60, 1514][n % 4];
        assert!(card.can_send());
        card.send(length, 10, 5).unwrap();
        assert!(!card.can_send());
        assert_eq!(card.send(60, 10, 5), Err(Error::Busy));
        let word = 0x0b00_0000 | length.max(60) as u32;
        assert_eq!(bus.descriptor(at), [0x10_9000, 3, word, 0]);
        assert_eq!(bus.writes(), [(0x3818, (n as u32 + 1) % 8)]);
        let cleared = std::mem::take(&mut bus.0.borrow_mut().cleared);
        assert_eq!(cleared.len(), usize::from(length < 60));
        assert!(cleared.iter().all(|bytes| *bytes == (length..60)));
        // Done in another entry is not done in this one.
        bus.set(TRANSMIT + (n + 1) % 8 * 16 + 12, 1);
        assert_eq!(card.sent(14), Ok(false));
        // Done wins over the limit.
        bus.set(at + 12, 1);
        assert_eq!(card.sent(99), Ok(true));
        assert_eq!(card.sent(99), Err(Error::Invalid));
    }
    card.send(60, 10, 5).unwrap();
    assert_eq!(card.sent(15), Err(Error::Timeout));
    bus.set(TRANSMIT + 4 * 16 + 12, 1);
    assert_eq!(card.sent(15), Err(Error::Timeout));
    assert_eq!(card.send(60, 20, 5), Err(Error::Timeout));
    assert!(!card.can_send());
}

#[test]
fn a_lost_link_closes_the_card_however_short_it_was() {
    // Down now, down and up again in between, and both.
    for (up, changed) in [(false, true), (true, true), (false, false)] {
        for step in 0..3 {
            let bus = Bus::default();
            let mut card = running(&bus);
            if step == 2 {
                card.send(60, 0, 5).unwrap();
                bus.set(TRANSMIT + 12, 1);
                bus.writes();
            }
            bus.cable(up, changed);
            let result = match step {
                0 => card.link().map(|_| ()),
                1 => card.send(60, 0, 5),
                _ => card.sent(0).map(|_| ()),
            };
            assert_eq!(result, Err(Error::Offline), "{up} {changed} {step}");
            assert_eq!(
                bus.writes(),
                [(0x400, 0x3_f0f8)],
                "the transmitter goes off"
            );
            bus.cable(true, false);
            assert_eq!(card.link(), Err(Error::Offline), "it stays closed");
            card.begin_reset(0).unwrap();
        }
    }
    // Before the first link nothing is lost, and nothing is sent.
    let bus = Bus::default();
    let mut card = ready(&bus);
    card.start(ADDRESS).unwrap();
    card.open().unwrap();
    bus.writes();
    for (up, changed) in [(false, false), (false, true), (true, true)] {
        bus.cable(up, changed);
        assert_eq!(card.send(60, 0, 5), Err(Error::Offline));
        assert!(card.can_send());
    }
    assert_eq!(bus.writes(), []);
    card.send(60, 0, 5).unwrap();

    // A change between the two reads: a new link is no loss, a loss is seen at once.
    let mut card = running(&bus);
    card.begin_reset(0).unwrap();
    card.quiet(0).unwrap();
    card.reset(0).unwrap();
    card.reset_acknowledged(0).unwrap();
    card.start(ADDRESS).unwrap();
    card.open().unwrap();
    bus.cable(false, false);
    bus.0.borrow_mut().next_status = Some(0x83);
    assert!(!card.link().unwrap().up);
    assert!(card.link().unwrap().up);
    assert!(card.link().unwrap().up);
    bus.0.borrow_mut().next_status = Some(0x81);
    assert_eq!(card.link(), Err(Error::Offline));
}

/// Random words in the ring page and the registers after every step: no panic, no frame outside
/// the limits, no tail outside its ring, and a closed card stays closed.
#[test]
fn random_memory_never_gives_an_impossible_frame() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u32
    };
    let (mut frames, mut closings, mut losses) = (0, 0, 0);
    for _ in 0..2_000 {
        let bus = Bus::default();
        let mut card = running(&bus);
        let mut closed = None;
        for now in 0..50 {
            for _ in 0..8 {
                // Half of the values look like something that the card could write.
                let value = match random() % 4 {
                    0 => 3,
                    1 => random() % 2_100,
                    _ => random(),
                };
                bus.set((random() % 1024 * 4) as usize, value);
                bus.fill(random() % 16, random() % 1_600, value);
            }
            if random() % 64 == 0 {
                let (causes, status) = (random(), random());
                let mut chip = bus.0.borrow_mut();
                chip.words.extend([(0xc0, causes), (8, status)]);
            }
            let result = match random() % 4 {
                0 => card.send((random() % 1_600) as usize, now, 3),
                1 => card.sent(now).map(|_| ()),
                2 => card.release(),
                _ => card.received().map(|frame| {
                    if let Some(frame) = frame {
                        assert!(frame.start % 2048 == 0 && frame.end <= 8 * 4096);
                        assert!((14..=1514).contains(&frame.len()));
                        frames += 1;
                    }
                }),
            };
            if let Some(error) = closed {
                assert_eq!(result, Err(error));
            } else if let Err(error @ (Error::Protocol | Error::Timeout | Error::Offline)) = result
            {
                closed = Some(error);
                closings += 1;
                losses += u32::from(error == Error::Offline);
            }
            for (register, value) in bus.writes() {
                let entries = [(0x2818, 16), (0x3818, 8), (0x400, 0x3_f0f9)];
                assert!(entries.iter().any(|&(at, n)| register == at && value < n));
            }
        }
    }
    assert!(
        frames > 1_000 && closings > 1_000 && losses > 100,
        "{frames} {closings} {losses}"
    );
}

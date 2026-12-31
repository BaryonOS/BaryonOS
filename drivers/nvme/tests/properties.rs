//! Random requests, faults and power cuts, and a controller that answers anything.
#![cfg(not(feature = "look-only"))]
mod model;

use model::{check_command, Controller, Fault, Host};
use nvme_driver::{Access, Completion, Device, Error, Operation, Page, DMA_PAGES, PAGE_BYTES};
use std::cell::Cell;

/// xorshift64*: repeatable without a dependency.
struct Random(Cell<u64>);
impl Random {
    fn new(seed: u64) -> Self {
        Self(Cell::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1))
    }
    fn next(&self) -> u64 {
        let mut x = self.0.get();
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0.set(x);
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&self, limit: u64) -> u64 {
        (self.next() >> 32) % limit
    }
}

const SECTORS: u64 = 64;

/// What a sector may hold: `stored` or a later write. The last entry of `later` is
/// certain only if no result since then was in doubt.
#[derive(Clone, Default)]
struct Expected {
    stored: Vec<u8>,
    later: Vec<u8>,
    doubt: bool,
}
impl Expected {
    fn allows(&self, value: u8) -> bool {
        self.stored.contains(&value) || self.later.contains(&value)
    }
}

fn start(host: &Host) -> Device<Host> {
    let mut device = Device::start(host.clone(), 0).unwrap_or_else(|e| panic!("{e:?}"));
    assert!((0..100).any(|now| device.poll_start(now).unwrap()));
    device
}

/// After a power cut at any moment, every sector holds what the last successful flush
/// covered, or something written later. Before it, a read returns the last write.
#[test]
fn a_successful_flush_survives_every_power_cut() {
    let faults = [
        Fault::Silent,
        Fault::Lost,
        Fault::Double,
        Fault::WrongIdentifier,
        Fault::WrongQueue,
        Fault::WrongHead,
        Fault::WrongPhase,
        Fault::Swapped,
        Fault::Status(0x280),
        Fault::Status(0x006),
        Fault::Fatal,
        Fault::SelfReset,
    ];
    let (mut unknown, mut cuts, mut flushes) = (0, 0, 0);
    for seed in 0..400 {
        let random = Random::new(seed);
        let shift = if seed % 2 == 0 { 9 } else { 12 };
        let blocks = 1 << (shift - 9);
        let mut controller = Controller::new(shift, SECTORS / blocks);
        if seed % 5 == 0 {
            controller.controller[525] = 0;
            controller.volatile = false;
        }
        let host = Host::new(controller);
        let mut device = start(&host);
        let new = Expected {
            stored: vec![0],
            ..Expected::default()
        };
        let mut expected = vec![new; SECTORS as usize];
        for step in 0..120u64 {
            if random.below(12) == 0 {
                let mut state = host.0.borrow_mut();
                state.fault = Some(faults[random.below(faults.len() as u64) as usize]);
                // Also in the middle of a request that takes several commands.
                state.good_before_fault = random.below(4) as u32;
            }
            let count = 1 + random.below(8);
            let sector = random.below(SECTORS - count + 1);
            let value = step as u8 + 1;
            let length = count * 512;
            let operation = match random.below(5) {
                0 | 1 => Operation::Write { sector, count },
                2 | 3 => Operation::Read {
                    sector,
                    offset: 0,
                    length,
                },
                _ => Operation::Flush,
            };
            let mut bytes = vec![value; length as usize];
            let input = matches!(operation, Operation::Write { .. }).then(|| bytes.clone());
            let mut outcome = device.submit(operation, input.as_deref(), 0).map(|()| None);
            // At most four commands for one request.
            for now in [0, 0, 0, 1, u64::MAX] {
                if outcome == Ok(None) {
                    outcome = device.poll_into(now, &mut bytes);
                }
            }
            let range = sector as usize..(sector + count) as usize;
            match (operation, outcome) {
                (_, Ok(None)) => panic!("a request without an end"),
                (Operation::Write { .. }, Err(_)) => {} // Refused before it was sent.
                (Operation::Write { .. }, Ok(Some(result))) => {
                    for sector in &mut expected[range] {
                        sector.later.push(value);
                        sector.doubt = result != Completion::Success;
                    }
                }
                (Operation::Flush, Ok(Some(Completion::Success))) => {
                    flushes += 1;
                    for sector in &mut expected {
                        if sector.doubt {
                            let later = sector.later.drain(..);
                            sector.stored.extend(later);
                        } else if let Some(last) = sector.later.pop() {
                            sector.stored = vec![last];
                            sector.later.clear();
                        }
                    }
                }
                (Operation::Read { .. }, Ok(Some(Completion::Success))) => {
                    for (i, sector) in expected[range].iter().enumerate() {
                        let data = &bytes[i * 512..(i + 1) * 512];
                        assert!(data.iter().all(|byte| *byte == data[0]));
                        let right = match sector.later.last() {
                            Some(last) if !sector.doubt => *last == data[0],
                            _ => sector.allows(data[0]),
                        };
                        assert!(right, "seed {seed} step {step}");
                    }
                }
                _ => {}
            }
            unknown += usize::from(outcome == Ok(Some(Completion::Unknown)));
            let cut = random.below(20) == 0;
            if cut || device.fault().is_some() {
                host.0.borrow_mut().fault = None;
                host.0.borrow_mut().good_before_fault = 0;
                if cut {
                    cuts += 1;
                    host.0.borrow_mut().power_cut();
                } else {
                    device.begin_reset(0);
                    // A controller that reset itself has lost its cache as well.
                    assert!((0..5).any(|now| device.poll_reset(now) == Ok(true)));
                }
                device = start(&host);
                for (i, sector) in expected.iter_mut().enumerate() {
                    let state = host.0.borrow();
                    let block = state.sector(i as u64 / blocks);
                    let at = i % blocks as usize * 512;
                    assert!(
                        sector.allows(block[at]),
                        "seed {seed} step {step} sector {i}"
                    );
                    // What the disk shows now can still be in its cache only.
                    sector.stored.append(&mut sector.later);
                    if cut {
                        sector.stored = vec![block[at]];
                        sector.doubt = false;
                    }
                }
            }
        }
    }
    assert!(
        unknown > 100 && cuts > 100 && flushes > 1000,
        "{unknown} {cuts} {flushes}"
    );
}

/// Registers and pages that change under the driver's hands. Values are often right,
/// so that the driver gets far.
struct Hostile {
    random: Random,
    truth: Host,
    /// One of this many values is wrong.
    rarity: u64,
    /// Low half of the queue address that is being written.
    low: u32,
}
impl Hostile {
    fn bent(&self, value: u32) -> u32 {
        if self.random.below(self.rarity) != 0 {
            return value;
        }
        match self.random.below(5) {
            0 => u32::MAX,
            1 => 0,
            2 => value ^ 1 << self.random.below(32),
            3 => value.wrapping_add(1),
            _ => self.random.next() as u32,
        }
    }
}
impl Access for Hostile {
    fn register_bytes(&self) -> u64 {
        self.truth.register_bytes()
    }
    fn read32(&self, offset: u64) -> u32 {
        self.bent(self.truth.read32(offset))
    }
    fn write32(&mut self, offset: u64, value: u32) {
        // Only the bounds count here: the driver acts on values that are lies, so the
        // model's own rules do not hold. `Host` checks them where it is not misled.
        assert!(offset.is_multiple_of(4) && offset + 4 <= self.register_bytes());
        assert!(offset >= 0x1000 || (0x14..0x38).contains(&offset));
        match offset {
            0x28 | 0x30 => self.low = value,
            // Outside `catch_unwind`: these addresses are never a lie.
            0x2c | 0x34 => _ = Controller::page(u64::from(self.low) | u64::from(value) << 32),
            _ => {}
        }
        let mut truth = self.truth.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            truth.write32(offset, value)
        }));
    }
    fn physical(&self, page: Page) -> u64 {
        self.truth.physical(page)
    }
    fn load32(&self, page: Page, offset: usize) -> u32 {
        self.bent(self.truth.load32(page, offset))
    }
    fn load(&self, page: Page, offset: usize, bytes: &mut [u8]) {
        self.truth.load(page, offset, bytes);
        if page == Page::Kept {
            return;
        }
        assert_eq!(page, Page::Data, "queues are read word by word");
        for byte in bytes {
            *byte = self.bent(u32::from(*byte)) as u8;
        }
    }
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]) {
        assert!(!matches!(page, Page::AdminCompletion | Page::Completion));
        assert!(offset + bytes.len() <= PAGE_BYTES);
        if !matches!(page, Page::Data | Page::Kept) {
            check_command(bytes);
        }
        self.truth.store(page, offset, bytes);
    }
    fn clear(&mut self, page: Page) {
        self.truth.clear(page);
    }
    fn barrier(&self) {
        self.truth.barrier();
    }
}

/// Whatever the controller answers: no panic, no address outside the pages or
/// registers, and every wait ends.
#[test]
fn no_value_of_the_controller_breaks_the_driver() {
    std::panic::set_hook(Box::new(|info| {
        // The model's own checks fail on purpose; a failure elsewhere is reported.
        if !info
            .location()
            .is_some_and(|at| at.file().contains("model"))
        {
            eprintln!("{info}");
        }
    }));
    let (mut ready, mut closed, mut unknown) = (0, 0, 0);
    for seed in 0..20_000 {
        let random = Random::new(seed ^ 0xbad);
        let truth = Host::new(Controller::new(if seed % 2 == 0 { 9 } else { 12 }, 100));
        let rarity = [2, 20, 100, 400][seed as usize % 4];
        let access = Hostile {
            random: Random::new(seed),
            truth,
            rarity,
            low: 0,
        };
        let Ok(mut device) = Device::start(access, 0) else {
            continue;
        };
        let mut now = 0;
        let mut polls = 0;
        let mut wait = |now: &mut u64| {
            polls += 1;
            assert!(polls < 2_000, "seed {seed}: a wait without an end");
            *now += 500;
        };
        while device.poll_start(now) == Ok(false) {
            wait(&mut now);
        }
        if let Some(disk) = device.disk() {
            ready += 1;
            assert!(disk.capacity != 0 && matches!(disk.sector_bytes, 512 | 4096));
            for _ in 0..random.below(30) {
                let operation = match random.below(6) {
                    3 => Operation::Identity,
                    4 => Operation::Read {
                        sector: 13,
                        offset: 0,
                        length: 4096,
                    },
                    5 => Operation::Write {
                        sector: 13,
                        count: 8,
                    },
                    0 => Operation::Read {
                        sector: 0,
                        offset: 0,
                        length: 4096,
                    },
                    1 => Operation::Write {
                        sector: 8,
                        count: 8,
                    },
                    _ => Operation::Flush,
                };
                let mut data = [1; PAGE_BYTES];
                let input = matches!(operation, Operation::Write { .. }).then_some(data);
                if device
                    .submit(operation, input.as_ref().map(|d| &d[..]), now)
                    .is_err()
                {
                    continue;
                }
                let outcome = loop {
                    match device.poll_into(now, &mut data) {
                        Ok(None) => wait(&mut now),
                        outcome => break outcome,
                    }
                };
                assert!(!device.pending());
                assert!(outcome.is_ok() || !operation.is_mutating());
                if outcome == Ok(Some(Completion::Unknown)) {
                    unknown += 1;
                    assert!(operation.is_mutating() && device.fault().is_some());
                }
            }
            if device.begin_shutdown(now).is_ok() {
                while device.poll_shutdown(now) == Ok(false) {
                    wait(&mut now);
                }
            }
        }
        closed += usize::from(device.fault().is_some());
        device.begin_reset(now);
        while device.poll_reset(now) == Ok(false) {
            wait(&mut now);
        }
        assert_eq!(
            device.submit(Operation::Flush, None, now),
            Err(Error::Offline)
        );
    }
    assert!(
        ready > 1_000 && closed > 1_000 && unknown > 100,
        "{ready} {closed} {unknown}"
    );
    assert_eq!(DMA_PAGES, 6);
}

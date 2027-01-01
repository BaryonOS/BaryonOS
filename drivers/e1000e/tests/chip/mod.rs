//! A card that does everything wrong. Each test file uses a part of it.
#![allow(dead_code)]
use e1000e_driver::*;
use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

pub const POOL: Pool = Pool {
    rings: 0x1_0010_0000,
    receive: 0x2_0010_1000,
    transmit: 0x3_0010_9000,
};
pub const ADDRESS: [u8; 6] = [2, 0, 0, 0, 0, 7];
pub const TRANSMIT: usize = 2048;

/// Registers and memory that keep what is written, except for the faults of the card.
pub struct Chip {
    pub words: BTreeMap<u32, u32>,
    pub writes: Vec<(u32, u32)>,
    pub ring: [u32; 1024],
    pub cleared: Vec<Range<usize>>,
    /// A reset was asked and the pause after it did not come yet.
    pub pause: bool,
    /// The cable changes between two reads: what STATUS is after its next read.
    pub next_status: Option<u32>,
    /// Loads (L), stores (S), barriers (B) and tails (T), each run of one kind as one letter.
    pub order: String,
    pub gone: bool,
    pub never_quiet: bool,
    pub never_reset: bool,
    pub never_loaded: bool,
    /// A register that ignores writes.
    pub stuck: Option<u32>,
}
impl Chip {
    fn note(&mut self, kind: char) {
        if kind == 'B' || !self.order.ends_with(kind) {
            self.order.push(kind);
        }
    }
}
#[derive(Clone)]
pub struct Bus(pub Rc<RefCell<Chip>>);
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
                chip.words.extend([(0x3840, 0x403), (0x5b00, 0x0680_023f)]);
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
    pub fn set(&self, at: usize, value: u32) {
        self.0.borrow_mut().ring[at / 4] = value;
    }
    /// The card fills a receive descriptor.
    pub fn fill(&self, slot: u32, length: u32, status: u32) {
        self.set(slot as usize * 16 + 8, length);
        self.set(slot as usize * 16 + 12, status);
    }
    pub fn descriptor(&self, at: usize) -> [u32; 4] {
        self.0.borrow().ring[at / 4..at / 4 + 4].try_into().unwrap()
    }
    /// The register writes since the last call.
    pub fn writes(&self) -> Vec<(u32, u32)> {
        std::mem::take(&mut self.0.borrow_mut().writes)
    }
    /// The cable as it is now, and whether that changed.
    pub fn cable(&self, up: bool, changed: bool) {
        let mut chip = self.0.borrow_mut();
        chip.words.insert(8, 0x81 | u32::from(up) << 1);
        if changed {
            chip.words.insert(0xc0, 1 << 2);
        }
    }
}

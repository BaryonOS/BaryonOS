//! A model of an NVMe controller with a volatile write cache and faults on request.
//! It checks every command that it gets: addresses, reserved fields and queues.
#![allow(dead_code)] // Each test file uses a part of the model.
use nvme_driver::{Access, Page, Range, DMA_PAGES, PAGE_BYTES, RANGE_PAGES};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

/// What the controller does with the next command of the I/O queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Carries the command out and never answers.
    Silent,
    /// Neither carries the command out nor answers.
    Lost,
    /// Answers twice.
    Double,
    /// Answers with the identifier of an earlier command.
    WrongIdentifier,
    /// Names the admin queue as the source.
    WrongQueue,
    /// Reports a submission head that cannot be.
    WrongHead,
    /// Writes the entry with the old phase bit.
    WrongPhase,
    /// Answers in the admin completion queue.
    Swapped,
    /// Answers with this status and does not carry the command out.
    Status(u16),
    /// Reports success of a read without transferring data.
    NoData,
    /// Reports success of a long read without its last page.
    ShortData,
    /// Reports a fatal error in CSTS.
    Fatal,
    /// Resets itself.
    SelfReset,
    /// Disappears from the bus.
    Removed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ring {
    base: u64,
    entries: u32,
    index: u32,
    phase: bool,
}

pub struct Controller {
    pub cap: u64,
    pub crto: u32,
    pub cc: u32,
    pub csts: u32,
    aqa: u32,
    asq: u64,
    acq: u64,
    pub register_bytes: u64,
    pub controller: Vec<u8>,
    pub namespace: Vec<u8>,
    pub namespaces: Vec<u32>,
    pub cache_state: Result<u32, u16>,
    /// Refuse the admin command with this opcode.
    pub refuse_admin: Option<(u8, u16)>,
    /// Answer no admin command.
    pub silent_admin: bool,
    /// CSTS.RDY follows CC.EN by itself.
    pub follows: bool,
    /// CC.EN stays set, whatever the host writes.
    pub stuck: bool,
    /// CC.SHN is answered.
    pub shuts_down: bool,
    pub removed: bool,
    /// Every bridge and the function itself let DMA pass.
    pub mastering: bool,
    pub fault: Option<Fault>,
    /// Commands of the I/O queue that go well before the one with the fault.
    pub good_before_fault: u32,
    /// Bytes on the medium, by sector of the disk, and those only in the cache.
    pub medium: BTreeMap<u64, Vec<u8>>,
    pub cached: BTreeMap<u64, Vec<u8>>,
    pub volatile: bool,
    pub opcodes: Vec<(u16, u8)>,
    submission: [Option<Ring>; 2],
    completion: [Option<Ring>; 2],
    pages: [[u8; PAGE_BYTES]; DMA_PAGES],
    /// The pages of a long range. Empty: the host gives none.
    pub range: Vec<u8>,
    /// Register writes of the host.
    pub writes: usize,
    doubled: bool,
    /// Accesses that still need a barrier: a store before the next register write that
    /// shows it, and a phase bit before the rest of its entry.
    stored: bool,
    peeked: Cell<bool>,
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

const PHYSICAL: u64 = 0x12_3456_0000;
const RANGE: Range = Range {
    data: 0x13_0000_0000,
    list: 0x14_0000_0000,
};

impl Controller {
    /// `sectors` of `1 << shift` bytes, with a volatile cache that is on.
    pub fn new(shift: u8, sectors: u64) -> Self {
        let mut controller = vec![0; PAGE_BYTES];
        put(&mut controller, 4, b"TEST-SERIAL         ");
        put(
            &mut controller,
            24,
            b"TEST MODEL                              ",
        );
        put(&mut controller, 111, &[1]);
        put(&mut controller, 512, &[0x66, 0x44]);
        put(&mut controller, 516, &256u32.to_le_bytes());
        put(&mut controller, 525, &[0x07]);
        let mut namespace = vec![0; PAGE_BYTES];
        put(&mut namespace, 0, &sectors.to_le_bytes());
        put(&mut namespace, 25, &[1]);
        put(&mut namespace, 26, &[1]);
        put(&mut namespace, 128, &[0, 0, 9, 0]);
        put(&mut namespace, 132, &[0, 0, shift, 0]);
        Self {
            // 2,048 entries, contiguous queues, 5 s to become ready, NVM Command Set.
            cap: 2047 | 1 << 16 | 10 << 24 | 1 << 37,
            crto: 0,
            cc: 0,
            csts: 0,
            aqa: 0,
            asq: 0,
            acq: 0,
            register_bytes: 0x4000,
            controller,
            namespace,
            namespaces: vec![1],
            cache_state: Ok(1),
            refuse_admin: None,
            silent_admin: false,
            follows: true,
            stuck: false,
            shuts_down: true,
            removed: false,
            mastering: true,
            fault: None,
            good_before_fault: 0,
            medium: BTreeMap::new(),
            cached: BTreeMap::new(),
            volatile: true,
            opcodes: Vec::new(),
            submission: [None; 2],
            completion: [None; 2],
            pages: [[0xa5; PAGE_BYTES]; DMA_PAGES],
            range: Vec::new(),
            writes: 0,
            doubled: false,
            stored: false,
            peeked: Cell::new(false),
        }
    }
    /// Another controller comes in this place. The pages are memory of the host.
    pub fn replace(&mut self, other: Self) {
        *self = Self {
            pages: self.pages,
            range: std::mem::take(&mut self.range),
            mastering: self.mastering,
            ..other
        };
    }
    /// The power fails: only the medium keeps its data.
    pub fn power_cut(&mut self) {
        self.cached.clear();
        self.stop();
        self.cc = 0;
        self.csts = 0;
    }
    pub fn poke(&mut self, page: Page, offset: usize, bytes: &[u8]) {
        put(&mut self.pages[page as usize], offset, bytes);
    }
    pub fn sector(&self, sector: u64) -> Vec<u8> {
        let empty = || vec![0; self.block()];
        let stored = || self.medium.get(&sector).cloned();
        self.cached
            .get(&sector)
            .cloned()
            .or_else(stored)
            .unwrap_or_else(empty)
    }
    fn block(&self) -> usize {
        1 << self.namespace[134]
    }
    fn stop(&mut self) {
        self.submission = [None; 2];
        self.completion = [None; 2];
    }
    /// The page with this physical address. Any other address is a wrong DMA.
    pub fn page(address: u64) -> usize {
        let page = address.checked_sub(PHYSICAL).expect("DMA below the pages");
        assert!(
            page.is_multiple_of(0x3000) && page / 0x3000 < Page::Kept as u64,
            "DMA to {address:x}"
        );
        (page / 0x3000) as usize
    }
    fn read(&self, offset: u64) -> u32 {
        if self.removed {
            return u32::MAX;
        }
        match offset {
            0x00 => self.cap as u32,
            0x04 => (self.cap >> 32) as u32,
            0x14 => self.cc,
            0x1c => self.csts,
            0x68 => self.crto,
            _ => panic!("unexpected register read at {offset:x}"),
        }
    }
    fn write(&mut self, offset: u64, value: u32) {
        self.writes += 1;
        let shows = offset >= 0x1000 || offset == 0x14 && value & 1 == 1;
        assert!(!(shows && self.stored), "no barrier after a store");
        if self.removed {
            return;
        }
        let half = |old: u64, high: bool| match high {
            false => old >> 32 << 32 | u64::from(value),
            true => old & 0xffff_ffff | u64::from(value) << 32,
        };
        let stride = 4 << (self.cap >> 32 & 0xf);
        match offset {
            0x14 => self.configure(value),
            0x24 | 0x28 | 0x2c | 0x30 | 0x34 => {
                assert_eq!(self.cc & 1, 0, "queue attributes change while enabled");
                match offset {
                    0x24 => self.aqa = value,
                    0x28 => self.asq = half(self.asq, false),
                    0x2c => self.asq = half(self.asq, true),
                    0x30 => self.acq = half(self.acq, false),
                    _ => self.acq = half(self.acq, true),
                }
            }
            _ => {
                let bell = offset
                    .checked_sub(0x1000)
                    .expect("write to a reserved register");
                assert!(
                    bell.is_multiple_of(stride) && bell / stride < 4,
                    "doorbell {offset:x}"
                );
                let queue = (bell / stride / 2) as usize;
                if (bell / stride).is_multiple_of(2) {
                    self.serve(queue, value);
                } else if self.csts & 1 == 1 {
                    let ring = self.completion[queue].expect("doorbell of a missing queue");
                    assert!(value == ring.index || self.doubled, "completion head");
                }
            }
        }
    }
    fn configure(&mut self, value: u32) {
        if self.stuck {
            return;
        }
        let (was, is) = (self.cc & 1, value & 1);
        self.cc = value;
        if was != is {
            // Base figure 41: undefined unless RDY equals the old EN, or after a fatal error.
            assert!(
                self.csts & 1 == was || self.csts & 2 != 0,
                "CC.EN changed too early"
            );
        }
        if was == 0 && is == 1 {
            assert_eq!(value & 0xff_fffe, 0x46_0000, "controller settings");
            let entries = |shift: u32| (self.aqa >> shift & 0xfff) + 1;
            for (ring, base, entries) in [
                (&mut self.submission[0], self.asq, entries(0)),
                (&mut self.completion[0], self.acq, entries(16)),
            ] {
                Self::page(base);
                assert!(entries >= 2);
                *ring = Some(Ring {
                    base,
                    entries,
                    index: 0,
                    phase: true,
                });
            }
            for page in [1, 3] {
                assert_eq!(self.pages[page], [0; PAGE_BYTES], "phase bits not cleared");
            }
            self.csts &= !0xc;
        }
        if is == 0 {
            if was == 1 {
                self.csts &= !2;
            }
            self.stop();
        }
        if self.follows {
            self.csts = self.csts & !1 | is;
        }
        if value >> 14 & 3 == 1 && self.shuts_down {
            let cached = std::mem::take(&mut self.cached);
            self.medium.extend(cached);
            self.csts = self.csts & !0xc | 0x8;
        }
    }
    fn serve(&mut self, queue: usize, tail: u32) {
        assert_eq!(self.csts & 1, 1, "command before the controller is ready");
        assert!(
            self.mastering,
            "command that needs DMA without bus mastering"
        );
        let ring = self.submission[queue]
            .as_mut()
            .expect("doorbell of a missing queue");
        assert_eq!(
            tail,
            (ring.index + 1) % ring.entries,
            "one command at a time"
        );
        let at = ring.index as usize * 64;
        let page = Self::page(ring.base);
        ring.index = tail;
        let entry: [u8; 64] = self.pages[page][at..at + 64].try_into().unwrap();
        let word = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap());
        let data = u64::from(word(24)) | u64::from(word(28)) << 32;
        let (opcode, id) = (entry[0], (word(0) >> 16) as u16);
        assert_ne!(id, u16::MAX);
        assert_eq!(entry[1], 0, "fused operation or SGL");
        let second = u64::from(word(32)) | u64::from(word(36)) << 32;
        assert!(second == 0 || data == RANGE.data, "second data pointer");
        for reserved in [8, 12, 16, 20, 52, 56, 60] {
            assert_eq!(word(reserved), 0, "reserved field at {reserved}");
        }
        self.opcodes.push((queue as u16, opcode));
        let words = [word(40), word(44), word(48)];
        if queue == 0 {
            if self.silent_admin {
                return;
            }
            let (status, value) = match self.refuse_admin {
                Some((refused, status)) if refused == opcode => (status, 0),
                _ => self.admin(opcode, word(4), data, words),
            };
            return self.answer(0, id, status, value);
        }
        let fault = match self.good_before_fault.checked_sub(1) {
            Some(left) if self.fault.is_some() => {
                self.good_before_fault = left;
                None
            }
            _ => self.fault.take(),
        };
        let status = match fault {
            Some(Fault::Lost | Fault::Fatal | Fault::SelfReset | Fault::Removed) => 0,
            Some(Fault::Status(status)) => status,
            Some(Fault::NoData) => 0,
            _ if data == RANGE.data => {
                assert_eq!((opcode, word(4)), (2, self.namespaces[0]));
                self.long_read(second, words, fault == Some(Fault::ShortData))
            }
            _ => self.transfer(opcode, word(4), data, words),
        };
        match fault {
            Some(Fault::Silent | Fault::Lost) => {}
            Some(Fault::Double) => {
                self.doubled = true;
                self.answer(1, id, status, 0);
                self.answer(1, id, status, 0);
            }
            Some(Fault::WrongIdentifier) => self.answer(1, id.wrapping_sub(1), status, 0),
            Some(Fault::Swapped) => self.answer(0, id, status, 0),
            Some(Fault::WrongQueue) => self.post(1, id, status, 0, 0, tail, false),
            Some(Fault::WrongHead) => self.post(1, id, status, 0, 1, tail + 1, false),
            Some(Fault::WrongPhase) => self.post(1, id, status, 0, 1, tail, true),
            Some(Fault::Fatal) => self.csts |= 2,
            Some(Fault::SelfReset) => {
                self.power_cut();
            }
            Some(Fault::Removed) => self.removed = true,
            _ => self.answer(1, id, status, 0),
        }
    }
    fn answer(&mut self, queue: usize, id: u16, status: u16, value: u32) {
        let head = self.submission[queue].map_or(0, |ring| ring.index);
        self.post(queue, id, status, value, queue as u32, head, false);
    }
    #[allow(clippy::too_many_arguments)]
    fn post(
        &mut self,
        to: usize,
        id: u16,
        status: u16,
        value: u32,
        from: u32,
        head: u32,
        old: bool,
    ) {
        let ring = self.completion[to].as_mut().unwrap();
        let phase = u32::from(ring.phase != old);
        let at = ring.index as usize * 16;
        let page = Self::page(ring.base);
        ring.index = (ring.index + 1) % ring.entries;
        ring.phase ^= ring.index == 0;
        let last = u32::from(status) << 17 | phase << 16 | u32::from(id);
        for (i, word) in [value, 0, from << 16 | head, last].iter().enumerate() {
            put(&mut self.pages[page], at + 4 * i, &word.to_le_bytes());
        }
    }
    fn admin(&mut self, opcode: u8, nsid: u32, data: u64, words: [u32; 3]) -> (u16, u32) {
        match opcode {
            0x06 => {
                let bytes = match words[0] {
                    0 if self.namespaces.contains(&nsid) => self.namespace.clone(),
                    1 => self.controller.clone(),
                    2 => {
                        let mut list = vec![0; PAGE_BYTES];
                        for (i, id) in self.namespaces.iter().enumerate() {
                            put(&mut list, 4 * i, &id.to_le_bytes());
                        }
                        list
                    }
                    _ => return (0x0b, 0),
                };
                let page = Self::page(data);
                assert_eq!(page, Page::Data as usize);
                self.pages[page].copy_from_slice(&bytes);
                (0, 0)
            }
            0x0a => match self.cache_state {
                Ok(value) => (0, value),
                Err(status) => (status, 0),
            },
            0x09 => {
                assert_eq!(words, [7, 0, 0]);
                (0, 0x003f_003f)
            }
            0x05 | 0x01 => {
                let entries = (words[0] >> 16) + 1;
                assert!(entries >= 2 && entries - 1 <= self.cap as u32 & 0xffff);
                assert_eq!(words[0] & 0xffff, 1);
                let ring = Some(Ring {
                    base: data,
                    entries,
                    index: 0,
                    phase: true,
                });
                assert_eq!(Self::page(data), if opcode == 5 { 3 } else { 2 });
                if opcode == 0x05 {
                    assert_eq!(words[1], 1, "contiguous, no interrupts");
                    self.completion[1] = ring;
                } else {
                    assert_eq!(words[1], 1 << 16 | 1);
                    assert!(self.completion[1].is_some());
                    self.submission[1] = ring;
                }
                (0, 0)
            }
            0x00 => {
                assert!(words[0] == 1 && self.submission[1].take().is_some());
                (0, 0)
            }
            0x04 => {
                assert!(words[0] == 1 && self.submission[1].is_none());
                self.completion[1] = None;
                (0, 0)
            }
            _ => panic!("unexpected admin command {opcode:x}"),
        }
    }
    /// `second` is what the length asks for: nothing, the second page or the list.
    fn long_read(&mut self, second: u64, words: [u32; 3], short: bool) -> u16 {
        let first = u64::from(words[0]) | u64::from(words[1]) << 32;
        let size = self.block();
        let bytes = (words[2] as usize + 1) * size;
        assert!(bytes <= self.range.len() && bytes.is_multiple_of(PAGE_BYTES));
        let limit = match self.controller[77] {
            0 => usize::MAX,
            power => PAGE_BYTES << power,
        };
        assert!(bytes <= limit, "more than the controller takes");
        let expected = match bytes / PAGE_BYTES {
            1 => 0,
            2 => RANGE.data + PAGE_BYTES as u64,
            _ => RANGE.list,
        };
        assert_eq!(second, expected);
        let total = u64::from_le_bytes(self.namespace[..8].try_into().unwrap());
        assert!(first + (bytes / size) as u64 <= total);
        let end = if short { bytes - PAGE_BYTES } else { bytes };
        for (i, at) in (0..end).step_by(size).enumerate() {
            let sector = self.sector(first + i as u64);
            put(&mut self.range, at, &sector);
        }
        0
    }
    fn transfer(&mut self, opcode: u8, nsid: u32, data: u64, words: [u32; 3]) -> u16 {
        assert_eq!(nsid, self.namespaces[0]);
        if opcode == 0 {
            assert_eq!((data, words), (0, [0; 3]));
            let cached = std::mem::take(&mut self.cached);
            self.medium.extend(cached);
            return 0;
        }
        let first = u64::from(words[0]) | u64::from(words[1]) << 32;
        let count = u64::from(words[2]) + 1;
        let size = self.block();
        assert!(count as usize * size <= PAGE_BYTES);
        let total = u64::from_le_bytes(self.namespace[..8].try_into().unwrap());
        assert!(first.checked_add(count).is_some_and(|end| end <= total));
        let page = Self::page(data);
        assert_eq!(page, Page::Data as usize);
        for i in 0..count {
            let range = i as usize * size..(i as usize + 1) * size;
            match opcode {
                0x01 => {
                    let bytes = self.pages[page][range].to_vec();
                    if self.volatile {
                        self.cached.insert(first + i, bytes);
                    } else {
                        self.medium.insert(first + i, bytes);
                    }
                }
                0x02 => {
                    let bytes = self.sector(first + i);
                    self.pages[page][range].copy_from_slice(&bytes);
                }
                _ => panic!("unexpected command {opcode:x}"),
            }
        }
        0
    }
}

/// The addresses of a command or of the admin queues are those of the pages.
pub fn check_command(entry: &[u8]) {
    let word = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap());
    let data = u64::from(word(24)) | u64::from(word(28)) << 32;
    if data != 0 {
        Controller::page(data);
    }
    assert_eq!((word(32), word(36)), (0, 0), "second data pointer");
}

/// The host side of the model; the test keeps the other handle.
#[derive(Clone)]
pub struct Host(pub Rc<RefCell<Controller>>);
impl Host {
    pub fn new(controller: Controller) -> Self {
        Self(Rc::new(RefCell::new(controller)))
    }
}
impl Access for Host {
    fn register_bytes(&self) -> u64 {
        self.0.borrow().register_bytes
    }
    fn read32(&self, offset: u64) -> u32 {
        assert!(offset.is_multiple_of(4) && offset + 4 <= self.register_bytes());
        self.0.borrow().read(offset)
    }
    fn write32(&mut self, offset: u64, value: u32) {
        assert!(offset.is_multiple_of(4) && offset + 4 <= self.register_bytes());
        self.0.borrow_mut().write(offset, value);
    }
    fn range(&self) -> Option<Range> {
        (!self.0.borrow().range.is_empty()).then_some(RANGE)
    }
    fn fill_range(&mut self) {
        let mut state = self.0.borrow_mut();
        assert!([0, RANGE_PAGES * PAGE_BYTES].contains(&state.range.len()));
        state.range.fill(0xff);
        state.stored = true;
    }
    fn range_is_zero(&self, pages: usize) -> bool {
        let state = self.0.borrow();
        state.range[..pages * PAGE_BYTES].iter().all(|b| *b == 0)
    }
    fn physical(&self, page: Page) -> u64 {
        // The pages do not follow each other: an overrun is a wrong address.
        PHYSICAL + page as u64 * 0x3000
    }
    fn load32(&self, page: Page, offset: usize) -> u32 {
        let mut bytes = [0; 4];
        self.load(page, offset, &mut bytes);
        let state = self.0.borrow();
        if offset % 16 == 12 {
            state.peeked.set(true);
        } else {
            assert!(!state.peeked.get(), "no barrier after the phase bit");
        }
        u32::from_le_bytes(bytes)
    }
    fn load(&self, page: Page, offset: usize, bytes: &mut [u8]) {
        let state = self.0.borrow();
        bytes.copy_from_slice(&state.pages[page as usize][offset..offset + bytes.len()]);
    }
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]) {
        self.0.borrow_mut().poke(page, offset, bytes);
        self.0.borrow_mut().stored = true;
    }
    fn clear(&mut self, page: Page) {
        self.0.borrow_mut().poke(page, 0, &[0; PAGE_BYTES]);
        self.0.borrow_mut().stored = true;
    }
    fn barrier(&self) {
        let mut state = self.0.borrow_mut();
        state.stored = false;
        state.peeked.set(false);
    }
}

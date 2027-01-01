//! Synthetic hostile-controller tests. No physical timing, DMA drain or audio evidence.
use baryon_os_hda::{Access, Budget, Controller, Error, Layout, Parameter, Progress, Verb};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
const C: u64 = 0x1000;
const R: u64 = 0x3000;
const LIST: u64 = 0x5000;
const SOUND: [u64; 4] = [0x6000, 0x8000, 0x9000, 0xb000];
struct World {
    regs: [u8; 0x1000],
    corb: [u8; 4096],
    rirb: [u8; 4096],
    pci: u16,
    now: u64,
    owned: bool,
    writes: usize,
    reads: usize,
    mmio_limit: u64,
    census_at: Vec<u64>,
    reset_stuck: bool,
    rp_stuck: bool,
    wp_reset_bad: bool,
    size_bad: bool,
    silent: bool,
    ext: Option<u32>,
    burst: u16,
    corb_stall: bool,
    lose_response: bool,
    crst_delay: u64,
    crst_seen: u64,
    engine_lag: Option<u64>,
    response_count: u16,
    complete_after_read: Option<u64>,
    deferred_wp: Option<u16>,
    completion_edges: usize,
    lose_on_dma: bool,
    lose_on_stop: bool,
    ignore_stop: Option<u64>,
    ignore_bme_clear: bool,
    /// Codecs that report themselves after a reset.
    present: u16,
    resets: usize,
    reset_at: u64,
    /// A late answer of this codec comes just before the next one.
    late: Option<u32>,
    dma_writes: usize,
    queue_writes: usize,
    engine_starts: usize,
}
impl World {
    fn set16(&mut self, o: usize, v: u16) {
        self.regs[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn get16(&self, o: usize) -> u16 {
        u16::from_le_bytes(self.regs[o..o + 2].try_into().unwrap())
    }
    fn get32(&self, o: usize) -> u32 {
        u32::from_le_bytes(self.regs[o..o + 4].try_into().unwrap())
    }
    fn set32(&mut self, o: usize, v: u32) {
        self.regs[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn count(&self, o: usize) -> u16 {
        [2, 16, 256][(self.regs[o] & 3) as usize]
    }
    /// Hardware progresses after an MMIO read captured its value. The caller
    /// returns that old value even though the other registers changed.
    fn progress_after(&mut self, o: u64) {
        if self.complete_after_read == Some(o) {
            if let Some(wp) = self.deferred_wp.take() {
                self.complete_after_read = None;
                self.response(wp);
                self.completion_edges += 1;
            }
        }
    }
    fn answer_of(&mut self, codec: u32, value: u32) {
        let next = (self.get16(0x58) + 1) % self.count(0x5e);
        let at = usize::from(next) * 8;
        self.rirb[at..at + 4].copy_from_slice(&value.to_le_bytes());
        self.rirb[at + 4..at + 8].copy_from_slice(&codec.to_le_bytes());
        self.set16(0x58, next);
    }
    fn response(&mut self, wp: u16) {
        if self.silent {
            self.set16(0x4a, wp);
            return;
        }
        if self.regs[0x4c] != 2
            || self.regs[0x5c] & 2 == 0
            || self.pci & 4 == 0
            || self.response_count == self.get16(0x5a)
        {
            return;
        }
        let at = usize::from(wp) * 4;
        let command = u32::from_le_bytes(self.corb[at..at + 4].try_into().unwrap());
        assert_eq!(
            command & 0x000f_ff00,
            0x000f_0000,
            "not typed GET_PARAMETER"
        );
        assert_eq!(command & (1 << 27), 0, "indirect addressing enabled");
        let codec = command >> 28;
        assert!(codec < 15);
        if !self.corb_stall {
            self.set16(0x4a, wp);
        }
        if let Some(codec) = self.late.take() {
            self.answer_of(codec, 0xdead_beef);
        }
        for _ in 0..self.burst {
            let next = (self.get16(0x58) + 1) % self.count(0x5e);
            let at = usize::from(next) * 8;
            if !self.lose_response {
                self.rirb[at..at + 4].copy_from_slice(&0x1234_5678u32.to_le_bytes());
                self.rirb[at + 4..at + 8].copy_from_slice(&self.ext.unwrap_or(codec).to_le_bytes());
            }
            self.set16(0x58, next);
            self.response_count += 1;
        }
        if self.regs[0x5c] & 1 != 0 {
            self.regs[0x5d] |= 1;
        }
    }
}
#[derive(Clone)]
struct Model {
    world: Rc<RefCell<World>>,
    drops: Rc<Cell<usize>>,
}
impl Drop for Model {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}
impl Model {
    fn new() -> Self {
        let mut w = World {
            regs: [0; 0x1000],
            corb: [0xa5; 4096],
            rirb: [0xa5; 4096],
            pci: 2,
            now: 0,
            owned: true,
            writes: 0,
            reads: 0,
            mmio_limit: 0x1000,
            census_at: Vec::new(),
            reset_stuck: false,
            rp_stuck: false,
            wp_reset_bad: false,
            size_bad: false,
            silent: false,
            ext: None,
            burst: 1,
            corb_stall: false,
            lose_response: false,
            crst_delay: 0,
            crst_seen: 0,
            engine_lag: None,
            response_count: 0,
            complete_after_read: None,
            deferred_wp: None,
            completion_edges: 0,
            lose_on_dma: false,
            lose_on_stop: false,
            ignore_stop: None,
            ignore_bme_clear: false,
            present: 1,
            resets: 0,
            reset_at: 0,
            late: None,
            dma_writes: 0,
            queue_writes: 0,
            engine_starts: 0,
        };
        w.set16(0, 0x1101);
        w.regs[3] = 1;
        w.regs[0x4e] = 0x40;
        w.regs[0x5e] = 0x40;
        Self {
            world: Rc::new(RefCell::new(w)),
            drops: Rc::new(Cell::new(0)),
        }
    }
    fn change<T>(&self, f: impl FnOnce(&mut World) -> T) -> T {
        f(&mut self.world.borrow_mut())
    }
}
impl Access for Model {
    fn owned(&self, generation: u64) -> bool {
        self.world.borrow().owned && generation == 7
    }
    fn pci_command(&self) -> u16 {
        self.world.borrow().pci
    }
    fn pci_write_command(&mut self, v: u16) {
        self.change(|w| {
            w.writes += 1;
            if w.ignore_bme_clear && w.pci & 4 != 0 && v & 4 == 0 {
                return;
            }
            w.pci = v;
        });
    }
    fn read8(&self, o: u64) -> u8 {
        self.change(|w| {
            assert!(o.checked_add(1).is_some_and(|end| end <= w.mmio_limit));
            w.reads += 1;
            let mut captured = w.regs[o as usize];
            // The run bit follows a write only later.
            if w.engine_lag == Some(o) {
                w.engine_lag = None;
                captured ^= 2;
            }
            w.progress_after(o);
            captured
        })
    }
    fn read16(&self, o: u64) -> u16 {
        self.change(|w| {
            assert!(o.checked_add(2).is_some_and(|end| end <= w.mmio_limit));
            w.reads += 1;
            if o == 0x0e {
                w.census_at.push(w.now);
            }
            let captured = w.get16(o as usize);
            w.progress_after(o);
            captured
        })
    }
    fn read32(&self, o: u64) -> u32 {
        self.change(|w| {
            assert!(o.checked_add(4).is_some_and(|end| end <= w.mmio_limit));
            w.reads += 1;
            if o == 8 && w.get32(8) == 1 && w.crst_seen == 0 {
                w.now += w.crst_delay;
                w.crst_seen = w.now;
            }
            w.get32(o as usize)
        })
    }
    fn write8(&mut self, o: u64, v: u8) {
        self.change(|w| {
            w.writes += 1;
            if matches!(o, 0x4c | 0x5c) && v & 2 != 0 {
                w.engine_starts += 1;
            }
            if v == 0 && w.ignore_stop == Some(o) {
                return;
            }
            let o = o as usize;
            match o {
                0x4e | 0x5e => w.regs[o] = (w.regs[o] & 0xf0) | if w.size_bad { 3 } else { v & 3 },
                0x4d => w.regs[o] &= !v,
                0x5d => {
                    if w.regs[o] & v & 1 != 0 {
                        w.response_count = 0;
                    }
                    w.regs[o] &= !v;
                }
                _ => w.regs[o] = v,
            }
            if o == 0x4c && v == 0 && w.lose_on_stop {
                w.owned = false;
            }
        });
    }
    fn write16(&mut self, o: u64, v: u16) {
        self.change(|w| {
            w.writes += 1;
            let o = o as usize;
            if o == 0x0e {
                let codecs = w.get16(0x0e) & !v;
                w.set16(0x0e, codecs);
                return;
            }
            if o == 0x4a && v == 0x8000 && w.rp_stuck {
                return;
            }
            w.set16(
                o,
                if o == 0x58 && v == 0x8000 {
                    if w.wp_reset_bad {
                        0x8000
                    } else {
                        0
                    }
                } else {
                    v
                },
            );
            if o == 0x48 {
                w.queue_writes += 1;
                if w.complete_after_read.is_some() {
                    assert!(w.deferred_wp.replace(v).is_none());
                } else {
                    w.response(v);
                }
            }
        });
    }
    fn write32(&mut self, o: u64, v: u32) {
        self.change(|w| {
            w.writes += 1;
            if o == 8 && w.reset_stuck {
                return;
            }
            if o == 8 && v & 1 == 0 && w.get32(8) & 1 != 0 {
                assert_eq!(w.pci & 4, 0, "reset while the controller can reach memory");
                for run in [0x4c, 0x5c, 0x80, 0xa0, 0xc0] {
                    assert_eq!(w.regs[run] & 2, 0, "reset while {run:#x} runs");
                }
                let kept = (
                    w.get16(0x0c),
                    w.get16(0x0e),
                    w.regs[0x4e] & 0xf0,
                    w.regs[0x5e] & 0xf0,
                );
                w.regs[8..].fill(0);
                w.set16(0x0c, kept.0);
                w.set16(0x0e, kept.1);
                (w.regs[0x4e], w.regs[0x5e]) = (kept.2, kept.3);
                w.crst_seen = 0;
                w.resets += 1;
                w.reset_at = w.now;
            }
            if o == 8 && v & 1 != 0 && w.get32(8) & 1 == 0 {
                assert!(
                    w.resets == 0 || w.now - w.reset_at >= 100,
                    "reset too short"
                );
                let codecs = w.get16(0x0e) | w.present;
                w.set16(0x0e, codecs);
            }
            w.set32(o as usize, v);
        });
    }
    fn dma_read32(&self, a: u64) -> u32 {
        self.change(|w| {
            assert!((R..R + 4096).contains(&a) && a.is_multiple_of(4));
            let o = (a - R) as usize;
            u32::from_le_bytes(w.rirb[o..o + 4].try_into().unwrap())
        })
    }
    fn dma_write32(&mut self, a: u64, v: u32) {
        self.change(|w| {
            w.writes += 1;
            w.dma_writes += 1;
            assert!(a.is_multiple_of(4));
            if SOUND.contains(&(a & !0xfff)) {
                assert_eq!(v, 0, "sound in a test without a stream");
                return;
            }
            let (page, o) = if (C..C + 4096).contains(&a) {
                (&mut w.corb, (a - C) as usize)
            } else {
                assert!((R..R + 4096).contains(&a));
                (&mut w.rirb, (a - R) as usize)
            };
            page[o..o + 4].copy_from_slice(&v.to_le_bytes());
            if w.lose_on_dma {
                w.owned = false;
            }
        });
    }
    fn barrier(&self) {}
    fn now_us(&self) -> u64 {
        self.world.borrow().now
    }
}
fn budget() -> Budget {
    Budget::new(100_000, 1000).unwrap()
}
fn controller(m: &Model) -> Controller<Model> {
    Controller::new(
        m.clone(),
        Layout::new(0x1000, C, R, LIST, SOUND).unwrap(),
        7,
    )
}
fn step(m: &Model, c: &mut Controller<Model>) -> Result<Progress, Error> {
    m.change(|w| w.now += 100);
    c.poll()
}
fn ready(m: &Model, c: &mut Controller<Model>) {
    c.start(budget()).unwrap();
    for _ in 0..50 {
        if step(m, c) == Ok(Progress::Ready { codecs: 1 }) {
            return;
        }
    }
    panic!("initialization did not complete");
}
#[test]
fn layout_and_constructor_are_io_free_and_drop_retains_adapter() {
    for (bar, a, b, list, last) in [
        (0x7f, C, R, LIST, SOUND[3]),
        (0x1000, 0, R, LIST, SOUND[3]),
        (0x1000, C + 1, R, LIST, SOUND[3]),
        (0x1000, C, C + 128, LIST, SOUND[3]),
        (0x1000, u64::MAX - 127, R, LIST, SOUND[3]),
        (0x1000, C, R, R, SOUND[3]),
        (0x1000, C, R, LIST, C),
        (0x1000, C, R, LIST, SOUND[1]),
        (0x1000, C, R, LIST, 0u64.wrapping_sub(4096)),
    ] {
        let sound = [SOUND[0], SOUND[1], SOUND[2], last];
        assert_eq!(Layout::new(bar, a, b, list, sound), Err(Error::Layout));
    }
    let m = Model::new();
    {
        let _controller = controller(&m);
        assert_eq!(m.change(|w| (w.reads, w.writes)), (0, 0));
    }
    assert_eq!(m.drops.get(), 0);
}
#[test]
fn every_state_of_the_firmware_is_taken_over_by_one_complete_reset() {
    for left in 0..11 {
        let m = Model::new();
        m.change(|w| {
            // A codec that is gone, and one the firmware let wake the computer.
            w.set16(0x0e, 5);
            w.set16(0x0c, 5);
            w.pci |= 5;
            if left > 1 {
                w.set32(8, 1);
            }
            match left {
                0 | 2 => {}
                1 => w.set32(8, 2),
                3 => w.set32(8, 0x101),
                4 => w.regs[0x4c] = 2,
                5 => w.regs[0x5c] = 3,
                6 => w.regs[0x80] = 2,
                7 => w.regs[0xa0] = 0x1e,
                8 => w.set32(0x70, 1),
                9 => w.set32(0x20, u32::MAX),
                _ => {
                    w.set16(0, 0x1109); // One bidirectional stream after input and output.
                    w.regs[0xc0] = 2;
                }
            }
        });
        let mut c = controller(&m);
        ready(&m, &mut c);
        m.change(|w| {
            assert_eq!(w.resets, 1);
            assert_eq!((w.get16(0x0c), w.get32(0x20), w.get32(8)), (0, 0, 1));
            assert_eq!(w.pci & 0x407, 0x406);
        });
    }
}
#[test]
fn a_stream_that_does_not_stop_or_a_lost_function_is_never_reset() {
    let m = Model::new();
    m.change(|w| {
        w.set32(8, 1);
        w.regs[0xa0] = 2;
        w.ignore_stop = Some(0xa0);
    });
    let mut c = controller(&m);
    c.start(budget()).unwrap();
    assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
    assert_eq!(expire(&m, &mut c), Err(Error::Timeout));
    assert_eq!(m.change(|w| (w.resets, w.pci & 4, w.dma_writes)), (0, 0, 0));
    for lost in [false, true] {
        let m = Model::new();
        m.change(|w| {
            if lost {
                w.pci = u16::MAX
            } else {
                w.owned = false
            }
        });
        let mut c = controller(&m);
        assert!(c.start(budget()).is_err());
        assert_eq!(c.stop(budget()), Err(Error::State));
        assert_eq!(c.start(budget()), Err(Error::State));
        assert_eq!(m.change(|w| w.writes), 0);
    }
}
#[test]
fn a_silent_codec_is_left_out_and_the_next_one_still_answers() {
    let m = Model::new();
    m.change(|w| w.present = 5);
    let mut c = controller(&m);
    c.start(budget()).unwrap();
    while step(&m, &mut c).unwrap() != (Progress::Ready { codecs: 5 }) {}
    let ask = Verb::Parameter(Parameter::VendorId);
    m.change(|w| w.silent = true);
    c.command(0, 0, ask, budget()).unwrap();
    assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
    assert_eq!(expire(&m, &mut c), Ok(Progress::Silent));
    m.change(|w| w.silent = false);
    assert_eq!(c.command(0, 0, ask, budget()), Err(Error::Request));
    for _ in 0..300 {
        c.command(2, 0, ask, budget()).unwrap();
        assert_eq!(step(&m, &mut c), Ok(Progress::Response(0x1234_5678)));
    }
}
#[test]
fn a_codec_that_answers_late_is_dropped_once_and_never_mistaken_for_another() {
    for before in [true, false] {
        for commands in [0, 300] {
            let m = Model::new();
            m.change(|w| w.present = 5);
            let mut c = controller(&m);
            c.start(budget()).unwrap();
            while step(&m, &mut c).unwrap() != (Progress::Ready { codecs: 5 }) {}
            let ask = Verb::Parameter(Parameter::VendorId);
            m.change(|w| w.silent = true);
            c.command(0, 0, ask, budget()).unwrap();
            assert_eq!(expire(&m, &mut c), Ok(Progress::Silent));
            m.change(|w| w.silent = false);
            for _ in 0..commands {
                c.command(2, 0, ask, budget()).unwrap();
                assert_eq!(step(&m, &mut c), Ok(Progress::Response(0x1234_5678)));
            }
            if before {
                m.change(|w| w.answer_of(0, 0xdead_beef));
            } else {
                m.change(|w| w.late = Some(0));
            }
            c.command(2, 0, ask, budget()).unwrap();
            // Both are there, and the caller comes after the limit.
            assert_eq!(expire(&m, &mut c), Ok(Progress::Response(0x1234_5678)));
            // It owed one answer, not two.
            m.change(|w| w.late = Some(0));
            c.command(2, 0, ask, budget()).unwrap();
            assert!(step(&m, &mut c).is_err());
        }
    }
}
#[test]
fn an_answer_that_is_there_counts_even_when_the_caller_comes_too_late() {
    let m = Model::new();
    let mut c = controller(&m);
    ready(&m, &mut c);
    c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget())
        .unwrap();
    assert_eq!(expire(&m, &mut c), Ok(Progress::Response(0x1234_5678)));
}
#[test]
fn a_start_that_takes_too_long_never_turns_dma_on() {
    for calls in 0..12 {
        let m = Model::new();
        let mut c = controller(&m);
        c.start(budget()).unwrap();
        if (0..calls).any(|_| step(&m, &mut c).unwrap() != Progress::Pending) {
            return;
        }
        let before = m.change(|w| (w.pci & 4, w.writes));
        assert_eq!(expire(&m, &mut c), Err(Error::Timeout));
        assert_eq!(m.change(|w| (w.pci & 4, w.writes)), before);
    }
}
#[test]
fn the_reset_lasts_100_us_and_a_ring_of_two_has_no_silent_codec() {
    let m = Model::new();
    m.change(|w| w.regs[0x5e] = 0x10);
    let mut c = controller(&m);
    c.start(budget()).unwrap();
    loop {
        m.change(|w| w.now += 7); // The model checks the length.
        if c.poll().unwrap() != Progress::Pending {
            break;
        }
    }
    m.change(|w| w.silent = true);
    c.command(0, 0, Verb::PinSense, budget()).unwrap();
    assert_eq!(expire(&m, &mut c), Err(Error::Timeout));
}
#[test]
fn stop_refuses_another_number_of_streams() {
    let m = Model::new();
    let mut c = controller(&m);
    ready(&m, &mut c);
    m.change(|w| {
        w.regs[0xa0] = 2;
        w.set16(0, 1);
    });
    assert_eq!(c.stop(budget()), Err(Error::Readback));
    assert_eq!(m.change(|w| w.pci & 4), 0);
}
#[test]
fn caps_full_span_and_32bit_bounds_are_checked_before_stream_reads_or_writes() {
    let m = Model::new();
    m.change(|w| w.mmio_limit = 0x80);
    let mut c = Controller::new(m.clone(), Layout::new(0x80, C, R, LIST, SOUND).unwrap(), 7);
    assert_eq!(c.start(budget()), Err(Error::Layout));
    // Only its access to memory went off.
    assert_eq!(m.change(|w| w.writes), 1);
    for fault in 0..5 {
        let m = Model::new();
        m.change(|w| match fault {
            0 => w.regs[3] = 2,
            1 => w.set16(0, 0xffff),
            2 => w.set16(0, 31 << 3),
            3 => w.set16(0, 0x1106),
            _ => w.set16(0, 0x1100),
        });
        let layout = if fault == 4 {
            Layout::new(0x1000, 1 << 32, R, LIST, SOUND).unwrap()
        } else {
            Layout::new(0x80, C, R, LIST, SOUND).unwrap()
        };
        let mut c = Controller::new(m.clone(), layout, 7);
        assert!(c.start(budget()).is_err());
        assert_eq!(m.change(|w| w.writes), 1);
    }
}
#[test]
fn reset_handshakes_and_521us_census_are_distinct() {
    let m = Model::new();
    let mut c = controller(&m);
    ready(&m, &mut c);
    assert!(m.change(|w| w.census_at.iter().all(|t| *t >= 621)));
    assert_eq!(m.change(|w| w.get16(0x4a)), 0);
    assert_eq!(m.change(|w| w.get16(0x58)), 0);
    for fault in 0..4 {
        let m = Model::new();
        m.change(|w| match fault {
            0 => w.reset_stuck = true,
            1 => w.rp_stuck = true,
            2 => w.wp_reset_bad = true,
            _ => w.size_bad = true,
        });
        {
            let mut c = controller(&m);
            c.start(Budget::new(10_000, 30).unwrap()).unwrap();
            let mut failed = false;
            for _ in 0..40 {
                if step(&m, &mut c).is_err() {
                    failed = true;
                    break;
                }
            }
            assert!(failed);
            assert!(c.error().is_some());
            assert_eq!(c.start(budget()), Err(Error::State));
        }
        assert_eq!(m.drops.get(), 0);
    }
}
#[test]
fn interrupt_delivery_masks_and_local_response_status_are_required_before_publication() {
    for fault in 0..4 {
        let m = Model::new();
        let mut c = controller(&m);
        ready(&m, &mut c);
        m.change(|w| match fault {
            0 => w.set32(0x20, 1 << 31),
            1 => w.set16(0x0c, 1),
            2 => w.pci &= !0x400,
            _ => w.regs[0x5c] = 2,
        });
        let before = m.change(|w| w.writes);
        assert_eq!(
            c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget()),
            Err(Error::Readback)
        );
        assert_eq!(m.change(|w| w.writes), before);
        assert_eq!(c.error(), Some(Error::Readback));
        assert_eq!(c.start(budget()), Err(Error::State));
        assert_eq!(
            c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget()),
            Err(Error::State)
        );
    }
}
#[test]
fn typed_commands_wrap_without_touching_ring_canaries_and_stop_never_rearms() {
    let m = Model::new();
    {
        let mut c = controller(&m);
        ready(&m, &mut c);
        for n in 0..260 {
            c.command(
                0,
                (n % 0x80) as u8,
                Verb::Parameter(Parameter::VendorId),
                budget(),
            )
            .unwrap();
            assert_eq!(
                c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget()),
                Err(Error::State)
            );
            assert_eq!(step(&m, &mut c), Ok(Progress::Response(0x1234_5678)));
        }
        m.change(|w| {
            assert!(w.corb[1024..].iter().all(|b| *b == 0xa5));
            assert!(w.rirb[2048..].iter().all(|b| *b == 0xa5));
        });
        c.stop(budget()).unwrap();
        assert_eq!(step(&m, &mut c), Ok(Progress::Stopped));
        assert_eq!(c.start(budget()), Err(Error::State));
        assert_eq!(
            c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget()),
            Err(Error::State)
        );
        assert_eq!(
            m.change(|w| (w.pci & 4, w.regs[0x4c], w.regs[0x5c])),
            (0, 0, 0)
        );
    }
    assert_eq!(m.drops.get(), 0);
}

#[test]
fn asynchronous_completion_between_register_reads_is_not_a_controller_fault() {
    let mut failures = Vec::new();
    for read_edge in [0x4a, 0x58, 0x5d] {
        let m = Model::new();
        {
            let mut c = controller(&m);
            ready(&m, &mut c);
            let published = m.change(|w| {
                w.complete_after_read = Some(read_edge);
                w.queue_writes
            });
            c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget())
                .unwrap();
            m.change(|w| {
                assert_eq!(w.deferred_wp, Some(1));
                assert_eq!(w.completion_edges, 0, "completion happened at publication");
                assert_eq!((w.get16(0x4a), w.get16(0x58), w.regs[0x5d]), (0, 0, 0));
            });
            let mut outcome = Ok(Progress::Pending);
            for _ in 0..4 {
                outcome = step(&m, &mut c);
                if outcome != Ok(Progress::Pending) {
                    break;
                }
            }
            if outcome == Ok(Progress::Response(0x1234_5678)) {
                assert_eq!(c.error(), None);
                assert_eq!(c.poll(), Err(Error::State), "duplicate response delivery");
                assert_eq!(c.error(), None);
                c.stop(budget()).unwrap();
                assert_eq!(step(&m, &mut c), Ok(Progress::Stopped));
            } else {
                // Collect both legitimate race edges before reporting the regression;
                // a failed controller is retained, never caught and reused.
                failures.push((read_edge, outcome, c.error()));
            }
            m.change(|w| {
                assert_eq!(w.completion_edges, 1);
                assert_eq!(w.deferred_wp, None);
                assert_eq!(w.queue_writes, published + 1, "command was published again");
                assert!(w.corb[1024..].iter().all(|b| *b == 0xa5));
                assert!(w.rirb[2048..].iter().all(|b| *b == 0xa5));
            });
        }
        assert_eq!(
            m.drops.get(),
            0,
            "completion race released adapter ownership"
        );
    }
    assert!(
        failures.is_empty(),
        "legitimate completion races: {failures:?}"
    );
}
/// A poll after the deadline of the current operation.
fn expire(m: &Model, c: &mut Controller<Model>) -> Result<Progress, Error> {
    m.change(|w| w.now += 100_001);
    c.poll()
}
#[test]
fn a_response_that_never_reached_memory_is_never_delivered() {
    // Before and after the ring wraps, where an old response is in the slot.
    for commands in [0, 300] {
        for arrives in [false, true] {
            let m = Model::new();
            let mut c = controller(&m);
            ready(&m, &mut c);
            for _ in 0..commands {
                c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget())
                    .unwrap();
                assert_eq!(step(&m, &mut c), Ok(Progress::Response(0x1234_5678)));
            }
            m.change(|w| w.lose_response = true);
            c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget())
                .unwrap();
            assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
            if arrives {
                m.change(|w| {
                    let at = usize::from(w.get16(0x58)) * 8;
                    w.rirb[at..at + 8].copy_from_slice(&0x9abc_def0u64.to_le_bytes());
                });
                assert_eq!(step(&m, &mut c), Ok(Progress::Response(0x9abc_def0)));
            } else {
                assert_eq!(expire(&m, &mut c), Err(Error::Timeout));
                assert_eq!(c.error(), Some(Error::Timeout));
            }
        }
    }
}
#[test]
fn a_status_bit_without_a_response_is_acknowledged_and_never_a_response() {
    let m = Model::new();
    let mut c = controller(&m);
    ready(&m, &mut c);
    m.change(|w| {
        w.regs[0x5d] = 1;
        w.complete_after_read = Some(u64::MAX); // Hold the completion back.
    });
    c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget())
        .unwrap();
    assert_eq!(m.change(|w| w.regs[0x5d]), 0);
    m.change(|w| w.regs[0x5d] = 1);
    assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
    m.change(|w| w.complete_after_read = Some(0x58));
    assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
    assert_eq!(step(&m, &mut c), Ok(Progress::Response(0x1234_5678)));
    assert_eq!(m.change(|w| w.regs[0x5d]), 0);
}
#[test]
fn engines_that_start_and_stop_late_are_waited_for() {
    for engine in [0x4c, 0x5c] {
        let m = Model::new();
        let mut c = controller(&m);
        c.start(budget()).unwrap();
        while m.change(|w| w.engine_starts) < 2 {
            assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
        }
        m.change(|w| w.engine_lag = Some(engine));
        assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
        assert_eq!(step(&m, &mut c), Ok(Progress::Ready { codecs: 1 }));
        c.stop(budget()).unwrap();
        m.change(|w| w.engine_lag = Some(engine));
        assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
        assert_eq!(step(&m, &mut c), Ok(Progress::Stopped));
    }
}
#[test]
fn stop_takes_dma_away_before_it_reads_the_capabilities() {
    let m = Model::new();
    let mut c = controller(&m);
    ready(&m, &mut c);
    m.change(|w| w.set16(0, 0xffff));
    assert_eq!(c.stop(budget()), Err(Error::Unsupported));
    assert_eq!(
        m.change(|w| (w.pci & 4, w.regs[0x4c], w.regs[0x5c])),
        (0, 0, 0)
    );
}
#[test]
fn a_delay_while_reading_the_reset_bit_does_not_shorten_the_census_wait() {
    let m = Model::new();
    m.change(|w| w.crst_delay = 500);
    let mut c = controller(&m);
    ready(&m, &mut c);
    assert!(m.change(|w| w.census_at[0] - w.crst_seen) >= 521);
}
#[test]
fn malformed_targets_do_not_publish_and_response_faults_are_terminal() {
    let m = Model::new();
    let mut c = controller(&m);
    ready(&m, &mut c);
    let writes = m.change(|w| w.writes);
    for (codec, node) in [(15, 0), (1, 0), (0, 128)] {
        assert_eq!(
            c.command(
                codec,
                node,
                Verb::Parameter(Parameter::SubNodeCount),
                budget()
            ),
            Err(Error::Request)
        );
    }
    assert_eq!(m.change(|w| w.writes), writes);
    for ext in [1, 16, 32, u32::MAX - 1] {
        let m = Model::new();
        {
            let mut c = controller(&m);
            ready(&m, &mut c);
            m.change(|w| w.ext = Some(ext));
            c.command(0, 0, Verb::Parameter(Parameter::RevisionId), budget())
                .unwrap();
            assert_eq!(step(&m, &mut c), Err(Error::Response));
            assert_eq!(
                c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget()),
                Err(Error::State)
            );
        }
        assert_eq!(m.drops.get(), 0);
    }
}
#[test]
fn index_overrun_correlation_and_idle_response_faults_never_look_ready() {
    for fault in 0..6 {
        let m = Model::new();
        let mut c = controller(&m);
        ready(&m, &mut c);
        m.change(|w| match fault {
            0 => w.burst = 2,
            1 => w.corb_stall = true,
            _ => {}
        });
        c.command(
            0,
            0,
            Verb::Parameter(Parameter::FunctionGroupType),
            budget(),
        )
        .unwrap();
        m.change(|w| match fault {
            2 => w.set16(0x58, 256),
            3 => w.regs[0x5d] |= 4,
            4 => w.set16(0x48, 256),
            5 => w.set16(0x4a, 0x8000),
            _ => {}
        });
        if fault == 1 {
            // The pointer may still move, so only the deadline makes this a fault.
            assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
            assert_eq!(expire(&m, &mut c), Err(Error::Timeout));
        } else {
            assert!(step(&m, &mut c).is_err());
        }
        assert!(c.error().is_some());
    }
    let m = Model::new();
    let mut c = controller(&m);
    ready(&m, &mut c);
    m.change(|w| w.set16(0x58, 1));
    let writes = m.change(|w| w.writes);
    assert_eq!(
        c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget()),
        Err(Error::Index)
    );
    assert_eq!(m.change(|w| w.writes), writes);
}
#[test]
fn clock_poll_budget_timeout_and_ownership_uncertainty_are_retained() {
    assert_eq!(Budget::new(0, 1), Err(Error::Budget));
    assert_eq!(Budget::new(1, 0), Err(Error::Budget));
    for fault in 0..4 {
        let m = Model::new();
        {
            let mut c = controller(&m);
            ready(&m, &mut c);
            m.change(|w| w.silent = true);
            c.command(
                0,
                0,
                Verb::Parameter(Parameter::VendorId),
                Budget::new(1000, 1).unwrap(),
            )
            .unwrap();
            match fault {
                0 => m.change(|w| w.now -= 1),
                1 => m.change(|w| {
                    w.set16(0x4a, 0); // The command never left.
                    w.now += 1001;
                }),
                2 => {
                    m.change(|w| w.set16(0x4a, 0));
                    assert_eq!(c.poll(), Ok(Progress::Pending));
                }
                _ => m.change(|w| w.owned = false),
            }
            assert_eq!(
                c.poll(),
                Err([
                    Error::Clock,
                    Error::Timeout,
                    Error::Budget,
                    Error::Ownership
                ][fault])
            );
        }
        assert_eq!(m.drops.get(), 0);
    }
    let m = Model::new();
    let mut c = controller(&m);
    c.start(budget()).unwrap();
    m.change(|w| w.lose_on_dma = true);
    for _ in 0..50 {
        if step(&m, &mut c) == Err(Error::Ownership) {
            return;
        }
    }
    panic!("lost ownership did not stop mutation");
}

#[test]
fn uncertain_stop_never_rearms_or_releases_the_adapter() {
    for fault in 0..5 {
        let m = Model::new();
        {
            let mut c = controller(&m);
            ready(&m, &mut c);
            let before = m.change(|w| (w.writes, w.dma_writes, w.queue_writes, w.engine_starts));
            m.change(|w| match fault {
                0 => w.owned = false,
                1 => w.lose_on_stop = true,
                2 => w.ignore_stop = Some(0x4c),
                3 => w.ignore_stop = Some(0x5c),
                _ => w.ignore_bme_clear = true,
            });
            let expected = match fault {
                0 | 1 => Error::Ownership,
                2 => Error::Timeout,
                _ => Error::Readback,
            };
            let stopped = c.stop(budget());
            if matches!(fault, 2 | 3) {
                // The command was issued, but the subsequent observation is not an ack.
                assert_eq!(stopped, Ok(()));
                if fault == 2 {
                    assert_eq!(step(&m, &mut c), Ok(Progress::Pending));
                    assert_eq!(expire(&m, &mut c), Err(expected));
                } else {
                    assert_eq!(step(&m, &mut c), Err(expected));
                }
            } else {
                assert_eq!(stopped, Err(expected));
            }
            assert_eq!(c.error(), Some(expected));
            assert_eq!(c.poll(), Err(expected));
            m.change(|w| {
                assert_eq!(
                    (w.dma_writes, w.queue_writes, w.engine_starts),
                    (before.1, before.2, before.3)
                );
                match fault {
                    0 => assert_eq!(w.writes, before.0, "lost owner still mutated hardware"),
                    1 => {
                        assert_eq!(
                            w.writes,
                            before.0 + 1,
                            "mutation continued after lost ownership"
                        );
                        assert_eq!((w.regs[0x4c], w.regs[0x5c], w.pci & 4), (0, 3, 4));
                    }
                    2 => assert_eq!(w.regs[0x4c], 2),
                    3 => assert_eq!(w.regs[0x5c], 3),
                    _ => assert_eq!(w.pci & 4, 4),
                }
            });
            let after = m.change(|w| (w.writes, w.dma_writes, w.queue_writes, w.engine_starts));
            assert_eq!(
                c.command(0, 0, Verb::Parameter(Parameter::VendorId), budget()),
                Err(Error::State)
            );
            assert_eq!(c.start(budget()), Err(Error::State));
            assert_eq!(m.change(|w| w.writes), after.0);
            // An optional further stop observation is never a restart/release. Faults
            // stay present; retries may write stop controls, but no DMA or queue data.
            let retry = c.stop(budget());
            if retry.is_ok() {
                let last = if fault == 2 { expire } else { step };
                assert_eq!(last(&m, &mut c), Err(expected));
            } else {
                assert_eq!(retry, Err(expected));
            }
            m.change(|w| {
                assert_eq!(
                    (w.dma_writes, w.queue_writes, w.engine_starts),
                    (after.1, after.2, after.3)
                );
                if fault <= 1 {
                    assert_eq!(w.writes, after.0);
                }
            });
            assert_eq!(c.error(), Some(expected));
        }
        assert_eq!(m.drops.get(), 0, "failed stop released its owning adapter");
    }
}

//! A first look at a disk (`look-only`) writes nothing to it: every command that reaches the
//! controller and every register write is recorded.
//!
//! `cargo +1.101.0 test --locked -p nvme-driver --features look-only`
#![cfg(feature = "look-only")]
mod model;

use model::{Controller, Host as Bus};
use nvme_driver::{Access, Disk, Error, Guarded, Host, Limits, Page};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const LIMIT: u64 = 1_000;
/// Identify and Get Features.
const ALLOWED: [u8; 2] = [0x06, 0x0a];

type Writes = Rc<RefCell<Vec<(u64, u32)>>>;

#[derive(Clone)]
struct Recorded {
    bus: Bus,
    writes: Writes,
}
impl Access for Recorded {
    fn register_bytes(&self) -> u64 {
        self.bus.register_bytes()
    }
    fn read32(&self, offset: u64) -> u32 {
        self.bus.read32(offset)
    }
    fn write32(&mut self, offset: u64, value: u32) {
        self.writes.borrow_mut().push((offset, value));
        self.bus.write32(offset, value);
    }
    fn physical(&self, page: Page) -> u64 {
        self.bus.physical(page)
    }
    fn load32(&self, page: Page, offset: usize) -> u32 {
        self.bus.load32(page, offset)
    }
    fn load(&self, page: Page, offset: usize, bytes: &mut [u8]) {
        self.bus.load(page, offset, bytes);
    }
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]) {
        self.bus.store(page, offset, bytes);
    }
    fn clear(&mut self, page: Page) {
        self.bus.clear(page);
    }
    fn barrier(&self) {
        self.bus.barrier();
    }
}

struct Kernel {
    access: Recorded,
    strayed: Rc<Cell<bool>>,
    header_bytes: Rc<RefCell<Option<usize>>>,
}
impl Host for Kernel {
    type Access = Recorded;
    fn access(&mut self) -> Recorded {
        self.access.clone()
    }
    fn bus_mastering(&mut self, on: bool) -> bool {
        self.access.bus.0.borrow_mut().mastering = on;
        true
    }
    fn contained(&mut self) -> bool {
        !self.strayed.get()
    }
    fn close(&mut self) -> bool {
        self.access.bus.0.borrow_mut().mastering = false;
        true
    }
    fn expected(&mut self, _: &Disk, _: u32, header: &[u8]) -> bool {
        *self.header_bytes.borrow_mut() = Some(header.len());
        true
    }
}

struct Look {
    strayed: Rc<Cell<bool>>,
    bus: Bus,
    writes: Writes,
    header_bytes: Rc<RefCell<Option<usize>>>,
    disk: Guarded<Kernel>,
}
fn look(controller: Controller) -> Look {
    let bus = Bus::new(controller);
    let (writes, header_bytes) = (Writes::default(), Rc::default());
    let access = Recorded {
        bus: bus.clone(),
        writes: writes.clone(),
    };
    let strayed = Rc::<Cell<bool>>::default();
    let kernel = Kernel {
        access,
        strayed: Rc::clone(&strayed),
        header_bytes: Rc::clone(&header_bytes),
    };
    Look {
        strayed,
        bus,
        writes,
        header_bytes,
        disk: Guarded::new(kernel, 0, LIMIT),
    }
}
impl Look {
    fn start(&mut self) -> Result<(), Error> {
        for now in 0..=LIMIT {
            if self.disk.poll(now)? {
                return Ok(());
            }
        }
        panic!("no end within the limit");
    }
    fn stop(&mut self) -> Result<(), Error> {
        let device = self.disk.controller().unwrap();
        let mut result = device.begin_shutdown(LIMIT).map(|()| false);
        for now in LIMIT..=LIMIT + 60_000 {
            if result != Ok(false) {
                break;
            }
            result = device.poll_shutdown(now);
        }
        self.disk.close(LIMIT);
        assert!(self.disk.controller().is_none() && self.disk.revoked());
        assert!(!self.bus.0.borrow().mastering);
        result.map(|done| assert!(done, "no end within the limit"))
    }
    /// Nothing but the start and stop of the controller, its one admin queue and its two
    /// doorbells was written, and nothing but the two harmless commands was sent.
    fn wrote_nothing(&self) {
        for &(offset, value) in self.writes.borrow().iter() {
            match offset {
                // CC: off, the fixed settings, and those with the notice of a shutdown.
                0x14 => assert!(
                    matches!(value & !1, 0 | 0x46_0000 | 0x46_4000),
                    "CC {value:#x}"
                ),
                // AQA, ASQ and ACQ.
                0x24..0x38 => {}
                // Doorbells of queue 0; those of queue 1 would be at 0x1008 and 0x100c.
                0x1000 | 0x1004 => {}
                _ => panic!("register {offset:#x} = {value:#x}"),
            }
        }
        let controller = self.bus.0.borrow();
        assert!(!controller.opcodes.is_empty());
        for &(queue, opcode) in &controller.opcodes {
            assert!(
                queue == 0 && ALLOWED.contains(&opcode),
                "command {opcode:#x} in queue {queue}"
            );
        }
        assert!(controller.medium.is_empty() && controller.cached.is_empty());
    }
}

#[test]
fn a_look_from_start_to_shutdown_sends_only_questions() {
    for (shift, blocks) in [(9, 1000), (12, 125)] {
        for running in [false, true] {
            let mut controller = Controller::new(shift, blocks);
            controller.controller[77] = 5;
            if running {
                (controller.cc, controller.csts) = (0x46_0001, 1);
            }
            let mut look = look(controller);
            assert_eq!(look.start(), Ok(()));
            // The disk was not read either.
            assert_eq!(*look.header_bytes.borrow(), Some(0));
            let device = look.disk.device().unwrap();
            let disk = device.disk().unwrap();
            assert_eq!((disk.capacity, disk.sector_bytes), (1000, 1 << shift));
            assert_eq!(
                device.limits(),
                Some(Limits {
                    ready_ms: 5_000,
                    shutdown_ms: 5_000,
                    largest_transfer: 5
                })
            );
            assert_eq!(look.stop(), Ok(()));
            look.wrote_nothing();
        }
    }
}

#[test]
fn a_refusal_or_a_silent_controller_leads_to_no_other_command() {
    // Identify is refused; Get Features is refused, which only leaves the cache unknown.
    for (opcode, result) in [(0x06, Err(Error::Io)), (0x0a, Ok(()))] {
        let mut controller = Controller::new(9, 1000);
        controller.refuse_admin = Some((opcode, 0x06));
        let mut look = look(controller);
        assert_eq!(look.start(), result);
        assert_eq!(look.bus.0.borrow().mastering, result.is_ok());
        // It still hears that the power goes off.
        assert_eq!(look.stop(), Ok(()));
        assert_eq!(look.bus.0.borrow().csts >> 2 & 3, 2);
        look.wrote_nothing();
    }
    // It answers no question at all.
    let mut controller = Controller::new(9, 1000);
    controller.silent_admin = true;
    let mut unanswered = look(controller);
    assert_eq!(unanswered.start(), Err(Error::Timeout));
    assert_eq!(unanswered.stop(), Ok(()));
    unanswered.wrote_nothing();
    // It never becomes ready, so there is nobody to tell.
    let mut controller = Controller::new(9, 1000);
    controller.follows = false;
    let mut dead = look(controller);
    assert_eq!(dead.start(), Err(Error::Timeout));
    assert_eq!(dead.stop(), Err(Error::Offline));
    // The firmware left it on, and it does not follow the stop: it is not switched on again.
    let mut controller = Controller::new(9, 1000);
    (controller.cc, controller.csts) = (0x46_0001, 1);
    controller.follows = false;
    let mut stubborn = look(controller);
    assert_eq!(stubborn.start(), Err(Error::Timeout));
    assert_eq!(stubborn.stop(), Err(Error::Offline));
    assert_eq!(*stubborn.writes.borrow(), [(0x14, 0x46_0000)]);
    // It tried to reach other memory just after the start: it loses that, and is told as well.
    let mut strayed = look(Controller::new(9, 1000));
    assert_eq!(strayed.start(), Ok(()));
    strayed.strayed.set(true);
    assert!(strayed.disk.device().is_none() && !strayed.bus.0.borrow().mastering);
    assert_eq!(strayed.stop(), Ok(()));
    strayed.wrote_nothing();
    // It does not answer the shutdown.
    let mut controller = Controller::new(9, 1000);
    controller.shuts_down = false;
    let mut look = look(controller);
    assert_eq!(look.start(), Ok(()));
    assert_eq!(look.stop(), Err(Error::Timeout));
    look.wrote_nothing();
    // The notice is the last thing it hears: it may still be saving its own tables.
    assert_eq!(look.writes.borrow().last(), Some(&(0x14, 0x46_4001)));
}

//! A disk opens only when it is the expected one, against the model of a controller.
#![cfg(not(feature = "look-only"))]
mod model;

use model::{Controller, Fault, Host as Bus};
use nvme_driver::{Completion, Disk, Error, Guarded, Host, Operation};
use std::cell::RefCell;
use std::rc::Rc;

const LIMIT: u64 = 1_000;
const READ: (u16, u8) = (1, 2);

#[derive(Default)]
struct Seen {
    /// The bridges do not close.
    stays_open: bool,
    closed: usize,
    checks: Vec<(u64, u32, Vec<u8>)>,
    wanted: bool,
    /// Turning bus mastering to this value fails.
    broken: Option<bool>,
    /// The controller tried to reach memory that is not its own.
    strayed: bool,
    /// It does that before this check from now.
    stray_at_check: Option<u32>,
}
struct Kernel {
    bus: Bus,
    seen: Rc<RefCell<Seen>>,
}
impl Host for Kernel {
    type Access = Bus;
    fn access(&mut self) -> Bus {
        assert!(!self.bus.0.borrow().mastering);
        self.bus.clone()
    }
    fn bus_mastering(&mut self, on: bool) -> bool {
        if self.seen.borrow().broken == Some(on) {
            return false;
        }
        let mut controller = self.bus.0.borrow_mut();
        // It may reach memory only after it was seen to stop.
        assert!(!on || (controller.cc & 1, controller.csts & 1) == (0, 0));
        controller.mastering = on;
        true
    }
    fn contained(&mut self) -> bool {
        let mut seen = self.seen.borrow_mut();
        if let Some(checks) = &mut seen.stray_at_check {
            *checks -= 1;
            if *checks == 0 {
                (seen.strayed, seen.stray_at_check) = (true, None);
            }
        }
        !seen.strayed
    }
    fn close(&mut self) -> bool {
        let mut seen = self.seen.borrow_mut();
        seen.closed += 1;
        if seen.stays_open {
            return false;
        }
        self.bus.0.borrow_mut().mastering = false;
        true
    }
    fn expected(&mut self, disk: &Disk, namespace: u32, header: &[u8]) -> bool {
        let mut seen = self.seen.borrow_mut();
        seen.checks
            .push((disk.capacity, namespace, header.to_vec()));
        seen.wanted
    }
}

fn guarded(controller: Controller) -> (Bus, Rc<RefCell<Seen>>, Guarded<Kernel>) {
    let bus = Bus::new(controller);
    let seen = Rc::new(RefCell::new(Seen {
        wanted: true,
        ..Seen::default()
    }));
    let kernel = Kernel {
        bus: bus.clone(),
        seen: seen.clone(),
    };
    (bus, seen, Guarded::new(kernel, 0, LIMIT))
}
/// Polls to the end of a start that began at `from`.
fn finish(disk: &mut Guarded<Kernel>, from: u64) -> Result<(), Error> {
    for now in from..=from + LIMIT {
        assert!(disk.device().is_none(), "open before the check");
        if disk.poll(now)? {
            return Ok(());
        }
    }
    panic!("no end within the limit");
}
fn is_closed(bus: &Bus, seen: &Rc<RefCell<Seen>>, disk: &mut Guarded<Kernel>) {
    assert_eq!(seen.borrow().closed, 1);
    assert!(!bus.0.borrow().mastering);
    let writes = bus.0.borrow().writes;
    disk.restart(5_000);
    assert_eq!(disk.poll(5_000), Err(Error::Offline));
    assert!(disk.device().is_none());
    assert_eq!(bus.0.borrow().writes, writes);
    assert_eq!(seen.borrow().closed, 1);
}

#[test]
fn a_controller_that_runs_already_stops_before_it_gets_dma() {
    for (shift, blocks) in [(9, 1000), (12, 125)] {
        let mut controller = Controller::new(shift, blocks);
        (controller.cc, controller.csts) = (0x46_0001, 1);
        controller.mastering = true;
        let block = 1usize << shift;
        controller.medium.insert(1, vec![0x5a; block]);
        let (bus, seen, mut disk) = guarded(controller);
        assert_eq!(finish(&mut disk, 0), Ok(()));
        assert_eq!(seen.borrow().checks, [(1000, 1, vec![0x5a; block])]);
        assert_eq!(seen.borrow().closed, 0);
        assert!(bus.0.borrow().mastering);
        assert!(disk.device().is_some());
    }
}

#[test]
fn rejected_geometry_is_available_only_after_revocation() {
    for stays_open in [false, true] {
        let (_, seen, mut disk) = guarded(Controller::new(12, 125));
        seen.borrow_mut().stays_open = stays_open;
        seen.borrow_mut().wanted = false;
        assert_eq!(disk.rejected_sector_bytes(), None);
        assert_eq!(finish(&mut disk, 0), Err(Error::Invalid));
        assert!(disk.device().is_none());
        assert_eq!(disk.rejected_sector_bytes(), (!stays_open).then_some(4096));
    }
}

#[test]
fn another_disk_gets_one_read_and_nothing_else() {
    let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
    seen.borrow_mut().wanted = false;
    assert_eq!(finish(&mut disk, 0), Err(Error::Invalid));
    let sent: Vec<_> = bus.0.borrow().opcodes.clone();
    assert_eq!(sent.iter().filter(|(queue, _)| *queue == 1).count(), 1);
    assert_eq!(sent.last(), Some(&READ));
    is_closed(&bus, &seen, &mut disk);
}

#[test]
fn the_disk_is_checked_again_after_each_restart() {
    let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
    assert_eq!(finish(&mut disk, 0), Ok(()));
    for round in 1..4 {
        disk.restart(round * 2_000);
        assert!(!bus.0.borrow().mastering);
        assert_eq!(finish(&mut disk, round * 2_000), Ok(()));
        assert_eq!(seen.borrow().checks.len() as u64, round + 1);
    }
    // The kernel compares size and table; the driver keeps the names, which stay secret.
    for (number, size) in [(4, 1000), (7, 2000)] {
        let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
        assert_eq!(finish(&mut disk, 0), Ok(()));
        let mut other = Controller::new(9, size);
        if size == 1000 {
            other.controller[number] ^= 1;
        } else {
            seen.borrow_mut().wanted = false;
        }
        bus.0.borrow_mut().replace(other);
        disk.restart(2_000);
        assert_eq!(finish(&mut disk, 2_000), Err(Error::Invalid));
        is_closed(&bus, &seen, &mut disk);
    }
}

#[test]
fn a_fault_ends_in_a_restart_or_a_closed_disk() {
    let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
    assert_eq!(finish(&mut disk, 0), Ok(()));
    bus.0.borrow_mut().fault = Some(Fault::Silent);
    let device = disk.device().unwrap();
    let write = Operation::Write {
        sector: 40,
        count: 1,
    };
    device.submit(write, Some(&[1; 512]), 10).unwrap();
    assert_eq!(device.poll_into(10, &mut []), Ok(None));
    bus.0.borrow_mut().fault = None;
    disk.restart(20);
    assert_eq!(finish(&mut disk, 20), Ok(()));
    let device = disk.device().unwrap();
    let mut bytes = [0; 512];
    let read = Operation::Read {
        sector: 1,
        offset: 0,
        length: 512,
    };
    device.submit(read, None, 30).unwrap();
    assert_eq!(
        device.poll_into(30, &mut bytes),
        Ok(Some(Completion::Success))
    );
    bus.0.borrow_mut().removed = true;
    disk.restart(40);
    assert_eq!(finish(&mut disk, 40), Err(Error::Offline));
    is_closed(&bus, &seen, &mut disk);
}

#[test]
fn the_limit_of_the_kernel_ends_a_start() {
    let begin = |change: fn(&mut Controller)| {
        let mut controller = Controller::new(9, 1000);
        // It asks for 127 s.
        controller.cap |= 0xff << 24;
        change(&mut controller);
        guarded(controller)
    };
    for change in [
        // It never stops.
        (|c| {
            (c.cc, c.csts) = (0x46_0001, 1);
            c.stuck = true;
        }) as fn(&mut Controller),
        // It never becomes ready.
        |c| c.follows = false,
        // It never answers the read of the table.
        |c| c.fault = Some(Fault::Silent),
    ] {
        let (bus, seen, mut disk) = begin(change);
        for now in 0..LIMIT {
            assert_eq!(disk.poll(now), Ok(false));
        }
        assert_eq!(disk.poll(LIMIT), Err(Error::Timeout));
        is_closed(&bus, &seen, &mut disk);
    }
}

#[test]
fn no_start_when_bus_mastering_does_not_follow() {
    for on in [false, true] {
        let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
        seen.borrow_mut().broken = Some(on);
        assert_eq!(finish(&mut disk, 0), Err(Error::Io));
        assert!(bus.0.borrow().opcodes.is_empty());
        assert_eq!(seen.borrow().closed, 1);
    }
    let (_, seen, mut disk) = guarded(Controller::new(9, 1000));
    assert_eq!(finish(&mut disk, 0), Ok(()));
    seen.borrow_mut().broken = Some(false);
    disk.restart(10);
    assert_eq!(disk.poll(10), Err(Error::Offline));
    assert_eq!(seen.borrow().closed, 1);
}

#[test]
fn an_unreadable_table_is_no_table() {
    let mut controller = Controller::new(9, 1000);
    controller.fault = Some(Fault::Status(0x281));
    let (bus, seen, mut disk) = guarded(controller);
    assert_eq!(finish(&mut disk, 0), Err(Error::Io));
    assert!(seen.borrow().checks.is_empty());
    is_closed(&bus, &seen, &mut disk);
}

#[test]
fn a_disk_that_shut_down_is_closed_without_a_reset() {
    let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
    assert_eq!(finish(&mut disk, 0), Ok(()));
    let device = disk.device().unwrap();
    device.begin_shutdown(10).unwrap();
    while !device.poll_shutdown(10).unwrap() {}
    let writes = bus.0.borrow().writes;
    disk.close(10);
    assert_eq!(bus.0.borrow().writes, writes);
    is_closed(&bus, &seen, &mut disk);

    // One that does not answer, also not about its queues, can still be saving its own tables.
    for silent in [false, true] {
        let mut controller = Controller::new(9, 1000);
        controller.shuts_down = false;
        let (bus, seen, mut disk) = guarded(controller);
        assert_eq!(finish(&mut disk, 0), Ok(()));
        bus.0.borrow_mut().silent_admin = silent;
        let device = disk.device().unwrap();
        device.begin_shutdown(10).unwrap();
        let error = (10..).find_map(|now| device.poll_shutdown(now).err());
        assert_eq!(error, Some(Error::Timeout));
        let writes = bus.0.borrow().writes;
        disk.close(10);
        assert_eq!(bus.0.borrow().writes, writes);
        is_closed(&bus, &seen, &mut disk);
    }
}

#[test]
fn closing_a_disk_in_use_stops_the_controller() {
    let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
    assert_eq!(finish(&mut disk, 0), Ok(()));
    assert_eq!(bus.0.borrow().cc & 1, 1);
    disk.close(10);
    assert_eq!(bus.0.borrow().cc & 1, 0);
    is_closed(&bus, &seen, &mut disk);
}

#[test]
fn a_controller_that_keeps_its_way_to_memory_is_reported() {
    for stays_open in [false, true] {
        let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
        seen.borrow_mut().stays_open = stays_open;
        assert_eq!(finish(&mut disk, 0), Ok(()));
        assert!(!disk.revoked());
        disk.close(10);
        assert_eq!(disk.revoked(), !stays_open);
        assert_eq!(bus.0.borrow().mastering, stays_open);
        assert!(disk.device().is_none());
        assert_eq!(disk.poll(10), Err(Error::Offline));
    }
}

#[test]
fn a_controller_that_leaves_its_memory_during_a_start_is_closed() {
    // At each step of the start, also of a second one, until the start is over first.
    for again in [false, true] {
        let mut steps = 0;
        loop {
            let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
            let from = if again { 2_000 } else { 0 };
            if again {
                assert_eq!(finish(&mut disk, 0), Ok(()));
                disk.restart(from);
            }
            let checks = seen.borrow().checks.len();
            let started = (0..steps).any(|step| disk.poll(from + step).unwrap());
            seen.borrow_mut().strayed = true;
            if started {
                break;
            }
            assert_eq!(disk.poll(from + steps), Err(Error::Io), "step {steps}");
            assert_eq!(seen.borrow().checks.len(), checks);
            is_closed(&bus, &seen, &mut disk);
            steps += 1;
        }
        assert!(steps > 1);
    }
}

#[test]
fn a_controller_that_leaves_its_memory_in_use_gives_no_result() {
    let read = Operation::Read {
        sector: 1,
        offset: 0,
        length: 512,
    };
    for (operation, data) in [(read, None), (Operation::Flush, None)] {
        for strayed in [false, true] {
            let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
            assert_eq!(finish(&mut disk, 0), Ok(()));
            let device = disk.device().unwrap();
            device.submit(operation, data, 10).unwrap();
            seen.borrow_mut().strayed = strayed;
            let result = disk.completion(10, &mut [0; 512]);
            if strayed {
                assert_eq!(result, Err(Error::Offline));
                is_closed(&bus, &seen, &mut disk);
            } else {
                assert_eq!(result, Ok(Some(Completion::Success)));
                assert!(disk.device().is_some());
            }
        }
    }
    // It leaves its memory between the check and the end of the request.
    let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
    assert_eq!(finish(&mut disk, 0), Ok(()));
    disk.device().unwrap().submit(read, None, 10).unwrap();
    seen.borrow_mut().stray_at_check = Some(2);
    assert_eq!(disk.completion(10, &mut [0; 512]), Err(Error::Io));
    is_closed(&bus, &seen, &mut disk);
}

#[test]
fn a_controller_that_left_its_memory_does_not_start_again() {
    let (bus, seen, mut disk) = guarded(Controller::new(9, 1000));
    assert_eq!(finish(&mut disk, 0), Ok(()));
    seen.borrow_mut().strayed = true;
    assert!(disk.device().is_none());
    is_closed(&bus, &seen, &mut disk);
}

#[test]
fn a_range_gives_no_answer_after_the_controller_strayed_and_is_wiped_at_the_close() {
    let mut controller = Controller::new(9, 1000);
    controller.range = vec![0; nvme_driver::RANGE_PAGES * nvme_driver::PAGE_BYTES];
    let (bus, seen, mut disk) = guarded(controller);
    finish(&mut disk, 0).unwrap();
    let zero = Operation::Zero {
        sector: 0,
        count: 256,
    };
    let mut answer = [7];
    disk.device().unwrap().submit(zero, None, 0).unwrap();
    assert_eq!(
        disk.completion(0, &mut answer),
        Ok(Some(Completion::Success))
    );
    assert_eq!(answer, [1]);
    // Before the answer is used the controller has reached for other memory.
    disk.device().unwrap().submit(zero, None, 0).unwrap();
    assert!(bus.0.borrow().range.iter().all(|byte| *byte == 0));
    seen.borrow_mut().stray_at_check = Some(2);
    assert_eq!(disk.completion(0, &mut answer), Err(Error::Io));
    assert_eq!(answer, [0], "nothing of a refused answer is left");
    assert!(disk.revoked() && disk.device().is_none());
    assert!(bus.0.borrow().range.iter().all(|byte| *byte == 0xff));
}

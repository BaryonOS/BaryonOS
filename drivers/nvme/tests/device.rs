//! The driver against a model of a controller, correct and faulty.
#![cfg(not(feature = "look-only"))]
mod model;

use model::{Controller, Fault, Host};
#[cfg(target_arch = "x86_64")]
use nvme_driver::{Access, Mapped};
use nvme_driver::{Completion, Device, Error, Operation, Page, WriteCache, COMMAND_LIMIT_MS};

type Outcome = Result<Option<Completion>, Error>;

fn read(sector: u64, count: u64) -> Operation {
    let length = count * 512;
    Operation::Read {
        sector,
        offset: 0,
        length,
    }
}
fn write(sector: u64, count: u64) -> Operation {
    Operation::Write { sector, count }
}
fn try_start(host: &Host) -> Result<Device<Host>, Error> {
    let mut device = Device::start(host.clone(), 0)?;
    for now in 0..100 {
        if device.poll_start(now)? {
            return Ok(device);
        }
    }
    panic!("the start does not end");
}
fn started(controller: Controller) -> (Host, Device<Host>) {
    let host = Host::new(controller);
    let device = try_start(&host).unwrap_or_else(|error| panic!("{error:?}"));
    (host, device)
}
/// One request to its end; the model answers at once or never.
fn run(device: &mut Device<Host>, operation: Operation, bytes: &mut [u8]) -> Outcome {
    let input = matches!(operation, Operation::Write { .. }).then(|| bytes.to_vec());
    device.submit(operation, input.as_deref(), 0)?;
    device.poll_into(0, bytes)
}
fn reset(device: &mut Device<Host>) {
    device.begin_reset(0);
    assert!((0..5).any(|now| device.poll_reset(now) == Ok(true)));
    assert!(device.reset_acknowledged());
}

#[test]
fn start_reports_the_disk_and_transfers_sectors() {
    for (shift, blocks, capacity) in [(9, 1000, 1000), (12, 125, 1000)] {
        let (host, mut device) = started(Controller::new(shift, blocks));
        let disk = device.disk().unwrap();
        assert_eq!((disk.capacity, disk.sector_bytes), (capacity, 1 << shift));
        assert_eq!(disk.write_cache, WriteCache::On);
        assert!(!disk.write_protected);
        let names = device.identity().unwrap();
        assert_eq!(&names.serial, b"TEST-SERIAL         ");
        assert!(names.model.starts_with(b"TEST MODEL "));
        // More requests than the queue has entries, so that the phase bit turns.
        for round in 0..40u64 {
            let sector = round * 8 % 1000;
            let mut bytes: Vec<u8> = (0..4096).map(|i| (i as u64 * 7 + round) as u8).collect();
            let expected = bytes.clone();
            assert_eq!(
                run(&mut device, write(sector, 8), &mut bytes),
                Ok(Some(Completion::Success))
            );
            bytes.fill(0);
            assert_eq!(
                run(&mut device, read(sector, 8), &mut bytes),
                Ok(Some(Completion::Success))
            );
            assert!(bytes == expected);
        }
        assert!(host.0.borrow().medium.is_empty());
        assert_eq!(
            run(&mut device, Operation::Flush, &mut []),
            Ok(Some(Completion::Success))
        );
        assert!(host.0.borrow().cached.is_empty());
        assert_eq!(device.poll_into(0, &mut []), Ok(None));
        assert_eq!(device.fault(), None);
    }
}

#[test]
fn requests_outside_the_contract_send_nothing() {
    let (host, mut device) = started(Controller::new(9, 100));
    let sent = host.0.borrow().opcodes.len();
    let slice = |offset, length| Operation::Read {
        sector: 0,
        offset,
        length,
    };
    for operation in [
        read(100, 1),
        read(93, 8),
        read(u64::MAX, 1),
        read(u64::MAX - 7, 8),
        read(0, 0),
        read(0, 9),
        slice(500, 13),
        slice(1, 512),
        slice(u64::MAX, 1),
        slice(0, u64::MAX),
        slice(0, 513),
    ] {
        assert_eq!(
            device.submit(operation, None, 0),
            Err(Error::Range),
            "{operation:?}"
        );
    }
    let data = vec![0; 512 * 9];
    for (operation, length) in [
        (write(0, 0), 0),
        (write(0, 9), 512 * 9),
        (write(99, 2), 1024),
    ] {
        assert_eq!(
            device.submit(operation, Some(&data[..length]), 0),
            Err(Error::Range)
        );
    }
    for (operation, input) in [
        (write(0, 1), None),
        (write(0, 1), Some(&data[..511])),
        (write(0, 1), Some(&data[..1024])),
        (read(0, 1), Some(&data[..512])),
        (Operation::Flush, Some(&data[..0])),
    ] {
        assert_eq!(device.submit(operation, input, 0), Err(Error::Invalid));
    }
    assert_eq!(device.publish_prepared(0), Err(Error::Invalid));
    assert_eq!(host.0.borrow().opcodes.len(), sent);
    // The last sector, and a slice, are inside.
    let mut sector = [0; 512];
    assert_eq!(
        run(&mut device, read(99, 1), &mut sector),
        Ok(Some(Completion::Success))
    );
    assert_eq!(
        run(&mut device, slice(500, 12), &mut sector),
        Ok(Some(Completion::Success))
    );
    // One request at a time, and a result only for a buffer that holds it.
    device.submit(read(0, 2), None, 0).unwrap();
    assert!(device.pending());
    assert_eq!(device.submit(read(0, 1), None, 0), Err(Error::Busy));
    assert_eq!(device.poll_into(0, &mut sector), Err(Error::Invalid));
    assert_eq!(
        device.poll_into(0, &mut [0; 1024]),
        Ok(Some(Completion::Success))
    );
}

/// The transfers since `start`: true for a write.
fn transfers(host: &Host, start: usize) -> Vec<bool> {
    let state = host.0.borrow();
    let commands = state.opcodes[start..].iter();
    commands
        .map(|(queue, opcode)| {
            assert_eq!(*queue, 1);
            *opcode == 1
        })
        .collect()
}
/// As `run`, for a request that takes several commands.
fn run_parts(device: &mut Device<Host>, operation: Operation, bytes: &mut [u8]) -> Outcome {
    let input = matches!(operation, Operation::Write { .. }).then(|| bytes.to_vec());
    device.submit(operation, input.as_deref(), 0)?;
    for _ in 0..4 {
        match device.poll_into(0, bytes) {
            Ok(None) => assert!(device.pending()),
            outcome => return outcome,
        }
    }
    panic!("more than four commands");
}

#[test]
fn a_part_of_a_large_sector_keeps_the_rest_of_it() {
    const SECTORS: usize = 32;
    let read_and_write = [false, true];
    for count in 1..=8 {
        for sector in 0..=SECTORS as u64 - count {
            let (host, mut device) = started(Controller::new(12, SECTORS as u64 / 8));
            let old: Vec<u8> = (0..SECTORS * 512)
                .map(|i| (i / 512 * 5 + i) as u8)
                .collect();
            for (i, block) in old.chunks(4096).enumerate() {
                host.0.borrow_mut().medium.insert(i as u64, block.to_vec());
            }
            let start = host.0.borrow().opcodes.len();
            let (from, to) = (sector as usize * 512, (sector + count) as usize * 512);
            let mut data = vec![0; to - from];
            let success = Ok(Some(Completion::Success));
            assert_eq!(
                run_parts(&mut device, read(sector, count), &mut data),
                success
            );
            assert!(data == old[from..to]);
            let parts = (to.div_ceil(4096) - from / 4096).max(1);
            assert_eq!(transfers(&host, start), vec![false; parts]);

            let start = host.0.borrow().opcodes.len();
            let mut new = old.clone();
            new[from..to].iter_mut().for_each(|byte| *byte ^= 0x5a);
            let mut data = new[from..to].to_vec();
            assert_eq!(
                run_parts(&mut device, write(sector, count), &mut data),
                success
            );
            for (i, block) in new.chunks(4096).enumerate() {
                assert!(
                    host.0.borrow().sector(i as u64) == block,
                    "{sector} {count}"
                );
            }
            let sent = transfers(&host, start);
            match parts {
                1 if count == 8 => assert_eq!(sent, [true]),
                1 => assert_eq!(sent, read_and_write),
                _ => assert_eq!(sent, read_and_write.repeat(2)),
            }
        }
    }
    // A slice of one sector, and the end of the disk.
    let (_, mut device) = started(Controller::new(12, 10));
    let slice = Operation::Read {
        sector: 79,
        offset: 500,
        length: 12,
    };
    let mut data = vec![1; 512];
    let outcome = run_parts(&mut device, slice, &mut data);
    assert_eq!(outcome, Ok(Some(Completion::Success)));
    assert_eq!(data, [0; 512]);
    for operation in [read(80, 1), read(73, 8), read(u64::MAX, 1)] {
        assert_eq!(device.submit(operation, None, 0), Err(Error::Range));
    }
}

#[test]
fn a_fault_at_any_command_of_a_request_in_parts_ends_it() {
    // Four commands: read, write, read, write. Two for the read.
    for (operation, commands) in [(write(5, 8), 4), (read(5, 8), 2)] {
        for before in 0..commands {
            for (fault, closes) in [
                (Fault::Status(0x280), false),
                (Fault::Fatal, true),
                (Fault::WrongHead, true),
                (Fault::Removed, true),
            ] {
                let (host, mut device) = started(Controller::new(12, 10));
                let start = host.0.borrow().opcodes.len();
                host.0.borrow_mut().fault = Some(fault);
                host.0.borrow_mut().good_before_fault = before;
                let mut data = [7; 4096];
                let outcome = run_parts(&mut device, operation, &mut data);
                match (closes, operation.is_mutating()) {
                    (false, _) => assert_eq!(outcome, Ok(Some(Completion::Io))),
                    (true, true) => assert_eq!(outcome, Ok(Some(Completion::Unknown))),
                    (true, false) => assert!(outcome.is_err()),
                }
                assert_eq!(data, [7; 4096], "nothing of a failed read");
                assert_eq!(host.0.borrow().opcodes.len() - start, before as usize + 1);
                assert_eq!(device.fault().is_some(), closes);
                assert!(!device.pending());
                if !closes {
                    let again = run_parts(&mut device, operation, &mut data);
                    assert_eq!(again, Ok(Some(Completion::Success)));
                }
            }
        }
    }
    // Each command has its own time limit.
    let (host, mut device) = started(Controller::new(12, 10));
    let data = [1; 1024];
    host.0.borrow_mut().fault = Some(Fault::Silent);
    host.0.borrow_mut().good_before_fault = 1;
    device.submit(write(1, 2), Some(&data), 0).unwrap();
    assert_eq!(device.poll_into(COMMAND_LIMIT_MS, &mut []), Ok(None));
    let last = 2 * COMMAND_LIMIT_MS;
    assert_eq!(device.poll_into(last - 1, &mut []), Ok(None));
    let outcome = device.poll_into(last, &mut []);
    assert_eq!(outcome, Ok(Some(Completion::Unknown)));
}

#[test]
fn a_wrong_answer_is_never_success_and_closes_the_disk() {
    use Fault::*;
    for (fault, reason) in [
        (WrongIdentifier, Error::Protocol),
        (WrongQueue, Error::Protocol),
        (WrongHead, Error::Protocol),
        (Swapped, Error::Protocol),
        (Fatal, Error::Io),
        (SelfReset, Error::Offline),
        (Removed, Error::Offline),
    ] {
        for operation in [read(0, 1), write(0, 1), Operation::Flush] {
            let (host, mut device) = started(Controller::new(9, 100));
            // Earlier requests, so that an earlier identifier exists.
            for _ in 0..9 {
                assert_eq!(
                    run(&mut device, read(1, 1), &mut [0; 512]),
                    Ok(Some(Completion::Success))
                );
            }
            host.0.borrow_mut().fault = Some(fault);
            let mut bytes = [0x5a; 512];
            let outcome = run(&mut device, operation, &mut bytes);
            if operation.is_mutating() {
                assert_eq!(
                    outcome,
                    Ok(Some(Completion::Unknown)),
                    "{fault:?} {operation:?}"
                );
            } else {
                assert_eq!(outcome, Err(reason), "{fault:?}");
                assert_eq!(bytes, [0x5a; 512]);
            }
            assert_eq!(device.fault(), Some(reason));
            closed(&host, &mut device);
        }
    }
}
/// Nothing more is sent, and polling ends.
fn closed(host: &Host, device: &mut Device<Host>) {
    let writes = host.0.borrow().writes;
    assert_eq!(device.poll_into(0, &mut [0; 512]), Err(Error::Offline));
    assert_eq!(device.poll_start(0), Err(Error::Offline));
    assert_eq!(device.submit(read(0, 1), None, 0), Err(Error::Offline));
    assert_eq!(
        device.submit(Operation::Flush, None, 0),
        Err(Error::Offline)
    );
    assert_eq!(device.begin_shutdown(0), Err(Error::Offline));
    assert_eq!(device.poll_shutdown(0), Err(Error::Offline));
    assert_eq!(host.0.borrow().writes, writes);
}

#[test]
fn a_missing_answer_ends_at_the_limit() {
    for fault in [Fault::Silent, Fault::Lost, Fault::WrongPhase] {
        for operation in [read(0, 1), write(0, 1), Operation::Flush] {
            let (host, mut device) = started(Controller::new(9, 100));
            host.0.borrow_mut().fault = Some(fault);
            let bytes = [7; 512];
            let input = matches!(operation, Operation::Write { .. }).then_some(&bytes[..]);
            device.submit(operation, input, 1000).unwrap();
            let mut data = [0; 512];
            // A clock that steps back does not end the wait early.
            for now in [1000, 0, 1000 + COMMAND_LIMIT_MS - 1] {
                assert_eq!(device.poll_into(now, &mut data), Ok(None));
            }
            let outcome = device.poll_into(1000 + COMMAND_LIMIT_MS, &mut data);
            assert_eq!(
                outcome,
                match operation.is_mutating() {
                    true => Ok(Some(Completion::Unknown)),
                    false => Err(Error::Timeout),
                }
            );
            assert_eq!(device.fault(), Some(Error::Timeout));
            closed(&host, &mut device);
        }
    }
}

#[test]
fn an_answer_that_came_in_time_counts_when_the_poll_is_late() {
    let (_, mut device) = started(Controller::new(9, 100));
    device.submit(write(0, 1), Some(&[1; 512]), 0).unwrap();
    assert_eq!(
        device.poll_into(u64::MAX, &mut []),
        Ok(Some(Completion::Success))
    );
}

#[test]
fn a_second_answer_stops_the_next_request() {
    let (host, mut device) = started(Controller::new(9, 100));
    host.0.borrow_mut().fault = Some(Fault::Double);
    assert_eq!(
        run(&mut device, write(0, 1), &mut [1; 512]),
        Ok(Some(Completion::Success))
    );
    let sent = host.0.borrow().opcodes.len();
    assert_eq!(
        device.submit(write(1, 1), Some(&[2; 512]), 0),
        Err(Error::Protocol)
    );
    assert_eq!(host.0.borrow().opcodes.len(), sent);
    closed(&host, &mut device);
}

#[test]
fn a_controller_that_failed_between_requests_gets_none() {
    for (csts, reason) in [
        (3, Error::Io),
        (0, Error::Offline),
        (0b1001, Error::Offline),
        (u32::MAX, Error::Offline),
    ] {
        let (host, mut device) = started(Controller::new(9, 100));
        let sent = host.0.borrow().opcodes.len();
        host.0.borrow_mut().csts = csts;
        assert_eq!(device.submit(write(0, 1), Some(&[1; 512]), 0), Err(reason));
        assert_eq!(host.0.borrow().opcodes.len(), sent);
        assert!(!device.pending());
        closed(&host, &mut device);
    }
}

#[test]
fn a_refused_request_is_reported_and_a_failed_flush_closes() {
    for (status, outcome) in [
        (0x001, Completion::Unsupported),
        (0x002, Completion::Unsupported),
        (0x4002, Completion::Unsupported),
        (0x006, Completion::Io),
        (0x280, Completion::Io),
        (0x281, Completion::Io),
        (0x700, Completion::Io),
        (0x100, Completion::Io),
    ] {
        let (host, mut device) = started(Controller::new(9, 100));
        for operation in [read(0, 1), write(0, 1)] {
            host.0.borrow_mut().fault = Some(Fault::Status(status));
            let mut bytes = [0x5a; 512];
            assert_eq!(run(&mut device, operation, &mut bytes), Ok(Some(outcome)));
            assert_eq!(bytes, [0x5a; 512]);
        }
        assert_eq!(
            run(&mut device, read(0, 1), &mut [0; 512]),
            Ok(Some(Completion::Success))
        );
        host.0.borrow_mut().fault = Some(Fault::Status(status));
        assert_eq!(
            run(&mut device, Operation::Flush, &mut []),
            Ok(Some(Completion::Unknown))
        );
        assert_eq!(device.fault(), Some(Error::Io));
        closed(&host, &mut device);
    }
}

#[test]
fn a_read_without_data_shows_no_earlier_request() {
    let (host, mut device) = started(Controller::new(9, 100));
    assert_eq!(
        run(&mut device, write(0, 1), &mut [0x77; 512]),
        Ok(Some(Completion::Success))
    );
    host.0.borrow_mut().fault = Some(Fault::NoData);
    let mut bytes = [0x5a; 512];
    assert_eq!(
        run(&mut device, read(5, 1), &mut bytes),
        Ok(Some(Completion::Success))
    );
    assert_eq!(bytes, [0; 512]);
}

#[test]
fn the_write_cache_decides_about_the_flush_command() {
    for (present, state, cache) in [
        (false, Ok(0), WriteCache::Absent),
        (true, Ok(0), WriteCache::Off),
        (true, Ok(1), WriteCache::On),
        (true, Err(0x02), WriteCache::On),
    ] {
        let mut controller = Controller::new(9, 100);
        controller.controller[525] = u8::from(present);
        controller.cache_state = state;
        controller.volatile = present;
        let (host, mut device) = started(controller);
        assert_eq!(device.disk().unwrap().write_cache, cache);
        assert_eq!(
            run(&mut device, write(3, 1), &mut [9; 512]),
            Ok(Some(Completion::Success))
        );
        assert_eq!(
            run(&mut device, Operation::Flush, &mut []),
            Ok(Some(Completion::Success))
        );
        assert_eq!(host.0.borrow().opcodes.contains(&(1, 0)), present);
        assert_eq!(host.0.borrow().medium[&3], [9; 512]);
    }
    // A cache that appears later would make a flush without a command a false promise.
    let mut controller = Controller::new(9, 100);
    controller.controller[525] = 0;
    let (host, mut device) = started(controller);
    host.0.borrow_mut().controller[525] = 1;
    assert_eq!(identity(&mut device, &mut [0; 20]), Err(Error::Protocol));
    closed(&host, &mut device);
    // Without a command the flush still notices that the disk is gone.
    let mut controller = Controller::new(9, 100);
    controller.controller[525] = 0;
    let (host, mut device) = started(controller);
    device.submit(Operation::Flush, None, 0).unwrap();
    host.0.borrow_mut().removed = true;
    assert_eq!(device.poll_into(0, &mut []), Ok(Some(Completion::Unknown)));
}

fn identity(device: &mut Device<Host>, data: &mut [u8]) -> Outcome {
    device.submit(Operation::Identity, None, 0)?;
    // One poll for the controller and one for the namespace.
    match device.poll_into(0, data) {
        Ok(None) => device.poll_into(0, data),
        outcome => outcome,
    }
}

#[test]
fn the_identity_request_asks_the_disk_again() {
    let (host, mut device) = started(Controller::new(9, 100));
    for round in 1..20 {
        let mut data = [0x5a; 32];
        assert_eq!(
            identity(&mut device, &mut data),
            Ok(Some(Completion::Success))
        );
        assert_eq!(&data[..20], b"TEST-SERIAL\0\0\0\0\0\0\0\0\0");
        assert_eq!(data[20..], [0x5a; 12]);
        let state = host.0.borrow();
        let asked = state.opcodes.iter().filter(|sent| **sent == (0, 6));
        assert_eq!(asked.count(), 3 + 2 * round);
    }
    assert!(device.unchanged());
    assert_eq!(
        run(&mut device, write(0, 1), &mut [1; 512]),
        Ok(Some(Completion::Success))
    );
    device.submit(Operation::Identity, None, 0).unwrap();
    assert_eq!(device.poll_into(0, &mut [0; 19]), Err(Error::Invalid));
    // A refusal is no identity, and changes nothing.
    assert_eq!(device.poll_into(0, &mut [0; 20]), Ok(None));
    assert_eq!(
        device.poll_into(0, &mut [0; 20]),
        Ok(Some(Completion::Success))
    );
    host.0.borrow_mut().refuse_admin = Some((6, 6));
    assert_eq!(
        identity(&mut device, &mut [0; 20]),
        Ok(Some(Completion::Io))
    );
    assert!(device.unchanged());
}

#[test]
fn an_identity_request_without_an_answer_ends() {
    // The answer is there, but the disk that gave it is not.
    let (host, mut device) = started(Controller::new(9, 100));
    device.submit(Operation::Identity, None, 0).unwrap();
    assert_eq!(device.poll_into(0, &mut [0; 20]), Ok(None));
    host.0.borrow_mut().replace(Controller::new(9, 100));
    assert_eq!(device.poll_into(0, &mut [0; 20]), Err(Error::Offline));
    closed(&host, &mut device);
    // The answer never comes.
    let (host, mut device) = started(Controller::new(9, 100));
    device.submit(Operation::Identity, None, 5).unwrap();
    host.0
        .borrow_mut()
        .poke(Page::AdminCompletion, 0, &[0; 4096]);
    assert_eq!(
        device.poll_into(4 + COMMAND_LIMIT_MS, &mut [0; 20]),
        Ok(None)
    );
    assert_eq!(
        device.poll_into(5 + COMMAND_LIMIT_MS, &mut [0; 20]),
        Err(Error::Timeout)
    );
    closed(&host, &mut device);
}

#[test]
fn a_disk_that_was_replaced_after_the_identity_request_gets_no_write() {
    let (host, mut device) = started(Controller::new(9, 100));
    assert_eq!(
        identity(&mut device, &mut [0; 20]),
        Ok(Some(Completion::Success))
    );
    host.0.borrow_mut().replace(Controller::new(9, 100));
    assert_eq!(
        device.submit(write(0, 1), Some(&[1; 512]), 0),
        Err(Error::Offline)
    );
    assert!(host.0.borrow().opcodes.is_empty());
    closed(&host, &mut device);
}

#[test]
fn a_replaced_or_changed_disk_does_not_pass_the_identity_request() {
    type Change = fn(&mut Controller);
    let cases: &[(&str, Error, Change)] = &[
        // Another disk in the same place: it has not been started.
        ("replaced, same names", Error::Offline, |c| {
            c.replace(Controller::new(9, 100))
        }),
        ("removed", Error::Offline, |c| c.removed = true),
        ("reset", Error::Offline, |c| c.power_cut()),
        ("serial", Error::Protocol, |c| c.controller[4] ^= 1),
        ("model", Error::Protocol, |c| c.controller[24] ^= 1),
        ("size", Error::Protocol, |c| c.namespace[0] -= 1),
        ("sector size", Error::Protocol, |c| c.namespace[134] = 12),
        ("write protection", Error::Protocol, |c| c.namespace[99] = 1),
        ("no disk", Error::Range, |c| c.namespace[..8].fill(0)),
    ];
    for (name, reason, change) in cases {
        // Before the request, and while it is with the controller.
        for late in [false, true] {
            let (host, mut device) = started(Controller::new(9, 100));
            let before = device.disk();
            if !late {
                change(&mut host.0.borrow_mut());
            }
            let mut data = [0x5a; 20];
            let outcome = match device.submit(Operation::Identity, None, 0) {
                Ok(()) => {
                    let first = device.poll_into(0, &mut data);
                    if late {
                        assert_eq!(first, Ok(None), "{name}");
                        change(&mut host.0.borrow_mut());
                        // Changed data after the last answer: a new request sees it.
                        match device.poll_into(0, &mut data) {
                            Ok(_) => {
                                data = [0x5a; 20];
                                identity(&mut device, &mut data)
                            }
                            outcome => outcome,
                        }
                    } else if first == Ok(None) {
                        device.poll_into(0, &mut data)
                    } else {
                        first
                    }
                }
                Err(error) => Err(error),
            };
            assert_eq!(outcome, Err(*reason), "{name} {late}");
            assert_eq!(data, [0x5a; 20]);
            assert_eq!(device.disk(), before);
            assert!(!device.unchanged());
            closed(&host, &mut device);
        }
    }
}

#[test]
fn a_write_protected_disk_gets_no_write() {
    let mut controller = Controller::new(9, 100);
    controller.namespace[99] = 1;
    let (host, mut device) = started(controller);
    assert!(device.disk().unwrap().write_protected);
    assert_eq!(
        device.submit(write(0, 1), Some(&[0; 512]), 0),
        Err(Error::Unsupported)
    );
    assert_eq!(
        run(&mut device, read(0, 1), &mut [0; 512]),
        Ok(Some(Completion::Success))
    );
    assert!(!host.0.borrow().opcodes.contains(&(1, 1)));
}

#[test]
fn unusable_controllers_and_disks_are_refused() {
    type Change = fn(&mut Controller);
    let cases: &[(&str, Error, Change)] = &[
        ("absent", Error::Offline, |c| c.removed = true),
        ("no NVM commands", Error::Unsupported, |c| {
            c.cap &= !(1 << 37)
        }),
        ("no 4 KiB pages", Error::Unsupported, |c| c.cap |= 1 << 48),
        ("queue of one entry", Error::Protocol, |c| c.cap &= !0xffff),
        ("doorbells outside", Error::Range, |c| c.cap |= 15 << 32),
        ("short registers", Error::Range, |c| {
            c.register_bytes = 0x100f
        }),
        ("no doorbells", Error::Range, |c| c.register_bytes = 0xfff),
        ("discovery controller", Error::Unsupported, |c| {
            c.controller[111] = 2
        }),
        ("large commands", Error::Unsupported, |c| {
            c.controller[512] = 0x77
        }),
        ("small commands", Error::Unsupported, |c| {
            c.controller[512] = 0x54
        }),
        ("large completions", Error::Unsupported, |c| {
            c.controller[513] = 0x55
        }),
        ("small completions", Error::Unsupported, |c| {
            c.controller[513] = 0x33
        }),
        ("no namespace", Error::Unsupported, |c| c.namespaces.clear()),
        ("two namespaces", Error::Unsupported, |c| {
            c.namespaces = vec![1, 2]
        }),
        ("impossible namespace", Error::Protocol, |c| {
            c.namespaces = vec![257]
        }),
        ("broadcast namespace", Error::Protocol, |c| {
            c.controller[516..520].fill(0xff);
            c.namespaces = vec![u32::MAX]
        }),
        ("reserved namespace", Error::Protocol, |c| {
            c.controller[516..520].fill(0xff);
            c.namespaces = vec![u32::MAX - 1]
        }),
        ("format past the count", Error::Protocol, |c| {
            c.namespace[25] = 0
        }),
        ("format above 15", Error::Unsupported, |c| {
            (c.namespace[25], c.namespace[26]) = (63, 0x20)
        }),
        ("format above 15, unique", Error::Unsupported, |c| {
            (c.namespace[25], c.namespace[82]) = (1, 15);
            c.namespace[26] = 0x41
        }),
        ("empty disk", Error::Range, |c| c.namespace[..8].fill(0)),
        ("impossible size", Error::Range, |c| {
            c.namespace[..8].fill(0xff)
        }),
        ("1 KiB sectors", Error::Unsupported, |c| {
            c.namespace[134] = 10
        }),
        ("sectors of 2^255", Error::Unsupported, |c| {
            c.namespace[134] = 255
        }),
        ("unlisted format", Error::Unsupported, |c| {
            (c.namespace[25], c.namespace[26]) = (15, 15)
        }),
        ("metadata", Error::Unsupported, |c| c.namespace[132] = 8),
        ("protection", Error::Unsupported, |c| c.namespace[29] = 1),
        ("Identify unknown", Error::Unsupported, |c| {
            c.refuse_admin = Some((6, 1))
        }),
        ("no queue count", Error::Io, |c| {
            c.refuse_admin = Some((9, 6))
        }),
        ("no completion queue", Error::Io, |c| {
            c.refuse_admin = Some((5, 0x102))
        }),
        ("no submission queue", Error::Io, |c| {
            c.refuse_admin = Some((1, 0x101))
        }),
        ("fatal", Error::Io, |c| c.csts = 2),
    ];
    for (name, error, change) in cases {
        let mut controller = Controller::new(9, 100);
        change(&mut controller);
        let host = Host::new(controller);
        assert_eq!(try_start(&host).map(|_| ()), Err(*error), "{name}");
        assert!(!host.0.borrow().opcodes.iter().any(|(queue, _)| *queue == 1));
    }
}

#[test]
fn limits_of_a_controller_are_kept() {
    // The largest doorbell stride that fits, and the smallest queue.
    let mut controller = Controller::new(9, 100);
    controller.cap = controller.cap & !0xffff | 1 | 10 << 32;
    controller.register_bytes = 0x1000 + 3 * (4 << 10) + 4;
    let (_, mut device) = started(controller);
    for i in 0..10 {
        assert_eq!(
            run(&mut device, write(i, 1), &mut [1; 512]),
            Ok(Some(Completion::Success))
        );
    }
    // With 16 formats the upper bits of the format index have no meaning.
    let mut controller = Controller::new(9, 100);
    (controller.namespace[25], controller.namespace[26]) = (15, 0x61);
    assert_eq!(started(controller).1.disk().unwrap().sector_bytes, 512);
    // The largest disk whose bytes have 64-bit addresses.
    let (_, mut device) = started(Controller::new(12, u64::MAX / 4096));
    let last = device.disk().unwrap().capacity - 8;
    assert_eq!(
        run(&mut device, read(last, 8), &mut [0; 4096]),
        Ok(Some(Completion::Success))
    );
    assert_eq!(device.submit(read(last + 8, 8), None, 0), Err(Error::Range));
}

#[test]
fn the_time_to_become_ready_comes_from_the_controller_and_is_bounded() {
    for (cap_to, crms, crto, limit) in [
        (10, false, 0xffff, 5_000),
        (0, false, 0, 500),
        (10, true, 40, 20_000),
        // CAP.TO ends at 255 units; CRTO.CRWMT may be larger.
        (255, true, 256, 128_000),
        (255, true, 0xffff, 32_767_500),
    ] {
        let mut controller = Controller::new(9, 100);
        controller.cap = controller.cap & !(0xff << 24) | cap_to << 24 | u64::from(crms) << 59;
        controller.crto = 0xffff_0000 | crto;
        controller.follows = false;
        let mut device = Device::start(Host::new(controller), 50).unwrap_or_else(|_| panic!());
        assert_eq!(device.poll_start(60), Ok(false));
        assert_eq!(device.poll_start(60 + limit - 1), Ok(false));
        assert_eq!(device.poll_start(60 + limit), Err(Error::Timeout));
        assert!(device.disk().is_none() && device.identity().is_none());
    }
}

#[test]
fn a_controller_that_firmware_left_running_is_stopped_first() {
    let mut controller = Controller::new(9, 100);
    (controller.cc, controller.csts) = (0x46_0001, 1);
    let (_, device) = started(controller);
    assert!(device.disk().is_some());
    // Still starting: EN is cleared only after RDY.
    let mut controller = Controller::new(9, 100);
    (controller.cc, controller.csts) = (0x46_0001, 0);
    let host = Host::new(controller);
    let mut device = Device::start(host.clone(), 0).unwrap_or_else(|_| panic!());
    assert_eq!(device.poll_start(0), Ok(false));
    assert_eq!(host.0.borrow().cc & 1, 1);
    host.0.borrow_mut().csts = 1;
    assert!((0..100).any(|now| device.poll_start(now) == Ok(true)));
    // A late first poll still gives the controller its time to stop.
    let mut controller = Controller::new(9, 100);
    (controller.cc, controller.csts, controller.follows) = (0x46_0001, 1, false);
    let host = Host::new(controller);
    let mut device = Device::start(host.clone(), 0).unwrap_or_else(|_| panic!());
    assert_eq!(device.poll_start(9_000), Ok(false));
    host.0.borrow_mut().csts = 0;
    host.0.borrow_mut().follows = true;
    assert!((9_001..9_100).any(|now| device.poll_start(now) == Ok(true)));
    // Never stops.
    let mut controller = Controller::new(9, 100);
    (controller.cc, controller.csts, controller.follows) = (0x46_0001, 1, false);
    let mut device = Device::start(Host::new(controller), 0).unwrap_or_else(|_| panic!());
    assert_eq!(device.poll_start(0), Ok(false));
    assert_eq!(device.poll_start(5_000), Err(Error::Timeout));
}

#[test]
fn a_reset_during_a_write_makes_it_unknown() {
    let (host, mut device) = started(Controller::new(9, 100));
    host.0.borrow_mut().fault = Some(Fault::Silent);
    device.submit(write(0, 1), Some(&[1; 512]), 0).unwrap();
    host.0.borrow_mut().follows = false;
    device.begin_reset(10);
    assert_eq!(device.poll_reset(20), Ok(false));
    assert!(!device.reset_acknowledged());
    assert_eq!(device.poll_into(20, &mut []), Ok(Some(Completion::Unknown)));
    assert_eq!(device.poll_into(20, &mut []), Err(Error::Offline));
    // No answer: the pages stay out of use, also when the disk has gone.
    assert_eq!(device.poll_reset(10 + 5_000), Err(Error::Timeout));
    host.0.borrow_mut().removed = true;
    assert_eq!(device.poll_reset(6_000), Err(Error::Offline));
    assert!(!device.reset_acknowledged());
    host.0.borrow_mut().removed = false;
    host.0.borrow_mut().csts = 0;
    assert_eq!(device.poll_reset(7_000), Ok(true));
    assert!(device.reset_acknowledged());
    // Only a new start opens the disk again.
    closed(&host, &mut device);
    host.0.borrow_mut().follows = true;
    let mut device = try_start(&host).unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(
        run(&mut device, read(0, 1), &mut [0; 512]),
        Ok(Some(Completion::Success))
    );
}

#[test]
fn a_reset_during_the_start_waits_until_the_controller_can_stop() {
    let mut controller = Controller::new(9, 100);
    controller.follows = false;
    let host = Host::new(controller);
    let mut device = Device::start(host.clone(), 0).unwrap_or_else(|_| panic!());
    assert_eq!(device.poll_start(0), Ok(false));
    device.begin_reset(0);
    // RDY is still 0 from before: that is no confirmation.
    assert_eq!(device.poll_reset(1), Ok(false));
    assert!(!device.reset_acknowledged());
    assert_eq!(host.0.borrow().cc & 1, 1);
    host.0.borrow_mut().csts = 1;
    assert_eq!(device.poll_reset(2), Ok(false));
    assert_eq!(host.0.borrow().cc & 1, 0);
    host.0.borrow_mut().csts = 0;
    assert_eq!(device.poll_reset(3), Ok(true));
}

#[test]
fn a_reset_after_an_early_fatal_error_waits_the_whole_limit() {
    let mut controller = Controller::new(9, 100);
    controller.follows = false;
    let host = Host::new(controller);
    let mut device = Device::start(host.clone(), 0).unwrap_or_else(|_| panic!());
    assert_eq!(device.poll_start(0), Ok(false));
    host.0.borrow_mut().csts = 2;
    assert_eq!(device.poll_start(1), Err(Error::Io));
    device.begin_reset(10);
    assert_eq!(host.0.borrow().cc & 1, 0);
    // RDY was 0 all along, so only the time says that the controller has stopped.
    assert_eq!(device.poll_reset(10), Ok(false));
    device.begin_reset(100);
    assert_eq!(device.poll_reset(5_099), Ok(false));
    assert!(!device.reset_acknowledged());
    assert_eq!(device.poll_reset(5_100), Ok(true));
}

#[test]
fn a_controller_that_ignores_the_stop_does_not_prolong_the_wait() {
    let (host, mut device) = started(Controller::new(9, 100));
    host.0.borrow_mut().stuck = true;
    device.begin_reset(0);
    for now in (0..5_000).step_by(100) {
        assert_eq!(device.poll_reset(now), Ok(false));
    }
    assert_eq!(device.poll_reset(5_000), Err(Error::Timeout));
    assert!(!device.reset_acknowledged());
}

#[test]
fn a_reset_writes_no_settings_that_were_not_read() {
    let (host, mut device) = started(Controller::new(9, 100));
    host.0.borrow_mut().cc = u32::MAX;
    let writes = host.0.borrow().writes;
    device.begin_reset(0);
    assert_eq!(device.poll_reset(0), Err(Error::Offline));
    assert_eq!(host.0.borrow().writes, writes);
    assert!(!device.reset_acknowledged());
}

#[test]
fn a_fatal_error_during_an_admin_command_ends_the_start() {
    let host = Host::new(Controller::new(9, 100));
    let mut device = Device::start(host.clone(), 0).unwrap_or_else(|_| panic!());
    while host.0.borrow().opcodes.is_empty() {
        assert_eq!(device.poll_start(0), Ok(false));
    }
    // The answer disappears, and the controller reports a fatal error.
    host.0.borrow_mut().poke(Page::AdminCompletion, 0, &[0; 16]);
    host.0.borrow_mut().csts |= 2;
    assert_eq!(device.poll_start(0), Err(Error::Io));
    // The first reason stays.
    assert_eq!(device.poll_start(0), Err(Error::Offline));
    assert_eq!(device.fault(), Some(Error::Io));
}

#[test]
fn identifiers_wrap_without_the_reserved_one() {
    // The model refuses identifier FFFFh.
    let (_, mut device) = started(Controller::new(9, 100));
    for _ in 0..70_000 {
        assert_eq!(
            run(&mut device, Operation::Flush, &mut []),
            Ok(Some(Completion::Success))
        );
    }
}

#[test]
fn a_shutdown_ends_the_queues_and_is_confirmed() {
    let (host, mut device) = started(Controller::new(9, 100));
    assert_eq!(device.poll_shutdown(0), Err(Error::Offline));
    assert_eq!(
        run(&mut device, write(0, 1), &mut [3; 512]),
        Ok(Some(Completion::Success))
    );
    device.begin_shutdown(0).unwrap();
    assert!((0..10).any(|now| device.poll_shutdown(now) == Ok(true)));
    assert_eq!(host.0.borrow().medium[&0], [3; 512]);
    // The submission queue ends first, then the completion queue.
    assert!(host.0.borrow().opcodes.ends_with(&[(0, 0), (0, 4)]));
    assert_eq!(device.submit(read(0, 1), None, 0), Err(Error::Offline));
    assert_eq!(device.poll_shutdown(0), Ok(true));
    reset(&mut device);
    try_start(&host).unwrap_or_else(|error| panic!("{error:?}"));

    // Refused queue commands do not stop the shutdown; a missing answer ends it.
    for (latency_us, limit) in [(0u32, 5_000), (10_000_000, 20_000), (u32::MAX, 58_000)] {
        let mut controller = Controller::new(9, 100);
        controller.controller[88..92].copy_from_slice(&latency_us.to_le_bytes());
        controller.shuts_down = false;
        let (host, mut device) = started(controller);
        device.begin_shutdown(0).unwrap();
        for _ in 0..10 {
            assert_eq!(device.poll_shutdown(0), Ok(false));
        }
        // Complete, but of the whole subsystem: not the shutdown that was asked for.
        host.0.borrow_mut().csts = 1 << 6 | 2 << 2 | 1;
        assert_eq!(device.poll_shutdown(limit - 1), Ok(false));
        assert_eq!(device.poll_shutdown(limit), Err(Error::Timeout));
    }
}

#[test]
fn the_notice_of_a_shutdown_does_not_wait_for_the_disk() {
    let told = |host: &Host| host.0.borrow().cc >> 14 & 3 == 1;
    // No answer about the queues: the notice after one second.
    let (host, mut device) = started(Controller::new(9, 100));
    host.0.borrow_mut().silent_admin = true;
    device.begin_shutdown(0).unwrap();
    assert_eq!(device.poll_shutdown(999), Ok(false));
    assert!(!told(&host));
    assert_eq!(device.poll_shutdown(1_000), Ok(false));
    assert!(told(&host));
    assert_eq!(device.poll_shutdown(1_000), Ok(true));

    // The whole wait of a disk that answers nothing: 60 s at most, and it was told.
    let mut controller = Controller::new(9, 100);
    controller.controller[88..92].copy_from_slice(&u32::MAX.to_le_bytes());
    controller.shuts_down = false;
    let (host, mut device) = started(controller);
    host.0.borrow_mut().silent_admin = true;
    device.begin_shutdown(0).unwrap();
    let end = (0..).find(|now| device.poll_shutdown(*now) == Err(Error::Timeout));
    assert!(end.unwrap() <= 60_000 && told(&host));

    // A request that is still open.
    let mut controller = Controller::new(9, 100);
    controller.fault = Some(Fault::Silent);
    let (host, mut device) = started(controller);
    device.submit(read(0, 1), None, 0).unwrap();
    device.begin_shutdown(0).unwrap();
    assert!(told(&host));
    assert_eq!(device.poll_shutdown(0), Ok(true));
}

#[cfg(target_arch = "x86_64")]
#[test]
fn pages_and_registers_outside_the_contract_are_refused() {
    #[repr(align(4096))]
    struct Memory([[u8; 4096]; 8]);
    let mut memory = Box::new(Memory([[0; 4096]; 8]));
    let base = (&raw mut memory.0).cast::<u8>();
    let at = |page: usize| base.wrapping_add(page * 4096);
    let registers = at(0);
    let good: [(*mut u8, u64); 6] =
        core::array::from_fn(|i| (at(i + 1), 0x10_0000 + i as u64 * 4096));
    // SAFETY: private memory of this test, larger than what `Mapped` may reach.
    let build = |registers, pages| unsafe { Mapped::new(registers, 8192, pages) };
    assert!(build(core::ptr::null_mut(), good).is_err());
    assert!(build(registers.wrapping_add(8), good).is_err());
    for (mapped, physical) in [
        (core::ptr::null_mut(), 0x20_0000),
        (at(7).wrapping_add(16), 0x20_0000),
        (good[0].0, 0x20_0000),
        (at(7), 0),
        (at(7), 0x20_0010),
        (at(7), good[1].1),
        (at(7), 1 << 52),
    ] {
        let mut pages = good;
        pages[4] = (mapped, physical);
        assert!(build(registers, pages).is_err(), "{mapped:?} {physical:x}");
    }
    let mut access = build(registers, good).unwrap_or_else(|_| panic!());
    access.write32(0x14, 0x1234_5678);
    assert_eq!(access.read32(0x14), 0x1234_5678);
    access.store(Page::Data, 4092, &[1, 2, 3, 4]);
    assert_eq!(access.load32(Page::Data, 4092), 0x0403_0201);
    let mut bytes = [0; 2];
    access.load(Page::Data, 4093, &mut bytes);
    assert_eq!(bytes, [2, 3]);
    access.clear(Page::Data);
    assert_eq!(access.load32(Page::Data, 4092), 0);
    assert_eq!(access.physical(Page::Data), good[4].1);
    let outside = |act: &dyn Fn()| {
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(act)).is_err());
    };
    outside(&|| _ = access.read32(8192));
    outside(&|| _ = access.read32(2));
    outside(&|| _ = access.load32(Page::Data, 4096));
    outside(&|| access.load(Page::Data, 4095, &mut [0; 2]));
}

#[test]
fn a_request_in_parts_stops_with_the_controller() {
    for removed in [false, true] {
        let (host, mut device) = started(Controller::new(12, 10));
        device.submit(write(5, 8), Some(&[7; 4096]), 0).unwrap();
        // The first command was answered; then the controller goes or resets itself.
        let sent = {
            let mut controller = host.0.borrow_mut();
            controller.removed = removed;
            (controller.cc, controller.csts) = (0, 0);
            (controller.opcodes.len(), controller.writes)
        };
        let outcome = device.poll_into(0, &mut []);
        assert_eq!(outcome, Ok(Some(Completion::Unknown)));
        assert_eq!(device.fault(), Some(Error::Offline));
        let controller = host.0.borrow();
        assert_eq!(controller.opcodes.len(), sent.0);
        // Only the doorbell that takes the answer from the queue.
        assert!(controller.writes <= sent.1 + 1);
    }
}

#[test]
fn a_part_without_data_does_not_show_the_part_before_it() {
    let (host, mut device) = started(Controller::new(12, 10));
    host.0.borrow_mut().medium.insert(0, vec![7; 4096]);
    host.0.borrow_mut().medium.insert(1, vec![8; 4096]);
    host.0.borrow_mut().fault = Some(Fault::NoData);
    host.0.borrow_mut().good_before_fault = 1;
    let mut data = [1; 4096];
    let outcome = run_parts(&mut device, read(5, 8), &mut data);
    assert_eq!(outcome, Ok(Some(Completion::Success)));
    assert_eq!(data[..1536], [7; 1536]);
    assert_eq!(data[1536..], [0; 2560]);
}

#[test]
fn the_label_is_a_plain_short_name() {
    for (model, label) in [
        ("QEMU NVMe Ctrl", "QEMU NVMe Ctrl"),
        ("  Two   spaces (R)", "Two spaces R"),
        ("ABCDEFGHIJKLMNOPQRSTUVW XYZ", "ABCDEFGHIJKLMNOPQRSTUVW"),
        ("ABCDEFGHIJKLMNOPQRSTUVWXYZ", "ABCDEFGHIJKLMNOPQRSTUVWX"),
        ("A\u{e9}\n\0\x1b[2JB", "A [2JB"),
        ("", ""),
        ("()", ""),
    ] {
        let mut names = nvme_driver::Identity {
            model: [b' '; 40],
            serial: [b'S'; 20],
        };
        names.model[..model.len()].copy_from_slice(model.as_bytes());
        let mut expected = [0; 24];
        expected[..label.len()].copy_from_slice(label.as_bytes());
        assert_eq!(names.label(), expected, "{model:?}");
    }
}

/// A disk of `1 << shift` bytes for each sector, and pages for a long range.
fn ranged(shift: u8, blocks: u64, largest: u8) -> (Host, Device<Host>) {
    let mut controller = Controller::new(shift, blocks);
    controller.controller[77] = largest;
    controller.range = vec![0; nvme_driver::RANGE_PAGES * nvme_driver::PAGE_BYTES];
    started(controller)
}
fn zero(sector: u64, count: u64) -> Operation {
    Operation::Zero { sector, count }
}
/// Whether the disk says that these sectors hold only zero.
fn asked(device: &mut Device<Host>, sector: u64, count: u64) -> bool {
    let mut answer = [7; 2];
    assert_eq!(
        run(device, zero(sector, count), &mut answer),
        Ok(Some(Completion::Success))
    );
    assert!(answer[0] <= 1 && answer[1] == 7);
    answer[0] == 1
}

#[test]
fn a_range_is_zero_only_when_every_byte_is() {
    for (shift, size) in [(9, 512), (12, 4096)] {
        let sectors = size / 512;
        let (host, mut device) = ranged(shift, 4096 / sectors, 0);
        assert_eq!(device.zero_limit(), 256);
        for count in [8, 16, 24, 256] {
            assert!(asked(&mut device, 512, count));
            for (sector, byte) in [(0, 0), (count - 1, 511), (count / 2, 77)] {
                let mut block = vec![0; size as usize];
                let at = 512 + sector;
                block[(at % sectors * 512) as usize + byte] = 1;
                host.0.borrow_mut().medium.insert(at / sectors, block);
                assert!(!asked(&mut device, 512, count));
                host.0.borrow_mut().medium.clear();
            }
            // The neighbours do not count.
            let foreign = vec![0xee; size as usize];
            for at in [511, 512 + count] {
                let medium = &mut host.0.borrow_mut().medium;
                medium.insert(at / sectors, foreign.clone());
            }
            assert!(asked(&mut device, 512, count));
            host.0.borrow_mut().medium.clear();
        }
        assert!(asked(&mut device, 4096 - 256, 256));
    }
}

#[test]
fn a_disk_that_transfers_too_little_never_reports_zero() {
    let (host, mut device) = ranged(9, 4096, 0);
    for fault in [Fault::NoData, Fault::ShortData] {
        for count in [8, 16, 24, 256] {
            // The pages still hold the zeros of the request before.
            assert!(asked(&mut device, 0, 256));
            host.0.borrow_mut().fault = Some(fault);
            assert!(!asked(&mut device, 0, count), "{fault:?} {count}");
        }
    }
}

#[test]
fn a_range_has_the_limits_of_the_disk() {
    for (largest, limit) in [
        (0, 256),
        (1, 16),
        (4, 128),
        (5, 256),
        (6, 256),
        (63, 256),
        (64, 256),
        (255, 256),
    ] {
        // The model computes 1 << MDTS only for a request.
        let (host, mut device) = ranged(9, 4096, largest);
        assert_eq!(device.zero_limit(), limit);
        let sent = host.0.borrow().opcodes.len();
        for operation in [
            zero(0, limit + 8),
            zero(0, 0),
            zero(0, 7),
            zero(0, 12),
            zero(4096 - 8, 16),
            zero(u64::MAX - 7, 8),
        ] {
            assert_eq!(device.submit(operation, None, 0), Err(Error::Range));
        }
        assert_eq!(
            device.submit(zero(0, 8), Some(&[0; 4096]), 0),
            Err(Error::Invalid)
        );
        assert_eq!(host.0.borrow().opcodes.len(), sent);
        if largest < 50 {
            assert!(asked(&mut device, 0, limit));
        }
    }
    let (_, mut device) = ranged(12, 512, 0);
    assert_eq!(device.submit(zero(4, 8), None, 0), Err(Error::Range));
    let (_, mut device) = started(Controller::new(9, 4096));
    assert_eq!(device.zero_limit(), 0);
    assert_eq!(device.submit(zero(0, 8), None, 0), Err(Error::Range));
}

#[test]
fn a_failed_range_gives_no_answer() {
    let (host, mut device) = ranged(9, 4096, 0);
    let mut answer = [7];
    host.0.borrow_mut().fault = Some(Fault::Status(0x281));
    let failed = run(&mut device, zero(0, 256), &mut answer);
    assert_eq!((failed, answer), (Ok(Some(Completion::Io)), [7]));
    assert!(asked(&mut device, 0, 256));
    host.0.borrow_mut().fault = Some(Fault::Silent);
    device.submit(zero(0, 256), None, 0).unwrap();
    assert_eq!(device.poll_into(0, &mut answer), Ok(None));
    let late = device.poll_into(COMMAND_LIMIT_MS, &mut answer);
    assert_eq!((late, answer), (Err(Error::Timeout), [7]));
}

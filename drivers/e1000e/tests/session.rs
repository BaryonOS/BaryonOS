//! The card at work: starts, lost links, pauses and stops. No hardware and no emulator.
mod chip;
use chip::*;
use e1000e_driver::*;
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Door {
    open: bool,
    log: String,
    /// Opening or closing fails.
    refuses: bool,
    jams: bool,
    escaped: bool,
}
#[derive(Clone, Default)]
struct Way(Rc<RefCell<Door>>, Option<Bus>);
impl Access for Way {
    fn open(&mut self) -> Result<(), Error> {
        let mut door = self.0.borrow_mut();
        assert!(!door.open);
        door.log.push('O');
        if door.refuses {
            return Err(Error::Io);
        }
        // Everything is set before the card reaches memory, and it has no buffer yet.
        let chip = self.1.as_ref().unwrap().0.borrow();
        assert_eq!((chip.words[&0x100] & 2, chip.words[&0x2818]), (2, 0));
        door.open = true;
        Ok(())
    }
    fn close(&mut self) -> Result<(), Error> {
        let mut door = self.0.borrow_mut();
        if door.open {
            // The reset comes only after this.
            let chip = self.1.as_ref().unwrap().0.borrow();
            let last = chip.writes.iter().rev().find(|write| write.0 == 0);
            assert!(last.is_none_or(|write| write.1 >> 26 & 1 == 0));
        }
        door.log.push('C');
        door.open = false;
        if door.jams {
            return Err(Error::Io);
        }
        Ok(())
    }
    fn contained(&mut self) -> bool {
        !self.0.borrow().escaped
    }
}
type Work = Session<Bus, Way>;
fn new() -> (Work, Bus, Way) {
    let bus = Bus::default();
    let way = Way(Rc::default(), Some(bus.clone()));
    let work = Session::new(bus.clone(), way.clone(), POOL, ADDRESS).unwrap();
    assert!(bus.writes().is_empty());
    (work, bus, way)
}
/// Ticks of 10 ms until the card works, and the time of the last one.
fn until_open(work: &mut Work, way: &Way, mut now: u64) -> u64 {
    for _ in 0..4_000 {
        work.tick(now);
        if way.0.borrow().open {
            return now;
        }
        now += 10;
    }
    panic!("the card never started");
}
fn up() -> (Work, Bus, Way, u64) {
    let (mut work, bus, way) = new();
    work.start();
    assert_eq!(work.link(), Err(Error::Busy));
    let mut now = until_open(&mut work, &way, 0);
    bus.cable(true, true);
    for known in [Err(Error::Busy), Ok(true)] {
        now += 10;
        work.tick(now);
        assert_eq!(work.link(), known);
    }
    (work, bus, way, now)
}
fn reset_was_asked(bus: &Bus) -> bool {
    bus.writes()
        .iter()
        .any(|&(at, v)| at == 0 && v >> 26 & 1 != 0)
}

#[test]
fn the_card_reaches_memory_only_between_a_reset_and_a_stop() {
    let (mut work, bus, way, now) = up();
    assert_eq!(way.0.borrow().log, "CO");
    assert!(work.can_send());
    bus.writes();
    work.close();
    assert!(!work.closed() && !work.can_send());
    assert_eq!(work.link(), Err(Error::Offline));
    // The card first ends its own requests. Only then the way closes, and then comes the reset.
    assert!(way.0.borrow().open && !reset_was_asked(&bus));
    work.tick(now + 10);
    assert!(!way.0.borrow().open && reset_was_asked(&bus));
    assert!(!work.closed(), "not seen yet");
    work.tick(now + 20);
    assert!(work.closed());
    work.tick(now + 100_000);
    assert_eq!(way.0.borrow().log, "COC");
    work.start();
    assert!(!work.closed(), "it starts again");
    until_open(&mut work, &way, now + 100_010);
    assert_eq!(way.0.borrow().log, "COCO");
}

#[test]
fn a_missing_cable_is_known_after_a_while_and_costs_no_reset() {
    let (mut work, bus, way) = new();
    work.start();
    let now = until_open(&mut work, &way, 0);
    bus.cable(false, false);
    work.tick(now + 4_990);
    assert_eq!(work.link(), Err(Error::Busy));
    work.tick(now + 5_000);
    assert_eq!(work.link(), Ok(false));
    assert_eq!(work.send(60, 50), Err(Error::Busy));
    bus.cable(true, false);
    work.tick(now + 5_010);
    assert_eq!(work.link(), Ok(true));
    assert_eq!(way.0.borrow().log, "CO");
}

#[test]
fn a_bad_cable_waits_longer_each_time_and_a_steady_link_ends_that() {
    let (mut work, bus, way, mut now) = up();
    let mut lose = |now: &mut u64| {
        // Lost and back between two ticks.
        bus.cable(true, true);
        *now += 10;
        let lost = *now;
        work.tick(lost);
        assert_eq!(work.link(), Ok(false));
        *now = until_open(&mut work, &way, lost + 10);
        let pause = *now - lost;
        assert_eq!(work.link(), Ok(false), "no new link yet");
        bus.cable(true, false);
        *now += 10;
        work.tick(*now);
        assert_eq!(work.link(), Ok(true));
        pause / 1_000
    };
    let pauses: Vec<u64> = (0..7).map(|_| lose(&mut now)).collect();
    assert_eq!(pauses, [1, 2, 4, 8, 16, 30, 30]);
    now += 59_000;
    assert_eq!(lose(&mut now), 30, "not long enough");
    now += 60_000;
    assert_eq!(lose(&mut now), 1);
}

#[test]
fn a_frame_under_way_at_a_loss_is_unknown_and_never_sent_again() {
    let (mut work, bus, _way, now) = up();
    work.send(60, 50).unwrap();
    assert!(!work.can_send());
    assert_eq!(work.send(60, 50), Err(Error::Busy));
    assert_eq!(work.sent(), Ok(Sent::Waiting));
    // The card says "sent", but the link was away in between.
    bus.set(2048 + 12, 1);
    bus.cable(true, true);
    assert_eq!(
        work.sent(),
        Ok(Sent::Waiting),
        "the caller hears of the loss first"
    );
    assert_eq!(work.link(), Ok(false));
    assert_eq!(work.sent(), Ok(Sent::Unknown));
    assert_eq!(work.sent(), Err(Error::Invalid));
    work.tick(now + 10);
    assert!(!work.can_send());
}

#[test]
fn a_loss_seen_while_sending_sends_nothing() {
    let (mut work, bus, _way, _) = up();
    bus.writes();
    bus.cable(true, true);
    assert_eq!(work.send(60, 50), Err(Error::Busy));
    assert_eq!(work.link(), Ok(false));
    assert!(bus.writes().iter().all(|&(at, _)| at != 0x3818));
    assert_eq!(work.sent(), Err(Error::Invalid));
}

#[test]
fn a_frame_that_was_received_goes_with_the_link() {
    let (mut work, bus, _way, now) = up();
    bus.fill(0, 60, 3);
    assert_eq!(work.received(), Ok(Some(0..60)));
    work.release().unwrap();
    bus.fill(1, 64, 3);
    assert_eq!(work.received(), Ok(Some(2048..2112)));
    bus.cable(false, true);
    work.tick(now + 10);
    bus.writes();
    assert_eq!(work.received(), Ok(None));
    assert_eq!(work.release(), Ok(()));
    assert!(bus.writes().is_empty());
}

#[test]
fn a_late_or_impossible_answer_stops_the_card_once_the_caller_closes() {
    for late in [true, false] {
        let (mut work, bus, way, now) = up();
        if late {
            work.send(60, 50).unwrap();
            work.tick(now + 50);
            assert_eq!(work.sent(), Err(Error::Timeout));
        } else {
            bus.fill(0, 60, 1);
            assert_eq!(work.received(), Err(Error::Protocol));
        }
        // Also when the caller forgets it.
        for step in 6..9 {
            work.tick(now + step * 10);
        }
        assert!(work.closed());
        assert_eq!(way.0.borrow().log, "COC");
    }
}

#[test]
fn whatever_fails_closes_the_way_and_stays() {
    type Fault = fn(&Bus, &Way);
    let faults: [(Fault, Error); 7] = [
        (|bus, _| bus.0.borrow_mut().gone = true, Error::Offline),
        (
            |bus, _| bus.0.borrow_mut().never_quiet = true,
            Error::Timeout,
        ),
        (
            |bus, _| bus.0.borrow_mut().never_reset = true,
            Error::Timeout,
        ),
        (
            |bus, _| bus.0.borrow_mut().never_loaded = true,
            Error::Timeout,
        ),
        (|bus, _| bus.0.borrow_mut().stuck = Some(0x2800), Error::Io),
        (|_, way| way.0.borrow_mut().refuses = true, Error::Io),
        (|_, way| way.0.borrow_mut().jams = true, Error::Io),
    ];
    for (place, (fault, error)) in faults.into_iter().enumerate() {
        // At the first start, and after a loss.
        for later in [false, true] {
            let (mut work, bus, way, mut now) = if later {
                let (mut work, bus, way, now) = up();
                work.send(60, 50).unwrap();
                (work, bus, way, now)
            } else {
                let (work, bus, way) = new();
                (work, bus, way, 0)
            };
            fault(&bus, &way);
            bus.cable(true, true);
            work.start();
            for _ in 0..300 {
                now += 10;
                work.tick(now);
            }
            assert_eq!(work.link(), Err(error), "{place} {later}");
            assert!(way.0.borrow().log.ends_with('C') && !way.0.borrow().open);
            let frame = if later {
                Ok(Sent::Unknown)
            } else {
                Err(Error::Invalid)
            };
            assert_eq!(work.sent(), frame);
            bus.writes();
            work.start();
            work.close();
            work.tick(now + 100_000);
            assert!(!work.closed() && !work.can_send() && bus.writes().is_empty());
            assert_eq!(work.received(), Ok(None));
        }
    }
    let (mut work, bus, way, now) = up();
    way.0.borrow_mut().escaped = true;
    work.send(60, 50).unwrap();
    bus.writes();
    work.tick(now + 10);
    assert_eq!(work.sent(), Ok(Sent::Unknown));
    assert_eq!(work.link(), Err(Error::Io));
    assert!(!way.0.borrow().open);
    // A frame that is still in the card stays there.
    assert_eq!(bus.writes(), [(0x400, 0x3_f0f8)]);
}

#[test]
fn a_stop_or_start_in_the_middle_is_kept() {
    // A stop at each moment of a start, and a start at each moment of a stop.
    for steps in 0..6 {
        let (mut work, _bus, way) = new();
        work.start();
        for step in 0..steps {
            work.tick(step * 10);
        }
        work.close();
        for step in 0..steps {
            work.tick((steps + step) * 10);
        }
        work.start();
        until_open(&mut work, &way, 1_000);
        work.close();
        for step in 0..3 {
            work.tick(60_000 + step * 10);
        }
        assert!(work.closed(), "{steps}");
        assert!(!way.0.borrow().open);
    }
}

#[test]
fn a_change_before_the_link_counts_as_up_needs_no_reset_without_a_frame() {
    let (mut work, bus, way) = new();
    work.start();
    let now = until_open(&mut work, &way, 0);
    for step in 1..9 {
        bus.cable(step % 4 != 0, true);
        work.tick(now + step * 10);
        assert_eq!(work.link(), Err(Error::Busy));
    }
    bus.cable(true, false);
    work.tick(now + 90);
    assert_eq!(work.link(), Ok(true));
    assert_eq!(way.0.borrow().log, "CO");
}

#[test]
fn a_frame_from_before_the_link_counts_as_up_goes_with_a_change() {
    for seen in [true, false] {
        let (mut work, bus, way) = new();
        work.start();
        let now = until_open(&mut work, &way, 0);
        if seen {
            bus.cable(true, true);
        }
        bus.fill(0, 60, 3);
        work.tick(now + 10);
        assert_eq!(work.received(), Ok(None), "not up yet");
        assert!(!work.can_send());
        // After the first link this can be another one. Without it no frame can have come.
        bus.cable(seen, seen);
        work.tick(now + 20);
        assert_eq!(work.link(), Ok(false), "{seen}");
        assert!(
            until_open(&mut work, &way, now + 30) >= now + 1_000,
            "a pause"
        );
    }
}

#[test]
fn the_first_wait_starts_at_the_first_tick() {
    let (mut work, bus, way) = new();
    bus.0.borrow_mut().never_quiet = true;
    work.start();
    work.tick(50_000);
    work.tick(50_090);
    assert_eq!(work.link(), Err(Error::Busy));
    bus.0.borrow_mut().words.insert(8, 0);
    work.tick(50_095);
    until_open(&mut work, &way, 50_100);
}

#[test]
fn a_card_that_was_never_wanted_is_stopped_and_stays_so() {
    let (mut work, _bus, way) = new();
    assert!(!work.closed());
    for step in 0..10 {
        work.tick(step * 10);
    }
    assert!(work.closed());
    assert_eq!(way.0.borrow().log, "C");
}

#[test]
fn a_pause_is_for_a_lost_link_and_cannot_be_skipped() {
    // An own stop after a loss long ago.
    let (mut work, bus, way, now) = up();
    bus.cable(true, true);
    work.tick(now + 10);
    work.close();
    work.start();
    let now = until_open(&mut work, &way, now + 20) + 10;
    assert!(now >= 1_000, "{now}");
    bus.cable(true, false);
    work.tick(now);
    work.close();
    work.start();
    let now = until_open(&mut work, &way, now + 70_000);
    assert!(now <= 72_000, "{now}");
    // The time before the own stop was no steady link.
    bus.cable(true, false);
    work.tick(now + 10);
    bus.cable(true, true);
    work.tick(now + 20);
    let now = until_open(&mut work, &way, now + 30);
    assert!(now >= 2_020, "{now}");
    // A steady link before an own stop ends the long pauses.
    bus.cable(true, false);
    work.tick(now + 10);
    work.tick(now + 60_010);
    work.close();
    work.start();
    let now = until_open(&mut work, &way, now + 60_020);
    bus.cable(true, false);
    work.tick(now + 10);
    bus.cable(true, true);
    work.tick(now + 20);
    assert_eq!(until_open(&mut work, &way, now + 30), now + 1_020);
}

#[test]
fn a_late_question_about_a_frame_still_gets_its_answer() {
    let (mut work, bus, way, now) = up();
    work.send(60, 50).unwrap();
    bus.cable(true, true);
    work.tick(now + 10);
    let now = until_open(&mut work, &way, now + 20);
    bus.cable(true, false);
    work.tick(now + 10);
    assert_eq!(work.link(), Ok(true));
    assert_eq!(work.send(60, 50), Err(Error::Busy));
    assert_eq!(work.sent(), Ok(Sent::Unknown));
    work.send(60, 50).unwrap();
    // An own stop forgets it.
    work.close();
    assert_eq!(work.sent(), Err(Error::Invalid));
    work.start();
    assert_eq!(work.link(), Err(Error::Busy));
}

#[test]
fn a_group_address_is_refused_before_anything_happens() {
    for address in [[1, 0, 0, 0, 0, 7], [0; 6]] {
        let bus = Bus::default();
        let way = Way(Rc::default(), Some(bus.clone()));
        assert!(Session::new(bus.clone(), way, POOL, address).is_err());
    }
}

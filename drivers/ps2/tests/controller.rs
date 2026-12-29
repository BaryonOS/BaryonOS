//! Scripted controller/device fixtures; not native hardware execution.
use nieuw_os_ps2::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
enum ReplyFault {
    Corrupt,
    Parity,
    Missing,
}

#[derive(Default)]
struct Io {
    mode: u8,
    queue: VecDeque<(u8, u8)>,
    writes: Vec<(bool, u8)>,
    operations: usize,
    write_mode: bool,
    mouse: bool,
    stuck: bool,
    silence: bool,
    bad_mode: bool,
    resend: u8,
    resend_mouse: bool,
    wrong_reply: bool,
    wrong_bat: bool,
    mouse_id: u8,
    opposite: bool,
    bad_health: Option<(u8, u8)>,
    missing_health: Option<u8>,
    parity_health: Option<u8>,
    reset_mode_on_test: bool,
    parity_device: bool,
    no_second_port: bool,
    silent_mouse: bool,
    aux_at_keyboard_enable: Option<(usize, bool)>,
    stray_aux: Option<u8>,
    aux_fault_before_ack: Option<(u8, Option<ReplyFault>)>,
    keyboard_prefix_after_ack: bool,
    /// A device needs time after its reset; `held` has the bytes that it gives then.
    slow: bool,
    held: VecDeque<(u8, u8)>,
    replies: usize,
    reply_fault: Option<(usize, ReplyFault)>,
}
impl Io {
    fn byte(&mut self, mouse: bool, byte: u8) {
        self.replies += 1;
        if let Some((reply, fault)) = self.reply_fault {
            if self.replies == reply {
                match fault {
                    ReplyFault::Corrupt => self
                        .queue
                        .push_back((if mouse { 0x21 } else { 1 }, byte ^ 0x80)),
                    ReplyFault::Parity => self
                        .queue
                        .push_back((if mouse { 0xa1 } else { 0x81 }, byte)),
                    ReplyFault::Missing => {}
                }
                return;
            }
        }
        self.queue.push_back((if mouse { 0x21 } else { 1 }, byte));
    }
}
impl Ports for Io {
    fn status(&mut self) -> u8 {
        self.operations += 1;
        if self.stuck {
            2
        } else {
            self.queue.front().map_or(0, |e| e.0)
        }
    }
    fn read_data(&mut self) -> u8 {
        self.operations += 1;
        self.queue.pop_front().expect("FIFO read without OBF").1
    }
    fn command(&mut self, v: u8) {
        self.operations += 1;
        self.writes.push((true, v));
        match v {
            0xad => self.mode |= 0x10,
            0xa7 => self.mode |= 0x20,
            0xae => self.mode &= !0x10,
            0xa8 => self.mode &= !0x20,
            0xa9..=0xab => {
                if v == 0xaa && self.reset_mode_on_test {
                    self.mode = 3;
                }
                if self.missing_health != Some(v) {
                    let reply = self
                        .bad_health
                        .filter(|(command, _)| *command == v)
                        .map_or(if v == 0xaa { 0x55 } else { 0 }, |(_, reply)| reply);
                    self.byte(false, reply);
                    if self.parity_health == Some(v) {
                        self.queue.back_mut().unwrap().0 |= 0x80;
                    }
                }
            }
            0x20 => self.byte(
                false,
                if self.bad_mode {
                    self.mode ^ 1
                } else {
                    self.mode
                },
            ),
            0x60 => self.write_mode = true,
            0xd4 => self.mouse = true,
            _ => panic!("unexpected controller command"),
        }
    }
    fn data(&mut self, v: u8) {
        self.operations += 1;
        self.writes.push((false, v));
        if self.write_mode {
            self.write_mode = false;
            self.mode = if self.no_second_port { v & !0x20 } else { v };
            return;
        }
        let mouse = core::mem::take(&mut self.mouse);
        if self.silence || mouse && self.silent_mouse {
            return;
        }
        if self.resend > 0 && mouse == self.resend_mouse {
            self.resend -= 1;
            self.byte(mouse, 0xfe);
            return;
        }
        if self.opposite && mouse {
            self.opposite = false;
            self.byte(false, 0x1e);
        }
        if !mouse && v == 0xf4 {
            if let Some((prefix, complete)) = self.aux_at_keyboard_enable.take() {
                if let Some(stray) = self.stray_aux {
                    self.byte(true, stray);
                }
                let packet = [0x08, 0x09, 0x00];
                for &byte in &packet[..prefix] {
                    self.byte(true, byte);
                }
                if let Some((fault, ack_fault)) = self.aux_fault_before_ack.take() {
                    self.queue.back_mut().unwrap().0 |= fault;
                    self.reply_fault = ack_fault.map(|error| (self.replies + 1, error));
                }
                self.byte(false, 0xfa);
                if self.keyboard_prefix_after_ack {
                    self.byte(false, 0xe0);
                }
                if complete {
                    for &byte in &packet[prefix..] {
                        self.byte(true, byte);
                    }
                    for byte in FRESH_PACKET {
                        self.byte(true, byte);
                    }
                }
                return;
            }
        }
        self.byte(mouse, if self.wrong_reply { 0xfc } else { 0xfa });
        if self.parity_device {
            self.queue.back_mut().unwrap().0 |= 0xc0;
        }
        if v == 0xff {
            self.byte(mouse, if self.wrong_bat { 0xfc } else { 0xaa });
            if mouse {
                self.byte(true, self.mouse_id);
            }
            if self.slow {
                self.held = self.queue.split_off(1);
            }
        }
    }
}
fn finish(c: &mut Controller, io: &mut Io, ticket: u64, start: u64) -> Result<ResetReport, Fault> {
    for now in start..start + 1100 {
        let before = io.operations;
        let result = c.poll_reset(ticket, now, io);
        assert!(io.operations - before <= PER_CALL_ACTIONS * 2);
        match result? {
            Progress::Pending => {}
            Progress::Ready(r) => return Ok(r),
            Progress::Absent(_) => unreachable!("only go_without gives this"),
        }
    }
    panic!("unbounded reset")
}

/// The keyboard works, the second port is off and got no command after it failed.
fn keyboard_alone(c: &mut Controller, io: &mut Io, report: ResetReport) {
    assert!(!report.mouse);
    assert_eq!(
        io.mode & 0x73,
        0x60,
        "translation on, second clock off, no interrupts"
    );
    assert_eq!(io.writes.last(), Some(&(false, 0xf4)));
    assert_ne!(io.writes[io.writes.len() - 2], (true, 0xd4));
    assert_eq!(c.read_sample(io), Ok(None));
    // A late byte of the mouse is no key and takes no number.
    io.byte(true, 0x1e);
    assert_eq!(c.read_sample(io), Ok(None));
    assert!(io.queue.is_empty());
    io.byte(false, 0x1e);
    let key = c.read_sample(io).unwrap().unwrap();
    assert_eq!((key.sequence, key.status, key.byte), (1, 1, 0x1e));
}

#[test]
fn a_second_port_that_fails_its_test_leaves_the_keyboard() {
    let ios = (1..=u8::MAX)
        .map(|reply| Io {
            bad_health: Some((0xa9, reply)),
            ..Io::default()
        })
        .chain([
            Io {
                missing_health: Some(0xa9),
                ..Io::default()
            },
            Io {
                parity_health: Some(0xa9),
                ..Io::default()
            },
        ]);
    for mut io in ios {
        let mut c = Controller::new();
        let ticket = c.begin_reset(0).unwrap();
        let report = finish(&mut c, &mut io, ticket, 0).unwrap();
        assert!(io
            .writes
            .iter()
            .all(|w| *w != (true, 0xd4) && *w != (true, 0xa8)));
        keyboard_alone(&mut c, &mut io, report);
    }
}

#[test]
fn a_keyboard_that_fails_after_the_mouse_ends_the_reset() {
    for reply in 5..=13 {
        for fault in [ReplyFault::Corrupt, ReplyFault::Parity, ReplyFault::Missing] {
            let mut c = Controller::new();
            // Replies 5 to 9 are of the keyboard, 10 is the mode, 11 the last keyboard reply.
            let mut io = Io {
                bad_health: Some((0xa9, 1)),
                reply_fault: Some((reply, fault)),
                ..Io::default()
            };
            let ticket = c.begin_reset(0).unwrap();
            let result = finish(&mut c, &mut io, ticket, 0);
            assert_eq!(result.is_err(), reply <= 11, "reply {reply}, {fault:?}");
        }
    }
}

#[test]
fn controller_and_keyboard_port_tests_gate_all_device_commands() {
    for command in [0xaa, 0xab] {
        let expected = if command == 0xaa { 0x55 } else { 0 };
        for reply in 0..=u8::MAX {
            if reply == expected {
                continue;
            }
            let mut c = Controller::new();
            let mut io = Io {
                bad_health: Some((command, reply)),
                ..Io::default()
            };
            let ticket = c.begin_reset(0).unwrap();
            assert_eq!(finish(&mut c, &mut io, ticket, 0), Err(Fault::Controller));
            assert!(io.writes.contains(&(true, command)));
            assert!(io.writes.iter().all(|(is_command, _)| *is_command));
            assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
            let operations = io.operations;
            assert_eq!(c.poll_reset(ticket, 1001, &mut io), Err(Fault::Controller));
            assert_eq!(io.operations, operations);
        }
    }
}

#[test]
fn missing_or_parity_faulted_health_replies_fail_then_require_fresh_reset() {
    for command in [0xaa, 0xab] {
        for parity in [false, true] {
            let mut c = Controller::new();
            let mut io = Io {
                missing_health: (!parity).then_some(command),
                parity_health: parity.then_some(command),
                ..Io::default()
            };
            let ticket = c.begin_reset(0).unwrap();
            assert_eq!(
                finish(&mut c, &mut io, ticket, 0),
                Err(if parity {
                    Fault::Controller
                } else {
                    Fault::Timeout
                })
            );
            assert!(io.writes.iter().all(|(is_command, _)| *is_command));
            io.missing_health = None;
            io.parity_health = None;
            let next = c.begin_reset(1001).unwrap();
            assert_ne!(ticket, next);
            let before = io.operations;
            assert_eq!(c.poll_reset(ticket, 1001, &mut io), Err(Fault::WrongTicket));
            assert_eq!(io.operations, before);
            let report = finish(&mut c, &mut io, next, 1001).unwrap();
            assert_eq!(report.epoch, 1);
        }
    }
}

#[test]
fn self_test_state_reset_preserves_saved_mode_and_reasserts_port_disables() {
    let mut c = Controller::new();
    let mut io = Io {
        mode: 0x0f,
        reset_mode_on_test: true,
        ..Io::default()
    };
    let ticket = c.begin_reset(0).unwrap();
    finish(&mut c, &mut io, ticket, 0).unwrap();
    assert_eq!(io.mode, 0x4c);
    let test = io
        .writes
        .iter()
        .position(|write| *write == (true, 0xaa))
        .unwrap();
    assert_eq!(
        &io.writes[test..test + 5],
        &[
            (true, 0xaa),
            (true, 0xad),
            (true, 0xa7),
            (true, 0xab),
            (true, 0xa9)
        ]
    );
    io.byte(false, 0x1e);
    let sample = c.read_sample(&mut io).unwrap().unwrap();
    assert_eq!((sample.epoch, sample.sequence, sample.byte), (1, 1, 0x1e));
}

#[test]
fn real_command_shape_requires_both_bat_id_scanmode_and_irq_disable_before_ready() {
    let mut c = Controller::new();
    let mut io = Io::default();
    assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
    let ticket = c.begin_reset(0).unwrap();
    assert_eq!(io.operations, 0);
    assert_eq!(c.begin_reset(0), Err(Fault::Busy));
    assert_eq!(
        c.poll_reset(ticket + 1, 0, &mut io),
        Err(Fault::WrongTicket)
    );
    assert_eq!(io.operations, 0);
    let report = finish(&mut c, &mut io, ticket, 0).unwrap();
    assert_eq!(
        (report.ticket, report.epoch, report.discarded),
        (ticket, 1, 0)
    );
    assert_eq!(io.mode & 0x73, 0x40);
    assert_eq!(
        io.writes,
        vec![
            (true, 0xad),
            (true, 0xa7),
            (true, 0x20),
            (true, 0xaa),
            (true, 0xad),
            (true, 0xa7),
            (true, 0xab),
            (true, 0xa9),
            (true, 0x60),
            (false, 0),
            (true, 0xae),
            (true, 0xa8),
            (false, 0xff),
            (false, 0xf5),
            (false, 0xf0),
            (false, 2),
            (true, 0xd4),
            (false, 0xff),
            (true, 0xd4),
            (false, 0xf6),
            (true, 0x60),
            (false, 0x40),
            (true, 0x20),
            (true, 0xd4),
            (false, 0xf4),
            (false, 0xf4)
        ]
    );
    let before = io.operations;
    assert_eq!(
        c.poll_reset(ticket, 9999, &mut io),
        Ok(Progress::Ready(report))
    );
    assert_eq!(io.operations, before);
}

const FRESH_PACKET: [u8; 3] = [0x0a, 0x03, 0x01];

fn aux_at_ack(prefix: usize, complete: bool) {
    let mut c = Controller::new();
    let mut io = Io {
        aux_at_keyboard_enable: Some((prefix, complete)),
        ..Io::default()
    };
    let ticket = c.begin_reset(0).unwrap();
    let report = finish(&mut c, &mut io, ticket, 0).unwrap();
    assert_eq!(report.operations as usize, io.operations);
    assert_eq!(report.mouse, complete);
    if !complete {
        assert_eq!(report.discarded, prefix as u32);
        keyboard_alone(&mut c, &mut io, report);
        return;
    }
    assert_eq!(report.discarded, 3);
    for (index, byte) in FRESH_PACKET.into_iter().enumerate() {
        assert_eq!(
            c.read_sample(&mut io),
            Ok(Some(Sample {
                epoch: report.epoch,
                sequence: index as u64 + 1,
                status: 0x21,
                byte,
            }))
        );
    }
    assert_eq!(c.read_sample(&mut io), Ok(None));
}

#[test]
fn unsynchronised_aux_at_ack_cannot_start_a_mouse_epoch() {
    for prefix in 0..=3 {
        let mut c = Controller::new();
        let mut io = Io {
            aux_at_keyboard_enable: Some((prefix, true)),
            stray_aux: Some(0x01),
            ..Io::default()
        };
        let ticket = c.begin_reset(0).unwrap();
        let report = finish(&mut c, &mut io, ticket, 0).unwrap();
        assert!(!report.mouse, "prefix length {prefix}");
        keyboard_alone(&mut c, &mut io, report);
    }
}

#[test]
fn aux_at_ack_one_byte_prefix() {
    aux_at_ack(1, true);
}

#[test]
fn aux_at_ack_two_byte_prefix() {
    aux_at_ack(2, true);
}

#[test]
fn aux_at_ack_whole_packet_preserves_the_next_one() {
    aux_at_ack(3, true);
}

#[test]
fn aux_at_ack_missing_tail_keeps_the_keyboard() {
    aux_at_ack(1, false);
}

#[test]
fn raw_input_preserves_aux_errors_and_bytes_with_no_keyboard_sentinel_rewrite() {
    let mut c = Controller::new();
    let mut io = Io::default();
    let t = c.begin_reset(0).unwrap();
    finish(&mut c, &mut io, t, 0).unwrap();
    let before = io.operations;
    assert_eq!(c.read_sample(&mut io), Ok(None));
    assert_eq!(io.operations - before, 1);
    for (seq, mouse, byte) in [(1, false, 0xe0), (2, true, 0xff), (3, true, 0x80)] {
        io.byte(mouse, byte);
        assert_eq!(
            c.read_sample(&mut io),
            Ok(Some(Sample {
                epoch: 1,
                sequence: seq,
                status: if mouse { 0x21 } else { 1 },
                byte
            }))
        );
    }
    io.queue.push_back((0xc1, 0x37));
    assert_eq!(
        c.read_sample(&mut io),
        Ok(Some(Sample {
            epoch: 1,
            sequence: 4,
            status: 0xc1,
            byte: 0x37
        }))
    );
    let before = io.operations;
    assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
    assert_eq!(io.operations, before);
}

#[test]
fn resend_is_bounded_and_mouse_retry_reissues_d4_prefix() {
    for mouse in [false, true] {
        let mut c = Controller::new();
        let mut io = Io {
            resend: 2,
            resend_mouse: mouse,
            ..Io::default()
        };
        let t = c.begin_reset(0).unwrap();
        finish(&mut c, &mut io, t, 0).unwrap();
        assert_eq!(
            io.writes.iter().filter(|v| **v == (true, 0xd4)).count(),
            if mouse { 5 } else { 3 }
        );
        let mut c = Controller::new();
        let mut io = Io {
            resend: 3,
            resend_mouse: mouse,
            ..Io::default()
        };
        let t = c.begin_reset(0).unwrap();
        let result = finish(&mut c, &mut io, t, 0);
        if mouse {
            keyboard_alone(&mut c, &mut io, result.unwrap());
        } else {
            assert_eq!(result, Err(Fault::Response));
            assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
        }
    }
}

#[test]
fn missing_ack_wrong_bat_and_changed_controller_mode_fail_closed() {
    for fault in [0, 1, 2, 4] {
        let mut io = Io {
            silence: fault == 0,
            wrong_reply: fault == 1,
            wrong_bat: fault == 2,
            bad_mode: fault == 4,
            ..Io::default()
        };
        let mut c = Controller::new();
        let t = c.begin_reset(0).unwrap();
        let error = finish(&mut c, &mut io, t, 0).unwrap_err();
        assert_eq!(
            error,
            match fault {
                0 => Fault::Timeout,
                1 | 2 => Fault::Response,
                _ => Fault::Controller,
            }
        );
        let before = io.operations;
        assert_eq!(c.poll_reset(t, 2000, &mut io), Err(error));
        assert_eq!(io.operations, before);
    }
}

#[test]
fn another_device_than_a_plain_mouse_leaves_the_keyboard() {
    let mut c = Controller::new();
    let mut io = Io {
        mouse_id: 3,
        ..Io::default()
    };
    let ticket = c.begin_reset(0).unwrap();
    let report = finish(&mut c, &mut io, ticket, 0).unwrap();
    keyboard_alone(&mut c, &mut io, report);
}

#[test]
fn parity_timeout_status_and_clock_rollback_do_not_publish_ready() {
    let mut c = Controller::new();
    let mut io = Io::default();
    let t = c.begin_reset(0).unwrap();
    assert_eq!(c.poll_reset(t, 5, &mut io), Ok(Progress::Pending));
    let before = io.operations;
    assert_eq!(c.poll_reset(t, 4, &mut io), Err(Fault::ClockRollback));
    assert_eq!(io.operations, before);
    let mut c = Controller::new();
    let mut io = Io {
        stuck: true,
        ..Io::default()
    };
    let t = c.begin_reset(0).unwrap();
    assert_eq!(c.poll_reset(t, 0, &mut io), Ok(Progress::Pending));
    assert_eq!(
        c.poll_reset(t, STEP_TICKS + 1, &mut io),
        Err(Fault::Timeout)
    );
    let mut c = Controller::new();
    let mut io = Io {
        parity_device: true,
        ..Io::default()
    };
    let t = c.begin_reset(0).unwrap();
    assert_eq!(finish(&mut c, &mut io, t, 0), Err(Fault::Controller));
}

#[test]
fn drain_overflow_and_fixed_io_budget_terminate_without_a_success_fallback() {
    let mut c = Controller::new();
    let mut io = Io::default();
    for _ in 0..MAX_DRAIN + 1 {
        io.byte(false, 0x1e);
    }
    let t = c.begin_reset(0).unwrap();
    assert_eq!(finish(&mut c, &mut io, t, 0), Err(Fault::DrainOverflow));
    assert_eq!(io.queue.len(), 1);
    let mut c = Controller::new();
    let mut io = Io {
        stuck: true,
        ..Io::default()
    };
    let t = c.begin_reset(0).unwrap();
    for _ in 0..MAX_OPERATIONS * 2 {
        assert_eq!(c.poll_reset(t, 0, &mut io), Ok(Progress::Pending));
    }
    assert_eq!(io.operations, 1, "one look in one tick");
}

#[test]
fn a_caller_that_asks_all_the_time_leaves_a_slow_device_its_time() {
    // The input service asks thousands of times in one tick, and the self-tests here end up
    // to 1.9 seconds after the reset.
    let ask = |io: &mut Io| {
        let mut c = Controller::new();
        let ticket = c.begin_reset(0).unwrap();
        for now in 0..RESET_TICKS {
            if now % 190 == 189 {
                io.queue.append(&mut io.held);
            }
            for _ in 0..3000 {
                match c.poll_reset(ticket, now, io) {
                    Ok(Progress::Pending) => {}
                    other => return other,
                }
            }
        }
        panic!("unbounded reset")
    };
    let mut io = Io {
        slow: true,
        ..Io::default()
    };
    let Ok(Progress::Ready(report)) = ask(&mut io) else {
        panic!("a slow device lost its reset")
    };
    assert!(report.mouse);
    let mut io = Io {
        missing_health: Some(0xa9),
        ..Io::default()
    };
    let Ok(Progress::Ready(report)) = ask(&mut io) else {
        panic!("a silent second port ended the reset")
    };
    assert!(!report.mouse && report.operations < 200);
}

#[test]
fn giving_up_the_mouse_does_not_renew_the_limit_of_the_whole_reset() {
    // Every reply of the keyboard comes just in time and it asks for two repeats. The mouse
    // never answers.
    struct Late {
        io: Io,
        now: u64,
        since: Option<u64>,
    }
    impl Ports for Late {
        fn status(&mut self) -> u8 {
            let status = self.io.status();
            if status & 1 == 0 {
                self.since = None;
                return status;
            }
            let since = *self.since.get_or_insert(self.now);
            let limit = match self.io.queue[0].1 {
                0xaa => SELF_TEST_TICKS,
                _ => STEP_TICKS,
            };
            if self.now - since >= limit - 2 {
                status
            } else {
                0
            }
        }
        fn read_data(&mut self) -> u8 {
            self.since = None;
            self.io.read_data()
        }
        fn command(&mut self, value: u8) {
            self.io.command(value);
        }
        fn data(&mut self, value: u8) {
            self.io.data(value);
        }
    }
    let mut late = Late {
        io: Io {
            silent_mouse: true,
            resend: 2,
            ..Io::default()
        },
        now: 0,
        since: None,
    };
    let mut c = Controller::new();
    let ticket = c.begin_reset(0).unwrap();
    let ended = loop {
        match c.poll_reset(ticket, late.now, &mut late) {
            Ok(Progress::Pending) => late.now += 1,
            other => break (late.now, other),
        }
    };
    assert_eq!(ended, (RESET_TICKS, Err(Fault::Timeout)));
    assert!(
        late.io
            .writes
            .iter()
            .filter(|w| **w == (true, 0xa7))
            .count()
            == 3
    );
}

#[test]
fn a_controller_without_a_second_port_need_not_keep_its_bit() {
    let mut io = Io {
        missing_health: Some(0xa9),
        no_second_port: true,
        ..Io::default()
    };
    let mut c = Controller::new();
    let ticket = c.begin_reset(0).unwrap();
    assert!(!finish(&mut c, &mut io, ticket, 0).unwrap().mouse);
}

#[test]
fn detach_and_new_reset_invalidate_old_ticket_epoch_and_all_pre_ready_data() {
    let mut c = Controller::new();
    let mut io = Io::default();
    let old = c.begin_reset(0).unwrap();
    finish(&mut c, &mut io, old, 0).unwrap();
    c.detach();
    let before = io.operations;
    assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
    assert_eq!(io.operations, before);
    io.byte(false, 0x9e);
    io.opposite = true;
    let new = c.begin_reset(20).unwrap();
    assert_ne!(new, old);
    assert_eq!(c.poll_reset(old, 20, &mut io), Err(Fault::WrongTicket));
    let r = finish(&mut c, &mut io, new, 20).unwrap();
    assert_eq!(r.epoch, 2);
    assert_eq!(r.discarded, 2);
    io.byte(true, 7);
    assert_eq!(c.read_sample(&mut io).unwrap().unwrap().sequence, 1);
    let third = c.begin_reset(40).unwrap();
    c.detach();
    assert_eq!(c.poll_reset(third, 40, &mut io), Err(Fault::WrongTicket));
}

#[test]
fn each_partial_reset_reply_failure_requires_a_fresh_reset_before_input() {
    let mut baseline = Controller::new();
    let mut baseline_io = Io::default();
    let ticket = baseline.begin_reset(0).unwrap();
    finish(&mut baseline, &mut baseline_io, ticket, 0).unwrap();
    assert_eq!(baseline_io.replies, 16);

    for reply in 1..=baseline_io.replies {
        for fault in [ReplyFault::Corrupt, ReplyFault::Parity, ReplyFault::Missing] {
            let mut c = Controller::new();
            let mut io = Io::default();
            let first = c.begin_reset(0).unwrap();
            finish(&mut c, &mut io, first, 0).unwrap();

            io.replies = 0;
            io.reply_fault = Some((reply, fault));
            let failed = c.begin_reset(2000).unwrap();
            let result = finish(&mut c, &mut io, failed, 2000);
            assert!(io.replies >= reply, "injection point was not reached");
            // The replies of the second port and of the mouse on it.
            if matches!(reply, 4 | 10..=13 | 15) {
                keyboard_alone(&mut c, &mut io, result.unwrap());
            } else {
                let error = result.expect_err(&format!("reply {reply}, {fault:?} published Ready"));
                assert!(matches!(
                    error,
                    Fault::Controller | Fault::Response | Fault::Timeout
                ));
                let before = io.operations;
                assert_eq!(c.poll_reset(failed, 4000, &mut io), Err(error));
                assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
                assert_eq!(io.operations, before);
            }

            io.reply_fault = None;
            let recovered = c.begin_reset(4000).unwrap();
            assert_ne!(recovered, failed);
            let before = io.operations;
            assert_eq!(c.poll_reset(failed, 4000, &mut io), Err(Fault::WrongTicket));
            assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
            assert_eq!(io.operations, before);
            let stale_replies = io.queue.len() as u32;
            let report = finish(&mut c, &mut io, recovered, 4000).unwrap();
            let earlier = 1 + u64::from(matches!(reply, 4 | 10..=13 | 15));
            assert_eq!((report.ticket, report.epoch), (recovered, earlier + 1));
            assert!(report.mouse);
            assert_eq!(report.discarded, stale_replies);
            assert_eq!(io.mode & 0x73, 0x40);
            assert_eq!(c.read_sample(&mut io), Ok(None));

            for (sequence, mouse, byte) in [(1, false, 0x1e), (2, true, 0x08)] {
                io.byte(mouse, byte);
                assert_eq!(
                    c.read_sample(&mut io),
                    Ok(Some(Sample {
                        epoch: report.epoch,
                        sequence,
                        status: if mouse { 0x21 } else { 1 },
                        byte,
                    }))
                );
            }
        }
    }
}

#[test]
fn a_computer_without_the_controller_goes_on_after_the_failed_reset() {
    struct Nothing;
    impl Ports for Nothing {
        fn status(&mut self) -> u8 {
            0xff
        }
        fn read_data(&mut self) -> u8 {
            0xff
        }
        fn command(&mut self, _: u8) {}
        fn data(&mut self, _: u8) {}
    }
    let mut c = Controller::new();
    assert_eq!(c.go_without(0), Err(Fault::WrongTicket));
    let mut last = 0;
    for start in [0, 1000] {
        let ticket = c.begin_reset(start).unwrap();
        assert_eq!(c.go_without(ticket), Err(Fault::WrongTicket)); // not failed yet
        let mut now = start;
        while c.poll_reset(ticket, now, &mut Nothing) == Ok(Progress::Pending) {
            now += 1;
            assert!(
                now < start + 100,
                "too slow for the start of the input service"
            );
        }
        assert!(!c.try_again(ticket, now), "nothing answered");
        assert!(c.go_without(ticket + 1).is_err());
        let report = c.go_without(ticket).unwrap();
        assert!(report.epoch > last);
        assert_ne!(report.operations, 0, "the client refuses such a report");
        last = report.epoch;
        assert_eq!(
            c.poll_reset(ticket, now, &mut Nothing),
            Ok(Progress::Absent(report))
        );
        assert_eq!(c.read_sample(&mut Nothing), Ok(None));
    }
    c.detach();
    assert_eq!(c.read_sample(&mut Nothing), Err(Fault::NeedsReset));
}

/// Polls until the reset is ready or failed; the tick of the answer comes with it.
fn settle(c: &mut Controller, io: &mut impl Ports, ticket: u64, mut now: u64) -> (u64, bool) {
    let start = now;
    loop {
        match c.poll_reset(ticket, now, io) {
            Ok(Progress::Pending) => now += 1,
            result => return (now, result.is_ok()),
        }
        assert!(now - start <= 1000);
    }
}

#[test]
fn a_controller_without_a_keyboard_goes_on_after_two_attempts() {
    let without = |silence, wrong_reply, parity_device| Io {
        silence,
        wrong_reply,
        parity_device,
        ..Io::default()
    };
    for mut io in [
        without(true, false, false),
        without(false, true, false),
        without(false, false, true),
    ] {
        let mut c = Controller::new();
        let ticket = c.begin_reset(0).unwrap();
        let (now, ready) = settle(&mut c, &mut io, ticket, 0);
        assert!(!ready);
        assert!(!c.try_again(ticket + 1, now));
        assert!(c.try_again(ticket, now));
        assert_eq!(c.go_without(ticket), Err(Fault::WrongTicket)); // the second one runs
        let (now, ready) = settle(&mut c, &mut io, ticket, now);
        assert!(!ready);
        assert!(!c.try_again(ticket, now), "no third attempt");
        assert!(now < 800, "too slow for the start of the input service");
        let report = c.go_without(ticket).unwrap();
        assert!(!report.mouse);
        // A late byte of the device belongs to nobody.
        io.byte(false, 0x1e);
        assert_eq!(c.read_sample(&mut io), Ok(None));
    }
}

#[test]
fn one_disturbance_does_not_switch_off_the_keyboard() {
    let mut c = Controller::new();
    let mut io = Io {
        silence: true,
        ..Io::default()
    };
    let ticket = c.begin_reset(0).unwrap();
    let (now, ready) = settle(&mut c, &mut io, ticket, 0);
    assert!(!ready);
    io.silence = false;
    assert!(c.try_again(ticket, now));
    let report = finish(&mut c, &mut io, ticket, now).unwrap();
    assert!(report.mouse && report.ticket == ticket);
    // The next reset has its own second attempt.
    io.silence = true;
    let ticket = c.begin_reset(now + 1000).unwrap();
    let (now, _) = settle(&mut c, &mut io, ticket, now + 1000);
    assert!(c.try_again(ticket, now));
}

#[test]
fn the_second_attempt_leaves_a_keyboard_its_self_test() {
    // An old key arrives where the answer to the reset belongs, so the first attempt fails while
    // the keyboard tests itself. Until that is over it takes no command.
    struct Busy {
        io: Io,
        now: u64,
        free: u64,
    }
    impl Ports for Busy {
        fn status(&mut self) -> u8 {
            self.io.status()
        }
        fn read_data(&mut self) -> u8 {
            self.io.read_data()
        }
        fn command(&mut self, value: u8) {
            self.io.command(value)
        }
        fn data(&mut self, value: u8) {
            let first = self.free == 0 && value == 0xff;
            let deaf = self.now < self.free && !self.io.write_mode;
            self.io.data(value);
            if first {
                self.free = self.now + 150;
                self.io.queue.clear();
                self.io.byte(false, 0x1e);
            } else if deaf {
                self.io.queue.clear();
            }
        }
    }
    let mut c = Controller::new();
    let mut io = Busy {
        io: Io::default(),
        now: 0,
        free: 0,
    };
    let ticket = c.begin_reset(0).unwrap();
    let mut failed = false;
    let report = loop {
        match c.poll_reset(ticket, io.now, &mut io) {
            Ok(Progress::Pending) => io.now += 1,
            Ok(Progress::Ready(report)) => break report,
            other => {
                assert!(!failed, "{other:?}");
                failed = true;
                assert!(c.try_again(ticket, io.now));
            }
        }
    };
    assert!(failed && report.mouse);
}

#[test]
fn a_report_without_ps2_is_always_one_that_the_client_accepts() {
    // The first look comes too late, so there was no operation at all.
    let mut c = Controller::new();
    let ticket = c.begin_reset(0).unwrap();
    assert_eq!(
        c.poll_reset(ticket, RESET_TICKS, &mut Io::default()),
        Err(Fault::Timeout)
    );
    assert_eq!(c.go_without(ticket).unwrap().operations, 1);
}

#[test]
fn a_delayed_retry_checks_the_clock_even_during_the_pause() {
    for rollback in [false, true] {
        let mut c = Controller::new();
        let mut io = Io {
            silence: true,
            ..Io::default()
        };
        let ticket = c.begin_reset(0).unwrap();
        let (failed, ready) = settle(&mut c, &mut io, ticket, 0);
        assert!(!ready);
        let retry = failed + 10;
        assert!(c.try_again(ticket, retry));
        let before = io.operations;
        if rollback {
            assert_eq!(
                c.poll_reset(ticket, retry - 1, &mut io),
                Err(Fault::ClockRollback)
            );
            assert_eq!(c.go_without(ticket), Err(Fault::ClockRollback));
        } else {
            assert_eq!(c.poll_reset(ticket, retry, &mut io), Ok(Progress::Pending));
        }
        assert_eq!(io.operations, before);
    }
}

#[test]
fn a_clock_that_ran_back_stays_a_failure() {
    let mut c = Controller::new();
    let mut io = Io::default();
    let ticket = c.begin_reset(100).unwrap();
    assert_eq!(c.poll_reset(ticket, 99, &mut io), Err(Fault::ClockRollback));
    assert!(!c.try_again(ticket, 101));
    assert_eq!(c.go_without(ticket), Err(Fault::ClockRollback));
}

fn waiting_for_mouse_tail() -> (Controller, Io, u64, u64) {
    let mut c = Controller::new();
    let mut io = Io {
        aux_at_keyboard_enable: Some((1, false)),
        ..Io::default()
    };
    let ticket = c.begin_reset(0).unwrap();
    // The final keyboard ACK is consumed while the mouse still owes two bytes.
    let ack = (0..RESET_TICKS)
        .find(|&now| {
            assert_eq!(c.poll_reset(ticket, now, &mut io), Ok(Progress::Pending));
            io.aux_at_keyboard_enable.is_none() && io.queue.is_empty()
        })
        .expect("keyboard ACK");
    (c, io, ticket, ack)
}

#[test]
fn aux_error_before_keyboard_ack_still_requires_a_valid_reply() {
    for fault in [0x40, 0x80] {
        for (ack_fault, prefix, expected) in [
            (None, false, None),
            (Some(ReplyFault::Missing), false, Some(Fault::Timeout)),
            (Some(ReplyFault::Corrupt), false, Some(Fault::Response)),
            (Some(ReplyFault::Parity), false, Some(Fault::Controller)),
            (None, true, Some(Fault::Response)),
        ] {
            let mut c = Controller::new();
            let mut io = Io {
                aux_at_keyboard_enable: Some((1, false)),
                aux_fault_before_ack: Some((fault, ack_fault)),
                keyboard_prefix_after_ack: prefix,
                ..Io::default()
            };
            let ticket = c.begin_reset(0).unwrap();
            let result = finish(&mut c, &mut io, ticket, 0);
            assert!(io.aux_fault_before_ack.is_none());
            if let Some(error) = expected {
                assert_eq!(
                    result,
                    Err(error),
                    "{fault:#x} {ack_fault:?} prefix={prefix}"
                );
                assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
            } else {
                keyboard_alone(&mut c, &mut io, result.unwrap());
            }
        }
    }
}

#[test]
fn mouse_tail_errors_only_disable_the_mouse_for_aux_data() {
    for fault in [0x40, 0x80] {
        for mouse in [false, true] {
            let (mut c, mut io, ticket, ack) = waiting_for_mouse_tail();
            io.byte(mouse, 0xe0);
            io.queue.back_mut().unwrap().0 |= fault;
            let result = finish(&mut c, &mut io, ticket, ack + 1);
            if mouse {
                keyboard_alone(&mut c, &mut io, result.unwrap());
            } else {
                assert_eq!(result, Err(Fault::Controller));
                assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
            }
        }
    }
}

#[test]
fn keyboard_prefix_at_mouse_tail_timeout_requires_a_fresh_reset() {
    let (mut c, mut io, ticket, ack) = waiting_for_mouse_tail();
    let timeout = ack + STEP_TICKS;
    assert_eq!(
        c.poll_reset(ticket, timeout - 1, &mut io),
        Ok(Progress::Pending)
    );
    io.byte(false, 0xe0);
    assert_eq!(
        finish(&mut c, &mut io, ticket, timeout),
        Err(Fault::Response)
    );
    assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
    let retry = timeout + STEP_TICKS;
    assert!(c.try_again(ticket, retry));
    assert!(finish(&mut c, &mut io, ticket, retry).unwrap().mouse);
}

#[test]
fn aux_at_ack_must_not_split_an_extended_keyboard_code() {
    let mut c = Controller::new();
    let mut io = Io {
        aux_at_keyboard_enable: Some((1, true)),
        keyboard_prefix_after_ack: true,
        ..Io::default()
    };
    let ticket = c.begin_reset(0).unwrap();
    assert_eq!(finish(&mut c, &mut io, ticket, 0), Err(Fault::Response));
    assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
    assert!(c.try_again(ticket, 100));
    assert!(finish(&mut c, &mut io, ticket, 100).unwrap().mouse);
}

#[test]
fn aux_fault_with_live_keyboard_prefix_requires_retry() {
    for fault in [0x40, 0x80] {
        let (mut c, mut io, ticket, ack) = waiting_for_mouse_tail();
        io.byte(true, 0x08);
        io.queue.back_mut().unwrap().0 |= fault;
        io.byte(false, 0xe0);
        assert_eq!(
            finish(&mut c, &mut io, ticket, ack + 1),
            Err(Fault::Response)
        );
        assert_eq!(io.queue.front().unwrap().1, 0xe0);
        assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
        let retry = ack + STEP_TICKS;
        assert!(c.try_again(ticket, retry));
        assert!(finish(&mut c, &mut io, ticket, retry).unwrap().mouse);
    }
}

#[test]
fn new_tickets_recover_after_repeated_absence_without_old_bytes_or_tickets() {
    let mut c = Controller::new();
    let mut io = Io {
        silence: true,
        ..Io::default()
    };
    let mut start = 0;
    let mut old = 0;
    let mut epoch = 0;
    for _ in 0..3 {
        let ticket = c.begin_reset(start).unwrap();
        assert!(ticket > old);
        let before = io.operations;
        assert_eq!(c.poll_reset(old, start, &mut io), Err(Fault::WrongTicket));
        assert_eq!(io.operations, before);
        let (now, ready) = settle(&mut c, &mut io, ticket, start);
        assert!(!ready);
        assert!(c.try_again(ticket, now));
        let (now, ready) = settle(&mut c, &mut io, ticket, now);
        assert!(!ready);
        assert!(!c.try_again(ticket, now));
        let absent = c.go_without(ticket).unwrap();
        assert_eq!(absent.epoch, epoch + 1);
        epoch = absent.epoch;
        // Delayed ACK/BAT, AUX fragments and old scan bytes never escape Absent.
        for (aux, byte) in [(false, 0xfa), (false, 0xaa), (true, 0x09), (false, 0x1e)] {
            io.byte(aux, byte);
        }
        let before = io.operations;
        assert_eq!(c.read_sample(&mut io), Ok(None));
        assert_eq!(io.operations, before);
        assert_eq!(c.begin_reset(now - 1), Err(Fault::ClockRollback));
        old = ticket;
        start = now + RESET_TICKS;
    }
    io.silence = false;
    let ticket = c.begin_reset(start).unwrap();
    let before = io.operations;
    assert_eq!(c.poll_reset(old, start, &mut io), Err(Fault::WrongTicket));
    assert_eq!(c.read_sample(&mut io), Err(Fault::NeedsReset));
    assert_eq!(io.operations, before);
    let report = finish(&mut c, &mut io, ticket, start).unwrap();
    assert_eq!(report.epoch, epoch + 1);
    assert_eq!(report.discarded, 4);
    assert_eq!(c.read_sample(&mut io), Ok(None));
    io.byte(false, 0x30);
    assert_eq!(
        c.read_sample(&mut io),
        Ok(Some(Sample {
            epoch: report.epoch,
            sequence: 1,
            status: 1,
            byte: 0x30,
        }))
    );
}

use nieuw_os_usb_core::storage::{
    select, Disk, Event, Gone, Outcome, Size, Step, Storage, PAUSE_MS,
};

const INTERFACE: [u8; 9] = [9, 4, 0, 0, 2, 8, 6, 0x50, 0];
const INPUT: [u8; 7] = [7, 5, 0x81, 2, 0, 2, 0];
const OUTPUT: [u8; 7] = [7, 5, 0x02, 2, 0, 2, 0];
const STICK: Storage = Storage {
    configuration_value: 1,
    interface_number: 0,
    input: 0x81,
    output: 0x02,
};

fn configuration(interfaces: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let [low, high] = (9 + body.len() as u16).to_le_bytes();
    [&[9, 2, low, high, interfaces, 1, 0, 0x80, 50], &body[..]].concat()
}

#[test]
fn a_stick_is_found_also_with_a_second_protocol() {
    let plain = configuration(1, &[&INTERFACE, &INPUT, &OUTPUT]);
    assert_eq!(select(&plain), Some(STICK));
    let second: &[u8] = &[9, 4, 0, 1, 2, 8, 6, 0x62, 0];
    let both = configuration(1, &[&INTERFACE, &INPUT, &OUTPUT, second, &INPUT, &OUTPUT]);
    assert_eq!(select(&both), Some(STICK));
    // The other way round, the protocol that this driver speaks is not the normal one.
    let first: &[u8] = &[9, 4, 0, 0, 2, 8, 6, 0x62, 0];
    let second: &[u8] = &[9, 4, 0, 1, 2, 8, 6, 0x50, 0];
    let other = configuration(1, &[first, &INPUT, &OUTPUT, second, &INPUT, &OUTPUT]);
    assert_eq!(select(&other), None);
}

#[test]
fn a_stick_that_can_also_type_is_no_stick() {
    let keyboard: &[&[u8]] = &[
        &[9, 4, 1, 0, 1, 3, 1, 1, 0],
        &[9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0],
        &[7, 5, 0x83, 3, 8, 0, 4],
    ];
    let parts = [&[&INTERFACE[..], &INPUT, &OUTPUT][..], keyboard].concat();
    // Also when it lies about the number of interfaces.
    for interfaces in [0, 1, 2] {
        assert_eq!(select(&configuration(interfaces, &parts)), None);
    }
}

#[test]
fn wrong_interfaces_and_endpoints_are_refused() {
    let isochronous: &[u8] = &[7, 5, 0x83, 1, 0, 2, 1];
    for parts in [
        &[&INTERFACE[..], &INPUT][..],
        &[&INTERFACE, &INPUT, &INPUT],
        &[&INTERFACE, &INPUT, &OUTPUT, &INPUT],
        &[&INTERFACE, &INPUT, &OUTPUT, isochronous],
        &[&INTERFACE, &INPUT, isochronous],
        &[&INPUT, &OUTPUT],
        &[&INTERFACE, &INTERFACE, &INPUT, &OUTPUT],
    ] {
        assert_eq!(select(&configuration(1, parts)), None);
    }
    let bytes = configuration(1, &[&INTERFACE, &INPUT, &OUTPUT]);
    for length in 0..bytes.len() {
        assert_eq!(select(&bytes[..length]), None);
    }
    for at in 0..bytes.len() {
        for value in 0..=255 {
            let mut changed = bytes.clone();
            changed[at] = value;
            if let Some(found) = select(&changed) {
                assert!(found.input & 0x8f > 0x80 && (1..16).contains(&found.output));
            }
        }
    }
}

/// A disk that follows the specification, except for the faults that a test sets.
struct Model {
    blocks: u32,
    block_bytes: u32,
    kind: u8,
    /// Sense key and code that the next commands fail with.
    sense: Vec<[u8; 2]>,
    /// The sense data that tells why the last command failed.
    told: [u8; 2],
    command: Vec<u8>,
    status: [u8; 13],
    halted: bool,
    commands: Vec<u8>,
    resets: usize,
}
impl Model {
    fn new() -> Self {
        Self {
            blocks: 1000,
            block_bytes: 512,
            kind: 0,
            sense: Vec::new(),
            told: [0; 2],
            command: Vec::new(),
            status: [0; 13],
            halted: false,
            commands: Vec::new(),
            resets: 0,
        }
    }
    fn data(&self) -> Vec<u8> {
        match self.command[15] {
            0x12 => [&[self.kind, 0x80, 4, 2, 31][..], &[b'x'; 31]].concat(),
            0x03 => {
                let mut sense = vec![0; 18];
                (sense[0], sense[2], sense[7], sense[12]) = (0x70, self.told[0], 10, self.told[1]);
                sense
            }
            0x25 => {
                let last = self.blocks.wrapping_sub(1).to_be_bytes();
                [last, self.block_bytes.to_be_bytes()].concat()
            }
            _ => Vec::new(),
        }
    }
    fn answer(&mut self, step: Step) -> Answer {
        match step {
            Step::Send(command) => {
                let command = command.bytes();
                assert_eq!(&command[..4], b"USBC");
                assert_eq!(command[13], 0, "the first logical unit");
                // Nothing that writes, ever.
                assert!([0x00, 0x03, 0x12, 0x25, 0x28].contains(&command[15]));
                self.command = command.to_vec();
                self.commands.push(command[15]);
                self.status = [0; 13];
                self.status[..4].copy_from_slice(b"USBS");
                self.status[4..8].copy_from_slice(&command[4..8]);
                if ![0x03, 0x12].contains(&command[15]) && !self.sense.is_empty() {
                    self.told = self.sense.remove(0);
                    self.status[8..12].copy_from_slice(&command[8..12]);
                    self.status[12] = 1;
                    self.halted = command[8..12] != [0; 4];
                }
                Answer::Done
            }
            Step::Receive(_) | Step::ReceiveBlocks(_) if self.halted => Answer::Stalled,
            Step::Receive(13) => Answer::Bytes(self.status.to_vec()),
            Step::Receive(length) => {
                let data = self.data();
                assert_eq!(data.len(), usize::from(length));
                Answer::Bytes(data)
            }
            Step::ReceiveBlocks(length) => Answer::Blocks(length),
            Step::ClearHalt(endpoint) => {
                self.halted &= endpoint != STICK.input;
                Answer::Done
            }
            Step::Control(setup) => {
                assert_eq!(setup[..4], [0x21, 0xff, 0, 0]);
                self.resets += 1;
                Answer::Done
            }
            Step::Pause => Answer::Done,
        }
    }
}
#[derive(Clone, Debug)]
enum Answer {
    Done,
    Bytes(Vec<u8>),
    Blocks(u32),
    Stalled,
    Failed,
}
impl Answer {
    fn give(&self, disk: &mut Disk) -> Option<Event> {
        disk.finished(match self {
            Self::Done => Outcome::Done,
            Self::Bytes(bytes) => Outcome::Bytes(bytes),
            Self::Blocks(length) => Outcome::Blocks(*length),
            Self::Stalled => Outcome::Stalled,
            Self::Failed => Outcome::Failed,
        })
    }
}

/// Runs until the disk reports something. `change` may replace an answer.
fn run(
    disk: &mut Disk,
    model: &mut Model,
    mut change: impl FnMut(Step, Answer) -> Answer,
) -> Option<Event> {
    for _ in 0..3_000 {
        let step = disk.step()?;
        let answer = model.answer(step);
        if let Some(event) = change(step, answer).give(disk) {
            return Some(event);
        }
    }
    panic!("no end");
}
fn ready(model: &mut Model) -> Disk {
    let mut disk = Disk::new(STICK);
    let size = Size {
        blocks: model.blocks,
        block_bytes: model.block_bytes,
    };
    assert_eq!(
        run(&mut disk, model, |_, answer| answer),
        Some(Event::Ready(size))
    );
    disk
}

#[test]
fn a_disk_gets_ready_and_gives_blocks() {
    for (blocks, block_bytes) in [(1, 512), (1000, 4096), (u32::MAX, 512)] {
        let mut model = Model {
            blocks,
            block_bytes,
            ..Model::new()
        };
        let mut disk = ready(&mut model);
        assert_eq!(model.commands, [0x12, 0x00, 0x25]);
        assert_eq!(disk.step(), None);
        assert!(disk.read(blocks - 1, 1));
        assert!(!disk.read(0, 1), "one at a time");
        let end = run(&mut disk, &mut model, |_, answer| answer);
        assert_eq!(end, Some(Event::Read(true)));
        // READ (10): the address and the number of blocks, both with the high byte first.
        let [a, b, c, d] = (blocks - 1).to_be_bytes();
        assert_eq!(
            model.command[15..25],
            [0x28, 0, a, b, c, d, 0, 0, 1, 0],
            "{blocks}"
        );
        assert_eq!(model.command[8..12], block_bytes.to_le_bytes());
    }
}

#[test]
fn a_read_outside_the_disk_or_too_long_does_not_start() {
    let mut disk = Disk::new(STICK);
    assert!(!disk.read(0, 1), "not ready");
    let mut model = Model::new();
    let mut disk = ready(&mut model);
    for (first, count) in [
        (0, 0),
        (1000, 1),
        (999, 2),
        (u32::MAX, 1),
        (u32::MAX, u16::MAX),
        (0, 129),
    ] {
        assert!(!disk.read(first, count), "{first} {count}");
        assert_eq!(disk.step(), None);
    }
    assert!(disk.read(872, 128));
}

#[test]
fn a_slow_disk_gets_ready_and_an_empty_reader_does_not() {
    let mut model = Model {
        sense: vec![[6, 0x28], [2, 4], [2, 4], [6, 0x29]],
        ..Model::new()
    };
    ready(&mut model);
    let gone = |mut model: Model| {
        let mut disk = Disk::new(STICK);
        let end = run(&mut disk, &mut model, |_, answer| answer);
        assert_eq!(disk.step(), None);
        assert!(!disk.read(0, 1));
        assert_eq!(disk.finished(Outcome::Done), None);
        end
    };
    let sense = |sense, times| Model {
        sense: vec![sense; times],
        ..Model::new()
    };
    assert_eq!(gone(sense([2, 0x3a], 1)), Some(Event::Gone(Gone::Empty)));
    assert_eq!(gone(sense([2, 4], 200)), Some(Event::Gone(Gone::NotReady)));
    for kind in [5, 0x0e, 0x20, 0x7f] {
        let model = Model {
            kind,
            ..Model::new()
        };
        assert_eq!(gone(model), Some(Event::Gone(Gone::Kind)));
    }
    for (blocks, block_bytes) in [(0, 512), (9, 0), (9, 511), (9, 2048), (9, u32::MAX)] {
        let model = Model {
            blocks,
            block_bytes,
            ..Model::new()
        };
        assert_eq!(gone(model), Some(Event::Gone(Gone::Size)));
    }
}

#[test]
fn a_failed_inquiry_does_not_hide_the_kind() {
    let mut model = Model {
        kind: 5,
        ..Model::new()
    };
    let mut disk = Disk::new(STICK);
    let mut first = true;
    let end = run(&mut disk, &mut model, |step, answer| match (step, answer) {
        (Step::Receive(13), Answer::Bytes(mut status)) if first => {
            first = false;
            status[12] = 1;
            Answer::Bytes(status)
        }
        (_, answer) => answer,
    });
    assert_eq!(end, Some(Event::Gone(Gone::Kind)));
}

#[test]
fn a_bad_place_fails_one_read_and_another_card_ends_the_disk() {
    let mut model = Model::new();
    let mut disk = ready(&mut model);
    for _ in 0..10 {
        model.sense = vec![[3, 0x11]];
        assert!(disk.read(7, 8));
        let end = run(&mut disk, &mut model, |_, answer| answer);
        assert_eq!(end, Some(Event::Read(false)));
    }
    assert!(disk.read(15, 8));
    let end = run(&mut disk, &mut model, |_, answer| answer);
    assert_eq!((end, model.resets), (Some(Event::Read(true)), 0));
    for sense in [[6, 0x28], [6, 0x29], [2, 0x3a], [2, 4]] {
        let mut model = Model::new();
        let mut disk = ready(&mut model);
        model.sense = vec![sense];
        assert!(disk.read(0, 1));
        let end = run(&mut disk, &mut model, |_, answer| answer);
        assert_eq!(end, Some(Event::Gone(Gone::Changed)));
    }
}

#[test]
fn only_a_complete_answer_counts() {
    // Each of these changes one answer of a read. None may give `Read(true)`.
    let status = |at: usize, value: u8| {
        move |step, answer: Answer| match (step, answer) {
            (Step::Receive(13), Answer::Bytes(mut status)) => {
                status[at] ^= value;
                Answer::Bytes(status)
            }
            (_, answer) => answer,
        }
    };
    let mut changes: Vec<Box<dyn FnMut(Step, Answer) -> Answer>> = Vec::new();
    for at in 0..13 {
        for bit in 0..8 {
            changes.push(Box::new(status(at, 1 << bit)));
        }
    }
    for short in [0, 1, 511, 513, u32::MAX] {
        changes.push(Box::new(move |step, answer| match step {
            Step::ReceiveBlocks(512) => Answer::Blocks(short),
            _ => answer,
        }));
    }
    for length in [0, 12, 14, 31] {
        changes.push(Box::new(move |step, answer| match step {
            Step::Receive(13) => Answer::Bytes(vec![0x55; length]),
            _ => answer,
        }));
    }
    // It leaves out the data and sends its status in that place.
    changes.push(Box::new(|step, answer| match step {
        Step::ReceiveBlocks(_) => Answer::Blocks(13),
        Step::Receive(13) => Answer::Failed,
        _ => answer,
    }));
    changes.push(Box::new(|step, answer| match step {
        Step::ReceiveBlocks(_) => Answer::Bytes(vec![0; 13]),
        _ => answer,
    }));
    for (number, change) in changes.iter_mut().enumerate() {
        let mut model = Model::new();
        let mut disk = ready(&mut model);
        for turn in 1..=3 {
            assert!(disk.read(0, 1));
            match run(&mut disk, &mut model, &mut *change) {
                Some(Event::Gone(_)) => break,
                Some(Event::Read(false)) if turn < 3 => {}
                end => panic!("change {number}, turn {turn}: {end:?}"),
            }
        }
        assert_eq!(disk.step(), None, "change {number}");
    }
}

#[test]
fn a_reset_goes_in_the_order_of_the_specification_and_helps() {
    let mut model = Model::new();
    let mut disk = ready(&mut model);
    assert!(disk.read(0, 1));
    let mut steps = Vec::new();
    let end = run(&mut disk, &mut model, |step, answer| {
        steps.push(step);
        match step {
            Step::ReceiveBlocks(_) => Answer::Failed,
            _ => answer,
        }
    });
    assert_eq!(end, Some(Event::Read(false)));
    assert_eq!(
        steps[2..5],
        [
            Step::Control([0x21, 0xff, 0, 0, 0, 0, 0, 0]),
            Step::ClearHalt(0x81),
            Step::ClearHalt(0x02),
        ]
    );
    // A change of the card can be the reason, so the disk is asked.
    assert_eq!(model.commands.last(), Some(&0x03));
    assert!(disk.read(0, 1));
    let end = run(&mut disk, &mut model, |_, answer| answer);
    assert_eq!(end, Some(Event::Read(true)));

    // A reset that fails ends the disk.
    for failing in 2..5 {
        let mut model = Model::new();
        let mut disk = ready(&mut model);
        assert!(disk.read(0, 1));
        let mut count = 0;
        let end = run(&mut disk, &mut model, |step, answer| {
            count += 1;
            match step {
                Step::ReceiveBlocks(_) => Answer::Failed,
                _ if count == failing + 1 => Answer::Stalled,
                _ => answer,
            }
        });
        assert_eq!(end, Some(Event::Gone(Gone::Broken)));
    }
}

#[test]
fn a_halted_status_is_asked_once_more() {
    for halts in 1..=2 {
        let mut model = Model::new();
        let mut disk = ready(&mut model);
        assert!(disk.read(0, 1));
        let mut left = halts;
        let end = run(&mut disk, &mut model, |step, answer| {
            if step == Step::Receive(13) && left > 0 {
                left -= 1;
                return Answer::Stalled;
            }
            answer
        });
        assert_eq!(end, Some(Event::Read(halts == 1)));
        assert_eq!(model.resets, halts - 1);
    }
}

#[test]
fn a_silent_disk_is_given_up_soon() {
    let mut disk = Disk::new(STICK);
    let mut model = Model::new();
    let mut failed = 0;
    let end = run(&mut disk, &mut model, |step, answer| match step {
        Step::Receive(_) | Step::Send(_) => {
            failed += 1;
            Answer::Failed
        }
        _ => answer,
    });
    assert_eq!((end, failed), (Some(Event::Gone(Gone::NotReady)), 11));
}

#[test]
fn random_answers_never_panic_or_go_on_forever() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as usize
    };
    for _ in 0..20_000 {
        let mut model = Model::new();
        let mut disk = Disk::new(STICK);
        for _ in 0..4 {
            let end = run(&mut disk, &mut model, |step, answer| {
                if !random().is_multiple_of(4) {
                    return answer;
                }
                match random() % 6 {
                    0 => Answer::Done,
                    1 => Answer::Stalled,
                    2 => Answer::Failed,
                    3 => Answer::Blocks(random() as u32),
                    4 => Answer::Bytes((0..random() % 40).map(|_| random() as u8).collect()),
                    _ => match (step, answer) {
                        (_, Answer::Bytes(mut bytes)) => {
                            let at = random() % bytes.len();
                            bytes[at] = random() as u8;
                            Answer::Bytes(bytes)
                        }
                        (_, answer) => answer,
                    },
                }
            });
            if matches!(end, None | Some(Event::Gone(_))) {
                assert_eq!(disk.step(), None);
                break;
            }
            disk.read(random() as u32 % 1001, random() as u16 % 130);
        }
    }
}

/// Changes the answer to the step with this number, from 0.
fn nth(
    number: usize,
    mut change: impl FnMut(Answer) -> Answer,
) -> impl FnMut(Step, Answer) -> Answer {
    let mut count = 0;
    move |_, answer| {
        count += 1;
        if count == number + 1 {
            change(answer)
        } else {
            answer
        }
    }
}
fn edit(mut edit: impl FnMut(&mut Vec<u8>)) -> impl FnMut(Answer) -> Answer {
    move |answer| match answer {
        Answer::Bytes(mut bytes) => {
            edit(&mut bytes);
            Answer::Bytes(bytes)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_lost_reason_ends_the_disk_because_the_card_may_be_another() {
    // Of a read that the disk refuses: 0 command, 1 data, 2 clear, 3 status, then the
    // question why: 4 command, 5 data, 6 status.
    type Change = Box<dyn FnMut(Answer) -> Answer>;
    let changes: [(usize, Change); 7] = [
        (5, Box::new(|_| Answer::Failed)),
        (6, Box::new(|_| Answer::Failed)),
        (6, Box::new(edit(|status| status[12] = 1))),
        (6, Box::new(edit(|status| status[8] = 18))),
        (6, Box::new(edit(|status| status[8] = 6))),
        (5, Box::new(edit(|sense| sense[0] = 0x72))),
        (5, Box::new(edit(|sense| sense[2] = 0))),
    ];
    for (at, change) in changes {
        let mut model = Model::new();
        let mut disk = ready(&mut model);
        model.sense = vec![[3, 0x11]];
        assert!(disk.read(1, 1));
        let end = run(&mut disk, &mut model, nth(at, change));
        assert_eq!(end, Some(Event::Gone(Gone::Changed)), "{at}");
    }
    // The status of the read itself is lost. The reason is asked after the reset.
    let mut model = Model::new();
    let mut disk = ready(&mut model);
    model.sense = vec![[6, 0x28]];
    assert!(disk.read(1, 1));
    let end = run(&mut disk, &mut model, nth(3, |_| Answer::Failed));
    assert_eq!(end, Some(Event::Gone(Gone::Changed)));
}

#[test]
fn the_status_of_an_earlier_command_does_not_count() {
    let mut model = Model::new();
    let mut disk = ready(&mut model);
    let mut old = Vec::new();
    assert!(disk.read(0, 1));
    let keep = edit(|status| old.clone_from(status));
    assert_eq!(
        run(&mut disk, &mut model, nth(2, keep)),
        Some(Event::Read(true))
    );
    assert!(disk.read(1, 1));
    let replay = edit(|status| status.clone_from(&old));
    assert_eq!(
        run(&mut disk, &mut model, nth(2, replay)),
        Some(Event::Read(false))
    );
}

#[test]
fn a_phase_error_gets_a_reset_and_a_good_read_forgives() {
    let mut model = Model::new();
    let mut disk = ready(&mut model);
    for turn in 1..=10 {
        assert!(disk.read(0, 1));
        let end = run(&mut disk, &mut model, nth(2, edit(|status| status[12] = 2)));
        assert_eq!((end, model.resets), (Some(Event::Read(false)), turn));
        assert!(disk.read(0, 1));
        let end = run(&mut disk, &mut model, |_, answer| answer);
        assert_eq!(end, Some(Event::Read(true)));
    }
}

#[test]
fn an_empty_packet_before_the_status_is_passed_once() {
    for empty in 1..=2 {
        let mut model = Model::new();
        let mut disk = ready(&mut model);
        assert!(disk.read(0, 1));
        let mut left = empty;
        let end = run(&mut disk, &mut model, |step, answer| {
            if step == Step::Receive(13) && left > 0 {
                left -= 1;
                return Answer::Bytes(Vec::new());
            }
            answer
        });
        assert_eq!(end, Some(Event::Read(empty == 1)));
    }
}

#[test]
fn a_stick_that_needs_a_second_gets_it() {
    let mut model = Model::new();
    let mut disk = Disk::new(STICK);
    // Each command that comes too early begins the second again.
    let (mut tries, mut paused) = (0, 0);
    let end = run(&mut disk, &mut model, |step, answer| match step {
        Step::Pause => {
            paused += PAUSE_MS;
            answer
        }
        Step::Send(_) if paused < 1_000 => {
            (tries, paused) = (tries + 1, 0);
            Answer::Stalled
        }
        _ => answer,
    });
    assert_eq!(tries, 1);
    assert!(matches!(end, Some(Event::Ready(_))), "{end:?}");
}

#[test]
fn commands_have_the_form_of_the_specification() {
    let storage = Storage {
        interface_number: 7,
        ..STICK
    };
    let mut disk = Disk::new(storage);
    let mut model = Model::new();
    let mut seen = Vec::new();
    let mut resets = Vec::new();
    for _ in 0..3 {
        run(&mut disk, &mut model, |step, answer| {
            match step {
                Step::Send(command) => seen.push(*command.bytes()),
                Step::Control(setup) => {
                    resets.push(setup);
                    return Answer::Done;
                }
                Step::ReceiveBlocks(_) => return Answer::Failed,
                _ => {}
            }
            answer
        });
        disk.read(0, 1);
    }
    for command in &seen {
        let length = if command[15] < 0x20 { 6 } else { 10 };
        assert_eq!((command[12], command[14]), (0x80, length));
    }
    let tags: Vec<_> = seen.iter().map(|command| command[4..8].to_vec()).collect();
    assert!(tags.windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!(resets[0], [0x21, 0xff, 0, 0, 7, 0, 0, 0]);
}

#[test]
fn only_the_packets_of_high_speed_are_taken() {
    for packet in 0..=u16::MAX {
        let (mut input, mut output) = (INPUT, OUTPUT);
        input[4..6].copy_from_slice(&packet.to_le_bytes());
        output[4..6].copy_from_slice(&packet.to_le_bytes());
        let bytes = configuration(1, &[&INTERFACE, &input, &output]);
        assert_eq!(select(&bytes).is_some(), packet == 512, "{packet}");
    }
}

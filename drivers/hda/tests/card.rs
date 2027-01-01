//! The whole card against a controller and a codec of our own making that play what they fetch.
//! No evidence about real hardware.
use baryon_os_hda::{
    card::{Card, Status},
    codec::Kind,
    cut,
    stream::{PERIOD_BYTES, QUEUE},
    Access, Error, Layout,
};
use std::{cell::RefCell, rc::Rc};

const CORB: u64 = 0x1_0000;
const RIRB: u64 = 0x1_1000;
const LIST: u64 = 0x1_2000;
// Out of order, so that only the list tells where the sound is.
const SOUND: [u64; 4] = [0x1_6000, 0x1_4000, 0x1_7000, 0x1_5000];
const MEMORY: u64 = 0x1_0000;
/// One input stream comes before ours.
const STREAM: usize = 0xa0;
const FRAMES: usize = PERIOD_BYTES / 4;
const FRAMES_PER_MS: u64 = 48;

const DAC: usize = 2;
const PHONES: usize = 3;
const SPEAKER: usize = 4;
const MIC: usize = 5;
const LINE: usize = 6;

struct World {
    regs: [u8; 0x1000],
    memory: [u8; 0x8000],
    pci: u16,
    now: u64,
    /// Codecs on the link, and those that never answer.
    present: u16,
    silent: u16,
    // The codec: stream, format, mute of the converter, pin control and EAPD.
    stream: u8,
    format: u16,
    muted: bool,
    pins: [u8; 7],
    eapd: [u8; 7],
    plug: bool,
    /// Plug detection of the headphones, and a speaker at all.
    detects: bool,
    speaker: bool,
    /// A line output whose plug goes in and out with the one of the headphones.
    line: bool,
    /// This pin keeps no setting.
    stuck_pin: usize,
    /// Frame in the ring, and what came out of each pin.
    at: u64,
    /// Frames that the controller already has. What is written there later is not heard.
    fetched: std::collections::VecDeque<u32>,
    heard: Vec<(u32, [bool; 2])>,
    commands: usize,
    // Faults
    standstill: bool,
    fifo: u16,
    /// Time that passes after a look at the position.
    lag: u64,
    /// The next answer, and the reset bit of the stream: both come only when time passes.
    answers: Vec<(u32, u32)>,
    reset: Option<u8>,
    ignore_bme: bool,
    ignore_stop: bool,
    drop_register: Option<usize>,
}
impl World {
    fn get<const N: usize>(&self, at: usize) -> [u8; N] {
        self.regs[at..at + N].try_into().unwrap()
    }
    fn get16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.get(at))
    }
    fn get32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.get(at))
    }
    fn word(&self, address: u64) -> u32 {
        let at = (address - MEMORY) as usize;
        u32::from_le_bytes(self.memory[at..at + 4].try_into().unwrap())
    }
    fn set_word(&mut self, address: u64, value: u32) {
        let at = (address - MEMORY) as usize;
        self.memory[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn parameter(&self, node: usize, parameter: u32) -> u32 {
        match (node, parameter) {
            (0, 0) => 0x1234_5678,
            (0, 4) => 1 << 16 | 1,
            (1, 4) => 2 << 16 | 5,
            (1, 5) => 1,
            (_, 0xa) => 1 << 6 | 1 << 17,
            (_, 0xb) => 1,
            // Converter with its own output amplifier that can mute.
            (DAC, 9) => 1 | 1 << 2 | 1 << 3,
            (DAC, 0x12) => 1 << 31 | 31 << 8 | 7,
            (PHONES | SPEAKER | MIC | LINE, 9) => 4 << 20 | 1 << 8 | 1,
            (PHONES, 0xc) => 1 << 4 | 1 << 3 | u32::from(self.detects) << 2 | 1 << 16,
            (SPEAKER, 0xc) => 1 << 4 | 1 << 16,
            (LINE, 0xc) => 1 << 4 | 1 << 2,
            (MIC, 0xc) => 1 << 5,
            (PHONES | SPEAKER | LINE, 0xe) => 1,
            _ => 0,
        }
    }
    fn verb(&mut self, node: usize, command: u32) -> u32 {
        let (verb, payload) = (command >> 8 & 0xfff, command & 0xff);
        let long = command as u16;
        match (verb >> 8, verb) {
            (2, _) => self.format = long,
            (0xa, _) => return self.format.into(),
            (3, _) => self.muted = long & 0x80 != 0,
            (_, 0xf00) => return self.parameter(node, payload),
            (_, 0xf02) => return DAC as u32,
            (_, 0x706) => self.stream = payload as u8,
            (_, 0xf06) => return self.stream.into(),
            (_, 0x707) if node != self.stuck_pin => self.pins[node] = payload as u8,
            (_, 0xf07) => return self.pins[node].into(),
            (_, 0x70c) => self.eapd[node] = payload as u8,
            (_, 0xf0c) => return self.eapd[node].into(),
            (_, 0xf09) => return u32::from(self.plug) << 31,
            (_, 0xf1c) => {
                return match node {
                    PHONES => 2 << 20 | 1 << 4,
                    SPEAKER if self.speaker => 2 << 30 | 1 << 20 | 2 << 4,
                    LINE if self.line => 4 << 4,
                    SPEAKER | LINE => 1 << 30,
                    _ => 10 << 20 | 3 << 4,
                }
            }
            _ => {}
        }
        0
    }
    fn command(&mut self, slot: u16) {
        assert!(self.pci & 4 != 0 && self.regs[0x4c] & 2 != 0);
        let command = self.word(CORB + u64::from(slot) * 4);
        self.commands += 1;
        let at = self.get16(0x48);
        self.regs[0x4a..0x4c].copy_from_slice(&at.to_le_bytes());
        let codec = command >> 28;
        if self.silent >> codec & 1 != 0 {
            return;
        }
        let answer = self.verb((command >> 20 & 0x7f) as usize, command & 0xf_ffff);
        self.answers.push((answer, codec));
    }
    fn advance(&mut self, us: u64) {
        let (old, now) = (self.now, self.now + us);
        self.now = now;
        for (answer, codec) in std::mem::take(&mut self.answers) {
            let next = (self.get16(0x58) + 1) % 256;
            self.set_word(RIRB + u64::from(next) * 8, answer);
            self.set_word(RIRB + u64::from(next) * 8 + 4, codec);
            self.regs[0x58..0x5a].copy_from_slice(&next.to_le_bytes());
        }
        if let Some(reset) = self.reset.take() {
            self.regs[STREAM] = reset;
            if reset != 0 {
                self.regs[STREAM + 1..STREAM + 0x20].fill(0);
                self.at = 0;
                self.fetched.clear();
                let fifo = self.fifo.to_le_bytes();
                self.regs[STREAM + 0x10..STREAM + 0x12].copy_from_slice(&fifo);
            }
        }
        if self.regs[STREAM] & 2 == 0 || self.pci & 4 == 0 || self.standstill {
            return;
        }
        let length = u64::from(self.get32(STREAM + 8)) / 4;
        let last = u64::from(self.get16(STREAM + 0xc));
        let ahead = (usize::from(self.fifo) + 1) / 4;
        for _ in old * FRAMES_PER_MS / 1000..now * FRAMES_PER_MS / 1000 {
            while self.fetched.len() <= ahead {
                let at = (self.at + self.fetched.len() as u64) % length;
                let entry = LIST + at / FRAMES as u64 * 16;
                assert!(at / FRAMES as u64 <= last);
                assert_eq!(self.word(entry + 8), PERIOD_BYTES as u32);
                let place = u64::from(self.word(entry)) | u64::from(self.word(entry + 4)) << 32;
                let frame = self.word(place + at % FRAMES as u64 * 4);
                self.fetched.push_back(frame);
            }
            let frame = self.fetched.pop_front().unwrap();
            let on = !self.muted
                && self.stream == self.regs[STREAM + 2]
                && self.format == self.get16(STREAM + 0x12);
            let pin = |pin: usize| on && self.pins[pin] & 0x40 != 0 && self.eapd[pin] & 2 != 0;
            self.heard.push((frame, [pin(PHONES), pin(SPEAKER)]));
            self.at = (self.at + 1) % length;
        }
        // At the end of the ring the position is its length (3.3.37).
        let at = if self.at == 0 { length } else { self.at } as u32 * 4;
        self.regs[STREAM + 4..STREAM + 8].copy_from_slice(&at.to_le_bytes());
    }
    fn write(&mut self, at: usize, bytes: &[u8]) {
        let resets = self.reset.is_some() || self.regs[STREAM] & 1 != 0;
        if at == STREAM && (bytes[0] | self.regs[STREAM]) & 1 != 0 {
            self.reset = Some(bytes[0] & 1);
            return;
        }
        assert!(
            !resets || !(STREAM..STREAM + 0x20).contains(&at),
            "the stream is in reset"
        );
        for (at, &value) in (at..).zip(bytes) {
            if self.drop_register == Some(at) {
                continue;
            }
            self.regs[at] = match at {
                0x0e | 0x0f | 0x4d | 0x5d | 0xa3 => self.regs[at] & !value,
                0x4e | 0x5e => 0x42,
                0x4b | 0x59 if value == 0x80 => {
                    self.regs[at - 1] = 0;
                    if at == 0x4b {
                        0x80
                    } else {
                        0
                    }
                }
                STREAM if value & 2 == 0 && self.ignore_stop => self.regs[at] | 2,
                _ => value,
            };
        }
        match at {
            0x48 if self.get16(0x48) != self.get16(0x4a) => self.command(self.get16(0x48)),
            8 if bytes[0] & 1 == 0 => {
                self.regs[0x20..].fill(0);
                (self.regs[0x4e], self.regs[0x5e]) = (0x42, 0x42);
            }
            8 => {
                let present = self.present.to_le_bytes();
                self.regs[0x0e..0x10].copy_from_slice(&present);
            }
            _ => {}
        }
    }
}
#[derive(Clone)]
struct Machine(Rc<RefCell<World>>);
impl Machine {
    fn new() -> Self {
        let mut regs = [0; 0x1000];
        regs[..4].copy_from_slice(&[1, 0x11, 0, 1]);
        (regs[0x4e], regs[0x5e]) = (0x42, 0x42);
        Self(Rc::new(RefCell::new(World {
            regs,
            memory: [0xa5; 0x8000],
            pci: 2,
            now: 0,
            present: 1,
            silent: 0,
            stream: 0,
            format: 0,
            muted: true,
            pins: [0; 7],
            eapd: [0; 7],
            plug: false,
            detects: true,
            speaker: true,
            line: false,
            stuck_pin: 0,
            at: 0,
            fetched: Default::default(),
            heard: Vec::new(),
            commands: 0,
            standstill: false,
            fifo: 191,
            lag: 0,
            answers: Vec::new(),
            reset: None,
            ignore_bme: false,
            ignore_stop: false,
            drop_register: None,
        })))
    }
    fn change<T>(&self, f: impl FnOnce(&mut World) -> T) -> T {
        f(&mut self.0.borrow_mut())
    }
    fn card(&self) -> Card<Self> {
        let layout = Layout::new(0x1000, CORB, RIRB, LIST, SOUND).unwrap();
        Card::new(self.clone(), layout, 7)
    }
    /// Frames that came out of a pin: (frame, headphones, speaker).
    fn heard(&self) -> Vec<(u32, [bool; 2])> {
        self.change(|w| std::mem::take(&mut w.heard))
    }
    fn sound_is_wiped(&self) -> bool {
        self.change(|w| {
            w.memory[0x4000..]
                .chunks(4096)
                .all(|page| page[..3840] == [0; 3840])
        })
    }
}
impl Access for Machine {
    fn owned(&self, generation: u64) -> bool {
        generation == 7
    }
    fn pci_command(&self) -> u16 {
        self.0.borrow().pci
    }
    fn pci_write_command(&mut self, value: u16) {
        self.change(|w| {
            if !w.ignore_bme {
                w.pci = value;
            }
        });
    }
    fn read8(&self, at: u64) -> u8 {
        self.0.borrow().regs[at as usize]
    }
    fn read16(&self, at: u64) -> u16 {
        self.0.borrow().get16(at as usize)
    }
    fn read32(&self, at: u64) -> u32 {
        self.change(|w| {
            let value = w.get32(at as usize);
            if at as usize == STREAM + 4 {
                w.advance(w.lag);
            }
            value
        })
    }
    fn write8(&mut self, at: u64, value: u8) {
        self.change(|w| w.write(at as usize, &[value]));
    }
    fn write16(&mut self, at: u64, value: u16) {
        self.change(|w| w.write(at as usize, &value.to_le_bytes()));
    }
    fn write32(&mut self, at: u64, value: u32) {
        self.change(|w| w.write(at as usize, &value.to_le_bytes()));
    }
    fn dma_read32(&self, address: u64) -> u32 {
        self.0.borrow().word(address)
    }
    fn dma_write32(&mut self, address: u64, value: u32) {
        self.change(|w| w.set_word(address, value));
    }
    fn barrier(&self) {}
    fn now_us(&self) -> u64 {
        self.0.borrow().now
    }
}

/// Ticks of 1 ms until this state. Every step asks or writes little.
fn until(m: &Machine, card: &mut Card<Machine>, status: Status) {
    for _ in 0..20_000 {
        if card.tick().unwrap() == status {
            return;
        }
        m.change(|w| w.advance(1_000));
    }
    panic!("{:?} instead of {status:?}", card.status());
}
fn fails(m: &Machine, card: &mut Card<Machine>) -> Option<Error> {
    (0..1_000).find_map(|_| {
        m.change(|w| w.advance(1_000));
        card.tick().err()
    })
}
fn opened(m: &Machine, kind: Kind) -> Card<Machine> {
    let mut card = m.card();
    until(m, &mut card, Status::Closed);
    card.open().unwrap();
    until(m, &mut card, Status::Open(kind));
    card
}
/// Never 0, and every frame of a run is different.
fn period(number: u32) -> impl FnMut(usize) -> u32 {
    move |at| (number * FRAMES as u32 + at as u32 + 1) * 0x8001
}
fn frames(numbers: std::ops::Range<u32>) -> Vec<u32> {
    numbers
        .flat_map(|number| (0..FRAMES).map(move |at| period(number)(at)))
        .collect()
}
fn sound(heard: &[(u32, [bool; 2])]) -> Vec<u32> {
    let heard = heard.iter().map(|(frame, _)| *frame);
    heard.filter(|&frame| frame != 0).collect()
}

#[test]
fn a_long_sound_comes_out_of_the_speaker_complete_and_without_a_gap() {
    let m = Machine::new();
    let mut card = opened(&m, Kind::Speaker);
    assert_eq!(m.heard(), [], "the stream runs before there is sound");
    let mut next = 0;
    while next < 200 {
        // More than one in a tick, as after a busy moment.
        while next < 200 && card.submit(period(next)).unwrap() {
            next += 1;
        }
        assert!(card.queued() <= QUEUE);
        m.change(|w| w.advance(7_000));
        card.tick().unwrap();
    }
    for _ in 0..20 {
        m.change(|w| w.advance(7_000));
        card.tick().unwrap();
    }
    let heard = m.heard();
    assert_eq!(sound(&heard), frames(0..200));
    let end = 200 * FRAMES;
    assert!(heard[..end].iter().all(|(frame, _)| *frame != 0), "a gap");
    assert!(heard[end..].iter().all(|(frame, _)| *frame == 0), "an echo");
    assert!(heard.iter().all(|(_, pins)| *pins == [false, true]));
    let counts = card.counts();
    assert_eq!((counts.played, counts.late, counts.starved), (200, 0, 0));
    assert!(counts.silent > 5);
}

#[test]
fn a_late_caller_gives_silence_and_then_whole_periods_again() {
    for (wait, fifo) in (1..100).flat_map(|wait| [(wait, 191), (wait, 1_727)]) {
        let m = Machine::new();
        m.change(|w| (w.fifo, w.lag) = (fifo, 900));
        let mut card = opened(&m, Kind::Speaker);
        assert!(card.submit(period(0)).unwrap());
        m.change(|w| w.advance(wait * 500));
        assert!(card.submit(period(1)).unwrap());
        assert!(card.submit(period(2)).unwrap());
        for _ in 0..8 {
            m.change(|w| w.advance(9_000));
            card.tick().unwrap();
        }
        assert_eq!(sound(&m.heard()), frames(0..3), "{wait} half ms, {fifo}");
        assert_eq!(card.counts().late, 0);
    }
}

#[test]
fn after_a_look_that_comes_too_late_old_sound_is_gone() {
    for wait in [61, 79, 80, 159, 160, 161, 1_000] {
        let m = Machine::new();
        let mut card = opened(&m, Kind::Speaker);
        for number in 0..4 {
            assert!(card.submit(period(number)).unwrap());
        }
        assert!(!card.submit(period(4)).unwrap(), "a fifth period waits");
        m.change(|w| w.advance(wait * 1_000));
        card.tick().unwrap();
        // What the controller already fetched still comes out.
        m.change(|w| w.advance(1_000));
        m.heard();
        assert_eq!((card.counts().late, card.queued()), (1, 0));
        assert!(card.submit(period(9)).unwrap());
        for _ in 0..16 {
            m.change(|w| w.advance(10_000));
            card.tick().unwrap();
        }
        assert_eq!(sound(&m.heard()), frames(9..10), "{wait} ms");
    }
}

#[test]
fn close_and_stop_end_the_sound_and_leave_none_in_memory() {
    for stop in [false, true] {
        let m = Machine::new();
        let mut card = opened(&m, Kind::Speaker);
        for number in 0..4 {
            card.submit(period(number)).unwrap();
        }
        m.change(|w| w.advance(3_000));
        m.heard();
        if stop {
            card.stop().unwrap();
            m.change(|w| w.advance(3_000));
            until(&m, &mut card, Status::Stopped);
            assert_eq!(m.change(|w| w.pci & 4), 0);
            assert_eq!(card.open(), Err(Error::State));
            card.stop().unwrap();
            assert_eq!(card.tick(), Ok(Status::Stopped));
        } else {
            card.close().unwrap();
            m.change(|w| w.advance(3_000));
            until(&m, &mut card, Status::Closed);
            assert_eq!(m.change(|w| (w.stream, w.pci & 4)), (0, 4));
        }
        assert_eq!((m.heard(), card.queued()), (vec![], 0));
        assert!(m.sound_is_wiped());
        assert_eq!(card.submit(period(0)), Err(Error::State));
        if !stop {
            card.open().unwrap();
            until(&m, &mut card, Status::Open(Kind::Speaker));
            card.submit(period(7)).unwrap();
            m.change(|w| w.advance(10_000));
            card.tick().unwrap();
            assert_eq!(sound(&m.heard()), frames(7..8));
        }
    }
}

#[test]
fn close_at_any_moment_never_takes_an_old_answer_for_a_new_one() {
    for steps in 0..60 {
        let m = Machine::new();
        let mut card = m.card();
        until(&m, &mut card, Status::Closed);
        card.open().unwrap();
        for _ in 0..steps {
            m.change(|w| w.advance(1));
            card.tick().unwrap();
        }
        // The headphones go in only after the close, with a question about them under way.
        card.close().unwrap();
        until(&m, &mut card, Status::Closed);
        m.change(|w| w.plug = true);
        card.open().unwrap();
        until(&m, &mut card, Status::Open(Kind::Headphones));
        card.submit(period(0)).unwrap();
        m.change(|w| w.advance(10_000));
        let heard = m.heard();
        assert_eq!(sound(&heard), frames(0..1), "{steps}");
        assert!(heard.iter().all(|(_, pins)| *pins == [true, false]));
    }
}

#[test]
fn a_close_during_the_repeated_question_about_the_plug_leaves_its_answer_out() {
    // The plug is asked again every 500 ms of an open output.
    for ticks in 495..505 {
        let m = Machine::new();
        let mut card = opened(&m, Kind::Speaker);
        for _ in 0..ticks {
            m.change(|w| w.advance(1_000));
            card.tick().unwrap();
        }
        card.close().unwrap();
        until(&m, &mut card, Status::Closed);
        // Taken for the answer to the first command, it would leave the pin on.
        assert_eq!(m.change(|w| w.pins[SPEAKER]) & 0x40, 0, "{ticks}");
    }
}

#[test]
fn a_period_that_is_written_too_slowly_counts_as_late() {
    let m = Machine::new();
    let mut card = opened(&m, Kind::Speaker);
    // The first one starts the stream, so it cannot be late. The next one goes to the period after the one that
    // plays, which begins 10 ms after the start; the controller fetches 1 ms ahead.
    for (slow, late) in [(5_000, 0), (7_000, 0), (5_000, 0), (30_000, 1)] {
        card.submit(|at| {
            m.change(|w| w.advance(if at == 0 { slow } else { 0 }));
            at as u32 + 1
        })
        .unwrap();
        assert_eq!(card.counts().late, late);
    }
}

#[test]
fn a_plug_that_goes_in_or_out_ends_the_sound_and_never_moves_it() {
    for plugged in [true, false] {
        let m = Machine::new();
        m.change(|w| w.plug = plugged);
        let (before, after) = if plugged {
            (Kind::Headphones, Kind::Speaker)
        } else {
            (Kind::Speaker, Kind::Headphones)
        };
        let mut card = opened(&m, before);
        let mut number = 0;
        for tick in 0..2_000 {
            if card.status() == Status::Open(before) {
                number += u32::from(card.submit(period(number)).unwrap());
            }
            if tick == 1_000 {
                m.change(|w| w.plug = !plugged);
            }
            m.change(|w| w.advance(1_000));
            card.tick().unwrap();
        }
        assert_eq!(card.status(), Status::Replugged);
        let heard = m.heard();
        assert!(heard.len() > 48 * 900 && heard.len() < 48 * 1_600);
        assert!(heard.iter().all(|(_, pins)| *pins == [plugged, !plugged]));
        card.open().unwrap();
        until(&m, &mut card, Status::Open(after));
    }
}

#[test]
fn headphones_are_only_named_when_their_plug_is_seen() {
    for (detects, speaker, plug, kind) in [
        (true, true, true, Kind::Headphones),
        (true, true, false, Kind::Speaker),
        (true, false, false, Kind::Line),
        (false, true, true, Kind::Speaker),
        (false, false, false, Kind::Line),
    ] {
        let m = Machine::new();
        m.change(|w| (w.detects, w.speaker, w.plug) = (detects, speaker, plug));
        opened(&m, kind);
    }
}

#[test]
fn an_output_that_keeps_no_setting_is_left_but_never_for_a_speaker_behind_a_plug() {
    let m = Machine::new();
    m.change(|w| w.stuck_pin = SPEAKER);
    let mut card = opened(&m, Kind::Line);
    card.close().unwrap();
    until(&m, &mut card, Status::Closed);
    m.change(|w| (w.stuck_pin, w.plug) = (PHONES, true));
    card.open().unwrap();
    until(&m, &mut card, Status::NoOutput);
    assert_eq!(m.heard(), []);
    // Loudspeakers on the line output are no better.
    let other = Machine::new();
    other.change(|w| (w.stuck_pin, w.plug, w.line) = (PHONES, true, true));
    let mut second = other.card();
    until(&other, &mut second, Status::Closed);
    second.open().unwrap();
    until(&other, &mut second, Status::NoOutput);
    m.change(|w| w.plug = false);
    card.open().unwrap();
    until(&m, &mut card, Status::Open(Kind::Speaker));
    card.stop().unwrap();
    until(&m, &mut card, Status::Stopped);
}

#[test]
fn a_silent_codec_is_skipped_and_without_codecs_there_is_no_output() {
    let m = Machine::new();
    m.change(|w| (w.present, w.silent) = (0b101, 0b1));
    opened(&m, Kind::Speaker);
    for (present, silent) in [(1, 1), (0b110, 0b110)] {
        let m = Machine::new();
        m.change(|w| (w.present, w.silent) = (present, silent));
        let mut card = m.card();
        until(&m, &mut card, Status::NoOutput);
        assert_eq!(card.open(), Err(Error::State));
    }
}

#[test]
fn no_microphone_opens_during_any_of_this() {
    let m = Machine::new();
    m.change(|w| w.pins[MIC] = 0x20);
    let mut card = opened(&m, Kind::Speaker);
    card.close().unwrap();
    until(&m, &mut card, Status::Closed);
    assert_eq!(m.change(|w| w.pins[MIC]), 0);
}

#[test]
fn a_stream_that_fails_is_a_fault_and_stop_still_works() {
    type Break = fn(&mut World);
    let faults: [(Break, Error); 5] = [
        (|w| w.standstill = true, Error::Stream),
        (|w| w.regs[STREAM] = 0, Error::Stream),
        (|w| w.regs[STREAM + 3] = 0x10, Error::Stream),
        (|w| w.regs[STREAM + 7] = 0xff, Error::Stream),
        (|w| w.now = 0, Error::Clock),
    ];
    for (fault, error) in faults {
        let m = Machine::new();
        let mut card = opened(&m, Kind::Speaker);
        card.submit(period(0)).unwrap();
        m.change(|w| w.advance(1_000));
        card.tick().unwrap();
        m.change(fault);
        let found = (0..30).find_map(|_| {
            let result = card.tick();
            // No sound, so that a broken position stays.
            m.change(|w| {
                if w.standstill {
                    w.now += 10_000;
                }
            });
            result.err()
        });
        assert_eq!(found, Some(error));
        assert!(card.submit(period(1)).is_err());
        // Also before the caller comes with `stop`, and without a clock it cannot be confirmed.
        assert_eq!(m.change(|w| w.regs[STREAM] & 2), 0);
        if error == Error::Clock {
            assert_eq!(card.stop(), Err(error));
            assert_eq!(m.change(|w| w.pci & 4), 0);
            continue;
        }
        card.stop().unwrap();
        for _ in 0..3 {
            let _ = card.tick();
        }
        assert_eq!(m.change(|w| (w.regs[STREAM] & 2, w.pci & 4)), (0, 0));
        assert!(m.sound_is_wiped());
    }
}

#[test]
fn a_controller_without_data_in_time_is_counted() {
    let m = Machine::new();
    let mut card = opened(&m, Kind::Speaker);
    card.submit(period(0)).unwrap();
    m.change(|w| {
        w.advance(1_000);
        w.regs[STREAM + 3] = 8;
    });
    card.tick().unwrap();
    m.change(|w| w.advance(1_000));
    card.tick().unwrap();
    assert_eq!(card.counts().starved, 1);
}

#[test]
fn settings_that_do_not_hold_or_a_greedy_stream_give_no_sound() {
    for register in [2, 9, 0xc, 0x12, 0x19, 0x1a] {
        let m = Machine::new();
        let mut card = m.card();
        until(&m, &mut card, Status::Closed);
        m.change(|w| w.drop_register = Some(STREAM + register));
        card.open().unwrap();
        let error = fails(&m, &mut card);
        assert_eq!(error, Some(Error::Readback), "{register:#x}");
        assert_eq!(m.change(|w| w.regs[STREAM] & 2), 0);
    }
    let m = Machine::new();
    m.change(|w| w.fifo = 1_729);
    let mut card = m.card();
    until(&m, &mut card, Status::Closed);
    card.open().unwrap();
    let error = fails(&m, &mut card);
    assert_eq!(error, Some(Error::Unsupported));
}

#[test]
fn a_stream_that_does_not_stop_is_never_called_closed() {
    for stop in [false, true] {
        let m = Machine::new();
        let mut card = opened(&m, Kind::Speaker);
        card.submit(period(0)).unwrap();
        m.change(|w| w.ignore_stop = true);
        if stop {
            card.stop().unwrap();
        } else {
            card.close().unwrap();
        }
        let error = (0..300).find_map(|_| {
            m.change(|w| w.advance(1_000));
            card.tick().err()
        });
        assert_eq!(error, Some(Error::Timeout));
        assert_ne!(card.status(), Status::Closed);
        assert_ne!(card.status(), Status::Stopped);
        if stop {
            assert_eq!(m.change(|w| w.pci & 4), 0);
        }
    }
}

#[test]
fn a_cut_silences_at_once() {
    let m = Machine::new();
    let mut card = opened(&m, Kind::Speaker);
    card.submit(period(0)).unwrap();
    m.change(|w| w.now += 1); // A later look would be needed for anything else.
    cut(&mut m.clone());
    m.heard();
    m.change(|w| w.advance(50_000));
    assert_eq!(m.heard(), []);
    assert_eq!(m.change(|w| (w.regs[STREAM] & 2, w.pci & 4)), (0, 0));
}

#[test]
fn a_start_that_fails_is_never_called_stopped() {
    let m = Machine::new();
    m.change(|w| (w.pci, w.ignore_bme) = (6, true));
    let mut card = m.card();
    assert_eq!(card.tick(), Err(Error::Readback));
    assert_eq!(card.stop(), Err(Error::Readback));
    assert!(card.tick().is_err());
    assert_ne!(card.status(), Status::Stopped);
}

#[test]
fn a_cut_without_an_output_stream_stays_inside_the_registers() {
    let m = Machine::new();
    m.change(|w| w.regs[..2].copy_from_slice(&[1, 0x01]));
    m.change(|w| (w.regs[STREAM], w.pci) = (2, 6));
    cut(&mut m.clone());
    assert_eq!(m.change(|w| (w.regs[STREAM], w.pci & 4)), (2, 0));
}

#[test]
fn a_cut_with_only_an_output_stream_stops_the_first_descriptor() {
    let m = Machine::new();
    // Intel HDA 1.0a section 3.3.2: OSS is 15:12; ISS is 11:8.
    m.change(|w| {
        w.regs[..2].copy_from_slice(&0x1001u16.to_le_bytes());
        w.regs[0x80] = 2;
        w.regs[STREAM] = 2;
        w.pci = 6;
    });
    cut(&mut m.clone());
    assert_eq!(
        m.change(|w| (w.regs[0x80], w.regs[STREAM], w.pci & 4)),
        (0, 2, 0)
    );
}

#[test]
fn a_codec_costs_one_tick_for_each_question() {
    let m = Machine::new();
    let mut card = m.card();
    until(&m, &mut card, Status::Closed);
    m.change(|w| assert!(w.now / 1_000 < w.commands as u64 + 20, "{}", w.now));
}

#[test]
fn a_caller_that_keeps_asking_to_close_gets_there() {
    let m = Machine::new();
    let mut card = m.card();
    // During the start it is refused, and nothing is lost.
    while card.status() != Status::Closed {
        assert!(m.change(|w| w.now) < 1_000_000);
        assert_eq!(card.close(), Err(Error::State));
        m.change(|w| w.advance(1_000));
        card.tick().unwrap();
    }
    card.open().unwrap();
    until(&m, &mut card, Status::Open(Kind::Speaker));
    for _ in 0..50 {
        card.close().unwrap();
        m.change(|w| w.advance(1_000));
        card.tick().unwrap();
    }
    assert_eq!(card.status(), Status::Closed);
}

//! Map of one codec, and the way from a converter to an output (Intel HDA 1.0a, chapter 7).
//!
//! [`Map`] asks one question at a time and gets the answer; it has no access to anything. All
//! answers are untrusted: they can only lead to another way through the codec, or to none.
use crate::{Parameter, Verb, FORMAT};

/// Node numbers that a direct command can reach (7.1.2).
const NODES: usize = 128;
/// Inputs of one part that are kept. An amplifier command cannot name more (7.3.3.7).
const INPUTS: usize = 16;
/// Parts in one way, with the converter and the pin.
const HOPS: usize = 6;

// Kinds of parts (table 138)
const CONVERTER: u32 = 0;
const MIXER: u32 = 2;
const SELECTOR: u32 = 3;
const PIN: u32 = 4;

// Widget capabilities (7.3.4.6)
const STEREO: u32 = 1;
const INPUT_AMPLIFIER: u32 = 1 << 1;
const OUTPUT_AMPLIFIER: u32 = 1 << 2;
const OWN_AMPLIFIER: u32 = 1 << 3;
const OWN_FORMAT: u32 = 1 << 4;
const HAS_LIST: u32 = 1 << 8;
const DIGITAL: u32 = 1 << 9;
const HAS_POWER: u32 = 1 << 10;

// Pin capabilities (7.3.4.9)
const PRESENCE: u32 = 1 << 2;
const HEADPHONE_DRIVE: u32 = 1 << 3;
const OUTPUT: u32 = 1 << 4;
const EXTERNAL_AMPLIFIER: u32 = 1 << 16;

/// 48 kHz and 16 bit (7.3.4.7).
const RATE: u32 = 1 << 6 | 1 << 17;
const PCM: u32 = 1;
/// An amplifier that can mute (7.3.4.10).
const MUTE: u32 = 1 << 31;

#[derive(Clone, Copy)]
struct Widget {
    capabilities: u32,
    rates: u32,
    formats: u32,
    output_amplifier: u32,
    input_amplifier: u32,
    pin: u32,
    label: u32,
    external: u8,
    /// Entries in the list as the codec gives it; a range takes two.
    raw: u8,
    /// Inputs after ranges are written out, also those beyond `inputs`.
    count: u8,
    inputs: [u8; INPUTS],
}
impl Widget {
    const NONE: Self = Self {
        capabilities: u32::MAX,
        rates: 0,
        formats: 0,
        output_amplifier: 0,
        input_amplifier: 0,
        pin: 0,
        label: 0,
        external: 0,
        raw: 0,
        count: 0,
        inputs: [0; INPUTS],
    };
    fn has(&self, capability: u32) -> bool {
        self.capabilities & capability != 0
    }
    fn kind(&self) -> u32 {
        self.capabilities >> 20 & 15
    }
    /// Whether sound can pass one input while nothing of the others is heard. A selector passes only
    /// one; a mixer must be able to mute the others, or a microphone could be heard.
    fn passes(&self) -> bool {
        match self.kind() {
            SELECTOR => true,
            MIXER if self.count == 1 => true,
            MIXER => {
                usize::from(self.count) <= INPUTS
                    && self.has(INPUT_AMPLIFIER)
                    && self.input_amplifier & MUTE != 0
            }
            _ => false,
        }
    }
    fn inputs(&self) -> &[u8] {
        &self.inputs[..usize::from(self.count).min(INPUTS)]
    }
    /// An analogue pin that can play and has something attached (tables 109 and 111).
    fn output(&self) -> Option<Kind> {
        if self.kind() != PIN
            || self.has(DIGITAL)
            || self.pin & OUTPUT == 0
            || self.label >> 30 == 1
        {
            return None;
        }
        match self.label >> 20 & 15 {
            0 => Some(Kind::Line),
            1 => Some(Kind::Speaker),
            2 => Some(Kind::Headphones),
            _ => None,
        }
    }
    /// A plug that the codec can see. With a built-in device on the same pin (3) the label is
    /// about that device, which is always there.
    fn detects(&self) -> bool {
        self.label >> 30 == 0 && self.pin & PRESENCE != 0 && self.label & 1 << 8 == 0
    }
    /// One more answer of the connection list (7.1.2, 7.3.3.3).
    fn connect(&mut self, at: u8, answer: u32) {
        for (offset, entry) in (at..self.raw).zip(answer.to_le_bytes()) {
            let node = entry & 0x7f;
            let first = if entry & 0x80 == 0 {
                node
            } else {
                // A range goes on from the entry before it.
                match self.inputs().last() {
                    Some(&last) if offset > 0 && last < node => last + 1,
                    _ => {
                        self.raw = 0;
                        self.count = 0;
                        return;
                    }
                }
            };
            for input in first..=node {
                if let Some(place) = self.inputs.get_mut(usize::from(self.count)) {
                    *place = input;
                }
                self.count += 1;
            }
            // Later entries could not be chosen or muted, and a range needs the one before it.
            if usize::from(self.count) > INPUTS {
                self.raw = 0;
                return;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Groups,
    GroupType(u8),
    Widgets,
    Reset(bool),
    PowerOn,
    Power,
    GroupRates,
    GroupFormats,
    GroupOutput,
    GroupInput,
    Widget(Part),
    Done,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Part {
    Capabilities,
    Rates,
    Formats,
    OutputAmplifier,
    InputAmplifier,
    Pin,
    Label,
    External,
    Length,
    List(u8),
}

/// What an output is, by the label that the maker of the computer gave it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Headphones,
    Line,
    Speaker,
}

/// One part of a way, and the input through which the sound enters it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Hop {
    node: u8,
    input: u8,
}

/// A way from a converter to one output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Route {
    pub kind: Kind,
    /// Whether the codec can see that something is plugged in.
    pub detects: bool,
    hops: [Hop; HOPS],
    length: u8,
}
impl Route {
    fn hops(&self) -> &[Hop] {
        &self.hops[..usize::from(self.length)]
    }
    pub fn converter(&self) -> u8 {
        self.hops[0].node
    }
    pub fn pin(&self) -> u8 {
        self.hops[usize::from(self.length) - 1].node
    }
}

/// A command for one node, and the bits that its answer must have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Command {
    pub node: u8,
    pub verb: Verb,
    /// Mask and value. Commands that set something answer 0 whatever they did (7.3.1).
    pub expect: Option<(u32, u32)>,
}
impl Command {
    fn set(node: u8, verb: Verb) -> Self {
        Self {
            node,
            verb,
            expect: None,
        }
    }
    fn check(node: u8, verb: Verb, mask: u32, value: u32) -> Self {
        Self {
            node,
            verb,
            expect: Some((mask, value)),
        }
    }
}

/// The first audio part of one codec. About 7 KiB: too much for a small stack.
pub struct Map {
    step: Step,
    node: u8,
    /// First node after the function groups, then after the widgets.
    end: u8,
    group: u8,
    first: u8,
    /// Defaults for widgets without values of their own.
    defaults: Widget,
    widgets: [Widget; NODES],
}
impl Default for Map {
    fn default() -> Self {
        Self::new()
    }
}
impl Map {
    pub const fn new() -> Self {
        Self {
            step: Step::Groups,
            node: 0,
            end: 0,
            group: 0,
            first: 0,
            defaults: Widget::NONE,
            widgets: [Widget::NONE; NODES],
        }
    }

    /// Begins again for another codec, without a second map on the stack.
    pub fn reset(&mut self) {
        (self.step, self.node, self.end) = (Step::Groups, 0, 0);
        (self.group, self.first) = (0, 0);
        self.defaults = Widget::NONE;
        self.widgets.fill(Widget::NONE);
    }

    /// The next question, or `None` when the map is complete. The same question comes back until it
    /// is answered; the one about power also until the codec is on, so the caller needs a limit.
    pub fn question(&self) -> Option<(u8, Verb)> {
        let verb = match self.step {
            Step::Groups | Step::Widgets => Verb::Parameter(Parameter::SubNodeCount),
            Step::GroupType(_) => Verb::Parameter(Parameter::FunctionGroupType),
            Step::Reset(_) => Verb::FunctionReset,
            Step::PowerOn => Verb::PowerOn,
            Step::Power => Verb::Power,
            Step::GroupRates => Verb::Parameter(Parameter::Rates),
            Step::GroupFormats => Verb::Parameter(Parameter::Formats),
            Step::GroupOutput => Verb::Parameter(Parameter::OutputAmplifier),
            Step::GroupInput => Verb::Parameter(Parameter::InputAmplifier),
            Step::Widget(part) => match part {
                Part::Capabilities => Verb::Parameter(Parameter::WidgetCapabilities),
                Part::Rates => Verb::Parameter(Parameter::Rates),
                Part::Formats => Verb::Parameter(Parameter::Formats),
                Part::OutputAmplifier => Verb::Parameter(Parameter::OutputAmplifier),
                Part::InputAmplifier => Verb::Parameter(Parameter::InputAmplifier),
                Part::Pin => Verb::Parameter(Parameter::PinCapabilities),
                Part::Label => Verb::PinLabel,
                Part::External => Verb::ExternalAmplifier,
                Part::Length => Verb::Parameter(Parameter::ConnectionListLength),
                Part::List(at) => Verb::ConnectionList(at),
            },
            Step::Done => return None,
        };
        let node = match self.step {
            Step::Groups => 0,
            Step::GroupType(node) => node,
            Step::Widget(_) => self.node,
            _ => self.group,
        };
        Some((node, verb))
    }

    /// Takes the answer to the last `question`.
    pub fn answer(&mut self, answer: u32) {
        self.step = match self.step {
            Step::Groups => match span(answer) {
                Some((first, end)) => {
                    self.end = end;
                    Step::GroupType(first)
                }
                None => Step::Done,
            },
            Step::GroupType(node) if answer & 0xff == 1 => {
                self.group = node;
                Step::Widgets
            }
            Step::GroupType(node) if node + 1 < self.end => Step::GroupType(node + 1),
            Step::GroupType(_) => Step::Done,
            Step::Widgets => match span(answer) {
                Some((first, end)) => {
                    (self.first, self.node, self.end) = (first, first, end);
                    Step::Reset(false)
                }
                None => Step::Done,
            },
            // Two in a row reset every setting, whatever the firmware left (7.3.3.33).
            Step::Reset(false) => Step::Reset(true),
            Step::Reset(true) => Step::PowerOn,
            Step::PowerOn => Step::Power,
            Step::Power if answer >> 4 & 15 != 0 => Step::Power,
            Step::Power => Step::GroupRates,
            Step::GroupRates => {
                self.defaults.rates = answer;
                Step::GroupFormats
            }
            Step::GroupFormats => {
                self.defaults.formats = answer;
                Step::GroupOutput
            }
            Step::GroupOutput => {
                self.defaults.output_amplifier = answer;
                Step::GroupInput
            }
            Step::GroupInput => {
                self.defaults.input_amplifier = answer;
                Step::Widget(Part::Capabilities)
            }
            Step::Widget(part) => self.widget(part, answer),
            Step::Done => Step::Done,
        };
    }

    fn widget(&mut self, part: Part, answer: u32) -> Step {
        let widget = &mut self.widgets[usize::from(self.node)];
        match part {
            Part::Capabilities => {
                *widget = Widget {
                    capabilities: answer,
                    ..self.defaults
                }
            }
            Part::Rates => widget.rates = answer,
            Part::Formats => widget.formats = answer,
            Part::OutputAmplifier => widget.output_amplifier = answer,
            Part::InputAmplifier => widget.input_amplifier = answer,
            Part::Pin => widget.pin = answer,
            Part::Label => widget.label = answer,
            Part::External => widget.external = answer as u8,
            // shortcut: a long list (bit 7) is skipped; only codecs with more than 127 nodes need it.
            Part::Length => widget.raw = if answer & 0x80 == 0 { answer as u8 } else { 0 },
            Part::List(at) => widget.connect(at, answer),
        }
        let kind = widget.kind();
        let asked = matches!(kind, CONVERTER | MIXER | SELECTOR | PIN);
        let own = widget.has(OWN_AMPLIFIER);
        let mut next = part;
        loop {
            let wanted;
            (next, wanted) = match next {
                Part::Capabilities => (Part::Rates, kind == CONVERTER && widget.has(OWN_FORMAT)),
                Part::Rates => (Part::Formats, kind == CONVERTER && widget.has(OWN_FORMAT)),
                Part::Formats => (Part::OutputAmplifier, own && widget.has(OUTPUT_AMPLIFIER)),
                Part::OutputAmplifier => (Part::InputAmplifier, own && widget.has(INPUT_AMPLIFIER)),
                Part::InputAmplifier => (Part::Pin, kind == PIN),
                Part::Pin => (Part::Label, kind == PIN),
                Part::Label => (
                    Part::External,
                    kind == PIN && widget.pin & EXTERNAL_AMPLIFIER != 0,
                ),
                Part::External => (Part::Length, kind != CONVERTER && widget.has(HAS_LIST)),
                Part::Length => (Part::List(0), widget.raw > 0),
                Part::List(at) => (Part::List(at + 4), widget.raw > at + 4),
            };
            if asked && wanted {
                return Step::Widget(next);
            }
            if !asked || matches!(next, Part::List(_)) {
                break;
            }
        }
        self.node += 1;
        if self.node < self.end {
            Step::Widget(Part::Capabilities)
        } else {
            Step::Done
        }
    }

    fn get(&self, node: u8) -> Option<&Widget> {
        // Only widgets of this group; until they are all known, none.
        if self.step != Step::Done || node < self.first || node >= self.end {
            return None;
        }
        self.widgets.get(usize::from(node))
    }
    fn nodes(&self) -> impl Iterator<Item = (u8, &Widget)> {
        (self.first..self.end).filter_map(|node| Some((node, self.get(node)?)))
    }

    /// The best output of one kind that a converter for 48 kHz, 16 bit, stereo can reach. Of several,
    /// the one that the maker put first (association and sequence, 7.3.3.31).
    pub fn route(&self, kind: Kind) -> Option<Route> {
        self.nodes()
            .filter(|(_, widget)| widget.output() == Some(kind))
            .filter_map(|(node, widget)| {
                let association = (widget.label >> 4 & 15).wrapping_sub(1) & 15;
                Some((
                    association << 4 | widget.label & 15,
                    self.way(node, widget, kind)?,
                ))
            })
            .min_by_key(|&(order, _)| order)
            .map(|(_, route)| route)
    }

    /// Shortest way back from a pin. Every part is looked at once, so a loop ends by itself.
    fn way(&self, pin: u8, widget: &Widget, kind: Kind) -> Option<Route> {
        let mut seen = 1u128 << (pin & 127);
        let mut queue = [(0u8, 0u8); NODES];
        // The part that each part feeds, and through which input.
        let mut feeds = [Hop { node: 0, input: 0 }; NODES];
        queue[0] = (pin, 1);
        let (mut head, mut tail) = (0, 1);
        while head < tail {
            let (node, depth) = queue[head];
            head += 1;
            for (input, &source) in self.get(node)?.inputs().iter().enumerate() {
                let Some(part) = self.get(source) else {
                    continue;
                };
                if seen >> source & 1 != 0 || usize::from(depth) == HOPS {
                    continue;
                }
                seen |= 1 << source;
                feeds[usize::from(source)] = Hop {
                    node,
                    input: input as u8,
                };
                if part.kind() == CONVERTER
                    && !part.has(DIGITAL)
                    && part.has(STEREO)
                    && part.rates & RATE == RATE
                    && part.formats & PCM != 0
                {
                    let mut route = Route {
                        kind,
                        detects: widget.detects(),
                        hops: [Hop { node: 0, input: 0 }; HOPS],
                        length: depth + 1,
                    };
                    route.hops[0].node = source;
                    for at in 0..usize::from(depth) {
                        route.hops[at + 1] = feeds[usize::from(route.hops[at].node)];
                    }
                    return Some(route);
                }
                if part.passes() {
                    queue[tail] = (source, depth + 1);
                    tail += 1;
                }
            }
        }
        None
    }

    /// Every other pin off, also its input and the voltage for a microphone, and every other output
    /// converter without a stream. The first commands after the map, and before another route.
    /// Input pins are not read back: some stay on by design, and no route lets them through.
    pub fn silence<'a>(&'a self, route: &'a Route) -> impl Iterator<Item = Command> + 'a {
        self.nodes()
            .filter(|&(node, _)| node != route.pin() && node != route.converter())
            .flat_map(|(node, widget)| match widget.kind() {
                PIN => [
                    Some(Command::set(node, PIN_OFF)),
                    (widget.pin & OUTPUT != 0)
                        .then(|| Command::check(node, Verb::PinControl, 0x40, 0)),
                ],
                CONVERTER => [
                    Some(Command::set(node, Verb::SetStream(0))),
                    Some(Command::check(node, Verb::Stream, 0xff, 0)),
                ],
                _ => [None, None],
            })
            .flatten()
    }

    /// Everything from the converter up to the pin, without a stream. Amplifiers go to 0 dB and never
    /// above; the other inputs of a mixer are muted, so that no microphone is heard.
    pub fn connect<'a>(&'a self, route: &'a Route) -> impl Iterator<Item = Command> + 'a {
        let converter = route.converter();
        route
            .hops()
            .iter()
            .filter_map(|hop| Some((hop, self.get(hop.node)?)))
            .flat_map(move |(&Hop { node, input }, widget)| {
                let power = widget.has(HAS_POWER);
                let choose = !matches!(widget.kind(), CONVERTER | MIXER) && widget.count > 1;
                let inputs =
                    if matches!(widget.kind(), MIXER | SELECTOR) && widget.has(INPUT_AMPLIFIER) {
                        widget.inputs().len() as u8
                    } else {
                        0
                    };
                [
                    power.then(|| Command::set(node, Verb::PowerOn)),
                    choose.then(|| Command::set(node, Verb::SetConnection(input))),
                    choose.then(|| Command::check(node, Verb::Connection, 0xff, input.into())),
                    widget.has(OUTPUT_AMPLIFIER).then(|| {
                        Command::set(node, Verb::OutputGain(unity(widget.output_amplifier)))
                    }),
                ]
                .into_iter()
                .flatten()
                .chain((0..inputs).map(move |at| {
                    let gain = (at == input).then(|| unity(widget.input_amplifier));
                    Command::set(node, Verb::InputGain(at, gain))
                }))
            })
            .chain([
                Command::set(converter, Verb::SetFormat),
                Command::check(converter, Verb::Format, 0xffff, FORMAT.into()),
            ])
    }

    /// Lets a stream through to the output, or with `None` nothing. That is the mute: a converter
    /// without a stream gets no sound, whatever its pin does, and it is read back. A number that
    /// no stream can have counts as `None`.
    pub fn switch(&self, route: &Route, stream: Option<u8>) -> impl Iterator<Item = Command> {
        let (pin, converter) = (route.pin(), route.converter());
        let widget = self.get(pin);
        let has = |bit| widget.is_some_and(|widget| widget.pin & bit != 0);
        let on = Verb::SetPinControl {
            output: true,
            headphones: route.kind == Kind::Headphones && has(HEADPHONE_DRIVE),
        };
        let external = has(EXTERNAL_AMPLIFIER)
            .then(|| Verb::ExternalAmplifierOn(widget.map_or(0, |widget| widget.external)));
        let stream = stream.filter(|tag| (1..16).contains(tag));
        let tag = stream.unwrap_or(0);
        let played = stream.is_some();
        [
            (!played).then(|| Command::set(pin, PIN_OFF)),
            Some(Command::set(converter, Verb::SetStream(tag))),
            Some(Command::check(
                converter,
                Verb::Stream,
                0xff,
                u32::from(tag) << 4,
            )),
            external
                .filter(|_| played)
                .map(|verb| Command::set(pin, verb)),
            played.then(|| Command::set(pin, on)),
            played.then(|| Command::check(pin, Verb::PinControl, 0x40, 0x40)),
        ]
        .into_iter()
        .flatten()
    }
}

const PIN_OFF: Verb = Verb::SetPinControl {
    output: false,
    headphones: false,
};

/// The step for 0 dB (7.3.4.10). A codec that puts it above its own range gets its highest step.
fn unity(amplifier: u32) -> u8 {
    (amplifier & 0x7f).min(amplifier >> 8 & 0x7f) as u8
}

/// First node and the one after the last (7.3.4.3).
fn span(answer: u32) -> Option<(u8, u8)> {
    let (first, count) = (answer >> 16 & 0xff, answer & 0xff);
    (first > 0 && count > 0 && first + count <= NODES as u32)
        .then(|| (first as u8, (first + count) as u8))
}

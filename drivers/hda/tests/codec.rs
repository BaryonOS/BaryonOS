//! Written-out codecs of our own making, not copies of real chips, and random answers.
use baryon_os_hda::{
    codec::{Command, Kind, Map, Route},
    Parameter, Verb,
};
use std::collections::BTreeMap;

const STEREO: u32 = 1;
const IN_AMP: u32 = 1 << 1;
const OUT_AMP: u32 = 1 << 2;
const OWN_AMP: u32 = 1 << 3;
const LIST: u32 = 1 << 8;
const DIGITAL: u32 = 1 << 9;
const POWER: u32 = 1 << 10;
const MIXER: u32 = 2 << 20;
const SELECTOR: u32 = 3 << 20;
const PIN: u32 = 4 << 20;
/// Pin capabilities: output and plug detection.
const PLUG: u32 = 1 << 4 | 1 << 2;

#[derive(Clone, Default)]
struct Node {
    capabilities: u32,
    output_amplifier: u32,
    input_amplifier: u32,
    pin: u32,
    label: u32,
    external: u32,
    list: Vec<u8>,
}
/// Pin label: connectivity, device, association, sequence.
fn label(connectivity: u32, device: u32, association: u32, sequence: u32) -> u32 {
    connectivity << 30 | device << 20 | association << 4 | sequence
}
struct Codec {
    nodes: BTreeMap<u8, Node>,
    /// Questions that were answered.
    asked: Vec<(u8, Verb)>,
}
impl Codec {
    /// Group 1, widgets from 2 on.
    fn new(nodes: impl IntoIterator<Item = (u8, Node)>) -> Self {
        Self {
            nodes: nodes.into_iter().collect(),
            asked: Vec::new(),
        }
    }
    fn answer(&self, node: u8, verb: Verb) -> u32 {
        let widget = self.nodes.get(&node).cloned().unwrap_or_default();
        match verb {
            Verb::Parameter(Parameter::SubNodeCount) if node == 0 => 1 << 16 | 1,
            Verb::Parameter(Parameter::SubNodeCount) => 2 << 16 | 126,
            Verb::Parameter(Parameter::FunctionGroupType) => 1,
            Verb::Parameter(Parameter::Rates) => 1 << 6 | 1 << 17,
            Verb::Parameter(Parameter::Formats) => 1,
            // Of the group: 0 dB at step 7 of 31.
            Verb::Parameter(Parameter::OutputAmplifier) if node == 1 => 1 << 31 | 31 << 8 | 7,
            Verb::Parameter(Parameter::InputAmplifier) if node == 1 => 1 << 31 | 31 << 8 | 7,
            Verb::Parameter(Parameter::OutputAmplifier) => widget.output_amplifier,
            Verb::Parameter(Parameter::InputAmplifier) => widget.input_amplifier,
            Verb::Parameter(Parameter::WidgetCapabilities) => {
                if self.nodes.contains_key(&node) {
                    widget.capabilities
                } else {
                    0xf << 20
                }
            }
            Verb::Parameter(Parameter::PinCapabilities) => widget.pin,
            Verb::Parameter(Parameter::ConnectionListLength) => widget.list.len() as u32,
            Verb::ConnectionList(at) => {
                let mut entries = [0; 4];
                for (entry, node) in entries.iter_mut().zip(&widget.list[usize::from(at)..]) {
                    *entry = *node;
                }
                u32::from_le_bytes(entries)
            }
            Verb::PinLabel => widget.label,
            Verb::ExternalAmplifier => widget.external,
            _ => 0,
        }
    }
    fn map(&mut self) -> Map {
        let mut map = Map::new();
        while let Some((node, verb)) = map.question() {
            self.asked.push((node, verb));
            map.answer(self.answer(node, verb));
        }
        map
    }
}
fn all(map: &Map, route: &Route) -> Vec<Command> {
    map.silence(route)
        .chain(map.connect(route))
        .chain(map.switch(route, Some(1)))
        .collect()
}
fn sets(commands: &[Command], node: u8) -> Vec<Verb> {
    commands
        .iter()
        .filter(|command| command.node == node && command.expect.is_none())
        .map(|command| command.verb)
        .collect()
}
/// Speaker and headphones over a shared mixer that a microphone also feeds, a digital output and
/// an unconnected pin.
fn laptop() -> Codec {
    let pin = |list: &[u8], pin, label| Node {
        capabilities: PIN | LIST | STEREO | OUT_AMP,
        pin,
        label,
        list: list.to_vec(),
        ..Node::default()
    };
    Codec::new([
        (
            2,
            Node {
                capabilities: STEREO | OUT_AMP | OWN_AMP | POWER,
                output_amplifier: 87 << 8 | 100,
                ..Node::default()
            },
        ),
        (
            3,
            Node {
                capabilities: STEREO | DIGITAL,
                ..Node::default()
            },
        ),
        (
            4,
            Node {
                capabilities: MIXER | LIST | STEREO | IN_AMP,
                list: vec![9, 2, 12],
                ..Node::default()
            },
        ),
        (
            5,
            Node {
                capabilities: SELECTOR | LIST | STEREO,
                list: vec![9, 4],
                ..Node::default()
            },
        ),
        (
            6,
            Node {
                external: 5,
                ..pin(&[5], PLUG | 1 << 16, label(2, 1, 1, 0))
            },
        ),
        (7, pin(&[9, 4], PLUG | 1 << 3, label(0, 2, 2, 0))),
        (
            8,
            Node {
                capabilities: PIN | LIST | DIGITAL,
                ..pin(&[3], PLUG, label(0, 0, 1, 0))
            },
        ),
        (
            9,
            Node {
                capabilities: PIN | STEREO,
                pin: 1 << 5,
                label: label(0, 10, 3, 0),
                ..Node::default()
            },
        ),
        (10, pin(&[4], PLUG, label(1, 0, 1, 0))),
        (
            12,
            Node {
                capabilities: 1 << 20 | LIST,
                list: vec![9],
                ..Node::default()
            },
        ),
    ])
}

#[test]
fn both_outputs_of_a_laptop_get_a_way_without_the_microphone() {
    let map = laptop().map();
    assert_eq!(map.route(Kind::Line), None, "digital and unconnected pins");
    let speaker = map.route(Kind::Speaker).unwrap();
    let headphones = map.route(Kind::Headphones).unwrap();
    assert_eq!((speaker.converter(), speaker.pin()), (2, 6));
    assert_eq!((headphones.converter(), headphones.pin()), (2, 7));
    assert!(headphones.detects && !speaker.detects);

    let commands = all(&map, &speaker);
    // 0 dB lies above the range that this converter itself gives.
    assert_eq!(
        sets(&commands, 2),
        [
            Verb::PowerOn,
            Verb::OutputGain(87),
            Verb::SetFormat,
            Verb::SetStream(1)
        ]
    );
    assert_eq!(
        sets(&commands, 4),
        [
            Verb::InputGain(0, None),
            Verb::InputGain(1, Some(7)),
            Verb::InputGain(2, None)
        ]
    );
    assert_eq!(sets(&commands, 5), [Verb::SetConnection(1)]);
    assert_eq!(
        sets(&commands, 6),
        [
            Verb::OutputGain(7),
            Verb::ExternalAmplifierOn(5),
            Verb::SetPinControl {
                output: true,
                headphones: false
            },
        ]
    );
    let off = Verb::SetPinControl {
        output: false,
        headphones: false,
    };
    for pin in [7, 8, 9, 10] {
        assert_eq!(sets(&commands, pin), [off], "pin {pin}");
    }
    // The other outputs are also read back.
    for pin in [7, 8, 10] {
        assert!(commands
            .iter()
            .any(|c| c.node == pin && c.expect == Some((0x40, 0))));
    }
    assert!(all(&map, &headphones).contains(&Command {
        node: 7,
        verb: Verb::SetPinControl {
            output: true,
            headphones: true
        },
        expect: None
    }));
    let mute: Vec<_> = map.switch(&speaker, None).collect();
    for tag in [0, 16, 255] {
        assert!(map.switch(&speaker, Some(tag)).eq(mute.iter().copied()));
    }
    assert_eq!(mute[0].verb, off);
    assert_eq!(
        mute[1],
        Command {
            node: 2,
            verb: Verb::SetStream(0),
            expect: None
        }
    );
    assert_eq!(mute[2].expect, Some((0xff, 0)));
}
#[test]
fn no_microphone_is_ever_turned_on() {
    let mut codec = laptop();
    let map = codec.map();
    let mut sent = codec.asked;
    for kind in [Kind::Speaker, Kind::Headphones] {
        let route = map.route(kind).unwrap();
        sent.extend(all(&map, &route).iter().map(|c| (c.node, c.verb)));
        sent.extend(map.switch(&route, None).map(|c| (c.node, c.verb)));
    }
    for (node, verb) in sent {
        match verb {
            // The input converter, and the microphone pin.
            Verb::SetStream(0) => assert!(node == 2 || node == 3),
            Verb::SetStream(_) | Verb::SetFormat => assert_eq!(node, 2),
            Verb::SetPinControl { output, .. } => assert!(!output || node == 6 || node == 7),
            Verb::InputGain(input, Some(_)) => assert_eq!((node, input), (4, 1)),
            Verb::SetConnection(input) => assert_eq!(input, 1),
            _ => {}
        }
    }
}
#[test]
fn a_mixer_that_cannot_mute_a_microphone_is_no_way() {
    for (amplifier, capabilities) in [(0, 0), (IN_AMP | OWN_AMP, 31 << 8 | 7)] {
        let mut codec = laptop();
        let mixer = codec.nodes.get_mut(&4).unwrap();
        mixer.capabilities = MIXER | LIST | STEREO | amplifier;
        mixer.input_amplifier = capabilities;
        assert_eq!(codec.map().route(Kind::Speaker), None);
        // With the converter as its only input there is nothing to mute.
        codec.nodes.get_mut(&4).unwrap().list = vec![2];
        assert!(codec.map().route(Kind::Speaker).is_some());
    }
}
#[test]
fn only_a_stereo_analogue_converter_for_our_format_is_used() {
    let own = 1 << 4;
    for (capabilities, rates, formats, good) in [
        (STEREO | own, 1 << 6 | 1 << 17, 1, true),
        (own, 1 << 6 | 1 << 17, 1, false),
        (STEREO | DIGITAL | own, 1 << 6 | 1 << 17, 1, false),
        (STEREO | own, 1 << 17, 1, false),
        (STEREO | own, 1 << 6, 1, false),
        (STEREO | own, 1 << 6 | 1 << 17, 6, false),
    ] {
        let mut codec = laptop();
        codec.nodes.get_mut(&2).unwrap().capabilities = capabilities;
        let mut map = Map::new();
        while let Some((node, verb)) = map.question() {
            map.answer(match (node, verb) {
                (2, Verb::Parameter(Parameter::Rates)) => rates,
                (2, Verb::Parameter(Parameter::Formats)) => formats,
                _ => codec.answer(node, verb),
            });
        }
        assert_eq!(
            map.route(Kind::Speaker).is_some(),
            good,
            "{capabilities:#x} {rates:#x} {formats}"
        );
    }
}
#[test]
fn settings_are_read_back_and_the_codec_is_reset_twice_first() {
    let mut codec = laptop();
    let map = codec.map();
    let resets: Vec<_> = (0..)
        .zip(&codec.asked)
        .filter(|(_, q)| q.1 == Verb::FunctionReset)
        .collect();
    assert_eq!(resets.len(), 2);
    assert_eq!(resets[0].0 + 1, resets[1].0);
    let commands = all(&map, &map.route(Kind::Speaker).unwrap());
    for (node, verb, expect) in [
        (3, Verb::Stream, (0xff, 0)),
        (5, Verb::Connection, (0xff, 1)),
        (2, Verb::Format, (0xffff, 0x11)),
        (2, Verb::Stream, (0xff, 0x10)),
        (6, Verb::PinControl, (0x40, 0x40)),
    ] {
        let expect = Some(expect);
        assert!(
            commands.contains(&Command { node, verb, expect }),
            "{node} {verb:?}"
        );
    }
}
#[test]
fn several_pins_follow_the_order_of_the_maker() {
    let out = |association, sequence| Node {
        capabilities: PIN | LIST,
        pin: PLUG,
        label: label(0, 0, association, sequence),
        list: vec![2],
        ..Node::default()
    };
    let converter = Node {
        capabilities: STEREO,
        ..Node::default()
    };
    // Association 0 means that nobody filled the label in, 15 has the lowest priority.
    for (pins, first) in [
        ([out(0, 0), out(15, 0), out(2, 1)], 12),
        ([out(1, 2), out(1, 0), out(2, 0)], 11),
        ([out(0, 0), out(15, 0), out(0, 1)], 11),
    ] {
        let mut codec = Codec::new((10..).zip(pins).chain([(2, converter.clone())]));
        assert_eq!(codec.map().route(Kind::Line).unwrap().pin(), first);
    }
}
#[test]
fn lists_with_ranges_loops_and_impossible_entries_are_bounded() {
    let pin = |list: Vec<u8>| Node {
        capabilities: PIN | LIST,
        pin: PLUG,
        label: label(0, 0, 1, 0),
        list,
        ..Node::default()
    };
    let converter = Node {
        capabilities: STEREO,
        ..Node::default()
    };
    let way = |list: Vec<u8>, more: Vec<(u8, Node)>| {
        let mut codec = Codec::new(
            [(2, converter.clone()), (120, pin(list))]
                .into_iter()
                .chain(more),
        );
        let map = codec.map();
        map.route(Kind::Line)
            .map(|route| sets(&all(&map, &route), 120))
    };
    let on = Verb::SetPinControl {
        output: true,
        headphones: false,
    };
    assert_eq!(way(vec![2], vec![]), Some(vec![on]));
    // 9, 10 to 12, 2: the fifth input.
    assert_eq!(
        way(vec![9, 0x80 | 12, 2], vec![]),
        Some(vec![Verb::SetConnection(4), on])
    );
    for list in [
        vec![],
        vec![0x82],    // a range without a begin
        vec![2, 0x82], // and backwards
        vec![1],       // the group itself
        vec![0],
        vec![120],             // itself
        vec![3],               // nothing there
        vec![9, 0x80 | 60, 2], // beyond what one list may hold
    ] {
        assert_eq!(way(list.clone(), vec![]), None, "{list:?}");
    }
    let mixer = |list: Vec<u8>| Node {
        capabilities: MIXER | LIST | IN_AMP,
        list,
        ..Node::default()
    };
    // Two mixers that feed each other.
    assert_eq!(
        way(vec![20], vec![(20, mixer(vec![21])), (21, mixer(vec![20]))]),
        None
    );
    // A mixer whose other inputs could not all be muted, and a way with too many parts.
    assert_eq!(
        way(vec![20], vec![(20, mixer(vec![2, 30, 0x80 | 60]))]),
        None
    );
    let chain = |parts: u8| {
        (20..20 + parts)
            .map(|n| (n, mixer(vec![if n + 1 == 20 + parts { 2 } else { n + 1 }])))
            .collect()
    };
    assert!(way(vec![20], chain(4)).is_some());
    assert_eq!(way(vec![20], chain(5)), None);
}
#[test]
fn a_codec_that_never_gets_power_or_has_no_audio_gives_no_output() {
    let mut map = Map::new();
    for _ in 0..1000 {
        let (node, verb) = map.question().unwrap();
        map.answer(if verb == Verb::Power {
            0x33
        } else {
            laptop().answer(node, verb)
        });
        assert_eq!(map.route(Kind::Speaker), None);
    }
    assert_eq!(map.question(), Some((1, Verb::Power)));
    for answers in [
        vec![0],
        vec![u32::MAX],
        vec![127 << 16 | 2],
        vec![1 << 16 | 2, 2, 2],
        vec![1 << 16 | 1, 1, 0],
    ] {
        let mut map = Map::new();
        for answer in answers {
            assert!(map.question().is_some());
            map.answer(answer);
        }
        assert_eq!(map.question(), None);
        assert_eq!(map.route(Kind::Line), None);
    }
}
#[test]
fn random_codecs_end_in_bounded_time_and_reach_only_their_own_parts() {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u32
    };
    let mut routes = 0;
    for round in 0..20_000 {
        let mut map = Map::new();
        let (mut count, mut range) = (0, (0, 0));
        while let Some((node, verb)) = map.question() {
            count += 1;
            assert!(count < 128 * 45 + 40);
            // Half of the rounds are likely shapes, or hardly any way would be found.
            let likely = round % 2 == 0;
            map.answer(match verb {
                Verb::Parameter(Parameter::SubNodeCount) if node == 0 => 1 << 16 | 1,
                Verb::Parameter(Parameter::SubNodeCount) => {
                    let first = 2 + random() % 8;
                    range = (first as u8, (first + 24) as u8);
                    first << 16 | 24
                }
                Verb::Parameter(Parameter::FunctionGroupType) => 1,
                Verb::Power => 0,
                Verb::Parameter(Parameter::WidgetCapabilities) if likely => {
                    (random() % 5) << 20 | LIST | STEREO | random() & 0x40e
                }
                Verb::Parameter(Parameter::ConnectionListLength) if likely => random() % 6,
                Verb::ConnectionList(_) if likely => random() & 0x1f1f_1f1f,
                Verb::PinLabel if likely => random() & 0x003f_ffff,
                Verb::Parameter(Parameter::Rates | Parameter::Formats) if likely => u32::MAX,
                _ => random(),
            });
        }
        for kind in [Kind::Headphones, Kind::Line, Kind::Speaker] {
            let Some(route) = map.route(kind) else {
                continue;
            };
            routes += 1;
            let commands = all(&map, &route);
            assert!(commands.len() < 24 * 2 + 6 * 20 + 8, "{}", commands.len());
            assert!(commands
                .iter()
                .all(|c| (range.0..range.1).contains(&c.node)));
        }
    }
    assert!(routes > 1000, "only {routes} ways");
}

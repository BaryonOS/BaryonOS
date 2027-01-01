//! SEM1 codec and assembler host tests (U04 S1: N-A2, N-A3, N-A7 at codec level).

use ui_core::semantics::*;

const SURFACE: (u32, u32) = (800, 600);
const BOX: Rect = Rect {
    x: 0,
    y: 0,
    width: 10,
    height: 10,
};

fn node(id: u32, parent: u32, role: Role) -> Node<'static> {
    Node {
        id,
        parent,
        role,
        label: "x",
        bounds: BOX,
        ..Node::default()
    }
}

fn enc(nodes: &[Node]) -> Result<Vec<u8>, Error> {
    let mut out = vec![0; MAX_SNAPSHOT_BYTES];
    let length = encode(nodes, SURFACE, &mut out)?;
    out.truncate(length);
    Ok(out)
}

fn dec(bytes: &[u8]) -> Result<Vec<Node<'_>>, Error> {
    let same = decode(bytes, SURFACE, &mut vec![Node::default(); MAX_NODES]);
    assert_eq!(check(bytes, SURFACE), same);
    let mut out = vec![Node::default(); MAX_NODES + 1];
    let count = decode(bytes, SURFACE, &mut out)?;
    out.truncate(count);
    Ok(out)
}

/// Independent test-side writer of the documented layout, with no validation,
/// so decode can be fed bytes the encoder would refuse.
fn raw(nodes: &[Node]) -> Vec<u8> {
    fn text(out: &mut Vec<u8>, text: &str) {
        out.extend((text.len() as u16).to_le_bytes());
        out.extend(text.as_bytes());
    }
    let mut out = (nodes.len() as u16).to_le_bytes().to_vec();
    for n in nodes {
        let present = [
            n.description.is_some(),
            n.value.is_some(),
            n.selection.is_some(),
            n.range.is_some(),
            n.labelled_by.is_some(),
            n.described_by.is_some(),
            n.controls.is_some(),
            n.level.is_some(),
            n.position.is_some(),
        ];
        let mut presence = 0u16;
        for (bit, set) in present.into_iter().enumerate() {
            presence |= u16::from(set) << bit;
        }
        out.extend(n.id.to_le_bytes());
        out.extend(n.parent.to_le_bytes());
        out.extend(n.states.bits().to_le_bytes());
        out.extend([n.role as u8, n.actions.bits(), n.live as u8]);
        out.extend(presence.to_le_bytes());
        for v in [n.bounds.x, n.bounds.y, n.bounds.width, n.bounds.height] {
            out.extend(v.to_le_bytes());
        }
        text(&mut out, n.label);
        if let Some(t) = n.description {
            text(&mut out, t);
        }
        if let Some(t) = n.value {
            text(&mut out, t);
        }
        if let Some((a, b)) = n.selection {
            out.extend(a.to_le_bytes());
            out.extend(b.to_le_bytes());
        }
        if let Some((c, lo, hi)) = n.range {
            out.extend(c.to_le_bytes());
            out.extend(lo.to_le_bytes());
            out.extend(hi.to_le_bytes());
        }
        for id in [n.labelled_by, n.described_by, n.controls]
            .into_iter()
            .flatten()
        {
            out.extend(id.to_le_bytes());
        }
        if let Some(level) = n.level {
            out.push(level);
        }
        if let Some((i, s)) = n.position {
            out.extend(i.to_le_bytes());
            out.extend(s.to_le_bytes());
        }
    }
    out
}

/// Refused identically by encode and by decode of hand-built bytes.
fn refused(nodes: &[Node], error: Error) {
    assert_eq!(enc(nodes), Err(error), "encode");
    assert_eq!(dec(&raw(nodes)), Err(error), "decode");
}

fn realistic() -> Vec<Node<'static>> {
    let mut window = node(1, 0, Role::Window);
    window.label = "Notities";
    window.bounds = Rect {
        x: 0,
        y: 0,
        width: 800,
        height: 600,
    };
    let mut heading = node(2, 1, Role::Heading);
    heading.label = "Boodschappen";
    heading.level = Some(1);
    let list = node(3, 1, Role::List);
    let mut first = node(4, 3, Role::ListItem);
    first.label = "Brood";
    first.position = Some((0, 2));
    first.states = States::SELECTED | States::ENABLED;
    first.actions = Actions::ACTIVATE | Actions::SCROLL_INTO_VIEW;
    let mut second = node(5, 3, Role::ListItem);
    second.label = "Kaas";
    second.position = Some((1, 2));
    let mut field = node(6, 1, Role::TextField);
    field.label = "Titel";
    field.value = Some("Crème fraîche");
    field.selection = Some((0, 6));
    field.states = States::FOCUSED | States::ENABLED;
    field.actions = Actions::SET_VALUE;
    field.labelled_by = Some(2);
    let mut secret = node(7, 1, Role::SecureTextField);
    secret.label = "Wachtwoord";
    secret.description = Some("Verplicht");
    secret.states = States::SENSITIVE | States::REQUIRED | States::ENABLED;
    let mut status = node(8, 1, Role::Status);
    status.label = "Opgeslagen";
    status.live = Live::Polite;
    let mut slider = node(9, 1, Role::Slider);
    slider.label = "Volume";
    slider.range = Some((50, 0, 100));
    slider.actions = Actions::INCREMENT | Actions::DECREMENT;
    slider.controls = Some(8);
    slider.described_by = Some(8);
    slider.bounds = Rect {
        x: 790,
        y: 590,
        width: 10,
        height: 10,
    };
    vec![
        window, heading, list, first, second, field, secret, status, slider,
    ]
}

#[test]
fn realistic_tree_round_trips_and_matches_reference_layout() {
    let tree = realistic();
    let bytes = enc(&tree).unwrap();
    assert_eq!(bytes, raw(&tree));
    assert_eq!(dec(&bytes).unwrap(), tree);
}

#[test]
fn golden_bytes_pin_layout() {
    let mut root = node(1, 0, Role::Window);
    root.label = "A";
    root.states = States::ENABLED;
    root.bounds = Rect {
        x: 0,
        y: 0,
        width: 10,
        height: 20,
    };
    #[rustfmt::skip]
    let golden = [
        1, 0, // count
        1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, // id, parent, states
        1, 0, 0, 0, 0, // role, actions, live, presence
        0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 20, 0, 0, 0, // bounds
        1, 0, b'A', // label
    ];
    assert_eq!(enc(&[root]).unwrap(), golden);
}

fn golden() -> Vec<u8> {
    enc(&[node(1, 0, Role::Window)]).unwrap()
}

#[test]
fn role_numbering_follows_table() {
    for (index, role) in Role::ALL.iter().enumerate() {
        assert_eq!(*role as u8 as usize, index + 1);
        assert_eq!(Role::from_u8(index as u8 + 1), Ok(*role));
    }
    assert_eq!(Role::from_u8(0), Err(Error::Role));
    assert_eq!(Role::from_u8(38), Err(Error::Role));
}

#[test]
fn unknown_raw_values_refused() {
    let base = golden();
    let mut b = base.clone();
    b[14] = 0;
    assert_eq!(dec(&b), Err(Error::Role));
    b[14] = 38;
    assert_eq!(dec(&b), Err(Error::Role));
    let mut b = base.clone();
    b[11] |= 0x80; // state bit 15
    assert_eq!(dec(&b), Err(Error::States));
    assert_eq!(States::from_bits(1 << 15), Err(Error::States));
    assert_eq!(States::from_bits(1 << 14), Ok(States::HAS_CONTENT));
    let mut b = base.clone();
    b[15] = 0x80; // action bit 7
    assert_eq!(dec(&b), Err(Error::Actions));
    assert_eq!(Actions::from_bits(0x80), Err(Error::Actions));
    let mut b = base.clone();
    b[16] = 3;
    assert_eq!(dec(&b), Err(Error::Live));
    let mut b = base.clone();
    b[18] = 0x02; // presence bit 9
    assert_eq!(dec(&b), Err(Error::Presence));
    let mut b = base;
    *b.last_mut().unwrap() = 0xff;
    assert_eq!(dec(&b), Err(Error::Utf8));
}

#[test]
fn truncated_and_trailing_bytes_refused() {
    let base = golden();
    for cut in 0..base.len() {
        assert_eq!(dec(&base[..cut]), Err(Error::Truncated), "cut {cut}");
    }
    let mut longer = base.clone();
    longer.push(0);
    assert_eq!(dec(&longer), Err(Error::Trailing));
}

#[test]
fn small_buffers_refused() {
    let base = golden();
    let mut out = [0u8; 10];
    assert_eq!(
        encode(&[node(1, 0, Role::Window)], SURFACE, &mut out),
        Err(Error::Buffer)
    );
    assert_eq!(decode(&base, SURFACE, &mut []), Err(Error::Capacity));
}

// N-A2

#[test]
fn zero_id_refused() {
    refused(&[node(0, 0, Role::Window)], Error::Id);
}

#[test]
fn duplicate_id_refused() {
    refused(
        &[node(1, 0, Role::Window), node(1, 1, Role::Button)],
        Error::DuplicateId,
    );
}

#[test]
fn root_not_first_refused() {
    refused(
        &[node(1, 2, Role::Button), node(2, 0, Role::Window)],
        Error::Root,
    );
}

#[test]
fn root_with_parent_refused() {
    refused(&[node(1, 7, Role::Window)], Error::Root);
}

#[test]
fn second_root_refused() {
    refused(
        &[node(1, 0, Role::Window), node(2, 0, Role::Window)],
        Error::Root,
    );
}

#[test]
fn parent_after_child_or_unknown_refused() {
    refused(
        &[
            node(1, 0, Role::Window),
            node(2, 3, Role::Button),
            node(3, 1, Role::Group),
        ],
        Error::Parent,
    );
    refused(
        &[node(1, 0, Role::Window), node(2, 9, Role::Button)],
        Error::Parent,
    );
}

#[test]
fn self_relation_refused() {
    let mut b = node(2, 1, Role::Button);
    b.labelled_by = Some(2);
    refused(&[node(1, 0, Role::Window), b], Error::Relation);
}

#[test]
fn dangling_relation_refused() {
    for field in 0..3 {
        let mut b = node(2, 1, Role::Button);
        *[&mut b.labelled_by, &mut b.described_by, &mut b.controls][field] = Some(7);
        refused(&[node(1, 0, Role::Window), b], Error::Relation);
    }
}

#[test]
fn bounds_outside_surface_refused() {
    let mut b = node(2, 1, Role::Button);
    b.bounds = Rect {
        x: 795,
        y: 0,
        width: 10,
        height: 1,
    };
    refused(&[node(1, 0, Role::Window), b], Error::Bounds);
    b.bounds = Rect {
        x: 0,
        y: 595,
        width: 1,
        height: 10,
    };
    refused(&[node(1, 0, Role::Window), b], Error::Bounds);
}

#[test]
fn bounds_overflow_refused() {
    let mut b = node(2, 1, Role::Button);
    b.bounds = Rect {
        x: u32::MAX,
        y: 0,
        width: 2,
        height: 1,
    };
    refused(&[node(1, 0, Role::Window), b], Error::Bounds);
    b.bounds = Rect {
        x: 0,
        y: u32::MAX,
        width: 1,
        height: 2,
    };
    refused(&[node(1, 0, Role::Window), b], Error::Bounds);
}

// N-A3

#[test]
fn too_many_or_no_nodes_refused() {
    let mut nodes = vec![node(1, 0, Role::Window)];
    for id in 2..=(MAX_NODES as u32) {
        nodes.push(node(id, 1, Role::ListItem));
    }
    assert!(enc(&nodes).is_ok());
    nodes.push(node(MAX_NODES as u32 + 1, 1, Role::ListItem));
    refused(&nodes, Error::NodeCount);
    refused(&[], Error::NodeCount);
}

#[test]
fn text_field_limits_refused() {
    let long = "a".repeat(MAX_VALUE + 1);
    let mut n = node(1, 0, Role::Window);
    n.label = &long[..MAX_LABEL];
    n.description = Some(&long[..MAX_DESCRIPTION]);
    n.value = Some(&long[..MAX_VALUE]);
    assert!(enc(&[n]).is_ok());
    let mut l = n;
    l.label = &long[..MAX_LABEL + 1];
    refused(&[l], Error::Label);
    let mut d = n;
    d.description = Some(&long[..MAX_DESCRIPTION + 1]);
    refused(&[d], Error::Description);
    let mut v = n;
    v.value = Some(&long);
    refused(&[v], Error::Value);
}

#[test]
fn total_text_limit_refused() {
    let value = "a".repeat(1000);
    let mut nodes = vec![node(1, 0, Role::Window)];
    for id in 2..=300 {
        let mut n = node(id, 1, Role::Text);
        n.value = Some(&value);
        nodes.push(n);
    }
    refused(&nodes, Error::TotalText);
}

// N-A7

#[test]
fn sensitive_value_refused() {
    let mut n = node(2, 1, Role::TextField);
    n.states = States::SENSITIVE;
    n.value = Some("hunter2");
    refused(&[node(1, 0, Role::Window), n], Error::Sensitive);
}

#[test]
fn sensitive_selection_refused() {
    let mut n = node(2, 1, Role::TextField);
    n.states = States::SENSITIVE;
    n.selection = Some((0, 0));
    refused(&[node(1, 0, Role::Window), n], Error::Sensitive);
}

#[test]
fn sensitive_range_refused() {
    let mut n = node(2, 1, Role::TextField);
    n.states = States::SENSITIVE;
    n.range = Some((7, 0, 64));
    refused(&[node(1, 0, Role::Window), n], Error::Sensitive);
}

#[test]
fn sensitive_set_value_refused() {
    let mut n = node(2, 1, Role::SecureTextField);
    n.states = States::SENSITIVE | States::ENABLED;
    n.actions = Actions::SET_VALUE;
    refused(&[node(1, 0, Role::Window), n], Error::Sensitive);
    n.actions = Actions::ACTIVATE;
    assert!(enc(&[node(1, 0, Role::Window), n]).is_ok());
    let mut plain = node(2, 1, Role::TextField);
    plain.actions = Actions::SET_VALUE;
    assert!(enc(&[node(1, 0, Role::Window), plain]).is_ok());
}

#[test]
fn secure_field_without_sensitive_state_refused() {
    let mut n = node(2, 1, Role::SecureTextField);
    n.value = Some("hunter2");
    refused(&[node(1, 0, Role::Window), n], Error::Sensitive);
    n.value = None;
    refused(&[node(1, 0, Role::Window), n], Error::Sensitive);
}

#[test]
fn has_content_only_on_sensitive_nodes() {
    let mut n = node(2, 1, Role::SecureTextField);
    n.states = States::SENSITIVE | States::HAS_CONTENT;
    let tree = [node(1, 0, Role::Window), n];
    let bytes = enc(&tree).unwrap();
    assert_eq!(bytes, raw(&tree));
    assert_eq!(dec(&bytes).unwrap(), tree);
    // Empty and filled secure fields differ only in the state bit.
    let mut empty = n;
    empty.states = States::SENSITIVE;
    let empty = enc(&[node(1, 0, Role::Window), empty]).unwrap();
    assert_eq!(empty.len(), bytes.len());
    let differing: Vec<_> = (0..bytes.len()).filter(|&i| bytes[i] != empty[i]).collect();
    // count, root (35 fixed + 1 label byte), id, parent, second state byte.
    assert_eq!(differing, [2 + 36 + 8 + 1]);
    let mut plain = node(2, 1, Role::TextField);
    plain.states = States::HAS_CONTENT;
    refused(&[node(1, 0, Role::Window), plain], Error::Sensitive);
}

// Field rules

#[test]
fn two_focused_nodes_refused() {
    let mut a = node(2, 1, Role::Button);
    a.states = States::FOCUSED;
    let mut b = node(3, 1, Role::Button);
    b.states = States::FOCUSED | States::ENABLED;
    assert!(enc(&[node(1, 0, Role::Window), a]).is_ok());
    refused(&[node(1, 0, Role::Window), a, b], Error::Focus);
}

#[test]
fn bad_range_refused() {
    let mut n = node(1, 0, Role::Slider);
    n.range = Some((5, 10, 20));
    refused(&[n], Error::Range);
    n.range = Some((25, 10, 20));
    refused(&[n], Error::Range);
}

#[test]
fn bad_selection_refused() {
    let mut n = node(1, 0, Role::TextField);
    n.value = Some("é"); // two bytes
    n.selection = Some((0, 1));
    refused(&[n], Error::Selection);
    n.selection = Some((0, 3));
    refused(&[n], Error::Selection);
    n.value = Some("hello");
    n.selection = Some((3, 1));
    refused(&[n], Error::Selection);
    n.value = None;
    n.selection = Some((0, 0));
    refused(&[n], Error::Selection);
}

#[test]
fn bad_position_refused() {
    let mut n = node(1, 0, Role::ListItem);
    n.position = Some((2, 2));
    refused(&[n], Error::Position);
    n.position = Some((0, 0));
    refused(&[n], Error::Position);
}

#[test]
fn bad_level_refused() {
    let mut n = node(1, 0, Role::Heading);
    n.level = Some(0);
    refused(&[n], Error::Level);
    n.level = Some(10);
    refused(&[n], Error::Level);
    n.level = Some(9);
    assert!(enc(&[n]).is_ok());
}

// Assembler (N-A3 message size and ordering)

fn send_all(asm: &mut Assembler, generation: u64, body: &[u8]) {
    asm.begin(generation, body.len() as u32).unwrap();
    for (index, part) in body.chunks(CHUNK).enumerate() {
        asm.chunk(generation, (index * CHUNK) as u32, part).unwrap();
    }
}

#[test]
fn assembler_reassembles_and_decodes() {
    let body = enc(&realistic()).unwrap();
    assert!(body.len() > CHUNK);
    let mut buffer = vec![0; 4096];
    let mut asm = Assembler::new(&mut buffer);
    send_all(&mut asm, 1, &body);
    let committed = asm.commit(1).unwrap();
    assert_eq!(committed, &body[..]);
    assert_eq!(dec(committed).unwrap(), realistic());
}

#[test]
fn assembler_newer_generation_replaces_unfinished() {
    let body = [7u8; 300];
    let mut buffer = [0u8; 512];
    let mut asm = Assembler::new(&mut buffer);
    asm.begin(1, 300).unwrap();
    asm.chunk(1, 0, &body[..CHUNK]).unwrap();
    assert_eq!(asm.begin(1, 300), Err(Error::Stale));
    send_all(&mut asm, 2, &[9u8; 20]);
    assert_eq!(
        asm.chunk(1, CHUNK as u32, &body[CHUNK..]),
        Err(Error::Stale)
    );
    assert_eq!(asm.commit(1), Err(Error::Stale));
    assert_eq!(asm.commit(2).unwrap(), &[9u8; 20]);
}

#[test]
fn assembler_refuses_stale_generations() {
    let mut buffer = [0u8; 64];
    let mut asm = Assembler::new(&mut buffer);
    assert_eq!(asm.begin(0, 1), Err(Error::Generation));
    send_all(&mut asm, 5, &[1]);
    asm.commit(5).unwrap();
    assert_eq!(asm.begin(5, 1), Err(Error::Stale));
    assert_eq!(asm.begin(4, 1), Err(Error::Stale));
    assert_eq!(asm.commit(5), Err(Error::Sequence));
    assert_eq!(asm.chunk(5, 0, &[1]), Err(Error::Sequence));
    asm.begin(6, 1).unwrap();
    assert_eq!(asm.begin(3, 1), Err(Error::Stale));
}

#[test]
fn assembler_refuses_bad_sizes() {
    let mut big = vec![0u8; MAX_SNAPSHOT_BYTES + 1];
    let mut asm = Assembler::new(&mut big);
    assert_eq!(
        asm.begin(1, MAX_SNAPSHOT_BYTES as u32 + 1),
        Err(Error::Size)
    );
    assert_eq!(asm.begin(1, 0), Err(Error::Size));
    asm.begin(1, MAX_SNAPSHOT_BYTES as u32).unwrap();
    let mut small = [0u8; 50];
    let mut asm = Assembler::new(&mut small);
    assert_eq!(asm.begin(1, 51), Err(Error::Size));
}

#[test]
fn assembler_refuses_bad_chunks() {
    let body = [3u8; 300];
    let mut buffer = [0u8; 512];
    let mut asm = Assembler::new(&mut buffer);
    asm.begin(1, 300).unwrap();
    // Oversize and short first chunk.
    assert_eq!(asm.chunk(1, 0, &[0; CHUNK + 1]), Err(Error::Chunk));
    assert_eq!(asm.chunk(1, 0, &body[..CHUNK - 1]), Err(Error::Chunk));
    // Gap.
    assert_eq!(
        asm.chunk(1, CHUNK as u32, &body[CHUNK..]),
        Err(Error::Offset)
    );
    asm.chunk(1, 0, &body[..CHUNK]).unwrap();
    // Overlap and repeat.
    assert_eq!(asm.chunk(1, 1, &body[1..]), Err(Error::Offset));
    assert_eq!(asm.chunk(1, 0, &body[..CHUNK]), Err(Error::Offset));
    // Last chunk must be exactly the remainder.
    assert_eq!(asm.commit(1), Err(Error::Incomplete));
    assert_eq!(
        asm.chunk(1, CHUNK as u32, &body[CHUNK..299]),
        Err(Error::Chunk)
    );
    asm.chunk(1, CHUNK as u32, &body[CHUNK..]).unwrap();
    // Nothing more after completion, not even an empty chunk.
    assert_eq!(asm.chunk(1, 300, &[0]), Err(Error::Chunk));
    assert_eq!(asm.chunk(1, 300, &[]), Err(Error::Chunk));
    assert_eq!(asm.commit(1).unwrap(), &body[..]);
}

/// Deterministic xorshift64 so the totality tests need no dependency and replay exactly.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Any accepted input must be the one canonical encoding of what it decoded to.
fn decode_is_total_and_canonical(bytes: &[u8]) {
    if let Ok(nodes) = dec(bytes) {
        assert_eq!(
            enc(&nodes).as_deref(),
            Ok(bytes),
            "accepted a non-canonical body"
        );
    }
}

/// Random but plausible nodes written by the unvalidated `raw` writer, so most
/// inputs get past the fixed fields and reach the per-node and tree rules (B on
/// #824, K3: purely random bytes stop at the first node's states field).
fn plausible(rng: &mut Rng) -> Vec<u8> {
    const TEXT: [&str; 6] = ["", "x", "Opslaan", "é", "hunter2", "naam met spaties"];
    let pick = |rng: &mut Rng| TEXT[rng.below(TEXT.len())];
    let small = |rng: &mut Rng| rng.below(6) as u32;
    let maybe = |rng: &mut Rng| rng.below(3) == 0;
    let count = 1 + rng.below(4);
    let mut nodes = Vec::with_capacity(count);
    for index in 0..count {
        let mut n = Node {
            id: if rng.below(10) == 0 {
                0
            } else {
                1 + small(rng)
            },
            parent: if index == 0 && rng.below(8) != 0 {
                0
            } else {
                small(rng)
            },
            role: Role::from_u8(1 + rng.below(37) as u8).unwrap(),
            states: States::from_bits(if rng.below(2) == 0 {
                0
            } else {
                rng.next() as u32 & ((1 << 15) - 1)
            })
            .unwrap(),
            actions: Actions::from_bits(rng.next() as u8 & 0x7F).unwrap(),
            live: Live::from_u8(rng.below(3) as u8).unwrap(),
            label: pick(rng),
            bounds: Rect {
                x: rng.below(900) as u32,
                y: rng.below(700) as u32,
                width: rng.below(400) as u32,
                height: rng.below(400) as u32,
            },
            ..Node::default()
        };
        if maybe(rng) {
            n.description = Some(pick(rng));
        }
        if maybe(rng) {
            n.value = Some(pick(rng));
        }
        if maybe(rng) {
            n.selection = Some((small(rng), small(rng)));
        }
        if maybe(rng) {
            let v = |rng: &mut Rng| rng.below(10) as i64 - 3;
            n.range = Some((v(rng), v(rng), v(rng)));
        }
        if maybe(rng) {
            n.labelled_by = Some(small(rng));
        }
        if maybe(rng) {
            n.described_by = Some(small(rng));
        }
        if maybe(rng) {
            n.controls = Some(small(rng));
        }
        if maybe(rng) {
            n.level = Some(rng.below(11) as u8);
        }
        if maybe(rng) {
            n.position = Some((small(rng), small(rng)));
        }
        nodes.push(n);
    }
    raw(&nodes)
}

/// B's Q8 condition on #812: the decoder is total on arbitrary bytes (no panic, no
/// allocation, nothing applied on refusal). Decode writes only into the caller's
/// slice, whose contents are discarded on error. Purely random bytes cover the
/// header and first fields; plausible nodes, raw or with one corrupted byte,
/// cover the rest, and the test checks that they do. `Focus` needs two otherwise
/// valid focused nodes, which random input rarely builds; `two_focused_nodes_refused`
/// covers it.
#[test]
fn decoder_is_total_on_random_bytes() {
    let mut rng = Rng(0x5E31_C0DE_D00D_F00D);
    for _ in 0..5_000 {
        let length = rng.below(2_048);
        let bytes: Vec<u8> = (0..length).map(|_| rng.next() as u8).collect();
        decode_is_total_and_canonical(&bytes);
    }
    let mut accepted = 0;
    let mut seen = Vec::new();
    for round in 0..20_000 {
        let mut bytes = plausible(&mut rng);
        if round % 4 == 0 {
            let at = rng.below(bytes.len());
            bytes[at] = rng.next() as u8;
        }
        decode_is_total_and_canonical(&bytes);
        match dec(&bytes) {
            Ok(_) => accepted += 1,
            Err(error) if !seen.contains(&error) => seen.push(error),
            Err(_) => {}
        }
    }
    assert!(accepted >= 100, "only {accepted} plausible inputs accepted");
    for deep in [
        Error::Id,
        Error::DuplicateId,
        Error::Root,
        Error::Parent,
        Error::Relation,
        Error::Bounds,
        Error::Range,
        Error::Selection,
        Error::Position,
        Error::Level,
        Error::Sensitive,
    ] {
        assert!(seen.contains(&deep), "random inputs never reached {deep:?}");
    }
}

#[test]
fn decoder_is_total_on_mutated_valid_snapshots() {
    let base = enc(&realistic()).unwrap();
    let mut rng = Rng(0xA11C_E5EE_0BAD_CAFE);
    for _ in 0..20_000 {
        let mut bytes = base.clone();
        for _ in 0..=rng.below(4) {
            match rng.below(4) {
                0 => {
                    let at = rng.below(bytes.len());
                    bytes[at] ^= 1 << rng.below(8);
                }
                1 => {
                    let at = rng.below(bytes.len());
                    bytes[at] = rng.next() as u8;
                }
                2 => bytes.truncate(rng.below(bytes.len() + 1)),
                _ => bytes.push(rng.next() as u8),
            }
            if bytes.is_empty() {
                break;
            }
        }
        decode_is_total_and_canonical(&bytes);
    }
}

/// Random call sequences, half of them steered to the next valid call, so that
/// begin, chunk and commit all succeed often (B on #824, K3). Every accepted
/// commit returns exactly the bytes sent for that generation, and a refused
/// call never disturbs a transfer that the next valid call continues.
#[test]
fn assembler_is_total_on_random_call_sequences() {
    let mut rng = Rng(0x0DD5_EED5_1234_5678);
    let mut buffer = vec![0u8; 256];
    let (mut chunks, mut commits) = (0, 0);
    for _ in 0..2_000 {
        let mut assembler = Assembler::new(&mut buffer);
        // Test-side view of the transfer the assembler should be holding.
        let mut newest = 0u64;
        let mut active: Option<(u64, usize)> = None;
        let mut sent: Vec<u8> = Vec::new();
        for _ in 0..48 {
            let steer = rng.below(2) == 0;
            match rng.below(3) {
                0 => {
                    let (generation, length) = if steer {
                        (newest + 1 + rng.below(2) as u64, 1 + rng.below(256))
                    } else {
                        (rng.below(6) as u64, rng.below(400))
                    };
                    if assembler.begin(generation, length as u32).is_ok() {
                        assert!(generation > newest && (1..=256).contains(&length));
                        newest = generation;
                        active = Some((generation, length));
                        sent.clear();
                    }
                }
                1 => {
                    let (generation, offset, size) = match (steer, active) {
                        (true, Some((g, length))) => {
                            (g, sent.len(), (length - sent.len()).min(CHUNK))
                        }
                        _ => (rng.below(6) as u64, rng.below(300), rng.below(64)),
                    };
                    let data: Vec<u8> = (0..size).map(|_| rng.next() as u8).collect();
                    if assembler.chunk(generation, offset as u32, &data).is_ok() {
                        let (g, length) = active.expect("chunk accepted without a transfer");
                        assert_eq!((generation, offset), (g, sent.len()));
                        assert!(sent.len() + data.len() <= length);
                        sent.extend(&data);
                        chunks += 1;
                    }
                }
                _ => {
                    let generation = match (steer, active) {
                        (true, Some((g, _))) => g,
                        _ => rng.below(6) as u64,
                    };
                    if let Ok(body) = assembler.commit(generation) {
                        let (g, length) = active.take().expect("commit without a transfer");
                        assert_eq!((generation, body.len()), (g, length));
                        assert_eq!(body, &sent[..]);
                        commits += 1;
                    }
                }
            }
        }
    }
    assert!(
        chunks >= 1_000 && commits >= 200,
        "{chunks} chunks, {commits} commits"
    );
}

/// Every prefix of a realistic snapshot is refused as truncated.
#[test]
fn every_truncation_of_a_realistic_snapshot_refused() {
    let base = enc(&realistic()).unwrap();
    for cut in 0..base.len() {
        assert_eq!(dec(&base[..cut]), Err(Error::Truncated), "cut {cut}");
    }
}

/// Every byte of a realistic snapshot set to every value: total and canonical.
#[test]
fn every_byte_of_a_realistic_snapshot_every_value() {
    let base = enc(&realistic()).unwrap();
    let mut bytes = base.clone();
    for at in 0..base.len() {
        for value in 0..=u8::MAX {
            bytes[at] = value;
            decode_is_total_and_canonical(&bytes);
        }
        bytes[at] = base[at];
    }
}

//! SEM1 compositor store and event derivation host tests (U04 S2 remainder:
//! N-A2 at store level, N-A9).

use ui_core::semantics::store::*;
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

fn enc(nodes: &[Node]) -> Vec<u8> {
    let mut out = vec![0; MAX_SNAPSHOT_BYTES];
    let length = encode(nodes, SURFACE, &mut out).unwrap();
    out.truncate(length);
    out
}

struct Buffers {
    scratch: Vec<u8>,
    committed: Vec<u8>,
    summaries: Vec<Summary>,
}
impl Buffers {
    fn new() -> Self {
        Self {
            scratch: vec![0; MAX_SNAPSHOT_BYTES],
            committed: vec![0; MAX_SNAPSHOT_BYTES],
            summaries: vec![Summary::default(); MAX_NODES],
        }
    }
    fn tree(&mut self, surface: u32) -> SurfaceTree<'_> {
        SurfaceTree::new(
            surface,
            SURFACE,
            &mut self.scratch,
            &mut self.committed,
            &mut self.summaries,
        )
    }
}

/// Sends `body` as BEGIN, ordered CHUNKs and COMMIT.
fn send(
    tree: &mut SurfaceTree,
    generation: u64,
    body: &[u8],
    queue: &mut Queue,
) -> Result<(), Error> {
    tree.begin(generation, body.len() as u32)?;
    for (index, chunk) in body.chunks(CHUNK).enumerate() {
        tree.chunk(generation, (index * CHUNK) as u32, chunk)?;
    }
    let mut nodes = vec![Node::default(); MAX_NODES];
    tree.commit(generation, &mut nodes, queue)
}

fn drain(queue: &mut Queue) -> Vec<Event> {
    core::iter::from_fn(|| queue.pop()).collect()
}

fn window_with(children: &[Node<'static>]) -> Vec<Node<'static>> {
    let mut nodes = vec![node(1, 0, Role::Window)];
    nodes.extend_from_slice(children);
    nodes
}

#[test]
fn the_first_commit_reports_structure_and_focus() {
    let mut b = Buffers::new();
    let mut tree = b.tree(7);
    let mut queue = Queue::new(1);
    let mut button = node(2, 1, Role::Button);
    button.states = States::FOCUSED;
    let body = enc(&window_with(&[button]));
    send(&mut tree, 1, &body, &mut queue).unwrap();
    assert_eq!(tree.body(), &body[..]);
    assert_eq!(tree.generation(), 1);
    assert_eq!(
        drain(&mut queue),
        [
            Event::Structure {
                surface: 7,
                generation: 1
            },
            Event::Focus {
                surface: 7,
                node: 2
            }
        ]
    );
}

#[test]
fn value_state_and_focus_changes_are_derived_from_committed_trees() {
    let mut b = Buffers::new();
    let mut tree = b.tree(3);
    let mut queue = Queue::new(1);
    let mut field = node(2, 1, Role::TextField);
    field.value = Some("7");
    field.states = States::FOCUSED;
    let button = node(3, 1, Role::Button);
    send(
        &mut tree,
        1,
        &enc(&window_with(&[field, button])),
        &mut queue,
    )
    .unwrap();
    drain(&mut queue);

    field.value = Some("7/2");
    field.states = States::NONE;
    let mut pressed = button;
    pressed.states = States::FOCUSED;
    let next = enc(&window_with(&[field, pressed]));
    send(&mut tree, 2, &next, &mut queue).unwrap();
    let focused = States::FOCUSED.bits();
    assert_eq!(
        drain(&mut queue),
        [
            Event::State {
                surface: 3,
                node: 2,
                bits: focused
            },
            Event::Value {
                surface: 3,
                node: 2
            },
            Event::State {
                surface: 3,
                node: 3,
                bits: focused
            },
            Event::Focus {
                surface: 3,
                node: 3
            },
        ]
    );
    // An identical commit derives nothing.
    send(&mut tree, 3, &next, &mut queue).unwrap();
    assert!(queue.is_empty());
}

#[test]
fn a_live_node_announces_instead_of_a_value_change() {
    let mut b = Buffers::new();
    let mut tree = b.tree(1);
    let mut queue = Queue::new(1);
    let mut status = node(2, 1, Role::Status);
    status.live = Live::Polite;
    status.label = "Saving";
    send(&mut tree, 1, &enc(&window_with(&[status])), &mut queue).unwrap();
    drain(&mut queue);
    status.label = "Saved";
    send(&mut tree, 2, &enc(&window_with(&[status])), &mut queue).unwrap();
    assert_eq!(
        drain(&mut queue),
        [Event::Announcement {
            surface: 1,
            node: 2,
            politeness: Live::Polite
        }]
    );
}

#[test]
fn a_refused_commit_leaves_the_stored_tree_and_queue_untouched() {
    let mut b = Buffers::new();
    let mut tree = b.tree(1);
    let mut queue = Queue::new(1);
    let good = enc(&window_with(&[node(2, 1, Role::Button)]));
    send(&mut tree, 1, &good, &mut queue).unwrap();
    drain(&mut queue);

    // A body that assembles but does not decode: every node twice.
    let mut bad = good.clone();
    bad.extend_from_slice(&good[2..]);
    let count = u16::from_le_bytes([good[0], good[1]]) * 2;
    bad[..2].copy_from_slice(&count.to_le_bytes());
    assert!(send(&mut tree, 2, &bad, &mut queue).is_err());
    assert_eq!(tree.body(), &good[..]);
    assert_eq!(tree.generation(), 1);
    assert!(queue.is_empty());

    // A stale generation and an incomplete commit are refused the same way.
    assert_eq!(send(&mut tree, 1, &good, &mut queue), Err(Error::Stale));
    tree.begin(4, good.len() as u32).unwrap();
    let mut nodes = vec![Node::default(); MAX_NODES];
    assert_eq!(
        tree.commit(4, &mut nodes, &mut queue),
        Err(Error::Incomplete)
    );
    assert_eq!(tree.body(), &good[..]);
    assert!(queue.is_empty());

    // The next valid generation is still accepted.
    send(&mut tree, 5, &good, &mut queue).unwrap();
    assert_eq!(tree.generation(), 5);
}

#[test]
fn session_discard_clears_all_buffers_and_replaces_pending_announcements() {
    let mut a = Buffers::new();
    let mut b = Buffers::new();
    for buffers in [&mut a, &mut b] {
        // Even tails beyond the last snapshot may contain earlier session data.
        buffers.scratch.fill(0x55);
        buffers.committed.fill(0x55);
        buffers.summaries.last_mut().unwrap().text = 1;
    }
    let mut trees = [a.tree(1), b.tree(2)];
    let mut queue = Queue::new(1);
    let mut status = node(2, 1, Role::Status);
    status.live = Live::Polite;
    status.label = "Saving";
    let mut body = enc(&window_with(&[status]));
    for tree in &mut trees {
        send(tree, 1, &body, &mut queue).unwrap();
    }
    drain(&mut queue);
    status.label = "Saved";
    send(&mut trees[0], 2, &enc(&window_with(&[status])), &mut queue).unwrap();
    assert!(matches!(queue.pending(), [Event::Announcement { .. }]));
    body.push(0);
    assert_eq!(
        send(&mut trees[1], 2, &body, &mut queue),
        Err(Error::Trailing)
    );
    trees[0].begin(3, CHUNK as u32 + 1).unwrap();
    trees[0].chunk(3, 0, &[b'x'; CHUNK]).unwrap();

    discard_session(&mut trees, &mut queue, 2);
    assert_eq!(drain(&mut queue), [Event::Resync { epoch: 2 }]);
    for tree in &trees {
        assert!(tree.body().is_empty());
        assert_eq!(tree.generation(), 0);
    }
    assert_eq!(trees[1].begin(2, 1), Err(Error::Stale));
    for buffers in [a, b] {
        assert!(buffers.scratch.iter().all(|&byte| byte == 0));
        assert!(buffers.committed.iter().all(|&byte| byte == 0));
        assert!(buffers.summaries.iter().all(|s| *s == Summary::default()));
    }
}

#[test]
fn session_discard_retires_partial_uploads_and_requires_a_newer_snapshot() {
    let mut buffers = Buffers::new();
    let mut trees = [buffers.tree(7)];
    let mut queue = Queue::new(1);
    let body = enc(&window_with(&[]));
    send(&mut trees[0], 1, &body, &mut queue).unwrap();
    trees[0].begin(4, CHUNK as u32 + 1).unwrap();
    trees[0].chunk(4, 0, &[1; CHUNK]).unwrap();
    discard_session(&mut trees, &mut queue, 2);
    let tree = &mut trees[0];
    assert_eq!(tree.chunk(4, CHUNK as u32, &[1]), Err(Error::Sequence));
    assert_eq!(tree.commit(4, &mut [], &mut queue), Err(Error::Sequence));
    for generation in 1..=4 {
        assert_eq!(tree.begin(generation, 1), Err(Error::Stale));
    }
    assert_eq!(drain(&mut queue), [Event::Resync { epoch: 2 }]);
    send(tree, 5, &body, &mut queue).unwrap();
    assert_eq!(tree.body(), body);
    assert_eq!(
        drain(&mut queue),
        [Event::Structure {
            surface: 7,
            generation: 5
        }]
    );
}

#[test]
fn a_flood_from_one_surface_coalesces_and_leaves_other_surfaces_intact() {
    let mut first = Buffers::new();
    let mut second = Buffers::new();
    let mut flooding = first.tree(1);
    let mut quiet = second.tree(2);
    let mut queue = Queue::new(9);
    let quiet_body = enc(&window_with(&[node(2, 1, Role::Button)]));
    send(&mut quiet, 1, &quiet_body, &mut queue).unwrap();
    drain(&mut queue);

    // Many updates of one node coalesce to one event per kind.
    let mut field = node(2, 1, Role::TextField);
    for (index, value) in ["1", "12", "123", "1234"].into_iter().enumerate() {
        field.value = Some(value);
        let body = enc(&window_with(&[field]));
        send(&mut flooding, index as u64 + 1, &body, &mut queue).unwrap();
    }
    assert_eq!(
        queue.pending(),
        [
            Event::Structure {
                surface: 1,
                generation: 1
            },
            Event::Value {
                surface: 1,
                node: 2
            }
        ]
    );

    // More distinct changes than the queue holds collapse to one Resync.
    let names: Vec<String> = (0..QUEUE + 8).map(|i| format!("n{i}")).collect();
    let mut nodes = window_with(&[]);
    nodes.extend((0..names.len()).map(|i| node(i as u32 + 2, 1, Role::Button)));
    send(&mut flooding, 10, &enc(&nodes), &mut queue).unwrap();
    for (n, name) in nodes[1..].iter_mut().zip(&names) {
        n.label = name;
    }
    send(&mut flooding, 11, &enc(&nodes), &mut queue).unwrap();
    assert_eq!(queue.pending(), [Event::Resync { epoch: 9 }]);
    assert_eq!(quiet.body(), &quiet_body[..]);
}

#[test]
fn queue_coalescing_rules() {
    let mut q = Queue::new(4);
    q.push(Event::Focus {
        surface: 1,
        node: 2,
    });
    q.push(Event::State {
        surface: 1,
        node: 2,
        bits: 1,
    });
    q.push(Event::State {
        surface: 1,
        node: 2,
        bits: 4,
    });
    q.push(Event::Window { surface: 1 });
    q.push(Event::Window { surface: 1 });
    q.push(Event::Focus {
        surface: 1,
        node: 3,
    });
    q.push(Event::Announcement {
        surface: 1,
        node: 5,
        politeness: Live::Polite,
    });
    q.push(Event::Announcement {
        surface: 1,
        node: 6,
        politeness: Live::Assertive,
    });
    assert_eq!(
        q.pending(),
        [
            Event::State {
                surface: 1,
                node: 2,
                bits: 5
            },
            Event::Window { surface: 1 },
            Event::Focus {
                surface: 1,
                node: 3
            },
            Event::Announcement {
                surface: 1,
                node: 6,
                politeness: Live::Assertive
            },
        ]
    );
    q.set_epoch(5);
    q.push(Event::Value {
        surface: 1,
        node: 2,
    });
    assert_eq!(q.pending(), [Event::Resync { epoch: 5 }]);
    assert_eq!(q.pop(), Some(Event::Resync { epoch: 5 }));
    q.push(Event::Value {
        surface: 1,
        node: 2,
    });
    assert_eq!(
        q.pending(),
        [Event::Value {
            surface: 1,
            node: 2
        }]
    );
}

#[test]
fn losing_focus_an_empty_value_and_a_reverted_state_are_reported_exactly() {
    let mut b = Buffers::new();
    let mut tree = b.tree(4);
    let mut queue = Queue::new(1);
    let mut field = node(2, 1, Role::TextField);
    field.states = States::FOCUSED;
    send(&mut tree, 1, &enc(&window_with(&[field])), &mut queue).unwrap();
    drain(&mut queue);

    // Focus cleared and a value appears that is empty: both are reported.
    field.states = States::NONE;
    field.value = Some("");
    send(&mut tree, 2, &enc(&window_with(&[field])), &mut queue).unwrap();
    assert_eq!(
        drain(&mut queue),
        [
            Event::State {
                surface: 4,
                node: 2,
                bits: States::FOCUSED.bits()
            },
            Event::Value {
                surface: 4,
                node: 2
            },
            Event::Focus {
                surface: 4,
                node: 0
            },
        ]
    );

    // A bit toggled and toggled back before the broker drains is no change.
    field.states = States::FOCUSED;
    send(&mut tree, 3, &enc(&window_with(&[field])), &mut queue).unwrap();
    field.states = States::NONE;
    send(&mut tree, 4, &enc(&window_with(&[field])), &mut queue).unwrap();
    assert!(!queue
        .pending()
        .iter()
        .any(|e| matches!(e, Event::State { .. })));
}

#[test]
fn a_moved_node_reports_structure_and_a_renamed_node_reports_value() {
    let mut b = Buffers::new();
    let mut tree = b.tree(5);
    let mut queue = Queue::new(1);
    let group = node(2, 1, Role::Group);
    let item = node(3, 1, Role::Button);
    send(&mut tree, 1, &enc(&window_with(&[group, item])), &mut queue).unwrap();
    drain(&mut queue);
    let moved = node(3, 2, Role::Button);
    send(
        &mut tree,
        2,
        &enc(&window_with(&[group, moved])),
        &mut queue,
    )
    .unwrap();
    assert_eq!(
        drain(&mut queue),
        [Event::Structure {
            surface: 5,
            generation: 2
        }]
    );
    let mut renamed = moved;
    renamed.label = "y";
    send(
        &mut tree,
        3,
        &enc(&window_with(&[group, renamed])),
        &mut queue,
    )
    .unwrap();
    assert_eq!(
        drain(&mut queue),
        [Event::Value {
            surface: 5,
            node: 3
        }]
    );
}

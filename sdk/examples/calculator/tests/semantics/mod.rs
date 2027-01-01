//! The SEM1 tree of the window against what the same window draws and answers.
use nieuw_os_calculator::{
    model::{Model, LABELS},
    render::{
        sem1::{self, sem1_nodes},
        Layout, Viewport,
    },
};
use nieuw_os_graphics::{probe::Drawn, text::labels::UI};
use ui_core::semantics::{decode, encode, Node, Role, States, MAX_SNAPSHOT_BYTES};

/// The tree of this window, as the other side of a channel reads it.
pub fn tree<T>(model: &Model, view: Viewport, read: impl FnOnce(&[Node]) -> T) -> T {
    let size = (view.width(), view.height());
    let mut text = [0; sem1::TEXT_BYTES];
    let mut nodes = [Node::default(); sem1::NODES];
    let count = sem1_nodes(model, view, &mut text, &mut nodes).unwrap();
    let mut bytes = vec![0; MAX_SNAPSHOT_BYTES];
    let length = encode(&nodes[..count], size, &mut bytes).unwrap();
    let mut received = [Node::default(); sem1::NODES];
    let count = decode(&bytes[..length], size, &mut received).unwrap();
    read(&received[..count])
}

/// Each drawn text is in a node that stands where the text does, each control is where
/// a click finds it, and no control is there that is not drawn.
pub fn matches_the_window(model: &Model, view: Viewport, drawn: &[Drawn]) {
    let scale = view.text_scale();
    let inside = |n: &Node, t: &Drawn| {
        let (b, ink) = (n.bounds, t.ink);
        // A mark on a capital of the status stands above its line.
        let mark = u32::from(n.id == sem1::STATUS) * scale;
        ink.x >= b.x as i32
            && ink.y + mark as i32 >= b.y as i32
            && ink.x + ink.width as i32 <= (b.x + b.width) as i32
            && ink.y + ink.height as i32 <= (b.y + b.height) as i32
    };
    tree(model, view, |nodes| {
        for t in drawn {
            // Shorter forms of words that the tree has in full, and the zero that
            // stands for no expression.
            let short = |n: &Node| match n.id {
                sem1::EXPRESSION => n.value == Some("") && t.text == "0",
                sem1::MEMORY => t.text == "M",
                // Keys show a sign and say a word.
                id if (sem1::KEY..sem1::HISTORY).contains(&id) => {
                    t.text
                        == match (id - sem1::KEY) as usize {
                            3 => "÷",
                            8 => "×",
                            9 => UI.delete(),
                            index => LABELS[index],
                        }
                }
                id if (sem1::STORE + 1..sem1::STORE + 4).contains(&id) => {
                    t.text == ["M+", "M-", "MC"][(id - sem1::STORE - 1) as usize]
                }
                _ => n.role == Role::ListItem && t.text == "...",
            };
            let says = |n: &Node| {
                let words = [Some(n.label), n.description, n.value];
                words.iter().flatten().any(|words| words.contains(&t.text))
            };
            assert!(
                nodes.iter().any(|n| inside(n, t) && (says(n) || short(n))),
                "{:?} at {:?} is not in {nodes:#?}",
                t.text,
                t.ink
            );
        }
        let layout = Layout::new(view);
        let controls = nodes
            .iter()
            .filter(|n| matches!(n.role, Role::Button | Role::ListItem));
        for n in controls.clone() {
            // The key that deletes can have a symbol.
            let drawn = drawn.iter().any(|t| inside(n, t));
            assert!(drawn || n.id == sem1::KEY + 9, "{n:?}");
            let (x, y) = (
                (n.bounds.x + n.bounds.width / 2) / scale,
                (n.bounds.y + n.bounds.height / 2) / scale,
            );
            let key = (layout.hit(x, y)).map(|key| sem1::KEY + key as u32);
            let bar = layout.bar_hit(x, y).map(|button| {
                if button == LABELS.len() {
                    sem1::HISTORY
                } else {
                    sem1::MEMORY
                }
            });
            let row = (0..16).find(|&row| layout.history_action(model, row).contains(x, y));
            let row = row.map(|row| {
                let rows = match (model.memory_open(), model.clearing_history()) {
                    (true, _) => model.memory_count(),
                    (_, true) => 0,
                    _ => model.recent_count(),
                };
                match row.checked_sub(rows) {
                    None if model.memory_open() => sem1::VALUE + row as u32,
                    None => sem1::CALCULATION + row as u32,
                    Some(button) if model.memory_open() => {
                        let last = if rows == 0 { 3 } else { 4 };
                        if button == last {
                            sem1::CLOSE
                        } else {
                            sem1::STORE + button as u32
                        }
                    }
                    Some(0) if rows != 0 || model.clearing_history() => sem1::CLEAR,
                    Some(_) => sem1::CLOSE,
                }
            });
            let found = [key, bar, row];
            assert!(found.contains(&Some(n.id)), "{found:?} {n:?}");
        }
        // No panel: all keys and both bars. An open one has at least its Close.
        let keys = controls.clone().filter(|n| n.parent == sem1::ROOT).count();
        let panel = nodes.iter().any(|n| n.id == sem1::PANEL);
        assert_eq!(panel, controls.clone().any(|n| n.id == sem1::CLOSE));
        assert!(keys == LABELS.len() + 2 || keys == 0 && panel);
        let focused = nodes.iter().filter(|n| n.states.contains(States::FOCUSED));
        assert_eq!(focused.count(), usize::from(model.active()));
    });
}

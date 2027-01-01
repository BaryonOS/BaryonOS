//! SEM1 tree of the window (U04 slice S2), from the same state and layout that
//! [`render_tile`](super::render_tile) draws, in the form of `ui/native/src/sem1.rs`.
//!
//! Pure data: this publishes nothing and grants nothing; the channel to assistive
//! technology is slice S3. Invariants:
//! - Ids are fixed per element, and for a row of a list per place in it.
//! - No node advertises an action: there is no way yet that checks and applies one.
//! - Nothing is allocated. The caller gives the room for the nodes and for composed
//!   texts, and too little of it is refused.
//! - Words that a small window leaves out, or cuts off, are here in full.
//! - Only what the window shows is here: an open panel hides the keys, or stands beside
//!   them in a wide window. Without a drawn focus no node has it.
use super::{key_label, panel_label, Layout, Rect, Viewport, TAB_POSITION};
use crate::{
    exact::Answer,
    model::{Model, Notice, HISTORY_BUTTON, LABELS, MEMORY_BUTTON},
};
use core::fmt::{self, Write};
use nieuw_os_graphics::{text::labels::UI, Scale};
use ui_core::semantics::{self as sem, Error, Live, Node, Role, States};

const fn tag(kind: u32, payload: u32) -> u32 {
    kind << 24 | payload
}
pub const ROOT: u32 = tag(1, 0);
pub const EXPRESSION: u32 = tag(2, 0);
pub const RESULT: u32 = tag(3, 0);
/// A reason, a confirmation or a hint.
pub const STATUS: u32 = tag(4, 0);
/// Add the number of the key in [`LABELS`].
pub const KEY: u32 = tag(5, 0);
/// The buttons that open the history and the memory.
pub const HISTORY: u32 = tag(6, 0);
pub const MEMORY: u32 = tag(6, 1);
/// The open history or memory, and the question before the history is cleared.
pub const PANEL: u32 = tag(7, 0);
pub const EMPTY: u32 = tag(7, 1);
pub const LIST: u32 = tag(7, 2);
/// Add the place in the list, the newest first.
pub const CALCULATION: u32 = tag(8, 0);
pub const VALUE: u32 = tag(9, 0);
pub const CLOSE: u32 = tag(10, 0);
pub const CLEAR: u32 = tag(10, 1);
/// Store; M+, M- and MC follow.
pub const STORE: u32 = tag(10, 2);

/// The word for a key that shows a sign or a short form.
fn spoken(label: &'static str) -> &'static str {
    match label {
        "C" => UI.calculator_key_clear(),
        "÷" => UI.calculator_key_divide(),
        "×" => UI.calculator_key_times(),
        "-" => UI.calculator_key_minus(),
        "+" => UI.calculator_key_plus(),
        "=" => UI.calculator_key_equals(),
        "," => UI.calculator_key_comma(),
        "(" => UI.calculator_key_bracket_open(),
        ")" => UI.calculator_key_bracket_close(),
        "M+" => UI.calculator_key_memory_add(),
        "M-" => UI.calculator_key_memory_subtract(),
        "MC" => UI.calculator_key_memory_clear(),
        _ => label,
    }
}

/// Enough room for every window: all keys beside a full memory, and a fraction.
pub const NODES: usize = 48;
pub const TEXT_BYTES: usize = 512;

/// Composes texts one after another in the room of the caller.
struct Pen<'n> {
    free: &'n mut [u8],
    used: usize,
}
impl Write for Pen<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.used + text.len();
        let room = self.free.get_mut(self.used..end).ok_or(fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.used = end;
        Ok(())
    }
}
impl<'n> Pen<'n> {
    fn text(&mut self, text: fmt::Arguments<'_>) -> Result<&'n str, Error> {
        self.used = 0;
        self.write_fmt(text).map_err(|_| Error::Buffer)?;
        let (text, free) = core::mem::take(&mut self.free).split_at_mut(self.used);
        self.free = free;
        core::str::from_utf8(text).map_err(|_| Error::Utf8)
    }
    /// A value as the lists and the two bars show it.
    fn value(&mut self, answer: Answer) -> Result<&'n str, Error> {
        let mark = if answer.rounded { "~" } else { "" };
        self.text(format_args!("{mark}{}", answer.value.format().as_str()))
    }
}

fn flag(on: bool, state: States) -> States {
    if on {
        state
    } else {
        States::NONE
    }
}

struct Out<'o, 'n> {
    nodes: &'o mut [Node<'n>],
    count: usize,
    pen: Pen<'n>,
    scale: Scale,
}
impl<'n> Out<'_, 'n> {
    fn push(&mut self, node: Node<'n>, bounds: Rect) -> Result<(), Error> {
        let slot = self.nodes.get_mut(self.count).ok_or(Error::Capacity)?;
        let r = bounds.physical(self.scale);
        *slot = Node {
            bounds: sem::Rect {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
            },
            ..node
        };
        self.count += 1;
        Ok(())
    }
}

/// The nodes of this window, validated against it. `text` keeps the composed texts;
/// [`TEXT_BYTES`] and [`NODES`] always suffice.
pub fn sem1_nodes<'n>(
    model: &'n Model,
    view: Viewport,
    text: &'n mut [u8],
    out: &mut [Node<'n>],
) -> Result<usize, Error> {
    let surface = (view.width(), view.height());
    let layout = Layout::new(view);
    let mut out = Out {
        nodes: out,
        count: 0,
        pen: Pen {
            free: text,
            used: 0,
        },
        scale: view.scale,
    };
    out.push(
        Node {
            id: ROOT,
            role: Role::Window,
            states: States::ENABLED,
            label: UI.calculator(),
            ..Node::default()
        },
        Rect::default(),
    )?;
    // The whole surface, also the pixels after the last whole logical one.
    (out.nodes[0].bounds.width, out.nodes[0].bounds.height) = surface;
    let split = layout.split(model);
    if model.history_focus().is_none() || split {
        calculator(model, layout, &mut out)?;
    }
    if model.history_focus().is_some() || (split && model.panel_visible()) {
        let height = view.height / view.scale;
        panel(model, layout, height, &mut out)?;
    }
    let count = out.count;
    sem::validate(&out.nodes[..count], surface)?;
    Ok(count)
}

fn calculator<'n>(model: &'n Model, layout: Layout, out: &mut Out<'_, 'n>) -> Result<(), Error> {
    let focused = |place: usize| {
        let here = model.history_focus().is_none() && model.active() && model.focus() == place;
        flag(here, States::FOCUSED)
    };
    let (notice, status) = (model.notice(), model.status());
    let warns = !matches!(notice, Notice::None | Notice::ClipboardCopied);
    let selection = model.selection();
    out.push(
        Node {
            id: EXPRESSION,
            parent: ROOT,
            role: Role::TextField,
            states: States::ENABLED
                | focused(0)
                | flag(matches!(notice, Notice::Arithmetic(_)), States::INVALID),
            label: UI.calculator_expression(),
            value: Some(model.expression()),
            selection: Some((selection.start as u32, selection.end as u32)),
            described_by: warns.then_some(STATUS),
            ..Node::default()
        },
        layout.expression,
    )?;
    if let Some(answer) = model.answer() {
        let value = answer.value.format();
        let (value, mark) = (value.as_str(), if answer.rounded { "~ " } else { "" });
        let value = match answer.fraction {
            Some((n, d)) => {
                let (n, d) = (n.format(), d.format());
                let (n, d) = (n.as_str(), d.as_str());
                out.pen.text(format_args!("= {n}/{d} {mark}{value}"))?
            }
            None => out.pen.text(format_args!("{mark}{value}"))?,
        };
        let current = model.current();
        out.push(
            Node {
                id: RESULT,
                parent: ROOT,
                role: Role::Status,
                states: flag(model.result_selected(), States::SELECTED),
                label: UI.calculator_result(),
                value: Some(value),
                description: (!current).then(|| UI.previous_result()),
                // Another expression makes this an old result, which is no news.
                live: if current { Live::Polite } else { Live::Off },
                ..Node::default()
            },
            layout.result_bounds(out.scale),
        )?;
    }
    if !status.is_empty() {
        let (role, live) = match notice {
            Notice::None => (Role::Text, Live::Off),
            Notice::ClipboardCopied => (Role::Status, Live::Polite),
            _ => (Role::Alert, Live::Assertive),
        };
        out.push(
            Node {
                id: STATUS,
                parent: ROOT,
                role,
                label: status,
                live,
                ..Node::default()
            },
            layout.status_bounds(out.scale),
        )?;
    }
    // In the order in which the keys stand and Tab visits them.
    for place in 1..=LABELS.len() {
        let index = TAB_POSITION.iter().position(|&at| at == place);
        let index = index.ok_or(Error::Position)? - 1;
        out.push(
            Node {
                id: KEY + index as u32,
                parent: ROOT,
                role: Role::Button,
                states: States::ENABLED | focused(index + 1),
                label: if index == 9 {
                    UI.fs_delete()
                } else {
                    spoken(key_label(index))
                },
                ..Node::default()
            },
            layout.button(index),
        )?;
    }
    let shown = layout.split(model) && model.panel_visible();
    let newest = match model.calculation(0) {
        Some((_, answer)) => out.pen.value(answer)?,
        None => UI.calculator_history_empty(),
    };
    let history = Node {
        id: HISTORY,
        label: UI.editor_history(),
        // The key that opens it, as the bar shows it.
        description: Some("(H)"),
        value: Some(newest),
        ..Node::default()
    };
    let memory = Node {
        id: MEMORY,
        label: UI.calculator_memory(),
        value: match model.memory_value(0) {
            Some(answer) => Some(out.pen.value(answer)?),
            None => None,
        },
        ..Node::default()
    };
    for (node, button, bounds) in [
        (history, HISTORY_BUTTON, layout.history_button()),
        (memory, MEMORY_BUTTON, layout.memory_button()),
    ] {
        let open = shown && model.memory_open() == (button == MEMORY_BUTTON);
        out.push(
            Node {
                parent: ROOT,
                role: Role::Button,
                states: States::ENABLED
                    | focused(button + 1)
                    | if open {
                        States::EXPANDED
                    } else {
                        States::COLLAPSED
                    },
                ..node
            },
            bounds,
        )?;
    }
    Ok(())
}

fn panel<'n>(
    model: &'n Model,
    layout: Layout,
    height: u32,
    out: &mut Out<'_, 'n>,
) -> Result<(), Error> {
    let column = layout.panel_layout(model);
    let bounds = Rect {
        x: column.x,
        y: 0,
        width: column.width,
        height,
    };
    let (memory, asks) = (model.memory_open(), model.clearing_history());
    let title = if memory {
        UI.calculator_memory()
    } else {
        UI.editor_history()
    };
    out.push(
        Node {
            id: PANEL,
            parent: ROOT,
            role: if asks {
                Role::AlertDialog
            } else {
                Role::Region
            },
            states: States::ENABLED | flag(asks, States::MODAL),
            label: title,
            description: asks.then(|| UI.sheets_no_undo()),
            ..Node::default()
        },
        bounds,
    )?;
    let rows = if asks { 0 } else { model.panel_rows() };
    if rows != 0 {
        let (first, last) = (
            layout.history_action(model, 0),
            layout.history_action(model, rows - 1),
        );
        out.push(
            Node {
                id: LIST,
                parent: PANEL,
                role: Role::List,
                states: States::ENABLED,
                label: title,
                ..Node::default()
            },
            Rect {
                height: last.y + last.height - first.y,
                ..first
            },
        )?;
    } else if !asks {
        out.push(
            Node {
                id: EMPTY,
                parent: PANEL,
                role: Role::Text,
                label: if memory {
                    UI.calculator_memory_empty()
                } else {
                    UI.calculator_history_empty()
                },
                description: Some(UI.calculator_history_session()),
                ..Node::default()
            },
            bounds,
        )?;
    }
    for id in 0..model.history_actions() {
        let focused = flag(
            model.active() && model.history_focus() == Some(id),
            States::FOCUSED,
        );
        let mut node = Node {
            states: States::ENABLED | focused,
            ..Node::default()
        };
        if id < rows {
            let row = if memory {
                model.memory_value(id).map(|answer| (None, answer))
            } else {
                let row = model.calculation(id);
                row.map(|(formula, answer)| (Some(formula), answer))
            };
            let (formula, answer) = row.ok_or(Error::Position)?;
            node.id = if memory { VALUE } else { CALCULATION } + id as u32;
            (node.parent, node.role) = (LIST, Role::ListItem);
            node.label = out.pen.value(answer)?;
            node.description = formula;
            node.position = Some((id as u32, rows as u32));
        } else {
            node.id = if id + 1 == model.history_actions() {
                CLOSE
            } else if memory {
                STORE + (id - rows) as u32
            } else {
                CLEAR
            };
            (node.parent, node.role) = (PANEL, Role::Button);
            node.label = spoken(panel_label(model, id));
        }
        out.push(node, layout.history_action(model, id))?;
    }
    Ok(())
}

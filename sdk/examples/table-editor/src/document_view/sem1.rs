//! SEM1 tree of the window (U04 slice S2), from the same state that [`View::tile`]
//! draws, in the form of `ui/native/src/sem1.rs` and the shell.
//!
//! Pure data: this publishes nothing and grants nothing; the channel to assistive
//! technology is slice S3. Invariants:
//! - Ids are fixed per element, and for a cell per place in the table.
//! - No node advertises an action: there is no way yet that checks and applies one.
//! - Nothing is allocated. The caller gives the room for the nodes and for composed
//!   texts, and too little of it is refused, except that the grid then has fewer rows.
//! - Words that a low window leaves out, or cuts off, are here in full.
//! - Rectangles come from the drawing code; one outside the window is refused. A line
//!   of a question has the rectangle of the whole question.
use super::{choice, symbol, View};
use crate::{
    document::{Action, Ask},
    render::{Frame, MARK},
    review_view::{sizes, Panel},
};
use core::fmt::{self, Display, Write};
use nieuw_os_graphics::{icon::orbital::Symbol, text::labels::UI, tokens::component::window, Rect};
use nieuw_os_spreadsheet::Address;
use ui_core::semantics::{self as sem, Error, Live, Node, Role, States, MAX_LABEL, MAX_NODES};

const fn tag(kind: u32, payload: u32) -> u32 {
    kind << 24 | payload
}
pub const ROOT: u32 = tag(1, 0);
/// The name of the file and what the title says about it.
pub const NAME: u32 = tag(2, 0);
pub const NOTICE: u32 = tag(3, 0);
pub const FIND: u32 = tag(4, 0);
/// Add the action.
pub const PIN: u32 = tag(5, 0);
pub const ACTION: u32 = tag(6, 0);
/// The line above the grid: the text of the cell, and a warning or a reason.
pub const EDIT: u32 = tag(7, 0);
pub const REASON: u32 = tag(8, 0);
/// The formula that Sheets offers, and its two choices.
pub const GAP: u32 = tag(9, 0);
pub const USE_GAP: u32 = tag(9, 1);
pub const LEAVE_GAP: u32 = tag(9, 2);
/// The menu or a question.
pub const DIALOG: u32 = tag(10, 0);
pub const WARNING: u32 = tag(10, 1);
/// What the choice that replaces cells does, and what saving the own table does.
pub const REPLACES: u32 = tag(10, 2);
pub const SAVES: u32 = tag(10, 3);
/// The number of rows; that of columns follows.
pub const SIZES: u32 = tag(10, 4);
pub const FIELD: u32 = tag(10, 6);
/// What was found; a second line follows.
pub const ANSWER: u32 = tag(10, 7);
pub const CHANGES: u32 = tag(11, 0);
/// Add the place in the list.
pub const CHANGE: u32 = tag(12, 0);
pub const GRID: u32 = tag(13, 0);
/// Add the row, from 0.
pub const ROW: u32 = tag(14, 0);
/// Add 256 times the row and the column, from 0.
pub const CELL: u32 = tag(15, 0);

/// Enough room for the composed texts of every window: 38 changes of two whole cells,
/// or the addresses and cut results of [`MAX_NODES`] cells.
pub const TEXT_BYTES: usize = 32 * 1024;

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
}

/// `words` with the values in the places of `{now}` and `{new}`.
struct Outcome<'a> {
    words: &'a str,
    now: &'a str,
    new: &'a str,
}
impl Display for Outcome<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = self.words;
        while let Some((before, after)) = rest.split_once('{') {
            let (name, after) = after.split_once('}').ok_or(fmt::Error)?;
            f.write_str(before)?;
            f.write_str(if name == "now" { self.now } else { self.new })?;
            rest = after;
        }
        f.write_str(rest)
    }
}

/// A label, and as its description what does not fit in a label.
fn parts(text: &str) -> (&str, Option<&str>) {
    if text.len() <= MAX_LABEL {
        return (text, None);
    }
    let mut end = MAX_LABEL;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = text[..end].rfind(' ').unwrap_or(end);
    (&text[..end], Some(text[end..].trim_start()))
}

fn rect(r: Rect) -> Result<sem::Rect, Error> {
    Ok(sem::Rect {
        x: u32::try_from(r.x).map_err(|_| Error::Bounds)?,
        y: u32::try_from(r.y).map_err(|_| Error::Bounds)?,
        width: r.width,
        height: r.height,
    })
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
}
impl<'n> Out<'_, 'n> {
    fn push(&mut self, node: Node<'n>) -> Result<(), Error> {
        let slot = self.nodes.get_mut(self.count).ok_or(Error::Capacity)?;
        *slot = node;
        self.count += 1;
        Ok(())
    }
    fn text(&mut self, id: u32, parent: u32, text: &'n str, bounds: Rect) -> Result<(), Error> {
        let (label, description) = parts(text);
        self.push(Node {
            id,
            parent,
            role: Role::Text,
            label,
            description,
            bounds: rect(bounds)?,
            ..Node::default()
        })
    }
    /// Words that are read out when they appear: at once if they warn.
    fn news(
        &mut self,
        (id, parent): (u32, u32),
        text: &'n str,
        warns: bool,
        bounds: Rect,
    ) -> Result<(), Error> {
        self.text(id, parent, text, bounds)?;
        let node = &mut self.nodes[self.count - 1];
        (node.role, node.live) = if warns {
            (Role::Alert, Live::Assertive)
        } else {
            (Role::Status, Live::Polite)
        };
        Ok(())
    }
}

impl View<'_> {
    /// The nodes of this window, validated against it. `text` keeps the composed texts;
    /// [`TEXT_BYTES`] always suffices. With fewer than [`MAX_NODES`] in `out`, or more
    /// cells in view than fit, the grid has the first row and the rows around the cursor.
    pub fn sem1_nodes<'n>(
        &'n self,
        text: &'n mut [u8],
        out: &mut [Node<'n>],
    ) -> Result<usize, Error> {
        let room = out.len().min(MAX_NODES);
        let mut out = Out {
            nodes: &mut out[..room],
            count: 0,
            pen: Pen {
                free: text,
                used: 0,
            },
        };
        let whole = Rect::new(0, 0, self.surface.0, self.surface.1);
        // A table without rows, or no table, has no cell for the keyboard.
        let cell = self
            .cells
            .as_ref()
            .is_some_and(|frame| frame.cells().next().is_some());
        out.push(Node {
            id: ROOT,
            role: Role::Window,
            states: States::ENABLED | flag(self.ask.is_none() && !cell, States::FOCUSED),
            label: UI.sheets(),
            bounds: rect(whole)?,
            ..Node::default()
        })?;
        self.title(&mut out)?;
        if let Some(frame) = &self.cells {
            self.line(frame, &mut out)?;
        }
        if let Some(ask) = self.ask {
            self.dialog(ask, &mut out)?;
        }
        self.choices(&mut out)?;
        if let Some(frame) = &self.cells {
            self.grid(frame, &mut out)?;
        }
        let count = out.count;
        sem::validate(&out.nodes[..count], self.surface)?;
        Ok(count)
    }

    fn title<'n>(&'n self, out: &mut Out<'_, 'n>) -> Result<(), Error> {
        let start = window::BAR_INSET_START;
        let width = self.title_end().saturating_sub(start);
        let bounds = self.physical(start, 0, width, window::BAR_HEIGHT);
        out.push(Node {
            id: NAME,
            parent: ROOT,
            role: Role::Heading,
            label: self.name,
            bounds: rect(bounds)?,
            level: Some(1),
            ..Node::default()
        })?;
        if let Some(words) = self.title_notice() {
            let warns = self.notice.is_some_and(|n| symbol(n) == Symbol::Warning);
            out.news((NOTICE, ROOT), words, warns, bounds)?;
            // These questions have their own words for the same thing.
            if matches!(self.ask, Some(Ask::Close | Ask::Conflict)) {
                out.nodes[out.count - 1].live = Live::Off;
            }
        }
        if let Some(bounds) = self.find {
            out.push(Node {
                id: FIND,
                parent: ROOT,
                role: Role::Button,
                states: States::ENABLED,
                label: UI.search(),
                bounds: rect(bounds)?,
                ..Node::default()
            })?;
        }
        for &(action, bounds, enabled) in self.pins.iter().flatten() {
            out.push(Node {
                id: PIN + action as u32,
                parent: ROOT,
                role: Role::Button,
                states: flag(enabled, States::ENABLED),
                label: choice(action, None, &UI).1,
                description: self.why_not(action),
                bounds: rect(bounds)?,
                ..Node::default()
            })?;
        }
        Ok(())
    }

    /// The line above the grid, with the formula that Sheets offers.
    fn line<'n>(&'n self, frame: &'n Frame<'_>, out: &mut Out<'_, 'n>) -> Result<(), Error> {
        let bar = window::BAR_HEIGHT * self.scale;
        let bounds = Rect::new(0, bar as i32, self.surface.0, frame.line);
        let (editor, status) = (frame.editor, &frame.status);
        let reason = status.reason.as_str();
        if !reason.is_empty() {
            out.news((REASON, ROOT), reason, status.warning, bounds)?;
        }
        let (row, column) = editor.cursor();
        if let Some(text) = editor.draft().or_else(|| editor.table().cell(row, column)) {
            let draft = editor.draft().is_some();
            let caret = editor.draft_caret() as u32;
            let at = Address::new(column, row + 1).ok_or(Error::Id)?;
            let label = out.pen.text(format_args!("{at}"))?;
            out.push(Node {
                id: EDIT,
                parent: ROOT,
                role: Role::TextField,
                states: States::ENABLED
                    | flag(draft && self.ask.is_none(), States::FOCUSED)
                    | flag(self.read_only, States::READ_ONLY)
                    | flag(draft && editor.refusal().is_some(), States::INVALID),
                label,
                description: status.reading.as_ref().map(|line| line.as_str()),
                value: Some(text),
                bounds: rect(bounds)?,
                selection: draft.then_some((caret, caret)),
                described_by: (!reason.is_empty()).then_some(REASON),
                ..Node::default()
            })?;
        }
        if let Some(gap) = &self.gap {
            out.news((GAP, ROOT), gap.result.as_str(), false, bounds)?;
            for (id, label, mut bounds) in [
                (USE_GAP, UI.sheet_use(), gap.buttons[0]),
                (LEAVE_GAP, UI.sheet_leave(), gap.buttons[1]),
            ] {
                bounds.y += bar as i32;
                out.push(Node {
                    id,
                    parent: ROOT,
                    role: Role::Button,
                    states: States::ENABLED,
                    label,
                    bounds: rect(bounds)?,
                    described_by: Some(GAP),
                    ..Node::default()
                })?;
            }
        }
        Ok(())
    }

    fn dialog<'n>(&'n self, ask: Ask, out: &mut Out<'_, 'n>) -> Result<(), Error> {
        let bounds = match (&self.review, ask) {
            (Some(panel), _) => panel.bounds(),
            (_, Ask::Menu) => {
                let (x, y, width, height, _) = self.menu();
                self.physical(x, y, width, height)
            }
            _ => {
                let (x, y, width, height, ..) = self.panel();
                self.physical(x, y, width, height)
            }
        };
        let mut dialog = Node {
            id: DIALOG,
            parent: ROOT,
            role: Role::Dialog,
            states: States::ENABLED | States::MODAL,
            bounds: rect(bounds)?,
            ..Node::default()
        };
        match ask {
            Ask::Menu => dialog.label = UI.menu(),
            Ask::Find => dialog.label = UI.search(),
            Ask::Target => dialog.label = UI.sheet_target(),
            Ask::Close => {
                let (heading, body) = self.closing();
                (dialog.label, dialog.description) = (heading, Some(body));
            }
            Ask::Conflict => {
                let words = self.review.as_ref().map_or([""; 5], |panel| panel.words);
                dialog.label = words[0];
                dialog.described_by = [(words[1], WARNING), (words[3], REPLACES)]
                    .into_iter()
                    .find_map(|(text, id)| (!text.is_empty()).then_some(id));
            }
        }
        out.push(dialog)?;
        let field = |label, value| -> Result<Node<'n>, Error> {
            Ok(Node {
                id: FIELD,
                parent: DIALOG,
                role: Role::TextField,
                states: States::ENABLED,
                label,
                value: Some(value),
                bounds: rect(bounds)?,
                ..Node::default()
            })
        };
        if let Some((query, result)) = self.search {
            out.push(field(UI.search(), query)?)?;
            let found = result.map_or(UI.fs_no_matches(), |action| {
                choice(action, Some(Ask::Menu), &UI).1
            });
            out.news((ANSWER, DIALOG), found, false, bounds)?;
            out.nodes[out.count - 1].description = result.and_then(|action| self.why_not(action));
        }
        if ask == Ask::Target {
            let lines = self.target.as_ref();
            if let Some((at, input)) = lines.and_then(|l| l[0].as_str().split_once(": ")) {
                out.push(field(at, input)?)?;
            }
            for (id, line) in (ANSWER..).zip(lines.iter().flat_map(|lines| &lines[1..])) {
                if !line.as_str().is_empty() {
                    out.news((id, DIALOG), line.as_str(), false, bounds)?;
                }
            }
            if !self.target_fits() {
                out.news((WARNING, DIALOG), UI.sheets_too_wide(), true, bounds)?;
            }
        }
        match &self.review {
            Some(panel) => self.conflict(panel, out),
            None => Ok(()),
        }
    }

    /// The question about a newer version: what is known, and each change in view.
    fn conflict<'n>(&'n self, panel: &'n Panel<'_>, out: &mut Out<'_, 'n>) -> Result<(), Error> {
        let [_, warning, lead, replaces, saves] = panel.words;
        if !warning.is_empty() {
            out.news((WARNING, DIALOG), warning, true, panel.bounds())?;
            let states = flag(self.focus == Action::Again, States::FOCUSED);
            out.nodes[out.count - 1].states = states;
        }
        for (id, note) in [(REPLACES, replaces), (SAVES, saves)] {
            if !note.is_empty() {
                out.text(id, DIALOG, note, panel.bounds())?;
            }
        }
        let Some(review) = panel.review else {
            return Ok(());
        };
        let Some(changes) = review.changes() else {
            let lines = sizes(panel.own, review.stored()).ok_or(Error::Label)?;
            for (id, line) in (SIZES..).zip(&lines) {
                let line = out.pen.text(format_args!("{}", line.as_str()))?;
                out.text(id, DIALOG, line, panel.bounds())?;
            }
            return Ok(());
        };
        out.push(Node {
            id: CHANGES,
            parent: DIALOG,
            role: Role::List,
            states: States::ENABLED,
            label: lead,
            bounds: rect(panel.bounds())?,
            ..Node::default()
        })?;
        let (first, visible, _) = panel.rows;
        let shown = changes.iter().enumerate().skip(first).take(visible);
        for (line, (index, change)) in shown.enumerate() {
            let (row, column) = change.cell();
            let at = Address::new(column, row + 1).ok_or(Error::Id)?;
            let [now, new] = [panel.own, review.stored()].map(|editor| {
                let value = editor.table().cell(row, column).unwrap_or("");
                if value.is_empty() {
                    UI.empty_short()
                } else {
                    value
                }
            });
            let value = if change.take {
                let words = UI.reset_becomes();
                out.pen
                    .text(format_args!("{}", Outcome { words, now, new }))?
            } else {
                let words = UI.reset_stays();
                let stays = Outcome { words, now, new };
                let stored = UI.conflict_theirs();
                out.pen.text(format_args!("{stays}. {stored}: {new}"))?
            };
            let focused = self.focus == Action::Changes && index == review.at();
            let label = out.pen.text(format_args!("{at}"))?;
            out.push(Node {
                id: CHANGE + index as u32,
                parent: CHANGES,
                role: Role::CheckBox,
                states: States::ENABLED
                    | flag(change.take, States::CHECKED)
                    | flag(focused, States::FOCUSED),
                label,
                value: Some(value),
                bounds: rect(panel.row(line))?,
                position: Some((index as u32, changes.len() as u32)),
                ..Node::default()
            })?;
        }
        Ok(())
    }

    /// The buttons that are drawn.
    fn choices<'n>(&'n self, out: &mut Out<'_, 'n>) -> Result<(), Error> {
        for (index, &action) in self.actions.iter().enumerate() {
            let list = matches!(action, Action::Changes | Action::Again);
            if list || action == Action::UseTarget && !self.target_visible() {
                continue;
            }
            let label = match (&self.review, action) {
                (Some(panel), _) => panel.label(action),
                (None, Action::Menu) => UI.menu(),
                _ => choice(action, self.ask, &UI).1,
            };
            let note = match (&self.review, action) {
                (Some(panel), Action::ReadNew) => Some((panel.words[3], REPLACES)),
                (Some(panel), Action::SaveMine) => Some((panel.words[4], SAVES)),
                _ => None,
            };
            let enabled = !self.unavailable.contains(&Some(action));
            out.push(Node {
                id: ACTION + action as u32,
                parent: self.ask.map_or(ROOT, |_| DIALOG),
                role: if self.ask == Some(Ask::Menu) {
                    Role::MenuItem
                } else {
                    Role::Button
                },
                states: flag(enabled, States::ENABLED)
                    | flag(self.focused() == Some(action), States::FOCUSED),
                label,
                description: self.why_not(action),
                bounds: rect(self.button(index))?,
                described_by: note.and_then(|(text, id)| (!text.is_empty()).then_some(id)),
                ..Node::default()
            })?;
        }
        Ok(())
    }

    /// Why a command of the history cannot be chosen.
    fn why_not(&self, action: Action) -> Option<&'static str> {
        match action {
            _ if !self.unavailable.contains(&Some(action)) => None,
            Action::Undo => Some(UI.sheets_nothing_to_undo()),
            Action::Redo => Some(UI.sheets_nothing_to_redo()),
            _ => None,
        }
    }

    fn grid<'n>(&'n self, frame: &'n Frame<'_>, out: &mut Out<'_, 'n>) -> Result<(), Error> {
        let (editor, table) = (frame.editor, frame.editor.table());
        let columns = frame.columns().count();
        let drawn = frame.cells().count() / columns.max(1);
        if drawn == 0 {
            return Ok(());
        }
        let bar = window::BAR_HEIGHT * self.scale;
        let top = bar + frame.line;
        let height = frame.row * (drawn as u32 + 1);
        out.push(Node {
            id: GRID,
            parent: ROOT,
            role: Role::Grid,
            states: States::ENABLED | flag(self.read_only, States::READ_ONLY),
            label: self.name,
            bounds: rect(Rect::new(0, top as i32, self.surface.0, height))?,
            ..Node::default()
        })?;
        // The first row and those around the cursor, if not all of them fit.
        let room = ((out.nodes.len() - out.count) / (columns + 1)).min(drawn);
        let cursor = frame.cells().position(|(at, _)| at == editor.cursor());
        let cursor = cursor.ok_or(Error::Focus)? / columns;
        let rest = room.checked_sub(1).ok_or(Error::Capacity)?;
        if rest == 0 && cursor != 0 {
            return Err(Error::Capacity);
        }
        let first = cursor.saturating_sub(rest / 2).clamp(1, drawn - rest);
        for (index, ((row, column), mut bounds)) in frame.cells().enumerate() {
            let slot = index / columns;
            if slot != 0 && !(first..first + rest).contains(&slot) {
                continue;
            }
            bounds.y += bar as i32;
            let parent = ROW + row as u32;
            if index % columns == 0 {
                let width = self.surface.0;
                let label = out.pen.text(format_args!("{}", row + 1))?;
                out.push(Node {
                    id: parent,
                    parent: GRID,
                    role: Role::Row,
                    states: States::ENABLED,
                    label,
                    bounds: rect(Rect::new(0, bounds.y, width, bounds.height))?,
                    position: Some((row as u32, table.rows() as u32)),
                    ..Node::default()
                })?;
            }
            let at = Address::new(column, row + 1).ok_or(Error::Id)?;
            let text = table.cell(row, column).unwrap_or("");
            let result = frame.result((row, column));
            let value = match result {
                None => text,
                Some(result) if result.too_wide => UI.sheets_too_wide(),
                Some(result) if result.cut => out
                    .pen
                    .text(format_args!("{}{MARK}", result.text.as_str()))?,
                Some(result) => result.text.as_str(),
            };
            let selected = (row, column) == editor.cursor();
            let focused = selected && editor.draft().is_none() && self.ask.is_none();
            let label = out.pen.text(format_args!("{at}"))?;
            out.push(Node {
                id: CELL + (row * 256 + column) as u32,
                parent,
                role: Role::Cell,
                states: States::ENABLED
                    | flag(selected, States::SELECTED)
                    | flag(focused, States::FOCUSED)
                    | flag(result.is_some_and(|r| r.error.is_some()), States::INVALID),
                label,
                // The formula as typed, beside its result.
                description: result.map(|_| text),
                value: Some(value),
                bounds: rect(bounds)?,
                position: Some((column as u32, table.columns() as u32)),
                ..Node::default()
            })?;
        }
        Ok(())
    }
}

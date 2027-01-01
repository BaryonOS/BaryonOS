//! The title of the open file, its questions and its menu around the [`Frame`] with
//! the cells, in the colours of the system theme.
use crate::{
    document::{Action, Ask, Document, Notice, Target, PIN_LIMIT},
    editor::FormulaGap,
    render::{fit, write, Frame, Gap, Line, Look},
    review_view::Panel,
};
use core::fmt::Write;
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::volume::Error;
use nieuw_os_graphics::{
    icon::orbital::Symbol,
    scale::Scale,
    text::{
        labels::{Labels, UI},
        Font, Size, Weight,
    },
    theme::rgb,
    tokens::{
        self,
        component::{button, window},
    },
    Canvas, Rect,
};
use nieuw_os_spreadsheet::Address;
use volume_core::Status;

pub mod sem1;

const PANEL_WIDTH: u32 = 400;
const TITLE_SYMBOL: u32 = 24;

/// The words of Files where Files has them.
pub fn words(notice: Notice, l: &Labels) -> &'static str {
    match notice {
        Notice::ReadOnly => l.editor_read_only(),
        Notice::Unsaved => l.editor_unsaved(),
        Notice::Saving => l.fs_saving(),
        Notice::Saved => l.fs_saved_device(),
        Notice::Reopen => l.sheets_reopen(),
        Notice::Conflict => l.fs_conflict_compact(),
        Notice::Uncertain => l.fs_storage_uncertain(),
        Notice::NotText => l.fs_invalid_utf8_compact(),
        Notice::NoTable => l.sheets_no_table(),
        Notice::TooLarge => l.fs_content_too_large_compact(),
        Notice::Damaged => l.fs_protected_damaged_compact(),
        Notice::Failed(Error::Closed) => l.fs_storage_closed_compact(),
        Notice::Failed(Error::Service(Status::Full)) => l.fs_full_compact(),
        Notice::Failed(Error::Service(Status::Quota)) => l.fs_quota_compact(),
        Notice::Failed(Error::Service(Status::Io)) => l.fs_io_failed_compact(),
        Notice::Failed(_) => l.fs_failed_compact(),
    }
}

fn symbol(notice: Notice) -> Symbol {
    match notice {
        Notice::ReadOnly => Symbol::Lock,
        Notice::Unsaved => Symbol::Dot,
        Notice::Saving => Symbol::Recent,
        Notice::Saved => Symbol::Check,
        _ => Symbol::Warning,
    }
}

/// A choice that loses text has full words and no symbol; so has a choice of the
/// menu, except the one that closes it.
pub fn choice(action: Action, ask: Option<Ask>, l: &Labels) -> (Option<Symbol>, &'static str) {
    match action {
        // In the title, the words about the file need the room of the symbol.
        Action::Save if ask.is_none() => (None, l.editor_save()),
        Action::Save => (Some(Symbol::Check), l.editor_save()),
        Action::Open => (None, l.open_action()),
        Action::Keep => (Some(Symbol::Back), l.editor_cancel()),
        Action::Discard => (None, l.editor_discard()),
        // `Panel::label` has their words.
        Action::ReadNew | Action::SaveMine | Action::Changes | Action::Again => (None, ""),
        // As in Files.
        Action::Pin => (None, l.sheets_pin()),
        Action::Unpin => (None, l.sheets_unpin()),
        Action::PinsFull => (None, l.sheets_pins_full()),
        Action::NextMatch => (None, l.setup_next()),
        Action::Menu if ask == Some(Ask::Find) => (None, l.menu()),
        Action::Menu => (None, "···"),
        Action::InsertRow => (None, l.sheets_insert_row()),
        Action::InsertColumn => (None, l.sheets_insert_column()),
        Action::DeleteRow => (None, l.sheets_delete_row()),
        Action::DeleteColumn => (None, l.sheets_delete_column()),
        Action::Target => (None, l.sheet_target()),
        Action::UseTarget => (Some(Symbol::Check), l.sheet_use()),
        Action::NextTarget => (None, l.setup_next()),
        Action::Undo => (None, l.undo()),
        Action::Redo => (None, l.redo()),
    }
}

fn target_lines<T: Transport>(document: &Document<'_, T>) -> Option<[Line<96>; 3]> {
    let (row, column) = document.cells().cursor();
    let at = Address::new(column, row + 1)?;
    let mut lines = [Line::new(); 3];
    let input = document.target_text();
    write!(lines[0], "{at}: {input}").ok()?;
    if let Some(p) = document.target_proposal() {
        write!(
            lines[1],
            "{}: {} -> {}",
            p.cell,
            p.from.format().as_str(),
            p.to.format().as_str()
        )
        .ok()?;
        let mark = if p.gives.rounded { "~" } else { "" };
        write!(lines[2], "{at} = {mark}{}", p.gives.value.format().as_str()).ok()?;
    } else {
        lines[1]
            .write_str(if let Some(reason) = document.target_refusal() {
                crate::render::reason(reason, &UI)
            } else if input.is_empty() {
                UI.sheet_target_hint()
            } else {
                UI.sheet_no_target()
            })
            .ok()?;
    }
    Some(lines)
}

pub struct View<'a> {
    find: Option<Rect>,
    pins: [Option<(Action, Rect, bool)>; PIN_LIMIT],
    search: Option<(&'a str, Option<Action>)>,
    target: Option<[Line<96>; 3]>,
    cells: Option<Frame<'a>>,
    gap: Option<Gap>,
    look: Look,
    sample: bool,
    read_only: bool,
    name: &'a str,
    notice: Option<Notice>,
    ask: Option<Ask>,
    actions: &'static [Action],
    focus: Action,
    /// Unavailable choices remain visible in the menu and search.
    unavailable: [Option<Action>; 4],
    review: Option<Panel<'a>>,
    /// The whole window, in physical pixels.
    surface: (u32, u32),
    width: u32,
    height: u32,
    scale: Scale,
}

pub(crate) fn fitting(width: u32, height: u32, display: u32, percent: u16) -> Scale {
    Scale::fitting(display, percent, (width, height), (320, 183))
        .unwrap_or_else(|| Scale::from(display))
}

pub(crate) fn grid_height(height: u32, scale: Scale) -> u32 {
    height.saturating_sub(window::BAR_HEIGHT * scale)
}

impl<'a> View<'a> {
    /// `width`/`height` are the physical surface size and `display` is 1 or 2.
    pub fn new<T: Transport>(
        document: &'a Document<'_, T>,
        width: u32,
        height: u32,
        display: u32,
    ) -> Self {
        Self::with_gap(
            document,
            width,
            height,
            display,
            document.formula_gap().as_ref(),
        )
    }

    /// The native renderer can reuse the same proposal for each batch of tiles.
    pub fn with_gap<T: Transport>(
        document: &'a Document<'_, T>,
        width: u32,
        height: u32,
        display: u32,
        gap: Option<&FormulaGap>,
    ) -> Self {
        let scale = fitting(width, height, display, document.text_percent());
        let sample = document.is_sample();
        // No half-hidden cells behind a question, as in Files.
        let shown = sample || document.is_open();
        let shown = shown && matches!(document.ask(), None | Some(Ask::Menu));
        let cells =
            shown.then(|| Frame::new(document.cells(), width, grid_height(height, scale), scale));
        let gap = gap
            .filter(|_| document.ask().is_none() && document.allows_gap())
            .and_then(|proposal| cells.as_ref()?.gap(proposal));
        let mut view = Self {
            find: None,
            pins: [None; PIN_LIMIT],
            search: (document.ask() == Some(Ask::Find))
                .then(|| (document.menu_query(), document.menu_result())),
            target: if document.ask() == Some(Ask::Target) {
                target_lines(document)
            } else {
                None
            },
            cells,
            gap,
            look: document.look(),
            sample,
            read_only: !document.can_write(),
            // Only the test profile has the sample, so its name is not translated.
            name: document
                .name()
                .unwrap_or(if sample { "Sample table" } else { UI.sheets() }),
            notice: document.notice(),
            ask: document.ask(),
            actions: document.actions(),
            focus: document.focus(),
            unavailable: [
                Action::Undo,
                Action::Redo,
                Action::PinsFull,
                Action::ReadNew,
            ]
            .map(|action| (!document.is_available(action)).then_some(action)),
            review: (document.ask() == Some(Ask::Conflict)).then(|| {
                Panel::new(
                    (document.review(), document.cells(), document.notice()),
                    (document.actions(), document.focus()),
                    (width / scale, height / scale),
                    scale,
                )
            }),
            surface: (width, height),
            width: width / scale,
            height: height / scale,
            scale,
        };
        if document.can_find() {
            view.title_controls(document);
        }
        view
    }

    fn font(&self, size: Size, weight: Weight) -> Font {
        self.scale.font(size, weight)
    }

    fn physical(&self, x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect::new(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            self.scale.span(x, width),
            self.scale.span(y, height),
        )
    }

    /// The panel of the menu, at the bottom, and the room between its rows: less when
    /// they do not fit otherwise.
    fn menu(&self) -> (u32, u32, u32, u32, u32) {
        let rows = self.actions.len().div_ceil(2) as u32;
        let height = |gap| 2 * tokens::SPACE_2 + rows * (button::HEIGHT + gap) - gap;
        let gap = if height(tokens::SPACE_3) + tokens::SPACE_2 > self.height {
            tokens::SPACE_1
        } else {
            tokens::SPACE_3
        };
        let height = height(gap);
        let width = self
            .width
            .saturating_sub(2 * tokens::SPACE_2)
            .min(PANEL_WIDTH);
        (
            (self.width - width) / 2,
            self.height.saturating_sub(height + tokens::SPACE_2),
            width,
            height,
            gap,
        )
    }

    /// The panel of a question, its padding, and whether the window is so low that the
    /// choices stand in pairs.
    fn panel(&self) -> (u32, u32, u32, u32, u32, bool) {
        let width = self
            .width
            .saturating_sub(2 * tokens::SPACE_4)
            .min(PANEL_WIDTH);
        let x = (self.width - width) / 2;
        let height = |pad, rows| {
            3 * pad + 3 * tokens::TYPE_BODY_LINE - tokens::SPACE_3
                + rows * (button::HEIGHT + tokens::SPACE_3)
        };
        let (pad, top) = (tokens::SPACE_4, window::BAR_HEIGHT + tokens::SPACE_4);
        let stacked = height(pad, self.actions.len() as u32);
        if top + stacked <= self.height {
            return (x, top, width, stacked, pad, false);
        }
        let (pad, top) = (tokens::SPACE_2, window::BAR_HEIGHT + tokens::SPACE_1);
        let height = height(pad, 2);
        // The lowest window gives the room of its title too, as for the menu.
        let top = top.min(self.height.saturating_sub(height + tokens::SPACE_1));
        (x, top, width, height, pad, true)
    }

    fn button(&self, index: usize) -> Rect {
        if let Some(panel) = &self.review {
            return panel.buttons[index];
        }
        if self.ask.is_none() {
            let mut right = window::BAR_INSET_END;
            let mut width = 0;
            // From the right edge up to this one.
            for action in self.actions[index..].iter().rev() {
                right += width;
                let (symbol, label) = choice(*action, None, &UI);
                let text = self.font(Size::Body, Weight::Semibold).measure(label);
                width = 2 * button::INSET
                    + symbol.map_or(0, |_| button::ICON + button::GAP)
                    + self.scale.cover(text)
                    + tokens::SPACE_2;
            }
            width -= tokens::SPACE_2;
            return self.physical(
                self.width.saturating_sub(width + right),
                (window::BAR_HEIGHT - button::HEIGHT) / 2,
                width,
                button::HEIGHT,
            );
        }
        if self.ask == Some(Ask::Menu) {
            let (x, y, width, _, gap) = self.menu();
            let (index, inner) = (index as u32, width - 2 * tokens::SPACE_2);
            let half = (inner - tokens::SPACE_3) / 2;
            // The last choice, which closes the menu, has a row of its own.
            let last = index + 1 == self.actions.len() as u32;
            return self.physical(
                x + tokens::SPACE_2 + index % 2 * (half + tokens::SPACE_3),
                y + tokens::SPACE_2 + index / 2 * (button::HEIGHT + gap),
                if last && index % 2 == 0 { inner } else { half },
                button::HEIGHT,
            );
        }
        let (x, top, width, _, pad, low) = self.panel();
        let (index, inner) = (index as u32, width - 2 * pad);
        let half = (inner - tokens::SPACE_3) / 2;
        let pair = low && self.actions.len() >= 3;
        let (row, column, width) = match index {
            _ if low && self.actions.len() == 4 => (index / 2, index % 2, half),
            0 | 1 if pair => (0, index, half),
            _ => (index - u32::from(pair), 0, inner),
        };
        self.physical(
            x + pad + column * (half + tokens::SPACE_3),
            top + 2 * pad + 3 * tokens::TYPE_BODY_LINE + row * (button::HEIGHT + tokens::SPACE_3),
            width,
            button::HEIGHT,
        )
    }

    /// Offer shortcuts only while both choices and their consequences are visible.
    pub fn gap_visible(&self) -> bool {
        self.gap.is_some()
    }

    fn target_fits(&self) -> bool {
        let (_, _, width, _, pad, _) = self.panel();
        let room = (width - 2 * pad) * self.scale;
        self.target.as_ref().is_some_and(|lines| {
            lines.iter().enumerate().all(|(i, line)| {
                self.font(
                    Size::Body,
                    if i == 0 {
                        Weight::Semibold
                    } else {
                        Weight::Regular
                    },
                )
                .measure(line.as_str())
                    <= room
            })
        })
    }

    /// Applying a target requires a complete preview of both the edit and the result.
    pub fn target_visible(&self) -> bool {
        self.ask == Some(Ask::Target)
            && self.target_fits()
            && self
                .target
                .as_ref()
                .is_some_and(|lines| !lines[2].as_str().is_empty())
    }

    /// The choice or the cell at a physical position.
    pub fn hit(&self, x: u32, y: u32) -> Option<Target> {
        if self
            .find
            .is_some_and(|rect| rect.contains(x as i32, y as i32))
        {
            return Some(Target::Find);
        }
        for &(action, rect, enabled) in self.pins.iter().flatten() {
            if rect.contains(x as i32, y as i32) {
                return enabled.then_some(Target::Pinned(action));
            }
        }
        let at = (0..self.actions.len()).find(|i| self.button(*i).contains(x as i32, y as i32));
        if let Some(at) = at {
            let action = self.actions[at];
            return (action != Action::PinsFull
                && !(self.review.is_some() && self.unavailable.contains(&Some(action)))
                && (action != Action::UseTarget || self.target_visible()))
            .then_some(Target::Action(action));
        }
        if let Some(panel) = &self.review {
            return panel.hit(x as i32, y as i32).map(Target::Change);
        }
        let cells = self.cells.as_ref()?;
        let y = y.checked_sub(window::BAR_HEIGHT * self.scale)?;
        if let Some(gap) = &self.gap {
            for (bounds, target) in gap
                .buttons
                .into_iter()
                .zip([Target::UseGap, Target::LeaveGap])
            {
                if bounds.contains(x as i32, y as i32) {
                    return Some(target);
                }
            }
        }
        let at = cells.cell(x, y)?;
        Some(Target::Cell(at, cells.view()))
    }

    /// Fill a row-major `width` x `height` tile whose top-left is (`x`, `y`).
    pub fn tile(&self, x: u32, y: u32, width: u32, height: u32, out: &mut [u32]) {
        let rect = Rect::new(x as i32, y as i32, width, height);
        let Ok(mut canvas) = Canvas::new(rect, out) else {
            return;
        };
        canvas.clear(self.look.palette.surface);
        let bar = window::BAR_HEIGHT * self.scale;
        if let Some(cells) = &self.cells {
            cells.draw(&mut canvas, bar, &self.look);
            if let Some(gap) = &self.gap {
                cells.draw_gap(&mut canvas, bar, &self.look, gap);
            }
        }
        if y < bar {
            self.bar(&mut canvas);
        }
        if let Some(ask) = self.ask {
            self.question(&mut canvas, ask);
        }
        for (index, action) in self.actions.iter().enumerate() {
            if *action == Action::UseTarget && !self.target_visible() {
                continue;
            }
            let rect = self.button(index);
            if rect.width != 0 && canvas.bounds().intersects(grown(rect, 4 * self.scale)) {
                let enabled = !self.unavailable.contains(&Some(*action));
                self.choice(&mut canvas, rect, *action, enabled);
            }
        }
    }

    /// The choice of the question that has the keyboard.
    fn focused(&self) -> Option<Action> {
        self.ask?;
        if self.focus == Action::UseTarget && !self.target_visible() {
            return Some(Action::Keep);
        }
        Some(self.focus)
    }

    /// Where the texts of the title end: before the first button, or at the edge.
    fn title_end(&self) -> u32 {
        if self.ask.is_some() || self.actions.is_empty() {
            return self.width.saturating_sub(window::BAR_INSET_END);
        }
        (self.button(0).x as u32 / self.scale).saturating_sub(tokens::SPACE_2)
    }

    fn title_notice(&self) -> Option<&'static str> {
        match self.notice {
            Some(notice) => Some(words(notice, &UI)),
            None if self.cells.is_none() && self.ask.is_none() => Some(UI.sheets_empty()),
            // Like its name: only in the test profile, so not translated.
            None => self.sample.then_some("Not saved after restart."),
        }
    }

    // Reserve both title lines and the magnifier before offering any pins.
    fn title_controls<T: Transport>(&mut self, document: &Document<'_, T>) {
        let start = window::BAR_INSET_START + TITLE_SYMBOL + window::BAR_GAP;
        let font = self.font(Size::Body, Weight::Semibold);
        let name = font.measure(self.name);
        let status = self.title_notice().map_or(0, |text| {
            self.font(Size::Small, Weight::Regular).measure(text)
        });
        let left = start + self.scale.cover(name.max(status)) + tokens::SPACE_2;
        let right = self.title_end();
        if left + button::HEIGHT > right {
            return;
        }
        let x = right - button::HEIGHT;
        let y = (window::BAR_HEIGHT - button::HEIGHT) / 2;
        self.find = Some(self.physical(x, y, button::HEIGHT, button::HEIGHT));
        if document.pinned().is_empty() {
            return;
        }
        // Keep pins stationary as the save status changes under the title.
        let small = self.font(Size::Small, Weight::Regular);
        let reserved = [UI.editor_unsaved(), UI.fs_saving(), UI.fs_saved_device()]
            .into_iter()
            .fold(name.max(status), |width, text| {
                width.max(small.measure(text))
            });
        let mut left = start + self.scale.cover(reserved) + tokens::SPACE_2;
        for (i, &action) in document.pinned().iter().enumerate() {
            let label = choice(action, None, &UI).1;
            let width = 2 * button::INSET + self.scale.cover(font.measure(label));
            if left + width + tokens::SPACE_2 > x {
                break;
            }
            let bounds = self.physical(left, y, width, button::HEIGHT);
            self.pins[i] = Some((action, bounds, document.is_available(action)));
            left += width + tokens::SPACE_2;
        }
    }

    fn bar(&self, canvas: &mut Canvas<'_>) {
        canvas.fill_rect(
            self.physical(0, 0, self.width + 1, window::BAR_HEIGHT),
            self.look.palette.background,
        );
        canvas.fill_rect(
            self.physical(0, window::BAR_HEIGHT - 1, self.width + 1, 1),
            self.look.palette.border,
        );
        if let Some(rect) = self.find.filter(|r| r.intersects(canvas.bounds())) {
            let ink = self.secondary(canvas, rect, true);
            let size = button::ICON * self.scale;
            let x = rect.x + ((rect.width - size) / 2) as i32;
            let y = rect.y + ((rect.height - size) / 2) as i32;
            canvas.symbol(Rect::new(x, y, size, size), Symbol::Search, ink);
        }
        for &(action, rect, enabled) in self.pins.iter().flatten() {
            if rect.intersects(canvas.bounds()) {
                self.choice(canvas, rect, action, enabled);
            }
        }
        let status = self.title_notice();
        let small = self.font(Size::Small, Weight::Regular);
        let symbol_x = window::BAR_INSET_START;
        let mut x = symbol_x + TITLE_SYMBOL + window::BAR_GAP;
        let room = |x| self.title_end().saturating_sub(x) * self.scale;
        // The first word of the full text says something else in some languages.
        let status = match self.notice {
            Some(Notice::Unsaved) if small.measure(UI.editor_unsaved()) > room(x) => {
                Some(UI.editor_unsaved_compact())
            }
            _ => status,
        };
        // The words matter more: long ones take the room of the symbol.
        if status.is_some_and(|text| small.measure(text) > room(x)) {
            x = symbol_x;
        } else {
            let symbol = self.notice.map_or(Symbol::Sheet, symbol);
            canvas.symbol(
                self.physical(
                    symbol_x,
                    (window::BAR_HEIGHT - TITLE_SYMBOL) / 2,
                    TITLE_SYMBOL,
                    TITLE_SYMBOL,
                ),
                symbol,
                self.look.palette.text,
            );
        }
        let room = room(x);
        let at = |y| (y * self.scale) as i32;
        let mut line = |y, text, font, color| {
            write(canvas, (at(x), at(y)), fit(text, font, room), font, color);
        };
        // A name without a line below it is in the middle.
        let y = match status {
            Some(_) => tokens::SPACE_2,
            None => (window::BAR_HEIGHT - tokens::TYPE_BODY_DENSE_LINE) / 2,
        };
        // And then that of the name too.
        if let Some((first, rest)) = status
            .map(|text| wrap(text, small, room))
            .filter(|(_, rest)| !rest.is_empty())
        {
            line(y, first, small, self.look.palette.text);
            line(
                y + tokens::TYPE_BODY_DENSE_LINE,
                rest,
                small,
                self.look.palette.text,
            );
            return;
        }
        line(
            y,
            self.name,
            self.font(Size::Body, Weight::Semibold),
            self.look.palette.text,
        );
        if let Some(status) = status {
            line(
                y + tokens::TYPE_BODY_DENSE_LINE,
                status,
                small,
                self.look.palette.muted,
            );
        }
    }

    fn raised(&self, canvas: &mut Canvas<'_>, panel: Rect) {
        let radius = tokens::RADIUS_WINDOW * self.scale;
        canvas.rounded_rect(panel, radius, self.look.raised);
        canvas.stroke_rounded_rect(panel, radius, 1 * self.scale, self.look.line_strong);
    }

    // Keep the search and its result on their own lines, even in the lowest window.
    fn search_heading(&self, result: Option<Action>, labels: &Labels) -> &'static str {
        match result {
            Some(Action::Undo) if self.unavailable.contains(&result) => {
                labels.sheets_nothing_to_undo()
            }
            Some(Action::Redo) if self.unavailable.contains(&result) => {
                labels.sheets_nothing_to_redo()
            }
            _ => labels.search(),
        }
    }

    /// The words of the question before a close.
    fn closing(&self) -> (&'static str, &'static str) {
        let body = match self.notice {
            Some(notice) if !self.actions.contains(&Action::Save) => words(notice, &UI),
            _ => UI.editor_save_or_discard(),
        };
        (UI.editor_unsaved(), body)
    }

    fn question(&self, canvas: &mut Canvas<'_>, ask: Ask) {
        if ask == Ask::Menu {
            let (x, y, width, height, _) = self.menu();
            return self.raised(canvas, self.physical(x, y, width, height));
        }
        if let Some(panel) = &self.review {
            self.raised(canvas, panel.bounds());
            return panel.draw(canvas, &self.look, self.focus);
        }
        let (x, top, width, height, pad, _) = self.panel();
        self.raised(canvas, self.physical(x, top, width, height));
        let (heading, body) = self.closing();
        let (left, mut y) = (x + pad, top + pad);
        let width = (width - 2 * pad) * self.scale;
        let strong = self.font(Size::Body, Weight::Semibold);
        let plain = self.font(Size::Body, Weight::Regular);
        let mut line = |text: &str, font| {
            let at = ((left * self.scale) as i32, (y * self.scale) as i32);
            let color = self.look.palette.text;
            let shown = if ask == Ask::Target {
                (text, false)
            } else {
                fit(text, font, width)
            };
            write(canvas, at, shown, font, color);
            y += tokens::TYPE_BODY_LINE;
        };
        if ask == Ask::Target {
            if let Some(lines) = self.target.as_ref().filter(|_| self.target_fits()) {
                for (i, text) in lines.iter().enumerate() {
                    line(text.as_str(), if i == 0 { strong } else { plain });
                }
            } else {
                line(UI.sheets_too_wide(), plain);
            }
            return;
        }
        if let Some((query, result)) = self.search {
            line(self.search_heading(result, &UI), strong);
            line(query, plain);
            line(
                result.map_or(UI.fs_no_matches(), |action| {
                    choice(action, Some(Ask::Menu), &UI).1
                }),
                strong,
            );
            return;
        }
        line(heading, strong);
        let mut rest = body;
        while !rest.is_empty() {
            let (first, next) = wrap(rest, plain, width);
            line(first, plain);
            rest = next;
        }
    }

    fn secondary(&self, canvas: &mut Canvas<'_>, rect: Rect, enabled: bool) -> u32 {
        let radius = button::RADIUS * self.scale;
        let fill = self.look.secondary;
        canvas.translucent_rounded_rect(rect, radius, rgb(fill), (fill >> 24) as u8);
        // Without an outline as well: the colours of the text can be alike.
        if !enabled {
            self.look.disabled
        } else {
            canvas.stroke_rounded_rect(rect, radius, 1 * self.scale, self.look.line_strong);
            self.look.palette.text
        }
    }

    fn choice(&self, canvas: &mut Canvas<'_>, rect: Rect, action: Action, enabled: bool) {
        let scale = self.scale;
        let (mut symbol, mut label) = choice(action, self.ask, &UI);
        if let Some(panel) = &self.review {
            (symbol, label) = (None, panel.label(action));
        }
        let radius = button::RADIUS * scale;
        let main = self.review.is_some() && action == Action::ReadNew && enabled;
        let ink = if action == Action::Save || main {
            canvas.rounded_rect(rect, radius, self.look.primary);
            self.look.primary_text
        } else {
            self.secondary(canvas, rect, enabled)
        };
        if self.focused() == Some(action) {
            canvas.stroke_rounded_rect(
                grown(rect, 4 * scale),
                radius + 4 * scale,
                2 * scale,
                self.look.palette.accent,
            );
        }
        // Two choices of the menu stand beside each other.
        let (inset, size) = if matches!(self.ask, Some(Ask::Menu | Ask::Find)) {
            (tokens::SPACE_2, Size::Small)
        } else {
            (button::INSET, Size::Body)
        };
        let font = self.font(size, Weight::Semibold);
        let mut x = rect.x + (inset * scale) as i32;
        // The words matter more: a long one takes the room of the symbol.
        let whole = 2 * inset + button::ICON + button::GAP;
        let fits = whole * scale + font.measure(label) <= rect.width;
        if let Some(symbol) = symbol.filter(|_| fits) {
            let size = button::ICON * scale;
            let y = rect.y + ((rect.height - size) / 2) as i32;
            canvas.symbol(Rect::new(x, y, size, size), symbol, ink);
            x += ((button::ICON + button::GAP) * scale) as i32;
        }
        let y = rect.y + (rect.height.saturating_sub(font.height()) / 2) as i32;
        canvas.text(x, y, label, font, ink);
    }
}

fn grown(r: Rect, by: u32) -> Rect {
    Rect::new(
        r.x - by as i32,
        r.y - by as i32,
        r.width + 2 * by,
        r.height + 2 * by,
    )
}

/// The first line of `text` that fits, broken at a space, and the rest.
pub(crate) fn wrap(text: &str, font: Font, width: u32) -> (&str, &str) {
    if font.measure(text) <= width {
        return (text, "");
    }
    let fits = |at: &usize| font.measure(&text[..*at]) <= width;
    let spaces = text.match_indices(' ').map(|(at, _)| at);
    match spaces.take_while(fits).last() {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => (text, ""),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH};

    #[test]
    fn only_a_choice_that_loses_text_has_no_symbol() {
        for l in [&ENGLISH, &DUTCH] {
            {
                let ask = Ask::Close;
                for (action, loses) in [
                    (Action::Save, false),
                    (Action::Keep, false),
                    (Action::Discard, true),
                ] {
                    let (symbol, label) = choice(action, Some(ask), l);
                    assert_eq!(symbol.is_none(), loses, "{label}");
                    assert!(!label.is_empty());
                }
            }
        }
    }

    /// `View::question` has room for a heading and two lines.
    #[test]
    fn every_question_fits_the_smallest_panel() {
        let width = 320 - 4 * tokens::SPACE_4;
        let font = Font::new(Size::Body, Weight::Regular, false);
        for l in [&ENGLISH, &DUTCH] {
            for text in [
                l.editor_save_or_discard(),
                words(Notice::Uncertain, l),
                words(Notice::Conflict, l),
                words(Notice::Reopen, l),
                words(Notice::NoTable, l),
                words(Notice::TooLarge, l),
                words(Notice::Failed(Error::Closed), l),
            ] {
                let (first, rest) = wrap(text, font, width);
                let (second, third) = wrap(rest, font, width);
                assert!(font.measure(first).max(font.measure(second)) <= width);
                assert_eq!(third, "", "{text}");
            }
        }
    }

    fn view(
        ask: Option<Ask>,
        actions: &'static [Action],
        notice: Option<Notice>,
        scale: u32,
        height: u32,
    ) -> View<'static> {
        View {
            find: None,
            pins: [None; PIN_LIMIT],
            search: None,
            target: None,
            cells: None,
            gap: None,
            look: Look::DARK,
            sample: false,
            read_only: false,
            name: "A long name of a table that does not fit in the title.csv",
            notice,
            ask,
            actions,
            focus: Action::Keep,
            unavailable: [None; 4],
            review: None,
            surface: (320 * scale, height * scale),
            width: 320,
            height,
            scale: scale.into(),
        }
    }

    #[test]
    fn search_explains_only_unavailable_history_actions_without_clipping() {
        use Action::*;
        for labels in [&ENGLISH, &DUTCH] {
            for (action, reason) in [
                (Undo, labels.sheets_nothing_to_undo()),
                (Redo, labels.sheets_nothing_to_redo()),
            ] {
                for (width, height) in [(320, 183), (640, 360)] {
                    for display in [1, 2] {
                        let mut v =
                            view(Some(Ask::Find), &[Menu, Pin, Keep], None, display, height);
                        v.width = width;
                        v.unavailable = [Some(Undo), Some(Redo), Some(PinsFull), None];
                        let text = v.search_heading(Some(action), labels);
                        assert_eq!(text, reason);
                        let (_, _, panel, _, pad, _) = v.panel();
                        let room = panel - 2 * pad;
                        for step in nieuw_os_graphics::scale::TEXT_STEPS {
                            v.scale =
                                Scale::fitting(display, step, (2560, 1440), (320, 183)).unwrap();
                            let font = v.font(Size::Body, Weight::Semibold);
                            assert_eq!(fit(text, font, room * v.scale), (text, false));
                        }
                        assert_eq!(v.search_heading(None, labels), labels.search());
                        assert_eq!(v.search_heading(Some(InsertRow), labels), labels.search());
                        v.unavailable = [None, None, Some(PinsFull), None];
                        assert_eq!(v.search_heading(Some(action), labels), labels.search());
                    }
                }
            }
        }
    }

    #[test]
    fn oversized_target_cannot_be_applied() {
        let mut v = view(
            Some(Ask::Target),
            &[Action::UseTarget, Action::Keep],
            None,
            1,
            183,
        );
        let mut lines = [Line::new(); 3];
        lines[0].write_str("C3: 8").unwrap();
        lines[1].write_str("A3: 4 -> 6").unwrap();
        lines[2].write_str("C3 = ~7").unwrap();
        v.target = Some(lines);
        assert!(v.target_visible());
        lines[1]
            .write_str("999999999999999999999999999999999999999999")
            .unwrap();
        v.target = Some(lines);
        assert!(!v.target_visible());
        let rect = v.button(0);
        assert!(v.hit(rect.x as u32 + 1, rect.y as u32 + 1).is_none());
    }

    #[test]
    fn every_choice_of_every_question_is_whole_in_the_smallest_window() {
        use Action::*;
        let questions: [(Ask, &[Action]); 7] = [
            (Ask::Find, &[Menu, NextMatch, Pin, Keep]),
            (Ask::Find, &[Menu, NextMatch, Unpin, Keep]),
            (Ask::Find, &[Menu, NextMatch, PinsFull, Keep]),
            (Ask::Target, &[UseTarget, NextTarget, Keep]),
            (Ask::Close, &[Save, Keep, Discard]),
            (Ask::Close, &[Keep, Discard]),
            (
                Ask::Menu,
                &[
                    InsertRow,
                    InsertColumn,
                    DeleteRow,
                    DeleteColumn,
                    Undo,
                    Redo,
                    Target,
                    Keep,
                ],
            ),
        ];
        for (scale, height) in [(1, 234), (2, 234), (1, 183), (2, 183)] {
            for (ask, actions) in questions {
                let view = view(Some(ask), actions, Some(Notice::Conflict), scale, height);
                let panel = if ask == Ask::Menu {
                    let (x, y, width, height, _) = view.menu();
                    view.physical(x, y, width, height)
                } else {
                    let (x, y, width, height, pad, _) = view.panel();
                    let texts = y + pad + 3 * tokens::TYPE_BODY_LINE;
                    assert!((texts * scale) as i32 <= view.button(0).y);
                    view.physical(x, y, width, height)
                };
                // Only the menu, and a question in the lowest window, may cover the title.
                let clear = ask != Ask::Menu && height == 234;
                let bar = window::BAR_HEIGHT * scale * u32::from(clear);
                let bar = bar as i32;
                let inside = |inner: Rect, outer: Rect| {
                    inner.x >= outer.x
                        && inner.y >= outer.y
                        && inner.x + inner.width as i32 <= outer.x + outer.width as i32
                        && inner.y + inner.height as i32 <= outer.y + outer.height as i32
                };
                let below = Rect::new(0, bar, 320 * scale, height * scale - bar as u32);
                assert!(inside(panel, below), "{panel:?}");
                for (index, action) in actions.iter().enumerate() {
                    let rect = view.button(index);
                    // With the mark of the focus.
                    assert!(inside(grown(rect, 4 * scale), panel), "{action:?} {rect:?}");
                    for other in 0..index {
                        assert!(!view.button(other).intersects(rect), "{action:?}");
                    }
                    let (symbol, label) = choice(*action, Some(ask), &UI);
                    let (inset, size) = match ask {
                        Ask::Menu | Ask::Find => (tokens::SPACE_2, Size::Small),
                        _ => (button::INSET, Size::Body),
                    };
                    let icon = symbol.map_or(0, |_| button::ICON + button::GAP);
                    let text = view.font(size, Weight::Semibold).measure(label);
                    assert!((2 * inset + icon) * scale + text <= rect.width, "{label}");
                }
            }
        }
    }

    /// The words for Save and Cancel in five languages are this long in the smallest window.
    #[test]
    fn a_long_word_takes_the_room_of_the_symbol() {
        for scale in [1, 2] {
            let mut view = view(
                Some(Ask::Close),
                &[Action::Save, Action::Keep],
                None,
                scale,
                234,
            );
            let (_, label) = choice(Action::Keep, view.ask, &UI);
            let word = view.font(Size::Body, Weight::Semibold).measure(label);
            let word = 2 * button::INSET * scale + word;
            let symbol = (button::ICON + button::GAP) * scale;
            for (room, symbol) in [
                (word + symbol, true),
                (word + symbol - 1, false),
                (word, false),
            ] {
                view.focus = Action::Save;
                let rect = Rect::new(0, 0, room, button::HEIGHT * scale);
                let mut pixels = std::vec![0; (rect.width * rect.height) as usize];
                let mut canvas = Canvas::new(rect, &mut pixels).unwrap();
                view.choice(&mut canvas, rect, Action::Keep, true);
                // The columns from `from` to `to`, below the outline.
                let empty = |from: u32, to: u32| {
                    let row = |y: u32| (from..to).map(move |x| (y * room + x) as usize);
                    let middle = 8 * scale..28 * scale;
                    middle
                        .flat_map(row)
                        .all(|at| pixels[at] == pixels[(8 * scale * room + from) as usize])
                };
                assert!(empty(room - 8 * scale, room - 2 * scale), "{label} {room}");
                let gap = (button::INSET + button::ICON) * scale;
                assert_eq!(
                    empty(gap + scale, gap + button::GAP * scale - scale),
                    symbol,
                    "{room}"
                );
            }
        }
    }

    /// Also when the words do not fit beside the buttons, they keep their meaning.
    #[test]
    fn the_title_ends_before_its_buttons() {
        use Action::*;
        let notices = [
            // What must stay readable, if that is not the first sentence.
            (Notice::ReadOnly, None),
            (Notice::Unsaved, Some(["Unsaved", "Onopgeslagen"])),
            (Notice::Saving, None),
            (Notice::Saved, None),
            (Notice::Reopen, Some(["Open it again", "Open het opnieuw"])),
            (Notice::Conflict, None),
            (Notice::Uncertain, None),
            (Notice::NotText, Some(["Not valid", "Geen geldige UTF-8"])),
            (Notice::NoTable, None),
            (
                Notice::TooLarge,
                Some(["Text does not fit", "Tekst past niet"]),
            ),
            (Notice::Damaged, None),
            (Notice::Failed(Error::Closed), None),
            (Notice::Failed(Error::Service(Status::Full)), None),
            (Notice::Failed(Error::Service(Status::Quota)), None),
            (Notice::Failed(Error::Service(Status::Io)), None),
            (Notice::Failed(Error::Busy), None),
        ];
        let start = window::BAR_INSET_START + TITLE_SYMBOL + window::BAR_GAP;
        for scale in [1, 2] {
            for (notice, needed) in notices {
                let actions: &[&'static [Action]] = match notice {
                    Notice::Unsaved => &[&[Save, Menu]],
                    Notice::Saving | Notice::Saved => &[&[Menu]],
                    _ => &[&[Save], &[]],
                };
                for actions in actions {
                    let view = view(None, actions, Some(notice), scale, 234);
                    let font = view.font(Size::Small, Weight::Regular);
                    let full = words(notice, &UI);
                    let room = (view.title_end() - start) * scale;
                    let (shown, _) = fit(full, font, room);
                    let needed = needed.map_or_else(
                        || full.split_inclusive('.').next().unwrap(),
                        |words| words[usize::from(cfg!(feature = "locale-nl"))],
                    );
                    assert!(shown.starts_with(needed), "{shown} {actions:?}");
                    // Between the texts and the first button is nothing.
                    let end = view.title_end() * scale;
                    let button = actions.first().map(|_| view.button(0).x as u32);
                    let button = button.unwrap_or(320 * scale);
                    assert!(end < button);
                    let height = (window::BAR_HEIGHT - 1) * scale;
                    let mut pixels = std::vec![0; ((button - end) * height) as usize];
                    view.tile(end, 0, button - end, height, &mut pixels);
                    let background = view.look.palette.background;
                    assert!(pixels.iter().all(|pixel| *pixel == background));
                }
            }
        }
    }
}

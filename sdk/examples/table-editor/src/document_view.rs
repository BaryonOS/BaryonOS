//! The title of the open file, its questions and its menu around the [`Frame`] with
//! the cells, in the colours of the system theme.
use crate::{
    document::{Action, Ask, Document, Notice, Target},
    render::{Frame, Look},
};
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::volume::Error;
use nieuw_os_graphics::{
    icon::orbital::Symbol,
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
use volume_core::Status;

const PANEL_WIDTH: u32 = 400;
const TITLE_SYMBOL: u32 = 24;

/// The words of Files where Files has them.
pub fn words(notice: Notice, l: &Labels) -> &'static str {
    match notice {
        Notice::ReadOnly => l.editor_read_only,
        Notice::Unsaved => l.editor_unsaved,
        Notice::Saving => l.fs_saving,
        Notice::Saved => l.fs_saved_device,
        Notice::Reopen => l.sheets_reopen,
        Notice::Conflict => l.fs_conflict_compact,
        Notice::Uncertain => l.fs_storage_uncertain,
        Notice::NotText => l.fs_invalid_utf8_compact,
        Notice::NoTable => l.sheets_no_table,
        Notice::TooLarge => l.fs_content_too_large_compact,
        Notice::Damaged => l.fs_protected_damaged_compact,
        Notice::Failed(Error::Closed) => l.fs_storage_closed_compact,
        Notice::Failed(Error::Service(Status::Full)) => l.fs_full_compact,
        Notice::Failed(Error::Service(Status::Quota)) => l.fs_quota_compact,
        Notice::Failed(Error::Service(Status::Io)) => l.fs_io_failed_compact,
        Notice::Failed(_) => l.fs_failed_compact,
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
        Action::Save => (Some(Symbol::Check), l.editor_save),
        Action::Keep if ask == Some(Ask::Conflict) => (Some(Symbol::Back), l.sheets_keep),
        Action::Keep => (Some(Symbol::Back), l.editor_cancel),
        Action::Discard => (None, l.editor_discard),
        Action::ReadNew => (None, l.sheets_read_new),
        // As in Files.
        Action::Menu => (None, "···"),
        Action::InsertRow => (None, l.sheets_insert_row),
        Action::InsertColumn => (None, l.sheets_insert_column),
        Action::DeleteRow => (None, l.sheets_delete_row),
        Action::DeleteColumn => (None, l.sheets_delete_column),
        Action::Undo => (None, l.undo),
        Action::Redo => (None, l.redo),
    }
}

pub struct View<'a> {
    cells: Option<Frame<'a>>,
    look: Look,
    sample: bool,
    name: &'a str,
    notice: Option<Notice>,
    ask: Option<Ask>,
    actions: &'static [Action],
    focus: Action,
    /// Undo and redo have nothing to do.
    unavailable: [Option<Action>; 2],
    width: u32,
    height: u32,
    scale: u32,
}

impl<'a> View<'a> {
    /// `width`/`height`/`scale` are the physical surface size and UI scale (1 or 2).
    pub fn new<T: Transport>(
        document: &'a Document<'_, T>,
        width: u32,
        height: u32,
        scale: u32,
    ) -> Self {
        let scale = scale.max(1);
        let sample = document.is_sample();
        let bar = window::BAR_HEIGHT * scale;
        // No half-hidden cells behind a question, as in Files.
        let shown = sample || document.is_open();
        let shown = shown && matches!(document.ask(), None | Some(Ask::Menu));
        Self {
            cells: shown
                .then(|| Frame::new(document.cells(), width, height.saturating_sub(bar), scale)),
            look: document.look(),
            sample,
            // Only the test profile has the sample, so its name is not translated.
            name: document
                .name()
                .unwrap_or(if sample { "Sample table" } else { UI.sheets }),
            notice: document.notice(),
            ask: document.ask(),
            actions: document.actions(),
            focus: document.focus(),
            unavailable: [Action::Undo, Action::Redo]
                .map(|action| (!document.is_available(action)).then_some(action)),
            width: width / scale,
            height: height / scale,
            scale,
        }
    }

    fn font(&self, size: Size, weight: Weight) -> Font {
        Font::new(size, weight, self.scale == 2)
    }

    fn physical(&self, x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect::new(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            width * self.scale,
            height * self.scale,
        )
    }

    /// The panel of the menu, at the bottom.
    fn menu(&self) -> (u32, u32, u32, u32) {
        let rows = self.actions.len().div_ceil(2) as u32;
        let height =
            2 * tokens::SPACE_2 + rows * (button::HEIGHT + tokens::SPACE_3) - tokens::SPACE_3;
        let width = self
            .width
            .saturating_sub(2 * tokens::SPACE_2)
            .min(PANEL_WIDTH);
        (
            (self.width - width) / 2,
            self.height.saturating_sub(height + tokens::SPACE_2),
            width,
            height,
        )
    }

    /// Left edge and width of the panel of a question.
    fn panel(&self) -> (u32, u32) {
        let width = self
            .width
            .saturating_sub(2 * tokens::SPACE_4)
            .min(PANEL_WIDTH);
        ((self.width - width) / 2, width)
    }

    fn button(&self, index: usize) -> Rect {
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
                    + text.div_ceil(self.scale)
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
            let (x, y, width, _) = self.menu();
            let (index, inner) = (index as u32, width - 2 * tokens::SPACE_2);
            let half = (inner - tokens::SPACE_3) / 2;
            // The last choice, which closes the menu, has a row of its own.
            let last = index + 1 == self.actions.len() as u32;
            return self.physical(
                x + tokens::SPACE_2 + index % 2 * (half + tokens::SPACE_3),
                y + tokens::SPACE_2 + index / 2 * (button::HEIGHT + tokens::SPACE_3),
                if last { inner } else { half },
                button::HEIGHT,
            );
        }
        let (x, width) = self.panel();
        self.physical(
            x + tokens::SPACE_4,
            window::BAR_HEIGHT
                + 2 * tokens::SPACE_4
                + 3 * tokens::TYPE_BODY_LINE
                + tokens::SPACE_4
                + index as u32 * (button::HEIGHT + tokens::SPACE_3),
            width - 2 * tokens::SPACE_4,
            button::HEIGHT,
        )
    }

    /// The choice or the cell at a physical position.
    pub fn hit(&self, x: u32, y: u32) -> Option<Target> {
        let at = (0..self.actions.len()).find(|i| self.button(*i).contains(x as i32, y as i32));
        if let Some(at) = at {
            return Some(Target::Action(self.actions[at]));
        }
        let cells = self.cells.as_ref()?;
        let at = cells.cell(x, y.checked_sub(window::BAR_HEIGHT * self.scale)?)?;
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
        }
        if y < bar {
            self.bar(&mut canvas);
        }
        if let Some(ask) = self.ask {
            self.question(&mut canvas, ask);
        }
        for (index, action) in self.actions.iter().enumerate() {
            let rect = self.button(index);
            if canvas.bounds().intersects(grown(rect, 4 * self.scale)) {
                self.choice(&mut canvas, rect, *action);
            }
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
        let symbol_x = window::BAR_INSET_START;
        let x = symbol_x + TITLE_SYMBOL + window::BAR_GAP;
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
        let status = match self.notice {
            Some(notice) => Some(words(notice, &UI)),
            None if self.cells.is_none() && self.ask.is_none() => Some(UI.sheets_empty),
            None => self.sample.then_some(UI.unsaved),
        };
        let at = |y| (y * self.scale) as i32;
        let mut line = |y, text, font, color| {
            canvas.text(at(x), at(y), text, font, color);
        };
        // A name without a line below it is in the middle.
        let y = match status {
            Some(_) => tokens::SPACE_2,
            None => (window::BAR_HEIGHT - tokens::TYPE_BODY_DENSE_LINE) / 2,
        };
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
                self.font(Size::Small, Weight::Regular),
                self.look.palette.muted,
            );
        }
    }

    fn raised(&self, canvas: &mut Canvas<'_>, panel: Rect) {
        let radius = tokens::RADIUS_WINDOW * self.scale;
        canvas.rounded_rect(panel, radius, self.look.raised);
        canvas.stroke_rounded_rect(panel, radius, self.scale, self.look.line_strong);
    }

    fn question(&self, canvas: &mut Canvas<'_>, ask: Ask) {
        if ask == Ask::Menu {
            let (x, y, width, height) = self.menu();
            return self.raised(canvas, self.physical(x, y, width, height));
        }
        let (x, width) = self.panel();
        let top = window::BAR_HEIGHT + tokens::SPACE_4;
        let count = self.actions.len() as u32;
        let height = 3 * tokens::SPACE_4 + 3 * tokens::TYPE_BODY_LINE - tokens::SPACE_3
            + count * (button::HEIGHT + tokens::SPACE_3);
        self.raised(canvas, self.physical(x, top, width, height));
        let (heading, body) = match (ask, self.notice) {
            (Ask::Conflict, _) => (self.name, UI.fs_conflict),
            (Ask::Close, Some(notice)) if !self.actions.contains(&Action::Save) => {
                (UI.editor_unsaved, words(notice, &UI))
            }
            _ => (UI.editor_unsaved, UI.editor_save_or_discard),
        };
        let (left, mut y) = (x + tokens::SPACE_4, top + tokens::SPACE_4);
        let width = (width - 2 * tokens::SPACE_4) * self.scale;
        let strong = self.font(Size::Body, Weight::Semibold);
        let plain = self.font(Size::Body, Weight::Regular);
        let mut line = |text: &str, font| {
            canvas.text(
                (left * self.scale) as i32,
                (y * self.scale) as i32,
                text,
                font,
                self.look.palette.text,
            );
            y += tokens::TYPE_BODY_LINE;
        };
        line(heading, strong);
        let mut rest = body;
        while !rest.is_empty() {
            let (first, next) = wrap(rest, plain, width);
            line(first, plain);
            rest = next;
        }
    }

    fn choice(&self, canvas: &mut Canvas<'_>, rect: Rect, action: Action) {
        let scale = self.scale;
        let (symbol, label) = choice(action, self.ask, &UI);
        let radius = button::RADIUS * scale;
        // The button in the title covers the end of a long name.
        canvas.fill_rect(
            rect,
            if self.ask.is_some() {
                self.look.raised
            } else {
                self.look.palette.background
            },
        );
        let ink = if action == Action::Save {
            canvas.rounded_rect(rect, radius, self.look.primary);
            self.look.primary_text
        } else {
            let fill = self.look.secondary;
            canvas.translucent_rounded_rect(rect, radius, rgb(fill), (fill >> 24) as u8);
            // Without an outline as well: the colours of the text can be alike.
            if self.unavailable.contains(&Some(action)) {
                self.look.disabled
            } else {
                canvas.stroke_rounded_rect(rect, radius, scale, self.look.line_strong);
                self.look.palette.text
            }
        };
        if self.ask.is_some() && action == self.focus {
            canvas.stroke_rounded_rect(
                grown(rect, 4 * scale),
                radius + 4 * scale,
                2 * scale,
                self.look.palette.accent,
            );
        }
        // Two choices of the menu stand beside each other.
        let (inset, size) = if self.ask == Some(Ask::Menu) {
            (tokens::SPACE_2, Size::Small)
        } else {
            (button::INSET, Size::Body)
        };
        let mut x = rect.x + (inset * scale) as i32;
        if let Some(symbol) = symbol {
            let size = button::ICON * scale;
            let y = rect.y + ((rect.height - size) / 2) as i32;
            canvas.symbol(Rect::new(x, y, size, size), symbol, ink);
            x += ((button::ICON + button::GAP) * scale) as i32;
        }
        let font = self.font(size, Weight::Semibold);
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
fn wrap(text: &str, font: Font, width: u32) -> (&str, &str) {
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
    use super::*;
    use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH};

    #[test]
    fn only_a_choice_that_loses_text_has_no_symbol() {
        for l in [&ENGLISH, &DUTCH] {
            for ask in [Ask::Close, Ask::Conflict] {
                for (action, loses) in [
                    (Action::Save, false),
                    (Action::Keep, false),
                    (Action::Discard, true),
                    (Action::ReadNew, true),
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
                l.fs_conflict,
                l.editor_save_or_discard,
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
}

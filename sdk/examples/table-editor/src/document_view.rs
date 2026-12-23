//! The title of the open file and its questions, in Orbital tokens, around the
//! unchanged [`Frame`]. The first line of that frame names the built-in sample,
//! so it is drawn only for the sample.
use crate::{
    document::{Action, Ask, Document, Notice},
    render::Frame,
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
        dark as color,
    },
    Canvas, Rect,
};
use volume_core::Status;

/// The hidden first line of `Frame`.
const SAMPLE_LINE: u32 = 12;
const PANEL_WIDTH: u32 = 400;
const TITLE_SYMBOL: u32 = 24;

/// The words of Files where Files has them.
pub fn words(notice: Notice, l: &Labels) -> &'static str {
    match notice {
        Notice::ReadOnly => l.editor_read_only,
        Notice::Unsaved => l.editor_unsaved,
        Notice::Saving => l.fs_saving,
        Notice::Saved => l.fs_saved_device,
        Notice::Reopen => l.sheets_reopen(),
        Notice::Conflict => l.fs_conflict_compact,
        Notice::Uncertain => l.fs_storage_uncertain,
        Notice::NotText => l.fs_invalid_utf8_compact,
        Notice::NoTable => l.sheets_no_table(),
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

/// A choice that loses text has full words and no symbol.
pub fn choice(action: Action, ask: Option<Ask>, l: &Labels) -> (Option<Symbol>, &'static str) {
    match action {
        Action::Save => (Some(Symbol::Check), l.editor_save),
        Action::Keep if ask == Some(Ask::Conflict) => (Some(Symbol::Back), l.sheets_keep()),
        Action::Keep => (Some(Symbol::Back), l.editor_cancel),
        Action::Discard => (None, l.editor_discard),
        Action::ReadNew => (None, l.sheets_read_new()),
    }
}

pub struct View<'a> {
    cells: Option<Frame<'a>>,
    sample: bool,
    name: &'a str,
    notice: Option<Notice>,
    ask: Option<Ask>,
    actions: &'static [Action],
    focus: Action,
    width: u32,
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
        let hidden = if sample {
            0
        } else {
            (window::BAR_HEIGHT - SAMPLE_LINE) * scale
        };
        // No half-hidden cells behind a question, as in Files.
        let shown = sample || document.is_open() && document.ask().is_none();
        Self {
            cells: shown.then(|| {
                Frame::new(
                    document.cells(),
                    width,
                    height.saturating_sub(hidden),
                    scale,
                )
            }),
            sample,
            name: document.name().unwrap_or(UI.sheets),
            notice: document.notice(),
            ask: document.ask(),
            actions: document.actions(),
            focus: document.focus(),
            width: width / scale,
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
            let (_, label) = choice(self.actions[index], None, &UI);
            let text = self.font(Size::Body, Weight::Semibold).measure(label);
            let width = 2 * button::INSET + button::ICON + button::GAP + text.div_ceil(self.scale);
            return self.physical(
                self.width.saturating_sub(width + window::BAR_INSET_END),
                (window::BAR_HEIGHT - button::HEIGHT) / 2,
                width,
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

    /// The choice at a physical position.
    pub fn hit(&self, x: u32, y: u32) -> Option<Action> {
        let at = (0..self.actions.len()).find(|i| self.button(*i).contains(x as i32, y as i32))?;
        Some(self.actions[at])
    }

    /// Fill a row-major `width` x `height` tile whose top-left is (`x`, `y`).
    pub fn tile(&self, x: u32, y: u32, width: u32, height: u32, out: &mut [u32]) {
        if self.sample {
            if let Some(cells) = &self.cells {
                cells.tile(x, y, width, height, out);
            }
            return;
        }
        let rect = Rect::new(x as i32, y as i32, width, height);
        let Ok(mut canvas) = Canvas::new(rect, out) else {
            return;
        };
        canvas.clear(rgb(color::COLOR_SURFACE));
        let bar = window::BAR_HEIGHT * self.scale;
        if let Some(cells) = &self.cells {
            for at in y.max(bar)..y + height {
                for x in x..x + width {
                    let below = at - bar + SAMPLE_LINE * self.scale;
                    canvas.pixel(x as i32, at as i32, cells.pixel(x, below));
                }
            }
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
            rgb(color::COLOR_SURFACE_PANEL),
        );
        canvas.fill_rect(
            self.physical(0, window::BAR_HEIGHT - 1, self.width + 1, 1),
            rgb(color::COLOR_LINE),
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
            rgb(color::COLOR_TEXT),
        );
        let at = |y| (y * self.scale) as i32;
        let mut line = |y, text, font, color| {
            canvas.text(at(x), at(y), text, font, rgb(color));
        };
        line(
            tokens::SPACE_2,
            self.name,
            self.font(Size::Body, Weight::Semibold),
            color::COLOR_TEXT,
        );
        let status = match self.notice {
            Some(notice) => words(notice, &UI),
            None if self.cells.is_none() && self.ask.is_none() => UI.sheets_empty(),
            None => return,
        };
        line(
            tokens::SPACE_2 + tokens::TYPE_BODY_DENSE_LINE,
            status,
            self.font(Size::Small, Weight::Regular),
            color::COLOR_TEXT_MUTED,
        );
    }

    fn question(&self, canvas: &mut Canvas<'_>, ask: Ask) {
        let (x, width) = self.panel();
        let top = window::BAR_HEIGHT + tokens::SPACE_4;
        let count = self.actions.len() as u32;
        let height = 3 * tokens::SPACE_4 + 3 * tokens::TYPE_BODY_LINE - tokens::SPACE_3
            + count * (button::HEIGHT + tokens::SPACE_3);
        let panel = self.physical(x, top, width, height);
        canvas.rounded_rect(
            panel,
            tokens::RADIUS_WINDOW * self.scale,
            rgb(color::COLOR_SURFACE_RAISED),
        );
        canvas.stroke_rounded_rect(
            panel,
            tokens::RADIUS_WINDOW * self.scale,
            self.scale,
            rgb(color::COLOR_LINE_STRONG),
        );
        let (heading, body) = match (ask, self.notice) {
            (Ask::Conflict, _) => (self.name, UI.fs_conflict),
            (Ask::Close, Some(notice)) if !self.actions.contains(&Action::Save) => {
                (UI.editor_unsaved, words(notice, &UI))
            }
            (Ask::Close, _) => (UI.editor_unsaved, UI.editor_save_or_discard),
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
                rgb(color::COLOR_TEXT),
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
            rgb(if self.ask.is_some() {
                color::COLOR_SURFACE_RAISED
            } else {
                color::COLOR_SURFACE_PANEL
            }),
        );
        let ink = if action == Action::Save {
            canvas.rounded_rect(rect, radius, rgb(color::COLOR_BUTTON_PRIMARY_BG_START));
            color::COLOR_BUTTON_PRIMARY_TEXT
        } else {
            let fill = color::COLOR_BUTTON_SECONDARY_BG;
            canvas.translucent_rounded_rect(rect, radius, rgb(fill), (fill >> 24) as u8);
            canvas.stroke_rounded_rect(rect, radius, scale, rgb(color::COLOR_LINE_STRONG));
            color::COLOR_TEXT
        };
        if self.ask.is_some() && action == self.focus {
            canvas.stroke_rounded_rect(
                grown(rect, 4 * scale),
                radius + 4 * scale,
                2 * scale,
                rgb(color::COLOR_FOCUS),
            );
        }
        let mut x = rect.x + (button::INSET * scale) as i32;
        if let Some(symbol) = symbol {
            let size = button::ICON * scale;
            let y = rect.y + ((rect.height - size) / 2) as i32;
            canvas.symbol(Rect::new(x, y, size, size), symbol, rgb(ink));
            x += ((button::ICON + button::GAP) * scale) as i32;
        }
        let font = self.font(Size::Body, Weight::Semibold);
        let y = rect.y + (rect.height.saturating_sub(font.height()) / 2) as i32;
        canvas.text(x, y, label, font, rgb(ink));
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

//! The panel that shows what a newer version changes, with the choices below it.
use crate::{
    document::{Action, Notice},
    document_view::{words, wrap},
    editor::Editor,
    render::{fit, write, Line, Look, MARK},
    review::{Again, Review},
};
use core::fmt::Write;
use nieuw_os_graphics::{
    icon::orbital::Symbol,
    scale::Scale,
    text::{labels::UI, Size, Weight},
    tokens::{
        self,
        component::{button, window},
    },
    Canvas, Rect,
};
use nieuw_os_spreadsheet::Address;

const WIDTH: u32 = 480;
const BOX: u32 = 20;
/// Button rows never need more: there are three buttons.
const BUTTONS: usize = 5;

/// How much of the usual room a low window takes away.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd)]
enum Tight {
    No,
    /// Over the title of the window, with narrow edges.
    Edges,
    /// And with small words.
    Words,
    /// And what the person must know in the place of the heading.
    Heading,
    /// And that in its shortest form.
    Least,
}

impl Tight {
    fn size(self) -> Size {
        if self < Self::Words {
            Size::Body
        } else {
            Size::Small
        }
    }
    fn line(self) -> u32 {
        match self {
            Self::No => tokens::TYPE_BODY_LINE,
            Self::Edges => tokens::TYPE_BODY_DENSE_LINE,
            _ => tokens::TYPE_CAPTION_LINE,
        }
    }
    /// Three lines of buttons, as most languages need, leave room for the warning.
    fn button(self) -> u32 {
        if self < Self::Least {
            button::HEIGHT
        } else {
            28
        }
    }
}

#[derive(Clone, Copy)]
struct Text<'a> {
    text: &'a str,
    strong: bool,
    y: u32,
}

pub(crate) struct Panel<'a> {
    pub review: Option<&'a Review>,
    pub own: &'a Editor,
    bounds: Rect,
    /// In the units of `scale`, like every place below.
    left: u32,
    inner: u32,
    texts: [Option<Text<'a>>; 5],
    /// All of these words in full, also where the window has no room for them.
    pub words: [&'a str; 5],
    /// The height of a line of words, and of one change.
    line: u32,
    row: u32,
    size: Size,
    /// Rows and columns, when the tables have another shape.
    sizes: Option<([Line<96>; 2], u32)>,
    /// The first change in view, how many there are in view and where they start.
    pub rows: (usize, usize, u32),
    pub buttons: [Rect; BUTTONS],
    count: Option<Line<96>>,
    scale: Scale,
}

/// `words` with its two numbers, `{chosen}` or `{own}` and then the other one.
fn numbered(words: &str, first: usize, second: usize) -> Option<Line<96>> {
    let mut line = Line::new();
    let mut rest = words;
    while let Some((before, after)) = rest.split_once('{') {
        let (name, after) = after.split_once('}')?;
        let number = if matches!(name, "chosen" | "own") {
            first
        } else {
            second
        };
        write!(line, "{before}{number}").ok()?;
        rest = after;
    }
    line.write_str(rest).ok()?;
    Some(line)
}

fn counted(review: &Review) -> Option<Line<96>> {
    let (chosen, all) = review.count();
    if chosen == all || chosen == 0 {
        return None;
    }
    numbered(UI.sheets_use_some(), chosen, all)
}

pub(crate) fn sizes(own: &Editor, new: &Editor) -> Option<[Line<96>; 2]> {
    let (own, new) = (own.table(), new.table());
    Some([
        numbered(UI.sheets_rows(), own.rows(), new.rows())?,
        numbered(UI.sheets_columns(), own.columns(), new.columns())?,
    ])
}

impl<'a> Panel<'a> {
    pub fn new(
        about: (Option<&'a Review>, &'a Editor, Option<Notice>),
        (actions, focus): (&[Action], Action),
        size: (u32, u32),
        scale: Scale,
    ) -> Self {
        let mut panel = None;
        for tight in [
            Tight::No,
            Tight::Edges,
            Tight::Words,
            Tight::Heading,
            Tight::Least,
        ] {
            let (next, whole) = Self::laid_out(about, (actions, focus), size, scale, tight);
            panel = Some(next);
            if whole {
                break;
            }
        }
        let panel = panel.unwrap_or_else(|| unreachable!("five forms were tried"));
        if let Some(review) = panel.review {
            review.top.set(panel.rows.0);
            review.seen.set(Some((size, scale)));
        }
        panel
    }

    /// The panel, and whether all its words fit.
    fn laid_out(
        (review, own, notice): (Option<&'a Review>, &'a Editor, Option<Notice>),
        (actions, focus): (&[Action], Action),
        (width, height): (u32, u32),
        scale: Scale,
        tight: Tight,
    ) -> (Self, bool) {
        let strong = scale.font(Size::Body, Weight::Semibold);
        let bold = scale.font(tight.size(), Weight::Semibold);
        let plain = scale.font(tight.size(), Weight::Regular);
        let low = tight != Tight::No;
        let (pad, gap) = if low {
            (tokens::SPACE_2, tokens::SPACE_1)
        } else {
            (tokens::SPACE_4, tokens::SPACE_2)
        };
        let line = tight.line();
        let outer = width
            .saturating_sub(
                2 * if low {
                    tokens::SPACE_1
                } else {
                    tokens::SPACE_4
                },
            )
            .min(WIDTH);
        let mut panel = Self {
            review,
            own,
            bounds: Rect::default(),
            left: (width - outer) / 2 + pad,
            inner: outer - 2 * pad,
            texts: [None; 5],
            words: [""; 5],
            line: tight.line(),
            row: if tight == Tight::No { 32 } else { 28 },
            size: tight.size(),
            sizes: None,
            rows: (0, 0, 0),
            buttons: [Rect::default(); BUTTONS],
            count: review.and_then(counted),
            scale,
        };
        // The buttons first, from the left, with as many lines as they need.
        let mut corners = [(0, 0, 0); BUTTONS];
        let (mut x, mut row) = (0, 0);
        for (place, action) in corners.iter_mut().zip(actions) {
            if matches!(action, Action::Changes | Action::Again) {
                continue;
            }
            let room = scale.cover(strong.measure(panel.label(*action))) + 2 * button::INSET;
            let room = room.min(panel.inner);
            if x != 0 && x + room > panel.inner {
                (x, row) = (0, row + 1);
            }
            *place = (x, row, room);
            x += room + tokens::SPACE_2;
        }
        let foot = (row + 1) * (tight.button() + gap) - gap;

        let changes = review.and_then(Review::changes).map_or(0, <[_]>::len);
        let top = if low {
            tokens::SPACE_1
        } else {
            window::BAR_HEIGHT + tokens::SPACE_2
        };
        let room = height.saturating_sub(top + tokens::SPACE_1 + 2 * pad + foot + gap);
        // What the person must know comes before what helps.
        let shape = review.is_some_and(|r| r.changes().is_none());
        let warning = match review.and_then(|r| r.again) {
            Some(Again::NothingReplaced) => UI.sheets_again_replaced(),
            Some(Again::NothingSaved) => UI.sheets_again_saved(),
            None if review.is_none() => match notice {
                Some(Notice::NoTable) => UI.sheets_newer_not_table(),
                _ => notice.map_or(UI.fs_conflict(), |n| words(n, &UI)),
            },
            // The choice did not fit in one table, and nothing changed.
            None if notice == Some(Notice::TooLarge) => words(Notice::TooLarge, &UI),
            None => "",
        };
        let none = review.is_some_and(|r| !r.takes_any());
        let body = match (review, shape, none) {
            (None, ..) => "",
            (_, true, _) => UI.sheets_other_shape(),
            (_, _, true) => UI.sheets_choose_one(),
            _ => UI.sheets_newer_note(),
        };
        let save = if actions.contains(&Action::SaveMine) {
            UI.sheets_save_mine_note()
        } else {
            ""
        };
        let lead = if changes == 0 {
            ""
        } else {
            UI.sheets_newer_lead()
        };
        // In the order of the panel. The list stands after the third.
        panel.words = [UI.sheets_newer_title(), warning, lead, body, save];
        let body = if tight == Tight::Least && shape {
            UI.sheets_replaces_all()
        } else {
            body
        };
        let known = !warning.is_empty() || shape;
        let heading = if tight >= Tight::Heading && known {
            ""
        } else {
            panel.words[0]
        };
        let texts = [
            (heading, true),
            (warning, true),
            (lead, false),
            (body, none),
            (save, false),
        ];
        let need = |(text, strong): (&str, bool)| {
            let (mut rest, mut lines) = (text, 0);
            while !rest.is_empty() {
                rest = wrap(rest, if strong { bold } else { plain }, panel.inner * scale).1;
                lines += 1;
            }
            lines * line + if lines == 0 { 0 } else { gap }
        };
        // The lowest window needs the room of the sizes for what replacing does.
        let sized = shape && tight < Tight::Heading;
        let list = u32::from(changes != 0) * panel.row + u32::from(sized) * 2 * line + gap;
        let mut left = room.saturating_sub(list);
        let (mut shown, mut whole) = ([false; 5], true);
        // In the lowest window what replacing does stays in view, except while the focus
        // is still on the warning.
        let order = if tight == Tight::Least && shape && focus != Action::Again {
            [0, 3, 1, 4, 2]
        } else {
            [0, 1, 3, 4, 2]
        };
        for slot in order {
            let need = need(texts[slot]);
            shown[slot] = need != 0 && need <= left;
            whole &= need <= left;
            left -= if shown[slot] { need } else { 0 };
            // No room goes to lesser words before these.
            if need > left && !shown[slot] {
                left = 0;
            }
        }
        let visible = (1 + (left / panel.row) as usize).min(changes);
        let first = review.map_or(0, |review| {
            let last = (review.at() + 1).saturating_sub(visible);
            let mut top = review.top.get();
            // A window that grew shows the changes above as well. In the same window
            // words can come and go after a click, and then no line may move.
            if review.seen.get() != Some(((width, height), scale)) {
                top = top.min(changes - visible);
            }
            top.min(review.at()).max(last)
        });

        let mut y = top + pad;
        let mut places = [None; 5];
        let mut after_list = 0;
        for slot in 0..5 {
            if slot == 3 {
                panel.rows = (first, visible, y);
                after_list = y;
                y += visible as u32 * panel.row + if visible == 0 { 0 } else { gap };
                if sized {
                    y += 2 * line + gap;
                }
            }
            if shown[slot] {
                let (text, strong) = texts[slot];
                places[slot] = Some(Text { text, strong, y });
                y += need(texts[slot]);
            }
        }
        panel.texts = places;
        panel.sizes = review
            .filter(|_| sized)
            .and_then(|r| Some((sizes(own, r.stored())?, after_list)));
        for (index, (x, row, room)) in corners.into_iter().enumerate() {
            if room != 0 {
                panel.buttons[index] = panel.physical(
                    panel.left + x,
                    y + row * (tight.button() + gap),
                    room,
                    tight.button(),
                );
            }
        }
        panel.bounds = panel.physical(panel.left - pad, top, outer, y + foot + pad - top);
        (panel, whole)
    }

    fn physical(&self, x: u32, y: u32, width: u32, height: u32) -> Rect {
        let s = self.scale;
        Rect::new(
            (x * s) as i32,
            (y * s) as i32,
            s.span(x, width),
            s.span(y, height),
        )
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// The words on the main button and the way out; the others are the usual ones.
    pub fn label(&self, action: Action) -> &str {
        match (action, self.review) {
            (Action::ReadNew, None) => UI.read_again(),
            (Action::ReadNew, Some(review)) if review.changes().is_none() => {
                UI.sheets_use_version()
            }
            (Action::ReadNew, _) => self
                .count
                .as_ref()
                .map_or(UI.sheets_use_newer(), |line| line.as_str()),
            (Action::SaveMine, _) => UI.sheets_save_mine(),
            (Action::Keep, _) => UI.not_now(),
            _ => "",
        }
    }

    pub fn row(&self, line: usize) -> Rect {
        self.physical(
            self.left,
            self.rows.2 + line as u32 * self.row,
            self.inner,
            self.row,
        )
    }

    /// The change at a physical position.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.rows.1)
            .find(|line| self.row(*line).contains(x, y))
            .map(|line| self.rows.0 + line)
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>, look: &Look, focus: Action) {
        let s = self.scale;
        let bold = s.font(self.size, Weight::Semibold);
        let plain = s.font(self.size, Weight::Regular);
        let room = self.inner * s;
        let at = |x: u32, y: u32| ((x * s) as i32, (y * s) as i32);
        for (slot, text) in self.texts.iter().enumerate() {
            let Some(Text { text, strong, y }) = *text else {
                continue;
            };
            let font = if strong { bold } else { plain };
            let (mut rest, mut line) = (text, 0);
            while !rest.is_empty() {
                let (first, next) = wrap(rest, font, room);
                let place = at(self.left, y + line * self.line);
                write(
                    canvas,
                    place,
                    fit(first, font, room),
                    font,
                    look.palette.text,
                );
                (rest, line) = (next, line + 1);
            }
            if slot == 1 && focus == Action::Again {
                let bounds = self.physical(self.left, y, self.inner, line * self.line);
                ring(canvas, bounds, s, look);
            }
        }
        if let Some((sizes, y)) = &self.sizes {
            for (index, size) in sizes.iter().enumerate() {
                let shown = fit(size.as_str(), bold, room);
                let place = at(self.left, *y + index as u32 * self.line);
                write(canvas, place, shown, bold, look.palette.text);
            }
        }
        let Some((review, changes)) = self.review.and_then(|r| Some((r, r.changes()?))) else {
            return;
        };
        // Where the focus is in a list that is longer than the window.
        if let Some(Text { text, y, .. }) = self.texts[0].filter(|_| self.rows.1 < changes.len()) {
            let mut place = Line::<96>::new();
            let _ = write!(place, "{} / {}", review.at() + 1, changes.len());
            let width = plain.measure(place.as_str());
            if bold.measure(text) + width + tokens::SPACE_3 * s <= room {
                let x = (self.left * s + room - width) as i32;
                let shown = (place.as_str(), false);
                write(canvas, (x, at(0, y).1), shown, plain, look.palette.muted);
            }
        }
        let bold = s.font(Size::Body, Weight::Semibold);
        for line in 0..self.rows.1 {
            let index = self.rows.0 + line;
            let bounds = self.row(line);
            let Some(change) = changes
                .get(index)
                .filter(|_| bounds.intersects(canvas.bounds()))
            else {
                continue;
            };
            let y = self.rows.2 + line as u32 * self.row;
            let mark = self.physical(self.left + 4, y + (self.row - BOX) / 2, BOX, BOX);
            let radius = tokens::SPACE_1 * s;
            if change.take {
                canvas.rounded_rect(mark, radius, look.primary);
                canvas.symbol(mark, Symbol::Check, look.primary_text);
            } else {
                canvas.stroke_rounded_rect(mark, radius, 1 * s, look.line_strong);
            }
            if focus == Action::Changes && index == review.at() {
                ring(canvas, mark, s, look);
            }
            let y = bounds.y + (bounds.height.saturating_sub(bold.height()) / 2) as i32;
            let mut x = ((self.left + 4 + BOX + tokens::SPACE_3) * s) as i32;
            let end = bounds.x + bounds.width as i32;
            let (row, column) = change.cell();
            let mut name = Line::<96>::new();
            if let Some(address) = Address::new(column, row + 1) {
                let _ = write!(name, "{address}");
            }
            let space = (tokens::SPACE_3 * s) as i32;
            x += write(
                canvas,
                (x, y),
                (name.as_str(), false),
                bold,
                look.palette.text,
            ) as i32
                + space;
            let own = self.own.table().cell(row, column).unwrap_or("");
            let new = review.stored().table().cell(row, column).unwrap_or("");
            let half = ((end - x - space) / 2).max(0) as u32;
            // The value that goes has a line through it, whichever it is.
            for (value, other, goes) in [(own, new, change.take), (new, own, !change.take)] {
                x += self.value(canvas, (x, y), (value, other), half, goes, look) as i32 + space;
            }
        }
    }

    fn value(
        &self,
        canvas: &mut Canvas<'_>,
        (x, y): (i32, i32),
        (value, other): (&str, &str),
        room: u32,
        goes: bool,
        look: &Look,
    ) -> u32 {
        let font = self.scale.font(Size::Body, Weight::Regular);
        let color = if goes || value.is_empty() {
            look.palette.muted
        } else {
            look.palette.text
        };
        let mut width = 0;
        let mut text = if value.is_empty() {
            UI.empty_short()
        } else {
            value
        };
        if font.measure(text) > room {
            // Two long values can begin the same: show where they differ.
            let same = value.chars().zip(other.chars());
            let same = same.take_while(|(a, b)| a == b).count().saturating_sub(4);
            let mark = font.measure(MARK);
            let starts = value.char_indices().take(same + 1).map(|(at, _)| at);
            // As much of the beginning as the room has after the difference.
            let from = starts
                .clone()
                .find(|at| mark + font.measure(&value[*at..]) <= room)
                .or(starts.last());
            if let Some(at) = from.filter(|at| *at != 0) {
                width = write(canvas, (x, y), (MARK, false), font, color);
                text = &value[at..];
            }
        }
        let shown = fit(text, font, room.saturating_sub(width));
        width += write(canvas, (x + width as i32, y), shown, font, color);
        if goes {
            let middle = y + (font.height() / 2) as i32;
            canvas.fill_rect(Rect::new(x, middle, width, 1 * self.scale), color);
        }
        width
    }
}

fn ring(canvas: &mut Canvas<'_>, around: Rect, s: Scale, look: &Look) {
    let out = 3 * s;
    let bounds = Rect::new(
        around.x - out as i32,
        around.y - out as i32,
        around.width + 2 * out,
        around.height + 2 * out,
    );
    canvas.stroke_rounded_rect(
        bounds,
        tokens::SPACE_1 * s + out,
        2 * s,
        look.palette.accent,
    );
}

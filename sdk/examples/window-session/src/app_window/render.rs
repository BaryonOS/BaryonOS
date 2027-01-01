//! One layout of the question for the picture, the pointer and assistive technology.
use super::{Control, Shown, Stage, WINDOWS};
use crate::{
    apps,
    install::render::wrap,
    question::quote,
    settings::Theme,
    shell::{entry_label, TextBuf},
};
use core::fmt::Write;
use nieuw_os_graphics::{
    blend,
    icon::orbital::Symbol,
    mark,
    text::labels::UI,
    tokens::{component::button_large as button, contrast, dark, light},
    Canvas, Font, Rect, Size, Weight,
};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use ui_core::semantics::{Node, Rect as Bounds, Role, States};

const WIDTH: u32 = 520;
/// Between the window and the edge of the screen.
const MARGIN: u32 = 12;
const TOP: u32 = 18;
const SIDE: u32 = 20;
const GAP: u32 = 14;
const SIGN: u32 = 40;
/// A button that waits for the quiet second.
const DIMMED: u8 = 140;
/// How much of the screen behind the question stays: 20 percent.
pub const SHADE: u8 = 204;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    By,
    Heading,
    Text,
    /// `true`: also save.
    Right(bool),
    /// Around the two items after it.
    Card,
    Name,
    Newest,
    Quiet,
    Button(Control),
}
#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub kind: Kind,
    pub bounds: Rect,
    pub text: &'a str,
}
pub struct View<'a> {
    pub shown: &'a Shown,
    pub now: u64,
    /// Percent of the normal text size.
    pub text: u16,
    /// Nothing moves: the quiet line is there when the second is over.
    pub still: bool,
    pub screen: (u32, u32, u32),
}
struct Colors {
    panel: u32,
    ink: u32,
    muted: u32,
    gold: u32,
    main: u32,
    on_main: u32,
    edge: u32,
}
fn colors(theme: Theme) -> Colors {
    macro_rules! of {
        ($theme:ident, $gold:ident) => {
            Colors {
                panel: $theme::HORIZON_PANEL,
                ink: $theme::HORIZON_INK,
                muted: $theme::HORIZON_MUTED,
                gold: $theme::$gold,
                main: $theme::HORIZON_ACCENT,
                on_main: $theme::HORIZON_BG,
                edge: $theme::HORIZON_LINE_STRONG,
            }
        };
    }
    let c = match theme {
        Theme::Dark => of!(dark, HORIZON_KEYS_FOCUS),
        Theme::Light => of!(light, HORIZON_KEYS_FOCUS),
        Theme::Contrast => of!(contrast, HORIZON_INK),
    };
    let rgb = |color| color & (u32::MAX >> 8);
    Colors {
        panel: rgb(c.panel),
        ink: rgb(c.ink),
        muted: rgb(c.muted),
        gold: rgb(c.gold),
        main: rgb(c.main),
        on_main: rgb(c.on_main),
        edge: rgb(c.edge),
    }
}
/// `pattern` with the name of the app in it.
pub(crate) fn about(pattern: &str, app: u8) -> TextBuf<256> {
    let name = WINDOWS
        .get(usize::from(app))
        .and_then(|window| apps::window_slot(*window))
        .map_or("?", |slot| slot.label());
    let mut line = TextBuf::new();
    let (before, after) = pattern.split_once("{app}").unwrap_or((pattern, ""));
    let _ = write!(line, "{before}{name}{after}");
    line
}
impl View<'_> {
    fn font(&self, kind: Kind) -> Font {
        let (size, weight) = match kind {
            Kind::Heading => (Size::Title, Weight::Semibold),
            Kind::By | Kind::Newest => (Size::Small, Weight::Regular),
            Kind::Name | Kind::Button(_) => (Size::Body, Weight::Semibold),
            _ => (Size::Body, Weight::Regular),
        };
        Font::new(size, weight, self.screen.2 == 2).percent(self.text)
    }
    fn words(&self, control: Control) -> &'static str {
        match control {
            Control::Give => UI.doc_give(),
            Control::Other if self.shown.has_proposal() => UI.doc_other(),
            Control::Other => UI.doc_files(),
            Control::Nothing => UI.doc_nothing(),
            Control::Later => UI.doc_later(),
            Control::Ok => UI.doc_ok(),
        }
    }
    /// Every item in reading order, from `y` down; returns where it ends.
    fn content(&self, x: i32, mut y: i32, width: u32, out: &mut dyn FnMut(Item<'_>)) -> i32 {
        let s = self.screen.2;
        let px = |value: u32| (value * s) as i32;
        let state = &self.shown.state;
        let failed = self.shown.stage == Stage::Failed;
        let mut lines = |y: &mut i32, kind, left: u32, text: &str| {
            let font = self.font(kind);
            wrap(font, text, width - left, |text| {
                let bounds = Rect::new(x + left as i32, *y, width - left, font.height());
                out(Item { kind, bounds, text });
                *y += font.height() as i32;
            });
        };
        lines(&mut y, Kind::By, 24 * s, UI.doc_by());
        y += px(GAP);
        let (top, beside) = (y, (SIGN + GAP) * s);
        if failed {
            lines(&mut y, Kind::Heading, beside, UI.doc_failed());
        } else {
            let heading = about(UI.doc_ask(), state.app);
            lines(&mut y, Kind::Heading, beside, heading.as_str());
            y += px(4);
            let right = if state.save {
                UI.doc_save()
            } else {
                UI.doc_look()
            };
            lines(&mut y, Kind::Right(state.save), beside + 26 * s, right);
        }
        y = y.max(top + px(SIGN)) + px(GAP);
        if self.shown.changed && !failed {
            lines(&mut y, Kind::Text, 0, UI.doc_changed());
            y += px(GAP);
        }
        if self.shown.has_proposal() {
            let mut name = TextBuf::<256>::new();
            let real = core::str::from_utf8(state.name())
                .ok()
                .filter(|name| !name.is_empty());
            match real {
                Some(real) => quote(real, &mut name),
                None => name.set(UI.doc_unverified()),
            }
            let (bold, small) = (self.font(Kind::Name), self.font(Kind::Newest));
            let newest = !failed && real.is_some();
            let (left, inner) = (x + beside as i32 + px(GAP), width - beside - 2 * GAP * s);
            let mut text = bold.height() as i32;
            if newest {
                wrap(small, UI.doc_newest(), inner, |_| {
                    text += small.height() as i32
                });
            }
            let high = text.max(px(SIGN)) + px(2 * GAP);
            let row = y + (high - text) / 2;
            let mut put = |kind, bounds, text: &str| out(Item { kind, bounds, text });
            put(Kind::Card, Rect::new(x, y, width, high as u32), "");
            put(
                Kind::Name,
                Rect::new(left, row, inner, bold.height()),
                name.as_str(),
            );
            let mut below = row + bold.height() as i32;
            if newest {
                wrap(small, UI.doc_newest(), inner, |text| {
                    let bounds = Rect::new(left, below, inner, small.height());
                    put(Kind::Newest, bounds, text);
                    below += small.height() as i32;
                });
            }
            y += high + px(GAP);
        }
        let mut lines = |y: &mut i32, text: &str| {
            let font = self.font(Kind::Text);
            wrap(font, text, width, |text| {
                let bounds = Rect::new(x, *y, width, font.height());
                let kind = Kind::Text;
                out(Item { kind, bounds, text });
                *y += font.height() as i32;
            });
            *y += px(GAP);
        };
        if failed {
            lines(&mut y, UI.doc_given_none());
        } else {
            if !self.shown.has_proposal() {
                lines(&mut y, UI.doc_none());
            }
            lines(&mut y, about(UI.doc_until(), state.app).as_str());
            out(Item {
                kind: Kind::Quiet,
                bounds: Rect::new(x, y, width, 3 * s),
                text: "",
            });
            y += px(3 + GAP);
        }
        let mut left = x;
        for &control in self.shown.controls() {
            let (kind, text) = (Kind::Button(control), self.words(control));
            let font = self.font(kind);
            let wide = (font.measure(text) + 2 * button::INSET * s).min(width);
            let high = (button::HEIGHT * s).max(font.height() + 16 * s);
            if left > x && left + wide as i32 > x + width as i32 {
                left = x;
                y += high as i32 + px(8);
            }
            out(Item {
                kind,
                bounds: Rect::new(left, y, wide, high),
                text,
            });
            left += wide as i32 + px(8);
            if Some(&control) == self.shown.controls().last() {
                y += high as i32;
            }
        }
        y
    }
    /// The window. One that is higher than the screen moves up to show the place of the
    /// keyboard.
    pub fn panel(&self) -> Rect {
        let (width, height, s) = self.screen;
        // The card has the largest inset. Leave room for its text before laying out any items.
        if !matches!(s, 1 | 2) || width / s <= 2 * (MARGIN + SIDE) + SIGN + 3 * GAP {
            return Rect::new(0, 0, 0, 0);
        }
        let wide = (WIDTH * s).min(width - 2 * MARGIN * s);
        let inner = wide - 2 * SIDE * s;
        let mut focus = None;
        let focused = self.shown.focused();
        let end = self.content(0, (TOP * s) as i32, inner, &mut |item| {
            let here = match item.kind {
                Kind::Button(control) => focused == Some(control),
                Kind::Card => self.shown.focus == 1,
                // The heading is at the top, where the window begins.
                _ => false,
            };
            if here {
                focus = Some(item.bounds.y + item.bounds.height as i32);
            }
        });
        let (high, margin) = (end as u32 + SIDE * s, (MARGIN * s) as i32);
        let room = height as i32 - 2 * margin;
        let y = if high as i32 <= room {
            (height as i32 * 12 / 100).min(height as i32 - margin - high as i32)
        } else {
            margin - (focus.unwrap_or(0) + (SIDE * s) as i32 - room).max(0)
        };
        Rect::new((width - wide) as i32 / 2, y, wide, high)
    }
    pub fn items(&self, out: &mut dyn FnMut(Item<'_>)) {
        let (p, s) = (self.panel(), self.screen.2);
        if p.width == 0 {
            return;
        }
        let (x, y) = (p.x + (SIDE * s) as i32, p.y + (TOP * s) as i32);
        self.content(x, y, p.width - 2 * SIDE * s, out);
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<Control> {
        let mut found = None;
        self.items(&mut |item| {
            if let Kind::Button(control) = item.kind {
                if item.bounds.contains(x, y) {
                    found = Some(control);
                }
            }
        });
        found
    }
    pub fn draw(&self, c: &mut Canvas<'_>, theme: Theme) {
        let s = self.screen.2;
        let px = |value: u32| (value * s) as i32;
        let pal = colors(theme);
        let p = self.panel();
        if p.width == 0 {
            return;
        }
        c.rounded_rect(p, 24 * s, pal.panel);
        c.stroke_rounded_rect(p, 24 * s, s, pal.edge);
        let app = WINDOWS.get(usize::from(self.shown.state.app));
        let app = apps::symbol(app.copied().unwrap_or(usize::MAX));
        let (mut marked, mut signed, mut first) = (false, false, true);
        self.items(&mut |item| {
            let (r, font) = (item.bounds, self.font(item.kind));
            let sign = |x, y, side: u32| Rect::new(x, y, side * s, side * s);
            match item.kind {
                Kind::Heading => {
                    if !core::mem::replace(&mut signed, true) {
                        let tile = sign(r.x - px(SIGN + GAP), r.y, SIGN);
                        let around = Rect::new(tile.x, tile.y, tile.width, tile.height + 4 * s);
                        c.app_tile(tile, s, app, around);
                    }
                    c.text(r.x, r.y, item.text, font, pal.ink);
                }
                Kind::Right(save) => {
                    let symbol = if save {
                        Symbol::Drawing
                    } else {
                        Symbol::Visible
                    };
                    if core::mem::take(&mut first) {
                        let y = r.y + (r.height as i32 - px(18)) / 2;
                        c.symbol(sign(r.x - px(26), y, 18), symbol, pal.gold);
                    }
                    c.text(r.x, r.y, item.text, font, pal.ink);
                }
                Kind::Text => {
                    c.text(r.x, r.y, item.text, font, pal.ink);
                }
                Kind::By | Kind::Newest => {
                    if item.kind == Kind::By && !core::mem::replace(&mut marked, true) {
                        let colors = if matches!(theme, Theme::Light) {
                            mark::ON_LIGHT
                        } else {
                            mark::ON_DARK
                        };
                        let y = r.y + (r.height as i32 - px(18)) / 2;
                        let place = sign(r.x - px(24), y, 18);
                        mark::draw(c, place, 6 * s, mark::Variant::Compact, colors);
                    }
                    c.text(r.x, r.y, item.text, font, pal.muted);
                }
                Kind::Name => entry_label(c, r.x, r.y, item.text, font, pal.ink, r.width),
                Kind::Card => {
                    dashed(c, r, s, &pal);
                    let y = r.y + (r.height as i32 - px(26)) / 2;
                    c.symbol(sign(r.x + px(GAP + 7), y, 26), Symbol::Document, pal.gold);
                    if self.shown.focus == 1 {
                        let ring = Rect::new(
                            r.x + px(5),
                            r.y + px(5),
                            r.width - 10 * s,
                            r.height - 10 * s,
                        );
                        c.stroke_rounded_rect(ring, 13 * s, 2 * s, pal.main);
                    }
                }
                Kind::Quiet => {
                    c.rounded_rect(r, s, blend(pal.edge, pal.panel, 90));
                    let quiet = self.shown.quiet(self.now);
                    if !self.still || quiet == MONOTONIC_HZ {
                        let width = (u64::from(r.width) * quiet / MONOTONIC_HZ) as u32;
                        if width > 0 {
                            c.rounded_rect(Rect { width, ..r }, s, pal.gold);
                        }
                    }
                }
                Kind::Button(control) => {
                    let main = control == self.shown.controls()[0];
                    let (fill, ink) = if main {
                        (pal.main, pal.on_main)
                    } else {
                        (pal.panel, pal.ink)
                    };
                    let on = self.shown.is_enabled(control, self.now) || !control.gives();
                    let dim = |color| {
                        if on {
                            color
                        } else {
                            blend(color, pal.panel, DIMMED)
                        }
                    };
                    let radius = 14 * s;
                    c.rounded_rect(r, radius, dim(fill));
                    if !main {
                        let pressed = self.shown.pressed == Some(control);
                        let edge = if pressed { pal.main } else { pal.edge };
                        c.stroke_rounded_rect(r, radius, s, dim(edge));
                    }
                    if self.shown.focused() == Some(control) {
                        let ring =
                            Rect::new(r.x + px(3), r.y + px(3), r.width - 6 * s, r.height - 6 * s);
                        c.stroke_rounded_rect(ring, radius - 3 * s, 2 * s, ink);
                    }
                    let x = r.x + (r.width - font.measure(item.text).min(r.width)) as i32 / 2;
                    let y = r.y + (r.height as i32 - font.height() as i32) / 2;
                    c.text(x, y, item.text, font, dim(ink));
                }
            }
        });
        if self.shown.focus == 0 {
            // Around the heading, which the reader says first.
            let mut around: Option<Rect> = None;
            self.items(&mut |item| {
                if item.kind == Kind::Heading {
                    let r = item.bounds;
                    let all = around.get_or_insert(r);
                    all.height = (r.y + r.height as i32 - all.y) as u32;
                }
            });
            if let Some(r) = around {
                let y = r.y + r.height as i32 + px(1);
                c.fill_rect(Rect::new(r.x, y, 48 * s, 2 * s), pal.main);
            }
        }
    }
    /// The nodes of the window, from `id` on, below `parent`.
    pub fn nodes<E>(
        &self,
        parent: u32,
        id: u32,
        out: &mut dyn FnMut(Node<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        let bounds = |r: Rect| Bounds {
            x: r.x.max(0) as u32,
            y: r.y.max(0) as u32,
            width: r.width,
            height: (r.y + r.height as i32).max(0) as u32 - r.y.max(0) as u32,
        };
        let (mut at, mut result) = (id, Ok(()));
        self.items(&mut |item| {
            at += 1;
            let (role, focused) = match item.kind {
                Kind::Card | Kind::Quiet => return,
                Kind::Heading => (Role::Heading, self.shown.focus == 0),
                Kind::Name => (Role::Text, self.shown.focus == 1),
                Kind::Button(control) => (Role::Button, self.shown.focused() == Some(control)),
                _ => (Role::Text, false),
            };
            let enabled = match item.kind {
                Kind::Button(control) => self.shown.is_enabled(control, self.now),
                _ => true,
            };
            let mut states = if enabled {
                States::ENABLED
            } else {
                States::NONE
            };
            if focused {
                states = states | States::FOCUSED;
            }
            if result.is_ok() {
                result = out(Node {
                    id: at,
                    parent,
                    role,
                    level: (role == Role::Heading).then_some(1),
                    states,
                    label: item.text,
                    bounds: bounds(item.bounds),
                    ..Node::default()
                });
            }
        });
        result
    }
}
/// A dashed border says "waits for you".
fn dashed(c: &mut Canvas<'_>, r: Rect, s: u32, pal: &Colors) {
    let (radius, dash, gap) = (18 * s, 8 * s, 5 * s);
    c.stroke_rounded_rect(r, radius, 2 * s, pal.gold);
    let mut cut = |from: i32, length: u32, across: bool| {
        let mut at = dash;
        while at + gap <= length {
            let at_ = from + at as i32;
            let far = |start: i32, size: u32| start + (size - 2 * s) as i32;
            for edge in [false, true] {
                let hole = if across {
                    let y = if edge { far(r.y, r.height) } else { r.y };
                    Rect::new(at_, y, gap, 2 * s)
                } else {
                    let x = if edge { far(r.x, r.width) } else { r.x };
                    Rect::new(x, at_, 2 * s, gap)
                };
                c.fill_rect(hole, pal.panel);
            }
            at += dash + gap;
        }
    };
    cut(r.x + radius as i32, r.width - 2 * radius, true);
    cut(
        r.y + radius as i32,
        r.height.saturating_sub(2 * radius),
        false,
    );
}

use nieuw_os_graphics::Rect;

const BTN: u32 = 48;
const GAP: u32 = 4;
const PAD: u32 = 8;
const BAR_H: u32 = 64;
const MARGIN_B: u32 = 22;
const DIVIDER: u32 = 13;
const STATUS_W: u32 = 112;
const GAP_COUNT: u32 = 5;
// shortcut: dark dock and menu colours with no Orbital v2 token yet; replace them in the Orbital migration.
pub(crate) const DOCK_LINE: u32 = 0x414962;
pub(crate) const MENU: u32 = 0x121a2e;
pub(crate) const MENU_LINE: u32 = 0x394263;
const CONTENT_W: u32 = BTN * 5 + STATUS_W + DIVIDER * 2 + GAP * GAP_COUNT;
const BAR_W: u32 = PAD * 2 + CONTENT_W;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Orbit {
    pub bar: Rect,
    pub menu: Rect,
    pub search: Rect,
    pub files: Rect,
    pub calculator: Rect,
    pub settings: Rect,
    pub status: Rect,
    open_apps: u8,
}

use crate::shell::Chrome;
use nieuw_os_graphics::{blend, icon::orbital::Symbol, Canvas, Font, Size, Weight};

impl Orbit {
    /// Physical bounds shared by the compositor, pointer routing and SEM1.
    pub fn new(width: u32, height: u32, scale: u32) -> Self {
        Self::with_apps(width, height, scale, &[false; 2])
    }

    pub(crate) fn with_apps(width: u32, height: u32, scale: u32, closed: &[bool]) -> Self {
        const { assert!(crate::apps::MAX_APPS <= u8::BITS as usize) };
        // The native scene and the exported mark support exactly these scales.
        if !matches!(scale, 1 | 2) {
            return Self::default();
        }
        let mut open_apps = 0u8;
        for (index, &closed) in closed.iter().enumerate() {
            if !closed {
                open_apps |= 1 << index;
            }
        }
        let count = open_apps.count_ones();
        let bar_width = (BAR_W - 2 * (BTN + GAP) + count * (BTN + GAP)) * scale;
        let s = scale as i32;
        let x = (width as i32 - bar_width as i32) / 2;
        // Keep the board inset when there is room. On short screens reserve a
        // full 16 px move below the 114 + 620 px client and its 6 px frame.
        let margin = if height / scale < 114 + 620 + 6 + 16 + BAR_H + MARGIN_B {
            PAD
        } else {
            MARGIN_B
        };
        let y = height as i32 - (margin + BAR_H) as i32 * s;
        let bar = Rect::new(x, y, bar_width, BAR_H * scale);
        let button = |n: u32, gaps: u32, w: u32| {
            Rect::new(
                x + (PAD + n * (BTN + GAP) + gaps * DIVIDER) as i32 * s,
                y + PAD as i32 * s,
                w * scale,
                BTN * scale,
            )
        };
        let mut orbit = Self {
            bar,
            open_apps,
            menu: button(0, 0, BTN),
            search: button(1, 0, BTN),
            settings: button(2 + count, 1, BTN),
            status: button(3 + count, 2, STATUS_W),
            ..Self::default()
        };
        orbit.files = orbit.app(0);
        orbit.calculator = orbit.app(1);
        orbit
    }

    fn app_slot(&self, position: u32) -> Rect {
        // Settings immediately follows the last open app, even if none remain.
        let mut r = self.settings;
        let stride = self.search.x - self.menu.x;
        r.x -= (self.open_apps.count_ones() - position) as i32 * stride;
        r
    }

    pub(crate) fn app(&self, index: usize) -> Rect {
        // Preserve the manifest index for activation and accessibility, but
        // give a closed app no space in the row.
        let bit = 1u8 << index;
        if self.open_apps & bit == 0 {
            return Rect::default();
        }
        let position = (self.open_apps & (bit - 1)).count_ones();
        self.app_slot(position)
    }

    /// The original shortcut index 2 is Search, independent of app slot 2.
    pub fn item(&self, index: usize) -> Rect {
        match index {
            0 => self.files,
            1 => self.calculator,
            2 => self.search,
            _ => Rect::default(),
        }
    }

    pub(crate) fn draw(
        &self,
        c: &mut Canvas<'_>,
        backdrop: Option<(Rect, &[u32])>,
        states: &[State],
        clock: &str,
        date: &str,
        k: Chrome,
    ) {
        let b = self.bar;
        if !b.intersects(c.bounds()) {
            return;
        }
        let scale = b.height / BAR_H;
        let s = scale as i32;
        if let Some((area, pixels)) = backdrop.filter(|(area, _)| *area == b) {
            crate::shell::blit(c, area, pixels);
        } else {
            c.rounded_rect(b, 22 * scale, k.dock_bar);
        }
        c.stroke_rounded_rect(b, 22 * scale, scale, k.dock_line);
        for before in [self.app_slot(0), self.status] {
            c.fill_rect(
                Rect::new(before.x - 9 * s, b.y + 18 * s, scale, 28 * scale),
                k.dock_marker,
            );
        }
        let inner = |r: Rect, d: i32| {
            Rect::new(
                r.x + d * s,
                r.y + d * s,
                r.width - 2 * d as u32 * scale,
                r.height - 2 * d as u32 * scale,
            )
        };
        c.symbol(inner(self.search, 12), Symbol::Search, k.dock_text);
        let menu = inner(self.menu, 4);
        c.rounded_rect(menu, 20 * scale, k.menu);
        c.stroke_rounded_rect(menu, 20 * scale, scale, k.menu_line);
        draw_mark(c, menu, scale);
        let apps = states
            .iter()
            .enumerate()
            .map(|(index, &state)| (self.app(index), crate::apps::symbol(index), state));
        for (r, icon, state) in apps.chain([(self.settings, Symbol::Settings, State::Idle)]) {
            if state == State::Closed {
                continue;
            }
            if matches!(state, State::Hovered | State::HiddenHovered) {
                c.rounded_rect(r, 14 * scale, k.dock_hover);
            } else if state == State::Active {
                c.rounded_rect(r, 14 * scale, k.raised);
            }
            c.app_tile(inner(r, 4), scale, icon, r);
            if state == State::Active {
                for i in 0..36 * scale {
                    let opacity = (i.min(36 * scale - i) * 255 / (9 * scale)).min(255);
                    let color = blend(k.blade, k.dock_bar, opacity as u8);
                    c.fill_rect(
                        Rect::new(r.x + 6 * s + i as i32, b.y + s, 1, 2 * scale),
                        color,
                    );
                }
            }
            if state != State::Idle {
                let mark = Rect::new(r.x + 18 * s, r.y + 45 * s, 12 * scale, 3 * scale);
                if matches!(state, State::Hidden | State::HiddenHovered) {
                    c.stroke_rounded_rect(mark, scale, scale, k.dock_marker);
                } else {
                    c.rounded_rect(mark, scale, k.dock_marker);
                }
            }
        }
        let small = Font::new(Size::Small, Weight::Regular, scale == 2);
        let body = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let status = self.status;
        let right = status.x + status.width as i32 - 10 * s;
        for (text, font, top) in [(clock, body, 2), (date, small, 25)] {
            let width = font.measure(text);
            if !text.is_empty() && width <= status.width - 22 * scale {
                c.text(
                    right - width as i32,
                    status.y + top * s,
                    text,
                    font,
                    k.dock_text,
                );
            }
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum State {
    Idle,
    Closed,
    Active,
    Hidden,
    HiddenHovered,
    Hovered,
    Running,
}

fn draw_mark(c: &mut Canvas<'_>, r: Rect, scale: u32) {
    if !r.intersects(c.bounds()) {
        return;
    }
    static MARK: &[u8; 31 * 31 * 4 * 5] =
        include_bytes!("../../../../ui/graphics/assets/orbital-mark.rgba");
    let (one, two) = MARK.split_at(31 * 31 * 4);
    let pixels = match scale {
        1 => one,
        2 => two,
        _ => return,
    };
    let side = 31 * scale as i32;
    let offset = (r.width as i32 - side - 1) / 2;
    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let x = r.x + offset + i as i32 % side;
        let y = r.y + offset + i as i32 / side;
        c.blend_pixel(x, y, u32::from_be_bytes([0, p[0], p[1], p[2]]), p[3]);
    }
}

#[test]
fn orbit_centers_and_separates_controls_at_both_scales() {
    for (width, height, bottom, scale) in [
        (1440, 900, 878, 1),
        (1280, 720, 712, 1),
        (960, 540, 532, 1),
        (960, 540, 532, 2),
    ] {
        let o = Orbit::new(width * scale, height * scale, scale);
        assert_eq!(2 * o.bar.x as u32 + o.bar.width, width * scale);
        assert_eq!(o.bar.y as u32 + o.bar.height, bottom * scale);
        assert_eq!(
            o.status.x as u32 + o.status.width + 8 * scale,
            o.bar.x as u32 + o.bar.width
        );
        let cells = [
            o.menu,
            o.search,
            o.files,
            o.calculator,
            o.settings,
            o.status,
        ];
        for pair in cells.windows(2) {
            assert!(o.bar.contains(pair[0].x, pair[0].y));
            assert!(!pair[0].intersects(pair[1]));
        }
    }
}

#[test]
fn dock_shortcuts_follow_open_slots_after_closing_apps() {
    for scale in [1, 2] {
        for mask in 0..8 {
            let closed = [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0];
            let dock = Orbit::with_apps(1280 * scale, 720 * scale, scale, &closed);
            assert_eq!(dock.item(0), dock.files);
            assert_eq!(dock.item(1), dock.calculator);
            assert_eq!(dock.item(2), dock.search);
            let mut last = dock.search;
            for (index, closed) in closed.into_iter().enumerate() {
                let app = dock.app(index);
                if index < 2 {
                    assert_eq!(dock.item(index), app);
                }
                if closed {
                    assert_eq!(app, Rect::default());
                } else {
                    assert_eq!(app.width, 48 * scale);
                    assert!(last.x + (last.width as i32) < app.x);
                    assert!(app.x + (app.width as i32) < dock.settings.x);
                    assert!(!app.intersects(dock.status));
                    last = app;
                }
            }
        }
    }
}

#[test]
fn unsupported_scales_have_no_dock_targets_or_pixels() {
    for scale in [3, 0, u32::MAX] {
        let orbit = Orbit::new(1920, 1080, scale);
        assert_eq!(orbit, Orbit::default());
        let mut pixels = [0x123456; 16];
        let mut c = Canvas::new(Rect::new(0, 0, 4, 4), &mut pixels).unwrap();
        orbit.draw(&mut c, None, &[], "", "", crate::shell::Chrome::DARK);
        assert_eq!(pixels, [0x123456; 16]);
    }
}

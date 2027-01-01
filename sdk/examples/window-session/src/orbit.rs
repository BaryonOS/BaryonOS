use crate::{apps::APP_SLOTS, shell::Chrome};
use nieuw_os_graphics::{
    icon::orbital::Symbol,
    mark,
    text::labels::UI,
    theme::rgb,
    tokens::component::horizon_orbit::{GAP, HEIGHT, INSET, TARGET},
    Canvas, Font, Rect, Size, Weight,
};

// Horizon 1.2 normal density. The rail and the launch group have distinct gaps.
const MENU_WIDTH: u32 = 77;
const RAIL_GAP: u32 = 4;
const GROUP_INSET: u32 = 8; // 7 px of padding plus the divider.
const ICON: u32 = 18;
const PAD: u32 = 8;
const LABEL_X: u32 = PAD + ICON + 7;
const COMPACT: u32 = 40;
const COUNT_INSET: u32 = 20;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Orbit {
    pub bar: Rect,
    pub menu: Rect,
    pub search: Rect,
    pub desktop: Rect,
    pub files: Rect,
    pub calculator: Rect,
    pub settings: Rect,
    pub windows: Rect,
    pub keyboard: Rect,
    pub quick: Rect,
    pub status: Rect,
    pub power: Rect,
    percent: u16,
    apps: [Rect; APP_SLOTS.len()],
    unopened: usize,
}

/// The bar keeps its height, so a sign in it stops growing at 28.
fn icon_size(percent: u16) -> u32 {
    (ICON * u32::from(percent.max(100)) / 100).min(28)
}

impl Orbit {
    /// Physical bounds shared by the compositor, pointer routing and SEM1.
    pub fn new(width: u32, height: u32, scale: u32) -> Self {
        Self::with_apps(width, height, scale, 100, &[false; 2])
    }

    /// The damage and Frost paths need the rail without measuring its labels.
    pub(crate) fn bounds(width: u32, height: u32, scale: u32) -> Rect {
        if !matches!(scale, 1 | 2) || width / scale < 800 || height / scale < HEIGHT {
            return Rect::default();
        }
        Rect::new(0, (height - HEIGHT * scale) as i32, width, HEIGHT * scale)
    }

    pub(crate) fn with_apps(
        width: u32,
        height: u32,
        scale: u32,
        percent: u16,
        closed: &[bool],
    ) -> Self {
        Self::with_clock(width, height, scale, percent, closed, false)
    }

    /// A clock that names UTC takes the room of that name as well.
    pub(crate) fn with_clock(
        width: u32,
        height: u32,
        scale: u32,
        percent: u16,
        closed: &[bool],
        utc: bool,
    ) -> Self {
        let bar = Self::bounds(width, height, scale);
        if bar.width == 0 || closed.len() > APP_SLOTS.len() {
            return Self::default();
        }
        let button = |x: u32, w: u32| {
            Rect::new(
                (x * scale) as i32,
                bar.y + ((HEIGHT - TARGET) * scale / 2) as i32,
                w * scale,
                TARGET * scale,
            )
        };
        // Measure once at logical size so hit targets scale with the display.
        let font = Font::new(Size::Small, Weight::Regular, false).percent(percent);
        let label_x = LABEL_X + icon_size(percent) - ICON;
        let mut menu_width = MENU_WIDTH.max(label_x + font.measure(UI.menu()) + PAD);
        let mut search_width = label_x + font.measure(UI.search()) + PAD - 1;
        let mut settings_width = label_x + font.measure(UI.settings()) + PAD;
        // The widest font of the clock, so that the name never costs the date its room.
        let named = Font::new(Size::Body, Weight::Semibold, false)
            .percent(percent)
            .measure(" UTC");
        let status_width = ((width / scale).saturating_mul(12) / 100).clamp(148, 190)
            + if utc { named } else { 0 };
        // Words go before signs: Settings, then Search, then Menu.
        let shut = closed.iter().filter(|&&closed| closed).count();
        let icons = (1 + closed.len() - shut) as u32 * (TARGET + GAP);
        let gaps = 2 * INSET + 3 * RAIL_GAP + 2 * GROUP_INSET + 3 * (GAP + TARGET);
        let room = (width / scale).saturating_sub(status_width + icons + gaps);
        for word in [2, 1, 0] {
            let words = [&mut menu_width, &mut search_width, &mut settings_width];
            if words.iter().map(|w| **w).sum::<u32>() > room {
                *words.into_iter().nth(word).unwrap() = TARGET;
            }
        }
        let menu = button(INSET, menu_width);
        let search_x = INSET + menu_width + RAIL_GAP;
        let search = button(search_x, search_width);
        let power_x = width / scale - INSET - TARGET;
        let status_x = power_x - GAP - status_width;
        let status = button(status_x, status_width);
        let mut x = search_x + search_width + RAIL_GAP + GROUP_INSET;
        let mut apps = [Rect::default(); APP_SLOTS.len()];
        let desktop_width = label_x + font.measure(UI.desktop()) + PAD;
        let tail = settings_width + GROUP_INSET + RAIL_GAP;
        let mut end = x + desktop_width + GAP + tail;
        let mut compact_end = x + COMPACT + GAP + tail;
        for (index, &closed) in closed.iter().enumerate() {
            if !closed {
                let w = label_x + font.measure(APP_SLOTS[index].label()) + PAD;
                apps[index].width = w;
                end += w + GAP;
                compact_end += COMPACT + GAP;
            }
        }
        // Reserve Quick controls and the keyboard, then Windows. The desktop and
        // application buttons become signs before Windows gives way.
        let windows_width = 120.max(label_x + font.measure(UI.windows()) + PAD + COUNT_INSET);
        let quick_x = status_x - GAP - TARGET;
        let keyboard_x = quick_x - GAP - TARGET;
        let windows = compact_end + windows_width + RAIL_GAP <= keyboard_x;
        let limit = keyboard_x - if windows { windows_width + RAIL_GAP } else { 0 };
        let compact = if compact_end > limit { TARGET } else { COMPACT };
        // Compact targets keep their full accessible names and manifest indices. Only
        // as many words go as the room asks: Desktop first, then from the last app.
        let mut desktop_width = desktop_width;
        let widths =
            core::iter::once(&mut desktop_width).chain(apps.iter_mut().rev().map(|r| &mut r.width));
        for width in widths.filter(|width| **width != 0) {
            if end > limit {
                end = end + compact - *width;
                *width = compact;
            }
        }
        let mut next = |width| {
            let r = button(x, width);
            x += width + GAP;
            r
        };
        let desktop = next(desktop_width);
        for r in &mut apps {
            if r.width != 0 {
                *r = next(r.width);
            }
        }
        Self {
            bar,
            menu,
            search,
            desktop,
            settings: button(x, settings_width),
            windows: if windows {
                button(x + tail, windows_width)
            } else {
                Rect::default()
            },
            keyboard: button(keyboard_x, TARGET),
            quick: button(quick_x, TARGET),
            status,
            power: button(power_x, TARGET),
            percent,
            unopened: 0,
            files: apps[0],
            calculator: apps[1],
            apps,
        }
    }

    pub(crate) fn app(&self, index: usize) -> Rect {
        self.apps.get(index).copied().unwrap_or_default()
    }

    pub(crate) fn window_count(&self) -> &'static str {
        const COUNTS: [&str; APP_SLOTS.len() + 1] = ["0", "1", "2", "3", "4", "5", "6"];
        let shown = self.apps.iter().filter(|app| app.width != 0).count();
        COUNTS[shown.saturating_sub(self.unopened)]
    }
    /// The apps that run without a window that a person opened or can see.
    pub(crate) fn with_unopened(mut self, unopened: usize) -> Self {
        self.unopened = unopened;
        self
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
        let scale = b.height / HEIGHT;
        let s = scale as i32;
        if let Some((area, pixels)) = backdrop.filter(|(area, _)| *area == b && k == Chrome::DARK) {
            crate::shell::blit(c, area, pixels);
        } else {
            c.fill_rect(b, k.dock_bar);
        }
        let line = |c: &mut Canvas<'_>, r| {
            c.translucent_rounded_rect(r, 0, rgb(k.dock_line), (k.dock_line >> 24) as u8);
        };
        line(c, Rect::new(b.x, b.y, b.width, scale));
        for x in [
            self.search.x + self.search.width as i32 + RAIL_GAP as i32 * s,
            self.settings.x + self.settings.width as i32 + (GROUP_INSET - 1) as i32 * s,
        ] {
            line(c, Rect::new(x, self.search.y, scale, self.search.height));
        }
        let contrast = k == Chrome::CONTRAST;
        let accent = k.dock_accent;
        let font = Font::new(Size::Small, Weight::Regular, scale == 2).percent(self.percent);
        let icon_size = icon_size(self.percent);
        let text_y = self.menu.y + (self.menu.height as i32 - font.height() as i32) / 2;
        let mut button = |r: Rect, icon: Option<Symbol>, label: &str, state: State| {
            if state == State::Active {
                // The indicator sits above the target and can occupy a separate damage tile.
                let inset = r.width / 10;
                c.fill_rect(
                    Rect::new(r.x + inset as i32, b.y, r.width - 2 * inset, 2 * scale),
                    accent,
                );
            }
            if state == State::Closed || !r.intersects(c.bounds()) {
                return;
            }
            let color = if state == State::Active {
                if contrast {
                    c.stroke_rounded_rect(r, 5 * scale, scale, accent);
                } else {
                    let mist = k.mist;
                    c.translucent_rounded_rect(r, 5 * scale, rgb(mist), (mist >> 24) as u8);
                }
                accent
            } else if icon == Some(Symbol::Search) {
                k.dock_icon
            } else {
                k.dock_text
            };
            if matches!(state, State::Hovered | State::HiddenHovered) {
                c.rounded_rect(r, 5 * scale, k.dock_hover);
            }
            if matches!(state, State::Hidden | State::HiddenHovered) {
                let marker = Rect::new(
                    r.x + r.width as i32 / 2 - 6 * s,
                    r.y + 29 * s,
                    12 * scale,
                    3 * scale,
                );
                c.stroke_rounded_rect(marker, scale, scale, k.dock_marker);
            }
            let compact = r.width <= COMPACT * scale;
            let x = if compact {
                (r.width / scale - icon_size) / 2
            } else {
                PAD
            };
            let glyph = Rect::new(
                r.x + (x * scale) as i32,
                r.y + (r.height - icon_size * scale) as i32 / 2,
                icon_size * scale,
                icon_size * scale,
            );
            if let Some(icon) = icon {
                c.symbol(glyph, icon, color);
            } else {
                let colors = if k == Chrome::LIGHT {
                    mark::ON_LIGHT
                } else {
                    mark::ON_DARK
                };
                mark::draw(c, glyph, 6 * scale, mark::Variant::Compact, colors);
            }
            if !compact {
                let x = LABEL_X + icon_size - ICON;
                c.text(r.x + (x * scale) as i32, text_y, label, font, color);
            }
        };
        button(self.menu, None, UI.menu(), State::Idle);
        button(self.search, Some(Symbol::Search), UI.search(), State::Idle);
        button(
            self.desktop,
            Some(Symbol::Desktop),
            UI.desktop(),
            if states.contains(&State::Active) {
                State::Idle
            } else {
                State::Active
            },
        );
        for (index, &state) in states.iter().enumerate() {
            button(
                self.app(index),
                Some(crate::apps::symbol(index)),
                APP_SLOTS[index].label(),
                state,
            );
        }
        button(
            self.settings,
            Some(Symbol::Settings),
            UI.settings(),
            State::Idle,
        );
        button(self.quick, Some(Symbol::Settings), "", State::Idle);
        button(self.power, Some(Symbol::Power), "", State::Idle);
        button(
            self.windows,
            Some(Symbol::Window),
            UI.windows(),
            State::Idle,
        );
        if self.keyboard.intersects(c.bounds()) {
            keyboard(c, self.keyboard, k.dock_text);
        }
        if self.windows.intersects(c.bounds()) {
            c.text(
                self.windows.x + self.windows.width as i32 - (COUNT_INSET * scale) as i32,
                text_y,
                self.window_count(),
                font,
                k.dock_icon,
            );
        }
        let status = self.status;
        if status.intersects(c.bounds()) {
            let right = status.x + status.width as i32 - (PAD * scale) as i32;
            let clock_font = if contrast {
                Font::new(Size::Body, Weight::Semibold, scale == 2).percent(self.percent)
            } else {
                font
            };
            let clock_x = right - clock_font.measure(clock) as i32;
            let clock_y = status.y + (status.height as i32 - clock_font.height() as i32) / 2;
            c.text(clock_x, clock_y, clock, clock_font, k.dock_text);
            let date_x = clock_x - 8 * s - font.measure(date) as i32;
            if !date.is_empty() && date_x >= status.x {
                c.text(date_x, text_y, date, font, k.dock_text);
            }
        }
    }
}

// Horizon 1.4, Orbit softKeys. Rasterise the 24-unit viewBox at compile time.
// The 19 px SVG is centred on a 20 px grid so both edges have equal coverage.
const fn keyboard_mask<const N: usize>() -> [[u8; N]; N] {
    let mut mask = [[0; N]; N];
    let step = 24.0 / (19.0 * (N / 20) as f32 * 4.0);
    let half_stroke = 1.55 / 2.0;
    let mut y = 0;
    while y < N * 4 {
        let sy = (y as f32 + 0.5 - (2 * N) as f32) * step;
        let mut x = 0;
        while x < N * 4 {
            let sx = ((x as f32 + 0.5 - (2 * N) as f32) * step).abs();
            // Rounded outline at (1.8,5), 20.4 by 14, radius 3.
            let dx = (sx - (10.2 - 3.0)).max(0.0);
            let dy = (sy.abs() - (7.0 - 3.0)).max(0.0);
            let d2 = dx * dx + dy * dy;
            let frame = d2 >= (3.0 - half_stroke) * (3.0 - half_stroke)
                && d2 <= (3.0 + half_stroke) * (3.0 + half_stroke);
            let keys = ((sy + 3.0).abs() <= half_stroke || sy.abs() <= half_stroke)
                && ((sx >= 1.5 && sx <= 3.0) || (sx >= 5.4 && sx <= 7.0));
            let space = (sy - 3.1).abs() <= half_stroke && sx <= 4.0;
            if frame || keys || space {
                mask[y / 4][x / 4] += 1;
            }
            x += 1;
        }
        y += 1;
    }
    mask
}

fn keyboard(c: &mut Canvas<'_>, r: Rect, color: u32) {
    static ONE: [[u8; 20]; 20] = keyboard_mask();
    static TWO: [[u8; 40]; 40] = keyboard_mask();
    let (size, mask) = if r.width == TARGET {
        (20, ONE.as_flattened())
    } else {
        (40, TWO.as_flattened())
    };
    let inset = (r.width as i32 - size as i32) / 2;
    for (y, row) in mask.chunks_exact(size).enumerate() {
        for (x, &coverage) in row.iter().enumerate() {
            c.blend_pixel(
                r.x + inset + x as i32,
                r.y + inset + y as i32,
                color,
                (u16::from(coverage) * 255 / 16) as u8,
            );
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

#[test]
fn horizon_rail_is_bottom_aligned_and_separates_controls_at_both_scales() {
    for (width, height, scale) in [
        (1440, 900, 1),
        (1280, 720, 1),
        (800, 500, 1),
        (960, 540, 2),
        (800, 500, 2),
    ] {
        let o = Orbit::new(width * scale, height * scale, scale);
        let y = ((height - 38) * scale) as i32;
        assert_eq!(o.bar, Rect::new(0, y, width * scale, 38 * scale));
        assert_eq!(o.menu.x, (9 * scale) as i32);
        assert_eq!(
            o.power,
            Rect::new(
                ((width - 41) * scale) as i32,
                y + (3 * scale) as i32,
                32 * scale,
                32 * scale
            )
        );
        assert_eq!(o.status.x as u32 + o.status.width, (width - 44) * scale);
        if UI.language_tag() == "en" {
            assert_eq!(o.menu.width, 77 * scale);
            assert_eq!(o.search.x, (90 * scale) as i32);
            assert_eq!(o.search.width, 84 * scale);
            assert_eq!(o.desktop.x, (186 * scale) as i32);
            // In a narrow bar the word Desktop is the first to go.
            let desktop = if width == 800 { 40 } else { 92 };
            assert_eq!(o.desktop.width, desktop * scale);
            assert_eq!(o.files.x, ((189 + desktop) * scale) as i32);
            assert_eq!(o.files.width, 70 * scale);
            assert_eq!(o.settings.width, 92 * scale);
        }
        let cells = [
            o.menu,
            o.search,
            o.desktop,
            o.files,
            o.calculator,
            o.settings,
            o.quick,
            o.status,
            o.power,
        ];
        for cell in cells {
            assert_eq!(cell.y, y + (3 * scale) as i32);
            assert_eq!(cell.height, 32 * scale);
            assert!(o.bar.contains(cell.x, cell.y));
        }
        for pair in cells.windows(2) {
            assert!(pair[0].x + (pair[0].width as i32) < pair[1].x);
        }
    }
}

#[test]
fn windows_follows_settings_only_when_the_full_control_fits() {
    for scale in [1, 2] {
        let dock = Orbit::new(1440 * scale, 900 * scale, scale);
        assert_eq!(
            dock.windows.x,
            dock.settings.x + (dock.settings.width + 12 * scale) as i32
        );
        assert_eq!(dock.windows.y, dock.settings.y);
        assert_eq!(dock.windows.height, 32 * scale);
        assert_eq!(dock.windows.width, 120 * scale);
        assert!(dock.windows.x + (dock.windows.width as i32) < dock.status.x);
        assert_eq!(dock.window_count(), "2");
        for chrome in [Chrome::LIGHT, Chrome::DARK, Chrome::CONTRAST] {
            let r = dock.windows;
            let mut pixels = std::vec![0; (r.width * r.height) as usize];
            let mut c = Canvas::new(r, &mut pixels).unwrap();
            dock.draw(
                &mut c,
                None,
                &[State::Active, State::Hidden],
                "12:00",
                "",
                chrome,
            );
            let split = (r.width - COUNT_INSET * scale) as usize;
            let mut rows = pixels.chunks_exact(r.width as usize);
            assert!(rows
                .clone()
                .any(|row| row[..split].contains(&chrome.dock_text)));
            assert!(rows.any(|row| row[split..].contains(&chrome.dock_icon)));
        }
        assert_eq!(
            Orbit::new(800 * scale, 500 * scale, scale).windows,
            Rect::default()
        );
        let closed = Orbit::with_apps(
            1440 * scale,
            900 * scale,
            scale,
            100,
            &[true; APP_SLOTS.len()],
        );
        assert_eq!(closed.window_count(), "0");
        assert_eq!(closed.status, dock.status);
        assert_eq!(closed.desktop, dock.desktop);
    }
}

#[test]
fn narrow_rail_retains_every_manifest_target_and_clock_without_overlap() {
    for scale in [1, 2] {
        let slots = crate::apps::APP_SLOTS.len();
        for mask in 0..1 << slots {
            let closed: [bool; crate::apps::APP_SLOTS.len()] =
                core::array::from_fn(|i| mask & (1 << i) != 0);
            let dock = Orbit::with_apps(800 * scale, 500 * scale, scale, 100, &closed);
            assert!(dock.search.x + (dock.search.width as i32) < dock.desktop.x);
            assert!(dock.desktop.width >= 32 * scale);
            let mut last = dock.desktop;
            for (index, closed) in closed.into_iter().enumerate() {
                let app = dock.app(index);
                if closed {
                    assert_eq!(app, Rect::default());
                } else {
                    assert!(app.width >= 32 * scale);
                    assert!(last.x + (last.width as i32) < app.x);
                    last = app;
                }
            }
            assert!(last.x + (last.width as i32) < dock.settings.x);
            assert!(dock.settings.x + (dock.settings.width as i32) < dock.status.x);
            assert!(dock.status.x + (dock.status.width as i32) < dock.power.x);
        }
    }
}

#[test]
fn dock_shortcuts_follow_open_slots_after_closing_apps() {
    for scale in [1, 2] {
        for mask in 0..8 {
            let closed = [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0];
            let dock = Orbit::with_apps(1280 * scale, 720 * scale, scale, 100, &closed);
            assert_eq!(dock.item(0), dock.files);
            assert_eq!(dock.item(1), dock.calculator);
            assert_eq!(dock.item(2), dock.search);
            let mut last = dock.desktop;
            for (index, closed) in closed.into_iter().enumerate() {
                let app = dock.app(index);
                if index < 2 {
                    assert_eq!(dock.item(index), app);
                }
                if closed {
                    assert_eq!(app, Rect::default());
                } else {
                    assert!(app.width >= 32 * scale);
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
fn a_clock_that_names_utc_keeps_the_date_wherever_the_plain_one_has_it() {
    for percent in [100, 125, 150, 200] {
        for width in [800, 1024, 1280, 1920] {
            let bar =
                |utc| Orbit::with_clock(width, 800, 1, percent, &[false; APP_SLOTS.len()], utc);
            let shows = |orbit: Orbit, clock: &str, style: Chrome| {
                let ink = |date: &str| {
                    let area = orbit.status;
                    let mut pixels = std::vec![0; (area.width * area.height) as usize];
                    let mut canvas = Canvas::new(area, &mut pixels).unwrap();
                    orbit.draw(&mut canvas, None, &[], clock, date, style);
                    pixels
                };
                ink("Wed 28 May") != ink("")
            };
            for style in [Chrome::LIGHT, Chrome::CONTRAST] {
                let plain = shows(bar(false), "09:09", style);
                assert!(
                    !plain || shows(bar(true), "09:09 UTC", style),
                    "{width} at {percent} %"
                );
            }
            let named = bar(true);
            assert!(named.quick.x + named.quick.width as i32 <= named.status.x);
            let left = [named.menu, named.search, named.desktop, named.settings];
            for rect in left {
                assert!(
                    rect.x + rect.width as i32 <= named.keyboard.x,
                    "{width} at {percent} %"
                );
            }
        }
    }
}

#[test]
fn contrast_clock_keeps_its_own_ink_when_a_wide_date_is_added() {
    for scale in [1, 2] {
        let orbit = Orbit::new(800 * scale, 500 * scale, scale);
        let status = orbit.status;
        let render = |date| {
            let mut pixels = std::vec![0; (status.width * status.height) as usize];
            let mut canvas = Canvas::new(status, &mut pixels).unwrap();
            orbit.draw(&mut canvas, None, &[], "09:09", date, Chrome::CONTRAST);
            pixels
        };
        let clock = render("");
        let dated = render("Wed 28 May");
        let split = (status.width - 52 * scale) as usize;
        let mut white = 0;
        for (alone, both) in clock
            .chunks(status.width as usize)
            .zip(dated.chunks(status.width as usize))
        {
            assert_eq!(alone[split..], both[split..]);
            white += both[split..]
                .iter()
                .filter(|&&pixel| pixel == Chrome::CONTRAST.dock_text)
                .count();
        }
        assert!(white >= 50);
        assert_ne!(dated, clock);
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

#[test]
fn keyboard_always_fits_without_displacing_a_required_target() {
    for (scale, percent) in [(1, 100), (2, 100), (1, 125), (1, 150), (1, 200), (2, 200)] {
        for mask in 0..1 << APP_SLOTS.len() {
            let closed: [bool; APP_SLOTS.len()] = core::array::from_fn(|i| mask & (1 << i) != 0);
            let wide = Orbit::with_apps(1600 * scale, 500 * scale, scale, percent, &closed);
            assert_ne!(wide.windows.width, 0);
            for width in 800..=1600 {
                let o = Orbit::with_apps(width * scale, 500 * scale, scale, percent, &closed);
                let step = ((TARGET + GAP) * scale) as i32;
                let left = o.status.x - 2 * step;
                assert_eq!(
                    o.quick,
                    Rect::new(left + step, o.status.y, TARGET * scale, TARGET * scale)
                );
                assert_eq!(
                    o.keyboard,
                    Rect::new(left, o.status.y, TARGET * scale, TARGET * scale)
                );
                // Larger words give way to the signs, and the apps become signs first.
                if percent == 100 {
                    // Windows gives way only when it does not fit beside signs.
                    let open = closed.iter().filter(|&&closed| !closed).count() as u32;
                    let signs = wide.desktop.x
                        + ((1 + open) * (COMPACT + GAP) * scale + wide.settings.width) as i32
                        + (2 * (GROUP_INSET + RAIL_GAP) * scale) as i32;
                    let needs = signs - (GROUP_INSET * scale) as i32 + wide.windows.width as i32;
                    assert_eq!(o.windows.width != 0, needs <= left);
                    assert_eq!(o.menu, wide.menu);
                    assert_eq!(o.search, wide.search);
                    assert_eq!(o.settings.width, wide.settings.width);
                }
                assert_eq!(
                    o.power.x + ((TARGET + INSET) * scale) as i32,
                    (width * scale) as i32
                );
                let mut last = o.desktop;
                assert!(last.width >= TARGET * scale);
                for (i, &hidden) in closed.iter().enumerate() {
                    if hidden {
                        assert_eq!(o.app(i), Rect::default());
                    } else {
                        assert!(o.app(i).width >= TARGET * scale);
                        assert!(last.x + (last.width as i32) < o.app(i).x);
                        last = o.app(i);
                    }
                }
                assert!(last.x + (last.width as i32) < o.settings.x);
                let mut right = o.settings.x + (o.settings.width + GROUP_INSET * scale) as i32;
                if o.windows.width != 0 {
                    assert!(right < o.windows.x);
                    right = o.windows.x + o.windows.width as i32;
                }
                assert!(right + (RAIL_GAP * scale) as i32 <= left);
            }
        }
    }
}

#[test]
fn keyboard_renders_two_rows_and_space_bar_in_clipped_tiles() {
    for (width, height, scale, expected) in [
        (1280, 720, 1, Rect::new(1013, 685, 32, 32)),
        (1920, 1080, 2, Rect::new(1396, 1010, 64, 64)),
    ] {
        let dock = Orbit::new(width, height, scale);
        assert_eq!(dock.keyboard, expected);
        let side = expected.width as usize;
        for chrome in [Chrome::LIGHT, Chrome::DARK, Chrome::CONTRAST] {
            let draw = |r: Rect| {
                let mut pixels = std::vec![0; (r.width * r.height) as usize];
                let mut c = Canvas::new(r, &mut pixels).unwrap();
                dock.draw(&mut c, None, &[], "12:00", "", chrome);
                pixels
            };
            let pixels = draw(expected);
            assert!(pixels.contains(&rgb(chrome.dock_text)));
            let background = pixels[0];
            // Both vertical edges plus either four keys or the space bar.
            for (row, runs) in [(13, 6), (16, 6), (18, 3)] {
                let begin = (row * scale) as usize * side;
                let row = &pixels[begin..begin + side];
                assert!(row.iter().eq(row.iter().rev()));
                assert_eq!(
                    row.windows(2)
                        .filter(|p| p[0] == background && p[1] != background)
                        .count(),
                    runs
                );
            }
            let right = Rect::new(
                expected.x + (side / 2) as i32,
                expected.y,
                expected.width / 2,
                expected.height,
            );
            let tile = draw(right);
            for (row, part) in pixels.chunks_exact(side).zip(tile.chunks_exact(side / 2)) {
                assert_eq!(part, &row[side / 2..]);
            }
        }
    }
}

#[test]
fn only_as_many_names_give_way_as_the_room_asks() {
    for percent in [100, 125, 150, 200] {
        for open in 1..=APP_SLOTS.len() {
            let closed: [bool; APP_SLOTS.len()] = core::array::from_fn(|i| i >= open);
            let wide = Orbit::with_apps(4000, 720, 1, percent, &closed);
            for width in 800..=1600 {
                let o = Orbit::with_apps(width, 720, 1, percent, &closed);
                // Desktop first, then from the last app: no name behind a sign.
                let named = |i: usize| o.app(i).width == wide.app(i).width;
                assert!((1..open).all(|i| !named(i) || named(i - 1)));
                if UI.language_tag() == "en" && percent == 100 && width >= 1280 {
                    assert!((0..open.min(5)).all(named), "{open} {width}");
                }
            }
        }
    }
}

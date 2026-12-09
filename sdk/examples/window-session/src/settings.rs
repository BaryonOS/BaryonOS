//! Orbitaal ab5 "Privacy en beveiliging" settings page (task S7): the category
//! navigation, the access matrix per app and place, and the lock card.
//!
//! Pure drawing over the shared `Canvas` plus local focus state. Every colour
//! comes from the generated Orbitaal tokens. Settings surfaces stay achromatic
//! (MF2): place colours appear only on the place nodes and place icons. The
//! switch changes local UI state only; this page grants or revokes no capability.
use nieuw_os_graphics::{blend, tokens, Canvas, Font, Icon, Rect, Size, Weight};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

/// Logical size of the ab5 settings window body.
pub const WIDTH: u32 = 960;
pub const HEIGHT: u32 = 690;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Theme {
    Dark,
    Light,
    Contrast,
}
pub const THEMES: [Theme; 3] = [Theme::Dark, Theme::Light, Theme::Contrast];

/// Opaque `0xRRGGBB` roles of one theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Colors {
    /// `--s1`: window and category navigation.
    pub panel: u32,
    /// `--s2`: the content pane.
    pub pane: u32,
    /// `--sin`: cards and the search field.
    pub inset: u32,
    pub line: u32,
    pub line_strong: u32,
    pub text: u32,
    pub muted: u32,
    /// `--tx3`: "geen", placeholders, chevrons and unlit nodes.
    pub subtle: u32,
    pub focus: u32,
    /// Selection composited over `panel`.
    pub selection: u32,
    pub tile: u32,
    pub tile_fg: u32,
    /// Dit apparaat, Thuis-NAS, Internet.
    pub places: [u32; 3],
}

const fn rgb(argb: u32) -> u32 {
    argb & 0x00ff_ffff
}
fn over(front: u32, back: u32) -> u32 {
    blend(rgb(front), rgb(back), (front >> 24) as u8)
}
macro_rules! colors {
    ($t:ident, $tile:expr) => {
        Colors {
            panel: rgb(tokens::$t::COLOR_SURFACE_PANEL),
            pane: rgb(tokens::$t::COLOR_SURFACE),
            inset: rgb(tokens::$t::COLOR_SURFACE_INSET),
            line: rgb(tokens::$t::COLOR_LINE),
            line_strong: rgb(tokens::$t::COLOR_LINE_STRONG),
            text: rgb(tokens::$t::COLOR_TEXT),
            muted: rgb(tokens::$t::COLOR_TEXT_MUTED),
            subtle: rgb(tokens::$t::COLOR_TEXT_SUBTLE),
            focus: rgb(tokens::$t::COLOR_FOCUS),
            selection: over(tokens::$t::COLOR_SELECTION, tokens::$t::COLOR_SURFACE_PANEL),
            tile: rgb($tile),
            tile_fg: rgb(tokens::$t::MATERIAL_TILE_FG),
            places: [
                rgb(tokens::$t::PLACE_DEVICE),
                rgb(tokens::$t::PLACE_NAS),
                rgb(tokens::$t::PLACE_INTERNET),
            ],
        }
    };
}
/// The app tile is identical in both themes (MF9); its radial gradient is not
/// a token, so the dark raised surface stands in for it.
pub fn colors(theme: Theme) -> Colors {
    match theme {
        Theme::Dark => colors!(dark, tokens::dark::COLOR_SURFACE_RAISED),
        Theme::Light => colors!(light, tokens::dark::COLOR_SURFACE_RAISED),
        Theme::Contrast => colors!(contrast, tokens::contrast::MATERIAL_TILE_BG),
    }
}

/// Category navigation in ab5 order; `SELECTED` is the current page.
pub const CATEGORIES: [(&str, Icon); 11] = [
    ("Systeem", Icon::Settings),
    ("Apparaten", Icon::Apps),
    ("Netwerk en internet", Icon::Network),
    ("Weergave", Icon::Maximize),
    ("Apps", Icon::Apps),
    ("Gebruikers", Icon::User),
    ("Opslag en NAS", Icon::Folder),
    ("Tijd en taal", Icon::Refresh),
    ("Toegankelijkheid", Icon::User),
    ("Privacy en beveiliging", Icon::Shield),
    ("Updates", Icon::Refresh),
];
pub const SELECTED: usize = 9;
pub const PLACES: [(&str, Icon); 3] = [
    ("Dit apparaat", Icon::Apps),
    ("Thuis-NAS", Icon::Folder),
    ("Internet", Icon::Network),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Granted(&'static str),
    /// "vraagt elke keer": a lit node without the halo (ab5, MF2).
    Ask,
    None,
}
impl Access {
    pub const fn text(self) -> &'static str {
        match self {
            Access::Granted(text) => text,
            Access::Ask => "vraagt elke keer",
            Access::None => "geen",
        }
    }
    pub const fn lit(self) -> bool {
        !matches!(self, Access::None)
    }
}
pub struct App {
    pub name: &'static str,
    pub icon: Icon,
    pub third_party: bool,
    pub caption: &'static str,
    pub manage: &'static str,
    pub access: [Access; 3],
}
const RW: Access = Access::Granted("lezen, wijzigen");
const RO: Access = Access::Granted("alleen lezen");
pub const APPS: [App; 4] = [
    App {
        name: "Notities",
        icon: Icon::Material,
        third_party: false,
        caption: "Documenten die je opent · geen internet",
        manage: "Notities beheren",
        access: [RW, RW, Access::None],
    },
    App {
        name: "Webvenster",
        icon: Icon::Network,
        third_party: true,
        caption: "App van derden · 1 keer toegestaan vandaag",
        manage: "Webvenster beheren",
        access: [Access::None, Access::None, Access::Ask],
    },
    App {
        name: "Foto's",
        icon: Icon::Folder,
        third_party: false,
        caption: "Afbeeldingen in Huis",
        manage: "Foto's beheren",
        access: [RO, RO, Access::None],
    },
    App {
        name: "Assistent",
        icon: Icon::Search,
        third_party: false,
        caption: "Vat documenten samen die je opent",
        manage: "Assistent beheren",
        access: [
            Access::Granted("op dit apparaat"),
            Access::None,
            Access::None,
        ],
    },
];
/// Index into `APPS` of the row with the switch.
pub const SWITCH_ROW: usize = 3;
pub const LOCK_ROWS: [(&str, Icon); 2] = [
    ("Na 5 minuten", Icon::Lock),
    ("Herstelcode bewaard op papier · 2 nov.", Icon::Shield),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Search,
    Category(usize),
    About,
    Switch,
    Manage(usize),
    Lock(usize),
}
pub const STOPS: usize = 20;
/// Tab order: search, categories, Over Baryon OS, then per matrix row the
/// switch before Beheren, then the lock rows.
pub const ORDER: [Target; STOPS] = [
    Target::Search,
    Target::Category(0),
    Target::Category(1),
    Target::Category(2),
    Target::Category(3),
    Target::Category(4),
    Target::Category(5),
    Target::Category(6),
    Target::Category(7),
    Target::Category(8),
    Target::Category(9),
    Target::Category(10),
    Target::About,
    Target::Manage(0),
    Target::Manage(1),
    Target::Manage(2),
    Target::Switch,
    Target::Manage(3),
    Target::Lock(0),
    Target::Lock(1),
];
impl Target {
    /// Accessible name, as in the ab5 markup.
    pub const fn name(self) -> &'static str {
        match self {
            Target::Search => "Zoek in Instellingen",
            Target::Category(i) => CATEGORIES[i].0,
            Target::About => "Over Baryon OS",
            Target::Switch => "Assistent gebruiken",
            Target::Manage(i) => APPS[i].manage,
            Target::Lock(i) => LOCK_ROWS[i].0,
        }
    }
    /// Controls take the ring 2 px outside; rows take it 2 px inside.
    pub const fn is_row(self) -> bool {
        matches!(self, Target::Category(_) | Target::About | Target::Lock(_))
    }
    const fn radius(self) -> u32 {
        match self {
            Target::Search => tokens::RADIUS_CONTROL,
            Target::Category(_) => tokens::RADIUS_ITEM,
            Target::Switch => 12,
            Target::Manage(_) => 7,
            Target::About | Target::Lock(_) => 0,
        }
    }
}

// ab5 geometry in logical px from the window body origin.
const BAR: i32 = 52;
const NAV: i32 = 264;
const PANE_X: i32 = NAV + 28;
const CARD_W: u32 = WIDTH - NAV as u32 - 56;
const MATRIX_Y: i32 = 156;
const HEADER: i32 = 52;
const GROUP: i32 = 73;
const INNER_X: i32 = PANE_X + 16;
const INNER_R: i32 = PANE_X + CARD_W as i32 - 14;
const COLS_X: i32 = INNER_X + 128;
const COL_W: i32 = (INNER_R - COLS_X) / 3;
const LOCK_Y: i32 = MATRIX_Y + HEADER + 4 * GROUP + 52;

fn caption() -> Font {
    Font::new(Size::Small, Weight::Regular, false)
}
fn group_y(row: usize) -> i32 {
    MATRIX_Y + HEADER + GROUP * row as i32
}
fn scaled(area: Rect, scale: u32, x: i32, y: i32, w: u32, h: u32) -> Rect {
    let s = scale as i32;
    Rect::new(area.x + x * s, area.y + y * s, w * scale, h * scale)
}
fn manage_width() -> u32 {
    caption().measure("Beheren") + 28
}
/// Bounds of a focus target in `area` (the window body) at `scale`.
pub fn bounds(area: Rect, scale: u32, target: Target) -> Rect {
    let (x, y, w, h) = match target {
        Target::Search => (12, BAR + 4, 240, 36),
        Target::Category(i) => (12, BAR + 50 + 36 * i as i32, 240, 36),
        Target::About => (12, HEIGHT as i32 - 74, 240, 64),
        Target::Manage(i) => {
            let w = manage_width();
            (INNER_R - w as i32, group_y(i) + 43, w, 24)
        }
        Target::Switch => (
            INNER_R - manage_width() as i32 - 56,
            group_y(SWITCH_ROW) + 43,
            44,
            24,
        ),
        Target::Lock(i) => (PANE_X, LOCK_Y + 51 * i as i32, CARD_W, 50),
    };
    scaled(area, scale, x, y, w, h)
}
/// Node and place-icon bounds of a matrix cell; `row` 0 is the header.
pub fn cell(area: Rect, scale: u32, row: usize, col: usize) -> (Rect, Rect) {
    let center = COLS_X + COL_W * col as i32 + COL_W / 2;
    if row == 0 {
        let bold = Font::new(Size::Body, Weight::Semibold, false);
        let w = 22 + bold.measure(PLACES[col].0) as i32;
        return (
            scaled(area, scale, center - 6, MATRIX_Y + 6, 12, 12),
            scaled(area, scale, center - w / 2, MATRIX_Y + 27, 16, 16),
        );
    }
    let body = Font::new(Size::Body, Weight::Regular, false);
    let w = 40 + body.measure(APPS[row - 1].access[col].text()) as i32;
    let (x, y) = (center - w / 2, group_y(row - 1) + 3);
    (
        scaled(area, scale, x, y + 14, 12, 12),
        scaled(area, scale, x + 18, y + 12, 16, 16),
    )
}
/// Card rectangle of the access matrix.
pub fn matrix_card(area: Rect, scale: u32) -> Rect {
    scaled(
        area,
        scale,
        PANE_X,
        MATRIX_Y,
        CARD_W,
        (HEADER + 4 * GROUP) as u32,
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Settings {
    focus: usize,
    focus_visible: bool,
    pub assistant: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}
impl Settings {
    pub const fn new() -> Self {
        Self {
            focus: 0,
            focus_visible: false,
            assistant: true,
        }
    }
    pub const fn focused(&self) -> Target {
        ORDER[self.focus]
    }
    /// The ring shows after keyboard focus only (`:focus-visible`).
    pub const fn focus_visible(&self) -> bool {
        self.focus_visible
    }
    /// Tab/Shift+Tab move focus; Space/Enter toggle the focused switch.
    /// Returns whether the key was consumed.
    pub fn key(&mut self, key: KeyboardEvent) -> bool {
        if !matches!(key.action, KeyAction::Press | KeyAction::Repeat) {
            return false;
        }
        match key.key {
            PhysicalKey::Tab => {
                self.focus = if key.modifiers.shift() {
                    (self.focus + STOPS - 1) % STOPS
                } else {
                    (self.focus + 1) % STOPS
                };
                self.focus_visible = true;
                true
            }
            PhysicalKey::Space | PhysicalKey::Enter if self.focused() == Target::Switch => {
                // One toggle per physical press, as in the shell (ds-1.1 B8).
                if key.action == KeyAction::Press {
                    self.assistant = !self.assistant;
                }
                self.focus_visible = true;
                true
            }
            _ => false,
        }
    }
    /// Pointer press at a physical position: focuses the target under it
    /// without a visible ring, and toggles the switch.
    pub fn pointer(&mut self, area: Rect, scale: u32, x: i32, y: i32) -> bool {
        let Some(index) = ORDER
            .iter()
            .position(|&t| bounds(area, scale, t).contains(x, y))
        else {
            return false;
        };
        self.focus = index;
        self.focus_visible = false;
        if ORDER[index] == Target::Switch {
            self.assistant = !self.assistant;
        }
        true
    }

    pub fn draw(&self, c: &mut Canvas<'_>, area: Rect, scale: u32, theme: Theme) {
        let k = colors(theme);
        let s = scale as i32;
        let double = scale == 2;
        let small = Font::new(Size::Small, Weight::Regular, double);
        let body = Font::new(Size::Body, Weight::Regular, double);
        let bold = Font::new(Size::Body, Weight::Semibold, double);
        let title = Font::new(Size::Title, Weight::Semibold, double);
        let r = |x: i32, y: i32, w: u32, h: u32| scaled(area, scale, x, y, w, h);
        // Text vertically centred in a logical line box.
        let text = |c: &mut Canvas<'_>, x: i32, y: i32, h: i32, v: &str, f: Font, ink: u32| {
            c.text(
                area.x + x * s,
                area.y + y * s + (h * s - f.height() as i32) / 2,
                v,
                f,
                ink,
            );
        };
        c.fill_rect(r(0, 0, WIDTH, HEIGHT), k.panel);

        // Title bar.
        tile(
            c,
            &k,
            r(16, 12, 28, 28),
            Icon::Settings,
            false,
            theme,
            scale,
        );
        // shortcut: the default Open Sans atlas lacks U+2014, so "Privacy en
        // beveiliging — Instellingen" draws its em dash as a rule; use the
        // string once the Inter atlas is the shell default.
        let page = "Privacy en beveiliging";
        text(c, 54, 0, BAR, page, bold, k.text);
        let dash = area.x + 54 * s + bold.measure(page) as i32 + 4 * s;
        c.fill_rect(Rect::new(dash, area.y + 26 * s, 12 * scale, scale), k.text);
        c.text(
            dash + 16 * s,
            area.y + (BAR * s - bold.height() as i32) / 2,
            "Instellingen",
            bold,
            k.text,
        );

        // Category navigation.
        let search = bounds(area, scale, Target::Search);
        c.rounded_rect(search, tokens::RADIUS_CONTROL * scale, k.line_strong);
        c.rounded_rect(
            inset(search, scale),
            (tokens::RADIUS_CONTROL - 1) * scale,
            k.inset,
        );
        c.icon(r(24, BAR + 13, 18, 18), Icon::Search, k.muted, scale);
        text(c, 50, BAR + 4, 36, "Zoek in Instellingen", body, k.subtle);
        for (i, (label, icon)) in CATEGORIES.iter().enumerate() {
            let b = bounds(area, scale, Target::Category(i));
            let selected = i == SELECTED;
            if selected {
                c.rounded_rect(b, tokens::RADIUS_ITEM * scale, k.selection);
            }
            let y = BAR + 50 + 36 * i as i32;
            let ink = if selected { k.text } else { k.muted };
            c.icon(r(24, y + 9, 18, 18), *icon, ink, scale);
            let font = if selected { bold } else { body };
            text(c, 52, y, 36, label, font, ink);
        }
        let about = HEIGHT as i32 - 74;
        c.fill_rect(r(12, about, 240, 1), k.line);
        text(c, 24, about + 36, 22, "Over Baryon OS", body, k.muted);

        // Content pane: --s2 with a rounded top-left corner and a 1 px line.
        let (px, py, pw, ph) = (NAV, BAR, WIDTH - NAV as u32, HEIGHT - BAR as u32);
        let radius = tokens::RADIUS_CARD;
        c.fill_rect(r(px, py, pw, ph), k.line);
        c.fill_rect(r(px, py, radius, radius), k.panel);
        c.rounded_rect(r(px, py, 2 * radius, 2 * radius), radius * scale, k.line);
        c.fill_rect(r(px + 1, py + radius as i32, pw - 1, ph - radius), k.pane);
        c.fill_rect(r(px + radius as i32, py + 1, pw - radius, radius), k.pane);
        c.rounded_rect(
            r(px + 1, py + 1, 2 * radius, 2 * radius),
            (radius - 1) * scale,
            k.pane,
        );
        text(
            c,
            PANE_X,
            BAR + 24,
            28,
            "Privacy en beveiliging",
            title,
            k.text,
        );
        text(
            c,
            PANE_X,
            MATRIX_Y - 32,
            22,
            "Toegang per app en per plaats",
            bold,
            k.text,
        );

        // Access matrix.
        card(c, &k, matrix_card(area, scale), scale);
        text(c, INNER_X, MATRIX_Y, HEADER, "App", small, k.muted);
        for (col, (label, _)) in PLACES.iter().enumerate() {
            let (node_r, icon_r) = cell(area, scale, 0, col);
            if col > 0 {
                let x0 = COLS_X + COL_W * (col as i32 - 1) + COL_W / 2 + 10;
                c.fill_rect(r(x0, MATRIX_Y + 11, (COL_W - 20) as u32, 1), k.line_strong);
            }
            node(c, &k, node_r, col, true, scale);
            place_icon(c, &k, icon_r, col, true, k.text, scale);
            c.text(
                icon_r.x + 22 * s,
                icon_r.y + (16 * s - bold.height() as i32) / 2,
                label,
                bold,
                k.text,
            );
        }
        for (row, app) in APPS.iter().enumerate() {
            let y = group_y(row);
            c.fill_rect(r(INNER_X, y, (INNER_R - INNER_X) as u32, 1), k.line);
            tile(
                c,
                &k,
                r(INNER_X, y + 7, 32, 32),
                app.icon,
                app.third_party,
                theme,
                scale,
            );
            text(c, INNER_X + 42, y + 3, 40, app.name, bold, k.text);
            for (col, access) in app.access.iter().enumerate() {
                let (node_r, icon_r) = cell(area, scale, row + 1, col);
                let lit = access.lit();
                node(c, &k, node_r, col, lit, scale);
                place_icon(c, &k, icon_r, col, lit, k.muted, scale);
                let ink = if lit { k.text } else { k.subtle };
                c.text(
                    icon_r.x + 22 * s,
                    icon_r.y + (16 * s - body.height() as i32) / 2,
                    access.text(),
                    body,
                    ink,
                );
            }
            text(c, INNER_X + 42, y + 43, 24, app.caption, small, k.muted);
            if row == SWITCH_ROW {
                switch(
                    c,
                    &k,
                    bounds(area, scale, Target::Switch),
                    self.assistant,
                    scale,
                );
            }
            let m = bounds(area, scale, Target::Manage(row));
            c.text(
                m.x + 8 * s,
                m.y + (24 * s - small.height() as i32) / 2,
                "Beheren",
                small,
                k.text,
            );
            let chevron = m.x + m.width as i32 - 18 * s;
            c.icon(
                Rect::new(chevron, m.y + 4 * s, 16 * scale, 16 * scale),
                Icon::ChevronRight,
                k.muted,
                scale,
            );
        }

        // Lock card.
        text(c, PANE_X, LOCK_Y - 32, 22, "Vergrendelen", bold, k.text);
        card(c, &k, r(PANE_X, LOCK_Y, CARD_W, 101), scale);
        c.fill_rect(r(PANE_X + 16, LOCK_Y + 50, CARD_W - 16, 1), k.line);
        for (i, (label, icon)) in LOCK_ROWS.iter().enumerate() {
            let y = LOCK_Y + 51 * i as i32;
            c.icon(r(PANE_X + 16, y + 15, 20, 20), *icon, k.muted, scale);
            text(c, PANE_X + 50, y, 50, label, body, k.text);
            let right = PANE_X + CARD_W as i32 - 32;
            c.icon(
                r(right, y + 16, 18, 18),
                Icon::ChevronRight,
                k.subtle,
                scale,
            );
        }

        if self.focus_visible {
            let t = self.focused();
            let b = bounds(area, scale, t);
            let ring = if t.is_row() {
                (b, t.radius() * scale)
            } else {
                let o = 4 * s;
                let grown = Rect::new(b.x - o, b.y - o, b.width + 8 * scale, b.height + 8 * scale);
                (grown, (t.radius() + 4) * scale)
            };
            c.stroke_rounded_rect(ring.0, ring.1, 2 * scale, k.focus);
        }
    }
}

fn inset(b: Rect, scale: u32) -> Rect {
    Rect::new(
        b.x + scale as i32,
        b.y + scale as i32,
        b.width - 2 * scale,
        b.height - 2 * scale,
    )
}
fn card(c: &mut Canvas<'_>, k: &Colors, b: Rect, scale: u32) {
    c.rounded_rect(b, tokens::RADIUS_CARD * scale, k.line);
    c.rounded_rect(inset(b, scale), (tokens::RADIUS_CARD - 1) * scale, k.inset);
}
/// App tile; a third-party app carries the inner outline (G6).
fn tile(
    c: &mut Canvas<'_>,
    k: &Colors,
    b: Rect,
    icon: Icon,
    third_party: bool,
    theme: Theme,
    scale: u32,
) {
    let radius = tokens::RADIUS_TILE_SMALL * scale;
    c.rounded_rect(b, radius, k.tile);
    if theme == Theme::Contrast {
        c.stroke_rounded_rect(b, radius, 2 * scale, k.tile_fg);
    }
    if third_party {
        let i = (3 * scale) as i32;
        let outline = Rect::new(b.x + i, b.y + i, b.width - 6 * scale, b.height - 6 * scale);
        c.stroke_rounded_rect(outline, 6 * scale, scale, blend(k.tile_fg, k.tile, 140));
    }
    let n = b.width * 9 / 16;
    let o = ((b.width - n) / 2) as i32;
    c.icon(Rect::new(b.x + o, b.y + o, n, n), icon, k.tile_fg, scale);
}
/// Place node: device filled, NAS ring with a dot, internet open ring.
/// Unlit nodes keep the shape in the subtle text colour.
fn node(c: &mut Canvas<'_>, k: &Colors, b: Rect, place: usize, lit: bool, scale: u32) {
    let ink = if lit { k.places[place] } else { k.subtle };
    if place == 0 && lit {
        c.ellipse(b, ink);
        return;
    }
    c.stroke_rounded_rect(b, b.width / 2, 2 * scale, ink);
    if place == 1 {
        let s = scale as i32;
        c.ellipse(
            Rect::new(b.x + 4 * s, b.y + 4 * s, 4 * scale, 4 * scale),
            ink,
        );
    }
}
/// Place icon with its place-coloured particle (G5).
fn place_icon(
    c: &mut Canvas<'_>,
    k: &Colors,
    b: Rect,
    place: usize,
    lit: bool,
    ink: u32,
    scale: u32,
) {
    let (ink, particle) = if lit {
        (ink, k.places[place])
    } else {
        (k.subtle, k.subtle)
    };
    c.icon(b, PLACES[place].1, ink, scale);
    let s = scale as i32;
    c.ellipse(Rect::new(b.x + 12 * s, b.y, 4 * scale, 4 * scale), particle);
}
/// Neutral switch (Triade `.tgl`): on is a filled track, off an outlined one.
fn switch(c: &mut Canvas<'_>, k: &Colors, b: Rect, on: bool, scale: u32) {
    let s = scale as i32;
    let knob_x = if on { b.x + 23 * s } else { b.x + 3 * s };
    let knob = Rect::new(knob_x, b.y + 3 * s, 18 * scale, 18 * scale);
    if on {
        c.rounded_rect(b, 12 * scale, k.text);
        c.ellipse(knob, k.inset);
    } else {
        c.rounded_rect(b, 12 * scale, k.line_strong);
        c.rounded_rect(
            Rect::new(
                b.x + 2 * s,
                b.y + 2 * s,
                b.width - 4 * scale,
                b.height - 4 * scale,
            ),
            10 * scale,
            k.inset,
        );
        c.ellipse(knob, k.line_strong);
    }
}

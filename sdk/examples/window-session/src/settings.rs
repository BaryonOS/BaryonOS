//! Native Orbitaal settings presentation and navigation targets.
//!
//! The shell owns input and executes the same session/app commands as its
//! other pages. This module never invents capability grants, recovery codes
//! or persistence acknowledgements. Appearance is local to this settings
//! surface until a trusted settings service is connected.
use crate::apps::window_slot;
use crate::shell::entry_label;
use nieuw_os_graphics::icon::orbital::Symbol;
use nieuw_os_graphics::text::labels::{Labels, DUTCH, ENGLISH, UI};
use nieuw_os_graphics::{blend, tokens, Canvas, Font, Icon, Rect, Size, Weight};
use nieuw_os_settings_core as record;
use nieuw_os_settings_volume_example::proto;
pub use record::{Language, PointerSize, Timers, Zone};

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

impl Theme {
    /// The stored record has a separate contrast axis; the shell has one list.
    const fn to_record(self) -> (record::Theme, record::Contrast) {
        match self {
            Self::Dark => (record::Theme::Dark, record::Contrast::Standard),
            Self::Light => (record::Theme::Light, record::Contrast::Standard),
            Self::Contrast => (record::Theme::Dark, record::Contrast::High),
        }
    }
    /// High contrast wins; `System` has no sensor here and shows as the default.
    const fn from_record(theme: record::Theme, contrast: record::Contrast) -> Self {
        match (contrast, theme) {
            (record::Contrast::High, _) => Self::Contrast,
            (_, record::Theme::Light) => Self::Light,
            _ => Self::Dark,
        }
    }
    pub const fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Contrast,
            Self::Contrast => Self::Dark,
        }
    }
}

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
    macro_rules! horizon {
        ($t:ident) => {{
            use tokens::$t as h;
            Colors {
                panel: rgb(h::HORIZON_BG),
                pane: rgb(h::HORIZON_BG),
                inset: rgb(h::HORIZON_PANEL),
                text: rgb(h::HORIZON_INK),
                muted: rgb(h::HORIZON_MUTED),
                line: over(h::HORIZON_HAIR, h::HORIZON_BG),
                // Keep the accessible field outline. The Horizon hairline alone
                // measures only 2.83:1 on the raised dark panel.
                selection: over(h::HORIZON_MIST, h::HORIZON_BG),
                ..colors!($t, tokens::dark::COLOR_SURFACE_RAISED)
            }
        }};
    }
    match theme {
        Theme::Dark => horizon!(dark),
        Theme::Light => horizon!(light),
        Theme::Contrast => colors!(contrast, tokens::contrast::MATERIAL_TILE_BG),
    }
}

// Stable category indices also identify SEM1 actions and search results.
const NAVIGATION: [usize; 11] = [0, 3, 1, 2, 6, 4, 5, PRIVACY, ACCESSIBILITY, 7, 10];
/// The first row of each group.
const GROUPS: [usize; 4] = [0, 3, 8, 9];

pub(super) fn category_focus(category: usize) -> usize {
    NAVIGATION
        .iter()
        .position(|&id| id == category)
        .map_or(0, |row| row + 1)
}

pub const CATEGORIES: usize = 11;

pub const fn categories(labels: &Labels) -> [(&'static str, Icon); CATEGORIES] {
    [
        (labels.system, Icon::Settings),
        (labels.devices, Icon::Apps),
        (labels.internet, Icon::Network),
        (labels.display, Icon::Maximize),
        (labels.settings_apps, Icon::Apps),
        (labels.users, Icon::User),
        (labels.storage, Icon::Folder),
        (labels.time_language, Icon::Refresh),
        (labels.accessibility, Icon::User),
        (labels.privacy, Icon::Shield),
        (labels.settings_updates, Icon::Refresh),
    ]
}
const DISPLAY: usize = 3;
const TIME_LANGUAGE: usize = 7;
const ACCESSIBILITY: usize = 8;
const PRIVACY: usize = 9;
pub const SELECTED: usize = PRIVACY;
pub const MAX_CONTROLS: usize = 32;
const BAR: u32 = 44;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Search,
    Category(usize),
    About,
    Theme,
    Motion,
    PointerSize,
    KeepPointer,
    PrimaryButton,
    StickyKeys,
    BlankTimer,
    LockTimer,
    Language,
    TimeZone,
    Reset,
    UndoReset,
    UndoChange,
    Lock,
    Users,
    OpenApp(usize),
    Shutdown,
    Restart,
    Back,
}
impl Target {
    /// Stable shell actions; settings actions never overlap app, auth or
    /// onboarding actions. These also supply stable SEM1 identities.
    pub const fn action(self) -> u8 {
        match self {
            Self::Search => 64,
            Self::Category(i) => 65 + i as u8,
            Self::About => 76,
            Self::Theme => 77,
            Self::Motion => 78,
            Self::Lock => 81,
            Self::Users => 82,
            Self::Shutdown => 83,
            Self::Restart => 84,
            Self::Back => 85,
            Self::PointerSize => 86,
            Self::KeepPointer => 87,
            Self::Reset => 88,
            Self::UndoReset => 89,
            Self::PrimaryButton => 90,
            Self::BlankTimer => 91,
            Self::LockTimer => 92,
            Self::Language => 93,
            Self::StickyKeys => 94,
            Self::TimeZone => 95,
            Self::UndoChange => 96,
            Self::OpenApp(i) => 128 + i as u8,
        }
    }
    pub const fn from_action(action: u8) -> Option<Self> {
        Some(match action {
            64 => Self::Search,
            65..=75 => Self::Category((action - 65) as usize),
            76 => Self::About,
            77 => Self::Theme,
            78 => Self::Motion,
            81 => Self::Lock,
            82 => Self::Users,
            83 => Self::Shutdown,
            84 => Self::Restart,
            85 => Self::Back,
            86 => Self::PointerSize,
            87 => Self::KeepPointer,
            88 => Self::Reset,
            89 => Self::UndoReset,
            90 => Self::PrimaryButton,
            91 => Self::BlankTimer,
            92 => Self::LockTimer,
            93 => Self::Language,
            94 => Self::StickyKeys,
            95 => Self::TimeZone,
            96 => Self::UndoChange,
            128..=135 => Self::OpenApp((action - 128) as usize),
            _ => return None,
        })
    }
    pub fn label(
        self,
        theme: Theme,
        reduced_motion: bool,
        pointer: (PointerSize, bool),
    ) -> &'static str {
        match self {
            Self::Search => UI.find_settings,
            Self::Category(i) => categories(&UI)[i].0,
            Self::About => UI.about,
            Self::Theme => match theme {
                Theme::Dark => UI.dark,
                Theme::Light => UI.light,
                Theme::Contrast => UI.contrast,
            },
            Self::Motion if reduced_motion => UI.reduce_on,
            Self::Motion => UI.reduce,
            Self::PointerSize => match pointer.0 {
                PointerSize::Standard => UI.pointer_standard,
                PointerSize::Large => UI.pointer_large,
                PointerSize::ExtraLarge => UI.pointer_extra_large,
            },
            Self::KeepPointer if pointer.1 => UI.keep_pointer_on,
            Self::KeepPointer => UI.keep_pointer,
            Self::PrimaryButton => UI.primary_left,
            Self::StickyKeys => UI.sticky_keys,
            Self::BlankTimer => UI.blank_never,
            Self::LockTimer => UI.lock_5,
            Self::Language => UI.language,
            Self::TimeZone => UI.zone_utc,
            Self::Reset => UI.reset_settings,
            Self::UndoReset => UI.undo_reset,
            Self::UndoChange => UI.undo_change,
            Self::Lock => UI.lock,
            Self::Users => UI.switch_user,
            Self::OpenApp(i) => window_slot(i).map_or(UI.unavailable, |a| a.label()),
            Self::Shutdown => UI.shutdown,
            Self::Restart => UI.restart,
            Self::Back => UI.close,
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Self::Search => Icon::Search,
            Self::Category(i) => categories(&UI)[i].1,
            Self::About
            | Self::Theme
            | Self::Motion
            | Self::KeepPointer
            | Self::PointerSize
            | Self::PrimaryButton
            | Self::StickyKeys
            | Self::BlankTimer
            | Self::LockTimer
            | Self::Language
            | Self::TimeZone => Icon::Settings,
            Self::Reset | Self::UndoReset | Self::UndoChange => Icon::Settings,
            Self::Lock => Icon::Lock,
            Self::Users => Icon::User,
            Self::OpenApp(i) => window_slot(i).map_or(Icon::Apps, |a| a.icon),
            Self::Shutdown => Icon::Power,
            Self::Restart => Icon::Refresh,
            Self::Back => Icon::Close,
        }
    }
    pub const fn is_navigation(self) -> bool {
        matches!(self, Self::Category(_) | Self::About)
    }
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub target: Target,
    pub bounds: Rect,
    pub label: &'static str,
    pub icon: Icon,
}
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub query: &'a str,
    pub focus: usize,
    pub reduced_motion: bool,
    pub pointer: (PointerSize, bool),
    pub app_count: usize,
    pub network_detail: &'a str,
    /// The settings service keeps these choices across a restart.
    pub persistent: bool,
}

/// Geometry shared by drawing, hit-testing and SEM1, in logical pixels.
/// The compact form keeps all eleven categories reachable on 800x500 and
/// 1600x1000 at 200%; controls never live below an invisible scroll region.
struct Layout {
    width: u32,
    height: u32,
    nav: u32,
    nav_step: u32,
    group_height: u32,
    /// Where the rows of the page start, below its explanation.
    content: u32,
    /// Width of the close button, which always shows its whole text.
    back: u32,
}
impl Layout {
    fn new(area: Rect, scale: u32) -> Self {
        let width = area.width / scale;
        let height = area.height / scale;
        // Reserve a full row for About and keep every target visible without scrolling.
        let group_height = if height >= 96 + 12 * 32 + 4 * 32 + 12 {
            32
        } else {
            0
        };
        Self {
            width,
            height,
            nav: (width / 3).min(264),
            nav_step: if group_height == 0 {
                (height.saturating_sub(156) / CATEGORIES as u32).clamp(24, 34)
            } else {
                ((height - 108 - 4 * group_height) / 12).min(34)
            },
            group_height,
            content: 144,
            back: 118,
        }
    }
    fn bounds(&self, target: Target, row: usize, rows: usize) -> Rect {
        let (x, y, width, height) = match target {
            Target::Search => (12, BAR + 8, self.nav - 24, 36),
            // Pin About below the full list. Filtered rows follow their tab order.
            Target::About if self.group_height == 0 && row == CATEGORIES => {
                (12, self.height - 60, self.nav - 24, 28)
            }
            Target::Category(_) | Target::About => (
                12,
                96 + row as u32 * self.nav_step
                    + self.group_height * GROUPS.partition_point(|&start| start <= row) as u32,
                self.nav - 24,
                self.nav_step,
            ),
            Target::Back => (self.width - 12 - self.back, 6, self.back, 32),
            _ => {
                let gap = (self.height.saturating_sub(self.content + 28) / rows.max(1) as u32)
                    .clamp(32, 56);
                (
                    self.nav + 24,
                    self.content + row as u32 * gap,
                    self.width - self.nav - 48,
                    gap.min(52) - 8,
                )
            }
        };
        Rect::new(x as i32, y as i32, width, height)
    }
}
fn physical(area: Rect, scale: u32, logical: Rect) -> Rect {
    Rect::new(
        area.x + logical.x * scale as i32,
        area.y + logical.y * scale as i32,
        logical.width * scale,
        logical.height * scale,
    )
}
fn category_matches(index: usize, query: &str) -> bool {
    // Match either language by stable category index. Display only the active locale.
    const EN: [(&str, Icon); 11] = categories(&ENGLISH);
    const NL: [(&str, Icon); 11] = categories(&DUTCH);
    matches(EN[index].0, query) || matches(NL[index].0, query)
}
/// Match the name of an action, independent of its current value.
fn name_matches(label: &str, query: &str) -> bool {
    matches(
        label.split_once(" · ").map_or(label, |(name, _)| name),
        query,
    )
}
/// Other words for what a page shows, comma-separated, English before Dutch.
/// Only words that the keyboard can type: it drops a hyphen and an apostrophe.
/// Pages that show only "unavailable" have no words. Theme words open
/// Accessibility, as "dark" does.
pub const SYNONYMS: [(usize, &str); 9] = [
    (0, "power off,shut down,shutdown,restart,reboot,afsluiten,uitschakelen,uitzetten,opnieuw opstarten,herstarten"),
    (2, "ethernet,connections,ip address,verbindingen,ip adres"),
    (DISPLAY, "monitor,beeldscherm"),
    (4, "applications,programs,toepassingen,programmas"),
    (5, "accounts,profiles,switch user,profielen,wisselen"),
    (TIME_LANGUAGE, "keyboard,mouse,clock,time zone,summer time,toetsenbord,muis,klok,tijdzone,zomertijd"),
    (ACCESSIBILITY, "appearance,theme,dark mode,light mode,animations,cursor,left handed,lefthanded,sticky keys,uiterlijk,thema,donkere modus,lichte modus,animaties,linkshandig,plaktoetsen"),
    (PRIVACY, "safety,veiligheid"),
    (CATEGORIES, "information,informatie"),
];
/// A synonym matches from its start, so short queries do not list every page.
fn synonym_matches(index: usize, query: &str) -> bool {
    query.len() >= 2
        && SYNONYMS
            .iter()
            .filter(|&&(page, _)| page == index)
            .flat_map(|(_, words)| words.split(','))
            .filter_map(|word| word.as_bytes().get(..query.len()))
            .any(|start| start.eq_ignore_ascii_case(query.as_bytes()))
}
/// Name matches come first; a page that already matched by name is not repeated.
fn navigation_matches(query: &str) -> impl Iterator<Item = usize> + '_ {
    named_matches(query).chain((0..=CATEGORIES).filter(move |&index| {
        synonym_matches(index, query) && !named_matches(query).any(|named| named == index)
    }))
}
/// Direct titles, including Dutch "Over", precede indirect action matches.
fn named_matches(query: &str) -> impl Iterator<Item = usize> + '_ {
    let extra_display = !category_matches(DISPLAY, query)
        && [&ENGLISH, &DUTCH]
            .into_iter()
            .flat_map(|labels| [labels.blank_never, labels.lock_5])
            .any(|label| name_matches(label, query));
    let extra_accessibility = !category_matches(ACCESSIBILITY, query)
        && [&ENGLISH, &DUTCH].into_iter().any(|labels| {
            // Search the action, independent of the current toggle or size.
            let theme_matches = [labels.dark, labels.light, labels.contrast]
                .into_iter()
                .map(|label| label.split_once(" · ").map_or(label, |(_, name)| name))
                .any(|name| matches(name, query));
            theme_matches
                || [
                    labels.reduce,
                    labels.pointer_standard,
                    labels.keep_pointer,
                    labels.primary_left,
                    labels.sticky_keys,
                ]
                .into_iter()
                .any(|label| name_matches(label, query))
        });
    (0..CATEGORIES)
        .map(move |row| {
            if query.is_empty() {
                NAVIGATION[row]
            } else {
                row
            }
        })
        .filter(move |&i| category_matches(i, query))
        .chain(about_matches(query).then_some(CATEGORIES))
        .chain(extra_accessibility.then_some(ACCESSIBILITY))
        .chain(extra_display.then_some(DISPLAY))
}
pub(super) fn navigation_targets(query: &str) -> impl Iterator<Item = Target> + '_ {
    navigation_matches(query).map(|index| {
        if index == CATEGORIES {
            Target::About
        } else {
            Target::Category(index)
        }
    })
}
fn about_matches(query: &str) -> bool {
    [
        ENGLISH.about,
        DUTCH.about,
        ENGLISH.about_alias,
        DUTCH.about_alias,
    ]
    .into_iter()
    .any(|label| matches(label, query))
}
fn matches(text: &str, query: &str) -> bool {
    query.is_empty()
        || text
            .as_bytes()
            .windows(query.len())
            .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
}

/// How the mouse buttons and the keys work.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Input {
    pub right_primary: bool,
    pub sticky_keys: bool,
}
impl Input {
    const DEFAULT: Self = Self {
        right_primary: false,
        sticky_keys: false,
    };
}

/// Where the computer is and how it speaks: a reset keeps both.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Region {
    pub language: Language,
    pub zone: Zone,
}
impl Region {
    const DEFAULT: Self = Self {
        language: Language::NONE,
        zone: Zone::None,
    };
    /// The zone of the clock.
    pub fn clock_zone(self) -> Zone {
        self.zone.or_usual(self.language)
    }
    pub(super) fn of(settings: record::Settings) -> Self {
        Self {
            language: settings.language(),
            zone: settings.zone(),
        }
    }
    pub(super) fn put(self, settings: record::Settings) -> record::Settings {
        settings.with_language(self.language).with_zone(self.zone)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Settings {
    pub input: Input,
    pub timers: Timers,
    pub region: Region,
    category: usize,
    theme: Theme,
    focus_visible: bool,
    pub(super) undo: Option<record::Settings>,
    /// What was stored before the last change, while Settings stays open.
    pub(super) changed: Option<record::Settings>,
}
impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}
impl Settings {
    pub const fn new() -> Self {
        Self {
            input: Input::DEFAULT,
            timers: Timers::DEFAULT,
            region: Region::DEFAULT,
            category: SELECTED,
            theme: Theme::Dark,
            focus_visible: false,
            undo: None,
            changed: None,
        }
    }
    pub const fn theme(&self) -> Theme {
        self.theme
    }
    pub const fn category(&self) -> usize {
        self.category
    }
    pub const fn focus_visible(&self) -> bool {
        self.focus_visible
    }
    pub fn set_focus_visible(&mut self, visible: bool) {
        self.focus_visible = visible;
    }
    pub fn select(&mut self, category: usize) {
        if category <= CATEGORIES {
            self.category = category;
        }
    }
    pub fn cycle_theme(&mut self) {
        self.theme = self.theme.next();
    }
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }
    pub fn heading(&self, query: &str) -> &'static str {
        if !query.is_empty() {
            UI.find_settings
        } else if self.category == CATEGORIES {
            UI.about
        } else {
            categories(&UI)[self.category].0
        }
    }
    /// `persistent`: a settings service keeps the choices across a restart.
    pub fn detail(&self, query: &str, persistent: bool) -> &'static str {
        if !query.is_empty() {
            return UI.choose_category;
        }
        match self.category {
            0 => UI.session_controls,
            DISPLAY => UI.display_scope,
            4 => UI.apps_scope,
            5 => UI.profile_scope,
            6 => UI.storage_scope,
            TIME_LANGUAGE | ACCESSIBILITY if persistent => UI.saved,
            TIME_LANGUAGE | ACCESSIBILITY => UI.temporary,
            PRIVACY => UI.no_access,
            11 => UI.identity,
            _ => UI.no_settings,
        }
    }
    /// Whether the choices outlive a restart, on a page whose `detail` does not say so.
    pub fn note(&self, query: &str, persistent: bool) -> &'static str {
        match self.category {
            DISPLAY if !query.is_empty() => "",
            DISPLAY if persistent => UI.saved,
            DISPLAY => UI.temporary,
            _ => "",
        }
    }
    /// The layout of the current page: its explanation takes the lines it needs.
    fn layout(&self, area: Rect, scale: u32, view: View<'_>) -> Layout {
        let mut l = Layout::new(area, scale);
        if !view.query.is_empty() {
            l.group_height = 0;
        }
        let close = Font::new(Size::Body, Weight::Regular, scale == 2).measure(UI.close);
        l.back = l.back.max(close.div_ceil(scale) + 44);
        let last = self.text_bounds(area, scale, view)[1];
        let end = (last.y - area.y) as u32 + last.height;
        l.content = l.content.max(end.div_ceil(scale) + 12);
        l
    }
    fn texts<'a>(&self, view: View<'a>) -> [&'a str; 2] {
        let detail = if self.category == 2 && view.query.is_empty() {
            view.network_detail
        } else {
            self.detail(view.query, view.persistent)
        };
        [detail, self.note(view.query, view.persistent)]
    }
    /// On the page Network each fact starts on a line of its own.
    fn lines<'t>(
        &self,
        view: View<'_>,
        text: &'t str,
        font: Font,
        width: u32,
    ) -> impl Iterator<Item = &'t str> + use<'t> {
        let network = self.category == 2 && view.query.is_empty();
        text.split(if network { VALUE } else { "\n" })
            .flat_map(move |part| wrap(part, font, width))
    }

    /// Where `detail` and, below it, `note` are drawn.
    pub fn text_bounds(&self, area: Rect, scale: u32, view: View<'_>) -> [Rect; 2] {
        let l = Layout::new(area, scale);
        let font = Font::new(Size::Small, Weight::Regular, scale == 2);
        let step = font.height() + LINE_GAP * scale;
        let first = physical(
            area,
            scale,
            Rect::new(l.nav as i32 + 24, 108, l.width - l.nav - 48, 0),
        );
        let mut y = first.y;
        let mut end = y;
        self.texts(view).map(|text| {
            let lines = self.lines(view, text, font, first.width).count() as u32;
            let bounds = if lines == 0 {
                Rect::new(first.x, end, first.width, 0)
            } else {
                Rect::new(first.x, y, first.width, lines * step - LINE_GAP * scale)
            };
            end = bounds.y + bounds.height as i32;
            y += (lines * step) as i32;
            bounds
        })
    }
    pub fn first_match(&self, query: &str) -> Option<usize> {
        navigation_matches(query).next()
    }
    fn content(&self, app_count: usize, persistent: bool) -> [Option<Target>; 8] {
        let mut out = [None; 8];
        let items: &[Target] = match self.category {
            0 => &[
                Target::Lock,
                Target::Users,
                Target::Shutdown,
                Target::Restart,
            ],
            DISPLAY => &[Target::Theme, Target::BlankTimer, Target::LockTimer],
            5 => &[Target::Users, Target::Lock],
            6 => &[Target::OpenApp(0)],
            TIME_LANGUAGE => &[Target::Language, Target::TimeZone],
            ACCESSIBILITY => &[
                Target::Theme,
                Target::Motion,
                Target::PointerSize,
                Target::KeepPointer,
                Target::PrimaryButton,
                Target::StickyKeys,
            ],
            PRIVACY => &[Target::Lock],
            _ => &[],
        };
        if self.category == 4 {
            for (i, slot) in out.iter_mut().enumerate().take(app_count.min(8)) {
                if window_slot(i).is_some() {
                    *slot = Some(Target::OpenApp(i));
                }
            }
        } else {
            for (slot, &item) in out.iter_mut().zip(items) {
                *slot = Some(item);
            }
        }
        // The last tab stop in Accessibility keeps focus when the action changes.
        if self.category == ACCESSIBILITY && persistent {
            out[items.len()] = Some(if self.undo.is_some() {
                Target::UndoReset
            } else {
                Target::Reset
            });
        }
        if self.can_undo_change() && self.changed.is_some() {
            if let Some(slot) = out.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(Target::UndoChange);
            }
        }
        out
    }
    /// The pages whose last change can go back.
    fn can_undo_change(&self) -> bool {
        matches!(self.category, DISPLAY | TIME_LANGUAGE | ACCESSIBILITY)
    }
    /// Tab order follows the two columns: search, categories, about, content,
    /// close. Filtering preserves target identity rather than renumbering it.
    pub fn controls(
        &self,
        area: Rect,
        scale: u32,
        view: View<'_>,
    ) -> [Option<Entry>; MAX_CONTROLS] {
        let l = self.layout(area, scale, view);
        let mut out = [None; MAX_CONTROLS];
        let mut at = 0;
        let mut add = |target: Target, row, rows| {
            out[at] = Some(Entry {
                target,
                bounds: physical(area, scale, l.bounds(target, row, rows)),
                label: match target {
                    Target::PrimaryButton if self.input.right_primary => UI.primary_right,
                    Target::StickyKeys if self.input.sticky_keys => UI.sticky_keys_on,
                    Target::TimeZone => match self.region.clock_zone() {
                        Zone::None | Zone::Utc => UI.zone_utc,
                        Zone::Azores => UI.zone_azores,
                        Zone::Western => UI.zone_western,
                        Zone::Central => UI.zone_central,
                        Zone::Eastern => UI.zone_eastern,
                    },
                    Target::BlankTimer => match self.timers.blank_minutes() {
                        0 => UI.blank_never,
                        1 => UI.blank_1,
                        5 => UI.blank_5,
                        15 => UI.blank_15,
                        _ => UI.blank_60,
                    },
                    Target::LockTimer => match self.timers.lock_minutes() {
                        1 => UI.lock_1,
                        5 => UI.lock_5,
                        15 => UI.lock_15,
                        _ => UI.lock_60,
                    },
                    _ => target.label(self.theme, view.reduced_motion, view.pointer),
                },
                icon: match target {
                    Target::Motion if view.reduced_motion => Icon::Check,
                    Target::KeepPointer if view.pointer.1 => Icon::Check,
                    Target::StickyKeys if self.input.sticky_keys => Icon::Check,
                    _ => target.icon(),
                },
            });
            at += 1;
        };
        add(Target::Search, 0, 0);
        for (row, target) in navigation_targets(view.query).enumerate() {
            add(target, row, 0);
        }
        if view.query.is_empty() {
            let content = self.content(view.app_count, view.persistent);
            // The undo row has its place from the start: no row moves when it comes.
            let waits = self.can_undo_change() && view.persistent && self.changed.is_none();
            let count = content.iter().flatten().count() + usize::from(waits);
            for (row, target) in content.into_iter().flatten().enumerate() {
                add(target, row, count);
            }
        }
        add(Target::Back, 0, 0);
        out
    }
    pub fn draw(&self, c: &mut Canvas<'_>, area: Rect, scale: u32, view: View<'_>) {
        let l = self.layout(area, scale, view);
        let k = colors(self.theme);
        let s = scale as i32;
        let body = Font::new(Size::Body, Weight::Regular, scale == 2);
        let bold = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let title = Font::new(Size::Title, Weight::Semibold, scale == 2);
        let small = Font::new(Size::Small, Weight::Regular, scale == 2);
        let r = |x, y, w, h| physical(area, scale, Rect::new(x, y, w, h));
        c.fill_rect(area, k.panel);
        c.fill_rect(
            r(l.nav as i32, BAR as i32, l.width - l.nav, l.height - BAR),
            k.pane,
        );
        c.fill_rect(r(l.nav as i32, BAR as i32, 1, l.height - BAR), k.line);
        c.symbol(r(16, 12, 20, 20), Symbol::Settings, k.text);
        c.text(area.x + 48 * s, area.y + 10 * s, UI.settings, bold, k.text);
        c.text(
            area.x + (l.nav as i32 + 24) * s,
            area.y + 68 * s,
            self.heading(view.query),
            title,
            k.text,
        );
        for (text, bounds) in self
            .texts(view)
            .into_iter()
            .zip(self.text_bounds(area, scale, view))
        {
            let mut y = bounds.y;
            for line in self.lines(view, text, small, bounds.width) {
                c.text(bounds.x, y, line, small, k.muted);
                y += (small.height() + LINE_GAP * scale) as i32;
            }
        }
        if l.group_height > 0 && view.query.is_empty() {
            let names = [
                UI.settings_device,
                UI.settings_connections,
                UI.settings_workspace,
                UI.settings_maintenance,
            ];
            for (row, label) in GROUPS.into_iter().zip(names) {
                let b = l.bounds(Target::Category(NAVIGATION[row]), row, 0);
                c.text(
                    area.x + 22 * s,
                    area.y + (b.y - 24) * s,
                    label,
                    small,
                    k.muted,
                );
            }
        }
        let controls = self.controls(area, scale, view);
        if !view.query.is_empty() && controls.iter().flatten().count() == 2 {
            c.text(
                area.x + (l.nav as i32 + 24) * s,
                area.y + (l.content as i32 + 16) * s,
                UI.no_results,
                body,
                k.text,
            );
        }
        for (index, entry) in controls.iter().flatten().enumerate() {
            let b = entry.bounds;
            let selected = entry.target == Target::Category(self.category)
                || entry.target == Target::About && self.category == CATEGORIES;
            let navigation = entry.target.is_navigation();
            let inset = !navigation;
            if inset || selected {
                c.rounded_rect(b, 7 * scale, if selected { k.selection } else { k.inset });
            }
            if selected {
                c.fill_rect(
                    Rect::new(b.x, b.y + 6 * s, 3 * scale, b.height - 12 * scale),
                    k.text,
                );
            }
            if entry.target == Target::Search {
                c.stroke_rounded_rect(b, 7 * scale, scale, k.line_strong);
            }
            let icon_y = b.y + (b.height as i32 - 18 * s) / 2;
            let symbol = match entry.target {
                Target::Category(1) => Symbol::Device,
                Target::Category(3) => Symbol::Desktop,
                Target::Category(6) => Symbol::Nas,
                Target::Category(7) => Symbol::Clock,
                Target::Category(ACCESSIBILITY) => Symbol::Accessibility,
                Target::OpenApp(i) => crate::apps::symbol(i),
                _ => entry.icon.symbol(),
            };
            c.symbol(
                Rect::new(b.x + 10 * s, icon_y, 18 * scale, 18 * scale),
                symbol,
                k.muted,
            );
            let font = if selected { bold } else { body };
            let room = b.width.saturating_sub(44 * scale);
            let x = b.x + 36 * s;
            let y = b.y + (b.height as i32 - font.height() as i32) / 2;
            // SEM1 always has the whole text; only the painted one is shortened.
            if entry.target == Target::Search && !view.query.is_empty() {
                query_label(c, x, y, view.query, font, k.text, room);
            } else if font.measure(entry.label) <= room {
                c.text(x, y, entry.label, font, k.text);
            } else {
                let value = entry.label.rfind(VALUE).unwrap_or(entry.label.len());
                let (name, value) = entry.label.split_at(value);
                let room = room.saturating_sub(font.measure(value));
                entry_label(c, x, y, name, font, k.text, room);
                let x = x + font.measure(name).min(room) as i32;
                c.text(x, y, value, font, k.text);
            }
            if index == view.focus && self.focus_visible {
                // Navigation rows and window controls keep an inset outline.
                // Free-standing controls need a 2 px gap plus the 2 px stroke.
                let outset = if navigation || entry.target == Target::Back {
                    0
                } else {
                    4 * scale
                };
                let outline = Rect::new(
                    b.x.saturating_sub(outset as i32),
                    b.y.saturating_sub(outset as i32),
                    b.width.saturating_add(2 * outset),
                    b.height.saturating_add(2 * outset),
                );
                c.stroke_rounded_rect(outline, 7 * scale + outset, 2 * scale, k.focus);
            }
        }
    }
}

/// Between the name of a setting and its value in one label.
const VALUE: &str = " · ";
/// Logical space between two lines of explanation.
const LINE_GAP: u32 = 4;

/// Lines of a text, split at word boundaries without allocation. The whole
/// text is also in SEM1, including all address octets of an observation.
fn wrap(mut text: &str, font: Font, width: u32) -> impl Iterator<Item = &str> {
    core::iter::from_fn(move || {
        let mut advance = 0;
        let mut end = text.len();
        for (offset, ch) in text.char_indices() {
            advance += font.advance_64(ch);
            if advance > width * 64 {
                end = offset;
                break;
            }
        }
        if end < text.len() {
            if let Some(space) = text[..end].rfind(' ').filter(|space| *space > 0) {
                end = space;
            }
        }
        let line = &text[..end];
        text = text[end..].trim_start();
        Some(line).filter(|line| !line.is_empty())
    })
}

/// The end of what is typed stays visible, behind an ellipsis.
fn query_label(c: &mut Canvas<'_>, x: i32, y: i32, query: &str, font: Font, ink: u32, room: u32) {
    if font.measure(query) <= room {
        c.text(x, y, query, font, ink);
        return;
    }
    let dots = font.measure("…");
    let start = query
        .char_indices()
        .map(|(at, _)| at)
        .find(|&at| dots + font.measure(&query[at..]) <= room)
        .unwrap_or(query.len());
    c.text(x, y, "…", font, ink);
    c.text(x + dots as i32, y, &query[start..], font, ink);
}

/// What the shell may show after one service exchange.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Service-confirmed state. `defaulted`: no saved record exists.
    Applied {
        theme: Theme,
        reduced_motion: bool,
        /// Pointer size and keep-pointer-visible (CURSOR-SYSTEM.md section 3).
        pointer: (record::PointerSize, bool),
        defaulted: bool,
    },
    /// Nothing was confirmed; the previous state stays and a notice is shown.
    Failed(Kind),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Get,
    Set,
}

/// Compositor report word 928, printed by the kernel as WINDOW:SETTINGS:SHOWN:
/// 0 until a service reply is shown; then the SET1 value of the record the
/// service confirmed (bytes 0 to 6), with `SHOWN`, plus `SHOWN_DEFAULTED` when
/// the service had no saved record. Local defaults and failed requests never
/// change the value. `NOT_SAVED`: a change the user requested is not yet
/// confirmed by a stored record equal to it (the shell's not-saved notice,
/// unless the lockout countdown owns the notice); a timeout or another read
/// does not clear it. Never set before the first reply.
/// `UNAVAILABLE` (value bytes 0, no `SHOWN`, may also carry `NOT_SAVED`):
/// the service answered a GET
/// that its medium could not be read, before any record was confirmed; the
/// shell shows its unavailable notice and local defaults, never as saved.
/// A timeout or refused send never sets it.
/// The flags use byte 7. The SET1 value has the language there, so this word
/// leaves the language out.
pub const REPORT: u64 = 928;
pub const SHOWN: u64 = 1 << 56;
pub const SHOWN_DEFAULTED: u64 = 1 << 57;
pub const NOT_SAVED: u64 = 1 << 58;
pub const UNAVAILABLE: u64 = 1 << 59;

/// Client of the resident settings service (SET1). At most one request is in
/// flight; a change requested meanwhile is dropped. State shown by the shell
/// changes only through `Outcome::Applied`, so a failed, torn or unanswered
/// write is never shown as saved. `now` is any non-decreasing tick counter.
pub struct Client {
    pid: u64,
    epoch: u64,
    timeout: u64,
    next_id: u64,
    /// Last record the service confirmed; keeps the text scale and pointer
    /// settings across SETs.
    committed: Option<record::Settings>,
    pending: Option<(proto::Request, Kind, u64)>,
    /// When the last request went out.
    sent: u64,
    /// The `REPORT` word of the last applied reply.
    shown: u64,
}

impl Client {
    pub const fn new(pid: u64, epoch: u64, timeout: u64) -> Self {
        Self {
            pid,
            epoch,
            timeout,
            next_id: 1,
            committed: None,
            pending: None,
            sent: 0,
            shown: 0,
        }
    }
    fn start(&mut self, now: u64, op: u16, kind: Kind, value: u64) -> Option<[u8; proto::SIZE]> {
        let id = self.next_id;
        // The disk may take its full time for a save; only then it counts as failed.
        let timeout = match kind {
            Kind::Get => self.timeout,
            Kind::Set => self.timeout.max(nieuw_os_sdk_runtime::SYSTEM_REPLY_TICKS),
        };
        let deadline = now.checked_add(timeout)?;
        self.next_id = id.checked_add(1)?;
        let request = proto::Request {
            op,
            id,
            epoch: self.epoch,
            value,
        };
        self.pending = Some((request, kind, deadline));
        self.sent = now;
        Some(request.encode())
    }
    pub fn get(&mut self, now: u64) -> Option<[u8; proto::SIZE]> {
        if self.pending.is_some() {
            return None;
        }
        self.start(now, proto::OP_GET, Kind::Get, 0)
    }
    /// The service holds a stored record (a GET that found one, or a confirmed
    /// SET): its choices are kept across a restart. A defaulted GET is not.
    pub const fn persistent(&self) -> bool {
        self.shown & (SHOWN | SHOWN_DEFAULTED) == SHOWN
    }
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
    /// A save takes so long that the person should see that it still runs.
    pub(super) fn slow_save(&self, now: u64) -> bool {
        matches!(self.pending, Some((_, Kind::Set, _))) && now.saturating_sub(self.sent) >= 100
    }
    pub(super) fn stored(&self) -> Option<record::Settings> {
        self.committed.filter(|_| self.persistent())
    }
    pub fn input(&self) -> Input {
        self.committed.map_or(Input::DEFAULT, |settings| Input {
            right_primary: settings.right_primary(),
            sticky_keys: settings.sticky_keys(),
        })
    }
    pub fn timers(&self) -> Timers {
        self.committed
            .map_or(Timers::DEFAULT, record::Settings::timers)
    }
    /// The stored text size as a step: the largest that is not above it.
    pub fn text_percent(&self) -> u16 {
        let stored = self
            .committed
            .map_or(100, |settings| settings.text_scale_percent());
        let steps = nieuw_os_input_core::wire::TEXT_STEPS;
        steps
            .into_iter()
            .rfind(|&step| step <= stored)
            .unwrap_or(100)
    }
    pub fn region(&self) -> Region {
        self.committed.map_or(Region::DEFAULT, Region::of)
    }
    /// Editing the original settings leaves the other confirmed choices unchanged.
    pub fn set(
        &mut self,
        now: u64,
        theme: Theme,
        reduced_motion: bool,
        pointer: (PointerSize, bool),
    ) -> Option<(Kind, [u8; proto::SIZE])> {
        self.set_all(
            now,
            theme,
            reduced_motion,
            pointer,
            self.input(),
            self.timers(),
            self.region(),
        )
    }
    /// SET with the full desired record. Without a confirmed record the text
    /// scale is unknown, so a GET refreshes instead and the change is dropped.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn set_all(
        &mut self,
        now: u64,
        theme: Theme,
        reduced_motion: bool,
        pointer: (PointerSize, bool),
        input: Input,
        timers: Timers,
        region: Region,
    ) -> Option<(Kind, [u8; proto::SIZE])> {
        let Some(committed) = self.committed else {
            return self.get(now).map(|frame| (Kind::Get, frame));
        };
        // Contrast hides the base theme and System looks like Dark. Keep the
        // stored choice when changing motion or the pointer.
        let (base, contrast) = if self.persistent()
            && theme == Theme::from_record(committed.theme(), committed.contrast())
        {
            (committed.theme(), committed.contrast())
        } else {
            theme.to_record()
        };
        let desired = record::Settings::new(base, committed.text_scale_percent(), reduced_motion)
            .ok()?
            .with_contrast(contrast)
            .with_pointer(pointer.0, pointer.1)
            .with_right_primary(input.right_primary)
            .with_sticky_keys(input.sticky_keys)
            .with_timers(timers);
        self.set_record(now, region.put(desired))
            .map(|frame| (Kind::Set, frame))
    }
    pub(super) fn set_record(
        &mut self,
        now: u64,
        desired: record::Settings,
    ) -> Option<[u8; proto::SIZE]> {
        if self.pending.is_some() || self.committed.is_none() {
            return None;
        }
        self.start(
            now,
            proto::OP_SET,
            Kind::Set,
            nieuw_os_settings_volume_example::encode(desired),
        )
    }
    /// Anything that is not the exact awaited reply from the service is ignored.
    pub fn accept(
        &mut self,
        sender: u64,
        cap_count: usize,
        tag: u64,
        payload: &[u8],
    ) -> Option<Outcome> {
        let (request, kind, _) = self.pending?;
        if sender != self.pid || cap_count != 0 || tag != proto::TAG {
            return None;
        }
        let (status, value) = proto::parse_reply(payload, request)?;
        self.pending = None;
        let confirmed = match (status, kind) {
            (proto::COMMITTED, _) | (proto::DEFAULTED, Kind::Get) => proto::decode(value),
            _ => None,
        };
        let Some(settings) = confirmed else {
            if status == proto::UNAVAILABLE && kind == Kind::Get && self.committed.is_none() {
                self.shown = UNAVAILABLE;
            }
            return Some(Outcome::Failed(kind));
        };
        self.committed = Some(settings);
        let defaulted = if status == proto::DEFAULTED {
            SHOWN_DEFAULTED
        } else {
            0
        };
        // The language is byte 7 of the value; the report has its flags there.
        let value = nieuw_os_settings_volume_example::encode(settings) & (SHOWN - 1);
        self.shown = value | SHOWN | defaulted;
        Some(Outcome::Applied {
            theme: Theme::from_record(settings.theme(), settings.contrast()),
            reduced_motion: settings.reduced_motion(),
            pointer: (settings.pointer_size(), settings.keep_pointer_visible()),
            defaulted: status == proto::DEFAULTED,
        })
    }
    /// True once the service has confirmed a stored record.
    pub const fn has_record(&self) -> bool {
        self.committed.is_some()
    }
    /// The `REPORT` word.
    pub const fn report(&self) -> u64 {
        self.shown
    }
    pub fn expire(&mut self, now: u64) -> Option<Outcome> {
        if self.pending.is_some_and(|(_, _, deadline)| now >= deadline) {
            return self.abort();
        }
        None
    }
    /// The request could not be delivered; a late reply can no longer match.
    pub fn abort(&mut self) -> Option<Outcome> {
        self.pending
            .take()
            .map(|(_, kind, _)| Outcome::Failed(kind))
    }
}

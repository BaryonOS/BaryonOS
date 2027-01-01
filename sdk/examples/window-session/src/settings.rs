//! Native Orbitaal settings presentation and navigation targets.
//!
//! The shell owns input and executes the same session/app commands as its
//! other pages. This module never invents capability grants, recovery codes
//! or persistence acknowledgements. Appearance is local to this settings
//! surface until a trusted settings service is connected.
use crate::apps::window_slot;
use crate::shell::entry_label;
use core::fmt::Write as _;
use nieuw_os_graphics::icon::orbital::Symbol;
use nieuw_os_graphics::text::labels::{dutch, Key, Labels, ENGLISH, UI};
use nieuw_os_graphics::{blend, tokens, Canvas, Font, Icon, Rect, Size, Weight};
use nieuw_os_settings_core as record;
use nieuw_os_settings_volume_example::proto;
pub use record::{Correction, Language, PointerSize, Timers, Zone};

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

const CATEGORY: [(Key, Icon); CATEGORIES] = [
    (Key::system, Icon::Settings),
    (Key::devices, Icon::Apps),
    (Key::internet, Icon::Network),
    (Key::display, Icon::Maximize),
    (Key::settings_apps, Icon::Apps),
    (Key::users, Icon::User),
    (Key::storage, Icon::Folder),
    (Key::time_language, Icon::Refresh),
    (Key::accessibility, Icon::User),
    (Key::privacy, Icon::Shield),
    (Key::settings_updates, Icon::Refresh),
];
/// The name of one category. A text is looked up each time, so ask only for the one needed.
fn category_name(labels: &Labels, index: usize) -> &'static str {
    labels.text(CATEGORY[index].0)
}
pub fn categories(labels: &Labels) -> [(&'static str, Icon); CATEGORIES] {
    CATEGORY.map(|(key, icon)| (labels.text(key), icon))
}
const DEVICES: usize = 1;
pub(super) const DISPLAY: usize = 3;
pub(super) const TIME_LANGUAGE: usize = 7;
const ACCESSIBILITY: usize = 8;
const PRIVACY: usize = 9;
const UPDATES: usize = 10;
pub const SELECTED: usize = PRIVACY;
pub const MAX_CONTROLS: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Search,
    Category(usize),
    About,
    Theme,
    Motion,
    StopMotion,
    Quick,
    EditPins,
    Notifications,
    Pin(usize),
    TextSize,
    PointerSize,
    KeepPointer,
    PrimaryButton,
    StickyKeys,
    BlankTimer,
    LockTimer,
    Language,
    TimeZone,
    SetClock,
    Keyboard,
    Reset,
    UndoReset,
    /// One setting of `RESETS` that would go back to its default.
    Proposed(usize),
    ApplyReset,
    KeepSettings,
    /// Whether the desktop shows the names of documents.
    Documents,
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
            Self::StopMotion => 97,
            Self::Quick => 98,
            Self::EditPins => 99,
            Self::Notifications => 80,
            Self::Pin(i) => 100 + i as u8,
            Self::TextSize => 79,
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
            Self::SetClock => 124,
            Self::Keyboard => 125,
            Self::UndoChange => 96,
            Self::Proposed(i) => 112 + i as u8,
            Self::ApplyReset => 121,
            Self::KeepSettings => 122,
            Self::Documents => 123,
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
            97 => Self::StopMotion,
            98 => Self::Quick,
            99 => Self::EditPins,
            80 => Self::Notifications,
            100..=111 => Self::Pin((action - 100) as usize),
            79 => Self::TextSize,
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
            112..=120 => Self::Proposed((action - 112) as usize),
            121 => Self::ApplyReset,
            122 => Self::KeepSettings,
            123 => Self::Documents,
            124 => Self::SetClock,
            125 => Self::Keyboard,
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
            Self::Search => UI.find_settings(),
            Self::Quick => UI.quick_controls(),
            Self::EditPins => UI.edit_pins(),
            Self::Notifications => UI.notifications(),
            Self::Pin(i) => PINNABLE[i].label(theme, reduced_motion, pointer),
            Self::Category(i) => category_name(&UI, i),
            Self::About => UI.about(),
            Self::Theme => match theme {
                Theme::Dark => UI.dark(),
                Theme::Light => UI.light(),
                Theme::Contrast => UI.contrast(),
            },
            Self::Motion if reduced_motion => UI.reduce_on(),
            Self::Motion => UI.reduce(),
            Self::StopMotion => UI.motion_stop(),
            Self::TextSize => UI.text_size_100(),
            Self::PointerSize => match pointer.0 {
                PointerSize::Standard => UI.pointer_standard(),
                PointerSize::Large => UI.pointer_large(),
                PointerSize::ExtraLarge => UI.pointer_extra_large(),
            },
            Self::KeepPointer if pointer.1 => UI.keep_pointer_on(),
            Self::KeepPointer => UI.keep_pointer(),
            Self::PrimaryButton => UI.primary_left(),
            Self::StickyKeys => UI.sticky_keys(),
            Self::BlankTimer => UI.blank_never(),
            Self::LockTimer => UI.lock_5(),
            Self::Language => UI.language(),
            Self::TimeZone => UI.zone_utc(),
            Self::SetClock => UI.set_clock(),
            Self::Keyboard => UI.keyboard_row(),
            Self::Reset | Self::ApplyReset => UI.reset_settings(),
            Self::Proposed(i) => RESETS[i].label(theme, reduced_motion, pointer),
            Self::KeepSettings => UI.editor_cancel(),
            Self::Documents => UI.desktop_documents_on(),
            Self::UndoReset => UI.undo_reset(),
            Self::UndoChange => UI.undo_change(),
            Self::Lock => UI.lock(),
            Self::Users => UI.switch_user(),
            Self::OpenApp(i) => window_slot(i).map_or(UI.unavailable(), |a| a.label()),
            Self::Shutdown => UI.shutdown(),
            Self::Restart => UI.restart(),
            Self::Back => UI.close(),
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Self::Search => Icon::Search,
            Self::Category(i) => CATEGORY[i].1,
            Self::About
            | Self::Quick
            | Self::EditPins
            | Self::Notifications
            | Self::Pin(_)
            | Self::Theme
            | Self::Motion
            | Self::StopMotion
            | Self::TextSize
            | Self::KeepPointer
            | Self::PointerSize
            | Self::PrimaryButton
            | Self::StickyKeys
            | Self::BlankTimer
            | Self::LockTimer
            | Self::Language
            | Self::TimeZone
            | Self::SetClock
            | Self::Documents
            | Self::Keyboard => Icon::Settings,
            Self::Reset
            | Self::UndoReset
            | Self::UndoChange
            | Self::Proposed(_)
            | Self::ApplyReset => Icon::Settings,
            Self::KeepSettings => Icon::Close,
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
pub struct Entry<'a> {
    pub target: Target,
    pub bounds: Rect,
    pub label: &'a str,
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
    /// The settings service holds stored choices, which can be reset.
    pub persistent: bool,
    /// Whether the choices outlive a restart, in words.
    pub kept: &'static str,
}

/// Geometry shared by drawing, hit-testing and SEM1, in logical pixels. Letters and the
/// rows around them grow with the text size; padding stays. Without room for the list of
/// pages beside the page, it is one button above it.
struct Layout {
    width: u32,
    height: u32,
    /// Height of the title bar and of the button that closes, 6 below its top.
    bar: u32,
    back_height: u32,
    /// Width of the close button, which always shows its whole text.
    back: u32,
    search: u32,
    /// Width of the list of pages, 0 without room for it.
    nav: u32,
    nav_top: u32,
    nav_step: u32,
    group_height: u32,
    about: u32,
    /// Where the explanation of the page starts.
    detail: u32,
    /// The lowest place for a row.
    end: u32,
    /// The least height of a row with one line, and what each further line adds.
    row: u32,
    line: u32,
    /// A sign beside text.
    sign: u32,
}
/// The most rows of one page, or of the list of pages.
const ROWS: usize = 16;
/// Room at the right for the two buttons that show the rest of the page.
const TURN: u32 = 44;

/// What is where on the page: lines of explanation, then rows. When they do not all fit,
/// the page starts later, at the first line or row that `Settings::first` names.
struct Flow {
    l: Layout,
    /// Whether the rows are the pages, which a narrow window shows instead of the page.
    list: bool,
    /// How many lines of explanation there are, and the logical width of all content.
    lines: usize,
    width: u32,
    /// The first line or row in view, and the first one after the view.
    first: usize,
    after: usize,
    count: usize,
    /// Where the first line and each row are; a row out of view has no size.
    top: u32,
    rows: [Rect; ROWS],
}
impl Flow {
    fn turns(&self) -> bool {
        self.first > 0 || self.after < self.count
    }
}
/// Rows need 1.6 times their letters and each further line 1.45 times.
/// The size that is on the screen for a stored one: the step below it.
fn text_step(stored: record::Settings) -> u16 {
    nieuw_os_input_core::wire::TEXT_STEPS
        .into_iter()
        .rfind(|&step| step <= stored.text_scale_percent())
        .unwrap_or(100)
}
pub(crate) fn row_height(font: Font, scale: u32) -> u32 {
    (font.em() * 8).div_ceil(5 * scale)
}
pub(crate) fn line_height(font: Font, scale: u32) -> u32 {
    (font.em() * 29).div_ceil(20 * scale)
}
impl Layout {
    fn bounds(&self, target: Target, row: usize) -> Rect {
        let (x, y, width, height) = match target {
            Target::Search if self.nav == 0 => (24, self.bar + 8, self.width - 48, self.search),
            Target::Search => (12, self.bar + 8, self.nav - 24, self.search),
            Target::Back => (self.width - 12 - self.back, 6, self.back, self.back_height),
            // The page itself, which opens the list.
            _ if self.nav == 0 => (24, self.nav_top - 8, self.width - 48, self.row.max(44)),
            // Pin About below the full list. Filtered rows follow their tab order.
            Target::About if self.group_height == 0 && row == CATEGORIES => {
                (12, self.height - self.about - 32, self.nav - 24, self.about)
            }
            _ => (
                12,
                self.nav_top
                    + row as u32 * self.nav_step
                    + self.group_height * GROUPS.partition_point(|&start| start <= row) as u32,
                self.nav - 24,
                self.nav_step,
            ),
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
    // Keep the built-in names searchable when a language file supplies the visible text.
    [&ENGLISH, dutch(), &*UI]
        .iter()
        .any(|labels| matches(category_name(labels, index), query))
}
/// Match the name of an action, independent of its current value.
fn action_name(label: &str) -> &str {
    label.split_once(" · ").map_or(label, |(name, _)| name)
}
/// Other words for what a page shows, comma-separated, English before Dutch.
/// Only words that the keyboard can type: it drops a hyphen and an apostrophe.
/// Pages that show only "unavailable" have no words. Theme words open
/// Accessibility, as "dark" does.
pub const SYNONYMS: [(usize, &str); 10] = [
    (0, "power off,shut down,shutdown,restart,reboot,afsluiten,uitschakelen,uitzetten,opnieuw opstarten,herstarten"),
    (DEVICES, "usb"),
    (2, "ethernet,connections,ip address,verbindingen,ip adres"),
    (DISPLAY, "monitor,beeldscherm,text size,font size,tekstgrootte,lettergrootte"),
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
            .any(|&(page, words)| page == index && starts_word(words, query))
}
fn starts_word(words: &str, query: &str) -> bool {
    words
        .split(',')
        .filter_map(|word| word.as_bytes().get(..query.len()))
        .any(|start| start.eq_ignore_ascii_case(query.as_bytes()))
}
/// Name matches come first; a page that already matched by name is not repeated.
fn navigation_matches(query: &str) -> impl Iterator<Item = usize> + '_ {
    named_matches(query).chain((0..=CATEGORIES).filter(move |&index| {
        synonym_matches(index, query) && !named_matches(query).any(|named| named == index)
    }))
}
/// Resolve a name to the same control for navigation and keyboard focus.
pub(super) fn matched_control(category: usize, query: &str) -> Option<Target> {
    let page = category_matches(category, query);
    if page && category != TIME_LANGUAGE {
        return None;
    }
    [&ENGLISH, dutch(), &*UI].into_iter().find_map(|labels| {
        CONTROLS
            .iter()
            .filter(|control| {
                control.0 == category
                    && (!matches!(category, 0 | TIME_LANGUAGE) || query.len() >= 3)
            })
            // "Language" also occurs in the page title. Keep partial
            // title matches on the page, but focus the exact action.
            .find(|control| control_matches(labels, control.1, query, page))
            .map(|control| control.1)
    })
}
/// Writes `parts` as letters that can be drawn, as far as there is room.
fn join(out: &mut [u8], parts: [&str; 3]) -> u8 {
    let mut length = 0;
    for letter in parts.iter().flat_map(|part| part.chars()) {
        let letter = crate::places::drawn(letter);
        let Some(room) = out.get_mut(length..length + letter.len_utf8()) else {
            break;
        };
        letter.encode_utf8(room);
        length += letter.len_utf8();
    }
    length as u8
}
/// Every setting that Search can find: its page, and other words for it, written
/// as in `SYNONYMS`.
const CONTROLS: [(usize, Target, &str); 16] = [
    (0, Target::Quick, "pins,shortcuts,vastgezet"),
    (TIME_LANGUAGE, Target::Language, "translation,vertaling"),
    (TIME_LANGUAGE, Target::TimeZone, "clock,summer time,klok,zomertijd"),
    (TIME_LANGUAGE, Target::SetClock, "time,wrong time,tijd"),
    (TIME_LANGUAGE, Target::Keyboard, "azerty,qwerty,qwertz,keys,toetsen,toetsenbord"),
    (DISPLAY, Target::BlankTimer, "screen off,turn off screen,scherm uit"),
    (DISPLAY, Target::LockTimer, "screen lock,lock screen,schermvergrendeling"),
    (DISPLAY, Target::TextSize, "font size,larger text,bigger text,zoom,lettergrootte,grotere tekst"),
    (ACCESSIBILITY, Target::Theme, "appearance,dark mode,light mode,night,colors,colours,uiterlijk,donkere modus,lichte modus,nacht,kleuren"),
    (ACCESSIBILITY, Target::Motion, "animations,animaties"),
    (ACCESSIBILITY, Target::StopMotion, "animations,animaties"),
    (ACCESSIBILITY, Target::PointerSize, "cursor,mouse,muis"),
    (ACCESSIBILITY, Target::KeepPointer, "cursor,mouse,muis"),
    (ACCESSIBILITY, Target::PrimaryButton, "left handed,lefthanded,mouse,muis,linkshandig"),
    (ACCESSIBILITY, Target::StickyKeys, "sticky keys,keyboard,modifier,plaktoetsen,toetsenbord"),
    (PRIVACY, Target::Documents, "recent documents,recent files,history,recente documenten,recente bestanden,geschiedenis"),
];
fn control_matches(labels: &Labels, target: Target, query: &str, whole: bool) -> bool {
    let names = match target {
        // The value is a name here: "dark" finds the theme.
        Target::Theme => {
            return [labels.dark(), labels.light(), labels.contrast()]
                .into_iter()
                .any(|label| matches(label, query))
        }
        Target::Quick => [labels.quick_controls(); 2],
        Target::Language => [labels.language(); 2],
        Target::TimeZone => [labels.zone_utc(); 2],
        Target::SetClock => [labels.set_clock(); 2],
        Target::Keyboard => [labels.keyboard_row(); 2],
        Target::BlankTimer => [labels.blank_never(); 2],
        Target::LockTimer => [labels.lock_5(); 2],
        Target::TextSize => [labels.text_size_100(); 2],
        Target::Motion => [labels.reduce(), labels.motion_normal()],
        Target::StopMotion => [labels.motion_stop(), labels.motion_stopped()],
        Target::PointerSize => [labels.pointer_standard(); 2],
        Target::KeepPointer => [labels.keep_pointer(); 2],
        Target::PrimaryButton => [labels.primary_left(); 2],
        Target::StickyKeys => [labels.sticky_keys(); 2],
        Target::Documents => [labels.desktop_documents(); 2],
        _ => return false,
    };
    names
        .into_iter()
        .any(|name| label_matches(action_name(name), query, whole))
}
/// The page that shows a setting which Search found.
pub(super) fn page_of(target: Target) -> Option<usize> {
    CONTROLS
        .iter()
        .find(|control| control.1 == target)
        .map(|control| control.0)
}
/// What Search offers: pages with this name, then settings, then other pages.
pub(super) fn search_targets(query: &str) -> impl Iterator<Item = Target> + '_ {
    let named = |target: &Target| match *target {
        Target::Category(index) => category_matches(index, query),
        _ => true,
    };
    let controls = CONTROLS
        .iter()
        .filter(move |&&(_, target, words)| {
            query.len() >= 3
                && (starts_word(words, query)
                    || [&ENGLISH, dutch(), &*UI]
                        .into_iter()
                        .any(|labels| control_matches(labels, target, query, false)))
        })
        .map(|control| control.1);
    navigation_targets(query)
        .filter(named)
        .chain(controls)
        .chain(navigation_targets(query).filter(move |target| !named(target)))
}

/// Direct titles, including Dutch "Over", precede indirect action matches.
fn named_matches(query: &str) -> impl Iterator<Item = usize> + '_ {
    let extra_region =
        !category_matches(TIME_LANGUAGE, query) && matched_control(TIME_LANGUAGE, query).is_some();
    let extra_system = matched_control(0, query).is_some();
    let extra_display = matched_control(DISPLAY, query).is_some();
    let extra_accessibility = matched_control(ACCESSIBILITY, query).is_some();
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
        .chain(extra_system.then_some(0))
        .chain(extra_region.then_some(TIME_LANGUAGE))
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
        ENGLISH.about(),
        dutch().about(),
        ENGLISH.about_alias(),
        dutch().about_alias(),
        UI.about(),
        UI.about_alias(),
    ]
    .into_iter()
    .any(|label| matches(label, query))
}
pub(super) fn matches(text: &str, query: &str) -> bool {
    label_matches(text, query, false)
}

// The physical search field types ASCII. Match Latin labels without changing
// what is displayed, the query, or the identity of the selected command.
fn label_matches(text: &str, query: &str, whole: bool) -> bool {
    if text.is_ascii() || !query.is_ascii() || query.is_empty() {
        return if whole {
            text.eq_ignore_ascii_case(query)
        } else {
            query.is_empty()
                || text
                    .as_bytes()
                    .windows(query.len())
                    .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
        };
    }
    let mut keys = text.chars().flat_map(|ch| {
        let c = match ch {
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă'
            | 'ą' | 'æ' | 'Æ' => b'a',
            'ç' | 'Ç' | 'ć' | 'Ċ' | 'ċ' | 'Č' | 'č' => b'c',
            'đ' | 'Đ' => b'd',
            'É' | 'È' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => {
                b'e'
            }
            'ġ' | 'Ġ' => b'g',
            'Ħ' | 'ħ' => b'h',
            'Í' | 'Î' | 'í' | 'î' | 'ï' | 'ī' | 'Į' | 'į' => b'i',
            'ķ' => b'k',
            'Ľ' | 'ľ' | 'ł' | 'Ł' => b'l',
            'ñ' | 'Ñ' | 'ń' | 'ņ' => b'n',
            'Ö' | 'Ó' | 'ó' | 'õ' | 'ö' | 'ő' | 'ø' | 'Ø' | 'ô' => b'o',
            'ř' | 'Ř' => b'r',
            'ß' | 'ś' | 'Š' | 'š' | 'ș' => b's',
            'ť' | 'ț' => b't',
            'Ú' | 'Ü' | 'ú' | 'ü' | 'ū' | 'ű' | 'ų' => b'u',
            'ý' | 'Ý' => b'y',
            'ź' | 'Ż' | 'ż' | 'Ž' | 'ž' => b'z',
            c if c.is_ascii() => c as u8,
            _ => 0xff,
        };
        let next = match ch {
            'ß' => Some(b's'),
            'æ' | 'Æ' => Some(b'e'),
            _ => None,
        };
        core::iter::once(c).chain(next)
    });
    loop {
        let mut at = keys.clone();
        if query
            .bytes()
            .all(|q| at.next().is_some_and(|k| k.eq_ignore_ascii_case(&q)))
        {
            return !whole || at.next().is_none();
        }
        if whole || keys.next().is_none() {
            return false;
        }
    }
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
    /// A reset must not show names again that a person turned off.
    pub hide_documents: bool,
}
impl Region {
    pub(super) const DEFAULT: Self = Self {
        language: Language::NONE,
        zone: Zone::None,
        hide_documents: false,
    };
    pub(super) fn of(settings: record::Settings) -> Self {
        Self {
            language: settings.language(),
            zone: settings.zone(),
            hide_documents: settings.hide_documents(),
        }
    }
    pub(super) fn put(self, settings: record::Settings) -> record::Settings {
        settings
            .with_language(self.language)
            .with_zone(self.zone)
            .with_hide_documents(self.hide_documents)
    }
}

// Only value controls can be pinned. Keep their order stable for the pin buttons' SEM1 IDs.
pub(super) const PINNABLE: [Target; 12] = [
    Target::Theme,
    Target::Motion,
    Target::StopMotion,
    Target::TextSize,
    Target::PointerSize,
    Target::KeepPointer,
    Target::PrimaryButton,
    Target::StickyKeys,
    Target::BlankTimer,
    Target::LockTimer,
    Target::Language,
    Target::TimeZone,
];
/// Quick controls of a person who has not chosen any. They are stored only with a choice.
pub(super) const DEFAULT_PINS: [u8; PINNABLE.len()] = {
    let mut pins = [0; PINNABLE.len()];
    pins[0] = Target::Theme.action();
    pins[1] = Target::TextSize.action();
    pins[2] = Target::Motion.action();
    pins[3] = Target::BlankTimer.action();
    pins
};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Quick {
    Closed,
    Controls,
    Editing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PinState {
    Local,
    Loading,
    Ready,
    Saving,
    Failed,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Settings {
    pub(super) pin_state: PinState,
    quick: Quick,
    pub(super) pins: [u8; PINNABLE.len()],
    pub(super) motion_stopped: bool,
    pub input: Input,
    pub timers: Timers,
    pub region: Region,
    /// The row with the place, in the language of the screen.
    zone_text: [u8; 128],
    keys_text: [u8; 128],
    keys_length: u8,
    zone_length: u8,
    /// What the clock of the computer is off by.
    pub correction: Correction,
    /// Why USB is off, for the page Devices.
    pub(super) usb_off: Option<u8>,
    category: usize,
    theme: Theme,
    focus_visible: bool,
    pub text_percent: u16,
    /// The first line or row in view, when they do not all fit.
    first: usize,
    /// Whether the pages have no place beside the page, and whether their list is open.
    compact: bool,
    list: bool,
    pub(super) undo: Option<record::Settings>,
    /// What was stored before the last change, while Settings stays open.
    pub(super) changed: Option<record::Settings>,
    /// What "Restore defaults" would change, before it does.
    pub(super) reset: Option<Reset>,
}

/// The settings that "Restore defaults" can put back. Language and time zone stay.
const RESETS: [Target; 9] = [
    Target::Theme,
    Target::TextSize,
    Target::Motion,
    Target::PointerSize,
    Target::KeepPointer,
    Target::PrimaryButton,
    Target::StickyKeys,
    Target::BlankTimer,
    Target::LockTimer,
];
/// The proposal of "Restore defaults": each setting that differs, with whether it goes back.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Reset {
    rows: [Option<(bool, Line)>; RESETS.len()],
    apply: Line,
    texts: Texts,
}
/// Where one line is in `Texts`.
type Line = (usize, usize);
/// The lines put together from translated parts, in one room for all: a room for each makes
/// the stack of this program too deep. `tests/reset_languages.rs` measures every language.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Texts {
    bytes: [u8; 1024],
    len: usize,
}
impl Texts {
    /// `pattern` has the order and the words of the language, such as `{now}, becomes {new}`.
    fn line(&mut self, pattern: &str, values: &[(&str, &dyn core::fmt::Display)]) -> Line {
        let start = self.len;
        for piece in pattern.split_inclusive('}') {
            let (words, name) = piece.split_once('{').unwrap_or((piece, ""));
            let _ = self.write_str(words);
            if let Some((_, value)) = values.iter().find(|v| Some(v.0) == name.strip_suffix('}')) {
                let _ = write!(self, "{value}");
            }
        }
        (start, self.len)
    }
    fn get(&self, line: Line) -> &str {
        core::str::from_utf8(&self.bytes[line.0..line.1]).unwrap_or("")
    }
}
impl core::fmt::Write for Texts {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        let room = self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}
/// The day on which the support of this preview ends, as year-month-day (D-8). `None` until
/// the project owner names the day of a release. Only About shows it: nothing may compare it
/// with the clock, because a preview keeps starting and keeps the files open after that day.
const PREVIEW_END: Option<&str> = None;

pub fn preview(end: Option<&'static str>) -> [&'static str; 4] {
    match end {
        Some(end) => [UI.preview_end(), end, UI.preview_after(), ""],
        None => [""; 4],
    }
}

impl Settings {
    pub const fn new() -> Self {
        Self {
            quick: Quick::Closed,
            pin_state: PinState::Local,
            pins: DEFAULT_PINS,
            input: Input::DEFAULT,
            timers: Timers::DEFAULT,
            region: Region::DEFAULT,
            zone_text: [0; 128],
            keys_text: [0; 128],
            keys_length: 0,
            zone_length: 0,
            correction: Correction::NONE,
            usb_off: None,
            motion_stopped: false,
            category: SELECTED,
            theme: Theme::Dark,
            focus_visible: false,
            text_percent: 100,
            first: 0,
            compact: false,
            list: false,
            undo: None,
            changed: None,
            reset: None,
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
    /// Session-local action IDs in the order chosen, without values or rights.
    pub fn pins(&self) -> &[u8] {
        &self.pins[..self
            .pins
            .iter()
            .position(|&id| id == 0)
            .unwrap_or(self.pins.len())]
    }
    pub(super) fn reset_personal(&mut self, state: PinState) {
        // What was chosen is not known while it loads or cannot be read.
        self.pins = if state == PinState::Local {
            DEFAULT_PINS
        } else {
            [0; PINNABLE.len()]
        };
        self.pin_state = state;
        if self.quick != Quick::Closed {
            self.quick = Quick::Controls;
            self.show_start();
        }
    }
    pub(super) fn leave_quick(&mut self, forget: bool) {
        if forget {
            self.pin_state = PinState::Local;
            self.pins = DEFAULT_PINS;
        }
        self.quick = Quick::Closed;
    }
    pub(super) fn loading(&self, target: Target) -> bool {
        target == Target::EditPins && self.pin_state == PinState::Loading
    }
    pub(super) fn quick_action(&mut self, target: Target) {
        match (self.quick, target) {
            (Quick::Closed, Target::Quick) if self.category == 0 => self.quick = Quick::Controls,
            (Quick::Controls, Target::EditPins) if self.pin_state == PinState::Failed => {
                self.pin_state = PinState::Loading
            }
            _ if self.loading(target) => return,
            (Quick::Controls, Target::EditPins) => self.quick = Quick::Editing,
            (Quick::Editing, Target::EditPins) => self.quick = Quick::Controls,
            (Quick::Editing, Target::Pin(i)) => {
                if self.pin_state == PinState::Ready {
                    self.pin_state = PinState::Saving;
                }
                let id = PINNABLE[i].action();
                if let Some(at) = self.pins.iter().position(|&pin| pin == id) {
                    self.pins.copy_within(at + 1.., at);
                    self.pins[PINNABLE.len() - 1] = 0;
                } else if let Some(slot) = self.pins.iter_mut().find(|pin| **pin == 0) {
                    *slot = id;
                }
                return;
            }
            _ => return,
        }
        self.show_start();
    }
    /// How a setting reads when `stored` is in force.
    fn stored_label(&self, target: Target, stored: record::Settings) -> &'static str {
        if target == Target::Motion && stored.motion() == record::Motion::None {
            return UI.reduce_stopped();
        }
        let shown = Self {
            theme: Theme::from_record(stored.theme(), stored.contrast()),
            text_percent: text_step(stored),
            input: Input {
                right_primary: stored.right_primary(),
                sticky_keys: stored.sticky_keys(),
            },
            timers: stored.timers(),
            motion_stopped: false,
            ..*self
        };
        shown.value_label(
            target,
            View {
                query: "",
                focus: 0,
                reduced_motion: stored.reduced_motion(),
                pointer: (stored.pointer_size(), stored.keep_pointer_visible()),
                app_count: 0,
                network_detail: "",
                persistent: true,
                kept: "",
            },
        )
    }
    /// Shows what `usual` would change in `current`. A setting that was left out stays
    /// left out. False when nothing that a person can see differs.
    pub(super) fn propose(&mut self, current: record::Settings, usual: record::Settings) -> bool {
        let old = self.reset.take();
        let mut rows = [None; RESETS.len()];
        let mut texts = Texts {
            bytes: [0; 1024],
            len: 0,
        };
        let (mut chosen, mut all) = (0, 0);
        for (i, target) in RESETS.into_iter().enumerate() {
            let now = self.stored_label(target, current);
            let new = self.stored_label(target, usual);
            if now == new {
                continue;
            }
            let goes = old.and_then(|old| old.rows[i]).is_none_or(|row| row.0);
            let new = new.rsplit_once(VALUE).map_or(new, |(_, value)| value);
            let pattern = if goes {
                UI.reset_becomes()
            } else {
                UI.reset_stays()
            };
            rows[i] = Some((goes, texts.line(pattern, &[("now", &now), ("new", &new)])));
            all += 1;
            chosen += usize::from(goes);
        }
        if all == 0 {
            return false;
        }
        let pattern = if chosen == all {
            UI.reset_settings()
        } else {
            UI.reset_some()
        };
        let apply = texts.line(pattern, &[("chosen", &chosen), ("all", &all)]);
        self.reset = Some(Reset { rows, apply, texts });
        true
    }
    /// Takes one setting out of the proposal, or back in. Call `propose` after it.
    pub(super) fn turn_proposed(&mut self, index: usize) {
        if let Some((goes, _)) = self.reset.as_mut().and_then(|r| r.rows[index].as_mut()) {
            *goes = !*goes;
        }
    }
    /// What the proposal stores, or None when every setting was left out.
    pub(super) fn proposed(
        &self,
        current: record::Settings,
        usual: record::Settings,
    ) -> Option<record::Settings> {
        let rows = self.reset?.rows;
        rows.iter().flatten().find(|row| row.0)?;
        // What nobody could see differ takes the default too.
        let [theme, text, motion, size, keep, button, sticky, blank, lock] = rows.map(|row| {
            if row.is_none_or(|row| row.0) {
                usual
            } else {
                current
            }
        });
        const BLANK: u8 = 7;
        let timers = blank.timers().bits() & BLANK | lock.timers().bits() & !BLANK;
        Some(
            record::Settings::new(theme.theme(), text.text_scale_percent(), true)
                .ok()?
                .with_contrast(theme.contrast())
                .with_motion(motion.motion())
                .with_pointer(size.pointer_size(), keep.keep_pointer_visible())
                .with_right_primary(button.right_primary())
                .with_sticky_keys(sticky.sticky_keys())
                .with_timers(Timers::from_bits(timers)?)
                .with_language(current.language())
                .with_zone(current.zone())
                .with_hide_documents(current.hide_documents()),
        )
    }
    pub fn select(&mut self, category: usize) {
        if category <= CATEGORIES {
            // The button with the name of the page opens the list.
            self.list = self.compact && category == self.category && !self.list;
            self.quick = Quick::Closed;
            self.reset = None;
            self.category = category;
            self.first = 0;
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
            UI.find_settings()
        } else if self.quick != Quick::Closed {
            UI.quick_controls()
        } else if self.reset.is_some() {
            UI.reset_settings()
        } else if self.category == CATEGORIES {
            UI.about()
        } else {
            category_name(&UI, self.category)
        }
    }
    /// `kept`: the sentence of `Client::kept`.
    pub fn detail(&self, query: &str, kept: &'static str) -> &'static str {
        if !query.is_empty() {
            return UI.choose_category();
        }
        match self.category {
            0 if self.quick == Quick::Editing => UI.choose_pins(),
            0 if self.quick == Quick::Controls => match self.pin_state {
                PinState::Local => UI.pins_scope(),
                PinState::Loading => UI.pins_loading(),
                PinState::Ready => UI.pins_saved(),
                PinState::Saving => UI.fs_saving(),
                PinState::Failed => UI.pins_error(),
            },
            0 => UI.session_controls(),
            DEVICES if self.usb_off.is_some() => self.usb()[0],
            DEVICES => UI.devices_input(),
            DISPLAY => UI.display_scope(),
            4 => UI.apps_scope(),
            5 => UI.profile_scope(),
            6 => UI.storage_scope(),
            TIME_LANGUAGE | ACCESSIBILITY => kept,
            PRIVACY => UI.no_access(),
            UPDATES => UI.updates_none(),
            11 => UI.identity(),
            _ => UI.no_settings(),
        }
    }
    /// Whether the choices outlive a restart, on a page whose `detail` does not say so.
    pub fn note(&self, query: &str, kept: &'static str) -> &'static str {
        match self.category {
            0 if query.is_empty()
                && self.quick == Quick::Editing
                && self.pin_state == PinState::Saving =>
            {
                UI.fs_saving()
            }
            DISPLAY if !query.is_empty() => "",
            DISPLAY => kept,
            _ => "",
        }
    }
    /// The lines below `detail`, each on a line of its own; empty ones at the end.
    pub fn notes(&self, query: &str, kept: &'static str) -> [&'static str; 4] {
        if self.category == DEVICES && query.is_empty() {
            // Why USB is off takes every line that a page can say.
            if self.usb_off.is_some() {
                let [_, rest @ ..] = self.usb();
                return rest;
            }
            // Only where choices are kept did this start use a drive that keeps them.
            let drive = if crate::shell::TRY || kept == UI.temporary() {
                ""
            } else {
                UI.devices_drive()
            };
            return [UI.devices_screen(), drive, "", ""];
        }
        if self.category == CATEGORIES && query.is_empty() {
            return preview(PREVIEW_END);
        }
        [self.note(query, kept), "", "", ""]
    }
    /// Why USB is off and what to do, without an empty line between them.
    fn usb(&self) -> [&'static str; 5] {
        let Some(reason) = self.usb_off else {
            return [""; 5];
        };
        let [rule, why, what, code] = crate::no_input::usb(reason);
        let texts = [rule, why, what, UI.ins_code(), code];
        let mut lines = [""; 5];
        for (line, text) in lines
            .iter_mut()
            .zip(texts.into_iter().filter(|text| !text.is_empty()))
        {
            *line = text;
        }
        lines
    }
    fn font(&self, size: Size, weight: Weight, scale: u32) -> Font {
        Font::new(size, weight, scale == 2).percent(self.text_percent)
    }
    fn sign_size(&self) -> u32 {
        18 * u32::from(self.text_percent.clamp(100, 200)) / 100
    }

    /// Left edge, visible text and its byte offset in the complete query.
    pub(super) fn query_run<'a>(
        &self,
        bounds: Rect,
        scale: u32,
        query: &'a str,
        caret: Option<usize>,
    ) -> (i32, &'a str, usize) {
        let font = self.font(Size::Body, Weight::Regular, scale);
        let x = bounds.x + ((18 + self.sign_size()) * scale) as i32;
        let room = bounds.width.saturating_sub((26 + self.sign_size()) * scale);
        let at = caret.unwrap_or(query.len());
        let inset = if caret.is_some() {
            3 * scale
        } else if font.measure(query) > room {
            font.measure("…")
        } else {
            0
        };
        let (text, cursor) = crate::shell::visible_input(
            query,
            at,
            |text| font.measure(text),
            room.saturating_sub(inset),
        );
        let offset = if caret.is_none() { inset } else { 0 };
        (x + offset as i32, text, at - cursor)
    }
    fn frame(&self, area: Rect, scale: u32, view: View<'_>) -> Layout {
        let (width, height) = (area.width / scale, area.height / scale);
        let body = self.font(Size::Body, Weight::Regular, scale);
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let title = self.font(Size::Title, Weight::Semibold, scale);
        let row = row_height(body, scale);
        let sign = self.sign_size();
        let back_height = row.max(32);
        let bar = back_height + 12;
        let search = row.max(36);
        let nav_top = bar + 8 + search + 8;
        let about = row.max(28);
        let step = row.max(32);
        let group = (small.height().div_ceil(scale) + 8).max(32);
        // Reserve a full row for About and keep every target visible.
        let grouped = height >= nav_top + 12 * step + 4 * group + 12;
        let group_height = if grouped && view.query.is_empty() {
            group
        } else {
            0
        };
        let nav_step = if grouped {
            ((height - nav_top - 12 - 4 * group) / 12).min(row.max(34))
        } else {
            (height.saturating_sub(nav_top + about + 32) / CATEGORIES as u32)
                .clamp(row.min(24), row.max(34))
        };
        let nav = (width / 3).min(264);
        // At the usual size a long name is shortened; larger letters get the button.
        let room = nav.saturating_sub(24 + sign + 26) * scale;
        let whole = || {
            let names = categories(&UI).into_iter().map(|(name, _)| name);
            names
                .chain([UI.about(), UI.find_settings()])
                .all(|name| bold.measure(name) <= room)
        };
        let beside = self.text_percent <= 100 || nav_step >= row && whole();
        Layout {
            width,
            height,
            bar,
            back_height,
            back: (body.measure(UI.close()).div_ceil(scale) + sign + 26).max(118),
            search,
            nav: if beside { nav } else { 0 },
            nav_top,
            nav_step,
            group_height,
            about,
            detail: if beside {
                (bar + 36 + title.height().div_ceil(scale)).max(bar + 64)
            } else {
                // The proposal takes the place of the button with the list of pages.
                nav_top
                    + if self.proposes(view) {
                        0
                    } else {
                        row.max(44) + 4
                    }
            },
            end: height - (small.height().div_ceil(scale) + 12).max(28),
            row,
            line: line_height(body, scale),
            sign,
        }
    }
    /// The controls on the page, or the pages themselves where the list has no other place.
    fn items(&self, list: bool, view: View<'_>) -> impl Iterator<Item = Target> {
        let mut out = [None; ROWS];
        if list {
            for (slot, target) in out.iter_mut().zip(navigation_targets(view.query)) {
                *slot = Some(target);
            }
        } else if view.query.is_empty() {
            let content = self.content(view.app_count, view.persistent);
            out[..content.len()].copy_from_slice(&content);
        }
        out.into_iter().flatten()
    }
    fn flow(&self, area: Rect, scale: u32, view: View<'_>) -> Flow {
        let l = self.frame(area, scale, view);
        let pages = navigation_targets(view.query).count();
        let list = l.nav == 0 && (!view.query.is_empty() || self.list && view.focus <= pages);
        let top = if list { l.nav_top } else { l.detail };
        let small = self.font(Size::Small, Weight::Regular, scale);
        let body = self.font(Size::Body, Weight::Regular, scale);
        let step = small.height().div_ceil(scale) + LINE_GAP;
        let mut flow = Flow {
            list,
            lines: 0,
            width: l.width - l.nav - 48,
            first: 0,
            after: 0,
            count: 0,
            top,
            rows: [Rect::new(0, 0, 0, 0); ROWS],
            l,
        };
        // The undo row has its place from the start: no row moves when it comes.
        let waits = !list
            && view.query.is_empty()
            && self.can_undo_change()
            && self.reset.is_none()
            && view.persistent
            && self.changed.is_none();
        let rows = self.items(list, view).count();
        // Keep the existing spacing of the preference rows. On a wide page
        // the last two preferences and the reset actions can each share a row.
        let half = flow.width.saturating_sub(12) / 2;
        let paired = self.category == ACCESSIBILITY
            && self.reset.is_none()
            && flow.l.nav != 0
            && view.query.is_empty()
            && view.persistent
            && [
                UI.reset_settings(),
                UI.undo_reset(),
                UI.undo_change(),
                self.label(Target::TextSize, view),
                UI.motion_stop(),
                UI.motion_stopped(),
            ]
            .iter()
            .all(|label| body.measure(label) <= half.saturating_sub(flow.l.sign + 26) * scale);
        let places = (rows + usize::from(waits) - 2 * usize::from(paired)).max(1) as u32;
        let right = |target| matches!(target, Target::StopMotion | Target::UndoChange);
        let mut heights = [0; ROWS];
        for turns in [false, true] {
            if turns {
                flow.width -= TURN + 8;
            }
            flow.lines = if list {
                0
            } else {
                let texts = self.texts(view).into_iter();
                texts
                    .map(|text| self.lines(view, text, small, flow.width * scale).count())
                    .sum()
            };
            flow.count = flow.lines + rows;
            if flow.count == 0 {
                return flow;
            }
            let content = if list {
                top
            } else {
                (top + flow.lines as u32 * step + 8).max(top + 36)
            };
            let gap = (flow.l.end.saturating_sub(content) / places).clamp(32, 56);
            let gap = if turns { 44 } else { gap };
            let mut total = content;
            for (height, target) in heights.iter_mut().zip(self.items(list, view)) {
                let label = self.label(target, view);
                let lines = label_lines(label, body, (flow.width - flow.l.sign - 26) * scale);
                *height =
                    (gap.min(52) - 8).max(flow.l.row) + (lines.count() as u32 - 1) * flow.l.line;
                if !paired || !right(target) {
                    total += gap.max(*height + 8);
                }
            }
            let place = |flow: &mut Flow, first: usize| {
                flow.first = first;
                flow.after = first;
                flow.rows = [Rect::new(0, 0, 0, 0); ROWS];
                let mut y = top;
                while flow.after < flow.lines && y + step <= flow.l.end {
                    y += step;
                    flow.after += 1;
                }
                if flow.after < flow.lines {
                    return;
                }
                if first == 0 {
                    y = content;
                } else if first < flow.lines {
                    y += 8;
                }
                for (row, (&height, target)) in
                    heights.iter().zip(self.items(list, view)).enumerate()
                {
                    if flow.lines + row < first {
                        continue;
                    }
                    if turns && y + height > flow.l.end {
                        break;
                    }
                    let x = flow.l.nav as i32 + 24;
                    if paired && !turns && right(target) {
                        let mut other = flow.rows[row - 1];
                        other.x += (half + 12) as i32;
                        flow.rows[row] = other;
                    } else {
                        let left =
                            matches!(target, Target::TextSize | Target::Reset | Target::UndoReset);
                        let width = if paired && !turns && left {
                            half
                        } else {
                            flow.width
                        };
                        flow.rows[row] = Rect::new(x, y as i32, width, height);
                        y += gap.max(height + 8);
                    }
                    flow.after = flow.lines + row + 1;
                }
            };
            if !turns {
                if total <= flow.l.end + 8 {
                    place(&mut flow, 0);
                    flow.after = flow.count;
                    return flow;
                }
                continue;
            }
            // No further than the end, and always with the row that has the focus.
            let last = flow.count - 1;
            place(&mut flow, self.first.min(last));
            while flow.first > 0 && flow.after == flow.count {
                let first = flow.first - 1;
                place(&mut flow, first);
                if flow.after < flow.count {
                    place(&mut flow, first + 1);
                    break;
                }
            }
            let before = if list { 1 } else { 1 + pages };
            let row = view.focus.checked_sub(before).filter(|&row| row < rows);
            if let Some(at) = row.map(|row| flow.lines + row) {
                if at == flow.lines {
                    let first = flow.first;
                    place(&mut flow, 0);
                    if flow.after <= at {
                        place(&mut flow, first);
                    }
                }
                if at < flow.first {
                    place(&mut flow, at);
                }
                while flow.after <= at && flow.first < at {
                    let first = flow.first + 1;
                    place(&mut flow, first);
                }
            }
        }
        flow
    }
    /// Back to the top of the page, with the list of pages closed.
    pub fn show_start(&mut self) {
        (self.first, self.list) = (0, false);
    }
    /// Keep what is in view, before an event changes the focus.
    pub fn settle(&mut self, area: Rect, scale: u32, view: View<'_>) {
        let flow = self.flow(area, scale, view);
        self.list = flow.list;
        (self.first, self.compact) = (flow.first, flow.l.nav == 0);
    }
    /// The buttons that show what is before and after the view, and whether there is any.
    pub fn turns(&self, area: Rect, scale: u32, view: View<'_>) -> Option<[(Rect, bool); 2]> {
        let flow = self.flow(area, scale, view);
        flow.turns().then(|| {
            let x = (flow.l.width - 24 - TURN) as i32;
            let low = flow.l.end.saturating_sub(TURN).max(flow.top + TURN + 4);
            [(flow.top, flow.first > 0), (low, flow.after < flow.count)].map(|(y, more)| {
                let button = Rect::new(x, y as i32, TURN, TURN);
                (physical(area, scale, button), more)
            })
        })
    }
    /// Show the part before or after the view. Gives the control that gets the focus.
    pub fn turn(&mut self, forward: bool, area: Rect, scale: u32, mut view: View<'_>) -> usize {
        let flow = self.flow(area, scale, view);
        if (forward && flow.after >= flow.count) || (!forward && flow.first == 0) {
            return view.focus;
        }
        let pages = navigation_targets(view.query).count();
        let before = if flow.list { 1 } else { 1 + pages };
        // The list stays open while its field has the focus.
        let still = if flow.list || !view.query.is_empty() {
            0
        } else {
            category_focus(self.category)
        };
        view.focus = still;
        if forward {
            self.first = flow.after;
        } else {
            let old = flow.first;
            while self.first > 0 {
                self.first -= 1;
                if self.flow(area, scale, view).after < old.max(1) {
                    self.first += 1;
                    break;
                }
            }
        }
        let first_new = self.first;
        let flow = self.flow(area, scale, view);
        self.first = flow.first;
        // A short final page can include rows from the preceding page.
        // Focus the first new row so focus tracking keeps the requested page.
        let start = if forward {
            first_new.saturating_sub(flow.lines)
        } else {
            0
        };
        let row = (start..ROWS).find(|&i| flow.rows[i].width != 0);
        row.map_or(still, |row| before + row)
    }
    /// Skip pending controls and hidden pages in a closed list.
    pub fn skips(&self, target: Target) -> bool {
        self.loading(target)
            || (self.compact
                && !self.list
                && target.is_navigation()
                && (target != self.page() || self.reset.is_some()))
    }
    /// The entry of the page that is open.
    fn page(&self) -> Target {
        if self.category == CATEGORIES {
            Target::About
        } else {
            Target::Category(self.category)
        }
    }
    fn proposes(&self, view: View<'_>) -> bool {
        self.reset.is_some() && view.query.is_empty()
    }
    fn texts<'a>(&self, view: View<'a>) -> [&'a str; 5] {
        if self.proposes(view) {
            return [UI.reset_lead(), "", "", "", ""];
        }
        let detail = if self.category == 2 && view.query.is_empty() {
            view.network_detail
        } else {
            self.detail(view.query, view.kept)
        };
        let [a, b, c, d] = self.notes(view.query, view.kept);
        [detail, a, b, c, d]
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

    /// Where `detail` and, below it, the `notes` are drawn, as far as they are in view.
    pub fn text_bounds(&self, area: Rect, scale: u32, view: View<'_>) -> [Rect; 5] {
        let flow = self.flow(area, scale, view);
        let font = self.font(Size::Small, Weight::Regular, scale);
        let step = font.height().div_ceil(scale) * scale + LINE_GAP * scale;
        let first = physical(
            area,
            scale,
            Rect::new(flow.l.nav as i32 + 24, flow.top as i32, flow.width, 0),
        );
        let mut line = 0;
        let mut end = first.y;
        self.texts(view).map(|text| {
            let lines = self.lines(view, text, font, first.width).count();
            let from = line.max(flow.first);
            line += lines;
            let shown = line.min(flow.after).saturating_sub(from);
            if flow.list || shown == 0 {
                return Rect::new(first.x, end, first.width, 0);
            }
            let y = first.y + ((from - flow.first) as u32 * step) as i32;
            let height = shown as u32 * step - LINE_GAP * scale;
            end = y + height as i32;
            Rect::new(first.x, y, first.width, height)
        })
    }
    /// Same tab order as controls(), including rows outside the viewport.
    pub(super) fn targets<'a>(&'a self, view: View<'a>) -> impl Iterator<Item = Target> + 'a {
        core::iter::once(Target::Search)
            .chain(navigation_targets(view.query))
            .chain(self.items(false, view))
            .chain(core::iter::once(Target::Back))
    }
    /// The row of the time zone names the place.
    pub(super) fn name_zone(&mut self) {
        let names = crate::places::Names::open();
        let place = names.place(self.region.zone).unwrap_or("");
        let parts = [action_name(UI.zone_utc()), VALUE, place];
        self.zone_length = join(&mut self.zone_text, parts);
    }
    pub(super) fn name_keys(&mut self, layout: &str) {
        let parts = [UI.keyboard_row(), VALUE, layout];
        self.keys_length = join(&mut self.keys_text, parts);
    }
    pub(super) fn control_focus(&self, target: Target, view: View<'_>) -> Option<usize> {
        self.targets(view).position(|item| item == target)
    }
    pub fn first_match(&self, query: &str) -> Option<usize> {
        navigation_matches(query).next()
    }
    fn content(&self, app_count: usize, persistent: bool) -> [Option<Target>; ROWS] {
        let mut out = [None; ROWS];
        if self.quick != Quick::Closed {
            out[0] = Some(Target::EditPins);
            if self.quick == Quick::Editing {
                for (i, slot) in out[1..].iter_mut().take(PINNABLE.len()).enumerate() {
                    *slot = Some(Target::Pin(i));
                }
            } else {
                for (slot, &id) in out[1..].iter_mut().zip(self.pins()) {
                    *slot = Target::from_action(id);
                }
                let after = 1 + self.pins().len();
                out[after] = Some(Target::Notifications);
                if self.changed.is_some() {
                    out[after + 1] = Some(Target::UndoChange);
                }
            }
            return out;
        }
        if let Some(reset) = &self.reset {
            let rows = reset.rows.iter().enumerate();
            let rows = rows.filter_map(|(i, row)| row.map(|_| Target::Proposed(i)));
            let ends = [Target::ApplyReset, Target::KeepSettings];
            for (slot, target) in out.iter_mut().zip(rows.chain(ends)) {
                *slot = Some(target);
            }
            return out;
        }
        let items: &[Target] = match self.category {
            0 => &[
                Target::Lock,
                Target::Users,
                Target::Shutdown,
                Target::Restart,
                Target::Quick,
            ],
            DISPLAY => &[
                Target::Theme,
                Target::BlankTimer,
                Target::LockTimer,
                Target::TextSize,
            ],
            5 => &[Target::Users, Target::Lock],
            6 => &[Target::OpenApp(0)],
            TIME_LANGUAGE => &[
                Target::Language,
                Target::TimeZone,
                Target::SetClock,
                Target::Keyboard,
            ],
            ACCESSIBILITY => &[
                Target::Theme,
                Target::Motion,
                Target::PointerSize,
                Target::KeepPointer,
                Target::PrimaryButton,
                Target::StickyKeys,
                Target::TextSize,
                Target::StopMotion,
            ],
            PRIVACY => &[Target::Lock, Target::Documents],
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
        self.quick == Quick::Controls
            || matches!(
                self.category,
                DISPLAY | TIME_LANGUAGE | ACCESSIBILITY | PRIVACY
            )
    }
    pub(super) fn label(&self, target: Target, view: View<'_>) -> &str {
        match (target, &self.reset) {
            (Target::ApplyReset, Some(reset)) => reset.texts.get(reset.apply),
            (Target::Proposed(i), Some(reset)) => {
                reset.rows[i].map_or("", |row| reset.texts.get(row.1))
            }
            (Target::Pin(i), _) => self.label(PINNABLE[i], view),
            (Target::TimeZone, _) if !matches!(self.region.zone, Zone::None | Zone::Utc) => {
                core::str::from_utf8(&self.zone_text[..usize::from(self.zone_length)])
                    .unwrap_or(UI.zone_utc())
            }
            (Target::Keyboard, _) if self.keys_length > 0 => {
                core::str::from_utf8(&self.keys_text[..usize::from(self.keys_length)])
                    .unwrap_or(UI.keyboard_row())
            }
            _ => self.value_label(target, view),
        }
    }
    /// The same words for a setting without a text of its own.
    fn value_label(&self, target: Target, view: View<'_>) -> &'static str {
        match target {
            _ if self.loading(target) => UI.pins_loading(),
            Target::EditPins if self.pin_state == PinState::Failed => UI.pins_reload(),
            Target::EditPins if self.quick == Quick::Editing => UI.finish_pins(),
            Target::PrimaryButton if self.input.right_primary => UI.primary_right(),
            Target::StickyKeys if self.input.sticky_keys => UI.sticky_keys_on(),
            Target::Documents if self.region.hide_documents => UI.desktop_documents(),
            Target::Motion if self.motion_stopped => UI.motion_normal(),
            Target::StopMotion if self.motion_stopped => UI.motion_stopped(),
            Target::TextSize => match self.text_percent {
                125 => UI.text_size_125(),
                150 => UI.text_size_150(),
                200 => UI.text_size_200(),
                _ => UI.text_size_100(),
            },
            Target::BlankTimer => match self.timers.blank_minutes() {
                0 => UI.blank_never(),
                1 => UI.blank_1(),
                5 => UI.blank_5(),
                15 => UI.blank_15(),
                _ => UI.blank_60(),
            },
            Target::LockTimer => match self.timers.lock_minutes() {
                1 => UI.lock_1(),
                5 => UI.lock_5(),
                15 => UI.lock_15(),
                _ => UI.lock_60(),
            },
            _ => target.label(self.theme, view.reduced_motion, view.pointer),
        }
    }
    /// Tab order follows the two columns: search, categories, about, content,
    /// close. Filtering preserves target identity rather than renumbering it.
    pub fn controls(
        &self,
        area: Rect,
        scale: u32,
        view: View<'_>,
    ) -> [Option<Entry<'_>>; MAX_CONTROLS] {
        let flow = self.flow(area, scale, view);
        let hidden = Rect::new(0, 0, 0, 0);
        let mut out = [None; MAX_CONTROLS];
        let mut at = 0;
        let mut add = |target: Target, bounds: Rect| {
            out[at] = Some(Entry {
                target,
                bounds: if bounds.width == 0 {
                    hidden
                } else {
                    physical(area, scale, bounds)
                },
                label: if target == Target::Category(0)
                    && self.quick != Quick::Closed
                    && flow.l.nav == 0
                    && !flow.list
                {
                    UI.quick_controls()
                } else {
                    self.label(target, view)
                },
                icon: match target {
                    Target::Pin(i) if self.pins().contains(&PINNABLE[i].action()) => Icon::Check,
                    Target::Motion if view.reduced_motion && !self.motion_stopped => Icon::Check,
                    Target::StopMotion if self.motion_stopped => Icon::Check,
                    Target::Proposed(i)
                        if self
                            .reset
                            .is_some_and(|r| r.rows[i].is_some_and(|row| row.0)) =>
                    {
                        Icon::Check
                    }
                    Target::KeepPointer if view.pointer.1 => Icon::Check,
                    Target::StickyKeys if self.input.sticky_keys => Icon::Check,
                    Target::Documents if !self.region.hide_documents => Icon::Check,
                    _ => target.icon(),
                },
            });
            at += 1;
        };
        add(Target::Search, flow.l.bounds(Target::Search, 0));
        for (row, target) in navigation_targets(view.query).enumerate() {
            let bounds = if flow.list {
                flow.rows[row]
            } else if flow.l.nav == 0 && (target != self.page() || self.proposes(view)) {
                hidden
            } else {
                flow.l.bounds(target, row)
            };
            add(target, bounds);
        }
        for (row, target) in self.items(false, view).enumerate() {
            add(target, if flow.list { hidden } else { flow.rows[row] });
        }
        add(Target::Back, flow.l.bounds(Target::Back, 0));
        out
    }
    pub fn draw(&self, c: &mut Canvas<'_>, area: Rect, scale: u32, view: View<'_>) {
        self.draw_with_caret(c, area, scale, view, None);
    }
    pub(super) fn draw_with_caret(
        &self,
        c: &mut Canvas<'_>,
        area: Rect,
        scale: u32,
        view: View<'_>,
        caret: Option<usize>,
    ) {
        let flow = self.flow(area, scale, view);
        let l = &flow.l;
        let k = colors(self.theme);
        let s = scale as i32;
        let body = self.font(Size::Body, Weight::Regular, scale);
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let title = self.font(Size::Title, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let r = |x, y, w, h| physical(area, scale, Rect::new(x, y, w, h));
        c.fill_rect(area, k.panel);
        c.fill_rect(
            r(
                l.nav as i32,
                l.bar as i32,
                l.width - l.nav,
                l.height - l.bar,
            ),
            k.pane,
        );
        c.fill_rect(r(l.nav as i32, l.bar as i32, 1, l.height - l.bar), k.line);
        c.symbol(
            r(16, (l.bar - l.sign - 2) as i32 / 2, l.sign + 2, l.sign + 2),
            Symbol::Settings,
            k.text,
        );
        c.text(
            area.x + (l.sign as i32 + 30) * s,
            area.y + (l.bar as i32 - 44) / 2 * s + 10 * s,
            UI.settings(),
            bold,
            k.text,
        );
        if l.nav != 0 {
            c.text(
                area.x + (l.nav as i32 + 24) * s,
                area.y + (l.bar as i32 + 24) * s,
                self.heading(view.query),
                title,
                k.text,
            );
        }
        let step = small.height().div_ceil(scale) * scale + LINE_GAP * scale;
        let shown = self.text_bounds(area, scale, view);
        let mut line = 0;
        for (text, bounds) in self.texts(view).into_iter().zip(shown) {
            let mut y = bounds.y;
            for part in self.lines(view, text, small, flow.width * scale) {
                if !flow.list && (flow.first..flow.after).contains(&line) {
                    c.text(bounds.x, y, part, small, k.muted);
                    y += step as i32;
                }
                line += 1;
            }
        }
        if l.group_height > 0 && l.nav != 0 {
            let names = [
                UI.settings_device(),
                UI.settings_connections(),
                UI.settings_workspace(),
                UI.settings_maintenance(),
            ];
            for (row, label) in GROUPS.into_iter().zip(names) {
                let b = l.bounds(Target::Category(NAVIGATION[row]), row);
                c.text(
                    area.x + 22 * s,
                    area.y + (b.y - l.group_height as i32 + 8) * s,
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
                area.y
                    + if l.nav == 0 {
                        l.nav_top as i32 + 8
                    } else {
                        l.detail as i32 + 52
                    } * s,
                UI.no_results(),
                body,
                k.text,
            );
        }
        for (button, more) in self
            .turns(area, scale, view)
            .into_iter()
            .flatten()
            .zip([false, true])
        {
            let ((b, some), down) = (button, more);
            let ink = if some { k.text } else { k.line };
            c.stroke_rounded_rect(b, 7 * scale, scale, ink);
            let (x, y) = (b.x + b.width as i32 / 2, b.y + b.height as i32 / 2);
            let tip = if down { 4 * s } else { -4 * s };
            c.line(x - 7 * s, y - tip, x, y + tip, 2 * scale, ink);
            c.line(x, y + tip, x + 7 * s, y - tip, 2 * scale, ink);
        }
        for (index, entry) in controls.iter().flatten().enumerate() {
            let b = entry.bounds;
            if b.width == 0 {
                continue;
            }
            let selected = entry.target == Target::Category(self.category)
                || entry.target == Target::About && self.category == CATEGORIES;
            let navigation = entry.target.is_navigation();
            // The page that opens the list is a button.
            let opens = navigation && l.nav == 0 && !flow.list;
            let inset = !navigation || opens;
            if (inset || selected) && !self.loading(entry.target) {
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
            let sign = l.sign * scale;
            let icon_y = b.y + (b.height as i32 - sign as i32) / 2;
            let symbol = match entry.target {
                _ if entry.icon == Icon::Check => Symbol::Check,
                Target::Pin(_) => Symbol::Add,
                Target::Quick => Symbol::Always,
                _ if self.loading(entry.target) => Symbol::Clock,
                Target::EditPins if self.quick == Quick::Editing => Symbol::Check,
                Target::StickyKeys => Symbol::Keyboard,
                Target::KeepPointer => Symbol::Visible,
                Target::TextSize => Symbol::Accessibility,
                Target::TimeZone => Symbol::Location,
                Target::SetClock => Symbol::Clock,
                Target::Keyboard => Symbol::Keyboard,
                Target::Language => Symbol::Internet,
                Target::BlankTimer => Symbol::Desktop,
                Target::LockTimer => Symbol::Lock,
                Target::Documents => Symbol::Visible,
                Target::Reset | Target::ApplyReset => Symbol::Versions,
                Target::Proposed(_) => Symbol::Add,
                Target::UndoChange | Target::UndoReset => Symbol::Back,
                Target::Category(1) => Symbol::Device,
                Target::Category(3) => Symbol::Desktop,
                Target::Category(6) => Symbol::Nas,
                Target::Category(7) => Symbol::Clock,
                Target::Category(ACCESSIBILITY) => Symbol::Accessibility,
                Target::OpenApp(i) => crate::apps::symbol(i),
                _ => entry.icon.symbol(),
            };
            c.symbol(Rect::new(b.x + 10 * s, icon_y, sign, sign), symbol, k.muted);
            let font = if selected { bold } else { body };
            let room = b.width.saturating_sub(sign + 26 * scale);
            let x = b.x + 18 * s + sign as i32;
            let y = b.y + (b.height as i32 - font.height() as i32) / 2;
            // SEM1 always has the whole text; only the painted one is shortened.
            if entry.target == Target::Search && !view.query.is_empty() {
                let (left, text, start) = self.query_run(b, scale, view.query, caret);
                if left > x {
                    c.text(x, y, "…", font, k.text);
                }
                c.text(left, y, text, font, k.text);
                if let Some(at) = caret {
                    let cx = left + font.measure(&text[..at - start]) as i32;
                    c.line(cx, y, cx, y + font.height() as i32 - 1, scale, k.text);
                }
            } else if font.measure(entry.label) <= room {
                c.text(x, y, entry.label, font, k.text);
            } else if !navigation || l.nav == 0 {
                let count = label_lines(entry.label, font, room).count() as i32;
                let step = (l.line * scale) as i32;
                let mut y = y - (count - 1) * step / 2;
                for line in label_lines(entry.label, font, room) {
                    c.text(x, y, line, font, k.text);
                    y += step;
                }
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

/// The lines of a label: a value that does not fit goes below its name.
fn label_lines(label: &str, font: Font, room: u32) -> impl Iterator<Item = &str> {
    let whole = font.measure(label) <= room;
    label
        .split(if whole { "\n" } else { VALUE })
        .flat_map(move |part| wrap(part, font, room))
}

/// Lines of a text, split at word boundaries without allocation. The whole
/// text is also in SEM1, including all address octets of an observation.
pub(crate) fn wrap(mut text: &str, font: Font, width: u32) -> impl Iterator<Item = &str> {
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

/// What the shell may show after one service exchange.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Service-confirmed state. `defaulted`: no saved record of this version exists.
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
/// the service had no saved record of this version. Local defaults and failed requests never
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
    /// Retry an initial unavailable GET at the ordinary read interval.
    retry_get: Option<u64>,
    /// The `REPORT` word of the last applied reply.
    shown: u64,
    /// A reply said that the volume may miss the last saved change.
    change_lost: bool,
    /// Defaults stand in for choices that cannot be read.
    damaged: bool,
    correction: Correction,
    /// The number of the keyboard layout, once a reply with settings gave it.
    keyboard: Option<u8>,
    /// The choices come from the record of a newer version, which takes no change.
    newer: bool,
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
            retry_get: None,
            shown: 0,
            change_lost: false,
            damaged: false,
            correction: Correction::NONE,
            keyboard: None,
            newer: false,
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
        self.retry_get = None;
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
    /// What happens to the choices at a restart. Without a newer version, defaults come from an empty store,
    /// which takes the next choice, or a damaged one, which refuses it.
    pub fn kept(&self) -> &'static str {
        if self.newer {
            return UI.settings_newer();
        }
        match self.shown & (SHOWN | SHOWN_DEFAULTED) {
            0 | SHOWN_DEFAULTED => UI.temporary(),
            SHOWN => UI.saved(),
            _ => UI.none_saved(),
        }
    }
    /// The first read was refused and is asked again later.
    pub(super) fn reads_again(&self) -> bool {
        self.retry_get.is_some()
    }
    /// Also from the record of a newer version, which is shown as defaults and so is not `stored`.
    pub(super) fn motion_stopped(&self) -> bool {
        self.committed
            .is_some_and(|settings| settings.motion() == record::Motion::None)
    }
    pub(super) const fn newer(&self) -> bool {
        self.newer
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
        self.committed.map_or(100, text_step)
    }
    /// `None` while the stored layout is not known. That is not layout 0: a page with a
    /// secret field then has to name the layout it uses.
    pub const fn keyboard(&self) -> Option<u8> {
        self.keyboard
    }
    pub fn region(&self) -> Region {
        let mut region = self.committed.map_or(Region::DEFAULT, Region::of);
        // Who turned the names off must not see them again because that choice is unreadable.
        region.hide_documents |= self.damaged || self.committed.is_none();
        region
    }
    /// Editing the original settings leaves the other confirmed choices unchanged.
    pub fn set(
        &mut self,
        now: u64,
        theme: Theme,
        reduced_motion: bool,
        pointer: (PointerSize, bool),
    ) -> Option<(Kind, [u8; proto::SIZE])> {
        // A binary caller cannot distinguish Reduced from None.
        let motion = match self.committed {
            Some(current) if reduced_motion == current.reduced_motion() => current.motion(),
            _ if reduced_motion => record::Motion::Reduced,
            _ => record::Motion::Normal,
        };
        self.set_all(
            now,
            None,
            theme,
            motion,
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
        percent: Option<u16>,
        theme: Theme,
        motion: record::Motion,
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
        let desired = record::Settings::new(
            base,
            percent.unwrap_or(committed.text_scale_percent()),
            motion != record::Motion::Normal,
        )
        .ok()?
        .with_motion(motion)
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
    /// Another keyboard layout. The settings stay the same.
    pub(super) fn choose_keyboard(&mut self, now: u64, keys: u8) -> Option<[u8; proto::SIZE]> {
        if self.pending.is_some() || self.committed.is_none() {
            return None;
        }
        self.start(now, proto::OP_KEYBOARD, Kind::Set, u64::from(keys))
    }
    pub const fn correction(&self) -> Correction {
        self.correction
    }
    /// Another correction of the clock. The settings stay the same.
    pub(super) fn correct(
        &mut self,
        now: u64,
        correction: Correction,
    ) -> Option<[u8; proto::SIZE]> {
        if self.pending.is_some() || self.committed.is_none() {
            return None;
        }
        let value = u64::from(correction.quarters() as u8);
        self.start(now, proto::OP_CORRECT, Kind::Set, value)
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
        self.change_lost |= proto::change_lost(payload);
        let confirmed = match (status, kind) {
            (proto::COMMITTED, _) | (proto::DEFAULTED, Kind::Get) => proto::decode(value),
            _ => None,
        };
        let Some(settings) = confirmed else {
            if status == proto::UNAVAILABLE && kind == Kind::Get && self.committed.is_none() {
                self.shown = UNAVAILABLE;
                self.retry_get = self.sent.checked_add(self.timeout);
            }
            return Some(Outcome::Failed(kind));
        };
        self.committed = Some(settings);
        self.damaged = proto::damaged(payload);
        self.correction = proto::correction(payload);
        self.keyboard = Some(proto::keyboard(payload));
        self.newer = proto::later(payload);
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
    pub const fn change_lost(&self) -> bool {
        self.change_lost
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
        if self.retry_get.is_some_and(|at| now >= at) {
            self.retry_get = None;
            return Some(Outcome::Failed(Kind::Get));
        }
        None
    }
    /// The request could not be delivered; a late reply can no longer match.
    pub fn abort(&mut self) -> Option<Outcome> {
        self.retry_get = None;
        self.pending
            .take()
            .map(|(_, kind, _)| Outcome::Failed(kind))
    }
}

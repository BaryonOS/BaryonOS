//! Bounded compositor scene policy and damage tracking for the window probe.
//!
//! Coordinates and rectangles use physical pixels; app surfaces are copied
//! into compositor-owned backing before rendering.

use nieuw_os_graphics::blur::frost_scratch_len_downsampled;
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::tokens::{
    component::{horizon_chrome as chrome, horizon_orbit},
    dark::HORIZON_ORBIT_TINT,
};
use nieuw_os_graphics::{cursor, theme, Canvas, Font, Rect, Size, Weight};
/// Removing kept text takes some 200 writes: about two seconds on a hard disk. A stop that
/// waits longer says so.
const STOP_WAIT: u64 = 5 * MONOTONIC_HZ;
/// So long no write may run before a stop that waited goes on.
const STOP_REST: u64 = MONOTONIC_HZ / 5;
/// Orbital ink with a white contrast halo, unchanged from the previous pointer.
pub(crate) const POINTER_STYLE: cursor::Style = cursor::Style {
    ink: 0x172a3a,
    halo: 0xffffff,
};
use nieuw_os_input_core::Event;
use nieuw_os_sdk_runtime::{app_control::STOP_LIMIT, clock::MONOTONIC_HZ};
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{Cursor, KeyAction, KeyboardEvent, PhysicalKey};

use crate::apps::{window_slot, MAX_APPS};
use crate::clipboard::Notice as ClipboardNotice;
use crate::input::Shown;
use crate::orbit::Orbit;
use crate::settings;
#[cfg(any(test, not(feature = "sign-in")))]
use crate::shell::Shell;
use crate::shell::{desktop_shortcut, Chrome};
use crate::sticky::{Row, Stay, StickyKeys};
use crate::typing::Struck;
use crate::window_size::resizable;
use nieuw_os_graphics::icon::orbital::Symbol;

mod appear;
mod beside;
mod board;
mod notices;
mod open;
mod restyle;
pub mod sem1;
mod size;

#[cfg(all(feature = "sign-in", not(test)))]
use crate::auth_broker::{native::Link, Broker};
/// TEST only: the desktop opens after a sign-in with the authentication service.
#[cfg(all(feature = "sign-in", not(test)))]
type Shell = crate::shell::Shell<SignIn, SignIn>;
#[cfg(all(feature = "sign-in", not(test)))]
pub type SignIn = &'static Broker<&'static Link>;

/// Fixed backing capacity under the native image's mapping budget. Every
/// active surface and dock Frost must fit; larger manifest/viewport pairs are
/// refused. Three apps at 1920x1080, scale 2 need 1,616,648 words.
pub const MAX_PIXELS: usize = 1_750_000;
pub const WINDOWS: usize = MAX_APPS;
const TITLE_HEIGHT: u32 = chrome::HEIGHT;
/// Two presses within this many ticks are a double press.
const DOUBLE_PRESS: u64 = nieuw_os_sdk_runtime::clock::MONOTONIC_HZ / 2;

struct FramePress {
    index: usize,
    /// Zero for a title, otherwise the shared edges being resized.
    edge: (i32, i32),
    at: u64,
    point: (u32, u32),
}

/// At least the corner of every panel of the shell.
const PANEL_RADIUS: u32 = 26;
const FRAME_RADIUS: u32 = chrome::RADIUS;
// Keep even the outermost app pixel inside the arc: 12² + 10² < 16².
const FRAME_SIDE: u32 = 4;
const FRAME_BOTTOM: u32 = 6;
/// Dock Frost: logical blur radius and downsample factor (ui/graphics bench:
/// factor 4 fits the frame budget at scale 2).
pub const FROST_BLUR: u32 = 26;
pub const FROST_FACTOR: u32 = 4;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;
#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub body: Rect,
    pub geometry: Geometry,
    pub offset: usize,
}
fn app_name(index: usize) -> &'static str {
    window_slot(index).map_or("", |slot| slot.label())
}
fn work_names() -> [&'static str; WINDOWS] {
    [
        UI.files(),
        UI.calculator(),
        UI.photos(),
        UI.sheets(),
        UI.diagnostics(),
        UI.downloads(),
        "",
        "",
    ]
}
fn work_types() -> [&'static str; WINDOWS] {
    [
        UI.documents(),
        UI.tools(),
        UI.photos(),
        UI.sheets(),
        UI.system(),
        UI.files(),
        "",
        "",
    ]
}
const WORK_ALIASES: [&[&str]; WINDOWS] = [
    &[
        "bestanden",
        "mijn bestanden",
        "mijn materiaal",
        "nebula",
        "documents",
        "folders",
        "mappen",
        "documenten",
        "verkenner",
        "explorer",
        "finder",
        "files",
        "nautilus",
        "dolphin",
    ],
    &[
        "calculator",
        "rekenen",
        "rekenmachine",
        "berekening",
        "gereedschap",
        "tools",
    ],
    &["foto", "afbeeldingen", "images", "photos"],
    &["tabellen", "spreadsheet"],
    &["diagnostics", "status"],
    &["download"],
    &[],
    &[],
];
/// Veld text on the trusted header (Orbitaal panel); contrast is covered by tests.
pub const HEADER_TEXT: u32 = theme::ORBITAAL_DARK.muted;
/// Ctrl+Alt+Delete, the secure attention sequence.
fn attention_key(event: Event) -> bool {
    matches!(event, Event::Key(key) if key.action != KeyAction::Release
        && matches!(key.key, PhysicalKey::Delete | PhysicalKey::KeypadDecimal)
        && key.modifiers.control()
        && key.modifiers.alt())
}
/// Keys that always reach the trusted shell or the outer native routes.
/// Shift+F10 remains the application context-menu chord.
pub fn trusted_shell_key(key: KeyboardEvent) -> bool {
    desktop_shortcut(key)
        || (matches!(key.key, PhysicalKey::L | PhysicalKey::A) && key.modifiers.super_key())
        || matches!(
            key.key,
            PhysicalKey::F3 | PhysicalKey::Menu | PhysicalKey::F12
        )
        || (key.key == PhysicalKey::F10 && !key.modifiers.shift())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AckDecision {
    Locked,
    Ignored,
    Forward(Event),
}

/// The screen dims this long before it turns black.
const DIM_SECONDS: u64 = 15;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkspaceMode {
    #[default]
    Work,
    Focus,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowState {
    Normal,
    Minimized,
}
#[derive(Clone, Copy)]
struct KeyboardMove {
    index: usize,
    origin: Rect,
}
#[derive(Clone, Copy)]
struct Switcher {
    selected: Option<usize>,
    commit_on_alt_release: bool,
    pending_since: Option<u64>,
}
impl Switcher {
    const COLUMNS: usize = 3;

    fn heading(self) -> &'static str {
        if self.commit_on_alt_release {
            UI.switch_window()
        } else {
            UI.resume_work()
        }
    }
    fn hint(self) -> &'static str {
        if self.selected.is_none() {
            UI.no_windows()
        } else if self.commit_on_alt_release {
            UI.switch_hint()
        } else {
            UI.windows_hint()
        }
    }
    fn status(self, index: usize, scene: &Scene) -> &'static str {
        if scene.retired[index] {
            UI.switch_unavailable()
        } else if scene.shell.minimized(index) {
            UI.minimized()
        } else if self.selected == Some(index) {
            UI.switch_selected()
        } else {
            UI.switch_open()
        }
    }
}

const QUERY_BYTES: usize = 32;
struct ProgramPalette {
    open: bool,
    query: [u8; QUERY_BYTES],
    length: usize,
    selected: Option<usize>,
}
impl ProgramPalette {
    const fn new() -> Self {
        Self {
            open: false,
            query: [0; QUERY_BYTES],
            length: 0,
            selected: None,
        }
    }
    fn matches(&self, index: usize) -> bool {
        let query = &self.query[..self.length];
        query.is_empty()
            || [app_name(index), work_names()[index], work_types()[index]]
                .iter()
                .chain(WORK_ALIASES[index].iter())
                .any(|label| {
                    label
                        .as_bytes()
                        .windows(query.len())
                        .any(|part| part.eq_ignore_ascii_case(query))
                })
    }
}
/// One step of the input: `sticky` holds once the service has confirmed the offer.
pub struct PreviewedKeys {
    pub event: Option<Event>,
    /// The event is a release that the desktop still gets; the offer has to wait.
    pub owed: bool,
    /// For `Shell::strike`.
    pub struck: Option<Struck>,
    pub sticky: StickyKeys,
}

/// The typing for a sign-in that goes on while the desktop opens: a password must not end in
/// an app. Every key is dropped until the desktop is on the screen, and after that until no key
/// came for half a second. A key has no time of its own, so only an empty queue ends it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LateKeys {
    #[default]
    Over,
    Opening,
    /// The desktop was painted, or the last of these keys came, at this tick.
    Since(u64),
}
impl LateKeys {
    const PAUSE: u64 = nieuw_os_sdk_runtime::clock::MONOTONIC_HZ / 2;
    pub fn painted(&mut self, now: u64) {
        if *self == Self::Opening {
            *self = Self::Since(now);
        }
    }
    /// No key waits at this tick.
    pub fn drained(&mut self, now: u64) {
        if matches!(*self, Self::Since(last) if now.saturating_sub(last) >= Self::PAUSE) {
            *self = Self::Over;
        }
    }
    /// Whether a key that is pressed now belongs to that typing.
    pub fn take(&mut self, now: u64) -> bool {
        if matches!(self, Self::Since(_)) {
            *self = Self::Since(now);
        }
        *self != Self::Over
    }
}

pub struct Scene {
    pub shell: Shell,
    /// The stop (its CONTROL byte) that waits for a write, the page and the time at which the
    /// user asked, and when a write was last seen.
    stop: Option<(u8, crate::shell::Page, u64, Option<u64>)>,
    last_activity: Option<u64>,
    /// The screen went on without activity; it stays on as long as after activity.
    lit: Option<u64>,
    revoked_keys: u128,
    drain_after_lock: bool,
    late_keys: LateKeys,
    /// Whether the desktop was covered, and by a sign-in page, at the last check.
    cover: [bool; 3],
    /// The app whose question the page of a refused stop promised after sign-in.
    asker: usize,
    /// The page of the last check, on which the keys that stay down were pressed.
    sticky_page: crate::shell::Page,
    /// Every pixel is black until the next input. This never replaces the lock.
    blanked: bool,
    /// Covers everything, also a dark screen: nobody can press a key to see it.
    no_input: crate::no_input::NoInput,
    pub(crate) sticky: StickyKeys,
    dimmed: bool,
    discard_button_tail: bool,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub windows: [Window; WINDOWS],
    active_count: usize,
    /// Bottom to top; only the active prefix participates in rendering/input.
    order: [usize; WINDOWS],
    pub focused: usize,
    retired: [bool; WINDOWS],
    restyles: [Option<restyle::Restyle>; WINDOWS],
    pub pointer: (u32, u32),
    /// Drawn cursor role; only `set_pointer_role` changes it.
    pointer_role: cursor::Role,
    /// Pointer scale of the last drawn frame; see `set_pointer_role`.
    pointer_drawn_scale: u32,
    pointer_owner: usize,
    drag: Option<(usize, i32, i32)>,
    frame_press: Option<FramePress>,
    sizes: size::Sizes,
    /// The app that a person asked to open again, until the end of the turn.
    open_request: Option<usize>,
    /// The app that comes to the front when it runs, until the person does something else.
    awaited: Option<usize>,
    /// The app that stopped while it had the keys.
    struck: Option<usize>,
    last_key: Option<u64>,
    /// The last key came within `PAUSE` of the one before: somebody is typing.
    typing: bool,
    /// Apps that were opened again; the next sign-in waits for no first picture of them.
    reopened: [bool; WINDOWS],
    /// The on-screen keyboard for an app, as it is on screen.
    board: Option<Rect>,
    pub moves: u64,
    pub switches: u64,
    mode: WorkspaceMode,
    clipboard_notice: ClipboardNotice,
    appearing: appear::Appearing,
    app_is_busy: bool,
    palette: ProgramPalette,
    palette_keys: [bool; PhysicalKey::Menu as usize + 1],
    cancelled_keys: [bool; PhysicalKey::Menu as usize + 1],
    window_menu_open: bool,
    window_menu_target: usize,
    window_menu_peer: Option<usize>,
    window_menu_partners: u8,
    choosing_partner: bool,
    window_menu_selected: usize,
    close_request: Option<usize>,
    overlay_pointer: bool,
    close_press: Option<usize>,
    keyboard_move: Option<KeyboardMove>,
    notifications_open: bool,
    notices: notices::Notices,
    /// Where the line above Files was drawn, to clear it when it goes.
    #[cfg(any(test, feature = "document-apps"))]
    question_line: Option<Rect>,
    switcher: Option<Switcher>,
    switcher_keys: [bool; PhysicalKey::Menu as usize + 1],
    switcher_mouse_capture: bool,
    /// Reduced transparency: the dock is opaque glass and Frost is never
    /// computed. A later U05 "no blur" setting switches only this.
    pub transparency_opaque: bool,
    /// Backing index of the dock Frost cache, after the active app surfaces.
    frost_offset: usize,
    /// The wallpaper uses the screen size. The cached crop follows the dock.
    frost: Option<(u32, u32, Rect)>,
    /// Frost computations so far; a cache hit does not count.
    pub frost_renders: u64,
}
/// Backing words the dock Frost needs: the cache plus its blur scratch.
fn frost_len(width: u32, scale: u32) -> usize {
    let height = horizon_orbit::HEIGHT * scale;
    (width * height) as usize + frost_scratch_len_downsampled(width, height, 0, FROST_FACTOR)
}

/// Horizon's focused chrome fades from mist to clear at 64% along 112°.
/// The 5:2 projection keeps the integer gradient fixed across damage tiles.
fn title_mist(c: &mut Canvas<'_>, frame: Rect, scale: u32, chrome: &Chrome) {
    let title = Rect::new(frame.x, frame.y, frame.width, TITLE_HEIGHT * scale);
    let clip = c.bounds();
    if !title.intersects(clip) {
        return;
    }
    let end = (5 * title.width + 2 * title.height) * 64 / 100;
    let radius = FRAME_RADIUS * scale;
    let mist = chrome.mist;
    let right = (clip.x + clip.width as i32).min(frame.x + (end / 5) as i32);
    let bottom = (clip.y + clip.height as i32).min(frame.y + title.height as i32);
    for y in frame.y.max(clip.y)..bottom {
        let dy = (y - frame.y) as u32;
        for x in frame.x.max(clip.x)..right {
            let dx = (x - frame.x) as u32;
            let mut alpha = (mist >> 24) * end.saturating_sub(5 * dx + 2 * dy) / end;
            if dx < radius && dy < radius {
                alpha = alpha * u32::from(nieuw_os_graphics::rounded_coverage(frame, radius, x, y))
                    / 255;
            }
            c.blend_pixel(x, y, mist, alpha as u8);
        }
    }
    c.translucent_rounded_rect(
        Rect::new(
            frame.x + radius as i32,
            frame.y,
            frame.width - 2 * radius,
            scale,
        ),
        0,
        chrome.dock_text,
        35,
    );
}

fn window_definition(index: usize, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let material_width = (width - 400).clamp(480, 960);
    let body_height = (height - 210).clamp(260, 620);
    match index {
        0 => (28, 114, material_width, body_height),
        1 => (width - 348, 140, 320, body_height - 26),
        _ => (
            (72 + (index as u32 - 2) * 32).min(width - 348),
            (144 + (index as u32 - 2) * 24)
                .min(Orbit::bounds(width, height, 1).y as u32 - 260 - FRAME_BOTTOM),
            320,
            260,
        ),
    }
}

impl Scene {
    /// Construct the two-window scene for a supported physical-pixel viewport.
    ///
    /// `scale` must be 1 or 2, the logical viewport at least 800×500, the
    /// physical viewport no larger than 1920×1080, and both surface epochs
    /// nonzero. The backing store must fit within [`MAX_PIXELS`].
    #[cfg(any(test, not(feature = "sign-in")))]
    pub fn new(width: u32, height: u32, scale: u32, epochs: [u64; 2]) -> Result<Self, Invalid> {
        Self::with_apps(width, height, scale, &epochs)
    }

    /// Construct only the app windows named by this boot manifest. Capacity
    /// does not make an inactive slot visible, focusable or addressable.
    /// Inlined, so that the scene is on the stack once and not also in the frame of the caller.
    #[inline(always)]
    pub fn with_apps(
        width: u32,
        height: u32,
        scale: u32,
        epochs: &[u64],
        #[cfg(all(feature = "sign-in", not(test)))] broker: SignIn,
    ) -> Result<Self, Invalid> {
        if !matches!(scale, 1 | 2)
            || width > 1920
            || height > 1080
            || width / scale < 800
            || height / scale < 500
            || !(2..=WINDOWS).contains(&epochs.len())
            || epochs.contains(&0)
            || (0..epochs.len()).any(|index| window_slot(index).is_none())
        {
            return Err(Invalid);
        }
        let (w, h) = (width / scale, height / scale);
        let active_count = epochs.len();
        #[cfg(any(test, not(feature = "sign-in")))]
        let mut shell = Shell::new(false);
        #[cfg(all(feature = "sign-in", not(test)))]
        let mut shell = Shell::with_services(false, broker, broker, &[]);
        if !shell.configure_apps(active_count) {
            return Err(Invalid);
        }
        let mut offset = 0;
        let windows = core::array::from_fn(|i| {
            let (x, y, ww, hh) = if i < active_count {
                window_definition(i, w, h)
            } else {
                (0, 0, 0, 0)
            };
            let window = Window {
                body: Rect::new(
                    (x * scale) as i32,
                    (y * scale) as i32,
                    ww * scale,
                    hh * scale,
                ),
                geometry: Geometry {
                    width,
                    height,
                    epoch: epochs.get(i).copied().unwrap_or(0),
                    assigned: Rectangle {
                        x: 0,
                        y: 0,
                        width: (ww * scale) as u16,
                        height: (hh * scale) as u16,
                    },
                },
                offset,
            };
            offset += (ww * hh * scale * scale) as usize;
            window
        });
        if offset + frost_len(width, scale) > MAX_PIXELS {
            return Err(Invalid);
        }
        for window in &windows[..active_count] {
            window.geometry.validate().map_err(|_| Invalid)?;
        }
        Ok(Self {
            sticky_page: shell.page(),
            shell,
            stop: None,
            last_activity: None,
            lit: None,
            revoked_keys: 0,
            drain_after_lock: false,
            late_keys: LateKeys::default(),
            cover: [true; 3],
            asker: 0,
            blanked: false,
            no_input: Default::default(),
            sticky: StickyKeys::default(),
            dimmed: false,
            discard_button_tail: false,
            width,
            height,
            scale,
            windows,
            active_count,
            order: core::array::from_fn(|i| {
                if i < active_count {
                    (i + 1) % active_count
                } else {
                    i
                }
            }),
            focused: 0,
            retired: [false; WINDOWS],
            restyles: [None; WINDOWS],
            pointer: Cursor::new(width, height).ok_or(Invalid)?.position(),
            pointer_role: cursor::Role::Default,
            pointer_drawn_scale: scale * cursor::SCALE_ONE,
            pointer_owner: 0,
            drag: None,
            moves: 0,
            switches: 0,
            mode: WorkspaceMode::Work,
            clipboard_notice: ClipboardNotice::None,
            appearing: appear::Appearing::new(),
            app_is_busy: false,
            palette: ProgramPalette::new(),
            palette_keys: [false; PhysicalKey::Menu as usize + 1],
            cancelled_keys: [false; PhysicalKey::Menu as usize + 1],
            window_menu_open: false,
            window_menu_target: 0,
            window_menu_peer: None,
            window_menu_partners: 0,
            choosing_partner: false,
            window_menu_selected: 0,
            close_request: None,
            overlay_pointer: false,
            close_press: None,
            keyboard_move: None,
            frame_press: None,
            sizes: size::Sizes::default(),
            open_request: None,
            awaited: None,
            struck: None,
            last_key: None,
            typing: false,
            reopened: [false; WINDOWS],
            board: None,
            notifications_open: false,
            notices: notices::Notices::new(),
            #[cfg(any(test, feature = "document-apps"))]
            question_line: None,
            switcher: None,
            switcher_keys: [false; PhysicalKey::Menu as usize + 1],
            switcher_mouse_capture: false,
            transparency_opaque: false,
            frost_offset: offset,
            frost: None,
            frost_renders: 0,
        })
    }

    /// Seed the surface pixels visible before the first app tiles arrive.
    pub fn initialize_backing(&self, backing: &mut [u32; MAX_PIXELS]) {
        backing.fill(theme::ORBITAAL_DARK.background);
    }

    pub fn active_count(&self) -> usize {
        self.active_count
    }

    pub fn stacking_order(&self) -> &[usize] {
        &self.order[..self.active_count]
    }

    fn palette_matches(&self, index: usize) -> bool {
        index < self.active_count && !self.shell.closed[index] && self.palette.matches(index)
    }

    fn first_palette_match(&self) -> Option<usize> {
        (0..self.active_count).find(|index| self.palette_matches(*index))
    }

    fn next_window(&self, start: usize, reverse: bool, live_only: bool) -> Option<usize> {
        (1..=self.active_count)
            .map(|step| {
                if reverse {
                    (start + self.active_count - step) % self.active_count
                } else {
                    (start + step) % self.active_count
                }
            })
            .find(|index| self.shell.is_window(*index) && (!live_only || !self.retired[*index]))
    }

    /// Recomputes the dock Frost into `backing` only when what lies behind
    /// the dock changed (screen size or dock geometry; the wallpaper is fixed per
    /// palette). Returns whether it computed. The app surfaces in `backing`
    /// are never touched; the cache follows them.
    pub fn refresh_frost(&mut self, backing: &mut [u32]) -> Result<bool, Invalid> {
        let dock = self.dock();
        let key = (self.width, self.height, dock);
        // The light tint over Binding cannot sustain text contrast. Both
        // Light and Contrast use their opaque panels and leave Dark's cache intact.
        if self.transparency_opaque
            || self.shell.settings().theme() != settings::Theme::Dark
            || self.frost == Some(key)
        {
            return Ok(false);
        }
        self.frost = None;
        let cache = (dock.width * dock.height) as usize;
        let end = self.frost_offset + frost_len(dock.width, self.scale);
        let (cache, scratch) = backing
            .get_mut(self.frost_offset..end)
            .ok_or(Invalid)?
            .split_at_mut(cache);
        let mut c = Canvas::new(dock, cache).map_err(|_| Invalid)?;
        // shortcut: Frost samples the wallpaper only; windows moved under the
        // dock are not blurred into it. Key the cache on window frames too
        // if the dock ever shows them through.
        theme::wallpaper(
            &mut c,
            Rect::new(0, 0, self.width, self.height),
            theme::ORBITAAL_DARK,
        );
        c.frosted_rounded_rect_downsampled(
            dock,
            0,
            FROST_BLUR * self.scale,
            HORIZON_ORBIT_TINT & 0x00ff_ffff,
            (HORIZON_ORBIT_TINT >> 24) as u8,
            FROST_FACTOR,
            scratch,
        )
        .map_err(|_| Invalid)?;
        self.frost = Some(key);
        self.frost_renders += 1;
        Ok(true)
    }

    /// The cached dock Frost when it is current and transparency is on.
    pub fn frost_backdrop<'b>(&self, backing: &'b [u32]) -> Option<(Rect, &'b [u32])> {
        let dock = self.dock();
        let len = (dock.width * dock.height) as usize;
        (!self.transparency_opaque
            && self.shell.settings().theme() == settings::Theme::Dark
            && self.frost == Some((self.width, self.height, dock)))
        .then(|| backing.get(self.frost_offset..self.frost_offset + len))
        .flatten()
        .map(|pixels| (dock, pixels))
    }

    /// Return the title-bar frame for a valid window index.
    pub fn frame(&self, index: usize) -> Rect {
        if index >= self.active_count {
            return Rect::default();
        }
        let b = self.windows[index].body;
        Rect::new(
            b.x - (FRAME_SIDE * self.scale) as i32,
            b.y - (TITLE_HEIGHT * self.scale) as i32,
            b.width + 2 * FRAME_SIDE * self.scale,
            b.height + (TITLE_HEIGHT + FRAME_BOTTOM) * self.scale,
        )
    }
    pub fn workspace_mode(&self) -> WorkspaceMode {
        self.mode
    }
    pub fn visible(&self, index: usize) -> bool {
        self.window_state(index) == Some(WindowState::Normal)
            && (self.mode == WorkspaceMode::Work || self.focused == index)
    }
    pub fn window_state(&self, index: usize) -> Option<WindowState> {
        if index >= self.active_count {
            return None;
        }
        self.shell.hidden.get(index).map(|hidden| {
            if *hidden {
                WindowState::Minimized
            } else {
                WindowState::Normal
            }
        })
    }
    pub fn focused_visible(&self) -> bool {
        !self.retired[self.focused] && self.visible(self.focused)
    }
    /// Visual state only. The app receives no input or clipboard authority.
    pub fn keyboard_focus_visible(&self, index: usize) -> bool {
        index == self.focused
            && self.focused_visible()
            && matches!(self.shell.run[index], crate::shell::Run::Running)
            && !self.shell.blocks_apps()
            && !self.overlay_is_open()
            && !self.switcher_is_open()
    }
    /// The surface of the active window; none while a page or a choice is over the windows.
    #[cfg(feature = "app-trees")]
    pub fn active_geometry(&self) -> Option<Geometry> {
        self.keyboard_focus_visible(self.focused)
            .then(|| self.windows[self.focused].geometry)
    }
    fn minimize_state(&mut self, index: usize) -> Result<(), Invalid> {
        if index >= self.active_count {
            return Err(Invalid);
        }
        if self.focused == index {
            if let Some(peer) = self.live_peer(index) {
                self.select(peer)?;
            }
        }
        self.shell.hidden[index] = true;
        self.cancel_pointer();
        Ok(())
    }
    pub fn minimize(&mut self, index: usize, damage: &mut Damage) -> Result<(), Invalid> {
        if self.keyboard_move_is_active() {
            return Err(Invalid);
        }
        self.minimize_state(index)?;
        self.close_window_menu(damage);
        self.mark_leaves(damage);
        Ok(())
    }
    pub fn window_menu_is_open(&self) -> bool {
        self.window_menu_open
    }
    pub fn keyboard_move_is_active(&self) -> bool {
        self.keyboard_move.is_some()
    }
    pub fn overlay_is_open(&self) -> bool {
        self.palette_is_open()
            || self.window_menu_is_open()
            || self.keyboard_move_is_active()
            || self.keyboard_size_is_active()
            || self.notifications_are_open()
    }
    /// Close every Veld overlay; a keyboard move returns to its origin.
    fn close_overlays(&mut self, damage: &mut Damage) {
        self.close_press = None;
        if self.palette_close() {
            damage.mark(self.palette_paint_bounds());
            damage.mark(self.dock());
        }
        self.close_window_menu(damage);
        self.close_notifications(damage);
        self.cancel_keyboard_move(damage);
        self.finish_sizing(true);
        self.overlay_pointer = false;
    }
    pub fn notifications_are_open(&self) -> bool {
        self.notifications_open
    }
    fn begin_keyboard_move(&mut self, damage: &mut Damage) {
        // Movement is compositor-owned, so a retired fallback keeps it like the pointer drag.
        if self.visible(self.focused) {
            self.cancel_pointer();
            self.close_window_menu(damage);
            self.keyboard_move = Some(KeyboardMove {
                index: self.focused,
                origin: self.windows[self.focused].body,
            });
            damage.mark(self.header());
            damage.mark(self.dock());
        }
    }
    fn finish_keyboard_move(&mut self, cancel: bool) {
        if let Some(movement) = self.keyboard_move.take() {
            if cancel {
                // The size can have changed since the start.
                let body = Rect {
                    x: movement.origin.x,
                    y: movement.origin.y,
                    ..self.windows[movement.index].body
                };
                self.windows[movement.index].body = self.fit_body(body);
            }
        }
    }
    fn cancel_keyboard_move(&mut self, damage: &mut Damage) {
        if let Some(movement) = self.keyboard_move {
            damage.mark(self.paint_bounds(movement.index));
            self.finish_keyboard_move(true);
            damage.mark(self.paint_bounds(movement.index));
            damage.mark(self.header());
            damage.mark(self.dock());
        }
    }
    fn position_window(&mut self, index: usize, x: i32, y: i32) -> Result<(), Invalid> {
        let body = self.windows[index].body;
        let side = (FRAME_SIDE * self.scale) as i32;
        let x = x.clamp(side, (self.width - body.width) as i32 - side);
        let y = y.clamp(
            (self.header().height + (TITLE_HEIGHT + 8) * self.scale) as i32,
            self.dock().y - (body.height + FRAME_BOTTOM * self.scale) as i32,
        );
        if (body.x, body.y) != (x, y) {
            let moves = self.moves.checked_add(1).ok_or(Invalid)?;
            self.windows[index].body.x = x;
            self.windows[index].body.y = y;
            self.moves = moves;
            self.keep_move(index);
        }
        Ok(())
    }
    /// The title control under the pointer, if any. The flag is true only while
    /// this window's close press is captured. Topmost visible frame only.
    fn title_hover(&self) -> Option<(usize, Rect, bool)> {
        if self.shell.blocks_apps()
            || self.switcher_is_open()
            || self.overlay_is_open()
            || self.drag.is_some()
            || self.sizing_is_active()
            || self.switcher_mouse_capture
            || (self.overlay_pointer && self.close_press.is_none())
            || self.on_app_board(self.pointer.0, self.pointer.1)
        {
            return None;
        }
        let (x, y) = (self.pointer.0 as i32, self.pointer.1 as i32);
        let &index = self
            .stacking_order()
            .iter()
            .rev()
            .find(|&&i| self.visible(i) && self.frame(i).contains(x, y))?;
        let bounds = [
            self.window_menu_button(index),
            self.minimize_button(index),
            self.maximize_button(index),
            self.close_button(index),
        ]
        .into_iter()
        .find(|button| button.contains(x, y))?;
        let close = bounds == self.close_button(index);
        if close && self.is_retired(index) {
            return None;
        }
        let pressed = close && self.close_press == Some(index);
        (!self.overlay_pointer || pressed).then_some((index, bounds, pressed))
    }
    /// The compositor owns these Orbital title controls. Paint and hit testing
    /// share the same contiguous Horizon targets at the right of the frame.
    fn title_button(&self, index: usize, from_right: u32) -> Rect {
        if index >= self.active_count {
            return Rect::default();
        }
        let frame = self.frame(index);
        let s = self.scale;
        Rect::new(
            frame.x + frame.width as i32
                - ((chrome::CONTROL_RIGHT + chrome::CONTROL_WIDTH * (from_right + 1)) * s) as i32,
            frame.y + ((TITLE_HEIGHT - chrome::CONTROL_HEIGHT) / 2 * s) as i32,
            chrome::CONTROL_WIDTH * s,
            chrome::CONTROL_HEIGHT * s,
        )
    }
    pub fn window_menu_button(&self, index: usize) -> Rect {
        self.title_button(index, 2 + u32::from(resizable(index)))
    }
    pub fn minimize_button(&self, index: usize) -> Rect {
        self.title_button(index, 1 + u32::from(resizable(index)))
    }
    /// Empty for a window that has one size.
    pub fn maximize_button(&self, index: usize) -> Rect {
        if resizable(index) {
            self.title_button(index, 1)
        } else {
            Rect::default()
        }
    }
    pub fn close_button(&self, index: usize) -> Rect {
        self.title_button(index, 0)
    }
    fn menu_rows(&self) -> usize {
        if self.choosing_partner {
            return self.window_menu_partners.count_ones() as usize * 2;
        }
        5 + usize::from(self.window_menu_peer.is_some()) + usize::from(self.has_partner_choice())
    }

    fn has_partner_choice(&self) -> bool {
        self.window_menu_partners.count_ones() > 1
    }

    fn menu_pair(&self, row: usize) -> Option<(usize, bool)> {
        if !self.choosing_partner {
            return None;
        }
        (0..WINDOWS)
            .filter(|i| self.window_menu_partners & (1 << i) != 0)
            .nth(row / 2)
            .map(|i| (i, !row.is_multiple_of(2)))
    }
    /// Physical pixels; the anchor survives closing for shadow damage repair.
    pub fn window_menu_bounds(&self) -> Rect {
        let s = self.scale;
        let button = self.window_menu_button(self.window_menu_target);
        let width = self.shell.wide(300).min(self.width / s - 24) * s;
        let height = (52 + self.menu_rows() as u32 * self.shell.row(s) + self.taller().0) * s;
        Rect::new(
            button
                .x
                .clamp(12 * s as i32, (self.width - 12 * s - width) as i32),
            self.windows[self.window_menu_target]
                .body
                .y
                .min(self.height as i32 - (76 * s + height) as i32)
                .max(52 * s as i32),
            width,
            height,
        )
    }
    fn window_menu_paint_bounds(&self) -> Rect {
        let r = self.window_menu_bounds();
        let pad = 12 * self.scale;
        Rect::new(
            r.x - pad as i32,
            r.y - pad as i32,
            r.width + 2 * pad,
            r.height + 2 * pad,
        )
    }
    fn window_menu_row(&self, index: usize) -> Rect {
        let r = self.window_menu_bounds();
        let s = self.scale;
        Rect::new(
            r.x + 8 * s as i32,
            r.y + ((8 + index as u32 * self.shell.row(s)) * s) as i32,
            r.width - 16 * s,
            (self.shell.row(s) - 4) * s,
        )
    }
    fn open_window_menu(&mut self) {
        // The menu is compositor-owned, so a retired fallback keeps it.
        if self.visible(self.focused) {
            self.palette_close();
            self.cancel_pointer();
            self.window_menu_target = self.focused;
            // Keep the target and row order stable until dismissal.
            self.window_menu_peer = self.swap_peer(self.focused);
            self.window_menu_partners = self.partners(self.focused);
            self.choosing_partner = false;
            self.window_menu_selected = 0;
            self.window_menu_open = true;
        }
    }
    fn close_window_menu(&mut self, damage: &mut Damage) {
        if self.window_menu_open {
            damage.mark(self.window_menu_paint_bounds());
            self.window_menu_open = false;
            damage.mark(self.dock());
        }
    }
    fn activate_window_menu(&mut self) -> Result<(), Invalid> {
        let target = self.window_menu_target;
        if let Some((other, above)) = self.menu_pair(self.window_menu_selected) {
            if self.pair_fits(target, other, above) {
                self.window_menu_open = !self.show_beside(target, other, above)?;
            }
            return Ok(());
        }
        self.window_menu_open = false;
        match self.menu_action(self.window_menu_selected) {
            0 => self.minimize_state(self.window_menu_target)?,
            1 => self.arrange_positions(),
            2 => {
                self.window_menu_open = match self.beside(target) {
                    Ok((other, above)) => !self.show_beside(target, other, above)?,
                    // Keep the disabled row and its explanation in focus.
                    Err(_) => true,
                };
            }
            6 => {
                self.window_menu_open = true;
                self.choosing_partner = true;
                self.window_menu_selected = 0;
            }
            3 => {
                self.cancel_pointer();
                self.mode = match self.mode {
                    WorkspaceMode::Work => WorkspaceMode::Focus,
                    WorkspaceMode::Focus => WorkspaceMode::Work,
                };
            }
            4 => self.request_close(self.window_menu_target),
            5 => {
                if let Some(peer) = self.window_menu_peer {
                    self.swap_places(self.window_menu_target, peer);
                }
            }
            _ => return Err(Invalid),
        }
        Ok(())
    }
    fn request_close(&mut self, index: usize) {
        if !self.shell.blocks_apps() && self.visible(index) && !self.is_retired(index) {
            self.close_request = Some(index);
        }
    }
    /// Intent only: visibility changes after the trusted process-end notice.
    pub fn take_close_request(&mut self) -> Option<usize> {
        self.close_request.take()
    }
    /// Alt+F4 belongs to the shell, including its repeat and release tail.
    /// Dismiss an overlay first; never close an app behind a trusted cover.
    fn close_key(&mut self, key: KeyboardEvent, damage: &mut Damage) -> Result<bool, Invalid> {
        if key.key != PhysicalKey::F4 {
            return Ok(false);
        }
        let index = key.key as usize;
        if key.action == KeyAction::Release
            && (self.palette_keys[index] || self.cancelled_keys[index])
        {
            self.palette_keys[index] = false;
            self.cancelled_keys[index] = false;
            return Ok(true);
        }
        if key.action != KeyAction::Press && self.cancelled_keys[index] {
            return Ok(true);
        }
        if self.palette_keys[index] {
            return Ok(true);
        }
        if !key.modifiers.alt()
            || key.modifiers.control()
            || key.modifiers.shift()
            || key.modifiers.super_key()
        {
            return Ok(false);
        }
        if key.action == KeyAction::Press {
            self.cancelled_keys[index] = false;
            self.palette_keys[index] = true;
            if !self.shell.blocks_apps() {
                if self.switcher_is_open() {
                    self.close_switcher(false, damage)?;
                } else if self.overlay_is_open() {
                    self.close_overlays(damage);
                } else {
                    self.request_close(self.focused);
                }
            }
        }
        Ok(true)
    }
    pub fn toggle_focus(&mut self, damage: &mut Damage) {
        self.cancel_keyboard_move(damage);
        for index in 0..self.active_count {
            damage.mark(self.paint_bounds(index));
        }
        self.mode = match self.mode {
            WorkspaceMode::Work => WorkspaceMode::Focus,
            WorkspaceMode::Focus => WorkspaceMode::Work,
        };
        self.cancel_pointer();
    }
    pub fn arrange(&mut self, damage: &mut Damage) {
        self.cancel_keyboard_move(damage);
        let old: [Rect; WINDOWS] = core::array::from_fn(|i| self.paint_bounds(i));
        self.arrange_positions();
        for (index, bounds) in old.into_iter().take(self.active_count).enumerate() {
            damage.mark(bounds);
            damage.mark(self.paint_bounds(index));
        }
    }
    fn arrange_positions(&mut self) {
        self.cancel_pointer();
        self.mode = WorkspaceMode::Work;
        for index in 0..self.active_count {
            self.restore_body(index);
        }
    }
    /// The header notice, Orbit clock and Windows control belong to Veld.
    pub fn desktop_control_at(&self, x: u32, y: u32) -> bool {
        if self.shell.blocks_apps() || self.on_app_board(x, y) {
            return false;
        }
        let (x, y) = (x as i32, y as i32);
        if self.dock().contains(x, y) {
            let orbit = self.orbit();
            return orbit.status.contains(x, y) || orbit.windows.contains(x, y);
        }
        self.clipboard_notice_bounds().contains(x, y)
    }
    /// Use the same visible clock for notification input and the semantic timer.
    pub fn clock_bounds(&self) -> Rect {
        let s = self.scale;
        if self.shell.blocks_apps() {
            Rect::new((self.width - 136 * s) as i32, 0, 76 * s, 44 * s)
        } else {
            self.orbit().status
        }
    }
    /// Main's trusted shell header; Veld state is drawn inside it, never over it.
    fn header(&self) -> Rect {
        Rect::new(0, 0, self.width, 44 * self.scale)
    }
    /// Open the app palette and reset its query and selection.
    ///
    /// Returns `false` when another workspace overlay is already open.
    pub fn palette_open(&mut self) -> bool {
        if self.overlay_is_open() || self.switcher_is_open() {
            return false;
        }
        self.palette.open = true;
        self.palette.query.fill(0);
        self.palette.length = 0;
        self.palette.selected = Some(self.focused);
        self.drag = None;
        true
    }

    /// Report whether the app palette is open.
    pub fn palette_is_open(&self) -> bool {
        self.palette.open
    }

    pub fn switcher_is_open(&self) -> bool {
        self.switcher.is_some()
    }

    /// Keep the entire mouse gesture in the switcher, even after dismissal.
    /// The native input dispatcher must not route the button-up to the dock.
    pub fn switcher_owns_pointer(&self) -> bool {
        self.switcher.is_some() || self.switcher_mouse_capture
    }

    /// A title drag or dismissed overlay keeps the gesture through button-up
    /// even over Orbit. A trusted cover always takes priority.
    pub fn veld_owns_pointer(&self, x: u32, y: u32) -> bool {
        self.overlay_is_open()
            || (self.desktop_control_at(x, y) && !self.shell.holds_pointer())
            || self.switcher_owns_pointer()
            || ((self.overlay_pointer || self.drag.is_some() || self.sizing_is_active())
                && !self.shell.blocks_apps())
    }

    pub fn switcher_selected(&self) -> Option<usize> {
        self.switcher.and_then(|switcher| switcher.selected)
    }

    /// Open the persistent overview without activating a window.
    pub fn show_windows(&mut self, damage: &mut Damage) {
        if !self.shell.blocks_apps() && !self.overlay_is_open() && !self.switcher_is_open() {
            self.open_windows();
            damage.mark(self.switcher_bounds());
            damage.mark(self.dock());
        }
    }

    fn open_windows(&mut self) {
        self.cancel_pointer();
        self.switcher = Some(Switcher {
            selected: if !self.shell.is_window(self.focused) {
                self.next_window(self.focused, false, false)
            } else {
                Some(self.focused)
            },
            commit_on_alt_release: false,
            pending_since: None,
        });
    }

    /// How much higher a small and a normal line are than at 100 percent.
    fn taller(&self) -> (u32, u32) {
        let taller = |size| self.shell.taller(size, self.scale);
        (taller(Size::Small), taller(Size::Body))
    }
    fn switcher_windows(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.active_count).filter(|index| self.shell.is_window(*index))
    }

    fn switcher_row(&self, selected: usize, down: bool) -> Option<usize> {
        let position = self
            .switcher_windows()
            .position(|index| index == selected)?;
        let columns = Switcher::COLUMNS;
        if !down {
            return self.switcher_windows().nth(position.checked_sub(columns)?);
        }
        // Stop at the last card if the next row is shorter.
        let first = (position / columns + 1) * columns;
        self.switcher_windows()
            .skip(first)
            .take(position % columns + 1)
            .last()
    }

    pub fn switcher_bounds(&self) -> Rect {
        let s = self.scale;
        let count = self.switcher_windows().count();
        let width = if count <= 2 { 620 } else { 740 };
        // Grow the live grid beyond 720p without changing single-row cards.
        let extra = if count > Switcher::COLUMNS {
            (self.height / s).saturating_sub(720)
        } else {
            0
        };
        let width = (self.shell.wide(width) + extra).min(self.width / s - 32);
        let (small, name) = self.taller();
        let height = if count <= Switcher::COLUMNS {
            292 + 3 * small + name
        } else {
            (440 + extra / 2 + 4 * small + 2 * name).min(self.height / s - 104)
        };
        Rect::new(
            (self.width - width * s) as i32 / 2,
            (self.height - height * s) as i32 / 2,
            width * s,
            height * s,
        )
    }

    fn panel_close_button(&self, r: Rect) -> Rect {
        let s = self.scale;
        let x = r.x + (r.width - 44 * s) as i32;
        Rect::new(x, r.y + 12 * s as i32, 32 * s, 32 * s)
    }

    fn paint_panel_close(&self, c: &mut Canvas<'_>, close: Rect) {
        let p = self.shell.chrome().palette;
        let s = self.scale;
        c.rounded_rect(close, 6 * s, p.background);
        c.symbol(
            Rect::new(
                close.x + 8 * s as i32,
                close.y + 8 * s as i32,
                16 * s,
                16 * s,
            ),
            Symbol::Close,
            p.text,
        );
    }

    fn switcher_close_button(&self) -> Option<Rect> {
        self.switcher
            .filter(|chooser| !chooser.commit_on_alt_release)
            .map(|_| self.panel_close_button(self.switcher_bounds()))
    }

    pub fn switcher_card(&self, index: usize) -> Rect {
        if index >= self.active_count || !self.shell.is_window(index) {
            return Rect::default();
        }
        let r = self.switcher_bounds();
        let s = self.scale;
        let count = self.switcher_windows().count();
        let columns = count.clamp(1, Switcher::COLUMNS) as u32;
        let rows = (count as u32).div_ceil(columns);
        let position = (0..index)
            .filter(|other| self.shell.is_window(*other))
            .count() as u32;
        // Keep the approved two-card geometry byte-for-byte; additional
        // manifest windows use a bounded grid within the same overlay.
        let gap = if count <= 2 { 4 } else { 8 };
        let width = (r.width / s - 52 - (columns - 1) * gap) / columns;
        let (small, name) = self.taller();
        let height = if rows == 1 {
            174 + small + name
        } else {
            (r.height / s - 118 - 2 * small - (rows - 1) * 8) / rows
        };
        Rect::new(
            r.x + ((26 + (position % columns) * (width + gap)) * s) as i32,
            r.y + ((58 + small + (position / columns) * (height + 8)) * s) as i32,
            width * s,
            height * s,
        )
    }

    /// Fit a live app image inside its card without stretching its aspect ratio.
    pub fn switcher_preview(&self, index: usize) -> Result<Rect, Invalid> {
        if index >= self.active_count || !self.shell.is_window(index) {
            return Err(Invalid);
        }
        self.preview_in_card(index, self.switcher_card(index))
    }

    fn preview_in_card(&self, index: usize, card: Rect) -> Result<Rect, Invalid> {
        let body = self.windows[index].body;
        if body.width == 0 || body.height == 0 {
            return Err(Invalid);
        }
        let s = self.scale;
        let (small, name) = self.taller();
        let (maxw, maxh) = (card.width - 32 * s, card.height - (62 + small + name) * s);
        let (w, h) =
            if u64::from(body.width) * u64::from(maxh) > u64::from(body.height) * u64::from(maxw) {
                (
                    maxw,
                    (u64::from(body.height) * u64::from(maxw) / u64::from(body.width)) as u32,
                )
            } else {
                (
                    (u64::from(body.width) * u64::from(maxh) / u64::from(body.height)) as u32,
                    maxh,
                )
            };
        if w == 0 || h == 0 {
            return Err(Invalid);
        }
        Ok(Rect::new(
            card.x + (card.width - w) as i32 / 2,
            card.y + 10 * s as i32 + (maxh - h) as i32 / 2,
            w,
            h,
        ))
    }

    fn close_switcher(&mut self, commit: bool, damage: &mut Damage) -> Result<(), Invalid> {
        if let Some(switcher) = self.switcher {
            if let Some(selected) = switcher.selected.filter(|_| commit) {
                self.select(selected)?;
            }
            self.switcher = None;
            damage.mark(self.switcher_bounds());
            for index in 0..self.active_count {
                damage.mark(self.paint_bounds(index));
            }
            damage.mark(self.dock());
        }
        Ok(())
    }

    /// Alt+Tab previews without changing focus; the last Alt release commits.
    /// Owned repeats and releases stay in the shell after dismissal.
    pub fn switcher_key(
        &mut self,
        key: KeyboardEvent,
        damage: &mut Damage,
    ) -> Result<bool, Invalid> {
        if self.close_key(key, damage)? {
            return Ok(true);
        }
        let index = key.key as usize;
        if let Some(mut switcher) = self.switcher {
            // Trusted shell, lock and recovery shortcuts must not be trapped
            // behind the unprivileged Alt+Tab overlay.
            if matches!(key.action, KeyAction::Press | KeyAction::Repeat)
                && ((key.key == PhysicalKey::L && key.modifiers.super_key())
                    || matches!(
                        key.key,
                        PhysicalKey::F3 | PhysicalKey::Menu | PhysicalKey::F10 | PhysicalKey::F12
                    ))
            {
                self.close_switcher(false, damage)?;
                return Ok(false);
            }
            self.switcher_keys[index] = key.action != KeyAction::Release;
            match (key.key, key.action) {
                (PhysicalKey::LeftAlt | PhysicalKey::RightAlt, KeyAction::Release)
                    if switcher.commit_on_alt_release && !key.modifiers.alt() =>
                {
                    self.close_switcher(true, damage)?;
                }
                (PhysicalKey::Escape, KeyAction::Press) => self.close_switcher(false, damage)?,
                (PhysicalKey::Enter | PhysicalKey::KeypadEnter, KeyAction::Press) => {
                    self.close_switcher(true, damage)?;
                }
                (PhysicalKey::Up | PhysicalKey::Down, KeyAction::Press | KeyAction::Repeat) => {
                    if let Some(target) = switcher.selected.and_then(|selected| {
                        self.switcher_row(selected, key.key == PhysicalKey::Down)
                    }) {
                        switcher.selected = Some(target);
                        self.switcher = Some(switcher);
                        damage.mark(self.switcher_bounds());
                    }
                }
                (PhysicalKey::Tab, KeyAction::Press)
                | (PhysicalKey::Left | PhysicalKey::Right, KeyAction::Press | KeyAction::Repeat) => {
                    let reverse = key.key == PhysicalKey::Left
                        || (key.key == PhysicalKey::Tab && key.modifiers.shift());
                    switcher.selected = switcher
                        .selected
                        .and_then(|selected| self.next_window(selected, reverse, false));
                    self.switcher = Some(switcher);
                    damage.mark(self.switcher_bounds());
                }
                _ => {}
            }
            return Ok(true);
        }
        if self.switcher_keys[index] {
            if key.action == KeyAction::Release {
                self.switcher_keys[index] = false;
            }
            return Ok(true);
        }
        if key.key != PhysicalKey::Tab
            || key.action != KeyAction::Press
            || key.modifiers.control()
            || self.shell.blocks_apps()
        {
            return Ok(false);
        }
        if key.modifiers.super_key() {
            if key.modifiers.alt() || key.modifiers.shift() || self.overlay_is_open() {
                return Ok(false);
            }
            self.show_windows(damage);
            self.switcher_keys[index] = true;
            self.switcher_keys[PhysicalKey::LeftSuper as usize] = key.modifiers.left_super;
            self.switcher_keys[PhysicalKey::RightSuper as usize] = key.modifiers.right_super;
            return Ok(true);
        }
        if !key.modifiers.alt() {
            return Ok(false);
        }
        let Some(selected) = self.next_window(self.focused, key.modifiers.shift(), false) else {
            return Ok(false);
        };
        // With no visible app, returning from the desktop is itself a switch.
        if self.switcher_windows().count() == 1
            && (!self.shell.hidden[selected]
                || self.retired[selected]
                || self.shell.run[selected] != crate::shell::Run::Running)
        {
            return Ok(false);
        }
        if self.palette_close() {
            damage.mark(self.palette_bounds());
            damage.mark(self.dock());
        }
        // The switcher's Alt release commits a selection, which a keyboard
        // move rejects; roll the move back to its origin first.
        self.cancel_keyboard_move(damage);
        self.cancel_pointer();
        self.switcher = Some(Switcher {
            selected: Some(selected),
            commit_on_alt_release: true,
            pending_since: self.last_activity,
        });
        self.switcher_keys[index] = true;
        self.switcher_keys[PhysicalKey::LeftAlt as usize] = key.modifiers.left_alt;
        self.switcher_keys[PhysicalKey::RightAlt as usize] = key.modifiers.right_alt;
        damage.mark(self.switcher_bounds());
        damage.mark(self.dock());
        Ok(true)
    }

    /// Return the current ASCII app-name query.
    pub fn palette_query(&self) -> &str {
        core::str::from_utf8(&self.palette.query[..self.palette.length]).expect("ASCII app query")
    }

    /// Append one permitted ASCII letter, digit, or space to the open query.
    ///
    /// Returns `false` if the palette is closed, the query is full, or the
    /// byte is not accepted.
    pub fn palette_insert(&mut self, byte: u8) -> bool {
        if !self.palette.open
            || self.palette.length == QUERY_BYTES
            || !(byte.is_ascii_alphanumeric() || byte == b' ')
        {
            return false;
        }
        self.palette.query[self.palette.length] = byte;
        self.palette.length += 1;
        self.palette.selected = self.first_palette_match();
        true
    }

    /// Remove the last query byte and refresh the selected match.
    pub fn palette_backspace(&mut self) -> bool {
        if !self.palette.open || self.palette.length == 0 {
            return false;
        }
        self.palette.length -= 1;
        self.palette.query[self.palette.length] = 0;
        self.palette.selected = self.first_palette_match();
        true
    }

    /// Move selection to the next matching app, wrapping in the requested
    /// direction; return whether the selection changed.
    pub fn palette_next(&mut self, reverse: bool) -> bool {
        if !self.palette.open {
            return false;
        }
        let before = self.palette.selected;
        let start = before.unwrap_or(if reverse { 0 } else { self.active_count - 1 });
        self.palette.selected = (1..=self.active_count)
            .map(|step| {
                if reverse {
                    (start + self.active_count - step) % self.active_count
                } else {
                    (start + step) % self.active_count
                }
            })
            .find(|index| self.palette_matches(*index));
        self.palette.selected != before
    }

    /// Return the selected app only while it still matches the open query.
    pub fn palette_selected(&self) -> Option<usize> {
        self.palette
            .selected
            .filter(|index| self.palette.open && self.palette_matches(*index))
    }

    /// Close the palette and clear its query and selection.
    pub fn palette_close(&mut self) -> bool {
        if !self.palette.open {
            return false;
        }
        self.palette.open = false;
        self.palette.query.fill(0);
        self.palette.length = 0;
        self.palette.selected = None;
        true
    }
    /// Physical pixels, stable while open and after close for damage repair.
    pub fn palette_bounds(&self) -> Rect {
        let columns = if self.active_count <= 3 { 1 } else { 2 };
        let rows = (self.active_count as u32).div_ceil(columns);
        let width = self.shell.wide(if columns == 1 { 540 } else { 740 });
        let width = width.min(self.width / self.scale - 32) * self.scale;
        let height = (144 + 2 * self.taller().0 + self.taller().1 + rows * 56) * self.scale;
        let top = (84 * self.scale).min(self.height - 72 * self.scale - height);
        Rect::new((self.width - width) as i32 / 2, top as i32, width, height)
    }
    pub fn palette_paint_bounds(&self) -> Rect {
        let r = self.palette_bounds();
        let pad = 12 * self.scale;
        Rect::new(
            r.x - pad as i32,
            r.y - pad as i32,
            r.width + 2 * pad,
            r.height + 2 * pad,
        )
    }
    fn palette_field(&self, panel: Rect) -> Rect {
        let s = self.scale;
        let (small, body) = self.taller();
        Rect::new(
            panel.x + 24 * s as i32,
            panel.y + ((48 + small) * s) as i32,
            panel.width - 48 * s,
            (32 + body) * s,
        )
    }

    fn palette_row(&self, index: usize) -> Option<Rect> {
        if !self.palette.open || index >= self.active_count || !self.palette_matches(index) {
            return None;
        }
        let row = (0..index)
            .filter(|other| self.palette_matches(*other))
            .count();
        let bounds = self.palette_bounds();
        let s = self.scale;
        let columns = if self.active_count <= 3 { 1 } else { 2 };
        let row_width = (bounds.width - 32 * s - (columns - 1) * 8 * s) / columns;
        Some(Rect::new(
            bounds.x + (16 * s + row as u32 % columns * (row_width + 8 * s)) as i32,
            bounds.y
                + ((96 + self.taller().0 + self.taller().1 + row as u32 / columns * 56) * s) as i32,
            row_width,
            48 * s,
        ))
    }

    /// Return the matching app row under a physical-pixel position.
    pub fn palette_hit(&self, x: u32, y: u32) -> Option<usize> {
        (0..self.active_count).find(|index| {
            self.palette_row(*index)
                .is_some_and(|row| row.contains(x as i32, y as i32))
        })
    }
    /// Returns true only for keys owned by trusted workspace controls.
    /// Route a keyboard event to the palette when it owns the event.
    ///
    /// Handled keys mark affected workspace controls in `damage`. Returns `Ok(true)`
    /// when consumed and `Ok(false)` for unrelated keys.
    pub fn palette_key(
        &mut self,
        key: KeyboardEvent,
        damage: &mut Damage,
    ) -> Result<bool, Invalid> {
        // Workspace overlays must never swallow the trusted lock/search/session
        // shortcuts or the native shutdown/fault routes owned by the outer loop.
        if matches!(key.action, KeyAction::Press | KeyAction::Repeat) && trusted_shell_key(key) {
            self.close_overlays(damage);
            self.shell.close_app_board();
            return Ok(false);
        }
        let index = key.key as usize;
        // Keep ownership through key-up, including cancelled workspace keys.
        if key.action == KeyAction::Release
            && (self.palette_keys[index] || self.cancelled_keys[index])
        {
            self.palette_keys[index] = false;
            self.cancelled_keys[index] = false;
            return Ok(true);
        }
        if key.action == KeyAction::Press {
            self.cancelled_keys[index] = false;
        } else if self.cancelled_keys[index] {
            return Ok(true);
        }
        // No workspace shortcut acts below the lock screen or another cover.
        if self.shell.blocks_apps() {
            return Ok(false);
        }
        // Physical input takes over from the on-screen keyboard.
        if key.action == KeyAction::Press
            && self.shell.close_app_board()
            && key.key == PhysicalKey::Escape
        {
            self.palette_keys[index] = true;
            return Ok(true);
        }
        let frames = core::array::from_fn(|i| self.paint_bounds(i));
        let states = self.shell.hidden;
        let focus = self.focused;
        let mode = self.mode;
        if self.notifications_are_open() {
            if matches!(key.action, KeyAction::Press | KeyAction::Repeat) {
                self.palette_keys[index] = true;
                if key.action == KeyAction::Press {
                    match key.key {
                        PhysicalKey::Escape => self.close_notifications(damage),
                        PhysicalKey::Tab | PhysicalKey::Up | PhysicalKey::Down => self
                            .next_notification(
                                key.key == PhysicalKey::Up
                                    || key.key == PhysicalKey::Tab && key.modifiers.shift(),
                            ),
                        PhysicalKey::Delete => self.dismiss_notification(),
                        PhysicalKey::Enter | PhysicalKey::KeypadEnter | PhysicalKey::Space => {
                            if self.notification_close_has_focus() {
                                self.close_notifications(damage);
                            } else {
                                self.use_notification();
                                for index in 0..self.active_count {
                                    damage.mark(self.paint_bounds(index));
                                }
                                damage.mark(self.dock());
                            }
                        }
                        _ => {}
                    }
                }
            }
            damage.mark(self.notifications_paint_bounds());
            damage.mark(self.clipboard_notice_bounds());
            return Ok(true);
        }
        if key.key == PhysicalKey::N
            && key.modifiers.alt()
            && !key.modifiers.control()
            && !key.modifiers.shift()
            && !key.modifiers.super_key()
            && !self.overlay_is_open()
        {
            if key.action == KeyAction::Press && !self.palette_keys[index] {
                self.palette_keys[index] = true;
                self.open_notifications(damage);
            }
            return Ok(true);
        }
        if let Some(movement) = self.keyboard_move {
            if matches!(key.action, KeyAction::Press | KeyAction::Repeat) {
                self.palette_keys[index] = true;
                let step = (if key.modifiers.shift() { 1 } else { 16 }) * self.scale as i32;
                let body = self.windows[movement.index].body;
                match key.key {
                    PhysicalKey::Escape => self.finish_keyboard_move(true),
                    PhysicalKey::Enter | PhysicalKey::KeypadEnter
                        if key.action == KeyAction::Press =>
                    {
                        self.finish_keyboard_move(false)
                    }
                    PhysicalKey::Left => {
                        self.position_window(movement.index, body.x - step, body.y)?
                    }
                    PhysicalKey::Right => {
                        self.position_window(movement.index, body.x + step, body.y)?
                    }
                    PhysicalKey::Up => {
                        self.position_window(movement.index, body.x, body.y - step)?
                    }
                    PhysicalKey::Down => {
                        self.position_window(movement.index, body.x, body.y + step)?
                    }
                    _ => {}
                }
            }
            if !self.keyboard_move_is_active() {
                damage.mark(Rect::new(0, 0, self.width, 40 * self.scale));
                damage.mark(self.dock());
            }
            self.mark_window_changes(frames, states, focus, mode, damage);
            return Ok(true);
        }
        if self.keyboard_size_is_active() {
            if matches!(key.action, KeyAction::Press | KeyAction::Repeat) {
                self.palette_keys[index] = true;
                match key.key {
                    PhysicalKey::Escape => self.finish_sizing(true),
                    PhysicalKey::Enter | PhysicalKey::KeypadEnter
                        if key.action == KeyAction::Press =>
                    {
                        self.finish_sizing(false)
                    }
                    key_code => self.size_key(key_code, key.modifiers.shift()),
                }
            }
            if !self.keyboard_size_is_active() {
                damage.mark(self.header());
                damage.mark(self.dock());
            }
            self.mark_window_changes(frames, states, focus, mode, damage);
            return Ok(true);
        }
        let size_chord = key.key == PhysicalKey::F8
            && key.modifiers.alt()
            && !key.modifiers.control()
            && !key.modifiers.shift()
            && !key.modifiers.super_key();
        let place_chord = matches!(
            key.key,
            PhysicalKey::Left
                | PhysicalKey::Right
                | PhysicalKey::Up
                | PhysicalKey::Down
                | PhysicalKey::F11
        ) && key.modifiers.super_key()
            && !key.modifiers.alt()
            && !key.modifiers.control()
            && !key.modifiers.shift();
        // An app that got the press before Super was held also gets the release.
        let released = key.action == KeyAction::Release && !self.palette_keys[index];
        if (size_chord || place_chord) && !released && !self.overlay_is_open() {
            if key.action == KeyAction::Press && !self.palette_keys[index] {
                self.palette_keys[index] = true;
                self.cancel_pointer();
                if size_chord {
                    self.begin_sizing(self.focused, (1, 1), true, None);
                    damage.mark(self.header());
                    damage.mark(self.dock());
                } else {
                    self.shell.super_was_used();
                    self.place_key(key.key);
                    self.mark_window_changes(frames, states, focus, mode, damage);
                }
            }
            return Ok(true);
        }
        let move_chord = key.key == PhysicalKey::F7
            && key.modifiers.alt()
            && !key.modifiers.control()
            && !key.modifiers.shift()
            && !key.modifiers.super_key();
        if move_chord && !self.palette_is_open() {
            if key.action == KeyAction::Press && !self.palette_keys[index] {
                self.palette_keys[index] = true;
                self.begin_keyboard_move(damage);
            }
            return Ok(true);
        }
        if self.window_menu_is_open() {
            damage.mark(self.window_menu_paint_bounds());
            if matches!(key.action, KeyAction::Press | KeyAction::Repeat) {
                self.palette_keys[index] = true;
                match key.key {
                    PhysicalKey::Escape if key.action == KeyAction::Repeat => {}
                    PhysicalKey::Escape if self.choosing_partner => {
                        self.choosing_partner = false;
                        self.window_menu_selected =
                            3 + usize::from(self.window_menu_peer.is_some());
                    }
                    PhysicalKey::Escape => self.window_menu_open = false,
                    PhysicalKey::Up | PhysicalKey::Down | PhysicalKey::Tab => {
                        let reverse = key.key == PhysicalKey::Up
                            || (key.key == PhysicalKey::Tab && key.modifiers.shift());
                        self.window_menu_selected = (self.window_menu_selected
                            + if reverse { self.menu_rows() - 1 } else { 1 })
                            % self.menu_rows();
                    }
                    PhysicalKey::Enter | PhysicalKey::KeypadEnter
                        if key.action == KeyAction::Press =>
                    {
                        self.activate_window_menu()?;
                    }
                    _ => {}
                }
            }
            if !self.window_menu_is_open() {
                damage.mark(self.dock());
            } else {
                damage.mark(self.window_menu_paint_bounds());
            }
            self.mark_window_changes(frames, states, focus, mode, damage);
            return Ok(true);
        }
        if !self.palette_is_open() {
            if self.palette_keys[index] {
                return Ok(true);
            }
            if key.modifiers.alt()
                && !key.modifiers.control()
                && !key.modifiers.super_key()
                && matches!(key.key, PhysicalKey::F9 | PhysicalKey::Space)
            {
                if key.action == KeyAction::Press {
                    self.palette_keys[index] = true;
                    if key.key == PhysicalKey::F9 {
                        self.minimize(self.focused, damage)?;
                    } else {
                        self.open_window_menu();
                        damage.mark(self.window_menu_paint_bounds());
                        damage.mark(self.dock());
                    }
                }
                return Ok(true);
            }
            if matches!(key.key, PhysicalKey::F7 | PhysicalKey::F8)
                && !key.modifiers.alt()
                && !key.modifiers.control()
                && !key.modifiers.super_key()
            {
                if key.action == KeyAction::Press {
                    self.palette_keys[index] = true;
                    if key.key == PhysicalKey::F7 {
                        self.toggle_focus(damage);
                    } else {
                        self.arrange(damage);
                    }
                }
                return Ok(true);
            }
            if self.shell.blocks_apps()
                || key.key != PhysicalKey::K
                || !key.modifiers.control()
                || key.modifiers.alt()
                || key.modifiers.super_key()
                || key.action != KeyAction::Press
            {
                return Ok(false);
            }
            self.palette_keys[index] = true;
            self.cancel_pointer();
            self.palette_open();
        } else if matches!(key.action, KeyAction::Press | KeyAction::Repeat) {
            self.palette_keys[index] = true;
            match key.key {
                PhysicalKey::Escape => {
                    self.palette_close();
                }
                PhysicalKey::Enter | PhysicalKey::KeypadEnter if key.action == KeyAction::Press => {
                    if let Some(index) = self.palette_selected() {
                        self.select(index)?;
                        self.palette_close();
                    }
                }
                PhysicalKey::Tab if key.action == KeyAction::Press => {
                    self.palette_next(key.modifiers.shift());
                }
                PhysicalKey::Up | PhysicalKey::Down => {
                    self.palette_next(key.key == PhysicalKey::Up);
                }
                PhysicalKey::Backspace => {
                    self.palette_backspace();
                }
                _ if !key.modifiers.control()
                    && !key.modifiers.alt()
                    && !key.modifiers.super_key() =>
                {
                    use PhysicalKey::*;
                    let keys = [
                        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y,
                        Z, Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8,
                        Digit9, Space,
                    ];
                    if let Some(index) = keys.iter().position(|candidate| *candidate == key.key) {
                        let mut byte = b"abcdefghijklmnopqrstuvwxyz0123456789 "[index];
                        if key.modifiers.shift() ^ key.modifiers.caps_lock {
                            byte = byte.to_ascii_uppercase();
                        }
                        self.palette_insert(byte);
                    }
                }
                _ => {}
            }
        }
        damage.mark(self.palette_paint_bounds());
        damage.mark(self.dock());
        self.mark_window_changes(frames, states, focus, mode, damage);
        Ok(true)
    }

    /// Return the dock task button currently under the pointer, unless the
    /// palette is open.
    pub fn hovered_task(&self) -> Option<usize> {
        let (x, y) = (self.pointer.0 as i32, self.pointer.1 as i32);
        if !self.dock().contains(x, y)
            || self.palette_is_open()
            || self.switcher_is_open()
            || self.shell.blocks_apps()
            || self.on_app_board(self.pointer.0, self.pointer.1)
        {
            return None;
        }
        let orbit = self.orbit();
        (0..self.active_count).find(|&index| orbit.app(index).contains(x, y))
    }

    /// Forget palette key ownership and close it, marking affected regions.
    pub fn cancel_palette_input(&mut self, damage: &mut Damage) {
        // Keep ownership until release, even when focus loss closes an overlay.
        for (cancelled, owned) in self.cancelled_keys.iter_mut().zip(&mut self.palette_keys) {
            *cancelled |= *owned;
            *owned = false;
        }
        self.switcher_keys.fill(false);
        self.switcher_mouse_capture = false;
        self.close_switcher(false, damage)
            .expect("cancellation cannot select");
        self.close_press = None;
        self.overlay_pointer = false;
        self.close_window_menu(damage);
        self.close_notifications(damage);
        self.cancel_keyboard_move(damage);
        self.finish_sizing(true);
        if self.palette_close() {
            damage.mark(self.palette_paint_bounds());
            damage.mark(self.dock());
        }
    }

    /// Apply pointer input and mark every old and new region that needs repaint.
    pub fn mouse_with_damage(
        &mut self,
        x: u32,
        y: u32,
        down: bool,
        held: bool,
        damage: &mut Damage,
    ) -> Result<Option<usize>, Invalid> {
        let hover = self.hovered_task();
        let palette_open = self.palette_is_open();
        let switcher_open = self.switcher_is_open();
        let menu_open = self.window_menu_is_open();
        let move_active = self.keyboard_move_is_active();
        let notifications_open = self.notifications_are_open();
        let menu_bounds = self.window_menu_paint_bounds();
        let states = self.shell.hidden;
        let mode = self.mode;
        let focus = self.focused;
        let frames = core::array::from_fn(|i| self.paint_bounds(i));
        damage.mark(self.pointer_bounds());
        let recipient = self.mouse(x, y, down, held)?;
        #[cfg(any(test, feature = "document-apps"))]
        if down && recipient == Some(self.focused) && self.shell.app_window.shown().is_none() {
            // The acknowledged press set last_activity. Only routing knows who got it.
            if let Some(now) = self.last_activity {
                self.press_near_question(false, now);
            }
        }
        damage.mark(self.pointer_bounds());
        damage.track_title_controls(self);
        // Both task buttons can change appearance when hover moves or vanishes.
        if hover != self.hovered_task() {
            for index in [hover, self.hovered_task()].into_iter().flatten() {
                damage.mark(self.task_button(index));
            }
        }
        if palette_open || self.palette_is_open() {
            damage.mark(self.palette_paint_bounds());
            damage.mark(self.dock());
        }
        if switcher_open || self.switcher_is_open() {
            damage.mark(self.switcher_bounds());
            if !switcher_open {
                damage.mark(self.dock());
            }
            if !self.switcher_is_open() {
                for index in 0..self.active_count {
                    damage.mark(self.paint_bounds(index));
                }
                damage.mark(self.dock());
            }
        }
        if menu_open {
            damage.mark(menu_bounds);
        }
        if self.window_menu_is_open() {
            damage.mark(self.window_menu_paint_bounds());
        }
        if notifications_open || self.notifications_are_open() {
            damage.mark(self.notifications_paint_bounds());
            damage.mark(self.clipboard_notice_bounds());
            damage.mark(self.dock());
        }
        if move_active && !self.keyboard_move_is_active() {
            damage.mark(self.header());
            damage.mark(self.dock());
        }
        self.mark_window_changes(frames, states, focus, mode, damage);
        Ok(recipient)
    }
    fn mark_window_changes(
        &mut self,
        frames: [Rect; WINDOWS],
        states: [bool; WINDOWS],
        focus: usize,
        mode: WorkspaceMode,
        damage: &mut Damage,
    ) {
        if focus != self.focused || states != self.shell.hidden {
            damage.mark(self.dock());
        }
        let empty = |items: &[bool]| !items[..self.active_count].contains(&false);
        if states != self.shell.hidden && empty(&states) != empty(&self.shell.hidden) {
            damage.mark(self.shell.desktop_area(self.width, self.height, self.scale));
        }
        let raised = self.sizes.raised.take();
        for (index, frame) in frames.into_iter().take(self.active_count).enumerate() {
            if raised == Some(index)
                || frame != self.paint_bounds(index)
                || focus != self.focused
                || mode != self.mode
                || states[index] != self.shell.hidden[index]
            {
                damage.mark(frame);
                damage.mark(self.paint_bounds(index));
            }
        }
    }
    pub fn update_pointer(&mut self, x: u32, y: u32, damage: &mut Damage) {
        let hover = self.hovered_task();
        damage.mark(self.pointer_bounds());
        self.pointer = (x, y);
        damage.mark(self.pointer_bounds());
        damage.track_title_controls(self);
        if hover != self.hovered_task() {
            for index in [hover, self.hovered_task()].into_iter().flatten() {
                damage.mark(self.task_button(index));
            }
        }
    }

    /// Return the physical-pixel bounds reserved for clipboard status text.
    pub fn clipboard_notice_bounds(&self) -> Rect {
        let percent = u32::from(self.shell.text_percent());
        // Larger letters end where the network begins, see the header of the shell.
        let ends = if percent > 100 {
            300 + 110 + (18 + 200) * percent / 100
        } else {
            540
        };
        let left = 300 * self.scale;
        let width = self.width.saturating_sub(ends * self.scale);
        // Keep the status text and its mouse target to the left of the Files chooser.
        #[cfg(any(test, feature = "document-apps"))]
        let width = self.question_line.map_or(width, |line| {
            width.min((line.x as u32).saturating_sub(left))
        });
        Rect::new(left as i32, 0, width, 44 * self.scale)
    }

    /// Say in the header that the focused app holds up a session action.
    pub fn set_app_is_busy(&mut self, busy: bool) -> bool {
        core::mem::replace(&mut self.app_is_busy, busy) != busy
    }
    pub(crate) fn header_status(&self) -> &'static str {
        if self.app_is_busy {
            UI.app_is_busy()
        } else {
            self.notification(0)
                .map_or(UI.notifications(), |notice| notice.text)
        }
    }

    /// Return a window's repaint bounds, including its one-pixel contour.
    pub fn paint_bounds(&self, index: usize) -> Rect {
        if index >= self.active_count {
            return Rect::default();
        }
        let f = self.frame(index);
        Rect::new(
            f.x - 12 * self.scale as i32,
            f.y - 8 * self.scale as i32,
            f.width + 24 * self.scale,
            f.height + 24 * self.scale,
        )
    }

    /// A shell page change can retain the already opaque surround. App/window
    /// visibility changes and entering/leaving the cover need a full repaint.
    /// Header, footer and pointer damage are tracked separately by the caller.
    pub fn shell_damage<const N: usize>(
        &self,
        was_blocked: bool,
        was_hidden: [bool; N],
        previous_panel: Rect,
    ) -> Rect {
        if was_blocked
            && self.shell.blocks_apps()
            && N >= self.active_count
            && was_hidden[..self.active_count] == self.shell.hidden[..self.active_count]
        {
            let panel = self.shell_bounds();
            // Settings owns a wider cover and omits the legacy footer outside
            // its panel. Entering or leaving it must also erase that surround.
            if previous_panel.width != panel.width {
                return Rect::new(0, 0, self.width, self.height);
            }
            // Retain old bounds as well when a page shrinks. All rectangles
            // come from this compositor, and the union is clipped to viewport.
            let left = previous_panel.x.min(panel.x).clamp(0, self.width as i32);
            let top = previous_panel.y.min(panel.y).clamp(0, self.height as i32);
            let right = (i64::from(previous_panel.x) + i64::from(previous_panel.width))
                .max(i64::from(panel.x) + i64::from(panel.width))
                .clamp(0, i64::from(self.width));
            let bottom = (i64::from(previous_panel.y) + i64::from(previous_panel.height))
                .max(i64::from(panel.y) + i64::from(panel.height))
                .clamp(0, i64::from(self.height));
            Rect::new(
                left,
                top,
                (right - i64::from(left)) as u32,
                (bottom - i64::from(top)) as u32,
            )
        } else {
            Rect::new(0, 0, self.width, self.height)
        }
    }
    /// Compatibility for clients that only receive the contrast bit. Switching
    /// between Dark and Light still invalidates the surround without a notification.
    pub fn appearance_change(&self, delivered: Option<bool>, damage: &mut Damage) -> Option<bool> {
        let changed = delivered != Some(self.shell.high_contrast());
        let previous = (!changed).then_some(damage.legacy_theme);
        let theme = self.theme_change(previous, damage)?;
        damage.legacy_theme = theme;
        changed.then_some(theme.0 == settings::Theme::Contrast)
    }

    /// The system appearance to deliver to every app: the confirmed shown value
    /// when it differs from `delivered`, which starts `None` so a replacement
    /// compositor also corrects apps that kept an older value. A change damages
    /// the whole viewport: a Settings page change damages only its panel, while
    /// the surround changes colour too.
    pub fn theme_change(
        &self,
        delivered: Option<(settings::Theme, &'static str)>,
        damage: &mut Damage,
    ) -> Option<(settings::Theme, &'static str)> {
        self.shell.confirmed_high_contrast()?;
        let shown = (self.shell.settings().theme(), UI.language_tag());
        if delivered == Some(shown) {
            return None;
        }
        damage.mark(Rect::new(0, 0, self.width, self.height));
        Some(shown)
    }
    /// A size or motion change alone updates opted-in apps without repainting the surround.
    pub fn look_change(&self, delivered: Option<Shown>, damage: &mut Damage) -> Option<Shown> {
        self.shell.confirmed_high_contrast()?;
        let shown = Shown::new(
            self.shell.settings().theme(),
            self.shell.text_percent(),
            self.shell.reduced_motion,
        );
        if delivered == Some(shown) {
            return None;
        }
        self.theme_change(delivered.map(|old| (old.theme, old.language)), damage);
        // Titles and Orbit beside the panel of Settings grow with the text.
        if self.shell.shows_desktop()
            && delivered.is_some_and(|old| old.text_percent != shown.text_percent)
        {
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
        Some(shown)
    }
    pub fn cancel_shell_pointer(&mut self, damage: &mut Damage) {
        if let Some(key) = self
            .shell
            .pressed_key_bounds(self.width, self.height, self.scale)
        {
            damage.mark(key);
        }
        self.shell.cancel_pointer();
    }

    /// Pointer position and buttons for the serial log. Over the board of a
    /// password they would tell which keys were pressed, so there are none.
    pub fn reported_pointer(&self, buttons: u64) -> [u64; 3] {
        let board = self.shell.keyboard(self.width, self.height, self.scale);
        if self.shell.tells_a_letter() || board.is_some_and(|board| board.is_quiet()) {
            [0; 3]
        } else {
            [self.pointer.0.into(), self.pointer.1.into(), buttons]
        }
    }

    /// The keyboard moves the trusted footer and spans the whole viewport width.
    pub fn shell_bounds(&self) -> Rect {
        if self
            .shell
            .keyboard(self.width, self.height, self.scale)
            .is_some()
        {
            Rect::new(0, 0, self.width, self.height)
        } else {
            self.shell.panel(self.width, self.height, self.scale)
        }
    }

    /// Mark what a change of the shell can have altered: [`Self::shell_damage`],
    /// and on the pages before the desktop also the corner with the power controls.
    pub fn mark_shell_damage<const N: usize>(
        &self,
        (was_blocked, was_hidden, previous_panel): (bool, [bool; N], Rect),
        damage: &mut Damage,
    ) {
        if let Some(board) = self.settled_board() {
            damage.mark(board);
            return;
        }
        damage.mark(self.shell_damage(was_blocked, was_hidden, previous_panel));
        // Another time zone also changes the clock at the top. First use shows a choice at
        // once, and takes it back on whatever page it ends.
        use crate::shell::Page;
        if matches!(self.shell.page(), Page::Settings | Page::Check) || self.shell.entry_page() {
            self.mark_clock_damage(damage);
        }
        if self.shell.entry_page() {
            damage.mark(crate::shell::power_area(
                self.width,
                self.height,
                self.scale,
            ));
            // The card about an update, or the place where it was.
            if self.shell.starts_with_update() {
                let p = self.shell.panel(self.width, self.height, self.scale);
                damage.mark(Rect::new(p.x, 0, self.width - p.x as u32, self.height));
            }
        }
    }
    fn today_lines(&self) -> [Option<(&str, Rect)>; 8] {
        let notice = self
            .notification(0)
            .map_or_else(|| UI.no_notifications(), |n| n.from);
        self.shell
            .today_lines(self.width, self.height, self.scale, notice)
    }

    /// The clock is also visible in the lock panel, independently of page changes.
    pub fn mark_clock_damage(&self, damage: &mut Damage) {
        if let Some((_, area)) = self.today_lines()[crate::apps::APP_SLOTS.len()] {
            damage.mark(Rect::new(
                area.x,
                area.y,
                area.width,
                2 * area.height + 8 * self.scale,
            ));
        }
        if let Some(date) = self.shell.date_band(self.width, self.scale) {
            damage.mark(date);
        }
        if !self.shell.blocks_apps() || self.shell.shows_desktop() {
            // The name of the zone moves the buttons beside the clock.
            damage.mark(self.dock());
        }
        damage.mark(Rect::new(0, 0, self.width, 44 * self.scale));
        use crate::shell::Page;
        if matches!(self.shell.page(), Page::Lock | Page::Check | Page::Time) {
            damage.mark(self.shell_bounds());
        }
    }
    /// The kernel locked the session. `false`: the person sees that already.
    #[cfg(all(feature = "sign-in", not(test)))]
    pub fn session_locked(&mut self) -> bool {
        let covered = self.shell.entry_page() || self.shell.asks_keys();
        if !covered {
            self.shell.lock();
        }
        !covered
    }

    /// Reveal only complete app views. This is presentation readiness, never
    /// account authentication or a grant of storage/keyring/kernel authority.
    /// A retired leaf shows the compositor's own fallback and never completes
    /// another frame, so only drained damage gates it (#589 F1).
    pub fn finish_unlock<const N: usize>(
        &mut self,
        damage_pending: bool,
        completed_frames: [Option<u64>; N],
    ) -> bool {
        if damage_pending
            || N < self.active_count
            || completed_frames[..self.active_count]
                .iter()
                .zip(&self.retired[..self.active_count])
                .any(|(frame, retired)| !retired && frame.is_none_or(|n| n == 0))
        {
            return false;
        }
        if !self.shell.finish_unlock() {
            return false;
        }
        if self.shell.local_account().is_some() {
            self.late_keys = LateKeys::Opening;
            // A key that is still down repeats, and that is typing too.
            self.revoked_keys = u128::MAX;
        }
        self.uncovered();
        true
    }

    /// The desktop shows for the first time after a lock.
    fn uncovered(&mut self) {
        // A clean exit under the lock could not open Search at close time.
        // Leave minimized peers hidden and preserve the retired-app fallback.
        if self.shell.closed[self.focused] {
            self.shell.open(crate::shell::Page::Search);
        }
        // The page said that a sign-in shows why the computer stayed on: the app that
        // asks, or else Files, as in `prepare_session_stop`.
        let asks = core::mem::take(&mut self.shell.asks);
        let asker = [self.asker, 0].into_iter().find(|slot| !self.gone(*slot));
        if let Some(asker) = asker.filter(|_| asks) {
            self.shell.open(crate::shell::Page::Desktop);
            let _ = self.select(asker);
        }
    }
    /// As `Shell::release`, with the same way to Search as `finish_unlock`.
    pub fn release(&mut self) -> bool {
        let released = self.shell.release();
        if released && self.shell.page() == crate::shell::Page::Desktop {
            self.uncovered();
        }
        released
    }

    fn gone(&self, index: usize) -> bool {
        self.is_retired(index) || self.shell.closed[index]
    }

    pub fn is_retired(&self, index: usize) -> bool {
        index >= self.active_count || self.retired[index]
    }

    /// Retire one leaf without altering the other leaf's application state.
    pub fn retire_leaf(&mut self, index: usize, damage: &mut Damage) -> Result<(), Invalid> {
        if index >= self.active_count {
            return Err(Invalid);
        }
        if self.retired[index] {
            return Ok(());
        }
        self.retired[index] = true;
        self.release_leaf(index, damage);
        self.note_app(index, true, damage);
        if self.focused == index {
            if let Some(peer) = self.live_peer(index) {
                self.focus(peer)?;
            }
        }
        self.mark_leaves(damage);
        Ok(())
    }

    /// Close one leaf after init reports a clean app exit (#1041, kind 0).
    /// Unlike [`Self::retire_leaf`], the window leaves the desktop, dock and
    /// switcher without a fallback until a person opens the app again.
    /// Idempotent; it also replaces an earlier retirement fallback.
    pub fn close_leaf(&mut self, index: usize, damage: &mut Damage) -> Result<(), Invalid> {
        if index >= self.active_count {
            return Err(Invalid);
        }
        if self.shell.closed[index] {
            return Ok(());
        }
        self.release_leaf(index, damage);
        self.note_app(index, false, damage);
        if self.switcher_is_open() {
            damage.mark(self.switcher_bounds());
            self.switcher = None;
        }
        // Mark the old frame before it stops painting.
        self.mark_leaves(damage);
        self.retired[index] = true;
        self.shell.closed[index] = true;
        self.shell.hidden[index] = true;
        self.shell.set_run(index, crate::shell::Run::Ended);
        if self.focused == index {
            if let Some(peer) = self.live_peer(index) {
                self.focus(peer)?;
            } else if self.shell.page() == crate::shell::Page::Desktop {
                // No window remains to focus: hand focus to Start, never past a lock.
                self.shell.open(crate::shell::Page::Search);
                // New for the next turn, also when this turn began on a page.
                self.cover[0] = false;
                damage.mark(Rect::new(0, 0, self.width, self.height));
            }
        }
        Ok(())
    }

    /// Release compositor-owned interaction state that targets one leaf.
    fn release_leaf(&mut self, index: usize, damage: &mut Damage) {
        if self.drag.is_some_and(|(leaf, _, _)| leaf == index) {
            self.cancel_pointer();
        }
        if self.window_menu_is_open()
            && (self.window_menu_target == index
                || self.window_menu_peer == Some(index)
                || self.window_menu_partners & (1 << index) != 0)
        {
            self.close_window_menu(damage);
        }
        if self
            .keyboard_move
            .is_some_and(|movement| movement.index == index)
        {
            self.cancel_keyboard_move(damage);
        }
        self.remember_size(index);
        self.forget_size(index);
    }

    fn mark_leaves(&self, damage: &mut Damage) {
        // A change in leaf visibility can move or remove the row outside its frame.
        damage.mark(self.shell.desktop_area(self.width, self.height, self.scale));
        for leaf in 0..self.active_count {
            damage.mark(self.paint_bounds(leaf));
        }
        damage.mark(self.dock());
        if self.switcher_is_open() {
            damage.mark(self.switcher_bounds());
        }
    }

    /// Entering Session or Settings can cancel the focused app's input
    /// before the power control itself is used. Never delay the lock chord.
    pub fn session_action(&self, event: Event) -> bool {
        match event {
            Event::Key(key) if key.action != KeyAction::Release => {
                key.key == PhysicalKey::Menu
                    || (key.key == PhysicalKey::F10 && !key.modifiers.shift())
                    || (matches!(key.key, PhysicalKey::I | PhysicalKey::S) && desktop_shortcut(key))
            }
            Event::Mouse { input, x, y } if input.buttons.left() && input.changed.left() => {
                if self.on_app_board(x, y) {
                    return false;
                }
                let orbit = self.orbit();
                (self.header().contains(x as i32, y as i32) && x > self.width - 60 * self.scale)
                    || orbit.settings.contains(x as i32, y as i32)
                    || orbit.quick.contains(x as i32, y as i32)
                    || orbit.power.contains(x as i32, y as i32)
                    || (self.shell.front().is_none() && orbit.keyboard.contains(x as i32, y as i32))
            }
            _ => false,
        }
    }

    fn session_stop_visible(&self) -> bool {
        use crate::shell::Page;
        (self.shell.stops_here()
            || self.shell.asked_by_settings()
            || matches!(
                self.shell.page(),
                Page::Desktop | Page::Session | Page::Settings
            ))
            && !self.overlay_is_open()
            && !self.switcher_is_open()
    }

    fn idle_for(&self, now: u64, seconds: u64) -> bool {
        let limit = seconds * nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
        self.last_activity
            .is_some_and(|last| now.checked_sub(last).is_none_or(|elapsed| elapsed >= limit))
    }

    /// Someone signed in at the process that asks for secrets (#1717). The wait there says
    /// nothing about this session, so the timers start again.
    #[cfg(all(any(test, feature = "console"), not(feature = "sign-in")))]
    pub fn begin_turn(&mut self, now: u64) {
        (self.last_activity, self.lit) = (Some(now), None);
        (self.blanked, self.dimmed) = (false, false);
        // The desktop did not see which keys went up while the other process had the keyboard.
        self.sticky = StickyKeys::default();
        self.shell.signed_in_elsewhere();
    }

    /// Begin counting at compositor readiness. A backwards tick covers the
    /// session too. This uses the same VM guest boundary as manual locking.
    /// The blank timer runs beside the lock timer and also on the lock screen.
    pub fn lock_if_idle(
        &mut self,
        now: u64,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<bool, Invalid> {
        self.last_activity.get_or_insert(now);
        // Writing the key down takes longer than some timers. The shell itself
        // enforces the confirmed copy deadline and the wait for an answer.
        if self.shell.copies_recovery_key() {
            self.last_activity = Some(now);
        }
        let timers = self.shell.settings().timers;
        let blank = u64::from(timers.blank_minutes()) * 60;
        let dark = |seconds| {
            let limit = seconds * nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
            blank != 0
                && self.idle_for(now, seconds)
                && self.lit.is_none_or(|lit| now.saturating_sub(lit) >= limit)
        };
        let (black, dim) = (dark(blank), blank != 0 && dark(blank - DIM_SECONDS));
        if !self.blanked && black {
            self.blanked = true;
            self.shell.hide_password_unless(false);
            // The time to read starts again, also when the user returns before
            // the black frame is complete.
            self.question_painted(now);
            damage.mark(Rect::new(0, 0, self.width, self.height));
        } else if !self.dimmed && dim {
            self.dimmed = true;
            // A key that was left down must not join what wakes the screen.
            self.let_go(damage);
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
        if matches!(
            self.shell.page(),
            crate::shell::Page::Lock | crate::shell::Page::Installer
        ) || self.shell.lock_hides_nothing()
            || !self.idle_for(now, u64::from(timers.lock_minutes()) * 60)
        {
            return Ok(false);
        }
        self.lock(damage, owners, queues, clipboard)?;
        Ok(true)
    }

    fn lock(
        &mut self,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        self.shell.lock();
        self.drain_after_lock = true;
        self.revoke_cover_input(damage, owners, queues, clipboard)?;
        // A held gesture can outlast the queue and even the guest sign-in.
        self.revoked_keys = u128::MAX;
        self.discard_button_tail = true;
        damage.mark(Rect::new(0, 0, self.width, self.height));
        Ok(())
    }

    /// Apply the lock boundary before even the session gate sees the offer.
    /// The input service still owns its physical keys across a desktop lock.
    /// A preview cannot acquire a key, since its ACK may be superseded.
    pub fn prepare_input(&self, mut event: Event) -> Option<Event> {
        if self.drain_after_lock {
            return None;
        }
        if let Event::Key(key) = &mut event {
            use PhysicalKey::*;
            const _: () = assert!((Menu as u32) < u128::BITS);
            let fresh = |k: PhysicalKey| {
                self.revoked_keys & (1u128 << k as u8) == 0
                    || (key.key == k && key.action == KeyAction::Press)
            };
            if matches!(key.action, KeyAction::Repeat | KeyAction::Release) && !fresh(key.key) {
                return None;
            }
            let m = &mut key.modifiers;
            let shifted = m.shift();
            m.left_alt &= fresh(LeftAlt);
            m.right_alt &= fresh(RightAlt);
            m.left_control &= fresh(LeftControl);
            m.right_control &= fresh(RightControl);
            m.left_super &= fresh(LeftSuper);
            m.right_super &= fresh(RightSuper);
            m.left_shift &= fresh(LeftShift);
            m.right_shift &= fresh(RightShift);
            // Stripping a held Shift must not turn a context menu into shutdown.
            if key.key == F10 && shifted && !m.shift() {
                return None;
            }
        }
        Some(event)
    }

    /// Sample the deadline immediately after every ACK, including refused
    /// and superseded offers (None), before any pending app reply can flush.
    pub fn accept_acknowledged_input(
        &mut self,
        now: u64,
        event: Option<Event>,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<AckDecision, Invalid> {
        let [capture, hover] = owners;
        let held = capture.is_some();
        if self.lock_if_idle(now, damage, [&mut *capture, &mut *hover], queues, clipboard)? {
            return Ok(AckDecision::Locked);
        }
        self.settle_board(held, damage);
        let Some(mut event) = event else {
            return Ok(AckDecision::Ignored);
        };
        let mut moved = false;
        if let Event::Mouse { input, x, y } = &mut event {
            moved = input.dx != 0 || input.dy != 0;
            let press = input.buttons.bits() & input.changed.bits() != 0;
            if self.shell.pointed(*x, *y, press) {
                (input.dx, input.dy) = (0, 0);
            }
        }
        if self.shell.blocks_apps()
            || matches!(event, Event::Cancel(_))
            || matches!(event, Event::Mouse { input, .. } if input.changed.bits() != 0)
        {
            self.shell.typing.drop_accent();
        }
        self.person_acts(event, now);
        let activity = match event {
            Event::Key(key) if key.action == KeyAction::Press => {
                self.revoked_keys &= !(1u128 << key.key as u8);
                true
            }
            Event::Mouse { input, .. } => {
                if self.discard_button_tail {
                    // Buttons XOR changed is the mask before this event.
                    let held = input.buttons != input.changed;
                    self.discard_button_tail = held && input.buttons.bits() != 0;
                    if held {
                        return Ok(AckDecision::Ignored);
                    }
                }
                moved || input.changed.bits() != 0
            }
            Event::Key(_)
            | Event::Cancel(_)
            | Event::PointerLeave
            | Event::Appearance { .. }
            | Event::Documents { .. } => false,
        };
        if activity {
            self.last_activity = Some(now);
            let blanked = core::mem::take(&mut self.blanked);
            if core::mem::take(&mut self.dimmed) || blanked {
                damage.mark(Rect::new(0, 0, self.width, self.height));
            }
            // The person sees nothing of the desktop: the screen is black, or says that no input
            // works until the next turn.
            let unseen = blanked || self.no_input.shown().is_some();
            // The tap that wakes a black screen starts no combination.
            if unseen {
                self.let_go(damage);
            }
            // Dimmed content stays readable, so that press acts normally.
            if unseen && !attention_key(event) && self.absorb_waking_press(event) {
                return Ok(AckDecision::Ignored);
            }
        }
        // Before every page, overlay and app, so none of them can hold it back.
        if attention_key(event) {
            use crate::shell::Page;
            if matches!(self.shell.page(), Page::Lock | Page::Installer) || self.shell.ended() {
                return Ok(AckDecision::Ignored);
            }
            self.lock(damage, [capture, hover], queues, clipboard)?;
            return Ok(AckDecision::Locked);
        }
        if self.shell.signs_in() {
            self.late_keys = LateKeys::Over;
        }
        if let Event::Key(key) = event {
            use PhysicalKey::*;
            // The lock key goes on to the shell.
            let locks = key.key == L && key.modifiers.super_key();
            // On its own none of these types anything, and the keys that lock need them.
            let held = matches!(
                key.key,
                LeftAlt
                    | RightAlt
                    | LeftControl
                    | RightControl
                    | LeftSuper
                    | RightSuper
                    | LeftShift
                    | RightShift
            );
            if key.action == KeyAction::Press && !held && !locks && self.late_keys.take(now) {
                self.revoked_keys |= 1u128 << key.key as u8;
                return Ok(AckDecision::Ignored);
            }
            #[cfg(any(test, feature = "document-apps"))]
            if key.action != KeyAction::Release
                && (!held && !locks || self.shell.app_window.shown().is_some())
                && !self.press_near_question(key.action == KeyAction::Repeat, now)
            {
                self.revoked_keys |= 1u128 << key.key as u8;
                return Ok(AckDecision::Ignored);
            }
        }
        #[cfg(any(test, feature = "document-apps"))]
        if let Event::Mouse { input, x, y } = event {
            let press = input.buttons.bits() & input.changed.bits() != 0;
            // A left press can change focus. Check the quiet interval now and credit
            // the actual recipient after mouse routing. Other buttons do not select.
            let inside = !(input.changed.left() && input.buttons.left())
                && self.windows[self.focused].body.contains(x as i32, y as i32);
            let front = self.document_app_gets_input().filter(|_| inside);
            if press && !self.shell.app_window.press(front, false, now) {
                self.discard_button_tail = true;
                return Ok(AckDecision::Ignored);
            }
        }
        Ok(AckDecision::Forward(event))
    }

    /// Every pixel is on the screen, which can be black or say that no input works.
    pub fn question_painted(&mut self, now: u64) {
        self.late_keys.painted(now);
        let visible = !self.blanked && self.no_input.shown().is_none();
        self.shell.warning_painted(now, visible);
        #[cfg(any(test, feature = "document-apps"))]
        {
            use crate::{app_window::Stage, shell::Page};
            let list = self
                .shell
                .app_window
                .shown()
                .is_some_and(|q| q.stage == Stage::List);
            let seen = visible && (list || self.shell.page() == Page::AppQuestion);
            self.shell.app_window.painted(now, seen);
        }
        if let Some(questions) = self.shell.questions() {
            questions.painted(now, visible);
        }
        if let Some(installer) = self.shell.installer() {
            installer.painted(now, visible);
        }
    }

    /// The press that wakes a black screen must not act on content the user
    /// could not see. A lone modifier acts on nothing and keeps its chord.
    fn absorb_waking_press(&mut self, event: Event) -> bool {
        use PhysicalKey::*;
        match event {
            Event::Key(key)
                if !matches!(
                    key.key,
                    LeftAlt
                        | RightAlt
                        | LeftControl
                        | RightControl
                        | LeftSuper
                        | RightSuper
                        | LeftShift
                        | RightShift
                ) =>
            {
                self.revoked_keys |= 1u128 << key.key as u8;
                true
            }
            // A gesture that was already held keeps its owner until release.
            Event::Mouse { input, .. }
                if input.changed.bits() != 0 && input.buttons == input.changed =>
            {
                self.discard_button_tail = true;
                true
            }
            _ => false,
        }
    }

    /// Old input has no timestamp. Wait for the service to report an empty
    /// queue before admitting fresh input on the lock screen.
    pub fn input_drained(&mut self, now: u64) {
        self.drain_after_lock = false;
        self.late_keys.drained(now);
    }

    /// Call this in every turn before the input. Whatever covered the desktop, or locked
    /// it from another page, since the last call: no app keeps input, and a lock clears
    /// copied text.
    pub fn revoke_new_cover(
        &mut self,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        // From the lock to the password no cover changes, but a key that stays down must
        // not go along.
        let page = self.shell.page();
        if core::mem::replace(&mut self.sticky_page, page) != page {
            self.let_go(damage);
        }
        let now = self.cover_now();
        let before = core::mem::replace(&mut self.cover, now);
        // From a page over the desktop to one that hides it, or back: also beside the panel.
        if now[1] != before[1] {
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
        if now.iter().zip(before).any(|(now, before)| *now && !before) {
            self.end_app_input(false, damage, owners, queues, clipboard)?;
        }
        Ok(())
    }

    /// What a person typed just before one of these pages opened still belongs to the
    /// app. Every other cover, a lock first of all, drops it, also when it follows one of
    /// these.
    fn keeps_typed(&self) -> bool {
        use crate::shell::Page;
        self.shell.asked_by_settings()
            || matches!(
                self.shell.page(),
                Page::Desktop | Page::Search | Page::Launcher | Page::Settings | Page::Session
            )
    }

    /// Whether a page covers the apps, drops what was typed, and signs a person in.
    fn cover_now(&self) -> [bool; 3] {
        [
            self.shell.blocks_apps(),
            !self.keeps_typed(),
            self.shell.signs_in(),
        ]
    }

    /// Both local input and init messages can change the trusted cover.
    pub fn revoke_cover_input(
        &mut self,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        self.end_app_input(self.keeps_typed(), damage, owners, queues, clipboard)
    }

    fn end_app_input(
        &mut self,
        keeps_typed: bool,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        // `revoke_new_cover` must not cancel once more for this cover.
        self.cover = self.cover_now();
        // Nor does a key that stays down or an accent go along to another page.
        self.let_go(damage);
        self.shell.typing.drop_accent();
        if self.shell.blocks_apps() {
            self.cancel_palette_input(damage);
        }
        for owner in owners {
            *owner = None;
        }
        self.cancel_pointer();
        let reason = nieuw_os_input_core::CancelReason::FocusLost;
        for queue in queues.iter_mut() {
            if keeps_typed {
                queue.leave(reason)
            } else {
                queue.cancel(reason)
            }
            .map_err(|_| Invalid)?;
        }
        // Copied text is for the next app, also when Search or the menu starts it.
        if self.shell.page() == crate::shell::Page::Lock {
            clipboard.clear(queues)
        } else if self.shell.signs_in() {
            clipboard.enter_sign_in(queues)
        } else {
            clipboard.revoke(queues)
        }
        .map_err(|_| Invalid)
    }

    /// Init can report a failed stop after the user has locked the desktop.
    /// `declined`: an app answered that it asks something first. On the desktop
    /// that question is visible and needs no notice.
    pub fn stop_refused(
        &mut self,
        declined: bool,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<bool, Invalid> {
        self.asker = 0;
        // The person signs in at this moment.
        if self.shell.page() == crate::shell::Page::Unlocking {
            self.shell.asks = true;
            return Ok(false);
        }
        let installer = self.shell.page() == crate::shell::Page::Installer;
        if !installer && (!self.session_stop_visible() || declined && !self.shell.stops_here()) {
            return Ok(false);
        }
        let was_blocked = self.shell.blocks_apps();
        self.shell.app_stop_refused();
        if !was_blocked {
            self.revoke_cover_input(damage, owners, queues, clipboard)?;
        }
        Ok(true)
    }

    /// Bring an app to the front that asks for it through init. Only while Files is in front,
    /// or gone: a person who went on with something else keeps that window. After a refused
    /// stop under the lock it waits for the sign-in.
    pub fn show_app(
        &mut self,
        index: usize,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        if self.shell.asks && index < self.active_count {
            self.asker = index;
        }
        let previous = self.focused;
        if self.gone(index)
            || !self.gone(0) && (previous != 0 || !self.focused_visible())
            || self.shell.blocks_apps()
            || self.switcher_is_open()
            || self.overlay_is_open()
        {
            return Ok(());
        }
        self.select(index)?;
        damage.mark(Rect::new(0, 0, self.width, self.height));
        self.left(previous, owners, queues, clipboard)
    }

    /// Bring Files to the front with the document that the person chose on the desktop.
    pub fn show_files(
        &mut self,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        let previous = self.focused;
        if self.gone(0)
            || self.shell.blocks_apps()
            || self.switcher_is_open()
            || self.overlay_is_open()
            || self.keyboard_move_is_active()
        {
            return Ok(());
        }
        self.select(0)?;
        damage.mark(Rect::new(0, 0, self.width, self.height));
        self.left(previous, owners, queues, clipboard)
    }

    /// Outside the handling of input, the app that lost the focus must hear it here.
    fn left(
        &self,
        previous: usize,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        if self.focused == previous {
            return Ok(());
        }
        for owner in owners {
            owner.take_if(|slot| *slot == previous);
        }
        queues[previous]
            .leave(nieuw_os_input_core::CancelReason::FocusLost)
            .map_err(|_| Invalid)?;
        clipboard.revoke(queues).map_err(|_| Invalid)
    }

    /// Hand over a message of the project service, or only look whether the open
    /// question can still be answered. Like every other cover, a question takes
    /// all input from the apps when it comes and when it goes.
    pub fn project_question(
        &mut self,
        message: Option<(u64, usize, u64, &[u8])>,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<(), Invalid> {
        // Files (slot zero) is the only client of that service.
        let active = self.focused == 0 && self.focused_visible() && !self.shell.closed[0];
        let changed = match message {
            Some((sender, caps, tag, payload)) => {
                let shell = &mut self.shell;
                shell.project_message(sender, caps, tag, payload, active)
            }
            None => self.shell.check_question(active),
        };
        if changed {
            self.revoke_cover_input(damage, owners, queues, clipboard)?;
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
        Ok(())
    }

    /// A key or a button goes down. `false`: it came so soon after a question that it could
    /// be meant for that, so it goes nowhere.
    #[cfg(any(test, feature = "document-apps"))]
    fn press_near_question(&mut self, repeat: bool, now: u64) -> bool {
        let front = self.document_app_gets_input();
        self.shell.app_window.press(front, repeat, now)
    }
    /// The same app, unless a menu, the messages or the switcher takes the input.
    #[cfg(any(test, feature = "document-apps"))]
    fn document_app_gets_input(&self) -> Option<u8> {
        let free = !self.overlay_is_open() && !self.switcher_is_open();
        self.document_app_in_front().filter(|_| free)
    }
    /// The app with documents whose window has the keyboard.
    #[cfg(any(test, feature = "document-apps"))]
    fn document_app_in_front(&self) -> Option<u8> {
        let front = crate::app_window::WINDOWS.iter();
        let at = front.clone().position(|window| *window == self.focused)?;
        let ready = self.focused_visible() && !self.shell.closed[self.focused];
        (ready && !self.shell.blocks_apps()).then_some(at as u8)
    }
    /// Hand over a message of init about what an app may have, or only go on with the
    /// question that is open. `false`: the message is about something else.
    #[cfg(any(test, feature = "document-apps"))]
    pub fn app_question(
        &mut self,
        message: Option<&[u8]>,
        now: u64,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<bool, Invalid> {
        use crate::{app_window::News, shell::Page};
        let Some(bytes) = message else {
            self.note_questions(damage);
            // A lock or another page covers it: then nobody chose, and nothing is given.
            if self.shell.app_question_is_covered() {
                self.shell.app_window.withdraw(now);
                damage.mark(Rect::new(0, 0, self.width, self.height));
            }
            let screen = (self.width, self.height, self.scale);
            if let Some(line) = self.shell.app_question_moves(screen) {
                damage.mark(line);
            }
            let line = self.shell.app_question_line(screen).map(|line| line.bounds);
            if line != self.question_line {
                for line in [line, self.question_line].into_iter().flatten() {
                    damage.mark(line);
                }
                // A label can disappear or fit again outside the line itself.
                damage.mark(self.clipboard_notice_bounds());
                self.question_line = line;
                damage.mark(self.clipboard_notice_bounds());
            }
            return Ok(true);
        };
        let front = self.document_app_in_front();
        let possible = matches!(self.shell.page(), Page::Desktop | Page::AppQuestion)
            && !self.overlay_is_open()
            && !self.switcher_is_open();
        let page = match self.shell.app_window.receive(bytes, front, possible, now) {
            News::Foreign => return Ok(false),
            News::None => return Ok(true),
            News::Show => Page::AppQuestion,
            News::Gone => Page::Desktop,
        };
        if matches!(self.shell.page(), Page::Desktop | Page::AppQuestion) {
            self.shell.open(page);
        }
        self.revoke_cover_input(damage, owners, queues, clipboard)?;
        damage.mark(Rect::new(0, 0, self.width, self.height));
        Ok(true)
    }

    /// The user asked for a stop; `stop_due` answers. A repeat does not wait longer.
    pub fn ask_stop(&mut self, operation: u8, now: u64) {
        let page = self.shell.page();
        let stop = self.stop.get_or_insert((operation, page, now, None));
        (stop.0, stop.1) = (operation, page);
    }

    /// The stop to send to init now. `storage` as in `storage_allows_stop`. Apps also write
    /// by themselves, such as Files that removes kept text after a save. The user did not
    /// see that write and need not ask again: the stop waits for it, up to `STOP_LIMIT`. One
    /// removal is several requests, and an app inside it answers no stop: hence `STOP_REST`.
    pub fn stop_due(
        &mut self,
        storage: u64,
        now: u64,
        damage: &mut Damage,
        owners: [&mut Option<usize>; 2],
        queues: &mut [crate::input::Queue],
        clipboard: &mut crate::clipboard::Broker,
    ) -> Result<Option<u8>, Invalid> {
        let Some((operation, page, since, busy)) = &mut self.stop else {
            return Ok(None);
        };
        // Whoever closed or opened a page meanwhile went on working.
        if *page != self.shell.page() {
            self.stop = None;
            return Ok(None);
        }
        if !matches!(storage, 1 | 2) {
            *busy = Some(now);
        }
        let waited = now.saturating_sub(*since);
        let waits = busy.is_some_and(|at| now.saturating_sub(at) < STOP_REST)
            && self.shell.page() != crate::shell::Page::Installer
            && waited < STOP_LIMIT;
        if waits && (waited < STOP_WAIT || self.shell.says_stopping()) {
            return Ok(None);
        }
        let operation = *operation;
        let (previous, blocked) = (self.focused, self.shell.blocks_apps());
        damage.mark(Rect::new(0, 0, self.width, self.height));
        let ready = if waits {
            // Closing this page calls the stop off.
            self.shell.say_stopping();
            *page = self.shell.page();
            false
        } else {
            self.stop = None;
            self.prepare_session_stop(storage)?
        };
        if self.shell.blocks_apps() != blocked {
            self.revoke_cover_input(damage, owners, queues, clipboard)?;
        } else {
            self.left(previous, owners, queues, clipboard)?;
        }
        Ok(ready.then_some(operation))
    }

    /// Files (slot zero) is the first STOP recipient. Its unsaved-work
    /// decision must be reachable even when requested from another window.
    pub fn prepare_session_stop(&mut self, storage_ready: u64) -> Result<bool, Invalid> {
        use crate::shell::Page;
        // No volume service runs and no app has anything to lose. The page offers
        // a restart only when no work goes on or its service is silent.
        if self.shell.page() == Page::Installer {
            return Ok(true);
        }
        if !self.session_stop_visible() || !self.shell.storage_allows_stop(storage_ready) {
            return Ok(false);
        }
        // Without a sign-in the desktop stays covered, also for this.
        if !self.shell.stops_here() && !self.is_retired(0) && !self.shell.closed[0] {
            self.select(0)?;
            if self.shell.blocks_apps() {
                self.shell.open(Page::Desktop);
            }
        }
        Ok(true)
    }

    /// Focus a valid window and cancel any drag; reject invalid indices.
    pub fn select(&mut self, index: usize) -> Result<(), Invalid> {
        if index >= self.active_count || self.keyboard_move_is_active() {
            return Err(Invalid);
        }
        if self.shell.closed[index] {
            return Ok(());
        }
        self.focus(index)?;
        self.shell.reveal(index);
        Ok(())
    }

    /// The app that the person used last, of those that can be in front without `leaving`.
    fn live_peer(&self, leaving: usize) -> Option<usize> {
        let mut order = self.order.into_iter().take(self.active_count).rev();
        order.find(|i| *i != leaving && !self.retired[*i] && !self.shell.minimized(*i))
    }

    // Replacing an exited leaf must not reveal a peer over Show Desktop.
    fn focus(&mut self, index: usize) -> Result<(), Invalid> {
        if index != self.focused {
            let switches = self.switches.checked_add(1).ok_or(Invalid)?;
            let position = self.order[..self.active_count]
                .iter()
                .position(|slot| *slot == index)
                .ok_or(Invalid)?;
            self.order[position..self.active_count].rotate_left(1);
            self.cancel_pointer();
            self.focused = index;
            self.switches = switches;
            #[cfg(any(test, feature = "document-apps"))]
            if index != 0 {
                self.shell.leave_question_list();
            }
        }
        Ok(())
    }

    /// Switch to the next active, live window, wrapping within the manifest.
    pub fn cycle(&mut self) -> Result<(), Invalid> {
        if let Some(other) = self.next_window(self.focused, false, true) {
            self.select(other)?;
        }
        Ok(())
    }

    /// Cancel drag or close intent without committing an action.
    pub fn cancel_pointer(&mut self) {
        self.close_press = None;
        self.drag = None;
        self.finish_sizing(true);
    }

    /// Return the physical-pixel bounds that the pointer renderer can affect.
    pub fn pointer_bounds(&self) -> Rect {
        cursor::bounds(
            self.pointer_role,
            self.pointer_scale(),
            self.pointer_hotspot(),
        )
    }
    pub fn pointer_scale(&self) -> u32 {
        self.shell.pointer_scale(self.scale)
    }
    /// The app surface whose requested cursor role may show
    /// (ADR-CURSOR-APP-ROLE-20261217 item 7): the recipient `mouse` gives
    /// pointer movement to, recomputed so that focus, cover and overlay
    /// changes apply without a pointer move.
    pub fn pointer_recipient(&self) -> Option<usize> {
        let blocked = self.shell.tells_a_letter()
            || self.close_press.is_some()
            || self.drag.is_some()
            || self.sizing_is_active()
            || self.size_is_bound(self.focused)
            || self.overlay_pointer
            || self.switcher_mouse_capture
            || self.switcher_is_open()
            || self.overlay_is_open()
            || self.on_app_board(self.pointer.0, self.pointer.1)
            || self.shell.blocks_apps();
        let body = self.windows[self.focused].body;
        let inside = body.contains(self.pointer.0 as i32, self.pointer.1 as i32);
        (!blocked && self.focused_visible() && inside).then_some(self.focused)
    }
    pub fn pointer_role(&self) -> cursor::Role {
        self.pointer_role
    }
    /// The role over everything that is not the body of the focused app: a
    /// window that is moved, a text field of the shell, or a wait.
    pub fn own_pointer_role(&self) -> cursor::Role {
        if self.shell.blocks_apps() {
            let (x, y) = self.pointer;
            self.shell
                .pointer_role((x, y), self.width, self.height, self.scale)
        } else if self.drag.is_some() {
            cursor::Role::Grabbing
        } else if let Some(role) = self.sizing_role() {
            role
        } else {
            cursor::Role::Default
        }
    }
    /// Damage only when the drawn role changes: the old and new bounds. A role
    /// of the compositor and a return to `default` apply at once; an app role waits until earlier
    /// damage is painted, so alternating requests cannot starve other
    /// damage (one drawn change per drained repaint).
    pub fn set_pointer_role(&mut self, role: cursor::Role, damage: &mut Damage) {
        // An app may hide the pointer only while keep-pointer-visible is off
        // (ADR-CURSOR-APP-ROLE-20261217 item 8).
        // A pointer-size change may shrink the pointer outside the settings
        // panel damage; erase the whole frame once (a rare user action).
        if self.pointer_scale() != self.pointer_drawn_scale {
            self.pointer_drawn_scale = self.pointer_scale();
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
        let role = if role == cursor::Role::Hidden && self.shell.pointer.1 {
            cursor::Role::Default
        } else {
            role
        };
        // A pending repaint may defer the new app's role, never prolong the old app's.
        let previous_owner = self.pointer_owner;
        self.pointer_owner = self.focused;
        let own = self.pointer_recipient().is_none();
        let role = if own || role == cursor::Role::Default || !damage.has_pending() {
            role
        } else if previous_owner != self.focused {
            cursor::Role::Default
        } else {
            return;
        };
        if role != self.pointer_role {
            damage.mark(self.pointer_bounds());
            self.pointer_role = role;
            damage.mark(self.pointer_bounds());
        }
    }
    fn pointer_hotspot(&self) -> (i32, i32) {
        (self.pointer.0 as i32, self.pointer.1 as i32)
    }
    fn double_press(
        &mut self,
        previous: Option<FramePress>,
        index: usize,
        edge: (i32, i32),
    ) -> bool {
        let Some(at) = self.last_activity else {
            return false;
        };
        let point = self.pointer;
        let near = 4 * self.scale;
        if previous.is_some_and(|last| {
            last.index == index
                && last.edge == edge
                && at.checked_sub(last.at).is_some_and(|dt| dt < DOUBLE_PRESS)
                && last.point.0.abs_diff(point.0) <= near
                && last.point.1.abs_diff(point.1) <= near
        }) {
            return true;
        }
        self.frame_press = Some(FramePress {
            index,
            edge,
            at,
            point,
        });
        false
    }

    /// Mouse policy receives the already decoded global position. Only a
    /// trusted title bar starts movement; application pixels cannot start it.
    /// Returns a body recipient, never a caller-chosen process identifier.
    pub fn mouse(
        &mut self,
        x: u32,
        y: u32,
        down: bool,
        held: bool,
    ) -> Result<Option<usize>, Invalid> {
        if x >= self.width || y >= self.height {
            return Err(Invalid);
        }
        let previous = if down { self.frame_press.take() } else { None };
        self.pointer = (x, y);
        if let Some(index) = self.close_press {
            // Swallow the entire gesture. A cover, lost focus, cancellation
            // or leaving the target invalidates the press permanently.
            if down
                || self.shell.blocks_apps()
                || self.switcher_is_open()
                || self.overlay_is_open()
                || self.focused != index
                || !self.close_button(index).contains(x as i32, y as i32)
            {
                self.close_press = None;
            } else if !held {
                self.close_press = None;
                self.request_close(index);
            }
            self.overlay_pointer = held;
            return Ok(None);
        }
        if self.switcher_is_open() {
            if down {
                self.switcher_mouse_capture = true;
                if self.switcher.is_some_and(|s| s.pending_since.is_some()) {
                    self.switcher = None;
                    return Ok(None);
                }
                let hit = (0..self.active_count)
                    .find(|index| self.switcher_card(*index).contains(x as i32, y as i32));
                if let Some(index) = hit {
                    self.select(index)?;
                    self.switcher = None;
                } else if !self.switcher_bounds().contains(x as i32, y as i32)
                    || self
                        .switcher_close_button()
                        .is_some_and(|r| r.contains(x as i32, y as i32))
                {
                    self.switcher = None;
                }
            }
            // A click on the surround leaves the overlay open; release its
            // capture on button-up so the following app click is delivered.
            if !held {
                self.switcher_mouse_capture = false;
            }
            return Ok(None);
        }
        if self.switcher_mouse_capture {
            self.switcher_mouse_capture = held;
            return Ok(None);
        }
        if self.shell.blocks_apps() {
            self.drag = None;
            self.overlay_pointer = false;
            return Ok(None);
        }
        if self.notifications_are_open() {
            if down {
                self.overlay_pointer = true;
                if self
                    .notification_close_button()
                    .contains(x as i32, y as i32)
                    || !self.notifications_bounds().contains(x as i32, y as i32)
                {
                    self.notifications_open = false;
                } else if self.notification_is_present()
                    && self
                        .notification_dismiss_button()
                        .contains(x as i32, y as i32)
                {
                    self.use_notification();
                } else {
                    self.press_notification(x as i32, y as i32);
                }
            }
            if !held && !down {
                self.overlay_pointer = false;
            }
            return Ok(None);
        }
        if self.keyboard_move_is_active() || self.keyboard_size_is_active() {
            if down {
                self.finish_keyboard_move(true);
                self.finish_sizing(true);
                self.overlay_pointer = true;
            }
            return Ok(None);
        }
        if self.window_menu_is_open() {
            if down {
                self.overlay_pointer = true;
                if let Some(index) = (0..self.menu_rows())
                    .find(|index| self.window_menu_row(*index).contains(x as i32, y as i32))
                {
                    self.window_menu_selected = index;
                    self.activate_window_menu()?;
                } else if !self.window_menu_bounds().contains(x as i32, y as i32) {
                    self.window_menu_open = false;
                }
            }
            if !held && !down {
                self.overlay_pointer = false;
            }
            return Ok(None);
        }
        if self.palette_is_open() {
            if down {
                self.overlay_pointer = true;
                if let Some(index) = self.palette_hit(x, y) {
                    self.select(index)?;
                    self.palette_close();
                } else if !self.palette_bounds().contains(x as i32, y as i32) {
                    self.palette_close();
                }
            }
            if !held && !down {
                self.overlay_pointer = false;
            }
            return Ok(None);
        }
        if self.overlay_pointer {
            if !held {
                self.overlay_pointer = false;
            }
            return Ok(None);
        }
        if self.sizing_is_active() {
            self.size_with_pointer(x, y, held);
            return Ok(None);
        }
        if let Some((index, dx, dy)) = self.drag {
            if !held {
                self.drag = None;
                self.drop_window(index);
                return Ok(None);
            }
            if self.drag_out(index, x as i32 - dx, y as i32 - dy) {
                self.position_window(index, x as i32 - dx, y as i32 - dy)?;
            }
            return Ok(None);
        }
        if down {
            if self.desktop_control_at(x, y) {
                if self.orbit().windows.contains(x as i32, y as i32) {
                    self.open_windows();
                    self.switcher_mouse_capture = true;
                    return Ok(None);
                }
                self.cancel_pointer();
                self.notifications_open = true;
                self.focus_newest_notification();
                self.overlay_pointer = true;
                return Ok(None);
            }
            for index in 0..self.active_count {
                let button = self.task_button(index);
                if button.contains(x as i32, y as i32) {
                    self.select(index)?;
                    return Ok(None);
                }
            }
            if let Some((index, edge)) = self.edge_at(x, y) {
                self.select(index)?;
                self.begin_sizing(index, edge, false, previous);
                return Ok(None);
            }
            for index in self.order.into_iter().take(self.active_count).rev() {
                if !self.visible(index) {
                    continue;
                }
                let frame = self.frame(index);
                if frame.contains(x as i32, y as i32) {
                    // A transparent frame corner does not deliver a press to
                    // this app or to a different window behind it.
                    if nieuw_os_graphics::rounded_coverage(
                        frame,
                        FRAME_RADIUS * self.scale,
                        x as i32,
                        y as i32,
                    ) == 0
                    {
                        return Ok(None);
                    }
                    self.select(index)?;
                    if y < self.windows[index].body.y as u32 {
                        if self.window_menu_button(index).contains(x as i32, y as i32) {
                            self.open_window_menu();
                            self.overlay_pointer = true;
                            return Ok(None);
                        }
                        if self.close_button(index).contains(x as i32, y as i32) {
                            self.close_press = Some(index);
                            self.overlay_pointer = true;
                            return Ok(None);
                        }
                        if self.minimize_button(index).contains(x as i32, y as i32) {
                            self.minimize_state(index)?;
                            self.overlay_pointer = true;
                            return Ok(None);
                        }
                        if self.maximize_button(index).contains(x as i32, y as i32) {
                            self.toggle_full(index);
                            self.overlay_pointer = true;
                            return Ok(None);
                        }
                        if self.double_press(previous, index, (0, 0)) {
                            self.toggle_full(index);
                            self.overlay_pointer = true;
                            return Ok(None);
                        }
                        let b = self.windows[index].body;
                        self.drag = Some((index, x as i32 - b.x, y as i32 - b.y));
                        return Ok(None);
                    }
                    if self
                        .open_button(index)
                        .is_some_and(|button| button.contains(x as i32, y as i32))
                    {
                        self.ask_open(index);
                    }
                    // Only app-local coordinates may cross the compositor boundary.
                    let hit = !self.shell.tells_a_letter()
                        && !self.retired[index]
                        && !self.size_is_bound(index)
                        && self.windows[index].body.contains(x as i32, y as i32);
                    return Ok(hit.then_some(index));
                }
            }
            return Ok(None);
        }
        // After a password the app would learn which letter was typed last.
        let b = self.windows[self.focused].body;
        let hit = !self.shell.tells_a_letter()
            && self.focused_visible()
            && !self.size_is_bound(self.focused)
            && b.contains(x as i32, y as i32);
        Ok(hit.then_some(self.focused))
    }

    fn orbit(&self) -> Orbit {
        Orbit::with_clock(
            self.width,
            self.height,
            self.scale,
            self.shell.text_percent(),
            &self.shell.closed[..self.active_count],
            self.shell.clock_utc,
        )
        .with_unopened(self.shell.unopened())
    }

    /// Return the physical-pixel rectangle occupied by the dock.
    pub fn dock(&self) -> Rect {
        Orbit::bounds(self.width, self.height, self.scale)
    }

    /// Return a task-button rectangle, or an empty rectangle for an invalid index.
    pub fn task_button(&self, index: usize) -> Rect {
        if index >= self.active_count || self.shell.closed[index] {
            return Rect::default();
        }
        self.orbit().app(index)
    }

    /// Validate and copy one tile of 32-bit pixels into compositor backing.
    ///
    /// The pixel buffer must exactly match the tile dimensions and its high
    /// byte must be zero. Returns the tile's destination rectangle.
    pub fn copy_tile(
        &self,
        index: usize,
        rect: Rectangle,
        pixels: &[u8],
        backing: &mut [u32],
    ) -> Result<Rect, Invalid> {
        if index >= self.active_count {
            return Err(Invalid);
        }
        let (body, offset) = self.target(index);
        let (w, h) = (body.width, body.height);
        if rect.width == 0
            || rect.height == 0
            || rect
                .x
                .checked_add(u32::from(rect.width))
                .is_none_or(|v| v > w)
            || rect
                .y
                .checked_add(u32::from(rect.height))
                .is_none_or(|v| v > h)
            || pixels.len() != usize::from(rect.width) * usize::from(rect.height) * 4
            || offset + w as usize * h as usize > backing.len()
        {
            return Err(Invalid);
        }
        for row in 0..usize::from(rect.height) {
            for col in 0..usize::from(rect.width) {
                let at = (row * usize::from(rect.width) + col) * 4;
                let color = u32::from_le_bytes(pixels[at..at + 4].try_into().unwrap());
                if color >> 24 != 0 {
                    return Err(Invalid);
                }
            }
        }
        for row in 0..usize::from(rect.height) {
            for col in 0..usize::from(rect.width) {
                let at = (row * usize::from(rect.width) + col) * 4;
                backing[offset + (rect.y as usize + row) * w as usize + rect.x as usize + col] =
                    u32::from_le_bytes(pixels[at..at + 4].try_into().unwrap());
            }
        }
        Ok(Rect::new(
            body.x + rect.x as i32,
            body.y + rect.y as i32,
            u32::from(rect.width),
            u32::from(rect.height),
        ))
    }

    /// Follows what the kernel says about input. Returns the report for the kernel when the
    /// screen that explains it opens, changes or closes.
    pub fn follow_input(&mut self, word: u64, now: u64, damage: &mut Damage) -> Option<u64> {
        let writing = self
            .shell
            .installer()
            .is_some_and(|i| matches!(i.screen(), crate::install::Screen::Working(_)));
        if self.shell.set_usb_off(crate::no_input::usb_off(word)) {
            self.note_usb_off();
            damage.mark(Rect::new(0, 0, self.width, self.height));
        }
        if !self.no_input.follow(word, now, writing) {
            return None;
        }
        if self.no_input.shown().is_some() {
            // The time to read what the page covers starts again when it closes.
            self.question_painted(now);
        } else {
            // The user just connected something: a black screen would look like a failure.
            // It is no activity for the lock: a loose connection must not keep a desktop open.
            self.lit = Some(now);
            self.dimmed = false;
            self.blanked = false;
        }
        damage.mark(Rect::new(0, 0, self.width, self.height));
        Some(self.no_input.report())
    }
    pub fn no_input(&self) -> Option<u8> {
        self.no_input.shown()
    }

    /// A cover or brightness transition invalidates the entire staged image.
    pub fn needs_full_cover(&self) -> bool {
        use crate::shell::Page;
        self.blanked
            || self.no_input.shown().is_some()
            || self.dimmed
            || self.shell.ended()
            || !matches!(self.shell.page(), Page::Desktop | Page::Search)
    }

    /// Keep interactive motion on the immediate path without forcing a full repaint.
    pub fn batch_page(&self) -> Option<crate::shell::Page> {
        (!self.needs_full_cover()
            && self.drag.is_none()
            && !self.sizing_is_active()
            && !self.keyboard_move_is_active())
        .then_some(self.shell.page())
    }

    /// Render a viewport at the brightness that the idle timer asks for.
    pub fn render(&self, rect: Rect, pixels: &mut [u32], backing: &[u32]) -> Result<(), Invalid> {
        self.render_lit(rect, pixels, backing)?;
        if self.dimmed && self.no_input.shown().is_none() {
            for pixel in pixels {
                *pixel = nieuw_os_graphics::blend(0, *pixel, 128);
            }
        }
        Ok(())
    }

    /// Use the opaque-body fast path when overlays do not intersect the
    /// viewport and the reference compositor otherwise.
    fn render_lit(&self, rect: Rect, pixels: &mut [u32], backing: &[u32]) -> Result<(), Invalid> {
        // Validate the same destination and backing extents as the composite
        // path before taking the opaque-body shortcut. No pixels are borrowed
        // from an app: this is the compositor's private, validated backing.
        Canvas::new(rect, pixels).map_err(|_| Invalid)?;
        for (index, window) in self.windows[..self.active_count].iter().enumerate() {
            if self.visible(index)
                && self.paint_bounds(index).intersects(rect)
                && window
                    .body
                    .width
                    .checked_mul(window.body.height)
                    .and_then(|n| window.offset.checked_add(n as usize))
                    .is_none_or(|end| end > backing.len())
            {
                return Err(Invalid);
            }
        }
        if self.no_input.shown().is_some() {
            let mut c = Canvas::new(rect, pixels).map_err(|_| Invalid)?;
            let screen = (self.width, self.height, self.scale);
            crate::no_input::draw(self.no_input, &mut c, screen, self.shell.chrome());
            return Ok(());
        }
        if self.blanked {
            pixels.fill(0);
            return Ok(());
        }
        // A shell page covers the entire viewport opaquely, or its panel does.
        // Keep the destination/backing validation above and the original
        // composite oracle below. Outside-viewport requests retain that oracle
        // because moved window shadows can extend beyond the visible screen.
        let panel = self.shell.panel(self.width, self.height, self.scale);
        let corner = PANEL_RADIUS * self.scale;
        let covered = !self.shell.shows_desktop()
            || rect.x >= panel.x
                && rect.x + rect.width as i32 <= panel.x + panel.width as i32
                && rect.y >= panel.y + corner as i32
                && rect.y + rect.height as i32 <= panel.y + panel.height as i32 - corner as i32;
        if self.shell.blocks_apps()
            && covered
            && rect.x >= 0
            && rect.y >= 0
            && i64::from(rect.x) + i64::from(rect.width) <= i64::from(self.width)
            && i64::from(rect.y) + i64::from(rect.height) <= i64::from(self.height)
        {
            let mut c = Canvas::new(rect, pixels).map_err(|_| Invalid)?;
            self.shell
                .render(&mut c, self.width, self.height, self.scale, self.focused);
            self.system_foreground(&mut c);
            self.render_sticky(&mut c);
            self.pointer_foreground(&mut c);
            return Ok(());
        }
        let window = self.windows[self.focused];
        let body = window.body;
        let inside = rect.x >= body.x
            && rect.y >= body.y
            && i64::from(rect.x) + i64::from(rect.width)
                <= i64::from(body.x) + i64::from(body.width)
            && i64::from(rect.y) + i64::from(rect.height)
                <= i64::from(body.y) + i64::from(body.height);
        if !self.focused_visible()
            || !inside
            || self.is_restyling(self.focused)
            || self.shell.blocks_apps()
            || rect.intersects(self.dock())
            || self.app_board().is_some_and(|board| rect.intersects(board))
            || rect.intersects(self.pointer_bounds())
            || rect.intersects(self.sticky_bounds())
            || self.outline().iter().any(|strip| rect.intersects(*strip))
            || (self.palette_is_open() && rect.intersects(self.palette_paint_bounds()))
            || (self.window_menu_is_open() && rect.intersects(self.window_menu_paint_bounds()))
            || (self.notifications_are_open() && rect.intersects(self.notifications_paint_bounds()))
            || (self.switcher_is_open() && rect.intersects(self.switcher_bounds()))
        {
            return self.render_reference(rect, pixels, backing);
        }
        let left = (rect.x - body.x) as usize;
        let top = (rect.y - body.y) as usize;
        let width = rect.width as usize;
        for row in 0..rect.height as usize {
            let source = window.offset + (top + row) * body.width as usize + left;
            for (out, color) in pixels[row * width..(row + 1) * width]
                .iter_mut()
                .zip(&backing[source..source + width])
            {
                // Canvas::pixel also ignores the unused high color byte.
                *out = color & 0x00ff_ffff;
            }
        }
        Ok(())
    }
    /// The place in the stacking order of the highest window that hides all of `rect`: its
    /// frame is opaque, except for the rounded corners. Nothing below it can be seen there.
    fn covering_window(&self, rect: Rect) -> Option<usize> {
        let corner = (FRAME_RADIUS * self.scale) as i32;
        let within = |inner: Rect| {
            rect.x >= inner.x
                && rect.y >= inner.y
                && i64::from(rect.x) + i64::from(rect.width)
                    <= i64::from(inner.x) + i64::from(inner.width)
                && i64::from(rect.y) + i64::from(rect.height)
                    <= i64::from(inner.y) + i64::from(inner.height)
        };
        self.stacking_order().iter().rposition(|&index| {
            let f = self.frame(index);
            let cut = 2 * corner as u32;
            self.visible(index)
                && (within(Rect::new(
                    f.x + corner,
                    f.y,
                    f.width.saturating_sub(cut),
                    f.height,
                )) || within(Rect::new(
                    f.x,
                    f.y + corner,
                    f.width,
                    f.height.saturating_sub(cut),
                )))
        })
    }
    /// Full composite path, the raster oracle for the opaque-body optimization. It skips only
    /// what a window hides, and performs the normal bounds checks for what it draws.
    pub fn render_reference(
        &self,
        rect: Rect,
        pixels: &mut [u32],
        backing: &[u32],
    ) -> Result<(), Invalid> {
        let mut c = Canvas::new(rect, pixels).map_err(|_| Invalid)?;
        if self.switcher_is_open() && rect.intersects(self.switcher_bounds()) {
            for window in &self.windows[..self.active_count] {
                if window.body.width == 0
                    || window.body.height == 0
                    || window
                        .body
                        .width
                        .checked_mul(window.body.height)
                        .and_then(|n| window.offset.checked_add(n as usize))
                        .is_none_or(|end| end > backing.len())
                {
                    return Err(Invalid);
                }
            }
            // The open overview fills its entire bounds. Preserve the backing
            // checks above even for tiles where no desktop pixel can show.
            let r = self.switcher_bounds();
            if self.switcher.is_some_and(|s| s.pending_since.is_none())
                && rect.x >= r.x
                && rect.y >= r.y
                && i64::from(rect.x) + i64::from(rect.width) <= i64::from(r.x) + i64::from(r.width)
                && i64::from(rect.y) + i64::from(rect.height)
                    <= i64::from(r.y) + i64::from(r.height)
            {
                self.render_switcher(&mut c, backing)?;
                self.render_sticky(&mut c);
                self.pointer_foreground(&mut c);
                return Ok(());
            }
        }
        let k = self.shell.chrome();
        let palette = k.palette;
        // The cached Frost overwrites every dock pixel: skip the wallpaper
        // under a dock-only tile (pixels are identical, the cost is not).
        let under_frost = self.frost_backdrop(backing).is_some_and(|(dock, _)| {
            rect.x >= dock.x
                && rect.y >= dock.y
                && i64::from(rect.x) + i64::from(rect.width)
                    <= i64::from(dock.x) + i64::from(dock.width)
                && i64::from(rect.y) + i64::from(rect.height)
                    <= i64::from(dock.y) + i64::from(dock.height)
        });
        let covered = self.covering_window(rect);
        if !under_frost && covered.is_none() {
            theme::wallpaper(&mut c, Rect::new(0, 0, self.width, self.height), palette);
        }
        let s = self.scale;
        let font = self.shell.font(Size::Body, Weight::Semibold, s);
        // The bar keeps its height, so its signs stop growing at 28.
        let sign = self.shell.wide(18).min(28);
        let title_hover = self.title_hover();
        for &index in &self.stacking_order()[covered.unwrap_or(0)..] {
            let body = self.windows[index].body;
            let frame = self.frame(index);
            if !self.visible(index) || !self.paint_bounds(index).intersects(rect) {
                continue;
            }
            c.soft_shadow(
                Rect::new(frame.x, frame.y + 4 * s as i32, frame.width, frame.height),
                12 * s,
                theme::SHADOW,
                if index == self.focused { 40 } else { 22 },
            )
            .map_err(|_| Invalid)?;
            let focused = index == self.focused;
            let contrast = self.shell.high_contrast();
            let (title_background, ink, border) = if contrast {
                (
                    palette.background,
                    palette.text,
                    if focused {
                        palette.accent
                    } else {
                        palette.border
                    },
                )
            } else {
                let hair = k.dock_line;
                (
                    k.title_bar,
                    if focused { k.dock_text } else { k.dock_icon },
                    nieuw_os_graphics::blend(hair, k.title_bar, (hair >> 24) as u8),
                )
            };
            c.rounded_rect(
                Rect::new(
                    frame.x - s as i32,
                    frame.y - s as i32,
                    frame.width + 2 * s,
                    frame.height + 2 * s,
                ),
                (FRAME_RADIUS + 1) * s,
                border,
            );
            c.rounded_rect(frame, FRAME_RADIUS * s, title_background);
            if self.show_resize_grip(index) {
                // Keep the two logical rows beside the app clear during resize.
                for offset in [14, 16] {
                    for step in 0..4 {
                        let x = frame.x + (frame.width - (offset - step) * s) as i32;
                        let y = frame.y + (frame.height - (1 + step) * s) as i32;
                        c.fill_rect(Rect::new(x, y, s, s), ink);
                    }
                }
            }
            if focused && !contrast {
                title_mist(&mut c, frame, s, &k);
            }
            c.symbol(
                Rect::new(
                    frame.x + (chrome::INSET * s) as i32,
                    frame.y + ((TITLE_HEIGHT - sign) / 2 * s) as i32,
                    sign * s,
                    sign * s,
                ),
                crate::apps::symbol(index),
                ink,
            );
            let x = frame.x + ((chrome::INSET + sign + 10) * s) as i32;
            let room = self.window_menu_button(index).x - x - (4 * s) as i32;
            crate::shell::entry_label(
                &mut c,
                x,
                frame.y + ((TITLE_HEIGHT * s) as i32 - font.height() as i32) / 2,
                work_names()[index],
                font,
                ink,
                room.max(0) as u32,
            );
            for (bounds, symbol) in [
                (self.window_menu_button(index), Symbol::List),
                (self.minimize_button(index), Symbol::Minimize),
                (
                    self.maximize_button(index),
                    if self.is_full(index) {
                        Symbol::Window
                    } else {
                        Symbol::Maximize
                    },
                ),
                (self.close_button(index), Symbol::Close),
            ] {
                if bounds.width == 0 {
                    continue;
                }
                let control_ink = if let Some((_, _, pressed)) =
                    title_hover.filter(|&(i, button, _)| i == index && button == bounds)
                {
                    let fill = if contrast {
                        let tint = if pressed { k.selection } else { k.hover_strong };
                        nieuw_os_graphics::blend(tint, title_background, (tint >> 24) as u8)
                    } else if pressed {
                        k.title_pressed
                    } else {
                        k.dock_hover
                    };
                    c.rounded_rect(bounds, 6 * s, fill);
                    if contrast {
                        palette.text
                    } else {
                        k.dock_text
                    }
                } else {
                    ink
                };
                c.symbol(
                    Rect::new(
                        bounds.x + ((bounds.width - (sign - 2) * s) / 2) as i32,
                        bounds.y + ((bounds.height - (sign - 2) * s) / 2) as i32,
                        (sign - 2) * s,
                        (sign - 2) * s,
                    ),
                    symbol,
                    control_ink,
                );
            }
            let left = rect.x.max(body.x);
            let top = rect.y.max(body.y);
            let right = (rect.x + rect.width as i32).min(body.x + body.width as i32);
            let bottom = (rect.y + rect.height as i32).min(body.y + body.height as i32);
            if self.windows[index].offset + body.width as usize * body.height as usize
                > backing.len()
            {
                return Err(Invalid);
            }
            for y in top..bottom {
                for x in left..right {
                    let color = if self.retired[index] || self.is_restyling(index) {
                        palette.background
                    } else {
                        let at = self.windows[index].offset
                            + (y - body.y) as usize * body.width as usize
                            + (x - body.x) as usize;
                        backing[at]
                    };
                    c.pixel(x, y, color);
                }
            }
            if self.retired[index] {
                self.render_stopped(&mut c, index);
            }
        }
        // Main's trusted header and dock are painted after every app pixel.
        if self.shell.blocks_apps()
            || rect.y < (44 * self.scale) as i32
            || self.dock().intersects(rect)
            || self.app_board().is_some()
            || (!self.shell.hidden[..self.active_count].contains(&false)
                && self
                    .shell
                    .desktop_area(self.width, self.height, self.scale)
                    .intersects(rect))
        {
            self.shell.render_with_hover(
                &mut c,
                self.width,
                self.height,
                self.scale,
                self.focused,
                self.hovered_task(),
                self.frost_backdrop(backing),
            );
        }
        #[cfg(any(test, feature = "document-apps"))]
        self.shell
            .draw_app_question_line(&mut c, (self.width, self.height, self.scale));
        self.system_foreground(&mut c);
        self.render_switcher(&mut c, backing)?;
        self.render_sticky(&mut c);
        self.pointer_foreground(&mut c);
        Ok(())
    }
    /// Veld state inside the trusted header, then workspace overlays and the
    /// pointer. Nothing but the pointer is drawn while the shell covers apps.
    fn system_foreground(&self, c: &mut Canvas<'_>) {
        let s = self.scale;
        if !self.shell.blocks_apps() {
            if self.shell.date_band(self.width, self.scale).is_some() {
                for (text, area) in self.today_lines().into_iter().flatten() {
                    if area.intersects(c.bounds()) {
                        c.text(
                            area.x,
                            area.y,
                            text,
                            self.shell.font(Size::Small, Weight::Regular, self.scale),
                            self.shell.chrome().dock_text,
                        );
                    }
                }
            }
            if c.bounds().y < (44 * s) as i32 {
                let font = self.shell.font(Size::Small, Weight::Regular, s);
                let bounds = self.clipboard_notice_bounds();
                let mut look = (self.shell.chrome().palette.muted, 0);
                let label = if self.keyboard_move_is_active() {
                    if font.measure(UI.move_hint()).saturating_add(8 * s) <= bounds.width {
                        UI.move_hint()
                    } else {
                        UI.move_hint_short()
                    }
                } else if self.keyboard_size_is_active() {
                    let (full, short) = if self.sizing_divider() {
                        (UI.divider_hint(), UI.divider_hint_short())
                    } else {
                        (UI.size_hint(), UI.size_hint_short())
                    };
                    if font.measure(full).saturating_add(8 * s) <= bounds.width {
                        full
                    } else {
                        short
                    }
                } else {
                    look = self.appearing_look();
                    self.header_status()
                };
                // A status label cannot overwrite Offline, time or system identity.
                if font.measure(label).saturating_add(8 * s) <= bounds.width {
                    let extra = (self.shell.taller(Size::Small, s) * s) as i32;
                    c.text(
                        300 * s as i32,
                        12 * s as i32 - extra / 2 - look.1,
                        label,
                        font,
                        look.0,
                    );
                }
            }
            for strip in self.outline() {
                c.fill_rect(strip, self.shell.chrome().palette.accent);
            }
            self.render_palette(c);
            self.render_window_menu(c);
            self.render_notifications(c);
        }
    }
    pub fn sticky(&self) -> StickyKeys {
        self.sticky
    }
    /// What the desktop gets for the next offer of the input service, if it has one.
    pub fn preview_keys(&self, offered: Option<Event>) -> PreviewedKeys {
        let mut sticky = self.sticky;
        // What is typed while the lock drains the queue is dropped, so it starts nothing.
        let on = self.shell.settings().input.sticky_keys && !self.drain_after_lock;
        let release = sticky.release(offered.as_ref(), on);
        let owed = release.is_some();
        let mut event = release.or_else(|| offered.and_then(|event| sticky.map(event, on)));
        let struck = match &mut event {
            Some(Event::Key(key)) => Some(self.shell.name_key(key)),
            _ => None,
        };
        PreviewedKeys {
            owed,
            event,
            struck,
            sticky,
        }
    }
    fn let_go(&mut self, damage: &mut Damage) {
        let mut sticky = self.sticky;
        if sticky.shown()[3] != Stay::No {
            // Only a person who presses Super again asks for Search.
            self.shell.super_was_used();
        }
        sticky.let_go();
        self.set_sticky(sticky, damage);
    }
    pub fn set_sticky(&mut self, sticky: StickyKeys, damage: &mut Damage) {
        let old = (self.sticky.shown(), self.sticky_bounds());
        self.sticky = sticky;
        if old.0 != sticky.shown() {
            damage.mark(old.1);
            damage.mark(self.sticky_bounds());
        }
    }
    fn sticky_row(&self) -> Row {
        let font = self.shell.font(Size::Small, Weight::Semibold, self.scale);
        Row::new(&self.sticky, font, self.scale, self.width)
    }
    /// The names of the keys that stay down, with their place.
    pub(crate) fn sticky_keys(&self) -> impl Iterator<Item = (Stay, &'static str, Rect)> + '_ {
        self.sticky_row().keys()
    }
    /// At the top in the middle, over everything; empty while no key stays down.
    pub fn sticky_bounds(&self) -> Rect {
        self.sticky_row().bounds()
    }
    fn render_sticky(&self, c: &mut Canvas<'_>) {
        self.sticky_row().draw(c, self.shell.chrome().palette);
    }
    fn pointer_foreground(&self, c: &mut Canvas<'_>) {
        let (hotspot, style) = (self.pointer_hotspot(), self.shell.pointer_style());
        c.cursor(self.pointer_role, self.pointer_scale(), hotspot, style);
    }
    fn render_switcher(&self, c: &mut Canvas<'_>, backing: &[u32]) -> Result<(), Invalid> {
        let Some(switcher) = self.switcher else {
            return Ok(());
        };
        if switcher.pending_since.is_some() || !self.switcher_bounds().intersects(c.bounds()) {
            return Ok(());
        }
        let r = self.switcher_bounds();
        let p = self.shell.chrome().palette;
        let s = self.scale;
        let small = self.shell.font(Size::Small, Weight::Regular, s);
        let (small_more, name_more) = self.taller();
        c.fill_rect(r, p.border);
        c.fill_rect(
            Rect::new(
                r.x + s as i32,
                r.y + s as i32,
                r.width - 2 * s,
                r.height - 2 * s,
            ),
            p.surface,
        );
        c.text(
            r.x + 26 * s as i32,
            r.y + 20 * s as i32,
            switcher.heading(),
            small,
            p.text,
        );
        if let Some(close) = self.switcher_close_button() {
            self.paint_panel_close(c, close);
        }
        for index in 0..self.active_count {
            if !self.shell.is_window(index) {
                continue;
            }
            let name = app_name(index);
            let card = self.switcher_card(index);
            let selected = switcher.selected == Some(index);
            c.fill_rect(card, if selected { p.accent } else { p.border });
            c.fill_rect(
                Rect::new(
                    card.x + 2 * s as i32,
                    card.y + 2 * s as i32,
                    card.width - 4 * s,
                    card.height - 4 * s,
                ),
                if selected {
                    p.accent_soft
                } else {
                    p.background
                },
            );
            let preview = self.preview_in_card(index, card)?;
            let body = self.windows[index].body;
            if self.retired[index] {
                c.fill_rect(preview, p.background);
                // The status below the preview remains visible on small cards.
                if small.height() + 16 * s <= preview.height
                    && small.measure(UI.switch_unavailable()) + 16 * s <= preview.width
                {
                    c.text(
                        preview.x + 8 * s as i32,
                        preview.y + 8 * s as i32,
                        UI.switch_unavailable(),
                        small,
                        p.text,
                    );
                }
            } else if self.is_restyling(index) {
                c.fill_rect(preview, p.background);
            } else {
                let bounds = c.bounds();
                for y in preview.y.max(bounds.y)
                    ..(preview.y + preview.height as i32).min(bounds.y + bounds.height as i32)
                {
                    for x in preview.x.max(bounds.x)
                        ..(preview.x + preview.width as i32).min(bounds.x + bounds.width as i32)
                    {
                        let sx = (u64::from((x - preview.x) as u32) * u64::from(body.width)
                            / u64::from(preview.width)) as usize;
                        let sy = (u64::from((y - preview.y) as u32) * u64::from(body.height)
                            / u64::from(preview.height)) as usize;
                        c.pixel(
                            x,
                            y,
                            backing[self.windows[index].offset + sy * body.width as usize + sx],
                        );
                    }
                }
            }
            c.text(
                card.x + 16 * s as i32,
                card.y + card.height as i32 - ((44 + small_more + name_more) * s) as i32,
                name,
                self.shell.font(Size::Body, Weight::Semibold, s),
                p.text,
            );
            c.text(
                card.x + 16 * s as i32,
                card.y + card.height as i32 - ((22 + small_more) * s) as i32,
                switcher.status(index, self),
                small,
                p.muted,
            );
        }
        c.text(
            r.x + 26 * s as i32,
            r.y + r.height as i32 - ((42 + small_more) * s) as i32,
            switcher.hint(),
            small,
            p.text,
        );
        Ok(())
    }
    /// Label, additional text and availability in both the menu and its SEM1 tree.
    fn menu_action(&self, row: usize) -> usize {
        let choose = 3 + usize::from(self.window_menu_peer.is_some());
        if row < 3 {
            row
        } else if row < choose {
            5 // Swap places
        } else if row == choose && self.has_partner_choice() {
            6 // Choose a window
        } else {
            3 + row - choose - usize::from(self.has_partner_choice())
        }
    }
    fn window_menu_labels(
        &self,
    ) -> impl Iterator<Item = (&'static str, Option<&'static str>, bool)> + '_ {
        let beside = self.beside(self.window_menu_target);
        let with = beside.map_or_else(|why| why, |(other, _)| app_name(other));
        let pair = if beside.is_ok_and(|(_, above)| above) {
            UI.windows_above()
        } else {
            UI.windows_beside()
        };
        let focus = if self.mode == WorkspaceMode::Focus {
            UI.show_windows()
        } else {
            UI.focus_window()
        };
        let labels = [
            (UI.minimize_window(), None, true),
            (UI.arrange_windows(), None, true),
            (pair, Some(with), beside.is_ok()),
            (focus, None, true),
            (UI.close_window(), None, true),
            (
                UI.windows_swap(),
                None,
                self.window_menu_peer
                    .is_some_and(|peer| self.swap_peer(self.window_menu_target) == Some(peer)),
            ),
            (UI.windows_choose(), None, true),
        ];
        (0..self.menu_rows()).map(move |row| {
            if let Some((other, above)) = self.menu_pair(row) {
                let target = self.window_menu_target;
                let enabled = self.pair_fits(target, other, above);
                let label = if above {
                    UI.windows_above()
                } else {
                    UI.windows_beside()
                };
                (label, Some(app_name(other)), enabled)
            } else {
                labels[self.menu_action(row)]
            }
        })
    }
    fn render_window_menu(&self, c: &mut Canvas<'_>) {
        if !self.window_menu_is_open() || !self.window_menu_paint_bounds().intersects(c.bounds()) {
            return;
        }
        let p = self.shell.chrome().palette;
        let r = self.window_menu_bounds();
        let s = self.scale;
        c.soft_shadow(r, 12 * s, theme::SHADOW, 40)
            .expect("validated workspace scale and nonempty window menu");
        c.rounded_rect(r, 8 * s, p.border);
        c.rounded_rect(
            Rect::new(
                r.x + s as i32,
                r.y + s as i32,
                r.width - 2 * s,
                r.height - 2 * s,
            ),
            7 * s,
            p.surface,
        );
        let small = self.shell.font(Size::Small, Weight::Regular, s);
        let body = self.shell.font(Size::Body, Weight::Regular, s);
        for (index, (label, detail, enabled)) in self.window_menu_labels().enumerate() {
            let row = self.window_menu_row(index);
            if index == self.window_menu_selected {
                c.fill_rect(row, p.accent_soft);
                c.fill_rect(Rect::new(row.x, row.y, 3 * s, row.height), p.accent);
            }
            c.text(
                row.x + 12 * s as i32,
                (row.height as i32 - body.height() as i32) / 2 + row.y,
                label,
                body,
                if enabled { p.text } else { p.muted },
            );
            if let Some(with) = detail {
                let right = row.x + row.width as i32 - 12 * s as i32;
                c.text(
                    right - small.measure(with) as i32,
                    row.y + (row.height as i32 - small.height() as i32) / 2,
                    with,
                    small,
                    p.muted,
                );
            }
        }
        for (text, area) in self.window_menu_hints() {
            c.text(area.x, area.y, text, small, p.muted);
        }
    }

    fn window_menu_hints(&self) -> impl Iterator<Item = (&'static str, Rect)> {
        let s = self.scale;
        let r = self.window_menu_bounds();
        let small = self.shell.font(Size::Small, Weight::Regular, s);
        let mut x = r.x + 20 * s as i32;
        let y = r.y + ((20 + self.menu_rows() as u32 * self.shell.row(s)) * s) as i32;
        let size = resizable(self.window_menu_target).then_some(UI.size_window());
        core::iter::once(UI.move_window())
            .chain(size)
            .map(move |text| {
                let area = Rect::new(x, y, small.measure(text), small.height());
                x += (area.width + 16 * s) as i32;
                (text, area)
            })
    }

    fn render_palette(&self, c: &mut Canvas<'_>) {
        if !self.palette_is_open() || !self.palette_paint_bounds().intersects(c.bounds()) {
            return;
        }
        let p = self.shell.chrome().palette;
        let r = self.palette_bounds();
        let s = self.scale;
        let small = self.shell.font(Size::Small, Weight::Regular, s);
        let body = self.shell.font(Size::Body, Weight::Regular, s);
        let strong = self.shell.font(Size::Body, Weight::Semibold, s);
        let (small_more, body_more) = self.taller();
        let sign = self.shell.wide(20);
        let field = self.palette_field(r);
        c.soft_shadow(r, 12 * s, theme::SHADOW, 40)
            .expect("validated workspace scale and nonempty palette");
        c.rounded_rect(r, 12 * s, p.border);
        c.rounded_rect(
            Rect::new(
                r.x + s as i32,
                r.y + s as i32,
                r.width - 2 * s,
                r.height - 2 * s,
            ),
            11 * s,
            p.surface,
        );
        c.text(
            r.x + 24 * s as i32,
            r.y + 16 * s as i32,
            UI.resume_work(),
            small,
            p.muted,
        );
        c.text(
            r.x + r.width as i32 - (self.shell.wide(74) * s) as i32,
            r.y + 16 * s as i32,
            UI.esc_back(),
            small,
            p.muted,
        );
        c.symbol(
            Rect::new(field.x, field.y + 2 * s as i32, sign * s, sign * s),
            Symbol::Search,
            p.accent,
        );
        c.text(
            field.x + ((12 + sign) * s) as i32,
            field.y,
            if self.palette_query().is_empty() {
                UI.find_window()
            } else {
                let query = self.palette_query();
                crate::shell::visible_input(
                    query,
                    query.len(),
                    |text| body.measure(text),
                    field.width - (12 + sign) * s,
                )
                .0
            },
            body,
            if self.palette_query().is_empty() {
                p.muted
            } else {
                p.text
            },
        );
        c.fill_rect(
            Rect::new(field.x, field.y + field.height as i32, field.width, s),
            p.accent,
        );
        if self.first_palette_match().is_none() {
            c.text(
                r.x + 24 * s as i32,
                r.y + ((112 + small_more + body_more) * s) as i32,
                UI.no_matching_window(),
                body,
                p.text,
            );
        }
        for (index, name) in work_names().iter().take(self.active_count).enumerate() {
            let Some(row) = self.palette_row(index) else {
                continue;
            };
            if self.palette_selected() == Some(index) {
                crate::shell::draw_selected_result(c, row, s, self.shell.text_percent(), p);
            }
            c.app_tile(
                Rect::new(row.x + 8 * s as i32, row.y + 8 * s as i32, 32 * s, 32 * s),
                s,
                crate::apps::symbol(index),
                Rect::new(row.x + 4 * s as i32, row.y + 4 * s as i32, 40 * s, 40 * s),
            );
            c.text(
                row.x + 48 * s as i32,
                row.y + (row.height as i32 - strong.height() as i32) / 2,
                name,
                strong,
                p.text,
            );
        }
        c.text(
            r.x + 24 * s as i32,
            r.y + r.height as i32 - ((30 + small_more) * s) as i32,
            UI.choose_window(),
            small,
            p.muted,
        );
    }
}

/// Fixed-capacity set of 32-by-8 physical-pixel regions awaiting repaint.
pub struct Damage {
    bits: [u64; 128],
    // Membership survives staging. Only a successful presentation retires it.
    selected: [u64; 128],
    batching: bool,
    stage_budget: u32,
    draining: bool,
    today_notice: Option<&'static str>,
    title_control: Option<(usize, Rect, bool)>,
    outline: [Rect; 4],
    legacy_theme: (settings::Theme, &'static str),
    width: u32,
    height: u32,
    cursor: usize,
}
impl Damage {
    /// Inspect outstanding chrome/cursor tiles without consuming one.
    pub fn has_pending(&self) -> bool {
        self.batching || self.bits.iter().any(|word| *word != 0)
    }

    /// Freeze current damage. Later unrelated marks belong to the next frame.
    pub fn begin_batch(&mut self) -> bool {
        if self.draining {
            self.draining = self.selected.iter().any(|&word| word != 0);
        }
        if self.batching || self.draining || !self.has_pending() {
            return false;
        }
        self.selected = self.bits;
        // Allow one full redraw of the selection. Further churn drains directly.
        self.stage_budget = 2 * self
            .selected
            .iter()
            .map(|word| word.count_ones())
            .sum::<u32>();
        self.batching = true;
        true
    }

    /// Drain the interrupted set once. Later app tiles must not extend it.
    pub fn drain_interrupted(&mut self) {
        debug_assert!(!self.batching);
        self.draining = true;
    }

    /// Repaint any later marks on staged tiles before presentation.
    pub fn batch_ready(&self) -> bool {
        self.batching
            && self
                .bits
                .iter()
                .zip(&self.selected)
                .all(|(a, b)| a & b == 0)
    }

    /// Check between repaint passes, after giving a complete frame priority.
    pub fn restaging_exhausted(&self) -> bool {
        self.batching && self.stage_budget == 0
    }

    /// Call only after a successful display commit.
    pub fn finish_batch(&mut self) {
        debug_assert!(self.batch_ready());
        self.batching = false;
    }

    /// Restore even the tiles already removed by next_tile.
    pub fn abort_batch(&mut self) {
        if self.batching {
            for (bits, selected) in self.bits.iter_mut().zip(&self.selected) {
                *bits |= *selected;
            }
            self.batching = false;
        }
    }

    /// Create an empty damage set for a nonzero viewport no larger than 1920×1080.
    pub fn new(width: u32, height: u32) -> Result<Self, Invalid> {
        if width == 0 || height == 0 || width > 1920 || height > 1080 {
            return Err(Invalid);
        }
        Ok(Self {
            bits: [0; 128],
            selected: [0; 128],
            batching: false,
            stage_budget: 0,
            draining: false,
            today_notice: None,
            title_control: None,
            outline: [Rect::default(); 4],
            legacy_theme: (settings::Theme::Dark, ""),
            width,
            height,
            cursor: 0,
        })
    }

    /// Recheck before painting as keyboard overlays can change pointer ownership
    /// without a mouse packet. Repaint both targets, including a press in place.
    pub fn track_title_controls(&mut self, scene: &Scene) {
        let notice = scene.notification(0).map(|row| row.from);
        if self.today_notice != notice {
            if let Some((_, area)) = scene.today_lines()[crate::apps::APP_SLOTS.len()] {
                self.mark(area);
            }
            self.today_notice = notice;
        }
        let next = scene.title_hover();
        if self.title_control != next {
            for (_, bounds, _) in [self.title_control, next].into_iter().flatten() {
                self.mark(bounds);
            }
            self.title_control = next;
        }
        let next = scene.outline();
        if self.outline != next {
            for strip in self.outline.into_iter().chain(next) {
                self.mark(strip);
            }
            self.outline = next;
        }
    }

    /// Mark every damage tile intersecting `r`; clip the rectangle to the viewport.
    pub fn mark(&mut self, r: Rect) {
        let columns = self.width.div_ceil(32);
        let left = r.x.clamp(0, self.width as i32) as u32 / 32;
        let top = r.y.clamp(0, self.height as i32) as u32 / 8;
        let right = (i64::from(r.x) + i64::from(r.width)).clamp(0, i64::from(self.width)) as u32;
        let bottom = (i64::from(r.y) + i64::from(r.height)).clamp(0, i64::from(self.height)) as u32;
        for y in top..bottom.div_ceil(8) {
            for x in left..right.div_ceil(32) {
                let at = (y * columns + x) as usize;
                if at < 8192 {
                    let flag = 1 << (at % 64);
                    self.bits[at / 64] |= flag;
                }
            }
        }
    }

    /// Continue each budgeted pass where it stopped. Repeated damage near
    /// the top must not starve the rest of an opaque cover.
    pub fn next_tile(&mut self) -> Option<Rect> {
        if !self.has_pending() {
            self.cursor = 0;
            return None;
        }
        let columns = self.width.div_ceil(32) as usize;
        let count = columns * self.height.div_ceil(8) as usize;
        for at in (self.cursor..count).chain(0..self.cursor) {
            let flag = 1 << (at % 64);
            if self.bits[at / 64] & flag != 0
                && (!self.batching || self.selected[at / 64] & flag != 0)
            {
                self.cursor = at + 1;
                if self.batching {
                    self.stage_budget = self.stage_budget.saturating_sub(1);
                }
                self.bits[at / 64] &= !flag;
                if self.draining {
                    self.selected[at / 64] &= !flag;
                }
                let (x, y) = ((at % columns) as u32 * 32, (at / columns) as u32 * 8);
                return Some(Rect::new(
                    x as i32,
                    y as i32,
                    32.min(self.width - x),
                    8.min(self.height - y),
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Accepts every password.
    struct Accepts;
    impl crate::session::AuthBroker for Accepts {
        fn lock(&mut self) {}
        fn method_available(
            &self,
            _: crate::session::AccountId,
            _: crate::session::AuthMethod,
        ) -> bool {
            true
        }
        fn begin(
            &mut self,
            _: crate::session::AuthRequest,
            _: &[u8],
        ) -> Result<(), crate::session::AuthFailure> {
            Ok(())
        }
        fn activate(
            &mut self,
            _: crate::session::AuthRequest,
            _: &crate::session::BrokerTicket,
        ) -> Result<(), crate::session::AuthFailure> {
            Ok(())
        }
    }
    /// The desktop just opened, of an account or of the guest.
    fn opened(account: bool) -> Scene {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        enter_desktop(&mut scene, account);
        scene
    }

    fn enter_desktop(scene: &mut Scene, account: bool) {
        use crate::session::{Account, AccountId, BrokerReply, BrokerTicket};
        let flow = scene.shell.flow();
        if account {
            let id = AccountId::new(1).unwrap();
            flow.select_account(Account::LocalUser(id)).unwrap();
            for byte in b"typed" {
                flow.push_password_byte(*byte).unwrap();
            }
            flow.submit_at(&mut Accepts, 0).unwrap();
            let request = flow.pending_request().unwrap();
            let ticket = BrokerTicket::from_broker([1; 32]).unwrap();
            flow.apply_reply_at(BrokerReply::granted(request, ticket), 0)
                .unwrap();
            flow.activate_at(&mut Accepts, 0).unwrap();
        } else {
            flow.select_account(Account::VmGuest).unwrap();
            flow.begin_guest().unwrap();
        }
        scene.shell.open(crate::shell::Page::Unlocking);
        assert!(scene.finish_unlock(false, [Some(1); WINDOWS]));
    }
    #[test]
    fn assistive_technology_gets_a_view_of_the_open_session_only() {
        use crate::{shell::Page, view::ROOM};
        let mut out = [0; ROOM];
        for account in [true, false] {
            let mut scene = opened(account);
            let length = scene.session_view(&mut out).unwrap();
            assert_eq!(scene.sem1_encode(&mut [0; ROOM]), Ok(length));
            assert_eq!(scene.session_view(&mut out[..length - 1]), None);
            for page in [Page::Lock, Page::Users, Page::Auth, Page::Unlocking] {
                scene.shell.open(page);
                assert_eq!(scene.session_view(&mut out), None, "{page:?}");
            }
            for page in [Page::Desktop, Page::Search, Page::Settings, Page::Launcher] {
                scene.shell.open(page);
                assert!(scene.session_view(&mut out).is_some(), "{page:?}");
            }
        }
        let mut scene = opened(true);
        scene.shell.lock();
        assert_eq!(scene.session_view(&mut out), None);
    }
    #[test]
    fn assistive_technology_gets_no_page_of_the_setup_or_the_recovery_key() {
        use crate::shell::Page;
        for page in [
            Page::Welcome,
            Page::Language,
            Page::ProfileName,
            Page::Password,
            Page::Storage,
            Page::Summary,
            Page::Installer,
            Page::RecoveryKey,
            Page::RecoveryCopy,
        ] {
            assert!(!sem1::session_page(page), "{page:?}");
        }
    }
    #[test]
    fn the_lock_page_ends_a_view_before_the_kernel_locks() {
        use crate::view::{Reading, Views, ROOM};
        // The kernel still says that the session is open.
        let open = Some([1 << 22, 7, 1, 3, 5]);
        for asks in [true, false] {
            let (mut scene, mut views) = (opened(true), Views::new());
            let mut room = [0; ROOM];
            let mut reading = Reading::new(&mut room);
            let first = scene.answer_reader(&mut views, 40, &reading.request(), open, None);
            let (piece, length) = first.unwrap();
            assert_eq!(reading.take(&piece[..length]), Ok(None));
            scene.shell.lock();
            if asks {
                let next = scene.answer_reader(&mut views, 40, &reading.request(), open, None);
                assert_eq!(next, None);
            } else {
                scene.cover_view(&mut views);
            }
            assert!(views.is_empty());
            // Nothing comes back when the desktop does.
            let scene = opened(true);
            let next = scene.answer_reader(&mut views, 40, &reading.request(), open, None);
            assert_eq!(next, None);
        }
    }
    #[test]
    fn desktop_modes_compact_today_keeps_all_five_windows_and_both_actions() {
        use nieuw_os_graphics::text::labels::UI;
        use nieuw_os_settings_core::{Settings, Theme};
        use nieuw_os_settings_volume_example::{encode, proto};
        use ui_core::semantics::{Node, States};
        let mut scene = Scene::with_apps(800, 540, 1, &[1, 2, 3, 4, 5]).unwrap();
        enter_desktop(&mut scene, true);
        let sh = &mut scene.shell;
        for i in 0..5 {
            sh.reveal(i);
        }
        sh.connect_settings(31, 1, 100, 0);
        let mut reply = sh.take_settings_request().unwrap();
        let value = encode(Settings::new(Theme::Dark, 200, false).unwrap());
        reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
        reply[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
        reply[32..40].copy_from_slice(&value.to_le_bytes());
        assert!(sh.settings_reply(31, 0, proto::TAG, &reply));
        let press = |key| KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: Default::default(),
        };
        let mut toggle = press(PhysicalKey::D);
        toggle.modifiers.left_super = true;
        sh.key(toggle, 800, 540, 1);
        let draw = |scene: &Scene| {
            let tile = scene
                .shell
                .desktop_actions(800, 540, 1)
                .into_iter()
                .flatten()
                .find(|a| a.label == crate::apps::APP_SLOTS[1].label())
                .unwrap()
                .bounds;
            assert_eq!(tile.height, 44);
            // The description changes the card width. Compare only the
            // strip below the icon, relative to each card's own origin.
            let mut pixels = [0; 60];
            scene
                .render_reference(Rect::new(tile.x + 16, tile.y + 35, 20, 3), &mut pixels, &[])
                .unwrap();
            pixels
        };
        let open = draw(&scene);
        let sh = &mut scene.shell;
        sh.key(toggle, 800, 540, 1);
        sh.hidden[1] = true;
        sh.key(toggle, 800, 540, 1);
        let minimized = draw(&scene);
        let sh = &mut scene.shell;
        assert!(open != minimized);
        let mode = sh
            .desktop_actions(800, 540, 1)
            .into_iter()
            .flatten()
            .find(|a| a.label == UI.desktop_now())
            .unwrap()
            .id;
        for _ in 0..6 {
            sh.key(press(PhysicalKey::Tab), 800, 540, 1);
            if sh.desktop_focus == Some(mode) {
                break;
            }
        }
        assert_eq!(sh.desktop_focus, Some(mode));
        sh.key(press(PhysicalKey::Space), 800, 540, 1);
        let mut seen = std::vec::Vec::new();
        for _ in 0..14 {
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let n = scene.sem1_nodes(&mut nodes).unwrap();
            let nodes = &nodes[..n];
            let now = nodes.iter().find(|a| a.label == UI.desktop_now()).unwrap();
            assert!(now.states.contains(States::SELECTED));
            if seen.is_empty() {
                assert!(now.states.contains(States::FOCUSED));
            }
            let focus = nodes
                .iter()
                .find(|a| a.states.contains(States::FOCUSED))
                .unwrap();
            seen.push(focus.id);
            assert!(
                nodes
                    .iter()
                    .any(|a| a.id == sem1::DESKTOP_WINDOW + 1
                        && a.description == Some(UI.minimized()))
            );
            assert!(nodes.iter().any(|a| a.label == UI.show_windows()));
            assert!(nodes.iter().any(|a| a.label == UI.system_notifications()));
            scene.shell.key(press(PhysicalKey::Tab), 800, 540, 1);
        }
        for id in (sem1::DESKTOP_WINDOW..sem1::DESKTOP_WINDOW + 5).chain([890, 891]) {
            assert!(seen.contains(&id), "missing {id}");
        }
    }

    #[test]
    fn desktop_modes_today_paints_the_announced_work_and_empty_inbox() {
        let mut scene = opened(true);
        let sh = &mut scene.shell;
        sh.hidden.fill(true);
        let r = sh.desktop_actions(1280, 720, 1)[3].as_ref().unwrap().bounds;
        let pos = (r.x as u32 + 10, r.y as u32 + 10);
        sh.mouse(pos, true, true, 1280, 720, 1);
        sh.mouse(pos, false, false, 1280, 720, 1);
        let lines = scene.today_lines();
        for (i, label) in [
            (0, UI.files()),
            (crate::apps::APP_SLOTS.len(), UI.no_notifications()),
        ] {
            let (name, area) = lines[i].unwrap();
            assert_eq!(name, label);
            let mut pixels = std::vec![0; (area.width * area.height) as usize];
            scene.render_reference(area, &mut pixels, &[]).unwrap();
            assert!(pixels.iter().any(|pixel| *pixel != pixels[0]), "{name}");
        }
        let mut damage = Damage::new(1280, 720).unwrap();
        scene.note_app(0, true, &mut damage);
        damage.track_title_controls(&scene);
        let (name, r) = scene.today_lines()[crate::apps::APP_SLOTS.len()].unwrap();
        assert_eq!(name, UI.files());
        assert!(core::iter::from_fn(|| damage.next_tile()).any(|tile| tile.intersects(r)));
        scene.shell.open(crate::shell::Page::Lock);
        assert!(scene.today_lines().iter().all(Option::is_none));
    }

    #[test]
    fn desktop_modes_today_shares_clock_and_real_actions() {
        use crate::shell::Command;
        use nieuw_os_graphics::text::labels::UI;
        for width in [800, 1280, 1920] {
            let mut scene = opened(true);
            let sh = &mut scene.shell;
            sh.reveal(0);
            sh.hidden.fill(true);
            let click = |sh: &mut crate::shell::Shell, label: &str| {
                let actions = sh.desktop_actions(width, 720, 1);
                let r = actions
                    .iter()
                    .flatten()
                    .find(|a| a.label == label)
                    .unwrap()
                    .bounds;
                let at = (r.x as u32 + r.width / 2, r.y as u32 + r.height / 2);
                sh.mouse(at, true, true, width, 720, 1);
                sh.mouse(at, false, false, width, 720, 1).command
            };
            assert!(sh.date_band(width, 1).is_some());
            assert_eq!(click(sh, UI.desktop_empty()), Command::None);
            assert!(sh.date_band(width, 1).is_none());
            assert_eq!(click(sh, UI.desktop_now()), Command::None);
            let mut previous = std::string::String::new();
            for second in [86280, 86340, 86400] {
                sh.set_clock(Some(second));
                let actions = sh.desktop_actions(width, 720, 1);
                let (date, rect, _) = sh.desktop_date(&actions, 1).unwrap();
                assert!(sh.date_band(width, 1).unwrap().intersects(rect));
                assert_eq!(date == previous, second == 86340);
                previous = date.into();
                for (i, a) in actions.iter().enumerate() {
                    if let Some(a) = a {
                        assert!(actions[i + 1..]
                            .iter()
                            .flatten()
                            .all(|other| !a.bounds.intersects(other.bounds)));
                    }
                }
            }
            sh.set_clock(None);
            assert!(sh
                .desktop_date(&sh.desktop_actions(width, 720, 1), 1)
                .is_none());
            assert!(sh.date_band(width, 1).is_some());
            assert_eq!(click(sh, UI.show_windows()), Command::Windows);
            assert_eq!(click(sh, UI.system_notifications()), Command::Notifications);
            assert_eq!(click(sh, UI.desktop_empty()), Command::None);
            assert!(sh.date_band(width, 1).is_none());
            assert!(!sh
                .desktop_actions(width, 720, 1)
                .iter()
                .flatten()
                .any(|a| a.label == UI.system_notifications()));
        }
    }

    #[test]
    fn desktop_modes_welcome_is_bound_to_the_new_profile_and_first_unlock() {
        use crate::{session::AccountId, shell::Page};
        for (created, cancel, welcome) in [(1, false, true), (2, false, false), (1, true, false)] {
            let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
            scene
                .shell
                .created_profile_for_test(AccountId::new(created).unwrap());
            if cancel {
                scene.shell.open(Page::Users);
            }
            enter_desktop(&mut scene, true);
            assert!(scene.shell.desktop_is_bare());
            let sh = &mut scene.shell;
            let actions = sh.desktop_actions(1280, 720, 1);
            let mode = actions[if welcome { 5 } else { 3 }].as_ref().unwrap();
            assert!(sh.selected_desktop_mode(mode.id));
            if welcome {
                assert_eq!(sh.desktop_date(&actions, 1).unwrap().0, UI.welcome());
                let r = mode.bounds;
                let choices = [6, 7].map(|i| actions[i].as_ref().unwrap().bounds);
                let title = sh.desktop_date(&actions, 1).unwrap().1;
                assert!((2 * title.x + title.width as i32 - 1280).abs() <= 1);
                assert!(title.y > r.y + r.height as i32);
                let center = title.y - 24 + choices[0].y + choices[0].height as i32 + 24;
                assert!((center - Orbit::bounds(1280, 720, 1).y).abs() <= 1);
                assert!(title.y + title.height as i32 <= choices[0].y);
                assert!(choices[0].x > 128 && choices[1].x + (choices[1].width as i32) < 1152);
                for (rect, page) in choices.into_iter().zip([Page::Launcher, Page::Settings]) {
                    let at = (rect.x as u32 + 3, rect.y as u32 + 3);
                    sh.mouse(at, true, true, 1280, 720, 1);
                    sh.mouse(at, false, false, 1280, 720, 1);
                    assert_eq!(sh.page(), page);
                    sh.open(Page::Desktop);
                }
                let pos = (r.x as u32 + 3, r.y as u32 + 3);
                sh.mouse(pos, true, true, 1280, 720, 1);
                sh.mouse(pos, false, false, 1280, 720, 1);
                assert!(sh
                    .desktop_date(&sh.desktop_actions(1280, 720, 1), 1)
                    .is_none());
            }
            assert!(sh.desktop_actions(1280, 720, 1)[6].is_none() || !welcome);
            select_library(sh);
            sh.lock();
            enter_desktop(&mut scene, true);
            assert!(scene.shell.desktop_is_bare());
            let actions = scene.shell.desktop_actions(1280, 720, 1);
            assert!(scene
                .shell
                .selected_desktop_mode(actions[4].as_ref().unwrap().id));
        }
    }

    #[test]
    fn desktop_modes_explicit_work_dismisses_welcome_but_keeps_empty() {
        use crate::session::AccountId;
        for key in [Some(PhysicalKey::E), Some(PhysicalKey::D), None] {
            let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
            scene
                .shell
                .created_profile_for_test(AccountId::new(1).unwrap());
            enter_desktop(&mut scene, true);
            let files = scene.orbit().app(0);
            let sh = &mut scene.shell;
            let heading = |sh: &crate::shell::Shell| {
                sh.desktop_date(&sh.desktop_actions(1280, 720, 1), 1)
                    .is_some()
            };
            assert!(heading(sh));
            let chord = |sh: &mut crate::shell::Shell, key| {
                for action in [KeyAction::Press, KeyAction::Release] {
                    sh.key(
                        KeyboardEvent {
                            key,
                            action,
                            modifiers: ui_core::KeyboardModifiers {
                                left_super: true,
                                ..Default::default()
                            },
                        },
                        1280,
                        720,
                        1,
                    );
                }
            };
            if let Some(key) = key {
                chord(sh, key);
            } else {
                let at = (files.x as u32 + 3, files.y as u32 + 3);
                let effect = sh.mouse(at, true, true, 1280, 720, 1);
                assert_eq!(effect.command, crate::shell::Command::Activate(0));
                sh.mouse(at, false, false, 1280, 720, 1);
            }
            assert!(!sh.hidden[0]);
            chord(sh, PhysicalKey::D);
            assert!(sh.desktop_is_bare());
            let actions = sh.desktop_actions(1280, 720, 1);
            assert!(sh.selected_desktop_mode(actions[5].as_ref().unwrap().id));
            assert!(!heading(sh));
            assert!(actions[6].is_none() && actions[7].is_none());
        }
    }

    #[test]
    fn desktop_modes_work_list_names_every_restored_window_when_space_allows() {
        let mut scene = Scene::with_apps(1920, 1080, 1, &[1, 2, 3, 4, 5, 6]).unwrap();
        enter_desktop(&mut scene, true);
        let sh = &mut scene.shell;
        for i in 0..6 {
            sh.reveal(i);
        }
        sh.key(
            KeyboardEvent {
                key: PhysicalKey::D,
                action: KeyAction::Press,
                modifiers: ui_core::KeyboardModifiers {
                    left_super: true,
                    ..Default::default()
                },
            },
            1920,
            1080,
            1,
        );
        let lines = scene.today_lines();
        for (i, app) in crate::apps::APP_SLOTS.iter().enumerate() {
            let (name, r) = lines[i].unwrap();
            assert_eq!(name, app.label());
            assert!(lines[..i]
                .iter()
                .flatten()
                .all(|(_, other)| !r.intersects(*other)));
        }
    }

    #[test]
    fn desktop_modes_work_card_restores_only_previously_visible_windows() {
        let mut scene = opened(true);
        let sh = &mut scene.shell;
        assert!(sh.desktop_is_bare());
        sh.reveal(0);
        let before = sh.hidden;
        assert!(!before[0] && before[1]);
        sh.key(
            KeyboardEvent {
                key: PhysicalKey::D,
                action: KeyAction::Press,
                modifiers: ui_core::KeyboardModifiers {
                    left_super: true,
                    ..Default::default()
                },
            },
            1280,
            720,
            1,
        );
        let lines = sh.today_lines(1280, 720, 1, UI.no_notifications());
        let (name, r) = lines[0].unwrap();
        assert_eq!(name, UI.files());
        assert!(lines[1].is_none());
        let pos = (r.x as u32 + 3, r.y as u32 + 3);
        sh.mouse(pos, true, true, 1280, 720, 1);
        sh.mouse(pos, false, false, 1280, 720, 1);
        assert_eq!(sh.hidden, before);
    }

    fn select_library(sh: &mut crate::shell::Shell) {
        let r = sh.desktop_actions(1280, 720, 1)[4].as_ref().unwrap().bounds;
        let pos = (r.x as u32 + 3, r.y as u32 + 3);
        sh.mouse(pos, true, true, 1280, 720, 1);
        sh.mouse(pos, false, false, 1280, 720, 1);
    }

    #[test]
    fn desktop_modes_retire_document_presses_replies_and_focus_but_keep_windows() {
        use crate::{input::Queue, recent_documents::source, session::AccountId, shell::Command};
        use nieuw_os_graphics::text::labels::UI;
        use nieuw_os_surface_protocol::Documents;
        let mut scene = opened(true);
        let sh = &mut scene.shell;
        sh.hidden.fill(true);
        crate::shell::with_settings(sh, false);
        let hidden = sh.hidden;
        let current = |sh: &crate::shell::Shell| source(sh, AccountId::new(1), Some(40));
        let button = |sh: &crate::shell::Shell, label: &str| {
            sh.desktop_actions(1280, 720, 1)
                .into_iter()
                .flatten()
                .rev()
                .find(|a| {
                    a.label == label && (label != UI.files() || a.description == UI.desktop())
                })
                .map(|a| (a.id, (a.bounds.x as u32 + 3, a.bounds.y as u32 + 3)))
                .unwrap()
        };
        let mut files = Queue::new(40, 1, 7).unwrap();
        let names = || {
            let mut list = Documents::EMPTY;
            assert!(list.push("Draft"));
            list
        };
        select_library(sh);
        sh.follow_documents(current(sh), &mut files).unwrap();
        assert!(sh.documents.take(1, names()));
        let (_, pos) = button(sh, "Draft");
        sh.mouse(pos, true, true, 1280, 720, 1);
        let (empty, _) = button(sh, UI.desktop_empty());

        let key = KeyboardEvent {
            key: PhysicalKey::Enter,
            action: KeyAction::Press,
            modifiers: Default::default(),
        };
        for _ in 0..sh.desktop_actions(1280, 720, 1).len() {
            if sh.desktop_focus == Some(empty) {
                break;
            }
            sh.key(
                KeyboardEvent {
                    key: PhysicalKey::Tab,
                    ..key
                },
                1280,
                720,
                1,
            );
        }
        assert_eq!(sh.desktop_focus, Some(empty));
        assert_eq!(sh.key(key, 1280, 720, 1).command, Command::None);
        assert_eq!(sh.desktop_focus, Some(empty));
        assert!(current(sh).is_none());
        sh.follow_documents(current(sh), &mut files).unwrap();
        assert!(!sh.holds_pointer());
        assert_eq!(
            sh.mouse(pos, false, false, 1280, 720, 1).command,
            Command::None
        );
        assert!(sh.documents.names().next().is_none());
        assert!(!sh.documents.take(1, names()));
        assert_eq!(sh.hidden, hidden);
        sh.set_clock(Some(1_800_000_000));
        for (label, visible) in [(UI.desktop_now(), false), (UI.files(), true)] {
            let (_, at) = button(sh, label);
            sh.mouse(at, true, true, 1280, 720, 1);
            assert_eq!(
                sh.mouse(at, false, false, 1280, 720, 1).command,
                Command::None
            );
            assert_eq!(current(sh).is_some(), visible);
            let actions = sh.desktop_actions(1280, 720, 1);
            let date = sh.desktop_date(&actions, 1);
            assert_eq!(date.is_some(), label == UI.desktop_now());
            if let Some((_, bounds, _)) = date {
                assert!(actions
                    .iter()
                    .flatten()
                    .all(|a| !bounds.intersects(a.bounds)));
            }
            sh.follow_documents(current(sh), &mut files).unwrap();
        }
        assert!(!sh.documents.take(1, names()));
        assert!(sh.documents.take(3, names()));
        assert_eq!(sh.hidden, hidden);
        // Four pointer events can precede the next turn of the Files queue.
        for label in [UI.desktop_empty(), UI.files()] {
            let (_, at) = button(sh, label);
            sh.mouse(at, true, true, 1280, 720, 1);
            sh.mouse(at, false, false, 1280, 720, 1);
        }
        assert!(!sh
            .desktop_actions(1280, 720, 1)
            .iter()
            .flatten()
            .any(|a| a.label == "Draft"));
        sh.follow_documents(current(sh), &mut files).unwrap();
        assert!(sh.documents.names().next().is_none());
        assert!(!sh.documents.take(3, names()));
        assert!(sh.documents.take(5, names()));
    }
    #[test]
    fn document_names_are_only_for_the_one_account_with_the_desktop_in_view() {
        use crate::{recent_documents::source, session::AccountId, shell::Page};
        let one = AccountId::new(1);
        let mut scene = opened(true);
        // The windows are open, and the setting is not read yet.
        assert_eq!(source(&scene.shell, one, Some(40)), None);
        scene.shell.hidden.fill(true);
        select_library(&mut scene.shell);
        assert_eq!(source(&scene.shell, one, Some(40)), None);
        crate::shell::with_settings(&mut scene.shell, false);
        assert_eq!(source(&scene.shell, one, Some(40)), Some(40));
        crate::shell::with_settings(&mut scene.shell, true);
        assert_eq!(source(&scene.shell, one, Some(40)), None);
        crate::shell::with_settings(&mut scene.shell, false);
        assert_eq!(source(&scene.shell, one, None), None);
        // Not one account, or an unknown number of them.
        assert_eq!(source(&scene.shell, None, Some(40)), None);
        assert_eq!(source(&scene.shell, AccountId::new(2), Some(40)), None);
        scene.shell.open(Page::Search);
        assert_eq!(source(&scene.shell, one, Some(40)), Some(40));
        scene.shell.lock();
        assert_eq!(source(&scene.shell, one, Some(40)), None);
        for only in [None, one] {
            let mut guest = opened(false);
            guest.shell.hidden.fill(true);
            crate::shell::with_settings(&mut guest.shell, false);
            assert_eq!(source(&guest.shell, only, Some(40)), None);
        }
    }
    fn press(
        scene: &mut Scene,
        now: u64,
        key: PhysicalKey,
        action: KeyAction,
        modifiers: ui_core::KeyboardModifiers,
    ) -> AckDecision {
        let event = scene.prepare_input(Event::Key(KeyboardEvent {
            key,
            action,
            modifiers,
        }));
        scene
            .accept_acknowledged_input(
                now,
                event,
                &mut Damage::new(1280, 720).unwrap(),
                [&mut None, &mut None],
                &mut [],
                &mut crate::clipboard::Broker::new(),
            )
            .unwrap()
    }
    /// Whether the desktop gets this key at this tick.
    fn gets(scene: &mut Scene, now: u64, key: PhysicalKey, action: KeyAction) -> bool {
        matches!(
            press(scene, now, key, action, Default::default()),
            AckDecision::Forward(_)
        )
    }
    #[test]
    fn typing_that_goes_on_after_a_sign_in_reaches_no_app() {
        use KeyAction::{Press, Release, Repeat};
        let mut scene = opened(true);
        // It was down on the page before.
        assert!(!gets(&mut scene, 100, PhysicalKey::A, Repeat));
        // However long the desktop takes to be painted.
        for now in [100, 400] {
            assert!(!gets(&mut scene, now, PhysicalKey::B, Press));
        }
        scene.question_painted(500);
        scene.question_painted(530);
        for now in [549, 598, 640] {
            assert!(!gets(&mut scene, now, PhysicalKey::C, Press));
            assert!(!gets(&mut scene, now, PhysicalKey::C, Repeat));
            assert!(!gets(&mut scene, now, PhysicalKey::C, Release));
        }
        // A long wait is not a pause: these keys can be older than the paint.
        for now in [720, 800] {
            assert!(!gets(&mut scene, now, PhysicalKey::D, Press));
        }
        scene.input_drained(849);
        assert!(!gets(&mut scene, 849, PhysicalKey::D, Press));
        // Half a second without a key, and then the desktop gets each of them.
        scene.input_drained(899);
        for now in [900, 901] {
            assert!(gets(&mut scene, now, PhysicalKey::D, Press));
            assert!(gets(&mut scene, now, PhysicalKey::D, Release));
        }
    }
    #[test]
    fn the_keys_that_lock_work_while_the_desktop_opens() {
        use PhysicalKey::*;
        for painted in [false, true] {
            for keys in [&[LeftControl, LeftAlt, Delete][..], &[LeftSuper, L]] {
                let mut scene = opened(true);
                if painted {
                    scene.question_painted(1);
                }
                let mut modifiers = ui_core::KeyboardModifiers::default();
                let mut last = AckDecision::Ignored;
                for key in keys {
                    match key {
                        LeftControl => modifiers.left_control = true,
                        LeftAlt => modifiers.left_alt = true,
                        LeftSuper => modifiers.left_super = true,
                        _ => {}
                    }
                    last = press(&mut scene, 2, *key, KeyAction::Press, modifiers);
                }
                // The shell locks at the second one.
                match keys.len() {
                    3 => assert!(matches!(last, AckDecision::Locked)),
                    _ => assert!(matches!(last, AckDecision::Forward(Event::Key(key))
                        if key.key == L && key.modifiers.super_key())),
                }
            }
        }
    }
    #[test]
    fn the_page_of_a_later_lock_gets_every_key() {
        let mut scene = opened(true);
        scene.shell.lock();
        assert!(gets(&mut scene, 1, PhysicalKey::Enter, KeyAction::Press));
        // Nobody types a password for the guest.
        assert!(gets(
            &mut opened(false),
            1,
            PhysicalKey::A,
            KeyAction::Press
        ));
    }
    #[test]
    fn visual_focus_returns_only_to_the_uncovered_live_window() {
        let mut scene = opened(false);
        let index = scene.focused;
        assert!(scene.keyboard_focus_visible(index));
        assert!(!scene.keyboard_focus_visible(1 - index));
        scene.shell.open(crate::shell::Page::Settings);
        assert!(!scene.keyboard_focus_visible(index));
        scene.shell.open(crate::shell::Page::Desktop);
        assert!(scene.keyboard_focus_visible(index));
        scene.window_menu_open = true;
        assert!(!scene.keyboard_focus_visible(index));
        scene.window_menu_open = false;
        scene.shell.hidden[index] = true;
        assert!(!scene.keyboard_focus_visible(index));
        scene.shell.hidden[index] = false;
        scene.open_windows();
        assert!(!scene.keyboard_focus_visible(index));
        scene.switcher = None;
        scene.shell.run[index] = crate::shell::Run::Starting;
        assert!(!scene.keyboard_focus_visible(index));
        scene.shell.run[index] = crate::shell::Run::Running;
        scene.retired[index] = true;
        assert!(!scene.keyboard_focus_visible(index));
        scene.retired[index] = false;
        assert!(scene.keyboard_focus_visible(index));
        scene.shell.lock();
        assert!(!scene.keyboard_focus_visible(index));
    }
    #[test]
    fn full_hd_at_scale_one_holds_every_app_count() {
        // #1209 slice 1: the product may now select 1920x1080 at scale 1, a
        // logical desktop the hidpi profile (logical 960x540) never laid out.
        // Every app count a window slot exists for (the apps image ships five).
        for apps in 2..=crate::apps::APP_SLOTS.len() {
            let epochs: [u64; crate::apps::MAX_APPS] = core::array::from_fn(|i| i as u64 + 1);
            assert!(
                Scene::with_apps(1920, 1080, 1, &epochs[..apps]).is_ok(),
                "{apps} apps refused at 1920x1080 scale 1"
            );
        }
    }

    #[test]
    fn bounded_backing_at_both_actual_scales() {
        for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2), (1920, 1080, 1)] {
            let scene = Scene::new(w, h, s, [1, 2]).unwrap();
            let last = scene.windows[1];
            assert!(
                last.offset + last.body.width as usize * last.body.height as usize <= MAX_PIXELS
            );
            for i in 0..2 {
                let f = scene.frame(i);
                assert!(f.x >= 0 && f.y >= 0);
                assert!(f.x + f.width as i32 <= w as i32);
            }
        }
    }
    #[test]
    fn body_input_cannot_start_title_drag_and_focus_tracks_z_order() {
        let mut s = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let b = s.windows[1].body;
        assert_eq!(
            s.mouse(b.x as u32 + 20, b.y as u32 + 20, true, true)
                .unwrap(),
            Some(1)
        );
        assert_eq!(s.focused, 1);
        assert!(s.drag.is_none());
        assert_eq!(
            s.mouse(b.x as u32 + 20, b.y as u32 - 20, true, true)
                .unwrap(),
            None
        );
        s.mouse(800, 100, false, true).unwrap();
        assert_eq!(s.batch_page(), None);
        assert_eq!(s.moves, 1);
        s.mouse(800, 100, false, false).unwrap();
        assert!(s.batch_page().is_some());
        assert!(s.drag.is_none());
    }
    #[test]
    fn tile_rejection_is_atomic_and_scoped_to_own_backing() {
        let s = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut backing = std::vec![0x123456u32;MAX_PIXELS];
        let mut p = [0u8; 8];
        p[7] = 1;
        let r = Rectangle {
            x: 0,
            y: 0,
            width: 2,
            height: 1,
        };
        assert_eq!(s.copy_tile(0, r, &p, &mut backing), Err(Invalid));
        assert_eq!(backing[0], 0x123456);
        p[7] = 0;
        p[0] = 0x77;
        s.copy_tile(1, r, &p, &mut backing).unwrap();
        assert_eq!(backing[0], 0x123456);
        assert_eq!(backing[s.windows[1].offset], 0x77);
    }
    #[test]
    fn damage_clips_coordinates_and_visits_each_tile_once() {
        let mut d = Damage::new(1280, 720).unwrap();
        d.mark(Rect::new(-50, -50, 90, 60));
        assert_eq!(d.next_tile(), Some(Rect::new(0, 0, 32, 8)));
        let mut count = 1;
        while d.next_tile().is_some() {
            count += 1;
        }
        assert_eq!(count, 4);
        d.mark(Rect::new(1279, 719, u32::MAX, u32::MAX));
        assert_eq!(d.next_tile(), Some(Rect::new(1248, 712, 32, 8)));
        assert_eq!(d.next_tile(), None);
    }
}

//! Compositor-owned navigation for the disposable VM. No account service,
//! keyring unlock, device authentication or kernel capability is fabricated:
//! sign-in is decided only by an [`AuthBroker`] reply and ticket, and a profile
//! is created only by one [`ProfileEnrolment::create`] call. Natively both are
//! the fail-closed defaults until Specialist B's trusted adapters exist.
use crate::apps::{window_slot, APP_SLOTS, MAX_APPS};
use crate::install::{self, Installer};
use crate::keyboard::{Key, Keyboard, Layout};
use crate::network::NetworkStatus;
use crate::orbit::{Orbit, State};
use crate::question::{Kind as Ask, News, Question, Questions};
use crate::session::{
    Account, AccountId, AuthBroker, AuthFailure, AuthMethod, AuthPurpose, AuthRequest, BrokerReply,
    Error as FlowError, Phase, SessionFlow, SessionIdentity, UnavailableBroker, MAX_PASSWORD_BYTES,
};
use crate::settings::{self, Kind, Outcome, Settings, Target as SettingTarget};
use core::fmt::Write as _;
use nieuw_os_graphics::icon::orbital::Symbol;
use nieuw_os_graphics::text::labels::{self, UI};
use nieuw_os_graphics::theme::{Palette, ORBITAAL_CONTRAST, ORBITAAL_DARK, ORBITAAL_LIGHT};
use nieuw_os_graphics::tokens::{contrast, dark, light};
use nieuw_os_graphics::{cursor, Canvas, Font, Icon, Rect, Size, Weight};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use nieuw_os_settings_core::Settings as Record;
use nieuw_os_settings_volume_example::proto;
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};
use zeroize::Zeroize;

pub(crate) fn desktop_shortcut(key: KeyboardEvent) -> bool {
    matches!(key.key, PhysicalKey::D | PhysicalKey::E | PhysicalKey::I)
        && key.modifiers.super_key()
        && !key.modifiers.control()
        && !key.modifiers.alt()
        && !key.modifiers.shift()
}

/// Orbitaal dark (default) roles of the trusted shell.
const P: Palette = ORBITAAL_DARK;
/// Opaque `0xRRGGBB` of an Orbitaal token that has no `Palette` field.
const fn opaque(argb: u32) -> u32 {
    argb & 0x00ff_ffff
}
/// Raised trusted surface: unfocused controls and the active dock button.
const RAISED: u32 = opaque(dark::COLOR_SURFACE_RAISED);
/// Colour roles of the trusted shell, window frames and dock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chrome {
    pub palette: Palette,
    pub raised: u32,
    pub danger: u32,
    /// Opaque dock glass; also the fallback without a Frost backdrop.
    pub dock_bar: u32,
    pub dock_hover: u32,
    pub dock_text: u32,
    pub dock_icon: u32,
    pub dock_marker: u32,
    pub dock_accent: u32,
    pub title_bar: u32,
    pub title_pressed: u32,
    /// Straight ARGB over the actual backing.
    pub dock_line: u32,
    pub mist: u32,
    pub menu: u32,
    pub menu_line: u32,
    pub line_strong: u32,
    pub blade: u32,
    pub selection: u32,
    pub hover_strong: u32,
}
impl Chrome {
    pub const DARK: Self = Self {
        palette: P,
        raised: RAISED,
        danger: opaque(dark::COLOR_DANGER),
        dock_bar: opaque(dark::HORIZON_PANEL),
        dock_hover: opaque(dark::HORIZON_LIT),
        dock_text: opaque(dark::HORIZON_INK),
        dock_icon: opaque(dark::HORIZON_MUTED),
        dock_marker: opaque(dark::HORIZON_MUTED),
        dock_accent: opaque(dark::HORIZON_ACCENT),
        title_bar: opaque(dark::HORIZON_BG),
        title_pressed: opaque(dark::HORIZON_KEY_BASE),
        dock_line: dark::HORIZON_HAIR,
        mist: dark::HORIZON_MIST,
        menu: opaque(dark::COLOR_SURFACE),
        menu_line: opaque(dark::COLOR_LINE),
        line_strong: opaque(dark::COLOR_LINE_STRONG),
        blade: opaque(dark::COLOR_BLADE),
        selection: dark::COLOR_SELECTION,
        hover_strong: dark::COLOR_HOVER_STRONG,
    };
    pub const LIGHT: Self = Self {
        palette: ORBITAAL_LIGHT,
        raised: opaque(light::COLOR_SURFACE_RAISED),
        danger: opaque(light::COLOR_DANGER),
        dock_bar: opaque(light::HORIZON_PANEL),
        dock_hover: opaque(light::HORIZON_LIT),
        dock_text: opaque(light::HORIZON_INK),
        dock_icon: opaque(light::HORIZON_MUTED),
        dock_marker: opaque(light::HORIZON_MUTED),
        dock_accent: opaque(light::HORIZON_ACCENT),
        title_bar: opaque(light::HORIZON_BG),
        title_pressed: opaque(light::HORIZON_KEY_BASE),
        dock_line: light::HORIZON_HAIR,
        mist: light::HORIZON_MIST,
        menu: opaque(light::COLOR_SURFACE),
        menu_line: opaque(light::COLOR_LINE),
        line_strong: opaque(light::COLOR_LINE_STRONG),
        blade: opaque(light::COLOR_BLADE),
        selection: light::COLOR_SELECTION,
        hover_strong: light::COLOR_HOVER_STRONG,
    };
    /// Opaque black surfaces, white text and lines, yellow focus.
    pub const CONTRAST: Self = Self {
        palette: ORBITAAL_CONTRAST,
        raised: opaque(contrast::COLOR_SURFACE_RAISED),
        danger: opaque(contrast::COLOR_DANGER),
        dock_bar: opaque(contrast::MATERIAL_GLASS),
        dock_hover: ORBITAAL_CONTRAST.accent_soft,
        dock_text: ORBITAAL_CONTRAST.text,
        dock_icon: ORBITAAL_CONTRAST.muted,
        dock_marker: opaque(contrast::COLOR_LINE_STRONG),
        dock_accent: ORBITAAL_CONTRAST.accent,
        title_bar: ORBITAAL_CONTRAST.background,
        title_pressed: ORBITAAL_CONTRAST.accent_soft,
        dock_line: contrast::MATERIAL_GLASS_LINE,
        mist: contrast::HORIZON_MIST,
        menu: opaque(contrast::COLOR_SURFACE),
        menu_line: opaque(contrast::COLOR_LINE),
        line_strong: opaque(contrast::COLOR_LINE_STRONG),
        blade: opaque(contrast::COLOR_BLADE),
        selection: contrast::COLOR_SELECTION,
        hover_strong: contrast::COLOR_HOVER_STRONG,
    };
}
// Trusted dock roles on the Orbitaal dark desktop; contrast is computed in tests.
/// Opaque dock glass: the reduced-transparency path and the fallback until the
/// compositor has a Frost backdrop (`Scene::refresh_frost`).
pub const DOCK_BAR: u32 = Chrome::DARK.dock_bar;
pub const DOCK_HOVER: u32 = Chrome::DARK.dock_hover;
pub const DOCK_ACTIVE: u32 = Chrome::DARK.raised;
pub const DOCK_TEXT: u32 = Chrome::DARK.dock_text;
pub const DOCK_ICON: u32 = Chrome::DARK.dock_icon;
pub const DOCK_ACCENT: u32 = Chrome::DARK.dock_accent;
pub const DOCK_MARKER: u32 = Chrome::DARK.dock_marker;
/// Historical coordinates retained for API compatibility.
/// Use Orbit::menu for current paint, pointer and accessibility bounds.
pub const DOCK_LAUNCHER: (i32, u32) = (552, 48);
/// The native runner reads `page() as u64` as its SHELL number: append new
/// variants at the end so existing discriminants never change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Lock,
    Users,
    Auth,
    Unlocking,
    Desktop,
    Search,
    Settings,
    Session,
    Capability,
    // First-use profile creation (FR-S01), in step order.
    Welcome,
    Language,
    ProfileName,
    Password,
    Storage,
    Summary,
    // App launcher (S2): Super+A or the dock button.
    Launcher,
    // New pages go last: native runs read these numbers.
    Question,
    /// The only page of a start that installs.
    Installer,
    // The last steps of first use.
    RecoveryKey,
    RecoveryCopy,
    // A forgotten password: the recovery key, then a new password.
    ResetKey,
    ResetPassword,
}
/// A forgotten password. Nobody is signed in yet on these pages.
const fn resets(page: Page) -> bool {
    matches!(page, Page::ResetKey | Page::ResetPassword)
}
/// Pages with fields outside the sign-in form: first use and a forgotten password.
const fn asks_text(page: Page) -> bool {
    matches!(
        page,
        Page::ProfileName | Page::Password | Page::RecoveryCopy
    ) || resets(page)
}
const fn onboarding(page: Page) -> bool {
    matches!(
        page,
        Page::Welcome
            | Page::Language
            | Page::ProfileName
            | Page::Password
            | Page::Storage
            | Page::Summary
    ) || recovery(page)
}
const fn recovery(page: Page) -> bool {
    matches!(page, Page::RecoveryKey | Page::RecoveryCopy)
}
/// A local profile the trusted account adapter lists on the Users page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalProfile {
    pub id: AccountId,
    pub name: &'static str,
}
struct Profile {
    id: AccountId,
    name: TextBuf<32>,
}
impl Profile {
    fn new(id: AccountId, name: &str) -> Self {
        let mut own = TextBuf::new();
        own.set(name);
        Self { id, name: own }
    }
}
/// One account of the service.
#[derive(Clone, Copy, Debug)]
pub struct ListedAccount<'a> {
    pub id: AccountId,
    pub name: &'a str,
    /// A wait that still runs, so that a new screen shows it.
    pub retry: Option<crate::session::RetryPolicy>,
}
/// Where the accounts on the Users page come from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Listing {
    /// The broker has no list; the page shows what the shell was made with.
    Fixed,
    /// `first_use`: when no account exists, the page for the first one follows.
    Reading {
        until: u64,
        first_use: bool,
    },
    Read,
    Unread,
}
/// How long the screen waits for the list.
const LIST_MS: u64 = 30_000;
// shortcut: the Users page lists at most three profiles; add scrolling when more are supported.
pub const MAX_LISTED_PROFILES: usize = 3;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnrolFailure {
    /// No enrolment service is connected.
    Unavailable,
    /// The service refused or failed; nothing was created.
    Rejected,
    /// This group of the typed recovery key, 1 to 8, is not right.
    Group(u8),
    /// An update is being tried: a profile can be made after a restart.
    TrialStart,
    /// The security chip is missing or does not respond.
    NoChip,
    /// The computer started from a release or in a way that nobody approved.
    StartChanged,
    /// The security chip takes no new password for now.
    ChipLocked,
    /// The drive does not answer.
    DriveUnavailable,
}
/// What the enrolment service answers, for [`Shell::enrolment_reply`].
pub enum EnrolReply<'a> {
    /// The recovery key: 8 groups of 4 with a hyphen between them.
    Key(&'a str),
    /// The person has ten more minutes from now to copy the key.
    MoreTime,
    /// No more time for this key. It stays until its time.
    NoMoreTime,
    /// The profile is stored.
    Created(AccountId),
    Failed(EnrolFailure),
}
const GROUPS: usize = 8;
/// 32 symbols and 7 hyphens.
const KEY_BYTES: usize = GROUPS * 5 - 1;
/// How long the recovery key can be copied; the service has the same limit.
const COPY_MS: u64 = 600_000;
/// The page asks this long before the end whether the person needs more time.
const ASK_MS: u64 = 60_000;
/// How long the screen waits for an answer of the enrolment service.
const ENROL_MS: u64 = 60_000;
/// How far the recovery key of a new profile is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Recovery {
    None,
    /// The service makes the key.
    Making,
    /// The person copies the key.
    Shown,
    /// The service compares the copy and stores the profile.
    Checking,
}
/// PROVISIONAL: stands in for the trusted enrolment service until its adapter
/// exists. Implement only at the trusted adapter. No call waits: each sends a
/// request, and the answer goes to [`Shell::enrolment_reply`]. The adapter
/// drops an answer that belongs to a request before the last `abandon`.
/// The shell persists nothing itself. The profile exists only after a right
/// copy, completely or not at all, and is not a sign-in: the session is still
/// opened only through [`AuthBroker`].
pub trait ProfileEnrolment {
    /// Whether this adapter can accept a new profile now. False also once the
    /// service has stopped: then only a restart helps.
    fn available(&self) -> bool {
        false
    }
    /// Sends the name and the password. The answer is [`EnrolReply::Key`].
    fn begin(&mut self, name: &str, secret: &[u8]) -> Result<(), EnrolFailure>;
    /// Sends the 32 symbols that the person typed.
    fn confirm(&mut self, copy: &[u8]) -> Result<(), EnrolFailure>;
    /// How often the person can get ten more minutes to copy the key.
    fn extensions(&self) -> u8 {
        0
    }
    /// Asks for ten more minutes. The answer is [`EnrolReply::MoreTime`].
    fn more_time(&mut self) -> Result<(), EnrolFailure> {
        Err(EnrolFailure::Unavailable)
    }
    /// The person left. The service erases the name, password and key.
    fn abandon(&mut self);
}
/// Fail-closed native default until the enrolment service exists.
pub struct UnavailableEnrolment;
impl ProfileEnrolment for UnavailableEnrolment {
    fn begin(&mut self, _: &str, _: &[u8]) -> Result<(), EnrolFailure> {
        Err(EnrolFailure::Unavailable)
    }
    fn confirm(&mut self, _: &[u8]) -> Result<(), EnrolFailure> {
        Err(EnrolFailure::Unavailable)
    }
    fn abandon(&mut self) {}
}
/// First and last action of the fields for the typed recovery key.
const GROUP: u8 = 48;
const GROUP_END: u8 = GROUP + GROUPS as u8 - 1;
const GROUP_LABELS: [&str; GROUPS] = ["1", "2", "3", "4", "5", "6", "7", "8"];
/// Puts control `at` and the next one side by side on their row.
fn halve(controls: &mut [Option<Control<'_>>], at: usize, scale: u32) {
    for (side, control) in controls[at..at + 2].iter_mut().flatten().enumerate() {
        let b = &mut control.bounds;
        b.width = (b.width - 8 * scale) / 2;
        b.x += (side as u32 * (b.width + 8 * scale)) as i32;
    }
}
/// The symbol of a recovery key that a typed character stands for.
fn recovery_symbol(byte: u8) -> Option<u8> {
    match byte.to_ascii_uppercase() {
        b'I' | b'L' => Some(b'1'),
        b'O' => Some(b'0'),
        b'U' => None,
        byte => byte.is_ascii_alphanumeric().then_some(byte),
    }
}
/// Length of a new password; sign-in accepts every length the service knows.
const PASSWORD_BYTES: core::ops::RangeInclusive<usize> = 8..=MAX_PASSWORD_BYTES;
/// Assistive-technology kind of a text-field control.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Field<'a> {
    Text(&'a str),
    /// A secret: its value and length are never exposed.
    Secure {
        filled: bool,
    },
}
fn word_at(list: &str, index: usize) -> &str {
    list.split(' ').nth(index).unwrap_or("")
}

pub const NOTICE: usize = 192;
// A warning that was cut off would not be recognised, and the user could not shut down.
const _: () = {
    let mut at = 0;
    while at < labels::LANGUAGES.len() {
        assert!(labels::LANGUAGES[at].storage_unconfirmed.len() <= NOTICE);
        at += 1;
    }
};

/// Fixed-capacity UTF-8 text whose cleared bytes are zeroized.
struct TextBuf<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> TextBuf<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
    fn clear(&mut self) {
        self.bytes.zeroize();
        self.len = 0;
    }
    fn set(&mut self, text: &str) {
        self.clear();
        let _ = self.write_str(text);
    }
    /// One key of text entry: Backspace or a typed ASCII byte.
    fn edit(&mut self, backspace: bool, byte: Option<u8>) {
        if backspace {
            self.pop();
        } else if let Some(byte) = byte {
            let _ = self.write_char(char::from(byte));
        }
    }
    /// Removes the last character, including UTF-8 continuation bytes.
    fn pop(&mut self) {
        while self.len > 0 {
            self.len -= 1;
            let byte = core::mem::take(&mut self.bytes[self.len]);
            if byte & 0xc0 != 0x80 {
                break;
            }
        }
    }
}
impl<const N: usize> core::fmt::Write for TextBuf<N> {
    /// Truncates at a character boundary instead of failing.
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for ch in text.chars() {
            let end = self.len + ch.len_utf8();
            if end > N {
                break;
            }
            ch.encode_utf8(&mut self.bytes[self.len..end]);
            self.len = end;
        }
        Ok(())
    }
}
impl<const N: usize> Drop for TextBuf<N> {
    fn drop(&mut self) {
        self.clear();
    }
}
fn capability_lines() -> [&'static str; 4] {
    [UI.app_files, UI.selected_file, UI.read_action, UI.once]
}
const REFUSE: u8 = 40;
const ALLOW: u8 = 41;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    None,
    Activate(usize),
    Hide(usize),
    RunQuantum,
    Shutdown,
    Restart,
    /// A key of the on-screen keyboard for the app in front, with Shift or without.
    Type(PhysicalKey, bool),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Effect {
    pub consumed: bool,
    pub changed: bool,
    pub command: Command,
}
impl Effect {
    const fn pass() -> Self {
        Self {
            consumed: false,
            changed: false,
            command: Command::None,
        }
    }
    const fn take(changed: bool, command: Command) -> Self {
        Self {
            consumed: true,
            changed,
            command,
        }
    }
}
#[derive(Clone, Copy)]
pub struct Control<'a> {
    pub bounds: Rect,
    pub label: &'a str,
    pub icon: Icon,
    action: u8,
}

/// How the job of the launcher stands. Its line is made from this.
#[derive(Clone, Copy)]
enum Job {
    Available,
    Running,
    Busy,
    Failed,
    Result(u32, u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Edit(
        settings::Theme,
        bool,
        (settings::PointerSize, bool),
        settings::Input,
        settings::Timers,
        settings::Language,
    ),
    Restore {
        desired: Record,
        previous: Option<Record>,
    },
}

/// How long a notice about a stop covers the countdown of a lockout.
const STOP_NOTICE_MS: u64 = 10_000;
pub struct Shell<B = UnavailableBroker, E = UnavailableEnrolment> {
    flow: SessionFlow,
    broker: B,
    enrolment: E,
    setup_preview: bool,
    accounts: [Option<Profile>; MAX_LISTED_PROFILES],
    listing: Listing,
    now_ms: u64,
    page: Page,
    /// Init did not open the session for this display yet: only pages that cover it.
    held: bool,
    focus: usize,
    query: [u8; 64],
    query_len: usize,
    caret: usize,
    keyboard: Option<Layout>,
    /// The button went down on the on-screen keyboard for an app.
    on_board: bool,
    /// The app that the on-screen keyboard can type into.
    front: Option<usize>,
    upper: bool,
    pressed_key: Option<Key>,
    repeat_at: Option<u64>,
    /// The held Backspace has erased already, so its release erases nothing.
    repeated: bool,
    /// The last press was on this letter of this private board. Until the person
    /// points elsewhere the position of the pointer would tell which one. The last
    /// part is `true` for a board that types in an app.
    on_letter: Option<(Rect, Rect, bool)>,
    notice: TextBuf<NOTICE>,
    /// When the warning about lost changes became visible.
    warned: Option<u64>,
    quantum: Option<TextBuf<96>>,
    job: Job,
    quantum_pending: bool,
    quantum_retired: bool,
    /// The notice is the lockout countdown and follows `advance_time`.
    countdown: bool,
    /// When a notice about a stop was shown on an entry page. It covers the
    /// countdown for [`STOP_NOTICE_MS`].
    stop_said: u64,
    /// The last time that the on-screen keyboard was there.
    board_at: Option<u64>,
    /// An app kept the computer on while the page covered its question.
    pub(crate) asks: bool,
    /// The person asked to see the password of this attempt.
    revealed: bool,
    /// The native scene has no broker yet, so its tests ask for the form.
    #[cfg(test)]
    pub(crate) form_in_test: bool,
    caps_lock: bool,
    /// The account whose session was open last since the start.
    last_open: Option<AccountId>,
    pressed: Option<u8>,
    /// Keys pressed on a shell page may repeat there, never in the next focus.
    held_keys: u128,
    /// Activations and keys inherited from an earlier page wait for key-up.
    activators: u128,
    pub hidden: [bool; MAX_APPS],
    desktop_restore: Option<[bool; MAX_APPS]>,
    /// Apps that exited cleanly this session; never restored (#1041).
    pub closed: [bool; MAX_APPS],
    app_count: usize,
    settings: Settings,
    network: NetworkStatus,
    network_detail: TextBuf<256>,
    pub reduced_motion: bool,
    /// Stored pointer size and keep-pointer-visible; defaults until the
    /// settings service answers.
    pub pointer: (settings::PointerSize, bool),
    /// Present only when the boot manifest names a settings service.
    service: Option<settings::Client>,
    service_out: Option<[u8; proto::SIZE]>,
    service_now: u64,
    /// Present only when the boot manifest names a project service.
    questions: Option<Questions>,
    installer: Option<Installer>,
    wish: Option<install::Request>,
    /// The name in the question on the screen, as drawn.
    asking: TextBuf<64>,
    /// The user's last requested value, until a stored record equals it.
    wanted: Option<Choice>,
    /// A refused input must not be acknowledged by an earlier restoration.
    declined: bool,
    /// A requested change was not confirmed: `settings::NOT_SAVED` in the report.
    unsaved: bool,
    clock: [u8; 5],
    clock_valid: bool,
    date: [u8; 10],
    /// The reading that `date` and the lines with words come from.
    unix: Option<i64>,
    orbit_date: TextBuf<16>,
    lock_date: TextBuf<40>,
    super_chord: bool,
    // Onboarding input; held only in memory until the single create call.
    name: TextBuf<32>,
    // One byte over the limit, so a longer entry is refused instead of cut.
    secret: TextBuf<{ MAX_PASSWORD_BYTES + 1 }>,
    confirm: TextBuf<{ MAX_PASSWORD_BYTES + 1 }>,
    summary: TextBuf<48>,
    recovery: Recovery,
    /// When the wait for the service or the time to copy ends.
    recovery_until: u64,
    /// When the time to copy ends, whatever the service answers in between.
    copy_until: u64,
    /// The page asks whether more time is needed, and how often it was given.
    time_asked: bool,
    extending: bool,
    extended: u8,
    recovery_key: TextBuf<KEY_BYTES>,
    recovery_copy: [TextBuf<4>; GROUPS],
    /// The group that the person has to correct, until the next change.
    wrong_copy: Option<usize>,
}
impl Shell {
    /// Native shell: no broker, no enrolment service and no listed profiles.
    pub fn new(preview: bool) -> Self {
        Self::with_services(preview, UnavailableBroker, UnavailableEnrolment, &[])
    }
}
impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    /// `broker` and `enrolment` must be trusted adapters (see their traits).
    pub fn with_services(
        preview: bool,
        broker: B,
        enrolment: E,
        accounts: &'static [LocalProfile],
    ) -> Self {
        Self {
            flow: SessionFlow::new(),
            broker,
            enrolment,
            // Preview may exercise the form, but never bypasses create().
            setup_preview: preview || cfg!(feature = "session-preview"),
            accounts: core::array::from_fn(|i| accounts.get(i).map(|p| Profile::new(p.id, p.name))),
            listing: Listing::Fixed,
            now_ms: 0,
            page: if preview { Page::Lock } else { Page::Desktop },
            held: false,
            focus: 0,
            query: [0; 64],
            query_len: 0,
            caret: 0,
            keyboard: None,
            on_board: false,
            front: None,
            upper: false,
            pressed_key: None,
            repeat_at: None,
            repeated: false,
            on_letter: None,
            notice: TextBuf::new(),
            warned: None,
            quantum: None,
            job: Job::Available,
            quantum_pending: false,
            quantum_retired: false,
            countdown: false,
            stop_said: 0,
            board_at: None,
            asks: false,
            revealed: false,
            #[cfg(test)]
            form_in_test: false,
            caps_lock: false,
            last_open: None,
            pressed: None,
            held_keys: 0,
            activators: 0,
            desktop_restore: None,
            hidden: core::array::from_fn(|index| index >= 2),
            closed: core::array::from_fn(|index| index >= 2),
            app_count: 2,
            settings: Settings::new(),
            network: NetworkStatus::default(),
            network_detail: TextBuf::new(),
            reduced_motion: true,
            pointer: (settings::PointerSize::Standard, false),
            service: None,
            service_out: None,
            service_now: 0,
            questions: None,
            installer: None,
            wish: None,
            asking: TextBuf::new(),
            wanted: None,
            declined: false,
            unsaved: false,
            clock: *b"--:--",
            clock_valid: false,
            date: *b"----------",
            unix: None,
            orbit_date: TextBuf::new(),
            lock_date: TextBuf::new(),
            super_chord: false,
            name: TextBuf::new(),
            secret: TextBuf::new(),
            confirm: TextBuf::new(),
            summary: TextBuf::new(),
            recovery: Recovery::None,
            recovery_until: 0,
            copy_until: 0,
            time_asked: false,
            extending: false,
            extended: 0,
            recovery_key: TextBuf::new(),
            recovery_copy: [const { TextBuf::new() }; GROUPS],
            wrong_copy: None,
        }
    }
    /// Configure only the apps actually spawned by this boot. The catalog
    /// cannot make an unspawned app reachable. Existing active state survives.
    pub fn configure_apps(&mut self, count: usize) -> bool {
        if count < 2
            || count > MAX_APPS.min(APP_SLOTS.len())
            || (0..count).any(|index| window_slot(index).is_none())
        {
            return false;
        }
        for index in 0..MAX_APPS {
            if index >= count {
                self.hidden[index] = true;
                self.closed[index] = true;
            } else if index >= self.app_count {
                self.hidden[index] = false;
                self.closed[index] = false;
            }
        }
        if self.app_count != count {
            self.desktop_restore = None;
            self.focus = 0;
            self.pressed = None;
        }
        self.app_count = count;
        true
    }
    pub const fn active_count(&self) -> usize {
        self.app_count
    }
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }
    /// The shown system high-contrast setting (the Contrast theme).
    pub fn high_contrast(&self) -> bool {
        self.settings.theme() == settings::Theme::Contrast
    }
    /// The shown high-contrast setting once confirmed: at once without a
    /// settings service, otherwise once a service reply is shown. The default
    /// shown before that reply is never delivered to apps.
    pub fn confirmed_high_contrast(&self) -> Option<bool> {
        self.service
            .as_ref()
            .is_none_or(|client| client.report() & settings::SHOWN != 0)
            .then(|| self.high_contrast())
    }
    /// The shown theme changes locally or on a settings reply, never on a pending write.
    pub fn chrome(&self) -> Chrome {
        match self.settings.theme() {
            settings::Theme::Light => Chrome::LIGHT,
            settings::Theme::Dark => Chrome::DARK,
            settings::Theme::Contrast => Chrome::CONTRAST,
        }
    }
    /// Connects the resident settings service and queues the start-up GET.
    pub fn connect_settings(&mut self, pid: u64, epoch: u64, timeout: u64, now: u64) {
        self.settings.undo = None;
        self.wanted = None;
        self.declined = false;
        self.unsaved = false;
        let mut client = settings::Client::new(pid, epoch, timeout);
        self.service_now = now;
        self.service_out = client.get(now);
        self.service = Some(client);
    }
    /// The `settings::REPORT` word; 0 without a service.
    pub fn settings_report(&self) -> u64 {
        let report = self.service.as_ref().map_or(0, settings::Client::report);
        if report != 0 && self.unsaved {
            report | settings::NOT_SAVED
        } else {
            report
        }
    }
    /// The frame to send to the service, at most once per request.
    pub fn take_settings_request(&mut self) -> Option<[u8; proto::SIZE]> {
        self.service_out.take()
    }
    /// Feeds one message from the reply endpoint; true if the view changed.
    pub fn settings_reply(
        &mut self,
        sender: u64,
        cap_count: usize,
        tag: u64,
        payload: &[u8],
    ) -> bool {
        // The confirmation may insert or remove Reset immediately before Close.
        let close = 80 + u32::from(SettingTarget::Back.action() - 64);
        let closing = self.page == Page::Settings && self.control_id(self.focus) == close;
        let outcome = self
            .service
            .as_mut()
            .and_then(|client| client.accept(sender, cap_count, tag, payload));
        let changed = self.settings_outcome(outcome);
        if closing && changed {
            self.focus = self
                .settings
                .controls(Rect::new(0, 0, 800, 456), 1, self.settings_view())
                .iter()
                .flatten()
                .count()
                - 1;
        }
        changed
    }
    /// Advances the request deadline clock; true if the view changed.
    pub fn settings_tick(&mut self, now: u64) -> bool {
        self.set_time(now);
        let outcome = self
            .service
            .as_mut()
            .and_then(|client| client.expire(self.service_now));
        let lost_get = matches!(outcome, Some(Outcome::Failed(Kind::Get)));
        let changed = self.settings_outcome(outcome);
        // The service answers only once the volume has mounted, which can
        // outlast one deadline at boot: ask again until a record is confirmed.
        // A refused send (service gone) aborts instead and is not retried.
        if lost_get {
            // Discard the expired frame even if the first dispatch was delayed.
            self.service_out = self
                .service
                .as_mut()
                .filter(|client| !client.has_record())
                .and_then(|client| client.get(self.service_now));
        }
        changed
    }
    /// `pid` is the project service from now on; 0 while there is none.
    pub fn connect_projects(&mut self, pid: u64) {
        match &mut self.questions {
            Some(questions) => questions.replace(pid),
            None => self.questions = Some(Questions::new(pid)),
        }
    }
    /// This start installs: from here on there is no other page.
    pub fn connect_installer(&mut self, height: u32, scale: u32) {
        let mut installer = Installer::new();
        installer.set_fits(install::render::fits(height, scale));
        self.installer = Some(installer);
        self.wish = Some(install::Request::Look);
        self.open(Page::Installer);
    }
    pub fn installer(&mut self) -> Option<&mut Installer> {
        self.installer.as_mut()
    }
    /// A consent that could not be sent in time is void: the screen says already
    /// that no answer came.
    pub fn tick_installer(&mut self, now: u64) {
        if let Some(installer) = &mut self.installer {
            installer.tick(now);
            if !matches!(installer.screen(), install::Screen::Working(_)) {
                self.wish
                    .take_if(|wish| matches!(wish, install::Request::Install(_)));
            }
        }
    }
    /// What the person asked for and nobody carried out yet.
    pub fn wish(&mut self) -> &mut Option<install::Request> {
        &mut self.wish
    }
    /// Whether to shut down now. The last picture stays when the computer cannot turn itself
    /// off, so the request waits until this state of the installer is on the screen.
    pub fn shuts_down(&mut self, drawn: (u64, u64)) -> bool {
        self.installer().is_some_and(|i| i.generation() == drawn)
            && (self.wish)
                .take_if(|wish| matches!(wish, install::Request::Shutdown))
                .is_some()
    }
    /// Every key and press stays here, so that no shortcut breaks the work off.
    fn wished(&mut self, request: Option<install::Request>) -> Effect {
        let command = match request {
            Some(install::Request::Restart) => Command::Restart,
            None => Command::None,
            request => {
                self.wish = request;
                Command::None
            }
        };
        Effect::take(false, command)
    }
    pub fn questions(&mut self) -> Option<&mut Questions> {
        self.questions.as_mut()
    }
    /// One message of the project service. `active`: its client is the active
    /// window. True when the page changed.
    pub fn project_message(
        &mut self,
        sender: u64,
        cap_count: usize,
        tag: u64,
        payload: &[u8],
        active: bool,
    ) -> bool {
        let possible = active && matches!(self.page, Page::Desktop | Page::Question);
        let Some(questions) = &mut self.questions else {
            return false;
        };
        match questions.receive(sender, cap_count, tag, payload, possible, self.service_now) {
            News::None => return false,
            News::Gone => self.open(Page::Desktop),
            News::Show => {
                let q = questions.shown().unwrap();
                let name = &mut self.asking;
                name.clear();
                if q.name().is_empty() {
                    name.set(UI.ask_unverified);
                } else {
                    let _ = name.write_char('“');
                    // It is the client's text: nothing in it may steer the line
                    // or look like the end of the quotation.
                    for c in q.name().chars() {
                        let steers = c.is_control()
                            || matches!(c, '\u{a0}' | '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}'
                                | '\u{201c}'..='\u{201f}' | '\u{2028}'..='\u{202e}'
                                | '\u{2060}'..='\u{2069}' | '\u{feff}');
                        let _ = name.write_char(if steers { '?' } else { c });
                    }
                    let _ = name.write_char('”');
                }
                self.open(Page::Question);
            }
        }
        true
    }
    /// Close the question that nobody can answer now: its client is no longer
    /// the active window, or the service has ended. True when the page changed.
    pub fn check_question(&mut self, active: bool) -> bool {
        if let Some(questions) = &mut self.questions {
            questions.listen(self.service_now);
        }
        let close = self.page == Page::Question && !(active && self.question().is_some());
        if close {
            self.open(Page::Desktop);
        }
        close
    }
    fn answer_question(&mut self, allow: bool) {
        let now = self.service_now;
        if self
            .questions
            .as_mut()
            .is_some_and(|q| q.choose(allow, now))
        {
            self.open(Page::Desktop);
        }
    }
    /// A question that is not on the screen takes no input at all: a press or
    /// a move of the focus would count later.
    fn unseen(&self) -> bool {
        self.page == Page::Question && self.question().is_some_and(|q| !q.visible())
    }
    fn asked(&self) -> Option<Ask> {
        self.question().map(|q| q.kind)
    }
    fn question(&self) -> Option<&Question> {
        self.questions.as_ref()?.shown()
    }
    /// The time of this turn, for a user's answer and for service requests.
    pub fn set_time(&mut self, now: u64) {
        self.service_now = self.service_now.max(now);
    }
    /// The service endpoint refused the request.
    pub fn settings_send_failed(&mut self) -> bool {
        let outcome = self.service.as_mut().and_then(settings::Client::abort);
        self.settings_outcome(outcome)
    }
    fn settings_outcome(&mut self, outcome: Option<Outcome>) -> bool {
        let Some(outcome) = outcome else {
            return false;
        };
        match outcome {
            Outcome::Applied {
                theme,
                reduced_motion,
                pointer,
                defaulted,
            } => {
                let (input, timers, language) = self
                    .service
                    .as_ref()
                    .map_or_else(Default::default, |c| (c.input(), c.timers(), c.language()));
                self.settings.set_theme(theme);
                self.reduced_motion = reduced_motion;
                self.pointer = pointer;
                self.settings.input = input;
                self.settings.timers = timers;
                self.show_language(language);
                // Only a stored record equal to the user's choice settles it.
                let notice = match self.wanted {
                    Some(Choice::Restore { desired, previous })
                        if self.service.as_ref().and_then(settings::Client::stored)
                            == Some(desired) =>
                    {
                        self.wanted = None;
                        self.settings.undo = previous.filter(|&old| old != desired);
                        if self.page != Page::Settings {
                            ""
                        } else if desired == proto::defaults().with_language(language) {
                            UI.settings_reset
                        } else {
                            UI.settings_restored
                        }
                    }
                    Some(Choice::Edit(t, m, p, keys, times, tongue))
                        if !defaulted
                            && (t, m, p, keys, times, tongue)
                                == (theme, reduced_motion, pointer, input, timers, language) =>
                    {
                        self.wanted = None;
                        ""
                    }
                    _ => "",
                };
                self.unsaved = self.declined || self.wanted.is_some();
                // A failed change outranks "defaults in use": the resync GET
                // after a refused write to a corrupt store answers DEFAULTED.
                if self.unsaved {
                    self.set_settings_notice(UI.settings_not_saved);
                } else if defaulted {
                    self.set_settings_notice(UI.settings_defaulted);
                } else {
                    self.set_settings_notice(notice);
                }
            }
            Outcome::Failed(Kind::Set) => {
                self.unsaved = true;
                self.set_settings_notice(UI.settings_not_saved);
                // A timed-out SET may still have committed: resync from the service.
                if let Some(client) = self.service.as_mut() {
                    self.service_out = client.get(self.service_now);
                }
            }
            Outcome::Failed(Kind::Get) => {
                // A lost read settles nothing: an unconfirmed choice stays unsaved.
                self.unsaved = self.declined || self.wanted.is_some();
                let text = if self.unsaved {
                    UI.settings_not_saved
                } else {
                    UI.no_settings
                };
                self.set_settings_notice(text);
            }
        }
        true
    }
    fn set_settings_notice(&mut self, text: &str) {
        // The lockout countdown owns the notice while it runs, and the user must be able
        // to read that a change may be lost before the session stops. Before a sign-in
        // the notice is the only answer to a stop.
        if !self.countdown
            && self.notice.as_str() != UI.storage_unconfirmed
            && !(self.entry_page() && self.stop_notice())
        {
            self.notice.set(text);
        }
    }
    /// Local mode applies at once; service mode only sends and waits.
    #[allow(clippy::too_many_arguments)]
    fn change_setting(
        &mut self,
        theme: settings::Theme,
        reduced_motion: bool,
        pointer: (settings::PointerSize, bool),
        input: settings::Input,
        timers: settings::Timers,
        language: settings::Language,
        notice: &str,
    ) {
        let Some(client) = self.service.as_mut() else {
            self.settings.set_theme(theme);
            self.reduced_motion = reduced_motion;
            self.pointer = pointer;
            self.settings.input = input;
            self.settings.timers = timers;
            self.show_language(language);
            self.set_settings_notice(notice);
            return;
        };
        if client.busy() && matches!(self.wanted, Some(Choice::Restore { .. })) {
            self.decline_change();
            return;
        }
        self.declined = false;
        let choice = Some(Choice::Edit(
            theme,
            reduced_motion,
            pointer,
            input,
            timers,
            language,
        ));
        self.settings.undo = None;
        match client.set_all(
            self.service_now,
            theme,
            reduced_motion,
            pointer,
            input,
            timers,
            language,
        ) {
            Some((Kind::Set, frame)) => self.service_out = Some(frame),
            // A repeat of the change already in flight.
            None if self.wanted == choice => {}
            // Deferred to a GET (no confirmed record) or refused (busy).
            other => {
                if let Some((_, frame)) = other {
                    self.service_out = Some(frame);
                }
                self.unsaved = true;
                self.set_settings_notice(UI.settings_not_saved);
            }
        }
        // The choice is kept until a stored record confirms it.
        self.wanted = choice;
    }
    /// Every text is read again for the next frame.
    fn show_language(&mut self, language: settings::Language) {
        self.settings.language = language;
        if !labels::set_language(language.code()) {
            return;
        }
        // These lines were put together from words of the previous language.
        self.date = [b'-'; 10];
        self.set_clock(self.unix);
        self.network_detail.clear();
        let network = core::mem::take(&mut self.network);
        self.set_network_status(network);
        if self.quantum.is_some() {
            self.tell_quantum(self.job);
        }
    }
    fn decline_change(&mut self) {
        self.declined = true;
        self.unsaved = true;
        self.set_settings_notice(UI.settings_not_saved);
    }

    fn restore_settings(&mut self) {
        let Some(client) = self.service.as_mut() else {
            return;
        };
        let Some(current) = client.stored() else {
            return;
        };
        let (desired, previous) = match self.settings.undo {
            Some(original) => (original, None),
            // The language stays: a reset must not make the screen unreadable.
            None => (
                proto::defaults().with_language(current.language()),
                Some(current),
            ),
        };
        if client.busy() {
            if !matches!(self.wanted, Some(Choice::Restore { desired: pending, .. }) if pending == desired)
            {
                self.decline_change();
            }
            return;
        }
        if desired == current && !self.unsaved {
            self.set_settings_notice(UI.settings_already_default);
            return;
        }
        if let Some(frame) = client.set_record(self.service_now, desired) {
            self.service_out = Some(frame);
            self.declined = false;
            self.wanted = Some(Choice::Restore { desired, previous });
            self.set_settings_notice(UI.fs_saving);
        }
    }
    fn settings_view(&self) -> settings::View<'_> {
        settings::View {
            query: self.query(),
            focus: self.focus,
            reduced_motion: self.reduced_motion,
            pointer: self.pointer,
            app_count: self.app_count,
            network_detail: self.network_detail(),
            persistent: self
                .service
                .as_ref()
                .is_some_and(settings::Client::persistent),
        }
    }
    /// Connection observations do not confer network or configuration rights.
    /// A refresh never changes the current page, its input or its notice.
    pub fn set_network_status(&mut self, status: NetworkStatus) -> bool {
        if self.network == status {
            return false;
        }
        // Only the page Network shows the time that is left.
        let page = matches!(self.page, Page::Settings) && self.settings.category() == 2;
        let shown = NetworkStatus {
            minutes: self.network.minutes,
            ..status
        };
        let changed = page || self.network != shown;
        self.network = status;
        self.network_detail.clear();
        let _ = status.describe(&mut self.network_detail);
        changed
    }
    pub const fn network_status(&self) -> NetworkStatus {
        self.network
    }
    fn network_detail(&self) -> &str {
        if self.network_detail.as_str().is_empty() {
            self.network.label()
        } else {
            self.network_detail.as_str()
        }
    }
    /// Existing shell ids remain stable. Settings targets have a separate
    /// range so filtered categories cannot collide with notices or re-use ids.
    pub fn control_id(&self, index: usize) -> u32 {
        if self.page == Page::Settings {
            return self
                .settings
                .controls(Rect::new(0, 0, 800, 456), 1, self.settings_view())
                .into_iter()
                .flatten()
                .nth(index)
                .map_or(80, |entry| 80 + u32::from(entry.target.action() - 64));
        }
        40 + index as u32
    }
    pub fn broker(&self) -> &B {
        &self.broker
    }
    pub fn enrolment(&self) -> &E {
        &self.enrolment
    }
    /// The pending broker request, for the adapter to correlate its reply.
    pub fn auth_request(&self) -> Option<AuthRequest> {
        self.flow.pending_request()
    }
    /// Secret bytes the UI currently holds (sign-in and onboarding entry).
    pub fn held_secret_bytes(&self) -> usize {
        self.flow.password_len() + self.secret.len + self.confirm.len
    }
    pub const fn page(&self) -> Page {
        self.page
    }
    pub fn blocks_apps(&self) -> bool {
        self.page != Page::Desktop
    }
    /// Index into [`Shell::controls`] of the focused control.
    pub const fn focus(&self) -> usize {
        self.focus
    }
    /// Whether the clock shows a qualified RTC time rather than `--:--`.
    pub const fn clock_valid(&self) -> bool {
        self.clock_valid
    }
    /// Status line of the current page; empty when there is none.
    /// Only CONTROL from the authenticated init PID is passed here. A job
    /// result belongs to the launcher, never to the foreground application.
    pub fn quantum_update(&mut self, payload: &[u8]) -> bool {
        use crate::quantum::{AVAILABLE, FAILED, RESULT, RETIRED};
        if self.quantum_retired {
            return false;
        }
        if payload == [RETIRED] && self.app_count == 5 {
            self.quantum_pending = false;
            self.quantum_retired = true;
            self.quantum = None;
            if self.page == Page::Launcher {
                self.focus = self.focus.min(self.app_count);
                self.cancel_pointer();
            }
            return true;
        }
        if payload == [AVAILABLE] && self.app_count == 5 && self.quantum.is_none() {
            // The new row sits before Back: keep Back focused and drop a
            // press whose target row moves.
            if self.page == Page::Launcher {
                if self.focus == self.app_count {
                    self.focus += 1;
                }
                self.cancel_pointer();
            }
            self.tell_quantum(Job::Available);
            return true;
        }
        if self.quantum.is_none() || !self.quantum_pending {
            return false;
        }
        match payload {
            [FAILED] => self.tell_quantum(Job::Failed),
            [RESULT, data @ ..] => {
                // A malformed terminal reply still releases the launcher.
                // Return false so it never earns a completed-result marker.
                self.quantum_pending = false;
                self.tell_quantum(Job::Failed);
                let &[a, b, c, d, e, f, g, h] = data else {
                    return false;
                };
                let zero = u32::from_le_bytes([a, b, c, d]);
                let one = u32::from_le_bytes([e, f, g, h]);
                if zero.checked_add(one) != Some(4096) {
                    return false;
                }
                self.tell_quantum(Job::Result(zero, one));
            }
            _ => return false,
        }
        self.quantum_pending = false;
        true
    }
    fn tell_quantum(&mut self, job: Job) {
        self.job = job;
        let line = self.quantum.insert(TextBuf::new());
        line.set(match job {
            Job::Available => UI.launcher_hint,
            Job::Running => UI.quantum_running,
            Job::Busy => UI.quantum_busy,
            Job::Failed => UI.quantum_failed,
            Job::Result(..) => UI.quantum_result,
        });
        if let Job::Result(zero, one) = job {
            let _ = write!(line, " · Bell · 4096 · 00 = {zero} · 11 = {one}");
        }
    }

    pub fn notice(&self) -> &str {
        let text = self.notice.as_str();
        if self.page == Page::Settings && self.unsaved && !self.countdown && text.is_empty() {
            UI.settings_not_saved
        } else {
            text
        }
    }
    /// Read-only information lines of the current page, as drawn.
    pub fn lines(&self) -> [&str; 4] {
        match self.page {
            Page::Capability => capability_lines(),
            Page::Question => {
                let version = match self.question() {
                    // The volume keeps two older versions.
                    Some(q) if q.back == 1 => UI.editor_previous,
                    _ => UI.editor_earlier,
                };
                let [about, effect] = match self.asked() {
                    Some(Ask::Recover) => [version, UI.ask_recover_effect],
                    Some(Ask::Export) => [UI.ask_export_original, UI.ask_export_effect],
                    _ => [version, UI.ask_restore_effect],
                };
                [self.asking.as_str(), about, effect, ""]
            }
            Page::Auth if self.sign_in_form() => {
                [
                    if self.caps_lock { UI.caps_lock_on } else { "" },
                    // The place of the line about a PIN, which does not exist yet.
                    "",
                    // Under the board, which says the same with its own letters.
                    if self.keyboard.is_some() {
                        ""
                    } else {
                        UI.keyboard_layout
                    },
                    "",
                ]
            }
            Page::Language => [UI.language, UI.input, "", ""],
            Page::Storage => [UI.device_storage, "", "", ""],
            Page::Summary => [
                self.summary.as_str(),
                UI.language_input,
                UI.device_storage,
                "",
            ],
            Page::RecoveryKey if self.recovery_key.len == KEY_BYTES => {
                let key = self.recovery_key.as_str();
                let half = KEY_BYTES / 2;
                [&key[..half], &key[half + 1..], UI.recovery_key_once, ""]
            }
            Page::Settings => {
                let view = self.settings_view();
                [self.settings.note(view.query, view.persistent), "", "", ""]
            }
            _ => ["", "", "", ""],
        }
    }
    #[cfg(test)]
    pub(crate) fn flow(&mut self) -> &mut SessionFlow {
        &mut self.flow
    }
    pub(crate) fn local_account(&self) -> Option<AccountId> {
        match self.flow.selected_account() {
            Some(Account::LocalUser(id)) => Some(id),
            _ => None,
        }
    }
    /// Whether the broker accepts a password, so the field collects input.
    fn password_available(&self) -> bool {
        #[cfg(test)]
        if self.form_in_test {
            return self.local_account().is_some();
        }
        self.local_account()
            .is_some_and(|id| self.broker.method_available(id, AuthMethod::Password))
    }
    /// Whether the broker accepts the recovery key of this account.
    fn recovery_available(&self) -> bool {
        self.local_account()
            .is_some_and(|id| self.broker.method_available(id, AuthMethod::RecoveryMethod))
    }
    /// The password form for an account that the service can check.
    fn sign_in_form(&self) -> bool {
        self.page == Page::Auth && self.password_available()
    }
    /// Index of the button that sends the password.
    fn submit_index(&self) -> usize {
        1 + usize::from(self.sign_in_form())
    }
    /// The password stays visible only while its field or the eye has the focus.
    pub(crate) fn hide_password_unless(&mut self, keep: bool) {
        self.revealed &= keep;
    }
    /// Whether control `index` shows the password, and does so now.
    pub(crate) fn reveals(&self, index: usize) -> Option<bool> {
        (self.sign_in_form() && index == 1).then_some(self.revealed)
    }
    /// Why the password is asked.
    fn reason(&self) -> &'static str {
        if self.flow.context().purpose() == AuthPurpose::Unlock {
            return UI.locked;
        }
        match self.last_open {
            None => UI.device_started,
            Some(id) if Some(id) == self.local_account() => UI.signed_out,
            Some(_) => UI.not_signed_in,
        }
    }
    /// Control action of the text field at `index`, if it is one.
    fn field_action(&self, index: usize) -> Option<u8> {
        match (self.page, index) {
            (Page::Search, 0) => Some(14),
            (Page::Settings, 0) => Some(64),
            (Page::Auth, 0)
                if !self.ended() && self.flow.selected_account() != Some(Account::VmGuest) =>
            {
                Some(23)
            }
            (Page::ProfileName, 0) => Some(24),
            (Page::Password | Page::ResetPassword, 0) => Some(25),
            (Page::Password | Page::ResetPassword, 1) => Some(26),
            (Page::RecoveryCopy | Page::ResetKey, 0..GROUPS) => Some(GROUP + index as u8),
            _ => None,
        }
    }
    /// False for the field and its button while a request runs and after the
    /// flow ended. While the service makes the person wait, only the button is.
    pub fn enabled(&self, index: usize) -> bool {
        match self.page {
            Page::RecoveryKey if index == 0 || index == 2 => {
                return self.recovery == Recovery::Shown && !self.extending;
            }
            Page::RecoveryCopy if index < GROUPS => return self.recovery == Recovery::Shown,
            Page::RecoveryCopy if index == GROUPS || index == GROUPS + 1 => {
                return self.recovery == Recovery::Shown && !self.extending;
            }
            Page::ResetKey if index <= GROUPS => {
                return self.flow.phase() == Phase::CredentialEntry
                    && (index < GROUPS || self.flow.retry_policy().is_none());
            }
            _ => {}
        }
        let submit = self.submit_index();
        self.page != Page::Auth
            || self.ended()
            || index > submit
            || !(matches!(
                self.flow.phase(),
                Phase::Authenticating | Phase::SessionStarting | Phase::Unavailable
            ) || index == submit && self.flow.retry_policy().is_some())
    }
    /// What the pointer shows on a page of the shell.
    pub(crate) fn pointer_role(
        &self,
        (x, y): (u32, u32),
        width: u32,
        height: u32,
        scale: u32,
    ) -> cursor::Role {
        let over = |r: Rect| r.contains(x as i32, y as i32);
        if self.page == Page::Unlocking {
            return cursor::Role::Busy;
        }
        // Restart and Shut down still work during this wait.
        if self.page == Page::Auth
            && matches!(
                self.flow.phase(),
                Phase::Authenticating | Phase::SessionStarting
            )
        {
            return cursor::Role::BackgroundProgress;
        }
        let board = self.keyboard(width, height, scale);
        if board.is_none_or(|board| !over(board.bounds()))
            && self
                .controls(width, height, scale)
                .iter()
                .enumerate()
                .any(|(index, control)| {
                    control.as_ref().is_some_and(|c| over(c.bounds))
                        && self.field(index).is_some()
                        && self.enabled(index)
                })
        {
            return cursor::Role::Text;
        }
        cursor::Role::Default
    }
    /// Sign-in is over until a restart, so the page offers only that.
    pub(crate) fn ended(&self) -> bool {
        self.page == Page::Auth && self.flow.phase() == Phase::Unavailable
    }
    /// Whether the notice is the lockout time, which changes every second.
    pub(crate) fn counting_down(&self) -> bool {
        self.countdown && !self.stop_notice()
    }
    /// Whether the notice answers a button and stays long enough to read: why the
    /// computer stays on, or why a forgotten password cannot be replaced here.
    fn stop_notice(&self) -> bool {
        [
            UI.forgot_not_yet,
            UI.storage_busy,
            UI.storage_not_ready,
            UI.storage_unconfirmed,
            UI.app_stop_timeout,
            UI.app_stop_locked,
        ]
        .contains(&self.notice.as_str())
    }
    /// Text-field semantics of control `index`.
    pub fn field(&self, index: usize) -> Option<Field<'_>> {
        Some(match self.field_action(index)? {
            14 | 64 => Field::Text(self.query()),
            24 => Field::Text(self.name.as_str()),
            group @ GROUP..=GROUP_END => {
                // On the screen, but never to a screen reader without a request.
                Field::Secure {
                    filled: self.recovery_copy[usize::from(group - GROUP)].len > 0,
                }
            }
            action => Field::Secure {
                filled: self.secret_len(action) > 0,
            },
        })
    }
    fn secret_len(&self, action: u8) -> usize {
        match action {
            23 => self.flow.password_len(),
            25 => self.secret.len,
            26 => self.confirm.len,
            _ => 0,
        }
    }
    /// Panel title of the current page (not drawn on the lock page).
    pub fn heading(&self) -> &str {
        match self.page {
            Page::Users => UI.select_user,
            Page::Auth if self.sign_in_form() => self.account_name(),
            Page::Auth => UI.sign_in,
            Page::Unlocking => UI.open_desktop,
            Page::Search => UI.search_actions,
            Page::Settings => self.settings.heading(self.query()),
            Page::Session => UI.session,
            Page::Capability => UI.files_access,
            Page::Question => match self.asked() {
                Some(Ask::Recover) => UI.ask_recover,
                Some(Ask::Export) => UI.ask_export,
                _ => UI.ask_restore,
            },
            Page::Welcome => UI.welcome,
            Page::Language => UI.setup_language,
            Page::ProfileName => UI.profile_name,
            Page::Password => UI.password,
            Page::Storage => UI.setup_storage,
            Page::Summary => UI.summary,
            Page::RecoveryKey => UI.recovery_key,
            Page::RecoveryCopy | Page::ResetKey => UI.recovery_copy,
            Page::ResetPassword => UI.new_password,
            Page::Launcher => UI.menu,
            _ => UI.product,
        }
    }
    fn profiles(&self) -> impl Iterator<Item = &Profile> {
        self.accounts.iter().flatten()
    }
    fn account_name(&self) -> &str {
        self.profiles()
            .find(|p| Some(p.id) == self.local_account())
            .map_or(UI.local_profile, |p| p.name.as_str())
    }
    /// Panel subtitle of the current page.
    pub fn detail(&self) -> &str {
        match self.page {
            Page::Users => UI.pick_local_profile,
            Page::Auth if self.flow.selected_account() == Some(Account::VmGuest) => {
                UI.guest_no_keys
            }
            Page::Auth if self.ended() => "",
            Page::Auth if self.sign_in_form() => self.reason(),
            Page::Auth => UI.no_account_service,
            Page::Welcome => UI.create_here,
            Page::Language => UI.change_language_later,
            Page::ProfileName => UI.name_prompt,
            Page::Password => UI.choose_password_first,
            Page::ResetPassword => UI.reset_password_why,
            Page::ResetKey => UI.reset_key_why,
            Page::Storage => UI.no_vendor,
            Page::Summary => UI.verify_choices,
            Page::RecoveryKey => UI.recovery_key_why,
            Page::RecoveryCopy => UI.recovery_copy_why,
            Page::Unlocking => UI.desktop_ready,
            Page::Search => UI.search_detail,
            Page::Settings if self.settings.category() == 2 && self.query().is_empty() => {
                self.network_detail()
            }
            Page::Settings => self.settings.detail(
                self.query(),
                self.service
                    .as_ref()
                    .is_some_and(settings::Client::persistent),
            ),
            Page::Session => UI.public_session,
            Page::Capability => UI.permission_example,
            Page::Question => UI.ask_detail,
            Page::Launcher if self.quantum_retired => UI.quantum_failed,
            Page::Launcher => self
                .quantum
                .as_ref()
                .map_or(UI.launcher_hint, TextBuf::as_str),
            _ => "",
        }
    }
    /// Place of `lines()[line]` in `panel`.
    pub(crate) fn line_bounds(&self, line: usize, panel: Rect, scale: u32) -> Rect {
        if self.page == Page::Settings {
            return self
                .settings
                .text_bounds(panel, scale, self.settings_view())[1];
        }
        let s = scale as i32;
        let height = Font::new(Size::Body, Weight::Regular, scale == 2).height();
        let (x, y) = if self.sign_in_form() {
            (40, [152, 178, 330][line.min(2)])
        } else {
            (28, 120 + 34 * line as i32)
        };
        Rect::new(
            panel.x + x * s,
            panel.y + y * s,
            panel.width - 2 * x as u32 * scale,
            height,
        )
    }
    /// Place of the notice in `panel`.
    pub(crate) fn notice_bounds(&self, panel: Rect, scale: u32) -> Rect {
        let s = scale as i32;
        let form = self.sign_in_form();
        let size = if form { Size::Body } else { Size::Small };
        let height = Font::new(size, Weight::Regular, scale == 2).height();
        let (x, y) = if form {
            (40, 210 * s)
        } else {
            (28, panel.height as i32 - 22 * s)
        };
        Rect::new(
            panel.x + x * s,
            panel.y + y,
            panel.width - 2 * x as u32 * scale,
            height,
        )
    }
    /// Whether control `index` is the bounded search query field.
    pub fn is_search_field(&self, index: usize) -> bool {
        matches!(self.page, Page::Search | Page::Settings) && index == 0
    }
    /// Enter in the text field invokes the first result without moving focus.
    pub(crate) fn selected_result(&self, index: usize) -> bool {
        self.page == Page::Search && index == self.focus.max(1)
    }

    pub fn query(&self) -> &str {
        core::str::from_utf8(&self.query[..self.query_len]).unwrap_or("")
    }
    pub fn clock(&self) -> &str {
        core::str::from_utf8(&self.clock).unwrap_or("--:--")
    }
    pub fn date(&self) -> &str {
        core::str::from_utf8(&self.date).unwrap_or("")
    }
    pub(crate) fn orbit_date(&self) -> &str {
        self.orbit_date.as_str()
    }
    /// Display-only UTC from the existing qualified RTC reading. Never used
    /// for authentication freshness, certificate validity or rate limiting.
    pub fn set_clock(&mut self, unix: Option<i64>) -> bool {
        let unix = unix.filter(|t| (0..=253_402_300_799).contains(t));
        let mut text = *b"--:--";
        if let Some(time) = unix.filter(|t| *t >= 0) {
            let minutes = (time / 60) % 1440;
            let hour = (minutes / 60) as u8;
            let minute = (minutes % 60) as u8;
            text = [
                b'0' + hour / 10,
                b'0' + hour % 10,
                b':',
                b'0' + minute / 10,
                b'0' + minute % 10,
            ];
        }
        let mut date = *b"----------";
        if let Some(time) = unix {
            let mut days = time / 86400;
            let mut year = 1970u32;
            loop {
                let length = if leap(year) { 366 } else { 365 };
                if days < length {
                    break;
                }
                days -= length;
                year += 1;
            }
            let mut month = 1u32;
            for length in [
                31,
                if leap(year) { 29 } else { 28 },
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ] {
                if days < length {
                    break;
                }
                days -= length;
                month += 1;
            }
            let day = days as u32 + 1;
            date = [
                b'0' + (year / 1000) as u8,
                b'0' + (year / 100 % 10) as u8,
                b'0' + (year / 10 % 10) as u8,
                b'0' + (year % 10) as u8,
                b'-',
                b'0' + (month / 10) as u8,
                b'0' + (month % 10) as u8,
                b'-',
                b'0' + (day / 10) as u8,
                b'0' + (day % 10) as u8,
            ];
            if self.date != date {
                // Monday is index zero. The Unix epoch fell on a Thursday.
                let weekday = ((time / 86400 + 3) % 7) as usize;
                self.orbit_date.clear();
                let _ = write!(
                    self.orbit_date,
                    "{} {} {}",
                    word_at(UI.short_weekdays, weekday),
                    day,
                    word_at(UI.short_months, (month - 1) as usize)
                );
                self.lock_date.clear();
                let _ = write!(
                    self.lock_date,
                    "{}, {} {}",
                    word_at(UI.long_weekdays, weekday),
                    day,
                    word_at(UI.long_months, (month - 1) as usize)
                );
            }
        } else {
            self.lock_date.clear();
            self.orbit_date.clear();
        }
        let changed = self.clock != text || self.date != date || self.clock_valid != unix.is_some();
        self.clock = text;
        self.clock_valid = unix.is_some();
        self.date = date;
        self.unix = unix;
        changed
    }
    pub fn open(&mut self, page: Page) {
        let page = if self.installer.is_some() {
            Page::Installer
        } else {
            page
        };
        // A covered screen shows first use only while the machine has no account.
        let refused = onboarding(page)
            && !self.setup_preview
            && (!self.enrolment.available()
                || self.local_account().is_some()
                || self.held && !self.no_account());
        let page = match page {
            _ if refused || recovery(page) && self.recovery == Recovery::None => Page::Users,
            Page::ResetKey if !self.recovery_available() => Page::Users,
            Page::ResetPassword if self.flow.phase() != Phase::NewPassword => Page::Users,
            // These pages cover the whole session.
            Page::Lock
            | Page::Users
            | Page::Auth
            | Page::Unlocking
            | Page::Installer
            | Page::ResetKey
            | Page::ResetPassword => page,
            page if onboarding(page) => page,
            _ if self.held => Page::Lock,
            page => page,
        };
        // After the flow ended only a restart helps, so its page stays.
        let page = match page {
            Page::Lock | Page::Users | Page::ResetKey
                if self.flow.phase() == Phase::Unavailable =>
            {
                Page::Auth
            }
            page => page,
        };
        // Onboarding secrets survive only the forward steps that need them;
        // any other page change zeroizes them, and leaving onboarding also
        // drops the name, so nothing partial remains.
        if !matches!(page, Page::Storage | Page::Summary) {
            self.secret.clear();
            self.confirm.clear();
            self.summary.clear();
        }
        if !onboarding(page) {
            self.name.clear();
        }
        if !recovery(page) {
            if self.recovery != Recovery::None {
                self.enrolment.abandon();
            }
            self.recovery = Recovery::None;
            self.recovery_key.clear();
            self.recovery_copy.iter_mut().for_each(TextBuf::clear);
            self.wrong_copy = None;
            (self.time_asked, self.extending, self.extended) = (false, false, 0);
        }
        if page != self.page {
            self.activators |= self.held_keys;
        }
        // Without an answer of the user the question is only withdrawn.
        if page != Page::Question {
            if let Some(questions) = &mut self.questions {
                questions.withdraw();
            }
        }
        if page != Page::Settings {
            self.settings.undo = None;
            if let Some(Choice::Restore { previous, .. }) = &mut self.wanted {
                *previous = None;
            }
        }
        // A second Enter after refusal must not activate the guest row.
        if !refused || self.page != Page::Users {
            self.focus = 0;
        }
        let from = core::mem::replace(&mut self.page, page);
        if page == Page::Settings {
            self.settings.set_focus_visible(true);
        }
        self.cancel_pointer();
        self.keyboard = None;
        self.upper = false;
        self.revealed = false;
        if self.ended() {
            // Nothing may press Restart by accident; see `show_failure`.
            self.focus = 3;
        }
        if refused {
            self.notice.set(UI.setup_unavailable);
        } else if self.flow.phase() == Phase::Unavailable
            && matches!(page, Page::Users | Page::Auth)
        {
            // No account can be chosen any more, so the reason stays visible.
            self.notice.set(UI.sign_in_unavailable);
        } else if self.time_asked {
            self.notice.set(UI.recovery_time);
        } else {
            self.notice.clear();
        }
        // The wait belongs to the account and outlives leaving the page.
        self.countdown =
            matches!(page, Page::Auth | Page::ResetKey) && self.flow.retry_policy().is_some();
        if self.countdown {
            self.refresh_countdown();
        }
        self.clear_query();
        if page == Page::Users && !refused && !self.ended() {
            self.read_accounts(from == Page::Lock);
        }
    }

    fn clear_query(&mut self) {
        self.query.fill(0);
        self.query_len = 0;
        self.caret = 0;
    }
    pub(crate) fn app_stop_refused(&mut self) {
        if let Some(installer) = &mut self.installer {
            return installer.restart_refused();
        }
        // Escape on the session page uncovers the desktop.
        if !self.entry_page() {
            self.open(Page::Session);
        }
        self.stop_said = self.now_ms;
        self.asks = self.entry_page();
        self.notice.set(if self.entry_page() && !self.ended() {
            UI.app_stop_locked
        } else {
            UI.app_stop_timeout
        });
    }
    fn warns(&self) -> bool {
        (self.page == Page::Session || self.entry_page())
            && self.notice.as_str() == UI.storage_unconfirmed
    }
    /// Everything that was drawn is on the screen. On a black screen the time to read the
    /// warning starts again.
    pub(crate) fn warning_painted(&mut self, now: u64, visible: bool) {
        self.warned = (visible && self.warns()).then(|| self.warned.unwrap_or(now));
    }
    /// `state` is the kernel's: 1 every write was confirmed, 2 one was not and will not
    /// be, anything else a request still runs. After 2 a second request goes on, once the
    /// warning was visible for a second, so that a double click does not skip it.
    pub(crate) fn storage_allows_stop(&mut self, state: u64) -> bool {
        if !self.warns() {
            self.warned = None;
        }
        let known = self
            .warned
            .is_some_and(|since| self.service_now.saturating_sub(since) >= MONOTONIC_HZ);
        let refusal = match state {
            1 => None,
            2 if known => None,
            2 => Some(UI.storage_unconfirmed),
            _ if self.entry_page() => Some(UI.storage_busy),
            _ => Some(UI.storage_not_ready),
        };
        if let Some(text) = refusal {
            // On these pages the focus stays on the action that the user chose.
            if self.page != Page::Session && !self.entry_page() {
                self.open(Page::Session);
            }
            self.stop_said = self.now_ms;
            self.notice.set(text);
            return false;
        }
        if (self.page == Page::Session || self.entry_page()) && self.stop_notice() {
            self.notice.clear();
        }
        self.asks = false;
        true
    }
    /// A new display does not know whether the session is open. It shows only pages that
    /// cover the session, whatever the user does, until init says so.
    pub fn hold(&mut self) {
        self.held = true;
        self.open(Page::Lock);
    }
    /// Init opens the session. Later messages change nothing: a lock of the user stays.
    /// Where a sign-in exists, the person still signs in.
    pub fn release(&mut self) -> bool {
        let held = core::mem::take(&mut self.held);
        if held
            && self.broker.guest_allowed()
            && self.profiles().next().is_none()
            && self.local_account().is_none()
        {
            self.open(Page::Desktop);
        }
        held
    }
    pub fn lock(&mut self) {
        self.broker.lock();
        let _ = self.flow.lock();
        self.open(Page::Lock);
    }
    /// Leaves the account. A request that still runs, or an open session, is
    /// also closed at the service.
    fn withdraw(&mut self) {
        if self.flow.pending_request().is_some()
            || matches!(
                self.flow.identity(),
                Some(SessionIdentity::Authenticated(_))
            )
        {
            self.broker.lock();
        }
        let _ = self.flow.cancel();
    }
    /// Uncovers the desktop once the compositor has complete app frames: the
    /// guest fixture directly, a local account only when its session is open.
    pub fn finish_unlock(&mut self) -> bool {
        if self.page != Page::Unlocking || self.held {
            return false;
        }
        if self.local_account().is_some() {
            if self.flow.phase() != Phase::Desktop {
                return false;
            }
        } else if !self.broker.guest_allowed() || self.flow.activate_guest().is_err() {
            self.open(Page::Lock);
            return false;
        }
        self.last_open = self.local_account().or(self.last_open);
        self.open(Page::Desktop);
        true
    }
    /// Delivers the trusted adapter's reply to the pending sign-in. Returns
    /// whether the shell changed; a stale reply is ignored.
    pub fn broker_reply(&mut self, reply: BrokerReply) -> bool {
        let mut result = self.flow.apply_reply_at(reply, self.now_ms);
        if result.is_ok() && self.flow.phase() == Phase::SessionStarting {
            // A ticket runs out, so it is used in the turn it arrives.
            result = self.flow.activate_at(&mut self.broker, self.now_ms);
        }
        if result == Err(FlowError::StaleReply) {
            return false;
        }
        if self.flow.phase() == Phase::NewPassword {
            // This also erases the typed recovery key.
            self.open(Page::ResetPassword);
            if result == Err(FlowError::Auth(AuthFailure::TrialStart)) {
                self.notice.set(UI.password_after_restart);
            }
            return true;
        }
        match result {
            Ok(()) => {
                if self.page != Page::Unlocking {
                    self.open(Page::Unlocking);
                }
                true
            }
            Err(error) => {
                if matches!(self.page, Page::Unlocking | Page::ResetPassword) {
                    let _ = self.password_entry();
                    self.open(Page::Auth);
                }
                self.show_failure(error);
                true
            }
        }
    }
    /// Boot-monotonic time from the trusted adapter. Drives the UI timeout and
    /// the lockout countdown only; the service enforces its own clock.
    pub fn advance_time(&mut self, now_ms: u64) -> bool {
        let result = self.flow.advance_time(now_ms);
        // A timeout consumes the new instant. A backwards tick does not.
        if result != Err(FlowError::InvalidTime) {
            self.now_ms = now_ms;
        }
        if let Err(error) = result {
            if matches!(self.page, Page::Unlocking | Page::ResetPassword) {
                let _ = self.password_entry();
                self.open(Page::Auth);
            }
            if onboarding(self.page) {
                // The ten minutes of first use cannot be counted with this clock.
                self.open(Page::Users);
            }
            self.show_failure(error);
            return true;
        }
        if matches!(self.listing, Listing::Reading { until, .. } if self.now_ms >= until) {
            self.accounts_unread();
            return true;
        }
        if self.recovery != Recovery::None && self.now_ms >= self.recovery_until {
            return self.enrolment_failed(EnrolFailure::Rejected);
        }
        if self.recovery == Recovery::Shown
            && !self.time_asked
            && self.extended < self.enrolment.extensions()
            && self.now_ms.saturating_add(ASK_MS) >= self.copy_until
        {
            self.time_asked = true;
            self.notice.set(UI.recovery_time);
            // The button for it lies under the board.
            self.cancel_pointer();
            self.keyboard = None;
            return true;
        }
        // Called every turn, but the text changes once a second.
        let before = (self.notice.bytes, self.notice.len);
        if self.keyboard.is_some() {
            self.board_at = Some(self.now_ms);
        }
        // A person who pressed a button reads the answer first.
        let reading = self.stop_notice()
            && self.now_ms.saturating_sub(self.stop_said) < STOP_NOTICE_MS
            && self.flow.retry_policy().is_some();
        if self.countdown && !reading {
            self.refresh_countdown();
        }
        before != (self.notice.bytes, self.notice.len)
    }
    fn submit(&mut self) {
        self.revealed = false;
        match self.flow.submit_at(&mut self.broker, self.now_ms) {
            Ok(_) => self.notice.set(UI.checking),
            Err(error) => self.show_failure(error),
        }
    }
    /// Back from the recovery key to the password of the same account.
    fn password_entry(&mut self) -> Result<(), FlowError> {
        if self.flow.phase() == Phase::CredentialEntry
            && self.flow.method() == AuthMethod::RecoveryMethod
        {
            self.flow.select_method(AuthMethod::Password)?;
        }
        Ok(())
    }
    /// The person forgot the password. Only the recovery environment accepts the
    /// recovery key (ADR-O2-RECOVERY-20261210, item 5).
    fn reset(&mut self) {
        if !self.recovery_available() {
            self.stop_said = self.now_ms;
            return self.notice.set(UI.forgot_not_yet);
        }
        if self.flow.pending_request().is_some() {
            self.broker.lock();
        }
        if self.flow.select_method(AuthMethod::RecoveryMethod).is_ok() {
            self.open(Page::ResetKey);
        }
    }
    fn send_key(&mut self) {
        if let Some(short) = self.recovery_copy.iter().position(|group| group.len < 4) {
            self.focus = short;
            self.notice.set(UI.reset_key_short);
            return;
        }
        self.flow.clear_password();
        let mut result = Ok(());
        for byte in self.recovery_copy.iter().flat_map(TextBuf::as_bytes) {
            result = result.and(self.flow.push_secret_byte(*byte));
        }
        match result.and_then(|()| self.flow.submit_at(&mut self.broker, self.now_ms)) {
            Ok(_) => self.notice.set(UI.checking),
            Err(error) => self.show_failure(error),
        }
    }
    /// Sends the new password, or opens the session without one.
    fn renew(&mut self, change: bool) {
        let result = if change {
            self.flow
                .renew_at(&mut self.broker, self.secret.as_bytes(), self.now_ms)
        } else {
            self.flow
                .keep_password()
                .and_then(|()| self.flow.activate_at(&mut self.broker, self.now_ms))
        };
        // This also erases the password here.
        self.open(Page::Unlocking);
        if self.flow.phase() == Phase::NewPassword {
            self.open(Page::ResetPassword);
            self.notice.set(UI.password_after_restart);
        } else if let Err(error) = result {
            let _ = self.password_entry();
            self.open(Page::Auth);
            self.show_failure(error);
        }
    }
    fn show_failure(&mut self, error: FlowError) {
        if resets(self.page) && self.flow.phase() == Phase::Unavailable {
            self.open(Page::Auth);
        }
        self.countdown = false;
        // The service does not know that the screen gave up on its request.
        if matches!(
            error,
            FlowError::Auth(AuthFailure::TimedOut | AuthFailure::InvalidReply)
        ) || self.flow.phase() == Phase::Unavailable
        {
            self.broker.lock();
        }
        // The person can type the next attempt at once.
        if matches!(
            error,
            FlowError::Auth(
                AuthFailure::Denied
                    | AuthFailure::TimedOut
                    | AuthFailure::HardwareUnavailable
                    | AuthFailure::ChipLocked
                    | AuthFailure::DriveUnavailable
            )
        ) && matches!(self.page, Page::Auth | Page::ResetKey)
        {
            self.focus = 0;
        }
        let text = match error {
            FlowError::Auth(AuthFailure::TemporarilyLocked(_)) => {
                if self.page == Page::Auth {
                    self.focus = 0;
                }
                self.countdown = true;
                return self.refresh_countdown();
            }
            FlowError::Auth(failure @ (AuthFailure::Denied | AuthFailure::TimedOut)) => {
                if failure == AuthFailure::Denied && self.page == Page::ResetKey {
                    UI.reset_key_wrong
                } else if failure == AuthFailure::Denied {
                    UI.wrong_password
                } else {
                    UI.sign_in_timeout
                }
            }
            FlowError::Auth(AuthFailure::Cancelled) => "",
            FlowError::Auth(AuthFailure::HardwareUnavailable) => UI.sign_in_no_chip,
            FlowError::Auth(AuthFailure::HardwareRemoved) => UI.sign_in_chip_removed,
            FlowError::Auth(AuthFailure::ChipLocked) => UI.sign_in_chip_locked,
            FlowError::Auth(AuthFailure::StartChanged) => UI.sign_in_start_changed,
            FlowError::Auth(AuthFailure::RecordsDamaged) => UI.sign_in_damaged,
            FlowError::Auth(AuthFailure::DriveUnavailable) => UI.drive_silent,
            // A flow that ended accepts no new attempt, so it must not ask for one.
            FlowError::Auth(AuthFailure::ServiceFailure | AuthFailure::InvalidReply)
                if self.flow.phase() != Phase::Unavailable =>
            {
                UI.sign_in_failed
            }
            FlowError::EmptyPassword => UI.enter_password,
            FlowError::WrongPhase | FlowError::StaleReply => return,
            _ => UI.sign_in_unavailable,
        };
        if self.ended() {
            // Restart and Shut down replace the form, perhaps while a session is
            // still open. Nothing meant for the form may press them, so no control
            // has the focus: Tab and the arrows go to the first one.
            self.cancel_pointer();
            self.focus = 3;
        }
        self.notice.set(text);
    }
    fn refresh_countdown(&mut self) {
        self.notice.clear();
        match self.flow.retry_policy() {
            Some(policy) => {
                let seconds = policy
                    .retry_at_ms()
                    .saturating_sub(self.now_ms)
                    .div_ceil(1000);
                let _ = write!(
                    self.notice,
                    "{}{seconds}{}",
                    UI.retry_prefix, UI.retry_suffix
                );
            }
            None => {
                self.countdown = false;
                if matches!(self.page, Page::Auth | Page::ResetKey) {
                    self.notice.set(UI.sign_in_ready);
                }
            }
        }
    }
    fn next(&mut self) {
        match self.page {
            Page::Welcome => self.open(Page::Language),
            Page::Language => self.open(Page::ProfileName),
            Page::ProfileName if self.name.as_str().trim().is_empty() => {
                self.notice.set(UI.enter_profile_name)
            }
            Page::ProfileName => self.open(Page::Password),
            Page::Password | Page::ResetPassword if self.secret.len == 0 => {
                self.notice.set(UI.set_password)
            }
            Page::Password | Page::ResetPassword
                if self.secret.as_bytes() != self.confirm.as_bytes()
                    || !PASSWORD_BYTES.contains(&self.secret.len) =>
            {
                self.notice
                    .set(if self.secret.as_bytes() != self.confirm.as_bytes() {
                        UI.password_mismatch
                    } else {
                        UI.password_length
                    });
                self.secret.clear();
                self.confirm.clear();
                self.focus = 0;
            }
            Page::Password => self.open(Page::Storage),
            Page::ResetKey if self.enabled(GROUPS) => self.send_key(),
            Page::ResetPassword => self.renew(true),
            Page::Storage => {
                self.open(Page::Summary);
                self.summary.set(UI.profile_prefix);
                let _ = self.summary.write_str(self.name.as_str().trim());
            }
            Page::RecoveryKey if self.enabled(0) => self.open(Page::RecoveryCopy),
            Page::RecoveryCopy if self.enabled(GROUPS) => self.send_copy(),
            _ => {}
        }
    }
    fn back(&mut self) {
        if self.page == Page::ResetKey {
            if self.flow.pending_request().is_some() {
                self.broker.lock();
            }
            return match self.flow.select_method(AuthMethod::Password) {
                Ok(()) => self.open(Page::Auth),
                Err(_) => self.open(Page::Users),
            };
        }
        let page = match self.page {
            Page::Language => Page::Welcome,
            Page::ProfileName => Page::Language,
            Page::Password => Page::ProfileName,
            Page::Storage => Page::Password,
            Page::Summary => Page::Storage,
            Page::RecoveryCopy => Page::RecoveryKey,
            _ => Page::Users,
        };
        self.open(page);
        if self.recovery == Recovery::Checking {
            self.notice.set(UI.checking);
        }
    }
    /// Nothing is stored before the person has copied the recovery key.
    fn create(&mut self) {
        let name = self.name.as_str().trim();
        if self.page != Page::Summary
            || name.is_empty()
            || !PASSWORD_BYTES.contains(&self.secret.len)
            || self.secret.as_bytes() != self.confirm.as_bytes()
        {
            // Only reachable by opening Summary directly: start over.
            return self.open(Page::Welcome);
        }
        match self.enrolment.begin(name, self.secret.as_bytes()) {
            Ok(()) => {
                self.recovery = Recovery::Making;
                self.recovery_until = self.now_ms.saturating_add(ENROL_MS);
                // This also erases the password here.
                self.open(Page::RecoveryKey);
                self.notice.set(UI.recovery_making);
            }
            Err(failure) => {
                self.enrolment_failed(failure);
            }
        }
    }
    fn more_time(&mut self) {
        if !self.time_asked || self.extending || self.recovery != Recovery::Shown {
            return;
        }
        match self.enrolment.more_time() {
            Ok(()) => self.extending = true,
            Err(failure) => {
                self.enrolment_failed(failure);
            }
        }
    }
    fn send_copy(&mut self) {
        if let Some(short) = self.recovery_copy.iter().position(|group| group.len < 4) {
            self.wrong_group(short);
            return;
        }
        let mut copy = TextBuf::<{ GROUPS * 4 }>::new();
        for group in &self.recovery_copy {
            let _ = copy.write_str(group.as_str());
        }
        match self.enrolment.confirm(copy.as_bytes()) {
            Ok(()) => {
                self.recovery = Recovery::Checking;
                self.recovery_until = self.now_ms.saturating_add(ENROL_MS);
                self.notice.set(UI.checking);
            }
            Err(failure) => {
                self.enrolment_failed(failure);
            }
        }
    }
    fn wrong_group(&mut self, index: usize) {
        self.focus = index;
        self.wrong_copy = Some(index);
        self.notice.clear();
        let _ = write!(
            self.notice,
            "{}{}{}",
            UI.recovery_wrong_prefix,
            index + 1,
            UI.recovery_wrong_suffix
        );
    }
    /// Delivers an answer of the trusted enrolment adapter. Returns whether the
    /// shell changed; an answer that nobody waits for is ignored.
    pub fn enrolment_reply(&mut self, reply: EnrolReply<'_>) -> bool {
        match (self.recovery, reply) {
            (Recovery::Making, EnrolReply::Key(key)) => {
                let formed = key.len() == KEY_BYTES
                    && key.bytes().enumerate().all(|(at, byte)| {
                        if at % 5 == 4 {
                            byte == b'-'
                        } else {
                            recovery_symbol(byte) == Some(byte)
                        }
                    });
                if !formed {
                    return self.enrolment_failed(EnrolFailure::Rejected);
                }
                self.recovery = Recovery::Shown;
                self.copy_until = self.now_ms.saturating_add(COPY_MS);
                self.recovery_until = self.copy_until;
                self.recovery_key.set(key);
                self.notice.clear();
                true
            }
            (Recovery::Shown, EnrolReply::MoreTime) if self.extending => {
                (self.time_asked, self.extending) = (false, false);
                self.extended += 1;
                self.copy_until = self.now_ms.saturating_add(COPY_MS);
                self.recovery_until = self.copy_until;
                self.notice.set(UI.recovery_time_added);
                // The button that had the focus is gone.
                if self.field_action(self.focus).is_none() {
                    self.focus = 0;
                }
                true
            }
            (Recovery::Shown, EnrolReply::NoMoreTime) if self.extending => {
                (self.time_asked, self.extending) = (false, false);
                self.extended = self.enrolment.extensions();
                self.notice.clear();
                if self.field_action(self.focus).is_none() {
                    self.focus = 0;
                }
                true
            }
            (Recovery::Checking, EnrolReply::Created(id)) => {
                self.recovery = Recovery::None;
                // The list of the service names it from now on.
                self.accounts = [const { None }; MAX_LISTED_PROFILES];
                self.accounts[0] = Some(Profile::new(id, self.name.as_str().trim()));
                // The new profile signs in through the broker like any other.
                let selected = self.flow.select_account(Account::LocalUser(id)).is_ok();
                self.open(if selected { Page::Auth } else { Page::Users });
                self.notice.set(UI.profile_created);
                true
            }
            (Recovery::Checking, EnrolReply::Failed(EnrolFailure::Group(group @ 1..=8))) => {
                self.recovery = Recovery::Shown;
                // The answer may come after the last minute; the question still fits then.
                if self.extended < self.enrolment.extensions() {
                    self.copy_until = self.copy_until.max(self.now_ms.saturating_add(ASK_MS));
                }
                self.recovery_until = self.copy_until;
                if self.page != Page::RecoveryCopy {
                    self.open(Page::RecoveryCopy);
                }
                self.wrong_group(usize::from(group) - 1);
                true
            }
            (Recovery::None, _)
            | (
                _,
                EnrolReply::Key(_)
                | EnrolReply::Created(_)
                | EnrolReply::MoreTime
                | EnrolReply::NoMoreTime,
            )
            | (Recovery::Shown, EnrolReply::Failed(EnrolFailure::Group(_))) => false,
            (_, EnrolReply::Failed(failure)) => self.enrolment_failed(failure),
        }
    }
    fn enrolment_failed(&mut self, failure: EnrolFailure) -> bool {
        // This also erases the password that was not sent.
        if recovery(self.page) || self.page == Page::Summary {
            self.open(Page::Users);
        }
        self.notice.set(match failure {
            EnrolFailure::Unavailable => UI.setup_unavailable,
            EnrolFailure::TrialStart => UI.setup_after_restart,
            EnrolFailure::NoChip => UI.setup_no_chip,
            EnrolFailure::StartChanged => UI.setup_start_changed,
            EnrolFailure::ChipLocked => UI.sign_in_chip_locked,
            EnrolFailure::DriveUnavailable => UI.drive_silent,
            EnrolFailure::Rejected | EnrolFailure::Group(_) => UI.setup_failed,
        });
        true
    }
    /// Whether the person needs time to copy the recovery key.
    pub(crate) fn copies_recovery_key(&self) -> bool {
        self.recovery != Recovery::None
    }
    /// Rows above Back. Without a list these are the guest and the listed
    /// profiles, or the unlinked placeholder and the new profile action.
    fn user_rows(&self) -> usize {
        let listed = self.profiles().count();
        match self.listing {
            Listing::Fixed if listed == 0 => 3,
            Listing::Fixed => 1 + listed,
            Listing::Reading { .. } => 0,
            Listing::Read if listed == 0 => usize::from(self.enrolment.available()),
            Listing::Read => listed,
            Listing::Unread => 1,
        }
    }
    fn users_back_y(&self) -> i32 {
        // Leave an extra gap before Back when fewer than three profiles are present.
        (128 + 56 * self.user_rows() as i32).min(336)
    }
    /// The service said that none exists. Not read is not none.
    fn no_account(&self) -> bool {
        self.listing == Listing::Read && self.accounts.iter().all(Option::is_none)
    }
    /// Asks the service who has an account here.
    fn read_accounts(&mut self, first_use: bool) {
        self.listing = match self.broker.list_accounts() {
            Ok(()) => {
                self.notice.set(UI.checking);
                Listing::Reading {
                    until: self.now_ms.saturating_add(LIST_MS),
                    first_use,
                }
            }
            Err(AuthFailure::Unavailable) if self.listing == Listing::Fixed => return,
            Err(_) => return self.accounts_unread(),
        };
        self.accounts = [const { None }; MAX_LISTED_PROFILES];
    }
    fn accounts_unread(&mut self) {
        self.accounts = [const { None }; MAX_LISTED_PROFILES];
        self.listing = Listing::Unread;
        if self.page == Page::Users {
            self.notice.set(UI.accounts_unread);
        }
    }
    /// Delivers the answer to `list_accounts`: every account, or `None` when
    /// the list could not be read. Returns whether the shell changed; an answer
    /// that nobody waits for is ignored.
    pub fn accounts_reply(&mut self, list: Option<&[ListedAccount<'_>]>) -> bool {
        let Listing::Reading { first_use, .. } = self.listing else {
            return false;
        };
        let Some(list) = list else {
            self.accounts_unread();
            return true;
        };
        self.listing = Listing::Read;
        if self.page == Page::Users && self.notice.as_str() == UI.checking {
            self.notice.clear();
        }
        for account in list {
            if let Some(policy) = account.retry {
                let _ = self.flow.remember_retry(account.id, policy);
            }
        }
        self.accounts = core::array::from_fn(|i| list.get(i).map(|a| Profile::new(a.id, a.name)));
        if self.page == Page::Users && list.is_empty() {
            if !self.enrolment.available() {
                self.notice.set(UI.setup_unavailable);
            } else if first_use {
                self.open(Page::Welcome);
            }
        }
        true
    }
    pub(crate) fn entry_page(&self) -> bool {
        matches!(self.page, Page::Lock | Page::Users | Page::Auth)
    }
    /// Nobody, or somebody else, may be there after this page.
    pub(crate) fn signs_in(&self) -> bool {
        self.entry_page() || self.page == Page::Unlocking || resets(self.page)
    }
    fn lock_font(width: u32, height: u32, scale: u32) -> Font {
        let w = width / scale;
        let em = if height / scale <= 540 {
            64 * scale
        } else if w <= 850 {
            (width * 16 / 100).clamp(80 * scale, 128 * scale)
        } else {
            ((width * 116 + 500) / 1000)
                .min(height / 5)
                .clamp(72 * scale, 192 * scale)
        };
        Font::clock(em)
    }

    pub fn panel(&self, width: u32, height: u32, scale: u32) -> Rect {
        if let Some(installer) = &self.installer {
            return install::render::view(installer, width, height, scale)
                .map_or(Rect::new(0, 0, width, height), |view| view.panel().0);
        }
        if self.entry_page() {
            let (w, h) = (width / scale, height / scale);
            let inset = (38 * w).clamp(20_000, 72_000)
                + if w <= 850 {
                    30 * w
                } else {
                    (70 * w).min(144_000)
                };
            let left = (inset + 500) / 1000;
            let x = ((left - 12) * scale) as i32;
            // Bound minute and focus damage to the widest clock plus its insets.
            // A distinct width forces a new background on leaving the entry pages.
            let entry_width = 544 * scale;
            if self.page != Page::Lock {
                // Keep the entire decision and the refusal text inside the cover
                // even at the minimum 500 logical pixels of height.
                let panel_height = match self.page {
                    Page::Users => self.users_back_y() as u32 + 72,
                    Page::Auth if self.flow.selected_account() == Some(Account::VmGuest) => 304,
                    Page::Auth if self.ended() || self.sign_in_form() => 424,
                    _ => 408,
                } * scale;
                let mut y = ((height - panel_height) / 2) as i32;
                if let Some(board) = self.keyboard(width, height, scale) {
                    // The button of the form stays 8 above the board. On a low
                    // screen the portrait goes behind the band at the top.
                    y = y.min(board.bounds().y - 316 * scale as i32);
                }
                return Rect::new(x, y, entry_width, panel_height);
            }
            let block = Self::lock_font(width, height, scale).height()
                + if h <= 540 { 147 } else { 185 } * scale;
            let lift = if w >= 1000 && h >= 640 {
                height * 15 / 1000
            } else {
                0
            };
            // Include the clock overhang and focus outline in minute damage.
            return Rect::new(
                x,
                ((height - block) / 2 - lift - 8 * scale) as i32,
                entry_width,
                block + 32 * scale,
            );
        }
        if self.page == Page::Settings {
            let w = (width / scale).min(settings::WIDTH);
            let available = (height / scale).saturating_sub(44);
            let h = available.min(settings::HEIGHT);
            return Rect::new(
                ((width / scale - w) / 2 * scale) as i32,
                ((44 + (available - h) / 2) * scale) as i32,
                w * scale,
                h * scale,
            );
        }
        let limit = match self.page {
            Page::Launcher => 860,
            Page::Search => 480,
            _ => 568,
        };
        let w = (width / scale).saturating_sub(48).min(limit);
        let preferred_height = match self.page {
            Page::Settings => 368,
            Page::Unlocking | Page::Welcome => 320,
            Page::ProfileName => 352,
            Page::Language | Page::Storage => 384,
            Page::Password | Page::RecoveryCopy | Page::ResetKey | Page::ResetPassword => 360,
            Page::RecoveryKey => 360,
            Page::Summary => 416,
            Page::Session => 400,
            Page::Capability => 432,
            Page::Question => 360,
            Page::Search => 158 + 5 * 44 + 32,
            // Back row at 112 + 56 per slot + 16, 44 high, then the notice.
            Page::Launcher => {
                112 + 56 * (self.app_count + usize::from(self.quantum.is_some())) as u32
                    + 16
                    + 44
                    + 52
            }
            _ => 476,
        };
        let height = self
            .keyboard(width, height, scale)
            .map_or(height, |board| board.bounds().y as u32);
        if asks_text(self.page) && self.keyboard.is_some() {
            // The fields and the notice, between the band at the top and the board.
            let h = 240 * scale;
            return Rect::new(
                ((width / scale - w) / 2 * scale) as i32,
                ((44 * scale + height - h) / 2) as i32,
                w * scale,
                h,
            );
        }
        let margin = if self.keyboard.is_some() { 96 } else { 112 };
        let h = (height / scale)
            .saturating_sub(margin)
            .min(preferred_height);
        Rect::new(
            ((width / scale - w) / 2 * scale) as i32,
            ((height / scale - h) / 2 * scale) as i32,
            w * scale,
            h * scale,
        )
    }
    /// The part of `panel` that is on the screen.
    pub(crate) fn visible_panel(&self, panel: Rect) -> Rect {
        let above = (-panel.y).max(0);
        Rect::new(
            panel.x,
            panel.y + above,
            panel.width,
            panel.height - above as u32,
        )
    }
    // The board uses a 520 px results column and a 340 px preview. Collapse
    // to one column rather than clipping the preview or shrinking hit targets.
    fn menu_divider(p: Rect, scale: u32) -> Option<u32> {
        (p.width >= 800 * scale).then_some(520 * scale)
    }

    pub(crate) fn menu_detail_bounds(&self, panel: Rect, scale: u32) -> Rect {
        let column = Self::menu_divider(panel, scale).unwrap_or(panel.width);
        Rect::new(
            panel.x + 24 * scale as i32,
            panel.y + 79 * scale as i32,
            column.saturating_sub(48 * scale),
            Font::new(Size::Body, Weight::Regular, scale == 2).height(),
        )
    }

    fn window_status(&self, index: usize) -> &'static str {
        if self.closed[index] {
            UI.closed
        } else if self.hidden[index] {
            UI.minimized
        } else {
            UI.switch_open
        }
    }

    pub fn controls(
        &self,
        width: u32,
        height: u32,
        scale: u32,
    ) -> [Option<Control<'_>>; settings::MAX_CONTROLS] {
        let p = self.panel(width, height, scale);
        if self.page == Page::Settings {
            return self
                .settings
                .controls(p, scale, self.settings_view())
                .map(|entry| {
                    entry.map(|entry| Control {
                        bounds: entry.bounds,
                        label: entry.label,
                        icon: entry.icon,
                        action: entry.target.action(),
                    })
                });
        }
        let s = scale as i32;
        let mut out = [None; settings::MAX_CONTROLS];
        let mut add = |index: usize, y: i32, label, icon, action| {
            out[index] = Some(Control {
                bounds: if self.entry_page() {
                    Rect::new(p.x + 12 * s, p.y + y * s, 384 * scale, 44 * scale)
                } else {
                    Rect::new(p.x + 28 * s, p.y + y * s, p.width - 56 * scale, 44 * scale)
                },
                label,
                icon,
                action,
            });
        };
        match self.page {
            Page::Lock => {
                let font = Font::new(Size::Body, Weight::Semibold, scale == 2);
                out[0] = Some(Control {
                    bounds: Rect::new(
                        p.x + 12 * s,
                        p.y + p.height as i32 - 68 * s,
                        (font.measure(UI.sign_in) + 65 * scale).max(112 * scale),
                        44 * scale,
                    ),
                    label: UI.sign_in,
                    icon: Icon::ChevronRight,
                    action: 1,
                });
            }
            Page::Users => {
                let mut first = 0;
                match self.listing {
                    Listing::Fixed => {
                        add(0, 112, UI.guest_entry, Icon::User, 2);
                        first = 1;
                        if self.profiles().next().is_none() {
                            // Kept at index 1: the native session route (K) reaches the
                            // unavailable personal sign-in with Tab, Enter.
                            add(1, 168, UI.no_linked_user, Icon::User, 3);
                            add(2, 224, UI.new_profile, Icon::Add, 15);
                        }
                    }
                    Listing::Unread => add(0, 112, UI.read_again, Icon::Refresh, 35),
                    Listing::Read
                        if self.profiles().next().is_none() && self.enrolment.available() =>
                    {
                        add(0, 112, UI.new_profile, Icon::Add, 15);
                    }
                    _ => {}
                }
                for (i, profile) in self.profiles().enumerate() {
                    add(
                        first + i,
                        112 + 56 * (first + i) as i32,
                        profile.name.as_str(),
                        Icon::User,
                        30 + i as u8,
                    );
                }
                add(
                    self.user_rows(),
                    self.users_back_y(),
                    UI.back_to_lock,
                    Icon::ChevronLeft,
                    4,
                );
            }
            Page::Auth if self.sign_in_form() => {
                add(0, 100, UI.password, Icon::Key, 23);
                add(1, 102, UI.show_password, Icon::Lock, 33);
                add(2, 264, UI.unlock, Icon::Lock, 22);
                // The board lies over the last row.
                if self.keyboard.is_none() {
                    add(3, 320, UI.on_screen_keyboard, Icon::Key, 34);
                    add(4, 320, UI.another_user, Icon::User, 1);
                    add(5, 368, UI.forgot_password, Icon::Key, 36);
                }
                let body = Font::new(Size::Body, Weight::Regular, scale == 2);
                for (index, x, width, height) in [
                    // The eye lies in the box of the field, but not in its target.
                    (0, 0, 336 * scale, 44),
                    (1, 338 * s, 44 * scale, 40),
                    (3, 0, 192 * scale, 40),
                    (4, 200 * s, body.measure(UI.another_user) + 48 * scale, 40),
                    (5, 0, body.measure(UI.forgot_password) + 36 * scale, 40),
                ] {
                    if let Some(control) = &mut out[index] {
                        control.bounds.x += x;
                        control.bounds.width = width;
                        control.bounds.height = height * scale;
                    }
                }
            }
            Page::Auth => {
                if self.ended() {
                    // Between the places of the field and of its button.
                    add(0, 152, UI.restart, Icon::Refresh, 13);
                    add(1, 208, UI.shutdown, Icon::Power, 12);
                } else if self.flow.selected_account() == Some(Account::VmGuest) {
                    add(0, 168, UI.open_guest, Icon::ChevronRight, 5);
                    add(1, 232, UI.switch_user, Icon::User, 1);
                } else {
                    // Enter in the field submits; rows 2 and 3 stay on this
                    // page, which the native session route relies on.
                    add(0, 112, UI.password, Icon::Key, 23);
                    add(1, 168, UI.sign_in, Icon::ChevronRight, 22);
                    add(2, 224, UI.fingerprint_missing, Icon::Fingerprint, 7);
                    add(3, 280, UI.fido_missing, Icon::Key, 8);
                    add(4, 336, UI.switch_user, Icon::ChevronLeft, 1);
                }
            }
            Page::Welcome => {
                add(0, 112, UI.setup_next, Icon::ChevronRight, 16);
                add(1, 168, UI.editor_back, Icon::ChevronLeft, 17);
                add(2, 224, UI.editor_cancel, Icon::Close, 18);
            }
            Page::Language | Page::Storage => {
                add(0, 200, UI.setup_next, Icon::ChevronRight, 16);
                add(1, 256, UI.editor_back, Icon::ChevronLeft, 17);
                add(2, 312, UI.editor_cancel, Icon::Close, 18);
            }
            Page::ProfileName => {
                add(0, 112, UI.profile_name, Icon::User, 24);
                add(1, 168, UI.setup_next, Icon::ChevronRight, 16);
                add(2, 168, UI.on_screen_keyboard, Icon::Key, 34);
                add(3, 224, UI.editor_back, Icon::ChevronLeft, 17);
                add(4, 280, UI.editor_cancel, Icon::Close, 18);
                halve(&mut out, 1, scale);
            }
            Page::Password => {
                add(0, 112, UI.password, Icon::Key, 25);
                add(1, 168, UI.confirm_password, Icon::Key, 26);
                add(2, 224, UI.setup_next, Icon::ChevronRight, 16);
                add(3, 224, UI.on_screen_keyboard, Icon::Key, 34);
                add(4, 280, UI.editor_back, Icon::ChevronLeft, 17);
                add(5, 280, UI.editor_cancel, Icon::Close, 18);
                halve(&mut out, 2, scale);
                halve(&mut out, 4, scale);
            }
            Page::Summary => {
                add(0, 232, UI.create_profile, Icon::Check, 19);
                add(1, 288, UI.editor_back, Icon::ChevronLeft, 17);
                add(2, 344, UI.editor_cancel, Icon::Close, 18);
            }
            Page::RecoveryKey => {
                add(0, 232, UI.setup_next, Icon::ChevronRight, 16);
                add(1, 288, UI.editor_cancel, Icon::Close, 18);
                if self.time_asked {
                    add(2, 288, UI.more_time, Icon::Add, 38);
                    halve(&mut out, 1, scale);
                }
            }
            Page::ResetPassword => {
                add(0, 112, UI.new_password, Icon::Key, 25);
                add(1, 168, UI.confirm_password, Icon::Key, 26);
                add(2, 224, UI.sign_in, Icon::ChevronRight, 16);
                add(3, 224, UI.on_screen_keyboard, Icon::Key, 34);
                add(4, 280, UI.keep_password, Icon::ChevronRight, 37);
                add(5, 280, UI.editor_cancel, Icon::Close, 18);
                halve(&mut out, 2, scale);
                halve(&mut out, 4, scale);
            }
            Page::RecoveryCopy | Page::ResetKey => {
                add(GROUPS, 224, UI.setup_next, Icon::ChevronRight, 16);
                if self.page == Page::RecoveryCopy && self.time_asked {
                    add(GROUPS + 1, 224, UI.more_time, Icon::Add, 38);
                } else {
                    add(GROUPS + 1, 224, UI.on_screen_keyboard, Icon::Key, 34);
                }
                add(GROUPS + 2, 280, UI.editor_back, Icon::ChevronLeft, 17);
                add(GROUPS + 3, 280, UI.editor_cancel, Icon::Close, 18);
                halve(&mut out, GROUPS, scale);
                halve(&mut out, GROUPS + 2, scale);
                let step = (p.width - 48 * scale) / 4;
                for (at, label) in GROUP_LABELS.into_iter().enumerate() {
                    out[at] = Some(Control {
                        bounds: Rect::new(
                            p.x + 28 * s + (step * (at as u32 % 4)) as i32,
                            p.y + (112 + 52 * (at as i32 / 4)) * s,
                            step - 8 * scale,
                            44 * scale,
                        ),
                        label,
                        icon: Icon::Key,
                        action: GROUP + at as u8,
                    });
                }
            }
            Page::Search => {
                // Keep the first action and feedback above even the shortest keyboard tray.
                let (field, first) = if p.height >= 404 * scale {
                    (93, 158)
                } else {
                    (56, 110)
                };
                let inset = if p.width < 480 * scale { 12 } else { 32 } * scale;
                let row = |top: u32, h: u32| {
                    Rect::new(
                        p.x + inset as i32,
                        p.y + top as i32 * s,
                        p.width.saturating_sub(2 * inset),
                        h * scale,
                    )
                };
                out[0] = Some(Control {
                    bounds: row(field, 48),
                    label: UI.search_apps,
                    icon: Icon::Search,
                    action: 14,
                });
                for (i, (label, icon, action)) in self.results().into_iter().flatten().enumerate() {
                    let top = first + 44 * i as u32;
                    if top + 44 + 26 > p.height / scale {
                        break;
                    }
                    out[i + 1] = Some(Control {
                        bounds: row(top, 44),
                        label,
                        icon,
                        action,
                    });
                }
            }
            Page::Settings => {} // Returned above from the shared settings layout.
            Page::Session => {
                add(0, 96, UI.cover_preview, Icon::Lock, 4);
                add(1, 152, UI.switch_user, Icon::User, 1);
                add(2, 208, UI.settings, Icon::Settings, 11);
                add(3, 264, UI.shutdown, Icon::Power, 12);
                add(4, 320, UI.restart, Icon::Refresh, 13);
            }
            Page::Capability => {
                add(0, 296, UI.editor_cancel, Icon::Close, 0);
                add(1, 352, UI.broker_missing, Icon::Shield, 10);
            }
            Page::Question => {
                add(0, 232, UI.editor_cancel, Icon::Close, REFUSE);
                let allow = match self.asked() {
                    Some(Ask::Recover) => UI.ask_allow_recover,
                    Some(Ask::Export) => UI.ask_allow_export,
                    _ => UI.ask_allow_restore,
                };
                add(1, 288, allow, Icon::Check, ALLOW);
            }
            // It has its own controls, see `install`.
            Page::Installer => {}
            Page::Launcher => {
                let column = Self::menu_divider(p, scale).unwrap_or(p.width);
                let row_width = column.saturating_sub(24 * scale);
                let rows = self.app_count + usize::from(self.quantum.is_some());
                let gap = ((p.height / scale).saturating_sub(196) / rows as u32).clamp(24, 56);
                for (i, entry) in out.iter_mut().enumerate().take(self.app_count) {
                    if let Some(slot) = window_slot(i) {
                        *entry = Some(Control {
                            bounds: Rect::new(
                                p.x + 12 * s,
                                p.y + (112 + gap * i as u32) as i32 * s,
                                row_width,
                                gap.saturating_sub(4).clamp(24, 44) * scale,
                            ),
                            label: slot.label(),
                            icon: slot.icon,
                            action: 128 + i as u8,
                        });
                    }
                }
                if self.quantum.is_some() {
                    out[self.app_count] = Some(Control {
                        bounds: Rect::new(
                            p.x + 12 * s,
                            p.y + (112 + gap * self.app_count as u32) as i32 * s,
                            row_width,
                            gap.saturating_sub(4).clamp(24, 44) * scale,
                        ),
                        label: UI.quantum_run,
                        icon: Icon::Apps,
                        action: 136,
                    });
                }
                out[rows] = Some(Control {
                    bounds: Rect::new(
                        p.x + 12 * s,
                        p.y + (128 + gap * rows as u32) as i32 * s,
                        row_width,
                        44 * scale,
                    ),
                    label: UI.back_desktop,
                    icon: Icon::ChevronLeft,
                    action: 0,
                });
            }
            Page::Desktop | Page::Unlocking => {}
        }
        if asks_text(self.page) && self.keyboard.is_some() {
            // The board lies over the buttons. Its last key goes on.
            for (index, control) in out.iter_mut().enumerate() {
                control.take_if(|_| self.field_action(index).is_none());
            }
        }
        if let Some(first) = out.iter().position(Option::is_none) {
            for (entry, control) in out[first..]
                .iter_mut()
                .zip(self.power_controls(width, height, scale))
            {
                *entry = control;
            }
        }
        out
    }
    /// Restart and Shut down in the corner of every page before the desktop. The
    /// page of an ended sign-in has its own, and the board lies over this row.
    /// They stand above the row of the Orbit: a press meant for its power button,
    /// at the moment that the screen locks, must not stop the computer.
    fn power_controls(&self, width: u32, height: u32, scale: u32) -> [Option<Control<'static>>; 2] {
        if !self.entry_page() || self.ended() || self.keyboard.is_some() {
            return [None; 2];
        }
        let body = Font::new(Size::Body, Weight::Regular, scale == 2);
        let mut right = width - 24 * scale;
        let mut place = |label, icon, action| {
            let wide = body.measure(label) + 56 * scale;
            right -= wide;
            Some(Control {
                bounds: Rect::new(right as i32, (height - 84 * scale) as i32, wide, 44 * scale),
                label,
                icon,
                action,
            })
        };
        let shutdown = place(UI.shutdown, Icon::Power, 12);
        [place(UI.restart, Icon::Refresh, 13), shutdown]
    }
    fn results(&self) -> [Option<(&'static str, Icon, u8)>; 5] {
        let mut out = [None; 5];
        let mut at = 0;
        let q = self.query().as_bytes();
        let matches = |terms: &str| {
            terms
                .as_bytes()
                .windows(q.len())
                .any(|v| v.eq_ignore_ascii_case(q))
        };
        for (label, terms, icon, action) in [
            (
                UI.files,
                "files projects documents folders materiaal documenten bestanden projecten mappen nebula",
                Icon::Folder,
                20,
            ),
            (
                UI.calculator,
                "rekenmachine calculator rekenen",
                Icon::Apps,
                21,
            ),
            (
                UI.open_documents,
                "open files mijn materiaal document openen",
                Icon::Material,
                20,
            ),
            (
                UI.settings,
                "settings display storage instellingen beeld verbinding opslag",
                Icon::Settings,
                11,
            ),
            (
                UI.cover_screen,
                "cover screen vergrendelen afschermen lock",
                Icon::Lock,
                4,
            ),
        ] {
            if q.is_empty() || matches(terms) {
                out[at] = Some((label, icon, action));
                at += 1;
            }
        }
        // Keep the five default suggestions. Additional windows use the
        // launcher's manifest actions, independent of the filtered row.
        if !q.is_empty() {
            use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH};
            let alternate = if UI.language_tag == "en" {
                DUTCH
            } else {
                ENGLISH
            };
            let names = [
                alternate.photos,
                alternate.sheets,
                alternate.diagnostics,
                alternate.downloads,
            ];
            for (index, slot) in APP_SLOTS.iter().enumerate().take(self.app_count).skip(2) {
                if at == out.len() {
                    break;
                }
                if matches(slot.id)
                    || matches(slot.label())
                    || names.get(index - 2).is_some_and(|name| matches(name))
                {
                    out[at] = Some((slot.label(), slot.icon, 128 + index as u8));
                    at += 1;
                }
            }
            // Search opens the matching page. Only Settings can apply a change.
            for (row, target) in out[at..]
                .iter_mut()
                .zip(settings::navigation_targets(self.query()))
            {
                *row = Some((
                    target.label(self.settings.theme(), self.reduced_motion, self.pointer),
                    target.icon(),
                    target.action(),
                ));
            }
        }
        out
    }
    fn activate(&mut self, action: u8) -> Command {
        match action {
            0 => self.open(Page::Desktop),
            1 => {
                // A lock leads back to the account that was chosen.
                if self.page == Page::Lock
                    && self.flow.context().purpose() == AuthPurpose::Unlock
                    && self.flow.unlock().is_ok()
                {
                    self.open(Page::Auth);
                } else {
                    self.withdraw();
                    self.open(Page::Users);
                }
            }
            2 | 5 if !self.broker.guest_allowed() => {
                self.set_settings_notice(UI.method_unavailable);
            }
            2 | 3 => {
                let account = if action == 2 {
                    Account::VmGuest
                } else {
                    Account::LocalUser(AccountId::new(1).unwrap())
                };
                if self.flow.select_account(account).is_ok() {
                    self.open(Page::Auth);
                }
            }
            4 => self.lock(),
            5 => {
                if self.flow.begin_guest().is_ok() {
                    self.open(Page::Unlocking);
                }
            }
            7 | 8 => {
                self.flow.clear_password();
                self.set_settings_notice(UI.method_unavailable);
            }
            9 => {
                let on = !self.reduced_motion;
                let notice = if on {
                    UI.animations_off
                } else {
                    UI.theme_changed
                };
                self.change_setting(
                    self.settings.theme(),
                    on,
                    self.pointer,
                    self.settings.input,
                    self.settings.timers,
                    self.settings.language,
                    notice,
                );
            }
            10 => self.set_settings_notice(UI.service_missing),
            11 => self.open(Page::Settings),
            12 => return Command::Shutdown,
            13 => return Command::Restart,
            15 => self.open(Page::Welcome),
            16 => self.next(),
            17 => self.back(),
            18 if resets(self.page) => {
                self.withdraw();
                self.open(Page::Users);
            }
            18 => self.open(Page::Users),
            19 => self.create(),
            22 if self.enabled(self.submit_index()) => self.submit(),
            33 if self.enabled(1) => self.revealed ^= true,
            34 if self.sign_in_form() || asks_text(self.page) => {
                self.keyboard = Some(Layout::Abc);
                self.upper = false;
                self.focus = 0;
            }
            35 => self.read_accounts(false),
            36 => self.reset(),
            38 => self.more_time(),
            37 if self.page == Page::ResetPassword => self.renew(false),
            30..=32 => {
                let id = self.accounts[usize::from(action - 30)]
                    .as_ref()
                    .map(|p| p.id);
                if let Some(id) = id {
                    if self.flow.select_account(Account::LocalUser(id)).is_ok() {
                        self.open(Page::Auth);
                    }
                }
            }
            REFUSE | ALLOW => self.answer_question(action == ALLOW),
            64..=94 => return self.activate_setting(action),
            136 if self.page == Page::Launcher => {
                if self.quantum.is_some() {
                    if self.quantum_pending {
                        self.tell_quantum(Job::Busy);
                        return Command::None;
                    }
                    self.quantum_pending = true;
                    self.tell_quantum(Job::Running);
                    return Command::RunQuantum;
                }
            }
            128..=135 => return self.activate_window(usize::from(action - 128)),
            20 | 21 => return self.activate_window(usize::from(action - 20)),
            _ => {}
        }
        Command::None
    }
    pub(crate) fn minimized(&self, index: usize) -> bool {
        self.desktop_restore.as_ref().unwrap_or(&self.hidden)[index]
    }
    pub(crate) fn reveal(&mut self, index: usize) {
        // Explicit selection starts a new workspace arrangement.
        self.desktop_restore = None;
        self.hidden[index] = false;
    }
    fn toggle_desktop(&mut self) {
        if let Some(hidden) = self.desktop_restore.take() {
            // A window can exit while the desktop is showing.
            self.hidden = core::array::from_fn(|i| hidden[i] || self.closed[i]);
        } else {
            self.desktop_restore = Some(self.hidden);
            self.hidden.fill(true);
        }
    }
    fn activate_window(&mut self, index: usize) -> Command {
        if index >= self.app_count || window_slot(index).is_none() {
            self.set_settings_notice(UI.not_installed);
        } else if self.closed[index] {
            self.set_settings_notice(UI.closed);
        } else {
            self.reveal(index);
            self.open(Page::Desktop);
            return Command::Activate(index);
        }
        Command::None
    }
    fn activate_setting(&mut self, action: u8) -> Command {
        let Some(target) = SettingTarget::from_action(action) else {
            return Command::None;
        };
        if self.page == Page::Search {
            if !target.is_navigation() {
                return Command::None;
            }
            self.open(Page::Settings);
        }
        match target {
            SettingTarget::Search => {} // A pointer click focuses; Enter is handled by key().
            SettingTarget::Category(index) => {
                self.settings.select(index);
                self.clear_query();
                self.focus = settings::category_focus(index);
                self.set_settings_notice("");
            }
            SettingTarget::About => {
                self.settings.select(settings::CATEGORIES);
                self.clear_query();
                self.focus = settings::CATEGORIES + 1;
                self.set_settings_notice("");
            }
            SettingTarget::Theme => {
                self.change_setting(
                    self.settings.theme().next(),
                    self.reduced_motion,
                    self.pointer,
                    self.settings.input,
                    self.settings.timers,
                    self.settings.language,
                    UI.theme_changed,
                );
            }
            SettingTarget::Motion => return self.activate(9),
            SettingTarget::Reset | SettingTarget::UndoReset => self.restore_settings(),
            SettingTarget::PointerSize => {
                let size = match self.pointer.0 {
                    settings::PointerSize::Standard => settings::PointerSize::Large,
                    settings::PointerSize::Large => settings::PointerSize::ExtraLarge,
                    settings::PointerSize::ExtraLarge => settings::PointerSize::Standard,
                };
                let (theme, motion, keep) =
                    (self.settings.theme(), self.reduced_motion, self.pointer.1);
                self.change_setting(
                    theme,
                    motion,
                    (size, keep),
                    self.settings.input,
                    self.settings.timers,
                    self.settings.language,
                    UI.pointer_changed,
                );
            }
            SettingTarget::PrimaryButton => self.change_setting(
                self.settings.theme(),
                self.reduced_motion,
                self.pointer,
                settings::Input {
                    right_primary: !self.settings.input.right_primary,
                    ..self.settings.input
                },
                self.settings.timers,
                self.settings.language,
                UI.pointer_changed,
            ),
            SettingTarget::StickyKeys => self.change_setting(
                self.settings.theme(),
                self.reduced_motion,
                self.pointer,
                settings::Input {
                    sticky_keys: !self.settings.input.sticky_keys,
                    ..self.settings.input
                },
                self.settings.timers,
                self.settings.language,
                "",
            ),
            SettingTarget::BlankTimer | SettingTarget::LockTimer => {
                let timers = self.settings.timers;
                self.change_setting(
                    self.settings.theme(),
                    self.reduced_motion,
                    self.pointer,
                    self.settings.input,
                    if target == SettingTarget::BlankTimer {
                        timers.next_blank()
                    } else {
                        timers.next_lock()
                    },
                    self.settings.language,
                    UI.temporary,
                );
            }
            SettingTarget::Language => self.change_setting(
                self.settings.theme(),
                self.reduced_motion,
                self.pointer,
                self.settings.input,
                self.settings.timers,
                settings::Language::from_code(labels::next_language()).unwrap_or_default(),
                "",
            ),
            SettingTarget::KeepPointer => {
                let (theme, motion, pointer) =
                    (self.settings.theme(), self.reduced_motion, self.pointer);
                self.change_setting(
                    theme,
                    motion,
                    (pointer.0, !pointer.1),
                    self.settings.input,
                    self.settings.timers,
                    self.settings.language,
                    UI.pointer_changed,
                );
            }
            SettingTarget::Access => self.set_settings_notice(UI.rights_error),
            SettingTarget::Recovery => self.set_settings_notice(UI.recovery_error),
            SettingTarget::Lock => return self.activate(4),
            SettingTarget::Users => return self.activate(1),
            SettingTarget::OpenApp(index) => return self.activate_window(index),
            SettingTarget::Shutdown => return Command::Shutdown,
            SettingTarget::Restart => return Command::Restart,
            SettingTarget::Back => self.open(Page::Desktop),
        }
        Command::None
    }
    /// The desktop took a key together with Super: its release opens nothing.
    pub fn super_was_used(&mut self) {
        self.super_chord = true;
    }
    /// Not inlined, as `mouse`: both can send a password, and what they leave on the stack is
    /// erased after each turn.
    #[inline(never)]
    pub fn key(&mut self, key: KeyboardEvent, width: u32, height: u32, scale: u32) -> Effect {
        if let Some(installer) = &mut self.installer {
            let request = installer.key(key, self.service_now);
            return self.wished(request);
        }
        let caps_lock = key.modifiers.caps_lock;
        let toggled = core::mem::replace(&mut self.caps_lock, caps_lock) != caps_lock;
        let mut effect = self.key_event(key, width, height, scale);
        effect.changed |= toggled && self.sign_in_form();
        effect
    }
    fn key_event(&mut self, key: KeyboardEvent, width: u32, height: u32, scale: u32) -> Effect {
        const _: () = assert!((PhysicalKey::Menu as u32) < u128::BITS);
        let activation = 1u128 << key.key as u8;
        if key.action == KeyAction::Release {
            self.held_keys &= !activation;
            if self.activators & activation != 0 {
                self.activators &= !activation;
                return Effect::take(false, Command::None);
            }
            if matches!(key.key, PhysicalKey::LeftSuper | PhysicalKey::RightSuper) {
                let open = self.page == Page::Desktop && !self.super_chord;
                self.super_chord = false;
                if open {
                    self.open(Page::Search);
                    return Effect::take(true, Command::None);
                }
            }
            return if self.blocks_apps() {
                Effect::take(false, Command::None)
            } else {
                Effect::pass()
            };
        }
        if !matches!(key.action, KeyAction::Press | KeyAction::Repeat) {
            return Effect::pass();
        }
        if key.action == KeyAction::Press {
            self.activators &= !activation;
            self.held_keys &= !activation;
            if self.blocks_apps() {
                self.held_keys |= activation;
            }
        } else if self.activators & activation != 0 {
            return Effect::take(false, Command::None);
        }
        let session_open = !self.signs_in() && !onboarding(self.page);
        if session_open && key.modifiers.super_key() && key.key == PhysicalKey::L {
            self.super_chord = true;
            self.lock();
            return Effect::take(true, Command::None);
        }
        if self.page == Page::Desktop {
            if key.modifiers.super_key() {
                if !matches!(key.key, PhysicalKey::LeftSuper | PhysicalKey::RightSuper) {
                    self.super_chord = true;
                } else if key.action == KeyAction::Press
                    && !(key.modifiers.left_super && key.modifiers.right_super)
                {
                    // An overlay can own the previous Super release.
                    self.super_chord = false;
                }
            }
            if desktop_shortcut(key) && key.action == KeyAction::Press {
                self.activators |= activation;
                match key.key {
                    PhysicalKey::E => return Effect::take(true, self.activate_window(0)),
                    PhysicalKey::D => self.toggle_desktop(),
                    _ => self.open(Page::Settings),
                }
                return Effect::take(true, Command::None);
            }
            // Super+A: the app grid shortcut of GNOME (ADR-058 conventions).
            if key.modifiers.super_key() && key.key == PhysicalKey::A {
                self.open(Page::Launcher);
                return Effect::take(true, Command::None);
            }
            if key.key == PhysicalKey::F3 {
                self.open(Page::Search);
                return Effect::take(true, Command::None);
            }
            if key.key == PhysicalKey::Menu {
                self.open(Page::Session);
                return Effect::take(true, Command::None);
            }
            return Effect::pass();
        }
        // The page can ask for the same request again.
        if self.page == Page::Session
            && key.key == PhysicalKey::F10
            && !key.modifiers.shift()
            && key.action == KeyAction::Press
        {
            return Effect::take(false, Command::Shutdown);
        }
        if self.page == Page::Search || self.keyboard.is_some() {
            // Physical input takes over even when Close was pressed without a tray.
            self.cancel_pointer();
            if self.keyboard.take().is_some() && key.key == PhysicalKey::Escape {
                return Effect::take(true, Command::None);
            }
        }
        if self.page == Page::Settings {
            self.settings.set_focus_visible(true);
        }
        if self.unseen() {
            return Effect::take(true, Command::None);
        }
        if key.key == PhysicalKey::F2 && self.time_asked {
            self.more_time();
            return Effect::take(true, Command::None);
        }
        if key.key == PhysicalKey::Escape {
            match self.page {
                Page::Users | Page::Auth | Page::ResetKey | Page::ResetPassword => {
                    // The person of a locked session stays chosen.
                    if self.flow.context().purpose() == AuthPurpose::Login {
                        self.withdraw();
                    }
                    self.lock();
                }
                // Apps may never deliver a complete frame; Escape must cancel.
                Page::Unlocking => self.lock(),
                Page::Search
                | Page::Settings
                | Page::Session
                | Page::Capability
                | Page::Launcher => self.open(Page::Desktop),
                Page::Question => self.answer_question(false),
                // Escape cancels onboarding like its Annuleren row.
                page if onboarding(page) => self.open(Page::Users),
                _ => {}
            }
            return Effect::take(true, Command::None);
        }
        let count = self.controls(width, height, scale).iter().flatten().count();
        if key.key == PhysicalKey::Tab || key.key == PhysicalKey::Down || key.key == PhysicalKey::Up
        {
            if count != 0 {
                self.focus = if key.modifiers.shift() || key.key == PhysicalKey::Up {
                    (self.focus + count - 1) % count
                } else {
                    (self.focus + 1) % count
                };
                self.hide_password_unless(self.focus <= 1);
            }
            return Effect::take(true, Command::None);
        }
        let field = self.field_action(self.focus);
        if key.key == PhysicalKey::Enter
            // Space types into a focused text field but activates other controls.
            || key.key == PhysicalKey::Space && field.is_none()
        {
            // ds-1.1 B8: one activation per physical press. An auto-repeated
            // Enter/Space is consumed so a held key cannot walk Lock -> Users
            // -> Auth or reopen what the first press closed; Tab and arrows
            // above keep their repeat.
            if key.action == KeyAction::Repeat {
                return Effect::take(true, Command::None);
            }
            self.activators |= activation;
            let control = self
                .controls(width, height, scale)
                .into_iter()
                .flatten()
                .nth(self.focus)
                .map(|c| c.action);
            // Enter in a text field: search launches its first result, the
            // password submits and onboarding fields go to the next step.
            let action = control.and_then(|action| match action {
                14 => self.results()[0].map(|(_, _, action)| action),
                64 => {
                    let action = self
                        .settings
                        .first_match(self.query())
                        .map(|index| 65 + index as u8);
                    if action.is_none() {
                        self.set_settings_notice(UI.no_results);
                    }
                    action
                }
                23 => Some(22),
                24..=26 | GROUP..=GROUP_END => Some(16),
                action => Some(action),
            });
            let command = action.map_or(Command::None, |action| self.activate(action));
            return Effect::take(true, command);
        }
        // Preserve the first printable key when moving from Menu to Search.
        // Space already activates the selected row. A held Super+A must not type.
        if self.page == Page::Launcher
            && key.action == KeyAction::Press
            && !key.modifiers.super_key()
            && !key.modifiers.control()
            && !key.modifiers.alt()
            && character(key.key).is_some()
        {
            self.open(Page::Search);
        }
        if self.page == Page::Search || self.page == Page::Settings && self.focus == 0 {
            match key.key {
                PhysicalKey::Backspace => self.edit_query(Key::Backspace),
                PhysicalKey::Left if self.page == Page::Search => self.edit_query(Key::Left),
                PhysicalKey::Right if self.page == Page::Search => self.edit_query(Key::Right),
                _ => {
                    if let Some(byte) = character(key.key) {
                        self.edit_query(Key::Text(char::from(byte)));
                    }
                }
            }
            return Effect::take(true, Command::None);
        }
        if let Some(action) = field {
            if key.modifiers.control() || key.modifiers.alt() || key.modifiers.super_key() {
                return Effect::take(false, Command::None);
            }
            let backspace = key.key == PhysicalKey::Backspace;
            let byte =
                ui_core::us_character(key.key, key.modifiers.shift(), key.modifiers.caps_lock);
            self.edit_field(action, backspace, byte);
            return Effect::take(true, Command::None);
        }
        // No personal credential is collected before a real provider exists.
        Effect::take(false, Command::None)
    }
    /// The groups read as one field: a full group leads to the next one, and
    /// Backspace in an empty group to the end of the one before.
    fn edit_copy(&mut self, backspace: bool, byte: Option<u8>) {
        if backspace {
            if self.recovery_copy[self.focus].len == 0 && self.focus > 0 {
                self.focus -= 1;
            }
            self.recovery_copy[self.focus].pop();
        } else if let Some(byte) = byte {
            if byte.eq_ignore_ascii_case(&b'u') {
                self.notice.set(UI.recovery_no_u);
                return;
            }
            let Some(symbol) = recovery_symbol(byte) else {
                return;
            };
            if self.wrong_copy == Some(self.focus) && self.recovery_copy[self.focus].len == 4 {
                // Typing again replaces the group that was not right.
                self.recovery_copy[self.focus].clear();
            } else if self.recovery_copy[self.focus].len == 4 {
                let next = self.recovery_copy.get(self.focus + 1);
                if next.is_none_or(|group| group.len == 4) {
                    return;
                }
                self.focus += 1;
            }
            self.recovery_copy[self.focus].edit(false, Some(symbol));
        } else {
            return;
        }
        self.wrong_copy = None;
        self.notice.clear();
    }
    /// One edit of a field other than the search field, from the physical
    /// keyboard or from the board on the screen.
    fn edit_field(&mut self, action: u8, backspace: bool, byte: Option<u8>) {
        let mut accepted = backspace || byte.is_some();
        match action {
            // No credential is collected unless the broker accepts one.
            23 if self.password_available() && self.enabled(self.focus) => {
                let result = if backspace {
                    self.flow.backspace_password()
                } else if let Some(byte) = byte {
                    self.flow.push_password_byte(byte)
                } else {
                    Ok(())
                };
                accepted &= result.is_ok();
            }
            24 => self.name.edit(backspace, byte),
            25 => self.secret.edit(backspace, byte),
            26 => self.confirm.edit(backspace, byte),
            GROUP..=GROUP_END if self.enabled(self.focus) => {
                return self.edit_copy(backspace, byte);
            }
            _ => accepted = false,
        }
        // Typing ends a refusal, so the same refusal is announced again.
        if accepted && !self.countdown {
            self.notice.clear();
        }
    }
    #[inline(never)]
    pub fn mouse(
        &mut self,
        position: (u32, u32),
        down: bool,
        held: bool,
        width: u32,
        height: u32,
        scale: u32,
    ) -> Effect {
        let (x, y) = position;
        if let Some(installer) = &mut self.installer {
            let control = install::render::view(installer, width, height, scale)
                .and_then(|view| view.hit(x as i32, y as i32));
            let up = !held && installer.pressed().is_some();
            let request = installer.pointer(control, down, up, self.service_now);
            return self.wished(request);
        }
        if down {
            self.on_board = false;
            // Without a board only `pointed` ends it.
            if let Some(board) = self.keyboard(width, height, scale) {
                self.on_board = board.is_for_app() && board.bounds().contains(x as i32, y as i32);
                self.on_letter = board
                    .keys()
                    .find(|(key, r)| {
                        (board.is_private() && matches!(key, Key::Text(_))
                            || board.is_for_app() && key.physical().is_some())
                            && r.contains(x as i32, y as i32)
                    })
                    .map(|(_, letter)| (letter, board.bounds(), board.is_for_app()));
            }
            // The board lay over these. A tap that was meant for one of its keys
            // must not stop the computer when the board just went away.
            let at = |c: &Control| c.bounds.contains(x as i32, y as i32);
            if self
                .board_at
                .is_some_and(|t| self.now_ms.saturating_sub(t) < 1_000)
                && ((self.power_controls(width, height, scale).iter().flatten()).any(at)
                    || self.time_asked
                        && (self.controls(width, height, scale).iter().flatten())
                            .any(|c| at(c) && !(GROUP..=GROUP_END).contains(&c.action)))
            {
                self.cancel_pointer();
                return Effect::take(false, Command::None);
            }
        }
        if let Some(board) = self.keyboard(width, height, scale) {
            let at = board.key_at(x as i32, y as i32);
            if down {
                self.cancel_pointer();
                if board.bounds().contains(x as i32, y as i32) {
                    self.pressed_key = at;
                    return Effect::take(at.is_some(), Command::None);
                }
            } else if let Some(key) = self.pressed_key {
                if held && at == Some(key) {
                    return Effect::take(false, Command::None);
                }
                let repeated = self.repeated;
                self.cancel_pointer();
                let command = if !held && !repeated && at == Some(key) {
                    self.type_key(key)
                } else {
                    Command::None
                };
                return Effect::take(true, command);
            } else if self.page == Page::Desktop {
                // The app under the board never hears of the pointer.
                if board.bounds().contains(x as i32, y as i32) {
                    return Effect::take(false, Command::None);
                }
            } else if !held && self.pressed.is_none() {
                return Effect::take(false, Command::None);
            }
        }
        if self.on_board && !down {
            // What began on the board ends here, also when it is gone or left behind.
            self.on_board = held;
            return Effect::take(false, Command::None);
        }
        if self.page == Page::Desktop {
            if y < 44 * scale && down {
                // The status band and Orbit clock open the Alt+N panel
                // (Scene::desktop_control_at); there is no second notification page.
                if x < 180 * scale {
                    self.open(Page::Search);
                } else if x > width - 60 * scale {
                    self.open(Page::Session);
                } else {
                    return Effect::take(false, Command::None);
                }
                return Effect::take(true, Command::None);
            }
            let orbit = Orbit::with_apps(width, height, scale, &self.closed[..self.app_count]);
            let hit = |r: Rect| r.contains(x as i32, y as i32);
            if hit(orbit.bar) {
                if !down {
                    return Effect::take(false, Command::None);
                }
                if hit(orbit.menu) {
                    self.open(Page::Launcher);
                } else if hit(orbit.search) {
                    self.open(Page::Search);
                } else if hit(orbit.keyboard) {
                    if self.front.is_none() {
                        self.open(Page::Search);
                    }
                    self.upper = false;
                    self.keyboard = Some(Layout::Abc);
                } else if hit(orbit.desktop) {
                    self.toggle_desktop();
                } else if hit(orbit.power) {
                    self.open(Page::Session);
                } else if hit(orbit.settings) {
                    self.open(Page::Settings);
                    self.settings.set_focus_visible(false);
                } else {
                    for index in 0..self.app_count {
                        if !self.closed[index] && hit(orbit.app(index)) {
                            self.reveal(index);
                            return Effect::take(true, Command::Activate(index));
                        }
                    }
                    return Effect::take(false, Command::None);
                }
                return Effect::take(true, Command::None);
            }
            return Effect::pass();
        }
        if self.unseen() {
            self.cancel_pointer();
            return Effect::take(down || !held, Command::None);
        }
        let controls = self.controls(width, height, scale);
        let hit = controls
            .iter()
            .flatten()
            .position(|c| c.bounds.contains(x as i32, y as i32));
        let action = hit
            .and_then(|i| controls.into_iter().flatten().nth(i))
            .map(|c| c.action)
            .or_else(|| {
                (self.page == Page::Search
                    && search_close(self.panel(width, height, scale), scale)
                        .contains(x as i32, y as i32))
                .then_some(0)
            });
        if down {
            self.pressed = action;
            if self.page == Page::Settings {
                self.settings.set_focus_visible(false);
            }
            if let Some(i) = hit {
                self.focus = i;
                self.hide_password_unless(i <= 1);
            }
        } else if !held {
            let pressed = self.pressed.take();
            if pressed.is_some() && pressed == action {
                // The question took the place of the keyboard button.
                if self.time_asked
                    && self.recovery == Recovery::Shown
                    && action.is_some_and(|a| (GROUP..=GROUP_END).contains(&a))
                {
                    self.keyboard = Some(Layout::Abc);
                    self.upper = false;
                    return Effect::take(true, Command::None);
                }
                let command = self.activate(action.unwrap());
                if self.page == Page::Settings {
                    self.settings.set_focus_visible(false);
                }
                return Effect::take(true, command);
            }
        }
        Effect::take(down || !held, Command::None)
    }
    pub fn cancel_pointer(&mut self) {
        self.pressed = None;
        self.pressed_key = None;
        self.repeat_at = None;
        self.repeated = false;
        if let Some(installer) = &mut self.installer {
            installer.cancel();
        }
    }

    /// Whether the position of the pointer may tell a character of the password.
    pub(crate) fn tells_a_letter(&self) -> bool {
        self.on_letter.is_some()
    }
    /// For every mouse event, before anything handles it. `true` when the person
    /// starts to point at something else: a press next to the letter, or a place
    /// where the board was not. How far that is from the letter stays private.
    /// After typing in an app, any press counts once the board is gone.
    pub(crate) fn pointed(&mut self, x: u32, y: u32, press: bool) -> bool {
        let gone = self.keyboard.is_none();
        self.on_letter
            .take_if(|(letter, board, app)| {
                let area = if press { letter } else { board };
                press && gone && *app || !area.contains(x as i32, y as i32)
            })
            .is_some()
    }

    /// Drive held Backspace from the compositor clock, never from repaint count.
    pub fn repeat_backspace(&mut self, now: u64) -> bool {
        let empty = match self.page {
            Page::Desktop => false,
            Page::Search => self.caret == 0,
            page if asks_text(page) => match self.field(self.focus) {
                Some(Field::Text(text)) => text.is_empty(),
                Some(Field::Secure { filled }) => !filled,
                None => true,
            },
            _ => self.flow.password_len() == 0,
        };
        if self.pressed_key != Some(Key::Backspace) || empty {
            return false;
        }
        let next = self
            .repeat_at
            .get_or_insert_with(|| now.saturating_add((450 * MONOTONIC_HZ).div_ceil(1000)));
        if now < *next {
            return false;
        }
        *next = now.saturating_add((88 * MONOTONIC_HZ).div_ceil(1000));
        self.repeated = true;
        self.type_key(Key::Backspace);
        true
    }

    pub fn pressed_key_bounds(&self, width: u32, height: u32, scale: u32) -> Option<Rect> {
        if self.page == Page::Search && self.pressed == Some(0) {
            return Some(search_close(self.panel(width, height, scale), scale));
        }
        let pressed = self.pressed_key?;
        let board = self.keyboard(width, height, scale)?;
        if board.is_for_app() {
            // The same for every key, so the damage tells nothing about it.
            return Some(board.bounds());
        }
        if board.is_private() && matches!(pressed, Key::Text(_)) {
            // No cap lights up, and the size of the damage would tell which one.
            return Some(Rect::new(0, 0, 0, 0));
        }
        let mut keys = board.keys();
        keys.find_map(|(key, area)| (key == pressed).then_some(area))
    }

    pub fn keyboard(&self, width: u32, height: u32, scale: u32) -> Option<Keyboard> {
        let board = |layout| Keyboard::new(width, height, scale, layout, self.upper);
        if self.page == Page::Desktop {
            let layout = self.keyboard.filter(|_| self.front.is_some())?;
            return Some(board(layout).for_app(true));
        }
        // A form that ended accepts no text, so its board goes with it.
        self.keyboard
            .filter(|_| {
                self.page == Page::Search
                    || asks_text(self.page)
                    || self.sign_in_form() && !self.ended()
            })
            .map(|layout| {
                if asks_text(self.page) {
                    let on = self.enabled(self.focus);
                    return board(layout).private(true).step(true).accepts(on, on);
                }
                board(layout)
                    .private(self.page != Page::Search)
                    .accepts(self.enabled(0), self.enabled(self.submit_index()))
            })
    }

    /// The app that the on-screen keyboard types into. Another app, or none, never
    /// gets the key that is still pressed; without an app the board goes away.
    pub(crate) fn set_front(&mut self, front: Option<usize>) {
        if self.page == Page::Desktop && self.front != front {
            self.pressed_key = None;
            self.repeat_at = None;
            self.repeated = false;
            if front.is_none() {
                self.keyboard = None;
            }
        }
        self.front = front;
    }
    /// Whether a press on a key goes on. Its end belongs to the board, wherever it is.
    pub(crate) fn holds_a_key(&self) -> bool {
        self.pressed_key.is_some()
    }
    pub(crate) fn front(&self) -> Option<usize> {
        self.front
    }
    /// Closes the board over the desktop. `false` when there is none.
    pub(crate) fn close_app_board(&mut self) -> bool {
        let open = self.page == Page::Desktop && self.keyboard.take().is_some();
        if open {
            // A key that is still pressed goes too, so Backspace cannot repeat on.
            self.cancel_pointer();
        }
        open
    }

    // The fields of the compositor consume these keys, or the app in front gets one
    // through the queue of its physical keys. No service is ever typed into.
    fn type_key(&mut self, key: Key) -> Command {
        let action = self
            .field_action(self.focus)
            .filter(|_| asks_text(self.page));
        if action.is_none() {
            self.focus = 0;
        }
        if self.page == Page::Desktop {
            if let Some((physical, shift)) = key.physical() {
                self.upper &= !matches!(key, Key::Text(_));
                return Command::Type(physical, shift);
            }
        }
        match key {
            // Over a password this place only says "Private typing".
            Key::Device if self.sign_in_form() || asks_text(self.page) => {}
            Key::Hide | Key::Device => self.keyboard = None,
            Key::Shift => self.upper = !self.upper,
            Key::Abc | Key::Numbers | Key::Symbols => {
                self.upper = false;
                self.keyboard = Some(match key {
                    Key::Abc => Layout::Abc,
                    Key::Numbers => Layout::Numbers,
                    _ => Layout::Symbols,
                });
            }
            Key::Search if asks_text(self.page) => {
                if self.field(self.focus + 1).is_some() {
                    self.focus += 1;
                } else {
                    self.next();
                    if asks_text(self.page) && self.enabled(self.focus) {
                        self.keyboard = Some(Layout::Abc);
                        self.upper = false;
                    }
                }
            }
            Key::Search if self.page != Page::Search => return self.activate(22),
            Key::Search => {
                self.keyboard = None;
                if let Some((_, _, action)) = self.results()[0] {
                    return self.activate(action);
                }
            }
            _ if self.page == Page::Search => self.edit_query(key),
            Key::Backspace => self.edit_field(action.unwrap_or(23), true, None),
            Key::Text(ch) => {
                self.edit_field(
                    action.unwrap_or(23),
                    false,
                    u8::try_from(ch).ok().filter(u8::is_ascii),
                );
                self.upper = false;
            }
            Key::Left | Key::Right => {}
        }
        Command::None
    }

    fn edit_query(&mut self, key: Key) {
        let at = self.caret;
        match key {
            Key::Backspace | Key::Left => {
                self.caret = self.query()[..at]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i);
                if key == Key::Backspace {
                    self.query.copy_within(at..self.query_len, self.caret);
                    let old_len = self.query_len;
                    self.query_len -= at - self.caret;
                    self.query[self.query_len..old_len].fill(0);
                }
            }
            Key::Right => {
                self.caret += self.query()[at..].chars().next().map_or(0, char::len_utf8);
            }
            Key::Text(ch) => {
                let end = at + ch.len_utf8();
                if self.query_len + ch.len_utf8() <= self.query.len() {
                    self.query.copy_within(at..self.query_len, end);
                    ch.encode_utf8(&mut self.query[at..end]);
                    self.query_len += ch.len_utf8();
                    self.caret = end;
                }
                self.upper = false;
            }
            _ => return,
        }
        self.focus = 0;
        self.set_settings_notice(
            if self.page == Page::Search && self.results()[0].is_none() {
                UI.search_empty
            } else {
                ""
            },
        );
    }
    pub fn render(&self, c: &mut Canvas<'_>, width: u32, height: u32, scale: u32, focused: usize) {
        self.render_with_hover(c, width, height, scale, focused, None, None);
    }
    /// `backdrop` is the cached Frost of the dock rectangle (row-major); the
    /// dock is opaque [`DOCK_BAR`] without one.
    #[allow(clippy::too_many_arguments)]
    pub fn render_with_hover(
        &self,
        c: &mut Canvas<'_>,
        width: u32,
        height: u32,
        scale: u32,
        focused: usize,
        hovered: Option<usize>,
        backdrop: Option<(Rect, &[u32])>,
    ) {
        let s = scale as i32;
        let k = self.chrome();
        let pal = k.palette;
        if let Some(installer) = &self.installer {
            match install::render::view(installer, width, height, scale) {
                Some(view) => view.draw(c, pal),
                None => c.fill_rect(Rect::new(0, 0, width, height), pal.background),
            }
            return;
        }
        let body = Font::new(Size::Body, Weight::Regular, scale == 2);
        let bold = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let small = Font::new(Size::Small, Weight::Regular, scale == 2);
        let title = Font::new(Size::Title, Weight::Semibold, scale == 2);
        let entry = self
            .entry_page()
            .then(|| self.draw_entry(c, width, height, scale, pal));
        c.fill_rect(Rect::new(0, 0, width, 44 * scale), pal.background);
        c.text(24 * s, 12 * s, UI.product, bold, pal.text);
        c.text(
            (width / scale) as i32 * s - 328 * s,
            12 * s,
            self.network.label(),
            small,
            pal.muted,
        );
        if self.blocks_apps() {
            c.text(
                (width / scale) as i32 * s - 128 * s,
                10 * s,
                self.clock(),
                bold,
                pal.text,
            );
        }
        c.symbol(
            Rect::new(width as i32 - 42 * s, 13 * s, 18 * scale, 18 * scale),
            Symbol::User,
            pal.text,
        );
        if self.page == Page::Desktop {
            if let Some(board) = self.keyboard(width, height, scale) {
                board.draw(c, self.settings.theme(), self.pressed_key);
                return;
            }
            if !Orbit::bounds(width, height, scale).intersects(c.bounds()) {
                return;
            }
            let states: [State; MAX_APPS] = core::array::from_fn(|i| {
                if self.closed[i] {
                    State::Closed
                } else if self.hidden[i] && hovered == Some(i) {
                    State::HiddenHovered
                } else if self.hidden[i] {
                    State::Hidden
                } else if focused == i {
                    State::Active
                } else if hovered == Some(i) {
                    State::Hovered
                } else {
                    State::Running
                }
            });
            Orbit::with_apps(width, height, scale, &self.closed[..self.app_count]).draw(
                c,
                backdrop,
                &states[..self.app_count],
                self.clock(),
                self.orbit_date(),
                k,
            );
            return;
        }
        // Opaque trusted layer is painted after all app pixels; apps never
        // receive its hit targets, labels, badge or input queue.
        if self.page == Page::Lock {
            self.draw_footer(c, self.panel(width, height, scale), height, scale, k);
            let controls = self.controls(width, height, scale);
            for (i, control) in controls.into_iter().flatten().enumerate().skip(1) {
                self.draw_power(c, control, i == self.focus, scale, k.palette);
            }
            return;
        }
        let pal = entry.unwrap_or_else(|| {
            c.fill_rect(
                Rect::new(0, 44 * s, width, height - 44 * scale),
                pal.desktop_start,
            );
            pal
        });
        let p = self.panel(width, height, scale);
        if self.page == Page::Settings {
            self.settings.draw(c, p, scale, self.settings_view());
            if !self.notice().is_empty() {
                c.text(
                    p.x + 28 * s,
                    p.y + p.height as i32 - 22 * s,
                    self.notice(),
                    small,
                    settings::colors(self.settings.theme()).text,
                );
            }
            return;
        }
        if self.sign_in_form() {
            self.draw_sign_in(c, p, scale, pal, self.controls(width, height, scale));
            if let Some(board) = self.keyboard(width, height, scale) {
                board.draw(c, self.settings.theme(), self.pressed_key);
            } else {
                self.draw_footer(c, p, height, scale, k);
            }
            return;
        }
        if self.page == Page::Search {
            let close = search_close(p, scale);
            let x = p.x + 32 * s;
            c.rounded_rect(p, 26 * scale, k.dock_bar);
            c.stroke_rounded_rect(
                p,
                26 * scale,
                scale,
                nieuw_os_graphics::blend(
                    opaque(k.dock_line),
                    k.dock_bar,
                    (k.dock_line >> 24) as u8,
                ),
            );
            c.rounded_rect(
                Rect::new(x, close.y + 12 * s, 3 * scale, 21 * scale),
                scale,
                k.dock_accent,
            );
            c.text(
                x + 14 * s,
                close.y + 9 * s,
                self.heading(),
                title,
                k.dock_text,
            );
            if self.pressed == Some(0) {
                c.rounded_rect(close, 12 * scale, k.dock_hover);
            }
            c.symbol(
                Rect::new(close.x + 12 * s, close.y + 12 * s, 20 * scale, 20 * scale),
                Icon::Close.symbol(),
                k.dock_text,
            );
        } else if self.page == Page::Launcher {
            // The preview uses manifest metadata only.
            c.rounded_rect(p, 24 * scale, pal.surface);
            c.stroke_rounded_rect(p, 24 * scale, scale, pal.border);
            c.symbol(
                Rect::new(p.x + 24 * s, p.y + 22 * s, 24 * scale, 24 * scale),
                Symbol::Apps,
                pal.text,
            );
            c.text(p.x + 62 * s, p.y + 18 * s, UI.menu, title, pal.text);
            c.fill_rect(Rect::new(p.x, p.y + 68 * s, p.width, scale), pal.border);
            let detail = self.menu_detail_bounds(p, scale);
            c.text(detail.x, detail.y, self.detail(), body, pal.muted);
            if let Some(column) = Self::menu_divider(p, scale) {
                let x = p.x + column as i32;
                c.fill_rect(
                    Rect::new(x, p.y + 68 * s, scale, p.height.saturating_sub(92 * scale)),
                    pal.border,
                );
                let index = self.focus;
                if let Some(slot) = window_slot(index).filter(|_| index < self.app_count) {
                    let center = x + ((p.width - column) / 2) as i32;
                    let top = p.y + (p.height as i32 - 60 * s) / 2;
                    let label = self.window_status(index);
                    c.app_tile(
                        Rect::new(center - 20 * s, top + 4 * s, 40 * scale, 40 * scale),
                        scale,
                        crate::apps::symbol(index),
                        Rect::new(
                            x + s,
                            p.y + 69 * s,
                            p.width - column - scale,
                            p.height.saturating_sub(93 * scale),
                        ),
                    );
                    c.text(
                        center - title.measure(slot.label()) as i32 / 2,
                        top + 60 * s,
                        slot.label(),
                        title,
                        pal.text,
                    );
                    c.text(
                        center - body.measure(label) as i32 / 2,
                        top + 96 * s,
                        label,
                        body,
                        pal.muted,
                    );
                }
            }
        } else if entry.is_some() {
            c.text(p.x + 12 * s, p.y + 16 * s, self.heading(), title, pal.text);
            entry_label(
                c,
                p.x + 12 * s,
                p.y + 62 * s,
                self.detail(),
                body,
                pal.muted,
                p.width - 24 * scale,
            );
        } else {
            c.rounded_rect(p, 12 * scale, pal.surface);
            c.text(p.x + 28 * s, p.y + 24 * s, self.heading(), title, pal.text);
            c.text(p.x + 28 * s, p.y + 76 * s, self.detail(), body, pal.muted);
            for (n, label) in self.lines().iter().enumerate() {
                c.text(
                    p.x + 28 * s,
                    p.y + (120 + n as i32 * 34) * s,
                    label,
                    body,
                    pal.text,
                );
            }
        }
        for (i, control) in self
            .controls(width, height, scale)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if entry.is_some() && !self.ended() && matches!(control.action, 12 | 13) {
                self.draw_power(c, control, i == self.focus, scale, pal);
                continue;
            }
            let b = control.bounds;
            let radius = if matches!(self.page, Page::Launcher | Page::Search) {
                12
            } else {
                8
            } * scale;
            let enabled = self.enabled(i);
            let primary = entry.is_some()
                && enabled
                && (control.action == 5 || (control.action == 22 && self.password_available()));
            if entry.is_some() {
                if primary {
                    c.rounded_rect(b, radius, pal.accent);
                } else if !enabled || control.action == 23 || i == self.focus {
                    if enabled {
                        c.rounded_rect(b, radius, pal.surface);
                    }
                    c.stroke_rounded_rect(b, radius, scale, pal.muted);
                }
                if i == self.focus {
                    let ring = Rect::new(
                        b.x - 5 * s,
                        b.y - 5 * s,
                        b.width + 10 * scale,
                        b.height + 10 * scale,
                    );
                    c.stroke_rounded_rect(
                        ring,
                        radius + 5 * scale,
                        2 * scale,
                        if primary { pal.text } else { pal.accent },
                    );
                }
            } else if self.page == Page::Search && i == 0 {
                c.rounded_rect(b, 16 * scale, k.dock_hover);
                c.stroke_rounded_rect(b, 16 * scale, scale, k.line_strong);
                if self.focus == 0 {
                    let ring = Rect::new(
                        b.x - 4 * s,
                        b.y - 4 * s,
                        b.width + 8 * scale,
                        b.height + 8 * scale,
                    );
                    c.stroke_rounded_rect(ring, 20 * scale, 2 * scale, pal.accent);
                }
            } else if self.selected_result(i) {
                draw_selected_result(c, b, scale, pal);
                // A filtered row number is not the app slot.
                let slot = match control.action {
                    20 | 21 => Some(usize::from(control.action - 20)),
                    128..=135 => Some(usize::from(control.action - 128)),
                    _ => None,
                };
                if let Some(index) = slot.filter(|&i| i < self.app_count) {
                    let status = self.window_status(index);
                    let end = small.measure(UI.enter_key) + small.measure(status) + 44 * scale;
                    if body.measure(control.label) + 56 * scale + end <= b.width {
                        c.text(
                            b.x + (b.width - end) as i32,
                            b.y + 13 * s,
                            status,
                            small,
                            pal.muted,
                        );
                    }
                }
            } else {
                c.rounded_rect(
                    b,
                    radius,
                    if i == self.focus {
                        pal.accent_soft
                    } else {
                        k.raised
                    },
                );
                if i == self.focus {
                    c.stroke_rounded_rect(b, radius, 3 * scale, pal.accent);
                }
            }
            if (GROUP..=GROUP_END).contains(&control.action) {
                let typed = self.recovery_copy[usize::from(control.action - GROUP)].as_str();
                c.text(b.x + 12 * s, b.y + 12 * s, control.label, body, pal.muted);
                c.text(b.x + 34 * s, b.y + 12 * s, typed, body, pal.text);
                if i == self.focus && enabled {
                    let caret = b.x + 36 * s + body.measure(typed) as i32;
                    c.line(caret, b.y + 12 * s, caret, b.y + 32 * s, scale, pal.text);
                }
                continue;
            }
            let glyph = Rect::new(
                b.x + 12 * s,
                b.y + (b.height as i32 - 20 * s) / 2,
                20 * scale,
                20 * scale,
            );
            // Open Documents shares the Files action but remains a command.
            let app = match (self.page, control.action, control.icon) {
                (Page::Launcher | Page::Search, 128..=135, _) => {
                    Some(crate::apps::symbol((control.action - 128) as usize))
                }
                (Page::Search, 20, Icon::Folder) => Some(Symbol::Files),
                (Page::Search, 21, _) => Some(Symbol::Calculator),
                (Page::Search, 11, Icon::Settings) => Some(Symbol::Settings),
                _ => None,
            };
            let symbol = if control.action == 34 {
                Symbol::Keyboard
            } else {
                control.icon.symbol()
            };
            if let Some(icon) = app.filter(|_| b.height >= 40 * scale) {
                c.app_tile(
                    Rect::new(
                        b.x + 6 * s,
                        b.y + (b.height as i32 - 32 * s) / 2,
                        32 * scale,
                        32 * scale,
                    ),
                    scale,
                    icon,
                    Rect::new(b.x + 4 * s, b.y + 4 * s, 40 * scale, b.height - 8 * scale),
                );
            } else {
                c.symbol(
                    glyph,
                    app.unwrap_or(symbol),
                    if primary { pal.accent_soft } else { pal.muted },
                );
            }
            let available = b.width.saturating_sub(72 * scale);
            if self.page == Page::Users {
                entry_label(
                    c,
                    b.x + 44 * s,
                    b.y + 12 * s,
                    control.label,
                    body,
                    pal.text,
                    available,
                );
                continue;
            }
            let secret = self.secret_len(control.action);
            if secret > 0 {
                // Masked entry: one dot per byte, clipped to the field.
                let dots = secret.min((available / (14 * scale)) as usize);
                for n in 0..dots as i32 {
                    let dot =
                        Rect::new(b.x + (46 + 14 * n) * s, b.y + 18 * s, 8 * scale, 8 * scale);
                    c.rounded_rect(dot, 4 * scale, pal.text);
                }
                if i == self.focus {
                    let caret = b.x + (50 + 14 * dots as i32) * s;
                    c.line(caret, b.y + 12 * s, caret, b.y + 32 * s, scale, pal.text);
                }
                continue;
            }
            let typed = match control.action {
                14 => self.query(),
                24 => self.name.as_str(),
                _ => "",
            };
            let mut label = if typed.is_empty() {
                control.label
            } else {
                typed
            };
            // Keep a UTF-8 insertion point visible inside the trusted field.
            let mut cursor = if control.action == 14 && !typed.is_empty() {
                self.caret
            } else {
                label.len()
            };
            if self.field_action(i).is_some() {
                while cursor > 0 && body.measure(&label[..cursor]) > available {
                    let first = label.chars().next().unwrap().len_utf8();
                    cursor -= first;
                    label = &label[first..];
                }
                while label.len() > cursor && body.measure(label) > available {
                    label = &label[..label.char_indices().next_back().unwrap().0];
                }
            }
            let placeholder = self.field_action(i).is_some() && typed.is_empty();
            c.text(
                b.x + 44 * s,
                b.y + 12 * s,
                label,
                body,
                if primary {
                    pal.accent_soft
                } else if placeholder || !enabled {
                    pal.muted
                } else {
                    pal.text
                },
            );
            if !typed.is_empty() && i == self.focus {
                let caret = b.x + 46 * s + body.measure(&label[..cursor]) as i32;
                c.line(caret, b.y + 12 * s, caret, b.y + 32 * s, scale, pal.text);
            }
        }
        if let Some(board) = self.keyboard(width, height, scale) {
            self.draw_footer(c, p, board.bounds().y as u32, scale, k);
            board.draw(c, self.settings.theme(), self.pressed_key);
        } else {
            self.draw_footer(c, p, height, scale, k);
        }
    }

    fn draw_entry(
        &self,
        c: &mut Canvas<'_>,
        width: u32,
        height: u32,
        scale: u32,
        pal: Palette,
    ) -> Palette {
        use nieuw_os_graphics::{blend, theme::wallpaper};
        let (wash, bright, tone, signal, on, edge) = match self.settings.theme() {
            settings::Theme::Dark => {
                use dark::*;
                (
                    HORIZON_ENTRY_WASH,
                    HORIZON_ENTRY_BRIGHT,
                    HORIZON_ENTRY_TONE,
                    HORIZON_ENTRY_SIGNAL,
                    HORIZON_ENTRY_ON,
                    HORIZON_ENTRY_EDGE,
                )
            }
            settings::Theme::Light => {
                use light::*;
                (
                    HORIZON_ENTRY_WASH,
                    HORIZON_ENTRY_BRIGHT,
                    HORIZON_ENTRY_TONE,
                    HORIZON_ENTRY_SIGNAL,
                    HORIZON_ENTRY_ON,
                    HORIZON_ENTRY_EDGE,
                )
            }
            settings::Theme::Contrast => {
                use contrast::*;
                (
                    HORIZON_ENTRY_WASH,
                    HORIZON_ENTRY_BRIGHT,
                    HORIZON_ENTRY_TONE,
                    HORIZON_ENTRY_SIGNAL,
                    HORIZON_ENTRY_ON,
                    HORIZON_ENTRY_EDGE,
                )
            }
        };
        // Rebuild only from compositor-owned pixels. Never sample the scene or Frost.
        wallpaper(c, Rect::new(0, 0, width, height), pal);
        let clip = c.bounds();
        let end = (width * 66 / 100) as i32;
        for x in clip.x.max(0)..(clip.x + clip.width as i32).min(end) {
            let alpha = (135 * (end - x) / end) as u8;
            for y in clip.y..clip.y + clip.height as i32 {
                c.blend_pixel(x, y, wash, alpha);
            }
        }
        if self.page != Page::Lock {
            // The bright bodies of the wallpaper may lie behind these texts
            // (#1635): a shade with soft edges keeps every one readable.
            let (p, s) = (self.panel(width, height, scale), scale as i32);
            let (right, bottom) = (p.x + p.width as i32, p.y + p.height as i32);
            for y in p.y.max(clip.y)..bottom.min(clip.y + clip.height as i32) {
                let edge = (y - p.y).min(bottom - y);
                for x in p.x.max(clip.x)..right.min(clip.x + clip.width as i32) {
                    let edge = edge.min(x - p.x).min((right - x) / 4);
                    c.blend_pixel(x, y, wash, (edge * 8 / s).min(160) as u8);
                }
            }
            return Palette {
                text: bright,
                muted: tone,
                accent: signal,
                accent_soft: on,
                surface: wash,
                ..pal
            };
        }
        let p = self.panel(width, height, scale);
        if !p.intersects(clip) {
            return pal;
        }
        let s = scale as i32;
        let x = p.x + 12 * s;
        let y = p.y + 8 * s;
        let body = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let clock = Self::lock_font(width, height, scale);
        c.icon(
            Rect::new(x, y + 2 * s, 17 * scale, 17 * scale),
            Icon::Lock,
            tone,
            scale,
        );
        c.text(x + 25 * s, y, UI.locked, body, tone);
        let top = y + 34 * s;
        if self.clock_valid {
            c.text(
                x - (clock.em() * 43 / 1000) as i32,
                top,
                self.clock(),
                clock,
                bright,
            );
        } else {
            c.text(x, top, UI.lock_welcome, Font::display(scale == 2), bright);
        }
        let date_y = top + clock.height() as i32 + 11 * s;
        let date = Font::new(Size::Title, Weight::Regular, scale == 2);
        if self.clock_valid {
            c.text(x, date_y, self.lock_date.as_str(), date, bright);
            c.text(
                x + (date.measure(self.lock_date.as_str()) + 16 * scale) as i32,
                date_y + 5 * s,
                UI.clock_utc,
                Font::new(Size::Small, Weight::Regular, scale == 2),
                tone,
            );
        } else {
            c.text(x, date_y, UI.clock_missing, body, tone);
        }
        if clip.y + clip.height as i32 <= p.y + p.height as i32 - 92 * s {
            return pal;
        }
        let Some(control) = self.controls(width, height, scale)[0] else {
            return pal;
        };
        let b = control.bounds;
        let line_y = b.y
            - if height / scale <= 540 {
                13 * s
            } else {
                24 * s
            };
        if clip.y <= line_y + s && clip.y + clip.height as i32 > line_y {
            for dx in (clip.x - x).max(0)..(clip.x + clip.width as i32 - x).min(352 * s) {
                let t = dx * 1000 / (352 * s);
                let a = (t * 255 / 520).min(255) as u8;
                let coverage = if t < 520 {
                    255 - a as u32 + (edge >> 24) * a as u32 / 255
                } else {
                    (edge >> 24) * (1000 - t) as u32 / 480
                };
                let ink = blend(edge, signal, a);
                for dy in 0..s {
                    c.blend_pixel(x + dx, line_y + dy, ink, coverage as u8);
                }
            }
        }
        c.rounded_rect(b, 12 * scale, signal);
        let focus = Rect::new(
            b.x - 5 * s,
            b.y - 5 * s,
            b.width + 10 * scale,
            b.height + 10 * scale,
        );
        if self.focus == 0 {
            c.stroke_rounded_rect(focus, 17 * scale, 2 * scale, bright);
        }
        let start = x + ((b.width - body.measure(control.label) - 27 * scale) / 2) as i32;
        c.text(start, b.y + 12 * s, control.label, body, on);
        c.icon(
            Rect::new(
                start + body.measure(control.label) as i32 + 9 * s,
                b.y + 13 * s,
                18 * scale,
                18 * scale,
            ),
            control.icon,
            on,
            scale,
        );
        pal
    }

    /// The form of the approved sign-in design. A symbol never stands without
    /// its word, and the note, the answer and the button keep their own places.
    fn draw_sign_in(
        &self,
        c: &mut Canvas<'_>,
        p: Rect,
        scale: u32,
        pal: Palette,
        controls: [Option<Control<'_>>; settings::MAX_CONTROLS],
    ) {
        let s = scale as i32;
        let x = p.x + 12 * s;
        let body = Font::new(Size::Body, Weight::Regular, scale == 2);
        let bold = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let small = Font::new(Size::Small, Weight::Regular, scale == 2);
        let square = |x, y, side: u32| Rect::new(x, y, side * scale, side * scale);
        if p.y + 6 * s >= 44 * s {
            let portrait = square(x, p.y + 8 * s, 56);
            c.rounded_rect(portrait, 28 * scale, pal.surface);
            c.stroke_rounded_rect(portrait, 28 * scale, scale, pal.muted);
            c.symbol(
                square(x + 13 * s, p.y + 21 * s, 30),
                Symbol::User,
                pal.accent,
            );
            c.text(x + 72 * s, p.y + 6 * s, self.detail(), small, pal.muted);
            // Up to the end of the field; beyond it the wallpaper can be bright.
            let room = 312 * scale;
            // The largest size that fits; a longer name ends in an ellipsis.
            let name = [38, 28]
                .map(|pixels| Font::name(pixels * scale))
                .into_iter()
                .find(|font| font.measure(self.heading()) <= room)
                .unwrap_or(Font::new(Size::Title, Weight::Semibold, scale == 2));
            entry_label(
                c,
                x + 72 * s,
                p.y + (68 * s - name.height() as i32),
                self.heading(),
                name,
                pal.text,
                room,
            );
        }
        c.text(x, p.y + 76 * s, UI.password, bold, pal.text);
        let mut line = |at: Rect, symbol, text: &str, ink| {
            c.symbol(square(at.x - 28 * s, at.y, 20), symbol, ink);
            c.text(at.x, at.y, text, body, ink);
        };
        for (n, text) in self.lines().into_iter().enumerate() {
            let (symbol, text) = match n {
                0 => (Symbol::Warning, text),
                // The symbol says "Keyboard"; the full name is in the semantics.
                _ => (
                    Symbol::Keyboard,
                    text.split_once(": ").map_or("", |(_, name)| name),
                ),
            };
            if !text.is_empty() {
                line(self.line_bounds(n, p, scale), symbol, text, pal.text);
            }
        }
        let notice = self.notice();
        if !notice.is_empty() {
            let symbol = if self.counting_down() || notice == UI.checking {
                Symbol::Clock
            } else if notice == UI.sign_in_ready {
                Symbol::Check
            } else {
                Symbol::Warning
            };
            line(self.notice_bounds(p, scale), symbol, notice, pal.text);
        }
        for (i, control) in controls.into_iter().flatten().enumerate() {
            let (b, enabled) = (control.bounds, self.enabled(i));
            let radius = 10 * scale;
            let field = Rect::new(b.x, b.y, 384 * scale, b.height);
            let outline = if i == 0 { field } else { b };
            match i {
                0 => {
                    if enabled {
                        c.rounded_rect(field, radius, pal.surface);
                    }
                    c.stroke_rounded_rect(field, radius, scale, pal.muted);
                }
                2 if enabled => c.rounded_rect(b, radius, pal.accent),
                2 => c.stroke_rounded_rect(b, radius, scale, pal.muted),
                _ => {}
            }
            if i == self.focus {
                let (gap, ink) = match i {
                    // Inside the field, so that it does not cover the line of it.
                    1 => (-2, pal.accent),
                    2 if enabled => (4, pal.text),
                    _ => (4, pal.accent),
                };
                let ring = Rect::new(
                    outline.x - gap * s,
                    outline.y - gap * s,
                    (outline.width as i32 + 2 * gap * s) as u32,
                    (outline.height as i32 + 2 * gap * s) as u32,
                );
                let round = (radius as i32 + gap * s) as u32;
                c.stroke_rounded_rect(ring, round, 2 * scale, ink);
            }
            let ink = if enabled { pal.text } else { pal.muted };
            let text_y = b.y + (b.height as i32 - body.height() as i32) / 2;
            match i {
                0 => self.draw_password(c, b, text_y, body, scale, pal),
                1 => {
                    let symbol = if self.revealed {
                        Symbol::Hidden
                    } else {
                        Symbol::Visible
                    };
                    c.symbol(square(b.x + 11 * s, b.y + 9 * s, 22), symbol, ink);
                }
                2 => {
                    let ink = if enabled { pal.accent_soft } else { ink };
                    let left = b.x + (b.width as i32 - bold.measure(control.label) as i32) / 2;
                    c.text(left, text_y, control.label, bold, ink);
                }
                // Its symbol and the name of the layout are the last line above.
                3 => {}
                _ => {
                    // Forgot password stands in line with the keyboard above it.
                    let left = b.x + if i == 5 { 0 } else { 12 * s };
                    c.symbol(
                        square(left, b.y + (b.height as i32 - 20 * s) / 2, 20),
                        control.icon.symbol(),
                        ink,
                    );
                    c.text(left + 28 * s, text_y, control.label, body, ink);
                }
            }
        }
    }
    fn draw_power(
        &self,
        c: &mut Canvas<'_>,
        control: Control<'_>,
        focused: bool,
        scale: u32,
        pal: Palette,
    ) {
        let (b, s) = (control.bounds, scale as i32);
        let body = Font::new(Size::Body, Weight::Regular, scale == 2);
        if focused {
            let ring = Rect::new(
                b.x - 4 * s,
                b.y - 4 * s,
                b.width + 8 * scale,
                b.height + 8 * scale,
            );
            c.stroke_rounded_rect(ring, 14 * scale, 2 * scale, pal.accent);
        }
        let icon = Rect::new(b.x + 12 * s, b.y + 12 * s, 20 * scale, 20 * scale);
        c.symbol(icon, control.icon.symbol(), pal.text);
        let y = b.y + (b.height as i32 - body.height() as i32) / 2;
        c.text(b.x + 40 * s, y, control.label, body, pal.text);
    }
    /// Dots, or the text while the person asks to see it, with the insertion
    /// point in view.
    fn draw_password(
        &self,
        c: &mut Canvas<'_>,
        b: Rect,
        text_y: i32,
        font: Font,
        scale: u32,
        pal: Palette,
    ) {
        let s = scale as i32;
        let available = b.width - 20 * scale;
        let left = b.x + 12 * s;
        let end = if self.revealed {
            let mut text = self.flow.password_to_show();
            while font.measure(text) > available {
                text = &text[text.chars().next().map_or(0, char::len_utf8)..];
            }
            c.text(left, text_y, text, font, pal.text);
            left + font.measure(text) as i32
        } else {
            let dots = (self.flow.password_len() as u32).min(available / (14 * scale)) as i32;
            for n in 0..dots {
                let y = b.y + (b.height as i32 - 8 * s) / 2;
                let dot = Rect::new(left + 14 * n * s, y, 8 * scale, 8 * scale);
                c.rounded_rect(dot, 4 * scale, pal.text);
            }
            left + 14 * dots * s
        };
        if self.focus == 0 && self.enabled(0) {
            c.line(end, b.y + 12 * s, end, b.y + 32 * s, scale, pal.text);
        }
    }

    fn draw_footer(&self, c: &mut Canvas<'_>, p: Rect, height: u32, scale: u32, k: Chrome) {
        let s = scale as i32;
        let pal = k.palette;
        let small = Font::new(Size::Small, Weight::Regular, scale == 2);
        if !self.notice().is_empty() && !self.sign_in_form() {
            let at = self.notice_bounds(p, scale);
            c.text(at.x, at.y, self.notice(), small, k.danger);
        }
        if asks_text(self.page) && self.keyboard.is_some() {
            // The panel fills the room above the board.
            return;
        }
        // A broker that opens the session itself checks accounts: no preview.
        if self.broker.activate_waits() {
            return;
        }
        c.icon(
            Rect::new(24 * s, height as i32 - 34 * s, 16 * scale, 16 * scale),
            Icon::Shield,
            pal.muted,
            scale,
        );
        c.text(
            52 * s,
            height as i32 - 34 * s,
            UI.guest_warning,
            small,
            pal.muted,
        );
    }
}

/// Where the power controls of the entry pages and their focus ring can be.
pub(crate) fn power_area(width: u32, height: u32, scale: u32) -> Rect {
    let top = height.saturating_sub(92 * scale);
    Rect::new((width / 2) as i32, top as i32, width / 2, 60 * scale)
}

pub(crate) fn search_close(p: Rect, scale: u32) -> Rect {
    let s = scale as i32;
    let inset = if p.height >= 404 * scale { 32 } else { 8 };
    Rect::new(
        p.x + p.width as i32 - 76 * s,
        p.y + inset * s,
        44 * scale,
        44 * scale,
    )
}

/// Elide only the painted name. Selection and SEM1 retain the complete profile.
pub(crate) fn entry_label(
    c: &mut Canvas<'_>,
    x: i32,
    y: i32,
    label: &str,
    font: Font,
    ink: u32,
    width: u32,
) {
    if !c.bounds().intersects(Rect::new(x, y, width, font.height())) {
        return;
    }
    let limit = width * 64;
    let suffix = font.advance_64('…');
    let mut advance = 0;
    let mut end = 0;
    for (offset, ch) in label.char_indices() {
        advance += font.advance_64(ch);
        if advance > limit {
            let prefix = &label[..end];
            c.text(x, y, prefix, font, ink);
            c.text(x + font.measure(prefix) as i32, y, "…", font, ink);
            return;
        }
        if advance + suffix <= limit {
            end = offset + ch.len_utf8();
        }
    }
    c.text(x, y, label, font, ink);
}

/// Orbital G7. The keycap is an action hint within the row's single hit target.
pub(crate) fn draw_selected_result(c: &mut Canvas<'_>, row: Rect, scale: u32, pal: Palette) {
    c.rounded_rect(row, 12 * scale, pal.accent_soft);
    c.stroke_rounded_rect(row, 12 * scale, 2 * scale, pal.accent);
    let font = Font::new(Size::Small, Weight::Regular, scale == 2);
    let width = font.measure(UI.enter_key) + 16 * scale;
    let height = 24 * scale;
    if width + 14 * scale > row.width || height > row.height || font.height() > height {
        return;
    }
    let cap = Rect::new(
        row.x + (row.width - 14 * scale - width) as i32,
        row.y + ((row.height - height) / 2) as i32,
        width,
        height,
    );
    c.stroke_rounded_rect(cap, 6 * scale, scale, pal.muted);
    c.text(
        cap.x + 8 * scale as i32,
        cap.y + ((height - font.height()) / 2) as i32,
        UI.enter_key,
        font,
        pal.muted,
    );
}

/// Copies the part of `area` inside the canvas from row-major `pixels`.
pub(crate) fn blit(c: &mut Canvas<'_>, area: Rect, pixels: &[u32]) {
    let b = c.bounds();
    let (left, top) = (b.x.max(area.x), b.y.max(area.y));
    let right = (b.x + b.width as i32).min(area.x + area.width as i32);
    let bottom = (b.y + b.height as i32).min(area.y + area.height as i32);
    for y in top..bottom {
        let row = (y - area.y) as usize * area.width as usize;
        for x in left..right {
            if let Some(&color) = pixels.get(row + (x - area.x) as usize) {
                c.pixel(x, y, color);
            }
        }
    }
}
fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}
fn character(key: PhysicalKey) -> Option<u8> {
    use PhysicalKey::*;
    Some(match key {
        A => b'a',
        B => b'b',
        C => b'c',
        D => b'd',
        E => b'e',
        F => b'f',
        G => b'g',
        H => b'h',
        I => b'i',
        J => b'j',
        K => b'k',
        L => b'l',
        M => b'm',
        N => b'n',
        O => b'o',
        P => b'p',
        Q => b'q',
        R => b'r',
        S => b's',
        T => b't',
        U => b'u',
        V => b'v',
        W => b'w',
        X => b'x',
        Y => b'y',
        Z => b'z',
        Digit0 => b'0',
        Digit1 => b'1',
        Digit2 => b'2',
        Digit3 => b'3',
        Digit4 => b'4',
        Digit5 => b'5',
        Digit6 => b'6',
        Digit7 => b'7',
        Digit8 => b'8',
        Digit9 => b'9',
        Space => b' ',
        _ => return None,
    })
}

#[cfg(test)]
mod visual_interaction_tests {
    use super::*;
    fn press(s: &mut Shell, key: PhysicalKey) -> Command {
        s.key(
            KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: Default::default(),
            },
            1280,
            720,
            1,
        )
        .command
    }
    #[test]
    fn menu_detail_never_underflows_on_narrow_panels() {
        let shell = Shell::new(false);
        for scale in [1, 2] {
            for width in [0u32, 1, 47, 48, 95] {
                let panel = Rect::new(0, 0, width * scale, 100 * scale);
                let detail = shell.menu_detail_bounds(panel, scale);
                assert_eq!(detail.width, width.saturating_sub(48) * scale);
            }
        }
    }
    #[test]
    fn search_controls_collapse_without_wrapping_on_narrow_panels() {
        let mut shell = Shell::new(false);
        shell.open(Page::Search);
        for scale in [1, 2] {
            for width in [1u32, 48, 71, 72, 73, 120] {
                let controls = shell.controls(width * scale, 720 * scale, scale);
                assert!(controls[0].is_some() && controls[1].is_some());
                for control in controls.into_iter().flatten() {
                    assert_eq!(control.bounds.width, width.saturating_sub(72) * scale);
                }
            }
        }
    }

    #[test]
    fn compact_search_keeps_the_first_action_and_notice_clear_of_the_keyboard() {
        for s in [1, 2] {
            for h in [500, 520, 521, 540, 720, 900] {
                let (w, h) = (800 * s, h * s);
                let mut shell = Shell::new(false);
                shell.open(Page::Search);
                shell.keyboard = Some(Layout::Abc);
                let p = shell.panel(w, h, s);
                let close = search_close(p, s);
                let rows = shell.controls(w, h, s);
                assert!(rows[1].is_some());
                let mut bottom = close.y as u32 + close.height;
                for row in rows.into_iter().flatten() {
                    let r = row.bounds;
                    assert!(r.y as u32 >= bottom);
                    bottom = r.y as u32 + r.height;
                }
                assert!(bottom + 26 * s <= p.y as u32 + p.height);
                assert!(
                    p.y as u32 + p.height + 44 * s
                        <= shell.keyboard(w, h, s).unwrap().bounds().y as u32
                );
                let xy = (close.x as u32 + 22 * s, close.y as u32 + 22 * s);
                shell.mouse(xy, true, true, w, h, s);
                shell.mouse(xy, false, false, w, h, s);
                assert_eq!(shell.page(), Page::Desktop);
                assert!(shell.keyboard(w, h, s).is_none());
            }
        }
    }

    #[test]
    fn search_field_click_edits_and_enter_launches_current_result() {
        let mut shell = Shell::new(false);
        shell.open(Page::Search);
        let field = shell.controls(1280, 720, 1)[0].unwrap();
        let point = ((field.bounds.x + 8) as u32, (field.bounds.y + 8) as u32);
        assert_eq!(
            shell.mouse(point, true, true, 1280, 720, 1).command,
            Command::None
        );
        assert_eq!(
            shell.mouse(point, false, false, 1280, 720, 1).command,
            Command::None
        );
        assert_eq!(shell.page(), Page::Search);
        for key in [PhysicalKey::R, PhysicalKey::E, PhysicalKey::K] {
            press(&mut shell, key);
        }
        assert_eq!(shell.query(), "rek");
        assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::Activate(1));
        assert_eq!(shell.page(), Page::Desktop);
    }
    #[test]
    fn session_rows_shut_down_and_restart() {
        let mut shell = Shell::new(false);
        shell.open(Page::Session);
        for (row, command) in [(3, Command::Shutdown), (4, Command::Restart)] {
            shell.focus = row;
            assert_eq!(press(&mut shell, PhysicalKey::Enter), command);
        }
    }
    #[test]
    fn search_result_for_a_closed_app_does_not_activate_it() {
        let mut shell = Shell::new(false);
        shell.closed[1] = true;
        shell.open(Page::Search);
        for key in [PhysicalKey::R, PhysicalKey::E, PhysicalKey::K] {
            press(&mut shell, key);
        }
        assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::None);
        assert_eq!(shell.page(), Page::Search);
        assert_eq!(shell.notice.as_str(), UI.closed);
    }
    #[test]
    fn search_tab_reaches_results_and_reverse_tab_returns_to_field() {
        let mut shell = Shell::new(false);
        shell.open(Page::Search);
        assert_eq!(shell.focus, 0);
        press(&mut shell, PhysicalKey::Tab);
        assert_eq!(shell.focus, 1);
        shell.key(
            KeyboardEvent {
                key: PhysicalKey::Tab,
                action: KeyAction::Press,
                modifiers: ui_core::KeyboardModifiers {
                    left_shift: true,
                    ..Default::default()
                },
            },
            1280,
            720,
            1,
        );
        assert_eq!(shell.focus, 0);
        assert_eq!(press(&mut shell, PhysicalKey::Enter), Command::Activate(0));
    }
    #[test]
    fn header_zones_open_search_and_session_only() {
        // The status band between them belongs to the Alt+N panel
        // (Scene::desktop_control_at); the shell consumes a stray press there.
        for (w, h, sc) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
            for (x, page, changed) in [
                (179 * sc, Page::Search, true),
                (180 * sc, Page::Desktop, false),
                (299 * sc, Page::Desktop, false),
                (w - 100 * sc, Page::Desktop, false),
                (w - 60 * sc + 1, Page::Session, true),
                (w - 1, Page::Session, true),
            ] {
                let mut shell = Shell::new(false);
                let effect = shell.mouse((x, 20 * sc), true, true, w, h, sc);
                assert_eq!(
                    (
                        effect.consumed,
                        effect.changed,
                        effect.command,
                        shell.page()
                    ),
                    (true, changed, Command::None, page),
                    "x={x} at {w}x{h}@{sc}"
                );
            }
        }
    }
    #[test]
    fn repeat_moves_focus_but_never_activates() {
        let repeat = |s: &mut Shell, key| {
            s.key(
                KeyboardEvent {
                    key,
                    action: KeyAction::Repeat,
                    modifiers: Default::default(),
                },
                1280,
                720,
                1,
            )
        };
        let mut shell = Shell::new(false);
        shell.open(Page::Search);
        // A held Tab keeps moving focus (B8 keeps navigation repeat).
        repeat(&mut shell, PhysicalKey::Tab);
        assert_eq!(shell.focus, 1);
        // A repeated Enter is consumed without activating or leaving the page.
        let effect = repeat(&mut shell, PhysicalKey::Enter);
        assert_eq!(effect, Effect::take(true, Command::None));
        assert_eq!(shell.page(), Page::Search);
        assert_eq!(shell.focus, 1);
    }
}
#[cfg(test)]
mod orbitaal_contrast {
    use super::*;
    fn luminance(color: u32) -> f64 {
        let linear = |shift: u32| {
            let c = f64::from((color >> shift) & 255) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
    }
    fn ratio(a: u32, b: u32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn shell_text_and_lines_meet_wcag_on_orbitaal_surfaces() {
        // Header, lock/backdrop, panel, controls (unfocused, focused) and dock.
        let surfaces = [
            P.background,
            P.desktop_start,
            P.surface,
            RAISED,
            P.accent_soft,
            DOCK_BAR,
        ];
        for bg in surfaces {
            for text in [P.text, P.muted, opaque(dark::COLOR_DANGER)] {
                assert!(ratio(text, bg) >= 4.5, "text {text:06x} on {bg:06x}");
            }
            for line in [P.accent, DOCK_ICON, DOCK_MARKER] {
                assert!(ratio(line, bg) >= 3.0, "line {line:06x} on {bg:06x}");
            }
        }
    }
}

#[cfg(test)]
mod profile_input_tests {
    use super::*;
    use crate::session::{AuthContext, BrokerTicket, RetryPolicy, AUTH_TIMEOUT_MS};
    use std::{string::String, vec::Vec};
    use ui_core::KeyboardModifiers;

    #[derive(Default)]
    struct PendingBroker {
        attempts: usize,
        translated: bool,
        /// Refuses the request at once instead of leaving it pending.
        refuse: Option<AuthFailure>,
        /// Refuses a granted ticket; without it no test may reach activation.
        refuse_ticket: Option<AuthFailure>,
        /// Refuses a new password at once.
        refuse_renewal: Option<AuthFailure>,
        /// Activation only sends, so a ticket is never refused at once.
        waits: bool,
        activations: usize,
        locks: usize,
        /// What asking for the accounts returns; `None` for no list.
        list: Option<Result<(), AuthFailure>>,
        /// The service checks a recovery key as well.
        recovers: bool,
        /// The last secret of a request, and the new passwords.
        typed: Vec<u8>,
        renewed: Vec<Vec<u8>>,
    }

    impl AuthBroker for PendingBroker {
        fn list_accounts(&mut self) -> Result<(), AuthFailure> {
            self.list.unwrap_or(Err(AuthFailure::Unavailable))
        }
        fn method_available(&self, _: AccountId, method: AuthMethod) -> bool {
            method == AuthMethod::Password || self.recovers && method == AuthMethod::RecoveryMethod
        }
        fn renew(
            &mut self,
            _: AuthRequest,
            _: &BrokerTicket,
            password: &[u8],
        ) -> Result<(), AuthFailure> {
            self.renewed.push(password.to_vec());
            self.refuse_renewal.map_or(Ok(()), Err)
        }

        fn begin(&mut self, _: AuthRequest, input: &[u8]) -> Result<(), AuthFailure> {
            self.attempts += 1;
            self.typed = input.to_vec();
            self.translated = input == b"Aa!?.";
            self.refuse.map_or(Ok(()), Err)
        }

        fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
            self.activations += 1;
            if self.waits {
                return Ok(());
            }
            Err(self
                .refuse_ticket
                .expect("a pending request cannot grant access"))
        }

        fn activate_waits(&self) -> bool {
            self.waits
        }

        fn lock(&mut self) {
            self.locks += 1;
        }
    }

    fn entry() -> Shell<PendingBroker> {
        let mut shell =
            Shell::with_services(true, PendingBroker::default(), UnavailableEnrolment, &[]);
        shell
            .flow
            .select_account(Account::LocalUser(AccountId::new(1).unwrap()))
            .unwrap();
        shell.open(Page::Auth);
        shell
    }

    fn type_key(shell: &mut Shell<PendingBroker>, key: PhysicalKey, modifiers: KeyboardModifiers) {
        shell.key(
            KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers,
            },
            1280,
            720,
            1,
        );
    }

    #[test]
    fn local_feedback_respects_an_active_retry_notice() {
        let modifiers = KeyboardModifiers::default();
        for locked in [false, true] {
            for (page, tabs, feedback) in [
                (Page::Capability, 1, UI.service_missing),
                (Page::Search, 0, UI.search_empty),
            ] {
                let mut shell = entry();
                if locked {
                    type_key(&mut shell, PhysicalKey::A, modifiers);
                    shell.submit();
                }
                if page != Page::Auth {
                    shell.open(page);
                }
                if locked {
                    let request = shell.auth_request().unwrap();
                    assert!(shell.broker_reply(BrokerReply::denied(
                        request,
                        AuthFailure::TemporarilyLocked(crate::session::RetryPolicy::new(10_000)),
                    )));
                    assert!(shell.notice().starts_with(UI.retry_prefix));
                }
                if page == Page::Search {
                    for _ in 0..4 {
                        type_key(&mut shell, PhysicalKey::A, modifiers);
                    }
                    assert!(shell.results()[0].is_none());
                } else {
                    for _ in 0..tabs {
                        type_key(&mut shell, PhysicalKey::Tab, modifiers);
                    }
                    type_key(&mut shell, PhysicalKey::Enter, modifiers);
                }
                if locked {
                    assert!(shell.notice().starts_with(UI.retry_prefix));
                } else {
                    assert_eq!(shell.notice(), feedback);
                }
            }
        }
    }

    #[test]
    fn late_lockout_notice_survives_local_and_deferred_settings_changes() {
        for connected in [false, true] {
            let mut shell = entry();
            type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
            shell.submit();
            let request = shell.auth_request().unwrap();
            shell.open(Page::Settings);
            if connected {
                shell.connect_settings(42, 1, 100, 0);
            }
            assert!(shell.broker_reply(BrokerReply::denied(
                request,
                AuthFailure::TemporarilyLocked(crate::session::RetryPolicy::new(10_000)),
            )));
            assert!(shell.notice().starts_with(UI.retry_prefix));
            // Reach Motion, Pointer size and Keep visible through Settings.
            for tabs in [9, 5, 1, 1] {
                for _ in 0..tabs {
                    type_key(&mut shell, PhysicalKey::Tab, KeyboardModifiers::default());
                }
                type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
                assert!(shell.notice().starts_with(UI.retry_prefix));
            }
            assert_eq!(shell.unsaved, connected);
            assert_eq!(shell.reduced_motion, connected);
            let expected = if connected {
                (settings::PointerSize::Standard, false)
            } else {
                (settings::PointerSize::Large, true)
            };
            assert_eq!(shell.pointer, expected);
            assert!(shell.flow.identity().is_none());
        }
    }

    #[test]
    fn immediate_retry_after_timeout_uses_the_accepted_monotonic_time() {
        let mut shell = entry();
        shell.advance_time(15);
        type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
        shell.submit();
        let deadline = shell.flow.pending_request().unwrap().deadline_ms();
        assert!(shell.advance_time(deadline));
        assert_eq!(shell.held_secret_bytes(), 0);
        type_key(&mut shell, PhysicalKey::B, KeyboardModifiers::default());
        shell.submit();
        assert_eq!(shell.broker.attempts, 2);
        assert_eq!(
            shell.flow.pending_request().unwrap().deadline_ms(),
            deadline + AUTH_TIMEOUT_MS
        );
        assert!(shell.advance_time(deadline - 1));
        assert_eq!(shell.now_ms, deadline);
        assert!(shell.flow.pending_request().is_none());
        assert!(shell.flow.identity().is_none());
    }

    #[test]
    fn profile_input_uses_shift_caps_and_punctuation_without_typing_shortcuts() {
        use PhysicalKey::*;
        let mut shell = entry();
        let caps = KeyboardModifiers {
            caps_lock: true,
            ..Default::default()
        };
        let shift = KeyboardModifiers {
            left_shift: true,
            ..Default::default()
        };
        type_key(&mut shell, A, caps);
        type_key(
            &mut shell,
            A,
            KeyboardModifiers {
                right_shift: true,
                ..caps
            },
        );
        type_key(&mut shell, Digit1, shift);
        type_key(&mut shell, Slash, shift);
        type_key(&mut shell, Period, caps);
        type_key(
            &mut shell,
            C,
            KeyboardModifiers {
                left_control: true,
                ..shift
            },
        );
        shell.submit();
        assert!(shell.broker.translated);
        assert_eq!(shell.held_secret_bytes(), 0);
        assert!(shell.flow.identity().is_none());
    }

    /// Unlock follows the field and the eye.
    const SUBMIT: usize = 2;

    /// Types one byte, moves to the button and presses it.
    fn submit_with_button(shell: &mut Shell<PendingBroker>) -> AuthRequest {
        type_key(shell, PhysicalKey::A, KeyboardModifiers::default());
        for key in [PhysicalKey::Tab, PhysicalKey::Tab, PhysicalKey::Enter] {
            type_key(shell, key, KeyboardModifiers::default());
        }
        assert_eq!((shell.focus(), shell.notice()), (SUBMIT, UI.checking));
        shell.auth_request().unwrap()
    }

    #[test]
    fn each_failure_has_its_own_text_and_keeps_the_screen_locked() {
        // The last column is the focus after the reply.
        for (failure, text, focus) in [
            (AuthFailure::Denied, UI.wrong_password, 0),
            (AuthFailure::TimedOut, UI.sign_in_timeout, 0),
            (AuthFailure::Cancelled, "", SUBMIT),
            (AuthFailure::Unavailable, UI.sign_in_unavailable, SUBMIT),
            (AuthFailure::HardwareUnavailable, UI.sign_in_no_chip, 0),
            (
                AuthFailure::HardwareRemoved,
                UI.sign_in_chip_removed,
                SUBMIT,
            ),
            (AuthFailure::ServiceFailure, UI.sign_in_failed, SUBMIT),
            (AuthFailure::InvalidReply, UI.sign_in_failed, SUBMIT),
        ] {
            for at_once in [false, true] {
                let mut shell = entry();
                if at_once {
                    shell.broker.refuse = Some(failure);
                    use PhysicalKey::*;
                    for key in [A, Tab, Tab, Enter] {
                        type_key(&mut shell, key, KeyboardModifiers::default());
                    }
                } else {
                    let request = submit_with_button(&mut shell);
                    assert!(shell.broker_reply(BrokerReply::denied(request, failure)));
                }
                assert_eq!(shell.broker.attempts, 1);
                assert_eq!(shell.page(), Page::Auth, "{failure:?}");
                assert_eq!(shell.notice(), text, "{failure:?}");
                let ends = match failure {
                    AuthFailure::Unavailable => !at_once,
                    AuthFailure::HardwareRemoved => true,
                    _ => false,
                };
                assert_eq!(shell.flow.phase() == Phase::Unavailable, ends);
                // Then the page offers only a restart and to shut down.
                let actions = shell
                    .controls(1280, 720, 1)
                    .map(|c| c.map_or(0, |c| c.action));
                assert_eq!(actions[..3] == [13, 12, 0], ends, "{failure:?}");
                assert_eq!(shell.focus(), if ends { 3 } else { focus }, "{failure:?}");
                assert_eq!(shell.flow.password_len(), 0, "{failure:?}");
                assert!(shell.auth_request().is_none() && shell.flow.identity().is_none());
            }
        }
    }

    #[test]
    fn a_missed_deadline_returns_to_the_password_field() {
        let mut shell = entry();
        let deadline = submit_with_button(&mut shell).deadline_ms();
        assert!(shell.advance_time(deadline));
        assert_eq!(shell.page(), Page::Auth);
        assert_eq!(shell.notice(), UI.sign_in_timeout);
        assert_eq!(shell.focus(), 0);
        assert!((0..=SUBMIT).all(|index| shell.enabled(index)));
        assert_eq!(shell.flow.password_len(), 0);
    }

    #[test]
    fn a_service_failure_is_retried_only_by_the_person() {
        let mut shell = entry();
        let request = submit_with_button(&mut shell);
        shell.broker_reply(BrokerReply::denied(request, AuthFailure::ServiceFailure));
        for now in [1, 1_000, AUTH_TIMEOUT_MS, 10 * AUTH_TIMEOUT_MS] {
            assert!(!shell.advance_time(now));
        }
        assert_eq!(shell.broker.attempts, 1);
        assert!(shell.auth_request().is_none());
        assert_eq!(shell.notice(), UI.sign_in_failed);
        // The person can start a new attempt.
        shell.focus = 0;
        submit_with_button(&mut shell);
        assert_eq!(shell.broker.attempts, 2);
    }

    #[test]
    fn a_repeated_refusal_is_a_new_change() {
        for (failure, text) in [
            (AuthFailure::Denied, UI.wrong_password),
            (AuthFailure::ServiceFailure, UI.sign_in_failed),
        ] {
            let mut shell = entry();
            shell.broker.refuse = Some(failure);
            for _ in 0..2 {
                shell.focus = 0;
                type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
                assert_eq!(shell.notice(), "", "{failure:?}");
                type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
                assert_eq!(shell.notice(), text);
            }
            assert_eq!(shell.broker.attempts, 2);
        }
        // Typing does not hide the state of a request that is still running.
        let mut shell = entry();
        type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
        type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
        type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
        assert_eq!(shell.notice(), UI.checking);

        // Nor does a key that the field did not take.
        let mut shell = Shell::new(true);
        shell.activate(3);
        for key in [PhysicalKey::Enter, PhysicalKey::A] {
            type_first_use(&mut shell, key);
            assert_eq!(shell.notice(), UI.sign_in_unavailable);
        }

        for (confirm, text) in [
            (PhysicalKey::A, UI.password_length),
            (PhysicalKey::B, UI.password_mismatch),
        ] {
            let mut shell = Shell::new(true);
            shell.open(Page::Password);
            for _ in 0..2 {
                for key in [PhysicalKey::A, PhysicalKey::Tab, confirm] {
                    type_first_use(&mut shell, key);
                    assert_eq!(shell.notice(), "");
                }
                type_first_use(&mut shell, PhysicalKey::Enter);
                assert_eq!(shell.notice(), text);
            }
        }
    }

    fn ticket() -> BrokerTicket {
        BrokerTicket::from_broker([1; 32]).unwrap()
    }

    /// A shell whose activation was sent and waits for its outcome.
    fn opening() -> (Shell<PendingBroker>, AuthRequest) {
        let mut shell = entry();
        shell.broker.waits = true;
        let request = submit_with_button(&mut shell);
        assert!((0..=SUBMIT).all(|index| !shell.enabled(index)));
        assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
        // The ticket is used in the turn it arrives, before any frame.
        assert_eq!(shell.broker.activations, 1);
        assert_eq!(shell.page(), Page::Unlocking);
        (shell, request)
    }

    /// Presses the button of `action`, as Tab and Enter do.
    fn press_action(shell: &mut Shell<PendingBroker>, action: u8) {
        shell.focus = shell
            .controls(1280, 720, 1)
            .iter()
            .flatten()
            .position(|control| control.action == action)
            .expect("the button is on this page");
        type_key(shell, PhysicalKey::Enter, KeyboardModifiers::default());
        shell.key(
            KeyboardEvent {
                key: PhysicalKey::Enter,
                action: KeyAction::Release,
                modifiers: KeyboardModifiers::default(),
            },
            1280,
            720,
            1,
        );
    }
    fn enter(shell: &mut Shell<PendingBroker>, text: &str) {
        for byte in text.bytes() {
            let action = shell.field_action(shell.focus).unwrap();
            shell.edit_field(action, false, Some(byte));
        }
    }
    /// The recovery key was typed at sign-in and waits for its answer.
    fn recovering() -> (Shell<PendingBroker>, AuthRequest) {
        let mut shell = entry();
        shell.broker.recovers = true;
        shell.broker.waits = true;
        press_action(&mut shell, 36);
        assert_eq!((shell.page(), shell.focus()), (Page::ResetKey, 0));
        // Groups are typed without lines, in either case; O and I are 0 and 1.
        enter(&mut shell, "aib0123456789ABCDEFGHJKMNPQRSTV");
        press_action(&mut shell, 16);
        assert_eq!(shell.broker.attempts, 0);
        assert_eq!((shell.focus(), shell.notice()), (7, UI.reset_key_short));
        enter(&mut shell, "W");
        press_action(&mut shell, 16);
        assert_eq!(shell.broker.typed, b"A1B0123456789ABCDEFGHJKMNPQRSTVW");
        assert_eq!(shell.notice(), UI.checking);
        // Nothing can change or be sent twice while the service checks it.
        assert!((0..=GROUPS).all(|index| !shell.enabled(index)));
        let request = shell.auth_request().unwrap();
        assert_eq!(request.method(), AuthMethod::RecoveryMethod);
        (shell, request)
    }
    /// The page for a new password, with the same password typed twice.
    fn renewing() -> (Shell<PendingBroker>, AuthRequest) {
        let (mut shell, request) = recovering();
        assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
        assert_eq!(shell.page(), Page::ResetPassword);
        // Nothing is open, and the typed key is gone.
        assert_eq!((shell.broker.activations, shell.flow.identity()), (0, None));
        assert!(shell.blocks_apps() && shell.recovery_copy.iter().all(|g| g.bytes == [0; 4]));
        enter(&mut shell, "new secret");
        shell.focus = 1;
        enter(&mut shell, "new secret");
        (shell, request)
    }

    #[test]
    fn a_forgotten_password_is_replaced_with_the_recovery_key() {
        let (mut shell, request) = renewing();
        press_action(&mut shell, 16);
        assert_eq!(shell.broker.renewed, [b"new secret".to_vec()]);
        assert_eq!((shell.page(), shell.secret.len), (Page::Unlocking, 0));
        // Only the answer of the service opens the session, with its own ticket.
        assert_eq!(shell.broker.activations, 0);
        assert!(!shell.finish_unlock());
        assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
        assert_eq!(shell.broker.activations, 1);
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        assert_eq!(shell.page(), Page::Desktop);
    }

    #[test]
    fn a_new_password_is_checked_and_can_be_left_out() {
        let (mut shell, request) = renewing();
        enter(&mut shell, "x");
        press_action(&mut shell, 16);
        assert_eq!(shell.notice(), UI.password_mismatch);
        assert_eq!((shell.page(), shell.confirm.len), (Page::ResetPassword, 0));
        for (typed, text) in [("", UI.set_password), ("short", UI.password_length)] {
            for focus in [0, 1] {
                shell.focus = focus;
                enter(&mut shell, typed);
            }
            press_action(&mut shell, 16);
            assert_eq!(shell.notice(), text);
        }
        assert!(shell.broker.renewed.is_empty());
        press_action(&mut shell, 37);
        assert_eq!(shell.broker.activations, 1);
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
    }

    #[test]
    fn a_trial_start_keeps_the_old_password_and_still_opens() {
        let (mut shell, request) = renewing();
        press_action(&mut shell, 16);
        assert!(shell.broker_reply(BrokerReply::denied(request, AuthFailure::TrialStart)));
        assert_eq!(shell.page(), Page::ResetPassword);
        assert_eq!(shell.notice(), UI.password_after_restart);
        press_action(&mut shell, 37);
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
    }

    #[test]
    fn a_wrong_recovery_key_never_tells_which_group_is_wrong() {
        let (mut shell, request) = recovering();
        assert!(shell.broker_reply(BrokerReply::denied(request, AuthFailure::Denied)));
        assert_eq!((shell.page(), shell.focus()), (Page::ResetKey, 0));
        assert_eq!(shell.notice(), UI.reset_key_wrong);
        assert_eq!(shell.wrong_copy, None);
        // The groups stay, so that the person can compare them with the paper.
        assert!(shell.enabled(GROUPS) && shell.recovery_copy.iter().all(|g| g.len == 4));
        press_action(&mut shell, 17);
        assert_eq!(shell.page(), Page::Auth);
        assert_eq!(shell.flow.method(), AuthMethod::Password);
        assert!(shell.recovery_copy.iter().all(|g| g.bytes == [0; 4]));
        submit_with_button(&mut shell);
    }

    #[test]
    fn leaving_the_new_password_ends_the_sign_in() {
        for way in 0..4 {
            let (mut shell, request) = renewing();
            let locks = shell.broker.locks;
            match way {
                0 => press_action(&mut shell, 18),
                1 => type_key(
                    &mut shell,
                    PhysicalKey::Escape,
                    KeyboardModifiers::default(),
                ),
                2 => shell.lock(),
                _ => {
                    assert!(!shell.advance_time(crate::session::NEW_PASSWORD_MS - 1));
                    assert!(shell.advance_time(crate::session::NEW_PASSWORD_MS));
                    assert_eq!(
                        (shell.page(), shell.notice()),
                        (Page::Auth, UI.sign_in_timeout)
                    );
                }
            }
            assert!(shell.broker.locks > locks, "{way}");
            assert_eq!((shell.secret.len, shell.confirm.len), (0, 0), "{way}");
            assert!(!shell.broker_reply(BrokerReply::granted(request, ticket())));
            assert!(!shell.broker_reply(BrokerReply::opened(request)));
            assert_eq!(shell.broker.activations, 0);
            assert!(!shell.finish_unlock() && shell.blocks_apps(), "{way}");
        }
    }

    #[test]
    fn a_refused_new_password_asks_for_the_password_again() {
        let (mut shell, request) = renewing();
        press_action(&mut shell, 16);
        assert!(shell.broker_reply(BrokerReply::denied(request, AuthFailure::ServiceFailure)));
        assert_eq!(
            (shell.page(), shell.notice()),
            (Page::Auth, UI.sign_in_failed)
        );
        assert_eq!(shell.flow.method(), AuthMethod::Password);
        assert_eq!(shell.broker.activations, 0);
    }

    #[test]
    fn a_refusal_that_a_password_cannot_solve_says_so_and_never_asks_for_the_key() {
        for (failure, text, ends) in [
            (AuthFailure::HardwareRemoved, UI.sign_in_chip_removed, true),
            (AuthFailure::HardwareUnavailable, UI.sign_in_no_chip, false),
            (AuthFailure::ChipLocked, UI.sign_in_chip_locked, false),
            (AuthFailure::StartChanged, UI.sign_in_start_changed, true),
            (AuthFailure::DriveUnavailable, UI.drive_silent, false),
            // Another account may still be whole.
            (AuthFailure::RecordsDamaged, UI.sign_in_damaged, false),
        ] {
            let mut shell = entry();
            let request = submit_with_button(&mut shell);
            assert!(shell.broker_reply(BrokerReply::denied(request, failure)));
            assert_eq!((shell.page(), shell.notice()), (Page::Auth, text));
            assert_eq!(shell.ended(), ends, "{failure:?}");
            let controls = shell.controls(1280, 720, 1);
            let has = |action| controls.iter().flatten().any(|c| c.action == action);
            assert!(has(12) && has(13), "{failure:?}");
            if !ends && failure != AuthFailure::RecordsDamaged {
                // The next attempt needs no restart.
                assert_eq!(shell.focus(), 0, "{failure:?}");
                let request = submit_with_button(&mut shell);
                assert!(shell.broker_reply(BrokerReply::denied(request, AuthFailure::Denied)));
                assert_eq!(shell.notice(), UI.wrong_password, "{failure:?}");
            }
        }
    }

    #[test]
    fn a_forgotten_password_gets_an_honest_answer_without_a_recovery_start() {
        let mut shell = entry();
        press_action(&mut shell, 36);
        assert_eq!(shell.page(), Page::Auth);
        assert_eq!(shell.notice(), UI.forgot_not_yet);
        assert_eq!(shell.flow.method(), AuthMethod::Password);
        // The person can still remember it.
        shell.focus = 0;
        submit_with_button(&mut shell);
    }

    #[test]
    fn the_answer_about_a_forgotten_password_can_be_read_during_a_lockout() {
        let mut shell = locked_out(60_000);
        shell.advance_time(20_000);
        assert!(shell.counting_down());
        press_action(&mut shell, 36);
        shell.advance_time(20_100);
        assert_eq!(shell.notice(), UI.forgot_not_yet);
        shell.advance_time(20_000 + STOP_NOTICE_MS);
        assert!(shell.counting_down() && shell.notice() != UI.forgot_not_yet);
    }

    #[test]
    fn a_refusal_while_the_new_password_is_chosen_leaves_that_page() {
        for reply in [
            |request| BrokerReply::denied(request, AuthFailure::ServiceFailure),
            |request| BrokerReply::granted(request, ticket()),
        ] {
            let (mut shell, request) = renewing();
            assert!(shell.broker_reply(reply(request)));
            assert_eq!(
                (shell.page(), shell.notice()),
                (Page::Auth, UI.sign_in_failed)
            );
            assert_eq!((shell.secret.len, shell.confirm.len), (0, 0));
            assert_eq!(shell.flow.method(), AuthMethod::Password);
        }
    }

    #[test]
    fn a_trial_start_that_refuses_at_once_keeps_the_ticket() {
        let (mut shell, request) = renewing();
        shell.broker.refuse_renewal = Some(AuthFailure::TrialStart);
        press_action(&mut shell, 16);
        assert_eq!(shell.page(), Page::ResetPassword);
        assert_eq!(shell.notice(), UI.password_after_restart);
        assert_eq!((shell.secret.len, shell.confirm.len), (0, 0));
        press_action(&mut shell, 37);
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
    }

    #[test]
    fn the_typed_recovery_key_is_no_text_for_a_screen_reader() {
        let mut shell = entry();
        shell.broker.recovers = true;
        press_action(&mut shell, 36);
        enter(&mut shell, "a1b0");
        assert_eq!(shell.field(0), Some(Field::Secure { filled: true }));
        assert_eq!(shell.field(1), Some(Field::Secure { filled: false }));
    }

    #[test]
    fn every_refusal_fits_its_line() {
        let body = Font::new(Size::Body, Weight::Regular, false);
        let small = Font::new(Size::Small, Weight::Regular, false);
        for text in [UI.forgot_not_yet, UI.sign_in_damaged] {
            assert!(body.measure(text) <= 464, "{text}");
        }
        for text in [
            UI.choose_password_first,
            UI.reset_password_why,
            UI.reset_key_why,
        ] {
            assert!(body.measure(text) <= 512, "{text}");
        }
        for text in [
            UI.sign_in_chip_locked,
            UI.sign_in_start_changed,
            UI.drive_silent,
            UI.setup_after_restart,
            UI.setup_no_chip,
            UI.setup_start_changed,
            UI.recovery_time,
            UI.password_after_restart,
        ] {
            assert!(small.measure(text) <= 488, "{text}");
        }
    }

    #[test]
    fn a_replaced_display_starts_without_the_password_and_drops_old_answers() {
        let start = |display: u64| {
            let mut shell = entry();
            // The adapter gives every display its own number.
            shell.flow = SessionFlow::with_context(
                AuthContext::new(1, display, AuthPurpose::Login).unwrap(),
            );
            let user = Account::LocalUser(AccountId::new(1).unwrap());
            shell.flow.select_account(user).unwrap();
            shell.advance_time(1_000);
            shell
        };
        let before = submit_with_button(&mut start(1));
        // The new process gives its first request the same number at the same time.
        let mut shell = start(2);
        assert!(!shell.broker_reply(BrokerReply::granted(before, ticket())));
        let now = submit_with_button(&mut shell);
        assert_eq!(now.id(), before.id());
        assert!(!shell.broker_reply(BrokerReply::granted(before, ticket())));
        assert!(!shell.broker_reply(BrokerReply::denied(before, AuthFailure::Denied)));
        assert_eq!(
            (shell.auth_request(), shell.broker.activations),
            (Some(now), 0)
        );
    }

    #[test]
    fn a_granted_ticket_that_fails_returns_to_entry() {
        for scenario in 0..3 {
            let (mut shell, text) = if scenario == 0 {
                let mut shell = entry();
                shell.broker.refuse_ticket = Some(AuthFailure::ServiceFailure);
                let request = submit_with_button(&mut shell);
                assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
                (shell, UI.sign_in_failed)
            } else {
                let (mut shell, request) = opening();
                assert!(!shell.finish_unlock());
                if scenario == 1 {
                    let reply = BrokerReply::denied(request, AuthFailure::ServiceFailure);
                    assert!(shell.broker_reply(reply));
                    (shell, UI.sign_in_failed)
                } else {
                    assert!(!shell.advance_time(AUTH_TIMEOUT_MS - 1));
                    assert!(shell.advance_time(AUTH_TIMEOUT_MS));
                    assert!(!shell.broker_reply(BrokerReply::opened(request)));
                    (shell, UI.sign_in_timeout)
                }
            };
            assert_eq!((shell.page(), shell.notice()), (Page::Auth, text));
            // An immediate refusal never left the page, so Sign in keeps focus.
            assert_eq!(shell.focus(), if scenario == 0 { SUBMIT } else { 0 });
            assert_eq!(shell.flow.password_len(), 0);
            assert!((0..=SUBMIT).all(|index| shell.enabled(index)));
            assert!(shell.flow.identity().is_none() && !shell.finish_unlock());
            assert_eq!(shell.broker.attempts, 1);
        }
    }

    #[test]
    fn the_desktop_waits_for_the_opened_reply_and_for_the_frames() {
        let (mut shell, request) = opening();
        for _ in 0..3 {
            assert!(!shell.finish_unlock());
            assert_eq!(shell.page(), Page::Unlocking);
        }
        assert!(shell.flow.identity().is_none());
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert_eq!(shell.page(), Page::Unlocking);
        assert!(shell.finish_unlock());
        assert_eq!(shell.page(), Page::Desktop);
        assert!(!shell.broker_reply(BrokerReply::opened(request)));

        // A second ticket, and a session that opens without one, stay locked.
        let (mut shell, request) = opening();
        assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
        assert_eq!(
            (shell.page(), shell.notice()),
            (Page::Auth, UI.sign_in_failed)
        );
        let mut shell = entry();
        let request = submit_with_button(&mut shell);
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert_eq!(
            (shell.page(), shell.notice()),
            (Page::Auth, UI.sign_in_failed)
        );
        assert!(!shell.finish_unlock());
    }

    #[test]
    fn a_new_display_needs_both_the_sign_in_and_init() {
        let mut shell = entry();
        shell.hold();
        assert!(shell.release());
        assert_eq!(shell.page(), Page::Lock);
        // A service that has not given an account yet is no permission either.
        let mut shell =
            Shell::with_services(false, PendingBroker::default(), UnavailableEnrolment, &[]);
        shell.hold();
        assert!(shell.release());
        assert_eq!(shell.page(), Page::Lock);
        shell.open(Page::Users);
        assert_eq!(shell.page(), Page::Users);

        let (mut shell, request) = opening();
        shell.hold();
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert_eq!(shell.page(), Page::Unlocking);
        assert!(!shell.finish_unlock());
        assert!(shell.release());
        assert_eq!(shell.page(), Page::Unlocking);
        assert!(shell.finish_unlock());
        assert_eq!(shell.page(), Page::Desktop);
    }

    #[test]
    fn leaving_a_running_request_locks_the_service_and_ignores_its_reply() {
        let escape = |shell: &mut Shell<PendingBroker>| {
            type_key(shell, PhysicalKey::Escape, KeyboardModifiers::default())
        };
        for activating in [false, true] {
            for action in 0..3 {
                let (mut shell, request) = if activating {
                    opening()
                } else {
                    let mut shell = entry();
                    let request = submit_with_button(&mut shell);
                    (shell, request)
                };
                assert_eq!(shell.broker.locks, 0);
                match action {
                    0 => shell.lock(),
                    1 => escape(&mut shell),
                    _ => {
                        shell.activate(1);
                    }
                }
                assert!(shell.broker.locks > 0, "{activating} {action}");
                let page = shell.page();
                assert!(matches!(page, Page::Lock | Page::Users));
                for reply in [
                    BrokerReply::opened(request),
                    BrokerReply::granted(request, ticket()),
                ] {
                    assert!(!shell.broker_reply(reply));
                }
                assert_eq!(shell.page(), page);
                assert!(shell.flow.identity().is_none() && !shell.finish_unlock());
            }
        }
        // Nothing runs, so there is nothing to withdraw.
        let mut shell = entry();
        shell.activate(1);
        assert_eq!(shell.broker.locks, 0);
    }

    #[test]
    fn a_locked_session_returns_to_its_own_entry() {
        let (mut shell, request) = opening();
        shell.broker_reply(BrokerReply::opened(request));
        assert!(shell.finish_unlock());
        shell.lock();
        assert_eq!(shell.broker.locks, 1);
        let none = KeyboardModifiers::default();
        for _ in 0..2 {
            type_key(&mut shell, PhysicalKey::Enter, none);
            assert_eq!(shell.page(), Page::Auth);
            assert_eq!(shell.held_secret_bytes(), 0);
            assert_eq!(shell.flow.context().purpose(), AuthPurpose::Unlock);
            type_key(&mut shell, PhysicalKey::Escape, none);
            assert_eq!(shell.page(), Page::Lock);
        }
        // An open session that is left for another account is locked too.
        let (mut shell, request) = opening();
        shell.broker_reply(BrokerReply::opened(request));
        assert!(shell.finish_unlock());
        shell.activate(1);
        assert_eq!((shell.page(), shell.broker.locks), (Page::Users, 1));
        assert_eq!(shell.flow.context().purpose(), AuthPurpose::Login);
    }

    #[test]
    fn a_reply_that_ends_the_flow_does_not_offer_another_attempt() {
        let mut shell = entry();
        shell.advance_time(10);
        let request = submit_with_button(&mut shell);
        shell.broker_reply(BrokerReply::denied(
            request,
            AuthFailure::TemporarilyLocked(RetryPolicy::new(10)),
        ));
        assert_eq!(shell.flow.phase(), Phase::Unavailable);
        assert_eq!(shell.notice(), UI.sign_in_unavailable);
        assert_eq!(shell.flow.password_len(), 0);
        assert_eq!(shell.field(0), None);
        // What was meant for the form does not restart: not a key, and not a
        // press at the place of a control of the form.
        let none = KeyboardModifiers::default();
        for key in [PhysicalKey::A, PhysicalKey::Space, PhysicalKey::Enter] {
            let event = KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: none,
            };
            assert_eq!(shell.key(event, 1280, 720, 1).command, Command::None);
        }
        let form = entry();
        for (w, h, scale) in [(1280, 720, 1), (800, 500, 1), (2560, 1440, 2)] {
            for old in form.controls(w, h, scale).into_iter().flatten() {
                for new in shell.controls(w, h, scale).into_iter().flatten() {
                    let (a, b) = (old.bounds, new.bounds);
                    let apart = a.y + a.height as i32 <= b.y || b.y + b.height as i32 <= a.y;
                    assert!(apart, "{} {}", old.label, new.label);
                }
            }
        }
        assert_eq!(shell.notice(), UI.sign_in_unavailable);
        type_key(&mut shell, PhysicalKey::Tab, none);
        assert_eq!(shell.focus(), 0);
        let restart = KeyboardEvent {
            key: PhysicalKey::Enter,
            action: KeyAction::Press,
            modifiers: none,
        };
        assert_eq!(shell.key(restart, 1280, 720, 1).command, Command::Restart);
        // Neither Escape, a lock nor another user can help, so the page stays
        // and nothing on it has the focus.
        for leave in 0..3 {
            match leave {
                0 => type_key(&mut shell, PhysicalKey::Escape, none),
                1 => shell.lock(),
                _ => {
                    shell.activate(1);
                }
            }
            assert_eq!((shell.page(), shell.focus()), (Page::Auth, 3), "{leave}");
            assert_eq!(shell.notice(), UI.sign_in_unavailable);
        }
    }

    #[test]
    fn the_final_page_can_stop_the_computer_but_never_uncovers_the_desktop() {
        use crate::{
            clipboard::Broker,
            scene::{Damage, Scene},
        };
        let mut ended = entry();
        ended.advance_time(10);
        let request = submit_with_button(&mut ended);
        ended.broker_reply(BrokerReply::denied(request, AuthFailure::HardwareRemoved));
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut damage = Damage::new(1280, 720).unwrap();
        scene.shell.flow = ended.flow;
        scene.shell.open(Page::Lock);
        // Files is open and may have unsaved work behind the page.
        assert!(!scene.shell.closed[0]);
        assert!(!scene.prepare_session_stop(0).unwrap());
        assert_eq!(scene.shell.page(), Page::Auth);
        assert_eq!(scene.shell.notice(), UI.storage_busy);
        assert!(scene.prepare_session_stop(1).unwrap());
        assert_eq!(scene.shell.page(), Page::Auth);
        // The disk refused a write: the warning comes here too, and a second request goes on.
        assert!(!scene.prepare_session_stop(2).unwrap());
        assert_eq!(scene.shell.page(), Page::Auth);
        assert_eq!(scene.shell.notice(), UI.storage_unconfirmed);
        scene.question_painted(1_000);
        scene.shell.set_time(1_100);
        assert!(scene.prepare_session_stop(2).unwrap());
        assert_eq!(scene.shell.page(), Page::Auth);
        let (mut capture, mut hover) = (None, None);
        let mut clipboard = Broker::new();
        assert!(scene
            .stop_refused(
                false,
                &mut damage,
                [&mut capture, &mut hover],
                &mut [],
                &mut clipboard
            )
            .unwrap());
        assert_eq!(scene.shell.page(), Page::Auth);
        assert_eq!(scene.shell.notice(), UI.app_stop_timeout);
        // The idle lock has nothing left to cover and must not run every turn.
        for now in [0, 1_000_000, 1_000_001] {
            assert!(!scene
                .lock_if_idle(
                    now,
                    &mut damage,
                    [&mut capture, &mut hover],
                    &mut [],
                    &mut clipboard
                )
                .unwrap());
        }
        assert_eq!(scene.shell.notice(), UI.app_stop_timeout);
    }

    #[test]
    fn the_pointer_shows_where_text_goes_and_when_the_page_waits() {
        use cursor::Role;
        for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
            let role = |shell: &Shell<PendingBroker>, r: Rect| {
                let at = (r.x as u32 + r.width / 2, r.y as u32 + r.height / 2);
                shell.pointer_role(at, w, h, s)
            };
            let mut shell = entry();
            let [field, button] = [0, SUBMIT].map(|i| shell.controls(w, h, s)[i].unwrap().bounds);
            assert_eq!(role(&shell, field), Role::Text);
            assert_eq!(role(&shell, button), Role::Default);
            // The keys of the board never change the pointer.
            shell.activate(34);
            for (_, key) in shell.keyboard(w, h, s).unwrap().keys() {
                assert_eq!(role(&shell, key), Role::Default);
            }
            // Restart and Shut down still work while the service checks.
            let request = submit_with_button(&mut shell);
            assert_eq!(role(&shell, field), Role::BackgroundProgress);
            assert!(shell.broker_reply(BrokerReply::denied(request, AuthFailure::Denied)));
            assert_eq!(role(&shell, field), Role::Text);
            shell.page = Page::Unlocking;
            assert_eq!(role(&shell, field), Role::Busy);
        }
    }

    #[test]
    fn the_answer_to_a_stop_can_be_read_during_a_lockout() {
        let mut shell = locked_out(60_000);
        shell.set_time(1_000);
        shell.advance_time(20_000);
        assert!(shell.counting_down());
        // The disk refused a write: the second request counts after a second.
        assert!(!shell.storage_allows_stop(2));
        shell.warning_painted(1_000, true);
        shell.set_time(1_000 + MONOTONIC_HZ);
        shell.advance_time(21_000);
        assert_eq!(shell.notice(), UI.storage_unconfirmed);
        assert!(!shell.counting_down());
        shell.set_settings_notice(UI.no_settings);
        assert!(shell.storage_allows_stop(2));
        shell.app_stop_refused();
        shell.set_settings_notice(UI.no_settings);
        assert!(!shell.advance_time(30_999));
        assert_eq!(shell.notice(), UI.app_stop_locked);
        // Then the wait shows again, and its end is never late.
        assert!(shell.advance_time(31_000));
        assert!(shell.notice().starts_with(UI.retry_prefix));
        assert!(!shell.storage_allows_stop(0));
        shell.advance_time(60_000);
        assert_eq!(shell.notice(), UI.sign_in_ready);
    }

    #[test]
    fn a_tap_for_the_board_does_not_stop_the_computer_when_the_board_goes_away() {
        let size = (800, 500, 1);
        let mut shell = entry();
        let power = shell.power_controls(800, 500, 1);
        shell.activate(34);
        shell.advance_time(5_000);
        let board = shell.keyboard(800, 500, 1).unwrap().bounds();
        assert!(power.iter().flatten().all(|c| board.intersects(c.bounds)));
        type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
        assert!(shell.keyboard(800, 500, 1).is_none());
        for (now, stops) in [(5_000, false), (5_999, false), (6_000, true)] {
            shell.advance_time(now);
            for control in power.iter().flatten() {
                let at = (control.bounds.x as u32 + 5, control.bounds.y as u32 + 5);
                shell.mouse(at, true, true, size.0, size.1, size.2);
                let effect = shell.mouse(at, false, false, size.0, size.1, size.2);
                assert_eq!(effect.command != Command::None, stops, "{now}");
            }
        }
    }

    #[test]
    fn every_page_before_the_desktop_can_stop_the_computer_and_uncovers_nothing() {
        use crate::{clipboard::Broker, scene::Damage, scene::Scene};
        for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
            for (page, form) in [
                (Page::Lock, false),
                (Page::Users, false),
                (Page::Auth, false),
                (Page::Auth, true),
            ] {
                let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
                if form {
                    scene.shell.flow = entry().flow;
                    scene.shell.form_in_test = true;
                }
                // A new display is held; init may never open the session.
                scene.shell.hold();
                scene.shell.open(page);
                let controls: Vec<_> = (scene.shell.controls(w, h, s).iter().flatten())
                    .map(|c| (c.action, c.bounds))
                    .collect();
                let at = |action| {
                    (controls.iter().find(|c| c.0 == action))
                        .unwrap_or_else(|| panic!("{page:?} {form} lacks {action}"))
                        .1
                };
                let area = power_area(w, h, s);
                let warning = Font::new(Size::Small, Weight::Regular, s == 2);
                for (action, command) in [(12, Command::Shutdown), (13, Command::Restart)] {
                    let b = at(action);
                    assert!(b.x - 5 * s as i32 >= area.x && b.y - 5 * s as i32 >= area.y);
                    assert!(b.x as u32 > 52 * s + warning.measure(UI.guest_warning));
                    assert!(controls.iter().all(|c| c.0 == action || !c.1.intersects(b)));
                    let hit = (b.x as u32 + 5, b.y as u32 + 5);
                    scene.shell.mouse(hit, true, true, w, h, s);
                    let effect = scene.shell.mouse(hit, false, false, w, h, s);
                    assert_eq!(effect.command, command);
                }
                // Files is open and may have unsaved work behind the page.
                assert!(!scene.shell.closed[0]);
                assert!(!scene.prepare_session_stop(0).unwrap());
                assert_eq!(scene.shell.notice(), UI.storage_busy);
                assert!(scene.prepare_session_stop(1).unwrap());
                assert_eq!(scene.shell.notice(), "");
                assert!(!scene.prepare_session_stop(2).unwrap());
                assert_eq!(scene.shell.notice(), UI.storage_unconfirmed);
                assert!(scene
                    .stop_refused(
                        false,
                        &mut Damage::new(w, h).unwrap(),
                        [&mut None, &mut None],
                        &mut [],
                        &mut Broker::new()
                    )
                    .unwrap());
                assert_eq!(scene.shell.notice(), UI.app_stop_locked);
                assert_eq!(scene.shell.page(), page);
                assert!(scene.shell.blocks_apps());
            }
        }
    }

    #[test]
    fn a_blank_screen_hides_the_password_before_the_person_returns() {
        use crate::{
            clipboard::Broker,
            scene::{Damage, Scene},
        };
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        scene.shell.flow = entry().flow;
        scene.shell.form_in_test = true;
        scene.shell.open(Page::Auth);
        scene.shell.revealed = true;
        let mut damage = Damage::new(1280, 720).unwrap();
        let timers = scene.shell.settings.timers.next_blank();
        scene.shell.settings.timers = timers;
        let seconds = u64::from(timers.blank_minutes()) * 60;
        let blank = seconds * nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
        for (now, shown) in [(0, true), (blank - 1, true), (blank, false)] {
            scene
                .lock_if_idle(
                    now,
                    &mut damage,
                    [&mut None, &mut None],
                    &mut [],
                    &mut Broker::new(),
                )
                .unwrap();
            assert_eq!(scene.shell.revealed, shown, "{now}");
        }
    }

    /// Only account `id` exists; `up`: the service answers now.
    struct OneAccount {
        id: AccountId,
        up: bool,
    }

    impl AuthBroker for OneAccount {
        fn lock(&mut self) {}
        fn method_available(&self, id: AccountId, method: AuthMethod) -> bool {
            self.up && id == self.id && method == AuthMethod::Password
        }
        fn begin(&mut self, _: AuthRequest, _: &[u8]) -> Result<(), AuthFailure> {
            Ok(())
        }
        fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
            Ok(())
        }
    }

    #[test]
    fn the_guest_is_no_way_past_a_password() {
        for (id, up) in [(1, true), (7, true), (1, false), (7, false)] {
            let id = AccountId::new(id).unwrap();
            let broker = OneAccount { id, up: true };
            let mut shell = Shell::with_services(true, broker, UnavailableEnrolment, &[]);
            shell.flow.select_account(Account::LocalUser(id)).unwrap();
            shell.open(Page::Auth);
            shell.flow.push_password_byte(b'a').unwrap();
            shell.activate(22);
            let request = shell.flow.pending_request().unwrap();
            shell.broker_reply(BrokerReply::granted(request, ticket()));
            assert!(shell.finish_unlock());
            shell.lock();
            shell.broker.up = up;
            // Back to the account, another user, the guest.
            for action in [1, 1, 2] {
                shell.activate(action);
            }
            assert_eq!(shell.page(), Page::Users, "{id:?} {up}");
            assert_eq!(shell.notice(), UI.method_unavailable);
            // Nor does a later step open the desktop by itself.
            shell.flow.select_account(Account::VmGuest).unwrap();
            shell.open(Page::Auth);
            shell.activate(5);
            assert_eq!(shell.page(), Page::Auth);
            shell.flow.begin_guest().unwrap();
            shell.open(Page::Unlocking);
            assert!(!shell.finish_unlock());
            assert_eq!(shell.page(), Page::Lock);
        }
        // Without an authentication service the guest route is as it was.
        let mut shell = Shell::new(false);
        shell.open(Page::Users);
        shell.activate(2);
        shell.activate(5);
        assert!(shell.finish_unlock());
        assert_eq!(shell.page(), Page::Desktop);
    }

    #[test]
    fn a_flow_that_ends_withdraws_its_request() {
        let mut shell = entry();
        shell.advance_time(1_000);
        submit_with_button(&mut shell);
        shell.advance_time(999);
        assert!(shell.ended());
        assert_eq!(shell.broker.locks, 1);
    }

    #[test]
    fn only_a_locked_session_goes_straight_back_to_its_account() {
        for opened in [false, true] {
            let mut shell = entry();
            if opened {
                shell.broker.waits = true;
                let request = submit_with_button(&mut shell);
                let ticket = ticket();
                shell.broker_reply(BrokerReply::granted(request, ticket));
                shell.broker_reply(BrokerReply::opened(request));
                assert!(shell.finish_unlock());
            }
            shell.lock();
            type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
            let page = if opened { Page::Auth } else { Page::Users };
            assert_eq!(shell.page(), page);
        }
    }

    #[test]
    fn a_request_the_screen_gave_up_is_withdrawn_at_the_service() {
        let mut shell = entry();
        submit_with_button(&mut shell);
        shell.advance_time(crate::session::AUTH_TIMEOUT_MS);
        assert_eq!(shell.notice(), UI.sign_in_timeout);
        assert_eq!(shell.broker.locks, 1);
    }

    fn locked_out(retry_at_ms: u64) -> Shell<PendingBroker> {
        let mut shell = entry();
        let request = submit_with_button(&mut shell);
        assert!(shell.broker_reply(BrokerReply::denied(
            request,
            AuthFailure::TemporarilyLocked(RetryPolicy::new(retry_at_ms)),
        )));
        shell
    }

    #[test]
    fn a_wait_closes_only_the_button_and_the_password_can_be_typed() {
        let none = KeyboardModifiers::default();
        let mut shell = locked_out(10_000);
        assert_eq!(shell.focus(), 0);
        assert!(!shell.advance_time(0), "nothing to draw again");
        for (typed, (now, seconds)) in [(0, 10), (1, 10), (1_000, 9), (9_999, 1)]
            .into_iter()
            .enumerate()
        {
            shell.advance_time(now);
            assert!((0..4).all(|index| shell.enabled(index) == (index != SUBMIT)));
            let left = std::format!("{}{seconds}{}", UI.retry_prefix, UI.retry_suffix);
            assert_eq!(shell.notice(), left);
            type_key(&mut shell, PhysicalKey::A, none);
            assert_eq!(shell.flow.password_len(), typed + 1);
            // Enter in the field and the button itself: neither asks the service.
            type_key(&mut shell, PhysicalKey::Enter, none);
            shell.activate(22);
            assert_eq!(shell.broker.attempts, 1);
            assert_eq!(shell.notice(), left);
        }
        assert!(shell.advance_time(10_000));
        assert_eq!(shell.notice(), UI.sign_in_ready);
        assert!((0..=SUBMIT).all(|index| shell.enabled(index)));
        assert!(!shell.advance_time(10_001));
        assert_eq!(shell.flow.password_len(), 4);
        type_key(&mut shell, PhysicalKey::Enter, none);
        assert_eq!(shell.broker.attempts, 2);
    }

    #[test]
    fn a_wait_the_service_returns_at_once_closes_the_button() {
        let mut shell = entry();
        shell.broker.refuse = Some(AuthFailure::TemporarilyLocked(RetryPolicy::new(10_000)));
        for key in [PhysicalKey::A, PhysicalKey::Enter] {
            type_key(&mut shell, key, KeyboardModifiers::default());
        }
        assert!(shell.notice().starts_with(UI.retry_prefix));
        assert!(shell.enabled(0) && !shell.enabled(SUBMIT));
        assert_eq!((shell.focus(), shell.flow.password_len()), (0, 0));
    }

    #[test]
    fn returning_to_a_locked_out_account_shows_the_time_that_is_left() {
        let mut shell = locked_out(10_000);
        shell.lock();
        assert_eq!(shell.notice(), "");
        shell.advance_time(4_000);
        for key in [PhysicalKey::Enter, PhysicalKey::Tab, PhysicalKey::Enter] {
            type_key(&mut shell, key, KeyboardModifiers::default());
        }
        assert_eq!(shell.page(), Page::Auth);
        assert!(shell.enabled(0) && !shell.enabled(SUBMIT));
        assert_eq!(
            shell.notice(),
            std::format!("{}6{}", UI.retry_prefix, UI.retry_suffix)
        );
        shell.advance_time(5_000);
        assert!(shell.notice().contains('5'));
    }

    #[test]
    fn a_wait_is_announced_once_and_exposes_the_closed_button() {
        use crate::scene::{sem1, Scene};
        use ui_core::semantics::{Live, Node, Role, States};
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        // The native scene has no broker, so it borrows a flow in lockout.
        scene.shell.flow = locked_out(3_000).flow;
        scene.shell.form_in_test = true;
        scene.shell.open(Page::Auth);
        let mut spoken = std::vec::Vec::new();
        for now in [0, 500, 1_000, 2_000, 2_999, 3_000] {
            scene.shell.advance_time(now);
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            let nodes = &nodes[..count];
            let find = |id| nodes.iter().find(|node| node.id == id);
            let locked = now < 3_000;
            for index in 0..4 {
                let node = find(sem1::CONTROL + index).unwrap();
                let field = index == 0;
                assert_eq!(node.role == Role::SecureTextField, field);
                assert_eq!(node.role == Role::Button, !field);
                let open = index != SUBMIT as u32 || !locked;
                assert_eq!(node.states.contains(States::ENABLED), open);
            }
            let field = find(sem1::CONTROL).unwrap();
            assert!(field.states.contains(States::FOCUSED));
            assert!(!field.states.contains(States::HAS_CONTENT));
            let timer = find(sem1::COUNTDOWN);
            assert_eq!(timer.is_some(), locked);
            if let Some(timer) = timer {
                assert_eq!((timer.role, timer.live), (Role::Timer, Live::Off));
                assert_eq!(timer.label, scene.shell.notice());
            }
            let live = nodes.iter().filter(|node| node.live != Live::Off);
            for node in live {
                assert_eq!(node.id, sem1::NOTICE);
                if spoken.last() != Some(&node.label) {
                    spoken.push(if locked {
                        UI.sign_in_paused
                    } else {
                        UI.sign_in_ready
                    });
                    assert_eq!(spoken.last(), Some(&node.label));
                }
            }
        }
        assert_eq!(spoken, [UI.sign_in_paused, UI.sign_in_ready]);
    }

    fn press(shell: &mut Shell<PendingBroker>, b: Rect, (w, h, s): (u32, u32, u32)) {
        let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
        shell.mouse(at, true, true, w, h, s);
        shell.mouse(at, false, false, w, h, s);
    }

    fn press_key(shell: &mut Shell<PendingBroker>, key: Key, (w, h, s): (u32, u32, u32)) {
        let board = shell.keyboard(w, h, s).expect("the board is open");
        let (_, bounds) = board.keys().find(|(k, _)| *k == key).expect("a key");
        press(shell, bounds, (w, h, s));
    }

    #[test]
    fn a_password_can_be_typed_with_the_pointer_alone() {
        for size in [
            (800, 500, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1600, 1000, 2),
        ] {
            let (w, h, s) = size;
            let mut shell = entry();
            let open = shell.controls(w, h, s)[3].unwrap();
            assert_eq!(open.label, UI.on_screen_keyboard);
            let open = open.bounds;
            press(&mut shell, open, size);
            // Letters, a capital that ends Shift, a digit and signs.
            for key in [Key::Text('a'), Key::Shift, Key::Text('B'), Key::Text('c')] {
                press_key(&mut shell, key, size);
            }
            press_key(&mut shell, Key::Numbers, size);
            press_key(&mut shell, Key::Text('7'), size);
            press_key(&mut shell, Key::Symbols, size);
            for key in [Key::Text('~'), Key::Text(' '), Key::Text('#')] {
                press_key(&mut shell, key, size);
            }
            press_key(&mut shell, Key::Backspace, size);
            press_key(&mut shell, Key::Device, size);
            assert_eq!(shell.flow.password_to_show(), "aBc7~ ");
            // The search field shares the board and must stay empty.
            assert_eq!(shell.query(), "");
            press_key(&mut shell, Key::Search, size);
            assert_eq!(shell.broker.attempts, 1);
            assert_eq!(shell.notice(), UI.checking);
            // The answer is awaited: no key counts.
            press_key(&mut shell, Key::Text('?'), size);
            press_key(&mut shell, Key::Search, size);
            assert_eq!(shell.broker.attempts, 1);
        }
    }

    #[test]
    fn the_board_never_covers_the_form_and_closes_with_it() {
        let none = KeyboardModifiers::default();
        for s in [1, 2] {
            for (w, h) in [(800, 500), (800, 520), (800, 521), (1024, 600), (1280, 720)] {
                let (w, h) = (w * s, h * s);
                let mut shell = entry();
                shell.activate(34);
                let board = shell.keyboard(w, h, s).unwrap().bounds();
                let panel = shell.panel(w, h, s);
                let rows = shell.controls(w, h, s);
                assert_eq!(rows.iter().flatten().count(), SUBMIT + 1);
                for row in rows.into_iter().flatten() {
                    let r = row.bounds;
                    assert!(r.y >= 44 * s as i32, "{w}x{h}");
                    assert!(r.y + (r.height + 4 * s) as i32 <= board.y, "{w}x{h}");
                }
                assert!(shell.notice_bounds(panel, s).y >= 44 * s as i32);
                assert!(shell.visible_panel(panel).y >= 0);
            }
        }
        let size = (1280, 720, 1);
        for close in 0..4 {
            let mut shell = entry();
            shell.activate(34);
            press_key(&mut shell, Key::Text('a'), size);
            match close {
                0 => press_key(&mut shell, Key::Hide, size),
                // Escape closes only the board; the form and its text stay.
                1 => type_key(&mut shell, PhysicalKey::Escape, none),
                2 => type_key(&mut shell, PhysicalKey::B, none),
                _ => shell.lock(),
            }
            assert!(shell.keyboard(1280, 720, 1).is_none(), "{close}");
            let left = [1, 1, 2, 0][close];
            assert_eq!(shell.flow.password_len(), left, "{close}");
        }
        // A press that began on the board does not count on the next page.
        let mut shell = entry();
        shell.activate(34);
        let key = shell.keyboard(1280, 720, 1).unwrap().keys().last().unwrap();
        let at = (key.1.x as u32 + 5, key.1.y as u32 + 5);
        shell.mouse(at, true, true, 1280, 720, 1);
        assert!(shell.pressed_key.is_some());
        shell.lock();
        shell.mouse(at, false, false, 1280, 720, 1);
        assert_eq!((shell.page(), shell.broker.attempts), (Page::Lock, 0));
    }

    #[test]
    fn the_private_board_offers_only_what_a_physical_keyboard_types() {
        let mut offered = std::collections::BTreeSet::new();
        for (layout, upper) in [
            (Layout::Abc, false),
            (Layout::Abc, true),
            (Layout::Numbers, false),
            (Layout::Symbols, false),
        ] {
            for (w, h) in [(800, 500), (1280, 720)] {
                let board = Keyboard::new(w, h, 1, layout, upper).private(true);
                let mut keys = std::vec::Vec::new();
                for (key, bounds) in board.keys() {
                    assert!(!keys.contains(&key), "{key:?} twice");
                    assert!(!matches!(key, Key::Left | Key::Right));
                    assert_eq!(board.key_at(bounds.x, bounds.y), Some(key));
                    if let Key::Text(ch) = key {
                        assert!(ch == ' ' || ch.is_ascii_graphic(), "{ch}");
                        assert!(key.character().is_some());
                        offered.insert(ch);
                    }
                    keys.push(key);
                }
            }
        }
        assert_eq!(offered.len(), 95);
    }

    #[test]
    fn holding_backspace_erases_the_password_and_nothing_else() {
        let mut shell = entry();
        shell.activate(34);
        for _ in 0..3 {
            press_key(&mut shell, Key::Text('a'), (1280, 720, 1));
        }
        let board = shell.keyboard(1280, 720, 1).unwrap();
        let (_, b) = board.keys().find(|(k, _)| *k == Key::Backspace).unwrap();
        shell.mouse((b.x as u32 + 5, b.y as u32 + 5), true, true, 1280, 720, 1);
        assert!(!shell.repeat_backspace(0));
        for left in (0..3).rev() {
            assert!(shell.repeat_backspace((5 - left as u64) * MONOTONIC_HZ));
            assert_eq!(shell.flow.password_len(), left);
        }
        assert!(!shell.repeat_backspace(9 * MONOTONIC_HZ));

        // The release after a repeat erases nothing more.
        shell.cancel_pointer();
        for _ in 0..3 {
            press_key(&mut shell, Key::Text('a'), (1280, 720, 1));
        }
        let at = (b.x as u32 + 5, b.y as u32 + 5);
        shell.mouse(at, true, true, 1280, 720, 1);
        shell.repeat_backspace(0);
        assert!(shell.repeat_backspace(MONOTONIC_HZ));
        shell.mouse(at, false, false, 1280, 720, 1);
        assert_eq!(shell.flow.password_len(), 2);

        // Shift does not survive the board.
        press_key(&mut shell, Key::Shift, (1280, 720, 1));
        press_key(&mut shell, Key::Hide, (1280, 720, 1));
        shell.activate(34);
        press_key(&mut shell, Key::Text('a'), (1280, 720, 1));
        assert_eq!(shell.flow.password_to_show(), "aaa");
    }

    #[test]
    fn a_press_on_the_private_board_shows_no_character() {
        let mut shell = entry();
        shell.activate(34);
        let drawn = |shell: &Shell<PendingBroker>| {
            let mut pixels = std::vec![0; 1280 * 720];
            let mut canvas = Canvas::new(Rect::new(0, 0, 1280, 720), &mut pixels).unwrap();
            shell.render(&mut canvas, 1280, 720, 1, 0);
            pixels
        };
        let rest = drawn(&shell);
        shell.pressed_key = Some(Key::Text('a'));
        assert!(drawn(&shell) == rest);
        shell.pressed_key = Some(Key::Shift);
        assert!(drawn(&shell) != rest);
    }

    #[test]
    fn after_a_password_the_pointer_works_again_when_the_person_points_elsewhere() {
        use crate::clipboard::Broker;
        use crate::scene::{AckDecision, Damage, Scene};
        use nieuw_os_input_core::Event;
        use ui_core::{MouseButtons, MouseEvent};
        let (w, h) = (1280, 720);
        let [none, left, right] = [0, 1, 2].map(|bits| MouseButtons::checked(bits).unwrap());
        // Where the pointer goes, what changes there, and whether that is heard.
        let (stays, beside, above, clock) = (0, 1, 2, 3);
        for (place, buttons, heard) in [
            (stays, none, false),
            (stays, right, false),
            (stays, left, false),
            (beside, none, false),
            (beside, left, true),
            (above, none, true),
            (clock, left, true),
        ] {
            let mut scene = Scene::new(w, h, 1, [1, 2]).unwrap();
            scene.shell.flow = entry().flow;
            scene.shell.form_in_test = true;
            scene.shell.open(Page::Auth);
            scene.shell.activate(34);
            let board = scene.shell.keyboard(w, h, 1).unwrap();
            let (_, b) = (board.keys())
                .find(|(key, _)| *key == Key::Text('a'))
                .unwrap();
            let letter = (b.x as u32 + 5, b.y as u32 + 5);
            scene.shell.mouse(letter, true, true, w, h, 1);
            // No cap lights up, so no size of the damage tells the letter.
            assert_eq!(
                scene.shell.pressed_key_bounds(w, h, 1),
                Some(Rect::new(0, 0, 0, 0))
            );
            scene.shell.mouse(letter, false, false, w, h, 1);
            scene.pointer = letter;
            scene.shell.keyboard = None;
            scene.shell.open(Page::Desktop);
            scene.windows[scene.focused].body = Rect::new(0, 0, w, h);
            assert!(scene.shell.tells_a_letter());
            let (x, y) = [
                letter,
                (letter.0 + b.width, letter.1),
                (letter.0, board.bounds().y as u32 - 1),
                (w - 8, 8),
            ][place];
            let input = MouseEvent {
                dx: (x as i32 - letter.0 as i32).clamp(-127, 127) as i16,
                dy: 9,
                x_overflow: false,
                y_overflow: false,
                buttons,
                changed: buttons,
            };
            let decision = scene.accept_acknowledged_input(
                1,
                Some(Event::Mouse { input, x, y }),
                &mut Damage::new(w, h).unwrap(),
                [&mut None, &mut None],
                &mut [],
                &mut Broker::new(),
            );
            let Ok(AckDecision::Forward(Event::Mouse { input, .. })) = decision else {
                panic!("no mouse event");
            };
            // Back from the place that an app hears it could count to the letter.
            assert_eq!((input.dx, input.dy) == (0, 0), heard);
            assert_eq!(!scene.shell.tells_a_letter(), heard);
            assert_eq!(scene.pointer_recipient().is_some(), heard);
            // The same route as the event loop: the shell first, then the windows.
            for down in [buttons == left, false] {
                let shell = scene.shell.mouse((x, y), down, down, w, h, 1);
                let app = scene.mouse(x, y, down, down).unwrap();
                assert_eq!(app.is_some() && !shell.consumed, heard && place != clock);
            }
        }
    }

    #[test]
    fn the_semantics_of_the_board_name_keys_and_never_the_password() {
        use crate::scene::{sem1, Scene};
        use ui_core::semantics::Node;
        for (w, h) in [(800, 500), (1280, 720)] {
            let mut scene = Scene::new(w, h, 1, [1, 2]).unwrap();
            scene.shell.flow = entry().flow;
            scene.shell.form_in_test = true;
            scene.shell.open(Page::Auth);
            scene.pointer = (300, 400);
            assert_eq!(scene.reported_pointer(1), [300, 400, 1]);
            scene.shell.activate(34);
            assert_eq!(scene.reported_pointer(1), [0; 3]);
            // A physical key closes the board; the pointer still stands on the letter.
            let board = scene.shell.keyboard(w, h, 1).unwrap();
            let (_, b) = (board.keys())
                .find(|(key, _)| *key == Key::Text('a'))
                .unwrap();
            let at = (b.x as u32 + 5, b.y as u32 + 5);
            scene.shell.mouse(at, true, true, w, h, 1);
            scene.shell.mouse(at, false, false, w, h, 1);
            scene.pointer = at;
            scene.shell.keyboard = None;
            scene.shell.open(Page::Lock);
            assert_eq!(scene.reported_pointer(0), [0; 3]);
            // Neither does an app behind it hear where the pointer is.
            scene.shell.open(Page::Desktop);
            scene.windows[scene.focused].body = Rect::new(0, 0, w, h);
            assert_eq!(scene.pointer_recipient(), None);
            assert_eq!(scene.mouse(at.0, at.1, false, false).unwrap(), None);
            scene.shell.pointed(w / 2, h / 2, true);
            scene.shell.mouse((w / 2, h / 2), true, true, w, h, 1);
            assert_eq!(scene.reported_pointer(0), [at.0.into(), at.1.into(), 0]);
            assert!(scene.pointer_recipient().is_some());
            scene.shell.flow = entry().flow;
            scene.shell.open(Page::Auth);
            scene.shell.activate(34);
            let tree = |scene: &Scene| {
                let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
                let count = scene.sem1_nodes(&mut nodes).unwrap();
                std::format!("{:?}", &nodes[..count])
            };
            let mut before = tree(&scene);
            assert!(before.contains(UI.private_typing) && before.contains(UI.unlock));
            scene.shell.type_key(Key::Text('a'));
            // One letter says only that the field is no longer empty.
            before = {
                let one = tree(&scene);
                assert!(one != before);
                one
            };
            scene.shell.type_key(Key::Text('q'));
            assert!(tree(&scene) == before);
        }
    }

    #[test]
    fn the_eye_shows_the_password_of_this_attempt_only() {
        let none = KeyboardModifiers::default();
        let drawn = |shell: &Shell<PendingBroker>| {
            let mut pixels = std::vec![0; 1280 * 720];
            let mut canvas = Canvas::new(Rect::new(0, 0, 1280, 720), &mut pixels).unwrap();
            shell.render(&mut canvas, 1280, 720, 1, 0);
            pixels
        };
        for leave in 0..6 {
            let mut shell = entry();
            type_key(&mut shell, PhysicalKey::A, none);
            let hidden = drawn(&shell);
            type_key(&mut shell, PhysicalKey::Tab, none);
            type_key(&mut shell, PhysicalKey::Enter, none);
            assert_eq!(shell.reveals(1), Some(true));
            shell.focus = 0;
            assert!(drawn(&shell) != hidden);
            // The semantics never carry the text.
            assert_eq!(shell.field(0), Some(Field::Secure { filled: true }));
            match leave {
                0 => {
                    shell.activate(33);
                    assert!(drawn(&shell) == hidden);
                }
                1 => type_key(&mut shell, PhysicalKey::Enter, none),
                // The focus leaves the field and the eye, by key or by pointer.
                2 => {
                    type_key(&mut shell, PhysicalKey::Tab, none);
                    assert_eq!(shell.reveals(1), Some(true));
                    type_key(&mut shell, PhysicalKey::Tab, none);
                }
                3 => {
                    let b = shell.controls(1280, 720, 1)[SUBMIT].unwrap().bounds;
                    let at = (b.x as u32 + 4, b.y as u32 + 4);
                    shell.mouse(at, true, true, 1280, 720, 1);
                }
                4 => shell.open(Page::Users),
                _ => {
                    shell.lock();
                    type_key(&mut shell, PhysicalKey::Enter, none);
                    assert_eq!(shell.held_secret_bytes(), 0);
                }
            }
            assert!(!shell.revealed, "{leave}");
        }
        // The longest password stays inside the field.
        let mut shell = entry();
        for _ in 0..MAX_PASSWORD_BYTES {
            type_key(&mut shell, PhysicalKey::M, none);
        }
        shell.focus = SUBMIT;
        let empty = drawn(&{
            let mut shell = entry();
            shell.focus = SUBMIT;
            shell
        });
        for revealed in [false, true] {
            shell.revealed = revealed;
            let full = drawn(&shell);
            let field = shell.controls(1280, 720, 1)[0].unwrap().bounds;
            for (at, _) in full
                .iter()
                .zip(&empty)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
            {
                let (x, y) = ((at % 1280) as i32, (at / 1280) as i32);
                let eye = shell.controls(1280, 720, 1)[1].unwrap().bounds;
                assert!(field.contains(x, y) || revealed && eye.contains(x, y));
            }
        }
    }

    /// `tests/screen_matrix.rs` has no account service, so it never sees the form.
    #[test]
    fn every_text_of_the_form_is_whole_and_readable() {
        use nieuw_os_graphics::probe;
        for (w, h, s) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
            for theme in [
                settings::Theme::Dark,
                settings::Theme::Light,
                settings::Theme::Contrast,
            ] {
                let mut shell = entry();
                shell.settings.set_theme(theme);
                assert!(shell.sign_in_form());
                for notice in [
                    "",
                    UI.wrong_password,
                    UI.sign_in_chip_removed,
                    UI.caps_lock_on,
                ] {
                    shell.notice.set(notice);
                    let all = Rect::new(0, 0, w, h);
                    let mut pixels = std::vec![0; (w * h) as usize];
                    let texts = probe::record(|| {
                        let mut canvas = Canvas::new(all, &mut pixels).unwrap();
                        shell.render(&mut canvas, w, h, s, 0);
                    });
                    assert!(texts.iter().any(|t| t.text == UI.password));
                    for t in texts {
                        assert!(
                            t.lost == 0 && t.contrast >= 450,
                            "{w}x{h}@{s} {theme:?} {:?}: lost {} contrast {}",
                            t.text,
                            t.lost,
                            t.contrast
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_line_of_the_form_fits_beside_its_symbol() {
        let shell = entry();
        for scale in [1, 2] {
            let font = Font::new(Size::Body, Weight::Regular, scale == 2);
            let panel = shell.panel(800 * scale, 500 * scale, scale);
            let room = shell.notice_bounds(panel, scale).width;
            assert_eq!(room, shell.line_bounds(0, panel, scale).width);
            let title = Font::new(Size::Title, Weight::Semibold, scale == 2);
            assert!(title.measure(UI.local_profile) <= 312 * scale);
            for text in [
                UI.wrong_password,
                UI.enter_password,
                UI.checking,
                UI.sign_in_timeout,
                UI.sign_in_failed,
                UI.sign_in_ready,
                UI.caps_lock_on,
            ] {
                assert!(font.measure(text) <= room, "{text}");
            }
        }
    }

    #[test]
    fn caps_lock_is_said_once_and_only_in_the_form() {
        let caps = KeyboardModifiers {
            caps_lock: true,
            ..Default::default()
        };
        let press = |shell: &mut Shell<PendingBroker>, modifiers| {
            let key = PhysicalKey::LeftShift;
            let action = KeyAction::Press;
            let event = KeyboardEvent {
                key,
                action,
                modifiers,
            };
            shell.key(event, 1280, 720, 1).changed
        };
        let mut shell = entry();
        assert_eq!(shell.lines()[0], "");
        assert!(press(&mut shell, caps));
        assert_eq!(shell.lines()[0], UI.caps_lock_on);
        assert!(press(&mut shell, KeyboardModifiers::default()));
        assert_eq!(shell.lines()[0], "");
        press(&mut shell, caps);
        shell.open(Page::Users);
        assert_eq!(shell.lines(), [""; 4]);
    }

    #[test]
    fn the_line_above_the_name_says_why_the_password_is_asked() {
        let mut shell = entry();
        assert_eq!(shell.detail(), UI.device_started);
        // No PIN exists yet, so the form does not promise one.
        assert_eq!(shell.lines(), ["", "", UI.keyboard_layout, ""]);
        shell.broker.waits = true;
        let request = submit_with_button(&mut shell);
        shell.broker_reply(BrokerReply::granted(request, ticket()));
        shell.broker_reply(BrokerReply::opened(request));
        assert!(shell.finish_unlock());
        shell.lock();
        shell.activate(1);
        assert_eq!((shell.page(), shell.detail()), (Page::Auth, UI.locked));
        shell.activate(1);
        for (id, reason) in [(1, UI.signed_out), (2, UI.not_signed_in)] {
            let account = Account::LocalUser(AccountId::new(id).unwrap());
            shell.flow.select_account(account).unwrap();
            shell.open(Page::Auth);
            assert_eq!(shell.detail(), reason);
        }
    }

    #[test]
    fn only_a_preview_says_that_it_secures_no_account() {
        let mut shell = entry();
        let area = Rect::new(24, 720 - 34, 400, 16);
        let mut footer = |waits| {
            shell.broker.waits = waits;
            let mut pixels = std::vec![0; 400 * 16];
            let mut canvas = Canvas::new(area, &mut pixels).unwrap();
            shell.render(&mut canvas, 1280, 720, 1, 0);
            pixels.iter().any(|&p| p & 0xff > 0x80)
        };
        assert!(footer(false));
        assert!(!footer(true));
    }

    #[test]
    fn a_wait_is_drawn_without_the_filled_button() {
        let (w, h) = (1280, 720);
        let frame = |shell: &Shell<PendingBroker>| {
            let mut pixels = std::vec![0; (w * h) as usize];
            let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
            shell.render(&mut canvas, w, h, 1, 0);
            pixels
        };
        // Both frames have the focus on the field, inside the 8 px row insets.
        let mut ready = entry();
        ready.focus = 0;
        let mut locked = locked_out(10_000);
        locked.focus = 0;
        let (before, after) = (frame(&ready), frame(&locked));
        for (index, control) in ready.controls(w, h, 1).into_iter().flatten().enumerate() {
            let b = control.bounds;
            let at = (b.y as u32 + 22) * w + b.x as u32 + b.width - 6;
            let changed = before[at as usize] != after[at as usize];
            assert_eq!(changed, index == SUBMIT, "{}", control.label);
        }
    }

    fn chord(shell: &mut Shell, key: PhysicalKey) {
        shell.key(
            KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers {
                    left_super: true,
                    ..Default::default()
                },
            },
            1280,
            720,
            1,
        );
    }

    #[test]
    fn super_l_locks_every_session_page_and_nothing_before_sign_in() {
        for page in [
            Page::Desktop,
            Page::Search,
            Page::Settings,
            Page::Session,
            Page::Capability,
            Page::Launcher,
        ] {
            let mut shell = Shell::new(true);
            shell.activate(2);
            shell.activate(5);
            assert!(shell.finish_unlock() && shell.flow.identity().is_some());
            shell.open(page);
            chord(&mut shell, PhysicalKey::L);
            assert_eq!(shell.page(), Page::Lock, "{page:?}");
            assert_eq!(shell.flow.phase(), Phase::Locked);
            assert!(shell.flow.identity().is_none());
            assert_eq!(shell.query(), "");
        }
        for page in [
            Page::Lock,
            Page::Users,
            Page::Auth,
            Page::Unlocking,
            Page::Welcome,
            Page::Language,
            Page::ProfileName,
            Page::Password,
            Page::Storage,
            Page::Summary,
        ] {
            let mut shell = Shell::new(true);
            shell.open(page);
            let typed = usize::from(matches!(page, Page::ProfileName | Page::Password));
            if typed == 1 {
                type_first_use(&mut shell, PhysicalKey::A);
            }
            let phase = shell.flow.phase();
            chord(&mut shell, PhysicalKey::L);
            assert_eq!(shell.page(), page);
            assert_eq!(shell.flow.phase(), phase);
            // The chord neither types nor erases.
            assert_eq!(shell.held_secret_bytes() + shell.name.len, typed);
        }
    }

    #[test]
    fn first_use_accepts_a_password_of_8_to_128_bytes() {
        for (typed, page, notice) in [
            (0, Page::Password, UI.set_password),
            (7, Page::Password, UI.password_length),
            (8, Page::Storage, ""),
            (128, Page::Storage, ""),
            (129, Page::Password, UI.password_length),
            (140, Page::Password, UI.password_length),
        ] {
            let mut shell = Shell::new(true);
            shell.open(Page::Password);
            for _ in 0..typed {
                type_first_use(&mut shell, PhysicalKey::A);
            }
            type_first_use(&mut shell, PhysicalKey::Tab);
            for _ in 0..typed {
                type_first_use(&mut shell, PhysicalKey::A);
            }
            type_first_use(&mut shell, PhysicalKey::Enter);
            assert_eq!((shell.page(), shell.notice()), (page, notice), "{typed}");
            if notice == UI.password_length {
                // The person corrects it from the first field.
                assert_eq!((shell.focus(), shell.held_secret_bytes()), (0, 0));
            }
        }
    }

    fn listed(id: u64, name: &str) -> ListedAccount<'_> {
        ListedAccount {
            id: AccountId::new(id).unwrap(),
            name,
            retry: None,
        }
    }
    fn list_shell() -> FirstUse {
        let broker = PendingBroker {
            list: Some(Ok(())),
            ..PendingBroker::default()
        };
        let mut shell = Shell::with_services(false, broker, Enrolment::default(), &[]);
        // The preview build opens first use for a look at its pages.
        shell.setup_preview = false;
        shell.lock();
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.page(), Page::Users);
        shell
    }
    fn rows(shell: &FirstUse) -> Vec<(u8, String)> {
        let controls = shell.controls(1280, 720, 1);
        (controls.iter().flatten())
            .filter(|c| !matches!(c.action, 12 | 13))
            .map(|c| (c.action, c.label.into()))
            .collect()
    }

    #[test]
    fn the_service_names_the_accounts_and_first_use_follows_only_none() {
        let back = (4, String::from(UI.back_to_lock));
        // While the list is read, nobody is offered; no guest either.
        let mut shell = list_shell();
        assert_eq!(rows(&shell), std::slice::from_ref(&back));
        assert_eq!(shell.notice(), UI.checking);
        let paused = ListedAccount {
            retry: Some(RetryPolicy::new(60_000)),
            ..listed(9, "Anna")
        };
        assert!(shell.accounts_reply(Some(&[paused, listed(4, "Bo")])));
        assert_eq!(
            rows(&shell),
            [(30, "Anna".into()), (31, "Bo".into()), back.clone()]
        );
        assert!(shell.notice().is_empty());
        // A second answer belongs to no question.
        assert!(!shell.accounts_reply(Some(&[])));
        // The wait of the service shows without an attempt here.
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!((shell.page(), shell.heading()), (Page::Auth, "Anna"));
        assert!(shell.flow.retry_policy().is_some());

        let mut shell = list_shell();
        assert!(shell.accounts_reply(Some(&[])));
        assert_eq!(shell.page(), Page::Welcome);
        // Who leaves first use can come back, and is not led there again.
        type_first_use(&mut shell, PhysicalKey::Escape);
        assert!(shell.accounts_reply(Some(&[])));
        assert_eq!(shell.page(), Page::Users);
        assert_eq!(rows(&shell), [(15, UI.new_profile.into()), back.clone()]);

        // Not read is not none: no first use, a new attempt and no guest.
        for silent in [false, true] {
            let mut shell = list_shell();
            assert!(if silent {
                shell.advance_time(LIST_MS)
            } else {
                shell.accounts_reply(None)
            });
            assert_eq!(rows(&shell), [(35, UI.read_again.into()), back.clone()]);
            assert_eq!(shell.notice(), UI.accounts_unread);
            assert!(!shell.accounts_reply(Some(&[])));
            type_first_use(&mut shell, PhysicalKey::Enter);
            assert_eq!(shell.notice(), UI.checking);
            assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
            assert_eq!(rows(&shell)[0], (30, "Anna".into()));
        }
        // A service that cannot even take the question.
        let mut shell = list_shell();
        shell.broker.list = Some(Err(AuthFailure::ServiceFailure));
        shell.open(Page::Users);
        assert_eq!(rows(&shell)[0].0, 35);
    }

    #[test]
    fn the_recovery_pages_are_whole_and_readable_at_every_size() {
        use crate::settings::Theme;
        use nieuw_os_graphics::probe;
        use std::vec;
        let backing = vec![0; crate::scene::MAX_PIXELS];
        for (w, h, scale) in [
            (800, 500, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1600, 1000, 2),
            (1920, 1080, 2),
        ] {
            let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
            for theme in [Theme::Dark, Theme::Light, Theme::Contrast] {
                scene.shell.settings.set_theme(theme);
                scene.shell.setup_preview = true;
                for (page, board) in [
                    (Page::ProfileName, false),
                    (Page::ProfileName, true),
                    (Page::Password, false),
                    (Page::Password, true),
                    (Page::RecoveryKey, false),
                    (Page::RecoveryCopy, false),
                    (Page::RecoveryCopy, true),
                    (Page::ResetKey, false),
                    (Page::ResetPassword, false),
                ] {
                    scene.shell.recovery = Recovery::Shown;
                    scene.shell.recovery_key.set(TEST_KEY);
                    scene.shell.time_asked = true;
                    scene.shell.open(page);
                    // Without a service these pages do not open.
                    scene.shell.page = page;
                    if matches!(page, Page::RecoveryCopy | Page::ResetKey) {
                        for group in &mut scene.shell.recovery_copy {
                            group.set("WWWW");
                        }
                        scene.shell.wrong_group(7);
                    }
                    assert_eq!(scene.shell.page(), page);
                    if board {
                        scene.shell.activate(34);
                    }
                    let mut frame = vec![0; (w * h) as usize];
                    let texts = probe::record(|| {
                        let all = Rect::new(0, 0, w, h);
                        scene.render(all, &mut frame, &backing).unwrap();
                    });
                    for text in texts {
                        assert!(
                            text.lost == 0 && text.contrast >= 450,
                            "{page:?} {w}x{h}@{scale} {theme:?}: {:?}",
                            text.text
                        );
                    }
                    let panel = scene.shell.panel(w, h, scale);
                    let notice = scene.shell.notice_bounds(panel, scale);
                    for c in scene.shell.controls(w, h, scale).iter().flatten() {
                        assert!(
                            !c.bounds.intersects(notice) && c.bounds.y < notice.y,
                            "{page:?} {w}x{h}@{scale}: {}",
                            c.label
                        );
                    }
                    if let Ok(folder) = std::env::var("RECOVERY_IMAGES") {
                        let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
                        out.extend(frame.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                        let name =
                            std::format!("{folder}/{page:?}-{board}-{w}-{scale}-{theme:?}.ppm");
                        std::fs::write(name, out).unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn a_held_screen_offers_first_use_only_without_an_account() {
        let pages = [
            Page::Welcome,
            Page::Password,
            Page::RecoveryKey,
            Page::RecoveryCopy,
        ];
        // A broker without a list says nothing about accounts.
        let mut fixed = first_use();
        fixed.lock();
        fixed.hold();
        fixed.open(Page::Welcome);
        assert_eq!(fixed.page(), Page::Users);
        for list in [None, Some(&[][..]), Some(&[listed(9, "Anna")][..])] {
            for reply in [false, true] {
                let mut shell = list_shell();
                shell.hold();
                if reply {
                    assert!(shell.accounts_reply(list));
                }
                for page in pages {
                    shell.recovery = Recovery::Shown;
                    shell.recovery_key.set(TEST_KEY);
                    shell.open(page);
                    let none = reply && list.is_some_and(<[_]>::is_empty);
                    assert_eq!(shell.page() == page, none, "{page:?}");
                    if !none {
                        assert!(shell.recovery_key.as_str().is_empty());
                    }
                    if let (true, Some([_, ..])) = (reply, list) {
                        // A new look at the list would start here.
                        shell.accounts_reply(list);
                    }
                }
            }
        }
    }

    #[test]
    fn a_failed_first_use_reads_the_list_again_and_keeps_the_reason() {
        let mut shell = list_shell();
        shell.accounts_reply(Some(&[]));
        shell.recovery = Recovery::Making;
        shell.open(Page::RecoveryKey);
        assert!(shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Rejected)));
        assert_eq!(
            (shell.page(), shell.notice()),
            (Page::Users, UI.setup_failed)
        );
        // The service made the account after all, but its answer was lost.
        assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
        assert_eq!(rows(&shell)[0], (30, "Anna".into()));
        assert_eq!(shell.notice(), UI.setup_failed);
    }

    /// Keeps what the screen sent, as the service would.
    #[derive(Default)]
    struct Enrolment {
        begun: Vec<(String, Vec<u8>)>,
        copies: Vec<Vec<u8>>,
        abandoned: usize,
        refused: Option<EnrolFailure>,
        extensions: u8,
        extended: u8,
    }
    impl ProfileEnrolment for Enrolment {
        fn available(&self) -> bool {
            true
        }
        fn begin(&mut self, name: &str, secret: &[u8]) -> Result<(), EnrolFailure> {
            self.begun.push((name.into(), secret.to_vec()));
            self.refused.map_or(Ok(()), Err)
        }
        fn confirm(&mut self, copy: &[u8]) -> Result<(), EnrolFailure> {
            self.copies.push(copy.to_vec());
            Ok(())
        }
        fn extensions(&self) -> u8 {
            self.extensions
        }
        fn more_time(&mut self) -> Result<(), EnrolFailure> {
            self.extended += 1;
            Ok(())
        }
        fn abandon(&mut self) {
            self.abandoned += 1;
        }
    }
    type FirstUse = Shell<PendingBroker, Enrolment>;
    // Synthetic, with every symbol that a person can misread.
    const TEST_KEY: &str = "A1B0-1234-5678-9ABC-DEFG-HJKM-NPQR-STVW";

    /// A shell on which the person has just asked for the profile.
    fn first_use() -> FirstUse {
        ask_for_profile(Enrolment::default())
    }
    fn ask_for_profile(enrolment: Enrolment) -> FirstUse {
        let mut shell = Shell::with_services(false, PendingBroker::default(), enrolment, &[]);
        shell.setup_preview = false;
        shell.open(Page::ProfileName);
        type_first_use(&mut shell, PhysicalKey::A);
        type_first_use(&mut shell, PhysicalKey::Enter);
        for next in [PhysicalKey::Tab, PhysicalKey::Enter] {
            for _ in 0..8 {
                type_first_use(&mut shell, PhysicalKey::A);
            }
            type_first_use(&mut shell, next);
        }
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.page(), Page::Summary);
        type_first_use(&mut shell, PhysicalKey::Enter);
        shell
    }
    fn type_copy(shell: &mut FirstUse, text: &str) {
        for byte in text.bytes() {
            let focus = shell.focus;
            let action = shell.field_action(focus).unwrap();
            shell.edit_field(action, false, Some(byte));
        }
    }
    fn erased(shell: &FirstUse) -> bool {
        shell.recovery == Recovery::None
            && shell.recovery_key.bytes == [0; KEY_BYTES]
            && shell
                .recovery_copy
                .iter()
                .all(|group| group.bytes == [0; 4])
            && shell.held_secret_bytes() == 0
    }

    #[test]
    fn a_profile_exists_only_after_the_typed_recovery_key() {
        let mut shell = first_use();
        assert_eq!(shell.enrolment.begun, [("a".into(), b"aaaaaaaa".to_vec())]);
        assert_eq!(shell.page(), Page::RecoveryKey);
        assert_eq!(shell.notice(), UI.recovery_making);
        // The password is with the service now, and there is no key to copy yet.
        assert_eq!(shell.held_secret_bytes(), 0);
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.page(), Page::RecoveryKey);

        assert!(shell.enrolment_reply(EnrolReply::Key(TEST_KEY)));
        assert_eq!(
            shell.lines()[..2],
            ["A1B0-1234-5678-9ABC", "DEFG-HJKM-NPQR-STVW"]
        );
        // A second key, or a profile nobody confirmed, changes nothing.
        assert!(!shell.enrolment_reply(EnrolReply::Key(TEST_KEY)));
        let id = AccountId::new(7).unwrap();
        assert!(!shell.enrolment_reply(EnrolReply::Created(id)));
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.page(), Page::RecoveryCopy);

        // An incomplete copy stays here and says where.
        type_copy(&mut shell, "a1b0");
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert!(shell.enrolment.copies.is_empty());
        assert_eq!(shell.focus(), 1);
        // I and L read as 1 and O as 0; spaces and hyphens do not count.
        type_copy(&mut shell, "i234 5678-9abd defg hjkm npqr stvwx");
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(
            shell.enrolment.copies,
            [b"A1B0123456789ABDDEFGHJKMNPQRSTVW".to_vec()]
        );
        // No edit and no second request while the service compares.
        type_first_use(&mut shell, PhysicalKey::Backspace);
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.enrolment.copies.len(), 1);

        assert!(shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Group(4))));
        assert_eq!((shell.page(), shell.focus()), (Page::RecoveryCopy, 3));
        assert!(shell.notice().contains('4'));
        type_first_use(&mut shell, PhysicalKey::Backspace);
        type_copy(&mut shell, "c");
        assert!(shell.notice().is_empty());
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(
            shell.enrolment.copies[1],
            TEST_KEY.replace('-', "").as_bytes()
        );
        assert!(shell.enrolment_reply(EnrolReply::Created(id)));
        assert_eq!(shell.page(), Page::Auth);
        assert_eq!(shell.notice(), UI.profile_created);
        // The profile is not a sign-in.
        assert!(shell.flow.identity().is_none());
        assert!(erased(&shell));
        assert_eq!(shell.enrolment.abandoned, 0);
    }

    #[test]
    fn the_letter_u_is_refused_and_backspace_crosses_groups() {
        let mut shell = first_use();
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        type_first_use(&mut shell, PhysicalKey::Enter);
        type_copy(&mut shell, "a1b01");
        assert_eq!(shell.focus(), 1);
        type_copy(&mut shell, "u");
        assert_eq!(shell.notice(), UI.recovery_no_u);
        assert_eq!(shell.recovery_copy[1].as_str(), "1");
        for _ in 0..2 {
            type_first_use(&mut shell, PhysicalKey::Backspace);
        }
        assert_eq!((shell.focus(), shell.recovery_copy[0].as_str()), (0, "A1B"));
    }

    #[test]
    fn every_way_out_of_first_use_erases_the_key() {
        type Leave = fn(&mut FirstUse);
        let ways: [(Leave, Page); 8] = [
            (|s| type_first_use(s, PhysicalKey::Escape), Page::Users),
            (
                |s| {
                    // The copy page asks the service, which has not answered.
                    if s.page() == Page::RecoveryCopy {
                        type_copy(s, &TEST_KEY[5..]);
                        type_first_use(s, PhysicalKey::Enter);
                        assert_eq!(s.recovery, Recovery::Checking);
                    }
                    type_first_use(s, PhysicalKey::Escape);
                },
                Page::Users,
            ),
            (
                |s| assert!(s.enrolment_reply(EnrolReply::Failed(EnrolFailure::Unavailable))),
                Page::Users,
            ),
            (
                // A clock that steps back ends the flow; only a restart helps.
                |s| {
                    let now = s.now_ms;
                    s.advance_time(now + 1);
                    assert!(s.advance_time(now));
                },
                Page::Auth,
            ),
            (|s| s.lock(), Page::Lock),
            (|s| s.hold(), Page::Lock),
            (|s| s.open(Page::Users), Page::Users),
            (
                |s| {
                    assert!(!s.advance_time(COPY_MS - 1));
                    assert!(s.advance_time(COPY_MS));
                    assert_eq!(s.notice(), UI.setup_failed);
                },
                Page::Users,
            ),
        ];
        for (leave, page) in ways {
            for copying in [false, true] {
                let mut shell = first_use();
                shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
                if copying {
                    type_first_use(&mut shell, PhysicalKey::Enter);
                    type_copy(&mut shell, "a1b01");
                }
                leave(&mut shell);
                assert_eq!(shell.page(), page);
                assert!(erased(&shell));
                assert_eq!(shell.enrolment.abandoned, 1);
                // The answer to a request that was left.
                assert!(!shell.enrolment_reply(EnrolReply::Key(TEST_KEY)));
                // Nothing leads back without a new request.
                shell.open(Page::RecoveryCopy);
                let ended = page == Page::Auth;
                assert_eq!(shell.page(), if ended { page } else { Page::Users });
            }
        }
    }

    #[test]
    fn a_request_that_the_adapter_refuses_keeps_no_password() {
        for (failure, notice) in [
            (EnrolFailure::Rejected, UI.setup_failed),
            (EnrolFailure::Unavailable, UI.setup_unavailable),
        ] {
            let mut shell = ask_for_profile(Enrolment {
                refused: Some(failure),
                ..Enrolment::default()
            });
            assert_eq!((shell.page(), shell.notice()), (Page::Users, notice));
            assert_eq!(shell.held_secret_bytes(), 0);
            assert!(erased(&shell));
            type_first_use(&mut shell, PhysicalKey::Tab);
            assert_eq!(shell.enrolment.begun.len(), 1);
        }
    }

    #[test]
    fn a_clock_that_steps_back_ends_every_page_of_first_use() {
        for page in [Page::Password, Page::Storage, Page::Summary] {
            let mut shell = first_use();
            shell.open(Page::Users);
            shell.open(page);
            for text in [&mut shell.secret, &mut shell.confirm] {
                text.write_str("Synthetic").unwrap();
            }
            shell.advance_time(2);
            assert_eq!((shell.page(), shell.held_secret_bytes()), (page, 18));
            assert!(shell.advance_time(1));
            assert_eq!((shell.page(), shell.held_secret_bytes()), (Page::Auth, 0));
        }
    }

    #[test]
    fn a_chosen_account_keeps_first_use_closed() {
        let mut shell = list_shell();
        assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert!(shell.local_account().is_some());
        shell.lock();
        shell.accounts = [const { None }; MAX_LISTED_PROFILES];
        shell.open(Page::Welcome);
        assert_eq!(shell.page(), Page::Users);
    }

    #[test]
    fn a_list_service_that_stops_leaves_no_older_answer() {
        let mut shell = list_shell();
        assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
        shell.broker.list = Some(Err(AuthFailure::Unavailable));
        shell.open(Page::Lock);
        shell.open(Page::Users);
        assert_eq!(shell.listing, Listing::Unread);
        assert_eq!(shell.profiles().count(), 0);
        assert_eq!(shell.notice(), UI.accounts_unread);
    }

    #[test]
    fn first_use_needs_no_physical_keyboard() {
        for size in [
            (800, 500, 1),
            (800, 521, 1),
            (1280, 720, 1),
            (1600, 1000, 2),
        ] {
            let (w, h, s) = size;
            let tap = |shell: &mut FirstUse, action: u8| {
                let control = shell.controls(w, h, s).into_iter().flatten();
                let bounds = control.into_iter().find(|c| c.action == action);
                let b = bounds.expect("a control").bounds;
                let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
                shell.mouse(at, true, true, w, h, s);
                shell.mouse(at, false, false, w, h, s);
            };
            let keys = |shell: &mut FirstUse, text: &str| {
                for ch in text.chars() {
                    let board = shell.keyboard(w, h, s).expect("the board is open");
                    let key = if ch == '\n' {
                        Key::Search
                    } else {
                        Key::Text(ch)
                    };
                    let (_, b) = board.keys().find(|(k, _)| *k == key).expect("a key");
                    let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
                    shell.mouse(at, true, true, w, h, s);
                    shell.mouse(at, false, false, w, h, s);
                }
            };
            let clear = |shell: &FirstUse| {
                let board = shell.keyboard(w, h, s).expect("the board is open");
                assert!(board.is_private(), "{:?}", shell.page());
                let board = board.bounds();
                let panel = shell.panel(w, h, s);
                assert!(panel.y >= 44 * s as i32, "{size:?}");
                assert!(panel.y + panel.height as i32 <= board.y, "{size:?}");
                let notice = shell.notice_bounds(panel, s);
                for control in shell.controls(w, h, s).into_iter().flatten() {
                    let b = control.bounds;
                    assert!(b.y + b.height as i32 <= notice.y, "{size:?}");
                }
            };
            let mut shell =
                Shell::with_services(false, PendingBroker::default(), Enrolment::default(), &[]);
            shell.setup_preview = false;
            shell.open(Page::ProfileName);
            tap(&mut shell, 34);
            clear(&shell);
            keys(&mut shell, "sam\n");
            assert_eq!(shell.page(), Page::Password);
            clear(&shell);
            // The last key goes to the second field first, and a refusal is readable.
            keys(&mut shell, "aaaaaaaa\nbbbbbbbb\n");
            assert_eq!(shell.notice(), UI.password_mismatch);
            keys(&mut shell, "aaaaaaaa\naaaaaaab");
            shell.repeat_backspace(0);
            tap(&mut shell, 26);
            assert_eq!(shell.confirm.len, 8);
            assert!(shell.keyboard(w, h, s).is_some());
            let board = shell.keyboard(w, h, s).unwrap();
            let (_, b) = board.keys().find(|(k, _)| *k == Key::Backspace).unwrap();
            let at = (b.x as u32 + 8, b.y as u32 + 8);
            shell.mouse(at, true, true, w, h, s);
            shell.mouse(at, false, false, w, h, s);
            keys(&mut shell, "a\n");
            assert_eq!(shell.page(), Page::Storage);
            assert!(shell.keyboard(w, h, s).is_none());
            tap(&mut shell, 16);
            tap(&mut shell, 19);
            shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
            tap(&mut shell, 16);
            assert_eq!(shell.page(), Page::RecoveryCopy);
            tap(&mut shell, 34);
            clear(&shell);
            keys(&mut shell, "abcde");
            assert_eq!(shell.recovery_copy[1].as_str(), "E");
            // The button for more time shows itself.
            shell.enrolment.extensions = 1;
            assert!(shell.advance_time(COPY_MS - ASK_MS));
            assert!(shell.keyboard(w, h, s).is_none());
            tap(&mut shell, 38);
            assert_eq!(shell.enrolment.extended, 1);
        }
    }

    #[test]
    fn a_slow_writer_gets_more_time_ten_times() {
        let mut shell = first_use();
        shell.enrolment.extensions = 10;
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        type_first_use(&mut shell, PhysicalKey::Enter);
        type_copy(&mut shell, "a1b01");
        // Nothing asked for time yet.
        type_first_use(&mut shell, PhysicalKey::F2);
        assert!(!shell.enrolment_reply(EnrolReply::MoreTime));
        let mut start = 0;
        for round in 1..=10 {
            assert!(!shell.advance_time(start + COPY_MS - ASK_MS - 1));
            assert!(shell.advance_time(start + COPY_MS - ASK_MS));
            assert_eq!(shell.notice(), UI.recovery_time);
            // The question comes once, and the person types on.
            assert!(!shell.advance_time(start + COPY_MS - ASK_MS + 1));
            assert_eq!(shell.recovery_copy[1].as_str(), "1");
            if round % 2 == 0 {
                type_first_use(&mut shell, PhysicalKey::F2);
            } else {
                shell.focus = GROUPS + 1;
                type_first_use(&mut shell, PhysicalKey::Enter);
            }
            // One request, and no comparison before its answer.
            type_first_use(&mut shell, PhysicalKey::F2);
            assert_eq!(shell.enrolment.extended, round);
            assert!(!shell.enabled(GROUPS) && shell.enabled(1));
            start += COPY_MS - 1;
            shell.advance_time(start);
            assert!(shell.enrolment_reply(EnrolReply::MoreTime));
            assert_eq!(shell.notice(), UI.recovery_time_added);
            assert!(shell.focus < GROUPS && shell.enabled(GROUPS));
            assert!(!shell.enrolment_reply(EnrolReply::MoreTime));
        }
        assert!(!shell.advance_time(start + COPY_MS - 1));
        type_first_use(&mut shell, PhysicalKey::F2);
        assert_eq!(shell.enrolment.extended, 10);
        assert!(shell.advance_time(start + COPY_MS));
        assert!(erased(&shell));
    }

    #[test]
    fn a_refusal_of_more_time_leaves_the_copy_as_it_was() {
        let mut shell = first_use();
        shell.enrolment.extensions = 10;
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        type_first_use(&mut shell, PhysicalKey::Enter);
        type_copy(&mut shell, "a1b01");
        assert!(shell.advance_time(COPY_MS - ASK_MS));
        type_first_use(&mut shell, PhysicalKey::F2);
        assert!(!shell.enabled(GROUPS));
        assert!(shell.enrolment_reply(EnrolReply::NoMoreTime));
        assert!(shell.focus < GROUPS && shell.enabled(GROUPS));
        assert_eq!(shell.recovery_copy[1].as_str(), "1");
        assert!(!shell.enrolment_reply(EnrolReply::NoMoreTime));
        // No second question, and the time did not change.
        assert!(!shell.advance_time(COPY_MS - 1));
        assert!(shell.advance_time(COPY_MS));
        assert!(erased(&shell));
    }

    #[test]
    fn the_question_for_more_time_does_not_press_or_erase_anything() {
        let (w, h, s) = (800, 500, 1);
        let press = |shell: &mut FirstUse, b: Rect, down: bool| {
            let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
            shell.mouse(at, down, down, w, h, s);
        };
        let place = |shell: &FirstUse, action: u8| {
            let mut controls = shell.controls(w, h, s).into_iter().flatten();
            controls.find(|c| c.action == action).unwrap().bounds
        };
        let mut shell = first_use();
        shell.enrolment.extensions = 10;
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        type_first_use(&mut shell, PhysicalKey::Enter);
        type_copy(&mut shell, "a1b0");
        shell.focus = 0;
        shell.keyboard = Some(Layout::Abc);
        let ask = COPY_MS - ASK_MS;
        shell.advance_time(ask - 1);
        // Backspace is held when the question takes the keyboard away.
        let board = shell.keyboard(w, h, s).unwrap();
        let (_, back) = board.keys().find(|(k, _)| *k == Key::Backspace).unwrap();
        press(&mut shell, back, true);
        assert!(shell.advance_time(ask) && shell.keyboard.is_none());
        press(&mut shell, back, false);
        shell.focus = 0;
        for tick in 1..9 {
            assert!(!shell.repeat_backspace(tick * MONOTONIC_HZ));
        }
        assert_eq!(shell.recovery_copy[0].as_str(), "A1B0");
        // A tap that was meant for a letter does not leave this page.
        for wait in [0, 1_000] {
            shell.advance_time(ask + wait);
            let cancel = place(&shell, 18);
            press(&mut shell, cancel, true);
            press(&mut shell, cancel, false);
            let left = shell.page() == Page::Users;
            assert_eq!(left, wait != 0);
            if left {
                return assert!(erased(&shell));
            }
            // A tap on a field brings the keyboard back, also before the answer.
            let field = place(&shell, GROUP + 1);
            press(&mut shell, field, true);
            press(&mut shell, field, false);
            assert!(shell.keyboard.is_some());
            shell.keyboard = None;
        }
    }

    #[test]
    fn an_answer_after_the_last_minute_still_leaves_time_to_ask() {
        let mut shell = first_use();
        shell.enrolment.extensions = 10;
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        type_first_use(&mut shell, PhysicalKey::Enter);
        type_copy(&mut shell, TEST_KEY);
        shell.advance_time(COPY_MS - ASK_MS - 1);
        type_first_use(&mut shell, PhysicalKey::Enter);
        shell.advance_time(COPY_MS - ASK_MS + ENROL_MS - 2);
        assert!(shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Group(4))));
        assert!(shell.advance_time(COPY_MS - ASK_MS + ENROL_MS - 1));
        assert_eq!(
            (shell.page(), shell.notice()),
            (Page::RecoveryCopy, UI.recovery_time)
        );
    }

    #[test]
    fn time_that_the_service_does_not_give_ends_as_before() {
        for refused in [false, true] {
            let mut shell = first_use();
            shell.enrolment.extensions = 10;
            shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
            assert!(shell.advance_time(COPY_MS - ASK_MS));
            type_first_use(&mut shell, PhysicalKey::F2);
            // The question goes along to the next page and back.
            shell.open(Page::RecoveryCopy);
            assert_eq!(shell.notice(), UI.recovery_time);
            if refused {
                let failure = EnrolReply::Failed(EnrolFailure::Rejected);
                assert!(shell.enrolment_reply(failure));
            } else {
                assert!(shell.advance_time(COPY_MS));
            }
            assert_eq!(shell.page(), Page::Users);
            assert!(erased(&shell) && !shell.time_asked);
            assert!(!shell.enrolment_reply(EnrolReply::MoreTime));
        }
    }

    #[test]
    fn a_wrong_copy_does_not_lengthen_the_ten_minutes() {
        let mut shell = first_use();
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        type_first_use(&mut shell, PhysicalKey::Enter);
        type_copy(&mut shell, &TEST_KEY.replace('9', "8"));
        shell.advance_time(COPY_MS - 1);
        type_first_use(&mut shell, PhysicalKey::Enter);
        let wrong = || EnrolReply::Failed(EnrolFailure::Group(4));
        assert!(shell.enrolment_reply(wrong()));
        // A second copy of the answer changes nothing.
        assert!(!shell.enrolment_reply(wrong()));
        // Typing replaces the wrong group and leaves the next one alone.
        type_copy(&mut shell, "2");
        assert_eq!(shell.recovery_copy[3].as_str(), "2");
        assert_eq!(shell.recovery_copy[4].len, 4);
        assert!(shell.advance_time(COPY_MS));
        assert_eq!(shell.page(), Page::Users);
        assert!(erased(&shell));
    }

    #[test]
    fn a_service_that_fails_or_stays_silent_ends_first_use() {
        for (reply, notice) in [
            (
                Some(EnrolReply::Failed(EnrolFailure::Rejected)),
                UI.setup_failed,
            ),
            (
                Some(EnrolReply::Failed(EnrolFailure::Unavailable)),
                UI.setup_unavailable,
            ),
            (Some(EnrolReply::Key("A1B0")), UI.setup_failed),
            (
                Some(EnrolReply::Key(&TEST_KEY.replace('A', "U"))),
                UI.setup_failed,
            ),
            (
                Some(EnrolReply::Key(&TEST_KEY.replace('-', " "))),
                UI.setup_failed,
            ),
            (None, UI.setup_failed),
        ] {
            let mut shell = first_use();
            assert!(match reply {
                Some(reply) => shell.enrolment_reply(reply),
                None => shell.advance_time(ENROL_MS),
            });
            assert_eq!((shell.page(), shell.notice()), (Page::Users, notice));
            assert!(erased(&shell));
        }
    }

    fn type_first_use<B: AuthBroker, E: ProfileEnrolment>(
        shell: &mut Shell<B, E>,
        key: PhysicalKey,
    ) {
        shell.key(
            KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers::default(),
            },
            1280,
            720,
            1,
        );
    }
}

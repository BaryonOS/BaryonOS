//! Compositor-owned navigation for the disposable VM. No account service,
//! keyring unlock, device authentication or kernel capability is fabricated:
//! sign-in is decided only by an [`AuthBroker`] reply and ticket, and a profile
//! is created only by one [`ProfileEnrolment::create`] call. Natively both are
//! the fail-closed defaults until Specialist B's trusted adapters exist.
mod blank;
mod desktop;
#[cfg(test)]
pub(crate) use desktop::with_settings;

use crate::apps::{window_slot, APP_SLOTS, MAX_APPS};
use crate::install::{self, Installer};
use crate::keyboard::{Key, Keyboard, Layout};
use crate::network::NetworkStatus;
use crate::orbit::{Orbit, State};
use crate::question::{Kind as Ask, News, Question, Questions};
use crate::recent_documents::RecentDocuments;
use crate::session::{
    Account, AccountId, AuthBroker, AuthFailure, AuthMethod, AuthPurpose, AuthRequest, BrokerReply,
    Error as FlowError, Phase, SessionFlow, SessionIdentity, UnavailableBroker, MAX_PASSWORD_BYTES,
};
use crate::settings::{self, Kind, Outcome, Settings, Target as SettingTarget};
use core::fmt::Write as _;
use core::num::NonZeroU16;
use nieuw_os_graphics::icon::orbital::Symbol;
use nieuw_os_graphics::text::labels::{self, UI};
use nieuw_os_graphics::theme::{Palette, ORBITAAL_CONTRAST, ORBITAAL_DARK, ORBITAAL_LIGHT};
use nieuw_os_graphics::tokens::{contrast, dark, light};
use nieuw_os_graphics::{cursor, Canvas, Font, Icon, Rect, Size, Weight};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use nieuw_os_settings_core::{Motion, Settings as Record};
use nieuw_os_settings_volume_example::proto;
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};
use zeroize::Zeroize;

pub(crate) fn desktop_shortcut(key: KeyboardEvent) -> bool {
    matches!(
        key.key,
        PhysicalKey::D | PhysicalKey::E | PhysicalKey::I | PhysicalKey::S
    ) && key.modifiers.super_key()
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
const fn setup_field_page(page: Page) -> bool {
    matches!(
        page,
        Page::ProfileName | Page::Password | Page::RecoveryCopy
    )
}
/// The TPM is locked out. The number stands at the end, so no language needs a plural form.
fn chip_locked(minutes: Option<NonZeroU16>, told: &mut TextBuf<NOTICE>) -> &str {
    let Some(minutes) = minutes else {
        return UI.sign_in_chip_locked();
    };
    let _ = write!(told, "{}{minutes}", UI.sign_in_chip_wait());
    told.as_str()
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
    /// An account was opened since the start, and its data did not reach the drive.
    RestartFirst,
    /// This computer has no security chip.
    NoChip,
    /// The security chip does not answer.
    ChipSilent,
    /// Nobody approved the way in which the computer started.
    StartChanged,
    /// The security chip takes no secret for now; see [`AuthFailure::ChipLocked`].
    ChipLocked(Option<NonZeroU16>),
    /// The drive with the sign-in data does not answer.
    DriveUnavailable,
    /// The computer gives no safe random numbers.
    RandomUnavailable,
    /// A newer version wrote the sign-in data or its drive.
    Newer,
    /// The sign-in data is damaged, or not of this computer.
    Damaged,
    /// The typed recovery key has an error that it shows itself.
    Typo,
    /// The recovery key opens no account here.
    WrongKey,
    /// The service does not listen yet.
    Throttled,
    /// The service ended while it stored a new password.
    Unknown,
}
/// Why the accounts could not be read, for [`Shell::accounts_unknown`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unread {
    Unknown,
    /// The drive does not answer.
    Drive,
    /// The stored data is damaged, or not of this computer.
    Damaged,
    /// A newer version wrote the data or its drive.
    Newer,
}
/// What the enrolment service answers, for [`Shell::enrolment_reply`].
pub enum EnrolReply<'a> {
    /// The recovery key: 8 groups of 4 with a hyphen between them.
    Key(&'a str),
    /// The profile is stored.
    Created(AccountId),
    Failed(EnrolFailure),
    /// The recovery key is right, so a new password can follow.
    KeyRight,
    /// The new password counts.
    Renewed,
    /// It does not, and the service listens again at this moment.
    Refused(EnrolFailure, Option<crate::session::RetryPolicy>),
}
const GROUPS: usize = 8;
/// 32 symbols and 7 hyphens.
const KEY_BYTES: usize = GROUPS * 5 - 1;
/// How long the recovery key can be copied; the service has the same limit.
const COPY_MS: u64 = 600_000;
/// How long the screen waits for an answer of the enrolment service.
const ENROL_MS: u64 = 60_000;
/// The service checks that both places are empty, saves and reads back. Allow
/// three storage waits at 100 Hz plus 30 seconds for the other enrolment work.
const SAVE_MS: u64 = 3 * nieuw_os_sdk_runtime::SYSTEM_REPLY_TICKS * 10 + 30_000;
/// When the screen says that the save takes longer than usual.
const SLOW_SAVE_MS: u64 = 10_000;
/// How far the recovery key of a new profile is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Recovery {
    None,
    /// The service makes the key.
    Making,
    /// The person copies the key.
    Shown,
    Extending,
    /// The service compares the copy and stores the profile.
    Checking,
}
/// How far a new password is in a recovery start. The pages of first use for the typed
/// key and for the password serve it, and no other page opens then.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Reset {
    /// Not a recovery start.
    Off,
    Key,
    /// The key goes to the service once the accounts are read.
    Listing,
    Checking,
    Password,
    /// It takes as long as the disk needs: only the service knows which password counts.
    Storing,
    Done,
}
impl Reset {
    const fn page(self) -> Option<Page> {
        match self {
            Self::Off => None,
            Self::Key | Self::Listing | Self::Checking => Some(Page::RecoveryCopy),
            Self::Password | Self::Storing => Some(Page::Password),
            Self::Done => Some(Page::Auth),
        }
    }
}
/// How far the person is who forgot the password, on the sign-in page of an ordinary start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Forgot {
    No,
    /// What will happen, with the choice to start it.
    Explained,
    /// The same choice, after an answer that the disk does not hold the request.
    Failed,
    Asking,
    /// The disk holds the request, so nobody types a password in this start any more.
    Asked,
}
/// When a wait takes the place of the text about a wrong recovery key.
const WRONG_KEY_MS: u64 = 5_000;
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
    /// Only the service can grant additional time.
    fn extend(&mut self) -> Result<(), EnrolFailure> {
        Err(EnrolFailure::Unavailable)
    }
    /// Sends the 32 symbols that the person typed.
    fn confirm(&mut self, copy: &[u8]) -> Result<(), EnrolFailure>;
    /// Sends a recovery key of 32 symbols. The answer is [`EnrolReply::KeyRight`]. `None`:
    /// there is no account, and the answer is that to a wrong key.
    fn check_key(&mut self, _: Option<AccountId>, _: &[u8]) -> Result<(), EnrolFailure> {
        Err(EnrolFailure::Unavailable)
    }
    /// Sends the new password, once for each right key. The answer is
    /// [`EnrolReply::Renewed`].
    fn renew(&mut self, _: &[u8]) -> Result<(), EnrolFailure> {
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
pub(crate) const EXTEND: u8 = 36;
const FORGOT: u8 = 46;
const START_RECOVERY: u8 = 47;
/// Below the other rows of the form.
const FORGOT_ROW: usize = 5;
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
/// Keep the primary action on the left and share the other half between Back and Cancel.
fn action_row(controls: &mut [Option<Control<'_>>], scale: u32) {
    halve(controls, 0, scale);
    let mut right = controls[1].unwrap().bounds;
    right.y = controls[0].unwrap().bounds.y;
    for control in controls[1..3].iter_mut().flatten() {
        control.bounds = right;
    }
    halve(controls, 1, scale);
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
/// Fills in the order and the marks of the language, such as `{month} {day}., {weekday}`.
fn write_date(out: &mut impl core::fmt::Write, order: &str, weekday: &str, day: u32, month: &str) {
    for piece in order.split_inclusive('}') {
        let (marks, name) = piece.split_once('{').unwrap_or((piece, ""));
        let _ = match name {
            "weekday}" => write!(out, "{marks}{weekday}"),
            "day}" => write!(out, "{marks}{day}"),
            "month}" => write!(out, "{marks}{month}"),
            _ => out.write_str(marks),
        };
    }
}

// A warning that was cut off would not be recognised, and the user could not shut down:
// `tests/notice_texts.rs` measures every language.
pub const NOTICE: usize = 192;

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
    [
        UI.app_files(),
        UI.selected_file(),
        UI.read_action(),
        UI.once(),
    ]
}
const REVIEW_BLANK: u8 = 37;
const KEEP_BLANK: u8 = 38;
const APPLY_BLANK: u8 = 39;
const REFUSE: u8 = 40;
const ALLOW: u8 = 41;
const SHOW_DESKTOP: u8 = 42;
const RESTORE_WINDOWS: u8 = 43;
const OPEN_NOTIFICATIONS: u8 = 44;
const OPEN_WINDOWS: u8 = 45;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    None,
    Activate(usize),
    Notifications,
    Windows,
    /// Start an app that ended. Init decides whether it may.
    Open(usize),
    /// The name on this line of the desktop, from 1.
    OpenDocument(usize),
    Hide(usize),
    RunQuantum,
    Shutdown,
    Restart,
    /// An app key with the modifiers selected for this tap.
    Type(PhysicalKey, ui_core::KeyboardModifiers),
}
/// Whether an app runs, and if not, why it cannot be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Run {
    Running,
    Ended,
    Starting,
    NotStarted,
    TooOften,
    NoRoom,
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
    pub(crate) action: u8,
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
        Option<u16>,
        settings::Theme,
        Motion,
        (settings::PointerSize, bool),
        settings::Input,
        settings::Timers,
        settings::Region,
    ),
    Restore {
        desired: Record,
        previous: Option<Record>,
        /// The last change goes back, or comes again; otherwise a reset or its undo.
        change: bool,
        /// A reset, which its notice says also after the page was left.
        resets: bool,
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
    reviewing_blank: Option<(settings::Timers, settings::Timers)>,
    query: [u8; 64],
    query_len: usize,
    caret: usize,
    keyboard: Option<Layout>,
    /// The button went down on the on-screen keyboard for an app.
    on_board: bool,
    /// The app that the on-screen keyboard can type into.
    front: Option<usize>,
    upper: bool,
    app_modifiers: ui_core::KeyboardModifiers,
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
    /// When a result in Search opened Session.
    session_at: Option<u64>,
    /// An app kept the computer on while the page covered its question.
    pub(crate) asks: bool,
    /// The person asked to see the password of this attempt.
    revealed: bool,
    /// The native scene has no broker yet, so its tests ask for the form.
    #[cfg(test)]
    pub(crate) form_in_test: bool,
    #[cfg(test)]
    pub(crate) recovery_in_test: bool,
    #[cfg(test)]
    pub(crate) update_in_test: bool,
    /// See `show_recovery_copy`.
    recovery_shown: bool,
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
    pub(crate) desktop_focus: Option<u8>,
    /// The names that the desktop shows, from Files.
    pub documents: RecentDocuments,
    /// Apps that exited cleanly and have no window (#1041).
    pub closed: [bool; MAX_APPS],
    /// Started with the session and not opened by a person yet.
    unopened: [bool; MAX_APPS],
    /// The desktop was in view since the start.
    started: bool,
    pub(crate) run: [Run; MAX_APPS],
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
    /// The stored record before the edits that wait for their answer.
    before_edit: Option<Record>,
    /// A refused input must not be acknowledged by an earlier restoration.
    declined: bool,
    /// A requested change was not confirmed: `settings::NOT_SAVED` in the report.
    unsaved: bool,
    /// A save had no answer in time; it may still land.
    lost_set: bool,
    /// Where the pointer changed the text size. All rows move, but another click
    /// without moving the pointer is meant for the same control. A key ends this.
    text_click: Option<(u32, u32)>,
    clock: [u8; 9],
    /// The clock shows universal time, and the desktop says so.
    pub(crate) clock_utc: bool,
    clock_valid: bool,
    date: [u8; 10],
    /// The reading that `date` and the lines with words come from.
    unix: Option<i64>,
    // Greek and Bulgarian letters take two bytes each.
    orbit_date: TextBuf<24>,
    lock_date: TextBuf<64>,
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
    extensions: u8,
    recovery_key: TextBuf<KEY_BYTES>,
    recovery_copy: [TextBuf<4>; GROUPS],
    /// The group that the person has to correct, until the next change.
    wrong_copy: Option<usize>,
    reset: Reset,
    /// When `reset` stops waiting for the service or for the person.
    reset_until: u64,
    /// The service refuses a recovery key before the first moment. The page counts down
    /// from the second.
    reset_wait: Option<(u64, u64)>,
    /// The service ended while it stored a new password, and nobody knows which one counts.
    reset_unknown: bool,
    forgot: Forgot,
    /// The answer came, and nobody restarted the computer yet.
    recovery_restart: bool,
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
            reviewing_blank: None,
            query: [0; 64],
            query_len: 0,
            caret: 0,
            keyboard: None,
            on_board: false,
            front: None,
            upper: false,
            app_modifiers: Default::default(),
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
            session_at: None,
            asks: false,
            revealed: false,
            #[cfg(test)]
            form_in_test: false,
            #[cfg(test)]
            recovery_in_test: false,
            #[cfg(test)]
            update_in_test: false,
            recovery_shown: false,
            caps_lock: false,
            last_open: None,
            pressed: None,
            held_keys: 0,
            activators: 0,
            desktop_restore: None,
            desktop_focus: None,
            documents: RecentDocuments::new(),
            hidden: core::array::from_fn(|index| index >= 2),
            closed: core::array::from_fn(|index| index >= 2),
            unopened: [false; MAX_APPS],
            started: false,
            run: [Run::Running; MAX_APPS],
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
            before_edit: None,
            declined: false,
            unsaved: false,
            lost_set: false,
            text_click: None,
            clock: *b"--:-- UTC",
            clock_utc: false,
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
            extensions: 0,
            recovery_key: TextBuf::new(),
            recovery_copy: [const { TextBuf::new() }; GROUPS],
            wrong_copy: None,
            reset: Reset::Off,
            reset_until: 0,
            reset_wait: None,
            reset_unknown: false,
            forgot: Forgot::No,
            recovery_restart: false,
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
    pub fn motion(&self) -> Motion {
        if self.settings.motion_stopped {
            Motion::None
        } else if self.reduced_motion {
            Motion::Reduced
        } else {
            Motion::Normal
        }
    }
    fn accepts_pin_user(&self, user: u64) -> bool {
        !self.held
            && self.flow.phase() == Phase::Desktop
            && !self.signs_in()
            && self.page != Page::Installer
            && !onboarding(self.page)
            && matches!(self.flow.identity(), Some(SessionIdentity::Authenticated(id)) if id.get() == user)
    }

    /// Reconcile only the open account with the kernel's current PPR1 binding.
    /// Returns whether the visible Settings page needs repainting.
    pub fn update_personal_pins<T: nieuw_os_sdk_runtime::preferences::Transport>(
        &mut self,
        pins: &mut crate::personal_pins::PersonalPins<T>,
        binding: Option<nieuw_os_sdk_runtime::preferences::Binding>,
    ) -> bool {
        let current = binding.filter(|b| self.accepts_pin_user(b.user));
        let before = self.settings;
        if !pins.turn(&mut self.settings, current) || self.page != Page::Settings {
            return false;
        }
        self.reconcile_pin_focus(before);
        true
    }
    fn reconcile_pin_focus(&mut self, before: Settings) {
        let view = self.settings_view();
        let was = before.targets(view).nth(self.focus);
        let same = was.and_then(|target| self.settings.control_focus(target, view));
        let next = same
            .or_else(|| self.settings.control_focus(SettingTarget::EditPins, view))
            .unwrap_or(0);
        // Mouse release rechecks the action under the pointer. The edit
        // button alone reuses its action for reload and for editing.
        if same.is_none()
            || (self.pressed == Some(SettingTarget::EditPins.action())
                && !matches!(
                    (before.pin_state, self.settings.pin_state),
                    (
                        settings::PinState::Saving,
                        settings::PinState::Saving | settings::PinState::Ready
                    )
                ))
        {
            self.cancel_pointer();
        }
        self.focus = next;
    }
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }
    /// The shown system high-contrast setting (the Contrast theme).
    pub fn high_contrast(&self) -> bool {
        self.settings.theme() == settings::Theme::Contrast
    }
    /// The local choice applies immediately without a service. Otherwise wait for confirmation.
    pub fn text_percent(&self) -> u16 {
        self.service
            .as_ref()
            .map_or(self.settings.text_percent, settings::Client::text_percent)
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
        self.settings.changed = None;
        self.settings.reset = None;
        self.before_edit = None;
        self.wanted = None;
        self.declined = false;
        self.unsaved = false;
        // Not read yet: the page says what the desktop does until then.
        self.settings.region.hide_documents = true;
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
        // The confirmation may insert or remove Reset or Undo immediately before Close.
        let id = |target: SettingTarget| 80 + u32::from(target.action() - 64);
        let focused = (self.page == Page::Settings).then(|| self.control_id(self.focus));
        let closing = focused == Some(id(SettingTarget::Back));
        let undoing = focused == Some(id(SettingTarget::UndoChange));
        let outcome = self
            .service
            .as_mut()
            .and_then(|client| client.accept(sender, cap_count, tag, payload));
        self.lost_set &= outcome.is_none();
        let changed = self.settings_outcome(outcome);
        if changed && (closing || undoing) {
            let last = self.settings.targets(self.settings_view()).count() - 1;
            // Without its row Undo leaves the focus on the row above, never on Close.
            self.focus = if closing {
                last
            } else {
                self.focus.min(last - 1)
            };
        }
        changed
    }
    /// The settings service said that the last saved change may be missing.
    pub fn change_lost(&self) -> bool {
        self.service
            .as_ref()
            .is_some_and(settings::Client::change_lost)
    }
    /// Advances the request deadline clock; true if the view changed.
    pub fn settings_tick(&mut self, now: u64) -> bool {
        self.set_time(now);
        let outcome = self
            .service
            .as_mut()
            .and_then(|client| client.expire(self.service_now));
        let lost_get = matches!(outcome, Some(Outcome::Failed(Kind::Get)));
        self.lost_set |= matches!(outcome, Some(Outcome::Failed(Kind::Set)));
        let lost_set = self.lost_set;
        let mut changed = self.settings_outcome(outcome);
        // A change that was refused meanwhile keeps its own notice.
        if self.page == Page::Settings
            && self.notice.as_str().is_empty()
            && (self.service.as_ref()).is_some_and(|c| c.slow_save(self.service_now))
        {
            self.set_settings_notice(UI.fs_saving());
            changed = !self.notice.as_str().is_empty();
        }
        // The service answers only once the volume has mounted, which can
        // outlast one deadline at boot: ask again until a record is confirmed.
        // A refused send (service gone) aborts instead and is not retried.
        // Also after a save without an answer, which may still have landed.
        if lost_get {
            // Discard the expired frame even if the first dispatch was delayed.
            self.service_out = self
                .service
                .as_mut()
                .filter(|client| lost_set || !client.has_record())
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
                    name.set(UI.ask_unverified());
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
                let (input, timers, region) = self
                    .service
                    .as_ref()
                    .map_or_else(Default::default, |c| (c.input(), c.timers(), c.region()));
                self.settings.set_theme(theme);
                self.reduced_motion = reduced_motion;
                self.settings.motion_stopped = self
                    .service
                    .as_ref()
                    .and_then(settings::Client::stored)
                    .is_some_and(|s| s.motion() == Motion::None);
                self.settings.text_percent = self.text_percent();
                self.pointer = pointer;
                self.settings.input = input;
                self.settings.timers = timers;
                self.show_region(region);
                // Every change that was stored can go back, also when a later one was refused.
                let stored = self.service.as_ref().and_then(settings::Client::stored);
                if stored.is_some() && stored != self.before_edit {
                    self.settings.changed = self.before_edit.take().or(self.settings.changed);
                }
                if let Some(stored) = stored.filter(|_| self.settings.reset.is_some()) {
                    self.propose_reset(stored);
                }
                // Only a stored record equal to the user's choice settles it.
                let notice = match self.wanted {
                    Some(Choice::Restore {
                        desired,
                        previous,
                        change,
                        resets,
                    }) if self.service.as_ref().and_then(settings::Client::stored)
                        == Some(desired) =>
                    {
                        self.wanted = None;
                        let previous = previous.filter(|&old| old != desired);
                        (self.settings.undo, self.settings.changed) = if change {
                            (None, previous)
                        } else {
                            (previous, None)
                        };
                        if self.page != Page::Settings {
                            ""
                        } else if resets || !change && desired == region.put(proto::defaults()) {
                            UI.settings_reset()
                        } else {
                            UI.settings_restored()
                        }
                    }
                    Some(Choice::Edit(size, t, m, p, keys, times, place))
                        if !defaulted
                            && size.is_none_or(|percent| {
                                stored.is_some_and(|r| r.text_scale_percent() == percent)
                            })
                            && (t, m, p, keys, times, place)
                                == (theme, self.motion(), pointer, input, timers, region) =>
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
                    self.set_settings_notice(UI.settings_not_saved());
                } else if defaulted {
                    self.set_settings_notice(UI.settings_defaulted());
                } else {
                    self.set_settings_notice(notice);
                }
            }
            Outcome::Failed(Kind::Set) => {
                self.unsaved = true;
                self.set_settings_notice(UI.settings_not_saved());
                // A timed-out SET may still have committed: resync from the service.
                if let Some(client) = self.service.as_mut() {
                    self.service_out = client.get(self.service_now);
                }
            }
            Outcome::Failed(Kind::Get) => {
                // A lost read settles nothing: an unconfirmed choice stays unsaved.
                let unsaved = self.declined || self.wanted.is_some();
                let changed = self.unsaved != unsaved;
                self.unsaved = unsaved;
                let text = if self.unsaved {
                    UI.settings_not_saved()
                } else {
                    UI.no_settings()
                };
                return self.set_settings_notice(text) || changed;
            }
        }
        true
    }
    fn set_settings_notice(&mut self, text: &str) -> bool {
        // The lockout countdown owns the notice while it runs, and the user must be able
        // to read that a change may be lost before the session stops. Before a sign-in
        // the notice is the only answer to a stop. It also says why there is no list of
        // accounts: the settings are on the same drive and fail for the same reason.
        if !self.countdown
            && self.notice.as_str() != UI.storage_unconfirmed()
            && !(self.entry_page() && self.stop_notice())
            && !(self.page == Page::Users && self.listing == Listing::Unread)
            && self.notice.as_str() != text
        {
            self.notice.set(text);
            true
        } else {
            false
        }
    }
    /// Local mode applies at once; service mode only sends and waits.
    #[allow(clippy::too_many_arguments)]
    fn change_setting(
        &mut self,
        percent: Option<u16>,
        theme: settings::Theme,
        motion: Motion,
        pointer: (settings::PointerSize, bool),
        input: settings::Input,
        timers: settings::Timers,
        region: settings::Region,
        notice: &str,
    ) {
        let Some(client) = self.service.as_mut() else {
            self.settings.set_theme(theme);
            if let Some(size) = percent {
                self.settings.text_percent = size;
            }
            self.reduced_motion = motion != Motion::Normal;
            self.settings.motion_stopped = motion == Motion::None;
            self.pointer = pointer;
            self.settings.input = input;
            self.settings.timers = timers;
            self.show_region(region);
            self.set_settings_notice(notice);
            return;
        };
        if client.busy() && matches!(self.wanted, Some(Choice::Restore { .. })) {
            self.decline_change();
            return;
        }
        self.declined = false;
        let choice = Some(Choice::Edit(
            percent, theme, motion, pointer, input, timers, region,
        ));
        self.settings.undo = None;
        if self.before_edit.is_none() {
            self.before_edit = client.stored().filter(|_| self.page == Page::Settings);
        }
        match client.set_all(
            self.service_now,
            percent,
            theme,
            motion,
            pointer,
            input,
            timers,
            region,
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
                self.set_settings_notice(UI.settings_not_saved());
            }
        }
        // The choice is kept until a stored record confirms it.
        self.wanted = choice;
    }
    /// Every text is read again for the next frame.
    fn show_region(&mut self, region: settings::Region) {
        self.settings.region = region;
        self.set_clock(self.unix);
        if !labels::set_language(region.language.code()) {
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
        self.set_settings_notice(UI.settings_not_saved());
    }

    fn restore_settings(&mut self) {
        let Some(current) = self.service.as_ref().and_then(settings::Client::stored) else {
            return;
        };
        if let Some(original) = self.settings.undo {
            self.store_record(current, original, None, false);
        } else if self.propose_reset(current) {
            self.settings.show_start();
            self.set_settings_notice("");
        } else {
            // Nothing to choose, but a refused change may still need its write.
            self.store_record(current, Self::usual(current), Some(current), false);
        }
    }
    /// The defaults for this person. The language and the time zone stay: a reset must
    /// not make the screen unreadable.
    fn usual(current: Record) -> Record {
        settings::Region::of(current).put(proto::defaults())
    }
    /// Shows what a reset would change, with the focus where it was or on the first
    /// setting. False, and back to the page, when nothing differs.
    fn propose_reset(&mut self, current: Record) -> bool {
        let was = self.settings.targets(self.settings_view()).nth(self.focus);
        let open = self.settings.propose(current, Self::usual(current));
        let view = self.settings_view();
        let same = was.and_then(|target| self.settings.control_focus(target, view));
        let first = |target| matches!(target, SettingTarget::Proposed(_) | SettingTarget::Reset);
        self.focus = same
            .or_else(|| self.settings.targets(view).position(first))
            .unwrap_or(0);
        open
    }
    fn close_reset(&mut self) {
        self.settings.reset = None;
        self.settings.show_start();
        self.focus = self
            .settings
            .control_focus(SettingTarget::Reset, self.settings_view())
            .unwrap_or(0);
    }
    fn apply_reset(&mut self) {
        let Some(client) = self.service.as_ref() else {
            return;
        };
        let Some(current) = client.stored() else {
            return;
        };
        if client.busy() {
            self.set_settings_notice(UI.fs_saving());
        } else if let Some(desired) = self.settings.proposed(current, Self::usual(current)) {
            self.close_reset();
            self.store_record(current, desired, Some(current), false);
        } else {
            self.set_settings_notice(UI.reset_none());
        }
    }
    /// Puts the last change back. The same row then brings it again.
    fn undo_change(&mut self) {
        let current = self.service.as_ref().and_then(settings::Client::stored);
        if let (Some(current), Some(before)) = (current, self.settings.changed) {
            self.store_record(current, before, Some(current), true);
        }
    }
    fn store_record(
        &mut self,
        current: Record,
        desired: Record,
        previous: Option<Record>,
        change: bool,
    ) {
        let Some(client) = self.service.as_mut() else {
            return;
        };
        if client.busy() {
            if !matches!(self.wanted, Some(Choice::Restore { desired: pending, .. }) if pending == desired)
            {
                self.decline_change();
            }
            return;
        }
        if desired == current && !self.unsaved {
            self.set_settings_notice(UI.settings_already_default());
            return;
        }
        if let Some(frame) = client.set_record(self.service_now, desired) {
            self.service_out = Some(frame);
            self.declined = false;
            self.before_edit = None;
            self.wanted = Some(Choice::Restore {
                desired,
                previous,
                change,
                // The way back from a reset brings no earlier record.
                resets: !change && previous.is_some(),
            });
            self.set_settings_notice(UI.fs_saving());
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
            kept: self
                .service
                .as_ref()
                .map_or(UI.temporary(), settings::Client::kept),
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
    /// Settings says why USB is off. Returns whether that changed.
    pub fn set_usb_off(&mut self, reason: Option<u8>) -> bool {
        core::mem::replace(&mut self.settings.usb_off, reason) != reason
    }
    pub const fn usb_off(&self) -> Option<u8> {
        self.settings.usb_off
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
                .targets(self.settings_view())
                .nth(index)
                .map_or(80, |target| 80 + u32::from(target.action() - 64));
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
    /// Whether the page lies over a dimmed desktop. The apps still get no input.
    /// Lock, sign-in, setup and every other page hide them completely.
    pub fn shows_desktop(&self) -> bool {
        !self.held
            && !self.high_contrast()
            && matches!(
                self.page,
                Page::Launcher | Page::Search | Page::Settings | Page::Session
            )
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
            Job::Available => UI.launcher_hint(),
            Job::Running => UI.quantum_running(),
            Job::Busy => UI.quantum_busy(),
            Job::Failed => UI.quantum_failed(),
            Job::Result(..) => UI.quantum_result(),
        });
        if let Job::Result(zero, one) = job {
            let _ = write!(line, " · Bell · 4096 · 00 = {zero} · 11 = {one}");
        }
    }

    pub fn notice(&self) -> &str {
        let text = self.notice.as_str();
        if self.page == Page::Settings && self.unsaved && !self.countdown && text.is_empty() {
            UI.settings_not_saved()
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
                    Some(q) if q.back == 1 => UI.editor_previous(),
                    _ => UI.editor_earlier(),
                };
                let [about, effect] = match self.asked() {
                    Some(Ask::Recover) => [version, UI.ask_recover_effect()],
                    Some(Ask::Export) => [UI.ask_export_original(), UI.ask_export_effect()],
                    _ => [version, UI.ask_restore_effect()],
                };
                [self.asking.as_str(), about, effect, ""]
            }
            Page::Auth if self.sign_in_form() => {
                [
                    if self.caps_lock {
                        UI.caps_lock_on()
                    } else {
                        ""
                    },
                    // The place of the line about a PIN, which does not exist yet.
                    "",
                    // Under the board, which says the same with its own letters.
                    if self.keyboard.is_some() {
                        ""
                    } else {
                        UI.keyboard_layout()
                    },
                    "",
                ]
            }
            Page::Language => [UI.language(), UI.input(), "", ""],
            Page::Storage => [UI.device_storage(), "", "", ""],
            Page::Summary => [
                self.summary.as_str(),
                UI.language_input(),
                UI.device_storage(),
                "",
            ],
            Page::RecoveryKey if self.recovery_key.len == KEY_BYTES => {
                let key = self.recovery_key.as_str();
                let half = KEY_BYTES / 2;
                [
                    &key[..half],
                    &key[half + 1..],
                    UI.recovery_key_once(),
                    UI.recovery_key_private(),
                ]
            }
            Page::Settings => {
                let view = self.settings_view();
                self.settings.notes(view.query, view.kept)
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
    /// The password form for an account that the service can check.
    fn sign_in_form(&self) -> bool {
        self.page == Page::Auth
            && !self.broker.recovery_copy()
            && self.reset == Reset::Off
            && self.forgot == Forgot::No
            && self.password_available()
    }
    /// The way out for a person who forgot the password, below the form.
    fn offers_recovery(&self) -> bool {
        #[cfg(test)]
        if self.recovery_in_test {
            return self.sign_in_form();
        }
        self.sign_in_form() && self.broker.offers_recovery()
    }
    /// The answer of the service. After a lock nobody waits for it.
    pub fn recovery_reply(&mut self, asked: bool) -> bool {
        if self.forgot != Forgot::Asking {
            return false;
        }
        if asked {
            self.forgot = Forgot::Asked;
            self.recovery_restart = true;
        } else {
            self.forgot = Forgot::Failed;
        }
        // Nothing may press Restart by accident; see `show_failure`.
        self.focus = if asked { 3 } else { 0 };
        true
    }
    /// Once, when the computer has to restart for the recovery environment.
    pub fn take_recovery_restart(&mut self) -> bool {
        core::mem::take(&mut self.recovery_restart)
    }
    /// Back to the form. While the request runs, only its answer ends the page, and then the
    /// computer restarts.
    fn leave_forgot(&mut self) {
        if !matches!(self.forgot, Forgot::Asking | Forgot::Asked) {
            self.open(Page::Auth);
        }
    }
    fn ask_recovery(&mut self) {
        if matches!(self.forgot, Forgot::Explained | Forgot::Failed) {
            self.forgot = match self.broker.ask_recovery() {
                Ok(()) => Forgot::Asking,
                Err(_) => Forgot::Failed,
            };
        }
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
            return UI.locked();
        }
        match self.last_open {
            None if self.starts_with_update() => UI.after_update(),
            None => UI.device_started(),
            Some(id) if Some(id) == self.local_account() => UI.signed_out(),
            Some(_) => UI.not_signed_in(),
        }
    }
    /// The card beside the sign-in form in a start that tries an update, until somebody
    /// signed in. Nothing in it can be pressed. Without room, or under the board for
    /// typing, only the line above the name tells it.
    pub(crate) fn update_card(&self, width: u32, height: u32, scale: u32) -> Option<UpdateCard> {
        if !self.sign_in_form()
            || self.last_open.is_some()
            || !self.starts_with_update()
            || self.keyboard(width, height, scale).is_some()
        {
            return None;
        }
        let (p, s) = (self.panel(width, height, scale), scale as i32);
        let x = p.x + ((12 + self.wide(384) + 28) * scale) as i32;
        let room = (width as i32 - 16 * s - x).max(0) as u32;
        let card = room.min(self.wide(320) * scale);
        if card < self.wide(200) * scale {
            return None;
        }
        let top = p.y.max(44 * s) + 8 * s;
        let inner = card - 32 * scale;
        let mut y = top + 16 * s;
        let lines = update_texts().map(|(text, size, weight)| {
            let font = self.font(size, weight, scale);
            let rows = settings::wrap(text, font, inner).count() as u32;
            let at = Rect::new(
                x + 16 * s,
                y,
                inner,
                rows * settings::line_height(font, scale) * scale,
            );
            y += at.height as i32 + 8 * s;
            at
        });
        let bounds = Rect::new(x, top, card, (y + 8 * s - top) as u32);
        // A reason or a warning is more important, and larger letters make it wider.
        let covered = [
            (self.notice(), self.notice_bounds(p, scale)),
            (self.lines()[0], self.line_bounds(0, p, scale)),
        ]
        .into_iter()
        .any(|(text, at)| !text.is_empty() && at.intersects(bounds));
        let fits = y + 8 * s <= power_area(width, height, scale).y;
        (fits && !covered).then_some(UpdateCard { bounds, lines })
    }
    pub(crate) fn starts_with_update(&self) -> bool {
        #[cfg(test)]
        if self.update_in_test {
            return true;
        }
        self.broker.update_trial()
    }
    /// Control action of the text field at `index`, if it is one.
    fn field_action(&self, index: usize) -> Option<u8> {
        match (self.page, index) {
            (Page::Search, 0) => Some(14),
            (Page::Settings, 0) => Some(64),
            (Page::Auth, 0)
                if !self.ended()
                    && self.forgot == Forgot::No
                    && self.flow.selected_account() != Some(Account::VmGuest) =>
            {
                Some(23)
            }
            (Page::ProfileName, 0) => Some(24),
            (Page::Password, 0) => Some(25),
            (Page::Password, 1) => Some(26),
            (Page::RecoveryCopy, 0..GROUPS) => Some(GROUP + index as u8),
            _ => None,
        }
    }
    /// False for the field and its button while a request runs and after the
    /// flow ended. While the service makes the person wait, only the button is.
    pub fn enabled(&self, index: usize) -> bool {
        match self.page {
            Page::RecoveryCopy if index == GROUPS && self.reset != Reset::Off => {
                return self.reset == Reset::Key && self.reset_wait.is_none()
            }
            Page::RecoveryCopy if index <= GROUPS + 1 && self.reset != Reset::Off => {
                return self.reset == Reset::Key
            }
            // Both fields and the button; Restart stays, because a start loses nothing.
            Page::Password if self.reset == Reset::Storing => return index > 4,
            Page::Settings if self.settings.loading(SettingTarget::EditPins) => {
                return self
                    .settings
                    .control_focus(SettingTarget::EditPins, self.settings_view())
                    != Some(index);
            }
            Page::RecoveryKey if index == 0 => return self.recovery == Recovery::Shown,
            Page::RecoveryCopy if index <= GROUPS + 1 => return self.recovery == Recovery::Shown,
            _ => {}
        }
        if self.page == Page::Auth && self.forgot != Forgot::No {
            return self.forgot != Forgot::Asking;
        }
        let submit = self.submit_index();
        // While a password is checked, its answer comes first.
        if self.offers_recovery() && index == FORGOT_ROW {
            return !matches!(
                self.flow.phase(),
                Phase::Authenticating | Phase::SessionStarting
            );
        }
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
        self.page == Page::Auth
            && (self.flow.phase() == Phase::Unavailable
                || self.broker.recovery_copy()
                || self.reset == Reset::Done
                || self.forgot == Forgot::Asked)
    }
    /// How much closer the buttons are to the long text of this page when it is
    /// large: most languages need one line more than English, with a notice below.
    fn long_text_up(&self) -> u32 {
        let long = self.broker.recovery_copy() || self.forgot == Forgot::Explained;
        u32::from(long && self.text_percent() > 100) * 44
    }
    /// In a start of the recovery copy one page takes the place of all others, so that
    /// nobody types a password that cannot work. Returns whether it came now.
    pub fn show_recovery_copy(&mut self) -> bool {
        let shows = self.broker.recovery_copy() && self.installer.is_none() && !self.recovery_shown;
        if shows {
            self.recovery_shown = true;
            // With a password that was being typed.
            self.withdraw();
            self.open(Page::Auth);
        }
        shows | self.show_recovery_start()
    }
    /// The same for a start in which the recovery key opens the way to a new password.
    fn show_recovery_start(&mut self) -> bool {
        let shows = self.broker.recovery_start()
            && !self.broker.recovery_copy()
            && self.installer.is_none()
            && self.reset == Reset::Off;
        if shows {
            self.reset = Reset::Key;
            self.withdraw();
            self.open(Page::RecoveryCopy);
            self.read_accounts(false);
            self.notice.clear();
        }
        shows
    }
    /// Whether the notice is the lockout time, which changes every second.
    pub(crate) fn counting_down(&self) -> bool {
        self.countdown && !self.stop_notice()
    }
    /// Whether the notice says why the computer stays on.
    fn stop_notice(&self) -> bool {
        [
            UI.storage_busy(),
            UI.storage_unconfirmed(),
            UI.app_stop_timeout(),
            UI.app_stop_locked(),
        ]
        .contains(&self.notice.as_str())
    }
    /// Text-field semantics of control `index`.
    pub fn field(&self, index: usize) -> Option<Field<'_>> {
        Some(match self.field_action(index)? {
            14 | 64 => Field::Text(self.query()),
            24 => Field::Text(self.name.as_str()),
            group @ GROUP..=GROUP_END => Field::Secure {
                filled: self.recovery_copy[usize::from(group - GROUP)].len > 0,
            },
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
            Page::Users => UI.select_user(),
            Page::Auth if self.broker.recovery_copy() => UI.system_damaged(),
            Page::Auth if self.reset == Reset::Done => UI.reset_done(),
            Page::Auth if self.forgot == Forgot::Asked => UI.forgot_asked(),
            Page::Auth if self.forgot != Forgot::No => UI.forgot_password(),
            Page::Password if self.reset != Reset::Off => UI.reset_password(),
            Page::Auth if self.sign_in_form() => self.account_name(),
            Page::Auth => UI.sign_in(),
            Page::Unlocking => UI.open_desktop(),
            Page::Search if self.reviewing_blank.is_some() => UI.blank_proposal(),
            Page::Search => UI.search_actions(),
            Page::Settings => self.settings.heading(self.query()),
            Page::Session => UI.session(),
            Page::Capability => UI.files_access(),
            Page::Question => match self.asked() {
                Some(Ask::Recover) => UI.ask_recover(),
                Some(Ask::Export) => UI.ask_export(),
                _ => UI.ask_restore(),
            },
            Page::Welcome => UI.welcome(),
            Page::Language => UI.setup_language(),
            Page::ProfileName => UI.profile_name(),
            Page::Password => UI.password(),
            Page::Storage => UI.setup_storage(),
            Page::Summary => UI.summary(),
            Page::RecoveryKey => UI.recovery_key(),
            Page::RecoveryCopy => UI.recovery_copy(),
            Page::Launcher => UI.menu(),
            _ => UI.product(),
        }
    }
    fn profiles(&self) -> impl Iterator<Item = &Profile> {
        self.accounts.iter().flatten()
    }
    fn account_name(&self) -> &str {
        self.profiles()
            .find(|p| Some(p.id) == self.local_account())
            .map_or(UI.local_profile(), |p| p.name.as_str())
    }
    /// Panel subtitle of the current page.
    pub fn detail(&self) -> &str {
        match self.page {
            Page::Users => UI.pick_local_profile(),
            Page::Auth if self.broker.recovery_copy() => UI.system_damaged_why(),
            Page::Auth if self.reset == Reset::Done => UI.reset_done_why(),
            Page::Auth if self.forgot != Forgot::No => match self.forgot {
                Forgot::Asked => UI.forgot_asked_why(),
                Forgot::Asking => UI.forgot_asking(),
                Forgot::Failed => UI.forgot_failed(),
                Forgot::No | Forgot::Explained => UI.forgot_why(),
            },
            Page::RecoveryCopy if self.reset_unknown => UI.reset_unknown(),
            Page::RecoveryCopy if self.reset != Reset::Off => UI.reset_key_why(),
            Page::Auth if self.flow.selected_account() == Some(Account::VmGuest) => {
                UI.guest_no_keys()
            }
            Page::Auth if self.ended() => "",
            Page::Auth if self.sign_in_form() => self.reason(),
            Page::Auth => UI.no_account_service(),
            Page::Welcome => UI.create_here(),
            Page::Language => UI.change_language_later(),
            Page::ProfileName => UI.name_prompt(),
            Page::Password => UI.choose_password(),
            Page::Storage => UI.no_vendor(),
            Page::Summary => UI.verify_choices(),
            Page::RecoveryKey => UI.recovery_key_why(),
            Page::RecoveryCopy => UI.recovery_copy_why(),
            Page::Unlocking => UI.desktop_ready(),
            Page::Search => UI.search_detail(),
            Page::Settings if self.settings.category() == 2 && self.query().is_empty() => {
                self.network_detail()
            }
            Page::Settings => self.settings.detail(
                self.query(),
                self.service
                    .as_ref()
                    .map_or(UI.temporary(), settings::Client::kept),
            ),
            Page::Session if self.authenticated_session() => self.account_name(),
            Page::Session => UI.public_session(),
            Page::Capability => UI.permission_example(),
            Page::Question => UI.ask_detail(),
            Page::Launcher if self.quantum_retired => UI.quantum_failed(),
            Page::Launcher => self
                .quantum
                .as_ref()
                .map_or(UI.launcher_hint(), TextBuf::as_str),
            _ => "",
        }
    }
    /// Place of `lines()[line]` in `panel`.
    pub(crate) fn line_bounds(&self, line: usize, panel: Rect, scale: u32) -> Rect {
        if self.page == Page::Settings {
            return self
                .settings
                .text_bounds(panel, scale, self.settings_view())[1 + line];
        }
        let s = scale as i32;
        let (x, y) = if self.sign_in_form() {
            let [_, first, second, .., last] = self.form_rows(scale);
            // The first line begins under the field, which grows with its row.
            let first = first + self.row(scale) - 44;
            let place = [152 + first, 178 + second, 330 + last][line.min(2)];
            (20 + self.wide(20), place)
        } else {
            (28, self.panel_rows(panel, scale).1[line.min(3)])
        };
        let room = panel.width - 2 * x * scale;
        Rect::new(
            panel.x + (x * scale) as i32,
            panel.y + y as i32 * s,
            room,
            self.text_height(self.lines()[line.min(3)], room, scale),
        )
    }
    /// Place of the notice in `panel`.
    pub(crate) fn notice_bounds(&self, panel: Rect, scale: u32) -> Rect {
        let s = scale as i32;
        let form = self.sign_in_form();
        let size = if form { Size::Body } else { Size::Small };
        let (x, y) = if form {
            let y = 210 + self.form_rows(scale)[3];
            (20 + self.wide(20), (y * scale) as i32)
        } else {
            let up = 22 * s + (self.taller(size, scale) * scale) as i32;
            (28, panel.height as i32 - up)
        };
        let room = panel.width - 2 * x * scale;
        let height = if form {
            self.text_height(self.notice(), room, scale)
        } else {
            self.font(size, Weight::Regular, scale).height()
        };
        Rect::new(panel.x + (x * scale) as i32, panel.y + y, room, height)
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
        core::str::from_utf8(&self.clock[..5]).unwrap_or("--:--")
    }
    /// The clock of the desktop, with the name of the zone when that is UTC.
    pub fn named_clock(&self) -> &str {
        if self.clock_utc {
            core::str::from_utf8(&self.clock).unwrap_or("--:--")
        } else {
            self.clock()
        }
    }
    pub fn date(&self) -> &str {
        core::str::from_utf8(&self.date).unwrap_or("")
    }
    pub(crate) fn orbit_date(&self) -> &str {
        self.orbit_date.as_str()
    }
    /// The display-only time of the chosen zone, from the qualified RTC reading. Never used
    /// for authentication freshness, certificate validity or rate limiting.
    pub fn set_clock(&mut self, unix: Option<i64>) -> bool {
        let zone = self.settings.region.clock_zone();
        let utc = unix.filter(|t| (0..=253_402_300_799).contains(t));
        let unix = utc
            .map(|t| t + zone.offset(t))
            .filter(|t| (0..=253_402_300_799).contains(t));
        let mut text = *b"--:-- UTC";
        if let Some(time) = unix.filter(|t| *t >= 0) {
            let minutes = (time / 60) % 1440;
            let hour = (minutes / 60) as u8;
            let minute = (minutes % 60) as u8;
            text[..5].copy_from_slice(&[
                b'0' + hour / 10,
                b'0' + hour % 10,
                b':',
                b'0' + minute / 10,
                b'0' + minute % 10,
            ]);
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
                write_date(
                    &mut self.orbit_date,
                    UI.date_short(),
                    word_at(UI.short_weekdays(), weekday),
                    day,
                    word_at(UI.short_months(), (month - 1) as usize),
                );
                self.lock_date.clear();
                write_date(
                    &mut self.lock_date,
                    UI.date_long(),
                    word_at(UI.long_weekdays(), weekday),
                    day,
                    word_at(UI.long_months(), (month - 1) as usize),
                );
            }
        } else {
            self.lock_date.clear();
            self.orbit_date.clear();
        }
        let named = unix.is_some() && zone == settings::Zone::Utc;
        let changed = (self.clock, self.clock_utc) != (text, named)
            || self.date != date
            || self.clock_valid != unix.is_some();
        self.clock = text;
        self.clock_utc = named;
        self.clock_valid = unix.is_some();
        self.date = date;
        self.unix = utc;
        changed
    }
    pub fn open(&mut self, page: Page) {
        self.text_click = None;
        let page = if self.installer.is_some() {
            Page::Installer
        } else if self.broker.recovery_copy() {
            Page::Auth
        } else {
            self.reset.page().unwrap_or(page)
        };
        let resets = self.reset != Reset::Off;
        // A covered screen shows first use only while the machine has no account.
        let refused = onboarding(page)
            && !resets
            && !self.setup_preview
            && (!self.enrolment.available()
                || self.local_account().is_some()
                || self.held && !self.no_account());
        let page = match page {
            _ if refused || recovery(page) && self.recovery == Recovery::None && !resets => {
                Page::Users
            }
            // These pages cover the whole session.
            Page::Lock | Page::Users | Page::Auth | Page::Unlocking | Page::Installer => page,
            page if onboarding(page) => page,
            _ if self.held => Page::Lock,
            page => page,
        };
        // After the flow ended only a restart helps, so its page stays.
        let page = match page {
            Page::Lock | Page::Users if self.flow.phase() == Phase::Unavailable => Page::Auth,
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
            self.settings.leave_quick(
                matches!(
                    page,
                    Page::Lock | Page::Users | Page::Auth | Page::Unlocking | Page::Installer
                ) || onboarding(page),
            );
            self.settings.undo = None;
            self.settings.changed = None;
            self.settings.reset = None;
            self.before_edit = None;
            if let Some(Choice::Restore { previous, .. }) = &mut self.wanted {
                *previous = None;
            }
        }
        // A second Enter after refusal must not activate the guest row.
        if !refused || self.page != Page::Users {
            self.focus = 0;
        }
        self.desktop_focus = None;
        let from = core::mem::replace(&mut self.page, page);
        if page == Page::Settings {
            self.settings.set_focus_visible(true);
            self.settings.show_start();
        }
        self.cancel_pointer();
        self.keyboard = None;
        self.app_modifiers = Default::default();
        self.upper = false;
        self.revealed = false;
        self.forgot = Forgot::No;
        if self.ended() {
            // Nothing may press Restart by accident; see `show_failure`.
            self.focus = 3;
        }
        if refused {
            self.notice.set(UI.setup_unavailable());
        } else if self.flow.phase() == Phase::Unavailable
            && matches!(page, Page::Users | Page::Auth)
        {
            // No account can be chosen any more, so the reason stays visible.
            self.notice.set(UI.sign_in_unavailable());
        } else {
            self.notice.clear();
        }
        // The wait belongs to the account and outlives leaving the page.
        self.countdown = page == Page::Auth && self.flow.retry_policy().is_some();
        if self.countdown {
            self.refresh_countdown();
        }
        self.clear_query();
        if page == Page::Users && !refused && !self.ended() {
            self.read_accounts(from == Page::Lock);
        }
    }

    fn clear_query(&mut self) {
        self.reviewing_blank = None;
        self.query.fill(0);
        self.query_len = 0;
        self.caret = 0;
    }
    pub(crate) fn app_stop_refused(&mut self) {
        if let Some(installer) = &mut self.installer {
            return installer.restart_refused();
        }
        // Escape on the session page uncovers the desktop.
        if !self.stops_here() {
            self.open(Page::Session);
        }
        self.stop_said = self.now_ms;
        self.asks = self.stops_here();
        self.notice.set(if self.stops_here() && !self.ended() {
            UI.app_stop_locked()
        } else {
            UI.app_stop_timeout()
        });
    }
    fn warns(&self) -> bool {
        (self.page == Page::Session || self.stops_here())
            && self.notice.as_str() == UI.storage_unconfirmed()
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
            2 => Some(UI.storage_unconfirmed()),
            _ => Some(UI.storage_busy()),
        };
        if let Some(text) = refusal {
            // On these pages the focus stays on the action that the user chose.
            if self.page != Page::Session && !self.stops_here() {
                self.open(Page::Session);
            }
            self.stop_said = self.now_ms;
            self.notice.set(text);
            return false;
        }
        if (self.page == Page::Session || self.stops_here()) && self.stop_notice() {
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
        if self.reset == Reset::Storing {
            // Only the answer tells which password counts, and no secret is on the screen.
            return;
        }
        if self.reset != Reset::Off && self.reset != Reset::Done {
            self.reset = Reset::Key;
            self.recovery_copy.iter_mut().for_each(TextBuf::clear);
        }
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
            // Start with Files. Calculator stays in Orbit and the switcher.
            if self.last_open.is_none() && !self.hidden[0] && self.run[..2] == [Run::Running; 2] {
                self.hidden[1] = true;
            }
        } else if !self.broker.guest_allowed() || self.flow.activate_guest().is_err() {
            self.open(Page::Lock);
            return false;
        }
        // The other apps lie behind Files, where nobody sees them or opened them.
        let first = !core::mem::replace(&mut self.started, true) && !self.hidden[0];
        if first && (self.local_account().is_some() || TRY) {
            for index in 1..self.app_count {
                let behind = index >= 2 && self.run[index] == Run::Running;
                self.hidden[index] |= behind;
                self.unopened[index] = self.hidden[index] && !self.closed[index];
            }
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
        match result {
            Ok(()) => {
                if self.page != Page::Unlocking {
                    self.open(Page::Unlocking);
                }
                true
            }
            Err(FlowError::StaleReply) => false,
            Err(error) => {
                if self.page == Page::Unlocking {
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
        let warned = self.offers_more_time();
        let result = self.flow.advance_time(now_ms);
        // A timeout consumes the new instant. A backwards tick does not.
        if result != Err(FlowError::InvalidTime) {
            self.now_ms = now_ms;
        }
        if let Err(error) = result {
            if self.reset == Reset::Storing {
                // The failure would withdraw the request, and its answer would never come.
                return false;
            }
            if self.page == Page::Unlocking {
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
        let resets = matches!(self.reset, Reset::Checking | Reset::Password);
        if resets && self.now_ms >= self.reset_until {
            self.enrolment.abandon();
            self.reset_again(UI.sign_in_timeout());
            return true;
        }
        if self.recovery != Recovery::None && self.now_ms >= self.recovery_until {
            return self.enrolment_failed(EnrolFailure::Rejected);
        }
        // Called every turn, but the text changes once a second.
        let before = (self.notice.bytes, self.notice.len);
        if self.keyboard.is_some() {
            self.board_at = Some(self.now_ms);
        }
        if self.recovery == Recovery::Checking {
            self.say_saving();
        }
        if self.reset == Reset::Storing && !self.stop_notice() {
            self.say_waiting(self.now_ms.saturating_sub(self.reset_until));
        }
        if self.reset == Reset::Key {
            self.count_reset();
        }
        // A person who asked for a stop reads the answer first.
        let reading = self.stop_notice()
            && self.now_ms.saturating_sub(self.stop_said) < STOP_NOTICE_MS
            && self.flow.retry_policy().is_some();
        if self.countdown && !reading {
            self.refresh_countdown();
        }
        warned != self.offers_more_time() || before != (self.notice.bytes, self.notice.len)
    }
    fn submit(&mut self) {
        self.revealed = false;
        match self.flow.submit_at(&mut self.broker, self.now_ms) {
            Ok(_) => self.notice.set(UI.checking()),
            Err(error) => self.show_failure(error),
        }
    }
    fn show_failure(&mut self, error: FlowError) {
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
                AuthFailure::TemporarilyLocked(_)
                    | AuthFailure::Denied
                    | AuthFailure::TimedOut
                    | AuthFailure::HardwareUnavailable
                    | AuthFailure::ChipLocked(_)
                    | AuthFailure::DriveUnavailable
                    | AuthFailure::RandomUnavailable
            )
        ) && self.page == Page::Auth
        {
            self.focus = 0;
        }
        let mut told = TextBuf::new();
        let text = match error {
            FlowError::Auth(AuthFailure::TemporarilyLocked(_)) => {
                self.countdown = true;
                return self.refresh_countdown();
            }
            FlowError::Auth(AuthFailure::Denied) => UI.wrong_password(),
            FlowError::Auth(AuthFailure::TimedOut) => UI.sign_in_timeout(),
            FlowError::Auth(AuthFailure::Cancelled) => "",
            FlowError::Auth(AuthFailure::HardwareUnavailable) => UI.sign_in_no_chip(),
            FlowError::Auth(AuthFailure::HardwareRemoved) => UI.sign_in_chip_removed(),
            FlowError::Auth(AuthFailure::ChipLocked(minutes)) => chip_locked(minutes, &mut told),
            FlowError::Auth(AuthFailure::StartChanged) => UI.sign_in_start_changed(),
            FlowError::Auth(AuthFailure::RecordsDamaged) => UI.sign_in_damaged(),
            FlowError::Auth(AuthFailure::RecordsNewer) => UI.sign_in_newer(),
            FlowError::Auth(AuthFailure::DriveUnavailable) => UI.drive_silent(),
            FlowError::Auth(AuthFailure::RandomUnavailable) => UI.no_random(),
            // A flow that ended accepts no new attempt, so it must not ask for one.
            FlowError::Auth(AuthFailure::ServiceFailure | AuthFailure::InvalidReply)
                if self.flow.phase() != Phase::Unavailable =>
            {
                UI.sign_in_failed()
            }
            FlowError::EmptyPassword => UI.enter_password(),
            FlowError::WrongPhase | FlowError::StaleReply => return,
            _ => UI.sign_in_unavailable(),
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
    fn say_retry(&mut self, until: u64) {
        let seconds = until.saturating_sub(self.now_ms).div_ceil(1000);
        self.notice.clear();
        let _ = write!(
            self.notice,
            "{}{seconds}{}",
            UI.retry_prefix(),
            UI.retry_suffix()
        );
    }
    fn refresh_countdown(&mut self) {
        self.notice.clear();
        match self.flow.retry_policy() {
            Some(policy) => self.say_retry(policy.retry_at_ms()),
            None => {
                self.countdown = false;
                if self.page == Page::Auth {
                    self.notice.set(UI.sign_in_ready());
                }
            }
        }
    }
    fn next(&mut self) {
        match self.page {
            Page::Welcome => self.open(Page::Language),
            Page::Language => self.open(Page::ProfileName),
            Page::ProfileName if self.name.as_str().trim().is_empty() => {
                self.notice.set(UI.enter_profile_name())
            }
            Page::ProfileName => self.open(Page::Password),
            Page::Password if self.reset == Reset::Storing => {}
            Page::Password if self.secret.len == 0 => self.notice.set(UI.set_password()),
            Page::Password
                if self.secret.as_bytes() != self.confirm.as_bytes()
                    || !PASSWORD_BYTES.contains(&self.secret.len) =>
            {
                if self.secret.as_bytes() != self.confirm.as_bytes() {
                    // Only the repeat goes: nobody can see which letter of it is wrong.
                    self.notice.set(UI.password_mismatch());
                    self.focus = 1;
                } else {
                    // Two equal fields that stay would both take what is typed next after the
                    // old text, and agree on a password that nobody meant.
                    self.notice.set(UI.password_length());
                    self.secret.clear();
                    self.focus = 0;
                }
                self.confirm.clear();
            }
            Page::Password if self.reset != Reset::Off => self.send_new_password(),
            Page::Password => self.open(Page::Storage),
            Page::Storage => {
                self.open(Page::Summary);
                self.summary.set(UI.profile_prefix());
                let _ = self.summary.write_str(self.name.as_str().trim());
            }
            Page::RecoveryKey if self.enabled(0) => self.open(Page::RecoveryCopy),
            Page::RecoveryCopy if self.reset == Reset::Key => self.send_key(),
            Page::RecoveryCopy if self.enabled(GROUPS) => self.send_copy(),
            _ => {}
        }
    }
    fn back(&mut self) {
        if self.reset != Reset::Off {
            if self.reset == Reset::Password {
                self.enrolment.abandon();
                self.reset_again("");
            }
            return;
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
            self.say_saving();
        }
    }
    /// What the person reads while the service compares the copy and saves the account.
    fn say_saving(&mut self) {
        self.say_waiting(SAVE_MS.saturating_sub(self.recovery_until.saturating_sub(self.now_ms)));
    }
    fn say_waiting(&mut self, waited: u64) {
        self.notice.set(if waited < 1_000 {
            UI.checking()
        } else if waited < SLOW_SAVE_MS {
            UI.fs_saving()
        } else {
            UI.setup_slow()
        });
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
                // The service starts its clock at ENROL, before the key arrives.
                self.copy_until = self.now_ms.saturating_add(COPY_MS);
                self.extensions = 0;
                self.recovery_until = self.now_ms.saturating_add(ENROL_MS);
                // This also erases the password here.
                self.open(Page::RecoveryKey);
                self.notice.set(UI.recovery_making());
            }
            Err(failure) => {
                self.enrolment_failed(failure);
            }
        }
    }
    /// The groups as one key, or `None` after a word about the first one that is too short.
    fn typed_key(&mut self) -> Option<TextBuf<{ GROUPS * 4 }>> {
        if let Some(short) = self.recovery_copy.iter().position(|group| group.len < 4) {
            self.wrong_group(short);
            return None;
        }
        let mut copy = TextBuf::new();
        for group in &self.recovery_copy {
            let _ = copy.write_str(group.as_str());
        }
        Some(copy)
    }
    fn send_key(&mut self) {
        if let Some((_, counts)) = &mut self.reset_wait {
            *counts = self.now_ms;
            return self.count_reset();
        }
        let Some(key) = self.typed_key() else { return };
        self.keyboard = None;
        self.notice.set(UI.checking());
        if self.listing != Listing::Read {
            if !matches!(self.listing, Listing::Reading { .. }) {
                self.read_accounts(false);
            }
            self.reset = Reset::Listing;
            return;
        }
        // shortcut: the first account; ask which one when a computer can have more.
        let account = self.profiles().next().map(|profile| profile.id);
        match self.enrolment.check_key(account, key.as_bytes()) {
            Ok(()) => {
                self.reset = Reset::Checking;
                self.reset_until = self.now_ms.saturating_add(ENROL_MS);
            }
            Err(failure) => self.reset_refused(failure, None),
        }
    }
    fn send_new_password(&mut self) {
        match self.enrolment.renew(self.secret.as_bytes()) {
            Ok(()) => {
                self.reset = Reset::Storing;
                // From here on this is when the wait began. It has no end of its own.
                self.reset_until = self.now_ms;
                // This also erases the password here.
                self.open(Page::Password);
                self.notice.set(UI.checking());
            }
            Err(failure) => self.reset_refused(failure, None),
        }
    }
    /// Back to the typed key. A new password needs the key again.
    fn reset_again(&mut self, notice: &str) {
        self.reset = Reset::Key;
        if self.page != Page::RecoveryCopy {
            self.open(Page::RecoveryCopy);
        }
        self.notice.set(notice);
    }
    fn reset_refused(&mut self, failure: EnrolFailure, retry: Option<crate::session::RetryPolicy>) {
        let mut told = TextBuf::new();
        self.reset_again(match failure {
            EnrolFailure::Typo => UI.reset_typo(),
            EnrolFailure::WrongKey | EnrolFailure::Throttled => UI.reset_wrong(),
            // The page itself says it, until a new password counts.
            EnrolFailure::Unknown => "",
            EnrolFailure::Damaged => UI.sign_in_damaged(),
            EnrolFailure::NoChip => UI.sign_in_chip_removed(),
            EnrolFailure::ChipSilent => UI.sign_in_no_chip(),
            EnrolFailure::ChipLocked(minutes) => chip_locked(minutes, &mut told),
            EnrolFailure::StartChanged => UI.sign_in_start_changed(),
            EnrolFailure::DriveUnavailable => UI.drive_silent(),
            EnrolFailure::RandomUnavailable => UI.no_random(),
            EnrolFailure::Newer => UI.sign_in_newer(),
            EnrolFailure::Unavailable => UI.sign_in_unavailable(),
            EnrolFailure::Rejected
            | EnrolFailure::Group(_)
            | EnrolFailure::TrialStart
            | EnrolFailure::RestartFirst => UI.reset_failed(),
        });
        self.reset_unknown |= failure == EnrolFailure::Unknown;
        self.focus = 0;
        self.reset_wait = retry.map(|retry| {
            let read = if failure == EnrolFailure::Throttled {
                0
            } else {
                WRONG_KEY_MS
            };
            (retry.retry_at_ms(), self.now_ms.saturating_add(read))
        });
        self.count_reset();
    }
    /// The wait before the next recovery key.
    fn count_reset(&mut self) {
        let Some((until, counts)) = self.reset_wait else {
            return;
        };
        if self.now_ms >= until {
            self.reset_wait = None;
            if self.now_ms >= counts {
                self.notice.set(UI.sign_in_ready());
            }
        } else if self.now_ms >= counts {
            self.say_retry(until);
        }
    }
    fn send_copy(&mut self) {
        let Some(copy) = self.typed_key() else { return };
        match self.enrolment.confirm(copy.as_bytes()) {
            Ok(()) => {
                self.keyboard = None;
                self.recovery = Recovery::Checking;
                self.recovery_until = self.now_ms.saturating_add(SAVE_MS);
                self.say_saving();
            }
            Err(failure) => {
                self.enrolment_failed(failure);
            }
        }
    }
    fn offers_more_time(&self) -> bool {
        self.recovery == Recovery::Shown
            && self.extensions < 10
            && self.now_ms < self.copy_until
            && self.copy_until - self.now_ms <= 60_000
    }

    fn extend_copy(&mut self) {
        if !self.offers_more_time() {
            return;
        }
        if self.enrolment.extend().is_ok() {
            // The temporary button leaves the tab order while the request runs.
            if self.field(self.focus).is_none() {
                self.focus = 0;
            }
            self.recovery = Recovery::Extending;
            self.notice.set(UI.checking());
        } else {
            self.notice.set(UI.recovery_retry());
        }
    }

    fn wrong_group(&mut self, index: usize) {
        self.focus = index;
        self.wrong_copy = Some(index);
        self.notice.clear();
        let _ = write!(
            self.notice,
            "{}{}{}",
            UI.recovery_wrong_prefix(),
            index + 1,
            UI.recovery_wrong_suffix()
        );
    }
    /// Deliver the trusted adapter's extension count and absolute deadline in
    /// milliseconds, or a refusal. Ignore replies after leaving the request.
    pub fn extension_reply(&mut self, answer: Option<(u8, u64)>) -> bool {
        if self.recovery != Recovery::Extending {
            return false;
        }
        if self.now_ms >= self.copy_until {
            return self.enrolment_failed(EnrolFailure::Rejected);
        }
        if let Some((count, until)) = answer {
            // Only the first deadline can differ by the time ENROL spent in transit.
            let expected = self.copy_until.saturating_add(COPY_MS);
            let latest = if count == 1 {
                expected.saturating_add(ENROL_MS)
            } else {
                expected
            };
            if count != self.extensions + 1 || count > 10 || !(expected..=latest).contains(&until) {
                return self.enrolment_failed(EnrolFailure::Rejected);
            }
            self.extensions = count;
            self.copy_until = until;
            self.recovery_until = until;
        }
        self.recovery = Recovery::Shown;
        if let Some(group) = self.wrong_copy {
            self.wrong_group(group);
        } else {
            self.notice.set(if answer.is_some() {
                UI.recovery_extended()
            } else {
                UI.recovery_retry()
            });
        }
        true
    }

    /// Delivers an answer of the trusted enrolment adapter. Returns whether the
    /// shell changed; an answer that nobody waits for is ignored.
    pub fn enrolment_reply(&mut self, reply: EnrolReply<'_>) -> bool {
        match (self.recovery, reply) {
            (_, EnrolReply::KeyRight) if self.reset == Reset::Checking => {
                self.reset = Reset::Password;
                // The service began to count before its answer came.
                self.reset_until = (self.reset_until - ENROL_MS).saturating_add(COPY_MS);
                // This also erases the key here.
                self.open(Page::Password);
                true
            }
            (_, EnrolReply::Renewed) if self.reset == Reset::Storing => {
                self.reset = Reset::Done;
                self.reset_unknown = false;
                self.open(Page::Auth);
                true
            }
            (_, EnrolReply::Refused(failure, retry)) if self.reset != Reset::Off => {
                self.reset_refused(failure, retry);
                true
            }
            (_, EnrolReply::Failed(failure)) if self.reset != Reset::Off => {
                self.reset_refused(failure, None);
                true
            }
            (_, EnrolReply::KeyRight | EnrolReply::Renewed | EnrolReply::Refused(..)) => false,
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
                self.recovery_until = self.copy_until;
                self.recovery_key.set(key);
                self.notice.clear();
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
                self.notice.set(UI.profile_created());
                true
            }
            (Recovery::Checking, EnrolReply::Failed(EnrolFailure::Group(group @ 1..=8))) => {
                self.recovery = Recovery::Shown;
                self.recovery_until = self.copy_until;
                if self.page != Page::RecoveryCopy {
                    self.open(Page::RecoveryCopy);
                }
                self.wrong_group(usize::from(group) - 1);
                true
            }
            (Recovery::None, _)
            | (_, EnrolReply::Key(_) | EnrolReply::Created(_))
            | (Recovery::Shown, EnrolReply::Failed(EnrolFailure::Group(_))) => false,
            (_, EnrolReply::Failed(failure)) => self.enrolment_failed(failure),
        }
    }
    fn enrolment_failed(&mut self, failure: EnrolFailure) -> bool {
        let saving = self.recovery == Recovery::Checking;
        // This also erases the password that was not sent.
        if recovery(self.page) || self.page == Page::Summary {
            self.open(Page::Users);
        }
        let mut told = TextBuf::new();
        self.notice.set(match failure {
            EnrolFailure::Unavailable => UI.setup_unavailable(),
            // The service has these reasons only before it saves.
            EnrolFailure::TrialStart => UI.setup_after_restart(),
            EnrolFailure::RestartFirst => UI.setup_restart_first(),
            EnrolFailure::NoChip => UI.sign_in_chip_removed(),
            EnrolFailure::ChipSilent => UI.sign_in_no_chip(),
            EnrolFailure::StartChanged => UI.sign_in_start_changed(),
            EnrolFailure::ChipLocked(minutes) => chip_locked(minutes, &mut told),
            // A save without an answer can still land: the list that is read now decides.
            _ if saving && self.listing != Listing::Read => UI.setup_unknown(),
            EnrolFailure::DriveUnavailable => UI.drive_silent(),
            EnrolFailure::RandomUnavailable => UI.no_random(),
            EnrolFailure::Newer => UI.sign_in_newer(),
            _ => UI.setup_failed(),
        });
        true
    }
    /// Whether the person needs time to copy the recovery key.
    pub(crate) fn copies_recovery_key(&self) -> bool {
        self.recovery != Recovery::None
            || !matches!(self.reset, Reset::Off | Reset::Key | Reset::Done)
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
                self.notice.set(UI.checking());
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
            self.notice.set(UI.accounts_unread());
        }
        if self.reset == Reset::Listing {
            self.reset_again(UI.accounts_unread());
        }
    }
    /// Delivers that the list could not be read, and why.
    pub fn accounts_unknown(&mut self, why: Unread) -> bool {
        let asked = self.page == Page::Users || self.reset == Reset::Listing;
        let changed = self.accounts_reply(None);
        if changed && asked {
            self.notice.set(match why {
                Unread::Unknown => UI.accounts_unread(),
                Unread::Drive => UI.drive_silent(),
                Unread::Damaged => UI.sign_in_damaged(),
                Unread::Newer => UI.sign_in_newer(),
            });
        }
        changed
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
        if self.page == Page::Users && self.notice.as_str() == UI.checking() {
            self.notice.clear();
        } else if self.page == Page::Users && self.notice.as_str() == UI.setup_unknown() {
            // The disk was read, so now it is known.
            if list.is_empty() {
                self.notice.set(UI.setup_failed());
            } else {
                self.notice.clear();
            }
        }
        for account in list {
            if let Some(policy) = account.retry {
                let _ = self.flow.remember_retry(account.id, policy);
            }
        }
        self.accounts = core::array::from_fn(|i| list.get(i).map(|a| Profile::new(a.id, a.name)));
        if self.reset == Reset::Listing {
            self.reset = Reset::Key;
            self.send_key();
        }
        if self.page == Page::Users && list.is_empty() {
            if !self.enrolment.available() {
                self.notice.set(UI.setup_unavailable());
            } else if first_use {
                self.open(Page::Welcome);
            }
        }
        true
    }
    pub(crate) fn entry_page(&self) -> bool {
        matches!(self.page, Page::Lock | Page::Users | Page::Auth)
    }
    /// The computer can stop from this page, and the page stays in front meanwhile.
    pub(crate) fn stops_here(&self) -> bool {
        self.entry_page() || self.reset != Reset::Off
    }
    /// A lock after some time without input would change nothing on this page. It would
    /// come again in every turn, and the page would take no input.
    pub(crate) fn lock_hides_nothing(&self) -> bool {
        self.ended()
            || self.reset == Reset::Key
                && self
                    .recovery_copy
                    .iter()
                    .all(|group| group.as_str().is_empty())
    }
    /// Nobody, or somebody else, may be there after this page.
    pub(crate) fn signs_in(&self) -> bool {
        self.entry_page() || self.page == Page::Unlocking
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

    pub(crate) fn font(&self, size: Size, weight: Weight, scale: u32) -> Font {
        Font::new(size, weight, scale == 2).percent(self.text_percent())
    }
    /// A width that holds the same text at the chosen size.
    pub(crate) fn wide(&self, length: u32) -> u32 {
        length * u32::from(self.text_percent().clamp(100, 200)) / 100
    }
    /// How much higher one line is than at 100 percent.
    pub(crate) fn taller(&self, size: Size, scale: u32) -> u32 {
        let font = |percent| {
            let font = Font::new(size, Weight::Regular, scale == 2).percent(percent);
            settings::line_height(font, scale)
        };
        font(self.text_percent()) - font(100)
    }
    pub(crate) fn row(&self, scale: u32) -> u32 {
        settings::row_height(self.font(Size::Body, Weight::Regular, scale), scale).max(44)
    }
    /// The lines of a text above the controls; one line, as drawn, at 100 percent.
    /// Only the pages of the recovery copy, of a forgotten password and of a new recovery key have more to say. A
    /// change of page repaints the panel alone, so a longer line would lose its end.
    fn wrapped<'a>(&self, text: &'a str, room: u32, scale: u32) -> impl Iterator<Item = &'a str> {
        let font = self.font(Size::Body, Weight::Regular, scale);
        let one_line = !self.broker.recovery_copy()
            && self.forgot == Forgot::No
            && self.page != Page::RecoveryKey;
        let room = if self.text_percent() <= 100 && one_line {
            u32::MAX / 64
        } else {
            room
        };
        settings::wrap(text, font, room)
    }
    fn text_step(&self, font: Font, scale: u32) -> u32 {
        if self.text_percent() > 100
            && matches!(
                self.page,
                Page::Question | Page::Capability | Page::RecoveryKey
            )
        {
            font.em() + 4 * scale
        } else {
            settings::line_height(font, scale) * scale
        }
    }

    /// Physical height of a text above the controls.
    fn text_height(&self, text: &str, room: u32, scale: u32) -> u32 {
        let font = self.font(Size::Body, Weight::Regular, scale);
        let more = self.wrapped(text, room, scale).count().max(1) as u32 - 1;
        font.height() + more * self.text_step(font, scale)
    }
    /// The sign-in form: how far the label, the field, the second line, the notice,
    /// the button and the last row move down.
    fn form_rows(&self, scale: u32) -> [u32; 6] {
        let line = self.taller(Size::Body, scale);
        let label = self.taller(Size::Small, scale);
        let field = label + line;
        if line == 0 {
            return [0; 6];
        }
        // The smallest screen has 244 logical pixels above the keyboard.
        // Leave room between the field and Unlock for Caps Lock and two notice lines.
        let button = field + 24;
        [
            label,
            field,
            field,
            field.saturating_sub(10),
            button,
            button + self.row(scale) - 44,
        ]
    }
    /// Where the detail and each line begin, and how far the controls move down.
    fn text_rows(&self, panel_width: u32, scale: u32) -> (u32, [u32; 4], u32) {
        let entry = self.entry_page();
        let room = panel_width.saturating_sub(if entry { 24 } else { 56 } * scale);
        let line = settings::line_height(self.font(Size::Body, Weight::Regular, scale), scale);
        let usual = line - self.taller(Size::Body, scale);
        let more =
            |text| (self.wrapped(text, room, scale).count() as u32 * line).max(usual) - usual;
        let mut down = self.taller(Size::Title, scale);
        let detail = if entry { 62 } else { 76 } + down;
        down += more(self.detail());
        let lines = self.lines();
        let lines = core::array::from_fn(|n| {
            let top = 120 + 34 * n as u32 + down;
            down += more(lines[n]);
            if self.text_percent() > 100 && !lines[n].is_empty() {
                // Half of the space between the lines.
                down = down.saturating_sub(7);
            }
            top
        });
        (detail, lines, down)
    }

    fn compact_request(&self, panel: Rect, scale: u32, down: u32) -> bool {
        let last = match self.page {
            Page::Question => 288,
            Page::Capability => 352,
            // Its two buttons can stand side by side.
            Page::RecoveryKey => 266,
            _ => return false,
        };
        self.text_percent() > 100
            && panel.y + ((last + down + self.row(scale) + 4) * scale) as i32
                > self.notice_bounds(panel, scale).y
    }

    fn panel_rows(&self, panel: Rect, scale: u32) -> (u32, [u32; 4], u32) {
        let rows = self.text_rows(panel.width, scale);
        if !self.compact_request(panel, scale, rows.2) {
            return rows;
        }
        // Keep the entire request above both actions, including wrapped names.
        let detail = 4 + self
            .font(Size::Title, Weight::Regular, scale)
            .height()
            .div_ceil(scale);
        let step = self
            .text_step(self.font(Size::Body, Weight::Regular, scale), scale)
            .div_ceil(scale);
        let height =
            |text| self.wrapped(text, panel.width - 56 * scale, scale).count() as u32 * step;
        let mut y = detail + height(self.detail()) + 4;
        let lines = self.lines().map(|text| {
            let at = y;
            y += height(text);
            at
        });
        (detail, lines, rows.2)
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
            let entry_width = (self.wide(544) * scale).min(width - x as u32);
            if self.page != Page::Lock {
                // Keep the entire decision and the refusal text inside the cover
                // even at the minimum 500 logical pixels of height.
                let panel_height = match self.page {
                    Page::Users => self.users_back_y() as u32 + 72,
                    // The long text leaves less room for a notice below the buttons.
                    Page::Auth if self.broker.recovery_copy() => 304 - self.long_text_up(),
                    Page::Auth if self.forgot != Forgot::No => 312 - self.long_text_up(),
                    Page::Auth if self.ended() => 376,
                    Page::Auth if self.flow.selected_account() == Some(Account::VmGuest) => 304,
                    // The portrait stays in view on the lowest screen.
                    Page::Auth if self.offers_recovery() => 420,
                    Page::Auth if self.sign_in_form() => 376,
                    // Without the two ways that do not exist yet, see `controls`.
                    _ if self.text_percent() > 100 && h < 600 => 296,
                    _ => 408,
                } + if self.sign_in_form() {
                    self.form_rows(scale)[5]
                } else {
                    self.text_rows(entry_width, scale).2
                };
                let panel_height = panel_height * scale;
                let mut y = (height.saturating_sub(panel_height) / 2) as i32;
                if self.text_percent() > 100 {
                    // Clear of Restart and Shut down as long as there is room.
                    let bottom = (height - 92 * scale) as i32;
                    // As with the keyboard, the portrait can move behind the bar.
                    y = y.min(bottom - panel_height as i32);
                    if !self.sign_in_form() {
                        y = y.max(52 * scale as i32);
                    }
                }
                if let Some(board) = self.keyboard(width, height, scale) {
                    // The button of the form stays 8 above the board. On a low
                    // screen the portrait goes behind the band at the top.
                    let form = 316 + self.form_rows(scale)[4];
                    y = y.min(board.bounds().y - (form * scale) as i32);
                }
                return Rect::new(x, y, entry_width, panel_height);
            }
            // Leave room for enlarged dates and a second line for the zone.
            let extra = self.taller(Size::Title, scale)
                + if self.text_percent() > 100 && entry_width < self.wide(544) * scale {
                    settings::line_height(self.font(Size::Small, Weight::Regular, scale), scale)
                } else {
                    0
                };
            let block = extra * scale
                + Self::lock_font(width, height, scale).height()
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
        let w = (width / scale).saturating_sub(48).min(self.wide(limit));
        let preferred_height = match self.page {
            Page::Settings => 368,
            Page::Unlocking | Page::Welcome => 320,
            Page::ProfileName => 352,
            Page::Language | Page::Storage => 384,
            Page::Password | Page::RecoveryCopy => 360,
            Page::RecoveryKey => 394,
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
        } + match self.page {
            Page::Search => self.taller(Size::Title, scale) + 6 * (self.row(scale) - 44),
            _ => self.text_rows(w * scale, scale).2,
        };
        let height = self
            .keyboard(width, height, scale)
            .map_or(height, |board| board.bounds().y as u32);
        if setup_field_page(self.page) && self.keyboard.is_some() {
            // Use the area between the top bar and the keyboard, even at 800 × 500.
            let h = (height / scale - 44).min(preferred_height);
            return Rect::new(
                ((width / scale - w) / 2 * scale) as i32,
                ((44 * scale + height - h * scale) / 2) as i32,
                w * scale,
                h * scale,
            );
        }
        // Larger letters use the whole room under the bar at the top.
        let large = self.text_percent() > 100;
        let margin = match self.keyboard {
            _ if large => 60,
            Some(_) => 96,
            None => 112,
        };
        let h = (height / scale)
            .saturating_sub(margin)
            .min(preferred_height);
        Rect::new(
            ((width / scale - w) / 2 * scale) as i32,
            (if large {
                52 + (height / scale).saturating_sub(60 + h) / 2
            } else {
                (height / scale - h) / 2
            } * scale) as i32,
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
    fn menu_divider(&self, p: Rect, scale: u32) -> Option<u32> {
        (p.width >= self.wide(800) * scale).then_some(self.wide(520) * scale)
    }

    pub(crate) fn menu_detail_bounds(&self, panel: Rect, scale: u32) -> Rect {
        let column = self.menu_divider(panel, scale).unwrap_or(panel.width);
        let room = column.saturating_sub(48 * scale);
        let top = 79 + self.taller(Size::Title, scale);
        Rect::new(
            panel.x + 24 * scale as i32,
            panel.y + (top * scale) as i32,
            room,
            self.text_height(self.detail(), room, scale),
        )
    }

    /// What to say about an app that does not run.
    pub(crate) fn run_status(&self, index: usize) -> Option<&'static str> {
        match self.run[index] {
            Run::Running => None,
            Run::Ended if self.closed[index] => Some(UI.closed()),
            Run::Ended => Some(UI.app_stopped()),
            Run::Starting => Some(UI.app_starting()),
            Run::NotStarted => Some(UI.app_not_started()),
            Run::TooOften => Some(UI.app_too_often()),
            Run::NoRoom => Some(UI.app_no_room()),
        }
    }
    pub(crate) fn set_run(&mut self, index: usize, run: Run) {
        if self.page == Page::Desktop && self.run[index] != run {
            let card = Some(desktop::WINDOW + index as u8);
            if self.pressed == card {
                self.pressed = None;
            }
            if self.desktop_focus == card {
                self.desktop_focus = None;
            }
        }
        // A press to reveal Files must not start another process on release.
        if index == 0 && self.run[0] != run && self.page == Page::Desktop {
            if self.pressed == Some(desktop::FILES) {
                self.pressed = None;
            }
            if self.desktop_focus == Some(desktop::FILES) {
                self.desktop_focus = None;
            }
        }
        self.run[index] = run;
        if matches!(self.page, Page::Launcher | Page::Search) {
            if let Some(status) = self.run_status(index) {
                self.set_settings_notice(status);
            } else if self.notice.as_str() == UI.app_starting() {
                self.set_settings_notice("");
            }
        }
    }
    fn window_status(&self, index: usize) -> &'static str {
        if let Some(status) = self.run_status(index) {
            status
        } else if self.closed[index] {
            UI.closed()
        } else if self.minimized(index) {
            UI.minimized()
        } else {
            UI.switch_open()
        }
    }

    fn compact_setup(&self, panel: Rect, scale: u32, down: u32) -> bool {
        if self.keyboard.is_none() || !setup_field_page(self.page) {
            return false;
        }
        let last = match self.page {
            Page::ProfileName => 112,
            Page::Password => 168,
            _ => 164,
        };
        let bottom = panel.y + ((last + down + self.row(scale) + 4) * scale) as i32;
        bottom > self.notice_bounds(panel, scale).y
    }

    pub fn controls(
        &self,
        width: u32,
        height: u32,
        scale: u32,
    ) -> [Option<Control<'_>>; settings::MAX_CONTROLS] {
        let ui = &*UI;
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
        let high = self.row(scale) * scale;
        let field = (self.wide(384) * scale).min(p.width.saturating_sub(24 * scale));
        let down = if self.page == Page::Lock || self.sign_in_form() {
            0
        } else {
            let down = self.text_rows(p.width, scale).2;
            if self.compact_setup(p, scale, down) {
                -32
            } else {
                down as i32
            }
        };
        // Rows that would end under the panel, or under its place for a notice, first
        // give up the space between them.
        let last = match self.page {
            _ if self.text_percent() <= 100 => 0,
            Page::Summary => 344,
            _ => 0,
        };
        let room = (p.height / scale) as i32 - self.row(scale) as i32 - 24;
        let over = (last + down - room).max(0);
        let mut out = [None; settings::MAX_CONTROLS];
        let mut add = |index: usize, y: i32, label, icon, action| {
            let y = if self.compact_request(p, scale, down as u32) {
                self.notice_bounds(p, scale).y - (2 - index as i32) * (high as i32 + 8 * s)
            } else {
                p.y + (y + down - over.min(16 + 9 * index as i32)) * s
            };
            out[index] = Some(Control {
                bounds: if self.entry_page() {
                    Rect::new(p.x + 12 * s, y, field, high)
                } else {
                    Rect::new(p.x + 28 * s, y, p.width - 56 * scale, high)
                },
                label,
                icon,
                action,
            });
        };
        match self.page {
            Page::Lock => {
                let font = self.font(Size::Body, Weight::Semibold, scale);
                let sign = (47 + self.wide(18)) * scale;
                out[0] = Some(Control {
                    bounds: Rect::new(
                        p.x + 12 * s,
                        p.y + p.height as i32 - 24 * s - high as i32,
                        (font.measure(ui.sign_in()) + sign).max(112 * scale),
                        high,
                    ),
                    label: ui.sign_in(),
                    icon: Icon::ChevronRight,
                    action: 1,
                });
            }
            Page::Users => {
                let mut first = 0;
                match self.listing {
                    Listing::Fixed => {
                        add(0, 112, ui.guest_entry(), Icon::User, 2);
                        first = 1;
                        if self.profiles().next().is_none() {
                            // Kept at index 1: the native session route (K) reaches the
                            // unavailable personal sign-in with Tab, Enter.
                            add(1, 168, ui.no_linked_user(), Icon::User, 3);
                            add(2, 224, ui.new_profile(), Icon::Add, 15);
                        }
                    }
                    Listing::Unread => add(0, 112, ui.read_again(), Icon::Refresh, 35),
                    Listing::Read
                        if self.profiles().next().is_none() && self.enrolment.available() =>
                    {
                        add(0, 112, ui.new_profile(), Icon::Add, 15);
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
                    ui.back_to_lock(),
                    Icon::ChevronLeft,
                    4,
                );
            }
            Page::Auth if self.sign_in_form() => {
                add(0, 100, ui.password(), Icon::Key, 23);
                add(1, 102, ui.show_password(), Icon::Lock, 33);
                add(2, 264, ui.unlock(), Icon::Lock, 22);
                // The board lies over the last row.
                if self.keyboard.is_none() {
                    add(3, 320, ui.another_user(), Icon::User, 1);
                    add(4, 320, ui.on_screen_keyboard(), Icon::Key, 34);
                    if self.offers_recovery() {
                        add(FORGOT_ROW, 364, ui.forgot_password(), Icon::Refresh, FORGOT);
                    }
                }
                let body = self.font(Size::Body, Weight::Regular, scale);
                let [_, first, .., button, last] = self.form_rows(scale);
                let board = self.wide(192) * scale;
                let wide = |text| body.measure(text) + (28 + self.wide(20)) * scale;
                let other = wide(ui.another_user());
                let forgot = wide(ui.forgot_password()).min(field);
                for (index, x, width, down, less) in [
                    // The eye lies in the box of the field, but not in its target.
                    (0, 0, field - 48 * scale, first, 0),
                    (1, field - 46 * scale, 44 * scale, first, 4),
                    (2, 0, field, button, 0),
                    (3, board + 8 * scale, other, last, 4),
                    (4, 0, board, last, 4),
                    (FORGOT_ROW, 0, forgot, last, 4),
                ] {
                    if let Some(control) = &mut out[index] {
                        control.bounds.x += x as i32;
                        control.bounds.y += (down * scale) as i32;
                        control.bounds.width = width;
                        control.bounds.height -= less * scale;
                    }
                }
            }
            Page::Auth => {
                if self.ended() {
                    // Between the places of the field and of its button.
                    let up = self.long_text_up() as i32;
                    add(0, 152 - up, ui.restart(), Icon::Refresh, 13);
                    add(1, 208 - up, ui.shutdown(), Icon::Power, 12);
                } else if self.forgot != Forgot::No {
                    let up = self.long_text_up() as i32;
                    add(
                        0,
                        152 - up,
                        ui.forgot_start(),
                        Icon::Refresh,
                        START_RECOVERY,
                    );
                    add(1, 208 - up, ui.editor_cancel(), Icon::Close, 1);
                } else if self.flow.selected_account() == Some(Account::VmGuest) {
                    add(0, 168, ui.open_guest(), Icon::ChevronRight, 5);
                    add(1, 232, ui.switch_user(), Icon::User, 1);
                } else {
                    // Enter in the field submits; rows 2 and 3 stay on this
                    // page, which the native session route relies on.
                    add(0, 112, ui.password(), Icon::Key, 23);
                    add(1, 168, ui.sign_in(), Icon::ChevronRight, 22);
                    if self.text_percent() > 100 && height / scale < 600 {
                        // No room for the two ways that do not exist yet.
                        add(2, 224, ui.switch_user(), Icon::ChevronLeft, 1);
                    } else {
                        add(2, 224, ui.fingerprint_missing(), Icon::Fingerprint, 7);
                        add(3, 280, ui.fido_missing(), Icon::Key, 8);
                        add(4, 336, ui.switch_user(), Icon::ChevronLeft, 1);
                    }
                }
            }
            Page::Welcome => {
                add(0, 112, ui.setup_next(), Icon::ChevronRight, 16);
                add(1, 168, ui.editor_back(), Icon::ChevronLeft, 17);
                add(2, 224, ui.editor_cancel(), Icon::Close, 18);
            }
            Page::Language | Page::Storage => {
                add(0, 200, ui.setup_next(), Icon::ChevronRight, 16);
                add(1, 256, ui.editor_back(), Icon::ChevronLeft, 17);
                add(2, 312, ui.editor_cancel(), Icon::Close, 18);
            }
            Page::ProfileName => {
                add(0, 112, ui.profile_name(), Icon::User, 24);
                add(1, 168, ui.setup_next(), Icon::ChevronRight, 16);
                add(2, 224, ui.editor_back(), Icon::ChevronLeft, 17);
                add(3, 280, ui.editor_cancel(), Icon::Close, 18);
            }
            Page::Password => {
                add(0, 112, ui.password(), Icon::Key, 25);
                add(1, 168, ui.confirm_password(), Icon::Key, 26);
                if self.reset == Reset::Off {
                    add(2, 224, ui.setup_next(), Icon::ChevronRight, 16);
                    add(4, 280, ui.editor_cancel(), Icon::Close, 18);
                } else {
                    add(2, 224, ui.reset_store(), Icon::Check, 16);
                    add(4, 280, ui.restart(), Icon::Refresh, 13);
                }
                add(3, 280, ui.editor_back(), Icon::ChevronLeft, 17);
                halve(&mut out, 3, scale);
            }
            Page::Summary => {
                add(0, 232, ui.create_profile(), Icon::Check, 19);
                add(1, 288, ui.editor_back(), Icon::ChevronLeft, 17);
                add(2, 344, ui.editor_cancel(), Icon::Close, 18);
                if over > 0 {
                    action_row(&mut out, scale);
                    let body = self.font(Size::Body, Weight::Regular, scale);
                    let widths = [0, 1, 2].map(|i| body.measure(out[i].unwrap().label));
                    let padding = (32 + self.wide(20)) * scale;
                    if widths
                        .iter()
                        .zip(&out)
                        .any(|(width, c)| width + padding > c.unwrap().bounds.width)
                    {
                        let space = p.width - 72 * scale;
                        let spare = space.saturating_sub(widths.iter().sum()) / 3;
                        let mut x = p.x + 28 * s;
                        for (control, width) in out.iter_mut().flatten().zip(widths) {
                            control.bounds.x = x;
                            control.bounds.width = width + spare;
                            x += (control.bounds.width + 8 * scale) as i32;
                        }
                    }
                }
            }
            Page::RecoveryKey => {
                add(0, 266, ui.setup_next(), Icon::ChevronRight, 16);
                add(1, 322, ui.editor_cancel(), Icon::Close, 18);
                let last = out[1].unwrap().bounds;
                if self.compact_request(p, scale, down as u32)
                    || last.y + last.height as i32 > self.notice_bounds(p, scale).y
                {
                    // The compact layout counts its rows from the bottom.
                    let y = if self.compact_request(p, scale, down as u32) {
                        last.y
                    } else {
                        out[0].unwrap().bounds.y
                    };
                    for button in out.iter_mut().flatten() {
                        button.bounds.y = y;
                    }
                    halve(&mut out, 0, scale);
                }
            }
            Page::RecoveryCopy => {
                if self.reset == Reset::Off {
                    add(GROUPS, 224, ui.setup_next(), Icon::ChevronRight, 16);
                    add(GROUPS + 1, 280, ui.editor_back(), Icon::ChevronLeft, 17);
                    add(GROUPS + 2, 280, ui.editor_cancel(), Icon::Close, 18);
                } else {
                    add(GROUPS, 224, ui.reset_check(), Icon::Check, 16);
                    add(GROUPS + 1, 280, ui.restart(), Icon::Refresh, 13);
                    add(GROUPS + 2, 280, ui.shutdown(), Icon::Power, 12);
                }
                let last = out[GROUPS + 2].unwrap().bounds;
                if last.y + last.height as i32 > self.notice_bounds(p, scale).y {
                    action_row(&mut out[GROUPS..], scale);
                } else {
                    halve(&mut out, GROUPS + 1, scale);
                }
                let step = (p.width - 48 * scale) / 4;
                for (at, label) in GROUP_LABELS.into_iter().enumerate() {
                    out[at] = Some(Control {
                        bounds: Rect::new(
                            p.x + 28 * s + (step * (at as u32 % 4)) as i32,
                            p.y + (112 + down + 52 * (at as i32 / 4)) * s,
                            step - 8 * scale,
                            high,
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
                let field = field + self.taller(Size::Title, scale);
                let step = self.row(scale);
                let first = first + self.taller(Size::Title, scale) + step - 44;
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
                    bounds: row(field, step.max(48)),
                    label: ui.search_apps(),
                    icon: Icon::Search,
                    action: 14,
                });
                for (i, (label, icon, action)) in self.results().into_iter().flatten().enumerate() {
                    let top = first + step * i as u32;
                    if top + step + 26 > p.height / scale {
                        break;
                    }
                    out[i + 1] = Some(Control {
                        bounds: row(top, step),
                        label,
                        icon,
                        action,
                    });
                }
            }
            Page::Settings => {} // Returned above from the shared settings layout.
            Page::Session => {
                add(
                    0,
                    96,
                    if self.authenticated_session() {
                        ui.lock()
                    } else {
                        ui.cover_preview()
                    },
                    Icon::Lock,
                    4,
                );
                add(1, 152, ui.switch_user(), Icon::User, 1);
                add(2, 208, ui.settings(), Icon::Settings, 11);
                add(3, 264, ui.shutdown(), Icon::Power, 12);
                add(4, 320, ui.restart(), Icon::Refresh, 13);
            }
            Page::Capability => {
                add(0, 296, ui.editor_cancel(), Icon::Close, 0);
                add(1, 352, ui.broker_missing(), Icon::Shield, 10);
            }
            Page::Question => {
                add(0, 232, ui.editor_cancel(), Icon::Close, REFUSE);
                let allow = match self.asked() {
                    Some(Ask::Recover) => ui.ask_allow_recover(),
                    Some(Ask::Export) => ui.ask_allow_export(),
                    _ => ui.ask_allow_restore(),
                };
                add(1, 288, allow, Icon::Check, ALLOW);
            }
            // It has its own controls, see `install`.
            Page::Installer => {}
            Page::Launcher => {
                let column = self.menu_divider(p, scale).unwrap_or(p.width);
                let row_width = column.saturating_sub(24 * scale);
                let rows = self.app_count + usize::from(self.quantum.is_some());
                let gap = ((p.height / scale).saturating_sub(196 + down as u32) / rows as u32)
                    .clamp(24, 56);
                let first = 112 + down as u32;
                let row = gap.saturating_sub(4).clamp(24, self.row(scale)) * scale;
                for (i, entry) in out.iter_mut().enumerate().take(self.app_count) {
                    if let Some(slot) = window_slot(i) {
                        *entry = Some(Control {
                            bounds: Rect::new(
                                p.x + 12 * s,
                                p.y + (first + gap * i as u32) as i32 * s,
                                row_width,
                                row,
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
                            p.y + (first + gap * self.app_count as u32) as i32 * s,
                            row_width,
                            row,
                        ),
                        label: ui.quantum_run(),
                        icon: Icon::Apps,
                        action: 136,
                    });
                }
                out[rows] = Some(Control {
                    bounds: Rect::new(
                        p.x + 12 * s,
                        p.y + (first + 16 + gap * rows as u32) as i32 * s,
                        row_width,
                        high,
                    ),
                    label: ui.back_desktop(),
                    icon: Icon::ChevronLeft,
                    action: 0,
                });
            }
            Page::Desktop | Page::Unlocking => {}
        }
        if let Some(first) = out.iter().position(Option::is_none) {
            let power = self.power_controls(width, height, scale);
            if self.page == Page::Users {
                if let Some(restart) = power[0] {
                    for control in out[..first].iter_mut().flatten() {
                        let b = &mut control.bounds;
                        if b.intersects(restart.bounds) {
                            b.width = (restart.bounds.x - b.x - 8 * s).max(0) as u32;
                        }
                    }
                }
            }
            for (entry, control) in out[first..].iter_mut().zip(power) {
                *entry = control;
            }
        }
        if setup_field_page(self.page) {
            // Keep the existing action rows, including the compact recovery layout.
            let next = out
                .iter()
                .position(|c| c.is_some_and(|c| c.action == 16))
                .unwrap();
            if self.keyboard.is_some() {
                out[next..].fill(None);
            } else {
                let b = &mut out[next].as_mut().unwrap().bounds;
                let key = self.wide(20).max(28) * scale + 24 * scale;
                b.width -= key + 8 * scale;
                let bounds = Rect::new(b.x + (b.width + 8 * scale) as i32, b.y, key, b.height);
                out[next + 1..].rotate_right(1);
                out[next + 1] = Some(Control {
                    bounds,
                    label: ui.on_screen_keyboard(),
                    icon: Icon::Key,
                    action: 34,
                });
            }
        }
        // Use the heading row, which stays visible even above the private keyboard.
        if self.offers_more_time() {
            let at = out.iter().flatten().count();
            out[at] = Some(Control {
                bounds: Rect::new(p.x + 28 * s, p.y + 6 * s, p.width - 56 * scale, high),
                label: ui.recovery_extend(),
                icon: Icon::Key,
                action: EXTEND,
            });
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
        let body = self.font(Size::Body, Weight::Regular, scale);
        let mut right = width - 24 * scale;
        let mut place = |label, icon, action| {
            let wide = body.measure(label) + (36 + self.wide(20)) * scale;
            right -= wide;
            Some(Control {
                bounds: Rect::new(right as i32, (height - 84 * scale) as i32, wide, 44 * scale),
                label,
                icon,
                action,
            })
        };
        let shutdown = place(UI.shutdown(), Icon::Power, 12);
        [place(UI.restart(), Icon::Refresh, 13), shutdown]
    }
    fn blank_offer(&self) -> Option<(settings::Timers, settings::Timers)> {
        let client = self.service.as_ref()?;
        if client.busy() || !client.has_record() || self.unsaved || self.wanted.is_some() {
            return None;
        }
        let current = client.timers();
        Some((current, blank::proposed(self.query(), current)?))
    }

    pub(crate) fn authenticated_session(&self) -> bool {
        matches!(
            self.flow.identity(),
            Some(SessionIdentity::Authenticated(_))
        )
    }

    fn results(&self) -> [Option<(&'static str, Icon, u8)>; 5] {
        let ui = &*UI;
        let mut out = [None; 5];
        if let Some((old, new)) = self.reviewing_blank {
            out[0] = Some((
                match old.blank_minutes() {
                    1 => ui.keep_blank_1(),
                    5 => ui.keep_blank_5(),
                    15 => ui.keep_blank_15(),
                    60 => ui.keep_blank_60(),
                    _ => ui.keep_blank_never(),
                },
                Icon::ChevronLeft,
                KEEP_BLANK,
            ));
            let label = match new.blank_minutes() {
                1 => ui.apply_blank_1(),
                5 => ui.apply_blank_5(),
                15 => ui.apply_blank_15(),
                60 => ui.apply_blank_60(),
                _ => return out,
            };
            out[1] = Some((label, Icon::Check, APPLY_BLANK));
            return out;
        }
        if self.blank_offer().is_some() {
            out[0] = Some((ui.review_blank(), Icon::Settings, REVIEW_BLANK));
            return out;
        }
        let mut at = 0;
        let q = self.query();
        let matches = |terms: &str| settings::matches(terms, q);
        for (label, terms, icon, action) in [
            (
                ui.files(),
                "files projects documents folders materiaal documenten bestanden projecten mappen nebula",
                Icon::Folder,
                20,
            ),
            (
                ui.calculator(),
                "rekenmachine calculator rekenen",
                Icon::Apps,
                21,
            ),
            (
                ui.open_documents(),
                "open files mijn materiaal document openen",
                Icon::Material,
                20,
            ),
            (
                ui.settings(),
                "settings display storage instellingen beeld verbinding opslag",
                Icon::Settings,
                11,
            ),
            (
                if self.authenticated_session() { ui.lock() } else { ui.cover_screen() },
                "cover screen vergrendelen afschermen lock",
                Icon::Lock,
                4,
            ),
        ] {
            if matches(label) || matches(terms) {
                out[at] = Some((label, icon, action));
                at += 1;
            }
        }
        // Keep the five default suggestions. Additional windows use the
        // launcher's manifest actions, independent of the filtered row.
        if !q.is_empty() {
            use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH};
            let alternate = if ui.language_tag() == "en" {
                DUTCH
            } else {
                ENGLISH
            };
            let names = [
                alternate.photos(),
                alternate.sheets(),
                alternate.diagnostics(),
                alternate.downloads(),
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
            let session = [ui, &alternate].iter().any(|l| {
                [l.session(), l.switch_user(), l.shutdown(), l.restart()]
                    .into_iter()
                    .any(matches)
            });
            if at < out.len() && session && !out[..at].iter().flatten().any(|row| row.2 == 4) {
                out[at] = Some((ui.session(), Icon::Power, 4));
                at += 1;
            }
            if at < out.len() && (matches(ui.show_windows()) || matches(alternate.show_windows())) {
                out[at] = Some((ui.show_windows(), Icon::Apps, OPEN_WINDOWS));
                at += 1;
            }
            let (label, other, icon, action) = if self.desktop_restore.is_some() {
                (
                    ui.restore_windows(),
                    alternate.restore_windows(),
                    Icon::Maximize,
                    RESTORE_WINDOWS,
                )
            } else {
                (
                    ui.show_desktop(),
                    alternate.show_desktop(),
                    Icon::Minimize,
                    SHOW_DESKTOP,
                )
            };
            if at < out.len()
                && (matches(label)
                    || matches(other)
                    || matches(ui.desktop())
                    || matches(alternate.desktop()))
                && self.has_desktop_windows()
            {
                out[at] = Some((label, icon, action));
                at += 1;
            }
            // Search opens the page of a setting. Only Settings can apply a change.
            let view = self.settings_view();
            for (row, target) in out[at..]
                .iter_mut()
                .zip(settings::search_targets(self.query()))
            {
                *row = Some((
                    self.settings.value_label(target, view),
                    target.icon(),
                    target.action(),
                ));
                at += 1;
            }
            if at < out.len()
                && (matches(ui.system_notifications()) || matches(alternate.system_notifications()))
            {
                out[at] = Some((
                    ui.system_notifications(),
                    Icon::ChevronRight,
                    OPEN_NOTIFICATIONS,
                ));
            }
        }
        out
    }
    fn activate(&mut self, action: u8) -> Command {
        match action {
            0 => self.open(Page::Desktop),
            FORGOT if self.offers_recovery() && self.enabled(FORGOT_ROW) => {
                self.flow.clear_password();
                self.open(Page::Auth);
                self.forgot = Forgot::Explained;
                self.notice.clear();
                self.countdown = false;
            }
            START_RECOVERY => self.ask_recovery(),
            1 if self.page == Page::Auth && self.forgot != Forgot::No => self.leave_forgot(),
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
                self.set_settings_notice(UI.method_unavailable());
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
            // Search opens the function; the person locks, or not, on that page.
            4 if self.page == Page::Search => {
                self.open(Page::Session);
                self.session_at = Some(self.now_ms);
            }
            4 => self.lock(),
            5 => {
                if self.flow.begin_guest().is_ok() {
                    self.open(Page::Unlocking);
                }
            }
            7 | 8 => {
                self.flow.clear_password();
                self.set_settings_notice(UI.method_unavailable());
            }
            9 => {
                let on = !self.reduced_motion;
                let notice = if on {
                    UI.reduce_on()
                } else {
                    UI.theme_changed()
                };
                self.change_setting(
                    None,
                    self.settings.theme(),
                    if on { Motion::Reduced } else { Motion::Normal },
                    self.pointer,
                    self.settings.input,
                    self.settings.timers,
                    self.settings.region,
                    notice,
                );
            }
            10 => {
                self.set_settings_notice(UI.service_missing());
            }
            11 => self.open(Page::Settings),
            12 => return Command::Shutdown,
            13 => return Command::Restart,
            15 => self.open(Page::Welcome),
            16 => self.next(),
            17 => self.back(),
            18 => self.open(Page::Users),
            19 => self.create(),
            22 if self.enabled(self.submit_index()) => self.submit(),
            33 if self.enabled(1) => self.revealed ^= true,
            34 if self.sign_in_form()
                || setup_field_page(self.page) && self.enabled(self.focus) =>
            {
                self.keyboard = Some(Layout::Abc);
                self.upper = false;
                self.focus = 0;
            }
            35 => self.read_accounts(false),
            EXTEND => self.extend_copy(),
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
            OPEN_WINDOWS if self.page == Page::Search => {
                self.open(Page::Desktop);
                return Command::Windows;
            }
            OPEN_NOTIFICATIONS if self.page == Page::Search => {
                self.open(Page::Desktop);
                return Command::Notifications;
            }
            SHOW_DESKTOP | RESTORE_WINDOWS if self.page == Page::Search => {
                self.open(Page::Desktop);
                self.toggle_desktop();
            }
            REVIEW_BLANK if self.page == Page::Search => {
                self.reviewing_blank = self.blank_offer();
                self.keyboard = None;
                self.focus = usize::from(self.reviewing_blank.is_some());
            }
            KEEP_BLANK | APPLY_BLANK if self.page == Page::Search => {
                self.focus = 0;
                let Some(reviewed) = self.reviewing_blank.take() else {
                    return Command::None;
                };
                if action == APPLY_BLANK {
                    if self.blank_offer() != Some(reviewed) {
                        self.set_settings_notice(UI.settings_not_saved());
                        return Command::None;
                    }
                    self.open(Page::Settings);
                    self.settings.select(settings::DISPLAY);
                    self.focus = self
                        .settings
                        .control_focus(SettingTarget::BlankTimer, self.settings_view())
                        .unwrap_or(0);
                    self.change_timers(reviewed.1);
                }
            }
            REFUSE | ALLOW => self.answer_question(action == ALLOW),
            64..=123 => return self.activate_setting(action),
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
        self.desktop_focus = None;
        // Explicit selection starts a new workspace arrangement.
        self.desktop_restore = None;
        self.hidden[index] = false;
        self.unopened[index] = false;
    }
    /// Whether app `index` has a window that a person opened or can see. An app that only
    /// started with the session is reached from the menu, Search and Orbit.
    pub(crate) fn is_window(&self, index: usize) -> bool {
        !self.closed[index] && !self.unopened[index]
    }
    /// How many apps run without such a window.
    pub(crate) fn unopened(&self) -> usize {
        (0..self.app_count)
            .filter(|&i| self.unopened[i] && !self.closed[i])
            .count()
    }
    pub(crate) fn has_desktop_windows(&self) -> bool {
        (0..self.app_count).any(|i| !self.closed[i] && !self.minimized(i))
    }

    /// Damage includes the old row even when a window has just been revealed.
    pub(crate) fn desktop_row(&self, width: u32, scale: u32) -> Rect {
        // The title shares this row and is the taller of the two at 200 percent.
        let title = self.font(Size::Title, Weight::Semibold, scale).height();
        let height = (self.row(scale) * scale).max(title);
        Rect::new(0, (68 * scale) as i32, width, height)
    }

    fn toggle_desktop(&mut self) -> bool {
        if !self.has_desktop_windows() {
            return false;
        }
        self.desktop_focus = None;
        if let Some(hidden) = self.desktop_restore.take() {
            // A window can exit while the desktop is showing.
            self.hidden = core::array::from_fn(|i| hidden[i] || self.closed[i]);
        } else {
            self.desktop_restore = Some(self.hidden);
            self.hidden.fill(true);
        }
        true
    }
    fn activate_window(&mut self, index: usize) -> Command {
        if index >= self.app_count || window_slot(index).is_none() {
            self.set_settings_notice(UI.not_installed());
        } else if self.run[index] != Run::Running && crate::apps::opens_again(index, self.app_count)
        {
            return Command::Open(index);
        } else if self.closed[index] {
            self.set_settings_notice(UI.closed());
        } else {
            self.reveal(index);
            self.open(Page::Desktop);
            return Command::Activate(index);
        }
        Command::None
    }
    fn change_timers(&mut self, timers: settings::Timers) {
        self.change_setting(
            None,
            self.settings.theme(),
            self.motion(),
            self.pointer,
            self.settings.input,
            timers,
            self.settings.region,
            UI.temporary(),
        );
    }
    /// Quick controls at once, from their button in Orbit or with Super+S.
    fn open_quick(&mut self) {
        self.open(Page::Settings);
        self.settings.select(0);
        self.settings.quick_action(SettingTarget::Quick);
        self.focus = self
            .settings
            .control_focus(SettingTarget::EditPins, self.settings_view())
            .unwrap_or(0);
    }
    fn activate_setting(&mut self, action: u8) -> Command {
        let Some(target) = SettingTarget::from_action(action) else {
            return Command::None;
        };
        if self.settings.loading(target) {
            return Command::None;
        }
        // A search result opens the page, even if its compact title would
        // normally toggle the navigation list for the current category.
        let result = target.is_navigation() && !self.query().is_empty();
        // Opening Settings from Search clears the query. Keep only the control identity.
        let matched = match target {
            SettingTarget::Category(index) => settings::matched_control(index, self.query()),
            _ => None,
        };
        if self.page == Page::Search {
            if let Some(page) = settings::page_of(target) {
                self.open(Page::Settings);
                self.settings.select(page);
                self.settings.show_start();
                self.clear_query();
                self.focus = self
                    .settings
                    .control_focus(target, self.settings_view())
                    .unwrap_or_else(|| settings::category_focus(page));
                return Command::None;
            }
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
                self.focus = matched
                    .and_then(|target| self.settings.control_focus(target, self.settings_view()))
                    .unwrap_or_else(|| settings::category_focus(index));
                self.set_settings_notice("");
            }
            SettingTarget::About => {
                self.settings.select(settings::CATEGORIES);
                self.clear_query();
                self.focus = settings::CATEGORIES + 1;
                self.set_settings_notice("");
            }
            SettingTarget::Quick | SettingTarget::EditPins | SettingTarget::Pin(_) => {
                self.settings.quick_action(target);
                if !matches!(target, SettingTarget::Pin(_)) {
                    self.focus = self
                        .settings
                        .control_focus(SettingTarget::EditPins, self.settings_view())
                        .unwrap_or(0);
                }
                self.set_settings_notice("");
            }
            SettingTarget::Theme => {
                self.change_setting(
                    None,
                    self.settings.theme().next(),
                    self.motion(),
                    self.pointer,
                    self.settings.input,
                    self.settings.timers,
                    self.settings.region,
                    UI.theme_changed(),
                );
            }
            SettingTarget::Notifications => {
                self.open(Page::Desktop);
                return Command::Notifications;
            }
            SettingTarget::Motion => return self.activate(9),
            SettingTarget::StopMotion => {
                let resume = self.motion() == Motion::None;
                self.change_setting(
                    None,
                    self.settings.theme(),
                    if resume {
                        Motion::Reduced
                    } else {
                        Motion::None
                    },
                    self.pointer,
                    self.settings.input,
                    self.settings.timers,
                    self.settings.region,
                    if resume {
                        UI.reduce_on()
                    } else {
                        UI.animations_off()
                    },
                );
            }
            SettingTarget::TextSize => {
                let steps = nieuw_os_input_core::wire::TEXT_STEPS;
                let next = steps
                    .into_iter()
                    .find(|&step| step > self.text_percent())
                    .unwrap_or(steps[0]);
                self.change_setting(
                    Some(next),
                    self.settings.theme(),
                    self.motion(),
                    self.pointer,
                    self.settings.input,
                    self.settings.timers,
                    self.settings.region,
                    UI.temporary(),
                );
            }
            SettingTarget::Reset | SettingTarget::UndoReset => self.restore_settings(),
            SettingTarget::Proposed(index) => {
                self.settings.turn_proposed(index);
                if let Some(current) = self.service.as_ref().and_then(settings::Client::stored) {
                    self.propose_reset(current);
                }
                self.set_settings_notice("");
            }
            SettingTarget::ApplyReset => self.apply_reset(),
            SettingTarget::KeepSettings => self.close_reset(),
            SettingTarget::UndoChange => self.undo_change(),
            SettingTarget::PointerSize => {
                let size = match self.pointer.0 {
                    settings::PointerSize::Standard => settings::PointerSize::Large,
                    settings::PointerSize::Large => settings::PointerSize::ExtraLarge,
                    settings::PointerSize::ExtraLarge => settings::PointerSize::Standard,
                };
                let (theme, motion, keep) = (self.settings.theme(), self.motion(), self.pointer.1);
                self.change_setting(
                    None,
                    theme,
                    motion,
                    (size, keep),
                    self.settings.input,
                    self.settings.timers,
                    self.settings.region,
                    UI.pointer_changed(),
                );
            }
            SettingTarget::PrimaryButton => self.change_setting(
                None,
                self.settings.theme(),
                self.motion(),
                self.pointer,
                settings::Input {
                    right_primary: !self.settings.input.right_primary,
                    ..self.settings.input
                },
                self.settings.timers,
                self.settings.region,
                UI.pointer_changed(),
            ),
            SettingTarget::StickyKeys => self.change_setting(
                None,
                self.settings.theme(),
                self.motion(),
                self.pointer,
                settings::Input {
                    sticky_keys: !self.settings.input.sticky_keys,
                    ..self.settings.input
                },
                self.settings.timers,
                self.settings.region,
                "",
            ),
            SettingTarget::BlankTimer | SettingTarget::LockTimer => {
                let timers = self.settings.timers;
                self.change_timers(if target == SettingTarget::BlankTimer {
                    timers.next_blank()
                } else {
                    timers.next_lock()
                });
            }
            SettingTarget::Language => self.change_setting(
                None,
                self.settings.theme(),
                self.motion(),
                self.pointer,
                self.settings.input,
                self.settings.timers,
                settings::Region {
                    language: settings::Language::from_code(labels::next_language())
                        .unwrap_or_default(),
                    ..self.settings.region
                },
                "",
            ),
            SettingTarget::TimeZone => self.change_setting(
                None,
                self.settings.theme(),
                self.motion(),
                self.pointer,
                self.settings.input,
                self.settings.timers,
                settings::Region {
                    zone: self.settings.region.clock_zone().next(),
                    ..self.settings.region
                },
                "",
            ),
            SettingTarget::Documents => self.change_setting(
                None,
                self.settings.theme(),
                self.motion(),
                self.pointer,
                self.settings.input,
                self.settings.timers,
                settings::Region {
                    hide_documents: !self.settings.region.hide_documents,
                    ..self.settings.region
                },
                "",
            ),
            SettingTarget::KeepPointer => {
                let (theme, motion, pointer) = (self.settings.theme(), self.motion(), self.pointer);
                self.change_setting(
                    None,
                    theme,
                    motion,
                    (pointer.0, !pointer.1),
                    self.settings.input,
                    self.settings.timers,
                    self.settings.region,
                    UI.pointer_changed(),
                );
            }
            SettingTarget::Lock => return self.activate(4),
            SettingTarget::Users => return self.activate(1),
            SettingTarget::OpenApp(index) => return self.activate_window(index),
            SettingTarget::Shutdown => return Command::Shutdown,
            SettingTarget::Restart => return Command::Restart,
            SettingTarget::Back => self.open(Page::Desktop),
        }
        if result {
            self.settings.show_start();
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
        self.text_click = None;
        if let Some(installer) = &mut self.installer {
            let request = installer.key(key, self.service_now);
            return self.wished(request);
        }
        let caps_lock = key.modifiers.caps_lock;
        let toggled = core::mem::replace(&mut self.caps_lock, caps_lock) != caps_lock;
        let cancel_desktop_press = self.desktop_action_pressed() && key.action == KeyAction::Press;
        if cancel_desktop_press {
            self.pressed = None;
        }
        let mut effect = self.key_event(key, width, height, scale);
        effect.changed |= cancel_desktop_press;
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
        if key.key == PhysicalKey::F3 && self.offers_more_time() {
            if key.action == KeyAction::Press {
                self.extend_copy();
            }
            return Effect::take(true, Command::None);
        }
        let session_open =
            !self.entry_page() && self.page != Page::Unlocking && !onboarding(self.page);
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
                    PhysicalKey::D => return Effect::take(self.toggle_desktop(), Command::None),
                    PhysicalKey::S => self.open_quick(),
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
            if let Some(effect) = self.desktop_key(key, width, height, scale) {
                return effect;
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
            self.settle_settings(width, height, scale);
            if matches!(key.key, PhysicalKey::PageUp | PhysicalKey::PageDown) && !self.unseen() {
                self.turn_settings(key.key == PhysicalKey::PageDown, width, height, scale);
                return Effect::take(true, Command::None);
            }
        }
        if self.unseen() {
            return Effect::take(true, Command::None);
        }
        if key.key == PhysicalKey::Escape {
            match self.page {
                Page::Search if self.reviewing_blank.is_some() => {
                    self.reviewing_blank = None;
                    self.focus = 0;
                }
                Page::Auth if self.forgot != Forgot::No => self.leave_forgot(),
                Page::Users | Page::Auth => {
                    // The person of a locked session stays chosen.
                    if self.flow.context().purpose() == AuthPurpose::Login {
                        self.withdraw();
                    }
                    self.lock();
                }
                // Escape closes only what is on top.
                Page::Settings if self.settings.reset.is_some() && self.query().is_empty() => {
                    self.close_reset();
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
                page if onboarding(page) && self.reset == Reset::Off => self.open(Page::Users),
                _ => {}
            }
            return Effect::take(true, Command::None);
        }
        let count = self.controls(width, height, scale).iter().flatten().count();
        if key.key == PhysicalKey::Tab || key.key == PhysicalKey::Down || key.key == PhysicalKey::Up
        {
            if count != 0 {
                let back = key.modifiers.shift() || key.key == PhysicalKey::Up;
                loop {
                    self.focus = (self.focus + if back { count - 1 } else { 1 }) % count;
                    if !self.passes(width, height, scale) {
                        break;
                    }
                }
                self.hide_password_unless(self.focus <= 1);
            }
            return Effect::take(true, Command::None);
        }
        let shortcut = key.modifiers.control() || key.modifiers.alt() || key.modifiers.super_key();
        // An unhandled chord must neither edit a query nor confirm a proposal.
        if shortcut && matches!(self.page, Page::Search | Page::Settings) {
            return Effect::take(false, Command::None);
        }
        let field = self.field_action(self.focus);
        if key.key == PhysicalKey::Enter
            || self.page == Page::Search && key.key == PhysicalKey::KeypadEnter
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
                        self.set_settings_notice(UI.no_results());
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
            && !shortcut
            && character(key.key).is_some()
        {
            self.open(Page::Search);
        }
        if self.page == Page::Search || self.page == Page::Settings && self.focus == 0 {
            match key.key {
                PhysicalKey::Backspace => self.edit_query(Key::Backspace),
                PhysicalKey::Left => self.edit_query(Key::Left),
                PhysicalKey::Right => self.edit_query(Key::Right),
                PhysicalKey::Home => self.place_query_caret(0),
                PhysicalKey::Delete if self.caret < self.query_len => {
                    self.caret = self.next_query_boundary();
                    self.edit_query(Key::Backspace);
                }
                PhysicalKey::End | PhysicalKey::Delete => self.place_query_caret(self.query_len),
                _ => {
                    // Do not silently drop punctuation from a sentence before matching it.
                    if let Some(byte) = ui_core::us_character(key.key, key.modifiers.shift(), false)
                    {
                        self.edit_query(Key::Text(char::from(byte.to_ascii_lowercase())));
                    }
                }
            }
            return Effect::take(true, Command::None);
        }
        if let Some(action) = field {
            if shortcut {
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
                self.notice.set(UI.recovery_no_u());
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
            25 | 26 if !self.enabled(self.focus) => return,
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
            // The second half of a double click on a result must not reach Session's rows.
            if self.page == Page::Session
                && (self.session_at).is_some_and(|t| self.now_ms.saturating_sub(t) < 500)
            {
                self.cancel_pointer();
                return Effect::take(false, Command::None);
            }
            // The board lay over these. A tap that was meant for one of its keys
            // must not stop the computer when the board just went away.
            let at = |c: &Control| c.bounds.contains(x as i32, y as i32);
            if self
                .board_at
                .is_some_and(|t| self.now_ms.saturating_sub(t) < 1_000)
                && (self.power_controls(width, height, scale).iter().flatten()).any(at)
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
            let orbit = Orbit::with_clock(
                width,
                height,
                scale,
                self.text_percent(),
                &self.closed[..self.app_count],
                self.clock_utc,
            );
            let hit = |r: Rect| r.contains(x as i32, y as i32);
            if self.desktop_action_pressed() || down && self.keyboard.is_none() {
                let action = self
                    .desktop_actions(width, height, scale)
                    .into_iter()
                    .flatten()
                    .find(|a| hit(a.bounds))
                    .map(|a| a.id);
                if self.desktop_action_pressed() {
                    let mut command = Command::None;
                    if !held || down {
                        if !held && self.pressed == action {
                            if let Some(id) = action {
                                command = self.choose_desktop_action(id);
                            }
                        }
                        self.pressed = None;
                    }
                    return Effect::take(!held || down, command);
                }
                if action.is_some() {
                    self.desktop_focus = None;
                    self.pressed = action;
                    return Effect::take(true, Command::None);
                }
            }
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
                    self.app_modifiers = Default::default();
                    self.keyboard = Some(Layout::Abc);
                } else if hit(orbit.desktop) {
                    return Effect::take(self.toggle_desktop(), Command::None);
                } else if hit(orbit.power) {
                    self.open(Page::Session);
                } else if hit(orbit.quick) {
                    self.open_quick();
                    self.settings.set_focus_visible(false);
                } else if hit(orbit.settings) {
                    self.open(Page::Settings);
                    self.settings.set_focus_visible(false);
                } else {
                    for index in 0..self.app_count {
                        if !self.closed[index] && hit(orbit.app(index)) {
                            // A stopped app shows its window, which offers to open it again.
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
        let near = |a: u32, b: u32| a.abs_diff(b) <= 4 * scale;
        let text_size = SettingTarget::TextSize.action();
        self.text_click = self.text_click.filter(|at| {
            self.page == Page::Settings
                && near(at.0, x)
                && near(at.1, y)
                && self
                    .controls(width, height, scale)
                    .iter()
                    .flatten()
                    .any(|c| c.action == text_size && c.bounds.width != 0)
        });
        if self.page == Page::Settings && self.text_click.is_none() {
            self.settle_settings(width, height, scale);
            let panel = self.panel(width, height, scale);
            let turns = self.settings.turns(panel, scale, self.settings_view());
            let at = |r: &(Rect, bool)| r.0.contains(x as i32, y as i32);
            if let Some(forward) = turns.and_then(|t| t.iter().position(at)) {
                if down {
                    self.cancel_pointer();
                    self.settings.set_focus_visible(false);
                    self.turn_settings(forward == 1, width, height, scale);
                }
                return Effect::take(down, Command::None);
            }
        }
        let controls = self.controls(width, height, scale);
        let control = controls.into_iter().flatten().enumerate().find(|(_, c)| {
            if self.text_click.is_some() {
                c.action == text_size
            } else {
                c.bounds.contains(x as i32, y as i32)
            }
        });
        let hit = control.map(|(i, _)| i);
        if self.page == Page::Settings && hit.is_some_and(|i| !self.enabled(i)) {
            self.pressed = None;
            return Effect::take(true, Command::None);
        }
        let action = control.map(|(_, c)| c.action).or_else(|| {
            (self.page == Page::Search
                && search_close(self.panel(width, height, scale), scale)
                    .contains(x as i32, y as i32)
                // A click beside the panel leads back to the desktop, as Escape does.
                || matches!(
                    self.page,
                    Page::Launcher | Page::Search | Page::Settings | Page::Session
                ) && !self
                    .panel(width, height, scale)
                    .contains(x as i32, y as i32))
            .then_some(0)
        });
        if down {
            if let Some((_, field)) = control.filter(|(i, _)| self.is_search_field(*i)) {
                self.place_query_caret(self.query_hit(field.bounds, x as i32, scale));
            }
            self.pressed = action;
            if self.page == Page::Settings {
                self.settings.set_focus_visible(false);
            }
            if let Some(i) = hit.filter(|_| action != Some(EXTEND)) {
                self.focus = i;
                self.hide_password_unless(i <= 1);
            }
        } else if !held {
            let pressed = self.pressed.take();
            if pressed.is_some() && pressed == action {
                let command = self.activate(action.unwrap());
                if self.page == Page::Settings {
                    self.settings.set_focus_visible(false);
                    if pressed == Some(text_size) {
                        self.text_click.get_or_insert((x, y));
                    }
                }
                return Effect::take(true, command);
            }
        }
        Effect::take(down || !held, Command::None)
    }
    /// Keep the view of Settings where it is while an event changes the focus.
    fn settle_settings(&mut self, width: u32, height: u32, scale: u32) {
        let panel = self.panel(width, height, scale);
        let mut settings = self.settings;
        settings.settle(panel, scale, self.settings_view());
        self.settings = settings;
    }
    fn turn_settings(&mut self, forward: bool, width: u32, height: u32, scale: u32) {
        let panel = self.panel(width, height, scale);
        let mut settings = self.settings;
        self.focus = settings.turn(forward, panel, scale, self.settings_view());
        self.settings = settings;
    }
    /// Whether the focus is on a control that is not there for the person now.
    fn passes(&self, width: u32, height: u32, scale: u32) -> bool {
        self.page == Page::Settings
            && self
                .controls(width, height, scale)
                .get(self.focus)
                .and_then(|control| SettingTarget::from_action(control.as_ref()?.action))
                .is_some_and(|target| self.settings.skips(target))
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
        let cannot_repeat = match self.page {
            Page::Desktop => self.upper || self.app_modifiers != Default::default(),
            Page::Search => self.caret == 0,
            page if setup_field_page(page) => match self.field(self.focus) {
                Some(Field::Text(text)) => text.is_empty(),
                Some(Field::Secure { filled }) => !filled,
                None => true,
            },
            _ => self.flow.password_len() == 0,
        };
        if self.pressed_key != Some(Key::Backspace) || cannot_repeat {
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
        if self.desktop_action_pressed() {
            return self
                .desktop_actions(width, height, scale)
                .into_iter()
                .flatten()
                .find(|a| Some(a.id) == self.pressed)
                .map(|a| a.bounds);
        }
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
            return Some(
                board(layout)
                    .for_app(true)
                    .with_modifiers(self.app_modifiers),
            );
        }
        if setup_field_page(self.page) {
            let on = self.enabled(self.focus);
            return Some(board(self.keyboard?).private_step().accepts(on, on));
        }
        // A form that ended accepts no text, so its board goes with it.
        self.keyboard
            .filter(|_| self.page == Page::Search || self.sign_in_form() && !self.ended())
            .map(|layout| {
                board(layout)
                    .private(self.page != Page::Search)
                    .accepts(self.enabled(0), self.enabled(self.submit_index()))
            })
    }

    /// The app that the on-screen keyboard types into. Another app, or none, never
    /// gets the key that is still pressed; without an app the board goes away.
    pub(crate) fn set_front(&mut self, front: Option<usize>) {
        if self.page == Page::Desktop && self.front != front {
            self.app_modifiers = Default::default();
            self.upper = false;
            self.pressed_key = None;
            self.repeat_at = None;
            self.repeated = false;
            if front.is_none() {
                self.keyboard = None;
            }
        }
        self.front = front;
    }
    fn desktop_action_pressed(&self) -> bool {
        self.page == Page::Desktop
            && matches!(
                self.pressed,
                Some(RESTORE_WINDOWS | desktop::FIND | desktop::FILES | desktop::DOCUMENT..)
            )
    }
    /// A press on a key or the restore button keeps its release, even over Orbit.
    pub(crate) fn holds_pointer(&self) -> bool {
        self.pressed_key.is_some() || self.desktop_action_pressed()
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
            .filter(|_| setup_field_page(self.page));
        if action.is_none() {
            self.focus = 0;
        }
        if self.page == Page::Desktop {
            if let Some((physical, shift)) = key.physical() {
                let mut modifiers = core::mem::take(&mut self.app_modifiers);
                let upper = core::mem::take(&mut self.upper);
                modifiers.left_shift = shift || (upper && !matches!(key, Key::Text(_)));
                return Command::Type(physical, modifiers);
            }
        }
        match key {
            // Over a password this place only says "Private typing".
            Key::Device if self.sign_in_form() || setup_field_page(self.page) => {}
            Key::Hide | Key::Device => self.keyboard = None,
            Key::Shift => self.upper = !self.upper,
            Key::Control => self.app_modifiers.left_control ^= true,
            Key::Alt => self.app_modifiers.left_alt ^= true,
            Key::Super => self.app_modifiers.left_super ^= true,
            Key::Abc | Key::Numbers | Key::Symbols => {
                self.upper = false;
                self.keyboard = Some(match key {
                    Key::Abc => Layout::Abc,
                    Key::Numbers => Layout::Numbers,
                    _ => Layout::Symbols,
                });
            }
            Key::Search if setup_field_page(self.page) => {
                if self.field(self.focus + 1).is_some() {
                    self.focus += 1;
                } else {
                    self.next();
                    if setup_field_page(self.page) && self.enabled(self.focus) {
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
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Tab | Key::Escape => {}
        }
        Command::None
    }

    fn query_hit(&self, bounds: Rect, x: i32, scale: u32) -> usize {
        let font = self.font(Size::Body, Weight::Regular, scale);
        let (left, text, start) = if self.page == Page::Settings {
            self.settings.query_run(
                bounds,
                scale,
                self.query(),
                (self.focus == 0).then_some(self.caret),
            )
        } else {
            let (left, room) = input_area(bounds, self.wide(20) * scale, scale);
            let (text, cursor) = visible_input(self.query(), self.caret, font, room);
            (left + 2 * scale as i32, text, self.caret - cursor)
        };
        let mut advance = 0;
        for (byte, ch) in text.char_indices() {
            let width = font.advance_64(ch);
            if (x - left) * 64 < (advance + width / 2) as i32 {
                return start + byte;
            }
            advance += width;
        }
        start + text.len()
    }

    fn next_query_boundary(&self) -> usize {
        self.caret
            + self.query()[self.caret..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }

    // Returning to the field must not leave Enter armed on Apply.
    fn place_query_caret(&mut self, at: usize) {
        self.caret = at;
        self.focus = 0;
        self.reviewing_blank = None;
    }

    fn edit_query(&mut self, key: Key) {
        self.reviewing_blank = None;
        self.settings.show_start();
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
                self.caret = self.next_query_boundary();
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
                UI.search_empty()
            } else {
                ""
            },
        );
    }
    pub fn render(&self, c: &mut Canvas<'_>, width: u32, height: u32, scale: u32, focused: usize) {
        self.render_with_hover(c, width, height, scale, focused, None, None);
    }
    /// Desktop actions and Orbit, above the windows that the scene already drew.
    fn draw_desktop(
        &self,
        c: &mut Canvas<'_>,
        (width, height, scale): (u32, u32, u32),
        focused: usize,
        hovered: Option<usize>,
        backdrop: Option<(Rect, &[u32])>,
    ) {
        let s = scale as i32;
        let k = self.chrome();
        let pal = k.palette;
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let up = |size| (self.taller(size, scale) * scale / 2) as i32;
        let actions = self.desktop_actions(width, height, scale);
        if let Some(first) = actions[..3].iter().flatten().next() {
            let row = first.bounds;
            let label = UI.desktop();
            let title = self
                .desktop_title(row, scale)
                .filter(|_| c.bounds().intersects(self.desktop_row(width, scale)));
            if let Some(title) = title {
                c.text(
                    24 * s,
                    row.y + ((row.height - title.height()) / 2) as i32,
                    label,
                    title,
                    pal.text,
                );
            }
        }
        for action in actions.into_iter().flatten() {
            let r = action.bounds;
            if !r.intersects(c.bounds()) {
                continue;
            }
            let mid = r.y + r.height as i32 / 2;
            let fill = if self.pressed == Some(action.id) {
                k.dock_hover
            } else {
                k.dock_bar
            };
            c.rounded_rect(r, 14 * scale, fill);
            let stroke = if self.desktop_focus == Some(action.id) {
                4
            } else {
                1
            };
            c.stroke_rounded_rect(r, 14 * scale, stroke * scale, k.dock_accent);
            if action.id == desktop::DOCUMENT {
                let y = r.y - (small.height() + 6 * scale) as i32;
                c.text(r.x, y, UI.documents(), small, pal.text);
            }
            if action.id >= desktop::WINDOW {
                let y = mid - ((bold.height() + small.height() + 4 * scale) / 2) as i32;
                c.symbol(
                    Rect::new(r.x + 12 * s, mid - 12 * s, 24 * scale, 24 * scale),
                    action.icon,
                    k.dock_accent,
                );
                c.text(r.x + 44 * s, y, action.label, bold, k.dock_text);
                c.text(
                    r.x + 44 * s,
                    y + bold.height() as i32 + 4 * s,
                    action.description,
                    small,
                    k.dock_accent,
                );
                continue;
            }
            c.symbol(
                Rect::new(r.x + 16 * s, mid - 10 * s, 20 * scale, 20 * scale),
                action.icon,
                k.dock_accent,
            );
            let (x, y) = (r.x + 44 * s, mid - 10 * s - up(Size::Body));
            let whole = desktop::part(action.label, bold, r.width - 60 * scale);
            c.text(x, y, whole, bold, k.dock_text);
            if whole.len() < action.label.len() {
                c.text(x + bold.measure(whole) as i32, y, "…", bold, k.dock_text);
            }
        }
        if !Orbit::bounds(width, height, scale).intersects(c.bounds()) {
            return;
        }
        let states: [State; MAX_APPS] = core::array::from_fn(|i| {
            if self.closed[i] {
                State::Closed
            } else if self.minimized(i) && hovered == Some(i) {
                State::HiddenHovered
            } else if self.minimized(i) {
                State::Hidden
            } else if focused == i && !self.hidden[i] {
                State::Active
            } else if hovered == Some(i) {
                State::Hovered
            } else {
                State::Running
            }
        });
        Orbit::with_clock(
            width,
            height,
            scale,
            self.text_percent(),
            &self.closed[..self.app_count],
            self.clock_utc,
        )
        .with_unopened(self.unopened())
        .draw(
            c,
            backdrop,
            &states[..self.app_count],
            self.named_clock(),
            self.orbit_date(),
            k,
        );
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
        let body = self.font(Size::Body, Weight::Regular, scale);
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let title = self.font(Size::Title, Weight::Semibold, scale);
        let entry = self
            .entry_page()
            .then(|| self.draw_entry(c, width, height, scale, pal));
        c.fill_rect(Rect::new(0, 0, width, 44 * scale), pal.background);
        // The bar stays 44 high, which holds every size of its text.
        let up = |size| (self.taller(size, scale) * scale / 2) as i32;
        // A short screen with the keyboard open leaves no separate label row.
        let heading = if self.sign_in_form()
            && self.password_label_y(self.panel(width, height, scale), scale) < 44 * s
        {
            UI.password()
        } else if TRY {
            // The notices start at 300.
            try_text(|text| bold.measure(text) <= 268 * scale)
        } else {
            UI.product()
        };
        c.text(24 * s, 12 * s - up(Size::Body), heading, bold, pal.text);
        let user = self.wide(18) * scale;
        let right = ((width / scale) * scale) as i32 - 110 * s - user as i32;
        c.text(
            right - (self.wide(200) * scale) as i32,
            12 * s - up(Size::Small),
            self.network.label(),
            small,
            pal.muted,
        );
        if self.blocks_apps() {
            c.text(right, 10 * s - up(Size::Body), self.clock(), bold, pal.text);
        }
        c.symbol(
            Rect::new(
                width as i32 - 24 * s - user as i32,
                22 * s - user as i32 / 2,
                user,
                user,
            ),
            Symbol::User,
            pal.text,
        );
        if self.page == Page::Desktop {
            if let Some(board) = self.keyboard(width, height, scale) {
                board.draw(c, self.settings.theme(), self.pressed_key);
                return;
            }
            self.draw_desktop(c, (width, height, scale), focused, hovered, backdrop);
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
            let around = Rect::new(0, 44 * s, width, height - 44 * scale);
            if self.shows_desktop() {
                self.draw_desktop(c, (width, height, scale), focused, None, backdrop);
                let scrim = if self.settings.theme() == settings::Theme::Light {
                    light::COLOR_SCRIM
                } else {
                    dark::COLOR_SCRIM
                };
                c.translucent_rounded_rect(around, 0, opaque(scrim), (scrim >> 24) as u8);
            } else {
                c.fill_rect(around, pal.desktop_start);
            }
            pal
        });
        let p = self.panel(width, height, scale);
        if self.page == Page::Settings {
            self.settings.draw_with_caret(
                c,
                p,
                scale,
                self.settings_view(),
                (self.focus == 0).then_some(self.caret),
            );
            if !self.notice().is_empty() {
                let at = self.notice_bounds(p, scale);
                c.text(
                    at.x,
                    at.y,
                    self.notice(),
                    small,
                    settings::colors(self.settings.theme()).text,
                );
            }
            return;
        }
        if self.sign_in_form() {
            self.draw_sign_in(c, p, scale, pal, self.controls(width, height, scale));
            if let Some(card) = self.update_card(width, height, scale) {
                c.rounded_rect(card.bounds, 16 * scale, pal.surface);
                c.stroke_rounded_rect(card.bounds, 16 * scale, scale, pal.muted);
                for (at, (text, size, weight)) in card.lines.into_iter().zip(update_texts()) {
                    let font = self.font(size, weight, scale);
                    let step = settings::line_height(font, scale) * scale;
                    for (row, line) in settings::wrap(text, font, at.width).enumerate() {
                        c.text(
                            at.x,
                            at.y + (row as u32 * step) as i32,
                            line,
                            font,
                            pal.text,
                        );
                    }
                }
            }
            if let Some(board) = self.keyboard(width, height, scale) {
                board.draw(c, self.settings.theme(), self.pressed_key);
            } else {
                self.draw_footer(c, p, height, scale, k);
            }
            return;
        }
        if self.page == Page::Search {
            let close = search_close(p, scale);
            let sign = self.wide(20) * scale;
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
                Rect::new(x, close.y + 12 * s, 3 * scale, self.wide(21) * scale),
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
                Rect::new(
                    close.x + (close.width - sign) as i32 / 2,
                    close.y + (close.height - sign) as i32 / 2,
                    sign,
                    sign,
                ),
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
            c.text(p.x + 62 * s, p.y + 18 * s, UI.menu(), title, pal.text);
            let line = 68 * s + (self.taller(Size::Title, scale) * scale) as i32;
            c.fill_rect(Rect::new(p.x, p.y + line, p.width, scale), pal.border);
            let detail = self.menu_detail_bounds(p, scale);
            self.draw_text(c, detail, self.detail(), scale, pal.muted);
            if let Some(column) = self.menu_divider(p, scale) {
                let x = p.x + column as i32;
                c.fill_rect(
                    Rect::new(
                        x,
                        p.y + line,
                        scale,
                        p.height.saturating_sub(24 * scale + line as u32),
                    ),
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
                            p.y + line + s,
                            p.width - column - scale,
                            p.height.saturating_sub(25 * scale + line as u32),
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
                        top + 96 * s + (self.taller(Size::Title, scale) * scale) as i32,
                        label,
                        body,
                        pal.muted,
                    );
                }
            }
        } else if entry.is_some() {
            c.text(p.x + 12 * s, p.y + 16 * s, self.heading(), title, pal.text);
            let top = self.text_rows(p.width, scale).0;
            let at = Rect::new(
                p.x + 12 * s,
                p.y + (top * scale) as i32,
                p.width - 24 * scale,
                body.height(),
            );
            self.draw_text(c, at, self.detail(), scale, pal.muted);
        } else {
            c.rounded_rect(p, 12 * scale, pal.surface);
            let (top, _, down) = self.panel_rows(p, scale);
            let compact = self.compact_setup(p, scale, down);
            if !self.offers_more_time() {
                c.text(
                    p.x + 28 * s,
                    p.y + if self.compact_request(p, scale, down) {
                        4
                    } else if compact {
                        8
                    } else {
                        24
                    } * s,
                    self.heading(),
                    title,
                    pal.text,
                );
            }
            let at = Rect::new(
                p.x + 28 * s,
                p.y + (top * scale) as i32,
                p.width - 56 * scale,
                body.height(),
            );
            if !compact {
                self.draw_text(c, at, self.detail(), scale, pal.muted);
            }
            for (n, label) in self.lines().iter().enumerate() {
                self.draw_text(c, self.line_bounds(n, p, scale), label, scale, pal.text);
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
            let text_y = b.y + 12 * s + (b.height as i32 - 44 * s) / 2
                - (self.taller(Size::Body, scale) * scale) as i32 / 2;
            // Between the insertion point and the edge of the row.
            let caret_y = (b.y + 12 * s, b.y + b.height as i32 - 12 * s);
            let sign = self.wide(20) * scale;
            let (text_x, available) = input_area(b, sign, scale);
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
                draw_selected_result(c, b, scale, self.text_percent(), pal);
                // A filtered row number is not the app slot.
                let slot = match control.action {
                    20 | 21 => Some(usize::from(control.action - 20)),
                    128..=135 => Some(usize::from(control.action - 128)),
                    _ => None,
                };
                if let Some(index) = slot.filter(|&i| i < self.app_count) {
                    let status = self.window_status(index);
                    let end = small.measure(UI.enter_key()) + small.measure(status) + 44 * scale;
                    if body.measure(control.label) + 36 * scale + sign + end <= b.width {
                        c.text(
                            b.x + (b.width - end) as i32,
                            b.y + 13 * s - up(Size::Small) + (b.height as i32 - 44 * s) / 2,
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
                let typed_x = b.x + 12 * s + (self.wide(22) * scale) as i32;
                c.text(b.x + 12 * s, text_y, control.label, body, pal.muted);
                c.text(typed_x, text_y, typed, body, pal.text);
                if i == self.focus && enabled {
                    let caret = typed_x + 2 * s + body.measure(typed) as i32;
                    c.line(caret, caret_y.0, caret, caret_y.1, scale, pal.text);
                }
                continue;
            }
            let glyph = Rect::new(
                b.x + 12 * s,
                b.y + (b.height as i32 - sign as i32) / 2,
                sign,
                sign,
            );
            // Open Documents shares the Files action but remains a command.
            let app = match (self.page, control.action, control.icon) {
                (Page::Launcher | Page::Search, 128..=135, _) => {
                    Some(crate::apps::symbol((control.action - 128) as usize))
                }
                (_, 34, _) => Some(Symbol::Keyboard),
                (Page::Search, 20, Icon::Folder) => Some(Symbol::Files),
                (Page::Search, 21, _) => Some(Symbol::Calculator),
                (Page::Search, 11, Icon::Settings) => Some(Symbol::Settings),
                _ => None,
            };
            // The two sizes of a tile that fit a row.
            let large = self.wide(32) >= 40 && b.height >= 44 * scale;
            let tile = if large { 40 } else { 32 } * scale;
            if let Some(icon) = app.filter(|_| b.height >= 40 * scale) {
                c.app_tile(
                    Rect::new(b.x + 6 * s, b.y + (b.height - tile) as i32 / 2, tile, tile),
                    scale,
                    icon,
                    Rect::new(
                        b.x + 4 * s,
                        b.y + 2 * s,
                        tile + 8 * scale,
                        b.height - 4 * scale,
                    ),
                );
            } else {
                c.symbol(
                    glyph,
                    app.unwrap_or_else(|| control.icon.symbol()),
                    if primary { pal.accent_soft } else { pal.muted },
                );
            }
            if control.action == 34 {
                continue;
            }
            if self.page == Page::Users || self.page == Page::Search && i > 0 {
                let available = if self.selected_result(i) {
                    // Beside the hint for Enter.
                    available.saturating_sub(small.measure(UI.enter_key()) + 34 * scale)
                } else {
                    available
                };
                entry_label(c, text_x, text_y, control.label, body, pal.text, available);
                continue;
            }
            let secret = self.secret_len(control.action);
            if secret > 0 {
                // Masked entry: one dot per byte, clipped to the field.
                let dots = secret.min((available / (14 * scale)) as usize);
                for n in 0..dots as i32 {
                    let dot = Rect::new(
                        text_x + (2 + 14 * n) * s,
                        b.y + (b.height as i32 - 8 * s) / 2,
                        8 * scale,
                        8 * scale,
                    );
                    c.rounded_rect(dot, 4 * scale, pal.text);
                }
                if i == self.focus {
                    let caret = text_x + (6 + 14 * dots as i32) * s;
                    c.line(caret, caret_y.0, caret, caret_y.1, scale, pal.text);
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
                (label, cursor) = visible_input(label, cursor, body, available);
            }
            let placeholder = self.field_action(i).is_some() && typed.is_empty();
            c.text(
                text_x,
                text_y,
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
                let caret = text_x + 2 * s + body.measure(&label[..cursor]) as i32;
                c.line(caret, caret_y.0, caret, caret_y.1, scale, pal.text);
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
        // The word beside the lock grows upwards, to keep the place of the clock.
        let more = (self.taller(Size::Body, scale) * scale) as i32 / 2;
        let y = p.y + 8 * s;
        let body = self.font(Size::Body, Weight::Semibold, scale);
        let clock = Self::lock_font(width, height, scale);
        let lock = self.wide(17) * scale;
        c.icon(
            Rect::new(x, y + 10 * s - lock as i32 / 2, lock, lock),
            Icon::Lock,
            tone,
            scale,
        );
        c.text(x + 8 * s + lock as i32, y - more, UI.locked(), body, tone);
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
            c.text(x, top, UI.lock_welcome(), Font::display(scale == 2), bright);
        }
        let date_y = top + clock.height() as i32 + 11 * s;
        let date = self.font(Size::Title, Weight::Regular, scale);
        if self.clock_valid {
            c.text(x, date_y, self.lock_date.as_str(), date, bright);
            if self.settings.region.clock_zone() == settings::Zone::Utc {
                let font = self.font(Size::Small, Weight::Regular, scale);
                let offset = date.measure(self.lock_date.as_str()) + 16 * scale;
                let (dx, dy) = if offset + font.measure(UI.clock_utc()) + 24 * scale <= p.width {
                    (offset, 5 * scale)
                } else {
                    (0, date.height())
                };
                c.text(
                    x + dx as i32,
                    date_y + dy as i32,
                    UI.clock_utc(),
                    font,
                    tone,
                );
            }
        } else {
            // Larger letters reach the bright part of the wallpaper.
            let ink = if more > 0 { bright } else { tone };
            c.text(x, date_y, UI.clock_missing(), body, ink);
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
        let sign = self.wide(18) * scale;
        let start = x + ((b.width - body.measure(control.label) - 9 * scale - sign) / 2) as i32;
        let text_y = b.y + 12 * s + (b.height as i32 - 44 * s) / 2 - more;
        c.text(start, text_y, control.label, body, on);
        c.icon(
            Rect::new(
                start + body.measure(control.label) as i32 + 9 * s,
                b.y + (b.height as i32 - sign as i32) / 2,
                sign,
                sign,
            ),
            control.icon,
            on,
            scale,
        );
        pal
    }

    fn password_label_y(&self, panel: Rect, scale: u32) -> i32 {
        panel.y + ((76 + self.form_rows(scale)[0]) * scale) as i32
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
        let body = self.font(Size::Body, Weight::Regular, scale);
        let bold = self.font(Size::Body, Weight::Semibold, scale);
        let small = self.font(Size::Small, Weight::Regular, scale);
        let [label, ..] = self.form_rows(scale);
        let sign = self.wide(20);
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
            let room = (self.wide(384) * scale).min(p.width - 24 * scale) - 72 * scale;
            // The largest size that fits; a longer name ends in an ellipsis.
            let name = [38, 28]
                .map(|pixels| Font::name(pixels * scale))
                .into_iter()
                .find(|font| font.measure(self.heading()) <= room)
                .unwrap_or(self.font(Size::Title, Weight::Semibold, scale));
            entry_label(
                c,
                x + 72 * s,
                p.y + (68 + label as i32) * s - name.height() as i32,
                self.heading(),
                name,
                pal.text,
                room,
            );
        }
        let y = self.password_label_y(p, scale);
        if y >= 44 * s {
            c.text(x, y, UI.password(), bold, pal.text);
        }
        let mut line = |at: Rect, symbol, text: &str, ink| {
            c.symbol(
                square(at.x - ((8 + sign) * scale) as i32, at.y, sign),
                symbol,
                ink,
            );
            self.draw_text(c, at, text, scale, ink);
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
            let symbol = if self.counting_down() || notice == UI.checking() {
                Symbol::Clock
            } else if notice == UI.sign_in_ready() {
                Symbol::Check
            } else {
                Symbol::Warning
            };
            line(self.notice_bounds(p, scale), symbol, notice, pal.text);
        }
        for (i, control) in controls.into_iter().flatten().enumerate() {
            let (b, enabled) = (control.bounds, self.enabled(i));
            let radius = 10 * scale;
            let field = Rect::new(b.x, b.y, b.width + 48 * scale, b.height);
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
                4 => {}
                _ => {
                    // In line with the keyboard above it.
                    let inset = if i == FORGOT_ROW { 0 } else { 12 * s };
                    c.symbol(
                        square(
                            b.x + inset,
                            b.y + (b.height as i32 - (sign * scale) as i32) / 2,
                            sign,
                        ),
                        control.icon.symbol(),
                        ink,
                    );
                    c.text(
                        b.x + inset + 8 * s + (sign * scale) as i32,
                        text_y,
                        control.label,
                        body,
                        ink,
                    );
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
        let body = self.font(Size::Body, Weight::Regular, scale);
        if focused {
            let ring = Rect::new(
                b.x - 4 * s,
                b.y - 4 * s,
                b.width + 8 * scale,
                b.height + 8 * scale,
            );
            c.stroke_rounded_rect(ring, 14 * scale, 2 * scale, pal.accent);
        }
        let sign = self.wide(20) * scale;
        let icon = Rect::new(b.x + 12 * s, b.y + (b.height - sign) as i32 / 2, sign, sign);
        c.symbol(icon, control.icon.symbol(), pal.text);
        let y = b.y + (b.height as i32 - body.height() as i32) / 2;
        c.text(b.x + 20 * s + sign as i32, y, control.label, body, pal.text);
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
            let bottom = b.y + b.height as i32 - 12 * s;
            c.line(end, b.y + 12 * s, end, bottom, scale, pal.text);
        }
    }

    /// A text above the controls, in as many lines as `text_rows` counted.
    fn draw_text(&self, c: &mut Canvas<'_>, at: Rect, text: &str, scale: u32, ink: u32) {
        let body = self.font(Size::Body, Weight::Regular, scale);
        let line = self.text_step(body, scale) as i32;
        for (n, text) in self.wrapped(text, at.width, scale).enumerate() {
            c.text(at.x, at.y + n as i32 * line, text, body, ink);
        }
    }
    /// Where a person really signs in, the line names what that does not do yet.
    fn footer_text(&self) -> &'static str {
        if TRY {
            UI.try_nothing_kept()
        } else if self.broker.guest_allowed() {
            UI.guest_warning()
        } else {
            UI.sign_in_warning()
        }
    }
    fn draw_footer(&self, c: &mut Canvas<'_>, p: Rect, height: u32, scale: u32, k: Chrome) {
        let s = scale as i32;
        let pal = k.palette;
        let small = self.font(Size::Small, Weight::Regular, scale);
        if !self.notice().is_empty() && !self.sign_in_form() {
            let at = self.notice_bounds(p, scale);
            c.text(at.x, at.y, self.notice(), small, k.danger);
        }
        // The line is about signing in, which the recovery copy does not offer.
        if self.authenticated_session()
            || self.broker.recovery_copy()
            || self.reset != Reset::Off
            || (setup_field_page(self.page) && self.keyboard.is_some())
        {
            return;
        }
        if self.text_percent() > 100
            && !self.entry_page()
            && p.y + p.height as i32 > height as i32 - 44 * s
        {
            return; // The panel lies over it.
        }
        if self.shows_desktop() {
            // The warning of a session without an account stays readable over Orbit.
            let end = c.bounds().x + c.bounds().width as i32;
            let row = Rect::new(0, height as i32 - 44 * s, end as u32, 44 * scale);
            c.fill_rect(row, pal.desktop_start);
        }
        let sign = self.wide(16) * scale;
        c.icon(
            Rect::new(24 * s, height as i32 - 26 * s - sign as i32 / 2, sign, sign),
            Icon::Shield,
            pal.muted,
            scale,
        );
        c.text(
            36 * s + sign as i32,
            height as i32 - 34 * s - (self.taller(Size::Small, scale) * scale) as i32 / 2,
            self.footer_text(),
            small,
            pal.muted,
        );
    }
}

/// The desktop to try from a USB drive.
pub(crate) const TRY: bool = cfg!(feature = "try-session");
/// The longest text about that which fits. It is in the bar of every page, also beside open windows.
fn try_text(fits: impl Fn(&str) -> bool) -> &'static str {
    let whole = UI.try_nothing_kept();
    if fits(whole) {
        whole
    } else {
        UI.try_nothing_kept_short()
    }
}

/// The texts of the card, the strongest first.
pub(crate) fn update_texts() -> [(&'static str, Size, Weight); 2] {
    [
        (UI.updated(), Size::Body, Weight::Semibold),
        (UI.updated_keep(), Size::Body, Weight::Regular),
    ]
}

/// See [`Shell::update_card`].
#[derive(Clone, Copy)]
pub(crate) struct UpdateCard {
    pub bounds: Rect,
    pub lines: [Rect; 2],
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

fn input_area(bounds: Rect, sign: u32, scale: u32) -> (i32, u32) {
    (
        bounds.x + (24 * scale + sign) as i32,
        bounds.width.saturating_sub(52 * scale + sign),
    )
}

/// Keep the insertion point visible without editing the stored query.
pub(crate) fn visible_input(
    mut label: &str,
    mut cursor: usize,
    font: Font,
    available: u32,
) -> (&str, usize) {
    while cursor > 0 && font.measure(&label[..cursor]) > available {
        let first = label.chars().next().unwrap().len_utf8();
        cursor -= first;
        label = &label[first..];
    }
    while label.len() > cursor && font.measure(label) > available {
        label = &label[..label.char_indices().next_back().unwrap().0];
    }
    (label, cursor)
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
pub(crate) fn draw_selected_result(
    c: &mut Canvas<'_>,
    row: Rect,
    scale: u32,
    percent: u16,
    pal: Palette,
) {
    c.rounded_rect(row, 12 * scale, pal.accent_soft);
    c.stroke_rounded_rect(row, 12 * scale, 2 * scale, pal.accent);
    let font = Font::new(Size::Small, Weight::Regular, scale == 2).percent(percent);
    let width = font.measure(UI.enter_key()) + 16 * scale;
    let height = (font.height() + 4 * scale).max(24 * scale);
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
        UI.enter_key(),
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
        assert_eq!(shell.notice.as_str(), UI.closed());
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
    use crate::session::{BrokerTicket, RetryPolicy, AUTH_TIMEOUT_MS};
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
        /// Activation only sends, so a ticket is never refused at once.
        waits: bool,
        activations: usize,
        locks: usize,
        /// What asking for the accounts returns; `None` for no list.
        list: Option<Result<(), AuthFailure>>,
        update_trial: bool,
        recovery_copy: bool,
        recovery_start: bool,
        offers_recovery: bool,
        /// How often the page asked for a recovery start, and whether the desk was busy.
        recovery_asks: usize,
        busy: bool,
    }

    impl AuthBroker for PendingBroker {
        fn offers_recovery(&self) -> bool {
            self.offers_recovery
        }
        fn ask_recovery(&mut self) -> Result<(), AuthFailure> {
            self.recovery_asks += 1;
            match self.busy {
                true => Err(AuthFailure::Unavailable),
                false => Ok(()),
            }
        }
        fn recovery_start(&self) -> bool {
            self.recovery_start
        }
        fn update_trial(&self) -> bool {
            self.update_trial
        }
        fn recovery_copy(&self) -> bool {
            self.recovery_copy
        }
        fn list_accounts(&mut self) -> Result<(), AuthFailure> {
            self.list.unwrap_or(Err(AuthFailure::Unavailable))
        }
        fn method_available(&self, _: AccountId, method: AuthMethod) -> bool {
            method == AuthMethod::Password
        }

        fn begin(&mut self, _: AuthRequest, input: &[u8]) -> Result<(), AuthFailure> {
            self.attempts += 1;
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
                (Page::Capability, 1, UI.service_missing()),
                (Page::Search, 0, UI.search_empty()),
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
                    assert!(shell.notice().starts_with(UI.retry_prefix()));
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
                    assert!(shell.notice().starts_with(UI.retry_prefix()));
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
            assert!(shell.notice().starts_with(UI.retry_prefix()));
            // Reach Motion, Pointer size and Keep visible through Settings.
            for tabs in [9, 5, 1, 1] {
                for _ in 0..tabs {
                    type_key(&mut shell, PhysicalKey::Tab, KeyboardModifiers::default());
                }
                type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
                assert!(shell.notice().starts_with(UI.retry_prefix()));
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
        assert_eq!((shell.focus(), shell.notice()), (SUBMIT, UI.checking()));
        shell.auth_request().unwrap()
    }

    #[test]
    fn each_failure_has_its_own_text_and_keeps_the_screen_locked() {
        // The last column is the focus after the reply.
        for (failure, text, focus) in [
            (AuthFailure::Denied, UI.wrong_password(), 0),
            (AuthFailure::TimedOut, UI.sign_in_timeout(), 0),
            (AuthFailure::Cancelled, "", SUBMIT),
            (AuthFailure::Unavailable, UI.sign_in_unavailable(), SUBMIT),
            (AuthFailure::HardwareUnavailable, UI.sign_in_no_chip(), 0),
            (AuthFailure::ChipLocked(None), UI.sign_in_chip_locked(), 0),
            (
                AuthFailure::ChipLocked(NonZeroU16::new(17)),
                &std::format!("{}17", UI.sign_in_chip_wait()),
                0,
            ),
            (AuthFailure::DriveUnavailable, UI.drive_silent(), 0),
            (AuthFailure::RandomUnavailable, UI.no_random(), 0),
            // Another account may still be whole.
            (AuthFailure::RecordsDamaged, UI.sign_in_damaged(), SUBMIT),
            (AuthFailure::RecordsNewer, UI.sign_in_newer(), SUBMIT),
            (
                AuthFailure::HardwareRemoved,
                UI.sign_in_chip_removed(),
                SUBMIT,
            ),
            (
                AuthFailure::StartChanged,
                UI.sign_in_start_changed(),
                SUBMIT,
            ),
            (AuthFailure::ServiceFailure, UI.sign_in_failed(), SUBMIT),
            (AuthFailure::InvalidReply, UI.sign_in_failed(), SUBMIT),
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
                    AuthFailure::HardwareRemoved | AuthFailure::StartChanged => true,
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
        assert_eq!(shell.notice(), UI.sign_in_timeout());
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
        assert_eq!(shell.notice(), UI.sign_in_failed());
        // The person can start a new attempt.
        shell.focus = 0;
        submit_with_button(&mut shell);
        assert_eq!(shell.broker.attempts, 2);
    }

    #[test]
    fn a_repeated_refusal_is_a_new_change() {
        for (failure, text) in [
            (AuthFailure::Denied, UI.wrong_password()),
            (AuthFailure::ServiceFailure, UI.sign_in_failed()),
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
        assert_eq!(shell.notice(), UI.checking());

        // Nor does a key that the field did not take.
        let mut shell = Shell::new(true);
        shell.activate(3);
        for key in [PhysicalKey::Enter, PhysicalKey::A] {
            type_first_use(&mut shell, key);
            assert_eq!(shell.notice(), UI.sign_in_unavailable());
        }

        for (confirm, text) in [
            (PhysicalKey::A, UI.password_length()),
            (PhysicalKey::B, UI.password_mismatch()),
        ] {
            let mut shell = Shell::new(true);
            shell.open(Page::Password);
            for key in [PhysicalKey::A, PhysicalKey::Tab, confirm] {
                type_first_use(&mut shell, key);
                assert_eq!(shell.notice(), "");
            }
            type_first_use(&mut shell, PhysicalKey::Enter);
            assert_eq!(shell.notice(), text);
            // Only a repeat that differs leaves the first field, and typing takes the notice away.
            let kept = usize::from(text == UI.password_mismatch());
            assert_eq!((shell.secret.len, shell.confirm.len), (kept, 0));
            type_first_use(&mut shell, PhysicalKey::A);
            assert_eq!(shell.notice(), "");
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

    #[test]
    fn late_pins_never_turn_close_into_a_preference_or_drop_a_stable_press() {
        let (mut shell, request) = opening();
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        shell.open(Page::Settings);
        shell.settings.select(0);
        shell.settings.quick_action(SettingTarget::Quick);
        shell.settings.reset_personal(settings::PinState::Loading);
        let row = |s: &Shell<PendingBroker>, target: SettingTarget| {
            s.controls(1280, 720, 1)
                .into_iter()
                .flatten()
                .position(|c| c.action == target.action())
                .unwrap()
        };
        shell.focus = row(&shell, SettingTarget::Back);
        let before = shell.settings;
        shell.settings.pins[0] = SettingTarget::Theme.action();
        shell.settings.pin_state = settings::PinState::Ready;
        shell.reconcile_pin_focus(before);
        assert_eq!(shell.focus, row(&shell, SettingTarget::Back));

        shell.settings.quick_action(SettingTarget::EditPins);
        shell.settings.quick_action(SettingTarget::Pin(1));
        let target = SettingTarget::Pin(0);
        let b = shell.controls(1280, 720, 1)[row(&shell, target)]
            .unwrap()
            .bounds;
        let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
        shell.mouse(at, true, true, 1280, 720, 1);
        assert_eq!(shell.pressed, Some(target.action()));
        let before = shell.settings;
        shell.settings.pin_state = settings::PinState::Ready;
        shell.reconcile_pin_focus(before);
        shell.mouse(at, false, false, 1280, 720, 1);
        assert_eq!(shell.settings.pins(), &[SettingTarget::Motion.action()]);

        let edit = SettingTarget::EditPins;
        for state in [settings::PinState::Ready, settings::PinState::Failed] {
            let b = shell.controls(1280, 720, 1)[row(&shell, edit)]
                .unwrap()
                .bounds;
            let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
            shell.mouse(at, true, true, 1280, 720, 1);
            assert_eq!(shell.pressed, Some(edit.action()));
            let before = shell.settings;
            if state == settings::PinState::Failed {
                shell.settings.reset_personal(state);
            } else {
                shell.settings.pin_state = state;
            }
            shell.reconcile_pin_focus(before);
            assert_eq!(shell.pressed.is_some(), state == settings::PinState::Ready);
            shell.mouse(at, false, false, 1280, 720, 1);
            assert_eq!(shell.settings.pin_state, state);
        }
    }

    #[test]
    fn compact_pins_keep_the_last_row_reachable_until_binding_loss() {
        let (mut shell, request) = opening();
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        shell.open(Page::Settings);
        shell.settings.text_percent = 200;
        shell.settings.select(0);
        shell.settings.quick_action(SettingTarget::Quick);
        shell.settings.pins = settings::PINNABLE.map(|target| target.action());
        shell.settings.pin_state = settings::PinState::Saving;
        shell.focus = shell
            .settings
            .control_focus(SettingTarget::TimeZone, shell.settings_view())
            .unwrap();
        let press = |s: &mut Shell<PendingBroker>, target: SettingTarget| {
            let c = s.controls(800, 500, 1)[s.focus].unwrap();
            assert_eq!(c.action, target.action());
            let b = c.bounds;
            assert!(b.width > 0 && b.height > 0);
            let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
            assert!(at.0 < 800 && at.1 < 500);
            s.mouse(at, true, true, 800, 500, 1);
            assert_eq!(s.pressed, Some(target.action()));
            at
        };
        let before = shell.settings;
        shell.settings.pin_state = settings::PinState::Ready;
        shell.reconcile_pin_focus(before);
        let at = press(&mut shell, SettingTarget::TimeZone);
        let before = shell.settings;
        shell.settings.reset_personal(settings::PinState::Local);
        shell.reconcile_pin_focus(before);
        assert!(shell.pressed.is_none());
        shell.mouse(at, false, false, 800, 500, 1);
        assert_eq!(shell.settings.pins(), Settings::new().pins());
        press(&mut shell, SettingTarget::EditPins);
    }

    #[test]
    fn pin_action_announces_availability_under_one_stable_id() {
        use crate::scene::{sem1, Scene};
        use ui_core::semantics::{Node, States};

        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        scene.shell.open(Page::Settings);
        scene.shell.settings.select(0);
        scene.shell.settings.quick_action(SettingTarget::Quick);
        let edit = scene
            .shell
            .settings
            .control_focus(SettingTarget::EditPins, scene.shell.settings_view())
            .unwrap();
        let id = scene.shell.control_id(edit);
        scene.shell.focus = edit;
        for (state, label, enabled) in [
            (settings::PinState::Loading, UI.pins_loading(), false),
            (settings::PinState::Failed, UI.pins_reload(), true),
            (settings::PinState::Ready, UI.edit_pins(), true),
        ] {
            scene.shell.settings.pin_state = state;
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            let node = nodes[..count].iter().find(|node| node.id == id).unwrap();
            assert_eq!(node.label, label);
            assert!(node.states.contains(States::FOCUSED));
            assert_eq!(node.states.contains(States::ENABLED), enabled);
        }
    }

    #[test]
    fn loading_pins_skip_edit_until_edit_or_reload_is_available() {
        let (mut shell, request) = opening();
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        shell.open(Page::Settings);
        shell.settings.select(0);
        shell.settings.quick_action(SettingTarget::Quick);
        shell.settings.reset_personal(settings::PinState::Loading);
        let row = |target| {
            shell
                .settings
                .control_focus(target, shell.settings_view())
                .unwrap()
        };
        let edit = row(SettingTarget::EditPins);
        let next = row(SettingTarget::Notifications);
        assert!(!shell.enabled(edit));
        let modifiers = KeyboardModifiers::default();
        shell.focus = edit - 1;
        type_key(&mut shell, PhysicalKey::Tab, modifiers);
        assert_eq!(shell.focus, next);
        let b = shell.controls(1280, 720, 1)[edit].unwrap().bounds;
        assert!(b.width > 0 && b.height > 0);
        let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
        for down in [true, false] {
            shell.mouse(at, down, down, 1280, 720, 1);
            assert!(shell.pressed.is_none());
            assert_eq!(shell.focus, next);
            assert_eq!(shell.settings.pin_state, settings::PinState::Loading);
        }
        for state in [settings::PinState::Ready, settings::PinState::Failed] {
            let before = shell.settings;
            shell.settings.pin_state = state;
            shell.reconcile_pin_focus(before);
            assert!(shell.enabled(edit));
            shell.focus = edit - 1;
            type_key(&mut shell, PhysicalKey::Tab, modifiers);
            assert_eq!(shell.focus, edit);
        }
        type_key(&mut shell, PhysicalKey::Enter, modifiers);
        assert_eq!(shell.settings.pin_state, settings::PinState::Loading);
        assert!(!shell.enabled(edit));
    }

    #[test]
    fn personal_pins_require_the_open_authenticated_account() {
        let (mut shell, request) = opening();
        assert!(!shell.accepts_pin_user(1));
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(!shell.accepts_pin_user(1));
        assert!(shell.finish_unlock());
        assert!(shell.accepts_pin_user(1));
        assert!(!shell.accepts_pin_user(2));
        shell.open(Page::Settings);
        assert!(shell.accepts_pin_user(1));
        shell.lock();
        assert!(!shell.accepts_pin_user(1));
    }

    #[test]
    fn a_granted_ticket_that_fails_returns_to_entry() {
        for scenario in 0..3 {
            let (mut shell, text) = if scenario == 0 {
                let mut shell = entry();
                shell.broker.refuse_ticket = Some(AuthFailure::ServiceFailure);
                let request = submit_with_button(&mut shell);
                assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
                (shell, UI.sign_in_failed())
            } else {
                let (mut shell, request) = opening();
                assert!(!shell.finish_unlock());
                if scenario == 1 {
                    let reply = BrokerReply::denied(request, AuthFailure::ServiceFailure);
                    assert!(shell.broker_reply(reply));
                    (shell, UI.sign_in_failed())
                } else {
                    assert!(!shell.advance_time(AUTH_TIMEOUT_MS - 1));
                    assert!(shell.advance_time(AUTH_TIMEOUT_MS));
                    assert!(!shell.broker_reply(BrokerReply::opened(request)));
                    (shell, UI.sign_in_timeout())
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
            (Page::Auth, UI.sign_in_failed())
        );
        let mut shell = entry();
        let request = submit_with_button(&mut shell);
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert_eq!(
            (shell.page(), shell.notice()),
            (Page::Auth, UI.sign_in_failed())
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

    // The desktop to try has its own line there.
    #[cfg(not(feature = "try-session"))]
    #[test]
    fn account_and_guest_lock_labels_follow_the_open_session() {
        use nieuw_os_graphics::probe;
        let (mut account, request) = opening();
        assert!(account.broker_reply(BrokerReply::opened(request)));
        assert!(account.finish_unlock());
        let mut guest = Shell::new(false);
        guest.open(Page::Users);
        guest.activate(2);
        guest.activate(5);
        assert!(guest.finish_unlock());

        fn check<B: AuthBroker>(shell: &mut Shell<B>, page: Page, expected: &str, warning: bool) {
            shell.open(page);
            let controls = shell.controls(1280, 720, 1);
            let action = controls.iter().flatten().find(|c| c.action == 4).unwrap();
            assert_eq!(action.label, expected);
            let mut pixels = std::vec![0; 1280*720];
            let texts = probe::record(|| {
                let mut canvas = Canvas::new(Rect::new(0, 0, 1280, 720), &mut pixels).unwrap();
                shell.render(&mut canvas, 1280, 720, 1, 0);
            });
            assert_eq!(texts.iter().any(|t| t.text == UI.guest_warning()), warning);
            if page == Page::Session {
                let detail = if warning {
                    UI.public_session()
                } else {
                    shell.account_name()
                };
                assert_eq!(shell.detail(), detail);
                assert!(texts.iter().any(|t| t.text == detail));
            }
        }
        for page in [Page::Session, Page::Search] {
            check(&mut account, page, UI.lock(), false);
            check(
                &mut guest,
                page,
                if page == Page::Session {
                    UI.cover_preview()
                } else {
                    UI.cover_screen()
                },
                true,
            );
        }
        // From Search the first press only opens Session; the account stays signed in.
        account.activate(4);
        assert_eq!(account.page(), Page::Session);
        assert!(account.flow.identity().is_some());
        account.activate(4);
        assert_eq!(account.page(), Page::Lock);
        assert!(account.flow.identity().is_none());
    }

    #[test]
    fn first_sign_in_leaves_files_visible_and_respects_later_window_choices() {
        let (mut shell, request) = opening();
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        assert!(!shell.minimized(0));
        assert!(shell.minimized(1) && !shell.closed[1]);
        assert_eq!(shell.unopened(), 1);

        shell.reveal(1);
        assert_eq!(shell.unopened(), 0);
        shell.lock();
        type_key(&mut shell, PhysicalKey::Enter, KeyboardModifiers::default());
        let request = submit_with_button(&mut shell);
        assert!(shell.broker_reply(BrokerReply::granted(request, ticket())));
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        assert!(!shell.minimized(1));

        let (mut shell, request) = opening();
        shell.run[0] = Run::Ended;
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        assert!(!shell.minimized(1));
    }

    #[test]
    fn windows_counts_only_what_a_person_opened_or_can_see() {
        let (mut shell, request) = opening();
        assert!(shell.configure_apps(5));
        shell.run[..5].fill(Run::Running);
        assert!(shell.broker_reply(BrokerReply::opened(request)));
        assert!(shell.finish_unlock());
        let count = |shell: &Shell<_, _>| {
            Orbit::with_apps(1920, 1080, 1, 100, &shell.closed[..5])
                .with_unopened(shell.unopened())
                .window_count()
        };
        assert_eq!(count(&shell), "1");
        assert!((1..5).all(|i| shell.minimized(i) && !shell.closed[i]));
        shell.reveal(3);
        assert_eq!(count(&shell), "2");
        // A minimized window stays open, and an app that ended was never one.
        shell.hidden[3] = true;
        assert_eq!(count(&shell), "2");
        shell.closed[4] = true;
        assert_eq!(count(&shell), "2");
        // Showing the desktop closes nothing.
        assert!(shell.toggle_desktop());
        assert_eq!(count(&shell), "2");
        assert!((0..5).all(|i| shell.is_window(i) == [0, 3].contains(&i)));
    }

    /// The desktop from a USB drive has no account and shows Calculator beside Files.
    #[test]
    fn a_session_without_an_account_counts_the_same_only_where_people_try_it() {
        fn enter(shell: &mut Shell) {
            shell.open(Page::Users);
            shell.activate(2);
            shell.activate(5);
            assert!(shell.finish_unlock());
        }
        let mut shell = Shell::new(false);
        assert!(shell.configure_apps(5));
        shell.run[..5].fill(Run::Running);
        enter(&mut shell);
        let windows = |shell: &Shell<_, _>| (0..5).filter(|&i| shell.is_window(i)).count();
        assert_eq!(windows(&shell), if TRY { 2 } else { 5 });
        shell.reveal(3);
        shell.lock();
        enter(&mut shell);
        assert!(shell.is_window(3) && !shell.minimized(3), "a lock keeps it");
        assert_eq!(windows(&shell), if TRY { 3 } else { 5 });
    }

    #[test]
    fn the_overview_and_alt_tab_show_the_windows_that_are_counted() {
        let mut scene = crate::scene::Scene::with_apps(1920, 1080, 1, &[1, 2, 3, 4, 5]).unwrap();
        scene.shell.open(Page::Desktop);
        let shown = |scene: &crate::scene::Scene| {
            (0..5)
                .filter(|&i| scene.switcher_card(i).width != 0)
                .collect::<std::vec::Vec<_>>()
        };
        assert_eq!(shown(&scene), [0, 1, 2, 3, 4]);
        for index in 1..5 {
            scene.shell.hidden[index] = true;
            scene.shell.unopened[index] = true;
        }
        assert_eq!(shown(&scene), [0]);
        assert!(scene.switcher_preview(2).is_err());
        // The button in Orbit still reaches the app, and then it is a window.
        assert_ne!(scene.task_button(2).width, 0);
        scene.shell.reveal(2);
        assert_eq!(shown(&scene), [0, 2]);
        scene.cycle().unwrap();
        assert_eq!(scene.focused, 2);
        scene.cycle().unwrap();
        assert_eq!(scene.focused, 0);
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
        assert_eq!(shell.notice(), UI.sign_in_unavailable());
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
        assert_eq!(shell.notice(), UI.sign_in_unavailable());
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
            assert_eq!(shell.notice(), UI.sign_in_unavailable());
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
        assert_eq!(scene.shell.notice(), UI.storage_busy());
        assert!(scene.prepare_session_stop(1).unwrap());
        assert_eq!(scene.shell.page(), Page::Auth);
        // The disk refused a write: the warning comes here too, and a second request goes on.
        assert!(!scene.prepare_session_stop(2).unwrap());
        assert_eq!(scene.shell.page(), Page::Auth);
        assert_eq!(scene.shell.notice(), UI.storage_unconfirmed());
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
        assert_eq!(scene.shell.notice(), UI.app_stop_timeout());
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
        assert_eq!(scene.shell.notice(), UI.app_stop_timeout());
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
        assert_eq!(shell.notice(), UI.storage_unconfirmed());
        assert!(!shell.counting_down());
        assert!(!shell.set_settings_notice(UI.no_settings()));
        assert!(shell.storage_allows_stop(2));
        shell.app_stop_refused();
        assert!(!shell.set_settings_notice(UI.no_settings()));
        assert!(!shell.advance_time(30_999));
        assert_eq!(shell.notice(), UI.app_stop_locked());
        // Then the wait shows again, and its end is never late.
        assert!(shell.advance_time(31_000));
        assert!(shell.notice().starts_with(UI.retry_prefix()));
        assert!(!shell.storage_allows_stop(0));
        shell.advance_time(60_000);
        assert_eq!(shell.notice(), UI.sign_in_ready());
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
                    assert!(b.x as u32 > 52 * s + warning.measure(scene.shell.footer_text()));
                    assert!(controls.iter().all(|c| c.0 == action || !c.1.intersects(b)));
                    let hit = (b.x as u32 + 5, b.y as u32 + 5);
                    scene.shell.mouse(hit, true, true, w, h, s);
                    let effect = scene.shell.mouse(hit, false, false, w, h, s);
                    assert_eq!(effect.command, command);
                }
                // Files is open and may have unsaved work behind the page.
                assert!(!scene.shell.closed[0]);
                assert!(!scene.prepare_session_stop(0).unwrap());
                assert_eq!(scene.shell.notice(), UI.storage_busy());
                assert!(scene.prepare_session_stop(1).unwrap());
                assert_eq!(scene.shell.notice(), "");
                assert!(!scene.prepare_session_stop(2).unwrap());
                assert_eq!(scene.shell.notice(), UI.storage_unconfirmed());
                assert!(scene
                    .stop_refused(
                        false,
                        &mut Damage::new(w, h).unwrap(),
                        [&mut None, &mut None],
                        &mut [],
                        &mut Broker::new()
                    )
                    .unwrap());
                assert_eq!(scene.shell.notice(), UI.app_stop_locked());
                assert_eq!(scene.shell.page(), page);
                assert!(scene.shell.blocks_apps());
            }
        }
    }

    #[test]
    fn a_start_that_tries_an_update_says_so_until_somebody_signed_in() {
        use nieuw_os_graphics::probe;
        for (w, h, s) in [
            (800, 500, 1),
            (1024, 768, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1920, 1080, 2),
        ] {
            let mut shell = entry();
            assert!(shell.update_card(w, h, s).is_none());
            assert_eq!(shell.detail(), UI.device_started());
            shell.broker.update_trial = true;
            assert_eq!(shell.detail(), UI.after_update());
            for theme in [
                settings::Theme::Dark,
                settings::Theme::Light,
                settings::Theme::Contrast,
            ] {
                shell.settings.set_theme(theme);
                let card = shell.update_card(w, h, s).expect("there is room");
                let b = card.bounds;
                let (right, bottom) = (b.x + b.width as i32, b.y + b.height as i32);
                assert!(right <= w as i32 && b.y >= 44 * s as i32);
                assert!(bottom <= power_area(w, h, s).y);
                for control in shell.controls(w, h, s).iter().flatten() {
                    assert!(!control.bounds.intersects(b), "{}", control.label);
                }
                let mut pixels = std::vec![0; (w * h) as usize];
                let texts = probe::record(|| {
                    let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, s, 0);
                });
                let all: std::string::String = texts.iter().map(|t| t.text.clone() + " ").collect();
                for (text, ..) in update_texts() {
                    assert!(all.contains(text), "{text}: {all}");
                }
            }
            shell.last_open = shell.local_account();
            assert!(shell.update_card(w, h, s).is_none());
            assert_eq!(shell.detail(), UI.signed_out());
        }
    }

    #[test]
    fn the_card_about_an_update_never_covers_a_reason_or_a_warning() {
        let mut shown = [0; 2];
        for (w, h, s) in [
            (800, 600, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1920, 1080, 2),
        ] {
            for percent in [100, 125, 150, 175, 200] {
                let mut shell = entry();
                shell.broker.update_trial = true;
                shell.settings.text_percent = percent;
                shell.notice.set("");
                let alone = shell.update_card(w, h, s);
                shown[0] += usize::from(alone.is_some());
                for text in [
                    UI.storage_unconfirmed(),
                    UI.sign_in_chip_locked(),
                    UI.sign_in_no_chip(),
                    UI.sign_in_damaged(),
                ] {
                    shell.notice.set(text);
                    let notice = shell.notice_bounds(shell.panel(w, h, s), s);
                    let card = shell.update_card(w, h, s);
                    shown[1] += usize::from(card.is_some());
                    if let Some(card) = card {
                        assert!(!card.bounds.intersects(notice), "{w} {percent} {text}");
                    } else if let Some(card) = &alone {
                        assert!(card.bounds.intersects(notice), "{w} {percent} {text}");
                    }
                }
            }
        }
        assert!(shown.iter().all(|&n| n > 0), "{shown:?}");
    }

    #[test]
    fn the_card_about_an_update_is_a_group_with_its_texts() {
        use crate::scene::{sem1, Scene};
        use ui_core::semantics::{Node, Role};
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        scene.shell.flow = entry().flow;
        scene.shell.form_in_test = true;
        scene.shell.open(Page::Auth);
        for update in [false, true] {
            scene.shell.update_in_test = update;
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = scene.sem1_nodes(&mut nodes).unwrap();
            let nodes = &nodes[..count];
            let group = nodes.iter().find(|node| node.id == sem1::UPDATE);
            assert_eq!(
                group.map(|node| node.label),
                update.then_some(UI.after_update_group())
            );
            let texts = nodes
                .iter()
                .filter(|node| node.parent == sem1::UPDATE && node.role == Role::Text);
            let expected = update_texts().map(|(text, ..)| text);
            assert!(texts
                .map(|n| n.label)
                .eq(expected.into_iter().filter(|_| update)));
        }
    }

    #[test]
    fn the_recovery_copy_shows_one_page_that_only_restarts_or_shuts_down() {
        use nieuw_os_graphics::probe;
        for (w, h, s) in [
            (800, 500, 1),
            (1024, 768, 1),
            (1280, 720, 1),
            (1920, 1080, 2),
        ] {
            for percent in [100, 150, 200] {
                let mut shell = entry();
                shell.settings.text_percent = percent;
                shell.broker.recovery_copy = true;
                // The person was typing when the answer came.
                shell.broker.recovery_copy = false;
                type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
                assert_eq!(shell.flow.password_len(), 1);
                shell.broker.recovery_copy = true;
                let form = shell.controls(w, h, s);
                assert!(form.iter().flatten().all(|c| matches!(c.action, 12 | 13)));
                assert!((0..8).all(|index| shell.field(index).is_none()));
                assert!(shell.show_recovery_copy());
                assert_eq!((shell.flow.password_len(), shell.focus), (0, 3));
                assert!(shell.local_account().is_none());
                assert!(!shell.show_recovery_copy());
                for page in [Page::Lock, Page::Users, Page::Welcome, Page::Desktop] {
                    shell.open(page);
                    assert!(shell.ended(), "{page:?}");
                }
                type_key(
                    &mut shell,
                    PhysicalKey::Escape,
                    KeyboardModifiers::default(),
                );
                assert!(shell.ended());
                assert_eq!(shell.heading(), UI.system_damaged());
                assert_eq!(shell.detail(), UI.system_damaged_why());
                assert_eq!(shell.notice(), "");
                // Nothing to type in, and no control that a stray key presses.
                assert!((0..8).all(|index| shell.field(index).is_none()));
                let controls = shell.controls(w, h, s);
                let actions = controls.iter().flatten().map(|c| c.action);
                assert!(actions.eq([13, 12]));
                assert!(controls[shell.focus].is_none());
                let p = shell.panel(w, h, s);
                let mut pixels = std::vec![0; (w * h) as usize];
                let texts = probe::record(|| {
                    let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, s, 0);
                });
                let all: std::string::String = texts.iter().map(|t| t.text.clone() + " ").collect();
                assert!(all.contains(UI.system_damaged()), "{all}");
                let words = |text: &str| {
                    text.split_whitespace()
                        .collect::<std::vec::Vec<_>>()
                        .join(" ")
                };
                assert!(words(&all).contains(UI.system_damaged_why()), "{all}");
                // The bar of the start that tries the desktop says the same, and only the bar.
                let said = all.matches(shell.footer_text()).count();
                assert!(said <= usize::from(TRY), "{all}");
                // The text ends above the first button, and both are on the screen.
                let rows = shell.wrapped(shell.detail(), p.width - 24 * s, s).count() as u32;
                let font = shell.font(Size::Body, Weight::Regular, s);
                let top = p.y + (shell.text_rows(p.width, s).0 * s) as i32;
                let end = top + (rows * settings::line_height(font, s) * s) as i32;
                let [restart, stop] = [0, 1].map(|i| controls[i].unwrap().bounds);
                assert!(end <= restart.y, "{w} {percent}: {end} {}", restart.y);
                assert!(p.y >= 0, "{w} {percent}: {}", p.y);
                for text in [UI.storage_busy(), UI.storage_unconfirmed()] {
                    shell.notice.set(text);
                    let at = shell.notice_bounds(shell.panel(w, h, s), s);
                    assert!(at.y >= stop.y + stop.height as i32, "{w} {percent}");
                    assert!(at.y + at.height as i32 <= h as i32, "{w} {percent}: {at:?}");
                }
            }
        }
    }

    #[test]
    fn a_start_that_installs_keeps_its_own_page() {
        let mut shell = entry();
        shell.connect_installer(720, 1);
        shell.broker.recovery_copy = true;
        assert!(!shell.show_recovery_copy());
        assert_eq!(shell.page(), Page::Installer);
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

    // The desktop to try has its own line there.
    #[cfg(not(feature = "try-session"))]
    #[test]
    fn the_line_below_a_sign_in_promises_nothing_about_files() {
        let id = AccountId::new(1).unwrap();
        for up in [true, false] {
            let shell =
                Shell::with_services(true, OneAccount { id, up }, UnavailableEnrolment, &[]);
            assert_eq!(shell.footer_text(), UI.sign_in_warning());
        }
        assert_eq!(Shell::new(true).footer_text(), UI.guest_warning());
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
            assert_eq!(shell.notice(), UI.method_unavailable());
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
        assert_eq!(shell.notice(), UI.sign_in_timeout());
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
            let left = std::format!("{}{seconds}{}", UI.retry_prefix(), UI.retry_suffix());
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
        assert_eq!(shell.notice(), UI.sign_in_ready());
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
        assert!(shell.notice().starts_with(UI.retry_prefix()));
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
            std::format!("{}6{}", UI.retry_prefix(), UI.retry_suffix())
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
                        UI.sign_in_paused()
                    } else {
                        UI.sign_in_ready()
                    });
                    assert_eq!(spoken.last(), Some(&node.label));
                }
            }
        }
        assert_eq!(spoken, [UI.sign_in_paused(), UI.sign_in_ready()]);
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
            let open = shell.controls(w, h, s)[4].unwrap();
            assert_eq!(open.label, UI.on_screen_keyboard());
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
            assert_eq!(shell.notice(), UI.checking());
            // The answer is awaited: no key counts.
            press_key(&mut shell, Key::Text('?'), size);
            press_key(&mut shell, Key::Search, size);
            assert_eq!(shell.broker.attempts, 1);
        }
    }

    #[cfg(feature = "try-session")]
    #[test]
    fn the_desktop_to_try_says_on_every_page_that_nothing_is_kept() {
        use nieuw_os_graphics::probe;
        for s in [1, 2] {
            for percent in [100, 125, 150, 200] {
                for page in [Page::Lock, Page::Session, Page::Search, Page::Desktop] {
                    let mut shell = Shell::new(true);
                    shell.settings.text_percent = percent;
                    shell.open(page);
                    let (w, h) = (800 * s, 500 * s);
                    let mut pixels = std::vec![0; (w*h) as usize];
                    let mut texts = probe::record(|| {
                        let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                        shell.render(&mut canvas, w, h, s, 0);
                    });
                    let said = texts.iter().find(|t| {
                        [UI.try_nothing_kept(), UI.try_nothing_kept_short()]
                            .contains(&t.text.as_str())
                            && t.ink.y < 44 * s as i32
                    });
                    let said = said.unwrap_or_else(|| panic!("{s} {percent} {page:?}: {texts:?}"));
                    assert_eq!(said.lost, 0);
                    assert!(said.ink.x + said.ink.width as i32 <= 300 * s as i32);
                    let at = |t: &probe::Drawn| t.ink.y >= (h - 44 * s) as i32;
                    let line = texts.last().is_some_and(at);
                    // Larger text needs the panel over the line; the bar still says it.
                    assert!(
                        line || percent > 100 || !shell.shows_desktop(),
                        "{s} {page:?}"
                    );
                    if shell.shows_desktop() && line {
                        // The line at the bottom covers the dimmed Orbit with a row of its own.
                        let line = texts.pop().unwrap();
                        assert_eq!(line.text, UI.try_nothing_kept());
                        assert!(
                            probe::faults(std::slice::from_ref(&line)).is_empty(),
                            "{line:?}"
                        );
                        let orbit = Orbit::bounds(w, h, s);
                        texts.retain(|t| !(at(t) && orbit.intersects(t.ink)));
                    }
                    assert!(probe::overlaps(&texts).is_empty(), "{s} {percent} {page:?}");
                }
            }
        }
    }

    #[test]
    fn enlarged_sign_in_actions_are_visible_and_separate() {
        for s in [1, 2] {
            for percent in [125, 150, 200] {
                let mut shell = entry();
                shell.settings.text_percent = percent;
                let rows = shell.controls(800 * s, 500 * s, s);
                assert!(rows[..7].iter().all(Option::is_some));
                for (i, control) in rows.iter().enumerate() {
                    let Some(c) = control else { continue };
                    let r = c.bounds;
                    assert!(
                        r.y >= 44 * s as i32 && r.y + r.height as i32 <= 500 * s as i32,
                        "{percent} {i} {r:?}"
                    );
                    assert!(
                        r.x >= 0 && r.x + r.width as i32 <= 800 * s as i32,
                        "{percent} {i} {r:?}"
                    );
                    for other in rows[..i].iter().flatten() {
                        assert!(
                            !other.bounds.intersects(r),
                            "{percent} {i} {r:?} {:?}",
                            other.bounds
                        );
                    }
                }
                shell.caps_lock = true;
                shell.notice.set(UI.sign_in_chip_removed());
                for board in [false, true] {
                    if board {
                        shell.activate(34);
                        let board = shell.keyboard(800 * s, 500 * s, s).unwrap().bounds();
                        for row in shell.controls(800 * s, 500 * s, s).iter().flatten() {
                            let r = row.bounds;
                            assert!(
                                r.y >= 44 * s as i32 && r.y + r.height as i32 <= board.y,
                                "{percent} {r:?} {board:?}"
                            );
                        }
                    }
                    use nieuw_os_graphics::probe;
                    let (w, h) = (800 * s, 500 * s);
                    let mut pixels = std::vec![0; (w*h) as usize];
                    let texts = probe::record(|| {
                        let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                        shell.render(&mut canvas, w, h, s, 0);
                    });
                    assert!(texts.iter().any(|t| t.text == UI.password()));
                    assert!(board || texts.iter().any(|t| t.text == shell.footer_text()));
                    let faults = probe::overlaps(&texts);
                    assert!(faults.is_empty(), "{percent} {board}: {faults:?}");
                    for t in texts {
                        assert_eq!(t.lost, 0, "{percent} {board}: {:?}", t.text);
                    }
                }
            }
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
            assert!(before.contains(UI.private_typing()) && before.contains(UI.unlock()));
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
                    UI.wrong_password(),
                    UI.sign_in_chip_removed(),
                    UI.caps_lock_on(),
                ] {
                    shell.notice.set(notice);
                    let all = Rect::new(0, 0, w, h);
                    let mut pixels = std::vec![0; (w * h) as usize];
                    let texts = probe::record(|| {
                        let mut canvas = Canvas::new(all, &mut pixels).unwrap();
                        shell.render(&mut canvas, w, h, s, 0);
                    });
                    assert!(texts.iter().any(|t| t.text == UI.password()));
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
            assert!(title.measure(UI.local_profile()) <= 312 * scale);
            for text in [
                UI.wrong_password(),
                UI.enter_password(),
                UI.checking(),
                UI.sign_in_timeout(),
                UI.sign_in_failed(),
                UI.sign_in_ready(),
                UI.caps_lock_on(),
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
        assert_eq!(shell.lines()[0], UI.caps_lock_on());
        assert!(press(&mut shell, KeyboardModifiers::default()));
        assert_eq!(shell.lines()[0], "");
        press(&mut shell, caps);
        shell.open(Page::Users);
        assert_eq!(shell.lines(), [""; 4]);
    }

    #[test]
    fn the_line_above_the_name_says_why_the_password_is_asked() {
        let mut shell = entry();
        assert_eq!(shell.detail(), UI.device_started());
        // No PIN exists yet, so the form does not promise one.
        assert_eq!(shell.lines(), ["", "", UI.keyboard_layout(), ""]);
        shell.broker.waits = true;
        let request = submit_with_button(&mut shell);
        shell.broker_reply(BrokerReply::granted(request, ticket()));
        shell.broker_reply(BrokerReply::opened(request));
        assert!(shell.finish_unlock());
        shell.lock();
        shell.activate(1);
        assert_eq!((shell.page(), shell.detail()), (Page::Auth, UI.locked()));
        shell.activate(1);
        for (id, reason) in [(1, UI.signed_out()), (2, UI.not_signed_in())] {
            let account = Account::LocalUser(AccountId::new(id).unwrap());
            shell.flow.select_account(account).unwrap();
            shell.open(Page::Auth);
            assert_eq!(shell.detail(), reason);
        }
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
            (0, Page::Password, UI.set_password()),
            (7, Page::Password, UI.password_length()),
            (8, Page::Storage, ""),
            (128, Page::Storage, ""),
            (129, Page::Password, UI.password_length()),
            (140, Page::Password, UI.password_length()),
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
            if notice == UI.password_length() {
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
        let back = (4, String::from(UI.back_to_lock()));
        // While the list is read, nobody is offered; no guest either.
        let mut shell = list_shell();
        assert_eq!(rows(&shell), std::slice::from_ref(&back));
        assert_eq!(shell.notice(), UI.checking());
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
        assert_eq!(rows(&shell), [(15, UI.new_profile().into()), back.clone()]);

        // Not read is not none: no first use, a new attempt and no guest.
        for silent in [false, true] {
            let mut shell = list_shell();
            assert!(if silent {
                shell.advance_time(LIST_MS)
            } else {
                shell.accounts_reply(None)
            });
            assert_eq!(rows(&shell), [(35, UI.read_again().into()), back.clone()]);
            assert_eq!(shell.notice(), UI.accounts_unread());
            assert!(!shell.accounts_reply(Some(&[])));
            type_first_use(&mut shell, PhysicalKey::Enter);
            assert_eq!(shell.notice(), UI.checking());
            assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
            assert_eq!(rows(&shell)[0], (30, "Anna".into()));
        }
        for (why, text) in [
            (Unread::Unknown, UI.accounts_unread()),
            (Unread::Drive, UI.drive_silent()),
            (Unread::Damaged, UI.sign_in_damaged()),
            (Unread::Newer, UI.sign_in_newer()),
        ] {
            let mut shell = list_shell();
            assert!(shell.accounts_unknown(why));
            assert_eq!((shell.notice(), rows(&shell)[0].0), (text, 35));
            assert!(!shell.accounts_unknown(why), "nobody asked");
            for settings in [UI.no_settings(), UI.settings_defaulted(), ""] {
                assert!(!shell.set_settings_notice(settings));
            }
        }
        // A service that cannot even take the question.
        let mut shell = list_shell();
        shell.broker.list = Some(Err(AuthFailure::ServiceFailure));
        shell.open(Page::Users);
        assert_eq!(rows(&shell)[0].0, 35);
    }

    #[test]
    fn enlarged_controls_leave_room_for_power_and_recovery_errors() {
        for scale in [1, 2] {
            let (w, h) = (800 * scale, 500 * scale);
            let mut users = list_shell();
            users.settings.text_percent = 200;
            assert!(users.accounts_reply(Some(&[listed(1, "A"), listed(2, "B"), listed(3, "C")])));
            let mut copy = Shell::new(true);
            copy.settings.text_percent = 200;
            copy.recovery = Recovery::Shown;
            copy.open(Page::RecoveryCopy);
            copy.wrong_group(0);
            let notice = copy.notice_bounds(copy.panel(w, h, scale), scale);
            for c in copy.controls(w, h, scale).iter().flatten() {
                assert!(
                    c.bounds.y + c.bounds.height as i32 <= notice.y,
                    "{:?} {notice:?}",
                    c.bounds
                );
            }
            let controls = users.controls(w, h, scale);
            for power in users.power_controls(w, h, scale).iter().flatten() {
                for c in controls
                    .iter()
                    .flatten()
                    .filter(|c| !matches!(c.action, 12 | 13))
                {
                    assert!(
                        !c.bounds.intersects(power.bounds),
                        "{:?} {:?}",
                        c.bounds,
                        power.bounds
                    );
                }
            }
        }
    }

    #[test]
    fn the_notice_of_settings_is_whole_and_clear_of_every_row() {
        let backing = std::vec![0; crate::scene::MAX_PIXELS];
        for (w, h, scale) in [(800, 500, 1), (1280, 720, 1), (1920, 1080, 2)] {
            for percent in [100, 125, 150, 200] {
                let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
                scene.shell.settings.text_percent = percent;
                scene.shell.open(Page::Settings);
                for category in 0..7 {
                    scene.shell.settings.select(category);
                    scene.shell.notice.set(UI.settings_restored());
                    let mut frame = std::vec![0; (w * h) as usize];
                    let texts = nieuw_os_graphics::probe::record(|| {
                        let all = Rect::new(0, 0, w, h);
                        scene.render(all, &mut frame, &backing).unwrap();
                    });
                    let what = std::format!("{w}x{h}@{scale} {percent}% {category}");
                    let notice = texts.iter().find(|t| t.text == UI.settings_restored());
                    let notice = notice.expect(&what);
                    assert_eq!(notice.lost, 0, "{what}");
                    for c in scene.shell.controls(w, h, scale).iter().flatten() {
                        assert!(!c.bounds.intersects(notice.ink), "{what}: {}", c.label);
                    }
                }
            }
        }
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
                for (page, reset) in [
                    (Page::Password, Reset::Off),
                    (Page::RecoveryKey, Reset::Off),
                    (Page::RecoveryCopy, Reset::Off),
                    (Page::RecoveryCopy, Reset::Key),
                    (Page::Password, Reset::Password),
                    (Page::Auth, Reset::Done),
                ] {
                    scene.shell.reset = reset;
                    scene.shell.recovery = Recovery::Shown;
                    scene.shell.recovery_key.set(TEST_KEY);
                    scene.shell.open(page);
                    if page == Page::RecoveryCopy {
                        for group in &mut scene.shell.recovery_copy {
                            group.set("WWWW");
                        }
                        scene.shell.wrong_group(7);
                    }
                    if reset == Reset::Key {
                        scene.shell.notice.set(UI.reset_typo());
                    }
                    assert_eq!(scene.shell.page(), page);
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
                            std::format!("{folder}/{page:?}-{reset:?}-{w}-{scale}-{theme:?}.ppm");
                        std::fs::write(name, out).unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn the_page_with_the_key_warns_not_to_share_it_at_every_size() {
        use nieuw_os_graphics::probe;
        use std::vec;
        let backing = vec![0; crate::scene::MAX_PIXELS];
        for (w, h, scale) in [
            (800, 500, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1600, 1000, 2),
        ] {
            for percent in [100, 125, 150, 200] {
                let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
                scene.shell.settings.text_percent = percent;
                scene.shell.setup_preview = true;
                scene.shell.recovery = Recovery::Shown;
                scene.shell.recovery_key.set(TEST_KEY);
                scene.shell.open(Page::RecoveryKey);
                let what = std::format!("{w}x{h}@{scale} {percent}%");
                let mut frame = vec![0; (w * h) as usize];
                let texts = probe::record(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, &backing).unwrap();
                });
                if let Ok(folder) = std::env::var("RECOVERY_IMAGES") {
                    let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
                    out.extend(frame.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                    let name = std::format!("{folder}/Key-{w}-{scale}-{percent}.ppm");
                    std::fs::write(name, out).unwrap();
                }
                let shell = &scene.shell;
                let panel = shell.panel(w, h, scale);
                let notice = shell.notice_bounds(panel, scale);
                let warning = shell.line_bounds(3, panel, scale);
                let font = shell.font(Size::Body, Weight::Regular, scale);
                for part in shell.wrapped(UI.recovery_key_private(), warning.width, scale) {
                    assert!(font.measure(part) <= warning.width, "{what}: {part}");
                    assert!(texts.iter().any(|t| t.text == part), "{what}: {part}");
                }
                for text in &texts {
                    assert!(
                        text.lost == 0 && text.contrast >= 450,
                        "{what}: {:?}",
                        text.text
                    );
                }
                for (n, one) in texts.iter().enumerate() {
                    for other in &texts[n + 1..] {
                        assert!(
                            !one.ink.intersects(other.ink),
                            "{what}: {:?} {:?}",
                            one.text,
                            other.text
                        );
                    }
                }
                let controls = shell.controls(w, h, scale);
                let [next, cancel] = [0, 1].map(|n| controls[n].unwrap().bounds);
                assert!(!next.intersects(cancel), "{what}");
                for button in [next, cancel] {
                    assert!(warning.y + warning.height as i32 <= button.y, "{what}");
                    assert!(button.y + button.height as i32 <= notice.y, "{what}");
                }
            }
        }
    }

    #[test]
    fn the_way_out_for_a_forgotten_password_is_whole_and_readable_at_every_size() {
        use crate::settings::Theme;
        use nieuw_os_graphics::probe;
        use std::vec;
        let backing = vec![0; crate::scene::MAX_PIXELS];
        for (w, h, scale) in [
            (800, 500, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1600, 1000, 2),
        ] {
            for percent in [100, 125, 150, 200] {
                for forgot in [
                    Forgot::No,
                    Forgot::Explained,
                    Forgot::Failed,
                    Forgot::Asking,
                    Forgot::Asked,
                ] {
                    let mut scene = crate::scene::Scene::new(w, h, scale, [1, 2]).unwrap();
                    scene.shell.settings.text_percent = percent;
                    scene.shell.settings.set_theme(Theme::Dark);
                    scene.shell.flow = entry().flow;
                    scene.shell.form_in_test = true;
                    scene.shell.recovery_in_test = true;
                    scene.shell.hold();
                    scene.shell.open(Page::Auth);
                    scene.shell.forgot = forgot;
                    let what = std::format!("{forgot:?} {w}x{h}@{scale} {percent}%");
                    let mut frame = vec![0; (w * h) as usize];
                    let texts = probe::record(|| {
                        let all = Rect::new(0, 0, w, h);
                        scene.render(all, &mut frame, &backing).unwrap();
                    });
                    if let Ok(folder) = std::env::var("RECOVERY_IMAGES") {
                        let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
                        out.extend(frame.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                        let name =
                            std::format!("{folder}/Forgot-{forgot:?}-{w}-{scale}-{percent}.ppm");
                        std::fs::write(name, out).unwrap();
                    }
                    for text in texts {
                        assert!(
                            text.lost == 0 && text.contrast >= 450,
                            "{what}: {:?}",
                            text.text
                        );
                    }
                    if forgot != Forgot::No {
                        // From another page only the panel is painted.
                        let p = scene.shell.panel(w, h, scale);
                        let shell = &scene.shell;
                        let room = p.width - 24 * scale;
                        let font = shell.font(Size::Body, Weight::Regular, scale);
                        for line in shell.wrapped(shell.detail(), room, scale) {
                            assert!(font.measure(line) <= room, "{what}: {line}");
                        }
                    }
                    let controls = scene.shell.controls(w, h, scale);
                    let screen = Rect::new(0, 0, w, h);
                    for (at, c) in controls.iter().flatten().enumerate() {
                        let b = c.bounds;
                        assert!(
                            screen.contains(b.x, b.y)
                                && b.y + b.height as i32 <= h as i32
                                && b.x + b.width as i32 <= w as i32,
                            "{what}: {}",
                            c.label
                        );
                        for other in controls.iter().flatten().skip(at + 1) {
                            assert!(
                                !b.intersects(other.bounds),
                                "{what}: {} {}",
                                c.label,
                                other.label
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_person_who_forgot_the_password_asks_once_and_the_computer_restarts() {
        let size = (1280, 720, 1);
        let offered = || {
            let mut shell = entry();
            shell.broker.offers_recovery = true;
            shell
        };
        // Without the offer of the service the form is as before.
        let shell = entry();
        let actions = |shell: &Shell<PendingBroker>| {
            let controls = shell.controls(size.0, size.1, size.2);
            (controls.iter().flatten())
                .map(|c| c.action)
                .collect::<std::vec::Vec<_>>()
        };
        assert!(!actions(&shell).contains(&FORGOT));

        let mut shell = offered();
        assert!(actions(&shell).contains(&FORGOT));
        type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
        assert_eq!(shell.held_secret_bytes(), 1);
        shell.activate(FORGOT);
        assert_eq!(shell.held_secret_bytes(), 0);
        assert_eq!(shell.heading(), UI.forgot_password());
        assert_eq!(shell.detail(), UI.forgot_why());
        assert_eq!(actions(&shell)[..2], [START_RECOVERY, 1]);
        assert_eq!(shell.broker.recovery_asks, 0);
        // No letter goes into a password that is not on the screen.
        type_key(&mut shell, PhysicalKey::A, KeyboardModifiers::default());
        assert_eq!(shell.held_secret_bytes(), 0);
        // Cancel and Escape lead back to the form of the same account.
        shell.activate(1);
        assert!(shell.sign_in_form() && shell.broker.recovery_asks == 0);
        shell.activate(FORGOT);
        type_key(
            &mut shell,
            PhysicalKey::Escape,
            KeyboardModifiers::default(),
        );
        assert!(shell.sign_in_form() && shell.local_account().is_some());

        // The service is busy: nothing was asked, and the person can try again.
        shell.activate(FORGOT);
        shell.broker.busy = true;
        shell.activate(START_RECOVERY);
        assert_eq!(shell.detail(), UI.forgot_failed());
        shell.broker.busy = false;
        shell.activate(START_RECOVERY);
        assert_eq!(shell.detail(), UI.forgot_asking());
        assert_eq!(shell.broker.recovery_asks, 2);
        // Until the answer the page stays, and a second press asks nothing.
        shell.activate(START_RECOVERY);
        shell.activate(1);
        type_key(
            &mut shell,
            PhysicalKey::Escape,
            KeyboardModifiers::default(),
        );
        assert_eq!(shell.forgot, Forgot::Asking);
        assert_eq!(shell.broker.recovery_asks, 2);
        assert!(!shell.take_recovery_restart());
        // A refusal is no restart.
        assert!(shell.recovery_reply(false));
        assert_eq!(shell.detail(), UI.forgot_failed());
        assert!(!shell.take_recovery_restart());
        shell.activate(START_RECOVERY);
        assert!(shell.recovery_reply(true));
        assert_eq!(shell.heading(), UI.forgot_asked());
        assert!(shell.take_recovery_restart() && !shell.take_recovery_restart());
        assert_eq!(actions(&shell), [13, 12]);
        assert!(!shell.recovery_reply(true));

        // A lock ends the wait. Its answer restarts nothing.
        let mut shell = offered();
        shell.activate(FORGOT);
        shell.activate(START_RECOVERY);
        shell.lock();
        assert!(!shell.recovery_reply(true) && !shell.take_recovery_restart());
        assert_eq!((shell.page(), shell.forgot), (Page::Lock, Forgot::No));

        // While a password is checked, its answer comes first.
        let mut shell = offered();
        submit_with_button(&mut shell);
        assert_eq!(shell.flow.phase(), Phase::Authenticating);
        assert!(!shell.enabled(FORGOT_ROW));
        shell.activate(FORGOT);
        assert_eq!(shell.forgot, Forgot::No);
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
            (Page::Users, UI.setup_failed())
        );
        // The service made the account after all, but its answer was lost.
        assert!(shell.accounts_reply(Some(&[listed(9, "Anna")])));
        assert_eq!(rows(&shell)[0], (30, "Anna".into()));
        assert_eq!(shell.notice(), UI.setup_failed());
    }

    /// A slow disk (issue 1855): the account can still be saved after the last step ran out
    /// of time, so only the list says whether it exists.
    #[test]
    fn an_account_is_only_failed_when_the_list_was_read_and_is_empty() {
        let anna = [listed(9, "Anna")];
        let rows: [(Option<&[ListedAccount<'_>]>, &str); 3] = [
            (Some(&anna), ""),
            (Some(&[]), UI.setup_failed()),
            (None, UI.accounts_unread()),
        ];
        for silent in [true, false] {
            for (list, notice) in rows {
                let mut shell = list_shell();
                shell.accounts_reply(Some(&[]));
                shell.recovery = Recovery::Checking;
                shell.recovery_until = shell.now_ms + SAVE_MS;
                shell.page = Page::RecoveryCopy;
                let start = shell.now_ms;
                shell.say_saving();
                assert_eq!(shell.notice(), UI.checking());
                assert!(shell.advance_time(start + 1_000));
                assert_eq!(shell.notice(), UI.fs_saving());
                assert!(shell.advance_time(start + SLOW_SAVE_MS));
                assert_eq!(shell.notice(), UI.setup_slow());
                // A slow preflight read, save and read-back can each use the full budget.
                shell.advance_time(start + 315_000);
                assert_eq!(shell.page(), Page::RecoveryCopy);
                assert_eq!(shell.notice(), UI.setup_slow());
                assert!(!shell.advance_time(start + SAVE_MS - 1));
                assert!(if silent {
                    shell.advance_time(start + SAVE_MS)
                } else {
                    shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Rejected))
                });
                assert_eq!(
                    (shell.page(), shell.notice()),
                    (Page::Users, UI.setup_unknown())
                );
                assert!(shell.accounts_reply(list));
                assert_eq!(shell.notice(), notice, "{silent}");
                shell.advance_time(start + SAVE_MS + 1);
                assert_eq!(shell.notice(), notice, "{silent}");
            }
        }
    }

    /// Keeps what the screen sent, as the service would.
    #[derive(Default)]
    struct Enrolment {
        begun: Vec<(String, Vec<u8>)>,
        copies: Vec<Vec<u8>>,
        abandoned: usize,
        refused: Option<EnrolFailure>,
        keys: Vec<(Option<u64>, Vec<u8>)>,
        renewed: Vec<Vec<u8>>,
    }
    impl ProfileEnrolment for Enrolment {
        fn available(&self) -> bool {
            true
        }
        fn begin(&mut self, name: &str, secret: &[u8]) -> Result<(), EnrolFailure> {
            self.begun.push((name.into(), secret.to_vec()));
            self.refused.map_or(Ok(()), Err)
        }
        fn extend(&mut self) -> Result<(), EnrolFailure> {
            Ok(())
        }
        fn confirm(&mut self, copy: &[u8]) -> Result<(), EnrolFailure> {
            self.copies.push(copy.to_vec());
            Ok(())
        }
        fn check_key(&mut self, id: Option<AccountId>, key: &[u8]) -> Result<(), EnrolFailure> {
            self.keys.push((id.map(AccountId::get), key.to_vec()));
            self.refused.map_or(Ok(()), Err)
        }
        fn renew(&mut self, secret: &[u8]) -> Result<(), EnrolFailure> {
            self.renewed.push(secret.to_vec());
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

    /// The first page of a recovery start, before the accounts are read.
    fn recovery_start() -> FirstUse {
        let broker = PendingBroker {
            list: Some(Ok(())),
            recovery_start: true,
            ..PendingBroker::default()
        };
        let mut shell = Shell::with_services(false, broker, Enrolment::default(), &[]);
        shell.lock();
        assert!(shell.show_recovery_copy() && !shell.show_recovery_copy());
        assert_eq!((shell.page(), shell.notice()), (Page::RecoveryCopy, ""));
        shell
    }
    /// The same with the key of account 9 sent.
    fn key_sent() -> FirstUse {
        let mut shell = recovery_start();
        shell.accounts_reply(Some(&[listed(9, "Anna")]));
        type_copy(&mut shell, &TEST_KEY.replace('-', ""));
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.enrolment.keys.len(), 1);
        assert_eq!(
            (shell.reset, shell.notice()),
            (Reset::Checking, UI.checking())
        );
        shell
    }
    fn type_passwords(shell: &mut FirstUse) {
        for next in [PhysicalKey::Tab, PhysicalKey::Enter] {
            for _ in 0..8 {
                type_first_use(shell, PhysicalKey::A);
            }
            type_first_use(shell, next);
        }
    }
    fn no_secret(shell: &FirstUse) -> bool {
        let mut groups = shell.recovery_copy.iter();
        groups.all(|group| group.bytes == [0; 4]) && shell.held_secret_bytes() == 0
    }

    #[test]
    fn a_recovery_start_leads_from_the_key_to_a_new_password() {
        let mut shell = key_sent();
        let key = TEST_KEY.replace('-', "").into_bytes();
        assert_eq!(shell.enrolment.keys, [(Some(9), key)]);
        // Nothing else opens, and an answer of first use means nothing here.
        for page in [Page::Users, Page::Desktop, Page::Lock, Page::Welcome] {
            let mut other = recovery_start();
            other.open(page);
            assert_eq!(other.page(), Page::RecoveryCopy);
            assert!(!other.enrolment_reply(EnrolReply::KeyRight));
            assert!(!other.enrolment_reply(EnrolReply::Renewed));
        }
        assert!(shell.enrolment_reply(EnrolReply::KeyRight));
        assert_eq!(
            (shell.page(), shell.heading()),
            (Page::Password, UI.reset_password())
        );
        assert!(no_secret(&shell));
        type_passwords(&mut shell);
        assert_eq!(shell.enrolment.renewed, [b"aaaaaaaa".to_vec()]);
        assert_eq!(
            (shell.reset, shell.page()),
            (Reset::Storing, Page::Password)
        );
        assert!(no_secret(&shell));
        // No end but the answer; a lock, Escape and a clock that runs back do not hide it.
        let locks = shell.broker.locks;
        shell.advance_time(3 * COPY_MS);
        assert_eq!(shell.notice(), UI.setup_slow());
        shell.lock();
        shell.advance_time(1);
        assert_eq!(shell.broker.locks, locks);
        type_first_use(&mut shell, PhysicalKey::Escape);
        type_first_use(&mut shell, PhysicalKey::A);
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(
            (shell.reset, shell.enrolment.renewed.len()),
            (Reset::Storing, 1)
        );
        assert!(no_secret(&shell));
        assert!(shell.enrolment_reply(EnrolReply::Renewed));
        assert_eq!(
            (shell.page(), shell.heading()),
            (Page::Auth, UI.reset_done())
        );
        assert_eq!(shell.detail(), UI.reset_done_why());
        let actions: Vec<_> = (shell.controls(1280, 720, 1).iter().flatten())
            .map(|control| control.action)
            .collect();
        assert_eq!(actions, [13, 12]);
        shell.lock();
        assert_eq!(shell.heading(), UI.reset_done());
    }

    #[test]
    fn a_refused_recovery_key_can_be_corrected_after_its_wait() {
        let mut shell = key_sent();
        let wrong = |until| EnrolReply::Refused(EnrolFailure::WrongKey, until);
        assert!(shell.enrolment_reply(wrong(Some(RetryPolicy::new(30_000)))));
        assert_eq!(
            (shell.reset, shell.notice()),
            (Reset::Key, UI.reset_wrong())
        );
        assert_eq!(
            shell.recovery_copy[7].as_str(),
            "STVW",
            "it can be corrected"
        );
        assert!(!shell.enabled(GROUPS) && shell.enabled(0));
        shell.advance_time(4_000);
        assert_eq!(shell.notice(), UI.reset_wrong());
        // Who tries too early reads how long it takes.
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.enrolment.keys.len(), 1);
        assert!(shell.notice().contains("26"), "{}", shell.notice());
        shell.advance_time(30_000);
        assert_eq!(shell.notice(), UI.sign_in_ready());
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.enrolment.keys.len(), 2);

        // A typing error is found here and costs no wait.
        let mut shell = recovery_start();
        shell.accounts_reply(Some(&[]));
        shell.enrolment.refused = Some(EnrolFailure::Typo);
        type_copy(&mut shell, &TEST_KEY.replace('-', ""));
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!((shell.reset, shell.notice()), (Reset::Key, UI.reset_typo()));
        assert!(shell.enabled(GROUPS));
        // Without an account the service gives its usual answer.
        assert_eq!(shell.enrolment.keys[0].0, None);
    }

    #[test]
    fn a_recovery_key_waits_for_the_list_of_accounts() {
        for list in [Some(&[listed(9, "Anna")][..]), None] {
            let mut shell = recovery_start();
            type_copy(&mut shell, &TEST_KEY.replace('-', ""));
            type_first_use(&mut shell, PhysicalKey::Enter);
            assert_eq!(
                (shell.reset, shell.enrolment.keys.len()),
                (Reset::Listing, 0)
            );
            if list.is_some() {
                assert!(shell.accounts_reply(list));
                assert_eq!(shell.enrolment.keys[0].0, Some(9));
            } else {
                assert!(shell.accounts_unknown(Unread::Drive));
                assert_eq!(
                    (shell.reset, shell.notice()),
                    (Reset::Key, UI.drive_silent())
                );
                type_first_use(&mut shell, PhysicalKey::Enter);
                assert!(matches!(shell.listing, Listing::Reading { .. }));
            }
        }
    }

    /// Leaving, a lock, the end of the time and a fault: the key is asked again.
    #[test]
    fn a_new_password_that_is_not_set_leaves_no_secret() {
        for way in 0..5 {
            let mut shell = key_sent();
            assert!(shell.enrolment_reply(EnrolReply::KeyRight));
            type_first_use(&mut shell, PhysicalKey::A);
            assert_eq!(shell.held_secret_bytes(), 1);
            let (abandoned, locks) = (shell.enrolment.abandoned, shell.broker.locks);
            let notice = match way {
                0 => {
                    shell.back();
                    ""
                }
                1 => {
                    shell.lock();
                    ""
                }
                2 => {
                    assert!(shell.advance_time(COPY_MS));
                    UI.sign_in_timeout()
                }
                3 => {
                    shell.enrolment_reply(EnrolReply::Failed(EnrolFailure::Rejected));
                    UI.reset_failed()
                }
                _ => {
                    shell.reset = Reset::Storing;
                    let reply = EnrolReply::Refused(EnrolFailure::Unknown, None);
                    shell.enrolment_reply(reply);
                    let told = shell.enrolment.abandoned + shell.broker.locks;
                    assert_eq!(told, abandoned + locks);
                    // No lock, no typing and no other notice hides it.
                    shell.lock();
                    type_copy(&mut shell, "A");
                    assert_eq!(shell.detail(), UI.reset_unknown());
                    shell.lock();
                    ""
                }
            };
            assert_eq!((shell.page(), shell.notice()), (Page::RecoveryCopy, notice));
            assert!(no_secret(&shell) && shell.reset == Reset::Key);
            // The service erases what the key opened, unless it said itself that it ended.
            let told = shell.enrolment.abandoned + shell.broker.locks - abandoned - locks;
            assert_eq!(told > 0, way != 3);
        }
    }

    #[test]
    fn the_pages_of_a_recovery_start_stop_the_computer_and_stay_usable() {
        use crate::{
            clipboard::Broker,
            scene::{Damage, Scene},
        };
        for (reset, action) in [
            (Reset::Key, 13),
            (Reset::Key, 12),
            (Reset::Password, 13),
            (Reset::Storing, 13),
        ] {
            let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
            let mut damage = Damage::new(1280, 720).unwrap();
            scene.shell.reset = reset;
            let page = reset.page().unwrap();
            scene.shell.open(page);
            let b = (scene.shell.controls(1280, 720, 1).iter().flatten())
                .find(|control| control.action == action)
                .unwrap()
                .bounds;
            let hit = (b.x as u32 + 5, b.y as u32 + 5);
            scene.shell.mouse(hit, true, true, 1280, 720, 1);
            let command = scene.shell.mouse(hit, false, false, 1280, 720, 1).command;
            assert!(matches!(command, Command::Restart | Command::Shutdown));
            // As on the sign-in page: a write that runs, all written, and a refused write.
            assert!(!scene.prepare_session_stop(0).unwrap());
            assert_eq!(scene.shell.notice(), UI.storage_busy());
            assert!(scene.prepare_session_stop(1).unwrap());
            assert!(!scene.prepare_session_stop(2).unwrap());
            assert_eq!(scene.shell.notice(), UI.storage_unconfirmed());
            scene.question_painted(1_000);
            scene.shell.set_time(1_100);
            assert!(scene.prepare_session_stop(2).unwrap());
            assert_eq!((scene.shell.page(), scene.shell.reset), (page, reset));
            // Time without input erases a typed key, once, and the page works on. The
            // other pages end by their own time.
            if reset == Reset::Key {
                scene.shell.recovery_copy[0].set("A1B0");
            }
            let mut locks = [1_100, 1_000_000, 1_000_001].map(|now| {
                scene
                    .lock_if_idle(
                        now,
                        &mut damage,
                        [&mut None, &mut None],
                        &mut [],
                        &mut Broker::new(),
                    )
                    .unwrap()
            });
            assert_eq!(
                core::mem::take(&mut locks[1]),
                reset == Reset::Key,
                "{reset:?}"
            );
            assert_eq!(locks, [false; 3], "{reset:?}");
            assert!(scene.shell.recovery_copy[0].as_str().is_empty());
            assert_eq!(scene.shell.held_secret_bytes(), 0);
        }
    }

    #[test]
    fn a_profile_exists_only_after_the_typed_recovery_key() {
        let mut shell = first_use();
        assert_eq!(shell.enrolment.begun, [("a".into(), b"aaaaaaaa".to_vec())]);
        assert_eq!(shell.page(), Page::RecoveryKey);
        assert_eq!(shell.notice(), UI.recovery_making());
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
        assert_eq!(shell.notice(), UI.profile_created());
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
        assert_eq!(shell.notice(), UI.recovery_no_u());
        assert_eq!(shell.recovery_copy[1].as_str(), "1");
        for _ in 0..2 {
            type_first_use(&mut shell, PhysicalKey::Backspace);
        }
        assert_eq!((shell.focus(), shell.recovery_copy[0].as_str()), (0, "A1B"));
    }

    #[test]
    fn first_use_needs_no_physical_keyboard() {
        for percent in [100, 125, 150, 200] {
            for size in [
                (800, 500, 1),
                (800, 521, 1),
                (800, 604, 1),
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
                    let keyboard = shell.keyboard(w, h, s).expect("the board is open");
                    assert!(keyboard.is_step() && keyboard.is_private() && keyboard.is_quiet());
                    let board = keyboard.bounds();
                    let panel = shell.panel(w, h, s);
                    assert!(panel.y >= 44 * s as i32, "{size:?}");
                    assert!(panel.y + panel.height as i32 <= board.y, "{size:?}");
                    let notice = shell.notice_bounds(panel, s);
                    for control in shell.controls(w, h, s).into_iter().flatten() {
                        let b = control.bounds;
                        assert!(b.y + b.height as i32 <= notice.y, "{size:?}");
                    }
                };
                let mut shell = Shell::with_services(
                    false,
                    PendingBroker::default(),
                    Enrolment::default(),
                    &[],
                );
                shell.setup_preview = false;
                shell.settings.text_percent = percent;
                shell.open(Page::ProfileName);
                tap(&mut shell, 34);
                clear(&shell);
                keys(&mut shell, "sam\n");
                assert_eq!(shell.page(), Page::Password);
                clear(&shell);
                // The last key goes to the second field first, and a refusal is readable.
                keys(&mut shell, "aaaaaaaa\nbbbbbbbb\n");
                assert_eq!(shell.notice(), UI.password_mismatch());
                assert_eq!(
                    (shell.secret.len, shell.confirm.len, shell.focus),
                    (8, 0, 1)
                );
                keys(&mut shell, "aaaaaaab");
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
                assert_eq!(shell.field(0), Some(Field::Secure { filled: true }));
                assert_eq!(shell.field(2), Some(Field::Secure { filled: false }));
                assert!(shell.keyboard(w, h, s).unwrap().is_quiet());
                keys(&mut shell, "fghjkmnpqrstvwxyzabcdefghjk\n");
                assert_eq!(shell.enrolment.copies.len(), 1);
                assert!(shell.keyboard(w, h, s).is_none());
                assert!(!shell.enabled(GROUPS + 1));
            }
        }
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
                    assert!(s.advance_time(COPY_MS - 1));
                    assert!(s.advance_time(COPY_MS));
                    assert_eq!(s.notice(), UI.setup_failed());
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
            (EnrolFailure::Rejected, UI.setup_failed()),
            (EnrolFailure::Unavailable, UI.setup_unavailable()),
            (EnrolFailure::TrialStart, UI.setup_after_restart()),
            (EnrolFailure::RestartFirst, UI.setup_restart_first()),
            (EnrolFailure::NoChip, UI.sign_in_chip_removed()),
            (EnrolFailure::ChipSilent, UI.sign_in_no_chip()),
            (EnrolFailure::StartChanged, UI.sign_in_start_changed()),
            (EnrolFailure::ChipLocked(None), UI.sign_in_chip_locked()),
            (
                EnrolFailure::ChipLocked(NonZeroU16::new(17)),
                &std::format!("{}17", UI.sign_in_chip_wait()),
            ),
            (EnrolFailure::DriveUnavailable, UI.drive_silent()),
            (EnrolFailure::RandomUnavailable, UI.no_random()),
            (EnrolFailure::Newer, UI.sign_in_newer()),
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
        assert_eq!(shell.notice(), UI.accounts_unread());
    }

    #[test]
    fn only_a_matching_answer_extends_the_copy_deadline() {
        let mut shell = first_use();
        shell.advance_time(500);
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        assert_eq!(shell.copy_until, COPY_MS);
        for count in 1..=10 {
            let old = shell.copy_until;
            shell.advance_time(old - 60_001);
            type_first_use(&mut shell, PhysicalKey::F3);
            assert_eq!(shell.recovery, Recovery::Shown);
            assert!(shell.advance_time(old - 60_000));
            type_first_use(&mut shell, PhysicalKey::F3);
            assert_eq!(shell.recovery, Recovery::Extending);
            assert_eq!(shell.recovery_until, old);
            let until = old + COPY_MS + if count == 1 { 100 } else { 0 };
            assert!(shell.extension_reply(Some((count, until))));
            assert_eq!(shell.recovery_until, until);
            assert!(!shell.extension_reply(Some((count, until))));
        }
        let end = shell.copy_until;
        shell.advance_time(end - 1);
        assert!(!shell.offers_more_time());
        shell.advance_time(end);
        assert!(erased(&shell));
    }

    #[test]
    fn a_refusal_keeps_the_original_expiry_and_allows_an_explicit_retry() {
        let mut shell = first_use();
        shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
        shell.advance_time(COPY_MS - 60_000);
        type_first_use(&mut shell, PhysicalKey::Tab);
        type_first_use(&mut shell, PhysicalKey::Tab);
        type_first_use(&mut shell, PhysicalKey::Enter);
        assert_eq!(shell.recovery, Recovery::Extending);
        assert_eq!(shell.focus(), 0);
        shell.extension_reply(None);
        assert_eq!(shell.notice(), UI.recovery_retry());
        assert_eq!(shell.copy_until, COPY_MS);
        type_first_use(&mut shell, PhysicalKey::F3);
        shell.extension_reply(Some((1, 2 * COPY_MS)));
        assert_eq!(shell.notice(), UI.recovery_extended());
    }

    #[test]
    fn pending_time_never_survives_lock_expiry_or_a_wrong_count() {
        for case in 0..3 {
            let mut shell = first_use();
            shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
            shell.advance_time(COPY_MS - 1);
            type_first_use(&mut shell, PhysicalKey::F3);
            match case {
                0 => shell.lock(),
                1 => {
                    shell.advance_time(COPY_MS);
                }
                _ => {
                    shell.extension_reply(Some((2, COPY_MS * 2)));
                }
            }
            assert!(erased(&shell));
            assert!(!shell.extension_reply(Some((1, COPY_MS * 2))));
        }
    }

    #[test]
    fn the_warning_is_visible_and_live_without_announcing_the_key() {
        use crate::scene::{sem1, Scene, MAX_PIXELS};
        use std::vec;
        use ui_core::semantics::{Live, Node, Role};
        let backing = vec![0; MAX_PIXELS];
        for (w, h, s) in [(800, 500, 1), (1600, 1000, 2)] {
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            let mut frame = vec![0; (w * h) as usize];
            scene.shell.setup_preview = true;
            for page in [Page::RecoveryKey, Page::RecoveryCopy] {
                scene.shell.recovery = Recovery::Shown;
                scene.shell.copy_until = 60_000;
                scene.shell.recovery_key.set(TEST_KEY);
                scene.shell.open(page);
                for percent in [100, 125, 150, 200] {
                    scene.shell.settings.text_percent = percent;
                    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
                    let count = scene.sem1_nodes(&mut nodes).unwrap();
                    let n = nodes[..count]
                        .iter()
                        .find(|n| n.label == UI.recovery_extend())
                        .unwrap();
                    assert_eq!((n.role, n.live), (Role::Button, Live::Polite));
                    assert!(nodes[..count]
                        .iter()
                        .all(|n| n.live == Live::Off || !n.label.contains("A1B0")));
                    let texts = nieuw_os_graphics::probe::record(|| {
                        scene
                            .render(Rect::new(0, 0, w, h), &mut frame, &backing)
                            .unwrap();
                    });
                    let warning = texts
                        .iter()
                        .find(|t| t.text == UI.recovery_extend())
                        .unwrap();
                    assert!(warning.lost == 0 && warning.contrast >= 450);
                    assert!(!texts
                        .iter()
                        .any(|t| t.text != warning.text && t.ink.intersects(warning.ink)));
                }
            }
        }
    }

    #[test]
    fn the_time_button_keeps_the_private_keyboard_and_typed_group() {
        for (w, h, s) in [(800, 500, 1), (1600, 1000, 2)] {
            for percent in [100, 125, 150, 200] {
                let mut shell = first_use();
                shell.settings.text_percent = percent;
                shell.enrolment_reply(EnrolReply::Key(TEST_KEY));
                type_first_use(&mut shell, PhysicalKey::Enter);
                shell.activate(34);
                type_copy(&mut shell, "A1");
                shell.advance_time(COPY_MS - 30_000);
                let controls = shell.controls(w, h, s);
                let button = controls
                    .iter()
                    .flatten()
                    .find(|c| c.action == EXTEND)
                    .unwrap();
                let b = button.bounds;
                assert!(
                    shell
                        .font(Size::Body, Weight::Regular, s)
                        .measure(button.label)
                        + 52 * s
                        + shell.wide(20) * s
                        <= b.width
                );
                for c in controls.iter().flatten().filter(|c| c.action != EXTEND) {
                    assert!(!b.intersects(c.bounds));
                }
                let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
                shell.mouse(at, true, true, w, h, s);
                shell.mouse(at, false, false, w, h, s);
                assert_eq!(shell.recovery, Recovery::Extending);
                shell.extension_reply(Some((1, COPY_MS * 2)));
                assert_eq!(shell.recovery_copy[0].as_str(), "A1");
                assert!(shell.keyboard(w, h, s).is_some());
            }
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
                UI.setup_failed(),
            ),
            (
                Some(EnrolReply::Failed(EnrolFailure::Unavailable)),
                UI.setup_unavailable(),
            ),
            (Some(EnrolReply::Key("A1B0")), UI.setup_failed()),
            (
                Some(EnrolReply::Key(&TEST_KEY.replace('A', "U"))),
                UI.setup_failed(),
            ),
            (
                Some(EnrolReply::Key(&TEST_KEY.replace('-', " "))),
                UI.setup_failed(),
            ),
            (None, UI.setup_failed()),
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

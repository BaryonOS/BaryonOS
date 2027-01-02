//! Compositor-owned navigation for the disposable VM. No account service,
//! keyring unlock, device authentication or kernel capability is fabricated:
//! sign-in is decided only by an [`AuthBroker`] reply and ticket, and a profile
//! is created only by one [`ProfileEnrolment::create`] call. Natively both are
//! the fail-closed defaults until Specialist B's trusted adapters exist.
#[cfg(any(test, feature = "document-apps"))]
mod asking;
mod blank;
mod desktop;
mod draw;
mod entry;
mod input;
mod keys;
mod layout;
mod settings_page;
mod setup;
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
use crate::typing::Struck;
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
use setup::Setup;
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
    // After the language, before the name.
    Place,
    Check,
    Time,
    // After the time, before the name.
    Keyboard,
    TryKeys,
    // What may an app have? See `app_window`.
    AppQuestion,
}
/// Why the field holds less than the person typed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gap {
    None,
    NotTyped,
    Cleared,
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
            | Page::Place
            | Page::Check
            | Page::Time
            | Page::Keyboard
            | Page::TryKeys
    ) || recovery(page)
}
const fn setup_field_page(page: Page) -> bool {
    matches!(
        page,
        Page::ProfileName | Page::Password | Page::RecoveryCopy | Page::Place | Page::Time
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
    /// The computer has too little memory to sign anybody in.
    LittleMemory,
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
/// Another keyboard layout, from the sign-in page.
const ASK_KEYS: u8 = 56;
/// Index of the same button beside a recovery key that opens the way to a new password,
/// after the one for the on-screen keyboard.
const KEY_KEYS: usize = GROUPS + 2;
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
/// Year, month and day of a time since 1970.
fn civil(time: i64) -> (u32, u32, u32) {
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
    (year, month, days as u32 + 1)
}
fn write_long_date(out: &mut impl core::fmt::Write, time: i64) {
    let (_, month, day) = civil(time);
    write_date(
        out,
        UI.date_long(),
        // Monday is index zero. The Unix epoch fell on a Thursday.
        word_at(UI.long_weekdays(), ((time / 86400 + 3) % 7) as usize),
        day,
        word_at(UI.long_months(), (month - 1) as usize),
    );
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
pub const NOTICE: usize = 224;

/// Fixed-capacity UTF-8 text whose cleared bytes are zeroized.
pub(crate) struct TextBuf<const N: usize> {
    bytes: [u8; N],
    len: usize,
}
impl<const N: usize> TextBuf<N> {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
    fn room(&self) -> usize {
        N - self.len
    }
    pub(crate) fn clear(&mut self) {
        self.bytes.zeroize();
        self.len = 0;
    }
    pub(crate) fn set(&mut self, text: &str) {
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
pub(crate) const OPEN_WINDOWS: u8 = 45;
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
    /// What the clock of the computer is off by.
    Correct(settings::Correction),
    /// The number of a keyboard layout.
    Keys(u8),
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
    /// When a press opened a page that must not get the second half of a double click.
    pressed_at: Option<u64>,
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
    just_created: Option<AccountId>,
    pressed: Option<u8>,
    /// Keys pressed on a shell page may repeat there, never in the next focus.
    held_keys: u128,
    /// Activations and keys inherited from an earlier page wait for key-up.
    activators: u128,
    pub hidden: [bool; MAX_APPS],
    desktop_mode: u8,
    documents_withdrawn: bool,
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
    setup: Setup,
    /// Present only when the boot manifest names a settings service.
    service: Option<settings::Client>,
    service_out: Option<[u8; proto::SIZE]>,
    service_now: u64,
    /// Present only when the boot manifest names a project service.
    questions: Option<Questions>,
    /// What may an app have? The question of the system about a document.
    #[cfg(any(test, feature = "document-apps"))]
    pub(crate) app_window: crate::app_window::AppWindow,
    /// How much of its quiet line is on the screen.
    #[cfg(any(test, feature = "document-apps"))]
    quiet_drawn: u64,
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
    /// Waits for the next key of the field with the focus. In a secret field it is secret.
    accent: Option<ui_core::Accent>,
    pub(crate) typing: crate::typing::Typing,
    // Onboarding input; held only in memory until the single create call.
    name: TextBuf<32>,
    // One byte over the limit, so a longer entry is refused instead of cut.
    secret: TextBuf<{ MAX_PASSWORD_BYTES + 1 }>,
    confirm: TextBuf<{ MAX_PASSWORD_BYTES + 1 }>,
    /// On the summary page the name. Beside a password "Keyboard: " and its layout, when that
    /// is not English (US). One field, because the stack holds this struct more than once.
    summary: TextBuf<56>,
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
    gap: Gap,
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
            pressed_at: None,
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
            just_created: None,
            pressed: None,
            held_keys: 0,
            activators: 0,
            desktop_mode: desktop::LIBRARY,
            documents_withdrawn: false,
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
            #[cfg(any(test, feature = "document-apps"))]
            app_window: Default::default(),
            #[cfg(any(test, feature = "document-apps"))]
            quiet_drawn: 0,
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
            accent: None,
            typing: Default::default(),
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
            gap: Gap::None,
            reset: Reset::Off,
            reset_until: 0,
            reset_wait: None,
            reset_unknown: false,
            forgot: Forgot::No,
            recovery_restart: false,
            setup: Setup::new(),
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
        // This start has no sign-in: the desktop is there at once.
        if TRY && self.page == Page::Desktop {
            self.leave_behind();
        }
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
            && !self.first_use(self.page)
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
    /// `pid` is the project service from now on; 0 while there is none.
    pub fn connect_projects(&mut self, pid: u64) {
        match &mut self.questions {
            Some(questions) => questions.replace(pid),
            None => self.questions = Some(Questions::new(pid)),
        }
    }
    /// This start installs: from here on there is no other page.
    pub fn connect_installer(&mut self, width: u32, height: u32, scale: u32) {
        let mut installer = Installer::new();
        installer.set_fits(install::render::fits(height, scale));
        install::render::paginate(&mut installer, width, height, scale);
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
                    crate::question::quote(q.name(), name);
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
        let changed = self.settings_outcome(outcome);
        if self.service.as_ref().is_some_and(|c| !c.has_record()) {
            // Nothing is read again, so the first choices cannot be saved.
            self.lose_setup();
        }
        changed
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
        // The numbers from 50 on belong to the notice and what follows it.
        (if index < 10 { 40 } else { 980 }) + index as u32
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
        self.flow.password_len()
            + self.secret.len
            + self.confirm.len
            + usize::from(self.accent.is_some())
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
            && (self.asked_by_settings()
                || matches!(
                    self.page,
                    Page::Launcher
                        | Page::Search
                        | Page::Settings
                        | Page::Session
                        | Page::AppQuestion
                ))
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
    /// The notice or, without one, the layout beside a new password or a recovery key.
    pub fn notice_line(&self) -> &str {
        if self.notes_layout() {
            if matches!(self.page, Page::Keyboard | Page::TryKeys) {
                return self.setup.proposal();
            }
            self.layout_line()
        } else {
            self.notice()
        }
    }
    /// Whether that line is about the choice on the page, so that it comes first when read.
    pub(crate) fn tells_choice(&self) -> bool {
        matches!(self.page, Page::Keyboard | Page::TryKeys)
            && self.notes_layout()
            && !self.notice_line().is_empty()
    }
    fn notes_layout(&self) -> bool {
        matches!(
            self.page,
            Page::Password | Page::RecoveryCopy | Page::Keyboard | Page::TryKeys
        ) && self.notice.len == 0
            && self.keyboard.is_none()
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
                        self.layout_line()
                    },
                    "",
                ]
            }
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
            (Page::Place | Page::Time | Page::TryKeys, 0) => Some(setup::FIELD),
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
            Page::RecoveryCopy if index <= KEY_KEYS && self.reset != Reset::Off => {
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
            Page::Check if index == 0 && self.clock_valid => return self.can_correct(),
            Page::RecoveryKey if index == 0 => return self.recovery == Recovery::Shown,
            Page::RecoveryCopy if index <= GROUPS + 1 => return self.recovery == Recovery::Shown,
            _ => {}
        }
        if self.page == Page::Auth && self.forgot != Forgot::No {
            return self.forgot != Forgot::Asking;
        }
        let submit = self.submit_index();
        // While a password is checked, its answer comes first.
        if self.sign_in_form() && index == self.keys_row() && self.setup.stage != setup::Stage::Off
        {
            // The choice of first use is still being saved.
            return false;
        }
        if self.sign_in_form() && (FORGOT_ROW..=self.keys_row()).contains(&index) {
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
    /// Text-field semantics of control `index`.
    pub fn field(&self, index: usize) -> Option<Field<'_>> {
        Some(match self.field_action(index)? {
            14 | 64 => Field::Text(self.query()),
            24 => Field::Text(self.name.as_str()),
            setup::FIELD => Field::Text(self.setup_typed()),
            group @ GROUP..=GROUP_END => Field::Secure {
                filled: self.recovery_copy[usize::from(group - GROUP)].len > 0,
            },
            action => Field::Secure {
                filled: self.secret_len(action) > 0,
            },
        })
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
            Page::Place => UI.place_ask(),
            Page::Check => UI.setup_check(),
            Page::Time => UI.time_ask(),
            Page::Keyboard => UI.keyboard_title(),
            Page::TryKeys => UI.keyboard_try(),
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
    /// Large letters leave no room below the buttons of these pages, so the notice takes the
    /// place of the line above them.
    pub(crate) fn says_above(&self) -> bool {
        let page = match self.page {
            Page::Users | Page::Session => true,
            // With the keyboard on the screen the page gives up that line, see `compact_setup`.
            Page::ProfileName | Page::Password | Page::Summary => self.keyboard.is_none(),
            // Two pages say above what happened to the computer or the password.
            Page::Auth => {
                !self.sign_in_form() && !self.broker.recovery_copy() && self.reset != Reset::Done
            }
            _ => false,
        };
        page && !self.notice().is_empty()
    }
    /// Panel subtitle of the current page.
    pub fn detail(&self) -> &str {
        match self.page {
            _ if self.says_above() => self.notice(),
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
            Page::Place => UI.place_why(),
            Page::Check if !self.clock_valid => UI.clock_unset(),
            Page::Check => "",
            Page::Time => UI.time_look(),
            Page::Keyboard => UI.keyboard_compare(),
            Page::TryKeys => keys::name(self.key_layout(false)),
            Page::ProfileName => UI.name_prompt(),
            Page::Password if self.broker.older_chip() => UI.older_chip(),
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
        let zone = self.settings.region.zone;
        let utc = unix.filter(|t| (0..=253_402_300_799).contains(t));
        let unix = utc
            .map(|t| t + self.settings.correction.seconds())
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
            let (year, month, day) = civil(time);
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
                write_long_date(&mut self.lock_date, time);
            }
        } else {
            self.lock_date.clear();
            self.orbit_date.clear();
        }
        let named = unix.is_some() && matches!(zone, settings::Zone::None | settings::Zone::Utc);
        let changed = (self.clock, self.clock_utc) != (text, named)
            || self.date != date
            || self.clock_valid != unix.is_some();
        if self.page == Page::Check && self.clock_valid != unix.is_some() {
            // The row of the time comes or goes above the row with the focus.
            self.focus = if self.clock_valid {
                self.focus.saturating_sub(1)
            } else {
                self.focus + 1
            };
        }
        self.clock = text;
        self.clock_utc = named;
        self.clock_valid = unix.is_some();
        self.date = date;
        self.unix = utc;
        if changed {
            self.answer_setup();
        }
        changed
    }
    pub fn open(&mut self, page: Page) {
        self.text_click = None;
        self.accent = None;
        let page = if self.installer.is_some() {
            Page::Installer
        } else if self.broker.recovery_copy() {
            Page::Auth
        } else if page == Page::Keyboard && self.asks_keys() {
            page
        } else {
            self.reset.page().unwrap_or(page)
        };
        let page = self.leave_keys(page);
        let resets = self.reset != Reset::Off;
        // A covered screen shows first use only while the machine has no account.
        let refused = self.first_use(page)
            && !resets
            && !self.asks_keys()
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
            page if self.first_use(page) => page,
            _ if self.held => Page::Lock,
            page => page,
        };
        // After the flow ended only a restart helps, so its page stays.
        let page = match page {
            Page::Lock | Page::Users if self.flow.phase() == Phase::Unavailable => Page::Auth,
            page => page,
        };
        if matches!(page, Page::Lock | Page::Users | Page::Installer) {
            self.just_created = None;
        }
        // Onboarding secrets survive only the forward steps that need them;
        // any other page change zeroizes them, and leaving onboarding also
        // drops the name, so nothing partial remains.
        if !matches!(page, Page::Storage | Page::Summary) {
            self.secret.clear();
            self.confirm.clear();
            self.summary.clear();
        }
        if !self.first_use(page) {
            self.name.clear();
        }
        if !recovery(page) {
            if self.recovery != Recovery::None {
                self.enrolment.abandon();
            }
            if self.recovery == Recovery::Checking {
                self.doubt_setup();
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
                ) || self.first_use(page),
            );
        }
        // The pages of the place and the time belong to Settings.
        if page != Page::Settings && (self.first_use(page) || !onboarding(page)) {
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
        self.name_layout();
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
        // First: it can bring back the language of the notice.
        self.enter_setup();
        self.gap = Gap::None;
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

    /// The keyboard layout of the stored settings, or English (US) while it is not known.
    /// A secret field and a name take only ASCII, so a layout without Latin letters
    /// leaves them to English (US) too.
    fn key_layout(&self, latin: bool) -> &'static ui_core::Layout {
        let stored = self.service.as_ref().and_then(settings::Client::keyboard);
        let number = self.setup.keys.chosen.or(stored).unwrap_or(0);
        let layout = ui_core::Layout::numbered(number);
        if latin && !layout.latin {
            ui_core::Layout::numbered(0)
        } else {
            layout
        }
    }
    /// A shortcut follows the letter of the key, for the desktop and for every app.
    pub(crate) fn name_key(&self, key: &mut KeyboardEvent) -> Struck {
        self.typing.name(self.key_layout(false), key)
    }
    /// Call this once the input service has confirmed the key of `name_key`.
    pub fn strike(&mut self, struck: Struck) {
        self.typing.strike(struck);
    }
    pub(crate) fn text_for_app(
        &mut self,
        key: KeyboardEvent,
        app: (usize, u64),
    ) -> Option<crate::typing::Text> {
        let layout = self.key_layout(false);
        self.typing.text(layout, key, app)
    }
    /// After each settings reply, and each change of the language or the page.
    fn name_layout(&mut self) {
        if self.page == Page::Settings {
            return self.name_rows();
        }
        if !matches!(self.page, Page::Auth | Page::Password | Page::RecoveryCopy) {
            return;
        }
        self.summary.clear();
        let layout = self.key_layout(true);
        if !core::ptr::eq(layout, ui_core::Layout::numbered(0)) {
            // Every language has the word, a colon and the name.
            let word = UI.keyboard_layout().split_inclusive(':').next();
            let _ = write!(
                self.summary,
                "{} {}",
                word.unwrap_or(""),
                keys::name(layout)
            );
        }
    }
    /// The rows of Settings that name a choice.
    fn name_rows(&mut self) {
        self.settings.name_zone();
        self.settings.name_keys(keys::name(self.key_layout(false)));
    }
    /// Beside a password: the layout that its keys really have.
    fn layout_line(&self) -> &str {
        if self.summary.len == 0 {
            UI.keyboard_layout()
        } else {
            self.summary.as_str()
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
        if self.stops_here() && !self.ended() {
            self.notice.set(UI.app_stop_locked());
        } else {
            self.warn_stop(UI.app_stop_timeout());
        }
    }
    fn warns(&self) -> bool {
        (self.page == Page::Session || self.stops_here())
            && self.notice.as_str().ends_with(UI.storage_unconfirmed())
    }
    /// The person read for a second that changes may be lost. A second request goes on.
    fn knows(&self) -> bool {
        let read = |since| self.service_now.saturating_sub(since) >= MONOTONIC_HZ;
        self.warns() && self.warned.is_some_and(read)
    }
    /// A second request that also goes on while the disk is busy, and without an app that does
    /// not close. Under the lock somebody else can ask it, so there it does not.
    pub(crate) fn stops_anyway(&self) -> bool {
        self.knows() && !self.stops_here()
    }
    /// Why the computer stays on and, where it does, that a second request goes on.
    fn warn_stop(&mut self, why: &str) {
        self.notice.set(why);
        if !self.stops_here() {
            let _ = write!(self.notice, " {}", UI.storage_unconfirmed());
        }
    }
    /// Everything that was drawn is on the screen. On a black screen the time to read the
    /// warning starts again.
    pub(crate) fn warning_painted(&mut self, now: u64, visible: bool) {
        self.warned = (visible && self.warns()).then(|| self.warned.unwrap_or(now));
    }
    /// Say what becomes of the stop that the user asked for.
    fn say_stop(&mut self, text: &str) {
        // On these pages the focus stays on the action that the user chose.
        if self.page != Page::Session && !self.stops_here() {
            self.open(Page::Session);
        }
        self.stop_said = self.now_ms;
        self.notice.set(text);
    }
    pub(crate) fn says_stopping(&self) -> bool {
        self.notice.as_str() == UI.ins_stopping()
    }
    pub(crate) fn say_stopping(&mut self) {
        self.say_stop(UI.ins_stopping());
    }
    /// `state` is the kernel's: 1 every write was confirmed, 2 one was not and will not
    /// be, anything else a request still runs. Then a second request goes on, once the
    /// warning was visible for a second, so that a double click does not skip it.
    pub(crate) fn storage_allows_stop(&mut self, state: u64) -> bool {
        if !self.warns() {
            self.warned = None;
        }
        let goes_on = match state {
            1 => true,
            2 => self.knows(),
            _ => self.stops_anyway(),
        };
        if !goes_on {
            let before = (self.notice.bytes, self.notice.len);
            self.say_stop(UI.storage_unconfirmed());
            if state != 2 {
                self.warn_stop(UI.storage_busy());
            }
            // Nobody read a new text yet.
            if before != (self.notice.bytes, self.notice.len) {
                self.warned = None;
            }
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

    fn results(&self) -> [Option<(&str, Icon, u8)>; 5] {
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
            use nieuw_os_graphics::text::labels::{dutch, ENGLISH};
            let alternate = if ui.language_tag() == "en" {
                dutch()
            } else {
                &ENGLISH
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
            let session = [ui, alternate].iter().any(|l| {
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
                    self.settings.label(target, view),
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
            ASK_KEYS if self.sign_in_form() && self.enabled(self.keys_row()) => self.ask_keys(),
            ASK_KEYS if self.page == Page::RecoveryCopy && self.reset == Reset::Key => {
                self.ask_keys()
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
                self.pressed_at = Some(self.now_ms);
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
            setup::CHOICE..=setup::FIELD if setup::choice_page(self.page) => {
                self.choose_setup(action)
            }
            action if self.is_keys(action) => self.choose_keys(action),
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
            64..=125 => return self.activate_setting(action),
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
}

/// The desktop to try from a USB drive.
pub(crate) const TRY: bool = cfg!(feature = "try-session");
/// The trial installation on one computer (issue #2398).
pub(crate) const TRIAL: bool = cfg!(feature = "trial-installation");

/// What this kind of system says on every page, whole and short.
pub(crate) fn notice() -> Option<[&'static str; 2]> {
    if TRIAL {
        Some([UI.trial_notice(), UI.trial_notice_short()])
    } else if TRY {
        Some([UI.try_nothing_kept(), UI.try_nothing_kept_short()])
    } else {
        None
    }
}

/// The longest of them that fits. It is in the bar of every page, also beside open windows.
fn fitting([whole, short]: [&'static str; 2], fits: impl Fn(&str) -> bool) -> &'static str {
    if fits(whole) {
        whole
    } else {
        short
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
    width: impl Fn(&str) -> u32,
    available: u32,
) -> (&str, usize) {
    while cursor > 0 && width(&label[..cursor]) > available {
        let first = label.chars().next().unwrap().len_utf8();
        cursor -= first;
        label = &label[first..];
    }
    while label.len() > cursor && width(label) > available {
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

#[cfg(test)]
mod orbitaal_contrast;
#[cfg(test)]
mod visual_interaction_tests;

#[cfg(test)]
mod profile_input_tests;

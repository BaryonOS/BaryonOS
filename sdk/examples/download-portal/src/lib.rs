//! FR-A05 interim: the labelled download portal as app-local state and scalar
//! tiles. It is not a browser: it fetches one `http://` address through the
//! bounded `net-fetch` client and hands the body to a save step, but never
//! parses, renders or runs what it fetched. The crate holds no network, file or
//! display authority; the native adapter passes in only what its granted
//! transport and save portal returned.
//!
//! Invariants:
//! 1. Every frame identifies the portal as distinct from a browser.
//! 2. No fetched byte reaches this crate; it only sees counts and outcomes,
//!    so nothing fetched can be shown, interpreted or executed.
//! 3. A fetch request leaves [`App::input`] only for an address that
//!    `net_fetch::Url` accepts; `https://` is refused visibly, never
//!    downgraded.
//! 4. Save confirmation appears only after the save step reports success.
//! 5. A tile may be acknowledged only for the current frame, in order.
#![no_std]
#![forbid(unsafe_code)]

use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::theme::{self, Palette};
use nieuw_os_graphics::{Canvas, Font, Rect, Size, Weight};
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use ui_core::{KeyAction, PhysicalKey};

/// Longest address the field accepts, in bytes (ASCII only).
pub const URL_MAX: usize = 256;
/// Upper bound the native shell passes to `net_fetch::Limits::max_body`.
// shortcut: a sealed volume object holds at most 64,896 bytes once FR-B02V is
// wired (S, #1067); 63 KiB stays below it. Raise only with S's versioned
// larger volume format, never by chunking across objects.
pub const MAX_BODY: u64 = 63 * 1024;
const PREFIX: &[u8] = b"http://";

// Logical layout in 1x pixels; the renderer multiplies by the slot scale.
const PAD: u32 = 24;
const HEADER: u32 = 56;
const BAND: u32 = 56;
const FIELD_LABEL: u32 = HEADER + BAND + 16;
const FIELD: u32 = FIELD_LABEL + 24;
const FIELD_HEIGHT: u32 = 36;
const BUTTON: u32 = FIELD + FIELD_HEIGHT + 12;
const BUTTON_HEIGHT: u32 = 36;
const STATUS: u32 = BUTTON + BUTTON_HEIGHT + 20;
const LINE: u32 = 24;
const FOOTER: u32 = 32;

/// Why a fetch or save ended without a saved file. Nothing was saved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Url,
    Https,
    NotFound,
    Denied,
    Timeout,
    Malformed,
    TooLarge,
    Quota,
    Truncated,
    Redirect(u16),
    Status(u16),
    Network,
    Cancelled,
    SaveUnavailable,
    SaveFailed,
}

impl From<net_fetch::Error> for Failure {
    fn from(error: net_fetch::Error) -> Self {
        use net_fetch::{Error as E, SinkError as S, TransportError as T};
        match error {
            E::Url => Self::Url,
            E::Unsupported => Self::Https,
            E::NotFound | E::Transport(T::NotFound) => Self::NotFound,
            E::Denied | E::Transport(T::Denied) => Self::Denied,
            E::Timeout | E::Transport(T::Timeout) => Self::Timeout,
            E::Malformed => Self::Malformed,
            E::TooLarge | E::Sink(S::Full) => Self::TooLarge,
            E::Sink(S::Quota) => Self::Quota,
            E::Sink(S::Failed) => Self::SaveFailed,
            E::Truncated => Self::Truncated,
            E::Redirect(code) => Self::Redirect(code),
            E::Status(code) => Self::Status(code),
            E::Transport(_) => Self::Network,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Editing,
    Fetching,
    /// The whole body arrived and waits for an explicit save.
    Fetched {
        bytes: u64,
    },
    Saving {
        bytes: u64,
    },
    Saved {
        bytes: u64,
    },
    Failed(Failure),
}

/// What the native shell must do after [`App::input`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    None,
    /// Fetch [`App::url`]; report with [`App::fetched`] or [`App::failed`].
    Fetch,
    /// Save the fetched body; report with [`App::saved`] or [`App::failed`].
    Save,
    /// Discard any held body; the app already shows the end state.
    Discard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Configuration,
    Tile,
    Capacity,
    ObsoleteFrame,
    /// A report that does not match the current phase.
    Unexpected,
    Exhausted,
}

/// Returned only after a tile was rendered; acknowledge it only after the
/// real surface blit/COMMIT succeeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tile {
    generation: u64,
    epoch: u64,
    index: u64,
    rectangle: Rectangle,
}

impl Tile {
    pub const fn frame(self) -> u64 {
        self.generation
    }
    pub const fn index(self) -> u64 {
        self.index
    }
    pub const fn rectangle(self) -> Rectangle {
        self.rectangle
    }
}

/// Accessible state: the window label, the field and the visible status.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Semantics<'a> {
    pub label: &'static str,
    pub url: &'a str,
    pub phase: Phase,
    pub status: &'static str,
    pub action: &'static str,
    pub focused: bool,
    pub presented: bool,
}

pub struct App {
    geometry: Geometry,
    scale: u32,
    url: [u8; URL_MAX],
    length: usize,
    shown_start: usize,
    shown_width: u32,
    phase: Phase,
    generation: u64,
    next_ack: u64,
    presented: bool,
    focused: bool,
    /// System high contrast from the compositor's Appearance event.
    high_contrast: bool,
}

fn localized(english: &'static str, dutch: &'static str) -> &'static str {
    if UI.language_tag == "nl" {
        dutch
    } else {
        english
    }
}

/// Localized phase status. It never includes fetched text.
pub fn status(phase: Phase) -> &'static str {
    match phase {
        Phase::Editing => localized(
            "Enter an address and select Fetch.",
            "Typ een http-adres en kies Ophalen.",
        ),
        Phase::Fetching => localized("Fetching...", "Bezig met ophalen..."),
        Phase::Fetched { .. } => localized(
            "File fetched without opening it.",
            "Opgehaald. De inhoud wordt niet geopend.",
        ),
        Phase::Saving { .. } => localized("Saving...", "Bezig met opslaan..."),
        Phase::Saved { .. } => localized("Saved to Files.", "Opgeslagen in Bestanden."),
        Phase::Failed(failure) => match failure {
            Failure::Url => localized("Invalid HTTP address.", "Dit is geen geldig http-adres."),
            Failure::Https => localized(
                "HTTPS is unavailable. The portal never switches to HTTP.",
                "https wordt nog niet ondersteund. Er wordt niet teruggevallen op http.",
            ),
            Failure::NotFound => localized("Address not found.", "Adres niet gevonden."),
            Failure::Denied => localized(
                "This app has no network permission for this address.",
                "Deze app heeft geen netwerkrecht voor dit adres.",
            ),
            Failure::Timeout => {
                localized("The request timed out.", "Geen antwoord binnen de tijd.")
            }
            Failure::Malformed => localized(
                "The server sent an invalid response.",
                "Het antwoord van de server is ongeldig.",
            ),
            Failure::TooLarge => localized(
                "The file exceeds 63 KiB.",
                "Het bestand is groter dan 63 KiB.",
            ),
            Failure::Quota => localized(
                "Not enough space in Files.",
                "Te weinig ruimte in Bestanden.",
            ),
            Failure::Truncated => localized(
                "The connection closed before the file arrived in full.",
                "De verbinding stopte voor het einde.",
            ),
            Failure::Redirect(_) => localized(
                "The portal did not follow the redirect.",
                "De server verwijst door. Het portaal volgt dat niet vanzelf.",
            ),
            Failure::Status(_) => localized(
                "The server refused the file.",
                "De server weigerde het bestand.",
            ),
            Failure::Network => localized("Network error.", "Netwerkfout."),
            Failure::Cancelled => localized("Cancelled.", "Afgebroken."),
            Failure::SaveUnavailable => localized(
                "Saving to Files is unavailable here.",
                "Opslaan in Bestanden is hier nog niet beschikbaar.",
            ),
            Failure::SaveFailed => localized("Save failed.", "Opslaan mislukt."),
        },
    }
}

impl App {
    pub fn new(geometry: Geometry, scale: u32) -> Result<Self, Error> {
        if geometry.validate().is_err() || !(1..=2).contains(&scale) {
            return Err(Error::Configuration);
        }
        let r = geometry.assigned;
        if u32::from(r.width) < 320 * scale
            || u32::from(r.height) < (STATUS + 3 * LINE + FOOTER) * scale
        {
            return Err(Error::Configuration);
        }
        let mut url = [0u8; URL_MAX];
        url[..PREFIX.len()].copy_from_slice(PREFIX);
        let mut app = Self {
            geometry,
            scale,
            url,
            length: PREFIX.len(),
            shown_start: 0,
            shown_width: 0,
            phase: Phase::Editing,
            generation: 1,
            next_ack: 0,
            presented: false,
            focused: false,
            high_contrast: false,
        };
        app.update_address_view();
        Ok(app)
    }

    pub const fn generation(&self) -> u64 {
        self.generation
    }

    pub const fn phase(&self) -> Phase {
        self.phase
    }

    /// The address as typed; only ASCII bytes are ever inserted.
    pub fn url(&self) -> &str {
        core::str::from_utf8(&self.url[..self.length]).unwrap_or("")
    }

    pub fn semantics(&self) -> Semantics<'_> {
        Semantics {
            label: localized(
                "Download portal, not a browser",
                "Downloadportaal, geen browser",
            ),
            url: self.url(),
            phase: self.phase,
            status: status(self.phase),
            action: self.action_label(),
            focused: self.focused,
            presented: self.presented,
        }
    }

    fn action_label(&self) -> &'static str {
        match self.phase {
            Phase::Editing | Phase::Failed(_) | Phase::Saved { .. } => {
                localized("Fetch", "Ophalen")
            }
            Phase::Fetching => localized("Cancel", "Afbreken"),
            Phase::Saving { .. } => "",
            Phase::Fetched { .. } => localized("Save to Files", "Opslaan in Bestanden"),
        }
    }

    /// The whole body arrived; it waits for an explicit save.
    pub fn fetched(&mut self, bytes: u64) -> Result<(), Error> {
        match self.phase {
            Phase::Fetching => self.set(Phase::Fetched { bytes }),
            _ => Err(Error::Unexpected),
        }
    }

    pub fn saved(&mut self) -> Result<(), Error> {
        match self.phase {
            Phase::Saving { bytes } => self.set(Phase::Saved { bytes }),
            _ => Err(Error::Unexpected),
        }
    }

    /// A fetch or save ended without a saved file.
    pub fn failed(&mut self, failure: Failure) -> Result<(), Error> {
        match self.phase {
            Phase::Fetching | Phase::Saving { .. } => self.set(Phase::Failed(failure)),
            _ => Err(Error::Unexpected),
        }
    }

    fn set(&mut self, phase: Phase) -> Result<(), Error> {
        self.phase = phase;
        self.changed()
    }

    fn changed(&mut self) -> Result<(), Error> {
        self.generation = self.generation.checked_add(1).ok_or(Error::Exhausted)?;
        self.update_address_view();
        self.next_ack = 0;
        self.presented = false;
        Ok(())
    }

    /// The primary action of the current phase (Enter or the button).
    fn activate(&mut self) -> Action {
        match self.phase {
            Phase::Editing | Phase::Failed(_) | Phase::Saved { .. } => {
                match net_fetch::Url::parse(self.url()) {
                    Ok(_) => {
                        self.phase = Phase::Fetching;
                        Action::Fetch
                    }
                    Err(error) => {
                        self.phase = Phase::Failed(error.into());
                        Action::None
                    }
                }
            }
            Phase::Fetched { bytes } => {
                self.phase = Phase::Saving { bytes };
                Action::Save
            }
            Phase::Fetching => self.cancel(),
            Phase::Saving { .. } => Action::None,
        }
    }

    fn cancel(&mut self) -> Action {
        match self.phase {
            Phase::Fetching | Phase::Fetched { .. } => {
                self.phase = Phase::Failed(Failure::Cancelled);
                Action::Discard
            }
            Phase::Failed(_) | Phase::Saved { .. } => {
                self.phase = Phase::Editing;
                Action::None
            }
            // A submitted save has no cancellation acknowledgement.
            Phase::Editing | Phase::Saving { .. } => Action::None,
        }
    }

    fn edit(&mut self, key: PhysicalKey, shift: bool) {
        // The address is fixed while a fetch, a held body or a save exists.
        if !matches!(
            self.phase,
            Phase::Editing | Phase::Failed(_) | Phase::Saved { .. }
        ) {
            return;
        }
        if key == PhysicalKey::Backspace {
            self.length = self.length.saturating_sub(1);
        } else if let Some(byte) = ascii(key, shift) {
            if self.length == URL_MAX {
                return;
            }
            self.url[self.length] = byte;
            self.length += 1;
        } else {
            return;
        }
        // Editing a finished or failed address starts a new one.
        self.phase = Phase::Editing;
    }

    /// The words changed: draw all of it again and keep everything else.
    pub fn language_changed(&mut self) -> Result<(), Error> {
        self.changed()
    }

    /// Apply an acknowledged input-service event or a local cancellation.
    /// The native adapter owns sequence/ACK and must never commit a rejected
    /// or superseded offer; this function grants no authority.
    pub fn input(&mut self, event: Event) -> Result<Action, Error> {
        let before = (self.phase, self.length, self.high_contrast);
        let mut action = Action::None;
        match event {
            Event::PointerLeave => {}
            Event::Appearance { high_contrast } => self.high_contrast = high_contrast,
            Event::Cancel(_) => self.focused = false,
            Event::Key(key) => {
                self.focused = true;
                let m = key.modifiers;
                if !matches!(key.action, KeyAction::Release)
                    && !m.alt()
                    && !m.super_key()
                    && !m.control()
                {
                    action = match key.key {
                        PhysicalKey::Enter | PhysicalKey::KeypadEnter | PhysicalKey::Escape
                            if key.action == KeyAction::Repeat =>
                        {
                            Action::None
                        }
                        PhysicalKey::Enter | PhysicalKey::KeypadEnter => self.activate(),
                        PhysicalKey::Escape => self.cancel(),
                        other => {
                            self.edit(other, m.shift());
                            Action::None
                        }
                    };
                }
            }
            Event::Mouse { input, x, y } => {
                let r = self.geometry.assigned;
                if input.x_overflow
                    || input.y_overflow
                    || x < r.x
                    || y < r.y
                    || x - r.x >= u32::from(r.width)
                    || y - r.y >= u32::from(r.height)
                {
                    return Ok(Action::None);
                }
                self.focused = true;
                let (x, y) = ((x - r.x) / self.scale, (y - r.y) / self.scale);
                if input.buttons.left()
                    && input.changed.left()
                    && (BUTTON..BUTTON + BUTTON_HEIGHT).contains(&y)
                    && (PAD..PAD + self.inner_width()).contains(&x)
                {
                    action = self.activate();
                }
            }
        }
        // Focus changes nothing visible, so only content and palette changes start a frame.
        if (self.phase, self.length, self.high_contrast) != before {
            self.changed()?;
        }
        Ok(action)
    }

    fn inner_width(&self) -> u32 {
        u32::from(self.geometry.assigned.width) / self.scale - 2 * PAD
    }

    /// Trim the ASCII address once for this frame, before any tile is drawn.
    /// Geometry/scale are fixed for the app lifetime; every content change
    /// refreshes both the visible suffix and the caret's logical position.
    fn update_address_view(&mut self) {
        let font = Font::new(Size::Body, Weight::Regular, self.scale == 2);
        let room = self.inner_width() - 24;
        let mut start = 0;
        let mut width = font.measure(self.url()).div_ceil(self.scale);
        while start < self.length && width > room {
            start += 1;
            width = font.measure(&self.url()[start..]).div_ceil(self.scale);
        }
        self.shown_start = start;
        self.shown_width = width;
    }

    /// Render one 32x8 surface tile into a caller-owned 0x00RRGGBB buffer.
    pub fn render_tile(&self, index: u64, out: &mut [u32]) -> Result<Tile, Error> {
        let rectangle = self.geometry.rectangle(index).map_err(|_| Error::Tile)?;
        let count = rectangle.bytes() / 4;
        if out.len() < count {
            return Err(Error::Capacity);
        }
        let canvas = Canvas::new(
            Rect::new(
                rectangle.x as i32,
                rectangle.y as i32,
                u32::from(rectangle.width),
                u32::from(rectangle.height),
            ),
            &mut out[..count],
        )
        .map_err(|_| Error::Tile)?;
        let mut paint = Paint {
            canvas,
            scale: self.scale,
            palette: if self.high_contrast {
                theme::ORBITAAL_CONTRAST
            } else {
                theme::ORBITAAL_DARK
            },
        };
        self.paint(&mut paint);
        Ok(Tile {
            generation: self.generation,
            epoch: self.geometry.epoch,
            index,
            rectangle,
        })
    }

    pub fn acknowledge(&mut self, tile: Tile) -> Result<(), Error> {
        if tile.generation != self.generation
            || tile.epoch != self.geometry.epoch
            || tile.index != self.next_ack
            || self.geometry.rectangle(tile.index).ok() != Some(tile.rectangle)
        {
            return Err(Error::ObsoleteFrame);
        }
        self.next_ack += 1;
        self.presented = self.next_ack == self.geometry.tiles();
        Ok(())
    }

    fn paint(&self, p: &mut Paint<'_>) {
        let width = u32::from(self.geometry.assigned.width) / self.scale;
        let height = u32::from(self.geometry.assigned.height) / self.scale;
        let inner = self.inner_width();
        let palette = p.palette;
        p.canvas.clear(palette.background);
        p.fill(0, 0, width, HEADER, palette.surface);
        p.text(
            PAD,
            16,
            localized("Download portal", "Downloadportaal"),
            Size::Title,
            Weight::Semibold,
            palette.text,
        );
        // The label band: drawn in every frame, never scrolled or replaced.
        p.fill(0, HEADER, width, BAND, palette.accent_soft);
        p.fill(0, HEADER, 4, BAND, palette.accent);
        p.text(
            PAD,
            HEADER + 8,
            localized("Not a browser", "Geen browser"),
            Size::Body,
            Weight::Semibold,
            palette.text,
        );
        p.text(
            PAD,
            HEADER + 32,
            localized(
                "Saves files without opening them.",
                "Toont geen pagina's; slaat alleen op.",
            ),
            Size::Small,
            Weight::Regular,
            palette.muted,
        );
        p.text(
            PAD,
            FIELD_LABEL,
            localized("Address (http:// only)", "Adres (alleen http://)"),
            Size::Small,
            Weight::Regular,
            palette.muted,
        );
        p.fill(PAD, FIELD, inner, FIELD_HEIGHT, palette.border);
        p.fill(
            PAD + 1,
            FIELD + 1,
            inner - 2,
            FIELD_HEIGHT - 2,
            palette.surface,
        );
        // Show the end of a long address, where typing happens.
        p.text(
            PAD + 10,
            FIELD + 7,
            &self.url()[self.shown_start..],
            Size::Body,
            Weight::Regular,
            palette.text,
        );
        if matches!(
            self.phase,
            Phase::Editing | Phase::Failed(_) | Phase::Saved { .. }
        ) {
            let caret = PAD + 10 + self.shown_width + 1;
            p.fill(caret, FIELD + 7, 2, 22, palette.accent);
        }
        let action = self.action_label();
        if !action.is_empty() {
            p.fill(PAD, BUTTON, inner, BUTTON_HEIGHT, palette.accent);
            p.text(
                PAD + 12,
                BUTTON + 8,
                action,
                Size::Body,
                Weight::Semibold,
                palette.surface,
            );
        }
        let mut row = 0;
        let font = p.font(Size::Body, Weight::Regular);
        wrap(status(self.phase), font, inner * self.scale, &mut |line| {
            p.text(
                PAD,
                STATUS + row * LINE,
                line,
                Size::Body,
                Weight::Regular,
                palette.text,
            );
            row += 1;
        });
        let count = match self.phase {
            Phase::Fetched { bytes } | Phase::Saving { bytes } | Phase::Saved { bytes } => {
                Some((bytes, byte_unit(bytes)))
            }
            Phase::Failed(Failure::Redirect(code) | Failure::Status(code)) => Some((
                u64::from(code),
                localized(" (HTTP status)", " (HTTP-status)"),
            )),
            _ => None,
        };
        if let Some((number, unit)) = count {
            let mut digits = [0u8; 20];
            let digits = core::str::from_utf8(decimal(number, &mut digits)).unwrap_or("?");
            let y = STATUS + row * LINE;
            p.text(PAD, y, digits, Size::Body, Weight::Semibold, palette.text);
            let x = PAD + p.measure(digits, Size::Body, Weight::Semibold);
            p.text(x, y, unit, Size::Body, Weight::Regular, palette.muted);
        }
        let footer = height - FOOTER;
        p.fill(0, footer, width, FOOTER, palette.surface);
        p.fill(0, footer, width, 1, palette.border);
        p.text(
            PAD,
            footer + 8,
            if action.is_empty() {
                localized("Waiting for confirmation", "Wacht op de bevestiging")
            } else {
                localized(
                    "Enter to select · Esc to go back",
                    "Enter kiezen · Esc terug",
                )
            },
            Size::Small,
            Weight::Regular,
            palette.muted,
        );
    }
}

/// US-layout ASCII for the characters an http address needs; nothing else.
fn ascii(key: PhysicalKey, shift: bool) -> Option<u8> {
    use PhysicalKey::*;
    const LETTERS: [PhysicalKey; 26] = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    const DIGITS: [PhysicalKey; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    if let Some(at) = LETTERS.iter().position(|k| *k == key) {
        return Some(if shift { b'A' } else { b'a' } + at as u8);
    }
    if let Some(at) = DIGITS.iter().position(|k| *k == key) {
        return Some(if shift {
            b")!@#$%^&*("[at]
        } else {
            b'0' + at as u8
        });
    }
    Some(match (key, shift) {
        (Period, false) | (KeypadDecimal, _) => b'.',
        (Slash, false) | (KeypadDivide, _) => b'/',
        (Slash, true) => b'?',
        (Semicolon, true) => b':',
        (Minus, false) | (KeypadSubtract, _) => b'-',
        (Minus, true) => b'_',
        (Equal, false) => b'=',
        (Equal, true) | (KeypadAdd, _) => b'+',
        (Backquote, true) => b'~',
        (Comma, false) => b',',
        _ => return None,
    })
}

/// Greedy word wrap of `line` into pieces at most `width` physical pixels
/// wide; a word wider than `width` is broken between characters.
fn wrap(line: &'static str, font: Font, width: u32, emit: &mut impl FnMut(&'static str)) {
    let mut rest = line;
    while !rest.is_empty() {
        if font.measure(rest) <= width {
            return emit(rest);
        }
        let mut cut = None;
        for (at, _) in rest.match_indices(' ').filter(|(at, _)| *at > 0) {
            if font.measure(&rest[..at]) > width {
                break;
            }
            cut = Some(at);
        }
        let cut = cut.unwrap_or_else(|| {
            let mut end = rest.chars().next().map_or(rest.len(), char::len_utf8);
            for (at, ch) in rest.char_indices().skip(1) {
                if font.measure(&rest[..at + ch.len_utf8()]) > width {
                    break;
                }
                end = at + ch.len_utf8();
            }
            end
        });
        emit(&rest[..cut]);
        rest = rest[cut..].trim_start_matches(' ');
    }
}

fn byte_unit(bytes: u64) -> &'static str {
    if bytes == 1 {
        " byte"
    } else {
        " bytes"
    }
}

#[test]
fn only_one_byte_is_singular_in_both_languages() {
    assert_eq!(byte_unit(0), " bytes");
    assert_eq!(byte_unit(1), " byte");
    assert_eq!(byte_unit(2), " bytes");
}

fn decimal(mut value: u64, digits: &mut [u8; 20]) -> &[u8] {
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &digits[at..];
        }
    }
}

struct Paint<'a> {
    canvas: Canvas<'a>,
    scale: u32,
    palette: Palette,
}

impl Paint<'_> {
    fn fill(&mut self, x: u32, y: u32, width: u32, height: u32, color: u32) {
        let r = Rect::new(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            width * self.scale,
            height * self.scale,
        );
        if r.intersects(self.canvas.bounds()) {
            self.canvas.fill_rect(r, color);
        }
    }
    fn font(&self, size: Size, weight: Weight) -> Font {
        Font::new(size, weight, self.scale == 2)
    }
    /// Logical width of `text`.
    fn measure(&self, text: &str, size: Size, weight: Weight) -> u32 {
        self.font(size, weight).measure(text).div_ceil(self.scale)
    }
    fn text(&mut self, x: u32, y: u32, text: &str, size: Size, weight: Weight, color: u32) {
        let font = self.font(size, weight);
        let bounds = Rect::new(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            font.measure(text).max(1),
            font.height(),
        );
        // Skip glyph work for lines outside this tile.
        if bounds.intersects(self.canvas.bounds()) {
            self.canvas.text(bounds.x, bounds.y, text, font, color);
        }
    }
}

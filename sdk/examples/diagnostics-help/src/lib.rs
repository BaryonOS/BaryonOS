//! FR-A10 step 2: the diagnostics and offline help app as app-local
//! state and scalar tiles. The crate holds no journal, file, network, device
//! or display authority. The native adapter passes in only what a granted,
//! scoped status source returned; without one the diagnostics tab says so and
//! never shows an invented system status.
//!
//! Invariants:
//! 1. An [`Entry`] has no field for privileged detail (process identity,
//!    executable digest, fault context), so neither the screen nor an export
//!    can show it.
//! 2. A loaded page holds at most [`MAX_ENTRIES`] records in strictly
//!    ascending sequence order; anything else is refused and leaves the
//!    previous state unchanged.
//! 3. [`App::export`] writes nothing unless the whole export fits.
//! 4. A tile may be acknowledged only for the current frame, in order.
#![no_std]
#![forbid(unsafe_code)]

pub mod help;

use help::{Topic, ENGLISH_TOPICS, TOPICS};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::theme::{self, Palette};
use nieuw_os_graphics::{Canvas, Font, Rect, Size, Weight};
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::{Geometry, Rectangle};
pub use system_journal::{Severity, Subsystem};
use ui_core::{KeyAction, PhysicalKey};

pub const MAX_ENTRIES: usize = 32;
/// Product name as shown to the user; exactly this spelling.
pub const PRODUCT: &str = "Baryon OS";

// Logical layout in 1x pixels; the renderer multiplies by the slot scale.
const PAD: u32 = 24;
const HEADER: u32 = 56;
const TABS: u32 = 40;
const CONTENT: u32 = HEADER + TABS + 12;
const ROW: u32 = 36;
const LINE: u32 = 24;
const FOOTER: u32 = 32;
const TOPIC_BODY: u32 = CONTENT + 84;
const TAB_DIAGNOSTICS_X: u32 = PAD + 76;
const TAB_SYSTEM_X: u32 = PAD + 184;
const TAB_END_X: u32 = PAD + 272;
const SYSTEM_ROW: u32 = 28;
const SYSTEM_ROWS: usize = 4;

/// A compact header leaves one full text line at the accepted 176px minimum.
/// Coordinates are shared by paint, scrolling and hit testing.
#[derive(Clone, Copy)]
struct Layout {
    compact: bool,
    header: u32,
    tabs: u32,
    content: u32,
    topic_body: u32,
    diagnostic_body: u32,
}

impl Layout {
    fn for_height(height: u32) -> Self {
        if height < TOPIC_BODY + LINE + FOOTER {
            Self {
                compact: true,
                header: 32,
                tabs: 32,
                content: 68,
                topic_body: 112,
                diagnostic_body: 112,
            }
        } else {
            Self {
                compact: false,
                header: HEADER,
                tabs: TABS,
                content: CONTENT,
                topic_body: TOPIC_BODY,
                diagnostic_body: CONTENT + 2 * LINE,
            }
        }
    }
}

/// One record of a redacted journal page, as a scoped source returned it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub sequence: u64,
    pub severity: Severity,
    pub subsystem: Subsystem,
    /// True when the source removed privileged detail from this record.
    pub redacted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    /// No status source was granted to this app instance.
    NotGranted,
    /// The source refused the request (scope or privilege).
    Denied,
    /// One page from a granted source.
    Granted { count: usize, overwritten: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tab {
    Help,
    Diagnostics,
    System,
}

/// Information already available to this process. No journal or host data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemInfo {
    pub surface: (u32, u32),
    pub window: (u16, u16),
    pub scale_percent: u32,
    pub kernel_abi: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Configuration,
    Tile,
    Capacity,
    ObsoleteFrame,
    TooManyEntries,
    Unordered,
    NothingToExport,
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Semantics {
    pub tab: Tab,
    /// The selected help topic; `open` says whether its text is shown.
    pub topic: &'static str,
    pub open: bool,
    pub source: Source,
    pub status: &'static str,
    pub focused: bool,
    pub presented: bool,
}

pub struct App {
    geometry: Geometry,
    scale: u32,
    kernel_abi: Option<(u32, u32)>,
    tab: Tab,
    topic: usize,
    open: bool,
    dutch_help: bool,
    scroll: usize,
    source: Source,
    entries: [Option<Entry>; MAX_ENTRIES],
    generation: u64,
    next_ack: u64,
    presented: bool,
    focused: bool,
    /// System high contrast from the compositor's Appearance event.
    high_contrast: bool,
}

fn dutch() -> bool {
    UI.language_tag == "nl"
}

fn localized(english: &'static str, other: &'static str) -> &'static str {
    if dutch() {
        other
    } else {
        english
    }
}

pub fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Debug => localized("Debug", "Detail"),
        Severity::Info => localized("Info", "Info"),
        Severity::Warning => localized("Warning", "Waarschuwing"),
        Severity::Error => localized("Error", "Fout"),
        Severity::Critical => localized("Critical", "Kritiek"),
    }
}

/// Short explanation shown beside a record.
pub fn severity_explanation(severity: Severity) -> &'static str {
    match severity {
        Severity::Debug => localized("Technical detail", "Technisch detail"),
        Severity::Info => localized("Normal event", "Normale gebeurtenis"),
        Severity::Warning => localized("Needs attention", "Vraagt aandacht"),
        Severity::Error => localized("Operation failed", "Bewerking mislukt"),
        Severity::Critical => localized("Component stopped", "Onderdeel gestopt"),
    }
}

pub fn subsystem_label(subsystem: Subsystem) -> &'static str {
    match subsystem {
        Subsystem::Kernel => localized("Kernel", "Kern"),
        Subsystem::Process => localized("Processes", "Processen"),
        Subsystem::Capability => localized("Permissions", "Rechten"),
        Subsystem::Storage => localized("Storage", "Opslag"),
        Subsystem::Network => localized("Network", "Netwerk"),
        Subsystem::Runtime => localized("Runtime", "Uitvoering"),
        Subsystem::Security => localized("Security", "Beveiliging"),
        Subsystem::Update => localized("Updates", "Updates"),
    }
}

impl App {
    pub fn new(geometry: Geometry, scale: u32) -> Result<Self, Error> {
        Self::new_with_abi(geometry, scale, None)
    }

    pub fn new_with_abi(
        geometry: Geometry,
        scale: u32,
        kernel_abi: Option<(u32, u32)>,
    ) -> Result<Self, Error> {
        if geometry.validate().is_err() || !(1..=2).contains(&scale) {
            return Err(Error::Configuration);
        }
        let r = geometry.assigned;
        // The compact layout preserves two list rows or one complete body
        // line, including its heading/back target and the footer.
        if u32::from(r.width) < 320 * scale
            || u32::from(r.height) < (CONTENT + ROW + FOOTER) * scale
        {
            return Err(Error::Configuration);
        }
        Ok(Self {
            geometry,
            scale,
            kernel_abi,
            tab: Tab::Help,
            topic: 0,
            open: false,
            dutch_help: dutch(),
            scroll: 0,
            source: Source::NotGranted,
            entries: [None; MAX_ENTRIES],
            generation: 1,
            next_ack: 0,
            presented: false,
            focused: false,
            high_contrast: false,
        })
    }

    /// Repaint the current page on a new authenticated surface. The old
    /// focus and tile acknowledgements belong to the retired session.
    pub fn rebind(&mut self, geometry: Geometry) -> Result<(), Error> {
        if geometry.epoch == self.geometry.epoch {
            return Err(Error::Configuration);
        }
        Self::new(geometry, self.scale)?;
        self.changed()?;
        self.geometry = geometry;
        self.focused = false;
        self.scroll = self.scroll.min(self.max_scroll());
        self.reveal_topic();
        Ok(())
    }

    pub const fn generation(&self) -> u64 {
        self.generation
    }

    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        let count = match self.source {
            Source::Granted { count, .. } => count,
            _ => 0,
        };
        self.entries[..count].iter().flatten().copied()
    }

    pub fn system_info(&self) -> SystemInfo {
        let r = self.geometry.assigned;
        SystemInfo {
            surface: (self.geometry.width, self.geometry.height),
            window: (r.width, r.height),
            scale_percent: self.scale * 100,
            kernel_abi: self.kernel_abi,
        }
    }

    fn topics(&self) -> &'static [Topic] {
        if self.dutch_help {
            TOPICS
        } else {
            ENGLISH_TOPICS
        }
    }

    fn toggle_help_language(&mut self) {
        self.dutch_help = !self.dutch_help;
        self.scroll = 0;
        self.reveal_topic();
    }

    pub fn semantics(&self) -> Semantics {
        let status = match (self.tab, self.open, self.source) {
            (Tab::System, _, _) => localized("System information", "Systeemgegevens"),
            (Tab::Help, false, _) => localized("Choose a topic", "Kies een onderwerp"),
            (Tab::Help, true, _) => localized("Offline help", "Hulp, offline"),
            (Tab::Diagnostics, _, Source::NotGranted) => localized(
                "No diagnostic source granted",
                "Geen diagnosebron toegekend",
            ),
            (Tab::Diagnostics, _, Source::Denied) => {
                localized("Diagnostics denied", "Diagnose geweigerd")
            }
            (Tab::Diagnostics, _, Source::Granted { count: 0, .. }) => {
                localized("No messages", "Geen meldingen")
            }
            (Tab::Diagnostics, _, Source::Granted { .. }) => {
                localized("Redacted messages", "Afgeschermde meldingen")
            }
        };
        Semantics {
            tab: self.tab,
            topic: self.topics()[self.topic].title,
            open: self.open,
            source: self.source,
            status,
            focused: self.focused,
            presented: self.presented,
        }
    }

    /// The scoped source refused this app; nothing it held stays visible.
    pub fn deny(&mut self) -> Result<(), Error> {
        self.entries = [None; MAX_ENTRIES];
        self.source = Source::Denied;
        self.scroll = 0;
        self.reveal_topic();
        self.changed()
    }

    /// Show one page from a granted source. Refused input changes nothing.
    pub fn load(&mut self, page: &[Entry], overwritten: bool) -> Result<(), Error> {
        if page.len() > MAX_ENTRIES {
            return Err(Error::TooManyEntries);
        }
        if page
            .windows(2)
            .any(|pair| pair[0].sequence >= pair[1].sequence)
        {
            return Err(Error::Unordered);
        }
        self.entries = [None; MAX_ENTRIES];
        for (slot, entry) in self.entries.iter_mut().zip(page) {
            *slot = Some(*entry);
        }
        self.source = Source::Granted {
            count: page.len(),
            overwritten,
        };
        self.scroll = 0;
        self.reveal_topic();
        self.changed()
    }

    fn changed(&mut self) -> Result<(), Error> {
        self.generation = self.generation.checked_add(1).ok_or(Error::Exhausted)?;
        self.next_ack = 0;
        self.presented = false;
        Ok(())
    }

    fn logical_height(&self) -> u32 {
        u32::from(self.geometry.assigned.height) / self.scale
    }

    fn logical_width(&self) -> u32 {
        u32::from(self.geometry.assigned.width) / self.scale
    }

    fn layout(&self) -> Layout {
        Layout::for_height(self.logical_height())
    }

    /// Body-text lines wrapped to the window width, in display order.
    fn wrapped(&self, lines: &[&'static str], emit: &mut impl FnMut(&'static str)) {
        let font = Font::new(Size::Body, Weight::Regular, self.scale == 2);
        let width = (self.logical_width() - 2 * PAD) * self.scale;
        for line in lines {
            wrap(line, font, width, emit);
        }
    }

    fn wrapped_count(&self, lines: &[&'static str]) -> usize {
        let mut count = 0;
        self.wrapped(lines, &mut |_| count += 1);
        count
    }

    /// Lines that fit between `top` and the footer.
    fn fit(&self, top: u32) -> usize {
        (self.logical_height().saturating_sub(FOOTER + top) / LINE) as usize
    }

    fn rows(&self) -> usize {
        match (self.tab, self.open) {
            (Tab::Help, true) => self.wrapped_count(self.topics()[self.topic].lines),
            (Tab::Diagnostics, _) => match self.source {
                Source::Granted { count, .. } if count > 0 => count,
                _ => self.wrapped_count(self.diagnostic_message().1),
            },
            (Tab::Help, false) => self.topics().len(),
            (Tab::System, _) => SYSTEM_ROWS,
        }
    }

    fn page(&self) -> usize {
        let layout = self.layout();
        match (self.tab, self.open) {
            (Tab::System, _) => {
                ((self.logical_height() - FOOTER - layout.content) / SYSTEM_ROW) as usize
            }
            (Tab::Help, false) => {
                ((self.logical_height() - FOOTER - layout.content) / ROW) as usize
            }
            (Tab::Help, true) => self.fit(layout.topic_body),
            (Tab::Diagnostics, _) => self.fit(layout.diagnostic_body),
        }
    }

    fn max_scroll(&self) -> usize {
        self.rows().saturating_sub(self.page())
    }

    fn switch(&mut self, tab: Tab) {
        if self.tab != tab {
            self.tab = tab;
            self.open = false;
            self.scroll = 0;
            self.reveal_topic();
        }
    }

    fn reveal_topic(&mut self) {
        if self.tab == Tab::Help && !self.open {
            self.scroll = self.scroll.min(self.topic);
            if self.topic >= self.scroll + self.page() {
                self.scroll = self.topic + 1 - self.page();
            }
            self.scroll = self.scroll.min(self.max_scroll());
        }
    }

    fn key(&mut self, key: PhysicalKey, shift: bool) {
        let last = self.topics().len() - 1;
        let (page, max) = (self.page(), self.max_scroll());
        match key {
            PhysicalKey::Tab => self.switch(match (self.tab, shift) {
                (Tab::Help, false) | (Tab::System, true) => Tab::Diagnostics,
                (Tab::Diagnostics, false) | (Tab::Help, true) => Tab::System,
                (Tab::System, false) | (Tab::Diagnostics, true) => Tab::Help,
            }),
            PhysicalKey::F1 if shift && self.tab == Tab::Help => self.toggle_help_language(),
            PhysicalKey::F1 => self.switch(Tab::Help),
            _ if self.tab == Tab::Help && !self.open => match key {
                PhysicalKey::Up => self.topic = self.topic.saturating_sub(1),
                PhysicalKey::Down => self.topic = (self.topic + 1).min(last),
                PhysicalKey::Home => self.topic = 0,
                PhysicalKey::End => self.topic = last,
                PhysicalKey::PageUp => self.topic = self.topic.saturating_sub(page),
                PhysicalKey::PageDown => self.topic = (self.topic + page).min(last),
                PhysicalKey::Enter | PhysicalKey::KeypadEnter | PhysicalKey::Space => {
                    self.open = true;
                    self.scroll = 0;
                }
                _ => {}
            },
            PhysicalKey::Escape if self.open => {
                self.open = false;
                self.scroll = 0;
            }
            PhysicalKey::Up => self.scroll = self.scroll.saturating_sub(1),
            PhysicalKey::Down => self.scroll = (self.scroll + 1).min(max),
            PhysicalKey::PageUp => self.scroll = self.scroll.saturating_sub(page),
            PhysicalKey::PageDown => self.scroll = (self.scroll + page).min(max),
            PhysicalKey::Home => self.scroll = 0,
            PhysicalKey::End => self.scroll = max,
            _ => {}
        }
        self.reveal_topic();
    }

    /// `x`/`y` are logical, relative to the assigned rectangle.
    fn click(&mut self, x: u32, y: u32) {
        let layout = self.layout();
        if (layout.header..layout.header + layout.tabs).contains(&y) {
            if x < TAB_DIAGNOSTICS_X {
                self.switch(Tab::Help);
            } else if x < TAB_SYSTEM_X {
                self.switch(Tab::Diagnostics);
            } else if x < TAB_END_X {
                self.switch(Tab::System);
            }
        } else if self.tab == Tab::Help
            && y >= self.logical_height() - FOOTER
            && x >= self.logical_width() - 144
        {
            self.toggle_help_language();
        } else if self.tab == Tab::Help
            && (layout.content..self.logical_height() - FOOTER).contains(&y)
        {
            if self.open {
                if y < layout.content + if layout.compact { 20 } else { LINE } {
                    self.open = false;
                    self.scroll = 0;
                    self.reveal_topic();
                }
            } else if let Some(row) =
                ((y - layout.content) / ROW)
                    .try_into()
                    .ok()
                    .filter(|row: &usize| {
                        *row < self.page() && *row + self.scroll < self.topics().len()
                    })
            {
                self.topic = row + self.scroll;
                self.open = true;
                self.scroll = 0;
            }
        }
    }

    /// The words changed: draw all of it again and keep everything else.
    pub fn language_changed(&mut self) -> Result<(), Error> {
        self.dutch_help = dutch();
        self.scroll = self.scroll.min(self.max_scroll());
        self.reveal_topic();
        self.changed()
    }

    /// Only call for an acknowledged, validated INP1 offer (or a local cancel).
    /// The adapter owns epoch, sequence and ACK; this function grants none.
    pub fn input(&mut self, event: Event) -> Result<(), Error> {
        let before = (
            self.tab,
            self.topic,
            self.open,
            self.scroll,
            self.dutch_help,
            self.high_contrast,
        );
        match event {
            Event::PointerLeave => {}
            Event::Appearance { high_contrast } => self.high_contrast = high_contrast,
            Event::Cancel(_) => self.focused = false,
            Event::Key(key) => {
                if matches!(key.action, KeyAction::Release) {
                    return Ok(());
                }
                self.focused = true;
                let repeated_switch = key.action == KeyAction::Repeat
                    && matches!(key.key, PhysicalKey::Tab | PhysicalKey::F1);
                if !(repeated_switch
                    || key.modifiers.alt()
                    || key.modifiers.super_key()
                    || key.modifiers.control())
                {
                    self.key(key.key, key.modifiers.shift());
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
                    return Ok(());
                }
                self.focused = true;
                if input.buttons.left() && input.changed.left() {
                    self.click((x - r.x) / self.scale, (y - r.y) / self.scale);
                }
            }
        }
        if (
            self.tab,
            self.topic,
            self.open,
            self.scroll,
            self.dutch_help,
            self.high_contrast,
        ) != before
        {
            self.changed()?;
        }
        Ok(())
    }

    fn export_parts(&self, emit: &mut impl FnMut(&[u8])) -> Result<(), Error> {
        match (self.tab, self.open) {
            (Tab::Help, false) | (Tab::System, _) => return Err(Error::NothingToExport),
            (Tab::Help, true) => {
                let topic = &self.topics()[self.topic];
                for part in [
                    PRODUCT,
                    if self.dutch_help {
                        " hulp: "
                    } else {
                        " help: "
                    },
                    topic.title,
                    "\n\n",
                ] {
                    emit(part.as_bytes());
                }
                for line in topic.lines {
                    emit(line.as_bytes());
                    emit(b"\n");
                }
            }
            (Tab::Diagnostics, _) => {
                emit(PRODUCT.as_bytes());
                emit(
                    localized(
                        " diagnostics (redacted)\nsource: ",
                        " diagnose (afgeschermd)\nbron: ",
                    )
                    .as_bytes(),
                );
                emit(match self.source {
                    Source::NotGranted => localized("not granted\n", "niet toegekend\n").as_bytes(),
                    Source::Denied => localized("denied\n", "geweigerd\n").as_bytes(),
                    Source::Granted {
                        overwritten: true, ..
                    } => localized(
                        "granted; older entries overwritten\n",
                        "toegekend; oudere meldingen overschreven\n",
                    )
                    .as_bytes(),
                    Source::Granted { .. } => localized("granted\n", "toegekend\n").as_bytes(),
                });
                for entry in self.entries() {
                    let mut digits = [0u8; 20];
                    emit(decimal(entry.sequence, &mut digits));
                    for part in [
                        "\t",
                        severity_label(entry.severity),
                        "\t",
                        subsystem_label(entry.subsystem),
                        "\t",
                        if entry.redacted {
                            localized("details omitted", "details weggelaten")
                        } else {
                            localized("no details", "geen details")
                        },
                        "\n",
                    ] {
                        emit(part.as_bytes());
                    }
                }
            }
        }
        Ok(())
    }

    /// UTF-8 text of the open help topic or the redacted diagnostics page.
    /// Writes nothing and returns `Capacity` when `out` is too small.
    pub fn export(&self, out: &mut [u8]) -> Result<usize, Error> {
        let mut length = 0usize;
        self.export_parts(&mut |part| length += part.len())?;
        if out.len() < length {
            return Err(Error::Capacity);
        }
        let mut at = 0;
        self.export_parts(&mut |part| {
            out[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        })?;
        Ok(length)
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
        let height = self.logical_height();
        let layout = self.layout();
        let palette = p.palette;
        p.canvas.clear(palette.background);
        p.fill(0, 0, width, layout.header, palette.surface);
        p.fill(0, layout.header + layout.tabs - 1, width, 1, palette.border);
        let title = if layout.compact {
            p.text(
                PAD,
                4,
                localized("Help and diagnostics", "Hulp en diagnose"),
                Size::Body,
                Weight::Semibold,
                palette.text,
            );
            p.measure(
                localized("Help and diagnostics", "Hulp en diagnose"),
                Size::Body,
                Weight::Semibold,
            )
        } else {
            heading(
                p,
                PAD,
                16,
                localized("Help and diagnostics", "Hulp en diagnose"),
                width,
                palette.text,
            )
        };
        let brand = p.measure(PRODUCT, Size::Small, Weight::Regular);
        // Narrow windows drop the product label rather than overlap the title.
        if PAD + title + PAD + brand + PAD <= width {
            p.text(
                width - PAD - brand,
                if layout.compact { 6 } else { 22 },
                PRODUCT,
                Size::Small,
                Weight::Regular,
                palette.muted,
            );
        }
        for (tab, x, label) in [
            (Tab::Help, PAD, localized("Help", "Hulp")),
            (
                Tab::Diagnostics,
                TAB_DIAGNOSTICS_X,
                localized("Diagnostics", "Diagnose"),
            ),
            (Tab::System, TAB_SYSTEM_X, localized("System", "Systeem")),
        ] {
            let active = self.tab == tab;
            let color = if active {
                palette.accent
            } else {
                palette.muted
            };
            let weight = if active {
                Weight::Semibold
            } else {
                Weight::Regular
            };
            p.text(
                x,
                layout.header + if layout.compact { 4 } else { 10 },
                label,
                Size::Body,
                weight,
                color,
            );
            if active {
                let w = p.measure(label, Size::Body, weight);
                p.fill(x, layout.header + layout.tabs - 3, w, 3, palette.accent);
            }
        }
        match (self.tab, self.open) {
            (Tab::Help, false) => {
                for (row, topic) in self
                    .topics()
                    .iter()
                    .enumerate()
                    .skip(self.scroll)
                    .take(self.page())
                {
                    let y = layout.content + (row - self.scroll) as u32 * ROW;
                    if row == self.topic {
                        p.fill(
                            PAD - 12,
                            y,
                            width - 2 * PAD + 24,
                            ROW - 4,
                            palette.accent_soft,
                        );
                        p.fill(PAD - 12, y, 3, ROW - 4, palette.accent);
                    }
                    p.text(
                        PAD,
                        y + 7,
                        topic.title,
                        Size::Body,
                        Weight::Regular,
                        palette.text,
                    );
                }
            }
            (Tab::Help, true) => {
                let topic = &self.topics()[self.topic];
                p.text(
                    PAD,
                    layout.content,
                    localized("Back (Esc)", "Terug (Esc)"),
                    Size::Small,
                    Weight::Regular,
                    palette.accent,
                );
                self.content_heading(
                    p,
                    layout.content + if layout.compact { 20 } else { 26 },
                    topic.title,
                );
                self.lines(p, layout.topic_body, topic.lines, palette.text);
            }
            (Tab::Diagnostics, _) => self.diagnostics(p, width, palette),
            (Tab::System, _) => self.system(p, width),
        }
        let footer = height - FOOTER;
        p.fill(0, footer, width, FOOTER, palette.surface);
        p.fill(0, footer, width, 1, palette.border);
        if self.tab == Tab::Help {
            let switch = if self.dutch_help {
                "Shift+F1 English"
            } else {
                "Shift+F1 Nederlands"
            };
            p.text(
                width - 144,
                footer + 8,
                switch,
                Size::Small,
                Weight::Semibold,
                palette.accent,
            );
        }
        let hint = match (self.tab, self.open) {
            (Tab::Help, false) => localized("Enter opens", "Enter opent"),
            (Tab::Help, true) if self.max_scroll() > 0 => {
                localized("Arrows to scroll", "Blader met pijltjes")
            }
            (Tab::Help, true) => localized("Esc goes back", "Esc terug"),
            (Tab::Diagnostics, _) => localized("Tab System · F1 Help", "Tab Systeem · F1 Hulp"),
            (Tab::System, _) if self.max_scroll() > 0 => localized(
                "Tab Help · Arrows to scroll",
                "Tab Hulp · Blader met pijltjes",
            ),
            (Tab::System, _) => localized("Tab Help", "Tab Hulp"),
        };
        p.text(
            PAD,
            footer + 8,
            hint,
            Size::Small,
            Weight::Regular,
            palette.muted,
        );
    }

    fn lines(&self, p: &mut Paint<'_>, top: u32, lines: &[&'static str], color: u32) {
        let (first, count) = (self.scroll, self.fit(top));
        let mut row = 0;
        self.wrapped(lines, &mut |line| {
            if (first..first + count).contains(&row) {
                let y = top + (row - first) as u32 * LINE;
                p.text(PAD, y, line, Size::Body, Weight::Regular, color);
            }
            row += 1;
        });
    }

    fn content_heading(&self, p: &mut Paint<'_>, y: u32, text: &str) {
        if self.layout().compact {
            p.text(PAD, y, text, Size::Body, Weight::Semibold, p.palette.text);
        } else {
            heading(p, PAD, y, text, self.logical_width(), p.palette.text);
        }
    }

    fn diagnostic_message(&self) -> (&'static str, &'static [&'static str]) {
        if !dutch() {
            return match self.source {
                Source::NotGranted => (
                    "No diagnostic source granted",
                    &[
                        "This app has no access to the system log.",
                        "No system status is shown here.",
                        "Help still works offline.",
                    ],
                ),
                Source::Denied => (
                    "Diagnostics denied",
                    &[
                        "The system denied this request.",
                        "Only administrators can see private details.",
                    ],
                ),
                Source::Granted { .. } => ("No messages", &["There are no messages."]),
            };
        }
        match self.source {
            Source::NotGranted => (
                "Geen diagnosebron toegekend",
                &[
                    "Deze app heeft geen toegang tot het systeemlogboek gekregen.",
                    "Daarom toont de app geen systeemstatus.",
                    "De hulp werkt wel volledig offline.",
                ],
            ),
            Source::Denied => (
                "Diagnose geweigerd",
                &[
                    "Het systeem weigerde deze aanvraag.",
                    "Privacygevoelige details krijgt alleen beheer te zien.",
                ],
            ),
            Source::Granted { .. } => ("Geen meldingen", &["Er zijn geen meldingen."]),
        }
    }

    fn system(&self, p: &mut Paint<'_>, width: u32) {
        let info = self.system_info();
        let (w, h) = info.window;
        let rows = [
            (
                localized("Workspace", "Werkvlak"),
                Some(info.surface),
                " x ",
                " px",
            ),
            (
                localized("Window", "Venster"),
                Some((u32::from(w), u32::from(h))),
                " x ",
                " px",
            ),
            (
                localized("Scale", "Schaal"),
                Some((info.scale_percent, 0)),
                "",
                "%",
            ),
            (
                localized("Kernel ABI", "Kernel-ABI"),
                info.kernel_abi,
                ".",
                "",
            ),
        ];
        for (index, (label, value, separator, unit)) in rows
            .into_iter()
            .skip(self.scroll)
            .take(self.page())
            .enumerate()
        {
            let y = self.layout().content + index as u32 * SYSTEM_ROW;
            p.text(
                PAD,
                y + 3,
                label,
                Size::Body,
                Weight::Regular,
                p.palette.text,
            );
            let mut first = [0; 20];
            let mut last = [0; 20];
            let (left, right) = match value {
                Some((a, b)) => (
                    core::str::from_utf8(decimal(a.into(), &mut first)).unwrap_or("?"),
                    core::str::from_utf8(decimal(b.into(), &mut last)).unwrap_or("?"),
                ),
                None => (localized("Unknown", "Onbekend"), ""),
            };
            let parts = [
                left,
                if value.is_some() { separator } else { "" },
                if separator.is_empty() { "" } else { right },
                unit,
            ];
            let total: u32 = parts
                .iter()
                .map(|part| p.measure(part, Size::Body, Weight::Semibold))
                .sum();
            let mut x = (width - PAD).saturating_sub(total);
            for part in parts {
                p.text(
                    x,
                    y + 3,
                    part,
                    Size::Body,
                    Weight::Semibold,
                    p.palette.accent,
                );
                x += p.measure(part, Size::Body, Weight::Semibold);
            }
        }
    }

    fn diagnostics(&self, p: &mut Paint<'_>, width: u32, palette: Palette) {
        let layout = self.layout();
        if let Source::Granted { count, overwritten } = self.source {
            if count > 0 {
                let note = if width < 600 && overwritten {
                    localized("Older messages overwritten", "Oude meldingen overschreven")
                } else if width < 600 {
                    localized("Details hidden", "Details afgeschermd")
                } else if overwritten {
                    localized(
                        "Redacted. Older messages were overwritten.",
                        "Afgeschermd; oudere meldingen zijn al overschreven.",
                    )
                } else {
                    localized(
                        "Redacted. Details were omitted.",
                        "Afgeschermd: details zijn weggelaten.",
                    )
                };
                self.content_heading(p, layout.content, localized("Messages", "Meldingen"));
                p.text(
                    PAD,
                    layout.content + if layout.compact { 24 } else { 30 },
                    note,
                    Size::Small,
                    Weight::Regular,
                    palette.muted,
                );
                let top = layout.diagnostic_body;
                let columns = [PAD, PAD + 72, PAD + 216, PAD + 352];
                for (row, entry) in self
                    .entries()
                    .skip(self.scroll)
                    .take(self.fit(top))
                    .enumerate()
                {
                    let y = top + row as u32 * LINE;
                    let mut digits = [0u8; 20];
                    let number =
                        core::str::from_utf8(decimal(entry.sequence, &mut digits)).unwrap_or("?");
                    p.text(
                        columns[0],
                        y,
                        number,
                        Size::Body,
                        Weight::Regular,
                        palette.muted,
                    );
                    // Errors carry the neutral square marker, never a colour alone.
                    if entry.severity >= Severity::Error {
                        p.fill(columns[1] - 14, y + 7, 8, 8, palette.text);
                    }
                    for (x, text) in [
                        (columns[1], severity_label(entry.severity)),
                        (columns[2], subsystem_label(entry.subsystem)),
                        (columns[3], severity_explanation(entry.severity)),
                    ] {
                        if x + 40 < width {
                            p.text(x, y, text, Size::Body, Weight::Regular, palette.text);
                        }
                    }
                }
                return;
            }
        }
        let (title, lines) = self.diagnostic_message();
        self.content_heading(p, layout.content, title);
        self.lines(p, layout.diagnostic_body, lines, palette.text);
    }
}

/// Draws `text` as a title, or in the body size when the title size would
/// run past the window's right padding; returns the drawn logical width.
fn heading(p: &mut Paint<'_>, x: u32, y: u32, text: &str, width: u32, color: u32) -> u32 {
    let room = width.saturating_sub(x + PAD);
    let mut size = Size::Title;
    if p.measure(text, size, Weight::Semibold) > room {
        size = Size::Body;
    }
    p.text(x, y, text, size, Weight::Semibold, color);
    p.measure(text, size, Weight::Semibold)
}

/// Greedy word wrap of `line` into pieces at most `width` physical pixels
/// wide; a word wider than `width` is broken between characters.
// shortcut: re-wraps on every call (once per tile); cache the break points per
// frame if wrapping shows up in native frame timings.
fn wrap(line: &'static str, font: Font, width: u32, emit: &mut impl FnMut(&'static str)) {
    let mut rest = line;
    if rest.is_empty() {
        return emit(rest);
    }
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
    fn rect(&self, x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect::new(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            width * self.scale,
            height * self.scale,
        )
    }
    fn fill(&mut self, x: u32, y: u32, width: u32, height: u32, color: u32) {
        let r = self.rect(x, y, width, height);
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

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn wrapping_fits_the_width_and_keeps_every_word() {
        for double in [false, true] {
            let font = Font::new(Size::Body, Weight::Regular, double);
            for width in [40, 120, 272, 600] {
                for topic in TOPICS.iter().chain(ENGLISH_TOPICS) {
                    for line in topic.lines {
                        let mut joined = std::string::String::new();
                        wrap(line, font, width, &mut |piece| {
                            assert!(
                                font.measure(piece) <= width || piece.chars().count() == 1,
                                "{piece:?} at {width}"
                            );
                            joined.push_str(piece);
                        });
                        // Nothing lost or reordered; only break spaces are dropped.
                        let squeeze = |text: &str| text.replace(' ', "");
                        assert_eq!(squeeze(&joined), squeeze(line));
                    }
                }
            }
        }
    }
}

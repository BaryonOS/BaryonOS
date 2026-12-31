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

use help::{Text, TOPICS};
use nieuw_os_graphics::cursor::Role;
use nieuw_os_graphics::text::labels::{following, Labels, UI};
use nieuw_os_graphics::theme::{OrbitalTheme, Palette};
use nieuw_os_graphics::{Canvas, Font, Rect, Scale, Size, Weight};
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
const COLUMN_GAP: u32 = 8;
/// The square before an error and the space behind it.
const MARKER: u32 = 14;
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
        // Keep the compact header until the full list and four reading lines fit.
        if height < TOPIC_BODY + 4 * LINE + FOOTER {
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

enum Target {
    Tab(Tab),
    Language,
    Back,
    Topic(usize),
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
    scale: Scale,
    /// What the person chose; `scale` has the step that fits in the window.
    text_percent: u16,
    kernel_abi: Option<(u32, u32)>,
    tab: Tab,
    topic: usize,
    open: bool,
    /// The words of the help topics; the reader may choose another language.
    help: &'static Labels,
    scroll: usize,
    source: Source,
    entries: [Option<Entry>; MAX_ENTRIES],
    generation: u64,
    next_ack: u64,
    presented: bool,
    focused: bool,
    pointer: Option<(u32, u32)>,
    theme: OrbitalTheme,
}

pub fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Debug => UI.help_severity_debug(),
        Severity::Info => UI.help_severity_info(),
        Severity::Warning => UI.help_severity_warning(),
        Severity::Error => UI.help_severity_error(),
        Severity::Critical => UI.help_severity_critical(),
    }
}

/// Short explanation shown beside a record.
pub fn severity_explanation(severity: Severity) -> &'static str {
    match severity {
        Severity::Debug => UI.help_means_debug(),
        Severity::Info => UI.help_means_info(),
        Severity::Warning => UI.help_means_warning(),
        Severity::Error => UI.help_means_error(),
        Severity::Critical => UI.help_means_critical(),
    }
}

pub fn subsystem_label(subsystem: Subsystem) -> &'static str {
    match subsystem {
        Subsystem::Kernel => UI.help_area_kernel(),
        Subsystem::Process => UI.help_area_processes(),
        Subsystem::Capability => UI.help_area_permissions(),
        Subsystem::Storage => UI.help_area_storage(),
        Subsystem::Network => UI.help_area_network(),
        Subsystem::Runtime => UI.help_area_runtime(),
        Subsystem::Security => UI.help_area_security(),
        Subsystem::Update => UI.help_area_updates(),
    }
}

/// The compact layout holds one complete body line, with its heading/back target and
/// the footer, in what a screen of 800x500 has free for letters of 200 percent.
fn fitting(geometry: Geometry, display: u32, percent: u16) -> Result<Scale, Error> {
    let r = geometry.assigned;
    let size = (r.width.into(), r.height.into());
    let scale = Scale::fitting(display, percent, size, (320, 112 + LINE + FOOTER));
    match geometry.validate() {
        Ok(()) => scale.ok_or(Error::Configuration),
        Err(_) => Err(Error::Configuration),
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
        Ok(Self {
            geometry,
            scale: fitting(geometry, scale, 100)?,
            text_percent: 100,
            kernel_abi,
            tab: Tab::Help,
            topic: 0,
            open: false,
            help: &UI,
            scroll: 0,
            source: Source::NotGranted,
            entries: [None; MAX_ENTRIES],
            generation: 1,
            next_ack: 0,
            presented: false,
            focused: false,
            pointer: None,
            theme: OrbitalTheme::Dark,
        })
    }

    /// Repaint the current page on a new authenticated surface. The old
    /// focus and tile acknowledgements belong to the retired session.
    pub fn rebind(&mut self, geometry: Geometry) -> Result<(), Error> {
        if geometry.epoch == self.geometry.epoch {
            return Err(Error::Configuration);
        }
        let scale = fitting(geometry, self.scale.display(), self.text_percent)?;
        self.changed()?;
        self.scale = scale;
        self.geometry = geometry;
        self.focused = false;
        self.pointer = None;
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
            scale_percent: self.scale.display() * 100,
            kernel_abi: self.kernel_abi,
        }
    }

    fn toggle_help_language(&mut self) {
        self.help = following(self.help);
        self.scroll = 0;
        self.reveal_topic();
    }

    pub fn semantics(&self) -> Semantics {
        let status = match (self.tab, self.open, self.source) {
            (Tab::System, _, _) => UI.help_system_information(),
            (Tab::Help, false, _) => UI.help_choose_topic(),
            (Tab::Help, true, _) => UI.help_offline(),
            (Tab::Diagnostics, _, Source::NotGranted) => UI.help_no_source(),
            (Tab::Diagnostics, _, Source::Denied) => UI.help_denied(),
            (Tab::Diagnostics, _, Source::Granted { count: 0, .. }) => UI.help_no_messages(),
            (Tab::Diagnostics, _, Source::Granted { .. }) => UI.help_redacted_messages(),
        };
        Semantics {
            tab: self.tab,
            topic: (TOPICS[self.topic].title)(self.help),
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
    fn wrapped(&self, lines: &[Text], emit: &mut impl FnMut(&'static str)) {
        let font = self.scale.font(Size::Body, Weight::Regular);
        let width = (self.logical_width() - 2 * PAD) * self.scale;
        // Only the help topics follow the language that the reader chose here.
        let words = if self.tab == Tab::Help {
            self.help
        } else {
            &UI
        };
        for line in lines {
            wrap(line(words), font, width, emit);
        }
    }

    fn wrapped_count(&self, lines: &[Text]) -> usize {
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
            (Tab::Help, true) => self.wrapped_count(TOPICS[self.topic].lines),
            (Tab::Diagnostics, _) => match self.source {
                Source::Granted { count, .. } if count > 0 => count,
                _ => self.wrapped_count(self.diagnostic_message().1),
            },
            (Tab::Help, false) => TOPICS.len(),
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
        let last = TOPICS.len() - 1;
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

    /// Re-evaluate the last acknowledged surface position after keyboard or scale changes.
    fn pointer_target(&self) -> Option<Target> {
        let (x, y) = self.pointer?;
        let (x, y) = (x / self.scale, y / self.scale);
        let layout = self.layout();
        if (layout.header..layout.header + layout.tabs).contains(&y) {
            let tab = if x < TAB_DIAGNOSTICS_X {
                Tab::Help
            } else if x < TAB_SYSTEM_X {
                Tab::Diagnostics
            } else if x < TAB_END_X {
                Tab::System
            } else {
                return None;
            };
            return (tab != self.tab).then_some(Target::Tab(tab));
        }
        if self.tab != Tab::Help || y < layout.content {
            return None;
        }
        if y >= self.logical_height() - FOOTER {
            return (x >= self.logical_width() - 144).then_some(Target::Language);
        }
        if self.open {
            return (y - layout.content < if layout.compact { 20 } else { LINE })
                .then_some(Target::Back);
        }
        let row = ((y - layout.content) / ROW) as usize;
        let topic = row + self.scroll;
        (row < self.page() && topic < TOPICS.len()).then_some(Target::Topic(topic))
    }

    pub fn cursor_role(&self) -> Role {
        if self.pointer_target().is_some() {
            Role::Link
        } else {
            Role::Default
        }
    }

    fn click(&mut self) {
        match self.pointer_target() {
            Some(Target::Tab(tab)) => self.switch(tab),
            Some(Target::Language) => self.toggle_help_language(),
            Some(Target::Back) => self.key(PhysicalKey::Escape, false),
            Some(Target::Topic(topic)) => {
                self.topic = topic;
                self.key(PhysicalKey::Enter, false);
            }
            None => {}
        }
    }

    /// Draw with letters of this size, or the largest step below it that fits.
    pub fn set_text_percent(&mut self, percent: u16) -> Result<(), Error> {
        self.text_percent = percent;
        let scale = fitting(self.geometry, self.scale.display(), percent)?;
        if scale == self.scale {
            return Ok(());
        }
        self.scale = scale;
        self.scroll = self.scroll.min(self.max_scroll());
        self.reveal_topic();
        self.changed()
    }

    /// The words changed: draw all of it again and keep everything else.
    pub fn language_changed(&mut self) -> Result<(), Error> {
        self.help = &UI;
        self.scroll = self.scroll.min(self.max_scroll());
        self.reveal_topic();
        self.changed()
    }

    /// A compositor snapshot changes only the outline of the selected topic.
    pub fn set_visual_focus(&mut self, focused: bool) -> Result<(), Error> {
        if self.focused != focused {
            self.focused = focused;
            if self.tab == Tab::Help && !self.open {
                self.changed()?;
            }
        }
        Ok(())
    }

    /// Only call for an acknowledged, validated INP1 offer (or a local cancel).
    /// The adapter owns epoch, sequence and ACK; this function grants none.
    pub fn input(&mut self, event: Event) -> Result<(), Error> {
        self.input_with_theme(event, false)
    }

    /// The base colour belongs to the same acknowledged offer as the event.
    pub fn input_with_theme(&mut self, event: Event, light: bool) -> Result<(), Error> {
        let before = (
            self.tab,
            self.topic,
            self.open,
            self.scroll,
            self.help.language_tag(),
            self.theme,
            self.focused && self.tab == Tab::Help && !self.open,
        );
        match event {
            Event::PointerLeave => self.pointer = None,
            Event::Documents { .. } => {}
            Event::Appearance { high_contrast } => {
                self.theme = OrbitalTheme::from_appearance(high_contrast, light)
            }
            Event::Cancel(_) => {
                self.focused = false;
                self.pointer = None;
            }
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
                self.pointer = None;
                if input.x_overflow
                    || input.y_overflow
                    || x < r.x
                    || y < r.y
                    || x - r.x >= u32::from(r.width)
                    || y - r.y >= u32::from(r.height)
                {
                    return Ok(());
                }
                self.pointer = Some((x - r.x, y - r.y));
                if input.buttons.left() && input.changed.left() {
                    self.focused = true;
                    self.click();
                }
            }
        }
        if (
            self.tab,
            self.topic,
            self.open,
            self.scroll,
            self.help.language_tag(),
            self.theme,
            self.focused && self.tab == Tab::Help && !self.open,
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
                let topic = &TOPICS[self.topic];
                for part in [PRODUCT, "\n", (topic.title)(self.help), "\n\n"] {
                    emit(part.as_bytes());
                }
                for line in topic.lines {
                    emit(line(self.help).as_bytes());
                    emit(b"\n");
                }
            }
            (Tab::Diagnostics, _) => {
                for part in [
                    PRODUCT,
                    "\n",
                    UI.help_title(),
                    "\n",
                    match self.source {
                        Source::NotGranted => UI.help_no_source(),
                        Source::Denied => UI.help_denied(),
                        Source::Granted {
                            overwritten: true, ..
                        } => UI.help_overwritten(),
                        Source::Granted { .. } if self.entries().next().is_none() => {
                            UI.help_no_messages()
                        }
                        Source::Granted { .. } => UI.help_redacted(),
                    },
                    "\n",
                ] {
                    emit(part.as_bytes());
                }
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
                            UI.help_details_omitted()
                        } else {
                            UI.help_no_details()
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
            palette: self.theme.palette(),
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
        // Rounded up: the bars go on to the last pixel.
        let width = self.scale.cover(self.geometry.assigned.width.into());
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
                UI.help_title(),
                Size::Body,
                Weight::Semibold,
                palette.text,
            );
            p.measure(UI.help_title(), Size::Body, Weight::Semibold)
        } else {
            heading(p, PAD, 16, UI.help_title(), width, palette.text)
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
            (Tab::Help, PAD, UI.help_tab_help()),
            (
                Tab::Diagnostics,
                TAB_DIAGNOSTICS_X,
                UI.help_tab_diagnostics(),
            ),
            (Tab::System, TAB_SYSTEM_X, UI.system()),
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
                for (row, topic) in TOPICS
                    .iter()
                    .enumerate()
                    .skip(self.scroll)
                    .take(self.page())
                {
                    let y = layout.content + (row - self.scroll) as u32 * ROW;
                    if row == self.topic {
                        use nieuw_os_graphics::tokens::component::row;
                        let left = PAD - row::INSET;
                        let bounds = p.rect(left, y, width - 2 * left, ROW - 4);
                        let radius = row::RADIUS * self.scale;
                        p.canvas.rounded_rect(bounds, radius, palette.accent_soft);
                        p.fill(left + 5, y + 7, 3, ROW - 18, palette.accent);
                        if self.focused {
                            p.canvas.stroke_rounded_rect(
                                bounds,
                                radius,
                                2 * self.scale,
                                palette.accent,
                            );
                        }
                    }
                    p.text(
                        PAD,
                        y + 7,
                        (topic.title)(self.help),
                        Size::Body,
                        Weight::Regular,
                        palette.text,
                    );
                }
            }
            (Tab::Help, true) => {
                let topic = &TOPICS[self.topic];
                p.text(
                    PAD,
                    layout.content,
                    UI.help_back(),
                    Size::Small,
                    Weight::Regular,
                    palette.accent,
                );
                self.content_heading(
                    p,
                    layout.content + if layout.compact { 20 } else { 26 },
                    (topic.title)(self.help),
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
            let (key, name) = ("Shift+F1 ", following(self.help).language_name());
            for (x, text) in [
                (0, key),
                (p.measure(key, Size::Small, Weight::Semibold), name),
            ] {
                p.text(
                    width - 144 + x,
                    footer + 8,
                    text,
                    Size::Small,
                    Weight::Semibold,
                    palette.accent,
                );
            }
        }
        let hint = match (self.tab, self.open) {
            (Tab::Help, false) => UI.help_hint_open(),
            (Tab::Help, true) if self.max_scroll() > 0 => UI.help_hint_scroll(),
            (Tab::Help, true) => UI.help_hint_back(),
            (Tab::Diagnostics, _) => UI.help_hint_diagnostics(),
            (Tab::System, _) if self.max_scroll() > 0 => UI.help_hint_system_scroll(),
            (Tab::System, _) => UI.help_hint_system(),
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

    fn lines(&self, p: &mut Paint<'_>, top: u32, lines: &[Text], color: u32) {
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

    /// A long title takes two lines of the body size: every place has room for those.
    fn content_heading(&self, p: &mut Paint<'_>, y: u32, text: &'static str) {
        let width = self.logical_width();
        let room = width - 2 * PAD;
        let fits = |size| p.measure(text, size, Weight::Semibold) <= room;
        if !self.layout().compact && fits(Size::Title) {
            heading(p, PAD, y, text, width, p.palette.text);
            return;
        }
        let font = self.scale.font(Size::Body, Weight::Semibold);
        let mut y = y;
        wrap(text, font, room * self.scale, &mut |line| {
            p.text(PAD, y, line, Size::Body, Weight::Semibold, p.palette.text);
            y += LINE;
        });
    }

    /// Where the columns of the messages begin. In a narrow window they move closer
    /// together, so that the longest word of the language fits.
    fn columns(&self, p: &Paint<'_>, width: u32) -> [u32; 4] {
        use Severity::*;
        use Subsystem::*;
        let widest = |words: &[&str]| {
            let widths = words
                .iter()
                .map(|word| p.measure(word, Size::Body, Weight::Regular));
            widths.max().unwrap_or(0)
        };
        let severities = [Debug, Info, Warning, Error, Critical].map(severity_label);
        let areas = [
            Kernel, Process, Capability, Storage, Network, Runtime, Security, Update,
        ];
        let areas = areas.map(subsystem_label);
        let area = (PAD + 216).min(width.saturating_sub(COLUMN_GAP + widest(&areas)));
        let severity = (PAD + 72).min(area.saturating_sub(COLUMN_GAP + widest(&severities)));
        [PAD, severity, area, PAD + 352]
    }

    fn diagnostic_message(&self) -> (&'static str, &'static [Text]) {
        match self.source {
            Source::NotGranted => (
                UI.help_no_source(),
                &[
                    |l| l.help_no_source_log(),
                    |l| l.help_no_source_status(),
                    |l| l.help_no_source_help(),
                ],
            ),
            Source::Denied => (
                UI.help_denied(),
                &[|l| l.help_denied_request(), |l| l.help_denied_details()],
            ),
            Source::Granted { .. } => (UI.help_no_messages(), &[|l| l.help_no_messages_text()]),
        }
    }

    fn system(&self, p: &mut Paint<'_>, width: u32) {
        let info = self.system_info();
        let (w, h) = info.window;
        let rows = [
            (UI.help_work_area(), Some(info.surface), " x ", " px"),
            (
                UI.help_window(),
                Some((u32::from(w), u32::from(h))),
                " x ",
                " px",
            ),
            (UI.help_scale(), Some((info.scale_percent, 0)), "", "%"),
            (UI.help_kernel_abi(), info.kernel_abi, ".", ""),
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
                None => (UI.help_unknown(), ""),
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
                let (note, short) = if overwritten {
                    (UI.help_overwritten(), UI.help_overwritten_short())
                } else {
                    (UI.help_redacted(), UI.help_redacted_short())
                };
                let fits = p.measure(note, Size::Small, Weight::Regular) <= width - 2 * PAD;
                let note = if fits { note } else { short };
                // The body size: the note has its place right below.
                p.text(
                    PAD,
                    layout.content,
                    UI.help_messages(),
                    Size::Body,
                    Weight::Semibold,
                    palette.text,
                );
                p.text(
                    PAD,
                    layout.content + if layout.compact { 24 } else { 30 },
                    note,
                    Size::Small,
                    Weight::Regular,
                    palette.muted,
                );
                let top = layout.diagnostic_body;
                let columns = self.columns(p, width);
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
                    // A number that would run into the next column is left out.
                    let end = columns[0] + p.measure(number, Size::Body, Weight::Regular);
                    let marker = u32::from(entry.severity >= Severity::Error) * MARKER;
                    if end + marker < columns[1] {
                        p.text(
                            columns[0],
                            y,
                            number,
                            Size::Body,
                            Weight::Regular,
                            palette.muted,
                        );
                    }
                    // Errors carry the neutral square marker, never a colour alone.
                    if entry.severity >= Severity::Error {
                        p.fill(columns[1].saturating_sub(MARKER), y + 7, 8, 8, palette.text);
                    }
                    for (x, text) in [
                        (columns[1], severity_label(entry.severity)),
                        (columns[2], subsystem_label(entry.subsystem)),
                        (columns[3], severity_explanation(entry.severity)),
                    ] {
                        if x + p.measure(text, Size::Body, Weight::Regular) <= width {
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
    scale: Scale,
    palette: Palette,
}

impl Paint<'_> {
    fn rect(&self, x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect::new(
            (x * self.scale) as i32,
            (y * self.scale) as i32,
            self.scale.span(x, width),
            self.scale.span(y, height),
        )
    }
    fn fill(&mut self, x: u32, y: u32, width: u32, height: u32, color: u32) {
        let r = self.rect(x, y, width, height);
        if r.intersects(self.canvas.bounds()) {
            self.canvas.fill_rect(r, color);
        }
    }
    fn font(&self, size: Size, weight: Weight) -> Font {
        self.scale.font(size, weight)
    }
    /// Logical width of `text`.
    fn measure(&self, text: &str, size: Size, weight: Weight) -> u32 {
        self.scale.cover(self.font(size, weight).measure(text))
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
    use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH};

    #[test]
    fn wrapping_fits_the_width_and_keeps_every_word() {
        for double in [false, true] {
            let font = Font::new(Size::Body, Weight::Regular, double);
            for width in [40, 120, 272, 600] {
                for (topic, words) in TOPICS.iter().flat_map(|t| [(t, &ENGLISH), (t, &DUTCH)]) {
                    for line in topic.lines {
                        let line = line(words);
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

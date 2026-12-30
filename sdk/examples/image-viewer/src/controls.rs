//! The row of buttons below the picture: only what this window can do by itself.
use crate::{Command, Error, State, Theme, Viewer, Zoom};
use nieuw_os_graphics::{
    icon::orbital::Symbol,
    text::labels::UI,
    theme::rgb,
    tokens::{self, component::button},
    Canvas, Font, Rect, Size, Weight,
};
use nieuw_os_surface_protocol::Rectangle;

pub(crate) const COMMANDS: [Command; 4] = [
    Command::ZoomIn,
    Command::ZoomOut,
    Command::TurnRight,
    Command::Fit,
];
/// A lower window keeps all of its room for the picture; the keys still work.
const LOWEST: u32 = 200;
const PAD: u32 = tokens::SPACE_2;

fn choice(command: Command) -> (Option<Symbol>, &'static str) {
    match command {
        Command::ZoomIn => (Some(Symbol::Add), UI.photos_zoom_in()),
        Command::ZoomOut => (Some(Symbol::Minimize), UI.photos_zoom_out()),
        Command::TurnRight => (None, UI.photos_rotate()),
        _ => (None, UI.photos_fit()),
    }
}

struct Row {
    buttons: [Rect; COMMANDS.len()],
    /// Without symbols and with smaller words, where the full row does not fit.
    compact: bool,
    font: Font,
    inset: u32,
    height: u32,
}

impl Viewer<'_> {
    fn control_font(&self, compact: bool) -> Font {
        let size = if compact { Size::Small } else { Size::Body };
        Font::new(size, Weight::Semibold, self.scale == 2)
    }

    /// The buttons in pixels from the corner of the window, and the room they take.
    fn controls(&self) -> Option<Row> {
        let assigned = self.geometry.assigned;
        let (width, height) = (u32::from(assigned.width), u32::from(assigned.height));
        if self.state != State::Ready || height < LOWEST * self.scale {
            return None;
        }
        let row = |compact: bool, percent| {
            let font = self.control_font(compact).percent(percent);
            let (pad, high) = (PAD * self.scale, button::HEIGHT * self.scale);
            let high = high.max(font.height() + pad);
            let widths = COMMANDS.map(|command| font.measure(choice(command).1));
            // Narrow the horizontal inset only if that saves a complete row.
            let inset = if compact {
                let gaps = (COMMANDS.len() as u32 + 1) * pad;
                let spare = width.saturating_sub(widths.iter().sum::<u32>() + gaps);
                let each = spare / (2 * COMMANDS.len() as u32);
                if each >= tokens::SPACE_1 * self.scale {
                    each.min(pad)
                } else {
                    pad
                }
            } else {
                button::INSET * self.scale
            };
            let (mut x, mut y) = (pad, pad);
            let mut buttons = [Rect::new(0, 0, 0, 0); COMMANDS.len()];
            for (at, rect) in buttons.iter_mut().enumerate() {
                let (symbol, _) = choice(COMMANDS[at]);
                let icon = symbol.filter(|_| !compact);
                let icon = icon.map_or(0, |_| button::ICON + button::GAP);
                let wide = 2 * inset + icon * self.scale + widths[at];
                if x > pad && x + wide + pad > width {
                    x = pad;
                    y += high + pad;
                }
                *rect = Rect::new(x as i32, y as i32, wide, high);
                x += wide + pad;
            }
            Row {
                buttons,
                compact,
                font,
                inset,
                height: y + high + pad,
            }
        };
        let mut found = self.text_steps().find_map(|step| {
            let full = row(false, step);
            let row = if full.buttons.iter().any(|b| b.y != full.buttons[0].y) {
                row(true, step)
            } else {
                full
            };
            // Leave room for the picture and never push a translated control off the edge.
            ((step == 100 || row.height <= height * 2 / 3)
                && row
                    .buttons
                    .iter()
                    .all(|b| b.x as u32 + b.width + PAD * self.scale <= width))
            .then_some(row)
        })?;
        let top = height.checked_sub(found.height).filter(|top| *top > 0)?;
        for rect in &mut found.buttons {
            rect.y += top as i32;
        }
        Some(found)
    }

    /// The width and height that the picture has.
    pub(crate) fn viewport(&self) -> (u32, u32) {
        let assigned = self.geometry.assigned;
        let row = self.controls().map_or(0, |row| row.height);
        (u32::from(assigned.width), u32::from(assigned.height) - row)
    }

    pub(crate) fn available(&self, at: usize) -> bool {
        match COMMANDS[at] {
            Command::ZoomIn => matches!(self.next_zoom(true), Ok(Some(_))),
            Command::ZoomOut => matches!(self.next_zoom(false), Ok(Some(_))),
            Command::Fit => self.zoom != Zoom::Fit,
            _ => true,
        }
    }

    pub(crate) fn control_at(&self, x: u32, y: u32) -> Option<Command> {
        let inside = |r: &Rect| {
            let (x, y) = (x as i32 - r.x, y as i32 - r.y);
            x >= 0 && y >= 0 && x < r.width as i32 && y < r.height as i32
        };
        let at = self.controls()?.buttons.iter().position(inside)?;
        self.available(at).then_some(COMMANDS[at])
    }

    pub(crate) fn next_control(&self, back: bool) -> Option<usize> {
        self.controls()?;
        let count = COMMANDS.len();
        let from =
            self.control
                .or(self.suspended_control)
                .unwrap_or(if back { 0 } else { count - 1 });
        (1..=count)
            .map(|step| (from + if back { count - step } else { step }) % count)
            .find(|at| self.available(*at))
    }

    pub(crate) fn clear_controls(&mut self) {
        self.control = None;
        self.suspended_control = None;
    }

    /// The compositor reports visual focus only on an empty poll. Restore a
    /// valid keyboard mark, never a drag, input event or button activation.
    pub fn visual_focus(&mut self, focused: bool) -> Result<(), Error> {
        self.live()?;
        if !self.attached {
            return Err(Error::Detached);
        }
        if focused {
            if let Some(at) = self.suspended_control.take() {
                if self.controls().is_some() && self.available(at) {
                    self.focus_control(Some(at))?;
                }
            }
        } else if let Some(at) = self.control {
            self.focus_control(None)?;
            if self.controls().is_some() && self.available(at) {
                self.suspended_control = Some(at);
            }
        }
        Ok(())
    }

    pub(crate) fn focus_control(&mut self, control: Option<usize>) -> Result<(), Error> {
        self.suspended_control = None;
        if self.control != control {
            // As for the contrast: a pending load carries the generation.
            if self.state == State::Ready {
                self.changed()?;
            }
            self.control = control;
        }
        Ok(())
    }

    pub(crate) fn render_controls(&self, tile: Rectangle, out: &mut [u32]) -> Result<(), Error> {
        let Some(row) = self.controls() else {
            return Ok(());
        };
        let top = u32::from(self.geometry.assigned.height) - row.height;
        if tile.y + u32::from(tile.height) <= top {
            return Ok(());
        }
        let palette = self.palette();
        let (line, disabled, fill) = match self.theme {
            Some(Theme::Dark) => {
                use tokens::dark::*;
                (
                    COLOR_LINE_STRONG,
                    COLOR_TEXT_DISABLED,
                    COLOR_BUTTON_SECONDARY_BG,
                )
            }
            Some(Theme::Light) => {
                use tokens::light::*;
                (
                    COLOR_LINE_STRONG,
                    COLOR_TEXT_DISABLED,
                    COLOR_BUTTON_SECONDARY_BG,
                )
            }
            Some(Theme::Contrast) | None => {
                use tokens::contrast::*;
                (
                    COLOR_LINE_STRONG,
                    COLOR_TEXT_DISABLED,
                    COLOR_BUTTON_SECONDARY_BG,
                )
            }
        };
        let bounds = Rect::new(
            tile.x as i32,
            tile.y as i32,
            u32::from(tile.width),
            u32::from(tile.height),
        );
        let mut canvas = Canvas::new(bounds, out).map_err(|_| Error::Tile)?;
        let width = u32::from(self.geometry.assigned.width);
        canvas.fill_rect(Rect::new(0, top as i32, width, row.height), palette.surface);
        let (scale, font) = (self.scale, row.font);
        let radius = button::RADIUS * scale;
        for (at, rect) in row.buttons.into_iter().enumerate() {
            let (symbol, label) = choice(COMMANDS[at]);
            canvas.translucent_rounded_rect(rect, radius, rgb(fill), (fill >> 24) as u8);
            // Without an outline as well: the colours of the text can be alike.
            let enabled = self.available(at);
            let ink = if enabled {
                canvas.stroke_rounded_rect(rect, radius, scale, rgb(line));
                palette.text
            } else {
                rgb(disabled)
            };
            // Keep the Tab position at a zoom limit without marking an inert button.
            if enabled && self.control == Some(at) {
                let by = 3 * scale;
                let ring = Rect::new(
                    rect.x - by as i32,
                    rect.y - by as i32,
                    rect.width + 2 * by,
                    rect.height + 2 * by,
                );
                canvas.stroke_rounded_rect(ring, radius + by, 2 * scale, palette.accent);
            }
            let mut x = rect.x + row.inset as i32;
            if let Some(symbol) = symbol.filter(|_| !row.compact) {
                let size = button::ICON * scale;
                let y = rect.y + ((rect.height - size) / 2) as i32;
                canvas.symbol(Rect::new(x, y, size, size), symbol, ink);
                x += ((button::ICON + button::GAP) * scale) as i32;
            }
            let y = rect.y + (rect.height.saturating_sub(font.height()) / 2) as i32;
            canvas.text(x, y, label, font, ink);
        }
        Ok(())
    }
}

//! Generic orchestration over the real typed INP1/SUR1 sessions. A host
//! Transport can test this contract, but it is never part of the native ELF.
use crate::{
    model::{Command, Model, Notice},
    render::{self, Layout, Rect, Viewport},
};
use nieuw_os_input_client::{
    clipboard, AckOutcome, Event, Offer, Peek, Session as Input, Transport,
};
use nieuw_os_surface_protocol::{client::Session as Surface, Geometry};

enum PendingClipboard {
    Copied { cut: bool },
    Paste(clipboard::Text),
    Notice(Notice),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    pub ready: bool,
    pub frames: u64,
    pub tiles: u64,
    pub keys: u64,
    pub mice: u64,
    pub input_acks: u64,
    pub superseded: u64,
    pub errors: u64,
    pub presented_generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Binding,
    Counter,
    Input(nieuw_os_input_client::Error),
    Surface(nieuw_os_surface_protocol::client::Error),
    Cleanup(nieuw_os_sdk_runtime::Error),
}
/// SUR1 cursor wire codes (`ui/graphics::cursor` WIRE table).
const CURSOR_DEFAULT: u32 = 0;
const CURSOR_TEXT: u32 = 1;
fn increment(n: &mut u64) -> Result<(), Error> {
    *n = n.checked_add(1).ok_or(Error::Counter)?;
    Ok(())
}
pub struct App<I: Transport, S: Transport> {
    model: Model,
    input: Input<I>,
    surface: Surface<S>,
    geometry: Geometry,
    viewport: Viewport,
    evidence: Evidence,
    input_responded: bool,
    input_empty: bool,
    /// The keyboard focus that the last empty answer named.
    shown_focus: Option<bool>,
    step_succeeded: bool,
    input_failed: bool,
    surface_failed: bool,
    frame: u64,
    next_tile: u64,
    clipboard_enabled: bool,
    retained_enabled: bool,
    /// What the person chose; the viewport has the step that fits in the window.
    text_percent: u16,
    /// SUR1 cursor beneath any open panel; `None` until `enable_cursor`.
    cursor: Option<u32>,
    /// Surface-relative physical coordinates, valid only in this input epoch.
    pointer: Option<(u32, u32)>,
}
impl<I: Transport, S: Transport> App<I, S> {
    pub fn new(
        mut input: Input<I>,
        mut surface: Surface<S>,
        geometry: Geometry,
        scale: u32,
    ) -> Result<Self, Error> {
        let binding = input.binding();
        if geometry.validate().is_err()
            || binding.width != geometry.width
            || binding.height != geometry.height
        {
            let _ = input.close();
            let _ = surface.close();
            return Err(Error::Binding);
        }
        let Some(viewport) = Viewport::new(
            u32::from(geometry.assigned.width),
            u32::from(geometry.assigned.height),
            scale,
        ) else {
            let _ = input.close();
            let _ = surface.close();
            return Err(Error::Binding);
        };
        Ok(Self {
            // The first input or an explicit compositor snapshot can show focus.
            model: Model::with_focus(false),
            input,
            surface,
            geometry,
            viewport,
            evidence: Evidence::default(),
            input_responded: false,
            input_empty: false,
            shown_focus: None,
            step_succeeded: false,
            input_failed: false,
            surface_failed: false,
            frame: 0,
            next_tile: 0,
            clipboard_enabled: false,
            retained_enabled: false,
            text_percent: 100,
            cursor: None,
            pointer: None,
        })
    }
    pub fn model(&self) -> &Model {
        &self.model
    }
    /// Selects the window compositor extension; broker checks remain required.
    pub fn enable_clipboard(&mut self) {
        self.clipboard_enabled = true;
    }
    /// Requires the jointly built compositor's private retained backing.
    pub fn enable_retained(&mut self) -> Result<(), Error> {
        self.surface.enable_retained().map_err(Error::Surface)?;
        self.retained_enabled = true;
        Ok(())
    }
    /// ADR-CURSOR-APP-ROLE-20261217: only under the window-session profile,
    /// which ships with this app in one image.
    pub fn enable_cursor(&mut self) -> Result<(), Error> {
        self.surface.enable_cursor().map_err(Error::Surface)?;
        self.cursor = Some(CURSOR_DEFAULT);
        Ok(())
    }
    pub fn surface_counts(&self) -> nieuw_os_surface_protocol::client::SurfaceCounts {
        self.surface.counts()
    }
    /// An acknowledged complete frame and a successful PEEK Empty turn are
    /// required. Exhausted input batches, failed transports and presentation
    /// recovery cannot be mistaken for quiescence.
    pub fn can_idle(&self) -> bool {
        self.step_succeeded
            && self.input_empty
            && !self.input_failed
            && !self.surface_failed
            && !self.input.is_closed()
            && self.input.outstanding().is_none()
            && !self.surface.is_closed()
            && !self.model.exhausted()
            && self.evidence.ready
            && self.evidence.presented_generation == self.model.generation()
            && self.frame == self.model.generation()
            && self.next_tile == self.geometry.tiles()
    }
    /// Before a sleep that only `can_idle` allows: where the compositor sends its message when
    /// input or another focus waits. `None` when it was not asked.
    pub fn wake_me(&mut self) -> Option<nieuw_os_sdk_runtime::ReceiveEndpoint> {
        // A session that broke here shows it again at the next step.
        let asked = self.input.wake_me(self.shown_focus).unwrap_or(false);
        asked.then(|| self.input.binding().receive)
    }
    pub const fn viewport(&self) -> Viewport {
        self.viewport
    }
    pub fn evidence(&self) -> Evidence {
        let mut e = self.evidence;
        e.ready &= self.model.generation() == e.presented_generation && !self.model.exhausted();
        e
    }
    fn clipboard_offer(&mut self, offer: &Offer) -> Result<Option<PendingClipboard>, Error> {
        let Event::Key(key) = offer.event() else {
            return Ok(None);
        };
        if !self.clipboard_enabled || self.model.history_focus().is_some() {
            return Ok(None);
        }
        let result = match clipboard::Operation::from_gesture(key) {
            Some(clipboard::Operation::Copy) => {
                let cut = key.key == ui_core::PhysicalKey::X;
                let selected = if cut {
                    self.model.editable_selection()
                } else {
                    self.model.clipboard_selection()
                };
                if selected.is_empty() {
                    return Ok(Some(PendingClipboard::Notice(Notice::ClipboardSelection)));
                }
                self.input
                    .clipboard_copy(offer, selected)
                    .map(|()| PendingClipboard::Copied { cut })
            }
            Some(clipboard::Operation::Paste) => self
                .input
                .clipboard_paste(offer)
                .map(PendingClipboard::Paste),
            None => return Ok(None),
        };
        match result {
            Ok(action) => Ok(Some(action)),
            Err(clipboard::Error::Input(error)) => {
                self.input_failed = true;
                self.evidence.ready = false;
                self.model.input_lost();
                increment(&mut self.evidence.errors)?;
                Err(Error::Input(error))
            }
            Err(error) => Ok(Some(PendingClipboard::Notice(match error {
                clipboard::Error::Empty => Notice::ClipboardEmpty,
                clipboard::Error::TooLong => Notice::ClipboardTooLong,
                _ => Notice::ClipboardUnavailable,
            }))),
        }
    }
    fn input_step(&mut self) -> Result<(), Error> {
        self.input_empty = false;
        if self.input_failed || self.surface_failed {
            return Ok(());
        }
        for _ in 0..4 {
            let offer = match self.input.peek_with_focus() {
                Ok((Peek::Empty, focus)) => {
                    self.shown_focus = focus;
                    if let Some(visible) = focus {
                        self.model.show_focus(visible);
                    }
                    self.input_responded = true;
                    self.input_empty = true;
                    break;
                }
                Ok((Peek::Offer(offer), _)) => {
                    self.input_responded = true;
                    offer
                }
                Err(error) => {
                    self.input_failed = true;
                    self.evidence.ready = false;
                    self.model.input_lost();
                    increment(&mut self.evidence.errors)?;
                    return Err(Error::Input(error));
                }
            };
            match offer.event() {
                Event::Key(key) => {
                    increment(&mut self.evidence.keys)?;
                    self.model.focus_gained();
                    self.model
                        .keyboard_in_view(key, Layout::new(self.viewport).split(&self.model));
                }
                Event::Cancel(_) => self.cancel_focus(),
                Event::Appearance { .. } | Event::Documents { .. } => {}
                Event::PointerLeave => {
                    self.model.cancel_pointer();
                    self.clear_pointer();
                }
                Event::Mouse { input, x, y } => {
                    increment(&mut self.evidence.mice)?;
                    self.model.focus_gained();
                    let r = self.geometry.assigned;
                    if input.x_overflow
                        || input.y_overflow
                        || x < r.x
                        || y < r.y
                        || x - r.x >= u32::from(r.width)
                        || y - r.y >= u32::from(r.height)
                    {
                        self.model.cancel_pointer();
                        self.clear_pointer();
                    } else {
                        let layout = Layout::new(self.viewport);
                        let (x, y) = self.track_pointer(x - r.x, y - r.y, &layout);
                        let (down, up) = (
                            input.changed.left() && input.buttons.left(),
                            input.changed.left() && !input.buttons.left(),
                        );
                        let split = layout.split(&self.model) && self.model.panel_visible();
                        let panel = layout.panel_column(x);
                        if split && down {
                            if let Some(panel) = panel {
                                self.model.focus_column(panel);
                            }
                        }
                        if split && panel != Some(self.model.history_focus().is_some()) {
                            self.model.pointer(None, false, up);
                        } else if self.model.history_focus().is_some() {
                            let hit = (0..self.model.history_actions()).find(|&index| {
                                layout.history_action(&self.model, index).contains(x, y)
                            });
                            self.model.pointer(hit, down, up);
                        } else if layout.history.contains(x, y) {
                            self.model
                                .pointer_in_view(layout.bar_hit(x, y), down, up, split);
                        } else if layout
                            .result_bounds(self.viewport.text_scale())
                            .contains(x, y)
                            && down
                        {
                            self.model.command(Command::SelectResult);
                        } else if layout.expression.contains(x, y) {
                            let position = render::expression_caret_at(
                                &self.model,
                                layout,
                                self.viewport.text_scale(),
                                x,
                            );
                            self.model.caret_at(position, down, input.buttons.left());
                        } else {
                            self.model.pointer(layout.hit(x, y), down, up);
                        }
                    }
                }
            }
            let pending = self.clipboard_offer(&offer)?;
            match self.input.ack(&offer) {
                Ok(AckOutcome::Acknowledged) => {
                    increment(&mut self.evidence.input_acks)?;
                    if let Event::Appearance { high_contrast } = offer.event() {
                        self.model.system_theme(high_contrast, offer.light());
                        self.set_text_percent(offer.text_percent());
                        if nieuw_os_graphics::text::labels::set_language(offer.language()) {
                            self.model.force_full_repaint();
                        }
                    }
                    match pending {
                        Some(PendingClipboard::Copied { cut }) => {
                            if cut {
                                self.model.command(Command::Delete);
                            }
                            self.model.clipboard_notice(Notice::ClipboardCopied);
                        }
                        Some(PendingClipboard::Paste(text)) => {
                            let _ = self.model.paste_clipboard(text.as_str());
                        }
                        Some(PendingClipboard::Notice(notice)) => {
                            self.model.clipboard_notice(notice)
                        }
                        None => {}
                    }
                }
                Ok(AckOutcome::Superseded) => {
                    increment(&mut self.evidence.superseded)?;
                    self.cancel_focus();
                }
                Err(error) => {
                    self.input_failed = true;
                    self.evidence.ready = false;
                    self.model.input_lost();
                    increment(&mut self.evidence.errors)?;
                    return Err(Error::Input(error));
                }
            }
        }
        Ok(())
    }
    fn surface_failure(
        &mut self,
        error: nieuw_os_surface_protocol::client::Error,
    ) -> Result<(), Error> {
        self.surface_failed = true;
        self.input_failed = true;
        self.evidence.ready = false;
        let _ = self.input.close();
        self.cancel_focus();
        increment(&mut self.evidence.errors)?;
        Err(Error::Surface(error))
    }
    fn cancel_focus(&mut self) {
        self.model.cancel_focus();
        self.clear_pointer();
    }
    fn clear_pointer(&mut self) {
        self.pointer = None;
        self.cursor = self.cursor.map(|_| CURSOR_DEFAULT);
    }
    fn track_pointer(&mut self, x: u32, y: u32, layout: &Layout) -> (u32, u32) {
        let scale = self.viewport.text_scale();
        let point = (x / scale, y / scale);
        if let Some(code) = &mut self.cursor {
            self.pointer = Some((x, y));
            *code = if layout.expression.contains(point.0, point.1) {
                CURSOR_TEXT
            } else {
                CURSOR_DEFAULT
            };
        }
        point
    }
    fn paint_tile(&mut self) -> Result<(), Error> {
        if self.surface_failed || self.model.generation() == self.evidence.presented_generation {
            return Ok(());
        }
        self.evidence.ready = false;
        if self.frame != self.model.generation() {
            self.frame = self.model.generation();
            self.next_tile = 0;
        }
        let damage = self.model.paint_damage(self.viewport);
        let mut retained = 0;
        if self.retained_enabled && self.surface.retained_base().is_some() && !self.input_failed {
            while retained < nieuw_os_surface_protocol::MAX_RETAIN_TILES {
                let index = self
                    .next_tile
                    .checked_add(u64::from(retained))
                    .ok_or(Error::Binding)?;
                if index >= self.geometry.tiles() {
                    break;
                }
                let r = self.geometry.rectangle(index).map_err(|_| Error::Binding)?;
                if damage.intersects(r.x, r.y, u32::from(r.width), u32::from(r.height)) {
                    break;
                }
                retained += 1;
            }
        }
        let result = if retained != 0 {
            self.surface.retain(self.frame, self.next_tile, retained)
        } else {
            let r = self
                .geometry
                .rectangle(self.next_tile)
                .map_err(|_| Error::Binding)?;
            let mut pixels = [0u32; 256];
            render::render_tile(
                &self.model,
                self.viewport,
                Rect {
                    x: r.x,
                    y: r.y,
                    width: u32::from(r.width),
                    height: u32::from(r.height),
                },
                &mut pixels,
            )
            .map_err(|_| Error::Binding)?;
            let mut bytes = [0u8; 1024];
            for (pixel, chunk) in pixels
                .iter()
                .zip(bytes[..r.bytes()].as_chunks_mut::<4>().0.iter_mut())
            {
                chunk.copy_from_slice(&pixel.to_le_bytes());
            }
            self.surface
                .blit(self.frame, self.next_tile, r, &bytes[..r.bytes()])
        };
        if let Err(error) = result {
            return self.surface_failure(error);
        }
        if retained == 0 {
            increment(&mut self.evidence.tiles)?;
        }
        self.next_tile = self
            .next_tile
            .checked_add(u64::from(retained.max(1)))
            .ok_or(Error::Binding)?;
        if self.next_tile == self.geometry.tiles() {
            if !self.model.presented(self.frame) {
                return Err(Error::Binding);
            }
            increment(&mut self.evidence.frames)?;
            self.evidence.presented_generation = self.frame;
            self.evidence.ready = self.input_responded && !self.input_failed;
        }
        Ok(())
    }
    /// At most four input offers and eight scalar tile transactions. A partial
    /// frame never certifies a new current generation. No clipboard/files/IPC
    /// arithmetic backend or automatic replay is hidden in this iteration.
    pub fn step(&mut self) -> Result<(), Error> {
        self.step_succeeded = false;
        if self.model.exhausted() {
            return Err(Error::Counter);
        }
        let input = self.input_step();
        if self.model.exhausted() {
            return Err(Error::Counter);
        }
        // Publish only after input acknowledgements. A lost input channel
        // cannot confirm a hover, even if an earlier offer in the batch did.
        if self.input_failed {
            self.clear_pointer();
        }
        if !self.surface_failed {
            if let Some(code) = self.cursor {
                // Keyboard shortcuts can cover or reveal the field without mouse input.
                let code = if self.model.history_focus().is_some()
                    && !Layout::new(self.viewport).split(&self.model)
                {
                    CURSOR_DEFAULT
                } else {
                    code
                };
                if let Err(error) = self.surface.set_cursor(code) {
                    // Retire both owners, preserving the original input fault
                    // unless cleanup itself exhausted the evidence counter.
                    return match self.surface_failure(error) {
                        Err(Error::Surface(_)) if input.is_err() => input,
                        result => result,
                    };
                }
            }
        }
        for _ in 0..8 {
            self.paint_tile()?;
        }
        self.step_succeeded = input.is_ok();
        input
    }
    /// Calculator work is volatile. STOP closes both owners even if the first
    /// close fails; it does not save, discard a document or touch storage.
    pub fn stop_clean(&mut self) -> Result<(), Error> {
        self.clear_pointer();
        self.step_succeeded = false;
        let input = self.input.close().map_err(Error::Cleanup);
        let surface = self.surface.close().map_err(Error::Cleanup);
        self.evidence.ready = false;
        input.and(surface)
    }
    pub fn detach_presentation(&mut self) -> Result<(), Error> {
        self.clear_pointer();
        self.step_succeeded = false;
        self.input_empty = false;
        self.input_failed = true;
        self.surface_failed = true;
        self.evidence.ready = false;
        let input = self.input.retire().map_err(Error::Cleanup);
        let surface = self.surface.retire().map_err(Error::Cleanup);
        input.and(surface)
    }
    fn set_text_percent(&mut self, percent: u16) {
        if self.text_percent == percent {
            return;
        }
        self.text_percent = percent;
        let view = self.viewport;
        let next = Viewport::with_text(view.width(), view.height(), view.scale(), percent);
        if let Some(next) = next.filter(|next| next.text_scale() != view.text_scale()) {
            self.viewport = next;
            self.model.cancel_pointer();
            // Recompute only the cursor role, never replay a press or drag.
            if let Some((x, y)) = self.pointer {
                self.track_pointer(x, y, &Layout::new(next));
            }
            self.model.force_full_repaint();
        }
    }
    /// Ends the presentation for another window size: the endpoints stay open for
    /// `rebind_presentation` with a later epoch. `false` when one was closed.
    pub fn release_presentation(&mut self) -> bool {
        self.clear_pointer();
        if self.input_failed || self.surface_failed || !self.input.release() {
            return false;
        }
        self.surface.release();
        self.input_failed = true;
        self.surface_failed = true;
        self.evidence.ready = false;
        true
    }
    pub fn rebind_presentation(
        &mut self,
        mut input: Input<I>,
        mut surface: Surface<S>,
        geometry: Geometry,
    ) -> Result<(), Error> {
        let binding = input.binding();
        if !self.surface_failed
            || !self.input_failed
            || geometry.validate().is_err()
            || geometry.epoch == self.geometry.epoch
            || binding.epoch == self.input.binding().epoch
            || binding.width != geometry.width
            || binding.height != geometry.height
        {
            let _ = input.close();
            let _ = surface.close();
            return Err(Error::Binding);
        }
        let Some(viewport) = Viewport::with_text(
            u32::from(geometry.assigned.width),
            u32::from(geometry.assigned.height),
            self.viewport.scale(),
            self.text_percent,
        ) else {
            let _ = input.close();
            let _ = surface.close();
            return Err(Error::Binding);
        };
        if self.retained_enabled {
            if let Err(error) = surface.enable_retained() {
                let _ = input.close();
                let _ = surface.close();
                return Err(Error::Surface(error));
            }
        }
        if self.cursor.is_some() {
            if let Err(error) = surface.enable_cursor() {
                let _ = input.close();
                let _ = surface.close();
                return Err(Error::Surface(error));
            }
            self.clear_pointer();
        }
        self.model.force_full_repaint();
        self.input = input;
        self.surface = surface;
        self.geometry = geometry;
        self.viewport = viewport;
        self.input_failed = false;
        self.surface_failed = false;
        self.input_responded = false;
        self.input_empty = false;
        self.step_succeeded = false;
        self.frame = 0;
        self.next_tile = 0;
        self.evidence.presented_generation = 0;
        self.evidence.ready = false;
        Ok(())
    }
}

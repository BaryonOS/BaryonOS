//! Native app orchestration. No display/raw-input capabilities, framebuffer
//! mappings, fabricated receive envelopes or allocator are required here.
#![no_std]
#![forbid(unsafe_code)]
pub mod bootstrap;
pub mod idle;
use nieuw_os_catalog_client::Transport;
use nieuw_os_input_client::{clipboard, AckOutcome, Offer, Peek, Session as Input};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Error as ControllerError, InputEnvelope, Screen, Status},
    render::{Error as RenderError, Frame, SemanticId, SemanticNode},
    sem1, TILE_PIXELS,
};
use nieuw_os_surface_protocol::{
    client::{BatchTile, Session as Surface},
    Documents, Geometry, Opened, Rectangle, BATCH_MAX_TILES, RESIZE_EPOCH,
};
use ui_core::semantics::Actions;

/// When a wait for the answer to a read ends. Without unsaved work a request to stop leaves
/// all reads together one more second, before init gives up (`CONTROL_TICKS`, 200). An
/// interrupted read closes the storage connection, and unsaved work still needs that.
pub fn read_wait_end(deadline: u64, stop: bool, stop_seen: u64, unsaved: bool) -> u64 {
    if stop && !unsaved {
        deadline.min(stop_seen.saturating_add(100))
    } else {
        deadline
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Evidence {
    pub ready: bool,
    pub frames: u64,
    pub tiles: u64,
    pub keys: u64,
    pub mice: u64,
    pub input_acks: u64,
    pub superseded: u64,
    pub errors: u64,
    pub save_acks: u64,
    pub saved_revision: u64,
    pub saved_bytes: u64,
    pub saved_checksum: u64,
    /// Object of the last confirmed save; the open draft may already differ.
    pub saved_object: u64,
    /// Last actually completed current-generation paint, never an admission.
    pub presented_generation: u64,
    /// Diagnostic only: authenticated INP1 F12 Press, never Repeat/Release.
    pub f12_presses: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observation {
    /// Probe word 504 (SCREEN). 1 Material, 2 Editor, 3 ConfirmClose,
    /// 4 Rename, 5 Organize, 6 History, 7 Filter, 8 Deleted, 9 ConfirmPurge.
    /// The recovery probe requires 8 and 9 with no loaded draft.
    pub screen: u64,
    pub dirty: bool,
    pub draft_length: u64,
    pub draft_checksum: u64,
    pub object: u64,
    pub scale: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SemanticSnapshot {
    pub node_count: usize,
    pub generation: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Binding,
    CounterExhausted,
    Input(nieuw_os_input_client::Error),
    Surface(nieuw_os_surface_protocol::client::Error),
    Controller(nieuw_os_materiaal::controller::Error),
    Accessibility(RenderError),
    Semantics(sem1::Error),
    Cleanup(nieuw_os_sdk_runtime::Error),
    Unsaved,
}
/// Tiles inspected per step while looking for a changed tile. Rendering is
/// private CPU work; this keeps every iteration bounded and input-responsive.
pub const SCAN_LIMIT: u64 = 64;
/// One digest per tile of an 800x600 surface (25x75 tiles of 32x8).
pub const DAMAGE_TILES: usize = 1875;

/// FNV-1a over the exact canonical tile bytes. Used only to skip repainting
/// this app's own unchanged pixels; a collision can leave one stale tile of
/// the app's own surface, never another app's pixels or any authority.
fn digest(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ bytes.len() as u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn increment(value: &mut u64) -> Result<(), Error> {
    *value = value.checked_add(1).ok_or(Error::CounterExhausted)?;
    Ok(())
}

enum ClipboardEffect {
    Cut,
    Paste(clipboard::Text),
    Feedback(Status),
}

pub struct App<'a, V: Transport, I: Transport, S: Transport> {
    controller: Controller<'a, V>,
    input: Input<I>,
    surface: Surface<S>,
    geometry: Geometry,
    evidence: Evidence,
    input_responded: bool,
    input_empty: bool,
    /// What the desktop asked last: its list, and a line to open or 0 for the names.
    asked: Option<(u64, u8)>,
    step_succeeded: bool,
    input_failed: bool,
    surface_failed: bool,
    frame: u64,
    next_tile: u64,
    /// Turns that the last step of a save waited for the picture.
    held: u64,
    clipboard_enabled: bool,
    retained_enabled: bool,
    /// SUR1 version 2: changed tiles go out in batches with one reply.
    batched_enabled: bool,
    /// Digest per tile of what this surface actually shows, valid only after
    /// a complete frame in this epoch. `None` keeps full repaints.
    damage: Option<&'a mut [u64]>,
    damage_valid: bool,
    /// Tiles `[start, end)` blitted so far in the current frame.
    blitted: (u64, u64),
    /// Hull of tiles blitted by superseded partial frames since the last
    /// complete frame. The receiver refuses RETAIN for them and their cached
    /// digests may not be on screen, so they are always re-sent.
    stale: (u64, u64),
}
impl<'a, V: Transport, I: Transport, S: Transport> App<'a, V, I, S> {
    /// `geometry` must be the actual authenticated INFO response from this
    /// surface session. The caller has constructed three separately owned pairs.
    pub fn new(
        controller: Controller<'a, V>,
        input: Input<I>,
        surface: Surface<S>,
        geometry: Geometry,
    ) -> Result<Self, Error> {
        let view = controller.view();
        let binding = input.binding();
        if geometry.validate().is_err()
            || view.viewport.width() != u32::from(geometry.assigned.width)
            || view.viewport.height() != u32::from(geometry.assigned.height)
            || view.viewport.epoch() != geometry.epoch
            || binding.width != geometry.width
            || binding.height != geometry.height
        {
            return Err(Error::Binding);
        }
        Ok(Self {
            controller,
            input,
            surface,
            geometry,
            evidence: Evidence::default(),
            input_responded: false,
            input_empty: false,
            asked: None,
            step_succeeded: false,
            input_failed: false,
            surface_failed: false,
            frame: 0,
            next_tile: 0,
            held: 0,
            clipboard_enabled: false,
            retained_enabled: false,
            batched_enabled: false,
            damage: None,
            damage_valid: false,
            blitted: (0, 0),
            stale: (0, 0),
        })
    }
    /// Like `new`, but after the first complete frame only changed tiles (and
    /// the final, frame-completing tile) are sent. `cache` must hold at least
    /// one digest per surface tile; otherwise this falls back to full repaints.
    pub fn with_damage_cache(
        controller: Controller<'a, V>,
        input: Input<I>,
        surface: Surface<S>,
        geometry: Geometry,
        cache: &'a mut [u64],
    ) -> Result<Self, Error> {
        let mut app = Self::new(controller, input, surface, geometry)?;
        app.use_damage_cache(cache, geometry);
        Ok(app)
    }
    /// `with_damage_cache` for an app that already is in its final memory: every move of an
    /// app takes its whole size on the stack.
    pub fn use_damage_cache(&mut self, cache: &'a mut [u64], geometry: Geometry) {
        if (cache.len() as u64) >= geometry.tiles() {
            self.damage = Some(cache);
        }
    }
    pub fn controller(&self) -> &Controller<'a, V> {
        &self.controller
    }
    /// To set the controller up once it is in its final memory.
    pub fn controller_mut(&mut self) -> &mut Controller<'a, V> {
        &mut self.controller
    }
    /// An authenticated init request to close this application, independent of
    /// system shutdown. The controller retains dirty work until an explicit
    /// save/discard decision and refuses a competing ordinary save.
    pub fn request_app_close(&mut self) -> Result<(), ControllerError> {
        self.controller.request_app_close()
    }
    pub fn app_close_ready(&self) -> bool {
        self.controller.app_close_ready()
    }
    /// After STOP_REFUSED, offer the ordinary return-to-list decision without
    /// arming an app close or replacing an existing decision or active save.
    pub fn show_stop_refusal(&mut self) -> Result<(), ControllerError> {
        let view = self.controller.view();
        if view.screen == Screen::Editor
            && view.document_dirty
            && view.can_save
            && !view.saving
            && !view.app_close_requested
            && view.document_menu.is_none()
        {
            self.controller.request_back()?;
        }
        Ok(())
    }
    /// Protocol opt-in for the window compositor, never an input authority.
    pub fn enable_clipboard(&mut self) {
        self.clipboard_enabled = true;
    }
    /// Only the jointly built window compositor promises private retained
    /// backing. Legacy display adapters keep the original full-frame path.
    pub fn enable_retained(&mut self) -> Result<(), Error> {
        self.surface.enable_retained().map_err(Error::Surface)?;
        self.retained_enabled = true;
        Ok(())
    }
    /// Opt in to batched commit replies before the first paint. Fails without
    /// the transport's reply deadline; there is no per-tile fallback.
    pub fn enable_batched(&mut self) -> Result<(), Error> {
        self.surface.enable_batched().map_err(Error::Surface)?;
        self.batched_enabled = true;
        Ok(())
    }
    pub fn surface_counts(&self) -> nieuw_os_surface_protocol::client::SurfaceCounts {
        self.surface.counts()
    }
    /// Before a sleep that only `can_idle` allows: where the compositor sends its message when
    /// input waits. `None` when it was not asked, as while an answer of the user is out that
    /// brings no message.
    pub fn wake_me(&mut self) -> Option<nieuw_os_sdk_runtime::ReceiveEndpoint> {
        if self.controller.is_asking() {
            return None;
        }
        // A session that broke here shows it again at the next step.
        let asked = self.input.wake_me(None).unwrap_or(false);
        asked.then(|| self.input.binding().receive)
    }
    /// Only a completed, successful turn ending in PEEK Empty may park.
    /// Unsaved document contents alone are not pending work. The current
    /// render must be fully acknowledged; saving/uncertain/recovery states
    /// and a closed or outstanding input or surface must keep the adapter runnable.
    /// A closed document connection has nothing left to wait for.
    pub fn can_idle(&self) -> bool {
        let document = self.controller.document();
        self.step_succeeded
            && !self.controller.answer_pending()
            && self.input_empty
            && self.asked.is_none()
            && !self.input_failed
            && !self.surface_failed
            && !self.input.is_closed()
            && self.input.outstanding().is_none()
            && !self.surface.is_closed()
            && !document.is_saving()
            && !document.is_uncertain()
            && !document.is_conflicted()
            && self.evidence.ready
            && self.controller.presented_generation() == Some(self.frame)
            && self.evidence.presented_generation == self.frame
            && self.next_tile == self.geometry.tiles()
    }
    /// Read the current UI semantics from this app's own document state.
    /// This does not publish the tree to another process or authorize access.
    pub fn semantics<'s>(&'s self, out: &mut [SemanticNode<'s>]) -> Result<usize, Error> {
        self.semantic_snapshot(out)
            .map(|snapshot| snapshot.node_count)
    }
    /// Return the bounded semantic tree together with the generation required
    /// to bind a later app-local action to this exact controller snapshot.
    pub fn semantic_snapshot<'s>(
        &'s self,
        out: &mut [SemanticNode<'s>],
    ) -> Result<SemanticSnapshot, Error> {
        let view = self.controller.view();
        let generation = view.generation;
        let node_count = Frame::new(view)
            .semantics(out)
            .map_err(Error::Accessibility)?;
        Ok(SemanticSnapshot {
            node_count,
            generation,
        })
    }
    /// Encode the current tree as a SEM1 snapshot body into `out`. Returns the
    /// body length and the generation an `ACT` must name. Publishes nothing.
    pub fn sem1_snapshot(&self, out: &mut [u8]) -> Result<(usize, u64), Error> {
        let view = self.controller.view();
        let length = sem1::encode(view, out).map_err(Error::Semantics)?;
        Ok((length, view.generation))
    }
    /// Apply one SEM1 `ACT` (U04 INV-5, N-A4). The node must exist in the
    /// current tree and advertise `action` there; the controller then
    /// revalidates node, action bit, enabled state and `generation` as for
    /// every app-local semantic action. A refusal changes no state.
    pub fn act_sem1(
        &mut self,
        generation: u64,
        node: u32,
        action: Actions,
        value: Option<&str>,
    ) -> Result<(), Error> {
        let resolved = sem1::resolve(self.controller.view(), node).map_err(Error::Semantics)?;
        let result = match resolved {
            Some((id, advertised)) if advertised.contains(action) => match (action, value) {
                (Actions::ACTIVATE, None) => self.controller.activate_semantic(id, generation),
                (Actions::SET_VALUE, Some(text)) => {
                    self.controller.set_semantic_value(id, generation, text)
                }
                _ => Err(ControllerError::InvalidInput),
            },
            _ => Err(ControllerError::InvalidInput),
        };
        self.semantic_operation(result)
    }
    /// Dispatch an action within this app after the controller revalidates the
    /// node, action bit, enabled state, and snapshot generation.
    pub fn activate_semantic(&mut self, id: SemanticId, generation: u64) -> Result<(), Error> {
        let result = self.controller.activate_semantic(id, generation);
        self.semantic_operation(result)
    }
    /// Update this app's current draft only. Persistence still requires Save.
    pub fn set_semantic_value(
        &mut self,
        id: SemanticId,
        generation: u64,
        value: &str,
    ) -> Result<(), Error> {
        let result = self.controller.set_semantic_value(id, generation, value);
        self.semantic_operation(result)
    }
    pub fn evidence(&self) -> Evidence {
        let mut evidence = self.evidence;
        evidence.ready &=
            self.controller.presented_generation() == Some(evidence.presented_generation);
        evidence
    }
    /// Diagnostic only. The current frame is complete and the catalogue has loaded.
    pub fn ready_with_list(&self) -> bool {
        let view = self.controller.view();
        // evidence() already rejects dirty and superseded generations.
        view.list_loaded && self.evidence().ready
    }
    pub fn observation(&self) -> Observation {
        let view = self.controller.view();
        let draft = self.controller.document().draft();
        Observation {
            screen: match view.screen {
                Screen::Material => 1,
                Screen::Editor => 2,
                Screen::ConfirmClose => 3,
                Screen::Rename => 4,
                Screen::Organize => 5,
                Screen::History => 6,
                Screen::Filter => 7,
                Screen::Deleted => 8,
                Screen::ConfirmPurge => 9,
                Screen::Conflict => 10,
                Screen::Kept => 11,
            },
            dirty: self.controller.document().is_dirty(),
            draft_length: draft.map_or(0, |d| d.contents.len() as u64),
            draft_checksum: draft.map_or(0, |d| {
                volume_core::checksum_update(volume_core::FNV_OFFSET, d.contents)
            }),
            object: draft.map_or(u64::MAX, |d| d.object),
            scale: u64::from(view.viewport.scale().display()),
        }
    }
    pub const fn is_visible(&self) -> bool {
        self.evidence.frames != 0 && !self.surface_failed
    }
    pub const fn input_failed(&self) -> bool {
        self.input_failed
    }
    fn operation(
        &mut self,
        result: Result<(), nieuw_os_materiaal::controller::Error>,
    ) -> Result<(), Error> {
        if result.is_err() {
            increment(&mut self.evidence.errors)?;
        }
        // The controller records the precise storage/edit failure in its view;
        // retain the draft and continue serving cancel/back rather than exit.
        Ok(())
    }
    fn semantic_operation(&mut self, result: Result<(), ControllerError>) -> Result<(), Error> {
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                increment(&mut self.evidence.errors)?;
                Err(Error::Controller(error))
            }
        }
    }

    /// Record that the input session is gone; returns what the step reports.
    fn surface_lost(&mut self, error: nieuw_os_surface_protocol::client::Error) -> Error {
        self.surface_failed = true;
        self.evidence.ready = false;
        let _ = self.input.close();
        let _ = self.controller.cancel_pointer();
        match increment(&mut self.evidence.errors) {
            Ok(()) => Error::Surface(error),
            Err(error) => error,
        }
    }
    fn input_lost(&mut self, error: nieuw_os_input_client::Error) -> Error {
        self.input_failed = true;
        self.evidence.ready = false;
        if let Err(error) = self.controller.input_lost() {
            return Error::Controller(error);
        }
        match increment(&mut self.evidence.errors) {
            Ok(()) => Error::Input(error),
            Err(error) => error,
        }
    }
    fn clipboard_offer(&mut self, offer: &Offer) -> Result<Option<ClipboardEffect>, Error> {
        use clipboard::Operation;
        let Event::Key(key) = offer.event() else {
            return Ok(None);
        };
        if !self.clipboard_enabled {
            return Ok(None);
        }
        let Some(operation) = Operation::from_gesture(key) else {
            return Ok(None);
        };
        // Check focus before requesting any text. The controller checks again after ACK.
        if !self.controller.document_input_context() {
            return Ok(None);
        }
        let result = match operation {
            Operation::Copy => {
                let cut = key.key == ui_core::PhysicalKey::X;
                if cut && !self.controller.editable() {
                    return Ok(Some(ClipboardEffect::Feedback(
                        Status::ClipboardUnavailable,
                    )));
                }
                let selected = self.controller.clipboard_selection().unwrap_or("");
                self.input.clipboard_copy(offer, selected).map(|()| {
                    if cut {
                        ClipboardEffect::Cut
                    } else {
                        ClipboardEffect::Feedback(Status::ClipboardCopied)
                    }
                })
            }
            Operation::Paste if !self.controller.editable() => return Ok(None),
            Operation::Paste => self
                .input
                .clipboard_paste(offer)
                .map(ClipboardEffect::Paste),
        };
        match result {
            Ok(effect) => Ok(Some(effect)),
            Err(clipboard::Error::Input(error)) => Err(self.input_lost(error)),
            Err(error) => Ok(Some(ClipboardEffect::Feedback(match error {
                clipboard::Error::Empty if operation == Operation::Copy => {
                    Status::ClipboardSelection
                }
                clipboard::Error::Empty => Status::ClipboardEmpty,
                clipboard::Error::TooLong => Status::ClipboardTooLong,
                _ => Status::ClipboardUnavailable,
            }))),
        }
    }
    /// Only the Acknowledged branch may deliver an event, start a storage
    /// operation, or count an applied key/mouse action.
    #[inline(never)]
    fn deliver_acknowledged(&mut self, offer: &Offer) -> Result<bool, Error> {
        let mut envelope = InputEnvelope {
            epoch: offer.epoch(),
            sequence: offer.sequence(),
            generation: offer.generation(),
            event: offer.event(),
        };
        let result = match envelope.event {
            Event::Mouse { input, x, y } => {
                increment(&mut self.evidence.mice)?;
                let r = self.geometry.assigned;
                if x >= r.x
                    && y >= r.y
                    && x - r.x < u32::from(r.width)
                    && y - r.y < u32::from(r.height)
                {
                    envelope.event = Event::Mouse {
                        input,
                        x: x - r.x,
                        y: y - r.y,
                    };
                    self.controller.deliver_text(envelope, "")
                } else {
                    // Do not turn an outside release into a clamped click.
                    // Existing physical button changed-bits survive reentry.
                    self.controller.cancel_pointer()
                }
            }
            Event::Key(key) => {
                if key.key == ui_core::PhysicalKey::F12 && key.action == ui_core::KeyAction::Press {
                    increment(&mut self.evidence.f12_presses)?;
                }
                increment(&mut self.evidence.keys)?;
                let accepted = self
                    .controller
                    .deliver_text(envelope, offer.text().as_str());
                if accepted.is_ok()
                    && key.key == ui_core::PhysicalKey::H
                    && key.action == ui_core::KeyAction::Press
                    && key.modifiers.control()
                    && key.modifiers.alt()
                    && !key.modifiers.shift()
                    && !key.modifiers.super_key()
                {
                    self.controller.toggle_high_contrast()
                } else {
                    accepted
                }
            }
            Event::Cancel(_) | Event::PointerLeave => self.controller.deliver_text(envelope, ""),
            Event::Documents { list, line } => {
                self.asked = Some((list, line));
                Ok(())
            }
            Event::Appearance { high_contrast } => self
                .controller
                .set_language(offer.language())
                .and_then(|()| {
                    self.controller
                        .system_look(high_contrast, offer.light(), offer.text_percent())
                }),
        };
        let accepted = result.is_ok();
        self.operation(result)?;
        Ok(accepted)
    }
    /// Answer the desktop, which gets names and never a document. Waits for a save.
    fn answer_desktop(&mut self) -> Result<(), Error> {
        let busy = self.controller.document().is_saving()
            || self.controller.library_change_pending()
            || self.controller.hands_over();
        let Some((list, line)) = self.asked.take_if(|_| !busy && !self.surface_failed) else {
            return Ok(());
        };
        let sent = if line == 0 {
            let mut names = Documents::EMPTY;
            self.controller.offer_names(&mut |name| names.push(name));
            self.surface.send_documents(list, &names)
        } else {
            let opened = match self.controller.open_offered(line.into()) {
                Some(true) => Opened::Opened,
                Some(false) => Opened::Refused,
                None => Opened::Gone,
            };
            self.surface.document_opened(list, line.into(), opened)
        };
        sent.map_err(|error| self.surface_lost(error))
    }
    fn input_step(&mut self) -> Result<(), Error> {
        self.input_empty = false;
        if self.input_failed || self.surface_failed {
            return Ok(());
        }
        let clean = !self.controller.document().is_dirty();
        // A bounded batch between tiles, never an unbounded event-drain loop.
        for turn in 0..4 {
            // The caller learns about new unsaved work before the next event can start
            // a read, see `read_wait_end`.
            if turn != 0 && clean && self.controller.document().is_dirty() {
                break;
            }
            // Text typed now would be lost with the document that an app has got. It
            // waits in the queue until the caller has passed the notice on.
            if self.controller.hands_over() || self.controller.library_change_pending() {
                break;
            }
            let offer = match self.input.peek() {
                Ok(Peek::Empty) => {
                    self.input_responded = true;
                    self.input_empty = true;
                    break;
                }
                Ok(Peek::Offer(offer)) => {
                    self.input_responded = true;
                    offer
                }
                Err(error) => return Err(self.input_lost(error)),
            };
            // CLP1 requires the exact still-offered gesture: ACK invalidates
            // its ticket. Prepare copy/paste over the sole input owner first,
            // without delivering the key or applying feedback/document text.
            // A rejected ACK drops (and zeroizes) any staged clipboard text.
            let clipboard = self.clipboard_offer(&offer)?;
            match self.input.ack(&offer) {
                Ok(AckOutcome::Acknowledged) => {
                    increment(&mut self.evidence.input_acks)?;
                    if !self.deliver_acknowledged(&offer)? {
                        continue;
                    }
                    match clipboard {
                        Some(ClipboardEffect::Paste(text)) => {
                            let result = self.controller.paste_clipboard(text.as_str());
                            self.operation(result)?;
                        }
                        Some(ClipboardEffect::Cut) => {
                            if self.controller.editable()
                                && self.controller.clipboard_selection().is_some()
                            {
                                let result = self.controller.insert("");
                                if result.is_ok() {
                                    self.controller
                                        .clipboard_feedback(Status::ClipboardCopied)
                                        .map_err(Error::Controller)?;
                                }
                                self.operation(result)?;
                            }
                        }
                        Some(ClipboardEffect::Feedback(status)) => {
                            self.controller
                                .clipboard_feedback(status)
                                .map_err(Error::Controller)?;
                        }
                        None => {}
                    }
                }
                Ok(AckOutcome::Superseded) => {
                    increment(&mut self.evidence.superseded)?;
                    // The next PEEK supplies the real cancellation with its
                    // own sequence; never deliver the superseded envelope.
                }
                Err(error) => return Err(self.input_lost(error)),
            }
        }
        Ok(())
    }
    /// `shown`: the last step waits until the picture says that the save runs.
    fn save_step(&mut self, shown: bool) -> Result<(), Error> {
        let library = self.controller.library_change_pending();
        if shown
            && (library || self.controller.document().commits_next())
            && self.controller.presented_generation().is_none()
            && !self.surface_failed
            && self.held < 2 * self.geometry.tiles()
        {
            self.held += 1;
            return Ok(());
        }
        self.held = 0;
        if library {
            let result = self.controller.finish_library_change();
            return self.operation(result);
        }
        if self.controller.document().is_saving() {
            match self.controller.advance_save() {
                Ok(true) => {
                    // Only save_next's validated COMMIT response reaches here.
                    increment(&mut self.evidence.save_acks)?;
                    if let Some(draft) = self.controller.document().draft() {
                        self.evidence.saved_revision = draft.loaded_revision;
                        self.evidence.saved_object = draft.object;
                        self.evidence.saved_bytes = draft.contents.len() as u64;
                        self.evidence.saved_checksum =
                            volume_core::checksum_update(volume_core::FNV_OFFSET, draft.contents);
                    }
                }
                Ok(false) => {}
                Err(_) => increment(&mut self.evidence.errors)?,
            }
        } else if self.controller.advance_question().is_err() {
            increment(&mut self.evidence.errors)?;
        }
        Ok(())
    }
    /// One tile transaction of at most `limit` tiles (more than one only in a
    /// batched session). Charge the tiles blitted, at least one for progress,
    /// or the entire remaining budget when idle.
    fn paint_step(&mut self, limit: usize) -> Result<usize, Error> {
        // Return the remaining budget when idle so the caller need not build
        // another view (including UTF-8 validation of the draft) to check it.
        if self.surface_failed || self.controller.presented_generation().is_some() {
            return Ok(limit);
        }
        let mut view = self.controller.view();
        // A completed old frame never certifies a partial current paint.
        self.evidence.ready = false;
        if view.generation != self.frame {
            // Keep tiles a superseded partial frame blitted out of
            // digest-proven RETAIN until the next complete frame.
            let (start, end) = self.blitted;
            if start != end {
                self.stale = if self.stale.0 == self.stale.1 {
                    self.blitted
                } else {
                    (self.stale.0.min(start), self.stale.1.max(end))
                };
            }
            self.blitted = (0, 0);
            self.frame = view.generation;
            self.next_tile = 0;
        }
        if self.input_failed && !self.controller.document().is_uncertain() {
            view.status = Status::InputLost;
            view.can_save = false;
        }
        let damage = self.controller.paint_damage();
        // Tiles outside controller damage are covered by RETAIN runs.
        let retain_runs =
            self.retained_enabled && self.surface.retained_base().is_some() && !self.input_failed;
        let mut retained = 0;
        if retain_runs {
            while retained < nieuw_os_surface_protocol::MAX_RETAIN_TILES {
                let index = self
                    .next_tile
                    .checked_add(u64::from(retained))
                    .ok_or(Error::Binding)?;
                if index >= self.geometry.tiles() {
                    break;
                }
                let rectangle = self.geometry.rectangle(index).map_err(|_| Error::Binding)?;
                if damage.intersects(
                    rectangle.x,
                    rectangle.y,
                    u32::from(rectangle.width),
                    u32::from(rectangle.height),
                ) {
                    break;
                }
                retained += 1;
            }
        }
        // Digests of the blitted tiles `next_tile..next_tile + sent`.
        let mut digests = [0; BATCH_MAX_TILES];
        let mut sent = 0;
        let result = if retained != 0 {
            self.surface.retain(self.frame, self.next_tile, retained)
        } else {
            let frame = Frame::for_files(view);
            let last = self.geometry.tiles() - 1;
            let start = self.next_tile;
            let mut scanned = 0;
            let mut bytes = [[0; 1024]; BATCH_MAX_TILES];
            let found = loop {
                let (rectangle, hash, unchanged) =
                    self.render_tile(&frame, self.next_tile, last, &mut bytes[0])?;
                if !unchanged {
                    break Some((rectangle, hash));
                }
                self.next_tile += 1;
                scanned += 1;
                if scanned == SCAN_LIMIT {
                    break None;
                }
            };
            if self.retained_enabled && scanned != 0 {
                // The first changed tile, if any, is rendered again next step.
                self.next_tile = start;
                retained = scanned as u32;
                self.surface.retain(self.frame, start, retained)
            } else if let Some(first) = found {
                let mut rectangles = [first.0; BATCH_MAX_TILES];
                digests[0] = first.1;
                sent = 1;
                // Batch membership is fixed before the first send: consecutive
                // changed tiles, stopping where version 1 would send RETAIN or
                // at the frame's last tile, which always closes the batch.
                let mut index = self.next_tile;
                while self.batched_enabled && sent < limit.min(BATCH_MAX_TILES) && index != last {
                    index += 1;
                    let r = self.geometry.rectangle(index).map_err(|_| Error::Binding)?;
                    if retain_runs
                        && !damage.intersects(r.x, r.y, u32::from(r.width), u32::from(r.height))
                    {
                        break;
                    }
                    let (rectangle, hash, unchanged) =
                        self.render_tile(&frame, index, last, &mut bytes[sent])?;
                    if unchanged {
                        break;
                    }
                    rectangles[sent] = rectangle;
                    digests[sent] = hash;
                    sent += 1;
                }
                if sent == 1 {
                    self.surface.blit(
                        self.frame,
                        self.next_tile,
                        first.0,
                        &bytes[0][..first.0.bytes()],
                    )
                } else {
                    let tiles: [BatchTile; BATCH_MAX_TILES] = core::array::from_fn(|i| BatchTile {
                        tile: self.next_tile + i as u64,
                        rectangle: rectangles[i],
                        pixels: &bytes[i][..rectangles[i].bytes()],
                    });
                    self.surface.blit_batch(self.frame, &tiles[..sent])
                }
            } else {
                return Ok(1);
            }
        };
        if let Err(error) = result {
            return Err(self.surface_lost(error));
        }
        // Only a positive reply reaches here: it confirms every tile it covers,
        // in order, exactly as one per-tile reply each would.
        for hash in &digests[..sent] {
            increment(&mut self.evidence.tiles)?;
            let cache = self.damage.as_deref_mut();
            if let Some(kept) = cache.and_then(|c| c.get_mut(self.next_tile as usize)) {
                *kept = *hash;
            }
            if self.blitted.0 == self.blitted.1 {
                self.blitted.0 = self.next_tile;
            }
            self.blitted.1 = self.next_tile + 1;
            self.next_tile += 1;
        }
        self.next_tile = self
            .next_tile
            .checked_add(u64::from(retained))
            .ok_or(Error::Binding)?;
        if self.next_tile == self.geometry.tiles() {
            // The cache now describes the complete frame the surface shows;
            // the receiver clears its changed-since-base state at this point.
            // A window can be larger than the cache; then every tile is drawn.
            let cache = self.damage.as_ref();
            self.damage_valid = cache.is_some_and(|c| c.len() as u64 >= self.geometry.tiles());
            self.stale = (0, 0);
            self.blitted = (0, 0);
            if !self.controller.presented(self.frame, self.geometry.epoch) {
                return Err(Error::Binding);
            }
            increment(&mut self.evidence.frames)?;
            self.evidence.presented_generation = self.frame;
            self.evidence.ready = self.input_responded && !self.input_failed;
        }
        Ok(sent.max(1))
    }
    /// Renders tile `index` into `bytes`. Returns its rectangle, its digest
    /// (0 without a cache) and whether the surface already shows these bytes.
    fn render_tile(
        &self,
        frame: &Frame<'_>,
        index: u64,
        last: u64,
        bytes: &mut [u8; 1024],
    ) -> Result<(Rectangle, u64, bool), Error> {
        let rectangle = self.geometry.rectangle(index).map_err(|_| Error::Binding)?;
        let mut pixels = [0; TILE_PIXELS];
        let rendered = frame
            .render_tile(rectangle.x, rectangle.y, &mut pixels)
            .map_err(|_| Error::Binding)?;
        if rendered.width != u32::from(rectangle.width)
            || rendered.height != u32::from(rectangle.height)
        {
            return Err(Error::Binding);
        }
        for (p, chunk) in pixels
            .iter()
            .zip(bytes[..rectangle.bytes()].as_chunks_mut::<4>().0.iter_mut())
        {
            chunk.copy_from_slice(&p.to_le_bytes());
        }
        let hash = if self.damage.is_some() {
            digest(&bytes[..rectangle.bytes()])
        } else {
            0
        };
        // Controller damage is conservative (often the whole viewport).
        // Every tile is rendered, so a tile whose bytes match the
        // digest of what the surface shows is unchanged; retained mode
        // covers such a run with RETAIN instead of omitting it.
        let unchanged = self.damage_valid
            && index != last
            && !(self.stale.0..self.stale.1).contains(&index)
            && (!self.retained_enabled || self.surface.retained_base().is_some())
            && self
                .damage
                .as_deref()
                .is_some_and(|cache| cache[index as usize] == hash);
        Ok((rectangle, hash, unchanged))
    }
    /// Each iteration performs <=4 PEEK/ACK pairs, one pending save exchange,
    /// one bounded tile transaction and at most SCAN_LIMIT private tile renders.
    /// Individual IPC polling is also bounded.
    /// Input/surface failure leaves document memory alive for explicit recovery.
    pub fn step(&mut self) -> Result<(), Error> {
        self.step_succeeded = false;
        let input = self.input_step();
        self.save_step(false)?;
        let input = input.and_then(|()| self.answer_desktop());
        let paint = self.paint_step(1).map(drop);
        let result = input.and(paint);
        self.step_succeeded = result.is_ok();
        result
    }
    /// Interactive VM profile: one bounded input/save pass, then tile
    /// transactions covering at most four tiles (at most 4 * SCAN_LIMIT tile
    /// inspections). A batched session sends them with fewer replies.
    /// No input, stop or save progress is serviced
    /// between those transactions; this is a work bound, not a latency promise.
    /// The diagnostic one-tile `step` contract remains unchanged.
    pub fn step_interactive(&mut self) -> Result<(), Error> {
        self.step_succeeded = false;
        self.controller.defer_library_changes(true);
        let input = self.input_step();
        self.controller.defer_library_changes(false);
        self.save_step(true)?;
        let input = input.and_then(|()| self.answer_desktop());
        let mut paint = Ok(());
        let mut budget = 4;
        while budget != 0 {
            match self.paint_step(budget) {
                Ok(used) => budget = budget.saturating_sub(used),
                Err(error) => {
                    paint = Err(error);
                    break;
                }
            }
        }
        let result = input.and(paint);
        self.step_succeeded = result.is_ok();
        result
    }
    /// Close presentation only. Document ownership, draft and save state stay
    /// live while the supervisor replaces the failed display/input services.
    pub fn detach_presentation(&mut self) -> Result<(), Error> {
        self.step_succeeded = false;
        self.input_empty = false;
        self.surface_failed = true;
        self.input_failed = true;
        self.evidence.ready = false;
        let input = self.input.retire().map_err(Error::Cleanup);
        let surface = self.surface.retire().map_err(Error::Cleanup);
        input.and(surface)
    }
    /// Ends the presentation for another window size: the endpoints stay open for
    /// `rebind_presentation` with a later epoch. `false` when one was closed.
    pub fn release_presentation(&mut self) -> bool {
        if self.input_failed || self.surface_failed || !self.input.release() {
            return false;
        }
        self.surface.release();
        self.input_failed = true;
        self.surface_failed = true;
        self.evidence.ready = false;
        true
    }
    /// The fallible part of a rebind. The caller closes both sessions on failure.
    fn prepare_rebind(
        &mut self,
        binding: nieuw_os_input_client::Binding,
        surface: &mut Surface<S>,
        geometry: Geometry,
    ) -> Result<(), Error> {
        if !self.surface_failed
            || !self.input_failed
            || geometry.validate().is_err()
            || geometry.epoch == self.geometry.epoch
            || binding.epoch == self.input.binding().epoch
            || binding.width != geometry.width
            || binding.height != geometry.height
        {
            return Err(Error::Binding);
        }
        let viewport = nieuw_os_materiaal::Viewport::new(
            u32::from(geometry.assigned.width),
            u32::from(geometry.assigned.height),
            self.controller.viewport().scale(),
            geometry.epoch,
        )
        .map_err(|_| Error::Binding)?;
        let resized = self.input.binding().epoch.checked_add(RESIZE_EPOCH) == Some(binding.epoch);
        self.controller
            .resize(viewport)
            .and_then(|()| {
                if resized {
                    self.controller.resize_input(binding.epoch)
                } else {
                    self.controller.rebind_input(binding.epoch)
                }
            })
            .map_err(Error::Controller)?;
        // Another display never asked this. After a resize the same one still waits for it.
        if !resized {
            self.asked = None;
        }
        // Every rebind is a new session: repeat both opt-ins.
        if self.retained_enabled {
            surface.enable_retained().map_err(Error::Surface)?;
        }
        if self.batched_enabled {
            surface.enable_batched().map_err(Error::Surface)?;
        }
        Ok(())
    }
    pub fn rebind_presentation(
        &mut self,
        mut input: Input<I>,
        mut surface: Surface<S>,
        geometry: Geometry,
    ) -> Result<(), Error> {
        if let Err(error) = self.prepare_rebind(input.binding(), &mut surface, geometry) {
            let _ = input.close();
            let _ = surface.close();
            return Err(error);
        }
        self.input = input;
        self.surface = surface;
        self.geometry = geometry;
        // A replacement compositor has no backing pixels from the old epoch.
        // Repaint it densely even if document and geometry are unchanged.
        self.damage_valid = false;
        self.input_failed = false;
        self.surface_failed = false;
        self.input_responded = false;
        self.input_empty = false;
        self.step_succeeded = false;
        self.frame = 0;
        self.next_tile = 0;
        self.blitted = (0, 0);
        self.stale = (0, 0);
        self.evidence.presented_generation = 0;
        self.evidence.ready = false;
        Ok(())
    }
    /// Keep unsaved text for after a power cut, while no input is waiting.
    pub fn keep_unsaved(&mut self, now: u64) {
        if self.step_succeeded && self.input_empty && !self.controller.document().is_saving() {
            self.controller.keep_unsaved(now);
        }
    }
    pub fn stop_clean(&mut self) -> Result<(), Error> {
        self.step_succeeded = false;
        if self.controller.document().is_dirty() || self.controller.document().is_saving() {
            return Err(Error::Unsaved);
        }
        // Attempt all endpoint owners even if one cleanup reports an error.
        let document = self.controller.close_clean().map_err(Error::Controller);
        let input = self.input.close().map_err(Error::Cleanup);
        let surface = self.surface.close().map_err(Error::Cleanup);
        document.and(input).and(surface)
    }
}

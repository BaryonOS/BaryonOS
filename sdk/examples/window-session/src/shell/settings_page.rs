//! Settings: what the settings service confirms, and the actions of the page.
use super::*;

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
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
        let layout = self.key_layout(true);
        let mut client = settings::Client::new(pid, epoch, timeout);
        self.service_now = now;
        self.service_out = client.get(now);
        self.service = Some(client);
        self.layout_changed_from(layout);
    }
    /// What was typed on another layout goes, and the page names the present one.
    pub(super) fn layout_changed_from(&mut self, before: &'static ui_core::Layout) {
        if !core::ptr::eq(before, self.key_layout(true)) {
            self.clear_secrets();
        }
        self.name_layout();
        if self.page == Page::Keyboard {
            // The stored layout and the language can become known while the page is open.
            if (self.asks_keys() || self.asked_by_settings())
                && self.setup.keys.chosen == self.setup.keys.start
            {
                self.propose_keys();
            }
            self.answer_setup();
        }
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
        let layout = self.key_layout(true);
        let outcome = self
            .service
            .as_mut()
            .and_then(|client| client.accept(sender, cap_count, tag, payload));
        self.lost_set &= outcome.is_none();
        let changed = self.settings_outcome(outcome);
        self.settle_keys();
        // After the outcome, which may clear the notice.
        self.layout_changed_from(layout);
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
            changed |= !self.notice.as_str().is_empty();
        }
        // The service answers only once the volume has mounted, which can
        // outlast one deadline at boot: ask again until a record is confirmed.
        // A refused send (service gone) aborts instead and is not retried.
        // Also after a save without an answer, which may still have landed.
        if lost_get && !self.service.as_ref().is_some_and(settings::Client::busy) {
            // Discard the expired frame even if the first dispatch was delayed.
            self.service_out = self
                .service
                .as_mut()
                .filter(|client| lost_set || !client.has_record())
                .and_then(|client| client.get(self.service_now));
        }
        changed
    }
    pub(super) fn settings_outcome(&mut self, outcome: Option<Outcome>) -> bool {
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
                    .is_some_and(settings::Client::motion_stopped);
                self.settings.text_percent = self.text_percent();
                self.pointer = pointer;
                self.settings.input = input;
                self.settings.timers = timers;
                let correction =
                    (self.service.as_ref()).map_or_else(Default::default, |c| c.correction());
                self.stored_region(region, correction);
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
                    Some(Choice::Correct(asked)) if asked == correction => {
                        self.wanted = None;
                        self.settings.undo = None;
                        self.settings.changed = None;
                        ""
                    }
                    Some(Choice::Keys(asked))
                        if self.service.as_ref().and_then(settings::Client::keyboard)
                            == Some(asked) =>
                    {
                        self.wanted = None;
                        self.settings.undo = None;
                        self.settings.changed = None;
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
                    let newer = self.service.as_ref().is_some_and(|c| c.newer());
                    self.set_settings_notice(if newer {
                        UI.settings_newer()
                    } else {
                        UI.settings_defaulted()
                    });
                } else {
                    self.set_settings_notice(notice);
                }
                self.save_setup();
            }
            Outcome::Failed(Kind::Set) => {
                self.retry_setup();
                self.unsaved = true;
                self.set_settings_notice(UI.settings_not_saved());
                // A timed-out SET may still have committed: resync from the service.
                if let Some(client) = self.service.as_mut() {
                    self.service_out = client.get(self.service_now);
                }
            }
            Outcome::Failed(Kind::Get) => {
                self.retry_setup();
                // Without a record `settings_tick` reads again, and that answer saves.
                if self
                    .service
                    .as_ref()
                    .is_some_and(settings::Client::has_record)
                {
                    self.save_setup();
                }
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
    pub(super) fn set_settings_notice(&mut self, text: &str) -> bool {
        // The lockout countdown owns the notice while it runs, and the user must be able
        // to read that a change may be lost before the session stops. Before a sign-in
        // the notice is the only answer to a stop. It also says why there is no list of
        // accounts: the settings are on the same drive and fail for the same reason.
        if !self.countdown
            && self.gap == Gap::None
            && self.notice.as_str() != UI.storage_unconfirmed()
            && !(self.stops_here() && self.stop_notice())
            && !(self.page == Page::Users && self.listing == Listing::Unread)
            // Nobody asked for the save that follows a new profile.
            && !(text.is_empty() && self.notice.as_str() == UI.profile_created())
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
    pub(super) fn change_setting(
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
    /// The correction of the clock or the keyboard layout. These describe the computer, so
    /// Undo does not bring them back, and no longer offers the change before them.
    pub(super) fn change_alone(&mut self, choice: Choice) {
        if self.service.is_none() {
            self.settings.undo = None;
            self.settings.changed = None;
        }
        let now = self.service_now;
        let frame = match (&choice, self.service.as_mut()) {
            (Choice::Correct(correction), Some(client)) => client.correct(now, *correction),
            (Choice::Keys(keys), Some(client)) => client.choose_keyboard(now, *keys),
            (Choice::Correct(correction), None) => {
                self.settings.correction = *correction;
                self.set_clock(self.unix);
                self.set_settings_notice("");
                return;
            }
            (Choice::Keys(keys), None) => {
                self.setup.keys.start = Some(*keys);
                self.setup.keys.chosen = Some(*keys);
                self.name_layout();
                self.set_settings_notice("");
                return;
            }
            _ => None,
        };
        if frame.is_none() {
            return self.decline_change();
        }
        self.service_out = frame;
        self.declined = false;
        if let Choice::Keys(keys) = choice {
            self.setup.keys.saving = Some(keys);
        }
        self.wanted = Some(choice);
    }
    /// Every text is read again for the next frame.
    pub(super) fn show_region(&mut self, region: settings::Region) {
        self.settings.region = region;
        self.set_clock(self.unix);
        let same = !labels::set_language(region.language.code());
        self.settings.name_zone();
        if same {
            return;
        }
        // These lines were put together from words of the previous language.
        self.date = [b'-'; 10];
        self.set_clock(self.unix);
        self.name_layout();
        self.network_detail.clear();
        let network = core::mem::take(&mut self.network);
        self.set_network_status(network);
        if self.quantum.is_some() {
            self.tell_quantum(self.job);
        }
    }
    pub(super) fn decline_change(&mut self) {
        self.declined = true;
        self.unsaved = true;
        self.set_settings_notice(UI.settings_not_saved());
    }

    pub(super) fn restore_settings(&mut self) {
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
    pub(super) fn usual(current: Record) -> Record {
        settings::Region::of(current).put(proto::defaults())
    }
    /// Shows what a reset would change, with the focus where it was or on the first
    /// setting. False, and back to the page, when nothing differs.
    pub(super) fn propose_reset(&mut self, current: Record) -> bool {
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
    pub(super) fn close_reset(&mut self) {
        self.settings.reset = None;
        self.settings.show_start();
        self.focus = self
            .settings
            .control_focus(SettingTarget::Reset, self.settings_view())
            .unwrap_or(0);
    }
    pub(super) fn apply_reset(&mut self) {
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
    pub(super) fn undo_change(&mut self) {
        let current = self.service.as_ref().and_then(settings::Client::stored);
        if let (Some(current), Some(before)) = (current, self.settings.changed) {
            self.store_record(current, before, Some(current), true);
        }
    }
    pub(super) fn store_record(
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
    pub(super) fn settings_view(&self) -> settings::View<'_> {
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
    pub(super) fn change_timers(&mut self, timers: settings::Timers) {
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
    pub(super) fn open_quick(&mut self) {
        self.open(Page::Settings);
        self.settings.select(0);
        self.settings.quick_action(SettingTarget::Quick);
        self.focus = self
            .settings
            .control_focus(SettingTarget::EditPins, self.settings_view())
            .unwrap_or(0);
    }
    pub(super) fn activate_setting(&mut self, action: u8) -> Command {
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
            SettingTarget::TimeZone => self.ask_from_settings(Page::Place),
            SettingTarget::SetClock => self.ask_from_settings(Page::Time),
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
            SettingTarget::Keyboard => self.ask_from_settings(Page::Keyboard),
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
    /// Keep the view of Settings where it is while an event changes the focus.
    pub(super) fn settle_settings(&mut self, width: u32, height: u32, scale: u32) {
        let panel = self.panel(width, height, scale);
        let mut settings = self.settings;
        settings.settle(panel, scale, self.settings_view());
        self.settings = settings;
    }
    pub(super) fn turn_settings(&mut self, forward: bool, width: u32, height: u32, scale: u32) {
        let panel = self.panel(width, height, scale);
        let mut settings = self.settings;
        self.focus = settings.turn(forward, panel, scale, self.settings_view());
        self.settings = settings;
    }
}

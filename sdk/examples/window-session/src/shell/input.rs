//! Keys, pointer and the text fields they edit.
use super::*;

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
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
        if key.action != KeyAction::Release
            && matches!(
                key.key,
                PhysicalKey::Enter
                    | PhysicalKey::KeypadEnter
                    | PhysicalKey::Tab
                    | PhysicalKey::Up
                    | PhysicalKey::Down
                    | PhysicalKey::Left
                    | PhysicalKey::Right
                    | PhysicalKey::Home
                    | PhysicalKey::End
                    | PhysicalKey::Delete
            )
            && self.finish_accent()
            && matches!(key.key, PhysicalKey::Enter | PhysicalKey::KeypadEnter)
        {
            // An attempt without that sign would count as a wrong password.
            return Effect::take(true, Command::None);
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
    pub(super) fn key_event(
        &mut self,
        key: KeyboardEvent,
        width: u32,
        height: u32,
        scale: u32,
    ) -> Effect {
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
            !self.entry_page() && self.page != Page::Unlocking && !self.first_use(self.page);
        if session_open && key.modifiers.super_key() && key.key == PhysicalKey::L {
            self.super_chord = true;
            self.lock();
            return Effect::take(true, Command::None);
        }
        #[cfg(any(test, feature = "document-apps"))]
        if self.page == Page::AppQuestion {
            return self.app_question_key(key);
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
                // With the pages of sign-in in another process there is no page to go back to:
                // the apps are ended by their own limits, and Ctrl+Alt+Delete locks.
                Page::Unlocking if cfg!(feature = "console") => {}
                Page::Unlocking => self.lock(),
                Page::Search
                | Page::Settings
                | Page::Session
                | Page::Capability
                | Page::Launcher => self.open(Page::Desktop),
                Page::Question => self.answer_question(false),
                _ if self.asked_by_settings() => self.return_to_settings(),
                // Escape cancels onboarding like its Annuleren row.
                Page::Keyboard if self.asks_keys() => self.back(),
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
        let field = self.field_action(self.focus);
        let place = self.typing.place(key.key);
        // Right Alt is AltGr for a key that has a sign there. Outside a field Space presses the
        // row with the focus, and a chord may not do that.
        let types = self
            .key_layout(!self.edits_query() && self.page != Page::Launcher)
            .text(&mut None, place, key.modifiers, &mut [0; 6])
            .is_some()
            && (field.is_some() || key.key != PhysicalKey::Space || !key.modifiers.alt());
        let shortcut =
            !types && (key.modifiers.control() || key.modifiers.alt() || key.modifiers.super_key());
        // An unhandled chord must neither edit a query nor confirm a proposal.
        if shortcut && matches!(self.page, Page::Search | Page::Settings) {
            return Effect::take(false, Command::None);
        }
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
                24..=26 | GROUP..=GROUP_END | setup::FIELD => Some(16),
                action => Some(action),
            });
            let command = action.map_or(Command::None, |action| self.activate(action));
            return Effect::take(true, command);
        }
        if self.page == Page::Keyboard && types && key.key != PhysicalKey::Space {
            let mut out = [0; 6];
            let layout = self.key_layout(true);
            let text = layout.text(&mut None, place, key.modifiers, &mut out);
            if let Some(letter) = text.and_then(|text| text.chars().next()) {
                self.jump_keys(letter);
            }
            return Effect::take(true, Command::None);
        }
        // Preserve the first printable key when moving from Menu to Search.
        // Space already activates the selected row. A held Super+A must not type.
        if self.page == Page::Launcher && key.action == KeyAction::Press && types {
            self.open(Page::Search);
        }
        if key.key == PhysicalKey::Backspace && self.accent.take().is_some() {
            return Effect::take(true, Command::None);
        }
        let mut out = [0; 6];
        if self.edits_query() {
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
                    let layout = self.key_layout(false);
                    let text = layout.text(&mut self.accent, place, key.modifiers, &mut out);
                    if self.accent.is_some() {
                        // As for a letter: the next key is for the field, not for a result.
                        self.place_query_caret(self.caret);
                    }
                    for ch in text.unwrap_or_default().chars() {
                        self.edit_query(Key::Text(ch.to_lowercase().next().unwrap_or(ch)));
                    }
                }
            }
            return Effect::take(true, Command::None);
        }
        if let Some(action) = field {
            if shortcut || !self.enabled(self.focus) {
                return Effect::take(false, Command::None);
            }
            // The field to try the keys shows what they say, also in Greek.
            let layout = self.key_layout(self.page != Page::TryKeys);
            if key.key == PhysicalKey::Backspace {
                self.edit_field(action, true, None);
            } else if let Some(text) = layout.text(&mut self.accent, place, key.modifiers, &mut out)
            {
                self.type_text(action, text);
            }
            return Effect::take(true, Command::None);
        }
        // No personal credential is collected before a real provider exists.
        Effect::take(false, Command::None)
    }
    fn edits_query(&self) -> bool {
        self.page == Page::Search || self.page == Page::Settings && self.focus == 0
    }
    /// The sign of an accent after which no letter comes, before the field is left. A
    /// search goes on without it, so the results stay as they are. True when the field
    /// cannot hold the sign.
    fn finish_accent(&mut self) -> bool {
        if self.edits_query() {
            self.accent = None;
        }
        let latin = self.page != Page::TryKeys;
        let Some(sign) = self.key_layout(latin).finish(&mut self.accent) else {
            return false;
        };
        self.field_action(self.focus)
            .is_some_and(|action| !self.type_text(action, sign.encode_utf8(&mut [0; 4])))
    }
    /// All of the text of one key or nothing: half of it would be a wrong password.
    /// False when it was nothing.
    fn type_text(&mut self, action: u8, text: &str) -> bool {
        if self.page == Page::TryKeys {
            self.try_text(text);
            return true;
        }
        let room = match action {
            23 => MAX_PASSWORD_BYTES - self.flow.password_len(),
            24 => self.name.room(),
            // The fields of a new password hold one byte too many, so a longer entry is refused.
            _ => text.len(),
        };
        let fits = text.is_ascii() && (text.len() == 1 || text.len() <= room);
        if self.page == Page::Place && action == setup::FIELD && !text.is_ascii() {
            // The search of a place does not look at accents.
            for letter in crate::places::plain(text).filter(char::is_ascii) {
                self.edit_field(action, false, Some(letter as u8));
            }
            return true;
        }
        if fits {
            for byte in text.bytes() {
                self.edit_field(action, false, Some(byte));
            }
        } else {
            self.tell_gap(Gap::NotTyped);
        }
        fits
    }
    /// The groups read as one field: a full group leads to the next one, and
    /// Backspace in an empty group to the end of the one before.
    pub(super) fn edit_copy(&mut self, backspace: bool, byte: Option<u8>) {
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
        self.gap = Gap::None;
        self.notice.clear();
    }
    /// One edit of a field other than the search field, from the physical
    /// keyboard or from the board on the screen.
    pub(super) fn edit_field(&mut self, action: u8, backspace: bool, byte: Option<u8>) {
        let mut accepted = backspace || byte.is_some();
        match action {
            // No credential is collected unless the broker accepts one.
            // Only basic Latin: the private letters that show it (`body_for`) have no other. Before
            // a password may hold another character, `emergency.rs` in ui/graphics must have it.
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
            setup::FIELD => self.type_setup(backspace, byte),
            25 | 26 if !self.enabled(self.focus) => return,
            25 => self.secret.edit(backspace, byte),
            26 => self.confirm.edit(backspace, byte),
            GROUP..=GROUP_END if self.enabled(self.focus) => {
                return self.edit_copy(backspace, byte);
            }
            _ => accepted = false,
        }
        // Typing ends a refusal, so the same refusal is announced again.
        // More text does not bring back what is missing, so only Backspace ends that notice.
        if accepted && backspace {
            self.gap = Gap::None;
        }
        if accepted && !self.countdown && self.gap == Gap::None {
            self.notice.clear();
        }
        self.answer_setup();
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
        #[cfg(any(test, feature = "document-apps"))]
        if let Some(effect) =
            self.app_question_pointer(position, held, down, (width, height, scale))
        {
            return effect;
        }
        if down {
            if self.finish_accent() {
                return Effect::take(true, Command::None);
            }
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
            // The second half of a double click must not reach the page that the first opened.
            if (matches!(self.page, Page::Session | Page::Settings | Page::TryKeys)
                || matches!(self.page, Page::Keyboard | Page::Auth | Page::RecoveryCopy)
                || self.asked_by_settings())
                && (self.pressed_at).is_some_and(|t| self.now_ms.saturating_sub(t) < 500)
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
                || (self.asked_by_settings()
                    || matches!(
                        self.page,
                        Page::Launcher | Page::Search | Page::Settings | Page::Session
                    ))
                    && !self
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
    /// Whether the focus is on a control that is not there for the person now.
    pub(super) fn passes(&self, width: u32, height: u32, scale: u32) -> bool {
        self.page == Page::Settings
            && self
                .controls(width, height, scale)
                .get(self.focus)
                .and_then(|control| SettingTarget::from_action(control.as_ref()?.action))
                .is_some_and(|target| self.settings.skips(target))
    }
    pub fn cancel_pointer(&mut self) {
        #[cfg(any(test, feature = "document-apps"))]
        self.app_window.point(None, false);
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
    pub(super) fn desktop_action_pressed(&self) -> bool {
        self.page == Page::Desktop
            && matches!(
                self.pressed,
                Some(
                    RESTORE_WINDOWS
                        | super::OPEN_WINDOWS
                        | super::OPEN_NOTIFICATIONS
                        | desktop::FIND
                        | desktop::FILES
                        | desktop::MENU
                        | desktop::SETTINGS
                        | desktop::NOW..
                )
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
    pub(super) fn type_key(&mut self, key: Key) -> Command {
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
                    if setup_field_page(self.page)
                        && self.field(self.focus).is_some()
                        && self.enabled(self.focus)
                    {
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

    pub(super) fn query_hit(&self, bounds: Rect, x: i32, scale: u32) -> usize {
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
            let (text, cursor) =
                visible_input(self.query(), self.caret, |text| font.measure(text), room);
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

    pub(super) fn next_query_boundary(&self) -> usize {
        self.caret
            + self.query()[self.caret..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }

    // Returning to the field must not leave Enter armed on Apply.
    pub(super) fn place_query_caret(&mut self, at: usize) {
        self.caret = at;
        self.focus = 0;
        self.reviewing_blank = None;
    }

    pub(super) fn edit_query(&mut self, key: Key) {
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
}

//! Everything before a session: accounts, signing in, a new profile, the recovery key and a forgotten password.
use super::*;

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    #[cfg(test)]
    pub(crate) fn created_profile_for_test(&mut self, id: AccountId) {
        self.just_created = Some(id);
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
    pub(super) fn password_available(&self) -> bool {
        #[cfg(test)]
        if self.form_in_test {
            return self.local_account().is_some();
        }
        self.local_account()
            .is_some_and(|id| self.broker.method_available(id, AuthMethod::Password))
    }
    /// The password form for an account that the service can check.
    pub(super) fn sign_in_form(&self) -> bool {
        self.page == Page::Auth
            && !self.broker.recovery_copy()
            && self.reset == Reset::Off
            && self.forgot == Forgot::No
            && self.password_available()
    }
    /// The way out for a person who forgot the password, below the form.
    pub(super) fn offers_recovery(&self) -> bool {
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
    pub(super) fn leave_forgot(&mut self) {
        if !matches!(self.forgot, Forgot::Asking | Forgot::Asked) {
            self.open(Page::Auth);
        }
    }
    pub(super) fn ask_recovery(&mut self) {
        if matches!(self.forgot, Forgot::Explained | Forgot::Failed) {
            self.forgot = match self.broker.ask_recovery() {
                Ok(()) => Forgot::Asking,
                Err(_) => Forgot::Failed,
            };
        }
    }
    /// Index of the button for another keyboard layout.
    pub(super) fn keys_row(&self) -> usize {
        FORGOT_ROW + usize::from(self.offers_recovery())
    }
    /// Index of the button that sends the password.
    pub(super) fn submit_index(&self) -> usize {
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
    pub(super) fn reason(&self) -> &'static str {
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
    /// How much closer the buttons are to the long text of this page when it is
    /// large: most languages need one line more than English, with a notice below.
    pub(super) fn long_text_up(&self) -> u32 {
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
    pub(super) fn show_recovery_start(&mut self) -> bool {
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
    pub(super) fn stop_notice(&self) -> bool {
        let text = self.notice.as_str();
        // On the desktop the reasons to stay on end with this warning.
        text.ends_with(UI.storage_unconfirmed())
            || [
                UI.storage_busy(),
                UI.ins_stopping(),
                UI.app_stop_timeout(),
                UI.app_stop_locked(),
            ]
            .contains(&text)
    }
    pub(super) fn secret_len(&self, action: u8) -> usize {
        match action {
            23 => self.flow.password_len(),
            25 => self.secret.len,
            26 => self.confirm.len,
            _ => 0,
        }
    }
    pub(super) fn profiles(&self) -> impl Iterator<Item = &Profile> {
        self.accounts.iter().flatten()
    }
    pub(super) fn account_name(&self) -> &str {
        self.profiles()
            .find(|p| Some(p.id) == self.local_account())
            .map_or(UI.local_profile(), |p| p.name.as_str())
    }
    /// What was typed on another keyboard layout is not what the keys say now.
    pub(super) fn clear_secrets(&mut self) {
        self.accent = None;
        let gone = match self.page {
            // Chosen, but not in use yet: the person types it again.
            Page::Storage | Page::Summary if self.recovery == Recovery::None => {
                self.open(Page::Password);
                true
            }
            Page::Password | Page::RecoveryCopy if !self.enabled(0) => false,
            Page::Password => {
                let typed = self.secret.len + self.confirm.len > 0;
                self.secret.clear();
                self.confirm.clear();
                self.focus = 0;
                typed
            }
            Page::RecoveryCopy => {
                let typed = self.recovery_copy.iter().any(|group| group.len > 0);
                self.recovery_copy.iter_mut().for_each(TextBuf::clear);
                self.focus = 0;
                typed
            }
            Page::Auth if self.sign_in_form() && self.enabled(0) => {
                let typed = self.flow.password_len() > 0;
                self.flow.clear_password();
                self.focus = 0;
                typed
            }
            _ => false,
        };
        if gone {
            self.tell_gap(Gap::Cleared);
        }
    }
    /// During a wait the countdown has the line, and `say_ready` tells it after that.
    pub(super) fn tell_gap(&mut self, gap: Gap) {
        self.gap = gap;
        if !self.countdown {
            self.say_ready();
        }
    }
    fn say_ready(&mut self) {
        self.notice.set(match self.gap {
            Gap::None => UI.sign_in_ready(),
            Gap::NotTyped => UI.keyboard_not_ascii(),
            Gap::Cleared => UI.keyboard_cleared(),
        });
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
        #[cfg(any(test, feature = "document-apps"))]
        self.app_window.withdraw(self.service_now);
        self.broker.lock();
        let _ = self.flow.lock();
        self.open(Page::Lock);
    }
    /// TEST until the sign-in service opens the session: the guest signed in at the process
    /// that asks for secrets (#1717), so this desktop begins without a page of its own.
    /// With a real sign-in the kernel says who signed in, never this program.
    #[cfg(all(any(test, feature = "console"), not(feature = "sign-in")))]
    pub(crate) fn signed_in_elsewhere(&mut self) {
        self.lock();
        let chosen = self.flow.select_account(Account::VmGuest);
        if chosen.and_then(|()| self.flow.begin_guest()).is_ok() {
            self.open(Page::Unlocking);
        }
    }
    /// Leaves the account. A request that still runs, or an open session, is
    /// also closed at the service.
    pub(super) fn withdraw(&mut self) {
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
            if self.local_account() != self.last_open {
                self.desktop_mode = if self.just_created == self.local_account() {
                    desktop::EMPTY
                } else {
                    self.just_created = None;
                    desktop::NOW
                };
                self.documents_withdrawn = true;
            }
            // Restore Files alone when leaving the initial desktop.
            if self.last_open.is_none() && !self.hidden[0] && self.run[..2] == [Run::Running; 2] {
                self.hidden[1] = true;
            }
        } else if !self.broker.guest_allowed() || self.flow.activate_guest().is_err() {
            self.open(Page::Lock);
            return false;
        }
        self.leave_behind();
        #[cfg(any(test, feature = "document-apps"))]
        if self.local_account() != self.last_open {
            self.app_window.person_changed(self.service_now);
        }
        self.last_open = self.local_account().or(self.last_open);
        self.open(Page::Desktop);
        if self.local_account().is_some() {
            self.save_keys();
        }
        true
    }
    /// At the first desktop, the other apps lie behind Files, where nobody sees them or
    /// opened them.
    pub(super) fn leave_behind(&mut self) {
        let first = !core::mem::replace(&mut self.started, true) && !self.hidden[0];
        if first && (self.local_account().is_some() || TRY) {
            for index in 1..self.app_count {
                let behind = index >= 2 && self.run[index] == Run::Running;
                self.hidden[index] |= behind;
                self.unopened[index] = self.hidden[index] && !self.closed[index];
            }
            if self.local_account().is_some() && self.run[0] == Run::Running && !self.asks {
                self.toggle_desktop();
            }
        }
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
            if self.first_use(self.page) {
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
        if self.reset == Reset::Key && !self.asks_keys() {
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
    pub(super) fn submit(&mut self) {
        self.revealed = false;
        self.gap = Gap::None;
        match self.flow.submit_at(&mut self.broker, self.now_ms) {
            Ok(_) => self.notice.set(UI.checking()),
            Err(error) => self.show_failure(error),
        }
    }
    pub(super) fn show_failure(&mut self, error: FlowError) {
        self.accent = None;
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
    pub(super) fn say_retry(&mut self, until: u64) {
        let seconds = until.saturating_sub(self.now_ms).div_ceil(1000);
        self.notice.clear();
        let _ = write!(
            self.notice,
            "{}{seconds}{}",
            UI.retry_prefix(),
            UI.retry_suffix()
        );
    }
    pub(super) fn refresh_countdown(&mut self) {
        self.notice.clear();
        match self.flow.retry_policy() {
            Some(policy) => self.say_retry(policy.retry_at_ms()),
            None => {
                self.countdown = false;
                if self.page == Page::Auth {
                    self.say_ready();
                }
            }
        }
    }
    pub(super) fn next(&mut self) {
        self.gap = Gap::None;
        match self.page {
            Page::Welcome => self.open(Page::Language),
            Page::Language => self.after_language(),
            Page::Place | Page::Time => self.focus_answers(),
            Page::Check => self.open(Page::Keyboard),
            Page::Keyboard => self.keep_keys(),
            Page::TryKeys if self.asked_by_settings() => self.store_keys(),
            Page::TryKeys => self.open(Page::ProfileName),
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
    pub(super) fn back(&mut self) {
        if self.asked_by_settings() && self.page != Page::TryKeys {
            return self.return_to_settings();
        }
        if self.reset != Reset::Off && !self.asks_keys() {
            if self.reset == Reset::Password {
                self.enrolment.abandon();
                self.reset_again("");
            }
            return;
        }
        let page = match self.page {
            Page::Language => Page::Welcome,
            Page::Place => Page::Language,
            Page::Check => Page::Place,
            Page::Time => Page::Check,
            Page::Keyboard if self.asks_keys() => Page::Auth,
            Page::Keyboard => Page::Check,
            Page::TryKeys => Page::Keyboard,
            Page::ProfileName => Page::TryKeys,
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
    pub(super) fn say_saving(&mut self) {
        self.say_waiting(SAVE_MS.saturating_sub(self.recovery_until.saturating_sub(self.now_ms)));
    }
    pub(super) fn say_waiting(&mut self, waited: u64) {
        self.notice.set(if waited < 1_000 {
            UI.checking()
        } else if waited < SLOW_SAVE_MS {
            UI.fs_saving()
        } else {
            UI.setup_slow()
        });
    }
    /// Nothing is stored before the person has copied the recovery key.
    pub(super) fn create(&mut self) {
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
    pub(super) fn typed_key(&mut self) -> Option<TextBuf<{ GROUPS * 4 }>> {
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
    pub(super) fn send_key(&mut self) {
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
    pub(super) fn send_new_password(&mut self) {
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
    pub(super) fn reset_again(&mut self, notice: &str) {
        self.accent = None;
        self.reset = Reset::Key;
        if self.page != Page::RecoveryCopy {
            self.open(Page::RecoveryCopy);
        }
        self.notice.set(notice);
    }
    pub(super) fn reset_refused(
        &mut self,
        failure: EnrolFailure,
        retry: Option<crate::session::RetryPolicy>,
    ) {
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
    pub(super) fn count_reset(&mut self) {
        let Some((until, counts)) = self.reset_wait else {
            return;
        };
        if self.now_ms >= until {
            self.reset_wait = None;
            if self.now_ms >= counts {
                self.say_ready();
            }
        } else if self.now_ms >= counts {
            self.say_retry(until);
        }
    }
    pub(super) fn send_copy(&mut self) {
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
    pub(super) fn offers_more_time(&self) -> bool {
        self.recovery == Recovery::Shown
            && self.extensions < 10
            && self.now_ms < self.copy_until
            && self.copy_until - self.now_ms <= 60_000
    }

    pub(super) fn extend_copy(&mut self) {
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

    pub(super) fn wrong_group(&mut self, index: usize) {
        self.accent = None;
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
                self.just_created = selected.then_some(id);
                self.setup.stage = setup::Stage::Saving;
                self.open(if selected { Page::Auth } else { Page::Users });
                self.notice.set(UI.profile_created());
                self.save_setup();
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
    pub(super) fn enrolment_failed(&mut self, failure: EnrolFailure) -> bool {
        let saving = self.recovery == Recovery::Checking;
        // This also erases the password that was not sent.
        if recovery(self.page) || self.page == Page::Summary {
            self.open(Page::Users);
        }
        // A save without an answer can still land: the list that is read now decides.
        let unknown = saving
            && self.listing != Listing::Read
            && !matches!(
                failure,
                EnrolFailure::Unavailable
                    | EnrolFailure::TrialStart
                    | EnrolFailure::RestartFirst
                    | EnrolFailure::NoChip
                    | EnrolFailure::ChipSilent
                    | EnrolFailure::StartChanged
                    | EnrolFailure::ChipLocked(_)
            );
        if !unknown {
            // First: it can bring back the language of the notice.
            self.settle_setup(false);
        }
        let mut told = TextBuf::new();
        self.notice.set(match failure {
            _ if unknown => UI.setup_unknown(),
            EnrolFailure::Unavailable => UI.setup_unavailable(),
            // The service has these reasons only before it saves.
            EnrolFailure::TrialStart => UI.setup_after_restart(),
            EnrolFailure::RestartFirst => UI.setup_restart_first(),
            EnrolFailure::NoChip => UI.sign_in_chip_removed(),
            EnrolFailure::ChipSilent => UI.sign_in_no_chip(),
            EnrolFailure::StartChanged => UI.sign_in_start_changed(),
            EnrolFailure::ChipLocked(minutes) => chip_locked(minutes, &mut told),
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
    pub(super) fn user_rows(&self) -> usize {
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
    pub(super) fn users_back_y(&self) -> i32 {
        // Leave an extra gap before Back when fewer than three profiles are present.
        (128 + 56 * self.user_rows() as i32).min(336)
    }
    /// The service said that none exists. Not read is not none.
    pub(super) fn no_account(&self) -> bool {
        self.listing == Listing::Read && self.accounts.iter().all(Option::is_none)
    }
    /// Asks the service who has an account here.
    pub(super) fn read_accounts(&mut self, first_use: bool) {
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
    pub(super) fn accounts_unread(&mut self) {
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
                Unread::LittleMemory => UI.little_memory(),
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
        // First: the choices can bring back the language of the notice.
        let unknown = self.notice.as_str() == UI.setup_unknown();
        let checking = self.notice.as_str() == UI.checking();
        if self.page == Page::Users && (unknown || checking) {
            self.notice.clear();
        }
        // This can say that the choices are not saved.
        self.settle_setup(!list.is_empty());
        if self.page == Page::Users && unknown && list.is_empty() {
            // The disk was read, so now it is known.
            self.notice.set(UI.setup_failed());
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
        self.entry_page() || self.asks_keys() || self.reset != Reset::Off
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
        self.entry_page() || self.asks_keys() || self.page == Page::Unlocking
    }
}

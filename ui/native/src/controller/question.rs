//! The part of Files in a question of the system: which document may an app have
//! (ADR-APP-QUESTIONS-20261224)? Files acts only on messages of init. It names one
//! document, gives the right on the chosen one, or lets the person choose in its list.
use super::*;
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use volume_core::question::{Kind, Message, BACK, CHANGED, GIVEN, OTHER, REFUSED};

/// The list while the person looks for something else.
pub(super) struct Choosing {
    request: Message,
    /// Chosen in the list, and not given yet.
    row: Option<(u64, u64)>,
    now: u64,
    /// Since when nothing was pressed. `MAX`: the list was not on the screen yet.
    since: u64,
    /// The last press came after a second without one.
    quiet: bool,
}

pub(super) fn is_table(name: &[u8]) -> bool {
    name.len() > 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".csv")
}

impl<T: Transport> Controller<'_, T> {
    /// A request of init. Every request ends the one before it.
    #[inline(never)]
    pub fn question(&mut self, m: Message) {
        self.answer = None;
        self.stop_choosing();
        // Sheets is the only app here that can ask, and it opens tables.
        let able = self.sheets && m.app == 0;
        let mut answer = Message::new(Kind::Given, m.number);
        answer.app = m.app;
        match m.kind {
            Kind::Propose => {
                answer = Message::new(Kind::Proposed, m.number);
                if able {
                    let _ = self.document.last_changed(&mut |row| {
                        let name = &row.name[..row.name_length];
                        let table = is_table(name);
                        if table {
                            (answer.object, answer.revision) = (row.object, row.revision);
                            answer = answer.named(name);
                        }
                        !table
                    });
                }
            }
            Kind::Give if m.value == OTHER => {
                // What is open here stays when it has changes or is being saved.
                let free = able
                    && self.asking.is_none()
                    && !self.library_change_pending()
                    && self.put_away().is_ok();
                if free {
                    self.choosing = Some(Choosing {
                        request: m,
                        row: None,
                        now: 0,
                        since: u64::MAX,
                        quiet: false,
                    });
                    self.end_press();
                    self.dismiss_document_menu();
                    self.forget_comparison();
                    if self.activate(Focus::Documents).is_ok() {
                        return;
                    }
                    self.choosing = None;
                }
                answer.value = REFUSED;
            }
            Kind::Give => {
                self.answer = Some(self.give(m, able));
                return;
            }
            _ => return,
        }
        self.answer = Some(answer);
    }
    /// Ask the volume service for the right on the document of `m`.
    fn give(&mut self, m: Message, able: bool) -> Message {
        let mut answer = Message {
            app: m.app,
            value: REFUSED,
            ..Message::new(Kind::Given, m.number)
        };
        if able && (self.editable || !m.save) {
            match self
                .document
                .open_in_app(m.app.into(), m.object, m.revision, m.save)
            {
                Ok(()) => {
                    answer = Message {
                        kind: Kind::Given,
                        value: GIVEN,
                        ..m
                    }
                }
                Err(
                    StorageError::Conflict
                    | StorageError::NotFound { .. }
                    | StorageError::Service(volume_core::Status::NotFound),
                ) => {
                    answer.value = CHANGED;
                }
                Err(_) => {}
            }
        }
        answer
    }
    /// A failed send needs another turn even without new input.
    pub fn answer_pending(&self) -> bool {
        self.answer.is_some()
    }
    /// The answer for init, once per attempt. A list that the person left is "back".
    pub fn take_answer(&mut self) -> Option<Message> {
        if !matches!(self.screen, Screen::Material | Screen::Filter) {
            self.leave_choice();
        }
        self.answer.take()
    }
    /// Whether init got `answer`. Without it no app would use the right.
    pub fn answered(&mut self, answer: Message, sent: bool) {
        if answer.value != GIVEN || answer.kind != Kind::Given {
            if !sent {
                self.answer = Some(answer);
            }
            return;
        }
        let (object, revision) = (answer.object, answer.revision);
        if !sent {
            // End the grant once. Only a refusal may outlive that cleanup.
            self.answer = Some(Message {
                app: answer.app,
                value: REFUSED,
                ..Message::new(Kind::Given, answer.number)
            });
            let ended = self
                .document
                .end_in_app(answer.app.into(), object, revision);
            if let Err(error) = ended {
                self.storage_failed(error);
            }
            return;
        }
        self.gave(object, answer.save);
        self.given = (answer.number, object);
        // Not two editors of one file. Changes in it would have refused the right.
        if self.document.draft().is_some_and(|d| d.object == object) && self.put_away().is_ok() {
            let _ = self.request_back();
        }
    }
    /// Init ended this question. When it came after the answer, it also ended the right, and
    /// a new storage service gets no request for it.
    pub fn question_stopped(&mut self, number: u32) {
        let (given, object) = self.given;
        if number != 0 && given == number {
            self.in_sheets = self.in_sheets.filter(|(open, _)| *open != object);
            self.offered = self.offered.filter(|(open, _)| *open != object);
        }
    }
    pub fn is_choosing(&self) -> bool {
        self.choosing.is_some()
    }
    /// The time of the next events.
    pub fn question_time(&mut self, now: u64) {
        if let Some(c) = &mut self.choosing {
            c.now = now;
        }
    }
    /// The whole list is on the screen.
    pub fn question_shown(&mut self, now: u64) {
        if let Some(c) = self.choosing.as_mut().filter(|c| c.since == u64::MAX) {
            c.since = now;
        }
    }
    /// A key or a button went down, or a key repeats.
    pub(super) fn question_press(&mut self, repeat: bool) {
        if let Some(c) = self.choosing.as_mut().filter(|c| c.since != u64::MAX) {
            c.quiet = !repeat && c.now.saturating_sub(c.since) >= MONOTONIC_HZ;
            c.since = c.now;
        }
    }
    /// The rows are read again: a choice among the old ones is over, and only what the app
    /// can open stays.
    pub(super) fn question_rows(&mut self) {
        let Some(c) = &mut self.choosing else {
            return;
        };
        c.row = None;
        let mut kept = 0;
        for at in 0..self.object_count {
            let row = self.objects[at];
            if self.workspace.filter != ListFilter::Projects
                && is_table(&row.name[..row.name_length])
            {
                self.objects[kept] = row;
                kept += 1;
            }
        }
        self.objects[kept..].fill(ListEntry::EMPTY);
        self.object_count = kept;
    }
    /// A row or one of its buttons. The first time chooses it; the button, or the same row
    /// again, gives it.
    pub(super) fn choose_row(&mut self, row: &ListEntry, button: bool) -> Result<(), Error> {
        if let Some(c) = &mut self.choosing {
            let this = Some((row.object, row.revision));
            if !(button || c.row == this) {
                c.row = this;
            } else if c.quiet {
                let m = Message {
                    object: row.object,
                    revision: row.revision,
                    ..c.request
                };
                self.answer = Some(self.give(m, true));
                self.stop_choosing();
            }
        }
        self.invalidate()
    }
    /// Escape, or another page than the list.
    pub(super) fn leave_choice(&mut self) {
        let Some(c) = &self.choosing else {
            return;
        };
        self.answer = Some(Message {
            app: c.request.app,
            value: BACK,
            ..Message::new(Kind::Given, c.request.number)
        });
        self.stop_choosing();
    }
    fn stop_choosing(&mut self) {
        if self.choosing.take().is_some() && self.screen == Screen::Material {
            let _ = self.refresh();
        }
    }
}

//! The one file that Files opened here: loading, saving and closing it. The
//! cells live in [`Editor`]; [`DocumentSession`] holds the bytes as they were
//! read or last sent. Every refusal keeps the cells.
use crate::{
    editor::{Editor, FormulaGap, Refusal, TargetChange, NATIVE_LIMITS},
    render::Look,
    review::{Again, Review},
    Error as TableError, Table,
};
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::{
    volume::{Buffers, DocumentSession, Error, ListEntry, SaveProgress, VolumeSession},
    EditMode,
};
use nieuw_os_graphics::text::labels::{set_language, UI};
use ui_core::{find, KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::Status;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The built-in table of the test profile. No file belongs to it.
    Sample,
    Empty,
    Open,
}

/// What the title says about the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    ReadOnly,
    Unsaved,
    Saving,
    Saved,
    /// The right ended, or the file is not the one that was granted.
    Reopen,
    Conflict,
    /// The last save may or may not be stored.
    Uncertain,
    NotText,
    /// Healthy text, but rows or quotes that are no CSV table.
    NoTable,
    TooLarge,
    /// The volume cannot vouch for the stored bytes.
    Damaged,
    Failed(Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Find,
    Target,
    Close,
    Conflict,
    /// No question, but the same panel: what can be done with the selected cell.
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NextMatch,
    Pin,
    Unpin,
    PinsFull,
    Target,
    NextTarget,
    UseTarget,
    Save,
    /// The system asks the person for a document.
    Open,
    /// Changes nothing.
    Keep,
    Discard,
    /// Use the newer version, or what is chosen of it.
    ReadNew,
    /// The own table becomes the newest version.
    SaveMine,
    /// Not a button: the list of what differs.
    Changes,
    /// Not a button: the words about a file that changed again.
    Again,
    Menu,
    InsertRow,
    InsertColumn,
    DeleteRow,
    DeleteColumn,
    Undo,
    Redo,
}

pub const PIN_LIMIT: usize = 3;
const MENU_LEN: usize = 8;
/// In characters.
const QUERY_LIMIT: usize = 24;

/// Rank only the visible label. Capitals do not count, in any letter set.
fn match_rank(label: &str, query: &str) -> Option<u8> {
    if find::starts_with(label, query) {
        return Some(0);
    }
    let contains = |term: &str| find::contains(label, term);
    if contains(query) {
        return Some(1);
    }
    if !query.contains(' ') {
        return None;
    }
    query.split_ascii_whitespace().all(contains).then_some(2)
}

/// What is at a place of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Find,
    UseGap,
    LeaveGap,
    Action(Action),
    Pinned(Action),
    /// A line of the list of what differs.
    Change(usize),
    /// A cell, and the first row and column in view.
    Cell((usize, usize), (usize, usize)),
}

/// A right that Files gave.
#[derive(Clone, Copy)]
struct Given {
    object: u64,
    revision: u64,
    write: bool,
}

/// The table before or after the newer version replaced it.
struct Replaced {
    cells: Editor,
    before: bool,
    /// `Editor::recorded` of the table that is open: another change ends the way forward.
    recorded: u64,
}

#[derive(Default)]
struct Goal {
    refusal: Option<Refusal>,
    text: alloc::string::String,
    options: [Option<TargetChange>; 2],
}

pub struct Document<'a, T> {
    query: alloc::string::String,
    result: usize,
    pins: [Action; PIN_LIMIT],
    goal: Goal,
    cells: Editor,
    replaced: Option<Replaced>,
    review: Option<Review>,
    session: Option<DocumentSession<'a, T>>,
    /// Until the first `connect`.
    buffers: Option<Buffers<'a>>,
    app: usize,
    phase: Phase,
    /// The right on the open file.
    given: Option<Given>,
    /// The file that opens when the open one is stored.
    next: Option<Given>,
    /// Turns before retrying a read of an uncertain save under the renewed grant.
    retry_read: u8,
    write: bool,
    /// `Editor::edits` when the cells were equal to the draft of the session.
    sent: u64,
    notice: Option<Notice>,
    ask: Option<Ask>,
    focus: Action,
    /// Close when the running save is stored.
    closing: bool,
    wish: bool,
    look: Look,
    text_percent: u16,
    changes: u64,
}

fn read(bytes: &[u8]) -> Result<Editor, Notice> {
    let table = Table::import(bytes, NATIVE_LIMITS).map_err(|error| match error {
        TableError::InvalidUtf8 => Notice::NotText,
        TableError::InputLimit
        | TableError::TextLimit
        | TableError::FieldLimit
        | TableError::RowLimit
        | TableError::ColumnLimit
        | TableError::OutOfMemory => Notice::TooLarge,
        _ => Notice::NoTable,
    })?;
    Editor::document(table).map_err(|refusal| match refusal {
        Refusal::Table(TableError::OutOfMemory) => Notice::TooLarge,
        _ => Notice::NoTable,
    })
}

impl<'a, T: Transport> Document<'a, T> {
    /// Nothing is open. `app` is the number of this app in the volume service.
    pub fn new(app: usize, buffers: Buffers<'a>) -> Self {
        Self {
            query: alloc::string::String::new(),
            result: 0,
            pins: [Action::Keep; PIN_LIMIT],
            goal: Goal::default(),
            cells: read(b"").unwrap_or_else(|_| unreachable!("an empty table is valid")),
            replaced: None,
            review: None,
            session: None,
            buffers: Some(buffers),
            app,
            phase: Phase::Empty,
            given: None,
            next: None,
            write: false,
            sent: 0,
            notice: None,
            ask: None,
            focus: Action::Keep,
            closing: false,
            wish: false,
            retry_read: 0,
            look: Look::DARK,
            text_percent: 100,
            changes: 0,
        }
    }

    /// The built-in table of the test profile.
    pub fn sample(buffers: Buffers<'a>) -> Option<Self> {
        Some(Self {
            cells: Editor::sample().ok()?,
            phase: Phase::Sample,
            write: true,
            ..Self::new(0, buffers)
        })
    }

    pub fn look(&self) -> Look {
        self.look
    }
    /// The theme of the system. Only the colours change: the draft, the selection
    /// and an open question stay.
    pub fn system_theme(&mut self, high_contrast: bool, light: bool) {
        let look = match (high_contrast, light) {
            (true, _) => Look::CONTRAST,
            (false, true) => Look::LIGHT,
            (false, false) => Look::DARK,
        };
        self.changes += u64::from(look != self.look);
        self.look = look;
    }
    /// The size of the letters in every later frame, in percent.
    pub fn system_text(&mut self, percent: u16) {
        self.changes += u64::from(percent != self.text_percent);
        self.text_percent = percent;
    }
    pub fn text_percent(&self) -> u16 {
        self.text_percent
    }
    /// The words of every later frame. The text, the cells and a question stay.
    pub fn system_language(&mut self, tag: Option<&str>) {
        if set_language(tag) {
            self.cancel_search();
            self.changes += 1;
        }
    }
    pub fn cells(&self) -> &Editor {
        &self.cells
    }
    pub fn is_sample(&self) -> bool {
        self.phase == Phase::Sample
    }
    pub fn is_open(&self) -> bool {
        self.phase == Phase::Open
    }
    pub(crate) fn can_write(&self) -> bool {
        self.write
    }
    pub fn held_object(&self) -> Option<u64> {
        self.given.map(|given| given.object)
    }
    pub fn is_saving(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.is_saving())
    }
    /// An uncertain save is read again after a number of turns. Until then a turn must
    /// last one tick: a longer sleep keeps the person from saving, a shorter one asks a
    /// disk that fails without a pause.
    pub fn reads_again(&self) -> bool {
        self.retry_read != 0
    }
    pub fn name(&self) -> Option<&str> {
        let draft = self.session.as_ref()?.draft()?;
        core::str::from_utf8(draft.name).ok()
    }
    pub fn ask(&self) -> Option<Ask> {
        self.ask
    }
    pub fn focus(&self) -> Action {
        self.focus
    }
    /// Starts at 1 and changes with every visible change.
    pub fn generation(&self) -> u64 {
        self.changes + self.cells.generation()
    }

    pub fn is_unsaved(&self) -> bool {
        self.is_open()
            && (self.cells.is_typed()
                || self.cells.edits() != self.sent
                || self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.is_dirty() || s.is_uncertain() || s.is_conflicted()))
    }

    fn is_conflicted(&self) -> bool {
        self.is_open() && self.session.as_ref().is_some_and(|s| s.is_conflicted())
    }

    pub fn can_save(&self) -> bool {
        self.is_unsaved()
            && self.write
            && self.notice != Some(Notice::Reopen)
            && self.session.as_ref().is_some_and(|s| {
                !(s.is_saving() || s.is_closed() || s.is_uncertain() || s.is_conflicted())
            })
    }

    pub fn notice(&self) -> Option<Notice> {
        match self.notice {
            _ if self.is_saving() => Some(Notice::Saving),
            None | Some(Notice::Saved) if self.is_unsaved() => Some(Notice::Unsaved),
            None if self.is_open() && !self.write => Some(Notice::ReadOnly),
            notice => notice,
        }
    }

    fn menu_actions(&self) -> &'static [Action] {
        use Action::*;
        const ALL: [Action; MENU_LEN] = [
            InsertRow,
            InsertColumn,
            DeleteRow,
            DeleteColumn,
            Undo,
            Redo,
            Target,
            Keep,
        ];
        const BASIC: [Action; MENU_LEN] = {
            let mut list = ALL;
            list[6] = Keep;
            list
        };
        if !self.write {
            &[Keep]
        } else if self.can_offer() && self.cells.can_target() {
            &ALL
        } else {
            &BASIC[..7]
        }
    }

    /// Window-local until personal preferences are available. Keep is never a command.
    pub fn pinned(&self) -> &[Action] {
        &self.pins[..self
            .pins
            .iter()
            .position(|a| *a == Action::Keep)
            .unwrap_or(PIN_LIMIT)]
    }

    fn matches(&self) -> impl Iterator<Item = Action> + '_ {
        // Collapse spaces for ranking without changing what the person typed.
        let mut bytes = [0; 4 * QUERY_LIMIT];
        let mut len = 0;
        for word in self.query.split_ascii_whitespace() {
            if len != 0 {
                bytes[len] = b' ';
                len += 1;
            }
            bytes[len..len + word.len()].copy_from_slice(word.as_bytes());
            len += word.len();
        }
        let query = core::str::from_utf8(&bytes[..len]).unwrap_or_default();

        // Score once, then walk each rank in the original menu order.
        let actions = self.menu_actions();
        let mut ranks = [None; MENU_LEN];
        for (i, &action) in actions.iter().enumerate() {
            if action != Action::Keep {
                let label = crate::document_view::choice(action, Some(Ask::Menu), &UI).1;
                ranks[i] = if len == 0 {
                    Some(
                        self.pinned()
                            .iter()
                            .position(|a| *a == action)
                            .unwrap_or(PIN_LIMIT) as u8,
                    )
                } else {
                    match_rank(label, query)
                };
            }
        }
        (0..=PIN_LIMIT as u8).flat_map(move |rank| {
            actions
                .iter()
                .enumerate()
                .filter_map(move |(i, &action)| (ranks[i] == Some(rank)).then_some(action))
        })
    }

    pub fn menu_query(&self) -> &str {
        &self.query
    }

    pub fn menu_result(&self) -> Option<Action> {
        (self.ask == Some(Ask::Find))
            .then(|| self.matches().nth(self.result))
            .flatten()
    }

    fn cycle_match(&mut self, back: bool) {
        let count = self.matches().count();
        if count > 0 {
            self.result = (self.result + if back { count - 1 } else { 1 }) % count;
        }
        self.focus_match();
    }

    fn focus_match(&mut self) {
        self.focus = if self.menu_result().is_some_and(|a| self.is_available(a)) {
            Action::Menu
        } else {
            Action::Keep
        };
    }

    fn find(&mut self, key: PhysicalKey, m: KeyboardModifiers, text: &str) -> bool {
        use PhysicalKey::*;
        let searching = self.ask == Some(Ask::Find);
        if text.is_empty() && (m.alt() || m.super_key()) {
            return false;
        }
        if m.control() {
            if key != F || m.shift() {
                return false;
            }
            self.query.clear();
        } else if searching && matches!(key, Left | Up | Right | Down) {
            self.cycle_match(matches!(key, Left | Up));
            self.changes += 1;
            return true;
        } else if searching && key == Backspace {
            self.query.pop();
        } else {
            if text.is_empty() || text == " " && !searching {
                return false;
            }
            if self.query.chars().count() + text.chars().count() > QUERY_LIMIT
                || self.query.try_reserve(text.len()).is_err()
            {
                self.focus = Action::Keep;
                self.changes += 1;
                return true;
            }
            self.query.push_str(text);
        }
        self.show_matches();
        true
    }

    fn show_matches(&mut self) {
        self.ask = Some(Ask::Find);
        self.result = 0;
        // A single stray character followed by Enter still closes the menu.
        if !self.query.is_empty() && self.query.trim_ascii().chars().nth(1).is_none() {
            self.focus = Action::Keep;
        } else {
            self.focus_match();
        }
        self.changes += 1;
    }

    // Searching must never commit a draft as a side effect.
    pub(crate) fn can_find(&self) -> bool {
        self.ask.is_none() && self.cells.draft().is_none() && self.actions().contains(&Action::Menu)
    }

    fn cancel_search(&mut self) {
        if self.ask == Some(Ask::Find) {
            self.choose(Action::Keep);
        }
    }

    /// The choices on the screen: those of the question, or else Save.
    pub fn actions(&self) -> &'static [Action] {
        use Action::*;
        match self.ask {
            Some(Ask::Close) if self.can_save() => &[Save, Keep, Discard],
            Some(Ask::Close) => &[Keep, Discard],
            Some(Ask::Conflict) => {
                let Some(review) = &self.review else {
                    return &[ReadNew, Keep];
                };
                match (
                    review.changes().is_some(),
                    review.again.is_some(),
                    self.write,
                ) {
                    (true, false, true) => &[Changes, ReadNew, SaveMine, Keep],
                    (true, false, false) => &[Changes, ReadNew, Keep],
                    (true, true, true) => &[Again, Changes, ReadNew, SaveMine, Keep],
                    (true, true, false) => &[Again, Changes, ReadNew, Keep],
                    (false, false, true) => &[ReadNew, SaveMine, Keep],
                    (false, false, false) => &[ReadNew, Keep],
                    (false, true, true) => &[Again, ReadNew, SaveMine, Keep],
                    (false, true, false) => &[Again, ReadNew, Keep],
                }
            }
            Some(Ask::Target) if self.target_proposal().is_none() => &[Keep],
            Some(Ask::Target) if self.goal.options[1].is_some() => &[UseTarget, NextTarget, Keep],
            Some(Ask::Target) => &[UseTarget, Keep],
            Some(Ask::Menu) => self.menu_actions(),
            Some(Ask::Find) => {
                let Some(result) = self.menu_result() else {
                    return &[Keep];
                };
                let many = self.matches().nth(1).is_some();
                match (
                    self.pinned().contains(&result),
                    self.pinned().len() == PIN_LIMIT,
                    many,
                ) {
                    (true, _, false) => &[Menu, Unpin, Keep],
                    (true, _, true) => &[Menu, NextMatch, Unpin, Keep],
                    (_, true, false) => &[Menu, PinsFull, Keep],
                    (_, true, true) => &[Menu, NextMatch, PinsFull, Keep],
                    (_, _, false) => &[Menu, Pin, Keep],
                    (_, _, true) => &[Menu, NextMatch, Pin, Keep],
                }
            }
            None => {
                // The words of a problem need the room of the menu button.
                let menu = self.write
                    && self.is_open()
                    && matches!(
                        self.notice(),
                        None | Some(Notice::Unsaved | Notice::Saving | Notice::Saved)
                    );
                // Saving a conflict asks what to do with it.
                match (self.can_save() || self.is_conflicted(), menu) {
                    _ if self.phase == Phase::Empty && self.can_ask() => &[Open],
                    (true, true) => &[Save, Menu],
                    (true, false) => &[Save],
                    (false, true) => &[Menu],
                    (false, false) => &[],
                }
            }
        }
    }

    /// Whether the system can ask the person which document this window may have. Without
    /// the volume service nobody could give one.
    fn can_ask(&self) -> bool {
        self.ask.is_none() && self.phase != Phase::Sample && self.session.is_some()
    }

    /// The person wants a document here. Once for each time.
    pub fn take_wish(&mut self) -> bool {
        core::mem::take(&mut self.wish)
    }

    /// A choice that is not available stays visible, but cannot be chosen.
    pub fn is_available(&self, action: Action) -> bool {
        match action {
            Action::PinsFull => false,
            Action::Target => self.menu_actions().contains(&action),
            Action::Undo => self.cells.can_replay(false) || self.can_swap(false),
            Action::Redo => self.cells.can_replay(true) || self.can_swap(true),
            Action::ReadNew => self.review.as_ref().is_none_or(Review::takes_any),
            _ => true,
        }
    }

    /// The granted endpoints, or new ones after the old pair closed. `open`
    /// follows, also for a file that is still open here.
    pub fn connect(&mut self, session: VolumeSession<T>) -> Result<(), Error> {
        self.pins.fill(Action::Keep);
        self.cancel_goal();
        self.cancel_search();
        self.retry_read = 0;
        // A close waits only for the save that ends here.
        self.closing = false;
        if let Some(old) = self.session.as_mut() {
            old.reconnect(session);
            // Its right can be gone, and nothing is saved any more.
            let next = self.next.take();
            if let Some(next) = next {
                let _ = old.end_in_app(self.app, next.object, next.revision);
            }
            if self.phase == Phase::Open && !old.is_uncertain() {
                // Only `open` finds out whether the old version is still there.
                self.reopen();
            }
        } else {
            let buffers = self.buffers.take().ok_or(Error::InvalidConfiguration)?;
            self.session = Some(DocumentSession::new(session, EditMode::ReadWrite, buffers)?);
        }
        Ok(())
    }

    /// Files opened `object` here as it is at `revision`, or gave the right to
    /// the file that is still open here again.
    pub fn open(&mut self, object: u64, revision: u64, write: bool) {
        if !write || self.given.is_none_or(|old| old.object != object) {
            self.pins.fill(Action::Keep);
        }
        self.cancel_goal();
        self.cancel_search();
        let given = Given {
            object,
            revision,
            write,
        };
        if self.given.is_some_and(|open| open.object != object) {
            // The open file keeps its right until its cells are stored.
            if self.next.is_some_and(|next| next.object != object) {
                self.decline_next();
            }
            self.next = Some(given);
            // The person went on with this file, so the window stays, and an answer
            // to that question can no longer throw away the cells that are saved now.
            self.closing = false;
            self.ask = self.ask.filter(|ask| *ask != Ask::Close);
            if !self.is_saving() && self.is_unsaved() {
                self.save();
            }
            self.open_next();
            return;
        }
        // The person chose this file last.
        let other = self.next.take();
        // A new right ends the upload of a running save: its next part fails.
        while self.is_saving() {
            self.step();
        }
        self.next = other;
        self.decline_next();
        if self.session.is_none() {
            return;
        }
        self.changes += 1;
        if !self.is_unsaved() {
            return self.start(given);
        }
        self.given = Some(given);
        self.write = write;
        // The old revision still decides about a conflict.
        self.ask = self.ask.filter(|ask| *ask != Ask::Conflict);
        self.review = None;
        self.settle();
    }

    fn settle(&mut self) {
        self.retry_read = 0;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        self.notice = None;
        match session.settle() {
            Ok(()) if !session.is_dirty() => self.notice = Some(Notice::Saved),
            Ok(()) => {}
            Err(Error::Service(Status::Io | Status::Busy))
                if session.is_uncertain() && !session.is_closed() =>
            {
                self.notice = Some(Notice::Uncertain);
                self.retry_read = 32;
            }
            Err(error) => self.failed(error),
        }
        self.keep_focus();
    }

    /// Files gave the right again after the volume service was replaced. Only for the
    /// file that is open here; no other file opens without the person.
    pub fn open_again(&mut self, object: u64, revision: u64) {
        if self.given.is_some_and(|open| open.object == object) {
            return self.open(object, revision, self.write);
        }
        // END_GRANT retires this revision only. A later selection still stands.
        self.next = self
            .next
            .filter(|next| next.object != object || next.revision != revision);
        if let Some(session) = self.session.as_mut() {
            let _ = session.end_in_app(self.app, object, revision);
        }
    }

    /// The open file goes only when all its cells are stored. When they cannot be,
    /// it stays with its right, and the next one has to be opened from Files again.
    fn open_next(&mut self) {
        if self.is_saving() || self.next.is_none() {
            return;
        }
        // The person typed during the save.
        if self.is_unsaved() && self.notice == Some(Notice::Saved) {
            self.save();
            if self.is_saving() {
                return;
            }
        }
        // It stays open, or the person closed the window during the save.
        if self.is_unsaved() || !self.is_open() {
            return self.decline_next();
        }
        if let Some(next) = self.next.take() {
            self.empty(None);
            self.start(next);
        }
    }

    fn start(&mut self, given: Given) {
        // A fresh grant still has to read and parse the exact saved revision.
        let resume = given.write
            && self.can_offer()
            && self
                .session
                .as_ref()
                .and_then(|s| s.draft())
                .is_some_and(|draft| {
                    draft.object == given.object && draft.loaded_revision == given.revision
                });
        self.given = Some(given);
        self.write = given.write;
        self.load(given.object, given.revision, resume);
    }

    fn decline_next(&mut self) {
        if let (Some(session), Some(next)) = (self.session.as_mut(), self.next.take()) {
            let _ = session.end_in_app(self.app, next.object, next.revision);
        }
    }

    /// Init says that the right ended, for example at a lock.
    pub fn right_ended(&mut self) {
        self.pins.fill(Action::Keep);
        self.cancel_search();
        self.retry_read = 0;
        if self.is_open() && !self.is_saving() {
            self.reopen();
        }
    }

    /// Nothing can be saved until Files opens the file again.
    fn reopen(&mut self) {
        self.notice = Some(Notice::Reopen);
        self.changes += 1;
        self.keep_focus();
    }

    /// An open question can lose the choice with the keyboard.
    fn keep_focus(&mut self) {
        if self.ask.is_some() && !self.actions().contains(&self.focus) {
            self.focus = Action::Keep;
        }
    }

    /// The person closes the file. `is_open` is false when that is done.
    pub fn request_close(&mut self) {
        self.cancel_search();
        self.changes += 1;
        if self.is_saving() {
            self.closing = true;
        } else if self.is_unsaved() {
            self.question(Ask::Close);
        } else if self.is_open() {
            self.empty(None);
        }
    }

    pub fn commits_next(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.commits_next())
    }

    /// One delayed reconciliation read or at most one part of a save.
    pub fn step(&mut self) {
        if self.retry_read != 0 {
            self.retry_read -= 1;
            if self.retry_read == 0 {
                self.settle();
                self.changes += u64::from(self.retry_read == 0);
            }
            return;
        }
        let Some(session) = self.session.as_mut().filter(|s| s.is_saving()) else {
            return;
        };
        match session.save_next() {
            Ok(SaveProgress::Writing { .. }) => return,
            Ok(SaveProgress::Saved { .. }) => self.saved(),
            Err(error) => self.failed(error),
        }
        self.changes += 1;
        self.open_next();
    }

    /// Full-width surface. Use set_window_size when width also limits the text size.
    pub fn set_viewport(&mut self, height: u32, scale: u32) {
        self.set_window_size(u32::MAX, height, scale);
    }

    /// Page keys use the same fitted rows as drawing, even before the first frame.
    pub fn set_window_size(&mut self, width: u32, height: u32, display: u32) {
        use crate::document_view::{fitting, grid_height};
        let scale = fitting(width, height, display, self.text_percent);
        self.cells.set_viewport(grid_height(height, scale), scale);
    }

    pub fn allows_gap(&self) -> bool {
        self.ask.is_none() && self.can_offer()
    }

    fn can_offer(&self) -> bool {
        self.is_open()
            && self.write
            && matches!(self.notice(), None | Some(Notice::Unsaved | Notice::Saved))
            && self
                .session
                .as_ref()
                .is_some_and(|s| !(s.is_closed() || s.is_uncertain() || s.is_conflicted()))
    }

    pub fn formula_gap(&self) -> Option<FormulaGap> {
        if !self.allows_gap() {
            return None;
        }
        self.cells.formula_gap().ok().flatten()
    }

    /// The caller supplies only the proposal from the fully presented frame.
    pub fn gap_key(&mut self, shown: &FormulaGap, event: KeyboardEvent) -> bool {
        use PhysicalKey::*;
        let m = event.modifiers;
        if event.action != KeyAction::Press || m.shift() || m.alt() || m.super_key() {
            return false;
        }
        let choice = match event.key {
            Enter | KeypadEnter if m.control() => Target::UseGap,
            Escape if !m.control() => Target::LeaveGap,
            _ => return false,
        };
        self.answer_gap(shown, choice);
        true
    }

    pub fn answer_gap(&mut self, shown: &FormulaGap, choice: Target) {
        if !self.allows_gap() {
            return;
        }
        let result = match choice {
            Target::UseGap => self.cells.use_gap(shown),
            Target::LeaveGap => self.cells.leave_gap(shown),
            _ => return,
        };
        if let Err(reason) = result {
            self.cells.report_refusal(reason);
        }
    }

    fn cancel_goal(&mut self) {
        if self.ask == Some(Ask::Target) {
            self.ask = None;
            self.goal = Goal::default();
            self.changes += 1;
        }
    }

    pub fn target_refusal(&self) -> Option<Refusal> {
        self.goal.refusal
    }

    pub fn target_text(&self) -> &str {
        &self.goal.text
    }

    pub fn target_proposal(&self) -> Option<&nieuw_os_spreadsheet::target::Proposal> {
        (self.ask == Some(Ask::Target) && self.can_offer())
            .then(|| self.goal.options[0].as_ref().map(TargetChange::proposal))
            .flatten()
    }

    fn edit_goal(&mut self, key: PhysicalKey, typed: &str) -> bool {
        use PhysicalKey::*;
        let text = &mut self.goal.text;
        if key == Backspace {
            text.pop();
        } else {
            let digit = match key {
                Keypad0 => b'0',
                Keypad1 => b'1',
                Keypad2 => b'2',
                Keypad3 => b'3',
                Keypad4 => b'4',
                Keypad5 => b'5',
                Keypad6 => b'6',
                Keypad7 => b'7',
                Keypad8 => b'8',
                Keypad9 => b'9',
                KeypadDecimal => b'.',
                KeypadSubtract => b'-',
                // On AZERTY a digit needs Shift.
                _ => match *typed.as_bytes() {
                    [sign] => sign,
                    _ => 0,
                },
            };
            if !matches!(digit, b'0'..=b'9' | b'.' | b',' | b'-') {
                return false;
            }
            if text.len() >= 20 || text.try_reserve(1).is_err() {
                self.goal.refusal = Some(if text.len() >= 20 {
                    Refusal::NumberTooLarge
                } else {
                    Refusal::Table(TableError::OutOfMemory)
                });
                self.goal.options = [None, None];
                self.focus = Action::Keep;
                self.changes += 1;
                return true;
            }
            text.push(char::from(digit));
        }
        self.focus = Action::Keep;
        self.changes += 1;
        self.goal.options = [None, None];
        use nieuw_os_spreadsheet::decimal::Kind;
        self.goal.refusal = match nieuw_os_spreadsheet::typed_number(text) {
            Some(Ok(want)) if !want.rounded => match self.cells.target(want.value) {
                Ok(options) => {
                    self.goal.options = options;
                    None
                }
                Err(reason) => Some(reason),
            },
            Some(Err(error)) if error.kind == Kind::Range => Some(Refusal::NumberTooLarge),
            _ if text.is_empty() => None,
            _ => Some(Refusal::NotANumber),
        };
        true
    }

    /// On US English, for a caller without a layout.
    pub fn key(&mut self, event: KeyboardEvent) {
        self.window_key(event, true);
    }

    /// Only a complete preview in the presented frame can authorize Use.
    pub fn window_key(&mut self, event: KeyboardEvent, target_visible: bool) {
        self.handle_key(event, None, target_visible);
    }

    /// Use the text supplied by the window, even when a key produced no character.
    pub fn window_text(&mut self, event: KeyboardEvent, typed: &str, target_visible: bool) {
        if !crate::editor::shortcut_text(event, typed) {
            self.handle_key(event, Some(typed), target_visible);
        }
    }

    fn handle_key(&mut self, event: KeyboardEvent, text: Option<&str>, target_visible: bool) {
        use PhysicalKey::*;
        if self.ask == Some(Ask::Target)
            && self.focus == Action::UseTarget
            && matches!(event.key, Enter | KeypadEnter | Space)
            && !target_visible
        {
            return;
        }
        let press = event.action == KeyAction::Press;
        let m = event.modifiers;
        if self.ask.is_some() {
            let mut sign = [0; 4];
            let typed = text.unwrap_or_else(|| {
                ui_core::us_text(event).map_or("", |c| c.encode_utf8(&mut sign))
            });
            if press
                && matches!(self.ask, Some(Ask::Menu | Ask::Find))
                && self.find(event.key, m, typed)
            {
                return;
            }
            if self.ask == Some(Ask::Target)
                && press
                && (!typed.is_empty() || !(m.shift() || m.control() || m.alt() || m.super_key()))
                && self.edit_goal(event.key, typed)
            {
                return;
            }
            let actions = self.actions();
            let at = actions.iter().position(|a| *a == self.focus).unwrap_or(0);
            let menu = self.ask == Some(Ask::Menu);
            let next = match event.key {
                _ if !press => return,
                Up | Down | PageUp | PageDown | Home | End | Space
                    if self.focus == Action::Changes
                        && !(m.control() || m.shift() || m.alt() || m.super_key()) =>
                {
                    if let Some(review) = self.review.as_mut() {
                        match event.key {
                            Space => review.toggle(review.at()),
                            Up => review.go(-1),
                            Down => review.go(1),
                            PageUp => review.go(-8),
                            PageDown => review.go(8),
                            Home => review.go(isize::MIN),
                            _ => review.go(isize::MAX),
                        }
                        self.changes += 1;
                    }
                    return;
                }
                // A chord such as Ctrl+Enter belongs to its own context.
                // Holding Ctrl after Ctrl+F must not confirm a command.
                Enter | KeypadEnter | Space
                    if m.control() || m.shift() || m.alt() || m.super_key() =>
                {
                    return
                }
                Enter | KeypadEnter | Space
                    if matches!(self.focus, Action::Changes | Action::Again) =>
                {
                    return
                }
                Enter | KeypadEnter | Space => return self.choose(self.focus),
                Escape => return self.choose(Action::Keep),
                Tab | Up | Down | Left | Right if menu || event.key == Tab => {
                    let back = matches!(event.key, Up | Left) || event.key == Tab && m.shift();
                    let step = if back { actions.len() - 1 } else { 1 };
                    let mut next = at + step;
                    while !self.is_available(actions[next % actions.len()])
                        || (!target_visible && actions[next % actions.len()] == Action::UseTarget)
                    {
                        next += step;
                    }
                    next
                }
                LeftShift | RightShift => return,
                // A person who types on must not reach a choice that loses text.
                _ => actions.iter().position(|a| *a == Action::Keep).unwrap_or(0),
            };
            self.focus = actions[next % actions.len()];
            self.changes += 1;
        } else if event.key == Menu
            || event.key == F10 && m.shift() && !(m.control() || m.alt() || m.super_key())
        {
            if press {
                self.menu();
            }
        } else if self.can_ask()
            && match event.key {
                O => m.control() && !(m.shift() || m.alt() || m.super_key()),
                Enter | KeypadEnter => self.phase == Phase::Empty,
                _ => false,
            }
        {
            self.wish |= press;
        } else if self.is_open()
            && event.key == S
            && m.control()
            && !(m.shift() || m.alt() || m.super_key())
        {
            if press {
                self.save();
            }
        } else if self.phase != Phase::Empty
            && match event.key {
                Up | Down | Left | Right | Home | End | PageUp | PageDown => true,
                // Without the right to write, a cell opens only to read all of it.
                Enter | KeypadEnter | F2 | Escape => self.write || !self.cells.is_typed(),
                // A replaced table comes back also when the right to write ended since.
                Y | Z if self.swaps(event) => true,
                _ => self.write,
            }
        {
            self.cell_key(event, text);
        }
    }

    /// A click with the left or the right button.
    pub fn click(&mut self, target: Option<Target>, right: bool) {
        self.cells.drop_accent();
        match target {
            Some(Target::Pinned(action))
                if !right
                    && self.can_find()
                    && self.pinned().contains(&action)
                    && self.menu_actions().contains(&action)
                    && self.is_available(action) =>
            {
                self.question(Ask::Menu);
                self.choose(action);
            }
            Some(Target::Find) if !right && self.can_find() => {
                self.query.clear();
                self.show_matches();
            }
            Some(Target::Action(action)) if !right => return self.choose(action),
            Some(Target::Change(index)) if !right => {
                if let Some(review) = self.review.as_mut() {
                    review.toggle(index);
                    self.focus = Action::Changes;
                    self.changes += 1;
                }
                return;
            }
            // Text that was typed while the right to write ended stays open.
            Some(Target::Cell(at, view)) if self.ask.is_none() => {
                if self.write || !self.cells.is_typed() {
                    self.cells.select(at, view);
                }
                if self.cells.cursor() != at {
                    return;
                }
            }
            _ => {}
        }
        if right {
            self.menu();
        }
    }

    /// The menu of the selected cell. An open cell is kept first, as with Enter.
    fn menu(&mut self) {
        if self.ask.is_some() || self.phase == Phase::Empty || !self.write {
            return;
        }
        if self.cells.draft().is_some() {
            self.press(PhysicalKey::Enter, false, false);
        }
        if self.cells.draft().is_none() {
            self.question(Ask::Menu);
            self.focus = Action::InsertRow;
            self.changes += 1;
        }
    }

    fn press(&mut self, key: PhysicalKey, left_shift: bool, left_control: bool) {
        let event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_shift,
                left_control,
                ..KeyboardModifiers::default()
            },
        };
        self.cell_key(event, None);
    }

    /// A key for the cells. Undo and redo also go past a table that was replaced.
    fn cell_key(&mut self, event: KeyboardEvent, text: Option<&str>) {
        if self.swaps(event) {
            return self.swap();
        }
        if let Some(typed) = text {
            self.cells.window_key(event, typed);
        } else {
            self.cells.key(event);
        }
    }

    fn swaps(&self, event: KeyboardEvent) -> bool {
        use PhysicalKey::{Y, Z};
        let m = event.modifiers;
        let redo = event.key == Y || m.shift();
        matches!(event.key, Y | Z)
            && event.action == KeyAction::Press
            && m.control()
            && !(m.alt() || m.super_key() || event.key == Y && m.shift())
            && self.cells.draft().is_none()
            && !self.cells.can_replay(redo)
            && self.can_swap(redo)
    }

    fn can_swap(&self, redo: bool) -> bool {
        self.replaced.as_ref().is_some_and(|other| {
            if redo {
                !other.before && self.cells.recorded() == other.recorded
            } else {
                other.before && self.cells.is_whole()
            }
        })
    }

    /// Go to the table before or after the newer version replaced it.
    fn swap(&mut self) {
        if let Some(other) = self.replaced.as_mut() {
            core::mem::swap(&mut self.cells, &mut other.cells);
            self.changes += other.cells.generation();
            other.cells.forget_results();
            other.before = !other.before;
            other.recorded = self.cells.recorded();
            // Only a save finds out whether these cells are the stored ones.
            self.sent = u64::MAX;
        }
    }

    pub fn review(&self) -> Option<&Review> {
        self.review.as_ref()
    }

    /// Read what the newer version would change. It changes nothing here.
    fn compare(&mut self, again: Option<Again>) {
        self.review = None;
        let own = &self.cells;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let review = &mut self.review;
        let result = session.read_new(|bytes| -> Result<(), Option<Notice>> {
            let stored = read(bytes)?;
            *review = Some(Review::new(bytes, stored, own).ok_or(Notice::TooLarge)?);
            // Not accepted: the newer version is only looked at.
            Err(None)
        });
        match result {
            Ok(Ok(())) => {}
            Ok(Err(None)) => {
                if let Some(review) = &mut self.review {
                    review.again = again;
                }
                // It could be read, so an older reason why not is over.
                self.notice = Some(Notice::Conflict);
                if again.is_some() {
                    self.focus = Action::Again;
                }
            }
            // The cells stay, and saving them stays a conflict.
            Ok(Err(Some(notice))) => self.notice = Some(notice),
            Err(error) => self.failed(error),
        }
        // Another version with the same cells leaves nothing to choose.
        if let Some(same) = self.review.take_if(|review| review.is_same()) {
            self.ask = None;
            match self.follow(&same.bytes) {
                Some(true) => {
                    self.sent = self.cells.edits();
                    self.saved();
                }
                // It changed once more. The next save asks again.
                Some(false) => self.notice = Some(Notice::Conflict),
                None => {}
            }
        }
    }

    /// Whether the stored file is still the one on the screen, `shown`. Then the own
    /// cells come after it, and saving them is no conflict any more. None if it could
    /// not be read. After Some(false) the caller asks again, without the tables that it
    /// had in memory.
    fn follow(&mut self, shown: &[u8]) -> Option<bool> {
        let session = self.session.as_mut()?;
        match session.read_new(|bytes| (bytes == shown).then_some(()).ok_or(())) {
            Ok(Ok(())) => {
                self.sent = u64::MAX;
                self.notice = None;
                Some(true)
            }
            Ok(Err(())) => Some(false),
            Err(error) => {
                self.failed(error);
                None
            }
        }
    }

    /// Use what is chosen of the newer version.
    fn use_newer(&mut self) {
        let Some(mut review) = self.review.take() else {
            // It could not be read before.
            return self.ask_which(None);
        };
        let (taken, all) = review.count();
        let shown = core::mem::take(&mut review.bytes);
        let Ok(mut merged) = review.merged(&self.cells) else {
            drop(shown);
            self.ask_which(None);
            if self.review.is_some() {
                self.notice = Some(Notice::TooLarge);
            }
            return;
        };
        match self.follow(&shown) {
            Some(true) => {}
            Some(false) => {
                drop((merged, shown));
                return self.ask_which(Some(Again::NothingReplaced));
            }
            None => return,
        }
        merged.select(self.cells.cursor(), self.cells.view());
        self.cells.forget_undone();
        self.replaced = Some(Replaced {
            cells: merged,
            before: false,
            recorded: 0,
        });
        self.swap();
        if taken == all {
            self.sent = self.cells.edits();
        }
    }

    /// Save the own cells after the newer version that is on the screen.
    fn save_mine(&mut self) {
        let Some(review) = self.review.take() else {
            return;
        };
        match self.follow(&review.bytes) {
            Some(true) => self.save(),
            Some(false) => {
                drop(review);
                self.ask_which(Some(Again::NothingSaved));
            }
            None => {}
        }
    }

    /// One of `actions`, by key or pointer.
    pub fn choose(&mut self, action: Action) {
        if !self.actions().contains(&action) || !self.is_available(action) {
            return;
        }
        self.changes += 1;
        if self.ask == Some(Ask::Find) {
            if matches!(action, Action::Pin | Action::Unpin) {
                if let Some(result) = self.menu_result() {
                    if let Some(index) = self.pinned().iter().position(|a| *a == result) {
                        self.pins[index..].rotate_left(1);
                        self.pins[PIN_LIMIT - 1] = Action::Keep;
                        self.focus = Action::Pin;
                    } else if let Some(slot) = self.pins.iter_mut().find(|a| **a == Action::Keep) {
                        *slot = result;
                        self.focus = Action::Unpin;
                    }
                    // Empty search is ordered by pin, so the current result can move.
                    let index = self.matches().position(|a| a == result);
                    self.result = index.unwrap_or(0);
                }
                return;
            }
            if action == Action::NextMatch {
                self.cycle_match(false);
                return;
            }
            if action == Action::Menu {
                if let Some(result) = self.menu_result() {
                    self.question(Ask::Menu);
                    self.focus = result;
                }
                return;
            }
            self.query.clear();
        }
        let ask = self.ask.take();
        if !matches!(action, Action::ReadNew | Action::SaveMine) {
            self.review = None;
        }
        match action {
            Action::Target => {
                self.goal = Goal::default();
                self.question(Ask::Target);
            }
            Action::NextTarget => {
                self.goal.options.swap(0, 1);
                self.question(Ask::Target);
            }
            Action::UseTarget => {
                if let Some(shown) = self.goal.options[0].take() {
                    if let Err(reason) = self.cells.apply_target(&shown) {
                        self.cells.report_refusal(reason);
                    }
                }
                self.goal = Goal::default();
            }
            Action::Keep => self.goal = Goal::default(),
            Action::Pin | Action::Unpin | Action::PinsFull | Action::NextMatch => unreachable!(),
            Action::Menu => self.menu(),
            Action::InsertRow => self.press(PhysicalKey::Insert, false, false),
            Action::InsertColumn => self.press(PhysicalKey::Insert, true, false),
            Action::DeleteRow => self.press(PhysicalKey::Delete, false, true),
            Action::DeleteColumn => self.press(PhysicalKey::Delete, true, false),
            Action::Undo => self.press(PhysicalKey::Z, false, true),
            Action::Redo => self.press(PhysicalKey::Y, false, true),
            Action::Open => self.wish = true,
            Action::Discard => self.empty(None),
            Action::Save => {
                self.closing = ask.is_some();
                self.save();
                self.closing &= self.is_saving();
            }
            Action::ReadNew => self.use_newer(),
            Action::SaveMine => self.save_mine(),
            Action::Changes | Action::Again => self.ask = ask,
        }
    }

    /// The keyboard went to another window, or keys were lost.
    pub fn cancel_input(&mut self) {
        self.cells.drop_accent();
        self.cancel_search();
    }

    fn save(&mut self) {
        self.cells.drop_accent();
        self.changes += 1;
        let conflicted = self.is_conflicted();
        if !conflicted && !self.can_save() {
            return;
        }
        if self.cells.draft().is_some() {
            // The person sees this text as part of the table.
            self.press(PhysicalKey::Enter, false, false);
            if self.cells.draft().is_some() {
                return;
            }
        }
        if conflicted {
            return self.ask_which(None);
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let sent = match self.cells.table().export_kept() {
            Ok(bytes) => session.replace_contents(&bytes),
            Err(_) => Err(Error::ContentTooLarge),
        };
        if let Err(error) = sent {
            return self.failed(error);
        }
        self.sent = self.cells.edits();
        if !session.is_dirty() {
            return self.saved();
        }
        match session.begin_save() {
            Ok(()) => self.notice = None,
            Err(error) => {
                self.failed(error);
                if self.notice == Some(Notice::Conflict) {
                    self.ask_which(None);
                }
            }
        }
    }

    fn ask_which(&mut self, again: Option<Again>) {
        self.question(Ask::Conflict);
        self.compare(again);
    }

    fn saved(&mut self) {
        self.notice = Some(Notice::Saved);
        // Cells can change during the save. Then the file stays open.
        if core::mem::take(&mut self.closing) && !self.is_unsaved() {
            self.empty(None);
        }
    }

    fn failed(&mut self, error: Error) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let error = match error {
            // The right ended, or Files took the upload for a save of its own.
            Error::Service(Status::Access) => match session.settle() {
                Ok(()) if !session.is_dirty() => return self.saved(),
                Ok(()) => Error::Busy,
                Err(error) => error,
            },
            error => error,
        };
        self.closing = false;
        self.notice = Some(match error {
            Error::Conflict => Notice::Conflict,
            _ if session.is_uncertain() => Notice::Uncertain,
            _ if session.is_closed() => Notice::Failed(Error::Closed),
            Error::Service(Status::Access) => Notice::Reopen,
            Error::ContentTooLarge => Notice::TooLarge,
            error => Notice::Failed(error),
        });
    }

    /// Only for something the person just did. A question that comes up while
    /// they type could take a key as the choice that loses the cells.
    fn question(&mut self, ask: Ask) {
        self.query.clear();
        if ask != Ask::Target {
            self.goal = Goal::default();
        }
        self.cells.drop_accent();
        self.ask = Some(ask);
        self.focus = Action::Keep;
    }

    fn load(&mut self, object: u64, revision: u64, resume: bool) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if let Err(error) = session.open_listed(&ListEntry {
            object,
            revision,
            ..ListEntry::EMPTY
        }) {
            // Init must know that Sheets needs new endpoints.
            let closed = session.is_closed();
            let notice = match error {
                _ if closed => Notice::Failed(Error::Closed),
                Error::ContentTooLarge => Notice::TooLarge,
                Error::Service(Status::Corrupt) => Notice::Damaged,
                Error::Service(Status::Io) => Notice::Failed(error),
                _ => Notice::Reopen,
            };
            return self.empty(Some(notice));
        }
        match read(session.draft().map_or(b"", |draft| draft.contents)) {
            Ok(mut cells) => {
                if resume {
                    cells.select(self.cells.cursor(), self.cells.view());
                }
                self.replace(cells);
                self.phase = Phase::Open;
                self.notice = None;
                // A question belongs to the file that was open.
                self.ask = None;
            }
            // Nothing stays loaded, so nothing can be saved over this file.
            Err(notice) => self.empty(Some(notice)),
        }
    }

    /// End the right on the open file and keep nothing of it. Files can have given
    /// another right already, so the request names this one.
    fn empty(&mut self, notice: Option<Notice>) {
        self.pins.fill(Action::Keep);
        self.query.clear();
        self.goal = Goal::default();
        self.retry_read = 0;
        let given = self.given.take();
        if let Some(session) = self.session.as_mut() {
            // Init ends the right as well, also when this connection is lost.
            if let Some(given) = given {
                let _ = session.end_in_app(self.app, given.object, given.revision);
            }
            let _ = session.discard_changes();
            let _ = session.release();
        }
        if let Ok(cells) = read(b"") {
            self.replace(cells);
        }
        self.phase = Phase::Empty;
        self.notice = notice;
        self.ask = None;
        self.closing = false;
    }

    fn replace(&mut self, cells: Editor) {
        self.query.clear();
        self.changes += self.cells.generation();
        self.cells = cells;
        self.replaced = None;
        self.review = None;
        self.sent = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::match_rank;

    #[test]
    fn the_menu_finds_a_label_in_every_letter_set_without_regard_to_capitals() {
        assert_eq!(match_rank("Éditer la ligne", "éD"), Some(0));
        assert_eq!(match_rank("Вмъкване на ред", "РЕД"), Some(1));
        assert_eq!(match_rank("Ένθεση γραμμής", "ΓΡΑΜΜΉΣ έν"), Some(2));
        assert_eq!(match_rank("Éditer la ligne", "editer"), None);
    }
}

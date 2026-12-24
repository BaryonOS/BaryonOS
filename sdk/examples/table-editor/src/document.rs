//! The one file that Files opened here: loading, saving and closing it. The
//! cells live in [`Editor`]; [`DocumentSession`] holds the bytes as they were
//! read or last sent. Every refusal keeps the cells.
use crate::{
    editor::{Editor, Refusal, NATIVE_LIMITS},
    render::Look,
    Error as TableError, Table,
};
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::{
    volume::{Buffers, DocumentSession, Error, ListEntry, SaveProgress, VolumeSession},
    EditMode,
};
use nieuw_os_graphics::text::labels::set_language;
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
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
    /// The cells on the screen are the stored version, not those of the person.
    Stored,
    /// The same, and it changed again since the person looked at it.
    Newer,
    /// The cells became a second file.
    SavedBoth,
    /// Healthy text, but rows or quotes that are no CSV table.
    NoTable,
    TooLarge,
    /// The volume cannot vouch for the stored bytes.
    Damaged,
    Failed(Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Close,
    Conflict,
    /// No question, but the same panel: what can be done with the selected cell.
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Save,
    /// Changes nothing.
    Keep,
    Discard,
    /// Save the cells as a second file.
    KeepBoth,
    /// Put the stored version on the screen, and the own cells back.
    ShowStored,
    /// Ask what to do with the stored version on the screen.
    Choose,
    ShowMine,
    /// Replace the own cells with the stored version on the screen.
    UseStored,
    Menu,
    InsertRow,
    InsertColumn,
    DeleteRow,
    DeleteColumn,
    Undo,
    Redo,
}

/// What is at a place of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Action(Action),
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

/// The cells of the person while the screen has another version.
struct Mine {
    cells: Editor,
    sent: u64,
    /// The stored revision on the screen, or the one that these cells are based on.
    /// None when the person saved since then.
    revision: Option<u64>,
}

pub struct Document<'a, T> {
    cells: Editor,
    /// Set while the person looks at the stored version.
    mine: Option<Mine>,
    /// The cells that `UseStored` replaced. Undo brings them back.
    replaced: Option<Mine>,
    /// The running save makes a second file.
    both: bool,
    session: Option<DocumentSession<'a, T>>,
    /// Until the first `connect`.
    buffers: Option<Buffers<'a>>,
    app: usize,
    phase: Phase,
    /// The right on the open file.
    given: Option<Given>,
    /// The file that opens when the open one is stored.
    next: Option<Given>,
    write: bool,
    /// `Editor::edits` when the cells were equal to the draft of the session.
    sent: u64,
    notice: Option<Notice>,
    ask: Option<Ask>,
    focus: Action,
    /// Close when the running save is stored.
    closing: bool,
    look: Look,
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
            cells: read(b"").unwrap_or_else(|_| unreachable!("an empty table is valid")),
            mine: None,
            replaced: None,
            both: false,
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
            look: Look::DARK,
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
    /// The words of every later frame. The text, the cells and a question stay.
    pub fn system_language(&mut self, tag: Option<&str>) {
        self.changes += u64::from(set_language(tag));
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
    pub fn is_saving(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.is_saving())
    }
    pub fn name(&self) -> Option<&str> {
        let draft = self.session.as_ref()?.draft()?;
        core::str::from_utf8(draft.name).ok()
    }
    /// The own cells while the stored version is on the screen.
    pub fn mine(&self) -> Option<&Editor> {
        self.mine.as_ref().map(|mine| &mine.cells)
    }
    /// The person may change the cells on the screen.
    fn can_edit(&self) -> bool {
        self.write && self.mine.is_none()
    }
    /// Undo goes back to the cells that the stored version replaced: every later
    /// change is undone already, and none was forgotten.
    fn can_go_back(&self) -> bool {
        self.replaced.is_some() && !self.cells.can_replay(false) && !self.cells.has_forgotten()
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

    /// Closing now would lose cells: unsaved ones, or those that only undo still has.
    pub fn must_ask(&self) -> bool {
        self.is_unsaved() || self.replaced.is_some()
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
            Some(Notice::Newer) => self.notice,
            _ if self.mine.is_some() => Some(Notice::Stored),
            None | Some(Notice::Saved | Notice::SavedBoth) if self.is_unsaved() => {
                Some(Notice::Unsaved)
            }
            None if self.is_open() && !self.write => Some(Notice::ReadOnly),
            notice => notice,
        }
    }

    /// The choices on the screen: those of the question, or else Save.
    pub fn actions(&self) -> &'static [Action] {
        use Action::*;
        match self.ask {
            Some(Ask::Close) if self.can_save() => &[Save, Keep, Discard],
            Some(Ask::Close) => &[Keep, Discard],
            Some(Ask::Conflict) if self.mine.is_some() => &[UseStored, ShowMine, Keep],
            Some(Ask::Conflict) if self.write => &[KeepBoth, ShowStored, Keep],
            Some(Ask::Conflict) => &[ShowStored, Keep],
            Some(Ask::Menu) if !self.write => &[Keep],
            Some(Ask::Menu) => &[
                InsertRow,
                InsertColumn,
                DeleteRow,
                DeleteColumn,
                Undo,
                Redo,
                Keep,
            ],
            None if self.mine.is_some() => &[Choose],
            None => {
                // The words of a problem need the room of the menu button.
                let menu = self.write
                    && self.is_open()
                    && matches!(
                        self.notice(),
                        None | Some(
                            Notice::Unsaved | Notice::Saving | Notice::Saved | Notice::SavedBoth
                        )
                    );
                // Saving a conflict asks what to do with it.
                match (self.can_save() || self.is_conflicted(), menu) {
                    (true, true) => &[Save, Menu],
                    (true, false) => &[Save],
                    (false, true) => &[Menu],
                    (false, false) => &[],
                }
            }
        }
    }

    /// A choice that is not available stays visible, but cannot be chosen.
    pub fn is_available(&self, action: Action) -> bool {
        match action {
            Action::Undo => self.cells.can_replay(false) || self.can_go_back(),
            Action::Redo => self.cells.can_replay(true),
            _ => true,
        }
    }

    /// The granted endpoints, or new ones after the old pair closed. `open`
    /// follows, also for a file that is still open here.
    pub fn connect(&mut self, session: VolumeSession<T>) -> Result<(), Error> {
        // A close waits only for the save that ends here.
        self.closing = false;
        self.show_mine();
        if let Some(old) = self.session.as_mut() {
            old.reconnect(session);
            // Its right can be gone, and nothing is saved any more.
            let next = self.next.take();
            if let Some(next) = next {
                let _ = old.end_in_app(self.app, next.object, next.revision);
            }
            if self.phase == Phase::Open && !old.is_uncertain() {
                // Only `open` finds out whether the old version is still there.
                self.notice = Some(Notice::Reopen);
                self.changes += 1;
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
        let given = Given {
            object,
            revision,
            write,
        };
        self.show_mine();
        if self.both {
            self.finish_both();
        }
        // After `KeepBoth` this is not the file that Files gave.
        let open = self.session.as_ref().and_then(|session| session.draft());
        let open = open.map(|draft| draft.object).filter(|_| self.is_open());
        if open.is_some_and(|open| open != object) {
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
        if !self.is_unsaved() && self.replaced.is_none() {
            return self.start(given);
        }
        self.given = Some(given);
        self.write = write;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        // The old revision still decides about a conflict.
        self.notice = None;
        self.ask = self.ask.filter(|ask| *ask != Ask::Conflict);
        let sent = session.is_dirty() || session.is_uncertain();
        match session.settle() {
            Ok(()) if !session.is_dirty() && sent => self.saved(),
            Ok(()) if !session.is_dirty() => self.stored(),
            Ok(()) => self.both = false,
            Err(error) => self.failed(error),
        }
    }

    /// Which file is open must be known before another right is compared with it.
    fn finish_both(&mut self) {
        let next = self.next.take();
        while self.is_saving() {
            self.step();
        }
        self.next = next;
        let Some(session) = self.session.as_mut().filter(|s| s.is_uncertain()) else {
            return;
        };
        match session.settle() {
            Ok(()) => self.saved(),
            Err(error) => self.failed(error),
        }
    }

    /// The open file goes only when all its cells are stored. When they cannot be,
    /// it stays with its right, and the next one has to be opened from Files again.
    fn open_next(&mut self) {
        if self.is_saving() || self.next.is_none() {
            return;
        }
        // The person typed during the save.
        if self.is_unsaved() && matches!(self.notice, Some(Notice::Saved | Notice::SavedBoth)) {
            self.save();
            if self.is_saving() {
                return;
            }
        }
        // It stays open, or the person closed the window during the save.
        if self.is_unsaved() || !self.is_open() {
            return self.decline_next();
        }
        // Undo still has cells that are stored nowhere.
        if self.replaced.is_some() {
            self.decline_next();
            return self.question(Ask::Close);
        }
        if let Some(next) = self.next.take() {
            self.empty(None);
            self.start(next);
        }
    }

    fn start(&mut self, given: Given) {
        self.given = Some(given);
        self.write = given.write;
        self.load(given.object, given.revision);
    }

    fn decline_next(&mut self) {
        if let (Some(session), Some(next)) = (self.session.as_mut(), self.next.take()) {
            let _ = session.end_in_app(self.app, next.object, next.revision);
        }
    }

    /// Init says that the right ended, for example at a lock.
    pub fn right_ended(&mut self) {
        if self.is_open() && !self.is_saving() {
            self.show_mine();
            self.notice = Some(Notice::Reopen);
            self.changes += 1;
        }
    }

    /// The person closes the file. `is_open` is false when that is done.
    pub fn request_close(&mut self) {
        self.changes += 1;
        self.show_mine();
        if self.is_saving() {
            self.closing = true;
        } else if self.must_ask() {
            self.question(Ask::Close);
        } else if self.is_open() {
            self.empty(None);
        }
    }

    /// At most one part of a save. Input is served between two parts.
    pub fn step(&mut self) {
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

    pub fn key(&mut self, event: KeyboardEvent) {
        use PhysicalKey::*;
        let press = event.action == KeyAction::Press;
        let m = event.modifiers;
        if self.ask.is_some() {
            let actions = self.actions();
            let at = actions.iter().position(|a| *a == self.focus).unwrap_or(0);
            let menu = self.ask == Some(Ask::Menu);
            let next = match event.key {
                _ if !press => return,
                Enter | KeypadEnter | Space => return self.choose(self.focus),
                Escape => return self.choose(Action::Keep),
                Tab | Up | Down | Left | Right if menu || event.key == Tab => {
                    let back = matches!(event.key, Up | Left) || event.key == Tab && m.shift();
                    let step = if back { actions.len() - 1 } else { 1 };
                    let mut next = at + step;
                    while !self.is_available(actions[next % actions.len()]) {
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
        } else if self.mine.is_some()
            && matches!(event.key, Escape | Menu)
            && self.cells.draft().is_none()
        {
            if press {
                self.question(Ask::Conflict);
                self.changes += 1;
            }
        } else if event.key == Menu
            || event.key == F10 && m.shift() && !(m.control() || m.alt() || m.super_key())
        {
            if press {
                self.menu();
            }
        } else if self.is_open()
            && event.key == S
            && m.control()
            && !(m.shift() || m.alt() || m.super_key())
        {
            if press {
                self.save();
            }
        } else if press
            && event.key == Z
            && m.control()
            && !(m.shift() || m.alt() || m.super_key())
            && self.can_edit()
            && self.cells.draft().is_none()
            && self.can_go_back()
        {
            self.go_back();
        } else if self.phase != Phase::Empty
            && match event.key {
                Up | Down | Left | Right | Home | End => true,
                // Without the right to write, a cell opens only to read all of it.
                Enter | KeypadEnter | F2 | Escape => self.can_edit() || !self.cells.is_typed(),
                _ => self.can_edit(),
            }
        {
            self.cells.key(event);
        }
    }

    /// A click with the left or the right button.
    pub fn click(&mut self, target: Option<Target>, right: bool) {
        self.cells.drop_accent();
        match target {
            Some(Target::Action(action)) if !right => return self.choose(action),
            // Text that was typed while the right to write ended stays open.
            Some(Target::Cell(at, view)) if self.ask.is_none() => {
                if self.can_edit() || !self.cells.is_typed() {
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
        if self.ask.is_some() || self.phase == Phase::Empty || !self.can_edit() {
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
        self.cells.key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_shift,
                left_control,
                ..KeyboardModifiers::default()
            },
        });
    }

    /// One of `actions`, by key or pointer.
    pub fn choose(&mut self, action: Action) {
        if !self.actions().contains(&action) || !self.is_available(action) {
            return;
        }
        self.changes += 1;
        let ask = self.ask.take();
        match action {
            Action::Keep => {}
            Action::Menu => self.menu(),
            Action::InsertRow => self.press(PhysicalKey::Insert, false, false),
            Action::InsertColumn => self.press(PhysicalKey::Insert, true, false),
            Action::DeleteRow => self.press(PhysicalKey::Delete, false, true),
            Action::DeleteColumn => self.press(PhysicalKey::Delete, true, false),
            Action::Undo if self.can_go_back() => self.go_back(),
            Action::Undo => self.press(PhysicalKey::Z, false, true),
            Action::Redo => self.press(PhysicalKey::Y, false, true),
            Action::Discard => self.empty(None),
            Action::Save => {
                self.closing = ask.is_some();
                self.save();
                self.closing &= self.is_saving();
            }
            Action::KeepBoth => {
                self.closing = false;
                self.keep_both();
            }
            Action::ShowStored => self.show_stored(),
            Action::Choose => self.question(Ask::Conflict),
            Action::ShowMine => {
                self.show_mine();
                self.question(Ask::Conflict);
            }
            Action::UseStored => self.use_stored(),
        }
    }

    /// Put the stored version on the screen. The own cells wait in `mine`; after a
    /// problem they are on the screen, and saving them stays a conflict.
    fn show_stored(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let revision = match session.view_stored() {
            Ok(revision) => revision,
            Err(error) => {
                self.show_mine();
                return self.failed(error);
            }
        };
        match read(session.viewed_history().unwrap_or("").as_bytes()) {
            Ok(cells) => {
                let sent = self.sent;
                let shown = self.replace(cells);
                let mine = self.mine.take().unwrap_or(Mine {
                    cells: shown,
                    sent,
                    revision: None,
                });
                let newer = mine.revision.is_some();
                self.mine = Some(Mine {
                    revision: Some(revision),
                    ..mine
                });
                self.notice = Some(if newer {
                    Notice::Newer
                } else {
                    Notice::Conflict
                });
            }
            Err(notice) => {
                self.show_mine();
                self.notice = Some(notice);
            }
        }
    }

    /// The own cells are on the screen again, exactly as they were.
    fn show_mine(&mut self) {
        if let Some(mine) = self.mine.take() {
            self.replace(mine.cells);
            self.sent = mine.sent;
            if let Some(session) = self.session.as_mut() {
                session.forget_history();
            }
            self.notice = Some(Notice::Conflict);
            self.changes += 1;
        }
    }

    /// The version on the screen replaces the own cells, but only when it is still
    /// the stored one. Otherwise the person sees the newer one first.
    fn use_stored(&mut self) {
        let shown = self.mine.as_ref().and_then(|mine| mine.revision);
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let based = session.draft().map(|draft| draft.loaded_revision);
        match session.view_stored() {
            Ok(revision) if Some(revision) == shown => match session.use_stored() {
                Ok(()) => {
                    self.replaced = self.mine.take().map(|mine| Mine {
                        revision: based,
                        ..mine
                    });
                    // What was opened to read is not an edit.
                    self.press(PhysicalKey::Escape, false, false);
                    self.sent = self.cells.edits();
                    self.notice = None;
                }
                Err(error) => {
                    self.show_mine();
                    self.failed(error);
                }
            },
            Ok(_) => self.show_stored(),
            Err(error) => {
                self.show_mine();
                self.failed(error);
            }
        }
    }

    /// Undo of `use_stored`: the own cells, with the version they were based on. So
    /// the next save asks again, unless the person saved in between.
    fn go_back(&mut self) {
        let (Some(mine), Some(session)) = (&self.replaced, self.session.as_mut()) else {
            return;
        };
        let based = match (mine.cells.table().export_kept(), mine.revision) {
            (Ok(bytes), Some(revision)) => session.base_on(revision, &bytes),
            (Ok(bytes), None) => session.replace_contents(&bytes),
            (Err(_), _) => Err(Error::ContentTooLarge),
        };
        // Without memory for this step both versions stay.
        if let Err(error) = based {
            return self.failed(error);
        }
        if let Some(mine) = self.replaced.take() {
            let conflict = mine.revision.is_some();
            self.replace(mine.cells);
            self.sent = self.cells.edits();
            self.notice = conflict.then_some(Notice::Conflict);
            self.changes += 1;
        }
    }

    /// The cells become a second file; the service chooses its name.
    fn keep_both(&mut self) {
        if !self.send_cells() {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.begin_save_beside() {
            Ok(()) => {
                self.both = true;
                self.notice = None;
            }
            Err(error) => self.failed(error),
        }
    }

    /// The keyboard went to another window, or keys were lost.
    pub fn cancel_input(&mut self) {
        self.cells.drop_accent();
    }

    fn save(&mut self) {
        self.cells.drop_accent();
        self.changes += 1;
        self.show_mine();
        if self.is_conflicted() {
            return self.question(Ask::Conflict);
        }
        if !self.can_save() || !self.send_cells() {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !session.is_dirty() {
            return self.stored();
        }
        match session.begin_save() {
            Ok(()) => self.notice = None,
            Err(error) => {
                self.failed(error);
                if self.notice == Some(Notice::Conflict) {
                    self.question(Ask::Conflict);
                }
            }
        }
    }

    /// The session gets the cells as they are on the screen.
    fn send_cells(&mut self) -> bool {
        if self.cells.draft().is_some() {
            // The person sees this text as part of the table.
            self.press(PhysicalKey::Enter, false, false);
            if self.cells.draft().is_some() {
                return false;
            }
        }
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let sent = match self.cells.table().export_kept() {
            Ok(bytes) => session.replace_contents(&bytes),
            Err(_) => Err(Error::ContentTooLarge),
        };
        if let Err(error) = sent {
            self.failed(error);
            return false;
        }
        self.sent = self.cells.edits();
        true
    }

    /// An own save is stored, so `go_back` leads to an ordinary save.
    fn saved(&mut self) {
        if let Some(replaced) = self.replaced.as_mut() {
            replaced.revision = None;
        }
        // The right moved to the second file, and from now on that is its name.
        let draft = self.session.as_ref().and_then(|session| session.draft());
        if let (Some(given), Some(draft)) = (self.given.as_mut(), draft) {
            if given.object != draft.object {
                (given.object, given.revision) = (draft.object, draft.loaded_revision);
            }
        }
        self.stored();
    }

    /// The cells that the session has are stored.
    fn stored(&mut self) {
        self.notice = Some(if core::mem::take(&mut self.both) {
            Notice::SavedBoth
        } else {
            Notice::Saved
        });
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
        // Only `settle` finds out whether an uncertain second file is stored.
        self.both &= session.is_uncertain();
        self.notice = Some(match error {
            Error::Conflict => Notice::Conflict,
            _ if session.is_uncertain() => Notice::Uncertain,
            _ if session.is_closed() => Notice::Failed(Error::Closed),
            Error::Service(Status::Access) => Notice::Reopen,
            Error::ContentTooLarge => Notice::TooLarge,
            Error::InvalidUtf8 => Notice::NotText,
            error => Notice::Failed(error),
        });
    }

    /// Only for something the person just did. A question that comes up while
    /// they type could take a key as the choice that loses the cells.
    fn question(&mut self, ask: Ask) {
        self.cells.drop_accent();
        self.ask = Some(ask);
        self.focus = Action::Keep;
    }

    fn load(&mut self, object: u64, revision: u64) {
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
            Ok(cells) => {
                self.replace(cells);
                self.replaced = None;
                self.both = false;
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
        self.mine = None;
        self.replaced = None;
        self.both = false;
        self.notice = notice;
        self.ask = None;
        self.closing = false;
    }

    fn replace(&mut self, cells: Editor) -> Editor {
        self.changes += self.cells.generation();
        self.sent = 0;
        core::mem::replace(&mut self.cells, cells)
    }
}

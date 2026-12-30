//! Interaction over the real streaming DocumentSession. InputEnvelope is an
//! adapter contract, not authentication: the native adapter must validate the
//! kernel envelope and INP1 reply before calling deliver().
use crate::{
    compare, design,
    render::{
        is_workspace, Error as RenderError, Frame, Layout, SemanticActions, SemanticId,
        MAX_SEMANTIC_NODES,
    },
    text::{self, VisualPosition},
    undo::{Direction, History, Journal, BYTES},
    workspace::Workspace,
    Rect, Viewport,
};
use core::ops::Range;
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::{
    byuf::is_project,
    volume::{
        Buffers, DocumentSession, Error as StorageError, Kept, ListEntry, ListFilter, SaveProgress,
        VolumeSession,
    },
    EditMode, SaveOutcome,
};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_input_core::{CancelReason, Event};
pub(crate) use ui_core::us_character;
use ui_core::{accented, us_accent};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};
use volume_core::{notice::Notice, PER_DOMAIN};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    Material,
    Editor,
    ConfirmClose,
    /// Unsaved text of an earlier run: restore or discard it?
    Kept,
    Rename,
    Organize,
    History,
    Filter,
    /// "Recent verwijderd": deleted documents that can be restored or purged.
    Deleted,
    /// "Definitief verwijderen?" for the selected Deleted row.
    ConfirmPurge,
    /// A save met a version that another writer stored: which one stays?
    Conflict,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DocumentTool {
    #[default]
    Write,
    Read,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Focus {
    New,
    Refresh,
    Previous,
    Next,
    Object(usize),
    FileVersions(usize),
    FileOpen(usize),
    FileRead(usize),
    Back,
    Document,
    Save,
    CancelSave,
    KeepEditing,
    SaveAndBack,
    Discard,
    Search,
    Documents,
    Filter,
    Rename,
    Organize,
    History,
    FormInput,
    FormConfirm,
    FormCancel,
    CollectionSlot(usize),
    FilterSlot(usize),
    HistoryVersion(usize),
    RestoreHistory,
    CopyHistory,
    /// Conflict: put the draft on top of the stored version.
    KeepMine,
    /// Conflict: the stored version replaces the draft.
    UseStored,
    Tool,
    ContextMenu,
    RecentlyDeleted,
    DeletedItem(usize),
    /// Deleted footer "Terugzetten": undeletes the selected row.
    RestoreDeleted,
    /// Deleted: ask to delete every listed file for good.
    PurgeAll,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Ready,
    ReadOnly,
    /// Damage may have removed the last saved change (#1862).
    ChangeLost,
    Opened,
    Dirty,
    Saving {
        completed: usize,
        total: usize,
    },
    Saved {
        revision: u64,
    },
    Cancelled,
    Renamed,
    Organized {
        revision: u64,
    },
    Restored {
        revision: u64,
    },
    RestoreRefreshFailed {
        revision: u64,
    },
    NeedsSave,
    PreviewUnavailable,
    /// Only the current version exists.
    NoVersions,
    /// The file changed during the comparison, so nothing was restored.
    ComparedAgain,
    /// The compared version left the history; nothing is proposed in its place.
    VersionGone,
    /// Content search is unavailable: the list shows name matches only.
    SearchNamesOnly,
    /// The text of a damaged protected file is unknown, so it is not in the list.
    DamagedNotSearched,
    /// The system asks the user about a protected file.
    Asking,
    CollectionSavedAssignmentFailed,
    /// The copy is stored; its tags, kind and collection may not be.
    CopySavedAssignmentFailed,
    InputLost,
    ClipboardCopied,
    ClipboardEmpty,
    ClipboardSelection,
    ClipboardTooLong,
    ClipboardUnavailable,
    Failed(Error),
    Deleted,
    Undeleted,
    Purged,
    PurgeRefreshFailed,
    OpenedInSheets,
    /// Sheets still saves its file, so it cannot take another one yet.
    SheetsSaving,
    /// Sheets ended, so it can open nothing until the next start.
    SheetsClosed,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Storage(StorageError),
    Cleanup(nieuw_os_sdk_runtime::Error),
    Accessibility(RenderError),
    InvalidUtf8,
    InvalidInput,
    StaleInput,
    InputEpoch,
    NoFreeObject,
    CounterExhausted,
}
#[derive(Clone, Copy, Debug)]
pub struct InputEnvelope {
    pub epoch: u64,
    pub sequence: u64,
    pub generation: u64,
    pub event: Event,
}

/// What the system asks the user on behalf of Files.
#[derive(Clone, Copy)]
enum Question {
    Restore,
    /// An object that is too damaged to open, and which older version.
    Recover(u64, usize),
    Export,
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub draw_pointer: bool,
    pub high_contrast: bool,
    #[cfg(not(target_os = "none"))]
    pub desktop: Option<&'a crate::desktop::Desktop>,
    pub viewport: Viewport,
    pub generation: u64,
    pub dirty: bool,
    pub screen: Screen,
    pub tool: DocumentTool,
    pub focus: Focus,
    pub status: Status,
    pub objects: &'a [ListEntry],
    pub workspace: &'a Workspace,
    /// The unsaved text that `Screen::Kept` asks about.
    pub kept: Option<&'a Kept>,
    pub list_loaded: bool,
    pub list_scroll: usize,
    pub contents: Option<&'a str>,
    /// The earlier version shown beside `contents`.
    pub proposed: Option<&'a str>,
    pub title: &'a [u8],
    /// The open file is a protected one.
    pub protected: bool,
    /// Displayed committed revision. New drafts have no revision yet.
    pub revision: u64,
    pub caret: usize,
    pub caret_trailing: bool,
    pub anchor: usize,
    pub scroll: usize,
    pub editable: bool,
    pub can_save: bool,
    /// Another writer stored a version: Save asks which one stays.
    pub conflicted: bool,
    pub can_inspect: bool,
    pub saving: bool,
    pub document_dirty: bool,
    /// Application-local close confirmation, distinct from returning to the list.
    pub app_close_requested: bool,
    pub cursor: Option<(u32, u32)>,
    pub document_menu: Option<DocumentMenu>,
    /// This image has Sheets.
    pub sheets: bool,
}

impl View<'_> {
    /// The menu offers Sheets for a plain file with a name of a table that can be
    /// changed: Sheets has no way yet to show that it may only read. It takes the
    /// place of the reading mode, which has its own button above the text.
    pub(crate) fn opens_in_sheets(&self) -> bool {
        let name = self.title;
        self.sheets
            && self.editable
            && !self.protected
            && name.len() > 4
            && name[name.len() - 4..].eq_ignore_ascii_case(b".csv")
    }
    pub(crate) fn history_slots(&self) -> &'static [usize] {
        let Some(stat) = &self.workspace.metadata else {
            return &[];
        };
        let latest = self.screen == Screen::History
            && self.can_inspect
            && !self.protected
            && !self.document_dirty
            && !self.saving
            && self.contents.is_some()
            && self.revision == stat.revision;
        let n = stat.history_count.min(volume_core::HISTORY);
        &[2, 1, crate::workspace::CURRENT][2 - n..2 + usize::from(latest)]
    }

    pub(crate) fn showing_current(&self) -> bool {
        self.workspace.selected_history == crate::workspace::CURRENT
            && self.history_slots().last() == Some(&crate::workspace::CURRENT)
    }

    /// A version is shown to decide on. After a file changed, the person first
    /// chooses the version again: a second click must not replace unseen text.
    #[inline(never)]
    pub(crate) fn can_restore(&self) -> bool {
        self.proposed.is_some() && self.can_save && !self.workspace.choose_again
    }
    pub(crate) fn can_copy_history(&self) -> bool {
        self.screen == Screen::History
            && self.can_restore()
            && !self
                .proposed
                .is_some_and(|text| is_project(text.as_bytes()))
            && !self.protected
            && !self.document_dirty
            && !self.saving
            && self.can_inspect
    }
    /// The button in the place of Save does something.
    pub(crate) fn save_works(&self) -> bool {
        self.can_save || self.conflicted
    }
    pub(crate) fn can_use_stored(&self) -> bool {
        self.conflicted && self.proposed.is_some()
    }
    /// A draft that was never saved is not a change of the file that took its place.
    pub(crate) fn can_keep_mine(&self) -> bool {
        self.can_use_stored() && self.revision != 0
    }
    pub(crate) fn menu_enabled(&self, index: usize) -> bool {
        match index {
            2 => self.can_save,
            4 => self.can_save && !self.saving && self.revision != 0,
            5 => self.menu_enabled(4) && !self.protected,
            1 => !self.opens_in_sheets() || self.revision != 0,
            0 | 3 => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum AppClose {
    None,
    Confirm,
    Saving,
    Ready,
}

/// App-local logical geometry; no input or storage authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentMenu {
    pub bounds: Rect,
    pub selected: usize,
}
impl DocumentMenu {
    /// Rows 0-1 span the menu; then Opslaan (2) left of Dupliceren (5) and
    /// Verwijderen (4) left of Annuleren (3), so six items fit the 208 px menu
    /// at 240 px heights.
    pub fn item(self, index: usize) -> Rect {
        let width = self.bounds.width - 20;
        let half = (width - design::BUTTON_GAP) / 2;
        Rect {
            x: self.bounds.x
                + 10
                + if matches!(index, 3 | 5) {
                    width - half
                } else {
                    0
                },
            y: self.bounds.y + 10 + [0, 1, 2, 3, 3, 2][index] * design::ROW_PITCH,
            width: if index >= 2 { half } else { width },
            height: design::ROW_HEIGHT,
        }
    }
}
/// Keyboard order of the document menu items: visual reading order.
/// The enabled controls of one screen in reading order, for Tab.
struct TabStops {
    stops: [Focus; PER_DOMAIN + 12],
    count: usize,
}
impl TabStops {
    #[inline(never)]
    fn add(&mut self, focus: Focus, enabled: bool) {
        if enabled {
            self.stops[self.count] = focus;
            self.count += 1;
        }
    }
}
/// New lines follow the most frequent ending. Ties prefer LF, then CRLF.
#[inline(never)]
fn line_ending(contents: &str, range: Range<usize>) -> &'static str {
    let (mut lf, mut crlf, mut cr) = (0, 0, 0);
    let mut after_cr = false;
    for byte in contents.bytes() {
        match byte {
            b'\r' => cr += 1,
            b'\n' if after_cr => {
                cr -= 1;
                crlf += 1;
            }
            b'\n' => lf += 1,
            _ => {}
        }
        after_cr = byte == b'\r';
    }
    // A new CR beside an existing LF (or vice versa) would add no line.
    let bytes = contents.as_bytes();
    if lf >= cr {
        if lf >= crlf && bytes.get(range.start.wrapping_sub(1)) != Some(&b'\r') {
            return "\n";
        }
    } else if cr > crlf && bytes.get(range.end) != Some(&b'\n') {
        return "\r";
    }
    "\r\n"
}

/// The disk holds data that is not ours (#1209); the service refuses everything.
const FOREIGN: Error = Error::Storage(StorageError::Service(volume_core::Status::Foreign));
/// A list refused for these reasons means that there is no usable volume.
fn unusable(error: StorageError) -> bool {
    use volume_core::Status as V;
    matches!(
        error,
        StorageError::Service(
            V::Foreign
                | V::Newer
                | V::NoDevice
                | V::Io
                | V::Corrupt
                | V::RemountRefused
                | V::Quarantined
        )
    )
}
/// The volume service gave no answer that a list can be read from.
fn silent(error: StorageError) -> bool {
    matches!(
        error,
        StorageError::Closed
            | StorageError::Interrupted { .. }
            | StorageError::Service(volume_core::Status::Unknown)
    )
}
const MENU_ORDER: [usize; 6] = [0, 1, 2, 5, 4, 3];

// Keyboard events carry physical US keys. Fold the non-ASCII initials
// in the language pack to their unaccented or phonetic key.
fn menu_initial(label: &str) -> char {
    const KEYS: &[(char, char)] = &[
        ('Å', 'A'),
        ('Α', 'A'),
        ('Ά', 'A'),
        ('Č', 'C'),
        ('Ч', 'C'),
        ('Δ', 'D'),
        ('Д', 'D'),
        ('É', 'E'),
        ('Ε', 'E'),
        ('Ħ', 'H'),
        ('Í', 'I'),
        ('Į', 'I'),
        ('И', 'I'),
        ('Ö', 'O'),
        ('О', 'O'),
        ('П', 'P'),
        ('Ș', 'S'),
        ('Σ', 'S'),
        ('З', 'Z'),
    ];
    let initial = label.chars().next().unwrap_or_default();
    if !initial.is_ascii() {
        for &(letter, key) in KEYS {
            if letter == initial {
                return key;
            }
        }
    }
    initial
}
/// The controls that need no index or state to find the one from the other.
const CONTROLS: &[(SemanticId, Focus)] = &[
    (SemanticId::NewDocument, Focus::New),
    (SemanticId::Refresh, Focus::Refresh),
    (SemanticId::PreviousPage, Focus::Previous),
    (SemanticId::NextPage, Focus::Next),
    (SemanticId::Back, Focus::Back),
    (SemanticId::Save, Focus::Save),
    (SemanticId::SaveAndBack, Focus::SaveAndBack),
    (SemanticId::KeepEditing, Focus::KeepEditing),
    (SemanticId::Discard, Focus::Discard),
    (SemanticId::LibrarySearch, Focus::Search),
    (SemanticId::Documents, Focus::Documents),
    (SemanticId::CollectionFilter, Focus::Filter),
    (SemanticId::Rename, Focus::Rename),
    (SemanticId::Organize, Focus::Organize),
    (SemanticId::History, Focus::History),
    (SemanticId::FormInput, Focus::FormInput),
    (SemanticId::FormConfirm, Focus::FormConfirm),
    (SemanticId::FormCancel, Focus::FormCancel),
    (SemanticId::RestoreHistory, Focus::RestoreHistory),
    (SemanticId::DuplicateDocument, Focus::CopyHistory),
    (SemanticId::KeepMine, Focus::KeepMine),
    (SemanticId::UseStored, Focus::UseStored),
    (SemanticId::DocumentTool, Focus::Tool),
    (SemanticId::DocumentMenu, Focus::ContextMenu),
    (SemanticId::RecentlyDeleted, Focus::RecentlyDeleted),
    (SemanticId::RestoreDeleted, Focus::RestoreDeleted),
    (SemanticId::PurgeAll, Focus::PurgeAll),
];

#[derive(Clone, Copy, Debug, Default)]
pub struct PaintDamage {
    content: Option<Rect>,
    status: Option<Rect>,
}
impl PaintDamage {
    pub fn intersects(self, x: u32, y: u32, width: u32, height: u32) -> bool {
        let tile = Rect {
            x,
            y,
            width,
            height,
        };
        self.content.is_some_and(|rect| rect.intersects(tile))
            || self.status.is_some_and(|rect| rect.intersects(tile))
    }
    fn include(&mut self, rect: Rect) {
        self.content = Some(match self.content {
            None => rect,
            Some(old) => {
                let x = old.x.min(rect.x);
                let y = old.y.min(rect.y);
                Rect {
                    x,
                    y,
                    width: (old.x + old.width).max(rect.x + rect.width) - x,
                    height: (old.y + old.height).max(rect.y + rect.height) - y,
                }
            }
        });
    }
}

enum LibraryChange {
    Delete(usize),
    DeleteLoaded,
    Restore(usize),
    Purge,
}

pub struct Controller<'a, T> {
    defer_changes: bool,
    change: Option<(u64, LibraryChange)>,
    draw_pointer: bool,
    high_contrast: bool,
    /// Last system high-contrast value from the compositor, if any.
    system_contrast: Option<bool>,
    #[cfg(not(target_os = "none"))]
    desktop: Option<crate::desktop::Desktop>,
    document: DocumentSession<'a, T>,
    editable: bool,
    /// The window may never write, whatever the disk says.
    read_only: bool,
    viewport: Viewport,
    screen: Screen,
    tool: DocumentTool,
    focus: Focus,
    status: Status,
    /// Ready, ReadOnly or why the disk cannot be used: what a cleared notice
    /// returns to.
    idle_status: Status,
    objects: [ListEntry; PER_DOMAIN],
    unfiltered: [ListEntry; PER_DOMAIN],
    unfiltered_count: usize,
    workspace: Workspace,
    object_count: usize,
    list_loaded: bool,
    list_scroll: usize,
    // One clean Files visit, scoped to this volume connection. No content or rights.
    place: Option<(u64, u64)>,
    /// Leaving the versions goes back to the list.
    versions_from_list: bool,
    caret: usize,
    caret_trailing: bool,
    anchor: usize,
    scroll: usize,
    generation: u64,
    dirty: bool,
    paint_damage: PaintDamage,
    render_exhausted: bool,
    input_epoch: u64,
    awaiting_input: bool,
    last_input: u64,
    cancelled_through: u64,
    focus_generation: u64,
    cursor: Option<(u32, u32)>,
    dragging: bool,
    pressed: Option<Focus>,
    /// Where the pointer was when the save question opened. A press there may be
    /// the second click of a double click on what the question replaced.
    question_at: Option<(u32, u32)>,
    back_after_save: bool,
    app_close: AppClose,
    /// A copy is stored, and only the answer about its groups was lost.
    copy_stored: bool,
    document_menu: Option<DocumentMenu>,
    sheets: bool,
    /// What init must pass on to an app.
    handover: Option<Notice>,
    /// The open table and the offer that may still be waiting for a save.
    in_sheets: Option<(u64, bool)>,
    offered: Option<(u64, bool)>,
    awaiting_table: bool,
    renew_after_save: bool,
    menu_pressed: Option<usize>,
    /// A menu or accent command owns the key until release, including repeats.
    consumed_keys: [bool; 256],
    pending_accent: Option<u8>,
    /// Reset both directions whenever other draft bytes are loaded.
    history: History,
    /// The question of the system that waits for an answer.
    asking: Option<(u32, Question)>,
}

impl<'a, T: Transport> Controller<'a, T> {
    pub fn new(
        session: VolumeSession<T>,
        mode: EditMode,
        buffers: Buffers<'a>,
        viewport: Viewport,
        input_epoch: u64,
    ) -> Result<Self, Error> {
        // Construct DocumentSession first: it owns cleanup on invalid buffers.
        let mut document = DocumentSession::new(session, mode, buffers).map_err(Error::Storage)?;
        if input_epoch == 0 {
            let _ = document.close();
            return Err(Error::InputEpoch);
        }
        Ok(Self {
            draw_pointer: true,
            high_contrast: false,
            system_contrast: None,
            #[cfg(not(target_os = "none"))]
            desktop: None,
            document,
            editable: mode == EditMode::ReadWrite,
            read_only: mode != EditMode::ReadWrite,
            viewport,
            screen: Screen::Material,
            tool: DocumentTool::Write,
            focus: if mode == EditMode::ReadWrite {
                Focus::New
            } else {
                Focus::Refresh
            },
            status: if mode == EditMode::ReadWrite {
                Status::Ready
            } else {
                Status::ReadOnly
            },
            idle_status: if mode == EditMode::ReadWrite {
                Status::Ready
            } else {
                Status::ReadOnly
            },
            objects: [ListEntry::EMPTY; PER_DOMAIN],
            unfiltered: [ListEntry::EMPTY; PER_DOMAIN],
            unfiltered_count: 0,
            workspace: Workspace::new(),
            object_count: 0,
            list_loaded: false,
            list_scroll: 0,
            place: None,
            versions_from_list: false,
            caret: 0,
            caret_trailing: false,
            anchor: 0,
            scroll: 0,
            generation: 1,
            dirty: true,
            paint_damage: PaintDamage {
                content: Some(viewport.bounds()),
                status: None,
            },
            render_exhausted: false,
            input_epoch,
            awaiting_input: false,
            defer_changes: false,
            change: None,
            last_input: 0,
            cancelled_through: 0,
            focus_generation: 0,
            cursor: None,
            dragging: false,
            pressed: None,
            question_at: None,
            back_after_save: false,
            app_close: AppClose::None,
            copy_stored: false,
            document_menu: None,
            sheets: false,
            handover: None,
            in_sheets: None,
            offered: None,
            awaiting_table: false,
            renew_after_save: false,
            menu_pressed: None,
            consumed_keys: [false; 256],
            pending_accent: None,
            history: History::default(),
            asking: None,
        })
    }

    /// Files works without this. The choice of protected files then does not
    /// exist.
    pub fn attach_projects(&mut self, client: byuf_client::Client<T>) {
        self.document.attach_projects(client);
        self.workspace.protected = true;
    }

    /// The project service ended, or was started again. An open text stays, a save
    /// and a question of the old one are over, and the list is read again.
    pub fn replace_projects(&mut self, client: byuf_client::Client<T>) -> Result<(), Error> {
        let saving = self.document.is_saving();
        let gone = client.is_gone();
        let settled = self.document.replace_projects(client);
        self.workspace.protected = true;
        let asked = self.asking.take().is_some();
        if self.replaced(saving, settled)? {
            return Ok(());
        }
        if self.document.is_project() && !self.document.is_saving() {
            self.update_edit_status();
            // Without this, a save or a question would end without a word.
            if (gone || asked) && !matches!(self.status, Status::Failed(_)) {
                self.status = Status::Failed(Error::Storage(StorageError::ProjectsUnavailable));
            }
        }
        self.invalidate()
    }
    /// Again after `replace_projects` failed. The screen changes only on success.
    pub fn settle_projects(&mut self) -> Result<(), Error> {
        if !self.document.is_project() || !self.document.is_uncertain() {
            return Ok(());
        }
        self.document.settle_projects().map_err(Error::Storage)?;
        self.update_edit_status();
        self.invalidate()
    }
    /// This image has Sheets as the first app that can open a document.
    pub fn offer_sheets(&mut self) {
        self.sheets = true;
    }
    /// The document that an app got the right to, once.
    pub fn take_handover(&mut self) -> Option<Notice> {
        if self.renew_after_save && !self.renewal_blocked() {
            self.renew_after_save = false;
            self.give_again();
        }
        self.handover.take()
    }
    /// The document belongs to an app from here on; `handed_over` takes it away.
    pub fn hands_over(&self) -> bool {
        self.handover.is_some() || (self.renew_after_save && !self.renewal_blocked())
    }
    /// Whether init got the notice. Without it no app would use the right.
    pub fn handed_over(&mut self, notice: Notice, sent: bool) -> Result<(), Error> {
        if notice.again {
            // Nothing changes on the screen here; without the notice Sheets says it.
            return if sent {
                Ok(())
            } else {
                self.document
                    .end_in_app(notice.app.into(), notice.object, notice.revision)
                    .map_err(|e| self.storage_failed(e))
            };
        }
        if sent {
            let grant = Some((notice.object, self.editable));
            // The first table may have been deleted or offered again. Keep
            // the other candidate until Sheets confirms which one it holds.
            let other = self
                .in_sheets
                .filter(|(open, _)| *open != notice.object)
                .or(self.offered.filter(|(open, _)| *open != notice.object));
            self.in_sheets = other.or(grant);
            self.offered = other.and(grant);
            self.awaiting_table = false;
            // Not two editors of one file, and no old copy that stays here.
            self.document
                .release()
                .map_err(|e| self.storage_failed(e))?;
            // Files no longer owns this draft or its return position.
            self.place = None;
            self.workspace.metadata = None;
            self.history.clear();
            self.request_back()?;
            self.status = Status::OpenedInSheets;
        } else {
            self.document
                .end_in_app(notice.app.into(), notice.object, notice.revision)
                .map_err(|e| self.storage_failed(e))?;
            self.status = Status::SheetsClosed;
        }
        self.invalidate()
    }
    fn open_in_sheets(&mut self) -> Result<(), Error> {
        if self.document.is_dirty() {
            self.status = Status::NeedsSave;
            return self.invalidate();
        }
        let (object, revision) = self
            .document
            .draft()
            .map(|d| (d.object, d.loaded_revision))
            .ok_or(Error::InvalidInput)?;
        match self
            .document
            .open_in_app(0, object, revision, self.editable)
        {
            Ok(()) => {
                self.handover = Some(Notice {
                    app: 0,
                    object,
                    revision,
                    again: false,
                });
            }
            // It has two files already: the one that it saves and the next one.
            Err(StorageError::Service(volume_core::Status::Busy)) => {
                self.status = Status::SheetsSaving;
            }
            // Here this says that the app ended, not that Files lost the volume.
            Err(StorageError::Service(volume_core::Status::Access)) => {
                // The person can open it again, so the menu keeps the offer.
                self.status = Status::SheetsClosed;
            }
            Err(error) => return Err(self.storage_failed(error)),
        }
        self.invalidate()
    }

    /// A confirmation can select a grant Files already gave, never create a new one.
    pub fn sheets_holds(&mut self, object: u64, epoch: u64) {
        if epoch != self.document.volume_epoch() {
            return;
        }
        if self.offered.is_some_and(|(open, _)| open == object) {
            self.in_sheets = self.offered.take();
        }
        if self.awaiting_table && self.in_sheets.is_some_and(|(open, _)| open == object) {
            self.awaiting_table = false;
            self.offered = None;
            self.give_again();
        }
    }

    // A project save keeps its channel. A local edit blocks only its own grant.
    fn renewal_blocked(&self) -> bool {
        self.document.is_saving()
            || self
                .in_sheets
                .is_some_and(|(object, _)| self.document.has_unsaved_changes(object))
    }

    /// The new service knows no right. The person opened this document in Sheets, so
    /// Sheets gets it again; when that fails, Sheets asks the person to open it.
    fn give_again(&mut self) {
        let Some((object, write)) = self.in_sheets else {
            return;
        };
        if self.renewal_blocked() {
            self.renew_after_save = true;
            return;
        }
        match self.document.open_in_app_again(0, object, write) {
            Ok(revision) => {
                self.handover = Some(Notice {
                    app: 0,
                    object,
                    revision,
                    again: true,
                });
            }
            Err(StorageError::Service(
                volume_core::Status::Access | volume_core::Status::NotFound,
            )) => self.in_sheets = None,
            Err(_) => {}
        }
    }

    /// A service was replaced. True when the list was read again.
    fn replaced(&mut self, saving: bool, settled: Result<(), StorageError>) -> Result<bool, Error> {
        if saving && !self.document.is_saving() {
            self.back_after_save = false;
            self.app_close = AppClose::None;
        }
        if let Err(error) = settled {
            return Err(self.storage_failed(error));
        }
        let list = self.screen == Screen::Material && !self.document.is_saving();
        if list {
            self.refresh()?;
        }
        Ok(list)
    }

    /// Keep the draft and any unresolved save while storage is unavailable.
    pub fn volume_ended(&mut self) {
        self.place = None;
        self.renew_after_save = false;
        let saving = self.document.is_saving();
        self.document.disconnect_volume();
        if !self.document.is_project() {
            let _ = self.replaced(saving, Err(StorageError::Closed));
        }
    }

    /// Before the first frame, keep New unavailable while the volume mounts.
    pub fn wait_for_initial_list(&mut self) {
        self.editable = false;
        self.focus = Focus::Refresh;
    }

    /// Activate the original link without replacing the open document or its grants.
    pub fn activate_volume(
        &mut self,
        epoch: u64,
        service: u64,
        send: nieuw_os_sdk_runtime::SendEndpoint,
        receive: nieuw_os_sdk_runtime::ReceiveEndpoint,
    ) -> Result<(), StorageError> {
        self.document.activate_volume(epoch, service, send, receive)
    }

    /// The storage service was started again. An open text stays, and the disk
    /// decides whether a save without an answer was stored.
    pub fn replace_volume(&mut self, session: VolumeSession<T>) -> Result<(), Error> {
        self.place = None;
        self.renew_after_save = false;
        self.awaiting_table = self.offered.is_some();
        let saving = self.document.is_saving();
        let settled = self.document.replace_volume(session);
        self.volume_result(saving, settled)
    }

    /// Retry the read of an unconfirmed save on the replacement connection.
    pub fn settle_volume(&mut self) -> Result<(), Error> {
        if !self.document.is_uncertain() || self.document.is_project() {
            return Ok(());
        }
        self.document.settle_volume().map_err(Error::Storage)?;
        self.volume_result(false, Ok(()))
    }

    fn volume_result(
        &mut self,
        saving: bool,
        settled: Result<(), StorageError>,
    ) -> Result<(), Error> {
        if settled.is_ok() && !self.awaiting_table {
            self.give_again();
        }
        if self.replaced(saving, settled)? {
            return Ok(());
        }
        if !self.document.is_saving() {
            self.update_edit_status();
        }
        self.invalidate()
    }

    #[inline(never)]
    fn opened_entry(&self, row: &ListEntry) -> bool {
        self.place == Some((row.object, row.revision))
    }

    fn invalidate(&mut self) -> Result<(), Error> {
        // Restoring can leave gaps. Bind both paint and SEM1 to the stored numbers.
        if self.screen == Screen::History {
            if let Some(stat) = &self.workspace.metadata {
                let latest = &mut self.workspace.history_labels[crate::workspace::CURRENT - 1];
                *latest = crate::render::RevisionLabel::new();
                latest.revision(stat.revision);
                for (label, entry) in self
                    .workspace
                    .history_labels
                    .iter_mut()
                    .zip(&stat.history)
                    .take(stat.history_count)
                {
                    *label = crate::render::RevisionLabel::new();
                    label.revision(entry.revision);
                }
            }
        }
        // SEM1 borrows its strings from the immutable view. Bind this one to
        // the current list snapshot without opening or reading a document.
        self.workspace.uncertain = self.document.is_uncertain();
        self.workspace.file_detail = if self.screen == Screen::Material
            && self.list_loaded
            && !self.workspace.detail_needs_refresh
        {
            self.list_layout()
                .detail_index(
                    self.focus,
                    self.list_scroll,
                    &self.workspace,
                    &self.objects[..self.object_count],
                )
                .and_then(|i| self.objects[..self.object_count].get(i))
                .map(|row| {
                    // The row and the detail actions select the same list entry.
                    let preview = (matches!(
                        self.focus,
                        Focus::Object(_)
                            | Focus::FileVersions(_)
                            | Focus::FileOpen(_)
                            | Focus::FileRead(_)
                    ) || (matches!(self.focus, Focus::Search)
                        && self.workspace.returned_hit))
                        && self.workspace.filter != ListFilter::Projects
                        && self.opened_entry(row);
                    (
                        row.object,
                        row.revision,
                        crate::render::file_metadata(row.revision, self.workspace.size(row)).0,
                        preview,
                    )
                })
        } else {
            None
        };
        if (matches!(
            self.focus,
            Focus::FileVersions(_) | Focus::FileOpen(_) | Focus::FileRead(_)
        ) && self.workspace.file_detail.is_none())
            || (self.focus == Focus::Documents && !self.workspace.can_return_to_documents())
        {
            self.focus = Focus::Refresh;
            self.pressed = None;
        }
        self.paint_damage = PaintDamage {
            content: Some(self.viewport.bounds()),
            status: None,
        };
        self.invalidate_generation()
    }
    fn invalidate_generation(&mut self) -> Result<(), Error> {
        if self.pending_accent.is_some()
            && (!self.document_input_context() || self.tool == DocumentTool::Read)
        {
            self.pending_accent = None;
        }
        self.dirty = true;
        let Some(next) = self.generation.checked_add(1) else {
            self.render_exhausted = true;
            return Err(Error::CounterExhausted);
        };
        self.generation = next;
        Ok(())
    }
    #[inline(never)]
    fn storage_failed(&mut self, error: StorageError) -> Error {
        // During the initial mount the library is still loading, not saving.
        if error == StorageError::Busy && !self.list_loaded && !self.document.is_saving() {
            return Error::Storage(error);
        }
        self.failed(Error::Storage(error))
    }
    fn failed(&mut self, error: Error) -> Error {
        self.place = None;
        if self.document.is_closed()
            || matches!(
                error,
                Error::Storage(
                    StorageError::Closed | StorageError::Service(volume_core::Status::Access)
                )
            )
        {
            self.forget_library();
        }
        if !self.document.is_saving() {
            let can_save = self.can_save();
            if matches!(self.focus, Focus::CancelSave)
                || (!can_save && matches!(self.focus, Focus::Save | Focus::SaveAndBack))
            {
                self.focus = Focus::Document;
            } else if !can_save && matches!(self.focus, Focus::RestoreHistory | Focus::CopyHistory)
            {
                self.focus = Focus::FormCancel;
            } else if matches!(self.focus, Focus::SaveAndBack)
                && !matches!(self.screen, Screen::ConfirmClose | Screen::Kept)
            {
                // SaveAndBack exists only in these two dialogs; keep focus on a
                // control of the current screen so Enter/typing stay live.
                self.focus = Focus::Save;
            }
        }
        let restart = matches!(
            error,
            Error::Storage(StorageError::Service(
                volume_core::Status::RemountRefused | volume_core::Status::Quarantined
            ))
        );
        if restart {
            // The session closes with this answer, so no later one says it.
            self.idle_status = Status::Failed(error);
        }
        let closed = Error::Storage(StorageError::Closed);
        self.status = match self.idle_status {
            _ if self.document.is_uncertain() => self.uncertain_status(),
            // A restart would lose this text.
            _ if self.document.is_dirty() && (restart || error == closed) => Status::Failed(closed),
            // The session closes after some of these answers: keep the reason.
            Status::Failed(_) if error == closed => self.idle_status,
            _ => Status::Failed(error),
        };
        // A repaint or a local name filter must not revive pre-error metadata.
        self.workspace.detail_needs_refresh = true;
        // Counter exhaustion must never clear outstanding repaint work.
        let _ = self.invalidate();
        error
    }
    pub fn document(&self) -> &DocumentSession<'a, T> {
        &self.document
    }
    /// Explicit endpoint cleanup only after the caller has dealt with dirty
    /// work. No hidden commit, abort or discard occurs in this function/drop.
    pub fn close_clean(&mut self) -> Result<(), Error> {
        if self.dismiss_document_menu() {
            self.invalidate()?;
        }
        if self.document.is_saving() {
            return Err(self.failed(Error::Storage(StorageError::Busy)));
        }
        if self.document.is_dirty() {
            return Err(self.failed(Error::Storage(StorageError::UnsavedChanges)));
        }
        self.history.clear();
        // What stays behind is the same text, or the next start asks about it.
        let _ = self.document.forget_kept();
        self.document
            .close()
            .map_err(|e| self.failed(Error::Cleanup(e)))?;
        self.forget_library();
        self.invalidate()
    }
    #[inline(never)]
    fn can_save(&self) -> bool {
        self.view().can_save
    }
    #[inline(never)]
    fn contents(&self) -> Option<&str> {
        core::str::from_utf8(self.document.draft()?.contents).ok()
    }
    /// The document session works, and nothing about the stored file is unknown.
    #[inline(never)]
    fn sound(&self) -> bool {
        !self.document.is_uncertain()
            && !self.document.is_conflicted()
            && !self.document.is_closed()
    }
    /// The displayed generation, without inspecting the draft while the app is idle.
    pub fn presented_generation(&self) -> Option<u64> {
        (!self.dirty).then_some(self.generation)
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn toggle_high_contrast(&mut self) -> Result<(), Error> {
        self.set_high_contrast(!self.high_contrast)
    }

    pub fn editable(&self) -> bool {
        self.editable
            && (matches!(
                self.screen,
                Screen::Material | Screen::Deleted | Screen::ConfirmPurge
            ) || self.tool == DocumentTool::Write)
    }

    #[inline(never)]
    fn file_actions(&self, layout: &Layout) -> Option<[crate::render::FileAction; 3]> {
        layout.file_actions(&self.view())
    }

    pub fn view(&self) -> View<'_> {
        let draft = self.document.draft();
        let contents = draft.and_then(|d| core::str::from_utf8(d.contents).ok());
        let can_inspect = draft.is_some() && self.sound();
        let writable_text = self.editable && can_inspect && contents.is_some();
        View {
            draw_pointer: self.draw_pointer,
            high_contrast: self.high_contrast,
            #[cfg(not(target_os = "none"))]
            desktop: self.desktop.as_ref(),
            viewport: self.viewport,
            generation: self.generation,
            dirty: self.dirty,
            screen: self.screen,
            tool: self.tool,
            focus: self.focus,
            status: self.status,
            objects: &self.objects[..self.object_count],
            workspace: &self.workspace,
            kept: self.document.kept(),
            list_loaded: self.list_loaded,
            list_scroll: self.list_scroll,
            contents,
            proposed: self.document.viewed_history(),
            title: draft.map_or(&[], |d| d.name),
            protected: self.document.is_project(),
            // Do not display a reused slot's private CAS base as the new
            // document's revision, or enable Delete before its first commit.
            revision: draft
                .filter(|_| self.document.has_saved_document())
                .map_or(0, |d| d.loaded_revision),
            caret: self.caret,
            caret_trailing: self.caret_trailing,
            anchor: self.anchor,
            scroll: self.scroll,
            editable: self.editable(),
            conflicted: self.editable
                && self.tool == DocumentTool::Write
                && self.document.is_conflicted()
                && !self.document.is_project()
                && contents.is_some(),
            can_save: self.screen == Screen::Kept
                || writable_text
                    && (!matches!(
                        self.screen,
                        Screen::Editor | Screen::ConfirmClose | Screen::History
                    ) || self.tool == DocumentTool::Write),
            can_inspect,
            saving: self.document.is_saving(),
            document_dirty: self.document.is_dirty(),
            app_close_requested: matches!(self.app_close, AppClose::Confirm | AppClose::Saving),
            cursor: self.cursor,
            document_menu: self.document_menu,
            sheets: self.sheets,
        }
    }
    /// Presentation only: does not change input, document or storage authority.
    /// The caller owns authenticated settings routing; no key event is emitted.
    pub fn set_high_contrast(&mut self, enabled: bool) -> Result<(), Error> {
        if self.high_contrast != enabled {
            self.high_contrast = enabled;
            self.invalidate()?;
        }
        Ok(())
    }

    /// The compositor's system high-contrast setting. A local toggle
    /// (`set_high_contrast`) lasts until the system value changes: a repeated
    /// identical value keeps it, a different value replaces it.
    pub fn system_appearance(&mut self, high_contrast: bool) -> Result<(), Error> {
        self.system_theme(high_contrast, self.workspace.light)
    }

    /// Apply a confirmed compositor theme as one presentation change. Keep a
    /// local contrast override until the system contrast setting itself changes.
    pub fn system_theme(&mut self, high_contrast: bool, light: bool) -> Result<(), Error> {
        self.system_look(high_contrast, light, self.viewport.text_percent)
    }

    /// Reflow the open document without replacing its draft, selection or input binding.
    pub fn system_look(
        &mut self,
        high_contrast: bool,
        light: bool,
        percent: u16,
    ) -> Result<(), Error> {
        let percent = percent.clamp(100, 200);
        let resized = self.viewport.text_percent != percent;
        if resized {
            self.viewport.text_percent = percent;
            self.end_press();
            if matches!(self.screen, Screen::History | Screen::Conflict) {
                self.compare(self.workspace.comparison.top);
            }
            self.ensure_caret();
        }
        let previous = self.high_contrast;
        if self.system_contrast != Some(high_contrast) {
            self.system_contrast = Some(high_contrast);
            self.high_contrast = high_contrast;
        }
        let repaint = resized
            || previous != self.high_contrast
            || (!self.high_contrast && self.workspace.light != light);
        self.workspace.light = light;
        if repaint {
            self.reveal_focus()?;
        }
        Ok(())
    }

    /// Take the words of another language and draw all of it again. Open text,
    /// the selection and unsaved changes stay as they are.
    pub fn set_language(&mut self, tag: Option<&str>) -> Result<(), Error> {
        if nieuw_os_graphics::text::labels::set_language(tag) {
            self.workspace.localize_space();
            if matches!(self.screen, Screen::History | Screen::Conflict) {
                self.compare(self.workspace.comparison.top);
            }
            if self.workspace.purge_all.is_some() {
                self.workspace.mark_purge_all();
            }
            self.invalidate()?;
        }
        Ok(())
    }

    /// The validated native adapter enables this only when a separate compositor
    /// draws the system cursor. Local hover/input state is preserved.
    pub fn set_compositor_cursor(&mut self, enabled: bool) -> Result<(), Error> {
        let draw_pointer = !enabled;
        if self.draw_pointer != draw_pointer {
            self.draw_pointer = draw_pointer;
            self.invalidate()?;
        }
        Ok(())
    }
    pub fn presented(&mut self, generation: u64, display_epoch: u64) -> bool {
        if !self.render_exhausted
            && generation == self.generation
            && display_epoch == self.viewport.epoch()
        {
            self.dirty = false;
            self.paint_damage = PaintDamage::default();
            true
        } else {
            false
        }
    }
    pub fn paint_damage(&self) -> PaintDamage {
        self.paint_damage
    }
    fn desktop_overlay(&self) -> bool {
        #[cfg(not(target_os = "none"))]
        {
            self.desktop.as_ref().is_some_and(|d| d.overlay())
        }
        #[cfg(target_os = "none")]
        {
            false
        }
    }

    /// Only for host tests of the preview screens. This does not revoke document caps or
    /// protect data; secure login requires an independent native session broker.
    #[cfg(not(target_os = "none"))]
    pub fn enable_vm_desktop(&mut self) -> Result<(), Error> {
        if self.document.is_dirty() || self.document.is_saving() {
            return Err(Error::InvalidInput);
        }
        self.desktop = Some(crate::desktop::Desktop::new());
        self.dismiss_document_menu();
        self.invalidate()
    }
    #[cfg(not(target_os = "none"))]
    fn desktop_action(&mut self, action: crate::desktop::Action) -> Result<(), Error> {
        if action == crate::desktop::Action::OpenMaterial {
            self.screen = Screen::Material;
            self.focus = self.first_focus();
            self.refresh()?;
        }
        self.invalidate()
    }
    pub fn resize(&mut self, viewport: Viewport) -> Result<(), Error> {
        self.dismiss_document_menu();
        self.viewport = Viewport {
            text_percent: self.viewport.text_percent,
            ..viewport
        };
        #[cfg(not(target_os = "none"))]
        if let Some(desktop) = &mut self.desktop {
            desktop.cancel_pointer();
        }
        self.end_press();
        self.cursor = self
            .cursor
            .filter(|(x, y)| *x < viewport.width() && *y < viewport.height());
        if matches!(self.screen, Screen::Deleted | Screen::ConfirmPurge) {
            // Keep the action target visible, even when focus is on a button.
            let focus = self.focus;
            self.focus_deleted(self.workspace.selected_deleted);
            let mut retain = !matches!(focus, Focus::Previous | Focus::Next);
            if !retain {
                self.workspace_controls(|control, _, enabled| {
                    retain |= control == focus && enabled;
                });
            }
            if retain {
                self.focus = focus;
            }
        }
        if matches!(self.screen, Screen::History | Screen::Conflict) {
            self.compare(self.workspace.comparison.top);
        }
        self.ensure_caret();
        self.invalidate()
    }
    /// The native adapter may call this only after independently obtaining and
    /// authenticating a fresh input-service epoch and fresh endpoint grants.
    /// This changes no capabilities and proves no device reset by itself. The
    /// document session/buffers, draft, selection and display epoch survive.
    /// Old PEEK/ACK work belongs to the old endpoint pair and must be closed by
    /// the adapter, never resent to the newly bound service.
    pub fn rebind_input(&mut self, new_epoch: u64) -> Result<(), Error> {
        self.resize_input(new_epoch)?;
        self.awaiting_input = true;
        if self.sound() {
            self.status = Status::InputLost;
        }
        Ok(())
    }
    /// The same endpoints under a later epoch, for another window size. The queue keeps
    /// what was typed, so nothing is lost and the status stays.
    pub fn resize_input(&mut self, new_epoch: u64) -> Result<(), Error> {
        if new_epoch == 0 || new_epoch == self.input_epoch {
            return Err(Error::InputEpoch);
        }
        self.dismiss_document_menu();
        #[cfg(not(target_os = "none"))]
        if let Some(desktop) = &mut self.desktop {
            desktop.cancel_input();
        }
        self.pending_accent = None;
        self.input_epoch = new_epoch;
        self.last_input = 0;
        self.cancelled_through = 0;
        self.focus_generation = 0;
        self.end_press();
        self.cursor = None;
        self.invalidate()
    }
    /// Pointer left the assigned surface or its pointer stream was cancelled.
    /// This changes no keyboard focus, input epoch/generation, selection, draft
    /// or storage status. A held button on reentry cannot create a new press;
    /// the adapter passes only actual source changed/down bits, never clamped
    /// outside coordinates or a synthetic press.
    pub fn cancel_pointer(&mut self) -> Result<(), Error> {
        if self.clear_pointer() {
            self.invalidate()
        } else {
            Ok(())
        }
    }
    /// The input service stopped. Clears pointer state like `cancel_pointer`,
    /// but always starts a new frame so the caller's InputLost banner also
    /// appears on an idle view (#537). Focus, selection and draft are unchanged.
    pub fn input_lost(&mut self) -> Result<(), Error> {
        self.pending_accent = None;
        self.clear_pointer();
        self.invalidate()
    }
    /// Drops press, drag, cursor and menu press; true when any was active.
    fn clear_pointer(&mut self) -> bool {
        #[cfg(not(target_os = "none"))]
        if let Some(desktop) = &mut self.desktop {
            desktop.cancel_pointer();
        }
        let active = self.dragging
            || self.pressed.is_some()
            || self.cursor.is_some()
            || self.menu_pressed.is_some();
        self.menu_pressed = None;
        self.end_press();
        self.cursor = None;
        active
    }
    pub fn refresh(&mut self) -> Result<(), Error> {
        self.workspace.clear_space();
        self.pressed = None;
        if matches!(
            self.focus,
            Focus::FileVersions(_) | Focus::FileOpen(_) | Focus::FileRead(_)
        ) {
            // A refreshed slot may refer to a different object or revision.
            self.focus = Focus::Refresh;
        }
        let mut objects = [ListEntry::EMPTY; PER_DOMAIN];
        match self
            .document
            .list_filtered(self.workspace.filter, &mut objects)
        {
            Ok(count) => {
                if matches!(self.idle_status, Status::Failed(_)) {
                    // The volume opened after all.
                    self.editable = !self.read_only;
                    self.idle_status = if self.read_only {
                        Status::ReadOnly
                    } else {
                        Status::Ready
                    };
                    self.status = self.idle_status;
                } else if !self.document.is_dirty()
                    && matches!(self.status, Status::Failed(Error::Storage(e)) if unusable(e))
                {
                    self.status = self.idle_status;
                }
                // Asked once. A service that does not answer it reports no loss.
                if !self.list_loaded && self.document.change_lost() == Ok(true) {
                    if self.status == self.idle_status {
                        self.status = Status::ChangeLost;
                    }
                    if !self.read_only {
                        self.idle_status = Status::ChangeLost;
                    }
                }
                self.unfiltered = objects;
                self.unfiltered_count = count;
                self.filter_query()?;
                if !self.editable && !self.read_only {
                    self.editable = true;
                    if self.focus == Focus::Refresh {
                        self.focus = Focus::New;
                    }
                }
                self.list_loaded = true;
                self.workspace.detail_needs_refresh = false;
                self.list_scroll = self.list_scroll.min(count.saturating_sub(1));
                self.ask_kept();
                self.invalidate()
            }
            Err(error) => {
                if error == StorageError::ProjectsUnavailable {
                    // The rows may be those of the filter before this one.
                    self.forget_library();
                }
                // What is not shown can also not be opened or deleted.
                self.forget_rows();
                let silent = silent(error);
                let unusable = !self.document.is_dirty() && (silent || unusable(error));
                let error = self.storage_failed(error);
                if unusable {
                    // Offer nothing that writes, and keep saying why.
                    self.editable = false;
                    if !silent {
                        self.idle_status = Status::Failed(error);
                    } else if !matches!(self.idle_status, Status::Failed(_)) {
                        self.idle_status = Status::Failed(Error::Storage(StorageError::Closed));
                    }
                    self.status = self.idle_status;
                }
                if matches!(self.focus, Focus::Object(_) | Focus::Previous | Focus::Next)
                    || (self.focus == Focus::New && !self.editable)
                {
                    self.focus = Focus::Refresh;
                }
                Err(error)
            }
        }
    }
    /// Ask about the next unsaved text of an earlier run, before a new one can need its
    /// place. Without an answer from the volume the text stays there for a later list.
    #[inline(never)]
    fn ask_kept(&mut self) {
        if self.workspace.all_asked
            || !self.editable
            || self.screen != Screen::Material
            || self.document.is_dirty()
        {
            return;
        }
        if let Ok(found) = self.document.find_kept() {
            self.workspace.all_asked = found.is_none();
            if let Some(found) = found {
                self.workspace.fill_form(&found.name[..found.name_length]);
                self.end_press();
                self.screen = Screen::Kept;
                // The second click on Discard is not an answer about the next text.
                self.question_at = self.cursor;
                self.focus = Focus::SaveAndBack;
            }
        }
    }
    #[inline(never)]
    fn answer_kept(&mut self, restore: bool) -> Result<(), Error> {
        self.screen = Screen::Material;
        self.focus = self.first_focus();
        if !restore {
            self.document
                .discard_kept()
                .map_err(|e| self.storage_failed(e))?;
            return self.refresh();
        }
        self.document.restore_kept().map_err(|e| match e {
            StorageError::Service(volume_core::Status::Full) => self.failed(Error::NoFreeObject),
            e => self.storage_failed(e),
        })?;
        self.created()?;
        // A document that was never saved has none.
        self.workspace.metadata = self.document.metadata().ok();
        Ok(())
    }
    /// See `DocumentSession::keep_unsaved`.
    pub fn keep_unsaved(&mut self, now: u64) {
        self.document.keep_unsaved(now);
    }
    pub fn open(&mut self, object: u64) -> Result<(), Error> {
        self.dismiss_document_menu();
        match self.document.open(object) {
            Err(StorageError::ProjectDamaged) => self.recover(object, 1),
            Err(error) => Err(self.storage_failed(error)),
            Ok(()) => self.finish_open(None, DocumentTool::Write),
        }
    }
    /// Have the user decide if an older version replaces a damaged file.
    /// Without one, and without a yes, the file stays as it is.
    fn recover(&mut self, object: u64, selector: usize) -> Result<(), Error> {
        match self.document.ask_recover(object, selector) {
            Ok(number) => self.ask(number, Question::Recover(object, selector)),
            Err(error @ StorageError::ProjectNewer) => Err(self.storage_failed(error)),
            Err(_) => Err(self.failed(Error::Storage(StorageError::ProjectDamaged))),
        }
    }
    fn ask(&mut self, number: u32, question: Question) -> Result<(), Error> {
        self.asking = Some((number, question));
        self.status = Status::Asking;
        self.invalidate()
    }

    fn finish_open(&mut self, expected: Option<u64>, tool: DocumentTool) -> Result<(), Error> {
        self.pending_accent = None;
        self.history.clear();
        let previous = self.place;
        let caret = self.caret;
        let trailing = self.caret_trailing;
        self.text_start();
        let draft = self.document.draft();
        let ordinary = !self.document.is_project();
        // Project bytes between the documents belong to no key of this device.
        if ordinary && draft.as_ref().is_some_and(|d| is_project(d.contents)) {
            self.document
                .release()
                .map_err(|e| self.storage_failed(e))?;
            self.workspace.metadata = None;
            self.screen = Screen::Material;
            self.focus = Focus::Refresh;
            return Err(self.failed(Error::Storage(StorageError::ProtectedProject)));
        }
        let opened = draft.map(|d| (d.object, d.loaded_revision));
        let metadata = self
            .document
            .metadata()
            .map_err(|e| self.storage_failed(e))?;
        if expected.is_some_and(|revision| metadata.revision != revision) {
            return Err(self.failed(Error::Storage(StorageError::Conflict)));
        }
        self.workspace.metadata = Some(metadata);
        self.show_draft();
        self.tool = tool;
        self.back_after_save = false;
        self.app_close = AppClose::None;
        if self.contents().is_none() {
            return Err(self.failed(Error::InvalidUtf8));
        }
        self.status = Status::Opened;
        if ordinary && opened.is_some_and(|(_, rev)| rev == metadata.revision) {
            self.place = opened;
            if previous == opened {
                self.caret_trailing = trailing;
                return self.move_caret(caret, false);
            }
        }
        self.invalidate()
    }
    /// Show the start of the text that was just loaded.
    #[inline(never)]
    fn show_draft(&mut self) {
        self.screen = Screen::Editor;
        self.focus = Focus::Document;
        self.text_start();
    }
    #[inline(never)]
    fn text_start(&mut self) {
        self.place = None;
        self.caret = 0;
        self.caret_trailing = false;
        self.anchor = 0;
        self.scroll = 0;
    }
    pub fn create(&mut self) -> Result<(), Error> {
        self.dismiss_document_menu();
        if self.workspace.filter == ListFilter::Projects {
            self.document
                .create_project(UI.new_document().as_bytes())
                .map_err(|e| self.storage_failed(e))?;
            return self.created();
        }
        let object = self.free_object()?;
        // A free identifier does not imply room for even the first text block.
        // This is a refusal check only. Save still checks actual allocation.
        match self.document.personal_space() {
            Ok(space) if space.used_bytes == space.capacity_bytes => {
                return Err(self.failed(Error::NoFreeObject));
            }
            Ok(_) | Err(StorageError::Service(volume_core::Status::NoSys)) => {}
            Err(error) => return Err(self.storage_failed(error)),
        }
        // A suggestion within the loaded scope, including rows hidden by search.
        let mut name = [0; volume_core::NAME];
        let name = crate::workspace::suggested_name(
            None,
            &self.unfiltered[..self.unfiltered_count],
            &mut name,
        );
        if let Err(error) = self.document.create_available(object, name) {
            return Err(self.storage_failed(error));
        }
        self.created()?;
        // No stored revision can match until the first confirmed save.
        self.place = Some((object, 0));
        Ok(())
    }
    /// A place for a new ordinary document.
    fn free_object(&mut self) -> Result<u64, Error> {
        self.document
            .first_free_object()
            .map_err(|e| self.storage_failed(e))?
            .ok_or_else(|| self.failed(Error::NoFreeObject))
    }
    fn created(&mut self) -> Result<(), Error> {
        self.pending_accent = None;
        self.history.clear();
        self.show_draft();
        self.tool = DocumentTool::Write;
        self.back_after_save = false;
        self.app_close = AppClose::None;
        self.status = Status::Dirty;
        self.workspace.metadata = None;
        self.invalidate()
    }
    /// Forget both visible hits and the source of a later name-only filter.
    /// Clearing a query must not restore entries after authority/session loss.
    fn forget_library(&mut self) {
        self.place = None;
        self.workspace.clear_space();
        self.workspace.file_detail = None;
        self.workspace.history_heading = crate::render::Label::new();
        self.workspace
            .history_labels
            .fill(crate::render::RevisionLabel::new());
        self.workspace
            .deleted
            .fill(nieuw_os_document_session::volume::Deleted::EMPTY);
        self.workspace.set_deleted_count(0);
        self.workspace.selected_deleted = 0;
        self.workspace.deleted_scroll = 0;
        if matches!(self.screen, Screen::Deleted | Screen::ConfirmPurge) {
            self.screen = Screen::Material;
            self.focus = Focus::Refresh;
            self.end_press();
        }
        self.forget_rows();
    }
    fn forget_rows(&mut self) {
        self.objects.fill(ListEntry::EMPTY);
        self.object_count = 0;
        self.unfiltered.fill(ListEntry::EMPTY);
        self.unfiltered_count = 0;
        self.list_loaded = false;
        self.list_scroll = 0;
    }
    fn filter_query(&mut self) -> Result<(), Error> {
        self.workspace.returned_hit = false;
        self.objects.fill(ListEntry::EMPTY);
        self.object_count = 0;
        if self.document.is_closed() {
            return Err(self.failed(Error::Storage(StorageError::Closed)));
        }
        // Only a recoverable content read failure or an older peer may keep
        // the cached name filter. Neither can certify a successful content search.
        let query = (self.workspace.query, self.workspace.query_len);
        if matches!(
            self.status,
            Status::SearchNamesOnly | Status::DamagedNotSearched
        ) {
            self.status = self.idle_status;
        }
        let protected = self.workspace.filter == ListFilter::Projects;
        if query.1 > 0 && !protected {
            match self.document.search_filtered(
                self.workspace.filter,
                &query.0[..query.1],
                &mut self.objects,
            ) {
                Ok(count) => {
                    self.object_count = count;
                    self.list_scroll = self.list_scroll.min(count.saturating_sub(1));
                    return Ok(());
                }
                Err(StorageError::Service(
                    volume_core::Status::Io | volume_core::Status::NoSys,
                )) => {
                    // Preserve an existing error, but never let an earlier
                    // success conceal that only names could be searched.
                    if !matches!(self.status, Status::Failed(_)) {
                        self.status = Status::SearchNamesOnly;
                    }
                }
                Err(error) => {
                    self.forget_library();
                    return Err(self.storage_failed(error));
                }
            }
            self.objects.fill(ListEntry::EMPTY);
        }
        for i in 0..self.unfiltered_count {
            let entry = self.unfiltered[i];
            let mut found = self.workspace.matches(&entry.name[..entry.name_length]);
            if !found && protected {
                let query = &query.0[..query.1];
                match self.document.search_project(entry.object, query) {
                    Ok(inside) => found = inside,
                    Err(StorageError::ProjectDamaged) => {
                        if !matches!(self.status, Status::Failed(_)) {
                            self.status = Status::DamagedNotSearched;
                        }
                    }
                    Err(error) => {
                        self.forget_library();
                        return Err(self.storage_failed(error));
                    }
                }
            }
            if found {
                self.objects[self.object_count] = entry;
                self.object_count += 1;
            }
        }
        self.list_scroll = self.list_scroll.min(self.object_count.saturating_sub(1));
        Ok(())
    }
    pub fn set_search_query(&mut self, value: &str) -> Result<(), Error> {
        self.close_menu();
        if self.screen != Screen::Material
            || value.len() > crate::workspace::QUERY
            || crate::workspace::has_control(value)
        {
            return Err(Error::InvalidInput);
        }
        self.workspace.query.fill(0);
        self.workspace.query[..value.len()].copy_from_slice(value.as_bytes());
        self.workspace.query_len = value.len();
        self.list_scroll = 0;
        self.focus = Focus::Search;
        // An older failure must not hide a protected file that is not searched.
        if matches!(self.status, Status::Opened)
            || (self.workspace.filter == ListFilter::Projects
                && matches!(self.status, Status::Failed(e) if e != Error::Storage(StorageError::Uncertain)))
        {
            self.status = self.idle_status;
        }
        self.filter_query()?;
        self.invalidate()
    }
    fn load_collections(&mut self) -> Result<(), Error> {
        for i in 0..volume_core::COLLECTIONS {
            self.workspace.collections[i] = self
                .document
                .collection_stat(i + 1)
                .map_err(|e| self.storage_failed(e))?;
        }
        Ok(())
    }
    pub fn set_form_value(&mut self, value: &str) -> Result<(), Error> {
        self.close_menu();
        if !matches!(self.screen, Screen::Rename | Screen::Organize)
            || !self.workspace.set_form(value)
        {
            return Err(Error::InvalidInput);
        }
        self.workspace.form_selected = false;
        self.focus = Focus::FormInput;
        self.invalidate()
    }
    pub fn begin_rename(&mut self) -> Result<(), Error> {
        self.close_menu();
        self.refuse_read_only()?;
        if self.screen != Screen::Editor || !self.can_save() || self.document.is_saving() {
            return Err(Error::InvalidInput);
        }
        let draft = self.document.draft().ok_or(Error::InvalidInput)?;
        self.workspace.fill_form(draft.name);
        self.workspace.form_selected = true;
        self.workspace.name_replay = None;
        self.screen = Screen::Rename;
        self.focus = Focus::FormInput;
        self.invalidate()
    }
    /// A read-only client shows the same visible refusal for rename and
    /// organize as Ctrl+S, never a silent no-op (#910); the Read tool stays silent.
    fn refuse_read_only(&mut self) -> Result<(), Error> {
        if self.screen == Screen::Editor && !self.editable && self.tool == DocumentTool::Write {
            return Err(self.failed(Error::Storage(StorageError::ReadOnly)));
        }
        Ok(())
    }
    fn clean_operation(&mut self, write: bool) -> Result<bool, Error> {
        let view = self.view();
        if self.screen != Screen::Editor
            || !view.can_inspect
            || (write && !view.editable)
            || self.document.is_saving()
        {
            return Err(Error::InvalidInput);
        }
        if self.document.is_dirty() {
            self.status = Status::NeedsSave;
            self.invalidate()?;
            return Ok(false);
        }
        self.workspace.metadata = Some(
            self.document
                .metadata()
                .map_err(|e| self.storage_failed(e))?,
        );
        Ok(true)
    }
    pub fn begin_organize(&mut self) -> Result<(), Error> {
        self.close_menu();
        self.refuse_read_only()?;
        if !self.clean_operation(true)? {
            return Ok(());
        }
        if self.document.is_project() {
            // Protected files have no groups. They can be exported instead.
            if self.asking.is_some() {
                return Ok(());
            }
            self.free_object()?;
            return match self.document.ask_export() {
                Ok(number) => self.ask(number, Question::Export),
                Err(e) => Err(self.storage_failed(e)),
            };
        }
        self.load_collections()?;
        let current = self
            .workspace
            .metadata
            .map_or(0, |s| usize::from(s.collection));
        self.screen = Screen::Organize;
        self.select_collection(current.saturating_sub(1).min(volume_core::COLLECTIONS - 1))
    }
    pub fn select_collection(&mut self, index: usize) -> Result<(), Error> {
        self.end_press();
        if self.screen != Screen::Organize || index >= volume_core::COLLECTIONS {
            return Err(Error::InvalidInput);
        }
        self.workspace.selected_collection = index;
        let entry = self.workspace.collections[index];
        self.workspace.fill_form(entry.name());
        self.workspace.form_selected = true;
        self.focus = Focus::FormInput;
        self.invalidate()
    }
    pub fn confirm_form(&mut self) -> Result<(), Error> {
        self.end_press();
        match self.screen {
            Screen::Deleted => return self.begin_purge(self.workspace.selected_deleted),
            Screen::ConfirmPurge => return self.change_library(LibraryChange::Purge),
            Screen::Conflict => return self.keep_both(),
            Screen::Rename => {
                if let Some(direction) = self.workspace.name_replay {
                    return self.replay_name(direction);
                }
                let name = &self.workspace.form[..self.workspace.form_len];
                if Self::rename_recorded(&mut self.document, &mut self.history.undo, name)
                    .map_err(|e| self.storage_failed(e))?
                {
                    self.history.redo.clear();
                }
                self.rename_status();
            }
            Screen::Organize => {
                let stat = self.workspace.metadata.ok_or(Error::InvalidInput)?;
                let index = self.workspace.selected_collection;
                let collection = self.workspace.collections[index];
                let form = self.workspace.form;
                let name = &form[..self.workspace.form_len];
                let mut collection_changed = false;
                if name.is_empty() {
                    return Err(Error::InvalidInput);
                }
                if !collection.present || collection.name() != name {
                    let result =
                        self.document
                            .update_collection(index + 1, collection.revision, name);
                    let revision = result.map_err(|e| self.storage_failed(e))?;
                    let entry = &mut self.workspace.collections[index];
                    entry.revision = revision;
                    entry.present = true;
                    entry.name.fill(0);
                    entry.name[..name.len()].copy_from_slice(name);
                    entry.name_length = name.len();
                    collection_changed = true;
                }
                let revision = match self.document.set_metadata(
                    stat.revision,
                    stat.tags,
                    stat.kind,
                    (index + 1) as u8,
                ) {
                    Ok(revision) => revision,
                    Err(e) => {
                        let error = self.storage_failed(e);
                        if collection_changed {
                            self.status = Status::CollectionSavedAssignmentFailed;
                        }
                        return Err(error);
                    }
                };
                let mut current = stat;
                current.revision = revision;
                current.collection = (index + 1) as u8;
                self.workspace.metadata = Some(current);
                self.status = Status::Organized { revision };
            }
            _ => return Err(Error::InvalidInput),
        }
        self.screen = Screen::Editor;
        self.focus = Focus::Document;
        self.workspace.fill_form(&[]);
        self.end_press();
        self.invalidate()
    }
    pub fn begin_history(&mut self) -> Result<(), Error> {
        self.close_menu();
        if !self.clean_operation(false)? {
            return Ok(());
        }
        self.show_history(false)
    }
    fn show_history(&mut self, from_list: bool) -> Result<(), Error> {
        self.screen = Screen::History;
        self.versions_from_list = from_list;
        self.asking = None;
        if self
            .workspace
            .metadata
            .is_some_and(|stat| stat.history_count == 0)
        {
            // Nothing older exists, which is no damage: show the current text if it can be read.
            if !self.view().history_slots().is_empty() {
                return self.show_current();
            }
            self.workspace.selected_history = 0;
            self.forget_comparison();
            self.focus = Focus::FormCancel;
            self.status = Status::NoVersions;
            return self.invalidate();
        }
        self.select_history(1)
    }
    fn show_current(&mut self) -> Result<(), Error> {
        self.end_press();
        self.workspace.selected_history = crate::workspace::CURRENT;
        self.forget_comparison();
        self.focus = Focus::HistoryVersion(crate::workspace::CURRENT);
        self.status = if self
            .workspace
            .metadata
            .is_some_and(|stat| stat.history_count == 0)
        {
            Status::NoVersions
        } else {
            Status::Opened
        };
        self.compare(0);
        self.invalidate()
    }
    pub fn select_history(&mut self, selector: usize) -> Result<(), Error> {
        self.show_version(selector, true)
    }
    /// Read a version and show it beside the current text.
    fn show_version(&mut self, selector: usize, again: bool) -> Result<(), Error> {
        self.end_press();
        if self.screen != Screen::History || selector == 0 || selector > volume_core::HISTORY {
            return Err(Error::InvalidInput);
        }
        let stat = self.workspace.metadata.ok_or(Error::InvalidInput)?;
        if self.asking.take().is_some() {
            self.status = Status::Opened;
        }
        self.workspace.selected_history = selector;
        self.forget_comparison();
        self.focus = Focus::HistoryVersion(selector);
        let read = if selector > stat.history_count {
            Err(StorageError::ProjectDamaged)
        } else {
            self.document
                .read_history_prefix(stat.revision, selector, &mut [])
        };
        match read {
            Ok(_) => {
                let mut name = [0; volume_core::NAME];
                self.workspace.history_name = self
                    .document
                    .history_name(stat.revision, selector, &mut name)
                    .map(|length| (name, length as u8));
                // The error of another version is no longer about this one.
                if matches!(self.status, Status::Failed(_) | Status::PreviewUnavailable) {
                    self.status = Status::Opened;
                }
                self.compare(0);
                self.invalidate()
            }
            // Only this older version, or there is none. The open file is not affected.
            Err(StorageError::ProjectDamaged | StorageError::ProjectNewer) => {
                self.status = Status::PreviewUnavailable;
                self.focus = Focus::FormCancel;
                self.invalidate()
            }
            Err(StorageError::Conflict) if again => self.compare_again(),
            Err(e) => Err(self.storage_failed(e)),
        }
    }
    /// The file is no longer the one that was compared. Load what it is now and
    /// show the same earlier version beside it; the decision starts again. A
    /// version that is no longer kept is not replaced by another one.
    fn compare_again(&mut self) -> Result<(), Error> {
        let object = self.document.draft().ok_or(Error::InvalidInput)?.object;
        let revision = |stat: &nieuw_os_document_session::volume::Stat, selector: usize| {
            Some(stat.history.get(selector.checked_sub(1)?)?.revision)
        };
        let chosen = self
            .workspace
            .metadata
            .and_then(|stat| revision(&stat, self.workspace.selected_history));
        let tool = self.tool;
        // Nothing of the outdated comparison stays, also when reading fails.
        self.workspace.selected_history = 0;
        self.forget_comparison();
        self.focus = Focus::FormCancel;
        self.open(object)?;
        self.tool = tool;
        self.screen = Screen::History;
        self.focus = Focus::FormCancel;
        let stat = self.workspace.metadata.ok_or(Error::InvalidInput)?;
        let Some(selector) =
            (1..=stat.history_count).find(|selector| revision(&stat, *selector) == chosen)
        else {
            self.status = Status::VersionGone;
            return self.invalidate();
        };
        self.show_version(selector, false)?;
        if self.document.viewed_history().is_some() {
            self.status = Status::ComparedAgain;
            self.workspace.choose_again = true;
        }
        Ok(())
    }
    /// Lay out the comparison from visual line `top`.
    fn compare(&mut self, top: usize) {
        let layout = self.screen_layout();
        let (stacked, rows, width) = layout.comparison();
        let scale = self.viewport.scale();
        let font = layout.comparison_font();
        let current = self
            .document
            .draft()
            .and_then(|draft| core::str::from_utf8(draft.contents).ok());
        let deciding = self.screen == Screen::Conflict;
        match self.document.viewed_history() {
            Some(proposed) => self.workspace.comparison.fill(
                (current.unwrap_or(""), proposed),
                crate::workspace::compared_names(
                    &self.workspace.metadata,
                    &self.workspace.draft_name,
                    &self.workspace.history_name,
                ),
                text::Proportional::new(font, width * scale.factor()),
                stacked,
                top,
                rows,
            ),
            None if self.view().showing_current() => self.workspace.comparison.current(
                current.unwrap_or(""),
                text::Proportional::new(font, (layout.preview.width - 24) * scale.factor()),
                top,
                rows,
            ),
            None => self.workspace.comparison = compare::Page::EMPTY,
        }
        self.workspace
            .describe_comparison(current.is_some(), deciding);
        // Keep the focus on a control that still works.
        let page = &self.workspace.comparison;
        let (back, forward) = (page.top > 0, page.more());
        self.focus = match self.focus {
            Focus::Next if !forward && back => Focus::Previous,
            Focus::Previous if !back && forward => Focus::Next,
            Focus::Next | Focus::Previous if !back && !forward => Focus::FormCancel,
            focus => focus,
        };
    }
    fn page_comparison(&mut self, next: bool) -> Result<(), Error> {
        self.end_press();
        let page = &self.workspace.comparison;
        let (top, shown) = (page.top, page.lines().len());
        self.compare(if next {
            top + shown
        } else {
            top.saturating_sub(shown)
        });
        self.invalidate()
    }
    fn forget_comparison(&mut self) {
        if matches!(
            self.status,
            Status::ComparedAgain
                | Status::VersionGone
                | Status::NoVersions
                | Status::PreviewUnavailable
        ) {
            self.status = Status::Opened;
        }
        self.document.forget_history();
        self.workspace.draft_name = None;
        self.workspace.history_name = None;
        self.workspace.choose_again = false;
        self.workspace.comparison = compare::Page::EMPTY;
        self.workspace.describe_comparison(true, false);
    }
    pub fn restore_selected_history(&mut self) -> Result<(), Error> {
        self.end_press();
        // The read tool may compare a verified earlier version, but it
        // never acquires write authority through a direct restore call.
        if self.tool == DocumentTool::Read
            || self.screen != Screen::History
            || self.document.viewed_history().is_none()
            || self.workspace.choose_again
        {
            return Err(Error::InvalidInput);
        }
        let stat = self.workspace.metadata.ok_or(Error::InvalidInput)?;
        let selector = self.workspace.selected_history;
        if self.document.is_project() {
            if self.asking.is_none() {
                return match self.document.ask_restore(stat.revision, selector) {
                    Ok(number) => self.ask(number, Question::Restore),
                    Err(e) => Err(self.storage_failed(e)),
                };
            }
            return Ok(());
        }
        self.finish_restore(stat.revision, selector)
    }
    /// Look once for the answer of the user. Leaving the screen, choosing
    /// another version, or typing gives the question up.
    pub fn advance_question(&mut self) -> Result<(), Error> {
        let Some((number, question)) = self.asking else {
            return Ok(());
        };
        let screen = match question {
            Question::Restore => Screen::History,
            Question::Recover(..) => Screen::Material,
            Question::Export => Screen::Editor,
        };
        if self.screen != screen || self.document.is_dirty() {
            self.asking = None;
            if self.status == Status::Asking {
                self.status = self.idle_status;
                return self.invalidate();
            }
            return Ok(());
        }
        let allowed = self.document.allowed(number);
        if allowed == Ok(false) {
            return Ok(());
        }
        self.asking = None;
        if let Question::Recover(object, selector) = question {
            return match allowed.and_then(|_| self.document.recover(object, selector)) {
                Ok(revision) => {
                    self.finish_open(None, DocumentTool::Write)?;
                    self.status = Status::Restored { revision };
                    Ok(())
                }
                // That older version cannot be read either.
                Err(StorageError::ProjectDamaged | StorageError::ProjectNewer) => {
                    self.recover(object, selector + 1)
                }
                Err(StorageError::NotAllowed) => {
                    Err(self.failed(Error::Storage(StorageError::ProjectDamaged)))
                }
                // It is stored, so do not offer yet another version.
                Err(StorageError::CommittedRefreshFailed { revision }) => {
                    self.status = Status::RestoreRefreshFailed { revision };
                    self.invalidate()
                }
                Err(e) => Err(self.storage_failed(e)),
            };
        }
        allowed.map_err(|e| self.storage_failed(e))?;
        if let Question::Export = question {
            let object = self.free_object()?;
            self.document
                .export_project(object)
                .map_err(|e| self.storage_failed(e))?;
            self.created()?;
            return self.save();
        }
        let stat = self.workspace.metadata.ok_or(Error::InvalidInput)?;
        self.finish_restore(stat.revision, self.workspace.selected_history)
    }
    fn finish_restore(&mut self, revision: u64, selector: usize) -> Result<(), Error> {
        let result = self.document.restore_history(revision, selector);
        if matches!(
            result,
            Ok(_) | Err(StorageError::CommittedRefreshFailed { .. })
        ) {
            self.history.clear();
        }
        match result {
            Ok(revision) => self.status = Status::Restored { revision },
            Err(StorageError::CommittedRefreshFailed { revision }) => {
                self.status = Status::RestoreRefreshFailed { revision };
                self.workspace.metadata = None;
                self.screen = Screen::Editor;
                self.focus = Focus::Document;
                self.forget_comparison();
                return self.invalidate();
            }
            Err(StorageError::Conflict) => return self.compare_again(),
            Err(e) => return Err(self.storage_failed(e)),
        }
        self.workspace.metadata = None;
        if let Some(draft) = self.document.draft() {
            let revision = draft.loaded_revision;
            match self.document.metadata() {
                Ok(stat) if stat.revision == revision => self.workspace.metadata = Some(stat),
                Ok(_) => {}
                Err(_) => self.status = Status::RestoreRefreshFailed { revision },
            }
        }
        self.forget_comparison();
        self.show_draft();
        self.invalidate()
    }
    #[inline(never)]
    fn finish_delete(
        &mut self,
        object: u64,
        result: Result<u64, StorageError>,
    ) -> Result<(), Error> {
        // A refusal leaves the table open. After a deletion or a lost answer,
        // another document could occupy the slot by the time storage returns.
        if result.is_ok()
            || (self.document.is_uncertain() && !matches!(result, Err(StorageError::Uncertain)))
            || matches!(result, Err(StorageError::NotFound { .. }))
        {
            self.in_sheets = self.in_sheets.filter(|(open, _)| *open != object);
            self.offered = self.offered.filter(|(open, _)| *open != object);
        }
        result.map_err(|error| self.storage_failed(error))?;
        self.history.clear();
        self.workspace.metadata = None;
        self.status = Status::Deleted;
        Ok(())
    }
    /// Interactive input paints the busy status before a synchronous disk request.
    pub fn defer_library_changes(&mut self, enabled: bool) {
        self.defer_changes = enabled;
    }

    pub fn library_change_pending(&self) -> bool {
        self.change.is_some()
    }

    fn change_library(&mut self, change: LibraryChange) -> Result<(), Error> {
        if self.change.is_some() || self.document.is_saving() {
            return Err(Error::InvalidInput);
        }
        if matches!(
            change,
            LibraryChange::Delete(_) | LibraryChange::DeleteLoaded
        ) && self.document.is_dirty()
        {
            self.status = Status::NeedsSave;
            return self.invalidate();
        }
        if !self.defer_changes {
            return self.apply_change(change);
        }
        self.status = Status::Saving {
            completed: 0,
            total: 0,
        };
        self.invalidate()?;
        self.change = Some((self.generation, change));
        Ok(())
    }

    pub fn finish_library_change(&mut self) -> Result<(), Error> {
        let (generation, change) = self.change.take().ok_or(Error::InvalidInput)?;
        // A replaced list must never redirect an accepted action to another row.
        if generation != self.generation {
            return Err(self.failed(Error::StaleInput));
        }
        self.apply_change(change)
    }

    fn apply_change(&mut self, change: LibraryChange) -> Result<(), Error> {
        match change {
            LibraryChange::Delete(index) => self.delete_object(index),
            LibraryChange::DeleteLoaded => self.delete_loaded(),
            LibraryChange::Restore(index) => self.undelete(index),
            LibraryChange::Purge => self.purge(),
        }
    }

    /// Move a Material row to "Recent verwijderd" (FR-O03). The row's listed
    /// revision is the CAS token: a document changed since listing is a
    /// Conflict, never a silent delete of newer content.
    fn delete_object(&mut self, index: usize) -> Result<(), Error> {
        let entry = self
            .objects
            .get(index)
            .filter(|_| index < self.object_count)
            .ok_or(Error::InvalidInput)?;
        let result = self.document.delete_listed(entry);
        self.finish_delete(entry.object, result)?;
        // The row is gone even if relisting fails. Keep keyboard focus on
        // a real control until a fresh list supplies a valid row.
        self.focus = Focus::Refresh;
        self.refresh_after_library_change()?;
        self.focus = if self.object_count > 0 {
            Focus::Object(index.min(self.object_count - 1))
        } else {
            self.first_focus()
        };
        self.invalidate()
    }
    /// Editor menu "Verwijderen": a dirty draft is refused like history.
    fn delete_loaded(&mut self) -> Result<(), Error> {
        if self.screen != Screen::Editor || self.document.is_saving() {
            return Err(Error::InvalidInput);
        }
        let (object, revision) = self
            .document
            .draft()
            .map(|d| (d.object, d.loaded_revision))
            .ok_or(Error::InvalidInput)?;
        let result = self.document.delete(revision);
        self.finish_delete(object, result)?;
        self.screen = Screen::Material;
        self.focus = self.first_focus();
        self.refresh_after_library_change()
    }
    /// Same initial focus as the constructor: New is disabled read-only.
    fn first_focus(&self) -> Focus {
        if self.editable {
            Focus::New
        } else {
            Focus::Refresh
        }
    }
    fn refresh_after_library_change(&mut self) -> Result<(), Error> {
        // The deletion or restore committed. A failed relist cannot make the old rows
        // actionable again, even if the session itself is still valid.
        self.refresh().inspect_err(|_| self.forget_library())
    }
    /// Protected files have their own "Recently deleted".
    fn read_deleted(&mut self) -> Result<usize, StorageError> {
        let out = &mut self.workspace.deleted;
        if self.workspace.filter == ListFilter::Projects {
            self.document.deleted_projects(out)
        } else {
            self.document.deleted(out)
        }
    }
    fn load_deleted(&mut self) -> Result<(), Error> {
        match self.read_deleted() {
            Ok(count) => {
                self.workspace.set_deleted_count(count);
                Ok(())
            }
            Err(error) => Err(self.storage_failed(error)),
        }
    }
    /// Focus a Deleted row (clamped), or Terug when the list is empty.
    fn focus_deleted(&mut self, index: usize) {
        let count = self.workspace.deleted_count;
        if count == 0 {
            self.workspace.selected_deleted = 0;
            self.workspace.deleted_scroll = 0;
            self.focus = Focus::FormCancel;
            return;
        }
        let index = index.min(count - 1);
        self.workspace.selected_deleted = index;
        let rows = Layout::for_screen(self.viewport, Screen::Deleted).deleted_rows();
        let scroll = &mut self.workspace.deleted_scroll;
        // A partial final page starts at the requested row. Backfilling it
        // would make Previous skip the page the user just left.
        *scroll = if count <= rows {
            0
        } else {
            (*scroll).min(index).max((index + 1).saturating_sub(rows))
        };
        self.focus = Focus::DeletedItem(index);
    }
    pub fn open_deleted(&mut self) -> Result<(), Error> {
        self.close_menu();
        if self.screen != Screen::Material {
            return Err(Error::InvalidInput);
        }
        self.load_deleted()?;
        self.screen = Screen::Deleted;
        self.workspace.deleted_scroll = 0;
        self.focus_deleted(0);
        self.invalidate()
    }
    /// Never retry after loss of authority or replace the original failure.
    fn deleted_failure(&mut self, index: usize, error: StorageError) -> Error {
        let failure = self.storage_failed(error);
        if self.screen == Screen::Deleted {
            match self.read_deleted() {
                Ok(count) => self.workspace.set_deleted_count(count),
                Err(StorageError::Closed | StorageError::Service(volume_core::Status::Access)) => {
                    self.forget_library()
                }
                Err(_) if self.document.is_closed() => self.forget_library(),
                Err(_) => {}
            }
            if self.screen == Screen::Deleted {
                self.focus_deleted(index);
            }
        }
        failure
    }
    fn undelete(&mut self, index: usize) -> Result<(), Error> {
        self.end_press();
        if !self.editable || self.screen != Screen::Deleted || index >= self.workspace.deleted_count
        {
            return Err(Error::InvalidInput);
        }
        let entry = &self.workspace.deleted[index];
        match self.document.undelete(entry) {
            Ok(_) => self.status = Status::Undeleted,
            Err(StorageError::CommittedRefreshFailed { revision }) => {
                self.forget_library();
                self.workspace.metadata = None;
                self.history.clear();
                self.status = Status::RestoreRefreshFailed { revision };
                return self.invalidate();
            }
            Err(error) => return Err(self.deleted_failure(index, error)),
        }
        self.history.clear();
        self.workspace.metadata = None;
        self.screen = Screen::Material;
        self.focus = Focus::RecentlyDeleted;
        self.refresh_after_library_change()
    }
    fn begin_purge(&mut self, index: usize) -> Result<(), Error> {
        self.end_press();
        if !self.editable || self.screen != Screen::Deleted || index >= self.workspace.deleted_count
        {
            return Err(Error::InvalidInput);
        }
        self.workspace.selected_deleted = index;
        self.workspace.purge_all = None;
        self.screen = Screen::ConfirmPurge;
        self.focus = Focus::FormCancel;
        self.invalidate()
    }
    fn begin_purge_all(&mut self) -> Result<(), Error> {
        self.begin_purge(self.workspace.selected_deleted)?;
        self.workspace.mark_purge_all();
        Ok(())
    }
    fn purge(&mut self) -> Result<(), Error> {
        let index = self.workspace.selected_deleted;
        if !self.editable
            || self.screen != Screen::ConfirmPurge
            || index >= self.workspace.deleted_count
        {
            return Err(Error::InvalidInput);
        }
        let count = self.workspace.deleted_count;
        let (index, end) = match self.workspace.purge_all {
            Some(_) => (0, count),
            None => (index, index + 1),
        };
        self.screen = Screen::Deleted;
        // Exactly the listed revisions: what was deleted or changed since stays.
        for at in index..end {
            let entry = &self.workspace.deleted[at];
            if let Err(error) = self.document.purge(entry) {
                // The list may not be readable again, and these are gone.
                self.workspace.deleted.copy_within(at..count, index);
                self.workspace.set_deleted_count(count - (at - index));
                return Err(self.deleted_failure(index, error));
            }
        }
        if self.load_deleted().is_err() {
            // The mutation was acknowledged. A stale list must never offer
            // to restore the object or invite a second permanent deletion.
            self.forget_library();
            self.status = Status::PurgeRefreshFailed;
            return self.invalidate();
        }
        self.status = Status::Purged;
        self.focus_deleted(index);
        self.invalidate()
    }
    fn cancel_workspace(&mut self) -> Result<(), Error> {
        self.end_press();
        let from = self.screen;
        self.screen = match from {
            Screen::Filter | Screen::Deleted => Screen::Material,
            Screen::ConfirmPurge => Screen::Deleted,
            _ => Screen::Editor,
        };
        self.focus = match (from, self.screen) {
            (Screen::Deleted, _) => Focus::RecentlyDeleted,
            (Screen::Filter, _) => Focus::Filter,
            (_, Screen::Deleted) => Focus::DeletedItem(self.workspace.selected_deleted),
            _ => Focus::Document,
        };
        self.workspace.fill_form(&[]);
        self.forget_comparison();
        if from == Screen::History && self.versions_from_list && !self.document.is_dirty() {
            return self.request_back();
        }
        self.invalidate()
    }
    pub fn choose_filter(&mut self, slot: usize) -> Result<(), Error> {
        self.close_menu();
        if self.screen != Screen::Filter {
            return Err(Error::InvalidInput);
        }
        let filter = match slot {
            0 => ListFilter::All,
            1 => ListFilter::Uncollected,
            crate::workspace::PROTECTED_SLOT if self.workspace.protected => ListFilter::Projects,
            2.. if slot - 2 < volume_core::COLLECTIONS
                && self.workspace.collections[slot - 2].present =>
            {
                ListFilter::Collection((slot - 1) as u8)
            }
            _ => return Err(Error::InvalidInput),
        };
        self.apply_filter(filter, Focus::Filter)
    }
    fn apply_filter(&mut self, filter: ListFilter, focus: Focus) -> Result<(), Error> {
        self.workspace.filter = filter;
        self.screen = Screen::Material;
        self.focus = focus;
        self.refresh()
    }
    pub fn workspace_controls(&self, mut visit: impl FnMut(Focus, crate::Rect, bool)) {
        self.visit_workspace_controls(&mut visit);
    }
    // Keep a single traversal in Tab order, which pointer hit testing shares,
    // within the native app's fixed executable budget.
    fn visit_workspace_controls(&self, visit: &mut dyn FnMut(Focus, crate::Rect, bool)) {
        let l = Layout::for_workspace(self.viewport, self.screen, self.workspace.deleted_count);
        let mut confirm = None;
        match self.screen {
            Screen::Rename | Screen::Organize => {
                visit(Focus::FormInput, l.form_input, true);
                if self.screen == Screen::Organize {
                    for i in 0..volume_core::COLLECTIONS {
                        visit(Focus::CollectionSlot(i), l.collection_slot(i), true);
                    }
                }
                confirm = Some((Focus::FormConfirm, self.can_save()));
            }
            // The pages and version slots, then the footer: Cancel (left)
            // before Restore (right), as in the semantic tree (#447).
            Screen::History | Screen::Conflict => {
                let view = self.view();
                let page = &self.workspace.comparison;
                if page.top > 0 || page.more() {
                    visit(Focus::Previous, l.list_previous, page.top > 0);
                    visit(Focus::Next, l.list_next, page.more());
                }
                if self.screen == Screen::Conflict {
                    visit(Focus::KeepMine, l.history_slot(1), view.can_keep_mine());
                    visit(Focus::UseStored, l.history_slot(2), view.can_use_stored());
                    confirm = Some((Focus::FormConfirm, true));
                } else {
                    let slots = view.history_slots();
                    for (at, &i) in slots.iter().enumerate() {
                        visit(
                            Focus::HistoryVersion(i),
                            l.history_target(at, slots.len()),
                            true,
                        );
                    }
                    confirm = Some((Focus::RestoreHistory, view.can_restore()));
                }
            }
            Screen::Filter => {
                for i in 0..crate::workspace::FILTER_SLOTS {
                    if self.workspace.filter_label(i).is_some() {
                        visit(Focus::FilterSlot(i), l.filter_slot(i), true);
                    }
                }
            }
            Screen::Deleted => {
                let scroll = self.workspace.deleted_scroll;
                let count = self.workspace.deleted_count;
                let any = self.editable && count > 0;
                visit(Focus::PurgeAll, l.purge_all, any);
                for i in scroll..count.min(scroll + l.deleted_rows()) {
                    visit(Focus::DeletedItem(i), l.deleted_slot(i - scroll), true);
                }
                visit(Focus::RestoreDeleted, l.form_restore, any);
                visit(Focus::FormConfirm, l.form_confirm, any);
                if count > l.deleted_rows() {
                    visit(Focus::Previous, l.list_previous, scroll > 0);
                    visit(Focus::Next, l.list_next, scroll + l.deleted_rows() < count);
                }
            }
            Screen::ConfirmPurge => confirm = Some((Focus::FormConfirm, true)),
            _ => return,
        }
        visit(Focus::FormCancel, l.form_cancel, true);
        if let Some((focus, enabled)) = confirm {
            visit(focus, l.form_confirm, enabled);
            if focus == Focus::RestoreHistory && !self.document.is_project() {
                visit(
                    Focus::CopyHistory,
                    l.form_restore,
                    self.view().can_copy_history(),
                );
            }
        }
    }
    // Inspect the same tree once without copying every node onto the input stack.
    #[inline(never)]
    fn semantic_actions(
        &self,
        id: SemanticId,
        expected_generation: u64,
    ) -> Result<(bool, SemanticActions), Error> {
        if expected_generation != self.generation {
            return Err(Error::StaleInput);
        }
        let mut found = None;
        let mut count = 0;
        Frame::new(self.view()).visit_semantics(&mut |node| {
            count += 1;
            if found.is_none() && node.id == id {
                found = Some((node.enabled, node.actions));
            }
        });
        if count > MAX_SEMANTIC_NODES {
            return Err(Error::Accessibility(RenderError::Buffer));
        }
        found.ok_or(Error::InvalidInput)
    }

    /// Activate an action advertised by this controller's current semantic
    /// tree. This stays within the owning app and grants no external access.
    pub fn activate_semantic(
        &mut self,
        id: SemanticId,
        expected_generation: u64,
    ) -> Result<(), Error> {
        let (enabled, actions) = self.semantic_actions(id, expected_generation)?;
        if !enabled || !actions.activate {
            return Err(Error::InvalidInput);
        }
        if self.document_menu.is_some() {
            let index = match id {
                SemanticId::SelectAll => 0,
                SemanticId::DocumentTool | SemanticId::OpenInSheets => 1,
                SemanticId::Save => 2,
                SemanticId::CancelDocumentMenu => 3,
                SemanticId::DeleteDocument => 4,
                SemanticId::DuplicateDocument => 5,
                _ => return Err(Error::InvalidInput),
            };
            return self.activate_menu_item(index);
        }
        #[cfg(not(target_os = "none"))]
        if let SemanticId::Desktop(target) = id {
            let desktop = self.desktop.as_mut().ok_or(Error::InvalidInput)?;
            let action = desktop.activate(target);
            return self.desktop_action(action);
        }
        let focus = match id {
            SemanticId::Object(object) => Focus::Object(
                self.objects[..self.object_count]
                    .iter()
                    .position(|entry| entry.object == object)
                    .ok_or(Error::InvalidInput)?,
            ),
            SemanticId::Save if self.document.is_saving() => Focus::CancelSave,
            SemanticId::History | SemanticId::OpenDocument | SemanticId::DocumentTool
                if self.screen == Screen::Material =>
            {
                let [versions, open, read] = self
                    .file_actions(&self.list_layout())
                    .ok_or(Error::InvalidInput)?;
                if id == SemanticId::DocumentTool {
                    read.focus
                } else if id == SemanticId::OpenDocument {
                    open.focus
                } else {
                    versions.focus
                }
            }
            SemanticId::CollectionSlot(i) => Focus::CollectionSlot(i),
            SemanticId::FilterSlot(i) => Focus::FilterSlot(i),
            SemanticId::HistoryVersion(i) => Focus::HistoryVersion(i),
            SemanticId::DeletedItem(object) => Focus::DeletedItem(
                self.workspace
                    .deleted()
                    .iter()
                    .position(|entry| entry.object == object)
                    .ok_or(Error::InvalidInput)?,
            ),
            _ => {
                CONTROLS
                    .iter()
                    .find(|control| control.0 == id)
                    .ok_or(Error::InvalidInput)?
                    .1
            }
        };
        // An accepted semantic action may replace the screen or object list;
        // a pending pointer press/drag is bound to the old context.
        self.end_press();
        self.focus = focus;
        self.activate(focus)
    }

    fn activate_focus_semantically(&mut self, focus: Focus) -> Result<(), Error> {
        let id = match focus {
            Focus::Object(index) => SemanticId::Object(
                self.objects
                    .get(index)
                    .filter(|_| index < self.object_count)
                    .map(|entry| entry.object)
                    .ok_or(Error::InvalidInput)?,
            ),
            Focus::CancelSave => SemanticId::Save,
            Focus::FileVersions(_) => SemanticId::History,
            Focus::FileOpen(_) => SemanticId::OpenDocument,
            Focus::FileRead(_) => SemanticId::DocumentTool,
            Focus::CollectionSlot(i) => SemanticId::CollectionSlot(i),
            Focus::FilterSlot(i) => SemanticId::FilterSlot(i),
            Focus::HistoryVersion(i) => SemanticId::HistoryVersion(i),
            Focus::DeletedItem(index) => SemanticId::DeletedItem(
                self.workspace
                    .deleted()
                    .get(index)
                    .map(|entry| entry.object)
                    .ok_or(Error::InvalidInput)?,
            ),
            // The document itself has no action.
            _ => {
                CONTROLS
                    .iter()
                    .find(|control| control.1 == focus)
                    .ok_or(Error::InvalidInput)?
                    .0
            }
        };
        self.activate_semantic(id, self.generation)
    }

    /// Replace the current text-editor value only when the live semantic tree
    /// advertises that action. Persistent storage still requires an explicit save.
    pub fn set_semantic_value(
        &mut self,
        id: SemanticId,
        expected_generation: u64,
        value: &str,
    ) -> Result<(), Error> {
        let (enabled, actions) = self.semantic_actions(id, expected_generation)?;
        #[cfg(not(target_os = "none"))]
        if let SemanticId::Desktop(target) = id {
            if !enabled || !actions.set_value {
                return Err(Error::InvalidInput);
            }
            let desktop = self.desktop.as_mut().ok_or(Error::InvalidInput)?;
            let accepted = match target {
                crate::desktop::Target::SearchField => desktop.set_query(value),
                crate::desktop::Target::Password => desktop.set_password(value),
                _ => false,
            };
            if !accepted {
                return Err(Error::InvalidInput);
            }
            return self.invalidate();
        }
        if enabled && actions.set_value {
            match id {
                SemanticId::LibrarySearch => return self.set_search_query(value),
                SemanticId::FormInput => return self.set_form_value(value),
                _ => {}
            }
        }
        if id != SemanticId::Document || !enabled || !actions.set_value {
            return Err(Error::InvalidInput);
        }
        // Replaced text invalidates any pending pointer press/drag selection.
        self.end_press();
        let current_length = self.contents().ok_or(Error::InvalidUtf8)?.len();
        self.replace_text(0..current_length, value)
            .map_err(|error| self.storage_failed(error))?;
        self.focus = Focus::Document;
        self.caret = value.len();
        self.caret_trailing = false;
        self.anchor = self.caret;
        self.update_edit_status();
        self.ensure_caret();
        self.invalidate()
    }

    /// Both tools borrow the same document owner; switching never saves,
    /// reopens, copies, or changes the document's storage authority.
    pub fn switch_tool(&mut self) -> Result<(), Error> {
        if self.screen != Screen::Editor || self.document.is_saving() {
            return Err(Error::InvalidInput);
        }
        self.dismiss_document_menu();
        self.tool = match self.tool {
            DocumentTool::Write => DocumentTool::Read,
            DocumentTool::Read => DocumentTool::Write,
        };
        self.end_press();
        self.focus = Focus::Document;
        self.invalidate()
    }

    pub fn save(&mut self) -> Result<(), Error> {
        // The read tool never acquires write authority, including direct callers.
        if self.tool == DocumentTool::Read {
            return Err(Error::InvalidInput);
        }
        if self.dismiss_document_menu() {
            self.invalidate()?;
        }
        if !self.document.is_dirty() {
            // Keep the SDK's available/read-only/uncertainty checks even for
            // unchanged bytes; an old loaded revision is not a new success.
            let outcome = self.document.save().map_err(|e| self.save_failed(e))?;
            let revision = match outcome {
                SaveOutcome::Unchanged { revision } | SaveOutcome::Saved { revision } => revision,
            };
            self.status = Status::Saved { revision };
            return self.invalidate();
        }
        if let Err(error) = self.document.begin_save() {
            return Err(self.save_failed(error));
        }
        self.status = Status::Saving {
            completed: 0,
            total: self.document.draft().map_or(0, |d| d.contents.len()),
        };
        self.focus = Focus::CancelSave;
        self.invalidate()
    }
    /// Performs at most one real APPEND/COMMIT exchange. The adapter can
    /// service input/render and invoke cancel between successive calls.
    pub fn advance_save(&mut self) -> Result<bool, Error> {
        let copying = self.document.is_copy();
        match self.document.save_next() {
            Ok(SaveProgress::Writing { completed, total }) => {
                // Waiting for the project service is no progress to paint.
                let status = Status::Saving { completed, total };
                if self.status != status {
                    self.status = status;
                    self.invalidate()?;
                }
                Ok(false)
            }
            Ok(SaveProgress::Saved { revision }) => {
                self.focus = Focus::Document;
                self.status = if copying {
                    self.finish_copy(revision)
                } else {
                    if let Some((_, loaded)) = &mut self.place {
                        *loaded = revision;
                    }
                    Status::Saved { revision }
                };
                if self.app_close == AppClose::Saving {
                    // This is the validated COMMIT result, not a local dirty flag
                    // or a request to save. Closing does not need a list refresh.
                    self.app_close = AppClose::Ready;
                } else if self.back_after_save {
                    self.back_after_save = false;
                    self.screen = Screen::Material;
                    self.focus = Focus::New;
                    self.refresh()?;
                }
                self.invalidate()?;
                Ok(true)
            }
            Err(error) => {
                self.back_after_save = false;
                self.app_close = AppClose::None;
                Err(self.save_failed(error))
            }
        }
    }
    /// A save that met another stored version asks which one stays. Nothing was
    /// written, so the caller still gets the error and closes nothing.
    fn save_failed(&mut self, error: StorageError) -> Error {
        let copying = self.document.discard_copy();
        let shown = self.storage_failed(error);
        // Protected files have no decision yet; the draft stays open.
        if error == StorageError::Conflict && !copying && !self.document.is_project() {
            // A failed read has already replaced the status.
            let _ = self.show_conflict();
        }
        shown
    }
    /// Read the stored version again and show it beside the draft. The draft
    /// stays as it is until the person decides.
    #[inline(never)]
    fn show_conflict(&mut self) -> Result<(), Error> {
        self.end_press();
        self.back_after_save = false;
        self.app_close = AppClose::None;
        self.document_menu = None;
        let own = |name: &[u8]| {
            let mut own = [0; volume_core::NAME];
            own[..name.len()].copy_from_slice(name);
            (own, name.len() as u8)
        };
        // An earlier version that was shown is not the stored one of now.
        self.forget_comparison();
        self.workspace.draft_name = self.document.draft().map(|draft| own(draft.name));
        self.workspace.stored_revision = None;
        match self.document.view_stored() {
            // Project bytes would not open, so they cannot replace the draft.
            Ok(_)
                if self
                    .document
                    .viewed_history()
                    .is_some_and(|text| is_project(text.as_bytes())) =>
            {
                self.document.forget_history();
            }
            Ok(revision) => {
                self.workspace.stored_revision = Some(revision);
                self.workspace.history_name = self.document.stored_name().map(own);
                if !self.document.renamed() {
                    // Keeping the draft keeps the stored name.
                    self.workspace.draft_name = self.workspace.history_name;
                }
            }
            // Gone, damaged, not text or too large to show: the draft can still
            // become a new file.
            Err(_) if !self.document.is_closed() => {}
            Err(error) => {
                self.screen = Screen::Editor;
                self.focus = Focus::Document;
                return Err(self.storage_failed(error));
            }
        }
        self.screen = Screen::Conflict;
        self.question_at = self.cursor;
        // Enter decides nothing until the person has moved to a choice.
        self.focus = Focus::FormCancel;
        self.compare(0);
        self.invalidate()
    }
    fn decided(&mut self) {
        self.screen = Screen::Editor;
        self.focus = Focus::Document;
        self.forget_comparison();
    }
    /// The draft goes on top; the stored version stays in the history.
    pub fn keep_mine(&mut self) -> Result<(), Error> {
        if self.screen != Screen::Conflict || !self.view().can_keep_mine() {
            return Err(Error::InvalidInput);
        }
        self.document
            .keep_draft()
            .map_err(|e| self.storage_failed(e))?;
        self.workspace.metadata = None;
        self.decided();
        self.save()
    }
    /// The stored version, exactly as it was compared, replaces the draft.
    pub fn use_stored(&mut self) -> Result<(), Error> {
        if self.screen != Screen::Conflict || !self.view().can_use_stored() {
            return Err(Error::InvalidInput);
        }
        self.document
            .use_stored()
            .map_err(|e| self.storage_failed(e))?;
        self.decided();
        self.finish_open(None, DocumentTool::Write)
    }
    /// The draft becomes a new file; the stored version is left alone.
    pub fn keep_both(&mut self) -> Result<(), Error> {
        if self.screen != Screen::Conflict {
            return Err(Error::InvalidInput);
        }
        self.copy_draft(false)?;
        self.history.clear();
        self.workspace.metadata = None;
        self.decided();
        self.save()
    }
    /// A second file with the text, name and groups of the open one, which
    /// stays open when the copy cannot be stored.
    fn duplicate(&mut self) -> Result<(), Error> {
        if !self.clean_operation(true)? {
            return Ok(());
        }
        self.copy_draft(false)?;
        self.save()
    }
    /// The stored copy gets the groups of the file it was made of.
    fn finish_copy(&mut self, revision: u64) -> Status {
        self.place = None;
        self.history.clear();
        let grouped = match self.workspace.metadata.take() {
            Some(stat) if (stat.tags, stat.kind, stat.collection) != (0, 0, 0) => self
                .document
                .set_metadata(revision, stat.tags, stat.kind, stat.collection),
            _ => Ok(revision),
        };
        match grouped {
            Ok(revision) => {
                self.place = self.document.draft().map(|d| (d.object, revision));
                Status::Saved { revision }
            }
            Err(error) => {
                self.storage_failed(error);
                self.copy_stored = self.document.is_uncertain();
                Status::CopySavedAssignmentFailed
            }
        }
    }
    fn copy_draft(&mut self, history: bool) -> Result<(), Error> {
        let mut all = [ListEntry::EMPTY; PER_DOMAIN];
        let count = self
            .document
            .list(&mut all)
            .map_err(|e| self.storage_failed(e))?;
        let object = self.free_object()?;
        let mut name = [0; volume_core::NAME];
        let draft = self.document.draft().ok_or(Error::InvalidInput)?;
        let source = match &self.workspace.history_name {
            Some((bytes, len)) if history => &bytes[..*len as usize],
            _ => draft.name,
        };
        let name = crate::workspace::suggested_name(Some(source), &all[..count], &mut name);
        if history {
            self.document.copy_viewed_history(object, name)
        } else {
            self.document.keep_both(object, name)
        }
        .map_err(|e| self.storage_failed(e))
    }
    pub fn cancel_save(&mut self) -> Result<(), Error> {
        // Even a refused/failed ABORT must not leave an automatic app close armed.
        self.app_close = AppClose::None;
        let cancelled = self.document.cancel_save();
        self.document.discard_copy();
        if let Err(error) = cancelled {
            return Err(self.storage_failed(error));
        }
        self.back_after_save = false;
        self.status = Status::Cancelled;
        self.focus = Focus::Document;
        self.invalidate()
    }

    /// Request an application-local save/discard/cancel decision. The native
    /// adapter authenticates the request; this method grants no authority and
    /// neither closes endpoints nor exits the process.
    pub fn request_app_close(&mut self) -> Result<(), Error> {
        if matches!(self.app_close, AppClose::Confirm | AppClose::Saving) || self.app_close_ready()
        {
            return Ok(());
        }
        self.app_close = AppClose::None;
        if self.document.is_saving() {
            // An unrelated save keeps its progress, focus and explicit cancel
            // route. Do not silently abort it or arm a close after it finishes.
            return Err(Error::Storage(StorageError::Busy));
        }
        // Restoring local bytes after an unknown COMMIT or conflict is not
        // proof that the stored revision is safe to leave behind: the question
        // says that the last answer is unknown.
        if self.document.is_uncertain() {
            self.status = self.uncertain_status();
        } else if !self.document.is_dirty() {
            if self.document.is_conflicted() {
                return Err(self.failed(Error::Storage(StorageError::Conflict)));
            }
            self.app_close = AppClose::Ready;
            return Ok(());
        }
        self.dismiss_document_menu();
        // The other version may change before the person comes back.
        self.forget_comparison();
        self.back_after_save = false;
        self.app_close = AppClose::Confirm;
        self.screen = Screen::ConfirmClose;
        self.focus = Focus::KeepEditing;
        self.end_press();
        self.invalidate()
    }

    /// A completed close decision, not an observed process exit. The caller
    /// still owns endpoint cleanup. New edits or an active upload prevent exit.
    pub fn app_close_ready(&self) -> bool {
        self.app_close == AppClose::Ready
            && !self.document.is_dirty()
            && !self.document.is_saving()
            && !self.render_exhausted
    }

    pub fn request_back(&mut self) -> Result<(), Error> {
        self.dismiss_document_menu();
        if self.document.is_saving() {
            return Err(self.failed(Error::Storage(StorageError::Busy)));
        }
        self.app_close = AppClose::None;
        if self.document.is_dirty() {
            self.place = None;
            self.screen = Screen::ConfirmClose;
            self.focus = Focus::KeepEditing;
        } else {
            self.screen = Screen::Material;
            self.focus = self.first_focus();
            // Preserve an explicit choice among matches even if it is now the only one.
            let was_multiple = self.object_count > 1;
            self.refresh()?;
            // A refresh can move a document even without a search. Match its revision.
            // A copy may have added the second row. Keep row focus off a search
            // that became ambiguous while the document was open.
            let select_row =
                was_multiple || (self.workspace.query_len == 0 && self.object_count > 1);
            if self.screen == Screen::Material
                && self.editable
                && (select_row || self.workspace.query_len != 0)
            {
                for (index, entry) in self.objects[..self.object_count].iter().enumerate() {
                    if self.opened_entry(entry) {
                        if select_row {
                            self.focus = Focus::Object(index);
                        } else if self.object_count == 1 {
                            // Keep typing focus without losing the explicitly opened result.
                            self.workspace.returned_hit = true;
                            self.focus = Focus::Search;
                        }
                        break;
                    }
                }
            }
        }
        self.end_press();
        self.reveal_focus()
    }
    fn activate(&mut self, focus: Focus) -> Result<(), Error> {
        match focus {
            Focus::Search => {
                self.focus = Focus::Search;
                // Sheets can save a new revision without updating the Files list.
                if self.in_sheets.is_some() {
                    return self.refresh();
                }
                self.invalidate()
            }
            Focus::Documents => {
                let focus = if self.workspace.query_len != 0 {
                    Focus::Search
                } else {
                    Focus::Filter
                };
                self.workspace.query.fill(0);
                self.workspace.query_len = 0;
                self.list_scroll = 0;
                self.apply_filter(ListFilter::All, focus)
            }
            Focus::Filter => {
                self.load_collections()?;
                self.screen = Screen::Filter;
                self.focus = self
                    .workspace
                    .filter_slot()
                    .map_or(Focus::FormCancel, Focus::FilterSlot);
                self.invalidate()
            }
            Focus::Rename => self.begin_rename(),
            Focus::Organize => self.begin_organize(),
            Focus::History => self.begin_history(),
            Focus::Object(index)
            | Focus::FileVersions(index)
            | Focus::FileOpen(index)
            | Focus::FileRead(index) => {
                let entry = *self.objects[..self.object_count]
                    .get(index)
                    .ok_or(Error::InvalidInput)?;
                let reading = matches!(focus, Focus::FileRead(_));
                match self.document.open_listed(&entry) {
                    Err(StorageError::ProjectDamaged) if !reading => {
                        return self.recover(entry.object, 1)
                    }
                    opened => opened.map_err(|e| self.storage_failed(e))?,
                }
                self.finish_open(
                    Some(entry.revision),
                    if reading {
                        DocumentTool::Read
                    } else {
                        DocumentTool::Write
                    },
                )?;
                if matches!(focus, Focus::FileVersions(_)) {
                    self.show_history(true)?;
                }
                Ok(())
            }
            Focus::FormInput => {
                self.focus = Focus::FormInput;
                self.invalidate()
            }
            Focus::FormConfirm => self.confirm_form(),
            Focus::FormCancel => self.cancel_workspace(),
            Focus::CollectionSlot(i) => self.select_collection(i),
            Focus::FilterSlot(i) => self.choose_filter(i),
            Focus::HistoryVersion(crate::workspace::CURRENT) => {
                if !self
                    .view()
                    .history_slots()
                    .contains(&crate::workspace::CURRENT)
                {
                    return Err(Error::InvalidInput);
                }
                self.show_current()
            }
            Focus::HistoryVersion(i) => self.select_history(i),
            Focus::RestoreHistory => self.restore_selected_history(),
            Focus::CopyHistory => {
                if !self.view().can_copy_history() {
                    return Err(Error::InvalidInput);
                }
                self.copy_draft(true)?;
                self.forget_comparison();
                self.workspace.metadata = None;
                self.history.clear();
                self.show_draft();
                self.save()
            }
            Focus::KeepMine => self.keep_mine(),
            Focus::UseStored => self.use_stored(),
            Focus::New => self.create(),
            Focus::Refresh => {
                self.refresh()?;
                // Only an explicit refresh displays usage. A warning takes precedence.
                if self.workspace.filter != ListFilter::Projects
                    && matches!(self.idle_status, Status::Ready)
                    && matches!(
                        self.status,
                        Status::Ready
                            | Status::Opened
                            | Status::Saved { .. }
                            | Status::Renamed
                            | Status::Organized { .. }
                            | Status::Restored { .. }
                            | Status::Deleted
                            | Status::Undeleted
                            | Status::Purged
                            | Status::Failed(Error::Storage(StorageError::Service(
                                volume_core::Status::Busy
                            )))
                    )
                {
                    let space = match self.document.personal_space() {
                        Ok(space) => space,
                        Err(StorageError::Service(volume_core::Status::NoSys)) => return Ok(()),
                        Err(error) => return Err(self.storage_failed(error)),
                    };
                    self.workspace.allocation = Some(space);
                    self.workspace.localize_space();
                    self.status = Status::Ready;
                }
                Ok(())
            }
            Focus::Previous | Focus::Next if self.screen == Screen::Deleted => {
                let rows = self.screen_layout().deleted_rows();
                let top = self.workspace.deleted_scroll;
                let next = if matches!(focus, Focus::Previous) {
                    top.saturating_sub(rows)
                } else {
                    top + rows
                };
                self.workspace.deleted_scroll = next;
                self.focus_deleted(next);
                self.invalidate()
            }
            Focus::Previous | Focus::Next
                if matches!(self.screen, Screen::History | Screen::Conflict) =>
            {
                self.focus = focus;
                self.page_comparison(matches!(focus, Focus::Next))
            }
            Focus::Previous | Focus::Next => {
                let rows = self.list_layout().list_rows();
                self.list_scroll = if matches!(focus, Focus::Previous) {
                    self.list_scroll.saturating_sub(rows)
                } else {
                    self.list_scroll
                        .saturating_add(rows)
                        .min(self.object_count.saturating_sub(1))
                };
                self.focus = if self.object_count > 0 {
                    Focus::Object(self.list_scroll)
                } else {
                    Focus::New
                };
                self.invalidate()
            }
            Focus::Back => self.request_back(),
            Focus::Document => Ok(()),
            Focus::Save => self.save(),
            Focus::CancelSave => self.cancel_save(),
            Focus::KeepEditing => {
                self.app_close = AppClose::None;
                (self.screen, self.focus) = if self.document.draft().is_some() {
                    (Screen::Editor, Focus::Document)
                } else {
                    (Screen::Material, self.first_focus())
                };
                self.invalidate()
            }
            Focus::SaveAndBack | Focus::Discard if self.screen == Screen::Kept => {
                self.answer_kept(self.focus == Focus::SaveAndBack)
            }
            Focus::SaveAndBack => {
                if !self.can_save() {
                    return Err(Error::InvalidInput);
                }
                let close_app = self.app_close == AppClose::Confirm;
                self.screen = Screen::Editor;
                if let Err(error) = self.save() {
                    self.app_close = AppClose::None;
                    return Err(error);
                }
                if close_app {
                    self.app_close = if self.document.is_saving() {
                        AppClose::Saving
                    } else {
                        // save() validated an unchanged revision; no upload exists.
                        AppClose::Ready
                    };
                } else {
                    self.back_after_save = true;
                }
                Ok(())
            }
            Focus::Discard => {
                let close_app = self.app_close == AppClose::Confirm;
                // The question about an unknown answer can come without a document.
                if self.document.draft().is_some() {
                    self.document
                        .discard_changes()
                        .map_err(|e| self.storage_failed(e))?;
                }
                self.history.clear();
                self.screen = Screen::Material;
                self.focus = Focus::New;
                self.status = Status::Ready;
                if close_app {
                    // Explicitly abandoning this draft does not promise rollback
                    // of an uncertain stored result and performs no new I/O.
                    self.app_close = AppClose::Ready;
                    self.invalidate()
                } else {
                    self.refresh()
                }
            }
            Focus::Tool => self.switch_tool(),
            Focus::ContextMenu => {
                let button = self.list_layout().context_menu;
                self.open_document_menu(Some((button.x, button.y + button.height)))
            }
            Focus::RecentlyDeleted => self.open_deleted(),
            Focus::DeletedItem(index) if self.editable => {
                self.change_library(LibraryChange::Restore(index))
            }
            Focus::DeletedItem(index) => {
                self.focus_deleted(index);
                self.invalidate()
            }
            Focus::RestoreDeleted => {
                self.change_library(LibraryChange::Restore(self.workspace.selected_deleted))
            }
            Focus::PurgeAll => self.begin_purge_all(),
        }
    }
    #[inline(never)]
    fn end_press(&mut self) {
        self.pressed = None;
        self.dragging = false;
    }
    /// Start another action: no press and no document menu stays.
    #[inline(never)]
    fn close_menu(&mut self) -> bool {
        self.end_press();
        self.dismiss_document_menu()
    }
    #[inline(never)]
    fn dismiss_document_menu(&mut self) -> bool {
        self.menu_pressed = None;
        self.document_menu.take().is_some()
    }
    fn open_document_menu(&mut self, pointer: Option<(u32, u32)>) -> Result<(), Error> {
        if self.screen != Screen::Editor
            || self.document.is_saving()
            || self.document.is_closed()
            || self.contents().is_none()
            || self.desktop_overlay()
        {
            return Ok(());
        }
        let layout = self.screen_layout();
        let (x, y) = pointer.unwrap_or_else(|| {
            let at = layout.text_metrics().position_with_affinity(
                self.contents().unwrap_or(""),
                self.caret,
                self.caret_trailing,
            );
            (
                layout.text_left() + (at.x_64 / 64) as u32 / self.viewport.scale().factor(),
                layout.text_top()
                    + at.row.saturating_sub(self.scroll).min(layout.rows()) as u32
                        * layout.line_height()
                    + layout.line_height(),
            )
        });
        self.document_menu = Some(DocumentMenu {
            bounds: Rect {
                x: x.clamp(8, self.viewport.logical_width() - 256),
                y: y.clamp(8, self.viewport.logical_height() - 216),
                width: 248,
                height: 208,
            },
            selected: 0,
        });
        self.end_press();
        self.menu_pressed = None;
        self.invalidate()
    }
    fn activate_menu_item(&mut self, index: usize) -> Result<(), Error> {
        if self.document_menu.is_none() || !self.view().menu_enabled(index) {
            return Err(Error::InvalidInput);
        }
        self.close_menu();
        self.invalidate()?;
        match index {
            0 => {
                self.focus = Focus::Document;
                self.select_all();
                Ok(())
            }
            1 if self.view().opens_in_sheets() => self.open_in_sheets(),
            1 => self.switch_tool(),
            2 => self.save(),
            4 => self.change_library(LibraryChange::DeleteLoaded),
            5 => self.duplicate(),
            _ => Ok(()),
        }
    }
    fn menu_key(&mut self, event: KeyboardEvent) -> Result<(), Error> {
        self.menu_pressed = None;
        use PhysicalKey::*;
        let mods = event.modifiers;
        let press = event.action == KeyAction::Press;
        let mut initial = None;
        let reverse = match event.key {
            Escape if press => {
                self.dismiss_document_menu();
                return self.invalidate();
            }
            Up | Left => true,
            Down | Right => false,
            Tab => mods.shift(),
            _ if !press || mods.control() || mods.alt() || mods.super_key() => return Ok(()),
            Enter | KeypadEnter if !mods.shift() => {
                return self.activate_menu_item(self.document_menu.unwrap().selected);
            }
            Home | End => event.key == End,
            key => {
                let Some(byte) = us_character(key, true, false) else {
                    return Ok(());
                };
                initial = Some(byte);
                false
            }
        };
        let view = self.view();
        let selected = self.document_menu.unwrap().selected;
        let mut at = match event.key {
            Home => MENU_ORDER.len() - 1,
            End => 0,
            _ => MENU_ORDER.iter().position(|i| *i == selected).unwrap_or(0),
        };
        for _ in MENU_ORDER {
            at = (at + if reverse { MENU_ORDER.len() - 1 } else { 1 }) % MENU_ORDER.len();
            let next = MENU_ORDER[at];
            if view.menu_enabled(next)
                && initial.is_none_or(|ch| {
                    menu_initial(crate::render::menu_label(next, &view)) == char::from(ch)
                })
            {
                self.document_menu.as_mut().unwrap().selected = next;
                return self.invalidate();
            }
        }
        Ok(())
    }
    /// Reuse only the explicit selection, never a query from another document.
    fn find_selection(&mut self, reverse: bool) -> Result<(), Error> {
        let Some(term) = self.clipboard_selection() else {
            return Ok(());
        };
        // Match the Files query bound without ever taking a prefix. This
        // limits each search to QUERY byte comparisons per input byte.
        let len = term.len();
        if len > crate::workspace::QUERY {
            return Ok(());
        }
        let text = self.contents().ok_or(Error::InvalidUtf8)?.as_bytes();
        let selection = text::selection(self.anchor, self.caret);
        let mut matches = text.windows(len).enumerate();
        let mut wrap = None;
        while let Some((at, candidate)) = if reverse {
            matches.next_back()
        } else {
            matches.next()
        } {
            if candidate != term.as_bytes() || (at < selection.end && at + len > selection.start) {
                continue;
            }
            if (at < selection.start) == reverse {
                wrap = Some(at);
                break;
            }
            wrap.get_or_insert(at);
        }
        if let Some(at) = wrap {
            self.caret_trailing = false;
            self.anchor = at;
            return self.move_caret(at + len, true);
        }
        Ok(())
    }
    fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.contents().map_or(0, str::len);
        self.ensure_caret();
    }
    fn ensure_caret(&mut self) {
        let Some(text) = self
            .document
            .draft()
            .and_then(|d| core::str::from_utf8(d.contents).ok())
        else {
            return;
        };
        self.caret = text::boundary(text, self.caret);
        self.anchor = text::boundary(text, self.anchor);
        let layout = self.screen_layout();
        let row = layout
            .text_metrics()
            .position_with_affinity(text, self.caret, self.caret_trailing)
            .row;
        if row < self.scroll {
            self.scroll = row;
        }
        if row >= self.scroll + layout.rows() {
            self.scroll = row + 1 - layout.rows();
        }
    }
    pub fn insert(&mut self, replacement: &str) -> Result<(), Error> {
        if self.tool == DocumentTool::Read || self.document_menu.is_some() {
            return Err(Error::InvalidInput);
        }
        if self.screen != Screen::Editor || self.contents().is_none() {
            return Err(self.failed(Error::InvalidUtf8));
        }
        let range = text::selection(self.anchor, self.caret);
        let start = range.start;
        let layout = self.screen_layout();
        let metrics = layout.text_metrics();
        let old = self.view();
        let contents = old.contents.ok_or(Error::InvalidUtf8)?;
        let first_row = metrics.position_with_affinity(contents, start, true).row;
        let last_row = metrics.position(contents, contents.len()).row;
        let previous = (old.status, old.can_save, old.document_dirty, old.scroll);
        self.replace_text(range, replacement)
            .map_err(|e| self.storage_failed(e))?;
        self.caret = start + replacement.len();
        self.caret_trailing = false;
        self.anchor = self.caret;
        self.update_edit_status();
        self.ensure_caret();
        let view = self.view();
        if previous != (view.status, view.can_save, view.document_dirty, view.scroll)
            || self.desktop_overlay()
        {
            return self.invalidate();
        }
        let contents = view.contents.ok_or(Error::InvalidUtf8)?;
        let first_row = first_row.min(metrics.position_with_affinity(contents, start, true).row);
        let last_row = last_row.max(metrics.position(contents, contents.len()).row);
        let top = first_row.saturating_sub(self.scroll).min(layout.rows());
        let bottom = last_row
            .saturating_add(1)
            .saturating_sub(self.scroll)
            .min(layout.rows());
        // Edits can change the counts below the status even without a new message.
        if layout.status.height >= 48 {
            // Keep the intervening unchanged rows reusable.
            self.paint_damage.status = Some(
                Rect {
                    x: layout.editor.x,
                    width: layout.editor.width,
                    ..layout.status
                }
                .physical(self.viewport.scale()),
            );
        }
        // Keep the union until the whole current frame has been acknowledged.
        // Superseding a partially painted frame must not retain its stale rows.
        if bottom > top {
            self.paint_damage.include(
                Rect {
                    x: layout.editor.x,
                    y: layout.text_top() + top as u32 * layout.line_height(),
                    width: layout.editor.width,
                    height: (bottom - top) as u32 * layout.line_height(),
                }
                .physical(self.viewport.scale()),
            );
        }
        self.invalidate_generation()
    }
    // A collision pauses the original transfer. Cancellation keeps both
    // journals intact and an alternate name completes that same undo or redo.
    fn replay_name(&mut self, direction: Direction) -> Result<(), Error> {
        let (source, target) = self.history.journals(direction);
        let (object, original) = source.last_name().ok_or(Error::InvalidInput)?;
        if self.document.draft().map(|d| d.object) != Some(object) {
            self.history.clear();
            return Err(self.failed(Error::InvalidInput));
        }
        let name = if self.screen == Screen::Rename {
            &self.workspace.form[..self.workspace.form_len]
        } else {
            original
        };
        // Include items outside the active search or project.
        let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
        let count = match self.document.list(&mut entries) {
            Ok(count) => count,
            Err(e) => return Err(self.storage_failed(e)),
        };
        if entries[..count]
            .iter()
            .any(|entry| entry.object != object && &entry.name[..entry.name_length] == name)
        {
            if self.screen == Screen::Editor {
                self.begin_rename()?;
                self.workspace.name_replay = Some(direction);
                return Ok(());
            }
            self.focus = Focus::FormInput;
            self.workspace.form_selected = true;
            return self.invalidate();
        }
        match Self::rename_recorded(&mut self.document, target, name) {
            Ok(true) => source.pop(),
            Ok(false) => return self.cancel_workspace(),
            Err(e) => return Err(self.storage_failed(e)),
        }
        self.rename_status();
        self.cancel_workspace()
    }
    fn rename_recorded(
        document: &mut DocumentSession<'a, T>,
        journal: &mut Journal,
        name: &[u8],
    ) -> Result<bool, StorageError> {
        let draft = document.draft().ok_or(StorageError::NotLoaded)?;
        let object = draft.object;
        let mut old = zeroize::Zeroizing::new([0; volume_core::NAME]);
        let old = &mut old[..draft.name.len()];
        old.copy_from_slice(draft.name);
        document.rename_draft(name)?;
        if old == name {
            return Ok(false);
        }
        journal.record_name(object, old);
        Ok(true)
    }
    fn rename_status(&mut self) {
        self.update_edit_status();
        if self.status == Status::Dirty {
            self.status = Status::Renamed;
        }
    }
    /// Commit the inverse only after SDK validation succeeds. Staging it in
    /// a full journal before validation would evict a valid edit on failure.
    fn replace_recorded(
        document: &mut DocumentSession<'a, T>,
        journal: &mut Journal,
        range: Range<usize>,
        replacement: &[u8],
    ) -> Result<(), StorageError> {
        let removed = document
            .draft()
            .and_then(|draft| draft.contents.get(range.clone()))
            .ok_or(StorageError::InvalidRange)?;
        let mut saved = zeroize::Zeroizing::new([0; BYTES]);
        let Some(bytes) = saved.get_mut(..removed.len()) else {
            // The inverse cannot fit. A direct removal resets undo, and
            // replace_text drops redo. Undoing a large insertion resets
            // only redo, leaving earlier undo steps available.
            document.replace_range(range, replacement)?;
            journal.clear();
            return Ok(());
        };
        bytes.copy_from_slice(removed);
        let start = range.start;
        document.replace_range(range, replacement)?;
        journal.record(start, bytes, replacement.len(), false, false);
        Ok(())
    }
    fn replace_text(&mut self, range: Range<usize>, replacement: &str) -> Result<(), StorageError> {
        if range.is_empty() {
            // Ordinary typing needs no copy of removed text.
            let start = range.start;
            self.document.replace_range(range, replacement.as_bytes())?;
            let mut characters = replacement.chars();
            let Some(first) = characters.next() else {
                return Ok(());
            };
            self.history.undo.record(
                start,
                &[],
                replacement.len(),
                characters.next().is_none(),
                first.is_whitespace(),
            );
        } else {
            Self::replace_recorded(
                &mut self.document,
                &mut self.history.undo,
                range,
                replacement.as_bytes(),
            )?;
        }
        self.history.redo.clear();
        Ok(())
    }
    /// Reverts the newest draft edit, selecting restored text for text edits.
    pub fn undo(&mut self) -> Result<(), Error> {
        self.replay(false)
    }
    /// Transfer one edit between journals without saving or changing authority.
    fn replay(&mut self, redo: bool) -> Result<(), Error> {
        if self.tool == DocumentTool::Read
            || self.document_menu.is_some()
            || self.screen != Screen::Editor
        {
            return Err(Error::InvalidInput);
        }
        let direction = if redo {
            Direction::Redo
        } else {
            Direction::Undo
        };
        let (source, target) = self.history.journals(direction);
        if source.last_name().is_some() {
            return self.replay_name(direction);
        }
        let Some((range, removed)) = source.last() else {
            return Ok(());
        };
        // Defence in depth: a stale journal must never split a UTF-8 character.
        let valid = self
            .document
            .draft()
            .and_then(|draft| core::str::from_utf8(draft.contents).ok())
            .is_some_and(|text| text.get(range.clone()).is_some())
            && core::str::from_utf8(removed).is_ok();
        if !valid {
            self.history.clear();
            return Err(self.failed(Error::InvalidInput));
        }
        let restored = range.start + removed.len();
        if let Err(error) =
            Self::replace_recorded(&mut self.document, target, range.clone(), removed)
        {
            return Err(self.storage_failed(error));
        }
        source.pop();
        self.end_press();
        self.focus = Focus::Document;
        self.anchor = if redo { restored } else { range.start };
        self.caret = restored;
        self.caret_trailing = false;
        self.update_edit_status();
        self.ensure_caret();
        self.invalidate()
    }
    pub fn document_input_context(&self) -> bool {
        self.screen == Screen::Editor
            && self.document_menu.is_none()
            && matches!(self.focus, Focus::Document)
            && !self.desktop_overlay()
            && !self.document.is_saving()
            && self.sound()
    }
    /// Returns only the current explicit selection. The native input broker
    /// separately authenticates the actual copy gesture and active window.
    pub fn clipboard_selection(&self) -> Option<&str> {
        if !self.document_input_context() {
            return None;
        }
        let range = text::selection(self.anchor, self.caret);
        if range.is_empty() {
            return None;
        }
        self.contents()?.get(range)
    }
    /// Called only after clipboard delivery and the original input ACK.
    /// DocumentSession performs its existing atomic size/rights validation.
    pub fn paste_clipboard(&mut self, value: &str) -> Result<(), Error> {
        if !self.document_input_context() || !self.editable() || value.is_empty() {
            return Ok(());
        }
        self.insert(value)
    }
    pub fn clipboard_feedback(&mut self, status: Status) -> Result<(), Error> {
        if !matches!(
            status,
            Status::ClipboardCopied
                | Status::ClipboardEmpty
                | Status::ClipboardSelection
                | Status::ClipboardTooLong
                | Status::ClipboardUnavailable
        ) || self.document_menu.is_some()
            || self.document.is_saving()
            || !self.sound()
        {
            return Ok(());
        }
        self.status = status;
        self.invalidate()
    }
    /// What an unknown answer leaves behind.
    fn uncertain_status(&self) -> Status {
        match (self.copy_stored, self.document.is_dirty()) {
            (false, _) => Status::Failed(Error::Storage(StorageError::Uncertain)),
            (true, false) => Status::CopySavedAssignmentFailed,
            // Text typed since then is not in the stored copy.
            (true, true) => Status::Failed(Error::Storage(StorageError::Closed)),
        }
    }
    fn update_edit_status(&mut self) {
        self.status = if self.document.is_uncertain() {
            self.uncertain_status()
        } else if self.document.is_conflicted() {
            Status::Failed(Error::Storage(StorageError::Conflict))
        } else if self.document.is_closed() {
            Status::Failed(Error::Storage(StorageError::Closed))
        } else if self.document.is_dirty() {
            // Further typing cannot make a foreign device writable.
            match self.status {
                Status::Failed(FOREIGN) => self.status,
                _ => Status::Dirty,
            }
        } else {
            Status::Opened
        };
    }
    fn move_caret(&mut self, next: usize, extend: bool) -> Result<(), Error> {
        self.caret = next;
        if !extend {
            self.anchor = self.caret;
        }
        self.ensure_caret();
        self.invalidate()
    }
    fn tab(&mut self, reverse: bool) -> Result<(), Error> {
        // A held pointer action belongs to the selection at press time.
        self.end_press();
        let mut stops = TabStops {
            stops: [Focus::New; PER_DOMAIN + 12],
            count: 0,
        };
        // Every list below is the screen's visual reading order (row by row,
        // left to right) and equals the enabled controls of its semantic tree.
        match self.screen {
            Screen::Material => {
                let layout = self.list_layout();
                stops.add(Focus::Documents, self.workspace.can_return_to_documents());
                stops.add(Focus::Previous, self.list_scroll > 0);
                stops.add(
                    Focus::Next,
                    self.list_scroll + layout.list_rows() < self.object_count,
                );
                stops.add(Focus::New, self.editable);
                stops.add(Focus::Refresh, true);
                stops.add(Focus::Search, true);
                stops.add(Focus::Filter, true);
                let actions = self.file_actions(&layout);
                for i in 0..self.object_count {
                    stops.add(Focus::Object(i), true);
                    for action in actions.as_slice().as_flattened() {
                        stops.add(action.focus, action.after == i);
                    }
                }
                // After the rows and paging, as the coordinator's FR-O03 order requires.
                stops.add(Focus::RecentlyDeleted, true);
            }
            Screen::Editor => {
                let view = self.view();
                self.screen_layout()
                    .editor_buttons(&view, &mut |button, _, enabled| {
                        stops.add(button.focus(), enabled);
                    });
                stops.add(Focus::Document, !view.saving);
            }
            Screen::ConfirmClose | Screen::Kept => {
                stops.add(Focus::SaveAndBack, self.can_save());
                stops.add(Focus::KeepEditing, self.screen == Screen::ConfirmClose);
                stops.add(Focus::Discard, true);
            }
            _ => {
                // All deleted rows, also those of the other pages.
                if self.screen == Screen::Deleted {
                    stops.add(
                        Focus::PurgeAll,
                        self.editable && self.workspace.deleted_count > 0,
                    );
                    for i in 0..self.workspace.deleted_count {
                        stops.add(Focus::DeletedItem(i), true);
                    }
                }
                let unnamed = matches!(self.screen, Screen::Rename | Screen::Organize)
                    && self.workspace.form().is_empty();
                self.workspace_controls(|focus, _, enabled| {
                    let skip = match focus {
                        Focus::DeletedItem(_) | Focus::PurgeAll => true,
                        Focus::FormConfirm => unnamed,
                        _ => false,
                    };
                    stops.add(focus, enabled && !skip);
                });
            }
        }
        let TabStops {
            stops: choices,
            count,
        } = stops;
        let at = choices[..count]
            .iter()
            .position(|f| *f == self.focus)
            .unwrap_or(0);
        self.focus = choices[if reverse {
            (at + count - 1) % count
        } else {
            (at + 1) % count
        }];
        self.reveal_focus()
    }
    fn reveal_focus(&mut self) -> Result<(), Error> {
        if let Focus::DeletedItem(index) = self.focus {
            self.focus_deleted(index);
        }
        if let Focus::Object(index)
        | Focus::FileVersions(index)
        | Focus::FileOpen(index)
        | Focus::FileRead(index) = self.focus
        {
            let rows = self.list_layout().list_rows();
            self.list_scroll = self
                .list_scroll
                .min(index)
                .max((index + 1).saturating_sub(rows));
        }
        self.invalidate()
    }
    fn edit_workspace_field(&mut self, event: KeyboardEvent, query: bool) -> Result<(), Error> {
        if event.modifiers.control() && event.key == PhysicalKey::A {
            if query {
                return self.set_search_query("");
            }
            self.workspace.form_selected = true;
            return self.invalidate();
        }
        if event.modifiers.control() || event.modifiers.alt() || event.modifiers.super_key() {
            return Ok(());
        }
        let mut buffer = [0; crate::workspace::QUERY];
        let value = if query {
            self.workspace.query()
        } else {
            self.workspace.form()
        };
        buffer[..value.len()].copy_from_slice(value.as_bytes());
        let mut length = value.len();
        if !query && self.workspace.form_selected {
            length = 0;
        }
        if event.key == PhysicalKey::Backspace {
            let text = core::str::from_utf8(&buffer[..length]).map_err(|_| Error::InvalidUtf8)?;
            length = text::previous(text, length);
        } else if let Some(byte) = us_character(
            event.key,
            event.modifiers.shift(),
            event.modifiers.caps_lock,
        ) {
            let limit = if query {
                crate::workspace::QUERY
            } else {
                volume_core::NAME
            };
            if length >= limit {
                return Ok(());
            }
            buffer[length] = byte;
            length += 1;
        } else {
            return Ok(());
        }
        let value = core::str::from_utf8(&buffer[..length]).map_err(|_| Error::InvalidUtf8)?;
        if query {
            self.set_search_query(value)
        } else {
            self.set_form_value(value)
        }
    }
    #[inline(never)]
    fn key(&mut self, event: KeyboardEvent) -> Result<(), Error> {
        let slot = event.key as usize;
        if !matches!(event.action, KeyAction::Press | KeyAction::Repeat) {
            self.consumed_keys[slot] = false;
            return Ok(());
        }
        let press = event.action == KeyAction::Press;
        let mods = event.modifiers;
        let (shift, control) = (mods.shift(), mods.control());
        let (alt, logo) = (mods.alt(), mods.super_key());
        if self.document_menu.is_some() {
            self.consumed_keys[slot] = true;
            return self.menu_key(event);
        }
        if press {
            self.consumed_keys[slot] = false;
        } else if self.consumed_keys[slot] {
            return Ok(());
        }
        let accent = match event.key {
            PhysicalKey::LeftShift | PhysicalKey::RightShift => None,
            _ => self.pending_accent.take(),
        };
        if accent.is_some() && matches!(event.key, PhysicalKey::Escape | PhysicalKey::Backspace) {
            self.consumed_keys[slot] = true;
            return Ok(());
        }
        if event.key == PhysicalKey::Menu || (event.key == PhysicalKey::F10 && shift) {
            return if press {
                self.open_document_menu(None)
            } else {
                Ok(())
            };
        }
        if event.key == PhysicalKey::F4 && self.screen == Screen::Editor {
            return if press && !self.document.is_saving() {
                self.activate_focus_semantically(Focus::Tool)
            } else {
                Ok(())
            };
        }
        if self.screen == Screen::Material {
            if !(shift || control || alt || logo) && self.list_loaded {
                let next = match (self.focus, event.key) {
                    (Focus::Search, PhysicalKey::Down) => self.list_scroll,
                    (Focus::Object(i), PhysicalKey::Down) => i + 1,
                    (Focus::Object(i), PhysicalKey::Up) if i > 0 => i - 1,
                    _ => self.object_count,
                };
                if next < self.object_count {
                    self.end_press();
                    self.focus = Focus::Object(next);
                    return self.reveal_focus();
                }
            }
            if event.key == PhysicalKey::PageDown
                && self.list_scroll + self.list_layout().list_rows() < self.object_count
            {
                return self.activate_focus_semantically(Focus::Next);
            }
            if event.key == PhysicalKey::PageUp && self.list_scroll > 0 {
                return self.activate_focus_semantically(Focus::Previous);
            }
        }
        if press && self.screen == Screen::Material {
            if control && event.key == PhysicalKey::F {
                self.pressed = None;
                return self.activate(Focus::Search);
            }
            if event.key == PhysicalKey::F5 && !(shift || control || alt || logo) {
                return self.activate_focus_semantically(Focus::Refresh);
            }
            if event.key == PhysicalKey::R && alt && !control && !logo {
                return self.activate_focus_semantically(Focus::RecentlyDeleted);
            }
            if event.key == PhysicalKey::H && alt && !control && !logo {
                if let Some([versions, ..]) = self.file_actions(&self.list_layout()) {
                    return self.activate_focus_semantically(versions.focus);
                }
            }
            if let Focus::Object(index) = self.focus {
                if event.key == PhysicalKey::Delete && !shift && !control && !alt {
                    return self.change_library(LibraryChange::Delete(index));
                }
            }
        }
        if self.editable
            && press
            && self.screen == Screen::Deleted
            && event.key == PhysicalKey::Delete
        {
            if let Focus::DeletedItem(index) = self.focus {
                if shift && !control {
                    return self.begin_purge(index);
                }
            }
        }
        if press && self.screen == Screen::Editor {
            if event.key == PhysicalKey::F2 {
                return self.begin_rename();
            }
            if control && event.key == PhysicalKey::G {
                return self.begin_organize();
            }
            // Ctrl+Alt+H is the host's trusted high-contrast toggle, not History.
            if alt && !control && event.key == PhysicalKey::H {
                return self.begin_history();
            }
        }
        if event.key == PhysicalKey::Escape && press && is_workspace(self.screen) {
            return self.cancel_workspace();
        }
        if press && self.screen == Screen::History && !(shift || control || alt || logo) {
            if let Focus::HistoryVersion(i) = self.focus {
                let slots = self.view().history_slots();
                if let Some(at) = slots.iter().position(|&slot| slot == i) {
                    let next = match event.key {
                        PhysicalKey::Left => at.checked_sub(1),
                        PhysicalKey::Right => Some(at + 1),
                        PhysicalKey::Home => Some(0),
                        PhysicalKey::End => Some(slots.len() - 1),
                        _ => None,
                    };
                    if let Some(&slot) = next.and_then(|j| slots.get(j)) {
                        if slot == i && slot == self.workspace.selected_history() {
                            return Ok(());
                        }
                        return self.activate_focus_semantically(Focus::HistoryVersion(slot));
                    }
                }
            }
        }
        if matches!(self.screen, Screen::History | Screen::Conflict)
            && matches!(event.key, PhysicalKey::PageUp | PhysicalKey::PageDown)
        {
            return self.page_comparison(event.key == PhysicalKey::PageDown);
        }
        if event.key == PhysicalKey::Tab && press {
            return self.tab(shift);
        }
        if event.key == PhysicalKey::Escape && press {
            return match self.screen {
                // Leave the query intact without arming a result for Delete.
                Screen::Material if self.focus == Focus::Search => self.tab(false),
                Screen::ConfirmClose => self.activate_focus_semantically(Focus::KeepEditing),
                Screen::Editor => self.activate_focus_semantically(Focus::Back),
                _ => Ok(()),
            };
        }
        if control && press && self.screen == Screen::Editor {
            if event.key == PhysicalKey::S {
                // A read-only grant must show the SDK's ReadOnly refusal (UX-SR
                // negative cases, NATIVE-MATERIAAL-PROBE recover); the Read
                // tool and other disabled states stay silent.
                return if self.view().save_works()
                    || (!self.editable && self.tool == DocumentTool::Write)
                {
                    self.save()
                } else {
                    Ok(())
                };
            }
            if event.key == PhysicalKey::F && !alt && !logo {
                return self.find_selection(shift);
            }
            if event.key == PhysicalKey::A && matches!(self.focus, Focus::Document) {
                self.select_all();
                return self.invalidate();
            }
        }
        if self.screen == Screen::Material && matches!(self.focus, Focus::Search) {
            if matches!(event.key, PhysicalKey::Enter | PhysicalKey::KeypadEnter) {
                if self.list_scroll < self.object_count {
                    return self.activate(Focus::Object(self.list_scroll));
                }
                return self.invalidate();
            }
            return self.edit_workspace_field(event, true);
        }
        if matches!(self.screen, Screen::Rename | Screen::Organize)
            && matches!(self.focus, Focus::FormInput)
        {
            if matches!(event.key, PhysicalKey::Enter | PhysicalKey::KeypadEnter) {
                return self.confirm_form();
            }
            if self.screen == Screen::Organize
                && matches!(event.key, PhysicalKey::Up | PhysicalKey::Down)
            {
                let i = self.workspace.selected_collection;
                return self.select_collection(if event.key == PhysicalKey::Up {
                    (i + volume_core::COLLECTIONS - 1) % volume_core::COLLECTIONS
                } else {
                    (i + 1) % volume_core::COLLECTIONS
                });
            }
            return self.edit_workspace_field(event, false);
        }
        if !matches!(self.focus, Focus::Document) || self.screen != Screen::Editor {
            if press
                && matches!(
                    event.key,
                    PhysicalKey::Enter | PhysicalKey::KeypadEnter | PhysicalKey::Space
                )
            {
                return self.activate_focus_semantically(self.focus);
            }
            return Ok(());
        }
        if self.document.is_saving() {
            return Ok(());
        }
        let Some(contents) = self.contents() else {
            return Err(self.failed(Error::InvalidUtf8));
        };
        let selected = text::selection(self.anchor, self.caret);
        let layout = self.screen_layout();
        let metrics = layout.text_metrics();
        let current = metrics.position_with_affinity(contents, self.caret, self.caret_trailing);
        let mut trailing = event.key == PhysicalKey::End;
        let mut scroll = self.scroll;
        let next = match event.key {
            PhysicalKey::Left => Some(if !shift && !selected.is_empty() {
                selected.start
            } else {
                text::previous(contents, self.caret)
            }),
            PhysicalKey::Right => Some(if !shift && !selected.is_empty() {
                selected.end
            } else {
                text::next(contents, self.caret)
            }),
            PhysicalKey::Home if control => Some(0),
            PhysicalKey::End if control => Some(contents.len()),
            PhysicalKey::Home => Some(metrics.byte_at(
                contents,
                VisualPosition {
                    row: current.row,
                    x_64: 0,
                },
            )),
            PhysicalKey::End => Some(metrics.byte_at(
                contents,
                VisualPosition {
                    row: current.row,
                    x_64: u64::MAX,
                },
            )),
            PhysicalKey::Up | PhysicalKey::Down | PhysicalKey::PageUp | PhysicalKey::PageDown => {
                // Leave one visual row in common between pages, even with wrapping.
                let page = layout.rows().saturating_sub(1).max(1);
                let target_row = match event.key {
                    PhysicalKey::PageUp => {
                        scroll = scroll.saturating_sub(page);
                        if current.row < page {
                            self.caret_trailing = false;
                            return self.move_caret(0, shift);
                        }
                        current.row - page
                    }
                    PhysicalKey::PageDown => {
                        let last = metrics.position(contents, contents.len()).row;
                        scroll = (scroll + page).min((last + 1).saturating_sub(layout.rows()));
                        current.row + page
                    }
                    PhysicalKey::Up => current.row.saturating_sub(1),
                    _ => current.row + 1,
                };
                let next = metrics.byte_at(
                    contents,
                    VisualPosition {
                        row: target_row,
                        x_64: current.x_64,
                    },
                );
                trailing = metrics.position(contents, next).row > target_row;
                Some(next)
            }
            _ => None,
        };
        if let Some(next) = next {
            self.scroll = scroll;
            self.caret_trailing = trailing;
            return self.move_caret(next, shift);
        }
        if matches!(event.key, PhysicalKey::Z | PhysicalKey::Y)
            && control
            && !shift
            && !alt
            && !logo
        {
            return if self.tool == DocumentTool::Write {
                self.replay(event.key == PhysicalKey::Y)
            } else {
                Ok(())
            };
        }
        if control || logo || mods.left_alt || self.tool == DocumentTool::Read {
            return Ok(());
        }
        // US Set 1: opt in with Right Alt + ' or ". Plain quotes remain printable.
        if mods.right_alt {
            if press && self.editable && self.document_input_context() {
                if let Some(accent) = us_accent(event.key, mods) {
                    self.consumed_keys[slot] = true;
                    self.pending_accent = Some(accent);
                }
            }
            return Ok(());
        }
        match event.key {
            PhysicalKey::Backspace => {
                if selected.is_empty() {
                    self.anchor = text::previous(contents, self.caret);
                }
                self.insert("")
            }
            PhysicalKey::Delete => {
                if selected.is_empty() {
                    self.anchor = text::next(contents, self.caret);
                }
                self.insert("")
            }
            PhysicalKey::Enter | PhysicalKey::KeypadEnter => {
                self.insert(line_ending(contents, selected))
            }
            key => {
                let Some(byte) = us_character(key, shift, mods.caps_lock) else {
                    return Ok(());
                };
                self.insert(accented(accent, byte, &mut [0; 2]))
            }
        }
    }
    // Share viewport conversion across input paths in the fixed-size native image.
    #[inline(never)]
    fn list_layout(&self) -> Layout {
        Layout::new(self.viewport)
    }
    #[inline(never)]
    fn screen_layout(&self) -> Layout {
        Layout::for_screen(self.viewport, self.screen)
    }
    fn hit(&self, x: u32, y: u32) -> Option<Focus> {
        let layout = self.screen_layout();
        if is_workspace(self.screen) {
            let mut hit = None;
            self.workspace_controls(|focus, bounds, enabled| {
                if enabled && bounds.contains(x, y) {
                    hit = Some(focus);
                }
            });
            return hit;
        }
        let first = |controls: &[(&Rect, Focus, bool)]| {
            controls
                .iter()
                .find(|(bounds, _, enabled)| *enabled && bounds.contains(x, y))
                .map(|(_, focus, _)| *focus)
        };
        match self.screen {
            Screen::Material => {
                let more = self.list_scroll + layout.list_rows() < self.object_count;
                first(&[
                    (
                        &layout.documents,
                        Focus::Documents,
                        self.workspace.can_return_to_documents(),
                    ),
                    (&layout.search, Focus::Search, true),
                    (&layout.filter, Focus::Filter, true),
                    (&layout.recently_deleted, Focus::RecentlyDeleted, true),
                ])
                .or_else(|| {
                    for action in self.file_actions(&layout).as_slice().as_flattened() {
                        if action.bounds.contains(x, y) {
                            return Some(action.focus);
                        }
                    }
                    None
                })
                .or_else(|| {
                    first(&[
                        (&layout.new, Focus::New, self.editable),
                        (&layout.refresh, Focus::Refresh, true),
                        (&layout.list_previous, Focus::Previous, self.list_scroll > 0),
                        (&layout.list_next, Focus::Next, more),
                    ])
                })
                .or_else(|| {
                    (self.list_scroll..self.object_count)
                        .find(|index| {
                            let rect = layout.object(index - self.list_scroll);
                            rect.y + rect.height <= layout.list_bottom && rect.contains(x, y)
                        })
                        .map(Focus::Object)
                })
            }
            Screen::Editor => {
                let view = self.view();
                let mut hit = None;
                layout.editor_buttons(&view, &mut |button, bounds, enabled| {
                    if enabled && bounds.contains(x, y) {
                        hit = Some(button.focus());
                    }
                });
                hit.or_else(|| layout.editor.contains(x, y).then_some(Focus::Document))
            }
            _ => first(&[
                (&layout.modal_save, Focus::SaveAndBack, self.can_save()),
                (
                    &layout.modal_cancel,
                    Focus::KeepEditing,
                    self.screen == Screen::ConfirmClose,
                ),
                (&layout.modal_discard, Focus::Discard, true),
            ]),
        }
    }
    fn point_caret(&mut self, x: u32, y: u32, extend: bool) {
        if let Some(contents) = self.contents() {
            let layout = self.screen_layout();
            let x_64 = u64::from(x.saturating_sub(layout.text_left()))
                * u64::from(self.viewport.scale().factor())
                * 64;
            let row = y.saturating_sub(layout.text_top()) as usize / layout.line_height() as usize
                + self.scroll;
            let next = layout
                .text_metrics()
                .byte_at(contents, VisualPosition { row, x_64 });
            let trailing = layout.text_metrics().position(contents, next).row > row;
            self.caret = next;
            self.caret_trailing = trailing;
            if !extend {
                self.anchor = self.caret;
            }
            self.ensure_caret();
        }
    }
    pub fn deliver(&mut self, envelope: InputEnvelope) -> Result<(), Error> {
        if envelope.epoch != self.input_epoch {
            return Err(Error::InputEpoch);
        }
        if envelope.sequence == 0 || envelope.generation == 0 {
            return Err(Error::InvalidInput);
        }
        if let Event::Mouse { x, y, .. } = envelope.event {
            if x >= self.viewport.width() || y >= self.viewport.height() {
                return Err(Error::InvalidInput);
            }
        }
        // A replayed older envelope must not revert the contrast either.
        if envelope.sequence <= self.last_input {
            return Err(Error::StaleInput);
        }
        self.last_input = envelope.sequence;
        // Presentation state, not input: no focus or status change.
        if let Event::Appearance { high_contrast } = envelope.event {
            return self.system_appearance(high_contrast);
        }
        if let Event::Cancel(reason) = envelope.event {
            self.cancelled_through = self.cancelled_through.max(envelope.generation);
            if envelope.generation >= self.focus_generation {
                self.pending_accent = None;
                #[cfg(not(target_os = "none"))]
                if let Some(desktop) = &mut self.desktop {
                    desktop.cancel_input();
                }
                let hovered = self.cursor.take().is_some();
                let menu = self.close_menu();
                // A window switch (FocusLost) or a compositor resync (shell overlay,
                // window move, source Sync) is normal desktop behaviour, not an input
                // failure (#541); like Calculator, only lost input shows the banner.
                if matches!(reason, CancelReason::FocusLost | CancelReason::Resync) {
                    // A clean surface can retain its pixels, never its input generation.
                    if !self.dirty && !hovered && !menu {
                        #[cfg(not(target_os = "none"))]
                        if self.desktop.is_some() {
                            return self.invalidate();
                        }
                        return self.invalidate_generation();
                    }
                } else if self.sound() {
                    self.status = Status::InputLost;
                }
                self.invalidate()?;
            }
            return Ok(());
        }
        if envelope.generation <= self.cancelled_through
            || envelope.generation < self.focus_generation
        {
            return Err(Error::StaleInput);
        }
        if envelope.generation != self.focus_generation {
            self.pending_accent = None;
            #[cfg(not(target_os = "none"))]
            if let Some(desktop) = &mut self.desktop {
                desktop.cancel_input();
            }
            if self.close_menu() {
                self.invalidate()?;
            }
            self.focus_generation = envelope.generation;
        }
        if self.awaiting_input && envelope.event != Event::PointerLeave {
            self.awaiting_input = false;
            if self.sound() {
                self.status = if self.document.is_dirty() {
                    Status::Dirty
                } else if self.document.draft().is_some() && self.screen != Screen::Material {
                    Status::Opened
                } else {
                    self.idle_status
                };
            }
            self.invalidate()?;
        }
        match envelope.event {
            Event::PointerLeave => self.cancel_pointer(),
            Event::Appearance { .. } => Ok(()),
            #[cfg(not(target_os = "none"))]
            event if self.desktop_overlay() => {
                self.dismiss_document_menu();
                if let Event::Mouse { x, y, .. } = event {
                    self.cursor = Some((x, y));
                }
                let action = self.desktop.as_mut().unwrap().deliver(event, self.viewport);
                self.desktop_action(action)
            }
            #[cfg(not(target_os = "none"))]
            Event::Key(key)
                if key.key == PhysicalKey::Escape
                    && key.action == KeyAction::Press
                    && self.screen == Screen::Material
                    && self.desktop.is_some() =>
            {
                self.desktop.as_mut().unwrap().home();
                self.invalidate()
            }
            Event::Key(key) => self.key(key),
            Event::Mouse { input, x, y } => {
                self.cursor = Some((x, y));
                // The hand moves a little within a double click.
                self.question_at = self.question_at.filter(|at| {
                    matches!(self.screen, Screen::Conflict | Screen::Kept)
                        && at.0.abs_diff(x).max(at.1.abs_diff(y)) <= 8
                });
                let x = x / self.viewport.scale().factor();
                let y = y / self.viewport.scale().factor();
                if let Some(menu) = self.document_menu {
                    let hit = (0..6).find(|i| menu.item(*i).contains(x, y));
                    let left = input.changed.left() && input.buttons.left();
                    if left || (input.changed.right() && input.buttons.right()) {
                        self.menu_pressed = hit.filter(|i| left && self.view().menu_enabled(*i));
                        if let Some(index) = self.menu_pressed {
                            self.document_menu.as_mut().unwrap().selected = index;
                        }
                        if !menu.bounds.contains(x, y) {
                            self.dismiss_document_menu();
                        }
                    }
                    if input.changed.left() && !input.buttons.left() {
                        if let Some(index) = self.menu_pressed.take().filter(|i| Some(*i) == hit) {
                            self.activate_menu_item(index)?;
                            if self.library_change_pending() {
                                return Ok(());
                            }
                        }
                    }
                    return self.invalidate();
                }
                if input.changed.right()
                    && input.buttons.right()
                    && self.screen_layout().editor.contains(x, y)
                {
                    return self.open_document_menu(Some((x, y)));
                }
                if input.changed.left() && input.buttons.left() {
                    self.pending_accent = None;
                    self.pressed = self.hit(x, y);
                    if self.question_at.is_some() {
                        // One press only: a place that stays dead looks broken.
                        // These two drop text, so there the pointer must move.
                        if !matches!(self.pressed, Some(Focus::UseStored | Focus::Discard)) {
                            self.question_at = None;
                        }
                        self.pressed = None;
                    }
                    match self.pressed {
                        // Keep the footer's target equal to the focused row.
                        Some(Focus::DeletedItem(index)) => self.focus_deleted(index),
                        Some(focus) => self.focus = focus,
                        None => {}
                    }
                    if self.pressed == Some(Focus::Document) {
                        self.point_caret(x, y, false);
                        self.dragging = true;
                    }
                } else if self.dragging
                    && (input.buttons.left()
                        || (input.changed.left() && (input.dx != 0 || input.dy != 0)))
                {
                    // Button-up can carry the final movement. A stationary
                    // release must not hit-test again after scrolling.
                    self.point_caret(x, y, true);
                }
                if input.changed.left() && !input.buttons.left() {
                    self.dragging = false;
                    let pressed = self.pressed.take();
                    if let Some(target) = self.hit(x, y) {
                        let activate = match target {
                            // Only revision stops share a track.
                            Focus::HistoryVersion(_) => {
                                matches!(pressed, Some(Focus::HistoryVersion(_)))
                            }
                            Focus::DeletedItem(_) => false,
                            _ => pressed == Some(target),
                        };
                        if activate {
                            self.activate(target)?;
                            if self.library_change_pending() {
                                return Ok(());
                            }
                        }
                    }
                }
                self.invalidate()
            }
            Event::Cancel(_) => Ok(()),
        }
    }
}

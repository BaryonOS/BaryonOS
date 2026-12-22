//! Bounded presentation state for real volume objects; never an authority.
use nieuw_os_document_session::volume::{CollectionInfo, Deleted, ListFilter, Stat};
use nieuw_os_graphics::text::labels::UI;
use volume_core::{COLLECTIONS, NAME, PER_DOMAIN};

pub const QUERY: usize = 64;
pub const PREVIEW: usize = 2048;
/// After every document, the unassigned ones and the collections.
pub(crate) const PROTECTED_SLOT: usize = COLLECTIONS + 2;
pub(crate) const FILTER_SLOTS: usize = PROTECTED_SLOT + 1;

pub struct Workspace {
    /// Confirmed Files base theme, retained while high contrast is active.
    pub(crate) light: bool,
    pub(crate) query: [u8; QUERY],
    pub(crate) query_len: usize,
    pub(crate) form: [u8; NAME],
    pub(crate) form_len: usize,
    pub(crate) form_selected: bool,
    pub(crate) name_replay: Option<crate::undo::Direction>,
    pub(crate) collections: [CollectionInfo; COLLECTIONS],
    pub(crate) metadata: Option<Stat>,
    /// Only the visible list row, keyed by its listed object and revision.
    pub(crate) file_detail: Option<(u64, u64, crate::render::Label)>,
    pub(crate) detail_needs_refresh: bool,
    pub(crate) filter: ListFilter,
    /// The app was given a channel to the service of protected files.
    pub(crate) protected: bool,
    pub(crate) selected_collection: usize,
    pub(crate) selected_history: usize,
    pub(crate) preview: [u8; PREVIEW],
    pub(crate) preview_len: usize,
    pub(crate) preview_scroll: usize,
    pub(crate) preview_complete: bool,
    pub(crate) preview_total: usize,
    /// "Recent verwijderd" rows in the order `DocumentSession::deleted` returned.
    pub(crate) deleted: [Deleted; PER_DOMAIN],
    pub(crate) deleted_labels: [crate::render::Label; PER_DOMAIN],
    pub(crate) deleted_count: usize,
    pub(crate) selected_deleted: usize,
    pub(crate) deleted_scroll: usize,
}
impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}
impl Workspace {
    pub const fn new() -> Self {
        Self {
            light: false,
            query: [0; QUERY],
            query_len: 0,
            form: [0; NAME],
            form_len: 0,
            form_selected: false,
            name_replay: None,
            collections: [CollectionInfo {
                revision: 0,
                request_id: 0,
                present: false,
                name_length: 0,
                name: [0; NAME],
            }; COLLECTIONS],
            metadata: None,
            file_detail: None,
            detail_needs_refresh: false,
            filter: ListFilter::All,
            protected: false,
            selected_collection: 0,
            selected_history: 1,
            preview: [0; PREVIEW],
            preview_len: 0,
            preview_scroll: 0,
            preview_complete: false,
            preview_total: 0,
            deleted: [Deleted::EMPTY; PER_DOMAIN],
            deleted_labels: [crate::render::Label::new(); PER_DOMAIN],
            deleted_count: 0,
            selected_deleted: 0,
            deleted_scroll: 0,
        }
    }
    pub fn query(&self) -> &str {
        core::str::from_utf8(&self.query[..self.query_len]).unwrap_or("")
    }
    pub fn form(&self) -> &str {
        core::str::from_utf8(&self.form[..self.form_len]).unwrap_or("")
    }
    pub fn form_selected(&self) -> bool {
        self.form_selected
    }
    pub fn metadata(&self) -> Option<Stat> {
        self.metadata
    }
    pub fn collections(&self) -> &[CollectionInfo; COLLECTIONS] {
        &self.collections
    }
    pub fn filter(&self) -> ListFilter {
        self.filter
    }
    pub(crate) fn filter_slot(&self) -> Option<usize> {
        match self.filter {
            ListFilter::All => Some(0),
            ListFilter::Uncollected => Some(1),
            ListFilter::Collection(id) => {
                let index = usize::from(id).checked_sub(1)?;
                self.collections.get(index)?.present.then_some(index + 2)
            }
            ListFilter::Projects => Some(PROTECTED_SLOT),
        }
    }
    /// The heading of the list and its full name. A new file goes where the
    /// heading says.
    pub(crate) fn list_heading(&self) -> (&'static str, &'static str) {
        if self.filter == ListFilter::Projects {
            (UI.fs_protected_title, UI.fs_protected)
        } else {
            (UI.files, UI.files)
        }
    }
    /// The label of one choice, or `None` when there is no such choice now.
    pub(crate) fn filter_label(&self, slot: usize) -> Option<&str> {
        match slot {
            0 => Some(UI.editor_all),
            1 => Some(UI.no_project),
            PROTECTED_SLOT => self.protected.then_some(UI.fs_protected),
            _ => {
                let entry = self.collections.get(slot - 2)?;
                entry
                    .present
                    .then(|| core::str::from_utf8(entry.name()).unwrap_or(UI.fs_unreadable_name))
            }
        }
    }
    pub fn selected_collection(&self) -> usize {
        self.selected_collection
    }
    pub fn selected_history(&self) -> usize {
        self.selected_history
    }
    pub fn preview_total(&self) -> usize {
        self.preview_total
    }
    pub fn preview_truncated(&self) -> bool {
        self.preview_len < self.preview_total
    }
    pub(crate) fn set_deleted_count(&mut self, count: usize) {
        self.deleted_count = count;
        self.deleted_labels.fill(crate::render::Label::new());
        for i in 0..count {
            self.deleted_labels[i] = crate::render::deleted_title(&self.deleted[i]);
        }
    }
    pub fn deleted(&self) -> &[Deleted] {
        &self.deleted[..self.deleted_count]
    }
    pub fn deleted_scroll(&self) -> usize {
        self.deleted_scroll
    }
    pub fn preview_scroll(&self) -> usize {
        self.preview_scroll
    }
    pub fn preview(&self) -> Option<&str> {
        self.preview_complete
            .then(|| core::str::from_utf8(&self.preview[..self.preview_len]).ok())
            .flatten()
    }
    pub(crate) fn clear_preview(&mut self) {
        self.preview.fill(0);
        self.preview_len = 0;
        self.preview_scroll = 0;
        self.preview_complete = false;
        self.preview_total = 0;
    }
    pub(crate) fn set_form(&mut self, value: &str) -> bool {
        if value.len() > NAME || value.chars().any(char::is_control) {
            return false;
        }
        self.form.fill(0);
        self.form[..value.len()].copy_from_slice(value.as_bytes());
        self.form_len = value.len();
        true
    }
    pub(crate) fn matches(&self, name: &[u8]) -> bool {
        self.query_len == 0
            || name
                .windows(self.query_len)
                .any(|part| part.eq_ignore_ascii_case(&self.query[..self.query_len]))
    }
}

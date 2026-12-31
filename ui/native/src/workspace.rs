//! Bounded presentation state for real volume objects; never an authority.
use crate::compare::{Kind, Line, Page, LINES};
use crate::render::{Label, RevisionLabel};
use nieuw_os_document_session::volume::{CollectionInfo, Deleted, ListFilter, Stat};
use nieuw_os_graphics::text::labels::UI;
use volume_core::{COLLECTIONS, NAME, PER_DOMAIN};

// Storage selectors 1 and 2 run newest first. Zero denotes a lost selection.
// This extra UI stop never goes to the storage service.
pub(crate) const CURRENT: usize = 3;

pub const QUERY: usize = 64;
/// After every document, the unassigned ones and the collections.
pub(crate) const PROTECTED_SLOT: usize = COLLECTIONS + 2;
pub(crate) const FILTER_SLOTS: usize = PROTECTED_SLOT + 1;

// Both comparison names store a byte count within the volume name limit.
const _: () = assert!(NAME <= u8::MAX as usize);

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
    pub(crate) space: Label,
    pub(crate) allocation: Option<volume_core::client::Space>,
    /// Only the visible list row, keyed by its listed object and revision.
    pub(crate) file_detail: Option<(u64, u64, Label, bool)>,
    pub(crate) detail_needs_refresh: bool,
    pub(crate) returned_hit: bool,
    pub(crate) filter: ListFilter,
    /// The app was given a channel to the service of protected files.
    pub(crate) protected: bool,
    pub(crate) selected_collection: usize,
    pub(crate) selected_history: usize,
    /// The selected version beside the current text.
    pub(crate) comparison: Page,
    pub(crate) history_heading: Label,
    pub(crate) history_labels: [RevisionLabel; CURRENT],
    pub(crate) comparison_summary: Label,
    /// What differs, for each visual line that is a caption.
    pub(crate) comparison_captions: [Label; LINES],
    /// The revision on each side, then the place of the page in the comparison.
    pub(crate) comparison_sides: [Label; 3],
    /// The name the selected version would bring back, when the volume tells it.
    pub(crate) history_name: Option<([u8; NAME], u8)>,
    /// The version of another writer that the conflict screen shows.
    pub(crate) stored_revision: Option<u64>,
    /// The name of the draft there, which can differ from every stored one.
    pub(crate) draft_name: Option<([u8; NAME], u8)>,
    /// The file changed after the comparison: Restore waits until the person
    /// chooses a version. Not derived from the notice, which others replace.
    pub(crate) choose_again: bool,
    /// No text of an earlier run is left to ask about.
    pub(crate) all_asked: bool,
    /// "Recent verwijderd" rows in the order `DocumentSession::deleted` returned.
    pub(crate) deleted: [Deleted; PER_DOMAIN],
    pub(crate) deleted_labels: [Label; PER_DOMAIN],
    pub(crate) deleted_count: usize,
    pub(crate) selected_deleted: usize,
    pub(crate) deleted_scroll: usize,
    /// ConfirmPurge is about every listed row, and says how many there are.
    pub(crate) purge_all: Option<Label>,
    /// It is unknown whether the last change was stored.
    pub(crate) uncertain: bool,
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
            space: Label::new(),
            allocation: None,
            file_detail: None,
            detail_needs_refresh: false,
            returned_hit: false,
            filter: ListFilter::All,
            protected: false,
            selected_collection: 0,
            selected_history: 1,
            comparison: Page::EMPTY,
            history_heading: Label::new(),
            history_labels: [RevisionLabel::new(); CURRENT],
            comparison_summary: Label::new(),
            comparison_captions: [Label::new(); LINES],
            comparison_sides: [Label::new(); 3],
            history_name: None,
            stored_revision: None,
            draft_name: None,
            choose_again: false,
            all_asked: false,
            deleted: [Deleted::EMPTY; PER_DOMAIN],
            deleted_labels: [Label::new(); PER_DOMAIN],
            deleted_count: 0,
            selected_deleted: 0,
            deleted_scroll: 0,
            purge_all: None,
            uncertain: false,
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
    pub(crate) fn can_return_to_documents(&self) -> bool {
        self.query_len != 0 || self.filter != ListFilter::All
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
    /// How long a listed file is. The list knows of a protected file only how
    /// long its container is, not its text.
    pub(crate) fn size(&self, entry: &volume_core::wire::ListEntry) -> Option<usize> {
        (self.filter != ListFilter::Projects).then_some(entry.length)
    }
    /// The heading of the list and its full name. A new file goes where the
    /// heading says.
    pub(crate) fn list_heading(&self) -> (&'static str, &'static str) {
        if self.filter == ListFilter::Projects {
            (UI.fs_protected_title(), UI.fs_protected())
        } else {
            (UI.files(), UI.files())
        }
    }
    /// The label of one choice, or `None` when there is no such choice now.
    pub(crate) fn filter_label(&self, slot: usize) -> Option<&str> {
        match slot {
            0 => Some(UI.editor_all()),
            1 => Some(UI.no_project()),
            PROTECTED_SLOT => self.protected.then_some(UI.fs_protected()),
            _ => {
                let entry = self.collections.get(slot - 2)?;
                entry
                    .present
                    .then(|| crate::render::readable(Some(entry.name())))
            }
        }
    }
    /// The first free place, for a new project.
    pub(crate) fn new_collection(&self) -> Option<usize> {
        self.collections.iter().position(|c| c.name().is_empty())
    }
    /// Every project is a choice, and one free place: more would all say "New".
    pub(crate) fn offers_collection(&self, index: usize) -> bool {
        self.collections
            .get(index)
            .is_some_and(|c| !c.name().is_empty() || self.new_collection() == Some(index))
    }
    pub fn selected_collection(&self) -> usize {
        self.selected_collection
    }
    pub fn selected_history(&self) -> usize {
        self.selected_history
    }
    pub fn comparison(&self) -> &Page {
        &self.comparison
    }
    /// The current name and the one of the selected version.
    pub fn compared_names(&self) -> (&str, Option<&str>) {
        compared_names(&self.metadata, &self.draft_name, &self.history_name)
    }
    pub(crate) fn clear_space(&mut self) {
        self.allocation = None;
        self.space = Label::new();
    }

    #[inline(never)]
    pub(crate) fn localize_space(&mut self) {
        self.space = Label::new();
        if let Some(space) = self.allocation {
            self.space.usage(
                space.used_bytes,
                space.capacity_bytes - space.used_bytes,
                space.quota,
            );
        }
    }

    pub(crate) fn set_deleted_count(&mut self, count: usize) {
        self.deleted_count = count;
        self.deleted_labels.fill(Label::new());
        for i in 0..count {
            self.deleted_labels[i] = crate::render::deleted_title(&self.deleted[i]);
        }
    }
    pub(crate) fn mark_purge_all(&mut self) {
        let mut label = Label::new();
        label
            .text(UI.fs_purge_count())
            .text(" ")
            .number(self.deleted_count as u64);
        self.purge_all = Some(label);
    }
    /// What the confirmed deletion takes, and its warning.
    pub(crate) fn purge_target(&self) -> (Option<&str>, &'static str) {
        match &self.purge_all {
            Some(count) => (Some(count.as_str()), UI.fs_purge_all_warning()),
            None => (
                self.deleted_labels[..self.deleted_count]
                    .get(self.selected_deleted)
                    .map(Label::as_str),
                UI.fs_purge_warning(),
            ),
        }
    }
    pub fn deleted(&self) -> &[Deleted] {
        &self.deleted[..self.deleted_count]
    }
    pub fn deleted_scroll(&self) -> usize {
        self.deleted_scroll
    }
    /// Write the summary, sides and captions of the comparison that was laid out.
    pub(crate) fn describe_comparison(&mut self, readable: bool, deciding: bool) {
        self.history_heading = Label::new();
        if !deciding && self.comparison.total != 0 {
            let name = compared_names(&self.metadata, &self.draft_name, &self.history_name).0;
            if !name.is_empty() {
                // Keep the document name and copy number ahead of any ellipsis.
                self.history_heading
                    .text(name)
                    .text(" · ")
                    .text(UI.editor_versions());
            }
        }
        self.comparison_summary = Label::new();
        let summary = &mut self.comparison_summary;
        match self.comparison.differences {
            _ if !deciding && self.selected_history == CURRENT => {
                summary.text(UI.compare_current())
            }
            _ if !readable => summary.text(UI.compare_unreadable()),
            0 => summary.text(UI.compare_none()),
            n => summary.text(UI.compare_count()).text(" ").number(n as u64),
        };
        let page = &self.comparison;
        self.comparison_sides = [Label::new(); 3];
        let sides = if deciding {
            // A draft has no revision yet.
            Some([None, self.stored_revision])
        } else {
            self.metadata.as_ref().and_then(|stat| {
                let version = stat.history.get(self.selected_history.checked_sub(1)?)?;
                Some([Some(stat.revision), Some(version.revision)])
            })
        };
        if let Some(revisions) = sides {
            let names = side_names(deciding);
            for i in 0..2 {
                let label = self.comparison_sides[i].text(names[i]);
                if let Some(value) = revisions[i] {
                    label.text(" · ").revision(value);
                }
            }
        }
        self.comparison_sides[2]
            .number((page.top + page.lines().len().min(1)) as u64)
            .text("-")
            .number((page.top + page.lines().len()) as u64)
            .text(" ")
            .text(UI.editor_of())
            .text(" ")
            .number(page.total as u64)
            .text(" · PgUp/PgDn");
        let lines = page.lines();
        for (at, caption) in self.comparison_captions.iter_mut().enumerate() {
            *caption = Label::new();
            if let Some(Line::Caption(row)) = lines.get(at) {
                let kind = match row.kind {
                    Kind::Same => UI.compare_same(),
                    Kind::Changed => UI.compare_changed(),
                    Kind::Spacing => UI.compare_spacing(),
                    Kind::Unknown => UI.compare_unknown(),
                    Kind::OnlyCurrent if deciding => UI.conflict_only_yours(),
                    Kind::OnlyProposed if deciding => UI.conflict_only_stored(),
                    Kind::OnlyCurrent => UI.compare_only_current(),
                    Kind::OnlyProposed => UI.compare_only_proposed(),
                };
                let place = if row.number == 0 {
                    caption.text(UI.compare_name())
                } else {
                    caption
                        .text(UI.compare_line())
                        .text(" ")
                        .number(row.number as u64)
                };
                place.text(" · ").text(kind);
            }
        }
    }
    pub(crate) fn set_form(&mut self, value: &str) -> bool {
        if value.len() > NAME || has_control(value) {
            return false;
        }
        self.fill_form(value.as_bytes());
        true
    }
    /// Replace the form text, and erase what was behind it.
    #[inline(never)]
    pub(crate) fn fill_form(&mut self, value: &[u8]) {
        self.form.fill(0);
        self.form[..value.len()].copy_from_slice(value);
        self.form_len = value.len();
    }
    pub(crate) fn matches(&self, name: &[u8]) -> bool {
        self.query_len == 0
            || name
                .windows(self.query_len)
                .any(|part| part.eq_ignore_ascii_case(&self.query[..self.query_len]))
    }
}

/// What the two sides of the comparison are called.
pub(crate) fn side_names(deciding: bool) -> [&'static str; 2] {
    if deciding {
        [UI.conflict_yours(), UI.conflict_theirs()]
    } else {
        [UI.compare_current(), UI.compare_proposed()]
    }
}
pub(crate) fn no_preview(view: &crate::controller::View<'_>) -> &'static str {
    if view.screen == crate::controller::Screen::Conflict {
        UI.conflict_gone()
    } else if view.status == crate::controller::Status::NoVersions {
        UI.fs_no_versions()
    } else {
        UI.editor_no_preview()
    }
}
#[inline(never)]
pub(crate) fn has_control(value: &str) -> bool {
    value.chars().any(char::is_control)
}

#[inline(never)]
pub(crate) fn extension_start(name: &str) -> Option<usize> {
    name.bytes()
        .rposition(|b| b == b'.')
        .filter(|&i| i > 0 && i + 1 < name.len())
}

/// Suggest a localised title or mark a copy before its extension.
/// Only the stem is shortened to leave room for a number.
#[inline(never)]
pub(crate) fn suggested_name<'a>(
    original: Option<&[u8]>,
    present: &[volume_core::wire::ListEntry],
    out: &'a mut [u8; NAME],
) -> &'a [u8] {
    const { assert!(volume_core::PER_DOMAIN < 9) }
    let (stem, extension, mark, open_mark) = if let Some(name) = original {
        let mark = UI.conflict_copy();
        let name = core::str::from_utf8(name).unwrap_or("");
        // An extension leaves room for the numbered mark and one character.
        let dot = extension_start(name).filter(|dot| {
            let extension = &name[dot + 1..];
            !extension.contains(' ') && extension.len() + mark.len() + 7 <= NAME
        });
        let (stem, extension) = name.split_at(dot.unwrap_or(name.len()));
        // A copy of a copy counts on instead of getting a second mark.
        let open_mark = mark.strip_suffix(')');
        let stem = open_mark
            .and_then(|open| {
                let body = stem.strip_suffix(')')?;
                body.strip_suffix(open).or_else(|| {
                    let space = body.bytes().rposition(|b| b == b' ')?;
                    let (prefix, suffix) = body.split_at(space);
                    let number = &suffix[1..];
                    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    prefix.strip_suffix(open)
                })
            })
            .filter(|first| !first.is_empty())
            .unwrap_or(stem);
        (stem, extension, mark, open_mark)
    } else {
        (UI.new_document(), "", "", None)
    };
    // Fewer than ten files are present, so one digit is enough.
    let mut number = b'1';
    loop {
        let digits = [b' ', number, b')'];
        let (mark, digits) = match open_mark {
            Some(open) if number > b'1' => (open, &digits[..]),
            None if original.is_none() && number > b'1' => (mark, &digits[..2]),
            _ => (mark, &[][..]),
        };
        let mut length = stem
            .len()
            .min(NAME - mark.len() - digits.len() - extension.len());
        while !stem.is_char_boundary(length) {
            length -= 1;
        }
        let mut end = 0;
        for part in [
            &stem.as_bytes()[..length],
            mark.as_bytes(),
            digits,
            extension.as_bytes(),
        ] {
            out[end..end + part.len()].copy_from_slice(part);
            end += part.len();
        }
        let taken = present
            .iter()
            .any(|entry| entry.name[..entry.name_length] == out[..end]);
        if !taken || number == b'9' {
            return &out[..end];
        }
        number += 1;
    }
}
pub(crate) fn compared_names<'a>(
    stat: &'a Option<Stat>,
    draft: &'a Option<([u8; NAME], u8)>,
    name: &'a Option<([u8; NAME], u8)>,
) -> (&'a str, Option<&'a str>) {
    let text = |name: &'a [u8], length: usize| {
        core::str::from_utf8(name.get(..length).unwrap_or_default()).unwrap_or("")
    };
    (
        match (draft, stat) {
            (Some((name, length)), _) => text(name, usize::from(*length)),
            (None, Some(stat)) => text(&stat.name, stat.name_length),
            _ => "",
        },
        name.as_ref()
            .map(|(name, length)| text(name, usize::from(*length))),
    )
}

//! Protected projects of a `DocumentSession`. They look like documents to the
//! editor, but the confined project service reads and stores them: this module
//! has no key and no access to their volume objects. The object number alone
//! decides which way a request goes, so project text never enters an upload of
//! the ordinary document path.
use super::*;
use byuf_client::{
    wire::{ask, outcome, part, state, Status as Reason},
    Client, Entry, Error as Refusal,
};

const FIRST: u64 = (volume_core::PROJECT_DOMAIN * PER_DOMAIN) as u64;
const SUFFIX: &[u8] = b".byuf";

/// The steps of one save, in `Upload::token`.
const PUT: u32 = 0;
const STORE: u32 = 1;

fn refused(e: Refusal) -> Error {
    let reason = match e {
        Refusal::Gone => return Error::ProjectsUnavailable,
        Refusal::TooLarge => return Error::ContentTooLarge,
        Refusal::Refused(reason) => reason,
    };
    match reason {
        Reason::TooLarge => Error::ContentTooLarge,
        Reason::Uncertain => Error::Uncertain,
        Reason::Stale | Reason::Occupied | Reason::Missing => Error::Conflict,
        Reason::Damaged | Reason::Access => Error::ProjectDamaged,
        Reason::Unsupported => Error::ProjectNewer,
        Reason::NotDurable => Error::ProjectsReadOnly,
        Reason::Full => Error::Service(Status::Full),
        Reason::Busy => Error::Service(Status::Busy),
        Reason::Locked | Reason::Unavailable => Error::ProjectsUnavailable,
        Reason::NotApproved => Error::NotAllowed,
        _ => Error::InvalidRequest,
    }
}

/// The object name that the service gives a project with this title.
pub(super) fn object_name(title: &[u8]) -> Result<([u8; NAME], usize), Error> {
    let stem = title.strip_suffix(SUFFIX).unwrap_or(title);
    let length = stem.len() + SUFFIX.len();
    if length > NAME {
        return Err(Error::NameTooLong);
    }
    if stem.trim_ascii().is_empty() || !volume_core::valid_name(stem) {
        return Err(Error::InvalidRequest);
    }
    let mut name = [0; NAME];
    name[..stem.len()].copy_from_slice(stem);
    name[stem.len()..length].copy_from_slice(SUFFIX);
    Ok((name, length))
}

/// The name in the list. A damaged project has no authenticated one and shows
/// its place instead.
fn shown(e: &Entry) -> ([u8; NAME], usize) {
    let mut out = *b"protected-00.byuf\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
    let name = e.name();
    if name.is_empty() {
        out[10] += (e.object / 10) as u8;
        out[11] += (e.object % 10) as u8;
        return (out, 17);
    }
    out.fill(0);
    out[..name.len()].copy_from_slice(name);
    (out, name.len())
}

// The kernel gives a process 64 KiB of stack. `inline(never)` keeps the
// buffers of these functions out of the frames of the document path.
impl<'a, T: Transport> DocumentSession<'a, T> {
    /// Without this call there are no projects, and nothing else changes.
    pub fn attach_projects(&mut self, client: Client<T>) {
        self.projects = Some(client);
    }
    /// The project service was started again, for example after a lock, so every
    /// handle of the old one is void. The open project keeps its draft and the
    /// next save continues only on the version that the draft is based on. A
    /// save that was running ends here. When the old service was already asked
    /// to store it, the stored version decides if that happened.
    pub fn replace_projects(&mut self, client: Client<T>) -> Result<(), Error> {
        self.projects = Some(client);
        if self.is_project() {
            self.unsure |= self.upload.take().is_some_and(|u| u.token != PUT);
        }
        self.settle_projects()
    }
    /// Find out if an unconfirmed save was stored. After a refusal the caller can
    /// ask again; until then the text stays and no save starts.
    pub fn settle_projects(&mut self) -> Result<(), Error> {
        let Some(loaded) = self.loaded.filter(|_| self.unsure && self.is_project()) else {
            return Ok(());
        };
        let settled = self.settle_stored(&loaded);
        self.buffers.staging.fill(0);
        settled
    }
    #[inline(never)]
    fn settle_stored(&mut self, loaded: &Loaded) -> Result<(), Error> {
        let entry = self.client()?.list(loaded.object).map_err(refused)?;
        let mut same = false;
        if let Some(e) = entry.filter(|e| e.revision != loaded.revision) {
            if e.state != state::TRASH && shown(&e) == (loaded.name, loaded.name_length) {
                let length = self.stage_revision(loaded.object, e.revision)?;
                same = self.buffers.staging[..length] == self.buffers.draft[..loaded.length];
            }
            if same {
                self.stored(e.revision, loaded.length);
            } else {
                self.client()?.close();
                self.conflict = true;
            }
        }
        self.unsure = false;
        Ok(())
    }
    /// The draft is what `revision` holds.
    fn stored(&mut self, revision: u64, total: usize) {
        self.buffers.original.copy_from_slice(self.buffers.draft);
        if let Some(l) = self.loaded.as_mut() {
            (l.original_name, l.original_name_length) = (l.name, l.name_length);
            (l.revision, l.original_length, l.created) = (revision, total, false);
        }
    }
    #[inline(never)]
    pub(super) fn routes(&self, object: u64) -> bool {
        self.projects.is_some() && (FIRST..FIRST + PER_DOMAIN as u64).contains(&object)
    }
    /// The loaded document is a project.
    pub fn is_project(&self) -> bool {
        self.loaded.is_some_and(|l| self.routes(l.object))
    }
    fn client(&mut self) -> Result<&mut Client<T>, Error> {
        self.projects.as_mut().ok_or(Error::ProjectsUnavailable)
    }
    /// Forget a loaded project here and in the service. A loaded document stays.
    pub(super) fn leave_project(&mut self) {
        if self.is_project() {
            self.loaded = None;
            self.buffers.draft.fill(0);
            self.buffers.original.fill(0);
            self.conflict = false;
        }
        self.unsure = false;
        if let Some(client) = self.projects.as_mut() {
            client.close();
        }
    }

    fn entries(&mut self, mut visit: impl FnMut(Entry) -> Result<(), Error>) -> Result<(), Error> {
        self.available()?;
        self.idle()?;
        for object in FIRST..FIRST + PER_DOMAIN as u64 {
            if let Some(entry) = self.client()?.list(object).map_err(refused)? {
                visit(entry)?;
            }
        }
        Ok(())
    }
    /// Whether the stored text of a project contains `query` in any case.
    pub fn search_project(&mut self, object: u64, query: &[u8]) -> Result<bool, Error> {
        self.available()?;
        self.idle()?;
        self.client()?.search(object, query).map_err(refused)
    }
    #[inline(never)]
    pub(super) fn list_projects(
        &mut self,
        out: &mut [ListEntry; PER_DOMAIN],
    ) -> Result<usize, Error> {
        let mut staged = [ListEntry::EMPTY; PER_DOMAIN];
        let mut count = 0;
        self.entries(|e| {
            if e.state != state::TRASH {
                let (name, name_length) = shown(&e);
                staged[count] = ListEntry {
                    object: e.object,
                    revision: e.revision,
                    length: e.stored as usize,
                    name_length,
                    name,
                    collection: 0,
                    history_count: 0,
                };
                count += 1;
            }
            Ok(())
        })?;
        *out = staged;
        Ok(count)
    }
    #[inline(never)]
    pub(super) fn project_metadata(&mut self) -> Result<Stat, Error> {
        self.available()?;
        self.idle()?;
        let object = self.loaded.ok_or(Error::NotLoaded)?.object;
        let e = self
            .client()?
            .list(object)
            .map_err(refused)?
            .filter(|e| e.state != state::TRASH)
            .ok_or(Error::Conflict)?;
        let (name, name_length) = shown(&e);
        let history = e.listed.retained.map(|revision| HistoryInfo {
            revision,
            ..HistoryInfo::default()
        });
        Ok(Stat {
            revision: e.revision,
            version_revision: e.version,
            length: e.stored as usize,
            name_length,
            name,
            content_sum: 0,
            request_id: 0,
            created: 0,
            modified: e.listed.modified,
            tags: 0,
            kind: 0,
            collection: 0,
            history_count: history.iter().take_while(|h| h.revision != 0).count(),
            history,
        })
    }
    /// The current revision of a project and the content revision of its older
    /// version `selector`, newest first.
    fn retained(&mut self, object: u64, selector: usize) -> Result<(u64, u64), Error> {
        let entry = self.client()?.list(object).map_err(refused)?;
        let entry = entry.ok_or(Error::Conflict)?;
        let older = selector
            .checked_sub(1)
            .and_then(|i| entry.listed.retained.get(i));
        match older {
            Some(version) if *version != 0 => Ok((entry.revision, *version)),
            _ => Err(Error::InvalidRequest),
        }
    }
    /// The same for the open project, as a version that can be read.
    fn older(&mut self, expected: u64, selector: usize) -> Result<u64, Error> {
        let object = self.expected_document(expected)?.object;
        let (revision, version) = self.retained(object, selector)?;
        if revision != expected {
            return Err(Error::Conflict);
        }
        // An earlier failure closed it in the service.
        if self.client()?.open_project().map(|p| p.0) != Some(object) {
            self.open_revision(object, expected)?;
        }
        Ok(version)
    }
    /// The service authenticates an older version before it returns any of it.
    #[inline(never)]
    pub(super) fn load_project_history(
        &mut self,
        expected: u64,
        selector: usize,
    ) -> Result<HistoryInfo, Error> {
        let revision = self.older(expected, selector)?;
        let staging = &mut *self.buffers.staging;
        let client = self.projects.as_mut().ok_or(Error::ProjectsUnavailable)?;
        let length = client
            .read_version(revision, part::MARKDOWN, staging)
            .map_err(refused)?;
        Ok(HistoryInfo {
            revision,
            length,
            content_sum: 0,
        })
    }
    /// Have the system ask the user if this older version may come back.
    /// Returns the number for `allowed` at once.
    pub fn ask_restore(&mut self, expected: u64, selector: usize) -> Result<u32, Error> {
        self.clean_write()?;
        let version = self.older(expected, selector)?;
        self.client()?.ask(ask::RESTORE, version).map_err(refused)
    }
    /// The same for a project that is too damaged to open.
    pub fn ask_recover(&mut self, object: u64, selector: usize) -> Result<u32, Error> {
        self.clean_write()?;
        let (revision, version) = self.retained(object, selector)?;
        let client = self.client()?;
        client
            .ask_recover(object, revision, version)
            .map_err(refused)
    }
    /// Replace the damaged version after the user allowed it, and open the
    /// result. The damaged version stays in the history.
    #[inline(never)]
    pub fn recover(&mut self, object: u64, selector: usize) -> Result<u64, Error> {
        self.clean_write()?;
        let (revision, version) = self.retained(object, selector)?;
        let recovered = self.client()?.recover(object, revision, version);
        let revision = recovered
            .map_err(refused)
            .map_err(|e| self.project_failed(e))?;
        if self.load_project(object, Some(revision)).is_err() {
            return Err(Error::CommittedRefreshFailed { revision });
        }
        Ok(revision)
    }
    /// The same question for an unprotected copy of the open project.
    pub fn ask_export(&mut self) -> Result<u32, Error> {
        self.clean_write()?;
        self.client()?.ask(ask::EXPORT, 0).map_err(refused)
    }
    /// Close the open project and continue with its text as a new, unsaved
    /// document in the free place `object`. The project itself stays.
    #[inline(never)]
    pub fn export_project(&mut self, object: u64) -> Result<(), Error> {
        self.clean_write()?;
        let from = self.loaded.filter(|l| self.routes(l.object));
        let from = from.ok_or(Error::NotLoaded)?;
        let name = &from.name[..from.name_length];
        let text = ..from.length;
        self.buffers.staging[text].copy_from_slice(&self.buffers.draft[text]);
        let created = self.create_available(object, name.strip_suffix(SUFFIX).unwrap_or(name));
        if let (Ok(()), Some(loaded)) = (&created, &mut self.loaded) {
            self.buffers.draft[text].copy_from_slice(&self.buffers.staging[text]);
            loaded.length = from.length;
        }
        self.buffers.staging[text].fill(0);
        created
    }
    /// `false` while the user has not answered.
    pub fn allowed(&mut self, number: u32) -> Result<bool, Error> {
        match self.client()?.asked(number).map_err(refused)? {
            outcome::WAITING => Ok(false),
            outcome::ALLOWED => Ok(true),
            outcome::LATER => Err(Error::AskLater),
            _ => Err(Error::NotAllowed),
        }
    }
    #[inline(never)]
    pub(super) fn restore_project(&mut self, expected: u64, selector: usize) -> Result<u64, Error> {
        let object = self.expected_document(expected)?.object;
        let version = self.older(expected, selector)?;
        let restored = self.client()?.restore(version).map_err(refused);
        let revision = restored.map_err(|e| self.project_failed(e))?;
        if self.load_project(object, Some(revision)).is_err() {
            return Err(Error::CommittedRefreshFailed { revision });
        }
        Ok(revision)
    }
    /// The trash of the projects, like `deleted` for the documents.
    #[inline(never)]
    pub fn deleted_projects(&mut self, out: &mut [Deleted; PER_DOMAIN]) -> Result<usize, Error> {
        let mut staged = [Deleted::EMPTY; PER_DOMAIN];
        let mut count = 0;
        self.entries(|e| {
            if e.state == state::TRASH {
                let (name, name_length) = shown(&e);
                staged[count] = Deleted {
                    object: e.object,
                    revision: e.revision,
                    deleted_at: e.listed.modified,
                    content_revision: e.version,
                    name_length,
                    name,
                };
                count += 1;
            }
            Ok(())
        })?;
        *out = staged;
        Ok(count)
    }

    #[inline(never)]
    pub(super) fn load_project(&mut self, object: u64, expected: Option<u64>) -> Result<(), Error> {
        self.available()?;
        self.idle()?;
        if self.is_dirty() {
            return Err(Error::UnsavedChanges);
        }
        self.forget_history();
        self.leave_project();
        let entry = self
            .client()?
            .list(object)
            .map_err(refused)?
            .filter(|e| e.state != state::TRASH && expected.is_none_or(|r| r == e.revision))
            .ok_or(Error::Conflict)?;
        let read = self.stage_revision(object, entry.revision);
        let length = read.inspect_err(|_| self.leave_project())?;
        self.buffers.draft.fill(0);
        self.buffers.original.fill(0);
        self.buffers.draft[..length].copy_from_slice(&self.buffers.staging[..length]);
        self.buffers.original[..length].copy_from_slice(&self.buffers.staging[..length]);
        self.buffers.staging[..length].fill(0);
        let (name, name_length) = shown(&entry);
        self.loaded = Some(Loaded {
            object,
            revision: entry.revision,
            name,
            name_length,
            original_name: name,
            original_name_length: name_length,
            length,
            original_length: length,
            created: false,
        });
        self.conflict = false;
        Ok(())
    }
    /// Reads the text of exactly this version into `staging`.
    #[inline(never)] // One copy: the code budget of Files is nearly full.
    fn stage_revision(&mut self, object: u64, revision: u64) -> Result<usize, Error> {
        self.open_revision(object, revision)?;
        let staging = &mut *self.buffers.staging;
        let client = self.projects.as_mut().ok_or(Error::ProjectsUnavailable)?;
        client.read(part::MARKDOWN, staging).map_err(refused)
    }
    fn open_revision(&mut self, object: u64, revision: u64) -> Result<(), Error> {
        if self.client()?.open(object).map_err(refused)? != revision {
            self.client()?.close();
            return Err(Error::Conflict);
        }
        Ok(())
    }

    /// Start a new project in the first free place. A project in the trash
    /// keeps its place. Nothing is stored until the first save.
    #[inline(never)]
    pub fn create_project(&mut self, title: &[u8]) -> Result<(), Error> {
        self.available()?;
        self.idle()?;
        if self.mode == EditMode::ReadOnly {
            return Err(Error::ReadOnly);
        }
        if self.is_dirty() {
            return Err(Error::UnsavedChanges);
        }
        let (name, name_length) = object_name(title)?;
        let mut free = None;
        for object in FIRST..FIRST + PER_DOMAIN as u64 {
            if self.client()?.list(object).map_err(refused)?.is_none() {
                free = Some(object);
                break;
            }
        }
        let object = free.ok_or(Error::ProjectsFull)?;
        self.leave_project();
        self.buffers.draft.fill(0);
        self.buffers.original.fill(0);
        self.loaded = Some(Loaded {
            object,
            revision: 0,
            name,
            name_length,
            original_name: name,
            original_name_length: name_length,
            length: 0,
            original_length: 0,
            created: true,
        });
        self.conflict = false;
        Ok(())
    }

    /// Make the project ready for `save_project_next`. The caller has checked
    /// the mode, the conflict and that nothing else is running.
    pub(super) fn begin_project_save(&mut self, loaded: Loaded) -> Result<(), Error> {
        if self.unsure {
            return Err(Error::Uncertain);
        }
        let draft = &self.buffers.draft[..loaded.length];
        if core::str::from_utf8(draft).is_err() {
            return Err(Error::InvalidUtf8);
        }
        let text = loaded.created || draft != &self.buffers.original[..loaded.original_length];
        if self.client()?.open_project().map(|p| p.0) != Some(loaded.object) {
            let ready = if loaded.created {
                let stem = &loaded.name[..loaded.name_length - SUFFIX.len()];
                let title = core::str::from_utf8(stem).map_err(|_| Error::InvalidUtf8)?;
                let made = self.client()?.create(loaded.object, title);
                made.map(|_| ()).map_err(refused)
            } else {
                // An earlier failure closed it. Continue only on the same version.
                self.open_revision(loaded.object, loaded.revision)
            };
            ready.map_err(|e| self.project_failed(e))?;
        }
        if !text {
            self.store(&loaded).map_err(|e| self.project_failed(e))?;
        }
        self.upload = Some(Upload {
            id: 0,
            token: if text { PUT } else { STORE },
            offset: 0,
            #[cfg(feature = "many-documents")]
            head: 0,
        });
        Ok(())
    }
    /// Ask the service to store what was sent, under the name of the draft.
    fn store(&mut self, loaded: &Loaded) -> Result<(), Error> {
        let name = &loaded.name[..loaded.name_length];
        let name = core::str::from_utf8(name).map_err(|_| Error::InvalidUtf8)?;
        self.client()?.commit(name).map_err(refused)
    }
    /// At most one request, or one look for the answer to a save.
    pub(super) fn save_project_next(
        &mut self,
        loaded: Loaded,
        upload: Upload,
    ) -> Result<SaveProgress, Error> {
        let step = self.project_step(loaded, upload);
        step.map_err(|e| self.project_failed(e))
    }
    fn project_step(&mut self, loaded: Loaded, upload: Upload) -> Result<SaveProgress, Error> {
        let total = loaded.length;
        let mut next = upload;
        let client = self.projects.as_mut().ok_or(Error::ProjectsUnavailable)?;
        match upload.token {
            PUT => {
                let text = &self.buffers.draft[..total];
                next.offset = client
                    .put(part::MARKDOWN, text, upload.offset)
                    .map_err(refused)?;
                if next.offset == total {
                    self.store(&loaded)?;
                    next.token = STORE;
                }
            }
            _ => {
                if let Some(revision) = client.committed().map_err(refused)? {
                    self.stored(revision, total);
                    self.upload = None;
                    return Ok(SaveProgress::Saved { revision });
                }
            }
        }
        self.upload = Some(next);
        Ok(SaveProgress::Writing {
            completed: next.offset,
            total,
        })
    }
    /// The draft stays. Closing lets a later save start from the stored version.
    fn project_failed(&mut self, error: Error) -> Error {
        self.upload = None;
        self.conflict |= error == Error::Conflict;
        self.unsure |= error == Error::Uncertain;
        if let Some(client) = self.projects.as_mut() {
            client.close();
        }
        error
    }
    /// Once the service was asked to store the project, it can no longer be
    /// cancelled.
    pub(super) fn cancel_project_save(&mut self, upload: Upload) -> Result<(), Error> {
        if upload.token != PUT {
            return Err(Error::Busy);
        }
        self.upload = None;
        self.client()?.close();
        Ok(())
    }

    pub(super) fn trash_project(&mut self, object: u64, revision: u64) -> Result<u64, Error> {
        self.clean_write()?;
        self.leave_project();
        self.client()?.trash(object, revision).map_err(refused)
    }
    /// Back in the list, not open. The service authenticates it first.
    pub(super) fn untrash_project(&mut self, deleted: &Deleted) -> Result<u64, Error> {
        self.clean_write()?;
        self.leave_project();
        let client = self.client()?;
        let revision = client
            .untrash(deleted.object, deleted.revision)
            .map_err(refused)?;
        client.close();
        Ok(revision)
    }
    pub(super) fn purge_project(&mut self, deleted: &Deleted) -> Result<u64, Error> {
        self.clean_write()?;
        self.leave_project();
        self.client()?
            .purge(deleted.object, deleted.revision)
            .map_err(refused)
    }
}

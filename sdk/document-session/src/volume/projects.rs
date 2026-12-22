//! Protected projects of a `DocumentSession`. They look like documents to the
//! editor, but the confined project service reads and stores them: this module
//! has no key and no access to their volume objects. The object number alone
//! decides which way a request goes, so project text never enters an upload of
//! the ordinary document path.
use super::*;
use byuf_client::{
    wire::{part, state, Status as Reason},
    Client, Entry, Error as Refusal,
};

const FIRST: u64 = (volume_core::PROJECT_DOMAIN * PER_DOMAIN) as u64;
const SUFFIX: &[u8] = b".byuf";

/// The steps of one save, in `Upload::token`.
const PUT: u32 = 0;
const STORE: u32 = 1;
const RENAME: u32 = 2;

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
        Reason::Damaged | Reason::Access | Reason::Unsupported => Error::ProjectDamaged,
        Reason::NotDurable => Error::ProjectsReadOnly,
        Reason::Full => Error::Service(Status::Full),
        Reason::Busy => Error::Service(Status::Busy),
        Reason::Locked | Reason::Unavailable => Error::ProjectsUnavailable,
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

fn padded(name: &[u8]) -> [u8; NAME] {
    let mut out = [0; NAME];
    out[..name.len()].copy_from_slice(name);
    out
}

// The kernel gives a process 64 KiB of stack. `inline(never)` keeps the
// buffers of these functions out of the frames of the document path.
impl<'a, T: Transport> DocumentSession<'a, T> {
    /// Without this call there are no projects, and nothing else changes.
    pub fn attach_projects(&mut self, client: Client<T>) {
        self.projects = Some(client);
    }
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
    #[inline(never)]
    pub(super) fn list_projects(
        &mut self,
        out: &mut [ListEntry; PER_DOMAIN],
    ) -> Result<usize, Error> {
        let mut staged = [ListEntry::EMPTY; PER_DOMAIN];
        let mut count = 0;
        self.entries(|e| {
            if e.state != state::TRASH {
                staged[count] = ListEntry {
                    object: e.object,
                    revision: e.revision,
                    length: e.stored as usize,
                    name_length: e.name().len(),
                    name: padded(e.name()),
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
        Ok(Stat {
            revision: e.revision,
            version_revision: e.version,
            length: e.stored as usize,
            name_length: e.name().len(),
            name: padded(e.name()),
            content_sum: 0,
            request_id: 0,
            created: 0,
            modified: e.listed.modified,
            tags: 0,
            kind: 0,
            collection: 0,
            history_count: 0,
            history: [HistoryInfo::default(); volume_core::HISTORY],
        })
    }
    /// The trash of the projects, like `deleted` for the documents.
    #[inline(never)]
    pub fn deleted_projects(&mut self, out: &mut [Deleted; PER_DOMAIN]) -> Result<usize, Error> {
        let mut staged = [Deleted::EMPTY; PER_DOMAIN];
        let mut count = 0;
        self.entries(|e| {
            if e.state == state::TRASH {
                staged[count] = Deleted {
                    object: e.object,
                    revision: e.revision,
                    deleted_at: e.listed.modified,
                    content_revision: e.version,
                    name_length: e.name().len(),
                    name: padded(e.name()),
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
        self.leave_project();
        let entry = self
            .client()?
            .list(object)
            .map_err(refused)?
            .filter(|e| e.state != state::TRASH && expected.is_none_or(|r| r == e.revision))
            .ok_or(Error::Conflict)?;
        let read = self.open_revision(object, entry.revision).and_then(|()| {
            let staging = &mut *self.buffers.staging;
            let client = self.projects.as_mut().ok_or(Error::ProjectsUnavailable)?;
            client.read(part::MARKDOWN, staging).map_err(refused)
        });
        let length = read.inspect_err(|_| self.leave_project())?;
        self.buffers.draft.fill(0);
        self.buffers.original.fill(0);
        self.buffers.draft[..length].copy_from_slice(&self.buffers.staging[..length]);
        self.buffers.original[..length].copy_from_slice(&self.buffers.staging[..length]);
        self.buffers.staging[..length].fill(0);
        let name = padded(entry.name());
        self.loaded = Some(Loaded {
            object,
            revision: entry.revision,
            name,
            name_length: entry.name().len(),
            original_name: name,
            original_name_length: entry.name().len(),
            length,
            original_length: length,
            created: false,
        });
        self.conflict = false;
        Ok(())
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
        if text && self.client()?.open_project().map(|p| p.0) != Some(loaded.object) {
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
        self.upload = Some(Upload {
            id: 0,
            token: if text { PUT } else { RENAME },
            offset: 0,
        });
        Ok(())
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
                    client.commit().map_err(refused)?;
                    next.token = STORE;
                }
            }
            STORE => {
                if let Some(revision) = client.committed().map_err(refused)? {
                    self.buffers.original.copy_from_slice(self.buffers.draft);
                    let l = self.loaded.as_mut().ok_or(Error::NotLoaded)?;
                    if l.created {
                        (l.original_name, l.original_name_length) = (l.name, l.name_length);
                    }
                    (l.revision, l.original_length, l.created) = (revision, total, false);
                    if (l.name, l.name_length) == (l.original_name, l.original_name_length) {
                        self.upload = None;
                        return Ok(SaveProgress::Saved { revision });
                    }
                    next.token = RENAME;
                }
            }
            _ => {
                // The service renames only a project that is not open. The next
                // save of the text opens it again.
                client.close();
                let name = &loaded.name[..loaded.name_length];
                let name = core::str::from_utf8(name).map_err(|_| Error::InvalidUtf8)?;
                let revision = client
                    .rename(loaded.object, loaded.revision, name)
                    .map_err(refused)?;
                let l = self.loaded.as_mut().ok_or(Error::NotLoaded)?;
                (l.original_name, l.original_name_length) = (l.name, l.name_length);
                l.revision = revision;
                self.upload = None;
                return Ok(SaveProgress::Saved { revision });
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

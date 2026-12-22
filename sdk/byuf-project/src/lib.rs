#![no_std]
#![forbid(unsafe_code)]
//! BYUF document operations for a broker with already granted KEY1 and v7 endpoints.
//! No global handles, key caching, automatic format conversion or fallback.
extern crate alloc;
mod keys;
use alloc::{string::String, vec, vec::Vec};
use baryon_format::{Bytes, Domain, Error as Format, Head, Project, Storage, IMAGE, INDEX, TEXT};
use keys::Bound;
pub use keys::{fill, Broker};
use nieuw_os_catalog_client::Transport as Volume;
pub use nieuw_os_document_session::byuf::MAX_BYTES;
/// Largest project that this library writes: 10 of the 40 chunks in a volume
/// domain, so the current version, two older ones and a new one fit. Larger
/// existing projects still open. Raise it only together with the volume quota.
pub const MAX_STORED: usize = 40_960;
use nieuw_os_document_session::{
    byuf::{identify, Kind},
    volume::{Deleted, DocumentSession, Error as StorageError},
    SaveOutcome,
};
use nieuw_os_keyring_client::Transport;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Format(Format),
    Volume(StorageError),
    Unsupported,
    InvalidPart,
}
impl From<StorageError> for Error {
    fn from(e: StorageError) -> Self {
        Self::Volume(e)
    }
}
impl From<Format> for Error {
    fn from(e: Format) -> Self {
        Self::Format(e)
    }
}
type Result<T> = core::result::Result<T, Error>;
type Core<T> = core::result::Result<T, Format>;

pub struct Parts<'a> {
    pub markdown: &'a [u8],
    /// Empty for a text-only document. An existing image cannot be omitted on save.
    pub png: &'a [u8],
    pub index: &'a [u8],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Markdown,
    Png,
}
impl Part {
    fn kind(self) -> u16 {
        match self {
            Self::Markdown => TEXT,
            Self::Png => IMAGE,
        }
    }
    pub fn suffix(self) -> &'static [u8] {
        match self {
            Self::Markdown => b".md",
            Self::Png => b".png",
        }
    }
    fn check(self, d: &[u8]) -> Result<()> {
        match self {
            Self::Markdown if core::str::from_utf8(d).is_ok() => Ok(()),
            Self::Png if d.starts_with(b"\x89PNG\r\n\x1a\n") => Ok(()),
            _ => Err(Error::InvalidPart),
        }
    }
}

/// The user's approval to replace one exact version by one exact older version.
/// Construct it only after an explicit choice. It is consumed by one attempt.
#[derive(Debug, PartialEq, Eq)]
pub struct RecoveryGrant {
    pub object: u64,
    /// The object revision that was current when the user chose.
    pub current: u64,
    /// The content revision of the retained version to restore.
    pub version: u64,
}

/// The volume object name of a project: its title with the native suffix.
pub fn file_name(title: &str) -> Result<String> {
    let stem = title.strip_suffix(".byuf").unwrap_or(title);
    if stem.trim().is_empty() || stem.len() > 32 - ".byuf".len() {
        return Err(Error::InvalidPart);
    }
    Ok([stem, ".byuf"].concat())
}

struct Buffer<'a> {
    source: &'a [u8],
    encoded: Vec<u8>,
}
impl Storage for Buffer<'_> {
    fn extent(&self) -> Core<u64> {
        Ok((self.source.len() + self.encoded.len()) as u64)
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> Core<()> {
        let at = usize::try_from(at).map_err(|_| Format::Bounds)?;
        out.copy_from_slice(
            self.source
                .get(at..)
                .and_then(|b| b.get(..out.len()))
                .ok_or(Format::Bounds)?,
        );
        Ok(())
    }
    fn write(&mut self, at: u64, b: &[u8]) -> Core<()> {
        if !self.source.is_empty() || at != self.encoded.len() as u64 {
            return Err(Format::Bounds);
        }
        if b.len() > MAX_STORED - self.encoded.len() {
            return Err(Format::TooLarge);
        }
        self.encoded.extend_from_slice(b);
        Ok(())
    }
    fn trim(&mut self, _: u64) -> Core<()> {
        Err(Format::Unsupported)
    }
    fn flush(&mut self) -> Core<()> {
        Ok(())
    }
}
impl<T: Transport> Broker<T> {
    /// Create a new native document in the granted slot. No implicit export.
    /// On a failed write the caller must keep the original input for retry.
    pub fn create<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        title: &str,
        parts: Parts<'_>,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.permit(Domain::Content)?;
        self.permit(Domain::Search)?;
        doc.create_available(self.object, file_name(title)?.as_bytes())?;
        let result = self.save(doc, parts, rng);
        if result.is_err() && !doc.is_uncertain() {
            doc.discard_changes()?;
        }
        result
    }

    pub fn open<V: Volume>(&mut self, doc: &mut DocumentSession<'_, V>, object: u64) -> Result<()> {
        self.check_object(object)?;
        self.ready()?;
        if doc.volume().is_closed() {
            return Err(StorageError::Closed.into());
        }
        doc.open(object)?;
        let verified = self.access(doc, |_, _, _| Ok(()));
        if verified.is_err() {
            doc.release()?;
        }
        verified
    }
    fn access<V: Volume, R>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        f: impl FnOnce(&Project, &mut Buffer<'_>, &mut Bound<'_, T>) -> Core<R>,
    ) -> Result<R> {
        self.ready()?;
        if doc.is_dirty() {
            return Err(StorageError::UnsavedChanges.into());
        }
        self.check_object(doc.draft().ok_or(StorageError::NotLoaded)?.object)?;
        let stat = doc.metadata()?;
        let draft = doc.draft().ok_or(StorageError::NotLoaded)?;
        if draft.loaded_revision != stat.revision {
            return Err(StorageError::Conflict.into());
        }
        self.authenticated(draft.contents, stat.version_revision, f)
    }
    /// Open project bytes that the volume stored as content revision `version`.
    fn authenticated<R>(
        &mut self,
        b: &[u8],
        version: u64,
        f: impl FnOnce(&Project, &mut Buffer<'_>, &mut Bound<'_, T>) -> Core<R>,
    ) -> Result<R> {
        if identify(b) != Some(Kind::Project) || b[13] != 3 {
            return Err(Error::Unsupported);
        }
        // The v7 object and content revision are bound by every KEY1 record.
        // This footer locator is only trusted after KEY1 and directory authentication.
        let head = Head {
            revision: 1,
            end: b.len() as u64,
            root: *blake3::hash(&b[b.len() - 512..]).as_bytes(),
        };
        let mut keys = Bound {
            broker: self,
            version,
            head: Some(head),
            rng: None,
        };
        let mut s = Buffer {
            source: b,
            encoded: Vec::new(),
        };
        let p = Project::open(&mut s, &mut keys)?;
        let images = p.blocks(IMAGE);
        if images > 1
            || p.record_count() != 2 + images
            || p.blocks(TEXT) != 1
            || p.blocks(INDEX) != 1
        {
            return Err(Error::Unsupported);
        }
        let result = f(&p, &mut s, &mut keys)?;
        self.ready()?;
        Ok(result)
    }
    pub fn search<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        word: &str,
    ) -> Result<bool> {
        self.permit(Domain::Search)?;
        self.access(doc, |p, s, k| p.search(s, k, word))
    }
    pub fn with_part<V: Volume, R>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        part: Part,
        render: impl FnOnce(&[u8]) -> R,
    ) -> Result<R> {
        self.permit(Domain::Content)?;
        let bytes: Bytes = self.access(doc, |p, s, k| p.read(s, k, part.kind(), 0))?;
        part.check(&bytes)?;
        Ok(render(&bytes))
    }
    /// Export only after an explicit destination choice. Never overwrite another object.
    pub fn export<V: Volume, W: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        part: Part,
        dest: &mut DocumentSession<'_, W>,
        object: u64,
        name: &[u8],
    ) -> Result<SaveOutcome> {
        if !name.ends_with(part.suffix()) {
            return Err(Error::InvalidPart);
        }
        self.with_part(doc, part, |bytes| -> Result<SaveOutcome> {
            dest.create_available(object, name)?;
            dest.replace_contents(bytes)?;
            Ok(dest.save()?)
        })?
    }

    /// The caller stages a new object via create_available or opens a confirmed
    /// project. Reject edits that would discard unknown records. Retain the
    /// caller's input for an explicit retry. If the commit result is uncertain,
    /// reconcile with the volume in a new session before attempting another save.
    pub fn save<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        parts: Parts<'_>,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.permit(Domain::Content)?;
        self.permit(Domain::Search)?;
        if doc.is_closed() {
            return Err(StorageError::Closed.into());
        }
        let parity = if doc.has_saved_document() {
            self.access(doc, |p, s, k| {
                if p.blocks(IMAGE) != 0 && parts.png.is_empty() {
                    return Err(Format::Missing);
                }
                p.verify(s, k)?;
                Ok(p.has_parity())
            })?
        } else {
            false
        };
        self.commit(doc, parts, parity, rng)
    }

    /// Restore an older version of the open document. The old bytes are bound to
    /// their own revision, so authenticate all of them there and seal the parts
    /// as a new revision. The current version may be damaged and stays in the
    /// history. The v7 RESTORE operation must not be used: its copy cannot be opened.
    pub fn restore<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        grant: RecoveryGrant,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.permit(Domain::Content)?;
        self.permit(Domain::Search)?;
        if doc.is_dirty() {
            return Err(StorageError::UnsavedChanges.into());
        }
        let draft = doc.draft().ok_or(StorageError::NotLoaded)?;
        let loaded = draft.loaded_revision;
        self.check_object(draft.object)?;
        self.check_object(grant.object)?;
        let stat = doc.metadata()?;
        if stat.revision != loaded || grant.current != loaded {
            return Err(StorageError::Conflict.into());
        }
        let retained = &stat.history[..stat.history_count];
        let selector = retained
            .iter()
            .position(|v| v.revision == grant.version)
            .ok_or(StorageError::NotFound {
                object: grant.object,
                revision: grant.version,
            })?
            + 1;
        let mut old = vec![0; MAX_BYTES];
        let n = doc.read_history(loaded, selector, &mut old)?;
        self.renew(doc, &old[..n], grant.version, rng)
    }

    /// Bring a deleted project back as a new revision of the same object. The
    /// kept content is authenticated before anything is written, and one
    /// commit replaces the deletion. The volume's own RESTORE must not be used.
    pub fn undelete<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        deleted: &Deleted,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.permit(Domain::Content)?;
        self.permit(Domain::Search)?;
        self.check_object(deleted.object)?;
        let mut old = vec![0; MAX_BYTES];
        let n = doc.read_deleted(deleted, &mut old)?;
        doc.create_over(deleted)?;
        let result = self.renew(doc, &old[..n], deleted.content_revision, rng);
        if result.is_err() && !doc.is_uncertain() {
            doc.discard_changes()?;
        }
        result
    }

    /// Authenticate `old` under the revision that wrote it and commit its parts
    /// as the next revision of the loaded object.
    fn renew<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        old: &[u8],
        version: u64,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        let (markdown, png, index, parity) = self.authenticated(old, version, |p, s, k| {
            p.verify(s, k)?;
            let png = match p.blocks(IMAGE) {
                0 => Bytes::default(),
                _ => p.read(s, k, IMAGE, 0)?,
            };
            Ok((
                p.read(s, k, TEXT, 0)?,
                png,
                p.read(s, k, INDEX, 0)?,
                p.has_parity(),
            ))
        })?;
        let parts = Parts {
            markdown: &markdown,
            png: &png,
            index: &index,
        };
        self.commit(doc, parts, parity, rng)
    }

    fn commit<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        parts: Parts<'_>,
        parity: bool,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        let draft = doc.draft().ok_or(StorageError::NotLoaded)?;
        self.check_object(draft.object)?;
        if !doc.has_saved_document() && !draft.contents.is_empty() {
            return Err(StorageError::UnsavedChanges.into());
        }
        Part::Markdown.check(parts.markdown)?;
        if !parts.png.is_empty() {
            Part::Png.check(parts.png)?;
        }
        let index = core::str::from_utf8(parts.index).map_err(|_| Error::InvalidPart)?;
        if index.is_empty()
            || index
                .lines()
                .any(|l| !l.split_once('\t').is_some_and(|(key, _)| !key.is_empty()))
        {
            return Err(Error::InvalidPart);
        }
        let mut keys = Bound {
            broker: self,
            version: draft.loaded_revision.checked_add(1).ok_or(Format::Bounds)?,
            head: None,
            rng: Some(rng),
        };
        let mut s = Buffer {
            source: &[],
            encoded: Vec::new(),
        };
        let mut items = [
            (INDEX, parts.index),
            (TEXT, parts.markdown),
            (IMAGE, parts.png),
        ]
        .into_iter()
        .filter(|(kind, data)| *kind != IMAGE || !data.is_empty());
        Project::create(&mut s, &mut keys, parity, |buf| {
            let Some((kind, bytes)) = items.next() else {
                return Ok(None);
            };
            buf.get_mut(..bytes.len())
                .ok_or(Format::TooLarge)?
                .copy_from_slice(bytes);
            Ok(Some((kind, bytes.len())))
        })?;
        self.ready()?;
        doc.replace_contents(&s.encoded)?;
        let result = doc.save();
        // Only a clean project or an empty new draft can reach this point.
        // On a lost commit reply keep the sealed candidate for reconciliation.
        if result.is_err() && !doc.is_uncertain() {
            if doc.has_saved_document() {
                doc.discard_changes()?;
            } else {
                doc.replace_contents(&[])?;
            }
        }
        Ok(result?)
    }
}

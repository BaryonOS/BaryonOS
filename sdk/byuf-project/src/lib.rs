#![no_std]
#![forbid(unsafe_code)]
//! BYUF document operations for a broker with already granted KEY1 and v7 endpoints.
//! No global handles, key caching, automatic format conversion or fallback.
//! The name of a project is sealed inside it. The volume only gets a neutral
//! name (ADR-BYUF-PROJECT-NAMES-20261222).
extern crate alloc;
mod keys;
use alloc::{format, string::String, vec, vec::Vec};
use baryon_format::{
    Bytes, Domain, Error as Format, Head, Keyring, Project, Storage, IMAGE, INDEX, TEXT,
};
use keys::Bound;
pub use keys::{fill, Broker};
use nieuw_os_catalog_client::Transport as Volume;
pub use nieuw_os_document_session::byuf::MAX_BYTES;
use nieuw_os_document_session::{
    byuf::{identify, is_project, Kind},
    volume::{Deleted, DocumentSession, Error as StorageError, Stat},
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

/// The record with the name, one of the optional extensions of PRV1. Another
/// reader keeps it and need not understand it. This profile requires it.
const NAME: u16 = 0x1004;
/// Plain bytes of every name record, zero filled, so its size tells nothing.
const NAME_BYTES: usize = volume_core::NAME;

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

/// The name of a project: its title with the native suffix. The limit counts
/// bytes, and a title that does not fit is refused, never shortened.
pub fn file_name(title: &str) -> Result<String> {
    let stem = title.strip_suffix(".byuf").unwrap_or(title);
    let name = [stem, ".byuf"].concat();
    if stem.trim().is_empty() || !volume_core::valid_name(name.as_bytes()) {
        return Err(Error::InvalidPart);
    }
    Ok(name)
}
/// What the volume stores as the name. It says nothing about the project.
fn neutral_name(object: u64) -> String {
    format!("protected-{object}.byuf")
}
/// The authenticated name of an open project.
fn name_of<S: Storage>(p: &Project, s: &mut S, k: &mut impl Keyring) -> Core<String> {
    decode_name(&p.read(s, k, NAME, 0)?)
}
fn decode_name(bytes: &[u8]) -> Core<String> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let name = core::str::from_utf8(&bytes[..end]).map_err(|_| Format::Integrity)?;
    if bytes.len() != NAME_BYTES
        || bytes[end..].iter().any(|b| *b != 0)
        || !file_name(name).is_ok_and(|n| n == name)
    {
        return Err(Format::Integrity);
    }
    Ok(name.into())
}

const FOOTER: usize = 512;

/// A stored project that is read in pieces: a list needs only the names.
struct Pieces<'a, 'b, V: Volume> {
    doc: &'a mut DocumentSession<'b, V>,
    object: u64,
    revision: u64,
    length: usize,
    failed: Option<StorageError>,
    // The locator and Project::open use the same bytes from this one v7 revision.
    footer: Option<[u8; FOOTER]>,
}
/// Only another layout name is the work of a newer version. The known one with other
/// content around it is damage.
fn known_layout(head: &[u8]) -> Result<()> {
    if is_project(head) && head.get(8..12).is_some_and(|name| name != b"PRV1") {
        return Err(Error::Unsupported);
    }
    Ok(())
}
impl<V: Volume> Storage for Pieces<'_, '_, V> {
    fn extent(&self) -> Core<u64> {
        Ok(self.length as u64)
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> Core<()> {
        let at = usize::try_from(at).map_err(|_| Format::Bounds)?;
        if at
            .checked_add(out.len())
            .is_none_or(|end| end > self.length)
        {
            return Err(Format::Bounds);
        }
        let footer = out.len() == FOOTER && at + FOOTER == self.length;
        if let (true, Some(bytes)) = (footer, &self.footer) {
            out.copy_from_slice(bytes);
            return Ok(());
        }
        self.doc
            .read_piece(self.object, self.revision, at, out)
            .map_err(|e| {
                self.failed = Some(e);
                Format::Io
            })?;
        if footer {
            self.footer = Some((&*out).try_into().map_err(|_| Format::Bounds)?);
        }
        Ok(())
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Core<()> {
        Err(Format::Unsupported)
    }
    fn trim(&mut self, _: u64) -> Core<()> {
        Err(Format::Unsupported)
    }
    fn flush(&mut self) -> Core<()> {
        Err(Format::Unsupported)
    }
}

/// All parts of one authenticated version.
struct Everything {
    name: String,
    markdown: Bytes,
    png: Bytes,
    index: Bytes,
    parity: bool,
}
impl Everything {
    fn parts(&self) -> Parts<'_> {
        Parts {
            markdown: &self.markdown,
            png: &self.png,
            index: &self.index,
        }
    }
}
fn everything<S: Storage>(p: &Project, s: &mut S, k: &mut impl Keyring) -> Core<Everything> {
    let [name, markdown, png, index] =
        p.verify_and_read(s, k, [(NAME, 0), (TEXT, 0), (IMAGE, 0), (INDEX, 0)])?;
    Ok(Everything {
        name: decode_name(&name.ok_or(Format::Missing)?)?,
        markdown: markdown.ok_or(Format::Missing)?,
        png: png.unwrap_or_default(),
        index: index.ok_or(Format::Missing)?,
        parity: p.has_parity(),
    })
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
        if b.len() > MAX_BYTES - self.encoded.len() {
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
        let name = file_name(title)?;
        doc.create_available(self.object, neutral_name(self.object).as_bytes())?;
        let result = self.commit(doc, &name, parts, false, false, rng);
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
        known_layout(b)?;
        match identify(b) {
            Some(Kind::Project) => {}
            Some(Kind::Transfer) => return Err(Error::Unsupported),
            _ => return Err(Format::Integrity.into()),
        }
        let mut s = Buffer {
            source: b,
            encoded: Vec::new(),
        };
        self.opened(&mut s, version, f)
    }
    fn opened<S: Storage, R>(
        &mut self,
        s: &mut S,
        version: u64,
        f: impl FnOnce(&Project, &mut S, &mut Bound<'_, T>) -> Core<R>,
    ) -> Result<R> {
        // Before the footer: damage elsewhere must not hide that a newer version
        // wrote the file.
        let mut name = [0; 12];
        s.read(0, &mut name)?;
        known_layout(&name)?;
        let end = s.extent()?;
        let mut footer = [0; FOOTER];
        s.read(
            end.checked_sub(FOOTER as u64).ok_or(Format::Bounds)?,
            &mut footer,
        )?;
        // The v7 object and content revision are bound by every KEY1 record.
        // This footer locator is only trusted after KEY1 and directory authentication.
        let head = Head {
            revision: 1,
            end,
            root: *blake3::hash(&footer).as_bytes(),
        };
        let mut keys = Bound {
            broker: self,
            version,
            head: Some(head),
            rng: None,
        };
        let p = Project::open(s, &mut keys)?;
        let images = p.blocks(IMAGE);
        if images > 1
            || p.record_count() != 3 + images
            || p.blocks(NAME) != 1
            || p.blocks(TEXT) != 1
            || p.blocks(INDEX) != 1
        {
            return Err(Error::Unsupported);
        }
        let result = f(&p, s, &mut keys)?;
        self.ready()?;
        Ok(result)
    }
    /// Authenticate every stored byte of the open project. `open` checks only
    /// the directory.
    pub fn verify<V: Volume>(&mut self, doc: &mut DocumentSession<'_, V>) -> Result<()> {
        self.access(doc, |p, s, k| p.verify(s, k))
    }
    /// The name of the open project.
    pub fn name<V: Volume>(&mut self, doc: &mut DocumentSession<'_, V>) -> Result<String> {
        self.permit(Domain::Content)?;
        self.access(doc, |p, s, k| name_of(p, s, k))
    }
    /// The name inside a stored project that need not be open. Only the name
    /// and the directory are authenticated, not the other parts.
    pub fn stored_name<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        object: u64,
        stat: &Stat,
    ) -> Result<String> {
        self.stored(doc, object, stat, |p, s, k| name_of(p, s, k))
    }
    /// The text inside a stored project that need not be open.
    pub fn stored_text<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        object: u64,
        stat: &Stat,
    ) -> Result<Bytes> {
        self.stored(doc, object, stat, |p, s, k| p.read(s, k, TEXT, 0))
    }
    fn stored<'b, V: Volume, R>(
        &mut self,
        doc: &mut DocumentSession<'b, V>,
        object: u64,
        stat: &Stat,
        f: impl FnOnce(&Project, &mut Pieces<'_, 'b, V>, &mut Bound<'_, T>) -> Core<R>,
    ) -> Result<R> {
        let mut s = Pieces {
            doc,
            object,
            revision: stat.revision,
            length: stat.length,
            failed: None,
            footer: None,
        };
        let found = self.elsewhere(object, |broker| {
            broker.opened(&mut s, stat.version_revision, f)
        });
        match s.failed {
            Some(e) => Err(e.into()),
            None => found,
        }
    }
    /// The name inside a deleted project.
    pub fn deleted_name<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        deleted: &Deleted,
    ) -> Result<String> {
        let mut old = vec![0; MAX_BYTES];
        let n = doc.read_deleted(deleted, &mut old)?;
        self.elsewhere(deleted.object, |broker| {
            broker.authenticated(&old[..n], deleted.content_revision, |p, s, k| {
                name_of(p, s, k)
            })
        })
    }
    /// Use another object for one step. The selected one stays selected.
    fn elsewhere<R>(&mut self, object: u64, f: impl FnOnce(&mut Self) -> Result<R>) -> Result<R> {
        let selected = core::mem::replace(&mut self.object, object);
        let result = self.permit(Domain::Content).map_err(Error::from);
        let result = result.and_then(|()| f(self));
        self.object = selected;
        result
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
        Ok(render(&self.read_part(doc, part)?))
    }
    /// Return the checked part in its zeroizing buffer for a multi-message read.
    pub fn read_part<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        part: Part,
    ) -> Result<Bytes> {
        self.permit(Domain::Content)?;
        let bytes = self.access(doc, |p, s, k| p.read(s, k, part.kind(), 0))?;
        part.check(&bytes)?;
        Ok(bytes)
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
    /// Without a `title` the project keeps its name.
    pub fn save<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        title: Option<&str>,
        parts: Parts<'_>,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.save_edit(
            doc,
            title,
            parts.markdown,
            Some(parts.png),
            parts.index,
            rng,
        )
    }

    /// Save a staged edit. An absent image keeps the authenticated original.
    /// An explicitly empty image still cannot remove an existing one.
    pub fn save_edit<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        title: Option<&str>,
        markdown: &[u8],
        png: Option<&[u8]>,
        index: &[u8],
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.permit(Domain::Content)?;
        self.permit(Domain::Search)?;
        if doc.is_closed() {
            return Err(StorageError::Closed.into());
        }
        let title = title.map(file_name).transpose()?;
        let (name, original, parity) = self.access(doc, |p, s, k| {
            if p.blocks(IMAGE) != 0 && png.is_some_and(<[u8]>::is_empty) {
                return Err(Format::Missing);
            }
            let [name, image] = p.verify_and_read(s, k, [(NAME, 0), (IMAGE, 0)])?;
            let original = if png.is_none() { image } else { None };
            Ok((
                decode_name(&name.ok_or(Format::Missing)?)?,
                original,
                p.has_parity(),
            ))
        })?;
        let png = match (png, &original) {
            (Some(new), _) => new,
            (None, Some(old)) => {
                Part::Png.check(old)?;
                old.as_slice()
            }
            (None, None) => &[],
        };
        let parts = Parts {
            markdown,
            png,
            index,
        };
        self.commit(doc, &title.unwrap_or(name), parts, parity, false, rng)
    }

    /// Store the open project under a new name. The new version takes the
    /// place of the current one: it holds the same parts, so nothing is lost,
    /// and the older versions stay.
    pub fn rename<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        title: &str,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.permit(Domain::Content)?;
        self.permit(Domain::Search)?;
        let name = file_name(title)?;
        let all = self.access(doc, |p, s, k| everything(p, s, k))?;
        self.commit(doc, &name, all.parts(), all.parity, true, rng)
    }

    /// Restore an older version of the open document. The old bytes are bound to
    /// their own revision, so authenticate all of them there and seal the parts
    /// as a new revision. The current version may be damaged and stays in the
    /// history. The v7 RESTORE operation must not be used: its copy cannot be opened.
    /// Without a `title` the project gets the name that the older version has.
    pub fn restore<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        grant: RecoveryGrant,
        title: Option<&str>,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        self.permit(Domain::Content)?;
        self.permit(Domain::Search)?;
        if doc.is_dirty() {
            return Err(StorageError::UnsavedChanges.into());
        }
        self.check_object(grant.object)?;
        let old = self.retained(doc, grant.current, grant.version)?;
        self.renew(doc, &old, grant.version, title, rng)
    }
    /// One part of an older version of the open document, authenticated under
    /// the revision that wrote it. Nothing changes.
    pub fn older_part<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        current: u64,
        version: u64,
        part: Part,
    ) -> Result<Bytes> {
        self.permit(Domain::Content)?;
        let old = self.retained(doc, current, version)?;
        let bytes = self.authenticated(&old, version, |p, s, k| p.read(s, k, part.kind(), 0))?;
        part.check(&bytes)?;
        Ok(bytes)
    }
    /// The stored bytes of an older version, not authenticated.
    fn retained<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        current: u64,
        version: u64,
    ) -> Result<Vec<u8>> {
        let draft = doc.draft().ok_or(StorageError::NotLoaded)?;
        let (object, loaded) = (draft.object, draft.loaded_revision);
        self.check_object(object)?;
        let stat = doc.metadata()?;
        if stat.revision != loaded || current != loaded {
            return Err(StorageError::Conflict.into());
        }
        let selector = stat.history[..stat.history_count]
            .iter()
            .position(|v| v.revision == version)
            .ok_or(StorageError::NotFound {
                object: object as u32,
                revision: version,
            })?
            + 1;
        let mut old = vec![0; MAX_BYTES];
        let n = doc.read_history(loaded, selector, &mut old)?;
        old.truncate(n);
        Ok(old)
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
        let result = self.renew(doc, &old[..n], deleted.content_revision, None, rng);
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
        title: Option<&str>,
        rng: &mut impl FnMut(&mut [u8]) -> Core<()>,
    ) -> Result<SaveOutcome> {
        let all = self.authenticated(old, version, |p, s, k| everything(p, s, k))?;
        let name = title.map(file_name).transpose()?;
        self.commit(
            doc,
            name.as_deref().unwrap_or(&all.name),
            all.parts(),
            all.parity,
            false,
            rng,
        )
    }

    fn commit<V: Volume>(
        &mut self,
        doc: &mut DocumentSession<'_, V>,
        name: &str,
        parts: Parts<'_>,
        parity: bool,
        replace: bool,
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
        let mut sealed = [0; NAME_BYTES];
        sealed[..name.len()].copy_from_slice(name.as_bytes());
        // The name comes first, so a list finds it beside the header.
        let mut items = [
            (NAME, &sealed[..]),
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
        let result = match replace {
            true => doc.save_in_place(),
            false => doc.save(),
        };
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

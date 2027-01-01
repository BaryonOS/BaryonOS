//! Unsaved text of an ordinary document, kept on the volume for after a power cut, a
//! crash or a restart (#2258).
//!
//! The kept text of document `n` below 8 is record `KEPT.start + n`. That of a document
//! from `FIRST_MORE` is in one of the eight records behind those, and starts with a `Head`
//! that names the document. Name, head and text are one COMMIT.
//! Nothing here writes the document or one of its earlier versions. A protected project is
//! never kept: its text may not reach the disk unencrypted.
use super::*;
use volume_core::KEPT;

/// Ticks between two looks whether there is unsaved text.
const LOOK: u64 = 100;
/// Ticks between two times that it is written.
const KEEP: u64 = 1000;
/// Ticks to wait after the volume refused something for lack of access.
const REFUSED: u64 = 6000;
/// The places that this app knows, counted from `KEPT.start`.
const PLACES: u64 = if MANY { 16 } else { 8 };

/// What comes before a text in the second row: a mark, its version, and the document with
/// the revision that the text changes (ADR-VOLUME-PARTITION-20261227).
#[derive(Clone, Copy)]
pub(super) struct Head {
    pub(super) object: u64,
    revision: u64,
}

impl Head {
    pub(super) const SIZE: usize = 24;
}

#[cfg(feature = "many-documents")]
impl Head {
    const MARK: [u8; 8] = *b"KEPTTEXT";
    const VERSION: u32 = 1;

    pub(super) fn encode(self) -> [u8; Self::SIZE] {
        let mut out = [0; Self::SIZE];
        out[..8].copy_from_slice(&Self::MARK);
        out[8..12].copy_from_slice(&Self::VERSION.to_le_bytes());
        out[12..16].copy_from_slice(&(self.object as u32).to_le_bytes());
        out[16..].copy_from_slice(&self.revision.to_le_bytes());
        out
    }

    /// `None`: a text without a document, also when a newer version wrote it.
    pub(super) fn decode(bytes: &[u8; Self::SIZE]) -> Option<Self> {
        let object = u64::from(volume_core::get32(bytes, 12));
        let known = bytes[..8] == Self::MARK
            && volume_core::get32(bytes, 8) == Self::VERSION
            && object >= volume_core::FIRST_MORE
            && is_document(object);
        known.then(|| Self {
            object,
            revision: volume_core::get64(bytes, 16),
        })
    }
}

/// The text in this place starts with a `Head`.
pub(super) fn second_row(place: u64) -> bool {
    MANY && place >= KEPT.start + PER_DOMAIN as u64
}

/// Whether the text of this document is in the second row.
fn is_more(object: u64) -> bool {
    MANY && object >= PER_DOMAIN as u64
}

/// What this session keeps, and the text of an earlier run.
#[derive(Default)]
pub(super) struct Keeper {
    held: Option<Held>,
    /// One bit for each place that this session wrote and no longer needs.
    old: u16,
    /// Where the next question starts, so that a text that cannot be read hides no other.
    next: u64,
    found: Option<Kept>,
    look: u64,
    /// The held text was no longer needed at the last look.
    unneeded: bool,
}

#[derive(Clone, Copy)]
struct Held {
    place: u8,
    /// The open document with this text. It is another one than that of the place after
    /// the text of a missing document was restored.
    object: u16,
    /// Checksum of the kept text. 0: write it again.
    sum: u64,
}

fn bit(place: u8) -> u16 {
    1 << (place % 16)
}

impl Keeper {
    /// The next service may be another volume, or not know the last COMMIT.
    pub(super) fn look_again(&mut self) {
        if let Some(held) = &mut self.held {
            held.sum = 0;
        }
    }

    #[cfg(feature = "many-documents")]
    pub(super) fn holds_text_of(&self, object: u64) -> bool {
        self.held
            .is_some_and(|held| u64::from(held.object) == object)
    }
}

/// Text that an earlier run of the app left behind. Small: an app keeps it on its stack.
#[derive(Clone, Copy)]
pub struct Kept {
    place: u8,
    /// The document that the text names.
    object: Option<u16>,
    /// The document itself is no longer there, or was never saved.
    pub missing: bool,
    /// The document was changed after this text was kept.
    pub changed: bool,
}

impl<T: Transport> DocumentSession<'_, T> {
    /// Checksum of the open unsaved text with its name; `None` when there is nothing to
    /// keep.
    #[inline(never)]
    fn unsaved_sum(&self) -> Option<u64> {
        let loaded = self.loaded.as_ref().filter(|_| self.is_dirty())?;
        #[cfg(feature = "projects")]
        if self.routes(loaded.object) {
            return None;
        }
        let name = volume_core::checksum_update(volume_core::FNV_OFFSET, &loaded.name);
        Some(volume_core::checksum_update(
            name,
            &self.buffers.draft[..loaded.length],
        ))
    }

    /// Keep the unsaved text for after a power cut, or remove what was kept once nothing is
    /// unsaved. The caller has no other work now, and gives the time in ticks.
    ///
    /// The first new text is written within `LOOK` ticks, changed text once in `KEEP`. Text
    /// that was saved or discarded goes at once, so little is left to do at a shutdown. An
    /// error leaves the open text and the document as they are; the next attempt waits as
    /// long as after a write.
    pub fn keep_unsaved(&mut self, now: u64) {
        // Once: a disk that refuses the removal is asked again after the usual wait.
        let unneeded = self.keeper.held.is_some() && !self.is_dirty();
        let first = unneeded && !self.keeper.unneeded;
        self.keeper.unneeded = unneeded;
        if now >= self.keeper.look || first {
            // A read-only volume refuses this too. A damaged one may recover.
            let wait = if core::mem::take(&mut self.session.refused) {
                REFUSED
            } else if self.keep() == Ok(false) {
                LOOK
            } else {
                KEEP
            };
            self.keeper.look = now.saturating_add(wait);
        }
    }

    /// `keep_unsaved` without its waits. Is there unsaved text?
    #[inline(never)]
    pub fn keep(&mut self) -> Result<bool, Error> {
        self.writable()?;
        let (
            Some(sum),
            Some(&Loaded {
                object,
                length,
                revision: _changes,
                ..
            }),
        ) = (self.unsaved_sum(), self.loaded.as_ref())
        else {
            return self.forget_kept().map(|()| false);
        };
        // Else the document of `held` was saved, discarded or copied to this one.
        let held = self
            .keeper
            .held
            .filter(|held| u64::from(held.object) == object);
        if held.is_some_and(|held| held.sum == sum) {
            return self.forget_old();
        }
        // A text that was restored into a document of the other row moves with it.
        let held = held.filter(|held| second_row(held.place.into()) == is_more(object));
        let place = match held {
            Some(held) => held.place,
            None => self.place_for(object)?,
        };
        if held.is_none() && self.holds(place) {
            self.forget_kept()?;
        }
        let revision = match self.session.stat(place.into()) {
            Err(Error::NotFound { revision, .. }) => revision,
            Ok(stat) if held.is_some() => stat.revision,
            // Kept earlier, and the person has not decided about it.
            Ok(_) => return Err(Error::Conflict),
            Err(error) => return Err(error),
        };
        let head = if is_more(object) { Head::SIZE } else { 0 };
        let mut upload = self.begin_upload(place.into(), revision, head)?;
        let length = head + length;
        #[cfg(feature = "many-documents")]
        if head != 0 {
            let head = Head {
                object,
                revision: _changes,
            };
            self.send_head(place.into(), revision, &mut upload, head)?;
        }
        while upload.offset < length {
            (_, upload.offset) = self.upload_next(place.into(), revision, &upload, length)?;
        }
        // Without an answer, only the volume knows what it holds.
        let next = Held {
            place,
            object: object as u16,
            sum: 0,
        };
        if let Some(before) = self.keeper.held.replace(next) {
            if before.place != place {
                self.keeper.old |= bit(before.place);
            }
        }
        self.upload_next(place.into(), revision, &upload, length)
            .map_err(|error| self.failed_elsewhere(error))?;
        self.keeper.held = Some(Held { sum, ..next });
        // Not earlier: the text was in no other place on the disk.
        self.forget_old()
    }

    /// The place for the text of a document of which this session keeps none yet.
    #[cfg(not(feature = "many-documents"))]
    fn place_for(&mut self, object: u64) -> Result<u8, Error> {
        Ok((KEPT.start + object) as u8)
    }

    pub(super) fn holds(&self, place: u8) -> bool {
        self.keeper.old & bit(place) != 0
            || self.keeper.held.is_some_and(|held| held.place == place)
    }

    /// Remove the places that are no longer needed; one that fails is tried again later.
    #[inline(never)]
    fn forget_old(&mut self) -> Result<bool, Error> {
        while self.keeper.old != 0 {
            let place = KEPT.start + u64::from(self.keeper.old.trailing_zeros());
            self.remove_kept(place)?;
            self.keeper.old &= self.keeper.old - 1;
        }
        Ok(true)
    }

    /// Remove what this session kept. The app calls it before it ends without unsaved
    /// text; `keep_unsaved` does so by itself.
    #[inline(never)]
    pub fn forget_kept(&mut self) -> Result<(), Error> {
        if let Some(held) = self.keeper.held.take() {
            self.keeper.old |= bit(held.place);
        }
        self.forget_old().map(|_| ())
    }

    /// DELETE and PURGE. A power cut between the two leaves a deleted record, and the next
    /// `find_kept` finishes the removal.
    #[inline(never)]
    fn remove_kept(&mut self, place: u64) -> Result<(), Error> {
        self.writable()?;
        let revision = match self.session.stat(place) {
            Ok(stat) => self
                .session
                .change(wire::DELETE, place, stat.revision, 0, &[])
                .map_err(|error| self.failed_elsewhere(error))?,
            Err(Error::NotFound { revision, .. }) => {
                if revision == 0 || self.session.deleted_at_revision(place, revision)?.is_none() {
                    return Ok(());
                }
                revision
            }
            Err(error) => return Err(error),
        };
        self.session
            .change(wire::PURGE, place, revision, 0, &[])
            .map(|_| ())
            .map_err(|error| self.failed_elsewhere(error))
    }

    /// The text of an earlier run that `find_kept` found.
    pub fn kept(&self) -> Option<&Kept> {
        self.keeper.found.as_ref()
    }

    /// Name and length of the first text of an earlier run about which the person must
    /// decide; `kept` then says the rest. What a power cut left half removed, and text that
    /// is the stored document, is removed here.
    #[inline(never)]
    pub fn find_kept(&mut self) -> Result<Option<Stat>, Error> {
        self.keeper.found = None;
        // An older volume has no such place, and would count the question as refused.
        if matches!(self.session.query(wire::SPACE, 0), Ok((space, _)) if space.count == 0) {
            return Ok(None);
        }
        let mut last = Ok(None);
        for step in 0..PLACES {
            let place = KEPT.start + (self.keeper.next + step) % PLACES;
            if self.holds(place as u8) {
                continue;
            }
            match self.session.stat(place) {
                Ok(stat) => {
                    let head = match self.head(place, &stat) {
                        Ok(head) => head,
                        Err(error @ Error::Service(Status::Io)) => {
                            last = Err(error);
                            continue;
                        }
                        Err(error) => return Err(error),
                    };
                    let object = match head {
                        Some(head) => Some(head.object),
                        None if second_row(place) => None,
                        None => Some(place - KEPT.start),
                    };
                    let stored = match object {
                        Some(object) => self.session.stat(object),
                        None => Err(Error::NotLoaded),
                    };
                    let (missing, changed) = match stored {
                        Ok(stored)
                            if stored.name == stat.name
                                && self.is_stored(place, &stat, head.is_some(), &stored)? =>
                        {
                            let _ = self.remove_kept(place);
                            continue;
                        }
                        Ok(stored) => (
                            false,
                            match head {
                                Some(head) => stored.revision != head.revision,
                                None => stored.modified > stat.modified,
                            },
                        ),
                        Err(Error::NotLoaded) => (true, false),
                        // The text is all that is left of a document that cannot be read.
                        Err(Error::NotFound { .. } | Error::Service(Status::Io)) => (true, false),
                        Err(error) => return Err(error),
                    };
                    self.keeper.next = place + 1;
                    self.keeper.found = Some(Kept {
                        place: place as u8,
                        object: object.map(|object| object as u16),
                        missing,
                        changed,
                    });
                    return Ok(Some(stat));
                }
                Err(Error::NotFound { .. }) => {}
                // The other texts can still be asked about.
                Err(error @ Error::Service(Status::Io)) => {
                    last = Err(error);
                    continue;
                }
                Err(error) => return Err(error),
            }
            // A volume that may not be written keeps the rest until later.
            let _ = self.remove_kept(place);
        }
        last
    }

    /// Open the document with the kept text as an unsaved change. Without a document that
    /// can be read it becomes a new, unsaved one. Writes nothing.
    #[inline(never)]
    pub fn restore_kept(&mut self) -> Result<(), Error> {
        let kept = self.keeper.found.take().ok_or(Error::NotLoaded)?;
        let place = kept.place.into();
        let document = kept.object.filter(|_| !kept.missing);
        if document.is_none_or(|object| self.open(object.into()).is_err()) {
            #[cfg(feature = "many-documents")]
            let free = self.free_document_but(Some(kept.place))?;
            #[cfg(not(feature = "many-documents"))]
            let free = self.first_free_object()?;
            let object = free.ok_or(Error::Service(Status::Full))?;
            // The kept name follows below.
            self.create_available(object, b"-")?;
        }
        // Of a text that was restored before and then given up.
        let stat = self
            .forget_kept()
            .and_then(|()| self.read_kept(place, kept.object.is_some()))
            .inspect_err(|_| self.unload())?;
        self.buffers.draft[stat.length..].fill(0);
        self.buffers.draft[..stat.length].copy_from_slice(&self.buffers.staging[..stat.length]);
        if let Some(loaded) = &mut self.loaded {
            loaded.length = stat.length;
            loaded.name = stat.name;
            loaded.name_length = stat.name_length;
            self.keeper.held = Some(Held {
                place: kept.place,
                object: loaded.object as u16,
                sum: 0,
            });
        }
        Ok(())
    }

    #[cfg(not(feature = "many-documents"))]
    fn head(&mut self, _: u64, _: &Stat) -> Result<Option<Head>, Error> {
        Ok(None)
    }

    /// Whether the document is what this place keeps.
    #[cfg(not(feature = "many-documents"))]
    fn is_stored(&mut self, _: u64, kept: &Stat, _: bool, stored: &Stat) -> Result<bool, Error> {
        Ok(stored.content_sum == kept.content_sum && stored.length == kept.length)
    }

    #[cfg(not(feature = "many-documents"))]
    fn read_kept(&mut self, place: u64, _: bool) -> Result<Stat, Error> {
        self.read_stored(place, None)
    }

    /// The person gives the kept text up.
    pub fn discard_kept(&mut self) -> Result<(), Error> {
        match self.keeper.found.take() {
            Some(kept) => self.remove_kept(kept.place.into()),
            None => Err(Error::NotLoaded),
        }
    }
}

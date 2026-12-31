//! Documents behind the first eight (#1658): numbers from `FIRST_MORE` on a volume of
//! format 7. Lists come in pages, so an app needs no room for all of them.
use super::kept::{second_row, Head};
use super::*;
pub use volume_core::client::Page;
use volume_core::{FIRST_MORE, FNV_OFFSET, KEPT};

/// What a page lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listing<'a> {
    Documents(ListFilter),
    /// Name or content contains this text, of 1 to `NAME` bytes.
    Search(ListFilter, &'a [u8]),
    /// Deleted documents that can be restored.
    Deleted,
}

impl<T: Transport> VolumeSession<T> {
    fn page(
        &mut self,
        (operation, filter, query): (u16, u32, &[u8]),
        from: u64,
    ) -> Result<Page, Error> {
        let domain = (self.domain * PER_DOMAIN) as u64;
        // Before the list: a change between the two makes the next page differ.
        let clock = self.query(wire::DOMAIN_STAT, domain)?.0.aux;
        let mut h = self.header(operation, domain)?;
        h.aux = from;
        h.count = filter;
        h.length = query.len() as u32;
        h.name_length = h.length;
        let (reply, body) = self.exchange(&h, query)?;
        let mut page = Page::of(&reply, &body);
        // The service adds up the revisions of the first row only.
        page.generation = clock;
        if page.next == PER_DOMAIN as u64 {
            // A smaller volume has no document behind the first row.
            let more = self.domain == 0 && self.has_more()?;
            page.next = if more { FIRST_MORE } else { wire::LIST_END };
        }
        Ok(page)
    }

    /// Whether the volume has documents behind the first row. A damaged one of format 7
    /// does not say its space, and its other documents can still be listed.
    fn has_more(&mut self) -> Result<bool, Error> {
        match self.query(wire::SPACE, 0) {
            Ok((space, _)) => Ok(space.count != 0),
            Err(Error::Service(Status::Io)) => Ok(true),
            Err(error) => Err(error),
        }
    }
}

impl<T: Transport> DocumentSession<'_, T> {
    /// The documents from number `from` on, at most `LIST_MAX`: 0 for the first page, then
    /// `next` of the page before. `next` is `LIST_END` after the last page. A page can be
    /// empty before that. Start again when `generation` changes: every change of a document
    /// or of kept unsaved text gives another one.
    #[inline(never)]
    pub fn page(&mut self, listing: Listing<'_>, from: u64) -> Result<Page, Error> {
        self.available()?;
        self.idle()?;
        let request = match listing {
            Listing::Documents(filter) => (wire::LIST, filter.wire()?, &[][..]),
            Listing::Search(filter, query) if (1..=NAME).contains(&query.len()) => {
                (wire::SEARCH, filter.wire()?, query)
            }
            Listing::Search(..) => return Err(Error::InvalidRequest),
            Listing::Deleted => (wire::LIST, wire::DELETED, &[][..]),
        };
        self.session.page(request, from)
    }

    /// A number for a new document. No deleted document and no unsaved text of an earlier
    /// run has it. `None`: the volume has no more. `Conflict`: such texts name every number
    /// that the volume can add now, so the person decides about them first.
    pub fn free_document(&mut self) -> Result<Option<u64>, Error> {
        self.free_document_but(None)
    }

    /// `restored`: the person takes this text out of its place now.
    pub(super) fn free_document_but(&mut self, restored: Option<u8>) -> Result<Option<u64>, Error> {
        self.available()?;
        self.idle()?;
        if self.session.domain != 0 {
            return Err(Error::InvalidRequest);
        }
        let mut named = [u64::MAX; 2 * PER_DOMAIN];
        // A volume without these places counts the question as refused.
        if self.session.has_more()? {
            for (place, named) in KEPT.zip(&mut named) {
                if restored == Some(place as u8) {
                    continue;
                }
                match self.session.stat(place) {
                    Ok(stat) if second_row(place) => match self.head(place, &stat) {
                        Ok(head) => *named = head.map_or(u64::MAX, |head| head.object),
                        Err(Error::Service(Status::Io)) => {}
                        Err(error) => return Err(error),
                    },
                    // This place names its document, also when nobody can read it.
                    Ok(_) | Err(Error::Service(Status::Io)) if !second_row(place) => {
                        *named = place - KEPT.start;
                    }
                    Ok(_) => {}
                    // Nobody can read which document it names.
                    Err(Error::NotFound { .. } | Error::Service(Status::Io)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        let (mut from, mut taken) = (0, false);
        while from != wire::LIST_END {
            let page = (self.session).page((wire::LIST, wire::UNUSED, &[]), from)?;
            let free = page.entries().iter().map(|entry| entry.object);
            if let Some(object) = free.into_iter().find(|object| !named.contains(object)) {
                return Ok(Some(object));
            }
            taken |= !page.entries().is_empty();
            from = page.next;
        }
        if taken {
            return Err(Error::Conflict);
        }
        Ok(None)
    }

    /// Whether unsaved text of this document has a place. Ask before the person types: the
    /// second row has eight, and `Status::Full` says that they are taken. `Conflict`: the
    /// person has not decided yet about a text of an earlier run.
    pub fn can_keep(&mut self, object: u64) -> Result<(), Error> {
        self.writable()?;
        let held = self.keeper.holds_text_of(object);
        if held {
            return Ok(());
        }
        let place = self.place_for(object)?;
        if self.holds(place) {
            return Ok(());
        }
        match self.session.stat(place.into()) {
            Err(Error::NotFound { .. }) => Ok(()),
            Ok(_) => Err(Error::Conflict),
            Err(error) => Err(error),
        }
    }

    pub(super) fn place_for(&mut self, object: u64) -> Result<u8, Error> {
        if object < PER_DOMAIN as u64 {
            return Ok((KEPT.start + object) as u8);
        }
        let (mut free, mut own) = (None, None);
        for place in KEPT.start + PER_DOMAIN as u64..KEPT.end {
            if self.holds(place as u8) {
                own = Some(place as u8);
                continue;
            }
            let stat = match self.session.stat(place) {
                Ok(stat) => stat,
                Err(Error::NotFound { .. }) => {
                    free = free.or(Some(place as u8));
                    continue;
                }
                Err(Error::Service(Status::Io)) => continue,
                Err(error) => return Err(error),
            };
            match self.head(place, &stat) {
                // Kept earlier, and the person has not decided about it.
                Ok(Some(head)) if head.object == object => return Err(Error::Conflict),
                Ok(_) | Err(Error::Service(Status::Io)) => {}
                Err(error) => return Err(error),
            }
        }
        // The own one is of a text that is saved or given up.
        free.or(own).ok_or(Error::Service(Status::Full))
    }

    /// What the text in the second row names. A damaged text names nothing, like one with
    /// an unknown head, so the person can still remove it.
    pub(super) fn head(&mut self, place: u64, stat: &Stat) -> Result<Option<Head>, Error> {
        if !second_row(place) || stat.length < Head::SIZE {
            return Ok(None);
        }
        let mut bytes = [0; Head::SIZE];
        match self.session.read(place, stat.revision, &mut bytes) {
            Ok(_) => Ok(Head::decode(&bytes)),
            Err(Error::Service(Status::Corrupt)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The first APPEND of a text in the second row.
    pub(super) fn send_head(
        &mut self,
        place: u64,
        revision: u64,
        upload: &mut Upload,
        head: Head,
    ) -> Result<(), Error> {
        let mut h = wire::Header::new(wire::APPEND, upload.id, self.session.epoch, place);
        h.revision = revision;
        h.length = Head::SIZE as u32;
        self.session
            .exchange_upload(&h, &head.encode(), upload.token)?;
        upload.offset = Head::SIZE;
        Ok(())
    }

    /// Put the kept text, without its head, in `staging`.
    pub(super) fn read_kept(&mut self, place: u64, named: bool) -> Result<Stat, Error> {
        if !named || !second_row(place) {
            return self.read_stored(place, None);
        }
        let mut stat = self.session.stat(place)?;
        let end = stat.length;
        stat.length = end.checked_sub(Head::SIZE).ok_or(Error::Conflict)?;
        if stat.length > self.buffers.staging.len() {
            return Err(Error::ContentTooLarge);
        }
        self.forget_history();
        let mut head = [0; Head::SIZE];
        self.session.read(place, stat.revision, &mut head)?;
        let staging = &mut *self.buffers.staging;
        let mut sum = volume_core::checksum_update(FNV_OFFSET, &head);
        self.session.read_chunks(
            place,
            stat.revision,
            0,
            Head::SIZE..end,
            &mut |offset, bytes| {
                let at = offset - Head::SIZE;
                staging[at..at + bytes.len()].copy_from_slice(bytes);
                sum = volume_core::checksum_update(sum, bytes);
            },
        )?;
        if sum != stat.content_sum {
            return Err(self.session.protocol());
        }
        Ok(stat)
    }

    /// Whether the document is what this place keeps.
    pub(super) fn is_stored(
        &mut self,
        place: u64,
        kept: &Stat,
        named: bool,
        stored: &Stat,
    ) -> Result<bool, Error> {
        if !named {
            return Ok(stored.content_sum == kept.content_sum && stored.length == kept.length);
        }
        if stored.length + Head::SIZE != kept.length || stored.length > self.buffers.staging.len() {
            return Ok(false);
        }
        match self.read_kept(place, true) {
            Ok(_) => {}
            // The person decides, and the texts behind it get their turn.
            Err(Error::Service(Status::Io | Status::Corrupt)) => return Ok(false),
            Err(error) => return Err(error),
        }
        let text = &self.buffers.staging[..stored.length];
        Ok(volume_core::checksum_update(FNV_OFFSET, text) == stored.content_sum)
    }
}

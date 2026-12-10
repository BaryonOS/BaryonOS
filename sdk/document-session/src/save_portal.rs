//! Save step of the trusted save portal for fetched downloads (FR-A05).
//!
//! The app never holds a volume right. The portal collects the fetched body
//! in caller storage and stores it as a new object through
//! [`DocumentSession::create`], so it only ever creates: an occupied slot
//! answers [`Outcome::Failed`], never an overwrite. The volume endpoint is the
//! portal's `CreateOnly` binding (VOLUME-ENDPOINT-BINDINGS.md, I3); this
//! module adds no authority of its own.
use nieuw_os_catalog_client::{Delivery, Transport};

use crate::volume::{DocumentSession, Error, Status};

/// Why a body byte was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectError {
    /// Declared or delivered length exceeds the storage.
    TooLarge,
    /// `write` without a successful `begin`.
    NotStarted,
}

/// A fetched body held in caller storage. `abort` wipes what was collected.
pub struct Body<'a> {
    storage: &'a mut [u8],
    length: usize,
    open: bool,
}

impl<'a> Body<'a> {
    pub fn new(storage: &'a mut [u8]) -> Self {
        Self {
            storage,
            length: 0,
            open: false,
        }
    }

    /// Starts a new body; a declared length over the storage is refused
    /// before any byte arrives.
    pub fn begin(&mut self, declared: Option<u64>) -> Result<(), CollectError> {
        self.abort();
        if declared.is_some_and(|n| n > self.storage.len() as u64) {
            return Err(CollectError::TooLarge);
        }
        self.open = true;
        Ok(())
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), CollectError> {
        if !self.open {
            return Err(CollectError::NotStarted);
        }
        let end = match self.length.checked_add(bytes.len()) {
            Some(end) if end <= self.storage.len() => end,
            _ => {
                self.abort();
                return Err(CollectError::TooLarge);
            }
        };
        self.storage[self.length..end].copy_from_slice(bytes);
        self.length = end;
        Ok(())
    }

    pub fn abort(&mut self) {
        self.storage[..self.length].fill(0);
        self.length = 0;
        self.open = false;
    }

    pub fn contents(&self) -> &[u8] {
        &self.storage[..self.length]
    }
}

/// What the app may show. Only `Saved` means a COMMIT returned `Ok`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Saved {
        revision: u64,
    },
    /// Full, Quota, Stale, Io, an occupied slot, or an unknown delivery.
    Failed,
    /// No write grant: Access, NoSys, a read-only session, or an endpoint
    /// revoked before anything was sent.
    Unavailable,
}

/// Stores `body` as the new object `object` named `name`. Never retries: a
/// lost COMMIT reply reports `Failed`, never `Saved`; the caller reads the
/// slot before offering another save.
pub fn store<T: Transport>(
    session: &mut DocumentSession<'_, T>,
    object: u64,
    name: &[u8],
    body: &[u8],
) -> Outcome {
    let saved = session
        .create(object, name)
        .and_then(|()| session.replace_contents(body))
        .and_then(|()| session.save());
    match saved {
        Ok(crate::SaveOutcome::Saved { revision }) => Outcome::Saved { revision },
        // A created draft is always dirty, so `Unchanged` means nothing stored.
        Ok(crate::SaveOutcome::Unchanged { .. }) => Outcome::Failed,
        Err(error) => outcome(error),
    }
}

fn outcome(error: Error) -> Outcome {
    match error {
        Error::ReadOnly
        | Error::Service(Status::Access | Status::NoSys)
        | Error::Interrupted {
            delivery: Delivery::NotEnqueued,
            ..
        } => Outcome::Unavailable,
        _ => Outcome::Failed,
    }
}

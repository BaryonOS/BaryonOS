//! The lasting incident log (`system-journal`): the third object of the
//! system domain, beside the two settings slots.
use crate::{VolumeMedia, NAMES};
use system_journal::{
    FaultClass, Incident, IncidentLog, RestartOutcome, ServiceIdentity, LOG_BYTES,
};
use volume_core::{client::Transport, Status, SYSTEM_DOMAIN};

/// Index within the domain.
pub const SLOT: usize = NAMES.len();
pub const NAME: &[u8] = b"incidents";

/// Keep the last unanswered append until its revision can be checked. A later
/// append would advance that same revision and destroy the evidence.
#[derive(Default)]
pub struct Reports {
    reported: u64,
    stored: u64,
    retry_from: u64,
    unanswered: Option<u64>,
    replaced: bool,
}

impl Reports {
    pub fn reconnect<T: Transport>(&mut self, media: &mut VolumeMedia<T>) {
        media.log_write = self.unanswered;
        if self.checking() {
            self.replaced = true;
        } else {
            self.reported = self.retry_from;
        }
    }

    pub fn checking(&self) -> bool {
        self.unanswered.is_some()
    }

    pub fn check<T: Transport>(&mut self, media: &mut VolumeMedia<T>) {
        let Some(before) = self.unanswered else {
            return;
        };
        let Ok(stored) = media.log_landed(before) else {
            return;
        };
        self.unanswered = None;
        media.log_write = None;
        if stored {
            self.confirm();
        } else if self.replaced {
            self.reported = self.retry_from;
        }
        self.replaced = false;
    }

    fn confirm(&mut self) {
        self.stored += 1;
        self.retry_from = self.reported;
    }

    pub fn next(&self, incidents: u64) -> Option<u64> {
        (incidents > self.reported && !self.checking())
            .then(|| self.reported.max(incidents.saturating_sub(8)))
    }

    pub fn append<T: Transport>(
        &mut self,
        media: &mut VolumeMedia<T>,
        number: u64,
        incident: Option<Incident>,
        now: u64,
    ) {
        let stored = incident.is_some_and(|incident| media.append(incident, now).is_ok());
        self.reported = number + 1;
        self.unanswered = media.log_write;
        if stored {
            self.confirm();
        }
    }

    pub fn counts(&self) -> (u64, u64) {
        (self.stored, self.reported - self.stored)
    }
}

impl<T: Transport> VolumeMedia<T> {
    /// Any error leaves the stored log as it was.
    pub fn append(&mut self, incident: Incident, now: u64) -> Result<(), Status> {
        // In another domain the object can be a document of the user.
        if self.domain != SYSTEM_DOMAIN {
            return Err(Status::Range);
        }
        match self.try_append(incident, now) {
            Err(status @ (Status::Full | Status::Quota)) => {
                self.log_write = None;
                if self.make_room() {
                    self.try_append(incident, now)
                } else {
                    Err(status)
                }
            }
            result => result,
        }
    }

    fn try_append(&mut self, incident: Incident, now: u64) -> Result<(), Status> {
        let mut log = IncidentLog::default();
        let revision = match self.load() {
            Ok((stored, revision)) => {
                log = stored;
                revision
            }
            // A new log says that the old one was lost.
            Err((Status::Corrupt, revision)) => {
                let mut code = [0; 32];
                code[..11].copy_from_slice(b"LOG_DAMAGED");
                log.add(
                    Incident {
                        fault: FaultClass::ServiceFailure,
                        service: Some(ServiceIdentity::ObjectStore),
                        restart: RestartOutcome::NotAttempted,
                        code,
                        ..incident
                    },
                    now,
                );
                revision
            }
            Err((status, _)) => return Err(status),
        };
        log.add(incident, now);
        let bytes = log.as_bytes();
        let object = self.object(SLOT);
        self.log_write = Some(revision);
        self.client
            .write(object, revision, NAME, LOG_BYTES, |offset, part| {
                part.copy_from_slice(&bytes[offset..offset + part.len()]);
            })
            .map(|_| self.log_write = None)
    }

    /// Whether a write that started at this revision is on the disk after all.
    pub fn log_landed(&mut self, before: u64) -> Result<bool, Status> {
        // A damaged log can still have a known revision. The next append repairs its contents.
        match self.client.stat(self.object(SLOT)) {
            Ok(stat) => Ok(stat.revision > before),
            Err((Status::NotFound, revision)) => Ok(revision > before),
            Err((status, _)) => Err(status),
        }
    }

    /// The log and its object revision; an empty log when nothing was ever
    /// recorded.
    pub fn load(&mut self) -> Result<(IncidentLog, u64), (Status, u64)> {
        let object = self.object(SLOT);
        let stat = match self.client.stat(object) {
            Ok(stat) => stat,
            Err((Status::NotFound, revision)) => return Ok((IncidentLog::default(), revision)),
            Err(error) => return Err(error),
        };
        let mut bytes = [0; LOG_BYTES];
        // Version 1 always has this length, so more means a later version.
        if stat.length > LOG_BYTES {
            return Err((Status::NoSys, stat.revision));
        }
        self.client
            .read(object, stat.revision, stat.length, |offset, part| {
                bytes[offset..offset + part.len()].copy_from_slice(part);
            })
            .map_err(|status| (status, stat.revision))?;
        if IncidentLog::is_newer(&bytes) {
            return Err((Status::NoSys, stat.revision));
        }
        IncidentLog::from_bytes(&bytes)
            .map(|log| (log, stat.revision))
            .ok_or((Status::Corrupt, stat.revision))
    }

    /// Drops the earlier volume versions in the system domain, which nothing
    /// reads: the settings keep their previous record in the other slot. A
    /// chunk is free only after a second commit, so all objects take part.
    pub(crate) fn make_room(&mut self) -> bool {
        // PURGE advances the log revision too. Keep it stable until the answer is known.
        self.domain == SYSTEM_DOMAIN
            && self.log_write.is_none()
            && (0..=SLOT).any(|slot| {
                let object = self.object(slot);
                let revision = self.client.stat(object).map_or(0, |stat| stat.revision);
                self.client.version_stat(object, revision, 1).is_ok()
            })
            && (0..=SLOT).all(|slot| {
                let object = self.object(slot);
                match self.client.stat(object) {
                    Ok(stat) => self.client.purge(object, stat.revision).is_ok(),
                    Err((status, _)) => status == Status::NotFound,
                }
            })
    }
}

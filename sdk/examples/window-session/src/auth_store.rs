//! The records of the sign-in at the settings service: one read or write at a time, in
//! the order in which the authentication service asked.
//!
//! "Nothing is stored" is only ever an answer of the disk. When the settings service has
//! ended, a load fails, and a save whose last part was sent has no answer any more.
use crate::auth_service::{Place, Presence, Records, StoreError, PLACE_MAX};
use nieuw_os_settings_volume_example::records::{
    parse_reply, Message, DAMAGED, DATA, DONE, FAILED, NEWER, OP_DELETE, OP_READ, OP_WRITE,
    PENDING, SIZE, TAKEN, UNCERTAIN,
};

/// The two queues between this process and the settings service.
pub trait Queue {
    /// `Ok(false)`: full. `Err`: the settings service has ended, or never was there.
    #[allow(clippy::result_unit_err)] // There is one error.
    fn send(&mut self, message: &[u8; SIZE]) -> Result<bool, ()>;
    /// A message of the settings service, whose number the kernel stamped.
    fn receive(&mut self) -> Option<[u8; SIZE]>;
}

/// One message and its answer.
#[derive(Clone, Copy)]
struct Exchange {
    id: u64,
    side: usize,
    revision: u64,
    total: usize,
    offset: usize,
    sent: bool,
}
enum Outcome {
    /// Ask again in a later turn.
    Waiting,
    /// There is no settings service.
    Gone,
    Answer {
        status: u64,
        revision: u64,
        total: usize,
    },
}

struct Save {
    now: Exchange,
    record: [u8; PLACE_MAX],
    /// The answer said that nobody knows. A read through the same queue comes after the
    /// save, so when that succeeds the save can no longer be carried out.
    settling: bool,
}

pub struct Store<Q> {
    queue: Q,
    /// The number of this link, which the kernel gave.
    epoch: u64,
    last: u64,
    save: Option<Save>,
    saved: Option<Result<(), StoreError>>,
    load: Option<Exchange>,
}

impl<Q: Queue> Store<Q> {
    pub const fn new(queue: Q, epoch: u64) -> Self {
        Self {
            queue,
            epoch,
            last: 0,
            save: None,
            saved: None,
            load: None,
        }
    }

    fn first(&mut self, side: usize, revision: u64, total: usize) -> Exchange {
        self.last += 1;
        Exchange {
            id: self.last,
            side,
            revision,
            total,
            offset: 0,
            sent: false,
        }
    }

    /// Sends `now` once and looks for its answer. `data` has the whole record of a write;
    /// the data of a read goes into `into`.
    fn exchange(
        queue: &mut Q,
        epoch: u64,
        now: &mut Exchange,
        data: Option<&[u8]>,
        into: Option<&mut [u8; PLACE_MAX]>,
    ) -> Outcome {
        let request = Message {
            op: match data {
                None => OP_READ,
                Some(_) if now.total == 0 => OP_DELETE,
                Some(_) => OP_WRITE,
            },
            id: now.id,
            epoch,
            status: 0,
            side: now.side,
            revision: now.revision,
            total: now.total,
            offset: now.offset,
            data: data.map_or(&[], |all| {
                &all[now.offset..now.total.min(now.offset + DATA)]
            }),
        };
        if !now.sent {
            match queue.send(&request.encode()) {
                Ok(sent) => now.sent = sent,
                Err(()) => return Outcome::Gone,
            }
        }
        while let Some(bytes) = queue.receive() {
            // An answer to something that is over does not fit.
            let Some(reply) = parse_reply(&bytes, &request) else {
                // A malformed answer to this read is a failure, not silence.
                // Other identities can be late answers and remain ignored.
                // Mutation and uncertain-save settlement retain their old path.
                if into.is_some()
                    && bytes[8..16] == request.id.to_le_bytes()
                    && bytes[16..24] == request.epoch.to_le_bytes()
                {
                    return Outcome::Answer {
                        status: FAILED,
                        revision: now.revision,
                        total: now.total,
                    };
                }
                continue;
            };
            if let Some(into) = into {
                into[now.offset..now.offset + reply.data.len()].copy_from_slice(reply.data);
            }
            return Outcome::Answer {
                status: reply.status,
                revision: reply.revision,
                total: reply.total,
            };
        }
        Outcome::Waiting
    }

    /// Goes on with the save. `true`: there is none under way.
    fn save_on(&mut self) -> bool {
        let Some(save) = &mut self.save else {
            return true;
        };
        let data = (!save.settling).then_some(&save.record[..]);
        let answer = Self::exchange(&mut self.queue, self.epoch, &mut save.now, data, None);
        let end = save.now.offset + DATA >= save.now.total;
        let result = match answer {
            Outcome::Waiting => return false,
            // The volume service can still carry out a save that was sent as a whole.
            Outcome::Gone if save.settling || save.now.sent && end => return false,
            Outcome::Gone => Err(StoreError::Failed),
            Outcome::Answer { status, .. } if save.settling => {
                if !matches!(status, DONE | DAMAGED) {
                    let side = save.now.side;
                    let again = self.first(side, 0, 0);
                    if let Some(save) = &mut self.save {
                        save.now = again;
                    }
                    return false;
                }
                Err(StoreError::Unknown)
            }
            Outcome::Answer { status: DONE, .. } => Ok(()),
            Outcome::Answer { status: TAKEN, .. } => {
                save.now.offset += DATA;
                save.now.sent = false;
                return false;
            }
            Outcome::Answer {
                status: UNCERTAIN, ..
            } => {
                let side = save.now.side;
                let read = self.first(side, 0, 0);
                if let Some(save) = &mut self.save {
                    (save.now, save.settling) = (read, true);
                }
                return false;
            }
            // Each part was sent once, so no refusal is of a save that was stored.
            Outcome::Answer { .. } => Err(StoreError::Failed),
        };
        self.save = None;
        self.saved = Some(result);
        true
    }
}

impl<Q: Queue> Records for Store<Q> {
    fn load(&mut self, places: &mut [Place; 2]) -> Option<Result<(), StoreError>> {
        if !self.save_on() {
            // Without a settings service nothing can be read either, now or later.
            return None;
        }
        let mut now = match self.load.take() {
            Some(now) => now,
            None => self.first(0, 0, 0),
        };
        loop {
            let place = &mut places[now.side];
            let answer = Self::exchange(
                &mut self.queue,
                self.epoch,
                &mut now,
                None,
                Some(&mut place.bytes),
            );
            let (status, revision, total) = match answer {
                Outcome::Waiting => {
                    self.load = Some(now);
                    return None;
                }
                Outcome::Gone => return Some(Err(StoreError::Failed)),
                Outcome::Answer {
                    status,
                    revision,
                    total,
                } => (status, revision, total),
            };
            if status == PENDING {
                // A new attempt starts at side zero. Neither partial bytes nor an
                // earlier side may establish absence after publication changes.
                return Some(Err(StoreError::Pending));
            }
            place.revision = revision;
            place.presence = match status {
                DAMAGED => Presence::Damaged,
                DONE if total == 0 => Presence::Absent,
                DONE if total <= now.offset + DATA => Presence::Present(total),
                DONE => {
                    now = Exchange {
                        revision,
                        total,
                        offset: now.offset + DATA,
                        sent: false,
                        ..now
                    };
                    continue;
                }
                NEWER => return Some(Err(StoreError::Newer)),
                _ => return Some(Err(StoreError::Failed)),
            };
            if now.side == 1 {
                return Some(Ok(()));
            }
            now = self.first(1, 0, 0);
        }
    }

    fn save(&mut self, place: usize, revision: u64, record: &[u8]) {
        self.saved = None;
        let mut bytes = [0; PLACE_MAX];
        // `side::pack` never makes a longer one. An empty one deletes the place.
        let length = record.len().min(PLACE_MAX);
        bytes[..length].copy_from_slice(&record[..length]);
        self.load = None;
        self.save = Some(Save {
            now: self.first(place, revision, length),
            record: bytes,
            settling: false,
        });
    }

    fn saved(&mut self) -> Option<Result<(), StoreError>> {
        self.save_on();
        self.saved.take()
    }
}

#[cfg(test)]
#[path = "auth_store_tests.rs"]
mod tests;

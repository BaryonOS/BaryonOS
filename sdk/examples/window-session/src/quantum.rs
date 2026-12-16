//! Bounded CONTROL messages for the local reference suite. The transport
//! checks the kernel sender PID, tag and zero transferred handles first.
pub const RUN: u8 = 13;
pub const RESULT: u8 = 14;
pub const AVAILABLE: u8 = 15;
pub const FAILED: u8 = 16;
pub const RETIRED: u8 = 17;
pub const TIMEOUT: u64 = 4000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Job {
    pub generation: u64,
    pub sequence: u64,
}

impl Job {
    pub fn request(self) -> [u8; 17] {
        let mut bytes = [RUN; 17];
        bytes[1..9].copy_from_slice(&self.generation.to_le_bytes());
        bytes[9..].copy_from_slice(&self.sequence.to_le_bytes());
        bytes
    }

    pub fn counts(self, bytes: &[u8]) -> Option<[u32; 2]> {
        if bytes.len() != 25 || bytes[0] != RESULT || bytes[1..17] != self.request()[1..] {
            return None;
        }
        let zero = u32::from_le_bytes(bytes[17..21].try_into().ok()?);
        let one = u32::from_le_bytes(bytes[21..25].try_into().ok()?);
        (zero.checked_add(one) == Some(4096)).then_some([zero, one])
    }
}

enum Outcome {
    Counts([u32; 2]),
    Failed,
    Retired,
}

/// Init assigns identities. The caller never gets a handle to the compositor.
/// One job may be active even if its initiating compositor has since exited.
#[derive(Default)]
pub struct Jobs {
    sequence: u64,
    advertised: u64,
    last_attempt: Option<u64>,
    queued: Option<(Job, u64)>,
    pending: Option<(Job, u64)>,
    // A shutdown may be cancelled. Keep its terminal notification until the
    // originating compositor receives it or is replaced.
    outcome: Option<(u64, Outcome)>,
}

impl Jobs {
    pub fn advertised_to(&self, generation: u64) -> bool {
        generation != 0 && self.advertised == generation
    }

    /// The caller performs one nonblocking send. A full endpoint cannot
    /// monopolize init while the registry and job deadlines need service.
    pub fn advertise(&mut self, generation: u64, now: u64, send: impl FnOnce(&[u8]) -> bool) {
        if generation == 0
            || self.advertised_to(generation)
            || self.pending()
            || self.last_attempt == Some(now)
        {
            return;
        }
        self.last_attempt = Some(now);
        if send(&[AVAILABLE]) {
            self.advertised = generation;
        }
    }

    /// Discard undelivered results. Only unfinished execution needs the
    /// fixed process pair to be torn down when its compositor disappears.
    pub fn retire_compositor(&mut self) -> bool {
        self.advertised = 0;
        self.queued = None;
        self.outcome = None;
        self.pending.take().is_some()
    }

    pub fn queue(&mut self, generation: u64, now: u64) -> Option<Job> {
        if generation == 0 || self.pending() {
            return None;
        }
        self.sequence = self.sequence.checked_add(1)?;
        let job = Job {
            generation,
            sequence: self.sequence,
        };
        self.queued = Some((job, now));
        self.last_attempt = None;
        Some(job)
    }

    /// Only EAGAIN guarantees no publication. Leave init free to drain
    /// the registry between attempts and charge the wait to the job.
    /// Returns true when the kernel has already retired the fixed pair
    /// (closed or revoked endpoint): init must stop dispatching.
    pub fn dispatch(
        &mut self,
        now: u64,
        send: impl FnOnce(&[u8]) -> Result<(), nieuw_os_sdk_runtime::Error>,
    ) -> bool {
        use nieuw_os_sdk_runtime::Error::Kernel;
        let Some((job, start)) = self.queued else {
            return false;
        };
        if now.wrapping_sub(start) >= 200 {
            self.fail(job.generation);
            return false;
        }
        if self.last_attempt == Some(now) {
            return false;
        }
        self.last_attempt = Some(now);
        match send(&job.request()) {
            Ok(()) => self.pending = self.queued.take(),
            Err(error) if error.is_again() => {}
            // Closed (-9) or Revoked (-10): the pair is gone, not busy.
            Err(Kernel(-9 | -10)) => {
                self.queued = None;
                self.advertised = 0;
                self.outcome = Some((job.generation, Outcome::Retired));
                return true;
            }
            Err(_) => self.fail(job.generation),
        }
        false
    }

    pub fn pending(&self) -> bool {
        self.queued.is_some() || self.pending.is_some() || self.outcome.is_some()
    }

    pub fn fail(&mut self, generation: u64) {
        self.queued = None;
        self.pending = None;
        self.outcome = Some((generation, Outcome::Failed));
    }

    pub fn deliver(&mut self, generation: u64, active: bool, send: impl FnOnce(&[u8]) -> bool) {
        let Some((owner, ref outcome)) = self.outcome else {
            return;
        };
        if generation != owner {
            self.outcome = None;
            return;
        }
        if !active {
            return;
        }
        let sent = match outcome {
            Outcome::Counts([zero, one]) => {
                let mut result = [RESULT; 9];
                result[1..5].copy_from_slice(&zero.to_le_bytes());
                result[5..].copy_from_slice(&one.to_le_bytes());
                send(&result)
            }
            Outcome::Failed => send(&[FAILED]),
            Outcome::Retired => send(&[RETIRED]),
        };
        if sent {
            self.outcome = None;
        }
    }

    pub fn expire(&mut self, now: u64) -> Option<u64> {
        let (job, start) = self.pending?;
        if now.wrapping_sub(start) < TIMEOUT {
            return None;
        }
        self.pending = None;
        self.advertised = 0;
        self.outcome = Some((job.generation, Outcome::Retired));
        Some(job.generation)
    }

    pub fn finish(&mut self, payload: &[u8], current: u64) -> Option<[u32; 2]> {
        let (job, _) = self.pending?;
        let counts = job.counts(payload)?;
        // Preserve the initiating owner until deliver reconciles retirement.
        // Never relabel a valid reply with the replacement's generation.
        self.outcome = Some((job.generation, Outcome::Counts(counts)));
        self.pending = None;
        (job.generation == current).then_some(counts)
    }
}

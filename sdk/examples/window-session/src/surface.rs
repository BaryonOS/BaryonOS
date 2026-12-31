//! Idle accounting for SUR1 with the window compositor's private backing.
use nieuw_os_graphics::cursor::Role;
use nieuw_os_surface_protocol::{Action, CommitReady, Error, Geometry, Receiver, Rectangle, Reply};

pub struct TrackedReceiver {
    inner: Receiver,
    staged: bool,
    frame_started: bool,
    /// The app's requested cursor role (ADR-CURSOR-APP-ROLE-20261217).
    cursor: Role,
}
impl TrackedReceiver {
    pub fn new(peer: u64, geometry: Geometry, timeout: u64) -> Result<Self, Error> {
        // Accepts SUR1 version 2 per epoch; version-1 peers are unchanged.
        let mut inner = Receiver::new_retained_batched(peer, geometry, timeout)?;
        inner.enable_cursor();
        Ok(Self {
            inner,
            staged: false,
            frame_started: false,
            cursor: Role::Default,
        })
    }
    pub fn enable_documents(&mut self) {
        self.inner.enable_documents();
    }
    pub fn has_pending(&self) -> bool {
        // A closed receiver (a version-2 epoch retires itself) never progresses.
        !self.inner.is_closed()
            && (self.staged || (self.frame_started && self.inner.completed_frame().is_none()))
    }
    pub fn frame(&self) -> u64 {
        self.inner.frame()
    }
    pub fn completed_frame(&self) -> Option<u64> {
        self.inner.completed_frame()
    }
    pub fn retained_base(&self) -> Option<u64> {
        self.inner.retained_base()
    }
    pub fn expire(&mut self, now: u64) -> Result<Option<Reply>, Error> {
        let reply = self.inner.expire(now)?;
        if reply.is_some() {
            self.staged = false;
            // Abandoned work is no longer runnable, but is not a completed frame.
            self.frame_started = false;
        }
        Ok(reply)
    }
    pub fn accept(&mut self, sender: u64, now: u64, bytes: &[u8]) -> Result<Action, Error> {
        let result = self.inner.accept(sender, now, bytes);
        if matches!(result, Ok(Action::Staged)) {
            self.staged = true;
            self.frame_started = true;
        }
        if let Ok(Action::Cursor(code, _)) = result {
            // `hidden` is stored as asked; the scene draws it only when the
            // keep-pointer-visible setting is off (ADR item 8).
            self.cursor = Role::from_wire(code);
        }
        if matches!(result, Ok(Action::Retain(_))) {
            // Retain starts/advances a frame without creating pixel staging.
            // Partial coverage must still keep the compositor runnable.
            self.frame_started = true;
        }
        // Neither a malformed fragment nor an uncommitted token is evidence
        // that staging has been cleared. Conservatively keep the old yield.
        result
    }
    pub fn commit_with<E>(
        &mut self,
        token: CommitReady,
        now: u64,
        blit: impl FnOnce(Rectangle, &[u8]) -> Result<(), E>,
    ) -> Result<Reply, Error> {
        let result = self.inner.commit_with(token, now, blit);
        if let Ok(reply) = &result {
            // Both positive and negative replies are produced after SUR1's
            // own clear. Only a successful partial frame still needs work.
            self.staged = false;
            if reply.status().is_err() {
                self.frame_started = false;
            }
        }
        result
    }
    /// `commit_with` for SUR1 version 2. `Ok(None)` is a deferred batch tile:
    /// it was blitted and gets no reply, and its frame stays started.
    pub fn commit_batched<E>(
        &mut self,
        token: CommitReady,
        now: u64,
        blit: impl FnOnce(Rectangle, &[u8]) -> Result<(), E>,
    ) -> Result<Option<Reply>, Error> {
        let result = self.inner.commit_batched(token, now, blit);
        if let Ok(reply) = &result {
            self.staged = false;
            if reply.as_ref().is_some_and(|reply| reply.status().is_err()) {
                self.frame_started = false;
            }
        }
        result
    }
    pub fn reject(&mut self, sender: u64, bytes: &[u8], error: Error) -> Option<Reply> {
        let result = self.inner.reject(sender, bytes, error);
        if result.is_some() {
            self.staged = false;
            self.frame_started = false;
        }
        result
    }
    /// The stored role, `Default` once the receiver is closed or retired.
    pub fn cursor(&self) -> Role {
        if self.inner.is_closed() {
            Role::Default
        } else {
            self.cursor
        }
    }
    pub fn retire(&mut self) {
        self.inner.retire();
        self.cursor = Role::Default;
        self.staged = false;
        self.frame_started = false;
    }
}

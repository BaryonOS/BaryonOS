//! L01 sealed-artifact state machine (ADR-L01-ARTIFACT-MAP-20261127; design
//! `docs/implementation/LOCAL-AI-L01-MODEL-MAPPING.md` section 4).
//!
//! `Empty → Filling → Sealed → Verified → Released`, with the failure path
//! `Sealed → Rejected → Released`. Nothing links before `Verified`: the ring-3
//! verifier reads the sealed bytes through a bounded kernel copy-out and never
//! maps the artifact. In `Filling` the single filler writes through a bounded,
//! kernel-held fill counter that is separate from the verifier's read cursor
//! (implementation addendum of 2026-12-03, ring-3 fill path). Rights checks
//! (`ARTIFACT_MAP`, `ARTIFACT_VERIFY`, `ARTIFACT_FILL`) stay in
//! `capability-core`; this type holds only state, binding and counters and
//! never touches memory.
use crate::{Error, Frames, ARTIFACT_QUOTA, PAGE};

/// Upper bound on the bytes one `artifact_read` or `artifact_write` call may
/// copy (contract §3: no unbounded work in a syscall).
pub const READ_CHUNK: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Empty,
    Filling,
    Sealed,
    Verified,
    Rejected,
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactError {
    /// The request is illegal in the current state.
    State,
    /// The caller's binding (identity, generation, length) is not this artifact.
    Stale,
    /// The verifier has not read every byte of this generation yet.
    Incomplete,
    /// The reported digest differs; the artifact is now `Rejected`.
    Mismatch,
    /// Links remain, or the link counter would overflow.
    Busy,
    /// The caller's copy into user memory failed; no progress was recorded.
    Fault,
    /// A write length is 0, above [`READ_CHUNK`] or ends past the artifact
    /// length; nothing was copied.
    Invalid,
    /// A manifest names one principal more than once: no principal holds
    /// two of `ARTIFACT_MAP`, `ARTIFACT_VERIFY` and `ARTIFACT_FILL` (B F2/C-R3c).
    Exclusive,
    Frames(Error),
}

/// The one artifact right a manifest entry gives its principal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Map,
    Verify,
    Fill,
}

/// Manifest-load check (B C-R3c): refuse a manifest that names any principal
/// in more than one `(principal, role)` entry, so no principal is ever given
/// two of MAP, VERIFY and FILL. A repeated identical entry is refused too:
/// each principal holds at most one artifact grant per generation.
pub fn check_manifest(entries: &[(u64, Role)]) -> Result<(), ArtifactError> {
    for (i, (principal, _)) in entries.iter().enumerate() {
        if entries[i + 1..].iter().any(|(other, _)| other == principal) {
            return Err(ArtifactError::Exclusive);
        }
    }
    Ok(())
}

/// L01 R7 (design section 4.7, D2): refuse a manifest in which a `Map` or
/// `Verify` principal also holds a network client slot. `networked` lists the
/// principals that do. The consumer and the verifier stay offline; only a
/// `Fill` principal (the downloader) may hold a network slot. It reuses
/// `Exclusive`: network egress is one more authority that MAP and VERIFY
/// never share. Callers run [`check_manifest`] as well.
pub fn check_offline(entries: &[(u64, Role)], networked: &[u64]) -> Result<(), ArtifactError> {
    if entries
        .iter()
        .any(|(principal, role)| *role != Role::Fill && networked.contains(principal))
    {
        return Err(ArtifactError::Exclusive);
    }
    Ok(())
}

/// What a verdict, a read or a link is bound to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub id: u16,
    pub generation: u32,
    pub length: u64,
}

/// Deliberately neither `Clone` nor `Copy`: a duplicate would carry its own
/// link counter and could be released while the original still has links.
/// Only [`Registry::create`] constructs one, so a caller holding
/// `artifact_mut` cannot swap in a fresh object for the same binding:
///
/// ```compile_fail
/// use kernel_core::artifact::{Artifact, Binding};
/// let binding = Binding { id: 1, generation: 1, length: 4096 };
/// let _ = Artifact::new(binding, [0; 32]);
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct Artifact {
    pub(crate) binding: Binding,
    /// Pinned public reference digest from the manifest descriptor.
    reference: [u8; 32],
    state: State,
    /// Verifier read position; stays 0 until `Sealed` (B F4).
    cursor: u64,
    /// Bytes written in `Filling`; never shared with `cursor` (K, B F4), so
    /// a complete fill can never stand in for a complete verifier read.
    filled: u64,
    links: u16,
}

impl Artifact {
    /// A new, empty artifact. The length must be nonzero and fit [`ARTIFACT_QUOTA`].
    pub(crate) fn new(binding: Binding, reference: [u8; 32]) -> Result<Self, ArtifactError> {
        if binding.id == 0
            || binding.length == 0
            || binding.length.div_ceil(PAGE) > ARTIFACT_QUOTA as u64
        {
            return Err(ArtifactError::Frames(Error::Range));
        }
        Ok(Self {
            binding,
            reference,
            state: State::Empty,
            cursor: 0,
            filled: 0,
            links: 0,
        })
    }
    pub const fn binding(&self) -> Binding {
        self.binding
    }
    pub const fn state(&self) -> State {
        self.state
    }
    pub const fn links(&self) -> u16 {
        self.links
    }
    pub const fn cursor(&self) -> u64 {
        self.cursor
    }
    pub const fn filled(&self) -> u64 {
        self.filled
    }
    /// Frames the artifact occupies; bytes after `length` in the last page are zero.
    pub const fn pages(&self) -> usize {
        self.binding.length.div_ceil(PAGE) as usize
    }

    fn expect(&self, binding: Binding, state: State) -> Result<(), ArtifactError> {
        // The binding is checked first, so a stale caller learns nothing about state.
        if binding != self.binding {
            return Err(ArtifactError::Stale);
        }
        if self.state != state {
            return Err(ArtifactError::State);
        }
        Ok(())
    }

    /// `Empty → Filling`, after the kernel reserved [`Artifact::pages`] frames.
    pub fn begin_fill(&mut self) -> Result<(), ArtifactError> {
        if self.state != State::Empty {
            return Err(ArtifactError::State);
        }
        self.state = State::Filling;
        Ok(())
    }

    /// Bounded sequential fill (`artifact_write`, `0xA4`): `copy` receives
    /// `(offset, len)` at the kernel-held fill counter and must copy exactly
    /// those bytes from the filler's private buffer into the reserved frames;
    /// the counter advances only when it succeeds. There is no caller offset.
    /// Only in `Filling` and only for this exact binding. `len` must be
    /// `1..=READ_CHUNK` and end within the length, else `Invalid` with nothing
    /// copied: no clamping and no partial write (B F3/F5, K).
    pub fn write<E>(
        &mut self,
        binding: Binding,
        len: u64,
        copy: impl FnOnce(u64, u64) -> Result<(), E>,
    ) -> Result<u64, ArtifactError> {
        self.expect(binding, State::Filling)?;
        if len == 0 || len > READ_CHUNK {
            return Err(ArtifactError::Invalid);
        }
        let end = self
            .filled
            .checked_add(len)
            .filter(|&end| end <= self.binding.length)
            .ok_or(ArtifactError::Invalid)?;
        copy(self.filled, len).map_err(|_| ArtifactError::Fault)?;
        self.filled = end;
        Ok(len)
    }

    /// `Filling → Sealed` (`artifact_seal`, `0xA5`; never automatic): every
    /// frame of this artifact loses its writable alias for good. Refused,
    /// with nothing changed, with `Incomplete` until every byte was written,
    /// and while a writable alias exists or when the frame count is not
    /// exactly [`Artifact::pages`].
    pub fn seal<const N: usize>(&mut self, frames: &mut Frames<N>) -> Result<(), ArtifactError> {
        if self.state != State::Filling {
            return Err(ArtifactError::State);
        }
        if self.filled != self.binding.length {
            return Err(ArtifactError::Incomplete);
        }
        frames
            .seal_artifact(self.binding.id, self.binding.generation, self.pages())
            .map_err(ArtifactError::Frames)?;
        self.state = State::Sealed;
        Ok(())
    }

    /// Bounded sequential copy-out for the verifier (`artifact_read`). `copy`
    /// receives `(offset, len)` with `len <= min(max, READ_CHUNK)` and must copy
    /// those sealed bytes into the caller's private buffer; the cursor advances
    /// only when it succeeds. Returns the bytes copied, 0 at the end.
    pub fn read<E>(
        &mut self,
        binding: Binding,
        max: u64,
        copy: impl FnOnce(u64, u64) -> Result<(), E>,
    ) -> Result<u64, ArtifactError> {
        self.expect(binding, State::Sealed)?;
        let len = (self.binding.length - self.cursor).min(max).min(READ_CHUNK);
        if len == 0 {
            return Ok(0);
        }
        copy(self.cursor, len).map_err(|_| ArtifactError::Fault)?;
        self.cursor += len;
        Ok(len)
    }

    /// The verifier's verdict (`artifact_verify`): `Sealed → Verified` only for
    /// this exact binding, after a complete read, and on an exact digest match;
    /// any mismatch fails closed to `Rejected`. The reference digest is public,
    /// so a plain comparison leaks nothing.
    ///
    /// The digest is trusted only because the caller holds the exclusive,
    /// manifest-only `ARTIFACT_VERIFY` right: the verifier is part of the
    /// trusted base for integrity (ADR Q1). The cursor never rewinds; a verifier
    /// that dies mid-read means release and refill.
    pub fn verify(&mut self, binding: Binding, digest: &[u8; 32]) -> Result<(), ArtifactError> {
        self.expect(binding, State::Sealed)?;
        if self.cursor != self.binding.length {
            return Err(ArtifactError::Incomplete);
        }
        if *digest != self.reference {
            self.state = State::Rejected;
            return Err(ArtifactError::Mismatch);
        }
        self.state = State::Verified;
        Ok(())
    }

    /// Record one `ARTIFACT_MAP` link; only a `Verified` artifact links.
    /// Returns the exact length the kernel reports to the caller.
    pub fn link(&mut self, binding: Binding) -> Result<u64, ArtifactError> {
        self.expect(binding, State::Verified)?;
        self.links = self.links.checked_add(1).ok_or(ArtifactError::Busy)?;
        Ok(self.binding.length)
    }

    pub fn unlink(&mut self, binding: Binding) -> Result<(), ArtifactError> {
        self.expect(binding, State::Verified)?;
        self.links = self.links.checked_sub(1).ok_or(ArtifactError::State)?;
        Ok(())
    }

    /// Any state with zero links `→ Released`. The kernel then frees every
    /// frame through [`Frames::free`], which zeroes it before reuse; an id may
    /// be reused for a new artifact only after all its frames are free (S1b).
    pub fn release(&mut self) -> Result<(), ArtifactError> {
        if self.state == State::Released {
            return Err(ArtifactError::State);
        }
        if self.links != 0 {
            return Err(ArtifactError::Busy);
        }
        self.state = State::Released;
        Ok(())
    }
}

/// The single live artifact of one id, with its rights bindings (S1
/// activation, K condition: one live object per `(id, generation)`, no
/// generation reuse while stale references survive).
///
/// Generations start at 1, increase by one per `create` and never wrap: after
/// `u32::MAX` the id is permanently exhausted. A *grant* is a kernel-recorded
/// rights handle (`ARTIFACT_MAP`, `ARTIFACT_VERIFY` or `ARTIFACT_FILL`) bound to the current
/// generation; the kernel drops it when the handle is closed or its process
/// exits. The single `ARTIFACT_FILL` grant is recorded with its manifest
/// principal, which never gets a MAP or VERIFY grant within that generation,
/// also when it runs again under a new PID (K C1, B C-R3c). A new generation is refused while any grant of the previous one
/// survives or while the previous object is not retired, so a stale handle
/// can never name a newer artifact.
#[derive(Debug, PartialEq, Eq)]
pub struct Registry {
    id: u16,
    /// Generation of the live or last retired object; 0 before the first `create`.
    generation: u32,
    pub(crate) live: Option<Artifact>,
    grants: u16,
    /// Manifest principal of the live generation's single `ARTIFACT_FILL`
    /// grant; never cleared before the next `create` (B F3/F7: no second
    /// filler and no resumed partial fill; K C1: that principal never maps or
    /// verifies it). Keyed on the principal, not the PID, so a restart under
    /// a new PID changes nothing (B C-R3c).
    filler: Option<u64>,
}

impl Registry {
    pub const fn new(id: u16) -> Result<Self, ArtifactError> {
        if id == 0 {
            return Err(ArtifactError::Frames(Error::Range));
        }
        Ok(Self {
            id,
            generation: 0,
            live: None,
            grants: 0,
            filler: None,
        })
    }
    pub const fn generation(&self) -> u32 {
        self.generation
    }
    pub const fn grants(&self) -> u16 {
        self.grants
    }
    pub fn artifact(&self) -> Option<&Artifact> {
        self.live.as_ref()
    }
    pub fn artifact_mut(&mut self) -> Option<&mut Artifact> {
        self.live.as_mut()
    }

    /// Start the next generation as an `Empty` artifact. Refused with
    /// nothing changed: `Busy` while an object exists (retire it first),
    /// `Stale` while a grant of the previous generation survives, and
    /// `Frames(Exhausted)` once every generation was used.
    pub fn create(&mut self, length: u64, reference: [u8; 32]) -> Result<Binding, ArtifactError> {
        if self.live.is_some() {
            return Err(ArtifactError::Busy);
        }
        if self.grants != 0 {
            return Err(ArtifactError::Stale);
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(ArtifactError::Frames(Error::Exhausted))?;
        let binding = Binding {
            id: self.id,
            generation,
            length,
        };
        let artifact = Artifact::new(binding, reference)?;
        self.generation = generation;
        self.live = Some(artifact);
        self.filler = None;
        Ok(binding)
    }

    /// Bind one MAP or VERIFY grant of manifest `principal` to the live
    /// generation. Refused for a missing, `Rejected` or `Released` object,
    /// for the principal that held this generation's FILL grant (also after
    /// it was dropped or under a new PID, K C1) and on counter overflow.
    pub fn grant(&mut self, principal: u64) -> Result<Binding, ArtifactError> {
        let artifact = self.live.as_ref().ok_or(ArtifactError::State)?;
        if self.filler == Some(principal)
            || matches!(artifact.state(), State::Rejected | State::Released)
        {
            return Err(ArtifactError::State);
        }
        let binding = artifact.binding();
        self.grants = self.grants.checked_add(1).ok_or(ArtifactError::Busy)?;
        Ok(binding)
    }

    /// Bind the single `ARTIFACT_FILL` grant of the live generation, only
    /// while it is `Empty` or `Filling` and at most once per generation, also
    /// after that grant was dropped. It counts in `grants` like any grant, so
    /// a surviving filler also blocks the next generation (B F1/F3/F7).
    pub fn grant_fill(&mut self, principal: u64) -> Result<Binding, ArtifactError> {
        let artifact = self.live.as_ref().ok_or(ArtifactError::State)?;
        if self.filler.is_some() || !matches!(artifact.state(), State::Empty | State::Filling) {
            return Err(ArtifactError::State);
        }
        let binding = artifact.binding();
        self.grants = self.grants.checked_add(1).ok_or(ArtifactError::Busy)?;
        self.filler = Some(principal);
        Ok(binding)
    }

    /// Drop one grant of `binding`, which must name this id's current or last
    /// retired generation; a drop without a grant is refused, never wrapped.
    pub fn drop_grant(&mut self, binding: Binding) -> Result<(), ArtifactError> {
        if binding.id != self.id || binding.generation != self.generation {
            return Err(ArtifactError::Stale);
        }
        self.grants = self.grants.checked_sub(1).ok_or(ArtifactError::State)?;
        Ok(())
    }

    /// Forget a `Released` object once none of its frames remains owned by
    /// it (the kernel freed and zeroed them all). Grants may outlive it; they
    /// stay stale and block the next `create` until dropped.
    pub fn retire<const N: usize>(&mut self, frames: &Frames<N>) -> Result<(), ArtifactError> {
        let artifact = self.live.as_ref().ok_or(ArtifactError::State)?;
        if artifact.state() != State::Released {
            return Err(ArtifactError::State);
        }
        if frames.artifact_frames(self.id, self.generation) != 0 {
            return Err(ArtifactError::Busy);
        }
        self.live = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{Alias, Kind, Owner, Range, USER_QUOTA};
    use std::{boxed::Box, vec, vec::Vec};

    // Compile-time: the lifecycle value has one owner. This line is ambiguous,
    // so a build error, as soon as `Artifact` is `Clone` (and so also `Copy`).
    trait NotClone<A> {
        fn ok() {}
    }
    impl<T> NotClone<()> for T {}
    impl<T: Clone> NotClone<u8> for T {}
    const _: fn() = || <Artifact as NotClone<_>>::ok();

    const N: usize = 8192;
    const ID: u16 = 7;
    const PID: u64 = 11;
    const REF: [u8; 32] = [0x5a; 32];
    const BIND: Binding = Binding {
        id: ID,
        generation: 3,
        length: 5 * PAGE + 123,
    };

    fn pool() -> Box<Frames<N>> {
        let mut f = Box::new(Frames::<N>::new());
        f.admit(Range::pages(PAGE, N as u64 - 1).unwrap(), 7, 0x0f, &[]);
        f
    }
    fn owner(sealed: bool) -> Owner {
        Owner::Artifact {
            id: ID,
            generation: BIND.generation,
            sealed,
        }
    }
    /// A reserved artifact in `Filling`, with no fill alias recorded.
    fn filled(f: &mut Frames<N>) -> (Artifact, Vec<u64>) {
        let mut a = Artifact::new(BIND, REF).unwrap();
        let mut pages = vec![0; a.pages()];
        f.allocate_many(owner(false), &mut pages, |_| {}).unwrap();
        a.begin_fill().unwrap();
        fill_all(&mut a);
        (a, pages)
    }
    /// Write every byte through the bounded fill path, as the filler does.
    fn fill_all(a: &mut Artifact) {
        let b = a.binding();
        while a.filled() < b.length {
            let len = READ_CHUNK.min(b.length - a.filled());
            a.write(b, len, |_, _| Ok::<(), ()>(())).unwrap();
        }
    }
    fn read_all(a: &mut Artifact) -> u64 {
        let mut total = 0;
        loop {
            let n = a.read(BIND, u64::MAX, |_, _| Ok::<(), ()>(())).unwrap();
            if n == 0 {
                return total;
            }
            total += n;
        }
    }

    // Design test 1: a user alias of an artifact frame is RO/NX only, and
    // only once sealed; no alias of an artifact frame is ever executable.
    #[test]
    fn user_alias_is_read_only_no_execute_and_only_after_seal() {
        let mut f = pool();
        let (mut a, pages) = filled(&mut f);
        let pa = pages[0];
        assert_eq!(f.map(pa, false, false, true), Err(Error::Permission));
        assert_eq!(f.map(pa, false, true, false), Err(Error::Permission));
        a.seal(&mut f).unwrap();
        assert_eq!(f.map(pa, true, false, true), Err(Error::Permission));
        assert_eq!(f.map(pa, false, true, true), Err(Error::Permission));
        assert_eq!(f.map(pa, false, true, false), Err(Error::Permission));
        f.map(pa, false, false, true).unwrap();
        assert_eq!(
            f.alias(pa).unwrap(),
            Alias {
                writable: 0,
                executable: 0,
                total: 1
            }
        );
        // A private user frame is still mapped as before.
        let user = f.allocate(Owner::User(1, Kind::Data), |_| {}).unwrap();
        f.map(user, true, false, true).unwrap();
    }

    // Design test 2: seal is refused while a writable alias exists, with no
    // owner changed; after sealing no writable alias can be recorded.
    #[test]
    fn seal_requires_no_writable_alias_and_blocks_later_writes() {
        let mut f = pool();
        let (mut a, pages) = filled(&mut f);
        f.map(pages[2], true, false, false).unwrap();
        assert_eq!(a.seal(&mut f), Err(ArtifactError::Frames(Error::Mapped)));
        assert_eq!(a.state(), State::Filling);
        assert!(pages.iter().all(|&pa| f.owner(pa) == Ok(owner(false))));
        f.unmap(pages[2], true, false).unwrap();
        a.seal(&mut f).unwrap();
        assert!(pages.iter().all(|&pa| f.owner(pa) == Ok(owner(true))));
        for &pa in &pages {
            assert_eq!(f.map(pa, true, false, false), Err(Error::Permission));
        }
        // A sealed artifact never gains a fresh, writable-aliasable frame.
        let free = f.availability();
        assert_eq!(f.allocate(owner(false), |_| {}), Err(Error::Owner));
        let mut more = [0u64; 2];
        assert_eq!(
            f.allocate_many(owner(false), &mut more, |_| {}),
            Err(Error::Owner)
        );
        assert_eq!(f.availability(), free);
        // Read-only kernel scratch reads stay possible.
        f.map(pages[0], false, false, false).unwrap();
        assert_eq!(a.seal(&mut f), Err(ArtifactError::State));
    }

    #[test]
    fn seal_requires_exactly_the_reserved_page_count() {
        let mut f = pool();
        let mut a = Artifact::new(BIND, REF).unwrap();
        let mut short = vec![0; a.pages() - 1];
        f.allocate_many(owner(false), &mut short, |_| {}).unwrap();
        a.begin_fill().unwrap();
        fill_all(&mut a);
        assert_eq!(a.seal(&mut f), Err(ArtifactError::Frames(Error::Range)));
        assert!(short.iter().all(|&pa| f.owner(pa) == Ok(owner(false))));
    }

    #[test]
    fn stale_generation_cannot_seal_reused_frames() {
        let mut f = pool();
        let old_binding = Binding {
            generation: BIND.generation - 1,
            ..BIND
        };
        let mut stale = Artifact::new(old_binding, REF).unwrap();
        let old_owner = Owner::Artifact {
            id: ID,
            generation: old_binding.generation,
            sealed: false,
        };
        let mut old_pages = vec![0; stale.pages()];
        f.allocate_many(old_owner, &mut old_pages, |_| {}).unwrap();
        stale.begin_fill().unwrap();
        fill_all(&mut stale);
        let mut premature = [0; 1];
        assert_eq!(
            f.allocate_many(owner(false), &mut premature, |_| {}),
            Err(Error::Owner)
        );
        for pa in old_pages {
            f.free(pa, old_owner, |_| {}).unwrap();
        }

        let (current, current_pages) = filled(&mut f);
        assert_eq!(current.state(), State::Filling);
        assert_eq!(stale.seal(&mut f), Err(ArtifactError::Frames(Error::Range)));
        assert_eq!(stale.state(), State::Filling);
        assert_eq!(current.state(), State::Filling);
        assert!(current_pages
            .iter()
            .all(|&pa| f.owner(pa) == Ok(owner(false))));
    }

    // Design test 3: nothing links before Verified; Verified needs a complete
    // read and an exact digest; a one-bit difference fails closed to Rejected.
    #[test]
    fn links_only_from_verified_and_mismatch_rejects() {
        let mut f = pool();
        let mut empty = Artifact::new(BIND, REF).unwrap();
        assert_eq!(empty.link(BIND), Err(ArtifactError::State));
        let (mut a, _) = filled(&mut f);
        assert_eq!(a.link(BIND), Err(ArtifactError::State));
        assert_eq!(a.verify(BIND, &REF), Err(ArtifactError::State));
        a.seal(&mut f).unwrap();
        assert_eq!(a.link(BIND), Err(ArtifactError::State));
        assert_eq!(a.verify(BIND, &REF), Err(ArtifactError::Incomplete));
        assert_eq!(read_all(&mut a), BIND.length);
        let mut wrong = REF;
        wrong[31] ^= 1;
        // The failure path runs on its own, identically prepared artifact.
        let mut g = pool();
        let (mut rejected, _) = filled(&mut g);
        rejected.seal(&mut g).unwrap();
        assert_eq!(rejected.link(BIND), Err(ArtifactError::State));
        assert_eq!(read_all(&mut rejected), BIND.length);
        assert_eq!(rejected.verify(BIND, &wrong), Err(ArtifactError::Mismatch));
        assert_eq!(rejected.state(), State::Rejected);
        assert_eq!(rejected.link(BIND), Err(ArtifactError::State));
        assert_eq!(rejected.verify(BIND, &REF), Err(ArtifactError::State));
        // A verdict for another identity, generation or length changes nothing.
        for stale in [
            Binding { id: ID + 1, ..BIND },
            Binding {
                generation: BIND.generation + 1,
                ..BIND
            },
            Binding {
                length: BIND.length - 1,
                ..BIND
            },
        ] {
            assert_eq!(a.verify(stale, &REF), Err(ArtifactError::Stale));
            assert_eq!(a.link(stale), Err(ArtifactError::Stale));
            assert_eq!(a.state(), State::Sealed);
        }
        a.verify(BIND, &REF).unwrap();
        assert_eq!(a.link(BIND), Ok(BIND.length));
        empty.release().unwrap();
        assert_eq!(empty.link(BIND), Err(ArtifactError::State));
    }

    #[test]
    fn read_is_bounded_sequential_and_advances_only_on_success() {
        let big = Binding {
            length: READ_CHUNK * 2 + 9,
            ..BIND
        };
        let mut f = pool();
        let mut a = Artifact::new(big, REF).unwrap();
        let mut pages = vec![0; a.pages()];
        f.allocate_many(owner(false), &mut pages, |_| {}).unwrap();
        let ok = |_: u64, _: u64| Ok::<(), ()>(());
        assert_eq!(a.read(big, 1, ok), Err(ArtifactError::State));
        a.begin_fill().unwrap();
        fill_all(&mut a);
        a.seal(&mut f).unwrap();
        assert_eq!(a.read(BIND, 1, ok), Err(ArtifactError::Stale));
        assert_eq!(
            a.read(big, u64::MAX, |_, _| Err(())),
            Err(ArtifactError::Fault)
        );
        assert_eq!(a.cursor(), 0);
        let mut seen = Vec::new();
        for _ in 0..3 {
            a.read(big, u64::MAX, |o, l| {
                seen.push((o, l));
                Ok::<(), ()>(())
            })
            .unwrap();
        }
        assert_eq!(
            seen,
            [
                (0, READ_CHUNK),
                (READ_CHUNK, READ_CHUNK),
                (2 * READ_CHUNK, 9)
            ]
        );
        assert_eq!(a.read(big, 100, ok), Ok(0));
        assert_eq!(a.verify(big, &REF), Ok(()));
    }

    #[test]
    fn read_honours_a_smaller_caller_buffer() {
        let mut f = pool();
        let (mut a, _) = filled(&mut f);
        a.seal(&mut f).unwrap();
        assert_eq!(a.read(BIND, 10, |_, _| Ok::<(), ()>(())), Ok(10));
        assert_eq!(a.cursor(), 10);
        assert_eq!(a.verify(BIND, &REF), Err(ArtifactError::Incomplete));
    }

    // Design test 4: reservation beyond the budget fails with no owner change;
    // artifact frames never count toward USER_QUOTA.
    #[test]
    fn artifact_budget_is_separate_from_user_quota() {
        let mut f = pool();
        let before = f.availability();
        let mut over = vec![0; ARTIFACT_QUOTA + 1];
        assert_eq!(
            f.allocate_many(owner(false), &mut over, |_| panic!("zeroed on failure")),
            Err(Error::Quota)
        );
        assert_eq!(f.availability(), before);
        let mut full = vec![0; ARTIFACT_QUOTA];
        f.allocate_many(owner(false), &mut full, |_| {}).unwrap();
        assert_eq!(
            f.allocate(owner(false), |_| panic!("zeroed on failure")),
            Err(Error::Quota)
        );
        // The budget is global: another artifact id gets no second budget.
        assert_eq!(
            f.allocate(
                Owner::Artifact {
                    id: ID + 1,
                    generation: BIND.generation,
                    sealed: false
                },
                |_| {}
            ),
            Err(Error::Quota)
        );
        // Id 0 and pre-sealed owners are refused.
        assert_eq!(
            f.allocate(
                Owner::Artifact {
                    id: 0,
                    generation: BIND.generation,
                    sealed: false
                },
                |_| {}
            ),
            Err(Error::Owner)
        );
        assert_eq!(f.allocate(owner(true), |_| {}), Err(Error::Owner));
        // The process quota is untouched by the artifact frames.
        let mut private = vec![0; USER_QUOTA];
        f.allocate_many(Owner::User(1, Kind::Data), &mut private, |_| {})
            .unwrap();
        assert_eq!(
            f.allocate(Owner::User(1, Kind::Data), |_| {}),
            Err(Error::Quota)
        );
        assert!(Artifact::new(
            Binding {
                length: ARTIFACT_QUOTA as u64 * PAGE + 1,
                ..BIND
            },
            REF
        )
        .is_err());
        assert!(Artifact::new(Binding { length: 0, ..BIND }, REF).is_err());
        assert!(Artifact::new(Binding { id: 0, ..BIND }, REF).is_err());
    }

    // Design test 5 (host part): release needs zero links, and every frame is
    // handed to the zeroing callback before it becomes free. Real zeroing of
    // physical memory is native evidence (design test 13), not claimed here.
    #[test]
    fn release_needs_zero_links_and_frees_through_zeroing() {
        let mut f = pool();
        let before = f.availability();
        let (mut a, pages) = filled(&mut f);
        a.seal(&mut f).unwrap();
        read_all(&mut a);
        a.verify(BIND, &REF).unwrap();
        a.link(BIND).unwrap();
        a.link(BIND).unwrap();
        assert_eq!(a.release(), Err(ArtifactError::Busy));
        a.unlink(BIND).unwrap();
        assert_eq!(a.release(), Err(ArtifactError::Busy));
        a.unlink(BIND).unwrap();
        assert_eq!(a.unlink(BIND), Err(ArtifactError::State));
        // A frame with a live alias cannot be freed.
        f.map(pages[0], false, false, true).unwrap();
        assert_eq!(f.free(pages[0], owner(true), |_| {}), Err(Error::Mapped));
        f.unmap(pages[0], false, false).unwrap();
        a.release().unwrap();
        assert_eq!(a.release(), Err(ArtifactError::State));
        let mut zeroed = Vec::new();
        for &pa in &pages {
            f.free(pa, owner(true), |z| zeroed.push(z)).unwrap();
        }
        assert_eq!(zeroed, pages);
        assert_eq!(f.availability(), before);
    }

    const LEN: u64 = 3 * PAGE + 9;

    /// Reserve, fill and seal the live object of `r` in `f`.
    fn sealed_in(r: &mut Registry, f: &mut Frames<N>) -> (Binding, Vec<u64>) {
        let b = r.artifact().unwrap().binding();
        let owner = Owner::Artifact {
            id: b.id,
            generation: b.generation,
            sealed: false,
        };
        let mut pages = vec![0; r.artifact().unwrap().pages()];
        f.allocate_many(owner, &mut pages, |_| {}).unwrap();
        let a = r.artifact_mut().unwrap();
        a.begin_fill().unwrap();
        fill_all(a);
        a.seal(f).unwrap();
        (b, pages)
    }
    fn release_and_free(r: &mut Registry, f: &mut Frames<N>, b: Binding, pages: &[u64]) {
        r.artifact_mut().unwrap().release().unwrap();
        // Frames still owned: the object cannot be forgotten yet.
        assert_eq!(r.retire(f), Err(ArtifactError::Busy));
        let owner = Owner::Artifact {
            id: b.id,
            generation: b.generation,
            sealed: true,
        };
        for &pa in pages {
            f.free(pa, owner, |_| {}).unwrap();
        }
        assert_eq!(f.artifact_frames(b.id, b.generation), 0);
        r.retire(f).unwrap();
    }

    // S1 activation (K): one live object per id, created only when the
    // previous one is retired; refusals change nothing.
    #[test]
    fn registry_holds_one_live_object_per_id() {
        assert_eq!(Registry::new(0), Err(ArtifactError::Frames(Error::Range)));
        let mut f = pool();
        let mut r = Registry::new(ID).unwrap();
        assert!(r.artifact().is_none());
        assert_eq!(r.grant(PID), Err(ArtifactError::State));
        // A length that does not fit the budget creates nothing.
        let too_long = (ARTIFACT_QUOTA as u64 + 1) * PAGE;
        assert_eq!(
            r.create(too_long, REF),
            Err(ArtifactError::Frames(Error::Range))
        );
        assert_eq!(r.generation(), 0);
        let b1 = r.create(LEN, REF).unwrap();
        assert_eq!((b1.id, b1.generation, b1.length), (ID, 1, LEN));
        assert_eq!(r.artifact().unwrap().state(), State::Empty);
        assert_eq!(r.create(LEN, REF), Err(ArtifactError::Busy));
        assert_eq!(r.generation(), 1);
        // Retire is refused before Released, and while frames are owned.
        assert_eq!(r.retire(&f), Err(ArtifactError::State));
        let (b, pages) = sealed_in(&mut r, &mut f);
        assert_eq!(r.create(LEN, REF), Err(ArtifactError::Busy));
        release_and_free(&mut r, &mut f, b, &pages);
        assert_eq!(r.retire(&f), Err(ArtifactError::State));
        let b2 = r.create(LEN, REF).unwrap();
        assert_eq!(b2.generation, 2);
    }

    // S1 activation (K): a generation is never reused, and the next one is
    // refused while a grant of the previous one survives.
    #[test]
    fn registry_refuses_a_new_generation_while_stale_grants_survive() {
        let mut f = pool();
        let mut r = Registry::new(ID).unwrap();
        r.create(LEN, REF).unwrap();
        let verify = r.grant(PID).unwrap();
        let map = r.grant(PID).unwrap();
        assert_eq!(verify, map);
        assert_eq!(r.grants(), 2);
        let (b, pages) = sealed_in(&mut r, &mut f);
        release_and_free(&mut r, &mut f, b, &pages);
        // Grants outlive the object and block the next generation.
        assert_eq!(r.create(LEN, REF), Err(ArtifactError::Stale));
        assert_eq!(r.generation(), 1);
        r.drop_grant(verify).unwrap();
        assert_eq!(r.create(LEN, REF), Err(ArtifactError::Stale));
        r.drop_grant(map).unwrap();
        // No underflow, and a forged or other-id binding drops nothing.
        assert_eq!(r.drop_grant(map), Err(ArtifactError::State));
        let next = r.create(LEN, REF).unwrap();
        assert_eq!(next.generation, 2);
        assert_ne!(next, map);
        let grant = r.grant(PID).unwrap();
        assert_eq!(r.drop_grant(map), Err(ArtifactError::Stale));
        let other_id = Binding {
            id: ID + 1,
            ..grant
        };
        assert_eq!(r.drop_grant(other_id), Err(ArtifactError::Stale));
        assert_eq!(r.grants(), 1);
        // The live object never answers to the old generation.
        let a = r.artifact_mut().unwrap();
        assert_eq!(a.link(map), Err(ArtifactError::Stale));
    }

    // S1 activation (B/K): no grant on a rejected or released object.
    #[test]
    fn registry_grants_only_to_a_usable_object() {
        let mut f = pool();
        let mut r = Registry::new(ID).unwrap();
        let b = r.create(LEN, REF).unwrap();
        let grant = r.grant(PID).unwrap();
        let (_, pages) = sealed_in(&mut r, &mut f);
        let a = r.artifact_mut().unwrap();
        while a.read(b, u64::MAX, |_, _| Ok::<(), ()>(())).unwrap() != 0 {}
        assert_eq!(a.verify(b, &[0; 32]), Err(ArtifactError::Mismatch));
        assert_eq!(r.grant(PID), Err(ArtifactError::State));
        r.artifact_mut().unwrap().release().unwrap();
        assert_eq!(r.grant(PID), Err(ArtifactError::State));
        assert_eq!(r.grants(), 1);
        r.drop_grant(grant).unwrap();
        release_and_free_released(&mut r, &mut f, b, &pages);
    }
    fn release_and_free_released(r: &mut Registry, f: &mut Frames<N>, b: Binding, pages: &[u64]) {
        let owner = Owner::Artifact {
            id: b.id,
            generation: b.generation,
            sealed: true,
        };
        for &pa in pages {
            f.free(pa, owner, |_| {}).unwrap();
        }
        r.retire(f).unwrap();
        assert!(r.artifact().is_none());
    }

    // R3b (B F3/F5, K): the fill path writes only in `Filling`, for this
    // exact binding, at the kernel-held counter, in bounded chunks, and never
    // partially; seal waits for the last byte and is never automatic.
    #[test]
    fn write_is_bounded_sequential_and_only_in_filling() {
        let mut f = pool();
        let mut a = Artifact::new(BIND, REF).unwrap();
        let mut pages = vec![0; a.pages()];
        f.allocate_many(owner(false), &mut pages, |_| {}).unwrap();
        let never = |_: u64, _: u64| -> Result<(), ()> { panic!("copied") };
        assert_eq!(a.write(BIND, 1, never), Err(ArtifactError::State));
        a.begin_fill().unwrap();
        let stale = Binding {
            generation: BIND.generation + 1,
            ..BIND
        };
        assert_eq!(a.write(stale, 1, never), Err(ArtifactError::Stale));
        assert_eq!(a.write(BIND, 0, never), Err(ArtifactError::Invalid));
        assert_eq!(
            a.write(BIND, READ_CHUNK + 1, never),
            Err(ArtifactError::Invalid)
        );
        assert_eq!(a.write(BIND, 1, |_, _| Err(())), Err(ArtifactError::Fault));
        assert_eq!(a.filled(), 0);
        let mut seen = Vec::new();
        assert_eq!(
            a.write(BIND, 100, |o, l| {
                seen.push((o, l));
                Ok::<(), ()>(())
            }),
            Ok(100)
        );
        // No caller offset: the next chunk starts where the counter stands.
        a.write(BIND, 28, |o, l| {
            seen.push((o, l));
            Ok::<(), ()>(())
        })
        .unwrap();
        assert_eq!(seen, [(0, 100), (100, 28)]);
        // Past the length: refused whole, nothing copied, counter unchanged.
        let rest = BIND.length - a.filled();
        assert_eq!(a.write(BIND, rest + 1, never), Err(ArtifactError::Invalid));
        assert_eq!(a.filled(), 128);
        assert_eq!(a.seal(&mut f), Err(ArtifactError::Incomplete));
        assert_eq!(a.state(), State::Filling);
        assert!(pages.iter().all(|&pa| f.owner(pa) == Ok(owner(false))));
        fill_all(&mut a);
        assert_eq!(a.filled(), BIND.length);
        assert_eq!(a.state(), State::Filling);
        assert_eq!(a.write(BIND, 1, never), Err(ArtifactError::Invalid));
        a.seal(&mut f).unwrap();
        assert_eq!(a.write(BIND, 1, never), Err(ArtifactError::State));
        read_all(&mut a);
        a.verify(BIND, &REF).unwrap();
        assert_eq!(a.write(BIND, 1, never), Err(ArtifactError::State));
        // The failure path and release refuse writes as well.
        let mut g = pool();
        let (mut rejected, _) = filled(&mut g);
        rejected.seal(&mut g).unwrap();
        read_all(&mut rejected);
        assert_eq!(
            rejected.verify(BIND, &[0; 32]),
            Err(ArtifactError::Mismatch)
        );
        assert_eq!(rejected.write(BIND, 1, never), Err(ArtifactError::State));
        rejected.release().unwrap();
        assert_eq!(rejected.write(BIND, 1, never), Err(ArtifactError::State));
    }

    // R3b (B F4, K): the fill counter is not the verifier's read cursor. A
    // complete fill and seal leave `cursor() == 0`, and `verify` before any
    // read is `Incomplete`.
    #[test]
    fn fill_counter_is_separate_from_the_verifier_cursor() {
        let mut f = pool();
        let (mut a, _) = filled(&mut f);
        assert_eq!(a.filled(), BIND.length);
        assert_eq!(a.cursor(), 0);
        a.seal(&mut f).unwrap();
        assert_eq!(a.cursor(), 0);
        assert_eq!(a.verify(BIND, &REF), Err(ArtifactError::Incomplete));
        assert_eq!(a.state(), State::Sealed);
        assert_eq!(read_all(&mut a), BIND.length);
        a.verify(BIND, &REF).unwrap();
    }

    // R3b (B F1/F3/F7): one FILL grant per generation, only before seal; it
    // counts as a grant, is never issued twice (also after it was dropped),
    // and a partial fill is never resumed: release, then a new generation.
    #[test]
    fn registry_issues_one_fill_grant_per_generation_and_never_resumes() {
        let mut f = pool();
        let mut r = Registry::new(ID).unwrap();
        assert_eq!(r.grant_fill(PID), Err(ArtifactError::State));
        let b = r.create(LEN, REF).unwrap();
        let fill = r.grant_fill(PID).unwrap();
        assert_eq!(fill, b);
        assert_eq!(r.grants(), 1);
        assert_eq!(r.grant_fill(PID), Err(ArtifactError::State));
        let owner = Owner::Artifact {
            id: b.id,
            generation: b.generation,
            sealed: false,
        };
        let mut pages = vec![0; r.artifact().unwrap().pages()];
        f.allocate_many(owner, &mut pages, |_| {}).unwrap();
        let a = r.artifact_mut().unwrap();
        a.begin_fill().unwrap();
        a.write(b, 9, |_, _| Ok::<(), ()>(())).unwrap();
        // The filler exits mid-fill: its grant goes, and no second filler,
        // the same or another process, may take over this generation.
        r.drop_grant(fill).unwrap();
        assert_eq!(r.grant_fill(PID), Err(ArtifactError::State));
        assert_eq!(r.grants(), 0);
        let a = r.artifact_mut().unwrap();
        a.release().unwrap();
        assert_eq!(
            a.write(b, 1, |_, _| Ok::<(), ()>(())),
            Err(ArtifactError::State)
        );
        assert_eq!(a.seal(&mut f), Err(ArtifactError::State));
        assert_eq!(r.grant_fill(PID), Err(ArtifactError::State));
        for &pa in &pages {
            f.free(pa, owner, |_| {}).unwrap();
        }
        r.retire(&*f).unwrap();
        // A retry is a new, empty generation with its own single filler.
        let next = r.create(LEN, REF).unwrap();
        assert_eq!(next.generation, b.generation + 1);
        assert_eq!(r.artifact().unwrap().filled(), 0);
        let again = r.grant_fill(PID).unwrap();
        // A surviving FILL grant blocks the generation after this one.
        r.artifact_mut().unwrap().release().unwrap();
        r.retire(&*f).unwrap();
        assert_eq!(r.create(LEN, REF), Err(ArtifactError::Stale));
        r.drop_grant(again).unwrap();
        // Sealed, verified or rejected objects never get a filler.
        let b = r.create(LEN, REF).unwrap();
        let (_, pages) = sealed_in(&mut r, &mut f);
        assert_eq!(r.grant_fill(PID), Err(ArtifactError::State));
        release_and_free(&mut r, &mut f, b, &pages);
    }

    // K C1: the process that held a generation's FILL grant never gets a MAP
    // or VERIFY grant within that generation, also after its FILL handle was
    // dropped and after seal; another process may, and the next generation
    // starts clean.
    #[test]
    fn registry_never_grants_map_or_verify_to_the_generations_filler() {
        const OTHER: u64 = PID + 1;
        let mut f = pool();
        let mut r = Registry::new(ID).unwrap();
        let b = r.create(LEN, REF).unwrap();
        let fill = r.grant_fill(PID).unwrap();
        assert_eq!(r.grant(PID), Err(ArtifactError::State));
        assert_eq!(r.grants(), 1);
        r.drop_grant(fill).unwrap();
        assert_eq!(r.grant(PID), Err(ArtifactError::State));
        let (_, pages) = sealed_in(&mut r, &mut f);
        assert_eq!(r.grant(PID), Err(ArtifactError::State));
        assert_eq!(r.grants(), 0);
        let verify = r.grant(OTHER).unwrap();
        assert_eq!(verify, b);
        r.drop_grant(verify).unwrap();
        release_and_free(&mut r, &mut f, b, &pages);
        let next = r.create(LEN, REF).unwrap();
        assert_eq!(r.grant(PID), Ok(next));
    }

    // K (R3c): the registry is keyed on the manifest principal, so the
    // filler principal restarted under a new PID is still refused MAP,
    // VERIFY and a second FILL; the PID never reaches the registry.
    #[test]
    fn registry_refuses_the_filler_principal_under_a_new_pid() {
        const FILLER: u64 = 3;
        const OTHER: u64 = 0;
        let mut r = Registry::new(ID).unwrap();
        let b = r.create(LEN, REF).unwrap();
        let fill = r.grant_fill(FILLER).unwrap();
        // The filler process exits; its principal starts again (new PID).
        r.drop_grant(fill).unwrap();
        for _ in 0..2 {
            assert_eq!(r.grant(FILLER), Err(ArtifactError::State));
            assert_eq!(r.grant_fill(FILLER), Err(ArtifactError::State));
            assert_eq!(r.grants(), 0);
        }
        assert_eq!(r.grant(OTHER), Ok(b));
    }

    // B F2/C-R3c: a manifest giving one principal two or three of MAP,
    // VERIFY and FILL is refused at load; distinct principals pass.
    #[test]
    fn manifest_refuses_one_principal_with_two_artifact_rights() {
        use Role::{Fill, Map, Verify};
        assert_eq!(check_manifest(&[]), Ok(()));
        assert_eq!(check_manifest(&[(0, Verify), (1, Map), (3, Fill)]), Ok(()));
        for pair in [[Map, Verify], [Map, Fill], [Verify, Fill]] {
            for [a, b] in [pair, [pair[1], pair[0]]] {
                let manifest = [(0, Verify), (7, a), (1, Map), (7, b)];
                assert_eq!(check_manifest(&manifest), Err(ArtifactError::Exclusive));
            }
        }
        let all = [(7, Map), (7, Verify), (7, Fill)];
        assert_eq!(check_manifest(&all), Err(ArtifactError::Exclusive));
        assert_eq!(
            check_manifest(&[(7, Fill), (7, Fill)]),
            Err(ArtifactError::Exclusive)
        );
    }

    // L01 R7 D2: MAP and VERIFY principals never hold a network slot; the
    // FILL principal (the downloader) may; unrelated networked principals pass.
    #[test]
    fn manifest_keeps_map_and_verify_offline() {
        use Role::{Fill, Map, Verify};
        let manifest = [(0, Verify), (1, Map), (3, Fill)];
        assert_eq!(check_offline(&manifest, &[]), Ok(()));
        assert_eq!(check_offline(&manifest, &[3]), Ok(()));
        assert_eq!(check_offline(&manifest, &[2, 4]), Ok(()));
        assert_eq!(check_offline(&[], &[0, 1]), Ok(()));
        for networked in [[0], [1]] {
            assert_eq!(
                check_offline(&manifest, &networked),
                Err(ArtifactError::Exclusive)
            );
        }
        assert_eq!(
            check_offline(&manifest, &[3, 1]),
            Err(ArtifactError::Exclusive)
        );
    }

    // Generation exhaustion is a permanent refusal, never a wrap to 0 or 1.
    #[test]
    fn registry_generation_exhaustion_is_permanent() {
        let mut r = Registry::new(ID).unwrap();
        r.generation = u32::MAX - 1;
        let last = r.create(LEN, REF).unwrap();
        assert_eq!(last.generation, u32::MAX);
        r.artifact_mut().unwrap().release().unwrap();
        r.retire(&*pool()).unwrap();
        for _ in 0..2 {
            assert_eq!(
                r.create(LEN, REF),
                Err(ArtifactError::Frames(Error::Exhausted))
            );
            assert_eq!(r.generation(), u32::MAX);
            assert!(r.artifact().is_none());
        }
    }
}

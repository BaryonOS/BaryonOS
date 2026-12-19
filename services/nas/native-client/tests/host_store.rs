//! Deliberately non-cryptographic fake; tests ordering and trust boundaries only.
use nieuw_os_nas_client::{
    host_store::{
        self, Authorization, Backend, Binding, Coordinator, IndependentAuthority, Manifest,
        StoreError, TrustedPeerConnection, CHUNKS,
    },
    Checkpoint, Client, Remote, State, CHECKPOINT_BYTES,
};
use nieuw_os_nas_core::{Error, Principal, Session, Upload};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

thread_local! {
    /// Set only while a fake authority runs an effect in its serialized section.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    /// Backend chunk reads and remote operations observed outside that section.
    static OUTSIDE: Cell<usize> = const { Cell::new(0) };
}
fn note_effect() {
    if !INSIDE.with(Cell::get) {
        OUTSIDE.with(|n| n.set(n.get() + 1));
    }
}
fn outside_effects() -> usize {
    OUTSIDE.with(Cell::get)
}
fn run_inside<R>(effect: impl FnOnce() -> Result<R, StoreError>) -> Result<R, StoreError> {
    INSIDE.with(|i| i.set(true));
    let result = effect();
    INSIDE.with(|i| i.set(false));
    result
}

fn binding() -> Binding {
    Binding {
        user: [1; 32],
        peer: [2; 32],
        namespace: [3; 32],
        volume: [4; 32],
        grant: [5; 32],
        grant_scope: [6; 32],
        grant_generation: 7,
        checkpoint: [8; 32],
        objects: [[9; 32]; 4],
        revisions: [0; 4],
    }
}
struct Auth {
    allowed: bool,
}
impl Authorization for Auth {
    fn authorize(&mut self, binding: &Binding, cp: &Checkpoint) -> bool {
        let client = Client::restore(cp.clone());
        self.allowed
            && (0..4).all(|i| match client.edit(i) {
                Ok(edit) => {
                    edit.namespace() == &binding.namespace
                        && edit.base_revision() == binding.revisions[i]
                        && binding.objects[i] == [9 + edit.object() as u8; 32]
                }
                Err(_) => true,
            })
    }
}
#[derive(Clone)]
struct Chunk {
    manifest: Manifest,
    index: usize,
    bytes: Vec<u8>,
}
type DelayedExtend = Rc<RefCell<Option<(Option<Manifest>, Manifest)>>>;

#[derive(Default)]
struct Fake {
    staged: Vec<Chunk>,
    published: Option<(Manifest, Vec<Chunk>)>,
    preserved: Option<(Manifest, Vec<Chunk>)>,
    fail_at: Option<usize>,
    fail_flush: bool,
    unknown: bool,
    unknown_applied: bool,
    attempts: Vec<[u8; 32]>,
    unresolved: Option<[u8; 32]>,
    active: Option<[u8; 32]>,
    authority_state: Rc<RefCell<Option<Manifest>>>,
    extend_delayed: DelayedExtend,
    extend_fenced: Rc<RefCell<Vec<[u8; 32]>>>,
    extend_calls: Rc<Cell<usize>>,
    fenced: Vec<[u8; 32]>,
    fail_fence: bool,
    fail_finalize: bool,
    retained: Vec<(Manifest, Vec<Chunk>)>,
    verifies: usize,
    delayed: Option<(Manifest, Vec<Chunk>)>,
}
impl Fake {
    fn snapshot_valid(&mut self, snapshot: &(Manifest, Vec<Chunk>)) -> bool {
        let (manifest, chunks) = snapshot;
        if chunks.len() != CHUNKS
            || chunks.iter().enumerate().any(|(i, c)| {
                c.manifest != *manifest
                    || c.index != i
                    || c.bytes.len() != if i + 1 == CHUNKS { 16 } else { 128 }
            })
        {
            return false;
        }
        let mut bytes = [0; CHECKPOINT_BYTES];
        for chunk in chunks {
            let start = chunk.index * host_store::CHUNK_BYTES;
            bytes[start..start + chunk.bytes.len()].copy_from_slice(&chunk.bytes);
        }
        self.commitment(&bytes) == manifest.commitment
    }
    fn complete_delayed_extend(&mut self) -> bool {
        let Some((expected, candidate)) = self.extend_delayed.borrow_mut().take() else {
            return false;
        };
        if self.extend_fenced.borrow().contains(&candidate.attempt)
            || *self.authority_state.borrow() != expected
        {
            return false;
        }
        *self.authority_state.borrow_mut() = Some(candidate);
        true
    }
    fn complete_delayed(&mut self) -> bool {
        let Some((manifest, chunks)) = self.delayed.take() else {
            return false;
        };
        if self.fenced.contains(&manifest.attempt) {
            return false;
        }
        self.published = Some((manifest, chunks));
        true
    }
}
impl Backend for Fake {
    fn begin_attempt(
        &mut self,
        attempt: &[u8; 32],
        expected: &Option<Manifest>,
    ) -> Result<(), StoreError> {
        if self.unresolved.is_some() || self.active.is_some() {
            return Err(StoreError::Unknown);
        }
        if self.published.as_ref().map(|p| &p.0) != expected.as_ref() {
            return Err(StoreError::Stale);
        }
        if self.attempts.contains(attempt) {
            return Err(StoreError::Invalid);
        }
        self.attempts.push(*attempt);
        self.active = Some(*attempt);
        Ok(())
    }
    fn abort_stage(&mut self, attempt: &[u8; 32]) -> Result<(), StoreError> {
        if self.active != Some(*attempt) {
            return Err(StoreError::Invalid);
        }
        self.active = None;
        Ok(())
    }
    fn commitment(&mut self, bytes: &[u8; CHECKPOINT_BYTES]) -> [u8; 32] {
        // Not cryptography: this deliberately weak fake detects test mutations only.
        let mut out = [0u8; 32];
        for (i, b) in bytes.iter().enumerate() {
            out[i % 32] = out[i % 32].wrapping_add(*b);
        }
        out
    }
    fn stage_chunk(&mut self, m: &Manifest, index: usize, bytes: &[u8]) -> Result<(), StoreError> {
        if self.fail_at == Some(index) {
            return Err(StoreError::Backend);
        }
        if index == 0 {
            self.staged.clear();
        }
        self.staged.push(Chunk {
            manifest: m.clone(),
            index,
            bytes: bytes.to_vec(),
        });
        Ok(())
    }
    fn flush_chunks(&mut self, _: &Manifest) -> Result<(), StoreError> {
        if self.fail_flush {
            Err(StoreError::Backend)
        } else {
            Ok(())
        }
    }
    fn verify_candidate(&mut self, m: &Manifest) -> Result<(), StoreError> {
        self.verifies += 1;
        if self.staged.len() != CHUNKS
            || self.staged.iter().enumerate().any(|(i, c)| {
                c.manifest != *m
                    || c.index != i
                    || c.bytes.len() != if i + 1 == CHUNKS { 16 } else { 128 }
            })
        {
            return Err(StoreError::Invalid);
        }
        let mut bytes = [0; CHECKPOINT_BYTES];
        for chunk in &self.staged {
            let start = chunk.index * host_store::CHUNK_BYTES;
            bytes[start..start + chunk.bytes.len()].copy_from_slice(&chunk.bytes);
        }
        if self.commitment(&bytes) != m.commitment {
            return Err(StoreError::Invalid);
        }
        Ok(())
    }
    fn publish(&mut self, m: &Manifest, expected: &Option<Manifest>) -> Result<(), StoreError> {
        if self.unresolved.is_some() {
            return Err(StoreError::Unknown);
        }
        if self.fenced.contains(&m.attempt) {
            return Err(StoreError::Invalid);
        }
        if self.published.as_ref().map(|p| &p.0) != expected.as_ref() {
            return Err(StoreError::Stale);
        }
        if self.staged.len() != CHUNKS || self.staged.iter().any(|c| c.manifest != *m) {
            return Err(StoreError::Invalid);
        }
        if self.unknown {
            self.unresolved = Some(m.attempt);
            if !self.unknown_applied {
                self.delayed = Some((m.clone(), self.staged.clone()));
            }
            if self.unknown_applied {
                self.preserved = self.published.clone();
                self.published = Some((m.clone(), self.staged.clone()));
            }
            return Err(StoreError::Unknown);
        }
        if let Some(prior) = self.published.clone() {
            self.retained.push(prior);
        }
        self.published = Some((m.clone(), self.staged.clone()));
        Ok(())
    }
    fn reserve_decision(
        &mut self,
        candidate: &Manifest,
        prior: &Option<Manifest>,
    ) -> Result<(), StoreError> {
        if self.active != Some(candidate.attempt)
            || self.unresolved.is_some()
            || self.published.as_ref().map(|p| &p.0) != prior.as_ref()
        {
            return Err(StoreError::Stale);
        }
        self.preserved = self.published.clone();
        self.unresolved = Some(candidate.attempt);
        Ok(())
    }
    fn fence_attempt(&mut self, m: &Manifest) -> Result<(), StoreError> {
        if self.fail_fence {
            return Err(StoreError::Backend);
        }
        if self.fenced.contains(&m.attempt) {
            return Ok(());
        }
        if self.unresolved != Some(m.attempt) {
            return Err(StoreError::Invalid);
        }
        self.fenced.push(m.attempt);
        Ok(())
    }
    fn finalize_attempt(
        &mut self,
        candidate: &Manifest,
        prior: &Option<Manifest>,
        selected: &Option<Manifest>,
    ) -> Result<(), StoreError> {
        if self.fail_finalize {
            return Err(StoreError::Backend);
        }
        if self.unresolved != Some(candidate.attempt) || !self.fenced.contains(&candidate.attempt) {
            return Err(StoreError::Invalid);
        }
        if selected.as_ref() != Some(candidate) && selected != prior {
            return Err(StoreError::Stale);
        }
        let candidate_data = if self.published.as_ref().is_some_and(|p| &p.0 == candidate) {
            self.published.clone().unwrap()
        } else {
            (candidate.clone(), self.staged.clone())
        };
        let prior_data = match prior {
            None => None,
            Some(m) if self.published.as_ref().is_some_and(|p| &p.0 == m) => self.published.clone(),
            Some(m) if self.preserved.as_ref().is_some_and(|p| &p.0 == m) => self.preserved.clone(),
            Some(_) => return Err(StoreError::Stale),
        };
        if !self.snapshot_valid(&candidate_data)
            || prior_data.as_ref().is_some_and(|p| !self.snapshot_valid(p))
        {
            return Err(StoreError::Invalid);
        }
        if let Some(ref data) = prior_data {
            self.retained.push(data.clone());
        }
        self.retained.push(candidate_data.clone());
        self.published = if selected.as_ref() == Some(candidate) {
            Some(candidate_data)
        } else {
            prior_data
        };
        self.unresolved = None;
        self.active = None;
        Ok(())
    }
    fn open_manifest(&mut self) -> Result<Manifest, StoreError> {
        self.published
            .as_ref()
            .map(|p| p.0.clone())
            .ok_or(StoreError::Backend)
    }
    fn check_chunk_count(&mut self, _: &Manifest) -> Result<(), StoreError> {
        if self.published.as_ref().unwrap().1.len() == CHUNKS {
            Ok(())
        } else {
            Err(StoreError::Invalid)
        }
    }
    fn open_chunk(&mut self, m: &Manifest, index: usize, out: &mut [u8]) -> Result<(), StoreError> {
        note_effect();
        let c = &self.published.as_ref().unwrap().1[index];
        if c.manifest != *m || c.index != index || c.bytes.len() != out.len() {
            return Err(StoreError::Invalid);
        }
        out.copy_from_slice(&c.bytes);
        Ok(())
    }
}
#[derive(Clone, Default)]
struct CountingRemote {
    opened: Rc<Cell<usize>>,
    heads: Rc<Cell<usize>>,
    reads: Rc<Cell<usize>>,
    closes: Rc<Cell<usize>>,
    stages: Rc<Cell<usize>>,
    commits: Rc<Cell<usize>>,
}
impl Remote for CountingRemote {
    fn caller(&self) -> Principal {
        Principal([37; 32])
    }
    fn open(&mut self, namespace: &[u8; 32]) -> Result<Session, Error> {
        note_effect();
        assert_eq!(namespace, &[3; 32]);
        self.opened.set(self.opened.get() + 1);
        Session::from_bytes(&[1; 40])
    }
    fn stage(&mut self, _: Session, _: usize, _: u64, _: &[u8]) -> Result<Upload, Error> {
        note_effect();
        self.stages.set(self.stages.get() + 1);
        Err(Error::Invalid)
    }
    fn commit(&mut self, _: Session, _: Upload) -> Result<u64, Error> {
        note_effect();
        self.commits.set(self.commits.get() + 1);
        Err(Error::Invalid)
    }
    fn cancel(&mut self, _: Session, _: Upload) -> Result<(), Error> {
        Err(Error::Invalid)
    }
    fn close(&mut self, _: Session) -> Result<(), Error> {
        note_effect();
        self.closes.set(self.closes.get() + 1);
        Ok(())
    }
    fn head(&mut self, _: Session, object: usize) -> Result<u64, Error> {
        note_effect();
        assert_eq!(object, 0);
        self.heads.set(self.heads.get() + 1);
        Ok(1)
    }
    fn read(
        &mut self,
        _: Session,
        object: usize,
        revision: u64,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        note_effect();
        assert_eq!((object, revision), (0, 1));
        self.reads.set(self.reads.get() + 1);
        let bytes = b"encrypted object";
        out[..bytes.len()].copy_from_slice(bytes);
        Ok(bytes.len())
    }
}

struct UnreachableAuthority;
impl IndependentAuthority for UnreachableAuthority {
    fn compare_and_extend(&mut self, _: &Option<Manifest>, _: &Manifest) -> Result<(), StoreError> {
        panic!("unexpected authority extend")
    }
    fn fence_extend(&mut self, _: &Manifest) -> Result<(), StoreError> {
        Ok(())
    }
    fn current(&mut self, _: &Binding) -> Result<Option<Manifest>, StoreError> {
        panic!("unexpected authority read")
    }
    fn observe(
        &mut self,
        _: &Option<Manifest>,
        _: &Manifest,
    ) -> Result<Option<Manifest>, StoreError> {
        panic!("authority must not be read when fencing fails")
    }
    fn serialized<R>(
        &mut self,
        _: &Option<Manifest>,
        _: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        panic!("unexpected serialized effect")
    }
}
/// Test-only trusted fixture: identity is held outside the Remote.
struct Connection {
    route: Option<Binding>,
    remote: CountingRemote,
}
impl TrustedPeerConnection for Connection {
    type Remote = CountingRemote;
    fn verified_remote(&mut self, expected: &Binding) -> Result<&mut Self::Remote, StoreError> {
        match &self.route {
            Some(route) if route == expected => Ok(&mut self.remote),
            Some(_) => Err(StoreError::Unauthorized),
            None => Err(StoreError::Backend),
        }
    }
}

fn valid_connection() -> Connection {
    Connection {
        route: Some(binding()),
        remote: CountingRemote::default(),
    }
}
struct Independent {
    result: Result<Option<Manifest>, StoreError>,
}
impl IndependentAuthority for Independent {
    fn compare_and_extend(&mut self, _: &Option<Manifest>, _: &Manifest) -> Result<(), StoreError> {
        Ok(())
    }
    fn fence_extend(&mut self, _: &Manifest) -> Result<(), StoreError> {
        Ok(())
    }
    fn current(&mut self, _: &Binding) -> Result<Option<Manifest>, StoreError> {
        self.result.clone()
    }
    fn observe(
        &mut self,
        _: &Option<Manifest>,
        _: &Manifest,
    ) -> Result<Option<Manifest>, StoreError> {
        self.result.clone()
    }
    fn serialized<R>(
        &mut self,
        expected: &Option<Manifest>,
        effect: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        if self.result.clone()? != *expected {
            return Err(StoreError::Stale);
        }
        run_inside(effect)
    }
}

struct SharedAuthority {
    state: Rc<RefCell<Option<Manifest>>>,
    delayed: DelayedExtend,
    fenced: Rc<RefCell<Vec<[u8; 32]>>>,
    calls: Rc<Cell<usize>>,
    unknown: bool,
    applied: bool,
}
impl IndependentAuthority for SharedAuthority {
    fn serialized<R>(
        &mut self,
        expected: &Option<Manifest>,
        effect: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        if *self.state.borrow() != *expected {
            return Err(StoreError::Stale);
        }
        run_inside(effect)
    }
    fn current(&mut self, _: &Binding) -> Result<Option<Manifest>, StoreError> {
        Ok(self.state.borrow().clone())
    }
    fn compare_and_extend(
        &mut self,
        expected: &Option<Manifest>,
        candidate: &Manifest,
    ) -> Result<(), StoreError> {
        self.calls.set(self.calls.get() + 1);
        if *self.state.borrow() != *expected {
            return Err(StoreError::Stale);
        }
        if !self.unknown || self.applied {
            *self.state.borrow_mut() = Some(candidate.clone());
        } else {
            *self.delayed.borrow_mut() = Some((expected.clone(), candidate.clone()));
        }
        if self.unknown {
            Err(StoreError::Unknown)
        } else {
            Ok(())
        }
    }
    fn fence_extend(&mut self, candidate: &Manifest) -> Result<(), StoreError> {
        if !self.fenced.borrow().contains(&candidate.attempt) {
            self.fenced.borrow_mut().push(candidate.attempt);
        }
        Ok(())
    }
    fn observe(
        &mut self,
        _: &Option<Manifest>,
        _: &Manifest,
    ) -> Result<Option<Manifest>, StoreError> {
        Ok(self.state.borrow().clone())
    }
}
fn publish<A: Authorization>(
    coordinator: &mut Coordinator<Connection>,
    candidate: host_store::Candidate,
    auth: &mut A,
    fake: &mut Fake,
) -> Result<(), StoreError> {
    let mut authority = SharedAuthority {
        state: fake.authority_state.clone(),
        delayed: fake.extend_delayed.clone(),
        fenced: fake.extend_fenced.clone(),
        calls: fake.extend_calls.clone(),
        unknown: fake.unknown,
        applied: fake.unknown_applied,
    };
    coordinator.publish(candidate, auth, &mut authority, fake)
}
fn revoke(coordinator: &mut Coordinator<Connection>, fake: &mut Fake) -> Result<(), StoreError> {
    let mut authority = SharedAuthority {
        state: fake.authority_state.clone(),
        delayed: fake.extend_delayed.clone(),
        fenced: fake.extend_fenced.clone(),
        calls: fake.extend_calls.clone(),
        unknown: false,
        applied: false,
    };
    coordinator.revoke(&mut authority, fake)
}
fn new_coordinator(
    binding: Binding,
    instance: [u8; 32],
    connection: Connection,
) -> Coordinator<Connection> {
    Coordinator::new(
        binding,
        instance,
        connection,
        &mut Independent { result: Ok(None) },
    )
    .unwrap()
}
fn client() -> Client {
    let mut client = Client::new();
    client.enqueue([3; 32], 0, 0, b"encrypted object").unwrap();
    client
}
fn stage(
    coordinator: &Coordinator<Connection>,
    fake: &mut Fake,
    publication: u64,
    attempt: u8,
) -> host_store::Candidate {
    coordinator
        .stage(
            &client(),
            publication,
            [attempt; 32],
            &mut Auth { allowed: true },
            fake,
        )
        .unwrap()
}
fn setup() -> (Coordinator<Connection>, Fake) {
    let mut coordinator = new_coordinator(binding(), [11; 32], valid_connection());
    let mut fake = Fake::default();
    let candidate = stage(&coordinator, &mut fake, 1, 1);
    publish(
        &mut coordinator,
        candidate,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    (coordinator, fake)
}
fn prepared(coordinator: &Coordinator<Connection>, fake: &mut Fake) -> host_store::Prepared {
    coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(fake),
            fake,
        )
        .unwrap()
}

#[test]
fn restored_queue_reconciles_via_head_without_implicit_commit() {
    let remote = CountingRemote::default();
    let mut coordinator = new_coordinator(
        binding(),
        [11; 32],
        Connection {
            route: Some(binding()),
            remote: remote.clone(),
        },
    );
    let mut fake = Fake::default();
    let candidate = stage(&coordinator, &mut fake, 1, 1);
    publish(
        &mut coordinator,
        candidate,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    assert_head_reconciliation(coordinator, fake, remote);
}

fn assert_head_reconciliation(
    mut coordinator: Coordinator<Connection>,
    mut fake: Fake,
    remote: CountingRemote,
) {
    let prep = prepared(&coordinator, &mut fake);
    let handle = coordinator
        .handoff(
            prep,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .unwrap();
    assert_eq!(
        coordinator.reconcile(handle, 0, &mut shared_authority(&fake), &mut fake),
        Ok(Ok(State::Observed(1)))
    );
    assert_eq!(
        (
            remote.opened.get(),
            remote.heads.get(),
            remote.reads.get(),
            remote.closes.get()
        ),
        (1, 1, 1, 1)
    );
    assert_eq!((remote.stages.get(), remote.commits.get()), (0, 0));
    // Backend chunk reads and every remote operation ran inside the section.
    assert_eq!(outside_effects(), 0);
}

#[test]
fn revocation_serializes_with_publication_in_both_orders() {
    let (mut coordinator, mut fake) = setup();
    let staged = stage(&coordinator, &mut fake, 2, 2);
    revoke(&mut coordinator, &mut fake).unwrap();
    assert!(matches!(
        publish(
            &mut coordinator,
            staged,
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unauthorized)
    ));
    assert_eq!(fake.published.as_ref().unwrap().0.publication, 1);
    let (mut coordinator, mut fake) = setup();
    let staged = stage(&coordinator, &mut fake, 2, 2);
    publish(
        &mut coordinator,
        staged,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    revoke(&mut coordinator, &mut fake).unwrap();
    assert!(matches!(
        coordinator.prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        ),
        Err(StoreError::Unauthorized)
    ));
    assert_eq!(fake.published.as_ref().unwrap().0.publication, 2);
}

#[test]
fn restore_handoff_races_revoke_and_invalidates_stale_handles() {
    let (mut coordinator, mut fake) = setup();
    let prep = prepared(&coordinator, &mut fake);
    revoke(&mut coordinator, &mut fake).unwrap();
    assert!(matches!(
        coordinator.handoff(
            prep,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        ),
        Err(StoreError::Unauthorized)
    ));
    let (mut coordinator, mut fake) = setup();
    let prep = prepared(&coordinator, &mut fake);
    let handle = coordinator
        .handoff(
            prep,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .unwrap();
    let mut out = [0; 32];
    assert_eq!(
        coordinator.read(handle, 0, &mut out, &mut shared_authority(&fake), &mut fake,),
        Ok(16)
    );
    revoke(&mut coordinator, &mut fake).unwrap();
    assert!(matches!(
        coordinator.read(handle, 0, &mut out, &mut shared_authority(&fake), &mut fake,),
        Err(StoreError::Unauthorized)
    ));
    assert!(matches!(
        coordinator.reconcile(handle, 0, &mut shared_authority(&fake), &mut fake),
        Err(StoreError::Unauthorized)
    ));
}

#[test]
fn replay_with_same_number_but_different_attempt_and_commitment_fails() {
    let (mut coordinator, mut fake) = setup();
    let old = fake.published.clone().unwrap();
    let staged = stage(&coordinator, &mut fake, 2, 2);
    publish(
        &mut coordinator,
        staged,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    let valid = fake.published.clone().unwrap();
    let mut forged = old;
    forged.0.publication = valid.0.publication;
    forged.0.commitment[0] ^= 1;
    // Simulate an independently authenticated old value at the same number.
    for chunk in &mut forged.1 {
        chunk.manifest = forged.0.clone();
    }
    fake.published = Some(forged);
    assert!(matches!(
        coordinator.prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        ),
        Err(StoreError::Stale)
    ));
    fake.published = Some(valid);
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_ok());
}

#[test]
fn restore_handoff_rechecks_exact_anchor_and_full_object_mapping() {
    let (mut coordinator, mut fake) = setup();
    let prep = prepared(&coordinator, &mut fake);
    let staged = stage(&coordinator, &mut fake, 2, 2);
    publish(
        &mut coordinator,
        staged,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    assert!(matches!(
        coordinator.handoff(
            prep,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        ),
        Err(StoreError::Stale)
    ));
    let mut other = binding();
    other.objects[0][31] ^= 1;
    let foreign = new_coordinator(other, [12; 32], valid_connection());
    assert!(matches!(
        foreign.stage(
            &client(),
            1,
            [3; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unauthorized)
    ));
}

#[test]
fn chunk_substitution_reorder_truncation_and_corruption_are_rejected() {
    let (coordinator, mut fake) = setup();
    let original = fake.published.clone().unwrap();
    fake.published.as_mut().unwrap().1.swap(0, 1);
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_err());
    fake.published = Some(original.clone());
    fake.published.as_mut().unwrap().1.pop();
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_err());
    fake.published = Some(original.clone());
    fake.published.as_mut().unwrap().1[0].bytes[0] ^= 1;
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_err());
    fake.published = Some(original.clone());
    fake.published.as_mut().unwrap().1[0].bytes.pop();
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_err());
    fake.published = Some(original);
    fake.published.as_mut().unwrap().1[0].manifest.attempt = [42; 32];
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_err());
}

#[test]
fn unknown_publication_requires_exact_independent_resolution_of_both_outcomes() {
    for applied in [false, true] {
        let (mut coordinator, mut fake) = setup();
        let prior = fake.published.as_ref().unwrap().0.clone();
        let staged = stage(&coordinator, &mut fake, 2, 2);
        let candidate = fake.staged[0].manifest.clone();
        fake.unknown = true;
        fake.unknown_applied = applied;
        assert!(matches!(
            publish(
                &mut coordinator,
                staged,
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        assert!(matches!(
            coordinator.prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Err(StoreError::Unknown)
        ));
        assert!(matches!(
            coordinator.resolve_unknown(
                &mut Independent {
                    result: Err(StoreError::Backend)
                },
                &mut fake
            ),
            Err(StoreError::Backend)
        ));
        assert!(matches!(
            coordinator.prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Err(StoreError::Unknown)
        ));
        let mut wrong = candidate.clone();
        wrong.attempt[0] ^= 1;
        assert!(matches!(
            coordinator.resolve_unknown(
                &mut Independent {
                    result: Ok(Some(wrong))
                },
                &mut fake
            ),
            Err(StoreError::Stale)
        ));
        assert!(matches!(
            coordinator.prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Err(StoreError::Unknown)
        ));
        if applied {
            assert!(fake.preserved.is_some());
        }
        coordinator
            .resolve_unknown(
                &mut Independent {
                    result: Ok(Some(if applied { candidate } else { prior })),
                },
                &mut fake,
            )
            .unwrap();
        let prep = prepared(&coordinator, &mut fake);
        assert!(coordinator
            .handoff(
                prep,
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            )
            .is_ok());
    }
}

#[test]
fn active_candidate_blocks_another_and_publication_invalidates_old_handle() {
    let (mut coordinator, mut fake) = setup();
    let prep = prepared(&coordinator, &mut fake);
    let handle = coordinator
        .handoff(
            prep,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .unwrap();
    let first = stage(&coordinator, &mut fake, 2, 2);
    let before = fake.staged[0].bytes.clone();
    assert!(matches!(
        coordinator.stage(
            &client(),
            3,
            [3; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
    assert_eq!(fake.staged[0].bytes, before);
    publish(
        &mut coordinator,
        first,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    assert!(matches!(
        coordinator.read(
            handle,
            0,
            &mut [0; 32],
            &mut shared_authority(&fake),
            &mut fake,
        ),
        Err(StoreError::Unauthorized)
    ));
}

#[test]
fn staging_or_flush_failure_never_changes_authoritative_checkpoint() {
    let (coordinator, mut fake) = setup();
    for (i, cut) in [0, 33, 66].into_iter().enumerate() {
        fake.fail_at = Some(cut);
        assert!(matches!(
            coordinator.stage(
                &client(),
                2,
                [2 + i as u8; 32],
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Backend)
        ));
        assert!(coordinator
            .prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            )
            .is_ok());
    }
    fake.fail_at = None;
    fake.fail_flush = true;
    assert!(matches!(
        coordinator.stage(
            &client(),
            2,
            [5; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Backend)
    ));
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_ok());
}

#[test]
fn competing_coordinator_cannot_overwrite_active_staging() {
    let (mut coordinator, mut fake) = setup();
    let prior = fake.published.clone().unwrap();
    let mut authority = SharedAuthority {
        state: fake.authority_state.clone(),
        delayed: fake.extend_delayed.clone(),
        fenced: fake.extend_fenced.clone(),
        calls: fake.extend_calls.clone(),
        unknown: false,
        applied: false,
    };
    let other = Coordinator::new(binding(), [12; 32], valid_connection(), &mut authority).unwrap();
    let first = stage(&coordinator, &mut fake, 2, 2);
    let before = fake.staged[0].bytes.clone();
    assert!(matches!(
        other.stage(
            &client(),
            3,
            [3; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
    assert_eq!(fake.staged[0].bytes, before);
    assert!(fake.published.as_ref().unwrap().0 == prior.0);
    publish(
        &mut coordinator,
        first,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
}

#[test]
fn foreign_coordinator_handle_is_not_accepted() {
    let (mut a, mut fake_a) = setup();
    let prep_a = prepared(&a, &mut fake_a);
    let handle_a = a
        .handoff(
            prep_a,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake_a),
            &mut fake_a,
        )
        .unwrap();
    let mut b = new_coordinator(binding(), [12; 32], valid_connection());
    let mut fake_b = Fake::default();
    let staged = stage(&b, &mut fake_b, 1, 1);
    publish(&mut b, staged, &mut Auth { allowed: true }, &mut fake_b).unwrap();
    let prep_b = prepared(&b, &mut fake_b);
    let _handle_b = b
        .handoff(
            prep_b,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake_b),
            &mut fake_b,
        )
        .unwrap();
    assert!(matches!(
        b.read(
            handle_a,
            0,
            &mut [0; 32],
            &mut shared_authority(&fake_b),
            &mut fake_b,
        ),
        Err(StoreError::Unauthorized)
    ));
}

#[test]
fn changed_candidate_after_flush_cannot_replace_previous_checkpoint() {
    let (mut coordinator, mut fake) = setup();
    let candidate = stage(&coordinator, &mut fake, 2, 2);
    fake.staged[1].bytes[3] ^= 1;
    assert!(matches!(
        publish(
            &mut coordinator,
            candidate,
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Invalid)
    ));
    assert_eq!(fake.published.as_ref().unwrap().0.publication, 1);
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_ok());
}

#[test]
fn foreign_candidate_cannot_cross_coordinator_after_revoke() {
    let mut a = new_coordinator(binding(), [11; 32], valid_connection());
    let mut b = new_coordinator(binding(), [12; 32], valid_connection());
    let mut fake = Fake::default();
    let candidate = stage(&a, &mut fake, 1, 1);
    revoke(&mut a, &mut fake).unwrap();
    assert!(matches!(
        publish(&mut b, candidate, &mut Auth { allowed: true }, &mut fake),
        Err(StoreError::Unauthorized)
    ));
    assert!(fake.published.is_none());
}

#[test]
fn uncertain_attempt_must_be_fenced_before_prior_resolution_and_later_publish() {
    let (mut coordinator, mut fake) = setup();
    let prior = fake.published.as_ref().unwrap().0.clone();
    let candidate = stage(&coordinator, &mut fake, 2, 2);
    fake.unknown = true;
    fake.unknown_applied = false;
    assert!(matches!(
        publish(
            &mut coordinator,
            candidate,
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
    let mut authority = Independent {
        result: Ok(Some(prior.clone())),
    };
    fake.fail_fence = true;
    assert!(matches!(
        coordinator.resolve_unknown(&mut UnreachableAuthority, &mut fake),
        Err(StoreError::Backend)
    ));
    assert!(matches!(
        coordinator.prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        ),
        Err(StoreError::Unknown)
    ));
    fake.fail_fence = false;
    coordinator
        .resolve_unknown(&mut authority, &mut fake)
        .unwrap();
    fake.unknown = false;
    let later = stage(&coordinator, &mut fake, 3, 3);
    publish(
        &mut coordinator,
        later,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    // A late backend completion is rejected after the attempt became terminal.
    assert!(!fake.complete_delayed());
    assert_eq!(fake.published.as_ref().unwrap().0.publication, 3);
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_ok());
}

#[test]
fn prepared_restore_cannot_cross_coordinator_after_revoke() {
    let (mut a, mut fake_a) = setup();
    let prepared_a = prepared(&a, &mut fake_a);
    let mut b = new_coordinator(binding(), [12; 32], valid_connection());
    let mut fake_b = Fake::default();
    let candidate_b = stage(&b, &mut fake_b, 1, 1);
    publish(
        &mut b,
        candidate_b,
        &mut Auth { allowed: true },
        &mut fake_b,
    )
    .unwrap();
    revoke(&mut a, &mut fake_a).unwrap();
    assert!(matches!(
        b.handoff(
            prepared_a,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake_a),
            &mut fake_a,
        ),
        Err(StoreError::Unauthorized)
    ));
}

#[test]
fn publication_reauthorizes_at_decision_without_backend_or_anchor_change() {
    let (mut coordinator, mut fake) = setup();
    let old = fake.published.as_ref().unwrap().0.clone();
    let candidate = stage(&coordinator, &mut fake, 2, 2);
    let verifies_before = fake.verifies;
    assert!(matches!(
        publish(
            &mut coordinator,
            candidate,
            &mut Auth { allowed: false },
            &mut fake
        ),
        Err(StoreError::Unauthorized)
    ));
    assert_eq!(fake.verifies, verifies_before);
    assert!(fake.published.as_ref().unwrap().0 == old);
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_ok());
}

struct DenySecondAuthorization(usize);
impl Authorization for DenySecondAuthorization {
    fn authorize(&mut self, _: &Binding, _: &Checkpoint) -> bool {
        self.0 += 1;
        self.0 == 1
    }
}
#[test]
fn publication_rechecks_authority_after_candidate_verification() {
    let (mut coordinator, mut fake) = setup();
    let old = fake.published.as_ref().unwrap().0.clone();
    let candidate = stage(&coordinator, &mut fake, 2, 2);
    assert!(matches!(
        publish(
            &mut coordinator,
            candidate,
            &mut DenySecondAuthorization(0),
            &mut fake
        ),
        Err(StoreError::Unauthorized)
    ));
    assert!(fake.published.as_ref().unwrap().0 == old);
    assert!(coordinator
        .prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .is_ok());
}

#[test]
fn revoke_fences_unknown_attempt_and_retries_without_restoring_access() {
    for applied in [false, true] {
        let (mut coordinator, mut fake) = setup();
        let prior = fake.published.clone().unwrap();
        let staged = stage(&coordinator, &mut fake, 2, 2);
        fake.unknown = true;
        fake.unknown_applied = applied;
        assert!(matches!(
            publish(
                &mut coordinator,
                staged,
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        fake.fail_fence = true;
        assert!(matches!(
            revoke(&mut coordinator, &mut fake),
            Err(StoreError::Backend)
        ));
        assert!(matches!(
            coordinator.prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Err(StoreError::Unauthorized)
        ));
        assert!(matches!(
            coordinator.resolve_unknown(&mut UnreachableAuthority, &mut fake),
            Err(StoreError::Unauthorized)
        ));
        if applied {
            assert!(fake.preserved.as_ref().unwrap().0 == prior.0);
        } else {
            assert!(fake.published.as_ref().unwrap().0 == prior.0);
        }
        fake.fail_fence = false;
        assert_eq!(revoke(&mut coordinator, &mut fake), Ok(()));
        // The fenced delayed write must not become visible after revoke success.
        assert!(!fake.complete_delayed());
        assert!(matches!(
            coordinator.prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Err(StoreError::Unauthorized)
        ));
        assert_eq!(fake.published.as_ref().unwrap().0.publication, 1);
        // Repeated cleanup is safe and does not reauthorize or replay.
        assert_eq!(revoke(&mut coordinator, &mut fake), Ok(()));
    }
}

#[test]
fn revoked_uncertain_checkpoint_never_releases_gate_after_fence() {
    for applied in [false, true] {
        let mut original = new_coordinator(binding(), [11; 32], valid_connection());
        let mut fake = Fake::default();
        let mut prior_client = Client::new();
        prior_client.enqueue([3; 32], 0, 0, b"prior bytes").unwrap();
        let prior = original
            .stage(
                &prior_client,
                1,
                [1; 32],
                &mut Auth { allowed: true },
                &mut fake,
            )
            .unwrap();
        publish(&mut original, prior, &mut Auth { allowed: true }, &mut fake).unwrap();
        let prior_bytes = fake.published.as_ref().unwrap().1[0].bytes.clone();
        let mut candidate_client = Client::new();
        candidate_client
            .enqueue([3; 32], 0, 0, b"different candidate bytes")
            .unwrap();
        let candidate = original
            .stage(
                &candidate_client,
                2,
                [2; 32],
                &mut Auth { allowed: true },
                &mut fake,
            )
            .unwrap();
        let candidate_bytes = fake.staged[0].bytes.clone();
        assert_ne!(prior_bytes, candidate_bytes);
        let candidate_manifest = fake.staged[0].manifest.clone();
        fake.unknown = true;
        fake.unknown_applied = applied;
        assert!(matches!(
            publish(
                &mut original,
                candidate,
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        fake.fail_fence = true;
        assert!(matches!(
            revoke(&mut original, &mut fake),
            Err(StoreError::Backend)
        ));
        let replacement = new_coordinator(binding(), [12; 32], valid_connection());
        let mut replacement_client = Client::new();
        replacement_client
            .enqueue([3; 32], 0, 0, b"distinct replacement bytes")
            .unwrap();
        assert!(matches!(
            replacement.stage(
                &replacement_client,
                3,
                [3; 32],
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        assert!(matches!(
            Backend::publish(&mut fake, &candidate_manifest, &None),
            Err(StoreError::Unknown)
        ));
        fake.fail_fence = false;
        revoke(&mut original, &mut fake).unwrap();
        assert_eq!(fake.unresolved, Some([2; 32]));
        assert!(matches!(
            replacement.stage(
                &replacement_client,
                3,
                [3; 32],
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        assert!(matches!(
            Backend::publish(&mut fake, &candidate_manifest, &None),
            Err(StoreError::Unknown)
        ));
        assert!(!fake.complete_delayed());
        assert_eq!(fake.published.as_ref().unwrap().1[0].bytes, prior_bytes);
        assert_eq!(fake.staged[0].bytes, candidate_bytes);
        assert_eq!(
            fake.authority_state
                .borrow()
                .as_ref()
                .map(|m| m.publication),
            Some(if applied { 2 } else { 1 })
        );
        assert!(matches!(
            original.resolve_unknown(&mut UnreachableAuthority, &mut fake),
            Err(StoreError::Unauthorized)
        ));
    }
}

#[test]
fn live_unknown_finalization_retains_exact_selected_bytes_before_gate_release() {
    for applied in [false, true] {
        let mut coordinator = new_coordinator(binding(), [11; 32], valid_connection());
        let mut fake = Fake::default();
        let mut prior_client = Client::new();
        prior_client.enqueue([3; 32], 0, 0, b"prior bytes").unwrap();
        let prior_stage = coordinator
            .stage(
                &prior_client,
                1,
                [1; 32],
                &mut Auth { allowed: true },
                &mut fake,
            )
            .unwrap();
        publish(
            &mut coordinator,
            prior_stage,
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
        let prior = fake.published.clone().unwrap();
        let mut candidate_client = Client::new();
        candidate_client
            .enqueue([3; 32], 0, 0, b"different candidate bytes")
            .unwrap();
        let candidate_stage = coordinator
            .stage(
                &candidate_client,
                2,
                [2; 32],
                &mut Auth { allowed: true },
                &mut fake,
            )
            .unwrap();
        let candidate = (fake.staged[0].manifest.clone(), fake.staged.clone());
        fake.unknown = true;
        fake.unknown_applied = applied;
        assert!(matches!(
            publish(
                &mut coordinator,
                candidate_stage,
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        let chosen = if applied { &candidate } else { &prior };
        fake.fail_finalize = true;
        let mut authority = Independent {
            result: Ok(Some(chosen.0.clone())),
        };
        assert!(matches!(
            coordinator.resolve_unknown(&mut authority, &mut fake),
            Err(StoreError::Backend)
        ));
        assert_eq!(fake.unresolved, Some([2; 32]));
        fake.fail_finalize = false;
        coordinator
            .resolve_unknown(&mut authority, &mut fake)
            .unwrap();
        assert_eq!(fake.unresolved, None);
        assert!(fake
            .retained
            .iter()
            .any(|p| p.0 == prior.0 && p.1[0].bytes == prior.1[0].bytes));
        assert!(fake
            .retained
            .iter()
            .any(|p| p.0 == candidate.0 && p.1[0].bytes == candidate.1[0].bytes));
        assert!(!fake.complete_delayed());
        assert!(coordinator
            .prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            )
            .is_ok());
    }
}

#[test]
fn prior_resolution_retains_unapplied_candidate_after_client_is_dropped_and_new_publish() {
    let mut coordinator = new_coordinator(binding(), [11; 32], valid_connection());
    let mut fake = Fake::default();
    let mut prior_client = Client::new();
    prior_client.enqueue([3; 32], 0, 0, b"prior bytes").unwrap();
    let p = coordinator
        .stage(
            &prior_client,
            1,
            [1; 32],
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
    publish(&mut coordinator, p, &mut Auth { allowed: true }, &mut fake).unwrap();
    let prior = fake.published.clone().unwrap();
    let candidate = {
        let mut candidate_client = Client::new();
        candidate_client
            .enqueue([3; 32], 0, 0, b"unsent unique candidate bytes")
            .unwrap();
        coordinator
            .stage(
                &candidate_client,
                2,
                [2; 32],
                &mut Auth { allowed: true },
                &mut fake,
            )
            .unwrap()
    };
    let candidate_bytes: Vec<u8> = fake
        .staged
        .iter()
        .flat_map(|c| c.bytes.iter().copied())
        .collect();
    let candidate_manifest = fake.staged[0].manifest.clone();
    fake.unknown = true;
    fake.unknown_applied = false;
    assert!(matches!(
        publish(
            &mut coordinator,
            candidate,
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
    coordinator
        .resolve_unknown(
            &mut Independent {
                result: Ok(Some(prior.0.clone())),
            },
            &mut fake,
        )
        .unwrap();
    fake.unknown = false;
    let mut next_client = Client::new();
    next_client
        .enqueue([3; 32], 0, 0, b"next distinct data")
        .unwrap();
    let next = coordinator
        .stage(
            &next_client,
            3,
            [3; 32],
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
    publish(
        &mut coordinator,
        next,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    let kept = fake
        .retained
        .iter()
        .find(|p| p.0 == candidate_manifest)
        .unwrap();
    let kept_bytes: Vec<u8> = kept
        .1
        .iter()
        .flat_map(|c| c.bytes.iter().copied())
        .collect();
    assert_eq!(kept_bytes, candidate_bytes);
    assert!(fake.retained.iter().any(|p| p.0 == prior.0));
}

#[test]
fn missing_or_damaged_candidate_keeps_gate_closed_even_when_prior_was_selected() {
    let (mut coordinator, mut fake) = setup();
    let prior = fake.published.as_ref().unwrap().0.clone();
    let candidate = stage(&coordinator, &mut fake, 2, 2);
    fake.unknown = true;
    fake.unknown_applied = false;
    assert!(matches!(
        publish(
            &mut coordinator,
            candidate,
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
    fake.staged[0].bytes[8] ^= 1;
    assert!(matches!(
        coordinator.resolve_unknown(
            &mut Independent {
                result: Ok(Some(prior))
            },
            &mut fake
        ),
        Err(StoreError::Invalid)
    ));
    assert_eq!(fake.unresolved, Some([2; 32]));
    assert!(matches!(
        coordinator.prepare(
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        ),
        Err(StoreError::Unknown)
    ));
}

#[test]
fn foreign_or_unavailable_peer_fails_before_any_remote_operation() {
    let mut wrong_peer = binding();
    wrong_peer.peer = [99; 32];
    let mut wrong_namespace = binding();
    wrong_namespace.namespace = [99; 32];
    let mut wrong_generation = binding();
    wrong_generation.grant_generation += 1;
    let mut wrong_scope = binding();
    wrong_scope.grant_scope = [99; 32];
    for route in [
        Some(wrong_peer),
        Some(wrong_namespace),
        Some(wrong_generation),
        Some(wrong_scope),
        None,
    ] {
        let remote = CountingRemote::default();
        let mut coordinator = new_coordinator(
            binding(),
            [11; 32],
            Connection {
                route,
                remote: remote.clone(),
            },
        );
        let mut fake = Fake::default();
        let candidate = stage(&coordinator, &mut fake, 1, 1);
        publish(
            &mut coordinator,
            candidate,
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
        let prep = prepared(&coordinator, &mut fake);
        let handle = coordinator
            .handoff(
                prep,
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            )
            .unwrap();
        let mut before = [0; 32];
        let len = coordinator
            .read(
                handle,
                0,
                &mut before,
                &mut shared_authority(&fake),
                &mut fake,
            )
            .unwrap();
        assert!(matches!(
            coordinator.reconcile(handle, 0, &mut shared_authority(&fake), &mut fake),
            Err(StoreError::Unauthorized | StoreError::Backend)
        ));
        assert_eq!(
            (
                remote.opened.get(),
                remote.heads.get(),
                remote.reads.get(),
                remote.stages.get(),
                remote.commits.get()
            ),
            (0, 0, 0, 0, 0)
        );
        let mut after = [0; 32];
        assert_eq!(
            coordinator.read(
                handle,
                0,
                &mut after,
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Ok(len)
        );
        assert_eq!(after, before);
        assert_eq!(
            coordinator.state(handle, 0, &mut shared_authority(&fake), &mut fake),
            Ok(State::NeedsReconcile)
        );
    }
}

#[test]
fn replacement_rejects_a_foreign_checkpoint_binding() {
    let (_, fake) = setup();
    let remote = CountingRemote::default();
    let reopen = |context| {
        Coordinator::new(
            context,
            [12; 32],
            Connection {
                route: Some(binding()),
                remote: remote.clone(),
            },
            &mut shared_authority(&fake),
        )
    };
    let reject = |change: fn(&mut Binding)| {
        let mut context = binding();
        change(&mut context);
        assert!(matches!(reopen(context), Err(StoreError::Unauthorized)));
    };
    reject(|b| b.user[31] ^= 1);
    reject(|b| b.peer[31] ^= 1);
    reject(|b| b.namespace[31] ^= 1);
    reject(|b| b.volume[31] ^= 1);
    reject(|b| b.grant[31] ^= 1);
    reject(|b| b.grant_scope[31] ^= 1);
    reject(|b| b.grant_generation += 1);
    reject(|b| b.checkpoint[31] ^= 1);
    reject(|b| b.objects[0][31] ^= 1);
    reject(|b| b.revisions[0] += 1);
    // After refusal the original binding must still recover the queued edit.
    let replacement = reopen(binding()).unwrap();
    assert_head_reconciliation(replacement, fake, remote);
}

#[test]
fn replacement_requires_independent_exact_anchor_and_backend_expected_prior() {
    let mut original = new_coordinator(binding(), [11; 32], valid_connection());
    let mut fake = Fake::default();
    let mut old_client = Client::new();
    old_client
        .enqueue([3; 32], 0, 0, b"original A unique bytes")
        .unwrap();
    let candidate_a = original
        .stage(
            &old_client,
            5,
            [1; 32],
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
    publish(
        &mut original,
        candidate_a,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    let a = fake.published.clone().unwrap();
    revoke(&mut original, &mut fake).unwrap();
    let mut unavailable = Independent {
        result: Err(StoreError::Backend),
    };
    assert!(matches!(
        Coordinator::new(binding(), [12; 32], valid_connection(), &mut unavailable),
        Err(StoreError::Backend)
    ));
    let absent = new_coordinator(binding(), [12; 32], valid_connection());
    let mut new_client = Client::new();
    new_client
        .enqueue([3; 32], 0, 0, b"different replacement bytes")
        .unwrap();
    assert!(matches!(
        absent.stage(
            &new_client,
            1,
            [2; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Stale)
    ));
    assert!(fake.published.as_ref().unwrap().0 == a.0);
    assert_eq!(fake.published.as_ref().unwrap().1[0].bytes, a.1[0].bytes);
    let mut stale_manifest = a.0.clone();
    stale_manifest.publication = 4;
    let mut stale_authority = Independent {
        result: Ok(Some(stale_manifest)),
    };
    let stale = Coordinator::new(
        binding(),
        [13; 32],
        valid_connection(),
        &mut stale_authority,
    )
    .unwrap();
    assert!(matches!(
        stale.stage(
            &new_client,
            6,
            [3; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Stale)
    ));
    assert!(fake.published.as_ref().unwrap().0 == a.0);
    let mut authority = Independent {
        result: Ok(Some(a.0.clone())),
    };
    let mut replacement =
        Coordinator::new(binding(), [14; 32], valid_connection(), &mut authority).unwrap();
    assert!(matches!(
        replacement.stage(
            &new_client,
            4,
            [4; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Invalid)
    ));
    // A rewind after construction cannot satisfy the independently anchored A.
    fake.published = None;
    assert!(matches!(
        replacement.stage(
            &new_client,
            6,
            [5; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Stale)
    ));
    fake.published = Some(a.clone());
    let candidate_b = replacement
        .stage(
            &new_client,
            6,
            [6; 32],
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
    // A concurrent change after staging must be checked again atomically at publish.
    fake.published = None;
    assert!(matches!(
        publish(
            &mut replacement,
            candidate_b,
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Stale)
    ));
    fake.published = Some(a.clone());
    // The stale decision did not enter authority; the original client still
    // owns its bytes and can explicitly abort this unsubmitted stage.
    fake.abort_stage(&[6; 32]).unwrap();
    let candidate_b = replacement
        .stage(
            &new_client,
            6,
            [7; 32],
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
    publish(
        &mut replacement,
        candidate_b,
        &mut Auth { allowed: true },
        &mut fake,
    )
    .unwrap();
    assert!(fake
        .retained
        .iter()
        .any(|p| p.0 == a.0 && p.1[0].bytes == a.1[0].bytes));
    assert_ne!(fake.published.as_ref().unwrap().1[0].bytes, a.1[0].bytes);
}

#[test]
fn replacement_cannot_bypass_unresolved_backend_even_with_independent_prior() {
    let (mut original, mut fake) = setup();
    let a = fake.published.clone().unwrap();
    let candidate = stage(&original, &mut fake, 2, 2);
    fake.unknown = true;
    fake.unknown_applied = false;
    assert!(matches!(
        publish(
            &mut original,
            candidate,
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
    let mut authority = Independent {
        result: Ok(Some(a.0.clone())),
    };
    let replacement =
        Coordinator::new(binding(), [12; 32], valid_connection(), &mut authority).unwrap();
    assert!(matches!(
        replacement.stage(
            &client(),
            3,
            [3; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
    assert!(fake.published.as_ref().unwrap().0 == a.0);
    assert_eq!(fake.published.as_ref().unwrap().1[0].bytes, a.1[0].bytes);
}

fn shared_authority(fake: &Fake) -> SharedAuthority {
    SharedAuthority {
        state: fake.authority_state.clone(),
        delayed: fake.extend_delayed.clone(),
        fenced: fake.extend_fenced.clone(),
        calls: fake.extend_calls.clone(),
        unknown: false,
        applied: false,
    }
}

#[test]
fn stale_coordinator_cannot_extend_after_authority_advanced_and_backend_rewound() {
    let (mut a, mut fake) = setup();
    let x = fake.published.clone().unwrap();
    let mut current = shared_authority(&fake);
    let mut b = Coordinator::new(binding(), [12; 32], valid_connection(), &mut current).unwrap();
    let mut y_client = Client::new();
    y_client.enqueue([3; 32], 0, 0, b"distinct Y").unwrap();
    let y = a
        .stage(
            &y_client,
            2,
            [2; 32],
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
    publish(&mut a, y, &mut Auth { allowed: true }, &mut fake).unwrap();
    let y_snapshot = fake.published.clone().unwrap();
    assert_eq!(
        fake.authority_state.borrow().as_ref().unwrap().publication,
        2
    );
    // The storage provider replays X while B still holds its earlier X.
    fake.published = Some(x.clone());
    let mut z_client = Client::new();
    z_client.enqueue([3; 32], 0, 0, b"distinct Z").unwrap();
    let z = b
        .stage(
            &z_client,
            3,
            [3; 32],
            &mut Auth { allowed: true },
            &mut fake,
        )
        .unwrap();
    assert!(matches!(
        publish(&mut b, z, &mut Auth { allowed: true }, &mut fake),
        Err(StoreError::Stale)
    ));
    assert_eq!(fake.unresolved, Some([3; 32]));
    assert_eq!(
        fake.authority_state.borrow().as_ref().unwrap().publication,
        2
    );
    assert!(fake.published.as_ref().unwrap().0 == x.0);
    assert!(fake
        .retained
        .iter()
        .any(|p| p.0 == y_snapshot.0 && p.1[0].bytes == y_snapshot.1[0].bytes));
    let mut live_authority = shared_authority(&fake);
    let replacement =
        Coordinator::new(binding(), [13; 32], valid_connection(), &mut live_authority).unwrap();
    assert!(matches!(
        replacement.stage(
            &client(),
            4,
            [4; 32],
            &mut Auth { allowed: true },
            &mut fake
        ),
        Err(StoreError::Unknown)
    ));
}

#[test]
fn lost_extend_reply_is_fenced_and_resolved_without_repeat_across_replacement() {
    for applied in [false, true] {
        let (mut coordinator, mut fake) = setup();
        let prior = fake.published.clone().unwrap();
        let mut candidate_client = Client::new();
        candidate_client
            .enqueue([3; 32], 0, 0, b"distinct pending Y")
            .unwrap();
        let candidate = coordinator
            .stage(
                &candidate_client,
                2,
                [2; 32],
                &mut Auth { allowed: true },
                &mut fake,
            )
            .unwrap();
        let candidate_snapshot = (fake.staged[0].manifest.clone(), fake.staged.clone());
        fake.unknown = true;
        fake.unknown_applied = applied;
        let calls = fake.extend_calls.get();
        assert!(matches!(
            publish(
                &mut coordinator,
                candidate,
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        assert_eq!(fake.extend_calls.get(), calls + 1);
        // Backend still contains prior; authoritative anchor might already be Y.
        assert!(fake.published.as_ref().unwrap().0 == prior.0);
        let mut independent = shared_authority(&fake);
        let replacement =
            Coordinator::new(binding(), [12; 32], valid_connection(), &mut independent).unwrap();
        assert!(matches!(
            replacement.stage(
                &client(),
                3,
                [3; 32],
                &mut Auth { allowed: true },
                &mut fake
            ),
            Err(StoreError::Unknown)
        ));
        coordinator
            .resolve_unknown(&mut independent, &mut fake)
            .unwrap();
        assert_eq!(fake.extend_calls.get(), calls + 1);
        assert!(!fake.complete_delayed_extend());
        let selected = if applied { &candidate_snapshot } else { &prior };
        assert!(fake.published.as_ref().unwrap().0 == selected.0);
        assert_eq!(
            fake.published.as_ref().unwrap().1[0].bytes,
            selected.1[0].bytes
        );
        assert!(fake
            .retained
            .iter()
            .any(|p| p.0 == candidate_snapshot.0 && p.1[0].bytes == candidate_snapshot.1[0].bytes));
        assert!(fake
            .retained
            .iter()
            .any(|p| p.0 == prior.0 && p.1[0].bytes == prior.1[0].bytes));
    }
}

/// How the independent value moves from X to Y in B's option 1 matrix.
#[derive(Clone, Copy, Debug)]
enum Advance {
    Plain,
    LostExtend,
    Replacement,
}
fn distinct(bytes: &[u8]) -> Client {
    let mut client = Client::new();
    client.enqueue([3; 32], 0, 0, bytes).unwrap();
    client
}
/// A, or a replacement for A, advances the independent value from X to Y; the
/// provider then serves X again. A lost extend reply leaves the backend at X.
fn advance_to_y(
    a: &mut Coordinator<Connection>,
    fake: &mut Fake,
    x: &(Manifest, Vec<Chunk>),
    how: Advance,
) -> Manifest {
    let mut replacement;
    let writer = match how {
        Advance::Replacement => {
            replacement = Coordinator::new(
                binding(),
                [13; 32],
                valid_connection(),
                &mut shared_authority(fake),
            )
            .unwrap();
            &mut replacement
        }
        _ => a,
    };
    let y = writer
        .stage(
            &distinct(b"distinct Y"),
            2,
            [2; 32],
            &mut Auth { allowed: true },
            fake,
        )
        .unwrap();
    let y_manifest = fake.staged[0].manifest.clone();
    if let Advance::LostExtend = how {
        fake.unknown = true;
        fake.unknown_applied = true;
    }
    let result = publish(writer, y, &mut Auth { allowed: true }, fake);
    fake.unknown = false;
    let expected = match how {
        Advance::LostExtend => Err(StoreError::Unknown),
        _ => Ok(()),
    };
    assert_eq!(result, expected, "{how:?}");
    assert!(fake.authority_state.borrow().as_ref() == Some(&y_manifest));
    fake.published = Some(x.clone());
    y_manifest
}
fn y_recoverable(fake: &mut Fake, y: &Manifest) -> bool {
    let staged = (y.clone(), fake.staged.clone());
    let snapshots: Vec<_> = fake.retained.iter().cloned().chain([staged]).collect();
    snapshots
        .iter()
        .any(|s| s.0 == *y && fake.snapshot_valid(s))
}
/// The stale coordinator cannot publish Z over Y, and Y stays recoverable.
/// After a lost extend reply the backend gate refuses staging, which is what
/// keeps the staged Y intact; otherwise staging succeeds and publication is
/// Stale at the compare-and-extend.
fn assert_z_never_published(
    b: &mut Coordinator<Connection>,
    fake: &mut Fake,
    y: &Manifest,
    how: Advance,
) {
    let staged = b.stage(
        &distinct(b"distinct Z"),
        3,
        [3; 32],
        &mut Auth { allowed: true },
        fake,
    );
    match how {
        Advance::LostExtend => assert!(matches!(staged, Err(StoreError::Unknown))),
        _ => {
            let z = staged.unwrap();
            assert_eq!(
                publish(b, z, &mut Auth { allowed: true }, fake),
                Err(StoreError::Stale)
            );
        }
    }
    assert!(fake.authority_state.borrow().as_ref() == Some(y));
    assert!(fake.published.as_ref().is_none_or(|p| p.0.publication != 3));
    assert!(y_recoverable(fake, y));
}
fn assert_no_remote_operation(remote: &CountingRemote) {
    assert_eq!(
        (
            remote.opened.get(),
            remote.heads.get(),
            remote.reads.get(),
            remote.stages.get(),
            remote.commits.get(),
            remote.closes.get()
        ),
        (0, 0, 0, 0, 0, 0)
    );
}
fn coordinator_b(fake: &Fake, remote: &CountingRemote) -> Coordinator<Connection> {
    Coordinator::new(
        binding(),
        [12; 32],
        Connection {
            route: Some(binding()),
            remote: remote.clone(),
        },
        &mut shared_authority(fake),
    )
    .unwrap()
}

/// B option 1, variant 1: B prepares X, A advances to Y, the backend is rewound
/// to X, then B hands off.
#[test]
fn variant_1_stale_prepared_restore_is_never_handed_off() {
    for how in [Advance::Plain, Advance::LostExtend, Advance::Replacement] {
        let (mut a, mut fake) = setup();
        let x = fake.published.clone().unwrap();
        let remote = CountingRemote::default();
        let mut b = coordinator_b(&fake, &remote);
        let prep = prepared(&b, &mut fake);
        let y = advance_to_y(&mut a, &mut fake, &x, how);
        assert!(
            matches!(
                b.handoff(
                    prep,
                    &mut Auth { allowed: true },
                    &mut shared_authority(&fake),
                    &mut fake,
                ),
                Err(StoreError::Stale)
            ),
            "{how:?}"
        );
        assert!(matches!(
            b.prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Err(StoreError::Stale)
        ));
        // A coordinator started after the rewind reads Y independently and
        // receives no handle while the backend serves X.
        let fresh = Coordinator::new(
            binding(),
            [14; 32],
            valid_connection(),
            &mut shared_authority(&fake),
        )
        .unwrap();
        assert!(matches!(
            fresh.prepare(
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            ),
            Err(StoreError::Stale)
        ));
        assert_no_remote_operation(&remote);
        assert_z_never_published(&mut b, &mut fake, &y, how);
        assert_eq!(outside_effects(), 0);
    }
}

/// B option 1, variant 2: B already holds an X handle when A advances to Y and
/// the backend is rewound to X.
#[test]
fn variant_2_stale_handle_exposes_no_bytes_and_no_remote_operation() {
    for how in [Advance::Plain, Advance::LostExtend, Advance::Replacement] {
        let (mut a, mut fake) = setup();
        let x = fake.published.clone().unwrap();
        let remote = CountingRemote::default();
        let mut b = coordinator_b(&fake, &remote);
        let prep = prepared(&b, &mut fake);
        let handle = b
            .handoff(
                prep,
                &mut Auth { allowed: true },
                &mut shared_authority(&fake),
                &mut fake,
            )
            .unwrap();
        // Condition 4: an unavailable authority denies before any effect.
        let mut out = [0u8; 32];
        let unavailable = || Independent {
            result: Err(StoreError::Backend),
        };
        assert_eq!(
            b.read(handle, 0, &mut out, &mut unavailable(), &mut fake),
            Err(StoreError::Backend)
        );
        assert!(matches!(
            b.reconcile(handle, 0, &mut unavailable(), &mut fake),
            Err(StoreError::Backend)
        ));
        assert_eq!(out, [0; 32]);
        assert_no_remote_operation(&remote);
        // Condition (b): the backend no longer holds B's own value while the
        // independent value is unchanged.
        let mut swapped = x.clone();
        swapped.0.publication = 9;
        fake.published = Some(swapped);
        assert_eq!(
            b.read(handle, 0, &mut out, &mut shared_authority(&fake), &mut fake),
            Err(StoreError::Stale)
        );
        fake.published = Some(x.clone());

        let y = advance_to_y(&mut a, &mut fake, &x, how);
        assert_eq!(
            b.read(handle, 0, &mut out, &mut shared_authority(&fake), &mut fake),
            Err(StoreError::Stale),
            "{how:?}"
        );
        assert_eq!(out, [0; 32]);
        assert_eq!(
            b.state(handle, 0, &mut shared_authority(&fake), &mut fake),
            Err(StoreError::Stale)
        );
        assert!(matches!(
            b.reconcile(handle, 0, &mut shared_authority(&fake), &mut fake),
            Err(StoreError::Stale)
        ));
        assert_no_remote_operation(&remote);
        assert_z_never_published(&mut b, &mut fake, &y, how);
        assert_eq!(outside_effects(), 0);
    }
}

/// The option 1 predicate is value-only: two coordinators bound to the same
/// independent value both receive handles until one of them advances it. This
/// pins current behaviour; whether condition 1(a) also requires holder state
/// is an open question to B on #628.
#[test]
fn coordinators_at_the_same_value_both_receive_handles_until_one_advances() {
    let (mut a, mut fake) = setup();
    let remote = CountingRemote::default();
    let mut b = coordinator_b(&fake, &remote);
    let prep_a = prepared(&a, &mut fake);
    let handle_a = a
        .handoff(
            prep_a,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .unwrap();
    let prep_b = prepared(&b, &mut fake);
    let handle_b = b
        .handoff(
            prep_b,
            &mut Auth { allowed: true },
            &mut shared_authority(&fake),
            &mut fake,
        )
        .unwrap();
    let mut out = [0u8; 32];
    assert_eq!(
        a.read(
            handle_a,
            0,
            &mut out,
            &mut shared_authority(&fake),
            &mut fake
        ),
        Ok(16)
    );
    assert_eq!(
        b.read(
            handle_b,
            0,
            &mut out,
            &mut shared_authority(&fake),
            &mut fake
        ),
        Ok(16)
    );
    let x = fake.published.clone().unwrap();
    advance_to_y(&mut a, &mut fake, &x, Advance::Plain);
    fake.published = None;
    assert!(b
        .read(
            handle_b,
            0,
            &mut out,
            &mut shared_authority(&fake),
            &mut fake
        )
        .is_err());
}

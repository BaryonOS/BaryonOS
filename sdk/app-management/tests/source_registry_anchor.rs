//! Host-only state machine: authentication, storage and anchor I/O are fixtures.
use app_package_core::{
    abi_version, Manifest, SourceId, SourceRecord, SourceRegistry, SourceStatus, TrustAnchors,
    TrustReject, MANIFEST_LEN,
};
use nieuw_os_sdk_app_management::{
    catalog::{CatalogChange, CatalogEntry},
    installer::{InstallRequest, Installer, InstallerError},
    journal::{slot_len, Journal, JournalMedia, MediaError},
    protocol::UploadAction,
    store::{
        ArtifactDescriptor, ArtifactRef, ArtifactWriter, StoreError, TransactionKey,
        TransactionOutcome,
    },
};
use sha2::{Digest, Sha256};
use update_core::anchor::{chain_after, genesis_chain, instance};

const DOMAIN: u8 = 2;
type Hash = [u8; 32];

#[derive(Clone)]
struct Snapshot {
    domain: u8,
    instance: Hash,
    prev: Hash,
    records: Vec<SourceRecord>,
    authenticated: bool, // Test fixture, not a MAC or signature.
}
impl Snapshot {
    fn digest(&self) -> Hash {
        let mut h = Sha256::new();
        h.update(b"TEST-SOURCE-SNAPSHOT-1");
        h.update([self.domain]);
        h.update(self.instance);
        h.update(self.prev);
        h.update((self.records.len() as u64).to_le_bytes());
        for r in &self.records {
            h.update(r.id.as_bytes());
            h.update(r.anchors.ed25519);
            h.update(r.anchors.mldsa65);
            h.update(r.generation.to_le_bytes());
            h.update([match r.state {
                SourceStatus::Active => 1,
                SourceStatus::Revoked => 2,
            }]);
        }
        h.finalize().into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Accepted,
    Closed,
    RateLimited,
}

struct Model {
    chain: Hash,
    instance: Hash,
    disk: Option<Snapshot>,
    published: Option<Vec<SourceRecord>>,
    budget: u32,
    closed: bool,
    // Evidence that no extend was submitted, bound to the exact intended candidate.
    known_unsubmitted: Option<Hash>,
    pending_revoke: Option<(SourceRecord, Hash)>,
}
impl Model {
    fn new(budget: u32) -> Self {
        // Deterministic test fixture only; this does not provision a real TPM.
        let nonce: Hash = Sha256::digest(include_bytes!("fixtures/test-v1.pkg")).into();
        let instance = instance(&[3; 32], DOMAIN, &nonce);
        Self {
            chain: genesis_chain(DOMAIN, &instance),
            instance,
            disk: None,
            published: None,
            budget,
            closed: true,
            known_unsubmitted: None,
            pending_revoke: None,
        }
    }
    fn candidate(&self, records: Vec<SourceRecord>) -> Snapshot {
        Snapshot {
            domain: DOMAIN,
            instance: self.instance,
            prev: self.chain,
            records,
            authenticated: true,
        }
    }
    // A successful readback is represented by retaining the exact fixture snapshot.
    fn write(&mut self, s: Snapshot) {
        self.disk = Some(s);
    }
    fn extend(&mut self, s: &Snapshot) -> Outcome {
        if self.budget == 0 {
            return Outcome::RateLimited;
        }
        if s.prev != self.chain {
            self.closed = true;
            return Outcome::Closed;
        }
        self.budget -= 1;
        self.chain = chain_after(DOMAIN, &s.prev, &s.digest());
        Outcome::Accepted
    }
    fn valid_transition(&self, next: &[SourceRecord]) -> bool {
        let Some(current) = &self.published else {
            return true;
        };
        current.iter().all(|old| {
            next.iter().find(|new| new.id == old.id).is_some_and(|new| {
                if old == new {
                    return true;
                }
                old.state == SourceStatus::Active
                    && old.generation.checked_add(1) == Some(new.generation)
                    && match new.state {
                        SourceStatus::Active => new.anchors != old.anchors,
                        SourceStatus::Revoked => new.anchors == old.anchors,
                    }
            })
        }) && next
            .iter()
            .filter(|new| !current.iter().any(|old| old.id == new.id))
            .all(|new| new.generation == 1 && new.state == SourceStatus::Active)
            && next.iter().filter(|new| !current.contains(new)).count() == 1
    }
    fn commit(&mut self, s: Snapshot, revoke: bool, lose_reply: bool) -> Outcome {
        // A closed model with any stored or published snapshot is fenced until
        // recovery, including a first commit whose reply was lost.
        if self.closed && (self.published.is_some() || self.disk.is_some()) {
            return Outcome::Closed;
        }
        if !s.authenticated
            || s.domain != DOMAIN
            || s.instance != self.instance
            || SourceRegistry::from_snapshot(&s.records).is_err()
            || s.prev != self.chain
            || !self.valid_transition(&s.records)
            || (self.published.is_some()
                && revoke
                    != s.records.iter().any(|new| {
                        new.state == SourceStatus::Revoked
                            && self
                                .published
                                .as_ref()
                                .unwrap()
                                .iter()
                                .any(|old| old.id == new.id && old.state == SourceStatus::Active)
                    }))
        {
            return Outcome::Closed;
        }
        if self.budget == 0 {
            return Outcome::RateLimited;
        }
        if revoke {
            let target = self.published.as_ref().and_then(|current| {
                s.records.iter().find(|new| {
                    new.state == SourceStatus::Revoked
                        && current
                            .iter()
                            .any(|old| old.id == new.id && old.state == SourceStatus::Active)
                })
            });
            let Some(target) = target else {
                return Outcome::Closed;
            };
            self.closed = true;
            self.pending_revoke = Some((*target, s.digest()));
        }
        self.write(s.clone());
        self.known_unsubmitted = None;
        if self.extend(&s) != Outcome::Accepted {
            return Outcome::Closed;
        }
        if lose_reply {
            self.closed = true;
            return Outcome::Closed;
        }
        self.published = Some(s.records);
        self.pending_revoke = None;
        self.closed = false;
        Outcome::Accepted
    }
    fn recover(&mut self) -> Outcome {
        self.closed = true;
        let Some(s) = self.disk.clone() else {
            return Outcome::Closed;
        };
        if !s.authenticated
            || s.domain != DOMAIN
            || s.instance != self.instance
            || SourceRegistry::from_snapshot(&s.records).is_err()
        {
            return Outcome::Closed;
        }
        if self
            .pending_revoke
            .is_some_and(|(target, digest)| !s.records.contains(&target) || s.digest() != digest)
        {
            return Outcome::Closed;
        }
        let after = chain_after(DOMAIN, &s.prev, &s.digest());
        if self.chain == s.prev {
            if self.known_unsubmitted != Some(s.digest()) {
                return Outcome::Closed;
            }
            self.known_unsubmitted = None;
            if self.extend(&s) != Outcome::Accepted {
                return Outcome::Closed;
            }
        } else if self.chain != after {
            return Outcome::Closed;
        }
        self.published = Some(s.records);
        self.pending_revoke = None;
        self.closed = false;
        Outcome::Accepted
    }
    fn accepts(&self, id: SourceId, generation: u32) -> bool {
        !self.closed
            && self.published.as_ref().is_some_and(|records| {
                records.iter().any(|r| {
                    r.id == id && r.generation == generation && r.state == SourceStatus::Active
                })
            })
    }
}

fn record() -> SourceRecord {
    SourceRecord {
        id: SourceId::from_bytes([1; 32]),
        anchors: TrustAnchors {
            ed25519: *include_bytes!("fixtures/test-ed25519.bin"),
            mldsa65: *include_bytes!("fixtures/test-mldsa65.bin"),
        },
        generation: 1,
        state: SourceStatus::Active,
    }
}
fn installed() -> Model {
    let mut m = Model::new(4);
    let s = m.candidate(vec![record()]);
    assert_eq!(m.commit(s, false, false), Outcome::Accepted);
    m
}
fn revoked() -> SourceRecord {
    let mut registry = SourceRegistry::from_snapshot(&[record()]).unwrap();
    registry.revoke(record().id, 1).unwrap();
    let mut out = [record()];
    assert_eq!(registry.export_snapshot(&mut out), Ok(1));
    out[0]
}

#[test]
fn crash_cuts_reconcile_once_without_acknowledging_early() {
    let mut m = installed();
    let s = m.candidate(vec![revoked()]);
    m.closed = true; // revoke closes the source before durable work
    m.pending_revoke = Some((revoked(), s.digest()));
    m.write(s.clone()); // A1, no ACK yet
    m.known_unsubmitted = Some(s.digest()); // fixture proves this candidate was not submitted
    assert!(!m.accepts(record().id, 1));
    assert_eq!(m.recover(), Outcome::Accepted); // roll forward once
    assert!(!m.accepts(record().id, 1));
    let chain = m.chain;
    assert_eq!(m.recover(), Outcome::Accepted);
    assert_eq!(chain, m.chain);
    assert_eq!(m.published.as_ref().unwrap()[0], revoked());
}

#[test]
fn known_unsubmitted_evidence_extends_only_the_intended_candidate() {
    // A non-revoke intent, so no pending-revoke fence applies: only the
    // evidence binding decides which stored candidate may be extended.
    let mut m = installed();
    let intended = m.candidate(vec![record(), second_record()]);
    m.closed = true;
    m.write(intended.clone());
    m.known_unsubmitted = Some(intended.digest());

    // A second authenticated candidate under the same predecessor replaces it.
    let other = m.candidate(vec![SourceRecord {
        anchors: second_record().anchors,
        generation: 2,
        ..record()
    }]);
    assert_eq!(other.prev, intended.prev);
    assert_ne!(other.digest(), intended.digest());
    m.write(other);
    let (chain, budget) = (m.chain, m.budget);
    assert_eq!(m.recover(), Outcome::Closed);
    assert_eq!((m.chain, m.budget), (chain, budget));
    assert!(!m.accepts(record().id, 1) && !m.accepts(record().id, 2));

    // The intended candidate is still extended exactly once.
    m.write(intended);
    assert_eq!(m.recover(), Outcome::Accepted);
    assert_eq!(m.budget, budget - 1);
    assert!(m.accepts(record().id, 1) && m.accepts(second_record().id, 1));
    assert_eq!(m.known_unsubmitted, None);
}

#[test]
fn uncertain_extend_never_retries_and_reconciles_exact_candidate() {
    let mut m = installed();
    let s = m.candidate(vec![revoked()]);
    assert_eq!(m.commit(s, true, true), Outcome::Closed);
    assert!(!m.accepts(record().id, 1));
    let (chain, budget) = (m.chain, m.budget);
    assert_eq!(m.recover(), Outcome::Accepted);
    assert_eq!((m.chain, m.budget), (chain, budget));
    assert!(!m.accepts(record().id, 1));
}

#[test]
fn stale_foreign_and_unauthenticated_snapshots_fail_closed() {
    let mut m = installed();
    let old = m.disk.clone().unwrap();
    let s = m.candidate(vec![revoked()]);
    assert_eq!(m.commit(s, true, false), Outcome::Accepted);
    m.disk = Some(old);
    assert_eq!(m.recover(), Outcome::Closed);
    assert!(!m.accepts(record().id, 1));
    let mut foreign = m.candidate(vec![record()]);
    foreign.instance[0] ^= 1;
    m.write(foreign);
    assert_eq!(m.recover(), Outcome::Closed);
    let mut corrupt = m.candidate(vec![record()]);
    corrupt.authenticated = false;
    m.write(corrupt);
    assert_eq!(m.recover(), Outcome::Closed);
}

#[test]
fn exhausted_budget_keeps_confirmed_registry_readable() {
    let mut m = installed();
    m.budget = 0;
    let s = m.candidate(vec![revoked()]);
    assert_eq!(m.commit(s, true, false), Outcome::RateLimited);
    assert!(m.accepts(record().id, 1));
}

#[test]
fn full_snapshot_is_bound_and_cross_domain_substitution_fails() {
    let m = installed();
    let s = m.disk.unwrap();
    let original = s.digest();
    let mut changed = s.clone();
    changed.records[0].anchors.mldsa65[0] ^= 1;
    assert_ne!(original, changed.digest());
    changed = s.clone();
    changed.records[0].state = SourceStatus::Revoked;
    assert_ne!(original, changed.digest());
    assert_ne!(
        chain_after(DOMAIN, &s.prev, &original),
        chain_after(1, &s.prev, &original)
    );
}

#[test]
fn missing_torn_and_invalid_candidates_never_become_authority() {
    let mut m = Model::new(4);
    assert_eq!(m.recover(), Outcome::Closed);
    let old = installed();
    let confirmed = old.disk.clone().unwrap();
    let mut m = old;
    let mut torn = m.candidate(vec![revoked()]);
    torn.authenticated = false;
    m.write(torn);
    assert_eq!(m.recover(), Outcome::Closed);
    // An independently retained authenticated old copy can be recovered only
    // while the authoritative chain still matches it.
    m.write(confirmed);
    assert_eq!(m.recover(), Outcome::Accepted);
    assert!(m.accepts(record().id, 1));
    let mut invalid = m.candidate(vec![record()]);
    invalid.records[0].generation = 0;
    assert_eq!(m.commit(invalid, false, false), Outcome::Closed);
    assert!(m.accepts(record().id, 1));
}

#[test]
fn mutation_generation_and_tombstone_are_preserved_through_recovery() {
    let mut registry = SourceRegistry::from_snapshot(&[record()]).unwrap();
    assert!(registry.revoke(record().id, 2).is_err());
    registry.revoke(record().id, 1).unwrap();
    assert!(registry.add(record().id, record().anchors).is_err());
    let mut records = [record()];
    registry.export_snapshot(&mut records).unwrap();
    let mut m = installed();
    let s = m.candidate(records.to_vec());
    assert_eq!(m.commit(s, true, false), Outcome::Accepted);
    assert_eq!(m.recover(), Outcome::Accepted);
    assert_eq!(m.published.unwrap()[0], records[0]);
}

#[test]
fn changed_domain_and_stray_extend_cannot_restore_old_snapshot() {
    let mut m = installed();
    let mut foreign = m.disk.clone().unwrap();
    foreign.domain = 1;
    m.write(foreign);
    assert_eq!(m.recover(), Outcome::Closed);
    let mut m = installed();
    m.chain = chain_after(DOMAIN, &m.chain, &[9; 32]);
    assert_eq!(m.recover(), Outcome::Closed);
    assert!(!m.accepts(record().id, 1));
}

#[test]
fn unknown_unsettled_extend_never_retries_or_reopens_revoke() {
    let mut m = installed();
    let s = m.candidate(vec![revoked()]);
    m.closed = true;
    m.pending_revoke = Some((revoked(), s.digest()));
    m.write(s); // request status is unknown; chain has not advanced yet
    m.budget -= 1; // uncertain submissions consume the fixture budget
    let (chain, budget) = (m.chain, m.budget);
    assert_eq!(m.recover(), Outcome::Closed);
    assert_eq!((m.chain, m.budget), (chain, budget));
    assert!(!m.accepts(record().id, 1));
}

#[test]
fn transition_and_predecessor_checks_preserve_confirmed_snapshot() {
    let mut m = installed();
    let old = m.disk.clone().unwrap().digest();
    let mut forged = m.candidate(vec![]); // removing an occupied slot is forbidden
    assert_eq!(m.commit(forged.clone(), true, false), Outcome::Closed);
    assert_eq!(m.disk.as_ref().unwrap().digest(), old);
    assert!(m.accepts(record().id, 1));
    forged = m.candidate(vec![revoked()]);
    forged.prev[0] ^= 1;
    assert_eq!(m.commit(forged, true, false), Outcome::Closed);
    assert_eq!(m.disk.as_ref().unwrap().digest(), old);
    assert!(m.accepts(record().id, 1));
    let mut bad = revoked();
    bad.generation += 1;
    let s = m.candidate(vec![bad]);
    assert_eq!(m.commit(s, true, false), Outcome::Closed);
    assert_eq!(m.disk.as_ref().unwrap().digest(), old);
}

#[test]
fn pending_revoke_does_not_reopen_confirmed_old_snapshot() {
    let mut m = installed();
    m.closed = true;
    m.pending_revoke = Some((revoked(), m.candidate(vec![revoked()]).digest()));
    assert_eq!(m.recover(), Outcome::Closed);
    assert!(!m.accepts(record().id, 1));
}

#[test]
fn lost_first_commit_reply_fences_further_commits_until_recovery() {
    let mut m = Model::new(4);
    let first = m.candidate(vec![record()]);
    assert_eq!(m.commit(first.clone(), false, true), Outcome::Closed);
    assert!(m.published.is_none());
    let (disk, chain, budget) = (m.disk.as_ref().map(Snapshot::digest), m.chain, m.budget);
    let mut other = record();
    other.id = SourceId::from_bytes([2; 32]);
    let second = m.candidate(vec![other]);
    assert_eq!(m.commit(second, false, false), Outcome::Closed);
    assert_eq!(
        (m.disk.as_ref().map(Snapshot::digest), m.chain, m.budget),
        (disk, chain, budget)
    );
    assert!(!m.accepts(record().id, 1));
    assert_eq!(m.recover(), Outcome::Accepted);
    assert_eq!(m.chain, chain);
    assert_eq!(m.published.as_ref().unwrap(), &first.records);
    assert!(m.accepts(record().id, 1));
}

fn second_record() -> SourceRecord {
    SourceRecord {
        id: SourceId::from_bytes([2; 32]),
        anchors: TrustAnchors {
            ed25519: *include_bytes!("fixtures/alternate-ed25519.bin"),
            mldsa65: *include_bytes!("fixtures/alternate-mldsa65.bin"),
        },
        generation: 1,
        state: SourceStatus::Active,
    }
}

#[test]
fn pending_revoke_recovers_only_the_target_with_other_sources_active() {
    let mut m = installed();
    let second = second_record();
    let add = m.candidate(vec![record(), second]);
    assert_eq!(m.commit(add, false, false), Outcome::Accepted);
    let revoke = m.candidate(vec![revoked(), second]);
    assert_eq!(m.commit(revoke, true, true), Outcome::Closed);
    assert!(!m.accepts(record().id, 1));
    assert_eq!(m.recover(), Outcome::Accepted);
    assert!(!m.accepts(record().id, 1));
    assert!(m.accepts(second.id, 1));
}

#[test]
fn pending_revoke_refuses_a_snapshot_that_revokes_the_wrong_source() {
    let mut m = installed();
    let second = second_record();
    let add = m.candidate(vec![record(), second]);
    assert_eq!(m.commit(add, false, false), Outcome::Accepted);
    let revoke = m.candidate(vec![revoked(), second]);
    assert_eq!(m.commit(revoke.clone(), true, true), Outcome::Closed);

    // Simulate an authenticated candidate and matching anchor for the wrong
    // target. Even this coherent pair cannot clear A's pending revoke fence.
    let mut wrong = revoke;
    wrong.records = vec![
        record(),
        SourceRecord {
            state: SourceStatus::Revoked,
            generation: 2,
            ..second
        },
    ];
    m.chain = chain_after(DOMAIN, &wrong.prev, &wrong.digest());
    m.write(wrong);
    let (chain, budget) = (m.chain, m.budget);
    assert_eq!(m.recover(), Outcome::Closed);
    assert_eq!((m.chain, m.budget), (chain, budget));
    assert!(!m.accepts(record().id, 1));
    assert!(!m.accepts(second.id, 1));
}

#[test]
fn pending_revoke_refuses_a_tombstone_with_the_wrong_generation() {
    let mut m = installed();
    let second = second_record();
    let add = m.candidate(vec![record(), second]);
    assert_eq!(m.commit(add, false, false), Outcome::Accepted);
    let revoke = m.candidate(vec![revoked(), second]);
    assert_eq!(m.commit(revoke.clone(), true, true), Outcome::Closed);

    let mut wrong = revoke;
    wrong.records[0].generation += 1;
    m.chain = chain_after(DOMAIN, &wrong.prev, &wrong.digest());
    m.write(wrong);
    assert_eq!(m.recover(), Outcome::Closed);
    assert!(!m.accepts(record().id, 1));
    assert!(!m.accepts(second.id, 1));
}

#[test]
fn pending_revoke_refuses_unintended_changes_to_another_source() {
    let mut m = installed();
    let second = second_record();
    let add = m.candidate(vec![record(), second]);
    assert_eq!(m.commit(add, false, false), Outcome::Accepted);
    let revoke = m.candidate(vec![revoked(), second]);
    assert_eq!(m.commit(revoke.clone(), true, true), Outcome::Closed);

    // Even an authenticated fixture candidate with a matching chain cannot
    // publish a different B record under A's pending revocation intent.
    let mut wrong = revoke;
    wrong.records[1].generation += 1;
    m.chain = chain_after(DOMAIN, &wrong.prev, &wrong.digest());
    m.write(wrong);
    assert_eq!(m.recover(), Outcome::Closed);
    assert!(!m.accepts(record().id, 1));
    assert!(!m.accepts(second.id, 2));
}

// A02-T2 (b): a test-only adapter gate between the anchored model and the
// installer. A real adapter API in `src/` is a separate change with B review.

const V1: &[u8] = include_bytes!("fixtures/test-v1.pkg");
const T1: &[u8] = include_bytes!("fixtures/alternate-v1.pkg");
const EPOCH: u64 = 7;

impl Model {
    /// B0: rebuilds the registry from the published snapshot and returns it only
    /// when that snapshot's digest is the one the anchored chain head commits to.
    fn anchored_registry(&self) -> Option<SourceRegistry> {
        let (published, disk) = (self.published.as_ref()?, self.disk.as_ref()?);
        let registry = SourceRegistry::from_snapshot(published).ok()?;
        let mut records = published.clone();
        let count = registry.export_snapshot(&mut records).ok()?;
        records.truncate(count);
        let rebuilt = Snapshot {
            domain: DOMAIN,
            instance: self.instance,
            prev: disk.prev,
            records,
            authenticated: true,
        };
        (chain_after(DOMAIN, &disk.prev, &rebuilt.digest()) == self.chain).then_some(registry)
    }
    fn reject(&self, id: SourceId) -> TrustReject {
        match self
            .published
            .as_ref()
            .and_then(|records| records.iter().find(|r| r.id == id))
        {
            None => TrustReject::UnknownSource,
            Some(r) if r.state == SourceStatus::Revoked => TrustReject::RevokedSource,
            Some(_) => TrustReject::StaleSourceGeneration,
        }
    }
}

struct Media {
    slots: [Vec<u8>; 2],
    writes: usize,
}
impl Media {
    fn formatted() -> Self {
        let mut media = Self {
            slots: [vec![0; slot_len(2)], vec![0; slot_len(2)]],
            writes: 0,
        };
        Journal::new().format(&mut media).unwrap();
        media
    }
}
impl JournalMedia for Media {
    fn read(&mut self, slot: usize, offset: usize, out: &mut [u8]) -> Result<(), MediaError> {
        out.copy_from_slice(&self.slots[slot][offset..offset + out.len()]);
        Ok(())
    }
    fn write(&mut self, slot: usize, offset: usize, data: &[u8]) -> Result<(), MediaError> {
        self.writes += 1;
        self.slots[slot][offset..offset + data.len()].copy_from_slice(data);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), MediaError> {
        Ok(())
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}
impl ArtifactWriter for Writer {
    fn begin(&mut self, _: TransactionKey, _: &ArtifactDescriptor) -> Result<(), StoreError> {
        self.bytes.clear();
        Ok(())
    }
    fn write_chunk(
        &mut self,
        _: TransactionKey,
        offset: u64,
        data: &[u8],
    ) -> Result<u64, StoreError> {
        assert_eq!(offset as usize, self.bytes.len());
        self.bytes.extend_from_slice(data);
        Ok(self.bytes.len() as u64)
    }
    fn commit(
        &mut self,
        _: TransactionKey,
        descriptor: &ArtifactDescriptor,
    ) -> Result<ArtifactRef, StoreError> {
        if Sha256::digest(&self.bytes)[..] != descriptor.sha256 {
            return Err(StoreError::Corrupt);
        }
        Ok(descriptor.reference)
    }
    fn cancel(&mut self, _: TransactionKey) -> Result<(), StoreError> {
        self.bytes.clear();
        Ok(())
    }
    fn outcome(&mut self, _: TransactionKey) -> Result<TransactionOutcome, StoreError> {
        panic!("the gate never queries or replays uncertain store work")
    }
}

#[derive(Clone, Copy)]
struct Staged {
    key: TransactionKey,
    source: SourceId,
    generation: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    Closed,
    Unanchored,
    Source(TrustReject),
    Installer(InstallerError),
}

/// `live` is the adapter's in-RAM registry; it may be stale and serves only staging.
struct Adapter {
    live: SourceRegistry,
    publish_calls: u32,
}
impl Adapter {
    fn new(model: &Model) -> Self {
        Self {
            live: model.anchored_registry().unwrap(),
            publish_calls: 0,
        }
    }
    fn refresh(&mut self, model: &Model) {
        self.live = model.anchored_registry().unwrap();
    }
    fn stage(
        &self,
        installer: &mut Installer<2>,
        writer: &mut Writer,
        package: &[u8],
        key: TransactionKey,
        source: SourceId,
        generation: u32,
    ) -> Staged {
        let manifest = Manifest::decode(package[..MANIFEST_LEN].try_into().unwrap()).unwrap();
        let request = InstallRequest {
            key,
            expected_generation: installer.generation().unwrap(),
            action: UploadAction::Install,
            source_id: source,
            source_generation: generation,
            current_abi: abi_version(1, 0),
            package,
            artifact: ArtifactDescriptor {
                reference: ArtifactRef {
                    artifact_id: [key.request_id as u8; 32],
                    immutable_generation: 1,
                },
                length: u64::from(manifest.image_length),
                sha256: manifest.image_sha256,
            },
        };
        installer.stage(&self.live, writer, request).unwrap();
        Staged {
            key,
            source,
            generation,
        }
    }
    /// `Installer::publish` runs only while the anchored model accepts the staged
    /// source identity and generation, and only with the registry rebuilt from the
    /// anchored published snapshot. A refusal leaves the transaction pending.
    fn publish(
        &mut self,
        model: &Model,
        staged: Staged,
        installer: &mut Installer<2>,
        media: &mut Media,
    ) -> Result<CatalogChange, Refusal> {
        if model.closed {
            return Err(Refusal::Closed);
        }
        let registry = model.anchored_registry().ok_or(Refusal::Unanchored)?;
        if !model.accepts(staged.source, staged.generation) {
            return Err(Refusal::Source(model.reject(staged.source)));
        }
        self.publish_calls += 1;
        installer
            .publish(&registry, media, staged.key)
            .map_err(Refusal::Installer)
    }
}

fn key(request_id: u64, service_epoch: u64) -> TransactionKey {
    TransactionKey {
        caller: 9,
        request_id,
        service_epoch,
    }
}
fn setup() -> (Installer<2>, Media, Writer) {
    let mut media = Media::formatted();
    let installer = Installer::open(&mut media, EPOCH).unwrap();
    (installer, media, Writer::default())
}
type Store = (
    [Vec<u8>; 2],
    usize,
    Result<u64, InstallerError>,
    Result<Option<CatalogEntry>, InstallerError>,
);
/// The catalogue store as persisted (journal slots and write count) and as served.
fn store(installer: &Installer<2>, media: &Media) -> Store {
    let app_id = Manifest::decode(V1[..MANIFEST_LEN].try_into().unwrap())
        .unwrap()
        .app_id;
    (
        media.slots.clone(),
        media.writes,
        installer.generation(),
        installer.lookup(app_id.as_bytes()).map(|e| e.copied()),
    )
}

#[test]
fn gate_publishes_an_accepted_source_with_the_anchored_registry() {
    let m = installed();
    let mut adapter = Adapter::new(&m);
    let (mut installer, mut media, mut writer) = setup();
    let staged = adapter.stage(
        &mut installer,
        &mut writer,
        V1,
        key(1, EPOCH),
        record().id,
        1,
    );
    adapter
        .publish(&m, staged, &mut installer, &mut media)
        .unwrap();
    assert_eq!(adapter.publish_calls, 1);
    assert_eq!(installer.generation(), Ok(2));
}

#[test]
fn b0_publish_gets_only_a_registry_bound_to_the_anchored_chain_head() {
    let m = installed();
    let registry = m
        .anchored_registry()
        .expect("published snapshot is anchored");
    let mut out = [revoked()];
    assert_eq!(registry.export_snapshot(&mut out), Ok(1));
    assert_eq!(out[0], record());

    // A stale in-RAM copy of the published records no longer matches the head.
    let mut m = installed();
    let mut adapter = Adapter::new(&m);
    let (mut installer, mut media, mut writer) = setup();
    let staged = adapter.stage(
        &mut installer,
        &mut writer,
        V1,
        key(1, EPOCH),
        record().id,
        1,
    );
    let s = m.candidate(vec![revoked()]);
    assert_eq!(m.commit(s, true, false), Outcome::Accepted);
    m.published = Some(vec![record()]);
    assert!(m.accepts(record().id, 1));
    let before = store(&installer, &media);
    assert_eq!(
        adapter.publish(&m, staged, &mut installer, &mut media),
        Err(Refusal::Unanchored)
    );
    assert_eq!(store(&installer, &media), before);

    // A chain head that moved without this snapshot refuses as well.
    let mut m = installed();
    m.chain = chain_after(DOMAIN, &m.chain, &[9; 32]);
    assert!(m.accepts(record().id, 1));
    let (mut installer, mut media, mut writer) = setup();
    let staged = adapter.stage(
        &mut installer,
        &mut writer,
        V1,
        key(1, EPOCH),
        record().id,
        1,
    );
    let before = store(&installer, &media);
    assert_eq!(
        adapter.publish(&m, staged, &mut installer, &mut media),
        Err(Refusal::Unanchored)
    );
    assert_eq!(store(&installer, &media), before);
    assert_eq!(adapter.publish_calls, 0);
}

#[test]
fn b1_lost_reply_revoke_refuses_publish_despite_a_stale_live_registry() {
    let mut m = installed();
    let mut adapter = Adapter::new(&m);
    let (mut installer, mut media, mut writer) = setup();
    let staged = adapter.stage(
        &mut installer,
        &mut writer,
        V1,
        key(1, EPOCH),
        record().id,
        1,
    );
    let s = m.candidate(vec![revoked()]);
    assert_eq!(m.commit(s, true, true), Outcome::Closed);
    // The adapter's in-RAM registry still shows S active at generation 1.
    let mut live = [revoked()];
    assert_eq!(adapter.live.export_snapshot(&mut live), Ok(1));
    assert_eq!(live[0], record());
    let before = store(&installer, &media);
    assert_eq!(
        adapter.publish(&m, staged, &mut installer, &mut media),
        Err(Refusal::Closed)
    );
    assert_eq!(store(&installer, &media), before);
    assert_eq!(m.recover(), Outcome::Accepted);
    assert_eq!(
        adapter.publish(&m, staged, &mut installer, &mut media),
        Err(Refusal::Source(TrustReject::RevokedSource))
    );
    assert_eq!(store(&installer, &media), before);
    assert_eq!(adapter.publish_calls, 0);
}

#[test]
fn b2_rotation_after_staging_is_stale_and_a_fresh_verification_publishes() {
    let mut m = installed();
    let mut adapter = Adapter::new(&m);
    let (mut installer, mut media, mut writer) = setup();
    let staged = adapter.stage(
        &mut installer,
        &mut writer,
        V1,
        key(1, EPOCH),
        record().id,
        1,
    );
    let rotated = SourceRecord {
        anchors: second_record().anchors,
        generation: 2,
        ..record()
    };
    let s = m.candidate(vec![rotated]);
    assert_eq!(m.commit(s, false, false), Outcome::Accepted);
    let before = store(&installer, &media);
    assert_eq!(
        adapter.publish(&m, staged, &mut installer, &mut media),
        Err(Refusal::Source(TrustReject::StaleSourceGeneration))
    );
    assert_eq!(store(&installer, &media), before);
    assert_eq!(adapter.publish_calls, 0);

    // Explicit reconciliation drops the refused transaction without writing.
    installer.reconcile(&mut media, EPOCH + 1).unwrap();
    assert_eq!(store(&installer, &media), before);
    adapter.refresh(&m);
    let fresh = adapter.stage(
        &mut installer,
        &mut writer,
        T1,
        key(2, EPOCH + 1),
        record().id,
        2,
    );
    adapter
        .publish(&m, fresh, &mut installer, &mut media)
        .unwrap();
    assert_eq!(adapter.publish_calls, 1);
    let app_id = Manifest::decode(T1[..MANIFEST_LEN].try_into().unwrap())
        .unwrap()
        .app_id;
    let entry = installer.lookup(app_id.as_bytes()).unwrap().unwrap();
    assert_eq!(entry.identity.source_id(), record().id.as_bytes());
    assert_eq!(entry.identity.source_generation(), 2);
}

#[test]
fn b3_recovery_to_the_fenced_candidate_refuses_s_and_publishes_independent_t() {
    let mut m = installed();
    let second = second_record();
    let add = m.candidate(vec![record(), second]);
    assert_eq!(m.commit(add, false, false), Outcome::Accepted);
    let mut adapter = Adapter::new(&m);
    let (mut s_installer, mut s_media, mut s_writer) = setup();
    let (mut t_installer, mut t_media, mut t_writer) = setup();
    let s_staged = adapter.stage(
        &mut s_installer,
        &mut s_writer,
        V1,
        key(1, EPOCH),
        record().id,
        1,
    );
    let t_staged = adapter.stage(
        &mut t_installer,
        &mut t_writer,
        T1,
        key(1, EPOCH),
        second.id,
        1,
    );
    let revoke = m.candidate(vec![revoked(), second]);
    assert_eq!(m.commit(revoke, true, true), Outcome::Closed);
    let (s_before, t_before) = (store(&s_installer, &s_media), store(&t_installer, &t_media));
    // While the outcome is unknown the fixture closes every source, T included.
    assert_eq!(
        adapter.publish(&m, t_staged, &mut t_installer, &mut t_media),
        Err(Refusal::Closed)
    );
    assert_eq!(
        adapter.publish(&m, s_staged, &mut s_installer, &mut s_media),
        Err(Refusal::Closed)
    );
    assert_eq!(m.recover(), Outcome::Accepted);
    // Only T is accepted; S, staged at the same generation, never reaches publish.
    assert!(m.accepts(second.id, 1) && !m.accepts(record().id, 1));
    assert_eq!(
        adapter.publish(&m, s_staged, &mut s_installer, &mut s_media),
        Err(Refusal::Source(TrustReject::RevokedSource))
    );
    assert_eq!(adapter.publish_calls, 0);
    assert_eq!(store(&s_installer, &s_media), s_before);
    assert_eq!(store(&t_installer, &t_media), t_before);
    adapter
        .publish(&m, t_staged, &mut t_installer, &mut t_media)
        .unwrap();
    assert_eq!(adapter.publish_calls, 1);
    let entry = t_installer
        .lookup(
            Manifest::decode(T1[..MANIFEST_LEN].try_into().unwrap())
                .unwrap()
                .app_id
                .as_bytes(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(entry.identity.source_id(), second.id.as_bytes());
}

#[test]
fn b4_confirmed_revoke_after_staging_is_refused_with_the_revoke_error() {
    let mut m = installed();
    let mut adapter = Adapter::new(&m);
    let (mut installer, mut media, mut writer) = setup();
    let staged = adapter.stage(
        &mut installer,
        &mut writer,
        V1,
        key(1, EPOCH),
        record().id,
        1,
    );
    let s = m.candidate(vec![revoked()]);
    assert_eq!(m.commit(s, true, false), Outcome::Accepted);
    let before = store(&installer, &media);
    assert_eq!(
        adapter.publish(&m, staged, &mut installer, &mut media),
        Err(Refusal::Source(TrustReject::RevokedSource))
    );
    assert_eq!(store(&installer, &media), before);
    assert_eq!(adapter.publish_calls, 0);
}

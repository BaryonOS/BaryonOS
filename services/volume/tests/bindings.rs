//! Host tests of the per-endpoint `ReadOnly` and `CreateOnly` bindings
//! (docs/implementation/VOLUME-ENDPOINT-BINDINGS.md section 7, S09 route
//! step R4) through the real in-process service. Host evidence only; the
//! native mapping is R5/R6 work.
mod common;

use common::{fill, Local, SimDisk};
use volume_core::{
    archive::{self, ArchiveV2, Sink, Source},
    client::{Client, Transport},
    quota,
    service::{self, Binding, Service, Staged},
    table::Table,
    upload,
    wire::{self, Header, SubOp},
    Status, CHUNK, DOCUMENT_APPS, MAX_LENGTH, PER_DOMAIN,
};
#[cfg(feature = "l2-install")]
use volume_core::{
    wire::{Manifest, ManifestVersion},
    NAME,
};

const EPOCH: u64 = 11;
/// Principal of every token-bound request below.
const PRINCIPAL: u64 = 10;

struct Bound<'a> {
    service: &'a mut Service,
    disk: &'a mut SimDisk,
    domain: usize,
    binding: Binding,
}

impl Transport for Bound<'_> {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        Ok(self
            .service
            .handle_bound(self.domain, self.binding, request, self.disk))
    }
}

fn bound<'a>(
    service: &'a mut Service,
    disk: &'a mut SimDisk,
    domain: usize,
    binding: Binding,
) -> Client<Bound<'a>> {
    Client::new(
        Bound {
            service,
            disk,
            domain,
            binding,
        },
        EPOCH,
        700 + 1000 * domain as u64,
    )
}

fn full<'a>(service: &'a mut Service, disk: &'a mut SimDisk, domain: usize) -> Client<Local<'a>> {
    Client::new(
        Local {
            service,
            disk,
            domain,
        },
        EPOCH,
        700 + 1000 * domain as u64,
    )
}

fn status(h: &Header) -> Status {
    Status::from_code(i64::from(h.status))
}

/// v6 request through `handle_bound`.
fn call(s: &mut Service, d: &mut SimDisk, binding: Binding, h: &Header, data: &[u8]) -> Status {
    status(&wire::header(&s.handle_bound(
        0,
        binding,
        &wire::encode(h, data),
        d,
    )))
}

/// v7 request through `handle_for_bound` (principal `PRINCIPAL`).
fn call7(
    s: &mut Service,
    d: &mut SimDisk,
    binding: Binding,
    h: &Header,
    data: &[u8],
    token: u32,
) -> (Status, u32) {
    let body = s.handle_for_bound(0, PRINCIPAL, binding, &upload::encode(h, data, token), d);
    (status(&wire::header(&body)), upload::token(&body))
}

/// Is `operation` a continuation that needs a token on the v7 path?
fn continuation(operation: u16) -> bool {
    matches!(
        operation,
        wire::APPEND | wire::COMMIT | wire::ABORT | wire::INSTALL_APPEND | wire::INSTALL_COMMIT
    )
}

fn named(operation: u16, id: u64, object: u64, revision: u64, name: &[u8]) -> (Header, Vec<u8>) {
    let mut h = Header::new(operation, id, EPOCH, object);
    h.revision = revision;
    h.length = name.len() as u32;
    h.name_length = name.len() as u32;
    (h, name.to_vec())
}

fn begin(id: u64, object: u64, revision: u64, length: usize) -> (Header, Vec<u8>) {
    let (mut h, data) = named(wire::BEGIN, id, object, revision, b"Doc");
    h.aux = length as u64;
    (h, data)
}

fn append(id: u64, object: u64, revision: u64, offset: usize, bytes: &[u8]) -> (Header, Vec<u8>) {
    let mut h = Header::new(wire::APPEND, id, EPOCH, object);
    h.revision = revision;
    h.aux = offset as u64;
    h.length = bytes.len() as u32;
    (h, bytes.to_vec())
}

fn commit(id: u64, object: u64, revision: u64, length: usize) -> (Header, Vec<u8>) {
    let mut h = Header::new(wire::COMMIT, id, EPOCH, object);
    h.revision = revision;
    h.aux = length as u64;
    (h, vec![])
}

fn abort(id: u64, object: u64, revision: u64) -> (Header, Vec<u8>) {
    let mut h = Header::new(wire::ABORT, id, EPOCH, object);
    h.revision = revision;
    (h, vec![])
}

fn plain(operation: u16, object: u64, revision: u64, aux: u64) -> (Header, Vec<u8>) {
    let mut h = Header::new(operation, 90, EPOCH, object);
    h.revision = revision;
    h.aux = aux;
    (h, vec![])
}

fn collection(index: u64, revision: u64, name: &[u8]) -> (Header, Vec<u8>) {
    let (mut h, data) = named(wire::COLLECTION, 91, 0, revision, name);
    h.aux = index;
    (h, data)
}

fn transact_delete(index: u8, expected: u64) -> (Header, Vec<u8>) {
    let mut data = [0; wire::SUBOP];
    wire::encode_subop(
        &SubOp {
            index,
            op: wire::SUB_DELETE,
            collection: 0,
            tags: 0,
            expected,
            kind: 0,
        },
        &mut data,
    );
    let mut h = Header::new(wire::TRANSACT, 92, EPOCH, 0);
    h.count = 1;
    h.length = wire::SUBOP as u32;
    (h, data.to_vec())
}

#[cfg(feature = "l2-install")]
fn install_begin(id: u64, object: u64, length: usize) -> (Header, Vec<u8>) {
    let mut m = Manifest {
        origin_revision: 9,
        origin_created: 3,
        origin_modified: 5,
        count: 1,
        ..Manifest::default()
    };
    let mut name = [0; NAME];
    name[0] = b'v';
    m.versions[0] = ManifestVersion {
        origin: 4,
        length,
        name_length: 1,
        name,
    };
    let mut h = Header::new(wire::INSTALL_BEGIN, id, EPOCH, object);
    h.count = 1;
    h.length = m.bytes() as u32;
    let mut data = vec![0; m.bytes()];
    m.encode(&mut data);
    (h, data)
}

#[cfg(feature = "l2-install")]
fn install_append(id: u64, object: u64, offset: usize, bytes: &[u8]) -> (Header, Vec<u8>) {
    let mut h = Header::new(wire::INSTALL_APPEND, id, EPOCH, object);
    h.aux = offset as u64;
    h.length = bytes.len() as u32;
    (h, bytes.to_vec())
}

#[cfg(feature = "l2-install")]
fn install_commit(id: u64, object: u64, length: usize) -> (Header, Vec<u8>) {
    let mut h = Header::new(wire::INSTALL_COMMIT, id, EPOCH, object);
    h.count = 1;
    h.aux = length as u64;
    (h, vec![])
}

#[cfg(feature = "l2-install")]
fn install_collection(index: u64) -> (Header, Vec<u8>) {
    let mut h = Header::new(wire::INSTALL_COLLECTION, 93, EPOCH, 0);
    h.aux = index;
    h.name_length = 1;
    h.length = 9;
    let mut data = vec![b'C'];
    data.extend_from_slice(&7u64.to_le_bytes());
    (h, data)
}

/// Domain 0: slot 0 "Notes" (revision 1), slot 2 deleted (tombstone,
/// revision 2, one deleted version in history), collection 1 "Werk".
fn setup() -> (Service, SimDisk) {
    let mut s = Service::new(EPOCH, Table::EMPTY, false);
    let mut d = SimDisk::new();
    {
        let mut c = full(&mut s, &mut d, 0);
        c.collection(0, 1, 0, b"Werk").unwrap();
        c.write(0, 0, b"Notes", 300, fill(0, 1)).unwrap();
        c.write(2, 0, b"Weg", 40, fill(2, 1)).unwrap();
        c.delete(2, 1).unwrap();
    }
    (s, d)
}

/// The staged `Full` session of the section 7 preamble: an upload into the
/// never-used slot 3 (request 41, 3 bytes), legacy or token-bound.
const FULL_SLOT: u64 = 3;

fn stage_full(s: &mut Service, d: &mut SimDisk, tokened: bool) -> u32 {
    let (h, data) = begin(41, FULL_SLOT, 0, 3);
    if tokened {
        let (st, token) = call7(s, d, Binding::Full, &h, &data, 0);
        assert_eq!(st, Status::Ok);
        assert_ne!(token, 0);
        token
    } else {
        assert_eq!(call(s, d, Binding::Full, &h, &data), Status::Ok);
        0
    }
}

/// A following `Full` APPEND and COMMIT of that session succeed.
fn finish_full(s: &mut Service, d: &mut SimDisk, token: u32) {
    for (h, data) in [
        append(41, FULL_SLOT, 0, 0, b"abc"),
        commit(41, FULL_SLOT, 0, 3),
    ] {
        let st = if token == 0 {
            call(s, d, Binding::Full, &h, &data)
        } else {
            call7(s, d, Binding::Full, &h, &data, token).0
        };
        assert_eq!(st, Status::Ok, "Full {}", h.operation);
    }
    assert!(s.staged(0).is_none());
    assert_eq!(s.table().entries[FULL_SLOT as usize].revision, 1);
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    table: Table,
    durable: Vec<[u8; volume_core::SECTOR]>,
    writes: usize,
    staged: Option<Staged>,
}

fn snapshot(s: &Service, d: &SimDisk) -> Snapshot {
    Snapshot {
        table: *s.table(),
        durable: d.settled(),
        writes: d.mutating_ops,
        staged: s.staged(0).copied(),
    }
}

/// Every mutating request of this build, wire-valid for domain 0.
fn mutating() -> Vec<(Header, Vec<u8>)> {
    #[allow(unused_mut)]
    let mut all = vec![
        begin(50, 4, 0, 1),
        append(41, FULL_SLOT, 0, 0, b"a"),
        commit(41, FULL_SLOT, 0, 3),
        abort(41, FULL_SLOT, 0),
        plain(wire::DELETE, 0, 1, 0),
        named(wire::RENAME, 90, 0, 1, b"Neu"),
        plain(wire::RESTORE, 2, 2, 1),
        plain(wire::PURGE, 2, 2, 0),
        plain(wire::META, 0, 1, wire::meta(5, 1, 1)),
        collection(2, 0, b"Nieuw"),
        transact_delete(0, 1),
        plain(wire::SHUTDOWN, 0, 0, 0),
    ];
    #[cfg(feature = "l2-install")]
    all.extend([
        install_begin(51, 5, 1),
        install_append(51, 5, 0, b"a"),
        install_commit(51, 5, 1),
        install_collection(3),
    ]);
    all
}

/// A read through `binding` still succeeds (STAT of slot 0).
fn reads_ok(s: &mut Service, d: &mut SimDisk, binding: Binding) {
    let stat = bound(s, d, 0, binding).stat(0).unwrap();
    assert_eq!(stat.revision, 1);
    let (h, _) = plain(wire::STAT, 0, 0, 0);
    assert_eq!(call7(s, d, binding, &h, &[], 0).0, Status::Ok);
}

// --- N19-C: the classifier over every operation code ---------------------------

#[test]
fn n19c_classifier_is_an_exact_allow_list() {
    let l2 = cfg!(feature = "l2-install");
    let mut reads = vec![
        wire::STAT,
        wire::READ,
        wire::LIST,
        wire::COLLECTION_STAT,
        wire::DOMAIN_STAT,
        wire::VERSION_STAT,
    ];
    if l2 {
        reads.push(wire::PROVENANCE_STAT);
    }
    if cfg!(feature = "content-search") {
        reads.push(wire::SEARCH);
    }
    let mut creates = vec![
        wire::BEGIN,
        wire::APPEND,
        wire::COMMIT,
        wire::ABORT,
        wire::META,
        wire::COLLECTION,
    ];
    if l2 {
        creates.extend([
            wire::INSTALL_BEGIN,
            wire::INSTALL_APPEND,
            wire::INSTALL_COMMIT,
            wire::INSTALL_COLLECTION,
        ]);
    }
    for operation in 0..=u16::MAX {
        let read = reads.contains(&operation);
        assert_eq!(
            service::permitted(Binding::ReadOnly, operation),
            read,
            "ReadOnly {operation}"
        );
        for id in [0, 1, u32::MAX] {
            assert_eq!(
                service::permitted(Binding::CreateOnly(id), operation),
                read || creates.contains(&operation),
                "CreateOnly {operation}"
            );
        }
    }
    assert!(reads.iter().chain(&creates).all(|op| wire::served(*op)));
}

// --- N19: ReadOnly refuses every mutating operation ----------------------------

#[test]
fn n19_read_only_refuses_every_mutation_without_any_change() {
    for (h, data) in mutating() {
        for tokened in [false, true] {
            let label = format!("op {} tokened={tokened}", h.operation);
            let (mut s, mut d) = setup();
            let token = stage_full(&mut s, &mut d, tokened);
            let before = snapshot(&s, &d);
            assert_eq!(
                call(&mut s, &mut d, Binding::ReadOnly, &h, &data),
                Status::Access,
                "{label} handle_bound"
            );
            assert_eq!(snapshot(&s, &d), before, "{label} handle_bound");
            let v7_token = if continuation(h.operation) {
                token.max(1)
            } else {
                0
            };
            assert_eq!(
                call7(&mut s, &mut d, Binding::ReadOnly, &h, &data, v7_token),
                (Status::Access, v7_token),
                "{label} handle_for_bound"
            );
            assert_eq!(snapshot(&s, &d), before, "{label} handle_for_bound");
            reads_ok(&mut s, &mut d, Binding::ReadOnly);
            finish_full(&mut s, &mut d, token);
        }
    }
}

// --- N19a: the binding check precedes `uncertain` and the v7 pre-checks -------

#[test]
fn n19a_read_only_refusal_precedes_uncertain_and_session_busy() {
    // Uncertain: the table write of a COMMIT fails.
    let (mut s, mut d) = setup();
    let (h, data) = begin(60, 6, 0, 0);
    assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
    d.fail_once_at = Some(d.mutating_ops + 1);
    let (h, data) = commit(60, 6, 0, 0);
    assert_eq!(
        call(&mut s, &mut d, Binding::Full, &h, &data),
        Status::Unknown
    );
    assert!(s.uncertain());
    for (h, data) in mutating() {
        assert_eq!(
            call(&mut s, &mut d, Binding::ReadOnly, &h, &data),
            Status::Access,
            "uncertain op {}",
            h.operation
        );
        let token = u32::from(continuation(h.operation));
        assert_eq!(
            call7(&mut s, &mut d, Binding::ReadOnly, &h, &data, token).0,
            Status::Access,
            "uncertain v7 op {}",
            h.operation
        );
    }
    // Staged token-bound session: ReadOnly BEGIN through handle_for_bound.
    let (mut s, mut d) = setup();
    let token = stage_full(&mut s, &mut d, true);
    let before = snapshot(&s, &d);
    let (h, data) = begin(61, 4, 0, 1);
    assert_eq!(
        call7(&mut s, &mut d, Binding::ReadOnly, &h, &data, 0).0,
        Status::Access
    );
    assert_eq!(snapshot(&s, &d), before);
    finish_full(&mut s, &mut d, token);
}

// --- N19b: exports through ReadOnly are identical ------------------------------

struct Bytes(Vec<u8>);
impl Sink for Bytes {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Status> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Source for Reader<'_> {
    fn get(&mut self, buffer: &mut [u8]) -> Result<usize, Status> {
        let amount = buffer.len().min(self.bytes.len() - self.at).min(77);
        buffer[..amount].copy_from_slice(&self.bytes[self.at..self.at + amount]);
        self.at += amount;
        Ok(amount)
    }
}
fn reader(bytes: &[u8]) -> Reader<'_> {
    Reader { bytes, at: 0 }
}

fn scratch() -> Box<[u8; MAX_LENGTH]> {
    vec![0u8; MAX_LENGTH].into_boxed_slice().try_into().unwrap()
}

/// Source domain 0: collection 1, "Notes" in it with tags, "Plan" with one
/// history version, "Empty" (zero length).
fn source() -> (Service, SimDisk) {
    let mut s = Service::new(EPOCH, Table::EMPTY, false);
    let mut d = SimDisk::new();
    {
        let mut c = full(&mut s, &mut d, 0);
        c.collection(0, 1, 0, b"Werk").unwrap();
        let r = c.write(0, 0, b"Notes", 300, fill(0, 1)).unwrap().0;
        c.meta(0, r, 0x55, 7, 1).unwrap();
        c.write(1, 0, b"Plan", 40, fill(1, 1)).unwrap();
        c.write(1, 1, b"Plan", 5000, fill(1, 2)).unwrap();
        c.write(5, 0, b"Empty", 0, fill(5, 1)).unwrap();
    }
    (s, d)
}

fn exports(s: &mut Service, d: &mut SimDisk, binding: Option<Binding>) -> (Vec<u8>, Vec<u8>) {
    let (mut v1, mut v2) = (Bytes(Vec::new()), Bytes(Vec::new()));
    match binding {
        Some(binding) => {
            archive::export(&mut bound(s, d, 0, binding), 0, &mut v1).unwrap();
            archive::export_v2(&mut bound(s, d, 0, binding), 0, &mut v2).unwrap();
        }
        None => {
            archive::export(&mut full(s, d, 0), 0, &mut v1).unwrap();
            archive::export_v2(&mut full(s, d, 0), 0, &mut v2).unwrap();
        }
    }
    (v1.0, v2.0)
}

#[test]
fn n19b_exports_through_read_only_are_identical() {
    let (mut s, mut d) = source();
    let reference = exports(&mut s, &mut d, None);
    let writes = d.mutating_ops;
    assert_eq!(exports(&mut s, &mut d, Some(Binding::ReadOnly)), reference);
    assert_eq!(d.mutating_ops, writes);
}

// --- N20: CreateOnly class refusals and BEGIN into a present slot ------------

#[test]
fn n20_create_only_refuses_overwrite_and_every_destructive_operation() {
    // BEGIN into a present slot it did not create; no session staged.
    let (mut s, mut d) = setup();
    let id = s.open_create_only(0).unwrap();
    let before = snapshot(&s, &d);
    let (h, data) = begin(70, 0, 1, 1);
    let co = Binding::CreateOnly(id);
    assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Access);
    assert_eq!(call7(&mut s, &mut d, co, &h, &data, 0).0, Status::Access);
    assert_eq!(snapshot(&s, &d), before, "no session staged");
    // Class refusals, with a staged Full session.
    let refused = [
        plain(wire::DELETE, 0, 1, 0),
        named(wire::RENAME, 90, 0, 1, b"Neu"),
        plain(wire::PURGE, 2, 2, 0),
        plain(wire::RESTORE, 2, 2, 1),
        transact_delete(0, 1),
        plain(wire::SHUTDOWN, 0, 0, 0),
    ];
    for (h, data) in refused {
        for tokened in [false, true] {
            let label = format!("op {} tokened={tokened}", h.operation);
            let (mut s, mut d) = setup();
            let id = s.open_create_only(0).unwrap();
            let co = Binding::CreateOnly(id);
            let token = stage_full(&mut s, &mut d, tokened);
            let before = snapshot(&s, &d);
            assert_eq!(
                call(&mut s, &mut d, co, &h, &data),
                Status::Access,
                "{label}"
            );
            assert_eq!(
                call7(&mut s, &mut d, co, &h, &data, 0).0,
                Status::Access,
                "{label} v7"
            );
            assert_eq!(snapshot(&s, &d), before, "{label}");
            assert_eq!(s.table().entries[0].revision, 1);
            assert_eq!(s.table().entries[2].revision, 2);
            reads_ok(&mut s, &mut d, co);
            finish_full(&mut s, &mut d, token);
        }
    }
}

// --- N20a: META and COLLECTION are creation-only ------------------------------

#[test]
fn n20a_create_only_meta_and_collection_rules() {
    for tokened in [false, true] {
        let (mut s, mut d) = setup();
        let id = s.open_create_only(0).unwrap();
        let co = Binding::CreateOnly(id);
        // A collection the binding creates itself (index 2).
        let (h, data) = collection(2, 0, b"Eigen");
        assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Ok);
        let token = stage_full(&mut s, &mut d, tokened);
        let before = snapshot(&s, &d);
        let refused = [
            // META on an object it did not create.
            plain(wire::META, 0, 1, wire::meta(1, 2, 0)),
            // Rename and removal of the user's collection 1.
            collection(1, 1, b"Anders"),
            collection(1, 1, b""),
            // Rename and removal of its own collection 2.
            collection(2, 1, b"Anders"),
            collection(2, 1, b""),
            // "Creation" of a present collection.
            collection(1, 1, b"Werk"),
        ];
        for (h, data) in refused {
            let label = format!("op {} aux {} tokened={tokened}", h.operation, h.aux);
            assert_eq!(
                call(&mut s, &mut d, co, &h, &data),
                Status::Access,
                "{label}"
            );
            assert_eq!(
                call7(&mut s, &mut d, co, &h, &data, 0).0,
                Status::Access,
                "{label} v7"
            );
            assert_eq!(snapshot(&s, &d), before, "{label}");
        }
        finish_full(&mut s, &mut d, token);
    }
}

// --- N20b: sessions continue only through their own binding -------------------

#[derive(Clone, Copy, Debug)]
enum Kind {
    Legacy,
    Tokened,
    #[cfg(feature = "l2-install")]
    Install,
    #[cfg(feature = "l2-install")]
    TokenedInstall,
}

fn kinds() -> Vec<Kind> {
    #[allow(unused_mut)]
    let mut all = vec![Kind::Legacy, Kind::Tokened];
    #[cfg(feature = "l2-install")]
    all.extend([Kind::Install, Kind::TokenedInstall]);
    all
}

/// The create-only session of the tests: slot 4 (upload) or slot 5 (install),
/// request 80, one byte. Returns the token (0 for legacy).
fn stage_create_only(s: &mut Service, d: &mut SimDisk, id: u32, kind: Kind) -> u32 {
    let co = Binding::CreateOnly(id);
    match kind {
        Kind::Legacy => {
            let (h, data) = begin(80, 4, 0, 1);
            assert_eq!(call(s, d, co, &h, &data), Status::Ok);
            0
        }
        Kind::Tokened => {
            let (h, data) = begin(80, 4, 0, 1);
            let (st, token) = call7(s, d, co, &h, &data, 0);
            assert_eq!(st, Status::Ok);
            token
        }
        #[cfg(feature = "l2-install")]
        Kind::Install => {
            let (h, data) = install_begin(80, 5, 1);
            assert_eq!(call(s, d, co, &h, &data), Status::Ok);
            0
        }
        #[cfg(feature = "l2-install")]
        Kind::TokenedInstall => {
            let (h, data) = install_begin(80, 5, 1);
            let (st, token) = call7(s, d, co, &h, &data, 0);
            assert_eq!(st, Status::Ok);
            assert_ne!(token, 0);
            token
        }
    }
}

/// APPEND, COMMIT and ABORT of that session.
fn continuations(kind: Kind) -> Vec<(Header, Vec<u8>)> {
    match kind {
        Kind::Legacy | Kind::Tokened => vec![
            append(80, 4, 0, 0, b"x"),
            commit(80, 4, 0, 1),
            abort(80, 4, 0),
        ],
        #[cfg(feature = "l2-install")]
        Kind::Install | Kind::TokenedInstall => vec![
            install_append(80, 5, 0, b"x"),
            install_commit(80, 5, 1),
            abort(80, 5, 0),
        ],
    }
}

/// The owning binding completes its session: append, then commit.
fn finish_create_only(s: &mut Service, d: &mut SimDisk, id: u32, kind: Kind, token: u32) {
    let co = Binding::CreateOnly(id);
    for (h, data) in continuations(kind).into_iter().take(2) {
        let st = if token == 0 {
            call(s, d, co, &h, &data)
        } else {
            call7(s, d, co, &h, &data, token).0
        };
        assert_eq!(st, Status::Ok, "owner {kind:?} {}", h.operation);
    }
    assert!(s.staged(0).is_none());
}

#[test]
fn n20b_create_only_session_continues_only_through_its_own_binding() {
    for kind in kinds() {
        let (mut s, mut d) = setup();
        let a = s.open_create_only(0).unwrap();
        let b = s.open_create_only(0).unwrap();
        let token = stage_create_only(&mut s, &mut d, a, kind);
        assert_eq!(s.staged(0).unwrap().binding(), a);
        let before = snapshot(&s, &d);
        for (h, data) in continuations(kind) {
            let label = format!("{kind:?} op {}", h.operation);
            let v7 = token.max(1);
            for binding in [Binding::CreateOnly(b), Binding::Full] {
                assert_eq!(
                    call(&mut s, &mut d, binding, &h, &data),
                    Status::Access,
                    "{label} {binding:?} handle_bound"
                );
                assert_eq!(
                    call7(&mut s, &mut d, binding, &h, &data, v7).0,
                    Status::Access,
                    "{label} {binding:?} handle_for_bound"
                );
                assert_eq!(snapshot(&s, &d), before, "{label} {binding:?}");
            }
            // The unbound entry points are the Full ones.
            let body = wire::encode(&h, &data);
            assert_eq!(
                status(&wire::header(&s.handle(0, &body, &mut d))),
                Status::Access,
                "{label} handle"
            );
            let body = upload::encode(&h, &data, v7);
            assert_eq!(
                status(&wire::header(&s.handle_for(0, PRINCIPAL, &body, &mut d))),
                Status::Access,
                "{label} handle_for"
            );
            assert_eq!(snapshot(&s, &d), before, "{label} unbound");
        }
        // R4-IMPL-2b: Full INSTALL_BEGIN and INSTALL_COLLECTION keep their
        // existing Busy rule for a create-only session (4.3).
        #[cfg(feature = "l2-install")]
        for (h, data) in [install_begin(87, 6, 1), install_collection(3)] {
            let label = format!("{kind:?} Full op {}", h.operation);
            assert_eq!(
                call(&mut s, &mut d, Binding::Full, &h, &data),
                Status::Busy,
                "{label}"
            );
            assert_eq!(
                call7(&mut s, &mut d, Binding::Full, &h, &data, 0).0,
                Status::Busy,
                "{label} v7"
            );
            assert_eq!(snapshot(&s, &d), before, "{label}");
        }
        finish_create_only(&mut s, &mut d, a, kind, token);
    }
}

#[test]
fn n20b_create_only_continuation_without_its_session_is_access() {
    // No session at all, and a staged Full session (hidden, I6).
    for staged in [None, Some(false), Some(true)] {
        for kind in kinds() {
            let (mut s, mut d) = setup();
            let id = s.open_create_only(0).unwrap();
            let co = Binding::CreateOnly(id);
            let token = staged.map(|tokened| stage_full(&mut s, &mut d, tokened));
            let before = snapshot(&s, &d);
            let mut requests = continuations(kind);
            // The same operations aimed at the Full session itself.
            requests.extend([
                append(41, FULL_SLOT, 0, 0, b"a"),
                commit(41, FULL_SLOT, 0, 3),
                abort(41, FULL_SLOT, 0),
            ]);
            for (h, data) in requests {
                let label = format!("{staged:?} {kind:?} op {}", h.operation);
                assert_eq!(
                    call(&mut s, &mut d, co, &h, &data),
                    Status::Access,
                    "{label}"
                );
                let v7 = token.filter(|t| *t != 0).unwrap_or(1);
                assert_eq!(
                    call7(&mut s, &mut d, co, &h, &data, v7).0,
                    Status::Access,
                    "{label} v7"
                );
                assert_eq!(snapshot(&s, &d), before, "{label}");
            }
            if let Some(token) = token {
                finish_full(&mut s, &mut d, token);
            }
        }
    }
}

// --- N20b2: a create-only request never replaces a session --------------------

#[test]
fn n20b2_create_only_begin_is_busy_while_a_full_session_is_staged() {
    for tokened in [false, true] {
        let (mut s, mut d) = setup();
        let id = s.open_create_only(0).unwrap();
        let co = Binding::CreateOnly(id);
        let token = stage_full(&mut s, &mut d, tokened);
        let before = snapshot(&s, &d);
        #[allow(unused_mut)]
        let mut requests = vec![begin(81, 4, 0, 1), begin(81, FULL_SLOT, 0, 3)];
        #[cfg(feature = "l2-install")]
        requests.extend([install_begin(81, 5, 1), install_collection(3)]);
        for (h, data) in requests {
            let label = format!("tokened={tokened} op {}", h.operation);
            assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Busy, "{label}");
            assert_eq!(
                call7(&mut s, &mut d, co, &h, &data, 0).0,
                Status::Busy,
                "{label} v7"
            );
            assert_eq!(snapshot(&s, &d), before, "{label}");
        }
        finish_full(&mut s, &mut d, token);
    }
}

#[cfg(feature = "l2-install")]
#[test]
fn n20b2_create_only_begin_is_busy_while_a_full_install_is_staged() {
    let (mut s, mut d) = setup();
    let id = s.open_create_only(0).unwrap();
    let co = Binding::CreateOnly(id);
    let (h, data) = install_begin(82, 6, 1);
    assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
    let before = snapshot(&s, &d);
    for (h, data) in [
        begin(81, 4, 0, 1),
        install_begin(81, 5, 1),
        install_collection(3),
    ] {
        assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Busy);
        assert_eq!(call7(&mut s, &mut d, co, &h, &data, 0).0, Status::Busy);
        assert_eq!(snapshot(&s, &d), before);
    }
    for (h, data) in [install_append(82, 6, 0, b"z"), install_commit(82, 6, 1)] {
        assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
    }
}

// --- N20b3: a Full BEGIN replaces a create-only session -----------------------

#[test]
fn n20b3_full_begin_replaces_a_create_only_session() {
    for kind in kinds() {
        for tokened_full in [false, true] {
            let label = format!("{kind:?} Full tokened={tokened_full}");
            let (mut s, mut d) = setup();
            let id = s.open_create_only(0).unwrap();
            stage_create_only(&mut s, &mut d, id, kind);
            let aborted = s.counters.aborted_sessions;
            let token = stage_full(&mut s, &mut d, tokened_full);
            assert_eq!(s.counters.aborted_sessions, aborted + 1, "{label}");
            let staged = s.staged(0).unwrap();
            assert_eq!(staged.binding(), 0, "{label}");
            finish_full(&mut s, &mut d, token);
        }
        // R4-IMPL-2a: the replacement precedes the principal check (4.3), so
        // a Full token-bound BEGIN refused for principal 0 has still ended it.
        let (mut s, mut d) = setup();
        let id = s.open_create_only(0).unwrap();
        stage_create_only(&mut s, &mut d, id, kind);
        let aborted = s.counters.aborted_sessions;
        let (h, data) = begin(41, FULL_SLOT, 0, 3);
        let body = s.handle_for_bound(0, 0, Binding::Full, &upload::encode(&h, &data, 0), &mut d);
        assert_eq!(status(&wire::header(&body)), Status::Access, "{kind:?}");
        assert!(s.staged(0).is_none(), "{kind:?}");
        assert_eq!(s.counters.aborted_sessions, aborted + 1, "{kind:?}");
    }
}

// --- N20c: identifiers ---------------------------------------------------------

#[test]
fn n20c_end_binding_and_identifier_checks() {
    for (index, kind) in kinds().into_iter().enumerate() {
        let (mut s, mut d) = setup();
        let id = s.open_create_only(0).unwrap();
        let token = stage_create_only(&mut s, &mut d, id, kind);
        let aborted = s.counters.aborted_sessions;
        assert_eq!(s.end_binding(id), 1, "{kind:?}");
        assert!(s.staged(0).is_none());
        assert_eq!(s.counters.aborted_sessions, aborted + 1);
        assert_eq!(s.end_binding(id), 0, "idempotent");
        // The Full slot admits one session per setup: alternate its kind.
        {
            let tokened = index % 2 == 1;
            let full_token = stage_full(&mut s, &mut d, tokened);
            let before = snapshot(&s, &d);
            let co = Binding::CreateOnly(id);
            for (h, data) in [plain(wire::STAT, 0, 0, 0), begin(83, 4, 0, 1)] {
                assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Access);
                assert_eq!(call7(&mut s, &mut d, co, &h, &data, 0).0, Status::Access);
            }
            for (h, data) in continuations(kind) {
                assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Access);
                assert_eq!(
                    call7(&mut s, &mut d, co, &h, &data, token.max(1)).0,
                    Status::Access
                );
            }
            assert_eq!(snapshot(&s, &d), before, "{kind:?} tokened={tokened}");
            finish_full(&mut s, &mut d, full_token);
        }
        // Never reused: the next identifier differs.
        assert_ne!(s.open_create_only(0).unwrap(), id);
    }
    // Never issued, and issued for the other domain.
    let (mut s, mut d) = setup();
    let other = s.open_create_only(1).unwrap();
    let before = snapshot(&s, &d);
    for id in [0, other + 1, u32::MAX, other] {
        let co = Binding::CreateOnly(id);
        for (h, data) in [plain(wire::STAT, 0, 0, 0), begin(84, 4, 0, 1)] {
            assert_eq!(
                call(&mut s, &mut d, co, &h, &data),
                Status::Access,
                "id {id}"
            );
            assert_eq!(
                call7(&mut s, &mut d, co, &h, &data, 0).0,
                Status::Access,
                "id {id}"
            );
        }
    }
    assert_eq!(snapshot(&s, &d), before);
    // The other domain's binding works on its own domain.
    assert!(bound(&mut s, &mut d, 1, Binding::CreateOnly(other))
        .write(PER_DOMAIN as u64, 0, b"Eigen", 3, fill(8, 1))
        .is_ok());
}

// --- N20d: restores run unchanged through CreateOnly ---------------------------

/// Which endpoint a restore runs through: `Full`, or a `CreateOnly`
/// binding newly opened on the destination service.
#[derive(Clone, Copy, Debug)]
enum Via {
    Full,
    NewCreateOnly,
}

fn restore_v1(bytes: &[u8], prepare: bool, via: Via) -> (archive::Report, Table) {
    let mut s = Service::new(EPOCH, Table::EMPTY, false);
    let mut d = SimDisk::new();
    if prepare {
        // Slot 0 occupied by another name; slot 1 a tombstone with history.
        let mut c = full(&mut s, &mut d, 1);
        c.write(8, 0, b"Anders", 10, fill(8, 1)).unwrap();
        c.write(9, 0, b"Oud", 11, fill(9, 1)).unwrap();
        c.delete(9, 1).unwrap();
    }
    let report = match via {
        Via::NewCreateOnly => {
            let b = Binding::CreateOnly(s.open_create_only(1).unwrap());
            archive::restore(
                &mut reader(bytes),
                &mut scratch(),
                &mut bound(&mut s, &mut d, 1, b),
                1,
            )
        }
        Via::Full => archive::restore(
            &mut reader(bytes),
            &mut scratch(),
            &mut full(&mut s, &mut d, 1),
            1,
        ),
    }
    .unwrap();
    (report, *s.table())
}

#[test]
fn n20d_restores_through_create_only_match_full() {
    let (mut s, mut d) = source();
    let (v1, v2) = exports(&mut s, &mut d, None);
    let co = Via::NewCreateOnly;
    // archive::restore into a fresh domain, and with conflicts.
    for prepare in [false, true] {
        let reference = restore_v1(&v1, prepare, Via::Full);
        assert_eq!(restore_v1(&v1, prepare, co), reference, "prepare={prepare}");
        if prepare {
            let (report, table) = reference;
            assert_eq!(report.conflicts, 0b1, "occupied slot reported");
            assert_eq!(report.restored, 0b10_0010);
            assert_eq!(table.entries[8].current.name(), b"Anders");
            assert_eq!(table.entries[8].revision, 1);
            // The tombstone's deleted version is kept as history.
            assert_eq!(table.entries[9].history[0].name(), b"Oud");
        }
    }
    // archive::restore_native into a never-used domain.
    let native = |via: Via| {
        let mut s = Service::new(EPOCH, Table::EMPTY, false);
        let mut d = SimDisk::new();
        let mut recorded = ArchiveV2::default();
        let report = match via {
            Via::NewCreateOnly => {
                let id = s.open_create_only(1).unwrap();
                let mut c = bound(&mut s, &mut d, 1, Binding::CreateOnly(id));
                archive::restore_native(|| reader(&v2), &mut scratch(), &mut c, 1, &mut recorded)
            }
            Via::Full => {
                let mut c = full(&mut s, &mut d, 1);
                archive::restore_native(|| reader(&v2), &mut scratch(), &mut c, 1, &mut recorded)
            }
        }
        .unwrap();
        (report, recorded, *s.table())
    };
    let reference = native(Via::Full);
    assert_ne!(reference.0.restored, 0);
    assert_eq!(native(co), reference);
    #[cfg(feature = "l2-install")]
    {
        let l2 = |via: Via| {
            let mut s = Service::new(EPOCH, Table::EMPTY, false);
            let mut d = SimDisk::new();
            let mut recorded = ArchiveV2::default();
            let report = match via {
                Via::NewCreateOnly => {
                    let id = s.open_create_only(1).unwrap();
                    let mut c = bound(&mut s, &mut d, 1, Binding::CreateOnly(id));
                    archive::restore_native_l2(
                        || reader(&v2),
                        &mut scratch(),
                        &mut c,
                        1,
                        &mut recorded,
                    )
                }
                Via::Full => {
                    let mut c = full(&mut s, &mut d, 1);
                    archive::restore_native_l2(
                        || reader(&v2),
                        &mut scratch(),
                        &mut c,
                        1,
                        &mut recorded,
                    )
                }
            }
            .unwrap();
            (report, recorded, *s.table())
        };
        let reference = l2(Via::Full);
        assert_ne!(reference.0.restored, 0);
        assert_eq!(l2(co), reference);
    }
}

// --- N20e: the binding bound ---------------------------------------------------

#[test]
fn n20e_open_create_only_is_bounded() {
    let mut s = Service::new(EPOCH, Table::EMPTY, false);
    let first = s.open_create_only(0).unwrap();
    let second = s.open_create_only(1).unwrap();
    assert_eq!(service::CREATE_ONLY_BINDINGS, 2);
    for domain in [0, 1] {
        assert_eq!(s.open_create_only(domain), Err(Status::Busy));
    }
    s.end_binding(first);
    let third = s.open_create_only(0).unwrap();
    // The refused attempts issued nothing; no identifier is reused.
    assert_eq!((first, second, third), (1, 2, 3));
    // The counter-at-maximum case is a unit test in `service.rs`
    // (`exhausted_binding_counter_never_wraps`): the counter is private.
}

// --- N20f: one commit into a tombstone ----------------------------------------

#[test]
fn n20f_one_commit_into_a_tombstone_keeps_its_history() {
    let (mut s, mut d) = setup();
    let id = s.open_create_only(0).unwrap();
    let co = Binding::CreateOnly(id);
    let deleted = s.table().entries[2].history;
    let count = s.table().entries[2].history_count;
    assert_eq!(count, 1);
    let (revision, _) = bound(&mut s, &mut d, 0, co)
        .write(2, 2, b"Terug", 20, fill(2, 3))
        .unwrap();
    assert_eq!(revision, 3);
    let entry = s.table().entries[2];
    assert_eq!((entry.history_count, entry.history), (count, deleted));
    let before = snapshot(&s, &d);
    for request in [81, 82] {
        let (h, data) = begin(request, 2, 3, 1);
        assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Access);
        assert_eq!(call7(&mut s, &mut d, co, &h, &data, 0).0, Status::Access);
        let (h, data) = commit(request, 2, 3, 1);
        assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Access);
    }
    assert_eq!(snapshot(&s, &d), before);
    // With a staged Full session (BEGIN would be Busy there, 4.2): the
    // COMMIT refusal leaves that session alone.
    {
        let token = stage_full(&mut s, &mut d, true);
        let before = snapshot(&s, &d);
        let (h, data) = commit(81, 2, 3, 1);
        assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Access);
        assert_eq!(call7(&mut s, &mut d, co, &h, &data, 1).0, Status::Access);
        assert_eq!(snapshot(&s, &d), before);
        finish_full(&mut s, &mut d, token);
    }
    // META on its own object is still permitted.
    bound(&mut s, &mut d, 0, co).meta(2, 3, 1, 1, 1).unwrap();
}

// --- N20g: another endpoint's change ends the binding's rights -----------------

#[test]
fn n20g_owner_change_ends_the_rights_on_a_restored_slot() {
    for change in [wire::COMMIT, wire::RENAME, wire::META] {
        let (mut s, mut d) = setup();
        let id = s.open_create_only(0).unwrap();
        let co = Binding::CreateOnly(id);
        bound(&mut s, &mut d, 0, co)
            .write(4, 0, b"Hersteld", 30, fill(4, 1))
            .unwrap();
        // While untouched by others, the binding may continue (fresh, last).
        bound(&mut s, &mut d, 0, co).meta(4, 1, 2, 3, 1).unwrap();
        bound(&mut s, &mut d, 0, co)
            .write(4, 2, b"Hersteld", 31, fill(4, 2))
            .unwrap();
        {
            let mut owner = full(&mut s, &mut d, 0);
            match change {
                wire::COMMIT => drop(owner.write(4, 3, b"Eigenaar", 32, fill(4, 4)).unwrap()),
                wire::RENAME => drop(owner.rename(4, 3, b"Eigenaar").unwrap()),
                _ => drop(owner.meta(4, 3, 9, 9, 0).unwrap()),
            }
        }
        let before = snapshot(&s, &d);
        let (h, data) = begin(85, 4, 4, 1);
        assert_eq!(
            call(&mut s, &mut d, co, &h, &data),
            Status::Access,
            "{change}"
        );
        assert_eq!(call7(&mut s, &mut d, co, &h, &data, 0).0, Status::Access);
        let (h, data) = plain(wire::META, 4, 4, wire::meta(0, 0, 0));
        assert_eq!(
            call(&mut s, &mut d, co, &h, &data),
            Status::Access,
            "{change}"
        );
        assert_eq!(snapshot(&s, &d), before, "{change}");
        let token = stage_full(&mut s, &mut d, change == wire::META);
        let staged_before = snapshot(&s, &d);
        assert_eq!(
            call7(&mut s, &mut d, co, &h, &data, 0).0,
            Status::Access,
            "{change} with a Full session"
        );
        assert_eq!(snapshot(&s, &d), staged_before, "{change}");
        finish_full(&mut s, &mut d, token);
        let entry = s.table().entries[4];
        assert_eq!(entry.revision, 4);
        match change {
            wire::COMMIT => {
                assert_eq!(entry.current.name(), b"Eigenaar");
                assert_eq!(entry.history[0].revision, 3);
            }
            wire::RENAME => assert_eq!(entry.current.name(), b"Eigenaar"),
            _ => assert_eq!((entry.tags, entry.kind, entry.collection), (9, 9, 0)),
        }
    }
}

// --- N20h: a tombstone the owner made is not "not present" for the binding ----

#[test]
fn n20h_owner_delete_after_owner_commit_blocks_the_binding() {
    let (mut s, mut d) = setup();
    let id = s.open_create_only(0).unwrap();
    let co = Binding::CreateOnly(id);
    bound(&mut s, &mut d, 0, co)
        .write(4, 0, b"Hersteld", 30, fill(4, 1))
        .unwrap();
    {
        let mut owner = full(&mut s, &mut d, 0);
        owner.write(4, 1, b"Eigenaar", 32, fill(4, 2)).unwrap();
        owner.delete(4, 2).unwrap();
    }
    let before = snapshot(&s, &d);
    let (h, data) = begin(86, 4, 3, 1);
    assert_eq!(call(&mut s, &mut d, co, &h, &data), Status::Access);
    assert_eq!(call7(&mut s, &mut d, co, &h, &data, 0).0, Status::Access);
    assert_eq!(snapshot(&s, &d), before);
    let entry = s.table().entries[4];
    assert!(!entry.present);
    assert_eq!(entry.history[0].name(), b"Eigenaar");
    assert_eq!(entry.history[0].revision, 2);
}

// === Document grants (3.4 and 4.4) ===========================================

/// The app that holds the grant in the tests below.
const APP: Binding = Binding::Object(0);

/// `setup`, plus: slot 0 has an older version (now revision 2), slot 1 holds
/// a neighbour document, and app 0 may read and save slot 0.
fn opened() -> (Service, SimDisk) {
    let (mut s, mut d) = setup();
    {
        let mut files = full(&mut s, &mut d, 0);
        files.write(0, 1, b"Notes", 200, fill(0, 2)).unwrap();
        files.write(1, 0, b"Buur", 50, fill(1, 1)).unwrap();
    }
    s.grant(0, 0, 2, true).unwrap();
    (s, d)
}

/// `request` through `binding` gives `expected` on both entry points and
/// changes nothing.
fn refused(
    s: &mut Service,
    d: &mut SimDisk,
    binding: Binding,
    (h, data): &(Header, Vec<u8>),
    expected: Status,
) {
    let before = snapshot(s, d);
    let label = format!("op {} object {}", h.operation, h.object);
    assert_eq!(call(s, d, binding, h, data), expected, "{label}");
    let token = u32::from(continuation(h.operation));
    assert_eq!(
        call7(s, d, binding, h, data, token).0,
        expected,
        "{label} v7"
    );
    assert_eq!(snapshot(s, d), before, "{label}");
}

/// BEGIN of a save under the stored name of slot 0.
fn save(id: u64, revision: u64, length: usize) -> (Header, Vec<u8>) {
    let (mut h, data) = named(wire::BEGIN, id, 0, revision, b"Notes");
    h.aux = length as u64;
    (h, data)
}

fn read(object: u64, revision: u64, selector: u32) -> (Header, Vec<u8>) {
    let (mut h, data) = plain(wire::READ, object, revision, 0);
    h.name_length = selector;
    h.count = 10;
    (h, data)
}

#[test]
fn grant_classifier_is_an_exact_allow_list() {
    for operation in 0..=u16::MAX {
        for app in [0, 1, usize::MAX] {
            assert_eq!(
                service::permitted(Binding::Object(app), operation),
                [
                    wire::STAT,
                    wire::READ,
                    wire::BEGIN,
                    wire::APPEND,
                    wire::COMMIT,
                    wire::ABORT,
                    wire::END_GRANT
                ]
                .contains(&operation),
                "{operation}"
            );
        }
    }
}

#[test]
fn a_grant_reads_and_saves_its_own_document() {
    let (mut s, mut d) = opened();
    let mut app = bound(&mut s, &mut d, 0, APP);
    let stat = app.stat(0).unwrap();
    assert_eq!(
        (stat.revision, stat.length, &stat.name[..5]),
        (2, 200, &b"Notes"[..])
    );
    let mut content = vec![];
    app.read(0, 2, 200, |_, bytes| content.extend_from_slice(bytes))
        .unwrap();
    let mut expected = vec![0; 200];
    fill(0, 2)(0, &mut expected);
    assert_eq!(content, expected);
    // The grant stays valid for the versions that its own saves make.
    assert_eq!(app.write(0, 2, b"Notes", 90, fill(0, 3)).unwrap().0, 3);
    assert_eq!(app.write(0, 3, b"Notes", 0, fill(0, 4)).unwrap().0, 4);
}

#[test]
fn a_grant_reaches_no_other_document_and_no_other_operation() {
    let (mut s, mut d) = opened();
    let mut others = mutating();
    others.extend([
        plain(wire::DELETE, 0, 2, 0),
        named(wire::RENAME, 90, 0, 2, b"Neu"),
        plain(wire::RESTORE, 0, 2, 1),
        plain(wire::META, 0, 2, wire::meta(5, 1, 1)),
        transact_delete(0, 2),
        plain(wire::LIST, 0, 0, 0),
        plain(wire::COLLECTION_STAT, 0, 0, 1),
        plain(wire::DOMAIN_STAT, 0, 0, 0),
        plain(wire::VERSION_STAT, 0, 2, 0),
    ]);
    if cfg!(feature = "content-search") {
        others.push(named(wire::SEARCH, 90, 0, 0, b"Buur"));
    }
    for object in 1..PER_DOMAIN as u64 {
        let revision = s.table().entries[object as usize].revision;
        others.extend([
            plain(wire::STAT, object, 0, 0),
            read(object, revision, 0),
            begin(50, object, revision, 1),
        ]);
    }
    for request in &others {
        refused(&mut s, &mut d, APP, request, Status::Access);
    }
    // Nor the upload that Files has staged, which stays usable.
    let token = stage_full(&mut s, &mut d, true);
    for (h, data) in [
        append(41, FULL_SLOT, 0, 0, b"a"),
        commit(41, FULL_SLOT, 0, 3),
        abort(41, FULL_SLOT, 0),
    ] {
        assert_eq!(
            call7(&mut s, &mut d, APP, &h, &data, token).0,
            Status::Access
        );
    }
    refused(&mut s, &mut d, APP, &save(60, 2, 5), Status::Busy);
    finish_full(&mut s, &mut d, token);
}

#[test]
fn a_grant_hides_the_older_versions() {
    let (mut s, mut d) = opened();
    assert_eq!(full(&mut s, &mut d, 0).stat(0).unwrap().history_count, 1);
    assert_eq!(
        bound(&mut s, &mut d, 0, APP).stat(0).unwrap().history_count,
        0
    );
    // The selector picks the older version of the current revision.
    let (h, data) = read(0, 2, 1);
    assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
    refused(&mut s, &mut d, APP, &(h, data), Status::Access);
}

#[test]
fn a_save_under_another_name_is_refused() {
    let (mut s, mut d) = opened();
    for name in [&b"Notes2"[..], b"Note", b"notes", b"Buur"] {
        let request = named(wire::BEGIN, 61, 0, 2, name);
        refused(&mut s, &mut d, APP, &request, Status::Access);
    }
    assert_eq!(s.table().entries[0].current.name(), b"Notes");
}

#[test]
fn a_read_only_grant_refuses_every_step_of_a_save() {
    let (mut s, mut d) = opened();
    s.grant(0, 0, 2, false).unwrap();
    for request in [
        save(62, 2, 1),
        append(62, 0, 2, 0, b"a"),
        commit(62, 0, 2, 1),
        abort(62, 0, 2),
    ] {
        refused(&mut s, &mut d, APP, &request, Status::Access);
    }
    assert_eq!(bound(&mut s, &mut d, 0, APP).stat(0).unwrap().revision, 2);
}

#[test]
fn a_change_in_files_makes_the_app_save_a_conflict() {
    for rename in [false, true] {
        let (mut s, mut d) = opened();
        // Once before BEGIN and once between BEGIN and COMMIT.
        let (h, data) = save(63, 2, 1);
        let (st, token) = call7(&mut s, &mut d, APP, &h, &data, 0);
        assert_eq!(st, Status::Ok);
        let (h, data) = append(63, 0, 2, 0, b"x");
        assert_eq!(call7(&mut s, &mut d, APP, &h, &data, token).0, Status::Ok);
        let mut files = full(&mut s, &mut d, 0);
        if rename {
            files.rename(0, 2, b"Anders").unwrap();
        } else {
            files.meta(0, 2, 5, 1, 0).unwrap();
        }
        let before = *s.table();
        let (h, data) = commit(63, 0, 2, 1);
        assert_eq!(
            call7(&mut s, &mut d, APP, &h, &data, token).0,
            Status::Stale
        );
        refused(&mut s, &mut d, APP, &save(64, 2, 1), Status::Stale);
        assert!(*s.table() == before);
    }
}

#[test]
fn a_save_in_files_replaces_the_staged_app_save() {
    let (mut s, mut d) = opened();
    let (h, data) = save(65, 2, 1);
    let token = call7(&mut s, &mut d, APP, &h, &data, 0).1;
    let (h, data) = save(66, 2, 1);
    let (st, files) = call7(&mut s, &mut d, Binding::Full, &h, &data, 0);
    assert_eq!(st, Status::Ok);
    // Neither the old nor the new token gives the app the upload of Files.
    for token in [token, files] {
        let (h, data) = append(66, 0, 2, 0, b"x");
        assert_eq!(
            call7(&mut s, &mut d, APP, &h, &data, token).0,
            Status::Access
        );
    }
    for (h, data) in [append(66, 0, 2, 0, b"f"), commit(66, 0, 2, 1)] {
        assert_eq!(
            call7(&mut s, &mut d, Binding::Full, &h, &data, files).0,
            Status::Ok
        );
    }
    refused(&mut s, &mut d, APP, &save(67, 2, 1), Status::Stale);
    // The grant still lives: after reading the new version the app can save.
    bound(&mut s, &mut d, 0, APP)
        .write(0, 3, b"Notes", 9, fill(0, 4))
        .unwrap();
}

#[test]
fn a_grant_ends_with_its_document() {
    for transact in [false, true] {
        let (mut s, mut d) = opened();
        let (h, data) = save(68, 2, 1);
        assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
        let (h, data) = if transact {
            transact_delete(0, 2)
        } else {
            plain(wire::DELETE, 0, 2, 0)
        };
        assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
        assert!(s.staged(0).is_none());
        refused(
            &mut s,
            &mut d,
            APP,
            &plain(wire::STAT, 0, 0, 0),
            Status::Access,
        );
        refused(&mut s, &mut d, APP, &save(69, 3, 1), Status::Access);
        // Another document in the same slot does not revive the old grant.
        full(&mut s, &mut d, 0)
            .write(0, 3, b"Notes", 5, fill(0, 4))
            .unwrap();
        refused(
            &mut s,
            &mut d,
            APP,
            &plain(wire::STAT, 0, 0, 0),
            Status::Access,
        );
        refused(&mut s, &mut d, APP, &save(69, 4, 1), Status::Access);
        s.grant(0, 0, 4, false).unwrap();
        assert_eq!(bound(&mut s, &mut d, 0, APP).stat(0).unwrap().length, 5);
    }
}

#[test]
fn an_app_saves_one_document_while_the_next_waits_and_gets_no_third() {
    let (mut s, mut d) = opened();
    let mut files = full(&mut s, &mut d, 0);
    files.write(3, 0, b"Derde", 50, fill(3, 1)).unwrap();
    let (h, data) = save(70, 2, 1);
    let token = call7(&mut s, &mut d, APP, &h, &data, 0).1;
    let before = snapshot(&s, &d);
    let missing = PER_DOMAIN - 1;
    for (app, object, revision, expected) in [
        (0, 1, 2, Status::Stale),
        (0, 0, 1, Status::Stale),
        (0, 2, 2, Status::NotFound),
        (0, missing, 0, Status::NotFound),
        (0, PER_DOMAIN, 0, Status::Access),
        (0, 2 * PER_DOMAIN, 0, Status::Access),
        (0, usize::MAX, 0, Status::Access),
        (DOCUMENT_APPS, 0, 2, Status::Access),
    ] {
        assert_eq!(s.grant(app, object, revision, true), Err(expected));
    }
    assert_eq!(snapshot(&s, &d), before);
    let (h, data) = append(70, 0, 2, 0, b"x");
    assert_eq!(call7(&mut s, &mut d, APP, &h, &data, token).0, Status::Ok);
    // A right on another document leaves the first one and its staged save.
    s.grant(0, 1, 1, true).unwrap();
    assert!(s.staged(0).is_some());
    let before = snapshot(&s, &d);
    assert_eq!(s.grant(0, 3, 1, true), Err(Status::Busy));
    assert_eq!(snapshot(&s, &d), before);
    let (h, data) = commit(70, 0, 2, 1);
    assert_eq!(call7(&mut s, &mut d, APP, &h, &data, token).0, Status::Ok);
    // The app gives the first one back, and Files can give a third.
    let mut end = plain(wire::END_GRANT, 0, 2, 0);
    end.0.count = 1;
    assert_eq!(call_in(&mut s, &mut d, 0, APP, &end), Status::Ok);
    let stat = plain(wire::STAT, 0, 0, 0);
    refused(&mut s, &mut d, APP, &stat, Status::Access);
    s.grant(0, 3, 1, true).unwrap();
    s.grant(0, 1, 1, true).unwrap();
    assert_eq!(
        bound(&mut s, &mut d, 0, APP).stat(1).unwrap().name[..4],
        *b"Buur"
    );
    // Ending it, also twice, leaves the app with nothing.
    let (mut h, data) = named(wire::BEGIN, 71, 1, 1, b"Buur");
    h.aux = 1;
    assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
    s.end_grant(0);
    s.end_grant(0);
    s.end_grant(usize::MAX);
    assert!(s.staged(0).is_none());
    for binding in [APP, Binding::Object(1), Binding::Object(usize::MAX)] {
        refused(
            &mut s,
            &mut d,
            binding,
            &plain(wire::STAT, 1, 0, 0),
            Status::Access,
        );
    }
}

#[test]
fn two_apps_do_not_share_a_grant() {
    let (mut s, mut d) = opened();
    let other = Binding::Object(1);
    refused(
        &mut s,
        &mut d,
        other,
        &plain(wire::STAT, 0, 0, 0),
        Status::Access,
    );
    s.grant(1, 0, 2, true).unwrap();
    let (h, data) = save(72, 2, 1);
    let token = call7(&mut s, &mut d, APP, &h, &data, 0).1;
    // Even with the same principal, request ID and token.
    for (h, data) in [append(72, 0, 2, 0, b"x"), abort(72, 0, 2)] {
        assert_eq!(
            call7(&mut s, &mut d, other, &h, &data, token).0,
            Status::Access
        );
    }
    refused(&mut s, &mut d, other, &save(73, 2, 1), Status::Busy);
    // A grant identifier is no create-only identifier.
    for id in 0..5 {
        refused(
            &mut s,
            &mut d,
            Binding::CreateOnly(id),
            &plain(wire::STAT, 0, 0, 0),
            Status::Access,
        );
    }
    s.end_grant(0);
    // The first of two savers wins; the other sees a conflict.
    bound(&mut s, &mut d, 0, other)
        .write(0, 2, b"Notes", 7, fill(0, 3))
        .unwrap();
    s.grant(0, 0, 3, true).unwrap();
    refused(&mut s, &mut d, APP, &save(74, 2, 1), Status::Stale);
}

#[test]
fn a_power_cut_during_an_app_save_keeps_the_old_or_the_new_document() {
    let (service, disk) = opened();
    let start = service_table(&service);
    let image = disk.settled();
    let run = |crash: Option<usize>| {
        let mut disk = SimDisk::from_image(image.clone());
        let mut s = Service::new(EPOCH, start, false);
        s.grant(0, 0, 2, true).unwrap();
        disk.crash_at = crash;
        let saved = bound(&mut s, &mut disk, 0, APP).write(0, 2, b"Notes", 5000, fill(0, 3));
        (s, disk, saved)
    };
    let (done, finished, saved) = run(None);
    saved.unwrap();
    let new = service_table(&done);
    assert!(finished.mutating_ops > 10);
    let (mut old_seen, mut new_seen) = (false, false);
    for crash in 0..finished.mutating_ops {
        let (mut s, disk, saved) = run(Some(crash));
        assert!(saved.is_err());
        // No new right on a service that no longer knows its own state.
        if s.grant(1, 0, 2, true).is_err() {
            assert_eq!(s.grant(1, 0, 2, true), Err(Status::Unknown));
        }
        let pending = disk.pending.len();
        let mut images: Vec<_> = (0..=pending)
            .map(|keep| disk.crash_image(keep, None))
            .collect();
        images.extend((0..pending).map(|keep| disk.crash_image(keep, Some(170))));
        images.extend((0..2).map(|parity| disk.crash_subset(|i| i % 2 == parity)));
        for image in images {
            let table = common::recover(image.clone()).unwrap();
            assert!(table == start || table == new, "crash {crash}");
            old_seen |= table == start;
            new_seen |= table == new;
            // The recovered service has no grant until Files gives a new one.
            let mut disk = SimDisk::from_image(image);
            let mut s = Service::new(EPOCH + 1, table, false);
            let revision = table.entries[0].revision;
            let mut stat = Header::new(wire::STAT, 1, EPOCH + 1, 0);
            assert_eq!(call(&mut s, &mut disk, APP, &stat, &[]), Status::Access);
            s.grant(0, 0, revision, false).unwrap();
            stat.request_id = 2;
            assert_eq!(call(&mut s, &mut disk, APP, &stat, &[]), Status::Ok);
        }
    }
    assert!(old_seen && new_seen);
}

/// GRANT of `object` at `revision` to `app`; `count` 1 also lets it save.
fn give(app: u64, object: u64, revision: u64, count: u32) -> (Header, Vec<u8>) {
    let (mut h, data) = plain(wire::GRANT, object, revision, app);
    h.count = count;
    (h, data)
}

fn call_in(
    s: &mut Service,
    d: &mut SimDisk,
    domain: usize,
    binding: Binding,
    (h, data): &(Header, Vec<u8>),
) -> Status {
    status(&wire::header(&s.handle_bound(
        domain,
        binding,
        &wire::encode(h, data),
        d,
    )))
}

#[test]
fn only_files_gives_a_grant() {
    let (mut s, mut d) = opened();
    s.end_grant(0);
    s.grant(1, 1, 1, true).unwrap();
    let portal = Binding::CreateOnly(s.open_create_only(0).unwrap());
    for binding in [APP, Binding::Object(1), Binding::ReadOnly, portal] {
        refused(&mut s, &mut d, binding, &give(0, 0, 2, 1), Status::Access);
        refused(&mut s, &mut d, binding, &give(1, 0, 2, 1), Status::Access);
    }
    // Init, the settings client and the project service, each for an object of
    // its own domain and for a document of Files.
    full(&mut s, &mut d, 1)
        .write(8, 0, b"Eigen", 5, fill(8, 1))
        .unwrap();
    for domain in 1..4 {
        for object in [0, (domain * PER_DOMAIN) as u64] {
            let request = give(0, object, if object == 0 { 2 } else { 1 }, 1);
            assert_eq!(
                call_in(&mut s, &mut d, domain, Binding::Full, &request),
                Status::Access
            );
        }
    }
    let stat = plain(wire::STAT, 0, 0, 0);
    refused(&mut s, &mut d, APP, &stat, Status::Access);
    // Files gets the reason of a refusal, and nothing else changes.
    for (request, expected) in [
        (give(0, 0, 1, 1), Status::Stale),
        (give(0, 2, 2, 1), Status::NotFound),
        (give(0, 8, 1, 1), Status::Access),
    ] {
        refused(&mut s, &mut d, Binding::Full, &request, expected);
    }
    for (count, saves) in [(0, Status::Access), (1, Status::Ok)] {
        let (h, data) = give(0, 0, 2, count);
        let before = snapshot(&s, &d);
        assert_eq!(
            call7(&mut s, &mut d, Binding::Full, &h, &data, 0).0,
            Status::Ok
        );
        assert_eq!(snapshot(&s, &d), before);
        assert_eq!(call(&mut s, &mut d, APP, &stat.0, &stat.1), Status::Ok);
        let (h, data) = save(80, 2, 1);
        assert_eq!(call(&mut s, &mut d, APP, &h, &data), saves);
    }
}

#[test]
fn a_grant_is_ended_by_files_by_init_and_by_its_own_app_only() {
    let end = |domain: usize, app| plain(wire::END_GRANT, (domain * PER_DOMAIN) as u64, 0, app);
    for (domain, binding) in [(0, Binding::Full), (1, Binding::Full), (0, APP)] {
        let (mut s, mut d) = opened();
        s.grant(1, 1, 1, true).unwrap();
        let portal = Binding::CreateOnly(s.open_create_only(0).unwrap());
        let (h, data) = save(81, 2, 1);
        assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
        for binding in [Binding::Object(1), Binding::ReadOnly, portal] {
            refused(&mut s, &mut d, binding, &end(0, 0), Status::Access);
        }
        for other in [2, 3] {
            assert_eq!(
                call_in(&mut s, &mut d, other, Binding::Full, &end(other, 0)),
                Status::Access
            );
        }
        assert!(s.staged(0).is_some());
        // Once for the right and its staged save, and again without any.
        for _ in 0..2 {
            assert_eq!(
                call_in(&mut s, &mut d, domain, binding, &end(domain, 0)),
                Status::Ok
            );
            assert!(s.staged(0).is_none());
            refused(
                &mut s,
                &mut d,
                APP,
                &plain(wire::STAT, 0, 0, 0),
                Status::Access,
            );
        }
        // The other app keeps its right.
        assert_eq!(
            bound(&mut s, &mut d, 0, Binding::Object(1))
                .stat(1)
                .unwrap()
                .revision,
            1
        );
    }
}

#[test]
fn a_named_document_ends_only_the_right_on_that_document() {
    let named = |object: usize| {
        let mut end = plain(wire::END_GRANT, 0, 2, 0);
        end.0.count = object as u32 + 1;
        end
    };
    for binding in [Binding::Full, APP] {
        let (mut s, mut d) = opened();
        let (h, data) = save(82, 2, 1);
        assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
        // The app gives up documents that it does not have (any more).
        for other in 1..PER_DOMAIN {
            let status = call_in(&mut s, &mut d, 0, binding, &named(other));
            assert_eq!(status, Status::Ok);
        }
        // Nor a right on this document that was given at another revision.
        for revision in [1, 3] {
            let mut late = named(0);
            late.0.revision = revision;
            assert_eq!(call_in(&mut s, &mut d, 0, binding, &late), Status::Ok);
        }
        assert!(s.staged(0).is_some());
        assert_eq!(bound(&mut s, &mut d, 0, APP).stat(0).unwrap().revision, 2);
        let status = call_in(&mut s, &mut d, 0, binding, &named(0));
        assert_eq!(status, Status::Ok);
        assert!(s.staged(0).is_none());
        let stat = plain(wire::STAT, 0, 0, 0);
        refused(&mut s, &mut d, APP, &stat, Status::Access);
        // An app cannot name the right of the other one.
        let mut foreign = named(1);
        foreign.0.aux = 1;
        refused(&mut s, &mut d, APP, &foreign, Status::Access);
    }
}

#[test]
fn a_new_grant_on_the_same_document_takes_the_unfinished_save_along() {
    let (mut s, mut d) = opened();
    let (h, data) = save(82, 2, 1);
    assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
    s.grant(0, 0, 2, true).unwrap();
    assert!(s.staged(0).is_none());
    let (h, data) = save(83, 2, 1);
    assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
}

/// What init sends when document app or Files `place` has ended.
fn ended(place: usize) -> (Header, Vec<u8>) {
    plain(wire::END_GRANT, PER_DOMAIN as u64, 0, place as u64)
}

#[test]
fn an_ended_app_gets_no_right_again() {
    let (mut s, mut d) = opened();
    let (stat, grant) = (plain(wire::STAT, 0, 0, 0), give(0, 0, 2, 1));
    // Files and the app itself end a right, and Files can give it again.
    for binding in [Binding::Full, APP] {
        let end = plain(wire::END_GRANT, 0, 0, 0);
        assert_eq!(call_in(&mut s, &mut d, 0, binding, &end), Status::Ok);
        let given = call_in(&mut s, &mut d, 0, Binding::Full, &grant);
        assert_eq!(given, Status::Ok);
    }
    let init = call_in(&mut s, &mut d, 1, Binding::Full, &ended(0));
    assert_eq!(init, Status::Ok);
    refused(&mut s, &mut d, Binding::Full, &grant, Status::Access);
    // What the app left in the queue does not count.
    refused(&mut s, &mut d, APP, &stat, Status::Access);
    refused(&mut s, &mut d, APP, &save(70, 2, 3), Status::Access);
    let other = call_in(&mut s, &mut d, 0, Binding::Full, &give(1, 0, 2, 1));
    assert_eq!(other, Status::Ok);
}

#[test]
fn a_save_that_files_left_does_not_keep_the_apps_out() {
    for tokened in [false, true] {
        let (mut s, mut d) = opened();
        stage_full(&mut s, &mut d, tokened);
        let save = save(71, 2, 3);
        refused(&mut s, &mut d, APP, &save, Status::Busy);
        // Only init can say it.
        for (domain, binding) in [(0, Binding::Full), (0, APP), (2, Binding::Full)] {
            let mut request = ended(wire::FILES);
            request.0.object = (domain * PER_DOMAIN) as u64;
            let status = call_in(&mut s, &mut d, domain, binding, &request);
            assert_eq!(status, Status::Invalid);
        }
        assert!(s.staged(0).is_some());
        for _ in 0..2 {
            let init = call_in(&mut s, &mut d, 1, Binding::Full, &ended(wire::FILES));
            assert_eq!(init, Status::Ok);
            assert!(s.staged(0).is_none());
            // Files left this in its own queue, which is read after that of init.
            for late in [begin(72, 1, 1, 3), give(1, 1, 1, 1)] {
                refused(&mut s, &mut d, Binding::Full, &late, Status::Access);
            }
        }
        // The right stays, and the app can save.
        assert_eq!(call(&mut s, &mut d, APP, &save.0, &save.1), Status::Ok);
    }
}

#[test]
fn malformed_grant_requests_are_invalid() {
    let (mut s, mut d) = opened();
    let apps = DOCUMENT_APPS as u64;
    let (mut named_grant, data) = named(wire::GRANT, 90, 0, 2, b"Notes");
    named_grant.count = 1;
    // A name length without the name itself.
    let mut nameless = give(0, 0, 2, 1);
    nameless.0.name_length = 5;
    let mut counted = plain(wire::END_GRANT, 0, 0, 0);
    counted.0.count = PER_DOMAIN as u32 + 1;
    counted.0.revision = 1;
    let mut unversioned = plain(wire::END_GRANT, 0, 0, 0);
    unversioned.0.count = 1;
    for request in [
        give(apps, 0, 2, 1),
        give(u64::MAX, 0, 2, 1),
        give(0, 0, 0, 1),
        give(0, 0, 2, 2),
        (named_grant, data),
        nameless,
        plain(wire::END_GRANT, 0, 0, apps),
        plain(wire::END_GRANT, 0, 2, 0),
        plain(wire::END_GRANT, 1, 0, 0),
        counted,
        unversioned,
    ] {
        refused(&mut s, &mut d, Binding::Full, &request, Status::Invalid);
    }
    // Init reports an ended app, and never one document.
    let mut one = ended(0);
    one.0.count = 1;
    one.0.revision = 2;
    let status = call_in(&mut s, &mut d, 1, Binding::Full, &one);
    assert_eq!(status, Status::Invalid);
    assert_eq!(bound(&mut s, &mut d, 0, APP).stat(0).unwrap().revision, 2);
}

#[test]
fn a_sender_gets_only_the_binding_of_its_own_ingress() {
    let (clients, apps) = ([11, 12, 13, 14], [21, 22]);
    let who = |ingress, sender| service::identify(ingress, sender, &clients, &apps);
    for ingress in 0..6 {
        for sender in 0..30 {
            let expected = match (ingress, sender) {
                (0, 11) | (1, 12) | (2, 13) | (3, 14) => Some((ingress, Binding::Full)),
                // On init's ingress, but only the kernel-stamped sender counts.
                (1, 21) => Some((0, Binding::Object(0))),
                (1, 22) => Some((0, Binding::Object(1))),
                _ => None,
            };
            assert_eq!(who(ingress, sender), expected, "{ingress} {sender}");
        }
    }
    // An image without document apps names none, not even sender 0.
    for sender in [0, 21, 22] {
        assert_eq!(service::identify(1, sender, &clients, &[0, 0]), None);
    }
    // The number of an app never gives the rights of a client.
    for ingress in 0..4 {
        let found = service::identify(ingress, 21, &[21; 4], &apps);
        assert_eq!(found, (ingress == 1).then_some((0, Binding::Object(0))));
    }
}

#[test]
fn an_app_cannot_take_the_room_that_files_needs() {
    const LARGEST: usize = 16;
    for v7 in [false, true] {
        let (mut s, mut d) = opened();
        let mut revision = 2;
        let mut refusals = 0;
        for round in 0..12 {
            let used = s.table().domain_chunks(0);
            let mut accepted = false;
            for chunks in (0..=LARGEST).rev() {
                let (h, data) = save(100 + round, revision, chunks * CHUNK);
                let status = if v7 {
                    call7(&mut s, &mut d, APP, &h, &data, 0).0
                } else {
                    call(&mut s, &mut d, APP, &h, &data)
                };
                let fits = used + chunks + LARGEST <= quota(0);
                let expected = if fits { Status::Ok } else { Status::Quota };
                assert_eq!(status, expected, "{used} + {chunks}");
                if fits {
                    s.end_grant(0);
                    s.grant(0, 0, revision, true).unwrap();
                    let save = bound(&mut s, &mut d, 0, APP).write(
                        0,
                        revision,
                        b"Notes",
                        chunks * CHUNK,
                        fill(0, revision),
                    );
                    revision = save.unwrap().0;
                    accepted = true;
                    break;
                }
                refusals += 1;
            }
            assert!(accepted);
            // Still true after the largest save that the app can make.
            let (h, data) = begin(200 + round, 7, 0, LARGEST * CHUNK);
            assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
            let (h, data) = abort(200 + round, 7, 0);
            assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
        }
        assert_ne!(refusals, 0);
        // An older revision stays a conflict, also without room.
        let (h, data) = save(300, 2, LARGEST * CHUNK);
        assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Stale);
    }
}

#[cfg(feature = "l2-install")]
#[test]
fn an_install_of_files_replaces_a_staged_app_save() {
    for v7 in [false, true] {
        for (h, data) in [install_begin(65, 6, 4), install_collection(3)] {
            let (mut s, mut d) = opened();
            let (own, own_data) = save(64, 2, 5);
            assert_eq!(call7(&mut s, &mut d, APP, &own, &own_data, 0).0, Status::Ok);
            let status = if v7 {
                call7(&mut s, &mut d, Binding::Full, &h, &data, 0).0
            } else {
                call(&mut s, &mut d, Binding::Full, &h, &data)
            };
            assert_eq!(status, Status::Ok, "op {} v7 {v7}", h.operation);
            assert!(s.session(0).is_none());
        }
    }
    // An upload of Files itself still refuses an install.
    let (mut s, mut d) = opened();
    stage_full(&mut s, &mut d, true);
    let (h, data) = install_begin(65, 6, 4);
    refused(&mut s, &mut d, Binding::Full, &(h, data), Status::Busy);
}

#[test]
fn a_stat_tells_an_app_only_about_the_document() {
    let (mut s, mut d) = opened();
    let mut files = full(&mut s, &mut d, 0);
    files.meta(0, 2, 0x12, 7, 1).unwrap();
    let all = full(&mut s, &mut d, 0).stat(0).unwrap();
    assert!(all.modified != 0 && all.request_id != 0);
    assert_eq!((all.tags, all.kind, all.collection), (0x12, 7, 1));
    let app = bound(&mut s, &mut d, 0, APP).stat(0).unwrap();
    assert_eq!((app.modified, app.request_id), (0, 0));
    assert_eq!((app.tags, app.kind, app.collection), (0, 0, 0));
    assert_eq!(
        (app.revision, app.name, app.length, app.content_sum),
        (all.revision, all.name, all.length, all.content_sum)
    );
}

#[test]
fn an_app_waits_for_an_untokened_save_of_files() {
    let (mut s, mut d) = opened();
    let token = stage_full(&mut s, &mut d, false);
    refused(&mut s, &mut d, APP, &save(60, 2, 5), Status::Busy);
    finish_full(&mut s, &mut d, token);
}

#[test]
fn a_read_only_service_gives_and_ends_a_right_to_read() {
    let (s, mut d) = opened();
    let mut s = Service::new(EPOCH, service_table(&s), true);
    let stat = plain(wire::STAT, 0, 0, 0);
    let (h, data) = give(0, 0, 2, 1);
    assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
    assert_eq!(call(&mut s, &mut d, APP, &stat.0, &stat.1), Status::Ok);
    refused(&mut s, &mut d, APP, &save(61, 2, 5), Status::Access);
    let end = plain(wire::END_GRANT, PER_DOMAIN as u64, 0, 0);
    assert_eq!(call_in(&mut s, &mut d, 1, Binding::Full, &end), Status::Ok);
    refused(&mut s, &mut d, APP, &stat, Status::Access);
}

#[test]
fn an_uncertain_service_gives_no_right() {
    let (mut s, mut d) = opened();
    let (h, data) = begin(60, 6, 0, 0);
    assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
    d.fail_once_at = Some(d.mutating_ops + 1);
    let (h, data) = commit(60, 6, 0, 0);
    assert_eq!(
        call(&mut s, &mut d, Binding::Full, &h, &data),
        Status::Unknown
    );
    assert_eq!(s.grant(1, 1, 1, false), Err(Status::Unknown));
    // Who may give one is decided before the state of the service.
    for domain in 1..4 {
        let request = give(1, (domain * PER_DOMAIN) as u64, 1, 0);
        let status = call_in(&mut s, &mut d, domain, Binding::Full, &request);
        assert_eq!(status, Status::Access);
    }
    let request = give(1, 1, 1, 0);
    let status = call_in(&mut s, &mut d, 0, Binding::Full, &request);
    assert_eq!(status, Status::Unknown);
}

#[test]
fn the_save_of_an_ended_client_did_not_happen_and_its_successor_can_save() {
    for tokened in [false, true] {
        let mut d = SimDisk::v5();
        let mut s = Service::recover(EPOCH, false, &mut d).unwrap();
        let object = (3 * PER_DOMAIN) as u64;
        let send = |s: &mut Service, d: &mut SimDisk, (h, data): &(Header, Vec<u8>), token| {
            let reply = if tokened {
                s.handle_for(3, 70, &upload::encode(h, data, token), d)
            } else {
                s.handle(3, &wire::encode(h, data), d)
            };
            let token = if tokened { upload::token(&reply) } else { 0 };
            (status(&wire::header(&reply)), token)
        };
        let (_, token) = send(&mut s, &mut d, &begin(1, object, 0, 3), 0);
        send(&mut s, &mut d, &append(1, object, 0, 0, b"old"), token);
        assert!(s.staged(3).is_some());
        // Another client's save goes on.
        let files = stage_full(&mut s, &mut d, tokened);

        let (table, writes) = (*s.table(), d.mutating_ops);
        assert!(s.end_client(3));
        assert!(!s.end_client(3), "a second notice changes nothing");
        assert!(!s.end_client(4));
        assert_eq!((*s.table(), d.mutating_ops), (table, writes));
        assert_ne!(
            send(&mut s, &mut d, &commit(1, object, 0, 3), token).0,
            Status::Ok
        );

        let (begun, token) = send(&mut s, &mut d, &begin(2, object, 0, 3), 0);
        assert_eq!(begun, Status::Ok);
        for request in [append(2, object, 0, 0, b"new"), commit(2, object, 0, 3)] {
            assert_eq!(send(&mut s, &mut d, &request, token).0, Status::Ok);
        }
        assert_eq!(s.table().entries[object as usize].revision, 1);
        finish_full(&mut s, &mut d, files);
    }
}

#[test]
fn an_ended_client_takes_no_right_of_an_app_or_a_restore_along() {
    let (mut s, mut d) = opened();
    let id = s.open_create_only(0).unwrap();
    let (h, data) = begin(60, FULL_SLOT, 0, 3);
    assert_eq!(
        call(&mut s, &mut d, Binding::CreateOnly(id), &h, &data),
        Status::Ok
    );
    assert!(!s.end_client(0));
    assert_eq!(s.staged(0).unwrap().binding(), id);
}

fn service_table(s: &Service) -> Table {
    *s.table()
}

// === A second document at a conflict (ADR-CONFLICT-COPY-20261224) =============

/// BEGIN, APPEND and COMMIT of a second document; `known` is what the app has.
fn beside(id: u64, known: u64, length: usize) -> [(Header, Vec<u8>); 3] {
    let mut all = [
        begin(id, 0, known, length),
        append(id, 0, known, 0, &vec![b'c'; length]),
        commit(id, 0, known, length),
    ];
    for at in [0, 2] {
        all[at].0.count = wire::BESIDE;
    }
    (all[0].0.length, all[0].0.name_length) = (0, 0);
    all[0].1.clear();
    all
}

/// All three through app 0: the place, and the first revision there.
fn copy(s: &mut Service, d: &mut SimDisk, id: u64, known: u64) -> Result<(u64, u64), Status> {
    let mut place = 0;
    let mut revision = 0;
    for (h, data) in beside(id, known, 5) {
        let answer = wire::header(&s.handle_bound(0, APP, &wire::encode(&h, &data), d));
        match status(&answer) {
            Status::Ok => {}
            other => return Err(other),
        }
        if h.operation == wire::BEGIN {
            place = u64::from(answer.count);
        }
        revision = answer.revision;
    }
    Ok((place, revision))
}

/// `opened`, and then Files saves slot 0 again (revision 3) with labels.
fn changed() -> (Service, SimDisk) {
    let (mut s, mut d) = opened();
    full(&mut s, &mut d, 0).meta(0, 2, 5, 1, 0).unwrap();
    (s, d)
}

#[test]
fn a_conflict_can_become_a_second_document_and_the_right_moves() {
    let (mut s, mut d) = changed();
    s.grant(1, 0, 3, false).unwrap();
    let first = s.table().entries[0];
    assert_eq!(copy(&mut s, &mut d, 80, 2), Ok((3, 1)));
    assert!(s.table().entries[0] == first);
    let made = s.table().entries[3];
    assert_eq!((made.name(), made.length()), (&b"Notes (2)"[..], 5));
    assert_eq!((made.tags, made.kind, made.collection), (0, 0, 0));
    assert_eq!(made.history_count, 0);
    // The right is on the new document only, and its saves are ordinary ones.
    refused(
        &mut s,
        &mut d,
        APP,
        &plain(wire::STAT, 0, 0, 0),
        Status::Access,
    );
    assert_eq!(copy(&mut s, &mut d, 81, 2), Err(Status::Access));
    let mut app = bound(&mut s, &mut d, 0, APP);
    assert_eq!(app.stat(3).unwrap().revision, 1);
    assert_eq!(app.write(3, 1, b"Notes (2)", 9, fill(0, 4)).unwrap().0, 2);
    // The other app keeps its own right.
    let other = Binding::Object(1);
    assert_eq!(bound(&mut s, &mut d, 0, other).stat(0).unwrap().revision, 3);
    // It is on the disk.
    let mut again = Service::recover(EPOCH, false, &mut d).unwrap();
    assert_eq!(full(&mut again, &mut d, 0).stat(3).unwrap().length, 9);
}

#[test]
fn without_a_change_by_somebody_else_there_is_no_second_document() {
    let (mut s, mut d) = opened();
    for known in [1, 2, 3] {
        refused(
            &mut s,
            &mut d,
            APP,
            &beside(82, known, 1)[0],
            Status::Invalid,
        );
    }
    // Its own saves are no conflict, also under the revision before them.
    bound(&mut s, &mut d, 0, APP)
        .write(0, 2, b"Notes", 9, fill(0, 3))
        .unwrap();
    for known in [2, 3] {
        refused(
            &mut s,
            &mut d,
            APP,
            &beside(83, known, 1)[0],
            Status::Invalid,
        );
    }
    full(&mut s, &mut d, 0).rename(0, 3, b"Anders").unwrap();
    // An app that already has the new revision can save as usual.
    refused(&mut s, &mut d, APP, &beside(84, 4, 1)[0], Status::Invalid);
    assert_eq!(copy(&mut s, &mut d, 85, 3), Ok((3, 1)));
    assert_eq!(s.table().entries[3].name(), b"Anders (2)");
    // A copy is a document like another: no conflict until somebody changes it.
    let (mut h, data) = beside(86, 0, 1)[0].clone();
    h.object = 3;
    refused(&mut s, &mut d, APP, &(h, data), Status::Invalid);
    // A new right on the changed document is no conflict either.
    s.end_grant(0);
    s.grant(0, 0, 4, true).unwrap();
    refused(&mut s, &mut d, APP, &beside(87, 2, 1)[0], Status::Invalid);
}

#[test]
fn opening_a_changed_document_again_keeps_its_conflict() {
    let (mut s, mut d) = changed();
    let revision = s.table().entries[0].revision;
    s.grant(0, 0, revision, true).unwrap();
    assert_eq!(copy(&mut s, &mut d, 85, revision - 1), Ok((3, 1)));
    // The new right on the first document starts anew: that one copy was made.
    s.grant(0, 0, revision, true).unwrap();
    refused(
        &mut s,
        &mut d,
        APP,
        &beside(87, revision, 1)[0],
        Status::Invalid,
    );
}

#[test]
fn a_second_document_needs_a_right_to_save_and_no_other_binding_can_ask() {
    let (mut s, mut d) = changed();
    let id = s.open_create_only(0).unwrap();
    let token = stage_full(&mut s, &mut d, true);
    for binding in [Binding::Full, Binding::ReadOnly, Binding::CreateOnly(id)] {
        refused(
            &mut s,
            &mut d,
            binding,
            &beside(88, 2, 1)[0],
            Status::Access,
        );
    }
    refused(&mut s, &mut d, APP, &beside(88, 2, 1)[0], Status::Busy);
    finish_full(&mut s, &mut d, token);
    refused(
        &mut s,
        &mut d,
        Binding::Object(1),
        &beside(88, 2, 1)[0],
        Status::Access,
    );
    let (mut h, _) = beside(88, 2, 1)[0].clone();
    (h.length, h.name_length) = (3, 3);
    refused(&mut s, &mut d, APP, &(h, b"Mij".to_vec()), Status::Invalid);
    s.grant(0, 0, 3, false).unwrap();
    full(&mut s, &mut d, 0).meta(0, 3, 6, 1, 0).unwrap();
    refused(&mut s, &mut d, APP, &beside(88, 3, 1)[0], Status::Access);
}

#[test]
fn begin_and_commit_of_a_second_document_belong_together() {
    let (mut s, mut d) = changed();
    let steps = beside(89, 2, 1);
    let mut plain_commit = steps[2].clone();
    plain_commit.0.count = 0;
    for (h, data) in &steps[..2] {
        assert_eq!(call(&mut s, &mut d, APP, h, data), Status::Ok);
    }
    let place = |request: &(Header, Vec<u8>)| {
        let mut moved = request.clone();
        moved.0.object = 3;
        moved
    };
    // The app has no right on the place before COMMIT.
    refused(
        &mut s,
        &mut d,
        APP,
        &plain(wire::STAT, 3, 0, 0),
        Status::Access,
    );
    refused(&mut s, &mut d, APP, &place(&steps[2]), Status::Access);
    let before = *s.table();
    assert_eq!(
        call(&mut s, &mut d, APP, &plain_commit.0, &[]),
        Status::Invalid
    );
    assert!(*s.table() == before);
    assert_eq!(call(&mut s, &mut d, APP, &steps[2].0, &[]), Status::Ok);
    // An ordinary save cannot end as a second document.
    let (mut s, mut d) = opened();
    for (h, data) in [save(90, 2, 1), append(90, 0, 2, 0, b"x")] {
        assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
    }
    let last = beside(90, 2, 1)[2].clone();
    let before = *s.table();
    assert_eq!(call(&mut s, &mut d, APP, &last.0, &[]), Status::Invalid);
    assert!(*s.table() == before);
}

#[test]
fn a_second_document_takes_no_place_that_can_come_back() {
    let (mut s, mut d) = changed();
    let mut files = full(&mut s, &mut d, 0);
    files.write(3, 0, b"Weg", 5, fill(3, 1)).unwrap();
    files.delete(3, 1).unwrap();
    files.write(4, 0, b"Leeg", 5, fill(4, 1)).unwrap();
    files.delete(4, 1).unwrap();
    files.purge(4, 2).unwrap();
    // The purged place counts on.
    assert_eq!(copy(&mut s, &mut d, 91, 2), Ok((4, 4)));
    let made = s.table().entries[4];
    assert_eq!(made.created, made.modified);
    let mut files = full(&mut s, &mut d, 0);
    files.restore(3, 2, 1).unwrap();
    assert_eq!(&files.stat(3).unwrap().name[..3], b"Weg");
    // The app can save the copy under the revision that it got.
    bound(&mut s, &mut d, 0, APP)
        .write(4, 4, b"Notes (2)", 1, fill(0, 5))
        .unwrap();
}

#[test]
fn a_change_between_begin_and_commit_is_seen() {
    let (mut s, mut d) = changed();
    let mut files = full(&mut s, &mut d, 0);
    files.write(3, 0, b"Leeg", 5, fill(3, 1)).unwrap();
    files.delete(3, 1).unwrap();
    files.purge(3, 2).unwrap();
    let steps = beside(92, 2, 1);
    let start = |s: &mut Service, d: &mut SimDisk| {
        for (h, data) in &steps[..2] {
            assert_eq!(call(s, d, APP, h, data), Status::Ok);
        }
    };
    start(&mut s, &mut d);
    // Another document gets the name that the copy would have.
    full(&mut s, &mut d, 0).rename(1, 1, b"Notes (2)").unwrap();
    assert_eq!(call(&mut s, &mut d, APP, &steps[2].0, &[]), Status::Ok);
    assert_eq!(s.table().entries[3].name(), b"Notes (3)");

    let (mut s, mut d) = changed();
    let mut files = full(&mut s, &mut d, 0);
    files.write(3, 0, b"Leeg", 5, fill(3, 1)).unwrap();
    files.delete(3, 1).unwrap();
    files.purge(3, 2).unwrap();
    start(&mut s, &mut d);
    // The place is not the one of BEGIN any more.
    full(&mut s, &mut d, 0).purge(3, 3).unwrap();
    let before = *s.table();
    assert_eq!(call(&mut s, &mut d, APP, &steps[2].0, &[]), Status::Stale);
    assert!(*s.table() == before);
    // The right stays on the first document.
    assert_eq!(bound(&mut s, &mut d, 0, APP).stat(0).unwrap().revision, 3);

    // The first document goes: the right and the upload go with it.
    start(&mut s, &mut d);
    full(&mut s, &mut d, 0).delete(0, 3).unwrap();
    assert_eq!(call(&mut s, &mut d, APP, &steps[2].0, &[]), Status::Access);
}

/// A purged place gets another document, and another right moves to it. The name of the
/// first right there is older than everything on it, so it still means the first right.
#[test]
fn a_right_is_not_ended_by_an_older_name_of_its_place() {
    let (mut s, mut d) = changed();
    assert_eq!(copy(&mut s, &mut d, 93, 2), Ok((3, 1)));
    s.grant(0, 3, 1, true).unwrap();
    full(&mut s, &mut d, 0).rename(3, 1, b"Plan").unwrap();
    for (mut h, data) in beside(94, 1, 1) {
        h.object = 3;
        assert_eq!(call(&mut s, &mut d, APP, &h, &data), Status::Ok);
    }
    assert_eq!(s.table().entries[4].name(), b"Plan (2)");
    for operation in [wire::DELETE, wire::PURGE] {
        let (h, data) = plain(operation, 3, s.table().entries[3].revision, 0);
        assert_eq!(call(&mut s, &mut d, Binding::Full, &h, &data), Status::Ok);
    }
    s.grant(0, 0, 3, true).unwrap();
    full(&mut s, &mut d, 0).rename(0, 3, b"Other").unwrap();
    let (place, revision) = copy(&mut s, &mut d, 95, 3).unwrap();
    assert!(place == 3 && revision > 1);
    let mut end = plain(wire::END_GRANT, 0, 1, 0);
    end.0.count = 4;
    assert_eq!(call(&mut s, &mut d, Binding::Full, &end.0, &[]), Status::Ok);
    for (object, expected) in [(3, Status::Ok), (4, Status::Access)] {
        let stat = plain(wire::STAT, object, 0, 0);
        assert_eq!(call(&mut s, &mut d, APP, &stat.0, &[]), expected);
    }
}

#[test]
fn files_can_end_a_right_that_moved() {
    // As Files gave it, as the document that it names now, as an app names it that read a
    // later version first, and one that names no right.
    let names = [(1, 2, true), (4, 1, true), (4, 2, true), (1, 3, false)];
    for (count, revision, ends) in names {
        let (mut s, mut d) = changed();
        assert_eq!(copy(&mut s, &mut d, 93, 2), Ok((3, 1)));
        let mut end = plain(wire::END_GRANT, 0, revision, 0);
        end.0.count = count;
        assert_eq!(call(&mut s, &mut d, Binding::Full, &end.0, &[]), Status::Ok);
        let stat = plain(wire::STAT, 3, 0, 0);
        let expected = if ends { Status::Access } else { Status::Ok };
        assert_eq!(call(&mut s, &mut d, APP, &stat.0, &[]), expected);
    }
    // Files can give the first document again: that is another right, with its own end.
    for again in [false, true] {
        let (mut s, mut d) = changed();
        if again {
            // The right that moves then has the same name as the later one.
            s.grant(0, 0, 3, true).unwrap();
        }
        assert_eq!(copy(&mut s, &mut d, 93, 2), Ok((3, 1)));
        s.grant(0, 0, 3, true).unwrap();
        let mut end = plain(wire::END_GRANT, 0, 3, 0);
        end.0.count = 1;
        for copy in [Status::Ok, if again { Status::Access } else { Status::Ok }] {
            assert_eq!(call(&mut s, &mut d, Binding::Full, &end.0, &[]), Status::Ok);
            for (object, expected) in [(0, Status::Access), (3, copy)] {
                let stat = plain(wire::STAT, object, 0, 0);
                assert_eq!(call(&mut s, &mut d, APP, &stat.0, &[]), expected);
            }
        }
    }
    // Also after a second move.
    let (mut s, mut d) = changed();
    assert_eq!(copy(&mut s, &mut d, 94, 2), Ok((3, 1)));
    full(&mut s, &mut d, 0).rename(3, 1, b"Notes (2)").unwrap();
    let steps = beside(95, 1, 1).map(|(mut h, data)| {
        h.object = 3;
        (h, data)
    });
    for (h, data) in &steps {
        assert_eq!(call(&mut s, &mut d, APP, h, data), Status::Ok);
    }
    assert_eq!(s.table().entries[4].name(), b"Notes (3)");
    let mut end = plain(wire::END_GRANT, 0, 2, 0);
    end.0.count = 1;
    assert_eq!(call(&mut s, &mut d, Binding::Full, &end.0, &[]), Status::Ok);
    refused(
        &mut s,
        &mut d,
        APP,
        &plain(wire::STAT, 4, 0, 0),
        Status::Access,
    );
}

#[test]
fn a_full_store_refuses_a_second_document() {
    let (mut s, mut d) = changed();
    for object in 3..PER_DOMAIN as u64 {
        let mut files = full(&mut s, &mut d, 0);
        files.write(object, 0, b"Vol", 1, fill(object, 1)).unwrap();
    }
    refused(&mut s, &mut d, APP, &beside(96, 2, 1)[0], Status::Full);
}

#[test]
fn the_number_comes_before_the_extension_and_the_name_always_fits() {
    let long = "Een heel lange naam voor een tab";
    for (name, expected) in [
        ("Budget.csv", "Budget (2).csv"),
        ("Budget", "Budget (2)"),
        ("Budget (2).csv", "Budget (3).csv"),
        ("Budget (999)", "Budget (1000)"),
        ("Budget (1000)", "Budget (1000) (2)"),
        ("Budget (0)", "Budget (2)"),
        ("Budget ()", "Budget () (2)"),
        (" (4)", " (4) (2)"),
        (".csv", ".csv (2)"),
        ("Jaar 1. deel", "Jaar 1. deel (2)"),
        (long, "Een heel lange naam voor een (2)"),
        ("ΣΣΣΣΣΣΣΣΣΣΣΣΣΣ.csv", "ΣΣΣΣΣΣΣΣΣΣΣΣ (2).csv"),
        (
            "a.0123456789012345678901234567",
            "a.01234567890123456789012345 (2)",
        ),
    ] {
        let (mut s, mut d) = opened();
        full(&mut s, &mut d, 0)
            .rename(0, 2, name.as_bytes())
            .unwrap();
        assert_eq!(copy(&mut s, &mut d, 97, 2), Ok((3, 1)));
        let made = s.table().entries[3];
        let made = core::str::from_utf8(made.name()).unwrap();
        assert_eq!(made, expected, "{name}");
    }
}

/// A cut or a failure at every write and flush of COMMIT leaves the first document
/// and either all of the second one or nothing.
#[test]
fn a_second_document_is_stored_completely_or_not_at_all() {
    let steps = beside(98, 2, 5);
    for fail_once in [false, true] {
        for at in 0.. {
            let (mut s, mut d) = changed();
            for (h, data) in &steps[..2] {
                assert_eq!(call(&mut s, &mut d, APP, h, data), Status::Ok);
            }
            let first = s.table().entries[0];
            let point = Some(d.mutating_ops + at);
            if fail_once {
                d.fail_once_at = point;
            } else {
                d.crash_at = point;
            }
            let answer = call(&mut s, &mut d, APP, &steps[2].0, &[]);
            if answer == Status::Ok {
                assert!(at > 4, "{at}");
                break;
            }
            // Not stored for certain, or the instance closes.
            assert_eq!(s.uncertain(), answer == Status::Unknown, "{answer:?}");
            for keep in 0..=d.pending.len() {
                for tear in [None, Some(256)] {
                    let mut disk = SimDisk::from_image(d.crash_image(keep, tear));
                    let mut after = Service::recover(EPOCH, false, &mut disk).unwrap();
                    assert!(after.table().entries[0] == first);
                    let made = after.table().entries[3];
                    if made.present {
                        assert_eq!(made.name(), b"Notes (2)");
                        let mut content = vec![];
                        full(&mut after, &mut disk, 0)
                            .read(3, 1, 5, |_, bytes| content.extend_from_slice(bytes))
                            .unwrap();
                        assert_eq!(content, b"ccccc");
                    } else {
                        assert!(made == Table::EMPTY.entries[3]);
                    }
                }
            }
        }
    }
}

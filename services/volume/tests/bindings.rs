//! Host tests of the per-endpoint `ReadOnly` and `CreateOnly` bindings
//! (docs/implementation/VOLUME-ENDPOINT-BINDINGS.md section 7, S09 route
//! step R4) through the real in-process service. Host evidence only; the
//! native mapping is R5/R6 work.
mod common;

use common::{fill, Local, SimDisk};
use volume_core::{
    archive::{self, ArchiveV2, Sink, Source},
    client::{Client, Transport},
    service::{self, Binding, Service, Staged},
    table::Table,
    upload,
    wire::{self, Header, SubOp},
    Status, MAX_LENGTH, PER_DOMAIN,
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

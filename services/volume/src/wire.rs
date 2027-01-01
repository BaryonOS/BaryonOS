//! Canonical M6e v6 volume messages (224 payload bytes inside Message320).
//! Authority comes only from the kernel-bound endpoint; object IDs select
//! within the caller's own domain and are re-authorized on every request.
//!
//! v6 (volume format v2) adds RESTORE, PURGE, META, COLLECTION, TRANSACT and
//! COLLECTION_STAT, history selectors for READ, collection filters for LIST
//! and an extended STAT. The generic header field at offset 48 is a
//! per-operation parameter: the name length for BEGIN/RENAME/COLLECTION and
//! the version selector for READ (0 = current, 1..=HISTORY = history slot).
//! SHUTDOWN, DOMAIN_STAT and VERSION_STAT are additive within v6: older
//! peers never send them and refuse them with NoSys. VERSION_STAT also uses
//! the field at offset 48 as its version selector. INSTALL_* and
//! PROVENANCE_STAT (S09-L2-PROVENANCE section 4) are additive the same way.
use crate::{
    domain_of, get32, get64, put32, put64, valid_name, Status, COLLECTIONS, DOCUMENT_APPS, HISTORY,
    LEGACY_DOMAINS, MAX_LENGTH, NAME, OBJECTS, PER_DOMAIN, TRANSACT_MAX,
};

pub const SIZE: usize = 224;
pub const VERSION: u16 = 6;
pub const TAG: u64 = 0x4d36_454c_4b00_0006;
pub const DATA: usize = 160;
pub const LIST_ENTRY: usize = 48;
pub const LIST_MAX: usize = 3;
pub const STAT_LENGTH: u32 = 120;
/// Per history version in STAT: revision u64, length u32, content sum u64.
pub const STAT_HISTORY: usize = 20;
pub const SUBOP: usize = 24;

pub const STAT: u16 = 1;
pub const BEGIN: u16 = 2;
pub const APPEND: u16 = 3;
pub const COMMIT: u16 = 4;
/// `count` of a COMMIT in the project domain: the new version takes the place
/// of the current one, which does not go to the history. Any other domain is
/// refused. Older services refuse it too.
pub const REPLACE: u32 = 1;
pub const ABORT: u16 = 5;
pub const READ: u16 = 6;
pub const DELETE: u16 = 7;
pub const RENAME: u16 = 8;
pub const LIST: u16 = 9;
/// LIST filters that select no document: deleted ones that can be restored, and the first
/// number for a new document. Each entry names the revision that a change must expect.
pub const DELETED: u32 = COLLECTIONS as u32 + 2;
pub const UNUSED: u32 = COLLECTIONS as u32 + 3;
/// The cursor after the last document from `FIRST_MORE`. Those before end at `PER_DOMAIN`,
/// so a client that knows eight documents never meets the others.
pub const LIST_END: u64 = u32::MAX as u64;
pub const RESTORE: u16 = 10;
pub const PURGE: u16 = 11;
pub const META: u16 = 12;
pub const COLLECTION: u16 = 13;
pub const TRANSACT: u16 = 14;
/// Read-only state of one collection of the caller's domain.
pub const COLLECTION_STAT: u16 = 15;
/// Final flush, then the instance refuses every later mutation.
pub const SHUTDOWN: u16 = 16;
/// Read-only: the caller's own domain clock (`aux`) and generation (`revision`).
pub const DOMAIN_STAT: u16 = 17;
/// Read-only: stamps of any own slot (selector 0) or the name of a history
/// version in the consecutive-revision prefix of a present object.
pub const VERSION_STAT: u16 = 18;
/// L2: stage an install of 1..=HISTORY + 1 versions into a never-used own slot.
pub const INSTALL_BEGIN: u16 = 19;
pub const INSTALL_APPEND: u16 = 20;
pub const INSTALL_COMMIT: u16 = 21;
/// L2: create a never-used own collection with a recorded source revision.
pub const INSTALL_COLLECTION: u16 = 22;
/// Read-only: provenance the own domain installed (object or collection).
pub const PROVENANCE_STAT: u16 = 23;
/// End of the contiguous legacy operation range. Without `l2-install`, the
/// L2 operations are refused. Use `served` for the full set, including SEARCH.
pub const LAST: u16 = if cfg!(feature = "l2-install") {
    PROVENANCE_STAT
} else {
    VERSION_STAT
};
/// Read-only: ASCII case-insensitive search of the caller's own domain in
/// object names and current committed content (VOLUME-CONTENT-SEARCH.md).
pub const SEARCH: u16 = 24;
/// Files only: give document app `aux` the right to read (`count` 0) or to
/// read and save (`count` 1) `object` as it is at `revision`
/// (VOLUME-ENDPOINT-BINDINGS.md 3.4).
pub const GRANT: u16 = 25;
/// End a grant of document app `aux`: the one on document `count` minus one that was
/// given at `revision`, or all (0 and 0). An app can end only its own. From init (domain 1) "all" says that the process has ended, and `aux` can be `FILES`.
pub const END_GRANT: u16 = 26;
/// Init only: the kernel started a new process in place `aux`, whose last process init
/// reported with END_GRANT. The number of the new process is never in the request.
pub const STARTED: u16 = 27;
/// Full personal endpoint only. Empty request for object 0. Return committed
/// blocks in revision and capacity in aux. Count 0 means quota, 1 means v7 pool.
/// Older v6 services return NoSys.
pub const SPACE: u16 = 28;
/// The place of Files in END_GRANT and STARTED of init, after the document apps.
pub const FILES: usize = DOCUMENT_APPS;

/// Whether this peer serves `operation`; every other code is NoSys. Explicit,
/// because `LAST` depends on the `l2-install` feature and SEARCH lies above it.
pub const fn served(operation: u16) -> bool {
    STAT <= operation && operation <= LAST
        || GRANT <= operation && operation <= SPACE
        || cfg!(feature = "content-search") && operation == SEARCH
}

/// INSTALL_BEGIN manifest: three object origins, then one record per version.
pub const MANIFEST_HEAD: usize = 24;
pub const MANIFEST_RECORD: usize = 45;
pub const INSTALL_MAX: usize = HISTORY + 1;

/// TRANSACT sub-operations.
pub const SUB_META: u8 = 1;
pub const SUB_DELETE: u8 = 2;
pub const SUB_PURGE: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub operation: u16,
    pub request_id: u64,
    pub epoch: u64,
    pub object: u64,
    pub revision: u64,
    pub length: u32,
    pub status: i32,
    /// Name length (BEGIN/RENAME/COLLECTION/STAT reply) or READ/VERSION_STAT selector.
    pub name_length: u32,
    pub count: u32,
    pub aux: u64,
}

impl Header {
    pub const fn new(operation: u16, request_id: u64, epoch: u64, object: u64) -> Self {
        Self {
            operation,
            request_id,
            epoch,
            object,
            revision: 0,
            length: 0,
            status: 0,
            name_length: 0,
            count: 0,
            aux: 0,
        }
    }
}

/// META payload in `aux`: tags (bits 0-31), kind (32-47), collection (48-55).
pub const fn meta(tags: u32, kind: u16, collection: u8) -> u64 {
    tags as u64 | (kind as u64) << 32 | (collection as u64) << 48
}

/// Split a META payload; the flag is false for non-canonical values.
pub const fn unmeta(aux: u64) -> (u32, u16, u8, bool) {
    (
        aux as u32,
        (aux >> 32) as u16,
        (aux >> 48) as u8,
        aux >> 56 == 0 && ((aux >> 48) as u8) as usize <= COLLECTIONS,
    )
}

/// One TRANSACT sub-operation (24 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubOp {
    /// Index within the caller's domain (0..PER_DOMAIN).
    pub index: u8,
    pub op: u8,
    pub collection: u8,
    pub tags: u32,
    pub expected: u64,
    pub kind: u16,
}

pub fn encode_subop(sub: &SubOp, out: &mut [u8]) {
    out[0] = sub.index;
    out[1] = sub.op;
    out[2] = sub.collection;
    put32(out, 4, sub.tags);
    put64(out, 8, sub.expected);
    out[16..18].copy_from_slice(&sub.kind.to_le_bytes());
}

/// Decode and validate the shape (not the state) of one sub-operation.
pub fn decode_subop(bytes: &[u8]) -> Option<SubOp> {
    let sub = SubOp {
        index: bytes[0],
        op: bytes[1],
        collection: bytes[2],
        tags: get32(bytes, 4),
        expected: get64(bytes, 8),
        kind: u16::from_le_bytes([bytes[16], bytes[17]]),
    };
    let structural = bytes[3] == 0
        && bytes[18..SUBOP].iter().all(|byte| *byte == 0)
        && usize::from(sub.index) < PER_DOMAIN;
    let shaped = match sub.op {
        SUB_META => usize::from(sub.collection) <= COLLECTIONS,
        SUB_DELETE | SUB_PURGE => sub.collection == 0 && sub.tags == 0 && sub.kind == 0,
        _ => false,
    };
    (structural && shaped).then_some(sub)
}

/// One version of an INSTALL manifest (index 0 = current, then history).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManifestVersion {
    /// Recorded source revision of this content (immutable provenance).
    pub origin: u64,
    pub length: usize,
    pub name_length: usize,
    pub name: [u8; NAME],
}

impl ManifestVersion {
    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_length]
    }
}

/// INSTALL_BEGIN data: caller-asserted provenance, never live values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub origin_revision: u64,
    pub origin_created: u64,
    pub origin_modified: u64,
    pub count: usize,
    pub versions: [ManifestVersion; INSTALL_MAX],
}

impl Manifest {
    /// Encoded length (`length` of the INSTALL_BEGIN request).
    pub const fn bytes(&self) -> usize {
        MANIFEST_HEAD + MANIFEST_RECORD * self.count
    }

    /// Sum of the version lengths, or None on overflow.
    pub fn total(&self) -> Option<usize> {
        self.versions[..self.count.min(INSTALL_MAX)]
            .iter()
            .try_fold(0usize, |sum, v| sum.checked_add(v.length))
    }

    pub fn chunks(&self) -> usize {
        self.versions[..self.count.min(INSTALL_MAX)]
            .iter()
            .map(|v| crate::chunks_for(v.length))
            .sum()
    }

    /// The shape rules of section 4 (the service and the client share them).
    pub fn valid(&self) -> bool {
        let n = self.count;
        if !(1..=INSTALL_MAX).contains(&n)
            || self.origin_revision == 0
            || self.origin_created == 0
            || self.origin_modified == 0
            || self.origin_created > self.origin_modified
        {
            return false;
        }
        let first = self.versions[0].origin;
        let shaped = self.versions[..n].iter().enumerate().all(|(index, v)| {
            v.origin != 0
                // Consecutive: no history behind a revision gap (R2).
                && first.checked_sub(index as u64) == Some(v.origin)
                && v.length <= MAX_LENGTH
                && v.name_length <= NAME
                && valid_name(v.name())
                && v.name[v.name_length..].iter().all(|byte| *byte == 0)
        });
        let unused = self.versions[n..]
            .iter()
            .all(|v| *v == ManifestVersion::default());
        shaped
            && unused
            && first <= self.origin_revision
            && first >= n as u64
            && self
                .total()
                .is_some_and(|total| total <= INSTALL_MAX * MAX_LENGTH)
    }

    pub fn encode(&self, out: &mut [u8]) {
        put64(out, 0, self.origin_revision);
        put64(out, 8, self.origin_created);
        put64(out, 16, self.origin_modified);
        for (index, v) in self.versions[..self.count].iter().enumerate() {
            let at = MANIFEST_HEAD + index * MANIFEST_RECORD;
            put64(out, at, v.origin);
            put32(out, at + 8, v.length as u32);
            out[at + 12] = v.name_length as u8;
            out[at + 13..at + 13 + v.name_length].copy_from_slice(v.name());
        }
    }

    /// Decode `count` records; None unless the result is `valid`.
    pub fn decode(data: &[u8], count: usize) -> Option<Self> {
        if !(1..=INSTALL_MAX).contains(&count)
            || data.len() != MANIFEST_HEAD + MANIFEST_RECORD * count
        {
            return None;
        }
        let mut manifest = Self {
            origin_revision: get64(data, 0),
            origin_created: get64(data, 8),
            origin_modified: get64(data, 16),
            count,
            ..Self::default()
        };
        for (index, v) in manifest.versions[..count].iter_mut().enumerate() {
            let at = MANIFEST_HEAD + index * MANIFEST_RECORD;
            v.origin = get64(data, at);
            v.length = get32(data, at + 8) as usize;
            v.name_length = usize::from(data[at + 12]);
            if v.name_length > NAME {
                return None;
            }
            v.name.copy_from_slice(&data[at + 13..at + 13 + NAME]);
        }
        manifest.valid().then_some(manifest)
    }
}

/// Decode fixed header fields without trusting them; callers validate.
pub fn header(body: &[u8; SIZE]) -> Header {
    Header {
        operation: u16::from_le_bytes([body[2], body[3]]),
        request_id: get64(body, 8),
        epoch: get64(body, 16),
        object: get64(body, 24),
        revision: get64(body, 32),
        length: get32(body, 40),
        status: get32(body, 44) as i32,
        name_length: get32(body, 48),
        count: get32(body, 52),
        aux: get64(body, 56),
    }
}

pub fn encode(header: &Header, data: &[u8]) -> [u8; SIZE] {
    assert!(data.len() <= DATA && data.len() == header.length as usize);
    let mut body = [0; SIZE];
    body[..2].copy_from_slice(&VERSION.to_le_bytes());
    body[2..4].copy_from_slice(&header.operation.to_le_bytes());
    put64(&mut body, 8, header.request_id);
    put64(&mut body, 16, header.epoch);
    put64(&mut body, 24, header.object);
    put64(&mut body, 32, header.revision);
    put32(&mut body, 40, header.length);
    put32(&mut body, 44, header.status as u32);
    put32(&mut body, 48, header.name_length);
    put32(&mut body, 52, header.count);
    put64(&mut body, 56, header.aux);
    body[64..64 + data.len()].copy_from_slice(data);
    body
}

pub fn data(body: &[u8; SIZE], length: usize) -> &[u8] {
    &body[64..64 + length]
}

/// Only the additional personal slots require the paged store. Existing slots
/// retain their bound for fixed-size app buffers and legacy media.
pub(crate) fn stream_limit(object: u64) -> u64 {
    if object < OBJECTS as u64 {
        MAX_LENGTH as u64
    } else {
        crate::store::ONE_COMMIT
    }
}

/// Strict structural validation of a request from `domain`. Returns the
/// header only if every field is canonical for its operation. Cross-domain
/// object selectors are rejected as Access before any state is consulted.
pub fn validate_request(body: &[u8; SIZE], epoch: u64, domain: usize) -> Result<Header, Status> {
    validate_for_volume(body, epoch, domain, OBJECTS as u32)
}

fn validate_target(h: &Header, epoch: u64, domain: usize, documents: u32) -> Result<(), Status> {
    if h.epoch != epoch || h.status != 0 || h.request_id == 0 {
        return Err(Status::Invalid);
    }
    if h.object < OBJECTS as u64 {
        if domain_of(h.object as usize) != domain {
            return Err(Status::Access);
        }
    } else if domain != 0
        || h.object >= u64::from(documents)
        || !matches!(
            h.operation,
            STAT | VERSION_STAT
                | BEGIN
                | APPEND
                | COMMIT
                | ABORT
                | READ
                | RENAME
                | META
                | DELETE
                | PURGE
                | RESTORE
        )
    {
        return Err(Status::Range);
    }
    Ok(())
}

fn valid_grant(h: &Header) -> bool {
    h.revision != 0
        && h.length == 0
        && h.name_length == 0
        && h.count <= 1
        && h.aux < DOCUMENT_APPS as u64
}

/// Preflight a local GRANT before encoding with empty data and token zero.
/// Received messages still require full wire and upload validation.
pub fn validate_grant_header(h: &Header, epoch: u64, domain: usize) -> Result<(), Status> {
    if h.operation != GRANT {
        return Err(Status::Invalid);
    }
    validate_target(h, epoch, domain, OBJECTS as u32)?;
    if valid_grant(h) {
        Ok(())
    } else {
        Err(Status::Invalid)
    }
}

/// Only personal document operations may use the mounted volume's extra IDs.
pub(crate) fn validate_for_volume(
    body: &[u8; SIZE],
    epoch: u64,
    domain: usize,
    documents: u32,
) -> Result<Header, Status> {
    let h = header(body);
    if u16::from_le_bytes([body[0], body[1]]) != VERSION || body[4..8] != [0; 4] {
        return Err(Status::Invalid);
    }
    if !served(h.operation) {
        return Err(Status::NoSys);
    }
    validate_target(&h, epoch, domain, documents)?;
    let length = h.length as usize;
    if length > DATA || body[64 + length..].iter().any(|byte| *byte != 0) {
        return Err(Status::Invalid);
    }
    let limit = stream_limit(h.object);
    let base = h.object as usize == domain * PER_DOMAIN;
    let cursor = h.aux < PER_DOMAIN as u64
        || domain == 0 && (crate::FIRST_MORE..u64::from(documents)).contains(&h.aux);
    let named =
        || h.name_length as usize == length && length <= NAME && valid_name(&body[64..64 + length]);
    let ok = match h.operation {
        STAT => h.revision == 0 && length == 0 && h.name_length == 0 && h.count == 0 && h.aux == 0,
        BEGIN => h.count == 0 && h.aux <= limit && named(),
        APPEND => h.count == 0 && h.name_length == 0 && length != 0 && h.aux < limit,
        // `count` is `REPLACE` or 0.
        COMMIT => h.count <= REPLACE && h.name_length == 0 && length == 0 && h.aux <= limit,
        ABORT | DELETE | PURGE => h.count == 0 && h.name_length == 0 && length == 0 && h.aux == 0,
        READ => {
            // The requested maximum travels in `count`; no data is supplied.
            h.name_length as usize <= HISTORY
                && length == 0
                && (1..=DATA as u32).contains(&h.count)
                && h.aux <= limit
        }
        RENAME => h.count == 0 && h.aux == 0 && named(),
        LIST => {
            base && h.revision == 0
                && length == 0
                && h.name_length == 0
                && h.count <= UNUSED
                && cursor
        }
        // The query (1..=NAME bytes of UTF-8) travels as data, its length in
        // `name_length`; `count` and `aux` are the LIST filter and cursor.
        SEARCH => {
            base && h.revision == 0
                && h.name_length as usize == length
                && (1..=NAME).contains(&length)
                && core::str::from_utf8(&body[64..64 + length]).is_ok()
                && h.count as usize <= COLLECTIONS + 1
                && cursor
        }
        RESTORE => {
            h.count == 0
                && h.name_length == 0
                && length == 0
                && (1..=HISTORY as u64).contains(&h.aux)
        }
        META => h.count == 0 && h.name_length == 0 && length == 0 && unmeta(h.aux).3,
        COLLECTION => {
            base && h.count == 0
                && (1..=COLLECTIONS as u64).contains(&h.aux)
                && (length == 0 && h.name_length == 0 || named())
        }
        SHUTDOWN => {
            base && h.revision == 0
                && length == 0
                && h.name_length == 0
                && h.count == 0
                && h.aux == 0
        }
        GRANT => valid_grant(&h),
        END_GRANT => {
            base && length == 0
                && h.name_length == 0
                // The document plus one and the revision that was granted, or 0 and 0 for all.
                && (h.count == 0 && h.revision == 0
                    || h.count != 0 && h.count <= PER_DOMAIN as u32 && h.revision != 0)
                && (h.aux < DOCUMENT_APPS as u64
                    || domain == 1 && h.aux == FILES as u64 && h.count == 0)
        }
        STARTED => {
            base && domain == 1
                && h.revision == 0
                && length == 0
                && h.name_length == 0
                && h.count == 0
                && h.aux <= FILES as u64
        }
        COLLECTION_STAT => {
            base && h.revision == 0
                && length == 0
                && h.name_length == 0
                && h.count == 0
                && (1..=COLLECTIONS as u64).contains(&h.aux)
        }
        TRANSACT => {
            let count = h.count as usize;
            base && h.revision == 0
                && h.aux == 0
                && h.name_length == 0
                && (1..=TRANSACT_MAX).contains(&count)
                && length == count * SUBOP
                && (0..count).all(|index| {
                    let bytes = &body[64 + index * SUBOP..64 + (index + 1) * SUBOP];
                    decode_subop(bytes).is_some_and(|sub| {
                        // Each object appears at most once per transaction.
                        (0..index).all(|other| body[64 + other * SUBOP] != sub.index)
                    })
                })
        }
        DOMAIN_STAT | SPACE => {
            base && h.revision == 0
                && (h.operation != SPACE || domain == 0)
                && length == 0
                && h.name_length == 0
                && h.count == 0
                && h.aux == 0
        }
        VERSION_STAT => {
            h.revision != 0
                && length == 0
                && h.count == 0
                && h.aux == 0
                && h.name_length as usize <= HISTORY
        }
        #[cfg(feature = "l2-install")]
        INSTALL_BEGIN => {
            h.revision == 0
                && h.name_length == 0
                && unmeta(h.aux).3
                && Manifest::decode(&body[64..64 + length], h.count as usize).is_some()
        }
        #[cfg(feature = "l2-install")]
        INSTALL_APPEND => {
            h.revision == 0
                && h.name_length == 0
                && h.count as usize <= HISTORY
                && length != 0
                && h.aux < MAX_LENGTH as u64
        }
        #[cfg(feature = "l2-install")]
        INSTALL_COMMIT => {
            h.revision == 0
                && h.name_length == 0
                && length == 0
                && (1..=INSTALL_MAX as u32).contains(&h.count)
                && h.aux <= (INSTALL_MAX * MAX_LENGTH) as u64
        }
        #[cfg(feature = "l2-install")]
        INSTALL_COLLECTION => {
            // Not `named()`: the data is the name followed by the origin.
            let k = h.name_length as usize;
            base && h.revision == 0
                && h.count == 0
                && (1..=COLLECTIONS as u64).contains(&h.aux)
                && (1..=NAME).contains(&k)
                && length == k + 8
                && valid_name(&body[64..64 + k])
                && get64(body, 64 + k) != 0
        }
        #[cfg(feature = "l2-install")]
        PROVENANCE_STAT => {
            h.revision != 0
                && length == 0
                && h.name_length == 0
                && match h.count {
                    0 => h.aux == 0,
                    1 => base && (1..=COLLECTIONS as u64).contains(&h.aux),
                    _ => false,
                }
        }
        _ => false,
    };
    // Domain 2 (table v4) has no collections: a collection operation or a
    // non-zero collection field is Invalid before any state is consulted.
    // Evaluated only for a canonical request (TRANSACT's count is bounded).
    let collection = || match h.operation {
        COLLECTION | COLLECTION_STAT | INSTALL_COLLECTION => true,
        PROVENANCE_STAT => h.count == 1,
        LIST | SEARCH => h.count != 0,
        META | INSTALL_BEGIN => unmeta(h.aux).2 != 0,
        TRANSACT => (0..h.count as usize).any(|index| {
            decode_subop(&body[64 + index * SUBOP..64 + (index + 1) * SUBOP])
                .is_some_and(|sub| sub.collection != 0)
        }),
        _ => false,
    };
    if ok && !(domain >= LEGACY_DOMAINS && collection()) {
        Ok(h)
    } else {
        Err(Status::Invalid)
    }
}

/// Canonical error reply: echo identity, never data, names or revisions,
/// except the authorized tombstone revision for NotFound.
pub fn error_reply(request: &Header, epoch: u64, status: Status, revision: u64) -> [u8; SIZE] {
    let mut h = Header::new(request.operation, request.request_id, epoch, request.object);
    h.status = status as i32;
    h.revision = if status == Status::NotFound {
        revision
    } else {
        0
    };
    encode(&h, &[])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListEntry {
    pub object: u64,
    pub revision: u64,
    pub length: usize,
    pub name_length: usize,
    pub name: [u8; NAME],
    pub collection: u8,
    pub history_count: u8,
}

impl ListEntry {
    pub const EMPTY: Self = Self {
        object: 0,
        revision: 0,
        length: 0,
        name_length: 0,
        name: [0; NAME],
        collection: 0,
        history_count: 0,
    };
}

pub fn encode_list_entry(entry: &ListEntry, out: &mut [u8]) {
    let [low, high] = (entry.object as u16).to_le_bytes();
    out[0] = low;
    out[1] = entry.name_length as u8;
    out[2] = entry.collection | entry.history_count << 4;
    out[3] = high;
    put32(out, 4, entry.length as u32);
    put64(out, 8, entry.revision);
    out[16..48].copy_from_slice(&entry.name);
}

pub fn decode_list_entry(bytes: &[u8]) -> ListEntry {
    let mut name = [0; NAME];
    name.copy_from_slice(&bytes[16..48]);
    ListEntry {
        object: u64::from(u16::from_le_bytes([bytes[0], bytes[3]])),
        revision: get64(bytes, 8),
        length: get32(bytes, 4) as usize,
        name_length: usize::from(bytes[1]),
        name,
        collection: bytes[2] & 15,
        history_count: bytes[2] >> 4,
    }
}

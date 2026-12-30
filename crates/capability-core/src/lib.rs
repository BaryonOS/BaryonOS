#![no_std]
#![forbid(unsafe_code)]
//! Fixed-capacity M4 authority engine. Callers serialize operations and validate
//! user output before receive; this crate never sees pointers or user memory.

pub mod anchor_completion;

pub const SEND: u64 = 1;
pub const RECV: u64 = 2;
pub const DERIVE: u64 = 4;
pub const TRANSFER: u64 = 8;
pub const REVOKE: u64 = 16;
pub const ALL_RIGHTS: u64 = SEND | RECV | DERIVE | TRANSFER | REVOKE;
pub const MESSAGE_SIZE: usize = 320;
pub const MAX_PROCESSES: usize = 16;
pub const MAX_SLOTS: usize = 256;
pub const MAX_NODES: usize = 1024;
pub const MAX_ENDPOINTS: usize = 96;
pub const MAX_BLOCK_DEVICES: usize = 4;
pub const BLOCK_READ: u64 = 1;
pub const BLOCK_WRITE: u64 = 32;
pub const BLOCK_FLUSH: u64 = 64;
pub const BLOCK_READ_RIGHTS: u64 = BLOCK_READ | DERIVE | TRANSFER | REVOKE;
pub const BLOCK_RIGHTS: u64 = BLOCK_READ_RIGHTS | BLOCK_WRITE | BLOCK_FLUSH;
/// K05 process management (ADR-042). A `Launch` object names one built-in
/// image; a `Process` object names one spawned child. Neither type knows
/// DERIVE, TRANSFER or REVOKE, so this authority can never leave its holder.
pub const LAUNCH: u64 = 128;
pub const OBSERVE: u64 = 256;
pub const KILL: u64 = 512;
pub const LAUNCH_RIGHTS: u64 = LAUNCH;
pub const PROCESS_RIGHTS: u64 = OBSERVE | KILL;
/// B01 (ADR-043): read raw bytes from the kernel's entropy device broker.
/// Only the Key Service holds this; it cannot be derived or transferred.
pub const ENTROPY: u64 = 1024;
pub const ENTROPY_RIGHTS: u64 = ENTROPY;
/// Raw NIC transport authority for the isolated native network service.
/// Manifest-only, non-delegable; closing it or owner exit ends access.
pub const NETWORK: u64 = 2048;
pub const NETWORK_RIGHTS: u64 = NETWORK;
/// Sole manifest-only framebuffer transport holder; no delegation or raw VRAM.
pub const DISPLAY: u64 = 4096;
pub const DISPLAY_RIGHTS: u64 = DISPLAY;
/// Sole manifest-only PS/2 hardware source; no arbitrary port-I/O interface.
pub const INPUT: u64 = 8192;
pub const INPUT_RIGHTS: u64 = INPUT;
/// Sole manifest-only system power request authority (init); no delegation.
pub const POWER: u64 = 16384;
pub const POWER_RIGHTS: u64 = POWER;
/// L01 (ADR-L01-ARTIFACT-MAP-20261127): map one sealed, verified, read-only
/// artifact (model weights). Manifest-only, non-delegable; does not imply
/// `ARTIFACT_VERIFY`.
pub const ARTIFACT_MAP: u64 = 32768;
pub const ARTIFACT_MAP_RIGHTS: u64 = ARTIFACT_MAP;
/// L01: read the sealed artifact bytes and report the verifier's digest.
/// Manifest-only, non-delegable; distinct from and not implied by `ARTIFACT_MAP`.
pub const ARTIFACT_VERIFY: u64 = 65536;
pub const ARTIFACT_VERIFY_RIGHTS: u64 = ARTIFACT_VERIFY;
/// Cold-freshness operations on one manifest-bound domain.
pub const ANCHOR: u64 = 1 << 17;
/// A03 session principal (docs/handoffs/A/A03-SESSION-PRINCIPAL-SPEC.md):
/// open, lock, unlock and retire sessions and launch into them. Manifest-only,
/// non-delegable, one holder (the trusted session service).
pub const SESSION_ISSUE: u64 = 1 << 18;
/// A03: read the kernel record of a sender's session. Manifest-only and
/// non-delegable. Holders are exactly those A03 spec 4.2 names: the task-grant
/// broker, later the dialog service, and the NAS service for its administrator
/// ingress only (P04).
pub const SESSION_OBSERVE: u64 = 1 << 19;
/// L01 R3b (ADR-L01-ARTIFACT-MAP-20261127, implementation addendum of
/// 2026-12-03): fill one artifact generation in `Filling` and seal it.
/// Manifest-only, non-delegable; never held together with `ARTIFACT_MAP`
/// or `ARTIFACT_VERIFY` by one process. Bit allocated by K on #777.
pub const ARTIFACT_FILL: u64 = 1 << 20;
pub const ARTIFACT_FILL_RIGHTS: u64 = ARTIFACT_FILL;
/// H03-T3b (ADR-H-AUDIO-HW-OWNER-20261127 B1): audio output transport for
/// the ring-3 audio broker. Manifest-only, non-delegable, one holder; grants
/// no DMA, MMIO or device memory.
pub const AUDIO: u64 = 1 << 21;
pub const AUDIO_RIGHTS: u64 = AUDIO;
/// U04 S3 (ADR-U04-ASSIST-RIGHTS-20261209 item 2): read one session's
/// semantic view for the first-party accessibility broker. Manifest-only,
/// non-delegable, scoped by the holder's fixed session binding.
pub const ASSIST_READ: u64 = 1 << 22;
/// U04 S3: request advertised actions in that session. `ASSIST_READ` never
/// implies it, nor the reverse.
pub const ASSIST_ACT: u64 = 1 << 23;
pub const ASSIST_RIGHTS: u64 = ASSIST_READ | ASSIST_ACT;

pub const KNOWN_RIGHTS: u64 = ALL_RIGHTS
    | BLOCK_RIGHTS
    | LAUNCH_RIGHTS
    | PROCESS_RIGHTS
    | ENTROPY_RIGHTS
    | NETWORK_RIGHTS
    | DISPLAY_RIGHTS
    | INPUT_RIGHTS
    | POWER_RIGHTS
    | ARTIFACT_MAP_RIGHTS
    | ARTIFACT_VERIFY_RIGHTS
    | ANCHOR
    | SESSION_ISSUE
    | SESSION_OBSERVE
    | ARTIFACT_FILL_RIGHTS
    | AUDIO_RIGHTS
    | ASSIST_RIGHTS;
pub const MAX_LAUNCH_OBJECTS: usize = 8;
pub const MAX_PROCESS_OBJECTS: usize = MAX_PROCESSES;
pub const MAX_ENTROPY_OBJECTS: usize = 4;
pub const MAX_NETWORK_OBJECTS: usize = 4;
const LAUNCH_BASE: usize = MAX_ENDPOINTS + MAX_BLOCK_DEVICES;
const PROCESS_BASE: usize = LAUNCH_BASE + MAX_LAUNCH_OBJECTS;
const ENTROPY_BASE: usize = PROCESS_BASE + MAX_PROCESS_OBJECTS;
const NETWORK_BASE: usize = ENTROPY_BASE + MAX_ENTROPY_OBJECTS;
pub const MAX_DISPLAY_OBJECTS: usize = 1;
pub const MAX_INPUT_OBJECTS: usize = 1;
pub const MAX_POWER_OBJECTS: usize = 1;
const DISPLAY_BASE: usize = NETWORK_BASE + MAX_NETWORK_OBJECTS;
const INPUT_BASE: usize = DISPLAY_BASE + MAX_DISPLAY_OBJECTS;
const POWER_BASE: usize = INPUT_BASE + MAX_INPUT_OBJECTS;
pub const MAX_ARTIFACT_MAP_OBJECTS: usize = 1;
pub const MAX_ARTIFACT_VERIFY_OBJECTS: usize = 1;
const ARTIFACT_MAP_BASE: usize = POWER_BASE + MAX_POWER_OBJECTS;
const ARTIFACT_VERIFY_BASE: usize = ARTIFACT_MAP_BASE + MAX_ARTIFACT_MAP_OBJECTS;
const ANCHOR_BASE: usize = ARTIFACT_VERIFY_BASE + MAX_ARTIFACT_VERIFY_OBJECTS;
pub const MAX_ANCHOR_DOMAINS: usize = 8;
pub const MAX_SESSION_ISSUE_OBJECTS: usize = 1;
pub const MAX_SESSION_OBSERVE_OBJECTS: usize = 2;
const SESSION_ISSUE_BASE: usize = ANCHOR_BASE + MAX_ANCHOR_DOMAINS;
const SESSION_OBSERVE_BASE: usize = SESSION_ISSUE_BASE + MAX_SESSION_ISSUE_OBJECTS;
// Append-only (K allocation on #777): earlier bases never move.
pub const MAX_ARTIFACT_FILL_OBJECTS: usize = 1;
const ARTIFACT_FILL_BASE: usize = SESSION_OBSERVE_BASE + MAX_SESSION_OBSERVE_OBJECTS;
pub const MAX_AUDIO_OBJECTS: usize = 1;
const AUDIO_BASE: usize = ARTIFACT_FILL_BASE + MAX_ARTIFACT_FILL_OBJECTS;
// K (#928): one ASSIST object of each kind per session record.
pub const MAX_ASSIST_READ_OBJECTS: usize = MAX_SESSION_OBJECTS;
pub const MAX_ASSIST_ACT_OBJECTS: usize = MAX_SESSION_OBJECTS;
const ASSIST_READ_BASE: usize = AUDIO_BASE + MAX_AUDIO_OBJECTS;
const ASSIST_ACT_BASE: usize = ASSIST_READ_BASE + MAX_ASSIST_READ_OBJECTS;
const OBJECT_COUNT: usize = ASSIST_ACT_BASE + MAX_ASSIST_ACT_OBJECTS;
/// A03 first version: one active and one locked session (PROFILES-AND-USERS).
pub const MAX_SESSION_OBJECTS: usize = 2;
/// Session states reported by `session_of`/`session_query`. `FREE` and
/// `RETIRING` are never reported: both answer `Revoked`.
pub const SESSION_FREE: u8 = 0;
pub const SESSION_ACTIVE: u8 = 1;
pub const SESSION_LOCKED: u8 = 2;
pub const SESSION_RETIRING: u8 = 3;
/// Lifecycle state of a spawned child as reported through `OBSERVE`.
pub const PROCESS_RUNNING: u8 = 1;
pub const PROCESS_EXITED: u8 = 2;
pub const PROCESS_FAULTED: u8 = 3;
pub const PROCESS_KILLED: u8 = 4;
pub const MAX_OWNED_ENDPOINTS: usize = 6;
// Room for the whole share of every process. An ended process still takes places
// while another one holds handles to its endpoints.
const _: () = assert!(MAX_PROCESSES * MAX_OWNED_ENDPOINTS <= MAX_ENDPOINTS);
pub const QUEUE_CAPACITY: usize = 16;
pub const MAX_DEPTH: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockScope {
    pub device: u32,
    pub first_sector: u64,
    pub sector_count: u64,
}
impl BlockScope {
    pub fn validate(self) -> Result<(), Error> {
        if self.sector_count == 0 || self.first_sector.checked_add(self.sector_count).is_none() {
            Err(Error::Invalid)
        } else {
            Ok(())
        }
    }
    pub fn sector(self, relative: u64) -> Result<u64, Error> {
        self.validate()?;
        if relative >= self.sector_count {
            return Err(Error::Invalid);
        }
        self.first_sector
            .checked_add(relative)
            .ok_or(Error::Invalid)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockAuthorization {
    object_key: u64,
    scope: BlockScope,
}
impl BlockAuthorization {
    pub const fn object_key(self) -> u64 {
        self.object_key
    }
    pub const fn scope(self) -> BlockScope {
        self.scope
    }
    pub fn sector(self, relative: u64) -> Result<u64, Error> {
        self.scope.sector(relative)
    }
}

/// Stable identity of an authorized entropy object. The key includes the
/// object's generation, so a later object that reuses its slot cannot inherit
/// authority recorded for an earlier request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropyAuthorization {
    object_key: u64,
}
impl EntropyAuthorization {
    pub const fn object_key(self) -> u64 {
        self.object_key
    }
}

/// Read-only view of a `Process` object for the holder of an OBSERVE/KILL node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessView {
    pub child: u64,
    pub state: u8,
    pub code: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Error {
    Invalid = -1,
    NoSys = -2,
    Fault = -3,
    BadHandle = -4,
    Access = -5,
    Type = -6,
    Quota = -7,
    Again = -8,
    Closed = -9,
    Revoked = -10,
    MessageSize = -11,
}
impl Error {
    pub const fn code(self) -> i64 {
        self as i64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cap {
    pub handle: u64,
    pub rights: u64,
}
impl Cap {
    pub const EMPTY: Self = Self {
        handle: 0,
        rights: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub sender_pid: u64,
    pub tag: u64,
    pub len: u32,
    pub cap_count: u32,
    pub reserved: u64,
    pub caps: [Cap; 2],
    pub data: [u8; 256],
}
pub type Message320 = Message;
impl Default for Message {
    fn default() -> Self {
        Self::new()
    }
}
impl Message {
    pub const fn new() -> Self {
        Self {
            sender_pid: 0,
            tag: 0,
            len: 0,
            cap_count: 0,
            reserved: 0,
            caps: [Cap::EMPTY; 2],
            data: [0; 256],
        }
    }
    /// Decode a send request, including its canonical zero fields. Byte copies
    /// deliberately avoid repr(C), alignment assumptions and untrusted casts.
    pub fn decode(bytes: &[u8; MESSAGE_SIZE]) -> Result<Self, Error> {
        let mut m = Self::new();
        m.sender_pid = get64(bytes, 0);
        m.tag = get64(bytes, 8);
        m.len = get32(bytes, 16);
        m.cap_count = get32(bytes, 20);
        m.reserved = get64(bytes, 24);
        for (i, cap) in m.caps.iter_mut().enumerate() {
            cap.handle = get64(bytes, 32 + i * 16);
            cap.rights = get64(bytes, 40 + i * 16);
        }
        m.data.copy_from_slice(&bytes[64..]);
        m.validate_send()?;
        Ok(m)
    }
    pub fn encode(&self) -> [u8; MESSAGE_SIZE] {
        let mut b = [0; MESSAGE_SIZE];
        put64(&mut b, 0, self.sender_pid);
        put64(&mut b, 8, self.tag);
        b[16..20].copy_from_slice(&self.len.to_le_bytes());
        b[20..24].copy_from_slice(&self.cap_count.to_le_bytes());
        put64(&mut b, 24, self.reserved);
        for (i, cap) in self.caps.iter().enumerate() {
            put64(&mut b, 32 + i * 16, cap.handle);
            put64(&mut b, 40 + i * 16, cap.rights);
        }
        b[64..].copy_from_slice(&self.data);
        b
    }
    pub fn validate_send(&self) -> Result<(), Error> {
        if self.len > 256 || self.cap_count > 2 {
            return Err(Error::MessageSize);
        }
        if self.sender_pid != 0
            || self.reserved != 0
            || self.caps[self.cap_count as usize..]
                .iter()
                .any(|x| *x != Cap::EMPTY)
            || self.data[self.len as usize..].iter().any(|x| *x != 0)
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
/// Hash the same forty little-endian wire words as Message::encode without
/// materialising a 320-byte temporary. Every field and all 256 payload bytes
/// participate even when len/cap_count/live metadata are invalid or zero.
#[cfg(any(test, feature = "diagnostic-bench"))]
const DIAGNOSTIC_PRIME: u64 = 0x100000001b3;
#[cfg(any(test, feature = "diagnostic-bench"))]
struct DiagnosticHasher {
    value: u64,
    zeros: usize,
}
#[cfg(any(test, feature = "diagnostic-bench"))]
impl DiagnosticHasher {
    const FACTORS: [u64; 65] = {
        let mut out = [1u64; 65];
        let mut i = 1;
        while i < 65 {
            out[i] = out[i - 1].wrapping_mul(DIAGNOSTIC_PRIME);
            i += 1;
        }
        out
    };
    fn new(value: u64) -> Self {
        Self { value, zeros: 0 }
    }
    #[inline(always)]
    fn flush(&mut self) {
        if self.zeros != 0 {
            let factor = if self.zeros < 65 {
                Self::FACTORS[self.zeros]
            } else {
                Self::long_factor(self.zeros)
            };
            self.value = self.value.wrapping_mul(factor);
            self.zeros = 0;
        }
    }
    // Canonical empty-message runs fit the small table. Keep the exact
    // arbitrary-state fallback out of each inlined hot-path word operation.
    #[cold]
    #[inline(never)]
    fn long_factor(mut n: usize) -> u64 {
        let mut base = DIAGNOSTIC_PRIME;
        let mut factor = 1u64;
        while n != 0 {
            if n & 1 != 0 {
                factor = factor.wrapping_mul(base);
            }
            n >>= 1;
            base = base.wrapping_mul(base);
        }
        factor
    }
    #[inline(always)]
    fn word(&mut self, value: u64) {
        if value == 0 {
            self.zeros += 1;
        } else {
            self.flush();
            self.value = (self.value ^ value).wrapping_mul(DIAGNOSTIC_PRIME);
        }
    }
    fn finish(mut self) -> u64 {
        self.flush();
        self.value
    }
}
#[cfg(any(test, feature = "diagnostic-bench"))]
fn digest_message(h: &mut DiagnosticHasher, m: &Message) {
    // Exactly forty zero words compose to h * PRIME^40 modulo 2^64. This
    // branch is allowed only after checking every typed header/cap field and
    // all payload words; inactive/noncanonical data are never assumed empty.
    let header = m.sender_pid
        | m.tag
        | u64::from(m.len)
        | u64::from(m.cap_count)
        | m.reserved
        | m.caps[0].handle
        | m.caps[0].rights
        | m.caps[1].handle
        | m.caps[1].rights;
    if header == 0
        && m.data
            .as_chunks::<8>()
            .0
            .iter()
            .all(|bytes| u64::from_le_bytes(*bytes) == 0)
    {
        h.zeros += MESSAGE_SIZE / 8;
        return;
    }

    fn word(h: &mut DiagnosticHasher, value: u64) {
        h.word(value);
    }
    word(h, m.sender_pid);
    word(h, m.tag);
    word(h, u64::from(m.len) | (u64::from(m.cap_count) << 32));
    word(h, m.reserved);
    for cap in &m.caps {
        word(h, cap.handle);
        word(h, cap.rights);
    }
    for bytes in m.data.as_chunks::<8>().0 {
        word(h, u64::from_le_bytes(*bytes));
    }
}

/// Unconditional typed-wire comparison for the opt-in diagnostic experiment.
/// There is no zero detection or logical-live/length filtering in this path.
#[cfg(any(test, feature = "diagnostic-bench"))]
fn digest_message_direct(h: &mut u64, m: &Message) {
    fn word(h: &mut u64, value: u64) {
        *h = (*h ^ value).wrapping_mul(DIAGNOSTIC_PRIME);
    }
    word(h, m.sender_pid);
    word(h, m.tag);
    word(h, u64::from(m.len) | (u64::from(m.cap_count) << 32));
    word(h, m.reserved);
    for cap in &m.caps {
        word(h, cap.handle);
        word(h, cap.rights);
    }
    for bytes in m.data.as_chunks::<8>().0 {
        word(h, u64::from_le_bytes(*bytes));
    }
}

fn get64(b: &[u8; MESSAGE_SIZE], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn get32(b: &[u8; MESSAGE_SIZE], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn put64(b: &mut [u8; MESSAGE_SIZE], o: usize, x: u64) {
    b[o..o + 8].copy_from_slice(&x.to_le_bytes());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Id {
    index: u16,
    generation: u32,
}
impl Id {
    const NONE: Self = Self {
        index: u16::MAX,
        generation: 0,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    generation: u32,
    retired: bool,
    node: Id,
}
impl Slot {
    const EMPTY: Self = Self {
        generation: 1,
        retired: false,
        node: Id::NONE,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Process {
    pid: u64,
    live: bool,
    slots: [Slot; MAX_SLOTS],
    /// A03 session binding: written only at registration, immutable for the
    /// process lifetime, `Id::NONE` when unbound.
    session: Id,
}
impl Process {
    const EMPTY: Self = Self {
        pid: 0,
        live: false,
        slots: [Slot::EMPTY; MAX_SLOTS],
        session: Id::NONE,
    };
}
/// One A03 session incarnation. `generation` advances only when retirement
/// completes, so a key never names a later session in the same slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Session {
    generation: u32,
    /// Set when `generation` cannot advance: the slot is never reused.
    retired: bool,
    state: u8,
    user: u64,
    /// PID of the `SESSION_ISSUE` holder that opened it; 0 once the session
    /// is retiring or free (also after that holder ended).
    issuer: u64,
    unlock_epoch: u32,
    /// Advanced whenever another session becomes `Active` (A -> B -> A).
    switch_epoch: u32,
    /// Live processes bound to this incarnation.
    members: u32,
}
impl Session {
    const EMPTY: Self = Self {
        generation: 1,
        retired: false,
        state: SESSION_FREE,
        user: 0,
        issuer: 0,
        unlock_epoch: 0,
        switch_epoch: 0,
        members: 0,
    };
}
/// Kernel record of one live session, as returned to a `SESSION_OBSERVE`
/// holder. `key` is `index | generation << 32`; 0 never names a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionRecord {
    pub key: u64,
    pub user: u64,
    pub state: u8,
    pub unlock_epoch: u32,
    pub switch_epoch: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Node {
    generation: u32,
    live: bool,
    retired: bool,
    revoked: bool,
    object: Id,
    parent: Id,
    issuer: u64,
    rights: u64,
    refs: u32,
    depth: u8,
}
impl Node {
    const EMPTY: Self = Self {
        generation: 1,
        live: false,
        retired: false,
        revoked: false,
        object: Id::NONE,
        parent: Id::NONE,
        issuer: 0,
        rights: 0,
        refs: 0,
        depth: 0,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Queued {
    message: Message,
    caps: [Id; 2],
}
impl Queued {
    const EMPTY: Self = Self {
        message: Message::new(),
        caps: [Id::NONE; 2],
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Endpoint {
    generation: u32,
    live: bool,
    retired: bool,
    open: bool,
    owner: u64,
    nodes: u32,
    head: u8,
    len: u8,
    queue: [Queued; QUEUE_CAPACITY],
    /// H03-T3b origin (#564 c7227712309): set only by reviewed kernel
    /// `create_capless_endpoint` construction, fixed for this object's lifetime;
    /// `send` refuses any capability attachment to it.
    capless: bool,
}
impl Endpoint {
    const EMPTY: Self = Self {
        generation: 1,
        live: false,
        retired: false,
        open: false,
        owner: 0,
        nodes: 0,
        head: 0,
        len: 0,
        queue: [Queued::EMPTY; QUEUE_CAPACITY],
        capless: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlockObject {
    generation: u32,
    live: bool,
    retired: bool,
    open: bool,
    owner: u64,
    nodes: u32,
    scope: BlockScope,
}
impl BlockObject {
    const EMPTY: Self = Self {
        generation: 1,
        live: false,
        retired: false,
        open: false,
        owner: 0,
        nodes: 0,
        scope: BlockScope {
            device: 0,
            first_sector: 0,
            sector_count: 0,
        },
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LaunchObject {
    generation: u32,
    live: bool,
    retired: bool,
    open: bool,
    owner: u64,
    nodes: u32,
    image: u32,
}
impl LaunchObject {
    const EMPTY: Self = Self {
        generation: 1,
        live: false,
        retired: false,
        open: false,
        owner: 0,
        nodes: 0,
        image: 0,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EntropyObject {
    generation: u32,
    live: bool,
    retired: bool,
    open: bool,
    owner: u64,
    nodes: u32,
}
impl EntropyObject {
    const EMPTY: Self = Self {
        generation: 1,
        live: false,
        retired: false,
        open: false,
        owner: 0,
        nodes: 0,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProcessObject {
    generation: u32,
    live: bool,
    retired: bool,
    open: bool,
    owner: u64,
    nodes: u32,
    child: u64,
    state: u8,
    code: u64,
}
impl ProcessObject {
    const EMPTY: Self = Self {
        generation: 1,
        live: false,
        retired: false,
        open: false,
        owner: 0,
        nodes: 0,
        child: 0,
        state: 0,
        code: 0,
    };
}

/// System-wide, read-only view of resources represented by the capability engine.
///
/// Availability fields describe independently reusable table/queue capacity,
/// not a reservation or guarantee that a specific operation can succeed.
/// Threads currently count the single scheduler context attached to each
/// registered process; this engine has no independently managed threads.
/// Memory, shared buffers, pinned pages, CPU time, storage and driver resources
/// are not represented here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub processes: usize,
    /// One scheduler execution context per registered process in the current ABI.
    pub threads: usize,
    /// Free slots in the process registry; PID monotonicity still applies.
    pub available_processes: usize,
    pub handles: usize,
    /// Free non-retired handle slots in currently registered processes.
    pub available_handle_slots: usize,
    pub nodes: usize,
    pub available_nodes: usize,
    pub endpoints: usize,
    pub available_endpoints: usize,
    pub open_endpoints: usize,
    pub queued_messages: usize,
    /// Free queue cells across live, open endpoints; this grants no send right.
    pub available_endpoint_queue_slots: usize,
    pub revoked_nodes: usize,
    pub retired_slots: usize,
    pub retired_nodes: usize,
    pub retired_endpoints: usize,
    pub block_objects: usize,
    pub available_block_objects: usize,
    pub retired_block_objects: usize,
    pub launch_objects: usize,
    pub available_launch_objects: usize,
    pub retired_launch_objects: usize,
    pub process_objects: usize,
    pub available_process_objects: usize,
    pub retired_process_objects: usize,
    pub entropy_objects: usize,
    pub available_entropy_objects: usize,
    pub retired_entropy_objects: usize,
    pub network_objects: usize,
    pub available_network_objects: usize,
    pub retired_network_objects: usize,
    pub display_objects: usize,
    pub available_display_objects: usize,
    pub retired_display_objects: usize,
    pub input_objects: usize,
    pub available_input_objects: usize,
    pub retired_input_objects: usize,
    pub power_objects: usize,
    pub retired_power_objects: usize,
    pub artifact_map_objects: usize,
    pub retired_artifact_map_objects: usize,
    pub artifact_verify_objects: usize,
    pub retired_artifact_verify_objects: usize,
    pub artifact_fill_objects: usize,
    pub retired_artifact_fill_objects: usize,
    pub audio_objects: usize,
    pub retired_audio_objects: usize,
    pub assist_read_objects: usize,
    pub retired_assist_read_objects: usize,
    pub assist_act_objects: usize,
    pub retired_assist_act_objects: usize,
    pub anchor_objects: usize,
    pub retired_anchor_objects: usize,
    pub state_digest: u64,
}

/// Read-only capability and IPC usage owned or held by one registered process.
///
/// This view covers only resources represented by the capability engine; it
/// does not account for memory, CPU time, storage, DMA or device-driver buffers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessUsage {
    pub pid: u64,
    pub handles: usize,
    pub authority_nodes_issued: usize,
    pub revoked_nodes_issued: usize,
    pub endpoints: usize,
    pub queued_messages: usize,
    pub block_objects: usize,
    pub launch_objects: usize,
    pub child_process_objects: usize,
    pub entropy_objects: usize,
    pub network_objects: usize,
    pub display_objects: usize,
    pub input_objects: usize,
    pub power_objects: usize,
    pub artifact_map_objects: usize,
    pub artifact_verify_objects: usize,
    pub artifact_fill_objects: usize,
    pub audio_objects: usize,
    pub assist_read_objects: usize,
    pub assist_act_objects: usize,
    pub anchor_objects: usize,
    pub available_handle_slots: usize,
    pub remaining_owned_endpoint_quota: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    processes: [Process; MAX_PROCESSES],
    nodes: [Node; MAX_NODES],
    endpoints: [Endpoint; MAX_ENDPOINTS],
    blocks: [BlockObject; MAX_BLOCK_DEVICES],
    launches: [LaunchObject; MAX_LAUNCH_OBJECTS],
    children: [ProcessObject; MAX_PROCESS_OBJECTS],
    entropy: [EntropyObject; MAX_ENTROPY_OBJECTS],
    network: [EntropyObject; MAX_NETWORK_OBJECTS],
    display: [EntropyObject; MAX_DISPLAY_OBJECTS],
    input: [EntropyObject; MAX_INPUT_OBJECTS],
    power: [EntropyObject; MAX_POWER_OBJECTS],
    artifact_map: [EntropyObject; MAX_ARTIFACT_MAP_OBJECTS],
    artifact_verify: [EntropyObject; MAX_ARTIFACT_VERIFY_OBJECTS],
    anchors: [EntropyObject; MAX_ANCHOR_DOMAINS],
    session_issue: [EntropyObject; MAX_SESSION_ISSUE_OBJECTS],
    session_observe: [EntropyObject; MAX_SESSION_OBSERVE_OBJECTS],
    artifact_fill: [EntropyObject; MAX_ARTIFACT_FILL_OBJECTS],
    audio: [EntropyObject; MAX_AUDIO_OBJECTS],
    assist_read: [EntropyObject; MAX_ASSIST_READ_OBJECTS],
    assist_act: [EntropyObject; MAX_ASSIST_ACT_OBJECTS],
    sessions: [Session; MAX_SESSION_OBJECTS],
    last_pid: u64,
}
/// A shared `&Engine` is a proof that nothing changes only as long as no field can change
/// behind it. A constant may not refer to such a field, so this line then stops the build.
/// Every field is also copied as a `Copy` value in `snapshot_into`; none holds a reference.
const _: &Engine = &Engine::new();
/// Caller-owned comparison storage. Never used as an authority engine or
/// restored into one. Initialize statically in a small-stack kernel.
pub struct AuthoritySnapshot {
    state: Engine,
}
impl AuthoritySnapshot {
    pub const fn new() -> Self {
        Self {
            state: Engine::new(),
        }
    }
    /// Exact typed comparison, including inactive slots and queue cells.
    pub fn matches(&self, engine: &Engine) -> bool {
        self.state == *engine
    }
    /// Only snapshot messages are exposed, for caller-supplied observable
    /// erasure before releasing its exclusive storage lease. No live Engine
    /// or authority metadata can be obtained through this interface.
    pub fn messages_mut(&mut self) -> impl Iterator<Item = &mut Message> {
        self.state
            .endpoints
            .iter_mut()
            .flat_map(|endpoint| endpoint.queue.iter_mut().map(|queued| &mut queued.message))
    }
}
impl Default for AuthoritySnapshot {
    fn default() -> Self {
        Self::new()
    }
}
/// Nonblocking exclusive lease for caller-owned snapshot storage. It never
/// provides storage access itself; the kernel must check IF=0 before borrowing
/// its private static buffer and end that borrow before releasing the lease.
pub struct SnapshotLock {
    held: core::sync::atomic::AtomicBool,
}
impl SnapshotLock {
    pub const fn new() -> Self {
        Self {
            held: core::sync::atomic::AtomicBool::new(false),
        }
    }
    pub fn try_claim(&self) -> Option<SnapshotLease<'_>> {
        self.held
            .compare_exchange(
                false,
                true,
                core::sync::atomic::Ordering::Acquire,
                core::sync::atomic::Ordering::Relaxed,
            )
            .ok()?;
        Some(SnapshotLease { lock: self })
    }
}
impl Default for SnapshotLock {
    fn default() -> Self {
        Self::new()
    }
}
pub struct SnapshotLease<'a> {
    lock: &'a SnapshotLock,
}
impl Drop for SnapshotLease<'_> {
    fn drop(&mut self) {
        self.lock
            .held
            .store(false, core::sync::atomic::Ordering::Release);
    }
}
impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}
impl Engine {
    /// Copy each complete typed authority array directly into reserved storage.
    /// No Engine-sized return value, clone, allocator or padding comparison.
    /// Exhaustive binding plus deny(unused_variables) makes field growth a
    /// compile error until this coverage is deliberately extended.
    #[deny(unused_variables)]
    #[inline(never)]
    pub fn snapshot_into(&self, destination: &mut AuthoritySnapshot) {
        let Self {
            processes,
            nodes,
            endpoints,
            blocks,
            launches,
            children,
            entropy,
            network,
            display,
            input,
            power,
            artifact_map,
            artifact_verify,
            anchors,
            session_issue,
            session_observe,
            artifact_fill,
            audio,
            assist_read,
            assist_act,
            sessions,
            last_pid,
        } = self;
        let out = &mut destination.state;
        out.processes.copy_from_slice(processes);
        out.nodes.copy_from_slice(nodes);
        out.endpoints.copy_from_slice(endpoints);
        out.blocks.copy_from_slice(blocks);
        out.launches.copy_from_slice(launches);
        out.children.copy_from_slice(children);
        out.entropy.copy_from_slice(entropy);
        out.network.copy_from_slice(network);
        out.display.copy_from_slice(display);
        out.input.copy_from_slice(input);
        out.power.copy_from_slice(power);
        out.artifact_map.copy_from_slice(artifact_map);
        out.artifact_verify.copy_from_slice(artifact_verify);
        out.anchors.copy_from_slice(anchors);
        out.session_issue.copy_from_slice(session_issue);
        out.session_observe.copy_from_slice(session_observe);
        out.artifact_fill.copy_from_slice(artifact_fill);
        out.audio.copy_from_slice(audio);
        out.assist_read.copy_from_slice(assist_read);
        out.assist_act.copy_from_slice(assist_act);
        out.sessions.copy_from_slice(sessions);
        out.last_pid = *last_pid;
    }
    /// Use directly in a static initializer in the kernel, not as a stack local.
    pub const fn new() -> Self {
        Self {
            processes: [Process::EMPTY; MAX_PROCESSES],
            nodes: [Node::EMPTY; MAX_NODES],
            endpoints: [Endpoint::EMPTY; MAX_ENDPOINTS],
            blocks: [BlockObject::EMPTY; MAX_BLOCK_DEVICES],
            launches: [LaunchObject::EMPTY; MAX_LAUNCH_OBJECTS],
            children: [ProcessObject::EMPTY; MAX_PROCESS_OBJECTS],
            entropy: [EntropyObject::EMPTY; MAX_ENTROPY_OBJECTS],
            network: [EntropyObject::EMPTY; MAX_NETWORK_OBJECTS],
            display: [EntropyObject::EMPTY; MAX_DISPLAY_OBJECTS],
            input: [EntropyObject::EMPTY; MAX_INPUT_OBJECTS],
            power: [EntropyObject::EMPTY; MAX_POWER_OBJECTS],
            artifact_map: [EntropyObject::EMPTY; MAX_ARTIFACT_MAP_OBJECTS],
            artifact_verify: [EntropyObject::EMPTY; MAX_ARTIFACT_VERIFY_OBJECTS],
            anchors: [EntropyObject::EMPTY; MAX_ANCHOR_DOMAINS],
            session_issue: [EntropyObject::EMPTY; MAX_SESSION_ISSUE_OBJECTS],
            session_observe: [EntropyObject::EMPTY; MAX_SESSION_OBSERVE_OBJECTS],
            artifact_fill: [EntropyObject::EMPTY; MAX_ARTIFACT_FILL_OBJECTS],
            audio: [EntropyObject::EMPTY; MAX_AUDIO_OBJECTS],
            assist_read: [EntropyObject::EMPTY; MAX_ASSIST_READ_OBJECTS],
            assist_act: [EntropyObject::EMPTY; MAX_ASSIST_ACT_OBJECTS],
            sessions: [Session::EMPTY; MAX_SESSION_OBJECTS],
            last_pid: 0,
        }
    }
    /// Manifest-only: the holder may ask the kernel broker for raw entropy
    /// bytes. Like `Launch`, the type knows no derive/transfer/revoke.
    pub fn create_entropy(&mut self, owner: u64) -> Result<u64, Error> {
        let p = self.process(owner)?;
        let slot = self.slots(p, 1)?[0];
        let node = self.free_nodes(1)?[0];
        let object = self
            .entropy
            .iter()
            .position(|e| !e.live && !e.retired)
            .ok_or(Error::Quota)?;
        let generation = self.entropy[object].generation;
        self.entropy[object] = EntropyObject {
            generation,
            live: true,
            open: true,
            owner,
            ..EntropyObject::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: (ENTROPY_BASE + object) as u16,
                generation,
            },
            Id::NONE,
            owner,
            ENTROPY_RIGHTS,
            0,
        );
        Ok(self.attach(p, slot, self.node_id(node)))
    }
    pub fn authorize_entropy(&self, pid: u64, handle: u64) -> Result<EntropyAuthorization, Error> {
        let node = self.resolve(pid, handle)?;
        let object = self.nodes[node].object;
        let i = object.index as usize;
        if !(ENTROPY_BASE..NETWORK_BASE).contains(&i) {
            return Err(Error::Type);
        }
        self.require(node, ENTROPY)?;
        Ok(EntropyAuthorization {
            object_key: (u64::from(object.generation) << 32) | u64::from(object.index),
        })
    }
    pub fn check_entropy(&self, pid: u64, handle: u64) -> Result<(), Error> {
        self.authorize_entropy(pid, handle).map(|_| ())
    }
    /// Manifest-only raw network authority. No process can manufacture, derive
    /// or transfer this handle; closing it and owner exit invalidate it.
    pub fn create_network(&mut self, owner: u64) -> Result<u64, Error> {
        let p = self.process(owner)?;
        let slot = self.slots(p, 1)?[0];
        let node = self.free_nodes(1)?[0];
        let object = self
            .network
            .iter()
            .position(|e| !e.live && !e.retired)
            .ok_or(Error::Quota)?;
        let generation = self.network[object].generation;
        self.network[object] = EntropyObject {
            generation,
            live: true,
            open: true,
            owner,
            ..EntropyObject::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: (NETWORK_BASE + object) as u16,
                generation,
            },
            Id::NONE,
            owner,
            NETWORK_RIGHTS,
            0,
        );
        Ok(self.attach(p, slot, self.node_id(node)))
    }
    pub fn check_network(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        let node = self.resolve(pid, handle)?;
        let i = self.nodes[node].object.index as usize;
        if !(NETWORK_BASE..DISPLAY_BASE).contains(&i) {
            return Err(Error::Type);
        }
        self.require(node, NETWORK)?;
        let object = self.nodes[node].object;
        Ok(u64::from(object.index) | u64::from(object.generation) << 32)
    }
    /// Manifest-only display/input/power creation; none of these types knows
    /// DERIVE, TRANSFER or REVOKE. One live object per source globally.
    pub fn create_display(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, DISPLAY)
    }
    pub fn create_input(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, INPUT)
    }
    pub fn create_power(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, POWER)
    }
    /// Manifest-only L01 artifact rights. Each names the single phase-1
    /// artifact; the kernel binds the object key to its artifact state.
    pub fn create_artifact_map(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, ARTIFACT_MAP)
    }
    pub fn create_artifact_verify(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, ARTIFACT_VERIFY)
    }
    pub fn create_artifact_fill(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, ARTIFACT_FILL)
    }
    /// Manifest-only H03-T3b audio output right for the ring-3 broker.
    pub fn create_audio(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, AUDIO)
    }
    /// U04 S3 manifest-only `ASSIST_READ` or `ASSIST_ACT` for the broker. The
    /// owner must already be bound to a session that is not retiring: that
    /// immutable binding is the object's scope (ADR item 3). A session has at
    /// most one live object of each kind, and one broker holds both, so a
    /// second broker for the same session is refused.
    pub fn create_assist(&mut self, owner: u64, right: u64) -> Result<u64, Error> {
        let (same, other) = match right {
            ASSIST_READ => (self.assist_read.as_slice(), self.assist_act.as_slice()),
            ASSIST_ACT => (self.assist_act.as_slice(), self.assist_read.as_slice()),
            _ => return Err(Error::Invalid),
        };
        let binding = self.processes[self.process(owner)?].session;
        if binding == Id::NONE {
            return Err(Error::Type);
        }
        if self.sessions[binding.index as usize].state == SESSION_RETIRING {
            return Err(Error::Revoked);
        }
        let in_session = |e: &&EntropyObject| {
            e.live
                && self
                    .process(e.owner)
                    .is_ok_and(|p| self.processes[p].session == binding)
        };
        if same.iter().any(|e| in_session(&e))
            || other.iter().any(|e| in_session(&e) && e.owner != owner)
        {
            return Err(Error::Access);
        }
        self.create_console_source(owner, right)
    }
    /// Manifest-only: one live, non-delegable object per domain.
    /// Only kernel bootstrap may select which domains receive a grant.
    pub fn create_anchor(&mut self, owner: u64, domain: u8) -> Result<u64, Error> {
        let index = usize::from(domain);
        let object = self.anchors.get(index).ok_or(Error::Invalid)?;
        if object.live || object.retired {
            return Err(Error::Quota);
        }
        let generation = object.generation;
        let process = self.process(owner)?;
        let slot = self.slots(process, 1)?[0];
        let node = self.free_nodes(1)?[0];
        self.anchors[index] = EntropyObject {
            generation,
            live: true,
            open: true,
            owner,
            ..EntropyObject::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: (ANCHOR_BASE + index) as u16,
                generation,
            },
            Id::NONE,
            owner,
            ANCHOR,
            0,
        );
        Ok(self.attach(process, slot, self.node_id(node)))
    }
    fn create_console_source(&mut self, owner: u64, rights: u64) -> Result<u64, Error> {
        if ![
            DISPLAY,
            INPUT,
            POWER,
            ARTIFACT_MAP,
            ARTIFACT_VERIFY,
            SESSION_ISSUE,
            SESSION_OBSERVE,
            ARTIFACT_FILL,
            AUDIO,
            ASSIST_READ,
            ASSIST_ACT,
        ]
        .contains(&rights)
        {
            return Err(Error::Invalid);
        }
        let p = self.process(owner)?;
        // L01 separation (B review of #633, condition 1; B F2 of the R3
        // ruling): one process holds at most one of MAP, VERIFY and FILL. A
        // mapping holder cannot verify, the verifier never maps, and a filler
        // can neither verify its own bytes nor map them. Refused before any
        // slot, node or object state changes, also when capacity is free.
        let artifact = [
            (ARTIFACT_MAP, self.artifact_map.as_slice()),
            (ARTIFACT_VERIFY, self.artifact_verify.as_slice()),
            (ARTIFACT_FILL, self.artifact_fill.as_slice()),
        ];
        if artifact.iter().any(|&(right, _)| right == rights)
            && artifact.iter().any(|&(right, objects)| {
                right != rights && objects.iter().any(|e| e.live && e.owner == owner)
            })
        {
            return Err(Error::Access);
        }
        let slot = self.slots(p, 1)?[0];
        let node = self.free_nodes(1)?[0];
        let (objects, base) = match rights {
            DISPLAY => (self.display.as_mut_slice(), DISPLAY_BASE),
            INPUT => (self.input.as_mut_slice(), INPUT_BASE),
            POWER => (self.power.as_mut_slice(), POWER_BASE),
            ARTIFACT_MAP => (self.artifact_map.as_mut_slice(), ARTIFACT_MAP_BASE),
            ARTIFACT_VERIFY => (self.artifact_verify.as_mut_slice(), ARTIFACT_VERIFY_BASE),
            SESSION_ISSUE => (self.session_issue.as_mut_slice(), SESSION_ISSUE_BASE),
            SESSION_OBSERVE => (self.session_observe.as_mut_slice(), SESSION_OBSERVE_BASE),
            ARTIFACT_FILL => (self.artifact_fill.as_mut_slice(), ARTIFACT_FILL_BASE),
            AUDIO => (self.audio.as_mut_slice(), AUDIO_BASE),
            ASSIST_READ => (self.assist_read.as_mut_slice(), ASSIST_READ_BASE),
            ASSIST_ACT => (self.assist_act.as_mut_slice(), ASSIST_ACT_BASE),
            _ => unreachable!("console-source selector was validated"),
        };
        let object = objects
            .iter()
            .position(|e| !e.live && !e.retired)
            .ok_or(Error::Quota)?;
        let generation = objects[object].generation;
        objects[object] = EntropyObject {
            generation,
            live: true,
            open: true,
            owner,
            ..EntropyObject::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: (base + object) as u16,
                generation,
            },
            Id::NONE,
            owner,
            rights,
            0,
        );
        Ok(self.attach(p, slot, self.node_id(node)))
    }
    pub fn check_display(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(pid, handle, DISPLAY_BASE..INPUT_BASE, DISPLAY)
    }
    pub fn check_input(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(pid, handle, INPUT_BASE..POWER_BASE, INPUT)
    }
    /// Returns the object key; the caller still decides whether S5 may happen.
    pub fn check_power(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(pid, handle, POWER_BASE..ARTIFACT_MAP_BASE, POWER)
    }
    /// Returns the object key; the kernel still checks the artifact state.
    pub fn check_artifact_map(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(
            pid,
            handle,
            ARTIFACT_MAP_BASE..ARTIFACT_VERIFY_BASE,
            ARTIFACT_MAP,
        )
    }
    pub fn check_artifact_verify(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(
            pid,
            handle,
            ARTIFACT_VERIFY_BASE..ANCHOR_BASE,
            ARTIFACT_VERIFY,
        )
    }
    pub fn check_artifact_fill(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(pid, handle, ARTIFACT_FILL_BASE..AUDIO_BASE, ARTIFACT_FILL)
    }
    /// Returns the object key of the broker's audio output right.
    pub fn check_audio(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(pid, handle, AUDIO_BASE..ASSIST_READ_BASE, AUDIO)
    }
    /// Returns the object key of the broker's `ASSIST_READ` right. Not a
    /// sufficient gate on its own: it ignores session state, so a locked or
    /// retiring session still passes. Every use must also check `assist_of`
    /// and its epochs (ADR item 4).
    pub fn check_assist_read(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(pid, handle, ASSIST_READ_BASE..ASSIST_ACT_BASE, ASSIST_READ)
    }
    /// Returns the object key of the broker's `ASSIST_ACT` right; not a
    /// sufficient gate on its own, as for `check_assist_read`.
    pub fn check_assist_act(&self, pid: u64, handle: u64) -> Result<u64, Error> {
        self.check_console_source(pid, handle, ASSIST_ACT_BASE..OBJECT_COUNT, ASSIST_ACT)
    }
    /// Returns the manifest-bound domain and the object-generation key.
    pub fn check_anchor(&self, pid: u64, handle: u64) -> Result<(u8, u64), Error> {
        let key =
            self.check_console_source(pid, handle, ANCHOR_BASE..SESSION_ISSUE_BASE, ANCHOR)?;
        let domain = (key as u32 as usize - ANCHOR_BASE) as u8;
        Ok((domain, key))
    }

    // ---- A03 session principal (docs/handoffs/A/A03-SESSION-PRINCIPAL-SPEC.md) ----

    /// Manifest-only: only kernel bootstrap gives the session service this.
    pub fn create_session_issue(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, SESSION_ISSUE)
    }
    /// Manifest-only: only kernel bootstrap gives this to one of the holders
    /// that `SESSION_OBSERVE` names (A03 spec 4.2).
    pub fn create_session_observe(&mut self, owner: u64) -> Result<u64, Error> {
        self.create_console_source(owner, SESSION_OBSERVE)
    }
    fn session_issuer(&self, pid: u64, handle: u64) -> Result<(), Error> {
        self.check_console_source(
            pid,
            handle,
            SESSION_ISSUE_BASE..SESSION_OBSERVE_BASE,
            SESSION_ISSUE,
        )?;
        // S8: the issuer is a system principal and never session-bound, so a
        // retirement can never end the service that performs it.
        if self.processes[self.process(pid)?].session != Id::NONE {
            return Err(Error::Access);
        }
        Ok(())
    }
    fn session_observer(&self, pid: u64, handle: u64) -> Result<(), Error> {
        self.check_console_source(
            pid,
            handle,
            SESSION_OBSERVE_BASE..ARTIFACT_FILL_BASE,
            SESSION_OBSERVE,
        )
        .map(|_| ())
    }
    /// A live (`Active` or `Locked`) incarnation named exactly by `key`.
    /// Free, retiring, retired, stale and malformed keys are all `Revoked`.
    fn session_index(&self, key: u64) -> Result<usize, Error> {
        let index = usize::try_from(key & 0xffff_ffff).map_err(|_| Error::Revoked)?;
        let generation = (key >> 32) as u32;
        let s = self.sessions.get(index).ok_or(Error::Revoked)?;
        if s.retired
            || s.generation != generation
            || !matches!(s.state, SESSION_ACTIVE | SESSION_LOCKED)
        {
            return Err(Error::Revoked);
        }
        Ok(index)
    }
    /// Rev 4 (A -> B -> A): advances every other live session's
    /// `switch_epoch` when session `except` becomes `Active`. It never wraps:
    /// a session that cannot record another switch is retired instead (spec
    /// 4.1, S4; its processes are reaped). Infallible, so callers run it only
    /// after every fallible check of the activation has passed.
    fn switch_others(&mut self, except: usize) {
        for i in 0..MAX_SESSION_OBJECTS {
            if i != except && matches!(self.sessions[i].state, SESSION_ACTIVE | SESSION_LOCKED) {
                match self.sessions[i].switch_epoch.checked_add(1) {
                    Some(next) => self.sessions[i].switch_epoch = next,
                    None => self.begin_retirement(i),
                }
            }
        }
    }
    fn session_key(index: usize, generation: u32) -> u64 {
        index as u64 | u64::from(generation) << 32
    }
    /// A session the calling `SESSION_ISSUE` holder opened.
    fn issued_session(&self, pid: u64, issue: u64, key: u64) -> Result<usize, Error> {
        self.session_issuer(pid, issue)?;
        let i = self.session_index(key)?;
        if self.sessions[i].issuer != pid {
            return Err(Error::Access);
        }
        Ok(i)
    }
    /// Sign-in: after authentication the session service opens an `Active`
    /// session for `user`. The kernel cannot verify the user and does not try.
    pub fn session_open(&mut self, pid: u64, issue: u64, user: u64) -> Result<u64, Error> {
        self.session_issuer(pid, issue)?;
        if user == 0 {
            return Err(Error::Invalid);
        }
        let i = self
            .sessions
            .iter()
            .position(|s| !s.retired && s.state == SESSION_FREE)
            .ok_or(Error::Quota)?;
        let generation = self.sessions[i].generation;
        self.switch_others(i);
        self.sessions[i] = Session {
            generation,
            state: SESSION_ACTIVE,
            user,
            issuer: pid,
            ..Session::EMPTY
        };
        Ok(Self::session_key(i, generation))
    }
    /// Lock or unlock. Neither changes the key or generation; every
    /// `Locked -> Active` advances `unlock_epoch` and every other live
    /// session's `switch_epoch`.
    pub fn session_set_state(
        &mut self,
        pid: u64,
        issue: u64,
        key: u64,
        state: u8,
    ) -> Result<u32, Error> {
        let i = self.issued_session(pid, issue, key)?;
        let s = self.sessions[i];
        let unlock_epoch = match (s.state, state) {
            (SESSION_LOCKED, SESSION_ACTIVE) => {
                s.unlock_epoch.checked_add(1).ok_or(Error::Quota)?
            }
            (_, SESSION_ACTIVE | SESSION_LOCKED) => s.unlock_epoch,
            _ => return Err(Error::Invalid),
        };
        if s.state == SESSION_LOCKED && state == SESSION_ACTIVE {
            self.switch_others(i);
        }
        self.sessions[i] = Session {
            state,
            issuer: pid,
            unlock_epoch,
            ..s
        };
        Ok(unlock_epoch)
    }
    /// Retirement step 1: the session becomes `Retiring` (every query answers
    /// `Revoked` from now on) and the number of its live bound processes is
    /// returned. The kernel ends them through `session_orphans` (step 2);
    /// step 3 (generation advance, slot free) runs in `exit` once the last
    /// one is gone, or here at once when none is bound.
    pub fn session_retire(&mut self, pid: u64, issue: u64, key: u64) -> Result<usize, Error> {
        let i = self.issued_session(pid, issue, key)?;
        self.begin_retirement(i);
        Ok(self.sessions[i].members as usize)
    }
    fn begin_retirement(&mut self, i: usize) {
        self.sessions[i].state = SESSION_RETIRING;
        self.sessions[i].issuer = 0;
        if self.sessions[i].members == 0 {
            self.finish_session(i);
        }
    }
    /// Live processes bound to a retiring session, which the kernel must end
    /// (retirement step 2, mirroring `orphans`). Returns the count written.
    pub fn session_orphans(&self, out: &mut [u64; MAX_PROCESSES]) -> usize {
        let mut n = 0;
        for p in &self.processes {
            if p.live
                && p.session != Id::NONE
                && self.sessions[p.session.index as usize].state == SESSION_RETIRING
            {
                out[n] = p.pid;
                n += 1;
            }
        }
        n
    }
    fn finish_session(&mut self, i: usize) {
        let (generation, retired) = advance(self.sessions[i].generation);
        self.sessions[i] = Session {
            generation,
            retired,
            ..Session::EMPTY
        };
    }
    fn bind(&mut self, pid: u64, binding: Id) -> Result<(), Error> {
        let p = self.process(pid)?;
        if binding != Id::NONE {
            let members = &mut self.sessions[binding.index as usize].members;
            *members = members.checked_add(1).ok_or(Error::Quota)?;
        }
        self.processes[p].session = binding;
        Ok(())
    }
    /// Registers `pid` with its spawner's binding (S3). A spawner whose
    /// session is retiring cannot add processes to it.
    pub fn register_child(&mut self, pid: u64, spawner: u64) -> Result<(), Error> {
        let binding = self.processes[self.process(spawner)?].session;
        if binding != Id::NONE && self.sessions[binding.index as usize].state == SESSION_RETIRING {
            return Err(Error::Revoked);
        }
        self.register(pid)?;
        self.bind(pid, binding)
    }
    /// Registers `pid` into an `Active` session that the `SESSION_ISSUE`
    /// holder `issuer` opened (the session's first process).
    pub fn register_in_session(
        &mut self,
        pid: u64,
        issuer: u64,
        issue: u64,
        key: u64,
    ) -> Result<(), Error> {
        let i = self.issued_session(issuer, issue, key)?;
        if self.sessions[i].issuer != issuer || self.sessions[i].state != SESSION_ACTIVE {
            return Err(Error::Access);
        }
        let binding = Id {
            index: i as u16,
            generation: self.sessions[i].generation,
        };
        self.register(pid)?;
        self.bind(pid, binding)
    }
    fn session_record(&self, key: u64) -> Result<SessionRecord, Error> {
        let s = self.sessions[self.session_index(key)?];
        Ok(SessionRecord {
            key,
            user: s.user,
            state: s.state,
            unlock_epoch: s.unlock_epoch,
            switch_epoch: s.switch_epoch,
        })
    }
    /// An issuer may inspect only its own live session; no observer right is issued.
    pub fn issued_session_record(
        &self,
        pid: u64,
        issue: u64,
        key: u64,
    ) -> Result<SessionRecord, Error> {
        self.issued_session(pid, issue, key)?;
        self.session_record(key)
    }
    /// The kernel record of `target`'s session (option B delivery). PIDs are
    /// never reused and bindings are immutable, so this can only describe
    /// the sender itself or refuse: `Closed` for a PID that is not live,
    /// `Type` for an unbound process, `Revoked` once its session retires.
    pub fn session_of(&self, pid: u64, observe: u64, target: u64) -> Result<SessionRecord, Error> {
        self.session_observer(pid, observe)?;
        let p = self.process(target).map_err(|_| Error::Closed)?;
        let binding = self.processes[p].session;
        if binding == Id::NONE {
            return Err(Error::Type);
        }
        self.session_record(Self::session_key(
            binding.index as usize,
            binding.generation,
        ))
    }
    /// ADR-U04-ASSIST-RIGHTS item 5 (`0xD5 assist_of`): the ASSIST mask that
    /// `target` holds and its session record. The mask is computed from the
    /// target's live handles and is `ASSIST_RIGHTS`-only: no other right of
    /// the PID is disclosed. Refusals are exactly those of `session_of`.
    pub fn assist_of(
        &self,
        pid: u64,
        observe: u64,
        target: u64,
    ) -> Result<(u64, SessionRecord), Error> {
        let record = self.session_of(pid, observe, target)?;
        let p = self.process(target).map_err(|_| Error::Closed)?;
        let mask = self.processes[p].slots[1..]
            .iter()
            .filter(|s| self.node_live(s.node))
            .fold(0, |m, s| m | self.nodes[s.node.index as usize].rights)
            & ASSIST_RIGHTS;
        Ok((mask, record))
    }
    pub fn session_query(&self, pid: u64, observe: u64, key: u64) -> Result<SessionRecord, Error> {
        self.session_observer(pid, observe)?;
        self.session_record(key)
    }
    /// Read-only audit (A03, B condition 3 on #536): writes the PID of every
    /// live process with a handle to a live node carrying `right` and returns
    /// `(holders, nodes)`. `nodes` counts every live node carrying `right`,
    /// also one referenced only by a queued message. It reads node rights,
    /// never an object-index range, so appended object types cannot widen it.
    pub fn right_holders(&self, right: u64, out: &mut [u64; MAX_PROCESSES]) -> (usize, usize) {
        let mut holders = 0;
        for p in self.processes.iter().filter(|p| p.live) {
            if p.slots[1..].iter().any(|s| {
                self.node_live(s.node) && self.nodes[s.node.index as usize].rights & right != 0
            }) {
                out[holders] = p.pid;
                holders += 1;
            }
        }
        let nodes = self
            .nodes
            .iter()
            .filter(|n| n.live && n.rights & right != 0)
            .count();
        (holders, nodes)
    }
    /// Read-only audit (A03): sessions that are not free (Active, Locked or
    /// still Retiring).
    pub fn live_sessions(&self) -> usize {
        self.sessions
            .iter()
            .filter(|s| s.state != SESSION_FREE)
            .count()
    }
    fn check_console_source(
        &self,
        pid: u64,
        handle: u64,
        range: core::ops::Range<usize>,
        right: u64,
    ) -> Result<u64, Error> {
        let node = self.resolve(pid, handle)?;
        let object = self.nodes[node].object;
        if !range.contains(&(object.index as usize)) {
            return Err(Error::Type);
        }
        self.require(node, right)?;
        Ok(u64::from(object.index) | u64::from(object.generation) << 32)
    }
    /// Capacity probe for a spawner: true when one more process can register.
    pub fn can_register(&self) -> bool {
        self.processes.iter().any(|p| !p.live)
    }
    /// Process table capacity only; does not reserve entries or validate PIDs.
    pub fn available_processes(&self) -> usize {
        self.processes.iter().filter(|p| !p.live).count()
    }
    /// Read-only manifest lifecycle preflight. This reserves or grants nothing.
    pub fn is_registered(&self, pid: u64) -> bool {
        self.process(pid).is_ok()
    }
    /// Free node count, so a caller can check all resources before committing.
    pub fn available_nodes(&self) -> usize {
        self.nodes.iter().filter(|n| !n.live && !n.retired).count()
    }
    /// Free endpoint objects. Closed tombstones and retired objects do not
    /// count: their stale references must never alias a replacement endpoint.
    pub fn available_endpoints(&self) -> usize {
        self.endpoints
            .iter()
            .filter(|e| !e.live && !e.retired)
            .count()
    }
    /// Conservative owner-quota preflight for a bounded manifest transaction.
    /// Only exact current handles of `owner` are considered closed. Handles of
    /// the listed exiting principals are also disregarded. Stale handles never
    /// exempt an unrelated endpoint that reused the same local slot.
    ///
    /// Queued capability references are retained conservatively, even if later
    /// teardown would cancel their messages. A false result may refuse a safe
    /// transaction; a true result only predicts the per-owner endpoint quota.
    /// Global objects/nodes, local slots, authority and lifecycle checks remain
    /// the caller's responsibility. This query reserves and changes nothing.
    pub fn can_create_owned_endpoints_after_closing(
        &self,
        owner: u64,
        handles: &[u64],
        additional: usize,
        exiting_pids: &[u64],
    ) -> bool {
        if self.process(owner).is_err()
            || exiting_pids.contains(&owner)
            || handles.len() > MAX_SLOTS
            || exiting_pids.len() > MAX_PROCESSES
            || additional > MAX_OWNED_ENDPOINTS
        {
            return false;
        }
        let mut retained = 0usize;
        for (index, endpoint) in self.endpoints.iter().enumerate() {
            if !endpoint.live || endpoint.owner != owner {
                continue;
            }
            let object = Id {
                index: index as u16,
                generation: endpoint.generation,
            };
            let held = self.processes.iter().any(|process| {
                process.live
                    && !exiting_pids.contains(&process.pid)
                    && process.slots[1..].iter().enumerate().any(|(i, slot)| {
                        let handle = (u64::from(slot.generation) << 32) | (i as u64 + 1);
                        self.node_live(slot.node)
                            && self.nodes[slot.node.index as usize].object == object
                            && !(process.pid == owner && handles.contains(&handle))
                    })
            });
            // An endpoint object can also be kept alive by a capability in a
            // queued message. Keep those references rather than duplicating
            // maintain()/exit() cancellation and revocation policy here.
            let queued = self.endpoints.iter().any(|queue| {
                (0..usize::from(queue.len)).any(|position| {
                    let entry = &queue.queue[(usize::from(queue.head) + position) % QUEUE_CAPACITY];
                    entry.caps[..entry.message.cap_count as usize]
                        .iter()
                        .any(|node| {
                            self.node_live(*node)
                                && self.nodes[node.index as usize].object == object
                        })
                })
            });
            retained += usize::from(held || queued);
        }
        retained + additional <= MAX_OWNED_ENDPOINTS
    }
    /// Manifest-only nondelegable source-object capacity after this principal
    /// exits. Slot/node availability is separate. Terminal generations retire
    /// on reclamation and cannot be used by the replacement service.
    pub fn can_create_display_after_exit(&self, exiting_pid: u64) -> bool {
        Self::console_source_available_after_exit(&self.display, exiting_pid)
    }
    pub fn can_create_input_after_exit(&self, exiting_pid: u64) -> bool {
        Self::console_source_available_after_exit(&self.input, exiting_pid)
    }
    fn console_source_available_after_exit(objects: &[EntropyObject], exiting_pid: u64) -> bool {
        objects.iter().any(|object| {
            !object.retired
                && (!object.live || object.owner == exiting_pid && object.generation != u32::MAX)
        })
    }
    /// Free local slots of a live process (0 for an unknown pid).
    pub fn available_slots(&self, pid: u64) -> usize {
        match self.process(pid) {
            Ok(p) => self.processes[p].slots[1..]
                .iter()
                .filter(|s| !s.retired && s.node == Id::NONE)
                .count(),
            Err(_) => 0,
        }
    }
    /// Read-only precheck that `bootstrap_delegate(from, handle, _, rights)`
    /// would pass its authority rules; it reserves nothing.
    pub fn check_delegation(&self, from: u64, handle: u64, rights: u64) -> Result<(), Error> {
        let n = self.resolve(from, handle)?;
        self.require(n, TRANSFER)?;
        if rights & !KNOWN_RIGHTS != 0 {
            return Err(Error::Invalid);
        }
        self.subset(n, rights, true)?;
        if self.nodes[n].depth >= MAX_DEPTH {
            return Err(Error::Quota);
        }
        Ok(())
    }
    /// Manifest-only: one `Launch` object for a built-in image. Apps cannot
    /// create, derive, transfer or revoke it; they can only use or close it.
    pub fn create_launch(&mut self, owner: u64, image: u32) -> Result<u64, Error> {
        let p = self.process(owner)?;
        let slot = self.slots(p, 1)?[0];
        let node = self.free_nodes(1)?[0];
        let object = self
            .launches
            .iter()
            .position(|l| !l.live && !l.retired)
            .ok_or(Error::Quota)?;
        let generation = self.launches[object].generation;
        self.launches[object] = LaunchObject {
            generation,
            live: true,
            open: true,
            owner,
            image,
            ..LaunchObject::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: (LAUNCH_BASE + object) as u16,
                generation,
            },
            Id::NONE,
            owner,
            LAUNCH_RIGHTS,
            0,
        );
        Ok(self.attach(p, slot, self.node_id(node)))
    }
    pub fn check_launch(&self, pid: u64, handle: u64) -> Result<u32, Error> {
        let node = self.resolve(pid, handle)?;
        let i = self.nodes[node].object.index as usize;
        if !(LAUNCH_BASE..PROCESS_BASE).contains(&i) {
            return Err(Error::Type);
        }
        self.require(node, LAUNCH)?;
        Ok(self.launches[i - LAUNCH_BASE].image)
    }
    /// True when one more `Process` object can be created.
    pub fn can_create_process(&self) -> bool {
        self.children.iter().any(|c| !c.live && !c.retired)
    }
    /// Free typed process objects only; does not reserve an owner handle.
    pub fn available_process_objects(&self) -> usize {
        self.children
            .iter()
            .filter(|c| !c.live && !c.retired)
            .count()
    }
    /// Kernel-only, after the child is registered: the spawner receives the
    /// only handle to a fresh `Process` object; the child itself holds none.
    pub fn create_process(&mut self, owner: u64, child: u64) -> Result<u64, Error> {
        self.create_process_with(owner, child, PROCESS_RIGHTS)
    }
    /// `create_process` with a non-empty subset of `PROCESS_RIGHTS`, such as an
    /// `OBSERVE`-only status handle. Process handles carry no `DERIVE`, so this
    /// is the only way to hand out a narrower one.
    pub fn create_process_with(
        &mut self,
        owner: u64,
        child: u64,
        rights: u64,
    ) -> Result<u64, Error> {
        if rights == 0 || rights & !PROCESS_RIGHTS != 0 {
            return Err(Error::Invalid);
        }
        let p = self.process(owner)?;
        self.process(child)?;
        if child == owner || self.children.iter().any(|c| c.live && c.child == child) {
            return Err(Error::Invalid);
        }
        let slot = self.slots(p, 1)?[0];
        let node = self.free_nodes(1)?[0];
        let object = self
            .children
            .iter()
            .position(|c| !c.live && !c.retired)
            .ok_or(Error::Quota)?;
        let generation = self.children[object].generation;
        self.children[object] = ProcessObject {
            generation,
            live: true,
            open: true,
            owner,
            child,
            state: PROCESS_RUNNING,
            code: 0,
            ..ProcessObject::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: (PROCESS_BASE + object) as u16,
                generation,
            },
            Id::NONE,
            owner,
            rights,
            0,
        );
        Ok(self.attach(p, slot, self.node_id(node)))
    }
    pub fn check_process(
        &self,
        pid: u64,
        handle: u64,
        required: u64,
    ) -> Result<ProcessView, Error> {
        let node = self.resolve(pid, handle)?;
        let i = self.nodes[node].object.index as usize;
        if !(PROCESS_BASE..ENTROPY_BASE).contains(&i) {
            return Err(Error::Type);
        }
        self.require(node, required)?;
        let c = self.children[i - PROCESS_BASE];
        Ok(ProcessView {
            child: c.child,
            state: c.state,
            code: c.code,
        })
    }
    /// Record how a child ended. Call before `exit(child)`. Returns whether a
    /// running `Process` object named this child.
    pub fn process_died(&mut self, child: u64, state: u8, code: u64) -> bool {
        if !matches!(state, PROCESS_EXITED | PROCESS_FAULTED | PROCESS_KILLED) {
            return false;
        }
        let mut found = false;
        for c in &mut self.children {
            if c.live && c.child == child && c.state == PROCESS_RUNNING {
                c.state = state;
                c.code = code;
                found = true;
            }
        }
        self.maintain();
        found
    }
    /// Running children whose spawner is no longer live; the kernel must end
    /// them (invariant 5 of K05). Returns the count written into `out`.
    pub fn orphans(&self, out: &mut [u64; MAX_PROCESS_OBJECTS]) -> usize {
        let mut n = 0;
        for c in &self.children {
            if c.live && c.state == PROCESS_RUNNING && self.process(c.owner).is_err() {
                out[n] = c.child;
                n += 1;
            }
        }
        n
    }
    pub fn register(&mut self, pid: u64) -> Result<(), Error> {
        if pid == 0 || pid <= self.last_pid {
            return Err(Error::Invalid);
        }
        let p = self
            .processes
            .iter()
            .position(|p| !p.live)
            .ok_or(Error::Quota)?;
        self.processes[p].pid = pid;
        self.processes[p].live = true;
        self.processes[p].session = Id::NONE;
        self.last_pid = pid;
        Ok(())
    }
    pub fn create_endpoint(&mut self, owner: u64) -> Result<u64, Error> {
        self.new_endpoint(owner, false)
    }
    /// Reviewed kernel construction only (H03-T3b and authenticated PPR pairs): `send`
    /// refuses every capability-bearing message with `Access`, before any
    /// transfer, node or queue change. No syscall reaches it; the property
    /// cannot be set on an existing object and dies with it.
    pub fn create_capless_endpoint(&mut self, owner: u64) -> Result<u64, Error> {
        self.new_endpoint(owner, true)
    }
    fn new_endpoint(&mut self, owner: u64, capless: bool) -> Result<u64, Error> {
        let p = self.process(owner)?;
        // Closed tombstones still occupy object capacity until their last node
        // reference disappears. This prevents stale handles reaching a new object.
        if self
            .endpoints
            .iter()
            .filter(|e| e.live && e.owner == owner)
            .count()
            >= MAX_OWNED_ENDPOINTS
        {
            return Err(Error::Quota);
        }
        let slot = self.slots(p, 1)?[0];
        let node = self.free_nodes(1)?[0];
        let object = self
            .endpoints
            .iter()
            .position(|e| !e.live && !e.retired)
            .ok_or(Error::Quota)?;
        let generation = self.endpoints[object].generation;
        self.endpoints[object] = Endpoint {
            generation,
            live: true,
            open: true,
            owner,
            capless,
            ..Endpoint::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: object as u16,
                generation,
            },
            Id::NONE,
            owner,
            ALL_RIGHTS,
            0,
        );
        Ok(self.attach(p, slot, self.node_id(node)))
    }
    /// Identity of the endpoint object behind a live handle, for manifest
    /// checks such as "process A holds no handle to endpoint X". Read-only; it
    /// grants nothing and reveals only an internal table index to the kernel.
    pub fn endpoint_object(&self, pid: u64, handle: u64) -> Result<usize, Error> {
        let node = self.resolve(pid, handle)?;
        let object = self.nodes[node].object;
        if object.index as usize >= MAX_ENDPOINTS {
            return Err(Error::Type);
        }
        Ok(object.index as usize)
    }
    /// Whether `other` owns the endpoint behind a live handle of `pid`, or holds a handle
    /// to it. Read-only, for the kernel; an error when either of the two is not there.
    pub fn endpoint_reaches(&self, pid: u64, handle: u64, other: u64) -> Result<bool, Error> {
        let object = self.endpoint_object(pid, handle)?;
        let slots = &self.processes[self.process(other)?].slots;
        Ok(self.endpoints[object].owner == other
            || slots.iter().any(|slot| {
                self.nodes
                    .get(slot.node.index as usize)
                    .is_some_and(|node| node.live && node.object.index as usize == object)
            }))
    }
    pub fn check_endpoint(&self, pid: u64, handle: u64, required: u64) -> Result<(), Error> {
        let node = self.resolve(pid, handle)?;
        if self.nodes[node].object.index as usize >= MAX_ENDPOINTS {
            return Err(Error::Type);
        }
        self.require(node, required)?;
        if required & RECV != 0
            && self.endpoints[self.nodes[node].object.index as usize].owner != pid
        {
            return Err(Error::Access);
        }
        Ok(())
    }
    /// Whether `pid` may put a message in the queue. A sender that already has one there, or
    /// that owns the endpoint, leaves a free place for each other process that may send and
    /// has none. So while the rights stay the same no sender can keep the others out, and a
    /// sender that is alone has the whole queue.
    fn place_for(&self, ep: usize, pid: u64) -> bool {
        let endpoint = &self.endpoints[ep];
        let free = QUEUE_CAPACITY - usize::from(endpoint.len);
        // Fewer references than free places: the tables need no search.
        if free == 0 || free > endpoint.nodes as usize {
            return free != 0;
        }
        let waiting = |pid| {
            (0..usize::from(endpoint.len)).any(|position| {
                let at = (usize::from(endpoint.head) + position) % QUEUE_CAPACITY;
                endpoint.queue[at].message.sender_pid == pid
            })
        };
        let may_send = |process: &Process| {
            process.slots.iter().any(|slot| {
                self.nodes
                    .get(slot.node.index as usize)
                    .is_some_and(|node| {
                        node.live
                            && !node.revoked
                            && node.object.index as usize == ep
                            && node.rights & SEND != 0
                    })
            })
        };
        let others = |process: &&Process| {
            process.live
                && process.pid != pid
                && process.pid != endpoint.owner
                && !waiting(process.pid)
                && may_send(process)
        };
        let first = pid != endpoint.owner && !waiting(pid);
        first || free > self.processes.iter().filter(others).count()
    }
    /// Read-only queue condition, not a reservation or a promise that the next
    /// operation succeeds: message validation, transfer quotas and usercopy
    /// still belong to the unchanged send/receive boundaries.
    ///
    /// Contract relied on by the kernel's empty-receive fast path (m4.rs):
    /// for `RECV`, `Ok(false)` means `receive` would return `Again` without
    /// changing any state. A check added to `receive` before its empty-queue
    /// test must be added here too.
    /// (`wait_readiness_tests::empty_receive_readiness_matches_receive_without_state_change`)
    pub fn endpoint_queue_ready(
        &self,
        pid: u64,
        handle: u64,
        interest: u64,
    ) -> Result<bool, Error> {
        if interest != SEND && interest != RECV {
            return Err(Error::Invalid);
        }
        self.check_endpoint(pid, handle, interest)?;
        // This immutable query cannot interleave an engine mutation. Reuse the
        // complete existing authority check rather than introducing a second
        // rights/type/lifetime policy or retaining an unchecked object index.
        let node = self.resolve(pid, handle)?;
        let ep = self.nodes[node].object.index as usize;
        let endpoint = &self.endpoints[ep];
        Ok(if interest == SEND {
            self.place_for(ep, pid)
        } else {
            endpoint.len != 0
        })
    }

    /// A stronger read-only readiness query for an IPC operation without
    /// transferred capabilities. With external serialization, complete
    /// message/usercopy validation and `true`, the matching [`send`](Self::send)
    /// or [`receive`](Self::receive) has no remaining fallible step.
    ///
    /// Contract relied on by the kernel's refused-send fast path (m4.rs): for `SEND` and a valid
    /// message without capabilities, `Ok(false)` means `send` would return `Again` without
    /// changing any state. A check added to `send` before its queue test must be added here too.
    /// (`wait_readiness_tests::refused_send_readiness_matches_send_without_state_change`)
    ///
    /// This is deliberately separate from [`endpoint_queue_ready`]: IPC_WAIT
    /// remains advisory for general messages that may still fail a capability
    /// quota or revocation check.
    pub fn capless_endpoint_ready(
        &self,
        pid: u64,
        handle: u64,
        interest: u64,
    ) -> Result<bool, Error> {
        if interest != SEND && interest != RECV {
            return Err(Error::Invalid);
        }
        self.check_endpoint(pid, handle, interest)?;
        let node = self.resolve(pid, handle)?;
        let ep = self.nodes[node].object.index as usize;
        let endpoint = &self.endpoints[ep];
        Ok(if interest == SEND {
            self.place_for(ep, pid)
        } else {
            endpoint.len != 0 && endpoint.queue[endpoint.head as usize].message.cap_count == 0
        })
    }
    /// Boot-manifest constructor only; no user syscall grants object creation.
    pub fn create_block_device(&mut self, owner: u64, scope: BlockScope) -> Result<u64, Error> {
        self.create_block_device_with_rights(owner, scope, BLOCK_READ_RIGHTS)
    }
    /// Manifest-only authority creation. The legacy constructor remains readonly.
    /// FLUSH explicitly authorizes a device-wide cache effect, not a sector write.
    pub fn create_block_device_with_rights(
        &mut self,
        owner: u64,
        scope: BlockScope,
        rights: u64,
    ) -> Result<u64, Error> {
        let p = self.process(owner)?;
        scope.validate()?;
        if rights & !BLOCK_RIGHTS != 0 {
            return Err(Error::Invalid);
        }
        let slot = self.slots(p, 1)?[0];
        let node = self.free_nodes(1)?[0];
        let object = self
            .blocks
            .iter()
            .position(|b| !b.live && !b.retired)
            .ok_or(Error::Quota)?;
        let generation = self.blocks[object].generation;
        self.blocks[object] = BlockObject {
            generation,
            live: true,
            open: true,
            owner,
            scope,
            ..BlockObject::EMPTY
        };
        self.make_node(
            node,
            Id {
                index: (MAX_ENDPOINTS + object) as u16,
                generation,
            },
            Id::NONE,
            owner,
            rights,
            0,
        );
        Ok(self.attach(p, slot, self.node_id(node)))
    }
    pub fn check_block(
        &self,
        pid: u64,
        handle: u64,
        required: u64,
    ) -> Result<BlockAuthorization, Error> {
        let node = self.resolve(pid, handle)?;
        let object = self.nodes[node].object;
        if !(MAX_ENDPOINTS..LAUNCH_BASE).contains(&(object.index as usize)) {
            return Err(Error::Type);
        }
        self.require(node, required)?;
        Ok(BlockAuthorization {
            object_key: (u64::from(object.generation) << 32) | u64::from(object.index),
            scope: self.blocks[object.index as usize - MAX_ENDPOINTS].scope,
        })
    }
    /// Close is deliberately valid for revoked nodes and closed objects.
    pub fn close(&mut self, pid: u64, handle: u64) -> Result<(), Error> {
        let p = self.process(pid)?;
        let s = self.handle_slot(p, handle)?;
        let id = self.processes[p].slots[s].node;
        self.detach(p, s);
        self.nodes[id.index as usize].refs -= 1;
        self.maintain();
        Ok(())
    }
    pub fn derive(&mut self, pid: u64, handle: u64, rights: u64) -> Result<u64, Error> {
        let n = self.resolve(pid, handle)?;
        self.require(n, DERIVE)?;
        if rights & !KNOWN_RIGHTS != 0 {
            return Err(Error::Invalid);
        }
        self.subset(n, rights, false)?;
        let p = self.process(pid)?;
        let slot = self.slots(p, 1)?[0];
        let child = self.free_nodes(1)?[0];
        let parent = self.nodes[n];
        if parent.depth >= MAX_DEPTH {
            return Err(Error::Quota);
        }
        self.make_node(
            child,
            parent.object,
            self.node_id(n),
            pid,
            rights,
            parent.depth + 1,
        );
        Ok(self.attach(p, slot, self.node_id(child)))
    }
    /// Boot-manifest delegation uses the same authority rules as IPC transfer.
    pub fn bootstrap_delegate(
        &mut self,
        from: u64,
        handle: u64,
        to: u64,
        rights: u64,
    ) -> Result<u64, Error> {
        let n = self.resolve(from, handle)?;
        self.require(n, TRANSFER)?;
        if rights & !KNOWN_RIGHTS != 0 {
            return Err(Error::Invalid);
        }
        self.subset(n, rights, true)?;
        let p = self.process(to)?;
        let slot = self.slots(p, 1)?[0];
        let child = self.free_nodes(1)?[0];
        let parent = self.nodes[n];
        if parent.depth >= MAX_DEPTH {
            return Err(Error::Quota);
        }
        self.make_node(
            child,
            parent.object,
            self.node_id(n),
            from,
            rights,
            parent.depth + 1,
        );
        Ok(self.attach(p, slot, self.node_id(child)))
    }
    pub fn revoke(&mut self, pid: u64, handle: u64) -> Result<(), Error> {
        let n = self.resolve(pid, handle)?;
        self.require(n, REVOKE)?;
        let root = self.node_id(n);
        // Mark first, collect afterwards: ancestry never depends on array order.
        let mut marks = [false; MAX_NODES];
        for (i, mark) in marks.iter_mut().enumerate() {
            *mark = self.nodes[i].live && self.descends_from(i, root);
        }
        for (i, mark) in marks.into_iter().enumerate() {
            if mark {
                self.nodes[i].revoked = true;
            }
        }
        self.maintain();
        Ok(())
    }
    pub fn send(&mut self, pid: u64, endpoint: u64, message: &Message) -> Result<(), Error> {
        self.check_endpoint(pid, endpoint, SEND)?;
        message.validate_send()?;
        let count = message.cap_count as usize;
        // H03-T3b: before any transferred handle is resolved or reserved.
        // `check_endpoint` already resolved `endpoint`, so this cannot fail
        // differently from the later lookup; ordinary endpoints are unchanged.
        if count != 0 {
            let en = self.resolve(pid, endpoint)?;
            if self.endpoints[self.nodes[en].object.index as usize].capless {
                return Err(Error::Access);
            }
        }
        let mut parents = [0; 2];
        for (i, parent) in parents.iter_mut().enumerate().take(count) {
            *parent = self.resolve(pid, message.caps[i].handle)?;
            self.require(*parent, TRANSFER)?;
            if message.caps[i].rights & !KNOWN_RIGHTS != 0 {
                return Err(Error::Invalid);
            }
            self.subset(*parent, message.caps[i].rights, true)?;
        }
        // Every transferred handle/right is validated before any resource
        // failure, including a preceding descriptor's delegation-depth quota.
        if parents[..count]
            .iter()
            .any(|n| self.nodes[*n].depth >= MAX_DEPTH)
        {
            return Err(Error::Quota);
        }
        let en = self.resolve(pid, endpoint)?;
        let ep = self.nodes[en].object.index as usize;
        if !self.place_for(ep, pid) {
            return Err(Error::Again);
        }
        let reserved = self.free_nodes(count)?;
        // No fallible operation follows this point. Resources were only observed,
        // never partially reserved, before this serialized transaction commits.
        let mut q = Queued {
            message: *message,
            caps: [Id::NONE; 2],
        };
        q.message.sender_pid = pid;
        for i in 0..count {
            let parent = self.nodes[parents[i]];
            self.make_node(
                reserved[i],
                parent.object,
                self.node_id(parents[i]),
                pid,
                message.caps[i].rights,
                parent.depth + 1,
            );
            q.caps[i] = self.node_id(reserved[i]);
            q.message.caps[i].handle = 0;
        }
        let e = &mut self.endpoints[ep];
        let tail = (usize::from(e.head) + usize::from(e.len)) % QUEUE_CAPACITY;
        e.queue[tail] = q;
        e.len += 1;
        Ok(())
    }
    /// The kernel must validate the entire output buffer BEFORE calling this.
    /// All receive resources are checked before queue/slot state is changed.
    /// Keep every check before the empty-queue `Again` in step with
    /// `endpoint_queue_ready(RECV)`; the kernel returns `Again` from it alone.
    pub fn receive(&mut self, pid: u64, endpoint: u64) -> Result<Message, Error> {
        self.check_endpoint(pid, endpoint, RECV)?;
        let n = self.resolve(pid, endpoint)?;
        let ep = self.nodes[n].object.index as usize;
        let e = &self.endpoints[ep];
        if e.len == 0 {
            return Err(Error::Again);
        }
        let q = e.queue[e.head as usize];
        let count = q.message.cap_count as usize;
        let p = self.process(pid)?;
        let slots = self.slots(p, count)?;
        for id in q.caps.iter().take(count) {
            if !self.node_live(*id) || self.nodes[id.index as usize].revoked {
                return Err(Error::Revoked);
            }
        }
        let mut result = q.message;
        for (i, slot) in slots.into_iter().enumerate().take(count) {
            result.caps[i].handle = self.attach(p, slot, q.caps[i]);
        }
        // Queue refs become local-slot refs, so counts do not change.
        let e = &mut self.endpoints[ep];
        e.queue[e.head as usize] = Queued::EMPTY;
        e.head = ((usize::from(e.head) + 1) % QUEUE_CAPACITY) as u8;
        e.len -= 1;
        Ok(result)
    }
    pub fn exit(&mut self, pid: u64) -> Result<(), Error> {
        let p = self.process(pid)?;
        // K07 cleanup also runs on the fixed per-process kernel stack. Two
        // byte-per-node tables needlessly consumed 2 KiB there; bitsets keep
        // the identical bounded walk while leaving headroom for the syscall
        // and scheduler frames that led to owner exit.
        let mut roots = [0u64; MAX_NODES.div_ceil(64)];
        for i in 0..MAX_NODES {
            if self.nodes[i].live && self.nodes[i].issuer == pid {
                roots[i / 64] |= 1u64 << (i % 64);
            }
        }
        for slot in &self.processes[p].slots[1..] {
            if self.node_live(slot.node) {
                let index = slot.node.index as usize;
                roots[index / 64] |= 1u64 << (index % 64);
            }
        }
        let mut marks = roots;
        for i in 0..MAX_NODES {
            if !self.nodes[i].live {
                continue;
            }
            let mut ancestor = self.node_id(i);
            for _ in 0..=MAX_DEPTH {
                if !self.node_live(ancestor) {
                    break;
                }
                let index = ancestor.index as usize;
                if roots[index / 64] >> (index % 64) & 1 != 0 {
                    marks[i / 64] |= 1u64 << (i % 64);
                    break;
                }
                ancestor = self.nodes[ancestor.index as usize].parent;
            }
        }
        for i in 0..MAX_NODES {
            if marks[i / 64] >> (i % 64) & 1 != 0 {
                self.nodes[i].revoked = true;
            }
        }
        for s in 1..MAX_SLOTS {
            let id = self.processes[p].slots[s].node;
            if id != Id::NONE {
                self.detach(p, s);
                self.nodes[id.index as usize].refs -= 1;
            }
        }
        // A03 retirement step 3: the last bound process completes a retiring
        // session only after its own authority was revoked above.
        let binding = core::mem::replace(&mut self.processes[p].session, Id::NONE);
        if binding != Id::NONE {
            let i = binding.index as usize;
            self.sessions[i].members -= 1;
            if self.sessions[i].state == SESSION_RETIRING && self.sessions[i].members == 0 {
                self.finish_session(i);
            }
        }
        // A03 rev 4 (K5): an ended `SESSION_ISSUE` holder's sessions retire
        // before any reaping; the kernel ends their processes through
        // `session_orphans`, as it ends the holder's spawned children.
        for i in 0..MAX_SESSION_OBJECTS {
            if self.sessions[i].issuer == pid
                && matches!(self.sessions[i].state, SESSION_ACTIVE | SESSION_LOCKED)
            {
                self.begin_retirement(i);
            }
        }
        self.processes[p].live = false;
        for e in &mut self.endpoints {
            if e.live && e.owner == pid {
                e.open = false;
            }
        }
        for b in &mut self.blocks {
            if b.live && b.owner == pid {
                b.open = false;
            }
        }
        for l in &mut self.launches {
            if l.live && l.owner == pid {
                l.open = false;
            }
        }
        for c in &mut self.children {
            if c.live && c.owner == pid {
                c.open = false;
            }
        }
        for e in self
            .entropy
            .iter_mut()
            .chain(self.network.iter_mut())
            .chain(self.display.iter_mut())
            .chain(self.input.iter_mut())
            .chain(self.power.iter_mut())
            .chain(self.artifact_map.iter_mut())
            .chain(self.artifact_verify.iter_mut())
            .chain(self.anchors.iter_mut())
            .chain(self.session_issue.iter_mut())
            .chain(self.session_observe.iter_mut())
            .chain(self.artifact_fill.iter_mut())
            .chain(self.audio.iter_mut())
            .chain(self.assist_read.iter_mut())
            .chain(self.assist_act.iter_mut())
        {
            if e.live && e.owner == pid {
                e.open = false;
            }
        }
        self.maintain();
        Ok(())
    }
    fn process(&self, pid: u64) -> Result<usize, Error> {
        self.processes
            .iter()
            .position(|p| p.live && p.pid == pid)
            .ok_or(Error::BadHandle)
    }
    fn handle_slot(&self, p: usize, h: u64) -> Result<usize, Error> {
        let s = (h & 0xffff_ffff) as usize;
        let g = (h >> 32) as u32;
        if s == 0 || s >= MAX_SLOTS {
            return Err(Error::BadHandle);
        }
        let slot = self.processes[p].slots[s];
        if slot.retired || slot.generation != g || !self.node_live(slot.node) {
            return Err(Error::BadHandle);
        }
        Ok(s)
    }
    fn resolve(&self, pid: u64, h: u64) -> Result<usize, Error> {
        let p = self.process(pid)?;
        let s = self.handle_slot(p, h)?;
        let n = self.processes[p].slots[s].node.index as usize;
        if self.nodes[n].revoked {
            return Err(Error::Revoked);
        }
        let o = self.nodes[n].object;
        if !self.object_live(o) || !self.object_open(o) {
            return Err(Error::Closed);
        }
        Ok(n)
    }
    fn require(&self, n: usize, rights: u64) -> Result<(), Error> {
        if rights & !self.allowed_rights(self.nodes[n].object) != 0 {
            return Err(Error::Invalid);
        }
        if rights & !self.nodes[n].rights != 0 {
            return Err(Error::Access);
        }
        Ok(())
    }
    fn subset(&self, n: usize, rights: u64, transfer: bool) -> Result<(), Error> {
        self.require(n, rights)?;
        if transfer && rights & RECV != 0 {
            return Err(Error::Access);
        }
        Ok(())
    }
    fn slots(&self, p: usize, count: usize) -> Result<[usize; 2], Error> {
        let mut result = [0; 2];
        let mut found = 0;
        for (s, slot) in self.processes[p].slots.iter().enumerate().skip(1) {
            if found == count {
                break;
            }
            if !slot.retired && slot.node == Id::NONE {
                result[found] = s;
                found += 1;
            }
        }
        if found == count {
            Ok(result)
        } else {
            Err(Error::Quota)
        }
    }
    fn free_nodes(&self, count: usize) -> Result<[usize; 2], Error> {
        let mut result = [0; 2];
        let mut found = 0;
        for (i, node) in self.nodes.iter().enumerate() {
            if found == count {
                break;
            }
            if !node.live && !node.retired {
                result[found] = i;
                found += 1;
            }
        }
        if found == count {
            Ok(result)
        } else {
            Err(Error::Quota)
        }
    }
    fn node_id(&self, n: usize) -> Id {
        Id {
            index: n as u16,
            generation: self.nodes[n].generation,
        }
    }
    fn node_live(&self, id: Id) -> bool {
        (id.index as usize) < MAX_NODES
            && self.nodes[id.index as usize].live
            && self.nodes[id.index as usize].generation == id.generation
    }
    fn object_live(&self, id: Id) -> bool {
        let i = id.index as usize;
        if i < MAX_ENDPOINTS {
            self.endpoints[i].live && self.endpoints[i].generation == id.generation
        } else if i < LAUNCH_BASE {
            let b = self.blocks[i - MAX_ENDPOINTS];
            b.live && b.generation == id.generation
        } else if i < PROCESS_BASE {
            let l = self.launches[i - LAUNCH_BASE];
            l.live && l.generation == id.generation
        } else if i < ENTROPY_BASE {
            let c = self.children[i - PROCESS_BASE];
            c.live && c.generation == id.generation
        } else if i < NETWORK_BASE {
            let e = self.entropy[i - ENTROPY_BASE];
            e.live && e.generation == id.generation
        } else if i < DISPLAY_BASE {
            let n = self.network[i - NETWORK_BASE];
            n.live && n.generation == id.generation
        } else if i < INPUT_BASE {
            let n = self.display[i - DISPLAY_BASE];
            n.live && n.generation == id.generation
        } else if i < POWER_BASE {
            let n = self.input[i - INPUT_BASE];
            n.live && n.generation == id.generation
        } else if i < ARTIFACT_MAP_BASE {
            let n = self.power[i - POWER_BASE];
            n.live && n.generation == id.generation
        } else if i < ARTIFACT_VERIFY_BASE {
            let n = self.artifact_map[i - ARTIFACT_MAP_BASE];
            n.live && n.generation == id.generation
        } else if i < ANCHOR_BASE {
            let n = self.artifact_verify[i - ARTIFACT_VERIFY_BASE];
            n.live && n.generation == id.generation
        } else if i < SESSION_ISSUE_BASE {
            let n = self.anchors[i - ANCHOR_BASE];
            n.live && n.generation == id.generation
        } else if i < SESSION_OBSERVE_BASE {
            let n = self.session_issue[i - SESSION_ISSUE_BASE];
            n.live && n.generation == id.generation
        } else if i < ARTIFACT_FILL_BASE {
            let n = self.session_observe[i - SESSION_OBSERVE_BASE];
            n.live && n.generation == id.generation
        } else if i < AUDIO_BASE {
            let n = self.artifact_fill[i - ARTIFACT_FILL_BASE];
            n.live && n.generation == id.generation
        } else if i < ASSIST_READ_BASE {
            let n = self.audio[i - AUDIO_BASE];
            n.live && n.generation == id.generation
        } else if i < ASSIST_ACT_BASE {
            let n = self.assist_read[i - ASSIST_READ_BASE];
            n.live && n.generation == id.generation
        } else if i < OBJECT_COUNT {
            let n = self.assist_act[i - ASSIST_ACT_BASE];
            n.live && n.generation == id.generation
        } else {
            false
        }
    }
    fn object_open(&self, id: Id) -> bool {
        let i = id.index as usize;
        if i < MAX_ENDPOINTS {
            self.endpoints[i].open
        } else if i < LAUNCH_BASE {
            self.blocks[i - MAX_ENDPOINTS].open
        } else if i < PROCESS_BASE {
            self.launches[i - LAUNCH_BASE].open
        } else if i < ENTROPY_BASE {
            self.children[i - PROCESS_BASE].open
        } else if i < NETWORK_BASE {
            self.entropy[i - ENTROPY_BASE].open
        } else if i < DISPLAY_BASE {
            self.network[i - NETWORK_BASE].open
        } else if i < INPUT_BASE {
            self.display[i - DISPLAY_BASE].open
        } else if i < POWER_BASE {
            self.input[i - INPUT_BASE].open
        } else if i < ARTIFACT_MAP_BASE {
            self.power[i - POWER_BASE].open
        } else if i < ARTIFACT_VERIFY_BASE {
            self.artifact_map[i - ARTIFACT_MAP_BASE].open
        } else if i < ANCHOR_BASE {
            self.artifact_verify[i - ARTIFACT_VERIFY_BASE].open
        } else if i < SESSION_ISSUE_BASE {
            self.anchors[i - ANCHOR_BASE].open
        } else if i < SESSION_OBSERVE_BASE {
            self.session_issue[i - SESSION_ISSUE_BASE].open
        } else if i < ARTIFACT_FILL_BASE {
            self.session_observe[i - SESSION_OBSERVE_BASE].open
        } else if i < AUDIO_BASE {
            self.artifact_fill[i - ARTIFACT_FILL_BASE].open
        } else if i < ASSIST_READ_BASE {
            self.audio[i - AUDIO_BASE].open
        } else if i < ASSIST_ACT_BASE {
            self.assist_read[i - ASSIST_READ_BASE].open
        } else {
            self.assist_act[i - ASSIST_ACT_BASE].open
        }
    }
    fn allowed_rights(&self, id: Id) -> u64 {
        let i = id.index as usize;
        if i < MAX_ENDPOINTS {
            ALL_RIGHTS
        } else if i < LAUNCH_BASE {
            BLOCK_RIGHTS
        } else if i < PROCESS_BASE {
            LAUNCH_RIGHTS
        } else if i < ENTROPY_BASE {
            PROCESS_RIGHTS
        } else if i < NETWORK_BASE {
            ENTROPY_RIGHTS
        } else if i < DISPLAY_BASE {
            NETWORK_RIGHTS
        } else if i < INPUT_BASE {
            DISPLAY_RIGHTS
        } else if i < POWER_BASE {
            INPUT_RIGHTS
        } else if i < ARTIFACT_MAP_BASE {
            POWER_RIGHTS
        } else if i < ARTIFACT_VERIFY_BASE {
            ARTIFACT_MAP_RIGHTS
        } else if i < ANCHOR_BASE {
            ARTIFACT_VERIFY_RIGHTS
        } else if i < SESSION_ISSUE_BASE {
            ANCHOR
        } else if i < SESSION_OBSERVE_BASE {
            SESSION_ISSUE
        } else if i < ARTIFACT_FILL_BASE {
            SESSION_OBSERVE
        } else if i < AUDIO_BASE {
            ARTIFACT_FILL_RIGHTS
        } else if i < ASSIST_READ_BASE {
            AUDIO_RIGHTS
        } else if i < ASSIST_ACT_BASE {
            ASSIST_READ
        } else {
            ASSIST_ACT
        }
    }
    fn object_refs(&mut self, id: Id) -> &mut u32 {
        let i = id.index as usize;
        if i < MAX_ENDPOINTS {
            &mut self.endpoints[i].nodes
        } else if i < LAUNCH_BASE {
            &mut self.blocks[i - MAX_ENDPOINTS].nodes
        } else if i < PROCESS_BASE {
            &mut self.launches[i - LAUNCH_BASE].nodes
        } else if i < ENTROPY_BASE {
            &mut self.children[i - PROCESS_BASE].nodes
        } else if i < NETWORK_BASE {
            &mut self.entropy[i - ENTROPY_BASE].nodes
        } else if i < DISPLAY_BASE {
            &mut self.network[i - NETWORK_BASE].nodes
        } else if i < INPUT_BASE {
            &mut self.display[i - DISPLAY_BASE].nodes
        } else if i < POWER_BASE {
            &mut self.input[i - INPUT_BASE].nodes
        } else if i < ARTIFACT_MAP_BASE {
            &mut self.power[i - POWER_BASE].nodes
        } else if i < ARTIFACT_VERIFY_BASE {
            &mut self.artifact_map[i - ARTIFACT_MAP_BASE].nodes
        } else if i < ANCHOR_BASE {
            &mut self.artifact_verify[i - ARTIFACT_VERIFY_BASE].nodes
        } else if i < SESSION_ISSUE_BASE {
            &mut self.anchors[i - ANCHOR_BASE].nodes
        } else if i < SESSION_OBSERVE_BASE {
            &mut self.session_issue[i - SESSION_ISSUE_BASE].nodes
        } else if i < ARTIFACT_FILL_BASE {
            &mut self.session_observe[i - SESSION_OBSERVE_BASE].nodes
        } else if i < AUDIO_BASE {
            &mut self.artifact_fill[i - ARTIFACT_FILL_BASE].nodes
        } else if i < ASSIST_READ_BASE {
            &mut self.audio[i - AUDIO_BASE].nodes
        } else if i < ASSIST_ACT_BASE {
            &mut self.assist_read[i - ASSIST_READ_BASE].nodes
        } else {
            &mut self.assist_act[i - ASSIST_ACT_BASE].nodes
        }
    }
    fn attach(&mut self, p: usize, s: usize, node: Id) -> u64 {
        self.processes[p].slots[s].node = node;
        (u64::from(self.processes[p].slots[s].generation) << 32) | s as u64
    }
    fn detach(&mut self, p: usize, s: usize) {
        let slot = &mut self.processes[p].slots[s];
        slot.node = Id::NONE;
        if let Some(g) = slot.generation.checked_add(1) {
            slot.generation = g;
        } else {
            slot.retired = true;
        }
    }
    fn make_node(&mut self, i: usize, object: Id, parent: Id, issuer: u64, rights: u64, depth: u8) {
        let generation = self.nodes[i].generation;
        self.nodes[i] = Node {
            generation,
            live: true,
            retired: false,
            revoked: false,
            object,
            parent,
            issuer,
            rights,
            refs: 1,
            depth,
        };
        *self.object_refs(object) += 1;
        if parent != Id::NONE {
            self.nodes[parent.index as usize].refs += 1;
        }
    }
    fn descends_from(&self, n: usize, root: Id) -> bool {
        let mut parent = self.nodes[n].parent;
        for _ in 0..MAX_DEPTH {
            if parent == root {
                return true;
            }
            if !self.node_live(parent) {
                return false;
            }
            parent = self.nodes[parent.index as usize].parent;
        }
        false
    }
    fn remove_queued(&mut self, ep: usize, pos: usize) {
        let e = &mut self.endpoints[ep];
        let at = (usize::from(e.head) + pos) % QUEUE_CAPACITY;
        let q = e.queue[at];
        for i in 0..q.message.cap_count as usize {
            self.nodes[q.caps[i].index as usize].refs -= 1;
        }
        for j in pos..usize::from(e.len) - 1 {
            let a = (usize::from(e.head) + j) % QUEUE_CAPACITY;
            let b = (a + 1) % QUEUE_CAPACITY;
            e.queue[a] = e.queue[b];
        }
        let tail = (usize::from(e.head) + usize::from(e.len) - 1) % QUEUE_CAPACITY;
        e.queue[tail] = Queued::EMPTY;
        e.len -= 1;
    }
    fn maintain(&mut self) {
        // At most 96 endpoints, 4096 local slots and 1536 queue positions. All
        // authority is revoked first; no user-visible partial transaction exists.
        for ep in 0..MAX_ENDPOINTS {
            if !self.endpoints[ep].live {
                continue;
            }
            if self.endpoints[ep].open {
                let id = Id {
                    index: ep as u16,
                    generation: self.endpoints[ep].generation,
                };
                let receiver = self
                    .processes
                    .iter()
                    .filter(|p| p.live && p.pid == self.endpoints[ep].owner)
                    .any(|p| {
                        p.slots[1..].iter().any(|s| {
                            self.node_live(s.node) && {
                                let n = self.nodes[s.node.index as usize];
                                !n.revoked && n.object == id && n.rights & RECV != 0
                            }
                        })
                    });
                if !receiver {
                    self.endpoints[ep].open = false;
                }
            }
            let mut pos = 0;
            while pos < self.endpoints[ep].len as usize {
                let e = &self.endpoints[ep];
                let q = e.queue[(usize::from(e.head) + pos) % QUEUE_CAPACITY];
                let cancel = !e.open
                    || q.caps[..q.message.cap_count as usize]
                        .iter()
                        .any(|id| !self.node_live(*id) || self.nodes[id.index as usize].revoked);
                if cancel {
                    self.remove_queued(ep, pos);
                } else {
                    pos += 1;
                }
            }
        }
        // One array scan, with at most eight ancestor steps per reclaimed leaf.
        // Every node can be reclaimed only once, regardless of array ordering.
        for first in 0..MAX_NODES {
            let mut i = first;
            for _ in 0..=MAX_DEPTH {
                let n = self.nodes[i];
                if !n.live || n.refs != 0 {
                    break;
                }
                if n.parent != Id::NONE {
                    self.nodes[n.parent.index as usize].refs -= 1;
                }
                *self.object_refs(n.object) -= 1;
                let (generation, retired) = advance(n.generation);
                self.nodes[i] = Node {
                    generation,
                    retired,
                    ..Node::EMPTY
                };
                if n.parent == Id::NONE {
                    break;
                }
                i = n.parent.index as usize;
            }
        }
        for e in &mut self.endpoints {
            if e.live && !e.open && e.nodes == 0 {
                let (generation, retired) = advance(e.generation);
                *e = Endpoint {
                    generation,
                    retired,
                    ..Endpoint::EMPTY
                };
            }
        }
        // Block objects have no receiver/queue. Their last node, not a RECV
        // handle, controls reclamation; owner exit closes surviving tombstones.
        for b in &mut self.blocks {
            if b.live && b.nodes == 0 {
                let (generation, retired) = advance(b.generation);
                *b = BlockObject {
                    generation,
                    retired,
                    ..BlockObject::EMPTY
                };
            }
        }
        for l in &mut self.launches {
            if l.live && l.nodes == 0 {
                let (generation, retired) = advance(l.generation);
                *l = LaunchObject {
                    generation,
                    retired,
                    ..LaunchObject::EMPTY
                };
            }
        }
        // A running child keeps its object alive even without handles: the
        // kernel still needs the spawner link to end orphans (K05 invariant 5).
        for c in &mut self.children {
            if c.live && c.nodes == 0 && c.state != PROCESS_RUNNING {
                let (generation, retired) = advance(c.generation);
                *c = ProcessObject {
                    generation,
                    retired,
                    ..ProcessObject::EMPTY
                };
            }
        }
        for e in self
            .entropy
            .iter_mut()
            .chain(self.network.iter_mut())
            .chain(self.display.iter_mut())
            .chain(self.input.iter_mut())
            .chain(self.power.iter_mut())
            .chain(self.artifact_map.iter_mut())
            .chain(self.artifact_verify.iter_mut())
            .chain(self.anchors.iter_mut())
            .chain(self.session_issue.iter_mut())
            .chain(self.session_observe.iter_mut())
            .chain(self.artifact_fill.iter_mut())
            .chain(self.audio.iter_mut())
            .chain(self.assist_read.iter_mut())
            .chain(self.assist_act.iter_mut())
        {
            if e.live && e.nodes == 0 {
                let (generation, retired) = advance(e.generation);
                *e = EntropyObject {
                    generation,
                    retired,
                    ..EntropyObject::EMPTY
                };
            }
        }
    }
    pub fn stats(&self) -> Stats {
        let mut s = Stats {
            processes: 0,
            threads: 0,
            available_processes: self.processes.iter().filter(|p| !p.live).count(),
            handles: 0,
            available_handle_slots: 0,
            nodes: 0,
            available_nodes: 0,
            endpoints: 0,
            available_endpoints: 0,
            open_endpoints: 0,
            queued_messages: 0,
            available_endpoint_queue_slots: 0,
            revoked_nodes: 0,
            retired_slots: 0,
            retired_nodes: 0,
            retired_endpoints: 0,
            block_objects: 0,
            available_block_objects: 0,
            retired_block_objects: 0,
            launch_objects: 0,
            available_launch_objects: 0,
            retired_launch_objects: 0,
            process_objects: 0,
            available_process_objects: 0,
            retired_process_objects: 0,
            entropy_objects: 0,
            available_entropy_objects: 0,
            retired_entropy_objects: 0,
            network_objects: 0,
            available_network_objects: 0,
            retired_network_objects: 0,
            display_objects: 0,
            available_display_objects: 0,
            retired_display_objects: 0,
            input_objects: 0,
            available_input_objects: 0,
            retired_input_objects: 0,
            power_objects: 0,
            retired_power_objects: 0,
            artifact_map_objects: 0,
            retired_artifact_map_objects: 0,
            artifact_verify_objects: 0,
            retired_artifact_verify_objects: 0,
            artifact_fill_objects: 0,
            retired_artifact_fill_objects: 0,
            audio_objects: 0,
            retired_audio_objects: 0,
            assist_read_objects: 0,
            retired_assist_read_objects: 0,
            assist_act_objects: 0,
            retired_assist_act_objects: 0,
            anchor_objects: 0,
            retired_anchor_objects: 0,
            state_digest: self.state_digest(),
        };
        for p in &self.processes {
            s.processes += usize::from(p.live);
            s.threads += usize::from(p.live);
            for x in &p.slots[1..] {
                s.handles += usize::from(x.node != Id::NONE);
                s.retired_slots += usize::from(x.retired);
                s.available_handle_slots += usize::from(p.live && !x.retired && x.node == Id::NONE);
            }
        }
        for n in &self.nodes {
            s.nodes += usize::from(n.live);
            s.revoked_nodes += usize::from(n.live && n.revoked);
            s.retired_nodes += usize::from(n.retired);
            s.available_nodes += usize::from(!n.live && !n.retired);
        }
        for e in &self.endpoints {
            s.endpoints += usize::from(e.live);
            s.open_endpoints += usize::from(e.live && e.open);
            s.queued_messages += usize::from(e.len);
            s.retired_endpoints += usize::from(e.retired);
            s.available_endpoints += usize::from(!e.live && !e.retired);
            if e.live && e.open {
                s.available_endpoint_queue_slots +=
                    QUEUE_CAPACITY.saturating_sub(usize::from(e.len));
            }
        }
        for b in &self.blocks {
            s.block_objects += usize::from(b.live);
            s.retired_block_objects += usize::from(b.retired);
            s.available_block_objects += usize::from(!b.live && !b.retired);
        }
        for l in &self.launches {
            s.launch_objects += usize::from(l.live);
            s.retired_launch_objects += usize::from(l.retired);
            s.available_launch_objects += usize::from(!l.live && !l.retired);
        }
        for c in &self.children {
            s.process_objects += usize::from(c.live);
            s.retired_process_objects += usize::from(c.retired);
            s.available_process_objects += usize::from(!c.live && !c.retired);
        }
        for e in &self.entropy {
            s.entropy_objects += usize::from(e.live);
            s.retired_entropy_objects += usize::from(e.retired);
            s.available_entropy_objects += usize::from(!e.live && !e.retired);
        }
        for n in &self.network {
            s.network_objects += usize::from(n.live);
            s.retired_network_objects += usize::from(n.retired);
            s.available_network_objects += usize::from(!n.live && !n.retired);
        }
        for e in &self.display {
            s.display_objects += usize::from(e.live);
            s.retired_display_objects += usize::from(e.retired);
            s.available_display_objects += usize::from(!e.live && !e.retired);
        }
        for e in &self.input {
            s.input_objects += usize::from(e.live);
            s.retired_input_objects += usize::from(e.retired);
            s.available_input_objects += usize::from(!e.live && !e.retired);
        }
        for e in &self.power {
            s.power_objects += usize::from(e.live);
            s.retired_power_objects += usize::from(e.retired);
        }
        for e in &self.artifact_map {
            s.artifact_map_objects += usize::from(e.live);
            s.retired_artifact_map_objects += usize::from(e.retired);
        }
        for e in &self.artifact_verify {
            s.artifact_verify_objects += usize::from(e.live);
            s.retired_artifact_verify_objects += usize::from(e.retired);
        }
        for e in &self.artifact_fill {
            s.artifact_fill_objects += usize::from(e.live);
            s.retired_artifact_fill_objects += usize::from(e.retired);
        }
        for e in &self.audio {
            s.audio_objects += usize::from(e.live);
            s.retired_audio_objects += usize::from(e.retired);
        }
        for e in &self.assist_read {
            s.assist_read_objects += usize::from(e.live);
            s.retired_assist_read_objects += usize::from(e.retired);
        }
        for e in &self.assist_act {
            s.assist_act_objects += usize::from(e.live);
            s.retired_assist_act_objects += usize::from(e.retired);
        }
        for e in &self.anchors {
            s.anchor_objects += usize::from(e.live);
            s.retired_anchor_objects += usize::from(e.retired);
        }
        s
    }

    /// B01-LOCK precondition (ADR-KEYRING-LOCK-20261126): messages `pid` sent
    /// that are still queued in any live endpoint, wherever the SEND came from
    /// (manifest grant or transferred capability). Read-only.
    pub fn queued_from(&self, pid: u64) -> usize {
        self.endpoints
            .iter()
            .filter(|endpoint| endpoint.live)
            .flat_map(|endpoint| {
                (0..usize::from(endpoint.len)).map(move |i| {
                    &endpoint.queue[(usize::from(endpoint.head) + i) % QUEUE_CAPACITY]
                })
            })
            .filter(|queued| queued.message.sender_pid == pid)
            .count()
    }

    /// B01-LOCK (KL4): drop every queued message `pid` sent and overwrite its
    /// place in the queue, so that a receiver that never reads neither keeps
    /// the payload in the kernel nor holds a LOCK off. Messages of other
    /// senders stay, in their order.
    pub fn discard_queued_from(&mut self, pid: u64) {
        for ep in 0..MAX_ENDPOINTS {
            let mut pos = 0;
            while self.endpoints[ep].live && pos < usize::from(self.endpoints[ep].len) {
                let e = &self.endpoints[ep];
                let at = (usize::from(e.head) + pos) % QUEUE_CAPACITY;
                if e.queue[at].message.sender_pid == pid {
                    self.remove_queued(ep, pos);
                } else {
                    pos += 1;
                }
            }
        }
        // Reclaims the capabilities that travelled in those messages.
        self.maintain();
    }

    /// Return a non-mutating per-process usage snapshot for resources owned by
    /// or held in that process. Queued IPC is charged to its receiving
    /// endpoint owner; capability nodes are attributed to their issuer.
    pub fn process_usage(&self, pid: u64) -> Result<ProcessUsage, Error> {
        let process_index = self.process(pid)?;
        let process = &self.processes[process_index];
        let mut usage = ProcessUsage {
            pid,
            handles: process.slots[1..]
                .iter()
                .filter(|slot| slot.node != Id::NONE)
                .count(),
            authority_nodes_issued: self
                .nodes
                .iter()
                .filter(|node| node.live && node.issuer == pid)
                .count(),
            revoked_nodes_issued: self
                .nodes
                .iter()
                .filter(|node| node.live && node.revoked && node.issuer == pid)
                .count(),
            available_handle_slots: process.slots[1..]
                .iter()
                .filter(|slot| !slot.retired && slot.node == Id::NONE)
                .count(),
            ..ProcessUsage::default()
        };
        for endpoint in self
            .endpoints
            .iter()
            .filter(|endpoint| endpoint.live && endpoint.owner == pid)
        {
            usage.endpoints += 1;
            usage.queued_messages += usize::from(endpoint.len);
        }
        usage.block_objects = self
            .blocks
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.launch_objects = self
            .launches
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.child_process_objects = self
            .children
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.entropy_objects = self
            .entropy
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.network_objects = self
            .network
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.display_objects = self
            .display
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.input_objects = self
            .input
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.power_objects = self
            .power
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.artifact_map_objects = self
            .artifact_map
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.artifact_verify_objects = self
            .artifact_verify
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.artifact_fill_objects = self
            .artifact_fill
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.audio_objects = self
            .audio
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.assist_read_objects = self
            .assist_read
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.assist_act_objects = self
            .assist_act
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.anchor_objects = self
            .anchors
            .iter()
            .filter(|object| object.live && object.owner == pid)
            .count();
        usage.remaining_owned_endpoint_quota = MAX_OWNED_ENDPOINTS.saturating_sub(usage.endpoints);
        Ok(usage)
    }

    /// Diagnostic fingerprint only, not cryptography or proof against collisions.
    /// The complete original word stream is retained; no cache/live filtering.
    pub fn state_digest(&self) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        fn add(h: &mut u64, v: u64) {
            // Fixed typed word boundaries: this is a fast diagnostic mixer,
            // never an authentication/integrity primitive or a crypto hash.
            *h = (*h ^ v).wrapping_mul(0x100000001b3);
        }
        fn id(h: &mut u64, x: Id) {
            add(h, u64::from(x.index));
            add(h, u64::from(x.generation));
        }
        add(&mut h, self.last_pid);
        for p in &self.processes {
            add(&mut h, p.pid);
            add(&mut h, u64::from(p.live));
            for s in &p.slots {
                add(&mut h, u64::from(s.generation));
                add(&mut h, u64::from(s.retired));
                id(&mut h, s.node);
            }
        }
        for n in &self.nodes {
            for x in [
                u64::from(n.generation),
                u64::from(n.live),
                u64::from(n.retired),
                u64::from(n.revoked),
                n.issuer,
                n.rights,
                u64::from(n.refs),
                u64::from(n.depth),
            ] {
                add(&mut h, x);
            }
            id(&mut h, n.object);
            id(&mut h, n.parent);
        }
        for e in &self.endpoints {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                // H03-T3b: `capless` folds into the `open` word, so every digest of
                // an engine without a capless endpoint keeps its value.
                u64::from(e.open) | u64::from(e.capless) << 1,
                e.owner,
                u64::from(e.nodes),
                u64::from(e.head),
                u64::from(e.len),
            ] {
                add(&mut h, x);
            }
            for q in &e.queue {
                for word in q.message.encode().as_chunks::<8>().0 {
                    add(&mut h, u64::from_le_bytes(*word));
                }
                for x in q.caps {
                    id(&mut h, x);
                }
            }
        }
        for b in &self.blocks {
            for x in [
                u64::from(b.generation),
                u64::from(b.live),
                u64::from(b.retired),
                u64::from(b.open),
                b.owner,
                u64::from(b.nodes),
                u64::from(b.scope.device),
                b.scope.first_sector,
                b.scope.sector_count,
            ] {
                add(&mut h, x);
            }
        }
        for l in &self.launches {
            for x in [
                u64::from(l.generation),
                u64::from(l.live),
                u64::from(l.retired),
                u64::from(l.open),
                l.owner,
                u64::from(l.nodes),
                u64::from(l.image),
            ] {
                add(&mut h, x);
            }
        }
        for c in &self.children {
            for x in [
                u64::from(c.generation),
                u64::from(c.live),
                u64::from(c.retired),
                u64::from(c.open),
                c.owner,
                u64::from(c.nodes),
                c.child,
                u64::from(c.state),
                c.code,
            ] {
                add(&mut h, x);
            }
        }
        for e in self
            .entropy
            .iter()
            .chain(self.network.iter())
            .chain(self.display.iter())
            .chain(self.input.iter())
            .chain(self.power.iter())
            .chain(self.artifact_map.iter())
            .chain(self.artifact_verify.iter())
            .chain(self.anchors.iter())
            .chain(self.session_issue.iter())
            .chain(self.session_observe.iter())
            .chain(self.artifact_fill.iter())
            .chain(self.audio.iter())
            .chain(self.assist_read.iter())
            .chain(self.assist_act.iter())
        {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                u64::from(e.open),
                e.owner,
                u64::from(e.nodes),
            ] {
                add(&mut h, x);
            }
        }
        for p in &self.processes {
            id(&mut h, p.session);
        }
        for s in &self.sessions {
            for x in [
                u64::from(s.generation),
                u64::from(s.retired),
                u64::from(s.state),
                s.user,
                s.issuer,
                u64::from(s.unlock_epoch),
                u64::from(s.switch_epoch),
                u64::from(s.members),
            ] {
                add(&mut h, x);
            }
        }
        h
    }
    /// Exact zero-run comparison retained only for tests/native diagnostics.
    /// This is not the production digest: it measured slower on QEMU/TCG.
    #[cfg(any(test, feature = "diagnostic-bench"))]
    #[inline(never)]
    pub fn diagnostic_zero_digest(&self) -> u64 {
        let mut h = DiagnosticHasher::new(0xcbf29ce484222325);
        fn add(h: &mut DiagnosticHasher, v: u64) {
            // Fixed typed word boundaries: this is a fast diagnostic mixer,
            // never an authentication/integrity primitive or a crypto hash.
            h.word(v);
        }
        fn id(h: &mut DiagnosticHasher, x: Id) {
            add(h, u64::from(x.index));
            add(h, u64::from(x.generation));
        }
        add(&mut h, self.last_pid);
        for p in &self.processes {
            add(&mut h, p.pid);
            add(&mut h, u64::from(p.live));
            for s in &p.slots {
                add(&mut h, u64::from(s.generation));
                add(&mut h, u64::from(s.retired));
                id(&mut h, s.node);
            }
        }
        for n in &self.nodes {
            for x in [
                u64::from(n.generation),
                u64::from(n.live),
                u64::from(n.retired),
                u64::from(n.revoked),
                n.issuer,
                n.rights,
                u64::from(n.refs),
                u64::from(n.depth),
            ] {
                add(&mut h, x);
            }
            id(&mut h, n.object);
            id(&mut h, n.parent);
        }
        for e in &self.endpoints {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                u64::from(e.open) | u64::from(e.capless) << 1,
                e.owner,
                u64::from(e.nodes),
                u64::from(e.head),
                u64::from(e.len),
            ] {
                add(&mut h, x);
            }
            for q in &e.queue {
                digest_message(&mut h, &q.message);
                for x in q.caps {
                    id(&mut h, x);
                }
            }
        }
        for b in &self.blocks {
            for x in [
                u64::from(b.generation),
                u64::from(b.live),
                u64::from(b.retired),
                u64::from(b.open),
                b.owner,
                u64::from(b.nodes),
                u64::from(b.scope.device),
                b.scope.first_sector,
                b.scope.sector_count,
            ] {
                add(&mut h, x);
            }
        }
        for l in &self.launches {
            for x in [
                u64::from(l.generation),
                u64::from(l.live),
                u64::from(l.retired),
                u64::from(l.open),
                l.owner,
                u64::from(l.nodes),
                u64::from(l.image),
            ] {
                add(&mut h, x);
            }
        }
        for c in &self.children {
            for x in [
                u64::from(c.generation),
                u64::from(c.live),
                u64::from(c.retired),
                u64::from(c.open),
                c.owner,
                u64::from(c.nodes),
                c.child,
                u64::from(c.state),
                c.code,
            ] {
                add(&mut h, x);
            }
        }
        for e in self
            .entropy
            .iter()
            .chain(self.network.iter())
            .chain(self.display.iter())
            .chain(self.input.iter())
            .chain(self.power.iter())
            .chain(self.artifact_map.iter())
            .chain(self.artifact_verify.iter())
            .chain(self.anchors.iter())
            .chain(self.session_issue.iter())
            .chain(self.session_observe.iter())
            .chain(self.artifact_fill.iter())
            .chain(self.audio.iter())
            .chain(self.assist_read.iter())
            .chain(self.assist_act.iter())
        {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                u64::from(e.open),
                e.owner,
                u64::from(e.nodes),
            ] {
                add(&mut h, x);
            }
        }
        for p in &self.processes {
            id(&mut h, p.session);
        }
        for s in &self.sessions {
            for x in [
                u64::from(s.generation),
                u64::from(s.retired),
                u64::from(s.state),
                s.user,
                s.issuer,
                u64::from(s.unlock_epoch),
                u64::from(s.switch_epoch),
                u64::from(s.members),
            ] {
                add(&mut h, x);
            }
        }
        h.finish()
    }
    /// Golden pre-optimization fingerprint for the opt-in native experiment.
    /// This observes the same complete state and never mutates authority.
    #[cfg(feature = "diagnostic-bench")]
    #[inline(never)]
    pub fn diagnostic_reference_digest(&self) -> u64 {
        self.state_digest_reference()
    }
    #[cfg(any(test, feature = "diagnostic-bench"))]
    fn state_digest_reference(&self) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        fn add(h: &mut u64, v: u64) {
            // Fixed typed word boundaries: this is a fast diagnostic mixer,
            // never an authentication/integrity primitive or a crypto hash.
            *h = (*h ^ v).wrapping_mul(0x100000001b3);
        }
        fn id(h: &mut u64, x: Id) {
            add(h, u64::from(x.index));
            add(h, u64::from(x.generation));
        }
        add(&mut h, self.last_pid);
        for p in &self.processes {
            add(&mut h, p.pid);
            add(&mut h, u64::from(p.live));
            for s in &p.slots {
                add(&mut h, u64::from(s.generation));
                add(&mut h, u64::from(s.retired));
                id(&mut h, s.node);
            }
        }
        for n in &self.nodes {
            for x in [
                u64::from(n.generation),
                u64::from(n.live),
                u64::from(n.retired),
                u64::from(n.revoked),
                n.issuer,
                n.rights,
                u64::from(n.refs),
                u64::from(n.depth),
            ] {
                add(&mut h, x);
            }
            id(&mut h, n.object);
            id(&mut h, n.parent);
        }
        for e in &self.endpoints {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                u64::from(e.open) | u64::from(e.capless) << 1,
                e.owner,
                u64::from(e.nodes),
                u64::from(e.head),
                u64::from(e.len),
            ] {
                add(&mut h, x);
            }
            for q in &e.queue {
                for word in q.message.encode().as_chunks::<8>().0 {
                    add(&mut h, u64::from_le_bytes(*word));
                }
                for x in q.caps {
                    id(&mut h, x);
                }
            }
        }
        for b in &self.blocks {
            for x in [
                u64::from(b.generation),
                u64::from(b.live),
                u64::from(b.retired),
                u64::from(b.open),
                b.owner,
                u64::from(b.nodes),
                u64::from(b.scope.device),
                b.scope.first_sector,
                b.scope.sector_count,
            ] {
                add(&mut h, x);
            }
        }
        for l in &self.launches {
            for x in [
                u64::from(l.generation),
                u64::from(l.live),
                u64::from(l.retired),
                u64::from(l.open),
                l.owner,
                u64::from(l.nodes),
                u64::from(l.image),
            ] {
                add(&mut h, x);
            }
        }
        for c in &self.children {
            for x in [
                u64::from(c.generation),
                u64::from(c.live),
                u64::from(c.retired),
                u64::from(c.open),
                c.owner,
                u64::from(c.nodes),
                c.child,
                u64::from(c.state),
                c.code,
            ] {
                add(&mut h, x);
            }
        }
        for e in self
            .entropy
            .iter()
            .chain(self.network.iter())
            .chain(self.display.iter())
            .chain(self.input.iter())
            .chain(self.power.iter())
            .chain(self.artifact_map.iter())
            .chain(self.artifact_verify.iter())
            .chain(self.anchors.iter())
            .chain(self.session_issue.iter())
            .chain(self.session_observe.iter())
            .chain(self.artifact_fill.iter())
            .chain(self.audio.iter())
            .chain(self.assist_read.iter())
            .chain(self.assist_act.iter())
        {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                u64::from(e.open),
                e.owner,
                u64::from(e.nodes),
            ] {
                add(&mut h, x);
            }
        }
        for p in &self.processes {
            id(&mut h, p.session);
        }
        for s in &self.sessions {
            for x in [
                u64::from(s.generation),
                u64::from(s.retired),
                u64::from(s.state),
                s.user,
                s.issuer,
                u64::from(s.unlock_epoch),
                u64::from(s.switch_epoch),
                u64::from(s.members),
            ] {
                add(&mut h, x);
            }
        }
        h
    }
    /// Full typed-wire comparison with unconditional XOR/multiply per word.
    /// Benchmark/test only; it is not selected as the production digest here.
    #[cfg(any(test, feature = "diagnostic-bench"))]
    #[inline(never)]
    pub fn diagnostic_direct_digest(&self) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        fn add(h: &mut u64, v: u64) {
            // Fixed typed word boundaries: this is a fast diagnostic mixer,
            // never an authentication/integrity primitive or a crypto hash.
            *h = (*h ^ v).wrapping_mul(0x100000001b3);
        }
        fn id(h: &mut u64, x: Id) {
            add(h, u64::from(x.index));
            add(h, u64::from(x.generation));
        }
        add(&mut h, self.last_pid);
        for p in &self.processes {
            add(&mut h, p.pid);
            add(&mut h, u64::from(p.live));
            for s in &p.slots {
                add(&mut h, u64::from(s.generation));
                add(&mut h, u64::from(s.retired));
                id(&mut h, s.node);
            }
        }
        for n in &self.nodes {
            for x in [
                u64::from(n.generation),
                u64::from(n.live),
                u64::from(n.retired),
                u64::from(n.revoked),
                n.issuer,
                n.rights,
                u64::from(n.refs),
                u64::from(n.depth),
            ] {
                add(&mut h, x);
            }
            id(&mut h, n.object);
            id(&mut h, n.parent);
        }
        for e in &self.endpoints {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                u64::from(e.open) | u64::from(e.capless) << 1,
                e.owner,
                u64::from(e.nodes),
                u64::from(e.head),
                u64::from(e.len),
            ] {
                add(&mut h, x);
            }
            for q in &e.queue {
                digest_message_direct(&mut h, &q.message);
                for x in q.caps {
                    id(&mut h, x);
                }
            }
        }
        for b in &self.blocks {
            for x in [
                u64::from(b.generation),
                u64::from(b.live),
                u64::from(b.retired),
                u64::from(b.open),
                b.owner,
                u64::from(b.nodes),
                u64::from(b.scope.device),
                b.scope.first_sector,
                b.scope.sector_count,
            ] {
                add(&mut h, x);
            }
        }
        for l in &self.launches {
            for x in [
                u64::from(l.generation),
                u64::from(l.live),
                u64::from(l.retired),
                u64::from(l.open),
                l.owner,
                u64::from(l.nodes),
                u64::from(l.image),
            ] {
                add(&mut h, x);
            }
        }
        for c in &self.children {
            for x in [
                u64::from(c.generation),
                u64::from(c.live),
                u64::from(c.retired),
                u64::from(c.open),
                c.owner,
                u64::from(c.nodes),
                c.child,
                u64::from(c.state),
                c.code,
            ] {
                add(&mut h, x);
            }
        }
        for e in self
            .entropy
            .iter()
            .chain(self.network.iter())
            .chain(self.display.iter())
            .chain(self.input.iter())
            .chain(self.power.iter())
            .chain(self.artifact_map.iter())
            .chain(self.artifact_verify.iter())
            .chain(self.anchors.iter())
            .chain(self.session_issue.iter())
            .chain(self.session_observe.iter())
            .chain(self.artifact_fill.iter())
            .chain(self.audio.iter())
            .chain(self.assist_read.iter())
            .chain(self.assist_act.iter())
        {
            for x in [
                u64::from(e.generation),
                u64::from(e.live),
                u64::from(e.retired),
                u64::from(e.open),
                e.owner,
                u64::from(e.nodes),
            ] {
                add(&mut h, x);
            }
        }
        for p in &self.processes {
            id(&mut h, p.session);
        }
        for s in &self.sessions {
            for x in [
                u64::from(s.generation),
                u64::from(s.retired),
                u64::from(s.state),
                s.user,
                s.issuer,
                u64::from(s.unlock_epoch),
                u64::from(s.switch_epoch),
                u64::from(s.members),
            ] {
                add(&mut h, x);
            }
        }
        h
    }
    /// Full structural/refcount check for observers/tests, not a syscall hook.
    pub fn check_invariants(&self) -> bool {
        let mut refs = [0u32; MAX_NODES];
        let mut objects = [0u32; OBJECT_COUNT];
        for p in &self.processes {
            if p.slots[0].node != Id::NONE {
                return false;
            }
            if p.live && (p.pid == 0 || p.pid > self.last_pid) {
                return false;
            }
            for slot in &p.slots[1..] {
                if slot.generation == 0
                    || slot.retired && (slot.node != Id::NONE || slot.generation != u32::MAX)
                {
                    return false;
                }
                if slot.node != Id::NONE {
                    if !p.live || !self.node_live(slot.node) {
                        return false;
                    }
                    refs[slot.node.index as usize] += 1;
                    let n = self.nodes[slot.node.index as usize];
                    if !self.object_live(n.object)
                        || n.rights & RECV != 0
                            && ((n.object.index as usize) >= MAX_ENDPOINTS
                                || self.endpoints[n.object.index as usize].owner != p.pid)
                    {
                        return false;
                    }
                }
            }
        }
        for n in &self.nodes {
            if n.generation == 0 || n.retired && (n.live || n.generation != u32::MAX) {
                return false;
            }
            if !n.live {
                continue;
            }
            if n.retired
                || n.generation == 0
                || n.rights & !self.allowed_rights(n.object) != 0
                || n.depth > MAX_DEPTH
                || n.issuer == 0
                || n.issuer > self.last_pid
                || !self.object_live(n.object)
            {
                return false;
            }
            objects[n.object.index as usize] += 1;
            if n.parent == Id::NONE {
                if n.depth != 0 {
                    return false;
                }
            } else {
                if !self.node_live(n.parent) {
                    return false;
                }
                let p = self.nodes[n.parent.index as usize];
                if p.object != n.object
                    || p.depth + 1 != n.depth
                    || n.rights & !p.rights != 0
                    || p.revoked && !n.revoked
                {
                    return false;
                }
                refs[n.parent.index as usize] += 1;
            }
        }
        for (i, e) in self.endpoints.iter().enumerate() {
            if e.generation == 0
                || e.retired && e.generation != u32::MAX
                || e.len as usize > QUEUE_CAPACITY
                || e.head as usize >= QUEUE_CAPACITY
            {
                return false;
            }
            if e.nodes != objects[i]
                || !e.live && (e.nodes != 0 || e.len != 0)
                || e.live && e.retired
                || !e.open && e.len != 0
                || e.open && !e.live
            {
                return false;
            }
            if e.live
                && self
                    .endpoints
                    .iter()
                    .filter(|x| x.live && x.owner == e.owner)
                    .count()
                    > MAX_OWNED_ENDPOINTS
            {
                return false;
            }
            if e.open {
                let Ok(owner) = self.process(e.owner) else {
                    return false;
                };
                let id = Id {
                    index: i as u16,
                    generation: e.generation,
                };
                if !self.processes[owner].slots[1..].iter().any(|s| {
                    self.node_live(s.node) && {
                        let n = self.nodes[s.node.index as usize];
                        !n.revoked && n.object == id && n.rights & RECV != 0
                    }
                }) {
                    return false;
                }
            }
            for p in 0..e.len as usize {
                let q = e.queue[(e.head as usize + p) % QUEUE_CAPACITY];
                if q.message.len > 256
                    || q.message.cap_count > 2
                    || q.message.sender_pid == 0
                    || q.message.reserved != 0
                    || q.message.data[q.message.len as usize..]
                        .iter()
                        .any(|x| *x != 0)
                {
                    return false;
                }
                for (j, id) in q.caps.iter().enumerate() {
                    if j < q.message.cap_count as usize {
                        if !self.node_live(*id) {
                            return false;
                        }
                        let n = self.nodes[id.index as usize];
                        if n.revoked
                            || n.rights & RECV != 0
                            || n.issuer != q.message.sender_pid
                            || n.parent == Id::NONE
                            || n.rights != q.message.caps[j].rights
                            || q.message.caps[j].handle != 0
                        {
                            return false;
                        }
                        refs[id.index as usize] += 1;
                    } else if *id != Id::NONE || q.message.caps[j] != Cap::EMPTY {
                        return false;
                    }
                }
            }
        }
        for (i, b) in self.blocks.iter().enumerate() {
            if b.generation == 0
                || b.retired && (b.live || b.generation != u32::MAX)
                || b.nodes != objects[MAX_ENDPOINTS + i]
                || !b.live && (b.open || b.nodes != 0)
            {
                return false;
            }
            if b.live && (b.nodes == 0 || b.owner == 0 || b.scope.validate().is_err()) {
                return false;
            }
            if b.open && self.process(b.owner).is_err() {
                return false;
            }
        }
        for (i, l) in self.launches.iter().enumerate() {
            if l.generation == 0
                || l.retired && (l.live || l.generation != u32::MAX)
                || l.nodes != objects[LAUNCH_BASE + i]
                || !l.live && (l.open || l.nodes != 0)
            {
                return false;
            }
            if l.live && (l.nodes == 0 || l.owner == 0) {
                return false;
            }
            if l.open && self.process(l.owner).is_err() {
                return false;
            }
        }
        for (i, c) in self.children.iter().enumerate() {
            if c.generation == 0
                || c.retired && (c.live || c.generation != u32::MAX)
                || c.nodes != objects[PROCESS_BASE + i]
                || !c.live && (c.open || c.nodes != 0 || c.state != 0)
            {
                return false;
            }
            if !c.live {
                continue;
            }
            if c.owner == 0
                || c.child == 0
                || c.child == c.owner
                || !(PROCESS_RUNNING..=PROCESS_KILLED).contains(&c.state)
                || c.nodes == 0 && c.state != PROCESS_RUNNING
                || c.state == PROCESS_RUNNING && self.process(c.child).is_err()
                || c.open && self.process(c.owner).is_err()
                || self
                    .children
                    .iter()
                    .filter(|x| x.live && x.child == c.child)
                    .count()
                    != 1
            {
                return false;
            }
        }
        for (base, device) in [
            (ENTROPY_BASE, self.entropy.as_slice()),
            (NETWORK_BASE, self.network.as_slice()),
            (DISPLAY_BASE, self.display.as_slice()),
            (INPUT_BASE, self.input.as_slice()),
            (POWER_BASE, self.power.as_slice()),
            (ARTIFACT_MAP_BASE, self.artifact_map.as_slice()),
            (ARTIFACT_VERIFY_BASE, self.artifact_verify.as_slice()),
            (ANCHOR_BASE, self.anchors.as_slice()),
            (SESSION_ISSUE_BASE, self.session_issue.as_slice()),
            (SESSION_OBSERVE_BASE, self.session_observe.as_slice()),
            (ARTIFACT_FILL_BASE, self.artifact_fill.as_slice()),
            (AUDIO_BASE, self.audio.as_slice()),
            (ASSIST_READ_BASE, self.assist_read.as_slice()),
            (ASSIST_ACT_BASE, self.assist_act.as_slice()),
        ] {
            for (i, e) in device.iter().enumerate() {
                if e.generation == 0
                    || e.retired && (e.live || e.generation != u32::MAX)
                    || e.nodes != objects[base + i]
                    || !e.live && (e.open || e.nodes != 0)
                    || e.live && (e.nodes == 0 || e.owner == 0)
                    || e.open && self.process(e.owner).is_err()
                {
                    return false;
                }
            }
        }
        for (i, s) in self.sessions.iter().enumerate() {
            let binding = Id {
                index: i as u16,
                generation: s.generation,
            };
            let members = self
                .processes
                .iter()
                .filter(|p| p.live && p.session == binding)
                .count();
            // Live sessions always have a live, unbound issuer; retiring and
            // free ones have none (issuer death retires, rev 4).
            let issued = if matches!(s.state, SESSION_ACTIVE | SESSION_LOCKED) {
                self.process(s.issuer)
                    .is_ok_and(|p| self.processes[p].session == Id::NONE)
            } else {
                s.issuer == 0
            };
            if s.generation == 0
                || s.retired && (s.state != SESSION_FREE || s.generation != u32::MAX)
                || s.state > SESSION_RETIRING
                || s.members as usize != members
                || !issued
                || s.state == SESSION_FREE
                    && *s
                        != (Session {
                            generation: s.generation,
                            retired: s.retired,
                            ..Session::EMPTY
                        })
                || s.state != SESSION_FREE && s.user == 0
                || s.state == SESSION_RETIRING && s.members == 0
            {
                return false;
            }
        }
        // ADR-U04-ASSIST-RIGHTS-20261209: a live ASSIST object's present owner
        // is bound to a session (Retiring included: legal until reap), each
        // session has at most one of each kind, and one process holds both.
        let assist_session = |e: &EntropyObject| {
            self.process(e.owner)
                .ok()
                .map(|p| self.processes[p].session)
        };
        for (i, e) in self.assist_read.iter().chain(&self.assist_act).enumerate() {
            let Some(binding) = assist_session(e).filter(|_| e.live) else {
                continue;
            };
            if binding == Id::NONE {
                return false;
            }
            let (same, other) = if i < MAX_ASSIST_READ_OBJECTS {
                (&self.assist_read[i + 1..], self.assist_act.as_slice())
            } else {
                (&self.assist_act[i - MAX_ASSIST_READ_OBJECTS + 1..], &[][..])
            };
            let shares = |o: &EntropyObject| o.live && assist_session(o) == Some(binding);
            if same.iter().any(shares) || other.iter().any(|o| shares(o) && o.owner != e.owner) {
                return false;
            }
        }
        if self.processes.iter().any(|p| {
            p.session != Id::NONE
                && (!p.live
                    || self.sessions.get(p.session.index as usize).is_none_or(|s| {
                        s.generation != p.session.generation || s.state == SESSION_FREE
                    }))
        }) {
            return false;
        }
        self.nodes.iter().enumerate().all(|(i, n)| {
            if n.live {
                n.refs == refs[i] && n.refs != 0
            } else {
                refs[i] == 0
            }
        })
    }
}

#[cfg(test)]
mod snapshot_tests;
fn advance(g: u32) -> (u32, bool) {
    match g.checked_add(1) {
        Some(n) => (n, false),
        None => (g, true),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod wait_readiness_tests {
    extern crate std;
    use super::*;

    fn run(f: impl FnOnce(&mut Engine) + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let mut engine = Engine::new();
                engine.register(1).unwrap();
                engine.register(2).unwrap();
                f(&mut engine);
                assert!(engine.check_invariants());
            })
            .unwrap()
            .join()
            .unwrap();
    }
    fn query(e: &Engine, pid: u64, h: u64, interest: u64) -> Result<bool, Error> {
        let before = e.clone();
        let stats = e.stats();
        let result = e.endpoint_queue_ready(pid, h, interest);
        assert_eq!(*e, before);
        assert_eq!(e.stats(), stats);
        result
    }
    fn capless(e: &Engine, pid: u64, h: u64, interest: u64) -> Result<bool, Error> {
        let before = e.clone();
        let stats = e.stats();
        let result = e.capless_endpoint_ready(pid, h, interest);
        assert_eq!(*e, before);
        assert_eq!(e.stats(), stats);
        result
    }
    #[test]
    fn an_endpoint_reaches_its_owner_and_every_holder() {
        run(|e| {
            e.register(3).unwrap();
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            for (pid, handle) in [(1, root), (2, sender)] {
                assert_eq!(e.endpoint_reaches(pid, handle, 1), Ok(true));
                assert_eq!(e.endpoint_reaches(pid, handle, 2), Ok(true));
                assert_eq!(e.endpoint_reaches(pid, handle, 3), Ok(false));
                assert!(e.endpoint_reaches(pid, handle, 4).is_err());
            }
            // After the owner ended, its peer still has the number of the handle.
            e.exit(1).unwrap();
            assert!(e.endpoint_reaches(2, sender, 3).is_err());
        });
    }
    #[test]
    fn queue_empty_full_wrap_queries_are_read_only() {
        run(|e| {
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            for _ in 0..3 {
                assert_eq!(query(e, 1, root, RECV), Ok(false));
                for _ in 0..QUEUE_CAPACITY {
                    assert_eq!(query(e, 2, sender, SEND), Ok(true));
                    e.send(2, sender, &Message::new()).unwrap();
                }
                assert_eq!(query(e, 2, sender, SEND), Ok(false));
                for _ in 0..QUEUE_CAPACITY {
                    assert_eq!(query(e, 1, root, RECV), Ok(true));
                    e.receive(1, root).unwrap();
                }
            }
            e.close(2, sender).unwrap();
            assert_eq!(query(e, 1, root, RECV), Ok(false)); // No SEND-close EOF.
        });
    }
    #[test]
    fn capless_readiness_only_promises_infallible_queue_operations() {
        run(|e| {
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            assert_eq!(capless(e, 2, sender, SEND), Ok(true));
            assert_eq!(capless(e, 1, root, RECV), Ok(false));
            e.send(2, sender, &Message::new()).unwrap();
            assert_eq!(capless(e, 1, root, RECV), Ok(true));
            e.receive(1, root).unwrap();

            let transferable = e.create_endpoint(2).unwrap();
            let mut message = Message::new();
            message.cap_count = 1;
            message.caps[0] = Cap {
                handle: transferable,
                rights: SEND,
            };
            e.send(2, sender, &message).unwrap();
            assert_eq!(query(e, 1, root, RECV), Ok(true));
            assert_eq!(capless(e, 1, root, RECV), Ok(false));
        });
    }
    /// The M4 syscall answers Again from `Ok(false)` without calling
    /// `receive`, so both must agree and neither may change the engine.
    #[test]
    fn empty_receive_readiness_matches_receive_without_state_change() {
        run(|e| {
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            let send_only = e.derive(1, root, SEND).unwrap();
            let closed = e.derive(1, root, ALL_RIGHTS).unwrap();
            e.close(1, closed).unwrap();
            let entropy = e.create_entropy(1).unwrap();
            let child = e.derive(1, root, ALL_RIGHTS).unwrap();
            let agree = |e: &mut Engine, pid: u64, h: u64, expected: Error| {
                let ready = query(e, pid, h, RECV);
                let before = e.clone();
                let received = e.receive(pid, h).err();
                assert_eq!(*e, before);
                assert_eq!(received, Some(expected));
                match ready {
                    Ok(false) => assert_eq!(expected, Error::Again),
                    Err(error) => assert_eq!(error, expected),
                    Ok(true) => panic!("empty queue reported ready"),
                }
            };
            agree(e, 1, root, Error::Again);
            agree(e, 1, child, Error::Again);
            agree(e, 2, sender, Error::Access);
            agree(e, 1, send_only, Error::Access);
            agree(e, 1, closed, Error::BadHandle);
            agree(e, 1, 0, Error::BadHandle);
            agree(e, 1, entropy, Error::Type);
            e.revoke(1, root).unwrap();
            agree(e, 1, child, Error::Revoked);
            agree(e, 1, root, Error::Again);
        });
    }
    /// The M4 syscall answers Again from `Ok(false)` without calling `send`, so both must agree
    /// for every caller and neither may change the engine.
    #[test]
    fn refused_send_readiness_matches_send_without_state_change() {
        run(|e| {
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            e.register(3).unwrap();
            let other = e.bootstrap_delegate(1, root, 3, SEND).unwrap();
            let read_only = e.derive(1, root, RECV).unwrap();
            let closed = e.derive(1, root, ALL_RIGHTS).unwrap();
            e.close(1, closed).unwrap();
            let revoked = e.derive(1, root, ALL_RIGHTS).unwrap();
            let child = e.derive(1, revoked, SEND).unwrap();
            e.revoke(1, revoked).unwrap();
            let entropy = e.create_entropy(1).unwrap();
            let (mut seen, mut kept) = ([0; 3], 0);
            for _ in 0..=QUEUE_CAPACITY {
                for (pid, handle) in [
                    (1, root),
                    (2, sender),
                    (3, other),
                    (1, read_only),
                    (1, closed),
                    (1, child),
                    (1, entropy),
                    (1, 0),
                    (3, root),
                ] {
                    let ready = capless(e, pid, handle, SEND);
                    let mut after = e.clone();
                    let sent = after.send(pid, handle, &Message::new());
                    match ready {
                        Ok(true) => assert_eq!(sent, Ok(())),
                        Ok(false) => assert_eq!(sent, Err(Error::Again)),
                        Err(error) => assert_eq!(sent, Err(error)),
                    }
                    assert_eq!(sent.is_err(), after == *e);
                    seen[ready.map_or(2, usize::from)] += 1;
                    let free = e.stats().queued_messages < QUEUE_CAPACITY;
                    kept += usize::from(ready == Ok(false) && free);
                }
                if e.send(2, sender, &Message::new()).is_err() {
                    let _ = e.send(3, other, &Message::new());
                }
            }
            assert!(
                kept > 0 && seen.iter().all(|count| *count > 0),
                "{seen:?} {kept}"
            );
        });
    }
    #[test]
    fn existing_type_rights_and_full_handle_errors_are_preserved() {
        run(|e| {
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            for interest in [0, SEND | RECV, REVOKE, u64::MAX] {
                assert_eq!(query(e, 99, 0, interest), Err(Error::Invalid));
            }
            assert_eq!(query(e, 99, root, SEND), Err(Error::BadHandle));
            assert_eq!(query(e, 2, sender, RECV), Err(Error::Access));
            let entropy = e.create_entropy(1).unwrap();
            assert_eq!(query(e, 1, entropy, SEND), Err(Error::Type));
            e.close(2, sender).unwrap();
            let replacement = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            assert_eq!(sender as u32, replacement as u32);
            assert_ne!(sender, replacement);
            assert_eq!(query(e, 2, sender, SEND), Err(Error::BadHandle));
            assert_eq!(query(e, 2, replacement, SEND), Ok(true));
            e.exit(2).unwrap();
            assert_eq!(query(e, 2, replacement, SEND), Err(Error::BadHandle));
        });
    }
    #[test]
    fn revocation_wakes_full_sender_without_queue_progress_and_precedes_closed() {
        run(|e| {
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            for _ in 0..QUEUE_CAPACITY {
                e.send(2, sender, &Message::new()).unwrap();
            }
            assert_eq!(query(e, 2, sender, SEND), Ok(false));
            e.revoke(1, root).unwrap();
            assert_eq!(e.stats().queued_messages, QUEUE_CAPACITY);
            assert_eq!(query(e, 2, sender, SEND), Err(Error::Revoked));
            e.close(1, root).unwrap();
            assert_eq!(query(e, 2, sender, SEND), Err(Error::Revoked));
            let root = e.create_endpoint(1).unwrap();
            let sender = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
            e.close(1, root).unwrap();
            assert_eq!(query(e, 2, sender, SEND), Err(Error::Closed));
        });
    }
    #[test]
    fn queued_data_can_be_ready_while_cap_slot_quota_still_refuses_receive() {
        run(|e| {
            let destination = e.create_endpoint(2).unwrap();
            let sender = e.bootstrap_delegate(2, destination, 1, SEND).unwrap();
            let source = e.create_endpoint(1).unwrap();
            let mut message = Message::new();
            message.cap_count = 1;
            message.caps[0] = Cap {
                handle: source,
                rights: SEND,
            };
            e.send(1, sender, &message).unwrap();
            while e.derive(2, destination, SEND).is_ok() {}
            assert_eq!(query(e, 2, destination, RECV), Ok(true));
            let before = e.clone();
            assert_eq!(e.receive(2, destination), Err(Error::Quota));
            assert_eq!(*e, before);
        });
    }
    #[test]
    fn revoked_queued_transfers_can_make_send_space_ready() {
        run(|e| {
            let destination = e.create_endpoint(2).unwrap();
            let sender = e.bootstrap_delegate(2, destination, 1, SEND).unwrap();
            let source = e.create_endpoint(1).unwrap();
            let mut message = Message::new();
            message.cap_count = 1;
            message.caps[0] = Cap {
                handle: source,
                rights: SEND,
            };
            for _ in 0..QUEUE_CAPACITY {
                e.send(1, sender, &message).unwrap();
            }
            assert_eq!(query(e, 1, sender, SEND), Ok(false));
            e.revoke(1, source).unwrap();
            assert_eq!(e.stats().queued_messages, 0);
            assert_eq!(query(e, 1, sender, SEND), Ok(true));
            assert_eq!(query(e, 2, destination, RECV), Ok(false));
        });
    }
}

/// INT3-FU-116: the FR-I01 manifest (`kernel/src/m2/m3/system.rs`) proves the
/// app holds only its listed handles via `available_slots(app) == MAX_SLOTS -
/// 1 - list.len()`. These tests pin the counting rules that equation uses.
#[cfg(test)]
mod manifest_handle_count_tests {
    extern crate std;
    use super::*;

    fn run(f: impl FnOnce(&mut Engine) + Send + 'static) {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let mut engine = Engine::new();
                f(&mut engine);
                assert!(engine.check_invariants());
            })
            .unwrap()
            .join()
            .unwrap();
    }
    /// Same helper as the kernel manifest: the owner keeps RECV, the sender
    /// gets SEND, the temporary root is closed.
    fn channel(e: &mut Engine, owner: u64, sender: u64) -> (u64, u64) {
        let root = e.create_endpoint(owner).unwrap();
        let receive = e.derive(owner, root, RECV).unwrap();
        let send = e.bootstrap_delegate(owner, root, sender, SEND).unwrap();
        e.close(owner, root).unwrap();
        (receive, send)
    }
    const INIT: u64 = 1;
    const KEY: u64 = 2;
    const VOLUME: u64 = 3;
    const APP: u64 = 4;
    /// Builds the app's six manifest handles and returns them plus the admin
    /// ingress root (still open, owned by KEY) for extra delegations.
    fn manifest_app(e: &mut Engine) -> ([u64; 6], u64) {
        for pid in [INIT, KEY, VOLUME, APP] {
            e.register(pid).unwrap();
        }
        let registry = e.create_endpoint(INIT).unwrap();
        let app_registry = e.bootstrap_delegate(INIT, registry, APP, SEND).unwrap();
        let (app_control, _) = channel(e, APP, INIT);
        let (key_reply, _) = channel(e, APP, KEY);
        let (_, app_key) = channel(e, KEY, APP);
        let admin_root = e.create_endpoint(KEY).unwrap();
        e.derive(KEY, admin_root, RECV).unwrap();
        e.bootstrap_delegate(KEY, admin_root, INIT, SEND).unwrap();
        let (volume_reply, _) = channel(e, APP, VOLUME);
        let (_, app_volume) = channel(e, VOLUME, APP);
        (
            [
                key_reply,
                app_key,
                volume_reply,
                app_volume,
                app_registry,
                app_control,
            ],
            admin_root,
        )
    }

    #[test]
    fn manifest_equation_is_exact_and_detects_a_seventh_app_handle() {
        run(|e| {
            let (handles, admin_root) = manifest_app(e);
            // Closed channel roots leave no slot behind; slot 0 is never free.
            assert_eq!(e.available_slots(APP), MAX_SLOTS - 1 - handles.len());
            // The reviewer's scenario: an unlisted SEND to the admin ingress.
            let extra = e.bootstrap_delegate(KEY, admin_root, APP, SEND).unwrap();
            assert!(!handles.contains(&extra));
            assert_eq!(e.available_slots(APP), MAX_SLOTS - 1 - handles.len() - 1);
            // A revoked handle keeps its slot until closed: the count fails
            // closed rather than hiding a stale entry.
            e.revoke(KEY, admin_root).unwrap();
            assert_eq!(e.endpoint_object(APP, extra), Err(Error::Revoked));
            assert_eq!(e.available_slots(APP), MAX_SLOTS - 1 - handles.len() - 1);
            e.close(APP, extra).unwrap();
            assert_eq!(e.available_slots(APP), MAX_SLOTS - 1 - handles.len());
            // Other processes' tables do not influence the app's count.
            let other = e.create_endpoint(INIT).unwrap();
            e.bootstrap_delegate(INIT, other, KEY, SEND).unwrap();
            assert_eq!(e.available_slots(APP), MAX_SLOTS - 1 - handles.len());
        });
    }

    #[test]
    fn every_slot_except_zero_is_counted_until_the_table_is_full() {
        run(|e| {
            let (handles, _) = manifest_app(e);
            let root = e.create_endpoint(APP).unwrap();
            let mut held = handles.len() + 1;
            assert_eq!(e.available_slots(APP), MAX_SLOTS - 1 - held);
            while e.available_slots(APP) > 0 {
                let handle = e.derive(APP, root, SEND).unwrap();
                assert_ne!(handle & 0xffff_ffff, 0, "slot 0 is never handed out");
                held += 1;
                assert_eq!(e.available_slots(APP), MAX_SLOTS - 1 - held);
            }
            // Exactly MAX_SLOTS - 1 live handles fit; the next one is refused.
            assert_eq!(held, MAX_SLOTS - 1);
            assert_eq!(e.derive(APP, root, SEND), Err(Error::Quota));
        });
    }
}

#[cfg(test)]
mod digest_differential {
    extern crate std;
    use super::*;
    use std::{hint::black_box, thread, time::Instant, vec::Vec};
    fn run(f: impl FnOnce() + Send + 'static) {
        thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn(f)
            .unwrap()
            .join()
            .unwrap();
    }
    fn same(e: &Engine) {
        assert_eq!(e.state_digest(), e.state_digest_reference());
        assert_eq!(e.stats().state_digest, e.state_digest_reference());
        assert_eq!(e.diagnostic_direct_digest(), e.state_digest_reference());
        assert_eq!(e.diagnostic_zero_digest(), e.state_digest_reference());
        #[cfg(feature = "diagnostic-bench")]
        assert_eq!(e.diagnostic_reference_digest(), e.state_digest_reference());
    }
    #[cfg(feature = "diagnostic-bench")]
    #[test]
    fn benchmark_public_variants_preserve_four_process_manifest_and_stats() {
        run(|| {
            fn channel(e: &mut Engine, owner: u64, sender: u64) {
                let root = e.create_endpoint(owner).unwrap();
                e.derive(owner, root, RECV).unwrap();
                e.bootstrap_delegate(owner, root, sender, SEND).unwrap();
                e.close(owner, root).unwrap();
            }
            let mut e = Engine::new();
            for pid in 1..=4 {
                e.register(pid).unwrap();
            }
            e.create_launch(1, 0).unwrap();
            let registry = e.create_endpoint(1).unwrap();
            e.derive(1, registry, RECV).unwrap();
            e.bootstrap_delegate(1, registry, 4, SEND).unwrap();
            channel(&mut e, 4, 1);
            channel(&mut e, 4, 2);
            channel(&mut e, 2, 4);
            let other = e.create_endpoint(2).unwrap();
            e.derive(2, other, RECV).unwrap();
            e.close(2, other).unwrap();
            e.create_entropy(2).unwrap();
            channel(&mut e, 4, 3);
            channel(&mut e, 3, 4);
            channel(&mut e, 3, 1);
            channel(&mut e, 1, 3);
            e.create_block_device_with_rights(
                3,
                BlockScope {
                    device: 0,
                    first_sector: 4,
                    sector_count: 580,
                },
                BLOCK_READ | BLOCK_WRITE | BLOCK_FLUSH,
            )
            .unwrap();
            let before = e.clone();
            let stats = e.stats();
            assert_eq!(stats.processes, 4);
            assert_eq!(stats.handles, 21);
            assert_eq!(stats.nodes, 29);
            assert_eq!(stats.endpoints, 9);
            assert_eq!(stats.state_digest, 0x531d989f2babf0e3);
            same(&e);
            assert_eq!(e.stats(), stats);
            assert_eq!(e, before);
        });
    }
    fn random(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }
    fn raw_message(bytes: &[u8; MESSAGE_SIZE]) -> Message {
        let mut m = Message::new();
        m.sender_pid = get64(bytes, 0);
        m.tag = get64(bytes, 8);
        m.len = get32(bytes, 16);
        m.cap_count = get32(bytes, 20);
        m.reserved = get64(bytes, 24);
        for (i, cap) in m.caps.iter_mut().enumerate() {
            cap.handle = get64(bytes, 32 + i * 16);
            cap.rights = get64(bytes, 40 + i * 16);
        }
        m.data.copy_from_slice(&bytes[64..]);
        m
    }
    fn reference_message(mut h: u64, message: &Message) -> u64 {
        for bytes in message.encode().as_chunks::<8>().0 {
            h = (h ^ u64::from_le_bytes(*bytes)).wrapping_mul(0x100000001b3);
        }
        h
    }
    #[test]
    fn every_message_wire_bit_including_invalid_and_trailing_bytes_is_preserved() {
        for seed in [0, 1, u64::MAX, 0xcbf29ce484222325, 0x123456789abcdef0] {
            let mut empty = DiagnosticHasher::new(seed);
            digest_message(&mut empty, &Message::new());
            assert_eq!(empty.finish(), reference_message(seed, &Message::new()));
            for byte in 0..MESSAGE_SIZE {
                for bit in 0..8 {
                    let mut wire = [0; MESSAGE_SIZE];
                    wire[byte] = 1 << bit;
                    let message = raw_message(&wire);
                    assert_eq!(message.encode(), wire);
                    let mut direct = seed;
                    digest_message_direct(&mut direct, &message);
                    assert_eq!(direct, reference_message(seed, &message));
                    let mut h = DiagnosticHasher::new(seed);
                    digest_message(&mut h, &message);
                    assert_eq!(
                        h.finish(),
                        reference_message(seed, &message),
                        "byte={byte} bit={bit}"
                    );
                }
            }
        }
        let mut seed = 0x5a8279993c6ef372;
        for _ in 0..256 {
            let mut wire = [0; MESSAGE_SIZE];
            for bytes in wire.as_chunks_mut::<8>().0 {
                bytes.copy_from_slice(&random(&mut seed).to_le_bytes());
            }
            let message = raw_message(&wire);
            let mut direct = seed;
            digest_message_direct(&mut direct, &message);
            assert_eq!(direct, reference_message(seed, &message));
            let mut h = DiagnosticHasher::new(seed);
            digest_message(&mut h, &message);
            assert_eq!(h.finish(), reference_message(seed, &message));
        }
    }
    #[test]
    fn zero_runs_compose_exactly_across_boundaries_for_all_table_lengths() {
        for seed in [0, 1, u64::MAX, 0xcbf29ce484222325, 0x8000000000000000] {
            for count in [
                0, 1, 2, 7, 8, 31, 32, 39, 40, 41, 63, 64, 65, 66, 127, 128, 255, 1024, 4096,
                65535, 74669,
            ] {
                let mut h = DiagnosticHasher::new(seed);
                h.zeros = count;
                let mut reference = seed;
                for _ in 0..count {
                    reference = reference.wrapping_mul(0x100000001b3);
                }
                assert_eq!(h.finish(), reference, "count={count}");
            }
        }
        let mut seed = 17;
        let mut h = DiagnosticHasher::new(seed);
        let mut reference = seed;
        for _ in 0..10000 {
            let value = if random(&mut seed) & 15 < 13 { 0 } else { seed };
            h.word(value);
            reference = (reference ^ value).wrapping_mul(0x100000001b3);
        }
        assert_eq!(h.finish(), reference);
    }
    #[test]
    fn real_lifecycle_failures_revoke_transfer_and_queue_wrap_match_reference() {
        run(|| {
            let mut e = Engine::new();
            same(&e);
            for pid in 1..=7 {
                e.register(pid).unwrap();
                same(&e);
            }
            let registry = e.create_endpoint(1).unwrap();
            let delegated = e.bootstrap_delegate(1, registry, 2, SEND).unwrap();
            same(&e);
            let root = e.create_endpoint(2).unwrap();
            let child = e.derive(2, root, SEND | DERIVE | TRANSFER).unwrap();
            let grandchild = e.derive(2, child, SEND).unwrap();
            same(&e);
            for round in 0..4 {
                for i in 0..QUEUE_CAPACITY {
                    let mut message = Message::new();
                    message.tag = (round * QUEUE_CAPACITY + i) as u64;
                    message.len = 3;
                    message.data[..3].copy_from_slice(&[1, 2, 3]);
                    e.send(2, delegated, &message).unwrap();
                    same(&e);
                }
                let before = e.clone();
                assert_eq!(e.send(2, delegated, &Message::new()), Err(Error::Again));
                assert!(e == before);
                same(&e);
                for _ in 0..QUEUE_CAPACITY {
                    e.receive(1, registry).unwrap();
                    same(&e);
                }
                assert!(e.check_invariants());
            }
            let mut m = Message::new();
            m.cap_count = 1;
            m.caps[0] = Cap {
                handle: child,
                rights: SEND,
            };
            e.send(2, delegated, &m).unwrap();
            same(&e);
            let message = e.receive(1, registry).unwrap();
            same(&e);
            e.close(1, message.caps[0].handle).unwrap();
            same(&e);
            e.revoke(2, root).unwrap();
            same(&e);
            assert_eq!(e.send(2, grandchild, &Message::new()), Err(Error::Revoked));
            same(&e);
            e.close(2, grandchild).unwrap();
            e.close(2, child).unwrap();
            e.close(2, root).unwrap();
            same(&e);
            let block = e
                .create_block_device_with_rights(
                    3,
                    BlockScope {
                        device: 9,
                        first_sector: 64,
                        sector_count: 100,
                    },
                    BLOCK_RIGHTS,
                )
                .unwrap();
            let entropy = e.create_entropy(4).unwrap();
            let network = e.create_network(5).unwrap();
            let display = e.create_display(6).unwrap();
            let input = e.create_input(7).unwrap();
            let power = e.create_power(1).unwrap();
            let launch = e.create_launch(1, 3).unwrap();
            let process = e.create_process(1, 7).unwrap();
            same(&e);
            let before = e.clone();
            assert_eq!(e.derive(4, entropy, ENTROPY), Err(Error::Invalid));
            assert!(e == before);
            same(&e);
            assert!(e.process_died(7, PROCESS_FAULTED, 6));
            same(&e);
            for (pid, handle) in [
                (3, block),
                (4, entropy),
                (5, network),
                (6, display),
                (7, input),
                (1, power),
                (1, launch),
                (1, process),
            ] {
                e.close(pid, handle).unwrap();
                same(&e);
            }
            for pid in (1..=7).rev() {
                e.exit(pid).unwrap();
                same(&e);
            }
            assert!(e.check_invariants());
        });
    }
    fn id(seed: &mut u64) -> Id {
        Id {
            index: random(seed) as u16,
            generation: random(seed) as u32,
        }
    }
    fn bit(seed: &mut u64) -> bool {
        random(seed) & 1 != 0
    }
    #[test]
    fn dense_private_corruptions_cover_every_table_field_and_inactive_queue() {
        run(|| {
            for initial in [1, 0x123456789abcdef, 0xfedcba9876543210] {
                let mut seed = initial;
                let mut e = Engine::new();
                e.last_pid = random(&mut seed);
                for p in &mut e.processes {
                    p.pid = random(&mut seed);
                    p.live = bit(&mut seed);
                    for s in &mut p.slots {
                        s.generation = random(&mut seed) as u32;
                        s.retired = bit(&mut seed);
                        s.node = id(&mut seed);
                    }
                }
                for n in &mut e.nodes {
                    n.generation = random(&mut seed) as u32;
                    n.live = bit(&mut seed);
                    n.retired = bit(&mut seed);
                    n.revoked = bit(&mut seed);
                    n.object = id(&mut seed);
                    n.parent = id(&mut seed);
                    n.issuer = random(&mut seed);
                    n.rights = random(&mut seed);
                    n.refs = random(&mut seed) as u32;
                    n.depth = random(&mut seed) as u8;
                }
                for ep in &mut e.endpoints {
                    ep.generation = random(&mut seed) as u32;
                    ep.live = bit(&mut seed);
                    ep.retired = bit(&mut seed);
                    ep.open = bit(&mut seed);
                    ep.owner = random(&mut seed);
                    ep.nodes = random(&mut seed) as u32;
                    ep.head = random(&mut seed) as u8;
                    ep.len = random(&mut seed) as u8;
                    for q in &mut ep.queue {
                        let mut bytes = [0; MESSAGE_SIZE];
                        for word in bytes.as_chunks_mut::<8>().0 {
                            word.copy_from_slice(&random(&mut seed).to_le_bytes());
                        }
                        q.message = raw_message(&bytes);
                        q.caps = [id(&mut seed), id(&mut seed)];
                    }
                }
                for b in &mut e.blocks {
                    b.generation = random(&mut seed) as u32;
                    b.live = bit(&mut seed);
                    b.retired = bit(&mut seed);
                    b.open = bit(&mut seed);
                    b.owner = random(&mut seed);
                    b.nodes = random(&mut seed) as u32;
                    b.scope = BlockScope {
                        device: random(&mut seed) as u32,
                        first_sector: random(&mut seed),
                        sector_count: random(&mut seed),
                    };
                }
                for l in &mut e.launches {
                    l.generation = random(&mut seed) as u32;
                    l.live = bit(&mut seed);
                    l.retired = bit(&mut seed);
                    l.open = bit(&mut seed);
                    l.owner = random(&mut seed);
                    l.nodes = random(&mut seed) as u32;
                    l.image = random(&mut seed) as u32;
                }
                for c in &mut e.children {
                    c.generation = random(&mut seed) as u32;
                    c.live = bit(&mut seed);
                    c.retired = bit(&mut seed);
                    c.open = bit(&mut seed);
                    c.owner = random(&mut seed);
                    c.nodes = random(&mut seed) as u32;
                    c.child = random(&mut seed);
                    c.state = random(&mut seed) as u8;
                    c.code = random(&mut seed);
                }
                for x in e
                    .entropy
                    .iter_mut()
                    .chain(e.network.iter_mut())
                    .chain(e.display.iter_mut())
                    .chain(e.input.iter_mut())
                    .chain(e.power.iter_mut())
                {
                    x.generation = random(&mut seed) as u32;
                    x.live = bit(&mut seed);
                    x.retired = bit(&mut seed);
                    x.open = bit(&mut seed);
                    x.owner = random(&mut seed);
                    x.nodes = random(&mut seed) as u32;
                }
                // Deliberately do not call authority methods/invariant walkers on
                // corrupt indices/counts: the diagnostic itself must hash them.
                same(&e);
            }
        });
    }
    #[test]
    fn zero_corrupt_states_and_single_inactive_trailing_bytes_match_reference() {
        run(|| {
            let mut e = Engine::new();
            e.last_pid = 0;
            for p in &mut e.processes {
                p.pid = 0;
                p.live = false;
                for s in &mut p.slots {
                    s.generation = 0;
                    s.retired = false;
                    s.node = Id {
                        index: 0,
                        generation: 0,
                    };
                }
            }
            e.nodes.fill(Node {
                generation: 0,
                live: false,
                retired: false,
                revoked: false,
                object: Id {
                    index: 0,
                    generation: 0,
                },
                parent: Id {
                    index: 0,
                    generation: 0,
                },
                issuer: 0,
                rights: 0,
                refs: 0,
                depth: 0,
            });
            for ep in &mut e.endpoints {
                ep.generation = 0;
                for q in &mut ep.queue {
                    q.caps = [Id {
                        index: 0,
                        generation: 0,
                    }; 2];
                }
            }
            for b in &mut e.blocks {
                b.generation = 0;
            }
            for l in &mut e.launches {
                l.generation = 0;
            }
            for c in &mut e.children {
                c.generation = 0;
            }
            for x in e
                .entropy
                .iter_mut()
                .chain(e.network.iter_mut())
                .chain(e.display.iter_mut())
                .chain(e.input.iter_mut())
                .chain(e.power.iter_mut())
            {
                x.generation = 0;
            }
            same(&e);
            let baseline = e.state_digest();
            for ep in [0, 31, 63] {
                for q in [0, 7, 15] {
                    for at in [0, 7, 8, 127, 128, 247, 248, 255] {
                        e.endpoints[ep].queue[q].message.data[at] = 0x80;
                        same(&e);
                        assert_ne!(e.state_digest(), baseline);
                        e.endpoints[ep].queue[q].message.data[at] = 0;
                    }
                }
            }
            let snapshot = e.clone();
            for set in 0..25 {
                e = snapshot.clone();
                match set {
                    0 => e.processes[15].slots[255].generation = u32::MAX,
                    1 => e.processes[0].slots[0].retired = true,
                    2 => e.nodes[1023].generation = u32::MAX,
                    3 => e.nodes[512].depth = u8::MAX,
                    4 => e.nodes[0].object = Id::NONE,
                    5 => e.nodes[0].parent = Id::NONE,
                    6 => e.endpoints[63].head = u8::MAX,
                    7 => e.endpoints[31].len = u8::MAX,
                    8 => e.endpoints[0].queue[0].message.reserved = u64::MAX,
                    9 => e.endpoints[63].queue[15].message.len = u32::MAX,
                    10 => e.endpoints[63].queue[15].message.cap_count = u32::MAX,
                    11 => e.endpoints[63].queue[15].caps[1] = Id::NONE,
                    12 => e.blocks[3].scope.sector_count = u64::MAX,
                    13 => e.launches[7].image = u32::MAX,
                    14 => e.children[15].state = u8::MAX,
                    15 => e.entropy[3].owner = u64::MAX,
                    16 => e.display[0].retired = true,
                    17 => e.input[0].nodes = u32::MAX,
                    18 => e.power[0].owner = u64::MAX,
                    // L01 artifact rights (B review nit on #688).
                    19 => e.artifact_map[0].owner = u64::MAX,
                    20 => e.artifact_verify[0].live = true,
                    21 => e.artifact_fill[0].owner = u64::MAX,
                    22 => e.audio[0].owner = u64::MAX,
                    23 => e.assist_read[0].owner = u64::MAX,
                    _ => e.assist_act[0].owner = u64::MAX,
                };
                same(&e);
                assert_ne!(e.state_digest(), baseline);
            }
        });
    }
    #[test]
    #[ignore = "host cost/ratio only; invoke explicitly, never native performance evidence"]
    fn host_microbenchmark_reference_and_optimized() {
        run(|| {
            let mut e = Engine::new();
            for pid in 1..=7 {
                e.register(pid).unwrap();
                for _ in 0..3 {
                    e.create_endpoint(pid).unwrap();
                }
            }
            same(&e);
            let iterations = 1000u32;
            let mut samples = [Vec::new(), Vec::new()];
            let mut digests = [0; 2];
            let mut execution_order = Vec::new();
            for sample in 0..7 {
                for position in 0..2 {
                    let variant = (sample + position) % 2;
                    execution_order.push(if variant == 0 {
                        "reference"
                    } else {
                        "optimized"
                    });
                    let start = Instant::now();
                    for _ in 0..iterations {
                        digests[variant] = if variant == 0 {
                            black_box(black_box(&e).state_digest_reference())
                        } else {
                            black_box(black_box(&e).diagnostic_zero_digest())
                        };
                    }
                    samples[variant].push(start.elapsed().as_nanos() / u128::from(iterations));
                }
            }
            std::println!("execution_order={execution_order:?}");
            for variant in 0..2 {
                let mut sorted = samples[variant].clone();
                sorted.sort();
                std::println!(
                    "reference={} median_ns={} digest={:016x} samples={:?}",
                    variant == 0,
                    sorted[3],
                    digests[variant],
                    samples[variant]
                );
            }
        });
    }
}

/// B01-LOCK: `queued_from` counts only live queued messages of that sender,
/// across endpoints and the ring wrap, and drops to zero once they are received
/// or discarded.
#[cfg(test)]
mod queued_from_tests {
    extern crate std;
    use super::*;

    #[test]
    fn counts_sender_messages_until_received() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut e = Engine::new();
                for pid in [1, 2, 3] {
                    e.register(pid).unwrap();
                }
                let channel = |e: &mut Engine, owner: u64, sender: u64| {
                    let root = e.create_endpoint(owner).unwrap();
                    let receive = e.derive(owner, root, RECV).unwrap();
                    let send = e.bootstrap_delegate(owner, root, sender, SEND).unwrap();
                    e.close(owner, root).unwrap();
                    (receive, send)
                };
                // 1 receives from 2 and from 3; 3 receives from 2.
                let (one_from_two, two_to_one) = channel(&mut e, 1, 2);
                let (one_from_three, three_to_one) = channel(&mut e, 1, 3);
                let (three_from_two, two_to_three) = channel(&mut e, 3, 2);
                let message = Message::new();
                assert_eq!(e.queued_from(2), 0);
                // Wrap the ring: fill, drain one, refill one.
                for _ in 0..QUEUE_CAPACITY {
                    e.send(2, two_to_one, &message).unwrap();
                }
                e.receive(1, one_from_two).unwrap();
                e.send(2, two_to_one, &message).unwrap();
                e.send(2, two_to_three, &message).unwrap();
                e.send(3, three_to_one, &message).unwrap();
                assert_eq!(e.queued_from(2), QUEUE_CAPACITY + 1);
                assert_eq!(e.queued_from(3), 1);
                assert_eq!(e.queued_from(1), 0);
                // A sender field set by the caller is refused; the engine stamps it.
                let mut forged = Message::new();
                forged.sender_pid = 2;
                assert_eq!(e.send(3, three_to_one, &forged), Err(Error::Invalid));
                assert_eq!(
                    (e.queued_from(2), e.queued_from(3)),
                    (QUEUE_CAPACITY + 1, 1)
                );
                for _ in 0..QUEUE_CAPACITY {
                    e.receive(1, one_from_two).unwrap();
                }
                e.receive(3, three_from_two).unwrap();
                assert_eq!(e.queued_from(2), 0);
                e.receive(1, one_from_three).unwrap();
                assert_eq!(e.queued_from(3), 0);
                assert!(e.check_invariants());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn discard_overwrites_one_sender_and_keeps_the_others_in_order() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut e = Engine::new();
                for pid in [1, 2, 3] {
                    e.register(pid).unwrap();
                }
                let root = e.create_endpoint(1).unwrap();
                let receive = e.derive(1, root, RECV).unwrap();
                let from_two = e.bootstrap_delegate(1, root, 2, SEND).unwrap();
                let from_three = e.bootstrap_delegate(1, root, 3, SEND).unwrap();
                e.close(1, root).unwrap();
                let own = e.create_endpoint(2).unwrap();
                let nodes = e.stats().nodes;
                let mut message = Message::new();
                message.len = 1;
                // Move the head, so that the queue wraps.
                for _ in 0..QUEUE_CAPACITY - 2 {
                    e.send(3, from_three, &message).unwrap();
                    e.receive(1, receive).unwrap();
                }
                for (byte, pid) in [(1, 3), (0xA5, 2), (0xA5, 2), (2, 3), (0xA5, 2)] {
                    message.data[0] = byte;
                    let send = if pid == 2 { from_two } else { from_three };
                    e.send(pid, send, &message).unwrap();
                }
                // A message that carries a capability gives its node back too.
                message.cap_count = 1;
                message.caps[0].handle = own;
                message.caps[0].rights = SEND;
                e.send(2, from_two, &message).unwrap();
                assert_eq!(e.stats().nodes, nodes + 1);
                e.discard_queued_from(2);
                assert_eq!((e.queued_from(2), e.queued_from(3)), (0, 2));
                assert_eq!(e.stats().nodes, nodes);
                assert!(e
                    .endpoints
                    .iter()
                    .flat_map(|endpoint| endpoint.queue.iter())
                    .all(|queued| queued.message.data[0] != 0xA5));
                for byte in [1, 2] {
                    assert_eq!(e.receive(1, receive).unwrap().data[0], byte);
                }
                assert!(matches!(e.receive(1, receive), Err(Error::Again)));
                assert!(e.check_invariants());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

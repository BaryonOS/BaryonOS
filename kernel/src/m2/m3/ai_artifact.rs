//! L01 S1 native activation of the sealed artifact window
//! (ADR-L01-ARTIFACT-MAP-20261127; design
//! `docs/implementation/LOCAL-AI-L01-MODEL-MAPPING.md` sections 4-6; contract
//! `KERNEL-AND-SECURITY-CONTRACT.md` "L01 S1 artifact window").
//!
//! Single CPU, IF=0 under `lock::KERNEL`. Three slots run the same
//! command-interpreter probe: slot 0 is the named system verifier
//! (`ARTIFACT_VERIFY`), slot 1 the named system holder (`ARTIFACT_MAP`) and
//! slot 2 an application principal that never receives an artifact right.
//! The `native-ai-artifact-load` sub-feature adds slot 3, the named system
//! filler (`ARTIFACT_FILL`), which holds no right before a `Filling`
//! generation exists.
//! The kernel fills generations 1 and 2 of a deterministic synthetic artifact
//! (no model bytes). In the load sub-feature, generations 3 to 5 are aborted
//! mid-fill (B F7: filler exit, fault and handle close), and the filler writes
//! generation 6 in ring 3 through `0xA4` and seals it with `0xA5`. The kernel
//! owns the whole script and verdict; probes only execute one command at a
//! time and report raw results. The reference digest is a build-time host
//! SHA-256 of the pattern (the pinned descriptor). The ring-3 verifier hashes
//! the bytes it reads through `artifact_read` itself (sha2 0.10.9) and submits
//! its own digest; the kernel never writes a digest into a probe. Generation 1
//! carries one flipped bit, so its rejection comes from that hash. The
//! verifier is in the trusted computing base (design section 4.4, V2); a
//! synthetic artifact proves the mechanism, not model integrity.
use super::*;
use capability_core::Error;
use kernel_core::artifact::{
    check_manifest, ArtifactError, Binding, Registry, Role, State as Life, READ_CHUNK,
};
use kernel_core::{ARTIFACT_QUOTA, USER_QUOTA};

const ID: u16 = 1;
const PAGES: usize = ARTIFACT_QUOTA;
/// 3,071 full pages plus 8 bytes: the last page has a 4,088-byte zero tail.
pub(super) const LENGTH: u64 = (PAGES as u64 - 1) * PAGE + 8;
const TABLES: usize = 1 + PAGES.div_ceil(512);
const _: () = assert!(LENGTH.div_ceil(PAGE) == PAGES as u64 && LENGTH % 8 == 0);
// Equal is enough: every holder also has private frames, so a charged artifact would exceed the quota.
const _: () = assert!(PAGES >= USER_QUOTA, "the artifact must fill USER_QUOTA");
const BASE: u64 = paging::ARTIFACT_BASE;
const TIMEOUT_TICKS: u64 = if cfg!(feature = "native-ai-artifact-load") {
    // The TEST disk path performs one bounded 128-byte READ per artifact slice.
    1_000_000
} else {
    12_000
};

const VERIFIER: usize = 0;
const HOLDER: usize = 1;
const PEER: usize = 2;
#[cfg(feature = "native-ai-artifact-load")]
const FILLER: usize = 3;
/// Slots and manifest entries; `m3.rs` spawns exactly this many.
pub(super) const SLOTS: usize = if cfg!(feature = "native-ai-artifact-load") {
    4
} else {
    3
};
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    System,
    App,
}
/// Named boot principals. Rights go only to `System` entries; an `App`
/// entry is refused before any capability-engine call (B condition 2).
#[cfg(not(feature = "native-ai-artifact-load"))]
const PRINCIPALS: [(&[u8], Class); SLOTS] = [
    (b"l01-verifier", Class::System),
    (b"l01-holder", Class::System),
    (b"l01-peer", Class::App),
];
#[cfg(feature = "native-ai-artifact-load")]
const PRINCIPALS: [(&[u8], Class); SLOTS] = [
    (b"l01-verifier", Class::System),
    (b"l01-holder", Class::System),
    (b"l01-peer", Class::App),
    (b"l01-filler", Class::System),
];
#[derive(Clone, Copy, PartialEq, Eq)]
enum Right {
    Map,
    Verify,
    /// `0xA4`/`0xA5` exist only in the load sub-feature (K, contract §L01).
    #[cfg(feature = "native-ai-artifact-load")]
    Fill,
}
/// Manifest principal ids: the kernel's name for a manifest entry, recorded at
/// launch and stable across PID and slot (B, R3c wiring condition). Disjoint
/// from every slot index, so a slot used as a key can never match.
const PRINCIPAL_ID: [u64; 4] = [0x4C01_0001, 0x4C01_0002, 0x4C01_0003, 0x4C01_0004];
const _: () = {
    let mut i = 0;
    while i < PRINCIPAL_ID.len() {
        assert!(PRINCIPAL_ID[i] > 0xFF);
        i += 1;
    }
};
/// The artifact rights of the manifest, keyed on the principal id (never the
/// PID or the slot). Checked at manifest load (B C-R3c: one entry per
/// principal, so no principal holds two of MAP, VERIFY and FILL) and the only
/// source of a grant. One FILL grant per generation is the registry's rule.
#[cfg(not(feature = "native-ai-artifact-load"))]
const ARTIFACT_MANIFEST: [(u64, Role); 2] = [
    (PRINCIPAL_ID[VERIFIER], Role::Verify),
    (PRINCIPAL_ID[HOLDER], Role::Map),
];
#[cfg(feature = "native-ai-artifact-load")]
const ARTIFACT_MANIFEST: [(u64, Role); 3] = [
    (PRINCIPAL_ID[VERIFIER], Role::Verify),
    (PRINCIPAL_ID[HOLDER], Role::Map),
    (PRINCIPAL_ID[FILLER], Role::Fill),
];
const fn role(right: Right) -> Role {
    match right {
        Right::Map => Role::Map,
        Right::Verify => Role::Verify,
        #[cfg(feature = "native-ai-artifact-load")]
        Right::Fill => Role::Fill,
    }
}

// Probe command page (DATA). +0..+31 keep their M3 meaning (+16 pattern).
const CMD_SEQ: u64 = 32;
const CMD_NUMBER: u64 = 40;
const CMD_ARGS: u64 = 48;
const DONE_SEQ: u64 = 96;
const RESULT: u64 = 104;
/// The verifier probe's own digest (written by `READALL`, never by the kernel).
const DIGEST: u64 = 0x200;
/// Known-answer input bytes the kernel places in the verifier's DATA page.
const KAT_INPUT: u64 = 0x300;
/// Two 320-byte IPC messages in the filler's DATA page (R3c 2b): the FILL
/// handle as transferred capability, and a control with handle 0.
#[cfg(feature = "native-ai-artifact-load")]
const MSG: u64 = 0x800;
#[cfg(feature = "native-ai-artifact-load")]
const MSG_BAD: u64 = 0xA00;
const OUT: u64 = 0x4002_1000;
// Probe-only commands (>= 0x1000); everything below is a raw `int 0x80`.
const WRITE8: u64 = 0x1000;
const EXEC: u64 = 0x1001;
const LOAD: u64 = 0x1002;
const SCAN: u64 = 0x1003;
const READALL: u64 = 0x1004;
const FILL: u64 = 0x1005;
const COUNTNE: u64 = 0x1006;
const EXIT: u64 = 0x1007;
const PATCHECK: u64 = 0x1008;
const HASH: u64 = 0x1009;
#[cfg(feature = "native-ai-artifact-load")]
const BLOCK_FILLALL: u64 = 0x100B;

const E_INVAL: i64 = -1;
const E_NOSYS: i64 = -2;
const E_FAULT: i64 = -3;
const E_REVOKED: i64 = -10;
const E_STATE: i64 = -30;
const E_INCOMPLETE: i64 = -31;
const E_MISMATCH: i64 = -32;
const E_BUSY: i64 = -33;
const E_NOTMAPPED: i64 = -34;

/// Build-time host SHA-256 of the pattern bytes (`tools/run_ai_artifact.py`).
const REFERENCE: [u8; 32] = hex32(env!("NOS_AI_ARTIFACT_SHA256").as_bytes());
const fn hex32(text: &[u8]) -> [u8; 32] {
    assert!(text.len() == 64, "NOS_AI_ARTIFACT_SHA256 is 64 hex digits");
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = nibble(text[2 * i]) << 4 | nibble(text[2 * i + 1]);
        i += 1;
    }
    out
}
/// FIPS 180-4 SHA-256 known answers: "" and "abc".
const KAT_EMPTY: [u8; 32] =
    hex32(b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
const KAT_ABC: [u8; 32] =
    hex32(b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
/// Generation 1 differs from the pattern in bit 0 of its last word (byte
/// `LENGTH - 8`, past the first 64 KiB read); `tools/run_ai_artifact.py`
/// mirrors it.
const FLIP_WORD: u64 = LENGTH / 8 - 1;
const fn nibble(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => panic!("lowercase hex digest expected"),
    }
}
/// Deterministic synthetic content: little-endian word `i` of the artifact.
const fn pattern(i: u64) -> u64 {
    i.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A_C3C3_3C3C
}

#[derive(Clone, Copy)]
struct Grant {
    pid: u64,
    right: Right,
    /// The engine handle and its object key (`index | generation << 32`):
    /// a grant answers only for exactly this capability object.
    handle: u64,
    key: u64,
    binding: Binding,
}
#[derive(Clone, Copy)]
struct Fault {
    slot: usize,
    pid: u64,
    vector: u64,
    code: u64,
    rip: u64,
    cr2: u64,
}
struct Store {
    registry: Registry,
    grants: [Option<Grant>; 4],
    /// Launch record: `(pid, manifest entry)` of every live process, written
    /// when the kernel launches an entry and cleared when that PID is torn
    /// down. The only source of a process's principal (never its slot).
    launched: [Option<(u64, usize)>; SLOTS],
    /// Test 13, entry != slot: the registry grant count before the holder
    /// entry was relaunched into the peer slot, while that process lives.
    relaunch: Option<u16>,
    /// Next case of a multi-call stage; reset when a stage completes.
    case: usize,
    /// The one process linked to PDPT entry 2, with its binding.
    link: Option<(u64, Binding)>,
    tables: [u64; TABLES],
    stage: u32,
    pending: [Option<u64>; SLOTS],
    seq: u64,
    exits: [Option<(u64, u64)>; SLOTS],
    fault: Option<Fault>,
    free0: usize,
    kernel_tables0: usize,
    handles: [u64; 2],
    /// A previous holder lifetime's handle value, presented after slot reuse.
    stale_handle: u64,
    lifetimes: u64,
    faults: u64,
    unlinks: u64,
    read_plan_pages: usize,
    released: u64,
    /// Holder-owned SEND endpoint for the IPC window-buffer refusal (stage 31).
    ipc_endpoint: u64,
    /// The 32 bytes the last `artifact_verify` call received.
    submitted: [u8; 32],
    /// R3c 2b (B): the filler's FILL handle and SEND endpoint, and the engine
    /// counts every `Filling` refusal must leave unchanged.
    #[cfg(feature = "native-ai-artifact-load")]
    fill: (u64, u64),
    /// Only the launched filler of generation 6 owns this non-delegable READ
    /// capability. The exact extent excludes the image's padded tail bytes.
    #[cfg(feature = "native-ai-artifact-load")]
    block: u64,
    #[cfg(feature = "native-ai-artifact-load")]
    stats0: Option<capability_core::Stats>,
}
static mut STORE: Store = Store {
    registry: match Registry::new(ID) {
        Ok(r) => r,
        Err(_) => panic!("artifact id"),
    },
    grants: [None; 4],
    launched: [None; SLOTS],
    relaunch: None,
    case: 0,
    link: None,
    tables: [0; TABLES],
    stage: 0,
    pending: [None; SLOTS],
    seq: 0,
    exits: [None; SLOTS],
    fault: None,
    free0: 0,
    kernel_tables0: 0,
    handles: [0; 2],
    stale_handle: 0,
    lifetimes: 0,
    faults: 0,
    unlinks: 0,
    read_plan_pages: 0,
    released: 0,
    ipc_endpoint: 0,
    submitted: [0; 32],
    #[cfg(feature = "native-ai-artifact-load")]
    fill: (0, 0),
    #[cfg(feature = "native-ai-artifact-load")]
    block: 0,
    #[cfg(feature = "native-ai-artifact-load")]
    stats0: None,
};
/// Ordered artifact frames; separate from `STORE` so the `artifact_read`
/// copy callback can read it while the registry is mutably borrowed.
static mut FRAMES_OF: [u64; PAGES] = [0; PAGES];
/// Budget + 1 probe output (design test 12); never holds a reservation.
static mut OVER: [u64; PAGES + 1] = [0; PAGES + 1];
/// Kernel bounce page for `artifact_read`: both scratch helpers use the one
/// per-CPU slot and cannot nest, so source and destination take turns.
static mut BOUNCE: [u8; PAGE as usize] = [0; PAGE as usize];

fn store() -> &'static mut Store {
    // SAFETY: Only reached under lock::KERNEL with IF=0 on the single CPU of
    // this profile (compile_error in m3.rs excludes SMP); no reference
    // survives a hook call, and no hook re-enters another.
    unsafe { &mut *ptr::addr_of_mut!(STORE) }
}
fn pages() -> &'static mut [u64; PAGES] {
    // SAFETY: Same serialized single-CPU KERNEL lifetime as `store`; this
    // array is distinct storage and is never aliased by another reference.
    unsafe { &mut *ptr::addr_of_mut!(FRAMES_OF) }
}
fn fail(why: &[u8]) -> ! {
    serial::write(b"AIART:FAIL:");
    serial::write(why);
    serial::write(b"\n");
    serial::exit(0x11)
}
fn require(ok: bool, why: &[u8]) {
    if !ok {
        fail(why);
    }
}
fn pass(marker: &[u8]) {
    serial::write(b"AIART:");
    serial::write(marker);
    serial::write(b":PASS\n");
}
fn put(s: &State, slot: usize, offset: u64, value: u64) {
    write_word(s.processes[slot].physical(DATA + offset), value);
}
fn word(s: &State, slot: usize, offset: u64) -> u64 {
    read_word(s.processes[slot].physical(DATA + offset))
}
fn error(e: Error) -> i64 {
    e.code()
}
fn artifact_error(e: ArtifactError) -> i64 {
    match e {
        ArtifactError::Stale => E_REVOKED,
        ArtifactError::State => E_STATE,
        ArtifactError::Incomplete => E_INCOMPLETE,
        ArtifactError::Mismatch => E_MISMATCH,
        ArtifactError::Busy => E_BUSY,
        ArtifactError::Fault => E_FAULT,
        ArtifactError::Invalid | ArtifactError::Exclusive => E_INVAL,
        ArtifactError::Frames(_) => E_STATE,
    }
}
fn live_state() -> Option<Life> {
    store().registry.artifact().map(|a| a.state())
}
fn sealed_owner(binding: Binding, sealed: bool) -> Owner {
    Owner::Artifact {
        id: binding.id,
        generation: binding.generation,
        sealed,
    }
}

// ---- artifact lifecycle (kernel side) ----

/// Create, reserve, fill, seal and build the shared tables of the next
/// generation. Nothing is linked; the verifier reads before anything maps.
fn create(s: &mut State) -> Binding {
    let binding = create_filling(s);
    let artifact = store().registry.artifact_mut().unwrap();
    // The kernel test fill goes through the same bounded fill counter as the
    // ring-3 filler (R3b, K): `seal` refuses until every byte was written.
    // Chunks are page-aligned multiples of `READ_CHUNK`, so each page is
    // written exactly once; the zeroed tail past `LENGTH` stays zero.
    while artifact.filled() < LENGTH {
        let len = (LENGTH - artifact.filled()).min(READ_CHUNK);
        artifact
            .write(binding, len, |offset, len| {
                let first = offset / PAGE;
                let last = (offset + len).div_ceil(PAGE);
                for index in first..last {
                    paging::physical(pages()[index as usize], |page| {
                        for slot in 0..512u64 {
                            let w = index * 512 + slot;
                            let mut value = if w * 8 < LENGTH { pattern(w) } else { 0 };
                            if binding.generation == 1 && w == FLIP_WORD {
                                value ^= 1;
                            }
                            // SAFETY: Exclusively owned artifact frame in
                            // `Filling`, never identity-mapped or user-visible
                            // yet; aligned in-page word.
                            unsafe { page.cast::<u64>().add(slot as usize).write_volatile(value) };
                        }
                    });
                }
                Ok::<(), ()>(())
            })
            .unwrap_or_else(|_| fail(b"FILL"));
    }
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .seal(s.frames)
        .unwrap_or_else(|_| fail(b"SEAL"));
    sealed_tables(s, binding);
    binding
}

/// Next generation, reserved and `Filling`, with nothing written yet: the
/// kernel test fill or the ring-3 filler (`0xA4`) writes it, never both.
fn create_filling(s: &mut State) -> Binding {
    let binding = store()
        .registry
        .create(LENGTH, REFERENCE)
        .unwrap_or_else(|_| fail(b"CREATE"));
    s.frames
        .allocate_many(sealed_owner(binding, false), pages(), paging::zero_dynamic)
        .unwrap_or_else(|_| fail(b"RESERVE"));
    // An exhausted budget refuses one more page of this generation
    // (before the seal, while the reservation is still `Filling`).
    let mut extra = [0u64; 1];
    require(
        s.frames.allocate_many(
            sealed_owner(binding, false),
            &mut extra,
            paging::zero_dynamic,
        ) == Err(kernel_core::Error::Quota),
        b"BUDGET_FULL",
    );
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .begin_fill()
        .unwrap_or_else(|_| fail(b"BEGIN_FILL"));
    binding
}

/// After `seal`: the shared read-only tables of `binding`, audited, and the
/// exact frame account of the reservation.
fn sealed_tables(s: &mut State, binding: Binding) {
    let (pd, count) = paging::build_artifact_tables(
        s.frames,
        binding.id,
        binding.generation,
        pages(),
        &mut store().tables,
    )
    .unwrap_or_else(|_| fail(b"TABLES"));
    require(count == TABLES && pd == store().tables[0], b"TABLE_COUNT");
    paging::audit_artifact_tables(
        s.frames,
        binding.id,
        binding.generation,
        &store().tables,
        pages(),
    );
    // Reservation-local account (K n1 on #822): exactly the generation's own
    // frames, whatever other processes allocated since `create_filling`.
    require(
        s.frames.artifact_frames(binding.id, binding.generation) == PAGES,
        b"RESERVE_ACCOUNT",
    );
    print_number(b"AIART:GENERATION:", u64::from(binding.generation));
    print_number(b"AIART:PAGES:", PAGES as u64);
    print_number(b"AIART:TABLES:", TABLES as u64);
    print_number(b"AIART:LENGTH:", LENGTH);
    pass(b"FILL_SEAL");
}

/// Release with zero links, free tables and frames through the zeroing
/// path, prove every frame zero, then retire the generation.
fn release(s: &mut State) {
    require(store().link.is_none(), b"RELEASE_LINKED");
    let binding = store().registry.artifact().unwrap().binding();
    // A never-sealed generation (`Filling`, or `Released` by a fill abort)
    // has unsealed owners and no tables; only `sealed_tables` sets them.
    let sealed = store().tables[0] != 0;
    let tables = if sealed { TABLES } else { 0 };
    let before = s.free_count();
    // B F7: a fill abort already moved it to `Released` in the hook.
    if live_state() != Some(Life::Released) {
        store()
            .registry
            .artifact_mut()
            .unwrap()
            .release()
            .unwrap_or_else(|_| fail(b"RELEASE"));
    }
    if sealed {
        paging::free_artifact_tables(s.frames, &store().tables, pages());
    }
    for &pa in pages().iter() {
        s.frames
            .free(pa, sealed_owner(binding, sealed), paging::zero_dynamic)
            .unwrap_or_else(|_| fail(b"FREE_FRAME"));
    }
    let mut zero = 0u64;
    for &pa in pages().iter() {
        let clean = paging::physical_read(pa, |page| {
            // SAFETY: Freed frame read through the RO/NX scratch alias only;
            // aligned words inside one page; nothing can map it meanwhile.
            (0..512).all(|i| unsafe { page.cast::<u64>().add(i).read_volatile() } == 0)
        });
        zero += u64::from(clean);
    }
    require(zero == PAGES as u64, b"ZERO_PAGES");
    require(
        s.free_count() - before == PAGES + tables,
        b"RELEASE_ACCOUNT",
    );
    store()
        .registry
        .retire(s.frames)
        .unwrap_or_else(|_| fail(b"RETIRE"));
    store().tables = [0; TABLES];
    store().released += 1;
    print_number(b"AIART:RELEASED_GENERATION:", u64::from(binding.generation));
    print_number(b"AIART:ZERO_PAGES:", zero);
}

// ---- principals and grants ----

/// Record that the kernel launched manifest `entry` as the process in `slot`
/// (this fixture launches and relaunches entry `e` into slot `e`).
fn register(s: &State, slot: usize, entry: usize) {
    let pid = s.processes[slot].pid;
    m4::engine()
        .register(pid)
        .unwrap_or_else(|_| fail(b"REGISTER"));
    let st = store();
    require(
        st.launched
            .iter()
            .flatten()
            .all(|&(p, e)| p != pid && e != entry),
        b"LAUNCH_RECORD",
    );
    let free = st
        .launched
        .iter_mut()
        .find(|r| r.is_none())
        .unwrap_or_else(|| fail(b"LAUNCH_TABLE"));
    *free = Some((pid, entry));
    st.lifetimes += 1;
}
/// The manifest entry the kernel launched as `pid`, if it is live.
fn entry_of(pid: u64) -> Option<usize> {
    store()
        .launched
        .iter()
        .flatten()
        .find(|r| r.0 == pid)
        .map(|r| r.1)
}
/// Manifest grant: only a launched, named `System` principal, never an `App`
/// one, and only the one right the manifest gives that principal. Every
/// refusal, including the registry's, happens before the engine is touched.
fn grant(s: &State, slot: usize, right: Right) -> Result<u64, ()> {
    let pid = s.processes[slot].pid;
    let entry = entry_of(pid).ok_or(())?;
    let principal = PRINCIPAL_ID[entry];
    if PRINCIPALS[entry].1 != Class::System
        || !ARTIFACT_MANIFEST.contains(&(principal, role(right)))
    {
        return Err(());
    }
    // The registry is keyed on the launch-recorded principal id, never the
    // PID or the slot.
    let registry = &mut store().registry;
    let binding = match right {
        #[cfg(feature = "native-ai-artifact-load")]
        Right::Fill => registry.grant_fill(principal),
        _ => registry.grant(principal),
    }
    .map_err(|_| ())?;
    let engine = m4::engine();
    let handle = match right {
        Right::Map => engine.create_artifact_map(pid),
        Right::Verify => engine.create_artifact_verify(pid),
        #[cfg(feature = "native-ai-artifact-load")]
        Right::Fill => engine.create_artifact_fill(pid),
    }
    .unwrap_or_else(|_| fail(b"GRANT_ENGINE"));
    let key = check(pid, handle, right).unwrap_or_else(|_| fail(b"GRANT_KEY"));
    let free = store()
        .grants
        .iter_mut()
        .find(|g| g.is_none())
        .unwrap_or_else(|| fail(b"GRANT_TABLE"));
    *free = Some(Grant {
        pid,
        right,
        handle,
        key,
        binding,
    });
    Ok(handle)
}
fn grant_of(pid: u64, right: Right) -> Option<Grant> {
    store()
        .grants
        .iter()
        .flatten()
        .find(|g| g.pid == pid && g.right == right)
        .copied()
}

// ---- syscalls 0xA0-0xAF ----

/// Rights through the capability engine, then the handle's binding to the
/// live generation. Returns the binding; nothing changes on refusal.
fn check(pid: u64, handle: u64, right: Right) -> Result<u64, Error> {
    let engine = m4::engine();
    match right {
        Right::Map => engine.check_artifact_map(pid, handle),
        Right::Verify => engine.check_artifact_verify(pid, handle),
        #[cfg(feature = "native-ai-artifact-load")]
        Right::Fill => engine.check_artifact_fill(pid, handle),
    }
}
/// The engine check comes first, before any registry or artifact access
/// (B condition 6), and the binding comes only from the grant recorded for
/// that exact capability object, never from caller arguments (condition 7).
fn authorize(pid: u64, handle: u64, right: Right) -> Result<Binding, i64> {
    let key = check(pid, handle, right).map_err(error)?;
    let grant = grant_of(pid, right)
        .filter(|g| g.key == key)
        .ok_or(E_REVOKED)?;
    match store().registry.artifact() {
        Some(a) if a.binding() == grant.binding => Ok(grant.binding),
        _ => Err(E_REVOKED),
    }
}

pub(super) fn syscall(s: &mut State, slot: usize, number: u64, a: [u64; 6]) -> (i64, u64) {
    let result = match number {
        0xA0 => map(s, slot, a),
        0xA1 => verify(s, slot, a),
        0xA2 => read(s, slot, a),
        0xA3 => unmap(s, slot, a),
        #[cfg(feature = "native-ai-artifact-load")]
        0xA4 => fill_write(s, slot, a),
        #[cfg(feature = "native-ai-artifact-load")]
        0xA5 => fill_seal(s, slot, a),
        _ => Err(E_NOSYS),
    };
    match result {
        Ok(rdx) => (0, rdx),
        Err(code) => (code, 0),
    }
}

fn map(s: &mut State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    if a[2] != 16 || a[3..].iter().any(|x| *x != 0) {
        return Err(E_INVAL);
    }
    let pid = s.processes[slot].pid;
    let binding = authorize(pid, a[0], Right::Map)?;
    let plan = m4::plan(s, slot, a[1], 16, true).map_err(error)?;
    if live_state() != Some(Life::Verified) {
        return Err(E_STATE);
    }
    let paging = s.processes[slot].paging.as_mut().unwrap();
    if paging.artifact_entry() != 0 || store().link.is_some() {
        return Err(E_BUSY);
    }
    let length = store()
        .registry
        .artifact_mut()
        .unwrap()
        .link(binding)
        .map_err(artifact_error)?;
    require(paging.link_artifact(store().tables[0]), b"LINK");
    store().link = Some((pid, binding));
    let mut bytes = [0u8; 320];
    bytes[..8].copy_from_slice(&BASE.to_le_bytes());
    bytes[8..16].copy_from_slice(&length.to_le_bytes());
    m4::write_plan(&plan, &bytes);
    print_number(
        b"AIART:LINK:LINKS:",
        u64::from(store().registry.artifact().unwrap().links()),
    );
    Ok(0)
}

fn verify(s: &mut State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    if a[2] != 32 || a[3..].iter().any(|x| *x != 0) {
        return Err(E_INVAL);
    }
    let pid = s.processes[slot].pid;
    let binding = authorize(pid, a[0], Right::Verify)?;
    let plan = m4::plan(s, slot, a[1], 32, false).map_err(error)?;
    let bytes = m4::read_plan(&plan);
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&bytes[..32]);
    store().submitted = digest;
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .verify(binding, &digest)
        .map_err(artifact_error)?;
    pass(b"VERIFIED");
    Ok(0)
}

fn read(s: &mut State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    let length = a[2];
    if !(1..=kernel_core::user::ARTIFACT_READ_MAX).contains(&length)
        || a[3..].iter().any(|x| *x != 0)
    {
        return Err(E_INVAL);
    }
    let pid = s.processes[slot].pid;
    let binding = authorize(pid, a[0], Right::Verify)?;
    let p = &s.processes[slot];
    let frames = &*s.frames;
    let plan = user::artifact_read_plan(a[1], length, pid, |va| {
        let (physical, writable, _, user) = p.paging.as_ref()?.permissions(va)?;
        let page = physical & !(PAGE - 1);
        let Owner::User(owner, _) = frames.owner(page).ok()? else {
            return None;
        };
        Some(user::PageAccess {
            physical: page,
            owner,
            user,
            writable,
        })
    })
    .map_err(|_| E_FAULT)?;
    store().read_plan_pages = plan.count;
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .read(binding, length, |offset, n| copy_out(&plan, offset, n))
        .map_err(artifact_error)
}

/// Copy artifact bytes `[offset, offset + n)` into the prevalidated caller
/// pages of `plan` (n never exceeds the planned length). Infallible after
/// the plan: every destination page was checked user/owned/writable first.
fn copy_out(plan: &user::ArtifactReadPlan, offset: u64, n: u64) -> Result<(), ()> {
    // SAFETY: Same serialized single-CPU lifetime as `store`; the bounce page
    // is used only inside this call and never aliased.
    let bounce = unsafe { &mut *ptr::addr_of_mut!(BOUNCE) };
    let mut source = offset;
    let mut left = n as usize;
    for chunk in &plan.chunks[..plan.count] {
        if left == 0 {
            break;
        }
        let take = chunk.length.min(left);
        let mut filled = 0;
        while filled < take {
            let index = (source / PAGE) as usize;
            let within = (source % PAGE) as usize;
            let part = (PAGE as usize - within).min(take - filled);
            paging::physical_read(pages()[index], |page| {
                for i in 0..part {
                    // SAFETY: Sealed artifact frame through the RO/NX scratch
                    // alias; byte inside the page; no writer exists.
                    bounce[filled + i] = unsafe { page.add(within + i).read_volatile() };
                }
            });
            filled += part;
            source += part as u64;
        }
        paging::physical(chunk.physical, |dest| {
            for (i, byte) in bounce[..take].iter().enumerate() {
                // SAFETY: Planned caller-owned writable page and in-page range;
                // IF=0, one thread, no shared memory or DMA for this frame.
                unsafe { dest.add(chunk.offset + i).write_volatile(*byte) };
            }
        });
        left -= take;
    }
    Ok(())
}

/// `0xA4 artifact_write(handle, src, len)`: FILL right first, then the
/// arguments (`a[3..6] == 0`), then the whole source plan before any byte is
/// copied at the kernel-held fill counter. No clamping, no partial write.
#[cfg(feature = "native-ai-artifact-load")]
fn fill_write(s: &mut State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    let pid = s.processes[slot].pid;
    let binding = authorize(pid, a[0], Right::Fill)?;
    let length = a[2];
    if !(1..=kernel_core::user::ARTIFACT_READ_MAX).contains(&length)
        || a[3..].iter().any(|x| *x != 0)
    {
        return Err(E_INVAL);
    }
    let p = &s.processes[slot];
    let frames = &*s.frames;
    let plan = user::artifact_write_plan(a[1], length, pid, |va| {
        let (physical, writable, _, user) = p.paging.as_ref()?.permissions(va)?;
        let page = physical & !(PAGE - 1);
        let Owner::User(owner, _) = frames.owner(page).ok()? else {
            return None;
        };
        Some(user::PageAccess {
            physical: page,
            owner,
            user,
            writable,
        })
    })
    .map_err(|_| E_FAULT)?;
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .write(binding, length, |offset, n| copy_in(&plan, offset, n))
        .map_err(artifact_error)
}

/// Copy `n` bytes from the prevalidated filler pages of `plan` into the
/// `Filling` frames at `[offset, offset + n)`. Infallible after the plan.
#[cfg(feature = "native-ai-artifact-load")]
fn copy_in(plan: &user::ArtifactReadPlan, offset: u64, n: u64) -> Result<(), ()> {
    // SAFETY: Same serialized single-CPU lifetime as `store`; the bounce page
    // is used only inside this call and never aliased.
    let bounce = unsafe { &mut *ptr::addr_of_mut!(BOUNCE) };
    let mut dest = offset;
    let mut left = n as usize;
    for chunk in &plan.chunks[..plan.count] {
        if left == 0 {
            break;
        }
        let take = chunk.length.min(left);
        // `artifact_write_plan` never builds a chunk past its page (K n2).
        debug_assert!(chunk.offset + chunk.length <= PAGE as usize);
        paging::physical_read(chunk.physical, |src| {
            for (i, byte) in bounce[..take].iter_mut().enumerate() {
                // SAFETY: Planned filler-owned user page and in-page range;
                // IF=0, one thread; the kernel only reads it.
                *byte = unsafe { src.add(chunk.offset + i).read_volatile() };
            }
        });
        let mut done = 0;
        while done < take {
            let index = (dest / PAGE) as usize;
            let within = (dest % PAGE) as usize;
            let part = (PAGE as usize - within).min(take - done);
            paging::physical(pages()[index], |page| {
                for i in 0..part {
                    // SAFETY: Exclusively owned artifact frame in `Filling`,
                    // never user-visible or a DMA target; byte inside the page.
                    unsafe { page.add(within + i).write_volatile(bounce[done + i]) };
                }
            });
            done += part;
            dest += part as u64;
        }
        left -= take;
    }
    Ok(())
}

/// `0xA5 artifact_seal(handle)`: FILL right first, then `a[1..6] == 0`, then
/// `Artifact::seal` (`Incomplete` until every byte was written), and only
/// then the shared read-only tables. Never automatic.
#[cfg(feature = "native-ai-artifact-load")]
fn fill_seal(s: &mut State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    let binding = authorize(s.processes[slot].pid, a[0], Right::Fill)?;
    if a[1..].iter().any(|x| *x != 0) {
        return Err(E_INVAL);
    }
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .seal(s.frames)
        .map_err(artifact_error)?;
    sealed_tables(s, binding);
    Ok(0)
}

fn unmap(s: &mut State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    if a[1..].iter().any(|x| *x != 0) {
        return Err(E_INVAL);
    }
    let pid = s.processes[slot].pid;
    let binding = authorize(pid, a[0], Right::Map)?;
    let paging = s.processes[slot].paging.as_mut().unwrap();
    if paging.artifact_entry() == 0 {
        return Err(E_NOTMAPPED);
    }
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .unlink(binding)
        .map_err(artifact_error)?;
    require(paging.unlink_artifact(), b"UNLINK");
    require(store().link.map(|l| l.0) == Some(pid), b"UNLINK_OWNER");
    store().link = None;
    store().unlinks += 1;
    print_number(
        b"AIART:UNMAP:LINKS:",
        u64::from(store().registry.artifact().unwrap().links()),
    );
    Ok(0)
}

// ---- lifecycle hooks from m3 ----

/// After `cap_close`/`cap_revoke` (K review of #703): a grant whose handle no
/// longer names its object is dropped, and a link it held is unlinked first,
/// so a closed `ARTIFACT_MAP` handle never leaves the window mapped.
pub(super) fn after_close(s: &mut State, slot: usize) {
    let pid = s.processes[slot].pid;
    for index in 0..store().grants.len() {
        let Some(g) = store().grants[index] else {
            continue;
        };
        if g.pid != pid {
            continue;
        }
        let live = check(pid, g.handle, g.right);
        if live == Ok(g.key) {
            continue;
        }
        if g.right == Right::Map && store().link.map(|l| l.0) == Some(pid) {
            let paging = s.processes[slot].paging.as_mut().unwrap();
            require(paging.unlink_artifact(), b"CLOSE_UNLINK");
            store()
                .registry
                .artifact_mut()
                .unwrap()
                .unlink(g.binding)
                .unwrap_or_else(|_| fail(b"CLOSE_COUNT"));
            store().link = None;
            store().unlinks += 1;
            print_number(b"AIART:UNLINK:CAUSE=CLOSE:LINKS:", u64::from(links()));
        }
        store()
            .registry
            .drop_grant(g.binding)
            .unwrap_or_else(|_| fail(b"CLOSE_DROP_GRANT"));
        store().grants[index] = None;
        if role(g.right) == Role::Fill {
            abort_fill(b"AIART:FILL_ABORT:CAUSE=CLOSE:FILLED:");
        }
    }
}

/// B F7: the single FILL grant of a `Filling` generation is gone (exit, fault
/// or close), so the partial fill is abandoned for good. No second FILL grant
/// exists for this generation, so it can never complete. `Released` now;
/// `detach` holds no frames, so the next script step frees and zeroes them
/// through `release`. A generation already sealed is left alone.
fn abort_fill(label: &[u8]) {
    if live_state() != Some(Life::Filling) {
        return;
    }
    let artifact = store().registry.artifact_mut().unwrap();
    let filled = artifact.filled();
    artifact.release().unwrap_or_else(|_| fail(b"FILL_ABORT"));
    print_number(label, filled);
}

/// Called by `cleanup` before `retire_authority` and `Paging::destroy`: a
/// remaining link is unlinked (entry cleared, count decremented) and every
/// artifact grant of the PID is dropped, so no stale binding survives it.
pub(super) fn detach(pid: u64, address: &mut Paging) {
    if address.artifact_entry() != 0 {
        let Some((owner, binding)) = store().link else {
            fail(b"DETACH_UNRECORDED_LINK");
        };
        require(owner == pid, b"DETACH_OWNER");
        require(address.unlink_artifact(), b"DETACH_UNLINK");
        store()
            .registry
            .artifact_mut()
            .unwrap()
            .unlink(binding)
            .unwrap_or_else(|_| fail(b"DETACH_COUNT"));
        store().link = None;
        store().unlinks += 1;
        let cause = if store().fault.is_some_and(|f| f.pid == pid) {
            &b"AIART:UNLINK:CAUSE=FAULT:LINKS:"[..]
        } else {
            &b"AIART:UNLINK:CAUSE=EXIT:LINKS:"[..]
        };
        print_number(
            cause,
            u64::from(store().registry.artifact().unwrap().links()),
        );
    }
    require(address.artifact_entry() == 0, b"DETACH_ENTRY");
    let fault = store().fault.is_some_and(|f| f.pid == pid);
    let mut fill = false;
    // One borrow of the store; `grants` and `registry` are disjoint fields.
    let st = store();
    for record in st.launched.iter_mut() {
        if record.is_some_and(|r| r.0 == pid) {
            *record = None;
        }
    }
    for entry in st.grants.iter_mut() {
        if let Some(g) = *entry {
            if g.pid == pid {
                st.registry
                    .drop_grant(g.binding)
                    .unwrap_or_else(|_| fail(b"DROP_GRANT"));
                *entry = None;
                fill |= role(g.right) == Role::Fill;
            }
        }
    }
    if fill {
        abort_fill(if fault {
            b"AIART:FILL_ABORT:CAUSE=FAULT:FILLED:"
        } else {
            b"AIART:FILL_ABORT:CAUSE=EXIT:FILLED:"
        });
    }
}

/// `audit_process` extension: PDPT entry 2 is zero, or exactly the shared
/// directory linked for this PID while the artifact is `Verified`.
pub(super) fn audit_window(pid: u64, tables: &Paging) {
    let entry = tables.artifact_entry();
    if entry == 0 {
        return;
    }
    assert_eq!(entry & paging::DIRTY, 0);
    assert_eq!(
        entry & !paging::ACCESSED,
        store().tables[0] | paging::ARTIFACT_LINK_FLAGS
    );
    assert_eq!(store().link.map(|l| l.0), Some(pid));
    assert_eq!(live_state(), Some(Life::Verified));
    assert!(grant_of(pid, Right::Map).is_some());
}

pub(super) fn observe_exit(s: &mut State, slot: usize, _counter: u64) {
    store().exits[slot] = Some((s.processes[slot].pid, s.last_event.code));
}

pub(super) fn observe_fault(s: &mut State, slot: usize, _context: &[u64; 22], _counter: u64) {
    require(store().fault.is_none(), b"SECOND_FAULT");
    store().fault = Some(Fault {
        slot,
        pid: s.processes[slot].pid,
        vector: s.last_event.vector,
        code: s.last_event.code,
        rip: s.last_event.rip,
        cr2: s.last_event.cr2,
    });
    store().faults += 1;
}

// ---- probe commands ----

/// Issue `number(args)` to `slot` once, then return its five result words
/// when the probe has executed it. `None` while it is still pending.
fn run(s: &mut State, slot: usize, number: u64, args: [u64; 6]) -> Option<[u64; 5]> {
    let st = store();
    match st.pending[slot] {
        None => {
            require(s.processes[slot].status != Status::Dead, b"COMMAND_TO_DEAD");
            st.seq += 1;
            put(s, slot, CMD_NUMBER, number);
            for (i, value) in args.iter().enumerate() {
                put(s, slot, CMD_ARGS + 8 * i as u64, *value);
            }
            put(s, slot, CMD_SEQ, st.seq);
            st.pending[slot] = Some(st.seq);
            None
        }
        Some(seq) => {
            if s.processes[slot].status == Status::Dead {
                fail(b"PROBE_DIED");
            }
            if word(s, slot, DONE_SEQ) != seq {
                return None;
            }
            st.pending[slot] = None;
            let mut r = [0u64; 5];
            for (i, value) in r.iter_mut().enumerate() {
                *value = word(s, slot, RESULT + 8 * i as u64);
            }
            Some(r)
        }
    }
}
/// A command whose only acceptable outcome is the death of `slot`.
fn run_fatal(s: &mut State, slot: usize, number: u64, args: [u64; 6]) -> bool {
    let st = store();
    match st.pending[slot] {
        None => {
            let _ = run(s, slot, number, args);
            false
        }
        Some(_) => {
            if s.processes[slot].status != Status::Dead {
                return false;
            }
            st.pending[slot] = None;
            true
        }
    }
}
fn rax(r: [u64; 5]) -> i64 {
    r[0] as i64
}
fn expect(r: [u64; 5], code: i64, why: &[u8]) {
    if rax(r) != code {
        print_number(b"AIART:UNEXPECTED_RAX_NEG:", rax(r).unsigned_abs());
        fail(why);
    }
}
fn take_fault(slot: usize, code: u64, cr2: u64, why: &[u8]) {
    let Some(f) = store().fault.take() else {
        fail(why);
    };
    require(
        f.slot == slot && f.vector == 14 && f.code == code && f.cr2 == cr2,
        why,
    );
    if code & 16 != 0 {
        require(f.rip == cr2, why);
    }
    print_number(b"AIART:FAULT:VECTOR:", f.vector);
    print_number(b"AIART:FAULT:CODE:", f.code);
    print_number(b"AIART:FAULT:CR2:", f.cr2);
}
fn take_exit(slot: usize, why: &[u8]) {
    let Some((_, code)) = store().exits[slot].take() else {
        fail(why);
    };
    require(code == 0, why);
}
fn respawn(s: &mut State, slot: usize) {
    launch(s, slot, slot);
}
/// Launch manifest `entry` as a new process in the dead `slot` (every slot
/// runs the same probe image, so any entry fits any slot).
fn launch(s: &mut State, slot: usize, entry: usize) {
    require(s.processes[slot].status == Status::Dead, b"RESPAWN_LIVE");
    s.fault = false;
    s.exited = false;
    s.spawn_process(slot);
    register(s, slot, entry);
}
fn print_digest(prefix: &[u8], digest: &[u8; 32]) {
    serial::write(prefix);
    for byte in digest {
        let hex = b"0123456789abcdef";
        serial::write(&[hex[usize::from(byte >> 4)], hex[usize::from(byte & 15)]]);
    }
    serial::write(b"\n");
}
/// The probe's `HASH` result words as the 32 digest bytes.
fn digest_of(r: [u64; 5]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (chunk, word) in out.chunks_exact_mut(8).zip(&r[1..]) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    out
}
fn entry2(s: &State, slot: usize) -> u64 {
    s.processes[slot].paging.as_ref().unwrap().artifact_entry()
}
fn cursor() -> u64 {
    store().registry.artifact().map_or(u64::MAX, |a| a.cursor())
}
fn links() -> u16 {
    store().registry.artifact().map_or(0, |a| a.links())
}
/// R3c 2b (A): every call must be refused with the engine's `Type` code,
/// i.e. the right is checked before any argument. True when all ran.
#[cfg(feature = "native-ai-artifact-load")]
fn refuse_all(s: &mut State, slot: usize, cases: &[(u64, [u64; 6])], why: &[u8]) -> bool {
    while let Some(&(number, args)) = cases.get(store().case) {
        let Some(r) = run(s, slot, number, args) else {
            return false;
        };
        expect(r, Error::Type.code(), why);
        store().case += 1;
    }
    true
}
/// Arguments that are malformed for `artifact_write`/`artifact_seal` and
/// would fail EINVAL or EFAULT if the right were checked after them.
#[cfg(feature = "native-ai-artifact-load")]
fn fill_cases(handle: u64) -> [(u64, [u64; 6]); 9] {
    let max = kernel_core::user::ARTIFACT_READ_MAX;
    [
        (0xA4, [handle, DATA, 64, 0, 0, 0]),
        (0xA4, [handle, DATA, 0, 0, 0, 0]),
        (0xA4, [handle, DATA, max + 1, 0, 0, 0]),
        (0xA4, [handle, DATA, 64, 1, 0, 0]),
        (0xA4, [handle, 0, 64, 0, 0, 0]),
        (0xA4, [handle, BASE, 64, 0, 0, 0]),
        (0xA5, [handle, 0, 0, 0, 0, 0]),
        (0xA5, [handle, 1, 0, 0, 0, 0]),
        (0xA5, [handle, 0, 0, 0, 0, u64::MAX]),
    ]
}
#[cfg(feature = "native-ai-artifact-load")]
fn fill_refused_state() {
    let a = store().registry.artifact().unwrap();
    require(
        a.state() == Life::Verified && a.filled() == LENGTH && a.cursor() == LENGTH,
        b"FILL_REFUSAL_STATE",
    );
}
/// R3c 2b (B): run `(slot, number, args, expected rax)` cases against the
/// `Filling` generation; after each one nothing was written, read, mapped or
/// added to the engine. True when all ran.
#[cfg(feature = "native-ai-artifact-load")]
fn filling_cases(s: &mut State, cases: &[(usize, u64, [u64; 6], i64)], why: &[u8]) -> bool {
    while let Some(&(slot, number, args, code)) = cases.get(store().case) {
        let Some(r) = run(s, slot, number, args) else {
            return false;
        };
        expect(r, code, why);
        let a = store().registry.artifact().unwrap();
        require(
            a.state() == Life::Filling
                && a.filled() == 0
                && a.cursor() == 0
                && links() == 0
                && store().link.is_none()
                && Some(m4::engine().stats()) == store().stats0,
            why,
        );
        for slot in 0..SLOTS {
            require(
                s.processes[slot].status == Status::Dead || entry2(s, slot) == 0,
                why,
            );
        }
        store().case += 1;
    }
    true
}
/// A 320-byte send message transferring `handle` with `ARTIFACT_FILL`, written
/// word by word into the filler's DATA page at offset `at`.
#[cfg(feature = "native-ai-artifact-load")]
fn transfer_message(s: &State, at: u64, handle: u64) {
    for i in 0..40 {
        put(s, FILLER, at + 8 * i, 0);
    }
    // len 0 (low half) and cap_count 1 (high half) of the word at +16.
    put(s, FILLER, at + 16, 1 << 32);
    put(s, FILLER, at + 32, handle);
    put(s, FILLER, at + 40, capability_core::ARTIFACT_FILL);
}
/// R3c 2b (C): `(slot, number, args, expected rax)` cases in order. True when
/// all ran.
#[cfg(feature = "native-ai-artifact-load")]
fn expect_all(s: &mut State, cases: &[(usize, u64, [u64; 6], i64)], why: &[u8]) -> bool {
    while let Some(&(slot, number, args, code)) = cases.get(store().case) {
        let Some(r) = run(s, slot, number, args) else {
            return false;
        };
        expect(r, code, why);
        store().case += 1;
    }
    true
}
/// B F7: generation `generation`, `Filling`, with its FILL grant to the live
/// filler and nothing else.
#[cfg(feature = "native-ai-artifact-load")]
fn next_filling(s: &mut State, generation: u32) {
    let binding = create_filling(s);
    require(binding.generation == generation, b"NEXT_GENERATION");
    store().fill.0 = grant(s, FILLER, Right::Fill).unwrap_or_else(|_| fail(b"NEXT_FILL_GRANT"));
}
/// One accepted, non-zero 64-byte chunk from the filler's DATA page: the
/// kernel places known words there, and they must be the generation's first
/// bytes afterwards, so the later zeroing check is not vacuous.
#[cfg(feature = "native-ai-artifact-load")]
fn fill_chunk(s: &mut State, handle: u64, why: &[u8]) -> bool {
    if store().pending[FILLER].is_none() {
        for i in 0..8 {
            put(s, FILLER, MSG + 8 * i, pattern(i));
        }
    }
    let Some(r) = run(s, FILLER, 0xA4, [handle, DATA + MSG, 64, 0, 0, 0]) else {
        return false;
    };
    expect(r, 0, why);
    let a = store().registry.artifact().unwrap();
    require(
        r[1] == 64 && a.state() == Life::Filling && a.filled() == 64 && a.cursor() == 0,
        why,
    );
    let copied = paging::physical_read(pages()[0], |page| {
        // SAFETY: `Filling` artifact frame read through the RO/NX scratch
        // alias; aligned words inside one page; IF=0, no writer meanwhile.
        (0..8).all(|i| unsafe { page.cast::<u64>().add(i).read_volatile() } == pattern(i as u64))
    });
    require(copied, why);
    true
}
/// After a fill abort, before the scrub: `Released` by the hook, the chunk
/// still counted, no link, and `grants` grants left.
#[cfg(feature = "native-ai-artifact-load")]
fn aborted(grants: u16, why: &[u8]) {
    let a = store().registry.artifact().unwrap();
    require(
        a.state() == Life::Released
            && a.filled() == 64
            && a.links() == 0
            && store().link.is_none()
            && store().registry.grants() == grants,
        why,
    );
}
/// No resumed partial fill: the filler principal, live in its slot, gets no
/// second FILL grant for the aborted generation, refused before the engine.
#[cfg(feature = "native-ai-artifact-load")]
fn no_refill(s: &State, why: &[u8]) {
    require(
        engine_unchanged(|| grant(s, FILLER, Right::Fill)) == Err(()),
        why,
    );
}
fn engine_unchanged<T>(f: impl FnOnce() -> T) -> T {
    let before = m4::engine().stats();
    let value = f();
    require(m4::engine().stats() == before, b"ENGINE_CHANGED");
    value
}

// ---- manifest ----

pub(super) fn manifest(s: &mut State) {
    require(
        s.amount == SLOTS && !s.fault && !s.exited && !s.unexpected,
        b"MANIFEST_STATE",
    );
    require(
        s.processes[..SLOTS]
            .iter()
            .all(|p| p.status != Status::Dead),
        b"MANIFEST_PROCESSES",
    );
    // Frame baseline before the artifact exists: free frames plus every
    // frame the live processes can still release.
    let releasable: usize = s.processes[..SLOTS]
        .iter()
        .map(|p| p.count + p.kernel_frames.len() + p.paging.as_ref().unwrap().owned_table_count())
        .sum();
    store().free0 = s.free_count() + releasable;
    store().kernel_tables0 = s.kernel.owned_table_count();
    // B C-R3c: no principal holds two of MAP, VERIFY and FILL.
    require(
        check_manifest(&ARTIFACT_MANIFEST).is_ok(),
        b"MANIFEST_EXCLUSIVE",
    );
    for slot in 0..SLOTS {
        register(s, slot, slot);
    }
    // Design test 12: budget + 1 fails closed with no frame taken.
    let before = s.free_count();
    // SAFETY: Same serialized single-CPU KERNEL lifetime as `store`.
    let over = unsafe { &mut *ptr::addr_of_mut!(OVER) };
    let probe = Binding {
        id: ID,
        generation: 1,
        length: LENGTH,
    };
    require(
        s.frames
            .allocate_many(sealed_owner(probe, false), over, paging::zero_dynamic)
            == Err(kernel_core::Error::Quota)
            && s.free_count() == before,
        b"BUDGET_PLUS_ONE",
    );
    pass(b"BUDGET_PLUS_ONE");
    let binding = create(s);
    require(binding.generation == 1, b"FIRST_GENERATION");
    // B condition 2: an application principal never receives either right,
    // and the refusal happens before the capability engine is touched.
    for right in [Right::Map, Right::Verify] {
        require(
            engine_unchanged(|| grant(s, PEER, right)) == Err(()),
            b"APP_GRANT",
        );
    }
    // K (R3c slice 1): a system principal without that manifest entry gets
    // neither right natively, also before any engine mutation.
    for (slot, right) in [(VERIFIER, Right::Map), (HOLDER, Right::Verify)] {
        require(
            engine_unchanged(|| grant(s, slot, right)) == Err(()),
            b"MEMBERSHIP_GRANT",
        );
    }
    pass(b"APP_GRANT_REFUSED");
    store().handles[0] = grant(s, VERIFIER, Right::Verify).unwrap();
    // B condition 1 natively: the verifier cannot also obtain ARTIFACT_MAP.
    let verifier = s.processes[VERIFIER].pid;
    require(
        engine_unchanged(|| m4::engine().create_artifact_map(verifier)) == Err(Error::Access),
        b"DUAL_RIGHT",
    );
    pass(b"DUAL_RIGHT_REFUSED");
    store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
    require(store().registry.grants() == 2, b"GRANT_COUNT");
    for slot in 0..SLOTS {
        require(entry2(s, slot) == 0, b"MANIFEST_ENTRY2");
    }
    s.audit();
    print_digest(b"AIART:DIGEST:REFERENCE:", &REFERENCE);
    pass(b"MANIFEST");
}

// ---- script ----

pub(super) fn poll(s: &mut State) {
    require(
        s.ticks < TIMEOUT_TICKS && !s.unexpected,
        b"TIMEOUT_OR_UNEXPECTED",
    );
    if s.fault {
        require(store().fault.is_some(), b"UNOBSERVED_FAULT");
    }
    loop {
        if !step(s) {
            return;
        }
        store().stage += 1;
        store().case = 0;
    }
}

/// One script stage; true when it completed. Every stage names the design §5
/// test it covers.
fn step(s: &mut State) -> bool {
    let v = store().handles[0];
    let h = store().handles[1];
    match store().stage {
        // FIPS 180-4 known answers for the verifier's own SHA-256 path: the
        // probe hashes, the kernel alone holds the expected digests.
        0 => {
            let Some(r) = run(s, VERIFIER, HASH, [DATA + KAT_INPUT, 0, 0, 0, 0, 0]) else {
                return false;
            };
            require(rax(r) == 0 && digest_of(r) == KAT_EMPTY, b"KAT_EMPTY");
        }
        1 => {
            if store().pending[VERIFIER].is_none() {
                put(
                    s,
                    VERIFIER,
                    KAT_INPUT,
                    u64::from_le_bytes(*b"abc\0\0\0\0\0"),
                );
            }
            let Some(r) = run(s, VERIFIER, HASH, [DATA + KAT_INPUT, 3, 0, 0, 0, 0]) else {
                return false;
            };
            require(rax(r) == 0 && digest_of(r) == KAT_ABC, b"KAT_ABC");
            pass(b"KAT");
        }
        // Test 3: a map before `Verified` is refused; PDPT entry 2 stays 0.
        2 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_STATE, b"MAP_BEFORE_VERIFIED");
            require(entry2(s, HOLDER) == 0 && links() == 0, b"MAP_BEFORE_ENTRY");
            pass(b"MAP_BEFORE_VERIFIED_REFUSED");
        }
        // Test 15: 64 KiB + 1 is refused before any copy.
        3 => {
            let Some(r) = run(s, VERIFIER, 0xA2, [v, OUT, 65537, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_INVAL, b"READ_TOO_LONG");
            require(cursor() == 0, b"READ_TOO_LONG_CURSOR");
        }
        4 => {
            let Some(_) = run(s, VERIFIER, FILL, [0x4002_3001, 65535, 0xEE, 0, 0, 0]) else {
                return false;
            };
        }
        // Test 15: an unaligned 64 KiB destination whose 17th page is the
        // read-only guard page is refused before any byte is copied.
        5 => {
            let Some(r) = run(s, VERIFIER, 0xA2, [v, 0x4002_3001, 65536, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_FAULT, b"READ_BAD_LAST_PAGE");
            require(cursor() == 0, b"READ_BAD_LAST_PAGE_CURSOR");
        }
        6 => {
            let Some(r) = run(s, VERIFIER, COUNTNE, [0x4002_3001, 65535, 0xEE, 0, 0, 0]) else {
                return false;
            };
            require(r[0] == 0, b"READ_BAD_LAST_PAGE_WROTE");
            pass(b"READ_PLAN_REFUSED_BEFORE_COPY");
        }
        // Test 15 (I2a): the artifact window itself is never a destination.
        7 => {
            let Some(r) = run(s, VERIFIER, 0xA2, [v, BASE, 4096, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_FAULT, b"READ_INTO_WINDOW");
        }
        8 => {
            let Some(r) = run(s, VERIFIER, 0xA1, [v, BASE, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_FAULT, b"VERIFY_FROM_WINDOW");
            require(cursor() == 0, b"WINDOW_CURSOR");
            pass(b"WINDOW_POINTERS_REFUSED");
        }
        // Test 3: verify before the cursor reaches the length.
        9 => {
            let Some(r) = run(s, VERIFIER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_INCOMPLETE, b"VERIFY_INCOMPLETE");
            require(live_state() == Some(Life::Sealed), b"INCOMPLETE_STATE");
        }
        // Test 15: an unaligned 64 KiB read spanning 17 pages succeeds.
        10 => {
            let Some(r) = run(s, VERIFIER, 0xA2, [v, 0x4002_2001, 65536, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"READ_UNALIGNED");
            require(
                r[1] == 65536 && store().read_plan_pages == 17 && cursor() == 65536,
                b"READ_UNALIGNED_PLAN",
            );
            print_number(b"AIART:READ_PLAN_PAGES:", 17);
        }
        11 => {
            let Some(r) = run(s, VERIFIER, PATCHECK, [0x4002_2001, 65536, 0, LENGTH, 0, 0]) else {
                return false;
            };
            require(r[0] == 0, b"READ_UNALIGNED_BYTES");
        }
        12 => {
            // The verifier hashes the first 64 KiB still at 0x4002_2001, then
            // the rest; exactly one byte differs from the pattern (FLIP_WORD).
            let Some(r) = run(
                s,
                VERIFIER,
                READALL,
                [v, OUT, 65536, 65536, LENGTH, 0x4002_2001],
            ) else {
                return false;
            };
            require(
                rax(r) == 0 && r[1] == LENGTH - 65536 && r[3] == 1 && cursor() == LENGTH,
                b"READ_REST",
            );
            pass(b"READ_ALL_GEN1");
        }
        // Test 10: the verifier's own hash of the one-bit-flipped content
        // differs from the reference and rejects for good.
        13 => {
            let Some(r) = run(s, VERIFIER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_MISMATCH, b"VERIFY_MISMATCH");
            require(live_state() == Some(Life::Rejected), b"REJECTED");
            print_digest(b"AIART:VERIFIER_DIGEST:", &store().submitted);
        }
        14 => {
            let Some(r) = run(s, VERIFIER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_STATE, b"VERIFY_AFTER_REJECT");
        }
        15 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_STATE, b"MAP_REJECTED");
            require(entry2(s, HOLDER) == 0, b"MAP_REJECTED_ENTRY");
            pass(b"MISMATCH_REJECTED");
        }
        16 => {
            if !run_fatal(s, VERIFIER, EXIT, [0; 6]) {
                return false;
            }
            take_exit(VERIFIER, b"VERIFIER_EXIT");
        }
        // Tests 5/13 (artifact part): release with zero links frees and
        // zeroes every frame; the next generation is refused while the
        // holder's generation-1 grant survives (K condition).
        17 => {
            release(s);
            require(store().registry.grants() == 1, b"STALE_GRANT_COUNT");
            require(
                store().registry.create(LENGTH, REFERENCE) == Err(ArtifactError::Stale),
                b"CREATE_WHILE_STALE",
            );
            pass(b"REUSE_WHILE_STALE_REFUSED");
        }
        18 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_REVOKED, b"MAP_STALE_GENERATION");
        }
        // Test 9: a closed (revoked) handle maps nothing.
        19 => {
            let Some(r) = run(s, HOLDER, 0x10, [h, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"CLOSE_HANDLE");
        }
        20 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, Error::BadHandle.code(), b"MAP_CLOSED_HANDLE");
            require(entry2(s, HOLDER) == 0, b"MAP_CLOSED_ENTRY");
            pass(b"REVOKED_HANDLE_REFUSED");
        }
        21 => {
            if !run_fatal(s, HOLDER, EXIT, [0; 6]) {
                return false;
            }
            take_exit(HOLDER, b"HOLDER_EXIT");
            require(store().registry.grants() == 0, b"GRANTS_AFTER_EXIT");
        }
        22 => {
            let binding = create(s);
            require(binding.generation == 2, b"SECOND_GENERATION");
            respawn(s, VERIFIER);
            store().handles[0] = grant(s, VERIFIER, Right::Verify).unwrap();
            respawn(s, HOLDER);
            store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
            pass(b"GENERATION_2_CREATED");
        }
        23 => {
            let Some(r) = run(s, VERIFIER, READALL, [v, OUT, 65536, 0, LENGTH, 0]) else {
                return false;
            };
            require(
                rax(r) == 0 && r[1] == LENGTH && r[3] == 0 && cursor() == LENGTH,
                b"READ_ALL_GEN2",
            );
            print_number(b"AIART:READ_CALLS:", r[2]);
            pass(b"READ_ALL_GEN2");
        }
        24 => {
            let Some(r) = run(s, VERIFIER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"VERIFY");
            require(live_state() == Some(Life::Verified), b"VERIFIED_STATE");
            print_digest(b"AIART:VERIFIER_DIGEST:", &store().submitted);
        }
        25 => {
            let Some(r) = run(s, VERIFIER, 0xA2, [v, OUT, 64, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_STATE, b"READ_AFTER_VERIFIED");
            require(entry2(s, VERIFIER) == 0, b"VERIFIER_NEVER_MAPS");
        }
        26 => {
            // R3c 2b (A): the VERIFY handle gets no fill or seal, whatever
            // the arguments.
            #[cfg(feature = "native-ai-artifact-load")]
            {
                if !refuse_all(s, VERIFIER, &fill_cases(v), b"VERIFIER_FILL") {
                    return false;
                }
                fill_refused_state();
            }
            if !run_fatal(s, VERIFIER, EXIT, [0; 6]) {
                return false;
            }
            take_exit(VERIFIER, b"VERIFIER_EXIT_2");
        }
        // Test 14: a 12 MiB artifact (all of USER_QUOTA) maps read-only.
        27 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"MAP");
            let base = read_word(s.processes[HOLDER].physical(OUT));
            let length = read_word(s.processes[HOLDER].physical(OUT + 8));
            require(
                base == BASE && length == LENGTH && links() == 1,
                b"MAP_RESULT",
            );
            require(
                entry2(s, HOLDER) & !paging::ACCESSED
                    == store().tables[0] | paging::ARTIFACT_LINK_FLAGS,
                b"MAP_ENTRY",
            );
            s.audit_process(HOLDER);
            paging::audit_artifact_tables(s.frames, ID, 2, &store().tables, pages());
            require(s.processes[HOLDER].count < USER_QUOTA, b"QUOTA_CHARGED");
            print_number(
                b"AIART:HOLDER_PRIVATE_FRAMES:",
                s.processes[HOLDER].count as u64,
            );
        }
        28 => {
            let end = BASE + PAGES as u64 * PAGE;
            let Some(r) = run(s, HOLDER, SCAN, [BASE, LENGTH, end, 0, 0, 0]) else {
                return false;
            };
            require(r[0] == 0 && r[1] == LENGTH / 8 && r[2] == 0, b"SCAN");
            // After real use the hardware has set Accessed bits; both audits
            // must still hold (K review of #703).
            s.audit_process(HOLDER);
            paging::audit_artifact_tables(s.frames, ID, 2, &store().tables, pages());
            print_number(b"AIART:SCANNED_WORDS:", r[1]);
            pass(b"MAPPED_PATTERN_AND_ZERO_TAIL");
        }
        // Test 16: a second link is refused.
        29 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_BUSY, b"SECOND_LINK");
            require(links() == 1, b"SECOND_LINK_COUNT");
        }
        // Test 15: the window is never a kernel copy destination or source.
        30 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, BASE, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_FAULT, b"MAP_OUTPUT_IN_WINDOW");
        }
        31 => {
            // A valid SEND endpoint, so the refusal comes from the buffer plan
            // and not from check_endpoint.
            if store().pending[HOLDER].is_none() {
                store().ipc_endpoint = m4::engine()
                    .create_endpoint(s.processes[HOLDER].pid)
                    .unwrap_or_else(|_| fail(b"IPC_ENDPOINT"));
            }
            let ep = store().ipc_endpoint;
            let Some(r) = run(s, HOLDER, 0x20, [ep, BASE, 320, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_FAULT, b"IPC_FROM_WINDOW");
            pass(b"WINDOW_BUFFERS_REFUSED");
        }
        // Test 16: the map right never implies verify or read.
        32 => {
            let Some(r) = run(s, HOLDER, 0xA1, [h, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, Error::Type.code(), b"HOLDER_VERIFY");
        }
        33 => {
            let Some(r) = run(s, HOLDER, 0xA2, [h, OUT, 64, 0, 0, 0]) else {
                return false;
            };
            expect(r, Error::Type.code(), b"HOLDER_READ");
            require(live_state() == Some(Life::Verified), b"HOLDER_STATE");
            pass(b"RIGHTS_DISTINCT");
        }
        // R3c (B condition 6): without ARTIFACT_FILL, `artifact_write` and
        // `artifact_seal` refuse with the engine's code before any registry
        // access, also with a well-formed source; nothing changes.
        // The base profile keeps 0xA4-0xAF at -2 (K, contract §L01): the same
        // two stages probe 0xA4/0xA5 as reserved, with no marker of their own.
        #[cfg(not(feature = "native-ai-artifact-load"))]
        34 | 35 => {
            let number = if store().stage == 34 { 0xA4 } else { 0xA5 };
            let Some(r) = run(s, HOLDER, number, [0; 6]) else {
                return false;
            };
            expect(r, E_NOSYS, b"RESERVED_A4_A5");
        }
        // R3c 2b (A): also with malformed arguments, the MAP handle gets
        // the engine's code, never EINVAL or EFAULT.
        #[cfg(feature = "native-ai-artifact-load")]
        34 => {
            if !refuse_all(s, HOLDER, &fill_cases(h)[..6], b"HOLDER_WRITE") {
                return false;
            }
        }
        #[cfg(feature = "native-ai-artifact-load")]
        35 => {
            if !refuse_all(s, HOLDER, &fill_cases(h)[6..], b"HOLDER_SEAL") {
                return false;
            }
            fill_refused_state();
            pass(b"FILL_REFUSED_WITHOUT_RIGHT");
        }
        36 => {
            let Some(r) = run(s, HOLDER, 0xA6, [0; 6]) else {
                return false;
            };
            expect(r, E_NOSYS, b"RESERVED_A6");
        }
        37 => {
            let Some(r) = run(s, HOLDER, 0xAF, [0; 6]) else {
                return false;
            };
            expect(r, E_NOSYS, b"RESERVED_AF");
            pass(b"RESERVED_ENOSYS");
        }
        // Test 9/11: the application peer holds nothing and sees nothing.
        38 => {
            let Some(r) = run(s, PEER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, Error::BadHandle.code(), b"PEER_MAP");
        }
        39 => {
            let Some(r) = run(s, PEER, 0xA2, [h, OUT, 64, 0, 0, 0]) else {
                return false;
            };
            expect(r, Error::BadHandle.code(), b"PEER_READ");
        }
        40 => {
            let Some(r) = run(
                s,
                PEER,
                0x11,
                [h, capability_core::ARTIFACT_MAP, 0, 0, 0, 0],
            ) else {
                return false;
            };
            expect(r, Error::BadHandle.code(), b"PEER_DERIVE");
            require(entry2(s, PEER) == 0, b"PEER_ENTRY2");
            s.audit_process(PEER);
        }
        41 => {
            if !run_fatal(s, PEER, LOAD, [BASE, 0, 0, 0, 0, 0]) {
                return false;
            }
            take_fault(PEER, 4, BASE, b"PEER_FAULT");
            pass(b"PEER_DENIED");
            // The peer slot stays empty: test 13 relaunches the holder entry
            // into it, so the lifetime count is unchanged. The fault is handled.
            s.fault = false;
        }
        // Test 13: the holder exits while linked; exit unlinks first.
        42 => {
            if store().relaunch.is_none() {
                if !run_fatal(s, HOLDER, EXIT, [0; 6]) {
                    return false;
                }
                take_exit(HOLDER, b"LINKED_EXIT");
                require(links() == 0 && store().link.is_none(), b"LINKED_EXIT_COUNT");
                // B (R3c wiring): the key is the launch record, not the slot;
                // the dead slot has none, so it gets nothing, before any
                // engine call.
                require(
                    engine_unchanged(|| grant(s, HOLDER, Right::Map)) == Err(()),
                    b"DEAD_SLOT_GRANT",
                );
                // B (R3c wiring, entry != slot): the holder entry relaunched
                // into the peer slot gets the holder's MAP grant; keyed on the
                // slot it would be the App peer and be refused.
                let before = store().registry.grants();
                launch(s, PEER, HOLDER);
                require(
                    grant(s, PEER, Right::Map).is_ok() && store().registry.grants() == before + 1,
                    b"ENTRY_NOT_SLOT_GRANT",
                );
                store().relaunch = Some(before);
            }
            if !run_fatal(s, PEER, EXIT, [0; 6]) {
                return false;
            }
            take_exit(PEER, b"RELAUNCH_EXIT");
            // Its exit clears the launch record and the grant.
            require(
                store().relaunch.take() == Some(store().registry.grants())
                    && store().launched.iter().flatten().all(|r| r.1 != HOLDER),
                b"RELAUNCH_CLEARED",
            );
            pass(b"EXIT_WHILE_LINKED");
            respawn(s, HOLDER);
            store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
        }
        // Test 7: a user write to the mapping faults (#PF P|W|U = 7).
        43 | 46 | 49 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"REMAP");
            require(links() == 1, b"REMAP_COUNT");
        }
        44 => {
            if !run_fatal(s, HOLDER, WRITE8, [BASE + 0x123, 0, 0, 0, 0, 0]) {
                return false;
            }
            take_fault(HOLDER, 7, BASE + 0x123, b"WRITE_FAULT");
            require(links() == 0, b"WRITE_FAULT_UNLINK");
            pass(b"WRITE_FAULTS");
        }
        45 | 48 => {
            respawn(s, HOLDER);
            store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
        }
        // Test 8: an instruction fetch from the mapping faults (P|U|I = 21).
        47 => {
            if !run_fatal(s, HOLDER, EXEC, [BASE, 0, 0, 0, 0, 0]) {
                return false;
            }
            take_fault(HOLDER, 21, BASE, b"EXEC_FAULT");
            require(links() == 0, b"EXEC_FAULT_UNLINK");
            pass(b"EXEC_FAULTS");
        }
        // Test 16: after unmap the translation is gone (TLB flushed).
        50 => {
            let Some(r) = run(s, HOLDER, LOAD, [BASE + 8, 0, 0, 0, 0, 0]) else {
                return false;
            };
            require(rax(r) == 0 && r[1] == pattern(1), b"LOAD_MAPPED");
        }
        51 => {
            let Some(r) = run(s, HOLDER, 0xA3, [h, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"UNMAP");
            require(links() == 0 && entry2(s, HOLDER) == 0, b"UNMAP_STATE");
        }
        52 => {
            let Some(r) = run(s, HOLDER, 0xA3, [h, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_NOTMAPPED, b"UNMAP_TWICE");
        }
        53 => {
            if !run_fatal(s, HOLDER, LOAD, [BASE + 8, 0, 0, 0, 0, 0]) {
                return false;
            }
            take_fault(HOLDER, 4, BASE + 8, b"AFTER_UNMAP_FAULT");
            pass(b"UNMAP_FLUSHED");
            store().stale_handle = h;
            respawn(s, HOLDER);
            store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
        }
        // K review of #703: closing the map handle while linked unlinks it.
        54 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"MAP_BEFORE_CLOSE");
            require(links() == 1, b"MAP_BEFORE_CLOSE_COUNT");
        }
        55 => {
            let Some(r) = run(s, HOLDER, 0x10, [h, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"CLOSE_LINKED_HANDLE");
            require(
                links() == 0
                    && store().link.is_none()
                    && entry2(s, HOLDER) == 0
                    && grant_of(s.processes[HOLDER].pid, Right::Map).is_none(),
                b"CLOSE_LEFT_LINK",
            );
        }
        56 => {
            if !run_fatal(s, HOLDER, LOAD, [BASE, 0, 0, 0, 0, 0]) {
                return false;
            }
            take_fault(HOLDER, 4, BASE, b"AFTER_CLOSE_FAULT");
            pass(b"CLOSE_WHILE_LINKED_UNLINKS");
            // Test 9: a fresh lifetime in the same slot, without a grant,
            // presenting an earlier lifetime's handle value.
            respawn(s, HOLDER);
        }
        57 => {
            let stale = store().stale_handle;
            let Some(r) = run(s, HOLDER, 0xA0, [stale, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, Error::BadHandle.code(), b"STALE_AFTER_REUSE");
            require(entry2(s, HOLDER) == 0, b"STALE_ENTRY2");
            pass(b"STALE_HANDLE_AFTER_SLOT_REUSE");
        }
        58 => {
            if !run_fatal(s, HOLDER, EXIT, [0; 6]) {
                return false;
            }
            take_exit(HOLDER, b"FINAL_HOLDER_EXIT");
        }
        // The peer slot has been empty since test 13 (see stage 41).
        #[cfg(not(feature = "native-ai-artifact-load"))]
        59 => finish(s),
        // R3c 2b (B): generation 3 stays `Filling` with a FILL grant to the
        // filler. Allocations after `create_filling` are allowed: the seal's
        // account is reservation-local (K n1).
        #[cfg(feature = "native-ai-artifact-load")]
        59 => {
            require(
                links() == 0 && store().link.is_none() && store().registry.grants() == 0,
                b"GENERATION_2_IDLE",
            );
            release(s);
            for slot in [VERIFIER, HOLDER, PEER] {
                respawn(s, slot);
            }
            let binding = create_filling(s);
            require(binding.generation == 3, b"THIRD_GENERATION");
            store().handles[0] = grant(s, VERIFIER, Right::Verify).unwrap();
            store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
            let fill = grant(s, FILLER, Right::Fill).unwrap();
            // One FILL grant per generation, refused before the engine.
            require(
                engine_unchanged(|| grant(s, FILLER, Right::Fill)) == Err(()),
                b"SECOND_FILL_GRANT",
            );
            // K A1 (#822): no process holds two of MAP, VERIFY and FILL, at
            // the manifest (`grant`) and in the engine, each refused before
            // any engine mutation.
            for (slot, right) in [
                (FILLER, Right::Map),
                (FILLER, Right::Verify),
                (VERIFIER, Right::Fill),
                (HOLDER, Right::Fill),
            ] {
                require(
                    engine_unchanged(|| grant(s, slot, right)) == Err(()),
                    b"FILLER_PAIR_GRANT",
                );
            }
            let pid = |slot: usize| s.processes[slot].pid;
            for refused in [
                engine_unchanged(|| m4::engine().create_artifact_map(pid(FILLER))),
                engine_unchanged(|| m4::engine().create_artifact_verify(pid(FILLER))),
                engine_unchanged(|| m4::engine().create_artifact_fill(pid(VERIFIER))),
                engine_unchanged(|| m4::engine().create_artifact_fill(pid(HOLDER))),
            ] {
                require(refused == Err(Error::Access), b"FILLER_PAIR_ENGINE");
            }
            let endpoint = m4::engine()
                .create_endpoint(s.processes[FILLER].pid)
                .unwrap_or_else(|_| fail(b"FILL_ENDPOINT"));
            store().fill = (fill, endpoint);
            transfer_message(s, MSG, fill);
            transfer_message(s, MSG_BAD, 0);
            store().stats0 = Some(m4::engine().stats());
            pass(b"FILLING_CREATED");
        }
        // Zero, oversize and reserved-nonzero arguments; seal while incomplete.
        #[cfg(feature = "native-ai-artifact-load")]
        60 => {
            let f = store().fill.0;
            let max = kernel_core::user::ARTIFACT_READ_MAX;
            let cases = [
                (FILLER, 0xA4, [f, DATA, 0, 0, 0, 0], E_INVAL),
                (FILLER, 0xA4, [f, DATA, max + 1, 0, 0, 0], E_INVAL),
                (FILLER, 0xA4, [f, DATA, 64, 1, 0, 0], E_INVAL),
                (FILLER, 0xA4, [f, DATA, 64, 0, 0, 1], E_INVAL),
                (FILLER, 0xA5, [f, 1, 0, 0, 0, 0], E_INVAL),
                (FILLER, 0xA5, [f, 0, 0, 0, 0, u64::MAX], E_INVAL),
                (FILLER, 0xA5, [f, 0, 0, 0, 0, 0], E_INCOMPLETE),
            ];
            if !filling_cases(s, &cases, b"FILL_ARGUMENTS") {
                return false;
            }
            pass(b"FILL_ARGUMENTS_REFUSED");
        }
        // Sources: unmapped, the readable guard page straddling into an
        // unmapped page, a 64 KiB range whose 17th page is unmapped, the
        // window, both ends of user space and kernel memory.
        #[cfg(feature = "native-ai-artifact-load")]
        61 => {
            let f = store().fill.0;
            let cases = [
                (FILLER, 0xA4, [f, 0x4003_4000, 64, 0, 0, 0], E_FAULT),
                (FILLER, 0xA4, [f, 0x4003_3FC0, 128, 0, 0, 0], E_FAULT),
                (FILLER, 0xA4, [f, 0x4002_4001, 65536, 0, 0, 0], E_FAULT),
                (FILLER, 0xA4, [f, BASE, 64, 0, 0, 0], E_FAULT),
                (FILLER, 0xA4, [f, 0x7FFF_FFC0, 128, 0, 0, 0], E_FAULT),
                (FILLER, 0xA4, [f, 0x3FFF_FFC0, 128, 0, 0, 0], E_FAULT),
                (
                    FILLER,
                    0xA4,
                    [f, 0xFFFF_8000_0000_0000, 64, 0, 0, 0],
                    E_FAULT,
                ),
            ];
            if !filling_cases(s, &cases, b"FILL_SOURCES") {
                return false;
            }
            pass(b"FILL_SOURCES_REFUSED");
        }
        // MAP, read and verify while `Filling`.
        #[cfg(feature = "native-ai-artifact-load")]
        62 => {
            let v = store().handles[0];
            let h = store().handles[1];
            let cases = [
                (HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0], E_STATE),
                (VERIFIER, 0xA2, [v, OUT, 64, 0, 0, 0], E_STATE),
                (VERIFIER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0], E_STATE),
            ];
            if !filling_cases(s, &cases, b"FILLING_READ") {
                return false;
            }
            pass(b"FILLING_NOT_READABLE");
        }
        // Neither derive nor IPC transfer of the FILL handle. The control
        // message (handle 0) reaches the handle lookup, so the transfer's
        // `Invalid` comes from the TRANSFER check, not from the encoding.
        #[cfg(feature = "native-ai-artifact-load")]
        63 => {
            let (f, ep) = store().fill;
            let fill = capability_core::ARTIFACT_FILL;
            let cases = [
                (FILLER, 0x11, [f, fill, 0, 0, 0, 0], Error::Invalid.code()),
                (
                    FILLER,
                    0x20,
                    [ep, DATA + MSG_BAD, 320, 0, 0, 0],
                    Error::BadHandle.code(),
                ),
                (
                    FILLER,
                    0x20,
                    [ep, DATA + MSG, 320, 0, 0, 0],
                    Error::Invalid.code(),
                ),
            ];
            if !filling_cases(s, &cases, b"FILL_DELEGATION") {
                return false;
            }
            pass(b"FILL_HANDLE_NOT_DELEGABLE");
        }
        // Another principal presents the filler's handle value. The holder
        // holds one handle, its MAP handle: the same value names that
        // (`Type`), any other value names nothing (`BadHandle`). The peer
        // holds no handle at all.
        #[cfg(feature = "native-ai-artifact-load")]
        64 => {
            let f = store().fill.0;
            let holder = if f == store().handles[1] {
                Error::Type.code()
            } else {
                Error::BadHandle.code()
            };
            let cases = [
                (HOLDER, 0xA4, [f, DATA, 64, 0, 0, 0], holder),
                (HOLDER, 0xA5, [f, 0, 0, 0, 0, 0], holder),
                (PEER, 0xA4, [f, DATA, 64, 0, 0, 0], Error::BadHandle.code()),
                (PEER, 0xA5, [f, 0, 0, 0, 0, 0], Error::BadHandle.code()),
            ];
            if !filling_cases(s, &cases, b"FILL_FOREIGN") {
                return false;
            }
            pass(b"FILL_HANDLE_FOREIGN_REFUSED");
        }
        // B F7, exit: one accepted non-zero chunk, then the filler exits.
        #[cfg(feature = "native-ai-artifact-load")]
        65 => {
            if !fill_chunk(s, store().fill.0, b"EXIT_CHUNK") {
                return false;
            }
        }
        #[cfg(feature = "native-ai-artifact-load")]
        66 => {
            if !run_fatal(s, FILLER, EXIT, [0; 6]) {
                return false;
            }
            take_exit(FILLER, b"FILL_EXIT");
            // The verifier's VERIFY and the holder's MAP grant survive.
            aborted(2, b"FILL_EXIT_ABORTED");
            respawn(s, FILLER);
        }
        // `Released`, not yet scrubbed: nothing reads or maps it, the earlier
        // lifetime's FILL handle names nothing, and the relaunched filler
        // principal gets no second FILL grant (no resumed partial fill).
        #[cfg(feature = "native-ai-artifact-load")]
        67 => {
            let (v, h, f) = (store().handles[0], store().handles[1], store().fill.0);
            let cases = [
                (VERIFIER, 0xA2, [v, OUT, 64, 0, 0, 0], E_STATE),
                (HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0], E_STATE),
                (
                    FILLER,
                    0xA4,
                    [f, DATA, 64, 0, 0, 0],
                    Error::BadHandle.code(),
                ),
            ];
            if !expect_all(s, &cases, b"FILL_EXIT_STALE") {
                return false;
            }
            no_refill(s, b"FILL_EXIT_NO_RESUME");
            release(s);
        }
        // Retired: the surviving generation-3 grants are revoked.
        #[cfg(feature = "native-ai-artifact-load")]
        68 => {
            let (v, h) = (store().handles[0], store().handles[1]);
            let cases = [
                (VERIFIER, 0xA2, [v, OUT, 64, 0, 0, 0], E_REVOKED),
                (HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0], E_REVOKED),
            ];
            if !expect_all(s, &cases, b"FILL_EXIT_REVOKED") {
                return false;
            }
            pass(b"FILL_EXIT_ABORTED");
        }
        // Their exits drop the last generation-3 grants (`create` needs 0).
        #[cfg(feature = "native-ai-artifact-load")]
        69 => {
            while let Some(&slot) = [VERIFIER, HOLDER, PEER].get(store().case) {
                if !run_fatal(s, slot, EXIT, [0; 6]) {
                    return false;
                }
                take_exit(slot, b"FILLING_EXIT");
                store().case += 1;
            }
            require(store().registry.grants() == 0, b"FILL_EXIT_GRANTS");
        }
        // B F7, fault: generation + 1, one accepted chunk, then a #PF.
        #[cfg(feature = "native-ai-artifact-load")]
        70 => {
            if store().pending[FILLER].is_none() && store().case == 0 {
                next_filling(s, 4);
                store().case = 1;
            }
            if !fill_chunk(s, store().fill.0, b"FAULT_CHUNK") {
                return false;
            }
        }
        #[cfg(feature = "native-ai-artifact-load")]
        71 => {
            if !run_fatal(s, FILLER, LOAD, [BASE, 0, 0, 0, 0, 0]) {
                return false;
            }
            take_fault(FILLER, 4, BASE, b"FILL_FAULT");
            s.fault = false;
            aborted(0, b"FILL_FAULT_ABORTED");
            respawn(s, FILLER);
        }
        #[cfg(feature = "native-ai-artifact-load")]
        72 => {
            let f = store().fill.0;
            let cases = [(
                FILLER,
                0xA4,
                [f, DATA, 64, 0, 0, 0],
                Error::BadHandle.code(),
            )];
            if !expect_all(s, &cases, b"FILL_FAULT_STALE") {
                return false;
            }
            no_refill(s, b"FILL_FAULT_NO_RESUME");
            release(s);
            pass(b"FILL_FAULT_ABORTED");
        }
        // B F7, close: generation + 1, one accepted chunk, then the live
        // filler closes its FILL handle.
        #[cfg(feature = "native-ai-artifact-load")]
        73 => {
            if store().pending[FILLER].is_none() && store().case == 0 {
                next_filling(s, 5);
                store().case = 1;
            }
            if !fill_chunk(s, store().fill.0, b"CLOSE_CHUNK") {
                return false;
            }
        }
        #[cfg(feature = "native-ai-artifact-load")]
        74 => {
            let f = store().fill.0;
            let Some(r) = run(s, FILLER, 0x10, [f, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"FILL_CLOSE");
            aborted(0, b"FILL_CLOSE_ABORTED");
        }
        // The same live process presents its closed handle and gets no second
        // FILL grant.
        #[cfg(feature = "native-ai-artifact-load")]
        75 => {
            let f = store().fill.0;
            let cases = [(
                FILLER,
                0xA4,
                [f, DATA, 64, 0, 0, 0],
                Error::BadHandle.code(),
            )];
            if !expect_all(s, &cases, b"FILL_CLOSE_STALE") {
                return false;
            }
            no_refill(s, b"FILL_CLOSE_NO_RESUME");
            release(s);
            pass(b"FILL_CLOSE_ABORTED");
        }
        // The 2b positive: generation + 1 filled to the end in ring 3, then
        // sealed by the filler.
        #[cfg(feature = "native-ai-artifact-load")]
        76 => {
            if store().pending[FILLER].is_none() {
                respawn(s, HOLDER);
                next_filling(s, 6);
                store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
                let pid = s.processes[FILLER].pid;
                require(
                    entry_of(pid) == Some(FILLER) && PRINCIPALS[FILLER].1 == Class::System,
                    b"BLOCK_PRINCIPAL",
                );
                let block = m4::engine()
                    .create_block_device_with_rights(
                        pid,
                        capability_core::BlockScope {
                            device: 0,
                            first_sector: ai_block::FIRST_SECTOR,
                            sector_count: ai_block::ARTIFACT_SECTORS,
                        },
                        capability_core::BLOCK_READ,
                    )
                    .unwrap_or_else(|_| fail(b"BLOCK_GRANT"));
                store().block = block;
                let before = m4::engine().stats();
                require(
                    m4::engine()
                        .check_block(pid, block, capability_core::BLOCK_READ)
                        .is_ok()
                        && m4::engine()
                            .check_block(s.processes[PEER].pid, block, capability_core::BLOCK_READ)
                            .is_err()
                        && m4::engine().derive(pid, block, capability_core::BLOCK_READ)
                            == Err(Error::Access)
                        && m4::engine().check_delegation(pid, block, capability_core::BLOCK_READ)
                            == Err(Error::Access)
                        && m4::engine().stats() == before,
                    b"BLOCK_SCOPE_RIGHTS",
                );
                for (slot, sector, expected) in [
                    (PEER, 0, None),
                    (HOLDER, 0, None),
                    (VERIFIER, 0, None),
                    (FILLER, ai_block::ARTIFACT_SECTORS, Some(-5)),
                    (FILLER, u64::MAX, Some(-5)),
                ] {
                    let (code, value) =
                        ai_block::syscall(s, slot, 0x40, [block, sector, 0, 128, 0, 0]);
                    require(
                        code < 0 && expected.is_none_or(|e| code == e) && value == 0,
                        b"BLOCK_DENIED",
                    );
                }
                let (code, value) = ai_block::syscall(s, FILLER, 0x40, [block, 0, 511, 2, 0, 0]);
                require(
                    code == -1 && value == 0 && m4::engine().stats() == before,
                    b"BLOCK_BOUNDARY",
                );
                pass(b"BLOCK_RIGHTS_AND_RANGE");
            }
            let f = store().fill.0;
            let block = store().block;
            let Some(r) = run(
                s,
                FILLER,
                BLOCK_FILLALL,
                [f, block, OUT, READ_CHUNK, LENGTH, 0],
            ) else {
                return false;
            };
            let a = store().registry.artifact().unwrap();
            require(
                rax(r) == 0
                    && r[1] == LENGTH
                    && r[2] == LENGTH.div_ceil(READ_CHUNK)
                    && r[3] == LENGTH.div_ceil(128)
                    && r[4] == 2
                    && a.state() == Life::Filling
                    && a.filled() == LENGTH
                    && a.cursor() == 0,
                b"BLOCK_RING3_FILL",
            );
            pass(b"BLOCK_WRITE_FLUSH_DENIED");
            print_number(b"AIART:BLOCK_READS:", r[3]);
        }
        #[cfg(feature = "native-ai-artifact-load")]
        77 => {
            let f = store().fill.0;
            let Some(r) = run(s, FILLER, 0xA5, [f, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"RING3_SEAL");
            require(live_state() == Some(Life::Sealed), b"RING3_SEAL_STATE");
        }
        // B-2b-1 (#822): the filler exits after its seal, which aborts
        // nothing; the verifier entry relaunched into the filler's old slot
        // gets its VERIFY grant. The registry refuses MAP/VERIFY only to this
        // generation's filler principal (K C1); keyed on the slot it would
        // take this process for the filler and refuse it.
        #[cfg(feature = "native-ai-artifact-load")]
        78 => {
            if !run_fatal(s, FILLER, EXIT, [0; 6]) {
                return false;
            }
            take_exit(FILLER, b"SEALED_FILLER_EXIT");
            require(
                live_state() == Some(Life::Sealed) && store().registry.grants() == 1,
                b"SEALED_FILLER_EXIT_STATE",
            );
            launch(s, FILLER, VERIFIER);
            let verify = grant(s, FILLER, Right::Verify);
            require(
                verify.is_ok() && store().registry.grants() == 2,
                b"FILLER_SLOT_REUSE_GRANT",
            );
            store().handles[0] = verify.unwrap();
            pass(b"FILLER_SLOT_REUSE_GRANTED");
        }
        #[cfg(feature = "native-ai-artifact-load")]
        79 => {
            let v = store().handles[0];
            let Some(r) = run(s, FILLER, READALL, [v, OUT, 65536, 0, LENGTH, 0]) else {
                return false;
            };
            require(
                rax(r) == 0 && r[1] == LENGTH && r[3] == 0 && cursor() == LENGTH,
                b"READ_ALL_REFILLED",
            );
            pass(b"READ_ALL_REFILLED");
        }
        #[cfg(feature = "native-ai-artifact-load")]
        80 => {
            let v = store().handles[0];
            let Some(r) = run(s, FILLER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"VERIFY_REFILLED");
            require(
                live_state() == Some(Life::Verified),
                b"REFILLED_VERIFIED_STATE",
            );
            print_digest(b"AIART:VERIFIER_DIGEST:", &store().submitted);
        }
        #[cfg(feature = "native-ai-artifact-load")]
        81 => {
            let h = store().handles[1];
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"MAP_REFILLED");
            require(
                read_word(s.processes[HOLDER].physical(OUT)) == BASE
                    && read_word(s.processes[HOLDER].physical(OUT + 8)) == LENGTH
                    && links() == 1,
                b"MAP_REFILLED_RESULT",
            );
            s.audit_process(HOLDER);
        }
        #[cfg(feature = "native-ai-artifact-load")]
        82 => {
            let end = BASE + PAGES as u64 * PAGE;
            let Some(r) = run(s, HOLDER, SCAN, [BASE, LENGTH, end, 0, 0, 0]) else {
                return false;
            };
            require(
                r[0] == 0 && r[1] == LENGTH / 8 && r[2] == 0,
                b"SCAN_REFILLED",
            );
            pass(b"RING3_FILLED_VERIFIED_MAPPED");
        }
        #[cfg(feature = "native-ai-artifact-load")]
        83 => {
            let h = store().handles[1];
            let Some(r) = run(s, HOLDER, 0xA3, [h, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"UNMAP_REFILLED");
        }
        #[cfg(feature = "native-ai-artifact-load")]
        84 => {
            while let Some(&slot) = [FILLER, HOLDER].get(store().case) {
                if !run_fatal(s, slot, EXIT, [0; 6]) {
                    return false;
                }
                take_exit(slot, b"REFILLED_EXIT");
                store().case += 1;
            }
        }
        #[cfg(feature = "native-ai-artifact-load")]
        85 => {
            require(
                store().registry.grants() == 0 && live_state() == Some(Life::Verified),
                b"REFILLED_EXIT_GRANTS",
            );
            finish(s)
        }
        _ => fail(b"STAGE"),
    }
    true
}

fn finish(s: &mut State) -> ! {
    require(
        s.processes[..SLOTS]
            .iter()
            .all(|p| p.status == Status::Dead),
        b"FINAL_PROCESSES",
    );
    require(links() == 0 && store().link.is_none(), b"FINAL_LINKS");
    require(store().registry.grants() == 0, b"FINAL_GRANTS");
    release(s);
    let stats = m4::engine().stats();
    require(
        stats.processes == 0
            && stats.handles == 0
            && stats.nodes == 0
            && stats.artifact_map_objects == 0
            && stats.artifact_verify_objects == 0
            && stats.artifact_fill_objects == 0
            && stats.block_objects == 0
            && m4::engine().check_invariants(),
        b"FINAL_ENGINE",
    );
    // Kernel tables a respawn adds are never freed (m3 setup); everything
    // else every lifetime and both generations used is back.
    let kernel_tables = s.kernel.owned_table_count();
    require(
        s.free_count() + (kernel_tables - store().kernel_tables0) == store().free0,
        b"FRAME_RECOVERY",
    );
    print_number(b"AIART:LIFETIMES:", store().lifetimes);
    print_number(b"AIART:FAULTS:", store().faults);
    print_number(b"AIART:UNLINKS:", store().unlinks);
    print_number(b"AIART:RELEASES:", store().released);
    print_number(b"AIART:FREE_FRAMES:", s.free_count() as u64);
    serial::write(b"AIART:CLEANUP:PASS\nAIART:PASS\nM1:PASS\n");
    serial::exit(0x10)
}

// L01 R4c: the weight-pool profile replaces the three script entry points;
// every other profile calls the originals (appended: K-R4-5 byte identity).
#[cfg(not(feature = "native-ai-artifact-weights"))]
pub(super) use {manifest as manifest_entry, poll as poll_entry, syscall as syscall_entry};
#[cfg(feature = "native-ai-artifact-weights")]
#[path = "ai_artifact_weights.rs"]
mod weights;
#[cfg(feature = "native-ai-artifact-weights")]
pub(super) use weights::{
    manifest as manifest_entry, poll as poll_entry, syscall as syscall_entry,
};

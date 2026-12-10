//! L01 R4c weight-pool profile (`native-ai-artifact-weights`; design
//! `docs/implementation/LOCAL-AI-L01-MODEL-MAPPING.md` section 9; K answers
//! on #534, K-R4-1..8 and B-R4-1/2/5 on #957).
//!
//! The artifact frames come from a second, separately accounted
//! `WeightPool` above the general pool, admitted from the firmware map after
//! the CR3 switch (K-R4-7) and reached only through the per-CPU scratch slot
//! (`paging::weight_physical*`; K-R4-4). The shared RO/NX directory takes its
//! tables from the general pool and records its leaves only in the weight
//! pool (K-R4-2). The kernel fills a synthetic artifact (no model bytes) one
//! `READ_CHUNK` per kernel entry (K-R4-3); the named system verifier reads it
//! through `artifact_read` and hashes it in ring 3, and only a `Verified`
//! generation is mapped read-only/NX into the named system holder (B-R4-1).
//! Generation 1 carries one flipped bit and is refused (B-R4-1 negative);
//! generation 2 verifies, maps and is scanned, including the zero tail of its
//! last page (B-R4-2). The profile adds no principal, right or grant to the
//! artifact-load manifest and has no ring-3 fill (B-R4-5).
//!
//! This module replaces the accepted `ai_artifact` script entry points only
//! in this profile; it reuses that file's registry, grants and hooks.
use super::*;
use boot_protocol::MemoryMap;
use kernel_core::artifact::Binding;
use kernel_core::Range;

/// Pinned Qwen2.5-0.5B-Instruct file: 988,097,824 bytes = 241,235 pages
/// (design 1.1). The static page list and table array are sized for it, so
/// the image shows the phase-1 metadata of the real target (K answer Q5).
const MODEL_PAGES: usize = 241_235;
/// The synthetic fixture: as large as the verifier probe's `READALL` reads in
/// one pass (4,096 calls of 64 KiB), with an 8-byte last page.
const PAGES: usize = 65_535;
const LENGTH: u64 = (PAGES as u64 - 1) * PAGE + 8;
const TABLES: usize = 1 + MODEL_PAGES.div_ceil(512);
/// Frames released or proven zero per kernel entry (at least 4,096, K-R4b-1).
const RESERVE_CHUNK: usize = 4096;
/// `release` calls that finish a sealed generation: the release itself, one
/// pass zeroing and one proving every chunk, and the final accounting step.
const FINAL_RELEASE_CYCLES: usize = 2 + 2 * PAGES.div_ceil(RESERVE_CHUNK);
const FLIP: u64 = LENGTH / 8 - 1;
const TIMEOUT: u64 = 600_000;
const REFERENCE: [u8; 32] = hex32(env!("NOS_AI_WEIGHTS_SHA256").as_bytes());
const _: () = {
    assert!(LENGTH.div_ceil(PAGE) == PAGES as u64 && LENGTH % 8 == 0);
    assert!(PAGES > ARTIFACT_QUOTA && PAGES <= MODEL_PAGES);
    assert!(MODEL_PAGES < paging::WEIGHT_FRAMES && MODEL_PAGES <= 512 * 512);
    assert!(
        LENGTH.div_ceil(READ_CHUNK) <= 4096,
        "verifier READALL bound"
    );
    assert!(READ_CHUNK % PAGE == 0);
};

struct Phase {
    stage: u32,
    admitted: usize,
    highest: u64,
    /// Tables of the sealed generation; 0 while none are built.
    tables: usize,
    /// Pages reserved, released or proven zero so far in a chunked stage.
    done: usize,
    /// Pages of the current release read back as all-zero words.
    proven: usize,
    started: u64,
}
static mut PHASE: Phase = Phase {
    stage: 0,
    admitted: 0,
    highest: 0,
    tables: 0,
    done: 0,
    proven: 0,
    started: 0,
};
/// About 7.5 MiB of metadata in `.bss` (K-R4-5), configured in place.
static mut POOL: paging::Weights = paging::Weights::unconfigured();
static mut LIST: [u64; MODEL_PAGES] = [0; MODEL_PAGES];
static mut WTABLES: [u64; TABLES] = [0; TABLES];

fn phase() -> &'static mut Phase {
    // SAFETY: Same serialized single-CPU KERNEL lifetime as `store`; distinct
    // storage, no reference survives a hook call.
    unsafe { &mut *ptr::addr_of_mut!(PHASE) }
}
fn pool() -> &'static mut paging::Weights {
    // SAFETY: As `phase`; the pool is touched only from these hooks.
    unsafe { &mut *ptr::addr_of_mut!(POOL) }
}
fn list() -> &'static mut [u64] {
    // SAFETY: As `phase`; distinct storage, never aliased.
    let all = unsafe { &mut *ptr::addr_of_mut!(LIST) };
    &mut all[..PAGES]
}
fn tables() -> &'static mut [u64; TABLES] {
    // SAFETY: As `phase`; distinct storage, never aliased.
    unsafe { &mut *ptr::addr_of_mut!(WTABLES) }
}
fn owner(binding: Binding, sealed: bool) -> Owner {
    sealed_owner(binding, sealed)
}
fn binding() -> Binding {
    store().registry.artifact().unwrap().binding()
}

// ---- admission (K-R4-7, K-R4-4 amended) ----

/// Admit the weight pool from the copied firmware map. Runs in `manifest`,
/// after the CR3 switch and every boot-time identity map. Only usable
/// conventional pages above the general pool, outside every retained range,
/// enter; no MMIO descriptor may overlap the pool (q35 layout check). Every
/// admitted frame must have no `va == pa` leaf. Fewer frames than the quota
/// fails closed before any reservation or fill.
fn admit(s: &mut State) {
    let start = clock();
    // SAFETY: INFO and MAP were written once by m2 before the stack switch and
    // are immutable since; shared reads only.
    let (info, bytes) = unsafe {
        let info = (&*ptr::addr_of!(crate::m2::INFO)).assume_init_ref();
        (
            info,
            core::slice::from_raw_parts(
                ptr::addr_of!(crate::m2::MAP).cast::<u8>(),
                info.memory_map_len as usize,
            ),
        )
    };
    let map = MemoryMap::new(bytes, info.descriptor_size, info.descriptor_version)
        .unwrap_or_else(|_| fail(b"WEIGHTS_MAP"));
    let retained = info
        .retained_ranges()
        .unwrap_or_else(|_| fail(b"WEIGHTS_RETAINED"))
        .map(|r| Range {
            start: r.start,
            end: r.end,
        });
    pool()
        .configure(paging::WEIGHT_BASE, &*s.frames, LENGTH)
        .unwrap_or_else(|_| fail(b"WEIGHTS_CONFIGURE"));
    let window = Range {
        start: paging::WEIGHT_BASE * PAGE,
        end: (paging::WEIGHT_BASE + paging::WEIGHT_FRAMES as u64) * PAGE,
    };
    for i in 0..map.len() {
        let d = map
            .descriptor(i)
            .unwrap_or_else(|| fail(b"WEIGHTS_DESCRIPTOR"));
        let range = Range::pages(d.physical_start, d.number_of_pages)
            .unwrap_or_else(|_| fail(b"WEIGHTS_DESCRIPTOR_RANGE"));
        // 11/12: EfiMemoryMappedIO(PortSpace). RAM, not MMIO, belongs here.
        require(
            !(range.overlaps(window) && matches!(d.memory_type, 11 | 12)),
            b"WEIGHTS_MMIO_IN_POOL",
        );
        pool().admit(range, d.memory_type, d.attributes, &retained);
    }
    let (mut admitted, mut highest) = (0usize, 0u64);
    for page in paging::WEIGHT_BASE + 1..paging::WEIGHT_BASE + paging::WEIGHT_FRAMES as u64 {
        let pa = page * PAGE;
        if pool().owner(pa) == Ok(Owner::Free) {
            require(s.kernel.identity_absent(pa), b"WEIGHTS_IDENTITY_ALIAS");
            admitted += 1;
            highest = pa;
        }
    }
    require(
        pool().availability().free == admitted,
        b"WEIGHTS_ADMIT_COUNT",
    );
    print_number(b"AIART:WEIGHTS:ADMITTED:", admitted as u64);
    print_number(b"AIART:WEIGHTS:HIGHEST:", highest);
    print_number(b"AIART:WEIGHTS:QUOTA:", pool().quota() as u64);
    print_number(b"AIART:WEIGHTS:ADMIT_CYCLES:", clock() - start);
    require(admitted >= pool().quota(), b"WEIGHTS_ADMIT_SHORT");
    phase().admitted = admitted;
    phase().highest = highest;
}

// ---- lifecycle ----

/// Next generation in the shared registry through the pool (its length must
/// need exactly the pool quota), reserved in one all-or-nothing allocate with
/// zeroing in this one IF=0 entry (K-R4-3), then `Filling`.
fn create_filling(s: &mut State, generation: u32) {
    let binding = pool()
        .create(&mut store().registry, LENGTH, REFERENCE)
        .unwrap_or_else(|_| fail(b"WEIGHTS_CREATE"));
    require(binding.generation == generation, b"WEIGHTS_GENERATION");
    let start = clock();
    if let Err(e) = pool().allocate(owner(binding, false), list(), paging::zero_weight) {
        print_number(b"AIART:WEIGHTS:RESERVE_ERROR:", e as u64);
        fail(b"WEIGHTS_RESERVE");
    }
    print_number(b"AIART:WEIGHTS:RESERVE_CYCLES:", clock() - start);
    // The pool quota is exhausted: one more page of this generation is refused.
    require(
        pool().allocate(owner(binding, false), &mut [0], paging::zero_weight)
            == Err(kernel_core::Error::Quota),
        b"WEIGHTS_BUDGET_FULL",
    );
    require(
        pool().artifact_frames(binding.id, binding.generation) == PAGES
            && s.frames.artifact_frames(binding.id, binding.generation) == 0,
        b"WEIGHTS_RESERVE_ACCOUNT",
    );
    store()
        .registry
        .artifact_mut()
        .unwrap()
        .begin_fill()
        .unwrap_or_else(|_| fail(b"WEIGHTS_BEGIN_FILL"));
    phase().started = clock();
}

/// One `READ_CHUNK` of the kernel test fill per kernel entry (K-R4-3),
/// through the bounded fill counter and the writable weight scratch helper
/// (frames are `Filling`). True once every byte is written.
fn fill_chunk() -> bool {
    let binding = binding();
    let artifact = store().registry.artifact_mut().unwrap();
    if artifact.filled() == LENGTH {
        print_number(b"AIART:WEIGHTS:FILL_CYCLES:", clock() - phase().started);
        return true;
    }
    let len = (LENGTH - artifact.filled()).min(READ_CHUNK);
    artifact
        .write(binding, len, |offset, len| {
            for index in offset / PAGE..(offset + len).div_ceil(PAGE) {
                paging::weight_physical(list()[index as usize], |page| {
                    for slot in 0..512u64 {
                        let w = index * 512 + slot;
                        let mut value = if w * 8 < LENGTH { pattern(w) } else { 0 };
                        if binding.generation == 1 && w == FLIP {
                            value ^= 1;
                        }
                        // SAFETY: Exclusively owned weight frame in `Filling`,
                        // never identity-mapped or user-visible; aligned word.
                        unsafe { page.cast::<u64>().add(slot as usize).write_volatile(value) };
                    }
                });
            }
            Ok::<(), ()>(())
        })
        .unwrap_or_else(|_| fail(b"WEIGHTS_FILL"));
    false
}

/// `Filling → Sealed` through the pool, then the shared RO/NX directory
/// (tables from the general pool, leaves in the weight pool), audited, and
/// published for the unchanged `map`/`audit_window` paths.
fn seal(s: &mut State) {
    let binding = binding();
    pool()
        .seal(store().registry.artifact_mut().unwrap())
        .unwrap_or_else(|_| fail(b"WEIGHTS_SEAL"));
    let general = s.free_count();
    let (pd, count) = paging::build_weight_tables(
        s.frames,
        pool(),
        binding.id,
        binding.generation,
        list(),
        tables(),
    )
    .unwrap_or_else(|_| fail(b"WEIGHTS_TABLES"));
    require(
        count == 1 + PAGES.div_ceil(512) && general - s.free_count() == count,
        b"WEIGHTS_TABLE_COUNT",
    );
    phase().tables = count;
    paging::audit_weight_tables(
        s.frames,
        pool(),
        &s.kernel,
        binding.id,
        binding.generation,
        &tables()[..count],
        list(),
    );
    // `map` links `store().tables[0]` and `audit_window` checks it.
    store().tables[0] = pd;
    print_number(b"AIART:WEIGHTS:GENERATION:", u64::from(binding.generation));
    print_number(b"AIART:WEIGHTS:PAGES:", PAGES as u64);
    print_number(b"AIART:WEIGHTS:TABLES:", count as u64);
    print_number(b"AIART:WEIGHTS:LENGTH:", LENGTH);
    pass(b"WEIGHTS_FILL_SEAL");
}

/// `Released` with zero links: tables freed, then every frame zeroed back to
/// the weight pool and proven zero, `RESERVE_CHUNK` pages per kernel entry;
/// then the generation retires. True when done.
fn release(s: &mut State) -> bool {
    let binding = binding();
    let sealed = phase().tables != 0;
    if phase().done == 0 && live_state() != Some(Life::Released) {
        require(store().link.is_none(), b"WEIGHTS_RELEASE_LINKED");
        store()
            .registry
            .artifact_mut()
            .unwrap()
            .release()
            .unwrap_or_else(|_| fail(b"WEIGHTS_RELEASE"));
        if sealed {
            let before = s.free_count();
            store().tables[0] = 0;
            paging::free_weight_tables(s.frames, pool(), &tables()[..phase().tables], list());
            require(
                s.free_count() - before == phase().tables,
                b"WEIGHTS_TABLES_FREED",
            );
        }
        return false;
    }
    let at = phase().done;
    if at < 2 * PAGES {
        let (first, end) = (at % PAGES, (at % PAGES + RESERVE_CHUNK).min(PAGES));
        for &pa in &list()[first..end] {
            if at < PAGES {
                pool()
                    .release(pa, owner(binding, sealed), paging::zero_weight)
                    .unwrap_or_else(|_| fail(b"WEIGHTS_FREE_FRAME"));
            } else {
                let clean = paging::weight_physical_read(pa, |page| {
                    // SAFETY: Freed weight frame through the RO/NX scratch
                    // alias only; aligned in-page words.
                    (0..512).all(|i| unsafe { page.cast::<u64>().add(i).read_volatile() } == 0)
                });
                require(clean, b"WEIGHTS_ZERO_PAGES");
                phase().proven += 1;
            }
        }
        phase().done = if end == PAGES {
            (at / PAGES + 1) * PAGES
        } else {
            at + (end - first)
        };
        return false;
    }
    require(
        pool().availability().free == phase().admitted,
        b"WEIGHTS_RELEASE_ACCOUNT",
    );
    let proven = phase().proven;
    require(proven == PAGES, b"WEIGHTS_ZERO_COUNT");
    pool()
        .retire(&mut store().registry)
        .unwrap_or_else(|_| fail(b"WEIGHTS_RETIRE"));
    list().fill(0);
    tables().fill(0);
    phase().tables = 0;
    phase().done = 0;
    phase().proven = 0;
    store().released += 1;
    print_number(
        b"AIART:WEIGHTS:RELEASED_GENERATION:",
        u64::from(binding.generation),
    );
    // The counted pages, not the constant: the zero proof is kernel-reported.
    print_number(b"AIART:WEIGHTS:ZERO_PAGES:", proven as u64);
    true
}

// ---- entry points that replace the script in this profile ----

pub(in crate::m2::m3) fn manifest(s: &mut State) {
    require(
        s.amount == SLOTS && !s.fault && !s.exited && !s.unexpected,
        b"MANIFEST_STATE",
    );
    let releasable: usize = s.processes[..SLOTS]
        .iter()
        .map(|p| p.count + p.kernel_frames.len() + p.paging.as_ref().unwrap().owned_table_count())
        .sum();
    store().free0 = s.free_count() + releasable;
    store().kernel_tables0 = s.kernel.owned_table_count();
    // B-R4-5: the unchanged artifact-load manifest, nothing more.
    require(
        check_manifest(&ARTIFACT_MANIFEST).is_ok(),
        b"MANIFEST_EXCLUSIVE",
    );
    for slot in 0..SLOTS {
        register(s, slot, slot);
    }
    print_number(
        b"AIART:WEIGHTS:KERNEL_END:",
        ptr::addr_of!(crate::m2::__kernel_end) as u64,
    );
    print_number(b"AIART:WEIGHTS:GENERAL_FREE:", s.free_count() as u64);
    admit(s);
    create_filling(s, 1);
    store().handles[0] = grant(s, VERIFIER, Right::Verify).unwrap();
    store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
    // No FILL grant: this profile is kernel-filled (no ring-3 fill).
    require(store().registry.grants() == 2, b"GRANT_COUNT");
    s.audit();
    print_digest(b"AIART:WEIGHTS:DIGEST:REFERENCE:", &REFERENCE);
    pass(b"WEIGHTS_MANIFEST");
}

pub(in crate::m2::m3) fn poll(s: &mut State) {
    require(s.ticks < TIMEOUT && !s.unexpected, b"TIMEOUT_OR_UNEXPECTED");
    if s.fault {
        require(store().fault.is_some(), b"UNOBSERVED_FAULT");
    }
    loop {
        if !step(s) {
            return;
        }
        phase().stage += 1;
        store().case = 0;
    }
}

/// `artifact_read` reads the weight frames; the ring-3 fill calls do not
/// exist in this profile; every other call is the unchanged handler.
pub(in crate::m2::m3) fn syscall(
    s: &mut State,
    slot: usize,
    number: u64,
    a: [u64; 6],
) -> (i64, u64) {
    let result = match number {
        0xA2 => read(s, slot, a),
        0xA4 | 0xA5 => Err(E_NOSYS),
        _ => return super::syscall(s, slot, number, a),
    };
    match result {
        Ok(rdx) => (0, rdx),
        Err(code) => (code, 0),
    }
}

fn step(s: &mut State) -> bool {
    let v = store().handles[0];
    let h = store().handles[1];
    let end = BASE + PAGES as u64 * PAGE;
    match phase().stage {
        0 | 9 => return fill_chunk(),
        1 | 10 => seal(s),
        // B-R4-1: nothing maps before verification.
        2 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_STATE, b"WEIGHTS_MAP_UNVERIFIED");
            require(
                entry2(s, HOLDER) == 0 && links() == 0,
                b"WEIGHTS_UNVERIFIED_ENTRY",
            );
            pass(b"WEIGHTS_MAP_UNVERIFIED_REFUSED");
        }
        3 | 11 => {
            if store().pending[VERIFIER].is_none() {
                phase().started = clock();
            }
            let Some(r) = run(s, VERIFIER, READALL, [v, OUT, READ_CHUNK, 0, LENGTH, 0]) else {
                return false;
            };
            let flipped = u64::from(phase().stage == 3);
            require(
                rax(r) == 0 && r[1] == LENGTH && r[3] == flipped && cursor() == LENGTH,
                b"WEIGHTS_READ_ALL",
            );
            print_number(b"AIART:WEIGHTS:READ_CALLS:", r[2]);
            print_number(b"AIART:WEIGHTS:READ_CYCLES:", clock() - phase().started);
        }
        // B-R4-1 negative: the bytes in the frames differ from the reference.
        4 => {
            let Some(r) = run(s, VERIFIER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_MISMATCH, b"WEIGHTS_MISMATCH");
            require(live_state() == Some(Life::Rejected), b"WEIGHTS_REJECTED");
            print_digest(b"AIART:WEIGHTS:VERIFIER_DIGEST:", &store().submitted);
        }
        5 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, E_STATE, b"WEIGHTS_MAP_REJECTED");
            require(
                entry2(s, HOLDER) == 0 && links() == 0,
                b"WEIGHTS_REJECTED_ENTRY",
            );
            pass(b"WEIGHTS_REJECTED_NOT_MAPPED");
        }
        6 => {
            while let Some(&slot) = [VERIFIER, HOLDER].get(store().case) {
                if !run_fatal(s, slot, EXIT, [0; 6]) {
                    return false;
                }
                take_exit(slot, b"WEIGHTS_EXIT_1");
                store().case += 1;
            }
            require(store().registry.grants() == 0, b"WEIGHTS_GRANTS_1");
        }
        7 => return release(s),
        8 => {
            create_filling(s, 2);
            respawn(s, VERIFIER);
            store().handles[0] = grant(s, VERIFIER, Right::Verify).unwrap();
            respawn(s, HOLDER);
            store().handles[1] = grant(s, HOLDER, Right::Map).unwrap();
            pass(b"WEIGHTS_GENERATION_2_CREATED");
        }
        12 => {
            let Some(r) = run(s, VERIFIER, 0xA1, [v, DATA + DIGEST, 32, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"WEIGHTS_VERIFY");
            require(live_state() == Some(Life::Verified), b"WEIGHTS_VERIFIED");
            require(store().submitted == REFERENCE, b"WEIGHTS_DIGEST");
            print_digest(b"AIART:WEIGHTS:VERIFIER_DIGEST:", &store().submitted);
        }
        13 => {
            let Some(r) = run(s, HOLDER, 0xA0, [h, OUT, 16, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"WEIGHTS_MAP");
            require(
                read_word(s.processes[HOLDER].physical(OUT)) == BASE
                    && read_word(s.processes[HOLDER].physical(OUT + 8)) == LENGTH
                    && links() == 1,
                b"WEIGHTS_MAP_RESULT",
            );
            require(
                entry2(s, HOLDER) & !paging::ACCESSED == tables()[0] | paging::ARTIFACT_LINK_FLAGS,
                b"WEIGHTS_MAP_ENTRY",
            );
            s.audit_process(HOLDER);
            require(
                s.processes[HOLDER].count < USER_QUOTA,
                b"WEIGHTS_QUOTA_CHARGED",
            );
        }
        // B-R4-2 native: pattern up to LENGTH, zero to the end of the last page.
        14 => {
            let Some(r) = run(s, HOLDER, SCAN, [BASE, LENGTH, end, 0, 0, 0]) else {
                return false;
            };
            require(
                r[0] == 0 && r[1] == LENGTH / 8 && r[2] == 0,
                b"WEIGHTS_SCAN",
            );
            let b = binding();
            paging::audit_weight_tables(
                s.frames,
                pool(),
                &s.kernel,
                b.id,
                b.generation,
                &tables()[..phase().tables],
                list(),
            );
            pass(b"WEIGHTS_VERIFIED_MAPPED");
        }
        15 => {
            let Some(r) = run(s, HOLDER, 0xA3, [h, 0, 0, 0, 0, 0]) else {
                return false;
            };
            expect(r, 0, b"WEIGHTS_UNMAP");
            require(entry2(s, HOLDER) == 0 && links() == 0, b"WEIGHTS_UNMAPPED");
        }
        16 => {
            while let Some(&slot) = [VERIFIER, HOLDER, PEER, FILLER].get(store().case) {
                if !run_fatal(s, slot, EXIT, [0; 6]) {
                    return false;
                }
                take_exit(slot, b"WEIGHTS_FINAL_EXIT");
                store().case += 1;
            }
        }
        17 => {
            require(
                s.processes[..SLOTS]
                    .iter()
                    .all(|p| p.status == Status::Dead),
                b"FINAL_PROCESSES",
            );
            require(
                links() == 0 && store().link.is_none() && store().registry.grants() == 0,
                b"FINAL_LINKS",
            );
            // Every probe is dead, so no kernel entry polls again: finish the
            // chunked release here, in at most FINAL_RELEASE_CYCLES steps.
            for _ in 0..FINAL_RELEASE_CYCLES {
                if release(s) {
                    return finish(s);
                }
            }
            fail(b"WEIGHTS_RELEASE_BOUND")
        }
        _ => fail(b"STAGE"),
    }
    true
}

fn finish(s: &mut State) -> ! {
    let stats = m4::engine().stats();
    require(
        stats.processes == 0
            && stats.handles == 0
            && stats.nodes == 0
            && stats.artifact_map_objects == 0
            && stats.artifact_verify_objects == 0
            && stats.artifact_fill_objects == 0
            && m4::engine().check_invariants(),
        b"FINAL_ENGINE",
    );
    let kernel_tables = s.kernel.owned_table_count();
    require(
        s.free_count() + (kernel_tables - store().kernel_tables0) == store().free0,
        b"FRAME_RECOVERY",
    );
    print_number(b"AIART:WEIGHTS:RELEASES:", store().released);
    print_number(
        b"AIART:WEIGHTS:POOL_FREE:",
        pool().availability().free as u64,
    );
    print_number(b"AIART:FREE_FRAMES:", s.free_count() as u64);
    serial::write(b"AIART:WEIGHTS:CLEANUP:PASS\nAIART:WEIGHTS:PASS\nM1:PASS\n");
    serial::exit(0x10)
}

// ---- artifact_read over the weight frames ----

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

/// `copy_out` with the source in the weight frames, read only through the
/// RO/NX weight scratch helper (K answer Q2/Q3 d).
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
            paging::weight_physical_read(list()[index], |page| {
                for i in 0..part {
                    // SAFETY: Sealed weight frame through the RO/NX scratch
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

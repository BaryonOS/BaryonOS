# Executable kernel and security contract M2–M4

Date: 26 October 2026. Status: **chosen implementation basis, not yet implemented or tested in QEMU**. This document settles the architecture choices for the first isolation and capability trials. The builder carries them out; doing general research again is not a precondition. Revision requires a concrete counterexample test, incompatibility or measured problem, plus a decision with a migration path.

This is an own Rust microkernel. seL4 serves as a public knowledge source for capabilities, not as an underlying kernel, adopted ABI or security proof. The source describes capabilities as rights to kernel objects; the precise tables, limits and protocols below are **own project choices** [K3]. The seL4 proofs too have explicit assumptions and apply exclusively to the configurations described there [K4].

## 1. Fixed first configuration

| Component | Decision |
|---|---|
| Machine | The M1 profile: QEMU q35, TCG, x86_64, one CPU, 256 MiB RAM, no network or host disk |
| Kernel | Rust `no_std`, `panic=abort`, `x86_64-unknown-none`, `code-model=small`; minimal assembly |
| Boot compatibility | Existing M1 `BootInfo` v1.1, 128 bytes; physical pointers; kernel VA=PA=`0x02000000`, reserved range 32–64 MiB less one page |
| Page size | Own four-level paging, exclusively 4 KiB pages; no huge pages, PCID, demand paging or userspace MMIO |
| Processes | At most 16 processes; exactly one thread per address space; no shared user memory |
| Executables | Own small static ELF64 test programs, System V calling convention, no host libc, TLS or dynamic linker |
| Kernel objects M4 | Only endpoints and capability nodes; no general object, frame or process creation by apps |
| Creation | A bounded, built-in test manifest creates processes, memory and endpoints; later a separate management service replaces this |
| API | Own ABI version 1, register-based syscalls via `int 0x80`; bounded, non-blocking IPC |

The Rust target documentation confirms that this target has no `std`/standard allocator, by default uses no vector or floating-point registers and by default chooses the `kernel` code model. Therefore `small` is an explicit override here for the low addresses [K2]. Kernel and first user programs use the same scalar code generation; extra target features are not permitted in this phase.

M2 copies and validates BootInfo and the complete UEFI memory map before reuse of any memory. Use the descriptor stride from BootInfo, not `size_of` of a self-devised UEFI struct. All additions, counts and address ranges are checked for overflow. Version, flags and reservations follow [BOOT-AND-TOOLCHAIN.md](BOOT-AND-TOOLCHAIN.md); do not change the boot ABI here.

## 2. Memory, ownership and exceptions

### Address space

All ranges are half-open: the end address is not included. Each address space has its own PML4 and PDPT. Under PML4[0], PDPT[0] points to shared supervisor tables for the area below 1 GiB; PDPT[1] to own user tables for 1–2 GiB. Never share a table with process-specific user entries between processes. The kernel mappings are identical and exclusively supervisor; user mappings differ per process.

| Virtual range | Use and access policy |
|---|---|
| `0x00000000–0x00001000` | Unmapped; null page |
| `0x00001000–0x40000000` | Supervisor-only identity area; map exclusively actually needed RAM pages and explicit boot reservations, never gaps or devices automatically |
| `0x02000000–0x03FFF000` | Kernel reservation within this supervisor area; map image pages according to ELF segment rights |
| `0x40000000–0x60000000` | User ELF segments; first text at `0x40000000`; only actually loaded segments present |
| `0x60000000–0x60010000` | First fixed user heap, 64 KiB, read/write, NX |
| `0x7ffee000–0x7ffef000` | Unmapped lower stack guard |
| `0x7ffef000–0x7ffff000` | User stack, 64 KiB, read/write, NX |
| `0x7ffff000–0x80000000` | Unmapped upper stack guard |
| Other | Unmapped for userspace |

A user ELF may only supply non-overlapping `PT_LOAD` segments within the ELF range. Reject writable+executable segments, unequal page offsets of file/VA, overflow, missing executable entry, segment overlap at page level and unknown mandatory features. Zero the entire allocated memory before copying; `p_memsz - p_filesz` remains zero. Start `RIP=e_entry`, `RSP=0x7ffff000-8`, with zero at the dummy return position and other general registers zero. `_start` does not return.

Intel describes that U/S permission applies across the paging levels and that CR0.WP also binds supervisor writes to write permissions; NX prevents execution on pages marked for it. Interrupt/exception gates and privileges form the other half of the boundary [K1, chapters 4–6]. Chosen configuration: NX mandatory, `EFER.NXE=1`, `CR0.WP=1`; user PTEs have U/S=1 at all involved levels. Kernel leaves stay U/S=0, even when they share a higher table with user pages.

Text is RO/X, rodata RO/NX, data/heap/stacks RW/NX. **No writable alias of an executable physical frame:** the supervisor identity alias of user text is also RO/NX. Frame classification and mapping changes check all aliases. An executable frame only returns to the allocator after all mappings have been removed and TLB invalidations completed. Initially no JIT or runtime permission switching by apps.

### Frame management

Each 4 KiB frame has exactly one owner/status: `Reserved`, `Free`, `Kernel`, `PageTable(asid)` or `User(pid, kind)`. No shared user frames in M3/M4. A fixed bitmap plus metadata array suffices; large/growing allocations are not needed at the syscall boundary.

1. Initially take only `EfiConventionalMemory` as a candidate for `Free`, without runtime, nonvolatile or special attributes; explicitly subtract all boot reservations, kernel, map buffer, BootInfo, loader and stack. Overlapping or contradictory descriptors are a boot error.
2. Build own GDT, TSS, IDT and page tables, including current code/stack/map, and switch to own CR3 before interrupts or user mode are enabled. Firmware handlers and services are not a recovery path.
3. M2–M4 do not reclaim `Loader*`, `BootServices*`, ACPI or runtime areas. That temporarily costs RAM and avoids an implicit lifetime contract; later reclamation gets separate tests.
4. Zero a frame before assignment to another process and before return to `Free`. Physical addresses never leave as unrestricted app rights.
5. CR4.PCIDE and PGE stay off. A process switch reloads CR3; every mapping change gets the correct local invalidation before reuse. No remote TLB protocol as long as there is one CPU.

### CPU context and fault policy

GDT selectors: kernel code `0x08`, kernel data `0x10`, user data `0x1b`, user code `0x23`, 64-bit TSS `0x28`. TSS.RSP0 points on every switch to an own 16 KiB kernel stack with unmapped guards; double fault and NMI have separate IST stacks. Save all general registers. DS/ES/FS/GS are initialised in a controlled way; FS/GS bases are zero; user setting of these and FSGSBASE are off. Debug registers are not shared.

First user mode supports no x87/MMX/SIMD register state: `CR0.EM=1`, `TS=1`, `MP=1`; `CR4.OSFXSR=0`, `OSXSAVE=0`. An attempt that uses this register state ends in a user fault; the handler does not enable the feature after all. Scalar instructions such as fences are not automatically excluded by this. This is a temporary execution profile choice, not a limitation of the product ambition. SIMD/AI comes later with full context saving and separate leak tests [K1, chapter 13].

Normal interrupt gates are DPL0; only `0x80` is DPL3. Use `iretq`, not `sysret`. On return: checked user selectors, user RIP in executable page, user RSP in permitted stack, reserved RFLAGS bits correct; preserve only arithmetic flags CF/PF/AF/ZF/SF/OF and set fixed bit1+IF. IOPL/NT/VM/DF/TF/AC are zero. The entry stub executes `cld` before Rust. NMI performs no scheduler, allocator or capability mutations.

`CR4` has SMEP, SMAP and UMIP set on a processor that reports them, and clear on one that does not; such a processor still starts. The kernel sets them directly after it has loaded its own page tables and stops when one does not stay on: a firmware may leave its own tables open to programs, and then the next instruction would fault. The other processors take the same `CR4`, and the wake from sleep restores it. The kernel reads and writes the memory of a program only through its own scratch alias, never through the program's address, so no kernel path needs `RFLAGS.AC` set. A program can set that flag and a gate keeps it. Every entry from user mode therefore loads clean flags before any Rust runs. The trials `test-m3-user-read`, `test-m3-user-write` and `test-m3-user-exec` let the kernel use a page of a program that has set AC; the processor must refuse each one. They also open the tables of the firmware to programs first, so an earlier switch of the protections ends the start. One kernel thread in the multiprocessor self-test (K06 step 5e) sets AC for itself, before any program runs.

The kernel reports at the start what the processor says about its own protections (`CPU:` lines). A processor whose report says `NEEDS_TABLES:KERNEL_MEMORY` gets no installation that stays before the kernel has the separate page tables that the line asks for. No code enforces this rule yet.

At the start the kernel reads what the processor says about its own protections and prints, as `CPU:` lines on the
serial port, which measures it needs (`kernel_core::protections`). No answer, an unknown maker or a missing microcode bit
counts as open. In a virtual machine the lines hold what the host reports. This only reports: it switches no measure on.

A user fault (`#PF`, `#GP`, `#UD`, `#NM`, etc.) terminates that process, records bounded local metadata and lets other processes continue. A kernel fault or double fault stops in a controlled way; do not try to continue a possibly damaged kernel. Fault logs contain no page content or secrets. On process exit: mark `Dying`, stop scheduling, close own endpoints, clean up cap rights, switch to a safe address space/stack and only then release frames/tables. Never release the active stack or active CR3 tables.

## 3. Scheduler with demonstrable progress

Use the legacy PIC/PIT path of this QEMU profile: remap IRQs to `0x20/0x28`, mask everything except PIT IRQ0, PIT channel 0 periodic with divisor 11932 (approximately 100 Hz), no concurrent APIC timer route. The task priority (CR8) stays 14 on this single-CPU path, so a fixed or lowest-priority interrupt that a device sends as a message waits, or returns at once for the vectors `0xf0` to `0xff`, and never reaches a vector without a gate. Priority 15 is not possible: KVM on an AMD processor asks for its turn to deliver IRQ0 with priority 15, which a task priority of 15 holds back for good. IRQ0 of the PIC goes past that priority, and so do messages of the kinds NMI, SMI, INIT and external, which only interrupt remapping can stop (issue #1857). Vector `0x27`, the answer of the PIC when a request fell away, returns at once. Initialisation and EOI code remain in the small arch layer; physical hardware support does not follow from this.

Round-robin without priorities, quantum one timer tick. States: `Ready`, `Running`, `Dying`, `Dead`. `yield` ends the turn. On the single-CPU scheduler, the kernel adds up the time that each process uses. At each tick, a process whose sum is more than half a tick counts as computing until its next turn, and one tick of time leaves its sum. A ready process that does not count as computing goes before one that does, for at most 64 turns and half of the time between two ticks; after that only if it had no turn since the last tick. Within each group the process whose last turn is the longest ago goes first (ADR-TURN-ORDER-20261223). Empty run queue: `sti; hlt` idle. Any context switch takes place at the end of an IRQ or syscall, after kernel mutations have completed. On the single-CPU scheduler, an ordinary system call (anything except `yield` and `exit`) that does not return -8 (Again) returns to its caller within the caller's current quantum without a new selection; a timer tick, `yield`, `exit`, a call that returns -8 (Again), a call that leaves the caller not `Ready`, termination and every fault select the next process (ADR-K-SCHED-CONTINUE-20261126; the SMP path keeps its own queue and continuation rule). Kernel work during M3/M4 is not preemptive; interrupts are masked during short, bounded critical sections. No waiting for I/O, lock spin, recursive fault handling or unbounded allocation in a syscall.

**Fairness contract:** with at most 16 permanently runnable processes, every process reaches the CPU within 16 scheduler selections when all of them compute until the tick. Otherwise a ready process waits for at most about two ticks of time for each other process (the argument is in ADR-TURN-ORDER-20261223), provided the bounded kernel operations terminate and ticks come on time. This is not a real-time guarantee in milliseconds. Measure maximum syscall duration and delayed ticks separately; do not explain away timer loss as a “fast kernel”. No user priorities or unbounded busy-wait within the kernel.

## 4. Syscall ABI v1 and safe copies

`RAX`=number; arguments in `RDI, RSI, RDX, R10, R8, R9`. On return: `RAX`=0 or negative error code, `RDX`=result or zero on error. Other general registers are preserved; RFLAGS follows the mask above. Unused arguments must be zero. All ABI fields are little-endian, fixed integer widths; no Rust `usize`, references, `bool` or enums in untrusted bytes.

| No. | Name / arguments | Result on success |
|---|---|---|
| `0x00` | `abi_info()` | RDX=`(1 << 32)` for major 1/minor 0 |
| `0x01` | `yield()` | RDX=0 |
| `0x02` | `exit(code)` | Does not return; code is local process metadata |
| `0x10` | `cap_close(handle)` | Closes local slot, also if object closed/node revoked |
| `0x11` | `cap_derive(handle, rights)` | New local handle with reduced rights |
| `0x12` | `cap_revoke(handle)` | Revocation of all descendants; own node remains valid |
| `0x20` | `ipc_send(endpoint, message_ptr, size)` | One message queued, RDX=0 |
| `0x21` | `ipc_recv(endpoint, message_ptr, size)` | One message received atomically, RDX=payload length |

M3 implements only `0x00–0x02`. M4 adds the rest. Unknown syscall gives `ENOSYS`. There is no userspace debug port, general kernel pointer, arbitrary physical mapping or global object lookup function.

**Copy rule:** first treat a user pointer as `u64`. Check canonical address, user range, `checked_add(len)`, maximum length, presence/ownership of every touched page and effective U/S and R/W rights. Output requires writable pages; a read-only input may be read-only. Only then, via a small documented unsafe routine, make a byte copy into a fully initialised kernel buffer. Do not construct a `&UserStruct`, borrowed user slice or unvalidated enum. Rust does not make misalignments, invalid values and aliasing violations valid, even within `unsafe` [K5].

The kernel reads input exactly once, validates the copy and never stores the original pointer in a queue. In this profile the same mapping and bytes cannot change during copying through a second user thread, shared frame, DMA or user unmap: those possibilities do not exist, and no process switch takes place within the copy. With future threads/SMP/shared memory this contract must first be replaced by pinned mappings and synchronisation; “pointer checked in advance” alone is then insufficient.

For IPC, `size` is exactly 320; otherwise `EMSGSIZE` before copying. On receive, first copy into a kernel buffer, validate all output pages, reserve all handles and then commit in one non-interruptible operation. A failed receive does not change the user buffer, queue or cap table. All unused output bytes are zero. The fixed 320-byte format prevents lengths that change during a second user read.

| Code | Meaning |
|---|---|
| `-1 EINVAL` | Unknown flags/rights, non-zero reserved, invalid combination |
| `-2 ENOSYS` | Syscall unknown or not in this milestone |
| `-3 EFAULT` | User range/page/effective rights invalid |
| `-4 EBADHANDLE` | Slot outside table, empty or generation mismatch |
| `-5 EACCESS` | Required right missing or delegation attempts to enlarge rights |
| `-6 ETYPE` | Wrong kernel object type |
| `-7 EQUOTA` | Process or global resource limit reached |
| `-8 EAGAIN` | No free place for this sender on send, or an empty queue on receive |
| `-9 ECLOSED` | Endpoint has been closed/stopped by owner |
| `-10 EREVOKED` | Existing local slot refers to revoked node |
| `-11 EMSGSIZE` | Wrong ABI size, payload >256 or cap_count >2 |

Validation order: syscall/unused args → ABI size → endpoint handle/generation/node/object/right → user buffer → message fields → resources → commit. Return values leak no object data before the rights check. An error changes no rights or resource ownership.

### REL-05 S7 private completion (TEST profile)

S7 uses the current `m2` kernel with a dedicated TEST profile. The three
calls below return `-2 ENOSYS` in other profiles. A combined S7 and
`native-smp-legacy` build must fail. The existing ABI version applies.
`0xB3`–`0xBF` remain reserved. These rows specify the planned native dispatch.
The [private completion state](../../crates/capability-core/src/anchor_completion.rs)
is exercised by a host test in the current checkpoint.

| No. | Name | Submit operands (phase 0) | Collect operands (phase 1) |
|---|---|---|---|
| `0xB0` | `anchor_read` | handle, 0, 0, 0, 0, 0 | handle, ticket, output pointer, 32, 1, 0 |
| `0xB1` | `anchor_extend` | handle, input pointer, 64, 0, 0, 0 | handle, ticket, 0, 0, 1, 0 |
| `0xB2` | `anchor_instance` | handle, 0, 0, 0, 0, 0 | handle, ticket, output pointer, 32, 1, 0 |

The columns list the six `u64` arguments in register order. The kernel derives
the domain from the caller's live manifest-bound `ANCHOR` object. The
64-byte input to `anchor_extend` is the expected chain followed by the store
digest, each 32 bytes. Submission validates and copies input in the syscall.
It returns a nonzero, non-wrapping boot-local ticket in RDX and queues at most
one request per domain. Submission establishes no commit outcome.
The TEST profile permits at most four attempted `NV_Extend` commands per
domain per boot (N04's three S5 commits plus one spare). The budget is
checked and charged at the deferred mutation boundary, after the compare
read and live-authority check. A fifth attempt returns `RateLimited` without
writing; it is never retried automatically.

Collection rechecks the caller, object generation, operation and ticket.
A pending operation returns `-8 EAGAIN`. After successful collection, RDX
contains `0` (success), `1` (Unavailable), `2` (Corrupt), `3` (Conflict)
or `4` (RateLimited). Successful read and instance copy exactly 32 bytes.
The kernel consumes the completion only after this copy succeeds. An
operation error leaves the output untouched. The bounded, empty-condition
form of `ipc_wait` may wait until the next monotonic tick before another
collection. The private completion slots use no new IPC endpoint or sender.

Delivery expires at the submission tick plus 1,000, or when the PID or anchor
authority becomes invalid. A queued request is dropped. A started operation
keeps its transport state until it finishes, cancels or quarantines. The
kernel discards its expired result. An extend may have reached the TPM even
if its result was lost. A subsequent authoritative read reconciles that
uncertainty when the transport settles. Automatic resubmission is forbidden.
An extend is reported as successful only after the prescribed read-back.

Sources: [cold-freshness anchor](COLD-FRESHNESS-ANCHOR.md) and
[K's interface review](https://github.com/BaryonOS/BaryonOS/issues/529#issuecomment-7226874939).

### L01 S1 artifact window (`native-ai-artifact` TEST profile)

ADR-L01-ARTIFACT-MAP-20261127 maps one sealed, verified, read-only and
non-executable artifact (model weights) into a process at PDPT entry 2. The
four calls below exist only in the `native-ai-artifact` TEST profile and
return `-2 ENOSYS` in every other profile. `0xA4` and `0xA5` belong to
the ring-3 fill path (subsection below); only the `native-ai-artifact-load`
TEST sub-profile dispatches them, and they return `-2` everywhere else,
including in `native-ai-artifact` alone; `0xA6`–`0xAF` stay reserved and return `-2` in every profile. The existing ABI version applies. The
`native-ai-artifact` profile dispatches them
([`ai_artifact.rs`](../../kernel/src/m2/m3/ai_artifact.rs), runner
`tools/run_ai_artifact.py`) over a kernel-filled synthetic artifact. The reference
digest is a build-time host SHA-256 of that synthetic pattern; the ring-3 verifier
computes the SHA-256 of the bytes it reads through `artifact_read` itself
(sha2 0.10.9, force-soft) and submits that digest with `artifact_verify`, and the
kernel writes no digest into the verifier. The verifier is trusted (design §4.4,
V2), and a synthetic artifact shows the verification mechanism, not model
integrity. The
[artifact state machine and registry](../../crates/kernel-core/src/artifact.rs)
and the [rights](../../crates/capability-core/src/lib.rs) are also host-tested.

| No. | Name | Arguments (register order) | Result on success | Right |
|---|---|---|---|---|
| `0xA0` | `artifact_map` | handle, output pointer, 16, 0, 0, 0 | 16 bytes `{base: u64, length: u64}` written, RDX=0 | `ARTIFACT_MAP` |
| `0xA1` | `artifact_verify` | handle, digest pointer, 32, 0, 0, 0 | RDX=0; the artifact is `Verified` | `ARTIFACT_VERIFY` |
| `0xA2` | `artifact_read` | handle, buffer pointer, length 1–65,536, 0, 0, 0 | RDX=bytes copied, 0 at the end | `ARTIFACT_VERIFY` |
| `0xA3` | `artifact_unmap` | handle, 0, 0, 0, 0, 0 | RDX=0; PDPT entry 2 is empty | `ARTIFACT_MAP` |

No artifact address, length or offset is accepted from user space: the
kernel returns base and exact length and keeps the read cursor in the artifact
state. The only digest from user space is the one the trusted verifier reports
to `artifact_verify`; the kernel compares it with the reference digest pinned
in the boot manifest, which never comes from user space. The artifact rights
(`ARTIFACT_MAP`, `ARTIFACT_VERIFY` and, for the fill path, `ARTIFACT_FILL`) are
manifest-only and non-delegable, never imply each other, are pairwise never held
by one process at the same time (`create` refuses with `-5 EACCESS`), are never
granted as MAP or VERIFY to the process that held one generation's FILL right
within that generation (the artifact registry refuses it), and are
granted only to named system principals of the boot manifest, never through an
application manifest.

Validation order: unused arguments and length → right (`-4`, `-5`, `-6` from
the capability engine) → binding of the handle to the live artifact
generation → user buffer (the copy rules above; any pointer range reaching
`0x80000000`, including the artifact window itself, gives `-3 EFAULT`) →
artifact state → commit. Every refusal leaves the state, read cursor, link
count, PDPT entry 2 and the caller's buffer unchanged. The one exception is
`-32 EMISMATCH`, a verdict rather than a refusal: it moves the artifact to
`Rejected` and changes nothing else. `artifact_read` checks
all of up to 17 destination pages before copying a byte.

Artifact-specific codes. K confirmed these numbers and the 16-byte `artifact_map`
output on 2 December 2026 ([#688 review](https://github.com/BaryonOS/BaryonOS/pull/688#issuecomment-7342587570));
no other profile assigns them. Because a grant is bound before `Verified`,
`artifact_map` checks the artifact state again at map time.

| Code | Meaning |
|---|---|
| `-10 EREVOKED` | The handle is bound to an earlier artifact generation |
| `-30 ESTATE` | Wrong artifact state, for example map before `Verified`, read or verify after `Verified` or `Rejected` |
| `-31 EINCOMPLETE` | `artifact_verify` before the read cursor reached the length |
| `-32 EMISMATCH` | Digest differs; the artifact is now `Rejected` and never links |
| `-33 EBUSY` | `artifact_map` while PDPT entry 2 is already linked |
| `-34 ENOTMAPPED` | `artifact_unmap` without a link |

Link accounting is serial on the single CPU of this profile. Process exit
and termination unlink a remaining link before the address space is
destroyed, and closing the `ARTIFACT_MAP` handle unlinks it and drops the
grant. A separate boot that fires the `Paging::destroy` linked-window
assertion is waived by K ([#703 review](https://github.com/BaryonOS/BaryonOS/pull/703#issuecomment-7343467266)):
that path is unreachable behind the unlink in process cleanup. A new artifact generation is refused while a grant bound to the
previous generation survives, and generations are never reused. Sources:
[model mapping design](LOCAL-AI-L01-MODEL-MAPPING.md) sections 4–5,
[K's interface answers](https://github.com/BaryonOS/BaryonOS/issues/534#issuecomment-7219369139)
and [B's rights review](https://github.com/BaryonOS/BaryonOS/pull/633#issuecomment-7222078227).

#### L01 R3 ring-3 fill path (`native-ai-artifact-load` TEST dispatch)

Status: the policy below is implemented and host-tested in
[`kernel-core`](../../crates/kernel-core/src/artifact.rs) (fill counter,
`write`, seal precondition, single fill grant per generation,
`artifact_write_plan`) and
[`capability-core`](../../crates/capability-core/src/lib.rs) (`ARTIFACT_FILL`,
bit `1 << 20`, allocated by K on #777, pairwise exclusion). Since R3c slice 2a (#822), the TEST
sub-feature `native-ai-artifact-load` dispatches `0xA4` and `0xA5`
(`fill_write`, `fill_seal` in [`ai_artifact.rs`](../../kernel/src/m2/m3/ai_artifact.rs)):
the `ARTIFACT_FILL` check first, then the argument words, then the whole
source plan. Since R3c slice 2b, the load manifest grants `ARTIFACT_FILL` to
a fourth named `System` principal (`l01-filler`). The native evidence covers
the refusals, three aborted fills and a complete ring-3 fill, seal, verify and
map. The loader path follows in slice 3. The
`native-ai-artifact` profile alone keeps returning `-2` for `0xA4`–`0xAF`.
In `native-ai-artifact` the kernel test fill already goes through the same
bounded fill counter. Decision: implementation addendum of 3 December 2026
under ADR-L01-ARTIFACT-MAP-20261127.

| No. | Name | Arguments (register order) | Result on success | Right |
|---|---|---|---|---|
| `0xA4` | `artifact_write` | handle, source pointer, length 1–65,536, 0, 0, 0 | RDX=bytes written (equal to the length) | `ARTIFACT_FILL` |
| `0xA5` | `artifact_seal` | handle, 0, 0, 0, 0, 0 | RDX=0; the artifact is `Sealed` | `ARTIFACT_FILL` |

- `artifact_write` works only in `Filling`. It writes at a kernel-held fill
  counter, with no caller offset. The fill counter is separate from the
  verifier's read cursor, which stays 0 until `Sealed`.
- A length of 0, above 65,536, or ending past the artifact length gives
  `-1 EINVAL`, with nothing copied and the counter unchanged. There is no
  partial write.
- The source must lie wholly in the filler's own user pages below
  `0x80000000`. A guard page, a foreign page, kernel memory or the artifact
  window gives `-3 EFAULT`, with the counter unchanged. All of up to 17 source
  pages are checked before a byte is copied.
- `artifact_seal` is explicit; the last write never seals. It gives
  `-31 EINCOMPLETE` until the fill counter equals the length, and `-30 ESTATE`
  outside `Filling`. Before the artifact turns `Sealed`, every frame loses its
  writable alias, exactly as in S1.
- One `ARTIFACT_FILL` grant exists per artifact generation, and only in `Empty`
  or `Filling`. It is never issued again for that generation, also after it was
  dropped.
- A filler that exits, faults or closes its `ARTIFACT_FILL` handle during
  `Filling` releases that generation at once, also when nothing was written.
  It turns `Released` in the teardown or close path, so `artifact_read`,
  `artifact_verify` and `artifact_map` give `-30 ESTATE`. The kernel then frees
  and zeroes its frames and retires it. The surviving grants of that
  generation then give `-10 EREVOKED`, and a retry starts from a new, empty
  generation. A partial fill is never resumed. A filler that leaves after
  `artifact_seal` changes nothing.
- Weight frames are never a DMA target in any state. In R3c the loader reads
  through the block broker into its private buffer, and the kernel copies from
  there (B F6). Its block scope is `BLOCK_READ` only, non-delegable, limited to
  the artifact's LBA extent on a disposable read-only image device (B F8).
- Validation order: as for `0xA0`–`0xA3`, with the source range in place of the
  output buffer.

R3c slice 3 candidate (native and hosted evidence pending): the opt-in load
profile's broker discovers only QEMU's fixed primary virtio-blk function
`00:05.0`, requires its negotiated read-only mode and exactly 24,573 sectors
of capacity, and offers only `0x40 READ` and `0x41 POLL`. The disposable image
has four prefix sectors and exactly 24,569 artifact sectors, starting at LBA
4. The logical length remains `12,578,824` bytes; the final sector's 504 zero
padding bytes are never copied to the artifact. The kernel grants the named
filler `BLOCK_READ` on this one extent without `DERIVE`, `TRANSFER`, `WRITE` or
`FLUSH`. A request beyond the last relative sector or across a 512-byte sector
boundary is refused before device submission. The ring-3 filler also attempts
`0x42 WRITE` and `0x43 FLUSH` with its READ-only handle and requires both to
return `-2` before the first read; the runner must verify the image hash is
unchanged. Five kernel-owned, pinned pages are the only DMA descriptor targets;
`POLL` copies a canonical 320-byte reply
to the filler's private buffer, and the filler copies only its declared data
bytes into the private `artifact_write` source buffer. A broker error or filler
death does not invoke `artifact_seal` or resume the partial generation. These
are implementation claims awaiting the source-bound native gate, not L01
criterion acceptance.

Sources: [B's ruling F1–F8](https://github.com/BaryonOS/BaryonOS/issues/534#issuecomment-7376500012),
[K's conditions](https://github.com/BaryonOS/BaryonOS/issues/534#issuecomment-7376628858)
and [G's addendum ruling](https://github.com/BaryonOS/BaryonOS/issues/534#issuecomment-7376660770).

### A03 session principal (`test-session-principal` and `native-task-grant-volume` profiles)

ADR-K-SESSION-PRINCIPAL-20261202 gives the A03 session principal the block
`0xD0`–`0xDF`. The five calls below exist in the single-CPU
`test-session-principal` TEST profile. The single-CPU
`native-task-grant-volume` profile (A03 slice K, #536) has only the
observer calls `0xD0` and `0xD1`; its manifest binds the sessions, no process
there holds `SESSION_ISSUE`, and `0xD2`–`0xD4` return `-2 ENOSYS` before
argument validation. That profile is a QEMU acceptance fixture for the
observer path, not a product issuer model: the boot manifest, not a
process, opens and binds the sessions. In a product with a sign-in
(`native-sign-in`) init has `SESSION_ISSUE` and uses `0xD2`–`0xD4`; there `0xD0`
and `0xD1` return `-2 ENOSYS` for everybody. Every other profile returns
`-2 ENOSYS` for all five, and every profile does so for the reserved
numbers `0xD6`–`0xDF`. `0xD5 assist_of` (U04 S3b) exists in a product with a
sign-in, for the compositor alone, and in the TEST profiles
`test-session-assist`, `test-session-assist-census` and `test-window-session-assist`
(docs/implementation/A03-SESSION-KERNEL-FIXTURE.md), and answers `-2 ENOSYS` before argument validation everywhere else. These
are syscall numbers in RAX for `int 0x80`; they are unrelated to the LAPIC
timer IDT vector `0xd0`. The existing ABI version applies. Every unused
argument must be 0, else `-1 EINVAL`. The engine checks the right on the
handle; a refused call writes nothing. Output records, refusal codes and the
native cases are in the [A03 session kernel fixture](A03-SESSION-KERNEL-FIXTURE.md).

| No. | Name | Arguments (register order) | Result on success | Right |
|---|---|---|---|---|
| `0xD0` | `session_of` | handle, PID, output pointer, 0, 0, 0 | 40-byte record written, RDX=0 | `SESSION_OBSERVE` |
| `0xD1` | `session_query` | handle, key, output pointer, 0, 0, 0 | 40-byte record written, RDX=0 | `SESSION_OBSERVE` |
| `0xD2` | `session_open` | handle, user ID, 0, 0, 0, 0 | RDX=new key | `SESSION_ISSUE` |
| `0xD3` | `session_set_state` | handle, key, state (1 Active, 2 Locked), 0, 0, 0 | RDX=`unlock_epoch` | `SESSION_ISSUE` |
| `0xD4` | `session_retire` | handle, key, 0, 0, 0, 0 | RDX=number of bound processes ended | `SESSION_ISSUE` |

### H03-T3b AUDIO right (TEST profiles)

ADR-H-AUDIO-HW-OWNER-20261127 B1/B2 gives the audio output right the rights
bit `AUDIO = 1 << 21` and the syscall block `0xC0`–`0xCF` (row 5 spec,
[#564](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7547082468)).
The single-CPU TEST profile `test-h03-audio-right` (row 3's IPC case plus the
right) has `0xC0` only. The boot manifest is the only issuer: it creates one
AUDIO object for the ring-3 broker through `create_audio`, and a second create
returns `-7 Quota`. The right carries no `DERIVE`, `TRANSFER` or `REVOKE`, so
`derive`, `bootstrap_delegate` and attachment to a message are refused with
`-1 EINVAL`; close and broker exit end the object. AUDIO grants no DMA, MMIO,
port I/O or device memory. The single-CPU `test-h03-audio-pcm` profile also has
`0xC0` and alone implements `0xC1`. All other profiles return `-2 ENOSYS`
for unsupported calls, including `0xC1` in row 5. All profiles reserve
`0xC2`–`0xCF` and return `-2 ENOSYS`. The existing ABI version applies. Every unused
argument must be 0, else `-1 EINVAL`.

| No. | Name | Arguments (register order) | Result on success | Right |
|---|---|---|---|---|
| `0xC0` | `audio_status` | handle, 0, 0, 0, 0, 0 | RAX=0, RDX=0 | `AUDIO` |
| `0xC1` | `audio_submit` (PCM test only) | handle, offset, length, 0, 0, 0 | RAX=0, RDX=0 | `AUDIO` |

After checking authority, the kernel verifies the caller's own writable,
non-executable PCM page at `DATA + 0x4000`. Offset and length describe a
frame-aligned, in-page range of exactly one negotiated period. The kernel
copies the bytes into a bounded driver slot. No user pointer or device right
is transferred. A missing device or invalid range returns `Invalid`, a
temporarily unavailable slot returns `Again`, and RDX remains zero.
The fixture uses 480 stereo PCM16 frames at byte offset 2176. This is a
synthetic broker test with no application playback or physical audio claim.

`audio_status` checks the handle through the engine only. A handle of another
type returns `Type`, an unknown handle `BadHandle`. Every result, including
success, leaves authority and queues unchanged; the kernel asserts this with
the CE4 authority snapshot around the call. Native cases are in
[h03-audio-right-20261209](../verification/h03-audio-right-20261209/README.md).

## 5. Capability and IPC model

### Handles and rights

A handle is `u64 = (generation:u32 << 32) | slot:u32`. Every process table has 256 slots; slot 0 is always invalid. Generation starts at 1, increases on close and never becomes 0. A slot with maximum generation is permanently retired on close. Never wraparound/ABA. Lookup uses **only the cap table of the calling process context**, never a PID supplied by userspace.

A handle is not a cryptographic secret. A number from process B gives A no access to B's table. If that number happens to coincide with a valid own slot of A, A obtains exclusively the right that A already held. The authority lies in kernel metadata, not in hard-to-guess digits; quantum computers do not change that lookup contract.

Rights bits for `Endpoint`: `SEND=1`, `RECV=2`, `DERIVE=4`, `TRANSFER=8`, `REVOKE=16`; all other bits invalid. `derive` requires DERIVE, and `new_rights & !old_rights == 0`. Mask 0 is permitted but gives no operation right. RECV stays with the endpoint owner: transfer with RECV is refused; an own local derivation may keep RECV. SEND says nothing about authority to use files, network or devices.

Each cap slot refers to a kernel node with object ID/generation, rights, parent node ID/generation, issuer PID and status. Nodes form a tree with maximum depth 8, where a root has depth 0; at most 1024 nodes in total. Object and node IDs also use generation counters internally without wraparound. Parent nodes remain as long as children exist, even after their last local handle is closed. Refcounts include local slots, children and queue references; reclaim only at zero.

`cap_revoke` requires REVOKE and marks all descendants revoked, also elsewhere in other processes or still in a queue. Scan at most 1024 nodes with at most 8 parent steps per node, and at most 1024 queue places; no dependence on table order or unbounded tree recursion. Revoked slots remain recognisable until `cap_close`, but give no access. `cap_close` alone does not revoke descendants. Process exit revokes all nodes in its slots and the nodes/descendants issued by that process; issuer PID is retained for this. No lasting rights arise from a dead delegator in this first profile.

### Message format and transaction

This is a format description, not an already existing implementation:

```rust
#[repr(C)]
struct IpcCapV1 { handle: u64, rights: u64 }
#[repr(C)]
struct IpcMessageV1 {
    sender_pid: u64,  // offset 0; must be 0 on send; filled by the kernel on receive
    tag: u64,         // offset 8; free-form app data, not authorization
    len: u32,         // offset 16; 0..=256
    cap_count: u32,   // offset 20; 0..=2
    reserved: u64,    // offset 24; 0
    caps: [IpcCapV1; 2], // offset 32; 32 bytes
    data: [u8; 256],  // offset 64; total 320 bytes, alignment 8
}
```

Unused cap descriptors and bytes after `len` must be zero on send; this yields a canonical, checkable representation. `sender_pid` comes from the kernel context and is never proof of substantive authority for a service. PIDs are monotonic `u64` without reuse/wrap within the same boot.

Send makes a snapshot; validates endpoint SEND, all caps to be transferred, TRANSFER and rights reduction; then reserves all node and queue places. Transfer is a **copy via a new derived node**, not a move. The source handle remains valid. A failed send leaves nothing behind. At most 16 messages per endpoint, FIFO, no waiting kernel threads. A process that already has a message in the queue, and the receiver when it sends to itself, leaves a free place for each other process that may send and has none there (ADR-QUEUE-SHARE-20261223). A process that is the only sender has all 16 places.

Receive requires RECV and the owner PID. Reserve all required local slots before delivery. Replace message handles with handles from the receiver's own table; report the actual delegated rights. If the receiver has no slots, return EQUOTA and leave the message in place. For a revoked cap in a not yet delivered message the **whole message is cancelled** and the reservation returned; never deliver partial payload/rights. Revocation cleans up such messages within the fixed global scan limits. Bytes already delivered cannot be retrieved.

An endpoint belongs to exactly one owner. Closing or revoking that owner's last active RECV handle, or its exit, closes the endpoint; pending messages are cancelled. All other valid cap handles to the object give ECLOSED until closed; an already revoked node keeps EREVOKED according to the validation order. Object metadata remains as a tombstone as long as references exist, so that reuse does not make another endpoint reachable.

### Fixed quotas

| Resource | Limit M3/M4 |
|---|---|
| Processes / threads | 16 / one per process |
| User frames per process | 2048 = 8 MiB, including image/heap/stack |
| Atomic heap growth | At most 64 pages per syscall; larger SDK requests yield between chunks |
| User virtual mappings | At most 2048; no automatic extension |
| Cap slots | 256 per process, of which slot 0 is unusable |
| Cap nodes / tree depth | 1024 global / 8 |
| Endpoints | 64 global, at most 4 owned per process |
| Queue | 16 messages per endpoint; fixed 320-byte message struct plus bounded kernel metadata |
| IPC transfer | At most 2 caps per message |

Reserve tables/queue places in advance; no allocator based on a user length. A manifest that exceeds limits is refused before process start. Arithmetic quota overrun and real allocator exhaustion share the same controlled error path; never panic as normal resource handling. Close/exit returns capacity, except retired generation slots.

## 6. Acceptance cases the builder executes

Make pure host tests for interval arithmetic, frame bookkeeping, cap transitions and IPC transactions. In addition, make QEMU tests that execute the real privilege transitions. The following IDs are assignments, **not passed test results**. The kernel harness writes `KS-xx:PASS` only after the described state has been established; user programs cannot print a success marker directly. Keep the real log, commit, profile, tool versions, timeout and exit status according to the boot contract.

| ID | Executable setup | Required assertion |
|---|---|---|
| KS-01, M2 | Parse map with overlapping descriptor, overflow in pages×4096 and reserved frame in ConventionalMemory | First two refused; reservation never allocated; all successful allocations unique |
| KS-02, M2 | Write pattern into frame, free, allocate to another owner; repeat until quota | New user frame fully zero; no double owner; exhaustion controlled |
| KS-03, M2 | Walk all page tables plus physical alias index | No user path to kernel page; no writable alias of executable frame; NX on heap/stack |
| KS-04, M3 | A/B get the same user VA with different physical frames and different patterns; switch repeatedly | A sees only A, B only B; PTE frame sets disjoint; no stale TLB |
| KS-05, M3 | A reads/writes B's physical frame via the supervisor identity address and tries to write kernel text | A gets user fault; B's bytes unchanged; B keeps counting |
| KS-06, M3 | A jumps to stack/heap, hits stack guard, executes `cli`, x87/XMM/AVX state instructions in separate boots | Each forbidden case stops only A; kernel remains controllable; no FPU state accessible |
| KS-07, M3 | 16 workers run without yield; measure a private progress counter per worker from the test harness | Everyone selected in every round of 16 selections; no shared user frame as measurement shortcut |
| KS-08, M3 | A crashes/exits under load; check tables before/after and let B continue | No active-stack free; frames/caps reclaimed according to contract; B makes progress |
| KS-09, M4 | IPC pointer null, supervisor address, noncanonical, last page+overflow, cross-page with second page absent/RO | EFAULT or EMSGSIZE beforehand; no kernel crash, partial output or queue change |
| KS-10, M4 | Fuzz len=`257`, cap_count=`3`, size=`0/319/321/u64::MAX`, reserved bits and misaligned valid buffer | Recorded error codes; misalignment of byte buffer permitted in itself; no UB through struct cast |
| KS-11, M4 | Test hook changes original input length/payload after snapshot; try to request shared mapping/second thread/user unmap | Operation uses only snapshot; unavailable API ENOSYS; build invariant one thread remains true |
| KS-12, M4 | Copy B's numeric handle to A; vary slot/gen; close and reuse own slot | No access to B; stale handle EBADHANDLE; collision yields at most own existing authority |
| KS-13, M4 | DERIVE/SEND without required right; derive with extra bit; transfer without TRANSFER or with RECV | EACCESS/EINVAL according to order; no node, handle or message created |
| KS-14, M4 | A→B→C delegation; revoke at A before and after delivery; hold on to old handles | Not yet delivered: whole message cancelled; delivered: cap EREVOKED, already copied data remain |
| KS-15, M4 | Fill 16 queue places; fill receiver's 255 slots; force cap node limit/depth 8; simulate maximum generation in host model | EAGAIN/EQUOTA without partial transactions; capacity returns after close; generation wrap impossible |
| KS-16, M4 | Owner closes last RECV; sender dies with queued delegated caps; receiver crashes | ECLOSED or cancellation according to lifecycle; no orphaned rights, refcount underflow or reused-object access |

KS-11 tests the concrete single-thread assumption and snapshot semantics, **not real SMP race resistance**. The later introduction of concurrent threads requires a new test case in which unmap/rewrite actually happens in parallel. The same applies to future DMA.

## 7. What each milestone does and does not deliver

| Security control | M1 | M2 | M3 | M4 / follow-up |
|---|---|---|---|---|
| Own MMU/frame management | Missing; firmware paging inherited | Implement and prove KS-01–03 | Used for isolation | Retained |
| Separate user processes | Missing | Missing | KS-04–08 | Retained |
| Controlled syscall boundary | Missing | Missing | ABI info/yield/exit | Copy rules and IPC negative tests |
| Cap rights/delegation/revocation | Missing | Missing | Missing | KS-09–16 |
| CPU preemption and quotas | Missing | Only fixed kernel resources | Scheduler/user frames | Caps/queues bounded |
| W^X | No claim | Kernel mapping check | Also user frames/aliases | Retained |
| ASLR, other exploit mitigations | Not present | Not present | Not present in this profile | Separate extension; fixed addresses remain visible |
| DMA/IOMMU, SMP, side-channel protection | Not present | Not present | Not present | Not proven by these tests |
| Secure Boot, signed updates, disk crypto/PQC | Not present | Not present | Not present | M6/M8 contracts and quantum research |
| NAS and local AI | Not present | Not present | Not present | Service integration after relevant drivers/network; privacy gates remain binding |

“Not present” means that an M1 boot or M4 test does not justify such a product claim. The chosen protection first targets direct CPU memory access and explicit authority. Speculative/timing channels, firmware compromise and physical attacks are not solved by this.

## 8. Connection to local private use

The capability layer is the enforcement mechanism on which the later services build. It does not itself decide whether an IP address is the own NAS. For that, create separate objects with concrete scope: chosen file, named NAS dataset, approved LAN context, separate internet right and a local AI task. A general endpoint to a powerful helper must not bypass these boundaries.

The NAS service gets rights exclusively to paired datasets and an authenticated channel to the selected NAS identity; LAN by default, internet separately explicitly permitted (privacy contract revision 3). The transport service sees only ciphertext; the client manages the content keys. A NAS admin capability may block and delete space without user consent, but grants no decryption or document read right. Revocation must stop running uploads and repeated old requests at the commit boundary. The inference service gets task context and CPU/GPU/NPU resources, **no network endpoint**. The model downloader gets model storage plus download right, no documents, prompts, NAS credentials or inference history. Also restrict delegation and helper routes: the absence of a socket right alone is insufficient if IPC still makes a powerful upload helper reachable.

Later the policy service must re-check the capability, object scope and valid authorisation per request; user content or model text grants no rights. Network loss, a missing model or revocation causes a local error, no cloud fallback. The LP-01–14 tests in [LOCAL-PRIVACY-CONTRACT.md](../LOCAL-PRIVACY-CONTRACT.md) remain separate acceptance requirements; M4 cannot yet prove them. PQC will later protect keys/protocols, but does not replace this isolation and authorisation.

## 9. Primary sources (APA 7)

Accessed 26 October 2026. The consulted Intel PDF is explicitly the 2016 edition; the paging/privilege basis used is not a claim that modern processors have no errata or additional security requirements. The numeric limits, ABI, layout and tests above are project decisions.

- **K1.** Intel Corporation. (2016, September). *Intel® 64 and IA-32 architectures software developer’s manual: Volume 3A, system programming guide, part 1* (Order No. 253668-060US; chapters 4–6 and 13). https://www.intel.sg/content/dam/www/public/us/en/documents/manuals/64-ia-32-architectures-software-developer-vol-3a-part-1-manual.pdf
- **K2.** The Rust Project. (n.d.). *x86_64-unknown-none*. The rustc book. Accessed 26 October 2026, from https://doc.rust-lang.org/rustc/platform-support/x86_64-unknown-none.html
- **K3.** seL4 Project. (n.d.). *Capabilities*. seL4 Documentation. Accessed 26 October 2026, from https://docs.sel4.systems/Tutorials/capabilities.html
- **K4.** seL4 Project. (n.d.). *What the proofs assume*. Accessed 26 October 2026, from https://sel4.systems/Verification/assumptions.html
- **K5.** The Rust Project. (n.d.). *Behavior considered undefined*. The Rust Reference. Accessed 26 October 2026, from https://doc.rust-lang.org/reference/behavior-considered-undefined.html

# K05 — general process and service management (profile `native-supervisor`)

Date: 29 October 2026. Status: **design contract, subsequently implemented
in the same assignment**; the executed checks and their outcome are recorded
exclusively in [K05-ACCEPTANCE](../verification/K05-ACCEPTANCE.md). This
document describes the contract; deviations that proved necessary during the
build are recorded in §8. Criterium (docs/progress.json): *non-fixture apps can
start, shut down and restart services via bounded APIs; dependencies
and resources are released correctly.* Decision: ADR-042.

## 1. Problem

Up to and including M6e/S06, only the built-in kernel manifest creates processes
and endpoints, before the first user instruction. A service that fails
does not come back; an app cannot start a helper service; there is no
user-space authority over lifecycle. K05 adds that authority
as capabilities, not as an ambient right.

## 2. Security invariants (first)

1. **Starting is a capability.** A process can only start an image
   for which it holds a `Launch` capability. Without that capability
   `proc_spawn` gives `EACCESS`, `ETYPE` or `EBADHANDLE` and no process,
   frame, endpoint or node is created.
2. **No inheritance.** A child receives exclusively the at most two
   capabilities that the starter explicitly passes along, with reduced rights
   (the same rules as IPC transfer: `TRANSFER` required, never `RECV`,
   never more rights than the source). The rest of the start page is zero.
3. **Child authority is not transferable.** A `Process` capability
   (observe and terminate) cannot be transferred via IPC or
   derived: `allowed_rights` has no `TRANSFER`, `DERIVE` or `REVOKE` for this
   object type. Only the starter manages its children.
4. **Death cleans up everything.** Exit, fault or `proc_kill` of a process releases
   all its frames and tables, revokes all nodes it issued,
   closes its endpoints (`ECLOSED` for peers) and leaves no queued message
   with its capabilities behind. This is the existing `cleanup` path; K05
   only adds the triggers.
5. **Dependency is explicit.** A child belongs to its starter. If the
   starter dies, the kernel terminates all children (and their children)
   iteratively in the same event, without recursion on the kernel stack. No
   process remains over which nobody has authority.
6. **No partial state.** All fallible checks of `proc_spawn`
   (handle, right, free process slot, PID, engine registration, slots for the
   passed capabilities) precede frame allocation; an error after those
   checks goes through the same `cleanup` path as a process death, so that the
   free frame count stays the same.
7. **Quotas remain kernel quotas.** At most 16 processes, 4 own endpoints
   per process, 64 endpoints, 1024 nodes, 256 slots. `EQUOTA` changes nothing.
8. **A handle is not a secret.** A `Process` or `Launch` handle of
   process B is in A at most an own slot of A (existing KS-12 rule).

## 3. Interface (syscall ABI 1.3, only in this profile)

| No. | Name / arguments | Success (RDX) | Errors |
|---|---|---|---|
| `0x30` | `endpoint_create()` | root handle with `ALL_RIGHTS` | `EQUOTA` (4 own / 64 global / slots / nodes) |
| `0x50` | `proc_spawn(launch, arg, cap0, rights0, cap1, rights1)` | `Process` handle with `OBSERVE\|KILL` | `EBADHANDLE`, `ETYPE`, `EACCESS` (no `LAUNCH`, no `TRANSFER` on cap, `RECV` requested), `EINVAL` (unknown rights, `cap0 == 0` but `rights0 != 0`), `EQUOTA` |
| `0x51` | `proc_kill(process)` | 0 | `EBADHANDLE`, `ETYPE`, `EACCESS` (no `KILL`), `ECLOSED` (child already dead) |
| `0x52` | `proc_status(process)` | `(state << 56) \| (code & (2^56 − 1))` | `EBADHANDLE`, `ETYPE`, `EACCESS` (no `OBSERVE`) |

`state`: 1 = running, 2 = exited (code = exit code mod 2^56), 3 = faulted
(code = exception vector), 4 = killed. A `cap0`/`cap1` of 0 means "no
capability"; the corresponding rights field must then be 0. Unused
arguments remain zero per ABI v1.

New rights bits: `LAUNCH = 128` (only on `Launch` objects),
`OBSERVE = 256`, `KILL = 512` (only on `Process` objects). `KNOWN_RIGHTS`
becomes 1023. `derive`, `revoke` and IPC transfer of these objects fail with
`EINVAL` because the object type does not know those operation rights.

### Start page of a child (`0x40020000`, 1024 bytes, rest zero)

| Offset | Content |
|---|---|
| 0 | `arg` of the starter (free word, no authority) |
| 8 | 0; the child uses this as a progress counter (existing convention) |
| 16 | kernel pattern (existing audit) |
| 32 | 1 (start epoch) |
| 56 | handle of `cap0` in the child's table, or 0 |
| 64 | handle of `cap1`, or 0 |
| 176 | own PID |

Empty positions are not compacted: with `cap0=0` and a valid `cap1`
offset 56 stays zero and the delegated `cap1` is at offset 64. The number of
non-empty capabilities determines only the resource preflight. This existing
contract was enforced with a native regression after the P2 review of #51.

## 4. Kernel objects

- `Launch { owner, image }`: created per manifest, `image` points to a
  built-in ELF (0 = worker, 1 = client). Cannot be created by apps.
- `Process { owner, child_pid, state, code }`: created by `proc_spawn`,
  the owner is the starter. When the child dies the kernel sets `state`/`code`;
  the object persists until the owner closes its last handle. On
  exit of the owner the kernel closes the object and the child, if it
  is still alive, is terminated (invariant 5).

The `Engine` type in `capability-core` gets both object kinds after the
existing endpoint and block objects (`index ≥ 68`). All existing rules
(generations, tombstones, `maintain`, `check_invariants`, `state_digest`)
apply unchanged; host tests cover the new transitions.

## 5. User programs (SDK example `sdk/examples/supervisor`)

- **supervisor**: receives two `Launch` capabilities from the manifest and
  creates a registration endpoint itself. Starts the worker and the client with
  a `SEND` capability on that endpoint. Worker and client register
  by sending back a `SEND` capability on their own endpoint. The
  supervisor gives the client the worker capability, monitors the worker with
  `proc_status`, restarts it (after `proc_kill` in the normal case, after an
  observed fault in the crash case) and publishes the new capability
  again. At the end it terminates the children and checks `killed`.
- **worker**: service with counter; answers requests with sequence number and
  instance number. In the crash case it executes `ud2` after eight answers.
- **client**: sends 24 requests; on `ECLOSED` on the old capability it waits
  for the new one and continues with the same sequence number. Counts answers,
  `ECLOSED` observations and instances.

All three are ordinary SDK programs without block, device or
network rights. The kernel does not know their protocol.

## 6. Acceptance cases (real QEMU runs, each its own kernel feature)

| Case | Feature | Required observation |
|---|---|---|
| normal | `native-supervisor` | start worker+client; controlled restart after 8 answers; client 24 answers, ≥1 `ECLOSED`, 2 worker instances; all children `killed`/`exited`; frames and engine at baseline |
| crash | `test-supervisor-crash` | worker fault (`#UD`) after 8 answers, `proc_status` = faulted(6); restart; client 24 answers; baseline |
| denied | `test-supervisor-denied` | client/worker attempt `proc_spawn`, `proc_kill` and `proc_status` with endpoint, zero and forged handles and `endpoint_create` beyond the quota; exactly the recorded error codes; the kernel counts refused spawns and sees exactly 2 started processes |
| parent-exit | `test-supervisor-parent-exit` | supervisor exits while worker and client are alive; both are terminated in the same event; baseline |
| quota | `test-supervisor-quota` | supervisor starts workers until `EQUOTA` (15 succeeded), free frame count unchanged by the failed attempt; all 15 terminated and `killed`; baseline |

Kernel markers: `SUPERVISOR:MANIFEST:PASS`, `SUPERVISOR:CASE:<GEVAL>:PASS`,
`SUPERVISOR:RESOURCES:PASS`, `SUPERVISOR:PASS`, `M1:PASS`, exit code 0x10
(raw 33). Any `SUPERVISOR:FAIL:*` or `PANIC` fails. Numeric evidence as
`SUPERVISOR:<NAAM>:<20 cijfers>`. The gate `tools/test_supervisor.py` first runs
the host tests (`capability-core`, SDK runtime, Python harness) and
then the five runs on one frozen source fingerprint.

## 7. What K05 does not prove

No SMP, no real hardware, no loading of user-supplied images
(A02), no persistent service configuration, no priorities or deadlines,
no protection against a malicious supervisor that misuses its own children
within the rights granted to it. The supervisor is one ordinary
process; a system-wide service manager with policy follows later.

## 8. Deviations during implementation

- **Frame baseline and kernel page tables.** The identity map of newly
  touched RAM requires permanent `PageTable(0)` frames (M2 contract). With
  16 concurrent processes (quota trial) the kernel table grew by one
  frame. The final check therefore requires `vrij + gegroeide kerneltabellen ==
  baseline` and prints the growth as `SUPERVISOR:KERNEL_TABLES_GROWN`; a
  real user frame leak still fails.
- **Denied case.** The client in check mode exits on its own after its report;
  the supervisor observes `Exited(0)`, closes the handle and checks that the
  number then gives `EBADHANDLE`. The kernel therefore expects one kill (worker)
  and one child exit (client) instead of two kills.
- **Start word 0** carries, besides the mode, also the PID of the starter (from
  bit 8), so that worker and client accept control messages only from their
  supervisor. This is app protocol, not kernel authority.

## 9. Recovery of product services: state and proposed order (22 December 2026)

Status: the direction and order were approved on 22 December 2026
([ADR-SERVICE-RECOVERY-20261222](../decisions/ADR-SERVICE-RECOVERY-20261222.md)).
This is not an implementation or an acceptance.
Source: main `516700627`, by source reading and existing hosted virtual-machine
runs. No fault injection was run for this section and no physical hardware was
used. The desktop session does not use the K05 supervisor for its own services.

### 9.1 What happens today

The table covers the resident system services of `native-window-session-net`
(`kernel/src/m2/m3/window_session.rs`: `observe_exit`, `observe_fault`,
`survivable_fault`). Applications are contained and are not listed.

| Service | After its own fault | Recovery class |
|---|---|---|
| Compositor | Replaced together with input source and policy; applications and unsaved work survive | Session preserved |
| Settings | Ends; the compositor keeps local defaults; not restarted | One function interrupted |
| Network | Replaced, at most three times in a series; then the desktop stays offline | One function interrupted |
| Init, keyring, volume, input source, policy | The session ends and the machine restarts | Session lost |
| Kernel and linked drivers | The machine restarts | Session lost |

Two of eight services recover after their own fault, one may be lost and five end
the session. These facts limit recovery:

- A fatal failure and a kernel that hangs restart the machine. After three restarts
  of one image the loader prefers another one, and after seven in a row the machine
  stays stopped ([ADR-AUTOMATIC-RESET-20261222](../decisions/ADR-AUTOMATIC-RESET-20261222.md)).
- The compositor group and the services share the limits of one table
  ([ADR-SERVICE-TABLE-20261222](../decisions/ADR-SERVICE-TABLE-20261222.md)). It acts
  on an exit or a fault, not on a hang.
- Failures are kept in one log on the volume, without a screen to read it
  ([ADR-INCIDENT-LOG-20261222](../decisions/ADR-INCIDENT-LOG-20261222.md)).

A trial update that stops the kernel does not stay selected: `trial::step` plans
the attempt record before handover and allows three attempts. Each such attempt
ends in a restart (U12 in
[B03-REL05-TRIAL-BOOT-TPM](B03-REL05-TRIAL-BOOT-TPM.md)).

FR-O04 in [FULL-TEST-RELEASE](../FULL-TEST-RELEASE.md) requires service restart
on storage errors while other applications stay responsive. A volume-service
fault does not meet that in the desktop session.

### 9.2 Rules

1. Before a service becomes restartable, its contract states which state may be
   lost, who holds the rest, and how requests in flight end. An unknown write
   result is never acknowledged or replayed.
2. A replacement gets a new process identity and new epochs. Authority from the
   failed instance is revoked, never copied from its memory.
3. Restarts are bounded per service and per period. Past the limit the system
   goes to a limited state or a controlled restart, not to another attempt.
4. A kernel failure always leads to a controlled restart. A failed kernel does
   not write to user storage. Repeated resets lead to the recovery route, so the
   count must survive a reset.
5. The Security Floor is identical in the normal, limited and recovery states.
   Those three states are preferred over a ladder of security levels: each is a
   fixed, testable set of permissions.
6. A possibly compromised component does not judge its own integrity. The
   verified loader and the TPM state decide what may start.
7. An AI component may explain or suggest. It holds no recovery, launch or kernel
   authority, and recovery works without it.

### 9.3 Proposed order

| Step | Work | Existing basis |
|---|---|---|
| A, first | Bounded reset after a fatal failure with a watchdog; restart limits; state contracts; persistent incident record | `power::reset`, `system-journal`, U12 |
| B, extend | Restartable network, then volume and keyring; hang detection; kernel code cannot execute or silently access user memory, checked at boot | Service-group restart, K05, [#697](https://github.com/BaryonOS/BaryonOS/issues/697), [#1539](https://github.com/BaryonOS/BaryonOS/issues/1539) |
| C, phased | Recovery environment; drivers outside the kernel with IOMMU; authenticated storage | [RECOVERY-UX](../design/RECOVERY-UX.md), FR-O05 |
| D, research | Formal models of small state machines; hardware capabilities; kernel update without restart | None in the product |

Network comes before volume and keyring because it holds the least state that
must survive. Measurable criteria for steps A and B are in
[TEST-STRATEGY](../TEST-STRATEGY.md#service-recovery).

No step needs a second kernel, a hypervisor or a new supervision layer. Costs of
moving drivers out of the kernel are unmeasured. User-facing text for the states
recovered, limited, restart needed and recovery belongs to the design owner.

### 9.4 Published evidence and its limits

These results support the direction and prove nothing about this system. Their
numbers come from other architectures, hardware and fault models, so they are not
targets for, or comparisons with, Baryon OS or each other. The full papers were read for the rows
marked F; P means selected parts. A source marked P does not support a final
architecture decision until it has been read in full.

| Source | Shown, with test conditions | Limit that matters here |
|---|---|---|
| [MINIX 3, 2010](https://download.vusec.net/papers/login-2010.pdf) (F) | 2.4 million faults injected into drivers, thousands of driver crashes, the system kept running in all trials | Only stateless drivers and servers recovered transparently; components with much internal state did not |
| [MINIX 3, 2007](https://www.usenix.org/system/files/login/articles/618-herder.pdf) (F) | Restart with exponential delay; 5 to 10% overhead against its predecessor with in-kernel drivers | Old hardware, untuned system; killing a component is not a representative fault |
| [CuriOS, 2008](https://www.usenix.org/legacy/event/osdi08/tech/full_papers/david/david.pdf) (F) | 87 to 100% of manifested errors recovered by keeping client state outside the server; comparing four other microkernel systems, partly by experiment and partly by reading source, it found that restarting a stateful server usually does not help existing clients | Memory aborts and register bit flips, injected in an emulator; call cost measured on a 96 MHz ARM system. Of the recovered network register faults, 45% ended one client connection; 3 to 13% of register faults were not detected or not recovered, depending on the service; malicious modules are not considered |
| [OSIRIS, 2016](https://download.vusec.net/papers/dsn-2016-2.pdf) (F) | Restart of stateful core servers on a microkernel, only when consistency can be shown; otherwise a controlled shutdown. 757 fail-stop faults, one per run in a virtual machine, 5.4% overhead on a base system that was itself about 4 times slower than Linux in the same benchmark. In its best mode about 32% of the runs continued, 66% ended in a controlled shutdown and 2% crashed | Assumes one fail-stop fault at a time and trusted recovery code; faults during start were left out. An input that always fails gets an error and is not run again. It shows that restart alone does not recover a stateful service |
| [Shadow drivers, 2004](https://www.usenix.org/legacy/event/osdi04/tech/swift/swift_html/index.html) (F) | Ten applications continued after a failure of a Linux sound, network or disk driver, without driver changes. Loss of service was about 5 s for network, 4 s for disk and 0.1 s for sound, mostly device start-up. In 2100 random fault trials 390 failures were visible; 65% were detected and all of those were masked. For the other 35% recovery was started by hand and worked in 127 of 135 cases | One 3 GHz processor, Linux 2.4. The injected faults were removed during recovery, which favours the result. Undetected were mainly requests that never finished, wrong exchanges with the device and wrong values. Repeated faults are not recovered, and a request in flight is either repeated or cancelled. Restarting a disk driver from that same disk failed without a copy in memory |
| [Microreboot, 2004](https://www.usenix.org/legacy/event/osdi04/tech/full_papers/candea/candea.pdf) (F) | Restarting one component of a Java internet service took 0.4 to 0.8 s against 19 s for the whole process (10 trials each, 500 clients) and 98% fewer requests failed. The cheapest step is tried first, and a repeating failure goes to a person | Not an operating system. Important state is in a database outside the component and requests are short. Failures were seen by the client or by comparison with a good copy, which a single computer does not have. Wrong but valid data needed manual repair. State outside the process raised latency by 70 to 90%. The claim that many false alarms are acceptable holds only for such cheap restarts |
| [Lightweight execution domains, 2019](https://www.usenix.org/system/files/atc19-narayanan.pdf) (F) | Isolated Linux drivers with 448 to 533 cycles per call between cores; seL4 on one core took 834 with and 1005 without tagged address translation. A physical 10 Gb/s network driver stayed within 6 to 18% of the normal driver with several threads | Performance only: no fault was injected and no recovery was tested. Needs a processor core per isolated driver thread, so the gain does not exist in the present one-core product profile. Two of the three drivers had no real device; with one thread they kept about three quarters of the normal rate for small requests. Batching of messages is the part that carries over |
| [IOMMU scaling, 2015](https://www.usenix.org/system/files/conference/atc15/atc15-paper-peleg.pdf) (F) | With better mapping management 88.5 to 100% of the throughput without IOMMU; 89 to 95% on one core | Intel server with 16 cores, one 10 Gb/s network device, Linux 3.17. The result uses invalidation that is delayed by up to 10 ms or 250 requests, in which an old mapping still works. Waiting for each invalidation gave about one sixth of the throughput at 16 cores, mainly through lock contention, which one core does not have |
| [Asterinas, 2025](https://www.usenix.org/system/files/atc25-peng-yuke.pdf) (F) | 14.0% of the linked code of a Rust kernel is trusted for memory safety. Mean system-call score 1.08 against Linux, web server 1.17, database 0.85. With a pool of fixed DMA mappings the IOMMU cost at most 2.3% for a memory database and 8.3% for a file database; mapping per request cost considerably more | One virtual processor under KVM, against Linux 5.15 with its processor mitigations off; its TCP has no congestion control. The compiler, core libraries and firmware are trusted as well. The checker covers the tested paths and is not a proof. Services share one kernel address space, and fault recovery was not tested |
| [seL4 assumptions](https://sel4.systems/Verification/assumptions.html) (F) | Formal proof of a small kernel | Assumes correct hardware, boot code and assembly, and DMA devices that are absent or behave; excludes timing channels |
| [NIST SP 800-193](https://csrc.nist.gov/pubs/sp/800/193/final) (F) | Separate roots of trust for update, detection and recovery; recovery images protected apart from the running firmware; no unauthorised return to a weak version; a device does not use its own possibly damaged policy to recover that policy; attacked images are kept for examination where practical | A guideline without measurements, for platform firmware and mainly remote attacks. It guides the loader and recovery route, not service restart |
| [NIST SP 800-160 Vol. 2 Rev. 1](https://csrc.nist.gov/pubs/sp/800/160/v2/r1/final) (P) | Goals: anticipate, withstand, recover, adapt | Used only for the names of these goals. No decision rests on it |

Conclusions for the design: recover services with little state first; keep important
state outside the process that can fail; stop in a controlled way when consistency
is unknown; measure detection separately from recovery; watch the age of requests
as well as probes; let no replacement depend on the part that failed; and use fixed
DMA pools. Device start-up can take most of a recovery, so it is measured apart. This evidence covers
accidental faults. After suspected compromise, a verified restart with new authority
is required.

### 9.5 Reproducible builds

`reproducibility.yml` builds the default profile and the product image twice on
each of two runner images. The product package must be byte-identical within a
runner, and its payload must match across runners except for declared firmware
inputs. The [run on main `53f31dec4`](https://github.com/BaryonOS/BaryonOS/actions/runs/51103681027)
passed. This makes an unexpected change in a release detectable. It covers one
checkout path on one hosting provider, so an independent party has not confirmed
it, and it says nothing about whether the source or compiler is trustworthy.
Extending it needs an independent rebuild of the release image, not a new
mechanism.

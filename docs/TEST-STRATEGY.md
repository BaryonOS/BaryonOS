# Test strategy and evidence status
This is the project's own test plan, not a report of OS tests already performed.

## N02 — distinguish actual TLS, policy and native evidence

The completed N02 integration under `verification/pqc-transport/` contains 124 tests: 85 service tests, including 30 actual loopback TLS trials, plus 39 UI status tests. Handshake evidence records the negotiated group/protocol/cipher, mutual identity, negative downgrade/server cases and the absence of session reuse. Policy tests are not TLS evidence; neither is a configurable group name without a handshake. LAN/internet harness assumptions remain distinct from actually measured loopback transport. Do not test production keys or external devices. App/permission generations prevent old authenticated connections from reviving after revocation and renewed permission. These results support no native/QEMU, formal, human-audit or PQ-authentication claim.

## From M1 onwards
A successful build, successful emulator boot and functional isolation are separate results. Give each test a name, requirement, exact version/configuration, expected observation, timeout and failure criterion. Archive relevant serial output outside the source tree; record how to reproduce it in the repository.

The boot smoke test must pass on a marker written only by the project's own kernel after handover. A loader banner is insufficient. The harness must fail on a missing marker, unexpected exit and timeout. Also test that the harness actually detects an error. Detect later silent hangs through progress/exit rather than an endless QEMU run.

## Test layers
| Layer | Examples | Evidence limit |
|---|---|---|
| Host unit/property tests | Bounds, allocation model, capability transitions, parsers | No evidence for bare-metal timing/MMIO |
| Cross-build/lint | Target, ABI, linker layout, warnings, unsafe inventory | No boot evidence |
| Emulator integration | Boot, exceptions, processes, syscall/IPC, crash recovery | Virtual hardware is not physical hardware |
| Fuzzing/fault injection | IPC, untrusted parsers, updates, full disk, failures | Limited to examined inputs and execution time |
| Formal model | Rights cannot grow spontaneously; revocation/lifetimes | The model must match the implementation and assumptions |
| Bounded proof on the code (not in use yet) | All inputs up to a stated size, on one small core crate | Nothing beyond that size; no concurrency, assembly, timing or hardware |
| Physical reference tests | DMA, firmware, sleep, power and device recovery | Only the exact hardware/firmware combination |
| External review | Invariants, design and implementation | Review scope and residual risks explicit |

Use tools such as Miri/sanitizers only for components/targets they support; do not present a host test as a full kernel check. Keep test/debug facilities out of production profiles.

**Bounded proof, assessed 23 December 2026: adopt later, as an extra check and not as
a gate.** A bounded model checker such as [Kani](https://model-checking.github.io/kani/)
runs the real Rust code for every input up to a limit, where a test tries examples.
It has no support for inline assembly and concurrency
([limits](https://model-checking.github.io/kani/limitations.html)), and a result counts
only when all loop limits are shown to be sufficient
([soundness](https://model-checking.github.io/kani/soundness.html)). It therefore fits
the pure core crates and not the kernel around them.

1. First `elf-loader-core`: small, no concurrency, and it calculates memory bounds from
   an untrusted file. Property: no accepted load plan has a segment outside its range,
   an overlap, or a page that is writable and executable.
2. Then one property of `capability-core`: a derived right is never larger than its
   source, and a withdrawn right is refused.

It starts after the integrated release image, with a pinned version and its own
toolchain outside the product build. If the first crate shows nothing that the present
tests do not show, it stops there. A proof never becomes a claim about the whole system.

## Integration requirements for each milestone
- No related regression; known failing tests remain visible.
- A negative test for every new authority boundary.
- The test run and output belong to the integrated version.
- A labelled mock/stub may explore an interface but cannot satisfy a requirement.
- Do not change a test merely to make a bug pass without a requirements decision.
- Bounded, reproducible inputs; timeouts; no real personal data.

## Service recovery

Release criteria under [ADR-SERVICE-RECOVERY-20261222](decisions/ADR-SERVICE-RECOVERY-20261222.md)
(rows RC-01 to RC-10). The targets are provisional until a reproducible baseline
exists. They then become binding per component and hardware class. A target may be
made stricter after that, but it is not relaxed without an owner decision.

| Measure | How | Bound in source today | Provisional target |
|---|---|---|---|
| Detection time | Fault or hang injected, to first recovery action | None for a hang | From baseline |
| Display recovery time | Fault to first usable frame | 60 s deadline | 2 s |
| Service recovery time | Fault to first correct answer | None | 5 s |
| Automatic reset | Fatal failure to restart | None; the system halts | 30 s |
| Lost confirmed writes | Independent disk check after recovery | Existing storage contract | 0 |
| Services recovering after their own fault | Count over all resident system services | 1 of 8 | From baseline |
| Recovery without a restart | Recovered runs over injected faults | Not measured | From baseline |
| Availability during partial failure | Share of other user tasks that still complete | Not measured | From baseline |
| Affected trust domain | Processes and grants lost per fault | Not measured | From baseline |

How to measure and report:

- **Baseline first.** Same image, versions, machine, load and injection points for
  each run. The scenario and the number of runs are fixed before the first run.
- **Separate results** per component, kind of fault and hardware class: virtual
  machine with emulation, virtual machine with KVM, and each physical reference
  system. Results of one class are not used for another.
- **Report** the number of runs, mean, p50, p95, p99, maximum, each exception with
  its cause, and the share of successful recoveries with a 95% interval. A failed or
  timed-out recovery counts as a failure and is not left out of the times.
- **Sample size.** p95 needs at least 100 runs per case and p99 at least 1000. With
  fewer runs, report the maximum instead. No failure in *n* runs still allows a
  failure rate of about 3/*n*.
- **Decision.** Proposed: the limit applies to p95 per case and values above it at
  p99 are explained. The baseline confirms or changes this. The storage criterion has no percentile: one lost confirmed
  transaction fails the release.

### Baseline plan

The baseline describes the system before limits become binding. It is not an
acceptance run. Nothing below has been run.

**Fixed before the first run.** A budget file in a new `docs/verification/`
directory, in the form of the
[FR-R02 budget](verification/fr-r02-budget-20261209/BUDGET.json): source commit,
image digests, machine arguments, cases, loads, run counts, time-outs, seed and
stop rules. A later change gets a new dated file.

**Images.** The injection image is the product profile plus one test feature. The
same series without a fault runs on the injection image and on the unchanged
product image. Start time and message latency must agree within the spread of the
product image; otherwise the injection changes what is measured. Injection images
never count as release evidence.

**Measurement points**

| Point | Meaning | Source |
|---|---|---|
| T0 | Fault or hang starts | Kernel marker directly before the injected action |
| T1 | Detected | Kernel records the end, the missed probe or the late request |
| T2 | Old authority revoked and device reset acknowledged | Kernel marker |
| T3 | Replacement reports ready | Service or init marker with the new generation |
| T4 | Useful again | Display: first correct frame in a screen capture after input. Service: first correct answer to a client request |
| T5 | Stable | Latency back within the range measured before the fault |

Detection is T1 − T0 and recovery is T4 − T0; T1 to T2, T2 to T3 and T3 to T4 are
reported apart. For an automatic reset, T1 is the reset request, T2 the `RESET`
event of the virtual machine, T3 the first loader output and T4 the ready marker of
the FR-R02 budget. The 30 s limit applies to T2 − T0, and T4 − T0 is reported too.
Guest ticks have a resolution of 10 ms and stop at a reset, so the host's monotonic
clock is the reference and guest ticks are a check within one start.

**Cases.** Each service that has a recovery path, and the kernel reset:

| Injection | How |
|---|---|
| Exit | The service ends itself |
| Processor exception | Invalid instruction, as the present display test does |
| Hang without answers | Endless loop with interrupts on |
| Hang with answers | Probes are answered, one accepted request never finishes |
| Device request pending | Fault after the device has accepted a request |
| Fault at every start | Until the restart limit |
| Kernel | Panic, exception, and a loop with interrupts off |

Exception and hang without answers are the main cases. They run idle and under a
fixed load of processor, graphics, memory and storage. The moment of injection is
drawn from a recorded seed, so that it does not always fall at the same point of a
timer period or commit. Each run is a new start from the same disk image with one
injected fault, except the case that fails at every start. Several faults in one
start are a separate series, because the restart count and memory state carry over.

**Memory retention across a reset.** A separate case per hardware class, without a
recovery time. The limit on automatic restarts depends on it: the loader keeps the
count in memory that a reset must preserve. If the firmware clears that memory, every
start counts as the first and the limit does not work. QEMU with OVMF keeps it;
physical computers are unproven. For each reference system, report how often the
record was read back intact after a reset by the system, a watchdog reset and the
reset button, and after a firmware update or a changed firmware setting. A power cut
is the control: there the record must be gone. One lost record on a system means that
its restart limit is not proven, and that system needs another place for the count.
This case comes before the first unattended use of a physical reference system.

**Hardware classes and runs**

| Class | Runs per main case | Runs per other case | Use |
|---|---|---|---|
| Virtual machine, emulation | 100 | 20 | Correct behaviour; times are not a user limit |
| Virtual machine, KVM | 1000 | 100 | p95 and p99; regression limit |
| Physical reference system, each model apart | 100 | 20 | p95; the binding limit for users |

A p99 on a physical system needs 1000 runs and follows only if p95 is close to the
limit. At an assumed 30 s per run, 1000 runs take about 8 hours on one virtual
machine, or 2 hours on four that do not share processor cores.

**Virtual machine.** Disposable images only. For reset cases the debug-exit device
and the `-no-reboot` option are left out, otherwise a reset ends the machine. The
machine is pinned to its own cores and the FR-R02 rule for foreign load applies, with
the other threads of the same physical cores counted as well: a
series above it is repeated as a whole, and single runs are never filtered.

**Evaluation.** Percentiles are nearest-rank, as in `tools/run_fr_r02_cold.py`. A
run without T4 within ten times the target is a failure and ranks above every
measured time. Next to the percentile, report its upper 95% confidence limit
without an assumed distribution: the 99th of 100 sorted values for p95 and the
996th of 1000 for p99. After each storage case the stopped image is checked with
`tools/soak_check.py` against the saves that the guest confirmed before T0. Raw
logs stay local with their digests in the report.

**Order.** Display first, because its recovery and a fault test exist; the present
result for every other service is that the session stops. Then the kernel reset,
then network, volume and keyring as each gets its recovery path. After each series
the owner decision on binding limits can be taken for that component and class.

**Division.** Kernel work supplies the image, the injection feature and the markers
T0 to T3. The recovery research supplies the plan, the measuring program and the
report. CI chooses the moment, starts the series and keeps the raw logs. Someone
other than the author of the measuring program judges the result.

### Criteria per step

Criteria per proposed step ([K05, section 9](implementation/K05-PROCESS-MANAGEMENT.md#93-proposed-order)):

| Step | Criterion | Test form |
|---|---|---|
| A: reset | Every injected kernel and critical-service failure restarts without human action; proposed limit 30 s | Virtual machine without the debug-exit device; later the reference hardware |
| A: watchdog | A kernel that stops making progress restarts; a loaded but healthy system is never reset in an endurance run | Virtual-machine hang injection and soak; hardware for the real timer |
| A: restart limit | The configured maximum is never exceeded, also across resets; then the limited state or recovery route starts | Host test of the state machine; virtual-machine crash loop |
| A: state contract | Each restartable service lists lost, kept and unknown state; no unknown write is acknowledged or replayed | Contract review; negative tests per service |
| A: incident record | After a reset the previous failure is readable, bounded and free of user content | Virtual-machine reset with record check; host tests for damaged records |
| B: network | A new connection works within the limit after a fault; applications and unsaved work survive; old handles fail | Virtual-machine fault injection during transfer |
| B: volume, keyring | No confirmed write is lost; no key leaves the service; old handles fail | Fault injection before, during and after commit; independent disk check |
| B: hang detection | Each injected hang, also one where probes are still answered, is detected within the configured period; false detections are counted under load | Virtual-machine hang and load tests |
| B: memory access protection | The kernel refuses to start in the product profile when a required processor protection is absent or off | Virtual machine with and without the processor feature |

Further cases: failure of init; two services at once and all restartable services;
failure during a replacement; recovery under processor, graphics, memory and storage
load; full memory and handle tables; false alarms of the protection rules; a changed
image or state; and an attempt by the desktop to erase recovery copies.

The endurance test is ten intensive runs in a row without an error on a frozen image,
each of at most 4 hours ([ADR-ENDURANCE-SERIES-20261222](decisions/ADR-ENDURANCE-SERIES-20261222.md)).
Every second run injects faults at a fixed rate and compares message latency and
recovery time at the start and the end. Every run compares memory, handles and free
storage after each round of work. The series runs outside the merge queue and is not
a pull request check. After an error it starts again at the first run.

Inject exit, fault, hang and repeated failure per service, in disposable virtual machines only. Also check that old handles fail after recovery and that the restart limit holds. Process termination alone does not represent real driver defects.

## Binding privacy checks
After introducing networking, NAS or AI, all relevant LP tests from LOCAL-PRIVACY-CONTRACT.md apply. Test peer identity, single-use invitations, explicit remote access, encryption of content and names, administrator deletion without a user key, stale uploads after revocation, quotas/restarts, network transitions, no vendor fallback, networkless inference, a separate model downloader, combinations of app permissions and independent recovery of NAS backups. These are future acceptance criteria, not completed results.

## Performance
Use a fixed machine configuration, versions, workload and measurement boundaries. Report sample count, median and spread/p95 where meaningful. Compare the same work with the same security guarantees. Do not compare TCG results with native Windows/macOS figures. Set realistic budgets only after measuring a baseline.

## Supply chain and releases
Later work: record dependencies and checksums, an SBOM, repeatable builds in clean environments, source review, signed artefacts and a recovery test. No CI secrets for unreviewed external pull requests. Keep release keys outside ordinary agents/CI build jobs; use a separate restricted signing step. Self-hosted runners for untrusted PR code must be disposable and isolated.

A CI badge proves only that the configured checks passed for the specified version. Do not describe an OS release as publishable before checking criteria, licensing, reporting channels, recovery procedures and limitations.

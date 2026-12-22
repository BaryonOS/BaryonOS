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
| Physical reference tests | DMA, firmware, sleep, power and device recovery | Only the exact hardware/firmware combination |
| External review | Invariants, design and implementation | Review scope and residual risks explicit |

Use tools such as Miri/sanitizers only for components/targets they support; do not present a host test as a full kernel check. Keep test/debug facilities out of production profiles.

## Integration requirements for each milestone
- No related regression; known failing tests remain visible.
- A negative test for every new authority boundary.
- The test run and output belong to the integrated version.
- A labelled mock/stub may explore an interface but cannot satisfy a requirement.
- Do not change a test merely to make a bug pass without a requirements decision.
- Bounded, reproducible inputs; timeouts; no real personal data.

## Service recovery (proposal, not a release criterion)
Measure before setting limits. The project owner decides whether any value below becomes binding.

| Measure | How | Bound in source today | Proposed target |
|---|---|---|---|
| Detection time | Fault or hang injected, to first recovery action | None for a hang | From baseline |
| Compositor recovery time | Fault to first usable frame | 60 s deadline | 2 s |
| Service recovery time | Fault to first correct answer | None | 5 s |
| Automatic reset | Fatal failure to restart | None; the system halts | 30 s |
| Lost confirmed writes | Independent disk check after recovery | Existing storage contract | 0 |
| Services recovering after their own fault | Count over all resident system services | 1 of 8 | From baseline |
| Recovery without a restart | Recovered runs over injected faults | Not measured | From baseline |
| Availability during partial failure | Share of other user tasks that still complete | Not measured | From baseline |
| Affected trust domain | Processes and grants lost per fault | Not measured | From baseline |

Criteria per proposed step ([K05, section 9](implementation/K05-PROCESS-MANAGEMENT.md#93-proposed-order)):

| Step | Criterion | Test form |
|---|---|---|
| A: reset | Every injected kernel and critical-service failure restarts without human action; proposed limit 30 s | Virtual machine without the debug-exit device; later the reference hardware |
| A: watchdog | A kernel that stops making progress restarts; a loaded but healthy system is never reset in the 24-hour run | Virtual-machine hang injection and soak; hardware for the real timer |
| A: restart limit | The configured maximum is never exceeded, also across resets; then the limited state or recovery route starts | Host test of the state machine; virtual-machine crash loop |
| A: state contract | Each restartable service lists lost, kept and unknown state; no unknown write is acknowledged or replayed | Contract review; negative tests per service |
| A: incident record | After a reset the previous failure is readable, bounded and free of user content | Virtual-machine reset with record check; host tests for damaged records |
| B: network | A new connection works within the limit after a fault; applications and unsaved work survive; old handles fail | Virtual-machine fault injection during transfer |
| B: volume, keyring | No confirmed write is lost; no key leaves the service; old handles fail | Fault injection before, during and after commit; independent disk check |
| B: hang detection | Each injected hang is detected within the configured period; false detections are counted under load | Virtual-machine hang and load tests |
| B: memory access protection | The kernel refuses to start in the product profile when a required processor protection is absent or off | Virtual machine with and without the processor feature |

Inject exit, fault, hang and repeated failure per service, in disposable virtual machines only. Also check that old handles fail after recovery and that the restart limit holds. Process termination alone does not represent real driver defects.

## Binding privacy checks
After introducing networking, NAS or AI, all relevant LP tests from LOCAL-PRIVACY-CONTRACT.md apply. Test peer identity, single-use invitations, explicit remote access, encryption of content and names, administrator deletion without a user key, stale uploads after revocation, quotas/restarts, network transitions, no vendor fallback, networkless inference, a separate model downloader, combinations of app permissions and independent recovery of NAS backups. These are future acceptance criteria, not completed results.

## Performance
Use a fixed machine configuration, versions, workload and measurement boundaries. Report sample count, median and spread/p95 where meaningful. Compare the same work with the same security guarantees. Do not compare TCG results with native Windows/macOS figures. Set realistic budgets only after measuring a baseline.

## Supply chain and releases
Later work: record dependencies and checksums, an SBOM, repeatable builds in clean environments, source review, signed artefacts and a recovery test. No CI secrets for unreviewed external pull requests. Keep release keys outside ordinary agents/CI build jobs; use a separate restricted signing step. Self-hosted runners for untrusted PR code must be disposable and isolated.

A CI badge proves only that the configured checks passed for the specified version. Do not describe an OS release as publishable before checking criteria, licensing, reporting channels, recovery procedures and limitations.

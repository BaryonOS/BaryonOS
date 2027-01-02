# Current project status
## Stop confirmation review repairs — 2 January 2027
The repair at `e98ab05b127b` sends the disk-wait notice while init is stopping,
retaining retries when the compositor queue is full. The bound Files process
may report either the current single-byte busy opcode or the previous SDK's
opcode; longer app-question messages retain their separate decoder.

The subsequent repair at `732809767509` records loss-confirmation eligibility
when the input arrives. A press made before the warning's reading interval
cannot become confirmation during polling; a fresh eligible press is required.
Automatic continuation after a short write remains available without the
loss-confirmation flag. The regression fails on the previous source and passes
with this repair, alongside all 35 affected stop tests, formatting and Clippy.

Only the first `stuck-disk` start allows an interrupted write. The second start
checks a clean commit. At `8698b6c2e4ed`, a residue exception requires the same
recorded sector address and unchanged active bytes. It permits either identical
old inactive bytes or full zeroing of a previously sealed future copy, matching
the existing `Store::clean` invalidation rule. Other inactive damage, changed
active bytes, active seals, generations, root lists, records and content remain
checked. Independent AI delta readings cover this boundary.

The preceding hosted head reached both shutdowns and save acknowledgements but
failed this metadata check. One unchanged local diagnostic reproduced it: the
active page stayed byte-identical while its uncommitted future copy became zero.
The transition is permitted by the source; the exact writer was not separately
proven. All 37 targeted host tests and a constrained replay of those retained
native metadata bytes passed after the oracle repair. The hosted disk matrix
then passed on head `3be00640dc11`: 19 layout cases, including both stuck-disk
saves and shutdowns. All 57 retained report and serial hashes were rechecked;
compact artifacts do not contain disk or ELF bytes for independent replay.

The later P2 repair at `1bff50c38d19` excludes fully blank inactive copies from
the cut-residue record. Such a missing prior copy cannot become acceptable on
a later clean read merely because it was already blank at the cut. The two
negative cases fail on the preceding source; all 38 targeted host tests and
the retained native metadata replay pass after the one-condition repair. The
sealed-future-to-zero and unchanged-active requirements remain intact. No
second guest was run for this tightening; its hosted acceptance is pending. The final canonical
build passes at runtime fingerprint `052f39ec1eb3`; retained kernel, loader and
manifest hashes are rechecked. Runtime bytes are unchanged by this host-oracle
repair, and it does not relabel that build. Hosted native
acceptance on the final tightening and main integration remain pending; the score stays
49/100. See the [review assessment](progress/assessments/2027-01-02-stop-anyway-review.json).

## Bounded stop confirmation integration — 1 January 2027
The existing stop-anyway change is composed at `f0f3b1c0a449` with the
accepted twenty-process and keyboard parents. The original 17-file child delta
is preserved exactly, including its added and removed source lines. Independent
AI readings cover the original semantics and the final composition; the
one-case workflow addition has a separate CI source reading.

A second request can continue past a busy disk or an app that does not close
only after the loss warning has been visible for one second. Locked and recovery
pages do not issue this flag. Init accepts the request only from its bound
compositor and cannot kill an app. After init has completed, the kernel uses its
existing process-death and capability-cleanup paths for apps left behind.
Timestamp bounds prevent a long disk wait from keeping an old Files stop
request valid indefinitely. The existing per-app wait and storage limits remain
unchanged; an interrupted write can lose unconfirmed
changes, as the warning states.

Nine affected host and quality commands pass, including the complete runtime
and window-session suites, 30 disk-layout tests, 216 workflow tests and
Actionlint. The canonical `native-window-session-net` build with its matching
`signed-desktop-test` loader passes at runtime fingerprint `b533db6188e5`;
retained kernel, staged loader and manifest hashes were rechecked. This is build
and host evidence. The existing hosted signed-desktop disk matrix, including
`stuck-disk`, and main integration remain pending; no new native, installed,
hardware or human acceptance is claimed. The score remains 49/100. See the
[assessment](progress/assessments/2027-01-01-stop-anyway-integration.json).


## Recovery-proof kernel integration — 1 January 2027
The composed candidate `9d305d1a7d56` includes the twenty-process parent
`92b16ea8c963` and the existing recovery-proof implementation. A single
holder-scoped witness records a prepared key only after its complete reply has
been copied. Replace and Adopt consume that same record before execution;
Adopt additionally requires the collected epoch. Failed first use cannot restore
the record. Host regressions cover incomplete collection, cross-holder refusal,
both consumption orders and abort; removing Replace consumption fails the new
regression. Existing PCR, copy, deadline and permission refusals remain required.
Affected host tests, Clippy, formatting and three functional software-TPM
variants pass. An independent AI reading covers the five manual merge repairs
and their composition with the twenty-process parent. The existing forgotten
and ordinary sign-in QEMU commands both exit 0 on runtime fingerprint
`7f7ab80103de`: 16 interactive boots include the deliberate interrupted boot
with raw exit -9; the other interactive boots exit 0. Raw loader observations
match all 16 reports, seven TEST role/image pairs pass pinned verification,
and 75 retained paths have preservation hashes. Backend hashes match exact
monotonically growing prefixes of the append-only backend logs; the first
verifier's whole-log assumption and failed result are retained separately.
These cases retain existing sign-in and recovery behaviour. The loader still
does not emit the new checked handover record, so this is not end-to-end
MakeRoom/Prove acceptance, encrypted-file recovery, physical TPM evidence or a
human audit. PR #2579 merged as `4bd0262fd5bf`; its complete merge tree matches the
expected composition and all 27 merge-group workflows passed. The score stays
49/100; B03 and R01 remain open. See the
[assessment](progress/assessments/2027-01-01-recovery-proof-integration.json).


## Processor protections and twenty-process capacity — 1 January 2027

[PR #2581](https://github.com/BaryonOS/BaryonOS/pull/2581) merged as
`ba6f3e4207ef`; its complete tree matches the tested queue composition and all
27 merge-group workflows passed. The kernel selects and verifies its own page
tables before enabling advertised SMEP, SMAP and UMIP. Local protected and
legacy starts, strict user-page fault cases, four-CPU execution and three S3
cycles retain their source bindings. Processor identity and microcode revision
reports do not claim that a mitigation has been activated.

The separate twenty-process candidate at runtime `d5f44c626327` provides 120
endpoints and queues of 20 messages, preserving six owned endpoints per process
and space for the other 19 senders. Existing authority, wire layout and refusal
rules remain unchanged. Host tests and an independent AI source reading pass.
M3/M4, supervisor quota, physical-memory exhaustion, audio IPC/full receiver,
IPC wait and four SMP cases pass: 44 local TCG guests, raw exit 33, with replayed
oracles and retained artifact hashes. General M3 and quota cover 20 processes;
the existing SMP workloads retain their 16/18-process sizes.

A paired canonical `native-system` release build adds 804 KiB to the loaded
kernel range, below the 1 MiB budget. Both authority tables remain static;
individual emitted frames do not establish a complete kernel stack bound.
The documented 16-condition IPC-wait workload, with about 1,000 rights and every
queue occupancy, has a maximum case median of batch means of 7.681 microseconds
on the host. This is a finite release-build measurement, not an individual
latency maximum or native performance guarantee. PR #2590 merged as `2d3122358c21`; its complete merge tree matches the
expected composition and all 27 merge-group workflows passed. Product-installation
and hardware acceptance remain separately scoped; no criterion or score is
promoted. See the [assessment](progress/assessments/2027-01-01-twenty-processes.json).

## Processor protections and twenty-process capacity — 1 January 2027

[PR #2581](https://github.com/BaryonOS/BaryonOS/pull/2581) merged as
`ba6f3e4207ef`; its complete tree matches the tested queue composition and all
27 merge-group workflows passed. The kernel selects and verifies its own page
tables before enabling advertised SMEP, SMAP and UMIP. Local protected and
legacy starts, strict user-page fault cases, four-CPU execution and three S3
cycles retain their source bindings. Processor identity and microcode revision
reports do not claim that a mitigation has been activated.

The separate twenty-process candidate at runtime `d5f44c626327` provides 120
endpoints and queues of 20 messages, preserving six owned endpoints per process
and space for the other 19 senders. Existing authority, wire layout and refusal
rules remain unchanged. Host tests and an independent AI source reading pass.
M3/M4, supervisor quota, physical-memory exhaustion, audio IPC/full receiver,
IPC wait and four SMP cases pass: 44 local TCG guests, raw exit 33, with replayed
oracles and retained artifact hashes. General M3 and quota cover 20 processes;
the existing SMP workloads retain their 16/18-process sizes.

A paired canonical `native-system` release build adds 804 KiB to the loaded
kernel range, below the 1 MiB budget. Both authority tables remain static;
individual emitted frames do not establish a complete kernel stack bound.
The documented 16-condition IPC-wait workload, with about 1,000 rights and every
queue occupancy, has a maximum case median of batch means of 7.681 microseconds
on the host. This is a finite release-build measurement, not an individual
latency maximum or native performance guarantee. Installation of this candidate,
hosted integration and hardware acceptance remain separate; no criterion or
score is promoted. See the [assessment](progress/assessments/2027-01-01-twenty-processes.json).

## Scalar x86 word fill and bounded scan observations — 30 December 2026

The kernel and native SDK `memset` fill complete words and an exact byte tail.
The existing ABI, zero-length behavior, unaligned ranges, low-byte value,
returned destination and cleared direction flag are preserved. No SIMD, memory
permission, DMA contract, timeout, scan policy or admission limit is changed.

The earlier paired TCG component passes both raw-33 cases with the original
oracles and restored disk region. Its loaded kernel symbol changes from 15 to
46 bytes. The separately signed TEST account candidate passes installation,
cold saves and recovery at source `dfd535e7f809`; its SDK symbol is 48 bytes.
These results retain their original source bindings and are not current-head
product acceptance. See the [component](progress/assessments/2026-12-30-native-word-fill-component.json)
and [account](progress/assessments/2026-12-30-native-word-fill-account.json) assessments.

A paired canonical Files link on candidate `f6ae1e42b569` changes `.text` from
196562 to 196594 of 196608 bytes, leaving 14 bytes. Both links and three
actual-source boundary harness cases pass. This is a candidate-specific build
result, not a general margin guarantee. The separate current product-input build
at runtime `2bd6d2c992be` passes; retained release/recovery compositors use
1935/2016 pages and Files executable loads use 193482/196608 bytes. These are
build and embedded-byte checks, not a new native product pass. A bounded TCG scan with the
retained word-fill account medium reads 564830208 bytes in 20.020937 seconds,
with zero errors, writes or allocated target blocks. The guest source differs
from the older R210 diagnostic, so no isolated speedup or complete installation
pass is claimed. Whole R210, hardware and full-release acceptance remain open;
the score remains 49/100 and P3 HOLD remains. See the
[current assessment](progress/assessments/2026-12-30-native-word-fill-current-files.json).

## Shared virtio-snd controller — 30 December 2026

Candidate `db86aff1f108` replaces the kernel audio executor with the shared
`Controller<Access>`. PCI selection, mappings, six pinned pages and the
independent RO used-ring alias remain kernel-owned. The shared controller
preserves the full fence; the kernel caller preserves fence-before-terminal
error handling. No dependency or capture path is added; production audio
rights and deadlines are unchanged.

The driver passes 94 host tests, Clippy, formatting and bare x86/ARM builds.
Four final kernel profiles and the five existing T3a plus two PCM guest cases
pass at source `ecf510ade472` on QEMU 11.2.0, `pc-q35-8.2`, all raw exits 33.
Retained manifests, firmware, ESP snapshots, serial and WAV data pass 67 hash
observations and the original frozen oracles. Source reviews are AI reviews;
selected emitted frames do not establish a complete stack bound. H03 remains
partial, the score remains 49/100, and P3 HOLD remains. See the
[assessment](progress/assessments/2026-12-30-shared-sound-controller.json).

## Cold HDA codec discovery component — 30 December 2026

The standalone High Definition Audio (HDA) component executes typed codec
parameter queries through caller-owned CORB/RIRB rings. Controller setup mutates
PCI, MMIO and ring memory; numeric layout checks confer no configuration or DMA
rights. Execution faults retain resources and refuse reuse; malformed requests
are rejected before publication. Adapter I/O failure
requires termination of the owning execution environment; observed stop is not
proof of posted-DMA drain and provides no resource-release API.

Sixteen hostile host tests, Clippy, formatting and bare x86_64/AArch64 builds pass.
One isolated qtest using two sequential CPU-stopped synthetic machines verifies
codec discovery, 260 repeated commands with ring wrapping, RAM guards before and
after, stop/BME readbacks and refusal of a non-cold controller without mutation.
Local RIRB response status is polled with global/wake/PCI interrupt delivery
masked and checked. No interrupt handler or routing authority is introduced.
A response counts only when it is in memory, whatever the pointers and the status
bit say. A half-finished one waits for the next poll and becomes a fault only at
the deadline.

These are host/component observations, not native guest, kernel/IOMMU integration,
firmware handoff, audio playback/capture, physical compatibility or complete H03
acceptance. The score remains 49/100 and P3 HOLD remains. See the
[assessment](progress/assessments/2026-12-30-hda-codec-discovery.json).

## Initial Settings read after delayed volume readiness — 30 December 2026

The initial Settings GET could report unavailable before the volume mounted and
never be repeated. The client now retries that initial read at the existing read
interval, using a fresh request identity. Unavailable remains visible until a
matching service confirmation; confirmed records and refused sends stop retries.
SET requests are never replayed. Authentication, account binding, IPC, storage
formats and admission limits are unchanged.

Runtime `0dbdd706b8b6` passes 899 window-session host tests (two existing ignores),
Clippy and formatting. The regression fails on the previous implementation.
Combined KVM TEST candidate `155d95d14dd1` passes USB-to-NVMe account installation,
two medium-free cold saves and recovery/refusal. Both cold starts show unavailable,
then volume readiness and a confirmed defaulted read with the unavailable flag
cleared. Manifest-matched release and recovery compositors use 1933/2016 pages.
A separate positive copy stores SET1 generation 1 and confirms the same record
after a cold start, preserving both documents and the outside region. The first
save's factory System-to-Dark mapping follows the existing Shell regression.
Hosted integration remains pending; these runs do not establish per-account
preference isolation or hardware acceptance.
See the [assessment](progress/assessments/2026-12-30-settings-initial-read.json).

The first hosted recovery run failed `storage-start-hang`: repeated unavailable
reads requested full repaint even when the displayed notice did not change.
Candidate `4ebe22421f8f` preserves the GET flow and reports repaint only for an
actual notice or unsaved-state change. All 906 host tests pass (two existing
ignores), with Clippy, formatting and progress validation passing. The unchanged
240-second TEST case passes locally in 17.806 seconds on TCG: input advances
from 0 to 2, the changed nonempty frame settles, and the complete seeded volume
remains unchanged. Twelve retained artifacts, staged kernel/loader, source
fingerprint and the canonical verdict are independently rechecked. The earlier
hosted failure remains retained; a different local QEMU does not establish an
exclusive timing cause. Final-head hosted acceptance remains pending.

The repaired hosted merge `08c94228ec48` also passes the same case in 37.687
seconds; all 174 retained receipt entries and the raw UART verdict are rechecked.
That artifact contains compact reports and UART, rather than independently
rehashable disk, frame or staged image binaries. A subsequent conflict-free join
of accepted main `0f90b9a97a` preserves the Settings client and repair while adopting
the accepted SDK and Files changes. The integrated workspace passes 914 host tests
(two existing ignores), Clippy, formatting and progress validation. Its final
hosted checks and queue-tree acceptance are still required.

The preceding display and preferences deliveries are verified on main at
`d9351e632379` (#2182) and `58e694ba8ea4` (#2164), respectively. Their source-bound
flash and leaf-loss evidence remains separate from this Settings change.

## Preferences and accepted UI catalog integration — 30 December 2026

The actual preferences queue conflict is resolved by a normal join of accepted
main `9bbca807c64f`. Four Settings and shell conflicts retain account-bound pin
persistence and authenticated labels while adopting the accepted text accessors.
Eight preference/account functions remain source-equivalent; desktop geometry,
SEM1 and the screen matrix preserve accepted main. No permission, format, timeout,
flash threshold or image quota changes.

Candidate `c612b6b4b7e6` passes 895 compositor and 107 graphics tests (two existing
ignores in each group), both Clippy checks, formatting and a signed product build.
Fifteen manifest-listed or staged input artifacts are rehashed; actual ELF usage
is 1932/2016 compositor pages and 196132/196608 executable Files load bytes.
Earlier installed preferences, lock/reissue and leaf-loss tests retain separate
source bindings. The original flash runner passes all 24 scenes on display merge
`d9351e632379`; two light transitions reach the existing maximum of three, so no
additional margin is claimed. Current hosted integration remains pending.
See the [assessment](progress/assessments/2026-12-30-ppr-catalog-integration.json).

## Personal preferences with accepted display and bounded atlas — 30 December 2026

Display PR #2182 is verified on main at `d9351e632379`. Its complete expected
merge tree matches Git. A subsequent KVM run passes all 24 flash scenes with
at least 29.9 frames/s; 69 retained hashes and equal runtime sources are checked.
The earlier selected leaf-loss result remains bound to its recorded raw-exit-33
source. These results do not establish physical scanout or full-release acceptance.

The preferences branch now normally joins accepted main and the released public
#2209 prerequisite. Only documentation and the clarified frame-receipt comment
required manual conflict resolution. A failed intermediate signed account build
exceeded the compositor quota before its VM; it remains retained. The existing
lossless compact-atlas row sharing resolves that measured integration failure
without changing quotas, external fonts, authentication or capability grants.

Runtime candidate `a1fafa245f1c` passes 895 window-session tests, 107 graphics tests,
both Clippy checks and formatting; each test group retains two existing ignores.
The preceding unchanged workflow inputs pass 204 contract cases and actionlint.
A source-equal installed KVM TEST candidate fits at 2010/2016 compositor pages and
passes account installation, cold saves, recovery/refusal and the positive PPR
copy. The pin record advances from absent to revision 1, then to revision 2 after
cold reopening. Note/history, volume ID, both initially empty system records and
outside data remain equal. All 24 supplied evidence hashes and the complete source
tree match. Visual pin presentation, filled system records, multi-account,
hardware and human acceptance are not inferred. Required current hosted checks,
reviews and acceptance of parent #2209 remain integration conditions.
See the [assessment](progress/assessments/2026-12-30-ppr-display-atlas-integration.json).

## Personal-preferences review isolation — 30 December 2026

The build-flag host tests now stub the native-build adapter before importing the
actual builder. Eight existing tests, including the compiler-failure case, pass;
the initial import failure remains recorded. The display client documents its
existing attempt-consumes-receipt contract: a failed presentation requires abort
and rebuild, since the kernel invalidates the batch on failure. No runtime or API
change is introduced. All 15 display-client tests pass. Existing native evidence
retains its original source binding; current hosted checks and review are required.
See the [assessment](progress/assessments/2026-12-30-ppr-review-isolation.json).

## Personal preferences with public integration prerequisites — 30 December 2026

The producer-bound clock prerequisite is also joined; no production source changed
from the validated PPR integration, and all 21 combined harness cases pass. Parent
#2206 is verified on main. Independent source-matched PPR-path evidence confirms
a saved Theme pin and cold toggle to its opposite stored state, preserving both
initially empty system records. This is not a visual-pin or filled-record claim.

The account-bound preferences candidate now joins the released display and Files
prerequisites. Existing heap ownership, authentication, revocation, transaction
and image-budget checks remain required. Only the documentation conflict needed
manual resolution; both complete contributions are preserved. No private UI
integration ancestry is published.

Current source `1e5acdcccaad` passes 879 compositor tests (two ignored), Clippy,
window/root formatting, 204 workflow tests and actionlint. The canonical signed
TEST product build and actual Files ELF test pass: compositor 2016/2016 pages,
Files text 196536/196608 bytes; all 13 app ELFs, kernel and loader match the manifest.
Separate intermediate Files BSS and compositor-quota failures remain retained.

A related cumulative installed TEST candidate passed cold note saves, recovery
and a positive desktop copy; that evidence keeps its own source limits. Exact-
head installed preferences, full multi-account, hardware, scanout and full-release
acceptance are not inferred. PRs #2182 and #2206 plus required hosted checks and
review remain prerequisites to normal main integration. See the [assessment](progress/assessments/2026-12-30-personal-preferences-public-parents.json).

## Personal-preferences accepted-main integration — 29 December 2026

The personal-preferences candidate now joins the accepted Files correction from
public main and the released authenticated-session label correction. Session and
Search display Lock only for an authenticated account; guest cover labels and
warning remain, and the existing broker still performs locking.

The Session subtitle also uses the existing profile display name for an
authenticated account, preserving the public-session text for guests. Its actual
host render test fails with the old detail arm (exit 101) and passes after the
correction; all 185 library tests and Clippy pass. The unchanged workflow inputs
retain the earlier 203-test/actionlint pass. After reservation capacity changed,
the original 4 GiB signed product build passed on source `51e0a984bc`:
compositor 2015/2016 pages and Files text 196536/196608 bytes. All 13 app ELFs,
kernel and loader match their manifest. Native Sheets and installed preference
checks remain required on this exact combination; earlier results keep their
original source bindings. No criterion or score is accepted by this source join.
See the [assessment](progress/assessments/2026-12-29-personal-preferences-accepted-main.json).

## Fixed-RTC clock qualification — 30 December 2026

The protected-Files gate now reads both hour digits, excluding colon and minutes,
and accepts only the native 09/12 masks of its fixed RTC fixture. A covered or
partial crop cannot become the cold-reopen reference. Zone persistence, two
samples, cold reopening, UTC restoration and all 600-second limits remain intact.

Meaningful regressions fail before the correction; all 20 host cases pass after.
The original full local TCG gate passes 15 starts in 187.7 seconds, including both
Athens observations and return to UTC; 235 retained artifacts were rehashed. The
initial crops from the earlier failed CI run are absent, so its complete timing
cause remains unproved. No product rendering or permission source changed.
Hosted and full-release acceptance remain open. See the [assessment](progress/assessments/2026-12-30-display-clock-known-hour.json).

## Bounded display integration — 30 December 2026

The current display candidate retains accepted main changes, a finite repaint
budget, direct interactive movement and a pre-stage framebuffer baseline. Built-in
glyph metadata is packed losslessly; external fonts and all image quotas remain
unchanged. Current source validation passes 867 compositor tests (two ignored),
19 probe cases, 18 Files harness cases, targeted Clippy and formatting.

All 24 native KVM flash scenes pass across three themes. The original selected
clipboard/workspace/leaf-loss scenario passes with raw exit 33 in 47.790 seconds;
166 retained artifacts and frozen bindings were rehashed. The signed TEST build
uses 2015/2016 compositor pages and 196536/196608 Files text bytes. These results
are bound to source `797734a448` and its recorded fingerprint.

The first hosted wave found one missed root-workspace formatting check in the
TEST fixture. Pinned rustfmt folds a boolean expression without changing its
tokens; the reproduced root fmt failure now passes. Earlier native timings
remain bound to the recorded runtime source.

A separate cumulative Horizon build stops before its VM at the Files data/BSS
budget after additional labels; that component correction and installed check
remain open. Standalone results do not accept that combination, physical scanout,
hardware or the complete release. See the [assessment](progress/assessments/2026-12-30-display-final.json).

## Display integration and qualified clock evidence — 29 December 2026

The display candidate now joins accepted shared-divider changes from main. The
sole scene conflict preserves the staged outer structure and the divider-specific
size hint. Current host validation passes 861 compositor tests (two ignored),
Clippy, formatting and 18 protected-Files harness tests.

The earlier hosted protected-Files failure occurs during the second time-zone
start. An empty clock crop could count as a changed hour and later match the
covered lock screen. Empty crops are now rejected without changing the displayed
time comparison, automatic lock or per-boot deadline. The initial reference crop
was not retained, so the exact historical repaint cause remains unproved. A new
full native build/gate was refused before execution by storage admission; the
combined source is not accepted by the earlier native results below.
See the [assessment](progress/assessments/2026-12-29-display-standalone.json).

## Dirty-frame standalone integration candidate — 29 December 2026

The display batch implementation and its compositor consumer have been combined
on public main without the unrelated personal-preferences implementation. The
existing display authority, epoch checks, prepublication validation, abort and
late-reply rules remain required. SMP recovery now passes its existing frame
allocator to the updated authority-retirement interface; scheduling and recovery
state transitions are unchanged.

The standalone source passes 13 actual-source staging cases, 17 probe host tests,
15 display-client tests and 851 compositor tests, with two existing ignored tests.
Both targeted Clippy checks, four formatter checks and the diff check pass.
On source `64fa2c4309`, the canonical display component build and QEMU probe
pass with raw exit 33; 22 retained artifacts and ten frozen input bindings were
rehashed. The SMP recovery cross-build also passes with manifest-bound outputs,
without an SMP execution claim. The signed TEST product build subsequently
passed: the compositor uses 2014/2016 pages and Files text uses 196500/196608
bytes; all 13 app ELFs and kernel/loader match their manifest. All 24 original
flash scenes subsequently passed in three themes, with at least 28.9 photos per
second. The original clipboard/workspace/leaf-loss gate also passed with raw
exit 33, including lock/unlock. Sixty flash artifacts and 100 leaf-loss artifacts
were rehashed. Standalone installed-account and required hosted checks remain
open; physical scanout and full release acceptance are not established.
See the [assessment](progress/assessments/2026-12-29-display-standalone.json).
## AHCI write/flush component — 29 December 2026

The separate opt-in AHCI `Writer` adds bounded WRITE DMA EXT and real FLUSH CACHE
EXT while keeping the default `Reader` read-only. The adapter assertion is not
independent authorization; the platform caller still owns target, grant,
generation and DMA lifetime enforcement. Forty-eight host tests and four
stopped-CPU QEMU controller tests pass, including full synthetic-disk comparison,
revocation, completion faults and quiesce/reattach. Clippy, bare x86_64 build,
formatting and progress checks pass. This does not establish a native-kernel,
product, IOMMU or physical route. Slow FLUSH may exceed the unchanged poll bound;
uncertain outcomes retain ownership. The score remains 49/100; see the
[component assessment](progress/assessments/2026-12-29-ahci-write-flush.json).

## TEST compositor retirement — 29 December 2026

The RUN23 key-gates fixture accepts the compositor's saved Ready state as well
as Waiting for its existing invalid-return injection. The real return validator
and cleanup still establish exit; no process state, right or timeout is changed.
An actual-source Ready regression fails before the correction and passes after;
15 host tests and the original native gate pass (41.555 s, all 25 runs/20 opens).
Historical timeout attribution remains bounded by the missing raw gate timeline.
See the [assessment](progress/assessments/2026-12-29-key-gates-ready-retirement.json).

## Release assignment — 20 December 2026

The [product tasks](implementation/PRODUCT-TASKS.md) map 220 related cases
and 79 additions to the existing release work. Resume with the case number,
FR row and profile, check existing evidence and implement only the remaining
outcome. Use the same run for privacy and recovery checks. The
[assessment](progress/assessments/2026-12-20-product-tasks.json) keeps
49/100. No case is accepted by this planning change.

The [seven open work packages](FULL-TEST-RELEASE.md#release-tasks-20261220)
extend existing rows. Resume each through its owning task with the linked
success and failure cases. This documentation change adds no runtime
evidence. The [assessment](progress/assessments/2026-12-20-release-acceptance.json)
keeps 49/100. The integration handoff below remains active.

## Integration handoff — 19 December 2026

Resume with the [delivery workflow](../CODEX-WORKFLOW.md#1-resuming-without-starting-over).
The current QEMU package boots a read-only GPT/FAT32 disk. Compare the full
`boot.img` against each build as well as the separate writable volume template
([R03 evidence](progress/assessments/2026-12-19-builder-repro-boot-disk.json)).
Older ESP-only results cannot establish disk reproducibility.

The packaged desktop now restores Light and the reduced-motion preference
across a cold restart ([#1392](https://github.com/BaryonOS/BaryonOS/pull/1392),
[verified run](https://github.com/BaryonOS/BaryonOS/actions/runs/50475229779)).
This closes [#1198](https://github.com/BaryonOS/BaryonOS/issues/1198#issuecomment-7865733099).
FR-S03 still needs an authenticated user binding and isolation across account
changes and restarts. A compositor connection alone cannot establish identity.
The same session authority is needed for [#1309](https://github.com/BaryonOS/BaryonOS/issues/1309).

For S09 and B05 keep [technical AI review and human audit evidence separate](decisions/ADR-SECURITY-REVIEW-PHASES-20261219.md).
Both human reviews remain open. S09 production activation still requires
all R8 conditions and a separate written owner decision.

Resume affected work with the [privacy contract, §5.1](LOCAL-PRIVACY-CONTRACT.md#external-observability).
It maps external recognition and linkability to existing domains, criteria
and checks. [The decision](decisions/ADR-EXTERNAL-OBSERVABILITY-20261219.md)
is binding. Implementation and acceptance remain open. The integration
mandate, release matrix and score of 49/100 are unchanged.

For R03 resume with the [FR-R04 release inputs and reporting check](implementation/FR-R01-R04-INPUTS.md#fr-r04-release-inputs).
The hosted product comparison at `4942653d9` covers ESP payloads and shared
package entries. Complete release media, support and reporting operations,
privacy and accessibility evidence remain open.

## Integration handoff — 18 December 2026

[ADR-BUILDER-INTEGRATION-20261218](decisions/ADR-BUILDER-INTEGRATION-20261218.md)
records the integration mandate and transfer of the licensing dossier.
The [full release matrix](FULL-TEST-RELEASE.md) and score of 49/100 stand.
Resume from the current PR heads and the [J evidence](handoffs/J/CURRENT.md).

## U03 accepted — 16 December 2026

U03 (Material from open to save, 3 points) is accepted: 46 → 49 of 100. The client
read-only mode leg (#889, #902) closed the last element of the 3 December pack, the
read-only state visible before an action (decision (a') of #585). All four library
legs pass on `main` `4fe367e9c` (push run 49891903876): write, cold reopen,
read-only service refusal and client read-only mode, each with raw exit 33 on one
disk lineage.
- **Limits:** the phases ran on the probe and test profiles, not on the
  `native-window-session-net` product image. The product image does not yet offer a
  read-only document. Human understanding stays with U06. All evidence is emulated.
- **Record:** [`U03-ACCEPTANCE.md`](verification/u03-acceptance-20261216/U03-ACCEPTANCE.md).
- **Process:** CI verifies the raw artifacts independently before the change is
  queued. A refreshed inventory of every open criterion follows in its own change.

## Native product integration checkpoint — 11 December 2026

The existing release workstream [#530](https://github.com/BaryonOS/BaryonOS/issues/530)
and draft [PR #1115](https://github.com/BaryonOS/BaryonOS/pull/1115) remain the
integration route. The project owner's temporary takeover mandate covers the
unavailable domain owners; protected review and acceptance holds remain binding.

Frozen source `9dcc6cbed5c485294f68ffd0e12232529b807fb8` builds the ordinary
`native-window-session-net` product with `desktop-mode` loader. Source fingerprint
v3 is `2d2b3020ea4760c52775b4f6e5d412a9055da0b346c6468d7ab7d5b8e0c49420`.
The inspected ZIP is `BaryonOS-integrated-9dcc6cbe.zip`, SHA-256
`0a6809307db794c2d21a7b91ac775ed000917db437edefc7d0249e5122e9b84b`.
The actual two-VM cold workflow passes: create/save, negative search, positive
body-only search before opening, reopen/append/save, and independent stopped-disk
decoding. Its report SHA-256 is
`e9b916ea39586665a69748b8aa17c17c0adf396784f2f0b049a91ebfc2496855`.
Both VMs were stopped by host QMP quit; this is not clean-shutdown, crash-recovery,
100-cold-start or endurance acceptance.

The integrated source includes acknowledged-input handling in Materiaal, a
separate Save/Discard/Cancel application-close decision, authenticated app close
adapters, and trusted menu/Alt+F4 routing. A close request waits for preceding app
input and replies; only a real observed process end removes the window. The
ordinary native UI-close attempts confirm both app exit paths and exact saved/
discarded bytes. Their complete gate remains failed because the driver sent F10
to Start/Search after the last window closed; the next frozen candidate must use
Escape to return to Desktop before F10. The missing viewer window-close handler
was also repaired and passes its 36 app host tests and native cross-build.
The targeted window suites pass 37 tests, including incremental/full pixel
agreement, and the separate app/controller tests and native cross-builds pass.

On source `069f5f78`, native execution also confirms monotonic registration of all
ten processes in the three-app normal profile, genuine viewer exit, and subsequent
Materiaal storage. Two driver limitations remain recorded: a second Calculator
result is not proven and two intermediate focus captures were overwritten. The
separate recovery probe passes live viewer rebind, viewer self-exit, compositor
replacement without resurrecting it, and survivor edit/save. These are bounded
execution records; the viewer still lacks the real document-selection portal.

The bounded independent review accepts the repaired network evidence limit and
the then-current 20-minute CI budget through `ec734394`. Main `45cb19df` (#998)
has since added its separate C4 resolve gate and 30-minute budget. This merge
preserves that native gate, its evidence, budget and mode-16 binding alongside the
new product checks; it retains main's stricter privacy parser. Final published-head D2 and
applicable hosted CI remain open. Local network-namespace execution is unavailable
with EPERM. The full acceptance matrix, authentication/encryption, complete native
application integration, reproducibility difference, physical and human evidence
remain open. The score is unchanged at **46/100**. Continue through #530 by
finishing the native close workflow, publishing the coherent tree in #1115,
rebuilding the published source and reviewing the exact resulting evidence.

## PR #998 integration repair — 11 December 2026

The project owner's explicit assignment covers conflict resolution and queue entry
for `n/window-session-net`, starting at `adc6f08a3a50fe4fc5e82ce4455323d68b7c0d93`.
Main `e2ad24872d8fb398675d954d97562feee9847d81` is integrated without rewriting
history. The build-profile conflict retains both the window-network profiles and
`native-window-session-keystate`. C4 resolve moves to mode 16 so the existing
subgrant helper retains mode 15; the manifest, client and scripted resolver must
agree. The runner must observe the full live settle interval and report wrapper
timeouts as failures. Capability grants, required gates and acceptance criteria
are unchanged. The separate same-address renewal report issue remains tracked in
#1106; no fix for that deferred issue is claimed here.

Write scope: the conflicting build profile list, C4 mode bindings and comments,
resolver regression tests, window-network runner and tests, a C4 resolve step in
the existing scale-1 window CI job with its evidence contract, and this checkpoint
and the unchanged-score assessment. The C4 test uses separate build/target paths
so packaging still consumes the normal window-network image.

Local verification: 205 targeted host tests passed before the runner extension;
the final runner and DNS-oracle suites pass all 48 tests, and all 109 workflow
contract tests pass. An independent source review approves the workflow delta.
Rust formatting,
privacy and progress checks pass. The native subgrant regression passes in QEMU
10.0.13 with raw exit 33. C4 resolve builds successfully, but its local execution
stops before QEMU because the execution environment denies the private network
namespace's interface query. The guard remains intact. Hosted acceptance must
therefore run C4 resolve and the default network smoke on the final head; local
host/build results do not stand in for those native checks.

Hosted follow-up on `403c97d6306cbc10aef6d74cb40b87144737e949`: the CI
host-quality and QEMU smoke jobs pass, as do the network-service/subgrant and
complete native-window workflows. The scale-1 normal/package job proves C4
resolve with raw QEMU exit 33 (12.63 s), followed by successful packaging:
https://github.com/BaryonOS/BaryonOS/actions/runs/48775747317/job/149962231042.
Its default network smoke also passes (21.307 s). This evidence is bound to that
head; it does not accept a later integration head automatically. The remaining
privacy-commits failure is the trusted base scanner mistaking a console marker
identifier in historical commit `997e4c92880f` for a literal device serial.
Prerequisite #1114 repairs that parser case without changing the allowlist,
history or required gates, and must land before the final #998 gate run.

Main advanced to `4e336362a6ed377b715b337491858481dbb52628` (#982) and is
integrated locally without conflicts. The merged six-phase cold-library contract
and C4 evidence paths pass all 157 workflow, runner and DNS-oracle tests on local
integration `7c6de538`; an independent delta review finds no blocker. A duplicate
unittest import is also corrected. Final published-head checks remain required.
The privacy prerequisite #1114 has landed on main as
`877556e12fbe4756c92118ab2b8cc3aee37d0ecb`, and that actual main commit is
integrated. The final review also identified literals hidden within wrapped
expressions. The final #998 correction checks every nested literal in the RHS;
only the exact historical END-marker length used as a slice bound remains
eligible. This preserves the historical console fixture without excluding
opaque literal values. All 61 scanner tests pass, including the original trim
fixture and nested string, bytes, numeric, formatted-string, container and call
arguments. The tested scanner also accepts the complete existing #998 history.
The final trusted-main per-commit check and source review precede publication;
final hosted gates remain required. The duplicate TEST-profile renewal finding
remains tracked in #1106.
The score remains 46/100; see
[the assessment](progress/assessments/2026-12-11-pr998-conflicts.json).

## PR #998 prerequisite — privacy scanner syntax correction — 11 December 2026

The owner's PR #998 integration task exposed two false positives in the trusted
base scanner's per-commit check. In an older network-runner test commit, Python
expressions assembling synthetic console bytes are mistaken for device serial
values. The final tree is clean, but the history check correctly retains old
commits in its scope. The correction must therefore land on main before #998 can
pass the existing trusted-base check.

Lead scope: the scanner's interpretation of Python expressions and focused
counterexamples, with independent review. Historical commits, allowlists,
workflow gates and privacy criteria stay intact. The exception now requires a
fixed literal manifest-pass marker buffer and refuses every additional syntactic
binding of that name, including local shadowing and parameters. Visible namespace,
dynamic-execution or reflection mechanisms withdraw the exemption for the whole
blob, including obtaining or passing references and ordinary aliases. This is a
conservative syntax check, not general runtime dataflow analysis. All 59 scanner tests pass,
including rejection of literal values, comments/docstrings and a real historical
finding that was later deleted. The repaired scanner passes the complete #998
history through `403c97d6306cbc10aef6d74cb40b87144737e949`; the trusted old scanner
also accepts this correction's added lines. Progress and whitespace checks pass.
The hosted reviews identified declaration-value, shadowing and dynamic namespace
gaps; the added counterexamples cover these cases. A regex prefilter avoids Python
parsing for files with no added serial-field candidate; selected files still use
the complete historical blob, and other rules and path findings remain active.
Independent delta review approves the narrow marker grammar, syntactic fallback
and prefilter. Main `4e336362a6ed377b715b337491858481dbb52628` is the integration
base for the renewed published head; required hosted checks remain the landing
condition.
This fixes a detection error and accepts no OS criterion; the score
remains 46/100. See [the assessment](progress/assessments/2026-12-11-pr998-privacy-prerequisite.json).

## Current handoff — progress reassessment — 24 November 2026

**Assessment: 41 → 43/100.** All 30 previously open criteria were reassessed
against main `2eb1c63d2afdf658f0e71d31f3542e320a7dd041`. B01 meets every
clause of its unchanged entropy/key-management criterion and earns its existing
two points. The other 29 remain open with concrete remaining requirements.
The 21 previously accepted criteria retain their existing evidence. No criterion
ID, weight or acceptance text was changed; no partial points were introduced.

The [B01 acceptance record](verification/progress-reassessment-20261124/B01-ACCEPTANCE.md)
preserves the actual main job's seven-case gate and original serial/results.
All seven native QEMU cases pass with raw exit 33, including manifest-bound
management recovery and ordinary-app refusals. The archive checksum and all
15 report/log hashes and sizes were verified. This accepts roadmap B01, not the
broader FR-B01 release condition, physical entropy or an external human audit.

### Visible implementation and verification

The existing progress register/generator now exposes a source-bound snapshot
beside formal acceptance. Across **113 explicitly scoped requirements** in the
30 reviewed criteria, **19 are implemented, 75 partial, 18 missing and 1 unknown**.
The inventory records **52 requirements with native QEMU evidence**, 26 with
host-test evidence and 2 with target-build evidence. No physical/human evidence
is credited in this inventory. These unequal, unweighted rows are not a second
OS completion percentage or an estimate of remaining effort.

The [generated matrix](PROGRESS.md#implementation-and-verification-snapshot)
shows what is delivered and the remaining gap for each row. Local source links
are pinned to the snapshot commit. Updating a task assessment does not silently
refresh that snapshot. Current native achievements include six settings cold
boots, document/library recovery, window/switcher scaling, USB mouse reattach,
DHCP/DNS/link/default-route tests, power recovery and bounded NAS management.
Search S3, read-only refusal part 2, native TLS/AI, physical support and human
acceptance remain explicit follow-ups.

### Reconciled task records

[The reconciliation receipt](verification/progress-reassessment-20261124/ledger-reconciliation.json)
records 34 updates to existing ledger entries. Nine stale blocked tasks are now
verified: B01-T2, B02-T2, B04-T3, N02-T2, N02-T3, N03-T1, N03-T2, U05-T1 and U05-T2,
at their individual host/native/design evidence scope. L01-T3 is a paused partial
checkpoint, not an active background worker. The ledger now has **45 verified
and 31 blocked tasks**, compared with 36 verified, 39 blocked and 1 stale active
entry. This subset is not the full roadmap and does not determine acceptance.

All previous history entries, task goals, dependencies and historical receipt/
source fields are preserved. Genuine audio, pairing and recovery-UI dependencies
remain. P04-T1 no longer waits for P04-T2; it still needs a scoped interruption/
recovery check plan before execution. The unattended controller remains disabled
and execution-held; no new worker is launched by this reporting change.

### Verification and handoff

Branch: `audit/progress-evidence-20261124`; lead is the sole writer. Three
read-only evidence audits covered the open criteria. A separate workstream
reviewed the protected reporting diff and reproduced reference-validation issues;
canonical paths, immutable snapshot links and literal prose rendering repair them.

- `python3 -B -m unittest tools.tests.test_progress tools.tests.test_agent_pipeline tools.tests.test_roadmap_runner tests.test_ci_workflows`: **246 tests pass**, exit 0, including 12 new reporting tests.
- `python3 -B -m compileall -q tools`: exit 0.
- `python3 -B tools/progress.py --write` and `--check`: **43/100**, consistent.
- Original rubric-field, artifact-hash and history-preservation checks pass.

The first ledger test rejected making skeletal P04-T1 ready without checks; it
remains blocked with the actual preparation gap. No tests or requirements were
weakened. The local CodeRabbit installation was blocked by automatic approval
review over an analytics connection to PostHog; no local CodeRabbit result is
claimed. The [repository-integrated CodeRabbit review](https://github.com/BaryonOS/BaryonOS/pull/481#pullrequestreview-6035904063)
completed and identified six minor documentation corrections. Current evidence
fields for H02-T4, H03-T3c, H05-T5b and H05-T6 now record the hosted results while
preserving their previous fields in appended history. Specific host-only sound
negatives, F10a, the unverified BARS=KEPT branch and the uncompiled post-wake
network refusal remain explicit. H06's unselected physical-PC set is missing;
the R02 row cites both native window-session jobs and distinguishes scripted
interaction from product latency/human acceptance and historical idle-CPU data.

PR #481 also reran the [seven-case native B01 gate](https://github.com/BaryonOS/BaryonOS/actions/runs/45354833616/job/138309956072):
all seven cases pass with raw exit 33 on tested merge
`acf1f5852eb507ed7f8c574909ece9a2347117d3`, whose tree matches reviewed head
`7d3a4e15c394c3c927690b18fbebed4d34f323d7`. Its source-v3 fingerprint is
`075ba4ea97c5067c35c941b7cb6fe26003221d1f79e23bf7fe6c8c96b2d65728`.
The subsequent review corrections affect documentation/data only. Final-head
review and required hosted checks still belong to the containing PR and must
pass before landing. Codex and Copilot review quotas were exhausted; their
unavailable reviews are not counted as approvals or code failures.

No OS runtime, dependency, native runner or native test input changed. Reused
evidence remains bound to its recorded source; the broad source fingerprint also
includes reporting tools, so the new reporting commit is not claimed to have the
same whole-tree fingerprint. Required current-head checks remain mandatory.
The next execution session starts with the relevant concrete remaining row and
one manual ownership claim, not an automatic continuation of the dormant queue.

## Previous checkpoint — PR integration — 24 November 2026

**Start here.** Fetch main, read AGENTS.md and [STATUS.md](STATUS.md), then compare
the intended change with current files and the relevant contracts. The original
workstream chats have stopped. Continue independent work while PR checks run;
dependent work needs an explicit base and preservation of its original child
delta after a squash merge. Keep one writer per branch or shared file.

### Incorporated work

The first four batches below have verified main landings. This checkpoint is
included with the final UI/input contribution; its actual native acceptance and
eventual squash commit are recorded on the containing integration PR. The batch
bodies and landing comments retain exact original source heads and mappings.

| Batch | Main commit | Preserved source PRs |
|---|---|---|
| [#476](https://github.com/BaryonOS/BaryonOS/pull/476) | `f5edc6aad2a80942c3ef57f587999933a595b573` | #427, #457, #470, #456, #434 |
| [#479](https://github.com/BaryonOS/BaryonOS/pull/479) | `aa19ff241272e6554fdc12164e5e17317c18cf66` | #452, #473, #465 |
| [#477](https://github.com/BaryonOS/BaryonOS/pull/477) | `ab9414cc37154525de9d38f99abb12328e1900b1` | #407, #408, #411, #459, #462, #413, #414 |
| [#478](https://github.com/BaryonOS/BaryonOS/pull/478) | `c3afc04ac2bc92228f2201af02ab69148c47e596` | #426, #440, #428, #431, #444, #468, #474, #445; #380 replaced by the verified successor |
| Final UI/input contribution | Included in this source | #436, #441, #455, #463, #469, #472, #461 |

The volume chain #407 → #408 → #411 → #459 → #462 and destination chain
#413 → #414 were preserved in order. Network combines #426 → #440 and
#444 → #468 → #474 with the related #428/#431 work. Search preserves
#463 → #469, including #463's complete starting head
`b79503818cf70f6da60bac4cfdd1015a7519dab9`. #441's #433 prerequisite was already
represented on main. An integration-branch merge alone is not main inclusion.

### Repairs and verified evidence

Volume INSTALL now retains phase and correlation after an uncertain BEGIN,
APPEND, COMMIT or collection write, and after failed cleanup. A confirmed BEGIN
is historical correlation, not ownership authority. A missing/malformed COMMIT
or collection reply may hide a durable change. No blind ABORT or replay follows
uncertainty; explicit ABORT does not consume an existing recovery record. Exact
acknowledgement is valid only after independently established reconciliation.
Archive-source failures remain distinct from uncertain RPC outcomes, and restore
reports count confirmed commits only. See the [S09 L2 contract](implementation/S09-L2-PROVENANCE.md).
The native NAS adapter likewise preserves post-delivery uncertainty.

The repaired source passed 194 volume and 11 NAS host tests, Clippy/formatting and
native compilation/ELF bounds. Hosted acceptance used the new lifecycle head
`4bcc6f8d67e35940054fb1a9f8f0116aceab1623`; earlier receipts were superseded.

| Native observation | Verified evidence |
|---|---|
| Volume: all 26 stages, including deliberate cuts and recovery; no timeout | [M6e volume gate](https://github.com/BaryonOS/BaryonOS/actions/runs/45304894273/job/138146193206) |
| NAS: normal and cold recovery raw 33; recovery disk unchanged with zero writes/flushes | [Normal/cold gate](https://github.com/BaryonOS/BaryonOS/actions/runs/45304894343/job/138146193719), [probe host/target](https://github.com/BaryonOS/BaryonOS/actions/runs/45304894343/job/138146194095) |
| Network: DHCP/DNS, link withdrawal/reacquisition, off-link route and full bounded port sweep | [Extension gate](https://github.com/BaryonOS/BaryonOS/actions/runs/45308625592/job/138158768805) |
| Network: existing six cases, including ordinary revoke | [Baseline gate](https://github.com/BaryonOS/BaryonOS/actions/runs/45308625592/job/138158768933) |

#445's separate sweep checks all 65,535 TCP ports and 16 bounded UDP ports before
traffic and after revoke/app checks. Its reviewed 320-second guest/360-second
host budget does not retroactively make #380's 180-second prototype successful.
The static bridge now publishes replies after its bounded ingress/poll, avoiding
an extra service-loop delay. Matching completion and the revoked-unpublished
fence remain before poll; pending tickets, yields and every limit are preserved.
The initial integrated native timeout prompted this repair; it was not accepted
as passing evidence. The CI evidence inventory also explicitly accounts for the
additional network preservation call (34 calls at that landing, with all checks retained).
The [original failed receipt](https://github.com/BaryonOS/BaryonOS/blob/70140ffcfb142e7728725458aa205869c448cc16/docs/roadmap-pipeline/receipts/N04-T1.json)
remains immutable. The distinct [manual successor receipt](roadmap-pipeline/receipts/N04-T1-successor-20261124.json)
and [retained evidence](verification/n04-successor-20261124/README.md) record N04-T1
as verified after independent native/source/main review. No controller session is
claimed. This replacement does not accept the global N04 criterion.

The UI integration aligns settings/search locks with SDK zeroize 1.9.2, adds the
six-boot settings sequence, retains separate search/read-only builds, and corrects
the Materiaal probe's Tab route with a real-controller regression. Its release
requires final-head display/settings, window-session scales 1/2, USB mouse
reattach and the explicitly selected Materiaal QMP/pixel measurement, alongside
required checks and CodeQL. The PR's final acceptance receipt supplies those
results; this source checkpoint does not predeclare a future run. The Materiaal
opt-in route preserves manual dispatch and all existing watchdogs.
The S2 search fixture refreshes its full snapshot after incremental rename/delete
before requiring an unchanged-generation refusal. The Python coverage caller
retains the complete XML under a 2 MiB per-file bound with an explicit required
path; missing-evidence failure and the total archive bound remain unchanged.
The window workflow also preserves each phase's original result and serial log
in its own bounded proof collection. This repairs an observed archive omission:
a successful scale-2 run produced reports larger than the former 1 MiB file cap.
The omitted report was not reconstructed or accepted as available proof. Required
phase files must be retained completely within the existing aggregate limit;
native commands and deadlines remain unchanged. See [CI-EVIDENCE.md](CI-EVIDENCE.md).

### Bounded follow-up work

- **Search:** #463's 23-test host adapter and #469's S2 binary/build/draft runner
  are included. S3 kernel/build wiring and native execution with the independent
  volume-image oracle remain open; the draft runner refuses missing wiring.
- **Read-only profile:** #455 delivers U03-T3 part 1. Part 2 must demonstrate
  actual service refusals and live counters. Isolated compilation is not that
  observation.
- **UI:** #472 adds five active recovery rows and four deliberately ignored
  specifications for existing Full/Quota, I/O, Deny-copy and compact clipping
  defects. It promises no production fixes. The fifth ignored case is inherited
  History order (#447); related compact-layout work (#448), human task studies
  and screen-reader acceptance remain open.
- **Hardware and network:** QEMU results remain tied to their source/profile.
  Physical hotplug/reference hardware, production issuer/delegation, durable
  revocation and broad TLS interoperability remain separate acceptance work.
- **Governance:** #473 prepares `merge_group` handling. Keep the queue disabled
  until predecessor reruns invalidate/rebuild affected groups or trigger a fully
  verified reevaluation, and the required checks/rulesets and actual operation
  are validated. Integration batches remain available. The issue controller
  remains `enabled: false` and under source-enforced `EXECUTION_HOLD`.

Select one bounded continuation, read [FULL-TEST-RELEASE.md](FULL-TEST-RELEASE.md)
and its relevant contracts, and work in an isolated branch/worktree. Current
delegated authority replaces obsolete permission loops; substantive acceptance
and branch protections remain. A revert reopens the source obligations it removes.
Historical handoffs below are records, not current ownership assignments.

**Assessment:** **41 → 41/100**. Criterion states, weights, acceptance descriptions
and existing evidence are unchanged. The assessment identifies the published
code parent `b3a5c24911e4bdaa09fb0276913b0b6f71ed809e`, whose tree matches the reviewed code, rather than
the later checkpoint or squash commit. Updating metadata accepts no criterion.

## Historical source-bound handoffs

## NEXT AGENT HANDOFF — H-track lead: H02 mouse reattach and S3 review follow-ups — 23 November 2026

**Delivered (H02-T4, verified, not accepted):** PR #461 adds the exclusive
`native-usb-hid-mouse-reattach` profile. After the `reports` sequence the guest retires the
keyboard, unplugs the generation-1 mouse with the left button held (released once), and
re-enumerates the mouse into the reused keyboard slot within the 16-page VT-d fixture (no new
page, grant or direction). It rejects both captured generation-1 completions (the reused-slot
one by its never-reused TRB address alone, guest-asserted), both generation-1 Session tokens and
the old ticket, then passes press/release, unplug and the budget denial; retired pages 5, 12, 6
and 13 are canary-checked. [Evidence](verification/h02-native-mouse-reattach-20261123/README.md):
`reattach-mouse` raw 33 (three runs), keyboard `reattach`, `reports`, `readonly` raw 33, mutation
control raw 35 (local QEMU 10.2.1, pc-q35-8.2, TCG). Independent AI review approve-with-minors,
fixed; re-review approve. The hosted `native-xhci.yml` row is a lead-scoped integration change
folded into #461; #461 stays acceptance-pending until `reattach-mouse` passes on QEMU 8.2.2.
**CodeRabbit review 6022999851 (S3 follow-ups):** after the wake the volume broker keeps the 0x40
length (-11) and range (-1) codes before its -14 refusal, through one `read_range` helper shared
with the unchanged pre-wake path; an init device-loss probe before the proven post-wake tick now
counts as unexpected and fails the gate. `test_power_system.py` 12/12 stages; no native probe
exercises the new post-wake -11/-1 codes (init issues only a valid read).
**Open:** keyring.rs:468 and run_system.py:171 (WAK_STS) wait for B-track write sets
(B01-T2, #456); `Engine::next()` still drops port events during command waits (documented).
**Score:** 41 → 41/100 (no criterion changes).

## NEXT AGENT HANDOFF — H-track lead: post-wake broker latches and quiescence gate (H05-R1) — 23 November 2026

**Delivered (H05-R1, verified, not accepted):** after a validated S3 wake the volume broker's
`reset`/`advance` and the keyring's `call` (0x60), `advance` and `quarantine_pending` return
before any device access (keyring only until the validated re-init of `test-system-s3-reinit`).
SUSPEND returns -8 while the volume broker is not quiescent (a held request, including an
unconsumed completed result). Every broker device call site is counted; after CLEANUP the kernel
requires zero post-wake accesses outside the accounted re-init path and live counters at the
wake. New profile `test-system-s3-held-completion` provokes the volume `reset` latch through a
labelled gate-defect injection (exact log `[-8,-6,-4,-1,-8,0,-14]`, one suppressed reset).
[Evidence](verification/h05-s3-held-completion-20261123/README.md): `test_power_system.py`
12/12 stages, five `run_sleep.py` cases raw 33/37/39/37/39 (local QEMU 10.2.1, pc-q35-8.2, TCG).
Three independent AI reviews approve-with-minors, fixed; the verifier's two test survivors are
closed with four mutants. ADR-H05-S3-SYSTEM amendment H05-R1.
**CodeRabbit on #415:** the net-link counter-window check now also requires the first window to
open after the initial up edge (`6c2d159b`).
**Open:** the keyring latches and volume `advance` are checked by source shape and counter only;
hosted `native-power.yml` runs all five S3 cases since `a5a378fd` (green on `b94be044`).
**Score:** 41 → 41/100 (no criterion changes).

## NEXT AGENT HANDOFF — H-track lead: S3 rejection exit and fixtures (H05-T6b), re-init review fixes — 23 November 2026

**Delivered (H05-T6b, verified, not accepted):** in `native-acpi-s3` every refused S3 plan and
every cleanly disarmed FACS store failure exits 0x13 (raw 39); `corrupt-facs` therefore moves
from raw 33 to raw 39. New fixtures `test-acpi-s3-unarmed-wake` (raw 37; page token 0, so only
the `ARMED == 0` clause refuses) and `test-acpi-s3-facs-end` (raw 39). The 32-bit wake stage
loads CR3 from `NOS_S3_CR3` in the kernel image; wake-page offset 8 is reserved. Independent AI
review: approve-with-minors, fixed in `04212e8d` (fixture token 0, third mutation) and the
ADR-H05-S3-SYSTEM/ADR-H05-S3-WAKE amendments. [Evidence](verification/h05-s3-rejections-20261123/README.md):
five `run_sleep.py` cases raw 33/37/39/37/39 (local QEMU 10.2.1, pc-q35-8.2, TCG).
**CodeRabbit review 6023531102 (re-init):** `reinit_fail` no longer resets the device before
`rediscover` validated the BARs, and stages 3–4 of `reinit_poll` hold no `REINIT` borrow across
the 0x60/0x61 handlers (`8530dd14`); native `power-s3-reinit` passes.
**Open:** hosted `native-power.yml` ran only cycles/corrupt-facs/stale-token at this checkpoint;
`a5a378fd` later added the two new cases. R1 port and the
CR415 tooling fixes are in flight.
**Score:** 41 → 41/100 (no criterion changes).

## NEXT AGENT HANDOFF — H-track lead: Bochs DISPI mode-set fixture (H03-T4) and #409 review follow-ups — 23 November 2026

**Delivered (H03-T4, verified, not accepted):** draft PR #417 (`claude/h03-dispi-20261123`,
head `009af7ad`, from `main` `035b44e5`). Profile `native-dispi-probe` binds exactly one
1234:1111 display, checks that BAR0 (masked) equals the GOP base and that memory decode is
enabled, sets four allowlisted 32-bpp modes through DISPI with full register readback, and
verifies each mode pixel-exactly against a QEMU screendump; any other display device is
refused fail-closed. [Evidence](https://github.com/BaryonOS/BaryonOS/blob/0f2b9881b23d74f6240e22c8fde2749e30b28381/docs/verification/h03-dispi-modeset-20261123/README.md) (on the #417 branch):
positive raw 33, negative raw 35 (local QEMU 10.2.1, pc-q35-8.2, TCG). An independent AI
review found no blocking or major findings; minors were fixed in `91bd4135`. The hosted
`native-display-input.yml` step is queued with the integration manager, after #410 and #409.
**#409 integration-review documentation items:** item 5 — the extended FACS vector policy is
documented as QEMU/OVMF-only (ADR-H05-S3-WAKE-20261119, Decision item 3). Item 7 — the retired
generation-1 DMA pages that stay mapped in the VT-d domain are documented as a fixture-only
pattern (NATIVE-USB-HID.md, reattach step 7). Item 8 — the raw artifacts of
`docs/verification/h05-s3-system-20261123/` are produced by the hosted `native-power.yml`
job; the committed README summarises them and does not replace them.
**In flight:** H05-T5b (virtio-rng re-initialisation after the wake), H05-T6 (#409 review
items 1–4), H03-T3c (virtio-snd hardening), H-CR415 (CodeRabbit tooling findings on #415).
**Next:** review and integrate each builder; then the queued items (APP-caller 0x91 negative,
remaining CodeRabbit findings) and H02 mouse reattach. #415 is retargeted to `main` by this
session after #409 merges.
**Score:** 41 → 41/100 (no criterion changes; H03 and H05 need further native and physical evidence).

## NEXT AGENT HANDOFF — H-track lead: post-wake device-loss refusal (H05-T5a) — 23 November 2026

**Mandate:** project-owner H-track pipeline instruction of 23 November 2026. PR #409
(`ccr-38238c58-g8y1l6`, head `02ef433f`, hosted checks green) has no established
exclusive writer (idle local session plus idle cloud sessions [9376d3]/[89a9d2]), so it is
left untouched; this work is on the dedicated branch `claude/h-track-20261123`, stacked
on `02ef433f`, in a draft PR to `main`. No merge.
**Delivered (H05-T5a, verified, not accepted):** in `test-system-s3` the post-wake -14
refusal now precedes the authority lookup; init's 0x60 and 0x40 requests after the wake
each return -14 and the kernel requires the exact tagged log (ADR-H05-S3-SYSTEM-20261123
item 3 amended). Review fix `5baafc33`: stray `SYSTEM:SUSPEND*` evidence is refused in
every non-S3 case. [Evidence](verification/h05-s3-wake-refusal-20261123/README.md).
**Checks (exit 0):** `test_power_system.py` 8/8 on `5baafc33` (power-s3 raw 0, recover
raw 33); `run_sleep.py --case cycles` raw 33; harness 29, test_sleep 17, CI workflows 28,
CI evidence 38; preflight strict; fmt; `progress.py --check`.
**Environment finding:** the six `tools/tests` errors in `test_agent_isolation` and
`test_agent_pipeline` reproduce only with the inherited `GIT_EDITOR`; with every `GIT_*`
variable unset, all 68 tests pass. They are a session-environment artefact (the tests fail
closed by design), not a code defect.
**In flight:** H03-T4 Bochs DISPI mode-set fixture on `claude/h03-dispi-20261123` (from
`main` `035b44e5`, probe-first; hosted evidence needs a `.github` integration request).
**Next:** H05-T5b virtio-rng re-initialisation after the wake (new `test-system-s3-reinit`
profile; fail closed if BDF, IDs or BARs differ after OVMF resume); then H02 mouse reattach.
**Score:** 41 → 41/100 (H05 needs device re-initialisation and physical acceptance).

## NEXT AGENT HANDOFF — H-track lead: S3 from the running system (H05-T4) — 23 November 2026

**Mandate:** project-owner H-track instruction (19 and 23 November 2026); this
local session is the single writer of draft PR #409 (`ccr-38238c58-g8y1l6`). No merge.
**Source:** `e02ff67c` (feature `31481f23`, review fixes `e02ff67c`) on top of the
cloud session's merge `af1b650c` (its snd hardening was integrated, not overwritten).
**Delivered (H05-T4, verified, not accepted):** `test-system-s3` adds syscall
`0x91` SUSPEND under ADR-H05-S3-SYSTEM-20261123 (amended the same day to match
the implementation). Init proves -8/-6/-4/-1, one granted S3 cycle, a ring-3
stack pattern and a timer tick after the wake, the one-shot -14, then S5; a cold
recovery boot of the image passes. The S3 path sits behind an internal
`acpi-s3-core` feature; `sleep.rs` is split into `resolve` and `cycle` with
unchanged native-acpi-s3 output.
**Checks (exit 0):** `test_power_system.py` 8/8 including power-s3 (raw 0) and its
recover (raw 33); `run_sleep.py` cycles/corrupt-facs/stale-token raw 33; host suites
(system harness 61, test_sleep 17, CI workflows 28, CI evidence 38, GS discipline);
fmt. `tools/tests` has 6 errors in `test_agent_isolation`/`test_agent_pipeline`
("Git environment overrides require a verified controller adapter"), from this
session's git environment, in files this slice does not touch.
[Evidence](verification/h05-s3-system-20261123/README.md).
**Limits:** QEMU/OVMF/TCG only; devices are lost across the wake (their -14
refusal is code-reviewed, not exercised natively); no physical firmware, AML,
SMP or FPU across sleep. Hosted `native-power.yml#power-system-gate` runs power-s3
automatically through `test_power_system.py`; its step name still says "three"
cases (protected file, cosmetic).
**Next:** hosted CI on the pushed head; then H04 `flap`/`reset` link cases, H02 mouse
reattach, or the H03 bochs DISPI mode-set fixture. Note: cloud session
[9376d3] kept pushing to this branch after "This session leads"; every push here
first verifies the remote head.
**Score:** 41 → 41/100 (H05 needs physical acceptance).

## NEXT AGENT HANDOFF — H-track lead resumed — 23 November 2026

**Mandate:** project-owner H-track instruction, renewed on 23 November 2026, on
branch `ccr-38238c58-g8y1l6` (draft PR #409). No merge or auto-merge.
**Recovery:** the 19 November session ended on its usage limit after pushing
`1dbf597c`; nothing else was found unpushed. The Codex H branches (#369, #371,
#372, #384) were already merged into main. The main checkout holds about 920 staged
files from another writer; they were left untouched.
**Done this session (verified, not accepted):** CodeRabbit F8/F11 and the runner
machine pin (`cc173d8e`); an unused import (`a616980f`); an independent focused
security review of the snd fixture: no blocking finding, findings 1–3 fixed
(the event loop is bounded per call, reset and BME-off happen before the fence
bookkeeping, and BME-off is retried). Host checks pass. Local native snd is NOT RUN
(QEMU 10.2.1 locally, the runner pins the 8.2 series); hosted `native-xhci.yml` is
the native evidence. A local S3 baseline (`run_sleep.py --case cycles`,
`pc-q35-8.2`, QEMU 10.2.1, OVMF 2025.11) gives raw 33 with 3 cycles.
**Decided:** ADR-H05-S3-SYSTEM-20261123 (H05-T4 design: test-profile syscall 0x91
SUSPEND behind POWER and the storage gate, a synchronous sleep, devices lost after
a wake, then POWER_OFF).
**Next:** implement H05-T4 under that ADR (`test-system-s3`: sleep.rs cycle
refactor, 0x91 in m3/system.rs, an SDK wrapper, init calling suspend before
power_off, a QMP wake in the system runner, then a `native-power.yml` case).
Small QEMU follow-ups from read-only scoping: H04 `flap`/`reset` link cases, H02
mouse reattach (16-page DMA budget), and an H03 bochs DISPI mode-set fixture
with a screendump oracle. Not feasible in QEMU: Wi-Fi and Bluetooth.
**Score:** 41 → 41/100. Every open H gate (H02–H06) requires physical reference
hardware and the owner decisions OD-HW-*; nothing here is accepted.

## NEXT AGENT HANDOFF — H-track lead: native ACPI S3 (H05-T3) — 19 November 2026

**Mandate:** project-owner instruction of 19 November 2026 assigns the whole H track
(H01–H06) to a Claude hardware-track lead on branch `ccr-38238c58-g8y1l6` (one draft PR).
**Source:** `887c446d8b530b17ba34a1e9798b6e3d012aedcc` on base main `035b44e` (first slice `9c707c8`, then CI and review fixes).
**Delivered (H05-T3, verified, not accepted):** the independent kernel suspends to RAM
and resumes three times per boot through its own wake path (`native-acpi-s3`), with
negative profiles `test-acpi-s3-corrupt-facs` and `test-acpi-s3-stale-token`.
`parse_s3` now accepts the ACPI 1.0b FACS that QEMU 8.2.2/OVMF really builds (main
rejected it). OVMF's real-mode S3 transfer stub cannot run under QEMU TCG (16-bit EIP
truncation); the profile arms a 32-bit entry under the explicit `Edk2Version0Extended`
policy and restores `SCI_EN`, which OVMF leaves clear (ADR-H05-S3-WAKE-20261119).
**Checks (exit 0):** acpi-power test/clippy/fmt/freestanding build; root `fmt --all`;
`test_sleep.py` 6 host counterexamples; `run_sleep.py` cycles/corrupt-facs/stale-token on
source v3 `7710f46d…` (earlier rounds `ce3e3145…`, `e76b8fbf…`); S5 ×5 + corrupt-DSDT ×2, standard, M2 and M3 smokes; actionlint and
CI workflow/evidence tests. [Evidence](verification/h05-native-s3-20261119/README.md).
**Limits:** QEMU/TCG only; no physical firmware, other wake sources, AML `_PTS`/`_WAK`,
devices/services/SMP across sleep, thermal or battery. Score 41 → 41/100.
**Integrated H06-T4 (verified, host):** `docs/drivers/physical-protocols.json` (seven blocked
physical protocols with safety constraints), `tools/hw_evidence.py` (OpenSSH-signed records bound
to protocol/target/image/source/inventory; empty signer list fails closed), matrix schema 2 with
nine open owner decisions; 25 tests with real ssh-keygen signatures (merge `839fb2c`, fix `9f66bf1`).
**Integrated H02-T3 (verified, QEMU):** same-port USB keyboard reattach in the xHCI/USB-HID
fixture: generation-2 re-enumeration with continued rings, replayed generation-1 event/token/ticket
rejected, second unplug, budget-denied third attach (merge `af9b0bc`; reports/readonly/reattach
raw 33 on source v3 `1ae4ed7f`; `native-xhci.yml` now runs `reattach`). Pitfall: a worktree nested
in the checkout duplicates the kernel `rustflags` (linker script twice); run native gates from a
non-nested checkout. The AI security review of the DMA/ring changes found no blocking issue;
its low finding O1 (the native stale-ticket check was phase-based) is fixed by a generation-specific
check while generation 2 is `Enumerating` (diagnostic 51), verified natively on source v3 `6ed7b9a2`
with a mutation control; O2–O5 are informational and recorded in the H02 evidence README.
**Integrated H03-T3a (verified, QEMU):** kernel-only virtio-snd PCM output fixture
(`native-virtio-snd-probe`, IF0 M2, fixture 00:08.0, `-icount`) with an exact WAV oracle: normal,
no-device, access-platform, fence-reinit and quarantine raw 33 on merge `167c2bc` (source v3
`aadc6b7b`; WAV hashes equal the builder runs), plus xHCI/USB/S3/smoke/M2 regressions;
`native-xhci.yml` runs the five cases. Three QEMU 8.2.2 deviations are recorded in
ADR-H03-SND-FIXTURE-20261119 (PCM_INFO used length checked in the QEMU source). No ring-3 audio
path: owner decisions B1, B2 and B4 stay open. A focused security review is running.
**Integrated H04-T3 (verified, QEMU):** virtio-net link loss and reconnect with a fail-closed
broker behind the test-profile link query 0x74 and refusal -23 (ADR-H04-LINK-20261119): link
normal/nostatus/storm, native-system-net, network-service normal/device-reset and the POWER gate pass
on merge `5bef53f`; `native-system.yml` runs the link cases. No product link API, Wi-Fi or Bluetooth.
**In flight:** H06-T4 CodeRabbit findings (13 verified verdicts; implementation resumes); CodeRabbit
review of `920b909` (snd used-ring and fence findings, runner machine default); focused security
reviews of H03-T3a and H04-T3 (first attempts hit the usage limit). H05-T4 design is ready
(synchronous S3 syscall 0x91 behind POWER and the storage gate). An independent AI review of the S3 diff
found three low findings (all refuted for this profile, applied as hardening); hosted
host-quality found two real defects (GS discipline, ledger protected path), both fixed.
**Next:** H05-T4 (S3 from the native-system
profile via the POWER capability behind the storage gate, PIC/PIT re-init, resumed
processes) on top of H04-T3's QMP hook; H06-T3 inventory image. Physical acceptance
needs owner decisions H06-T2 and authorized hardware.

## NEXT AGENT HANDOFF — owner decision package recorded — 19 November 2026

**Source:** main `8f970866`. The project-owner decisions of 19 November 2026 are
recorded in [DECISIONS.md](DECISIONS.md): ADR-S09-DESTINATION-20261119,
ADR-B03-B04-TARGET-20261119, ADR-DESIGN-TOKENS-20261119, ADR-P-NAMES-1-20261119,
ADR-PROGRESS-ROUTE-20261119 and ADR-W001473-PROVENANCE-20261119. They approve
architecture and route only; no criterion is accepted and no production signing,
key generation, firmware change or physical-device work is authorized.
**Next action:** pursue the #43 route (S09, N02, U05, H02/U03) within each
workstream's ownership. For #283, follow the owner's follow-up decision recorded
in ADR-W001473-PROVENANCE-20261119. Applied on main: W001473, which has no
verifiable grant (#397), and the 27 other imported records (#399) are excluded;
this checkpoint's PR #400 excludes the 5 third-party records with unknown terms.
The corpus then holds 3,099 records with 33 exclusions in
`.agents/skills/os-dev/references/exclusions.json`. Five records may carry notice
or share-alike obligations from a named upstream licence; the upstream evidence is
recorded in `docs/verification/osdev-licence-obligations-20261119/` and their
disposition is an owner decision. The 12 quotations are a separate owner decision.
These records stay in the corpus as uncertain until decided. The pre-CC0 review and
the screening for older copied text are recorded in PR #398
(`docs/verification/osdev-corpus-rights-20261119/`): of its 1,298 uncertain records
(including the pre-CC0 pages), the five third-party records excluded in #400 have a
disposition and 1,293 still need one. Open
detail: the redirect records W002146 and W001978 point to excluded pages and are
left in place pending a decision. #283 stays open until every uncertain record has
a disposition.

## NEXT AGENT HANDOFF — PR integration pass — 19 November 2026

**Source:** main `ea628ef5d9ae523cc53aa0c2d1761bb7c0654463` after #393. Lead integration session; no criterion accepted.
**Merged in creation order:** #365–#379, #381–#393 (squash, strict required checks
green on the exact head; no CodeQL bypass). Ledger conflicts were merged per task
(history union, main preferred on true field conflicts).
**Review repairs made during integration (focused tests, negative controls fail without fix):**
#370 recovery of a withheld, never-submitted DHCP TX frame; #373 kernel policy-probe
observer accepts the 34-case report (local `tools/test_policy_envelopes.py`: raw 33,
`UPDATE:POLICY_PROBE:PASS`); #375 Rust volume oracle fixture mirrors the native probe;
#377 `recover` requires a flush/readback barrier; #378 corruption recovery keeps intact
tombstones; Dependabot coverage for new cargo workspaces; CI-L1 protected path moved
from `write_paths` to `lead_paths`; memchr 2.8.3 provenance recorded.
**Open PRs:** #360 permanent exclusion (Claude UI/UX). #380 blocked: native full-port
sweep projects ~591 s against the 180 s budget (QEMU 35); needs protocol scheduling
or throughput work. N04-T1 `receipt` is null on main until #380 lands.
**Issues (all remain open):** #41 needs native policy storage/ingress and production
custody decisions; #42 needs long-lived kernel/device-service handoff and physical
hardware evidence; #43 tracks 20→50%; #274 English coverage remains large;
#283's 33 historical PRs were reconciled on 17 November (including merged #154 and
#155); only the unestablished original licence grant for the W001473 historical
source remains, which needs external rights evidence, not code.
**Next action:** repair #380 (bounded sweep scheduling within the 180 s budget while
keeping full-port coverage), or continue #41/#42 native slices; #283 waits on
W001473 provenance evidence.

## NEXT AGENT HANDOFF — L01-T3 partial delivery — 18 November 2026

**Source:** `4a9a44ac4046dcfd69df1abb73f428522e703f65`, `codex/l01-reference-forward`, base `fac5a864`.
**Delivered:** allocator-free no_std f32 dense/ReLU, RMSNorm, SwiGLU and exact
little-endian tensor decode. Shape/work/nonfinite checks; caller-owned scratch;
output unchanged on error. Combined dense work capped at1,048,576 MACs.
**Checks:**7 host tests (including75 shape combinations against an independent f64
oracle), Clippy/fmt and scalar freestanding release library build, all exit0.
[Exact receipt](roadmap-pipeline/receipts/L01-T3.json). libm0.2.16 MIT verified,
locked with soft-float-only selection; build script inspected before use.
**Limits:** no full transformer/model/tokenizer or native inference. Library
compilation does not prove linkage or FP context preservation. Native/quality/
hardware/human checks NOT RUN. Component CI must accompany integration; shared
workflow is already owned by pending PR391. No CPU profile/grant changes.
**Stop:** project owner explicitly requested finish/push/draft PR to end this
session. No worker/background job remains. L01-T3 is partial, not accepted.
**Resume:** continue bounded attention/RoPE/KV building blocks on this reference
branch after checking write ownership; then real verified-artifact/model graph.
Do not repeat unchanged matrices or duplicate the integration agent's work.
Integration/ClaudeS09/UI/foreign WIP and unattended hold preserved. Score41→41/100.

## Retained checkpoint — unified governance implementation — 18 November 2026

## NEXT AGENT HANDOFF — supervised delivery checkpoint —18November2026

**Latest slice:** CI-L1 source `6db0ea9e`, `codex/ci-power-lifecycle`,
base `fac5a864`. Existing power-lifecycle-core now uses the unchanged component
quality steps, Rust1.100, permissions and maxparallel4. Seven Rust tests, Clippy,
fmt, scalar freestanding build, actionlint1.7.12 and27workflow tests exit0.
[Exact receipt and tool provenance](roadmap-pipeline/receipts/CI-L1.json).
Missing actionlint was installed only under ignored build after release checksum
and MIT verification; no global toolchain/default/PATH changed.

**Functional deliveries:** USB hotplug core372; verified-artifact safetensors374;
native NAS quota/cancel/offline eviction375 (normal/cold QEMU33); settings377 and
search378 standalone cores (shared SDK membership still integration-owned).
Capability model381 explores19607 nonempty prefixes and rejects an isolated
revoke-weakening mutant. Native cold refusal382 passes55host tests and normal,
recover plus four negative QEMU33 cases with unchanged cold disks. Its true
multi-record chunk/replay coverage remains partial. Full-port prototype380 is
BLOCKED on measured throughput, not accepted natively. Repro comparator379 reports
actual loader/ESP differences; it does not claim reproducibility.

**Supporting work:** structural LP checker383, hardware matrix384 and proposed
review inventory390 are not compliance/security/hardware acceptance. Proposals
385/387/388/389 enable owner decisions without adopting authority; TLS evaluation386
remains partial/blocked. Existing model pin preserved; no inference/model download.
Earlier branch evidence retains its own source/compiler; no Rust1.100/current-main
native acceptance is inferred from older Rust1.90/1.91 receipts.

**Stop reason:** no unclaimed READY/active task remains in this ledger (22 verified
bounded tasks, including proposals/checkers;43 blocked). Historical PR333/336 are
MERGED and no longer active ownership holds. A narrow source lookup replaced the
selected stale native holds: N02 needs PR370's missing coordinator join; H04 lacks
a native link-event/reconnect seam and its limited probe overlaps PR380's harness;
H02 already proves terminal unplug but needs a new ring/lifetime coordinator plus
PR372 before safe re-add. Keyring/S3 follow-ups overlap PR364/371. All seven directly
relevant PRs364/369/370/371/372/380/382 were still OPEN at the last ownership check.
No waiting/polling, duplicate implementation or security certification was started.

**Exact next claim:** N02-T3 native DHCP/link-transition, after PR370 integration
and explicit write-set release. Reconcile only that new main/source/ownership,
record a bounded fixture/write set, then actual native peer checks. H04-T3 and
H02-T3 remain separate interface/lifecycle work, not QMP-only acceptance. Newly
integrated standalone crates374/377/378 need component CI entries with integration;
this CI-L1 change covers the already present power core only.

**Preserved:** integration branches/merges/closure stay with Integration Manager;
ClaudeS09/UI and original dirty checkout untouched. Unattended hold and mandatory
hooks/protections retained. Hosted checks, hardware and external human audit are
NOT RUN/NOT CLAIMED here. Score41→41/100; no criterion/weight inflation.

## Retained checkpoint — unified governance implementation — 18 November 2026

## NEXT AGENT HANDOFF — continuous roadmap checkpoint —18November2026

**Current slice:** B05-T1 source `685d2d50`, `codex/b05-review-scope`,
base `fac5a864`. Seven proposed review boundaries/37 path references;
two negative test groups and actual checker/compileall pass, exit0. This is
path validation only, no audit or new security acceptance.
[Exact current receipt](roadmap-pipeline/receipts/B05-T1.json).

**Functional delivery retained:** USB hotplug372; safetensors parser374;
native NAS quota/cancel/offline eviction375; settings core377/search core378
(shared SDK membership pending integration); reproducible comparator379 reports
loader/ESP differences honestly; capability exploration381 rejects its deliberate
revocation mutant; native cold AEAD/wrong-secret refusal382 passes55host tests and
normal/recover/four negative QEMU cases, raw33 on its exact source.
N04 full-sweep380 remains blocked on throughput; no native pass inferred.
B06 checker383/H06 matrix384 pass host structural checks only.

**Supporting proposals:** N04 issuer385, partial TLS evaluation386, NAS seal387,
device lifecycle388 and local AI389 adopt no new authority or dependency.
Owner/security/numeric/runtime decisions remain open, score41→41/100.
Hardware, external human audit and merge readiness are not claimed.

**Next:** do not stop on old ledger PR333/336 ownership text: both are MERGED.
A read-only targeted source lookup is selecting the smallest independent
H04-T3/N02-T3 native follow-up without touching integration-owned369/370 source.
Claim its exact released write set before editing. Rust1.100 is installed;
no global default change. Do not repeat prior matrices or activate the held runner.

**Ownership:** all existing integration branches/PRs remain with Integration Manager;
ClaudeS09/UI and original dirty checkout preserved. Mandatory hooks/merge protections
retained; no CI polling, optional Copilot review or unattended execution.

## Retained checkpoint — unified governance implementation — 18 November 2026

## NEXT AGENT HANDOFF — L01-T1 delivery — 18 November 2026

**Source:** `b019a8d2b99dc4a7006a5db50cdb3efcd516cf71`, `codex/l01-local-ai-contract`.
**Delivered:** PROPOSED selected-text summarization/clarification trial preserves existing exact Qwen candidate pins; host-reference engine route,1024-token/128MiB-KV/2GiB-VM ceilings and LP04–07 native negative owners specified. Four local paths, VerifiedArtifact and unchanged pins checked; no model download or new runtime.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/L01-T1.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Design only. Task/quality/model provenance/engine port/budget and numeric profile require owner decision; pinned config lookup unavailable, no actual KV or quality/latency claim. Native inference/hardware/human review NOT RUN;41/100 unchanged.

## NEXT AGENT HANDOFF — P03-T1 delivery — 18 November 2026

**Source:** `590e1d4188688434cd4f9aa80bb67302b802f770`, `codex/p03-device-key-contract`.
**Delivered:** PROPOSED two verified enrollment routes using existing maintained TLS port candidate, device-scope revocation/rotation/recovery and explicit owner decisions, mapped to EO10/12 and LP19/20. Six source paths/three declarations and progress checks pass; no authority or crypto adoption.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/P03-T1.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Design only. Native TLS/provider, enrollment identity, rotation distribution, recovery authority and cold freshness remain decision/dependency boundaries. No new trust root/escrow/grant, native device lifecycle, hardware or human audit;41/100 unchanged.

## NEXT AGENT HANDOFF — P01-T1 delivery — 18 November 2026

**Source:** `91797da1ce5353465670402d273b4e4a88b660b6`, `codex/p01-seal-contract`.
**Delivered:** PROPOSED NAS consumer contract maps existing RecordContext and opaque NAS interfaces,128/168-byte record vs104-byte wire bound, administrator/key separation, uncertainty/revocation/recovery and owned negative acceptance table. Seven source paths/11 declarations and progress checks pass.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/P01-T1.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Design only; namespace-to-volume assignment, manifest publication and bounded transport format require owner/security decision. No consumer implementation/crypto or grant change, cold rollback/hardware/human audit acceptance.41/100 unchanged.

## NEXT AGENT HANDOFF — N03-T1 delivery — 18 November 2026

**Source:** `526aca548c0ee22025f80401d017f779c8d59179`, `codex/n03-provider-evaluation`.
**Delivered:** Bounded source/primary-source provider evaluation records fixed TLS profile, existing Rustls pins and random/time adapter limits. No provider selected; version-specific manifests/build scripts and maintenance evaluation incomplete after inaccessible primary endpoints. Local paths/symbol and progress checks pass.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/N03-T1.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Proposed design only; accepted native provider/RNG/platform, calendar/signing/bootstrap boundaries remain unresolved. No cryptographic dependency or trust root adopted; no native handshake/hardware/audit evidence. Task remains BLOCKED and41/100 unchanged.

## NEXT AGENT HANDOFF — N04-T2 delivery — 18 November 2026

**Source:** `8274efb32e885c9337a33eceb025c2ca5e806812`, `codex/n04-issuer-contract`.
**Delivered:** Compact PROPOSED issuer/helper attenuation/regrant/durable denial contract tied to existing opaque contexts, broker operations and source-bound native helper evidence. Four cited paths/six source symbols and progress check pass; no production interface or authority adopted.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/N04-T2.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Design only. Production issuer/storage ownership, durable acknowledgement and trusted cold freshness require explicit owner/security alignment before code. No native or hardware acceptance;41/100 unchanged. Existing fences and unattended hold retained.

## NEXT AGENT HANDOFF — H06-T1 delivery — 18 November 2026

**Source:** `ace4f5a15ff6b771e7d14d9c416076a1ab65816d`, `codex/h06-hardware-matrix`.
**Delivered:** Hardware matrix checker covers3 profiles/33 device rows, explicit driver absence and DMA posture, canonical existing references, target/device/source-bound H or native evidence for support, separate evidence for VT-d containment; xHCI stays pending. Four adversarial test groups, actual --check and compileall pass.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/H06-T1.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Inventory/reference validation only, not evidence authenticity/device acceptance. Physical target unselected; no row supported or VT-d contained. No hardware/native rerun for unchanged OS code; existing partial driver evidence preserved. Score41/100 unchanged.

## NEXT AGENT HANDOFF — B06-T1 delivery — 18 November 2026

**Source:** `f0b99f764c20f8c894259e78b63ceaa6e44da7b2`, `codex/b06-lp-matrix`.
**Delivered:** Working31-ID LP reference checker and residual list; strict IDs/statuses, contained canonical paths, SHA256 and archived source-bound QEMU record checks for native tier. Four grouped adversarial tests and actual --check pass; verified bytes parsed once. No historic evidence audit or acceptance promotion.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/B06-T1.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Structural mapping only, not evidence authenticity/privacy acceptance. All31 complete-scenario rows remain explicitly unmapped; existing partial evidence is not discarded. B02 partial native slice PR382 and N04 blocked prototype PR380 preserved. No OS code change/native rerun; score41/100 unchanged.

## NEXT AGENT HANDOFF — B02-T1 native refusal slice — 18 November 2026

**Source:** `c8ae69094abf91e96e52a18510a430fa9d7312d9`, `codex/b02-native-tamper`, fingerprint `b2ecf3c04ec5bfc3ba2ca09fd34b61e9706b363a4a9aaeb6c6f8fbf61c7f7fbc`.
**Delivered:** object8 AEAD byte corruption, document1 tag corruption, two64-byte
ciphertext-block swap and wrong-secret substitution produce exact kernel-checked
refusal, zero plaintext replies, disk writes/flushes and unchanged cold disk hashes.
Outer noncryptographic checksums repaired; no new rights/crypto/syscall.
**Checks:**55 host tests exit0 (`build/tokenguard/run-7y0184dg.log`); normal, recover
and four cold cases runner0/QEMU33. Deliberately wrong compiled case runner1 as
expected. [Exact commands/artifacts/limits](roadmap-pipeline/receipts/B02-T1.json).
Lead reviewed complete diff; corrected existing volume Client epoch0→1 before final
source-frozen suite; earlier failure retained separately. No repeated native run.
**Partial/blocked:** one168-byte record occupies one volume chunk, so the block
swap does not prove multiple-record chunk ordering. True multi-chunk and native
old-generation replay NOT RUN; cold antirollback unprotected. Secret substitution
is a fixture refusal, not physical erasure. Hardware/human audit NOT RUN.
**Ownership:** Integration Manager/Claude branches preserved; unsafe hold active.
Score41→41/100. B05 draft381 delivered; N04 draft380 blocked on throughput.
**Next:** B06-T1 checker is implemented in a separate worktree; publish and continue.

## Retained checkpoint — unified governance implementation — 18 November 2026

## NEXT AGENT HANDOFF — B05-T2 delivery — 18 November 2026

**Source:** `4517279e819314fc226ec8b34fec2e9d7a3a3890`, `codex/b05-exhaustive-revocation`.
**Delivered:** Exhaustive host test over7^5 words,19607 nonempty prefixes, three processes: creation, restricted delegation, queued transfer, receive, close, revoke and amplification attempts. Independent lifetime/right/generation model; explicit regrant after revoke stays valid. Targeted test/Clippy/fmt exit0; isolated revoke-marking mutant fails101 at stale handle assertion.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/B05-T2.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Bounded five-step host exploration only, not unbounded verification/native acceptance/external human audit. Production engine unchanged. N04-T1 draftPR380 remains BLOCKED on native throughput; optional unsupported IPC wait removed. Score41/100 unchanged.

## NEXT AGENT HANDOFF — B04-T2 delivery — 18 November 2026

**Source:** `2b47d4ffb72f885686790885aec97f7a28c3c05c`, `codex/b04-repro-check`.
**Delivered:** Repro checker runs two isolated default builds and verifies kernel/loader plus canonical ESP payload against manifests.8 unit tests pass. Real comparison exit1: kernel identical, loader/image_payload differ; tool reports red honestly.
**Checks:** executed targeted commands and raw exit codes are in the
[exact command/log receipt](roadmap-pipeline/receipts/B04-T2.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Same-host tooling only; actual build is NOT reproducible here and no B04 acceptance granted. ESP is a virtual-FAT payload directory, not a byte-identical disk image. No QEMU/hardware/independent environment run.

## NEXT AGENT HANDOFF — U05-T2 delivery — 18 November 2026

**Source:** `9bb822db5e2e80c62ca85d7e508567995fb813a8`, `codex/u05-search-index`.
**Delivered:** Standalone bounded domain/object/revision search index with UTF8 tokens, update/delete tombstones, atomic catalogue rebuild, current grant epochs and accidental-corruption checks.11 host tests pass; bounds precede untrusted text scanning.
**Checks:** targeted Rust tests, Clippy (-D warnings), formatting and freestanding
library build exit0; [exact commands/raw-log hashes](roadmap-pipeline/receipts/U05-T2.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Full U05-T2 remains BLOCKED on shared SDK membership owned by integration PR366. Host model only; trusted catalogue/service identity and grant authentication remain external, no native search/UI acceptance.

## NEXT AGENT HANDOFF — U05-T1 delivery — 18 November 2026

**Source:** `1c3696d22d87fed1ef9e554febc690d443dbb568`, `codex/u05-settings-core`.
**Delivered:** Standalone typed appearance/accessibility settings core, integrity-only A/B persistence, explicit recovery and persistent new-generation revert.14 host tests including every0..96 torn-write offset pass.
**Checks:** targeted Rust tests, Clippy (-D warnings), formatting and freestanding
library build exit0; [exact commands/raw-log hashes](roadmap-pipeline/receipts/U05-T1.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Full U05-T1 remains BLOCKED on shared SDK membership owned by integration PR366; no shared SDK files changed/matrix rerun. No native/UI/encryption/antirollback/hardware acceptance.

## NEXT AGENT HANDOFF — CodeQL pre-merge latency — 18 November 2026

**Claim/source:** Codex sole writer in `codex/codeql-pr-fast-suite`, based on main
`5a3295b6093549f4b5ff6164ab2773ac4c264996`. No open PR owns `codeql.yml`.
**Goal:** shorten the CodeQL critical path without changing the repository ruleset,
required status checks, language coverage, security-event permissions or execution hold.

**Measured baseline:** the active ruleset requires strict current-main
`host-quality`, `qemu-smoke` and `merge-hold`, plus CodeQL code-scanning results at
`high_or_higher`; coverage, Code Quality, CodeRabbit and other analysis jobs are not
required status checks. Three successful PR CodeQL runs completed in 7:45–8:18.
Their Rust jobs took 7:02–8:14 and dominated; one measured Rust analysis step took
6:34, while setup, checkout, toolchain and init together took 23 seconds.

**Change:** pull-request and merge-group runs keep all four languages and CodeQL's
default high-precision security queries. Pushes to main, weekly schedule and manual
runs keep `security-extended`, which includes the default suite plus additional
lower-precision/severity queries. The high-or-higher merge rule is unchanged.

**Checks:** all 27 workflow-contract tests pass, exit 0
(`build/tokenguard/run-sokqmluq.log`). `actionlint -shellcheck= -pyflakes=` is NOT RUN:
the executable is unavailable (exit 127, `run-npl6cyh_.log`). Hosted CodeQL/workflow
checks must validate syntax and measure the actual duration. No local CodeQL scan,
QEMU matrix, ruleset mutation or security-alert dismissal was performed.

**Trade-off/evidence limit:** additional extended queries no longer block the PR;
they run after merge on main and weekly. Default queries and the mandatory severity
threshold remain pre-merge. A speedup is expected only in query evaluation and is
not yet measured on this head. **Next:** publish one focused draft PR, compare its
four CodeQL job durations with the 7:45–8:18 baseline, and merge only after the
unchanged mandatory rules pass. Progress remains **41 → 41/100**.

## NEXT AGENT HANDOFF — P04-T2 delivery — 18 November 2026

**Source:** `a73e41a7db7b8aa90fa47a299886feb6d607fd0c`, `codex/p04-native-quota`.
**Delivered:** Native NAS Cancel14, full-quota rejection/reservation release/retry, full-quota adjustment and kernel-observed offline-guest revoke/evict delivered. Normal/recover QEMU33;0cold writes/flushes, exact2 tombstones/core11/volume21.78host tests and native gate exit0.
**Checks:** targeted Rust tests, Clippy (-D warnings), formatting and freestanding
library build exit0; [exact commands/raw-log hashes](roadmap-pipeline/receipts/P04-T2.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Local native QEMU/IPC only; no remote authenticated guest, product admin UI, hardware or full P04 acceptance. Existing token leak/replay checks retained; source fingerprint4af81525 matches the published code.

## NEXT AGENT HANDOFF — L01-T2 delivery — 18 November 2026

**Source:** `3a77b1d0d5c91f6844d9c7475f3e54a6f52dc6d1`, `codex/l01-model-format`.
**Delivered:** VerifiedArtifact safetensors header/table parser with bounded no-escape JSON profile, duplicate/dtype/overflow checks and exact nonoverlapping coverage;14 host regressions pass. One bounded security review found no blocker.
**Checks:** targeted Rust tests, Clippy (-D warnings), formatting and freestanding
library build exit0; [exact commands/raw-log hashes](roadmap-pipeline/receipts/L01-T2.json).
Lead source/diff review completed; no duplicate matrix. Progress **41 → 41/100**.
**Limits:** Host parser/build only; no real-model compatibility, inference, native/provenance acceptance. Existing pinned dependencies and soft SHA2 build profile reused.
**Ownership:** Integration Manager owns PR integration/merges/closure. Earlier
delivery branches and Claude S09/UI remain untouched. Unsafe unattended hold active.
**Next:** publish new draft, immediately claim the next independent READY functional
slice from this ledger; no waiting for integration. Prior delivery checkpoints retained.

## Retained checkpoint — unified governance implementation — 18 November 2026



















## Retained checkpoint — PR #350 conflict-only integration — 18 November 2026





## NEXT AGENT HANDOFF — issue #41 synthetic anchor contract — 18 November 2026

**Claim/source:** Codex sole writer in `codex/issue41-policy-anchor`, based on actual
main `5a3295b6093549f4b5ff6164ab2773ac4c264996`. No open PR owns the changed B03
policy paths. Claude-owned S09/UI worktrees and H/U/N/B/A/P/L/R branches are untouched.

**Goal:** implement the ADR-B03K3 TEST anchor encoding, complete transition identity
and fail-closed compare/readback oracle, then execute the oracle in both existing
native policy-probe consumers. **Invariant:** no production authority, persistent
backend, app capability, slot-format reinterpretation or rollback-resistance claim.
**Write set:** `crates/update-core` anchor/probe sources, their focused Rust/Python
tests, the approved B03 transition specification and this lead-owned checkpoint.

**Result:** the experimental feature now provides a canonical 120-byte anchor,
monotonic successor construction, full-operation SHA-256 identity, exact-predecessor
CAS decisions and independent predecessor/successor/conflict readback classification.
Eight new cases extend the existing loader/service probe from 26 to 34 cases.
Malformed, torn, stale, conflicting and floor-rollback states fail closed.

**Checks:** `cargo +1.90.0 test --locked -p update-core --features
experimental-policy-test,test-signing-anchors` passes 31 tests, exit 0
(`build/tokenguard/run-qr8h9g0u.log`). Matching Clippy `-D warnings` passes, exit 0
(`run-yqvwsz7e.log`). Policy-envelope Python oracle tests pass 8/8, exit 0
(`run-w08fizsg.log`). Formatting and `git diff --check` pass, exit 0. An initial
unit run exposed an invalid max-revision fixture (exit 101, `run-a3gj2nqm.log`);
the corrected focused test and full suite pass (`run-y4ga34bz.log`).

**Evidence limit/blocker:** local native QEMU was NOT RUN; hosted signed-update CI is
the next native gate. The pure oracle does not supply durable atomic storage,
rollback resistance, cut/replay evidence, production custody, B04 trust, physical
hardware or human review. Issue #41 therefore remains open. **Next:** publish one
focused draft PR and require exact-head hosted checks; then implement the bounded
TEST backend/staging adapter without widening production authority. Progress remains
**41 → 41/100** because no fixed criterion is fully accepted.

**Integration note (19 November 2026):** review repair aligned the kernel
policy-probe observer with the 34-case report (`kernel/src/m2/m3/update.rs`);
`python3 -B tools/test_policy_envelopes.py` passed locally with raw exit 33 and
`UPDATE:POLICY_PROBE:PASS`. This is source-bound host-QEMU evidence only.

## NEXT AGENT HANDOFF — unified governance implementation — 18 November 2026

**Claim:** GOV-1-6, sole writer Codex in `codex/unified-governance`, base
`5a3295b6093549f4b5ff6164ab2773ac4c264996`. The project owner authorizes immediate
governance without a zero-open-items or completed baseline-B prerequisite.

**Goal:** working shared instructions, role contracts, thin client adapters and
clean-session continuation using existing project state.
**Invariant:** preserve the independent kernel, Security Floor, unconditional
issue-pipeline execution hold, disabled manifest, merge protections and foreign WIP.
**Write set:** root `AGENTS.md`, `CLAUDE.md`, `CODEX-WORKFLOW.md`, shared roles/skills
under `.agents/`, existing `.codex/agents/` and `.github/agents/` adapters,
`.github/copilot-instructions.md`, Claude skill/role adapters, `docs/CODEX-START.md`,
`docs/CODEX-PARITY.md`, `docs/STATUS.md`, this checkpoint, `docs/DECISIONS.md`, progress
assessment/displays and targeted governance tests in `tools/tests/`. A protection
change, if required, is limited to `tools/agent_pipeline.py` and its targeted test.
**Acceptance:** targeted governance and protected-path tests, existing quarantine
and execution-hold regressions, tools suite, progress generation/check and diff
review. Full native matrices are not repeated for unchanged OS code.
**Evidence limit:** repository contracts and host regressions do not prove client
runtime parity, sandbox activation, Daybreak remediation, hardware or human audit.

**Reconciliation:** current main includes #359, #355, #361 and #350. Quarantine 5/5 and
execution-hold 3/3 pass, exit 0 (raw logs
`build/tokenguard/run-425ldpp4.log`, `run-yheavd50.log`). Manifest `enabled: false`.
No active `agents/independent.md` reference was found. Four real `os_*` roles exist.

**Preserved:** original dirty main checkout; former #355 checkout `sec355-local`
at `124a679c` with `tools/agent_gate.py`, `tools/tests/test_agent_pipeline.py` and
untracked offline-QEMU evidence; Claude UI/UX and suite worktrees; S09 worktree.
No WIP was discarded, staged or published from those checkouts. #357 remains
recovery-only WIP. Authenticated model clients, offline gate compatibility and
Daybreak finding acceptance remain open; they do not block this disjoint task.

**Delivered:** shared workflow and four canonical roles; thin Claude/Codex/Copilot
adapters; guarded shared policy paths; compact overview and recovery; risk-based
verification and explicit separation from client runtime parity. Root policy is
changed in a separate `docs(agents):` commit for owner review.

**Checks:** governance 4/4, quarantine 5/5 and hold 3/3 pass. Complete tools suite:
521 tests, 15 explicit skips, exit 0 (`build/tokenguard/run-wxpuqkrf.log`); this is host
regression evidence, including mocked harness tests, not a fresh QEMU run.
`python3 -B -m compileall -q tools`, exit 0 (`run-fwyt6wkl.log`);
`python3 -B tools/progress.py --write` / `--check`, both exit 0
(`run-6s7777_y.log`, `run-69_0ev73.log`). Whitespace check exits 0
(`run-uido1a9x.log`). Full raw logs remain under this worktree's `build/tokenguard/`.
One read-only `os_security_reviewer` found no P1/P2 issue; the sole P3 wording
correction now scopes the Copilot allowlist statement to that adapter. AI review
is not a human audit. Native matrices and client runtime-parity canaries: NOT RUN,
because OS code is unchanged and these are separate evidence levels.

**Blocker:** no local governance blocker. Hosted current-head checks are pending
publication; no merge acceptance is inferred. Existing Daybreak/model-client/offline
runtime gaps remain open, outside governance acceptance. Prefix-sibling overprotection
remains a nonblocking P3; no protection was relaxed for this task.
**Next:** publish the reconciled governance PR and require fresh exact-head hosted
checks before manual squash. Then continue the released roadmap PR queue without
changing the independently owned UI/UX or active S09 branches.
Progress **41 → 41/100**, no accepted criterion/weight change.

## Retained checkpoint — PR #350 conflict-only integration — 18 November 2026

PR #350 head `aaf01bae291faba593567845dc8da4fe606a7959` is reconciled
with actual main `2eac8ca39ce04753f4f6bef3b09ee9b3610c065f`.
Only checkpoint and assessment conflicts required resolution. Both histories remain
below; prior checkpoints retain their original evidence limits. The reviewed
CodeRabbit configuration is unchanged, and all non-checkpoint main changes merge
without manual edits. The issue-pipeline execution hold and disabled manifest remain
intact. No account, billing, criterion, permission or runtime change is introduced
by this reconciliation. Score remains 41/100. Required hosted checks on the new head
must pass before a manual squash merge; local build/QEMU suites are not repeated
for this conflict-only correction.

## Retained checkpoint — PR #361 integration and final-read barrier — 18 November 2026

**Claim/source:** Codex sole writer in `codex/block-order-integration`, PR #361 head
`fc35563668ae2ba3dc2fc90e6e30575c38b6f578`, merging main `6f29b672`.
Original syscall-order worktree and all foreign WIP remain untouched. Governance
is independently published as draft PR #362; its hosted checks remain pending.

**Goal:** repair the confirmed case-2 final-read/terminal-error scheduling race and
resolve the two status-only integration conflicts, preserving #355/#359 containment.
**Invariant:** successful final GET/LIST replies from both clients precede terminal
uncertainty injection; capability, pointer, ordering and device guards stay intact.
**Write set:** `kernel/src/m2/m3/m6c.rs`, `userspace/m6c_probe.rs`, this checkpoint,
progress assessment/displays and one new verification child for concise test results.
**Acceptance:** adversarial delayed-read negative control; targeted M6c build and
native `errors` plus `normal`; M6c host harness, formatting, progress/check and exact
head hosted checks. Reuse unchanged M6b and previous full-matrix evidence explicitly.
**Evidence limit:** native QEMU is not hardware, full certification, Daybreak closure
or client runtime parity. No broad repeated matrix or optional review quota request.

**Result:** the delayed-read negative control fails on the old ACK-only barrier
(guest 35, exit 1); fixed native errors and normal pass (guest 33, exit 0), with disk
oracles and stable source fingerprints. 49 host tests and formatting pass, exit 0.
[Compact source-bound receipt](verification/m6c-final-read-barrier-20261118/checks.json).
One focused read-only security review found no blocking defect; no tests were repeated
by that reviewer. The old M6b evidence is reused for unchanged sources. Full native
matrices, hardware and human audit are NOT RUN for this correction.

**Next:** publish the integrated head to existing PR #361 and require its current-head
mandatory checks/review. Then continue the Codex-owned H/U/N/B/A/P/L/R controller in
`codex/roadmap-codex`, following the owner's executor correction. #355 WIP and Claude
S09/UI work remain untouched. No auto-merge, protection bypass or finding closure.
Progress **41 → 41/100**; no criterion/weight changes.

## Retained checkpoint — Daybreak block-syscall ordering repair — 18 November 2026

**Source and ownership:** isolated branch `codex/security-block-syscall-order` now contains implementation/evidence commit `616737b8a85877cde79d9bdc43d808c628ee8325`, based on verified main `1c10cdb5b30df2f3d30bea74430383f59c398931`. The original dirty checkout, Claude UI/UX, S09, PR355 and the preserved broad `sec-m6-observer-local` WIP were not modified. This is the bounded repair for Daybreak finding `acf_4d7b2e454297c2c851a4b7cadcff2587`; the finding remains open pending an accepted exact-head scan and resulting-main verification.

**Security result:** M6b/M6c reject post-recovery READ and invalid WRITE/FLUSH ordering after complete ABI/capability validation but before policy or device publication. A second valid or malformed submit cannot change any already-live request; only a correctly bound mutating POLL may make its own request terminal. M6c terminal accounting is idempotent. Negative controls reproduced the pre-active timeout and both live-I/O failure classes before repair. Independent review found and drove closure of repeated-terminal, live-Busy, malformed-live and active-READ panic paths, then returned PASS on exact source fingerprint `5a6a5cca407e288973e302ae46840c7f851a57db70a848917f552c23821d4fbf`.

**Verification:** targeted M6b/M6c builds and `errors` QEMU runs pass (wrapper exit0, guest33); host harnesses pass38/38 and49/49; object-core passes22/22 and catalog-core45/45. Full native M6b passes32 groups and M6c35 groups, including cold recovery and final M1 guest33. Strict preflight, Rust formatting, evidence JSON and diff whitespace pass. Raw logs remain under ignored `build/tokenguard/`; the source-bound receipt is [daybreak-block-order-20261118](verification/daybreak-block-order-20261118/README.md). Physical hardware, formal proof, hosted CI and a fresh Daybreak scan are not claimed.

**Progress and next:** score remains41/100 because no fixed product criterion is newly accepted. Publish the branch as a draft PR, require fresh current-head `host-quality`, `qemu-smoke`, CodeQL and merge-hold, obtain exact-head Daybreak acceptance, and manually squash only when all actionable findings and reviews are resolved. Then verify resulting main and resume the unchanged PR355 isolation blockers and remaining security queue. Governance phases1–6 remain blocked by the strict stabilization gate.
## Retained checkpoint — PR #355 native test quality — 18 November 2026

**Source and change:** security-quality checkpoint
`a53c6eb9642a30b846cff194c30fad0d4eccbcc1` extends documented native-evidence
head `c17f5a526298c82ae58df151d51640a7db005a76`. The only source change
normalizes the native test's `unittest.mock` import. Two Code Quality reports about
catching `BaseException` were retained and dispositioned because interrupt and exit
paths must not bypass scratch cleanup or return uncertain state to the pool. The
execution hold remains active and the manifest remains disabled.

**Checks:** on the exact clean source, all 14 native tests and all 517 tools tests
pass; the latter retain fifteen explicit environment skips. Strict preflight, Python
syntax compilation and the whitespace check pass. The native receipt records
unchanged source and rootfs hashes, no cleanup error and no residual scope or cgroup.
[Source-bound receipt](verification/phase0-sec355-code-quality-20261118/README.md).

**Open boundary and resume:** the prior fixture-only 256/512 MiB and normal gate
6/8 GiB distinctions are unchanged. Authenticated model-client provisioning and the
complete selected-gate offline runtime require separate pinned trust boundaries;
neither is fabricated by this quality fix. Await the already-running hosted checks
for `c17f5a52`, then publish this checkpoint without cancelling that evidence and
require fresh current-head CI/CodeQL/Code Quality. Score 41/100 is unchanged. No
Daybreak, issue, baseline or governance acceptance is inferred.

## Retained checkpoint — PR #355 native resource boundary — 18 November 2026

**Source and change:** security checkpoint
`6dbe373a84929df6c781e5bf2355d61f7b1f39c9` extends capped-scratch source
`edd1a6a9af2d80a56848ec500bbf2b702799dced`. A source-bound disposable native
fixture now exercises the real Bubblewrap, user-scope cgroup v2 and dedicated-tmpfs
boundaries. It retains the outer network namespace, drops every capability before
the trusted controller, hides controller sockets and descriptors from the payload,
and verifies exact source, fixture and rootfs hashes before and after execution. The
execution hold and disabled manifest are unchanged.

**Checks:** the exact clean source passed the native canary and all 14 full native
tests. Real byte and inode exhaustion, separate parallel leases, sibling hiding,
device and shared-memory bounds, payload credential/socket absence, read-only gate
source, inner network separation, descendant termination and uncertain-cleanup
quarantine passed. No unit or cgroup remained. All 517 tools tests pass with fifteen
explicit skips; 28 document-session harness tests, strict preflight, Python syntax
compilation and the whitespace check also pass. Independent AI verification
reproduced the receipts and current empty-residue checks without rerunning the
privileged fixture; this is not a human audit.
[Source-bound receipt](verification/phase0-sec355-native-20261118/README.md).

**Measured limits and evidence boundary:** the fixture agent read back 256 MiB high,
512 MiB maximum, swap 0, OOM-group enabled, 128 tasks and 200% CPU. This is a native
isolation probe, not a normal model-agent workload profile. The normal development
gate read back 6 GiB high, 8 GiB maximum, swap 0, OOM-group enabled, 512 tasks and
400% CPU. Scratch roots were capped at 64 MiB and 4096 inodes. No actual OOM kill,
representative agent workload, full build or QEMU run was performed under 512 MiB.
Authenticated clients, complete selected-gate compatibility, hosted current-head
CI/CodeQL/Code Quality and Daybreak acceptance remain open. Keep the manifest
disabled. Score 41/100 is unchanged; no finding, issue, baseline or governance
acceptance is inferred.

## Retained checkpoint — PR #355 capped scratch transactions — 18 November 2026

**Source and change:** security checkpoint
`edd1a6a9af2d80a56848ec500bbf2b702799dced` extends engine-policy evidence head
`ce3d9407f4a80015b96cf4695a0087b0696eb5e3`. Each agent or gate transaction now
requires an exclusive lease on one verified dedicated tmpfs with exact byte and inode
caps. Source and export copies have preflight budgets; `build`, `target`, temporary
directories, homes and `/dev/shm` share the same hard cap. `/dev` and Bubblewrap's
separate `/dev/pts` mount are read-only. Cleanup uncertainty quarantines the lease and
preserves the primary pipe, timeout, overflow, nonzero or body failure. Stdout and
stderr share one cumulative raw-byte budget across engine failover or a complete gate
plan and are not duplicated in controller text logs. The execution hold and disabled
manifest are unchanged.

**Checks:** on the exact source commit, all 513 tools tests pass with eleven explicit
environment skips; 123 focused sandbox/pipeline/isolation tests pass with ten private
runtime skips. The applicable Python host-quality groups, 26 workflow-contract tests,
syntax compilation, strict preflight and whitespace checks pass. M6c, DocumentSession,
native quantum-job and SDK-app normal/denied gates pass in QEMU; native guest runs
return the expected raw exit 33. Independent AI security rereview found and verified
fixes for five initial lifecycle/output findings plus combined cleanup-failure evidence
and the non-recursive `/dev/pts` mount. This is not a human audit.
[Source-bound receipt](verification/phase0-sec355-scratch-contract-20261118/README.md).

**Measured limits and open boundary:** no active profile changed: the checked-in
manifest still has no sandbox values. The prior source-bound development reference
remains `MemoryHigh=6442450944`, `MemoryMax=8589934592`, swap 0, 512 tasks and 400%
CPU; deliberately small OOM probes remain negative tests, not workload defaults. A
private pinned Bubblewrap 0.13.1 fixture and real dedicated tmpfs roots were not
available, so PTY denial, ENOSPC/inode exhaustion, parallel sibling isolation and live
survivor quarantine remain unproven. Authenticated model-client provisioning, complete
selected-gate compatibility, hosted current-head CI/CodeQL and final Daybreak
acceptance also remain open. Keep the manifest disabled. Score 41/100 is unchanged;
no finding, issue, baseline or governance acceptance is inferred.

## Retained checkpoint — PR #355 owner-bound engine policy — 18 November 2026

**Source and change:** security checkpoint
`47835c4ebc5dad0576c0feaa3ec3654f3679f14d` extends published PR head
`79d8674324d14d0b7608fb15f19701f33ddc939c`. Manifest schema 2 now binds the
exact reviewed engine set and failover order. A CLI mismatch is rejected before
controller verification, Git, sandbox or model-client access, and each retry keeps
that order instead of rotating it. Standalone gates share the same fail-closed
engine-policy validation. The source execution hold remains unconditional and the
checked-in manifest remains disabled.

**Checks:** 67 focused pipeline/isolation/hold tests pass with one explicit private
runtime skip; all 493 tools tests pass with ten environment skips. All 26 workflow
contract tests, Python compilation, manifest parsing and whitespace checks pass.
Independent security review found one inconsistent standalone-gate validation path;
the shared validator and negative regression fixed it, and rereview reports no
actionable finding. An independent verifier then reproduced nine focused tests,
both log hashes, the clean parent chain and all five weakened-validator detections
on exact checkpoint head `b738669d550be4fab05cdbb733b30c7a037b01c6`.
This is AI review, not a human audit.
[Source-bound receipt](verification/phase0-sec355-engine-policy-20261118/README.md).

**Open boundary and resume:** the private authenticated model-client/runtime contract,
complete selected-gate adapter and aggregate scratch/staging/export filesystem cap
remain open. Local `actionlint` is unavailable and private sandbox integration was
not run; hosted checks are required on the eventual published exact head. Preserve
the current published-head native jobs until they finish, then publish this complete
checkpoint and require fresh CI/review. Score 41/100 is unchanged; no Daybreak
finding, issue, baseline or governance acceptance is inferred.

## Retained checkpoint — PR #355 bounded gate finalizer — 18 November 2026

**Source and change:** security checkpoint `364b94964cc7f3fbb8ff2377e87861e858ef03ad`
extends immutable-receipt evidence head `467e25b6394fcffc97d85a7be025bd5814b0806e`.
The gate controller now applies one total deadline, reserves and caps one finalizer,
and preserves separate primary/finalizer evidence. Normal failures, verified OOM
results, cleaned timeouts and bounded-output failures run the finalizer. Generic
sandbox guard, termination or cleanup failures abort without starting another
process. The execution hold and disabled manifest are unchanged.

**Checks:** 55 focused controller tests and all 488 tools tests pass with ten explicit
environment skips. Syntax compilation and diff checks pass. Independent security
review found and verified fixes for unreserved finalizers, overwritten raw evidence,
environment-validation bypass and unsafe finalization after cleanup failure; final
rereview reports no blocking finding. This is AI review, not a human audit.
[Source-bound receipt](verification/phase0-sec355-gate-finalizer-20261118/README.md).
Both prior-head native-window jobs completed successfully, so publication no longer
needs to preserve that old run.

**Open boundary and resume:** `ci.yml#qemu-smoke` remains explicitly blocked at its
first unmodelled action. The private rootfs, offline Cargo cache and tool receipts
were not transferred, so no runtime layout or partial gate claim was invented.
Aggregate scratch/staging/export limits and authenticated model-client provisioning
also remain open. Publish the complete checkpoint, require all hosted checks on the
new exact head, and continue independent feasible isolation work. Score 41/100 is
unchanged; no finding, issue, baseline or governance acceptance is inferred.

## Historical checkpoint — PR #355 immutable source receipt — 18 November 2026

**Source and change:** security checkpoint `b39948e4355b789faeffa9c92a92c1a443dd3480`
extends fail-closed gate evidence head `ef2db95f42f3883a3f85e5107971e2129291451f`.
The trusted controller now stages only a stable selection of regular source files,
checks both source and HEAD before and after staging, and creates a fixed read-only
receipt binding the tested commit to the v3 source hash. M6c and DocumentSession can
consume that receipt without Git metadata in the sandbox. Invalid paths, links,
write bits, duplicate/unknown keys, source drift and commit drift fail closed.

**Checks:** 116 combined pipeline/isolation/sandbox/hold/roadmap tests pass with ten
explicit environment skips; the complete tools suite passes 479 with the same skips.
The applicable 107 host harness tests, syntax compilation and strict preflight pass.
On exact commit `b39948e4`, M6c rebuilds and passes in QEMU with raw exit 33; the full
DocumentSession gate passes two real VM runs and all nine source-freeze checks.
Independent security review and verification report no blocking finding after fixes
for owner-writable receipts and a staging source race. This is AI review, not a human
audit. [Source-bound receipt](verification/phase0-sec355-source-receipt-20261118/README.md).

**Open boundary and resume:** the manifest and unconditional execution hold remain
disabled. The complete `qemu-smoke` adapter still requires pinned offline runtime and
cache inputs, one total job deadline and an `always()` evidence finalizer. Aggregate
scratch/staging/export limits and authenticated model-client provisioning also remain
open. Publish this checkpoint only after the two prior-head native-window jobs finish,
then require all hosted checks on the new exact head. Score 41/100 is unchanged; no
finding, issue, baseline or governance acceptance is inferred.

## Historical checkpoint — PR #355 fail-closed gate resolution — 18 November 2026

**Source and change:** security checkpoint `b35433d27e07de2e55e5703d3186a4ab5ba2b78a`
extends the published reconciliation head `a1e12249b09c5cab94ccf2a27747116cd15dbb76`.
The local gate resolver now rejects `uses`, conditional, setup and commandless steps
instead of silently omitting them. Both controllers convert that refusal into their
existing blocked-task records. The manifest and unconditional execution hold remain
unchanged and disabled; no generated source can reach a partial gate.

**Checks:** 114 combined pipeline, isolation, sandbox, quarantine, hold and roadmap
tests pass with ten explicit environment skips. The complete tools suite passes 477
tests with the same ten skips. Focused independent verification passes 26 agent
pipeline and 18 roadmap tests and confirms that both current `host-quality` and
`qemu-smoke` definitions block before returning a partial command list. Independent
security rereview reports no blocking finding. This is AI review, not a human audit.
[Source-bound receipt](verification/phase0-sec355-gate-failclosed-20261118/README.md).

**Open boundary and resume:** this checkpoint does not implement the selected-gate
adapter. Job-level timeout/finalizer semantics, authenticated model-client
provisioning and kernel-bounded aggregate scratch/staging/export remain open. Hosted
checks must be repeated on the published exact head. Continue with the complete
`qemu-smoke` adapter and scratch boundary; keep the pipeline disabled until every
isolation and transaction gate passes. Score 41/100 is unchanged. No issue, finding,
baseline or governance acceptance follows from this checkpoint.

## Historical checkpoint — PR #355 current-main reconciliation — 18 November 2026

**Source and preservation:** security merge `fa4895daf92eaf48bf7b9ecd07751d50f5537490`
(tree `d36212c7e3e98db85cd8d7760a40cab716817430`) combines prior PR #355
source `2cb7d9366425ee1c43ac5857be2101b43b4dcb67` with verified main
`1c10cdb5b30df2f3d30bea74430383f59c398931`, the squash of PR #359. The
unconditional execution hold remains before issue selection, all nine transaction
ingresses and CLI construction. The resource/OOM implementation is byte-identical to
the reviewed PR #355 source. The original dirty checkout, Claude UI/UX and S09 work
remain untouched.

**Checks:** 91 combined pipeline/isolation/sandbox tests pass with ten explicit
environment skips; the complete tools suite passes 474 tests with the same ten skips.
Strict preflight, normal build, M1, M6c, DocumentSession, native quantum-job and both
normal/denied SDK-app QEMU gates pass; real guests return the expected raw exit 33.
The disabled manifest rejects the local host-quality gate before any workload starts.
Two independent AI reviews found no actionable integration or boundary issue after
test-local harness repairs; this is not a human audit. [Source-bound receipt](verification/phase0-sec355-main-reconciliation-20261118/README.md).

**Measured limits:** the 64 MiB allocation profile remains an intentional negative
OOM control, never a normal workload preset. On the exact reconciled source, a clean
trusted reference scope read back `MemoryHigh=6442450944`,
`MemoryMax=8589934592`, swap 0, 512 tasks and 400% CPU. Rust tests, normal/M6c builds
and M1/M6c QEMU all passed with a 699,133,952-byte peak and zero high, max, OOM or
kill events. No global limit, OOM-killer setting or isolation boundary changed.

**Open boundary and resume:** the manifest remains disabled. Authenticated model-client
provisioning, kernel-bounded aggregate scratch/staging/export, the private opt-in
offline transaction fixture, complete selected gate compatibility, hosted exact-head
host-quality/CodeQL/review and final Daybreak acceptance remain open. Publish this
checkpoint to PR #355, require all current-head hosted gates, and continue those three
implementation boundaries before considering a merge. PR #356 remains draft for later
reconciliation. No governance, auto-merge, bypass, false finding closure or premature
issue closure is authorized. Score 41/100 is unchanged.

## Historical checkpoint — Local PR #355 bounded memory review — 18 November 2026

**Source and authority:** the project owner requested a bounded memory investigation inside the continuing PR #355 remediation, followed by automatic resumption of the approved queue. Existing PR #355 parent is `5b946202c9f7323044913a26d76c96e490f5e0e6`; reference workloads executed on containment source `9789ce565c247f70eab6d321f657dc05a64a8513`. The original shared merge, Claude UI/UX and broader S09 remain untouched.

**Measured result:** two 128 MiB / 160 MiB allocation probes are intentional OOM-negative enforcement. No active normal MemoryMax/default exists in PR #355;PR #357's 64 MiB is a mocked fixture. A corrected actual 8 GiB/ high 6 GiB/ swap 0/four-job reference bundle passes all five Rust/build/M1/M6c commands with 592.70 MiB aggregate peak and zero OOM events. Snap Cargo moved compiler descendants outside its selected scope; task-local pinned native Rustup proxies correct that measurement/launcher issue. No global limits, sandbox boundary or OOM-killer setting changed. [Source-bound receipt](verification/phase0-sec355-memory-20261118/README.md).

**Limits:** disk-backed reference sizing is not full bounded-tmpfs, staging/export, authenticated-client or complete-CI acceptance. The PR #355 manifest remains disabled; PR #357 remains recovery-only. Real kernel resource/scratch/descendant probes and bubblewrap 0.13.1 are available locally but do not finish the full isolation composition. All three Daybreak findings remain open.

**Resume:** continue from published PR #359 containment `9789ce56` pending final hosted native-window acceptance, PR #356 helper correction `eba1bfa7` has three reported CodeQL collector alerts under repair; new-head CI/review is required, and the independent public M6 observer fix. Repair reported failures first. Finite B retains its approved meaning; governance additionally requires strict genuine zero issues/PRs/actionable findings or an explicit project-owner exception. Score 41/100 remains unchanged. No vulnerable issue-pipeline execution, auto-merge, bypass, false closure or governance start.

## Retained checkpoint — Phase 0 execution isolation — 17 November 2026

**Source:** integrated main `366b82b353485207a9b0d6b1ae63dafbbe265bae` after the authorized PR333 squash; isolated branch `codex/phase0-pipeline-isolation`, security parent `aec1fb5f75e6165da82ba81f3f43d7a0d912ab1d`.
**Primary milestone:** 0D security remediation. Integration0B is waiting; baselineB and governance1–6 remain blocked. A private security report requires verification of the development execution boundary. Its sensitive evidence remains outside the public repository.
**Implementation checkpoint:** protected source-bound task authorization precedes L0. Agent edits are imported from disposable copies; gates use immutable source/evaluators and separate generated outputs. Authentication remains in the trusted publication controller. Missing isolation and unsupported hooks/helpers fail closed. The committed manifest remains disabled. This is not deployed-main protection, production readiness or finding resolution.
**Verified evidence:** 406 tools tests pass (exit 0), including real Linux namespace/descriptor/source-integrity controls and a deterministic offline transaction with real local Git and dry-run publication. A fresh QEMU execution of the cached integrated TEST-policy guest passes its existing 26-case oracle (raw exit 33); it is not a guest rebuild or hardware acceptance. [Bounded checkpoint](verification/phase0-pipeline-isolation-20261117/README.md). Earlier failed probes and initial blocking review remain privately preserved.
**Hosted follow-up:** the first current-head host-quality run failed in an object-only metadata fixture under runner Git content-filter settings. The scoped fix preserves executable/environment restrictions and explicitly denies implicit object fetching; 78 final targeted tests pass (exit0). Refreshed hosted CI remains pending.
**Remaining blockers:** independent review requires bounded worker resources and compatible complete client/gate transactions before merge or enablement. Network setup, Git-dependent workflow checks and explicit compilation-cache writes are not supported by this offline evaluation profile; none are skipped. Real model-client parity remains NOT RUN. Current-head CI, final source-bound security verification and supported Daybreak resolution remain pending. A usage metadata flag is not a proven scan-start rejection; the latest manual scan completed on unchanged main38.
**Ownership and evidence:** original user work, independent UI/S09 workstreams, existing PRs and compiler WIP remain preserved. No original worktree was reset or cleaned. Private managed artifacts retain exact source/commands/limits. Score41/100 is unchanged; no product criterion or security result is accepted by this checkpoint.
**Next:** preserve this draft checkpoint, resolve the independently identified blockers, then require current-head CI/security verification before manual squash and source-bound Daybreak closure. Prepare the authorized cloudhandoff after reconciling branches/WIP; ownership is not transferred until remote commits are verified. Do not use the affected issue pipeline for remediation. Resume the existing integration/modernization work only after the boundary is verified.

## Retained checkpoint — Local PR359 containment reconciliation — 18 November 2026

**Authority and ownership:** the project owner approved autonomous local execution and verified manual squash merges. Cloud handoff `88b801ab8cd47f4765ef7d925b161542dbbf684e` releases Codex work only. Local Codex exclusively owns this PR359 reconciliation in an isolated worktree; the original unfinished merge, Claude UI/UX and broader S09 remain untouched.

**Source and scope:** existing PR359 parent `b5f756a233bbfef0ecc143f41834899b399e3805`, reconciled with actual main `de9b99047138c4fd0015ffc3f874b273b3537484`. Latest main is retained, including PR339 accessibility source. The unconditional legacy-controller hold is retained and extended to direct issue selection. It has no runtime release override. This is containment only; complete PR355/357 isolation and all three Daybreak findings remain open.

**Checks:** the new direct-selection regression fails before the repair (exit1); all five quarantine tests pass after repair (exit0). All404 tools tests, strict preflight/build/M1 pass (wrapper exit0; real guest33, no timeout). Evidence correction `b526c039b527a51c3f833d78469f5aa4198ab27f` binds a repeated negative overlay to exact source/test/log hashes, while the original negative log remains historical evidence without a source binding. It narrows the independent review to executable containment source and records that the writable QEMU variable-store copy was not bound before launch. The raw native result remains byte-identical. Current-head hosted checks and resulting-main acceptance remain pending. Raw evidence is retained under `build/tokenguard/`; source-bound receipts are `docs/verification/phase0-sec359-local-20261118/` and `docs/verification/phase0-sec359-evidence-correction-20261118/`. Score remains41/100.

**Stabilization gate:** finite baseline B retains its previously approved meaning. The later governance transition additionally requires genuine zero open issues, zero open PRs and zero unresolved actionable security/quality findings, unless the project owner explicitly authorizes an exception. Missing external authority, licence, hardware or capability evidence remains an open blocker; independent feasible work continues. No false closure, auto-merge, bypass or vulnerable issue-pipeline execution is authorized.

**Next:** independently review and publish the evidence correction, then require a fresh exact-head hosted rollup. Manually squash only when every applicable check and actionable review is satisfied. Verify resulting main before continuing PR355/357 and the remaining security queue. Governance has not started.

## Retained checkpoint — Phase 0 PR339 safe checker and integration — 18 November 2026

**Actual main:** `67d5859d735836331b6fb971eae89162b7fa8465` after verified manual squash merges #345 and #346. Actual trees equal their independently reviewed candidates. Translation source PRs #347–#349/#351–#353 were closed only after actual-main inclusion proof; original refs remain preserved. Five issues and seven PRs remain open at this cutoff. Project5 synchronization uses the existing workflow.

**Candidate:** canonical Claude source `5e222780c916205bb9aa4e54ba9ccaa983ce61e7` is preserved. New successor structural checker source `a2792a2c1ee8e8eeb604549ac8a04272ed70168a`, receipt head3966b43f, binds the archived parser and all51 existing baseline identities, rejects external/absolute/traversal/symlink and truncated-path aliases, and leaves original research/matrix/archive bytes unchanged. Independent review reproduced and corrected an intermediate path-alias bypass, then rejected32 alternate unsafe paths;15 focused and399 complete tools tests passed at that source. [Successor evidence](verification/a11y-checker-20261118/README.md). Current combined-source checks, hosted CI and independent integration review remain required.

**Scope:** research remains a targeted intermediate checkpoint; systematic review, native accessibility conformance and human/user validation remain open. No baseline policy or product score changes. Score41/100; baseline B/governance1–6 are unestablished. Existing Claude WIP/runners are untouched.

**Other work:** S09 candidate41b894cd has verified15-stage native evidence and46 committed hashes; its fingerprint must be verified again after broad source changes. Rust354 latest-stable compiler migration retains source-bound intermediate proofs and needs final combined-source acceptance. Security355 remains blocked on resource/process/scratch and client/gate compatibility;357 is preserved, unaccepted and not merged. Three Daybreak findings remain open; scanner REST categories are NOT VERIFIED403. The issue pipeline remains disabled. Continue independent eligible work without bypassing gates.

## Retained handoff — Phase 0 integration after PR345 — 18 November 2026

**Integrated:** PR #345 was manually squash-merged as `55bc7b06d20a3bfdffdc2eb7d8fe42a39f6e59c5`; its actual main tree exactly equals independently reviewed candidate `f14f7c946e10120ad10a34885551f2656f84b059`. All candidate mandatory CI, CodeQL and merge-hold checks passed; main post-merge checks are tracked separately. [Merge receipt](verification/phase0-cloud-20261118/merges/345.json).

**Active:** existing PR #346 is reconciled against that main without changing its reviewed translation content or any runtime source. Original source PRs #347–#349 and #351–#353 remain open until integrated inclusion is proved. PR #350 is independently reviewed and needs current-main reconciliation. PR #340 has a fresh isolated native gate in progress; PR #354 compiler/runtime fixes have separate targeted/native verification.

**Security:** limited PR #355 corrections are independently reviewed at `5b946202c9f7323044913a26d76c96e490f5e0e6`, including fresh pre-L0 grant revocation and failed-candidate isolation. Full resource/scratch/process-lifecycle and selected client/gate compatibility remain blocking. Recovery #357 stays preserved and unaccepted; the issue pipeline remains disabled. Cloud lacks writable cgroup-v2/private systemd-user runtime requirements. No finding is closed. Scanner API categories remain NOT VERIFIED (HTTP403).

**Remaining:** all five issues remain open against their full definitions of done. Score41/100 is unchanged; baseline B and governance1–6 are not established. Root owns integration/state; the successor accessibility checker uses new files and preserves Claude's historical matrix/research. Continue only verified manual squash merges and exact-source evidence, without auto-merge or gate bypass.

## Retained handoff — Phase 0 PR346 cloud reconciliation — 18 November 2026

**Source:** existing PR #346 parent `04e29181ef7e755eea2db0054c463b9216184671`, reconciled with main `366b82b353485207a9b0d6b1ae63dafbbe265bae`. Scope: English documentation. The project owner explicitly resumed autonomous execution on 18 November 2026; current review, protection and gate requirements remain binding.

**Preservation:** current-main source, accepted decisions, historical evidence and independent workstream ownership are retained. Only overlapping checkpoint/assessment text requires conflict resolution. The prior branch checkpoint and assessment are retained as explicitly historical records in [the cloud receipt](verification/phase0-pr346-cloud-20261118/README.md). The two actionable translation review comments receive additive English explanations; the original ABI and installer sequence remain unchanged. No product acceptance criterion or security boundary changes. Score remains 41/100.

## Retained historical handoff — Phase 0 PR350 reconciliation — 18 November 2026

**Integrated main:** `55bc7b06d20a3bfdffdc2eb7d8fe42a39f6e59c5` after verified PR345 manual squash. Actual main tree equals reviewed candidate; post-merge host-quality and qemu-smoke pass. Existing Project5 synchronization run44209117311 completed successfully on that main; its raw-log endpoint returned403, so detailed field effects remain NOT VERIFIED.

**Candidate:** existing PR350 preserves the independently reviewed CodeRabbit free-tier configuration byte-for-byte; only checkpoint/main reconciliation changes. Original source f8/c4 review found no blocker, and strict preflight/build/QEMU raw33/progress/preservation checks passed. Fresh schema download remains NOT VERIFIED (proxy403); no paid features, account/billing change or automatic approval is enabled. Latest-main candidate CI and independent incremental review remain required.

**Other work:** PR346 reviewed translations are preserved on latest-main candidate59c07e88; PR340 candidate41b894cd has15 fresh native volume stages and source-bound capture; PR354 latest-stable compiler regressions are under repair with frozen-source gates. The new accessibility checker is independently reviewed before any Claude-branch publication; original historical evidence is immutable.

**Security and acceptance:** live Daybreak inventory has3 open findings (High/Medium/Low); none is resolved by ordinary CI. PR355 remains blocked on resource/process/scratch and selected client/gate compatibility, with its manifest disabled;357 recovery remains unaccepted. Scanner REST categories remain NOT VERIFIED403. All5 issues remain open against full acceptance. Score41/100 unchanged; baseline B and governance1–6 are unestablished. Continue safe independent work and verified manual squashes without auto-merge or bypass.

## Retained handoff — Phase 0 PR350 cloud reconciliation — 18 November 2026

**Source:** existing PR #350 parent `7b4b618e7ef0eee6b2a67ce693afcb9f2f20809c`, reconciled with main `366b82b353485207a9b0d6b1ae63dafbbe265bae`. Scope: CodeRabbit free-tier configuration. The project owner explicitly resumed autonomous execution on 18 November 2026; current review, protection and gate requirements remain binding.

**Preservation:** current-main source, accepted decisions, historical evidence and independent workstream ownership are retained. Only overlapping checkpoint/assessment text requires conflict resolution. The prior branch checkpoint and assessment are retained as explicitly historical records in [the cloud receipt](verification/phase0-pr350-cloud-20261118/README.md). The accepted free-tier configuration remains byte-identical to its reviewed parent. No product acceptance criterion or security boundary changes. Score remains 41/100.

**Validation:** source-preservation assertions, progress regeneration/check and whitespace verification are required on the reconciled tree; their actual results are recorded in the receipt. Current-head hosted checks and independent final review remain required before a manual squash merge. Full issue #274, production security acceptance, baseline B and governance phases 1–6 remain open.

## Retained source-bound main checkpoints

## Retained handoff — Autonomous Cloud resumption — 18 November 2026

**Authority and source:** the project owner explicitly resumed the paused execution goal in the current Cloud task, including verified manual squash merges throughout the authorized backlog. The historical pause in [the original handoff](verification/phase0-20261117/CLOUD-HANDOFF.md) is superseded by this resumption; its source and evidence remain unchanged. Main was re-queried at `366b82b353485207a9b0d6b1ae63dafbbe265bae`; PR #345 resumes from `e7752fe03ccde548762dca1c1dc0cc096470730d`.

**Active:** PR #355 has one exclusive security writer. Its manifest remains disabled. Recovery-only PR #357 remains unaccepted; resource accounting, selected model-client/gate compatibility and independent exact-candidate verification block integration. Independent English-documentation and Rust 1.100 migration writers use separate worktrees. Existing Claude UI/UX and S09 sources are preserved.

**Verified inventory:** five open issues (#41, #42, #43, #274, #283), fifteen open PRs (#339, #340, #345–#357). Main's mandatory `host-quality` and `qemu-smoke` checks pass. Code scanning, Dependabot and secret-scanning API requests returned HTTP 403: these categories are **NOT VERIFIED**. No finding or issue has been closed. Score remains **41/100**; baseline B and governance phases 1–6 remain unestablished.

**Concrete runtime blocker:** Cloud lacks a writable cgroup-v2 delegation and private systemd-user bus required by the resource-isolation recovery design. No unisolated execution is authorized as a substitute. Existing toolchains and QEMU are available through `/workspace/.nieuw-os-env/activate.sh`; that host path is operational context, not portable acceptance evidence.

**Next:** complete feasible corrections and exact-source tests, independently review eligible candidates, reconcile and manually squash only with passing required current-head gates and resolved reviews. Continue independent work when the security runtime is blocked. The authoritative integration ledger and next continuation are recorded in [the Cloud receipt](verification/phase0-cloud-20261118/README.md). No auto-merge, branch-protection bypass, paid service change or production signing is authorized.

## Historical handoff — Phase 0 security and cloud transfer — 18 November 2026

**Source:** verified integration main `38d4cc17687156379677993be9945447591bd4c1`; existing PR355 source `aec1fb5f75e6165da82ba81f3f43d7a0d912ab1d`. The owner authorizes completing, verifying, safely squash-merging and resolving the security fix; no additional routine permission is required. Mandatory checks, independent review and security conditions remain binding.
**Primary milestone:** 0D security remediation. 0A is complete, 0B waits on security, earlier 0C triage is historical, and B/governance1–6 remain unstarted. Score41/100 is unchanged. The latest finite baseline gate supersedes the old strict-zero prerequisite.
**Verified checkpoint:** 406 complete local tools tests at the initial source;78 final targeted regressions at the current security source. Fresh sandboxed QEMU replay passes the unchanged26-case TEST oracle, rawexit33, with unchanged inputs/store. This is not a guest rebuild, real model-client parity, hardware acceptance or security resolution. The first hosted metadata-fixture failure is preserved and repaired; current-head CI must be re-queried.
**Open blockers:** resource limits and complete selected client/gate compatibility remain independently blocking; production stays disabled. The Daybreak finding is open and the latest manual scan tested old main38. Advisory quota metadata was not a proven scan-start rejection. No merge/closure is inferred from partial success.
**Transfer:** [Cloud handoff](verification/phase0-20261117/CLOUD-HANDOFF.md) is released to the next Codex Cloud task after verification of prepared commit `c64d81d6bde1a0e649350325db15d87cde11e1cd` and the listed source refs. Local Codex writers have stopped. Rust WIP is safely published at PR354 `aa5015378e78783fe6486480be45fdfd44656cfc`; PR339 Codex preview is `bba804996b93d93e82b6fb323cdeea9779f6fe99`, with latest Claude files preserved. Existing PR346/350 canonical branches contain their completed preview integrations; no duplicate PRs.
**Preservation:** original shared checkout has an independent local main38 merge; original UI/UX/agent-test WIP and Claude S09/design ownership are untouched and not transferred. Private security evidence and local runtime/caches remain outside public Git. A clean worker completion is not project completion.
**Next:** the cloud task verifies this release and current refs, claims one workstream and continues PR355 blockers first, with no vulnerable pipeline execution, bypass, false closure or premature governance.

## Historical retained handoff — Phase 0 before the security/cloud checkpoint

**Verified main:** `38d4cc17687156379677993be9945447591bd4c1`, after manual squashes #343, #344 and #336. Main's tree exactly matches reviewed #336 head `fd7d9226`. All65 premerge checks completed:56 successful,8 intentional skips and1 neutral; applicable required/native/SMP/window/merge-hold checks passed. No bypass or auto-merge. Issue #41 remains open. The latest post-merge snapshot has16 of18 push workflows successful, with SMP and window-session still running. [Merge receipt](verification/phase0-20261117/pr336-merge-receipt.json).

**Primary milestone:** **0B, integration queue**. 0A is complete; 0C issue acceptance, 0D final integrated assessment, baseline B and governance1–6 are pending. [Latest owner refinement](verification/phase0-20261117/owner-objective-refinement.json) supersedes the historical strict-zero prerequisite: zero remains the continuing target, while B requires no unresolved integration/security blockers, passing applicable mandatory checks and individually evidenced residuals with owner, priority and next step. Long-term product issues, nonblocking quality and unrelated arrivals do not block governance solely by count. Current inventory:5 open issues (#41/#42/#43/#274/#283),12 open PRs (#333/#339/#340/#345–353).

**Current integration:** #333 head `db4581c1` is pushed against actual main after #336. Runtime inputs and source-v3 `3c15e812…` equal independently verified repair `de793ed7`; current main's corrected B03 proposals and single canonical ADR are preserved. The opt-in TEST ELF fits the unchanged2MiB cap and preserves every loaded byte. Native policy/affected/union gates passed on that identical source; current-head hosted checks are running. Earlier overflow and superseded byte-identity failure remain recorded. Issue #42/H02 remains open. [Reconciliation](verification/phase0-20261117/pr333-actual-main-reconciliation.json).

**Independently running/prepared subtasks:** #340 preview `f5a976f1` has11 fresh local host/native gate commands passing, but actual PR head remains `90816de3`; actual-main reconciliation and fresh hosted gates are still required. #346 consolidated English head `3fda27ac` independently preserves39 source/evidence files across23 documents; the four initially wrong manifest bindings were corrected without changing reviewed prose. The six source PRs remain open until merged inclusion is proved. #350 local preparation `7b4b618e`, #346 main38 reconciliation `04e29181` and #339 preservation review `dd6630ec` pass and are stored on separate preview branches, with actual PR heads unchanged. Current-head hosted acceptance still follows final main reconciliation. Broader UI/S09 ownership, original WIP/runners/claims and independent workstream handoffs below remain intact.

**Tracking and residuals:** Project5's existing workflow44158500273 succeeded on main:84 scanned,0 updates,0 missing. No manual project fields or permissions changed. Initial CodeQL/standard Code Quality/Dependabot/secret API counts were0; AI-quality analysis is disabled and delegated bypass count is NOT VERIFIED. These are not final-source scan acceptance. The five-issue/nine-residual/21historical-path consistency review passes on e5149801, without completing0C/B or granting publication clearance. A legitimate CodeRabbit Minor ADR-rationale follow-up remains OPEN/P3 with the Codex integrator for governance phase1, with source, disposition and concrete next step recorded. Graphify notes are pending candidates, not published decisions.

**Latest maintenance authority:** the project owner establishes latest-stable-by-default across all project components and clients. [Binding policy and execution scope](verification/phase0-20261117/owner-latest-stable-policy.json). A separate targeted upstream/source inventory is running; no bulk upgrade, changed toolchain pin or completed vulnerability fix is inferred. Urgent confirmed findings precedeB; larger noncritical upgrades receive owned follow-ups. The accepted decision/maintenance documentation and later inherited rootAGENTS rule must be made durable without disrupting this integration queue.

**Next executable action:** finish #333 exact-head CI and independent reconciliation review; manually squash only when all conditions pass, verify resulting main, then reconcile #340 to that actual source and continue #339/#350/#346/#345. Complete issue-by-issue dispositions and fresh integrated security/quality gates before freezing B. No false closures, suppressed findings, security weakening or progress inflation;41/100 remains unchanged. Raw logs and source-bound resume are in the established handoff archive.

## Retained handoff — Phase 0 PR333 actual-main reconciliation — 17 November 2026

**Source:** reviewed333 parent `de793ed7ec83e2c121bf3f02fd0873271f86fe58`, integrating actual main `38d4cc17687156379677993be9945447591bd4c1` after verified336 squash. The new main tree is exactly the tested336 tree; issue41 remains open.
**Preserved:** all333 runtime/security/TEST-linker-fix blobs and existing native source fingerprint; latest336 proposal clarifications and the single canonical unchanged ADR-B03K3 block at main's top. The squash topology would duplicate the same ADR at top and bottom; its exact main copy is retained once. Historical lead blocks and all independent handoffs remain below. [Reconciliation record](verification/phase0-pr333-main-20261117/integration.json).
**Checks:** all non-documentation blobs are identical to independently verifiedde793ed7. Existing source-bound native/host/complete raw evidence remains applicable to that exact runtime, without claiming a new execution. Fresh current-head hosted checks, independent bounded reconciliation review and final diff/merge-hold remain mandatory. Score41/100 unchanged; fullH02/hardware/human audit remains open.
**Next:** publish this actual-main checkpoint, verify new-head CI and preservation, then manual squash only when all conditions pass. Continue340 after actual new main; no auto-merge, source/evidence loss or bypass. The remaining Minor ADR rationale/template item is explicitly open as a nonblockingP3 follow-up. Latest owner refinement gates baselineB on integration/security blockers and mandatory checks, with individually triaged residuals; governance1–6 has not started. Original UI/S09 WIP, runners and ownership remain intact.

## Retained source-bound checkpoints and workstream handoffs

Earlier observations retain their exact source/version; only current Phase0 merge authority supersedes their historical approval wording.

### Historical lead checkpoint — Phase 0 PR333 queued integration — 17 November 2026

**Source:** original333 parent `b0aac21645d1f9b178dcc076360a4c016ffda8fd`, integrating queued locally verified336 `c26b0903627fea59f5d286f8eff4c4887b017b9a`. That predecessor is NOT merged main; verified main remains `e7169e43bf772307acf328590b4300fa52a4ad73`. Approved merge order remains336→333.
**Preserved:** both source/evidence streams, strict DMA/IOMMU fail-closed ownership/pinning, native USB/HID input boundaries, immutable TEST policy guards, fixed criteria/status/weights and independent workstream handoffs. Only the historical checkpoint overlap required manual resolution; both full blocks are retained below. [Integration receipt](verification/phase0-pr333-20261117/integration.json). The existing bounded H02 evidence reference is preserved without accepting H02.
**Checks:** original089eb2e9 affected xHCI/HID gates and all18 update stages pass; union policy probe FAILS(exit1): kernel2,100,296 bytes exceeds the unchanged2,097,152-byte slot cap by3,144 bytes. Exact TEST signing diagnostic and raw failure are preserved. A separate unsigned stripping experiment retains entry/allPT_LOAD metadata and bytes and reduces the file to2,073,616 bytes; this is feasibility only. The first Cargo-profile candidate passes native/affected/union gates but reorders functions, so it is not described as byte-identical. A linker-only diagnostic preserves entry and every loaded byte while fitting2,073,616 bytes. This checkpoint uses that linker option only for the probe kernel; fresh canonical native/hosted and independent repair checks remain PENDING. Score remains41/100, issue42 open.
**Next:** publish this source checkpoint and run native-xhci/HID local gate subsets plus relevant union regressions. Before any manual squash, integrate the actual new main after336 and reverify exact head/base, all required/applicable checks, review threads and merge-hold. No auto-merge, protection bypass, real hardware or production custody. Baseline B/final integrated assessment and governance phases1–6 remain outstanding; broader Orbitaal/S09 ownership and original WIP/runners are untouched.

## Retained prior checkpoints and workstream records

These preserve their original source-bound observations; current owner authority and the handoff above govern this queued integration.

### Historical handoff — Phase 0 PR336 integration — 17 November 2026

**Source:** PR336 parent `6b2f3d2698cd525904ec69f35ab3081d5cad18d9`, integrating verified main `e7169e43bf772307acf328590b4300fa52a4ad73` after PR343 and PR344 squash merges. The merge is conflict-free; no manual runtime-source edits are made.
**Preserved:** the opt-in immutable public TEST policy experiment, both signature checks, existing 18-stage update gate, audited r-efi7.2.0, artifact-action contract, all historical evidence and independent workstream handoffs. [Integration record](verification/phase0-pr336-20261117/integration.json).
**Checks:** parent host/model/native results remain source-bound. Fresh integrated gates, independent reconciliation review and current-head hosted checks are pending. Main's two component jobs did not start because GitHub reported an account billing lock; they are NOT RUN, not passing. Progress remains 41/100; issue #41 remains open for persistent policy, production custody and its complete acceptance criteria.
### Historical lead checkpoint — Phase 0 PR336 integration — 17 November 2026

**Source:** PR336 parent `6b2f3d2698cd525904ec69f35ab3081d5cad18d9`, integrating verified main `e7169e43bf772307acf328590b4300fa52a4ad73` after PR343 and PR344 squash merges. The merge is conflict-free; no manual runtime-source edits are made.
**Preserved:** the opt-in immutable public TEST policy experiment, both signature checks, existing 18-stage update gate, audited r-efi7.2.0, artifact-action contract, all historical evidence and independent workstream handoffs. [Integration record](verification/phase0-pr336-20261117/integration.json).
**Checks:** all fresh integrated c26b0903 host/model/native gates pass; independent source/artifact verification passes. Current-head CodeRabbit summary exposed two proposal ambiguities despite zero inline threads. This editorial checkpoint aligns them with acceptedADR-B03K3, moves its complete unchanged block to the top and preserves its established identifier/date. [Dispositions](verification/phase0-pr336-20261117/coderabbit-dispositions.json). Runtime, fixtures and tests are unchanged; independent editorial review and new-head hosted checks remain required. Score41/100; full issue41 remains open.
**Next:** publish this checkpoint, run the affected integrated gates and obtain actual current-head CI. Resolve the external CI blocker without changing billing, tests or protection. Squash only after all applicable gates/reviews/merge-hold pass under the explicit Phase 0 owner authority; no auto-merge. Baseline B and the integrated assessment remain outstanding; governance phases 1–6 have not started. Orbitaal/S09 ownership remains intact.

## Retained prior checkpoints

The following observations remain historical; their pending-check and separate-approval wording does not override the current handoff or explicit Phase 0 owner authority.

### Historical PR344 integration — 17 November 2026

**Source:** r-efi branch parent `57a9e5f3a1abe6c6f2364d340d765fcaa198aa35`, integrating verified main `95d59ad52761c1f8f0201d934556902b90ce63cb` after squash merge of PR343. Its source tree is identical to the reviewed/tested PR343 tree.
**Preserved:** audited r-efi 7.2.0 source/lock/notice records, the artifact-action contract and all main content; both preceding checkpoints and every independent workstream handoff are retained below. Only the two expected status/assessment conflicts required manual resolution. [Integration record](verification/phase0-pr344-20261117/integration.json).
**Checks:** provenance and the ten loader/M1 groups plus 18 native update stages passed on parent57a9e5f. Fresh integrated host/native gates, independent reconciliation review and current-head hosted CI are pending; pending is not passed. Progress remains 41/100 with unchanged criteria/weights.
**Next:** push this source checkpoint, run the affected gates, verify all current-head checks/reviews and merge-hold, then squash only when eligible under the updated project-owner Phase 0 authority. No auto-merge or bypass. Orbitaal/S09 ownership remains intact; baseline B and the final integrated assessment remain outstanding, and governance phases 1–6 have not started.

## Historical Phase 0 pre-integration checkpoints

The following statements preserve their original observation. The current handoff above and updated owner Phase 0 authority supersede their pending-check and separate-approval instructions.

### Historical PR344 — 17 November 2026

**Source:** parent `1cfaad3d8259147f05c6a7233ef932c6c2670a72`; existing PR #344 branch.
**Changed:** current r-efi inventory reconciled with the 7.2.0 package; historical 7.1.0 claims and notice bytes preserved. [Receipt](verification/phase0-pr344-20261117/README.md).
**Checks:** package/lock/VCS/notice verification, strict preflight, locked loader features and ten native loader/M1 acceptance groups pass (exit 0). Initial snap-launcher preflight failure retained. Native update and current-head hosted checks pending. Progress 41/100 unchanged; no merge.
**Next:** run existing native update gate, verify hosted current-head CI and resolve the proven inventory review finding. Request separate owner merge approval after preceding eligible integration. Independent PR343 hosted checks continue. Orbitaal/S09 ownership preserved; baseline B not established and governance phases 1–6 not started.

### Historical PR343 — 17 November 2026

**Source:** parent `1c6842c4c73f42691fa553e76944bc9ebd795186`; existing PR #343 branch.
**Changed:** bounded artifact-action contract and meaningful negative host oracle; existing native/evidence guards preserved. [Receipt](verification/phase0-pr343-20261117/README.md).
**Checks:** 7 SMP CI tests, 26 workflow tests, 8 evidence-verifier tests and pinned actionlint pass (exit 0). Initial tools-suite failure from snap launchers retained; installed-rustup rerun running. Hosted action/current-head CI pending. Progress 41/100 unchanged; no merge.
**Next:** verify hosted roundtrip and required jobs, record exact head/merge SHA and request specific owner merge approval. Independent #344 dependency record work can proceed. Orbitaal/S09 ownership remains unchanged. Baseline B not established; governance phases 1–6 not started.

### Historical source checkpoint — Phase 0 English publication integration — 17 November 2026

**Source:** existing346 parent `bc2db3975a773af95acd113e2f59af4cc95300e1`, preserving the reviewed source heads of347–349/351–353. This branch still needs reconciliation with the main resulting from the existing code integration queue.
**Changed:** the independently reviewed English translations/evidence are consolidated into one issue274 draft, plus four small independently reviewed explanatory comments/glosses. [Source/hash manifest](verification/phase0-english-integration-20261117/manifest.json). Source/evidence hashes and independent workstream handoffs remain preserved. No runtime, policy, security boundary or licensing change.
**Checks:** independent integration review found four gloss rows bound to their pre-edit parent instead of the first Git commit. Only that metadata is corrected; all39 source/evidence hashes now resolve to the recorded Git blobs. Scoped semantic checks pass; independent recheck and actual current-head hosted checks remain pending. Score remains41/100; full issue274 is open until actual coverage/publication acceptance. The six source PRs stay open until merge and exact-main preservation proof.
**Next:** publish/update346, complete its bounded integration review, then reconcile against verified main after the earlier code PRs. Perform manual squash only after all applicable gates/reviews/merge-hold pass. No auto-merge or count-driven closure. BaselineB requires no unresolved integration/security blockers, passing mandatory checks and individually triaged residuals under the latest owner refinement; governance1–6 have not started. Original UI/S09 WIP, runners and ownership remain intact.

## Retained historical checkpoints and workstream records

### Historical source checkpoint — Phase 0 English technical guides — 17 November 2026

**Source:** guide comparison parent `cece3041187e1b7d08ec7708c36b84c728d6e2d2`, integrating verified main `95d59ad52761c1f8f0201d934556902b90ce63cb` after PR343. Draft PR346 includes the CI guide, native material-library guide, IPC-wait probe README and native IPC-wait contract.
**Verified:** independent AI semantic comparisons and exact code/identifier/numeric/anchor preservation pass on all four guide hashes. The CI guide's earlier receipt remains intact. [Native guide receipt](verification/phase0-english-guides-20261117/README.md). Both parent handoffs and independent workstream history are retained below.
**Gates and limits:** current integrated workflow checks (26 tests), progress write/check and whitespace checks pass (exit 0); current-head hosted checks remain pending. Native tests are NOT RUN for this documentation-only change. Progress remains 41/100; no new implementation or acceptance is claimed. Full issue #274, final integrated assessment and baseline B remain unfinished.
**Resume:** run/record the local checks, publish this integrated draft and verify its required current-head CI. Eligible Phase 0 squash merges are explicitly authorized after all gates; no auto-merge/bypass. Preserve Orbitaal/S09 WIP, runners, claims and ownership. Governance phases 1–6 have not started.

## Historical pre-integration checkpoints

These records retain their original observations; the current handoff and updated owner Phase 0 authority supersede their pending-check and separate-approval instructions.

### Historical CI guide task — 17 November 2026

**Source:** main `b718f6bafdfc4927d3b7acfe786e67dcb8f88eec`; branch `codex/phase0-ci-guide-english`. The separate integration oversight checkpoint is draft PR #345.
**Completed:** `docs/CI.md` translated without changing technical requirements, commands or historical evidence. Independent AI semantic review and preservation checks pass; all 26 workflow contract tests pass (exit 0). [Source-bound receipt](verification/phase0-ci-guide-20261117/README.md).
**Progress and limits:** 41/100 remains 41/100. Issue #274 stays open; full translation and live Wiki consistency are unfinished. Native tests NOT RUN for this documentation-only change. Current-head hosted checks must be checked separately. Baseline B is NOT ESTABLISHED; governance phases 1–6 have NOT STARTED.
**Authority and resume:** no merge or auto-merge approval is granted by this task. Verify the remote source and required checks, then return to the Phase 0 integration queue. Preserve every existing stream's handoff, WIP, claims and ownership; the retained Orbitaal record below remains independently authoritative for its stream.

## Retained workstream handoff — Design pipeline (Orbitaal UI/UX), draft PR #332 — 14 November 2026

## Retained workstream handoff — Design pipeline (Orbitaal UI/UX), continuation branch `claude/baryon-os-design-pipeline-20261115` (PR #339) — 15 November 2026

**Phase 0 scope correction (17 November 2026):** published source `ca3534f32b8bd80373143542e14b8d3afe0ea298` provides a targeted, abstract-level research checkpoint. The project owner's systematic-review requirement remains open. The historical independent AI verdict is retained in the [verification record](verification/a11y-research-20261115/README.md); it does not establish completion of that requirement. Design WIP, runners and workstream ownership are unchanged.

**Source:** branch `claude/baryon-os-ui-ux-design-152adb` at `ea4e033d`
(S0 `b305fa7c`, S1 `8e4abd8d`, v2 board `ea4e033d`) after merge `89e8b1c9` of
main `ce47359f` (#334); assessment in the following commit; draft PR #332
succeeds the merged #322 (no auto-merge, never merge without the project
owner). Main's checkpoints below are unchanged apart from the demoted heading
of main's handoff.

**Scope:** two work areas under one lead, one plan and this one handoff: the
UI/UX continuation and the project owner's addendum of 14 November 2026 on a
professional productivity and creative ecosystem. Suite format names and
architectures are evidence-backed proposals until an ADR adopts them; suite
milestones never enter `docs/progress.json`; every BaryonOS capability is
"proposed" unless stored evidence shows more.

| ID | Deliverable | Target | Status |
|---|---|---|---|
| UX-v2 | Orbitaal v2 board, CONCEPTS.md v2 section | `ui/design/concepts/orbitaal-v2/` Accepted (`ea4e033d`): independent rendered AI recheck, 21/21 planner items resolved, 0 blockers or majors, 6 minors open ([record](verification/orbitaal-v2-20261114/README.md)) |
| UX-D | Design system ds-1.0 (tokens, icons, components, gallery) | `docs/design/DESIGN-SYSTEM.md`, `ui/design/system/` | Intermediate, **not Accepted**: base `46957bac` ([record](verification/ds-1.0-base-20261114/README.md)); correction UX-D-C1 (owner permission model) committed after run `wf_72e6bcf3-50d` ended `blocked_after_2_repairs` with 0 blockers, 1 major (design quality, AI opinion: generic empty, loading and error states) and 7 minors; owner conformance met, contract test 48 assertions passed ([record](verification/ds-1.0-c1-20261115/README.md)). The major is a must-fix of UX-A11Y-DS. The owner decision of 15 Nov replaced the permission model, so prompt conformance moves to UX-C; UX-D closes when the UX-A11Y-DS verifier passes, including the carried major |
| UX-A11Y-R | Systematic accessibility literature review and checkable accessibility matrix (owner decision, 15 Nov) | `docs/design/accessibility/`, `docs/verification/a11y-research-20261115/` | Intermediate checkpoint (`8cca1167`); the systematic-review requirement remains open. Research document and matrix (92 rows, 110 sources; 51 baseline, 41 setting, 11 safety rows all baseline; grades strong 2, moderate 1, limited 51, insufficient 37, contradicted 1). Run 1 `wf_4f6a5638-e4a` ended `blocked_after_2_repairs`; run 2 `wf_baf4e604-27b` repaired the files in place and its independent AI verifier accepted them after one repair: 0 blockers, 0 majors, 10 minors open (row 26 reveal needs an owner decision before it may be offered). Literature, standards and AI review only; no user test or human audit ([record](verification/a11y-research-20261115/README.md)) |
| UX-A11Y-DS | Two-tier accessibility system in ds-1.x: baseline in every regular theme, combinable setting axes as variants of the same identity, coherence across themes and combinations, automatic and manual checks; carries the UX-D design-quality major | `ui/design/system/`, `docs/design/DESIGN-SYSTEM.md` | **Not accepted.** Run 1 (`wf_f9909b01-8a7`, 15 Nov 14:45–20:31 CET) built ds-1.1 (two tiers, nine setting axes, place-aware empty, loading and error states, an accessibility settings group, `check.mjs`) and ended `blocked_after_2_repairs`: the independent verifier rounds found 5, 2 and 0 blockers and 6, 4 and 1 majors. The remaining major is a combination defect (`.ds-tabs` widens the page with wider text spacing at 200 %), with 9 minors; the final round judged the carried C1 design-quality major resolved (AI opinion). The deliverables are committed to PR #360 for review only (`626d5cdf`); committing does not accept them (run-1 snapshot and hashes in the ignored checkpoint). Run 2 (`wf_dd7b8287-0d8`, 18 Nov 11:33–15:30 CET, workers-frozen) repaired in place after a systematic overflow sweep. It ended `blocked_after_2_repairs` (verifier rounds 0/2, 0/1, 2/1 blockers/majors): a ds-1.0 delete-dialog flash loop on a held Enter key (B8), a gallery caption at 3.47:1, and an undimmed modal backdrop. All three are fixable in the authorised files. `tokens.css` and `check.mjs` are unchanged. This is now an owner blocker. Carries UX-A11Y-R minor 1; minor 6 (five-second clause) is superseded by the owner correction of 15 Nov and moves to UX-A11Y-A1 |
| UX-A11Y-A1 | Amendment of the UX-A11Y-R research checkpoint, matrix and design criteria for the owner decisions of 15 Nov on flashing media and photosensitivity: system interface, unsolicited content, and deliberately started games and media as three contexts with their own rules | `docs/design/accessibility/`, `docs/design/DESIGN-SYSTEM.md` | Accepted (19 Nov, AI verification only): run `wf_eaf3a45e-416` ended `blocked_after_2_repairs` on one owner question; the owner chose decision B on 19 Nov (protection follows the unsolicited placement; a direct open, enlarge or forward never lifts it; no per-user hazard record; warnings are no guarantee; reduced motion and flash attenuation stay separate). Repair run `wf_bc36fa86-cf9` was accepted by an independent verifier after one repair: 0 blockers, 0 majors, 5 minors open, 17 citations re-resolved with 0 mismatches. Matrix now 96 rows, 121 sources, 53 baseline; successor baseline contract and pin ([record](verification/a11y-checker-20261119/README.md)); matrix gate and 15 unit tests exit 0. No user test or human audit |
| UX-C | Informed-consent experience for permission requests (owner ambition, 14 Nov; simplified permission model of 15 Nov: "Toestaan" / "Weigeren" plus an optional remember control, to be researched and verified before adoption; ADR before native persistent grants and remembered denials) | research and concepts in ignored `build/design-evidence/uxc/`, then `ui/design/system/`, `docs/design/DESIGN-SYSTEM.md` | Accepted (19 Nov, AI verification only; [record](verification/uxc-run2-20261119/README.md)): run 2 `wf_ff2800a7-fd9` ended `blocked_after_2_repairs` on one OQ-1 blocker; targeted repair run 2r `wf_043dc049-a87` fixed it (29/29 contract tests, mutation probes killed) and left two documentation and label majors (U7, U9); owner decision A (19 Nov) authorised a lead correction, which a fresh verifier `wf_70100a30-fbb` accepted with no regressions and no WCAG failure among the three reviewed minors. Prototype behaviour only; native remembered decisions need the Proposed ADR `ADR-PERMISSION-PERSISTENCE-20261119` accepted first |
| UX-E | Connected prototype journey (simulation) | `ui/design/prototype/` | In progress: slice A (stations 1–4: sign-in, desktop and Orbit, windows, search) accepted 23 Nov on AI verification only, run `wf_0760de51-dca` after two repairs, 7 minors open ([record](verification/uxe-sliceA-20261123/README.md)). Slice B (files, versions, consent in context) needs owner confirmation of the file-open rule before acceptance; slice C needs suite task S7 |
| UX-F | Visual verification, at most two polish passes | `docs/verification/` | Open |
| UX-G | Native vertical slice, QEMU screenshots | `ui/native`, `ui/graphics` | Plan done; G0 measured; G1 (licence and packaging) next |
| S0 | Suite requirements that shape ds-1.0 (colour scope, density, neutral surfaces, region names) | `docs/design/suite/WORKSPACE-REQUIREMENTS.md` Accepted (`b305fa7c`): D9 single-pointer selection routes added; independent AI recheck, 0 blockers or majors, 6 minors open ([record](verification/suite-s0-workspace-20261114/README.md)) |
| S1 | Professional application capability matrix | `docs/design/suite/CAPABILITY-MATRIX.md` Accepted (`8e4abd8d`): 216 rows, 14 prototyped (host), 202 proposed, 0 native; independent AI verification, 0 blockers or majors, 5 minors open ([record](verification/suite-s1-capability-matrix-20261114/README.md)) |
| S2 | Consumer-to-professional UX maturity model | `docs/design/suite/MATURITY-MODEL.md` | Accepted (`4c6e1a22`): independent AI verification, 4 minors open ([record](verification/suite-s2-maturity-model-20261118/README.md)) |
| S3 | Named file-format family, at least three naming systems, registry-checked extensions | `docs/design/suite/FILE-FORMATS.md` | Open |
| S4 | Common native document/object architecture over the existing storage contracts | `docs/design/suite/OBJECT-ARCHITECTURE.md` | Open |
| S5 | Interoperability and migration, feature-level compatibility matrix | `docs/design/suite/INTEROPERABILITY.md` | Open |
| S6 | First-party application concepts for every discipline | `docs/design/suite/APPLICATIONS.md` | Open |
| S7 | Representative high-fidelity professional designs (document, grid, layered canvas, timeline) | `ui/design/suite/` | Open |
| S8 | Cross-application Materiaal workflows | `docs/design/suite/WORKFLOWS.md` | Open |
| S9 | Technical feasibility assessment | `docs/design/suite/FEASIBILITY.md` | Open |
| S10 | Phased plan with testable milestones; benchmark scenarios labelled proposed, prototyped or passed | `docs/design/suite/IMPLEMENTATION-PLAN.md`, `BENCHMARKS.md` | Open |

**Done (in Git):** the verified typography residuals (`af3d8950`) and the
lead's reversible selection of Inter 4.001 for `type-1.0` under the project
owner's delegation (`524df7b0`). The recorded tie (Atkinson Hyperlegible Next
73.00, Inter 72.45 of 100) is preserved; reverting `524df7b0` alone reopens
the choice. The cargo feature `inter-atlas` stays off by default, so the
default native build still draws Open Sans ([TYPOGRAPHY.md](design/TYPOGRAPHY.md)
section 7, [atlas record](verification/native-inter-atlas-20261114/README.md)).

**Evidence:** `python3 -I ui/design/typography/finalist_checks.py` reproduces
the stored output byte for byte; an independent AI verifier checked 13 claims
(12 supported, 1 corrected). The merge result differs from main by exactly
`git diff 41b94b47 524df7b0`. No native build or QEMU run in this step.

**Order:** UX-v2 → S0 → UX-D (base, then correction C1) → UX-A11Y-R → UX-A11Y-DS → UX-A11Y-A1 → UX-C → UX-E with S7 and S8 → UX-F → UX-G, with
S1–S6 and S9–S10 running in free agent slots alongside UX-E to UX-G. The
native slice follows `docs/design/NATIVE-FEASIBILITY.md` section 4, plus the
`ui/native` Inter licence and package entries and the high-contrast
fingerprint review.

**Execution (from 14 November, 17:12 CET):** the project owner's
clean-session instruction replaces the long-running coordinator chat. A
serial workflow runner (`build/design-pipeline-checkpoint/runs-20261114/design-runner-wf_4c415199-617.js`,
lock `RUNNER.lock`) gives every task a fresh writer and a fresh independent
checker that never sees the writer's self-report, with at most two repair
rounds; one writer at a time; workers never stage, commit or push. Transcripts
show each worker starts with only its brief. A worker's fixed base context is
about 137 k tokens, so the 100 k target cannot be met on this route and
`--autocompact` is not available to workflow workers; the global 400 000
window remains the safety net. Run `wf_4c415199-617` accepted UX-v2, S0 and
S1 (five workers, about 1.24 M subagent tokens, 66 minutes).

The detailed checkpoint lists run IDs, results, hashes, briefs, tools and
owner decisions: `build/design-pipeline-checkpoint/handoff-baryonos-design-pipeline.md`
(ignored, section 14 for this session).

**Shutdown checkpoint (15 November 2026, about 02:00 CET):** PR #332 was
squash-merged by the project owner at 01:34 CET as `8be897c8` (head
`ec577292`); the shutdown commits after `ec577292` are on the branch but in no
pull request. No workflow,
agent or preview server is running; `RUNNER.lock` is released (moved to
`runs-20261115/RUNNER.lock.uxa11y-r-interrupted`). Run `wf_1c2c1a08-2d1`
(UX-A11Y-R) was stopped during its synthesis stage; the three researcher
results are kept in ignored `build/design-evidence/a11y/research/` (hashes in
`build/design-pipeline-checkpoint/runs-20261115/uxa11y-r-partial-SHA256SUMS`)
and as structured output in
`runs-20261115/uxa11y-r-researcher-results-wf_1c2c1a08-2d1.json`. They are
unverified research inputs, not accepted evidence. Two owner decisions of
15 November are recorded verbatim in the checkpoint directory: the
accessibility decision (two tiers) and the simplified permission model (with
the owner's approval of the coordinator readings R2–R5); the register entry
is [ADR-DESIGN-OWNER-20261115](DECISIONS.md), D1 and D2. The C1 record covers
the superseded 14 November model only
([SUPERSEDED.md](verification/ds-1.0-c1-20261115/SUPERSEDED.md)).

**Next:** in a fresh session, first reconcile Git, lock and process state
(checkpoint section 14, last entry). PR #339 was squash-merged as main
`de9b9904`. The design work continues on branch
`claude/baryon-os-design-pipeline-20261118`, cut from that commit.
UX-A11Y-R is an intermediate research checkpoint (`8cca1167`, run 2
`wf_baf4e604-27b`); the systematic-review requirement remains open.

UX-A11Y-DS run 2 (`wf_dd7b8287-0d8`, 18 November 2026, workers-frozen
variant on the owner decision "Nee, bevroren") also ended
`blocked_after_2_repairs`. It is not accepted. Its verifier rounds found:

| Round | Blockers | Majors |
|---|---|---|
| 1 | 0 | 2 |
| 2 | 0 | 1 |
| 3 | 2 | 1 |

The repairs fixed every earlier major. The final round found three new
items, each fixable in the authorised write set:

- **Blocker, flash safety.** Holding Enter on the ds-1.0 delete dialog makes
  it open and close about 28 times per second over 44–47 % of the screen in
  light themes. This breaks baseline item B8, and matrix row 36 does not
  cover it.
- **Blocker, contrast.** A gallery caption inside a card shadow reaches
  3.47:1.
- **Major, dimmed display.** Under dimmed light intensity the modal
  backdrop is not dimmed.

The verifier reports both blockers as present at base `de9b9904`.
`tokens.css` and `check.mjs` stayed frozen at their verified hashes. Because
this is the second blocked run, the residual is a concrete owner blocker
(`owner-blocker-ds-run2-20261118.md` in the ignored checkpoint): authorise a
bounded run 3 for the named items, or route the flash item to UX-A11Y-A1.
The deliverables are committed for review only; committing does not accept
them.

UX-A11Y-A1 was accepted on 19 November 2026 (owner decision B). UX-C was accepted on 19 November 2026
(owner decision A; AI verification only). **Next action:** UX-E (connected prototype journey), then UX-F,
UX-G and G1.
Separately, O-P1 moves the `tokens.css` generator into the repository so
the file is reproducible.

**Review correction (17 November 2026):** after CodeRabbit review of
`4005ca67`, two matrix cells that contradicted the research document were
corrected. Row 59 (autism and sensory processing) no longer lets `stimulus`
reduce translucency, which belongs to the `transparency` axis (research section
7.1). Row 98 (system-wide preference following) now cites EN 301 549 V4.1.1
clause 11.7 as recorded in research section 2.2 instead of the superseded
V3.2.1 reading. The structural checker
`docs/verification/a11y-research-20261115/check.py` gives the same result
before and after (92 rows, 110 sources, self-test passed, 0 errors). The
historical `SHA256SUMS` in that record binds the matrix as of `4005ca67`
(sha256 `26c065ed…`); the current matrix differs from it only in these two
cells. GitHub Actions started no job for `4005ca67` (account billing lock), so
no hosted check evidence exists for that head.

**Checker review findings (17 November 2026):** the Graphify review of
`84b0198f` reported two findings in the archived checker
`docs/verification/a11y-research-20261115/check.py`, and both are valid.
`missing_files` does not confine a named path to the repository root, so an
absolute or `../` path to an existing file outside the repository passes the
named-file check. A non-safety mandatory baseline row, for example "no keyboard
trap", that is demoted together with a consistent axis edit also passes; the
verification record already lists this as known limit 4. The checker is archived
evidence bound by `SHA256SUMS` and protected under the root `AGENTS.md`, so it is
not edited in place. Open lead item: a successor checker in a new evidence
directory that confines named paths to the repository and pins the mandatory
baseline rows, with negative self-tests for both cases.

**Owner decisions of 15 November on flashing media and photosensitivity**
(register entry: [ADR-DESIGN-OWNER-20261115](DECISIONS.md), D3)
(verbatim, Dutch, in the checkpoint directory:
`owner-decision-third-party-flash-20261115.md`, its clarification
`owner-decision-photosensitivity-games-20261115.md`, which takes precedence,
and `owner-correction-flash-readings-20261115.md`, which corrects coordinator
readings F1, F2 and F5 and confirms F3 and F4). In short: the system interface
meets the actual flash criteria (WCAG 2.2 SC 2.3.1; ITU-R BT.1702-3 flash and
pattern limits), with the ITU-R BT.1702-3 five-second remark as an additional
risk consideration rather than a universal hard limit, and safe animation is
not restricted needlessly; unsolicited content is protected where possible and
unassessed moving media is not presumed safe; deliberately started games and
media remain the user's choice, with optional photosensitivity settings,
per-app preferences and warnings. Starting media is not a bypass of a safety
block, and one click never switches off all protective measures. A warning is
no guarantee, and no claim of complete automatic detection is made. Reduced
motion and photosensitivity are separate personal preferences. Apps need not
receive medical or raw personal settings where BaryonOS can enforce
presentation itself or pass it through a limited interface. UX-A11Y-DS run 1
followed the earlier coordinator wording and documents the five-second remark
as a hard limit; UX-A11Y-A1 corrects that wording without changing any
animation.

**G0 (measured, evidence in ignored `build/design-evidence/g0/`):**
`materiaal-app` `.text` is 157 289 B with Open Sans (6 551 B below the
163 840 B limit) and 157 881 B with Inter (5 959 B); read-only 293 248 and
353 736 B. `ui/native` tests: Open Sans exit 0; Inter exit 101, 109 passed and
one failure, `default_source_fingerprints`, which stays a failure until a
cfg-gated golden array is legitimately recomputed. The rustup snap proxy
cannot start here, so the pinned 1.90.0 toolchain binaries were run directly.

**Owner decisions recorded, not requested now:** a native 200 % kernel test
profile, CI jobs for `inter-atlas` and the session preview, any code-limit
raise, a native light theme and Inter as the native default. Until then the
native evidence is default plus high contrast at 100 %; 200 % is host-only.

**Progress:** 41/100 → 41/100. Design work accepts no criterion.

**Next (UX-v2-R2):** run one fresh worker that finishes the v2 repair from
the stored critique. A second fresh worker then rechecks the board with
renders at 100 % and 200 %, in dark, light and high-contrast themes, and
with reduced motion. The task is complete when:
- no blocker or major item remains open;
- `git diff --stat` is empty for the v1 concept folders and
  `ui/prototype/tokens.css`;
- the coordinator has committed the board.

After that, in order:
- S0: fix D9 and recheck it;
- S1: re-verify;
- ds-1.0;
- G1 (Inter licence and packaging).

## Previous checkpoint — PR #333 integration with main — 15 November 2026

**Source:** PR [#333](https://github.com/BaryonOS/BaryonOS/pull/333)
head `8505bdf8a84a27492ca93d108d4986da06174b2b`, main `524c44b7fbb832b8f85aaeb8b9ad9f65d0ad0b35`.
The merge changes no executable file beyond the already-proposed PR and
main versions. It retains both concurrently developed work streams.

**Resolution:** the two overlapping paths, `docs/PROJECT-STATE.md` and
`docs/progress.json`, are composed without dropping either checkpoint.
The newer design-pipeline handoff from main remains current; the native H02
checkpoint follows here as independent, source-bound evidence. The current
design assessment remains dated 15 November, and the still-open H02 criterion
gains the bounded native fixture reference without a status or score change.
The 146 PR-only and 95 main-only paths are preserved from their respective
Git trees, including the design system, roadmap runner and H02 drivers.

**Verification boundary:** comparison of the branch and base identified exactly
these two shared paths, with no overlapping executable changes. The rubric
remains 41/100, and both H02 and the incomplete UX-D review remain open.
Previous native and host results are bound to the source versions stated in
their original receipts. Fresh preflight/build/QEMU smoke and hosted CI on
this combined merge commit are **not yet executed or verified** by this record.
A merge-conflict repair is not PR acceptance or approval to merge into main.

**Next:** review current-head CI and the existing merge hold independently.
Continue H02 only with a verified authority-checked USB-to-input handoff and
DMA coexistence policy; retain the concurrent design pipeline history.

## Previous checkpoint — H02 native USB and protected HID — 14 November 2026

**Source:** draft PR [#333](https://github.com/BaryonOS/BaryonOS/pull/333), branch
`feat/issue42-native-input`. Verified published native/standard source:
`36f131fe3ce0fb5e4ad92ef4cf3cab4e86637694`; source-v3:
`922c0e579e6fed6b03bf94ae320a01350504a334ff4d406a9fc9d050a37e25fe`.
PR #328's squash at `4cd444e08dac820cc66f2750c43845b4139901cc` preserves its
implementation. Main's N04 follow-up at `ce47359f` is also retained; prior
unmerged-#328 instructions below are historical.

**Result:** live DMA pages have opaque lease/record ownership, preventing
generic free/reallocation and inappropriate aliases. Validated DMAR coverage
supports actual requester-bound VT-d translation, readback and invalidation.
A reproduced xHCI extended-capability layout defect is corrected. Actual QEMU
USB enumeration and keyboard/mouse reports reach the existing Session. Real
held-key unplug quiesces the endpoint, clears the key once and rejects the old
token. A mapped read-only DMA write is denied with an unchanged guard.

Protected HID ingress and `hid::Source` additionally pass a separate native
process/IPC fixture covering focus, reset, detach/reattach and rejection. Its
reports are synthetic. No production USB-to-UI handoff is claimed.

**Evidence:** all six dedicated native cases and strict preflight, standard
build and smoke pass on the published source: raw exit 33, no timeout, matching
source and artifacts. Local QEMU 10.0.13 uses `pc-q35-8.2`. Both dedicated hosted
H02 workflows pass separately with pinned QEMU 8.2.2. Host checks pass 213 Rust
and 112 Python tests, formatting and strict Clippy at `b082f836`; the final
source differs only by two verified local-dependency lock repairs. No package
version changes. Independent AI review prompted a corrected desktop metadata
regression and found no remaining blocker in its stated scope.
[Source-bound reports, commands, raw-log digests and limits](verification/issue42-native-input-20261114/README.md).

**Progress:** 41/100 → 41/100; H02 and issue #42 remain open. No criterion,
weight, capability or acceptance-boundary changes. DMA pages/tables remain
retained; the generic bus-master model stays test-only. The fixtures do not
establish a long-lived driver, IRQ delivery, hardware reset/reattach, general
hotplug, a physical reference profile or human acceptance.

**Next:** implement an authority-checked completion handoff from the long-lived
native USB owner to `hid::Source`, with an explicit coexistence contract for
other DMA consumers. Then exercise actual USB reports through the input/focus
path. Preserve the bounded polling fixtures and their negative gates; do not
enable unrestricted bus mastering or combine the current exclusive DMA domain
with unrelated device drivers. Inspect current PR-head checks separately.

## PR #336 — B03 TEST policy/native verification checkpoint — 14 November 2026

**Source:** [PR #336](https://github.com/BaryonOS/BaryonOS/pull/336), branch
`feat/issue41-policy-test`. Verified published source:
`f34e96a6a52299097dc09baf285699c6f906d301`, integrating main
`ce47359fcd9c62abca50da87ac62183026aac91c` and preserving N04 helper isolation.
Later receipt/status edits change documentation only.

**Decision:** ADR-B03K3 records the owner's authorisation to publish and implement
this TEST-key/disposable-QEMU experiment. That authorisation remains in force.
Production custody, rollback-resistant storage, B04 and real signing/releases
remain separate unresolved requirements.

**Result:** an opt-in, allocation-free hybrid policy/binding codec enforces fixed
root identity, role/component separation, exact policy/manifest binding, release
windows, caller-supplied image floors, strict lineage and retained revocation
tombstones. The loader and native ring-3 service independently execute 26 real
verification cases. Ordinary profiles retain their existing signing authority.
[Format and native contract](implementation/B03-TEST-POLICY-ENVELOPES.md).

**Evidence:** 32 integrated Rust tests, 8 new oracle tests, 15 existing update
harness tests, 3 build-path tests, 26 workflow-contract tests, strict Clippy and
root/SDK formatting pass. The native probe reports 26/full-mask/PASS in each
consumer, zero block writes/flushes and a byte-identical store. All 18 existing
native update stages, all six compiler controls and strict preflight/build/smoke
pass. The normal smoke observes `M1:PASS`, raw QEMU exit 33 and no timeout.
The 92 symbolic checks also pass, without becoming persistence evidence.

**Review and CI:** the phase-order oracle defect was fixed and regression-tested.
Separate AI review and frozen-artifact replay found no remaining blocker; this
is not a human audit. Hosted B03 run 43614613093 passed on a synthetic merge with
the same Git tree as the verified source. Local and hosted QEMU versions remain
explicitly distinguished. [Receipts and limits](verification/b03-policy-envelope-20261114/README.md).

**Progress:** 41/100 → 41/100. No criterion or production permission changes.
Issue #41 remains open. The probe authenticates immutable TEST vectors; it does
not implement policy ingress, persistent commits or interruption/replay recovery.

**Next:** freeze the bounded storage/ingress layout and trusted current-policy
handoff, then the complete TEST anchor/operation identity and actual write/readback
semantics. Implement the authorised native transition and its cut/replay oracle
within those contracts. Preserve all 18 existing stages and the fixed slot limit;
ordinary OVMF persistence must not be presented as rollback-resistant storage.

## Previous checkpoint — issue #41 policy transition specification — 14 November 2026

**Source:** existing PR #328, branch `fix/issue43-network-usb-followup`.
Verified integrated source: `a0599501a624822d93ca60718df24fa70a2582e8`, preserving the
concurrent #42 continuation `885e128082483ec871831fbbfc757a6e5104e6b4` unchanged.
Later receipt/status edits are documentation only.

**Result:** the [proposed B03 transition](implementation/B03-POLICY-TRANSITION-PROPOSAL.md)
specifies policy/image binding, exact resume identity, anchor commit/readback,
monotonic floors, revocation history and interruption/fallback outcomes.
All D1–D7 dispositions remain pending. The finite symbolic model now follows
the actually selected fallback image when protecting the running slot.
Existing native source, TEST anchors, workflows and the 18-stage gate are
unchanged by this contribution; the #42 source and prior evidence are preserved.

**Evidence:** 92 symbolic model checks, 15 existing Python update-harness tests,
progress consistency and the default loader/kernel build pass on the exact
integrated source. Strict preflight exits 2 because QEMU and OVMF are missing;
smoke exits 1 before a guest starts. These are not native transition results.
A separate read-only AI proposal review found no remaining blocker after fixes;
it is not a human audit. [Commands, hashes and limits](verification/b03-policy-transition-20261114/README.md).

**Progress:** 41/100 → 41/100. B03's existing two points are retained; no new
criterion is accepted by a proposal or symbolic specification check.

**Next:** record the project owner's disposition of the proposed synthetic
experiment, separately from unresolved production decisions. Freeze the exact
native backend/anchor encoding/ingress contract before implementing it; then
preserve the current 18-stage gate and add native transition evidence.
B04, production custody and independent review remain open. No merge or
auto-merge approval is inferred.

**Merge integration (15 November 2026):** PR #336 was reconciled with main at `524c44b7fbb832b8f85aaeb8b9ad9f65d0ad0b35`, preserving the design-pipeline handoff, ADR-S09 and B03 evidence without changing the 41/100 acceptance score. The B03 native and hosted results are source-bound; this merge has not passed local strict preflight, build, smoke or native TEST-policy probes in the GitHub connector environment. Current-head CI and security review must be checked before any squash merge. No auto-merge authorisation is inferred.

## Previous checkpoint — N04 helper follow-up after #328 squash — 14 November 2026

**Source:** branch `test/issue43-n04-helper-isolation`, based on merged main
`4cd444e08dac820cc66f2750c43845b4139901cc`. Verified executable source:
`21a53dd9342988263f7d49e9ef559fb7a2d288cd`; source-v3:
`865b0320b2da88dda92991fdf89de17989ec3807d58fccb0691a8f735f12d7e2`.

**Publication identity:** source commit `7f693d73702072fa0db3b99ffc56df3eed6b8fa5`
has the identical Git tree `7ad12f6febb30cf66bd3f2c7c7f9bd6b5922ee82` as the
locally verified source above. The GitHub connector changes commit metadata;
original execution receipts retain their actual local commit identity.

**Result:** an unregistered fourth process submits six valid requests to the
two real app ingresses through test-only SEND aliases. Kernel sender identity
rejects all six before replay/backend or packet effects; both registered apps
then complete their full normal scenarios. The host checks the causal fence,
traffic and four-process cleanup. Routine CI includes a separate required helper
report. Production permissions and authentication are unchanged. The ten-file
delta retains main's recent Python fixes and all earlier merged work.

**Evidence:** fresh helper/normal/client-exit/revoke/device-reset/exhaustion runs
pass with raw QEMU exit 33. Strict preflight, standard build and smoke, 92 Python
tests, 24 Rust tests, strict service Clippy and formatting pass. Separate AI
integration review found no blocker. The earlier sender-bypass mutation and
22-check artifact replay retain their original local-source identities.
[Receipts and limits](verification/n04-helper-20261114/README.md).
Later evidence/status commits leave executable inputs unchanged.

**Progress:** 41/100 → 41/100; N04 and #43 remain open. PR #328 was squash-merged;
the former PR's outstanding-merge instructions below are historical. The helper
test does not establish production delegation, regrant generation, durable
service-restart revocation, physical hardware or human security acceptance.

**Next:** inspect hosted checks for this bounded follow-up. Continue
N04 through a reviewed production issuer/delegation and durable-revocation
contract. The earlier H02/network/update handoffs are retained below.

## Supplemental review checkpoint — PR #335 merge repair — 14 November 2026

**Source:** PR #335 head `69b0fbf55ed42f7348e579ebe9c9e8aa28f2ae05`, integrated with main `ce47359fcd9c62abca50da87ac62183026aac91c`.

**Review corrections:** use a consistent `unittest.mock` import in the initializer test and explain both deliberately best-effort cleanup exception handlers. These edits preserve executable behavior and installer rollback rules; the originally tested plugin-package evidence retains its exact recorded source version.

**Integration:** preserve the newer N04 helper checkpoint, native network changes and source-bound receipts on main. Retain the Token Guard 1.2.1 MCP checkpoint and prior OS continuation as historical context. No acceptance criterion or security boundary changes.

**Verification boundary:** 93 Token Guard and 26 workflow regressions passed before this integration. The combined PR head requires fresh hosted checks; native build/QEMU evidence from either parent is not automatically a pass for this merge. Original private plugin release 1.2.1 remains source-bound to the previously published archive; the new comment-only repository revision is not falsely described as a byte-identical account release.

**Progress:** 41/100 → 41/100.

## Previous checkpoint — OS continuation after #328 (before N04) — 14 November 2026

**Source:** merged main `4cd444e08dac820cc66f2750c43845b4139901cc`
(PR #328). The supplemental Token Guard 1.2.1 tooling checkpoint is recorded below;
the complete native OS checkpoints and source-bound evidence from main are retained.

**Next OS task:** implement the enforced kernel-owned device-execution/DMA and IRQ
lifetime boundary before adding xHCI rings and connecting real transfer completions
to the H02 boot-interface session. Native USB/HID transfer, input/focus integration,
hotplug/reset/unplug and physical reference acceptance remain open. Preserve the
existing component contracts and do not enable bus mastering outside its test boundary.
For #41, the D1–D7 production trust/persistence decisions and approved native transition
implementation remain required; TEST keys confer no production authority.

**Evidence boundary:** retain the PR #328 integration, H02 boot-session and native
network/update receipts below with their original source versions and scope. The
supplemental tooling checks do not replace or extend native OS acceptance evidence.

**Progress:** 41/100 → 41/100; no criterion, weight or acceptance-boundary changes.

## Supplemental tooling checkpoint — Token Guard 1.2.1 MCP — 14 November 2026

**Source:** originally based on main `aba6149fd4473aff73fdcf121c133d4960e3d939`
(PR #331), now integrated with merged main `4cd444e08dac820cc66f2750c43845b4139901cc`
(PR #328). The current change is `feat/token-guard-mcp-20261114`; source hashes
and archive inventory are in [the verification record](verification/token-guard-mcp-20261114.json).

**Result:** native stdio MCP with three tools, legacy/modern protocol handling,
closed command stdin, finite MCP deadlines and cancellation/EOF cleanup. Native
CLI stdin/environment and deadline behavior are preserved. The plugin adds
multiline heuristic outlines, UTF-8 CLI streams, opt-in read guidance and a
non-destructive client initializer. Mandatory quality rules are inline; hosted
Graphify, client approval and OS contracts remain unchanged. Portable and Claude
MCP launch files use their respective variables. Packaging is reproducible and
runs in host-quality CI. The private account plugin is updated to 1.2.1; all 16 stored files were read back.
Claude has a dedicated manifest override that survives OpenAI compatibility normalization.

**Evidence:** 93 Token Guard tests and 26 workflow tests pass after integration with main. The official MCP
Python SDK 1.29.0 initializes, lists tools, inspects a file and executes a command.
An extracted ZIP outside the repository passes CLI, hook and MCP self-tests.
Independent AI probes verify child/grandchild cancellation and EOF cleanup;
installer fault injection reproduces and verifies interrupt/concurrent-write fixes.
The archive contains 16 components, portable/compatibility MCP files, a dedicated
Claude override and an executable entrypoint.

**Limits:** native Claude/Copilot/OpenCode/Windows activation, actual RTK, UI/UX
A/B equivalence and provider billing savings are unverified. Strict preflight
exits 2 here because Rust/Cargo, QEMU and OVMF are absent; no local build/smoke
pass is claimed. Hooks are opt-in and cannot enforce native per-file deny rules;
MCP commands require host authorization. Existing config updates retain an
optimistic concurrency boundary, with explicit rollback/backups.

**Progress:** 41/100 → 41/100; no OS criterion or weight changes.

**Tooling follow-up:** review the Token Guard 1.2 draft PR and verify activation in the intended
local client. Do not merge or enable auto-merge without authorization. Continue
OS work from the preserved queue; do not wait on unrelated CI. Follow
[TOKEN-GUARD.md](TOKEN-GUARD.md) for setup and [the options review](TOKEN-GUARD-QUALITY.md)
for adopted, corrected and experimental suggestions.

## Previous checkpoint — PR #328 integration with main — 14 November 2026

**Source:** PR #328 head `885e128082483ec871831fbbfc757a6e5104e6b4`,
integrated with main `aba6149fd4473aff73fdcf121c133d4960e3d939`.

**Resolution:** the H02 boot-session and earlier network/update checkpoints
are retained alongside the accepted Python Code Quality and Token Guard
history. Main's qualified `run_update.ORDER` and `run_update.STAGES` references
are preserved. The JSON import remains required by the new compiler-guard
checks: the otherwise clean automatic merge reproduced nine `NameError`
errors in the existing update harness before the import was restored.

**Verification:** 148 targeted Python host tests and all 44 USB component
tests pass. Strict preflight, the standard build and QEMU smoke pass on the
combined source; smoke observes `M1:PASS`, raw exit 33, matching artifacts and
no timeout. Independent AI comparison preserves 36 PR-only, 84 main-only and
7,163 unchanged files, and verifies the intended four-file source/test
composition. The reproduced import failure, source hashes, commands and log
digests are recorded in
[the integration receipt](verification/pr328-main-integration-20261114.json).

**Limits:** local QEMU 10.0.13 uses `pc-q35-8.2`; the hosted QEMU 8.2.2 gate
remains separate. Ordinary smoke does not execute USB or rerun the full
native network/update matrix. The AI review is not a human audit.

**Progress:** 41/100 → 41/100; no criterion, weight or acceptance boundary
changes. Native USB transport and physical reference acceptance remain open.
The existing PR acceptance hold remains in force.

**Next:** review the updated PR's hosted checks and existing acceptance
conditions. This conflict repair does not approve merge or auto-merge.

## Previous checkpoint — H02 boot-session completion — 14 November 2026

**Source:** existing PR #328, branch `fix/issue43-network-usb-followup`.
Published implementation: `95871d00da8300bd542609930643af7e96e179dd`.
Verified published source: `185ad69f30647eb3cdfee18a8cd63a1d9426e57b`;
source-v3: `b541866d534338fe367e8cdf965504267317f546f24b323f5de27bf5c7074896`.
Later receipt/status changes are documentation only.

**Result:** a bounded USB boot-interface session joins existing descriptor
selection, control encoding and keyboard/mouse state. One pending transfer,
matching successful protocol completion, nonreused lifetime/sequence tokens,
actual-length bounds and reset/detach clearing are enforced within the component.
No device, DMA, IRQ, focus or event-delivery authority is added.

**Evidence:** all 44 USB tests (13 new), formatting, strict Clippy and the scalar
freestanding build pass on the verified published source. Strict preflight,
the standard native build and QEMU smoke also pass (exit 0; raw QEMU exit 33,
`M1:PASS`, no timeout, matching artifacts). The smoke test does not execute USB.
A separate read-only AI source review found no blocker; it is not a human audit.
Exact commands, hashes and limits: [integrated receipt](verification/issue42-boot-session-20261114/integrated.json)
and [component contract](../drivers/usb/verification/boot-session.md).

**Progress:** 41/100 → 41/100. H02 remains open; the criterion register is unchanged.

**Blocker:** native xHCI execution still requires an enforced kernel-owned DMA/IRQ
lifecycle. Bus-master enablement remains test-only. Native USB/HID transfer,
input/focus integration, hotplug/reset/unplug and physical reference acceptance
remain open. The owner must authenticate completion routing, provide unique
lifetimes, quiesce cancelled transfers and restore configuration after bus reset.

**Next:** implement the enforced device-execution/DMA containment boundary before
adding xHCI rings and connecting real transfer completions to this session.
Confirm GitHub checks on the updated PR head separately. The existing PR remains
the integration route; no merge or auto-merge is enabled by this continuation.

## Previous checkpoint — PR #328 conflict resolution — 14 November 2026

**Source:** PR #328 head `5ab79f11abebbd6e1b6d0546a0b121437e9eca53`,
integrated with main `3c79778bf9e8793bfc9eaaea755d21b41f755bae`.

**Result:** both documentation conflicts are resolved. The complete issues
#43/#39/#41/#42 handoff and main's PR #325/S09 handoffs are retained.
The criterion register remains unchanged; no source conflict required a
manual resolution. Existing verification evidence remains bound to its
recorded source versions.

**Evidence:** 114 targeted host tests pass: 26 workflow, 25 network-peer,
15 update-harness and 48 volume tests. Strict preflight, the standard build
and the QEMU smoke test pass on the combined source. Existing network and
volume acceptance matrices below retain their original source boundaries;
they were not rerun by this conflict repair. Commands, source preservation
and log hashes are recorded in
[the verification record](verification/pr328-conflicts-20261114.json).

**Progress:** 41/100 → 41/100; no criterion or acceptance status changes.

**Next:** inspect the updated PR's current-head checks. The issue-specific
follow-up work remains in the preserved checkpoint below. No merge or
auto-merge is enabled by this repair.

## Previous checkpoint — issues #43, #39, #41 and #42 — 14 November 2026

**Source:** existing PR [#328](https://github.com/BaryonOS/BaryonOS/pull/328),
branch `fix/issue43-network-usb-followup`; verified executable head
`e17a32130de29c681336dc0c4dec98c204b46260`, integrated with main
`299f0e39c202d67d1c2f4e31b879cbdd6add262b`. Runtime source-v3:
`612fde4baae272d0591419ffc7a427966bcae4d0f20c364ee342078c14e0bd4d`.
Later receipt/status edits change documentation only.

**Result:** #39's complete native fault matrix is implemented and verified.
Routine CI runs normal TCP/UDP, client exit, live grant revocation, unexpected
NIC reset, and all 12,768 per-owner port allocations/closures with another
owner's continued allocator/RPC operation and cleanup. TCP loss/backpressure
and exact-image cold recovery also pass. Reset containment is not automatic
NIC restart; the exhaustion case does not claim a completed B data transfer.

The initial hosted exhaustion run hit the inherited aggregate watchdog after
10,867 pairs. Its failure is retained. Only this workload now requires completion
before tick 12,000 and uses a 150-second host default; other cases retain
6,000 ticks/90 seconds. Connection-establishment deadlines, retry limits, full
quota, capabilities, causal checks and cleanup are unchanged. The corrected
pinned-QEMU run passed at tick 9,684 / 100.061 seconds, beyond both old limits.

**Evidence:** all five native cases passed locally on one runtime fingerprint;
the separate integration passed strict preflight, build, smoke and the two-stage
TCP loss/cold gate on that same fingerprint. Hosted network run
[43601931863](https://github.com/BaryonOS/BaryonOS/actions/runs/43601931863)
passed both jobs on the verified executable head. Original reports, hashes,
CI failure and precise scope are in
[the final receipt](verification/issue43-20261114/integrated-final.json) and
[the timing record](verification/issue43-20261114/network-ci-watchdog.md).
A separate read-only AI review found no blocker; this is not a human audit.

**Related work:** #41 now has actual positive/negative Rust compiler checks for
explicit TEST policy in both loader implementations and the update service;
15 oracle tests and all six compiler controls pass. The existing 18-stage B03
workflow passed on the initial executable integration. #42 now validates a
mandatory, correctly framed HID descriptor before endpoint binding, retaining
the low-speed interval fix. All 31 USB tests, format, strict Clippy and the
freestanding build pass; no native USB or physical-hardware claim is made.

**Open:** #39 awaits review and authorised merge of this existing PR. #41 still
needs the D1–D7 production trust/persistence decisions and the approved native
transition implementation; TEST keys confer no production authority. #42 still
needs native xHCI/HID transport, enforced DMA/IRQ lifetime, hotplug and physical
reference evidence. #43 remains below 50/100. Current-head CI must be checked
when the branch changes; `acceptance-pending` and explicit merge approval remain.

**Progress:** 41/100 → 41/100; no criterion status or fixed-weight changes.

**Next:** review PR #328; record the production-policy decisions for #41 and
implement the native USB execution/enumeration boundary for #42. Retain all
source and evidence limits when continuing those tracks.

## Previous checkpoint — PR #331 final integration — 14 November 2026

**Source:** PR #331 parent `408007064b82ef5b56bc9f44f50811bf8cbfdd8a`
integrates accepted PR #330 from main
`dce783f6ae41e30082452d258fc2cc8ee51637df`.

**Resolution:** both status histories are retained. The Token Guard 1.1.1
implementation and comment-only review repair are combined with the accepted
Python Code Quality changes and corrected M1 artifact-binding fixture.
Only the two status documents require conflict resolution.

**Verification:** 87 targeted host tests pass: 40 helper, 25 workflow,
10 common, four QMP/quality and eight M1 artifact-binding tests. Strict preflight,
the standard build and QEMU smoke pass; smoke reports `M1:PASS`, raw exit 33
and no timeout. Independent comparison preserves all 7,269 existing paths
outside the two conflict documents, including 28 PR changes and 59 main changes.
Commands, source hashes and log digests are recorded in
[the integration record](verification/pr331-final-integration-20261114.json).
Current-head hosted checks remain required before the authorized acceptance
decision.

**Progress:** 41/100 → 41/100; no criterion or weight is changed. Client
activation, UI A/B equivalence and provider savings remain unverified.

## Previous checkpoint — PR #331 review clarification — 14 November 2026

**Source:** PR #331 parent `a77b3c33f9c2676b781bcdee2300c3b7497a5088`.
The concurrent Token Guard 1.1.1 implementation and its evidence are retained.

**Result:** the two intentional empty exception handlers now explain the
process-exit race and optional hook fallback. Four comment lines changed;
the Python AST and execution behavior are unchanged. The two Graphify
coupling advisories were reviewed: command-lifecycle coordination and the
mutually exclusive CLI dispatcher do not establish a dependency defect.

**Evidence:** 40 helper tests, 25 workflow tests, strict preflight, the standard
build and QEMU smoke pass. The new helper digest, exact AST comparison,
commands and log hashes are recorded in
[the review record](verification/pr331-review-20261114.json).
The original package receipt remains bound to its original helper digest.
Native client activation and provider-token savings remain unverified.

**Progress:** 41/100 → 41/100; the criterion register is unchanged.

**Next:** verify the new commit's hosted checks, then record the acceptance
decision authorized by the project owner. This checkpoint does not itself
claim a passed future CI run or completed native client activation.

## Previous checkpoint — Token Guard quality — 14 November 2026

**Source:** implementation `5771e64abc483480b9f674ae2d704a3bb6f2335a` on
`feat/token-guard-20261114`, extending PR #331 from
`30425a53ea84a3e7a2022f598c594f38b009b73a`, integrated with concurrent head
`973e2f01cc8295a8681a2de9e0a51bdeee5c96af` and main `3c79778bf9e8793bfc9eaaea755d21b41f755bae`.

**Result:** Token Guard 1.1.1 prioritizes the original task and acceptance criteria.
Automatic Claude rewriting is opt-in; explicit checks inherit stdin/environment
and have no implicit helper deadline. Short output is preserved as sanitized text;
selected large output is labelled incomplete and supports bounded byte replay.
Source context is labelled as the current file after execution. TTY/stream and
sanitization differences remain explicit; native execution remains available.
The shared plugin adds an on-demand UI/UX quality contract and the repository
adds a native Copilot skill adapter. Existing hosted Graphify and permissions
remain unchanged. The saved private package was read back; helper, skill and
quality reference match the tested source. Client activation is not verified.

**Evidence:** all 40 helper regression tests pass. Focused independent AI review
verified the original five findings and found an additional oversized diagnostic
line-number issue, now fixed and regression-tested. Manifest/skill/archive checks
pass. The prior PR head's CI succeeded; this does not establish the updated head's
CI status. Source hashes, command results and limits are recorded in
[the quality verification record](verification/token-guard-quality-20261114.json).

**Limits:** no paired agent-level UI/UX comparison, human usability evaluation or
provider billing measurement has been performed. The plugin contract is guidance,
not a quality oracle. Local Rust/Cargo, QEMU and OVMF remain unavailable; no updated
native acceptance is claimed. Full client activation and real RTK integration
remain unverified. Token Guard changes do not modify approved concept boards or OS implementation;
concurrent main/S09 changes are retained from the newer PR head.

**Progress:** 41/100 → 41/100; no criterion status or weight changes.

**Next:** continue review of PR #331, preserving its existing review status; this
task enables neither merge nor auto-merge. Use the
[setup guide](TOKEN-GUARD.md) and [options review](TOKEN-GUARD-QUALITY.md).
For a quality claim, execute the packaged matched UI evaluation with unchanged
model, task, design references and acceptance criteria. Continue authorized OS
work from the preserved implementation queue; do not wait on unrelated CI.

## Previous checkpoint — PR #331 conflict resolution — 14 November 2026

**Source:** branch `feat/token-guard-20261114`, PR #331 head
`30425a53ea84a3e7a2022f598c594f38b009b73a`, integrated with main
`3c79778bf9e8793bfc9eaaea755d21b41f755bae`.

**Result:** the conflicts in `docs/PROJECT-STATE.md` and `docs/progress.json`
are resolved while retaining the complete Token Guard and PR #325/S09
checkpoints below. All 22 PR-changed files and all 56 main-changed files outside
these two documents are byte-identical to their respective parent versions.
No executable source, workflow or stored verification evidence required a
manual resolution.

**Evidence on the combined source:** 27 Token Guard tests, 25 workflow tests,
22 CI-evidence tests and eight workflow-evidence verifier tests pass (82 total).
Strict preflight, the standard build and QEMU smoke test each exit 0. The smoke
test observes `M1:PASS` and the expected raw QEMU exit 33 without a timeout.
The build retains the existing unused `serial::hex` warning. Raw command logs
and source-preservation results remain in `build/tokenguard/` and
`build/pr331-conflicts/`; commands and hashes are recorded in
[the verification record](verification/pr331-conflicts-20261114.json).

**Limits:** the native smoke test does not establish complete OS acceptance.
Claude/Copilot/OpenCode activation and an independent human audit remain
unverified. Historical evidence below retains its original source boundaries.

**Progress:** 41/100 → 41/100; no criterion status or weight changes.

**Next:** inspect the updated PR's current-head checks and verify Token Guard
in the intended native clients. No merge or auto-merge is enabled by this repair.

## Previous checkpoint — Token Guard plugin — 14 November 2026

**Source:** implementation `c3f08338b6059ce18938149e44e1cd3980d3d8a0` on `feat/token-guard-20261114`,
based on main `299f0e39c202d67d1c2f4e31b879cbdd6add262b`.

**Result:** one self-contained Token Guard plugin contains the shared workflow,
Python helper and conservative Claude hook. Codex/ChatGPT use the portable
manifest; Claude has a native manifest; Copilot/OpenCode use repository skill
adapters. Existing Graphify connections, project contracts and permission
settings remain unchanged. The private account package was saved and its helper
was read back with an identical source digest; activation in this existing chat
and the user's local clients is not verified.

**Evidence:** 27 helper regression tests and 25 workflow tests pass. An isolated
workflow trial changed a failing formatter into two passing tests without changing
the tests. The independent AI review's cancellation, diagnostic-loss and bounded
output findings were repaired. The final traceback-retention regression also
passes. The CI host test step now includes the helper suite. Source hashes,
command exits, package identity and measurement boundaries are recorded in
[the verification record](verification/token-guard-20261114.json).

**Limits:** strict preflight exits 2; build and smoke each exit 1 because Rust/Cargo,
QEMU and OVMF are absent. Claude/Copilot/OpenCode were unavailable; native Codex
plugin discovery timed out. RTK behavior used a labelled test fixture. The noisy
synthetic fixture reduced displayed output from 136,053 to 509 bytes; provider
tokens, costs, quota and reasoning quality were not measured. No native OS or
human-audit evidence is claimed. Local raw logs remain under `build/tokenguard/`.

**Progress:** 41/100 → 41/100; no criterion status or weight changes.

**Next:** review the draft PR and current-head CI; verify the plugin in the user's
Claude/Codex clients using [the setup guide](TOKEN-GUARD.md). No merge or auto-merge
is enabled. The existing OS implementation queue remains unchanged.
## Previous checkpoint — PR #330 CI fixture repair — 14 November 2026

**Source:** PR #330 parent `bfc48abbf246426cea476981736ffa3967061b17`.

**Problem and repair:** eight M1 artifact-binding tests failed in shared setup
because the fixture still patched the unused `ROOT` import removed from
`tools/test.py`. The fixture now patches only the three consumed bindings:
`runner.ROOT`, `runner.BUILD` and `m1_gate.BUILD`. Production code and all
test assertions remain unchanged; missing attributes still fail strictly.

**Evidence:** the original eight errors were reproduced; all eight tests pass
after repair. The exact instrumented CI runner/QEMU-host step passes all
101 tests across six suites using workflow-pinned coverage 7.11.3. Strict
preflight, the standard build and QEMU smoke pass. The runtime fingerprint
is unchanged. Commands, failed attempts, source hashes and scope are in
[the repair record](verification/pr330-ci-repair-20261114.json).

**Progress:** 41/100 → 41/100; the criterion register is unchanged.

**Next:** verify CI on the new commit before recording the acceptance decision
authorized by the project owner. Zero remaining main Code Quality findings
still requires the post-merge main scan; no such result is claimed here.

## Previous checkpoint — PR #330 conflict resolution — 14 November 2026

**Source:** PR #330 head `47fe2f79df4c8ee8c3a58cb8fd77b124eaff6332`,
integrated with main `3c79778bf9e8793bfc9eaaea755d21b41f755bae`.

**Result:** the status-document conflict retains the complete Python Code
Quality handoff and main's PR #325/S09 checkpoints, including the recorded
D6 approval, conditions and open work. All 56 PR-changed files outside the
two conflicted documents and all 56 main-only changed files are byte-identical
to their respective parents. No code or workflow required a manual resolution.

**Evidence:** 61 targeted host tests pass: 25 workflow, 22 CI-evidence,
10 common-tool and four QMP/quality regressions. Strict preflight, the standard
build and QEMU smoke pass on the combined source; smoke reports raw exit 33,
the expected kernel markers and no timeout. The build retains the existing
unused `serial::hex` warning. These checks do not rerun the full 678-test quality
suite or Code Quality scan. Logs are local under `build/tokenguard/`;
[source-bound verification](verification/pr330-conflicts-20261114.json).

**Progress:** 41/100 → 41/100; this resolution accepts no additional criterion.

**Next:** review the existing PR's current-head checks and, after an explicitly
approved merge, verify a fresh main Code Quality scan. The previous scan and
remaining-finding limitations below remain unchanged.

## Previous checkpoint — Python Code Quality repair — 14 November 2026

**Source:** main `299f0e39c202d67d1c2f4e31b879cbdd6add262b`;
branch `fix/python-code-quality-20261114`.

**Scope:** all 107 Python Standard findings in 17 CodeQL rules were inspected.
77 findings have targeted code changes. The other 30 occur in 15 deliberately
preserved historical source files and were dismissed through GitHub's quality
UI. Their original bytes and recorded hashes remain unchanged; four old API
callers belong to a documented before-fix checkout. No scanning rule changed.
GitHub main currently shows 77 open findings in 14 rules; code repairs await
an owner-approved merge and a new main scan.

**Changes:** unused/mixed imports, precise assertions, explicit returns and
cleanup behavior were corrected. QMP socket/pipe construction initializes shared
state and negotiates through private transport methods; public command dispatch
retains override behavior. Volume execution has a consistent six-field return.
Network evidence failures retain a failed report. Maintained K06 verifiers were
updated without rewriting historical acceptance hashes or limitation messages.

**Verification:** 678 host tests across 38 suites pass, including four new
regression tests. The 16 storage replay tests use byte-identical copies in a
secure temporary directory because the existing path guard rejects `/workspace`.
Changed Python files parse. Independent reviews found no blocking regression.
Strict preflight exits 2; build and smoke exit 1 because Rust/Cargo, QEMU and
OVMF are unavailable. These are host checks, not native acceptance evidence.

**Evidence:** [all 107 dispositions, source hashes and test receipts](verification/code-quality-20261114.json).
Local logs: `build/code-quality-20261114/`. Progress remains 41/100; no acceptance
criterion changed. Generated progress views are regenerated and checked.

**PR:** [#330](https://github.com/BaryonOS/BaryonOS/pull/330), draft. The automatic
Code Quality run [43601148798](https://github.com/BaryonOS/BaryonOS/actions/runs/43601148798)
succeeded on code commit `d4d24bdc504d870e69978dd516837b8af66958f9`; all 17 requested
Python queries were interpreted and their SARIF uploaded. The logs do not expose
per-rule result counts, so this does not establish zero remaining main findings.

**Next:** obtain the owner's explicit merge approval, respect the required checks,
then verify that a new main scan clears the 77 repaired findings. No merge or
auto-merge is enabled. This follow-up records scan evidence only; Python bytes
remain identical to the analyzed code commit.


## Previous checkpoint — PR #325 documentation refresh — 14 November 2026

**Source:** PR #325 head `204c4ed51585c4ba500735a90eb1c449863399f7`, integrated
with main `299f0e39c202d67d1c2f4e31b879cbdd6add262b` (merged PR #329).

**Result:** the renewed conflicts in `docs/PROJECT-STATE.md` and
`docs/progress.json` are resolved. The complete PR #325/S09 handoff and
CodeQL triage checkpoint are retained. PR #329's triage evidence is imported
unchanged. No source, workflow, criterion or acceptance status changes.

**Evidence:** strict preflight, the standard build and QEMU smoke test pass
on the combined tree. The source-v3 fingerprint remains
`4ed35695957d83b8c3bef5194888f6f4c901fdf2670695fb59a120367423bb13`,
identical to PR #325 commit `204c4ed5`, whose GitHub job
[132456369436](https://github.com/BaryonOS/BaryonOS/actions/runs/43597947398/job/132456369436)
passed all 15 legacy SMP profiles. That native matrix is prior execution on
identical source, not a newly executed matrix. All existing files outside the two
resolved documents and imported triage evidence remain equal to the PR head.
Current evidence: [refresh verification](verification/pr325-refresh-20261114.json).

**Progress:** 41/100 → 41/100; the criterion register is unchanged.

**Next:** review the updated PR and its current GitHub checks, then resume
the preserved S09 work. The owner approved D6(a) with conditions, and the
ordered steps start with recording it as `ADR-S09-USTAR-20261114`. Both are
in the "**Next, in order:**" list of the checkpoint "S09 proposed ustar
user export" below. The PR remains open; merge approval is unchanged. The
`copilot-pull-request-reviewer` failures come from an exhausted review quota,
not from this change.

## Previous checkpoint — PR #325 SMP and conflict repair — 14 November 2026

**Source:** PR #325 head `0d47a6ee29f60270936331111ef542c2a038a36f`,
integrated with main `2eb7b942cac10db727a184819812634300a8e778`.

**Result:** the legacy SMP scheduler now maintains a scan cursor per CPU,
preventing a pinned peer from repeatedly resetting another CPU's choice and
starving a ready process. Both status-document conflicts are resolved while
preserving the complete S09 handoff, D6 approval and pending conditions, and
main's merge-hold and coverage checkpoints. Original ustar code and evidence
remain unchanged. Retry bounds, timeouts and capability contracts are retained.

**Evidence:** the final integrated source passes all 15 native SMP profiles,
the standard strict preflight/build/smoke gate, 223 Rust tests, 23 SMP host
tests, 48 volume harness tests, 13 IPC artifact tests and formatting. Local
native execution uses QEMU 10.0.13; the failed CI run used 8.2.2. The old CI
failure was a guest fixture failure, not a timeout. The shared-cursor
starvation counterexample is established; its exact occurrence in the old
run is not proven by that run's limited diagnostics. Full details and raw
evidence: [PR #325 repair](verification/pr325-smp-repair/README.md).

**Source-v3 fingerprint:** `4ed35695957d83b8c3bef5194888f6f4c901fdf2670695fb59a120367423bb13`.

**Progress:** 41/100 → 41/100. No criterion is accepted by this repair.

**Next:** confirm GitHub Actions on the published head, then resume the ordered
S09 work in the preserved checkpoint. This repair does not implement those
follow-up steps or authorize merging the PR.

## Previous checkpoint — PR #325 conflict resolution — 14 November 2026

**Source:** branch `feat/s09-ustar-export`, PR #325 head
`27781abd61971db8d3ae3865f1ca3c61af3b8be6`, integrated with main
`2fffffc9c0416dd66fd0a6adb6457c08225c3d7b`.

**Result:** conflicts in `docs/PROJECT-STATE.md` and `docs/progress.json`
are resolved. The complete S09 handoff below, including the received D6
approval and its pending implementation conditions, is retained alongside
main's PR #316 and design checkpoints. The PR's converter, Rust tests,
specifications and stored evidence are unchanged. No source or workflow
conflict required a manual resolution.

**Evidence on the combined source:**
- `python3 -B -m unittest discover -s tests -p 'test_volume_*.py'`: exit 0,
  48 archive-reader, disk-oracle, runner and harness tests. These tests do not
  execute the Rust ustar converter.
- `python3 tools/progress.py --write`, then `--check`: exit 0; 41/100.
- Byte comparison: all 51 PR-changed files outside the two conflicted documents
  equal the PR head; all 120 main-changed files outside those documents equal
  the integrated main commit. A separate read-only AI review found no blocking
  preservation issue; this is not an independent human audit.
- `git diff --cached --check MERGE_HEAD`: exit 0 for the full PR diff
  against main. The check restricted to the two resolved documents also
  exits 0. Against the old PR head, the unrestricted check exits 2 for
  pre-existing trailing spaces in seven vendored font-license files imported
  unchanged from main.
- Local command logs: `build/pr325-conflict-resolution/` (ignored by Git).

**Execution limits:** `python3 -B tools/preflight.py --strict` returned exit 2:
Rust, Cargo, QEMU and OVMF are unavailable. `python3 -B tools/build.py`
returned exit 1 (`cargo` missing); `python3 -B tools/run.py --smoke` returned
exit 1 (`qemu-system-x86_64` missing). No Rust converter test or native
runtime pass is claimed on the combined source. Existing evidence below
remains bound to its recorded source versions.

**Progress:** 41/100 → 41/100; no criterion or acceptance evidence changes.

**Next:** inspect GitHub Actions on the updated PR head. Resume S09
implementation at the ordered next steps in the preserved S09 checkpoint
below; the conflict resolution does not implement those follow-up steps.

## Previous checkpoint — S09 proposed ustar user export: host-tested converter, AI-review fixes and an unchanged 14/14 volume gate — 14 November 2026

**Source:** branch `feat/s09-ustar-export` from main `7d9498a8` (PR #318, merged by the project owner), draft PR #325 (no auto-merge). Tested commit `7191cd02` (source-v3 `854e4d75f83b18399ec3d4c375a8017719c710ed01ecc918478f412a854f1609`); later commits change documentation and evidence only.

**Done:**
- `volume_core::ustar::from_archive` converts a verified format-v1 archive into a POSIX ustar stream with pax `path` records. It is lossy by design and is not a recovery copy. It refuses three cases:
  - colliding paths;
  - an uncollected object named like a declared collection, also when that collection is empty;
  - a path whose first character is followed by `:`, which Windows reads as a drive, not only for A–Z.
- Spec: [S09-BACKUP-ARCHIVE.md](implementation/S09-BACKUP-ARCHIVE.md), "User export to ustar".
- D6 (common export format) is added to the [decision proposal](implementation/S09-BACKUP-DESTINATION-PROPOSAL.md), and the format stays proposed. No capability, trust boundary or security contract changes.

**Evidence:**
- Host checks:
  - 81 `volume-core` tests pass, including 3 ustar tests. The independent reader is Python's `tarfile`, and GNU tar 1.35 extraction is also checked.
  - clippy, fmt and the `no_std` build pass.
  - Nine converter mutants are killed.
- Gate: local `tools/test_volume.py` run 13 on `7191cd02` exits 0 with 14/14 stages, in 161 s of wall time (QEMU 106.2 s). The archive hash `d75aa5c8…` is unchanged.
- Three AI review runs were made; only the last one completed both lenses with verification, and the final drive-form fix was not reviewed again. Details: [USTAR-20261114.md](verification/s09-archive/USTAR-20261114.md).

**Not run:**
- CI on PR #325 (pending);
- bsdtar or Windows `tar` as readers;
- extraction on Windows or macOS;
- a native stage that writes the export;
- KVM and hardware;
- an independent human audit.

Main at `7d9498a8` was not gate-run by itself; run 13 contains it.

**Decision received on 14 November 2026, not yet recorded in DECISIONS.md or the proposal.** The project owner approved D6(a), POSIX ustar with pax path records, as the initial interoperable S09 user-export format. The conditions are:
- It is a lossy interchange format: not the native Materiaal format and not a recovery backup. The verified archive format stays the recovery format.
- Unsafe or ambiguous cross-platform paths are rejected:
  - Windows alternate-data-stream syntax;
  - reserved device names;
  - invalid characters;
  - trailing dots or spaces;
  - names that collide under case folding or Unicode normalisation.
- Nothing is renamed silently and no overwrite is unintended. Rejected names are reported clearly. A reversible name-mapping mechanism may be proposed separately.
- Documentation states the metadata loss, the empty-collection limits and the compatibility constraints.
- D1–D5 stay undecided. The approval grants no new destination capability, trust boundary or encryption architecture.

The owner also authorised:
- a bounded native ustar-export test stage that uses the existing test-only permissions and fixtures;
- updating the test orchestration and the workflow stage-count expectations, in coordination with the maintenance session on PR #323. A message listing the files was sent; no reply yet.

The workflows currently disagree with the gate: `kvm-pilot.yml` expects 9 volume stage reports and `volume-acceptance.yml` names "9 QEMU runs", while the gate has run 14 stages since #318 and will run 15 with the new stage.

**Open design choice before code: the collision rule.**
- **The constraint.** The volume crate and the portal have no allocator. `core` has case mapping but no normalisation data. Every normalisation or case-fold crate checked needs `alloc`.
- **Options:**
  - (T1) Refuse all non-ASCII names. Sound, but it refuses "Privé" and "Notitie ✓" in the native fixture.
  - (c) Allow only U+0020–007E, U+00A0–017F and U+2700–27BF. These blocks contain no marks, jamo or canonical singletons. Use a lower→upper→lower fold from `core`. That fold adds about 31 KB in a minimal binary, against roughly 17.8 KB of `.text` headroom in the portal, which has not been measured.
  - (T3) A generated table of case- and normalisation-inert code points: 963 ranges on UCD 16.0.0, plus an ASCII fold.
- **Working notes** (ignored by Git): `build/s09-ustar-notes/` in this worktree. `map-api.md` covers the API and reasons, `map-native.md` the native case 12 file map, `map-runner.md` the host runner and `map-workflows.md` the workflow lines.

**Open (S09 stays open):**
- D6 recording, D1–D5;
- a user-chosen target behind its own capability;
- the encrypted NAS/provider variant (B01);
- a user task.

**Next, in order:**
1. Record D6 as `ADR-S09-USTAR-20261114` in `docs/DECISIONS.md`, quoting the conditions above. Mark D6 approved in the proposal, and the spec section as approved rather than proposed.
2. Choose the collision rule. First measure the portal `.text` size with `core` case mapping linked.
3. Implement `ustar::check`, which returns per-name reason bits and writes no output for a refused archive, and make `from_archive` take its result. Add host tests and mutants.
4. Add native case 12, `archive-ustar`:
   - `kernel/Cargo.toml` feature, the case in `kernel/src/m2/m3/volume.rs`, and the portal arm in `sdk/examples/volume-docs/src/app.rs`;
   - `tools/build.py`, `tools/run_volume.py` (a `tarfile` oracle) and the `tools/test_volume.py` PLAN;
   - the stage counts in both workflows, set to 15.
5. Gate run 14 with the fingerprint taken before and after, `capture_volume.py`, an evidence note, then update PR #325.

**Progress:** 41/100 → 41/100 (S09 not accepted).

## Previous checkpoint — Code scanning alert triage — 14 November 2026

**Source:** reviewed main `2eb7b942cac10db727a184819812634300a8e778`;
documentation branch `docs/code-scanning-triage-20261114`.

**Result:** all 23 specified open CodeQL alerts were dismissed in GitHub with
recorded technical reasons. The filter `is:open branch:main` changed from
23 open / 10 closed to **0 open / 33 closed** and displayed
`All alerts are resolved.` The existing ten closed alerts were preserved.

- **Used in tests (14):** #4–#12, #20, #21, #24, #25 and #33.
- **False positive (9):** #14–#17, #23, #26, #27, #31 and #32.
  These cover overwritten output buffers, empty password storage, the
  fast-key-erasure DRBG nonce and guarded live-UEFI output-pointer paths.

**Evidence:** current source, all four pointer dataflows (including all three
macro-mapped paths of #32), alert-specific/group-specific dismissal comments
and the final GitHub list were inspected. The disposition and source hashes
are in [the triage record](verification/code-scanning-triage-20261114.json).
No executable code, capabilities, scan rules or workflows changed.

**Verification limits:** strict preflight exits 2 because Rust/Cargo, QEMU and
OVMF are unavailable; build and smoke exit 1 before native execution. This is
source review and alert-state verification, not a successful native test or
complete security audit. The pointer conclusions retain the documented
trusted-firmware boundary; null/alignment checks alone do not prove arbitrary
pointer validity. Local command logs: `build/code-scanning-triage-20261114/`.

**Progress:** 41/100 → 41/100; no acceptance criterion changes.

**Next:** review the documentation-only draft PR. Alert closure is already
complete and does not depend on merging that record. Future changes to the
reviewed contracts require fresh triage; no merge or auto-merge is enabled.

## Previous checkpoint — PR #302 coverage evidence repair and conflict resolution — 14 November 2026

**Source:** branch `code-coverage-agent/setup-code-coverage-reporting`, PR head
`4c224ead119623b3355f30206612bf6097a4eb42`, integrated with main
`31ccff4983763df0c76583cac1a536cc2a27d9bf`.

**Problem:** CI run `43594581854`, host-quality job `132446258992`, completed
its tests and generated a 2,349,735-byte Rust Cobertura report. The evidence
collector omitted that report because its default per-file limit is 1 MiB,
so the required-evidence step failed. The current experimental SMP job
`132446340235` in run `43594581829` passed all 15 legacy profiles; this repair
adds no SMP test or timing claim.

**Result:** the Rust coverage call explicitly permits reports up to 4 MiB
and requires the exact XML path. Other calls retain the 1 MiB default. The
8 MiB total, fixed 1 MiB receipt reserve, console, preview, file-count and
path/content protections remain unchanged. The status and progress conflicts
retain both PR checkpoints and the main criterion register. No SMP code or
timeout was changed.

**Evidence on the combined source:**
- A regression fixture executes the real collector shell step with a synthetic
  XML of the observed size. Before the repair it fails because the XML is
  omitted; after the repair it passes with complete bytes and a matching hash.
- 34 CI-evidence tests, 25 workflow tests, 22 security-alert tests and 13
  merge-hold tests pass (94 total). The evidence tests also enforce default
  limits, the fixed receipt reserve, invalid-limit rejection and file growth.
- Checksum-verified actionlint 1.7.12, progress write/check and the full diff
  whitespace check against main pass. A separate read-only AI review found
  no blocking issue; this is not an independent human audit.
- Source-bound commands, hashes and the original receipt identity:
  [coverage-size verification](verification/pr302-coverage-size-20261114.json).
  Local logs: `build/pr302-ci-repair/` (ignored by Git).

**Execution limits:** strict preflight exits 2 because Rust, Cargo, QEMU and
OVMF are missing; build exits 1 (`cargo` missing), and smoke exits 1
(`qemu-system-x86_64` missing). The local fixture does not execute GitHub's
expression engine or the external coverage upload. Current-head hosted CI
remains required; earlier SMP evidence is not a native pass for this repair.

**Progress:** 41/100 → 41/100; no criterion or acceptance evidence changes.

**Next:** inspect current-head CI and the coverage-upload jobs on the existing
PR. No merge or auto-merge is authorised by this repair.

## Previous checkpoint — PR #302 coverage conflict resolution — 14 November 2026

**Source:** branch `code-coverage-agent/setup-code-coverage-reporting`; published source `2b08e7ef5d836a9cd786d039da575769d52d962b`. Merge `650f2f661e35acc29a6f6fcf344f0fb16bbc2d4d` integrates PR head `d4a9cb7170e86407509b721630c11a3beb3f68dd` with main `2c72e282ca80fd3dd6bf377b3f71e2eced4a4499` without rewriting either parent. Git tree equality confirms that the published source is identical to locally verified source `175bbac1f3a738128d1e095a16b49b2baf4c9ba8`.

**Result:** the three merge conflicts in the CI workflow, actionlint configuration and evidence-count test are resolved. The 28 main preservation calls and three coverage calls are retained (31 total), together with the security-alerts discovery command, hosted runner configuration and narrowly scoped permission exceptions. The security-alerts contract test explicitly permits the coverage exception while retaining its exact configuration comparison.

**Evidence:** 31 CI-evidence tests, 23 workflow tests and 18 security-alerts tests pass. Checksum-verified actionlint 1.7.12 passes. The initial failing configuration assertion and its successful correction are retained in [the source-bound verification record](verification/pr302-coverage-conflicts-20261114.json); unchanged inputs to previously passing checks were compared before reusing their results.

**Limits:** strict preflight exits 2 because Rust, Cargo, QEMU and OVMF are missing; build and smoke each exit 1 before native execution. Full host-quality, QEMU and GitHub coverage-upload behavior require current-head CI. Historical native evidence is not evidence for this integration.

**Progress:** 41/100 → 41/100; no criterion status changes.

**Next:** evaluate the existing PR's published-head checks and review; resolve any concrete CI failure without relaxing evidence or permission contracts. The PR #316 and design checkpoints below remain separate.

**Base refresh:** main advanced to `5b76934ec3ad7cdad9cbe19f58d7a490a0f99d5e` after the first publication (`25df07f33138dcb24a12ab1c665847d2f7f5867a`). The two new conflicts in this status file and `docs/progress.json` are resolved by preserving both checkpoints and the current main criterion register. PR #316's scale-specific native-window timeout changes are retained. The repeated evidence (31 tests), workflow (23 tests), window-session (28 tests) and actionlint checks all pass; the 18 security-alerts tests retain identical inputs. The verification record includes the integration parents and all 78 checked input hashes.
## Previous checkpoint — PR #321 conflict resolution — 14 November 2026

**Source:** branch `ccr-cf45024e-merge-hold`, PR #321 head
`56dac1707092d6eae79792f92222bd41ebb352ba`, integrated with main
`542a008f12377997b2fc55400b98facb5f5a0f77`.

**Result:** the conflicts in `docs/DECISIONS.md` and `docs/progress.json`
are resolved. Both the SHA-bound merge-hold decision and the independent
native-window deadline decision are retained. The criterion register and evidence
match current main outside the assessment metadata. The merge-hold script,
workflow, tests and explicit merge-approval requirements are unchanged from the
PR head. All other current main changes and checkpoints are preserved.

**Evidence on the combined source:**
- `python3 -B tools/tests/test_merge_hold.py`: exit 0, 13 tests.
- `python3 -B -m unittest discover -s tests -p 'test_ci_workflows.py'`: exit 0, 24 tests.
- `python3 -B -m unittest discover -s tests -p 'test_ci_evidence*.py'`: exit 0, 31 tests.
- `python3 -B -m unittest discover -s tests -p 'test_security_alerts_summary.py'`: exit 0, 22 tests (latest main integration).
- `python3 -B tools/progress.py --write`, then `--check`, and `git diff --check origin/main`: exit 0.

**Execution limits:** `python3 -B tools/preflight.py --strict` returned exit 2:
Rust/Cargo, QEMU and OVMF are unavailable. `python3 -B tools/build.py` returned
exit 1 (`cargo` missing); `python3 -B tools/run.py --smoke` returned exit 1
(`qemu-system-x86_64` missing). No native runtime pass is claimed. The RTK CLI
is unavailable; command output was captured with bounded summaries under the
Ponytail workflow. Local logs are in `/tmp/pr321-checks/`.
The whole-merge `git diff --cached --check` reports inherited whitespace in
design evidence and font licences imported from main; those files remain
unchanged. The PR's delta against main passes the whitespace check.

**Progress:** 41/100 → 41/100; no criterion or acceptance evidence changes.

**Next:** inspect GitHub Actions on the updated PR head. Merging and enabling
auto-merge still require explicit approval from the project owner; no ruleset
change or release of an acceptance hold is part of this conflict resolution.

## Previous checkpoint — PR #316 conflict resolution — 14 November 2026

**Source:** branch `ccr-cf45024e-q0nrg9`, PR #316 head
`915cc4312b29de1bfb28588072bcfa024186314d`, integrated with main
`2c72e282ca80fd3dd6bf377b3f71e2eced4a4499`.

**Result:** the only merge conflict was the assessment in `docs/progress.json`.
The current main criterion register, evidence, design checkpoint and other changes
are preserved. The PR retains the 1800-second default; only the scale-2
clipboard/workspace gate may use 2700 seconds. No source or workflow conflict
required a manual resolution.

**Evidence on the combined source:**
- `python3 -B tools/test_window_session.py`: exit 0, 28 tests.
- `python3 -B -m unittest discover -s tests -p 'test_ci_workflows.py'`: exit 0, 23 tests.
- `python3 -B -m unittest discover -s tests -p 'test_ci_evidence*.py'`: exit 0, 31 tests.
- `python3 tools/progress.py --write`, then `--check`, and `git diff --check`: exit 0.

**Execution limits:** `python3 -B tools/preflight.py --strict` returned exit 2
because the native toolchain is unavailable. `python3 -B tools/build.py` returned
exit 1 (`cargo` missing); `python3 -B tools/run.py --smoke` returned exit 1
(`qemu-system-x86_64` missing). No local native runtime pass is claimed.

**Progress:** 41/100 → 41/100; no criterion or acceptance evidence changes.

**Next:** inspect GitHub Actions on the updated PR head, including both native
window scales, before treating the integrated source as natively verified.

## Previous checkpoint — Design pipeline (Orbitaal UI/UX), paused for a planned reboot — 14 November 2026

**Source:** branch `claude/baryon-os-ui-ux-design-152adb`, draft PR #322 (never merge without the project owner). This section covers the design pipeline only; the S09 checkpoint below belongs to PR #318 and is unchanged apart from its heading.

**Done (in Git):**
- Audit, naming and IA, and three concepts. `ui/design/concepts/{orbitaal,triade,materie}/index.html` are the authoritative visual references and stay read-only. Orbitaal was selected with the Triade and Materie grafts and an 11-item must-fix list ([CONCEPTS.md](design/CONCEPTS.md)).
- Typography review and the `type-1.0` tokens ([TYPOGRAPHY.md](design/TYPOGRAPHY.md)); Inter 4.001 is vendored.
- Wordmark v2, Saira 600 at 125 % width, selected by a pre-registered blind AI review ([logotype review](verification/logotype-review-20261114/README.md), [BRAND.md](design/BRAND.md) §4, `f95bf5b2`). The project owner can redirect it to Inter 700.

**Local, not in Git (unverified):** a writer applying the 82 adversarial typography findings was stopped before its verifier ran. Its edits are uncommitted in the worktree (TYPOGRAPHY.md, the typography review README, `finalist_checks.py`, `finalist-checks.txt`, FONTS.md and `docs/design/README.md`) and backed up in the ignored `build/design-pipeline-checkpoint/`, with the findings list and the workflow scripts. The lead decisions D1–D15 are in `typography-findings-apply-*.js` there. The status they introduce is: a tie under the pre-registered rule; Inter proposed as a judgement; the project owner decides.

**Not done:** the Orbitaal v2 board and the native Inter atlas (both workflows were stopped before writing files); the FONTS.md row for Saira; phases D (design system), E (prototype), F (polish) and G (native slice, QEMU); the PR body refresh.

**Next:**
1. Review the uncommitted diff against D1–D15 and run only the verifier stage on it. Then commit and push, and add the FONTS.md Saira row (`Saira[wdth,wght].ttf`, google/fonts `29b4ec6d`, SHA-256 `9d050fc5…`, `OFL-Saira.txt` `f2665d47…`, wordmark outlines only).
2. Re-run the Orbitaal v2 workflow (`orbitaal-v2-board-*.js`) with a new evidence directory.
3. Re-run the native Inter atlas workflow (`native-inter-atlas-*.js`).

**Progress:** 41/100 → 41/100. Design work accepts no criterion.

## Previous checkpoint — S09 native archive slice: export, restore, damaged-archive refusal, name-conflict restore and a full target pass the local volume gate (14/14), merged as #318 — 13 November 2026

**Source:** branch `feat/s09-native-archive`, draft PR #318 (no auto-merge). Tested commit `e88e0ad5` (source-v3 `a924a051f18bb1044526ba641d58023356e19564b5cd3a68823f90a14a1f69af`, which includes the AI-review fixes); later commits change documentation and evidence only.

**Done:**
- Kernel volume profile cases 7–11 (`test-volume-archive-export|restore|corrupt|conflict|full`). The slot-1 portal alone gets the archive range (device 0, sectors 1000..2040, disjoint from the volume 4..584): READ|WRITE|FLUSH for export, READ only for restore, corrupt and conflict, and READ|WRITE|FLUSH on the first 100 sectors only for the full-target case.
- During export (cases 7 and 11) the volume service is READ-only. Archive I/O is counted per capability object. `ARCHIVE_ESCAPE` counts block objects, nodes and per-process handles, and checks that the service's handle does not resolve to the archive object key. Calls on the portal's own archive object are not counted as app device denials.
- Portal build `volume-app --features archive-portal`; the normal `volume-service` build is unchanged.
- An independent Python reader of format v1 (`tools/volume_archive.py`) plus unit tests, including resealed tamper cases; all 10 reader mutations were killed. `expected_restore` derives the restore end state from the spec rule.
- Five archive runner stages; `tools/test_volume.py` now runs 14 QEMU stages. The conflict stage covers slot and name conflicts, a reused collection, and a collection that keeps another name and whose archived object is restored uncollected. The full-target stage requires `Full`, no flush, `verify` refusal, and an unchanged volume. Three further rules are `volume-core` host tests.
- Decision proposal for the user-chosen destination and its capability: [S09-BACKUP-DESTINATION-PROPOSAL.md](implementation/S09-BACKUP-DESTINATION-PROPOSAL.md). It establishes no contract.

**Evidence:** local `tools/test_volume.py` on `e88e0ad5`: exit 0, `passed=true`, 14/14 stages, 157 s wall time (QEMU 10.2.1 TCG):
- Export: 91 801-byte archive, 180 writes, all archive I/O, 0 service commits.
- Restore on a fresh image holding only the archive range: 5 objects byte-identical.
- One flipped byte: the guest refuses it, the reader refuses it, and the image is unchanged.
- Conflict: restored {1, 2, 5}, conflicts {3, 4}, uncollected {1}; the pre-state is unchanged. The conflict and restore oracles each refuse the other stage's image.
- Full target (100 of the 180 sectors needed): `Full`, archive I/O 4/100/0, the 100 sectors equal the archive's prefix, the reader refuses the cut and the full range, and the volume is unchanged. The full-target and export oracles each refuse the other stage's image.
- Details: [S09 native evidence](verification/s09-archive/NATIVE-20261113.md); design and limits: [S09-BACKUP-ARCHIVE.md](implementation/S09-BACKUP-ARCHIVE.md).
- Also recorded there: two failing intermediate runs (a wrong host generation check, and a broker Busy race fixed by ordering) and the superseded passes of runs 3–9.
- A `native-system` kernel build also passes on this tree; its 2 warnings come from files this branch does not change.

**Not run:** CI volume-acceptance on this head (pending); KVM; hardware; a second attached disk; an independent human audit.

**Open for the project owner (workflow files are not changed here):** `.github/workflows/kvm-pilot.yml` expects 9 volume stage reports and `volume-acceptance.yml` names "9 QEMU runs"; the gate now runs 14 stages, so the KVM pilot's volume job would fail closed on this branch.

**Open (S09 stays open):** a user-chosen target behind its own capability (decision proposal D1–D5 awaits the project owner); documented common export formats; the encrypted NAS/provider variant (proposed to wait for B01); a user task.

**Next:** a decision by the project owner on the destination proposal, and review of PR #318. Without that decision, the remaining S09 work that needs no new trust boundary is a documented common export format, specified and host-tested first.

**Progress:** 41/100 → 41/100 (S09 not accepted).

## Previous checkpoint — Security alert summary and Project #5 access — 11 November 2026

**Source:** branch `ccr-db0981b4-k5rug1` from main
`c520703b17169912691132b15d2306c9a5199de9`; `main` `bf4aa716` merged in on
13 November 2026 without changes to this work.

**Problem:** agent sessions cannot read the backlog's security inputs or
Project #5. GraphQL and organisation `projectsV2` routes are blocked by the
session proxy. Dependabot and code-scanning alerts return "Resource not
accessible by integration". Secret-scanning alerts are blocked by the proxy.
These limits belong to the session platform; repository settings cannot lift
them.

**Route:** GitHub Actions does the work, and a session dispatches the runs and
reads their logs through the GitHub connector.

- Project #5: the project owner configured `BARYON_PROJECTS_TOKEN`. Dry-run
  43117446009 on `c520703` passed: 43 items scanned, 38 fill-only field
  suggestions, 0 changes. This proves GraphQL access with the token.
- Alerts (this change): `.github/workflows/security-alerts.yml` and
  `tools/security_alerts_summary.py` (ADR-CI-SECURITY-ALERTS-20261111). Logs are
  public, so the summary publishes only publicly derivable Dependabot fields and
  aggregate code-scanning counts. Secret scanning stays manual.

**Evidence:**
- 18 local tests pass (`tests/test_security_alerts_summary.py`) on Python
  3.12 and 3.13.
- 21 CI-workflow contract tests pass.
- actionlint 1.7.12 passes over all workflows.
- `progress.py --check` passes.
- Hosted PR run 43118954606 on `4cc4ecd` passed. GitHub accepted the
  `vulnerability-alerts` scope and both lists were read: 0 open Dependabot
  alerts and 26 open code-scanning alerts (CodeQL: 19 critical, 7 high).

**Open:**
- Triage of the 26 code-scanning alerts (13 November 2026): the three
  JavaScript alerts are fixed in draft PR #320; the 23 Rust alerts were
  classified as test fixtures or false positives and await the project owner's
  decision. No alert was dismissed.
- PR #314 merged on 12 November 2026 (`1a3feb92`). Its Project #5 dry-run on
  that commit passed (run 43136541042, `APPLY: false`), followed by two applied
  runs (43136951547, 43137042857); scheduled runs have succeeded since.

**Acceptance:** 41/100 → 41/100; CI and backlog tooling only.

**Next:** the project owner's decision on the proposed classification of the
23 Rust code-scanning alerts; then `python3 tools/progress.py --check`.

## Previous checkpoint — K06 branch documentation ported (merged as #319); old K06 pull requests ready to close — 13 November 2026

**Source:** branch `docs/k06-branch-docs-port` from `main` `c76daf7` (PR #317 squash-merged at 18:25 UTC; all 19
workflow runs on `c76daf7` succeeded). Documentation only: no file in `source_hash()` changes.

**Finding:** the code of the unmerged K06 pull requests #227, #229, #238 and #246 is on `main` through #296; every kernel
feature and `run_smp.py` profile they add exists there. Their documentation and the specifications of #232 never
reached `main`: the bodies of ADR-075 and ADR-077 to ADR-081 (recorded as missing in
`verification/k06-smp-sched/timing-investigation/map/K06A-SPEC.md`), the branch addenda to ADR-074 and ADR-072, the ten
L0 step specifications and 42 branch evidence files.

**Change:**
- [history/k06-branch-prs-2026-11-06/](history/k06-branch-prs-2026-11-06/README.md): the Dutch originals, byte-identical
  (git blob ids in `disposition.json`), and per pull request a documentation patch that reproduces its head exactly
  from its merge base; `disposition.json` records, per changed file, where its content now is.
- `docs/DECISIONS.md`: English ADR-075, ADR-077 to ADR-081 and ADR-083. ADR-083 was ADR-076 on the branches; `main`
  already uses ADR-076 for ACPI S5, and `kernel/src/m2/arch.rs` still cites "ADR-076 GS-1..GS-10" (left unchanged to
  keep the source fingerprint). English branch addenda to ADR-074 and ADR-072; revision note on ADR-024.
- `docs/implementation/k06-steps/`: English L0 step specifications; `docs/implementation/K06-SMP.md`: an English
  section "Branch additions, 6–11 November 2026".

**Not changed:** code, workflows, evidence of the accepted run, scores. Status handoffs, progress assessments and
`tools/auto-loop.sh` of the old branches are superseded and only archived.

**Checks:** `source_hash()` unchanged (`e693759d…`); `progress.py --check` consistent; 111 relative links resolve. The
translations were compared with the Dutch originals by a separate AI fidelity pass (numbers, IDs, paths, backticked
spans, structure); no human review. The historical texts keep branch-era paths and line numbers.

**Next:** after the project owner's approval, merge this pull request and close #227, #229, #232, #238 and #246 with a
reference to the archive; their branches stay in place.

**Progress:** 41/100 → 41/100.

## Previous checkpoint — K06 step 5f accepted: full matrix 43429991481 and the final gate pass on `880984b` — 13 November 2026

**Source:** branch `ccr-5a0d9559-16gxmt`, PR #317 (draft, no auto-merge, the only permitted K06 follow-up PR). Tested commit `880984bb29c316e606490c0fa235b119ed4bb553` (source-v3 `e693759d89705970ecaa9c315b0423261fdc7924235af566beb363419eabd255`). Later commits change verification and documentation files only.

**Run [43429991481](https://github.com/BaryonOS/BaryonOS/actions/runs/43429991481)** (`full_matrix=true`, permitted by the project owner, first attempt, not cancelled, no retry): **accepted.**
- 91 jobs: 86 success, 5 skipped by design, 0 failed. 3 700 of 3 700 guests pass (73 per-case jobs 50/50, ten soak shards, K07 probe); no timing incident.
- Aggregate: both steps succeed, including the source-bound host oracles that failed in run 43403835073.
- Final repository gate: `tools/gate.sh` succeeds (host tests, clippy, fmt, 26 native guests: M2 7, K05 6, K05-SMP 6, K07 2, RTC 5).
- Read-only readback: `verify_artifacts.py` exit 0 (3 700 runs, 87 ZIPs match API digests); `verify_final_gate.py` exit 1 as tested, exit 0 after commit `d0d2e30`, which corrects its stale count of 20 native guests to 26 (the K05-SMP stage added in #296); negative checks still exit 1.
- Margins: `m3-ipc-four` 201.3–224.1 s of 264 s (85 %; AMD EPYC 7763 runner, 158.3 s on an Intel Xeon in the previous run), `m3-ipc-four-single` at most 116.2 s, `m3-load-eight` at most 43.4 of 125 s.
- Evidence: [K06-ACCEPTANCE.md](verification/K06-ACCEPTANCE.md), `verification/k06-smp-sched/acceptance-43429991481.json` and the compact `*-43429991481.*.gz` files; [TIMING-REPAIR.md](verification/k06-smp-sched/TIMING-REPAIR.md) section 7.6.

**Not run:** KVM, physical hardware, an independent human audit. Compact artifacts omit executable and firmware bytes.

**Open risk:** the IPC margin depends on the hosted CPU model; 85 % of the 264 s bound is the closest observed.

**Next:** review and merge of PR #317 by the project owner (draft, no auto-merge); then the next open criterion on the critical path.

**Progress:** 39/100 → 41/100 (K06, 2 points).

## Previous checkpoint — K06 step 5f: full matrix 43403835073 passes every guest but is rejected on a stale host oracle; repaired; a new matrix needs permission — 13 November 2026

**Source:** branch `ccr-5a0d9559-16gxmt`, PR #317 (draft, no auto-merge, the only permitted K06 follow-up PR). Tested commit `c95d1d2` (source-v3 `e693759d89705970ecaa9c315b0423261fdc7924235af566beb363419eabd255`, identical to the ADR-082 candidate `4eb18b1`). Repair commit `790e122` touches only `tests/`, outside the source fingerprint; later commits change documentation and evidence only.

**Run [43403835073](https://github.com/BaryonOS/BaryonOS/actions/runs/43403835073)** (`full_matrix=true`, permitted by the project owner, first attempt, not cancelled, no retry): **rejected.**
- 3 700 of 3 700 guests pass: 73 per-case jobs 50/50, ten soak shards, K07 probe. No timing incident. The aggregate's 50/50 step passes (74 cases, 3 700 guest runs, one source hash). `verify_artifacts.py` exits 0 on the 85 downloaded, digest-checked artifacts.
- The aggregate's host-oracle step fails: `tests/test_qemu_smoke_gate.py` expected the gate sequence without the `k05-smp` stage that `tools/qemu-smoke-test.sh` runs since #296 (and `verify_final_gate.py` requires). `tools/tests` 317 OK. The final repository gate is skipped, so acceptance is not reached.
- Classification: test-harness oracle defect; not a kernel defect, not a runner fault. The test runs only in the aggregate step, which no earlier matrix reached.
- Margins: `m3-ipc-four` at most 158.3 s per boot (bound 264 s), `m3-ipc-four-single` at most 110.7 s, `m3-load-eight` at most 47.6 of 125 s.
- Evidence: `verification/k06-smp-sched/incident-43403835073.json`, `matrix-report-43403835073.json.gz`, `host-oracles-43403835073.log.gz`, `verify-artifacts-43403835073.json.gz`; [TIMING-REPAIR.md](verification/k06-smp-sched/TIMING-REPAIR.md) section 7.5.

**Repair `790e122`:** the oracle requires the `k05-smp` call and five isolated build directories (tightened; gate script unchanged). Local after the repair: `tests/test_qemu_smoke_gate.py` 4 OK, `tools/tests` 317 OK (after `cargo +1.90.0 fetch --locked`), PyYAML 6.0.3, source hash unchanged.

**Not run:** the real final repository gate on this source (only the diagnostic rehearsal in run 43352859422); `verify_final_gate.py`; KVM or hardware.

**Blocker:** acceptance needs one new full matrix on a head that contains `790e122`; the earlier permission covered exactly one matrix. Pass probability of a repeat (Jeffreys point estimate / 95 % lower bound): about 87 % / 45 % on section 7.4's basis extended by this run (about 13 790 clean guests); about 72 % / 6 % from this source's own 3 940 hosted guests alone (TIMING-REPAIR.md 7.5).

**Next:** on the project owner's permission, dispatch `native-smp.yml` with `full_matrix=true` on the PR head; read every failed job; no selective retries. On a pass of all 74 cases 50/50, the soaks, K07, the aggregate and the final gate, run `verify_final_gate.py` and record acceptance (progress 39 → 41) in PR #317.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f: ADR-082 D1–D5 implemented and verified; GO for one full matrix, pending the project owner's permission — 13 November 2026

**Source:** branch `ccr-5a0d9559-16gxmt`, PR #317 (draft, no auto-merge, the only permitted K06 follow-up PR). Candidate source `4eb18b1`; later commits change documentation and evidence only.

**Decision (project owner, 13 November 2026):** D1–D5 of ADR-082 approved in a stated direction, on the condition that every correctness and security invariant stays intact. Implemented as recorded in ADR-082 ("Decision of 13 November 2026 and its implementation") and [TIMING-REPAIR.md](verification/k06-smp-sched/TIMING-REPAIR.md) section 7:
- D1/D2: per-CPU single-writer progress; 2 s (sync) and 500 ms (scratch) without own progress are fatal in the guest, with caps of 20 s and 5 s. The oracle judges 2 s and 500 ms on every case except `eight`, `nine-capacity`, `m3-eight`, `m3-migrate-eight`, `m3-load-eight` (fixed list). The performance check of eight contending CPUs against those limits now needs an environment with enough dedicated cores, or KVM/hardware (H06).
- D3: witness gaps closed (entry stamp before the LAPIC read, halt stamp before `sti`, AP wakes); verdict = median without host-charged periods within 1 % on both sides, majority bound of 10 % host credit, oracle recheck of the judged median.
- D4 unchanged; D5 `m3-load` host watchdog 125 s.
- Defect repair outside D1–D5: the ICR exchange's per-acknowledgement bound was 65 536 PAUSEs and failed a healthy local `eight` boot; now 2 s of TSC.
- Review items C7, C9, C11, F02, F08, F11 fixed; C8 and F14 not blockers (reasons in TIMING-REPAIR.md section 4). Two AI reviews of the implementation found five further items (K1, K2, F1–F3), all fixed.
- New fixtures `scratch-stall`, `scratch-slow`, `clock-other-cpu`; matrix 74 × 50 (3 700 guests).

**Evidence (diagnostic, not acceptance):**
- Hosted run [43352859422](https://github.com/BaryonOS/BaryonOS/actions/runs/43352859422) on `4eb18b1` (QEMU 10.2.1, matrix runner, 20 boots per case): 240/240 boots of twelve cases (four, eight, nine-capacity, m3-eight, m3-migrate-eight, m3-load-two, m3-load-eight, m3-ipc-four and the fixtures scratch-stall, scratch-slow, clock-other-cpu, icr-race-control); judged waits at most 3.3 % of their limits, lock waits at most 26 of 400 ms, no CPU without own progress for more than 9 ms; judged clock median −0.16 … −0.01 % while two raw medians reached +1.37 %; m3-load-eight 47.3 of 125 s, m3-ipc-four 198.7–211.8 s; gate rehearsal success. Rows: `repair/adr082-hosted-boots.tsv`.
- PR run [43353618663](https://github.com/BaryonOS/BaryonOS/actions/runs/43353618663) on `3dbc62c` (same source): `native-smp` success.
- Local, QEMU 8.2.2: 69 boots, 68 passed (the failure is the ICR loop count, repaired); 3-CPU overcommit trials pass. `tools/tests` 317 OK, `tests/test_ci_*` OK, `cargo test -p boot-protocol -p smp-lock` OK, fmt and clippy clean, `tools/preflight.py` complete.

**GO/NO-GO:** GO for one full `native-smp.yml` matrix (`full_matrix=true`) on the candidate, **only after the project owner's explicit permission**. Every known failure mechanism is removed by construction or bounded with a measured hosted margin; every negative fixture still stops on its own marker. Pass probability: point estimate about 80–85 % for 3 700 guests, 95 % lower bound about 30 %; 99 % is not demonstrable by sampling (about one million clean boots would be needed). Residual risks: unknown rare classes; the soak watchdog (612 of 660 s, 600 s of it fixed); the documentary 264 s IPC bound of ADR-081 (211.8 s, 80 % used); DG-1 400 ms lock waits (hosted maximum 26 ms).

**Not run:** any acceptance matrix, soak or final gate on this source; KVM or hardware; the five overcommitted cases on an environment that can judge their performance limits.

**Next:** on permission, dispatch `native-smp.yml` with `full_matrix=true` on the PR head; read every failed job; no selective retries. On a pass of all 74 cases 50/50, the soaks, K07, the aggregate and the final gate, record acceptance (progress 39 → 41) in PR #317.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f: timing repair measured; NO-GO for a full matrix; decisions D1–D5 await the project owner — 12 November 2026

**Source:** branch `ccr-5a0d9559-16gxmt`, PR #317 (draft, no auto-merge, the only permitted K06 follow-up PR). Kernel and tool sources are those of `4616fb3`; the commit carrying this entry adds documentation and diagnostic evidence only.

**Verdict:** NO-GO for a full `native-smp.yml` acceptance matrix. None was started; no soak and no final gate ran. K06 step 5f remains unaccepted. The report is [TIMING-REPAIR.md](verification/k06-smp-sched/TIMING-REPAIR.md); the decision record is ADR-082 (implemented part, plus five requested decisions that are not in force).

**In the source, with every acceptance limit unchanged:** margin records for every bounded wait (`SMP:MARGIN`, no verdict); the sync wait with a liveness check (`SMP:SYNC:STALLED` after 2 s without progress, `SMP:SYNC:TIMEOUT` at a 20 s cap) and a mandatory `SMP:SYNC:WAIT_MS=:STALL_MS=` line, which the oracle rejects at 2 000 ms or more on every profile; PIT edge accounting in shadow mode (`SMP:CLOCK:EDGES`; the verdict stays the raw median within 1 %); negative fixtures `sync-stall`, `sync-slow`, `sync-lost-update`, `clock-masked`, `clock-divisor` (matrix 71 × 50); the `margin_diagnostic` dispatch input of `native-smp.yml`.

**Evidence (diagnostic, not acceptance):**
- Hosted run [43286858831](https://github.com/BaryonOS/BaryonOS/actions/runs/43286858831) on `cc1043f` (QEMU 10.2.1, matrix runner): 250/250 boots of five cases pass under the unchanged rules. Closest margins: scratch 263/500 ms, sync 901/2 000 ms, `m3-load-eight` 48.3/60 s host watchdog. 59 boots lost PIT periods (at most +0.55 %). The gate rehearsal passed every executed stage.
- Local, QEMU 8.2.2: 518 boots in `timing-investigation/repair/boots.tsv`. All local failures on 4 host CPUs are the unchanged 1 % clock rule or the `SMP:TIMER:RATIO` band. Interleaved base against final source: 36/40 and 38/40, no visible cost of the instrumentation. The reports behind the table and the measurement scripts are in `timing-investigation/repair/raw-reports.tar.gz`.
- `4616fb3`, one boot of twelve cases: six regular cases pass, six negative cases end with their markers.
- Pull-request checks on `cbaf6c2` (documentation on top of `4616fb3`): 49 passed, 8 skipped (the acceptance and diagnostic jobs, which do not run on a pull-request event), none failed. The pull-request job `native-smp` ([run 43302817750](https://github.com/BaryonOS/BaryonOS/actions/runs/43302817750)) runs on `ubuntu-24.04` with machine type `pc-q35-8.2`, so it is no evidence for the matrix runner (`ubuntu-26.04`, QEMU 10.2.1).

**Why NO-GO:** the unchanged contract failed five guests in three full matrices (about 19 % pass probability, 95 % interval 2–58 %), and its mechanisms are still in place. A 99 % pass probability cannot be demonstrated by sampling (about 1.06 million failure-free boots would be needed). After D1–D3 the estimate is 35 % to 85–90 %, depending on whether further rare mechanisms exist.

**Decisions requested from the project owner (ADR-082):** D1 sync wait on guests with more vCPUs than runner CPUs (recommended: liveness only on the five listed cases, 2 s elsewhere); D2 the same for the scratch phase, after a per-CPU progress counter and two negative cases; D3 clock median without host-charged periods, with a bound on the host share; D4 no change to the `SMP:TIMER:RATIO` band; D5 host watchdog of the `m3-load` cases 60 s → 120 s.

*Update of 10 December 2026 (project owner, [issue 503, comment 7582382848](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7582382848)): no longer open. The project owner decided D1–D5 of ADR-082 on 13 November 2026; see the checkpoint "K06 step 5f: ADR-082 D1–D5 implemented and verified" above.*

**Open review items:** C7, C8, C9, C11, F02 (remaining witness gaps), F08, F11 and F14 in section 4 of TIMING-REPAIR.md.

**Executed on `4616fb3` (local, 4 host CPUs, QEMU 8.2.2, `NOS_QEMU_MACHINE=pc-q35-8.2`), every command exit 0:** `cargo fmt --all -- --check`; `cargo clippy --locked -p boot-protocol -p smp-lock --all-targets -- -D warnings`; `cargo test --locked -p boot-protocol -p smp-lock` (432 s); the Python list of the `host-quality` job (`tools/tests`: 313 tests); `tools/build.py` and `tools/run_smp.py --case` for `four`, `eight`, `nine-capacity`, `one`, `two-single`, `m3-two`, `lock-stuck`, `sync-stall`, `sync-slow`, `sync-lost-update`, `clock-masked`, `clock-divisor`. Summary: `timing-investigation/repair/final-verification.txt`. `python3 tools/progress.py --check`: exit 0.

**Not run:** any acceptance matrix, soak or final gate; the matrix runner (QEMU 10.2.1) on `4616fb3` (the hosted series ran on `cc1043f`); 50/50 of any negative fixture; KVM or hardware.

**Next:** wait for the decision on D1–D5 and on the GO/NO-GO report. If approved: implement the approved parts with their negative cases, run one hosted `margin_diagnostic` over all 71 cases, then ask for approval of one full matrix. Do not start a full matrix without explicit approval.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f: structural timing repair assigned; mapping and first instrumentation steps — 12 November 2026

**Source:** branch `ccr-5a0d9559-16gxmt`, PR #317 (draft, no auto-merge, the only permitted K06 follow-up PR). Kernel and tool sources are still those of `2543861`; every later commit, this one included, is documentation or diagnostic evidence.

**Assignment (project owner, 12 November 2026):** resolve the timing fragility of the K06 acceptance fixture structurally inside PR #317, beyond the three observed incidents. Implementation is permitted as long as safety invariants and functional correctness are preserved; ADR-082 is a starting point, not a mandatory design. Deadlocks, lost updates, lock violations and missing progress stay fatal; every wait keeps a checkable bound; overruns are not hidden; liveness and performance are checked separately; clock precision must not pass through a weaker method. Normative limits (scratch 500 ms, clock 1 %) change only with the project owner's explicit approval. A GO/NO-GO verification report comes first: **no full matrix before the project owner has reviewed that report and given explicit permission.** No selective retries, no second PR, no auto-merge.

**State:** no source change and no native boot since the investigation. A read-only mapping of every wall-clock limit (kernel fixture, oracle, workflow, specifications, emulator semantics, hosted margins) was started in the working session and stopped at a usage limit after one of seven reports. What exists is stored as working notes, not acceptance evidence, in [timing-investigation/map/](verification/k06-smp-sched/timing-investigation/map/README.md): the normative map (`K06A-SPEC.md`, complete), an inventory table of the kernel limits without its report (`K06A-SITES.tsv`, treat as incomplete) and the hosted margin tables. Still to map: oracle and workflow, clock path and emulator semantics, lock handoff and liveness, quantitative analysis, completeness review. Confirmed in source at `ec9a8b8`:
- `tools/run_smp.py` `evaluate()` compares the normalised serial tail with an exact expected sequence, so a new margin line must be parsed and removed by the oracle. `deadline_margins` already records `bsp_idle_wake`, `remote_kill_ack`, `kernel_lock_wait` and `kernel_lock_deferred`.
- `kernel/src/m2/smp.rs` has 40 `within_ms` call sites (the count of 41 in TIMING-INVESTIGATION.md includes the definition; to be corrected there), the unnamed 2 s sync wait, and two further bounded-wait helpers on the TSC, `within_tsc` and `idle_until`.
- PIT channel 0 is programmed as a rate generator (control word `0x34`, divisor 1193, `smp.rs:2634`), so its count can be latched to place an IRQ0 inside its period.
- `native-smp.yml` offers only the `full_matrix` and `clock_diagnostic` dispatch inputs; a targeted hosted run of chosen cases needs a new diagnostic input.

**Intermediate step, 12 November 2026 (not accepted, no acceptance evidence):** first source change of the repair. (1) Spec 09-5f AC-3 margin logging: `within_ms`, `within_tsc`, `idle_until`, every contended `IrqLock` wait (DG-1 limit) and every shootdown generation record the largest part of their limit that a boot used; the BSP prints `SMP:MARGIN:<WAIT|STALL|LOCK|ROUND>:<id>:<used>/<limit>` once after the self-tests and `tools/run_smp.py` moves the lines into `deadline_margins` (`id` is the source line of the wait in `kernel/src/m2/smp.rs`, or the lock level). (2) The sync stress wait, which has no normative value, is now the named `SYNC_MS` (2 s, unchanged) under a progress rule: the shared counter and the serial fixture lines must advance within every `STALL_MS` (1 s) and the wait ends after at most ten times its limit; a stall is `SMP:SYNC:STALLED`, the cap `SMP:SYNC:TIMEOUT`, and all exact end checks are unchanged. The oracle rejects a wait above its limit unless the host cannot run the guest in parallel (multi-thread TCG with more vCPUs than host CPUs). Scratch (500 ms) and the clock verdict (1 %) are **unchanged**; changing either is a contract decision for the project owner. Executed locally (QEMU 8.2.2, 4 CPUs): `python3 -B -m unittest discover -s tools/tests -q` 311 OK; one boot each of `four`, `eight`, `nine-capacity` passes. `STALL_MS` and the cap are provisional until the ranking series below; ADR-082 is not yet rewritten.

**Second intermediate step, 12 November 2026 (not accepted, no acceptance evidence; every verdict unchanged):** (1) Clock edge accounting in shadow mode. After every wake of the idle precision phase the BSP reads the PIC's pending IRQ0 and latches PIT channel 0, which places the wake on the PIT's own period grid; `smp_lock::clock::Edges` (host-tested) books each period as counted, pending, lost or late, and charges a lost edge to the host only when one IRQ0 woke the sample and both spans around its halt stayed under a quarter period. Every boot prints `SMP:CLOCK:EDGES:TICKS=..:LOST=..:HOST=..:EXTRA=..:SPAN_US=..:US=..:OWN_US=..`; the verdict is still the raw median within 1 %. A latch count outside `1..=PIT_DIVISOR` is fatal (`SMP_CLOCK_PIT_COUNT`). (2) Five negative cases with their own markers: `sync-stall`, `sync-slow`, `sync-lost-update`, `clock-masked`, `clock-divisor`; the matrix definition becomes 71x50 (3 550 guests), not run. (3) Workflow input `margin_diagnostic` boots chosen cases on the matrix runner for their margins under a non-acceptance artifact name and rehearses `tools/gate.sh` on the final-gate runner, which no rejected matrix ever reached; every acceptance job is excluded in that mode. (4) The oracle keeps `guest_waits` and `clock_edges` per boot. Executed locally (QEMU 8.2.2, 4 CPUs): `python3 -B -m unittest discover -s tools/tests -q` 312 OK; `tests/test_ci_workflows.py` 23 OK; `cargo test --locked -p smp-lock` 36 passed before the last accounting change and its four `clock::` tests after it; `cargo fmt --all -- --check` and `cargo clippy --locked -p smp-lock --all-targets -- -D warnings` clean; each new negative case stopped on its own marker once (`clock-masked` on the final source, the other four before the last two-line accounting change); `four` passed once and failed once with `SMP_CLOCK_DRIFT` (raw median +1.15 %) while all 59 lost edges were booked on the host and the median without them was 0.06 % below nominal ([`repair/local-first-boots.txt`](verification/k06-smp-sched/timing-investigation/repair/local-first-boots.txt)). Series A on the previous commit (30/30 `eight`, 26/30 `nine-capacity`, 19/20 `four`; all failures but one are the unchanged clock rule) is summarised in the GO/NO-GO report that follows. **Not run:** the full matrix, the hosted diagnostic, the kernel gate `tools/gate.sh`. Separate finding: `native-window-session (2)` exceeded its 1 800 s host deadline on this PR for the docs-only head `ab4a857` and for `ed05150`, and passed for `2543861` and `1bb2d21`; the SMP change is not compiled into that image (`native-smp` is not among its features).

**Hosted margins of run 43187501026 (76 artifacts, 3 301 boots; extracted by a subagent, not yet recomputed independently; tables in the map directory):** three failed boots, none timed out. Soak boots take 610–612 s of the 660 s watchdog (600 s of that is the fixed load phase); `m3-load-eight` up to 47.3 s of 60 s; every case outside the load and soak families stays at or below 0.41 of its watchdog. `SMP:TIMER:RATIO` 62 527–65 138 inside 50 000–75 000; `SMP:FAIR` wait at most 23 ms of 400 ms; `SMP:IDLE:WAKE_US` at most 262.

**Planned order (design not decided; every contract change needs approval):** (1) finish the inventory and have the design attacked; (2) margin instrumentation for every limit (spec 09-5f AC-3) and a ranking under controlled oversubscription (8 and 9 vCPUs on 4 host CPUs, 4 on 2); (3) progress-bounded liveness where the ranking shows exposure, and a clock measurement that checks the programmed period on every tick and counts lost edges separately; (4) negative cases with oracle and host tests; (5) local series and a targeted hosted run on QEMU 10.2.1; (6) documentation and the GO/NO-GO report.

**Limit to state in that report:** a 99 % pass probability for about 3 300 guests implies a per-guest failure probability near 3 × 10⁻⁶, which boot sampling cannot demonstrate directly; the argument has to rest on removed mechanisms and on margins measured under harsher conditions than the hosted runner.

**Not run:** clippy; any native boot; anything on the hosted runner.

**Next:** build the stock image (`NOS_QEMU_MACHINE=pc-q35-8.2`, build directory inside the checkout, `python3 -B tools/build.py --kernel-feature native-smp`), add the margin instrumentation, and run the ranking series with [`timing.py`](verification/k06-smp-sched/timing-investigation/timing.py), one series at a time.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f: run 43187501026 rejected; timing investigation and ADR-082 proposal — 12 November 2026

**Source:** branch `ccr-5a0d9559-16gxmt`, PR #317 (draft, no auto-merge, the only permitted K06 follow-up PR). Tested kernel and tool sources are those of `2543861`; the commit carrying this entry adds documentation and diagnostic evidence only.

**Run [43187501026](https://github.com/BaryonOS/BaryonOS/actions/runs/43187501026) on `2543861` (rejected, not cancelled, not retried):** final state 81 jobs: 74 passed, three failed (two case shards and the aggregate), four skipped including the final gate; receipt [incident-43187501026.json](verification/k06-smp-sched/incident-43187501026.json). `nine-capacity` r029: `SMP:SYNC:TIMEOUT:DONE=0:TOTAL=157489` (2 s wait). `m3-load-two` r003 and r006: idle `SMP_CLOCK_DRIFT` (+1.08 %, +1.27 %) with two guest vCPUs on a four-vCPU runner. `eight`, `resched-deaf`, `quarantine-sched-busy` and all soak shards pass 50/50. Both IPC cases pass inside the 264 s bound, but about 1.7 times slower than in run 43125206729 (at most 208.7 s and 144.2 s per boot). Separately, `native-window-session (2)` on `ab4a857` hit its shared 1800 s deadline (docs-only commit; not rerun). Details: [evidence README](verification/k06-smp-sched/README.md).

**Investigation (project owner's instruction; diagnostic, QEMU 8.2.2, 4 host CPUs, not acceptance):** [TIMING-INVESTIGATION.md](verification/k06-smp-sched/TIMING-INVESTIGATION.md). 143 boots at 4, 8 and 9 guest vCPUs on 4 and 2 host CPUs. No kernel or synchronisation defect demonstrated: exact totals in every completed boot, progress in every 50 ms window of 24 traced boots. Sync and scratch tails appear only when the guest oversubscribes the host (FIFO ticket-lock handoff to a descheduled vCPU thread); idle clock drift is one-sided and also occurs without oversubscription (lost PIT edges in QEMU).

**Open decision:** ADR-082 in [DECISIONS.md](DECISIONS.md) is a proposal with three parts (AC-3 margin logging; progress-bounded liveness with a hard cap and a separate performance gate; one-sided clock precision) and ten negative regression cases. **Nothing is implemented and no deadline or contract is changed** until the project owner decides per part.

*Update of 10 December 2026 (project owner, [issue 503, comment 7582382848](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7582382848)): no longer open. The project owner decided D1–D5 of ADR-082 on 13 November 2026; see the checkpoint "K06 step 5f: ADR-082 D1–D5 implemented and verified" above.*

**Not done:** hosted distributions; any measurement on QEMU 10.2.1; implementation of any ADR-082 part.

**Next:** after the project owner's decision on ADR-082, implement the approved parts with their negative cases, verify with targeted series, and only then dispatch one full matrix (`native-smp.yml`, `full_matrix=true`). Do not start another full matrix before that, and do not merge PR #317.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f: run 43125206729 rejected; IQ-3 scheduler settle — 12 November 2026

**Source:** branch `ccr-5a0d9559-16gxmt` (follow-up PR to #296, approved by Simon), based on main `49f80b1`. PR #296 was squash-merged as `4e8e235` at 00:15 UTC while its full matrix was still running (probably auto-merge after the last review thread was resolved); the merged tree equals the tested `95bdf4c`. That merge does **not** accept K06 step 5f.

**Run [43125206729](https://github.com/BaryonOS/BaryonOS/actions/runs/43125206729) on `95bdf4c` (rejected):** 73 of 80 jobs pass; every soak (idle clock check included), K07, `quarantine-lock-pending` and both IPC cases under the 660 s watchdog pass. Receipt: [incident-43125206729.json](verification/k06-smp-sched/incident-43125206729.json).
- `resched-deaf` r020: after the expected kill timeout, healthy AP1 was inside its RUNQ tick when IQ-3 checked it → correct fail-closed `LOCK_HELD:40:CPU=1`. **Fix (Simon's choice):** `quarantine_all` first stops a running scheduler phase and waits ≤ 200 ms until every AP is home lock-free (`settle_scheduler`); deaf APs are checked as before. New deterministic case `quarantine-sched-busy` (AP1 holds RUNQ until STOP); matrix 66 × 50.
- `eight` r050: `SMP:SCRATCH:TIMEOUT` (500 ms, 8 vCPUs on 4 host vCPUs). Local diagnostic: same heavy tail with and without transit tracking. **Decision (Simon):** code and deadline unchanged; rerun.

**Executed locally (QEMU 8.2.2, 4 CPUs; not acceptance):** host oracle tests (`test_smp_serial`, `test_smp_acceptance`, 44); `quarantine-sched-busy` passes, and its mutant without `settle_scheduler` stops with `LOCK_HELD:40:CPU=1`; further fixture regressions are listed in the follow-up PR.

**Next:** dispatch `native-smp.yml` (`full_matrix=true`) on the follow-up head; all 66 cases 50/50, 50 soaks, K07, aggregate and final gate (with `k05-smp`) must pass; then record acceptance (progress 39 → 41) in the same follow-up PR and merge it.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f review findings fixed; full matrix pending — 12 November 2026

**Source:** branch `codex/k06-5f-complete-20261109` (PR #296); the commit carrying this entry holds the fixes. Decision and limits: [DECISIONS.md](DECISIONS.md), "review findings closed before acceptance". Run 43118230329 on `ae3e985` was cancelled because the fixes change kernel and tool sources; its 25 completed cases (50/50 each) and the K07 probe are diagnostics only ([receipt](verification/k06-smp-sched/cancelled-43118230329.json)).

**Fixes (scope verified against `docs/k06-step-specs`):**
- **(c) IQ-3 transitional locks:** `CpuLocal.transit` records the `IrqLock::id()` from before the ticket until the owner is published, and from clearing the owner until the ticket is released; `held_by()` stops on owner or transit for `KERNEL`/`ASPACE`/`RUNQ`/`SHOOTDOWN`. New negative case `quarantine-lock-pending`; the matrix is now 65×50 (3 250 guests).
- **(b) DG-2 harness:** the `!` terminal fallback is accepted by the harness verdict as by the oracle; other `!` lines and artifact-binding failures still fail (new host test, mutation-checked).
- **(d) K05 on four vCPUs:** explicit profile `native-smp-supervisor` plus five test variants; `run_supervisor.py --smp`; final-gate stage `k05-smp`. On SMP, `WAIT_IDLE_IRQS` counts BSP IRQ0s during idle, as on one CPU.
- **(e) Recovery from idle:** `smp_idle()` dispatches a pending recovery even with an empty run queue.

**Executed locally (QEMU 8.2.2, 4 CPUs; not acceptance):** `tools/tests` 310, `test_ci_workflows` 21, `cargo test -p smp-lock` 33, `fmt`; one boot each of `quarantine-lock-pending` and `quarantine-lock-held` (both `LOCK_HELD:10:CPU=2`), `spin-irq-off`, `ap-ipi-deaf`, `ap-shootdown-deaf`, `ap-timer-dead`, `resched-deaf`, `proc-shootdown-deaf`, `bsp-spin-irq-off`, `lock-stuck`, `native-smp` (6 cases), `m3-recovery-four`, `m3-kill-four`, `m3-ipc-four`, `m3-ipc-four-single`; `test_supervisor.py` 6/6 on one CPU and `test_supervisor.py --smp` 6/6 on four vCPUs (`SMP_HOMES` 6, 6, 6, 6, 15, 2; `wait` 83 idle IRQ0 ≤ 88 ticks). A first level-based version of (c) turned `spin-irq-off` into a false `LOCK_HELD` and was replaced.

**Next:** full `native-smp.yml` dispatch (`full_matrix=true`) on this head; all 65 cases 50/50, 50 soaks, K07, aggregate and final gate (now including `k05-smp`) must pass; then resolve the review threads and merge PR #296.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f run 43057843393, main merge and IPC watchdog — 11 November 2026

**Source:** branch `codex/k06-5f-complete-20261109` (PR #296). Merge commit `24d0d09a` brings in main `c520703b`, including the #307 squash `aeaf3cb7`; `.github/actions/setup-qemu` is byte-identical to main, so the signed QEMU/OVMF package bundle stays the install path. The merge conflicted only in this file and `docs/progress.json`. Kernel, tools and workflows are unchanged on this branch since `e398039e`.

**Run [43057843393](https://github.com/BaryonOS/BaryonOS/actions/runs/43057843393) on `e398039e` (rejected):** 72 of 79 jobs pass, the aggregate fails and the final gate is skipped. Details, artifact IDs and ZIP digests are in [the incident receipt](verification/k06-smp-sched/incident-43057843393.json).

- **Soak shard 9, iteration 5:** `SMP_CLOCK_DRIFT` in the idle precision phase (all APs halted). Five segments of exactly 1000 IRQ0, median 1 010 389 µs against 999 847 µs (1.05%, limit 1%). The other 49 soaks and every other case pass the same check. This matches the lost-edge mechanism in [CLOCK-INVESTIGATION.md](verification/k06-smp-sched/CLOCK-INVESTIGATION.md); no guest defect is demonstrated, so the kernel is unchanged. One failure in roughly 3 200 idle checks can recur in a new 64×50 run.
- **`m3-ipc-four`: 0/50**, each repetition stopped by the 180 s watchdog after `SMP:M3:GO`, with no FAIL marker. `m3-ipc-four-single` passes 50/50 at 71–84 s per boot.

**IPC diagnosis (local, QEMU 8.2.2, not acceptance):** multi-thread TCG takes 116 s on 4 host CPUs, 130 s on 3 and 327 s on 2 (`taskset`); single-thread TCG takes 103–109 s on 2 or 4. Uncommitted counters show the unchanged oracle passing with zero wait timeouts. The IPC phase runs at about one round per scheduler tick on 4 CPUs and 0.37 on 2; most time goes to endpoints that a tick preempts and requeues behind three CPU-bound canaries. Giving the canary PAUSE hint on one pass in 64 instead of every pass made the 2-CPU run slower (432 s) and was discarded. No kernel defect is demonstrated. The 180 s watchdog (ADR-081 R3-5: at least 2.5 times the measured time) was derived from 71.8 s on a faster host and is below the completion time on the hosted 4-vCPU runner.

**Decision (Simon, 11 November 2026):** `IPC_TIMEOUT_S` 180 → 660 s (`tools/run_smp.py`, ADR-081 R3-5 addendum 2 in [DECISIONS.md](DECISIONS.md)). The 2.5× rule stays: a hosted per-boot time above 264 s for `m3-ipc-four` keeps K06 open. The idle clock flake gets no code change; the next full run starts from zero and a recurrence rejects it. Rounds, oracle, FAIR limits, guest deadlines, `GUEST_TIMEOUT_S` and the 1% clock limit are unchanged.

**Executed:** merge and conflict resolution; the local runs above; after the decision `tools/tests` (309) and `tests/test_ci_workflows.py` pass, and one native `m3-ipc-four` boot passes in 108.6 s with `timeout_s` 660 (local QEMU 8.2.2, 4 CPUs, not acceptance); `python3 tools/progress.py --write` and `--check`. Pending at this checkpoint: the full 64×50 matrix dispatch on this commit, K07, the aggregate and `tools/gate.sh`.

**Next:** dispatch `native-smp.yml` with `full_matrix=true` on this head; read every failed job; record the hosted `m3-ipc-four` per-boot times against the 264 s bound; merge PR #296 only after the matrix, aggregate and final gate pass.

**Progress:** 39/100 → 39/100.

## Previous checkpoint — K06 step 5f clock check redesign — 11 November 2026

**Source:** branch `codex/k06-5f-complete-20261109` (PR #296), on top of `9698c379`. The commit that carries this entry holds the change; the full-matrix dispatch is recorded in the PR.

**Decision:** Simon chose to redesign the clock measurement instead of a paid 8-vCPU runner (option b below). The decision and its limits are in [DECISIONS.md](DECISIONS.md), "clock check split into idle precision and load progress". The 1% check is relaxed under load by decision; the hosted drift is not fixed. `clock()` in `kernel/src/m2/smp.rs` now runs two phases. First, with all APs halted, the existing 5-segment median must stay within 1% of the PIT period. Then every AP spins, and the idle BSP must count `CLOCK_SEGMENT` more IRQ0s before a 4× deadline; every AP must show work. Markers, the 1% limit, the repetitions and ADR-053 (no synthesized ticks) are unchanged.

**Local evidence (QEMU 10.2.1, TCG, not acceptance):** `tools/run_smp.py --repeat 5`, QEMU confined with `taskset`. The old check failed 0/5 on the same CPU counts:

| Case | Host CPUs | Result |
|---|---|---|
| `four` | 3 | 5/5 pass |
| `m4-quotas-four` | 3 | 5/5 pass |
| `four` | 2 | clock 5/5 pass; run 4/5 (r002 `SMP:ICR:LOST`) |
| `m4-quotas-four` | 2 | clock 5/5 pass; run 4/5 (r004 `SMP:ICR:LOST`) |
Also: `cargo fmt --all -- --check`, `test_smp_serial.py` (33 tests) and `test_gs_discipline.py` pass, and both kernel profiles build.

**2-CPU observation (open, not part of this change):** with 4 guest vCPUs on 2 host CPUs, the unchanged ICR phase (`icr_work`, ack wait bounded at 2^16 spin iterations) reported `SMP:ICR:LOST` once per case. The clock check passed in all ten 2-CPU runs. Before this change the 2-CPU runs stopped at the clock check, so they never reached ICR. The hosted runner profile has 4 vCPUs; if the full matrix shows `SMP_ICR`, it is the next diagnostic target. The ICR bound was not changed.

**CI on `9698c379`:** `host-quality` passes. About twenty QEMU jobs (including `qemu-smoke`, `native-smp` and `native-window-session`) failed in the step "Pinned QEMU and OVMF": runner DNS could not resolve the snapshot or `archive.ubuntu.com` (14:04–14:12 UTC, run 43034888367). That is a runner network fault, not a code result; the new push re-runs these jobs.

**CI on `ff2aad23`:** the same fault recurred at 14:26–14:35 UTC. All QEMU push jobs and all three attempts of matrix dispatch run 43038515659 failed in the apt step on `Temporary failure resolving` for `snapshot.ubuntu.com` and `archive.ubuntu.com`, on both `ubuntu-24.04` and `ubuntu-26.04`. crates.io and GitHub traffic in the same runs succeeded. The 64×50 body never executed, so that run is no SMP result. No pin or check was changed on this branch in response.

**Shared CI fix:** #307 makes the setup install from a pinned, signed package bundle, so CI no longer needs the Ubuntu hosts (hosted canary run 43057156214; see the #307 checkpoint below). That branch is merged into this one. The 64×50 matrix is dispatched again on the merge commit; its run ID and result are not recorded here yet.

**Open:** full 64×50 matrix, soaks, K07, aggregate and final gate on GitHub for this head. Host-quality on `2b6e81d6`/`9698c379`, `native-window-session` run 43031085350 and Copilot dynamic failure 43031108744 are not yet reviewed. Mirror the §4 "Klok" revision onto branch `docs/k06-step-specs` (`06-5c-2-bsp-timer-idle.md`). Load-phase clock precision remains unproven until it is measured on KVM or hardware.

**Progress:** 39/100 → 39/100 until the hosted matrix and final gate are green.

## Previous checkpoint — K06 step 5f QEMU 8.2 spin window and hosted clock drift — 11 November 2026

**Source:** branch `codex/k06-5f-complete-20261109` (PR #296). Earlier commits: `e875a30e` (R3-5 remote readiness wake, `IPC_TIMEOUT_S = 180`), `02e7c4d9` (merge; legacy `native-smp-legacy-m3`), `5a391465` (preserve-evidence and snapshot fallback), `a2f517a6` (local matrix runner script; no local full matrix is used as acceptance — verification runs on GitHub-hosted runners).

**Spin window fix:** the PR job `native-smp` on QEMU 8.2.2 failed with `SMP:LOCK:STUCK:10:CPU=1` because QEMU 8.2 `PAUSE` leaves the STI interrupt shadow set. All IF=1 spin windows are now `sti; nop; pause; cli` (see the ADR-081 addendum in [DECISIONS.md](DECISIONS.md)). Locally on QEMU 10.2.1: `two-single` 2/2, `cargo test -p smp-lock`, SMP host tests, `cargo fmt --check`. Proof on 8.2.2 comes from the PR job.

**Artifact contract (#294):** all K06 uploads use `./.github/actions/preserve-evidence` with `required-paths`; `smp-report.json` stores `stdout_sha256` instead of the duplicated transcript, so eight-CPU reports stay below 1 MiB. `setup-qemu` keeps the pinned snapshot first and falls back to `archive.ubuntu.com` with the same keyring, exact pins, `dpkg` check and firmware hashes; run 43022743756 passed that step.

**Hosted clock drift (blocker, open):** on head `2e77e2e3` both `native-smp` runs (43031091677, 43031085708; QEMU 8.2.2 and 10.2.1) still fail only with `M1:FAIL:SMP_CLOCK_DRIFT` (`smp-four`, about 1.8% against 1%). `SMP:LOCK:STUCK` no longer occurs, so the STI-shadow fix holds on 8.2.2. Stopping background services had no effect (load average 0.53 during the failure). Local reproduction, `m4-quotas-four`, 5 repetitions per row, QEMU confined with `taskset`:

| Host CPUs | Result | Drift |
|---|---|---|
| 4 | 5/5 pass | — |
| 3 | 0/5 | 2.0–4.0% |
| 2 | 0/5 | 20–27% |

Renicing the AP vCPU threads does not help: nice 10 on 3 CPUs gives 2.2–4.7%, nice 19 gives 1.9–2.9%. The cause is host CPU capacity for TCG emulation. A 4-vCPU guest on the 4-vCPU hosted runner (2 cores × SMT) loses IRQ0 edges. The 1% limit, the test content and the repetitions stay unchanged, and ADR-053 forbids synthesized ticks.

**Host quality:** `2b6e81d6` fixes clippy `manual_div_ceil` in `capability-core` (`MAX_NODES.div_ceil(64)`). Locally the CI clippy scope, `cargo test -p capability-core` and `cargo fmt --check` pass.

**Next (Simon's decision):** either (a) approve a larger hosted runner with at least 8 vCPUs (paid), or (b) design a separate clock measurement within ADR-053 (for example, the BSP measures while the APs idle, and CLOCK_LOAD gets its own progress criterion). This is a decision record, not a silent change. Do not re-dispatch the full matrix without a new code change. Acceptance requires all 64 cases at 50/50, 50 soaks, K07, a green aggregate and the final gate.

**Progress:** 39/100 → 39/100 until the hosted matrix and final gate are green.

## Previous checkpoint — K06 step 5f acceptance repair — 10 November 2026

**Copilot execution handoff:** [self-contained continuation prompt](verification/k06-smp-sched/COPILOT-HANDOFF.md). Continue the existing two GitHub runs and exact branch; do not dispatch a duplicate of pending run `42818153989`. The final-gate verifier is now tracked beside the matrix verifier, so continuation does not require the previous Cloud workspace. At the handoff check the old run has 29 ordinary successes, two known failed cases and ten successful soak shards; both IPC jobs are running. The candidate run is pending with zero jobs. These live counts must be refreshed before acting. GitHub workflows remain untouched by this handoff.

**Current frozen source and queued restart:** `54a9d5c17291b862e30240e49ed4cde0d479315b`, source-v3 `727676734c47e4efabedb49831763d71c1cd08c5698704de4e1c12a26e57232b`, on the same existing branch. [Full run 42818153989](https://github.com/BaryonOS/BaryonOS/actions/runs/42818153989) was dispatched from zero with `full_matrix=true`, diagnostics off, and is pending behind rejected run `42809499884` in the unchanged branch concurrency group. Its jobs have not started at this checkpoint. No old repetition is reused. [Frozen restart receipt](verification/k06-smp-sched/restart-42818153989.json).

**Source and rejected active run:** existing branch `codex/k06-5f-complete-20261109`, tested native source `3dd6194f02231e8f1db61940242d8d90318daf1d`, source-v3 `05f680b768def10a2495e5958fa3af2fb95b50be19c755cce728f8c850ac887a`. [Full restart 42809499884](https://github.com/BaryonOS/BaryonOS/actions/runs/42809499884) remains running but is rejected: `proc-shootdown-deaf` is 48/50 with RUNQ held at quarantine; `bsp-spin-irq-off-control` is 49/50 with clock drift. Independent partial readback verifies 1547/1550 attempts, including all 50 complete soaks; no repetition is reused. The repository is now `BaryonOS/BaryonOS` with the same repository ID 1435549142. After organization installation 180498948, fetch, push and workflow dispatch succeed. [Exact failures and retained ZIP bindings](verification/k06-smp-sched/rejected-42809499884-checkpoint.json).

**Corrected fixture candidate:** source-v3 `727676734c47e4efabedb49831763d71c1cd08c5698704de4e1c12a26e57232b`. The deaf-process test first proves its L0-required lock-free precondition through a real kernel setup round and scheduler-admission closure; pending timer/reschedule entries cannot acquire RUNQ afterwards. The A-round still receives no flush/ack, and frame quarantine, IQ-3 checks and INIT remain intact. Clock-load APs execute 64 dependent integer steps before each separate progress store and PAUSE, preserving continuous work and every clock criterion while reducing TCG CPU-loop exits per work step. Historical drift causality and native recovery remain unproved. Four matching crossbuilds, 275 host tests, 48 focused oracles, fmt/diff and actual ELF checks pass. [Host receipt](verification/k06-smp-sched/fixture-repair-host-checks.json).

**Cancelled attempt:** run `42803221546` on the same source ended cancelled: eight ordinary jobs and the environment probe report success, 55 ordinary jobs and all ten soak shards are cancelled; aggregate and final gate are absent. All nine original ZIPs are retained locally with API SHA-256/size and ZIP CRC verified. No repetition is reused, and no native acceptance is inferred from API statuses alone.

**Rejected preceding source:** [Full restart 42748931069](https://github.com/BaryonOS/BaryonOS/actions/runs/42748931069) is rejected on frozen source `22dfceaf1fe4b1c4a499440b4199b951d85025f9`, source-v3 `58f7cc8a20db1c0f3afe30241fb14c125e7c75b62b984c6412056a19923a3eae`: 60/63 ordinary jobs and all ten soak shards pass, both IPC jobs are 0/50, and `m3-canary-control` is 49/50. Environment/K07 and both regular K07 jobs pass, but the aggregator fails and the final gate is skipped. None of its repetitions is reused. Diagnostic `42746512322` on `3b6c9a68` passed its 50 traced repetitions and was independently read back; it also supplies zero acceptance repetitions.

**Rejected evidence:** [run 42723127310](https://github.com/simonvanieperen/BaryonOS/actions/runs/42723127310) is completed with failure on incoming source `f808d591`, source-v3 `759320893ea058b90d0bc764cd2b9534734827131a212ad5ba27f5501db6e8ac`. Independent raw-artifact readback checks all 3200 guests: 2976 pass and 224 fail across ten ordinary cases (63 FPU-image mismatches, 159 watchdogs and two clock-drift failures). K07 M4/qsim each pass 50/50 and all 50 complete soaks pass on that rejected source. The aggregator fails; the final gate is skipped. All 74 original artifact ZIPs remain intact, with API digest/size, CRC and canonical bytes checked. Complete payloads and terminal metadata are retained locally; compact results and representative raw failures are committed. [Complete counts and preservation receipt](verification/k06-smp-sched/README.md). No old repetition counts toward the new run.

**Corrections under verification:** clock sampling retains actual PIT tick deltas instead of assuming that an idle return observes exactly the requested target. The five segments, median and exact 1% limit remain unchanged; diagnostics distinguish actual tick counts and TSC deltas on failure. The old transcript does not establish the cause of the observed drift. The missing executable final smoketest wrapper now invokes existing M2, K05 6/6, single-CPU K07 and RTC 5/5 regressions sequentially; host oracles, Clippy/fmt and nested evidence retention are restored. No quotas, guest timeouts, soak duration or repetition requirements are reduced.

**Progress:** **41/100 → 41/100**. K06 and the K07 SMP evidence extension remain open. Completion requires all 64 cases at exactly 50/50 (3200 unique guest runs), including 50 complete combined soaks, independent raw-artifact verification, a green aggregator and the subsequent executed `tools/gate.sh` with retained log. A new full workflow must start from zero on the corrected source; a failed-job rerun is insufficient.

**Executed before restart:** `native-smp` crossbuild, `cargo check --lib`, all 274 Python tool tests without skips, four orchestration tests, formatting, shell syntax, progress consistency and diff whitespace checks pass. Full Cargo tests also pass (525 tests), as does the existing SMP Clippy scope. An extra workspace-wide Clippy check reports an existing lint in unrelated `capability-core`; its failed log is retained without changing that code. [Host-check receipt](verification/k06-smp-sched/host-checks.json). No local guest was started.

**Additional FPU repair:** probe readiness now follows full initialization and the first successful GPR/x87/SSE checks. The stop condition waits for every live canary, while retaining the original non-canary soak exclusions and final register comparisons. M3/soak crossbuilds, 47 SMP host tests and 8/8 real-ELF mutation checks on each probe pass. [FPU host receipt](verification/k06-smp-sched/fpu-host-checks.json). The old artifact lacks slot/register values, so exact historical causality remains unproven.

**Observer correction under verification:** redundant all-process scratch scans on every entry are replaced by a check of the entering process before cleanup and a complete live-process scan after STOP. The user-loop pattern check, true return-permission walks, usercopy/shootdown/resource checks, locks, workload, 1000-switch minimum and deadlines remain intact. Observer sampling per process now follows its own entries. Crossbuilds, 47 SMP host tests and 8/8 artifact checks on each probe pass; no runtime speedup or timeout-recovery claim is made. [Observer receipt](verification/k06-smp-sched/observer-host-checks.json).

**Additional rejected restart:** [run 42731994218](https://github.com/simonvanieperen/BaryonOS/actions/runs/42731994218) is still running but cannot pass acceptance: `resched-deaf` is 46/50, with clock drift at iterations 5, 38, 40 and 43 (raw exit 35, no timeout). Every measured segment contains exactly 1000 IRQ0 ticks; the four medians exceed 1%. The exact original ZIP, API digest and four raw repetitions are preserved in the [incident receipt](verification/k06-smp-sched/incident-42731994218.json). Tick-edge overshoot does not explain these failures. No result from this source can count toward the next full restart.

**Per-AP observer candidate:** the clock fixture previously made all busy APs execute a locked RMW on one shared progress word. Each AP now maintains its own 64-byte-separated single-writer counter using ordinary atomic stores. The continuously busy AP loops, PAUSE, IRQ0 clock, five samples, 1% boundary and all deadlines remain intact; every online AP must show progress. The workload mix consequently loses shared observer contention; the separate synchronization/lock tests remain intact. This is a fixture correction, not proof of the historical cause or proof that clock drift is resolved. Crossbuild, 47 SMP host tests, fmt and diff checks pass; actual object code retains a per-AP store/PAUSE loop without the shared LOCK instruction. [Host/objectcode receipt](verification/k06-smp-sched/clock-per-ap-host-checks.json). The corresponding earlier full restart `42741185181` was superseded while pending and supplied no native acceptance.

**Current scheduler/IPC correction (host-checked only):** ordinary nonblocking syscalls may retain their remaining quantum. Run 42748931069 shows that this alone does not meet the 10000-round IPC bound. The replacement proves capability-free SEND/RECV success under KERNEL and ASPACE before omitting a snapshot that successful calls never compare; every possibly failing, capability-bearing, malformed or usercopy path keeps the exact snapshot, comparison and observable wipe. Complete Engine audits remain at bootstrap, exit/cleanup and final STOP instead of running a full-table observer scan after every successful syscall. Mode20 receives a PAUSE host-vCPU hint without guest Yield, blocking, FIFO priority or reduced IPC count. Capability tests, focused Python oracles, matching IPC/soak crossbuilds and actual-ELF checks pass; native throughput remains unproved.

**Completed rejected restart:** the 59a run ended with failure. Independent raw readback verifies 2500 executed attempts: 2386 pass and 114 fail (106 watchdogs, eight clock-drift failures). Another 700 repetitions are missing after 14 HTTP 503 setup failures. Exactly 43 cases pass 50/50; seven cases have native failures. Both IPC cases are 0/50 with 60-second watchdogs; `m3-eight-single` is 45/50; one-CPU `m3-one-multi` is 47/50; only 49/50 full soaks pass, and regular K07 quota/qsim cases are missing. Aggregate fails and the final gate is skipped. All 60 original ZIP artifacts are API-hash/size/CRC/canonical-byte verified and retained. [Final counts](verification/k06-smp-sched/rejected-42731994218-rejected-run-summary.json) and [complete rejected readback](verification/k06-smp-sched/rejected-42731994218-final-verification.json.gz). Three APT retries preserve the same signed snapshot, pins, hashes and execution bounds; recovery must still be demonstrated natively.

**Clock boundary:** [primary-source investigation](verification/k06-smp-sched/CLOCK-INVESTIGATION.md) finds no established EOI/ExtINT/HLT defect. QEMU can process overdue PIT edges before a PIC acknowledgement; the PIC retains one pending bit. Historical causality still requires a trace. QEMU already requests 1 ns timer slack. ADR-053 explicitly permits only actually counted IRQ0s to increase the clock, so elapsed-PIT or TSC compensation is not silently introduced. The one-CPU failure remains unexplained by per-AP counters.

**Canary hint (host-checked only):** a single PAUSE follows the complete ordinary mode19 GPR/x87/SSE check and readiness store. The earlier mode20 IPC and explicit migration-yield branches bypass it; the legacy mode0 loop is unchanged. This changes QEMU host-vCPU interleaving without guest Yield/HLT/block or extra process switches. The 1000 real-switch requirement, loads, deadlines and final checks remain. Three matching crossbuilds, 48 SMP host tests and eight real-ELF tests per canary profile pass; actual disassembly and independent source review confirm placement. [Receipt](verification/k06-smp-sched/pause-host-checks.json). Runtime improvement and historical causality remain unproved; MTTCG may incur BQL overhead.

**Clock correction under verification:** the failed canary-control repetition counted exactly 1000 IRQ0 entries in every segment, while the old observer read TSC only after returning from the final interrupt. The IRQ0 stub now records TSC immediately before publishing each real counted tick. Segment count, actual tick normalization, median, exact 1% limit and deadline remain unchanged; no elapsed tick is synthesized. Failure diagnostics retain observer lag. This removes only post-interrupt observation latency and still makes missing/coalesced IRQ0 entries lengthen a 1000-entry interval. Native recovery remains unproved.

**Next:** monitor queued run `42818153989` and preserve the completing rejected run `42809499884`. Do not cancel either or run a local QEMU matrix. For the corrected source require all 64 cases exactly 50/50, 3200 raw verified guests, regular K07, all 50 complete soaks, aggregate success and the subsequent actually executed tools/gate.sh with retained log. Compare aggregate and gate artifacts independently. Any red or missing repetition keeps K06 open.

## Checkpoint (PR #307) — CI QEMU/OVMF package bundle — 11 November 2026

**Source:** branch `ci/qemu-apt-bundle` (PR #307) from main `c07506c8`;
builder and action commit `f26cd05623368c1a834be538e38a2aa30f5e1df1`.

**Problem:** every QEMU workflow (#296, #304 and the backlog) failed in
"Pinned QEMU and OVMF". snapshot.ubuntu.com timed out over HTTPS, and DNS for
the Ubuntu mirrors failed on hosted runners.

**Change:** `.github/actions/setup-qemu` installs first from a hash-pinned
release bundle (`ci-qemu-apt-20261111-r2`). APT still verifies the Ubuntu
signature, index hashes and package hashes. Pins and firmware checks are
unchanged, and the signed snapshot and archive remain warning-level fallbacks.
The Ubuntu 26.04 profile from #296 is included. See
ADR-CI-QEMU-BUNDLE-20261111 and
[the bundle report](verification/ci-qemu-bundle-20261111.json).

**Evidence:**
- Both bundles were built twice from the signed archive with identical
  results, checked with gpgv and installed download-only from the bundle alone:
  - noble: 89 debs, sha256 `f54c031b…`
  - resolute: 113 debs, sha256 `45026b96…`
- The release is published; anonymous downloads match the pins.
- Hosted canary run 43057156214 passed on ubuntu-24.04 (with swtpm) and
  ubuntu-26.04. The Ubuntu mirrors were blocked, the bundle was the APT source
  and no fallback warning appeared.
- 21 CI-workflow tests pass.

**Corrected on the way** (three failed canary runs, recorded in the report):
- The action now limits APT to `Targets: Packages`.
- The first release `ci-qemu-apt-20261111` had percent-encoded `.deb` names
  and is superseded; its assets are unchanged.
- The 26.04 bundle now carries `ibverbs-providers`.

**Open:**
- The affected workflows have not been rerun on this change beyond the canary.
- The K06 64×50 matrix on #296 has not been rerun.
- A later runner image can need a package the bundle lacks. The action then
  warns and falls back to the signed network path.

**Acceptance:** 39/100 → 39/100; CI infrastructure only.

**Next:** merge #307 when its required checks are green, merge main into #296
and rerun the K06 matrix there.

## Previous checkpoint — PR #210 Veld input-ownership repairs — 11 November 2026

**Source:** PR head `a8624b8` merged with `main` `c520703b`, then with `main`
`1a3feb92` (after #296 and #314). Only `docs/PROJECT-STATE.md` conflicted;
both sides were kept and the duplicated #299 heading collapsed onto
byte-identical content. Repair commits `eb34cfb` and `cdbd187`. After the
second merge the default, `native-window-session-probe` and
`native-window-session` kernel builds passed locally.

**Repairs of the five open review threads:**
- Alt+Tab during an Alt+F7 keyboard move now rolls the move back before the
  switcher opens, so the Alt release can no longer reach `fail(17)`.
- `Scene::veld_owns_pointer` keeps a dismissed overlay's button-up tail inside
  Veld, so the next press reaches the app; a trusted cover or lock still takes
  priority (`!shell.blocks_apps()`).
- The document menu owns every key it consumed until that key's release
  (`menu_owned_keys`, indexed by the `repr(u8)` `PhysicalKey`), fixing both the
  Enter-repeat draft replacement and the Backspace-repeat deletion after
  dismissal.
- The CodeQL cleartext-logging alert in `trusted_guard.rs` is closed by
  dropping the formatted trusted key from an assertion message.

**Local evidence:** window-session 112/112 and `ui/native` 110/110 Rust tests,
warning-denying Clippy and rustfmt for both crates, `progress.py --check` and
`git diff --check` passed (builder). Each of the four new regressions fails
when its fix is reverted. The integrator independently re-ran `trusted_guard`
(7/7), `document_menu` (14/14), rustfmt and the diff check. Earlier repairs
(distinct 100%/200% evidence artifacts, Materiaal RX 157,161 bytes in 39 pages
under the 160-KiB cap) are unchanged.

**Acceptance:** **39/100 → 39/100**. No native runtime evidence is claimed;
both hosted 1800-second native-window-session profiles must be green on the
published head before a squash merge.

**Next:** evaluate the current-head hosted checks; squash-merge with the
expected head only after both native profiles and the required gates pass.

## Checkpoint (main) — PR #299 ChaCha20 production unification — 10 November 2026

**Source:** this local candidate is based directly on the actual PR #297
squash `2d17a3870c0f22254af0a749d3f29128fe2e11ae` (tree
`563b3ec57355ca124672afe94de79808f9e4fc70`), which follows the PR #257
squash. Its semantic donor is local commit
`5ba29a843d7087ff637fb2856677cfd17da6f74a` on reviewed #297 candidate
`3cb1e16d0f5f1a91784d0761ec0b5c5d7f60606f`. This replay has not been
published or treated as hosted evidence.

**Implementation:** production now resolves one pinned `chacha20=0.10.2` for
the DRBG, maintained RNG and AEAD closure. The direct pinned `cipher=0.5.2`
dependency enables its `zeroize` feature so the stream wrapper and buffered
keystream implement `ZeroizeOnDrop`; compile-time assertions retain this
boundary. `chacha20=0.9.1` remains only as the independent dev-test alias
`chacha20-legacy` for the byte-exact old DRBG oracle. Product builders use the
single portable `chacha20_backend="soft"` selector.

**Compatibility and provenance:** the new implementation reproduces the old
DRBG bytes and cold-restores a fixed pre-migration persisted blob, including
decryption of its existing record key. All four locks and crate checksums are
contract-tested; the three consumer product locks contain 0.10.2 but not
0.9.1. The reviewed upstream crates are `no_std`, require Rust 1.85, use MIT
or Apache-2.0 and have no build script.

**Local evidence:** all 71 keyring tests and four crypto-contract tests passed.
Warning-denying Clippy, formatting, strict preflight, progress consistency and
`git diff --check` passed. Locked offline fetches, consumer tests and Clippy,
and the keyring, SDK-client, example, system and random-probe freestanding
release builds passed. Independent read-only review found no security,
compatibility, lockgraph or provenance blocker.

**Acceptance:** **39/100 → 39/100**. No native B01, RANDOM, FR-I01 or B03 gate,
QEMU run, physical entropy result or new product criterion is claimed.

**Next:** finish this replay on the actual #297 squash, publish with an exact
lease and evaluate only current-head hosted checks and review. Squash-merge
with the expected head only after they are green.

## Historical checkpoint — PR #257 fail-closed publication inventory — 10 November 2026

**Source:** exact reviewed head `590d9c3b589435fff6bf794c85908bbb37a98382`
was squash-merged as `1e3062fc1258ba6d098e70bcb13d64de1fbd90a2`;
the trees are byte-identical at `17696fb42e386366db39257517908acf80ae03fc`.
The audit remains a local evidence tool and never grants publication clearance
by itself.

**Implementation:** the three-phase scanner binds the exact advertised Git
tips, Git history and metadata, Actions inventory, scanner identity, retained
bytes and resource receipts to one immutable snapshot. Git replacement refs
are disabled, public ref discovery receives no inherited credentials, and the
private route exposes its token only to a transient askpass process. Retained
state uses reconciled O(1) accounting with bounded atomic replacements. A
final audit-success record is now invalidated before every retry and is written
only after the command deadline and persistent usage ledger have closed
successfully; a failing retry cannot leave an earlier success active. The
canonical repository binding is now `BaryonOS/BaryonOS` at immutable repository
ID `1435549142`; both historical owner/name routes are accepted only through a
GitHub redirect to that exact ID and current metadata.

**Validation:** all 86 publication-audit unit tests pass, including real Git
replacement-ref isolation, exact advertised-HEAD binding, retained-file
tampering, repository-transfer binding, deadline and state-quota failures,
failed re-finalization and the ordered success commit. The live public API
confirms the canonical name, clone URL and unchanged repository ID; both old
routes return the expected ID redirect. Python bytecode compilation, the strict
preflight and the staged-diff check pass. No live GitHub/Gitleaks inventory was
executed for this integration, so there is no claim that the repository is
clear for publication and no historical receipt is promoted to current evidence.

**Acceptance:** **39/100 → 39/100**. This strengthens audit tooling and its
fail-closed evidence boundary but completes no OS product criterion and adds
no native runtime, physical-hardware or human acceptance.

At merge time 45 hosted checks were green and the native-window job was still
in progress; that unfinished job is not positive evidence. Any real publication
audit must run against its exact advertised source tip and must keep
`publication_clearance` false.

## Checkpoint (main) — PR #218 H05 step-2 replay after #269 — 10 November 2026

**Source:** local branch `codex/pr218-final-20261110`, based directly on
`main` `1864c283a8fe0e732044e361981b9c01d342e00b` (tree
`f5ed6ad39f32505b8215d9c65e8dc91582d56dc1`). The semantic donor is PR
#218 head `f1901125b34a2543571a47b937c992d18aeda7cc`; the bounded local port was
replayed from `ae5bf09b12db83ce198772e8f788ce83d46cec22`. The already merged PR
#213 ACPI/FADT/DSDT/S5 implementation was not duplicated. No remote branch,
review thread or pull request was mutated.

**Implementation:** the port adds the sole non-delegable POWER capability,
volume IPC v6 `SHUTDOWN`, syscall `0x90`, the final storage/keyring gate,
bounded fail-closed refusal evidence, SDK/example support and three native
POWER profiles. The former default-to-POWER selector branch now rejects every
unknown or composite selector before state changes; a full-engine atomicity
test covers `POWER|TRANSFER`, an unknown high bit and `u64::MAX`. Current
main's newer keyring manifest is retained. Its capability benchmark expectations
were corrected from 21/29/9 to the observed 25 handles, 35 nodes and 11
endpoints instead of reverting the new administrative channels.

**Integration:** #243's fail-closed `qemu_accel()` selector remains the only
way to opt into KVM; the POWER runner no longer hard-codes TCG. The evidence
verifier retains the KVM pilot and both H05 jobs, for 18 archive workflows and
20 preservation calls. The English documentation from #269 remains English.
Its progress register and generated README/SVG remain byte-unchanged at 39/100.

**Current replay validation:** capability-core passed 87 tests with one ignored
benchmark; volume-core passed all 72 tests; the SDK workspace passed 116 tests.
Warning-denying Clippy and formatting passed for the affected Rust workspaces.
The 19 system-harness, eight CI-evidence, 21 CI-workflow, ten KVM-selector,
34 system-capture and 18 cap-benchmark harness tests passed. Pinned actionlint
1.7.12, the staged-diff check and the progress consistency check also passed.
The current candidate source fingerprint is
`2859165807d303b8dbe2f977899b96700c7eccbc8bc2348f055fe5aed8d37394`.

**Native evidence:** strict preflight, the default build and the TCG smoke
passed (`M1:PASS`, raw exit 33). All three POWER profiles built with three
ELF load segments. The source-bound six-stage POWER matrix passed: normal S5
exited raw 0; flush-error and flush-timeout exited raw 33 without S5; all three
cold recoveries exited raw 33 with unchanged recovery-image hashes. Its report
is `build/pr218-final-power-gate/power-system-gate.json`. The native capability
benchmark passed raw 33 with digest `0x77cd1386b23a996b` for all variants and
an unchanged disk; its report is
`build/pr218-final-cap-bench/cap-bench-report.json`. The standalone #213 path
passed five real S5 exits and two corrupt-DSDT rejections.

The separately requested `smp-lock` suite is not green evidence. With no QEMU
or competing heavy task, `mutual_exclusion_under_contention` still consumed
approximately four CPUs for more than three minutes. The candidate suite was
interrupted with exit 130. The exact test was then repeated in a clean detached
worktree at parent `1864c283a8fe0e732044e361981b9c01d342e00b`; it reproduced
the same ten-thread, approximately 397% CPU hang and hit the bounded 180-second
timeout with exit 124. The replay changes neither `crates/smp-lock` nor
`kernel/src/m2/lock.rs`, so this is a pre-existing parent-baseline failure,
not passing evidence and not a POWER-port regression.

**Acceptance:** **39/100 → 39/100**. This is QEMU/TCG and host evidence for a
bounded H05 substep. It does not establish complete coordinated production
shutdown, S3 sleep/wake, thermal/battery behavior, independent human security
review or physical-hardware support; H05 remains open.

**Next:** review the final diff and identities, create the single local noreply
commit and publish only through the parent integration flow. Current-head
hosted checks and review remain required before any guarded squash merge.

## Checkpoint (main) — Issue #292 target-flag repair — 10 November 2026

**Source:** PR #295 local integration commit
`16d2fb3d6c3d2e66b66888fcf5577b316a9f580a`, rebased onto the #287 squash
base `e1eefaf8e0ab061c90e9fefe89ef16f80917a343`. The artifact-store workflow
uses additive Cargo configuration so the freestanding target retains its code
model, relocation model, linker arguments, and scalar CPU-feature restrictions.
`.cargo/config.toml`, kernel runtime behavior, capabilities, and dependencies
are unchanged.

**Local integration evidence:** twelve workflow contract tests, nine
artifact-store contract tests, warning-denying Clippy, formatting, the
freestanding library build, strict preflight, the standard build, QEMU smoke,
and the progress check passed on tree
`2c04a809d890e7eb8e4f6041281aeda41f9e1c7b`. The verbose compiler invocation
retained the required code model, relocation model, no-red-zone setting, four
linker arguments, and scalar target-feature restrictions. Source hashes,
commands, log hashes, and evidence limits are recorded in
[`verification/pr295-main-integration-20261110.json`](verification/pr295-main-integration-20261110.json).
The original focused record remains in
[`verification/artifact-store-target-flags.md`](verification/artifact-store-target-flags.md).

**Acceptance:** **39/100 → 39/100**. This CI correction closes no OS product
criterion and is not native runtime evidence.

**Next:** publish with an expected old-head lease. Require current-head hosted
review and checks before a guarded squash. Issue #292 remains subject to the
repository's normal issue lifecycle.

## Historical checkpoint — PR #167 switcher review repair — 10 November 2026

**Proposal:** VELD-08 remains a bounded Alt+Tab subgate. It does not accept the
complete native session, recovery, accessibility, or interaction-budget criteria.

**Implementation:** PR #167 now includes current `main` `5456296` and binds each
tested key edge to an acknowledged pointer marker with an exact input-counter
delta. The native work-frame reference additionally requires `SHELL_READY` and
two consecutive byte-identical full-screen captures. No capability, kernel ABI,
dependency, storage right, or default gate was changed.

**Test evidence:** `python3 -B tools/test_window_session.py` passed 23 host tests;
`python3 tools/progress.py --check` and `git diff --check` passed. Strict preflight
reported missing Rust, QEMU, and OVMF; the build and smoke commands consequently
failed before execution. Exact source, commands, exit codes, and evidence limits
are recorded in
[`verification/pr167-switcher-review-fix-20261110.json`](verification/pr167-switcher-review-fix-20261110.json).

**Unknown:** The final PR head still requires current-head CodeRabbit/CodeQL and
required checks, including native switcher runs at 100% and 200%. Historical
native receipts do not verify this repair. **Progress remains 39/100.**

**Next:** evaluate only the final published head checks, resolve the verified
review thread, and squash-merge with an expected head SHA when all required
gates are green.

## H05 native ACPI S5 integration — PR #213 (9 November 2026)

The opt-in `native-acpi-s5` kernel profile connects the existing
`drivers/acpi-power` parser to bounded FADT/DSDT discovery and ACPI S5 port
writes in the fixed QEMU/OVMF configuration. Invalid firmware performs no PM1 control-port writes; serial diagnostics
and debug-exit I/O remain active. The change adds a reset-sensitive QEMU oracle,
five positive and two negative native runs, and the `native-power.yml`
workflow. Source-bound original evidence is retained in
[`verification/h05-acpi-s5/`](verification/h05-acpi-s5/).

CI evidence now retains 17 tracked workflow files and 18 preservation
calls, alongside the English ADR-076 and verification record. The 22 green
workflow results on the former PR head `9d88326` predate integration with
main and are not evidence for the new merge commit. No physical-hardware,
service-initiated power-off, S3 sleep/wake, independently traced negative
PM1 writes or complete ACPI support is claimed.
**The current acceptance score remains 39/100; H05 is still open.**

**Historical handoff (PR #213):** Main `04c8b224e3062400288a353056b75abdd3bcbba5`
and the prior PR source `9d88326be637adccfeccc743f31b3c67185e16a8`
were integrated at `16d8346a2968f0315334e8190eb66e8103b14cf6`;
`ee047c512c8637f57b72528515c564f9092f164a` fixes the CI evidence counts.
The SMP legacy profiles and 17-workflow/18-call evidence contract are retained.
No local Rust, QEMU, strict preflight, build or smoke gate ran in this connector
session. Confirm all applicable CI and security-review results on the latest
source, including native-power, host-quality and qemu-smoke, before squash merge.
Physical-hardware evidence remains missing, so H05 stays open.

## PR #167 — VELD-08 window-switcher integration — 9 November 2026

**Source:** Existing PR #167 at pre-integration head `fdaef7acce36d1865a79406314a4c1159de172fd`, merged in the current integration branch with `main` at `316d4f10470efe16bfdf314304a410f8b1150833`. The implementation preserves compositor-owned window thumbnails, focus-on-confirmation, bounded input handling and explicit opt-in 1x/2x native probes. The latest corrections retain trusted-shell routing, remove minimized-window hiding after selection, require complete app frames before the native assertion, preserve key-edge baselines, and release pointer capture after the full outside-click gesture.

**Evidence:** Local integration commit `09f982c348a9ba98baded4f3401defb2a38cfd0b` passed `tools/progress.py --check`, strict preflight, `tools/test_window_session.py`, the complete window-session host suite, format and warning-denying Clippy, `tools/build.py`, and `tools/run.py --smoke`. Native switcher runs at scales 1 and 2 each passed all 18 phases with raw QEMU exit 33, `switcher_gate=true` and intentionally `native_gate=false`; both reports bind source fingerprint `3e669760446ce83a47d45cf4e5e2d3584860731d9043c53e8a7bc17a6fe56dae` to that commit. GitHub email privacy required a metadata-only rewrite to publication commit `b25a7d10b50240f00b44569ffafba65ae0a064d2`; both commits have identical tree `f1cb8de749cb58b7209b77f7c5271e52f0ca726f`. Compact evidence is stored in [`veld-switcher-20261103/current-main-integration-20261109.json`](verification/veld-switcher-20261103/current-main-integration-20261109.json).

**Evidence boundary:** GitHub reported 47 checks on pre-integration head `fdaef7acce36d1865a79406314a4c1159de172fd`: 46 successful and one neutral (`Graphify Formal Verification`). CodeRabbit completed successfully and no unresolved review thread was present. Those GitHub results do **not** verify publication commit `b25a7d10b50240f00b44569ffafba65ae0a064d2`; current-head CI and review remain required after publication. Historical two-scale receipts remain bound to `537fee48c1c31155a51a997cd7a2236b159e9ac7`. No physical-device, human usability or independent security acceptance is claimed.

**Progress:** **39/100 → 39/100.** A successful switcher subgate does not close the complete native integration, accessibility or recovery criteria.

**Historical handoff (PR #167):** Publish the integrated source without rewriting history. Confirm current-head CodeRabbit, CodeQL and required GitHub checks, then squash-merge with the expected head SHA.

## PR #154 — reviewed K06 and experimental M3/M4 SMP integration — 9 November 2026

**Source:** existing PR #154 `simonvanieperen-studious-spoon` at tested source `fcaa2ef44b7bdfcabbc6368149105f978cade27a` against `main` `540f7286cea57f9fe49c55b896aa9a42fd4b4b35`. K06 MADT (up to eight CPUs) remains the default `native-smp` profile. The distinct SMP Info/M3-M4 (up to four CPUs) remains opt-in under `native-smp-legacy` and its M3/M4 profiles, without changing the default boot ABI. Duplicate UEFI ACPI 2.0 configuration entries are rejected; per-CPU safety and bounded memory-pressure recovery assertions are retained.

**Evidence on source `fcaa2ef44b7bdfcabbc6368149105f978cade27a`:** GitHub Actions [K06 native SMP and experimental M3/M4 SMP](https://github.com/simonvanieperen/BaryonOS/actions/runs/42667770606) completed successfully, including the full 15-stage experimental native and negative matrix. [Native system integration](https://github.com/simonvanieperen/BaryonOS/actions/runs/42667770871) completed successfully, including normal/NX/guard/peer/OOM physical memory tests and actual recovery. [CI](https://github.com/simonvanieperen/BaryonOS/actions/runs/42667770942) passed `qemu-smoke`, but `host-quality` failed a 16-versus-17 evidence invocation count because the new experimental SMP evidence job is now included. The isolated contract-test correction follows in this PR checkpoint. Earlier checks are not acceptance evidence for this later documentation/test HEAD.

**Acceptance:** **39/100 → 39/100.** K06 remains open: the experimental M3/M4 profile is still a separate opt-in implementation and does not establish the full shared concurrent production scheduling/address-space model or physical hardware support. B01 positive native management recovery also remains open. No safety or product acceptance point is added by CI success alone.

**NEXT AGENT HANDOFF:** verify fresh `host-quality`, `qemu-smoke`, K06 and experimental SMP, native-system and CodeRabbit/CodeQL checks after the evidence-test and status commit. Run or confirm `python3 tools/progress.py --check`, `python3 tools/preflight.py --strict`, `python3 tools/build.py`, and `python3 tools/run.py --smoke` on the final source. Resolve valid remaining security review findings; then squash-merge this existing PR with expected HEAD SHA. Do not grant authority, accept K06 or suppress negative cases without supporting evidence.

## PR #154 — K06 and experimental M3/M4 SMP integration checkpoint — 9 November 2026

**Source:** existing PR #154 at `0ac938095908ecaf8e42218823bea97367160a65`, integrated against main `2ed4c087746021da3c8b96511af3209a35d0f441`. The conflicting ACPI MADT/K06 and SMP Info/M3-M4 paths are retained as **separate opt-in build profiles** instead of an unconditional ours/theirs replacement. K06 stays the default `native-smp` profile (up to eight CPUs); the historical SMP Info ABI and its native M3/M4 probes are isolated under `native-smp-legacy` and the dependent `native-smp-m3`/`native-smp-m4` features (up to four CPUs). Stable boot ABI/graphics and legacy SMP wire layouts are feature-gated separately; the legacy test runner has a distinct module name.

**Verification boundary:** source-level integration only. The branch implementation is not yet verified by Cargo, `tools/progress.py --check`, strict preflight, the native build, QEMU smoke, full SMP matrix or the current-head GitHub Actions checks. Historical PR evidence and the older K06 tests do **not** establish merged-runtime acceptance. No criterion is newly accepted: **39/100 → 39/100**. Do not squash-merge before required checks pass and review findings are resolved.

**NEXT AGENT HANDOFF:** run the standard host, formatting, preflight, build and QEMU smoke gates on the actual integrated PR SHA, then `python3 -B -u tools/test_smp.py` and all current K06 `tools/run_smp.py` cases. Repair any compiler, ABI, oracle, or negative-case failures; check CodeRabbit review and GitHub `host-quality`/`qemu-smoke` on the latest head before squash-merge using an expected SHA. Preserve the separate B01 native positive recovery test as open.



## PR #214 — Horizon desktop integration — 9 November 2026

**Source:** PR #214 (`ui/desktop-2030`), integrating main `c663f0b6386203e17e28d52c2c79da161205ee26`
while retaining PR #155's keyring authorisation fix and 39/100 assessment.
The Horizon implementation remains host-rendered; no native UI acceptance is
claimed. Existing CI workflows and capability boundaries are unchanged.

**Fixes:** the SDK protocol-chain semantic heading now expects the visible
`Nebula` label; the graphics wallpaper matches rustfmt; the Orbit dock avoids
integer underflow on tiny widths and has a focused regression test. Previous
positive fade guards and focus-ring behavior are preserved. Desktop-shell
documentation distinguishes the planned running-app indicator from the
implemented view, where the dock is not rendered while Nebula is open.

**Evidence:** on prior head `d54b174005338d82fa5222a7eee770a373fe5c80`, GitHub
`host-quality` failed on the old heading assertion; `native-display-input`
failed on rustfmt, and `native-window-session` failed in the same
protocol-chain test. Prior `qemu-smoke` passed, but is not current-head
evidence. No local Rust, progress, preflight, build or QEMU commands ran in
this GitHub-connector environment. The integrated PR HEAD requires fresh CI.
Progress stays **39/100**; no criterion is newly accepted. Native UX and
user-task observations remain open.

**NEXT AGENT HANDOFF:** verify `python3 tools/progress.py --check`,
`python3 tools/preflight.py --strict`, `python3 tools/build.py`, and
`python3 tools/run.py --smoke` on the integrated head; review CodeRabbit
and the required GitHub `host-quality`/`qemu-smoke` statuses before
squash-merge. The separate B01 positive native recovery test remains open
under PR #155's checkpoint.

## PR #155 keyring recovery authorization — 9 November 2026

**Source:** PR #155 security code at `ef391def0a4bcd825f4664ab21de844ccd4f7ee4` was integrated with main `9554d677c0ab8dd9acfce47f9abe43e22c0215c8` on the existing PR branch. The current main CI workflows and concise documentation hierarchy were preserved. Ordinary applications can no longer export or restore keyring recovery material; only a separately authenticated management ingress can dispatch these operations. No new native management capability was granted.

**Acceptance:** **41/100 → 39/100.** B01 is open because the earlier positive native recovery test used ordinary app authority. The historical five-case native QEMU gate and positive management host tests do not establish native positive management recovery. Checks on the combined HEAD have **not yet been executed or verified**. No other accepted criterion changed.

**NEXT AGENT HANDOFF:** run `python3 tools/progress.py --check`, `python3 tools/preflight.py --strict`, `python3 tools/build.py`, `python3 tools/run.py --smoke`, and `python3 -B -u tools/test_keyring.py` on the combined PR HEAD. Review CodeRabbit and required CI results before squash merge. Physical-hardware and human-security audits remain outstanding.

## PR #181 — PCI device lifecycle policy checkpoint — 9 November 2026

The new `kernel-core` device execution lease registry models PCI function/generation binding, bounded config and BAR access, directional DMA grants, interrupt teardown, quarantine and release. It is a host-testable policy model only; no production kernel driver adapter is connected. Bus-master enablement is test-only until a kernel-issued, enforced DMA/IOMMU-containment proof exists. Live DMA frames are not pinned against the generic allocator's free path. Do not treat this as native PCI, DMA/IOMMU or physical-hardware acceptance.

The CI-blocking rustfmt regression was corrected on PR [#181](https://github.com/simonvanieperen/BaryonOS/pull/181) in `edb5ac77e3dac7e511c664e04e52d009175b6e23`; current `main` was integrated into the PR at `157182c068c62533bf06e4e8a1c994e7e72d2842` without replacing its two source-file changes. The current PR-head CI still must be evaluated; historical tests from earlier source commits are not proof for this checkpoint. Progress: **41/100 → 41/100**; no new criterion is accepted. Follow-up: add enforced DMA pinning/containment, then a fail-closed native adapter and negative runtime tests before exposing drivers to this model.

## PR #284 refresh — 9 November 2026

Dependabot coverage is extended to the remaining independent Cargo workspaces. The separate SDK entry from #285 is retained; its directory is excluded from the grouped entry to prevent duplicates. Progress remains 41/100. Local preflight, build and QEMU smoke passed (exit 0 each); all 11 workflow/Dependabot contract tests passed in WSL with the Windows worktree Git directory explicitly selected.

## PR #285 refresh — 9 November 2026

SDK monthly Dependabot coverage is retained on current main. The current documentation hierarchy is preserved. Progress remains 41/100; no new product acceptance. Local `python tools/preflight.py --strict`, `python tools/build.py`, and `python tools/run.py --smoke` passed (exit 0 each; QEMU raw exit 33, M1:PASS). No physical-hardware acceptance is claimed.

## Previous checkpoint — documentation hierarchy and governance — 9 November 2026

**Source and scope:** base `main` `f704f078213170e72292a5a491f0ee83bd588955`, branch `docs/restructure-project-docs-20261109`. The active README, contribution guidance, security policy, licensing documentation, and status layers have been reorganized so that each information type has one primary source. Historical content was preserved under `docs/history/` before the active files were shortened.

**Progress:** **41/100 → 41/100**. This is documentation and governance work; no new product criterion is accepted and no native OS functionality is changed.

**Open repository administration:** GitHub Wiki pages, GitHub Milestone objects, and a real private vulnerability-reporting channel require repository-level actions that are not exposed by the current connector. They are tracked in issues [#277](https://github.com/simonvanieperen/BaryonOS/issues/277), [#276](https://github.com/simonvanieperen/BaryonOS/issues/276), and [#278](https://github.com/simonvanieperen/BaryonOS/issues/278), respectively. [ROADMAP.md](ROADMAP.md) remains the authoritative milestone source until the Milestone objects exist.

**Resume:** review this branch through CI and automated review. Confirm that README, `tools/progress.py`, `docs/progress.json`, `docs/PROGRESS.md`, and `docs/assets/progress.svg` remain consistent with `python3 tools/progress.py --check`.

## PR #185 — USB HID control setup encoding — 9 November 2026

**Source:** Existing PR #185, branch `copilot/driver-usb-hid-control` at `ad2d6d63c24d95174c083e2cbbc6ff7da263f09e`, integrated against `main` `75fbaa2dfdd9e14c0b2d64ad78e6e081bc283592`. The merge resolution retains the current main tree and the USB module/test changes. All 21 CI workflow files changed in the historical PR already match main; outdated README, project-status and progress snapshots are not reinstated. The PR's source-bound SMP validation receipt is retained as historical evidence, not as verification of this integration.

**Result:** `drivers/usb/src/hid_control.rs` encodes HID 1.11 class/interface `SET_PROTOCOL(boot)` and `SET_IDLE(report ID 0)` setup packets. Its exhaustive host tests cover interface numbers and idle durations. No USB transport, device identity, control completion or new authority is implemented; the caller must validate actual transfer completion.

**Verification boundary:** The previous branch reported passing targeted USB host tests and historical QEMU/SMP runs. This integration has **not** executed `cargo +1.90.0 test --locked --manifest-path drivers/usb/Cargo.toml`, strict Clippy, formatting, `python3 tools/preflight.py --strict`, `python3 tools/build.py` or `python3 tools/run.py --smoke` in the current session; the connected execution environment lacks Rust/QEMU and the project's RTK/Ponytail tooling. Hosted CI and review on the new PR head require separate confirmation. The earlier SMP receipt under `docs/verification/` is bound to its recorded source and does not demonstrate HID hardware support.

**Progress:** **41/100 → 41/100**; no fixed acceptance criterion is newly satisfied.

**Next:** confirm the current PR-head CI/review gate and squash-merge this existing PR; implement and test the HID control-transfer transport and completion boundary separately.


## Authoritative sources

| Question | Primary source |
|---|---|
| What is Baryon OS? | [README.md](../README.md) |
| What is the current technical state? | This file |
| How is the 0–100 score calculated? | [PROGRESS.md](PROGRESS.md) and [progress.json](progress.json) |
| What must ultimately be achieved? | [ROADMAP.md](ROADMAP.md) and [FULL-TEST-RELEASE.md](FULL-TEST-RELEASE.md) |
| What concrete work is open? | GitHub Issues and [WORK-QUEUE.md](WORK-QUEUE.md) where still applicable |
| Which architecture decisions apply? | [DECISIONS.md](DECISIONS.md) and `docs/implementation/` |
| How is the system built and tested? | [DEVELOPMENT.md](DEVELOPMENT.md) and [TEST-STRATEGY.md](TEST-STRATEGY.md) |
| Where is source-bound test evidence stored? | [verification/](verification/) |
| Where is historical status stored? | [history/](history/) |
| How can someone contribute? | [CONTRIBUTING.md](../CONTRIBUTING.md) |
| How should a vulnerability be reported? | [SECURITY.md](../SECURITY.md) |
| Which software license applies? | [LICENSE](../LICENSE), [LICENSING.md](../LICENSING.md), and [MPL-2.0-FILES.txt](../MPL-2.0-FILES.txt) |

## Current development state

The fixed progress score is **41/100**. Detailed accepted and open criteria are maintained only in [PROGRESS.md](PROGRESS.md) and [progress.json](progress.json). Recent source-bound implementation and CI evidence remains available under [verification/](verification/).

The former checkpoint sequence is preserved in [PROJECT-STATE-through-2026-11-09.md](history/PROJECT-STATE-through-2026-11-09.md). That snapshot is historical context, not a second current-status source.

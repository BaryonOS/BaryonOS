<a id="ci-voor-de-publieke-repository"></a>

# CI for the public repository

**Configuration:** all 23 workflow files select
`ubuntu-24.04` by default: 26 job definitions and up to 42 jobs after matrix
expansion, including the separate Copilot setup and the historically private
audit. That audit retains its private-only condition and does not run on the
public repository. No self-hosted runner selectors remain.

**Integration:** the existing PR #249 combined
the runner/tool pins with the evidence solution from PR #251 and the
streamlining described below. The repository was verified as `public` through
GitHub on 8 November 2026. Configuration on a working branch becomes the
default for new main runs only after merging.

**Evidence (8 November 2026 checkpoint):** the local host and configuration
checks are recorded in
[the integration report](verification/ci-public-runners-20261108.json).
On the published source `338bec8c`, 39 of the 40 started Actions jobs
subsequently passed, including both required checks, the complete SMP suite
and the Copilot setup. The window-session test was still running at that
observation; no job had failed. The actual runner labels, results, timings
and successful compact QEMU upload are recorded in the
[GitHub checkpoint](verification/ci-public-runners-20261108/hosted-checkpoint.json).
This checkpoint is not a final result for the test that was still running
or for later commits. The previously measured budget block on the repository
while it was still private is historical evidence; it is not used as a current
execution result.

<a id="wanneer-wat-draait"></a>

## What runs when

| Trigger | Execution |
|---|---|
| PR opened, changed or reopened, including drafts | Main requires all four core jobs in `ci.yml` and `merge-hold`. Applicable specialist workflows also run. |
| PR that changes only desktop sources (`policy.unrelated.desktop` in `.github/ci-impact.toml`) | Eleven native workflows that do not build the desktop do not start. The merge queue runs them all before the change reaches main ([ADR-CI-PR-SELECTION-20261223](decisions/ADR-CI-PR-SELECTION-20261223.md)) |
| Visitor site regression test (`tests/test_pages_site.py`) | `host-quality` runs the site check. The `@nonnative` workflows except `nas-core` and `native-system` add this exact file to their PR exclusions through `policy.unrelated.site`. Any path outside the respective list starts that workflow. The queue ignores this exclusion. |
| PR opened or changed, or its text, labels or milestone changed | `label-and-milestone` names a missing label or milestone, and an older open PR that closes the same issue. It starts no other test and is not required for a merge |
| Draft PR marked ready for review | No rerun of the same source |
| Interim push to a draft PR with `[skip ci]` in the head commit message | No workflow runs; the required checks stay unreported, so the PR cannot merge |
| Push to main | Required checks on the integrated source; specialist workflows skip only documentation and project metadata, so tooling-metadata changes skipped on the PR run here. The workflows with a merge-group gate leave out their jobs when the queue passed the same jobs on this commit ([ADR-CI-MAIN-REPEATS-20261223](decisions/ADR-CI-MAIN-REPEATS-20261223.md)); a commit without that proof runs everything |
| Nightly at 01:17 UTC, and by hand before a release (`main-round.yml`, optional commit SHA) | The full round: everything left out on the newest `main` commit runs there. A failure opens or updates the issue "Full test round on main failed" with the landings since the last round that passed |
| Nightly at 02:47 UTC, or by hand (`desktop-nightly.yml`) | Two long checks of the native desktop with KVM: leaks over ten rounds of work, and flashes in each theme. Also apps that close or stop and open again, four apps and the document cases that no other job starts, the machine of the full test release, the twenty cases of a desktop that is out while something else has the console, installer refusals and power cuts, the NVMe refusals and a fifth of the power cuts on an NVMe target (the run number chooses the part, so all are taken once five runs in a row reach that step), signed desktop installation on empty virtio and USB-to-NVMe test systems with cold document checks after removing the medium, and TEST-profile sign-in before and after updates and recovery. The volume host test also runs 40,000 concurrent save scenarios with disk faults per workflow run. Repeating the same run uses the same seeds. A failure opens or updates the issue "Nightly checks failed", and the next scheduled night that passes closes it |
| By hand (`endurance.yml`) | The endurance series of [ADR-ENDURANCE-SERIES-20261222](decisions/ADR-ENDURANCE-SERIES-20261222.md): ten runs of at most four hours, one machine at a time, each on the disk that the run before it left. It installs the image of the chosen commit with a TEST account; that this is the frozen release is for the person who starts it. An input shortens the runs for a trial, which is no series; the reports say so in `whole` and `series_whole`. Only when GitHub reports that it lost the machine may "Re-run failed jobs" repeat that run; after an error the workflow refuses, and the reports name each repeated run in `repeated`, which counts as an error until GitHub's log shows the lost machine. A full storage, faults that replace a service and a missing disk flush are not part of it |
| Only `docs/**` or root Markdown changed | Required CI remains available; broad specialist workflows do not rerun. On PRs, tooling metadata (the catalogue's `core_only` paths, such as `.agents/**`, `plugins/**` or `LICENSE`) also skips 13 native workflows with a main backstop (`@nonnative`, docs/CI-CONTRACT.md); workflows without `@nonnative` keep their own filters, so `native-hid-input` and `native-xhci` still run (docs/CI-CONTRACT.md) |
| Merge group in which no changed file can affect the Rust scan | `CodeQL Advanced (rust)` reports success without scanning and says why; `merge-hold` prints the answer of the rule for its own base. The pull request scan and the scan of `main` after the merge always run (ADR-CI-RUST-SCAN-20261222) |
| Manual run through Actions | Each regular workflow can be started separately; evidence workflows provide `full_evidence` |
| `docs/pages/**` changed on `main`, or `pages-publish.yml` started by hand | Checks, packs and publishes `docs/pages` of that commit, and compares the live site with it. By hand, an earlier commit of `main` is a rollback. From another branch: only a package to look at (ADR-CI-PAGES-PUBLISH-20261222) |
| Copilot setup changed | Targeted setup check; after merging, the configuration becomes the Copilot development environment |
| A gate workflow is re-run, or a listed catalogue workflow finishes, for a PR from this repository | At the start and completion of a watched gate re-run, `merge-hold-recheck.yml` invalidates older passing (`success`, `neutral` or `skipped`) evidence, even while another gate is open. An older active hold is cancelled, followed by exact run identity and force-cancelled if necessary; a passing completion race is re-run. A confirmed blocking hold is retried only after no gate run remains open. Initial starts are skipped and `main` activities are filtered. A `merge-hold` failure with only "Pending:" lines is expected and needs no code fix; act only on "Failed:" lines. If it is still failed once every gate has finished, re-run it by hand (`gh run rerun <run id> --failed`) ([Waiting and Re-check](CI-CONTRACT.md#enforcement-phase-3)) |

Use the `[skip ci]` marker for unfinished work that does not need hosted results yet. All
pull requests and the merge queue share the same runners, so a full run on every interim
push delays queued merges. The last push before review must not carry the marker: an empty
commit (`git commit --allow-empty`) starts the full set. Keep the marker out of the pull
request title and description: the repository setting builds the squash commit on `main` from
exactly those two (`PR_TITLE` and `PR_BODY`, not the separate commit messages), so a marker
there would skip the runs on `main`. A skipped run reports no result. GitHub then treats the
required checks as missing, not as passed, and the merge queue still runs its own checks.

<a id="open-pull-requests"></a>

**How many open pull requests.** On 22 December 2026 GitHub ran at most 180 jobs at the same
time for this project, and one full set of checks cost about 270 machine minutes. Up to 181 jobs
waited in the busiest half hour. Every owner of pull requests therefore follows three rules:

1. Push interim work to a draft with `[skip ci]`, unless a hosted result is needed now.
2. Repair, review and queue your own pull requests before you open another one. With three of
   them still waiting for tests, review or repair, continue on a local branch or push to an
   existing draft with `[skip ci]`. Ownership follows ADR-PR-OWNERSHIP-20261222.
3. With more than four pull requests in the merge queue, push drafts only with the marker.

The threshold for draft pushes is independent of build concurrency. On 29 December 2026,
the effective [main rules](https://github.com/BaryonOS/BaryonOS/rules/25967588) allowed
six concurrent group builds and one to four passing entries per merge, with no wait for
additional entries. Increasing the merge limit cannot combine builds. See GitHub,
[Managing a merge queue](https://docs.github.com/en/enterprise-cloud@latest/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue)
(Enterprise Cloud, consulted 29 December 2026). Check the effective rule again before
using those values for capacity planning.

The rules limit test runs, not parallel work. CI adjusts the numbers when the measured capacity
changes.

**Avoid a second group build.** Before adding a ready change, the ordinary Monitor
snapshot can also show unresolved review conversations on entries ahead of it
(`mergeQueue.entries.nodes.pullRequest.reviewThreads`). When two
consecutive polls of `merge-hold` see an open conversation, its group ends; answer it, resolve it and
queue the pull request again. For example, [two open conversations on
#2254](https://github.com/BaryonOS/BaryonOS/actions/runs/52792721843/job/163409869943)
led to a [replacement group for #2241](https://github.com/BaryonOS/BaryonOS/actions/runs/52795670745).
If a predecessor is about to leave, use that interval for independent work and
check the next queue event before submitting. This is advisory. Pending tests
alone give no reason to delay admission. Leave existing entries in place.

After replacement, cleanup checks that the old reference is gone and the new
group is live before each cancellation. Within the existing budget it considers
busy window sessions first, then running TLS, milestone, network broker and signed
update workflows. Those workflows can occupy several runners each. A workflow
name affects order only. All retirement checks still apply.

`arm64-portability.yml` compiles the libraries of `crates`, `drivers`, `services`, `sdk` and
`ui` for `aarch64-unknown-none` when a pull request changes Rust code. It is advisory and runs no
AArch64 code, so a pass is no evidence that anything works on that architecture. A new library is
included without registration. `X86_ONLY` in `tools/check_arm64_portable.py` names the libraries
that still contain x86 code; the check fails when a listed library compiles, so the list only
becomes shorter.

`aarch64-early-boot.yml` builds and runs the standalone AArch64 early-boot crate under
`experiments/hardware/arm64-early-boot` on an x86 runner under QEMU TCG. It is advisory and
non-required: it is registered in the merge-hold catalogue (`.github/ci-impact.toml`) with class
`advisory`, and that class is why it never blocks the merge. The QEMU `virt` harness builds the
flat image and runs the boot, power-off and fault cases; the two-serial device-tree case needs
QEMU 9.1.0 or newer and is skipped on the runner's QEMU 8.2 without failing the job.

The job `nvme-qemu` in `component-leaves.yml` runs the tests of `drivers/nvme`, `drivers/e1000e`,
`drivers/ahci` and `drivers/hda` against the controllers of QEMU, and those of `pci_core::bridge` against its PCI
bridges, when a change can affect one of them. It builds no kernel. A failure stops the merge. The job `native-xhci` also
builds the kernel profile `native-nvme-probe` and runs it with an emulated NVMe disk
(`tools/run_nvme.py`). A pass of either is no evidence for a physical disk.
It does the same with `native-hda` and an emulated sound card (`tools/run_hda.py`), with `test-h03-audio-hda` for a process that plays through it, and with `native-hda-beside` for that card beside an emulated disk and USB keyboard (the sound cases of `tools/run_nvme.py`).

`ci.yml` deliberately has no path filters. Skipping an entire workflow
could leave a required check pending. Main requires `host-quality`,
`qemu-smoke`, `privacy-commits` and `host-components`. The release rules
require `host-quality` and `qemu-smoke`. The four jobs have independent
checkouts and can run in parallel. For a pull request to main the
QEMU job first verifies the exact two parents of the tested merge. Only regular,
non-executable documentation Markdown, progress assessment JSON and the listed
website asset types under docs/pages and docs/pages-source can defer native
execution to the merge group. The summary records this as a scope decision,
never native evidence. Empty, mixed and uncertain changes run all cases.
The queue, main, manual runs, host checks, coverage and security checks retain
their previous tests. Revisit the list if native inputs begin consuming these files.

Superseded PR runs are cancelled through the existing concurrency groups.
A cancelled first attempt on the current head may instead be a deliberate
deferral. When merge-group jobs wait, `merge-queue-cleanup.yml` can cancel
unstarted pull request runs and record their run IDs in a cache key on
`main`. Before requesting a rerun, check the current head, attempt and
status, then look for the exact run ID among the hyphen-separated IDs in
`merge-queue-deferred-*` keys on `refs/heads/main` through the repository
monitor. Leave a recorded first attempt to the scheduled resumption pass.
A marker can outlive a rerun. Neither a cancellation nor a marker counts
as a passing check. See `deferral_markers` and `prioritise_pull_runs` in
[`merge_hold_recheck.py`](../tools/merge_hold_recheck.py).

The SMP workflow also protects the running main run; this does not guarantee
that every queued intermediate commit is executed separately.

The component matrix was reduced from 16 to 14 jobs at that time and has 20
today. They all start at once, for pull requests, merge groups and `main`:
until 22 December 2026 at most four ran at the same time, and with busy
runners each round of these short jobs then waited for a runner again.
`ui/native` is already checked in full in
`native-display-input.yml`. `artifact-store-core` has its own workflow, now
also with the scalar freestanding build flags from the former matrix entry.
No component test or native test case was removed for this change.

<a id="vaste-gereedschappen"></a>

## Pinned tools

| Component | Version/selection | Managed in |
|---|---|---|
| Runner | Default `ubuntu-24.04`, Linux x64 | `.github/workflows/` |
| Python on Ubuntu 24.04 | [3.15.3](https://www.python.org/downloads/release/python-3153/) | `.github/actions/setup-python/action.yml` |
| PyYAML for host tests | [6.0.5](https://pypi.org/project/PyYAML/6.0.5/), hashed CPython 3.15/Linux x64 wheel | `setup-python/requirements.txt` |
| Python coverage on host-quality | [7.18.1](https://pypi.org/project/coverage/7.18.1/), hashed CPython 3.15/Linux x64 wheel | `setup-python/coverage/requirements.txt` |
| Rust | 1.101.0 | `rust-toolchain.toml` and workflow steps |
| cargo-deny licence gate on host-quality | [0.22.3](https://github.com/EmbarkStudios/cargo-deny/releases/tag/0.22.3), musl release archive with its SHA-256 pinned | `.github/workflows/ci.yml` |
| Node | [26.15.1 LTS](https://nodejs.org/en/blog/release/v26.15.1) for prototype/NAS tests, the net-tls H2 OpenSSL peer and Copilot | CI and Copilot setup |
| QEMU, swtpm and libtpms of the gates on Ubuntu 24.04 | `11.2.0`, `0.10.2` and `0.10.3`, built on `main` (ADR-CI-EMULATORS-20261223) | `tools/ci/emulators/qemu-11.2.0.env` |
| QEMU x86/common/data, as the way back | `1:8.2.2+ds-0ubuntu1.18` | `.github/actions/setup-qemu/action.yml` |
| OVMF and SeaBIOS of the gates on Ubuntu 24.04 | `2026.11+ds-1` and `1.17.0-1`, Debian packages with their SHA-256 | `tools/ci/emulators/firmware.sha256` |
| OVMF and SeaBIOS, as the way back | `2024.02-2ubuntu0.10` and `1.16.3-2` | `.github/actions/setup-qemu/action.yml` |
| iPXE-QEMU | `1.21.1+git-20220113.fbbdc3926-0ubuntu2` | Same QEMU setup |
| swtpm / libtpms0 | `0.7.3-0ubuntu5.24.04.1` / `0.9.3-0ubuntu4.24.04.1` | The way back, same QEMU setup, where a job asks for `swtpm` |
| JavaScript coverage | [c8 12.0.0](https://github.com/bcoe/c8/releases/tag/v12.0.0), locked registry packages | `.github/tools/coverage/` |

Dependabot checks the CI Python requirements weekly and can open one version
update at a time. Each update requires verification of the
[PyYAML release](https://github.com/yaml/pyyaml/releases/tag/6.0.5),
or [coverage.py release](https://coverage.readthedocs.io/en/7.18.1/changes.html),
the applicable licence (MIT or Apache-2.0) and the Linux x64 wheel digest.
Both installations require matching hashes and binary packages and disable
dependency resolution. Only the host-quality job installs coverage.py.
The separate Ubuntu 26.04 system-Python profile retains its own version check.

The jobs on Ubuntu 24.04 use the emulators and firmware of ADR-CI-EMULATORS-20261223 and take only
two libraries from the bundle below. The jobs on Ubuntu 26.04 reuse one installation from
a pinned package bundle (release `ci-qemu-apt-20261111-r2`, ADR-CI-QEMU-BUNDLE-20261111).
The bundle contains the Ubuntu-signed indexes and packages; APT checks the
signature and hashes as it would for a normal source. If the bundle becomes
unavailable, setup falls back with a warning to the signed Ubuntu snapshot
**20261108T000000Z** and then the signed archive, with the same pins. Setup
checks exact package versions, `pc-q35-8.2`, TCG and the SHA256 of OVMF
CODE/VARS and the VGA ROM. There is no fallback to other tool versions.
Firmware paths:

The milestone, storage, volume, Files TEST and joint-service gates keep the disposable images of the job's `$NOS_BUILD_DIR/run`
in memory (`run-in-memory`), so a guest flush does not wait for the disk of the runner (#1271).
In `native-system` this includes the network and TCP steps, which have their own `NOS_BUILD_DIR`;
its other steps attach no volume.

```text
OS_OVMF_CODE=/usr/share/OVMF/OVMF_CODE_4M.fd
OS_OVMF_VARS=/usr/share/OVMF/OVMF_VARS_4M.fd
```

TCG and disposable images remain the regular test baseline; a dedicated server
is not a prerequisite. The only required KVM use is the native-scale2 twin, which
runs beside its TCG leg on the standard hosted runner (owner decision of 16 December
2026). GitHub gives that job an AMD or an Intel machine, and KVM delivers interrupts
differently on each, so one pass proves only the processor in `cpu.txt` (#1866). A
change to interrupts, the clock or processor state therefore also needs a run on the
kind that `cpu.txt` does not name, with `NOS_QEMU_ACCEL=kvm`. The SMP profiles retain their own
CPU counts and substantive checks. The existing guest and job time limits
are retained; any capacity problems must first be measured on the current run.

`ubuntu-24.04` fixes the distribution, not every byte of GitHub's VM image.
Setup therefore records `ImageOS`, `ImageVersion`, packages and firmware
hashes. Existing host libraries may change with the runner image.

### JavaScript coverage dependencies

The host job installs the private reporting tool in runner temporary storage
with `npm ci --ignore-scripts`. The lock records each package digest.
The dependency ranges in test-exclude 8.0.0 omit the patched releases of
[glob](https://github.com/advisories/GHSA-c6wh-w8c3-cv3g) and
[minimatch](https://github.com/advisories/GHSA-p9q2-3w37-w9wr).
The [coverage manifest](../.github/tools/coverage/package.json) pins glob and
minimatch for test-exclude until its upstream ranges allow patched versions.
The locked packages use ISC, MIT, BSD-3-Clause
and BlueOak-1.0.0 licences.
Recheck them on each weekly proposal with `npm audit`, `npm audit signatures`
and a comparison of both reports over the same UI and NAS V8 data.
Generate the tool inventory with `npm sbom --sbom-format=cyclonedx` after
the locked install in the temporary package directory. These dependencies are absent from the OS image.

<a id="cache-zonder-overgeslagen-controles"></a>

## Caching without skipped checks

The existing download caches are retained. The host Rust build cache now
has a key containing both a compatibility hash and a source SHA;
`restore-keys` reuses the latest matching cache. This allows a later source
version to save its updated intermediate artifacts. GitHub caches cannot be
overwritten under the same key.

All test and build steps continue to run after cache restoration. Native
disk images, acceptance reports and secrets are excluded from this cache.
The change is an execution optimization, not a measured speed claim.

<a id="host--en-qemu-controles"></a>

## Host and QEMU checks

`host-quality` retains the root Rust tests, Clippy/fmt, Python/JavaScript
tests and the progress/clean-tree check. `host-components` runs beside it, on
the same events and as strictly: the SDK workspace and the crates and
experiments with their own lock file, including quantum. The additional existing runner, preflight, harness, artifact-binding
and M6c host tests from PR #249 remain included. New configuration regression
tests guard runner selection, restricted permissions, pinned Action SHAs,
required gates and preservation of the combined component checks.

Within `host-quality`, the root Rust checks overlap the Python lanes on one runner.
Python stays in the foreground with a 15-minute timeout. Both exit statuses must
be zero. Cargo may reuse downloaded registry entries across lockfile changes.
Build outputs retain their manifest-specific keys. Coverage still runs on all events.

The component matrix groups suites with the same toolchain, features and scalar
build requirements. A change to any member selects the group. During the transition
from catalogue revision 58, a base plan that requests an old check name also
runs that manifest separately. Once the base requests the groups, the extra
executions disappear. The full component matrix then has ten entries.

On pull requests and merge groups, `host-quality` also checks the licences of
every Rust workspace whose `Cargo.lock` or a `Cargo.toml` inside it changed against the approved set in
`deny.toml` (`tools/deny_licences.py`). A change to `deny.toml` or to that tool
checks all gated workspaces. Vendored and third-party trees are not gated. A
licence outside the set fails the check; Specialist J reviews it, and an
approved licence is added as a per-crate exception with a reason.

The same workspaces are then checked against the RustSec advisory database
(`tools/deny_licences.py --check advisories`). A known vulnerability or another
advisory denied by default fails the check; the fix is a patched version, or a
reviewed ignore entry in `deny.toml` with the advisory ID and a reason. Only
changed workspaces are checked, so a newly published advisory fails the change
that touches that workspace rather than unrelated changes.

The main QEMU gate retains six starts:

| Check | Starts on complete success |
|---|---:|
| M6c normal storage | 1 |
| DocumentSession write and cold recovery | 2 |
| Native quantum job interface | 1 |
| SDK app with permission | 1 |
| SDK app with denied permission | 1 |

Host tests or a QEMU tool probe do not replace these native gates.
A failing test remains a failure; only best-effort artifact uploads tolerate
upload errors.

<a id="bewijs-en-testpakketten"></a>

## Evidence and test packages

The evidence workflows, including `ci.yml`, use `preserve-evidence` to
record source-bound reports in the run log and summary, then upload a
bounded compact artifact with three days of retention. Under the
[D1 distribution pause](CI-EVIDENCE.md#full-archive-for-revalidation-during-the-distribution-pause),
manual full selections are scanned on the runner. Full archives and
Windows test ZIPs remain unavailable for download from these runs.

The additional `qemu-smoke` selection contains only the known reports and
text logs; its manual full selection also excludes raw disk images and
binaries. Preflight writes to the job log, not to an assumed
`build/preflight.json`. See [CI-EVIDENCE.md](CI-EVIDENCE.md) for limits,
actual upload status and independent rechecking.

<a id="publieke-bijdragen-en-onderhoud"></a>

## Public contributions and maintenance

PR tests use `pull_request`, `contents: read` and checkout without persisted
credentials. There is no `pull_request_target` with executable PR code.
External Actions are pinned to full commit SHAs. The regression tests
prevent an old branch from silently reintroducing a self-hosted selector.

Copilot uses the same Python/QEMU pins, both Rust toolchains and Node.
Setup does not install a WSL runner or require KVM or firewall changes.
The required job ID is `copilot-setup-steps`. This setup is not a new
regular native acceptance gate.

Update pins deliberately with source/hash verification and actual host/native
gates. Historical package provenance is recorded in
[ci-packages-20261108.json](verification/ci-packages-20261108.json).
Rollback: a targeted revert through a PR, preserving other changes.
Product progress remains **41/100** in the recorded assessment; CI setup does
not close an OS criterion.

<a id="coderabbit-en-mergeblokkades"></a>

## CodeRabbit and merge blocks

The check of 8 November 2026 confirmed that the active main rule
`Bescherm main branch` listed only `host-quality` and `qemu-smoke` as required
status checks. At that checkpoint, review conversations also had to be
resolved and the branch had to be up to date. The required number of
approvals was zero. CodeRabbit can still block merging through a submitted
`CHANGES_REQUESTED` review or an open review conversation; a green
`CodeRabbit` check only means that the review task has finished.

On 30 December 2026 the effective [main rules](https://github.com/BaryonOS/BaryonOS/rules/25967588)
added `privacy-commits` and `host-components` alongside `host-quality`,
`qemu-smoke` and `merge-hold`. All five checks come from GitHub Actions
(app 15368). Both impact catalogues mark the four automatic core jobs
in `ci.yml` as required. Verify their names on pull requests and merge
groups against the effective rules before changing a producer.

Keep the existing hold until the remaining conditional gates, scan results
and acceptance releases for the exact commit are enforced on both paths.
A workflow omitted by a path filter cannot supply a required status.
The CodeQL alert threshold alone does not verify successful execution
of every selected language job.

GitHub applies the rule on review conversations when a pull request enters
the merge queue. Each poll of `merge-hold` also reads the group's own
conversations; two consecutive polls with an open one end the group. At the final
decision, `merge-hold` reads the group's own conversations in the same query
as the queue. An open conversation, a missing response or a different PR
number or head SHA blocks the group. The review bot needs about
five minutes after a pull request is marked ready: wait for its check, answer
and resolve its remarks, and only then queue. A check that ends without a
review because the bot's limit was reached counts as finished.

Graphify also begins when a pull request is marked ready, and its remarks count
as review conversations like any other. From 28 to 31 December 2026, 15 of 52
removals from the queue for a failed check came from remarks that it wrote after
the pull request was queued. Therefore:

1. Make the last push while the pull request is a draft and mark it ready at
   once, not only when the checks are green. The review usually takes six
   minutes, less than the checks. After a push to a ready pull request it can
   take 35 minutes: the first check ends without a review and a second one follows.
2. Queue only when Graphify's check on that commit has ended. If it has not
   ended after 45 minutes, or the service is down, the pull request may be queued
   without it. An outside service never stops all work.

New pushes to an open pull request cost the most time. Of the 78 pull requests
opened and merged on 31 December 2026, the 34 without a later push took a median
of 36 minutes to reach `main`, the other 44 took 80. Therefore:

1. Open a pull request when the work is finished and tested locally, not to see
   what the checks say. A draft may be pushed earlier as a backup, with `[skip ci]`.
2. Read all remarks of Graphify together, about six minutes after ready, and
   repair them in one push. Do not wait for the other checks first.
3. Merge `main` into the branch only for a conflict or a needed repair. Being
   behind is no reason: the queue tests the combination.

`.coderabbit.yaml` keeps automatic incremental reviews active and selects
`quiet`: important comments remain inline; other suggestions appear in the
summary. `auto_approvals.enabled: false` prevents new automatic rejections
and approvals by the bot. Docstring coverage remains a warning. The
configuration inherits the other configured review tools and project
instructions. No source path is excluded and the GitHub branch rules are
unchanged.

Existing rejections do not disappear because of this YAML. Check each
comment against the current source, fix valid defects and only then resolve
the corresponding conversation. Dismiss an old bot rejection only with a
reasoned explanation once the associated findings have been addressed.
An existing open substantive finding remains open; a settings change is
not evidence that the code is correct.

CodeRabbit reads the configuration from the PR branch. After integration,
update older branches with the current main content while preserving their
own changes. This is also necessary for old workflows still waiting for
removed self-hosted runners: rerunning the same old workflow does not change
the runner selection. Merge conflicts require separate integration that
preserves content. The counts and source versions from this check are
recorded in
[the CodeRabbit report](verification/coderabbit-unblock-20261108.json).

<a id="primaire-bronnen"></a>

## Primary sources

- GitHub. (n.d.). *GitHub-hosted runners reference*. Retrieved 8 November
  2026, from https://docs.github.com/en/actions/reference/runners/github-hosted-runners
- GitHub. (n.d.). *Workflow syntax for GitHub Actions*. Retrieved
  8 November 2026, from https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax
- GitHub. (n.d.). *Dependency caching reference*. Retrieved 8 November
  2026, from https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching
- GitHub. (n.d.). *Configure the development environment for agents on GitHub
  Actions*. Retrieved 8 November 2026, from
  https://docs.github.com/en/copilot/how-tos/copilot-on-github/customize-copilot/customize-cloud-agent/customize-the-agent-environment
- Canonical. (n.d.). *Ubuntu Snapshot Service*. https://snapshot.ubuntu.com/
- CodeRabbit. (2026, 1 November). *Configuration reference*.
  https://docs.coderabbit.ai/reference/configuration
- CodeRabbit. (n.d.). *Automatic Approvals*. Retrieved 8 November 2026,
  from https://docs.coderabbit.ai/pr-reviews/automatic-approvals
- CodeRabbit. (n.d.). *Configuration inheritance*. Retrieved
  8 November 2026, from https://docs.coderabbit.ai/configuration/configuration-inheritance
- CodeRabbit. (n.d.). *Configuration via YAML file*. Retrieved
  8 November 2026, from https://docs.coderabbit.ai/getting-started/yaml-configuration

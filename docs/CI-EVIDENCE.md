# CI test evidence independent of artefact quotas

**Decision:** ADR-CI-EVIDENCE-20261108. The test outcome, compact run evidence
and availability of a download are separate results. A failed GitHub upload
does not make a passing test fail. A failed test, build, validator or evidence
collector remains an error.

## Normal runs

The workflows that preserve evidence use
`.github/actions/preserve-evidence/action.yml`. The action reads only the
explicitly selected existing evidence and performs the following steps:

1. Before uploading, record the actual checkout SHA, GitHub SHA, run ID,
   attempt, job status and inventory. `tools/ci_evidence.py` writes these to
   the run log, job summary and `_meta/receipt.json` in a temporary directory.
2. Preserve compact UTF-8 reports and text logs with their original repository
   paths and SHA-256. JSON results are not rewritten. Binary builds, disk
   images, raw frames and ZIP files fall outside this selection. Missing,
   oversized and excluded files remain visible in the receipt.
3. Attempt to upload compact reports as `<old-artifact-name>-reports` with
   three-day retention and compression level 9. Only the upload tolerates
   storage errors. D1 pauses the full archive and separate package uploads.
4. Show the actual upload outcome through `steps.<id>.outcome`, with a download
   URL only on success. When a quota error occurs, the run evidence already
   written remains available.

The collector limits the preserved collection to 8 MiB and 500 files,
including its own receipt; an individual report defaults to at most 1 MiB.
The Rust Cobertura report in `ci.yml` explicitly uses `max-file-bytes: '4194304'`
(4 MiB) and is a required exact path. Run `43594581854` generated a
2,349,735-byte report that exceeded the default. This allowance preserves the
complete XML; it does not truncate the report or change coverage measurements.
The Python Cobertura caller also requires its exact path and explicitly permits
4 MiB. Run `45311246616` produced a 1,057,659-byte report; its tests passed, but
the first allowance of 1 MiB correctly failed to preserve the required evidence.
Run `52919773247` did the same at 2 MiB, when `main` stood at 2,096,778 bytes. The
report grew by about 36 kB a day between 12 and 30 December 2026, so 4 MiB lasts
about two months at that rate. Since then the step drops the indentation, a sixth of
the file; every line and count stays.
The caller retains the complete XML apart from that indentation and does not change coverage
measurements or missing-evidence failure.

The native window workflow preserves each phase's original `result.json` and
`serial.txt` in a separate compact proof collection. Each file is limited to
4 MiB, and the pair must fit within the unchanged 7 MiB payload budget plus
1 MiB receipt reserve. The workflow runs seven independent native legs, each
on its own runner with its own probe build: `native-scale1`, `native-scale2`,
`library` (library write, then cold recovery of that write's parent image in the
same leg), `switcher-scale1`, `switcher-scale2`, `leaf-loss` (the #589
lost-reply fallback, `--leaf-loss` at scale 1) and `qsim` (two local simulator
jobs from the native desktop launcher, FR-L04, `tools/run_window_qsim.py`). Each leg preserves its own
proof pair; the `library` leg preserves the write and cold pairs separately.
Required proof cannot be silently omitted for a missing file, individual-file
limit or aggregate-budget limit. Each leg's final collection,
`native-window-session-<leg>-evidence`, holds that leg's logs and manifests.
Host checks, the read-only compile and the
normal build with the Windows package keep their own collections. Phase
collections add no duplicate raw archive or package upload.

This separation addresses run `45311246725`: its successful scale-2 native job
produced a 1,553,981-byte result and 1,556,536-byte serial log that exceeded the
old per-file default. Runtime success remained distinct from the unavailable
complete report. Copies of one report and other phases must not compete with a
required original result/serial pair for the same compact budget. An uploaded
receipt or hash alone does not supply omitted report bytes for revalidation.

Other callers keep the 1 MiB default. The collector accepts per-call limits
up to 7 MiB, always reserving a fixed 1 MiB for the receipt within the unchanged
8 MiB total budget. Receipt metadata records the actual selected file limit.
The console contains small JSON reports and labelled log excerpts, with a
combined output budget of approximately 256 KiB. Truncated excerpts are
explicitly marked. Hidden files, symlinks and paths outside the checkout are
not followed. This is not a content-aware secrets scanner: the calling
workflow must select only non-sensitive evidence files intended for CI.

GitHub does not count run logs and job summaries towards the artefact storage
quota. Their normal retention still applies; this policy does not shorten it.

## Full archive for revalidation during the distribution pause

[D1](https://github.com/BaryonOS/BaryonOS/issues/849#issuecomment-7391161885)
pauses Windows QEMU package distribution. A full archive can include the
same ZIP, firmware or disk images. The shared evidence action therefore
also pauses all optional full uploads. A manual `full_evidence` request
still runs the tests and scans the full selection. Only the compact reports
can be uploaded. A request cannot override the pause.

Retain raw disk images, pixels and build bytes privately for independent
revalidation. In `native-window-session.yml`, retain each required leg's
`build/window-session-ci/<leg>/` directory from the same run and source
commit. The library write and cold runs are both in
the `library` leg; the switcher profiles are in `switcher-scale1` and
`switcher-scale2`; the lost-reply fallback run is in `leaf-loss`; the two
FR-L04 simulator jobs are in `qsim`.
`docs/verification/materiaal-library-20261102/verify-ci-artifact.py` is a
historical example: it expects the earlier fixed `build/library-ci-640/data`
layout, its source fingerprint and the former shared `probe/` directory, and
does not apply to the per-leg layout unchanged.
Compact reports and hashes cannot replace raw bytes. Acceptance
requiring raw bytes remains open without that evidence.

## Downloadable Windows test packages

`windows-qemu-test-version.yml` and `native-window-session.yml` still build
and check the ZIP. Both the separate download and the copy in the full
archive remain paused for every event. Existing artefacts retain their
original expiry. Resumption requires review of the exact distribution under
the [D2 specification](legal/j20-d2-distribution-repair.md) and explicit
project owner approval.

The job summary states separately whether a **verified download** is available.
If an upload fails, an earlier test fails or a package step is skipped, no
Windows test version has been delivered. Existing native tests and package
validation remain mandatory. This does not demonstrate execution of the ZIP
on Windows.

## Quotas and existing artefacts

The repair deletes no old evidence archives and changes no billing or
repository permissions. Current account-wide storage could not be fully
inventoried in this session. The checked recent run-specific artefact lists
were empty; this does not establish total storage usage.

Shorter retention applies to new uploads. Old artefacts keep their existing
expiry dates. For targeted cleanup: first inventory names, runs, dates and
sizes; preserve required acceptance evidence; delete only the selected
outdated artefacts. Do not delete complete runs to free storage, because that
also removes the run-log fallback. GitHub may need 6–12 hours to recalculate
storage usage. The workflow no longer needs to wait for that calculation to
establish its test outcome.

## Workflow syntax validation

The required `host-quality` job runs actionlint v1.7.12 immediately after
checkout. It checks GitHub Actions YAML, expressions, and workflow semantics.
The invocation uses `-shellcheck= -pyflakes=` because shell and Python quality
remain owned by the existing required checks; this step does not claim those
optional integrations.

The job downloads only `actionlint_1.7.12_linux_amd64.tar.gz`, verifies SHA-256
`8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8`, and
extracts only the `actionlint` executable into the runner's temporary directory.
The upstream `v1.7.12` tag points directly to commit
`914e7df21a07ef503a81201c76d2b11c789d3fca`; the release was published on
March 30, 2026, under the MIT license. The tag commit is unsigned. The verified
release checksum therefore detects asset substitution relative to the upstream
checksum list, but it is not a signed provenance chain or an audit of the
actionlint source and build process.

## Coverage tool binary

The required `host-quality` job no longer compiles cargo-llvm-cov from source
on every run (#494 B3). It downloads only
`cargo-llvm-cov-x86_64-unknown-linux-gnu.tar.gz` from the upstream `v0.9.4`
release, verifies SHA-256
`d01fe75620737e7319bedcee93cd3a44d312ed0c0702cff6d4ea3e1a1f98b482`, extracts
only the `cargo-llvm-cov` executable and checks the reported version. The
`v0.9.4` tag points directly to commit
`72dbaf99c6db8ca85e6f85bf01796a679a3f6d23`; the release was published on
December 6, 2026, under Apache-2.0 or MIT. The pinned value equals the
digest that GitHub records for the release asset, and GitHub lists two
artifact attestations for that digest (read through the REST API on
December 23, 2026; not verified in CI). One is a release attestation; the
SLSA provenance attestation names commit
`8af56c1d49eaa122162f8194c963f26fd4b2d2c5` on `main`, the parent of the tag
commit, because the release workflow starts from `main` and creates the tag.
The tag commit itself is unsigned. The checksum detects asset substitution; it
is not an audit of the cargo-llvm-cov source or build.

The host build cache also holds `target/llvm-cov-target`. By default,
cargo-llvm-cov cleans the artifacts that could affect coverage results before
each run, and only a push to `main` saves the cache. A restored entry is
therefore expected to shorten the build without changing a test verdict or a
coverage report. That clean step is best effort: upstream reports a failed
`cargo clean` as a warning, after which stale test binaries of a measured
package could enter the report. The build-time gain has not yet been measured
on a warm CI run.

## Parallel Rust coverage

The root coverage command uses [cargo-nextest 0.9.154](https://github.com/nextest-rs/nextest/releases/tag/cargo-nextest-0.9.154)
(Nextest contributors, 14 December 2026, Apache-2.0 or MIT). The Linux
x86-64 GNU archive has SHA-256
`4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31`.
The digest matches the upstream release asset. The binary reports commit
`9849ad24192005e6bea8180681ceb80686fcd5ee`. CI checks the archive before
extracting the executable and verifies its release. The weekly version check
tracks the runner's own tags.

`.github/actions/setup-nextest` holds this installation. The window session host
tests use the same release: Cargo starts their test programs one after another,
and most of the time only one processor worked. Cargo still runs the doc tests.

Four isolated test processes share the compiled binaries. Separate LLVM
profiles avoid contention on instrumented counters during storage fault
tests. [The coverage integration](https://nexte.st/docs/integrations/test-coverage/)
merges profiles after execution. Keep the explicit empty configuration,
zero retries and failure on empty selection. Report ignored tests. The
existing checked profile, package list, crash tests, doctest commands and
native gates retain their own requirements. A test needing shared state
must exercise that interaction within one case. Nextest does not run
doctests. The previous instrumented invocation used Cargo's tests-only mode.

On 28 December 2026 a Linux x86-64 host comparison on
`a6dad834a118c94ee395508ea713c05b3255fec4` used Rust 1.100.0,
cargo-llvm-cov 0.9.4, two build jobs, four test workers and separate
target directories. Both invocations passed the same 1,754 tests and
ignored the same nine cases by package, target and test name. The
Cobertura reports contained the same 39,762 file and line pairs and
the same 37,682 covered pairs. The elapsed times including compilation
were 375.62 s and 181.75 s respectively. The processes overlapped on
one host. This sample does not predict queue or hosted runner times.

A disposable Cargo fixture configured a default filter to hide a failing
test and enabled two retries. The control reported only the passing case.
The explicit configuration ran both cases, preserved a third ignored
case and failed with exit 100. An empty selection failed with exit 4.

For regression checks compare the complete package, target and test names,
ignored cases and covered source lines on identical inputs. Restore the
previous runner by reverting this change through the protected queue.

## Validation and rollback

`python3 -B -m unittest discover -s tests -p 'test_ci_evidence*.py'`
checks only the evidence helper on the host. `host-quality` now also runs this
check. Existing native test commands and gates are unchanged. Locally
simulated upload outcomes are not actual GitHub uploads or new QEMU acceptance.

Rollback: revert the CI evidence commit through a PR. This restores the old
upload steps and their blocking behaviour. Do not remove source, progress
or evidence changes from other commits.

## Primary sources

GitHub. (n.d.). *GitHub Actions billing*. Retrieved November 8, 2026,
from https://docs.github.com/en/billing/concepts/product-billing/github-actions

GitHub. (n.d.). *Contexts reference*. Retrieved November 8, 2026,
from https://docs.github.com/en/actions/reference/workflows-and-actions/contexts

GitHub. (n.d.). *Metadata syntax reference*. Retrieved November 8, 2026,
from https://docs.github.com/en/actions/reference/workflows-and-actions/metadata-syntax

GitHub. (n.d.). *Workflow commands for GitHub Actions*. Retrieved
November 8, 2026, from
https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-commands

GitHub Actions. (n.d.). *upload-artifact* [Source code and documentation].
Retrieved November 8, 2026, from https://github.com/actions/upload-artifact

rhysd. (2026). *actionlint v1.7.12 release*.
https://github.com/rhysd/actionlint/releases/tag/v1.7.12

rhysd. (2026). *actionlint v1.7.12 checksums*.
https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_checksums.txt

rhysd. (2026). *actionlint source at v1.7.12*.
https://github.com/rhysd/actionlint/tree/914e7df21a07ef503a81201c76d2b11c789d3fca

taiki-e. (2026). *cargo-llvm-cov v0.9.4 release*.
https://github.com/taiki-e/cargo-llvm-cov/releases/tag/v0.9.4

taiki-e. (2026). *cargo-llvm-cov source at v0.9.4*.
https://github.com/taiki-e/cargo-llvm-cov/tree/72dbaf99c6db8ca85e6f85bf01796a679a3f6d23

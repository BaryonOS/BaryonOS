# ADR-CI-RUST-SCAN-20261222 — The Rust scan in the merge queue only where it can find something

**Status:** accepted by the project owner on 22 December 2026 (20:49 UTC), with the conditions below.

**Context:** `Analyze (rust)` takes 10 to 14 minutes and usually ends last in a merge group. The same code
is scanned on the pull request before the merge and on `main` after it. GitHub's merge protection for code
scanning does not apply to merge groups
([documentation](https://docs.github.com/en/code-security/concepts/code-scanning/merge-protection)); the queue
waits for this scan because `merge-hold` requires the job.

**Decision:** a merge group leaves the Rust scan out only when no changed file can affect it.

- The rule is `rust_scan` in `tools/merge_hold.py`, always taken from the trusted base, so a pull request
  cannot relax the rule for itself. The workflow step that asks the rule comes from the queue commit, as every
  workflow does; a change of it is a protected-file change and is reviewed outside the CI workstream.
- It judges the whole merge group: the difference between `main` and the queue commit, with every entry ahead.
- It names what is safe, not what is dangerous: text and evidence of a listed file type, host tests, the runners
  that start a finished image and the Windows launcher. Rust sources, manifests, lockfiles, toolchain, Cargo and linker
  configuration, C and assembly, vendored code, build and scan scripts, workflows and every unknown kind of
  file run the scan, also when they are stored below `docs/` or `tests/`. So do the four runners that a build
  script imports to compile programs; a test derives them from the imports.
- Any doubt runs the full scan: an unreadable difference, a plan that is not a selection, or a failed decision
  step. That step is the only one outside evidence storage that may fail without failing its job.
- The job always runs and reports, so the required gate cannot hang. The job prints why
  it scanned or not. `merge-hold` prints the answer of the rule for its own base and refers to the job: when
  an entry ahead lands between the two, the job can rightly leave out a scan that `merge-hold` still expected.
- Scans on pull requests, on `main` and on the schedule do not change.

**Consequences:** a finding that only the combination of two entries causes is found by the scan of `main`,
after the merge instead of before it. That combination needs a Rust change in the group, and then the scan runs.
In the week before the decision the rule would have covered 77 of 391 merges taken alone, and 50 of them also
together with the merge just before it.

**Rollback:** let `rust_scan` return `False`, or revert the change; that pull request itself runs the full scan.

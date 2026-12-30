# ADR-CI-PR-SELECTION-20261223 — A pull request runs the tests of the parts it changes

**Status:** decided by the project owner on 23 December 2026, recorded in
[#494](https://github.com/BaryonOS/BaryonOS/issues/494): a pull request may run only the basic
checks, the security scans and the tests of the changed parts, while the merge queue keeps testing
everything before anything reaches `main`.

## Context

One input set, `native`, matches nearly every source file. A change to one desktop app therefore
started every native workflow, also those that never build the desktop.

Measured on 23 December 2026, over the 460 changes since 14 December that started native tests:

- About one change in ten touches only desktop sources. Those skip about 42% of their native test
  time: 91 of 215 runner minutes each.
- Over all changes that is about 4% of the native test time of pull requests. Most changes also touch
  the kernel, shared crates or build tools, and those must still run everything.

**Decision:**

1. **One part: the desktop.** `policy.unrelated.desktop` lists its source files. Eleven native
   workflows that do not build it skip a pull request that changes nothing else. Other candidate
   parts together saved about two points and are not worth their rules.
2. **The queue stays complete.** The lists do not count on `merge_group`. The basic checks, the
   security scans, the reviews and the merge conditions do not change.
3. **When in doubt, everything runs.** The lists name what may be skipped, never what must run. A
   new directory, a build file, a shared crate, a workflow or a tool starts everything.
4. **Each job checks itself.** After its build, `ci_impact.py built` reads the dependency files that
   cargo wrote and fails when the compiler read a skipped part. A new dependency on the desktop
   fails in the pull request that adds it.

## Evidence

- Trial: every file of the list replaced by text that cannot compile, then all the workflows run.
  The eleven pass. The control `native-hid-input`, which builds a desktop app, fails. The trial
  also found that `nas-core` reads desktop crates through `cargo fmt --all`, so it is not on the list.
- Replay of 790 failed pull request runs of twelve candidate workflows: 18 would not have started. In
  16 of them no job ran, because the workflow file was invalid. The other two are a power and a
  TPM failure on changes to desktop sources that those jobs do not build. The queue runs both.
- The first draft relied on build logs and missed that `native-hid-input` links a desktop app. That
  failure (run 51201058214) is now a test.

## Limits

- `ci_impact.py built` sees what the compiler reads. A test build writes paths relative to its own
  workspace; a skipped file whose ending also exists elsewhere, such as `src/lib.rs`, is then only
  recognised by its crate name. A script that starts to read a desktop file as data is
  found by the queue, not on the pull request.
- A fault that only a skipped workflow shows now appears in the queue, which costs other pull
  requests a round. This is the measure for going back.

**Rollback:** compare two weeks before and after for the queue rounds that fail in a workflow that the
pull request skipped through this list. More than one such round a week, or one fault that the
queue also misses, ends the selection: remove `unrelated` from the catalogue and the patterns from
the workflows. Nothing else depends on them.

## Amendment of 30 December 2026 — visitor site regression test

Item 1 also permits one file, `tests/test_pages_site.py`, in `policy.unrelated.site`
for `native-smp` and `signed-updates` on pull requests. This decision applies the
[CI test selection mandate](../../.agents/roles/specialist_ci.md) to
[the site change in #2194](https://github.com/BaryonOS/BaryonOS/pull/2194).
That change touched 289 paths. Only this test was outside `docs/`. The
[experimental SMP job](https://github.com/BaryonOS/BaryonOS/actions/runs/52695116263)
needed a second attempt. Its failure has not been attributed to the site.

The existing host-quality gate still checks the generated pages and runs the test.
The workflow contract checks the Python and shell execution paths of automatic
jobs for a dependency on this file. The compiler input check still applies.
Any other path outside each workflow's existing exclusions starts that workflow.
The queue ignores this additional exclusion. Replaying all 289 paths locally
changed the expected pull request gate count from 65 to 59 and kept all 65
merge group gates. This is a selection result only.

Items 2–4 and the rollback thresholds above still apply. If either workflow
starts consuming the test, remove its site exclusion from the trigger and both
catalogues in the same change and update the contract tests.

### Extension to the remaining checked site filters on 30 December 2026

The same single-file exclusion applies to the workflows with the
`@nonnative` filter except `nas-core` and `native-system`. The NAS workspace
job lacks the compiler input check. Both workflows retain their existing
triggers. Each participating workflow explicitly lists `site` in the
catalogue and the exact test path in its pull request trigger. Adding a
workflow to `@nonnative` does not grant this exclusion.

The automatic job closure check covers all participating harnesses. The
compiler input check and the original rollback criteria still apply.
Replay of the 289 paths from #2194 against the previous and proposed
catalogues changed the expected pull request gate count from 59 to 28.
The merge group retained all 65 expected gates and the push retained 78.
Mixed changes to a build input and a 301-path change retained their gates.
These counts describe selection, without measuring elapsed time.

# CI contract: impact catalogue and selector

Status: phase 4 of issue #494 (current, ADR-CI-SELECTION-20261124 on top of
ADR-CI-GATE-ENFORCEMENT-20261124). `policy.mode = "select"`: on pull requests,
`component-leaves.yml` runs only the selected leaf variants, and
`app-management-quality.yml` and `net-tls-quality.yml` run only when selected
(see "Selection"). Every other workflow still runs everything its triggers
start. Phase 3 introduced the enforcement below, which stays unchanged: the required
`merge-hold` check recomputes the plan from base-side code and blocks until
every applicable automatic gate has passed on the pull request head (see
"Enforcement"). `host-quality` fails on an invalid catalogue or on drift
between the catalogue, the workflows and the sources. Every workflow still
starts on its own triggers and path filters. Phase 2a (PR #499) added the data
model and the selector; phase 2b (PR #501) recorded shadow plans in CI.

Files:

- `.github/ci-impact.toml`: the catalogue (data only).
- `tools/ci_impact.py`: the selector, one self-contained standard-library file.
- `tools/tests/test_ci_impact.py`: unit tests with temporary git repositories.
- `tools/merge_hold.py` and `tools/tests/test_merge_hold.py`: the enforcing
  required check (phase 3) and its tests with a fake API.

## Invariants

- A plan never narrows on doubt. Every runtime error, missing history, invalid
  trusted catalogue, central input or unknown path yields `mode = "full"` with
  a `fallback` code, and `plan` exits 0. Only usage errors exit 2.
- Full mode selects only automatic `core` and `rwa` executions whose workflow
  has the event. It never selects `manual`, `operational`, `advisory` or
  `publication` executions.
- Policy comes from the trusted base: the catalogue is read from the base
  commit, never from the change under test.
- A pull request cannot shrink its own expected gate set: merge-hold runs the
  base commit's `tools/merge_hold.py` and `tools/ci_impact.py`, never the
  pull request's copies.
- "Not applicable" (filtered out, another target branch, a false job
  condition) is reported and never counts as a pass. A plan proves no gate
  result; only the gate's own successful run does.
- Selection is separate from evidence collection (`tools/ci_evidence.py`).
  Selection decides before anything runs and widens on error; evidence
  collection runs afterwards and fails the job on error.

## Classes and obligations

| Class | Meaning | Obligation |
|---|---|---|
| `core` | Always runs on its events (host-quality, host-components, privacy-commits, qemu-smoke, merge-hold, CodeQL `analyze`). | Must be automatic and unconditional. Always selected. |
| `rwa` | Required when affected. | Needs a workflow `obligation` citation and inputs (`cargo`, `inputs` or `input_sets`). Selected when an input changes; always selected in full mode. |
| `advisory` | Informative automatic job. | Never required; never selected. |
| `manual` | Runs only on dispatch or an opt-in label. | Never automatic; never selected. |
| `operational` | Repository maintenance (schedules, queue cleanup). | Never selected. |
| `publication` | Publishes or uploads (coverage upload, history audit). | Never selected; not acceptance evidence. |

A `core` or `rwa` job must not need, directly or through other jobs, a job
of a class that is never selected: GitHub would skip the selected gate when
its prerequisite does not run. `validate` rejects such a catalogue; no real
job does this today.

`experimental-m3-m4-smp` in `native-smp.yml` is automatic and blocking despite
its name, so it is registered as `rwa`. `windows-qemu-test-version.yml` is
registered as `advisory`; the project owner may promote it.
`reproducibility.yml` was promoted from `advisory` to `rwa` in #1262, on N = 199
first-attempt successes in the last 200 completed push runs on `main` (18 to 22
December 2026). The one failure,
[run 50377844830](https://github.com/BaryonOS/BaryonOS/actions/runs/50377844830),
was a network error at GitHub during checkout in the compare job, not a
difference between builds. A failed build skips the comparison; merge-hold then
fails on both. Nothing in the workflow retries a build or a comparison.
`native-network-slirp` in `net-broker-quality.yml` depends on the runner's real
DNS and internet access and is non-required by design, so it is registered as
`advisory` too.

## Catalogue schema (version 1)

Top level: `schema_version = 1`, integer `revision` (bump on every change),
`[policy]`, `[input_sets]`, `[[crate_escape]]` and `[[workflow]]`. Unknown keys
are rejected.

`[policy]`

- `mode`: `shadow`, `enforce`, `select` or `full`.
  - `shadow`: merge-hold reports the applicable gates but does not block on
    them (emergency switch for the enforcement itself).
  - `enforce` (phase 3): merge-hold blocks on the applicable gates; workflows
    run everything their own triggers start.
  - `select` (phase 4): as `enforce`, and workflows with a `select` job skip
    executions the plan does not select.
  - `full`: the selection rollback. Every plan becomes full with fallback
    `policy-rollback`, so every workflow that its own path filter starts runs
    everything (see "Tooling metadata"), while merge-hold still verifies every
    applicable gate.
- `[policy.budgets]` (required): `pull_request_wait_minutes` and
  `merge_group_wait_minutes`, integers from 0 to 80 (below the 90-minute
  merge-hold timeout). merge-hold reads them from the trusted base.
- `always_full`: globs whose change forces a full plan (all of `.github/**`,
  every `Cargo.lock`, `rust-toolchain.toml`, root `Cargo.toml`,
  `sdk/Cargo.toml`, `.gitattributes`, the build helpers, the selector and the
  catalogue). `validate` requires the tool configuration that cargo, rustfmt
  and clippy read from any ancestor directory, in root and `**/` form:
  `rustfmt.toml`, `.rustfmt.toml`, `clippy.toml`, `.clippy.toml`,
  `rust-toolchain*` and `.cargo/**`.
- `inert`: metadata globs; equal to the workflows' metadata `paths-ignore`
  and referenced from triggers as `"@metadata"`.
- `core_only`: globs read only by the always-running core gates.
- `"@nonnative"` (#494, phase 5 C2): `inert` followed by `core_only`, in that
  order, as one `paths_ignore` macro. `validate` accepts it only on the
  `pull_request` trigger of a workflow whose `push` trigger exists, applies to
  `main` and uses `"@metadata"`: that push run is the post-merge backstop. Its gate may leave
  out only what the queue passed on that commit (ADR-CI-MAIN-REPEATS-20261223).
  When a workflow uses it, `validate` also rejects a `core_only` pattern that
  names or contains an `always_full` path (each pattern matched against the
  other as a literal path). A partial overlap such as `plugins/**` with
  `**/Cargo.lock` is caught by a host-quality test instead: no tracked path may
  match both lists.
- `[policy.unrelated]` (ADR-CI-PR-SELECTION-20261223): named lists of source
  files of a part that some workflows do not build. `trigger.pull_request`
  names them in `unrelated`, next to `"@metadata"` or `"@nonnative"`, and the
  workflow YAML lists the literal patterns after the macro. A pull request
  that changes only such files does not start the workflow, and merge-hold
  does not await it there. **The merge queue ignores these lists**, so it runs
  the workflow; `validate` therefore accepts them only on a workflow that also
  runs on `merge_group`. A path outside every list, a build file or an
  `always_full` path starts everything. After its own build, each job of such
  a workflow runs `ci_impact.py built`, which fails when the compiler read a
  file of a skipped part.
- `[policy.events]`: one entry per event. `push` and `schedule` must be
  `full`; `validate` rejects anything else, and the selector also plans these
  two events as full whatever the catalogue says. `merge_group` must be
  `select` or `full` (ADR-CI-MERGE-GROUP-SELECT-20261126); the selector plans
  it as full (`merge-group`) under any policy but `select`, `full` being the
  rollback. `workflow_dispatch` must be `full` or `manual`. `pull_request` may
  be `select`, `full` or `manual`.

`[input_sets]`: named glob lists. `native` covers the integrated QEMU suites.

`[[crate_escape]]`: `crate` (directory), `when` (`always`: whenever the crate is
in a closure; `root`: only when it is the gate's own root, for tests and
binaries), `inputs` (globs) and `evidence` (`file:line`). `root` is allowed
only when the escaping file is compiled for the crate as a root alone: under
`tests/`, `benches/`, `examples/` or `src/bin/`, `src/main.rs`, a declared
`[[bin]]`, `[[test]]`, `[[example]]` or `[[bench]]` path, or a file reached
only from those. Library source needs `always`, even inside `#[cfg(test)]`,
which `coverage` cannot see; it reports `escape-scope-mismatch` otherwise.

`[[workflow]]`: `path`, `owner` (required, a non-empty string; `validate`
rejects a workflow without it; the current convention is `owner = "ci-owner"`),
`granularity`
(`variant`, `job` or `workflow`), `events` (exact `on` keys), `obligation`
(a list of `{ cite = "file", anchor = "<text on one line of it>" }`, without a
line number: every edit above a cited line would change the catalogue) and `trigger.<event>` for `pull_request`,
`push` and `merge_group` with verbatim `types`, `branches`, `paths` or
`paths_ignore`, plus `unrelated` for `pull_request`. `paths_ignore` may name a macro instead: `"@metadata"` or, on
`pull_request` only, `"@nonnative"`; the workflow YAML lists its literal
expansion, which `coverage` compares in order.

`[[workflow.job]]`: `id`, verbatim `name`, `class`, `activation` (`automatic`,
`dispatch`, `schedule`, `workflow-run`, `label:<name>` or
`push-branch:<branch>`), verbatim
`condition` (the job `if`; for a `core` or `rwa` job it must be decidable on
every automatic event of its workflow, see "Job conditions"), `needs`,
`timeout_minutes`, `max_parallel`,
`cargo` (root manifests), `input_sets`, `inputs`, `evidence`
(preserve-evidence `name` values) and `ruleset_required`.

`[[workflow.job.variant]]` (or an inline `variant = [...]` array): `id`, rendered
`check_name`, verbatim `matrix`, optional `cargo`, `input_sets`, `inputs` and
`evidence`. A runtime matrix is one variant with `id = "*"` and
`dynamic = true`. Its `matrix` is the verbatim table with expression axes, or,
when the workflow gives the whole matrix as one expression (for example
`matrix: ${{ fromJSON(needs.prepare.outputs.matrix) }}`), that expression
string; `coverage` compares either form with the workflow. A static variant's
`matrix` must be a table.

Workflow paths are `.github/workflows/<id>.yml` (or `.yaml`) with an id of
`[A-Za-z0-9_][A-Za-z0-9_-]*`; job ids match `[A-Za-z_][A-Za-z0-9_-]*` and
variant ids `[A-Za-z0-9_.*-]+`. The step summary escapes every table cell
(`&`, `|`, `<`, `>`, `[`, `]` and backticks become HTML entities), so even a
hostile head catalogue listed in a bootstrap plan cannot inject Markdown or
HTML.

Execution ids are `<workflow stem>#<job id>[/<variant id>]`, for example
`component-leaves#component-quality/image-viewer`. Execution ids and rendered
check names are unique across the catalogue.

Globs use the GitHub path-filter dialect restricted to `*` (within one path
segment) and `**` (across segments); `validate` rejects `?`, `[`, `]`, `+`, a
leading `/` or `!`, backslashes and `.` or `..` segments. As in GitHub, a `**/`
at the start of a segment matches zero or more whole directories:
`**/rustfmt.toml` matches `rustfmt.toml` and `a/b/rustfmt.toml`, and
`a/**/b.rs` matches `a/b.rs`. A single `*` never crosses `/`. The root forms
that `validate` also requires are therefore redundant but harmless.

### Job conditions

`condition_value` evaluates a small subset of GitHub expressions, not the
full language: `github.event_name` compared with a string literal
(case-insensitive, as GitHub compares strings), `inputs.<name>` as a truth
value (null outside `workflow_dispatch`), `needs.select.outputs.<key>`
compared with a literal (the phase-4 selection output), `!`, `&&`, `||` and
parentheses, optionally inside `${{ }}`. Anything else, including status
functions such as `always()` and `!cancelled()`, `contains()` and other
contexts, is undecidable. A `core` or `rwa` job runs on an event when its own
condition holds and every `needs` prerequisite runs; an undecidable own
condition makes the job undecidable whatever its prerequisites do (a status
function such as `always()` runs a job after a skipped prerequisite). A
runtime-matrix (`dynamic`) check name of a `core` or `rwa` job needs literal
text besides its `${{ }}` parts, so merge-hold's template match cannot match
every job of a run. `validate` rejects a
`core` or `rwa` job whose start is undecidable on any of `pull_request`,
`push` or `merge_group` in its workflow (`condition-undecidable`). The plan
excludes a job whose condition, or a prerequisite's, is false on the event
(`condition-false`), so merge-hold never expects a job GitHub skips by design.

Branch filters (`trigger.<event>.branches`) use the path glob dialect: `*`
within one segment, `**` across segments. Negation (`!`) and `?`, `[`, `]`,
`+` are rejected; `branches-ignore` and tag filters are not modelled.

## Input derivation

An execution's inputs are its `inputs`, its input sets and the Cargo closure
of its `cargo` roots. The closure is derived, not listed:

- path dependencies in `[dependencies]`, `[dev-dependencies]`,
  `[build-dependencies]` and their `target.*` forms, including optional ones,
  each contributing `<crate dir>/**`;
- manifest target paths outside the crate (`lib`, `package.build`, and for
  roots also `bin`, `test`, `example` and `bench`);
- registered crate escapes for `#[path]`, `include_str!`, `include_bytes!` and
  runtime `env!("CARGO_MANIFEST_DIR")` joins;
- every ancestor `Cargo.toml` of a root directory up to the repository root,
  because cargo reads it as a potential workspace root.

A declared path dependency contributes `<dir>/**` even where its manifest is
absent. A root manifest absent at the merge base, base and head gives
`cargo-manifest-missing`; a git read error (not absence) gives
`git-read-failed`.

The closure is the union over the merge base, the base tip and the head, so an
added or removed dependency is followed either way. `workspace = true`
dependencies and `[patch]` or `[replace]` tables are not resolved and force a
full plan (`cargo-workspace-inheritance`, `cargo-patch-unresolved`). An
explicit `[package] workspace = "<path>"` in any closure manifest forces a full
plan too (`cargo-explicit-workspace`), because that workspace root can lie
outside the ancestor walk; no tracked manifest sets it today. Cargo's legacy
`[project]` alias of `[package]` forces a full plan as well
(`cargo-legacy-project-table`). Ancestor
manifests are read at every revision too, because a workspace root's
`[patch]` or `[replace]` applies to all its members.

## Plan algorithm and precedence

0. Applicability: a workflow applies when it has the event and, if it has a
   `branches` filter for that event, the target branch matches it:
   `--base-ref` for `pull_request` and `merge_group` (without one the filter
   is unknown and the workflow counts as applicable, which only widens a
   listing), `--base-ref` or `main` for `push`.
1. Event: `workflow_dispatch` with a base and a `manual` policy gives
   `mode = "manual"` (nothing selected).
   `push` and `schedule` are full by policy (`push-main`, `schedule`), and
   `merge_group` is full (`merge-group`) unless its policy is `select`; the
   diff is still recorded. A `select` `merge_group` plan narrows like a
   `pull_request` plan from the diff between `--base-sha` and the queue
   commit; merge-hold passes the trusted base T (see **merge_group** below),
   so the diff covers every entry ahead. A push whose `before`
   is empty, all zeros or not an ancestor gives `push-unknown-before`.
   A `workflow_dispatch` or `schedule` run without a base has no trusted
   catalogue: the plan is full with `no-trusted-base`, `selector.trusted` is
   false, and the head catalogue only lists the executions.
2. Trusted policy: the base commit must contain both the catalogue and
   `tools/ci_impact.py`; otherwise the plan is full with
   `bootstrap-no-base-catalogue` (the introducing pull request) and lists the
   executions from the head catalogue for information. An invalid base
   catalogue gives `invalid-trusted-catalogue`.
3. History: missing commits are fetched with `--depth=1`; the merge base is
   searched with bounded `--deepen` steps. Failures give `fetch-failed` or
   `missing-history`. More than one best merge base (a criss-cross history,
   `git merge-base --all`) gives `ambiguous-merge-base`. In a shallow
   repository a single visible merge base may hide a newer one behind the
   shallow boundary, so it is accepted only after `git fetch --unshallow`
   succeeds and the repository is complete; the merge base is then
   recomputed. Otherwise, or with `--no-fetch`, the plan is full with
   `shallow-history`. For a pull request, a tested merge commit must have the
   base and head as parents (`merge-ref-mismatch`).
4. Diff: `git diff --name-status -z --find-renames <merge base> <head>`.
   Renames and copies contribute the old and the new path, deletions the old
   path. An unknown status or more than 5000 paths gives full.
5. Classification of each changed path, in order: `always_full` (full,
   `always-full`), any execution input (selects it), `core_only` or `inert`
   (nothing), otherwise `unknown-path` with reason `unknown-path:<path>`.
6. Closure: core executions are always selected; `needs` pull in upstream
   jobs; `job` granularity selects all variants of a job; `workflow`
   granularity selects every automatic execution of the workflow.
7. Filter visibility: each selected execution reports `blocked_by_filter`
   when its own workflow path filter would keep it from starting.
   `filter_eval_uncertain` is set for zero or more than 300 changed files;
   `blocked_by_filter` is then `null` (unknown) for every filtered workflow,
   never a definite `true` or `false`.
   On a `merge_group` `select` plan, `pull_request_filter_blocked` lists the
   workflows whose own recorded `pull_request` path filter certainly keeps
   them from starting for this diff (ADR-CI-MERGE-GROUP-SELECT-20261126); it
   is empty on every other plan and for zero or more than 300 changed files,
   and a workflow without a `pull_request` filter, with a negated pattern or
   with both `paths` and `paths-ignore` is never listed.

## Plan schema

`baryonos.ci-impact.plan`, version 1, canonical JSON with sorted keys and
ASCII escapes (control characters in paths never reach logs raw):

- `catalogue`: `path`, `source_sha`, `blob`, `revision`;
- `selector`: `blob` of the executing file, `base_blob`, `trusted` (equal);
- `event`, `ref` (the `--base-ref`, possibly empty), `policy_mode`, `mode`
  (`select`, `full` or `manual`);
- `budgets`: the trusted base catalogue's `policy.budgets`, or `{}` when the
  catalogue is not the base one;
- `fallback`: `null` or `{code, detail, reasons}`;
- `shas`: `base`, `merge_base`, `head`, `tested`;
- `changes`: `count`, `digest` (`sha256` over the sorted, NUL-joined paths),
  `paths` (at most 1000);
- `selected`: `id`, `workflow`, `job`, `variant`, `check_name`, `class`,
  `reasons` (at most three `[glob, path]` pairs), `reason_count`,
  `blocked_by_filter` (`true`, `false` or `null` for unknown),
  `filter_hidden_inputs` (the sorted non-metadata hit paths of a row whose own
  filter blocks it; every changed non-metadata path when a fallback stopped the
  plan before classification; `[]` otherwise);
- `excluded`: `id`, `class`, `workflow`, `job`, `check_name`, `reason` (class
  name, `not-automatic`, `event-not-applicable`, `condition-false`,
  `no-input-match` or `manual-event`);
- `plan_id`: `sha256` over the schema version, catalogue blob and revision,
  selector blob, event, ref, mode, fallback code, SHAs, changes digest and
  selected ids. The same inputs always give the same id.

In full mode `selected` is informational; `mode = "full"` itself means every
automatic core and rwa gate runs.

When the planner itself fails (`selector-error:<Type>`) or an output cannot
be written (`output-error:<Type>`), the command emits an emergency plan with
every field above: `mode = "full"`, `selector.trusted = false`, the SHAs from
the command line, no listed executions and `filter_eval_uncertain = true`.

## Commands

```sh
python3 -B tools/ci_impact.py validate .github/ci-impact.toml   # exit 0 valid, 1 invalid
python3 -B tools/ci_impact.py plan --event pull_request \
  --base-sha "$BASE_SHA" --head-sha "$HEAD_SHA" --out plan.json
python3 -B tools/ci_impact.py coverage            # JSON drift report, exit 0
python3 -B tools/ci_impact.py coverage --strict   # exit 1 on drift (host-quality)
```

Optional `plan` flags: `--tested-sha "$MERGE_SHA"` (the commit under test,
default the head), `--base-ref <branch>` (target branch, phase 3; a caller
from another base/head generation may use it only once that selector is on
`main`), `--summary "$GITHUB_STEP_SUMMARY"` (append a Markdown
summary), `--repo <dir>`, `--catalogue <path>` and `--no-fetch`. `--out`
defaults to standard output. The summary is written first and the plan file
is published last, atomically (temporary file, then rename). If any output
fails, the published plan is the full `output-error:<Type>` emergency plan,
never the computed one. If the emergency plan cannot be published either, the
file at `--out` is removed, or else overwritten in place with the emergency
plan (`O_NOFOLLOW`: a symlink at `--out` is never written through); if neither
works, `ci-impact: stale-plan-not-removed: <path>` goes to
standard error. The emergency plan goes to standard output and the exit status
stays 0. A consumer must still check that the plan's `shas.tested` matches its
own run before it uses a plan file.

`coverage` needs PyYAML and otherwise reports `coverage-unavailable`. It
compares the catalogue with `.github/workflows/*.y*ml` (workflows, events,
trigger filters, jobs, names, conditions, needs, timeouts, max-parallel,
rendered matrix variants and check names, evidence names; for a dynamic
matrix, the unexpanded evidence name templates). It also checks:

- that no workflow mapping repeats a key (`workflow-duplicate-key`); PyYAML
  would otherwise keep only the last value silently. The comparison then
  continues on that last-wins parse;
- that each job's `activation` agrees with the workflow's `on:` keys; a
  `schedule` or `dispatch` job in a workflow that also has `pull_request`,
  `push` or `merge_group` needs a condition such as
  `github.event_name == 'schedule'`, and a `workflow-run` job needs a
  `workflow_run` trigger (`activation-mismatch`);
- obligation citations: the anchor must occur on a line of the cited file,
  otherwise it reports `citation-anchor-missing` or `citation-missing`;
- that Cargo roots exist, and scans the git-tracked `.rs` files of closure
  crates for unregistered source escapes (untracked build output such as
  `target/` is ignored): literal and widened `#[path]`/`include*!` targets,
  `include*!` of an environment variable other than `OUT_DIR` (registered by
  citing its `file:line` in `evidence`), and string literals with a `..`
  segment in the statement of a `env!("CARGO_MANIFEST_DIR")` join, within
  three lines; targets under `build/` or `target/` are output and ignored. It
  reports `escape-unregistered` and, for a `root` registration of library
  source, `escape-scope-mismatch`;
- that no tracked symlink (mode 120000) lies in an execution's inputs
  (`symlink-input`), since its target can change without a diff inside them;
- every `git ls-files` path is classified.

From phase 3, `host-quality` runs `validate` and `coverage --strict` on the
checkout, so an invalid catalogue or any drift that can change a plan fails a
required check (`strict_status`). Obligation citation drift
(`citation-anchor-missing`, `citation-missing`) is reported
in `status` and as a warning, but does not fail: citations document why a gate
exists and never change a plan. The
`ci-impact-shadow` job keeps its report-only copy and preserves
`coverage.json`.

## Registering changes

- **New workflow:** add a `[[workflow]]` with its events and triggers, and one
  `[[workflow.job]]` per job with a class and activation. An `rwa` job needs an
  obligation citation and inputs.
- **New job or matrix variant:** copy `name`, `if`, `needs`,
  `timeout-minutes`, `max-parallel`, the matrix entry, the rendered check name
  and the preserve-evidence names verbatim.
- **New crate escape:** when a closure crate compiles or reads a file outside
  its directory through `#[path]`, `include_str!`, `include_bytes!` or a
  `CARGO_MANIFEST_DIR` join, add a `[[crate_escape]]` with the target glob and
  the `file:line` evidence, with `when = "always"` unless the origin is
  root-only (see the schema). A non-literal argument widens to the directory
  of its literal prefix plus `/**`.
- **New job condition on a `core` or `rwa` job:** keep it within the subset of
  "Job conditions", or `validate` rejects the catalogue.
- **New tracked path outside every input:** add it to an input, `core_only` or
  `inert`; otherwise every plan that touches it is full.

Then run `validate` and `coverage --strict`; both must pass (host-quality runs
them on every pull request), and bump `revision`.

## Shadow-mode wiring (phase 2b)

One job records the plan: `ci-impact-shadow` in `ci.yml`. A path-filtered
workflow cannot record its own plan, because it never starts on filtered
changes; `ci.yml` has no path filters. `merge-hold.yml` cannot host the job,
because its contract pins a single job.

**Job.** `ubuntu-24.04`, `timeout-minutes: 10`, `permissions: contents:
read`, no `needs`, no `if`, no consumer, not required. `actions/checkout`
uses the same pinned SHA as `host-quality` with `persist-credentials: false`
and `fetch-depth: 0`. Full history means the merge base never depends on a
shallow clone, so `missing-history` and `fetch-failed` indicate a real
problem rather than a clone depth. The pinned Python, with the host
dependencies (`host-dependencies: 'true'`, which provides PyYAML for
`coverage`), comes from `./.github/actions/setup-python`. The steps are:

1. `./.github/actions/select-ci` (step id `select`) writes
   `build/ci-impact/plan.json`. Its step summary opens with the heading "Plan
   from the enforced catalogue `.github/ci-impact.toml`", and its "Selector
   source" line names the same catalogue.
2. The same action, with `catalogue: .github/ci-impact.candidate.toml` and
   `out: build/ci-impact/plan-candidate.json`, plans the base commit's copy of
   the advisory candidate catalogue (#494, phase 5 C3). Its summary opens with
   "Plan from the advisory candidate catalogue `<catalogue>`", and its "Selector
   source" line states that nothing consumes the plan. The candidate starts
   as a copy of the enforced catalogue and later carries candidate selection
   data, which is activated only on counterexample-free shadow evidence.
   Its header declares the increment state in one line, `# Candidate
   increment: none`. While that line says `none`, a host-quality test requires
   the candidate to be its comment header plus a verbatim copy of
   `.github/ci-impact.toml`, so every catalogue change, revision bumps
   included, is copied in the same pull request. An intentional increment
   replaces `none` with its name and #494 reference.
   No selection or enforcement step reads it: merge-hold, the select jobs and
   the `validate` and `coverage` steps of host-quality ignore it. A host-quality
   unit test does validate the checked-out copy, so an invalid candidate fails
   host-quality, and as a `.github/**` path every edit to it makes the plan
   full. Without a base copy the candidate plan is `full`
   (`bootstrap-no-base-catalogue`).
3. A report-only step runs `coverage` from the checkout and writes
   `build/ci-impact/coverage.json`, plus its status and at most 50 problems
   in the step summary. It never asserts the status. Its condition,
   `${{ !cancelled() && steps.select.outcome == 'success' }}`, depends on the
   enforced plan only. A failed candidate step still fails the job but does not
   skip the report; a failed `select` step skips it as before.
4. `./.github/actions/preserve-evidence` preserves the three files as
   `ci-impact-plan` (compact upload `ci-impact-plan-reports`, three-day
   retention, docs/CI-EVIDENCE.md), with `if: ${{ always() }}`,
   `if-no-files-found: error` and only the enforced plan as a required path.

**Inputs.**

| Event | `tested-sha` | `head-sha` | `base-sha` |
|---|---|---|---|
| `pull_request` | `github.sha` (merge ref) | `pull_request.head.sha` | empty; the action uses the merge ref's first parent |
| `merge_group` | `github.sha` | `merge_group.head_sha` | `merge_group.base_sha` |
| `push` | `github.sha` | `github.sha` | `github.event.before` |
| `workflow_dispatch` | `github.sha` | `github.sha` | empty |

On `pull_request` the base is the first parent of GitHub's merge commit, not
the payload's `pull_request.base.sha`, which can name an older base tip and
would then give `merge-ref-mismatch`. `github.event.before` is passed only on
`push`; on a `pull_request` `synchronize` it names the previous pull request
head, not the base.

**Action `.github/actions/select-ci`.** A composite action with inputs
`event-name`, `tested-sha`, `head-sha`, `base-sha`, `base-ref`, and the
optional `catalogue` and `out` (empty by default: the enforced
`.github/ci-impact.toml` and `build/ci-impact/plan.json`), and outputs
`plan-id`, `mode` and `plan-path`. A `catalogue` other than
`.github/<name>.toml` or an `out` other than `build/ci-impact/<name>.json` is a
usage error (exit 2).

- Every `${{ }}` value reaches the shell only through `env:`; no `run:`
  block contains an expression.
- A base is used only when it matches `^[0-9a-f]{40}$`. When the base commit
  contains `tools/ci_impact.py`, the action writes that blob with
  `git cat-file blob` to `$RUNNER_TEMP` and runs it with `python3 -B -I`.
  The trusted selector then reads the catalogue from the base commit itself.
- Without a base copy (no base, an all-zero `before`, or a base before the
  selector existed), the checkout copy runs. The selector reports
  `no-trusted-base`, `push-unknown-before` or `bootstrap-no-base-catalogue`,
  and the action forces its `mode` output to `full` whatever that copy
  writes.
- Arguments use the `--flag=value` form, so a value that begins with `-`
  cannot be parsed as an option.
- The step fails only on a selector usage error (exit 2), an unreadable
  selector or a plan without a valid `plan_id` and `mode`. Selector
  uncertainty is a full plan with exit 0.
- The step summary carries the selector's Markdown summary plus the selector
  source (`base` or `checkout`).

**Widened filters.** `storage-resilience.yml` and `volume-acceptance.yml`
use the shared `setup-python`, `setup-qemu` and `preserve-evidence` actions.
Their positive `pull_request` paths now include `.github/actions/**`; the
literal `.github/actions/preserve-evidence/**` entry stays, because the
historical evidence verifier records it. `storage-resilience.yml` also
includes `sdk/**`, since the kernel build compiles files from
`sdk/examples`. Widening only starts these gates more often.

**Native volume stage count.** The S09 volume gate runs 56 QEMU stages. Its
`o13-offline` and `o13-kill` stages exercise the N38 test-only holder death,
reset failure, preparation failure and write-latch paths. The count is pinned
in `kvm-pilot.yml` and `volume-acceptance.yml`; host tests alone do not accept
these native outcomes.

**Host-quality checks.** `tests/test_ci_workflows.py` (run by
`host-quality`) checks the job and action contract: independence, read-only
permissions, the checkout pin, the action inputs and outputs, expressions only
through `env:`, the report-only coverage step and the preservation call. It
also runs the action's script against a temporary repository: a trusted base
copy gives `select` while the checkout copy is broken; no base gives `full`; a
checkout copy that claims `select` without a base is forced to `full`; a
malformed base gives `full`. It does not run `coverage`, so catalogue drift
never fails `host-quality` in phase 2b; it appears in the shadow job's
coverage report.

## Enforcement (phase 3)

**Where.** The required `merge-hold` check (`.github/workflows/merge-hold.yml`)
decides; no new optional summary check is involved. Its checkout has full
history. A load step takes GitHub's merge commit, checks that its parents are
exactly the base tip and the pull request head, and extracts
`tools/merge_hold.py` and `tools/ci_impact.py` from the **base** commit into
`$RUNNER_TEMP`; the decision step runs that copy with `python3 -B -I`. The
selector is the copy next to it, so both come from one generation. The
workflow file itself still comes from the pull request side (see the limits
below). merge-hold.yml may add environment variables, but must keep every one
an older base `merge_hold.py` reads; `tests/test_ci_workflows.py` pins them.

**Plan identity.** merge-hold recomputes the plan with `--event=pull_request`,
the base tip, the head, the merge commit as `--tested-sha` and the pull
request's base branch as `--base-ref`. It fails closed unless the plan
describes exactly those SHAs, event and branch, was computed by the trusted
base selector from the base catalogue, has a usable `mode` and `plan_id`,
lists at least one `core` gate, and did not fall back for a reason that can
leave the listing incomplete (`merge-ref-mismatch`, `invalid-sha`,
`fetch-failed`, `invalid-trusted-catalogue`, `bootstrap-no-base-catalogue`,
`no-trusted-base`, `unknown-event`, `selector-error:*`, `output-error:*`).
Plans published by pull-request-side jobs (the shadow job, phase-4 `select`
jobs) are never trusted; merge-hold's own recomputation is the reference.

**Expected set.** Every selected `core` or `rwa` execution except merge-hold
itself whose `blocked_by_filter` is not `true`. In full mode that is every
automatic `core` and `rwa` gate whose workflow applies. `blocked_by_filter =
null` (filter result unknown, more than 300 changed files) keeps the gate
expected: fail closed. When such a gate has no run, its Pending line states
the cause and the remedy: the filter result is undefined above 300 changed
files (a smaller pull request or a new head clears it), or the changed-file
list is incomplete after a fallback, which the line names (a re-run with a
usable diff or a new head clears it). A closing line states that waiting
does not help (K10). A path filter may hide only metadata: a row with
`blocked_by_filter = true` and a non-empty `filter_hidden_inputs` is a
failure ("its path filter hides registered input(s)"), never "not
applicable" (#494, phase 5 C1). The rule makes `"@nonnative"` self-protecting:
a `core_only` path that is also a registered input of a workflow whose
pull_request filter hides it (for example the token-guard script of
`native-hid-input` and `native-xhci`, which therefore keep `"@metadata"`) is a
hidden input and fails. A row whose hidden hits are all metadata
(`policy.inert`) stays "Not a pass … (path filter)"; that is a documented
limit, for example a compiled vendored `README.md`. Central (`always_full`)
paths are never hits, so a full plan still does not expect a gate whose own
filter excludes the central path. When a fallback stops the plan before
classification (for example `cargo-patch-unresolved`), no hits exist: every
changed non-metadata path then counts as a possibly hidden input, central and
unregistered paths included, so a blocked row fails unless only metadata
changed. A pull request that introduces such a Cargo construct therefore needs
the gate to run or the construct to be modelled; a transient read failure
clears on a re-run. The two allowlist workflows without a push
backstop (`storage-resilience`, `volume-acceptance`) keep their `paths` list,
because the 2026-11-08 verification reads it; central paths outside that list and
new top-level paths therefore still do not start them. Closing that needs a push
backstop or a filter change with its own verification (#494). `reproducibility`
also has a `paths` list (#1262): its earlier paths, the `native` input set and
the Cargo configuration. Its `"@metadata"` push run on `main` is the backstop.

**Results.** merge-hold lists the Actions runs for the pull request head
(`/actions/runs?head_sha=<head>&event=pull_request`, every page, by id, with a
check that the count reaches `total_count`). The Actions index can still omit
complete runs, as observed on #1080. Even a list containing each expected
workflow path can omit a newer run. Each pull request gate report therefore
reads all pages of GitHub Actions checks for the commit. It extracts numeric
run IDs from repository job links and never requests those URLs. It retrieves
additional runs directly from the repository Actions API. Each check must
agree with the run ID, commit and check suite, including for indexed runs.
A distinct fork with the same commit cannot supply evidence for this PR.
Missing provenance for a potentially applicable run stays pending even if an
older success exists. The workflow path, check suite and PR binding must stay
stable across job reads. Duplicate IDs, inconsistent counts or suites,
malformed records and more than 32 additional run IDs block the decision.
Check conclusions never supply a gate verdict. When several qualifying runs
share a workflow path, the report refreshes their attempts before comparing
start times. Competing attempts require valid UTC timestamps. Only a first
attempt can fall back to creation time. If the winning attempt or start time
changes during job verification, a fresh report must determine the order.
A regressing attempt or a changed binding blocks the decision. Discovery
and ordering share a maximum of 64 direct run reads per report. Each
unlisted run consumes one read even outside the plan. Each competing run
consumes one more for the refresh. If the remaining budget cannot cover
all refreshes, the decision blocks before ordering. The usual job and
attempt checks apply to the winner, including a newer cancellation.
Wait polls and merge-group checks are unchanged.

For stacked pull requests, settle the target branch before publishing a
dependent head where possible. Avoid simultaneous retargeting and pushes
that can trigger duplicate validation. Keep both runs subject to the same
ordering rules if GitHub dispatches twice.

A run counts only with the
pull_request event, that head SHA, the pull request's head branch, this
repository and the pull request's head repository, and the workflow `path`.
The run must also list this pull request's number and base branch among its
pull requests; GitHub fills that list for runs from a same-repository head. A
fork head's runs list no pull request and cannot be bound to a base, so they
never count: a fork pull request fails closed in merge-hold until its commits
are pushed to a branch of this repository. Relaxing this for forks is a
project-owner decision on a trust boundary. Per workflow the
**newest** run decides, by the start of its latest attempt and then by id, so
an older success never masks a newer running or failed run, and a later
re-run of an older run counts. Its jobs come from
`/actions/runs/<id>/jobs?filter=latest` (every page, `run_id` checked), which
reflects the latest attempt after a re-run. The run is read again after its
jobs. If its id, attempt, status, conclusion or head SHA changed in between,
merge-hold reads the jobs once more and the run a third time, and judges that
third record only if the second and third reads agree on those five fields,
name the requested run id and the listing's head SHA, and show an attempt no
older than the listing; otherwise the run counts as pending ("changed while it
was read"). Within one attempt a completed run does not run again or change
its conclusion, and a running run gains a conclusion only when it completes:
a re-read of the listed attempt that says otherwise is pending too ("was
listed … but re-read as … in the same attempt"), because judging it could
skip the conclusion check below. The settle step then compares its two jobs
reads, so within that step a failed job of the judged attempt is never lost:
a job that the first read lists for the judged attempt, or without an integer
`run_attempt`, must still be listed by the second read ("dropped job(s)"), and
a job that was completed in the first read must keep its status, conclusion
and name ("changed the completed record of job(s)"), so a gate that had
already failed in the first read cannot be re-listed under another job's name;
a job that completes
between the two reads is judged on the second read. A job of a newer attempt
than the settled record in the first read leaves the run pending as well
("first listed jobs of a newer attempt"). Jobs of an older attempt in the
first read are neither compared nor carried into the judged attempt: a newer
attempt replaces an older attempt's failure, which is how a re-run clears it.
The judged record and its jobs must also
belong together: a listed job whose `run_attempt` is missing, not an integer
(a JSON boolean or a float is none) or another attempt than the judged
record's, or a judged record without an integer attempt, leaves the run
pending as a whole ("listed jobs of another attempt"). After a partial "re-run failed jobs"
GitHub listed the carried-over jobs with the new attempt's number in three
sampled runs,
[45644765624](https://github.com/BaryonOS/BaryonOS/actions/runs/45644765624),
[45649628788](https://github.com/BaryonOS/BaryonOS/actions/runs/45649628788)
and
[45629883279](https://github.com/BaryonOS/BaryonOS/actions/runs/45629883279),
read on 26 November 2026, so such a re-run passes. merge-hold requests REST API
version `2022-11-28` (`X-GitHub-Api-Version`); the version used for those
sample reads was not recorded. GitHub does not
document that copied attempt number, and it is not guaranteed for every
partial re-run: a carried-over job listed under its old attempt leaves the run
pending ("listed jobs of another attempt"). A job's class comes only from rows of its own workflow. Per expected execution exactly one
job with the rendered check name must have concluded `success`; a runtime
matrix (`id = "*"`) needs at least one matching job, all successful. Then:

- no run yet, or an expected job not started or still queued or in progress:
  **pending**; an expected job that already succeeded counts while the rest
  of its run goes on;
- missing job (also an empty or partly skipped matrix), `failure`,
  `cancelled`, `timed_out`, `skipped`, `action_required`, `neutral`, `stale`,
  or a duplicate name: **failed**;
- a `core`, `rwa` or unregistered job in the newest run of a catalogue
  workflow that the plan did not expect: **pending** while it runs, and
  **failed** if it then fails. A gate GitHub started must finish, so a
  selector miss cannot merge past a running gate.
- a running run of a workflow that has any applicable `core` or `rwa`
  execution: **pending** as a whole, because jobs waiting on `needs` or a
  runtime matrix may not be listed yet; a runtime-matrix row never passes
  while its run is running. A running run of an advisory-only workflow does
  not hold merge-hold.
- a completed run whose own conclusion is blocking (`failure`, `cancelled`,
  `timed_out`, `startup_failure`, `action_required` or `stale`) while none of
  its listed jobs, in any class, has such a conclusion: the run adds a
  **pending** line ("concluded … but lists no such job; re-run merge-hold; if
  it persists, re-run that workflow run"), because `filter=latest` can omit the
  failed job. That line does not replace the gate checks below: an expected
  gate that this non-empty listing does not contain still adds its **failed**
  "missing from" line (fail-closed), and the decision is then failed, not
  pending. An advisory job's failure explains the run, so that run still
  passes. Under the same omission premise, such a failure can mask an omitted
  failure of a job the plan does not expect; an expected gate stays covered,
  because a missing expected job fails. A run for which GitHub lists no job at
  all is **failed**, not pending ("concluded …, but GitHub listed no job for
  it"): a `startup_failure`, or a run cancelled before any job started, ran no
  gate, and re-running merge-hold cannot change that; an expected gate of that
  run is also "missing" as before. The line names both remedies: re-run
  merge-hold if the jobs listing lagged, or re-run that workflow run (or push a
  new head) if the run ended before any job started. This applies to every counted workflow,
  trigger-only and advisory-only ones included, because an unregistered or
  omitted failed job of such a run would otherwise pass. The cost: two other
  causes reach this failure. Should an empty listing only lag behind a run that
  did have jobs, that run is failed too, and a merge-hold re-run then clears
  it. A run cancelled by concurrency before any job started can also win the
  newest-run tie (equal start, then higher id) over a run of the same workflow
  that started in the same second; this was seen once in the last 300
  `pull_request` runs of the Materiaal probe (`materiaal-probe.yml`), read on
  26 November 2026: run
  [45808037891](https://github.com/BaryonOS/BaryonOS/actions/runs/45808037891)
  (cancelled, no jobs) and the skipped run 45808037846 both started at
  2026-11-26T11:09:49Z on head `9d632e11` of #555. A merge-hold re-run does not clear that case; re-running
  that workflow run, or the next pull request event, may clear it (inferred,
  not verified for this run pair). The rule makes no
  extra API read.
  Advisory, manual, operational and publication jobs never block by their
  own conclusion, and merge-hold's own earlier runs are ignored.

The pull request also fails when its head does not contain the base tip: the
gates then did not test the tree that would merge. The exception is a target
branch that lands only through a merge queue. When git reports that the head
is not a descendant (exit 1, not an error), the policy enforces and GitHub's
`GET /repos/{repo}/rules/branches/{branch}` lists an active `merge_queue`
rule, merge-hold prints a `::notice::` and judges the gates as usual. That read
is made only in this case and needs only the Metadata read permission. The
`merge_group` run then judges the merged tree and refuses a queue commit that
does not contain its base, and every member check there still applies: an
acceptance-held member must land its released head tree, and an unheld member
may land another tree only under an enforced, clean queue-commit report. Any
read error, malformed answer or missing rule keeps the failure. GitHub's
merge-queue documentation states that the queue gives the benefit of the
strict "up to date" rule without a branch update, so the update is not a
queue prerequisite there (documented, not yet observed on this repository).

**Waiting.** With `pull_request_wait_minutes = 0` (the current value, #494
B9) merge-hold makes one full decision as soon as it starts and holds no runner
while gates run. Gates still pending at that decision are listed and fail the
check with "Pending"; a failed gate fails it as before. The visible effect on a
pull request: merge-hold turns red with "Pending" shortly after a push, and
turns green only when the re-check below re-runs it after the gates have
finished. A merge-hold failure whose error lines are all "Pending:" is
therefore expected and needs no action: do not push a fix, wait for the
re-check, and re-run by hand only after every gate has finished. One exception:
a Pending line that says "if it persists" (a blocking run conclusion that the
listed jobs do not explain) may need a re-run of that workflow run when a
merge-hold re-run does not clear it; merge-hold then adds a footer line that
says so. Watchers and
Auto-fix act only on "Failed:" lines. Before B9 the budget was 40 minutes: a merge-hold run then held a
runner while it polled, which over the last 100 `pull_request` merge-hold runs
(5.4 hours, measured on 25 November 2026) came to 1,567 runner-minutes, about
4.8 runners held permanently; 672 of them belonged to runs cancelled by a new
push. A positive budget still works that way: once a minute merge-hold reads
only the head's run listing and makes the next full decision once no gated
workflow run is open or the budget ends; a failed poll counts as open, and
pending gates with nothing left running decide at once. `merge_group` keeps
`merge_group_wait_minutes = 80` and still waits that way; that budget now
also covers the plan and every awaited gate run of the queue commit (see
**merge_group** below).

**Re-check.** `.github/workflows/merge-hold-recheck.yml` runs on
`workflow_run` (`in_progress` and `completed`) of every workflow that owns an
automatic `core` or `rwa` job in the catalogue (a gate workflow) and of every
other catalogue workflow with a `pull_request` trigger, merge-hold excluded
(`tests/test_ci_workflows.py` pins the list against the catalogue), for
`pull_request` runs whose head is in this repository. Activities on `main` are
filtered before GitHub creates a re-check run; they cannot change a pull request
hold. The other workflows
(today the Copilot environment, the Materiaal probe, the security alert summary
and the Windows QEMU bundle) are triggers only: merge-hold counts their runs
too, and a run that did not settle while merge-hold read it (including a
same-attempt re-read that contradicts the listing, a job that was dropped or
whose completed record changed between two jobs reads, and jobs of a newer
attempt than the settled record), a run whose listed jobs belong to another
attempt or do not explain its blocking conclusion, or a running job that the
base catalogue does not know, leaves merge-hold at "Pending"; a run of theirs that ended blocking without any job fails it. Its script,
`tools/merge_hold_recheck.py`, handles the two activities separately.

When an attempt greater than one of a gate workflow enters `in_progress`, the
script immediately invalidates older passing merge-hold evidence. GitHub treats
`success`, `neutral` and `skipped` as passing required checks, so all three are
re-run as a whole. An older hold that is still active is cancelled, followed by
exact run id and attempt, and force-cancelled if regular cancellation does not
reach a terminal state within six reads. A terminal passing race is re-run; a
terminal blocking conclusion remains red. A newer attempt covers the gate only
when it started strictly after the gate boundary. GitHub does not emit
`workflow_run.requested` for re-runs, so `in_progress` is the earliest
applicable activity. Initial attempts create a skipped re-check job, and
`in_progress` attempts of trigger-only workflows are a script no-op.

On `completed`, the script checks the newest merge-hold run of each listed pull
request whose current head is still the run's head:

- after a watched gate attempt greater than one, a passing hold that started no
  later than the gate completion is re-run as a whole immediately, even while
  another gate is open. Equality is re-run because timestamp resolution does
  not order the race;
- a hold with a blocking conclusion (`failure`, `cancelled`, `timed_out`,
  `action_required`, `startup_failure` or `stale`) that started strictly before
  the triggering run completed is retried only when no gate run remains open.
  A hold at or after that boundary already covers the completion.

The triggering attempt counts as finished even if the listing lags; a new
attempt of the same run, which keeps the run id, still counts as open. Each open
gate normally starts another re-check when it completes (see Limits for the
exceptions). Open runs of trigger-only workflows do not hold merge-hold, so the
re-check does not wait for them; one that ends later starts its own re-check.

A merge-hold run that is still queued or running on a `completed` activity but
whose latest attempt started before the triggering run finished may have read
the gate state just before that run ended. The re-check then reads the run listing again, up to
eight times 15 seconds apart (two minutes for all listed pull requests
together, far below its 5-minute timeout), and applies the rules above to the
newest merge-hold run in the fresh listing.

Every selected hold and exact-run response must retain the merge-hold workflow
path, same-repository pull request number, exact head and run id, a positive
attempt, known status and immutable start time. The pull request head is read
again immediately before cancel, force-cancel and every re-run POST. A regular
cancel is polled six times and, if still active, force-cancel is polled twelve
times, both at five-second intervals. A 409 from either endpoint is a race to
resolve, never evidence. The helper returns normally only after a newer attempt
strictly after the boundary, a confirmed blocking conclusion, or a stale
passing conclusion for which a fresh re-run was requested. Exhausting both
confirmation budgets is fatal.

The re-check never sets a pull request check: the re-run merge-hold decides
again on the same head and push-time merge commit, with live run, job, label
and comment data, and fails closed as before, so it can only repeat a decision,
never pass one. Every other case is a no-op. An unexpected API answer fails the
re-check run and is never accepted as safe; an already requested cancellation
can still leave the hold red. The re-check run itself appears on the
default-branch head commit, so a failed one shows there. A 409,
or a 403 that says the workflow already runs, is accepted as a duplicate POST
only after up to six exact-run reads prove a higher attempt whose start is
strictly after the applicable gate boundary. A higher attempt at or before the
boundary is followed to completion and then re-run once; an unknown status,
missing timestamp, inconclusive attempt or second unproven conflict remains
fatal. The worst bounded cancel, force-cancel and re-run confirmation path
sleeps for 130 seconds, below the job timeout. Its job has `actions: write`
(needed for cancellation and the re-run), `contents: read` and
`pull-requests: read`, a 5-minute timeout and one running job per concurrency
key. Initial activities coalesce by head and activity. Each lifecycle activity
of an attempt greater than one has a key that also includes the triggering run
id and attempt, so a queued completion cannot replace its queued invalidation.
On `workflow_run` GitHub always runs the default branch's copy of the workflow,
and its checkout is the default branch, never pull request code. Re-check jobs
for `push`, `merge_group`, `schedule`, `workflow_dispatch` and fork runs are
skipped by the job condition and take no runner. The condition also skips
`in_progress` for initial attempts.

Limits. The re-check takes effect only once its workflow is on the default
branch. If merge-hold is still open two minutes after the last watched run
finished and its report predates that run, the re-check leaves it alone, and the
check stays at "Pending". The same holds after a failed or timed-out re-check
run, and for a pull request that renames a watched workflow, whose renamed runs
start no re-check until the rename merges. The fallback is
unchanged: re-run the failed merge-hold job once the gates have finished
(`gh run rerun <run id> --failed`, or any label change). A hold that started
after the last watched gate finished and is still Pending on an unsettled run
(including a dropped or changed job between two jobs reads, or jobs of a newer
attempt than the settled record), on jobs of another attempt or on a
conclusion its jobs do not explain is never
re-run by the re-check either, so it needs `gh run rerun <id> --failed`.
An expected gate workflow that GitHub never starts keeps merge-hold at "Pending"; re-runs
cannot resolve that, so push a new head or investigate the missing run. Only a
push between the head read immediately before either re-run request and that
request can still make the re-check re-run the old head's merge-hold, which
cancels the new head's first merge-hold; the next gate completion re-runs it.
If GitHub accepts regular and force cancellation but never reports an exact
terminal state within the bounded polls, the re-check fails visibly and no
state is accepted as safe; operator investigation is required. Scheduling the
`in_progress` re-check and its API request is not atomic with the gate re-run, so a short
stale-green interval remains before the invalidating request. The completed
activity is a fallback if the start activity is delayed or fails before its
request. Eliminating
that interval requires the merge queue or making all applicable gates directly
required; this workflow cannot make that claim. Like
the earlier wait, the re-check lets merge-hold turn green shortly after the
last gate without a manual re-run, so auto-merge can follow. It does not remove
the window in which another merge to `main` makes the pull request `behind`
under the strict up-to-date rule. Only a merge queue does, and enabling one is
a project-owner decision. Expected cost per head: a merge-hold run of about one
minute, one short re-check job per finished watched workflow run, one skipped
administrative re-check for each initial `in_progress` activity, a short
invalidation job for each watched gate re-run, a wait of up to two minutes only
when merge-hold is still open as the last watched run finishes, and usually one
merge-hold re-run. While
merge-hold is red, each watched run that ends after the last gate re-runs it
once more; the Materiaal probe also runs, and so starts a re-check, each time
a label is added.

API use: a full decision costs about one pull request read, one or two
run-list pages, and one job list and one re-read per counted workflow run
(about 30 today); a run that changed between those reads costs two job lists
and two run reads. A re-check costs one pull request read and one or two
run-list pages, one or two more pages per wait poll (at most eight), and one
more pull request read per re-run request. It normally makes one request; a
conflict adds at most six exact-run reads per request and at most one replacement
request, with another pull request head read immediately before that POST,
before it is accepted or fails. Active-hold invalidation normally adds one
cancel POST and one exact-run read. Its bounded fallback adds up to eighteen
exact-run reads (six regular and twelve force-cancel polls), with sixteen
five-second sleeps, one more head read and one force-cancel POST; a passing
completion can then add the re-run sequence above. A
successful run without an expected
gate is listed too, because a job with job-level `continue-on-error` can fail
inside a run that concludes success. This stays well inside the 1,000 requests
per hour per repository of `GITHUB_TOKEN` for several open pull requests at
once.

**merge_group.** The merge queue is not active on `main`; enabling it needs the
project owner's explicit confirmation at that moment (D1). Every workflow with
an automatic `core` or `rwa` job has an unfiltered `merge_group` trigger (D1
step 1), so every job also runs on a queue commit. Since D1 step 2 merge-hold
judges the applicable gates on the queue commit itself, and since
ADR-CI-MERGE-GROUP-SELECT-20261126 only those that the plan from the trusted
base selects:

- The trusted base T is the merge base of the queue commit and `main`, which
  merge-hold.yml fetches from origin in the same job. `merge_group.base_sha`
  can be the unlanded queue commit of the entry ahead, so it is never a source
  of tools or catalogue. merge-hold.yml loads `tools/merge_hold.py` and
  `tools/ci_impact.py` from T only after checking that T is a well-formed
  commit on that `main`, an ancestor of (or equal to) `merge_group.base_sha`,
  and that this base is an ancestor of the queue commit; otherwise the job
  fails. `merge_hold.py` repeats these checks against the same ref and
  requires `BASE_SHA` (the commit the two base files came from) to equal T and
  `TESTED_SHA` (the checkout) `merge_group.head_sha`.
- The plan is recomputed from T with `--event=merge_group` and must describe
  that event, T as base and merge base, the queue commit and `main` before any
  wait; any doubt fails at once. Under the catalogue's `merge_group =
  "select"` it narrows from the diff T..queue commit, which covers every entry
  ahead, with the `pull_request` fail-closed rules (`always_full`,
  `unknown-path`); a diff that cannot be determined from T makes it full. The
  wait budget is read from T's catalogue. The `select-ci` input `base-sha`
  for the three select jobs is T from the trusted-base action. Only the
  app job described below may narrow on a queue commit. Merge-hold
  independently enforces its own plan.
- Under a `select` plan a workflow whose `core` or `rwa` gates are excluded
  as `no-input-match`, none of them selected, and that the plan lists in
  `pull_request_filter_blocked` (its own `pull_request` path filter certainly
  keeps it from starting for the diff from T; any doubt keeps it off the list)
  is neither awaited nor judged on the queue commit, and the report names it; a selected gate that is skipped
  or missing still fails. A workflow with a selected gate, a workflow without
  any `core` or `rwa` gate, and every workflow under a `full` plan are judged
  as below.
- A run counts only with event `merge_group`, head SHA the queue commit, head
  branch the queue ref without `refs/heads/`, and repository and head
  repository this repository; its `pull_requests` list is not used. GitHub's
  `head_branch` and `head_repository` of a `merge_group` run have not been
  observed on a live run yet. If GitHub fills them differently, no run counts
  and the group fails closed at the deadline, so the first queue trial must
  capture one real run payload.
- Code Quality can publish the same analysis names as CodeQL Advanced under
  the same GitHub Actions app. Keep the workflow path and attempt binding.
  The four `codeql.yml#analyze` variants require exactly one successful
  `CodeQL Advanced (language)` job each. A dynamic `Analyze (language)` result
  cannot substitute. Code scanning protection applies independently.
- While either core check remains pending, an enforcing plan uses completed
  checks with blocking conclusions from the existing poll to trigger the same
  full report once per new signal. Only a confirmed failure in that report
  can reject a gate. A clean or pending report cannot advance the group
  (ADR-CI-EARLY-GATE-20261228).
- While core checks are pending, each poll also checks the exact queue ref and
  the pull request's current queue commit in one read. A missing ref together
  with a different built commit for that same open PR to main counts as one
  observation of retirement. Both consecutive observations must identify the
  same replacement. A change of phase or incomplete evidence resets the count.
  Only the obsolete hold itself ends early. The check never cancels another
  run or admits a group.
- After `host-quality` and `qemu-smoke` have completed, every poll first reads
  the queue: two consecutive well-formed reads, one poll apart, that lack the
  queue commit (the entry was removed or rebuilt) end the wait with a failure,
  also while gate runs are open. Under an enforcing plan the poll then reads the
  queue commit's run listing and waits while a gate run is open or an expected
  gate has no run. A gate that has already failed ends the wait early: a newest
  gate run that completed without success, or a completed check run with a
  blocking conclusion (for an expected gate, any conclusion but success), makes
  one full gate report, and a Failed line in it fails the group with exactly
  that report. A trigger that the report does not count (an advisory job, a
  superseded run) is not judged again, so these reports stay rare.
- After the wait, which also covers the entries ahead
  (ADR-MERGE-HOLD-20261113), one full gate report on the queue commit decides
  with the `pull_request` rules above, the settle step and the job attempt
  binding included; any Pending or Failed line fails the group and the queue
  removes it.
- Each member still needs its hold decision, a successful newest
  `pull_request` merge-hold run on its own head, and, for a released hold, a
  queue entry whose tree equals the released head tree. An unheld member may
  land another tree only when the queue-commit report was enforced and clean (no
  Pending or Failed line); under `shadow`, or with any such line, its queue
  entry tree must equal its head tree.
- A predecessor can merge between the queue read and the run listing.
  An empty run association never counts as a pass. If the newest otherwise
  matching run succeeded but lost its association and no linked run exists,
  only a predecessor at position one under a clean enforced report can be
  reconsidered. GitHub must confirm the same PR number and head merged
  into this repository's `main` at the exact queue entry commit. A fresh
  queue read must show exactly the remaining open members in order, including
  this group, with identical PR heads and entry commits. Hold, tree and
  entry checks still apply.
- That report judges only this group's own entry tree, the queue commit. A
  member ahead lands the tree of its own entry E. When that tree differs from
  its head's, the member also needs the newest merge-hold run on E to have
  concluded `success`: event `merge_group`, head SHA E, a queue branch of that
  pull request, and this repository as repository and head repository. That
  run judged the gates on E. It is read as strictly as the queue-commit runs:
  its jobs must all belong to its attempt and have succeeded, a re-read by id
  must show the same id, attempt and status, still bound and successful, and
  E's `merge-hold` check run, read again at the decision, must have concluded
  `success`. A missing, running or failed run, or any disagreement between
  these reads (a stale listing, a run that moved on, jobs of another attempt,
  a failed check run), fails the member at the decision; the wait before it
  already waits for E's merge-hold check run when the walk reaches E. The
  ruleset's "Only merge non-failing pull
  requests" setting, which the merge-queue rule must enable, keeps E from
  merging without that success.
- Under `shadow` the group neither waits for gate runs nor blocks on them, and
  no gate ends its wait early.

The 80-minute budget is counted from before the plan. The trusted-base
checks, the plan and the catalogue read, the group's own checks, every awaited
gate run of the queue commit and the chain of entries ahead share it, less a 3-minute reserve kept back for the
decision after the wait; the deadline fails closed. Up to the wait's last poll
the script, whose clock starts before the plan, therefore takes at most 78
minutes; the workflow steps before the script are outside that clock. The last
poll, the decision and those steps must fit the remaining 12 minutes of the
90-minute job timeout. Counted one page each, the decision makes 2 + 2N + 4M
requests for N counted runs and M members when no member is lifted, at most
4N + 8M - 1 before reconciliation. A lifted member ahead adds four reads of
its entry's merge-hold. Reconciliation adds at most two reads for the first
entry, one for the merged PR and one for the remaining queue.
In an ordinary queue every member ahead but the first is lifted, which gives
2 + 2N + 8M - 8 for M >= 2. A poll makes three requests
plus one per entry walked, and the last poll may itself make a full gate report
of 1 + 2N to 1 + 4N requests when a new failure trigger appears that the report
does not count, such as an advisory check-run failure; the decision then makes
its own. For N = 24 and M = 5 the last poll (one entry walked) and the decision
make about 86 requests in an ordinary queue and about 240 at worst, so, less
the steps before the script, under about 8 s and
3 s per request on average. Each blocking socket read times out after 20 s, so
a single request has no hard ceiling. Those 12 minutes are an assumption, not a
guarantee; the job timeout stays the fail-closed backstop. A
queue trial with at least two entries (D1 step 3) is still required before the
queue may be enabled. merge-hold reads every page of a queue commit's check
runs, up to `CHECK_RUN_MAX_PAGES` (five pages of 100); a full fifth page fails
closed.

**Bootstrap.** The pull request that introduces this enforcement is judged by
the base copy that predates it, so its own merge-hold checks only the
acceptance hold. Its applicable gates must therefore be verified by hand on the
final head before the merge, with the run links posted on the pull request. Every later pull request
runs the new base copy; one still carrying the old `merge-hold.yml` fails
closed (missing `BASE_SHA`) until it is updated, which the strict up-to-date
rule requires anyway.

**Not applicable is not a pass.** The summary lists filtered gates separately
("Not a pass"). A plan or a merge-hold success says that the required runs
succeeded; native acceptance evidence stays with those runs.

**Emergency.** `policy.mode = "shadow"` in the base catalogue turns gate
failures into warnings, while the acceptance hold stays enforced. A pull
request that sets it is itself judged by the enforcing base copy, so if the
enforcement machinery itself is broken (for example after an incompatible API
change), only the project owner's ruleset bypass can land the repair. The CI
owner never uses that bypass.

## Selection (phase 4)

**Scope.** Three workflows narrow on `pull_request`:
`component-leaves.yml` per variant (16 registered leaves),
`app-management-quality.yml` and `net-tls-quality.yml` per job. The integrated
native suites, CodeQL, `ci.yml` and every other workflow are not narrowed by
job: their input relations are not provable more narrowly (the `native` input
set covers almost all code); only their path filters decide whether they start
(see "Tooling metadata" below). These selectors keep all jobs on `push`,
`schedule` and `workflow_dispatch`. On `merge_group`, merge-hold requires
only the gates that the plan from the trusted base selects (**merge_group**
above, ADR-CI-MERGE-GROUP-SELECT-20261126).

**Tooling metadata (phase 5 C2).** On `pull_request`, 13 native workflows with
a `push` backstop on `main` (`entropy-keys`, `nas-core`,
`native-display-input`, `native-foundation`, `native-hw-inventory`,
`native-power`, `native-rtc`, `native-smp`, `native-system`,
`native-window-session`, `net-broker-quality`, `process-management`,
`signed-updates`) ignore `"@nonnative"`: a change confined to documentation,
project metadata and `core_only` tooling metadata (`.agents/**`, `.claude/**`,
`plugins/**`, `LICENSE` and the rest of the list) starts none of them, and
merge-hold does not wait for them. Without a usable diff or classification,
merge-hold instead keeps those gates Pending or fails them as possibly hidden
inputs ("Expected set", K10). Their `push` trigger stays `"@metadata"`, so
the merged commit runs them on `main`, unless the queue already passed the same jobs on that
commit (ADR-CI-MAIN-REPEATS-20261223); the nightly full round runs them there in any case. A
failure on `main` reopens the rule, and a cancelled run is no evidence either way. `validate`
keeps that backstop: it rejects `"@nonnative"` on a workflow whose push trigger
on `main` is missing or not `"@metadata"`, and a `core` or `rwa` job that runs
on `pull_request` but not on `push`, by its own condition or a `needs`
prerequisite.
`native-hid-input` and `native-xhci` (which execute `plugins/**` through
`tools/tokenguard.py`), the PR-only `resource-pressure`, `storage-resilience`
and `volume-acceptance`, `reproducibility` with its `paths` list, and the
advisory `windows-qemu-test-version` keep their filters.
A host-quality test follows an over-approximate execution
closure from every pull-request job of the native workflows and fails when a
reached file is, or names, a `core_only` path that the catalogue does not
register as that job's input. Activation check before the change: of the last
120 merged commits, 4 changed only such paths; on their pull request heads 12
of the 13 workflows ran (`native-hw-inventory` did not exist yet), with 47
successes, 1 run cancelled by hand after the merge and no failure. **Rollback:**
set the 13 pull_request filters back to `"@metadata"` in the catalogue and the
YAML; `policy.mode = "full"` does not restart a workflow that GitHub filtered.

**Mechanism.** Each of the three workflows has a `select` job (class `core`,
check name `<workflow> select`, no `needs`, no `if`, `contents: read`). It
runs `./.github/actions/select-ci` (the trusted base selector, now with
`base-ref`) and then `tools/ci_impact.py jobs` from the checkout, which writes
`run-<job>` and, for a variant job, `matrix-<job>`. A gated job has
`needs: select` and `if: ${{ needs.select.outputs.run-<job> == 'true' }}`;
`component-quality` takes `strategy.matrix` from
`${{ fromJSON(needs.select.outputs.matrix-component-quality) }}`.

On a queue commit, [ADR-CI-APP-QUEUE-20261228](decisions/ADR-CI-APP-QUEUE-20261228.md)
and [ADR-CI-LEAF-QUEUE-20261228](decisions/ADR-CI-LEAF-QUEUE-20261228.md)
allow the app package job and reviewed component variants to skip only when the
trusted plan and a fresh plan for the complete group agree on an explicit
`no-input-match`. Selectors, unreviewed variants, `small-suites` and NVMe
retain full queue execution. Any disagreement runs the complete matrix.

On pull requests, `jobs` narrows only when select-ci's `mode` output is `select` (forced to
`full` when the base selector did not run) and the plan is a trusted
(`selector.trusted`) `pull_request` plan in `mode = "select"` under
`policy_mode = "select"`, for this run's `github.sha` and target branch, computed
from the base catalogue (`catalogue.source_sha` equals `shas.base`). Otherwise,
including a missing or malformed plan file, every job and variant runs. A job or
variant the base plan does not know (added by this pull request) always runs.
When nothing of a job is selected, `run-<job>` is `false` and the job is
skipped; its matrix stays the full list, so GitHub never sees an empty matrix.

**Matrix source.** For `component-quality` the catalogue is the only source of
the matrix: each variant's `matrix` table (component, manifest, toolchain,
features). Add or change a leaf in `.github/ci-impact.toml`, not in the
workflow. A `manifest` may list several paths: `small-suites` runs suites of a few
seconds each on one runner, and `scalar` names those with a freestanding library. `coverage` checks the wiring (`matrix-mismatch`, `select-wiring`,
rendered check names, evidence names) instead of comparing YAML combinations.

**Verification.** merge-hold (phase 3) recomputes its own plan. Every gate it
expects must have succeeded, so a `select` job that chose too little, failed,
or was edited by the pull request blocks the merge; a skipped job is fine only
when merge-hold's plan does not expect it. A `select` failure skips the gated
jobs, and merge-hold then blocks on them (fail closed). Running more than the
plan needs is harmless. The `jobs` rendering runs the checkout's own copy of
`tools/ci_impact.py`, so it is untrusted convenience, not a control; only
merge-hold decides. `validate` accepts a select output only in the exact form
`${{ needs.select.outputs.run-<own job id> == 'true' }}` with `needs: select`.

**Limit (push and dispatch).** Before phase 4 the leaves ran unconditionally on
`push` to `main`. They now depend on the `select` job. select-ci turns selector
uncertainty into a full plan rather than a failure, so only an infrastructure
failure (checkout, Python setup) can fail `select`. A red `<workflow> select`
on `main` therefore means that workflow's gated jobs did **not** run; re-run the
workflow. The repository rule that only artifact uploads may tolerate errors
(`continue-on-error`) is kept, so this is documented rather than masked.

**Rollback to full.** Set `policy.mode = "full"` (or `enforce`) in
`.github/ci-impact.toml` on `main`. The `select` jobs then output `true` for
every job and the full matrix, so all three workflows run everything again,
while merge-hold keeps verifying every applicable gate. host-quality,
qemu-smoke, CodeQL and the acceptance hold do not depend on the mode. Removing
the `select` jobs is not needed for a rollback.

## Known limits

Status after phase 3; phase 4 adds no new limit beyond "Selection". Limits marked closed have tests in
`tools/tests/test_ci_impact.py`, `tools/tests/test_merge_hold.py` or
`tests/test_ci_workflows.py`.

- **K1, plan production on the pull request side: closed for the decision.**
  The shadow job, `select-ci` and its artifact still come from the pull
  request side, but merge-hold recomputes the plan with the base copies of
  `merge_hold.py` and `ci_impact.py` and trusts nothing a pull-request-side
  job publishes. **Residual:** under `pull_request` GitHub reads the workflow
  file itself, including `merge-hold.yml`, from the merge commit, so a pull
  request that edits `merge-hold.yml` or a gate's workflow can still change
  what runs. Review of `.github/**` (Protected files) is the control; a
  ruleset that requires an independent review of `.github/**` changes, or a
  base-side `pull_request_target` check, is an owner decision outside #494.
- **K2, command-line generations: managed.** merge-hold calls a selector of
  its own generation. `select-ci` (head) calls the base selector, so a new
  `plan` flag reaches `select-ci` only after the selector that knows it is on
  `main`; `--base-ref` was added in phase 3 and is passed by `select-ci`
  (only when set) from phase 4.
- **K3, shadow plans are not evidence: unchanged by design.**
- **K4, branch-blind applicability: closed.** `--base-ref`, see "Plan
  algorithm and precedence".
- **K5, runtime escapes: narrowed.** `coverage` reports
  `env!("CARGO_MANIFEST_DIR")` joins with a `..` literal and `include*!` of an
  environment variable; `services/nas/native-volume/tests/volume.rs:207` and
  `tools/update-tool/tests/roundtrip.rs:305` are registered. Paths built in
  other ways (variables, several statements, Python harnesses reading files)
  remain a limit; integrated native suites keep the broad `native` input set.
  A tracked `.rs` file reached through a `CARGO_MANIFEST_DIR` join is scanned
  as source even when a test only reads it as data; that can over-report an
  escape (a false block in host-quality, never a narrower plan).
- **K6, root-scoped library escapes: closed.** `escape-scope-mismatch`; the
  zune-jpeg test-image includes are now `always`.
- **K7, job conditions: closed.** See "Job conditions".
- **K8, protected files: closed.** `tools/ci_impact.py` and
  `tools/merge_hold.py` are on the Protected files list in `AGENTS.md`;
  `.github/ci-impact.toml` already was (`.github/**`).
- **K9, activation OR-guard heuristic: unchanged, report only.** Activation
  correctness is not inferred from it; merge-hold judges actual results.
- **K10, `@nonnative` gates that never start: open, fail-closed.** On a
  tooling-metadata-only pull request (phase 5 C2) GitHub starts none of the 13
  `@nonnative` workflows, but the plan can still expect them: after a pre-diff
  fallback that merge-hold accepts (`ambiguous-merge-base`, `shallow-history`,
  `missing-history`, `diff-failed`, `unknown-diff-status`, `diff-parse`), after
  `diff-too-large` (more than 5,000 files), or under a rollback or full
  `pull_request` mode with more than 300 changed files. merge-hold then reports
  them Pending until a re-run with a usable diff or a new head. A fallback before classification (for example
  `cargo-manifest-missing`, or a Cargo construct on the base) instead fails
  those rows as possibly hidden inputs, with a message that names the
  `core_only` paths. The causes are broken history, an oversized diff, a
  transient read failure, a broken base catalogue, an active rollback or an
  unmodelled Cargo construct on the base; only the last persists, because once
  merged onto `main` it fails the 13 rows on every later tooling-only pull
  request until the construct is modelled.
- **K11, a gate added to `main` after a head's last run: open, caught in the
  queue.** A pull request's checks cover the steps its merge ref had when
  they ran. A gate that lands on `main` later, such as the privacy scan of
  added lines (2645185a), first judges that head in the merge group, where a
  finding ejects the entry and rebuilds the groups behind it (#712, run
  46920220950, 2 December 2026). Before an enqueue whose last CI run is older
  than a change to `ci.yml#host-quality` on `main`, the owner first merges
  `main` in, which gives a new head and a fresh run, and only then may run the
  privacy scan locally:
  `python3 -B tools/privacy_diff_scan.py --base "$(git merge-base origin/main HEAD)"`
  (exit 0 means no finding). Scanning before that merge reads the older
  allowlist of the stale merge base and can report false findings (#692:
  seven private-ip findings that the merge group did not report). The same
  applies to any other new gate; the merge group stays the authoritative check.

- **A new use of the former product name fails `host-quality`.** Test it before a push:
  `python3 -B tools/check_product_name.py --base "$(git merge-base origin/main HEAD)"`.
  Existing names stay usable until the mechanical rename; a new crate, variable or symbol is
  called `baryon-os` or `baryon_os` (ADR-PRODUCT-NAME-20261209, amendment, points 1 and 5).

## Phases

- **2a (PR #499, merged):** catalogue, selector, tests and this contract. No
  CI wiring.
- **2b (PR #501, merged):** the `ci-impact-shadow` job and the `select-ci`
  action run the trusted base copy of the selector on every event and preserve
  the plan; a report-only step preserves the catalogue coverage report.
- **3 (enforce, merged):** merge-hold recomputes the plan from base-side code
  and blocks until every applicable gate passed on the pull request head;
  host-quality asserts catalogue consistency; limits K4, K6, K7 and K8 closed.
- **5 (fail-closed native selection):** C1, a path filter may hide only
  metadata (see "Expected set"); C2, `"@nonnative"` on the pull_request
  trigger of 13 backstopped native workflows (see "Selection"); C3, the
  advisory candidate shadow plan (see "Shadow-mode wiring").
- **4 (current, select):** component leaves per variant, app-management and
  net-tls per job; see "Selection".
- **Rollback:** setting `policy.mode = "full"` in the catalogue on the base
  branch makes every plan full immediately: every workflow that its own
  path filter starts runs everything while merge-hold keeps verifying every applicable gate, and host-quality,
  qemu-smoke, CodeQL and the acceptance hold are unchanged. `shadow` (above)
  is the separate emergency switch for the enforcement itself.

## Stable obligation references

- ADR-MERGE-HOLD-20261113: `.github/workflows/merge-hold.yml` runs `tools/merge_hold.py` for the SHA-bound merge hold.
- ADR-CI-SECURITY-ALERTS-20261111: `.github/workflows/security-alerts.yml` runs `tools/security_alerts_summary.py` for the public-safe alert summary.

## Public-infrastructure isolation (owner decision of 2 December 2026)

Record: #667 issuecomment-7342147227, part 2. Public workflows never reach the project owner's private
infrastructure. `tests/test_ci_workflows.py::PublicInfrastructureIsolationTests` (host-quality) enforces it:

- every job uses a literal standard GitHub-hosted label (`ubuntu-24.04`, `ubuntu-26.04` or `ubuntu-slim`).
  The project owner restricts CI to free standard runners. This also applies to
  manual runs. The native window-session matrix uses `ubuntu-24.04` for every leg. The tests reject
  runner expressions, label lists, groups and self-hosted runners. Reusable workflows must be local
  (`./.github/workflows/`) and pass the same checks.
- workflows may reference only the secrets `GITHUB_TOKEN` and `BARYON_PROJECTS_TOKEN`. They may not
  reference configuration variables. The tests check expressions and bare conditions in both raw text
  and decoded YAML. They reject secret inheritance, whole contexts and indirect references.
- no inline `run` script or action reference uses SSH, tunnel, relay or listening-socket tooling (scripts
  called from a step are reviewed like any other code, not by this test);
- workflow triggers come from an allowlist (`pull_request`, `merge_group`, `push`, `schedule`, `workflow_dispatch`,
  `workflow_call` for a local reusable workflow, and `workflow_run` only for the internal merge-hold re-check);
  only `actions/download-artifact` may fetch artifacts, for the same run only, and no `gh run download`, artifact
  REST path known to these tests (`/actions/artifacts`, `/actions/runs/<id>/artifacts`, also via `curl` or a
  continued line) or `github-script` step is allowed. These tests close the known artifact routes; a run script that downloads from another URL is reviewed like any other code,
  and third-party actions are pinned and reviewed, not allowlisted. An owner-approved, signed ingestion path for
  physical results would be a new, explicit exception.

Not enforceable from a workflow test: runner registrations and runner-group settings are organisation settings
reserved to the project owner. State verified with the GitHub API on 2 December 2026: 0 self-hosted runners at
organisation and repository level; `baryon-heavy-16` is a GitHub-hosted larger runner (16-core) in group
`Baryon-Heavy`.

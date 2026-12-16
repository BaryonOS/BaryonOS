# Contributing to Baryon OS

Baryon OS is an independent operating-system research project with its own Rust kernel. Contributions must preserve the existing architecture, security, and evidence boundaries; the kernel may not be silently replaced by an existing operating-system kernel.

## Project language

English is the shared language for project documentation, code comments, issues, pull requests and discussions. Use clear, professional English so contributors across Europe and beyond can follow the work. Project documentation uses an impersonal, scientific style: state requirements, design choices, observations and uncertainties precisely. Use established technical terms consistently. Private conversations may use the participant's preferred language.

Preserve technical identifiers, commands, file paths, test fixtures, literal UI strings and original source quotations. Explain unfamiliar Dutch product names, such as **Materiaal**, in English when needed. Historical evidence retains its original wording; translations must not change its claims or imply a new test run.

## Choose the right place first

Use [Discussions](https://github.com/BaryonOS/BaryonOS/discussions) for questions, design trade-offs, and user-experience proposals. Use [Issues](https://github.com/BaryonOS/BaryonOS/issues/new/choose) for reproducible defects, CI/test problems, documentation corrections, and bounded implementation tasks.

The [community guide](docs/COMMUNITY.md) explains which channel fits each type of contribution. Search for existing work before opening a new issue or proposal. An ordinary submission does not start an agent pipeline; a maintainer reviews an actionable task before assigning a pipeline label.

Participation is governed by the [Code of Conduct](CODE_OF_CONDUCT.md).
Accessibility priorities, current limitations, and barrier-reporting routes are
documented in [ACCESSIBILITY.md](ACCESSIBILITY.md).

## Development environment

Before making a change, read:

1. `AGENTS.md` and any local `AGENTS.md` files under the directories being changed;
2. the relevant architecture, security, and implementation contracts;
3. [DEVELOPMENT.md](docs/DEVELOPMENT.md) for the current toolchain and execution path;
4. [TEST-STRATEGY.md](docs/TEST-STRATEGY.md) for the required evidence level.

The main toolchain is pinned. Do not substitute a different Rust, QEMU, or firmware version for a required gate without documenting the difference explicitly.

## Architecture and security rules

- Keep kernel, userspace, drivers, IPC, and capability authority separated.
- Do not widen a capability, trust boundary, or network permission merely to make a test pass.
- New `unsafe` code requires a concrete invariant and appropriate negative tests.
- Do not trust user pointers, IPC lengths, DMA descriptors, or external input without validation.
- Do not introduce home-grown cryptographic primitives.
- Host prototypes, native execution, emulator evidence, and physical-hardware evidence must be reported separately.
- Secrets, production keys, personal data, and real host disks do not belong in tests, logs, or evidence bundles.

## Dependencies

A new dependency requires review of provenance, version, maintenance, licence, relevant build scripts, and `no_std` suitability where applicable. Pin the version and update the relevant dependency and third-party documentation.

## Code and documentation

Rust code is formatted with `rustfmt`, and relevant code should pass the agreed Clippy checks without introducing new warnings. Python and shell tooling should follow the existing repository conventions.

Project documentation uses an impersonal, scientific style: precise, testable, and free of unsupported claims. Historical logs and source-bound evidence files are not rewritten editorially.

## Verification

Run at least the targeted tests, formatting, and linting relevant to the change. Use the broader gate when a shared interface, capability, driver boundary, or native integration is affected. Milestone acceptance may require additional gates tied to the tested source version.

A test that was not run is not a passing test. The current repository ruleset requires the `host-quality` and `qemu-smoke` checks before `main` can be updated.

### Code coverage

The `host-quality` job collects line coverage for the host-side test suites and
publishes Cobertura reports to GitHub's code coverage API on `main` and pull
requests. Run the same instrumented commands locally when useful:

- Rust (main workspace members): `cargo llvm-cov -p <package> ... --cobertura --output-path build/coverage-raw/rust-cobertura.xml` (requires `cargo install cargo-llvm-cov` and the `llvm-tools` rustup component).
- Python (`tools`, `.agents/skills/os-dev/scripts`): `coverage run --parallel-mode -m unittest discover ...`, then `coverage combine && coverage xml`. Settings live in `.coveragerc`.
- Node.js (`ui/prototype`, `services/nas`): `c8 node --test ui/prototype/tests/*.test.mjs services/nas/tests/*.test.mjs`. Settings live in `.c8rc.json`.

Coverage output is written under `build/coverage-raw/`, which is already ignored by Git.

## Pull requests

- Work on a small, reviewable branch.
- Open a new pull request as a **draft** first.
- Use squash merge; the repository requires linear history.
- Resolve review threads before finalising the pull request.
- Describe the goal, scope, security invariant, commands actually run, evidence boundary, risks, and rollback.
- Bind evidence to the exact source revision; an old green run is not evidence for a new head.
- The 0–100% progress score increases only when an existing criterion is fully and demonstrably accepted. It may decrease when a previously accepted criterion returns to Open because of a regression, missing evidence, or an earlier claim that proved too broad. An assessment is recorded after every task, even if the score is unchanged; an unchanged score goes into a new file under `docs/progress/assessments/` (ADR-PROGRESS-ASSESSMENTS-20261125).

### Holding a pull request for native acceptance

Merging requires the project owner's explicit approval, except that the six
workstream sessions (S09, U, N, UI/UX design, B and H) may squash-merge their
own pull requests once the conditions of `ADR-MERGE-DELEGATION-20261123` hold.
An explicit integration assignment also supplies authority within its scope.
Direct merges use an expected-head guard. Auto-merge may be enabled after review,
dependencies, feedback and non-required acceptance are complete, while required
checks finish. Disable it before a push or base change and reassess a changed
head before re-enabling it. These permissions do not waive any acceptance gate
(owner decisions of 23 and 24 November 2026). The `merge-hold`
check enforces the remaining case: a pull request whose merge condition
includes acceptance outside the required checks, for example a dispatch-only
native matrix, soak or final gate. A job skipped by its `if` condition reports
success and does not block a merge on its own.

- Set the `acceptance-pending` label when the pull request is opened, or
  before any merge request.
- After that acceptance has passed, not been skipped, on the current head
  commit, a participant with write access comments the exact line
  `acceptance-released: <40-character head SHA>`, with a link to the passing
  run on that head in the same comment, and re-runs `merge-hold`.
- A new push changes the head SHA, so the hold applies again until a new
  release comment names the new head.

The labels can be set through the REST API, which works where GraphQL is
unavailable:

```sh
gh api -X POST repos/BaryonOS/BaryonOS/issues/<PR>/labels -f 'labels[]=acceptance-pending'
gh api -X DELETE repos/BaryonOS/BaryonOS/issues/<PR>/labels/acceptance-pending
```

Removing the label does not release a hold: the `DELETE` command only corrects
a label that was set in error, never one whose acceptance has not passed.

In a merge queue, `merge-hold` also runs on every merge group. It waits until
the group's `host-quality` and `qemu-smoke` have completed and every entry
ahead has left the queue or finished its own required checks (an entry whose
`merge-hold` failed early does not count as proof for the entries ahead of
it), then reads the
labels and comments of every pull request the group contains. A hold set before
that read blocks the merge; a hold set after it, while GitHub is merging the
group, is not seen. Set the label before adding a pull request to the queue;
to apply a hold to a pull request already queued, also remove it from the
queue. A pull request ahead that has already merged is on `main` and is not
evaluated again. Once the group's own `host-quality` and `qemu-smoke` have
completed, a group whose commit has left the queue (ejected or rebuilt) fails
as soon as two consecutive queue reads, one poll apart, no longer list it; if
the wait exceeds 45 minutes the check also fails closed and the group leaves
the queue.

A released hold passes in the queue only when that pull request's own queue
entry lands exactly the released tree. Release it on a head that is up to date
with `main`, and let the entries ahead of it merge first; a released pull
request queued behind others usually lands a different tree and fails until it
is updated and released again.

This assumes five queue ruleset settings: it requires only `host-quality`,
`qemu-smoke` and `merge-hold`; has "Only merge non-failing pull requests" set
to Yes; uses a minimum group size of 1 with no merge-limit wait; builds each
pull request separately (no batching); and sets the status check timeout to at
least 60 minutes, above the 45-minute `merge-hold` wait and its 50-minute job
timeout. Before enabling a live queue, verify these five settings and handle
reruns of predecessor checks: either invalidate and rebuild all affected
successor groups on every rerun, or implement and verify reevaluation of all
predecessors instead of trusting the nearest successful `merge-hold` shortcut.
The shortcut alone cannot detect a newly pending check beyond that entry.
The queue remains disabled until this prerequisite is met and tested.

A label change made with a workflow's `GITHUB_TOKEN` starts no new
`merge-hold` run. `merge-hold` becomes a required status check only after its
workflow is on `main` and verifiably reports on pull requests (see
ADR-MERGE-HOLD-20261113).

Waiting for a PR merge does not stop a workstream. Continue independent work in
a separate branch or a correctly stacked dependent branch; preserve the child
delta when its parent is squash-merged. Return to verify the actual main landing.

CodeRabbit and other automated review systems are additional review layers. They do not change the acceptance criteria and do not replace required runtime tests or independent human review.

## Licensing contributions

Baryon OS is proprietary and source-available; the terms are in
[LICENSING.md](LICENSING.md). New contributions are made for the project owner and are not licensed under MPL-2.0. Do not add lines to [MPL-2.0-FILES.txt](MPL-2.0-FILES.txt), which is a closed historical record, and do not add `SPDX-License-Identifier: MPL-2.0` or other open-licence notices to project-owned files. Contributions from persons other than the project owner are not accepted until contributor terms are published. Third-party code or assets may only be added when their provenance and terms are documented explicitly.

## Security issues

Follow [SECURITY.md](SECURITY.md). Do not publish exploit details, credentials, or sensitive reproduction data in a regular issue or discussion.

# ADR-CI-MAIN-REPEATS-20261223 — No repeat on main of what the queue just passed

**Status:** decided by the project owner on 22 December 2026, recorded in
[#494](https://github.com/BaryonOS/BaryonOS/issues/494). It replaces one part of the decision of
16 December 2026 (PR 1248): a commit of `main` no longer needs a complete run of its own when the
merge queue completed the same run on that commit. The rest stays: a later merge never cancels a
running run on `main`.

## Context

The merge queue tests the exact commit that becomes `main`. Every landing then started the same
tests once more on that commit, while the next queue commit waited for runners.

Measured on the last 40 landings of 22 December 2026:

- All 40 commits of `main` had the SHA the queue had tested.
- The specialist workflows ran no job on `main` that the queue had not run on the same commit.
- An ordinary code change used about 250 runner minutes in the queue and the same again on `main`.

A second run of the same commit can only show a fault that does not appear every time. One round a
night finds those too, and at a quieter moment.

**Decision:**

1. **Proof, not assumption.** The merge-group gate of a workflow now also runs on a push to
   `main`. It leaves the jobs below it out only with proof: the newest `merge_group` run of the
   same workflow on the same commit completed with success, each of its jobs passed or was skipped,
   and at least one passed. The queue then ran the same jobs on the same tree.
2. **Any doubt runs everything.** That covers a commit that did not pass the queue, a workflow the
   queue's selection left out, an incomplete listing, an API error and a restarted run.
3. **Always started by a landing.** The required checks, which also fill the caches; the extended
   security scan; reproducibility and the Windows package, which the queue does not run; and the
   three workflows with a `select` job (`app-management-quality`, `component-leaves`,
   `net-tls-quality`), which can test less in the queue. `ci.yml` keeps one waiting run on `main`,
   so a newer landing can still replace it before it starts: 40 of its last 100 runs ended so.
4. **The full round.** `main-round.yml` restarts everything left out or replaced on the newest
   `main` commit once a night. A restarted `ci.yml` run has its own group, so no landing replaces
   it. The round passes only when every push run of that commit passed and every gated workflow
   has a run there. A failure opens or updates one issue with the runs and the landings since the
   last round that passed.
5. **Before a release** the full round runs on the release commit and must pass. A GitHub rerun is
   possible for 30 days after the first run.
6. **A promoted gate is no repeat.** When a gate runs under KVM in the queue without its TCG run
   (ADR-CI-KVM-PROMOTION-20261222), its TCG job on `main` must not depend on this gate job.

## Consequences

- A fault that appears only sometimes is found the next morning instead of after the landing. The
  report lists the landings it can come from.
- The first runs of a commit on `main` stay visible: the gate states the queue run it relies on.
- `tools/tests/test_main_repeat.py` fails when a job of a gated workflow starts under different
  conditions in the queue and on `main`, or when one of its steps depends on the event.

**Rollback:** a pull request that restores the `merge_group` condition of the gate jobs and
`GATE_CONDITION`. Every landing then runs everything again; no stored state is involved.

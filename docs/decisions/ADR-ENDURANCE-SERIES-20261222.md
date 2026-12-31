# ADR-ENDURANCE-SERIES-20261222 — Endurance is a series of intensive runs, not one long run

**Status:** Accepted. The project owner decided on 22 December 2026 that the endurance test is a number of intensive runs in a row without an error, not one run of seven days, and suggested the free GitHub runners and a start only when all functions are built in and the system starts. On 23 December 2026 the project owner confirmed, on a separate question, that the series also replaces the uninterrupted 24-hour run of FR-R02. Both decisions were given in the project chat, which has no public link. The numbers below are an implementation decision within them.

**Decision:** Ten runs in a row, each of at most 4 hours, on one frozen release image and without an error. They replace the runs of 24, 72 and 168 hours in FR-R02 and RC-09, in the virtual machine and on reference hardware. The 100 cold starts of FR-R02 stay.

## Rules

1. **Start condition.** All components of the release are on `main`, and one release image installs, starts and lets a person sign in. No series runs on an earlier image.
2. **Content of a run.** Rounds of combined use for 2 hours without a restart and without a pause, then ten cold starts with work before each stop. The use includes the network failures and the full storage that FR-R02 names. Limits are frozen before the first run and are never relaxed.
3. **Slow leaks.** A leak follows the number of actions, so a run counts work, not hours. After each round it closes everything and compares the same idle state exactly: after the warm-up, the same number of handles per process, no rise in memory in use, and the same free storage once deleted data is removed. After an injected fault, the comparison waits until the replacement is ready. Memory after each replacement of a service is compared with memory after the one before it, so that a loss per replacement shows too. The report also holds memory in use and free storage over time, per run and across the ten runs. A slope alone is no longer the measure, because a short run can hide a small one.
4. **Wear.** Each run passes its test disk to the next one. The disk holds test data only.
5. **Faults.** Every second run injects faults under load. During the 2 hours without a restart these are faults that a service replacement repairs. Faults that restart the machine by design, such as a fatal kernel fault, belong to the part with the cold starts. In the other runs nothing may fail.
6. **An error ends the series.** It is repaired with a test that fails without the repair, and the series starts again at the first run on the new image. When the runner itself disappears, only that run is repeated, from the disk of the run before it. The report names which of the two happened, and what it cannot tell counts as an error.
7. **Place.** Standard GitHub runners, started by hand, one job at a time and never as a check on a pull request. A job there ends after 6 hours, which is why a run has at most 4. Image, test disk and logs together stay below the 14 GB of storage that GitHub documents for such a runner. If they do not fit, the same series runs locally.

Reference hardware runs the same series. That evidence stays open and is not replaced by runs in a virtual machine.

## Why ten runs of this length

Together they hold 20 hours of uninterrupted load, 100 more cold starts and a disk that ages through all of them. An error that needs more than 2 hours without a restart to appear, and that leaves no trace in the counts of rule 3, can be missed. The project owner accepted that risk with the decision of 23 December 2026.

## What this changes

- FR-R02 in the [binding acceptance matrix](../FULL-TEST-RELEASE.md) and its [context](../FULL-TEST-RELEASE-CONTEXT.md), RC-09 in [ADR-SERVICE-RECOVERY-20261222](ADR-SERVICE-RECOVERY-20261222.md), the endurance part of the [test strategy](../TEST-STRATEGY.md) and the [physical test package](../implementation/PHYSICAL-TEST-PACKAGE.md).
- The decision of [9 December](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7553419736) to run 24 hours on candidate C6 lapses. In the historical [decision register](../DECISIONS.md), the 24 hours of the endurance budget and of item O4 are amended by this record; the text there stays.
- Dated evidence keeps its text. That includes the [budget of 9 December](../verification/fr-r02-budget-20261209/BUDGET.json) and the [physical protocol of 2 December](../verification/r02-physical-protocol-20261202/PROTOCOL.md). The final image gets a new dated budget, and the physical protocol gets a dated amendment before that measurement.

The plan is in [#1629](https://github.com/BaryonOS/BaryonOS/issues/1629). The runner (`tools/run_endurance.py`) and its workflow exist; what they do not cover yet is in [CI.md](../CI.md). No series has run.

**Rollback:** Restore the hours in these documents. No code depends on this record.

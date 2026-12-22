# ADR-ENDURANCE-SERIES-20261222 — Endurance is a series of intensive runs, not one long run

**Status:** Accepted. The project owner decided on 22 December 2026 that the endurance test is a number of intensive runs in a row without an error, not one run of seven days, and asked for the free GitHub runners and for a start only when all functions are built in and the system starts. That the 24-hour run of FR-R02 is replaced as well follows from the limit of 6 hours on those runners. The numbers below are an implementation decision within that.

**Decision:** Ten runs in a row, each of at most 4 hours, on one frozen release image and without an error. They replace the runs of 24, 72 and 168 hours in FR-R02 and RC-09. The 100 cold starts of FR-R02 stay.

## Rules

1. **Start condition.** All components of the release are on `main`, and one release image installs, starts and lets a person sign in. No series runs on an earlier image.
2. **Content of a run.** Rounds of combined use for 2 hours without a restart and without a pause, then ten cold starts with work before each stop. FR-R02 keeps its network failures and full storage. Limits are frozen before the first run and are never relaxed.
3. **Slow leaks.** After the warm-up, the same point in each round shows the same number of handles per process, no rise in memory in use, and the same free storage once deleted data is removed. A slope over a day is no longer the measure, because a short run can hide a small one.
4. **Wear.** Each run passes its test disk to the next one. The disk holds test data only.
5. **Faults.** Every second run injects faults under load, for RC-09. In the other runs nothing may fail.
6. **An error ends the series.** It is repaired with a test that fails without the repair, and the series starts again at the first run on the new image.
7. **Place.** Standard GitHub runners, started by hand, one job at a time and never as a check on a pull request. A job there ends after 6 hours, which is why a run has at most 4. If the image does not fit on such a runner, the same series runs locally.

Reference hardware runs the same series. That evidence stays open and is not replaced by runs in a virtual machine.

## Why ten runs of this length

Together they hold 20 hours of uninterrupted load, 100 more cold starts and a disk that ages through all of them. An error that needs more than 2 hours without a restart to appear, and that leaves no trace in the counts of rule 3, is not found. That risk is accepted with this decision.

## What this changes

- FR-R02 in [FULL-TEST-RELEASE](../FULL-TEST-RELEASE.md), RC-09 in [ADR-SERVICE-RECOVERY-20261222](ADR-SERVICE-RECOVERY-20261222.md) and the endurance part of the [test strategy](../TEST-STRATEGY.md).
- The earlier decision to run 24 hours on candidate C6 lapses.
- Dated evidence keeps its text. That includes the [budget of 9 December](../verification/fr-r02-budget-20261209/BUDGET.json) and the [physical protocol of 2 December](../verification/r02-physical-protocol-20261202/PROTOCOL.md). The final image gets a new dated budget, and the physical protocol gets a dated amendment before that measurement.

The plan is in [#1629](https://github.com/BaryonOS/BaryonOS/issues/1629). Nothing of the series is built yet.

**Rollback:** Restore the hours in the three documents. No code depends on this record.

# Project status and roadmap

[Back to the home page](https://github.com/BaryonOS/BaryonOS/wiki/Home)

**Current authority:** execution status, acceptance and the roadmap are maintained in the repository sources below. This wiki is a reading guide and keeps no separate score, accepted-criterion list or open-status register. Its earlier assessment remains available in the existing Wiki Git history.

## Three ways to read a result

- **Can the user complete the task?** Start with [release requirements](https://github.com/BaryonOS/BaryonOS/wiki/Release-and-acceptance). Check for an integrated workflow and what happens on refusal, failure and restart.
- **What did the test establish?** Follow the [evidence guide](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence) to identify the build, environment and observed outcome.
- **Where is remaining work tracked?** Use the [current checkpoint](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) and the delivery review in the [criterion register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress.json). A dated [overview](https://github.com/BaryonOS/BaryonOS/blob/main/docs/STATUS.md) may precede later integration results.

## Fixed product rubric

The [criterion register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress.json) records the current score, criterion states, source binding and evidence. [PROGRESS.md](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md) defines its fixed weights and acceptance rules. Partial implementation is not acceptance; regressions may reopen a criterion.

The score is a planning measure of demonstrably delivered functionality, not remaining development time or a security percentage. One hundred points represents the agreed complete, maintainable OS suitable for daily use on documented supported hardware. A Wiki edit awards no points and supplies no new test results.

## What the accepted components demonstrate

A criterion's claim is limited to its recorded source version, profile and evidence. Host tests, native QEMU execution, physical-hardware testing and independent human review are distinct evidence levels. The current register determines which criteria are accepted; this page does not reproduce those decisions.

Historical component reports remain useful examples of bounded evidence:

- [U01 window-session evidence](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/docs/verification/mature-session-20261102/U01-ACCEPTANCE.md) describes the tested native session and compositor recovery.
- [N01 network evidence](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/docs/verification/n01-native-service-20261102/README.md) describes the synthetic-peer test scope.
- [L02 simulator evidence](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/docs/verification/L02-ACCEPTANCE.md) concerns local software simulation, not a physical QPU or measured quantum acceleration.

These links are explicitly pinned to the historical source `6e429de98b5c692ccceaa12973818eecb1622062`, reviewed on 8 November 2026. They are not a statement of current acceptance and were not rerun for this Wiki update.

## Open product boundaries

The [full release assignment](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md) defines the required product scope. The [privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) and [accepted decisions](https://github.com/BaryonOS/BaryonOS/blob/main/docs/DECISIONS.md) retain the independent-kernel ambition and Security Floor. Component evidence alone does not demonstrate a complete secure product, daily-use NAS integration, physical-hardware support or release readiness. Current gaps belong in the checkpoint and criterion register.

## Follow the existing roadmap

| Question | Current canonical source |
|---|---|
| What was executed, on which source, and what happens next? | [PROJECT-STATE.md](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) |
| Which criteria are accepted, with what evidence and score? | [progress.json](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress.json) and [PROGRESS.md](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md) |
| What must the complete release demonstrate? | [FULL-TEST-RELEASE.md](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md) |
| What is the product and development route? | [ROADMAP.md](https://github.com/BaryonOS/BaryonOS/blob/main/docs/ROADMAP.md) |

Links containing `main` follow the repository's current source. Historical checkpoints and test results retain their own dates and commits; they do not become current merely by appearing in this guide.

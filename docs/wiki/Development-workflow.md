# Development workflow

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Building and testing](https://github.com/BaryonOS/BaryonOS/wiki/Building-and-testing)

Baryon OS uses small, traceable changes with explicit interfaces and test evidence bound to its source. The historical edition of this reading guide was prepared on 8 November 2026 from [`6e429de9`](https://github.com/BaryonOS/BaryonOS/commit/6e429de98b5c692ccceaa12973818eecb1622062). Current repository instructions and contracts remain authoritative. English translation: 9 November 2026. [Project instructions][agents]

## Start with the current working state

Record the branch, HEAD and `git status --short` before changing anything. Preserve unfinished work. Then read the README, the top checkpoint in `docs/PROJECT-STATE.md`, the privacy contract and the complete release brief. Find relevant decisions, implementation contracts and local `AGENTS.md` files for the affected directories.

| Source | Purpose |
|---|---|
| [AGENTS.md][agents] | Workflow, architectural boundaries and responsibilities |
| [PROJECT-STATE.md][state] | Source version, completed checks, open work and next step |
| [FULL-TEST-RELEASE.md][release] | Complete product brief and required acceptance |
| [PROGRESS.md][progress] | Meaning and maintenance of the fixed development rubric |
| [TASK-TEMPLATE.md][task] | Scope of one executable task |

Older research and status documents remain historical sources. An old statement about missing functionality must be checked against current code and the latest evidence.

## One task, one owner

Give each task a concrete goal, base commit, permitted files, interface owner, invariant to preserve, and positive and negative acceptance criteria. An invariant is a condition that must remain true even when faults occur, such as an app never obtaining permissions for another app's storage domain.

Work on a short-lived branch or a separate worktree. Distribute independent work across agents with separate write scopes. One integrator manages shared interfaces, merging and the progress register. A second AI review is an additional check, not an independent human audit. [Task contract][task] · [Collaboration][workflow]

## Using Graphify

Use only the **hosted Graphify MCP** for `BaryonOS/BaryonOS`. The graph helps locate definitions, callers/callees, file dependencies, impact and associated tests. Before code changes, use `recall` with the affected paths; afterwards, record a durable decision or discovered pitfall in a self-contained `remember` note.

Graphify follows the indexed state of `main`. Check the index commit, coverage and results against the actual files on the working branch. A missing graph edge does not prove that no dependency exists. Use text search for literal strings, configuration and unindexed files. Do not create a local Graphify index. [Graphify conventions][agents]

## From a change to a verifiable result

1. Read the existing implementation and describe the expected change during normal operation and faults.
2. Implement a bounded step. Preserve isolation, capability checks and other existing security boundaries.
3. Run appropriate targeted checks and required integration or native gates on the combined source. Successful compilation does not prove booting; a VM probe does not prove physical-hardware behaviour.
4. Record the command, source commit, configuration, exit status, relevant logs and artefact hashes. Explicitly identify checks that were not run and known defects.
5. Have the lead agent maintain the checkpoint and existing progress assessment. Only fully demonstrated criterion evidence earns points.

Use the [current workflow files][ci-live] for changing CI commands and runner settings. The [reviewed CI snapshot][ci] contains separate host and QEMU jobs; this wiki does not declare their current execution status successful. The [test strategy][strategy] describes the boundaries of each evidence level.

## Checking a pull request

Check the [contribution terms](https://github.com/BaryonOS/BaryonOS/wiki/Licensing-and-contributions) first. Review the exact change and its base. The [repository rules](https://github.com/BaryonOS/BaryonOS/blob/main/AGENTS.md), [CI guide](https://github.com/BaryonOS/BaryonOS/blob/main/docs/CI.md) and [workflow definitions](https://github.com/BaryonOS/BaryonOS/tree/main/.github/workflows) describe draft review, privacy checks, applicable gates and the protected merge queue. A successful check belongs to a particular commit. After integration, confirm that the intended change actually appears on the target branch.

The [assessment records](https://github.com/BaryonOS/BaryonOS/tree/main/docs/progress/assessments) explain work that leaves the score unchanged. Formal acceptance uses the [rubric](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md). Changes to a wiki page alone supply no evidence of OS behaviour.

## Integration and maintenance

New PRs start as drafts. Keep commits small, verify content preservation and follow existing branch rules. Waiting for CI need not stop independent follow-up work; an incoming failure takes priority over new work on the same branch. Releases, infrastructure and physical-device writes have separate boundaries. [Git conventions][agents]

Maintain this wiki as a reading guide: connect explanations to source files, state the reviewed version and update outdated summaries. A wiki edit does not itself provide new OS acceptance points or replace a roadmap or evidence archive.

[agents]: https://github.com/BaryonOS/BaryonOS/blob/main/AGENTS.md
[state]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md
[release]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md
[progress]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md
[task]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/TASK-TEMPLATE.md
[workflow]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/CODEX-WORKFLOW.md
[ci-live]: https://github.com/BaryonOS/BaryonOS/tree/main/.github/workflows
[ci]: https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/.github/workflows/ci.yml
[strategy]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/TEST-STRATEGY.md

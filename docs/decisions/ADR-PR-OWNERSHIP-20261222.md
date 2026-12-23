# ADR-PR-OWNERSHIP-20261222 — Every agent owns its pull requests until they are on main

**Status:** Accepted by the project owner on 22 December 2026. The text is subject to the independent review of protected files.

**Decision:** Whoever starts a change owns it from the first implementation until it is on `main` or is withdrawn with a reason. There is no separate PR guard. That role was tried and did not work well enough. Nobody hands ownership over to one, and a context reset does not end it.

**Workstreams:** project coordinator, Builder, CI, design, the universal file format and research. A temporary session has the same ownership. It ends when its assignment is on `main` and nothing relevant is left within its mandate. Autoference has its own Builder and its own rules in its own repository. CI serves both repositories. Legal review stays on call for a concrete question, as in [ADR-BUILDER-INTEGRATION-20261218](ADR-BUILDER-INTEGRATION-20261218.md): no standing approval step and no general veto.

**What happens to the duties of the PR guard:**

| Duty | From now on |
|---|---|
| Watching pull requests, CI results, the merge queue and the landing | The owner of the pull request |
| Labels, milestone, project fields and issue link | The owner of the pull request |
| Security and quality findings | The owner of the code |
| Formal acceptance of a criterion and the score | The criterion owner, in its own pull request, after verification by someone else, and reviewed by someone else |
| Overlapping write sets, stopped chats, resets, model and effort proposals | The project coordinator, without becoming an approval step |

Older records, role contracts and handoffs that still name the PR guard are read with this table. The role contract `specialist_guard`, its adapters and the resume pointer `docs/handoffs/PR-WATCHER/` are removed.

**Unchanged:** required checks, merge holds, the review of protected files by someone other than the merging workstream, the Security Floor, the acceptance criteria and the owner's approval of model and effort changes. Agents keep working on independent tasks while checks and reviews run, with no more unfinished pull requests than CI and the merge queue can process.

**Supersedes:** the PR guard parts of ADR-GOVERNANCE-AUTONOMY-20261127, ADR-PROGRESS-OWN-ROWS-20261127, ADR-MODEL-GOVERNANCE-20261202 and ADR-SPECIALIST-TEAM-20261125, and the list of delegated sessions in ADR-MERGE-DELEGATION-20261123.

**Rollback:** A later project-owner decision may appoint a guard again. Restore the role contract from the Git history and transfer the open duties by name.

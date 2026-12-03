# PROVENANCE — sanitised copy of `h03-dispi-modeset-20261123`

**Sanitised copy, not the original.** On 2 December 2026 the files listed below were sanitised under the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293), subject to B's protected-path review on the pull request that introduces this file. The original bytes remain in the repository history at `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`. The method is the reviewed pattern of `docs/verification/gui-idle-20261102/sanitise_paths.py` (#699), limited to an explicit file list.

## Classification

- Hash-bound inside the group: `SHA256SUMS` records the SHA-256 of every evidence file here (paths relative to this directory); `positive/result.json` pins the SHA-256 of `positive/qmp-trace.json` in its artifact digests. `qmp-trace.json` was sanitised first, its pinned digest in `positive/result.json` was then updated (and that file sanitised), and `SHA256SUMS` last.
- References outside the group: None found: a search of `main` for the full SHA-256 and the git blob id of every changed file (case-insensitive) finds them only in this group's binders.
- Not signed. Cited as evidence in `docs/progress.json` for H03 (open, not accepted) and by path in `docs/implementation/NATIVE-DISPI-MODESET.md`. No automated gate reads this group; `progress.py --check` confirms the cited paths still exist.
- Regeneration is not possible: the evidence was added to the repository on 23 November 2026 from runs on local machines that the isolation decision excludes from new evidence runs.

## What changed

- Local account paths: the Linux home directory and the Windows profile directory of the account (including the WSL mount form `/mnt/<drive>/Users/…`, a rule added to #699's drive-letter form) became `<home>`; the GitHub user name inside a local directory name became `<user>`.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file was replaced by its final hash, repeated until stable. A self-check before any write fails the run unless every binder entry holds the final hash of its target, no earlier hash remains and only the listed files and binders changed. No other byte, line or field changed (independent check: the same substitutions applied with a separate tool to the base files give identical bytes; line counts unchanged).

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the repository. The script refuses to run when `provenance.json` exists, so a rerun cannot replace this record. `provenance.json` is the machine-readable form of this record.

## Files (14)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `fcb8f55fece76999451fc6abbaf3f4e9ded8b5b1ec793eec88a8724ba48d8470` | `e5b40fa33789a712c3291ecfc566391c738854982ec21069d9a60f1ecb2f7501` |
| `checks/build-default.log` | paths | `d279aba455d14ae9111abdbc386d9785a3ee7e4bb215bb7b2af723f8945de040` | `2ffc3475bcdf0d1f43274b3bbaddc0a1864933725a2813cb2e7674d7225eccc8` |
| `checks/build-dispi.log` | paths | `c3748931f8520f9148e3cfa69a75917d83b19e4340f48764178635fb8e789e1a` | `045b67c0a41d68b4436661cf727713cbaf54b2c7820b7afa22bf613a9c734737` |
| `checks/build-display-probe.log` | paths | `b19bc0f6d63105ef9346dc6a2d3f680f1fef8bae4032f689cb1fd99e4240f28c` | `ae7804871ceb0b8f8804b595526c6c10451d3103fced5d86d9952bb000808b86` |
| `checks/build-graphics-g0.log` | paths | `a43a4f4db371f2d2f873948918c1b4f1eb41bfefd059f422e6738f8e1b675efd` | `c7d1eea4d0ba4faa40c9228dd359ed2e1ddbe5976e193346ce75428694316d91` |
| `checks/host-test_qsim_harness.log` | paths | `c489f25fdcf7fc8413fe14b7699fb27142f4bd03a5ef501f973e4f8278427942` | `1c5208cbfdd8a70962110265544e8550ba5a843d8afb077155dccd7bfb942a04` |
| `checks/run-dispi-negative.log` | paths | `e4948ccd55c84bb779940bec0bf1912532e1b3a1185d4e28a9ae889448b42101` | `b3e308be6196e2521acc363da4459b64d104be667ac97d491a22ce4eaff2d83e` |
| `checks/run-dispi-positive.log` | paths | `9dfaea9849cd6a7c090239b84337c274df7bd7675b74737637be36d186413c31` | `10f9e0a4b30e8e2aabcea31f2d91e8494cde622fa1629c3c3312e4c258c49989` |
| `checks/run-display-probe.log` | paths | `49f5b9270dd1604a038d709625863d1912d496967872ab4154330c5f66758eff` | `619bf7d34277888a029bf763f68b2f3a1178f6c5f396cf2df50f702aea27800d` |
| `checks/run-graphics-g0.log` | paths | `6599075331563083fa9f1aad79c7044afcbd3cebccbd96d8f374af172f691e25` | `54bc77c3cf9ccd6f6b52ca2857bffd55d2e878486ed0da495cbdf380ddb1c135` |
| `checks/smoke.log` | paths | `2cb283555b49bb1ad57f001a0d56ef048f9fef8999ed628aa07a23b5fb676665` | `cf5bcc562f04fc7fd33832596046b8eade0727a1f6b1e0844cae5569c92bd03c` |
| `negative/result.json` | paths | `bddde929b0a51d3c842d135e4621a694c557310336d0e7052aee3b662543a999` | `d98f2095d9b4e235b1fbf2e86375984966d9f42667c8531c0858e5f013bf3414` |
| `positive/qmp-trace.json` | paths | `aea5da32eacb7a361d2533bafa7beedb9f82bc8055df1b76e06dbc5775693b16` | `8cd3926d001b117abbd7cddf53ff82c53db59e972c960d8d81fa380e5c1b9779` |
| `positive/result.json` | paths | `28c8fb9c9ec435797761b71eccd46a14a0fd568c5722fdb4d047c3fad7de7e6c` | `317551e59bfa1050289c938d74e22cdcd291b31945367fc0993ce48b088ca162` |

## Binder entries (14)

| Binder | Binds | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|
| `SHA256SUMS` | `checks/build-default.log` | 1 | `d279aba455d14ae9111abdbc386d9785a3ee7e4bb215bb7b2af723f8945de040` | `2ffc3475bcdf0d1f43274b3bbaddc0a1864933725a2813cb2e7674d7225eccc8` |
| `SHA256SUMS` | `checks/build-dispi.log` | 1 | `c3748931f8520f9148e3cfa69a75917d83b19e4340f48764178635fb8e789e1a` | `045b67c0a41d68b4436661cf727713cbaf54b2c7820b7afa22bf613a9c734737` |
| `SHA256SUMS` | `checks/build-display-probe.log` | 1 | `b19bc0f6d63105ef9346dc6a2d3f680f1fef8bae4032f689cb1fd99e4240f28c` | `ae7804871ceb0b8f8804b595526c6c10451d3103fced5d86d9952bb000808b86` |
| `SHA256SUMS` | `checks/build-graphics-g0.log` | 1 | `a43a4f4db371f2d2f873948918c1b4f1eb41bfefd059f422e6738f8e1b675efd` | `c7d1eea4d0ba4faa40c9228dd359ed2e1ddbe5976e193346ce75428694316d91` |
| `SHA256SUMS` | `checks/host-test_qsim_harness.log` | 1 | `c489f25fdcf7fc8413fe14b7699fb27142f4bd03a5ef501f973e4f8278427942` | `1c5208cbfdd8a70962110265544e8550ba5a843d8afb077155dccd7bfb942a04` |
| `SHA256SUMS` | `checks/run-dispi-negative.log` | 1 | `e4948ccd55c84bb779940bec0bf1912532e1b3a1185d4e28a9ae889448b42101` | `b3e308be6196e2521acc363da4459b64d104be667ac97d491a22ce4eaff2d83e` |
| `SHA256SUMS` | `checks/run-dispi-positive.log` | 1 | `9dfaea9849cd6a7c090239b84337c274df7bd7675b74737637be36d186413c31` | `10f9e0a4b30e8e2aabcea31f2d91e8494cde622fa1629c3c3312e4c258c49989` |
| `SHA256SUMS` | `checks/run-display-probe.log` | 1 | `49f5b9270dd1604a038d709625863d1912d496967872ab4154330c5f66758eff` | `619bf7d34277888a029bf763f68b2f3a1178f6c5f396cf2df50f702aea27800d` |
| `SHA256SUMS` | `checks/run-graphics-g0.log` | 1 | `6599075331563083fa9f1aad79c7044afcbd3cebccbd96d8f374af172f691e25` | `54bc77c3cf9ccd6f6b52ca2857bffd55d2e878486ed0da495cbdf380ddb1c135` |
| `SHA256SUMS` | `checks/smoke.log` | 1 | `2cb283555b49bb1ad57f001a0d56ef048f9fef8999ed628aa07a23b5fb676665` | `cf5bcc562f04fc7fd33832596046b8eade0727a1f6b1e0844cae5569c92bd03c` |
| `SHA256SUMS` | `negative/result.json` | 1 | `bddde929b0a51d3c842d135e4621a694c557310336d0e7052aee3b662543a999` | `d98f2095d9b4e235b1fbf2e86375984966d9f42667c8531c0858e5f013bf3414` |
| `SHA256SUMS` | `positive/qmp-trace.json` | 1 | `aea5da32eacb7a361d2533bafa7beedb9f82bc8055df1b76e06dbc5775693b16` | `8cd3926d001b117abbd7cddf53ff82c53db59e972c960d8d81fa380e5c1b9779` |
| `SHA256SUMS` | `positive/result.json` | 1 | `28c8fb9c9ec435797761b71eccd46a14a0fd568c5722fdb4d047c3fad7de7e6c` | `317551e59bfa1050289c938d74e22cdcd291b31945367fc0993ce48b088ca162` |
| `positive/result.json` | `positive/qmp-trace.json` | 1 | `aea5da32eacb7a361d2533bafa7beedb9f82bc8055df1b76e06dbc5775693b16` | `8cd3926d001b117abbd7cddf53ff82c53db59e972c960d8d81fa380e5c1b9779` |

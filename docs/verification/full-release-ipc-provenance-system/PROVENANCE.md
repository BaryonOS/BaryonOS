# PROVENANCE — sanitised copy of `full-release-ipc-provenance-system`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and B's protected-path review on the pull request
that introduced this file. The original bytes remain in the repository history at `07443c79371eb2d5b028a43840e84167c8e88114`.

## Classification

- Hash-bound inside the group: `SHA256SUMS` records the SHA-256 of files here.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain.
- References outside the group (search of `main` for the full original SHA-256 and git blob id of every
  changed file). None is changed here; each keeps citing the original, which stays verifiable at the
  commit above through the table below:
  - `docs/verification/B02-IPC-ZEROIZATION.md`, lines 39–44 (dated historical record of 30 October 2026, kept unchanged by B's ruling), cites the original SHA-256 of this group's `SHA256SUMS` as a record of what the capture held. Verification route: at the base commit, `git show 07443c79371eb2d5b028a43840e84167c8e88114:docs/verification/full-release-ipc-provenance-system/SHA256SUMS | sha256sum` equals both that cited value and `original_sha256` of `SHA256SUMS` in the table below (also recorded in `provenance.json`).
- Identical-byte copies elsewhere (the 104-byte QEMU `stderr.txt` hashed in several shared summaries) are unchanged here and are independent copies, not binders.
- Regeneration was not used: every run is bound to its October 2026 source fingerprint (`source_sha256`), so a rerun on a later tree would be new evidence, not a replacement, and no criterion depends on a rerun verdict.

## What changed

- Local account paths: the Linux home directory and the Windows profile directory of the account
  became `<home>`; the GitHub user name inside a local directory name became `<user>`.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a
  changed file was replaced by its final hash, repeated until stable; a self-check before any write
  fails the run unless every binder entry holds the final hash and no earlier hash remains. No other
  byte changed.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once
on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere
in the repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`: the tool reviewed on #699 and kept on `main` at `docs/verification/gui-idle-20261102/sanitise_paths.py` (landing commit `9439971750f082bde212e44d686974b0db8d2f36`). It works on its own directory, so a byte-identical copy was placed in each group root for its single run and removed afterwards; no copy is kept in this group.
It refuses to run when `provenance.json` exists. `provenance.json` is the machine-readable form of this record.

## Files (4)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `194e27b29f7291d567da282467b995eda977ff83dbedf2fb8166f84a6b98e44c` | `73c5cf8763ed8d9974a29acee57a0b624e529875bad57b708d7d3bbda59e9ada` |
| `1-recover/result.json` | paths | `09106500a6f60b031f8b871c665fd73f06283839acfbabc83e7464208a7315d8` | `4a00698739649fd5090d17866ea9e09235cfc1b197a5f93efeda7b2997e5a0f7` |
| `SHA256SUMS` | re-hashed binder | `721406934ccdbba6e64da3555863937e001489138e5515e421dd3d80de75e933` | `3e045564fe051d4b89f39046152fbde7e0ad18196832211550d4ade14ec4a866` |
| `system-gate.json` | paths | `4b6893b7b612dc8d0be650f94c3d8bb7b205c355347a02f497cc67792fce48f0` | `3e7f665ef58222550edbca94a615c35dff4574236219f5b04edc75421135bb87` |

## Binder entries re-hashed (3)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `0-normal/result.json` | file | 1 | `194e27b29f7291d567da282467b995eda977ff83dbedf2fb8166f84a6b98e44c` | `73c5cf8763ed8d9974a29acee57a0b624e529875bad57b708d7d3bbda59e9ada` |
| `SHA256SUMS` | `1-recover/result.json` | file | 1 | `09106500a6f60b031f8b871c665fd73f06283839acfbabc83e7464208a7315d8` | `4a00698739649fd5090d17866ea9e09235cfc1b197a5f93efeda7b2997e5a0f7` |
| `SHA256SUMS` | `system-gate.json` | file | 1 | `4b6893b7b612dc8d0be650f94c3d8bb7b205c355347a02f497cc67792fce48f0` | `3e7f665ef58222550edbca94a615c35dff4574236219f5b04edc75421135bb87` |

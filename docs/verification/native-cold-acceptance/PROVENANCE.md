# PROVENANCE — sanitised copy of `native-cold-acceptance`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised in place
under the project-owner decision on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293), B's ruling
(issuecomment-7342698131), refinement (issuecomment-7342769609) and in-place amendment
(issuecomment-7342935040), with B's review and the PR guard's chain check on the pull request
that introduced this file. Base commit: `770e91122bb2fa47ce4438ec4153a978ee09d9cf`.

## Classification

- Hash-bound inside the group only (amendment conditions a and b): `reports.json` records the SHA-256 of `cold/`, `parent/` and `reference/summary.json`; `review-7d66/reports.json` does the same for `review-7d66/`.
- Not signed. No accepted criterion cites this group (`docs/progress.json` and the acceptance
  records do not name it), so condition c holds.
- Regeneration is not possible: the runs were made in local environments that the isolation
  decision excludes from new evidence runs.
- `README.md` is unchanged. Its one remaining occurrence of the account name is a branch name, which the PR guard's assignment (#667 issuecomment-7347632249) classes separately from home paths; it is not part of this change.

## Files

6 files with local account paths: `cold/summary.json`, `parent/summary.json`, `reference/summary.json`, `review-7d66/cold/summary.json`, `review-7d66/parent/summary.json`, `review-7d66/reference/summary.json`.
Re-hashed binders: `reports.json`, `review-7d66/reports.json` (6 entries).

## What changed

- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user
  name inside local directory names became `<user>`. No Windows profile path occurs here.
- Kept byte-identical: GitHub URLs, CI-runner and generic paths, QEMU machine types, and every
  other byte. Token-level check: every removed token is a local path or an original hash, every
  added token a placeholder or a sanitised hash; no line count changed.
- Dependent SHA-256 values: every value in this group equal to the original hash of a changed file
  was replaced by its sanitised hash, repeated until stable. No file outside this group records the
  original SHA-256 or git blob id of any changed file (full-value search of `main` at the base
  commit), so no outside record changes.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py <group-dir> 770e91122bb2fa47ce4438ec4153a978ee09d9cf`
(the redaction function R of #711, unchanged; its output is byte-identical to the first in-place
case, `gui-idle-20261102/sanitise_paths.py`). The two values are supplied privately and appear
nowhere in the repository. `provenance.json` is the machine-readable record: original and
sanitised SHA-256 of every changed file and old → new for every binder entry. The chain check
re-runs R on the original blobs at the base commit and compares SHA-256.

The original bytes stay in the repository history at the base commit, which is not rewritten
(owner condition 10).

## Verification

- `tamper_replay.py` needs the original build directory (`--build-dir`), which is not available; it was not run.
- Residual scan of this group for the account name, the GitHub user name in local paths and the
  host name: no match in any changed file.

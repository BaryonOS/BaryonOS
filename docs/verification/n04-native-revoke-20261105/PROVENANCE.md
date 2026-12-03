# PROVENANCE — sanitised copy of `docs/verification/n04-native-revoke-20261105`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised in place under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
ADR-SANITISATION-PROCEDURE-20261202, B's pre-review GO with conditions
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671), B's route decision for this group (option (a):
in-place sanitisation with the live LP matrix digest updated in the same pull request, scoped B grant) and the guard's
sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain in the repository history at `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## Classification

- Hash-bound inside the group. The binder is `SHA256SUMS` (2 changed entries); it does not list itself.
- Not signed. `docs/progress.json` cites `README.md` of this group (unchanged) for an N04 item with status `open` (implementation `partial`); no accepted criterion cites the group.
- References outside the group: a search of `main` at the base commit for the full SHA-256 and the git blob id of every changed file found
  the original SHA-256 of `revoke-report.json` in `docs/verification/b06-lp-matrix-20261123/matrix.json` (row LP-10, `evidence.sha256`) and in
  `docs/verification/b06-lp-matrix-20261123/README.md` (LP-10 evidence line). `tools/lp_matrix.py` validates that digest, so the matrix is a
  live manifest and lesson 4 does not apply. Under B's scoped grant both values were updated in the same pull request; no other matrix
  field changed, and `tools/lp_matrix.py` and `tools/tests/test_lp_matrix.py` are unchanged.
- Regeneration was not used. The run is a recorded native revoke run of 5 November 2026; a rerun would be new evidence, not a replacement.
- Files without a home path are unchanged, including `README.md`.

## LP matrix digest (outside the group)

| File | Field | Old SHA-256 | New SHA-256 | Reason |
|---|---|---|---|---|
| `docs/verification/b06-lp-matrix-20261123/matrix.json` | LP-10 `evidence.sha256` | `5ee8097baf6932245c8eee9e66fd1e3e0069c0d77f05aab1c00fed11f6249652` | `504c153281a5e1658279c8bf7e1d02209e0f6d1b75e9744f554616014693e98e` | R sanitisation of `revoke-report.json` (issuecomment-7342729293) |
| `docs/verification/b06-lp-matrix-20261123/README.md` | LP-10 evidence line | `5ee8097baf6932245c8eee9e66fd1e3e0069c0d77f05aab1c00fed11f6249652` | `504c153281a5e1658279c8bf7e1d02209e0f6d1b75e9744f554616014693e98e` | same |

Verification route: `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/n04-native-revoke-20261105/revoke-report.json | sha256sum` gives the old value; the sanitised file gives the new value; `python3 -B tools/lp_matrix.py --check` passes on this head.

## What changed

- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user name inside
  a local directory name becomes `<user>` where a further path segment follows it (the rule R applies;
  this group has no such occurrence, so it has 0 `<user>` replacements).
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file
  was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless
  every binder entry holds the final hash and no earlier hash remains. No other byte changed.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the
unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`
(`docs/verification/gui-idle-20261102/sanitise_paths.py` on `main`, reviewed on #699). A byte-identical copy was
placed in this group root for its single run and removed afterwards. `provenance.json` is the machine-readable
form of this record, including every binder entry with its old and new value.

## Files (3)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `b6d7a5aaeb3e5382a01c00723c65f8a2b3c116e8744ee4305baf2a9d84865b37` | `f9979b0737a7b6a62463bff48314655e6d521a0361a228979f8358d40c730cd7` |
| `revoke-report.json` | paths | `5ee8097baf6932245c8eee9e66fd1e3e0069c0d77f05aab1c00fed11f6249652` | `504c153281a5e1658279c8bf7e1d02209e0f6d1b75e9744f554616014693e98e` |
| `svc-test.txt` | paths | `a56f1a97395c58457a8939da51f6361ebce97056a68d4df1fd62b5882d94a96b` | `d20df4977b8a555635a47e8c9e27f2c5dda2b2ddf90c37b7a5e8fbe8e14a98e4` |

# PROVENANCE — sanitised copy of `docs/verification/full-release-native-wait-b02`

**Sanitised copy, not the original.** On 3 December 2026 this evidence group was sanitised in place under
the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and the
in-place exception of ADR-SANITISATION-PROCEDURE-20261202, following K's batch 2a plan
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7354051356), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7375355275)
and the guard's sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain
in the repository history at base commit `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`; the group is byte-identical on `main`
from that commit through `05c282d3baf6cc6c59963bfcfa1f668ba5283e79`, the commit this branch was cut from.

## Classification

- Hash-bound. The one binder is `SHA256SUMS` (3 changed entries; check it in this directory with `sha256sum -c SHA256SUMS`). No other file in the group records the SHA-256 of a changed file.
- Reference outside the group: `docs/verification/native-test-version/b02-integration-evidence.json` (added on
  30 October 2026 with #66) records the original SHA-256 of `system-gate.json`. It is a dated historical
  record under lesson 4 of the ADR and stays unchanged. Verification route:
  `git show 14b7a2f1:docs/verification/full-release-native-wait-b02/system-gate.json | sha256sum` equals
  `179c55a82fd0410edc1494a9b54222c092a711c1a6c75a5c0972523f82f8c69b`, the value recorded there.
  A search of `main` for the full SHA-256 and the git blob ID of every changed file found nothing else.
- No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- Not signed. Regeneration was not used: the group is bound to its historical sources and run environment, so a rerun on current `main` would be new evidence, not a replacement.

## What changed

- Local account paths: the Linux home directory of the account became `<home>` (13); the GitHub user name inside a local directory segment became `<user>` where a further path segment follows it (13).
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless every binder entry holds the final hash and no earlier hash remains. No other byte changed.

## Tool

Tool R is `docs/verification/gui-idle-20261102/sanitise_paths.py` on `main` (git blob `1ea611420602895d76519dddaba3f90485a579c8`, reviewed on #699). It works recursively on its own
directory, so a byte-identical copy was written from that blob with `git show`, checked with
`git hash-object`, run once in this group root and removed before staging; this group holds no copy of it.
It refuses to run when `provenance.json` exists, so a rerun cannot replace this record.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I -B sanitise_paths.py <base-commit>`, run once on
the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. `provenance.json` is the machine-readable form of this record, including every binder entry with
its old and new value.

## Files (4)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `3aac25969be37c1d167c8df8931e17eadf1c48dccd5cdb58b2459c13e4adcde7` | `b90d4df896fd904c6cb94472920b9932b6fddcbb6182064835239fe68a9ab635` |
| `1-recover/result.json` | paths | `79be6b09e09b27447cd5fe98a1e58d6875efdab2bd49fc0b5d69c5a8dd1397b1` | `2102881ba0f1859cd9414b4b425a2645c1b57b892f948a46a289ccb44a7bff11` |
| `SHA256SUMS` | re-hashed binder | `bbd5a793c24a79057bf7012b3726db9b4f77689e22114e90dcd04d2abba1ea72` | `284d7309f75eae3455bae43448fc9d57a35368d47eeac5c6b31dfbafdd8ff11d` |
| `system-gate.json` | paths | `179c55a82fd0410edc1494a9b54222c092a711c1a6c75a5c0972523f82f8c69b` | `a9c15b9df09cc9a6b49fa83a121b0891381aa1f8337b84441466d2490546e1a7` |

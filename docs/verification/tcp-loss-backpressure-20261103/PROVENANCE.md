# PROVENANCE — sanitised copy of `docs/verification/tcp-loss-backpressure-20261103`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised in place under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
ADR-SANITISATION-PROCEDURE-20261202 (in-place exception and lesson 4), B's pre-review GO with conditions
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and the guard's sanitisation assignment
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain in the repository history at `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## Classification

- No binder inside the group: no `SHA256SUMS`, manifest or other file in the group records the SHA-256 of the changed file.
- Not signed. No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- References outside the group: a search of `main` at the base commit for the full SHA-256 and the git blob id of every changed file found no SHA-256; the original git blob id of `README.md`, `a2d34a3c399a8c2846310286d5f7a7c30d751321`, occurs in:
  - `docs/verification/issue274-archive-entrypoints-20261118/coverage.json`
  - `docs/verification/issue274-combined-language-20261118/collector.json`
  - `docs/verification/issue274-combined-language-20261118/coverage.json`
  - `docs/verification/issue274-hardened-integrity-20261118/output/coverage.json`
  - `docs/verification/issue274-language-coverage-20261118/coverage.json`
  These are dated historical records: commit-bound language-coverage inventories of 18 November 2026 (each pinned to its own commit: `issue274-language-coverage` `coverage.json` source parent `68757cd2a2f313972609f9573f6cc10d45541b85`; `issue274-archive-entrypoints` `coverage.json` source parent `221d0322fe4a53070eec72982d8382f4ee1cf47f`; `issue274-combined-language` `coverage.json` source parent and `collector.json` `source_head` `2073e4affd8a46a4bd0a1b95bcb06f7c2b0062c2`; `issue274-hardened-integrity` `output/coverage.json` `source_commit` `c99c872d2a93372f1a514495153deaba7517bbd7`). No workflow, gate, test or criterion reads them as a live manifest. Under lesson 4 of ADR-SANITISATION-PROCEDURE-20261202 they keep their original hashes and do not block in-place sanitisation. Verification route: `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/tcp-loss-backpressure-20261103/README.md` reproduces the blob id cited in each record, and `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/tcp-loss-backpressure-20261103/README.md | sha256sum` reproduces the `original_sha256` in `provenance.json`.
- Regeneration was not used. The file is a dated record of an earlier run; a rerun would be new evidence, not a replacement.
- Files without a home path are unchanged.

## What changed

- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user name inside
  a local directory name became `<user>` where a further path segment follows it.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file
  was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless
  every binder entry holds the final hash and no earlier hash remains. No other byte changed.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the
unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`
(`docs/verification/gui-idle-20261102/sanitise_paths.py` on `main`, reviewed on #699). It works on its own
directory, so a byte-identical copy was placed in this group root for its single run and removed afterwards.
It refuses to run when `provenance.json` exists. `provenance.json` is the machine-readable form of this
record, including every binder entry with its old and new value.

## Files (1)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `README.md` | paths | `ca543e1623c274bb020b52de7a3272b42e98a762c6fdcd0265039c914d1119a3` | `5e5c3821c8ff91cda78dac3ac6a1f335b03a96ced0aaa0a8e5d401586584deca` |

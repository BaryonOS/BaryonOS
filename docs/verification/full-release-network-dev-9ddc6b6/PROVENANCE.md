# PROVENANCE — sanitised copy of `docs/verification/full-release-network-dev-9ddc6b6`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised in place under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
ADR-SANITISATION-PROCEDURE-20261202 (in-place exception and lesson 4), B's pre-review GO with conditions
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and the guard's sanitisation assignment
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain in the repository history at `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## Classification

- Hash-bound inside the group. The binder is `SHA256SUMS` (5 changed entries); it does not list itself. `final-manifest.json` records no SHA-256 of a changed file and is unchanged.
- Not signed. No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- References outside the group: a search of `main` at the base commit for the full SHA-256 and the git blob id of every changed file and binder found none.
- Regeneration was not used. The runs are bound to the recorded source `9ddc6b6df82fc555ea6d28247a971ea1b09a8b99` of October 2026; a rerun would be new evidence, not a replacement.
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

## Files (6)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `e2b8f73f518c872945f0172d3bb534aedfd5451e9715085c130b5698c8f30d78` | `8491dc5d2dfdf4cae940b613ada0cdeb7dc3196931dc47e4fdd955746c3cb0f1` |
| `1-recover/result.json` | paths | `2299eb6403750098f0a77ab2d26d3e878ff2e8abbba57501e6b32f15501fee38` | `b5ae53a197c8479caf4e3246b31f16ac912fdba0bb03e755ec8b31794e04766e` |
| `SHA256SUMS` | re-hashed binder | `9f79f8c61a1cc594b2b9599b981591489862afba8839227c80fdcddfe05eca5c` | `20351d57e7bf397e7800b93b25654e97d7d59af185b0e112e0c2c5cb2c315029` |
| `host/1.stderr.txt` | paths | `4b478650f9b772ed6f45b3038fb7f41e95102b2841b50496216a19228d5eefa0` | `6ae386acf506a6bd7a906fd454b51da553eda9f29aa453e20ae0b44848405747` |
| `host/2.stderr.txt` | paths | `8df41ab5fba99cc158000e78027203f15a3b929c0149aafc17af87280eae3b7c` | `c4a91756c9840fe08bba1549aab9fa652377e5ddcd0f4c9871bae70e839153de` |
| `net-system-gate.json` | paths | `dbe486c5b5e19e3d0ea47318e93216f65699d57fae9dd8860707f7889bdc3d81` | `73a7d00e46db2db31abb4db90218b618df43ba9c4754149c33b2d5aa41f2258f` |

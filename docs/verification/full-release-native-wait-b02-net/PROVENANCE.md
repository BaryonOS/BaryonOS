# PROVENANCE — sanitised copy of `docs/verification/full-release-native-wait-b02-net`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised in place under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
ADR-SANITISATION-PROCEDURE-20261202 (in-place exception and lesson 4), B's pre-review GO with conditions
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and the guard's sanitisation assignment
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain in the repository history at `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## Classification

- Hash-bound inside the group. The binder is `SHA256SUMS` (4 changed entries); it does not list itself. `final-manifest.json` records no SHA-256 of a changed file and is unchanged.
- Not signed. No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- References outside the group: a search of `main` at the base commit for the full SHA-256 and the git blob id of every changed file found the original SHA-256 of `0-normal/result.json`, `1-recover/result.json`, `net-system-gate.json` in:
  - `docs/verification/native-test-version/b02-network-evidence.json`
  These are dated historical records: commit-bound observation of the four native network VMs (source `ec8275579fa07f70180452d325738304b2edb6ab`, October 2026). No workflow, gate, test or criterion reads them as a live manifest. Under lesson 4 of ADR-SANITISATION-PROCEDURE-20261202 they keep their original hashes and do not block in-place sanitisation. Verification route: `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/full-release-native-wait-b02-net/<file> | sha256sum` reproduces the value cited in each record; that value is the `original_sha256` of the file in `provenance.json`.
- Regeneration was not used. The runs are bound to the recorded source `ec8275579fa07f70180452d325738304b2edb6ab` of October 2026; a rerun would be new evidence, not a replacement.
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

## Files (5)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `adb41943b4a68d955fa80bcef84a3f9248637e5c6391ad3728876e9923e80f4b` | `3c7022c4d2bf139b31e413adb7c9a8e3cc331a8864c144bfc75006365fd9eee3` |
| `1-recover/result.json` | paths | `00b54d6f5ff94505a5522554c0ec9bdae040202273b94fe7d4873f81cd6adeb7` | `9c739c48c5512edddf76198dc45234c29a49b3f7dbc28f7e2cddda2776af99fb` |
| `SHA256SUMS` | re-hashed binder | `9539841d75f93ac3c6953e5fefbe56264fe963d26dc44435c2372166d5de662c` | `8a5ca7342010b006f057b9e866d720b6da4240b09ef3fe69d631ab2563b651cb` |
| `host/1.stderr.txt` | paths | `e00175d0c326f7083532f78dfc01cb40ec41f598d0355edb3de44d142a072bbb` | `db9b5a997a25360337a3273cf973af2990c33d2968823116a6e7bd2a60277003` |
| `net-system-gate.json` | paths | `fd04bb3c1d2069afcea971560a811e597dd35e04bfc6a61f1063cd50ae7d891d` | `f5fa8a2e9d84a488b0332dd3e17f509dc967fe9ed940a1e1f16a9c439c2d323c` |

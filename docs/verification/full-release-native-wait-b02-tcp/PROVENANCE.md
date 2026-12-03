# PROVENANCE — sanitised copy of `docs/verification/full-release-native-wait-b02-tcp`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised in place under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
ADR-SANITISATION-PROCEDURE-20261202 (in-place exception and lesson 4), B's pre-review GO with conditions
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and the guard's sanitisation assignment
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain in the repository history at `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## Classification

- Hash-bound inside the group. The binder is `SHA256SUMS` (6 changed entries); it does not list itself. `final-manifest.json` records no SHA-256 of a changed file and is unchanged.
- Not signed. No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- References outside the group: a search of `main` at the base commit for the full SHA-256 and the git blob id of every changed file found the original SHA-256 of `0-normal/result.json`, `1-recover/result.json`, `tcp-system-gate.json` in:
  - `docs/verification/native-test-version/b02-network-evidence.json`
  These are dated historical records: commit-bound observation of the four native network VMs (source `ec8275579fa07f70180452d325738304b2edb6ab`, October 2026). No workflow, gate, test or criterion reads them as a live manifest. Under lesson 4 of ADR-SANITISATION-PROCEDURE-20261202 they keep their original hashes and do not block in-place sanitisation. Verification route: `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/full-release-native-wait-b02-tcp/<file> | sha256sum` reproduces the value cited in each record; that value is the `original_sha256` of the file in `provenance.json`.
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

## Files (7)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `03581610bd43e4977fbad2011d757f31c30adbaa266329b77e6aac89176a3969` | `3056d81907d2ce265d0d7e8a53113bdae86b4d7d8811cd504b5f1b8a920460a9` |
| `1-recover/result.json` | paths | `5a8894404c6a63a2e162b44e0f0a3dc013c2a6329ba10285a833620b6561b00d` | `c9e72efaf5cfb18f9559e6b8df507e4b3a83d91825bf96e08a41e08c29a4e0f6` |
| `SHA256SUMS` | re-hashed binder | `73f8e0aa4024bc845f57e51410fbcbe06d9f065680988f90adccd6f3734ce28e` | `dfacf5ac2debcb44e643ced4262f3e1dc7c96574c80fc6ecf1f0df3468f6cab5` |
| `host/2.stderr.txt` | paths | `5703a1f2f2b5ece7a4521f077f186686698b91b1a97f4ef4a310c1959284ce11` | `7131f0fc9b3ce60285bdeec164a1509c7cec520ca4073445c89a04701de7fc9b` |
| `host/3.stderr.txt` | paths | `9c1ec4acf3fe0c2134ae6bb8fbd1f997c128d1850741413e37b0708667d89a32` | `6200946311c20ec026f9209446bde4900131fb04d6ce63363b0cb822f52e8e96` |
| `host/4.stderr.txt` | paths | `2da29f6675cd1fd94d0dec391eaec34d8be0b5dff882e631554fb6808e1695c3` | `3021e2fe2ad4afea9f675cf2bca5d3941990ca6e8ae3c3fef291ee96ba992718` |
| `tcp-system-gate.json` | paths | `4621d3cd3d454762ecf8ac25b5766b2edcccf2a633ba74b318c6d1067b19b428` | `d24d0eda5ad291417cabe4b57ba8bfaa93851f1f984064ebe7be58d3bbcd0b16` |

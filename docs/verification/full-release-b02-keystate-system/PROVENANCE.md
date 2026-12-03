# PROVENANCE — sanitised copy of `full-release-b02-keystate-system`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and B's ruling, refinement and
amendment on the same issue. The original bytes remain in the repository history at `e80f424413bbb70bef48c966209664a5d4f51a5d`.

## Classification

- Hash-bound inside the group only (B amendment of 2 December 2026, conditions a-e): every binder is
  inside the group and was recomputed to a fixpoint (`sha256sum -c` exit 0); no file outside the group
  records the original SHA-256 or git blob id of a changed file (full-hash search, case-insensitive);
  nothing is signed; no accepted criterion cites the group.
- Regeneration is not used: the runs were made on a local development machine that
  ADR-HW-PRIVACY-ISOLATION-20261202 excludes from new evidence runs, and no criterion depends on them.

## What changed

- Local account paths: the account's home directory became `<home>`; the GitHub user name inside a local
  directory name became `<user>`. No other byte, line or field changed (token-level check: every removed
  token is a local path or an original hash, every added token a placeholder or a sanitised hash; line
  counts unchanged).
- Dependent SHA-256 values: every value equal to the original hash of a changed file was replaced by its
  sanitised hash, repeated until stable.

Command (redaction function R, identical rules to `docs/verification/gui-idle-20261102/sanitise_paths.py`):
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/full-release-b02-keystate-system e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (4)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `217551eb24a611bc9a2b00f58ec04c65d0437be1c4fc97e9e605f253b0c2da73` | `a2ab22ab3eebbc7af90d0b2127f02e631ddc73371370d2c020035669e458398b` |
| `1-recover/result.json` | paths | `fe362d43841e05d7d0c3b27ae3336d3920a4cd9329bc828a99b1bd7616d9fa98` | `8a372b5b0d201f82d6df4e913464ddb62f2f0cad826b0542d21fb453185129d6` |
| `SHA256SUMS` | re-hashed binder | `3fd1b5bb3f521046020f491988366968171500852b4aab7541e2efa4b3d15e01` | `3644a200a439820cd6e8c388772f33dace2c56f7ee66718acd1b6cd386a578fe` |
| `system-gate.json` | paths | `a36ef7e9ae9d890de7df17d11f142af06b0843cae4ef280d6e7c88ff31b28f3e` | `36dd721e6debd6390b22dfd82bc835704a919467cddfba45e6a3d350351e44ac` |

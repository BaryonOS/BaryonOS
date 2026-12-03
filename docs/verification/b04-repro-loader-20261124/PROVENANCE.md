# PROVENANCE — sanitised copy of `b04-repro-loader-20261124`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and B's ruling, refinement and
amendment on the same issue. The original bytes remain in the repository history at `e80f424413bbb70bef48c966209664a5d4f51a5d`.

## Classification

- Unbound (B ruling C1): no `SHA256SUMS` or manifest lists these files, the SHA-256 and git blob id of
  every changed file appear nowhere else in the tree, nothing is signed, and no accepted criterion cites
  the group.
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
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/b04-repro-loader-20261124 e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (5)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `kernel-digest/result.json` | paths | `0f0ef9527b944e2c62ba8ae890c436ed9478839881c9c46c48acccdd39da1b0e` | `d22c4f73ad178119ca3a12ca39c0f19b0895e6840600c3e446ed60f58bbad91f` |
| `signed/result.json` | paths | `ea79bd2c299a485623a233b9a11bf1dea10b2d98ee9b94865f0e9c2880402972` | `908a6f8b34d84fcaf9cf6ac0d90587bb8542d176763237d434c5bcb75ff18eb1` |
| `tampered/result.json` | paths | `8ee57d488a71d85a7f3936743f81d3d2114e854b0c17ed6122793fa631873881` | `b2318c080fa34dc217a977604ce533836373e9f975838d8ea7c480718b37c8fc` |
| `unsigned/result.json` | paths | `6ad7c4f76cabec3b176c8472103963463e9d297562394205aec88611abe385ae` | `055d7e4c856f19d3994ae5c58e37cf262bfb2ddd094707b03c36fb25619200a5` |
| `wrong-key/result.json` | paths | `e3719857365f0c40ed9b6d711057742a50241e4045e3fbe7063d14c64b962848` | `fdd98462b66d1eaf9967015c52ef372728f3c8924239535777583375a89fe0da` |

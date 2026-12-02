# PROVENANCE — sanitised copy of `b01-lock-a6-20261126`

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
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/b01-lock-a6-20261126 e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (6)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `normal/result.json` | paths | `d33fbd915f90c08e3172a86d2ca895e19203f6446a51f8276676d9d7fef7c684` | `c506c8de63737d2dd50ecd6ff6d55cca302849fae10d66e2f8d98d1c364ad66c` |
| `power/result.json` | paths | `ba248ed476b42320a5eae7165076c800e124422b70282e86d19702ecd29a7ee2` | `1eb31321d66741c8f85517a11f1f8a3950c8c107accd52c5e2899bd9c1b29f64` |
| `power-lock/result.json` | paths | `beaefcb4bb7b22e3445eca234cd483aa1bdd4f60c046accc7edf4002d0bd54fd` | `ad44fd8be8799c3a97fa0f3a70ee572923d5a237026867842c562d2d0e63ca0c` |
| `power-lock-exit/result.json` | paths | `5bfe6453fb19f1646e4bd4f0a7b0af2c2e0cb96407dccc29e269a567b4a64022` | `d0f1e0f9834c536dfd1ff5fb4fec286a9bb9a32d2650158736319b74720f061e` |
| `power-lock-noscrub/result.json` | paths | `c7ea7f48a06c5c51a644fced2f34f9150b48fa9b4f895a9519504f42fe285244` | `aab86e1afe6d149eeea83c69b03ccf9d5830c131e4829df01035847bf8efdc0d` |
| `power-s3/result.json` | paths | `ae0f48554b6d2610b3c3dc3fa0813edf2e605818b1d8b323be85e53b5a4afd1a` | `6e484d32edeb6ff7369c0ae6aeaa3a753ca9f9f4a98ca0794a30521a0573d8b8` |

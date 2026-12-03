# PROVENANCE — sanitised copy of `full-release-b02-review-followup`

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
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/full-release-b02-review-followup e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (5)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `0ea64e49c6a8b86497af60e62251094672d2980ba873376d6b94e57e777f0be6` | `52a7b0fc6611747ef38a38d633fa694ec0418e91d4a84e403ca8087cd2ece153` |
| `1-recover/result.json` | paths | `45052a953124082b4cc58dda83a2dd24fc6665adfff504f41a8f0cc238f540c4` | `f5791f619c56bf9c2e05033413739301606cb55680d7647cb2045880220429c2` |
| `SHA256SUMS` | re-hashed binder | `03e63547fcd94ce816299d580c8ff19b888af4a003d4f29f1ab4b6a5f9287edb` | `46361e55597bb7af3222c8e6fec954a205c8f2607830dc8143d030451c604121` |
| `host/1.stderr.txt` | paths | `0a55b2ce5598460499f411464a1f796109af955f20e9d9ea36ccb5e08b3bbd54` | `6436479e02f7fc1b1fdd5f9ac044afccfff6aa6cf72620c75135c465e867275b` |
| `system-gate.json` | paths | `b2d8f451b1d3e8781d7dbccd004becf0a391877e95bf720797581ba5e2cc2b3f` | `3ae96f3a32957eca109240b265eda21e6ec957ce8f4f999d0d67ef94fb4369a1` |

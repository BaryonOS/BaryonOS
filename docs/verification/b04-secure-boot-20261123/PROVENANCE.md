# PROVENANCE — sanitised copy of `b04-secure-boot-20261123`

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
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/b04-secure-boot-20261123 e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (6)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `dbf66cfaf17d5612a11eeeb1086d514d2be5d9fbb3248f84355733e1ae9886e4` | `de6db5e18e281f8dca888f543bb5a39490c3ec9ebee88641e5cff4d3eb0d641a` |
| `kernel-digest/result.json` | paths | `4be8d7962cb5c083cd4da7244ce75fa1ea64c0c77f3b29218718352cc1675e22` | `1218ce6f96a65fc906806393c3d124e3684ec828e7325f08990ecd356678b786` |
| `signed/result.json` | paths | `91bfd97389c40155a5a7da51eeead7cbb548ba95039675907492af6c9bf4fd3a` | `703173ee19b5ebdf58f676876ae57777399d29d697df4562d674e80012a8629e` |
| `tampered/result.json` | paths | `dd173234d8f74e872427a1958e54f7d2c198c56e10ddb6b7854cb6e315b3e12b` | `86128d2f3df4073568c24665dc97e430a70cea882542bfa373627cd477a0ef42` |
| `unsigned/result.json` | paths | `a2e0832e07e0fd65449572e8e0176df9b7af82264f7a9187f9840f131691b383` | `066e330bdb4c43a7c155cdaf5f9d48f1297d859f281ffbd52fc5d1b9c948b087` |
| `wrong-key/result.json` | paths | `282b3f9897c9fd779248783e8907b0809d24fcb3d78ff7e2139e34519c08d1eb` | `ccce7ae94be0931dd10e58c9346d464914379b61f7d3a31acb309870098c7b90` |

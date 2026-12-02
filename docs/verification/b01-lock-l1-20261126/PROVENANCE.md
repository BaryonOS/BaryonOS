# PROVENANCE — sanitised copy of `b01-lock-l1-20261126`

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
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/b01-lock-l1-20261126 e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (6)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `normal/result.json` | paths | `4fc21803d2b364f3740986f75c7f2b545c403950635d040494895292e2d14cfb` | `5b9690747c1a6ad4dc184bf3041754d37f2a727bc7e55e8e0d2993bf042770d6` |
| `power/result.json` | paths | `be023b53ce475557a7485fd5cb284279c7f4b1d91343a6d9079ae079209e473d` | `a2ac0568e64c0162ee9843487846cf7663c290ebe20196bc253ff8be00eb301c` |
| `power-lock/result.json` | paths | `22eddee1fe31d4e43486791a43a60a5eb16bf58bc809f9435abbba84c2d0752f` | `3775c195c2a5f6c2bb459b8f537088a2445890826a4a984602abc745b8a8712a` |
| `power-lock-exit/result.json` | paths | `e1bb2d9a7cb828e627ef66627861a3c5cc187f0770bbebdc3a88c36980114015` | `9de94f8b91f08743e9ce7945eafb873cc1bd67228dc7438f858f9ed57af0c455` |
| `power-lock-noscrub/result.json` | paths | `1f422658c233163c641559874ca4d8da8fc09b2d79e9b8961c69ad02c388d67f` | `a724e9bbaffdd6c31584a36012bb7dabe518264d04ccf714023a1ba72299d2f2` |
| `power-s3/result.json` | paths | `cd8c9ec4f8938147258f8771d12868cff7405a8463b67140a310058e6b17059a` | `68924b323cc4344bff8d086fd27d9c1673cff92d03349327b08ab85bfb4fb863` |

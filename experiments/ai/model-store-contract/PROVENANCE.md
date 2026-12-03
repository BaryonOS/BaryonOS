# Provenance: README.md sanitisation (2026-12-02)

`README.md` in this directory is a sanitised copy and not the original text. It
was changed on 2026-12-02T12:55Z by Specialist L under the owner's sanitisation
decision (#667 issuecomment-7342729293, conditions 1–10) and
ADR-HW-PRIVACY-ISOLATION-20261202 part B. Specialist B classified the file and
gave GO on this route beforehand.

## Change

- Line 86 only. A personal account name used as a branch-name prefix was
  replaced by the non-identifying placeholder `<user>/`. The identifying value
  was removed and only the placeholder was inserted in its place; no other
  byte changed.
- Category: bound only by dated, commit-bound records (B classification,
  2026-12-02). L01 is open, so no accepted criterion depends on these bytes.
  `docs/progress.json` names only the path, which stays valid, so the progress
  register needs no bookkeeping.

| | Commit | Git blob | SHA-256 |
|---|---|---|---|
| Original | `54d6f32a74547b7e95acb7aebf941bf602ceea25` | `5d06ad4939804837a5e9a0327f80650c923ecc1f` | `281a1c34eb0522579a6e4fbc557db94e86920c0abed04b8a422b3ea718110b47` |
| Sanitised | this commit | `500eb37b57e9c016c861e48baaa9e702aa71ebdd` | `b06e438537585c0c0eb5c97445a9923ebe8fb0eeb4bc49e122f2b67c0b9d6f81` |

## Commit-bound records left unchanged

These dated issue274 inventories record the original SHA-256 (all five) and the
original blob ID (two of them). They describe history at their own commit, so
they were not recomputed:

- `docs/verification/issue274-archive-entrypoints-20261118/coverage.json`
- `docs/verification/issue274-combined-language-20261118/collector.json`
- `docs/verification/issue274-combined-language-20261118/coverage.json`
- `docs/verification/issue274-hardened-integrity-20261118/output/coverage.json`
- `docs/verification/issue274-language-coverage-20261118/coverage.json`

Verification route for each recorded value: `git rev-parse 54d6f32a74547b7e95acb7aebf941bf602ceea25:experiments/ai/model-store-contract/README.md`
(expect the original blob above), or
`git show 54d6f32a74547b7e95acb7aebf941bf602ceea25:experiments/ai/model-store-contract/README.md | sha256sum`
(expect the original SHA-256 above).

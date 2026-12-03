# PROVENANCE — sanitised copy in `phase0-research-summaries-english-20261117`

**Sanitised copy, not the original.** On 2 December 2026 `verification.json` in this
group was sanitised in place under the project-owner decision on protected files
and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and ADR-SANITISATION-PROCEDURE-20261202
(in-place exception). This record covers that file only. The original bytes
remain in the repository history at base commit `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## What changed

- Removal-only: the Linux home root of the local account became `<home>/`
  (2 replacement(s)). No other byte changed; line count is unchanged and the JSON stays valid.
- Tool: `docs/verification/phase0-20261117/sanitise_phase0_paths.py` (function `sanitise`, R), run once with the account
  supplied privately through `SANITISE_ACCOUNT`; the value appears nowhere in the
  repository. `provenance.json` is the machine-readable form of this record.

| | SHA-256 | git blob |
|---|---|---|
| Original | `5c280b255ceea91015f2cc3c16851240790fd2217077c994bd0b555fbe5aec28` | `2eb7b4034b15b9f31dec98ca9ec7914cabeb4f07` |
| Sanitised | `ab66dfe0d347d5072fa7e7a5d8bf65cc3681a131e71f67833857c6daf6b2d098` | `3497ef83c4a724148e6cbb717c53de3b416f106f` |

## Classification

- **Binders inside the group:** none.
- **Records outside the group** that cite the original sha256
  (search of the tree for the full SHA-256 and git blob ID): dated historical
  records under lesson 4 of the ADR. They keep the original value and are not
  re-hashed. No live manifest outside the group records an old value.

| Record | Value | Pinned commit |
|---|---|---|
| `docs/verification/phase0-english-integration-20261117/manifest.json` | sha256 | `976b3a40100860618e3c1a0e4b821fd052866e2e` |
| `docs/verification/phase0-pr346-main-20261117/integration.json` | sha256 | `976b3a40100860618e3c1a0e4b821fd052866e2e` |
| `docs/verification/phase0-pr346-cloud-20261118/integration.json` | sha256 | `976b3a40100860618e3c1a0e4b821fd052866e2e` |

  Verify the original at the base commit:
  `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-research-summaries-english-20261117/verification.json | sha256sum`
  (or `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-research-summaries-english-20261117/verification.json` for the blob). The
  record's own pin gives the same bytes where that commit is available:
  `git show <pinned-commit>:docs/verification/phase0-research-summaries-english-20261117/verification.json | sha256sum`.
- **Criteria:** no criterion in `docs/progress.json` cites this group or the
  records above. **Not signed.**

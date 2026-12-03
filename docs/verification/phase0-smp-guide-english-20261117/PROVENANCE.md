# PROVENANCE — sanitised copy in `phase0-smp-guide-english-20261117`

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
| Original | `686647a9f9b09ba76b945daef61cb15266177973a2be7b99ac3b86bd98e4d1ba` | `fd901e693736cf4fac2b1184b219f47b100cad61` |
| Sanitised | `61b962ebcb9d952b091ec17049a9bbe344183821ce79d0935b55d34ffcd2863e` | `06220bf267b85024d5b58c8c0fe733c1a9920dd4` |

## Classification

- **Binders inside the group:** none.
- **Records outside the group** that cite the original sha256
  (search of the tree for the full SHA-256 and git blob ID): dated historical
  records under lesson 4 of the ADR. They keep the original value and are not
  re-hashed. No live manifest outside the group records an old value.

| Record | Value | Pinned commit |
|---|---|---|
| `docs/verification/phase0-english-integration-20261117/manifest.json` | sha256 | `1ecabe0cfdd2e4ba22021b2ece83ca9fc20751ec` |
| `docs/verification/phase0-pr346-main-20261117/integration.json` | sha256 | `1ecabe0cfdd2e4ba22021b2ece83ca9fc20751ec` |
| `docs/verification/phase0-pr346-cloud-20261118/integration.json` | sha256 | `1ecabe0cfdd2e4ba22021b2ece83ca9fc20751ec` |

  Verify the original at the base commit:
  `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-smp-guide-english-20261117/verification.json | sha256sum`
  (or `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-smp-guide-english-20261117/verification.json` for the blob). The
  record's own pin gives the same bytes where that commit is available:
  `git show <pinned-commit>:docs/verification/phase0-smp-guide-english-20261117/verification.json | sha256sum`.
- **Criteria:** no criterion in `docs/progress.json` cites this group or the
  records above. **Not signed.**

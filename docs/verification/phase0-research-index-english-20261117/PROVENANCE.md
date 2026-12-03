# PROVENANCE — sanitised copy in `phase0-research-index-english-20261117`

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
| Original | `17ff1274d22a13f41edf825e30dee0c3077d893879b7eefb4974100f183e7fcd` | `b8101150f278e09b79b0cccffe748f318da19f7d` |
| Sanitised | `b7d58972aed3045bafb99113560339181a2efc0801a7eacdcce9374116025ea4` | `ca8806ec166dbcf1be39747d83fe40f1c7e6facb` |

## Classification

- **Binders inside the group:** none.
- **Records outside the group** that cite the original sha256
  (search of the tree for the full SHA-256 and git blob ID): dated historical
  records under lesson 4 of the ADR. They keep the original value and are not
  re-hashed. No live manifest outside the group records an old value.

| Record | Value | Pinned commit |
|---|---|---|
| `docs/verification/phase0-english-integration-20261117/manifest.json` | sha256 | `1da2b23dafe8732bf064dd8b490c0763cfe6193a` |
| `docs/verification/phase0-pr346-main-20261117/integration.json` | sha256 | `1da2b23dafe8732bf064dd8b490c0763cfe6193a` |
| `docs/verification/phase0-pr346-cloud-20261118/integration.json` | sha256 | `1da2b23dafe8732bf064dd8b490c0763cfe6193a` |

  Verify the original at the base commit:
  `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-research-index-english-20261117/verification.json | sha256sum`
  (or `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-research-index-english-20261117/verification.json` for the blob). The
  record's own pin gives the same bytes where that commit is available:
  `git show <pinned-commit>:docs/verification/phase0-research-index-english-20261117/verification.json | sha256sum`.
- **Criteria:** no criterion in `docs/progress.json` cites this group or the
  records above. **Not signed.**

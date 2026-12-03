# PROVENANCE — sanitised copy in `phase0-english-guides-20261117`

**Sanitised copy, not the original.** On 2 December 2026 `verification.json` in this
group was sanitised in place under the project-owner decision on protected files
and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and ADR-SANITISATION-PROCEDURE-20261202
(in-place exception). This record covers that file only. The original bytes
remain in the repository history at base commit `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## What changed

- Removal-only: the Linux home root of the local account became `<home>/`
  (3 replacement(s)). No other byte changed; line count is unchanged and the JSON stays valid.
- Tool: `docs/verification/phase0-20261117/sanitise_phase0_paths.py` (function `sanitise`, R), run once with the account
  supplied privately through `SANITISE_ACCOUNT`; the value appears nowhere in the
  repository. `provenance.json` is the machine-readable form of this record.

| | SHA-256 | git blob |
|---|---|---|
| Original | `8e157eaf050ef2ccbd8edece6ba916ce4026dbb0ca33c73b92bd6f2ce5dda36b` | `543e24d4e9428e61d3432e414957be7837b8960c` |
| Sanitised | `e10a7c0cb90b8051927de9fa4cfc5e52ea6d1bc78a90a77480d62a9027d5de52` | `2e2db092197944e2378edcd168b9333a66753603` |

## Classification

- **Binders inside the group:** none.
- **Records outside the group** that cite the original sha256
  (search of the tree for the full SHA-256 and git blob ID): dated historical
  records under lesson 4 of the ADR. They keep the original value and are not
  re-hashed. No live manifest outside the group records an old value.

| Record | Value | Pinned commit |
|---|---|---|
| `docs/verification/phase0-english-integration-20261117/manifest.json` | sha256 | `bc2db3975a773af95acd113e2f59af4cc95300e1` |
| `docs/verification/phase0-pr346-main-20261117/integration.json` | sha256 | `bc2db3975a773af95acd113e2f59af4cc95300e1` |
| `docs/verification/phase0-pr346-cloud-20261118/integration.json` | sha256 | `bc2db3975a773af95acd113e2f59af4cc95300e1` |

  Verify the original at the base commit:
  `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-english-guides-20261117/verification.json | sha256sum`
  (or `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-english-guides-20261117/verification.json` for the blob). The
  record's own pin gives the same bytes where that commit is available:
  `git show <pinned-commit>:docs/verification/phase0-english-guides-20261117/verification.json | sha256sum`.
- **Criteria:** no criterion in `docs/progress.json` cites this group or the
  records above. **Not signed.**

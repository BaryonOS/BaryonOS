# PROVENANCE — sanitised copy in `phase0-release-guide-english-20261117`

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
| Original | `bb167d4c45c7682bd5970a993a059267fe693cb398afd91678f683202f12d27e` | `aa9d2ece4bf4624fb26efaaa4eb45a3988566b60` |
| Sanitised | `8aa45187b4ac184fcf37ccd09bc16ec7c63cc6ff694e55eaae79b7e723dedbf1` | `0004665307e541f2f23c2d43c0d5e3a687d7ecb8` |

## Classification

- **Binders inside the group:** none.
- **Records outside the group** that cite the original sha256
  (search of the tree for the full SHA-256 and git blob ID): dated historical
  records under lesson 4 of the ADR. They keep the original value and are not
  re-hashed. No live manifest outside the group records an old value.

| Record | Value | Pinned commit |
|---|---|---|
| `docs/verification/phase0-english-integration-20261117/manifest.json` | sha256 | `f2e0318cc4ab900aeb7fcc5560dd9b0b764e14f0` |
| `docs/verification/phase0-pr346-main-20261117/integration.json` | sha256 | `f2e0318cc4ab900aeb7fcc5560dd9b0b764e14f0` |
| `docs/verification/phase0-pr346-cloud-20261118/integration.json` | sha256 | `f2e0318cc4ab900aeb7fcc5560dd9b0b764e14f0` |

  Verify the original at the base commit:
  `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-release-guide-english-20261117/verification.json | sha256sum`
  (or `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-release-guide-english-20261117/verification.json` for the blob). The
  record's own pin gives the same bytes where that commit is available:
  `git show <pinned-commit>:docs/verification/phase0-release-guide-english-20261117/verification.json | sha256sum`.
- **Criteria:** no criterion in `docs/progress.json` cites this group or the
  records above. **Not signed.**

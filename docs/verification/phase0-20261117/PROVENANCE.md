# PROVENANCE — sanitised copy in `phase0-20261117`

**Sanitised copy, not the original.** On 2 December 2026 `README.md` in this
group was sanitised in place under the project-owner decision on protected files
and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and ADR-SANITISATION-PROCEDURE-20261202
(in-place exception). This record covers that file only. The original bytes
remain in the repository history at base commit `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## What changed

- Removal-only: the Linux home root of the local account became `<home>/`
  (1 replacement(s)). No other byte changed; line count is unchanged.
- Tool: `docs/verification/phase0-20261117/sanitise_phase0_paths.py` (function `sanitise`, R), run once with the account
  supplied privately through `SANITISE_ACCOUNT`; the value appears nowhere in the
  repository. `provenance.json` is the machine-readable form of this record.

| | SHA-256 | git blob |
|---|---|---|
| Original | `de6af30bd5f5f1e12feb9259c664c088e9b6ace0b1c8b885fbf5aecded2771fb` | `44b527432340418a448853329617e5beb0caea3a` |
| Sanitised | `2bc083c2f6774eddb3d081c0f09ab7d587b732be8e90a6847b0751ae46b22355` | `d17bc5fa47488d7932cd432789433fd36675c699` |

## Classification

- **Binders inside the group:** none.
- **Records outside the group** that cite the original git_blob
  (search of the tree for the full SHA-256 and git blob ID): dated historical
  records under lesson 4 of the ADR. They keep the original value and are not
  re-hashed. No live manifest outside the group records an old value.

| Record | Value | Pinned commit |
|---|---|---|
| `docs/verification/issue274-archive-entrypoints-20261118/coverage.json` | git_blob | `221d0322fe4a53070eec72982d8382f4ee1cf47f` |
| `docs/verification/issue274-combined-language-20261118/collector.json` | git_blob | `2073e4affd8a46a4bd0a1b95bcb06f7c2b0062c2` |
| `docs/verification/issue274-combined-language-20261118/coverage.json` | git_blob | `2073e4affd8a46a4bd0a1b95bcb06f7c2b0062c2` |
| `docs/verification/issue274-hardened-integrity-20261118/output/coverage.json` | git_blob | `c99c872d2a93372f1a514495153deaba7517bbd7` |
| `docs/verification/issue274-language-coverage-20261118/coverage.json` | git_blob | `68757cd2a2f313972609f9573f6cc10d45541b85` |

  Verify the original at the base commit:
  `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-20261117/README.md | sha256sum`
  (or `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:docs/verification/phase0-20261117/README.md` for the blob). The
  record's own pin gives the same bytes where that commit is available:
  `git show <pinned-commit>:docs/verification/phase0-20261117/README.md | sha256sum`.
- **Criteria:** no criterion in `docs/progress.json` cites this group or the
  records above. **Not signed.**

# PROVENANCE — sanitised copy in the flat `stack130` group

**Sanitised copy, not the original.** On 2 December 2026 `stack130-validation.json`
and `stack130-integration.json` were sanitised in place under the project-owner
decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and
ADR-SANITISATION-PROCEDURE-20261202 (in-place exception). The live manifest
`stack130-SHA256SUMS` was re-hashed for those two entries. This record covers
these three files only. The original bytes remain in the repository history at
base commit `99ebae84468243fb20653b9bfa2f171aa8f6f5ac`.

## What changed

- Removal-only: the Linux home root of the local account became `<home>/`
  (9 replacement(s)). No other byte changed; line counts are unchanged and
  the JSON stays valid.
- Tool: `docs/verification/stack130-sanitise_paths.py` (function `sanitise`, R), run once with the account
  supplied privately through `SANITISE_ACCOUNT`; the value appears nowhere in the
  repository. `stack130-provenance.json` is the machine-readable form of this record.

| File | Replacements | Original SHA-256 / git blob | Sanitised SHA-256 / git blob |
|---|---|---|---|
| `stack130-validation.json` | 8 | `2f8effa634136ff6b0621852bd5c712db5ebc64efe4b555e1aaad75b36aef392`<br>`4289403282b4942e9a68ef405838d566f79350df` | `935963c5a331cc775647604426deb3b6c9ddf21f388235e934f612cd06765ae2`<br>`f19f748e9e832cae22b16843335108bfc4a367ae` |
| `stack130-integration.json` | 1 | `c5d450db8e5d17f4eb757374281e56aac0aa0953812db208cb06750164f53b23`<br>`d0d51c4923333f5c05ef903596f220ebc752e4d3` | `00a82bc530eb62880d1dfd7d97a0f15aef8e4476f0a1bf93945fb8edc1f217b7`<br>`d599f93c36448b271354ecc3ee273c3e0aa109c5` |

## Binder inside the group

`stack130-SHA256SUMS` lists five files with repository-root-relative paths. Only
the two lines above changed, recomputed with coreutils `sha256sum`; order and
format are unchanged. Nothing records the manifest's own hash, so the fixpoint
is reached in one pass. Verify from the repository root:
`sha256sum -c docs/verification/stack130-SHA256SUMS`.

| | SHA-256 | git blob |
|---|---|---|
| Original manifest | `1333f3639dbe1d3d889f4e0e27ee5be04db9c7e69c429de3d461917fb51d0c2a` | `025ee0fd3622cb3a13fdb597e0908e71e93236be` |
| Re-hashed manifest | `420d1cc8d0a3fc937a4945ba647316aadbf18b7556a10c9427cd19acd719961c` | `ec0a7e453dbe6407eaf4c7546e8f2e42a40b7b8e` |

## Classification

- **Records outside the group** that cite an original value (search of the tree
  for the full SHA-256, its 12-character prefix and the git blob ID of each of
  the three files): none. The group holds no compressed members.
- **Readers:** no file under `tools/`, `tests/` or `.github/` reads the group.
- **Criteria:** no criterion in `docs/progress.json` cites the group. **Not signed.**
- **Location.** The group has no directory, so this record sits at the flat-group
  root as `stack130-PROVENANCE.md` and `stack130-provenance.json` (location subject
  to B's ruling). The copy route to a new `stack130-sanitised-20261202/` directory
  was not chosen: conditions (a)–(c) of the in-place exception hold, and moving
  the group would break the fixed repository-root-relative paths in the manifest
  and the path citations of `stack130-historical-central.json` by
  `stack130-authorized-delta-check.py` and other records.
- Verify an original at the base commit:
  `git show 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:<path> | sha256sum`
  (or `git rev-parse 99ebae84468243fb20653b9bfa2f171aa8f6f5ac:<path>` for the blob).

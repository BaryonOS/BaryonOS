# PROVENANCE — workspace name in `stack130-historical-central.json`

**Sanitised copy, not the original.** On 2 December 2026 the personal workspace
name in `stack130-historical-central.json` was replaced in place by the functional
role name `project-owner-workspace` (4 replacement(s)) under the project-owner decision
https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7352792950 (item 3) and ADR-SANITISATION-PROCEDURE-20261202 (in-place exception).
The public GitHub handle and the permitted repository URLs are unchanged. The
original bytes remain in the repository history at base commit `1bacddde85b3f82e0d217ba60fa9ac5124389d78`.

## Binder chain inside the group

`stack130-validation.json` records the archive's `sha256` and `bytes`
(`historical_central_archive`); both were updated. `stack130-SHA256SUMS` lists
both files; their two lines were recomputed with coreutils `sha256sum`, order and
format unchanged. Verify from the repository root:
`sha256sum -c docs/verification/stack130-SHA256SUMS`.

| File | Original SHA-256 / git blob | Sanitised SHA-256 / git blob |
|---|---|---|
| `stack130-historical-central.json` | `a5d93607f17ed302ccf55425deac8c0b65d3191f295e8d2017a1540ad4dcc6a1`<br>`d05ae2b0c41d6850614ba54efeb1b2ec54e77ece` | `0c1227e08439b4dd8d53251d0b5ac39f34a816300ef47d14a5a34fe52c4f18f2`<br>`e0fe73d6bf163ded7da44341aa744ce06ef42380` |
| `stack130-validation.json` | `935963c5a331cc775647604426deb3b6c9ddf21f388235e934f612cd06765ae2`<br>`f19f748e9e832cae22b16843335108bfc4a367ae` | `c887d353133c3e7a601fda4a60141b05088fec2805810e88527580298a481a1c`<br>`78978305e5a34e1c0565f4410cc5481f5f37f1ea` |
| `stack130-SHA256SUMS` | `420d1cc8d0a3fc937a4945ba647316aadbf18b7556a10c9427cd19acd719961c`<br>`ec0a7e453dbe6407eaf4c7546e8f2e42a40b7b8e` | `a36ab6065baacfec3bdfd5e76f4c2e0fc330d00057e8004924ef0aea449eb2d7`<br>`759c72e8e84a5ce8b4233763ddbc4a43403c15a5` |

## Effect on reproduction

Every overlay applies to its baseline commit and reproduced the recorded
`historical_sha256` before this change. The overlays below contained the
workspace name in a removed line; they no longer reproduce the historical bytes.
Those bytes stay recoverable from the repository history (base commit above).
All other overlays are unchanged.

- `024cede12dbe16697ef6a5221d95297be0f6c56d:docs/PROJECT-STATE.md`
- `b42b551cb80aedac2e88147a4ef5047db741e81b:docs/PROJECT-STATE.md`
- `159ad799d2a94fb6542d60e26ed8bbd22bdbd752:docs/PROJECT-STATE.md`
- `13782f92f74725920a125a2b7a5e0ec8bc8231be:docs/PROJECT-STATE.md`

Tool: `docs/verification/stack130-sanitise_workspace.py` (function `rename`, R), run once with the workspace name supplied
privately through `SANITISE_WORKSPACE`; the value appears nowhere in the repository.
`stack130-provenance-workspace.json` is the machine-readable form. **Not signed.**

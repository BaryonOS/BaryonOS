# PROVENANCE — personal names in `stack130-historical-central.json`

**Sanitised copy, not the original.** On 2 December 2026 personal names in
`stack130-historical-central.json` were replaced in place under the project-owner
decision https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7352792950 (item 3) and ADR-SANITISATION-PROCEDURE-20261202 (in-place
exception): the personal workspace name by the functional role name `project-owner-workspace`,
and the owner's first name used as a person in the historical Dutch prose by
the role, `de projecteigenaar` (lesson 5). Replacements: {'project-owner-workspace': 4, 'door de projecteigenaar': 8, 'De projecteigenaar': 18}.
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
| `stack130-historical-central.json` | `a5d93607f17ed302ccf55425deac8c0b65d3191f295e8d2017a1540ad4dcc6a1`<br>`d05ae2b0c41d6850614ba54efeb1b2ec54e77ece` | `c01eeb2f29854e4f91f1e8f39825e0d7d553a6e10f7ef2891dd5e32a3d99ca8a`<br>`fbdbbfee99beeba14ad0cf590b946ca0953e3619` |
| `stack130-validation.json` | `935963c5a331cc775647604426deb3b6c9ddf21f388235e934f612cd06765ae2`<br>`f19f748e9e832cae22b16843335108bfc4a367ae` | `a557d97acb02b80e4b6b46eb98abe5b4de952b43aa816db677fd34108541ca3c`<br>`dbf94ad7419320cd25305dedbcc19c14e444920d` |
| `stack130-SHA256SUMS` | `420d1cc8d0a3fc937a4945ba647316aadbf18b7556a10c9427cd19acd719961c`<br>`ec0a7e453dbe6407eaf4c7546e8f2e42a40b7b8e` | `231caa42dad0aa82ef71454a3ee5a931236abffba8ffac7e97524868bf0e1537`<br>`ff6de787953b91dff1e041c2cbf414f4418582ac` |

## Effect on reproduction

Every overlay applies to its baseline commit and reproduced the recorded
`historical_sha256` before this change. The overlays below contained the
changed text; they no longer reproduce the historical bytes.
Those bytes stay recoverable from the repository history (base commit above).
All other overlays are unchanged.

- `024cede12dbe16697ef6a5221d95297be0f6c56d:docs/PROJECT-STATE.md`
- `b42b551cb80aedac2e88147a4ef5047db741e81b:README.md`
- `b42b551cb80aedac2e88147a4ef5047db741e81b:docs/progress.json`
- `b42b551cb80aedac2e88147a4ef5047db741e81b:docs/PROJECT-STATE.md`
- `159ad799d2a94fb6542d60e26ed8bbd22bdbd752:docs/PROJECT-STATE.md`
- `13782f92f74725920a125a2b7a5e0ec8bc8231be:docs/PROJECT-STATE.md`

Tool: `docs/verification/stack130-sanitise_workspace.py` (function `rename`, R), run once with both values supplied
privately through `SANITISE_WORKSPACE` and `SANITISE_FIRST_NAME`.
`stack130-provenance-workspace.json` is the machine-readable form. **Not signed.**

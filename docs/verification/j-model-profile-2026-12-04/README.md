# Selected image model-profile disposition

**Recorded:** 2026-12-04T09:12:50Z UTC. **Source:**
`7c42143e63d06b5487a0a48542f97f59f6082bb0`, selected profile
`native-system-materiaal`, package SHA-256
`ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.
The [source-bound record](../../legal/j20-model-profile.json) has the
selected feature closure, seven desktop user executables, source-file
checksums and exact package-entry totals.

The [project model pin](../../../experiments/ai/model-store-contract/README.md)
identifies Qwen2.5-0.5B-Instruct revision
[`7ae557604adf67be50417f59c2c2f167def9a775`](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/tree/7ae557604adf67be50417f59c2c2f167def9a775),
`model.safetensors` SHA-256
`fdf756fa7fcbe7404d5c60e26bff1a0c8b8aa1f72ced49e7dd0210fe288fb7fe`,
988,097,824 bytes and declared Apache-2.0. The official model repository at
that revision displayed the Apache-2.0 licence on 2026-12-04. The selected
package has only 20 entries and 8,563,603 total uncompressed file bytes;
none is a recognized separate model file. The selected Cargo feature closure
excludes `native-ai-job`, `native-ai-artifact` and
`native-ai-artifact-load`, while the build route names seven desktop user
ELFs. The specifically pinned original weight file is therefore classified
**outside this selected profile**. Its licence is recorded for provenance;
no model-redistribution compliance claim is needed for an absent file.

Commands (use a tracked-clean checkout at the selected source commit for
`SOURCE_CHECKOUT`):

```text
python3 -B docs/verification/j-model-profile-2026-12-04/audit_model.py SOURCE_CHECKOUT --write
python3 -B docs/verification/j-model-profile-2026-12-04/audit_model.py SOURCE_CHECKOUT --check
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --write
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --check SCHEMA_FILE
```

The `--write` model command returned exit 0. The checks regenerate the
[model record](../../legal/j20-model-profile.json) and update the
[non-Cargo disposition](../../legal/j30-spdx-non-cargo-dispositions.json)
without asserting that no other model exists. Final exits are recorded in
the J-20 checkpoint on issue #849.

**Evidence limit:** The size bound excludes an exact 988 MB uncompressed
weight file among the package's 8.6 MB of entries. It does not exclude
compression, generated weights, a different small model, transformed bytes
or an undeclared source asset. A complete embedded-data review remains open.

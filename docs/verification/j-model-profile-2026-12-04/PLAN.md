# J-20 selected-profile model disposition

- Goal: classify the specifically pinned Qwen2.5-0.5B-Instruct weight file against the selected image, and bound what remains unknown about other embedded models.
- Invariant: profile exclusion, package size and entry names support only the named-model classification; they must not be used to claim that no arbitrary transformed model data exists.
- Write set: `docs/legal/j20-model-profile.json`, this new verification directory, `docs/legal/j30-spdx-non-cargo-dispositions.json`, `docs/verification/j-spdx-2026-12-04/build_spdx.py`, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-model-profile.json`.
- Acceptance commands: `python3 -B docs/verification/j-model-profile-2026-12-04/audit_model.py SOURCE_CHECKOUT --write|--check`; `python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --write|--check SCHEMA_FILE`; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: no full binary disassembly, decompression search or proof of arbitrary model absence; the audit does not assess the Qwen model licence because its weights are outside this chosen profile.

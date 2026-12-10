# J-30 file-level SPDX draft

- Goal: create a schema-valid SPDX 2.3.1 file inventory for all 20 exact files in the selected image, with an explicit disposition for every unasserted licence.
- Invariant: each file name, SHA-256 and length comes from the source-bound J-20 package map; the document remains clearly incomplete for linked components and distribution.
- Write set: `docs/legal/j30-spdx-file-draft.json`, `docs/legal/j30-spdx-dispositions.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j30-spdx-draft.json`.
- Acceptance commands: `python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --check SCHEMA_FILE`; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: structural schema validation and 20/20 file coverage do not identify every linked crate or firmware module, provide original upstream licence texts, or establish permission to distribute.

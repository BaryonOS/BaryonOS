# J-30 firmware and font SPDX package expansion

- Goal: add exact-byte-backed OVMF, SeaBIOS, Open Sans and Noto font-data metadata packages to the same selected-image SPDX 2.3.1 draft.
- Invariant: firmware file hashes and embedded font-byte findings remain tied to J-20 records; a metadata relation asserts only the stated byte observation, while full module and model coverage stays open.
- Write set: `docs/verification/j-spdx-2026-12-04/build_spdx.py`, `docs/legal/j30-spdx-file-draft.json`, `docs/legal/j30-spdx-non-cargo-dispositions.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j30-spdx-firmware-fonts.json`.
- Acceptance commands: `python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --write`; `--check SCHEMA_FILE` against the pinned official SPDX 2.3.1 schema; compare prior 20 file and 55 Cargo candidate records; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: these four component records do not identify every OVMF module, SeaBIOS source duty, transformed font data, model asset or final licence/notice package.

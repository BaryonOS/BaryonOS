# J-30 candidate component SPDX expansion

- Goal: add 55 source-bound, Cargo-reachable package metadata records to the existing single SPDX 2.3.1 draft, with explicit unresolved inclusion and licence dispositions.
- Invariant: the 20 exact image-file records remain byte-for-byte source-bound; no candidate is represented as shipped merely because Cargo can reach it; D3 licence election stays open.
- Write set: `docs/verification/j-spdx-2026-12-04/build_spdx.py`, `docs/verification/j-spdx-2026-12-04/README.md`, `docs/legal/j30-spdx-file-draft.json`, `docs/legal/j30-spdx-component-dispositions.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j30-spdx-components.json`.
- Acceptance commands: `python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --write`; `--check SCHEMA_FILE` against the pinned official SPDX 2.3.1 schema; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: schema validity and 55 candidate metadata records do not prove link retention, complete firmware/assets/models, the owner’s D3 election or distribution compliance.

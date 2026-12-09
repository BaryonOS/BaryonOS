# J-20 Open Sans original licence and notice audit

- Goal: compare the selected package's Open Sans licence and notice with the byte-matched Debian source package for the exact Regular and Semibold fonts.
- Invariant: distinguish the owner's byte-identical upstream-text requirement from Apache-2.0 section 4's substantive licence-copy condition; do not claim a legal violation solely from whitespace.
- Write set: `docs/legal/j20-open-sans-apache-source.txt`, `docs/legal/j20-open-sans-license.json`, `docs/legal/j20-open-sans-license.md`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-open-sans-license.json`.
- Acceptance commands: `python3 -B docs/verification/j-open-sans-license-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP REGULAR_TTF SEMIBOLD_TTF ORIGINAL_LICENSE --write|--check`; wrong source, font, licence and artifact negatives; JSON, progress and diff checks; privacy scan after commit.
- Evidence limit: the audit covers two exact fonts, their embedded atlas and the selected ZIP's Open Sans notice. It does not settle the whole image's licences, D4 jurisdiction, corrected package inclusion, or third-party rights beyond the cited source.

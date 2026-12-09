# SeaBIOS copyright path and licence-branch audit

- Goal: compare the selected package's exact SeaBIOS copyright file with both pinned Debian source packages, and test its LGPL-2 and LGPL/CPL file references against the exact upstream trees.
- Invariant: a stale path is a provenance gap, not proof that the corresponding code entered the firmware binary or that a licence condition was breached.
- Write set: this new verification directory, `docs/legal/j20-seabios-copyright-paths.json`, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-seabios-copyright.json`.
- Acceptance commands: source-bound audit `--write` and `--check`, wrong-source/archive negative checks, JSON parse, progress check, J-authored whitespace check and privacy scan after commit.
- Evidence limit: the audit compares archive paths and source-file headers, not source-to-binary inclusion, complete per-file licence classification, or upstream cryptographic signatures.

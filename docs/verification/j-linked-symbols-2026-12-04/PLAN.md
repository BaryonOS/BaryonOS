# J-20 exact-image linked symbol screen

- Goal: inspect symbols from the exact published kernel, seven embedded ELFs and UEFI loader against the 55 Cargo candidate package names and declared target names.
- Invariant: a matching retained symbol is positive inclusion evidence for a crate namespace; no matching symbol does not prove a crate is absent, and a name does not independently establish version or licence.
- Write set: `docs/legal/j20-linked-symbols.json`, this new verification directory, `docs/legal/j10-patents-xchacha.md`, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-linked-symbols.json`.
- Acceptance commands: `python3 -B docs/verification/j-linked-symbols-2026-12-04/audit_symbols.py SOURCE_CHECKOUT ARTIFACT_ZIP --write|--check`; wrong-source and wrong-artifact negative tests; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: symbol tables are incomplete evidence of retained code after inlining and stripping; the loader PE has no symbols. This audit does not settle all 55 candidate inclusion classes or compare source licence texts.

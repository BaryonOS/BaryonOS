# J-20 candidates without named symbols

- Goal: account for all twelve Cargo candidates with no named symbol in the exact selected image, and distinguish proved package inclusion from a feature-excluded build dependency.
- Invariant: absence of a symbol does not prove absence of linked or inlined bytes; unresolved candidates remain unresolved.
- Write set: `docs/legal/j20-no-symbol-candidates.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-no-symbol-candidates.json`.
- Acceptance commands: `python3 -B docs/verification/j-no-symbol-candidates-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP CARGO RUSTC --write|--check`; wrong-source/artifact negatives; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: selected Cargo normal dependency closure, source feature selection and a byte-identical loader rebuild with a linker map support three bounded classifications. They do not recover the original CI linker map, show every optimized/inlined crate byte, or prove the other nine candidates' inclusion state.

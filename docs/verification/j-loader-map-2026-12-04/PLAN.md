# J-20 exact loader linker-map audit

- Goal: obtain a linker map from a source-bound loader rebuild whose PE bytes still match the selected published image, and use it to identify retained project-crate code.
- Invariant: an archive absent from the map is not proof that its types, constants, macros or inlined code did not affect the binary.
- Write set: `docs/legal/j20-loader-map.json`, the new verification directory, the existing J no-symbol candidate record and verifier, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-loader-map.json`.
- Acceptance commands: `python3 -B docs/verification/j-loader-map-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP TARGET_DIR CARGO RUSTC --write|--check`; recheck the no-symbol candidate audit; wrong source/artifact negatives; `python3 -B tools/progress.py --check`; diff and privacy scans.
- Evidence limit: the map is from a loader rebuild with identical PE bytes, not a preserved map from the original CI build. It identifies retained `elf-loader-core` object code but cannot rule out inlined or type-only `r-efi` contributions, and it says nothing about the mismatched kernel or userspace ELFs.

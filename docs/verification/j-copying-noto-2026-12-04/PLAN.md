# J-10 Noto copying investigation

- Goal: investigate the identifiable Noto Sans Mono raster material in the selected image, including source, byte correspondence and licence basis.
- Invariant: exact retained bytes support an identified copying case, not a claim that every transformed glyph or every image component has been found; the legal judgement is internal and scenario-bound.
- Write set: `docs/legal/j10-copying-noto.md`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j10-copying-noto.json`.
- Acceptance commands: `python3 -B docs/verification/j-assets-2026-12-04/audit_assets.py SOURCE_CHECKOUT ARTIFACT_ZIP CARGO_CACHE NOTO_TTF ORIGINAL_OFL docs/legal/j20-assets.json`; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: the existing asset audit proves three complete glyph-resource byte matches and a TTF/OFL comparison, not independent regeneration of glyphs, exhaustive transformed-data absence, contributor rights, or full-image compliance.

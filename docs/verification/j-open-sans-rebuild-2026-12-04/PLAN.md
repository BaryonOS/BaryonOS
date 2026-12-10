# J-20 Open Sans atlas regeneration

- Goal: reproduce the exact selected-image Open Sans raster atlas and formatted Rust table from independently retrieved original font bytes and the selected source generator.
- Invariant: run a temporary copy of the generator, never write the product source or its assets; a matching atlas does not reproduce the whole image or clear notice defects.
- Write set: `docs/legal/j20-open-sans-regeneration.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-open-sans-regeneration.json`.
- Acceptance commands: `python3 -B docs/verification/j-open-sans-rebuild-2026-12-04/audit_atlas.py SOURCE_CHECKOUT ARTIFACT_ZIP REGULAR_TTF SEMIBOLD_TTF RUSTFMT --write|--check`; wrong-source/font/artifact negative checks; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: the audit proves byte identity of this atlas and formatted table with these pinned inputs/tool versions, not the complete image hash, all font licence obligations, every glyph source, or future environment reproducibility.

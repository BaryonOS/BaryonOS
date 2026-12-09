# J-10 Noto material investigation evidence

Source commit: `7c42143e63d06b5487a0a48542f97f59f6082bb0`.
Selected outer artifact SHA-256:
`d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.

The source-bound [asset audit](../j-assets-2026-12-04/README.md) compares
the exact published image with the lock-verified 0.4.0 crate archive, the
pinned upstream TTF and the pinned original OFL. Its retained three glyph
resource matches and one-byte OFL difference support the
[case assessment](../../legal/j10-copying-noto.md). The primary sources and
licence conditions are linked there.

On 2026-12-04 UTC, this command exited **0**:

```sh
python3 -B docs/verification/j-assets-2026-12-04/audit_assets.py \
  SOURCE_CHECKOUT ARTIFACT_ZIP CARGO_CACHE NOTO_TTF ORIGINAL_OFL \
  docs/legal/j20-assets.json
```

It reported `files=20/20 embedded=7/7`,
`open_sans=1 noto_glyphs=3 inter=0 original_ofl=False`.
`SOURCE_CHECKOUT` was the tracked-clean checkout of the selected source
commit; `ARTIFACT_ZIP` was the independently re-downloaded published
artifact; `CARGO_CACHE` contained the lock-verified crate archive; `NOTO_TTF`
and `ORIGINAL_OFL` were bytes from the pinned upstream links in the asset
record. The command checks all input hashes before making the comparison.

**NOT RUN:** independent regeneration of the glyph resources from the TTF,
searches for partial or transformed copies of the other five resources, a
rebuilt package with corrected notice/text, or a full image-wide copying
audit. No inference about those subjects is made from the exact-byte search.

# J-10: Noto Sans Mono raster material

This is Specialist J's internal, source-bound investigation of one identified
third-party material case. It does not certify the image or resolve other
suspected copying.

## Scenario and identified material

- **Scenario:** redistribution of the selected Windows QEMU test image built
  from source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`;
  inner package SHA-256
  `ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.
  Netherlands is a working jurisdiction assumption; D4 is reserved to the
  project owner. The licence's own conditions apply to the font material.
- **Material (`j-observed`):** three complete 16-pixel raster glyph resources
  from `noto-sans-mono-bitmap` 0.4.0 occur byte-for-byte in the published
  `esp/kernel.elf` native-compositor image. The exact resource names, hashes,
  lengths and offsets are in [the asset record](j20-assets.json). Five other
  full resources have no exact-byte match; their transformed or partial
  retention remains unknown.
- **Source (`upstream`, `j-observed`):** the 0.4.0 crate archive matches its
  lockfile checksum and identifies upstream commit
  `d9c813ad50fdaf0d9cdefa22f9b7675292cefb58`. Its
  [pinned source](https://github.com/phip1611/noto-sans-mono-bitmap-rs/blob/d9c813ad50fdaf0d9cdefa22f9b7675292cefb58/README.md)
  describes the Noto Sans Mono font and prerasterized glyphs. The
  [pinned TTF](https://github.com/phip1611/noto-sans-mono-bitmap-rs/blob/d9c813ad50fdaf0d9cdefa22f9b7675292cefb58/codegen/src/res/NotoSansMono-Regular.ttf)
  has SHA-256
  `56134342e3d5137fbfcb25361039d4a98def7df75db7dd821ef47c3ae03127b6`,
  the same font bytes cited by the earlier 0.3.2 notice. This comparison
  identifies a plausible derivation chain; glyph regeneration from the TTF
  was **NOT RUN**.
- **Similarity (`j-observed`):** the three embedded sequences equal three
  archive resources exactly, a stronger correspondence than a name or visual
  resemblance. This establishes inclusion of those resources, without
  resolving every glyph or independently proving how the upstream crate
  generated them.

## Rights basis and disposition

The [pinned Noto OFL file](https://github.com/notofonts/latin-greek-cyrillic/blob/ffaec0a756877220dbf718ce08b8479a0be82479/OFL.txt)
identifies the Noto Project Authors and SIL Open Font License 1.1. The
[licence's official text](https://openfontlicense.org/open-font-license-official-text/)
permits copying, modification, embedding and redistribution subject to its
Conditions 1–5. J conservatively treats the raster data as a modified form of
Font Software, rather than assuming that a program image is a document.
Condition 2 requires copyright notice and licence with each redistributed
copy; Condition 5 keeps the font-derived material under OFL. The crate's Rust
code is separately MIT-licensed. The selected package includes an OFL copy,
Noto notice and MIT text. The existing [J-00 assessment](j00-bundle-redistribution.md)
finds the substantive OFL conditions met for this test image. This is a
bounded internal judgement; it is not an external rights clearance.

**J-50 dossier verdict (`judgement`): permitted once conditions are met.**
The exact package does not meet the owner's additional original-upstream-text
and correct-manifest requirements. The bundled OFL file is 4,395 bytes and
differs from the 4,396-byte pinned original by one removed trailing space;
their SHA-256 values are recorded in [the asset record](j20-assets.json).
The notice names crate 0.3.2 although the selected source and image use
0.4.0. These are provenance and dossier defects; this record does not claim
that the whitespace difference alone violates OFL Condition 2. The
[official OFL FAQ, version 1.1-update8 (November 2026)](https://openfontlicense.org/ofl-faq/)
also distinguishes embedding within a program from freestanding font
distribution. The package's existing notice and full text are assessed
conservatively under Condition 2.

**Smallest change:** after GOLF permits product changes, the owner of the
packaged notice/licence files replaces the OFL copy with the exact pinned
upstream bytes and changes the Noto notice's crate version and archive hash
to 0.4.0. J then compares the rebuilt package bytes and its manifest/notice
references. J does not edit those files. The five unmatched glyph resources,
the complete component inventory, and D4 remain open; no image-wide
distribution approval follows from this one case.

The dated audit command, exit code and limits are in
[verification](../verification/j-copying-noto-2026-12-04/README.md).

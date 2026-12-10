# Native text sources

The proportional system text, vector icons and geometry come from the
local, dependency-free `nieuw-os-graphics` crate. The hashed Open Sans 1.10
source, offline raster generation and Apache 2.0 notices are in
[graphics/THIRD-PARTY.md](../graphics/THIRD-PARTY.md). The app parses no TTF.
The existing Noto Sans Mono subset below remains exclusively for the
editable document text, so that caret/selection metrics match the text.

# Noto Sans Mono bitmap backend

- Crate `noto-sans-mono-bitmap = 0.4.0` (pinned `=0.4.0`), defaults off;
  regular, size16/32, unicode-basic-latin, unicode-latin-1-supplement,
  unicode-specials.
- Crate metadata: licence MIT, MSRV 1.85.0, edition 2024, no_std, no runtime
  dependencies and no build script. The minifb host example is exclusively an
  upstream dev-dependency and is not included in this graph.
- Tarball https://static.crates.io/crates/noto-sans-mono-bitmap/noto-sans-mono-bitmap-0.4.0.crate
  SHA-256 `09b7b72dee69e4110d1b91fb8d497c1b74a54082da5738dff84136142c4f767b`
  (equal to the `Cargo.lock` checksum).
- Upstream git `d9c813ad50fdaf0d9cdefa22f9b7675292cefb58` from the actual
  `.cargo_vcs_info.json`. Codegen font `codegen/src/res/NotoSansMono-Regular.ttf`
  at that commit: SHA-256
  `56134342e3d5137fbfcb25361039d4a98def7df75db7dd821ef47c3ae03127b6`
  (405892 bytes, version 2.014; the same font bytes as for 0.3.2).
- TTF name-table0: Copyright 2022 The Noto Project Authors
  (https://github.com/notofonts/latin-greek-cyrillic); name-table13/14 explicitly
  declare SIL Open Font License 1.1. The original TTF file has not been
  modified, redistributed or included in Git as an ordinary asset.
- Crate library MIT notice: [licenses/noto-sans-mono-bitmap-MIT.txt](licenses/noto-sans-mono-bitmap-MIT.txt),
  upstream SHA `d084589aca58e74853c2d03f8a1f7b6f3a13f1fcc4b0c451f30455da09c624b7`
  (identical to `LICENSE` in the 0.4.0 crate archive).
- Font notice with full OFL1.1 text: [licenses/NotoSansMono-OFL.txt](licenses/NotoSansMono-OFL.txt),
  primary source https://raw.githubusercontent.com/notofonts/latin-greek-cyrillic/ffaec0a756877220dbf718ce08b8479a0be82479/OFL.txt,
  byte-identical original (4396 bytes), SHA `cee9892f9f0cc8fe882c9e9537ee6a89621d86ee7ceaf70b02e2b2b1c25c061a`.
  That copyright notice matches the pinned font metadata. No trademark or
  product name derived from font authors; the font backend is separate from OS identity.

This targeted compatibility/provenance check is not a legal audit or
guarantee of maintenance. The upstream API/codegen features are not modified;
the chosen subset has an explicit glyph fallback. Later shaping/font switching
can be integrated behind the same native render/component boundary.

The OFL text is kept byte-for-byte; `.gitattributes` exempts it from line-ending
and whitespace normalisation.

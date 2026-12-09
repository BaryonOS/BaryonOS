# Font and asset byte inventory for the selected image

Source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`; artifact digest
`d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.
The [auditor](audit_assets.py) first reruns the exact artifact check, then
searches for complete source asset bytes in the published `esp/kernel.elf`.
Its [record](../../legal/j20-assets.json) contains the source and archive
hashes, kernel offsets, embedded ELF roles and evidence limits. Exact byte
matches establish inclusion of those bytes; missing full-byte matches do not
establish absence of transformed or partly retained data.

The generated Open Sans 1.10 atlas, SHA-256
`a4e3efa8027d5eba26bea742f7350bda34380cab9d77030d21481cb06c5f2e07`,
appears once at kernel offset 460480, inside the embedded `materiaal-app` ELF.
The bundle's atlas hash and font provenance copy match the source checkout.
The two original TTF hashes are recorded in the source provenance file, but
the original TTF files were not independently downloaded in this audit. The
bundled Apache text is byte-identical to the source copy; upstream text
provenance beyond that copy remains to be verified.

The `noto-sans-mono-bitmap` 0.4.0 archive matches its Cargo.lock checksum. Three
of its eight regular 16/32 glyph resources appear as complete byte sequences
in the embedded native compositor: size-16 basic Latin, Latin-1 supplement
and specials. The five other full resources have no exact byte match. The
archive's `.cargo_vcs_info.json` identifies commit
`d9c813ad50fdaf0d9cdefa22f9b7675292cefb58`. The
[upstream TTF](https://github.com/phip1611/noto-sans-mono-bitmap-rs/blob/d9c813ad50fdaf0d9cdefa22f9b7675292cefb58/codegen/src/res/NotoSansMono-Regular.ttf)
at that commit hashes to
`56134342e3d5137fbfcb25361039d4a98def7df75db7dd821ef47c3ae03127b6`,
identical to the source cited for the older 0.3.2 notice. The crate's bundled
MIT text matches the upstream archive. The bundled OFL text is 4395 bytes;
the [original upstream OFL text](https://github.com/notofonts/latin-greek-cyrillic/blob/ffaec0a756877220dbf718ce08b8479a0be82479/OFL.txt)
is 4396 bytes, SHA-256
`cee9892f9f0cc8fe882c9e9537ee6a89621d86ee7ceaf70b02e2b2b1c25c061a`.
The only byte difference is one removed trailing space. The project owner's
requirement for original upstream texts is therefore not yet met in this
bundle. The existing Noto notices also name crate 0.3.2, while the actual
image uses 0.4.0; the file owner must correct them after GOLF permits product
changes.

The Inter 4.001 atlas has no complete byte match in the image. `cargo
metadata --offline --locked --format-version 1 --filter-platform
x86_64-unknown-none --features native` for both the Materiaal and compositor
manifests exited 0 and showed no active `nieuw-os-graphics` features; the
`inter-atlas` feature is inactive. The Inter atlas is outside this profile.
The package has no separate model-file entry. This does not resolve whether
any model data is embedded in an executable.

The audit command exited 0 on 2026-12-04 UTC:

```sh
python3 -B docs/verification/j-assets-2026-12-04/audit_assets.py \
  SOURCE_CHECKOUT ARTIFACT_ZIP CARGO_CACHE NOTO_TTF ORIGINAL_OFL \
  docs/legal/j20-assets.json
```

It reported `open_sans=1 noto_glyphs=3 inter=0 original_ofl=False`.
A deliberately different source checkout was rejected with exit 1.
**NOT RUN:** independent Open Sans TTF download and atlas regeneration,
Noto glyph regeneration from the TTF, a complete search for transformed
assets or embedded model data, or a corrected package build. Those limits
prevent a zero-unexplained-component or final notice claim.

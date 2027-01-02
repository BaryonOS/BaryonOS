# Third-party components and licenses

Third-party code and fonts retain their own license terms. The licence terms for project-owned software in LICENSING.md do not change those terms. [LICENSING.md](LICENSING.md) and [MPL-2.0-FILES.txt](MPL-2.0-FILES.txt) define the project-owned software scope; that register grants no additional rights to third-party material.

## Included code and fonts

| Component | Terms and existing evidence |
|---|---|
| LLM Project Docs 1.12.0 documentation linter | MIT; vendored as `.claude/scripts/docs-lint.py`. Exact upstream source, local adaptation and hashes are recorded in [the linter provenance](.claude/scripts/README.md); the full notice is in [LICENSE-llm-project-docs.txt](.claude/scripts/LICENSE-llm-project-docs.txt) |
| Patched zune-jpeg 0.5.16-rc3 | MIT, Apache-2.0, or Zlib; full upstream texts are included under `services/image-codec/vendor/zune-jpeg-0.5.16-rc3/`; changes and provenance are documented in [image-codec/THIRD-PARTY.md](services/image-codec/THIRD-PARTY.md) |
| Patched hkdf 0.13.0 and hmac 0.13.0 | MIT or Apache-2.0; full upstream texts are included under the two directories in `services/keyring/vendor/`; changes and provenance are documented in [vendor/README.md](services/keyring/vendor/README.md) |
| Hayro 0.10.0 fork (hayro, hayro-interpret, hayro-syntax, hayro-font 0.6.0) | MIT OR Apache-2.0, MIT selected; full upstream texts are included under `services/pdf-render/vendor/`; provenance and the crates in the build are documented in [pdf-render/THIRD-PARTY.md](services/pdf-render/THIRD-PARTY.md) |
| Changed AML interpreter of rust-osdev `acpi`, commit `8f187a91` | MIT OR Apache-2.0, MIT selected; both texts, the origin and the changes are in [rust-osdev-acpi](drivers/aml/vendor/rust-osdev-acpi/README.md). In no image |
| Open Sans atlas `ui/graphics/assets/open-sans-atlas.rle` and generated glyph metadata `ui/graphics/src/atlas.rs` | Apache-2.0; both remain outside the MPL-covered-file register. See [graphics/THIRD-PARTY.md](ui/graphics/THIRD-PARTY.md), original provenance/hashes in [font-provenance.json](ui/graphics/assets/font-provenance.json), and the full license text under `ui/graphics/licenses/` |
| Inter 4.001 and the optional `inter-atlas` font data | Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter). See the [OFL-1.1 text](ui/graphics/licenses/OFL-Inter.txt), [source and atlas hashes](ui/graphics/assets/inter-atlas-provenance.json) and [distribution notes](ui/graphics/THIRD-PARTY.md). The website serves a [Latin subset](docs/pages-source/README.md#font) under the same terms. |
| Noto Sans Mono bitmap data | OFL-1.1 for the font data, MIT for the Rust crate code; full notices are included in [native/THIRD-PARTY.md](ui/native/THIRD-PARTY.md) and [compositor/THIRD-PARTY.md](sdk/examples/compositor/THIRD-PARTY.md), together with their `licenses/` directories |
| SplitMix64 algorithm | Public-domain statement by Sebastiano Vigna; source attribution is preserved in `experiments/quantum/qsim-core/src/sampler.rs` and [quantum/THIRD-PARTY.md](experiments/quantum/THIRD-PARTY.md) |
| `days_from_civil` calendar calculation | Public-domain statement by Howard Hinnant; source attribution is preserved in `drivers/rtc/src/lib.rs` |
| IANA Time Zone Database 2026f, as the generated table `sdk/settings-core/src/zone_table.rs` | Public domain (`LICENSE` in the release). Source: `https://data.iana.org/time-zones/releases/tzdata2026f.tar.gz`, SHA-256 `01b4a91cec5167ed48c11e8ab78f2048cead78ce94b0cafcad0ae8c5a3044d3d`; its signature was checked against the key of the maintainer. No upstream file and no time zone code is included; `tools/gen_time_zones.py` makes the table |
| xkeyboard-config 2.48, as the generated table `crates/ui-core/src/layout_table.rs` | Permissive licences of several authors, in the full [upstream notices](docs/third-party/licenses/xkeyboard-config.txt). Source: `https://www.x.org/releases/individual/data/xkeyboard-config/xkeyboard-config-2.48.tar.xz`, SHA-256 `b77041324f0109f77161ee43743fe04baa485866af8460d31e476ad3f7648fd5`, the digest in the announcement of the maintainer. No upstream file is included; `tools/gen_keyboard_layouts.py` makes the table. An image with a program that uses the table carries these notices |
| Unicode CLDR 49.1.0, as the names of places and countries in `ui/locales/places.tsv` | Unicode-3.0; the [notice](ui/locales/LICENSE-Unicode-3.0.txt) is included. `tools/gen_place_names.py` holds the names and SHA-256 of the two source packages and makes the file. Letters that the letter sets do not have are written without their mark |
| 20 recordings of percussion in `ui/sounds/2.0.0/src/samples/` and, mixed into it, the sound data in `ui/sounds/2.0.0/pcm/` | CC0 1.0. Versilian Community Sample Library 1.2.2; each path and SHA-256 is in [sources.json](ui/sounds/2.0.0/src/samples/sources.json) |
| Contributor Covenant 3.0 adaptation in `CODE_OF_CONDUCT.md` | CC BY-SA 4.0; the source, steward, adaptation, and licence are identified in the file's attribution section |

## Registered dependencies

Component-specific registers describe dependencies and selected notice terms:

- [quantum](experiments/quantum/THIRD-PARTY.md)
- [heap-allocator](sdk/heap-allocator/THIRD-PARTY.md)
- [document-import](sdk/examples/document-import/THIRD-PARTY.md)
- [image-crop](sdk/examples/image-crop/THIRD-PARTY.md)
- [image-codec](services/image-codec/THIRD-PARTY.md)
- [pdf-render](services/pdf-render/THIRD-PARTY.md)
- [net-stack](services/net-stack/THIRD-PARTY.md)
- [net-tls](services/net-tls/README.md)
- [r-efi](docs/third-party/README.md)

The Rust crates compiled into the Windows QEMU preview binaries, the licence
used for each, their copyright lines and the licence texts are listed in the
[crate notices](docs/legal/j20-crate-notices.txt), with a
[machine-readable record](docs/legal/j20-crate-notices.json). Under owner
decision D3, crates offered under a choice of licences are used under
Apache-2.0. Hayro is not in that link set; its MIT selection is reviewed when
it enters a distributed build.

A dependency entry in `Cargo.toml` or `Cargo.lock` does not mean that the dependency source or every optional dependency is included in this repository or in every binary. Binary distribution requires the applicable notices for the components actually included.

The dependency inventory requires particular attention to **Apache-2.0 AND ISC** for `ring` and **(MIT OR Apache-2.0) AND Unicode-3.0** for `unicode-ident`. The additional font terms for Noto Sans Mono are not fully represented by the MIT label of the Rust crate.

## Bundled knowledge collection

The `.agents/skills/os-dev/` collection includes external OSDev Wiki and Little OS Book material alongside project-authored tools. Source attribution, revision links, and recorded terms are preserved in [BRONNEN-EN-LICENTIES.md](.agents/skills/os-dev/BRONNEN-EN-LICENTIES.md), the [OSDev license notices](docs/third-party/osdev-license-notices.md), and [source-index.json](.agents/skills/os-dev/references/source-index.json).

The book and adaptations retain CC BY-NC-SA 3.0 US; the authors separately offer the code examples as public domain. The OSDev Wiki describes its older collection as mixed-license and identifies CC0 for content added after its stated cutoff. Individual examples may have other terms, including the HenipaOS example W004744 labelled BSD-3-Clause-No-Nuclear-License. This register does not classify the complete collection as CC0 or MPL-2.0, and does not resolve missing historical author declarations.

## Firmware and distribution packages

This source repository is not a general license grant for third-party QEMU, OVMF, SeaBIOS, or host packages. Any assembled runner or release package must track the required firmware licenses and component notices according to [tools/windows-qemu/README.md](tools/windows-qemu/README.md).

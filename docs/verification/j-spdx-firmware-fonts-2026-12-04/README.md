# SPDX firmware and font component checkpoint

**Recorded:** 2026-12-04T09:02:30Z UTC. **Selected image:** source
`7c42143e63d06b5487a0a48542f97f59f6082bb0`, package SHA-256
`ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.

The single [SPDX 2.3.1 draft](../../legal/j30-spdx-file-draft.json) now has
four additional metadata packages and six `OTHER` relationships from exact
image-file records:

| Component | Exact observed byte basis | Open condition |
| --- | --- | --- |
| Ubuntu OVMF `2024.02-2ubuntu0.10` | `OVMF_CODE.fd` and `OVMF_VARS.template.fd` match the hash-pinned Ubuntu package members | Full firmware module, source and notice reconciliation. |
| Ubuntu SeaBIOS `1.16.3-2` | `bios-256k.bin` and `VGA.rom` match the hash-pinned Ubuntu package members | D2 and GPL/LGPL text and Corresponding Source duties. |
| Open Sans raster atlas `1.10` | The exact 193,017-byte atlas occurs in `esp/kernel.elf` | Correct final notice references and original-text mapping. |
| Noto Sans Mono raster glyph data `2.014` | Three exact glyph resources occur in `esp/kernel.elf` | Restore original OFL bytes and correct the crate-version notice. |

The upstream `.deb` hashes and selected image-file hashes come from the
[J-20 package map](../../legal/j20-package-files.json); exact embedded
font offsets and upstream TTF evidence come from the
[asset record](../../legal/j20-assets.json). The
[four dispositions](../../legal/j30-spdx-non-cargo-dispositions.json) keep
`licenseConcluded: NOASSERTION` for all four components pending final
licence/notice review. The metadata packages have `filesAnalyzed: false`
and contain no file records; the image's own 20 exact file records remain
unchanged. This avoids treating the entire Ubuntu package or source font as
the contents of a single image file.

Commands:

```text
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --write
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --check SCHEMA_FILE
```

Both returned exit 0 with 20/20 files, 55/55 Cargo candidate packages and
4/4 firmware/font component packages. The second command rechecks the
pinned official SPDX 2.3.1 schema and validates relationships and
dispositions. The project score and privacy checks are recorded in the
J-30 checkpoint on issue #849.

**Evidence limit:** The OVMF firmware listing has an unparsed tail and is
not mapped to every source library. SeaBIOS distribution conditions are
unmet in the selected package. Missing exact font bytes do not exclude
transformed data. There is no separate model file among the 20 image entries;
an embedded model has not been ruled out. No release permission is claimed.

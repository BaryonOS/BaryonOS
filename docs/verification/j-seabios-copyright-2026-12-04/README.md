# SeaBIOS copyright path recheck

This [record](../../legal/j20-seabios-copyright-paths.json) is bound to the
selected image's source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`,
artifact SHA-256 `d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`,
and the SeaBIOS 1.16.3-2 and 1.17.0-1ubuntu1 source packages pinned in the
[original-text record](../../legal/j20-seabios-original-texts.json).

The selected package's `licenses/SeaBIOS-COPYRIGHT` is byte-identical to
`debian/copyright` in **both** pinned Debian source tarballs. That text lists
80 source-file paths; 46 of those literal paths are absent from each exact
upstream tarball. The list has not followed source-tree moves. In 1.16.3,
`src/acpi-dsdt.dsl` is instead at `src/fw/acpi-dsdt.dsl`, whose header states
LGPL version 2. The copyright file's two LGPL/CPL references have moved from
`src/lzmadecode.{c,h}` to `src/fw/lzmadecode.{c,h}`; both source headers retain
the dual-license and linking-exception wording. In 1.17.0, the LZMA paths
remain moved but no file with the `acpi-dsdt.dsl` basename occurs in the
upstream tree. The selected package has no separately named LGPL-2 or CPL
licence text file. Original GPL-3.0 and LGPL-3.0 texts were preserved in the
[previous audit](../j-seabios-texts-2026-12-04/README.md).

The reference-path count is a **documentation coverage finding**. A missing
literal path can be a move or a deleted source file. This check does not show
whether the associated code entered either firmware binary, which licence
branch applies to that binary, or whether the binary meets its obligations.
It adds no new distribution-permission judgement; the existing test-image
and public-tar judgements remain in the J-00 and F1 records. The project
owner's D2 decision is still required.

## Recheck

Download the four `debian` and `orig` archives from the URLs and SHA-256 values
in the original-text record. From the J checkout, run:

```text
python3 -B docs/verification/j-seabios-copyright-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP DEBIAN_1163 ORIG_1163 DEBIAN_1170 ORIG_1170 --check
```

The audit first rechecks the exact artifact and source HEAD, hashes each
input against the pinned source record, and compares archive bytes rather
than relying on the package filenames. The `--write` and `--check` runs on
2026-12-04 UTC each exited **0**, reporting `referenced=80 absent=46` for
both source versions.
Wrong-source, wrong-artifact and wrong-Debian-tar inputs each exited **1**
as expected, respectively at the source commit, outer artifact digest and
pinned source-byte checks.

**NOT RUN:** DSC OpenPGP signature verification, full source-to-binary mapping,
original LGPL version 2 or CPL text retrieval, and legal-branch selection.
These are live J-50 gaps. The audit inspects source headers and paths but
does not treat a string or path match as linked-code proof.

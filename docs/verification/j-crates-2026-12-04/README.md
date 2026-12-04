# Cargo candidate graph for the selected image

Source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`; profile
`native-system-materiaal`. The [collector](collect_candidates.py) ran with
Rust 1.100.0 against the clean source checkout and produced
[`j10-cargo-candidates.json`](../../legal/j10-cargo-candidates.json): eight
feature/target closures over six distinct lockfiles, 55 unique reachable
packages (32 project source, 21 registry, two vendored). All eight `cargo
metadata --offline --locked --format-version 1 --filter-platform ...`
invocations and the collector exited 0.

The seven [embedded ELF identities](../j-image-2026-12-03/README.md) are the
binary side of this comparison. Cargo package reachability is only a
candidate set. The `keyring`, `desktop-init` and `volume-docs` packages build
three additional binaries that this image does not embed; package-level
metadata can therefore overcount code. The collector deliberately marks
every `image_classification` unresolved until exact ELF/link evidence and
project-owned licence scope are checked. Manifest `license` fields are absent
for 32 project-source packages; their legal status must be determined from
`LICENSING.md`, `MPL-2.0-FILES.txt`, file notices and contributor provenance,
not inferred from an empty manifest field.

**NOT RUN:** registry archive comparison, vendored upstream diff, file-level
attribution and contributor audit, exact code retention for every crate,
SPDX validation, or a full image rebuild. These are J-10/J-20/J-30 follow-ups.

## Explicit project-source licence scope

The [scope auditor](audit_project_scope.py) compares tracked software files in
all 32 reachable project packages with `MPL-2.0-FILES.txt` at the exact source
commit. Its [machine-readable result](../../legal/j10-project-license-scope.json)
records 213 registered files and 89 unregistered files across 13 packages.
Three of the unregistered files have a direct `SPDX-License-Identifier:
MPL-2.0` notice; the other 86 have no SPDX identifier in their first 24
lines. These are candidate package files, including legacy or conditional
modules, so the count is **not** a count of image-linked unlicensed files.
The exact file lists are in the JSON record. Registration alone does not
prove contributor rights or decide whether a file's code reached the image.

Run from the dossier checkout with the same source commit:

```sh
python3 -B docs/verification/j-crates-2026-12-04/audit_project_scope.py \
  SOURCE_CHECKOUT docs/legal/j10-cargo-candidates.json \
  docs/legal/j10-project-license-scope.json
```

The command exited 0 on 2026-12-04 UTC. **NOT RUN:** source-level module
retention, contributor-rights investigation, or an owner decision about files
outside the explicit register.

## Registry archive identity and original texts

The [registry auditor](audit_registry_archives.py) parsed the six lockfiles at
the source commit, matched every reachable registry package to an upstream
`.crate` archive by its lock checksum, and recorded the SHA-256 of every
root-level `LICENSE*`, `LICENCE*`, `COPYING*` or `NOTICE*` member. The
[result](../../legal/j10-registry-crates.json) has 21 of 21 checksum matches
and 40 original licence-text members. `r-efi` 7.2.0 declares `MIT OR
Apache-2.0 OR LGPL-2.1-or-later` but its archive has no such root-level
member; its README repeats the choice without supplying a complete text.
That text must be obtained from the upstream version and included after the
project owner's D3 choice. The archive SHA and per-member hashes permit an
independent reader to verify provenance without relying on a mutable cache
path.

```sh
python3 -B docs/verification/j-crates-2026-12-04/audit_registry_archives.py \
  SOURCE_CHECKOUT CARGO_CACHE docs/legal/j10-cargo-candidates.json \
  docs/legal/j10-registry-crates.json
```

The command exited 0 on 2026-12-04 UTC. **NOT RUN:** D3 licence selection,
image-linked retention, or inclusion of the original texts in the package.
A deliberately altered `aead-0.6.1.crate` in an isolated cache was rejected
with exit 1 (`expected one archive with lock checksum ...; found 0`).

## Vendored crate changes

The [vendored comparison](audit_vendored.py) uses the `hkdf` and `hmac`
0.13.0 archive checksums returned by the [crates.io version API for
hkdf](https://crates.io/api/v1/crates/hkdf/0.13.0) and
[hmac](https://crates.io/api/v1/crates/hmac/0.13.0), retrieved on 2026-12-04
UTC. Both cached archives matched the primary metadata. The
[per-file result](../../legal/j10-vendored-crates.json) records the archive
VCS commits, modified file hashes, omitted upstream files and local additions.
The two vendored crates retain byte-identical upstream `LICENSE-APACHE` and
`LICENSE-MIT` files. Both change `Cargo.toml`; `hkdf` changes `src/lib.rs`,
and `hmac` changes five source files. The reviewed diffs add zeroization of
temporary key material and conditional `ZeroizeOnDrop` markers. This describes
the change; it is not a security or legal certification. Upstream tests,
fixtures and changelogs are omitted from the vendored directories.

```sh
python3 -B docs/verification/j-crates-2026-12-04/audit_vendored.py \
  SOURCE_CHECKOUT CARGO_CACHE docs/legal/j10-cargo-candidates.json \
  docs/legal/j10-vendored-crates.json
```

The command exited 0 on 2026-12-04 UTC. **NOT RUN:** functional testing of
the local cryptographic patches, an independent security review, or evidence
that each modified source file reached the exact image binaries.

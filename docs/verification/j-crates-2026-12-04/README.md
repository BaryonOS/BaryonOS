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

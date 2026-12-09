# SeaBIOS ACPI DSDT exact rebuild

- Goal: independently regenerate the selected SeaBIOS Debian package's `acpi-dsdt.aml` from the pinned 1.16.3-2 source with the historical `iasl` version and compare it byte for byte with the package AML and the selected ROM.
- Invariant: an exact AML rebuild proves that component's source-to-binary route, not a complete SeaBIOS ROM rebuild or fulfilment of distribution obligations.
- Write set: this new verification directory, `docs/legal/j20-seabios-acpi-rebuild.json`, `docs/legal/j20-seabios-acpi-dsdt.md`, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-seabios-acpi-rebuild.json`.
- Acceptance commands: pinned source/tool audit `--write` and `--check`; wrong source, artifact and compiler-package negatives; JSON/progress/diff checks; privacy scan after commit.
- Evidence limit: the source `.dsc` signature is not verified, the whole ROM is not rebuilt, and package distribution and source-access duties remain unmet in the selected image.

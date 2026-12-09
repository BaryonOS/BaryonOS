# SeaBIOS ACPI DSDT source and firmware inclusion

- Goal: prove whether the selected firmware contains the exact ACPI DSDT AML from the pinned SeaBIOS package and bind it to the upstream LGPL version 2 source path and documented build route.
- Invariant: byte inclusion of package AML in firmware does not by itself prove a fresh DSL-to-AML reproduction, full licence fulfilment, or whole-firmware source coverage.
- Write set: this new verification directory, `docs/legal/j20-seabios-acpi-dsdt.json`, `docs/legal/j20-seabios-acpi-dsdt.md`, `docs/legal/j20-seabios-LGPL-2.0.txt`, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-seabios-acpi.json`.
- Acceptance commands: exact artifact/source/deb/orig/debian-tar audit with `--write` and `--check`, wrong-source/artifact/deb negatives, Python/JSON/progress and diff checks, post-commit privacy scan.
- Evidence limit: `iasl` is unavailable and the Debian package's AML is not independently recompiled from DSL; inclusion is proved as exact package bytes at a unique firmware offset, with source transformation traced through pinned Makefiles and headers.

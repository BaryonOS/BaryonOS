# J-20 embedded-include audit, 2026-12-09

This directory addresses the open item in
[`j20-model-profile.json`](../../legal/j20-model-profile.json): "Arbitrary
compressed, transformed or embedded model data has not been ruled out; inspect
exact linked sections and source asset includes before claiming a zero-model
inventory." Source commit: `7c42143e63d06b5487a0a48542f97f59f6082bb0`, profile
`native-system-materiaal`. Result:
[`j20-embedded-includes.json`](../../legal/j20-embedded-includes.json).

## Method

1. **Source inventory.** [`audit_includes.py`](audit_includes.py) reads the 55
   packages of [`j10-cargo-candidates.json`](../../legal/j10-cargo-candidates.json)
   (32 project, 2 vendored, 21 registry). It reads project and vendored files
   from the Git objects at the source commit. Nested packages are left out
   because each has its own register entry. Registry sources come from the
   cached `.crate` archives, and the script checks each archive's SHA-256
   against the checksum in every `Cargo.lock` the register names. In `.rs`,
   `.S`, `.s` and `.asm` files it finds `include_bytes!`, `include_str!`,
   `include!`, `env!("NOS_*_ELF")` and `.incbin`. Each literal target is
   resolved to its size and SHA-256. Macros are matched across lines, so
   multiline invocations are included; the line number is that of the
   macro name.
2. **Classification.** Each hit is marked as a doc attribute, test/example
   path or code. Registry code hits need a recorded disposition:
   - The `dev` test-vector modules of aead, cipher and digest. The script
     verifies the `#[cfg(feature = "dev")] pub mod dev;` gate. It also verifies
     that no selected `Cargo.toml` requests feature `dev` in a normal or target
     dependency table.
   - The AVX2 fuzz corpus of poly1305 (`src/fuzz.rs`, 9 sites). The script
     verifies the `#[cfg(any(fuzzing, test))] mod fuzz;` gate, so the module
     is not compiled when poly1305 is built as a dependency.
   - The Noto Sans Mono raster glyphs. Their licence record is
     [`j10-copying-noto.md`](../../legal/j10-copying-noto.md).
3. **Published bytes.** The nine selected executables are given with
   `--published`. The script rejects any file whose SHA-256 is not pinned in
   [`j20-linked-symbols.json`](../../legal/j20-linked-symbols.json), and fails
   if any of the nine is missing. For each ELF64 it extracts the allocated
   PROGBITS sections; the PE loader is scanned whole. It then checks three
   things:
   - each of the seven user ELFs occurs exactly once in `kernel.elf`;
   - which executables contain each resolved code asset byte for byte;
   - none of eight model-container signatures appears (GGUF, ggml, safetensors
     header key, ZIP/PyTorch, NumPy, TFLite, HDF5, `onnx`).

## Results

Revision of 2026-12-09: the first version matched macros line by line and
missed the nine multiline `include_bytes!` sites in `poly1305-0.9.1/src/fuzz.rs`
(review finding on #945). They are now inventoried and classified as cfg-gated;
no other result changed.

| Measure | Value |
| --- | --- |
| Packages / hits / code hits | 55 / 187 / 159 |
| Model-format target suffixes or targets ≥ 1 MiB | 0 |
| Unclassified registry hits / unresolved project code hits | 0 / 0 |
| Kernel `env!("NOS_*_ELF")` payload sites | 96 (45 names, profile-gated) |
| Selected user ELFs found exactly once in `kernel.elf` | 7 of 7 |
| Model-container signatures in allocated sections | 0 |
| Project Rust bytes / largest file | 7,407,477 / `ui/graphics/src/atlas.rs` (344,324) |

Project code includes: `boot/loader/src/handoff.S` (330 B, assembled into the
loader), `ui/graphics/assets/open-sans-atlas.rle` (193,017 B; byte-exact in
`materiaal-app` and therefore inside `kernel.elf`),
`ui/graphics/assets/inter-atlas.rle` (228,940 B; not byte-present in any
selected executable) and `ui/prototype/tokens.css` (705 B; not byte-present).
Both atlases are already recorded in [`j20-assets.json`](../../legal/j20-assets.json).
Two Noto regular size-16 tables (basic Latin, Latin-1 supplement) are linked
byte for byte in `native-compositor`. The 112-byte `specials` tables also
match, but a table that small is not a unique identification.

## Commands

| Command | Exit | Evidence |
| --- | --- | --- |
| `python3 -I audit_includes.py --registry <cargo cache> --published <9 files> --write` | 0 | result written |
| same with `--check` | 0 | regeneration identical |
| `--check` with `aead-0.6.1.crate` + 1 byte | 1 | checksum mismatch against `sdk/Cargo.lock` |
| `--check` with an unpinned `kernel.elf` rebuild | 1 | "not a pinned published executable" |
| `python3 -B -m compileall -q` on this directory | 0 | — |

The published executables come from the selected Windows QEMU artifact. Seven
user ELFs were taken from the CI-path rebuild of
[`j-cargo-candidates-2026-12-09`](../j-cargo-candidates-2026-12-09/README.md),
and `kernel.elf` and `BOOTX64.EFI` from local copies. Every file's hash is
asserted, not assumed. Local paths are not part of the evidence.

## Evidence limit

The source step is a static inventory. It does not prove which hits are
compiled. It does not inspect build-script `OUT_DIR` outputs or toolchain
sources (`core`, `alloc`, `compiler_builtins`). The signature scan rules out
the listed container formats only. It does not rule out model weights encoded
as source-level numeric constants or in a format without a signature, and it
does not attribute every remaining byte of the allocated sections. No J-20,
R03, EU-06 or EU-08 criterion is accepted. Human legal audit and D2–D4 remain
open.

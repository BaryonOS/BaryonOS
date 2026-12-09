# Inter atlas on in Materiaal and Rekenmachine: read-only budget, 9 December 2026

Task A-S48-1, part S4 (TYPOGRAPHY.md sections 8–9). The `inter-atlas` feature
of `ui/graphics` is switched on, always, on the dependency lines of
`sdk/examples/materiaal` (through `nieuw-os-materiaal`) and
`sdk/examples/calculator` (through `nieuw-os-graphics`). No new app feature.
`sdk/examples/window-session` is not changed here (its `inter-atlas` line belongs
to the shell owner); it was measured with the feature in a throwaway local
change that was reverted before any commit.

**What this is not.** A read-only budget measurement plus host tests and one
QEMU library run on the x86_64/QEMU/UEFI test profile. No real hardware, no
user test, no visual review. The Inter selection stays the lead's reversible
choice (TYPOGRAPHY.md section 7).

Base commit `31c93fbbf` (main). Built by one AI agent; not an independent
review.

## Read-only bytes per ELF

Each app's `linker.ld` asserts `SIZEOF(.rodata) <= 0x80000` (512 KiB =
524 288 B); `.rodata` is the whole read-only `PT_LOAD` segment in every ELF.
No `linker.ld` or atlas change was needed.

| ELF | Before (Open Sans) | After (Inter) | Delta | Margin to 512 KiB after |
|---|---:|---:|---:|---:|
| `materiaal-app` | 295 452 B | 355 940 B | +60 488 B | 168 348 B |
| `calculator-app` | 284 212 B | 344 700 B | +60 488 B | 179 588 B |
| `window-compositor` (measurement only, not committed) | 290 548 B | 351 036 B | +60 488 B | 173 252 B |
| `window-init` (draws no text) | 768 B | 768 B | 0 | 523 520 B |

Code (`.text`) after, against each app's own RX limit: `materiaal-app`
166 035 B of 180 224 B (176 KiB), `calculator-app` 84 214 B of 131 072 B,
`window-compositor` 99 315 B of 524 288 B.

The +60 488 B equals the atlas difference recorded in
[native-inter-atlas-20261114](../native-inter-atlas-20261114/README.md)
(+60 491 B, within alignment). Raw numbers: [sizes-before.json](sizes-before.json),
[sizes-after.json](sizes-after.json). The ELFs embedded in the
`native-window-session-probe` image built from this change are in
[sizes-probe-image.json](sizes-probe-image.json): `materiaal-app` 355 932 B
(8 B less, from the S8 render change below) and `calculator-app` 344 700 B, so
the image really links Inter; `window-compositor` there is 290 548 B, Open Sans,
as on main.

Commands (repository root, Rust `1.100.0` from `rust-toolchain.toml`):

```sh
# before: on 31c93fbbf; after: with the two dependency lines changed
CARGO_TARGET_DIR=<dir>/t-materiaal      python3 -B sdk/examples/materiaal/build.py       # exit 0, 0
CARGO_TARGET_DIR=<dir>/t-calculator     python3 -B sdk/examples/calculator/build.py      # exit 0, 0
CARGO_TARGET_DIR=<dir>/t-window-session python3 -B sdk/examples/window-session/build.py  # exit 0, 0 (after: throwaway feature line)
python3 -I docs/verification/a-s4-inter-ro-20261209/measure_ro.py \
  materiaal-app=<dir>/t-materiaal/x86_64-unknown-none/release/materiaal-app \
  calculator-app=<dir>/t-calculator/x86_64-unknown-none/release/calculator-app \
  window-compositor=<dir>/t-window-session/x86_64-unknown-none/release/window-compositor \
  window-init=<dir>/t-window-session/x86_64-unknown-none/release/window-init   # exit 0, 0
```

`build.py` passes `--locked`; both `Cargo.lock` files are unchanged.

## Feature unification (host tests)

`ui/native` has `nieuw-os-calculator` and `nieuw-os-window-session` as
dev-dependencies. Because the calculator now enables `inter-atlas`, every
`ui/native` test build links Inter, including the shell code of the
window-session dev-dependency, whose own native ELF still uses Open Sans. The
host oracles `run_window_session.py` generates through `ui/native` tests
therefore render with Inter. The native library leg below passed with that
mismatch; the full native and workspace gates were not run (see the commit
report). Enabling `inter-atlas` for window-session removes the mismatch.

## S8 part 1 in `ui/native/src/render.rs`

- The dock's mint "Lokaal" privacy chip is removed (DESIGN-SYSTEM.md O-P3,
  CONCEPTS.md MF2).
- Visible product name: the desktop overlay's semantic window label and the
  accounts footer read "Baryon OS" instead of "Nieuw OS". Crate names and
  identifiers are unchanged.
- `ui/native/tests/high_contrast.rs::default_source_fingerprints`: all six
  frozen default-pixel hashes changed once (Inter in test builds and the
  removed chip). High-contrast role tests pass unchanged.

## Native run (QEMU, TCG)

`tools/run_window_session.py` accepts only the `native-window-session-probe`
build (it refuses `native-window-session` with "manifest fields that differ:
kernel_feature"). Results on the probe build of this change:

| Run | Result |
|---|---|
| `--smoke-only` | passed; boot and READY snapshots, then a monitor quit (raw QEMU exit 0 by design; not an exit-33 pass) |
| `--library --timeout 900` | passed, `library_gate` true, raw QEMU exit 33, 11 phases, native Materiaal pixels equal to the host oracle in every phase |

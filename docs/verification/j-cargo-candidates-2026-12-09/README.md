# J-20 Cargo candidates: byte attribution, 2026-12-09

This directory resolves the nine Cargo candidates that
[`j20-no-symbol-candidates.json`](../../legal/j20-no-symbol-candidates.json)
left unresolved: block-buffer, cfg-if, cmov, cpufeatures, ctutils,
hybrid-array, inout, nieuw-os-catalog-client and r-efi. Each candidate is
checked against the published bytes of the selected Windows QEMU artifact
(run 47190811676, source `7c42143e63d06b5487a0a48542f97f59f6082bb0`).

## Method

1. **Exact rebuild at the CI path.** [`rebuild.sh`](rebuild.sh) runs
   `tools/build.py --kernel-feature native-system-materiaal` with the checkout
   mounted at the CI path. The map variant reproduces the published
   `kernel.elf`, `keyring-service` and `materiaal-app` byte for byte. lld link
   maps from [`rustc-wrapper.sh`](rustc-wrapper.sh) list every input section
   placed in those exact files.
2. **Line tables on identical code.** The debug variant adds DWARF line tables.
   For `keyring-service`, every loaded section (`.text.entry`, `.text`,
   `.rodata`, `.data`) equals the published file. Each line-table row inside
   the published `.text` range is attributed to the crate that owns its source
   file, with the byte length it covers. The sha2 rows are the positive control.
3. **materiaal-app.** The debug variant's `.text` differs from the published
   file in two bytes (`0x401092a0`, `0x401092a1`). The single
   nieuw-os-catalog-client row is therefore accepted only after the audit has
   found its enclosing function in the exact map and confirmed that the
   function's bytes are identical in both files.
4. **Macro crates.** The locked sources of cfg-if and cpufeatures are checked,
   and the published app binaries are disassembled for `cpuid` and `xgetbv`.
5. **r-efi in the UEFI loader.** No DWARF is available for the PE target. The
   published `BOOTX64.EFI` is searched for the GUID and signature constants
   that the loader takes from r-efi.

## Commands and results

| Command | Exit | Evidence |
|---|---|---|
| `rebuild.sh` with `VARIANT=map` (equivalent draft wrapper; see Not run) | 0 | `kernel.elf` `486a403b…`, `keyring-service` `4bccae8d…`, `materiaal-app` `f60aadf7…` equal the published files |
| `rebuild.sh` with `VARIANT=dbgmap` | 0 | keyring loaded sections identical; materiaal `.text` differs in 2 bytes |
| `uv run --no-project --with pyelftools==0.32 python -I audit.py … --write` | 0 | [`result.json`](result.json) |
| the same command with `--check` | 0 | `ok` |

The audit asserts the published hashes, map-build identity, debug-build
loaded-section identity, the positive controls, the binding of each
catalog-client row to an identical function, zero `cpuid` and `xgetbv`
instructions, the cfg-if and cpufeatures source facts, and the r-efi
constants. It refuses to write home, temporary or scratch paths.

## Classification

| Candidate | Licence (Cargo.toml) | Linked input sections | Published-byte evidence | Classification |
|---|---|---|---|---|
| block-buffer 0.12.1 | MIT OR Apache-2.0 | 0 | 61 rows, 321 bytes in keyring `.text` | bundled (inlined code) |
| cmov 0.5.4 | Apache-2.0 OR MIT | 0 | 4 rows, 55 bytes | bundled (inlined code) |
| ctutils 0.4.7 | Apache-2.0 OR MIT | 0 | 2 rows, 23 bytes | bundled (inlined code) |
| hybrid-array 0.4.15 | MIT OR Apache-2.0 | 0 | 17 rows, 258 bytes | bundled (inlined code) |
| inout 0.2.6 | MIT OR Apache-2.0 | 0 | 87 rows, 1,252 bytes | bundled (inlined code) |
| nieuw-os-catalog-client 0.1.0 | project source (`publish = false`) | 0 | 1 row, 6 bytes of derived `PartialEq` code (`lib.rs` line 16), inside a 258-byte function identical to the published bytes | bundled (inlined code) |
| r-efi 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | no symbols in the 2026-12-04 loader map | loaded-image and simple-file-system GUIDs as two 8-byte immediates each; system-table and runtime-services signatures | bundled (constant values) |
| cfg-if 1.0.5 | MIT OR Apache-2.0 | 0 | no rows; the crate defines only `cfg_if!` (plus a test module) | build-only (macro selection) |
| cpufeatures 0.3.1 | MIT OR Apache-2.0 | 0 | no rows; 0 `cpuid` and 0 `xgetbv` | macro expansion not separable |

cpufeatures: `cpufeatures::new!` is invoked in sha2, chacha20 and poly1305.
On `target_os = "none"` its detection body expands to constant `false`, which
matches the absent CPUID instructions. rustc attributes macro-expanded code to
the invoking crate, so any remaining token code cannot be separated from those
crates. The licence record therefore keeps cpufeatures notices
conservatively.

## Limits

- Line tables attribute inlined code at file granularity. Rows for
  `.rodata` constants and type layouts are not available, and a zero row count
  does not exclude macro-expanded code.
- The materiaal-app debug variant is not byte-identical. Only the function
  containing the catalog-client row is bound to identical bytes; other
  materiaal crates are not classified here.
- r-efi code-level inlining in the PE loader is not determined. The constants
  are standard UEFI values; whether such values carry copyright is a legal
  question that this byte evidence does not settle.
- The whole-ZIP reproduction and the other package files are not checked here.

## Not run

- The committed [`rustc-wrapper.sh`](rustc-wrapper.sh) and
  [`rebuild.sh`](rebuild.sh) are cleaned, functionally equivalent forms of the
  scratch wrapper and scripts that produced the builds. They have not been
  re-executed in this form. Reason: Cargo does not fingerprint wrapper
  contents, so a rerun needs a fresh target directory and two full builds. The
  audit result depends only on the build outputs, which it checks against the
  published hashes.
- No hosted CI job runs this audit; it needs local rebuild outputs.

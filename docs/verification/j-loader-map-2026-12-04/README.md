# J-20 exact loader linker-map audit

**Selected source:** `7c42143e63d06b5487a0a48542f97f59f6082bb0`. **Selected artifact:** Actions artifact `15768601508` from run `47190811676`, outer SHA-256 `d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.

The source build route uses Rust 1.100.0, target `x86_64-unknown-uefi`, feature `framebuffer`, path remaps and the UEFI target's `/Brepro` and `/DEBUG:NONE` linker flags. The [audit](audit.py) adds only `/MAP:` to a `cargo rustc` rebuild in an ignored target directory. The exact PE remains SHA-256 `7605019d8060e46a93c8aaed06f5644c7ec5852f315a4934189f17b2176934d2`, byte-identical to the selected package and the previous independent rebuild. Two different map output locations and two existing target directories yielded identical map SHA-256 `a455a0cf0cdd200f2680222f1088d6efe890f86f8d8c222bd2153cef16eff198`.

The [machine-readable record](../../legal/j20-loader-map.json) captures 34 public-symbol map rows. Two are attributed to `libelf_loader_core` object code: `parse` at virtual address `0000000140005210` and `LoadPlan::segments` at `0000000140006560`. The map has no `r-efi` object row. This establishes retained `elf-loader-core` code in a byte-identical loader rebuild. It does not establish that `r-efi` contributed no types, constants, macros or inlined code.

From the J checkout, with a clean detached `SOURCE_CHECKOUT` at the selected commit and the exact `ARTIFACT_ZIP`, run the direct pinned 1.100.0 binaries:

```sh
python3 -B docs/verification/j-loader-map-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP TARGET_DIR CARGO RUSTC --write
python3 -B docs/verification/j-loader-map-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP TARGET_DIR CARGO RUSTC --check
python3 -B docs/verification/j-no-symbol-candidates-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP CARGO RUSTC --check
```

`TARGET_DIR` must be an ignored target directory under the selected checkout. The map audit `--write` and `--check` exited **0**; the same `--check` with a second existing target directory also exited **0**. The updated no-symbol audit `--write` and `--check` exited **0**, reporting two bundled, one build-only and nine unresolved candidates. Wrong-source and wrong-artifact inputs to the map audit each exited **1** as expected. The no-symbol audit's equivalent negative checks also exited **1**.

**NOT RUN:** the original CI linker map, an instrumented or symbol-rich CI build, instruction-level mapping for `r-efi`, and an identical full kernel/package rebuild. An identical rebuilt PE supports using this map for retained loader object code; it does not prove that the original CI linker selected the same internal object provenance or settle licence duties for type-only dependencies.

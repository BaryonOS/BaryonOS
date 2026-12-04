# J-20 candidates without named symbols

**Rechecked:** 2026-12-04 UTC. The selected source is `7c42143e63d06b5487a0a48542f97f59f6082bb0`; the selected artifact is Actions artifact `15768601508` from run `47190811676`, outer SHA-256 `d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.

The [source-bound record](../../legal/j20-no-symbol-candidates.json) reconciles the twelve candidates marked `none-observed` by the exact-image [symbol screen](../../legal/j20-linked-symbols.json). The audit walks only normal dependencies reachable from each selected Cargo root. Cargo metadata can list unrelated workspace nodes; those nodes do not establish profile reachability.

The exact `BOOTX64.EFI` is the `os-loader` binary root. Its published SHA-256 equals the [independent loader rebuild](../../legal/j20-rebuild-comparison.json), so this record classifies `os-loader` as **bundled** despite its stripped symbol table. The selected kernel enables `native-volume` and `milestone-m6a`, without `milestone-m6b` or `native-smp-legacy`. The active `m5` module is `m3/volume.rs`; all four kernel `block_protocol` references are in the inactive M5/M6 or legacy modules. `block-protocol` is therefore classified **build-only** for this exact profile. This is a source and feature based classification; a published linker map would provide a stronger byte-level check.

The [map-enabled loader rebuild](../j-loader-map-2026-12-04/README.md) retains two `elf-loader-core` object symbols while preserving the exact published PE hash. `elf-loader-core` is therefore also classified **bundled**. Nine candidates remain **unresolved**. The map has no `r-efi` object row, but the loader uses its types; the Materiaal app imports a `nieuw_os_catalog_client` re-export. Those facts do not establish retained or absent bytes after optimization. Seven further no-name registry candidates belong to the keyring normal dependency closure; their direct dependency parents are recorded. No absence conclusion is inferred from missing symbols.

From the J checkout, with a clean detached `SOURCE_CHECKOUT` at the selected source commit and the exact `ARTIFACT_ZIP`, run:

```sh
python3 -B docs/verification/j-no-symbol-candidates-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP CARGO RUSTC --check
```

`CARGO` and `RUSTC` denote the direct installed 1.100.0 executables. The initial `cargo metadata` attempt through the snap launcher exited **46**; direct Cargo without `RUSTC` exited **101** for the same launcher issue. Supplying direct binaries made the source metadata commands exit **0**. The updated audit's `--write` and `--check` both exited **0** and reported `candidates=12 bundled=2 build-only=1 unresolved=9`. A wrong source checkout and an unrelated archive each exited **1** as expected.

**NOT RUN:** the original CI linker map, instruction-level provenance for optimized code, or a fresh complete image build. The existing independent build reproduces the loader but differs in the kernel and seven embedded ELFs. The nine unresolved candidate states and all candidate version-to-byte proofs remain open; this record does not close the J-50 component inventory.

# Source-location effect in the selected native ELF build

**Recorded:** 2026-12-04 UTC. **Source:**
`7c42143e63d06b5487a0a48542f97f59f6082bb0`. Both detached source
checkouts had this HEAD and no tracked edits. Both used the same installed
Rust 1.100.0 compiler, offline locked dependencies, the `native` feature and
the `x86_64-unknown-none` target. Target directories were separate. An earlier
two-target build at location A produced identical kernel and loader hashes;
this experiment changes the source checkout location itself.

The [source-bound record](../../legal/j20-rebuild-path-diagnosis.json) compares
the published `desktop-init` ELF with location A and location B. The three
full ELF hashes differ. The published and A file-backed `PT_LOAD` segments
match; B's segments differ from A's. A targeted `cargo -vv` build in each
checkout exited 0 and showed distinct `-C metadata` values for
`nieuw_os_native_desktop_init` and `desktop_init`. Reusing A's rustflags in
checkout B left B's two metadata values unchanged. This isolates source
location as an observed input to Cargo's crate disambiguation; it does not
identify the cause of every load-segment difference in the seven embedded
programs. The [historical CI job](https://github.com/BaryonOS/BaryonOS/actions/runs/47190811676)
also used distinct checkout and toolchain paths from both local builds.

The targeted build command in each pinned checkout was:

```text
CARGO_TARGET_DIR=TARGET_DIR CARGO_ENCODED_RUSTFLAGS=PINNED_FLAGS \
  cargo +1.100.0 build --offline --locked --release -vv \
  --manifest-path SOURCE_CHECKOUT/sdk/examples/desktop-init/Cargo.toml \
  --features native --bins --target x86_64-unknown-none
```

The original source build wrapper supplies `PINNED_FLAGS`, including the
linker, linker script and two source-path remaps. `cargo -vv` returned exit 0
in both checkouts. Its private raw logs were not committed because they include
local paths. The compact crate metadata and ELF hashes are in the record.
The exact byte comparison is reproducible with:

```text
python3 -B docs/verification/j-repro-path-2026-12-04/compare_location.py \
  PUBLISHED_ELF LOCAL_A_ELF LOCAL_B_ELF
```

That command returns exit 0 for the three observed files; an incorrect input
returns exit 1. The published kernel and whole ZIP remain unreproduced.
Product build changes are outside J's write set while GOLF is active.

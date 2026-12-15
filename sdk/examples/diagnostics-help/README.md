# Diagnostics and help app (FR-A10 step 2)

Native app for "view system information, diagnostics and Dutch help". The
host library holds the state and renders 32x8 surface tiles; `src/main.rs` is
the ring-3 shell for a window-session app slot.

## What it does

- **Help:** five Dutch topics compiled into the binary (`src/help.rs`). They
  need no network, file or service access.
- **Diagnostics:** shows one page of redacted journal records, but only after
  a granted, scoped status source supplied it (`App::load`). Without a source
  it says "Geen diagnosebron toegekend" and shows no status at all. A refusal
  (`App::deny`) clears everything that was shown.
- **Export:** `App::export` produces UTF-8 text of the open help topic or the
  redacted diagnostics page. It writes nothing when the buffer is too small.

## Invariants

1. `Entry` has no field for privileged detail (process identity, executable
   digest, fault context), so neither the screen nor an export can show it.
2. A page holds at most `MAX_ENTRIES` (32) records in strictly ascending
   sequence order; anything else is refused and leaves the state unchanged.
3. A tile is acknowledged only for the current frame, in index order.
4. The native adapter applies an input offer only after the actual INP1 ACK.
   A superseded offer cancels local focus without performing its old action;
   an uncertain or failed ACK leaves the app action uncommitted.
5. Every accepted viewport (at least 320 by 176 logical pixels, at scale 1 or
   2) has visible content above the footer. Compact windows use a shorter
   header, and the topic list follows keyboard selection. Pointer hit targets
   address only visible rows. Open help, diagnostic explanations and granted
   records scroll to their last page with the arrow, Page or Home/End keys.

## Authority

The native shell receives only the calculator slot grants: control, registry,
surface and input. It has no journal, document, volume, key, network, raw-input
or display authority. A journal-read grant and a save portal for export are
separate, reviewed steps.

## Commands

```bash
cargo +1.100.0 test --manifest-path sdk/examples/diagnostics-help/Cargo.toml --locked --target-dir "$PWD/target"
```

```bash
python3 -B sdk/examples/diagnostics-help/build.py
```

The native builder deliberately replaces ambient `RUSTFLAGS` and
`CARGO_ENCODED_RUSTFLAGS` with its pinned scalar ABI/linker flags and path
remaps. Its structured output reports the replaced variable names, never
their values. A caller cannot silently change this app's execution profile.

Native smoke in the calculator slot of the window-session probe (QEMU):

```bash
NOS_FORMAT_APP=diagnostics-help python3 -B tools/build.py --kernel-feature native-window-session-probe
python3 -B tools/run_diagnostics_help.py --smoke
```

The runner compares the slot body with host frames of the same library
(`tests/native_frame.rs`): the help list, then the no-source diagnostics frame
after F6 focus and a real Tab key, then F10 and raw QEMU exit 33. It shows
native delivery of input and pixels, not independent drawing correctness.
The runner invalidates any previous success before source/build validation
and host-frame generation. Setup, QEMU and cleanup errors publish a failing
attempt report; an unsafe or unwritable report destination is a hard error.
The report retains the actual QMP trace, source/build identity and exit code.
Host regressions additionally exercise focus cancellation and peer death
through the real capability and INP1 engines, and compare complete visible
text lines at the minimum viewport at both scales. They do not prove native
small-window resizing or physical input-device behavior.
The added test dependency is the repository's existing `capability-core`,
under the same project licence; it changes no native grants or external
dependency versions. `Cargo.lock` records that host-test-only dependency.

## Not yet done

The app runs in place of the calculator, not in a slot of its own (K's app-slot
work). No native journal source, no export destination, no high-contrast mode
and no human UI test.

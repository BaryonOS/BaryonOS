# U03 native read-only refusal, local run (2 December 2026)

Scope: roadmap-golf boxes U03-1 (native refusal run) and U03-3 (unchanged-disk
oracle with cold reopen), #667. `record.json` is a sanitised summary of one local run on a
developer host with KVM acceleration. It is **not** hosted CI evidence (that is
box U03-4), **not** a human trial and **not** acceptance of U03.

## What the run shows

- The `test-window-session-readonly` kernel profile boots a copy of the disk
  written by the writable library walkthrough of the same source.
- Real keystrokes try to organize the document into a new collection and to
  save an edit. Both are refused by the volume service. The app shows the
  specific deny copy, compared with complete host-rendered app images at every
  step (six phases).
- The kernel's live service words read back at shutdown: `READ_ONLY=1`,
  `REJECTED=2` (exactly the two attempts), `COMMITS=0`, `UNKNOWN=0`,
  `UNCERTAIN=0`, block `WRITES=0` and `FLUSHES=0`.
- The stopped disk image is byte-identical to the parent's (SHA-256 recorded), and the
  independent disk decoder accepts it with the original revision.
- The existing cold-reopen gate booted a fresh VM on a verified copy of that same
  parent image (four phases, raw QEMU exit 33). Because the refusal run left the
  bytes identical, that is the cold reopen of the post-refusal image. `record.json`
  checks the five hash equalities.
- A negative control that makes the whole profile writable fails at the first
  refusal phase. The mutation was reconstructed from the earlier recorded
  description, because the original mutated file was not preserved, and was rerun
  at 12:35–12:37 UTC on source commit `a45e82e565a5e241180513e6cb74ac75274d2c64`.

The three passing runs in `record.json` were executed between 12:38 and 12:40 UTC
on 2 December 2026 from source commit `a4ee36d7e1d84bb60f4821cae20fd84a5eaf77fb`
(`source_sha256` in `record.json`). The fingerprint covers `sdk/` but not
`docs/` or the root `README.md`; a later change under a fingerprinted path
requires a new run.

## Reproduction

1. `python3 -B tools/build.py --kernel-feature native-window-session-probe`
2. `python3 -B tools/run_window_session.py --library --timeout 1800 --bios-rom <bios> --vga-rom <vga>` and note the run directory.
3. In a second build directory (`NOS_BUILD_DIR`, `NOS_TARGET_DIR`, `CARGO_TARGET_DIR` inside the checkout):
   `python3 -B tools/build.py --kernel-feature test-window-session-readonly`
4. `python3 -B tools/run_window_session.py --readonly --readonly-parent <run directory from step 2> --timeout 1800 --bios-rom <bios> --vga-rom <vga>`

5. In the first build directory: `python3 -B tools/run_window_session.py --library --library-cold-parent <run directory from step 2> --timeout 1800 --bios-rom <bios> --vga-rom <vga>`, then compare the volume hashes.

`NOS_QEMU_MACHINE=pc-q35-8.2` and the OVMF variables as in
`.github/workflows/native-window-session.yml`. The recorded run used
`NOS_QEMU_ACCEL=kvm`; the hosted gate uses TCG.

## Not claimed

Hosted run, human understanding (U06), account authentication, physical
hardware, a full `native_gate`, and other volume operations (restore, rename
only).

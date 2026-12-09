# SeaBIOS LZMA inclusion check

## Goal

Determine whether the pinned SeaBIOS QEMU build route retains the
dual LGPL/CPL LZMA decoder in its linked ROM, and identify what this proves
about the selected published ROM.

## Invariant

Do not classify an embedded component as absent from the published ROM on
the basis of a different binary. Keep the whole-image distribution judgement
and D2 owner decision open.

## Write set

Only this new verification directory, `docs/legal/j20-seabios-lzma.md`,
`docs/handoffs/J/CURRENT.md`, and the dated J assessment.

## Acceptance commands

Run the evidence script against the pinned source extraction, exact Debian
package ROM, and disposable rebuilt ROM. Check the expected hashes, QEMU
configuration, source call sites, object symbols, linked symbols, and full ROM
comparison. Run `python3 -B tools/progress.py --check`, a JSON parse check,
`git diff --check`, and `python3 -B tools/privacy_diff_scan.py`.

## Evidence limit

The host compiler and linker differ from the toolchain embedded in the
published ROM. A nonidentical rebuild cannot prove which LZMA instructions
or licence obligations occur in the published binary. This check is not an
independent final-dossier verification or a distribution approval.

# U03 native rename-then-save refusal, local run (3 December 2026)

Scope: roadmap-golf box U03-1 (native refusal run), the remaining item after #702: a
rename followed by a save under the read-only grant, #667. `record.json` is a sanitised
summary of one local run on a developer host with KVM acceleration. It is **not**
hosted CI evidence (box U03-4), **not** a human trial and **not** acceptance of U03.

## What the run shows

- The `test-window-session-readonly` profile boots a verified copy of the disk written
  by the writable library walkthrough of the same source (as in
  `docs/verification/u03-readonly-refusal-20261202/`).
- After the refused organize and the refused content save, real keystrokes rename the
  opened document (F2). The rename changes only the draft: the service count stays at
  two. A save of the renamed draft is refused by the volume service with the specific
  deny copy, and a rename back makes the draft clean so the app can quit. Every step is
  compared with a complete host-rendered app image (nine phases).
- The kernel's live service words at shutdown: `READ_ONLY=1`, `REJECTED=3` (organize,
  content save, rename-then-save), `COMMITS=0`, `UNKNOWN=0`, `UNCERTAIN=0`, block
  `WRITES=0` and `FLUSHES=0`.
- The stopped disk image is byte-identical to the parent's, and the cold-reopen gate on
  that parent image passed; `record.json` checks the hash equalities.

Run window: 2026-12-03 12:35:09Z to 12:36:25Z (`date -u`), at the merge commit `af43d3cb`
(main `47714c1a` with #702 landed as `b774f619`). Every frame hash, every host-image hash
and the stopped disk image equal those of the earlier run at `8727d8fc` before the merge.

## Reproduction

As in `docs/verification/u03-readonly-refusal-20261202/README.md`, steps 1–5, at the
source commit in `record.json`.

## Not claimed

Hosted run (U03-4), human understanding (U06), account authentication, physical
hardware, a full `native_gate`, and restore refusal.

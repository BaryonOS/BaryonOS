# U03 native writable rename, local run (3 December 2026)

Scope: roadmap-golf box U03 (#667), the writable rename item agreed with the guard as
option (a). Before this change, the writable walkthrough named a new document but never
renamed a saved one. `record.json` is a sanitised summary of one local run on a
developer host with KVM acceleration. It is **not** hosted CI evidence, **not** a human
trial and **not** acceptance of U03.

## What the run shows

- **Writable leg** (`native-window-session-probe`, eleven phases):
  - After `library-opened`, real keystrokes rename the saved document (F2 to
    `Reisverslag`) and save it (Ctrl+S). The phase `library-renamed-saved` waits for
    the third save acknowledgement.
  - Every phase is compared with a complete host-rendered app image.
- **Stopped-disk oracle**, computed by the independent decoder:
  - The current version is revision 5, named `Reisverslag`, with the original bytes.
  - History holds the restored revision 4 and the edited revision 3, both still named
    `Reisnotities`.
  - The volume generation is 6 and the clocks are `[6, 0]`.
  - The writable probe does not print the volume `COMMITS` word. The native commit is
    therefore shown by the save acknowledgement and this stopped-disk revision. The
    host fixture asserts that the service commit counter rises by exactly one.
- **Cold reopen** (four phases): a fresh VM on a verified copy of that image lists,
  searches, opens and shows history under the new name. The disk stays unchanged.
- **Read-only leg** (nine phases): the same image is booted read-only.
  - Kernel words: `READ_ONLY=1`, `REJECTED=3`, `COMMITS=0`, zero block writes and
    zero flushes.
  - The rename-back now restores `Reisverslag`.
  - The stopped disk is byte-identical to the parent.

Run window: 2026-12-03 19:49:54Z to 19:51:13Z (`date -u`) at commit `4edf7ce0`
(main `26f932fa` plus this change). Every inline assertion of the
`native-window-session.yml` library leg ran with the new writable count of 11, and the
tracked tree stayed clean.

## Reproduction

Run the three library steps of `.github/workflows/native-window-session.yml` (write,
cold, read-only) at the source commit in `record.json`, with `NOS_QEMU_ACCEL=kvm`.

## Not claimed

The hosted merge_group run, human understanding (U06), physical hardware and a full
`native_gate`.

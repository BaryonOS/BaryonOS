# U03 acceptance pack (3 December 2026)

Scope: roadmap-golf box U03-6, #667. This pack maps every element of the U03
acceptance text to the evidence that covers it, so the PR guard can decide on formal
acceptance. It adds no new run and copies no hashes: the hosted facts (landed commit,
run and job IDs, image, artifact and disk hashes, raw exits) are in CI's receipt
[`docs/verification/golf-receipts-20261203/golf-1-u03.json`](../golf-receipts-20261203/golf-1-u03.json),
added by #845 (landed as `8dc1f0f2`). The writable rename leg added by #848 is
newer than that receipt; its run is cited directly below. This pack does not
accept U03 and does not change the score.

## Hosted run referenced

#719 landed as `1f625139` on `main`; its merge_group runs passed: CI 47180597068,
Native window session 47180597482 and Native display and input 47180597573. Run
47180597482 executed three legs of `native-window-session.yml` (matrix mode `library`)
at `1f625139`, each with raw QEMU exit 33:

| Leg | Kernel feature | Phases |
|---|---|---|
| write | `native-window-session-probe` | `library-empty`, `library-named-draft`, `library-saved`, `library-organized`, `library-edited`, `library-revision-saved`, `library-history`, `library-restored`, `library-search`, `library-opened` |
| cold reopen | `native-window-session-probe` | `library-cold-list`, `library-cold-search`, `library-cold-opened`, `library-cold-history` |
| read-only | `test-window-session-readonly` | `readonly-list`, `readonly-opened`, `readonly-organize-denied`, `readonly-edited`, `readonly-save-denied`, `readonly-restored`, `readonly-renamed`, `readonly-rename-save-denied`, `readonly-rename-restored` |

Every phase passes only when the native frame equals the complete host-rendered app
image of the real controller for that step (`tools/window_library.py`); the gate fields
`library_gate` and `readonly_gate` are true in the hosted reports. U read the write and
read-only reports of run 47180597482 on 3 December 2026 (UTC); the write and read-only
phase names above are taken from them, the cold-reopen names from `PHASES` in
`tools/window_library.py` and the receipt's phase count.

## Mapping

Evidence levels: **H** hosted native run at `1f625139` (above); **L** local KVM run
(development evidence); **T** host test or host fixture. The evidence level for
"understandable" is native and verification evidence, decided by
ADR-USER-RESEARCH-END-20261203 (#817, `cb05c013`, box U03-5).

| Acceptance element | Evidence | Level |
|---|---|---|
| Open real native documents | `library-opened`, `library-cold-opened` (fresh VM on the stopped disk), `readonly-opened` | H |
| Edit | `library-edited`, `library-revision-saved` (a second revision is committed) | H |
| Rename | A new document is named (`library-named-draft`), saved (`library-saved`) and listed by that name after a cold reopen. An already saved document is renamed in a writable session (`library-renamed-saved`, F2 → `Reisverslag`, Ctrl+S, #848) and that name survives the cold reopen (commit mapping below). Under the read-only grant the same rename-then-save is refused (`readonly-renamed`, `readonly-rename-save-denied`). | H (#848: run 47194241814 at `849ff6de`); T (`services/volume/tests/service.rs` `delete_rename_and_tombstones`) |
| Organize | `library-organized` (document moved into a collection), still in that collection after `library-cold-list` and `library-cold-search` | H |
| Permissions correct | Read-only grant: the volume service refuses organize, content save and rename-then-save (`REJECTED=3`, `COMMITS=0`, `UNKNOWN=0`, `UNCERTAIN=0`) | H |
| Specific denial copy | `readonly-organize-denied`, `readonly-save-denied`, `readonly-rename-save-denied` match host images that carry the deny copy of #684; `sr07_deny_has_specific_copy` (`ui/native/tests/recovery_matrix.rs`) also checks that the deny copy differs from the read-only mode copy, at 100 % and 200 % | H; T |
| Visible permission and read-only state | Host only. In the hosted read-only leg the app runs in `EditMode::ReadWrite` against a read-only service, so the read-only state is shown only after a refusal, through the deny copy (rows above). The visible read-only mode (`EditMode::ReadOnly`, chosen by Materiaal from `config.read_only`) is checked by `read_only_text_editor_reports_read_only_and_offers_no_value_action` (`ui/native/tests/accessibility_semantics.rs`). See the stated limit below. | T |
| History correct and understandable | `library-history`, `library-restored`, `library-cold-history`; History reading order fixed by #483 (`history_dialog_semantic_order_is_reading_order`) | H; T |
| Location correct and understandable | `library-organized`, `library-search`, `library-cold-list`, `library-cold-search` (collection and search survive a cold reopen) | H |
| Refusals leave stored data unchanged | Read-only leg: block `WRITES=0` and `FLUSHES=0`; the stopped read-only disk, the parent disk and the write leg's disk have the same hash, the first two computed independently by the workflow (receipt `hashes.images`, `results.cases`) | H |
| Refusal oracle can fail | Negative control (whole profile writable) fails at the first refusal phase: `docs/verification/u03-readonly-refusal-20261202/` | L |

## Writable rename (#848) and commit mapping

#848 landed as `849ff6de`. Its merge_group run 47194241814 of
`native-window-session.yml` (job 144567899717, matrix mode `library`, at `849ff6de`)
ran the write leg with 11 phases (the 10 above plus `library-renamed-saved`, after
`library-opened`), the cold reopen with 4 and the read-only leg with 9, each with
raw QEMU exit 33 and its gate field true. The read-only leg again reported
`READ_ONLY=1`, `REJECTED=3`, `COMMITS=0`, `WRITES=0` and `FLUSHES=0`, and the read-only,
parent and cold-reopen disks had the write leg's hash. U read these facts from the job
log on 3 December 2026 (UTC).

The writable probe prints no `WINDOW:VOLUME:COMMITS` line. The PR guard accepted
(3 December 2026, 19:56 UTC) the following evidence in its place, each element
produced by the same run:

| Commit evidence | Observed | What it shows |
|---|---|---|
| Save acknowledgement | `library-renamed-saved` passes only at `SAVE_ACKS=3`; the write leg's evidence shows `WINDOW:MATERIAL:SAVE_ACKS` = 3, and the third acknowledgement is the rename save | The volume service acknowledged the rename save |
| Stopped disk, read by the write leg's disk oracle | Revisions `[5 Reisverslag, 4 Reisnotities, 3 Reisnotities]`, generation 6; the write leg's `library_gate` is true only if this oracle matches | Revision 5 with the new name was committed to the block device |
| Cold reopen on that disk in a fresh VM | `library-cold-list`, `library-cold-search`, `library-cold-opened` and `library-cold-history` match host images under the name `Reisverslag` | The committed name is what a new session reads back |
| Host fixture | The service commit counter rises by exactly one for the rename save | One commit per save, at level T |

The disk oracle values were derived from `services/volume` before the run and are
checked by `tools/window_library.py`; a mismatch fails the leg. Local KVM development
evidence for the same three legs: `docs/verification/u03-writable-rename-20261203/`.

## Register lines in `docs/progress.json` (`delivery_review`, U03)

1. *Open, edit, rename and organize real native documents* (implemented, native):
   re-run hosted at `1f625139`; the writable rename of a saved document is native since
   #848 (`849ff6de`, commit mapping above). Covered.
2. *Show and enforce correct understandable document permissions* (partial, still
   open): the hosted refusal run is delivered (run 47180597482 for #719, repeated by
   #848's run 47194241814). Open: the visible read-only mode before an action (stated
   limit below) belongs to this line; its native evidence follows decision (a') of G
   (#585).
3. *Keep history and location correct and understandable* (partial): its remaining
   items are compact History and collection-name controls, which the register itself
   assigns to #630 under U05, and the pixel-and-script evidence level, settled by
   ADR-USER-RESEARCH-END-20261203. The U03 runs use the 1280 × 720 viewport at scale 1.
   Whether the compact controls block U03 is for the PR guard to decide.

## Stated limits

- **Rename commit evidence:** the writable rename is shown committed through the
  stand-in above (acknowledgement, stopped disk, cold reopen), not through a
  `WINDOW:VOLUME:COMMITS` count.
- **Visible read-only state before an action:** no native phase shows the document
  in read-only mode before a refused action; the hosted leg tests service-side
  refusal with a writable client, and the read-only mode is covered by a host test.
- The negative control ran locally (KVM), not hosted.

## Not claimed

Human understanding (measured once in U06), physical hardware, account
authentication, restore refusal under the read-only grant, compact-width layouts,
bit-reproducible builds (CI-3), and a full `native_gate`.

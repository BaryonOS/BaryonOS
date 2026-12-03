# U03 acceptance pack (3 December 2026)

Scope: roadmap-golf box U03-6, #667. This pack maps every element of the U03
acceptance text to the evidence that covers it, so the PR guard can decide on formal
acceptance. It adds no new run and copies no hashes: the hosted facts (landed commit,
run and job IDs, image, artifact and disk hashes, raw exits) are in CI's receipt
[`docs/verification/golf-receipts-20261203/golf-1-u03.json`](../golf-receipts-20261203/golf-1-u03.json),
added by #845 (head `dfcef4e5`, R GO at 19:34 UTC, not yet merged). This pack
does not accept U03 and does not change the score.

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
| Rename | A new document is named (`library-named-draft`), saved (`library-saved`) and listed by that name after a cold reopen (`library-cold-list`; the write leg's disk oracle reads the name back from the stopped disk). Renaming an opened document (F2) changes the draft, and its save reaches the service (`readonly-renamed`, `readonly-rename-save-denied`, refused under the read-only grant). See the stated limit below. | H; T (`services/volume/tests/service.rs` `delete_rename_and_tombstones`) |
| Organize | `library-organized` (document moved into a collection), still in that collection after `library-cold-list` and `library-cold-search` | H |
| Permissions correct | Read-only grant: the volume service refuses organize, content save and rename-then-save (`REJECTED=3`, `COMMITS=0`, `UNKNOWN=0`, `UNCERTAIN=0`) | H |
| Specific denial copy | `readonly-organize-denied`, `readonly-save-denied`, `readonly-rename-save-denied` match host images that carry the deny copy of #684; `sr07_deny_has_specific_copy` (`ui/native/tests/recovery_matrix.rs`) also checks that the deny copy differs from the read-only mode copy, at 100 % and 200 % | H; T |
| Visible permission and read-only state | Host only. In the hosted read-only leg the app runs in `EditMode::ReadWrite` against a read-only service, so the read-only state is shown only after a refusal, through the deny copy (rows above). The visible read-only mode (`EditMode::ReadOnly`, chosen by Materiaal from `config.read_only`) is checked by `read_only_text_editor_reports_read_only_and_offers_no_value_action` (`ui/native/tests/accessibility_semantics.rs`). See the stated limit below. | T |
| History correct and understandable | `library-history`, `library-restored`, `library-cold-history`; History reading order fixed by #483 (`history_dialog_semantic_order_is_reading_order`) | H; T |
| Location correct and understandable | `library-organized`, `library-search`, `library-cold-list`, `library-cold-search` (collection and search survive a cold reopen) | H |
| Refusals leave stored data unchanged | Read-only leg: block `WRITES=0` and `FLUSHES=0`; the stopped read-only disk, the parent disk and the write leg's disk have the same hash, the first two computed independently by the workflow (receipt `hashes.images`, `results.cases`) | H |
| Refusal oracle can fail | Negative control (whole profile writable) fails at the first refusal phase: `docs/verification/u03-readonly-refusal-20261202/` | L |

## Register lines in `docs/progress.json` (`delivery_review`, U03)

1. *Open, edit, rename and organize real native documents* (implemented, native):
   re-run hosted at `1f625139`; covered, with the rename limit below.
2. *Show and enforce correct understandable document permissions* (partial): its only
   remaining item was the hosted run (CI, #719). Closed by run 47180597482.
3. *Keep history and location correct and understandable* (partial): its remaining
   items are compact History and collection-name controls, which the register itself
   assigns to #630 under U05, and the pixel-and-script evidence level, settled by
   ADR-USER-RESEARCH-END-20261203. The U03 runs use the 1280 × 720 viewport at scale 1.
   Whether the compact controls block U03 is for the PR guard to decide.

## Stated limits

- **Rename of a saved document in a writable session:** no native phase renames an
  already saved document, saves it and reopens it cold. Native evidence covers naming a
  new document with persistence across a cold reopen, and the rename-then-save path up
  to the service under the read-only grant; the committed rename of an existing object
  is covered by the volume service host test only.
- **Visible read-only state before an action:** no native phase shows the document
  in read-only mode before a refused action; the hosted leg tests service-side
  refusal with a writable client, and the read-only mode is covered by a host test.
- The receipt is in an unmerged pull request (#845). If its head changes, the reference above
  follows the merged file.
- The negative control ran locally (KVM), not hosted.

## Not claimed

Human understanding (measured once in U06), physical hardware, account
authentication, restore refusal under the read-only grant, compact-width layouts,
bit-reproducible builds (CI-3), and a full `native_gate`.

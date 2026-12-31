<a id="native-materiaal-naam-collectie-en-geschiedenis"></a>

# Native Materiaal: name, collection and history

Baseline `159ad799d2a94fb6542d60e26ed8bbd22bdbd752`, 2 November 2026.
Implementation for U03; the criterion remains open until native acceptance.
The existing session/privacy/storage contract remains authoritative.

<a id="integratie-stack130"></a>

### STACK130 integration

The later library and PR127-retention share `Layout::for_screen` for
rendering, pointer handling, navigation, caret scrolling and damage. In narrow
windows, the library toolbar moves the editor field; damage must not use the
earlier position from `Layout::new`. The same proportional text metrics
determine both the old and new affected rows, including soft-wrap affinity.
The journal is retained until the entire current frame is acknowledged.
Exact pixel comparison, negative partial-supersede tests and the existing
minimum reduction of 90% in SUR messages remain mandatory without change.
This is a source integration; native runtime acceptance remains separate.

<a id="gebruikersroute-en-visuele-regels"></a>

## User journey and visual rules

Materiaal remains an object with its own content, name and revisions. The library
shows actual local documents, a search field and the four bounded collections
supported by the service. A fresh disk shows a useful empty state.
Sample content is not presented as personal work.

The document window is to use proportional text with one layout for text,
selection, caret, wrapping, pointer handling and vertical navigation. The title,
local location, save status, permissions and history are to occupy fixed, recognizable
positions. Neutral surfaces, a restrained hierarchy and existing system
typography follow QUIET-SESSION-SPEC; no new palette, card grid or decorative
animations. UTF-8 bytes never change to make the display fit. Full shaping,
IME and a native screen reader remain separately unproven.

- F2 edits the name; Enter changes the draft, Ctrl+S explicitly saves.
- Ctrl+F searches locally by name; Escape leaves the field without losing the draft.
- Ctrl+G opens organization and collection management; a persistent change may
  be shown as successful only after a confirmed service operation.
- Alt+H opens history. Restore reads an existing version and creates
  a new revision; it does not replace evidence of the previous revision.
  The chosen version is first compared with the current text; see
  [Comparison before restore](#comparison-before-restore).

## Comparison before restore

Added on 22 December 2026 for Horizon 1.2. The history screen shows the current
text and the chosen earlier version beside each other, so that a restore is
decided on what it changes. `ui/native/src/compare.rs` compares the two texts
line by line and lays the result out in pages of at most twelve visual lines.

- The differences come first, each under a caption that names the line and the
  kind of difference: changed, only spaces or line ends, only in the current
  text, or only in the proposed text. The whole text follows in reading order.
  Both texts are covered completely; the earlier preview stopped after 2048
  bytes.
- A restore brings back the name with the text, so a different name is the
  first difference (`DocumentSession::history_name`). The volume names only the
  versions that follow the current one without a gap in the revisions. For a
  version behind a gap, which a restore can leave, the screen says that the name
  is not known.
- Below an inner width of 496 logical pixels, or when fewer than three lines
  fit, the two columns are stacked, with "Current" and "Proposed" where a side
  begins and at the top of a page that continues it. Both layouts show the same
  lines and captions in the same order.
- PgUp and PgDn page through the comparison. Two buttons beside the title do
  the same for a pointer; they are in the Tab order and in the semantic tree.
  Each caption, each side of a line, the revision on each side and the place in
  the comparison is a semantic node, so a difference is never carried by colour
  or position alone. The button of the chosen version carries its revision.
- Restore is available only while a version is shown, and it restores that
  version. The storage layer records which version it read last
  (`DocumentSession::viewed_history`); without one, the app refuses a restore.
- A file that changed after the comparison is not restored. The app loads the
  file as it is now, selects the same earlier version by its revision,
  compares again and says so. Restore stays off until the person chooses a
  version again, so a double click restores nothing unseen. When that version
  is no longer kept, the app says so and proposes no other version.
- Selecting another version or leaving the screen erases the earlier text from
  the staging buffer.

Limits: the comparison works on whole lines. It finds the place where the texts
meet again within 32 lines on each side, and further away up to 64 times in one
comparison; after that a longer added or removed block shows as changed lines.
The smallest window, 320 by 240 logical pixels, shows one line per page. Paging
is not announced to a screen reader. For a protected file the screen does not
show the name of the earlier version, and the system asks before that version
comes back. The volume keeps two earlier versions; a window lower than 360
logical pixels states this only in the semantic tree.

Native evidence: `tools/run_materiaal_probe.py --case versions` continues the
disk of a passing `normal` run with real keys. It saves a changed text and then
the first text again, opens history, restores the earlier version, opens
history once more and restores again. The harness checks the screen, the
unsaved state and the text after every step from the serial snapshots, and then
reads the disk image. A restore is a new revision; it takes the restored
version out of the history and puts the replaced one in. After two restores the
image therefore holds the first text as revision 5, the changed text as
revision 4 and the first text of revision 1. The hosted workflow runs the
`normal` case only; the `versions` case is a local run until the workflow
includes it. It does not show the comparison to a person, and it is no
accessibility or hardware evidence.

## Choice after a save conflict

Added on 23 December 2026 for Horizon 1.2. When the stored file changed after it
was opened, the volume service refuses the save. The app then asks which version
stays, with both texts beside each other: the unsaved draft and what is stored
now. The pages, captions, narrow layout and semantic nodes are those of the
comparison before a restore.

| Choice | Result |
|---|---|
| Keep both | The draft becomes a new file with "(copy)" in its name; the stored file stays as it is. |
| Keep mine | The draft is saved over the version that is shown. The stored version moves to the history. |
| Use stored | The draft is dropped for good; the stored text opens. The screen says so before the choice. |
| Back | Nothing changes. The draft stays open and unsaved. |

- Back has the first focus, so Enter by accident decides nothing. The first
  click after the question opened is ignored where the pointer already was,
  because it can be the second half of a double click. Use stored drops the
  draft, so there the pointer has to move first, however often it is clicked.
- Each choice carries its result as a description in the semantic tree.
- Every choice applies to the version that was shown. When the file changed
  again in the meantime, the service refuses once more and the app asks again
  with the new text.
- After Back, the button in the place of Save says Choose and opens the question
  again. It does not say Save, because the service refuses a save (UX-SR06).
- When the stored file is gone, is no text or is too large to show, only Keep
  both and Back are available.
- A save on the way to closing the app does not close it: the question comes
  first, and the app stays open after the answer.

Limits: a protected file keeps the earlier message and has no choice yet. In
the present system only Files writes these documents, so a person meets the
question when a second writer, such as synchronisation, exists.

Native evidence: `tools/run_materiaal_probe.py --case conflict` on a build made
with `NOS_TEST_SAVE_CONFLICT=1`. In that build a second session inside the
probe app saves another text over the open file; it stands in for a second
writer, and the release app does not contain it. The harness types with real
keys, sees the question and chooses Keep mine. It then takes the change back and
saves as usual. The disk image holds the last save as revision 4, the kept draft
as revision 3 and the text of the second session as revision 2. The case passed
in the virtual machine on 23 December 2026. The other choices are covered by
host tests only. The case is a local run; the hosted job runs `normal` only.

<a id="dienstgrens"></a>

## Service boundary

No new storage format, kernel permission or IPC ABI is introduced. The existing
volume-v7 service enforces domain, object, expected revision and read-only
permissions. SDK wrappers reject mutation during saving, in dirty/conflict/uncertain
states and on an incorrect revision. Each published mutation is sent at most once.
An uncertain outcome closes the connection; the UI must not retry blindly
or display success. A confirmed restore followed by a failed reread is reported
separately and must not save the old draft as the new current content.

<a id="acceptatie"></a>

## Acceptance

Host tests check text metrics, UTF-8 boundaries, pointer/caret, scale, focus,
stale actions, read-only, dirty, conflict, timeout and uncertain mutations.
Native QMP performs creation, typing, renaming, saving, organization, search,
opening, history and restore on a new disposable disk. Entire assigned app images
are compared exactly using the same Rust renderer, without masks.
The existing independent disk decoder then checks actual bytes,
name, collection, revisions, history and canaries. A second fresh VM
on a verified copy of only that test image demonstrates cold
reopening; reading must leave the disk unchanged.

The writable walkthrough ends with a rename of the saved, reopened document
(F2 to `Reisverslag`, then Ctrl+S, phase `library-renamed-saved`, three save
acknowledgements). The disk decoder then requires the renamed save as the
current version (revision 5) with the original bytes, and the restored revision 4
and the edited revision 3 in history under the old name `Reisnotities`. The cold
reopen finds and opens the document under its new name. The writable probe does
not print the volume `COMMITS` word, so the native commit is shown by the save
acknowledgement and the stopped-disk revision; the host fixture asserts that the
service commit counter rises by one.

### Read-only refusal gate (U03-T3 part 2)

A separate part gate boots a verified copy of the library image on the
`test-window-session-readonly` build, whose volume service and block grant are
read-only (`tools/run_window_session.py --readonly --readonly-parent <writable
library run directory>`). The parent run must come from the same source with the
writable probe build, in any build directory of the checkout. Real keystrokes
open the document, try to organize it into a new collection (refused), edit the
draft and try to save it (refused), then type the original text back. They then
rename the document (F2), which changes only the draft, and try to save the
renamed draft (refused), then rename it back to `Reisverslag` so the draft is clean and the app
can quit. Every step is compared with a complete host-rendered app image, and the
status line shows the specific deny copy (`Geen toestemming voor dit document.
Er is niets gewijzigd.`). After shutdown the runner requires, from the kernel's
live service words, `READ_ONLY=1`, exactly three `REJECTED` requests (one refused
organize, one refused content save and one refused rename-then-save), zero `COMMITS`, `UNKNOWN` and `UNCERTAIN`, and
zero block writes and flushes. The host fixture pins the service count per step:
the rename alone adds no rejection and each refused save adds exactly one. It also hashes the stopped disk image against the
parent's bytes. Because the image is then byte-identical, the existing cold-reopen
gate on the parent is the cold reopen of the post-refusal image; a future hosted job
is to run it after this gate and compare the volume hashes. The gate is not a full native gate (`native_gate` stays false).
A negative control that makes the whole profile writable fails at the first
refusal phase. Hosted CI currently only compiles this profile and does not run this
sequence or the cold reopen; the hosted run job is a separate step (U03-4, CI).
No human trial or account authentication is claimed.

The existing complete clipboard/compositor recovery gate remains separately
mandatory. New host images do not replace native execution, a human task trial,
account authentication or hardware evidence. Score and evidence are reassessed
only after those checks.

<a id="gemeten-native-codebudget"></a>

## Measured native code budget

Byte counts below retain the original period as a thousands separator.

The first linked library version measured 131.177 bytes of RX code in the actual
scalar linker map: 105 bytes above the earlier 128-KiB demo budget, after which
the budget became 144 KiB. A separate `opt-level=z` experiment also exceeded
that earlier budget; thin LTO is not usable with the pinned
prebuilt-core/code-model combination. Both failed experiments remain
diagnostic evidence, not accepted binaries.

The Veld version measured exactly 157.161 bytes of RX code (39 pages),
9.705 bytes above 144 KiB, after which the budget became 160 KiB. The SUR1
reply-wait version (R02, 26 November 2026) measures 164.355 bytes (41 pages),
515 bytes above 160 KiB, against 163.507 bytes on `main` at that time. On the
project owner's decision the app-specific linker script therefore reserves
a fixed **176 KiB RX** from the same address `0x400f0000`. Read-only remains
512 KiB; data/BSS remains 256 KiB;
the three 64-KiB document buffers, entry/startup ABI, stack/guards and kernel quotas
remain unchanged. No W+X, capability, device or kernel ABI expansion is introduced.
The actual ELF is checked again with the same kernel parser for all five segments,
non-overlap, permissions and total frame quotas. This does not justify ignoring
unexpected further growth or failed native acceptance.

On 23 December 2026 the limits became **192 KiB RX** from `0x40130000` and 512 KiB
data/BSS, for the reader of the language file. The product with this reader and its
five apps leaves 45,120 of 65,536 frames free ten seconds after the start (QEMU, 256 MiB). The tables of
the reader take 200 KB in each of five processes: Files, Calculator, Photos,
Diagnostics and the compositor. Since 30 December 2026 a text is read from the language
file each time and the tables are gone (issue #1733). The data limit is 256 KiB again,
the RX code starts at `0x400f0000`, and Files uses 211,592 bytes of data/BSS.
How the kernel gives the file to the apps is in
[ADR-LANGUAGE-FILE-20261223](../decisions/ADR-LANGUAGE-FILE-20261223.md).

Keeping unsaved text (issue #2258, 30 December 2026) left the RX limit at 192 KiB.
Together with the scaled file list (#2279) the product Files uses 196,312 of 196,608
bytes, 296 free. The probe code of the window tests is now behind the feature
`window-probe` and no longer in the product; only builds with test code get 4 KiB more.
Three compiler options in `build.py` save 682 bytes. Files is no longer copied when it
starts, so its deepest direct call path is 44,264 of 65,536 bytes of stack.

Since 22 December 2026 the app is built with fat LTO and the kernel code model.
The earlier failure had one cause: LTO merges the app with the prebuilt core
library, which uses the kernel code model, and the linker refuses to combine it
with the small model. Both models are valid for this app, because `linker.ld`
places every section below 2 GiB. On the same source the RX code goes from
180,115 to 163,827 bytes, which leaves 16,397 bytes of the unchanged 176 KiB.
Two clean builds are identical. The deepest call path, by adding up the frames
in the binary, goes from 61,544 to 60,464 bytes of the 64 KiB stack; indirect
calls are not part of that count.

The comparison of 22 December 2026 adds more code than the 3,791 bytes that
were free. The budget stays 176 KiB. Two changes to existing code return most of
it: the semantic tree passes the fields of a node to one shared function
instead of a closure that stored them twice at each call, and the layout is
borrowed where it was copied. The app now measures
179,369 bytes, which leaves 855, after labels, semantic nodes, the Tab order
and the line break were each reduced to one shared piece of code. A change to
this app that needs more has to save code first. The deepest path over direct
calls, counted as above, is 63,144 bytes of the 65,528 that the stack has.

The choice after a save conflict did not fit in what was left: the app was
5,391 bytes too large. Shared checks in the volume session, one table for the
status texts and one builder for the semantic nodes brought it to
175,426 bytes, which leaves 4,798. The app itself moved from the stack to static
memory, so the deepest path went from 64,304 to 54,496 bytes. The build with the
second writer for the native case measures 177,042 bytes.

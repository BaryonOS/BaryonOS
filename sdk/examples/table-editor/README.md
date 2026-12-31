# CSV table consumer

TASK-PLATFORM-M7-CSV-TABLE, base `d10b5cda`. A small app-local
`no_std + alloc` table with a **host-only** file consumer:
import CSV, edit cells as text, export and reopen.
This is not XLSX compatibility. The table and the host CLI do not calculate;
the native shell below shows the results of formulas with the engine of
[`spreadsheet`](../spreadsheet/README.md). It is a first FR-A14 step, not a
finished table tool.
No new registry dependency, kernel ABI, runtime or rights layer.

## Usage and format

```sh
cargo +1.101.0 run --offline --locked --manifest-path sdk/examples/table-editor/Cargo.toml --features host-cli --bin table-csv -- --set 2 3 '€ 42,50' < input.csv > output.csv
```

The host CLI reports errors in English by default. Use
`--features host-cli,locale-nl` for Dutch diagnostics. CSV values are unchanged.

`--set ROW COLUMN TEXT` may be repeated. Indices start at 1.
Without an edit the file is checked and written canonically.
All import, argument, edit and export checks happen before stdout
is written. On such an error: exit 1, an error on stderr, no CSV output.
An I/O error during writing can still leave partial output.
Never use the same input/output file name with shell redirection:
the host shell may truncate the input beforehand. This is not an atomic file save path.

Chosen profile based on Y. Shafranovich,
*[RFC 4180, Common Format and MIME Type for CSV Files](https://www.rfc-editor.org/rfc/rfc4180.html)*,
October 2005, section 2 (informational, not a universal CSV standard):
commas, double quotes, doubled quotes, quoted newlines and equal
column counts. Spaces, header text and number-like values remain literal.
No schema/type/header detection, delimiter guessing, platform encoding or trim.
UTF-8, optional UTF-8 BOM and LF records are explicit extensions.
An empty last cell after a comma is preserved; export quotes empty cells.
Export is UTF-8 without BOM with CRLF records and minimally required quotes.
A cell with a leading U+FEFF is quoted, so that this text character does not
disappear as a file BOM on reopening.
An empty file is a zero-row table; an empty record is an empty cell.
Invalid UTF-8, NUL, bare CR outside quotes, ragged rows, unexpected or
unterminated quotes and text after a closing quote are explicitly refused.

`Table::set_cell` is transactional: a failed edit preserves the original
cell and the text budget. `Table::export` checks the total output size and
reserves all output space first. The model allocations are fallible;
this is not a native process arena or evidence of recovery on every host OOM.

## Boundaries and security

Maxima: 4 MiB input and cell text, 8 MiB output, 64 KiB per cell,
4096 rows and 256 columns. `Limits` can only lower these limits.
These are explicit limits of this first consumer, not a product choice for
large spreadsheets. Header/vector overhead comes on top of cell text; native
isolation and hard heap quotas are missing.

Cells with `=`, `+`, `-`, `@`, tabs or formulas remain **literal data** in the
table, the host CLI and the file: nothing executes or silently changes them.
Only the grid of the native app calculates, and only with the bounded engine,
which reads no file and has no network.
Other spreadsheet programs may still execute that same CSV as a formula.
The output is therefore **not formula-injection-safe for external spreadsheets**.
That requires a separate explicit export choice; quoting alone does not solve this.

The host CLI receives only the stdin/stdout/stderr handles of its caller.
It is not a Nieuw OS resource broker. A native consumer must work via the existing
object portal and authorised volume client; path names or table cells
grant no capability. No network, NAS, shell execution or cloud fallback.
Content is not logged in error messages.

## Checks

```sh
cargo +1.101.0 test --offline --locked --manifest-path sdk/examples/table-editor/Cargo.toml --features host-cli
cargo +1.101.0 clippy --offline --locked --manifest-path sdk/examples/table-editor/Cargo.toml --features host-cli --all-targets -- -D warnings
cargo +1.101.0 fmt --manifest-path sdk/examples/table-editor/Cargo.toml -- --check
cargo +1.101.0 build --offline --locked --release --lib --manifest-path sdk/examples/table-editor/Cargo.toml --target x86_64-unknown-none
```

Host tests cover real CLI processes, import/edit/export/reopen,
Unicode/quotes/multiline/empty/BOM, exact budget limits, error transactions,
literal formulas and deterministic malformed mutations.
`tests/formulas.rs` compares the pixels of a cell with the expected result, drawn
directly by `ui/graphics` (`tests/pixels/mod.rs`).
`tests/document.rs` opens, edits, saves and reads the largest files again with
the allocator and the arena size of the native app, and makes every allocation
of a small file fail once.
`tests/semantics/mod.rs` compares the semantic tree with the texts that the same window
draws and with the places that answer a click, in every language.
`tests/undo.rs` undoes and repeats random changes and compares the whole table
with a kept copy after every step.
The cross-build proves only target compilation; no volume storage, XLSX/Office parity or release acceptance.

## Native table editor (A-FMT-1, FR-A14 step 1)

`Table` also inserts and deletes rows and columns (transactional, within
`Limits`; the last column of a non-empty table stays, because CSV cannot write
a zero-cell record). `editor::Editor` adds a cursor, a draft cell and typed
columns: row 0 is the literal header, `Kind::Number` cells accept only
`-?digits(.d{1,2})?`, stored canonically (`12` becomes `12.00`), or a formula,
stored as typed.
Column kinds are app state only; the CSV file does not store them yet.
Refusals (not a number, number too large, row/column/cell/text limit,
last column) change nothing and are shown with a warning sign and `Refused: ...`
(`Geweigerd: ...` in Dutch).
`editor::NATIVE_LIMITS` (256 rows, 16 columns, 256-byte cells, 64 KiB text)
bounds the table inside the app's private 1.25 MiB arena. A file holds at most
64 KiB with its separators, so a table that is full of text can be too large
to save; the title then says so and the cells stay.

Arrow keys move one cell. Page Up and Page Down move by the number of
scrollable rows in the window and keep the selected column. Home and End select the first and last column
of the current row. Ctrl+arrows move to a table edge. Ctrl+Home and
Ctrl+End select the first and last cell. Typing or Enter/F2 opens a draft.
In a draft, Left, Right, Home and End move the caret. Backspace and Delete
remove the preceding and following Unicode scalar respectively. Right Alt with
`'` or `"` and then a vowel gives an accented letter, with the code of the text
editor of Files (`ui_core::us_accent` and `ui_core::accented`); the limit of a
cell counts bytes. Every character of the shared font (Inter) is shown as typed;
any other character gets the replacement sign without changing the underlying text. Enter commits the draft and Escape cancels it.
The line above the grid shows the whole text of the cell as far as it fits, with
`…` at a side that is cut off. To read a longer text, open the cell and move
through it with Left, Right, Home and End; a read-only file allows that too, but no
change.
Outside a draft, Delete clears a cell. Insert adds a row
below, Shift+Insert a text column to the right; Ctrl+Delete deletes the row,
Shift+Delete the column. Delete the data rows before removing the header
to prevent a data row from becoming a label. Ctrl+Z undoes the last change of the
table; Ctrl+Y or Ctrl+Shift+Z does it again. Other Ctrl/Alt/Super
combinations are ignored.

A click on a cell selects it. A click on another cell while typing keeps the text, as
Enter does; if it is refused, the cell stays open and the line above the grid says why.
The right button, the Menu key and Shift+F10 open the menu of the selected cell, and so
does the button `···` in the title of an open file. It inserts below and to the right,
deletes, undoes and does again with the same rules as the keys. In the menu, Tab and the
arrow keys move the visible focus, Enter or Space chooses and Escape closes. Undo and
redo are dimmed when there is nothing to do. A file that may only be read has no menu,
and the button makes room when the title has a problem to tell.
The panel and the buttons are those of the questions in `document_view`; the menu of
Files is private to that app. A click acts only on what is drawn. The scroll wheel does
nothing: no driver or input event of the system has one yet.

While the table scrolls, the header row and the first column stay in view, so
a value keeps its heading. With room for only one row of cells the heading gives
way to the row of the cursor; with room for only one column, the first column does.

### Undo

Undo gives back every cell with the spelling of its file, the size of the table,
the kinds of the columns and the cursor. Results are calculated again. A cell that
is still being typed is no change yet, so then these keys do nothing.

- `history::History` keeps the texts that a change replaced or deleted, for at most
  128 changes in 32 KiB; the oldest go first. A new change ends what could be done
  again. An insert or a delete is done again with `Editor::apply`.
- A change that does not fit alone, or for whose history no memory is left, still
  happens. It empties the history, and the line above the grid says
  `This change cannot be undone.`
- If memory runs out during an undo, it is refused and changes nothing.
- An undo after a save makes the file unsaved again. A file whose changes were
  all undone still counts as unsaved; saving it then sends nothing.
- Every opened file and every new version that is read starts without a history. A
  file that may only be read has none.

### Formulas

A cell that starts with `=` shows its result; the line above the grid, the cell
editor and the file have the formula as typed. `Editor::input` says which cells
calculate: in an opened file all cells below the header row, in the built-in
table those of the number columns. The header row is always text. Every cell
that is not a formula is drawn as typed, so `0012` stays `0012`.

- Numbers are right-aligned and use a decimal comma, texts are left-aligned.
  `~` marks a rounded number, as in the calculator. A number that is too wide
  for the cell loses decimals and gets `~`; if its whole part does not fit, the
  cell is filled with `#`, and the line above the grid says why when that cell
  is selected.
- A cell that does not show all of its text, typed or a result, ends with `…`.
- An error shows `#ERROR` (`#FOUT` in Dutch). For the selected cell the line
  above the grid gives the reason, after the address of the cell where the
  error arises if that is another cell, and then as much of the formula as fits.
- If memory runs out, every cell shows its own text and the line says
  `out of memory` (`onvoldoende geheugen`), until the table or the view changes.
- Results are calculated for the cells in view and kept until the table or the
  view changes.
- **References move along** when a row or column is inserted or deleted, by the
  rules of the [engine](../spreadsheet/README.md#moving-references); nothing else
  in a formula changes. A reference to a deleted cell becomes `#REF!` and the cell
  shows an error until the formula is repaired. A new row below the last one or a new
  column after the last one moves no reference: a formula that already refers to
  the empty space there finds what is typed in it.
- An insert or a delete that gives a formula of more than 256 bytes or a table of
  more than 64 KiB of text, or for which memory runs out, is refused and changes
  nothing. `Editor::apply` is the only place that inserts and deletes.

`render::Frame` draws the table with the font, palettes and tokens of `ui/graphics`;
`document_view::View` puts the title of the file around it and fills the SUR1 tiles.
A row is 24 pixels high and a column has room for ten digits, both twice as large at
scale 2, so three columns fit in a window of 320 pixels. The first row, the names of the
rows and the selected cell always stay in view. Clicks and drawing use the same places
(`Frame::cells`). Numbers are on the right.
The colours follow the light, dark and high-contrast theme of the system, from the
event of the window compositor; the selection, the typed text and an open question stay. `src/app.rs` (feature `native`,
`build.py`, `linker.ld`) runs it in the window-session calculator slot via
`NOS_FORMAT_APP=table-editor python3 -B tools/build.py --kernel-feature
native-window-session-probe`, with the slot's six endpoint grants unchanged.
`tools/run_table_editor.py --smoke` compares the app body with a host oracle
(`tests/native_fixture.rs`, the same view code, so not an independent font
check), types a fixed key script after F6 focus, requires the kernel slot
snapshot to show the exact outcome and the edited body, then types a formula
nested 32 deep and compares its result, then cells that show `~`, `#`, quotes and
a cut text, then inserts a row above a cell that a formula refers to and undoes that, then
types a long text with accents, selects cells with the mouse and inserts a row from the
menu, then F10 and raw exit 33.

This test slot has no document, so `tools/build.py` passes `--sample` to
`build.py`: only that build has the built-in table, labelled
`Sample table`, `Not saved after restart.`. Every other build starts empty.

**Not done in this step:** the wiring of the right in init and the kernel
(see below), so no native run opens a file yet; persisted column kinds,
a native run with assistive technology and hardware runs. FR-A14 remains open.

### Semantic tree

`View::sem1_nodes` (`src/document_view/sem1.rs`) gives the tree of the window in the
form of [U04](../../../docs/implementation/U04-ACCESSIBILITY-BROKER.md): the title and
state of the file, the line above the grid, the cells in view with their results and
formulas, the menu, Save and every question. A change in a newer version says the
cell, both values and the outcome. Notes that a low window leaves out are still there,
as the description of the choice that they are about. A warning is an assertive alert.

- It allocates nothing: the caller gives the room. A tree has at most 512 nodes, so a
  window with more cells in view gives the first row and the rows around the cursor.
- The app does not send it: there is no channel yet (slice S3 of U04). For the same
  reason no node advertises an action. A screen reader cannot use Sheets until then.

## A file opened from Files

`document::Document` holds the one file that Files opened here. Init gives the
right; Sheets cannot choose a file. Decision:
[ADR-OPEN-DOCUMENT-20261222](../../../docs/decisions/ADR-OPEN-DOCUMENT-20261222.md).
The wiring in `src/app.rs` needs these calls only:

| Call | When |
|---|---|
| `Document::new(app, buffers)` | At the start. `app` is the number of this app in the volume service; three buffers of `volume_core::MAX_LENGTH`. |
| `connect(VolumeSession)` | Init gave the endpoints, the first or a new pair. |
| `notice()` | `Notice::Uncertain` or `Notice::Failed(Error::Closed)`: the endpoints are lost, also when that happens while a file opens. Init then renews the right as described below; until then the result of a save stays unknown. |
| `open(object, revision, write)` | After `connect`, for each notice that a file was opened here. Also when the right to the file that is still open here is renewed, for example after an unlock or a lost connection. |
| `right_ended()` | Init says that the right ended, for example at a lock. |
| `request_close()` | The person closes the file or its window. |
| `is_open()` | Init sends the stop only after `request_close` led to `is_open() == false`, and ends the right too: over lost endpoints Sheets cannot. False alone is no close: it is also false before the first file and after a refused one, whose title says why. |
| `step()`, `is_saving()` | One part of a save per turn; do not wait for input while saving. Already in `src/app.rs`. |

**Renewing a right** takes three steps in this order: a new GRANT from Files,
`connect`, `open`. Init never renews a right by itself and never skips the
GRANT: the GRANT discards the old upload, so a COMMIT that was still on its way
is refused after Sheets has said "not saved".

Keys and clicks go through `key` and `click`. Ctrl+S saves, also from a cell
that is still being typed. In a question only Tab moves to another choice,
and every other key goes back to keeping the cells. A
question only follows something the person does: one that came up while they type
could take a key as the choice that loses the cells.

- **Refused files.** Content that is not UTF-8, not a valid table or over
  `NATIVE_LIMITS` is not opened. The title says why, the right ends and nothing
  stays loaded, so nothing can be saved over it.
- **Conflict.** If Files saved a newer version, nothing is written. The cells
  stay, and saving asks first, with every cell that differs and both its values.
  The newer values are used for the cells that stay ticked, or the own table is
  saved as the newest version, or nothing happens yet. Just before either, the
  stored file is read again: if it changed since the list was shown, nothing is
  replaced or saved and the list is shown again. Undo brings the own table back.
  Tables of another size are replaced whole, and both sizes are named. If the
  cells are the same, nothing is asked. A new version that Sheets cannot open
  replaces nothing: the question says why, and saving stays a conflict.
- **Ended right.** This can happen between two parts of a save. The cells stay,
  the stored file is the old version, and the title says to open it again from
  Files. Reopening the same file keeps the cells and their old revision, so a
  version saved in the meantime is a conflict.
- **Unknown result.** If the answer to the last part of a save is lost, the
  title says that the result is unknown. After a renewed right the stored file is
  read again, and only then Sheets says saved, not saved or conflict.
- **Close.** Unsaved cells are asked about first. A close during a save waits
  for its result. If a cell changed during that save, the file stays open. New
  endpoints (`connect`) end that save and drop the close, and nothing is saved
  until `open`.
  A close gives the right back, unless the endpoints are lost; then only init
  can end it.
- **Another file** does not replace unsaved cells. The new right is given back,
  and the person opens that file again after closing this one.

Saving keeps the file as it was: BOM, LF or CRLF per line, quotes that were not
needed and a missing last line ending. A changed cell keeps its quotes if it
had them. Normalised are only new and changed cells: they get quotes where the
text needs them. A new row takes the line ending of the row above it. An edit
that is undone by hand gives the same bytes, and then nothing is sent.
`Table::export_kept` does this; the host CLI still writes canonically.

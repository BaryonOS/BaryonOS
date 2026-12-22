# CSV table consumer

TASK-PLATFORM-M7-CSV-TABLE, base `d10b5cda`. A small app-local
`no_std + alloc` table with a **host-only** file consumer:
import CSV, edit cells as text, export and reopen.
This is not a formula engine or XLSX compatibility. The native shell below is
a first FR-A14 step, not a finished table tool.
No new registry dependency, kernel ABI, runtime or rights layer.

## Usage and format

```sh
cargo +1.90.0 run --offline --locked --manifest-path sdk/examples/table-editor/Cargo.toml --features host-cli --bin table-csv -- --set 2 3 '€ 42,50' < input.csv > output.csv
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

Cells with `=`, `+`, `-`, `@`, tabs or formulas remain **literal data**:
this consumer executes nothing and does not silently change such values.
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
cargo +1.90.0 test --offline --locked --manifest-path sdk/examples/table-editor/Cargo.toml --features host-cli
cargo +1.90.0 clippy --offline --locked --manifest-path sdk/examples/table-editor/Cargo.toml --features host-cli --all-targets -- -D warnings
cargo +1.90.0 fmt --manifest-path sdk/examples/table-editor/Cargo.toml -- --check
cargo +1.90.0 build --offline --locked --release --lib --manifest-path sdk/examples/table-editor/Cargo.toml --target x86_64-unknown-none
```

Host tests cover real CLI processes, import/edit/export/reopen,
Unicode/quotes/multiline/empty/BOM, exact budget limits, error transactions,
literal formulas and deterministic malformed mutations.
The cross-build proves only target compilation; no volume storage,
undo/formulas, XLSX/Office parity or release acceptance.

## Native table editor (A-FMT-1, FR-A14 step 1)

`Table` also inserts and deletes rows and columns (transactional, within
`Limits`; the last column of a non-empty table stays, because CSV cannot write
a zero-cell record). `editor::Editor` adds a cursor, a draft cell and typed
columns: row 0 is the literal header, `Kind::Number` cells accept only
`-?digits(.d{1,2})?` and are stored canonically (`12` becomes `12.00`).
Column kinds are app state only; the CSV file does not store them yet.
Refusals (not a number, number too large, row/column/cell/text limit,
last column) change nothing and are shown as `REFUSED: ...`.
`editor::NATIVE_LIMITS` (256 rows, 16 columns, 32-byte cells, 32 KiB text)
bounds the table inside the app's private 512 KiB arena.

Arrow keys move one cell. Home and End select the first and last column
of the current row. Ctrl+arrows move to a table edge. Ctrl+Home and
Ctrl+End select the first and last cell. Typing or Enter/F2 opens a draft.
In a draft, Left, Right, Home and End move the caret. Backspace and Delete
remove the preceding and following Unicode scalar respectively. The 5×7
font displays unsupported characters as question marks without changing
the underlying text. Enter commits the draft and Escape cancels it.
Outside a draft, Delete clears a cell. Insert adds a row
below, Shift+Insert a text column to the right; Ctrl+Delete deletes the row,
Shift+Delete the column. Delete the data rows before removing the header
to prevent a data row from becoming a label. Other Ctrl/Alt/Super
combinations are ignored.

While the table scrolls, the header row and the first column stay in view, so
a value keeps its heading. With room for only one row of cells the heading gives
way to the row of the cursor; with room for only one column, the first column does.

`render::Frame` draws the table with the project's 5x7 font (read back from
`ui_core::Canvas`) into SUR1 tiles. `src/app.rs` (feature `native`,
`build.py`, `linker.ld`) runs it in the window-session calculator slot via
`NOS_FORMAT_APP=table-editor python3 -B tools/build.py --kernel-feature
native-window-session-probe`, with the slot's six endpoint grants unchanged.
`tools/run_table_editor.py --smoke` compares the app body with a host oracle
(`tests/native_fixture.rs`, the same view code, so not an independent font
check), types a fixed key script after F6 focus, requires the kernel slot
snapshot to show the exact outcome and the edited body, then F10 and raw exit 33.

**Not done in this step:** the table is a built-in sample labelled
`SAMPLE TABLE - NOT SAVED`; open, save and reopen through document-session,
persisted column kinds, conflict and I/O-error handling, mouse input,
detach/rebind on compositor recovery, accessibility and hardware runs.
FR-A14 remains open.

# Formula engine of the Sheets app

A `no_std + alloc` library that calculates cells with formulas on the
**existing** `calculator::decimal` arithmetic core, and a small host program for it.
No second arithmetic core, floating point, macro language, file or network access.

```sh
cargo +1.100.0 run --offline --locked --manifest-path sdk/examples/spreadsheet/Cargo.toml --features host-cli --bin sheet-calc -- --set A1 2 --set B1 '=SUM(A1;3)' --get B1 --set A1 4 --get B1
# stdout: 5, then 7 (each on its own line)
```

## Use from an app

`Calculation::new` takes a function that returns each cell as `Cell::Text` or
`Cell::Input`, so the app keeps the only copy of the text. `Cell::Text` always stays
text, also `2026`, `0012` and `=A1`. `Calculation::value` gives `Value::Empty`,
`Value::Number` or `Value::Text`, or an error.

A `Calculation` borrows the table and calculates each formula cell at most once.
Make one per redraw and a new one after an edit; then no result can become stale.
The function must give the same answer for the same cell during that time.

`Sheet` is simple storage of at most 64 cells for the host program and the tests.

## Limits

| Limit | Value |
| --- | --- |
| Sheet | `A1` to `P256`: 16 columns, 256 rows |
| Cell | 256 bytes UTF-8 without control characters, checked by the app or `Sheet` |
| Nesting | 32 levels of parentheses, functions and signs together |
| Number | at most `9999999999,999999999`, positive or negative, 9 decimal places |
| Work | `MAX_READS`: 1,048,576 cell reads by formulas in one `Calculation` |

Results round to the nearest value, ties to even. `Evaluation::rounded` marks a
number that was rounded or calculated from a rounded number. SUM, MIN, MAX and
AVERAGE are marked when any number they read is. The condition of IF passes no mark on.

## Cells

An `Input` is read as follows. Spaces around a formula or a number do not count, also
not a no-break space from pasted text.

- Nothing is an empty cell.
- `'` at the very start: the rest is literal text, also `'=A1`.
- `=`: a formula.
- An optional sign, then only digits, `.` and `,` with at least one digit: a number.
  If it is not valid, such as `1.234,56`, the cell is an error and not text,
  because a sum would skip text unseen.
- Everything else is text and stays unchanged, spaces included.

## Formulas

`+ - * / ( )`, signs, numbers, `"text"`, references and functions. A text cannot
hold a `"`. References and names may have either case. `$` before the column or the
row does not change the value.

| Function | Also | Result |
| --- | --- | --- |
| `SUM` | `SOM` | the sum; 0 without numbers |
| `MIN`, `MAX` | | the lowest or highest number; an error without numbers |
| `AVERAGE` | `GEMIDDELDE` | the sum divided by the count; an error without numbers, or if the sum is too large |
| `IF(condition; then; else)` | `ALS` | the chosen branch |
| `IFERROR(value; replacement)` | `ALS.FOUT` | the value, or the replacement if it is an error |

A range such as `A1:B9` stands only as an argument of SUM, MIN, MAX and AVERAGE. Its
corners may come in any order.

**Separators.** `;` separates arguments. If the formula holds a `;` outside text, a
comma is only a decimal sign. If it holds none, a comma separates arguments, and
`SUM(1,5)` is refused, because it can be 1.5 or 1 and 5. Write `SUM(1;5)` or
`SUM(1.5)`. Outside a function a comma is always a decimal sign: `=12,5/2`.

**Empty and text.** Arithmetic counts an empty cell as 0 and refuses text. SUM, MIN,
MAX and AVERAGE skip empty cells and text in a range and in an argument that is one
reference. In any other argument, text is an error and an empty result counts as 0. A
formula whose result is an empty cell gives 0.

**Conditions.** `= <> < <= > >=` stand only in the condition of IF, once. Without
a comparison, a number other than 0 is true. An empty cell equals 0 and `""`. A number
and text are never equal, and text compares exactly. Order between texts, or between
a number and text, is an error. The branch that is not chosen is not calculated,
but it must be well formed.

**Errors.** An error carries the address of the cell where it arises, and the
position in that cell: the number of bytes before it in the input as typed, with the
`=` and leading spaces, so the first byte is position 0. It points at the operator,
the name, the comma, or the place where reading stopped. Cycle and "too much
calculation" have no position. A spelling mistake in the formula comes first, and such a
formula reads no cell. After that, the first error in reading order is the result.

IFERROR catches errors in values and every error of a referenced cell. It does not
catch a spelling mistake in its own formula, a reference outside the sheet, `#REF!`,
lack of memory or too much calculation.

**Cycles.** Every cell on a cycle has the error Cycle with its own address, also
when it uses IFERROR. Cells that share a cycle through another cell are all on it. A
cell outside the cycle may catch the error. A branch that is not chosen makes no cycle.

**Too much calculation.** Every read of a cell by a formula counts, also inside a range
and when a formula starts again. After `MAX_READS`, each formula that still has to read a
cell gets this error. The same result for each order of asking holds only below that
bound. Running totals `=SUM($A$1:A256)` in 256 rows and 15 columns take 493,440 reads, and
the sum of a whole column in each of those cells takes 983,040.

## Moving references

`move_references` rewrites a formula for one row or column that is inserted or
deleted (`Shift`). Only the row number or the column letter of a reference changes, so
spaces, letter case, `$`, separators and text in quotes stay as typed.

- **Insert.** A reference to a cell at or after the new place moves. A range grows if
  the new row or column comes after its first and up to its last one.
- **Delete.** A range shrinks. A reference to a deleted cell, or a range of which
  nothing is left, becomes `#REF!`. That is an error with its own reason, also in a
  branch that is not chosen and inside IFERROR, until a person repairs the formula.
- **End of the sheet.** An insert can push row 256 or column P off the sheet. A range
  then ends at the last row or column; a reference to only that cell becomes `#REF!`.
  The app must not insert while such a cell holds something.
- **Mistakes.** This goes by the words of the formula, with the same rules for names
  as the calculation. So the references also move in a formula that has a spelling
  mistake, and still belong to the same cells after the repair. Without a closing
  quote the rest of the formula is text. References outside `A1:P256`, whole rows and
  columns (`A:A`) and references to another sheet (`Name!A1`) are not understood
  and stay as typed.

A result longer than 256 bytes is refused.

## Method and memory

One recursive descent parser evaluates a formula. A formula cell without a result
stops the evaluation; that cell goes on a work list of at most one place per cell, is
calculated, and the first formula starts again. Therefore a chain of 4,096
cells uses no call depth. Cells on a cycle are found as strongly connected components
of the cells that the formulas read.

Only formula cells have a stored result, of 32 bytes. With 4,096 formula cells the
heap holds at most 184 KiB: 128 KiB of results, 8 KiB of places and 48 KiB of work
lists. While the results grow, the old and the new block exist together and
the peak is below 248 KiB, not counting overhead of the allocator. Every
allocation is fallible and gives the error "out of memory".

A formula of 32 levels ran in 48 KiB of stack and not in 32 KiB, measured on the
x86_64 host in a release build.

## Host program

`--set ADDRESS INPUT` and `--get ADDRESS` are executed in order; at most 256 actions.
Addresses are canonical, such as `B7`. An empty input `--set A1 ''` clears the cell. At
least one `--get` is required, and `--get` of an empty cell is an error.
Use quotes around formulas so that the host shell does not interpret them.

Errors give exit 1 and stderr; stdout is only written after **all** actions succeed.
A stdout I/O error can still produce a partial write. A rounded number is followed
by `[afgerond]`. This marker and the decimal comma are the same in both languages.
Messages are in English; build with `--features host-cli,locale-nl` for Dutch.

## Not included

Copying a formula with relative references, dates, money and percentages, other
functions, comparisons outside IF, text operations, names, more than one sheet, and
recalculation of only the changed cells. Reading, saving, import and export of files
and the table window belong to the app. Tests on the host are no evidence of native
execution, usability or performance on hardware.

## Checks

```sh
# Run from the repository root on a prepared Rust toolchain.
set -e
export CARGO_TARGET_DIR="$PWD/target/platform-sheet-host"
manifest=sdk/examples/spreadsheet/Cargo.toml
for features in host-cli host-cli,locale-nl; do
  cargo +1.100.0 test --offline --locked --manifest-path $manifest --features $features
  cargo +1.100.0 clippy --offline --locked --manifest-path $manifest --features $features --all-targets -- -D warnings
done
cargo +1.100.0 fmt --manifest-path $manifest -- --check
cargo +1.100.0 build --offline --locked --release --lib --manifest-path $manifest --target x86_64-unknown-none
cargo +1.100.0 build --offline --locked --manifest-path $manifest --features host-cli --bin sheet-calc
python3 -B sdk/examples/spreadsheet/tests/interop.py target/platform-sheet-host/debug/sheet-calc
```

`interop.py` compares results of the host program with Python `Decimal`.

# AML interpreter of rust-osdev, changed

| | |
|---|---|
| Source | <https://github.com/rust-osdev/acpi>, folder `acpi` |
| Commit | `8f187a917b646f81b6d7504946a1f69fc620985a` |
| Release before it | `acpi` 7.0.0-pre2, unchanged in [`../upstream`](../upstream), SHA-256 `5ea29996baf40c2ea61ac0aa2494a57366872be3316ad5bfc57fe174b320939e`. The package keeps this name and version, so the lists of components show where it comes from |
| Licence | MIT OR Apache-2.0, MIT selected; both texts are unchanged copies in this folder |

SHA-256 of the original files that are used here:

| File | SHA-256 |
|---|---|
| `src/aml/mod.rs` | `227ee0e01ac295980354b275e46a30a29ef22007dfb0722b92f4cdbba54bf7f5` |
| `src/aml/namespace.rs` | `75f65b861e0f05dce1c2b522137f032aab09bdc20881e84c94c0f83c9814cf4b` |
| `src/aml/object.rs` | `3351d69eae6df806126c8307ef037737d5fae83dfc71edf3586adadec4cb1206` |
| `src/aml/op_region.rs` | `89f60a56c96dd4bfbbb30b5131bd10092af1c80d011e92ddb4ca0e3dc19380a1` |
| `src/aml/match_expr.rs` | `a4fa2ba2cd333dae06a35faa79201ef8e6f58fa9482879011b20d95da1c60fcf` |
| `LICENCE-MIT` | `d7ed579f795c55b1b9f734f3f1ac6410ba84fef011acf3aaff95d0c9fe6cdd77` |
| `LICENCE-APACHE` | `b40930bbcf80744c86c46a12bc9da056641d722716c378f5659b9e555ef833e1` |

All five source files were changed, and `src/lib.rs` and `Cargo.toml` are new. To see every change,
compare `src/aml/` with the same folder at the commit above.

It contains `unsafe` for objects that share memory. Only the process that reads the tables may
link it; `tools/tests/test_aml_vendor.py` refuses every other package.

## Left out

Reading of the tables around AML, resources, interrupt routing, registers, the platform part,
the region handlers and the logging. With them go all dependencies except `bit_field`.

## Changed for tables that nobody trusts

- Every access to the computer goes through one `Handler`, which can refuse it. Each is first
  checked against the bounds of its region.
- Limits on steps, call depth (256), names inside each other (64), buffers and strings (64 KiB),
  packages (4096 elements), copies (1 MiB) and chains of references (2048). Each entry of a field
  list is a step. Time, sleep and the lock of the firmware belong to the `Handler`.
- Errors instead of panics for damaged code.
- A statement outside a method that fails is skipped; the original gave up the rest of the table.
- Names that a method made are removed when it ends, also after an error.
- `Break` and `Continue` outside a loop are refused before they leave a block.

## Repaired

- `Not` gave a logical result, and `Not`, `FindSetLeftBit`, `FindSetRightBit`, `FromBCD` and
  `ToBCD` always failed on their number of arguments. `FindSetLeftBit` counted wrongly.
- Shifts by 64 or more, and `Mid` past the end.
- `Increment` and `Decrement` of a field, `ToString` of an integer, `Wait` with a timeout of 0,
  and `Acquire`, which gave no result.
- `Store` and `CopyObject` gave no value to the expression around them.
- A method called with a wrong number of arguments left its level of names behind.
- Buffers made from a field were eight times too long.
- `Connection` in a field list and `CopyObject` to an element of a package were not there.
- An access type with other bits set beside it.
- A copied package shared its elements with the original, and a package could not be stored in a
  package.
- Places that changed an object while a reference to it was alive.
- A name in a package that a method returned could not be found any more.
- Integers of 32 bits for tables of revision 1.
- The firmware lock for fields that ask for it.

## Known limits

- `CreateField` of 64 bits or less gives an integer where the reference implementation gives a buffer.
- A field made on a string changes that string; in the reference implementation it changes a copy.
  Bytes that make it no text are an error.
- A name that a method made and put in a package that it returns is not found afterwards.
- Packages nested very deeply and long chains of references can use up the stack when they are released, and objects that point
  at each other are never released. There is no limit on all memory together. Each of these ends
  only the process, which needs its own memory limit.

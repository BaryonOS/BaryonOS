# Battery, charger and lid through the tables of the maker

The ACPI tables of a computer hold small programs (AML) that read battery, charger and lid. This
library runs them within fixed limits and returns numbers. It is a library with host tests only:
no image contains it, and nothing has been read from a physical computer with it.

- `src/lib.rs`: the questions and the limits. `src/guard.rs`: counts, refuses, keeps writes.
- `vendor/rust-osdev-acpi/`: the interpreter, with its origin and changes.
- A table can only read. A write to firmware memory goes to a private copy in the process. A write
  to a port, to the embedded controller or to a device is refused, and that answer with it.
- Names and serial numbers of a battery are never returned.
- An answer is certain only when `incomplete`, `skipped` and `failed_starts` are all 0. The caller
  decides what it shows otherwise.
- `_PTS`, events, and switching the computer to ACPI mode are not here.

## Tests

`cargo +1.101.0 test --locked --manifest-path drivers/aml/Cargo.toml`. The tables in `tests/tables`
are our own; `iasl -oa <name>.asl` makes the `.aml` beside each. `acpiexec` of ACPICA gives the same
result for `language.asl`. `AML_ROUNDS` and `AML_SEED` make the test with damaged tables longer.
Real tables hold serial numbers and belong to their makers: never add one.

## Measured on 1 January 2027

Tables of 60 notebooks from the public collection linuxhw/ACPI, on a host, with made-up values for
memory and controller. No table of it is in this repository. All 60 load. The same values were used
twice: with this library, and with every write carried out in a model. The table is for one of the
four sets of values.

| | Answer | Answer if all writes were allowed |
|---|---|---|
| Battery | 34 of 60 | 55 of 60 |
| Charger | 41 of 60 | 58 of 60 |
| Lid | 46 of 60 | 59 of 60 |

An answer can also be "none". Most of the missing answers need a write to port `0xb2`, which calls
the firmware in system management mode, or to a bank register of the controller. Of the answers of
this library at most one per set differed from the model; without the private copy, up to six. This says
nothing about the real values on those computers.

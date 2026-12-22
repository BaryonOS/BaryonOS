# Coverage-guided fuzzing of the BYUF reader, 22 December 2026

**Level:** host only. No native, QEMU or hardware evidence, and no human audit.
**Source:** `sdk/baryon-format/src` on `main`, the same in `bd3188a34`.

An encrypted file stops almost every changed input at the first tag. The target
therefore runs on a copy of the reader without encryption and hashes, so that
the inputs reach the tables, lengths and positions behind them. This stands for
a file whose tags are valid, such as one that was made by a hostile sender.

## What each input does

- **Project (PRV1):** recover, verify, read, search and make a repair copy. A
  project that verifies must also survive a save: the other parts stay the same,
  the new text can be read, and the project opens again.
- **Transfer file (BYUF1.1S):** open, verify, read, search, rotate the key and
  repair. Every file that this makes must open and verify.

A panic, an arithmetic overflow or a broken expectation counts as a failure.

## Results

| Run | Inputs | Result |
|---|---|---|
| Three runs of 15 minutes | 81,784,728, 105,572,875 and 80,702,920 | No failure. Each ended at 1,468 covered edges |
| `run.sh` from an empty directory, 2 minutes | 13,171,445 | No failure |
| `run.sh` with a key store that also checks the expected head, 5 minutes | 25,915,567 | No failure |
| Planted fault: no check on the stored length of a record | Stopped at the first failure | Found within 2 minutes |
| Planted fault: no check on the start of the last revision | 15,319,046 | Not found |
| Planted fault: no check that the end is a multiple of the block size | 13,804,283 | Not found |

The runs before the last `run.sh` row used a key store that accepted every new head.

The input that fails with the first planted fault gives no failure on the real
reader. The two faults that were not found caused no panic and no broken
expectation. The target cannot see such a fault: it does not compare the reader
with a second one.

## Repeat

```sh
sh docs/verification/byuf-reader-fuzz-20261222/run.sh /path/to/an/empty/directory 900
```

This needs a nightly toolchain, the libFuzzer runtime of clang 21, and the locked
crates in the local cache. `NIGHTLY` and `FUZZER` select other versions. It
changes nothing in the repository, and no product build uses it.

## Limits

- Encryption and hashes are not part of this test. The unit tests of the format
  cover them.
- An input is at most 100,000 bytes, and at most four blocks of each kind are read.
- The storage and the keys never fail here.

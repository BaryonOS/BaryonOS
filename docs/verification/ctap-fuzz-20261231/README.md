# Coverage-guided fuzzing of the security key messages, 31 December 2026

**Level:** host only. No native, QEMU or hardware evidence, and no human audit.
**Source:** `crates/ctap-core/src` in 53237d633 for the long run and the planted faults, and with the
corrections after the independent reading for the short runs.

## What each input does

- **Packets:** the receiver takes any packets, and also packets in the right order with any
  length and content. A whole answer must fit the fixed space.
- **Messages:** every reader takes any bytes, and also any authenticator data inside a sound
  answer. What a reader accepts must keep its limits.

A panic, an arithmetic overflow or a broken expectation counts as a failure.

## Results

| Run | Inputs | Result |
|---|---|---|
| Final target, 15 minutes | 190,111,083 | No failure, 349 covered edges |
| The same target after the corrections, 80 seconds | 16,138,033 | No failure |
| After an error packet halfway a message gives its own reason, with whole authenticator data as a seed, 80 seconds | 14,700,159 | No failure |
| Planted fault: no limit on the length of an answer | Stopped at the first failure | Found within 40 seconds |
| Planted fault: no limit on the length of a credential id | One minute | Not found. A unit test with ids of 255 and 256 bytes finds it |

An earlier target without the structured inputs did not find the first planted fault in one
minute.

## Repeat

```sh
sh docs/verification/ctap-fuzz-20261231/run.sh /path/to/an/empty/directory 900
```

This needs the pinned toolchain and the libFuzzer runtime of clang 18; `FUZZER` selects another
one. It changes nothing in the repository, and no product build uses it.

## Limits

- An input is at most 4,096 bytes.
- The checks that need a secret (the tag of a secret, a signature) are not part of this crate.

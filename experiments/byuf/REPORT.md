# BYUF 1.1.0-rc.1 verification

20 December 2026 UTC. [Release requirement and scope](../../docs/implementation/BYUF.md) ·
[Wire format](BYUF.md) · [Reproduction](README.md)

## Host reference

Current benchmark runs omit the trusted revision from output. The synthetic
recovery test checks the committed revision directly in the test store.
The recorded CSV series predates the benchmark-only zstd dependency update
from 0.13.3 to 0.13.6. Replays use the current lockfile and produce separate
measurements. The SDK does not use this compressor.

The synthetic project contains Markdown, CBOR, PNG and a small prepared index.
The [input digests](evidence/inputs.b3) bind the fixtures. Measurements used
59,604,529 input bytes on an x86-64 Linux host with a Ryzen 9 9950X3D, ext4 and
Rust 1.100.0. One warm-up preceded five trials in separate processes without
cache eviction. Values below are medians for elapsed operation time inside
the process, in milliseconds. Peak usage is the median process VmHWM in KiB.
The CSV files also contain process wall times. No model inference was timed.

### Editable project

[Normal runs](evidence/measurements.csv) · [Software configuration](evidence/measurements-scalar.csv).
The table uses the software configuration with a 16 MiB address-space cap.

| Representation | Read table | Update | Search | Interrupted save recovery | Update peak |
|---|---:|---:|---:|---:|---:|
| Folder | 0.022 | 10.08 | 0.013 | 4.60 | 2,796 |
| tar.zst | 7.217 | 107.05 | 0.154 | 7.75 | 5,904 |
| PRV1 | 0.417 | 6.18 | 0.374 | 211.45 | 3,116 |
| PRV1 with record parity | 0.392 | 5.30 | 0.346 | 219.61 | 3,296 |

The archive was unpacked and repacked for the update. The two baselines had
no additional encryption. Their recovery removed staged data. PRV1 checked
the confirmed version in full. The folder had the lowest read and search
times. PRV1 updated the table faster and used less peak memory than the
archive. The initial archive was 46,777,401 bytes versus 48,151,552 for PRV1. Results are specific to this workload
and exclude creating a new transport copy after each edit.

### Immutable transfer snapshot

[Normal runs](evidence/snapshot-0.csv) · [Software configuration](evidence/snapshot-16.csv)

| Operation | Normal | Software | Software peak |
|---|---:|---:|---:|
| Seal and check | 378.05 | 565.64 | 3,160 |
| Open and read table | 0.235 | 0.280 | 3,032 |
| Index query | 0.211 | 0.260 | 3,032 |
| Verify entire copy | 175.88 | 272.09 | 3,036 |

The 60,190,720-byte copy required 66,560 bytes for the table and 62,464
bytes for the 39-byte index including metadata. The restricted profile
disabled accelerated crypto selection and automatic vectorisation under
the address-space limit. A [CPU emulation](evidence/emulated-cpu.txt)
read the small case. Physical legacy hardware remains untested.

### Rejection and recovery

- With length and offsets intact, one contiguous overwrite covering 10%
  of the transfer copy was repaired byte for byte at 93 positions in the
  10,240-byte case and 12 positions in the large case per configuration.
  Both normal and software replays passed all 105 comparisons. The test
  includes both ends, stripe boundaries and seeded random positions.
  The damaged original remained intact. The tested over-budget case was
  rejected. Two parity stripes per eight data stripes cost 25% relative
  to aligned data. The guarantee excludes arbitrary damage patterns,
  multiple bursts, truncation and a missing decryption key.
- Mutable PRV1 has a different parity bound. In the restart simulation
  108 interrupted writes plus an unpublished head lost zero confirmed
  bytes. A separate supervisor retained the recovery secret and checkpoint.
  Physical power loss and a durable production vault remain untested.
- A separate host process opened a transfer with a pre-shared 32-byte key.
  Rotation rewrote the copy and the old key failed on that copy. The tests
  also rejected invalid envelopes, wrong keys and changed checkpoints.
  Existing copies retain their original access conditions. A trusted
  checkpoint outside the file is necessary to detect whole-file rollback.

## SDK and guest results

[Selected guest run fields and hashes](evidence/guest-results.json) retain
the source and image bindings. The release build reported a future
compatibility warning for blake3 1.8.9 and an existing unused supervisor
manifest dependency. Recheck these when moving beyond Rust 1.100.0.

| Scope | Observation | Boundary |
|---|---|---|
| SDK workspace on the publication branch | 284 passing tests, including preservation of the confirmed project when nonce generation fails. Formatting, locked offline release build for `x86_64-unknown-none`, Clippy with warnings denied and workspace tests exited 0. | Cross-compiling does not exercise a running guest. |
| [Project round trip](../../sdk/byuf-project/tests/roundtrip.rs) | The default first save creates `Orchard.byuf` with text and index. Tests cover image addition, refusal of loss on update, wrong grants, lock, simulated recovery, export and rejected upload token, explicit retries after busy responses and a lost commit reply. | Actual service handlers with host transport and an in-memory disk. |
| [Image probe](evidence/image-probe.txt) at experimental tree `6c0f679` | QEMU raw 33. A ring-3 reader checked 256 rows in 1,795 bytes of CBOR, reading 3,072 of 10,240 bytes. Wrong key rejected. Arena peak 13,600 bytes. A single read took less than one tick of resolution. | Embedded read-only test vector. No user volume or production key service in this path. |
| [Files observation](evidence/files-observation.json) in the earlier integration experiment | A 3,072-byte sealed project named `report.bin` was refused as text. Draft size and save acknowledgements stayed zero. The volume was unchanged. QMP quit returned raw 0. | Separate refusal probe. The UI patch remains opt-in. |
| [Delayed lock observation](evidence/after-observation.json) | F10 after mount passed the shutdown checker. The ordinary lock runs timed out at 600 s and 100 s respectively. | A delayed shutdown does not resolve the standard-run failures or establish project lock behaviour. |
| Current SDK regression | `native-sdk-app` normal and `test-sdk-app-denied` denied both emitted `SDKAPP:PASS`, `M1:PASS` and raw 33. Both runners exited 0. | Exercises ordinary SDK permissions independently of the BYUF guest experiments. |

**NOT RUN** on this publication branch: native Files and editor creation,
update, search-only access, lock, cold reboot and export as one continuous
operation. The desktop lacks the confined project service. The historical
guest probes are preserved separately. There is no physical-device,
multi-user, post-quantum, token-saving or release-security acceptance here.

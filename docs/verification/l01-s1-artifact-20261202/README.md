# L01 S1 artifact window — native QEMU evidence (2 December 2026)

GOLF L01 box R2b. Profile `native-ai-artifact`, runner `tools/run_ai_artifact.py`,
kernel module `kernel/src/m2/m3/ai_artifact.rs`, probe `userspace/artifact_probe.rs`.
Design: `docs/implementation/LOCAL-AI-L01-MODEL-MAPPING.md` section 5; contract:
`KERNEL-AND-SECURITY-CONTRACT.md`, "L01 S1 artifact window".

## Commands

```sh
python3 -B tools/build.py --kernel-feature native-ai-artifact
python3 -B userspace/tests/test_artifact_probe.py --elf "$NOS_BUILD_DIR/users/artifact_probe.elf"
python3 -B tools/run_ai_artifact.py      # raw QEMU exit 33, AIART:PASS
```

`NOS_BUILD_DIR` must be inside the checkout. The runner publishes
`native-ai-artifact-result.json` in the build directory. This directory keeps the raw
serial output and a summary without local paths (`summary.json`: hashes of the
source, kernel, loader and probe, the test-stub digest, and the checks).

## What the run shows

On one CPU in QEMU TCG (`qemu64`, 256 MiB), every line below is a separate marker in
`serial.txt`, which the runner checks for exact order and values:

- **Budget and frames.** The kernel fills a 3,072-page synthetic artifact (12,578,824
  bytes, more than `USER_QUOTA`) and seals it. Budget + 1 pages and one extra page
  after filling are refused without taking a frame. Seven shared tables are built
  and audited: every leaf is `PRESENT|USER|NX` with exactly one read-only alias.
- **Principals.** The application peer never receives either right; it is refused
  before the capability engine is touched (B condition 2). The verifier cannot also
  obtain `ARTIFACT_MAP` (B condition 1).
- **Read and verify refusals.** These are all refused, and no byte is written:
  - mapping before `Verified`;
  - a 64 KiB + 1 read;
  - an unaligned 64 KiB read whose 17th page is the probe's read-only guard page;
  - reading into, or verifying from, the window at `0x80000000`;
  - verifying before the whole artifact has been read.

  An unaligned 64 KiB read across 17 writable pages succeeds, and its bytes match.
  A digest with one flipped bit rejects the artifact for good.
- **Generations.** Release frees and zeroes all 3,072 frames. A new generation is
  refused while the holder's generation-1 grant survives. That stale grant maps
  nothing (`-10`), and a closed handle maps nothing (`-4`).
- **Mapping.** Generation 2 is read in full (193 calls), verified and mapped
  read-only into the holder. The holder scans all 1,572,353 words and the zero tail.
  These are refused: a second link, the window as an output or IPC buffer, the map
  right used for verify or read, and the reserved numbers `0xA4` and `0xAF`.
- **Peer and faults.** The peer gets `-4` for map, read and derive. Its PDPT entry 2
  stays empty, and a read of the window faults with `#PF` code 4. The holder's
  write faults (code 7) and instruction fetch faults (code 21, RIP = CR2).
- **Unlink and recovery.**
  - Closing the map handle while linked unlinks the window and drops the grant; the next access faults (code 4) (K review of #703).
  - Window audits run again after the full scan and tolerate only the hardware Accessed bit; Dirty must be clear.
  - Exit and fault unlink before the address space is destroyed (counted).
  - After an unmap, the next access faults (code 4), so the translation is gone.
  - A new lifetime in the same slot that presents the old handle value gets `-4`.
  - At the end, both generations are released, the capability engine is empty, and
    every frame is back.

Repetitions: 3 local passes at the source in `summary.json`, after K's review changes;
3 earlier passes at prior revisions of the same branch. Hosted CI has no step for this
profile yet.

## Limits

- The reference digest is a host SHA-256 of the public pattern, built in as a
  **test stub**. No component hashes at runtime, so this is not integrity evidence;
  the S2 ring-3 verifier is the next slice.
- No model bytes, no block-service loader, no weight pool, no inference.
- QEMU only, one CPU: no physical hardware, SMP, PCID/PGE, sleep/wake or performance
  claim.
- No separate negative boot fires the `Paging::destroy` assertion for a still-linked
  window. K waived it: the path is unreachable behind `detach`'s PDPT[2]==0 check,
  and exit/fault-while-linked stages cover it
  (https://github.com/BaryonOS/BaryonOS/pull/703#issuecomment-7343467266).

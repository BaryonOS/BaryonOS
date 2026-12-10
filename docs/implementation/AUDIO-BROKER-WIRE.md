# Session audio broker wire (H03, Friday candidate)

Status: proposal for A04 review (A) and Security Floor review (B). Owner: H.
Scope: the `native-window-session` candidate, playback only, a single client.
This text defines a contract; no implementation or native evidence exists yet.

## Roles and authority

- **Broker** (ring 3, `services/`): the only holder of the AUDIO object, which the
  bootstrap manifest issues exactly once (row 5, ADR-H-AUDIO-HW-OWNER-20261127). Only
  the broker calls `0xC0`/`0xC1`. A client `0xC1` is refused (F19).
- **Client** (A's player): receives one ordinary IPC endpoint send right to the
  broker from the session bootstrap. It receives no AUDIO right, no device
  window, and no shared memory.
- The broker copies PCM bytes **by value** out of IPC payloads into its own
  staging period, then into the kernel PCM window. No client pointer, length or
  offset is ever used as a DMA address. The device only reads the pinned window.
- **No capture.** There is no microphone path. Every capture or unknown operation
  returns `NoSys`.

## Format

Only 48 000 Hz, s16le, two channels (4 bytes per frame). There is no resampling
and no mixing. The period is fixed at 480 frames (10 ms, 1 920 bytes, equal to the
driver's `FIXTURE_PERIOD_BYTES` and below `MAX_PERIOD_BYTES` = 2 044). The broker
queues at most `TX_SLOTS` = 4 periods.

## Messages

An IPC payload is at most 256 bytes (`sdk/runtime` `MAX_PAYLOAD`). Byte 0 is the
opcode. Integers are little-endian. Each reply starts with a status byte.

| Op | Request | Reply on `Ok` | Other statuses |
| --- | --- | --- | --- |
| `0x01` OPEN | `rate:u32 = 48000, channels:u8 = 2, format:u8 = 1 (s16le)` | `handle:u32, period_frames:u16 = 480, period_bytes:u16 = 1920, queue_periods:u8 = 4` | `Invalid` for any other format; `Busy` while a stream is open |
| `0x02` WRITE | `handle:u32, offset:u16, len:u16, data[len]` with `len ≤ 240` | none | `Invalid` if the handle is wrong, `len = 0`, `len % 4 ≠ 0`, `offset ≠ bytes staged so far` or `offset + len > 1920` |
| `0x03` COMMIT | `handle:u32` | `queued:u8` | `Invalid` if staged ≠ 1 920; `Busy` if 4 periods are queued (staging is kept and the client retries) |
| `0x04` DRAIN | `handle:u32` | none (queue empty) | `Busy` while periods remain; the client retries |
| `0x05` CLOSE | `handle:u32` | none | `Invalid` on a second close; queued periods are dropped |
| `0x06` STAT | `handle:u32` | `queued:u8, submitted:u32, underruns:u32` | `Invalid` for a bad handle |

The status bytes are: `0` Ok, `1` Invalid, `2` Busy, `3` Denied (no stream
right), `4` Revoked (the stream was taken away, so the client stops), `5` Io
(device error or quarantine), and `6` NoSys (unknown operation, capture or
volume).

- **Stop** is CLOSE. Volume is `NoSys` in the candidate.
- **A short final period** is padded with silence by the client.
- **Underrun** is a STAT counter, not an error.
- A request with trailing bytes beyond its defined length is `Invalid`.
- **Staging after an error** (A-989-a). An `Invalid` WRITE or COMMIT discards
  the staged bytes, so the client restarts the period at offset 0. A `Busy`
  COMMIT keeps the staging.
- **DRAIN never blocks the broker** (A-989-d). The broker answers at once.
  The client bounds its retry loop by monotonic time, not by a try count:
  `queue_periods` × 10 ms × 4 = 160 ms from the first DRAIN, yielding between
  tries, and reports `Io` after the bound. Yield duration varies under TCG, so a
  fixed number of yields is not a time bound.
- **Error replies are exactly one byte** (the status). A reply of any other
  length for a non-`Ok` status, or an `Ok` reply whose length differs from the
  table, is a protocol error; the client maps it to `Io` and stops.
- **The period shape is fixed.** An `OPEN` reply other than 480 frames,
  1 920 bytes and `queue_periods` ≤ 4 is a protocol error; the client does not
  adopt it and maps it to `Io`.
- **WRITE is never `Busy`.** Staging holds one period, so WRITE answers only
  `Ok`, `Invalid`, `Revoked` or `Io`. Backpressure is signalled only by
  `COMMIT` and `DRAIN`.

## Fail-closed behaviour

- **Broker exit.** The kernel exit fence completes before the window is
  reclaimed, and the window is zeroed before the pool is reused (row 6, B
  condition 2). No stale period is played. The client sees no wire status:
  `call` on the dead endpoint returns `sdk/runtime` `Error::Kernel(code)`
  (A-989-b). The exact code is pinned on the broker head by a native
  negative. The client maps it to `Io` and stops.
- **Device fault or quarantine.** Every open stream returns `Io` from then on.
  Nothing is retried silently.
- **Logs.** Logs carry no PCM bytes, only counters and markers.

## Bootstrap (open, A-989-c)

The client reads the broker send right from a fixed bootstrap word, never from a
payload. H proposes the slot and writes the broker and client manifest lines
under H's session audio feature. R folds that feature into the window-session
line. The slot number is fixed on the broker head.

## Candidate evidence (planned)

The candidate runs `--av` on the window-session line (virtio-snd 00:08.0 into
`out.wav`). Pass criteria:
- the ordered broker markers `AUDIO:BROKER:READY`, `AUDIO:OPEN:PASS`,
  `AUDIO:COMMIT:<n>`, `AUDIO:DRAIN:PASS` and `AUDIO:CLOSE:PASS`, with raw exit 33;
- WAV payload ≤ committed bytes, with each frame either silence or the client's
  block modulo the period.

**Open measurement.** One period takes 8 WRITEs plus 1 COMMIT. Whether TCG IPC sustains
about 900 messages per second is not measured. If it does not, the fallback is a
larger single-period payload once the IPC limit allows it, not shared memory.

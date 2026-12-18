# Audio player client behind a broker adapter

Task A-AUD-1. `no_std`, `forbid(unsafe_code)`, no allocation in this crate
(the `audio-clip` dependency links `alloc` but its parser does not allocate).

**Evidence level: host tests only.** The broker adapter (`src/broker.rs`)
and its wire module (`src/wire.rs`) follow
`docs/implementation/AUDIO-BROKER-WIRE.md` and are tested against a fake
broker (`tests/broker.rs`). There is no native transport and no QEMU case:
the broker bootstrap slot is pending (A-989-c), so `broker_slot()` returns
`NoSys` until H fixes the bootstrap word.

## Behaviour

- The WAV is parsed and validated by `sdk/examples/audio-clip`; its errors are
  reported as `PlayError::Wav`. Anything other than 48 kHz signed 16-bit
  stereo PCM is `PlayError::Unsupported`: the broker does not resample.
- `set_volume_percent` changes the next unsubmitted period on this player.
  Gain is linear from 0 (silence) to 100 (unchanged, the default). Signed
  samples round toward zero. Out-of-range values and closed streams return
  `Invalid`. This does not change the device volume or broker protocol.
- One `Sink::submit` per period of exactly `period_frames()` frames; only the
  final short period is zero-padded. Splitting a period on the wire is the
  adapter's job.
- `Busy` from `submit` is retried `BUSY_RETRIES` times, then reported.
  `Busy` from `drain` is retried `DRAIN_RETRIES` times, then reported as `Io`.
  The player never sleeps; each call may block or yield in the adapter.
- `Revoked` or `Denied` stops at once with no further sink call. Other errors
  close the stream and report the first error. No error becomes `Ok`.
- End of data: drain, then close. `stop()` closes at the period boundary
  without draining. An empty data chunk submits nothing, drains and closes.

## Broker adapter

- One period is eight WRITEs of 240 bytes at offsets 0, 240, ... then one
  COMMIT. Length rules are checked before a request is sent.
- An `Invalid` WRITE or COMMIT restarts the period at offset 0 once, then
  `Invalid` is reported. A `Busy` COMMIT keeps the staging: the player's
  retry sends only COMMIT. `Busy` from COMMIT yields first.
- WRITE is never `Busy` on the wire: a `Busy` WRITE is a protocol error,
  reported as `Io`, and stops the adapter.
- DRAIN retries `Busy` itself, with a yield between tries, until the queue is
  empty or `DRAIN_BOUND_MS` (160 ms) of monotonic time has passed since the
  first DRAIN; then `Io`. The clock comes from the transport, so host tests use
  a fake clock. The player's `DRAIN_RETRIES` bound applies to other sinks.
- Replies are checked for their exact length and status; a short, long,
  empty or unknown-status reply, an OPEN reply with another period shape, or
  a queue above four periods is `Io`.
- A failed kernel call (broker exit) is `Io`. After `Io` or `Revoked` the
  adapter sends nothing more, not even CLOSE.
- The broker send right comes from the bootstrap word
  `BROKER_BOOTSTRAP_SLOT`, never from a payload; the transport is the only
  native piece still to write.

## Checks

```sh
cargo +1.100.0 test --locked --manifest-path sdk/examples/audio-player/Cargo.toml --target-dir "$PWD/target"
cargo +1.100.0 clippy --locked --manifest-path sdk/examples/audio-player/Cargo.toml --target-dir "$PWD/target" --all-targets -- -D warnings
cargo +1.100.0 fmt --manifest-path sdk/examples/audio-player/Cargo.toml --all -- --check
cargo +1.100.0 build --locked --manifest-path sdk/examples/audio-player/Cargo.toml --target-dir "$PWD/target" --lib --target x86_64-unknown-none
```

# Audio player client behind a broker adapter

Task A-AUD-1. `no_std`, `forbid(unsafe_code)`, no allocation in this crate
(the `audio-clip` dependency links `alloc` but its parser does not allocate).

**Evidence level: host tests only.** No broker, no IPC, no native QEMU case
yet. The real `Sink` adapter follows once the session audio broker interface
(Specialist H) is final; only that adapter may change then.

## Behaviour

- The WAV is parsed and validated by `sdk/examples/audio-clip`; its errors are
  reported as `PlayError::Wav`. Anything other than 48 kHz signed 16-bit
  stereo PCM is `PlayError::Unsupported`: the broker does not resample.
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

## Adapter contract (draft, broker H #989, not implemented here)

The adapter must restart a period from offset 0 once after an `Invalid`
WRITE/COMMIT (then report `Invalid`), retry only COMMIT on `Busy`, map a
runtime `Error::Kernel(_)` after broker exit to `Io`, and take the bootstrap
slot as a constructor parameter, never a constant.

## Checks

```sh
cargo +1.100.0 test --locked --manifest-path sdk/examples/audio-player/Cargo.toml --target-dir "$PWD/target"
cargo +1.100.0 clippy --locked --manifest-path sdk/examples/audio-player/Cargo.toml --target-dir "$PWD/target" --all-targets -- -D warnings
cargo +1.100.0 fmt --manifest-path sdk/examples/audio-player/Cargo.toml --all -- --check
cargo +1.100.0 build --locked --manifest-path sdk/examples/audio-player/Cargo.toml --target-dir "$PWD/target" --lib --target x86_64-unknown-none
```

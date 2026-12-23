# Native BYUF project service

Two ring-3 programs for the desktop TEST profile. No boot profile starts them
yet, so nothing here is native acceptance evidence.

- `project-service` owns the key, random and volume endpoints of one user's
  projects and answers requests through `sdk/byuf-service`. See
  `ADR-BYUF-PROJECT-SERVICE-20261222`.
- `project-probe` is a TEST client in place of Files. Never ship it.

`src/lib.rs` holds the startup words and the init messages; `Config::read`
refuses a missing, partial or contradictory set.

## Start and control

Init sends one byte with the tag `CONTROL`: 1 generates the three keys, 2 says
that the key state is durable, 3 says that projects are unavailable because the
key state is damaged, wrong or not stored. After 1 the service answers 1 and
waits for 2 or 3. It uses neither the key nor the volume session
before the first message. With 2 it also requires exactly three keys in its
domain. A 3 or a key error sets word 40 to 2 and every request gets `Unavailable`.

The shell has a send handle to the endpoint that receives from Files, and the
service has one send handle to the shell (word 80, with the PID in word 160). It
tries to send a question once per round and never waits for the shell. A question
that still counts is sent again every ten seconds, which also finds a shell that
has ended. Without a shell (both words are zero) nobody can allow anything, so a
restore, a recovery and an export are always refused.

When a peer has ended, closed its endpoint or left its queue full for a second,
its reply is dropped and word 488 counts it. The service goes on for the others.
An undelivered reply to Files closes its project without saving. A question
that cannot reach the shell because it has ended is withdrawn.

## Probe

Each boot opens one fixed object, checks that the text belongs to its revision,
tries a forged handle, a stale revision and an unapproved restore, saves the
next revision and reads it back. Word 480 is the revision found, 488 the
revision saved, 496 is 1 after success, 240 the step that failed. When the service answers that
projects are unavailable, 496 is 2. Both end with exit code 0, a failure or 60
seconds without a reply with 1.

In this profile the probe takes the place of Files. The service is the only
client of its volume domain and of the key service.

## Memory

The service has a private heap of 1.5 MiB and a stack budget of 48 KiB, for a
process stack of 64 KiB. `build.py` refuses a program with a function that uses
32 KiB of stack or more: the compressor state takes 64 KiB and must stay on the
heap. The largest static path over direct calls is 20.5 KiB. Both programs need `ipc_wait`
(ABI 1.10 or later).

## Commands

```bash
cargo +1.100.0 test --locked --manifest-path sdk/examples/project-service/Cargo.toml
python3 -B sdk/examples/project-service/build.py --bin project-service
python3 -B sdk/examples/project-service/build.py --bin project-probe
```

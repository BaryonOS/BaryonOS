# SESSION-PROBE — A03 session principal, four CPL3 processes, one ELF

Standalone `no_std` probe for the TEST kernel profile `test-session-principal`
(GOLF K-KERNEL box K1c, A03 box 3). The binding contract (roles, startup words,
message tags, protocol steps, expected error codes and result words) is
`docs/implementation/A03-SESSION-KERNEL-FIXTURE.md`; this file only describes
the probe. The session service is a labelled TEST stand-in and "authenticated"
means the kernel bootstrap opened the first session. No allocator, new
dependencies, privileged I/O, display, entropy, network or personal data.

The probe reuses `../materiaal/linker.ld` (RX entry at `0x40000000`, private
RW startup page at `0x40010000`) and the scalar build flags of
`../ipc-wait-probe`. `_start` executes `cld`, checks SysV entry
`RSP % 16 == 8` and jumps to Rust.

## Roles and startup words

DATA word 0 selects the role: 0 S (service, `SESSION_ISSUE`), 1 O (observer,
`SESSION_OBSERVE`), 2 A (app bound to session K, no rights), 3 H (helper, no
rights). Offsets 56–104 carry the handles, key K, PIDs and endpoints listed in
the contract. All handles pass through `Handle::from_raw`; A and H present the
forged copy of S's issue handle value at offset 72.

Two contract gaps are handled explicitly: A has no own-PID word and H has no
key word, so A calls `session_of(forged, word 104)` and H calls
`session_query(forged, word 64)` (both 0 today). The forged handle is refused
with `BadHandle` before the PID or key is examined.

## Protocol

Steps 1–7 follow the contract. Messages carry the contract tag; only NEWKEY
has a payload (one little-endian `u64`). Every receive checks the exact tag,
payload length, zero delegated capabilities and the kernel-supplied sender
(S checks A's PID from offset 72 and pins O's PID from O_READY; O pins S's PID
from LOCKED and rejects its own, A's and H's PIDs). Sends and receives retry
`EAGAIN` with `yield_now` for at most 100 000 rounds.

Session records are five words `[key, user_id, state, unlock_epoch,
switch_epoch]` (A03 spec revision 4); `switch_epoch` is 0 in every step because
only one session is live at a time. O runs its unbound-H check first in step 3:
H exits on its own after step 2 and would then read as `Closed`.

The two malformed-argument refusals of `0xD0` (nonzero fourth argument →
`Invalid` -1, `out_ptr = 0` → `Fault` -3) use a local raw `int 0x80` wrapper in
`main.rs` with the SDK register contract and `decode_return`; the first also
checks that the refused call left a sentinel output buffer untouched.

## Results

Word 240 is the last step reached, word 248 is 1 only when every check of the
role passed. Success exits 0; any failed check, refused startup word or panic
exits with the current step number. A never exits: it loops on its own
`a_recv` (never sent to) until `session_retire` ends it in step 6. The kernel
observer, not this probe, decides acceptance.

## Build and checks

```sh
python3 -B sdk/examples/session-probe/build.py
cargo +1.100.0 test --offline --locked --manifest-path sdk/examples/session-probe/Cargo.toml
cargo +1.100.0 clippy --offline --locked --manifest-path sdk/examples/session-probe/Cargo.toml --all-targets -- -D warnings
cargo +1.100.0 fmt --manifest-path sdk/examples/session-probe/Cargo.toml -- --check
```

`build.py` uses the pinned 1.100.0 compiler and its matching `rust-lld`,
respects an explicit `CARGO_TARGET_DIR` (default `target/session-probe-host`)
and prints the ELF hash and segments from `tools/build_users.py::inspect_user`.
`tools/build.py --kernel-feature test-session-principal` builds it into
`$NOS_TARGET_DIR/session-probe` and embeds it as both `NOS_SDK_APP_ELF` and
`NOS_SDK_SERVICE_ELF`; `tools/run_session_principal.py --case normal` boots
that image. A host test or native build is not native runtime evidence.

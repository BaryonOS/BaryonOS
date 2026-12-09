# H03-T3b row 5: TEST-only AUDIO right and `0xC0 audio_status`

Source: `de6b56b4` on `claude/h03-audio-right-row5-20261209`: main after #896
(`56390676`) merged once into the row-5 branch. The row-5 delta against main has the
same `git patch-id --stable` as `a67aa945..eae21c42` (`991aed48`). The contract is
[ADR-H-AUDIO-HW-OWNER-20261127](../../DECISIONS.md#adr-h-audio-hw-owner-20261127)
B1/B2: one manifest-only, non-delegable AUDIO output right, held only by the
ring-3 audio broker, with no DMA, MMIO or device access. The slice
specification is on
[#564](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7547082468);
B's pre-review GO and conditions C1–C3 are on
[#564](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7547291386).
No PCM path is part of this row.

The [compact run record](run.json) keeps the source, profile, ordered markers,
raw exit, image hashes, the row 2–4 controls and the mutation results. Raw
logs stay outside the repository.

## What runs

`test-h03-audio-right` is `test-h03-audio-ipc` (row 3) plus the right. It uses
the same manifest, the same four capless ingresses and the same M4 `ipc_probe`
scripts. The kernel writes each script before user start, the probe stops on
the first result that differs from its row, and the kernel compares every
recorded result against its own copy.

| Marker | Proven in this run |
| --- | --- |
| `H03:RIGHT:ISSUE_ONCE` | The manifest creates one AUDIO object for the broker. A second `create_audio` for the broker and one for client 0 both return `Quota`, with identical engine statistics before and after (B C2: the bootstrap manifest is the only issuer). |
| `H03:RIGHT:BROKER_STATUS` | The broker's `0xC0` on its AUDIO handle returns RAX=0, RDX=0. `0xC1` returns `-2`, and `0xC0` with a nonzero unused argument returns `-1`. |
| `H03:RIGHT:CLIENT_REFUSED` | Client 1 calls `0xC0` with each of its five own handles (both ingress SEND handles, the derivable control handle, its reply RECV and its token SEND): each returns `Type`. Handle 0 returns `BadHandle`. `audio_status` wraps every call, successful or not, in the CE4 authority snapshot and asserts that nothing changed (B C3). |
| `H03:RIGHT:NO_DERIVE` | The broker's `derive` of its AUDIO handle returns `Invalid`. |
| `H03:RIGHT:NO_TRANSFER` | The broker's `send` on an ordinary client-owned endpoint, with the AUDIO handle attached, returns `Invalid`. That message has its own tag, and client 0's next receive on the same endpoint gets the broker's ordinary reply, so nothing was queued and capless traffic there is unchanged. |
| `H03:RIGHT:EXIT_ENDED` | After broker exit, `check_audio` on the broker's PID and handle fails, and no AUDIO object is live or retired. |
| `H03:IPC:CLEANUP` | As in row 3: no processes, handles, nodes, endpoints or queued messages remain, and the frame count is back at its baseline. |

All row 3 markers (`H03:IPC:*`) still pass in the same run.

Two changes reach the other H03 profiles. In `test-h03-audio-ipc`, client 1
calls `0xC0` and gets `-2`, which pins `ENOSYS` outside row 5. In
`test-h03-audio-full`, client 0 also sends a two-cap attachment to the
saturated data ingress and gets `Access` before `Again` (B's n1 on #896). The
`Plan::recv` and `Plan::marks` fields are now gated on the profiles that read
them, which removes the row-3 profile's `dead_code` warning.

## Checks

| Check | Result |
| --- | --- |
| `python3 -B tools/build.py --kernel-feature test-h03-audio-right`, then `run_h03_audio.py --case right` | exit 0; exact ordered marker sequence; raw QEMU exit 33 |
| The same for `full`, `ipc` and `bootstrap` (controls) | exit 0 each; raw QEMU exit 33; same source fingerprint `3c860537`; all four kernel images byte-identical to the pre-merge run |
| Mutation: `audio_status` returns success without `check_audio` | caught; client 1 row 0 returned 0 instead of `Type`, raw 35 (on `276ead65`, not committed) |
| Mutation: `AUDIO_RIGHTS` includes `TRANSFER` | caught; broker row 3 returned -5 instead of `Invalid`, raw 35 (on `276ead65`, not committed) |
| Rebuild of `test-h03-audio-right` on `276ead65` | kernel image byte-identical across two builds |
| `cargo +1.90.0 test --locked -p capability-core` | 118 passed, 1 ignored |
| `cargo +1.90.0 clippy --locked -p capability-core --all-targets -- -D warnings` | exit 0 |
| `cargo +1.90.0 test --locked --manifest-path sdk/Cargo.toml -p nieuw-os-sdk-runtime` | exit 0 |
| `cargo +1.90.0 fmt --manifest-path kernel/Cargo.toml -- --check`; `cargo +1.90.0 fmt --all -- --check` | exit 0 |
| `python3 -B -m unittest tools/tests/test_h03_audio_bootstrap.py` | exit 0 (CE3 now allows exactly the four H03 features) |

## Not run and limits

- This is TEST-only QEMU evidence on one CPU (`pc-q35-8.2`, TCG). It exercises
  no PCM output, no virtio-snd device path and no physical audio.
- The client refusal rows run on client 1 only, because client 0's script is
  at the 32-row probe limit. Client 0 holds the same kinds of handle.
- Close of the AUDIO handle by the broker is covered by the host tests in
  `crates/capability-core` only; natively the object ends through broker exit.
- No hosted native job runs this profile. Adding one needs a CI-owned pin.
- `kernel-core` and the full `tools/tests` suite were not re-run, because this
  change does not touch them.
- K allocates the bit and the block. A reviews the SDK `Rights::AUDIO` mirror.
  No criterion acceptance and no score change are claimed.

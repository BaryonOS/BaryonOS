# H03-T3b row 4: TEST-only full receiver on a saturated audio data ingress

Source: `84d5faf4011f79ddcb9b624e25fca660f8ab8738` on
`claude/h03-audio-full-row4-20261209`, a merge of main `769eed7a` into the
row-4 head `ae1a9d4a`. Row 3
([h03-audio-ipc-20261209](../h03-audio-ipc-20261209/README.md)) landed as
#883 in that main commit. The contract is the full-receiver requirement in
[ADR-H-AUDIO-HW-OWNER-20261127](../../DECISIONS.md#adr-h-audio-hw-owner-20261127):
- full-receiver tests preserve resources and keep later capless control and
  data delivery working (B's acceptance in
  [#564](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7227589916):
  one- and two-cap attachments refused with the receiver table full, then
  capless delivery on those queues);
- control, including Flush, makes bounded progress while data queues are
  saturated.

The [compact run record](run.json) keeps the source, profile, ordered markers,
raw exit, image hashes and the row 2 and row 3 controls. Raw logs stay outside
the repository.

## What runs

The `test-h03-audio-full` profile is `test-h03-audio-ipc` plus a different
script. It uses the same isolated manifest, the same four capless ingresses and
the same M4 `ipc_probe` for the broker and both clients. As in row 3, the
kernel writes each script before user start and keeps its own copy. The probe
stops on the first result that differs from its row, and the kernel then
checks every recorded result against its copy (`RESULT_TABLE`). That check now
also compares each row's second and third syscall argument, not only the
operation and first argument (B's non-blocking n1 on #883).

Before user start, the kernel fills every free slot of the broker's handle
table by delegating SEND|DERIVE handles from a client-owned token root, until
the engine returns `Quota`. Each client also gets its own SEND|TRANSFER token,
so its attachments would pass ordinary `send`; at the ingresses only the
capless rule refuses them.

| Marker | Proven in this run |
| --- | --- |
| `H03:FULL:RECEIVER_TABLE` | The broker's first and last syscalls, a derive that needs one free slot, both return `Quota` (-7), so the table is full before and after every capless receive below. Each of the four ingresses refuses a one-cap and a two-cap attachment of the client's transferable token with `Access` (-5). |
| `H03:FULL:SATURATED` | Client 0 sends exactly `QUEUE_CAPACITY` (16) capless data messages to its data ingress, each returning 0. The next send returns `Again` (-8) immediately. |
| `H03:FULL:REFUSE_ON_FULL` | A transferable attachment sent to the full data ingress is still refused with `Access` (-5). The capless refusal takes precedence over the full-queue check. CE4's authority-snapshot assert in `m4::syscall` checks every failed call for side effects. |
| `H03:FULL:CONTROL_PROGRESS` | Client 0 sends Flush on its control ingress only after the `Again`. The broker receives it before draining anything, so Flush progresses while the data lane is full. Client 0 then receives the Flush acknowledgement. |
| `H03:FULL:OTHER_CLIENT` | Client 1's control and data messages and the broker's reply are delivered before client 0's lane is drained. |
| `H03:FULL:DRAINED` | On Flush, the broker receives exactly 16 data messages without retry, then gets `Again`. Neither the refused nor the `Again` send was queued. |
| `H03:FULL:RESUMED` | After the drain, a new data message from client 0 is delivered to the broker. |
| `H03:IPC:CLEANUP` | After broker exit and client cleanup, the engine has no processes, handles, nodes, endpoints or queued messages left, and the frame count is back at its baseline. |

Flush here means a broker-side drain, which is the protocol meaning used in
this fixture. There is no kernel Flush primitive.

## Checks

| Check | Result |
| --- | --- |
| `python3 -B tools/build.py --kernel-feature test-h03-audio-full`, then `run_h03_audio.py --case full` | exit 0; exact ordered marker sequence; raw QEMU exit 33 |
| `python3 -B tools/build.py --kernel-feature test-h03-audio-ipc`, then `run_h03_audio.py --case ipc` | exit 0; raw QEMU exit 33 (row 3 control after the shared refactor) |
| `python3 -B tools/build.py --kernel-feature test-h03-audio-bootstrap`, then `run_h03_audio.py --case bootstrap` | exit 0; raw QEMU exit 33 (row 2 control) |
| Mutation: the broker drains one message fewer | caught; broker result mismatch, raw 35 (not committed) |
| Mutation: `Engine::send` checks for a full queue before the capless refusal | caught; client 0 got -8 instead of -5, raw 35 (not committed) |
| `python3 -B -m unittest tools/tests/test_h03_audio_bootstrap.py` | exit 0 (CE3 now allows exactly the three H03 features) |
| `cargo +1.100.0 fmt --manifest-path kernel/Cargo.toml -- --check` | exit 0 |
| `python3 -B tools/ci_impact.py validate .github/ci-impact.toml`; `coverage --strict` | exit 0 |

## Not run and limits

- This is TEST-only QEMU evidence on one CPU. It exercises no PCM output, no
  virtio-snd device path and no physical audio.
- The receiver table is filled through the engine's own delegation path; the
  quota checks bound it, but no kernel-internal slot count is printed.
- Saturation is shown on one client's data lane. A saturated control lane and
  timing bounds in ticks are not measured, and the scheduler interleaving is
  the default.
- No hosted native job runs this profile. Adding one needs a CI-owned pin.
- `kernel-core` and the full `tools/tests` suite were not re-run, because this
  change does not touch them.
- Row 3 (#883) is on main. K and B review of the exact head is pending. No criterion acceptance and no score change are claimed.

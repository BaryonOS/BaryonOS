# H03-T3b row 3: TEST-only ring-3 request/reply over the audio ingresses

Source: `449b3b6059a3e7f6d850f7b0df7e78463e3956e4` on
`claude/h03-audio-ipc-row3-20261209`, on top of row 2
([h03-audio-bootstrap-20261204](../h03-audio-bootstrap-20261204/README.md)).
The contract is the four-endpoint narrowing in
[ADR-H-AUDIO-HW-OWNER-20261127](../../DECISIONS.md#adr-h-audio-hw-owner-20261127)
and the conditional Security Floor design GO (CE1–CE4) in
[issue #564](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7408303306).
[The compact run record](run.json) retains the source, profile, ordered
markers, raw exit and image hashes; raw logs remain outside the repository.

## What runs

The isolated `test-h03-audio-ipc` profile (`test-h03-audio-bootstrap` plus
scripted IPC) runs the existing M4 `ipc_probe` as broker and both clients.
The kernel writes every script before user start and keeps its own copy. The
probe compares each actual syscall result with its row and stops on the first
mismatch; the kernel then independently checks every recorded result against
its copy (`RESULT_TABLE`).

| Marker | Proven in this run |
| --- | --- |
| `H03:IPC:REFUSE:C<c>:L<l>` | Each of the four ingresses refuses a one-cap and a two-cap attachment from ring 3 with `Access` (-5); each refusal row names that ingress. Capless control and data requests are delivered, and the broker then gets `Again` (-8) on both lanes, so nothing refused was queued. |
| `H03:IPC:CE2_DERIVED` | A SEND handle derived from a SEND\|DERIVE control-ingress handle is still refused (-5). |
| `H03:IPC:ORDINARY_TRANSFER` | On ordinary endpoints, handle 0 gives `BadHandle` (-4) while the same message gives -5 at an ingress. The exact attachment the ingresses refuse is delivered on ordinary IPC with SEND rights. The broker transfers a real SEND capability to client 0 on its ordinary reply, and client 0 uses it. |
| `H03:IPC:CE1_CLOSED` | After the broker closes its last RECV on one ingress, and the client closes its own ordinary token endpoint, a bad attachment reports `Closed` (-9) on both: the dead-endpoint precedence is unchanged. |
| `H03:IPC:EXIT_REVOKED` | After broker exit, the ingress and the ordinary handle the broker transferred both report `Revoked` (-10). |
| `H03:IPC:CLEANUP` | All engine processes, handles, nodes, endpoints and queued messages are gone, and the frame count returns to its baseline. |

CE4 (no partial effect on refusal) is enforced on every failed syscall by the
existing authority-snapshot assert in `m4::syscall`. CE3 (production absence)
is the widened host test, which allows exactly the two H03 features.

## Design deviations from the 9 December handoff

- The broker already owns `MAX_OWNED_ENDPOINTS` (4): the four ingresses. A
  broker-owned ordinary endpoint is therefore impossible, so the ordinary
  control uses the client-owned reply and token endpoints. This quota bounds
  the real broker design; it is reported to K as an interface question.
- `bootstrap_delegate` records the broker as issuer of each client ingress
  node, so after broker exit a send returns `Revoked`, not `Closed`. The real
  `Closed` case is therefore produced before exit (see `CE1_CLOSED`), and
  client 1 signals the broker before the broker exits, so the two cases
  cannot race.

## Checks

| Check | Result |
| --- | --- |
| `python3 -B tools/build.py --kernel-feature test-h03-audio-ipc` | exit 0 |
| `python3 -B tools/run_h03_audio.py --case ipc` | exit 0; exact ordered marker sequence; raw QEMU exit 33 |
| `python3 -B tools/build.py --kernel-feature test-h03-audio-bootstrap`, then `run_h03_audio.py --case bootstrap` | exit 0; raw QEMU exit 33 (row 2 control) |
| `python3 -B tools/build.py --kernel-feature native-sdk-app`, then `run_sdk_app.py --case normal` | exit 0; raw QEMU exit 33 (SDK profile control) |
| Mutation: one ingress created with `create_endpoint` | caught; `H03:BOOTSTRAP:FAIL:INGRESS_ATTACHMENT`, raw 35 (not committed) |
| Mutation: broker does not close the data ingress | caught; client 1 row 16 got -5 instead of -9, `FAIL:UNEXPECTED_EXIT`, raw 35 (not committed) |
| `python3 -B -m unittest discover -s tools/tests -p test_h03_audio_bootstrap.py` | exit 0 |
| `cargo +1.100.0 fmt --manifest-path kernel/Cargo.toml --all -- --check` | exit 0 |
| `cargo +1.100.0 test --locked -p kernel-core` | exit 0; 89, 12 and 1 passed |
| `python3 -B tools/ci_impact.py validate .github/ci-impact.toml`; `coverage --strict` | exit 0; strict status clean |
| `python3 -B -I tools/privacy_diff_scan.py --base origin/main --head HEAD` | exit 0; no findings |
| `python3 tools/progress.py --check` | exit 0; 46/100 |

## Not run and limits

- This is TEST-only QEMU (TCG, one CPU) evidence. No PCM output, virtio-snd
  device path or physical audio is exercised.
- The ADR's full-receiver, saturated-queue and bounded Flush-progress
  negatives are not covered by this row.
- No hosted native job runs this profile; adding one needs a CI-owned pin.
- The full `tools/tests` suite had 11 local failures in the agent-isolation,
  agent-pipeline and roadmap-runner tests, all from a local Git environment
  override ("Git environment overrides require a verified controller
  adapter"); this change does not touch those files. Hosted CI is the
  reference.
- Kernel clippy was not run separately; the kernel build produced no new
  warnings.
- K and B review of the exact head is pending. No criterion acceptance and no
  score change are claimed.

# H03-T3b row 2: TEST-only audio ingress bootstrap

Source: `30705c64f106bb0627444e4d92025ae6bedcfb30` on
`codex/h03-capless-fixture-20261204`. The tested source fingerprint is
`10b88438aa23dd52199bd4855556f481839e25e6a66d0eb25275a0f40eef6d7d`.
The contract is the four-endpoint narrowing in
[ADR-H-AUDIO-HW-OWNER-20261127](../../DECISIONS.md#adr-h-audio-hw-owner-20261127)
and the [K write-set decision](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7393590262).

The isolated `test-h03-audio-bootstrap` profile creates three processes and
exactly four broker-owned capless ingresses (ordinary and assistive client,
control and data), plus one ordinary reply endpoint per client. The kernel
fixture checks SEND/RECV separation and the `Access` refusal for one and two
attachments at each of the four ingresses. It checks that aggregate engine
statistics remain unchanged after each refusal. The fixture then exits before
ring-3 execution. [The compact run record](run.json) retains the source,
profile, markers, raw exit and image hashes; raw run logs remain outside the
repository.

| Check | Result |
| --- | --- |
| `python3 -B -m unittest discover -s tools/tests -p test_h03_audio_bootstrap.py` | exit 0; one profile-isolation test |
| `cargo +1.100.0 test --locked -p capability-core` | exit 0; suites 115, 1, 7 and 3 passed; one ignored |
| `cargo +1.100.0 fmt --manifest-path kernel/Cargo.toml --all -- --check` | exit 0 |
| `python3 -B -m compileall -q tools/build.py tools/tests/test_h03_audio_bootstrap.py` | exit 0 |
| `python3 -B tools/build.py --kernel-feature test-h03-audio-bootstrap` | exit 0; 3 ELF load segments |
| `run_guest` from `tools/run.py`, requiring ordered boot, M2 and `H03:BOOTSTRAP:PASS` markers | exit 0; QEMU raw exit 33, no timeout, artifact binding passed |
| Existing `native-sdk-app` build and `tools/run_sdk_app.py --case normal` | exits 0 and 0; QEMU raw exit 33, normal SDK markers passed |
| `git diff --check` | exit 0 |

The native run used QEMU 10.2.1, OVMF, `pc-q35-8.2`, qemu64, single-thread
TCG, one CPU and 256 MiB. The run did not use physical hardware or a real
audio device. Its kernel and loader hashes are in `run.json`.

**Evidence limit:** This TEST-only boot fixture proves neither ring-3 broker
behavior nor ordinary IPC with attached capabilities. It does not exercise
saturated queues, bounded Flush progress, revocation, crash recovery, PCM/WAV
output or physical audio. Those require later native cases and exact-diff K
and B review. H03 and H02–H06 remain unaccepted; the score stays 46/100.

# B02 REL-05 S7: TEST domain-0 compare-and-extend (4 December 2026)

This is a native TEST slice, not B02, B04, or REL-05 acceptance. The tested
source is commit `8af1aa69d7f4edc3591017cc76726936fcd63833` on
`codex/b02-s7-anchor-extend-slice2-20261204`. A short `git archive` of that
commit had the same source-input SHA-256 as the B worktree:
`3b9b5d915a5915d91ee12fe475ae2e7e3acc64742034067c1580bf7870607f99`.
The archive was needed because the native swtpm socket path in the long B
worktree exceeded the Unix socket limit; the runner also correctly refused a
build directory outside its checkout. Neither failed attempt reached a guest.

## Current-head re-run after the main merge (9 December 2026)

Merge commit `226beb9663bb9763d47fec4e462c178ca33d75a2` brings main
`5d2fe7a1577c469cb2ad84aae896985fa43144c2` into the branch without conflicts.
The only main hunks in files this PR also changes are P04's
`test-system-nas-overview` features in `kernel/Cargo.toml`, `tools/build.py`
and two slot-4 arms in `kernel/src/m2/m3.rs`. They are compiled out of every
profile below and do not touch the `0xB1` dispatch, `tpm_fixture.rs`,
`wait_fixture.rs` or the SDK probe. The full receipt set was then re-run
sequentially on a `git archive` of the merge commit. Its source-input SHA-256
is `13cb200d44e4ad87877f0e23339eca3135d1ff14353f529f6a1bada84225cae1`, the
same value in the S7 build manifest and all eight native reports. The kernel
SHA-256 in the S7 manifest is
`87e4b63c82db83f1a51060ac961d763dad09f9e8d875c31833da6a167f0b229d`, with
three load segments.

| Command | Exit | Raw QEMU | Observation |
| --- | ---: | ---: | --- |
| `cargo +1.100.0 metadata --locked --offline --format-version 1` | 0 | — | No lockfile update |
| `python3 -B -m unittest tools.tests.test_tpm` | 0 | — | 23 host tests |
| `python3 -B tools/build.py --kernel-feature test-tpm-s7-anchor-extend` | 0 | — | Three ELF load segments |
| `python3 -B tools/run_tpm.py --case anchor-extend` | 0 | 33 | Result 0, served 1; anchor public SHA-256 `31744b65…` to `f83a11aa…` |
| `python3 -B tools/run_tpm.py --case anchor-conflict` | 0 | 33 | Result 3, served 1; anchor `f83a11aa…` before and after, report passed |
| `python3 -B tools/run_tpm.py --case anchor-read` | 0 | 33 | Result 0, served 1; anchor unchanged |
| `python3 -B tools/run_tpm.py --case anchor-unseeded` | 0 | 33 | Result 1, served 1; anchor absent (`rc` 395) before and after |
| `python3 -B tools/run_tpm.py --case normal` | 0 | 33 | Existing CRB property/release profile |
| `python3 -B tools/run_tpm.py --case absent` | 0 | 33 | Existing missing-device refusal profile |
| `python3 -B tools/run_ipc_wait.py` | 0 | 33 | Ordinary IPC-wait profile |
| `python3 -B tools/run_tpm.py --case loader-hauth` | 0 | 33, 33 | Provision and verify boots |

Every native report has `passed: true` and `artifact_binding_passed: true`
for each boot. Report SHA-256 values, in table order:
`718fe5cbaf09ed1d1c8ad3bc2fd873fe2a8c094280951a668c84c59612a7bf64`,
`21c230d6339e118c881527df847f20fed2c06260498a8f4f6de03374fe595d17`,
`c10635f61359e5a8525aa7e64627f5611a0b78e41a8f0d2b798b84716648364d`,
`422d26b5b47becb11cea7b5c1537497c24f8a1041291649c4a8cd49f05a08423`,
`533873c97d5d3b47c66208e3066d926472566f0880bac9e8aad3aa58ff2aac76`,
`2bf7d27381a75cb77a12ba443433ccb4fcadbe4f99825a8916ea582de9521b47`,
`09e24c5e9d6d80f6475a46b97604fcc9878391adabe01f7fe82690ec5c4d2e50` and
`e1899f9caf6e5ab831e2faa906224d775a75402f4776ab8284519e8b5c3f31bb`.
Raw reports and logs remain in the ignored `build/` directory of the
disposable archive. The "Not run" list below is unchanged. The sections
that follow record the original 4 December run on `8af1aa69`. They are
historical for the current head.

The opt-in `test-tpm-s7-anchor-extend` profile adds syscall `0xB1` for domain
0 only. The kernel checks a live process-bound `ANCHOR` capability and copies
one validated, contiguous 64-byte caller range into a private mailbox. The
input is the expected chain followed by the store digest. This repairs a
reviewed ABI mismatch in the earlier code: phase-0 operands are exactly
`[handle, input_pointer, 64, 0, 0, 0]` as specified in the kernel contract. It
compares the expected chain with a TPM `NV_Read`, charges the domain budget
before one `NV_Extend`, never retries an ambiguous extension, and reads back
the derived next chain before reporting success. The existing `0xB0` profile
and ordinary IPC behavior remain separate. Only public disposable TEST state
and the fixed TEST store digest were used. The pinned Rust 1.100.0 toolchain
built the TEST kernel with the same portable `curve25519-dalek=serial` and
`sha2=soft` backend selections already used by the UEFI target. The root
`Cargo.lock` changed only by adding the existing `update-core` package to
`os-kernel`'s dependency list, as explicitly assigned by the project owner.

| Command | Exit | Raw QEMU | Observation |
| --- | ---: | ---: | --- |
| `cargo +1.100.0 metadata --locked --offline --format-version 1` | 0 | — | 81 locked packages; no version or checksum update |
| `python3 -B -m unittest tools.tests.test_tpm` | 0 | — | 23 host tests, including the next-chain vector and full-state refusal |
| `python3 -B tools/build.py --kernel-feature test-tpm-s7-anchor-extend` | 0 | — | Three inspected ELF load segments |
| `python3 -B tools/run_tpm.py --case anchor-extend` | 0 | 33 | Result 0, served 1; the seeded chain advanced once to the frozen next value |
| `python3 -B tools/run_tpm.py --case anchor-conflict` | 0 | 33 | Result 3, served 1; the complete public TPM state was unchanged |
| `python3 -B tools/run_tpm.py --case anchor-read` | 0 | 33 | Existing seeded read profile passed |
| `python3 -B tools/run_tpm.py --case anchor-unseeded` | 0 | 33 | Existing unseeded refusal profile passed |
| `python3 -B tools/run_tpm.py --case normal` | 0 | 33 | Existing CRB property/release profile passed |
| `python3 -B tools/run_tpm.py --case absent` | 0 | 33 | Existing missing-device refusal profile passed |
| `python3 -B tools/run_ipc_wait.py` | 0 | 33 | Ordinary IPC-wait profile retained its no-feature refusal |
| `python3 -B tools/run_tpm.py --case loader-hauth` | 0 | 33, 33 | Existing TEST provision/verify two-boot profile passed |

Each native report has `passed: true`, exact source-input SHA-256, expected and
raw guest exit 33, and `artifact_binding_passed: true`. The positive anchor
value's public SHA-256 changed from
`31744b6554a16e9378e4ac3b22b676c01af57d7974c88d801f2fa85309bbe19c`
to `f83a11aa5f90b20cee3215e36b95856a71a2a5a086e29ba1e5f0e9c050f9f1f7`.
The stale-expected case began and ended at the latter value without any
other public-state difference. The manifest's kernel SHA-256 was
`b2061053562682dbe25d05eff4e0c96e886632a8d3c9e23aad457003c7673b3d`.
The six report SHA-256 values, in table order, are
`c36359228ba78f16dec81c8c083c6781116ae577dac7464c46786037946d7294`,
`0e68c67dfff0e5255f5b77f455d3a534cb35a4d0e6dae433cd7c5e905b0888a9`,
`15973091655a20ae555c7056e5eb1ed85b39ccc7ccc876cfb292754367d495d6`,
`903038e0efc356b8e007860e29f3ce8438c21195f3cf4c5564ccbaf33d57925f`,
`eac5d4c885923bdb2aab2d675f6340177a191c151627110a965c7d47bd9d7827`,
and `7a8b1675fb5a14370c6e49286af926b30c17bc15fd1acf067c234574b4818e71`.
The additional IPC-wait and loader-HAUTH report SHA-256 values are
`dc38dec0a6fb997f7d64fd5a302c58e1ce860647491a4aee909fc43e13e44f7e`
and `6b5f005cb1b9fa516438aabddb977a0f396ac25734698225dfea57d0709204d9`.
Raw local reports and logs are retained under ignored
`/tmp/b7-8af1aa6/build/s7/`; the host-test log is
`build/tokenguard/run-zzzhs7w9.log` in the B worktree. The source change also
passed `rustfmt --check` and `git diff --check` (exit 0).

**Not run:** fault-injected ambiguous `NV_Extend` response followed by a fresh
read, revocation after submission, `TPM_RC_NV_RATE` injection,
four-write budget exhaustion, domain-1 storage, instance (`0xB2`), signed
ENROLL/U13c, relay cold restart, stale-image replay, physical hardware, and
independent human audit. Hosted checks and exact repaired-head K kernel/lockfile
and A SDK reviews remain open; their reviews of the earlier head are historical.
The B02 and REL-05 acceptance conditions and
the score of 46/100 remain unchanged.

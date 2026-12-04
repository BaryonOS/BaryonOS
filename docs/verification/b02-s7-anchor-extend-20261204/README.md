# B02 REL-05 S7: TEST domain-0 compare-and-extend (4 December 2026)

This is a native TEST slice, not B02, B04, or REL-05 acceptance. The tested
source is commit `4a008947d184cceaf0d12e71aa79501a7316d189` on
`codex/b02-s7-anchor-extend-slice2-20261204`. A short `git archive` of that
commit had the same source-input SHA-256 as the B worktree:
`f4f161627ca31fa2b26a2fdc858af64c8be68cae1a48380431ec7eac4b2d6fb2`.
The archive was needed because the native swtpm socket path in the long B
worktree exceeded the Unix socket limit; the runner also correctly refused a
build directory outside its checkout. Neither failed attempt reached a guest.

The opt-in `test-tpm-s7-anchor-extend` profile adds syscall `0xB1` for domain
0 only. The kernel checks a live process-bound `ANCHOR` capability and copies
both 32-byte inputs from validated caller ranges into a private mailbox. It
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
`c4b70ac090cedc97767a7e3548ddb662e946f61dcf562462fae2578719f323b7`.
The six report SHA-256 values, in table order, are
`cdfe45b23e219a035137fc6fbf451de8bc5af231eb4a1b60f1237e1a57331c58`,
`c6046804d9c6a6a8d0f25cc86d3f93b9f3214d19b3d5c6f613abcf9fa56cd275`,
`c0909c1dc59772a27ad5b16bdcf0ad8ea73392890e3e6d6d8bb3962232c7b362`,
`ddb680ff4db6815ee5cd24259ad59a18626520fb750f285f483f981799ab9245`,
`1c3133dfd7a1471915fe9fe3a27dd1f8a4bd3d40b77bc91469ba0fd7eceb042f`,
and `0519d02eaa1fb5f1f1a303c78f16f0daf6eff4f42990afedbd0489981101e73f`.
The additional IPC-wait and loader-HAUTH report SHA-256 values are
`f953fe9f2908c13e41578e4d00b83b601c50825ff21028c057d6c83b923cdff4`
and `afa69c7e6e471675917060f44218e04a66516237ff1939f0551dc5e429d91dcf`.
Raw local reports and logs are retained under ignored
`/tmp/b7-4a008947/build/s7/`; the integrated host-test log is
`/tmp/b-s7-exact-host-tests.log`.

**Not run:** fault-injected ambiguous `NV_Extend` response followed by a fresh
read, revocation after submission, `TPM_RC_NV_RATE` injection,
four-write budget exhaustion, domain-1 storage, instance (`0xB2`), signed
ENROLL/U13c, relay cold restart, stale-image replay, physical hardware, and
independent human audit. Hosted exact-head checks and K's kernel/lockfile and
A's SDK reviews remain open. The B02 and REL-05 acceptance conditions and
the score of 46/100 remain unchanged.

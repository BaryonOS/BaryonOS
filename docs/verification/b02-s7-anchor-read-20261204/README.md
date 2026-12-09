# B02 REL-05 S7: TEST domain-0 anchor read (4 December 2026)

This is a native TEST slice, not B02, B04 or REL-05 acceptance. Source commit:
`bef2a8082edff039e4116c8cf2fe2f90e2442899` on
`claude/b02-s7-anchor-read-slice1-20261202`. All native runs bind to source
input SHA-256 `e5c127b16588dcae284de9ae8d7143bb9fadab08cb6ad5f7a1c8fe5be7c709aa`.
The stack is QEMU 10.2.1, OVMF 2025.11, one `qemu64` TCG CPU and disposable
swtpm 0.10.1 state. No hardware or release-profile test was performed.

The TEST manifest grants domain-0 `ANCHOR` to probe slot 0 only. Syscall
`0xB0` checks operands, live object and output range before its deferred
`NV_ReadPublic` and `NV_Read` completion. The seeded result matches the
frozen genesis chain. The unseeded index returns `Unavailable` without
changing the output. Slot 1 is denied. Existing IPC-wait probe profiles issue one `0xB0`
and require `-2 ENOSYS`, without changing the IPC-wait phase mask.

| Command | Exit | Raw QEMU | Observation |
|---|---:|---:|---|
| `python3 -B -m unittest tools.tests.test_tpm` | 0 | — | 21 host tests; golden probe digest pinned to seed |
| `python3 -B tools/run_tpm.py --case anchor-read` | 0 | 33 | Result 0, ungranted result 3, served 1, TPM state unchanged |
| `python3 -B tools/run_tpm.py --case anchor-unseeded` | 0 | 33 | Result 1, ungranted result 3, served 1, TPM state unchanged |
| `python3 -B tools/run_ipc_wait.py` | 0 | 33 | Existing phase masks 63/60; no-feature `0xB0` refusal |
| `python3 -B tools/run_tpm.py --case normal` | 0 | 33 | Existing CRB property/release profile |
| `python3 -B tools/run_tpm.py --case absent` | 0 | 33 | Existing missing-device refusal profile |
| `python3 -B tools/run_tpm.py --case loader-hauth` | 0 | 33, 33 | Existing TEST provision/verify two-boot profile |
| `python3 -B tools/build.py --kernel-feature native-sdk-app`; `python3 -B tools/run_sdk_app.py --case normal` | 0, 0 | 33 | Existing SDK app profile |

Full local reports are retained under ignored `build/b02-s7-step8/`. Their
SHA-256 values, in the order of the seven native rows, are
`107cef27355f6c322b531cd3eca941d301e7bc7f199e8186a9b8720621717f71`,
`0d27758d7c8b135fe769639fe57d850febaf7b56aed46d747774320e8b83053c`,
`6fef3ab454bf18c94d51d0bc15aea3fadeb3459cda6a2bad8fd028c6d3ad1dc9`,
`62e017e817bcb80027b55265afa0fd58c5ccfd6f554faa88797a110da4200a31`,
`408faf858b0b57ccbd0e5cc992a64de6f3a2f38f75685ea5c50e866f22269695`,
`5a8e25791d5b4d51523c99403cfd49ee030a2ae9d1684fed500cc31b4a891e31`,
and `75be703d2beb83ab1da0bb34809c7efecaa67b733107d6eb25f9db2f872d5133`.
An initial SDK-runner call exited 1 because its selected profile had not yet
been built. The subsequent build and native rerun both exited 0. A restricted
host-test attempt could not start disposable swtpm or write bytecode; the
permitted run passed.

**Open:** domain-1 storage, `0xB1` extend, `0xB2` instance, signed ENROLL,
U13c serial replacement, both-copies-lost recovery, relay cold restart,
native stale-image replay and all seven B02-T3 negatives. Hosted CI and K's
exact-diff review are pending on the PR head.

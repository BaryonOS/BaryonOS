# B02 REL-05 S7 slice 4: TEST revocation after submission (9 December 2026)

This is a native TEST slice, not B02, B04 or REL-05 acceptance. The tested
source is the merge commit `52c514bae2b73421853871c48fe86d5579709f81` on `b/b02-s7-anchor-revoke-20261209`:
the slice 4 code commit `df4dd1f92dcc3b0aa1a8a63c81b3a17aa632b6d2`, stacked on the slice 3 head
`1fe2547ba6afa4bf50ab4fbf518650534b160229` (#891, landed as `35b2c3ca`), merged once with main
`35b2c3cae` without a rebase. The merge adds exactly the slice 4 delta to main. Every
report and the build manifest carry the same source-input SHA-256,
`0cef540f48a9afead07a6cc2b7d1f5c94ec41498184bf010982a33a39e6bf710`. The
documentation commit on top changes no source input.

## Change under test

- The opt-in kernel feature `test-tpm-s7-anchor-revoke` (implies
  `test-tpm-s7-anchor-extend`; a compile error forbids combining it with
  `test-tpm-s7-anchor-ambiguous`) closes the caller's ANCHOR handle once per
  boot, through the same engine `close` a holder uses. The close happens after
  the domain-0 compare read of a submitted extend and before
  `may_submit_extend`, the last point where revocation must still stop the
  write. The kernel prints `TPMCRB:ANCHOR_REVOKED`.
- The live-authority check at the mutation boundary then refuses
  `NV_Extend`. The settled completion has no live recipient and is dropped;
  nothing is resubmitted.
- The S7 TEST manifest selects mode 3 in slot 0 for this profile only. The
  granted SDK probe submits one compare-and-extend, expects collection to
  fail with -4 (`BadHandle`), then expects -4 for a new extend and a new read
  on the closed handle, and reports the probe-level result 5. Result 5 is
  not a kernel completion status (0-4).
- The probe's `anchor_wait` now takes a code base with one exit code per
  failure site (+0 submit refused, +1 ticket outside `1..u64::MAX`, +2
  lifetime passed, +3 `ipc_wait` failed) and returns the first non-EAGAIN
  collection with its ticket. The ambiguous case additionally checks that its
  consumed ticket answers -4. Codes 265-270 of slice 3 are retired, not
  reused. This addresses A's nits n1-n3 on #891.
- `tools/run_tpm.py --case anchor-revoke` requires exactly one
  `ANCHOR_REVOKED` line, one served operation, result 5 and an anchor equal
  to the seeded state. The marker in any other profile fails the run.

## Results

| Command | Exit | Raw QEMU | Observation |
| --- | ---: | ---: | --- |
| `python3 -B -m unittest tools.tests.test_ipc_wait tools.tests.test_tpm` | 0 | — | 27 host tests |
| `cargo +1.100.0 fmt --manifest-path sdk/examples/ipc-wait-probe/Cargo.toml -- --check` | 0 | — | No diff |
| `python3 -B tools/build.py --kernel-feature test-tpm-s7-anchor-revoke` | 0 | — | Kernel `7992a027…`, reproduced by a second build |
| `python3 -B tools/run_tpm.py --case anchor-revoke` | 0 | 33 | One revocation line, served 1, result 5; anchor `31744b65…` before and after |
| `python3 -B tools/run_tpm.py --case anchor-ambiguous` | 0 | 33 | Results {3, 3}, served 3; anchor `31744b65…` to `f83a11aa…`, one step |
| `python3 -B tools/run_tpm.py --case anchor-extend` | 0 | 33 | Result 0, served 1; anchor `31744b65…` to `f83a11aa…` |
| `python3 -B tools/run_tpm.py --case anchor-conflict` | 0 | 33 | Result 3, served 1; anchor `f83a11aa…` before and after |
| `python3 -B tools/run_tpm.py --case anchor-read` | 0 | 33 | Result 0, served 1 |
| `python3 -B tools/run_tpm.py --case anchor-unseeded` | 0 | 33 | Result 1, served 1 |
| `python3 -B tools/run_tpm.py --case normal` | 0 | 33 | Existing CRB property/release profile |
| `python3 -B tools/run_tpm.py --case absent` | 0 | 33 | Existing missing-device refusal profile |
| `python3 -B tools/run_tpm.py --case loader-hauth` | 0 | 33, 33 | Provision and verify boots |
| `python3 -B tools/run_ipc_wait.py` | 0 | 33 | Ordinary IPC-wait profile |

Every native report has `passed: true` and `artifact_binding_passed: true`
for each boot. In the revocation case the public TPM state (anchor
attributes, name and value, permanent flags, lockout counter, HAUTH and LREC)
is identical before and after the boot.

Report SHA-256 values, in table order from `anchor-revoke`:
`bbee79ee81784cf3e1b836a8b5166a17557bba71d880b456e66db64915037a19`,
`8e94efa600ce0793e7a613893f3b6a81dbe76165c0a83a7383abeab7ad06c4ae`,
`5c8996b19b39f9ec3821b0c6a15e2f56035506ef08d313b5437f0e7a6cb02c8b`,
`810e809e274b11646424684b64f548db6c430c5d248af21e7b4f495b3fc9a31b`,
`a2e8d7ec2c4c4d4dcda0acbacdbf995056cdc27f197fd29d71b7d07037c3cf7a`,
`154e06fb2f3e2d9703a4cc01cc5d1ab48dbfe6f836218d386afdd1ca7404f526`,
`ea9ffa4c170f87875aa4bd294dd9b2bfc9fa20dca6e4346c4dc642945ae0352f`,
`867636ca80c9421fd5c50a4263a49ffd93be206c185e2826bec4054e35270505`,
`2bf83f735232f88652a2dc00b308f9f1e9880793e1db69d6d083d4b71d3f1659` and
`62b21b97ec17e86f5d73a6305d065b4ba30006531341e4261e84c809b74715cd`.
Raw reports and logs remain in the ignored `build/` directory of the
disposable worktree.

## Mutant

Replacing the live-authority predicate at `may_submit_extend` with one that
always answers live makes `anchor-revoke` fail with "The S7 anchor changed
outside the one expected chain step". Under that mutant the guest still
reports result 5 and raw exit 33: collection on the closed handle answers -4
whether or not the write happened. The swtpm state check in the runner, not
the probe result, is therefore the evidence that revocation stops the write.

## Not run

The injected close is a deterministic TEST injection at one point. A
holder-initiated close racing the serve loop, revocation while the request
is still queued, revocation after the write, a transport `Cancelled` fault
(K n3 on #891), process exit as the revocation cause, `TPM_RC_NV_RATE`
injection, four-write budget exhaustion, domain-1 storage, instance
(`0xB2`), signed ENROLL/U13c, relay cold restart, stale-image replay,
physical hardware and independent human audit remain open. No hosted run,
PR or K/A review exists for this slice yet. The B02 and REL-05 acceptance
conditions and the score of 46/100 remain unchanged.

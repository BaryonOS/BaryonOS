# B02 REL-05 S7 slice 4: TEST revocation after submission (9 December 2026)

This is a native TEST slice, not B02, B04 or REL-05 acceptance. The tested
source is commit `df4dd1f92dcc3b0aa1a8a63c81b3a17aa632b6d2` on `b/b02-s7-anchor-revoke-20261209`, stacked on
the slice 3 head `1fe2547ba6afa4bf50ab4fbf518650534b160229` (#891). Every
report and the build manifest carry the same source-input SHA-256,
`fcbad4d39e8da21875ca4e4e2d76e92ab72539c2820e5f481537ecf42da38907`. The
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
| `python3 -B tools/build.py --kernel-feature test-tpm-s7-anchor-revoke` | 0 | — | Kernel `9807dfe1…`, reproduced by a second build |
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
`dea52653d331eae87102d1cb8d06633859a2168f403d3bc344aaeaf631581f6a`,
`2adc004c307a85efc0bd51f73b33e21e2caf36e4b8561d4c5681d655d8f9dd87`,
`ea67a4b183963f785d2b7c7f6f827bbf3746974d5b50822142793ea30683516a`,
`b634f6f88b32a078bc3450a149f81359b62b830b7e9d6aa4c03c1ddb5c044e2f`,
`ee29afda3490b882863fd207171dc54934850e930319d0a29256b026f3915ff1`,
`1691b2ebb2bed48f6dd2a51c517996aa7c49cc8af1f486f9b67a333ef0ade611`,
`2b98f246dd502d774a8d73567f9d3a7f4374dbdcccd4534230d6ea29438f4c67`,
`200be1d26925c3017d5c798fb3b35db1e6295019787592f1af460bbbbdb2644a`,
`5bcb2109119857998742a169875f4a540916468a5fe59003fb37bad8bdf3e2aa` and
`9c079a21f403efa8bad8302c3cfd82b5c332b0bf0b88c7ad851bc7c5a74c6c61`.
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

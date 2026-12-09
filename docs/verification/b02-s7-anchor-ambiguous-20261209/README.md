# B02 REL-05 S7 slice 3: TEST fault-injected ambiguous `NV_Extend` (9 December 2026)

This is a native TEST slice, not B02, B04 or REL-05 acceptance. The tested
source is merge commit `65729e216372a22697a5c793991f46572bb486c8` on
`b/b02-s7-anchor-ambiguous-20261209`. It brings main
`6c052f1762e4dc4a5f7475ae219f0b38d2bc7ef3` into slice 3 commit
`9333cd687eb707bdfeb69d7908662e17492a963c` once, without a rebase. Main
carries slice 2 as squash `15f3c502` (#870), which is identical to the
slice 3 parent `716a4c2e` in the seven files that conflicted. The branch side
was kept, so the diff against main is exactly the slice 3 change.

The receipt set ran sequentially on a short `git archive` of the merge
commit, because the native swtpm Unix socket needs a short checkout path.
Every report and the build manifest carry the same source-input SHA-256,
`6f56a0b1ab653c3938ed076c9e7d31bfc75a09c7e3fab973d7075a05f080df91`. The
documentation commit on top of the merge changes no source input.

## Change under test

- The opt-in kernel feature `test-tpm-s7-anchor-ambiguous` (implies
  `test-tpm-s7-anchor-extend`) gives the first domain-0 `NV_Extend` of the
  boot a one-tick deadline. The CRB transport's own timeout path then
  discards the response of a command the TPM has executed, so the effect is
  unknown. The arm is consumed once per boot.
- In the TEST extend profiles, a run-time `Timeout` or `Cancelled` fault with
  unknown effect now settles as `Unavailable` and prints
  `TPMCRB:ANCHOR_EXTEND_UNKNOWN`. The kernel never resubmits; the caller's
  next read reconciles. Every other fault keeps the slice 2 handling.
- The S7 TEST manifest selects mode 2 in slot 0 for this profile only. The
  granted SDK probe expects status 1 (`Unavailable`), then a naive retry of
  the same compare-and-extend that returns 3 (`Conflict`), then a fresh read
  equal to `ANCHOR_NEXT`.
- `tools/run_tpm.py --case anchor-ambiguous` requires three served
  operations, exactly one unknown-outcome line, results {3, 3} and exactly one
  chain step in the swtpm state. The marker in any other profile fails.

## Results

| Command | Exit | Raw QEMU | Observation |
| --- | ---: | ---: | --- |
| `cargo +1.100.0 metadata --locked --offline --format-version 1` | 0 | — | No lockfile update |
| `python3 -B -m unittest tools.tests.test_tpm` | 0 | — | 24 host tests |
| `python3 -B tools/build.py --kernel-feature test-tpm-s7-anchor-ambiguous` | 0 | — | Inspected ELF load segments |
| `python3 -B tools/run_tpm.py --case anchor-ambiguous` | 0 | 33 | One unknown outcome, retry 3, served 3; anchor `31744b65…` to `f83a11aa…`, one step |
| `python3 -B tools/run_tpm.py --case anchor-extend` | 0 | 33 | Result 0, served 1, no unknown-outcome line; anchor `31744b65…` to `f83a11aa…` |
| `python3 -B tools/run_tpm.py --case anchor-conflict` | 0 | 33 | Result 3, served 1; anchor `f83a11aa…` before and after |
| `python3 -B tools/run_tpm.py --case anchor-read` | 0 | 33 | Result 0, served 1 |
| `python3 -B tools/run_tpm.py --case anchor-unseeded` | 0 | 33 | Result 1, served 1 |
| `python3 -B tools/run_tpm.py --case normal` | 0 | 33 | Existing CRB property/release profile |
| `python3 -B tools/run_tpm.py --case absent` | 0 | 33 | Existing missing-device refusal profile |
| `python3 -B tools/run_ipc_wait.py` | 0 | 33 | Ordinary IPC-wait profile |
| `python3 -B tools/run_tpm.py --case loader-hauth` | 0 | 33, 33 | Provision and verify boots |

Every native report has `passed: true` and `artifact_binding_passed: true`
for each boot. In the ambiguous case the public TPM state outside the anchor
(permanent flags, lockout counter, HAUTH and LREC) is unchanged; the anchor
attributes and name are unchanged and its value advanced exactly once, to
`f83a11aa5f90b20cee3215e36b95856a71a2a5a086e29ba1e5f0e9c050f9f1f7`, the
same value as the slice 2 positive case. The ambiguous-profile kernel
SHA-256 is
`6f5f702013c151fb61bef149ae4c693b8ec18402885233c90dc1f867ff5c4e3c`; the
slice 2 extend profile built from the same source is
`b5ece4427bfc47f514252406d4b406ae8dd79cded608735874e35f17e45d1434`.

Report SHA-256 values, in table order from `anchor-ambiguous`:
`4adef85fac69321f7d4f0e315d2947778ff4becd711b05ed5a948eac9c26c8ed`,
`078c5bd4f51c42ad23a97a83e4df34d82374d16e4634b830e5ebf9320fa9e66b`,
`83719b3679a74271a1ce06a56f6224c02917d60ced86db30158b7e3eb421921c`,
`31b9ac89cf100f5a1c3caf4072eaeadb0382a6244c8d30e228b4574439b12132`,
`7114ee6e60922e4d0ee0e1a2aae8655b2b0b96d8fd24fcb53160adaecccf0257`,
`e2b916a278388aa3378c8bbb0ef04ebd59dbaf9a22f05a710eba366dfb659c88`,
`b00f60aa645c70867f2f0265c3a516211711fd068df5182a5578f21ec6c9a06e`,
`1e1d9517da5fc2cf6a8c6fb55ffd5853eb7d3ac7de30506f6f8c7ae231f71323` and
`fa5420f0d1fbdeaa30ed6a500dfdb4a063570a3a5eca38a7c42d892316fc442a`.
Raw reports and logs remain in the ignored `build/` directory of the
disposable archive.

Pre-merge evidence on `9333cd68` (24 host tests and the `anchor-ambiguous`,
`anchor-extend`, `anchor-conflict`, `anchor-read` and IPC-wait reports;
source fingerprint `552d9430…`) is superseded by this run.

## Not run

The one-tick deadline is a deterministic TEST injection. It does not prove a
physical timeout, a torn NV write or power loss. Revocation after
submission, `TPM_RC_NV_RATE` injection, four-write budget exhaustion,
domain-1 storage, instance (`0xB2`), signed ENROLL/U13c, relay cold restart,
stale-image replay, physical hardware and independent human audit remain
open. Hosted exact-head checks and the K kernel and A SDK reviews are
pending. The B02 and REL-05 acceptance conditions and the score of 46/100
remain unchanged.

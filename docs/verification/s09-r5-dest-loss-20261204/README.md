# S09 R5 destination reply-facility loss: local native receipt

This receipt covers the TEST-only `dest-format-revoke` and
`dest-format-closed` stages at source commit
`f20894e05395cfc5733bb1193cd4fb93cb873631`. The source-input SHA-256
was `7612e1eb4eb99176f480f1cdaffaf050c3502ae727f88ab6bbc77c653e2af415`.
The host was x86_64 QEMU TCG. This is local development evidence, not a
hosted or physical-device acceptance claim.

| Check | Result | Preserved local log SHA-256 |
|---|---|---|
| `python3 -B -u tools/test_volume.py` (39 stages) | exit 0; all 39 passed | `e51e420b9d41853e6368a400e76159213ab5f6dd24769401c55c895baaf676e2` |
| `python3 -B -m unittest tests.test_volume_dest_format_check tests.test_volume_destination_native tests.test_volume_l2_native tests.test_ci_workflows` | exit 0; 166 tests | `74cee96169603d0e451e0c0cf62ec526e38f2b07d6ce3e7020cf0124bf4378c2` |
| `actionlint -shellcheck= -pyflakes= .github/workflows/volume-acceptance.yml .github/workflows/kvm-pilot.yml` | exit 0 | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| `python3 -B tools/privacy_diff_scan.py --base "$(git merge-base origin/main HEAD)"` | exit 0 | `fe22e0dff1d3b56678dc93ae4fb9c7663d831f09e718acae2164546c03ed277d` |
| `cargo +1.100.0 test --offline --locked --manifest-path services/destination-native/Cargo.toml --features test-dest-id` | exit 0; five dialog integration tests passed | `4d68329cc44cdc0c5ebf3fe01c5adcbc7045a9503af65bd12382688c79ed55ac` |

The full gate report is `build/s840-o1/fullgate-fmt/volume-gate.json` in the
development worktree (SHA-256
`73e64fd414b13a2bc5d41b6ba7d0ee9c9c1451f020b28d5166a687c5ada8c138`).
Its source commit and input hash match above. `dest-format` passed with raw
QEMU exit 33; the D1 red control passed only as red with raw 35. The new
Revoked and Closed stages each passed with raw 33. Their serial SHA-256 values
are, respectively,
`94835242935ab756611064cf09572f91bf3107095eb5bbe75df2d82368b42ad2`
and `05b76df94cd2a8b9fa9386ed3b8e301f76d170c6c984c2a7f0c091099de54563`.
For each loss stage the host compared the full device-0 image byte for byte
before and after (both SHA-256
`49c40c316234e2e4e4c8dd681a057b1b36611648896dcacba1794263b711c266`)
and the full device-1 image (both
`347f28f30833427ef00470e5db62f32472a51b5961071049193d360b752e9c0c`).

## Source mutations in a detached checkout

The detached checkout `/tmp/s840-loss-mutants-fmt-20261204` started at the same
source commit. Each mutant was built under its own target directory and run
on a fresh disposable image. The checkout did not modify the PR worktree.

1. Revoked: in `kernel/src/m2/m3/volume.rs`, replace the one condition
   `endpoint_code(_s) != CapError::Revoked.code()` with
   `0 != CapError::Revoked.code()`. This removes the real endpoint check.
   Build exit 0; `tools/run_volume.py --case dest-format-revoke` returned
   exit 1, raw QEMU exit 35, `VOLUME:FAIL:DEST_REVOKED_PROBE`. The source
   input SHA-256 was
   `d9805affb18f9b24cfd828588120d14f891e6a8b11a18e4ad8cef4caf3731aab`;
   run-log SHA-256
   `bb669b908ece9f57620ce1c8175864a6ec8ab77e97d4f5dbd689f1d18bcdf247`;
   serial SHA-256
   `3e0d0c9496e5e9e46db6b6db2c2f4a2469d6a5de57dfb5a0546d7c94eaec2fb6`.
2. Closed: restore that kernel file, then in
   `sdk/examples/destination/src/service.rs` replace the one
   `Err(result as i32)` return from `ReplyProbe::probe` with `Ok(())`.
   Build exit 0; `tools/run_volume.py --case dest-format-closed` returned
   exit 1, raw QEMU exit 35, `VOLUME:FAIL:APP_RESULT`. The source input
   SHA-256 was
   `516594f142655342b98202022e07f05a052304f1d8647c31fbd774e7842c094d`;
   run-log SHA-256
   `618588eef7ce59465de6c7a4d1142916875a8f6633c55fcc4bec51c8c050462d`;
   serial SHA-256
   `0a7a8c45eeba2de3bf9c20ff5f8e3ddb114f2b6b6745ba38958d94e9a71f7da5`.

The Revoked case has no client request after dialog exit; no service probe or
latch is claimed there. The Closed case exercises the failed service probe
and one latch transition. Volume-side binding teardown is **NOT RUN**: these
stages seed no live operation-lane binding. The hosted M6e run, B's delta
review, and formal S09 acceptance remain open. No score change follows from
this local receipt.

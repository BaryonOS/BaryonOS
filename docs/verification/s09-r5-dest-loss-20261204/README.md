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

## C5 actual SEND-result repair, 2026-12-04

B's exact-head review of the earlier PR head identified that endpoint readiness
did not establish the result of an actual `SEND`. The TEST kernel now attempts a
`SEND` after Revoked and records its returned code. For Closed, the destination
service records both actual reply-`SEND` refusals after its loss latch; the
kernel also attempts a `SEND` on that handle. The host oracle requires Revoked
(-10) or Closed (-9), respectively, and the Closed service report requires two
Closed results. No later client request runs the service after Revoked.

The repaired source commit is `0360ca7e70585761631352adb37ffb9658979c7f`;
its source-input SHA-256 is
`fc32b192f1217cf4174867c321bae972fe0aa83ac5f902a98d1212f7d11b7595`.
The local x86_64 QEMU TCG gate at
`build/s840-o1/c5-finalgate/volume-gate.json` reports 39/39 passed, exit 0,
and has SHA-256
`9a054f926746fae55c1546c4ad4ef725c1297b2bede3ee048b260ef394b761a3`.
The full gate log SHA-256 is
`370ef4fac0f8133331eba59acf52b5127b412f6cbac7fbe4bf34eb9d7f77c971`.
Both loss stages passed with raw QEMU exit 33; the red control passed only as
red, with raw exit 35. The Revoked serial SHA-256 is
`ff9469b495a25a3ce0d97c0f99699c24ad2237942ae56ffed3d1462d38e58a7c`;
the Closed serial SHA-256 is
`b263248c04bf860556dafbd5a5a2128beb61474ff37d3869245ffc86a07f5f2c`.
For each loss stage, disk 0 SHA-256 was unchanged at
`49c40c316234e2e4e4c8dd681a057b1b36611648896dcacba1794263b711c266`;
disk 1 SHA-256 was unchanged at
`347f28f30833427ef00470e5db62f32472a51b5961071049193d360b752e9c0c`.

Two isolated mutants started from the repaired source commit and modified only
`Engine::send` in `crates/capability-core/src/lib.rs`, leaving readiness queries
unchanged. Each built with exit 0 and failed the native runner with exit 1 and
raw QEMU exit 35:

| Actual SEND mutation | Failure marker | Mutant source-input SHA-256 | Run-log SHA-256 | Serial SHA-256 |
|---|---|---|---|---|
| Revoked becomes BadHandle | `VOLUME:FAIL:DEST_REVOKED_SEND` | `769c4599afdd1f15cff6f8d6061681ab3bf6b62885056164c7211c6108ae5556` | `5ae7af15b532aad6e9dbeddd30de7f80698b20db168f8f82fa6d4069a04e1019` | `d40b28b8d35f4031d2996bc177d97096e6f4ba9bbab530ae3aac693daef5c5f2` |
| Closed becomes BadHandle | `VOLUME:FAIL:DEST_CLOSED_LOSS` | `19b404431020caaa4edaa3a7fd2e77d010c1e79f687ae5b242c9982e67f4a175` | `fb5b9a1658dc40a325df74cf1e02b313355fc41dcb333b206751cbc9ecfbf0ce` | `21f46e9804c639953d3b9107a2eb5bf3d022c2457f36a876ba593` |

The mutants' raw logs are under `/tmp/s840-c5-final-mutants-20261204/`.
The repaired source passed 166 host tests (exit 0; log SHA-256
`67149833126cdb26bffe1b8cfe5e96b4913327ad9ab82465744d5185290f6ed6`).
`python3 -B tools/progress.py --check` passed with exit 0 and score 46/100.
Hosted M6e on the repaired PR head and B's delta review remain open; the
earlier hosted run covers only the historical head. Seeded volume-side binding
teardown remains **NOT RUN** because these profiles create no operation-lane
binding. This receipt does not accept an S09 criterion or change the score.

## Main integration rerun

The PR branch integrated `origin/main` at `c931529f43ae02d79a3db57ee3d9962aa64ce2bb`
without a content conflict. The integrated source commit is
`476d0eceefa9b0a503beff43d4a17e81c82428a5`; source-input SHA-256
`7a8ada73dc6dc9500da67a64dd266f96542206547853b58486703e6b1ba8a1e0`.
The isolated full M6e rerun passed 39/39 with exit 0. Its report SHA-256 is
`1ec203d3c088577215899b398c2d9964a1b22c8d37b263c1e54eb3dbe5b8368a`;
log SHA-256 `73697b933da5bf41c7d942ea2add9d5c3aac0fc04763fd7ce2c868a0846d8aa4`.
Revoked and Closed passed with raw QEMU 33, red control only as red with raw
35, and both loss-stage full device images stayed byte-identical. Revoked
serial SHA-256 is
`95c0bd940815de5b044f415df39320ce5de585184601702d365a0d02903ec467`;
Closed serial SHA-256 is
`b263248c04bf860556dafbd5a5a2128beb61474ff37d3869245ffc86a07f5f2c`.
The four-module host suite passed 166 tests, exit 0, log SHA-256
`4b3db8ad8157ad3905ae838a33e60eebaa17f50d378bbb8f5c2dd90894fe2426`.
`actionlint`, the privacy diff scan, `git diff --check` and
`python3 -B tools/progress.py --check` each exited 0 after integration.
Fresh hosted checks and B's exact-head delta confirmation are required on the
pushed integrated head. Seeded binding teardown remains **NOT RUN**.

## Second main integration rerun

The PR branch integrated later main `39b0b804aa7d5a532a9041924577d98265ed1324`
without a content conflict. The S09-specific source and oracle files stayed
byte-identical to the prior PR head. The integrated source commit is
`f2b58bd0978a6eb4f36de373a19beae8b09d6ae4`; source-input SHA-256
`3ae9bf77f19f9a104f3126aac2c49a9852b5355dd3c1aeb6888c7be53332535b`.
The isolated full M6e rerun passed 39/39 with exit 0. Its report SHA-256 is
`19aa72cdf3a9fc0c0f65748055e9d44abaefe81eb94c379d7049e58d56c74b46`;
log SHA-256 `f7a5a763bd7288800a9559c9ce1a05456003738e53a1e78cda55edbb322cf9ec`.
Revoked and Closed passed with raw QEMU 33, red control only as red with raw
35, and both loss-stage full device images stayed byte-identical. Revoked
serial SHA-256 is
`ff9469b495a25a3ce0d97c0f99699c24ad2237942ae56ffed3d1462d38e58a7c`;
Closed serial SHA-256 is
`14cb28443364a517888e2dee618e46b022a0ec411c5390c1d15bfac15e77c805`.
The four-module host suite passed 166 tests, exit 0, log SHA-256
`791005a0a1877593069a4838cc4dc389c598ef16a454fa90d47df388887b3cea`.
`actionlint`, the privacy diff scan, `git diff --check` and
`python3 -B tools/progress.py --check` each exited 0 after this integration.
Fresh hosted checks and B's exact-head delta confirmation are required on the
pushed integrated head. Seeded binding teardown remains **NOT RUN**.

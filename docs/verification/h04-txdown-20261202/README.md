# H04-TXDOWN native evidence (2 December 2026)

Implementation of amendment H04-TXDOWN of ADR-H04-LINK-20261119 (#600): a TX completed across a link edge returns -27 `TX_EDGE`. **QEMU 8.2 / TCG `pc-q35-8.2` only.** No physical NIC, no hardware, no human audit. This evidence accepts no criterion; H04 remains open and the score stays 43/100. A merge is not acceptance.

## Scope and binding

- Base: `main` `e80f4244`. Tested head: `a48cf7af` (implementation commit `92a29485`, N's review change binding the -27 exemption to `0x71`, three merges of `main` and three non-blocking review fixes in the runner and its tests; source fingerprint v3 `2fdb1879b0135e36…`, identical on every run below). The tree was not changed between the byte-identity builds, the S3 control and the native runs. Earlier sets of runs on `92a29485` over `main` `6d1cfe01` (`d79cff00b67cb95f…`), on `99845aec` (`8d715dc20b0b7a40…`) on `97b06cbf` (`32e5f399461c6199…`) and on `770cc658` (`f4d61a812630c5a6…`) gave the same results and are superseded. The last merge of `main` brought in `#660` (kernel-core, paging, build.py), which is why the feature-off identity and the native cases were repeated.
- Changed (test profiles only, all under `cfg(feature = "test-system-net-link*")`): `kernel/src/m2/m3/network.rs` and `system.rs`, `kernel/Cargo.toml` (features `test-system-net-link-txdown`, `-txdown2`, `-txctl`), `sdk/runtime/src/native.rs` (`NET_TX_EDGE = -27`), `sdk/examples/net-probe/src/main.rs` (modes 3/4/5), `tools/run_net_link.py`, `tools/net_test_peer.py`, `tools/build.py`, `tools/run_system.py`, `tools/tests/test_net_link.py`.
- Not changed: `.github/**` (hosted wiring is CI's, #494), `DECISIONS.md`, `docs/handoffs/H/CURRENT.md`, the ABI (`abi_info` stays 1.5) and every product API.
- Review: N reviews the `syscall()` exemption and the `tx_edge_completed <= tx_completed` assertion (#529); N's pre-implementation correction for the control probe (issue #600 comment 7223451657) is implemented as written.

## Feature-off byte identity (amendment requirement)

Builds with the link features off: `main` `e80f4244` and the tested head, both built in the same checkout path (the rustc crate hash depends on the path, so comparisons across directories are not valid) with clean target directories and rustc 1.90.0. `.text` and `.data` are byte-identical; sizes are equal.

| Binary | .text bytes | .text SHA-256 | .data bytes | .data SHA-256 |
|---|---:|---|---:|---|
| `native-system-net` | 184419 | `3e863cd856780575…` | 1726960 | `7730fe913d511080…` |
| `native-net-service` | 156403 | `550c8db7e3399c07…` | 1726648 | `3b8501e8b166c20a…` |
| `test-net-service-device-reset` | 159699 | `846bbad5171e7268…` | 1726720 | `7b31fbe62fc8be7c…` |
| `net-probe` | 20853 | `f83b1155c6d3868c…` | 1088 | `4534160c85059a25…` |

`.rodata` differs only in the embedded `Location` line numbers and, for the `native-system-net` kernel, in the embedded net-probe ELF, as in the H04-T3 evidence. `memcpy`, `memcmp`, `memset` and `memmove` have identical addresses and sizes before and after, each inside one 4 KiB page (the feature-off kernels). In the feature-on kernels (`txdown`, `txdown2`, `txctl`) all four also lie inside one 4 KiB page: `memcmp` 129 B, `memcpy` 23 B, `memmove` 44 B, `memset` 15 B.

S3 profiles do not compile `network.rs` (it exists only under `native-system-net`). Control: `test-system-s3-blk-reinit` and `test-system-s3-held-completion` kernels built from `main` (`0da75899`, before #660) and from the earlier tested head in the same checkout path have byte-identical `.text` (215,107 B and 198,627 B) and `.data` (1,725,496 B and 1,725,312 B). So the change cannot move those kernels' memory routines or change the power-s3 step durations; no hosted duration comparison is claimed here.

## Native runs (`python3 -B tools/run_net_link.py --case <case>`, raw exit 33 inside the gate, `link_gate=True`)

Two rounds of the three new cases on the tested head, plus the existing link cases and N's ring-3 service link case: 12 invocations, all exit 0, none timed out. The same set also passed on the two earlier heads named above.

| Case | Kernel feature | Runs | Window deltas (submitted / completed / edge / denied / tx_refused / timeouts) | Peer frames | Result |
|---|---|---:|---|---:|---|
| `txdown1` | `test-system-net-link-txdown` | 2 | 1 / 1 / 1 / 4 / 1 / 0 | 1 | pass |
| `txdown2` | `test-system-net-link-txdown2` | 2 | 2 / 2 / 1 / 3 / 0 / 0 | 2 | pass |
| `txctl` | `test-system-net-link-txctl` | 2 | 1 / 1 / 0 / 4 / 1 / 0 | 1 | pass |
| `normal` | `test-system-net-link` | 1 | unchanged; `NETLINK_TX_EDGE_COMPLETED` 0 | | pass (42 s) |
| `nostatus` | `test-system-net-link` | 1 | unchanged; `NETLINK_TX_EDGE_COMPLETED` 0 | | pass (43 s) |
| `storm` | `test-system-net-link-storm` | 1 | unchanged; `NETLINK_TX_EDGE_COMPLETED` 0 | | pass (46 s) |
| N02 service link | `test-net-service-link` (`run_network_dhcp.py --case link`) | 3 | unchanged | | raw 33, 21–37 s |

The `denied` window delta includes the two stale-capability refusals (`0x70` and `0x74` returning -4) that run inside the window. Each TXDOWN case matches the amendment table exactly. Ordered kernel markers of the final TXDOWN-1 run: `NETLINK:TX_HELD:1`, window open, `EVENT:DOWN:2`, `TX_EDGE:2`, `TX_COLLECTED:1`, `QUERY:DOWN:2`; TXDOWN-2 collects after `EVENT:UP:3` with `TX_EDGE:3` and then completes a fresh TX unheld; the control collects before the down edge with no `TX_EDGE`. The runner reacts to kernel markers only (no wall-time triggers). Every run of each case has the same markers and values.

Inspected native network ELF (`net-probe`, link build) SHA-256 `17b780f619a37efc…` on all five link cases.

## Host checks

| Command | Result |
|---|---|
| `python3 -B -m unittest tools.tests.test_net_link tests.test_net_peer tools.tests.test_progress` | 62 tests OK (new: peer txprobe schedule, controller markers, verifier counterexamples, amendment table values) |
| `python3 -B -m unittest discover -s tools/tests` and `discover -s tests` with `GIT_EDITOR` unset | `tools/tests` 1387 tests OK (15 skipped); `GIT_EDITOR=true` makes the known roadmap-runner `Session` tests fail |
| `cargo +1.100.0 test --manifest-path sdk/Cargo.toml --locked -p nieuw-os-sdk-runtime` | pass |
| `cargo +1.100.0 clippy --manifest-path sdk/Cargo.toml --locked --all-targets -- -D warnings` | pass |
| `cargo +1.90.0 fmt --check` (kernel, SDK workspace, net-probe) | clean |

## Not run and limits

- No physical NIC or hardware (H04 needs a supported NIC and the agreed connection families); QEMU completes a dropped TX with `used.len` 0, so -27 says only that an edge was observed before collection (amendment item 2).
- The epoch-leak residual (amendment item 6) is unchanged: a physical device holding TX across down and up needs a broker reset before the up edge.
- The hosted native-system steps for the new cases need CI wiring in `.github/workflows/native-system.yml` (CI, #494). Until then this is local native evidence.
- N's ring-3 adapter mapping of -27 follows this change on #529; `test-net-service-link` still passes unchanged here.
- Not an independent audit, not hardware, not acceptance of H04.

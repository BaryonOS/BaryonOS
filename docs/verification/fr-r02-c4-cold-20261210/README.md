# FR-R02 C4 cold-start series (reference evidence)

Two measured attempts of 100 cold starts of the packaged Windows QEMU test
bundle on 10 December 2026. Attempt 1 is **invalid** and kept unfiltered as part
of the provenance; attempt 2 is **valid and passes 100/100**. C4 is reference
evidence only: it is not FR-R02 acceptance, which requires the full series and
the 24 h run on C6.

## Binding

| Item | Value |
|---|---|
| Source | `main` at `8504d5d2b771472887c953e2963b3f0853144773` |
| Profile | `native-window-session` |
| Bundle | `BaryonOS-C4-Windows-QEMU.zip`, SHA-256 `47ed4a569f0747eb6e462a4062b6af2156a412388598f03691614754ec6e2578` |
| Runner | `tools/run_fr_r02_cold.py` from #1019 at `88c413a6a1cc2c825a2b6ec77b1d8228db1c8233`, file SHA-256 `406dff3a751caee17e2a66d67a8cb6ac8336df8894c1649cdf25b1dbc28ca1c9` |
| Budget | `docs/verification/fr-r02-budget-20261209/BUDGET.json` at that head, SHA-256 `416fe1136b652bf62ce4a7c0c4d3c89744e970c1bb3d205bb702c7c5e4c34d08` |
| Command | `--label C4 --stop quit --cores 7,23` (one physical core); 100 cold starts on one persistent state |
| Host | KVM, QEMU 10.2.1 (Debian 1:10.2.1+ds-1ubuntu3.4), machine `pc-q35-8.2`, one local Linux host |

The runner extracts the ZIP into a new directory, checks every file against
`manifest.json`, copies `OVMF_VARS.template.fd` once per series and passes the
launcher's own QEMU arguments with only the accelerator, display and serial
target replaced.

## Results

| Attempt | Report | UTC | Result |
|---|---|---|---|
| 1 | `report-attempt1-invalid.json` | 10:55:17–10:56:31 | **Invalid.** Boot 62 measured a foreign load of 0.1585 on the pinned cores, above the budget's 0.10; the runner stopped the series. Boots 1–61 passed. Not filtered and not counted. |
| 2 | `report-attempt2.json` | 10:57:06–10:59:31 | **Valid, PASS 100/100.** `measured: true`, raw exit 0 on every boot, foreign load ≤ 0.0262, ready p50 1.146 s, p95 1.167 s, max 27.459 s, stop ≤ 0.066 s, VmHWM ≤ 165,428 KiB. |

`SHA256SUMS` holds the hashes of both reports; the files are the runner's
output, unchanged.

## Boot 64 outlier (#1072)

Boot 64 of attempt 2 took 27.459 s (3,445 CPU ticks, foreign load 0.0, serial
output identical to the other boots). It is the OVMF variable-store reclaim:
every boot, OVMF re-adds and deletes console paths that cannot connect in this
VM, so the persistent store fills after about 63 starts and the firmware
reclaims it during the next boot. A later reproduction on the same host, from
attempt 1's end-state store, measured the reclaim boot at 28.01 s under KVM and
10.97 s under TCG (normal boots 1.17 s and 3.95 s). The outlier is a property
of the launcher's persistent state, not of the runner; p50 and p95 are
unaffected. The launcher fix is in #1075.

## Limits

- One local host under KVM. No hosted run, no Windows host, no WHPX: the
  single-boot margin to the 30 s boot timeout under WHPX is **not measured**;
  under TCG on this host the reclaim boot took 10.97 s.
- The bundle boots the plain `OVMF_CODE_4M.fd` with an empty variable store:
  Secure Boot is not enforcing, so this boot chain is TEST.
- `--stop quit` is a host stop, not the product shutdown path.
- Host ready times measure the serial ready marker plus a non-uniform frame;
  they are not input-to-display latency. Physical hardware is not covered.

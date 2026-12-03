# R02 repaint attribution: results (3 December 2026)

**Status: diagnostic results of the frozen preregistration.** The method is fixed in
`../PREREGISTRATION.md`, frozen at `df93d129` before any run; that file is not changed
here. This is diagnostic evidence for GOLF R02 row 3 box 2
([#667 issuecomment-7341984541](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7341984541)).
It accepts no criterion for R02, U02 or U03, closes no box and changes no score. All
numbers are local KVM numbers: a regression and attribution guide, not product evidence
(ADR-R02-L1-BUDGETS-20261127).

Files in this directory:

- `results.json`: per-run and per-arm values, the decision record and the SHA-256 of each
  raw report and serial log. It contains no local paths.
- `RAW-SHA256.txt`: SHA-256 of every raw log, report, serial capture and local script. The
  raw files stay local (owner decision of 2 December on the evidence pipeline).

## 1. Execution against §§2–3

- **Base and patches.** Three disposable worktrees at `11ea9eb5`, one per arm. Before each
  `git apply`, the run script compared the patch SHA-256 with §2; all three matched. Arm M's
  working-tree diff has the same SHA-256 as `diag-tick.patch`. Nothing was applied to a
  tracked tree.
- **Toolchain.** `rustc 1.100.0 (0ef1bc386 2026-11-09)` in every arm, as pinned at the base.
- **Builds.** One build per arm with `--kernel-feature native-window-session-probe`, each with
  its own `NOS_BUILD_DIR` and `NOS_TARGET_DIR` inside its worktree. All three exited 0 at
  11:35:58Z. The built `window-compositor.elf` differs between the three arms.
- **Runs.** Local KVM (`NOS_QEMU_ACCEL=kvm`), `-smp 1`, the frozen run command with the
  SeaBIOS `--bios-rom` and `--vga-rom`, in the frozen order M W W′ W′ W M M W′ W from
  11:35:58Z to 11:46:27Z (`date -u`).
- **Conditions.**
  - Before each run the script waited until no `qemu-system` process existed. Every run
    started with none present and without waiting.
  - The one-minute host load at the start of each run was between 2.20 and 3.11.
  - K was informed of the slot before the first run. K had already stated no objection to
    the slot (recorded in [#530 issuecomment-7376638440](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7376638440), item 6).
- **Mid-run observation (reported, not a §3 condition).**
  - A 5 s process sample saw one `qemu-system` process from another local checkout once, at
    11:41:41Z, during run W2, which ended at 11:41:50Z.
  - §3 requires only that no other QEMU runs at the start, so W2 counts. Its frame time
    (558.6 ms) is the lowest of the three W runs.
- **Validity.** All nine runs count: raw exit 33 and every functional check passed. No run
  was repeated.

## 2. Primary outcome: `DIAG_F_WALL` per full frame

Every run detected 7 full frames (at least 1000 client blits each); the count is equal across
arms. Values are in ms per full frame (10 ms ticks).

| Arm | Runs (order of execution) | Mean | SD | Δ vs M | Detected (MDD 24 ms) | S = Δ / M |
|---|---|---|---|---|---|---|
| M | 498.6, 488.6, 487.1 | 491.4 | 6.2 | — | — | — |
| W | 564.3, 558.6, 562.9 | 561.9 | 3.0 | +70.5 | yes | 14.3 % |
| W′ | 498.6, 494.3, 502.9 | 498.6 | 4.3 | +7.1 | not detected | 1.5 % (below the MDD) |

The observed standard deviations are below the about 8 ms of #632 on which §4 based the
24 ms MDD. The MDD as preregistered is therefore not optimistic.

## 3. Secondary outcomes

- **REPLY bucket, ticks per full frame (means):** M 31.6, W 36.9, W′ 31.5. In M, REPLY is
  64 % of the frame wall time (31.6 of 49.1 ticks), in line with #632 (62–65 %).
- **Host `last_input_to_verified_app_image_s` (means, MDD 0.03 s):**

  | Phase | M | W (Δ) | W′ (Δ) |
  |---|---|---|---|
  | editor | 0.433 s | 0.490 s (+0.058, detected) | 0.447 s (+0.015, not detected) |
  | reopened | 0.459 s | 0.494 s (+0.035, detected) | 0.456 s (−0.003, not detected) |

- The menu phases are in `results.json` and are not used (§4).
- W's blit and system-call counts are reported only, never compared with M (§6). The client
  blit counter `DIAG_F_BLITS` is in `results.json` for every run.

## 4. Decision under §5

- Bracket [S(W′), S(W)] = [1.5 %, 14.3 %]. With this run's M of 491.4 ms per frame, the
  thresholds are 98.3 ms (20 %) and 245.7 ms (50 %).
- Both ends are at most 20 %. The preregistered outcome is **L1 (batched replies) first,
  then L2 (scheduler, K)**.
- The W′ end lies below the MDD and is reported as not detected, not as zero.
- Reading under §6: W overstates compositor per-tile work (L4), because its extra 0x81 calls
  can add switch cost that belongs to L2. W′ understates it (no `present` colour-to-bytes
  loop, no framebuffer write, warm cache). Even the upper end, W, stays below the 20 %
  threshold. Most of the REPLY wait in M is therefore round-trip and switch cost, not
  compositor per-tile work.

## 5. Reporting notes

- **K.** M includes the observer cost of the probe, so the attribution is read only as M
  versus W and W′ differences, never as absolute shares of an uninstrumented frame.
- **U.** No functional check failed in any arm. No arm effect against the byte-identity
  assumption of W was observed.
- **Scope.** One host, local KVM, one guest CPU, three runs per arm. No significance test
  is used (§4). The result directs the next lever; it is not a budget value.

## 6. Not covered

- No protocol or compositor change, no budget value and no K action other than the KVM slot
  (§7).
- Batched replies (L1, U's question (b)) follow separately, as preregistered.

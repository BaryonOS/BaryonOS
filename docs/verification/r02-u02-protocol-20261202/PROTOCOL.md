# U02 and R02 interaction-latency protocol, KVM diagnostic profile (frozen 2 December 2026)

**Status: frozen preregistration, not evidence and not acceptance.** This file fixes,
before any measurement, the open KVM cells of `ADR-R02-L1-BUDGETS-20261127` rule 1 for
the daily-interaction workload of U02. It closes roadmap-golf box U02-3 (GOLF U02 on
#667) and R02 row 1 box 3 (GOLF R02, #667 issuecomment-7341984541). No sample has been
taken under it. Its SHA-256 is recorded in the pull request and on #667; any later change
is a new dated amendment file in a new directory and never relaxes a value below.

Owners: Specialist R (method, profile split, workload), Specialist U (interaction classes
and measurement points, under `ADR-U-OWNER-20261127`), Specialist K (timestamp source).

## 1. What this protocol can and cannot show

- Profile: **KVM on the local Linux development host**. Role per the ADR tier 2 table:
  optimisation A/B and regression guard. It **cannot accept U02 or R02.** The ADR states
  that only physical input-to-display measurement is product evidence.
- Purpose: a guest-side gap analysis of the current window session against the tier 1
  targets, so that optimisations can be ranked by the largest evidenced gap (ADR rule 7).
- TCG (hosted CI) and WHPX results are out of scope. A hosted KVM runner is a different
  profile and needs its own frozen cells.

## 2. Reference values (tier 1, unchanged, owner decision)

| Class | Metric | Reference |
|---|---|---|
| (a) Regular local feedback | input acceptance to the first compositor commit with changed tiles | p50 ≤ 50 ms, p95 ≤ 100 ms, p99 ≤ 200 ms |
| (b) Light completion | input acceptance to the presentation of the frame that shows the finished result | p95 ≤ 250 ms |
| (c) External-I/O action | input acceptance to visible feedback and to a visible progress indication | both ≤ 250 ms |
| (d) Present intervals | interval between consecutive completed presentation passes | 16.667 ms reference period (60 Hz base, no cap) |

HiDPI uses the same values. These values are the reference line of the gap analysis only.
This protocol sets **no KVM pass or fail threshold** (ADR rule 2). A regression-guard
threshold, if one is wanted later, is frozen in a dated amendment before the measurement
that uses it and is never derived from values a candidate already reaches.

## 3. Profile cells (frozen)

| Cell | Frozen value |
|---|---|
| Build | `python3 -B tools/build.py --kernel-feature native-window-session-probe` plus the diagnostic TEST feature that enables the K5 timestamp; exact feature list recorded per run |
| Runner | `tools/run_window_session.py` with the repeated-interaction mode defined in section 6 (to be added by R; no other runner semantics change) |
| Accelerator and machine | `NOS_QEMU_ACCEL=kvm`, `NOS_QEMU_MACHINE=pc-q35-8.2`; CPU, SMP and memory exactly as fixed by the runner (currently `-cpu qemu64 -smp 1 -m 256M`); recorded per run |
| Resolutions | scale 1: 1280 × 720; scale 2 (HiDPI): 1920 × 1080; both measured, reported separately |
| Refresh rate | none physical in QEMU; present intervals are compared with the 16.667 ms reference period |
| Host | the local Linux development host; per run record CPU model, logical CPU count, host kernel, QEMU version and binary SHA-256, firmware hashes |
| Host preconditions | `ps -eo args \| grep -c '[q]emu-system'` returns 0 before each run; 1-minute load average below 2.0; K informed of the shared QEMU slot; no comparison across a kernel change |
| Timestamp source | the K5 boot-monotonic timestamp (TSC-derived, PIT-calibrated, 1 ms quantum, compositor-only consumer; GOLF K-KERNEL K5, #667 issuecomment-7342017252). If the call returns its explicit error, the run is refused |
| Memory budget | not measured by this protocol; persistent memory growth belongs to the R02 endurance protocol (GOLF R02 row 2) and stays open for every acceptance profile |
| Energy budget | not measurable on KVM; stays open for the physical profile |

## 4. Measurement points (guest-side)

All times come from the timestamp source in section 3. Host-side QMP or screendump times are
recorded for cross-checking only and never replace a guest value.

- **T_in, input acceptance.** Preferred: the kernel stamps each input event when it queues
  it for the compositor and delivers the stamp with the event. Acceptable alternative: the
  compositor reads the timestamp when it receives the event; such samples are labelled
  `compositor-receive` and are reported separately, never pooled with kernel-stamped
  samples.
- **T_first, first feedback.** The end of the first compositor presentation pass after
  T_in that changes at least one tile **attributed to that input** (the first `present`
  blit sequence in `sdk/examples/window-session/src/main.rs` that carries damage caused
  by the input). Attribution, in order of preference: (1) damage is tagged with the
  sequence number of the input that caused it, and only damage carrying the sample's
  sequence number counts; (2) if tagging is not available, the diagnostic feature
  freezes clock, timer and banner repaints, and a sample is invalid when any repaint not
  caused by input falls between T_in and T_first. An unrelated tile change never counts
  as first feedback.
- **T_done, completion.** The end of the first compositor presentation pass whose frame
  shows the finished result. "Finished" is defined per interaction by the same state the
  existing runner oracle checks (exact app-body image, switcher image or `SHELL_READY`
  where applicable). After each T_done the host captures one screendump; if it does not
  match the oracle, the sample is invalid (section 7).
- **T_progress, progress indication** (class c only). The end of the first presentation
  pass that shows the progress indication.
- **Present intervals.** The differences between the end times of consecutive completed
  presentation passes during the continuous-update workload.

U reviews the exact code locations of these points (GOLF box U02-2) before the first
measurement. A changed location that alters a definition above requires an amendment.

## 5. Workload

Every sample is one injected input followed by an idle gap of 500 ms measured from T_done
(or from 2 s after T_in if no T_done occurs), so that each sample starts from an idle
compositor. Input is injected through QMP `input-send-event` exactly as the existing runner
does. Before the first sample of each class in each run, 10 interactions of that class are
performed and discarded as warm-up.

| Class | Interactions (each repeated in rotation) |
|---|---|
| (a) feedback | calculator digit key; Materiaal editor character key; Tab focus move in Materiaal; pointer button press on a calculator button; pointer click that moves focus to the other window |
| (b) completion | the finished results of the class (a) inputs (digit shown, character shown, focus indicator moved by Tab, button result shown, focus frame moved); switcher opened; Alt+Tab switch completed; minimised window restored; clipboard paste shown in the target window |
| (c) external I/O | Materiaal save: feedback and progress indication; completion of the storage write is reported but has no budget here |
| (d) present intervals | a pointer window-move sequence of 60 relative steps, each step sent without waiting for the previous presentation |

Class (b) samples come from the same inputs as class (a) where the interaction has both a
first feedback and a completion; they are recorded once and classified twice.

## 6. Sample counts and runs

- At least **100 valid samples per class per scale** (ADR rule 4: a p99 needs 100), and at
  least 20 valid samples per individual interaction so that per-interaction p95 values can
  be shown. Class (d) needs at least 100 intervals per scale.
- At least **5 cold starts per scale**, each in a fresh disposable run directory; samples
  are pooled per class and scale across runs. Per-run summaries are published as well.
- Runs whose native gate does not pass (`raw_qemu_exit` 33 and `passed=true`) are excluded
  as a whole and listed with their reason.

## 7. Analysis rules

- Percentiles: nearest-rank over the pooled valid samples of one class, one scale and one
  timestamp-source label. With fewer than 10, 20 or 100 samples only the maximum is
  reported instead of p50, p95 or p99 respectively.
- Invalid samples are never dropped silently. A sample is invalid when the oracle check
  after T_done fails, when a timestamp is missing, or when the timestamp call failed. An
  input with no T_first within 5 s counts as a **lost-input event** and is reported
  separately (tier 1: no lost input).
- No outlier removal, no trimming, no per-run selection.
- Class (d): each interval longer than 1.5 × 16.667 ms counts as a late frame; late frames
  are reported separately from input latency (ADR rule 5).
- The result is published as a gap table against section 2. It never states that U02 or
  R02 is met.

## 8. Output format

Each run writes `u02-samples.json` next to its report: run identifier, source commit,
source fingerprint, scale, timestamp-source label, and one record per sample with
`class`, `interaction`, `index`, `t_in_ms`, `t_first_ms`, `t_done_ms`, `t_progress_ms`
(nullable fields), `valid` and `reason`. The summary file lists per class and scale: n
valid, n invalid, n lost, p50, p95, p99 or the maximum only, and the late-frame count.
Evidence goes into a new `docs/verification/r02-u02-kvm-YYYYMMDD/` directory with the raw
per-run files and their hashes.

## 9. Preconditions before the first measurement

1. K5 timestamp landed on `main` (K).
2. Measurement points of section 4 implemented in the compositor and reviewed by U (U02-2).
3. Repeated-interaction runner mode of sections 5 and 6 implemented and host-tested (R).
4. All three checked against this file; any deviation requires an amendment first.

## 10. Physical profile (open, owner lever)

The physical acceptance protocol is separate and its cells remain open: reference
hardware, resolution and refresh rates, input-to-display method with at most 1 ms
resolution, energy method and budget (H with the project owner, `OD-HW-TARGETS`). Only
that protocol can accept the U02 budget clause.

## Sources

- `docs/DECISIONS.md`, `ADR-R02-L1-BUDGETS-20261127` (tier 1 targets, profile table, rules 1 to 7, U interaction classes).
- #667: GOLF R02 (issuecomment-7341984541), GOLF U02 (issuecomment-7341992417), GOLF K-KERNEL K5 (issuecomment-7342017252).
- `docs/verification/u02-latency-baseline-20261123/README.md` (earlier host-observed TCG baseline and its limits).
- `tools/run_window_session.py` (input injection, scale geometry, oracles).

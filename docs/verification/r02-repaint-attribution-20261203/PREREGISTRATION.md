# R02 repaint attribution: preregistration (frozen 3 December 2026)

**Status: frozen before any run.** The commit that adds this file is the freeze. Its
base is `main` `11ea9eb5`. Nothing in this file is changed after a run; a change needs
a new directory and a new freeze.

This is diagnostic evidence for GOLF R02 row 3 box 2
([#667 issuecomment-7341984541](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7341984541)).
It accepts no criterion for R02, U02 or U03 and changes no score. Sources:

- R's analysis and addendum on #530:
  [issuecomment-7352719084](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7352719084) and
  [issuecomment-7353127953](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7353127953).
- U's GO with three conditions:
  [issuecomment-7375352052](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7375352052).
- U's patch review GO:
  [issuecomment-7376557315](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7376557315).

## 1. Question

Which share of the full-window repaint time is compositor per-tile work, and which is
round-trip and switch cost? In #632, REPLY was 62–65 % of the repaint time. Compositor
per-tile work is lever L4 (U); round-trip and switch cost are levers L1 and L2.

## 2. Base and patches (U condition 1)

The patches are applied only in a disposable checkout, never in a tracked tree. Every
arm uses the same base commit, `11ea9eb5`, and the toolchain that `rust-toolchain.toml`
pins at that commit (`1.100.0`).

| Patch | Applies on | SHA-256 |
|---|---|---|
| `patches/diag-tick.patch` | `11ea9eb5` | `7871b6075540171e07c824017a1fef2588e81d00aa05aa36a4b383c35331df7f` |
| `patches/arm-w.patch` | `11ea9eb5` + diag-tick | `071c9cbbe21cb53ae18a18defdc13501d27a2c6e667be42279d74ee4be436766` |
| `patches/arm-w-prime.patch` | `11ea9eb5` + diag-tick | `b5b292ec38ea4033958adce487b68d7dbdc1c64fb5011b3b68f17e5b85705fc6` |

- **diag-tick.** This is the #632 tick-split probe, rebased with no hand edits. The
  files it touches have not changed since `14b7a2f1`, so the patch is byte-identical to
  the version recorded at that base. It touches:
  - `kernel/src/m2/m3/window_session.rs` (snapshot table rows only);
  - `sdk/examples/materiaal/src/{lib,main}.rs`;
  - `sdk/examples/window-session/src/main.rs`;
  - `tools/run_window_session.py`;
  - `ui/surface-protocol/src/client.rs`.

  The new snapshot words are 704 to 864. No field at the base uses an offset of 704 or
  more (U).
- **W.** The Commit callback body (`copy_tile`, the switcher damage mark, and `present`
  including the 0x81 blit) runs twice, with one reply. The output is byte-identical (U).
- **W′.** It adds one `copy_tile` and one `scene.render` into a scratch buffer, kept live
  with `core::hint::black_box`. There is no extra 0x81 blit, no colour-to-bytes
  conversion and no repeated switcher damage mark.

U reviewed all three patches as recorded text with these SHA-256 values and gave GO. A
run is valid only if the patches it applies have these SHA-256 values.

## 3. Arms, order and conditions

- **Arms.** M = base + diag-tick; W = M + arm-w; W′ = M + arm-w-prime. The probe is
  identical in every arm, so its cost cancels in the differences.
- **Order.** M W W′ W′ W M M W′ W: three runs per arm. Each arm gets one build, with its
  own `NOS_BUILD_DIR` and `NOS_TARGET_DIR` inside the disposable checkout.
- **Conditions.**
  - Local KVM (`NOS_QEMU_ACCEL=kvm`) with a single guest CPU, as in #632.
  - No other QEMU process at the start of each run; this is checked and logged.
  - Host load is logged.
  - K is informed of the slot before the first run.
- **Build.** `python3 -B -u tools/build.py --kernel-feature native-window-session-probe`.
- **Run.** `NOS_QEMU_ACCEL=kvm python3 -B -u tools/run_window_session.py --clipboard
  --workspace --timeout 1800`, with the SeaBIOS `--bios-rom` and `--vga-rom` as in the
  #632 run script.
- **Valid run.** A run counts only with raw exit 33 and every functional check passed.
  A run that does not count is recorded with its reason, never retried silently, and
  repeated once at the end of the order. If the repeat also fails, the arm is reported
  as incomplete and no decision is drawn.

## 4. Outcomes

- **Primary.** The in-guest full-frame wall time `DIAG_F_WALL` per full frame, in 10 ms
  ticks, as the mean of the three runs per arm.
  - It is measured on the client side. A full frame is detected by at least 1000
    client blits, which the compositor arms do not change (U).
  - In #632 the standard deviation was about 8 ms per frame, so the minimum detectable
    difference (MDD) is about 24 ms per frame at three runs against three.
- **Secondary.**
  - REPLY bucket ticks per full frame.
  - The host `last_input_to_verified_app_image_s` for the editor and reopened phases
    only (MDD about 0.03 s).
  - The menu phases are reported but not used: they have 0.2 s retry steps, so their
    MDD is about 0.25 s.
- **Detection limit.** A difference below its MDD is reported as "not detected", never
  as zero. No significance test is used: a three-against-three rank test cannot reach
  two-sided p < 0.05. Decisions compare point estimates with the MDD.

## 5. Decision rule (U condition 2)

- The compositor share is S = (arm − M) / M on the primary outcome. It is read as the
  bracket [S(W′), S(W)].
- The denominator M is arm M's mean `DIAG_F_WALL` per full frame from this run. It is
  not #632's value and not the host proxy.
- Outcomes:
  - both ends at least 50 %: L4 (compositor work, U) first;
  - both ends at most 20 %: L1 (batched replies), then L2 (scheduler, K);
  - otherwise: L1 and L4 in parallel, one writer each.
- For illustration only: with #632's value of about 480 ms per frame, the thresholds
  would be 96 ms and 240 ms, both above the 24 ms MDD. The thresholds that apply are
  20 % and 50 % of this run's M.

## 6. Counters and known biases (U condition 3)

- **W doubles `display.blit` (0x81) calls.** Any blit or system-call count from W is
  reported, never compared with M. No functional check in W relies on such a count.
  - Checked at the base for the build feature `native-window-session-probe`: neither
    reader of the kernel display counters is compiled. Those readers are
    `kernel/src/m2/m3/desktop.rs` (feature `native-system-materiaal-probe`) and
    `kernel/src/m2/m3/display_fixture.rs` (feature `native-display-probe`).
  - The runner reads `DIAG_F_BLITS` only as a reported snapshot field. That field counts
    client blits.
- **Checks in every arm.** The pixel and screendump checks apply unchanged to all three
  arms.
- **W overstates L4.** Each extra 0x81 call is a system call. If the caller is not
  continued, it may add a switch that belongs to L2.
- **W′ understates L4.** It writes nothing to the framebuffer, skips `present`'s
  colour-to-bytes conversion loop (256 words to 1 KiB, U), does not repeat the damage
  mark, and runs its second pass with a warm cache. W′ is therefore a lower bound.
- W − W′ is not purely system-call cost.

## 7. Not in scope

- No protocol or compositor change and no budget value.
- No K action other than the KVM slot.
- Batched replies (L1, U's question (b)) follow separately.

# Loader DA parameters in HAUTH profiles (TEST, QEMU/swtpm)

Source: branch `h/o2-loader-da-20261210`, stacked on
`h/o2-recovery-codec-20261210` (PR #1080) @ `726867b3`. Specification: B's
O2 ADR note on #564 (comment c7581921528, item 7): in HAUTH profiles the loader
sets `DictionaryAttackParameters` with lockoutAuth to maxTries 32,
recoveryTime 600 s and lockoutRecovery 86400 s; elsewhere the TPM's own values
apply and are reported as such.

## What changed

- `drivers/tpm-crb` codec: `Request::DictionaryAttackParameters`
  (`TPM_CC_DictionaryAttackParameters` 0x13A, `authHandle` = `TPM_RH_LOCKOUT`,
  password session; 71 B with a 32 B lockoutAuth). Golden bytes, NV-mutation
  flag, the empty-response decode and every truncated response are host tests.
- Loader (`boot/loader/src/tpm_hauth.rs`, `tpm-hauth-*-test` builds only):
  right after the lockoutAuth step, it reads `TPM_PT_MAX_AUTH_FAIL`,
  `TPM_PT_LOCKOUT_INTERVAL` and `TPM_PT_LOCKOUT_RECOVERY`. When all three
  already equal 32/600/86400 it prints `LOADER-HAUTH:DAPARAMS:KEPT` and writes
  nothing; otherwise it sends the command with the bound lockoutAuth, reads the
  three values back, prints `LOADER-HAUTH:DAPARAMS:SET`, and halts with
  `DA_PARAMS` if they differ. The command buffer holding the lockoutAuth is
  wiped as for `HierarchyChangeAuth`.
- `tools/run_tpm.py`: every provisioned HAUTH boot requires exactly one
  DAPARAMS line, `SET` on the boot that sets lockoutAuth and `KEPT` otherwise.

## Native runs

`NOS_BUILD_DIR=build/native`, `python3 -B tools/build.py --kernel-feature native-tpm-crb --loader-feature tpm-hauth-provision-test` (exit 0), then
`python3 -B tools/run_tpm.py --case <case>`; swtpm 0.10.1, QEMU 10.2.1,
pc-q35-10.0, TCG, disposable state. `loader-hauth` started 2026-12-10T16:18Z.

| Case | Runner exit | Raw QEMU exit per boot | DAPARAMS |
|---|---|---|---|
| loader-hauth | 0 | 33, 33 | SET, KEPT |
| loader-hauth-unbound | 0 | 33, 35 (UNBOUND halt) | SET |
| loader-hauth-owner-squat-empty | 0 | 33, 33 | SET, KEPT |
| loader-hauth-da-counted | 0 | 33 | SET |
| loader-hauth-lockout-cut | 0 | 33, 33 | SET, KEPT |
| loader-hauth-cleared | 0 | 33, 35 (unenrolled halt) | SET |
| loader-hauth-cut-hauth-defined / -hauth-written / -cut / -lrec-written | 0 each | 33, 33 each | SET, KEPT each |
| loader-hauth-no-rng, -squat, -foreign-owner, -owner-squat, -foreign-planted, -unenrolled | 0 each | 35 (halt before the DA step) | none |
| normal | 0 | 33 | not applicable |

`transcript.txt` holds the loader marker lines of both `loader-hauth` boots
(SHA-256 `a677b3376991c953ee7d236c82c1c2ce7b38ba3546a8478363ee52a5b9d468a0`). Boot 1 runs the verify-only loader on the same swtpm
state and finds the values that boot 0 wrote, so they persist across boots.

## Limits

TEST only: QEMU and swtpm, no hardware TPM. The values are B's policy; this
evidence does not measure lockout timing (recoveryTime or lockoutRecovery
expiry) or a lockoutAuth failure against the new maxTries. Non-HAUTH profiles
keep the TPM's defaults (swtpm/libtpms: maxTries 3).

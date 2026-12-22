# ADR-B03-KERNEL-TRIAL-CONFIRM-20261222 — The product kernel confirms its own trial

**Status:** Accepted by Builder on 22 December 2026, within owner decision [ADR-B03-REL05-TPM-20261125](../DECISIONS.md#adr-b03-rel05-tpm-20261125--trial-boot-with-tpm-20-health-confirmation-rel-05-option-a). TEST profile only: public TEST keys, QEMU and swtpm.

**Problem:** The loader can start an update as a trial, but nothing in the started system could confirm it. The planned design (REL-05 sections 8 and 9) used a separate `native-update-trial` profile and a health service in ring 3 with a new `TrialConfirm` capability. The product is the desktop, so a confirmation from another profile says nothing about it.

**Decision:**

1. **Same kernel.** The desktop profile `native-window-session-net` confirms the trial. It already owns the TPM transport. There is no separate trial profile.
2. **Record.** The loader writes a 64-byte record at offset 352 of the BootInfo page: slot, attempt, health list, trial counter, version and manifest digest. It writes the record only for a trial, and a trial exists only on a TPM that has proven its identity. Without the record the kernel sends no NV command and no PCR 13 command. The planned offset 320 is in use by the floor record, and the planned state flags are not needed, because absence says the same.
3. **No new authority in ring 3.** The kernel reads the readiness words that it already watches in its own service slots. There is no new system call, capability or service. This replaces the health service and `TrialConfirm`: a compromised process cannot confirm directly, and there is no handle to steal.
4. **`HEALTH-LIST-2` (desktop).** Healthy means, at every tick for 10 seconds: init, the compositor, the volume service and, in a build that has it, the network service run; every service has reported ready and none is being recovered; the first trusted frame is drawn; the volume serves. A kernel that was built with another list does not confirm.
5. **One use.** The verdict is taken once per boot. Healthy: K1 to K4 of section 7.5. Not healthy after 120 seconds: only the `SEAL` event on PCR 13, then a reset. The `SEAL` also follows a refused write, so no later code in that boot can satisfy the policy of `CONFIRM`. When the connection to the TPM itself fails, neither the write nor the `SEAL` is certain. The kernel then sends nothing more, reports `CONFIRM_UNKNOWN`, and the loader reads `CONFIRM` at the next boot. The TPM calls of a process reach only its anchor index, so an open window gives no process access to `CONFIRM`.
6. **No cryptography in the kernel.** It copies the binding and sends TPM commands. The policy session is unsalted and unbound. Its nonce protects nothing and is not random; the policy is the value of PCR 13 and the command code.

**Privileged code:** this adds one fixed policy (when to confirm) to the kernel, which `kernel/AGENTS.md` allows only with a decision record. The alternative keeps the same decision in the kernel (list, one use, deadline) and adds a service and a capability to it.

**Residual risk:**

- A compromised init, compositor or volume service can report that it is ready. It can then confirm an authentic but broken release. It cannot admit unsigned code or lower a floor. This is the same limit as section 9.3.
- The list does not show that the network, sound or an app works.
- A damaged user volume makes every trial unhealthy. The old release then stays, also when the update is good.
- A kernel that stops before the deadline does not reset by itself. The attempt was already counted, so a power cycle continues correctly. A watchdog is open (U12).
- `HEALTH-LIST-2` describes a desktop without sign-in. When sign-in arrives (#564),
  its checks must also hold at the lock screen. Otherwise a trial that nobody
  signs in to fails three times and a good update is refused. The `SEAL` event
  changes PCR 13 during the session, so a key that is sealed to PCR 13 must be
  opened with that in mind.
- Switching the machine off in the first seconds uses one of the three attempts.

**Rollback:** Remove the record from the loader. The kernel then never confirms, and after three attempts the old release stays. No stored format changes.

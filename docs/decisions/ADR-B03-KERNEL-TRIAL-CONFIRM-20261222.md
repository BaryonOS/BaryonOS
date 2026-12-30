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
- `HEALTH-LIST-2` describes a desktop without sign-in; the amendment below adds the
  sign-in. The `SEAL` event
  changes PCR 13 during the session, so a key that is sealed to PCR 13 must be
  opened with that in mind.
- Switching the machine off in the first seconds uses one of the three attempts.

**Amendment, 30 December 2026 — an update counts only after a real sign-in (#1905). Proposed; it waits for Builder.** It replaces decisions 4 and 5 where they differ, and only in a build with sign-in. Builds without sign-in keep the rule above.

1. **The machine.** The list of decision 4, plus: the sign-in service has read the accounts and the TPM answers it, the settings service runs, and the running compositor has reported one whole page on the screen. This must hold for 10 seconds, within 120 seconds. Otherwise the kernel sends the `SEAL` and resets, as before.
2. **The person.** After that there is no time limit. An update can come at night, so nobody at the computer is neither good nor bad. The kernel confirms when somebody has signed in and that session has drawn the desktop, and the machine and this both hold for 10 seconds. A lock starts these 10 seconds again. A wrong password does nothing in either direction.
3. **A fault while it waits.** When the machine fails after it was good, the 120 seconds start again. The disk or the TPM can fail during a sign-in; the release is then not confirmed, and the computer restarts unless they work again within that time. A sign-in after they work again confirms as usual. A machine that is good for 10 seconds, fails and works again each time within 120 seconds is never refused in that start.
4. **No account.** A trial start makes no account, so nobody could ever sign in. When the records were read and hold no account, the machine alone confirms. Not when the volume reports that a damaged copy of its table can hide the last change: that change can be the account. Such a start waits until a restart, because nobody can sign in. Limit: a later save writes over the damaged copy, and the next start then no longer knows of the damage. The account is lost for the previous release too by then. Second limit, open for Builder: a release that looks for the accounts in the wrong place reads two empty places without a fault. It then says "no account", and the machine alone confirms it, although the previous release has an account. The trials do not show this, because both releases hold the same program. A mark that the previous release leaves outside the account records would close it. The counter in the TPM is not enough: it can come from an older installation.
5. **Attempts.** The loader still counts each start of a trial. Three starts in which nobody signs in lead back to the previous release, also when the update is good. The version floor and the refused version in the TPM are those of the design above. Nothing here changes the loader or lowers a floor.

Limits of the amendment: the network service stays in the list, as before. When it never starts, the computer restarts after 120 seconds, also while somebody is signed in and works. The sign-in service and the compositor report on themselves, so a compromised one can still help to confirm an authentic but broken release. That the page was drawn does not prove that a person can read it. `PCR 13` stays open until somebody signs in, which can now take days; section 7.5 already gives no process a way to use that. The record of the loader still names list 2, because another number needs a change of the loader; whether the list with sign-in gets a number of its own is a question for Builder.

**Rollback:** Remove the record from the loader. The kernel then never confirms, and after three attempts the old release stays. No stored format changes.

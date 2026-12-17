# ADR-B03-PRODUCT-TPM-20261217 — The update trust anchor as the first product TPM consumer

**Status:** proposed by the Builder on 17 December 2026 for the project owner's
review. It implements item E and item C of the evening amendment to
[ADR-OWNER-BUILDER-20261216](ADR-OWNER-BUILDER-20261216.md), and item 6 with
its afternoon amendment. One question is open for the owner (Open question
below). This record is a design. It is not evidence that any behaviour exists.

**Context:**
- B03 has signed updates with a UEFI version floor (`NieuwOsMinVersion`), and
  only TEST profiles run them.
- REL-05
  ([ADR-B03-REL05-TPM-20261125](../DECISIONS.md#adr-b03-rel05-tpm-20261125--trial-boot-with-tpm-20-health-confirmation-rel-05-option-a),
  [B03-REL05-TRIAL-BOOT-TPM.md](../implementation/B03-REL05-TRIAL-BOOT-TPM.md))
  designs a TPM-anchored trial boot. That design has the following parts:
  - a host model (`update-core::trial`, step S1);
  - frozen constants (`update-core::trial_tpm`, S2);
  - TPM codecs (`drivers/tpm-crb`, S3);
  - TEST loader probes for M1-HAUTH.
- The REL-05 loader trial path (S6) and the steps after it are not built.
- REL-05 halts on every TPM problem, and the owner approved that only for the
  TEST/QEMU/swtpm profile.
- The product image runs the kernel's `tpm-crb-core` probe and reports
  `ABSENT`, `READY` or `UNAVAILABLE` (#1241). It has no TPM consumer.
- The owner chose the update trust anchor as the first product consumer, with
  one TPM architecture, no licence coupling, and N04 and O2 to follow on the
  same architecture.

**Decision:**

1. **One architecture.**
   - The product consumer is REL-05 itself, built for the product loader and
     kernel. It reuses:
     - the S1 model as the single decision function;
     - the S2 constants and NV layout;
     - the `drivers/tpm-crb` codecs;
     - the kernel `tpm-crb-core` claim.
   - No second TPM abstraction, no new NV layout and no other key hierarchy
     are introduced.
   - Update authenticity stays independent of the TPM: the hybrid signature
     check against the pinned anchors runs first, in every TPM class.
2. **Product behaviour per TPM class.** The classes are those of item C,
   mapped to the REL-05 §10.1 detection. In the table below, *floor slot*
   means the finalized slot whose version equals the UEFI floor.

   | Class (REL-05 detection) | Boot | Start or apply an update | Trial confirmation | Recovery |
   |---|---|---|---|---|
   | Verified (identity proof, anchor intact) | REL-05 unchanged | REL-05 trial | REL-05 | REL-05 §10.5 |
   | Missing (`ABSENT`) | Floor slot only, full environment, marker `BOOT:TPM:ABSENT` | Fails closed: verified updates stay staged, not applied (see Open question) | Not applicable | Available |
   | Malfunctioning (`FAULT`, extend failure, PCR 13 dirty) | As missing, marker `BOOT:TPM:FAULT[:…]` | Fails closed, as missing | A trial in progress is not confirmed. The next boot with a working TPM resolves it under REL-05 §7.4 | Available |
   | Unknown identity (`UNENROLLED`) | Restricted recovery environment | Refused | Refused | Authenticated enrolment only (signed `ENROLL`, S3b), never automatic |
   | Replaced (`MISMATCH`) | Restricted recovery environment | Refused | Refused | Authenticated recovery, REL-05 §10.5 |
   | Reset (clear that keeps the EK; `ANCHOR_LOST`) | Restricted recovery environment | Refused | Refused | Authenticated recovery; a matching EK alone never re-provisions |
   | Unverifiable (`ANCHOR_BEHIND`, or identity unprovable) | Restricted recovery environment | Refused | Refused | Authenticated recovery |

   - **The floor slot alone.**
     - Without a working TPM, the loader boots only the slot whose version
       equals the UEFI floor, and never a slot above it.
     - A slot above the floor may be a rejected or unconfirmed trial. That was
       the security finding of 25 November 2026 against the withdrawn
       `DEGRADED` mode, so `DEGRADED` returns only in this narrow form.
     - The UEFI floor is not lowered in any class. Rollback protection against
       a disk-only attacker therefore stays in force.
   - **Restricted recovery environment.**
     - A separately signed recovery image, verified against the same pinned
       anchors. Its version is at least the UEFI floor.
     - It offers user data access where keys allow it, data export,
       authenticated recovery or enrolment, and accessibility.
     - It offers no sealed-key unwrap, no update application and no network
       grant beyond what recovery needs.
     - If no recovery image verifies, the loader halts with
       `BOOT:FAIL:TPM_IDENTITY` and `BOOT:RECOVERY:REQUIRED`, writing nothing.
       This is the fail-closed case of item C.
   - **Never, in any class:**
     - automatic enrolment;
     - a silent identity change;
     - a sealed unwrap on an unverified identity;
     - lowering a floor;
     - deleting encrypted data.
3. **Explicit reporting.**
   - Every non-verified class shows a persistent desktop notice through the
     settings service: "Secure updates are paused: the security chip is
     unavailable", with the repair route.
   - The serial marker names the class.
   - Missing TPM functionality is never silent.
4. **Interrupted updates.**
   - REL-05 §7.2–§7.5 order every write so that a power cut at any point
     leaves either the previous floor slot or the trial.
   - A TPM that disappears during a trial leaves the floor slot bootable, so
     the device does not become unbootable.
5. **Endurance.**
   - TPM NV writes happen only at trial start, confirmation, finalization and
     exhaustion (REL-05 §7.2–§7.5), never on an ordinary boot. NV endurance is therefore
     bound to the number of updates.
   - The native gate counts NV writes per boot and per update, and fails on
     any write during an ordinary boot.
6. **Kernel invariants (item D).**
   - `ADAPTER_BOUNDS`, `ENCODE` and `CLOCK_OVERFLOW` in the TPM adapter
     contain the failure in the TPM subsystem: the operation fails closed and
     the class becomes malfunctioning for that boot.
   - The kernel halts only when its own integrity is in doubt, for example
     memory corruption detected outside the adapter's bounds.
   - Each invariant gets a TEST fault-injection feature and a diagnostic
     marker.
7. **Slices, each ending in a native QEMU and swtpm chain on the product
   image.** All of this is emulated evidence, not hardware.
   - **P1:** the product loader classifies the TPM, without writes, and boots
     the floor slot or the recovery image per the table. Cases:
     - swtpm absent;
     - swtpm present and verified;
     - swtpm cleared;
     - swtpm replaced;
     - fault injection.
     Each case checks its marker and that the disk and NV hashes are
     unchanged.
   - **P2:** REL-05 S6 and S7 in the product loader and kernel: trial start,
     confirmation and finalization, with a power cut after every write.
   - **P3:** the update service and the desktop notice. Verified updates are
     staged and held in every non-verified class.
   - **P4:** authenticated recovery and enrolment (S3b, U13c).
8. **Licence.** This slice has no licence enforcement and no coupling to the
   device licence design (D-13).

**Open question for the owner.**
- With a missing or malfunctioning TPM, item 6 and its amendment make the
  update anchor check fail closed with no fallback. Verified security updates
  are then held until the TPM works again.
- The alternative is to apply verified updates at the UEFI floor alone,
  without a trial. This keeps devices patched and keeps anti-rollback against
  a disk-only attacker, but it loses health-confirmed rollback and TPM
  freshness.
- This ADR follows the literal rule: hold. The owner may choose otherwise
  before P3.

**Consequences:**
- Implementation and acceptance:
  - REL-05 and B03 stay open until P1 to P4 have native evidence.
  - No score changes.
- Changes to existing records:
  - REL-05's TEST halt profile is unchanged.
  - The pointer in ADR-B03-REL05-TPM-20261125 already directs the product path
    here.
  - The C665 contract text in REL-05 §7.8 and §10.2 gets a product column in
    P1, after this ADR is accepted.

**Rollback:**
- Withdraw this ADR before P1 merges. The product image then keeps its probe-only
  TPM path.
- After P1, revert the product loader feature. The UEFI floor and every slot
  stay valid, because P1 writes nothing.

# ADR-B03-PRODUCT-TPM-20261217 — The update trust anchor as the first product TPM consumer

**Status:** accepted (category A, decided by the project owner on
17 December 2026). Proposed by the Builder. It implements item E and item C of the evening amendment to
[ADR-OWNER-BUILDER-20261216](ADR-OWNER-BUILDER-20261216.md), and item 6 with
its afternoon amendment. It records the project owner's decisions of
17 December 2026 on its former open questions (Owner decisions below). This
record is a design. It is not evidence that any behaviour exists.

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
   mapped to the REL-05 §10.1 detection.
   - **Floor slot.** The slot whose version equals the UEFI floor variable
     `NieuwOsMinVersion` and whose signature and image digest verify.
     - Without a working TPM this is version equality only, because
       `FLOOR.last_digest` cannot be read.
     - That is sound only because a release version is never reused. An
       append-only release version registry (Owner decisions, item 1) makes
       reuse impossible, and the release gate refuses any version that is not
       its registry entry.
   - **Recovery floor.** The loader carries a compiled-in minimum recovery
     version (REL-05 step S9). A recovery image boots only at or above
     max(UEFI floor, compiled-in minimum), so its rollback floor never depends
     on the TPM.
     - Invariant: the UEFI floor is raised only after a recovery image at or
       above the new floor is durably installed and verifies. Every release
       carries a signed recovery image of its own version.
     - Two recovery slots, written new-then-switch (Owner decisions, item 4).
       - **Qualifying.** A recovery slot qualifies only if it passes every
         check of Verify below: hybrid post-quantum signature against the
         pinned anchors, image digest, compatibility with the running loader,
         and a security version at or above the recovery floor. A slot that
         fails any check, including an incompatible but signed image, is
         never selected and never shadows a qualifying one.
       - **Selection.** At boot the loader runs the qualifying slot with the
         *lowest* security version (ties: the lower slot index). Before a
         floor raise the old image is therefore still selected even when a
         newer image is already written; after the raise the old image is
         below the floor and the new one is the only qualifying slot. The
         floor raise is thus the single commit point, and no other selector
         exists. Retire below removes the old image after the commit, so an
         NVRAM reset cannot bring it back.
       - **Install.** The REL-05 step that raises the floor (finalisation of
         §7.3, or selecting a slot) first writes the new recovery image to the
         slot that is not selected. It never writes the selected slot.
         - The new security version must be strictly greater than the
           selected image's version; an equal or lower version is refused.
           The release version registry (Owner decisions, item 1) makes this
           the only legitimate case.
         - If no slot qualifies (first install, or both slots fail), the
           target is the lower-index slot that does not qualify; there is no
           good image to preserve.
       - **Verify.** After the write and a flush, the loader reads the slot
         back and applies the qualifying checks with the security version at
         or above the floor about to be set. A failure stops the raise; the
         floor and the selected image are unchanged.
       - **Activate.** Only then does it raise the floor in the REL-05 §7.3
         order: F1, the UEFI floor (`NieuwOsMinVersion`), is the commit point.
       - **Retire.** Immediately after F1, in every class and before any
         further write, the loader erases the old slot's header and reads it
         back. The old image is already below the committed floor, so it can
         no longer be selected, and an NVRAM reset can no longer bring it back.
         F2, the TPM `FLOOR` record, and F3, `TRIAL = IDLE`, follow where a
         Verified TPM exists.
         - Retire erases only a slot that verifies and is below the committed
           floor, and only while the other slot qualifies at that floor. The
           recovery image carries its release's version, and the release
           version registry (Owner decisions, item 1) makes versions strictly
           increasing, so after F1 the old slot is always below the floor.
         - A slot that verifies but whose version is below the UEFI floor is a
           retire left unfinished. The next boot erases it before handover.
           That is the only recovery-slot write outside a floor raise. It is
           idempotent and never touches a qualifying slot. A boot that halts
           without writing (the recovery halt below, `BOOT:FAIL:TPM_EXTEND`,
           or any other no-write halt) does not run it.
         - Residual, stated plainly: a power cut in the single step between
           F1 and Retire, followed by an NVRAM reset before the next boot,
           still leaves the older image selectable, in any class. This is a
           compound fault of two independent events; the recovery floor is
           then the compiled-in minimum, and the boot reports
           `BOOT:FAIL:UEFI_FLOOR_MISSING` on the restricted recovery path.
       - **Power loss.**
         - During the write, or after it and before F1: the old image is still
           selected and the floor unchanged. The written slot is either
           invalid or a newer qualifying image that is not selected.
         - Between F1 and Retire: the UEFI floor is raised, so the new image is
           the only qualifying slot; the next boot completes Retire.
         - Between Retire and F2: the next boot resumes at F2 under REL-05
           §7.3 with the raised floor kept (rollback protection holds).
         - Between F2 and F3: REL-05 §7.3 resumes at F3.
         - After F3, or after Retire where no TPM write follows: done.
         - No stage lowers a floor, selects an image below it, or leaves no
           qualifying recovery image.
       - **Interrupted install.** The next floor-raising attempt starts again
         at Install. The unselected slot is rewritten, which is idempotent and
         never touches the selected image.
       - P2 tests this with a power cut after every write.
     - If recovery is needed (a restricted or recovery row of the table
       below) and no recovery image qualifies, recovery is not available. The
       loader halts with `BOOT:RECOVERY:REQUIRED` and writes nothing
       (item C). A boot that needs no recovery is not affected.
   - **PCR 13 at handover.** Wherever TCG2 is present, the loader extends
     PCR 13 before handover: with `OPEN` or `CLOSED` per REL-05 when the class
     is Verified, and with `CLOSED` in every other class. Since the amendment of
     23 December 2026 a recovery start extends `RECOVERY` instead, in every class.
     - If that extend fails, the loader halts with `BOOT:FAIL:TPM_EXTEND` and
       writes nothing (REL-05 §7.1 step 9).
     - Reason: `TRIAL`, `FLOOR` and `GEN` are writable under
       `PolicyPCR(13 = 0³²)`. A kernel handed PCR 13 at zero could reset the
       attempt count and `max_rejected`, confirm a rejected trial on a later
       boot and loop trials without bound. That reopens the 25 November 2026
       finding.
     - A dirty PCR 13 at loader start is extended with `CLOSED` like any other
       value, so a pre-loader extend to `P_OPEN` cannot survive to the kernel.
   - **The kernel learns the class.** BootInfo carries it. The kernel's TPM
     driver issues no NV command and no PCR 13 command unless the class is
     Verified. This is defence in depth: the PCR policy is the primary bar.

   | Class (REL-05 detection) | Boot | Start or apply an update | Trial confirmation | Recovery |
   |---|---|---|---|---|
   | Verified (identity proof, anchor intact) | REL-05 unchanged | REL-05 trial | REL-05 | REL-05 §10.5 |
   | Missing (`ABSENT`), UEFI floor present and non-zero, floor slot verifies | Floor slot only, full environment, marker `BOOT:TPM:ABSENT` | Fails closed: verified updates are staged, not applied, until the non-TPM path is implemented and verified (Owner decisions, item 2) | Not applicable | Available, if a recovery image qualifies (note) |
   | Missing, UEFI floor absent or zero (NVRAM reset, or never set) | Restricted recovery environment at or above the recovery floor, marker `BOOT:FAIL:UEFI_FLOOR_MISSING`; otherwise halt `BOOT:FAIL:UEFI_FLOOR_MISSING`, `BOOT:RECOVERY:REQUIRED`, no write | Refused | Not applicable | Authenticated recovery |
   | Missing, floor slot absent, corrupt or unverifiable | As the row above, with `BOOT:FAIL:NO_VALID_SLOT` | Refused | Not applicable | Authenticated recovery |
   | Malfunctioning (`FAULT`: a command or NV error, or PCR 13 dirty), `CLOSED` extend succeeded | As Missing (same three rows), marker `BOOT:TPM:FAULT[:…]` | Fails closed, as Missing | A trial in progress is not confirmed. The next boot with a Verified TPM resolves it under REL-05 §7.4 | Available, if a recovery image qualifies (note) |
   | Malfunctioning, the extend failed | Halt `BOOT:FAIL:TPM_EXTEND`, no write (Owner decisions, item 3) | Not applicable | Not applicable | Power cycle or TPM service |
   | Unknown identity (`UNENROLLED`) | Restricted recovery environment | Refused | Refused | Authenticated enrolment only (signed `ENROLL`, S3b), never automatic |
   | Replaced (`MISMATCH`) | Restricted recovery environment | Refused | Refused | Authenticated recovery, REL-05 §10.5 |
   | Reset (clear that keeps the EK; `ANCHOR_LOST`) | Restricted recovery environment | Refused | Refused | Authenticated recovery; a matching EK alone never re-provisions |
   | Unverifiable (`ANCHOR_BEHIND`, or identity unprovable) | Restricted recovery environment | Refused | Refused | Authenticated recovery |

   Note: every Recovery cell and every restricted recovery environment above
   needs a recovery image that verifies at or above the recovery floor.
   Without one, the loader halts with `BOOT:RECOVERY:REQUIRED` and writes
   nothing.

   - **The floor slot alone.**
     - Without a Verified TPM, the loader boots only the floor slot, and never
       a slot above it.
     - A slot above the floor may be a rejected or unconfirmed trial, which
       was the 25 November 2026 finding against the withdrawn `DEGRADED` mode.
       `DEGRADED` therefore returns only in this narrow form, and only
       together with the PCR 13 rule above.
     - The UEFI floor is not lowered in any class.
   - **An enrolled device whose TPM becomes absent.**
     - Disabling the TPM in firmware moves a device from an identity class
       (restricted recovery) to Missing (full environment).
     - That grants nothing the TPM protects: sealed keys, anchors and trial
       confirmation stay unavailable, and updates stay held.
     - The loader sees the enrolment record on the ESP and reports
       `BOOT:TPM:ABSENT:ENROLLED`. The desktop notice names this case.
     - This follows item 6 (a missing TPM does not halt). It is recorded here
       as an accepted consequence, not an oversight.
   - **Restricted recovery environment.**
     - A separately signed recovery image, verified against the same pinned
       anchors and at or above the recovery floor.
     - It offers user data access where keys allow it, data export,
       authenticated recovery or enrolment, and accessibility.
     - It offers no sealed-key unwrap, no update application and no network
       grant beyond what recovery needs.
     - If no recovery image verifies, the loader halts with
       `BOOT:RECOVERY:REQUIRED` and the class's failure marker, writing
       nothing. This is the fail-closed case of item C.
     - Limit, stated plainly: an older signed loader with a lower compiled-in
       minimum, together with an NVRAM reset and no TPM, restarts the recovery
       floor. Revoking old loaders (UEFI Secure Boot `dbx`) is outside this
       record.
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
   - Containment in the kernel never re-enables TPM commands for that boot.
   - The kernel halts only when its own integrity is in doubt, for example
     memory corruption detected outside the adapter's bounds.
   - Each invariant gets a TEST fault-injection feature and a diagnostic
     marker.
7. **Slices, each ending in a native QEMU and swtpm chain on the product
   image.** All of this is emulated evidence, not hardware.
   - **P1:** the product loader classifies the TPM, writes nothing, and
     boots the floor slot or the recovery image per the table. The boot-time
     completion of an unfinished Retire is a write, so it arrives with P2,
     which is also the first slice that installs recovery images.
     - First, `update-core::trial` gains a product mode beside its TEST mode.
       Today its `Fault` class assumes that no kernel runs (`trial.rs`). The
       product mode adds the rows above and the PCR 13 rule, with the same
       exhaustive and fault-class tests. The TEST mode is unchanged.
     - "NV unchanged" is checked with `tpm_seed.observe` read-backs, as
       `run_tpm.py` does, not with file hashes.

     | Case | Injection | Expected |
     |---|---|---|
     | Absent | no swtpm | floor slot, `BOOT:TPM:ABSENT` |
     | Verified | enrolled swtpm | REL-05 boot, 0 NV writes |
     | 25 Nov regression | no swtpm, rejected v2 above the floor, boot hint B | floor slot boots; v2 never boots |
     | Floor slot lost | no swtpm, floor slot corrupt | recovery or `BOOT:FAIL:NO_VALID_SLOT`, no write |
     | NVRAM reset | no swtpm, fresh `OVMF_VARS` | recovery or halt, never floor 0 |
     | Old recovery image | recovery image below the recovery floor | refused |
     | Extend failure | TCG2 present, injected extend failure | `BOOT:FAIL:TPM_EXTEND`, no handover |
     | Handover authority | kernel attempts `NV_Write(TRIAL)` and an extend to `OPEN` in a non-Verified class | refused by the driver; NV unchanged via `observe` |
     | Handover authority, TPM layer | a TEST-only hook bypasses the driver check and sends `NV_Write(TRIAL)` after the `CLOSED` extend | swtpm refuses with a PolicyPCR failure; NV unchanged via `observe` |
     | Cleared | enrolled baseline, then `TPM2_Clear` | restricted recovery, `BOOT:TPM:ANCHOR_LOST` |
     | Replaced | enrolled baseline, then a fresh swtpm | restricted recovery, identity mismatch |
     | Unenrolled, anchor behind | REL-05 fixtures | restricted recovery |
     | Enrolled, TPM absent | enrolled baseline, then no swtpm | floor slot, `BOOT:TPM:ABSENT:ENROLLED` |

     The cleared, replaced and recovery cases need the signed TEST recovery
     image of P1. Power loss, an NV-write failure and TPM loss in mid-update
     belong to P2.
   - **P2:** REL-05 S6 and S7 in the product loader and kernel: trial start,
     confirmation and finalization, including the recovery-image write
     before each floor raise, with a power cut after every write. Explicit
     cases:
     - lowest-qualifying selection with a newer image written but not
       committed;
     - a cut between F1 and F2 on the recovery slots;
     - a cut between F1 and Retire, then the next boot completes it;
     - a cut between Retire and F2 resumes at F2;
     - an NVRAM reset after Retire never selects the older image;
     - an install with an equal or lower version is refused.
   - **P3:** the update service and the desktop notice. Verified updates are
     staged and held in every non-verified class.
   - **P4:** authenticated recovery and enrolment (S3b, U13c).
8. **Licence.** This slice has no licence enforcement and no coupling to the
   device licence design (D-13).

**Owner decisions (17 December 2026).** These replace the former open
questions and bind every slice.
1. **Release version registry (option A).**
   - An append-only registry of release versions and digests, with strictly
     increasing security versions and no reuse.
   - Its integrity is checked against the trusted base, including concurrent
     entries, deletion, modification, duplicates and rollback.
   - Signing and publication are bound to the registry entry and the exact
     digest. Two parallel releases cannot get the same version. Signed tags
     are an extra, not the mechanism.
2. **Updates without a working TPM.**
   - Security updates must not be denied permanently because a TPM is
     unavailable. A separate, verified non-TPM update path is required: Security
     Floor, post-quantum authenticity, rollback resistance, atomic
     installation and recovery from an interrupted update. Its design is a
     separate record.
   - Until that path is implemented and verified, verified updates stay
     staged and held in every non-verified class (fail closed). This is
     recorded as a release limitation. TPM-dependent invariants are never
     bypassed silently. Legal (J) coordinates the update and CRA obligations.
3. **PCR 13 extend failure.** The narrow fail-closed halt
   (`BOOT:FAIL:TPM_EXTEND`, no write) is confirmed. Loader TPM authority
   never passes to the kernel.
4. **Recovery image installation.** Two recovery slots written
   new-then-switch, as in item 2:
   - an existing verified recovery image is kept until its replacement is
     durably installed and verified;
   - the post-quantum authenticity, integrity, compatibility and security
     version checks are mandatory;
   - activation is atomic, and an interrupted installation recovers;
   - the floor is raised only after a qualifying recovery image is durably
     available;
   - power loss at any installation stage cannot bypass rollback protection
     or leave an unrecoverable transition;
   - a recovery image below the applicable floor never runs.
5. **Identity and separation.**
   - Unknown, replaced, reset or unverifiable TPMs get the restricted, verified recovery
     environment. There is no silent enrolment, no unwrap and no lowered
     floor.
   - Restricted recovery capabilities, user-data protection and the existing
     security boundaries are unchanged.
   - TPM trust, update trust and device licensing stay separate.

**Consequences:**
- Implementation and acceptance:
  - REL-05 and B03 stay open until P1 to P4 have native evidence.
  - No score changes.
- Changes to existing records:
  - REL-05's TEST halt profile is unchanged.
  - ADR-B03-REL05-TPM-20261125 gets a dated amendment in this pull request
    that records the revised product C665 behaviour and points here (item C
    requires this before the C665 contract changes).
  - The C665 contract text in REL-05 §7.8 and §10.2 gets a product column in
    P1, after this ADR is accepted.

**Rollback:**
- Withdraw this ADR before P1 merges. The product image then keeps its probe-only
  TPM path.
- After P1, revert the product loader feature. The UEFI floor and every slot
  stay valid, because P1 writes nothing.

## Amendment, 23 December 2026: one registration by an installation (owner decision)

**Decision.** An installation medium starts on any new computer. The system
records the computer and its TPM once, after the installation. From then on the
rule above, authenticated enrolment only, applies fully again. This is the one
exception to "never automatic".

**Not covered:** erasing the accounts of a registered computer, an installation
without a TPM, and installing again over a finished registration.

**Rules for the medium** (`boot/loader/src/installer.rs`,
`crates/update-core/src/registration.rs`):
- The installer image has its own signed role (`target` 3). The loader starts it
  only from a disk with the partition type of a medium, and starts nothing else
  from one. That type is not signed; it can only take away what may start.
- The release to install is in the update inbox, from which the loader never
  chooses. Its version becomes the exact version of the registration, and must
  not be below a floor of the firmware or the TPM, nor below the version of the
  installer that starts: a new computer has no floor yet.
- PCR 13: a recovery start now extends the distinct constant `P_RECOVERY`, which
  is never approved. This carries out the rule of
  [ADR-O2-RECOVERY-20261210](ADR-O2-RECOVERY-20261210.md); that record names the
  constant and gives no event, which is `BARYON-RECOVERY-V1`. The loader reads
  PCR 13 back when it was zero before, and stops when it cannot read whether it
  was. New beside it: an
  installer start extends the distinct constant `P_INSTALL`, event
  `BARYON-INSTALL-V1`, which is never approved either. The loader reads PCR 13
  back and starts the installer only when it is exactly `P_INSTALL`. It does so
  before it writes to the firmware. An older signed loader still
  extends `CLOSED` in both cases, so no real key may be made before both changes
  are in every loader that starts. The kernel computes the approvals itself,
  always for `P_CLOSED`, `P_OPEN` and `P_SEALED` together and for no other value.
  It signs only while PCR 13 is `P_CLOSED` (`Op::Approve` in
  `drivers/tpm-crb/src/o2.rs`).
- The loader writes one record, `PENDING`: the hash of a random token, that
  version, and whether the TPM may hold an unfinished registration. The kernel
  gets the token itself, and without a token gives no right to write any disk.
  It erases the record of the loader and its own static copy, but not the copies
  on its stack and in registers.
- The installer copies the release from memory; the loader checked those same bytes.
  See the amendment of 24 December 2026.
- An installer image has no account functions. The signer must keep to that: the
  loader sees only the signed role.
- In the TPM it extends PCR 13, and never writes the floor. Before a token it
  defines each index that the registration still needs, with the same attributes,
  policy and size, and one counter like the epoch counter of a first account, all at
  once, and removes them. So a TPM with an owner password, without its owner
  hierarchy or with too little space is refused before the disk is erased, and not at
  the first start or the first account. These indices have the numbers `0x0100B328`
  to `0x0100B32C`, which are reserved for this only: `0x0100B300` to `0x0100B31F`
  belong to the updates, `0x0100B320` to `0x0100B327` to the accounts. They are
  never written, so a removed counter does not raise the first value of a later one;
  that was measured with the software TPM only. The next start of a medium removes
  one that a power cut left, and so does the registration before it defines its own
  indices. An index at these numbers that is not exactly ours stays; for a medium it
  is a refusal. Every error of the TPM in this trial is the refusal "accepts no new
  records", also when the TPM is only busy. The serial port then names the step and
  the answer.
- Before that trial the loader makes the endorsement key and lets the TPM prove it,
  as the first start does. A TPM that cannot do so, as with an endorsement password,
  is refused before anything is written.
- Without a token the installer still starts, for one of nine reasons. The reason
  is on the serial port now; the screen of the installer shows it with the next
  change of the installer service. The reasons: no
  TPM, no random source, firmware variables that cannot be read or written, a
  registered computer, TPM records of an earlier installation, no valid release,
  a release that is too old, a TPM that accepts no new records, or a TPM that does
  not prove its endorsement key.
- A TPM that fails, or a PCR 13 that is not zero at the start, stops the loader
  before any write. This includes a firmware that has the ACPI table of a TPM but
  gives no way to use it: that is not a computer without a TPM. The screen then
  asks to switch the computer off and on again.

**Unfinished registration.** A new medium may delete `REGISTERED` only while
`PENDING` has the same token hash and the TPM holds nothing but what the
registration itself writes: `TRIAL` and `CONFIRM` empty, `FLOOR` at most the
version in `PENDING`, `GEN` with or without a value, and no other index of this
system. This is part of completing the one registration that the owner decision
allows. A finished registration has no `PENDING` and is never cleared. TPM
records without a `PENDING` stop the medium, and it writes nothing.

**First start of the new disk** (`boot/loader/src/first_start.rs`). The loader
registers only with a valid `PENDING`, the token with that hash on the start
disk, and in slot A the verified release of exactly the version in `PENDING`,
with slot B empty. It proves the endorsement key, and then writes `REGISTERED`,
the firmware floor, the four update indices and their first records. Before each
write it reads what is there, so after a power cut the next start goes on at the
first write that is missing. It reads all indices back in one proven session,
deletes `PENDING`, reads that back too, and only then starts the system. It
never writes the disk. Any other state with a `PENDING` stops the start with
`BOOT:REGISTRATION:STOPPED:<n>`: no release and no recovery image starts, and
`PENDING` stays. The screen says to start the installation medium. Without a
`PENDING` the token on the disk counts for nothing.

**The token goes away before any process runs**
(`kernel/src/m2/m3/volume_token.rs`). At every start from an installed disk the
kernel reads the first sector of the update inbox with its own block driver. When
it begins with `BARYON-INSTALL-1`, the kernel writes zeros to that one sector,
flushes, and reads it back, before any process exists. It does this only on the
disk that the loader recorded, never on the medium or another disk. A start after
a power cut in between does it again. When a step fails, no process starts, the
screen says so, and the next start tries again.

After a refused flush the next start can read the zeros from the write cache of
the disk. It then goes on without a new flush (30 December 2026, #2275). This is
accepted: without `PENDING`, which is gone before the kernel starts, the token
counts for nothing. A start that finds it back after a power failure erases it
again. Personal data that reached the disk lies outside the copy, so such a disk is
not offered as one that never ran, also when the token is back. A flush at every
start would stop a computer whose disk refuses it, for a token that has no use any
more.

**A disk that never ran is offered again** (`crates/install-plan`). A complete
installation counts as unfinished while it has the token in its place, its own
partition table, and nothing outside the copy, so also no personal data. The
version of its release does not matter, because the consent is for a full new
copy. The installer first erases the old copy, while the table and the token still
name the disk; then the two headers, the entries and the token; and only then it
writes the new copy, with a flush after each step. So the medium that installs
recognises the disk after a power cut at any moment. A medium of another version
does so until the new copy begins, and again when the installation is complete; in
between it treats the disk as unknown and does not offer it. A disk without the
token is never offered.

From then on `REGISTERED` names the TPM that must prove itself. A product loader
no longer reads a signed `ENROLL` file: a file on the start disk never decides
which TPM belongs to a computer. Only the TEST feature `enroll-file-test` does.

**A `PENDING` that is left over** exists when a medium was started and the
installation was cancelled, failed, or never started from its new disk. It is
not cleared. It counts only for a disk with its token and exactly its version;
the next start of a medium replaces it; it cannot lower a floor, because a
floor above its version stops the registration. It cannot block a registered
computer: a finished registration has deleted it, and a medium writes none
while `REGISTERED` exists. Both together with different tokens can only come
from a changed firmware store, and stop the start.

**Remaining risk.**
- `PENDING` or `REGISTERED` that is there but is no valid record stops both the disk
  and the medium, because nobody can tell whether the computer has a finished
  registration. There is no repair in the system. The person can only have the
  firmware erase its variables, where it offers that, and start the medium again.
  When the medium then refuses because of records in the TPM, the TPM must be
  cleared in the firmware too. That ends the access to all data that is sealed to it,
  so it is only right without data on the disk that is still needed.
- A copy of all sectors that is made before the first start has the same token. On
  the same computer it can register instead of the disk that was installed, while
  `PENDING` is there.
- In the trials with QEMU 11.2.0 a helper sends a command to QEMU every second for the
  whole start, because that version can lose the wake-up after a TPM command. So
  they do not show how a start behaves without that help.
- The three runners of these trials (`run_installer_kernel.py`, `run_first_start.py`
  and `run_installer_service.py`) are not in CI yet. Their results are local evidence.
- The registration trusts the computer as it is at that moment. Firmware or a
  TPM that was changed before the installation is registered as it is.
- It needs Secure Boot with a loader that the computer authenticates, and a
  signing key that is secret. The TEST keys are public, so an image signed with
  them is for tests only. With Secure Boot off a foreign loader can block the
  computer; it can also register a computer that was never registered.
- Whoever clears the firmware variables and also resets the TPM makes a new
  computer, which can get an older release. A password then opens nothing of the
  old system.
- Starting the medium again after a good installation, before its first start,
  replaces the token; an automatic restart with the medium still in the computer
  does that too. The new disk then does not start. The installer offers it again.
- After a finished registration a broken disk blocks the computer. Installing
  again over a registration and a real recovery image are conditions for a
  public release.

**State.** Both halves are built and run in QEMU with a software TPM and the TEST
keys. No physical TPM and no firmware of a physical computer was used.

## Amendment, 24 December 2026: the loader reads the installation medium

**Decision.** The loader reads the parts of the medium that the installation needs,
through the firmware, into memory. The kernel and the installer read them only there.
The kernel needs no driver for that medium. The installer receives a read-only
capability for the copy. The firmware must support the medium, its GPT layout and
512-byte logical sectors. This replaces direct access to the source device.

**Rules** (`boot/loader/src/installer.rs`, `crates/boot-protocol/src/medium.rs`,
`kernel/src/m2/m3/volume_install.rs`):
- The loader checks the signature and the version of the release that will be installed
  against the bytes in memory. A read error or insufficient memory stops the loader
  with a message before handover. An invalid release can start the signed installer
  only without a token to explain the refusal. No target can be written.
- The copy is 163,849 sectors, about 80 MiB, in one piece of the memory type of the
  loader. A record of its own in the boot information names it. The record itself
  reserves the pages. The kernel checks loader ownership and excludes overlapping
  reservations before admitting any free frames. The copy stays reserved until restart.
- Only the installer reads the copy, one page at a time through the kernel. A write, a
  flush or any other request is refused.
- **The medium is never a target.** The loader passes the GUID of the partition table of
  the disk it started from. Before the kernel gives the right to write, it reads the
  first and the last partition table of the target. A table with a correct checksum and
  that GUID refuses the disk; a read error refuses it too. The installer does the same
  check to say why the disk cannot be chosen.

**Limits.**
- A second medium made from the same image has the same GUID, so it is refused as a target
  too.
- The trust chain to the loader still depends on the firmware. A check by a running
  loader cannot authenticate the loader that the firmware already started.
- The computer needs room for the copy beside the system; the trials use 512 MiB of memory.
- A trial in QEMU does not show that a real USB stick, a real NVMe disk or the firmware
  of a physical computer works.

## Amendment of 26 December 2026 — verify the installation copy (#1874)

Before issuing an installation token the loader also checks a signed `BOSMAN01`
manifest in the unused slot A manifest area of the installation medium. Target 4
identifies the installation copy. Its payload is exactly 32 bytes, the SHA-256
digest of every byte in `install_plan::PIECES` in order. This includes the full
firmware partition with padding, the first store header, the complete release
inbox with padding and the backup header. Neither slot A nor the temporary
alignment space in memory enters the copy.

The existing signature policy verifies this role separately from executable
roles. The loader computes the payload from the reserved copy, checks it with
the existing image verifier and requires the same version as the independently
verified inbox release. The installer and release checks and version floors
remain in force. Missing or invalid proof, including an older medium without
this record, leaves the installer without a token (C6). Rebuild the installation
medium. Installed disks and updates keep their formats. The virtual tests use
only TEST signers. This adds no trust anchor to physical firmware.

## Amendment of 27 December 2026 — installation preview

On the installation path the loader reads the medium and displays the
preparation prompt on the firmware text console before switching graphics
mode. It drains buffered input and waits without a timeout. Esc, a console
error or an unusable input event stops setup. Only F8 continues to graphics
validation and the existing TPM and registration checks. Choosing a target
and confirming a disk write remain separate installer actions.

Before F8 the loader must issue no TPM probes, PCR extensions or variable
writes and must grant no installer access. Even a capacity probe can create
and remove TPM indices. Verification therefore includes the command trace
as well as the final variables, indices and disk contents for both an idle
prompt and cancellation. Firmware measurements made independently of the
loader remain possible. This preview provides no physical EFI trust anchor.

## Amendment of 31 December 2026 — policy record and a start without a verified TPM

Decided by the Builder role, not built. ADR-B03-PRODUCT-POLICY-20261231 adds a record of
the policy in force to the TPM and to a UEFI variable. A registration is finished only
when the TPM record exists. The classes of the table above stay. In each class the images
are also checked under that policy, and without its record or its policy no release
starts. In the row "Missing" with a floor, "full environment" does not include a normal
sign-in: without a verified TPM an ordinary start asks for no password, PIN or recovery
key and says why. The recovery environment keeps accepting the recovery key under
ADR-O2-RECOVERY-20261210. The separate update route of owner decision 2 stays required.

## Amendment of 31 December 2026 — the copy has the length of its images

The places of the store become longer (ADR-KEPT-DISK-FORMAT-20261231, item 5), and copies of
whole places would need too much memory. This replaces the "complete release inbox with
padding" of the amendment of 26 December, and the function `install_plan::pieces` replaces the
constant `install_plan::PIECES` that it names. The loader works in this order:

1. It reads each inbox manifest of the medium once, into its own memory. A length counts only
   after the signature, the role and the limit of an image that can start.
2. Without two good manifests it copies no image, and no installation gets a token.
3. It adds the lengths, each rounded up to 4096 bytes, and then allocates the copy.
4. It puts those same manifest bytes in the copy and reads the rest of `install_plan::pieces`.
5. It checks the copy against the signed record in slot A as before, then both manifests and
   images in it, and requires the same lengths.

The record for the kernel has a new mark, `BOSMEDI2`, and both lengths. The kernel checks them
against the limit and the memory map, and gives them to the installer. The installed disk is
zero behind an image, so it keeps every byte that it had. A medium with the older record, whose
digest covers whole places, gets no token. Rebuild the installation medium.

## Amendment of 1 January 2027 — recovery without a signature of the project

Decided by the project owner, not built. In the rows "Replaced" and "Reset" of the table,
and in "Unknown identity" when the disk holds an account, recovery means the recovery key and the
proof of ADR-TPM-RECOVERY-PROOF-20270101, and no longer the signed record of REL-05 section 10.5.
In the row "Unverifiable" the same holds for `ANCHOR_BEHIND`. A TPM that cannot prove its identity is a
fault and has no route: nothing is written.
The restricted recovery environment and the rule "never automatic" stay.

# ADR-DEVICE-LICENCE-20261216 — Device-bound licence for the production edition

**Status:** accepted for implementation and CI acceptance testing (owner
decision T-1c, 17 December 2026). This is technical design approval. It is
not final legal approval of binding commercial terms. The project owner set
the licensing principle on 16 December 2026 (owner decisions O-1 to O-4,
given to Specialist J in its session).
- Licence code may now be written against this record, and CI may run LIC-01
  to LIC-34 (owner decision D-13 is met; ADR-OWNER-BUILDER-20261216 item 5).
- No production licence enforcement is activated, and no licence terms bind a
  customer, before the owner separately approves them. That rule must not hold up TPM, installer or
  recovery infrastructure (ADR-OWNER-BUILDER-20261216 amendment, item G).
- Specialist J owns the legal sections, Builder the technical design and
  Specialist CI the acceptance cases.
- This record supersedes the notice-only model in section 3 of the
  [device licence design draft](../legal/j70-device-licence-design.md).

**Context:** The production edition is licensed once per device. The owner's
principle is "One device. One purchase. Lifetime updates." Public Preview,
development and test builds are licensed separately and are not affected. The
source stays publicly readable, so technical enforcement binds only the
official signed images; the licence terms bind everyone else. The licence
check protects the commercial model. It is not a security boundary, and
nothing here claims perfect copy protection or offline revocation.

**Decision:**

1. **Installation needs a valid licence (O-1).**
   - The production installer does not complete installation without an
     authentic, verifiable licence bound to the device. A notification-only
     model is rejected.
   - Authenticity and device binding are verified **before** any irreversible
     step.
   - Without a licence, these remain available:
     - the hardware compatibility check;
     - licence acquisition and import;
     - installation preparation;
     - recovery;
     - access to the user's own data.
   - An unlicensed installation never becomes a fully operational production
     desktop.
   - A verification failure never destroys or locks data.
2. **Perpetual, signed and offline (O-2).**
   - A licence is a digitally signed perpetual record. It is verified offline
     after its first issuance and does not expire while the licensed device is
     in use.
   - Existing licences stay valid if licence issuance or the licensor ends.
   - The design supports:
     - offline reinstallation and licence recovery;
     - cryptographic agility and signing-key rotation;
     - long-term verification compatibility.
   - Private signing keys never ship and never appear in logs or artifacts.
   - What happens to new devices after issuance ends permanently is a future
     owner decision.
3. **The motherboard is the device boundary (O-3).**
   - A new motherboard is a new device and needs a new licence.
   - These changes never need a new licence on their own:
     - replacing or upgrading the CPU, GPU, RAM or storage;
     - replacing the power supply, cooling, peripherals or enclosure;
     - BIOS or UEFI updates.
   - A TPM reset or failure, including a firmware-TPM identity change after a
     CPU swap, does not end the licence for the same motherboard.
   - There is no general replacement or migration policy beyond the legal
     exceptions in item 5. Any further exception needs owner approval.
4. **Identity and transfer (O-4).**
   - The binding unit is the motherboard, and possession of a TPM-backed key is
     the proof. The key is non-exportable and gives proof of possession; it is
     supplemented by motherboard evidence.
   - The binding never relies only on CPU serial numbers, MAC addresses,
     storage identifiers or unauthenticated SMBIOS values.
   - When the original device is sold, the licence goes with it.
   - Moving a licence to a different computer is not offered, except as item 5
     requires.
   - Four cases stay distinct:
     - transfer of ownership of the licensed device;
     - reinstallation on that device;
     - repair of that device;
     - migration to a different device.
5. **Legal exceptions, kept as narrow as the law allows.** The section "Legal
   constraints" sets out where mandatory law limits items 1 to 4. Counsel
   reviews these narrowest alternatives before any binding term is published:
   - **Resale reissue.** A first acquirer who resells the licence on its own
     gets a controlled, privacy-preserving reissue. The buyer's device receives
     the licence and the seller's binding stops working (one in, one out).
     Source: *UsedSoft*, E-1.
   - **Conformity reissue.** These are remedied free of charge (Digital Content
     Directive, E-4):
     - a verified motherboard replacement under the hardware seller's warranty;
     - a verification fault that blocks a legitimate customer.
   - **Clear information before purchase.** The device binding, the installer
     gate and the hardware requirements are stated before the purchase (E-3).
6. **Separate editions.**
   - Preview, development and test builds use their own licensing mechanism
     with a separate trust anchor.
   - A preview, development or test licence is refused by the production
     edition, and the reverse.

## Legal constraints (Specialist J)

Status labels:
- `checked`: J read the primary text on 16 December 2026.
- `judgement`: J's assessment. It is neither legal advice nor a legal
  conclusion.

Enacted law is kept apart from proposals. All points go to qualified counsel
before binding terms are published.

| ID | Rule | Source | Status | Consequence for the design |
|---|---|---|---|---|
| E-1 | Selling a downloaded copy with a perpetual paid licence exhausts the distribution right. A second and any later acquirer of that licence is a lawful acquirer and may download the copy onto **their** computer (paragraphs 81 and 85, operative part 2). The reseller must make their own copy unusable (paragraph 78). The rightholder may use technical means such as product keys to make sure of this (paragraphs 79 and 87). A licence covering more users than needed may not be split (paragraph 86). | CJEU C-128/11 *UsedSoft* (Grand Chamber, 3 July 2012); Dir. 2009/24/EC Art. 4(2), 5(1) | `checked` | A term saying "the licence passes only with the original motherboard" probably cannot stop a resale of the licence on its own (`judgement`). The narrowest compliant alternative is the resale reissue of Decision item 5. The installer gate and the motherboard binding stay; the seller's binding is revoked, as *UsedSoft* allows. Whether a contract may stop an owner moving the licence to their own new computer is a separate question (E-2, CQ-2). |
| E-2 | Loading and running a lawfully acquired program for its intended purpose may not be prohibited by contract (recital 13). Other reproductions are permitted "in the absence of specific contractual provisions" (Art. 5(1)). A necessary backup copy may not be prevented by contract (Art. 5(2)). | Dir. 2009/24/EC recital 13, Art. 5(1), 5(2) | `checked` | Reinstallation and recovery on the licensed device stay free and unlimited. User backups, including the licence record, are never blocked. Limiting use to one device by a specific contractual term looks permissible (`judgement`, CQ-2). |
| E-3 | Before the contract, the trader states, where applicable, the functionality of digital content, including technical protection measures (point r), and its relevant interoperability with hardware and software (point s). | Dir. 2011/83/EU Art. 6(1)(r), (s) | `checked` | The purchase flow states the motherboard binding, the installer gate, the TPM and hardware requirements and the transfer rules. Without this the restriction is also open to challenge as non-transparent (E-5). |
| E-4 | Digital content must have the functionality, compatibility, continuity and security normal for its type (Art. 8(1)(b)). Updates needed for conformity are supplied (Art. 8(2)). A restriction resulting from a third-party right is a lack of conformity (Art. 10). The consumer has the remedies of Art. 14. | Dir. (EU) 2019/770 Art. 8, 10, 14 | `checked` | A licence check that wrongly refuses a legitimate customer is a likely lack of conformity (`judgement`). That is the basis of the conformity reissue in Decision item 5. A motherboard replaced under the hardware seller's warranty is the narrow case the owner asked to examine (CQ-4). |
| E-5 | A non-transparent term, or one that unfairly excludes consumer rights, does not bind the consumer. | Dir. 93/13/EEC Art. 3 to 6 | `judgement` (text not re-read on this date) | The terms state the binding, the permitted component changes and the transfer and reissue rules plainly. They do not claim to exclude E-1, E-2 or E-4. |
| E-6 | Data minimisation and privacy by design. | Reg. (EU) 2016/679 Art. 5(1)(c), Art. 25 | `checked` (text held locally) | Issuance needs the device's licence public key to reach the licensor once, and that key, linked to a licence, is pseudonymous personal data (`judgement`). Rules: <br>- Use a licence-specific key generated in the TPM, never the endorsement key or its certificate. <br>- Motherboard evidence never leaves the device. <br>- Issuance and reissue process only the licence public key and the licence number, for the purpose of issuing and reissuing. <br>- No telemetry and no account (D-9). <br>- The lawful basis, retention and Art. 13 information go to counsel (CQ-5). |
| E-7 | Security updates are distributed without delay and free of charge. The support period is at least five years and its basis is recorded. | Reg. (EU) 2024/2847 Annex I Part II(8), Art. 13(8) | `checked` | An installed system keeps receiving security updates whatever its licence state, including after a TPM fault. The installer gate never applies to updates. "Lifetime updates" is a design principle here, not a published promise (S-4, Q-15). |
| E-8 | Operating systems for consumer general-purpose computers must be accessible. | Dir. (EU) 2019/882; Warenwetbesluit toegankelijkheidsvoorschriften 2024 art. 2(1)(a) | `checked` (register C-9) | The compatibility check and the licence acquisition, import, reissue and recovery flows work with the keyboard and a screen reader. |
| E-9 | Manufacturers may not use contractual clauses or hardware or software techniques that impede repair of goods covered by its Annex II, unless justified, including by intellectual property. It applies from 31 July 2026. | Dir. (EU) 2024/1799 Art. 5(6), Art. 22 | `checked` | Not directly applicable: desktop and laptop computers are not Annex II goods, and the OS publisher is not the goods manufacturer (`judgement`). Reassess if Baryon OS is ever supplied preinstalled on Annex II goods. The component rules of Decision item 3 already go beyond this rule. |

**Owner decision T-1b (17 December 2026).** The bounds of
TEMPORARILY_UNVERIFIABLE are N = 100 degraded boots and T = 30 calendar days,
whichever is reached first. The owner approved these parameters for the
LIC-17 to LIC-32 harness. This is not acceptance of the whole ADR, which still
awaits the owner's review of the complete design, its security architecture
and J's legal assessment.

**Limits stated openly.**
- The source code is public, so anyone can build an unofficial image without
  the gate; the licence terms, not the code, govern that use.
- Offline revocation is imperfect: a revoked binding stops working only on a
  device that receives the revocation.

## Technical design (Builder)

Design only. No licence code is written before the owner has reviewed this
record (D-13), and no enforcement is activated without the owner's approval of
the final design. The licence check is not a security boundary. It never
touches the Security Floor: isolation, capabilities, key isolation, update
authenticity and protection of unshared data are the same in every licence
state.

**Components (planned, not yet written).**
- `crates/licence-core` (`no_std`): the licence record codec, signature
  verification and the binding state machine. Signatures reuse the hybrid
  Ed25519 plus ML-DSA-65 verification of `crates/update-core`, with a separate
  licence trust-anchor set.
- `services/licence`: a ring-3 service that holds the only TPM session used for
  licensing, through the `drivers/tpm-crb` transport. It has **no network
  capability**. LIC-10 is therefore enforced by the capability engine, not just
  asserted by a test. The installer and Settings read its status over IPC. No
  other process gets the licence key or the board evidence.

**1. Licence record and trust anchors.**
- A licence is a canonical, versioned record with these fields:
  - format version (it selects the algorithm suite);
  - edition: production, preview, development or test;
  - licence number;
  - the public part of the device licence key (LK);
  - issuance date;
  - the signing-key identifier;
  - the hybrid signature.
- Each edition has its own anchor set, compiled into its own signed images.
  A preview, development or test licence fails verification on a production
  image, and the reverse (LIC-16). The edition is shown in System information.
- Anchors follow the update-core anchor-chain model:
  - an offline root signs short-lived issuing keys;
  - the issuing key identifier is in every licence;
  - key revocations ship as signed data inside ordinary signed updates.
- Licences under a retired, unrevoked key stay valid. A revoked key is refused
  (LIC-13).
- Private keys never appear in images, logs or CI artifacts. The CI fixtures
  use public test keys only, as with `tools/update-keys/TEST-*`.

**2. TPM identity and motherboard evidence.**
- **Licence key (LK).** The licence service creates LK in the TPM storage
  hierarchy. It is a non-exportable signing key (ECC P-256 today; TPM 2.0 has
  no post-quantum algorithm). It is never the endorsement key (E-6).
- **LK derivation, with nothing stored on disk.** LK is a primary key that
  TPM2_CreatePrimary derives in the storage hierarchy. Its template is fixed,
  and its unique field is a digest of the edition and the request nonce. The
  licence file itself carries that nonce, so the same TPM derives the same LK
  again from the licence file alone. Nothing needs to survive on a disk, and
  no TPM NV slot is used. A TPM2_Clear changes the storage seed and therefore
  LK; item 5 handles that case.
- **Proof of possession.** At each check the TPM signs a fresh challenge with
  LK, and the service verifies it against the LK public key in the licence.
- **Board evidence, which never leaves the device.** The service records two
  digests in a local binding record:
  - **E1:** a salted digest of the endorsement-key public part. TPM2_Clear
    leaves it unchanged on a discrete TPM.
  - **E2:** a salted digest of the SMBIOS baseboard and system fields
    (manufacturer, product, serial and system UUID). The salt is random per
    installation.
- E2 is unauthenticated and never decides a binding on its own (item 4 of the
  decision). CPU, GPU, RAM, storage, PSU, cooling, network and firmware
  changes alter neither LK nor E1/E2 on a discrete-TPM board, so they need no
  prompt (LIC-08).
- **Integrity of the binding record.** The binding record is signed by LK. A
  verifier checks it against the LK public key in the vendor-signed licence,
  which needs no TPM. Only a new signature needs the TPM, so without a TPM
  nobody can create a new record. An older valid record can be replayed;
  item 4 bounds that.

**3. Installer gate (with the R01 installer chain).**
1. Acquisition. Without a licence the installer offers the compatibility check,
   acquisition, import, preparation and recovery.
   - It creates LK and exports a licence request holding only the licence
     public key and a request nonce (E-6).
   - The request leaves the device by a channel the user chooses: a file, a QR
     code, or an explicit network permission.
2. Import. The installer verifies, in order:
   - the record and its edition;
   - the hybrid signature against the image's anchors;
   - TPM proof of possession of LK.

   Then it records E1/E2.
3. Only after all three checks pass does it take the first irreversible step:
   the partition table and volume writes. Every failure before that point
   leaves the target disk byte-identical (LIC-02 to LIC-06 and LIC-14,
   checked by disk hash).
4. Reinstallation on the same board needs only the licence file, from the
   user's backup or recovery medium: the TPM derives the same LK from it. A new
   LK arises only when the storage seed has changed (item 5, LIC-11).

**Pending state before the first write.** Between acquisition and the first
write the installer holds two items:
- the salt;
- the request nonce.

Neither is secret: LK can be derived from the nonce only inside this device's
TPM. The E1/E2
digests are computed at import and are held in RAM. They never touch the
target disk. They are kept in the first available place, in this order:
1. **The installer medium**, when it is writable. The installer writes only
   its own pending-state file and never another file.
2. **A removable medium the user chooses.**
3. **RAM only.** After a reboot the installer creates a new LK and a new
   request. The licensor accepts a repeated request for a licence number that
   was never bound. That is not a reissue, and it does not count against the
   re-binding epoch.

The installer says which option is in use before acquisition starts. At the
first write the pending state moves into the binding record on the new system
volume, as part of the same install commit, and the pending-state file is
deleted.

Updates never pass through the installer gate (E-7).

**4. Licence states on an installed system (owner decision T-1).**

The service reports exactly one of four states. It separates a technical
failure from a demonstrably invalid licence, and the two are tested apart.

- **VALID.** A licence with a valid signature for this edition, an unrevoked
  key, a successful TPM possession proof of LK and matching board evidence (or
  a completed re-binding of item 5). Legitimate licences have no expiry date:
  a clock far in the future does not change this state.
- **Working TPM.** A TPM counts as working only when, in the same boot, all
  three hold:
  - TPM2_GetTestResult reports success, or TPM2_SelfTest succeeds;
  - a fresh possession proof over a test challenge, signed with an ephemeral
    key the service creates in that boot, verifies;
  - TPM2_CreatePrimary with the LK template returns a public key.
  Anything else is a technical failure. This includes a TPM signature that
  fails to verify while those checks pass: the service retries with fresh
  challenges, and if they keep failing, that is still a technical failure,
  never INVALID.
- **TEMPORARILY_UNVERIFIABLE.** A technical failure prevents the check, but
  there is trustworthy evidence that this device held a valid licence before.
  - Technical failures: TPM absent, faulty or timing out, or a TPM command
    error. A storage error is not one of them: the binding record is the
    evidence itself (see the no-evidence case under INVALID).
  - Trustworthy evidence, all three required:
    - a binding record whose LK signature verifies against the LK public key
      in the vendor-signed licence (this needs no TPM);
    - an epoch in that record that is not older than the degraded-state
      anchor below;
    - an E2 that matches this board. With the TPM absent, E1 cannot be read,
      so E2 is the only board evidence, and it is unauthenticated. This state
      therefore grants only time-bounded continuity, never a new binding.
  - The full environment stays available, but the state is bounded by a number
    of boots and a time since the last VALID check, whichever comes first.
    - **Degraded-state anchor.** The count and the high-water marks live in a
      UEFI non-volatile variable of the project vendor GUID, the same storage
      class as the B03 update floor. They are not on the disk. Restoring an
      older binding record or disk image therefore does not reset the bound.
      The service uses the stricter of the variable and the record.
    - A system clock earlier than the stored time high-water mark never
      extends the bound.
    - Only a VALID check (a TPM possession proof) resets the count.
    - **Write before grant.** Each degraded boot advances the count and
      writes the variable before the full environment starts. If the write
      fails, or reading it back does not show the new value, the device
      enters the recovery environment. A power cut between boot and write
      therefore never gives a free degraded boot.
    - **Limit, stated plainly.** Clearing the firmware's non-volatile storage
      (a CMOS or NVRAM reset), together with an older disk image, resets the
      bound. This is the same class as T7 of the B03 threat model, and it is
      not defended. Such a reset also wipes the B03 update floor. Each reset
      grants at most one further bounded period, and the reset can be
      repeated: in TEMPORARILY_UNVERIFIABLE the TPM is unusable by
      definition, so no on-device anchor survives it (Builder, design
      analysis). The service takes the stricter of the variable and the disk
      record, so the reset restarts the bound only together with a disk image
      older than the degraded period. LIC-29 measures this, and this text
      then records the measured result. A side effect of the reset on
      enrolled Secure Boot keys is not a designed barrier and is not claimed. The bound is a
      consumer-fair limit on a temporary failure, not a security boundary.
      The owner accepts this residual risk (decision T-1c). It is not removed
      by online activation, tracking or new hardware dependencies.
  - Owner decision T-1b sets the limits: 100 degraded boots or 30 calendar
    days since the last VALID check, whichever comes first.
    - 30 days means 30 × 24 h of elapsed time, measured as max(RTC,
      high-water mark) minus the last-VALID time.
    - Each boot first raises the high-water mark and writes it together with
      the count (write before grant).
    - Reinstallation or re-import while degraded keeps the variable, so it
      gives no new period (LIC-33). Only VALID resets it.
  - When the bound is reached, the device enters the recovery environment
    below. It shows the repair route (fix the TPM, re-bind under item 5, or
    the conformity reissue of item 7) and never deletes anything.
- **INVALID.** The licence is demonstrably invalid, or there is no trustworthy
  evidence of prior validity:
  - a forged or tampered record, a revoked key or an edition mismatch;
  - a deterministic key mismatch: a working TPM derives an LK public key that
    differs from the one in the licence. That means a different TPM or a
    changed storage seed, and item 5 is tried first. A signature that fails
    verification is never on its own a reason for INVALID;
  - hardware mismatch: E1 and E2 both differ with a working TPM, unless a
    re-binding of item 5 applies; or E2 differs while the TPM is absent or
    faulty;
  - no evidence: the licence file or the binding record is missing,
    unreadable or older than the degraded-state anchor. The system keeps two
    copies of the binding record, on the system volume and on the ESP. A
    storage error in one copy uses the other, so only a loss of both lands
    here. The repair route is a re-import of the buyer's own licence file
    (the import steps of item 3).
    - It works offline, needs no account or contact with the licensor, and
      costs nothing. The TPM derives the same LK from the licence file, the
      possession proof succeeds, and a fresh binding record with new salts is
      written.
    - This also covers a replaced or wiped system disk. A disk replacement is
      therefore never a paid repair and never needs the licensor.
    - Only a changed TPM storage seed (TPM2_Clear, or a new firmware TPM)
      needs more: the re-binding of item 5 or, failing that, the free
      conformity reissue of item 7.
- **UNLICENSED.** A device that never had a licence: a new installation does
  not complete (item 3).

**Observable interface for the gates.**
- Markers: `LICENCE:STATE:<state>` for the four states;
  `LICENCE:REASON:<code>` (TPM_ABSENT, TPM_FAULT, SIGNATURE_RETRY_EXHAUSTED,
  KEY_MISMATCH, BOARD_MISMATCH, NO_EVIDENCE, RECORD_ROLLBACK, REVOKED,
  BOUND_REACHED, ANCHOR_WRITE_FAILED); `LICENCE:DEGRADED:<count>:<elapsed_seconds>`;
  `LICENCE:ENV:<FULL|RECOVERY>`. All markers go to serial only and never carry
  a licence number, key or salt.
- Fault hooks exist only in TEST features `test-licence-fault-<x>`:
  tpm-absent, tpm-command-error, signature-corrupt, uefi-write-fail and
  uefi-readback-mismatch. They are never in a product image, and the
  release-image gate refuses them.
- Clock and disk faults need no hook: the runner sets the QEMU RTC base and
  swaps disk images.

**Recovery environment (INVALID, and TEMPORARILY_UNVERIFIABLE past its
bound).** There is no unrestricted production environment. The following
always stays available:
- reading and exporting the user's own data;
- licence acquisition and import;
- recovery;
- accessibility;
- the necessary security functions, including installing security updates;
- sign-in.

No licence state ever deletes, encrypts away or hides user data, blocks
recovery or withholds security updates. The licence check is not a security
boundary, and the Security Floor is identical in every state.

**5. Re-binding after a TPM reset or firmware-TPM change on the same board.**
- **Discrete TPM after TPM2_Clear.** The storage seed has changed, so the TPM
  no longer derives the old LK, but E1 still matches. The service creates a new LK and re-binds offline with no prompt
  beyond a notice (LIC-09).
  - The new binding record holds the old and new LK public digests.
  - The licence file itself is unchanged.
- **Firmware TPM after a CPU swap or firmware reset.** E1 changes too, so only
  E2 matches, and E2 is not authenticated. Re-binding therefore needs an
  explicit user confirmation.
  - Offline it is limited to one re-binding per licence per counter epoch.
    The counter is stored in the binding record and the user's backup.
  - Further re-bindings go to the conformity reissue (item 7) and are never
    refused silently.
  - Residual risk, stated openly: a copied licence combined with forged SMBIOS
    can pass one offline re-binding. This is accepted, because the check is
    not a security boundary.
- **TPM trust is separate from licence binding.** A successful licence
  re-binding does not restore TPM trust for sealed keys or rollback state.
  That still needs the explicit, authorised re-enrolment of
  ADR-OWNER-BUILDER-20261216 amendment item C (keyring O2 recovery path).

**6. Supported devices without a usable TPM.**
- LK is a software key, wrapped by a key derived from the installation secret
  and stored on the system volume. Binding uses LK possession plus E2 only.
  This is weaker and copyable, and the purchase flow states that before the
  sale (E-3).
- When the device later gains a working TPM, the service offers to migrate LK
  into it once, with a re-binding of the kind in item 5.

**7. Reissue procedures (Decision item 5).**
- **Resale reissue: one in, one out.**
  1. The seller runs "Release licence". LK signs a release statement (licence
     number, binding counter, nonce). The service then evicts LK and deletes the
     licence file and the binding records. A copy the seller kept would let
     the same TPM derive LK again. The revocation entry of step 3 makes such a
     copy invalid at the next signed update, which is the actual enforcement.
  2. The buyer sends the release statement, the licence number and their own
     new LK public key.
  3. The licensor issues the buyer's licence and adds an entry for the
     seller's old LK to the revocation data in the next signed update.
  - Revocation data never carries licence numbers or plain LK digests, because
    it ships to every device (GDPR Art. 25).
    - Each entry is a salted digest of a revoked LK public key. The list
      carries its own random salt, which changes with each list version.
    - A device checks only its own LK against the list. Nobody can link an
      entry to a licence number without the licensor's records.
  - **Scope of revocation.** An entry names exactly one LK public key, the
    seller's released one. It never names a licence number. It cannot match
    the buyer's LK, which another TPM or another request nonce derives, and it
    cannot match any other licence. A revoked device enters the recovery
    environment of item 4, so its data stays readable and exportable and
    nothing is deleted.
  - No motherboard evidence and no account are involved (E-6, D-9).
- **Conformity reissue (warranty motherboard replacement, wrongful refusal).**
  - The user sends the licence number and a new LK public key. Any purchase or
    warranty proof goes to support and is not stored on the device.
  - The reissue is free. The old binding is revoked the same way.
  - The user's data stays readable throughout (LIC-07).
- **Transfer with the device (LIC-12).** Nothing is done: the licence file and
  the binding records stay on the device, and its TPM derives the same LK. "Reset for a new owner"
  keeps the licence and removes all user data and profiles.

**8. Cryptographic agility.**
- The format version selects the suite, and verifiers keep every suite still
  in use.
- The hybrid signature means that breaking one algorithm alone does not allow
  forgery.
- LK is classical (ECC P-256) until TPMs offer a post-quantum key. A broken LK
  only allows a forged possession proof for an existing genuine licence, never
  a forged licence. LK moves to a post-quantum algorithm by the re-binding
  path once TPM support exists.

**Evidence plan.** This matches CI's LIC-01 to LIC-16 and uses the
swtpm-in-QEMU fixtures already used for O2 and B03. All cases below are
emulated; physical cases stay deferred.

- **Proof that the disk is byte-identical** (LIC-02 to LIC-06 and LIC-14):
  - The target is a raw image filled with random data, seeded per run.
  - The whole device is hashed before and after the run, and the two hashes
    must match.
  - The QEMU block layer counts write requests to the target, and the count
    must be zero.
  - **Positive control, LIC-01:** a successful install changes the hash and
    shows a non-zero write count. This proves the proof can fail.
  - **LIC-14:** the guest is killed at the marker printed just before the
    first write, and the hash and write count are unchanged.
- **LIC-09a, discrete TPM:** run TPM2_Clear on the swtpm state. The device
  re-binds silently with a notice, the licence file is unchanged, and the
  binding record holds both LK digests.
- **LIC-09b, firmware TPM:** replace the swtpm state while keeping SMBIOS.
  - The first re-binding needs explicit confirmation and succeeds.
  - A second re-binding in the same epoch is refused, with the
    conformity-reissue path offered.
  - A re-binding in a new epoch succeeds again.
- **LIC-10, no licence traffic:** the guest has a NIC with packet capture.
  - The capture must show zero packets from the licence service during every
    licence case.
  - Negative case: a test build of the licence service tries to open a socket,
    and the capability engine denies it with a marker.
- **LIC-12, transfer with the device:** two guests, A and B, each with its own
  swtpm.
  - Moving A's disk and A's swtpm state together keeps the licence valid after
    "Reset for a new owner".
  - Moving A's disk alone to B's swtpm needs re-binding, and is refused
    offline beyond the epoch limit.
- **QEMU with swtpm:** LIC-11, LIC-13, LIC-15 and LIC-16.
- **T-1 states (proposed rows for CI to number):**
  - **T1-a, technical failure:** stop or remove the swtpm after a VALID boot.
    The state becomes TEMPORARILY_UNVERIFIABLE, the full environment stays,
    and the boot counter advances.
  - **T1-b, bound:** start at the boot limit, and separately set the clock
    back and then forward. The device enters the recovery environment, and the
    clock rollback does not extend the bound.
  - **T1-c, demonstrably invalid:** a forged signature, a revoked key, an
    edition mismatch, and both swtpm state and SMBIOS replaced. Each gives
    INVALID and the recovery environment.
    - Data export, licence import, an accessibility setting and the
      installation of a security update each succeed.
    - Launching a production application is refused with a marker.
  - **T1-d, separation:** fault injection on every TPM command never yields
    INVALID, and every invalid input with a working TPM never yields
    TEMPORARILY_UNVERIFIABLE.
  - **T1-e, missing:** delete the licence file on an installed system. The
    state is INVALID, with the recovery environment.
  - **T1-f, no expiry:** with a working TPM, set the clock decades ahead. The
    state stays VALID.
  - **T1-g, record rollback:** after degraded boots, restore an older but
    validly signed binding record, or the whole disk image. The count and the
    deadline continue from the UEFI variable, and the bound is not reset.
  - **T1-h, board mismatch without a TPM:** remove the swtpm and change the
    SMBIOS fields. The state is INVALID, never TEMPORARILY_UNVERIFIABLE.
  - **T1-i, one copy lost:** corrupt the binding record on the system volume
    only. The state is unchanged, read from the ESP copy. Corrupting both
    copies gives INVALID with the re-import route.
  - **T1-k, disk replacement:** build the image onto a new blank disk with
    the same swtpm and the network disconnected, then import the original
    licence file. The state becomes VALID offline, with no reissue; capture
    shows zero packets.
  - **T1-j, limit record:** clear OVMF_VARS together with an older disk image.
    Repeat the reset a second and a third time. The run records how many
    further periods were granted (expected: one per reset), and that the
    reset with the current disk image does not restart the period (T1-g). This row documents the stated limit; it is
    not a defence.
- **QEMU with simulated component and SMBIOS changes:** LIC-08 (emulated part).
- **Physical boards:** LIC-07 and the physical part of LIC-08 stay deferred
  until physical testing is authorised.

Emulation is not claimed as physical evidence.

## Acceptance (Specialist CI)

Case list only. No workflow or harness is written until the owner has reviewed
this record. All cases apply to the production edition unless stated.

| Case | Expected outcome |
|---|---|
| LIC-01 valid | A signed licence bound to this board installs and boots fully. |
| LIC-02 missing | The installer refuses to finish, and nothing is written to the target disk. |
| LIC-03 forged | A licence with a bad signature or an unknown key is refused, as in LIC-02. |
| LIC-04 copied | A licence from another device is refused as a hardware mismatch, and no data is destroyed. |
| LIC-05 corrupted | A truncated or altered licence is refused with a distinct "corrupt" reason, without a crash. |
| LIC-06 hardware mismatch | A licence for another board is refused with a clear message and the recovery path. |
| LIC-07 motherboard replacement | A new licence is needed, except for the conformity reissue in Decision item 5. Existing data stays readable throughout. |
| LIC-08 permitted upgrades | After a CPU, GPU, RAM, storage or network change the licence stays valid, without a prompt. |
| LIC-09 TPM reset | On the same board the licence is re-bound offline, and data access is never lost. |
| LIC-10 offline verification | Verification succeeds with no network access; a test asserts zero network calls. |
| LIC-11 reinstallation | The same licence is accepted again on the same board. |
| LIC-12 ownership transfer | The licence follows the device to a new owner. A resale reissue binds the buyer's device and ends the seller's binding. |
| LIC-13 signing-key rotation | Licences signed under an old key stay valid, new licences verify under the new key, and a revoked key is refused. |
| LIC-14 installation safety | An interrupted or failed check leaves the target disk and existing data unchanged (hashes compared before and after). |
| LIC-15 recovery and data access | Recovery and read access to the user's own data work without a licence. |
| LIC-16 edition separation | Preview, development and test licences are refused on the production edition, and the reverse; the edition is shown. |
| LIC-17 technical failure (T1-a) | After a VALID boot, a stopped or removed swtpm, or a TPM command error or timeout, gives TEMPORARILY_UNVERIFIABLE. The full environment stays, and the anchor count rises by exactly 1 per boot. When the TPM works again, the next boot is VALID and the count and deadline reset. |
| LIC-18 bound (T1-b) | With the clock fixed, boot N+1 enters recovery. With the clock at or after last-VALID + T, the next boot enters recovery. Setting the clock back, then forward, then back again enters recovery at the same boot as the unmanipulated run, and the time high-water mark only rises. |
| LIC-19 demonstrably invalid (T1-c) | Each of these gives INVALID and recovery: a forged signature, a revoked key, an edition mismatch, both swtpm state and SMBIOS replaced, and a deterministic key mismatch: the swtpm is reseeded with the licence unchanged, the working TPM derives a different LK public key, and the item-5 re-binding is refused. In recovery, data export, licence import, an accessibility setting, sign-in and a security update install each succeed. Launching a production app is refused with a marker. |
| LIC-20 separation (T1-d) | Fault injection on every TPM command never yields INVALID, including a TPM that returns a corrupted or wrong signature without failing its self-test. Every invalid input with a working TPM, as defined above, never yields TEMPORARILY_UNVERIFIABLE. Both sets run in full. |
| LIC-21 missing (T1-e) | A deleted licence file on an installed system gives INVALID, recovery and the re-import route. |
| LIC-22 no expiry (T1-f) | With a working TPM and a clock decades ahead, the state stays VALID with no prompt. |
| LIC-23 recovery past the bound | Past its bound, TEMPORARILY_UNVERIFIABLE gives the same recovery set as LIC-19, including a security update install. Nothing is deleted or hidden, and the repair route is shown. |
| LIC-24 Security Floor in every state | In VALID, TEMPORARILY_UNVERIFIABLE, INVALID and recovery, the same capability, isolation and update-authenticity negatives pass. The licence state grants or removes no capability outside the licence service. |
| LIC-25 record rollback (T1-g) | After k < N degraded boots, a restored older (validly signed) binding record, or the whole disk image, continues from the anchor: recovery comes at the same boot as without the restore. A guest killed after the degraded boot starts and before the anchor write has not gained a boot. |
| LIC-26 board mismatch without a TPM (T1-h) | With the swtpm removed and the SMBIOS fields changed, the state is INVALID, never TEMPORARILY_UNVERIFIABLE. |
| LIC-27 one copy lost (T1-i) | With the system-volume copy of the binding record corrupted, the state is unchanged and read from the ESP copy. The reverse, with the ESP copy corrupted, also holds. With both copies corrupted, the state is INVALID with the re-import route. |
| LIC-28 disk replacement (T1-k) | The image is built onto a new blank disk with the same swtpm and no network, then the original licence file is imported. The state is VALID offline, with no reissue and zero captured packets. With a TPM2_Clear'ed swtpm, the same import is refused and the item 5 or reissue route is shown. |
| LIC-29 limit record (T1-j) | Clearing OVMF_VARS together with an older disk image restarts the bound. The run repeats the reset at least three times and records how many further bounded periods each reset grants and whether repetition renews the period each time (design expectation: one per reset, so at least three after three resets). A control run with the current disk image and no older image shows that the reset alone does not restart the period. Each reset grants at most one full period (100 degraded boots or 30 days). The run also shows that the B03 update floor is wiped. The measured result replaces the wording in item 4; the ADR claims no one-time bound without this evidence. Documentation of the stated limit; not a defence. |
| LIC-30 revocation scope | Device A (the seller) and device B (the buyer, another swtpm, the same licence file imported through the resale reissue) are both VALID. A signed update revokes A's LK public key. A enters recovery: its data is readable and exportable, and nothing is deleted. B stays VALID, with no prompt and zero packets. A revocation list holding a licence number instead of a key is refused by the verifier. |
| LIC-31 corrupted signature, working TPM | With self-test, the ephemeral proof and CreatePrimary all succeeding, the LK signature is corrupted on every attempt through injection. The service retries with fresh challenges, then reports TEMPORARILY_UNVERIFIABLE. It never reports INVALID, and the degraded count goes up by one. |
| LIC-32 anchor write fault | In TEMPORARILY_UNVERIFIABLE, a fault is injected first on the UEFI variable write, and separately on a read-back that returns the old value. Either fault leads to recovery before the full environment starts. The count never comes out lower than before, and a power cut injected between boot and write gives no extra degraded boot. |
| LIC-33 reinstallation while degraded | After k < N degraded boots with the swtpm stopped, the image is reinstalled onto a new blank disk with the same OVMF_VARS, and the licence file is re-imported. The state continues as TEMPORARILY_UNVERIFIABLE from count k and the original last-VALID time. Recovery comes at the same boot as without the reinstall, and the import grants no new period. |
| LIC-34 free, offline return to VALID | Past the bound, in recovery, the swtpm is restored with no network. The next boot is VALID, with the full environment, the count reset to 0, no payment or reissue step, and zero captured packets. Alternating absent and failing TPM states never resets the count. Only a VALID check does. |

Evidence levels: emulation with swtpm in QEMU covers LIC-01 to LIC-06, LIC-08
(simulated device changes), LIC-09 to LIC-11 and LIC-13 to LIC-16. LIC-07 and
LIC-08 on real boards stay deferred until physical testing is authorised.

## Questions for qualified counsel

- **CQ-1:** Does *UsedSoft* (E-1) apply to a consumer licence for an operating
  system? Is a term binding the licence to the original motherboard
  enforceable against resale of the licence on its own, and is the resale
  reissue enough?
- **CQ-2:** Under Art. 5(1) of Dir. 2009/24/EC and Dir. 93/13/EEC, may a
  contract and a technical measure stop an owner moving the licence to their
  own new computer?
- **CQ-3:** If the licensor stops trading, the resale and conformity reissues
  are no longer available. What must the terms say, and what must the design
  allow?
- **CQ-4:** How far do the remedies of Dir. (EU) 2019/770 reach for a
  motherboard replaced under the hardware seller's warranty, and for
  verification faults?
- **CQ-5:** What are the GDPR roles, lawful basis and retention for issuance
  and reissue data, and what Art. 13 information is needed?
- **CQ-6:** What pre-contractual wording meets Art. 6(1)(r) and (s) of
  Dir. 2011/83/EU for the binding and the gate?
- **CQ-7:** What enforceable wording and objective criteria fit "lifetime
  updates" (S-4, Q-15)?
- **CQ-8:** The resale reissue (item 7) needs a release statement that the
  seller's device signs. When that device is dead or its motherboard has
  failed, the seller cannot produce one, although the old copy is already
  unusable. Must a second route exist for that case to respect *UsedSoft*
  (E-1), and what proof may it require?
- **CQ-9:** After a second firmware-TPM change in one counter epoch, the
  full environment returns only through the conformity reissue, which needs
  the licensor (item 5). Is that compatible with the conformity duties of
  Dir. (EU) 2019/770 (E-4) and with owner decision T-1, which forbids losing
  entitlements through a technical failure?

**Consequences:**
- The device licence design draft keeps sections 1, 2, 4 and 5 as legal
  background; its section 3 is superseded by this record.
- The commercial EULA draft (sections 7 to 9) and the update and support policy
  draft follow this record once it is accepted.
- No repository split is authorised. Paid major-version licences and
  unrestricted device migration are rejected.

**Rollback:** revert the commit that adds this file. Owner decisions O-1 to O-4
stand; only the design and legal analysis recorded here are withdrawn. No code
depends on this record.

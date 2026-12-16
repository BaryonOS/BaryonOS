# J-70 device licence design (D-13) — joint draft

> **Update of 16 December 2026 (late):** the owner decided O-1 to O-4 (section
> 4). A licence bound to the motherboard is now required to complete a
> production installation; the notice-only model is rejected. Section 3 below
> is superseded by
> [ADR-DEVICE-LICENCE-20261216](../decisions/ADR-DEVICE-LICENCE-20261216.md),
> which holds the new design, the EU legal constraints (E-1 to E-9) and the
> counsel questions. Sections 1, 2 and 5 remain as background.
>
> Status: **draft for owner review.** Nothing in this document is implemented
> or approved for implementation. J owns sections 1, 2, 4 and 5; Builder owns
> section 3. Prices are out of scope (owner decision D-13). Status labels:
> `checked` = J read the primary text on the date given; *to verify* = not yet
> read; `judgement` = J's assessment, not a legal conclusion.

## 1. Owner requirements

From owner decision D-13 ([owner decisions](j70-owner-decisions.md)) and the
owner's design brief of 16 December 2026 (offline-first activation, digital
autonomy, minimal data processing, recoverability and lasting access to the
user's own files):

1. One-time purchase per device; permanent right of use.
2. All compatible future generations, major upgrades, feature and security
   updates, reinstallation and recovery are included for the supported
   lifetime of the device. No paid upgrades (S-5).
3. No subscription, mandatory account, telemetry or continuous online
   activation (D-9).
4. Verification is offline and privacy-preserving.
5. Ordinary repairs and component changes need no new licence; the
   motherboard is the device boundary (O-3); transfer with the device and as
   consumer law requires (O-4).
6. A licensing failure never destroys data, blocks recovery or withholds
   required security updates (D-8, D-13).

## 2. Legal requirements and the design constraints they impose

| ID | Requirement | Source | Status | Constraint on the design |
|---|---|---|---|---|
| L-1 | Security updates are distributed without delay and free of charge. | Reg. (EU) 2024/2847 Annex I Part II(8) | `checked` 16 Dec 2026 | The licence state must never gate, delay or condition security updates. |
| L-2 | The manufacturer sets a support period of at least five years (shorter only if expected use is shorter) and records how it was set. | Reg. (EU) 2024/2847 Art. 13(8) | `checked` 16 Dec 2026 | "Supported lifetime of the device" (D-13) needs an objective, published definition before any promise is binding (S-4, Q-15). |
| L-3 | For a one-off supply, the trader supplies updates needed for conformity for the period the consumer may reasonably expect. | Dir. (EU) 2019/770 Art. 8(2)(b) | `checked` 16 Dec 2026 | Same as L-1 for conformity updates, not only security updates. |
| L-4 | Processing is limited to what is necessary; privacy by design and by default. | Reg. (EU) 2016/679 Art. 5(1)(c), Art. 25 | `checked` (GDPR text held locally) | Nothing leaves the device for verification. The licence record holds no name, e-mail or payment data. A value that ties a licence to a buyer or a device can be personal data: keep it on the device and out of logs. |
| L-5 | No telemetry and no mandatory account. | Owner decision D-9; [privacy contract](../LOCAL-PRIVACY-CONTRACT.md) | decided | Verification runs fully offline; no "phone home", including on failure. |
| L-6 | A buyer may resell a downloaded copy licensed for unlimited time; the seller's own copy must become unusable. | CJEU C-128/11 *UsedSoft* | `checked` 16 Dec 2026 (paragraphs 78–88 and operative part; see ADR E-1) | Transfer must work without the licensor's ongoing cooperation, or with a procedure that does not depend on the licensor staying in business (Q-16). |
| L-7 | The manufacturer's name and postal or e-mail contact are supplied with the product. | Reg. (EU) 2024/2847 Annex II point 1 | `checked` 16 Dec 2026 | Shown in the licence and recovery screens. |
| L-8 | Operating systems for consumer computers must meet the accessibility requirements. | Dir. (EU) 2019/882; Warenwetbesluit toegankelijkheidsvoorschriften 2024 art. 2(1)(a) | `checked` (register C-9) | Activation, transfer and recovery flows are keyboard- and screen-reader-accessible. |
| L-9 | For paid digital content not on a tangible medium, the withdrawal right is lost only once performance has begun, with the consumer's prior express consent, acknowledgement of the loss, and the trader's confirmation on a durable medium. | Dir. 2011/83/EU Art. 16(m), with Art. 7(2) and 8(7) | `checked` 16 Dec 2026 (consolidated text of 27 Sep 2026) | Consent and acknowledgement are collected in the purchase flow, and the seller sends the confirmation at purchase (for example by e-mail). That is a sales-channel duty; the OS itself still needs no account (Q-6). |

**Consequence for failure modes (`judgement`, revised after O-1).** The
installer refuses to complete without a valid licence, before any irreversible
step. On an installed system an invalid or unverifiable licence must still not
lock files, block export or recovery, stop security or conformity updates, or
degrade the system after a delay.

**Continuity if the licensor stops (`judgement`).** Recovery after a
motherboard change and transfer both need someone to issue a new licence
record. If that depends on the licensor, the lifetime promise fails when the
licensor stops trading. Option to consider: the EULA commits that, if
licence issuance ends, an update is published that removes the licence check.
Owner decision O-2; counsel to review.

## 3. Technical design (Builder) — superseded

> **Superseded on 16 December 2026** by owner decisions O-1 to O-4 and
> [ADR-DEVICE-LICENCE-20261216](../decisions/ADR-DEVICE-LICENCE-20261216.md).
> The bearer record without device binding below no longer meets O-1 and O-3.
> It is kept for reference: the key separation (3.1), the structural isolation
> of the licence state from data and update paths (3.5) and the absence of
> network traffic (3.6) carry over.

Status: design proposal for owner review. Nothing here is implemented, and no
licence code is written before the owner approves (D-13). Each answer names
the section 2 constraints it serves.

**Design principle.** The licence check is outside every security and data path.
Under O-1 as currently framed, an invalid or missing licence can only produce a
notice. The design therefore spends no effort on copy protection. That would
add identifiers and failure paths (L-4, L-5) and buy nothing the notice-only
rule can enforce.

### 3.1 Licence record, signer and offline verification (answers question 1; L-4, L-5)

- **Contents.** The record is a small signed file with:
  - a format version;
  - a random 128-bit licence number;
  - the licence terms version (which EULA text applies);
  - the issue date;
  - an optional transfer counter (3.4);
  - the signature.

  It holds no name, e-mail address, payment data, hardware value or expiry
  date. Verification does not depend on the clock, because the real-time clock
  is unauthenticated.
- **Signer.** The record is signed with the signature scheme already used for
  signed updates (Ed25519 + ML-DSA-65 in `update-core`), but under a separate
  licence-issuing key with its own trust anchor. A compromised licence key
  cannot sign updates or policies, and an update key cannot issue licences.
  The anchor ships in the image like the update anchors.
- **Verification.** The record is verified fully offline, with the same
  verification code as updates. No network permission is involved (3.6).

### 3.2 Binding to "a device" without a persistent identifier (answers question 2; L-4, O-3)

**Recommendation: a bearer record with no device binding.** The record
licenses the device it is installed on, and the OS keeps exactly one record per
installation. Nothing derived from the hardware (serial numbers, TPM
endorsement key, MAC address, disk identifiers) is read, stored or hashed for
licensing. Every repair, including a disk, motherboard, TPM or full-board
change, therefore keeps "the same device" automatically, and O-3 needs no
technical rule.

The record still identifies the licence, and possibly the buyer through the
sales channel, so it can be personal data. It stays on the device and never
appears in logs or the system journal. Logs and the journal record only the
state: licensed, not licensed or invalid.

**Rejected alternative: binding to a device key.** The device would generate a
random key, and the record would be issued for that key. Issuing would need a
code exchange with the licensor at purchase. Recovery after TPM or keyring loss
would then need the licensor again, which conflicts with L-6 and O-2, and the
protection gained is void under a notice-only O-1.

### 3.3 Recovery after disk, motherboard or TPM loss (answers question 3; D-8, L-6, O-2)

- The record is an ordinary user-exportable file. It is included in the
  user's backup and export (S09), and the licence screen can show it as text
  and as a QR code for printing.
- Reinstalling or recovering imports the record. No licensor step is needed
  for any repair or reinstall, so recovery survives the licensor stopping
  (O-2).
- Losing the record never affects data or updates (3.5). It brings back the
  notice until the user imports it again.

### 3.4 Transfer (answers question 4; L-6, O-4)

- **Seller.** "Transfer licence" exports the record and then deletes it from
  the seller's installation, which then shows the notice. The seller's copy
  stops being licensed in the only sense the notice-only rule can express.
- **Buyer.** The buyer imports the record.
- **Licensor.** No licensor step is needed, so transfer survives the licensor
  stopping (L-6).
- **Optional deterrent (owner choice under O-4).** If the owner wants transfers
  to be traceable, the licensor can reissue the record with a higher transfer
  counter. That step must stay optional: an un-reissued record keeps working.
- **Open point.** Whether an honour-based transfer meets *UsedSoft* (the
  seller's copy becoming unusable) is counsel question Q-16. This design cannot
  enforce deletion on a device it does not control without adding the
  identifiers that 3.2 avoids.

### 3.5 Failure handling: no path from licence state to files, export, recovery or updates (answers question 5; L-1, L-3, D-8)

The isolation is structural and tested:

1. **Where the state lives.** The licence state lives in one unprivileged
   service. Its capabilities are its own record object and one status message
   to the shell, which can show at most a notice. It holds no volume, update,
   recovery, network or process capability. The record is a single object in
   the system configuration domain (volume domain 2), which domains 0 and 1
   cannot reach. That domain cannot reach them either (ADR-OWNER-BUILDER-20261216).
2. **No code dependency.** No crate in the kernel, boot loader, `update-core`,
   volume, keyring, recovery or export paths depends on the licence crate. A
   host test fails the build if one does, by checking the dependency graph.
3. **Native negative test.** The same image is booted with no record, with a
   record whose signature is bad, and with a malformed record. In each case:
   - signed security and feature updates still apply;
   - export and restore still complete;
   - files stay readable and writable;
   - nothing degrades after a delay (the gate runs past a timer boundary);
   - only the notice differs.

   Key separation is tested in both directions: a record signed with an
   update key is rejected as a licence, and a blob signed with the licence key
   is rejected as an update or policy.
4. **Unverifiable means not licensed, never worse.** A verification error
   counts as "not licensed" and never as an error state that stops startup.

### 3.6 Network traffic (answers question 6; L-4, L-5)

None. The licence service gets no network permission (N04 per-process
permissions), so it cannot send anything even on failure. Purchase,
withdrawal-right consent (L-9) and any optional reissue happen in the sales
channel, outside the OS. Delivering the record is a file the user imports.

### 3.7 Accessibility and information (L-7, L-8)

Import, export, transfer and the notice use the existing trusted dialog
component and the shell's keyboard and screen-reader support. The licence
screen shows the manufacturer contact required by L-7.

### 3.8 J review against section 2 (16 December 2026)

Section 3 meets L-1 and L-3 (3.5), L-4 and L-5 (3.1, 3.2, 3.6), L-6 for
recovery and transfer without the licensor (3.3, 3.4), L-7 and L-8 (3.7)
(`judgement`; not legal advice). L-9 stays a sales-channel duty. Points for
the owner:

- **Preview builds carry no record.** A Public Preview has no licence record
  and no technical end date. Its end date (D-8) is information in the release
  notice only.
- **Consequence of a bearer record.** One record can be copied to any number
  of installations, and the offline design cannot detect that. Under a
  notice-only O-1 the per-device limit is therefore contractual (EULA), not
  technical. This follows from D-9 and D-13 and is consistent with them; the
  owner should accept it knowingly when deciding O-1.
- **No revocation.** A leaked record cannot be withdrawn offline; a reissued
  record with a higher transfer counter does not invalidate older copies.
- **O-2 largely settled by design.** Existing buyers need no licensor for
  recovery or transfer. O-2 then concerns only new sales and the optional
  reissue under O-4.
- **Q-16 remains.** Honour-based deletion on transfer is the open *UsedSoft*
  point for counsel.

## 4. Owner decisions (decided 16 December 2026)

| ID | Question | Owner decision |
|---|---|---|
| O-1 | What may an unlicensed or unverifiable installation do? | The production installer does not complete without a valid, verifiable, device-bound licence; notice-only is rejected. Compatibility check, licence acquisition and import, installation preparation, recovery and data access stay available. Preview, development and test builds are licensed separately. |
| O-2 | What happens if licence issuance ends? | Signed perpetual licences verified offline; existing licences stay valid if issuance or the licensor ends. New devices after that are a future owner decision. |
| O-3 | Which repairs keep "the same device"? | The motherboard is the boundary. CPU, GPU, RAM, storage, power supply, cooling, peripherals, enclosure and firmware updates need no new licence; a TPM reset does not end the licence. Only narrow legal exceptions. |
| O-4 | Transfer procedure? | TPM-backed identity plus motherboard evidence. The licence follows the device to a new owner; no migration to another computer; controlled reissue only where the law requires it. |

## 5. Related counsel questions

Q-6 (pre-contractual information and withdrawal), Q-15 (lifetime-support
wording) and Q-16 (transfer and repair under *UsedSoft*), listed in the
[owner decisions](j70-owner-decisions.md) and grouped in the
[counsel review package](j70-counsel-review-package.md). The commercial
[EULA draft](j70-commercial-eula-draft.md) sections 7–9 and the
[update and support policy draft](j70-update-and-support-policy-draft.md) must
follow whatever this design settles.

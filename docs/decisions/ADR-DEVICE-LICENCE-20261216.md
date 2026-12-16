# ADR-DEVICE-LICENCE-20261216 — Device-bound licence for the production edition

**Status:** proposed, for owner review. The project owner set the licensing
principle on 16 December 2026 (owner decisions O-1 to O-4, given to
Specialist J in its session).
- No licence code is written before the owner has reviewed this record (owner
  decision D-13; ADR-OWNER-BUILDER-20261216 item 5).
- No production licence enforcement is activated before the owner explicitly
  approves the final design. That rule must not hold up TPM, installer or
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

**Limits stated openly.**
- The source code is public, so anyone can build an unofficial image without
  the gate; the licence terms, not the code, govern that use.
- Offline revocation is imperfect: a revoked binding stops working only on a
  device that receives the revocation.

## Technical design (Builder)

*Pending Builder's text.* It covers:
- the TPM identity and motherboard evidence;
- the installer gate;
- recovery and re-binding after a TPM reset or a firmware-TPM change on the
  same board;
- key rotation and cryptographic agility;
- the alternative for supported devices without a usable TPM;
- the resale and conformity reissue procedures of Decision item 5.

Fixed points from existing owner decisions:
- An absent or faulty TPM keeps the OS running, and TPM-dependent operations
  fail closed (ADR-OWNER-BUILDER-20261216 item 6).
- An unknown, replaced, reset or unverifiable TPM is never trusted silently.
  Re-enrolment is explicit, authorised and based on evidence
  (ADR-OWNER-BUILDER-20261216 amendment, item C). A licence re-binding can
  succeed while TPM trust for sealed keys and rollback still waits for that
  re-enrolment.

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

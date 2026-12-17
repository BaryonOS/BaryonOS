# ADR-OWNER-DELEGATION-20261217 — Owner decisions on Autopilot knowledge and acceptance, authenticated recovery, licence design, release signing, the test bundle, physical verification and third-party assistive technology

**Status:** accepted. These are project-owner decisions of 17 December 2026, given to the Builder specialist in answer to its list of open owner questions. They bind every later slice and do not reopen earlier decisions. The Builder records them here; the owner's wording is summarised, not quoted. Decisions that concern only commercial matters are recorded privately and are not part of this file.

**Context:** after the B03 dual-slot decision (ADR-B03-PRODUCT-TPM-20261217), no owner question blocked implementation, but several choices were open for later slices: the knowledge interface and acceptance of the native Settings Autopilot (ADR-ADAPTIVE-SETTINGS-PILOT-20261208, #1302), the production authenticated recovery of B03 P4 (REL-05 §10.3 left it to the owner), the device licence design (ADR-DEVICE-LICENCE-20261216), release signing (B04), the public test bundle, physical verification and third-party assistive technology (U04-ACCESSIBILITY-BROKER.md §8.4).

**Decision:**

1. **Autopilot knowledge interface: delegated.**
   - The Builder accepts the architecture after an independent CI security review, a J privacy review and coordination with Autoference.
   - The interface is versioned and supports authenticated knowledge, provenance, uncertainty, applicability, compatibility, rejection of stale or malformed snapshots, conservative offline defaults and native validation.
   - It has no mandatory network dependency and no persistent device identifier, and it never executes settings of another operating system directly.
   - Every adaptive change is bounded and reversible, the user can override it, and the Security Floor applies.
2. **Autopilot acceptance is a separate mandatory requirement.**
   - It sits outside the fixed 100-point rubric. Existing weights do not change and the score is not raised by it.
   - Full product completion requires both the original rubric and every additional mandatory requirement.
3. **B03 P4 authenticated recovery: architecture delegated.**
   - The Builder designs it, with an independent CI security review and a J review where applicable.
   - Recovery uses device-generated, high-entropy credentials that the user can keep offline. Sensitive recovery operations also require verified physical presence at the device. Physical presence alone never counts as authentication.
   - No vendor master key, no mandatory cloud service and no vendor escrow.
   - The design defines the lifecycles of the TPM owner, endorsement and lockout authorisations; EK identity binding; replacement, reset and clearing; and credential loss and its recovery.
   - It never enrols a replacement TPM silently, exposes protected keys, lowers the security floor or bypasses update authenticity. User-data protection and legitimate recovery are preserved.
4. **Device licence.**
   - All licensing principles approved earlier remain in force.
   - Implementation preparation, J's legal assessment and an independent security verification are completed first.
   - One consolidated final design then goes to the owner for approval before production activation.
5. **Release signing.**
   - The owner keeps control of the production signing keys, in an independently secured offline signing environment.
   - The Builder and CI may generate and use clearly separated TEST keys and test images on their own.
   - Production signing keys never enter CI, the development machine, a public repository or AI context.
   - The Builder and CI prepare reproducible artefacts, exact digest verification, and procedures for key rotation, revocation and recovery.
   - Production signing and publication each need a separate owner authorisation.
6. **Test bundle.** The pause on public upload of the QEMU test bundle stays until a suitable release candidate and the applicable distribution clearance exist. Private local builds, tests and authorised CI verification continue.
7. **Physical verification: non-destructive tests authorised now.**
   - This replaces the earlier deferral of all physical tests to the end of the roadmap.
   - Available hardware may be used for justified, bounded and reversible tests. Existing data, host operating systems, services, firmware, security configuration and validated AI settings are preserved.
   - Each of these needs its own specific owner authorisation: installation on a physical disk or any destructive write, a TPM reset or clear, firmware flashing, and every other irreversible operation.
   - No identifying hardware data is published: no serial numbers, hostnames, usernames, IP addresses, private paths, credentials or raw private logs.
   - Physical evidence, VM evidence and host-only measurements are kept distinct.
   - Formal human usability studies, hardware purchases and paid external audits remain separate owner decisions.
8. **Third-party assistive technology.**
   - Built-in accessibility is completed first.
   - The extensibility boundary is designed now, so that later third-party assistive technology needs no fundamental architectural change. It keeps read-only access first, explicit user grants through trusted system UI, revocation, least privilege and the protection of sensitive content.
   - Production activation of third-party access needs an independent security and privacy verification and the owner's approval.

**Execution:**
- These decisions are recorded in the canonical ADRs, issues and memory; there is no competing roadmap.
- Independent vertical chains continue in parallel. No implementation waits for an unrelated commercial, release or legal decision.
- The complete product scope, the Security Floor and the PQC requirements are unchanged.
- Only consequential questions outside these delegated boundaries go back to the owner.

**Consequences:**
- The Builder may accept the Autopilot knowledge interface and the B03 P4 design within the bounds above, each after its named independent reviews. Neither acceptance needs a further owner approval.
- The device licence, production signing, publication, destructive physical operations, third-party assistive-technology activation and paid engagements still need an owner decision.
- Physical test evidence may now be produced, labelled as such and sanitised.

**Rollback:** a later owner decision replaces any item here. Until then, a delegated acceptance that breaks one of these bounds is invalid and is reverted.

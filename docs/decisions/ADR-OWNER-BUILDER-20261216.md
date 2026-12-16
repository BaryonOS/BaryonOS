# ADR-OWNER-BUILDER-20261216 — Owner decisions on settings storage, reduced motion, local delegation, loop tooling, licence design and TPM degradation

**Status:** accepted. These are project-owner decisions of 16 December 2026, given directly to the Builder specialist in response to its list of open Builder questions. The Builder records them here; the owner's wording is summarised, not quoted.

**Context:** Issue #1198 (settings persistence) part D needs a volume domain for the resident settings service. The settings service (SCHEMA 2) defaults reduced motion to off, while the native shell starts with reduced motion on. Issue #1209 tracks integrating accepted capabilities into the product image; its first slice brings the TPM 2.0 CRB path into the product. The existing TPM kernel path is a TEST fixture that ends the VM on any transport fault. The U04 S3 decision is recorded as an amendment in ADR-U04-ASSIST-RIGHTS-20261209.

**Decision:**

1. **Desktop settings get their own volume domain 2.**
   - Domain 1 stays exclusive to init's key state (ADR-051, object 8).
   - The settings service is the only client of domain 2.
   - The format change from two to three domains must provide:
     - safe migration of an existing two-domain volume;
     - isolation between domains;
     - crash-safe A/B persistence;
     - recovery from an unreadable or invalid store without reformatting user data.
   - Format design, decided by the Builder within this decision:
     - Domain 2 is added as table version 4 (v3 plus domain 2). Every sector of a v2 or v3 volume keeps its position and meaning: both table copies, the collections sector and the 64-chunk data area of domains 0 and 1 are unchanged.
     - Domain 2 gets new space behind the existing data area. It has its own small chunk pool, which domains 0 and 1 cannot allocate and which domain 2 cannot leave. One table extension per A/B slot holds domain 2's objects. Domain 2 has no collections. The settings records need none, and the collections sector has no room for a third domain.
     - The extension sectors belong to the copy of their slot: the same generation, the same write attempt and one digest over the whole copy. A torn upgrade therefore leaves the previous copy as the newest valid one.
     - A volume is upgraded only by its first domain-2 commit, which is an ordinary A/B table commit. A volume that never stores settings stays v2 or v3 and readable by older code. Older code refuses a v4 volume because of the unknown version and the digest, and does not misread it.
     - A volume scope too small for the extension makes domain-2 commits fail. Domains 0 and 1 are not affected, and the shell reports that the settings were not saved.
2. **Reduced motion is on by default, with one default everywhere.**
   - The settings service, the shell's built-in fallback and any blank or defaulted store use the same value.
   - The Orbital v2 identity keeps subtle, functional transitions.
   - Full animation stays available as a user preference.
3. **Local delegation through the Qwen supervisor is permitted.**
   - The Builder may edit the local Qwen supervisor's task module for task delegation. It first makes a restore point, prevents conflicting tasks and validates operation.
   - This grants no permission to change the validated model, quantisation, backend or inference settings, and it stays a local tool outside the repository.
4. **No additional loop tooling.**
   - The ECC `loop-status` CLI is not installed through `npx`.
   - The existing `/goal` hook remains the only continuation loop.
5. **Licence architecture (D-13) is designed before it is built.**
   - The Builder works out the technical design with Specialist J. It must satisfy:
     - offline-first activation;
     - digital autonomy and minimal data processing;
     - recoverability;
     - permanent access to the user's own Materiaal.
   - The concrete design goes to the owner for final review before any licence architecture is implemented.
6. **A TPM fault degrades safely.**
   - In the product image a TPM fault or an absent TPM must not shut down the operating system.
   - Equally, it must never bypass a security check: an operation that needs the TPM fails closed for that operation (reported as unavailable), and no fallback grants what the TPM would have protected.
   - TEST profiles keep their fail-stop behaviour.
7. **Routine decisions.** The Builder takes future routine architecture and implementation decisions autonomously, within existing authority, the Security Floor and the product identity. Consequential decisions still go to the owner.

**Consequences:**
- #1198 part D implements items 1 and 2, with a native gate covering migration and recovery.
- #1209 slice 1 implements item 6, with present and absent TPM gates on the product image.
- No separate roadmap or coordination system is created.

**Rollback:** revert the commit that adds this file. Items 1, 2 and 6 are then re-decided by the owner before their implementation lands; no code depends on this record.

**Amendment of 16 December 2026 (owner, direct, in answer to a Builder question): item 6 and the product loader.**
- ADR-B03-REL05-TPM-20261125 (docs/DECISIONS.md) and REL-05 (docs/implementation/B03-REL05-TRIAL-BOOT-TPM.md §7.8, §7.9 and §10.2) halt the loader on an absent or faulty TPM and remove DEGRADED mode. The owner approved them for the TEST/QEMU/swtpm profile only, and their loader TPM path is built only by TEST features today.
- When that path reaches the product loader, item 6 prevails there for an absent or faulty TPM. Such a TPM does not halt the product boot. Every operation that needs the TPM, such as an anchor read or extend, a sealed unwrap or an update anchor check, fails closed for that operation, with no fallback.
- Out of scope: the identity cases of owner decision C665 (an unknown, replaced, reset or unverifiable TPM). This amendment does not decide them for the product. They go back to the owner before the product loader adopts REL-05.
- REL-05's halt and C665 remain the rule for their TEST profiles.
- Owner's choice, verbatim: "Keep running, no bypass".
- Emulated evidence for the kernel half (QEMU with swtpm on the VM-FR shape, not hardware): the product runner (tools/run_window_session_net.py) accepts a TPM outcome only where the attached device explains it. The outcome is ABSENT without a TPM, READY with a TPM 2.0, and UNAVAILABLE with a TPM 1.2, in which case the desktop still runs.

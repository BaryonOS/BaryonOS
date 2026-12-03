# ADR-S09-R8-REVIEW-ACTIVATION-20261202 — S09 R8: independent human security review and opt-in activation

**Status:** accepted. It formalises the project owner's decision of 2 December
2026 (received by the PR guard at about 15:00Z and recorded faithfully in
English in issue 610, comment 7349434468) under ADR-GOVERNANCE-AUTONOMY-20261127
item 6. It adds no new condition beyond that decision. It complements
[ADR-S09-DESTINATION-20261119](../DECISIONS.md#adr-s09-destination-20261119--backup-destination-service-trusted-dialog-and-os-backup-portal)
(trusted dialog and destination service) and the B05 external review package
(PR #698), and leaves ADR-MERGE-HOLD-20261113, the Security Floor (ADR-035) and
D1–D3 unchanged.

**Decision:**

1. **Independent security review (option A).** An independent human security
   review of S09 is mandatory. Where possible, B05 and S09 share one external
   review package (#698) whose scopes and conclusions can be assessed
   separately. B remains responsible for the internal per-PR security review.
   B05 is not delayed when it is audit-ready before S09.
2. **Reviewer orientation and quote request.** Reviewer orientation starts now
   and does not wait for R7. A free, non-binding quote request that includes
   the S09 scope is authorised; independent academic and open-source review
   options are investigated as well. Constraints:
   - no paid engagement or other financial commitment without separate owner
     approval;
   - a quote request that itself costs money goes to the owner first;
   - no private data, confidential evidence or information about the owner's
     private infrastructure is shared;
   - the actual S09 audit runs on a frozen, fully implemented and verified
     version.
3. **Activation (option B).** Activation is opt-in per user through the trusted
   dialog. There is no silent or automatic activation. Consent is
   understandable, explicit, scoped and revocable. Functionality is validated
   in QEMU first; physical-hardware support requires the applicable H evidence.
   The design targets worldwide consumer use, not only the owner's hardware or
   usage.
4. **Production activation preconditions.** Production activation requires all
   of the following:
   - all existing R8 conditions demonstrably met;
   - R4–R7 and O12 fully realised;
   - the write latch and the entropy route demonstrably correct;
   - all mandatory native tests and evidence passed;
   - the independent human security review (item 1) completed;
   - no open critical or high findings, and no other finding that violates an
     existing acceptance criterion;
   - the owner's explicit written GO, recorded as a separate ADR.

   Everything else may be prepared technically. Production activation is never
   performed autonomously by any agent.
5. **Formal acceptance.** S09 is accepted only when the actual user
   functionality is available and verified and all existing acceptance
   conditions are met. A test-only implementation, a merge or an internal AI
   review is not sufficient.
6. **Parallel execution.** S, B, U, K, CI and, where relevant, H work in
   parallel as far as technical dependencies allow. Review preparation runs
   alongside implementation, and external dependencies start early. All
   existing quality, security, privacy and acceptance criteria stay in force.
   Specialists own their work and pull requests; the PR guard coordinates and
   verifies only.

**Routing (from the recorded decision):** S implements R4–R7 and O12 and
writes the S09 review-scope description for #698; B prepares the combined
package with separable B05/S09 scopes, the reviewer orientation and the free
quote-request draft; U builds the trusted-dialog consent flow; K provides the
write-latch and entropy-route kernel evidence; CI provides the native R4–R8
gates in QEMU; H provides physical-hardware evidence later; G records this ADR.

**Reserved to the owner:** any paid engagement or costed quote request
(item 2) and the production activation GO (item 4).

**Rollback:** a later owner decision recorded as an ADR supersedes this one. No
code, workflow, ruleset or activation state depends on this record.

**Evidence limit:** documentation only. No review, quote request, activation or
acceptance has been performed or verified by this record.

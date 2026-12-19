# ADR-SECURITY-REVIEW-PHASES-20261219 — Technical review and independent human audit

**Status:** Accepted by the project owner on 19 December 2026. This records
the owner's instruction on review sequencing for B05 and S09. It grants no
release or production activation authority.

**Decision:**

1. Technical work may proceed during audit preparation. The integrator and
   the remediation workstream may obtain an independent AI assessment of a
   concrete change and its test evidence. The reviewer starts with a clean
   context and must have no authorship role in the change. Label the result
   **technical AI review**. Keep the scope, exact revision, checks and their
   evidence level, findings, fixes, retests and residual risks in the existing
   review record. Reassess affected conclusions when the source changes.
2. Track the independent human audit separately for each scope in the
   [combined package](../security-review/B05-EXTERNAL-REVIEW-PACKAGE.md).
   It remains mandatory before public release. B05 still requires external
   experts, resolution of blocking findings and the applicable invariant
   checks. An AI conclusion cannot close either human review or award points.
3. [S09 R8](ADR-S09-R8-REVIEW-ACTIVATION-20261202.md) retains its earlier
   gate. Independent human review of the frozen implementation must finish
   **before production activation**. All other R8 conditions, including a
   separate written owner decision, remain mandatory even for a private
   activation. TEST evidence alone cannot establish user functionality.
4. Apply the [physical verification decision](ADR-OWNER-DELEGATION-20261217.md)
   §7. Check the impact and recovery path before each bounded, reversible
   test. Skip any step whose safety or privacy is uncertain. Keep raw records
   private outside the repository. Share only necessary, de-identified
   results after review. Distinguish host measurements, VM runs and physical
   native evidence. The applicable hardware protocols still govern acceptance.

**Consequences:** The Security Floor, scoring rubric, production signing
boundary and release gates are unchanged. This decision authorises no paid
engagement, publication or disclosure of private evidence.

**Rollback:** Suspend the technical review route if independence or evidence
integrity cannot be established. Reopen affected conclusions and repeat the
review against pinned sources. Retain the human review and activation gates.

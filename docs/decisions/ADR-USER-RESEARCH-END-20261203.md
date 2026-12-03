# ADR-USER-RESEARCH-END-20261203 — Human user research once, near the end of the roadmap

**Status:** accepted (category A, decided by the project owner). This ADR
records the project owner's decision of 3 December 2026, 16:20Z, relayed by the
PR guard in
[#667 issuecomment-7384678414](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7384678414).
The guard's inventory of affected texts is in the same comment. G records the
decision under ADR-GOVERNANCE-AUTONOMY-20261127, item 6. This ADR amends the
timing in ADR-U-OWNER-20261127 for the U06 study; the content of that ADR
(consent, privacy procedure, Dutch SUS, KVM reference profile, the owner
arranging participants) is unchanged.

**Problem:** several open criteria (U03, U04, U05) depend partly on human user
evidence that only the U06 study can supply. That study needs a frozen,
coherent product. As a result, interim criteria stay open on a precondition
that cannot be met until near the end of the roadmap. The evidence-level rule
in `docs/PROGRESS.md` also leaves open which criteria require a user study.

**Decision:**

1. **One final human evaluation.** Human user research is planned once, near
   the end of the roadmap. It is not requested per program, function or
   individual criterion.
2. **Precondition.** Human evaluation starts only when a complete, working test
   OS is available as one coherent product. U operationalises this as the final
   image that FR-R01 exercises; a different owner milestone replaces only that
   definition. Pilot, route validation and recruitment work for U06 is deferred
   until then.
3. **Interim criteria.** Interim criteria are assessed on their applicable code,
   native and hosted tests, and other technical evidence. "Understandable" in an
   interim criterion is assessed on native evidence and the documented copy
   rules, not on a user study.
4. **Criterion amendment (rubric version 2).** Points and weights are unchanged.
   The PR guard writes these acceptance texts (U's wording) into the `tracks`
   section of `docs/progress.json`; this ADR is their source.
   - **U03:** "Users open, edit, rename, and organize real native documents;
     permissions, history, and location remain understandable and correct.
     'Understandable' is met by native (N) and verification (V) evidence:
     specific denial copy, a visible permission and read-only state, correct
     history and location, and refusals that leave stored data unchanged. Human
     understanding is measured once in the final evaluation (U06)."
   - **U04:** "Keyboard-only use, screen reader support, scaling/zoom, contrast,
     and reduced motion work in the native chain, each shown by native evidence.
     User task tests with assistive technology are recorded in the final
     evaluation (U06)." Native keyboard-only, screen-reader chain, scaling/zoom,
     contrast and reduced-motion evidence stay fully required.
   - **U05:** "Native system settings, local search, account/session
     management, and understandable error/recovery paths work consistently.
     'Understandable' is met by native and verification evidence; human
     acceptance of the error and recovery copy is part of the final evaluation
     (U06)."
   - **U06:** "Precondition: a complete working test OS exists as one coherent
     product (the final image that FR-R01 exercises). Representative users then
     complete agreed core tasks, including the assistive-technology tasks (from
     U04), the understanding of permissions, history and location (from U03)
     and the error and recovery copy (from U05); friction, errors, and visual
     inconsistencies are measured and resolved within product budgets." U06 is
     the final human evaluation.
   - **`docs/FULL-TEST-RELEASE.md`:** FR-U05 keeps evidence levels N, V, A and
     H (A is a human audit, not a user study); its real user tasks move to the
     final evaluation (U06/FR-R01).
   - **`docs/PROGRESS.md`:** the evidence-level rule stays as written. A user
     study is required only where a criterion still requires one after this
     amendment, which leaves only U06.
5. **Not affected.** B05 (external expert security review) is an independent
   security audit, not user research, and stays fully required. H03 and R02
   ("usability … budgets") are measured technical budgets on physical hardware,
   not user studies. No technical, native, hosted, hardware or Security Floor
   (ADR-035) requirement changes, and D1 to D3 are unchanged.
6. **Roles.**
   - U owns the user-facing meaning and drafted the amended texts (sent to G
     at about 16:25Z, 3 December 2026); G applied U's remaining-acceptance
     texts to U's `delivery_review` rows at U's request.
   - B reviews that no security requirement is lowered.
   - The `tracks` acceptance texts and `rubric_version` in `docs/progress.json`
     are guard-only keys (`tools/progress.py`, `GUARD_ONLY_KEYS`); the PR guard
     makes those edits. The `delivery_review` remaining texts are changed by
     their criterion owner (U).
   - The PR guard grants points under the amended texts only after the
     amendment lands, and never retroactively without fresh evidence.

**Consequences:** U03, U04 and U05 can be accepted on technical evidence once
their remaining technical items are met. Usability findings that would have
come from interim studies arrive later, in one study of the whole product; the
risk is a larger rework batch after U06. U06 stays open until that study runs.

**Rollback:** a newer owner decision that restores per-criterion user studies.
Reverting this file alone does not withdraw the owner decision.

**Amendment, 3 December 2026 — human research is the last product step.** The
project owner's directive of about 17:22Z, relayed by the PR guard session at
17:24Z, makes item 2 explicit: human user research is always the last product
step. It follows the technical proofs, the independent security review, the
physical proofs and integration. Participants then use one complete release
candidate for coherent tasks, from installation and migration through
professional work, sharing and recovery. There are no research rounds per
program. 100% is reached only after this last proof passes. This amendment
records the decision only; it changes no points, weights or criterion text.

# ADR-OWNER-DECISIONS-7-10-20261210 — Local AI and NAS rows stay open, #825 stays with R, TPM 2.0 as the U20 production backend

**Status:** accepted (category A, decided by the project owner). This ADR
records items 7–10 of the binding project-owner decisions of 10 December 2026
(about 10:1xZ, `date -u`), relayed by the PR guard in
[issue 503, comment 7582382848](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7582382848).
Item 6 of the same comment amends ADR-RELEASE-SCOPE-20261203. G records them
under ADR-GOVERNANCE-AUTONOMY-20261127, item 6. It changes no score,
criterion, weight or acceptance requirement.

**Decision:**

7. **Local AI:** FR-L01/L02/L03 stay open in the coverage list, with concrete
   recovery plans. No artificial acceptance. L, B, N and K continue
   development autonomously.
8. **NAS:** FR-P03, FR-P05 and FR-P06 stay open, with concrete recovery plans
   and assigned dependencies. No permanent scope restriction.
9. **#825:** R stays responsible. Verify the landing and content of #970,
   resolve the merge conflict and complete the remaining verification. No
   duplicate capture-sync PR.
10. **TPM 2.0 (U20):** confirmed as the intended production backend. B
    incorporates this in the O2 ADR, including the already approved recovery
    mechanism and automatic re-sealing on authorized updates. No unsafe
    software fallback when the TPM is missing or does not work reliably. Safe
    recovery options and all existing hardware security conditions are kept.
    This decision does not permit tests on the owner's physical TPM.

**Consequences:** item 10 is detailed in B's O2 ADR; this record only points
to it.

**Rollback:** only by a new decision of the project owner.

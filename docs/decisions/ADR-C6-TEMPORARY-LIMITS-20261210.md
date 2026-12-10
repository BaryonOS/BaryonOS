# ADR-C6-TEMPORARY-LIMITS-20261210 — Temporary C6 limits, the FR-A04 Hayro fork and the CI resume rules of #1040

**Status:** accepted (category A, decided by the project owner). This ADR
records five binding project-owner decisions of 10 December 2026 (about
10:0xZ, `date -u`), relayed by the PR guard in
[issue 503, comment 7582231650](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7582231650).
G records them under ADR-GOVERNANCE-AUTONOMY-20261127, item 6. It changes no
score, criterion, weight or acceptance requirement.

**Decision:**

1. **Compositor (C6).** The limit of two windows (one app beside the shell)
   is accepted for C6 only. After Friday, U and K give priority to a scalable
   compositor that supports several applications and windows at the same
   time. This is not a permanent product limit.
2. **Crash notice (C6).** An app crash that looks like a clean close is
   accepted only as a temporary C6 limit. Document data, fault isolation and
   diagnostic crash recording are kept. After C6, a clear, accessible crash
   notice with a suitable recovery option is added.
3. **Screenshot app.** A09 moves to after Friday; FR-A09 stays open. U
   completes the capture contract correctly.
4. **PDF viewer (FR-A04).** A minimal temporary Hayro fork plus an upstream
   `no_std` pull request is approved. First the required J audit and B review.
   The exact upstream version and fork commit are pinned. The fork is limited
   to strictly necessary changes. Rendering uses memory-efficient bands.
   Corrupt PDFs are rejected in a controlled way, without uncontrolled process
   termination. Parser isolation and resource limits are kept. Upstream
   security updates are tracked, and the fork is removed once a suitable
   upstream version exists.
5. **CI #1040 (already decided).** Q1 yes: add a periodic resume check. Q2 no:
   automatically resume only runs that the project's automation demonstrably
   deferred; manual cancellations are respected. Q3 yes: keep the stricter
   fail-closed resume.

All temporary C6 limits stay visible in the functional coverage list. Final
product requirements and acceptance criteria are not lowered.

**Consequences:** the functional coverage list is the candidate gap
registration that R keeps up to date (R, [issue 503, comment
7552679020](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7552679020)).
R registers items 1–3 there as temporary or open, not as accepted
exclusions. Item 4
refines ADR-OWNER-DECISIONS-20261210, item 3; Hayro stays the first candidate
and the no-self-built-engine rule is unchanged.

**Rollback:** only by a new decision of the project owner.

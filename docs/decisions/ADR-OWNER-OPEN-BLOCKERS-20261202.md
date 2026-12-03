# ADR-OWNER-OPEN-BLOCKERS-20261202 — Standing project-owner decisions on the open blockers of 2 December 2026

**Status:** accepted. This ADR records the project owner's decisions of
2 December 2026, 17:01Z, relayed by the PR guard in
[#667 issuecomment-7352792950](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7352792950).
The comment asks G to record them in the canonical decision register; G does so
under ADR-GOVERNANCE-AUTONOMY-20261127, item 6. The comment is the source; this
file keeps only the standing rules. One-off task assignments in the comment
(which pull requests had to drop the Copilot assignee, which file had to be
sanitised) are not repeated here. Nothing here relaxes the Security Floor
(ADR-035), D1 to D3 or the existing gates.

**Decision:**

1. **FR-R02 workload cycles (#749).** Each workload cycle uses the local
   host-loopback oracle. At most one external request per run, and only inside
   the already authorised, isolated GitHub-hosted CI environment under its
   existing network conditions. No external test connections from the owner's
   private infrastructure. R, with N, S, U and K, decides cycle length, module
   order, integrity checks, the fault-injection schedule, workloads and
   measurement methods, and freezes them before execution. Existing performance
   budgets and acceptance criteria are not lowered.
2. **Copilot Agent Merge.** Agent Merge stays off; a new run needs the owner's
   explicit approval. Copilot is never assigned to a pull request, because the
   assignment starts Agent Merge. Regular Copilot code review, CodeRabbit, CI,
   branch protection and the merge queue are unchanged. The PR guard reports any
   new Agent Merge run to the owner.
3. **Sanitisation.** Specialists classify and correct autonomously within the
   existing sanitisation mandate; B reviews the protected changes. Per-file
   owner approval is no longer required. The owner is asked only about
   materially new privacy questions, irreversible actions or work outside the
   mandate.
4. **B's standing items (#564 item 10).**
   - No history rewrite and no force-push.
   - The authenticated CodeRabbit CLI suffices; no additional MCP integration.
   - B05: the free, non-binding quote request, including the S09 scope, is
     approved. No financial commitment without the owner's consent.
   - Routine deletion of a demonstrably redundant branch is allowed when all
     work is preserved, no open pull request or worktree depends on it, and no
     evidence, provenance or reproduction reference is lost. No large-scale
     historical sanitisation through branch deletion.
   - Tier 0 commit attribution uses only the owner's verified GitHub noreply
     address, never a personal e-mail address.
   - Tier 2 sanitisation runs in coherent batches with the existing B review and
     an independent chain check. Only a concrete deviation that needs a not yet
     approved permission goes to the owner.
5. **B review order.** B gets priority in context rotation once its handoff is
   complete and it is safely CLEAR_READY and idle. B orders open reviews by
   (a) how many specialists they unblock, (b) the GOLF critical path,
   (c) security risk and (d) remaining review complexity, and uses targeted
   delta reviews where earlier reviews remain valid. Which preparatory checks
   can safely run in parallel is to be investigated; checks that have been shown
   to be safe may run in parallel. They never replace B's mandatory independent
   security review.
6. **GitHub Actions outage.** During an outage, no queue actions and no
   unnecessary CI reruns. Local implementation, reviews, tests, sanitisation and
   other independent work continue.
7. **Execution.** The existing tooling (RTK, Graphify MCP, Token Guard,
   Ponytail, ECC, OS-Dev) is used where applicable. The 400k operational context
   budget and the handoff procedure stay. Specialists remain responsible for
   their own pull requests; the PR guard coordinates, signals, verifies and
   writes all follow-up prompts.

**Rollback:** a newer owner decision that replaces an item. Reverting this file
alone does not withdraw the owner decisions.

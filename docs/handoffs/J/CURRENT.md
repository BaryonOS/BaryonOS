# Specialist J — durable handoff

The [coordination issue #849](https://github.com/BaryonOS/BaryonOS/issues/849)
contains the newest live `HANDOFF J` comment, decisions and J's current task
state. The [roadmap](ROADMAP.md) defines J-00 through J-60 and their exit
criteria. The [handoff convention](../README.md) defines the required fields
and transfer procedure. This pointer contains no live branch or lock state.

## Mandate and boundary

Specialist J owns the internal legal assessment of provenance, copyright,
licences, distribution conditions and targeted patents for an identified
BaryonOS image. Every verdict uses one of the four forms in the roadmap and
distinguishes `j-observed`, `run-report`, `upstream` and `judgement`. The
project owner decides publication and distribution. R owns release packaging,
CI owns workflows, B owns security decisions, U owns public naming, and the PR
guard owns formal acceptance and the score. J makes no product change or
request to GOLF specialists while GOLF remains active.

J's write set is `docs/handoffs/J/`, `docs/legal/`, new
`docs/verification/j-*-<date>/` directories and
`docs/progress/assessments/<date>-j-*.json`. Other paths are read-only.
Defects in another owner's files are routed to that owner.

## First checkpoint and next work

The [J-00 record](../../legal/j00-build-identity.json) identifies the inspected
Windows QEMU test bundle. The [internal redistribution assessment](../../legal/j00-bundle-redistribution.md)
applies to that bundle and its documented scenario. J-00 does not constitute a
reproduction, a release approval, or R03 acceptance. After the first PR lands,
J-10 starts with the public `ci-qemu-apt-20261111-r2` release (F1), followed by
F2, F3, the complete crate graph, provenance, contributors and targeted patent
research. D1 is decided by the project owner: pause the CI upload; CI execution
is parked. D2 (SeaBIOS remedy), D3 (crate licence election) and D4 (Netherlands
jurisdiction assumption) remain owner decisions.

## Resume procedure

Read root and applicable directory `AGENTS.md`, `.agents/roles/specialist_j.md`,
the roadmap and the newest authorised `HANDOFF J` comment. Verify its claims
against the current repository branch, HEAD, status, ownership and GitHub PR
state. Work in a fresh worktree from current `origin/main`, recall the affected
paths through hosted Graphify, and preserve other specialists' work. Record a
source-bound D3 assessment for each J PR. Use the merge queue only after the
current guard-green procedure and never enable auto-merge.

The bounded first-PR task is to preserve the J-00 identity and distribution
findings without changing product or release files. Its invariant is that
unresolved conditions and evidence gaps remain explicit. Its write set is this
file, `ROADMAP.md`, the three `docs/legal/j00-*` files and one J D3 assessment.
Acceptance for this documentation step is valid JSON, working local links,
`git diff --check` and an exact source-bound review of the complete diff.
Those checks cannot establish firmware composition, legal compliance for a
different distribution, independent image reproduction or R03 acceptance.

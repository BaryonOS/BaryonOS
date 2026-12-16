# ADR-LICENSING-TRANSITION-20261216 — Close the MPL-2.0 register; Baryon OS is proprietary

**Status:** proposed. Takes effect only when the project owner approves and
merges the pull request that introduces it. It records the project owner's
decisions of 16 December 2026, given to Specialist J in its session: Baryon OS
becomes a paid proprietary product with free evaluation releases, and the
owner chose interim option A (close the register now, repository stays public)
from the J-70 transition assessment in
[#1194](https://github.com/BaryonOS/BaryonOS/pull/1194),
with option C (private development repository) prepared in parallel.

**Context:** Since 9 November 2026 every published version of a file in
`MPL-2.0-FILES.txt` has been licensed under MPL-2.0, and the register grew with
new files. MPL-2.0 grants cannot be revoked for versions already published
(MPL-2.0 §§2.1, 5.1, 10.2), so the only available step is to stop new grants.

**Decision:**

1. `LICENSING.md` defines a transition commit and a cut-off commit. From the
   transition commit onward, project-owned changes and files are not licensed
   under MPL-2.0 or any other open-source licence.
2. Versions published up to the cut-off commit stay under MPL-2.0 unchanged.
   `MPL-2.0-FILES.txt` becomes a closed historical record; its lines are not
   edited or pruned, and later lines grant nothing.
3. The MPL-2.0 text moves to `docs/legal/MPL-2.0.txt`; the root `LICENSE`
   becomes a proprietary notice.
4. Existing `SPDX-License-Identifier: MPL-2.0` headers are not changed in this
   step. A version that carries one stays under MPL-2.0. Path owners remove the
   headers with their next functional change, on J's request. New files carry
   no open-licence notice.
5. `plugins/token-guard/` keeps its own MPL-2.0 licence pending a separate
   owner decision.
6. Third-party components keep their own terms. Development, CI and the merge
   queue continue unchanged.

**Consequences:** Builder, CI and pipeline workers stop adding register lines
and MPL headers. CI may add a host-quality check for that rule. No progress
criterion or acceptance evidence changes. Source stays publicly visible until
option C or B is approved.

**Rollback:** Revert the transition commit. Grants made while it was in force
cannot be withdrawn, but no grant is made by this ADR.

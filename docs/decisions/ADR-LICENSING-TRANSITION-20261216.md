# ADR-LICENSING-TRANSITION-20261216 — Baryon OS becomes proprietary and source-available

**Status:** accepted. The project owner approved #1200 on 16 December 2026
("Approve #1200", given to Specialist J in its session). It takes effect with
the merge of that pull request, which is the transition commit. It records the project owner's
decisions of 16 December 2026, given to Specialist J in its session: Baryon OS
becomes a paid proprietary product with free designated test releases. The
public repository, free GitHub-hosted runners and the existing CI, merge queue
and integrations are kept, and the source stays publicly readable. The owner
chose the simplest transition (option A of the J-70 transition assessment in
[#1194](https://github.com/BaryonOS/BaryonOS/pull/1194)): one transition commit
in the existing repository, without a second repository, branch or product
line. A private development repository (option C) is not pursued.

**Context:** Since 9 November 2026 every published version of a file in
`MPL-2.0-FILES.txt` has been licensed under MPL-2.0, and the register grew with
new files. MPL-2.0 grants cannot be revoked for versions already published
(MPL-2.0 §§2.1, 5.1, 10.2), so the only available step is to stop new grants.

**Decision:**

1. The transition commit is the commit that first adds this ADR to the
   default branch; the cut-off commit is its first parent. From the transition
   commit onward, project-owned files and changes are source-available under
   `LICENSE` and `LICENSING.md`, not under MPL-2.0 or any other open-source
   licence.
2. Versions published up to the cut-off commit stay under MPL-2.0 unchanged.
   `MPL-2.0-FILES.txt` becomes a closed historical record; its lines are not
   edited or pruned, and later lines grant nothing.
3. The MPL-2.0 text moves to `docs/legal/MPL-2.0.txt`; the root `LICENSE`
   becomes a source-available notice.
4. The transition commit removes the `SPDX-License-Identifier: MPL-2.0` line
   from the project-owned files that carried one, including the Token Guard
   developer tool, whose licence file and manifests follow the root licence.
   Versions published up to the cut-off commit keep their MPL-2.0 grant. New
   files carry no open-licence notice.
5. Third-party components keep their own terms. Development, CI and the merge
   queue continue unchanged; no history is rewritten.

**Consequences:** Builder, CI and pipeline workers add no register lines and
no MPL headers. CI may add a host-quality check for that rule. No progress
criterion or acceptance evidence changes. The header removal touches kernel,
crate and tool files, so the transition commit runs their native gates once.
The CodeQL CLI terms permit free automated analysis only for codebases under an
OSI-approved licence; their application to this repository after the transition
is an open owner decision (D-15).

**Rollback:** Revert the transition commit. Grants made while it was in force
cannot be withdrawn, but no grant is made by this ADR.

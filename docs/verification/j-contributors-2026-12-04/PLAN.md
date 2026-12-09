# J-10 contributor-history audit

- Goal: bound the contributor-rights investigation for all 302 candidate project source files in the 32 reachable project packages at the selected source commit.
- Invariant: Git identities and blame lines are evidence of repository history, not proof of authorship, assignment or licence authority; no personal identifiers enter the public record.
- Write set: `docs/legal/j10-contributor-history.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j10-contributors.json`.
- Acceptance commands: `python3 -B docs/verification/j-contributors-2026-12-04/audit_history.py SOURCE_CHECKOUT --check`; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: the audit covers Git history for 302 candidate paths and selected current lines. It cannot resolve legal contributor rights, AI-assisted material origin, other repository files or final image inclusion.

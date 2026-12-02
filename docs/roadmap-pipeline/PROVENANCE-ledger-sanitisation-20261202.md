# Provenance: ledger.json sanitisation (2 December 2026)

`docs/roadmap-pipeline/ledger.json` as introduced by this change is a **sanitised copy, not the original**. The original is the version on the parent commit, which remains in git history.

- Changed bytes: the absolute worktree prefix of four `dispatch` values (lines 102, 114, 127 and 140) was replaced by the placeholder `<checkout>/`. The `build/roadmap-pipeline/manual/...` tail and the dispatch identifiers are byte-identical to the original.
- No other byte changed; the file remains valid JSON.
- Classification (CI, confirmed by B): not hash-bound (its digest appears in no tracked file), not signed, cited by no accepted gate.
- Authority: owner decision of 2 December 2026 on sanitisation (issue 667, comment 7342729293); B reviewed and approved the change beforehand.
- The removed values are intentionally not repeated here or in the pull request.

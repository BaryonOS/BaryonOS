# Provenance: ledger.json sanitisation (2 December 2026)

`docs/roadmap-pipeline/ledger.json` as introduced by this change is a **sanitised copy, not the original**. The original is the version on the parent commit, which remains in git history.

- Changed bytes: the absolute worktree prefix of four `dispatch` values, identified by their dispatch identifiers (`A02-T1-0e0c6833e079437f9eb76f127330624a`, `A02-T1-595b9877c0c74045a47c55dc3c6adbf2`, `A02-T1-ae1274012f8b47869c579cd80bbc457c`, `A02-T1-b3db287a0560474a964320e56ef99921`) was replaced by the placeholder `<checkout>/`. The `build/roadmap-pipeline/manual/...` tail and the dispatch identifiers are byte-identical to the original.
- No other byte changed; the file remains valid JSON.
- Classification (CI, confirmed by B): not hash-bound (its digest appears in no tracked file), not signed, cited by no accepted gate.
- Authority: owner decision of 2 December 2026 on sanitisation (issue 667, comment 7342729293); B reviewed and approved the change beforehand.
- The removed values are intentionally not repeated here or in the pull request.

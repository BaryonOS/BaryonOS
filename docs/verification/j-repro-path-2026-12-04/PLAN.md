# J-20 source-location reproducibility diagnosis

- Goal: determine whether the same pinned `desktop-init` source and compiler produce identical ELF bytes when the source checkout location changes.
- Invariant: both source checkouts remain at `7c42143e63d06b5487a0a48542f97f59f6082bb0` with no tracked edits; published, local A and local B hashes remain distinct observations.
- Write set: `docs/legal/j20-rebuild-path-diagnosis.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-repro-path.json`.
- Acceptance commands: `python3 -B docs/verification/j-repro-path-2026-12-04/compare_location.py PUBLISHED_ELF LOCAL_A_ELF LOCAL_B_ELF`; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: a location-dependent `desktop-init` result does not by itself prove the cause of all six differing user ELF load segments or reproduce the published kernel/ZIP.

# PROVENANCE — sanitised copy of `services/nas/native-probe/verification`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293), with B's protected-path
review (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346444861, routes https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347241726, output gate https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347313572). The original bytes remain in the repository
history at `c5eb6529b352de27a7aa56068e9a9d4496d5088c`.

## Tool

- R′ is R (blob `1ea61142`, the tool of #699 and #711) plus rule 4 and one docstring line: "rule 4 only". This directory holds the committed copy of the tool, `sanitise_paths.py` (R′, blob `6cf51721`). It was run once here, at the root of this group, so the run also covers `main94/`, `oracle/` and `replay/`.
- `provenance.json` records the tool under the key `tool` (path, blob ID, base tool blob, difference). That key was added after the run by a recorded, value-free step that changed nothing else in the record.

## What changed

- 16 files changed and 12 binder entries were re-hashed; `provenance.json` lists every file and binder entry with the original and sanitised SHA-256.
- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user name inside a local directory segment became `<user>`.
- Rule 4, local account name as a branch-name prefix → `<user>`: `oracle/README.md` (1) and `replay/README.md` (2). These branch names no longer resolve literally; the original text verifies at the base commit.
- Kept byte-identical: GitHub URLs (public evidence links, owner decision E) and CI-runner paths (not personal).
- Dependent SHA-256 values were replaced by their final hash, repeated until stable, with a self-check before any write. `evidence.sha256` and `main94/evidence.sha256` bind the logs and build reports here; `replay/README.md` cites the SHA-256 of `replay/leaf-gates.log` inline. `oracle/evidence.sha256` does not bind any changed file and is unchanged.

## References outside the group

None is changed here; each keeps citing the original, which verifies at the base commit through `original_sha256` in `provenance.json`:
- Five issue274 inventories (`coverage.json` and `collector.json` under `docs/verification/issue274-*-20261118/`) record the blob ID or SHA-256 of the rule-4 files named above at their own commits.

## Not regenerated

This group is bound to its historical source fingerprint. A new run on current `main` would prove a different tree, so the group is sanitised in place. No criterion in `docs/progress.json` cites it.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I -B sanitise_paths.py <base-commit>`, run once on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the repository. The tool refuses to run when `provenance.json` exists, so a rerun cannot replace this record.

# PROVENANCE — sanitised copy of `docs/verification/nas-replay-110`

**Sanitised copy, not the original.** On 3 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293), with B's protected-path
review (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346444861, routes https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347241726, output gate https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347313572) and the group plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7349646216) and B's GO for group 2/2 (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7375751087). The original bytes remain in the repository
history at `39d7056e2565104921db3da4971fc6f7fc0e8c4a`.

## Tool

- The tool is R′, committed at `services/nas/native-probe/verification/sanitise_paths.py` (blob `6cf51721`). R′ is R (blob `1ea61142`, the tool of #699) plus rule 4 and one docstring line: "rule 4 only". #711 committed a parameterised variant of R (blob `ad70edab`) with the same rules; it was not used here.
- For this run, a temporary copy of the committed file in a clean checkout of the base (`git hash-object` equal to `6cf51721`) was run once at this group root; it was deleted before staging and is not part of this group.
- Base: this group is byte-identical at `c5eb6529b352de27a7aa56068e9a9d4496d5088c` and at the base `39d7056e2565104921db3da4971fc6f7fc0e8c4a`. The run was repeated on the base, as B's GO requires, and every sanitised file equals the dry run (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7352327278) byte for byte.
- `provenance.json` records the tool under the key `tool` (path, blob ID, base tool blob, difference). That key was added after the run by a recorded, value-free step that changed nothing else in the record.

## What changed

- 4 files changed: 3 with local account paths (`nas-system-gate.json`, `normal-result.json`, `recover-result.json`) and the `SHA256SUMS` binder. 3 binder entries were re-hashed. `provenance.json` lists every file and binder entry with the original and sanitised SHA-256.
- Local account paths: the Linux home directory of the account became `<home>`.
- Rule 4 (local account name as a branch-name prefix) fired 0 times in this group, so every `reason` in `provenance.json` is `paths` or `re-hashed binder`.
- Kept byte-identical: the one GitHub URL in `README.md` (public evidence link, owner decision E). `README.md` is therefore unchanged. No CI-runner path occurs in this group.
- Dependent SHA-256 values were replaced by their final hash, repeated until stable, with a self-check before any write. `SHA256SUMS` uses paths relative to this directory, so check it from here: `sha256sum -c SHA256SUMS`.

## References outside the group

None is changed here; each keeps citing the original:
- `docs/audits/subagents/15-network-distributed.md` (dated audit text) cites the original SHA-256 of `nas-system-gate.json`. It verifies at the base commit through `original_sha256` in `provenance.json`, or with `git show 39d7056e2565104921db3da4971fc6f7fc0e8c4a:docs/verification/nas-replay-110/nas-system-gate.json | sha256sum`.
- Five issue274 inventories (`docs/verification/issue274-archive-entrypoints-20261118/coverage.json`, `docs/verification/issue274-combined-language-20261118/collector.json`, `docs/verification/issue274-combined-language-20261118/coverage.json`, `docs/verification/issue274-hardened-integrity-20261118/output/coverage.json` and `docs/verification/issue274-language-coverage-20261118/coverage.json`) cite the blob ID of `README.md`, which this run left unchanged. Their check is `git rev-parse 39d7056e2565104921db3da4971fc6f7fc0e8c4a:docs/verification/nas-replay-110/README.md`, which equals the cited blob ID at the base commit and on this branch.
- No other file outside this group cites an original SHA-256 or blob ID of a changed file here.

## Not regenerated

This group is bound to its historical source fingerprint. A new run on current `main` would prove a different tree, so the group is sanitised in place. No criterion in `docs/progress.json` cites it.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I -B sanitise_paths.py <base-commit>`, run once on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the repository. The tool refuses to run when `provenance.json` exists, so a rerun cannot replace this record.

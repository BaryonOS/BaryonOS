# PROVENANCE — sanitised copy of `userspace/verification`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and B's protected-path review on the pull request
that introduced this file. The original bytes remain in the repository history at `07443c79371eb2d5b028a43840e84167c8e88114`.

## Classification

- Not hash-bound: no file in the group records the SHA-256 of another file here.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain.
- References outside the group (search of `main` for the full original SHA-256 and git blob id of every
  changed file). None is changed here; each keeps citing the original, which stays verifiable at the
  commit above through the table below:
  - `docs/verification/parallel-b10/local-trees.json` and `parallel-b10/main-tree.json` are commit-bound inventories (tree inventories of 28 October 2026): they record the git blob ids of the three changed JSON files at their own commits, so they describe those trees, not the current files. Verification route: `git rev-parse 07443c79371eb2d5b028a43840e84167c8e88114:userspace/verification/<file>` equals the blob id recorded there.
- Identical-byte copies elsewhere (the 104-byte QEMU `stderr.txt` hashed in several shared summaries) are unchanged here and are independent copies, not binders.
- Regeneration was not used: every run is bound to its October 2026 source fingerprint (`source_sha256`), so a rerun on a later tree would be new evidence, not a replacement, and no criterion depends on a rerun verdict.

## What changed

- Local account paths: the Linux home directory and the Windows profile directory of the account
  became `<home>`; the GitHub user name inside a local directory name became `<user>`.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a
  changed file was replaced by its final hash, repeated until stable; a self-check before any write
  fails the run unless every binder entry holds the final hash and no earlier hash remains. No other
  byte changed.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once
on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere
in the repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`: the tool reviewed on #699
(`docs/verification/gui-idle-20261102/sanitise_paths.py` on that pull request). It works on its own
directory, so a byte-identical copy was placed in each group root for its single run; afterwards only one copy was kept, at `docs/verification/full-release-ipc-drop-system/sanitise_paths.py` (added by pull request #714).
It refuses to run when `provenance.json` exists. `provenance.json` is the machine-readable form of this record.

## Files (3)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `host-evidence.json` | paths | `2be5e3980f21525528ab0215d021e5186fa65bb78814d904c830bd5fe3700392` | `3fd8368618b9622d9618d50e291aff091aecc74869e37d6ab0d76e18c2d4cd98` |
| `ipc-host-evidence.json` | paths | `83238f42f0af7d0a90220baeadfae562396a8c9d046f4848269382c38e06df9a` | `df0ab10ec75e0dd0a7af818aef35b5a42b1dcaf77a2ca9bec36e3e2bd46de843` |
| `large-host-evidence.json` | paths | `ba13ffd0cf025c7300f76688da12383adaf179e94c5d81f1648f9855feb134c0` | `61ed9c5c43892a152e72530dac94c9ff7dca991d366e5ea5174cec6c0c078a8e` |

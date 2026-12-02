# PROVENANCE — sanitised copy of `full-release-ipc-drop-system`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and B's protected-path review on the pull request
that introduced this file. The original bytes remain in the repository history at `07443c79371eb2d5b028a43840e84167c8e88114`.

## Classification

- Hash-bound inside the group: `SHA256SUMS` records the SHA-256 of files here.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain.
- References outside the group (search of `main` for the full original SHA-256 and git blob id of every
  changed file). None is changed here; each keeps citing the original, which stays verifiable at the
  commit above through the table below:
  - none.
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
in the repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`: the tool reviewed on #699 and kept on `main` at `docs/verification/gui-idle-20261102/sanitise_paths.py` (landing commit `9439971750f082bde212e44d686974b0db8d2f36`). It works on its own directory, so a byte-identical copy was placed in each group root for its single run and removed afterwards; no copy is kept in this group.
It refuses to run when `provenance.json` exists. `provenance.json` is the machine-readable form of this record.

## Files (5)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `fa2b36da5d6e97f525ebc8f45ab8c42afb33edb5ce4d174ce4898378aceb91d2` | `3730e76e9caf7220609bc0e17afd93183bea0f53d77c2f83e68e2ceeb721bc97` |
| `1-recover/result.json` | paths | `9ef70283b8d281c8f79a27676e92c462855b47477cbe30c8dd407d45650925d2` | `7306a35d264f456044164ededf36916f81646953f2da05a9b6c5b060f1a5a7c3` |
| `SHA256SUMS` | re-hashed binder | `d282b602c221f85b3f963dae9ff41e0128b52926c900f92767369bcaff91682c` | `f625b2cec1735c383e6e9ba451d42cc4e047a46c5af19a9f6fb2bc96550a293a` |
| `host/1.stderr.txt` | paths | `0cae2bf268104d1edaa1a4312cb85422e093e99ac0472a0f0273d49a3e0c2728` | `e03a5152ff7412e88ee8a78f86ef694efb64b6f8c90ea16f16f45ea1224b45da` |
| `system-gate.json` | paths | `46a1f2937cabdf3beca61709bfc192754e9bad1cdd6254362d5d4d7ff1dd2924` | `c3280557f0581eed09da7903acbf7209e5a3c6c471cddf9f3548099ee6b387bf` |

## Binder entries re-hashed (4)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `0-normal/result.json` | file | 1 | `fa2b36da5d6e97f525ebc8f45ab8c42afb33edb5ce4d174ce4898378aceb91d2` | `3730e76e9caf7220609bc0e17afd93183bea0f53d77c2f83e68e2ceeb721bc97` |
| `SHA256SUMS` | `1-recover/result.json` | file | 1 | `9ef70283b8d281c8f79a27676e92c462855b47477cbe30c8dd407d45650925d2` | `7306a35d264f456044164ededf36916f81646953f2da05a9b6c5b060f1a5a7c3` |
| `SHA256SUMS` | `host/1.stderr.txt` | file | 1 | `0cae2bf268104d1edaa1a4312cb85422e093e99ac0472a0f0273d49a3e0c2728` | `e03a5152ff7412e88ee8a78f86ef694efb64b6f8c90ea16f16f45ea1224b45da` |
| `SHA256SUMS` | `system-gate.json` | file | 1 | `46a1f2937cabdf3beca61709bfc192754e9bad1cdd6254362d5d4d7ff1dd2924` | `c3280557f0581eed09da7903acbf7209e5a3c6c471cddf9f3548099ee6b387bf` |

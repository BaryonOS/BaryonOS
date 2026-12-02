# PROVENANCE — sanitised copy of `full-release-ipc-main94-system82`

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

## Files (4)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `c2f78cd91134b3a89275ec4a148905e038919ddc3250733de5571e7d3415cc44` | `eebec4fffb987630c374ff5cb6f733d7f32890cdd9d56aea7690c65795046ab7` |
| `1-recover/result.json` | paths | `7c0bcdcf21ba7aae4082a76f365032ed697225e0445cd53c5fa76c8b589ef251` | `a43c74e26a8bf5b5d001f452281edfeff38f162872aa6541d0a45e0674c6f863` |
| `SHA256SUMS` | re-hashed binder | `ebbc79d7824383edfaa38d6c31fa2bbf8d8ba65d4d020f78196b4ec53b6c46f5` | `95d0739f239497b52ec82a665d88e4ba69b2cb819a6096ad12a35534b8051f79` |
| `system-gate.json` | paths | `e655157e8c6ee2182151f84d62549e0f10c7d4b06e43e7c50d85f392f84f6883` | `f779db1b09c53656fe9db63246ae1a294afcbb1d699b89fc57be32698adc54d8` |

## Binder entries re-hashed (3)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `0-normal/result.json` | file | 1 | `c2f78cd91134b3a89275ec4a148905e038919ddc3250733de5571e7d3415cc44` | `eebec4fffb987630c374ff5cb6f733d7f32890cdd9d56aea7690c65795046ab7` |
| `SHA256SUMS` | `1-recover/result.json` | file | 1 | `7c0bcdcf21ba7aae4082a76f365032ed697225e0445cd53c5fa76c8b589ef251` | `a43c74e26a8bf5b5d001f452281edfeff38f162872aa6541d0a45e0674c6f863` |
| `SHA256SUMS` | `system-gate.json` | file | 1 | `e655157e8c6ee2182151f84d62549e0f10c7d4b06e43e7c50d85f392f84f6883` | `f779db1b09c53656fe9db63246ae1a294afcbb1d699b89fc57be32698adc54d8` |

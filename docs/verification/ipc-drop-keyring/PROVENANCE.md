# PROVENANCE — sanitised copy of `ipc-drop-keyring`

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

## Files (7)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `8fdbcc15bb1caf8de8cd242bc7ad0dbfbd30af6cf8c0f346922d28bcec51ca52` | `86d003896ead17a4550201deddff01e2cf9241dec579db1735225beec179666e` |
| `1-no-device/result.json` | paths | `188e268d6ef77d975d781573fff970a5e250c6299b3d76ed04d3c314e7983b4f` | `d7c26873e35101ba93b91e3564fb6a1c34e09a25b4e1cb32c59578917af6b4ec` |
| `2-stuck/result.json` | paths | `89e0d2a59c26128922b2cf6c6ab8a4b07fa632c196a8e9d965ab479a11a02f7c` | `11ab5162f0e818c8aa40814bb93de2ec3300ab10cd51bb07b127efa1f8b9a071` |
| `3-timeout/result.json` | paths | `8848d6e2819b91934214a859f05a0e0ed98c42c3c4a205d6224bef345dfa33b4` | `41830c3afe8ed58fc8e7d90d6064be5020d410cb2a1feffb7debf42eb6b98930` |
| `4-restart/result.json` | paths | `aa8279cad47769f4765819d5dcb75ed945407e3dc54d14fabb98b9f204a246a3` | `10bfbe6baab97b9f937cda6d2c569c5e0b5e89163a504487fe39fc9913fdb740` |
| `SHA256SUMS` | re-hashed binder | `020b18a8067c8c6bb3defcded8462d6110fde561fbcb3ed9e7d14444d4ccb475` | `561388d41eb3a09f91f0731567edcdd36ebc77a453d712c39f9fae24e42c764a` |
| `keyring-gate.json` | paths | `18edc2880d907f5d2f7d4673842652a93a595659158dad5c330a165f6413538f` | `71f09ec923e3a9e75d210778fb849e1cea8f6e2e9e0b7c97e9ee4426a363d5ee` |

## Binder entries re-hashed (6)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `0-normal/result.json` | file | 1 | `8fdbcc15bb1caf8de8cd242bc7ad0dbfbd30af6cf8c0f346922d28bcec51ca52` | `86d003896ead17a4550201deddff01e2cf9241dec579db1735225beec179666e` |
| `SHA256SUMS` | `1-no-device/result.json` | file | 1 | `188e268d6ef77d975d781573fff970a5e250c6299b3d76ed04d3c314e7983b4f` | `d7c26873e35101ba93b91e3564fb6a1c34e09a25b4e1cb32c59578917af6b4ec` |
| `SHA256SUMS` | `2-stuck/result.json` | file | 1 | `89e0d2a59c26128922b2cf6c6ab8a4b07fa632c196a8e9d965ab479a11a02f7c` | `11ab5162f0e818c8aa40814bb93de2ec3300ab10cd51bb07b127efa1f8b9a071` |
| `SHA256SUMS` | `3-timeout/result.json` | file | 1 | `8848d6e2819b91934214a859f05a0e0ed98c42c3c4a205d6224bef345dfa33b4` | `41830c3afe8ed58fc8e7d90d6064be5020d410cb2a1feffb7debf42eb6b98930` |
| `SHA256SUMS` | `4-restart/result.json` | file | 1 | `aa8279cad47769f4765819d5dcb75ed945407e3dc54d14fabb98b9f204a246a3` | `10bfbe6baab97b9f937cda6d2c569c5e0b5e89163a504487fe39fc9913fdb740` |
| `SHA256SUMS` | `keyring-gate.json` | file | 1 | `18edc2880d907f5d2f7d4673842652a93a595659158dad5c330a165f6413538f` | `71f09ec923e3a9e75d210778fb849e1cea8f6e2e9e0b7c97e9ee4426a363d5ee` |

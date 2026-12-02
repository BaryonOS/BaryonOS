# PROVENANCE — sanitised copy of `ipc-provenance-keyring`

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
  - `docs/verification/B02-IPC-ZEROIZATION.md`, lines 39–44 (dated historical record of 30 October 2026, kept unchanged by B's ruling), cites the original SHA-256 of this group's `SHA256SUMS` as a record of what the capture held. Verification route: at the base commit, `git show 07443c79371eb2d5b028a43840e84167c8e88114:docs/verification/ipc-provenance-keyring/SHA256SUMS | sha256sum` equals both that cited value and `original_sha256` of `SHA256SUMS` in the table below (also recorded in `provenance.json`).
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
| `0-normal/result.json` | paths | `cdc25177fa2fd2d81989b3e95d87873d549b06fb7f6445b3a29a0be1b9edbcac` | `92e2dcd7ffb3776c10ac0e1bb89b601449550cc796c969e71b2ca96c8391514d` |
| `1-no-device/result.json` | paths | `177e9c202da3e2346991737adfcbd091595f384f71b08aecb09ff090a11f1792` | `372743ca4c28cd549eba7b06ddcc71a2dbc92b2279ff14923817314ce90f16a2` |
| `2-stuck/result.json` | paths | `31ae508eb0adad0b59590dd93c1a6149df5da25639a8dc0553be9ef4376115d9` | `c095bfff70cf79877a3fadb2025c3bc41ef82900a99439e8242773307084f597` |
| `3-timeout/result.json` | paths | `c78839ed3ae79323fd192ad36a8635df1870fc77a57d905fc9303ee42dd0815f` | `32d6f4d53956c1f6d6f4c81ddf19936232af86cc74eb1391fc374ddad634154a` |
| `4-restart/result.json` | paths | `0d2659dd3dc00b011d9e34ea19660b72f602827184df1aa0001505b7045e3be2` | `edf2724f10ce3f5bc96888990c78309b62a6d8bcedde8b8022cb2ec5388e100d` |
| `SHA256SUMS` | re-hashed binder | `cba4308993955fd268d83b10926512efc0393aaf49a8b68768a3eaf1b5cc74f9` | `7ec96f759422973db45ba2586512828eeff5ec7d9a014029f59c1216fb927a77` |
| `keyring-gate.json` | paths | `1766e3a0a9cf23667ac21570d167dc09ac1ca5d0c8ddca07160b71c2559b44e2` | `e5126449b769e9f40fe2192052925a0f057fab766ba3600f5714098d1289bced` |

## Binder entries re-hashed (6)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `0-normal/result.json` | file | 1 | `cdc25177fa2fd2d81989b3e95d87873d549b06fb7f6445b3a29a0be1b9edbcac` | `92e2dcd7ffb3776c10ac0e1bb89b601449550cc796c969e71b2ca96c8391514d` |
| `SHA256SUMS` | `1-no-device/result.json` | file | 1 | `177e9c202da3e2346991737adfcbd091595f384f71b08aecb09ff090a11f1792` | `372743ca4c28cd549eba7b06ddcc71a2dbc92b2279ff14923817314ce90f16a2` |
| `SHA256SUMS` | `2-stuck/result.json` | file | 1 | `31ae508eb0adad0b59590dd93c1a6149df5da25639a8dc0553be9ef4376115d9` | `c095bfff70cf79877a3fadb2025c3bc41ef82900a99439e8242773307084f597` |
| `SHA256SUMS` | `3-timeout/result.json` | file | 1 | `c78839ed3ae79323fd192ad36a8635df1870fc77a57d905fc9303ee42dd0815f` | `32d6f4d53956c1f6d6f4c81ddf19936232af86cc74eb1391fc374ddad634154a` |
| `SHA256SUMS` | `4-restart/result.json` | file | 1 | `0d2659dd3dc00b011d9e34ea19660b72f602827184df1aa0001505b7045e3be2` | `edf2724f10ce3f5bc96888990c78309b62a6d8bcedde8b8022cb2ec5388e100d` |
| `SHA256SUMS` | `keyring-gate.json` | file | 1 | `1766e3a0a9cf23667ac21570d167dc09ac1ca5d0c8ddca07160b71c2559b44e2` | `e5126449b769e9f40fe2192052925a0f057fab766ba3600f5714098d1289bced` |

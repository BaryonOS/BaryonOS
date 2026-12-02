# PROVENANCE — sanitised copy of `ipc-main94-keyring82`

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
| `0-normal/result.json` | paths | `59701672812f24af16ded8caf93bd30143604e456b9906a91cb9cd0ed05ef0cc` | `85fb8d3e9edf058b8cdf330b5629900efd3c9c9ec0a0d1ec7b2e9091c900c549` |
| `1-no-device/result.json` | paths | `1af96fd929e8a5c0a24d8cf8b9094550d2eee8df415aef49ebc8c8168bf2e982` | `ac3aedae13c61d90c6d8063532d0a311fd483f16e931d51796078e4234ec0069` |
| `2-stuck/result.json` | paths | `245879d066e3d26db7cc80056d94e1d7b74504bc77f8db4315f5451c36a32e1f` | `9889e13d64fe9f5ac90e906f4afcf4602abc0c9c392885564f88ee76d437868f` |
| `3-timeout/result.json` | paths | `bae9f738a58b26890224ed0d729f7ac23a4d082040e059a946d1c6e0a3f07076` | `5f8e9a82e909d6cd4db21389d909c6a67e20244f36709f8dc9fe447407dbe8ad` |
| `4-restart/result.json` | paths | `5367c6003b7bef8bb207ef189e85d82fdc51498666953dccc7eaf7a0b42e0a5f` | `b7913df5b406629966fbf99a09fa1e72cf9bc491fede212a1250ea8222806535` |
| `SHA256SUMS` | re-hashed binder | `e6b49e6a06488943bf43e511e3a8a9d5dd5ce44e8094d185c6c31ecd4713da9d` | `5cc3702a7ad9fdfbba1fdd64223b888e001aea443146f130604858ea2279b0aa` |
| `keyring-gate.json` | paths | `1c8d9f3a20cb32d0679ec3db9b30937ca6c43a235613a0da5d8101c1c610e5a3` | `23eafb2b49d0008e99abe98d47489d5b6854d1edf3b994a316b9f96603bcc45a` |

## Binder entries re-hashed (6)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `0-normal/result.json` | file | 1 | `59701672812f24af16ded8caf93bd30143604e456b9906a91cb9cd0ed05ef0cc` | `85fb8d3e9edf058b8cdf330b5629900efd3c9c9ec0a0d1ec7b2e9091c900c549` |
| `SHA256SUMS` | `1-no-device/result.json` | file | 1 | `1af96fd929e8a5c0a24d8cf8b9094550d2eee8df415aef49ebc8c8168bf2e982` | `ac3aedae13c61d90c6d8063532d0a311fd483f16e931d51796078e4234ec0069` |
| `SHA256SUMS` | `2-stuck/result.json` | file | 1 | `245879d066e3d26db7cc80056d94e1d7b74504bc77f8db4315f5451c36a32e1f` | `9889e13d64fe9f5ac90e906f4afcf4602abc0c9c392885564f88ee76d437868f` |
| `SHA256SUMS` | `3-timeout/result.json` | file | 1 | `bae9f738a58b26890224ed0d729f7ac23a4d082040e059a946d1c6e0a3f07076` | `5f8e9a82e909d6cd4db21389d909c6a67e20244f36709f8dc9fe447407dbe8ad` |
| `SHA256SUMS` | `4-restart/result.json` | file | 1 | `5367c6003b7bef8bb207ef189e85d82fdc51498666953dccc7eaf7a0b42e0a5f` | `b7913df5b406629966fbf99a09fa1e72cf9bc491fede212a1250ea8222806535` |
| `SHA256SUMS` | `keyring-gate.json` | file | 1 | `1c8d9f3a20cb32d0679ec3db9b30937ca6c43a235613a0da5d8101c1c610e5a3` | `23eafb2b49d0008e99abe98d47489d5b6854d1edf3b994a316b9f96603bcc45a` |

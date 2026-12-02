# PROVENANCE — sanitised copy of `ipc-provenance-random`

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
  - `docs/verification/B02-IPC-ZEROIZATION.md`, lines 39–44 (dated historical record of 30 October 2026, kept unchanged by B's ruling), cites the original SHA-256 of this group's `SHA256SUMS` as a record of what the capture held. Verification route: at the base commit, `git show 07443c79371eb2d5b028a43840e84167c8e88114:docs/verification/ipc-provenance-random/SHA256SUMS | sha256sum` equals both that cited value and `original_sha256` of `SHA256SUMS` in the table below (also recorded in `provenance.json`).
  - `docs/verification/pr68-74-batch/source-manifest.json` is a commit-bound inventory: it records the git blob ids of the four changed `logs/*-build.log` files of this group as they were at its own source commits, so it describes those commits, not the current files. Verification route: `git rev-parse 07443c79371eb2d5b028a43840e84167c8e88114:docs/verification/ipc-provenance-random/logs/<file>` equals the blob id recorded there.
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

## Files (21)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `b60b569d2a44e1719c7f7252ea1e5362c6463442a240bd22f1ad75b3787aafab` | `44ed321a6ed622730b5e54a0d83ef55f5a0fe9a130b92d4a2cd6af813003ec85` |
| `logs/nieuw-os-ipc-drop-provenance-clippy.log` | paths | `f7895c63ad56a874f4c9ccb89d9b1ca4b578a2ca91a80c3e758f612fc05db407` | `7beedea5ed933f382422899740760a6efcbca54e3b6254da0dbaad5acc52f0ed` |
| `logs/nieuw-os-ipc-drop-provenance-host.log` | paths | `5236340b83f88ac33c8ceafcd662afe0f077725e6259284c31b2077e746e4945` | `d91ae2e125cbbc1067774c4a9058592c5baaf7ffa7d05c32134f193f1fc685f7` |
| `logs/nieuw-os-ipc-drop-provenance-release.log` | paths | `fd7a5d93e15dea64d8da40f192bba4aa7106f94eb3d6a18b0b96149d5068f6d2` | `2acb1699704a8de2e44cf16badf8b4409e84b4de0d0f389d95f99848d5745ada` |
| `logs/nieuw-os-ipc-provenance-keyring.log` | paths | `ed6880153722827108616cbbae36731cde41eac6d1c5b1126dc64d3b0c2f055d` | `87c63b6384ef9e18404be75f0e92a4ded932cae5486683fbc55c11d2e3ad9469` |
| `logs/nieuw-os-ipc-provenance-random-raw-build.log` | paths | `022ec60eefc175ab4c4da8849faaf611477d96152aee70a0fcdf624e3b7a633a` | `962657d13bdf2b665dfad56bb82f1d41efb3fb3b73a97e6d4cbeaf6993c4a082` |
| `logs/nieuw-os-ipc-provenance-random-raw.log` | paths | `779f3101cb95be1a6a4a9765fdd92ed5e140a44ef0b43c70fc674421596ded31` | `990ec451f9c44d849e512576d6a71936dc22d0661c20633cdbb9ed4c8955258c` |
| `logs/nieuw-os-ipc-provenance-random-sdk-build.log` | paths | `8b03bc58683cf29051f8cdea87b8bf8c9c8cb3ced8c4797abf05c5cc11aee23c` | `ddd674bb2688f4034ef9ad9fe0134e0b02b50c2c16ca05758cac5221ad07d9c9` |
| `logs/nieuw-os-ipc-provenance-random-sdk.log` | paths | `6a446cb8586c9e0db9606200d5068563be78b5bbc019524c1a406f7dc2665420` | `23c3345a0126b40a4bd887f94512e76f41733a46bb31fe3d2629776676b77c19` |
| `logs/nieuw-os-ipc-provenance-random-unknown-build.log` | paths | `45fbbab97e3c8e6c770d5c7efeb0f7c579a7507bbc0f3b73edcdb96ee1f90c5c` | `9136d53f8e2edbb02471381d2c7e71df83d961e860cd8a77045e20bcead07dbd` |
| `logs/nieuw-os-ipc-provenance-random-unknown.log` | paths | `5e200556b68fb6b5ab1a109d8241c7c8f8042303812c52be724f7aae84fc171d` | `8827200b1cf07c0bc1ed7de390cbe771ef8c20b1a457b442cf166fd5028fafc8` |
| `logs/nieuw-os-ipc-provenance-random-wrong-caller-build.log` | paths | `7a8d0c20942239e630f143ca385dfbffb5fabf3d6f6b575a7bbcb14fe388a026` | `c6d51df1c2c9c7fa944c359644be96bc0c00d46649f709ca9d03efdc07019993` |
| `logs/nieuw-os-ipc-provenance-random-wrong-caller.log` | paths | `9cf603ab3f2c4ef0433b29995a58a95be360c36dcb62dd40b7c3471972e899db` | `d108fe4128358418416f4e325e77d11bc7300be84f114be6e9093e20637036bd` |
| `logs/nieuw-os-ipc-provenance-system.log` | paths | `0af3334edf73471714b043ca6076bfcdae1175da4db01c35ec99cd5e3ed3171c` | `1c29d0d4a1dc12e08dd1e34bdb32616466bda616baf6da71f48e7c0f588d8971` |
| `logs/nieuw-os-ipc-provenance-wait.log` | paths | `95fdaa06d336706de74f8361cf4cfd3271631e6477d5db3c24bf3d7200c960c9` | `6e0801b2a8ff08f7c1cf587cf1b33616b67fe35b765117149b5cdf0e625b5be7` |
| `raw/report.json` | paths | `c5a3253eb4eb304091fd96ac22440ebea9024885fb2f8523bba430c10c4e15c6` | `43162fd27cff485c66d3c4d04fb54c4b40c4fa97edf75db81d37255d2482888a` |
| `sdk/report.json` | paths | `6d7e71039be3840576eb06d2240a9fe7aa3a705ceaf2f3ca759a30548a89267a` | `cc2b2f3a9f7464d3c3c4269028329f50f0766655aa44b94bc3aac8bba1ea219d` |
| `unknown/report.json` | paths | `fa2d8709d120cec34580db9b5de567e504cfc6c261da4cdd1498cd9476f4f3cc` | `40bd7aac186a298636fe9a385828323f6ff9286e8be96ef0bcf2410c8b00d40b` |
| `wait/report.json` | paths | `15db15342004e82d44b9952383f377462851516cb0bfea0672448ebadee4a892` | `be6abef98ec70cab9cc72d18e893d581f7cd1d1c1e844c496d4fff36a184532c` |
| `wait/result.json` | paths | `73a3dab5489daa4c6ea8726f72f5b794523856d3c8e2b3f614e0ef971b8fdfd5` | `8a987e1da2a258b93d76c704b389c9fb1eabadaff00f41175d6a9be8a3956d30` |
| `wrong-caller/report.json` | paths | `ac9abb6a9d1525418682607a33fe6236d320ff6bee065845bc0bb3e1a3e6264c` | `210b967c6cf9d140862555ef78f252cb0ca6287e1e73770d935cf04211ff0432` |

## Binder entries re-hashed (20)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-provenance-clippy.log` | file | 1 | `f7895c63ad56a874f4c9ccb89d9b1ca4b578a2ca91a80c3e758f612fc05db407` | `7beedea5ed933f382422899740760a6efcbca54e3b6254da0dbaad5acc52f0ed` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-provenance-host.log` | file | 1 | `5236340b83f88ac33c8ceafcd662afe0f077725e6259284c31b2077e746e4945` | `d91ae2e125cbbc1067774c4a9058592c5baaf7ffa7d05c32134f193f1fc685f7` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-provenance-release.log` | file | 1 | `fd7a5d93e15dea64d8da40f192bba4aa7106f94eb3d6a18b0b96149d5068f6d2` | `2acb1699704a8de2e44cf16badf8b4409e84b4de0d0f389d95f99848d5745ada` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-keyring.log` | file | 1 | `ed6880153722827108616cbbae36731cde41eac6d1c5b1126dc64d3b0c2f055d` | `87c63b6384ef9e18404be75f0e92a4ded932cae5486683fbc55c11d2e3ad9469` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-raw-build.log` | file | 1 | `022ec60eefc175ab4c4da8849faaf611477d96152aee70a0fcdf624e3b7a633a` | `962657d13bdf2b665dfad56bb82f1d41efb3fb3b73a97e6d4cbeaf6993c4a082` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-raw.log` | file | 1 | `779f3101cb95be1a6a4a9765fdd92ed5e140a44ef0b43c70fc674421596ded31` | `990ec451f9c44d849e512576d6a71936dc22d0661c20633cdbb9ed4c8955258c` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-sdk-build.log` | file | 1 | `8b03bc58683cf29051f8cdea87b8bf8c9c8cb3ced8c4797abf05c5cc11aee23c` | `ddd674bb2688f4034ef9ad9fe0134e0b02b50c2c16ca05758cac5221ad07d9c9` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-sdk.log` | file | 1 | `6a446cb8586c9e0db9606200d5068563be78b5bbc019524c1a406f7dc2665420` | `23c3345a0126b40a4bd887f94512e76f41733a46bb31fe3d2629776676b77c19` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-unknown-build.log` | file | 1 | `45fbbab97e3c8e6c770d5c7efeb0f7c579a7507bbc0f3b73edcdb96ee1f90c5c` | `9136d53f8e2edbb02471381d2c7e71df83d961e860cd8a77045e20bcead07dbd` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-unknown.log` | file | 1 | `5e200556b68fb6b5ab1a109d8241c7c8f8042303812c52be724f7aae84fc171d` | `8827200b1cf07c0bc1ed7de390cbe771ef8c20b1a457b442cf166fd5028fafc8` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-wrong-caller-build.log` | file | 1 | `7a8d0c20942239e630f143ca385dfbffb5fabf3d6f6b575a7bbcb14fe388a026` | `c6d51df1c2c9c7fa944c359644be96bc0c00d46649f709ca9d03efdc07019993` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-random-wrong-caller.log` | file | 1 | `9cf603ab3f2c4ef0433b29995a58a95be360c36dcb62dd40b7c3471972e899db` | `d108fe4128358418416f4e325e77d11bc7300be84f114be6e9093e20637036bd` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-system.log` | file | 1 | `0af3334edf73471714b043ca6076bfcdae1175da4db01c35ec99cd5e3ed3171c` | `1c29d0d4a1dc12e08dd1e34bdb32616466bda616baf6da71f48e7c0f588d8971` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-provenance-wait.log` | file | 1 | `95fdaa06d336706de74f8361cf4cfd3271631e6477d5db3c24bf3d7200c960c9` | `6e0801b2a8ff08f7c1cf587cf1b33616b67fe35b765117149b5cdf0e625b5be7` |
| `SHA256SUMS` | `raw/report.json` | file | 1 | `c5a3253eb4eb304091fd96ac22440ebea9024885fb2f8523bba430c10c4e15c6` | `43162fd27cff485c66d3c4d04fb54c4b40c4fa97edf75db81d37255d2482888a` |
| `SHA256SUMS` | `sdk/report.json` | file | 1 | `6d7e71039be3840576eb06d2240a9fe7aa3a705ceaf2f3ca759a30548a89267a` | `cc2b2f3a9f7464d3c3c4269028329f50f0766655aa44b94bc3aac8bba1ea219d` |
| `SHA256SUMS` | `unknown/report.json` | file | 1 | `fa2d8709d120cec34580db9b5de567e504cfc6c261da4cdd1498cd9476f4f3cc` | `40bd7aac186a298636fe9a385828323f6ff9286e8be96ef0bcf2410c8b00d40b` |
| `SHA256SUMS` | `wait/report.json` | file | 1 | `15db15342004e82d44b9952383f377462851516cb0bfea0672448ebadee4a892` | `be6abef98ec70cab9cc72d18e893d581f7cd1d1c1e844c496d4fff36a184532c` |
| `SHA256SUMS` | `wait/result.json` | file | 1 | `73a3dab5489daa4c6ea8726f72f5b794523856d3c8e2b3f614e0ef971b8fdfd5` | `8a987e1da2a258b93d76c704b389c9fb1eabadaff00f41175d6a9be8a3956d30` |
| `SHA256SUMS` | `wrong-caller/report.json` | file | 1 | `ac9abb6a9d1525418682607a33fe6236d320ff6bee065845bc0bb3e1a3e6264c` | `210b967c6cf9d140862555ef78f252cb0ca6287e1e73770d935cf04211ff0432` |

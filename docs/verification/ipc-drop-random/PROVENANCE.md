# PROVENANCE — sanitised copy of `ipc-drop-random`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and B's protected-path review on the pull request
that introduced this file. The original bytes remain in the repository history at `07443c79371eb2d5b028a43840e84167c8e88114`.

## Classification

- Hash-bound inside the group: `SHA256SUMS` records the SHA-256 of files here. `raw/report.json`,
  `sdk/report.json`, `unknown/report.json` and `wrong-caller/report.json` are byte-identical to the
  `result.json` beside them; `SHA256SUMS` lists each on its own line under that shared digest, which is
  why the binder table below counts two entries in each of those `result.json` rows. Verification route
  for the sanitised copies: `sha256sum -c SHA256SUMS` in this directory; for the originals:
  `git show 07443c79371eb2d5b028a43840e84167c8e88114:docs/verification/ipc-drop-random/<file> | sha256sum`
  equals `original_sha256` in the table below.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain.
- References outside the group (search of `main` for the full original SHA-256 and git blob id of every
  changed file). None is changed here; each keeps citing the original, which stays verifiable at the
  commit above through the table below:
  - `docs/verification/pr68-74-batch/source-manifest.json` is a commit-bound inventory: it records the git blob ids of the four changed `logs/*-build.log` files of this group as they were at its own source commits, so it describes those commits, not the current files. Verification route: `git rev-parse 07443c79371eb2d5b028a43840e84167c8e88114:docs/verification/ipc-drop-random/logs/<file>` equals the blob id recorded there.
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

## Files (25)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `976469b05f89363297ab8422c74cb27f3d036a2e683ccf8ce510a81def14e1a8` | `dac40845a889180eb79e48476abeec9e56ccd954f3ebdba09818e2f84a014ca3` |
| `logs/nieuw-os-ipc-drop-keyring.log` | paths | `62290cb864b58fd9dc487cb01a0c6be5cb79dabcd05e4d310de1e100dbd06be3` | `59fc451c06ef6b392f28f3476523955d3e1a1fa33e42f8c2745088ed95c7a2cb` |
| `logs/nieuw-os-ipc-drop-random-raw-build.log` | paths | `88efefadd9b309b485ec6b277be4137dcdf46b42445594e2233f4658bc5a16f7` | `f8efb058ebb40e4605914e6224658c9110478050558c5945b8e86c491d5cdae6` |
| `logs/nieuw-os-ipc-drop-random-raw.log` | paths | `a64ee952e93940232f2a3bca4b4438a954724320584381e67d7da0f26f0d1a0d` | `99f547936bae43afcf50e34ccbec980c78c8ee7a1c6c1bfdbb166384c41f3a51` |
| `logs/nieuw-os-ipc-drop-random-sdk-build.log` | paths | `ddfafa6ce75e20dc364c7ed90687a67234901ff76712d3af6b410b72bb12b0f6` | `cf379435f2e109e51c2b1ce5aaeeb8332c26371b79f1c18b66c9be52c1d849b1` |
| `logs/nieuw-os-ipc-drop-random-sdk.log` | paths | `7e1f8d3485136de1d96ba19f19f4860585aad69d49e3b95189bf57c5ce5e9706` | `b83c356e9eb6285709d39fb65567e67c5d94026ed51af783b2537fedbffb301a` |
| `logs/nieuw-os-ipc-drop-random-unknown-build.log` | paths | `eb5d0977b1e28d901701cc637a22f26a3b9380514b0b907030ba6322a084cb43` | `c4a7bc0eacf08eec019b5ee291eb4d3a7d04e28200ed76440d637081b851cc2b` |
| `logs/nieuw-os-ipc-drop-random-unknown.log` | paths | `4f1f2e49a4cc0a0b3b44b3d1232fe16eee871b6e531665d68bff3aa2347e67d0` | `56d3157d6005c37a76f256faaad3b160f6f9534d16abe1a7e23ae11cde61c97a` |
| `logs/nieuw-os-ipc-drop-random-wrong-caller-build.log` | paths | `59c878f822dcbc789207f3fe90d627a405ef560033f5b7f3acb4afc1b225318c` | `fc16a9e1690dbae7df5465bbbbf58a05737f7b69b855b3070a9662df8fcc322d` |
| `logs/nieuw-os-ipc-drop-random-wrong-caller.log` | paths | `0e7f97c28fcb7bf9247c2bcd959cf1f2fc05b6b4e3539859022ac6cce5d9f938` | `726dab9ee23038cdfee8a810a513ab1be320ce9d2888bd52a0e36112a95d2366` |
| `logs/nieuw-os-ipc-drop-release-destructor.log` | paths | `49c5d04c95e1320749255200f94ad8407a8c3bc028559d05eb3f4f1402043006` | `5387156881acb3bf0c75355a67eb0701589f1045b1e78addd9243d461a93f76c` |
| `logs/nieuw-os-ipc-drop-system.log` | paths | `339e63269acc604dafbca66f9923a604785321014402830d8bc33d5ffbe51c54` | `6bf743d4492a2e65f1e0ed99840efd051ebc9840dd385524f3d5fdca68af741d` |
| `logs/nieuw-os-ipc-drop-wait.log` | paths | `31db9fafa86ed8cfa4cfcb9731c4ba1fd692f9f62c02fefd528ecb9ecd3b9224` | `551515cc36029d6366a4c9f5bc1e5e100acf2bb1280265354ec427ae1b9231fa` |
| `logs/nieuw-os-security-ipc-random-drop-clippy.log` | paths | `a13e9c0cf802e92f1570492ebbaf57ec9ec4901fb84c5e9be09e102c306e5e4c` | `1e162fb5bd109e29caf31fa329bc5cadd7a429812effd16852408aaaee6bc17f` |
| `logs/nieuw-os-security-ipc-random-drop-host.log` | paths | `c8a67385946705271157bc9ab2bb1ece33754438bc629090149766fae14b1473` | `f284d7d327ccf260c97a86ba7194608e87e12e752f0dfcce19d0fa954721d267` |
| `raw/report.json` | paths | `91b6e866b1ac78b5e2ff66c8994f10b2e663c0ea12078da6ce9309ce19873f00` | `c59781fb61dcb05b08d3986e18b047f1a01609a5c77082cbabf7f7d211ab57e4` |
| `raw/result.json` | paths | `91b6e866b1ac78b5e2ff66c8994f10b2e663c0ea12078da6ce9309ce19873f00` | `c59781fb61dcb05b08d3986e18b047f1a01609a5c77082cbabf7f7d211ab57e4` |
| `sdk/report.json` | paths | `407c8799b8ba837e7fe658458b874a0f4161203bfb1fee12990defaed15ce446` | `93135f02a32b7fd8b60155dad02c7beae42b677491565cb8402e0dab2f3cdb09` |
| `sdk/result.json` | paths | `407c8799b8ba837e7fe658458b874a0f4161203bfb1fee12990defaed15ce446` | `93135f02a32b7fd8b60155dad02c7beae42b677491565cb8402e0dab2f3cdb09` |
| `unknown/report.json` | paths | `bfdebd776588dfbff209cda5813b07c54d147a7be39e8dc54f4c06119ae234cc` | `a29135a7aba2a87ac49cbfb3605255b1133d78750d1d6ed7883f832b3d7bc3ec` |
| `unknown/result.json` | paths | `bfdebd776588dfbff209cda5813b07c54d147a7be39e8dc54f4c06119ae234cc` | `a29135a7aba2a87ac49cbfb3605255b1133d78750d1d6ed7883f832b3d7bc3ec` |
| `wait/report.json` | paths | `dc9bfefaf8f7396a03d2baa766f3cfbe3624a41df1decc88cfce3abe595c1e43` | `df52e657cebaa4d30225ca00750765ed22521c2e87702557e9be84bc0592eb3e` |
| `wait/result.json` | paths | `3a19377374e2dfb502abb6f9b8c0be3566d83181c023ba1ecee633a86794c5d5` | `d61fbb3f497973bd7a867aae3be23e62564bea1028e940cf47e82588d1dea718` |
| `wrong-caller/report.json` | paths | `78b7ea0b8de36eefbe1cc419dcdf7ab99dcb07218c90421f1dbab20bd91a9d20` | `a09ce9492836adcc2624b47c7bf3da14f589550815404d62e0961f3bc2f2f8f4` |
| `wrong-caller/result.json` | paths | `78b7ea0b8de36eefbe1cc419dcdf7ab99dcb07218c90421f1dbab20bd91a9d20` | `a09ce9492836adcc2624b47c7bf3da14f589550815404d62e0961f3bc2f2f8f4` |

## Binder entries re-hashed (20)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-keyring.log` | file | 1 | `62290cb864b58fd9dc487cb01a0c6be5cb79dabcd05e4d310de1e100dbd06be3` | `59fc451c06ef6b392f28f3476523955d3e1a1fa33e42f8c2745088ed95c7a2cb` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-raw-build.log` | file | 1 | `88efefadd9b309b485ec6b277be4137dcdf46b42445594e2233f4658bc5a16f7` | `f8efb058ebb40e4605914e6224658c9110478050558c5945b8e86c491d5cdae6` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-raw.log` | file | 1 | `a64ee952e93940232f2a3bca4b4438a954724320584381e67d7da0f26f0d1a0d` | `99f547936bae43afcf50e34ccbec980c78c8ee7a1c6c1bfdbb166384c41f3a51` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-sdk-build.log` | file | 1 | `ddfafa6ce75e20dc364c7ed90687a67234901ff76712d3af6b410b72bb12b0f6` | `cf379435f2e109e51c2b1ce5aaeeb8332c26371b79f1c18b66c9be52c1d849b1` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-sdk.log` | file | 1 | `7e1f8d3485136de1d96ba19f19f4860585aad69d49e3b95189bf57c5ce5e9706` | `b83c356e9eb6285709d39fb65567e67c5d94026ed51af783b2537fedbffb301a` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-unknown-build.log` | file | 1 | `eb5d0977b1e28d901701cc637a22f26a3b9380514b0b907030ba6322a084cb43` | `c4a7bc0eacf08eec019b5ee291eb4d3a7d04e28200ed76440d637081b851cc2b` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-unknown.log` | file | 1 | `4f1f2e49a4cc0a0b3b44b3d1232fe16eee871b6e531665d68bff3aa2347e67d0` | `56d3157d6005c37a76f256faaad3b160f6f9534d16abe1a7e23ae11cde61c97a` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-wrong-caller-build.log` | file | 1 | `59c878f822dcbc789207f3fe90d627a405ef560033f5b7f3acb4afc1b225318c` | `fc16a9e1690dbae7df5465bbbbf58a05737f7b69b855b3070a9662df8fcc322d` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-random-wrong-caller.log` | file | 1 | `0e7f97c28fcb7bf9247c2bcd959cf1f2fc05b6b4e3539859022ac6cce5d9f938` | `726dab9ee23038cdfee8a810a513ab1be320ce9d2888bd52a0e36112a95d2366` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-release-destructor.log` | file | 1 | `49c5d04c95e1320749255200f94ad8407a8c3bc028559d05eb3f4f1402043006` | `5387156881acb3bf0c75355a67eb0701589f1045b1e78addd9243d461a93f76c` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-system.log` | file | 1 | `339e63269acc604dafbca66f9923a604785321014402830d8bc33d5ffbe51c54` | `6bf743d4492a2e65f1e0ed99840efd051ebc9840dd385524f3d5fdca68af741d` |
| `SHA256SUMS` | `logs/nieuw-os-ipc-drop-wait.log` | file | 1 | `31db9fafa86ed8cfa4cfcb9731c4ba1fd692f9f62c02fefd528ecb9ecd3b9224` | `551515cc36029d6366a4c9f5bc1e5e100acf2bb1280265354ec427ae1b9231fa` |
| `SHA256SUMS` | `logs/nieuw-os-security-ipc-random-drop-clippy.log` | file | 1 | `a13e9c0cf802e92f1570492ebbaf57ec9ec4901fb84c5e9be09e102c306e5e4c` | `1e162fb5bd109e29caf31fa329bc5cadd7a429812effd16852408aaaee6bc17f` |
| `SHA256SUMS` | `logs/nieuw-os-security-ipc-random-drop-host.log` | file | 1 | `c8a67385946705271157bc9ab2bb1ece33754438bc629090149766fae14b1473` | `f284d7d327ccf260c97a86ba7194608e87e12e752f0dfcce19d0fa954721d267` |
| `SHA256SUMS` | `raw/result.json` | file | 2 | `91b6e866b1ac78b5e2ff66c8994f10b2e663c0ea12078da6ce9309ce19873f00` | `c59781fb61dcb05b08d3986e18b047f1a01609a5c77082cbabf7f7d211ab57e4` |
| `SHA256SUMS` | `sdk/result.json` | file | 2 | `407c8799b8ba837e7fe658458b874a0f4161203bfb1fee12990defaed15ce446` | `93135f02a32b7fd8b60155dad02c7beae42b677491565cb8402e0dab2f3cdb09` |
| `SHA256SUMS` | `unknown/result.json` | file | 2 | `bfdebd776588dfbff209cda5813b07c54d147a7be39e8dc54f4c06119ae234cc` | `a29135a7aba2a87ac49cbfb3605255b1133d78750d1d6ed7883f832b3d7bc3ec` |
| `SHA256SUMS` | `wait/report.json` | file | 1 | `dc9bfefaf8f7396a03d2baa766f3cfbe3624a41df1decc88cfce3abe595c1e43` | `df52e657cebaa4d30225ca00750765ed22521c2e87702557e9be84bc0592eb3e` |
| `SHA256SUMS` | `wait/result.json` | file | 1 | `3a19377374e2dfb502abb6f9b8c0be3566d83181c023ba1ecee633a86794c5d5` | `d61fbb3f497973bd7a867aae3be23e62564bea1028e940cf47e82588d1dea718` |
| `SHA256SUMS` | `wrong-caller/result.json` | file | 2 | `78b7ea0b8de36eefbe1cc419dcdf7ab99dcb07218c90421f1dbab20bd91a9d20` | `a09ce9492836adcc2624b47c7bf3da14f589550815404d62e0961f3bc2f2f8f4` |

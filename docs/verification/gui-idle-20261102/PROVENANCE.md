# PROVENANCE — sanitised copy of `gui-idle-20261102`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
with B's protected-path review on the pull request that introduced this file. The original bytes
remain in the repository history at `bc12d35f1ef696d773ae172aaecf155c3a5395da`.

## Classification

- Hash-bound inside the group: `app-component-manifest.json`, `checkpoint.json`,
  `recovery-integration/commands.json`, `windows-ab/index.json`, `windows-ab/result.json`,
  `windows-ab/README.md` and the decompressed `windows-ab/aggregate-original.json.gz` record SHA-256
  values of other files here, or of the decompressed content of a gzip file here.
- References outside the group (search of `main` for the full SHA-256 values, original and
  decompressed, and the git blob ids of every changed file, case-insensitive). None is changed
  here; each keeps citing the original, which stays verifiable at the commit above through the
  tables below:
  - `docs/verification/mature-session-20261102/window-337-windows-reported.json` field
    `report_sha256` records the original decompressed content of
    `windows-ab/baseline-without-measurement.json.gz`. The record belongs to the evidence chain of
    the accepted criterion U01 (`U01-ACCEPTANCE.md` links it). It is a dated record of what the
    Windows run reported, keeps the original hash and is verified at `bc12d35f` through
    `original_content_sha256` in the content table below (B ruling,
    https://github.com/BaryonOS/BaryonOS/pull/699#issuecomment-7344370938).
  - `docs/audits/subagents/14-performance-energy.md` cites the original decompressed content hash
    of `windows-ab/aggregate-original.json.gz` in its audit text of 3 November 2026.
  - Five issue274 inventories (`coverage.json` and `collector.json` under
    `docs/verification/issue274-*-20261118/`) and `docs/verification/wetenschappelijke-schrijfstijl-20261109.json`
    record the git blob id or SHA-256 of `windows-ab/README.md` at their own commits. They describe
    those commits, not the current file.
- Not signed. Cited directly as evidence in `docs/progress.json` for U02 and R02, neither of
  them accepted; cited transitively by the accepted U01 through the `mature-session` record above.
- Regeneration is not possible: the runs were made on 2 November 2026 on local machines that the
  isolation decision excludes from new evidence runs.

## What changed

- Local account paths: the Linux home directory and the Windows profile directory of the account
  became `<home>`; the GitHub user name inside two local directory names became `<user>`.
- Kept byte-identical: GitHub run and pull-request URLs (owner category C decision and B ruling of
  2 December 2026: public evidence links) and CI-runner paths (not personal).
- Gzip files: the rules apply to the decompressed content, which is then recompressed with
  compression level 9, mtime 0 and no file name (the originals carry mtime 0 and no file name as
  well). Eight `windows-ab` gzip files contained account paths; the other thirteen are unchanged.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a
  changed file, or of a changed gzip file's decompressed content, was replaced by its final hash,
  repeated until stable. A self-check before any write fails the run unless every binder entry
  holds the final hash of its target and no earlier hash remains. No other byte, line or field changed (token-level check on the decompressed content:
  every removed token is a local path or an old hash, every added token a placeholder or a new
  hash; line counts unchanged).

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once
on the unsanitised group of the base commit; the two values are supplied privately and appear
nowhere in the repository. The script refuses to run when `provenance.json` exists, so a rerun
cannot replace this record. `provenance.json` is the machine-readable form of this record.

Review follow-up (2 December 2026): the first version substituted inside compressed bytes and so
left account paths in eight gzip files, and a rerun could empty `provenance.json`. B's delta
review of that correction then found three binder values holding intermediate hashes: a file that
changed in more than one round was remapped only from its original hash. All three defects were
corrected, a pre-write self-check was added, and the group was regenerated from the base commit
in one run.

## Files (45)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `app-component-logs/calculator/chain-final.txt` | paths | `816fd065aa0eeeabb03ed5218c36a36c1902aebaa413ca5b066a7df53e43b339` | `8540b9387d1e23981f98c3d946a80621f78c0704991ee7c9e0b862b78f91dbcd` |
| `app-component-logs/calculator/clippy-host.txt` | paths | `3ba1e4d31de7f26608ee9e192a9323893d778705d71814a0b85914c6dd167bd2` | `c252695ea5222ac8c52db44fd2b6525156a7e05c1c08c08b332ac35ec05e0cef` |
| `app-component-logs/calculator/clippy-native.txt` | paths | `5b898d717f580a1110c7e1242656c834a164248d9031e8d1fb6d8160f4135161` | `fa2437ddaef12cb34a15f9b96775f3990181781618402d71e4a8e7e7663c0723` |
| `app-component-logs/calculator/host-test.txt` | paths | `5c7ea98256b98777357ff02019bfdd4a068e148531670cf442c54f0b79a2a14b` | `cb854f16127ff25b3deb72dc3db95744179df9a60d476d442a5784e01e49cc81` |
| `app-component-logs/calculator/native-build.txt` | paths | `dca9c66c4c7944647ba7f12cbe148fe45dddacc4caf8541e07f80e07cabf131c` | `914c903f9e7e293fbe9f3d95bef8df6380130e1dc955fe191db1f2bd00545dbc` |
| `app-component-logs/materiaal/chain-final.txt` | paths | `5c384aa17589c27a5b6dfe1709f9223aa93afe2f579e18e8d471fdcafd810b8f` | `942830f61d6bd4de1c2ce179596dfad7d96c224a95e474bd0d965eef38a9a907` |
| `app-component-logs/materiaal/clippy-host.txt` | paths | `72865d6a0ac1ea776ce7c83c7122a8f10ac819e6c93408dc571672af04191321` | `b93d44e1f59ba6b5fa72c49437856a87504b5907e17393a12f686139400badbd` |
| `app-component-logs/materiaal/clippy-native.txt` | paths | `b69375f0eb160341e678ae60abfd2ab87c3c05573b89381396185faf719690a9` | `2d145856d732adab81a94ff7680b48b8a91b38e38ff19d9288314803a000a2ed` |
| `app-component-logs/materiaal/elf-test.txt` | paths | `c7419dc13eb59c919a4fca7caab13c994b6224a9a117f86d41e580e485e66ad8` | `15aee89364ffb5faaa0c7801956b85f6a0f1452e555ee861ac7ff8151476461d` |
| `app-component-logs/materiaal/host-test.txt` | paths | `e1fed5a4365ebeee4453a711cb436031b2fb4f8a6bba74a4083119b5a9b237d8` | `e06fbb1712e2a5ba097544354327058600310234c02ec5093a2103f487279e47` |
| `app-component-logs/materiaal/native-build.txt` | paths | `377d7bc46c73d3bbfa6fabad947ecad4c0cac83db5dc06582d3d9edb1411d5f7` | `cbd47cb8a38afd09abc3f73f09f02b2f6567fb34be0aabcccb3d89c3ef9b580f` |
| `app-component-manifest.json` | re-hashed binder | `3536871d9af8f89561dfee0127f763666a67ed94fc8dea822da8201da04c24f0` | `ee499da742997a34fd1cc5b310af387f65971b25833b334e9a6af56d9443559d` |
| `calculator-clippy.txt` | paths | `19ab5c5d3b87ad572ea9959ef5c072990dffb03f2c5c400a1985e37b587ee831` | `3ee6cd10d8715eb750b2bf3e242aa7f16546203a11996275172e65095162306f` |
| `calculator-host.txt` | paths | `730ba4acfa46481b0a51f101d2bd63201474a13dbb1c081f285018c06f9a0f9d` | `e0fe6aa99d237b6fa85068155e5644bfcfa029d644def7380697d409a46d9f5f` |
| `checkpoint.json` | re-hashed binder | `c67aa6d4c2d103378c0d98ce5e9edd66fc54ecb6844c0a569de3250c35fa9d0e` | `178ca711e500c55281b08778053bb6a8b40a52678749d95092de4ce40ac74f60` |
| `materiaal-clippy.txt` | paths | `9b3f48711971951e7eb9fe3d398489dfc034738d0a60f0d2eabf26b7bca59b17` | `eea819e369d3446cb2b2350b5e5b04b9bcf7a2dacf8892f062dd4489aa7ef6c2` |
| `materiaal-host.txt` | paths | `f1e261b5663f0dea01ab571a3fabfd394f8ab4669dc8cb8870722bae8628093e` | `a9bcc3ec003274cc6feee0f7b0329296002a6e5ca433a6ee46cbf9b7b0eb551d` |
| `normal-bundle-337/bundle-verification.json` | paths | `78a93dc63092e8d8dae26d04a0ec17e64b53cbd6490a62968e24133fcfa24c1a` | `4280173f1b2ff771f2fd788a0f66aa05789cb2fce08385a47e5ac8cb3d513718` |
| `normal-bundle-337/extraction-integrity.json` | paths | `141de2a61f303673154fc1a791a0fea48271b468ea744faaa0f7f4941f63c4eb` | `8dc1ff4bc914200d0ad853b87e46ca712d3ebbe33675d75e9bbb4f467edbce5a` |
| `recovery-integration/build-fault.txt` | paths | `4ca51c8f468d88535fdad2ba68448daeda3ecff11103e942eea960c7005a68f3` | `01178f733b3dfb3a2e8b698f0f758510893077e4f07d311515cb0fff74497a97` |
| `recovery-integration/build-native.txt` | paths | `cf27a4302b05b453ad0cbfe2f8c2e28990dbc4506e3ac8935951764f6e5a275f` | `87d688bf042b72e0942c6c91c71bc41ed449558539a81655da457b8c4f38bdc6` |
| `recovery-integration/clippy-fault.txt` | paths | `9e5f4a2b88dc0eab9981cd5103eb391515058187135c7ab8eff1ca4baab4b2c1` | `13342d96169dc7747c21056ada42eb71b0713103feb3fb677944e662c56da65b` |
| `recovery-integration/clippy-host.txt` | paths | `40dfb7443732a7ffbaa9ab37f69bdef8bfc29d9cd0d2fd075ae23f0bbce0f9ac` | `be85ec8222455e93e8d9155add190728a597e46f8f05db55e1963edef4502dbd` |
| `recovery-integration/clippy-native.txt` | paths | `a083934116647ee800930d81e2fef61c7c25844629a4b0ee2528b7359e5d7507` | `3cf6bc1ee4f785fac779c0bcd39e67d0a40e73b0bca51792adbfd0eb12ae09c6` |
| `recovery-integration/commands.json` | paths | `a2e755acdc82a3d1d7fa8a5eb93953809a132f85e613de05c74a642f9c620d95` | `080bf6dc6f47b45ff9a5fe0c0446ad48a129148df65d81662d7daf7261d7636d` |
| `recovery-integration/host.txt` | paths | `ae0d6325ef92c37d20c8d8802cc795c32bdd2c8c48e80f2936171c54c7a2a153` | `09a1b31aa7e126030b8183b7273fc43bae218d131b6d94ed870e940aa9ee9d2b` |
| `window-session-clippy.txt` | paths | `c2163d260d8a19c17863b3e03ec35dc83a3c3a4e8d70e0317f3cc8b69b0c9f6c` | `8c0cf65997c22561306987981dd16fc23f7625b1e20b983a439c8c8c22cdd820` |
| `window-session-host.txt` | paths | `91ea9da85ff227079ecc1dd757ef27526e507173255a5dca2b6f1927860b1dd2` | `07640a41d4d6188b871173db3d907332ccf56c3fe11c8a7f5efe19444328673d` |
| `windows-ab/1-A-console.txt` | paths | `99de9e0107b1e690e525fad497a625afd0232e97e1f9a60ffd6dafc621f72e0e` | `885b41df5e904f62978bd3818cfe8675beca85eeba2543ba65415fa5be01d9eb` |
| `windows-ab/1-A-native.json.gz` | paths | `93ce1fce4115f286f4b653135090b2dc08364f17984e7408a79d5237bbbd5a0f` | `2b52c9530bf23181ee3c6e8837c688a1179687652e2433b96c7fece801e62fb2` |
| `windows-ab/2-B-console.txt` | paths | `250c16f214c8c6f516587fd2ce82315560d893ae1bebf4cac285d40cc68c48cd` | `4ccd3f90472f06ffa05ae8ac3bf7ff70a7efdc2362730ae010f2241bdb40fcd7` |
| `windows-ab/2-B-native.json.gz` | paths | `7cfc7684ebd37065ddeae072283e041ce4ccbcbfc3f42cf4253750c8450b0f25` | `94c3bc0a334a3445a17f1b29643b276be62d40b46f5bdbe9797cb57ab8d5c911` |
| `windows-ab/3-B-console.txt` | paths | `8b3fb9fdf53c4479511f42fa58bb82502cc8d729dbb5f586eaa46b1901866c72` | `d29432c50257218e02fc7883bd2714eca8adceec4b88f7b2be39496cddc3b46b` |
| `windows-ab/3-B-native.json.gz` | paths | `ad10d04195ceb77fcf18b67f76e5da8b62c04017fc2fcbbf7fe3367d86a7f422` | `c931634521c22144e106460fd7ad36c6b8287acb48f0befc1135c5e34c8b9d07` |
| `windows-ab/4-A-console.txt` | paths | `c07a9d14b03a9f4566d10b5e0ecb9bafcfd3e697413a4bc2e72a07fb9c84e061` | `fccb33e76aa31df0bd4e45cf74b5693c7522d9475d0e99cdf8f52258a690c839` |
| `windows-ab/4-A-native.json.gz` | paths | `4435125d255aac83bba25045439d69e024e4a9afbddedf82090b3072c2a16a09` | `9d71887a323b727e5c070bb2122a6d706d8a4a96f8df6d02d545bf69f269b1b6` |
| `windows-ab/5-A-console.txt` | paths | `e1c60d6fccb3cd3279911a2c93d35bae03b70ea34e6c2b2bd1bddd0ec52f98f2` | `497660e1332ed641ec2b22341d7d1fce5dd7f0aa1dae6dcf132e34be69e9ad38` |
| `windows-ab/5-A-native.json.gz` | paths | `5a1f55a057278282096fbeb2d67b877cf85dfc9e04ecd7f5c3ac7412ecc7cfe4` | `47c7e210774e482c5ac23f935720e2cc01c176d3ba64e6e871ab164899ca22ea` |
| `windows-ab/6-B-console.txt` | paths | `04a53284bb562c5204801003f6bdc88103cf73271b9dc87e87bd496e5340df0e` | `a690cae5231e78ef63962f0182b33244e6e64560a24f6433ce92a6beadb627b7` |
| `windows-ab/6-B-native.json.gz` | paths | `61f7dad35d27001a3f4d0ad8b01742ee2bc43e5e9ce6ed5da87a4bc28f623415` | `a253d21737ca0f911e42b2f3df620f82eb9faefa2e56d6a2fa64e3ee3ce3d38c` |
| `windows-ab/README.md` | re-hashed binder | `4c87b3d545efec3c98dce3b51e9e1381d0428d651e42a10f70a3a6fb63fb40ca` | `c027c505166da62719fbc036d4df1cbe555903c4e2e420baec62beb78285620c` |
| `windows-ab/aggregate-original.json.gz` | paths | `32ef4d06770321e8b9bc00156398f08ab7ce6862ffc958035446f00b8ec5e0f4` | `98d4fa765423dbdb33fa8804f2d2fc62ac8671fa0561f716634a6fca5022c34f` |
| `windows-ab/baseline-without-measurement.json.gz` | paths | `69eae864b4da9a02c5f93987b761af3048ffb73c001491b86e9a17b1953e88b2` | `01526800e8620653ec38cb50031c50c6657ba2c4f9ead2b3071db2417bec75e5` |
| `windows-ab/index.json` | re-hashed binder | `6d7d0f88fb2c6f96231c94b2d9d72b205be502542e5c6fea5ac3f131ed94a970` | `3c6b362e63d3a1c5666612f19451b546fe7cad39fbfaae84e442cdf2bced89ab` |
| `windows-ab/result.json` | paths | `a65e925353bfdcc3ca81661821aeb16c694eb77f287cb9006a796cdceb7ae540` | `d362ec90e7c0357b113f1dd13431858eaecd96a89f0dfee7da89b892bc89e9d9` |

## Decompressed content of the gzip files (8)

| File | SHA-256 of original content | SHA-256 of sanitised content |
|---|---|---|
| `windows-ab/1-A-native.json.gz` | `87e3fa845a284f73c9b4f5d535536c05ff2b6d36fb02c9ad3fc5df95b284476b` | `8d785598a2a4273bc160beff0902aa3e7e46d6e7bd37d3fdaf71ab50593665b4` |
| `windows-ab/2-B-native.json.gz` | `848cb2bcc5853c6bf4405bce608ee99d92e8c9b77418aed4795532d0dddca60c` | `e895cacefc199c533504857d4d2475f46f52961788f9a60b05312cb2dcfdbb8b` |
| `windows-ab/3-B-native.json.gz` | `beabc639bd150a4fecfbe34e610fb813fa4bc44f1dc438ec59e2a73123aa734b` | `5e4b56db6b2e7630f745f7694a2f7601bef227c236ae3caafbb5a49c119fbd48` |
| `windows-ab/4-A-native.json.gz` | `65427a661dec3315b66d1d76c44232b56712432e3d3b52d294fa61683848bd11` | `44c2a9e8706d60d2cf908d9be2566d4fcb74f23437ae1114ac5d12d097f9e6f4` |
| `windows-ab/5-A-native.json.gz` | `58676a237cf8a45e6099c11f64fb4e5ffba985e65b83120cdc03cc35acf3c37a` | `e9150b53efd6a006813a509bd181f73ee5e1504b099b0a755060b51e441c69c8` |
| `windows-ab/6-B-native.json.gz` | `32b1f1d21abf7940b710486742d4eac8772ba51a4a19b09229e8467afc9a9162` | `215bae44647f1a3d9116546b8a95fe3ae024c3786c30a05a70a600d1cbef0da3` |
| `windows-ab/aggregate-original.json.gz` | `26fc841be9ff0d1414db0eb23c245cb0a812504993cbd44ff432d213930f3637` | `49892ec884bb2836bb4b34a95e1afd514bb7520a27df36fff1085c2b1fb6010d` |
| `windows-ab/baseline-without-measurement.json.gz` | `34388fb69e69e05ac60bb4086b237ebd2ef732ee01971fe64fdf916b539ab976` | `cc7ea0bd4e9817840ba0bd75a009ae83f83580ba35e8cbb5b3098d5bcd86f88a` |

## Binder entries re-hashed (58)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `app-component-manifest.json` | `app-component-logs/calculator/clippy-host.txt` | file | 1 | `3ba1e4d31de7f26608ee9e192a9323893d778705d71814a0b85914c6dd167bd2` | `c252695ea5222ac8c52db44fd2b6525156a7e05c1c08c08b332ac35ec05e0cef` |
| `app-component-manifest.json` | `app-component-logs/calculator/clippy-native.txt` | file | 1 | `5b898d717f580a1110c7e1242656c834a164248d9031e8d1fb6d8160f4135161` | `fa2437ddaef12cb34a15f9b96775f3990181781618402d71e4a8e7e7663c0723` |
| `app-component-manifest.json` | `app-component-logs/calculator/native-build.txt` | file | 1 | `dca9c66c4c7944647ba7f12cbe148fe45dddacc4caf8541e07f80e07cabf131c` | `914c903f9e7e293fbe9f3d95bef8df6380130e1dc955fe191db1f2bd00545dbc` |
| `app-component-manifest.json` | `app-component-logs/materiaal/clippy-host.txt` | file | 1 | `72865d6a0ac1ea776ce7c83c7122a8f10ac819e6c93408dc571672af04191321` | `b93d44e1f59ba6b5fa72c49437856a87504b5907e17393a12f686139400badbd` |
| `app-component-manifest.json` | `app-component-logs/materiaal/clippy-native.txt` | file | 1 | `b69375f0eb160341e678ae60abfd2ab87c3c05573b89381396185faf719690a9` | `2d145856d732adab81a94ff7680b48b8a91b38e38ff19d9288314803a000a2ed` |
| `app-component-manifest.json` | `app-component-logs/materiaal/native-build.txt` | file | 1 | `377d7bc46c73d3bbfa6fabad947ecad4c0cac83db5dc06582d3d9edb1411d5f7` | `cbd47cb8a38afd09abc3f73f09f02b2f6567fb34be0aabcccb3d89c3ef9b580f` |
| `checkpoint.json` | `app-component-logs/calculator/chain-final.txt` | file | 1 | `816fd065aa0eeeabb03ed5218c36a36c1902aebaa413ca5b066a7df53e43b339` | `8540b9387d1e23981f98c3d946a80621f78c0704991ee7c9e0b862b78f91dbcd` |
| `checkpoint.json` | `app-component-logs/calculator/clippy-host.txt` | file | 1 | `3ba1e4d31de7f26608ee9e192a9323893d778705d71814a0b85914c6dd167bd2` | `c252695ea5222ac8c52db44fd2b6525156a7e05c1c08c08b332ac35ec05e0cef` |
| `checkpoint.json` | `app-component-logs/calculator/clippy-native.txt` | file | 1 | `5b898d717f580a1110c7e1242656c834a164248d9031e8d1fb6d8160f4135161` | `fa2437ddaef12cb34a15f9b96775f3990181781618402d71e4a8e7e7663c0723` |
| `checkpoint.json` | `app-component-logs/calculator/host-test.txt` | file | 1 | `5c7ea98256b98777357ff02019bfdd4a068e148531670cf442c54f0b79a2a14b` | `cb854f16127ff25b3deb72dc3db95744179df9a60d476d442a5784e01e49cc81` |
| `checkpoint.json` | `app-component-logs/calculator/native-build.txt` | file | 1 | `dca9c66c4c7944647ba7f12cbe148fe45dddacc4caf8541e07f80e07cabf131c` | `914c903f9e7e293fbe9f3d95bef8df6380130e1dc955fe191db1f2bd00545dbc` |
| `checkpoint.json` | `app-component-logs/materiaal/chain-final.txt` | file | 1 | `5c384aa17589c27a5b6dfe1709f9223aa93afe2f579e18e8d471fdcafd810b8f` | `942830f61d6bd4de1c2ce179596dfad7d96c224a95e474bd0d965eef38a9a907` |
| `checkpoint.json` | `app-component-logs/materiaal/clippy-host.txt` | file | 1 | `72865d6a0ac1ea776ce7c83c7122a8f10ac819e6c93408dc571672af04191321` | `b93d44e1f59ba6b5fa72c49437856a87504b5907e17393a12f686139400badbd` |
| `checkpoint.json` | `app-component-logs/materiaal/clippy-native.txt` | file | 1 | `b69375f0eb160341e678ae60abfd2ab87c3c05573b89381396185faf719690a9` | `2d145856d732adab81a94ff7680b48b8a91b38e38ff19d9288314803a000a2ed` |
| `checkpoint.json` | `app-component-logs/materiaal/elf-test.txt` | file | 1 | `c7419dc13eb59c919a4fca7caab13c994b6224a9a117f86d41e580e485e66ad8` | `15aee89364ffb5faaa0c7801956b85f6a0f1452e555ee861ac7ff8151476461d` |
| `checkpoint.json` | `app-component-logs/materiaal/host-test.txt` | file | 1 | `e1fed5a4365ebeee4453a711cb436031b2fb4f8a6bba74a4083119b5a9b237d8` | `e06fbb1712e2a5ba097544354327058600310234c02ec5093a2103f487279e47` |
| `checkpoint.json` | `app-component-logs/materiaal/native-build.txt` | file | 1 | `377d7bc46c73d3bbfa6fabad947ecad4c0cac83db5dc06582d3d9edb1411d5f7` | `cbd47cb8a38afd09abc3f73f09f02b2f6567fb34be0aabcccb3d89c3ef9b580f` |
| `checkpoint.json` | `calculator-clippy.txt` | file | 2 | `19ab5c5d3b87ad572ea9959ef5c072990dffb03f2c5c400a1985e37b587ee831` | `3ee6cd10d8715eb750b2bf3e242aa7f16546203a11996275172e65095162306f` |
| `checkpoint.json` | `calculator-host.txt` | file | 1 | `730ba4acfa46481b0a51f101d2bd63201474a13dbb1c081f285018c06f9a0f9d` | `e0fe6aa99d237b6fa85068155e5644bfcfa029d644def7380697d409a46d9f5f` |
| `checkpoint.json` | `materiaal-clippy.txt` | file | 2 | `9b3f48711971951e7eb9fe3d398489dfc034738d0a60f0d2eabf26b7bca59b17` | `eea819e369d3446cb2b2350b5e5b04b9bcf7a2dacf8892f062dd4489aa7ef6c2` |
| `checkpoint.json` | `materiaal-host.txt` | file | 1 | `f1e261b5663f0dea01ab571a3fabfd394f8ab4669dc8cb8870722bae8628093e` | `a9bcc3ec003274cc6feee0f7b0329296002a6e5ca433a6ee46cbf9b7b0eb551d` |
| `checkpoint.json` | `window-session-clippy.txt` | file | 2 | `c2163d260d8a19c17863b3e03ec35dc83a3c3a4e8d70e0317f3cc8b69b0c9f6c` | `8c0cf65997c22561306987981dd16fc23f7625b1e20b983a439c8c8c22cdd820` |
| `checkpoint.json` | `window-session-host.txt` | file | 1 | `91ea9da85ff227079ecc1dd757ef27526e507173255a5dca2b6f1927860b1dd2` | `07640a41d4d6188b871173db3d907332ccf56c3fe11c8a7f5efe19444328673d` |
| `recovery-integration/commands.json` | `recovery-integration/build-fault.txt` | file | 2 | `4ca51c8f468d88535fdad2ba68448daeda3ecff11103e942eea960c7005a68f3` | `01178f733b3dfb3a2e8b698f0f758510893077e4f07d311515cb0fff74497a97` |
| `recovery-integration/commands.json` | `recovery-integration/build-native.txt` | file | 2 | `cf27a4302b05b453ad0cbfe2f8c2e28990dbc4506e3ac8935951764f6e5a275f` | `87d688bf042b72e0942c6c91c71bc41ed449558539a81655da457b8c4f38bdc6` |
| `recovery-integration/commands.json` | `recovery-integration/clippy-fault.txt` | file | 2 | `9e5f4a2b88dc0eab9981cd5103eb391515058187135c7ab8eff1ca4baab4b2c1` | `13342d96169dc7747c21056ada42eb71b0713103feb3fb677944e662c56da65b` |
| `recovery-integration/commands.json` | `recovery-integration/clippy-host.txt` | file | 2 | `40dfb7443732a7ffbaa9ab37f69bdef8bfc29d9cd0d2fd075ae23f0bbce0f9ac` | `be85ec8222455e93e8d9155add190728a597e46f8f05db55e1963edef4502dbd` |
| `recovery-integration/commands.json` | `recovery-integration/clippy-native.txt` | file | 2 | `a083934116647ee800930d81e2fef61c7c25844629a4b0ee2528b7359e5d7507` | `3cf6bc1ee4f785fac779c0bcd39e67d0a40e73b0bca51792adbfd0eb12ae09c6` |
| `recovery-integration/commands.json` | `recovery-integration/host.txt` | file | 1 | `ae0d6325ef92c37d20c8d8802cc795c32bdd2c8c48e80f2936171c54c7a2a153` | `09a1b31aa7e126030b8183b7273fc43bae218d131b6d94ed870e940aa9ee9d2b` |
| `windows-ab/README.md` | `windows-ab/aggregate-original.json.gz` | decompressed content | 1 | `26fc841be9ff0d1414db0eb23c245cb0a812504993cbd44ff432d213930f3637` | `49892ec884bb2836bb4b34a95e1afd514bb7520a27df36fff1085c2b1fb6010d` |
| `windows-ab/aggregate-original.json.gz` | `windows-ab/1-A-native.json.gz` | decompressed content | 1 | `87e3fa845a284f73c9b4f5d535536c05ff2b6d36fb02c9ad3fc5df95b284476b` | `8d785598a2a4273bc160beff0902aa3e7e46d6e7bd37d3fdaf71ab50593665b4` |
| `windows-ab/aggregate-original.json.gz` | `windows-ab/2-B-native.json.gz` | decompressed content | 1 | `848cb2bcc5853c6bf4405bce608ee99d92e8c9b77418aed4795532d0dddca60c` | `e895cacefc199c533504857d4d2475f46f52961788f9a60b05312cb2dcfdbb8b` |
| `windows-ab/aggregate-original.json.gz` | `windows-ab/3-B-native.json.gz` | decompressed content | 1 | `beabc639bd150a4fecfbe34e610fb813fa4bc44f1dc438ec59e2a73123aa734b` | `5e4b56db6b2e7630f745f7694a2f7601bef227c236ae3caafbb5a49c119fbd48` |
| `windows-ab/aggregate-original.json.gz` | `windows-ab/4-A-native.json.gz` | decompressed content | 1 | `65427a661dec3315b66d1d76c44232b56712432e3d3b52d294fa61683848bd11` | `44c2a9e8706d60d2cf908d9be2566d4fcb74f23437ae1114ac5d12d097f9e6f4` |
| `windows-ab/aggregate-original.json.gz` | `windows-ab/5-A-native.json.gz` | decompressed content | 1 | `58676a237cf8a45e6099c11f64fb4e5ffba985e65b83120cdc03cc35acf3c37a` | `e9150b53efd6a006813a509bd181f73ee5e1504b099b0a755060b51e441c69c8` |
| `windows-ab/aggregate-original.json.gz` | `windows-ab/6-B-native.json.gz` | decompressed content | 1 | `32b1f1d21abf7940b710486742d4eac8772ba51a4a19b09229e8467afc9a9162` | `215bae44647f1a3d9116546b8a95fe3ae024c3786c30a05a70a600d1cbef0da3` |
| `windows-ab/index.json` | `windows-ab/1-A-console.txt` | file | 1 | `99de9e0107b1e690e525fad497a625afd0232e97e1f9a60ffd6dafc621f72e0e` | `885b41df5e904f62978bd3818cfe8675beca85eeba2543ba65415fa5be01d9eb` |
| `windows-ab/index.json` | `windows-ab/2-B-console.txt` | file | 1 | `250c16f214c8c6f516587fd2ce82315560d893ae1bebf4cac285d40cc68c48cd` | `4ccd3f90472f06ffa05ae8ac3bf7ff70a7efdc2362730ae010f2241bdb40fcd7` |
| `windows-ab/index.json` | `windows-ab/3-B-console.txt` | file | 1 | `8b3fb9fdf53c4479511f42fa58bb82502cc8d729dbb5f586eaa46b1901866c72` | `d29432c50257218e02fc7883bd2714eca8adceec4b88f7b2be39496cddc3b46b` |
| `windows-ab/index.json` | `windows-ab/4-A-console.txt` | file | 1 | `c07a9d14b03a9f4566d10b5e0ecb9bafcfd3e697413a4bc2e72a07fb9c84e061` | `fccb33e76aa31df0bd4e45cf74b5693c7522d9475d0e99cdf8f52258a690c839` |
| `windows-ab/index.json` | `windows-ab/5-A-console.txt` | file | 1 | `e1c60d6fccb3cd3279911a2c93d35bae03b70ea34e6c2b2bd1bddd0ec52f98f2` | `497660e1332ed641ec2b22341d7d1fce5dd7f0aa1dae6dcf132e34be69e9ad38` |
| `windows-ab/index.json` | `windows-ab/6-B-console.txt` | file | 1 | `04a53284bb562c5204801003f6bdc88103cf73271b9dc87e87bd496e5340df0e` | `a690cae5231e78ef63962f0182b33244e6e64560a24f6433ce92a6beadb627b7` |
| `windows-ab/index.json` | `windows-ab/result.json` | file | 1 | `a65e925353bfdcc3ca81661821aeb16c694eb77f287cb9006a796cdceb7ae540` | `d362ec90e7c0357b113f1dd13431858eaecd96a89f0dfee7da89b892bc89e9d9` |
| `windows-ab/index.json` | `windows-ab/1-A-native.json.gz` | decompressed content | 1 | `87e3fa845a284f73c9b4f5d535536c05ff2b6d36fb02c9ad3fc5df95b284476b` | `8d785598a2a4273bc160beff0902aa3e7e46d6e7bd37d3fdaf71ab50593665b4` |
| `windows-ab/index.json` | `windows-ab/2-B-native.json.gz` | decompressed content | 1 | `848cb2bcc5853c6bf4405bce608ee99d92e8c9b77418aed4795532d0dddca60c` | `e895cacefc199c533504857d4d2475f46f52961788f9a60b05312cb2dcfdbb8b` |
| `windows-ab/index.json` | `windows-ab/3-B-native.json.gz` | decompressed content | 1 | `beabc639bd150a4fecfbe34e610fb813fa4bc44f1dc438ec59e2a73123aa734b` | `5e4b56db6b2e7630f745f7694a2f7601bef227c236ae3caafbb5a49c119fbd48` |
| `windows-ab/index.json` | `windows-ab/4-A-native.json.gz` | decompressed content | 1 | `65427a661dec3315b66d1d76c44232b56712432e3d3b52d294fa61683848bd11` | `44c2a9e8706d60d2cf908d9be2566d4fcb74f23437ae1114ac5d12d097f9e6f4` |
| `windows-ab/index.json` | `windows-ab/5-A-native.json.gz` | decompressed content | 1 | `58676a237cf8a45e6099c11f64fb4e5ffba985e65b83120cdc03cc35acf3c37a` | `e9150b53efd6a006813a509bd181f73ee5e1504b099b0a755060b51e441c69c8` |
| `windows-ab/index.json` | `windows-ab/6-B-native.json.gz` | decompressed content | 1 | `32b1f1d21abf7940b710486742d4eac8772ba51a4a19b09229e8467afc9a9162` | `215bae44647f1a3d9116546b8a95fe3ae024c3786c30a05a70a600d1cbef0da3` |
| `windows-ab/index.json` | `windows-ab/aggregate-original.json.gz` | decompressed content | 1 | `26fc841be9ff0d1414db0eb23c245cb0a812504993cbd44ff432d213930f3637` | `49892ec884bb2836bb4b34a95e1afd514bb7520a27df36fff1085c2b1fb6010d` |
| `windows-ab/index.json` | `windows-ab/baseline-without-measurement.json.gz` | decompressed content | 1 | `34388fb69e69e05ac60bb4086b237ebd2ef732ee01971fe64fdf916b539ab976` | `cc7ea0bd4e9817840ba0bd75a009ae83f83580ba35e8cbb5b3098d5bcd86f88a` |
| `windows-ab/result.json` | `windows-ab/1-A-native.json.gz` | decompressed content | 1 | `87e3fa845a284f73c9b4f5d535536c05ff2b6d36fb02c9ad3fc5df95b284476b` | `8d785598a2a4273bc160beff0902aa3e7e46d6e7bd37d3fdaf71ab50593665b4` |
| `windows-ab/result.json` | `windows-ab/2-B-native.json.gz` | decompressed content | 1 | `848cb2bcc5853c6bf4405bce608ee99d92e8c9b77418aed4795532d0dddca60c` | `e895cacefc199c533504857d4d2475f46f52961788f9a60b05312cb2dcfdbb8b` |
| `windows-ab/result.json` | `windows-ab/3-B-native.json.gz` | decompressed content | 1 | `beabc639bd150a4fecfbe34e610fb813fa4bc44f1dc438ec59e2a73123aa734b` | `5e4b56db6b2e7630f745f7694a2f7601bef227c236ae3caafbb5a49c119fbd48` |
| `windows-ab/result.json` | `windows-ab/4-A-native.json.gz` | decompressed content | 1 | `65427a661dec3315b66d1d76c44232b56712432e3d3b52d294fa61683848bd11` | `44c2a9e8706d60d2cf908d9be2566d4fcb74f23437ae1114ac5d12d097f9e6f4` |
| `windows-ab/result.json` | `windows-ab/5-A-native.json.gz` | decompressed content | 1 | `58676a237cf8a45e6099c11f64fb4e5ffba985e65b83120cdc03cc35acf3c37a` | `e9150b53efd6a006813a509bd181f73ee5e1504b099b0a755060b51e441c69c8` |
| `windows-ab/result.json` | `windows-ab/6-B-native.json.gz` | decompressed content | 1 | `32b1f1d21abf7940b710486742d4eac8772ba51a4a19b09229e8467afc9a9162` | `215bae44647f1a3d9116546b8a95fe3ae024c3786c30a05a70a600d1cbef0da3` |
| `checkpoint.json` | `app-component-manifest.json` | file | 1 | `3536871d9af8f89561dfee0127f763666a67ed94fc8dea822da8201da04c24f0` | `ee499da742997a34fd1cc5b310af387f65971b25833b334e9a6af56d9443559d` |

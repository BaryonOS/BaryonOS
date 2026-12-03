# PROVENANCE — sanitised copy of `docs/verification/sm-smp`

**Sanitised copy, not the original.** On 3 December 2026 this evidence group was sanitised in place under
the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and the
in-place exception of ADR-SANITISATION-PROCEDURE-20261202, following K's batch 2a plan
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7354051356), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7375355275)
and the guard's sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain
in the repository history at base commit `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`; the group is byte-identical on `main`
from that commit through `05c282d3baf6cc6c59963bfcfa1f668ba5283e79`, the commit this branch was cut from.

## Classification

- No binder inside the group records the SHA-256 or blob ID of a changed file.
- 6 changed `ap-bringup-*` records are bound by no file in the tree. Verification route:
  `git show 14b7a2f1:docs/verification/sm-smp/<file> | sha256sum` equals `original_sha256` in the table below.
- Reference outside the group (B's answer Q1): `docs/verification/pr325-smp-repair/evidence.json`, a receipt
  added on 14 November 2026 (`schema_version` 1, pinned by `original_pr_head` `0d47a6ee` and
  `integrated_main` `2eb7b942`, with no consumer), embeds in `original_ci.receipt.text` the original SHA-256
  of 14 changed `smp-rendezvous-*` records. It is a dated historical record under lesson 4 of the ADR and
  stays unchanged. Its 14 old values are listed below; each verifies with
  `git show 14b7a2f1:docs/verification/sm-smp/<file> | sha256sum`. A search of `main` for the full SHA-256 and the git
  blob ID of every changed file found nothing else.
- No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- Not signed. Regeneration was not used: the group is bound to its historical sources and run environment, so a rerun on current `main` would be new evidence, not a replacement.

## What changed

- Local account paths: the Linux home directory of the account became `<home>` (156); the GitHub user name inside a local directory segment became `<user>` where a further path segment follows it (115).
- No binder inside the group records a hash of a changed file, so no hash was re-hashed. No other byte changed.
- Not changed, by decision: the public GitHub user name on its own as a historical branch name in 24 `branch` fields. Under the project-owner decision of 2 December 2026 (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346119685) and B's answer Q4 the bare public handle is not a finding; no home path, account name or host name remains beside it.

## Values recorded in `pr325-smp-repair/evidence.json` (14)

| File | Recorded SHA-256 (original) |
|---|---|
| `smp-rendezvous-20261103T170716Z.json` | `51535d4e731de85e92b809f253084bb42a6a049725cf12cff07218a9346d2a94` |
| `smp-rendezvous-20261103T174143Z.json` | `bee721fc6f6ada5e1bd615987b3ecf46d62c5ff6c86927eb31c64f2b2f94570b` |
| `smp-rendezvous-20261103T174621Z.json` | `cf29c526fe84f01d9a272c8ab040b9534db6c2e4cacc6a6670b280038475730c` |
| `smp-rendezvous-20261103T174940Z.json` | `a47979de3c50de99bd1e7b371fd8b9cf604be1e7417eea39694cab2de58e071a` |
| `smp-rendezvous-20261103T180507Z.json` | `8f6a22682a7f75375a3fc198c2ede4fb30014ae73fff09599e88981c709b3b81` |
| `smp-rendezvous-20261103T181747Z.json` | `821079968078f2b20c5730579b250b2579c4be0a7dc6de93c734f234d39d292e` |
| `smp-rendezvous-20261103T182444Z.json` | `95babb515ec95b0746125a4959d1927a3200e9b6c0ea59ca569f349234182eb8` |
| `smp-rendezvous-20261103T182805Z.json` | `3cffef970d111bc5330379c485228b62c6ca3e011b4812c78733f9ff4d974ed7` |
| `smp-rendezvous-20261103T183655Z.json` | `421920d2cc33220dc76700340ef11c5284970bbbc1bd3c9514d4cf27955b0b59` |
| `smp-rendezvous-20261103T185030Z.json` | `57c9e3743730c1c071eb6ef18afbc1aac1a8d562c517eef1638cf73b8025740d` |
| `smp-rendezvous-20261103T190216Z.json` | `ae811a2eec9adaa59632c05f027c52ed959447cf5715f8571cf110d8d802abe0` |
| `smp-rendezvous-20261103T191954Z.json` | `53d772e370e4e879f64a5063528e9ee2aa378f8ce69dd2e54ae0519fc74179d0` |
| `smp-rendezvous-20261103T201146Z.json` | `fe615171e5c3000fedaee8347fa34380626f1b62b5408c6272455ea4d09521d0` |
| `smp-rendezvous-20261111T122007Z.json` | `839777e7520b09a943e83fb3cf4a817a93a04a5b5f0d2211801523fffcf6e190` |

## Tool

Tool R is `docs/verification/gui-idle-20261102/sanitise_paths.py` on `main` (git blob `1ea611420602895d76519dddaba3f90485a579c8`, reviewed on #699). It works recursively on its own
directory, so a byte-identical copy was written from that blob with `git show`, checked with
`git hash-object`, run once in this group root and removed before staging; this group holds no copy of it.
It refuses to run when `provenance.json` exists, so a rerun cannot replace this record.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I -B sanitise_paths.py <base-commit>`, run once on
the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. `provenance.json` is the machine-readable form of this record, including every binder entry with
its old and new value.

## Files (20)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `ap-bringup-20261103T163011Z.json` | paths | `9c64492b40ba61345c4eb70de23314c72804e499322391abf96a1662acd38af5` | `87495fdb3c3d93b7674886e362e9f200b1648ce6e84a26e033fa38e8795d71f2` |
| `ap-bringup-20261103T163304Z.json` | paths | `050bd23a6727dd53904d479770cdb3307512b2026cd1e8dd5e13357973569593` | `8a193f6c074e9a6f310e52f160650eb98946e893d360412435f19d1ecdb6cd0c` |
| `ap-bringup-20261103T163336Z.json` | paths | `04bbcf56aa6452306f84ddd2dc78d20ca9b1d2dfc7d87df4721c688f98b4c79f` | `bdb9dd047bd7bb7076f6a2f842c58b3f9d9bc48176050c72ec64270c77cbd2ea` |
| `ap-bringup-20261103T163517Z.json` | paths | `2b8c9c3f7a9496e35a26404023840ba4a3427f7e39f9e52fb5899fbff176b947` | `cb52ce86133e45d8a55198ea0f2d5c040b38e3c195741c71e63220f781fd5114` |
| `ap-bringup-20261103T165544Z.json` | paths | `bf7111e75ac027d0efd770a20f6e3ad51ccfd579812acb538f447bc71d146d5b` | `ed6e23ae72ae6d8a068233d54ec5c6ee33366f2891cec3ee2b1524d34b59a0cd` |
| `ap-bringup-20261103T165905Z.json` | paths | `c03d8ffee55a3314c46b050ce40ea341c003008bbb4737f1ed360757216dd4fd` | `4255b301f90c8bebd3ff0ef28866b65db635281776765cc5732a5675131f76b2` |
| `smp-rendezvous-20261103T170716Z.json` | paths | `51535d4e731de85e92b809f253084bb42a6a049725cf12cff07218a9346d2a94` | `a5ff6978198efb8f4c9141f35d4249e8523cca6a2da9b9a065f5267206132f33` |
| `smp-rendezvous-20261103T174143Z.json` | paths | `bee721fc6f6ada5e1bd615987b3ecf46d62c5ff6c86927eb31c64f2b2f94570b` | `6ac4c990715a795c8b1cc7b61f639da625a5aca2bdc1647893312a4d78163697` |
| `smp-rendezvous-20261103T174621Z.json` | paths | `cf29c526fe84f01d9a272c8ab040b9534db6c2e4cacc6a6670b280038475730c` | `9c763d894e66a2154839b7cd51396a6cdd87bf7b6249498d51d292a476a26d51` |
| `smp-rendezvous-20261103T174940Z.json` | paths | `a47979de3c50de99bd1e7b371fd8b9cf604be1e7417eea39694cab2de58e071a` | `9f485728d42fadde80d45859ad9d9aadd366617dd6c8170bd875b6c2e461aa7b` |
| `smp-rendezvous-20261103T180507Z.json` | paths | `8f6a22682a7f75375a3fc198c2ede4fb30014ae73fff09599e88981c709b3b81` | `9281dcd49bf0d869978763f809a986e4aa2b2dad441f8c8ffd795d350f3fef3d` |
| `smp-rendezvous-20261103T181747Z.json` | paths | `821079968078f2b20c5730579b250b2579c4be0a7dc6de93c734f234d39d292e` | `92860467b0ffc12778841b48f3c90502089ce46db96d8a8366d11ad02cfd7d73` |
| `smp-rendezvous-20261103T182444Z.json` | paths | `95babb515ec95b0746125a4959d1927a3200e9b6c0ea59ca569f349234182eb8` | `c9c13973994d7019395a57cd506933f5cc177d9bf6a7cf05b575b3ef36379159` |
| `smp-rendezvous-20261103T182805Z.json` | paths | `3cffef970d111bc5330379c485228b62c6ca3e011b4812c78733f9ff4d974ed7` | `e2bc3bdb2969fd8517832a283f91ae7589f648dffc5b74f98012a473c01cea8f` |
| `smp-rendezvous-20261103T183655Z.json` | paths | `421920d2cc33220dc76700340ef11c5284970bbbc1bd3c9514d4cf27955b0b59` | `e4ea99e2febaf64c70b2a3589af66c5494053b61913f5764892b26fb8384f017` |
| `smp-rendezvous-20261103T185030Z.json` | paths | `57c9e3743730c1c071eb6ef18afbc1aac1a8d562c517eef1638cf73b8025740d` | `dd2c9b7072f636b12dabb926987775b1146cdd131fc8ef0aa98b6f23f8941c5f` |
| `smp-rendezvous-20261103T190216Z.json` | paths | `ae811a2eec9adaa59632c05f027c52ed959447cf5715f8571cf110d8d802abe0` | `4b980dbb8e00a21cfc5498c268cf95911c2a715718759bf5685c14d0e8309747` |
| `smp-rendezvous-20261103T191954Z.json` | paths | `53d772e370e4e879f64a5063528e9ee2aa378f8ce69dd2e54ae0519fc74179d0` | `74731c8c6fdc65cea1842c1d39f2df27b1fa8f3f6132eb1d5ed514eafbacbc96` |
| `smp-rendezvous-20261103T201146Z.json` | paths | `fe615171e5c3000fedaee8347fa34380626f1b62b5408c6272455ea4d09521d0` | `59478a614d862b7e2973bc3bb4d22ed8831b767c3609199545f095bf1aaaec19` |
| `smp-rendezvous-20261111T122007Z.json` | paths | `839777e7520b09a943e83fb3cf4a817a93a04a5b5f0d2211801523fffcf6e190` | `ddd6af0fe2f55decdce655569ff5d8c2a591709ab343833be02da5ce5f647e94` |

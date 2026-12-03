# PROVENANCE — sanitised copy of `services/net-tls/verification`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the route of K's sanitisation plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845) and B's
pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671), applied to this group,
and the guard's sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain in the
repository history at `770e91122bb2fa47ce4438ec4153a978ee09d9cf`.

## Classification

- Hash-bound. The binders are `SHA256SUMS` (11 changed entries) and `ci-only/SHA256SUMS` (8 changed entries).
  Neither lists itself, and no other file in the group records the SHA-256 of a changed file.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain; the N03
  criterion cites net-tls source files only.
- References outside the group: a search of `main` at the base commit for the full original SHA-256 and the
  git blob id of every changed file, including both `SHA256SUMS` files, found none.
- Regeneration was not used. The root runs are bound to source `7af60df90468e47e2c551022b799bed37ea55b96`
  and the `ci-only/` runs to source `1b3c279de491f2fc0000b5c225eb70c2a704ea46`, both recorded in October 2026;
  `tests-c291-red.txt` is a recorded red regression run. A rerun would produce new measurements in a new
  environment: new evidence, not a replacement. No criterion depends on a rerun verdict.
- Files without a home path are unchanged, including `ci-only/README.md`.

## What changed

- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user name inside
  a local directory name became `<user>` where a further path segment follows it.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file
  was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless
  every binder entry holds the final hash and no earlier hash remains. No other byte changed.
- No occurrence of the public GitHub user name remains in the group after the run.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the
unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`: the tool
reviewed on #699 (`docs/verification/gui-idle-20261102/sanitise_paths.py` on that pull request), kept as one
copy at `docs/verification/full-release-ipc-drop-system/sanitise_paths.py` (added by pull request #714). It works
on its own directory, so a byte-identical copy was placed in this group root for its single run and removed
afterwards. It refuses to run when `provenance.json` exists. `provenance.json` is the machine-readable form
of this record, including every binder entry with its old and new value.

## Files (21)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `07138c9a2f29eb5a6435a068ad6ebe92503997ee259c344afca23fc161e86d1b` | `61e7b42d09927d9e931752c771507a31d4fc354a7616e790a6cbd9574466c3b5` |
| `ci-only/SHA256SUMS` | re-hashed binder | `91cfe707d7996cfd72e14f1e38b311d70964a64ead29c0449c3d0f8b53bbbc67` | `5b6dee777085485661c9593f6007c7ca2702a71d6575ee1f258cde0de3299d61` |
| `ci-only/gates.json` | paths | `d227e6f5d20e1f3ece7cc440da2fbd1591f41ca322ea700f5b728c94d9b87b53` | `173eb0cd1c0b25376c4522da7d7045b25084c812e85c051392db73e830f36d94` |
| `ci-only/tls-clippy.json` | paths | `3d96ba63c015ae0bdf6f6837c14caf9b5d3bc2290afa461ffae8f5987c4a36bf` | `16eab71f67bbcda1d337ed1c70ddb47a9278fec057cf94cfbef8131362e4f898` |
| `ci-only/tls-clippy.stderr.txt` | paths | `e3906fbf8ffd94e6c8c965d3e9ebe00c8539dbedf5c8a3e133dd5fcd6c9b2cee` | `e4525c5d5fe00e900403a4483510492c24af40d60a46d8f74da36b9a876856dd` |
| `ci-only/tls-fmt.json` | paths | `8d12d1797d502ac3397991fa00a47fda1c1214a61d75d9afb73fd4283eb3d2f1` | `0946181602d9bb0385bd5b83dd39133fcc8a81abfd0d5630e680f0e473a5c565` |
| `ci-only/tls-none.json` | paths | `78584fdb20fb373822fef1bc69cd9f61dbbf90f0b62690181d21ddffea7a4fb8` | `621b0b28c62f6f96b4228dc54af07a606533409a12e992509e353a39db49628a` |
| `ci-only/tls-none.stderr.txt` | paths | `aee8f48b7b209a087e8aa41b49ffdabc1344fb4313e859c617eb5bbed23d4850` | `03e8266932412c6a48353121564ac80f09ff6a4fc141d260344b6067e92319e2` |
| `ci-only/tls-test.json` | paths | `3ea71283932c1c2257baf83a021f50c7d1b119c12d3d46eb78c7f087b75a1de3` | `a31d5701751d6d39943a831905c127cccf7d7baa8f7e7bd570c2abb4f568780f` |
| `ci-only/tls-test.stderr.txt` | paths | `5a56de2123bdf88ab0b0bb458fd682ad59570b654e47eac15d334cbb14ce0e74` | `2bdb3bfe1951c9cfd5699b3c1a5bf6077c3a9ba3e6e20435c085e995a815ff82` |
| `diagnostic-log.txt` | paths | `a27d4f08b6ba2df5597ef42b9a8b6c979edc55ddd7c497108bc271e82774fb25` | `a5ec3ff75dfa1820f4c0d7d9482a7b6faa82e93271d20914b9001a41e2b73342` |
| `diagnostic-result.json` | paths | `bf053748b42c2d9cb72b89b8c2445fc91d130ea15f9a86b97c502883e7615ecf` | `b0310b1f5402a3fa80e137876e0827cc2a178974f9c758ad3cfde640fa5aceee` |
| `feature-tree.txt` | paths | `9a0c69e7d9f3161b71730b47a1f0193554ff90969c390ad3a296c8344228b7c6` | `3ca60e0137314a07bcbaa4a8c7d8ff3b77f5699cc0ed027a02493fba2b220c57` |
| `native-gate-log.txt` | paths | `b015b8ec2cfc0cd7f1542d3120524177af8a0ae2b17ca9c0cf625db0852fa66a` | `da9d10e16e80adc3cec222e622f2331f8ab9238f59c90b21f109061f71a38a8d` |
| `native-gate.json` | paths | `835d3f19737498477d6976f981800343c1d1be756894bc464110793e937d4d44` | `8a53c1b9ab448fee448f8bed44f355e24ee0a2ff91337e0e7a91e251b78a111a` |
| `none-7af60df.txt` | paths | `2c5d9dd9b3332ff4dcb5af5e7ee204d6bcce84c6437e2826c47adf0611962c1c` | `6a082d5d11a6d5135cc5c1748dea7514d9b03d485ff7689ab22a77cedf52495f` |
| `normal-result.json` | paths | `49d5d96d0ec7a395fac95197c85376c5ab01f2c2ac12c3ded413f39160a14394` | `32c716272f4d64a66699c8bb8079f35335c54607e951bae53b73135cb093bc3f` |
| `tcp-host-2.stderr.txt` | paths | `ce405809272b733b6a8eab7bf0cfb71a63d6667c2daeab36792c3fc0c7283adb` | `7d51cd3e97e6f2d769f6877f6fc933c22c906bf61a79674eb06aebe45910d308` |
| `tcp-host-3.stderr.txt` | paths | `5be59d75c57e21da75859d57eabfd8845a6a71072fc8d7ddddfb3e4c156cef4f` | `d17ebaa78dd3cb6616c63b86d18a79975873926ba3ee02b9b24c7a353a20504f` |
| `tcp-host-4.stderr.txt` | paths | `0291fe93ddbd485a7b4dec805f5b084f0eb1fe95391742e7af4f6df7486cc848` | `9d9bd982c7156f06bca782ef7ea2c92467004386b1aba13c768d00a269d90d04` |
| `tests-c291-red.txt` | paths | `77d6aa61c6ea8101786118a9a3e9b0c2faa46484fa2e5a35c8a083824b1446c8` | `1598a97ce3253278606d8d37f2bf6b8173ad369166483606995809cf14d63248` |

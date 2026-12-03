# PROVENANCE — sanitised copy of `services/net-broker/verification`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the route of K's sanitisation plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845) and B's
pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671), applied to this group,
and B's protected-path review on the pull request that introduced this file. The original bytes remain in the
repository history at `6985dcb07a562acf2b6ebaf21a673bab6ae39881`.

## Classification

- Hash-bound. The binders are `SHA256SUMS` (6 changed entries) and `egress/SHA256SUMS` (11 changed entries).
  Neither lists itself, and no other file in the group records the SHA-256 of a changed file.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain.
- References outside the group: a search of `main` at the base commit for the full original SHA-256 and the
  git blob id of every changed file, including both `SHA256SUMS` files, found none.
- Regeneration was not used. The root runs are bound to source `1a14890506ad62a71853119a8504b0a184df8a9b`
  and the `egress/` runs to source `f9b59884d7acb6b56537838969a04cd5b5e52b77`, both recorded on 30 October 2026
  with measured durations and a bare-metal rlib SHA-256; the red regression log in `egress/` ran on the
  production source `0962d025fb3638d41b600dfe44ecab00ef8dde72` with a test patch. A rerun would produce new
  measurements in a new environment: new evidence, not a replacement. No criterion depends on a rerun verdict.
- `README.md` is unchanged: it holds no home path.

## What changed

- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user name inside
  a local directory name became `<user>` where a further path segment follows it.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file
  was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless
  every binder entry holds the final hash and no earlier hash remains. No other byte changed.
- Not changed, by decision: the public GitHub user name alone, in the historical branch name (`gates.json`,
  `README.md`) and as the last segment of the recorded worktree directory name. Under the project-owner
  decision of 2 December 2026 (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346119685) the
  public handle on its own is not a finding; no home path, account name or host name remains beside it.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the
unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`: the tool
reviewed on #699 (`docs/verification/gui-idle-20261102/sanitise_paths.py` on that pull request), kept as one
copy at `docs/verification/full-release-ipc-drop-system/sanitise_paths.py` (added by pull request #714). It works
on its own directory, so a byte-identical copy was placed in this group root for its single run and removed
afterwards. It refuses to run when `provenance.json` exists. `provenance.json` is the machine-readable form
of this record, including every binder entry with its old and new value.

## Files (19)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `bbf158a5deb85150babcfd4bf11407c567cc4cb93514bcc6c263565b15a319db` | `6ab3d85de3e62907d0d957bb237036971f3449ef0cc2596581ff174b4736a7bd` |
| `broker-clippy.txt` | paths | `1f967325b22d78f1400dbfa87e9ad249c20e9ff75fa9f9cc3fbff127ceb22bdb` | `1c9dcc202d53f3225ff9a8f255bb4b3c8158138d72290fd45c2a3c68fbdca9e7` |
| `broker-none.txt` | paths | `9301e845c1dc2f77324d5e921f5ad3cd31e15d1f3cb3bf793c171f33946f3956` | `76e5eac812b76dce9ad64ce991adc1104a47ffe53e6cb7f0aeb0e30de5213e7e` |
| `conversation-host.txt` | paths | `4160ec7059626095c17b1c12a062039d891ac0d8ea82347130c6fb5442ad452b` | `68c46c7e1e8c71630a0b248dd6b66886fce4fac89985344518d0c9a8f8b2a198` |
| `egress/SHA256SUMS` | re-hashed binder | `4af46201a3c317c39c644b9cc0e57cf93e20edb21ef8a7c3df4459db01f2d874` | `9fd81823b648273ecc0109b223d1fc3b04d61d62b2bd9a0bdf2e91b26a74a8a7` |
| `egress/egress-regression-red.txt` | paths | `16727c528e85ef1b7370228711525b2a4d8f8e3e40af435e716c8f99ff5be8b7` | `af1e1de11f4a61e7a3e7f2aa93edaba211d9313a7ca7d62dc31b797d5ab86602` |
| `egress/gates.json` | paths | `00161bdd406e0078c1d40878f208db2fc85fef2b9300f6b35704234664145dc3` | `78735da9b51c88b0b5888829c1a9ee97aabf162a70ddab56a9779849e423b00e` |
| `egress/net-broker-clippy.json` | paths | `e4a25b83dabc2495a596a8f50f9faa5aac926217b2329104dbf6072e67ab2f2d` | `353cc1890b88e90b621dc1fb77173cde9cc40c9c2fbb9c4fdf41ed62503bbcda` |
| `egress/net-broker-clippy.stderr.txt` | paths | `6eedf3fe9eda03b14a5e983c1ac4159356fd97c274e344b41559956576286290` | `dcfe2b65e1fe63594db0a5a0b0c09303459e4bdc41a8706378e534bd33bdac39` |
| `egress/net-broker-fmt.json` | paths | `83da00c9c9895e41112e859249bdc879dc679bd2bf910383e8c79020bf29e4a3` | `b700f0c551b8ea583a3d5358bcb8875e98ba2b0a914d6db725f8afc177d1d215` |
| `egress/net-broker-none.json` | paths | `8eccdc638855ef818b2203fe0f9084103c3bad89eb83be76010b0a6e4d067526` | `2b6c0dec651984f4173538b206e38d2088074ac8f8d1a578b0aaedde062c671d` |
| `egress/net-broker-none.stderr.txt` | paths | `678d7611e0a8ece675645a4c5dd32547b23bbe57e4fbc5c8886d4e7a4110ad67` | `417ddae302acebd4c46b9e894f570851e37e553710d2bfd3b2d5ac0e4b25f0a3` |
| `egress/net-broker-test.json` | paths | `9afabe6c67427fe30a80811721d2555bd0a756e31bc740d75eeac318e3340244` | `c2862d64020172aad04b5ab6777abfc25dca8fc83404a430e949ecbc03318ae1` |
| `egress/net-stack-clippy.json` | paths | `1e782ddcfb9886c93961e533dbcf25edde27b3a34dae94cf81900a2566db7988` | `e54e67a035e664a097e4bb07cf1633258f2cbfe52497a25ac5199873603b9754` |
| `egress/net-stack-fmt.json` | paths | `3728133dad8455f5ea899a4d6fe9628e739676c783fdb7a63e11e94f1ac1af17` | `faf7f24c55993a23b0773a5b88917e0beace2859fa70563ca9fb15792975ab16` |
| `egress/net-stack-test.json` | paths | `c6d9c7ed5e21be55b96c42b05106989e1f8d9dca0e498ebfab0158ec5e285f76` | `499fbfcbf80857edbd3193e29bc5fd21ea7760475e2a84c2004f0509c42d96f7` |
| `gates.json` | paths | `296f1eacc33d3c7ff4bcca923f5cc7e9ca1300b9bcb7cfc04768f753bde9ef2f` | `328ddb3bef02bd4f6457d300eaa60f8c9c28612e67b5432285976af415c6d7cb` |
| `stack-clippy.txt` | paths | `e77a189f56c5d3b8d088fd22ad1349ca3884e87e3d1cfc27180a320433016f32` | `fa2a00ce6368775143a0da37489b18c43b624860c4909a2ac38a7fe4c197399b` |
| `stack-host.txt` | paths | `a3561c2cc4e051dca0fd274bca3e33f97b816cb4de951d2c1d5495c2f2c7b2d0` | `440f3fa490e872915dad2e6e61956c4f81146f69831b8d4aa7a2e146b9d12b05` |

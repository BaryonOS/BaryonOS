# PROVENANCE — sanitised files in `r02-compositor-turn-ab-20261126`

**Sanitised copy, not the original.** On 2 December 2026 the files below were sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
with B's protected-path review on #675. Regeneration is not possible: the files belong to
completed local KVM runs or are the scripts that drove them.

- Changed bytes: local directory paths only. Records use the placeholder `<checkout>/`;
  scripts read their locations from required environment variables (`R02_SCRATCH`,
  `R02_WORKTREES`, `R02_OUTPUT_DIR`) and carry a one-line header saying so. The stubbed
  path test, if listed, sets those variables instead of a fake home directory.
- Unchanged: every measured value, hash, exit code, marker and result line.
- The original bytes remain in the repository history at `6d1cfe01424cfb7a01b22c08b3ee8dfec2d5ded1`; their SHA-256 is
  recorded below. No file here is listed in an R hash manifest, so no manifest changed.

| File | Kind | SHA-256 of original at base | SHA-256 of sanitised copy |
|---|---|---|---|
| `ab5.sh` | script | `65cc5200c95a0b279d1bdb4f3380df630315627b1fa6487d9ed18d3c1521b0db` | `22d41067ce7dc91da682d26a96c5fa7089253ac9d9c901e2488939c7a09dfb3b` |
| `ab6.sh` | script | `8e0d275080886af2cf651625dbc9fb79bed56f80ced83b55d07d454b855b60bf` | `1bc384ad2b65415e9a6b0bcbe595a6d6d7d8e9bdd5633000a38f6d87ad2348af` |
| `meta-ws.txt` | record | `3ed83e0b5b0a5b5c957cc89404f9f74d063fbe4e2f0178f440801e5a6b79a9e4` | `96366ca03956a5682acc925f5b7a232992510af8e5032fde24d1f4f19ead8bf3` |
| `summary.txt` | record | `3a7ea38a62388517155623aa418d683fde86d45c0ff5018b81a783c645bd5939` | `1fba4631a5d6608e7a7c9180e9f7dce97fda25c4fb1cc602fe6aebc8f1f61488` |

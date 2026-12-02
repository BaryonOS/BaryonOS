# PROVENANCE — sanitised files in `r02-sur1-ipc-wait-20261127`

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
| `ab7.sh` | script | `2d75fc62d4b27b42372ef499ea93d3ee3c340164849a41ace13b3f38d50ce5a9` | `c09bda253fe1d34b4e541f312074ccc05f4a913e1d9f0d5948ea0a6b04fdefe6` |
| `native-recover.sh` | script | `89e90cbe0f633e162e15ed8987711a3696d8ca0e638a89816d57477131149621` | `ce3e603070e433fd962514fb8d0b7d0c500864ee84e71d51fc700fb7ea9c31e4` |
| `native.sh` | script | `32ee604040f474c802f0ff5b2c31643a5ab1080bf3df2ae3c10c78f166ccad4a` | `61f9997597d6fcf9daeae99776dc4c26c8588ef9760742b4055285d7baa477cd` |

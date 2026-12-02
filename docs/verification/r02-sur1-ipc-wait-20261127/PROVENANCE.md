# PROVENANCE — sanitised files in `r02-sur1-ipc-wait-20261127`

**Sanitised copy, not the original.** On 2 December 2026 the files below were sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
with B's protected-path review on #675. Regeneration is not possible: the files belong to
completed local KVM runs or are the scripts that drove them.

- Changed bytes: local directory paths only. Records use the placeholder `<checkout>/`;
  scripts read their locations from required environment variables (`R02_SCRATCH`,
  `R02_WORKTREES`, `R02_OUTPUT_DIR`) and carry a one-line header saying so. The stubbed
  path test, if listed, sets those variables instead of a fake home directory.
- Review follow-up (#675): each script also has one guard line that refuses a relative
  location variable (and, where the script expands paths unquoted, whitespace) before it
  creates or changes anything; one unguarded `cd` exits on failure.
- Unchanged: every measured value, hash, exit code, marker and result line.
- The original bytes remain in the repository history at `6d1cfe01424cfb7a01b22c08b3ee8dfec2d5ded1`; their SHA-256 is
  recorded below. No file here is listed in an R hash manifest, so no manifest changed.

| File | Kind | SHA-256 of original at base | SHA-256 of sanitised copy |
|---|---|---|---|
| `ab7.sh` | script | `2d75fc62d4b27b42372ef499ea93d3ee3c340164849a41ace13b3f38d50ce5a9` | `e2179f81d45e9f449815ea546aa1e90fc3897c9875899fca261055a792900137` |
| `native-recover.sh` | script | `89e90cbe0f633e162e15ed8987711a3696d8ca0e638a89816d57477131149621` | `25497b65aabf20f843fd2d7c06ed72e32c06f6dc62603c492030d6c5f2bb30af` |
| `native.sh` | script | `32ee604040f474c802f0ff5b2c31643a5ab1080bf3df2ae3c10c78f166ccad4a` | `c34926dff724c730c6ce8912927787b22c5d984ae21f6eebceaa58abb427bbe9` |

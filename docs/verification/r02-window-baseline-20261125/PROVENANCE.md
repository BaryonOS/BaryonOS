# PROVENANCE — sanitised files in `r02-window-baseline-20261125`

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
| `baseline.sh` | script | `95d9f78fbd0a479274e66a115fd136ce9b7b87ae59bf4e0a80d20e9696608de2` | `f71622c75af743a78b6aa2f91e457511b568d317ffaaa90f3c45625e09a71c5a` |

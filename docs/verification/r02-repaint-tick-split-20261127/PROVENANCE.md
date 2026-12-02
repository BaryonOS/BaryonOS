# PROVENANCE — sanitised files in `r02-repaint-tick-split-20261127`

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
| `analyze.py` | script | `043c98ecfbe35560a164c21eabb741811d72bb8a7810489e02a655e8f2e94b74` | `7a19d5b3f870c41abc98cf5c08f02e4f6f1bd7aaa9decddb0e3cec2261382ccb` |
| `run.sh` | script | `9701da63b982e9e835ad849d24d93920542a12c87413c502eec44033004e2475` | `3eb5895bba02b0010b26ae7554655179ba2b0b1fe0ab4a431864ff0a0c92808d` |

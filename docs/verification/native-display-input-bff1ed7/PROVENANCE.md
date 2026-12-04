# PROVENANCE — sanitised copy of `native-display-input-bff1ed7`

**Sanitised copy, not the original.** On 2 December 2026 the files listed below were sanitised under the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293), subject to B's protected-path review on the pull request that introduces this file. The original bytes remain in the repository history at `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`. The method is the reviewed pattern of `docs/verification/gui-idle-20261102/sanitise_paths.py` (#699), limited to an explicit file list.

## Classification

- Hash-bound inside the group: `SHA256SUMS` records the SHA-256 of the evidence files here (paths relative to this directory). `build-report.json` and `native-result.json` are byte-identical, before and after sanitisation, so one hash covers both lines: `provenance.json` records that as one binder entry with `entries: 2`.
- References outside the group: None found: a search of `main` for the full SHA-256 and the git blob id of every changed file (case-insensitive) finds them only in this group's `SHA256SUMS`.
- Not signed. Not cited in `docs/progress.json`. No automated gate reads this group.
- Regeneration is not possible: the evidence was added to the repository on 30 October 2026 from runs on local machines that the isolation decision excludes from new evidence runs.
- Pre-existing and unchanged: `SHA256SUMS` lists `build.log` and `native-run.log`, which are not in the repository; `sha256sum -c` reports them as missing before and after this change.

## What changed

- Local account paths: the Linux home directory and the Windows profile directory of the account (including the WSL mount form `/mnt/<drive>/Users/…`, a rule added to #699's drive-letter form) became `<home>`; the GitHub user name inside a local directory name became `<user>`.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file was replaced by its final hash, repeated until stable. A self-check before any write fails the run unless every binder entry holds the final hash of its target, no earlier hash remains and only the listed files and binders changed. No other byte, line or field changed (independent check: the same substitutions applied with a separate tool to the base files give identical bytes; line counts unchanged).

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the repository. The script refuses to run when `provenance.json` exists, so a rerun cannot replace this record. `provenance.json` is the machine-readable form of this record.

## Files (3)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `4116a9fdf53ff3d581bc0992176521fec7b813119adec57032dd99abc0a00a1e` | `ca4875417c7a3b88d6e27c0a769332b55426da223fb835685cd81639f3da4bcf` |
| `build-report.json` | paths | `f61c0528ce63f50c0ae4a3a053a0f0557866336f6c8adc14e6709779d5592bec` | `d46939f1a98da7448b1ad845a8ee802589d969902bdac0c7390154f68cb3b73f` |
| `native-result.json` | paths | `f61c0528ce63f50c0ae4a3a053a0f0557866336f6c8adc14e6709779d5592bec` | `d46939f1a98da7448b1ad845a8ee802589d969902bdac0c7390154f68cb3b73f` |

## Binder entries (1)

| Binder | Binds | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|
| `SHA256SUMS` | `native-result.json` | 2 | `f61c0528ce63f50c0ae4a3a053a0f0557866336f6c8adc14e6709779d5592bec` | `d46939f1a98da7448b1ad845a8ee802589d969902bdac0c7390154f68cb3b73f` |

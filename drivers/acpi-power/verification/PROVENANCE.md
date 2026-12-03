# PROVENANCE — sanitised copy of `drivers/acpi-power/verification`

**Sanitised copy, not the original.** On 2 December 2026 the files listed below were sanitised under the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293), subject to B's protected-path review on the pull request that introduces this file. The original bytes remain in the repository history at `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`. The method is the reviewed pattern of `docs/verification/gui-idle-20261102/sanitise_paths.py` (#699), limited to an explicit file list.

## Classification

- Hash-bound inside the group: `SHA256SUMS` records SHA-256 values with paths relative to the repository root; besides the evidence files here it lists driver sources, `Cargo.lock` and a build output. Only the lines of the eight changed files changed.
- References outside the group: Five issue274 inventories record the git blob id or SHA-256 of `README.md` at their own commits: `docs/verification/issue274-archive-entrypoints-20261118/coverage.json`, `docs/verification/issue274-combined-language-20261118/collector.json` and `coverage.json`, `docs/verification/issue274-hardened-integrity-20261118/output/coverage.json` and `docs/verification/issue274-language-coverage-20261118/coverage.json`. They describe those commits, not the current file, and are not changed here; each keeps citing the original, which stays verifiable at the base commit through the table below. No other reference was found (search of `main` for the full SHA-256 and git blob id of every changed file, case-insensitive).
- Not signed. Not cited in `docs/progress.json`; cited by path in `docs/verification/h05-acpi-s5/README.md` (H05, open). No automated gate reads this directory.
- Regeneration is not possible: the evidence was added to the repository on 30 October 2026 from runs on local machines that the isolation decision excludes from new evidence runs.
- Pre-existing and unchanged: the `SHA256SUMS` lines for `drivers/acpi-power/README.md` and `drivers/acpi-power/src/lib.rs` no longer match those source files, and `drivers/acpi-power/target/x86_64-unknown-none/release/libnieuw_os_acpi_power.rlib` is a build output that is not in the repository. These lines are not evidence files of this directory and are left as they were.
- `register-mask.md` in this directory is outside this change (no hash binds it) and is handled on a separate route.

## What changed

- Local account paths: the Linux home directory and the Windows profile directory of the account (including the WSL mount form `/mnt/<drive>/Users/…`, a rule added to #699's drive-letter form) became `<home>`; the GitHub user name inside a local directory name became `<user>`.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file was replaced by its final hash, repeated until stable. A self-check before any write fails the run unless every binder entry holds the final hash of its target, no earlier hash remains and only the listed files and binders changed. No other byte, line or field changed (independent check: the same substitutions applied with a separate tool to the base files give identical bytes; line counts unchanged).

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the repository. The script refuses to run when `provenance.json` exists, so a rerun cannot replace this record. `provenance.json` is the machine-readable form of this record.

## Files (9)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `README.md` | paths | `08646d6f3590c72cca2105a6c8892a831229e068cab7c59f3ce099ee18c3b1a3` | `9e56374ac9099b77b219eed7b5bb8f82996025c710a8d677ac48e7d109d27806` |
| `SHA256SUMS` | re-hashed binder | `4cae641138c9ec7a791609a954dacb381e8572c8951b35c05e4b337745fcba81` | `27399277dbefbc2edf9cee15c63d7023594f84a48cdb90fdbe714d8970adc973` |
| `build.log` | paths | `7b42a1c592756de7aee1775f21798d73647d384f8fc62525c983ed8180f95ff1` | `34c3a4c0543ef3ea8985476c5a493441e3e9d2e577222a1fd4d506da7579efba` |
| `clippy.log` | paths | `e6c74f22e312166e479e151028df7760b0aad91335342cf7685ddb0df91171e2` | `5ecc9e7ddc4c9b6449d5d6e6512a0975ab2976bf68a12de6a9357498fe86dcd0` |
| `qemu-firmware/qemu.stderr` | paths | `962b322ae31723e750510b39ba465d035db348accb76feffa42bd5c82f9f567b` | `e11bc6bdaad6d4a629bd923ac9c8887a6a063354121038a6177dfa1894d9109b` |
| `qemu-firmware/qmp-trace.json` | paths | `a0da589afe2d7984c3ca911473bf0d8d27ab04eb75c48f90f594fa69f53328c2` | `6f091fd7dd51ca19f374ff1aa34b40113abbd005d1395214050694fb7f9736ee` |
| `qemu-firmware/report.json` | paths | `c9cc4af2d1f5e8167900eb1a06a1c31bb95c3714959db60d4bb0ef3e52a33552` | `19f00e34671cfc14086836d2586228a864019e08603db2b485129a35af79a66c` |
| `qemu-firmware/tool-hashes.txt` | paths | `0a359b9a9f341022e4625c8120cc18acb25134501f5011420721a030934bc770` | `e5cf1ad5baa164a3e5618dd96dd5aaebfee75b46c76bb5e55456ab6ce534901d` |
| `tests.log` | paths | `3c7ad6dff1bda6dcf98c6d3f68cb945d7c56a37a76e449f406faedbe8b36d1af` | `4bf300eeff21eda0c1eeb848af85d0dd927c53edae49ddc305c4fcdeaa77d634` |

## Binder entries (8)

| Binder | Binds | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|
| `SHA256SUMS` | `README.md` | 1 | `08646d6f3590c72cca2105a6c8892a831229e068cab7c59f3ce099ee18c3b1a3` | `9e56374ac9099b77b219eed7b5bb8f82996025c710a8d677ac48e7d109d27806` |
| `SHA256SUMS` | `build.log` | 1 | `7b42a1c592756de7aee1775f21798d73647d384f8fc62525c983ed8180f95ff1` | `34c3a4c0543ef3ea8985476c5a493441e3e9d2e577222a1fd4d506da7579efba` |
| `SHA256SUMS` | `clippy.log` | 1 | `e6c74f22e312166e479e151028df7760b0aad91335342cf7685ddb0df91171e2` | `5ecc9e7ddc4c9b6449d5d6e6512a0975ab2976bf68a12de6a9357498fe86dcd0` |
| `SHA256SUMS` | `qemu-firmware/qemu.stderr` | 1 | `962b322ae31723e750510b39ba465d035db348accb76feffa42bd5c82f9f567b` | `e11bc6bdaad6d4a629bd923ac9c8887a6a063354121038a6177dfa1894d9109b` |
| `SHA256SUMS` | `qemu-firmware/qmp-trace.json` | 1 | `a0da589afe2d7984c3ca911473bf0d8d27ab04eb75c48f90f594fa69f53328c2` | `6f091fd7dd51ca19f374ff1aa34b40113abbd005d1395214050694fb7f9736ee` |
| `SHA256SUMS` | `qemu-firmware/report.json` | 1 | `c9cc4af2d1f5e8167900eb1a06a1c31bb95c3714959db60d4bb0ef3e52a33552` | `19f00e34671cfc14086836d2586228a864019e08603db2b485129a35af79a66c` |
| `SHA256SUMS` | `qemu-firmware/tool-hashes.txt` | 1 | `0a359b9a9f341022e4625c8120cc18acb25134501f5011420721a030934bc770` | `e5cf1ad5baa164a3e5618dd96dd5aaebfee75b46c76bb5e55456ab6ce534901d` |
| `SHA256SUMS` | `tests.log` | 1 | `3c7ad6dff1bda6dcf98c6d3f68cb945d7c56a37a76e449f406faedbe8b36d1af` | `4bf300eeff21eda0c1eeb848af85d0dd927c53edae49ddc305c4fcdeaa77d634` |

# J-20 package-entry provenance check

- Goal: map each of the 20 files in the selected image archive to its exact source or generation route, including byte comparison of the six Ubuntu firmware and copyright inputs and reproduction of the synthetic empty volume.
- Invariant: the selected outer and inner SHA-256 values, source commit, and 20-entry file set remain unchanged; an unresolved legal obligation remains open.
- Write set: `docs/legal/j20-package-files.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and one `docs/progress/assessments/2026-12-04-j-*.json` file.
- Acceptance commands: `python3 -B docs/verification/j-package-2026-12-04/audit_package.py SOURCE_CHECKOUT ARTIFACT_ZIP OVMF_DEB SEABIOS_DEB`; `git diff --check`; `python3 -B tools/progress.py --check`; `python3 -B tools/privacy_diff_scan.py --base origin/main --head HEAD` after commit.
- Evidence limit: entry origin and byte equality do not identify every linked crate or firmware module, prove licence compliance, or reproduce the published ZIP in a second environment.

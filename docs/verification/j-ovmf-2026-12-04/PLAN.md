# J-20 exact OVMF module listing

- Goal: capture the UEFI modules enumerated from the exact selected `OVMF_CODE.fd` bytes.
- Invariant: the artifact and firmware hashes remain those recorded in J-00; the parser's tail warning and module-to-source uncertainty remain visible.
- Write set: `docs/legal/j20-ovmf-modules.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-ovmf-modules.json`.
- Acceptance commands: `python3 -B docs/verification/j-ovmf-2026-12-04/audit_ovmf_modules.py ARTIFACT_ZIP`; wrong-artifact negative control; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: a UEFI file listing does not prove complete module-source correspondence, linked library composition, or licence compliance.

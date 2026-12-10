# J-20 OVMF module-to-source map

- Goal: map every firmware file in the exact `OVMF_CODE_4M.fd` to the edk2 source module that declares its GUID, and reconcile the result with `OvmfPkg/OvmfPkgX64.fdf`.
- Invariant: both inputs match the SHA-256 values recorded in F2; any other input fails closed. The earlier 7-Zip listing and its tail gap stay unchanged as history.
- Write set: `docs/legal/j20-ovmf-source-map.json`, this new verification directory, `docs/legal/j10-f2-ovmf-source.md`, `docs/handoffs/J/CURRENT.md` and `docs/progress/assessments/2026-12-09-j20-ovmf-source-map.json`.
- Acceptance commands: regenerate and `cmp` the committed record; wrong-firmware negative control (exit 1); `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: GUID and FDF correspondence identifies source modules, not the Debian patch series, the evaluated build options, statically linked library instances or licence compliance.

# J-20 SeaBIOS original licence texts

- Goal: preserve the unmodified GPL-3.0 and LGPL-3.0 texts from the exact SeaBIOS source packages used by the selected test image and both public QEMU APT tar assets.
- Invariant: retaining texts in J evidence does not mean they were included beside the distributed object code or that GPL-3.0 section 6 Corresponding Source availability is fulfilled.
- Write set: `docs/legal/j20-seabios-COPYING.txt`, `docs/legal/j20-seabios-COPYING.LESSER.txt`, `docs/legal/j20-seabios-original-texts.json`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j20-seabios-texts.json`.
- Acceptance commands: `python3 -B docs/verification/j-seabios-texts-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP DSC_1163 ORIG_1163 DEBIAN_1163 DSC_1170 ORIG_1170 DEBIAN_1170 --write|--check`; wrong source, artifact and source-tar negatives; JSON, progress and diff checks; privacy scan after commit.
- Evidence limit: the source trio hashes and original licence text bytes can be proved for both versions, but the selected ZIP and public tar assets have not been corrected, the source packages are not mirrored under project control, and D2 remains with the project owner.

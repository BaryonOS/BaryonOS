# R03 item 3: bundle SBOM of the selected Windows QEMU test bundle

Date: 2026-12-09 (UTC). Generator: `tools/sbom.py --bundle` at the commit that adds
this directory. Input: `NieuwOS-Testversie-Windows-QEMU.zip` from GitHub Actions
artifact 15768601508 (source `7c42143e63d06b5487a0a48542f97f59f6082bb0`), the
bundle J audited for J-20.

Command: `python3 -B tools/sbom.py --bundle <bundle ZIP> > artifact-15768601508.cdx.json`
(exit 0).

## Result

- 19 files; every entry's SHA-256 and size equal its `manifest.json` record, and
  every file has a role. No file has a model role, so the bundle ships no model.
- Firmware: `OVMF_CODE.fd` and `OVMF_VARS.template.fd`, OVMF package
  `2024.02-2ubuntu0.10`; `bios-256k.bin` (`1a9ea4f1…`) and `VGA.rom`
  (`4eecd8e7…`), SeaBIOS package `1.16.3-2`. Each names its licence notice; no
  SPDX licence is asserted before J's review.
- Tests: `python3 -B -m unittest tools.tests.test_sbom` 9/9. Three mutations
  (dropping the notice, role and hash checks) each fail `Bundle`.

## Not covered

The crates linked into `esp/kernel.elf` and `BOOTX64.EFI` (the repository SBOM is
a lockfile superset); modules and licences inside the firmware images (J review);
the QEMU binary, which the bundle does not ship; the OVMF-only reissue and its
strace open-set, which follow J's repair spec. CycloneDX schema validation was
not run.

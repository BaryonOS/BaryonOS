# B04-T3 — Hosted Secure Boot job: specification for the CI owner

Workstreams may not edit `.github/**`. Under the project owner's decision of
9 December 2026 the hosted Secure Boot job moves to the CI mandate; Specialist
B supplies this specification and performs the D2 review of the workflow
change. This document is the specification; it applies nothing.

## Job

| Item | Value |
|---|---|
| Workflow | `signed-updates.yml`, new job `b04-secure-boot-test` beside `b03-native-update`, with the same `merge-group-gate` pattern and the same triggers. Non-required at first; promotion is a CI decision. |
| Runner | `ubuntu-26.04`, standard class. `tools/run_secure_boot.py` pins the secboot CODE sha256 `33c413a0…60b6` and the snakeoil VARS sha256 `a6b8ffac…20e9` of `ovmf 2025.11-3ubuntu7.3`. `setup-qemu` installs that version only on resolute; on `ubuntu-24.04` it installs `ovmf 2024.02-2ubuntu0.10`, and the runner then exits 1 at the pin check before any case runs. |
| Packages | `setup-qemu` (QEMU `10.2.1+ds-1ubuntu3.3`, `ovmf 2025.11-3ubuntu7.3`) plus `sbsigntool` from the same pinned APT source, with its version printed in the log. `openssl` comes from the image. |
| Environment | `NOS_QEMU_MACHINE: pc-q35-8.2` (the runner appends `smm=on`). `NOS_BUILD_DIR` unset, so output goes to `build/`. |
| Timeout | `timeout-minutes: 45` (image build, three 120 s refusal cases and two boot cases of at most 900 s each). |

Steps, in order:

1. checkout with `persist-credentials: false`; `setup-python`; Rust 1.100.0
   with `x86_64-unknown-none` and `x86_64-unknown-uefi`; `setup-qemu`;
   `sbsigntool`; `python3 -B tools/preflight.py --strict`; the two
   `cargo +1.100.0 fetch --locked` lines of the B03 job;
2. `python3 -B -m unittest discover -s tools/tests -p 'test_run_secure_boot.py' -v`;
3. `python3 -B -u tools/run_secure_boot.py --case all`, without `--evidence`
   (that option only writes a new committed directory under
   `docs/verification/`). When the B03 TEST images are missing or stale, the
   runner builds them through `test_update.prepare_images` (loader feature
   `signed-boot-test`) and refuses an ESP loader that is not the recorded one;
4. the upload below, under `if: ${{ always() }}`, because a failing step 3 is
   the run whose evidence is needed:

   ```yaml
   - name: Preserve B04 secure-boot reports
     if: ${{ always() }}
     uses: ./.github/actions/preserve-evidence
     with:
       job-status: ${{ job.status }}
       full-evidence: ${{ github.event_name == 'workflow_dispatch' && inputs.full_evidence }}
       name: b04-secure-boot-reports
       path: |
         build/run/secure-boot-*/result.json
         build/run/secure-boot-*/serial.txt
         build/run/secure-boot-*/stderr.txt
   ```

## Cases and verdicts

The runner runs the five cases in this fixed order under OVMF Secure Boot
with the distribution's public snakeoil TEST store (PK, KEK and db are one
public TEST certificate).

| Case | Loader | Expected | Raw QEMU exit |
|---|---|---|---|
| `unsigned` | not signed | refused by firmware | not 33; host timeout reached |
| `signed` | signed with the snakeoil key | boots, stage `install` | 33 |
| `wrong-key` | signed with an ephemeral key not in db | refused by firmware | not 33; host timeout reached |
| `tampered` | snakeoil-signed, then one byte changed | refused by firmware | not 33; host timeout reached |
| `kernel-digest` | signed; slot-B kernel corrupted | boots, stage `bad-digest` (`BOOT:SLOT:B:REJECTED:DIGEST`, then slot A) | 33 |

- **Refusal** requires one serial line that contains all three firmware
  denial markers (`Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x1,0x0)`,
  `Access Denied`, `rejected probably by Secure Boot`), no line with a guest
  prefix (`BOOT:`, `KERNEL:`, `BOOTINFO:`, `UPDATE:`, `M1:`), the 120 s host
  timeout reached, a raw exit other than 33 and an unchanged slot store.
- **Boot** uses the B03 verdict (`run_update.evaluate`): the exact controlled
  marker sequence of the stage, no failure marker, raw exit 33 without a
  timeout, and the byte-level slot-store oracle.
- **Proof:** `secure_boot_proof` is set only when a passing refusal case ran
  with the same firmware identity (CODE, VARS template and VARS before the
  run); otherwise every report records "unproven".

Step 3 exits 0 only when all five cases pass and prints
`B04 secure-boot TEST chain: 5/5 as expected`. It exits 1 on any failed or
crashed case and on a firmware pin mismatch. Each case writes
`build/run/secure-boot-<case>-<id>/result.json` (verdict, problems, raw exit,
timeout, firmware and loader hashes, source hash), `serial.txt` and
`stderr.txt`.

## D2 review by B (exact head of the workflow PR)

- The two firmware pins and the denial markers are unchanged; a pin update
  needs its own B review.
- No key, secret or certificate is added to the repository or the workflow;
  the snakeoil material is the distribution's public TEST data.
- Actions pinned to a full commit SHA, `persist-credentials: false`,
  `permissions: contents: read`, the upload under `always()` and no
  `--evidence` in CI.

## Risks for the reviewer

- The denial string is the BdsDxe text of the pinned `ovmf` build; another
  firmware version may word it differently and fails closed.
- The snakeoil key passphrase is an assumed public value hard-coded in the
  runner (source: Debian edk2 packaging tests, not host documentation); it
  must never become a pattern for real keys.
- The Debian changelog records a correction of the enrolled snakeoil
  certificate (edk2 2025.08 series); the pinned build includes it. An older
  build would enrol a `db` that does not match the shipped key, and `signed`
  would fail closed.
- A hosted pass shows the TEST chain on hosted QEMU only. It does not accept
  B04: the release-profile chain and enrolment, key rotation and revocation,
  release provenance and an independent review remain open.

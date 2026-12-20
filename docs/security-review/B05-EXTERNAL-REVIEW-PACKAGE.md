# B05 external security review package (reviewer brief)

**Status: PREPARED, NOT SENT.** This brief is for an independent external
human reviewer. It is prepared under owner decision O5 of 2 December 2026
([ADR-HW-PRIVACY-ISOLATION-20261202](../DECISIONS.md) part A). The project
owner decides whether, when and to whom it is sent. Nothing in it is an
acceptance, a claim of security or a commitment.

Baseline: main `6d1cfe01` (2 December 2026). The reviewer pins the commit
reviewed in the report.

[Technical AI reviews](../decisions/ADR-SECURITY-REVIEW-PHASES-20261219.md)
are recorded separately. The independent human audit remains open for both
scopes and is required before public release.

**Combined package (owner decision S09-R8, 2 December 2026).** This brief is
part A. Part B covers S09 backup, recovery and data export in
[S09-REVIEW-SCOPE.md](S09-REVIEW-SCOPE.md). The parts have separate scopes,
baselines and conclusions. Either part can be quoted and reviewed alone, and
part A is not delayed for part B.

## 1. System in one page

Baryon OS is an independent operating-system research project. It does not
use an existing OS kernel. Public repository:
<https://github.com/BaryonOS/BaryonOS> (licences in `LICENSING.md`).

- **Kernel:** x86_64, Rust `no_std`, minimal assembly. Every `unsafe` block
  carries a local `// SAFETY:` comment.
- **Boot:** own UEFI loader. TEST builds add TPM 2.0 M1-HAUTH provisioning
  and verify-only experiments on disposable swtpm state. The REL-05 trial-boot
  path (loader step S6, `signed-boot-trial`) is specified but not built.
- **Isolation:** ring-3 processes with capability-based IPC (`capability-core`).
- **Drivers:** VirtIO block and network drivers through a trusted kernel
  transport (no IOMMU confinement).
- **Services:** network protocol parsers (DHCP, DNS, ARP), an ELF loader and
  a keyring service.
- **Execution:** QEMU (`pc-q35-8.2`) with OVMF, and swtpm for TPM cases.
  Physical hardware is not supported yet.
- **Contracts:** security invariants and syscall ABI in
  [KERNEL-AND-SECURITY-CONTRACT.md](../implementation/KERNEL-AND-SECURITY-CONTRACT.md);
  privacy contract in [LOCAL-PRIVACY-CONTRACT.md](../LOCAL-PRIVACY-CONTRACT.md).
- **Development:** AI agents write most code under human ownership. No human
  security audit has taken place. AI reviews do not count as one.

## 2. Scope

[scope.json](scope.json) lists, per boundary, the entry source files, tests,
evidence and the invariant to test. Entry files are starting points, not
limits: the reviewer follows the code wherever the boundary leads.

| Id | Required? | Non-comment Rust lines of the main area at `6d1cfe01` (sizing only) |
|---|---|---|
| `syscalls-usercopy` | required | `kernel/src/m2/m3.rs` 3,323; `kernel/src/m2/paging.rs` 992; `crates/kernel-core/src` 4,239 |
| `ipc-lengths` | required | shares `m3.rs` and `crates/capability-core/src` (6,543) |
| `capability-engine` | required | `crates/capability-core/src` 6,543 |
| `virtio-dma` | required | `kernel/src/m2/m3/m5.rs` 948; `drivers/virtio-blk` 829; `drivers/virtio-net` 1,781; `crates/virtio-core` 1,688 |
| `network-parsers` | required | `services/net-protocol/src` 1,724 |
| `elf-loader` | required | `crates/elf-loader-core/src` 295, plus `boot/loader/src/main.rs` |
| `keyring-recovery` | required | `services/keyring/src` 2,142 |
| `tpm-boot-path` | optional | `boot/loader/src` 2,657; `drivers/tpm-crb/src` 1,698 |
| `anchor-authority` | optional | `capability-core` `anchor_completion.rs`; `update-core` `anchor.rs` |
| `keyring-lock-relay` | optional | `kernel/src/m2/m3/system_lock.rs` 411; `sdk/examples/keyring/src` 1,280; `sdk/examples/system/src` 1,744 |

The whole kernel tree has about 63,000 non-comment lines, most of them TEST
profiles. Only the listed boundaries are in scope.

**Out of scope:** production keys and signing ceremonies (none exist), the
user interface and design system, local AI, NAS sharing, the browser
prototype, performance, and physical hardware.

## 3. Review questions

- **Syscalls and usercopy, IPC:**
  - Which serialisation, memory-map and concurrency assumptions hold in each
    built profile?
  - Do invalid lengths and pointers fail before any output, resource or queue
    mutation?
- **Capabilities:** can revoked descendants, closed objects, queued transfers
  or recycled process and slot generations regain or amplify authority?
- **VirtIO/DMA:**
  - What remains trusted in the kernel transport?
  - Which quiescence and completion assumptions protect retained buffers
    after a device failure?
- **DHCP/DNS/ARP and ELF:** is every nested length, compression pointer,
  range, alignment and destination or permission boundary checked without
  attacker-controlled allocation?
- **Keyring recovery:** are authentication, allocation/revocation merge,
  ownership, uncertainty and cold-rollback claims kept separate from checksum
  validity?
- **Optional, TPM boot path:**
  - Does the loader-phase secret stay confined to the loader phase?
  - Is PCR 13 closed before the kernel runs?
  - Do an unenrolled, cleared or foreign TPM, a squatted index and a TPM
    response of unexpected length fail closed?
- **Optional, anchor authority:** is compare-and-extend serialised per domain,
  with no blind retry, completions bound to the caller, and a per-domain
  budget?
- **Optional, LOCK and relay:**
  - Is key state torn down and scrubbed before LOCK is acknowledged?
  - Is a KEY1 operation acknowledged only after a durable commit, with no
    application able to reach the commit path?

## 4. Known residuals (do not count these as new findings, but challenge their stated bounds)

- The VirtIO transport is trusted kernel code; no IOMMU confinement exists.
- Cold rollback freshness for storage is unresolved (B02-T3). The S7 anchor
  authority is a host model only.
- REL-05 TEST loader:
  - first provisioning is unauthenticated (S3b not built);
  - the loader does not check `ownerAuth` against the stored `HAUTH`;
  - power-loss atomicity of NV writes is unverified (U22).
- The KEY1 relay keeps the external secret in Key Service memory for the
  instance lifetime (ADR-B02-KEY1-RELAY-20261123).
- The bounded machine checks (B05-T2 to T6) are bounded enumerations, not
  proofs.

The full residual lists are in the linked specifications and evidence
READMEs.

## 5. Build and run (all public, TEST only)

Toolchain: Rust `1.100.0` (`rust-toolchain.toml`), QEMU with OVMF, swtpm for
TPM cases, Python 3. Setup: [DEVELOPMENT.md](../DEVELOPMENT.md). The hosted
gates in `.github/workflows/` are the source of truth for exact commands.

```bash
python3 -B tools/preflight.py --strict
python3 -B tools/build.py
python3 -B tools/run.py --smoke
cargo +1.100.0 test --locked -p capability-core
python3 -B tools/run_tpm.py --case normal
python3 -B tools/b05_scope_check.py
```

A normal boot smoke run passes only with the real kernel markers and raw QEMU
exit 33. Other harnesses apply their own case-specific markers and exit codes:
the fail-closed loader halt cases of `run_tpm.py`, for example, pass only with
raw exit 35 and their refusal markers. Each harness creates disposable images under `$NOS_BUILD_DIR/run/`. Never attach a
host disk.

## 6. Deliverables

1. **A written report** that names:
   - the commit reviewed and the methodology;
   - per boundary, what was examined and to what depth;
   - every finding with a reproduction or code reference.
2. **A classification for each finding:**
   - **blocking:** it breaks a stated invariant of an in-scope boundary, or
     allows isolation escape, privilege or rights amplification, or secret
     disclosure, in a profile the project builds;
   - **non-blocking:** hardening, defence in depth or documentation.

   The reviewer's severity scale (for example CVSS v4) may be added.
3. **A retest** of every blocking finding after the project's fix, recorded in
   an addendum.
4. **An invariant selection:** the reviewer names the invariants that need
   stronger machine checking and the bounds that would be adequate.
5. **A publishable summary.** The project owner decides on publication after
   sanitisation under part B. The reviewer may require that the summary is
   published unedited or not at all.

These map to B05 rows 2–4 in `docs/progress.json`. The project cannot edit
findings. It may add a response next to them.

## 7. Independence and rules of engagement

- **Independence:**
  - The reviewer has no affiliation with the project and no financial or
    personal interest in the review outcome. The reviewer declares conflicts
    of interest in writing.
  - Project agents, AI tools and specialists are not reviewers.
  - The reviewer chooses the methodology and may go beyond the listed entry
    files.
- **Access:** the public repository only. Under
  ADR-HW-PRIVACY-ISOLATION-20261202 part B there is:
  - no access to private infrastructure, personal computers or networks;
  - no remote access, tunnel or SSH;
  - no exchange of raw local evidence or personal data.
- **Communication:** only with the project owner. Vulnerability details go
  through the private GitHub advisory route in [SECURITY.md](../../SECURITY.md).
  They are never published before the owner and reviewer agree on disclosure.
- **Limits:** TEST keys under `tools/update-keys/TEST-*` are public and
  QEMU-only. No production key exists or is shared.

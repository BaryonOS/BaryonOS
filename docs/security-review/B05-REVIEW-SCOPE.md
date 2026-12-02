# External security review scope (B05)

**Status: PREPARED, NOT COMMISSIONED.** Owner decision O5 of 2 December 2026
(option A; [ADR-HW-PRIVACY-ISOLATION-20261202](../DECISIONS.md) part A; record
[#667](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342147227))
directs specialist B to prepare an independent external security review and a
quote request. No reviewer is engaged, no request is sent and no money is
committed. Sending a request is external communication on the project owner's
behalf, so it needs the owner's approval first. No new trust root, escrow,
capability or security acceptance is adopted here, and no historical artefact
is rewritten or relabelled.

Baseline: main `6d1cfe01` (2 December 2026). It replaces the earlier baseline
`fac5a864`. The roadmap score is 43/100. B05 stays open until all of the
following hold:

- an external human review is performed;
- its blocking findings are resolved and retested;
- the selected invariants are machine-checked within stated bounds.

A second AI review is not a human audit.

## Documents

| Document | Purpose |
|---|---|
| [scope.json](scope.json) | Machine-readable inventory: seven required and three optional trust boundaries with source files, tests, evidence and invariants |
| [B05-EXTERNAL-REVIEW-PACKAGE.md](B05-EXTERNAL-REVIEW-PACKAGE.md) | Reviewer brief: system overview, boundaries, review questions, build and run commands, known residuals, deliverables, independence and rules of engagement |
| [B05-QUOTE-REQUEST-DRAFT.md](B05-QUOTE-REQUEST-DRAFT.md) | Draft quote request for the project owner; not sent |
| [B05-AUDIT-ROUTES.md](B05-AUDIT-ROUTES.md) | Free and low-cost audit routes (academic, open-source programmes) and their independence and quality risks |
| [B05-T4-INVARIANTS.md](B05-T4-INVARIANTS.md), [B05-T5](B05-T5-USER-ABI-INVARIANTS.md), [B05-T6](B05-T6-VIRTIO-CAPABILITY-INVARIANTS.md) | Existing bounded machine checks that the reviewer may extend or replace |

`python3 -B tools/b05_scope_check.py` rejects:

- missing or escaping paths;
- a missing required boundary;
- an unknown boundary;
- empty invariants.

A successful exit validates the inventory structure only. It does not run the
referenced tests, prove that coverage is complete or accept any result.

## Boundaries

The acceptance text names kernel, service, DMA, parser and capability
boundaries. The seven **required** boundaries cover it:

| Id | Area |
|---|---|
| `syscalls-usercopy` | System calls, user pointers and copy planning |
| `ipc-lengths` | IPC message bounds and envelope identity |
| `capability-engine` | Rights, delegation, revocation, generations, queued transfers |
| `virtio-dma` | Kernel VirtIO transport, descriptors, retained buffers |
| `network-parsers` | DHCP, DNS and ARP parsing and destination authority |
| `elf-loader` | ELF range, alignment and permission checks |
| `keyring-recovery` | Key authentication, allocation/revocation merge, cold rollback claims |

Three **optional** boundaries were added after the earlier baseline. The
project owner decides whether to include them:

| Id | Area |
|---|---|
| `tpm-boot-path` | REL-05 loader M1-HAUTH, the TPM CRB driver and PCR 13 |
| `anchor-authority` | S7 cold-freshness anchor authority (host model, #649) |
| `keyring-lock-relay` | Keyring LOCK syscall `0x92` and the KEY1 commit relay (#573, #486) |

The evidence links include contracts, host records and candidate runs. Read
their source, failures, scope and acceptance status before relying on them.
Some links do not establish what their names suggest:

- the M5 candidate does not establish DMA confinement;
- the network codec references do not establish native TLS;
- the kernel contract does not replace executed usercopy or ELF evidence.

## Limits

- TEST profiles on QEMU, OVMF and swtpm only. No production keys, signing
  ceremonies, physical TPM changes or physical hardware.
- The reviewer receives public repository access only. Under
  ADR-HW-PRIVACY-ISOLATION-20261202 part B, no private infrastructure, remote
  access, personal data or raw local evidence is shared.
- The project owner selects the reviewer, scope, budget, access and timing.
  Any broader trust boundary or evaluator change needs a separate decision.
- Earlier AI and Daybreak findings stay in their existing records; this packet
  neither reopens nor resolves them. Mandatory hosted checks remain required
  for integration.

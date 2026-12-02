# FR-R02 combined workload preregistration (draft, 2 December 2026)

**Status: DRAFT, not frozen.** Nothing in this file is binding until a freeze
commit names its UTC date and source commit. Inputs were requested from S, N and U
on [#530 issuecomment-7351454099](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351454099).
Checklist: GOLF R02 row 2 boxes 1, 2 and 4
([#667 issuecomment-7341984541](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7341984541)).

This file amends §6 of `docs/verification/r02-physical-protocol-20261202/PROTOCOL.md`
(#685, landed `bb763ff1`) by reference. The landed protocol is not edited.

## 1. Scope

The FR-R02 row of `docs/FULL-TEST-RELEASE.md` requires the following on a stable
final image:

- 100 cold starts and 24 hours of combined product use;
- exposure to memory growth, CPU and IPC pressure, full storage and network failures;
- data integrity preserved throughout;
- limits fixed in advance and never relaxed afterwards.

The profiles are VM-FR for the rehearsal, which is a regression guard, and HW-FR for
acceptance (ADR-R02-L1-BUDGETS-20261127 tier 2).

## 2. Limits (tier 1, unchanged)

No new number is introduced here. A value that is not in ADR-R02-L1-BUDGETS-20261127
is an owner candidate (section 5) until the project owner decides it.

| Cell | Tier 1 target | Operational rule |
|---|---|---|
| Endurance | 100 cold starts and 24 hours of combined product use | PROTOCOL.md §6 |
| Memory | no persistent growth after warm-up during a stable, repeated workload | PROTOCOL.md §5 (1-hour warm-up, high-water mark from the first 5 cycles) |
| Idle CPU | at most 1 % of one core, physical reference hardware only | PROTOCOL.md §5 |
| Latency and frame pacing | the tier 1 targets | PROTOCOL.md §7, classes (a) to (d) |
| Data integrity | preserved (FR-R02) | every hash check passes (PROTOCOL.md §6); the check set is open (S2) |

## 3. Cycle modules

| Module | State | Owner | Input or source |
|---|---|---|---|
| Interaction | frozen | U with R | PROTOCOL.md §7 |
| Storage: create, edit, save, reopen and hash-check one document | frozen | S with R | PROTOCOL.md §6 |
| Full storage: fill, refusal, recovery after freeing space | open; from S's answer: VM cases exist (M6e Quota/Full; S08 `full` with ENOSPC and cold recovery). Open per S: refusal copy on the final image, reproducible filling of the final image, physical evidence | S | S1, [#530 issuecomment-7351557925](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351557925) |
| Integrity observer: check set and check points, consistency across cold starts | open; from S's answer: Reference: host-oracle domain digests plus the hash chain (M6E acceptance). Existing cuts are process kills without cache loss; ACPI S5 covers orderly shutdown. Open per S: real power-cut evidence | S | S2, S3, [#530 issuecomment-7351557925](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351557925) |
| Network action per cycle | open; proposal in section 3.1 | N | N1, [#530 issuecomment-7351496068](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351496068) |
| Network failure set and injection, VM-FR and HW-FR | open; proposal in section 3.1. Open per N: native TCP reset, user-visible copy (N with U), physical injection (N with H) | N | N2, N3, [#530 issuecomment-7351496068](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351496068) |
| CPU and IPC pressure on the native window session | open | U | U1, U2 |
| Browser and download, media, app management, NAS, AI | open; later amendment | owning specialist | PROTOCOL.md §6 |

### 3.1 Network module (proposal from N's input, not frozen)

Source: N's answer on #530 (main `341b732f`). It is bounded by the owner decision of
2 December, 10:13Z, in [#529 issuecomment-7342146552](https://github.com/BaryonOS/BaryonOS/issues/529#issuecomment-7342146552).

- **Per-cycle action (VM-FR).** A DHCP lease, a DNS A resolution of the fixture name,
  and one HTTP request through the broker to a host-loopback oracle under libslirp
  (`tools/run_network_dhcp.py --case slirp`).
- **External request.** At most one external request per run, until the owner decides
  otherwise (section 5). Repeated external traffic per cycle is not covered by the
  current owner decision. The external destination (#692) is not on `main` yet.

| Failure | Expected outcome | Recovery check | VM injection | Artefact |
|---|---|---|---|---|
| DNS timeout | timeout, no cache mutation | next resolution succeeds | namespace resolver fixture | mode 8, #662 |
| Truncated or malformed DNS reply | ServerFailure, no cache mutation | next resolution succeeds | namespace resolver fixture | mode 9, #662 |
| Late or superseded DNS reply | never accepted | — | namespace resolver fixture | mode 10, #662 |
| NXDOMAIN | not-found, nothing cached as an address | — | fixture name | `--case slirp`, `--case dhcp` |
| Link down and up | withdrawal, offline state | re-lease and re-resolution | QMP `set_link` | `--case link`; libslirp uplink mode 12 (#701, draft) |
| DHCP NAK | lease refused | reacquire | synthetic peer | `--case dhcp` |
| Device reset | quarantine, no stale TX | service restored | runner case | `run_network_service.py --case device-reset` |

Open items, from N:

- Native TCP reset injection. Only host tests exist.
- The user-visible copy and state for each failure (N with U). The artefacts above prove broker and stack outcomes only.
- Physical injection on reference hardware (N with H).

## 4. Observer and records

These records follow PROTOCOL.md §5 and §6:

- end-of-cycle committed memory, per process and for the kernel frame allocator; K provides the reporting, which is still open (#685 issuecomment-7342614523);
- lost-input events, crashes and restarts;
- power, on HW-FR only;
- a hash check at the end of every cycle and at the end of the run.

All logs are local. Nothing is logged over a network.

## 5. Owner candidates (not frozen)

- Cycle length and module order (U2).
- Repeated external network traffic over the 24-hour run (N1).
- Integrity check points per cold start and at the end of the run (S2).
- The failure-injection schedule: which failure, and how often per cycle or per N cycles (N2, S1).

## 6. Freeze rule

A module is frozen in one commit before the first VM-FR rehearsal run that uses it.
A frozen module or limit is never changed after a failed run.

## 7. Not covered here

- The stable combined final image, the second half of row 2 box 1. It does not exist yet, so this preregistration closes that box only partly.
- The physical run (row 2 box 3), which is an owner lever.
- Acceptance of any criterion: a preregistration accepts nothing.

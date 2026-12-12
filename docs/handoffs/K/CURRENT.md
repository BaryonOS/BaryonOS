# Specialist K — resume pointer

Compact resume pointer for the kernel engineering, maintenance and
performance workstream (K01–K07 in `docs/progress.json`, all accepted). This
file is not a backlog. Newer ADRs, the latest `HANDOFF K` comment on issue
#614 and live GitHub state take precedence over it.

## Resuming

A resuming agent, whatever its client, first verifies branch, exact HEAD,
`git status --short`, ownership and the freshness of the latest `HANDOFF K`
comment on #614 against GitHub, and never redoes completed work. Graphify is
optional context; client-specific notes are adapters and hold no state.

## Scope and mandate (recorded once)

- **Scope:** `kernel/`, `crates/smp-lock/`, the kernel side of
  `crates/capability-core/`, kernel measurement tooling, and the kernel
  dependencies of other specialists. Kernel files owned by other profiles
  stay with those owners (A task-grant, B system lock, H power/S3,
  L AI job, S volume); shared files (`kernel/Cargo.toml`,
  `kernel/src/m2/m3.rs`, `tools/build.py`) are coordinated on #530.
- **Mandate:** continuous kernel performance, reliability and
  maintainability (project owner, 26–27 November 2026); measure before and
  after; escalate only architecture, security and contract questions.
- **Rules:** root `AGENTS.md`, `kernel/AGENTS.md`, `crates/AGENTS.md`, the
  Security Floor, D1–D3 and H1 (1.05). A merge is not acceptance.

## Owner decisions (recorded once)

- **Decision D (#667 issuecomment-7550151239, relayed by the PR guard on
  9 December 2026; P, B, K and S):** the NAS anchor stays with the user:
  - no escrow;
  - TPM-bound where possible;
  - migration, revocation, recovery after device loss, and multiple devices
    are all in scope;
  - recovery never revalidates revoked rights;
  - no own cryptography, and no Security Floor relaxation.

  P leads the C2 ADR (#958), and the tracks align their contracts
  themselves. No new approval questions.

## Roadmap Golf (#667)

K owns no open roadmap criterion. Its boxes are the kernel parts that other
criteria need, listed in the `GOLF K-KERNEL` comment on #667
(issuecomment-7342017252), one criterion at a time:

- **K1 (A03):** kernel-issued session principal. Specification
  `docs/handoffs/A/A03-SESSION-PRINCIPAL-SPEC.md` (PR #680, K/U/B GO on
  `3a55f66c`). K1c implements it: engine layer in `capability-core`, then
  syscalls `0xD0`–`0xD4` and a TEST-only native profile with negative cases.
- **K2 (N02):** exact-head review of N's TEST-only modes 8–10 on #662.
- **K3 (S09):** `monotonic-clock` combination check, done on the kernel side
  (#610 issuecomment-7342147391).
- **K4 (L01):** reviews of L's S1b and S1 activation kernel files.
- **K5 (U02/R02):** read-only 1 ms boot-monotonic timestamp for the
  compositor.
- **K6 (P04):** review of P's NAS revoke-window stages (#686, K GO on
  `2e55f120`).

## Parked

- #602 (C3 scheduler continuation) stays draft on H1 (1.111 > 1.05). The
  paired diagnostic run 46071371599 showed candidate/control ratios
  0.80–0.94 and is diagnostic only (#602 issuecomment-7342031781). It closes
  no Golf box and waits.

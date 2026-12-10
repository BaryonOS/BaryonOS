# Specialist N — resume pointer

Compact resume pointer for the network specialist (N01 guard, N02–N04).
This file is not a backlog: tasks come from `docs/progress.json`, issues
and pull requests. Newer ADRs and live evidence take precedence over it.

## Scope, mandate and working agreements (recorded once)

- Scope: everyday internet configuration (N02), native authenticated
  transport (N03), enforceable network permissions (N04); N01 is guarded
  against regression. Protocol and service behaviour belong to N; NIC, Wi-Fi,
  Bluetooth and driver recovery to H; key and trust preconditions to B;
  configuration and permission UI to UI-U.
- Mandate (project owner, 24 November 2026): N commits, pushes, opens, reviews,
  repairs and squash-merges its own pull requests under
  ADR-MERGE-DELEGATION-20261123; N is the temporary scoped lead for necessary
  protected or shared files and keeps the review outside the workstream.
- At most one primary open pull request per cycle. A host handshake is not a
  native handshake; a staged fixture is not internet acceptance.
- Owner decisions, 25 November 2026 (do not re-ask):
  - N03: provider route B1 with a later B2 migration, H3, P3, T3, R1,
    ml-kem and a verified ed25519-dalek (`ADR-N03-PROVIDER-20261125`).
  - N04: issuer ADR approved; the cold rollback anchor is agreed with B02
    (`ADR-NET-ISSUER-20261125`). Decision 5B (TPM anchor use) is approved;
    5A stays in force until native 5B acceptance.
  - M1 (stale store after a revocation): the protected-slot route through B,
    superseding the earlier reseal approval, which host tests showed to be
    insufficient. B owns the protected slot and the extend-chain contract.
  - HAUTH: TEST/QEMU/swtpm only. Residual: code at PCR13=0 can read HAUTH
    until B04.
  - N02: the silent or timeout real-resolver case runs QEMU inside a network
    namespace.
- Owner decision, 24 November 2026: the N02 libslirp case may use
  `-netdev user,restrict=off` (guest reaches a host-loopback oracle and the
  runner's real DNS resolver) in a separate, non-required CI job.
- B contract for the N04 store (agreed P1–P3): `read() -> chain`,
  `extend(expected_chain, D(S))` with the domain-derived event `E` computed by
  the kernel, `instance()`, a single `Stale` error, `Foreign` on an instance
  mismatch, and no Pending or Exhausted states. Startup: `chain ==
  H(S.prev ‖ E(S))` accepts; `chain == S.prev` rolls forward a
  never-acknowledged store only; anything else is `Stale`. B's golden vectors
  are in `COLD-FRESHNESS-ANCHOR.md`. A torn A1 write is a binding requirement
  on the N04 store.
- Handoff agreement: after each merged part, update this file or the
  workstream handoff comment, then report CLEAR_READY to the PR guard. The
  owner runs `/clear`. Rotation follows `ADR-SPECIALIST-TEAM-20261125`.

## Current cycle

Checkpoint **2026-12-09**. The latest [HANDOFF N on
#529](https://github.com/BaryonOS/BaryonOS/issues/529#issuecomment-7549813319)
carries open pull requests and their order; check #529 for later updates.
Score 46/100. N01 and N02 are accepted; N03 and N04 remain open with the items
listed in `docs/progress.json`.

- **N02.** Accepted by the PR guard on hosted native evidence (boxes 1–7 of
  `GOLF N02` on #667; `docs/verification/n02-acceptance-20261203/`). The
  earlier wait on a K fixture for mode 8 ended with #662. A physical NIC stays
  in H scope; DNS over TCP and IPv6 are not claimed.
- **NET1 (IPv6, R75).** Address contract (#925) and RA/SLAAC host slice (#901)
  landed; the codec with the family byte (#935) follows #938.
- **N03.** The TLS1 host service slice (#946) is under review. The native TLS1
  slice follows K's conditions K1–K4; native handshake, entropy lease, trusted
  calendar time, P3 peer verification and negatives remain open.
- **N04.** Item 5 (UDP port sweep) is covered by #953. Item 4 has its host
  broker core in #956 (helper subgrants, ADR-NET-ISSUER-20261125 decision 2A);
  the native helper route remains. Item 1 (native S5) waits on B's native S7;
  items 2 and 3 remain native. Decision 5A stays in force pending joint native
  5B acceptance.

## Lessons

1. Run a new native profile locally against the real counterpart before
   writing exact kernel counters: the first libslirp run found a parser
   interoperability defect that host tests with self-built frames hid.
2. libslirp answers ARP only for its host and DNS aliases, rejects `dns`
   equal to `host`, and with `restrict=on` drops guest UDP and omits DHCP
   option 6. A destination grant must name the DNS alias separately.
3. `NOS_BUILD_DIR` must stay inside the worktree; build separate profiles in
   separate build directories so reports do not overwrite each other.
4. The local systemd-resolved stub answers `missing.invalid` with NXDOMAIN
   and no authority SOA (33 bytes, NSCOUNT 0), so the resolver derives no
   negative-cache lifetime; the case therefore asserts one query only and
   does not claim negative caching against the real resolver.
5. A service must sample its tick after receiving a request when that tick
   starts a deadline the client measures from its own earlier reading; the
   loop-top tick can predate the client's send. The native Timeout check has
   a zero-tick margin (observed - start = 300 exactly).

## Next executable task

1. Land the open N pull requests in the order of the latest HANDOFF N.
2. N04 item 4 native: a helper process using an attenuated subgrant through
   the network service, with descendant revocation observed natively.
3. Start N04 S5 when B publishes the native S7 interface and TEST/QEMU/swtpm
   proof; exercise the condition 9 cold, torn-write, replay and lost-reply
   cases.
4. N03 native TLS1 slice under K1–K4 after #946.

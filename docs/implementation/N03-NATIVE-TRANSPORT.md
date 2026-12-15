---
title: N03 native authenticated transport contract
type: subsystem
created: 2026-12-09
updated: 2026-12-10
sources:
  - code: services/net-tls/src/profile/p3.rs
  - code: services/net-tls/src/random.rs
  - code: services/net-tls/src/time.rs
  - code: sdk/net-client/src/lib.rs
  - code: docs/implementation/NAS-SHARING-AND-INTERNET.md
  - code: services/net-broker/src/lib.rs
  - code: services/network-service/src/lib.rs
verified_at: 5d2fe7a1577c469cb2ad84aae896985fa43144c2
---

# N03 native authenticated transport contract

Status: **proposal**. This document defines the native TLS-to-NET1
integration and the authenticated transport interface that N offers to the NAS
client (P). It contains no native evidence. N03 remains open. The host evidence
for the P3 profile is recorded in `N03-P3-TEST-PEERS.md`; the provider decision
is `ADR-N03-PROVIDER-20261125`.

## Purpose

The native NET1 session (`sdk/net-client`) exposes bounded TCP open, send,
receive and close operations. Its connection token is bound to the
kernel-authenticated owner and the service epoch, but it carries no
authenticated remote principal. The NAS sharing contract requires a trusted
adapter that checks TLS 1.3, peer identity, destination and route before it
supplies an authorised principal or connection, and that requires
reauthentication after rotation or revocation. This contract specifies that
adapter for the TEST/QEMU route.

## Processes and authority

| Process | Holds | Does not hold |
| --- | --- | --- |
| Transport service (`network-service`) | Raw NIC, NET1 ingress, per-owner grants | TLS state, keys, RANDOM, peer identity |
| TLS principal (separate TEST ELF) | One NET1 session as an ordinary owner; one bootstrap-bound RANDOM endpoint; its TEST leaf signer, private to its resolver; the fixture peer record | NIC grant, general key right, signing endpoint for others, fallback entropy |
| Key Service | RANDOM authority | Network rights |
| Consumer (NAS client) | One TLS1 session to the TLS principal | NET1 session to the NAS peer, TLS keys, signer |

The transport service keeps its existing 256 KiB code limit. The TLS principal
receives its own measured image layout, heap and stack (K bootstrap
consultation on #529). The roster is a separate opt-in TEST kernel profile;
existing network and RANDOM profiles stay unchanged.

## TLS principal inputs

1. **Transport.** One `net_client::Session` with a destination grant for the
   fixture peer only. Ciphertext is moved in NET1 `DATA`-sized fragments with
   the unbuffered Rustls discipline proven on the host (consumed input removed
   only after the state releases its buffer, incomplete suffix retained,
   `TransmitTlsData` retired only after all bytes were sent).
2. **Entropy.** `random::KeyServiceRandom` on the bootstrap-bound ingress with
   fixed service and caller identity. Any RANDOM failure refuses the handshake;
   no fallback source exists.
3. **Time.** `time::CertificateClock`. A missing or untrusted reading refuses
   certificate validation. A host fixture timestamp is not permitted natively
   unless B authorises a signed native time fixture separately from T1.
4. **Identity.** One fixture record: role, test CA, peer DNS name, peer
   `PeerPin` (generation and leaf SPKI SHA-256), own leaf certificate and leaf
   signer. The resolver is published only after
   `CertifiedKey::keys_match() == Ok(())`; unknown consistency is a refusal.
   Delivery and custody follow B's TEST signer design and K's roster review.

## Consumer interface (TLS1)

TLS1 follows NET1 discipline: fixed ingress and reply endpoints, the
kernel-authenticated sender as owner, no caller-supplied reply handle, and
tokens bound to owner and service epoch. The owner is the
kernel-authenticated process identity of the calling consumer instance; a
restarted consumer is a new owner and cannot use tokens of the previous
instance. Constructing a token value grants nothing. Only the supervisor
that starts a consumer changes the owner set: `register` admits a new
instance identity, and `unregister` (the exit notice) sends `close_notify` on
that instance's open links and retires all its tokens before a successor is
served. Until the native binding has that supervisor endpoint, the owner set
is the boot roster and a consumer restart requires a TLS1 restart.

`peer_record` identifies exactly one authorised peer. The issuing pairing
authority assigns it, keeps it stable across key rotation (rotation advances
`generation` only) and never reuses it after revocation. TLS1 refuses a
revoked `peer_record`. Consumers may therefore key per-peer state on it.

| Operation | Result |
| --- | --- |
| `open(peer_record)` | `AuthenticatedConnection` token and `Principal { peer_record, role, generation, leaf_spki_sha256 }`, or a refusal |
| `send(token, plaintext)` | Bytes accepted, or a terminal status |
| `receive(token, buffer)` | Plaintext bytes, `End`, or a terminal status |
| `accept(listener)` | Later slice: token and `Principal` of the incoming peer, under the same invariants as `open` |
| `state(token)` | Open, closed or reauthentication required |
| `close(token)` | Sends `close_notify` when possible and retires the token |

Invariants:

- `open` returns a `Principal` only after the handshake completed and
  `PeerGate::accept` passed against the current authorised peer record.
- `send` and `receive` run `PeerGate::accept` against the latest authorised
  record before any plaintext is encrypted or delivered. A newer generation
  ends the connection with `Reauthenticate`, even when the leaf key is
  unchanged. Plaintext decrypted after the refusal is discarded.
- A fatal alert, a gate refusal, NET1 `Closed`, a revoked NET1 grant or a NET1
  `Uncertain` send ends the connection. TLS records are never retransmitted
  after an uncertain NET1 outcome, because the record sequence would no longer
  be verifiable.
- 0-RTT, early data and session resumption are disabled. No ticket or secret
  survives a restart of the TLS principal; every token is invalid after a cold
  restart and `open` repeats the full handshake.
- The `Principal` names the remote peer. The consumer binds it into its
  authenticated manifest and must not equate it with the local ingress
  principal used for ticket routing (`Remote::caller()`).

`accept` serves the NAS role, in which the remote guest connects. It requires
a NET1 inbound listen operation that does not exist yet. That operation needs
an explicit per-port grant under N04 and B review; no administration port is
opened automatically. Until then, TLS1 offers the client role only.

## Required native evidence

The positive case runs the TEST profile in QEMU with a host test peer over
libslirp: mutual P3 handshake, two-way plaintext over native NET1 fragments,
kernel markers and raw exit 33. Each refusal case below must show no plaintext
delivery and no grant widening:

| Case | Expected outcome |
| --- | --- |
| Wrong CA, wrong DNS name, wrong pin | `open` refused |
| Peer generation advanced during a connection | Next `send`/`receive` returns `Reauthenticate` |
| RANDOM missing, wrong principal or revoked | `open` refused; no fallback entropy |
| Time unavailable | `open` refused |
| NET1 grant revoked during a connection | Connection ends; later `open` refused |
| Token from an earlier epoch after cold restart | Refused; new `open` performs a full handshake |
| TLS1 request from an unregistered sender | Refused without effect on other owners |
| `accept` from a guest with a revoked `peer_record` | Refused before any `Principal` is returned |
| Leaf key does not match its certificate | Resolver not published; `open` refused |

The existing network and RANDOM profiles are rerun unchanged. Image layout,
heap and stack use, and out-of-memory behaviour are measured on the exact ELF.

## Name-bound destinations (addendum, 10 December 2026)

Status: **proposal**, for review by B (grants) and L (model download
consumer). Today a NET1 destination is an IPv4 address with a port range
(`network-service::Destination`, `net-broker::Destination`). An address-only
grant cannot express "the model host" and cannot stop a changed DNS answer from
moving the connection to another machine. This addendum binds a grant to a DNS
name.

**Invariant.** A process holding a name-bound grant can open a connection only
to an address that the network service itself resolved for that name, and TLS1
verifies the peer certificate against that same name. Neither the consumer nor
DNS can widen the grant.

**Grant.** A name-bound destination records the owner, one canonical DNS name
(lowercase A-labels, at most 253 bytes, no wildcard, no trailing dot, not an
IP literal), a TCP port set, rights and a scope: `public` or `local`. The
trusted startup or broker authority issues it; DHCP and the consumer never
supply a name. An address-only destination stays valid for existing owners but
carries no name.

**Resolution.** Only the network service resolves the name, through the
configured resolver and the existing NET1 `Resolve` bounds
(`DNS_QUERY_BUDGET`, `DNS_TIMEOUT_TICKS`). It keeps at most four IPv4 answers
per grant with their TTL, clamped to a bounded range that B fixes with the
first implementation slice. `open(address, port)` succeeds only when `address`
is in the unexpired answer set for the owner's grant and `port` is in its port
set; otherwise it returns `Access`. An expired set is resolved again before
`open`; a failed or timed-out resolution refuses `open`. There is no fallback
resolver, DNS-over-HTTPS, relay or cached answer beyond its TTL.

**Rebinding.** With scope `public`, answers in loopback, link-local,
multicast, private (RFC 1918), shared (RFC 6598) or unspecified ranges are
discarded, and a resolution with no remaining answer refuses `open`. Scope
`local` accepts private answers and is reserved for paired local peers and
the libslirp TEST peer.

**TLS binding.** For a name-bound grant, TLS1 `open` takes no server name from
the consumer. The TLS principal uses the grant's name as the SNI and as the
reference identity for WebPKI hostname verification. An address-only grant has
no name, so TLS1 refuses `open` on it (IP-address SANs are not accepted).

**Application redirects.** NET1 and TLS1 never follow an application-level
redirect. A consumer such as the model store treats an HTTP 3xx response as a
failure unless a separate grant covers the target name.

**Model download (FR-L01).** Only the model-store download role receives one
`public` grant: the fixed model host name, TCP port 443, rights `Both`. AI
inference and the model map and verify steps hold no network grant. The
downloaded artifact is verified against its signed manifest and hash before it
is stored, independently of TLS.

**IPv6.** Answers are IPv4 only until the IPv6 work (N and B) defines AAAA
handling; an AAAA-only name refuses `open`.

**Required evidence.** Before a claim, the native TEST profile shows each
case with markers and raw exit 33, and no plaintext delivery or grant widening
in any refusal:

| Case | Expected outcome |
| --- | --- |
| Positive: name-bound grant, matching certificate | Handshake and two-way plaintext |
| Peer certificate for another name | TLS1 `open` refused |
| Consumer opens an address outside the answer set | NET1 `Access` |
| `public` grant, answer in a private or loopback range | `open` refused |
| Resolver timeout or `NXDOMAIN` | `open` refused; no fallback |
| Address-only grant used for TLS1 | `open` refused |
| Grant revoked during a connection | Connection ends; later `open` refused |

## Ownership and dependencies

| Owner | Delivers |
| --- | --- |
| N | TLS principal ELF, TLS1 service and client, NET1 inbound listen for `accept`, name-bound grants and resolution, native positive and refusal cases |
| K | Opt-in TEST roster and kernel profile, bootstrap of the RANDOM endpoint, ELF layout review |
| B | Exclusive RANDOM and network grants review, TEST signer provisioning and custody, authorised native time |
| B and P (P03 device authority) | Stable, never-reused `peer_record` assignment and revocation |
| L | Model-store download consumer: fixed URL, redirect refusal, manifest and hash verification before storage |
| P | Consumer binding of `Principal` into the NAS manifest; quota, eviction and restart oracles |
| CI | Hosted P3 host and library build coverage (#494) |

## Open questions

- The TLS1 operation codes, payload bounds and status values are fixed with
  the first implementation slice and reviewed by P and B.
- The delivery path of the fixture record (`fw_cfg` or an alternative) awaits
  K's roster review.
- Native time evidence depends on B's T1 work or a separately authorised
  signed time fixture.

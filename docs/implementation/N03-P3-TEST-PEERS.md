---
title: N03 P3 test-certificate profile
type: subsystem
created: 2026-12-04
updated: 2026-12-04
sources:
  - code: services/net-tls/src/profile/p3.rs
  - code: services/net-tls/tests/loopback.rs
  - code: docs/DECISIONS.md
verified_at: a7b981d0695eab06cc2106d972e1759f064c27f6
---

# N03 P3 test-certificate profile

The optional `p3-test` feature enables [`profile::p3`](../../services/net-tls/src/profile/p3.rs)
on top of B1 under [ADR-N03-PROVIDER-20261125](../DECISIONS.md#adr-n03-provider-20261125--native-tls-provider-route-test-peers-certificate-time-and-randomness).
The caller supplies the fixture CA, fixed server DNS name, ALPN, current
peer-pin record and resolved local identity. The trust store contains the
one fixture CA supplied by the caller. WebPKI verifies the chain, certificate
role and validity at the supplied time. The client also verifies the fixed
server DNS name. Each side compares the leaf's SPKI SHA-256 with its
configured pin and requires TLS 1.3 proof of possession.

> ⚠️ Keep the returned `PeerGate` with the connection made from its paired
> configuration. Before each application read or write, check the gate with
> the latest trusted peer-pin record and close on refusal or fatal TLS alert.
> The gate refuses a newer generation even when the key is unchanged. The
> caller obtains the authoritative record.

> ⚠️ Keep the fixture CA out of product trust stores. The host tests use
> disposable certificates and a fixed fixture time. Native integration still
> requires the authorized clock, signing identity, RANDOM lease, peer record
> and broker path.

> ⚠️ For an unbuffered Rustls connection, save the returned `discard` count
> before handling the state and apply it after the state releases its input
> borrow. Preserve the remaining bytes across reads. Retire a handshake flight
> only after all of its encoded bytes were transmitted. The host case checks
> this sequence with NET1-sized fragments and a test peer.

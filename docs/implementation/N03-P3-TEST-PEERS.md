---
title: N03 P3 test-certificate profile
type: subsystem
created: 2026-12-04
updated: 2026-12-04
sources:
  - code: services/net-tls/src/profile/p3.rs
  - code: services/net-tls/tests/loopback.rs
  - code: docs/DECISIONS.md
verified_at: 7114d14e3a84b5d1c05a3b958d0fa704b703b48a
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

# Native TLS profile and provider

## N03 B1 provider library

The `b1-provider` feature implements the provider route selected in
[ADR-N03-PROVIDER-20261125](../../docs/DECISIONS.md#adr-n03-provider-20261125--native-tls-provider-route-test-peers-certificate-time-and-randomness).
It supplies TLS 1.3 X25519MLKEM768, TLS_AES_256_GCM_SHA384 and Ed25519
verification. The key-share layout and receiver checks follow
[RFC 10024 §4](https://www.rfc-editor.org/rfc/rfc10024.html#section-4).
Rustls owns the handshake transcript, key schedule and record sequence. The
adapter supplies its cryptographic interfaces through the upstream primitives.

Construct `b1::Provider` with the process's authorized `KeyServiceRandom` lease.
Both Rustls entropy callbacks reference that lease. The hybrid client draws 32
bytes for X25519 and 64 bytes for ML-KEM key generation. The hybrid server
draws 32 bytes for X25519 and 32 bytes for ML-KEM encapsulation. Each draw is a
separate bounded request. TLS profile builders receive a resolved signing
identity through their existing resolver interfaces. The provider rejects
private-key import and traffic-key extraction.

The [provider entry point](src/b1/mod.rs) combines the
[hybrid exchange](src/b1/key_exchange.rs), the [TLS suite](src/b1/cipher_suite.rs)
and [signature verification](src/b1/signature.rs).

The independent known-answer fixture
[`x25519mlkem768-kat.bin`](tests/fixtures/x25519mlkem768-kat.bin) contains public
test vectors from
[NIST ACVP key generation](https://github.com/usnistgov/ACVP-Server/blob/975de31eb83d87039ec88934fdc47d8c312b892d/gen-val/json-files/ML-KEM-keyGen-FIPS203/internalProjection.json)
and [NIST ACVP encapsulation](https://github.com/usnistgov/ACVP-Server/blob/975de31eb83d87039ec88934fdc47d8c312b892d/gen-val/json-files/ML-KEM-encapDecap-FIPS203/internalProjection.json)
for ML-KEM-768 (case 26 in each), combined in RFC 10024 order with
[RFC 7748 §6.1](https://www.rfc-editor.org/rfc/rfc7748.html#section-6.1).
Its SHA-256 is `d38234a616de28e30d6294b512055ca7d6c342899378c63db72b67b45c0bbe19`.
The field order in bytes is Alice scalar (32), key-generation `d || z` (64),
client share (1216), Bob scalar (32), encapsulation message (32), peer share
(1216), server share (1120) and combined secret (64).

### Dependency provenance

The direct pins below are stable releases, with defaults disabled. The
resolved checksums and transitive versions are in `Cargo.lock`. The six direct
crates have no build scripts. The selected target graph excludes getrandom,
ring and AWS-LC. Its Dalek build script selects the arithmetic backend. The
portable build explicitly selects the serial or software backends for Dalek,
SHA-2, AES and POLYVAL. Host-only signing and peer fixtures still use AWS-LC.

| Crate | Release date (UTC) | Licence | Minimum Rust | Versioned upstream source |
| --- | --- | --- | --- | --- |
| aes-gcm 0.11.1 | 2026-08-21 | Apache-2.0 OR MIT | 1.85 | [RustCrypto/AEADs](https://github.com/RustCrypto/AEADs/tree/2eff6ccb137850202ad581afb6e947f302ccbbcf) |
| ed25519-dalek 3.0.0 | 2026-07-06 | BSD-3-Clause | 1.85 | [dalek-cryptography](https://github.com/dalek-cryptography/curve25519-dalek/tree/07bef73ff85998a206cd2cea7f2605c801d0d1c9/ed25519-dalek) |
| hmac 0.13.0 (project memory-hygiene variant, [`services/keyring/vendor/hmac-0.13.0`](../keyring/vendor/README.md)) | 2026-03-29 | MIT OR Apache-2.0 | 1.85 | [RustCrypto/MACs](https://github.com/RustCrypto/MACs/tree/0236c8eb50098dd7f277a71ab89caaeb1e7314df) |
| ml-kem 0.3.4 | 2026-10-31 | Apache-2.0 OR MIT | 1.87 | [RustCrypto/KEMs](https://github.com/RustCrypto/KEMs/tree/6855b16a6cca9fc1c3eaea76776a7cd50ad67846/ml-kem) |
| sha2 0.11.2 | 2026-11-25 | MIT OR Apache-2.0 | 1.88 | [RustCrypto/hashes](https://github.com/RustCrypto/hashes/tree/3ae6b7f0d93643ae33be3cd342556a847f9c8e15) |
| x25519-dalek 3.0.0 | 2026-07-06 | BSD-3-Clause | 1.85 | [dalek-cryptography](https://github.com/dalek-cryptography/curve25519-dalek/tree/07bef73ff85998a206cd2cea7f2605c801d0d1c9/x25519-dalek) |

HMAC uses the project's patched copy of upstream 0.13.0 (path dependency, same
algorithm). The patch erases the normalized key block and the ipad/opad buffer
that upstream `new_from_slice` leaves on the stack. A compile-time
`ZeroizeOnDrop` bound on `Sha384`, `HmacCore<Sha384>` and `Hmac<Sha384>` fails
the build if that wiping chain, or `sha2/zeroize`, is lost. Deep compression
temporaries and compiler copies stay out of scope, as stated in that README.

Run from the crate directory. The host suite requires the existing
Node/OpenSSL test peer (OpenSSL 3.5 or later).

```sh
cargo +1.100.0 test --locked --features b1-provider
cargo +1.100.0 build --locked --release --target x86_64-unknown-none --features b1-provider
cargo +1.100.0 tree --locked --target x86_64-unknown-none --features b1-provider -e normal,build
```

The service's [Cargo configuration](.cargo/config.toml) appends the four
portable-backend settings to the inherited x86_64 bare-metal flags.
Invocations from the repository root may load it explicitly with
`--config services/net-tls/.cargo/config.toml`. A builder that sets
`CARGO_ENCODED_RUSTFLAGS` includes the same settings alongside its complete
linker and code-model flags because Cargo uses the encoded flags in place of
the target configuration. The build script requires one exact value for
each setting on bare-metal x86_64 when B1 is enabled. Missing or conflicting
values fail the build.

Evidence remains host interoperability, defensive host cases and the
portable target library build. The linked native TLS principal, authorized
native entropy, identity custody, trusted time, certificate verification and
independent review of the native integration remain open.

## P3 test-certificate profile

The optional `p3-test` feature enables [`profile::p3`](src/profile/p3.rs) on
top of B1. The caller supplies the fixture CA, a fixed server DNS name, the
ALPN, the current
peer-pin record, and a resolved local identity. The trust store contains the
one fixture CA supplied by the caller. WebPKI verifies the chain, certificate
role and validity at the supplied time. Client verification also checks the
fixed server DNS name. Each side compares the leaf's SPKI SHA-256 with its
configured pin and requires TLS 1.3 proof of possession.

Keep the returned `PeerGate` with the connection made from its paired
configuration. Before every application read or write, check the gate with
the latest trusted peer-pin record and close on refusal or fatal TLS alert.
A newer generation invalidates an established connection even when the key
is unchanged. The gate expects the caller to obtain the authoritative record.

Keep the fixture CA out of product trust stores. Here the host tests use
disposable certificates and a fixed fixture time. Native integration still
requires the authorized clock, signing identity, RANDOM lease, peer record
and broker path.

## Original platform-adapter baseline

Task `TL-NET-TLS-PORT-1`, base `94c8908` plus the unchanged CORE time port
`9afabbd` (cherry-pick `00608c4`). Write area exclusively
`services/net-tls/**`; the CORE files are an existing agreed
dependency, not a second implementation.

Goal: compile the maintained rustls core without `std` and connect its existing
random/time interfaces to the existing SDK boundaries. No self-written
crypto, provider, record protocol, TLS handshake, native ELF, manifest grant,
certificate root, signer or NAS principal in this step.

## Invariants and interfaces

- `KeyServiceRandom<T, C>` implements rustls `SecureRandom` with an exclusively
  owned existing `keyring-random-client::Session<T>`. Native `T` is the existing
  `NativeTransport`; `NativeClock` uses the real monotonic SDK clock. The
  process/account/generation binding must already have been established by trusted bootstrap.
  This adapter grants no rights.
- Rustls requires `fill(&self)` and `Send + Sync`; a maintained `spin::Mutex`
  protects the mutable SDK session. Only `try_lock`, no spin loop or new
  `unsafe`. Busy/reentrancy fails immediately without touching the ongoing operation.
- A request delivers at most the existing 128 bytes, completely or nothing.
  No chunking, cache, getrandom/RDRAND, republication or automatic regrant.
  Requesting zero bytes publishes nothing. Invalid length/busy wipes the output
  without cancelling another ongoing operation.
- An absolute monotonic deadline applies to the entire request, also after receipt
  of a complete answer. Rollback, overflow, clock error, SDK poll budget,
  protocol error and service refusal are errors. The adapter then cancels the
  lease; an `Unknown` publication is not repeated either. The output is
  zeroized in advance, and copied only after all checks. The SDK wipes its current
  received answer buffer; this is no claim about historical compiler copies.
- `try_fill` retains the SDK error, delivery state and cleanup error. Rustls'
  prescribed `fill` translates this to `GetRandomFailed`, not a success fallback.
  `Debug` contains no bytes, handles or key content.
- `CertificateClock` and `checked_time` use exclusively the CORE port.
  `checked_now` keeps source errors separate from `TimeUnavailable`.
  Rustls `TimeProvider` gets `None` on unavailability, never RTC, monotonic
  ticks, host time or build time as a substitute. A future TLS consumer must
  already check `checked_now` for certificate validation. Every current
  clock reading fails; there is no fictitious trusted provider.

**Important:** rustls `SecureRandom` does not automatically cover the RNG of the
crypto backend, KEM or signer. A future provider must also bind those routes to the
real authorized Key-Service. This adapter alone does not prove that.

## Dependency check before addition

Directly pinned: rustls `=0.23.46`, spin `=0.12.3`, existing zeroize `=1.9.1`;
transitive versions/checksums are in the standalone `Cargo.lock`.

| Library | Origin / licence | Selected / build script |
|---|---|---|
| rustls 0.23.46 | rustls/rustls; Apache-2.0 OR ISC OR MIT, maintained release October 2026 | Only `custom-provider`; no `std`, TLS 1.2, logging, AWS-LC or ring. `build.rs` has an empty main without `read_buf`; source read in advance. |
| spin 0.12.3 | codeberg.org/zesterer/spin; MIT, release August 2026 | Only `mutex,spin_mutex`; `no_std`, no dependencies or build script in this selection. |
| rustls-webpki 0.103.16 | rustls/webpki; ISC | `alloc`, no crypto backend/build script. Manifest of the actually resolved patch checked, not only that of 0.103.14. |
| rustls-pki-types 1.15.1 | rustls/pki-types; MIT OR Apache-2.0 | `alloc`, no build script. |
| once_cell 1.21.4 | matklad/once_cell; MIT OR Apache-2.0 | `alloc,race`, no `std` or build script. |
| subtle 2.6.1 | dalek-cryptography/subtle; BSD-3-Clause | Without default features, no build script. |
| untrusted 0.9.0 | briansmith/untrusted; ISC | No `std` or build script. |
| zeroize 1.9.1 | RustCrypto/utils; Apache-2.0 OR MIT | Existing SDK pin, `alloc` via rustls; no build script. |

Primary sources: crates.io version metadata and the published Cargo manifests
at `https://docs.rs/crate/<naam>/<versie>/source/Cargo.toml`.
Rustls interfaces: `https://docs.rs/rustls/0.23.46/rustls/crypto/trait.SecureRandom.html`
and `https://docs.rs/rustls/0.23.46/rustls/time_provider/trait.TimeProvider.html`.
The registry archives were fetched via Cargo, not by running external scripts.
Cargo can include/fetch unselected optional/other-platform packages in the
lockfile; only the explicit feature tree and compiler output
prove what is actually built in this selection.

Rustls' unbuffered API supports `no_std` but still uses `alloc`.
A real native ELF requires a bounded private allocator and OOM probe;
a library build proves no heap, stack or runtime behaviour.

Not chosen as a covert product fallback: AWS-LC (no demonstrated bare-metal
RNG/platform port), rustls-rustcrypto 0.0.2-alpha (old experimental provider),
rustls-graviola 0.4.0 (forces `std`/TLS 1.2; graviola requires among other things
AVX/AVX2, not the current VM profile). No CPU profile change made.
The agreed probe profile remains TLS 1.3, X25519MLKEM768,
TLS_AES_256_GCM_SHA384 and fixed ALPN, without classical fallback/session resumption/
0-RTT mutations. No suitable native provider in this delivery.

## N03-T2 host loopback oracle (host evidence only)

Project-owner decision, 23 November 2026: "Host oracle first — allow aws-lc-rs
as a host-only test dependency for the N03-T2 loopback handshake; the native
provider choice stays open until the decision memo is reviewed."

`tests/loopback.rs` runs a rustls client and server over an in-memory record
pump. The profile side restricts the aws-lc-rs provider to TLS 1.3,
X25519MLKEM768 and TLS13_AES_256_GCM_SHA384, uses the fixed test ALPN
`baryon-n03-host-loopback/1`, disables resumption, tickets, 0-RTT and half-RTT
data, and pins the peer's exact end-entity DER and SPKI with no intermediates.
TLS 1.3 handshake signatures are still verified through the provider; TLS 1.2
signatures are refused. Application data is written only after an acceptance
gate re-checks version, group, suite, ALPN and peer pin on both sides.

**H2 peer (ADR-N03-PROVIDER-20261125, H3).** The same profile sides also
handshake over real loopback TCP with an independent peer: Node.js's bundled
OpenSSL (3.5 or later; CI pins Node 24.22.1) driven by `tests/openssl_peer.mjs`.
Three tests (`h2_*`) cover the profile client against an OpenSSL server, an
OpenSSL client against the profile server, both mutually pinned with
X25519MLKEM768 and TLS13_AES_256_GCM_SHA384 checked on both ends, and an
OpenSSL server offering only X25519, which the profile client refuses without
fallback. The OpenSSL peer validates against the pinned self-signed leaf and
compares the exact certificate bytes; a mutant that breaks that comparison
fails both positive tests. `NOS_NODE` selects the node binary; a missing or
older peer fails the tests rather than skipping them. OpenSSL's randomness is
the host-test exception the ADR allows for test oracles only.

Project code exercised: `KeyServiceRandom` (over a synthetic Key-Service
transport) is the rustls `SecureRandom` of every profile side, and
`CertificateClock` is the rustls `TimeProvider` in the unavailable-time negative.
Since N03-T2c every profile side is built by the library `profile` module (below)
from the full aws-lc-rs provider, so the library itself performs the restriction;
deviating oracle peers keep raw test-only rustls configs because the library
refuses to build them.

Negative cases, each with an asserted specific error: X25519-only server and
client (no fallback), other TLS 1.3 suite, TLS 1.2-only server and client, wrong
server pin, wrong client pin, missing client certificate, server and client
presenting the pinned certificate with an impostor private key (CertificateVerify
fails: `BadSignature`; a mutant that skips the signature check fails these two
tests), pinned server certificate plus an extra chain certificate, wrong client ALPN,
Key-Service RNG denial (`FailedToGetRandomBytes`, exactly one request, no retry)
and unavailable certificate time (`FailedToGetCurrentTime`). In every handshake
negative the client queues application data before the handshake; the server
gate refuses and neither side releases any plaintext. A positive control shows
the same queued bytes do arrive after a completed handshake, so the empty reads
are not vacuous.

Observed design findings for the native port: (1) in TLS 1.3 the client
completes, and its own gate passes, before the server rejects a wrong or missing
client certificate; only the later fatal alert ends it, so a consumer must treat
a received alert as revoking the connection. (2) rustls completes a handshake
with a server that selects no ALPN; only the gate refuses it, and data queued
before the gate already reached that server. A profile consumer must therefore
run the gate before its first write or read.

Harness assumptions, not product properties: TEST-ONLY Ed25519 keys and
self-signed certificates are generated at runtime by rcgen and never stored; no
trust root is created. Certificate validity periods are not checked, and positive
runs use a fixed test `TimeProvider`, because no trusted certificate-time
authority exists. aws-lc generates the X25519MLKEM768 and signing randomness
itself; that route does **not** pass through `KeyServiceRandom`.

Host-only dev-dependencies (resolver 2 keeps them out of the library and
`x86_64-unknown-none` graphs; checked with `cargo tree -e normal,build` and the
freestanding build, whose crate list contains no aws-lc/rcgen):

| Crate | Version | Licence (manifest) | Build script / note |
|---|---|---|---|
| rustls (dev features `aws_lc_rs,std,tls12`) | 0.23.46 | Apache-2.0 OR ISC OR MIT | Existing pin; normal graph stays `custom-provider` only |
| rustls-webpki (dev feature `alloc`) | 0.103.16 | ISC | Existing transitive pin; no longer used by the tests since N03-T2c (SPKI now via rustls `ParsedCertificate`) |
| rcgen (`aws_lc_rs`, no default features) | 0.14.10 | MIT OR Apache-2.0 | `build = false`; no `ring` selected |
| aws-lc-rs | 1.19.0 | ISC AND (Apache-2.0 OR ISC) | `build.rs`; github.com/aws/aws-lc-rs. Also a direct dev-dependency (`=1.19.0`, feature `aws-lc-sys` only, the version rustls already locks) so the B1 record test takes its key and IV as owned `rand::generate` output |
| aws-lc-sys | 0.47.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | `builder/main.rs` compiles bundled AWS-LC C/assembly; local build script reported `Building with: CC` (cmake unused); needs a host C compiler |
| cc, cmake, jobserver, shlex, find-msvc-tools, dunce, fs_extra, pkg-config, libc | lockfile | MIT OR Apache-2.0 family (dunce: CC0-1.0 OR MIT-0 OR Apache-2.0; fs_extra: MIT) | aws-lc-sys build helpers |
| time, time-core, deranged, num-conv, powerfmt, yasna | lockfile | MIT OR Apache-2.0 | rcgen certificate encoding |

The lockfile also lists optional packages (for example x509-parser, ring
helpers) that this feature selection does not build. Exact versions and
checksums are in `Cargo.lock`. Not reviewed: a complete source audit of AWS-LC,
advisories at release time, or a distribution notice set; this oracle is never
linked into a Baryon OS image.

## N03-T2c library profile (`src/profile.rs`)

Provider-agnostic, `no_std` + `alloc`, rustls `custom-provider` only. The caller
supplies the `CryptoProvider` (and with it the `SecureRandom`), the
`TimeProvider`, the fixed ALPN and the identity resolver; no provider is selected
or added here, and the native provider choice stays open.

- `restrict`, `client_config`, `server_config`: keep only X25519MLKEM768 and the
  TLS 1.3 TLS13_AES_256_GCM_SHA384 suite and return `MissingKxGroup` /
  `MissingCipherSuite` when the provider lacks them, never a weaker config.
  TLS 1.3 only; client resumption disabled and early data off; server session
  storage none, zero tickets, zero early data, no half-RTT data; exactly one
  ALPN of 1..=255 bytes (`InvalidAlpn` otherwise). Client authentication is
  mandatory on both builders.
- `PinnedPeer`: client and server certificate verifier. Exact end-entity DER and
  SPKI (via rustls `ParsedCertificate`), any intermediate refused, TLS 1.2
  signatures refused, TLS 1.3 CertificateVerify delegated to the provider's
  `verify_tls13_signature` after checking an explicit allowed-scheme list.
  Construction refuses an SPKI that is not the certificate's own and schemes
  the provider cannot verify. Server name, roots and validity period are not
  consulted: the pin is the identity, and no trusted certificate time exists.
- `accept(&CommonState, alpn, &PinnedPeer)`: checks, in order, handshake done,
  TLS 1.3, X25519MLKEM768, TLS13_AES_256_GCM_SHA384, the fixed ALPN and the
  single pinned peer certificate; returns the first `Refusal`. Works on buffered
  and unbuffered rustls connections (both deref to `CommonState`).

Consumer contract from the two #426 findings: call `accept` before the first
application write or read (a server that selects no ALPN otherwise already
received client data), and treat any received fatal alert as revoking the
connection even after `accept` passed (a TLS 1.3 client completes before the
server rejects its certificate).

Library host tests (`tests/profile.rs`, aws-lc-rs oracle): full provider is
reduced to exactly the profile; providers lacking the group or suite (including
a TLS 1.2 AES-256-GCM-SHA384 suite) are refused by both builders; empty and
256-byte ALPN refused; inconsistent pin and unsupported schemes refused; pin
mismatch, intermediates and malformed DER refused by both verifiers; TLS 1.2 and
unlisted signature schemes refused; a listed scheme reaches the provider
(`BadSignature`). The rustls-webpki dev-dependency is no longer used by the
tests; removing it is a manifest change left to the lead.

## Acceptance and evidence boundary

For this step: targeted host tests, Clippy, formatting, `x86_64-unknown-none`
library build and inspection of the actually selected dependency features.
Executed commands (exact results and source binding below):

```sh
python3 -B tools/dev.py cargo +1.90.0 test --offline --locked --manifest-path services/net-tls/Cargo.toml
python3 -B tools/dev.py cargo +1.90.0 clippy --offline --locked --manifest-path services/net-tls/Cargo.toml --all-targets -- -D warnings
python3 -B tools/dev.py cargo +1.90.0 fmt --manifest-path services/net-tls/Cargo.toml -- --check
python3 -B tools/dev.py cargo +1.90.0 build --offline --locked --manifest-path services/net-tls/Cargo.toml --lib --release --target x86_64-unknown-none
python3 -B tools/dev.py cargo +1.90.0 tree --offline --locked --manifest-path services/net-tls/Cargo.toml --target x86_64-unknown-none -e features
```

Tests use synthetic SDK messages and model clocks, no real entropy
or TLS counterparty. Native TLS/Key-Service request from a TLS process,
certificate validation, handshake, NAS peer binding and native normal/cold: **not
executed and not present**. No signing service or trusted calendar source
authorized by SEC; REL confirms that no TLS process/bootstrap grant
exists. Those boundaries remain open; FR-N03/N03 gets no points.
Proposal to central manager: network **0/10 -> 0/10**, total **34 -> 34**.

Rollback: do not integrate/remove this standalone leaf; the other
network services have no dependency on it. Central status/score files
remain manager-owned.

## Execution 30 October 2026

Pushed source `7af60df90468e47e2c551022b799bed37ea55b96`;
native source fingerprint v3 of that run
`e659fbc8117587fccbccfc641e6e3730cf0980a2f665607fea1480a5a1711347`.
This later documentation/evidence commit changes the total source fingerprint:
the service README also counts towards it. Old native results are not relabelled
to that new head; production/test code and lockfile remain equal to
`7af60df`. The targeted host/format/Clippy checks were repeated afterwards.
Changed files: exclusively this new leaf (manifest/lockfile,
random/time adapters, tests, documentation and evidence); the earlier CORE cherry-pick
remains separately recognizable. No kernel/manifest/build tool change.

| Check | Result |
|---|---|
| First host test on checkpoint `c291e6e` | Exit 101: two fixture closures used an untyped `1 << 32`. Kept as `tests-c291-red.txt`; no red result concealed. |
| Correction `7af60df` | Only the two fixture closures explicitly `1u64 << 32`; no production behaviour changed. |
| Targeted host tests on corrected source | Exit 0, 13/13: 1 contention test, 9 RANDOM/deadline/protocol tests, 3 time refusals. No native entropy or handshake evidence. |
| Clippy `--all-targets -- -D warnings`, formatting | Exit 0. |
| Release library build `x86_64-unknown-none` on `7af60df` | Exit 0; real rustls core and native SDK callbacks compile. No ELF/link/allocator/runtime evidence. |
| Dependency feature tree `--target x86_64-unknown-none` | Exit 0, no std/crypto backend/host RNG in the selected tree. |
| `python3 -B -u tools/test_tcp_system.py` | **Exit 1**, 14.81 s; all five host commands exit 0. Normal raw 0 after KS-01/KS-02, before KS-03/ring 3; cold not reached. No current TCP acceptance. |
| Diagnostic normal repeat | **Exit 1**, 2.66 s total; same kernel and source, extra QEMU ROM search path and exception trace. Still KS-02 followed by triple fault; not an acceptance run. |

The TCP run uses the official gate unchanged, on this newer base
instead of the historical `0ade8014`. Exact kernel hash:
`10619b27ced3a57096817b52af3f11a0283029eebdee2446eda58fbc81659999`.
Loader hash `0bfa2cbcccd921146b6de36cd4773e998dc85b0b1f718b5ca7bea5b4014ced59`.
QEMU 10.2.1, pc-q35-10.0, qemu64, TCG, 1 CPU/256 MiB;
firmware code and vars hashes are in the raw reports.
This small regression profile is not the full VM FR profile.
The disk remains byte-identical before/after the failed normal run.

Diagnosis, not a causal repair: QEMU records a not-present
instruction-fetch page fault `v=0e/e=0010`, `RIP=CR2=0x200130c`, directly after
`mov %rdi,%cr3` at `0x2001309` in `m2::arch::activate`; CR3 is `0x1000`.
Then double/triple fault, with the IDT fetch at `0x22f6118`.
Objdump is of exactly the kernel named above. Why the new page tables
do not translate the fetch is **not established**. No mapping right removed,
NX disabled, page fault ignored or kernel code changed.

The diagnostic wrapper adds exclusively these options to the same
QEMU binary: `-L /tmp/nieuw-os-qemu-102/root/usr/share/qemu`,
`-d int,cpu_reset,guest_errors`, `-D /tmp/nieuw-os-tcp-main94-qemu-int.log`.
With that the `kvmvapic.bin` warning disappears but the boot error remains.
This does not justify a general causality claim about that ROM.
The wrapper, raw trace and both separate run reports have been kept.

Evidence is in `verification/`, with SHA-256 over the actually stored
bytes. Serial firmware CRLF remains unchanged through local Git attributes.
Full original build/test logs are also under
`/tmp/nieuw-os-tls-port-*.log` and `/tmp/nieuw-os-tcp-main94-*.log`.
The gate image files remain exclusively local under
`build/tcp-main94-regression/`, not in Git.

Integration boundary: SEC reports an additional `Received::Drop` change in #72;
SEC exclusively owns the coupled SDK RANDOM client/probe consumer fix.
These results apply to the base named here **without that
future Drop integration**; no green result for the new combination.
REL/manager must resolve the kernel boot and TLS principal/signer/time boundary
separately. No FR-N01--N04 sign-off; network 0/10 and total 34/100 remain unchanged.

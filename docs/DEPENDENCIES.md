# Dependencies and provenance

The active compiler pin is **Rust 1.101.0** in `rust-toolchain.toml` and CI. Current command guidance is in [DEVELOPMENT.md](DEVELOPMENT.md#active-compiler-pin--18-november-2026); historical profiles and dependency-investigation records retain their original measured versions. The evidence of the earlier move to 1.100.0 is [source-bound](verification/phase0-rust100-ci-repair-20261118/README.md), with final combined-main and hosted acceptance tracked separately.

## Latest stable selection and exceptions

[ADR-VERSION-POLICY-20261117](DECISIONS.md) establishes the permanent current
selection policy. The version-specific notes below retain their original source,
date and evidence scope; they are not a claim that those versions remain current.
The single Phase 0 inventory is in progress. No exception or upgrade is accepted
merely by recording this procedure.

Before accepting a new component or update:

1. Identify its exact upstream stable release, release date, support channel,
   provenance/immutable commit or checksum, licence and security advisories.
   Include transitive and vendored inputs, build scripts and actual enabled
   features; a lockfile presence alone does not prove runtime inclusion.
2. Compare current resolver output and active pins with that source. Assess MSRV,
   API/ABI, compiler/target behavior and required firmware CODE/VARS pairing.
   Distinguish a declared MSRV support floor from an active compiler pin.
   Managed hosted tooling may expose no pin or version; document that limitation
   as `NOT VERIFIED` and identify the responsible provider/owner.
3. Use an isolated scoped branch and keep manifests, lockfiles, active CI/tooling
   and documentation consistent. Preserve historical receipts and original source
   versions. Run targeted checks, then applicable mandatory host/native/security,
   formatting and Clippy gates. Record exact source, commands, exits and raw logs;
   obtain independent review and prove the rollback before manual squash.
4. Record every exception here or in its existing component provenance record:
   exact version/source, required technical constraint, upstream comparison,
   advisory/support evidence, affected interfaces, retained risks, owner,
   verification and reassessment trigger/date. Distinguish proposed exceptions
   from verified/authorized ones; do not silently grandfather vulnerable or
   prerelease inputs. Security or trust-boundary decisions outside existing
   authority require the project owner.
5. Reassess active exceptions at baseline/release review, on relevant upstream
   stable/security releases and when compatibility constraints change. Use the
   existing Dependabot/security cadence for changed components rather than repeat
   whole-stack inventories or add a parallel updater. A new dependency is checked
   before acceptance, not deferred until the next inventory.

Dependabot proposes updates of manifests, lockfiles and actions. `tools/tool_versions.py`
compares the remaining pins (compilers, downloaded tools, emulator, firmware and time zones) with
their newest stable releases; `tool-versions.yml` runs it every week and keeps one
issue while something is behind. A tool that must stay behind gets a reason and a
review date in `HELD` of that script. Packages from the signed Ubuntu archive that
are not listed there (sbsigntool, dnsmasq) follow that archive.

No floating `latest`, speculative installation, scanner suppression, weakened gate
or acceptance-score increase follows from version selection. Latest does not mean
secure without bounded evidence. Ongoing tested integration and other workstreams
remain preserved while urgent findings and noncritical migrations are prioritized
under the current Phase 0 owner instruction.

M6b adds only the project's own local crate `object-core 0.1.0`: `no_std`,
no allocator or external dependencies, and `forbid(unsafe_code)` in the core.
The native adapter uses existing fixed syscall buffers and a justified
unsafe boundary. That historical M6b baseline retained `r-efi 7.1.0`. The current loader pin is `r-efi 7.2.0`; its registry checksum, VCS reference, unchanged feature/dependency set and retained MIT notice are recorded in [the current boot dependency inventory](third-party/README.md).

The SDK runtime now directly uses `zeroize 1.9.2` (exactly pinned,
`default-features = false`) to erase IPC envelopes. This is the same
RustCrypto dependency already used in `services/keyring`; the pinned crate
is `no_std`, has no transitive dependency or build script in this
configuration, and is Apache-2.0 OR MIT. Provenance: crates.io lock checksum
and <https://github.com/RustCrypto/utils/tree/master/zeroize>.
This erases only explicitly managed buffers. Since 2 November 2026, the
native session UI directly uses the same exact pin for owned password/ticket
buffers; no new external crate, feature or build script. This does not prove
cleanup of registers, compiler copies, crash memory or copies outside the
SDK-owned envelopes.

Since 22 December 2026, `drivers/tpm-crb` uses the same pin to wipe the authValues
and the unsealed secret of an O2 operation. This adds no other package.

### TPM identity: p384 (22 and 31 December 2026)

`crates/tpm-session` is the only user. Only the TEST product loader
(`product-boot-test`) links that crate; no kernel, service or default loader does.

| Crate (exact pin) | Provenance/licence | Selection |
|---|---|---|
| `p384 =0.14.0` | RustCrypto/elliptic-curves; Apache-2.0 OR MIT | `default-features = false`, `arithmetic` only |
| `hmac =0.13.0` | the reviewed copy in `services/keyring/vendor/`; MIT OR Apache-2.0 | `zeroize`; the same copy as `services/net-tls` |
| `sha2 =0.11.3`, `zeroize 1.9.2` | already in the root lockfile | no new version |

It replaced `p256 =0.14.0` of the same project on 31 December 2026 (#2351).

In the root `Cargo.lock` through `p384`: `elliptic-curve` 0.14.3,
`primeorder`, `primefield`, `ff` and `group` 0.14.0, `wnaf` 0.14.1,
`crypto-bigint` 0.7.10, `sec1` 0.8.1, `der` 0.8.3, `base16ct` 1.0.0, `const-oid`
0.10.3 and `cpubits` 0.1.1. The `ecdh` feature is off: it adds registry copies of
`hkdf` and `hmac` 0.13.0 next to the vendored ones, and the image SBOM needs one
source per crate. The key agreement is the same single multiplication. The sign-in service links the
same crates since its TPM commands go through sealed sessions (#2380). All are MIT, Apache-2.0 or
both. None has a build script or is a procedural macro. The highest minimum Rust
version is 1.87. The crate builds for `x86_64-unknown-uefi` without `std`.

The lockfile also names `fiat-crypto` 0.3.0 (MIT, Apache-2.0 or BSD-1-Clause), an optional
backend that only `--cfg p384_backend="fiat"` selects. No build sets it, so it is not linked.

Checked on 22 December 2026, with `p256`: `cargo deny check licenses` passes and
`cargo audit` reports no known vulnerability in the root lockfile. On 31 December 2026 the
OSV database had no entry for `p384`, `fiat-crypto`, `elliptic-curve`, `primeorder` or
`primefield`. Limits: the
upstream project states that the curve arithmetic has never been independently
audited. The secret scalar, shared secret, salt and session key are wiped on
drop; hash state and compiler copies on the stack are not. **Removal plan:**
replace this one crate; no ABI or disk format depends on the library.

### Password derivation: argon2 (31 December 2026)

`services/auth` is the only user, so only the sign-in service links it.

| Crate (exact pin) | Provenance/licence | Selection |
|---|---|---|
| `argon2 =0.6.0` | RustCrypto/password-hashes; MIT OR Apache-2.0 | `default-features = false`, `zeroize` |

It brings `blake2` 0.11.0 and `base64ct` 1.8.3, both MIT or Apache-2.0. None of the three has a build script
or is a procedural macro. `alloc`, `rand_core` and `password-hash` are off: the caller gives the 64 MiB of memory,
and nothing stores a password hash. On 31 December 2026 the OSV database had no entry for any of the three.

The library looks at run time for AVX2, which the services do not save between processes. The kernel
turns `CR4.OSXSAVE` off on every processor and checks that before each start of the sign-in service. Without that bit
the library uses its portable code. The tests compare
its result with RFC 9106, 5.3, and with the reference implementation at the parameters in use. The library leaves
its work in the memory; the service wipes that. Its `zeroize` does not reach the state of `blake2`, so the service
also wipes its stack after each derivation. Limit: this
library was never independently audited. **Removal plan:** replace this one crate by another implementation of
RFC 9106; the stored records stay readable.

### Simulated security key: p256, aes and cbc (31 December 2026)

`tools/security-key-simulator` is the only user: a test tool for the host with its own
`Cargo.lock`. No kernel, service, loader or image links it. A FIDO2 key agrees its keys on P-256
and encrypts with AES-256-CBC, so a simulated one must do the same.

| Crate (exact pin) | Provenance/licence | Selection |
|---|---|---|
| `p256 =0.14.0` | RustCrypto/elliptic-curves; Apache-2.0 OR MIT | `default-features = false`, `ecdh` and `ecdsa` |
| `aes =0.9.4`, `cbc =0.2.1` | RustCrypto; MIT OR Apache-2.0 | `default-features = false`; `cbc` with `block-padding` |
| `hkdf =0.13.0`, `hmac =0.13.0`, `sha2 =0.11.3` | RustCrypto; MIT OR Apache-2.0 | `default-features = false`, from the registry |

All packages in the lockfile are MIT, Apache-2.0 or both, except `subtle` (BSD-3-Clause).
None is a procedural macro. On 31 December 2026 the OSV database had no entry for the pinned
crates, `ecdsa`, `rfc6979`, `elliptic-curve`, `primeorder`, `block-padding` or `crypto-bigint`.
The use of these crates in the sign-in service needs its own review. **Removal plan:** delete
the tool.

### Security key at sign-in: p256, aes and cbc (31 December 2026)

`crates/security-key-session` is the only user, with its own `Cargo.lock`. No image links it yet. The
standard for security keys (CTAP 2.3, 6.5) gives no choice: the PIN and the secret pass under a key agreed on P-256,
with AES-256-CBC and HMAC-SHA-256, and the key signs with ECDSA on P-256.

| Crate (exact pin) | Provenance/licence | Selection |
|---|---|---|
| `p256 =0.14.0` | RustCrypto/elliptic-curves; Apache-2.0 OR MIT | `default-features = false`, `ecdsa` |
| `aes =0.9.4`, `cbc =0.2.1` | RustCrypto; MIT OR Apache-2.0 | `default-features = false`, `zeroize`; `cbc` with `block-padding` |
| `hkdf =0.13.0`, `hmac =0.13.0` | the reviewed copies in `services/keyring/vendor/`; MIT OR Apache-2.0 | `zeroize` |
| `sha2 =0.11.3`, `zeroize =1.9.2` | already in use | no new version |

The lockfile has no package or version that the root lockfile and that of the simulated key do not have. `ecdsa` also
brings `hmac` 0.13.0 from the registry, for making signatures, which this crate never does; no secret reaches that copy.
The image SBOM needs one source for each crate, so the change that links this crate into an image first gives that
workspace a `[patch.crates-io]` to the vendored copy, and teaches the CI selector to read it: now the selector runs
everything when it finds one. The same change adds the licence notices of these crates to
`docs/legal/j20-crate-notices.json`. On 31 December 2026 the OSV database had no entry for any package in the
lockfile. The library builds for `x86_64-unknown-none` with the `soft` backends of `sha2` and `aes`.
Both forms of the PIN protocol were compared once with `python-fido2`, with random values: the same bytes.
Limits: the curve arithmetic was never independently audited. Keys, tokens and secrets are wiped on drop; copies of the
compiler on the stack are not. **Removal plan:** delete the crate; no disk format depends on it.

### Tables of a computer maker: AML interpreter and bit_field (1 January 2027)

`drivers/aml` is the only user, a library with host tests in its own workspace; no image
contains it. `tools/tests/test_aml_vendor.py` refuses every other package.

| Crate | Provenance/licence | Selection |
|---|---|---|
| `aml-interpreter` | the changed copy of rust-osdev `acpi` at `8f187a91` in `drivers/aml/vendor/`; MIT OR Apache-2.0 | the interpreter alone; seven of its eight dependencies are left out |
| `bit_field =0.10.4` | phil-opp/rust-bit-field; MIT OR Apache-2.0 | no dependency, build script or `unsafe`; `no_std` |

On 1 January 2027 the OSV database had no entry for `acpi` or `bit_field`. The interpreter has
`unsafe` code and no independent audit: it belongs in a process without other rights.
**Removal plan:** only `drivers/aml/src` knows its interface.

### Network services: smoltcp, rustls and spin (30 October 2026)

These external crates are confined to the independent workspaces of ring-3
network services, each with its own `Cargo.lock`; they are not in the kernel,
loader or root workspace. Provenance and build-script checks are recorded
with the component.

| Crate (exact pin) | Used by | Provenance/licence | no_std/transitive | Detailed source |
|---|---|---|---|---|
| `smoltcp =0.14.0` | `services/net-stack`, `services/net-broker` | smoltcp-rs/smoltcp; 0BSD | `default-features = false`, Ethernet/IPv4/TCP only; transitive `managed`, `heapless`, `hash32`, `byteorder`, `bitflags`, `cfg-if`, `stable_deref_trait` under the lockfile; since #2304 also `chacha20 =0.10.2` (`rng`, `zeroize`; MIT OR Apache-2.0) with `rand_core`, `cpufeatures` and `zeroize` | ADR-046 in `DECISIONS.md`, `services/net-stack/THIRD-PARTY.md` |
| `rustls =0.23.49` | `services/net-tls` | rustls/rustls; Apache-2.0 OR ISC OR MIT | `custom-provider` only, no `std`/ring/AWS-LC; transitive `rustls-webpki`, `rustls-pki-types`, `once_cell`, `subtle`, `untrusted`, `zeroize` | `services/net-tls/README.md` (dependency review) |
| `spin =0.12.3` | `services/net-tls` | zesterer/spin; MIT | `mutex,spin_mutex` only; no dependencies or build script | `services/net-tls/README.md` |
| `sha2 =0.10.9` | `services/net-broker` (N04 anchor chain, `durable.rs`) | RustCrypto/hashes; MIT OR Apache-2.0 | `default-features = false`, `force-soft`; transitive `digest`, `block-buffer`, `crypto-common`, `generic-array` (build script via `version_check`), `typenum`, `cpufeatures` (its `libc` dependency only on non-x86 targets), all at the versions already locked in the root `Cargo.lock` | `ADR-NET-ISSUER-20261125` amendment; same pin as `crates/app-package-core` |
| Dev-dependencies only: `rustls =0.23.49` features `aws_lc_rs,std,tls12`; `rcgen =0.14.12` (`aws_lc_rs`, no defaults); `aws-lc-rs =1.20.0` (feature `aws-lc-sys` only), transitive `aws-lc-sys 0.48.0` | `services/net-tls/tests/loopback.rs` (N03-T2 host test oracle, owner decision 23 November 2026) | [aws/aws-lc-rs v1.20.0](https://github.com/aws/aws-lc-rs/releases/tag/v1.20.0); aws-lc-rs ISC AND (Apache-2.0 OR ISC); aws-lc-sys ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0); rustls Apache-2.0 OR ISC OR MIT, rcgen MIT OR Apache-2.0 | Host-only; never in the normal or `x86_64-unknown-none` graph (`cargo tree -e normal,build`). aws-lc-sys build script compiles bundled C/assembly with a host C compiler. Not a native provider selection | `services/net-tls/README.md` (N03-T2 section) |

Unselected optional or platform packages (such as `ring`, `windows-*`) may
appear in `services/net-tls/Cargo.lock`; only the feature tree and compiler
output establish what is built. **Update policy:** versions remain exactly
pinned and `--locked`; an update requires its own PR with a lockfile diff,
repeated licence/build-script checks and the component gates.
**Removal plan:** each crate is confined to one service workspace; removal
means replacing that service or adapter without kernel, ABI or root-lock changes.

The recorded Linux development profile uses Rust 1.90.0, QEMU 10.0.2
(`1:10.0.2+ds-2+deb13u1~bpo12+1`) and matching OVMF 2025.02-8+deb13u1.
Rust came from static.rust-lang.org; Debian packages were verified through
signed InRelease, Packages SHA256 and package SHA256 and extracted locally
only. Metadata, URLs, binary/firmware hashes and host libraries are in
`verification/native-linux-toolchain/`. These are host tools, not new runtime
libraries of the independent kernel or object service.

N02 (27 October 2026) additionally uses only built-in `node:tls`, `node:net`
and the existing `node:crypto` API on Node 24.22.1/OpenSSL 3.5.9. No npm or
Cargo dependency was added. The separate system OpenSSL CLI **3.0.13**
generates temporary Ed25519 test certificates; that CLI does not perform
the hybrid TLS handshake. The handshake occurs in Node's OpenSSL **3.5.9**.
Runtime values, source hashes and test output are under
`verification/pqc-transport/`. No certificate/private key or production CA
in Git. TLS group X25519MLKEM768 is standardised in RFC 10024 (August 2026);
native protocol/library porting remains a separate dependency selection.

Investigated, **not installed/added**: `libcrux-ml-kem` and `libcrux-ml-dsa`
0.0.11, official repository `celabshq/libcrux`, Apache-2.0 and manifest Rust
minimum 1.89.0. Exact no_std features, Rust build scripts/SIMD selection,
transitive licences and the actual target build still need to be recorded
before inclusion. Project Rust version 1.90.0 alone is not compatibility
evidence. Partial formal-verification coverage is described in the library's
own documentation; no blanket constant-time or machine-code claim.
Sources and native budgets: `implementation/VERIFIABLE-SECURITY-AND-PQC.md`.

N01 (27 October 2026) uses the available Node.js 24.22.1 host runtime with
OpenSSL 3.5.9 and only built-in modules (`node:crypto`, filesystem and
test/process APIs). No npm package, Cargo dependency, external crypto
implementation or build script was added. Node/OpenSSL are development/
experimental tools, not a selected native Baryon OS runtime. AES-GCM,
randomness and authenticated-decryption APIs were checked against primary
Node v24 documentation; concrete versions/test evidence are in
verification/nas/report.json. Native crypto/TLS library selection, no_std
suitability, licence/supply-chain checks and key lifecycle remain separate
gates before that integration.

Execution status on 27 October 2026: Rust 1.90.0, r-efi 7.1.0, serde 1.0.229
and serde_json 1.0.154 were actually fetched and built. Root and quantum
lockfiles were generated. The emulator used was the permitted Windows
development variant QEMU 11.1.0 with its matching packaged CODE/VARS pair;
exact provenance/hashes and evidence limits are in DEVELOPMENT.md,
third-party/README.md and ../experiments/quantum/THIRD-PARTY.md. The original
selection table below is historical context; PROJECT-STATE.md describes
current verification.

M2–M4 add only local project crates: kernel-core 0.1.0 (frames/ELF/copy policy)
and capability-core 0.1.0 (fixed permission/IPC transactions). Both are
dependency-free/no_std and forbid unsafe in the library. The kernel
architecture/copy boundary contains justified unsafe/assembly; the project's
own crates have no external build script. At that M2–M4 baseline, root Cargo.lock retained r-efi
exactly 7.1.0 with the same checksum. No new external runtime library was
added for M2–M4; the later loader-only 7.2.0 update is recorded above. Core-source/host/target checks and current test-case limits
are in verification/m2-m4/.
M5 adds only local project crates `virtio-core 0.1.0`, `virtio-blk-driver 0.1.0`
and `block-protocol 0.1.0`. Both cores are dependency-free/no_std and forbid
unsafe; the driver depends only on virtio-core. The driver contains justified
PCI/MMIO/DMA unsafe, with no external build script. No external package was
added or changed in Cargo.lock. Protocol basis: OASIS VIRTIO 1.2; the code
is project-specific and contains no copied existing OS kernel. MPL-2.0 applies to
project-owned software within the scope defined in `../LICENSING.md` and
`../MPL-2.0-FILES.txt`; external components retain their own terms. M5 target/review evidence is in verification/m5/; the full gate passed.

Historical selection, revision 5 of 26 October 2026: the following table
describes the original preparation. Current builds and pins are above and
in PROJECT-STATE.md. Do not add fictitious lockfiles or firmware hashes.

| Selection | Role | Status |
|---|---|---|
| Rust 1.90.0 with bundled LLVM linker | Host compiler; UEFI and no_std kernel target | Recorded baseline, no claim to be the latest version; pin rust-toolchain.toml during B01 |
| r-efi =7.1.0, default-features=false | Small no_std UEFI bindings, not a loader/kernel | Official manifest checked; fetch, compatibility and transitive tree still to be tested |
| QEMU 10.0.14, pc-q35-10.0, qemu64, TCG | Reference emulator on host | Version investigated; practical compatible package route permitted and logged under boot specification |
| OVMF from edk2-stable202508, X64 RELEASE/GCC5 | Reference UEFI firmware | CODE/VARS must come from one matching build; record hashes of actual files |
| Python 3 | Inventory/build/test harness | tools/preflight.py present and executed; no external Python packages needed |
| HTML/CSS/JS | Local P2 product prototype | No framework, CDN, external assets or runtime network |
| qsim-core | Independent safe simulator core | Design: no_std+alloc, zero external dependencies |
| serde =1.0.229; serde_json =1.0.154 | JSON adapter for host quantum experiment only | Documentation pins; registry resolution still to be performed. Concrete recovery policy in QUANTUM-SPEC.md |
| Crypto library | Later ML-KEM-768/ML-DSA-65 integration | Parameters selected; choose library and concrete protocol binding only during the integration task |

For every dependency actually incorporated, record name, version/commit/hash,
primary source, licence, direct/transitive dependencies, build scripts,
maintenance/security reporting, host/guest/firmware role, no_std support,
rationale, update policy and removal plan. Verify actual resolver output
and record Cargo.lock; a documentation pin is not a successful build.

Do not adopt existing kernel code without an explicit scope change. Small
adopted algorithms/examples remain external source code: preserve provenance
and licensing. An AI rewrite does not remove those obligations.

Toolchain, firmware and build environment belong to the trust chain.
Reproducible builds demonstrate agreement between builds; they do not prove
that source code, compiler or hardware is free of backdoors.

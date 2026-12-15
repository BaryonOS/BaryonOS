# Q01 dependency and source registration

The simulator core has zero external dependencies. The host JSON adapter pins `serde =1.0.230` with derive and `serde_json =1.0.157`. `Cargo.lock` stores all registry checksums and exact transitive versions. [dependency-inventory.json](dependency-inventory.json) stores package metadata, upstream repository, minimum Rust version, build script hash and notice paths.

| Package | Version | Role | Licence / chosen route | Build script |
|---|---|---|---|---|
| serde | 1.0.230 | Host serialisation | MIT | Compiler version, private module in OUT_DIR |
| serde_core | 1.0.230 | Host serialisation traits | MIT | Compiler/target detection, private module in OUT_DIR |
| serde_derive | 1.0.230 | Compile-time proc macro | MIT | None |
| serde_json | 1.0.157 | Host JSON parser/encoder | MIT | Target arithmetic selection, private module in OUT_DIR |
| proc-macro2 | 1.0.107 | Compile-time macro infrastructure | MIT | Compiler probes; temporary OUT_DIR/probe files |
| quote | 1.0.47 | Compile-time code generation | MIT | Compiler version |
| syn | 3.0.9 | Compile-time Rust parser | MIT | None |
| unicode-ident | 1.0.27 | Compile-time identifier data | MIT and Unicode-3.0 | None |
| itoa | 1.0.18 | Host integer encoding | MIT | None |
| memchr | 2.8.3 | Host JSON byte search | MIT | None |
| zmij | 1.0.23 | Host number encoding | MIT | Compiler/optimisation profile |

The packaged manifests and six build script files have been read. The actions found in them are local compiler/target detection, generation of configuration/module code and temporary compiler probes. No install script, network download or system modification was found in those build scripts. The scripts remain part of the trusted development chain; this is not a complete code or supply-chain audit of all transitive source. Upstream notices have been copied unchanged to `third-party/`.

The primary documentation confirms the chosen serde versions and typed deserialisation: [Serde 1.0.230](https://docs.rs/serde/1.0.230/serde/), [Serde JSON 1.0.157](https://docs.rs/serde_json/1.0.157/serde_json/) and [Serde container attributes](https://serde.rs/container-attrs.html). `deny_unknown_fields` and typed structs remain active; there is no input via `serde_json::Value`, flatten or a disabled recursion limit. `Value` is used only in the test code to compare synthetic requests/results.

Maintenance: changes to direct pins and `Cargo.lock` are made deliberately, with a provenance/licence/build script check and a repeat of the full regression test. The fetched release versions are available and buildable; no full audit against a current advisory database has been performed. There is no claim that these versions are free of vulnerabilities. Removal plan: the host adapter can be removed/replaced without changing the dependency-free core; for own-OS integration a separate bounded IPC adapter of our own will be built.

serde_json 1.0.154 → 1.0.157 (10 December 2026, Dependabot): crates.io release of 7 December 2026 by the serde_json maintainer, licence `MIT OR Apache-2.0`, minimum Rust 1.71, not yanked; crate checksum `debc07d7854b58dfc9e9b75c1ed833dbc8fa7e5a1458fc0c7e33d217567eb9cc` equals `Cargo.lock`. The lockfile closure is otherwise unchanged. Both licence texts are byte-identical to 1.0.154, so the notice directory was renamed to `third-party/serde_json-1.0.157/` without content changes. The new build script was read: besides the arithmetic selection it now writes two generated private-module files into `OUT_DIR`; it runs no command and performs no network access. The upstream source changes concern `raw_value` parsing (feature not enabled here) and internal module naming. No advisory audit was run.

On 15 December 2026 the host adapter moved from Serde 1.0.229 to 1.0.230.
The registry archives of serde, serde_core and serde_derive match the locked
checksums and declare Rust 1.71 as their minimum. The first two build scripts
generate `OUT_DIR/private.rs` and query the compiler version. Both now use
`let ... else` for the version check. The inventory retains the existing
1.0.229 notice paths because each MIT and Apache licence file is byte-identical
to its 1.0.230 counterpart. The updated adapter was tested with Rust 1.100.0.

## SplitMix64

The deterministic sampler follows Sebastiano Vigna's [SplitMix64 source, 2015](https://prng.di.unimi.it/splitmix64.c), accessed on 27 October 2026. Upstream places the implementation in the public domain under CC0. The mix constants and order are preserved and tied to exact regression fixtures. For simulation only; not a cryptographic generator or physical quantum randomness source.

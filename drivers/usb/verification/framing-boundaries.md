# DRV-USB-FRAMING-BOUNDARIES

Basis `ab85d6339ce5bdddb10a2de171d0c1b04e4b62ff`, branch
`copilot/driver-usb-framing-boundaries`, 3 november 2026.
Alleen nieuwe `tests/framing.rs` en dit bewijsbestand; geen productieparser,
controller, enumeratie of kernel-/inputinterface gewijzigd.

Twee integratietests gebruiken uitsluitend de bestaande publieke
DescriptorIter/ParseError-API. Iedere bLength-waarde 0..255 wordt op alle
transferafkappingen getoetst, na nul, een of zeven geldige prefixdescriptors.
Fouttype, offset, remaining en lengte moeten exact kloppen. Geldige ranges
blijven aantoonbaar geleende slices met dezelfde pointer, type en payload.
Na eind/fout blijft de iterator gestopt. Een apart geldig-ogend suffix mag
na een foute lengte nooit alsnog worden blootgelegd.

```sh
export PATH=<home>/.cargo/bin:/tmp/nieuw-os-c-toolchain/bin:$PATH
export CC=/tmp/nieuw-os-c-toolchain/bin/cc
export CARGO_TARGET_DIR="$PWD/build/usb-framing"
cargo +1.90.0 test --offline --locked --manifest-path drivers/usb/Cargo.toml
cargo +1.90.0 fmt --manifest-path drivers/usb/Cargo.toml -- --check
cargo +1.90.0 clippy --offline --locked --manifest-path drivers/usb/Cargo.toml --all-targets -- -D warnings
cargo +1.90.0 build --offline --locked --manifest-path drivers/usb/Cargo.toml --release --target x86_64-unknown-none --lib
git diff --check
```

Definitief alle exit 0: 7 unit- en 2 integratietests, 0 doctests.
Eerste strict Clippy exit 101 wegens een overbodige vec in de nieuwe fixture;
vervangen door een array, daarna alle bovenstaande gates opnieuw uitgevoerd.
Geen installatie, dependencywijziging of rootworkspacewijziging.

Logs onder `/tmp/nieuw-os-usb-framing-`, SHA-256:

| Suffix | SHA-256 |
|---|---|
| `test.log` | `4eaaa39c9c85a0639f48582ccdcd83c3c05da751e4819f67f91edfdce897ecdc` |
| `fmt.log` | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| `clippy.log` | `1a3485d77aa140526df1d3907b34a4dfe315338ccd4c77eaae520c64749d8cef` |
| `none.log` | `c803d2904754d978837e455d2a7eaa651fca0947d683c37b4e43d067c32bb949` |

Bewijsgrens: pure transferbytes op de host. Geen USB-device, xHCI-rings,
enumeratie, class-policy of HID-input bewezen; geen nieuwe foundation.
Geen nieuwe VM-, fysieke of menselijke tests; librarybuild is geen uitvoering.
Geen nieuw criterium/scorepunten; centraal assessment bij integrator.
Revert van tests/bewijs raakt productiegedrag niet.

## Sanitisation note

Sanitisation note (2026-12-03T10:24Z): the local account's home path was replaced in place
with the placeholder `<home>/` under the C1 route of the owner sanitisation
decision (#667 issuecomment-7342729293). Rule R: each home-directory prefix of the local
account becomes `<home>/`; substitutions: 1. No other byte of the prior content
changed. This note is appended after it; the bytes before the blank line that
precedes this heading equal R(original).

Original bytes at base commit `53f26b44668067ce802620d42b4fec9bfa5bca9a`: git blob ID `0f919d5c8ab9bf93ce976360160dcf0fc4f6ecf9`,
SHA-256 `985b5b090658eaee7967ceb21b780570098a1b3f78e8734f66bfa2d1bb312cf5`. The new blob ID and SHA-256 of this file are recorded in
pull request #770 and its D3 assessment, because a file cannot record its own
hash.

This file is listed in no `SHA256SUMS` or manifest and no signature or
accepted criterion cites it. Its original blob ID is named only in five dated
issue274 inventories, which keep that original blob ID as a statement about
their own pinned commit; no workflow runs the issue274 checkers:

- `docs/verification/issue274-archive-entrypoints-20261118/coverage.json` (pinned to `221d0322fe4a53070eec72982d8382f4ee1cf47f`)
- `docs/verification/issue274-combined-language-20261118/coverage.json` (pinned to `2073e4affd8a46a4bd0a1b95bcb06f7c2b0062c2`)
- `docs/verification/issue274-combined-language-20261118/collector.json` (pinned to `2073e4affd8a46a4bd0a1b95bcb06f7c2b0062c2`)
- `docs/verification/issue274-hardened-integrity-20261118/output/coverage.json` (pinned to `c99c872d2a93372f1a514495153deaba7517bbd7`)
- `docs/verification/issue274-language-coverage-20261118/coverage.json` (pinned to `68757cd2a2f313972609f9573f6cc10d45541b85`)

The original bytes verify at base commit `53f26b44668067ce802620d42b4fec9bfa5bca9a` and at each inventory's own
pin. This is a sanitised file, not the original.

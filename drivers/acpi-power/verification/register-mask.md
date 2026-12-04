# DRV-ACPI-S5-REGISTER-MASK

Basis `ab85d6339ce5bdddb10a2de171d0c1b04e4b62ff`, branch
`copilot/driver-acpi-register-mask`, 3 november 2026.
Alleen nieuwe `tests/register_mask.rs` en dit bewijsbestand.
Geen productieparser, poweroff-I/O, kerneladapter of bevoegdheid gewijzigd.

De tests voeren echte publieke `parse_s5` uit op checksummed FADT/DSDT-fixtures.
Daarna wordt voor elk van de 64 A/B-sleeptypeparen elk van de 65536 mogelijke
huidige PM1-registerwaarden gecontroleerd voor beide banken: SLP_TYP exact de
eigen bankwaarde, SLP_EN aan, alle andere bits ongewijzigd en voorbereiding
idempotent. De tweede test controleert dat een afwezige PM1b-bank de primaire
instelling niet verandert. Geen register wordt werkelijk gelezen/geschreven.

```sh
export PATH=<home>/.cargo/bin:/tmp/nieuw-os-c-toolchain/bin:$PATH
export CC=/tmp/nieuw-os-c-toolchain/bin/cc
export CARGO_TARGET_DIR="$PWD/build/acpi-mask"
cargo +1.90.0 test --offline --locked --manifest-path drivers/acpi-power/Cargo.toml
cargo +1.90.0 fmt --manifest-path drivers/acpi-power/Cargo.toml -- --check
cargo +1.90.0 clippy --offline --locked --manifest-path drivers/acpi-power/Cargo.toml --all-targets -- -D warnings
cargo +1.90.0 build --offline --locked --manifest-path drivers/acpi-power/Cargo.toml --release --target x86_64-unknown-none --lib
git diff --check
```

Alle exit 0. 22 bestaande unittests en 2 nieuwe integratietests geslaagd;
1 bestaande externe-QEMU-tablefixturetest standaard genegeerd. Die genegeerde
test is niet als geslaagd geteld bij de standaardrun; de afzonderlijke
expliciete uitvoering hieronder slaagde wel.
0 doctests. Geen nieuwe dependency/toolinstallatie/rootworkspacewijziging.

Logs onder `/tmp/nieuw-os-acpi-mask-`, SHA-256:

| Suffix | SHA-256 |
|---|---|
| `test.log` | `f93597dad404083775d116fd377a587ae1ad91b22b96f754372a1bb1e8e24103` |
| `fmt.log` | `e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855` |
| `clippy.log` | `cba9652d19c5917e24049dec94f4bc8ca65692f486b608fb2813aea982d24d16` |
| `none.log` | `e636de838a1141513f6d0779b1b39a61f03b8bb496b6ad4f40f49947e5c39b5a` |

## Expliciete externe firmwarefixture

De vier gedocumenteerde invoervariabelen uit `verification/README.md` zijn
gebruikt. De bestanden waren aanwezig en hun hashes kwamen exact overeen
met het bewaarde captureverslag:

```sh
export NOS_ACPI_FADT=<home>/.copilot/session-state/b6c80d1bf5744c2e81c568572bf7c83d/files/h05-fw3/fadt.bin
export NOS_ACPI_DSDT=<home>/.copilot/session-state/b6c80d1bf5744c2e81c568572bf7c83d/files/h05-fw3/dsdt.bin
export NOS_ACPI_FADT_ADDRESS=2142736384 NOS_ACPI_DSDT_ADDRESS=2142740480
cargo +1.90.0 test --offline --locked --manifest-path drivers/acpi-power/Cargo.toml -- --ignored --exact tests::validates_external_qemu_tables_and_rejects_mutations
```

Exit 0: 1 externe-fixturetest geslaagd, 22 unittests en 2 nieuwe
integratietests uitgefilterd, niet opnieuw uitgevoerd door dit commando.
FADT (244 bytes) SHA-256:
`410716dfb169eaba296ed3c336028843b3cf9fce6ca7c179bb242199cfec9d1a`;
DSDT (8344 bytes):
`95bb7cd45de3e16a85206f9f50cb6597b3b8dd97ec4afef3e3004ef3170430e5`.
Log `/tmp/nieuw-os-acpi-mask-external.log`:
`ba2ff30eae9cbc7a054a0a9f4f97674cfd76f0ee0f17167b7718ff240836c87c`.
Dit hergebruikt eerder opgeslagen firmwarebytes op de host; geen nieuwe
guestcapture of eigen-OS-poweroffproef.

Bewijsgrens: pure hostfixtures/registerberekening, geen shutdown, firmware-
discovery, ACPI-method interpreter of autorisatie bewezen. Geen nieuwe VM-,
fysieke of menselijke tests; librarybuild is geen uitvoering. Geen nieuw
criterium/scorepunten; centraal assessment bij integrator.
Revert van tests/bewijs raakt productiegedrag niet.

## Sanitisation note

Sanitisation note (2026-12-03T10:24Z): the local account's home path was replaced in place
with the placeholder `<home>/` under the C1 route of the owner sanitisation
decision (#667 issuecomment-7342729293). Rule R: each home-directory prefix of the local
account becomes `<home>/`; substitutions: 3. No other byte of the prior content
changed. This note is appended after it; the bytes before the blank line that
precedes this heading equal R(original).

Original bytes at base commit `53f26b44668067ce802620d42b4fec9bfa5bca9a`: git blob ID `8df5c5f71b03d29cfffc94aa103e1b3701106061`,
SHA-256 `e6720fd572ee4e107cdba0cfe42f04014c0323fb94575a5d582f2b1c5c51456b`. The new blob ID and SHA-256 of this file are recorded in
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

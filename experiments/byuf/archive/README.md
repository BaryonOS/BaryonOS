# BYUF development record

These historical cases explain design choices. Use the
[current specification](../BYUF.md) and [release contract](../../../docs/implementation/BYUF.md)
for new work. Run archived code only on disposable synthetic inputs.

## Early reading, privacy and storage experiments

- [Portable projection](handoff/LONGEVITY.md), [member access](handoff/PARTS.md)
  and the adjacent tests measure selected reads, cheap copies, offline
  conflicts and bounded fallback reading. The parts script includes a
  minimal synthetic input for the selected member exercise.
- The [first prototype](prototype/baryon-format/README.md) used 64-byte
  alignment and a 192-byte prefix for 17 bytes of text. It has a different
  directory and framing from PRV1. The old reader must never be selected
  on failure of authenticated opening.
- [Streaming](research/STREAM.md), [sealed storage](research/PRIVACY.md)
  and [session lock](research/LOCK.md) used a separate database on the host.
  They describe the original experimental assumptions. The small edition
  descriptor did not contain the large data. For those scripts create a
  disposable `evidence/` directory here first. Python 3.14 and the Python
  cryptography package are host prerequisites for the combined cases.
- `research/page.py` and `research/recover.py` exercise a read-only
  host mapping and synthetic recovery cases. They make no kernel claim.

## Reconstruct the previous PRV1 reference

The delta preserves the earlier 1.0.0-rc.1 source without maintaining two
active parsers. Use this same revision of the repository. From its root
run the following commands in a new shell with the Rust dependencies cached.

```sh
set -eu
root=$PWD
e=$root/experiments/byuf
d=$(mktemp -d)
mkdir -p "$d/baryon-format/src" "$d/host/src" "$d/evidence"
cp sdk/baryon-format/Cargo.toml "$d/baryon-format/"
cp sdk/baryon-format/src/lib.rs sdk/baryon-format/src/tests.rs "$d/baryon-format/src/"
cp "$e/host/Cargo.toml" "$e/host/Cargo.lock" "$d/host/"
for file in adapter.rs baseline.rs main.rs; do cp "$e/host/src/$file" "$d/host/src/"; done
for file in BYUF.md verify.sh check.py fixtures.py bench.py independent.py restart.py evidence/inputs.b3; do
    cp "$e/$file" "$d/$file"
done
cd "$d"
git apply "$e/archive/prv1-rc1.patch"
cargo test --manifest-path baryon-format/Cargo.toml --offline --locked
```

The previous host script additionally requires Git object
`db5f0760f83e9e21bdf3a63bd55387d4d0291983` for service fixtures.
This delta reconstructs historical source including superseded locks.
Use it for source comparison only. Run the current [verification suite](../README.md)
for host comparisons with the maintained dependencies.

## Provenance and review boundaries

The SDK and cases use project-authored source and synthetic data. The
[SDK lockfile](../../../sdk/Cargo.lock) and [host lockfile](../host/Cargo.lock)
pin separate dependency graphs. Registry metadata reviewed on 20 December
2026 lists Apache-2.0 as an available licence for blake3 1.8.9,
chacha20poly1305 0.11.0, zeroize 1.9.2 and miniz_oxide 0.8.9.
The core selects the pure Rust BLAKE3 path. Build tooling includes
`cc` and build scripts. The optional tar 0.4.46 and zstd 0.13.6 host
comparison includes zstd-safe 7.4.2 and native zstd via zstd-sys
2.2.0+zstd.1.6.0. Their respective registry licence declarations are
BSD-3-Clause, BSD-3-Clause and BSD-3-Clause AND BSD-2-Clause for the
three zstd packages. The two lower-level packages use build scripts.
Keep this comparison out of the SDK. The lock update addresses
[RUSTSEC-2026-0391](https://rustsec.org/advisories/RUSTSEC-2026-0391.html),
[RUSTSEC-2026-0398](https://rustsec.org/advisories/RUSTSEC-2026-0398.html)
and [RUSTSEC-2026-0403](https://rustsec.org/advisories/RUSTSEC-2026-0403.html).
Review distribution notices, transitive sources, build scripts and the
selected feature set for the actual shipping package.

Initial publication search references, 20 December 2026 UTC, for later
claim and jurisdiction review include
[EP1374009A2](https://patents.google.com/patent/EP1374009A2/en) and
[EP3241148A1](https://patents.google.com/patent/EP3241148A1/en) for section
protection, [EP2710510A2](https://patents.google.com/patent/EP2710510A2/en)
for shared deduplication, [EP3734457B1](https://patents.google.com/patent/EP3734457B1/en)
for redundancy placement and [WO2019227749A1](https://patents.google.com/patent/WO2019227749A1/en)
for metadata parsing. These are search leads. The reference uses independent
key domains, a flat directory and redundancy within a single transfer file.
No legal status, non-infringement, name availability or distribution
clearance follows from this list.

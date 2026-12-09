# Independent build comparison for the selected image

Source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`; profile
`native-system-materiaal` with the `framebuffer` loader; Rust compiler
`1.100.0 (0ef1bc386 2026-11-09)`. The [selected artifact](../../legal/j00-build-identity.json)
was re-downloaded and passed the [20-file and seven-ELF check](../j-image-2026-12-03/recheck_image.py)
with exit 0. The comparison [record](../../legal/j20-rebuild-comparison.json)
is produced by [compare_rebuild.py](compare_rebuild.py).

A clean detached checkout at the exact source commit was built twice with
separate ignored build and Cargo target directories. The local Rust launcher
was unavailable; a temporary wrapper removed the `+1.100.0` argument and
called the installed 1.100.0 compiler and Cargo binaries directly. The first
attempt used an external `NOS_BUILD_DIR` and exited 1 because the project
requires build output inside the checkout. The next attempt exited 1 because
the wrapper covered Cargo but not `rustc +1.100.0`. After covering both
commands, two complete `tools/build.py --kernel-feature
native-system-materiaal` runs exited 0. Both generated manifests recorded
the same source fingerprint as the selected CI build:
`552400ef402395da82391c8cce64bb6134cf711b4de1ee94806d46c848483186`.

The two local builds have identical kernel and loader SHA-256 values despite
different build and target directories. The loader also matches the published
image: `7605019d8060e46a93c8aaed06f5644c7ec5852f315a4934189f17b2176934d2`.
The local kernel is
`3ef3f559012ff94a0c5ab17df56440d0e95e09560500a82dbde9ead2efb49bc8`;
the published kernel is
`486a403b1da4310fadfb010393778ee60398e8e6b7238589bb12eaf6d06fcf9a`.
All seven embedded user ELF spans differ; their offsets, sizes and both
hashes are in the comparison record. The file-backed `PT_LOAD` segments of
`desktop-init` are identical; its symbol metadata differs. The other six
embedded ELFs have differing load segments. The cause of the
cross-environment difference is unresolved. A successful build does not meet
the J-50 hash reproduction condition.

The host provides different OVMF and SeaBIOS package versions from the
original CI run. **NOT RUN:** rebuilding the complete ZIP package, comparing
the full package SHA-256, or claiming R03 independent-environment acceptance.
Those checks need the exact firmware packages and a resolved kernel-byte
difference. Product build changes remain outside J's write set while GOLF is
open.

The comparison command, from the J dossier checkout, was:

```sh
python3 -B docs/verification/j-rebuild-2026-12-04/compare_rebuild.py \
  ARTIFACT_ZIP FIRST_REBUILD_DIR docs/legal/j20-rebuild-comparison.json \
  SECOND_REBUILD_DIR
```

It exited 0 and reported `source=match loader=True kernel=False
embedded=0/7`. The command verifies the recorded mismatch; exit 0 does not
mean that the image was reproduced. The build commands used the project
launcher with `NOS_BUILD_DIR` and `NOS_TARGET_DIR` set to ignored directories
inside the detached checkout, and `PATH` prefixed with the temporary pinned
toolchain wrappers. The raw local logs remain uncommitted.

For a source checkout at the stated commit, after setting `WRAPPER_DIR` and
`PINNED_TOOLCHAIN_BIN` to the local 1.100.0 executables, the two successful
build invocations had this form; the second substituted `build-alt` and
`target-alt` for the two output directories:

```sh
PATH="$WRAPPER_DIR:$PINNED_TOOLCHAIN_BIN:$PATH" \
NOS_BUILD_DIR="$PWD/build" NOS_TARGET_DIR="$PWD/target" \
CARGO_TARGET_DIR="$PWD/target" \
python3 -B tools/tokenguard.py run --output bounded -- \
  python3 -B tools/build.py --kernel-feature native-system-materiaal
```

Both invocations exited 0. `git status --short --branch` showed a clean
detached source checkout before the build. The host package query
`dpkg-query -W -f='${Package} ${Version}\\n' ovmf seabios qemu-system-x86`
exited 0 and showed OVMF `2025.11-3ubuntu7.4` and SeaBIOS
`1.17.0-1ubuntu1`, unlike the pinned CI versions. A deliberately incorrect
artifact input to the comparison command was rejected with exit 1.

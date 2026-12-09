# Independent image-byte recheck and embedded ELF map

**Rechecked:** 2026-12-03 UTC by the Codex Specialist J session, independently
of the earlier Claude Specialist J inspection recorded in
[#849](https://github.com/BaryonOS/BaryonOS/issues/849#issuecomment-7391100527).
The selected image is the Windows QEMU test bundle from CI run
[`47190811676`](https://github.com/BaryonOS/BaryonOS/actions/runs/47190811676),
artifact `15768601508`, source commit
`7c42143e63d06b5487a0a48542f97f59f6082bb0`, profile
`native-system-materiaal`. This is a byte and component-identity recheck, not
an independent J-50 legal/package audit or a fresh build.

| Check | Rechecked result |
|---|---|
| Artifact archive SHA-256 | `d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2` |
| Inner `NieuwOS-Testversie-Windows-QEMU.zip` SHA-256 | `ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf` |
| Inner ZIP entries | 20 regular files; checked against path traversal and symlinks before extraction |
| Per-file SHA-256 and length | 20/20 equal the earlier [J-00 hash list](../../legal/j00-observed-hashes.txt) |
| CI reports artifact SHA-256 | `31f76a96a613fb4749f82dafa8adbc862ac16f8a484f83d067f888023e56dec6` |

The artifact was downloaded with `gh api
repos/BaryonOS/BaryonOS/actions/artifacts/15768601508/zip` (exit 0).
`sha256sum` on the archive returned exit 0. A Python `zipfile` read verified
the single outer entry, rejected absolute, parent and symlink inner entries,
extracted 20 files, and hashed every byte (exit 0). The same check is captured
in [recheck_image.py](recheck_image.py) for another reader to run.
The reports artifact was downloaded through the equivalent API endpoint for
`15768277060` and hashed (exit 0); it contains preview-run evidence, not the
seven userspace build reports. The package hashes match the earlier J record;
this demonstrates that a second reader reproduced the image hash.
`recheck_image.py` returned exit 0 on a fresh download. Flipping one byte in
a copy of the outer archive made the same command reject it with exit 1 at
the outer digest check.

## Seven embedded ring-3 ELF files

The exact `esp/kernel.elf` has eight ELF64 headers: its own at offset 0 and
seven embedded at the offsets below. For each embedded header, the ELF section
header table ends exactly at the next header, except for the last, whose
length was determined from its own section table. The bytes were carved and
hashed, then `nm -C` symbols identified the binary. The
[`native-system-materiaal` build route](https://github.com/BaryonOS/BaryonOS/blob/7c42143e63d06b5487a0a48542f97f59f6082bb0/tools/build_materiaal.py)
selects the same seven binaries.

| Embedded binary | Offset in `kernel.elf` | Bytes | SHA-256 of exact embedded ELF |
|---|---:|---:|---|
| `desktop-init` | 183200 | 41816 | `55f8fe63027fc6d323ed28daf87ed5aef65b122010103a21e724b4832b01f548` |
| `keyring-service` | 225016 | 109872 | `4bccae8d4b8f195f96dc5c20ae78ce27a6a67e57449fce159d4bffef3d5a4288` |
| `volume-service` | 334888 | 98640 | `506c69b14e50ab9c01850d89ece3873e1fe99dd0a09d61f71b8bd852d3768aa6` |
| `materiaal-app` | 433528 | 527768 | `f60aadf79ae48d4ccdea237ab2abdab6462a65f74fe4f795c2d683997d029476` |
| `native-compositor` | 961296 | 79816 | `2c5d0bc54b5358c723e0a16fff0b068e9efbebf235c091923ce824f993a4739b` |
| `input-source` | 1041112 | 37792 | `8e5b6e013609b6da039d11057d30949852237821357b34f037b6f0f1c327ec65` |
| `input-policy` | 1078904 | 58336 | `56f57a7bbb1117ff2426613946b89e34e96b578ef5cfd4a890ec546fa58b4d89` |

`desktop-controller`, `keyring-app` and `volume-app` are built by `--bins`
for their source packages but are not selected by this profile's
`build_materiaal.py` specification; they are build-only for this image.
The `hid-probe` and window-session binaries are outside this profile.

**Evidence limit:** The symbol mapping names each embedded ELF, but a
Cargo package closure can overcount code removed during linking. This receipt
does not identify every linked crate or firmware module, compare source
licences, reproduce the build, or validate an SPDX document. Those remain
J-10 through J-50 work.

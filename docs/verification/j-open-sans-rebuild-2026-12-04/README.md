# J-20 Open Sans atlas regeneration

**Selected source:** `7c42143e63d06b5487a0a48542f97f59f6082bb0`.
**Selected artifact:** Actions artifact `15768601508` from run `47190811676`, outer SHA-256 `d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.
The source checkout must be at that commit, and the archive must be the exact downloaded artifact. The [machine-readable record](../../legal/j20-open-sans-regeneration.json) pins inputs, tool versions and output hashes.

The two original font files were retrieved from the Debian `fonts-open-sans` [1.11-2 source package](https://sources.debian.org/src/fonts-open-sans/1.11-2/): [Regular](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Regular.ttf) and [Semibold](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Semibold.ttf). Their SHA-256 values match the selected source's font provenance file. The temporary generator copy changes only its two fixed font directory literals. The product source and asset files are read-only and compared to their committed bytes.

Run the following from the J checkout after setting each placeholder to the corresponding existing local file or executable. `RUSTFMT` denotes the direct rustfmt executable; the snap launcher did not run in this environment.

```sh
curl -L --fail --silent --show-error --max-time 20 -o "$REGULAR_TTF" https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Regular.ttf
curl -L --fail --silent --show-error --max-time 20 -o "$SEMIBOLD_TTF" https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Semibold.ttf
sha256sum "$REGULAR_TTF" "$SEMIBOLD_TTF"
python3 -B docs/verification/j-open-sans-rebuild-2026-12-04/audit_atlas.py "$SOURCE_CHECKOUT" "$ARTIFACT_ZIP" "$REGULAR_TTF" "$SEMIBOLD_TTF" "$RUSTFMT" --check
```

| Check | Exit | Observation |
| --- | ---: | --- |
| Both `curl` downloads | 0 each | SHA-256 `e64e508b2aa2880f907e470c4550980ec4c0694d103a43f36150ac3f93189bee` and `aa3b0ef53db12e3d45094030cac0e69d384e44cc5978643dd4390041cad546e2`; `sha256sum` exit 0. |
| `audit_atlas.py ... --write` | 0 | Created the pinned record from Pillow 12.1.1, FreeType 2.14.2 and rustfmt 1.11.0-stable. |
| `audit_atlas.py ... --check` | 0 | Generated atlas SHA-256 `a4e3efa8027d5eba26bea742f7350bda34380cab9d77030d21481cb06c5f2e07`, formatted table SHA-256 `65f52768f2719b5a23bd0499a44d4472b5558f85e8cc93c69e8125eb88bc2950`, both identical to selected source; atlas occurs at exact published-kernel offset 460480. |
| `audit_atlas.py` with the J checkout as source | 1 | Rejected wrong source commit. |
| `audit_atlas.py` with an unrelated regular-font input | 1 | Rejected wrong font bytes. |
| `audit_atlas.py` with an unrelated artifact input | 1 | Rejected wrong outer archive digest. |

The output establishes this one atlas and formatted table for the pinned inputs and environment. It does not reproduce the whole image, identify every included glyph source, resolve the Open Sans notice, or establish that a different toolchain yields the same bytes. **NOT RUN:** a fresh full-image build for this subtask; the earlier [build comparison](../../legal/j20-rebuild-comparison.json) already demonstrated that the exact published kernel and seven embedded ELFs do not reproduce.

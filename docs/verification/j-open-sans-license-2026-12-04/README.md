# Exact Open Sans licence and notice comparison

**Selected source:** `7c42143e63d06b5487a0a48542f97f59f6082bb0`. **Selected artifact:** Actions artifact `15768601508` from run `47190811676`, outer SHA-256 `d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.

The source inputs are Debian's [fonts-open-sans 1.11-2 package](https://sources.debian.org/src/fonts-open-sans/1.11-2/): [Regular TTF](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Regular.ttf), [Semibold TTF](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Semibold.ttf), [Apache License.txt](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/Apache%20License.txt) and [debian/copyright](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/debian/copyright). Inputs were retrieved 2026-12-04 UTC. The [machine-readable record](../../legal/j20-open-sans-license.json) pins their hashes and the exact selected package hashes.

From the J checkout, after setting the local variables to the selected source checkout, exact downloaded artifact and separately downloaded original files:

```sh
curl -L --fail --silent --show-error --max-time 20 -o "$ORIGINAL_LICENSE" 'https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/Apache%20License.txt'
sha256sum "$ORIGINAL_LICENSE"
cmp -s "$ORIGINAL_LICENSE" docs/legal/j20-open-sans-apache-source.txt
python3 -B docs/verification/j-open-sans-license-2026-12-04/audit.py "$SOURCE_CHECKOUT" "$ARTIFACT_ZIP" "$REGULAR_TTF" "$SEMIBOLD_TTF" "$ORIGINAL_LICENSE" --check
```

The first sandboxed licence download exited **6** because DNS was unavailable; the network-enabled retry exited **0**. The `debian/copyright` retrieval, `sha256sum`, preservation `cmp`, audit `--write` and audit `--check` each exited **0**. The preserved original SHA-256 is `283ea6cc2997a1a70da0049e09adf9317bb60ca1b51279b65196b83a69e1996b`. The package copy SHA-256 is `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`. The exact-byte comparison is false; the whitespace-token sequence is equal. The notice refers to `licenses/Apache-2.0.txt`, absent from the package, while the actual path is `licenses/OpenSans-Apache-2.0.txt`.

Wrong-source, wrong-artifact, wrong-Regular-font and wrong-original-licence inputs each exited **1** as expected. The [case judgement](../../legal/j20-open-sans-license.md) separates the J-50 byte-identity and notice-accuracy conditions from the Apache-2.0 section 4 terms.

**NOT RUN:** a corrected release-package build, a fresh full-image build, or an external legal opinion. No conclusion about the other licences, component inventory or whole-image redistribution follows from this Open Sans check.

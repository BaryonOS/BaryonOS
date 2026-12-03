# Specialist J F1 verification receipt

**Time:** 2026-12-03T21:52:21Z UTC. **Examined release:**
[`ci-qemu-apt-20261111-r2`](https://github.com/BaryonOS/BaryonOS/releases/tag/ci-qemu-apt-20261111-r2).
This is the initial J inspection, not the independent J-50 recheck. The
[F1 assessment](../../legal/j10-f1-public-qemu-apt.md) states the scoped
verdict and the exact hashes.

| Check | Result | Evidence limit |
|---|---|---|
| `gh release view ci-qemu-apt-20261111-r2 --json tagName,name,isPrerelease,createdAt,publishedAt,assets` | Exit 0 | GitHub metadata at inspection time |
| `gh release download ci-qemu-apt-20261111-r2 --dir <empty-directory>` | Exit 0 | Downloaded the five published assets |
| `sha256sum -c SHA256SUMS` | Exit 0; four named assets OK | Release's own checksum manifest, not an independent release signature |
| `tar -tf qemu-apt-noble.tar` and `tar -tf qemu-apt-resolute.tar` | Exit 0 each | Entry names, including 89 and 113 `.deb` files |
| `tar -xOf <tar> ./SOURCES.txt \| sha256sum` | Exit 0 for each tar; hashes equal the external source-list assets | Internal/external list identity |
| `tar -xOf <tar> <exact SeaBIOS member> > <deb>` | Exit 0 for each tar | Extracts only the two named packages |
| `dpkg-deb -c <deb>` and `dpkg-deb -x <deb> <empty-directory>` | Exit 0 for each package | Package entry list and copyright file; no general dependency inventory |
| Search tar member names for `base-files`, GPL/LGPL text and `COPYING` | Exit 1 for both `rg` searches (no matching member) | Search of tar entry names only; SeaBIOS `.deb` contents checked separately |
| `python3 -B scan_deb_license_texts.py qemu-apt-noble.tar qemu-apt-resolute.tar` | Exit 0; 89 + 113 `.deb` files parsed, no named common-licence file or full GNU text candidate | Scans package documentation for a GPL/LGPL heading and end marker; unusual placement or different text format remains possible |
| `curl -L -I` for six SeaBIOS source URLs | Exit 0; HTTP 200 for all six | Availability at the recorded time only |
| `curl -fLsS` for the six source files, then `sha256sum` | Exit 0; all six match their release `SOURCES.txt` records | Source bytes and version mapping, not a build reproduction |
| Read both `.dsc` version and SHA-256 fields | Exit 0; both list the downloaded orig and Debian tar hashes | Source package self-consistency |

An initial attempt to pipe a `.deb` stream directly into `dpkg-deb -c -`
failed because this invocation did not accept the stream. It supplied no
evidence; the exact packages were then extracted and inspected successfully.

**NOT RUN:** a build from these source packages, all-package copyleft review,
long-term availability check, independent second-verifier check, native QEMU
execution, or a release correction. The first four are required for later
J-10/J-50 work; native execution is outside this F1 legal question.

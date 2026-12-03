# J-10/F1 — public QEMU APT release and SeaBIOS source obligations

**Recorded:** 2026-12-03T21:51:39Z UTC. **Status:** Specialist J internal
assessment; the project owner decides distribution. **Scenario:** an anonymous
recipient downloads either tar from the public
[`ci-qemu-apt-20261111-r2`](https://github.com/BaryonOS/BaryonOS/releases/tag/ci-qemu-apt-20261111-r2)
prerelease. The release says that these are CI Ubuntu package mirrors rather
than BaryonOS releases. That description does not remove obligations arising
from conveying third-party packages. The Netherlands is an unconfirmed
jurisdiction assumption (D4); the licence conditions below are examined as
written, without asserting a country-specific infringement conclusion.

## Task, invariant and evidence limit

F1 asks whether this public release meets the same GPL-3.0 §6 Corresponding
Source condition raised by the Windows QEMU bundle. The invariant is that a
source URL is assessed separately from the duty to include licence texts and
to keep source available. This record changes only J's dossier. Acceptance
checks are the release SHA256SUMS verification, tar and `.deb` inventories,
source-list/hash reconciliation, the six source downloads, and a review of
the applicable primary licence text. These checks cover SeaBIOS in two tar
assets at the recorded time. They do not prove future source availability,
the complete copyleft inventory of all 202 `.deb` files, or a supported OS
release.

## Observed distribution

| Asset | SHA-256 from the release, rechecked | SeaBIOS package | Source list |
|---|---|---|---|
| `qemu-apt-noble.tar` | `f54c031bb8006aca7e8dab3dbd6e457e075e7b29d466a1df478bb0e55c4617d8` | `seabios_1.16.3-2_all.deb` | `qemu-apt-noble-SOURCES.txt` |
| `qemu-apt-resolute.tar` | `45026b9633ac5b09848ddf7987828d7ee4b01feb97df2c6f350f7a7332001b39` | `seabios_1.17.0-1ubuntu1_all.deb` | `qemu-apt-resolute-SOURCES.txt` |

`SHA256SUMS` verifies both tars and both external source lists (exit 0).
Each tar also contains a byte-identical internal `SOURCES.txt`: noble hash
`b3101b7bb002a4bac0c829673da55e4e4788a0cc8a51124c511926a4943d4af6`,
resolute hash
`eed481dad825e5744559eee325d044f9b381ce2d2de5a3625f09fe6b41aa7800`.
The tars contain 89 and 113 `.deb` files, respectively. Their SeaBIOS packages
have SHA-256 `cac4e59a66c834d19cae751c22ab3a0391c22f78010fd11aa2e3fe630e6bc0e0`
and `edb9faf3a6ab0ae2eb9eb8283a7d514c1942ab920aa6836bf4639ee8be32eec1`.
The embedded `copyright` files are byte-identical and name LGPL-3 for the
firmware source; they point to the standard Debian system licence location.
Neither SeaBIOS `.deb` includes the full GPL-3.0 or LGPL-3.0 text. Neither tar
has a standalone GPL/LGPL text or a `base-files` package containing the
standard Debian licence files. A scan of all 202 `.deb` payloads found no
named common-licence file or documentation file containing both a GNU GPL/LGPL
heading and the end-of-terms marker (zero parse failures). The scan is
[reproducible](../verification/j-f1-2026-12-03/scan_deb_license_texts.py),
but it cannot exclude an unusual licence copy stored outside package
documentation. These are `j-observed` findings from downloaded
release bytes; the release metadata and description are `upstream` GitHub
records.

## Corresponding Source check

The source lists give the exact Ubuntu `.dsc`, upstream tar and Debian patch
tar for both versions. All six URLs returned HTTP 200 on 2026-12-03 UTC.
Downloaded bytes match the listed SHA-256 values and each `.dsc` lists the
matching upstream and Debian tar hashes:

| SeaBIOS source package | `.dsc` SHA-256 | Upstream tar SHA-256 | Debian tar SHA-256 |
|---|---|---|---|
| `1.16.3-2` | `1a95960c0f7e5c5a4c04bed1b5c3359b7518099b15a4ab8e8d37f50b8c3f6b36` | `374dd8f6938e1673b084de4b2964514f7f9fd1b60eca1c12066c484d26286272` | `237583c39828f9f5f7bb6f40ba2321f632911ea9891ddc79f54d5e4f0c7b726d` |
| `1.17.0-1ubuntu1` | `42609fa79714c46dade5e556ac0f16305f09b8adf5495435ed8f5b1d80eea6a4` | `5159a35fac5c1579dd5d702001033c826ce45d30d3bd657ec1b2695455997712` | `7702c3de0b1509619fac7afed32237d03ffc4e78e7bebe968b5b84dcdf8e9729` |

**Primary rule:** Free Software Foundation, [GPL version 3](https://www.gnu.org/licenses/gpl-3.0.en.html),
29 June 2007, §§4 and 6(d), and [LGPL version 3](https://www.gnu.org/licenses/lgpl-3.0.en.html),
29 June 2007, preamble and §0. LGPL-3 incorporates GPL-3.0. Section 6(d)
allows source on a different server with equivalent free copying facilities
and clear directions next to the object code; the distributor remains
responsible for its continued availability. The external source-list assets,
the identical copies inside the tars, exact version mapping, hashes and
current HTTP 200 responses support source access under §6(d) **at this
observation time**. The project has not demonstrated that it can maintain
equivalent access for the required duration if Ubuntu removes the exact
files. A project-controlled immutable source copy next to the tars would
close that operational gap.

**Separate licence-copy rule:** GPL-3.0 §4 requires a copy of the GPL text
with the program; the LGPL permissions must be conveyed as well. A Debian
system path printed in a `copyright` file is not a copy in either downloaded
tar. The standalone public release therefore fails this requirement on the
examined bytes. The fact that a target Ubuntu host may already have standard
licences installed does not change what this release gives its recipient.

## Verdict and smallest remedy

**Verdict for the two current public tar assets: not permitted in this
scenario.** The GPL-3.0/LGPL-3.0 licence-copy condition is not met. The
source-list mechanism supports §6(d) at the observed time, but ongoing
availability and a complete Corresponding Source review remain open; no
unqualified §6 compliance is claimed. This judgement applies only to
SeaBIOS in the examined release, not to all other packages.

The smallest package-preserving remedy is to add the unmodified GPL-3.0 and
LGPL-3.0 texts next to both tar downloads and inside the reissued tars, and
to maintain an exact, hash-checked copy of each three-file SeaBIOS source
package at a durable public location with clear directions beside the object
code. Publish corrected assets under a new release identity rather than
silently replacing the existing hashes. An alternative is to stop distributing
the SeaBIOS packages. D2 belongs to the project owner; the packaging change
belongs to R after GOLF. The present release remains publicly downloadable
until a separate owner decision changes it.

## Remaining F1 limits

- The source tarballs were hash-verified and matched to the `.dsc` records;
  their build scripts were not independently executed or compared with the
  binary build environment.
- The other 200 `.deb` files, including QEMU's GPL-2.0 obligations and further
  firmware licences, require a separate package-by-package inventory.
- The release description's claim of two identical independent builds was
  not repeated by J.
- The owner has not chosen D2 or confirmed D4. No release correction or
  publication decision is inferred from this report.

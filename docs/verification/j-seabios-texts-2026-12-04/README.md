# SeaBIOS original licence text audit

This check is bound to source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`
and the selected Windows QEMU test artifact with SHA-256
`d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.
It also identifies the SeaBIOS source versions used by the two public
`ci-qemu-apt-20261111-r2` tar assets. The source files are retrieved from the
[Ubuntu SeaBIOS archive](https://archive.ubuntu.com/ubuntu/pool/main/s/seabios/)
and pinned in [the machine-readable record](../../legal/j20-seabios-original-texts.json).

The audit compares each downloaded `.dsc`, upstream `.orig.tar.gz` and Debian
patch tarball with its pinned SHA-256, verifies that each `.dsc` lists the
other two exact files and sizes, and compares `COPYING` and `COPYING.LESSER`
from both upstream tarballs with the [preserved GPL-3.0 text](../../legal/j20-seabios-COPYING.txt)
and [LGPL-3.0 text](../../legal/j20-seabios-COPYING.LESSER.txt). The two
versions have byte-identical copies. It rechecks the selected artifact and
the SeaBIOS copyright entry, and finds no separate full GPL/LGPL text file or
exact upstream text bytes anywhere in that package.

## Recheck

Download the six files named in the record from their recorded URLs, verify
the recorded SHA-256 values, and supply their paths in this order:

```text
python3 -B docs/verification/j-seabios-texts-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP DSC_1163 ORIG_1163 DEBIAN_1163 DSC_1170 ORIG_1170 DEBIAN_1170 --check
```

`SOURCE_CHECKOUT` must have the recorded source commit at HEAD. `ARTIFACT_ZIP`
is the downloaded Actions artifact, not the inner ZIP. On 2026-12-04 UTC,
the record-writing run and a separate record-checking run each exited
`0`: `versions=2 original_texts=2 identical_across_versions=true
selected_package_texts=false`. Three negative checks each exited `1`: using
the current J checkout as source, substituting a non-artifact JSON file for
the artifact, and substituting that JSON file for the 1.16.3 upstream tarball.
The failures respectively reported source-commit mismatch, outer artifact
digest mismatch and upstream tarball digest mismatch.
`git diff --cached --check` exited `2` because the unchanged upstream LGPL
text has trailing spaces on two lines. Altering those bytes would invalidate
the original-text hash. The same check excluding the two original upstream
text files is the whitespace gate for J-authored material.

## Evidence limit

The `.dsc` OpenPGP signatures were **NOT RUN** through signature verification.
The source trio and text hashes are pinned, but this check does not establish
publisher identity cryptographically. It does not recheck the public tar
contents; the [F1 audit](../../legal/j10-f1-public-qemu-apt.md) covers those
separately. Keeping original texts in the J dossier does not put them in the
distributed package, provide Corresponding Source under GPL-3.0 section 6,
or resolve the project owner's D2 decision. The selected test-image verdict
remains **not permitted in this scenario** under the facts and sources in
the [J-00 assessment](../../legal/j00-bundle-redistribution.md).

# PROVENANCE — sanitised copies of the A platform records of 3 November 2026

**Sanitised copies, not the originals.** On 2 December 2026 the nine top-level records
`docs/verification/platform-*-20261103.md` were sanitised in place under the project-owner decision
on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293), following the assignment
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249) and the route B approved for
K's groups (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671). B's ruling on
records bound only through snapshot lists is pending
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347762672), so the stricter
sanitised-copy route with this record is used, not C1. The original bytes remain in the repository
history at `cd1cea254351dd056cc452fddbe93632e4d8a674`.

## Classification

- These records are single files, not an evidence group; no `SHA256SUMS`, manifest or `PROVENANCE`
  file binds them, and none is signed or cited in `docs/progress.json`.
- References by hash (search of `main` for the full SHA-256 and git blob ID of every changed file):
  only the `protected_exclusions` lists of these issue274 snapshot records, which record each file's
  blob ID as it was at their own source commits. They are **commit-bound inventories**, are not
  changed here, and keep citing the originals:
  - `docs/verification/issue274-language-coverage-20261118/coverage.json`
  - `docs/verification/issue274-combined-language-20261118/collector.json`
  - `docs/verification/issue274-combined-language-20261118/coverage.json`
  - `docs/verification/issue274-hardened-integrity-20261118/output/coverage.json`
  - `docs/verification/issue274-archive-entrypoints-20261118/coverage.json`

  Verification route: `git rev-parse cd1cea254351dd056cc452fddbe93632e4d8a674:<path>` equals the `blob` recorded there and
  `original_blob` in the table below.
- References by path only (unchanged, still valid because the paths are unchanged):
  `docs/design/suite/CAPABILITY-MATRIX.md`, `docs/implementation/NATIVE-IMAGES.md`,
  `sdk/examples/image-viewer/README.md` and the historical records in
  `docs/verification/suite-s1-capability-matrix-20261114/`.
- Regeneration was not used: these are dated prose records of manual runs on 3 November 2026; a rerun
  on a later tree would be new evidence, not a replacement.

## What changed

- Local account paths: the Linux home directory of the account became `<home>`; the GitHub user name
  inside one local directory name became `<user>`. Ten lines in nine files; no other byte changed and
  no dependent hash exists.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once
in a disposable directory holding the nine unsanitised records of the base commit and a byte-identical
copy of the tool; the outputs were copied back over the originals. The two values are supplied
privately and appear nowhere in the repository. The tool is identified by its git blob ID
`1ea611420602895d76519dddaba3f90485a579c8`, the tool reviewed on #699
(`docs/verification/gui-idle-20261102/sanitise_paths.py` there); one copy is kept here because #699
has not landed. `provenance.json` is the machine-readable form of this record. Check: re-running the
tool on the original blobs reproduces `sanitised_sha256` for every file.

## Files (9)

| File | Original git blob | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `platform-csv-table-20261103.md` | `6701598c75042d40ac99a6b0572640ea23b241ae` | `2b407b29461d7cc9cb020983afb38806d8d5c555179e262c36ecedb529235874` | `d890272644373e31429a71aa0310eb1ce61c7c43c0a0348a61c1a89d8eee0ca8` |
| `platform-docx-export-20261103.md` | `54b66a0d167dc435775c9964e4fa6ff05173dd93` | `3e7c02b4f210e1ce6ff03d4109ee3bd72c656a4ff6842973c4e7a3bf311fedef` | `362189f2605310bca0648abc03e0e575da0368458991d3cbfc5690a825d0f2f0` |
| `platform-docx-import-20261103.md` | `c2bb70a65cf68370d58fbdcaf882d84a2477dd0e` | `94eeb70e074391f4d6cdddd71e3aaddf98292c40323887fa09b48ac602599357` | `acb59a016f6a5374cda7ece3ada3a0da80e0d5613412b37f50ec11aa48840384` |
| `platform-image-crop-20261103.md` | `091dc3e52f59f2bb4d9c529297c97bfb81bf0bbc` | `f94030ee1685a428c9df7b281949e07f3c8d2df775608eed1fbb3c2d77eb3047` | `6518526376441ad9772743c8193c16d9950a4eb06bf89f84fc7b74150b996f21` |
| `platform-image-export-20261103.md` | `c6c5ee3a58df8daec5f6c8f12becc3dfa05860fd` | `c9bf79897688b214680f0a5c6ac09e3b6d7a26a19989141b8542c1a016bf3d63` | `52f6a25dd5a9324d07c1e47bcc6183da074369ad9f20a80e2f40c8049d1e84ee` |
| `platform-m7-exif-viewer-20261103.md` | `77b143cf8f8b1645cdf751fd61261b337b3e9600` | `5fb0d59288d13d67645595297b8abb9eda95300a3f7c6875c96c03ac63f91674` | `b3d7cc068fed1d975f8a61e5cace5b3310785f8d4dd3e832809944736b7dfe3b` |
| `platform-presentation-preview-20261103.md` | `7de1df16706b64d775f8d813a76c66ea760caef5` | `32cc0fa3a77c72d7b1097752a020aaabcb4508404b78f5b09f001dd2f1d6a75d` | `7c089e10bc7134865aa5f682b37fb711d76f611d5fb5737afbece3739117b32e` |
| `platform-spreadsheet-recalc-20261103.md` | `e01c974c3e295ddc30dcf16e5820b684435e547c` | `66e1e73f7ab74746e80e9c8eb223aab73304bebb13647043464eb16ee5ea8924` | `5319b57c039609d1ee28115a1bbfe980cf0e1c8dda76314803ae48c36bed55c4` |
| `platform-wav-clip-20261103.md` | `939919b18255277d4c98ee7252bbfa2223fd0257` | `a82306d77622fd982591337f45d78edac5affa36d10a66906f80916113891ba5` | `28f00e1438ba6b0232021471a088cab2c7cf96bd76634916f0d7e1146ea06bf7` |

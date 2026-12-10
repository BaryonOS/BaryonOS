# SPDX 2.3.1 Cargo candidate package expansion

**Recorded:** 2026-12-04T08:59:04Z UTC. **Selected image:** source
`7c42143e63d06b5487a0a48542f97f59f6082bb0`, profile
`native-system-materiaal`, package SHA-256
`ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.

The single [SPDX draft](../../legal/j30-spdx-file-draft.json) retains all 20
exact file records and now has 55 additional package records: 32 project,
21 registry and two vendored Cargo-reachable candidates. Each is connected
to the image package by an `OTHER` relationship whose comment says that
normal dependency reachability is known but actual image inclusion is not.
No candidate is asserted as shipped. The candidate packages have
`filesAnalyzed: false`, no contained file records, `licenseConcluded:
NOASSERTION` and an explicit [disposition](../../legal/j30-spdx-component-dispositions.json).
The 21 registry packages carry their verified upstream archive SHA-256;
the two locally modified vendored packages identify their upstream archive,
VCS commit, local root and modified-file count in `sourceInfo`. Project
packages identify the selected source commit and their manifest. These
records derive from the [candidate graph](../../legal/j10-cargo-candidates.json),
[registry verification](../../legal/j10-registry-crates.json) and
[vendored comparison](../../legal/j10-vendored-crates.json).

SPDX 2.3.1 [clause 7.8](https://spdx.github.io/spdx-spec/v2.3.1/package-information/#78-files-analyzed-field)
permits a metadata-only package with `filesAnalyzed: false` and no files;
[clause 11](https://spdx.github.io/spdx-spec/v2.3.1/relationships-between-SPDX-elements/)
provides `OTHER` with an explanatory relationship comment. The pinned
official JSON schema and its SHA-256 are in the [first-stage verification](../j-spdx-2026-12-04/README.md).

Commands:

```text
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --write
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --check SCHEMA_FILE
```

Both returned exit 0 with 20/20 files, 20/20 file dispositions and 55/55
Cargo candidates. The `--check` path verifies the pinned schema digest and
JSON Schema validity, regenerates the record, checks unique package/file
identifiers, cross-reference endpoints, and that metadata-only candidates
contain no files. The project score and privacy checks are recorded in the
J-30 checkpoint on issue #849.

**Evidence limit:** Cargo reachability can include unlinked code and miss
non-Cargo firmware or assets. The document is incomplete for OVMF modules,
SeaBIOS, fonts and models; it provides no component inclusion proof,
original-text package or distribution approval. D3 remains the owner's
licence election.

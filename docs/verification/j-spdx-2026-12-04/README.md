# SPDX 2.3.1 file-level draft validation

**Recorded:** 2026-12-04 UTC. **Selected image:** J-00 artifact `15768601508`,
source `7c42143e63d06b5487a0a48542f97f59f6082bb0`, inner package SHA-256
`ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.

At commit `2eea4846183683232d83b0e70b2148649cbd3bd2`, the
[SPDX JSON draft](../../legal/j30-spdx-file-draft.json) contained exactly
the 20 package files and their SHA-256 values from the verified
[package map](../../legal/j20-package-files.json). Every file has one stable
SPDX identifier and a `CONTAINS` relationship from the selected package.
Licences are `NOASSERTION` pending the [20 explicit dispositions](../../legal/j30-spdx-dispositions.json).
That first stage described a file-level inventory only. The same document
was subsequently expanded with 55 Cargo candidate package records; the
[new verification](../j-spdx-components-2026-12-04/README.md) records that
change. Neither stage claims that all linked Rust crates, firmware modules
or embedded assets have been mapped.
`filesAnalyzed: true` means that the contents of the 20 listed files were
available for analysis, as defined in [SPDX 2.3.1 clause 7.8](https://spdx.github.io/spdx-spec/v2.3.1/package-information/#78-files-analyzed-field).
It does not assert that their licence analysis is complete.

**Chosen schema:** SPDX specification 2.3.1, official `spdx/spdx-spec` tag
`v2.3.1`, source commit `6f2cb47d13db19b12c23885573b22ef32ec1ada5`,
[`schemas/spdx-schema.json`](https://github.com/spdx/spdx-spec/blob/6f2cb47d13db19b12c23885573b22ef32ec1ada5/schemas/spdx-schema.json).
The downloaded schema SHA-256 is
`4126dc29f15e92feec92e9622f4939131ad58b125d6f578aa93e980a6e6f3212`.
The JSON document uses the schema's `SPDX-2.3` value. The schema was validated
with the installed Python `jsonschema` Draft 2019-09 implementation.

Commands:

```text
curl -fL --retry 2 -o SCHEMA_FILE https://raw.githubusercontent.com/spdx/spdx-spec/6f2cb47d13db19b12c23885573b22ef32ec1ada5/schemas/spdx-schema.json
sha256sum SCHEMA_FILE
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --write
python3 -B docs/verification/j-spdx-2026-12-04/build_spdx.py --check SCHEMA_FILE
```

All four commands returned exit 0 at the first-stage commit. Its final check
regenerated both JSON files from the package map, verified the schema digest
and returned exit 0 from JSON Schema validation. It reported 20/20 file
entries and 20/20 dispositions. A wrong schema or changed record must fail;
these are negative controls, not release acceptance.

**Evidence limit:** This structural SPDX pass does not provide original
upstream licence texts, complete component classification, notice accuracy,
copyright permissions or an identical rebuild. Those remain J-30/J-50 work.

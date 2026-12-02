# Provenance: sanitised copy, not the original

This directory is a removal-only sanitised copy of
`docs/verification/native-storage-backend-gate/` as last committed at
`69809c2cb53dfb3bd77abe5352892810fba6e82d`. It is not the original evidence. The original directory left HEAD in
the same commit that added this copy; its bytes remain verifiable in history.

## Redaction

A deterministic function R replaced only excluded local identifiers with
placeholders: a local home prefix with `<home>/`, the local account name (word
bounded) with `<user>`, and the capture host name (word bounded) with
`<host>`. No other bytes were changed by R; for the 39 files of class
`redacted` the property `sanitised = R(original)` holds byte for byte. The
group contains no compressed members or archives. The tool is
`sanitise_group.py` (SHA-256 `a42d36a3ce1b98fbd855600deebefc36af96f1a1ec58ddbc4315c5cb4bf9c7f4`) with the helper `redact_c1.py`;
`PROVENANCE.json` records both hashes, the placeholder classes and the
replacement count per file, never the replaced values.

## Rebinding

The group binds its own files by SHA-256 (`archive-manifest.json`,
`archive-manifest.json.historical.txt`, the two Btrfs
`sha256-manifest.json.historical.txt` files, `openzfs/artifact-sha256.json`,
`replay-source-manifest.json` and the two `BTRFS_MANIFESTS` literals in
`verify_evidence.py`). Every earlier hash of a changed file was replaced by its
final hash until a fixpoint was reached, and the `bytes` fields of changed
files in `openzfs/artifact-sha256.json` were recomputed. For files of class
`rebound` or `redacted+rebound` the sanitised bytes equal R(original) with
the recorded old-to-new hash map applied. `PROVENANCE.json` lists per file
the original SHA-256, the original git blob ID, the new SHA-256 and the class.

Limits: the `source_sha256` and manifest values now describe the sanitised
bytes, not the original captures; the original values are in
`PROVENANCE.json`. The keys of `replay-source-manifest.json` still name the
original directory path. Its two replay-source values were rebound after the
copy to the current `tools/storage_backend_replay.py` (changed only by its
evidence-directory pointer) and `tests/test_storage_backend_replay.py` (already
changed on `main` in `dce783f6`, so that entry was stale before this copy); both
pairs are in `old_to_new_sha256` and the field `redaction.post_copy_rebinding`.
The optional `--evidence-root` mode compares against original local payloads
and is not expected to match redacted files.

## Verification

`python3 -B docs/verification/native-storage-backend-gate-sanitised-20261202/verify_evidence.py` passes in committed mode (207 archive
bindings, JSON invariants, two pinned Btrfs manifests with 99 entries).

## Dated records outside this group

The following dated records keep the original hashes and are not changed:
`docs/verification/code-quality-20261114.json`,
`docs/verification/pr114-doc-integration.json`,
`docs/verification/pr114-followup-review-fixes.json`,
`docs/verification/pr131-pr132-retention.json` and the `issue274-*`
coverage and collector records listed in `PROVENANCE.json`. Each original
stays verifiable at the pinned commit: `git rev-parse 69809c2cb53dfb3bd77abe5352892810fba6e82d:docs/verification/native-storage-backend-gate/<path>`
returns the recorded `original_blob`, and
`git show 69809c2cb53dfb3bd77abe5352892810fba6e82d:docs/verification/native-storage-backend-gate/<path> | sha256sum`
returns the recorded `original_sha256`.

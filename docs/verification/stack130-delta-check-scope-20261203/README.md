# Scope of `stack130-authorized-delta-check.py` (dated note, 2026-12-03)

This note records the reproducibility limits of
`docs/verification/stack130-authorized-delta-check.py`. That script and the
other `stack130-*` evidence files are historical and hash-bound
(`docs/verification/stack130-SHA256SUMS`), so they are not edited. This note
changes no product code, criterion or score.

## What the script checks

The script reads the **working tree** and compares it with three pinned commits:

| Constant | Commit | Expected role |
|---|---|---|
| `INITIAL` | `024cede12dbe16697ef6a5221d95297be0f6c56d` | start of the authorised delta |
| `AUTHORIZED` | `13782f92f74725920a125a2b7a5e0ec8bc8231be` | bytes of the 13 non-central changed files |
| `BASELINE` | `5343b0a681ebc4cb9b6461bbe8d4447722eec91c` | bytes of the 5 central status files |

It also compares `tools/common.py` `source_hash()` with the fixed value
`7ad8b7df9afc12fe0ba19690d4a103792564e813c69ac8714ff128f8efe71940`.
`docs/verification/stack130-validation.json` records exit 0 and 5 tests for
this script. The tree that run used was a local integration candidate that
was never published.

## Executed results (2026-12-03)

| Tree | Result |
|---|---|
| `origin/main` `53f26b44` | 4 failures, 5 errors (9 failing subtests) |
| `1f5f249d` (squash merge of #206) | 4 failures, 5 errors |
| `0c22e26e` (#206 head) | 4 failures, 5 errors |
| #766 head `ef2acaff` | 4 failures, 5 errors, the same subtests as on `main` |
| Reconstruction: `13782f92`, with the 5 central files taken from `5343b0a6` and the script and `stack130-historical-central.json` taken from `main` | 4 of 5 tests pass; only `test_product_source_fingerprint_did_not_change` fails |

The 9 failing subtests on `main` are:
`test_only_documentation_and_evidence_changed_and_all_bytes_survive` for
`README.md`, `docs/PROJECT-STATE.md` and `docs/progress.json`;
`test_new_historical_central_overlay_is_reversible` for all 5 central files;
`test_product_source_fingerprint_did_not_change`.

The `source_hash()` value at the checked commits:

| Commit | `source_hash()` |
|---|---|
| `13782f92` | `68d786c66269f70c84978a5ed8f3bff331e8479a268e56153af03dd7df0149f0` |
| `5343b0a6` | `b7ccd11fa114f3d4506f9b85560b7bcd51289b88cfb8054cd9e0b6537ea7122b` |
| `1f5f249d`, `0c22e26e` | `1c1216001802e6e64c0786498648fa665f3837bbe826cf3b29832e4b306a9343` |

None of these values equals the expected fingerprint.

## Conclusions

1. The script is a point-in-time check. Any tree whose central status files
   moved on from `5343b0a6` fails it. This includes every published commit
   that contains the script. The failures on `main` predate the
   sanitisation PRs (#760, #766) and do not change with them.
2. Four of the five tests reproduce against a reconstructed tree. This
   supports the byte-preservation, archive-hash, historical-claim and
   overlay-reversibility claims for that reconstruction.
3. The product-source fingerprint claim could not be reproduced against any
   commit checked here. The recorded exit 0 therefore stays unverified for
   that test. The input set of `source_hash()` may differ between
   `tools/common.py` versions or local trees; this was not established. This
   is an open evidence item, not a regression.

## Not done

- The historical script, `stack130-validation.json` and
  `stack130-SHA256SUMS` are unchanged.
- No search over unpublished local candidate trees; they are not available.
- No native gate; documentation only.

## Reproduction

From a clean checkout of `main`, run:
`python3 -B docs/verification/stack130-authorized-delta-check.py -v`
For the reconstruction, use a disposable detached worktree at `13782f92`. Copy
the 5 central files from `5343b0a6` with `git checkout 5343b0a6 -- <files>`,
copy the script and `stack130-historical-central.json` from `main`, run the
same command, and then discard the worktree.

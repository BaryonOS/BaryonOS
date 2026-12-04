# PROVENANCE — sanitised copy of `integration-2026-10-30`

**Sanitised copy, not the original.** On 2 December 2026 nine files of this
archive were sanitised in place under the project-owner decision on protected
files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and
ADR-SANITISATION-PROCEDURE-20261202 (in-place exception), with B's route ruling
for this archive and B's review of the pull request that introduced this file.
The original bytes remain in the repository history at base commit
`6985dcb07a562acf2b6ebaf21a673bab6ae39881`. The archive root is the evidence
group, so its one binder, `sources.json`, is inside the group.

## Classification

- **Binder inside the group:** `sources.json` records, per archived file, the
  source commit, source path, `source_git_blob` and `expected_bytes` of the
  source on 30 October 2026. Those fields are a dated record of the source and
  stay byte-identical. Each sanitised file instead gets one `current_overrides`
  entry with its sanitised SHA-256, git blob ID and byte count and the reason
  "sanitised copy, not the original (ADR-SANITISATION-PROCEDURE-20261202)". The
  existing override entries stay byte-identical. No file binds `sources.json`
  itself, and no tool or test on `main` verifies it.
- **References outside the group** (search of `main` for the full SHA-256 and
  the git blob ID of every changed file, case-insensitive): five commit-bound
  issue274 inventories (`coverage.json` and `collector.json` under
  `docs/verification/issue274-*-20261118/`) record the blob IDs of the seven
  `PROJECT-STATE.md` snapshots at their own commits. They are dated historical
  records under lesson 4 of the ADR, keep the original values, and verify at
  the base commit through the table below. Other outside citers name the
  archive path only. No live manifest outside the group records an old hash.
- **Criteria:** no criterion in `docs/progress.json` cites the archive or the
  inventories; no accepted criterion depends on it.
- **Not signed.** Regeneration is not possible: this is an archival copy of
  30 October 2026 documentation from the predecessor repository.

## What changed

- Removal-only: the Linux home root and the Windows profile root of the local
  account became `<home>` (22 replacements in 9 files). No other byte changed;
  line counts are unchanged and the two JSON files stay valid.
- Kept byte-identical as public GitHub data (owner decision on user-name
  classification, #667 issuecomment-7346119685): GitHub run and API URLs, the
  GitHub actor login, and historical branch names that carry the account
  prefix. That decision does not require renaming those branches; the branch
  prefix was an open owner item at the time of B's ruling and is recorded here
  without its value.
- `sources.json`: nine `current_overrides` entries appended; `files[]` and the
  two earlier override entries are unchanged.

Command: `SANITISE_ACCOUNT=… python3 -I docs/history/integration-2026-10-30/sanitise_paths.py <base-commit>`,
run once on the unsanitised archive of the base commit; the value is supplied
privately and appears nowhere in the repository. The script checks before any
write that every new override matches the final bytes, that no account path
remains, that line counts and JSON validity are kept, and that `files[]` and the
earlier overrides are unchanged. It refuses to run when `provenance.json`
exists. `provenance.json` is the machine-readable form of this record.

## Files (9)

| File | Replacements | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `main-9a6703d3/docs/PROJECT-STATE.md` | 2 | `32b188308f499ab14b4e90b78edffebc2524a5ebc2aa1beb0afd4c00650385ca` | `5f267d76c06f72993a45d3e0d1c058a6dd14ef2591be8455b3f077a4cf07af2e` |
| `pr65-current-7960e98a/docs/PROJECT-STATE.md` | 2 | `a1b6bfa943da217c95f0e3d988e84ae6efb5e94650330e92ea65d6d0e092f233` | `9bff9b570a3d430f9e8bcb207caeeabf2ef0074dcfd536cd87243611a7bc511d` |
| `pr65-main748-0e441a93/docs/PROJECT-STATE.md` | 1 | `581035eebd384303d9afcc80e04a7d83e06da49582ed6b4408784bac4535d2ff` | `9a4f13f8231290d87f30371e92bdcaacc48eeebbe2e9a1af8b7151fea02b75a6` |
| `pr65-main94-ec591dd8/docs/PROJECT-STATE.md` | 2 | `a86846a40e9d6e6dcfe414011d077b2ee343c545fd20d29be5da99673240b7c8` | `110901143287ee8fcc369130b37717bfe23c616228c2ae613932fc46d02c0677` |
| `pr73-dce3b05a/docs/PROJECT-STATE.md` | 1 | `07bf82a4b6c2febcae49916f6b6ad3e153c003a7459ad8b87bf315076e514c41` | `f8bea78db3f9d375deccf1b4352d0d1fe4274a42a2cd6543b070a044173f0724` |
| `pr75-c26f57b6/docs/PROJECT-STATE.md` | 8 | `d0e5d815b174f691df04152f379dea9b03c27a4dfbe621f3b467d242e25fc457` | `f85fcc0779e4bf0fd74e3fd911ac3edf1b174a23f69b1cd74363d94542debbe7` |
| `pr75-c26f57b6/docs/verification/teamleader-delivery-20261030.json` | 2 | `20fd7e1583b7a158404f405fa048189efc5be876724ed679aa2106d5e779a897` | `9109047f769f7d8cc8adebfa3ad39ea79a7ccdf98ddd4c6c3374d17e17710a97` |
| `pr75-c26f57b6/docs/verification/teamleader-management-20261030.json` | 3 | `8017750bbe9544348c4c4cb268f20cc1f2c51fc42c02b2bb941dfc980435f658` | `248337ddeeefb5aa0fdb3b4c25ec2bc1cd4c54b3495035cdca758c402cec4c0a` |
| `pr79-e79e3b17/docs/PROJECT-STATE.md` | 1 | `c8cc326dc9c1b4e9ea33ad78ac3988ef197ab971b5a54a63212132f38857dbf6` | `a6fb5d9d8a6f917389c6ad9ffd580db38da7245e97a5b7ec24a2f13feb801ad9` |

Git blob IDs, original and sanitised, are in `provenance.json`.

## Archive index notice

The archive index `README.md` is not sanitised and is not one of the nine
files. On 2 December 2026 it received only a dated notice at the top that
qualifies its byte-preservation statements for the nine files and links to this
record; no other line changed. Its original bytes (SHA-256
`0b36f9324779fbb6bdf4a998199143a512695efc743f391dec011a21c0dbd5c7`, git blob
`db5623d6b57764f1936b5da1608d9a815a701c16`) remain verifiable at the base
commit; the new bytes have SHA-256
`804d07c06d897c56859743a216881eb375ee1d50320bfa87d08a6bbf31714f8e` and git blob
`3499b57da7205ef530739d22ba845d0bd5e7f3d0`. The five commit-bound issue274
inventories named above also record the original SHA-256 of this index. They
are dated historical records under lesson 4, keep the original value, and
verify at the base commit. No live manifest records it.

The script now refuses an empty change set before any write, so a mistyped
account value cannot leave an empty record that blocks a corrected run. This
does not change the result of the recorded run: rerunning it on the original
archive at the base commit yields the same nine files and counts.

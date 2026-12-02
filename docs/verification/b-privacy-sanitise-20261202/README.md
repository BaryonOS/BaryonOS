# B evidence groups: privacy sanitisation (2 December 2026)

Specialist B applies the project-owner decision on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) to its own evidence
groups and to the two groups routed to B (`full-release-b02-keystate-system`,
`full-release-b02-review-followup`). The rules are B's ruling (issuecomment-7342698131), refinement
(issuecomment-7342769609) and amendment (issuecomment-7342935040). Base commit:
`e80f424413bbb70bef48c966209664a5d4f51a5d`.

`sanitise_paths.py` here is the redaction function R. Its rules are identical to the first in-place
case (`docs/verification/gui-idle-20261102/sanitise_paths.py`); only the group directory became an
argument, and `--dry-run` prints the record without writing. The removed values are supplied
privately through environment variables and appear nowhere in the repository.

## Classification of B's groups

| Group | Finding | Action |
|---|---|---|
| `b01`, `b03` (B03 accepted), `progress-reassessment-20261124/b01` (B01 accepted), `b03-policy-envelope-20261114`, `b03-policy-transition-20261114` | Only generic cloud-sandbox or CI-runner home paths, which identify no person. | None. No re-verification and no re-pointing of accepted evidence. |
| `b01-lock-a6-20261126`, `b01-lock-l1-20261126`, `b04-repro-loader-20261124` | Local account paths; unbound (C1). | In place, this change. |
| `b01-requester-crash-20261123`, `b02-key1-relay-20261124`, `b02-tamper-20261123`, `b04-secure-boot-20261123`, `full-release-b02-keystate-system`, `full-release-b02-review-followup` | Local account paths; hash-bound inside the group only. | In place under the amendment (conditions a-e), this change. |
| `b03-key-policy-1`, `b03-key-policy-main748`, `b03-key-policy-main94`, `b03-key-policy-mainca45` | Local account paths; the hashes of `SHA256SUMS` and `update-gate.json` are recorded outside the group (`docs/verification/B03-KEY-POLICY-1.md`, and for `mainca45` also `docs/audits/subagents/08-release-supply-chain.md`). | Open: a later B change. `docs/progress.json` cites `B03-KEY-POLICY-1.md` for accepted B03, so that change chooses the route under amendment (b) as refined in issuecomment-7344370938 (citing records kept as dated records, or a new directory) and needs the PR guard's chain check. |
| `b03-test-anchor-gating` | Local account paths; the README's hash or blob id is recorded in five `issue274-*` coverage files of other owners. | Open: a later B change. The coverage files are commit-bound inventories, which do not block in-place sanitisation under the refined amendment (b). |

No group in this list is signed. Every changed group carries `PROVENANCE.md` and `provenance.json`
with the original commit and the old and new SHA-256 of every changed file.

## Checks run (2 December 2026)

- Residual scan of every changed group for the account name (case-insensitive), the GitHub user
  name in local paths and the host name: 0 matches.
- `sha256sum -c` of every `SHA256SUMS` in a changed group: exit 0, except `b02-tamper-20261123`, whose
  nine `*/serial.txt` entries already fail on main at the base commit (committed blobs differ from the
  manifest, cause not established); those files and entries are unchanged here, and every file this
  change touches passes.
- SHA-256 of every changed file equals `sanitised_sha256` in its `provenance.json`; no original
  SHA-256 of a changed file remains anywhere in the tree outside the provenance records.
- Token-level diff: 235 tokens removed and 235 added; every removed token is a local path or an
  original hash, every added token a placeholder or a sanitised hash; no line count changed.

The original bytes stay in git history, which is not rewritten (owner condition 10).

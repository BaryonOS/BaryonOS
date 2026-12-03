# PROVENANCE — sanitised copy of `REVIEW-0818.md`

**Sanitised copy, not the original.** Removal-only sanitisation under the project-owner decision on
protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and B's ruling,
refinement and amendment (issuecomment-7342698131, -7342769609, -7342935040). Specialist R
delivered this copy to Specialist B (agreement on #530, 2 December 2026, 13:56–13:57Z), and B
lands it in place. **No record is rebound.** The only records that cite this file are five dated
`issue274-*-20261118` records, which name its original git blob id. Each is a commit-bound
observation that pins its source commit (`221d0322`, `2073e4af`, `68757cd2` or `c99c872d`), so it
stays unchanged under lesson 4 of ADR-SANITISATION-PROCEDURE-20261202. No live `SHA256SUMS`,
binder, manifest, validator, test or workflow reads this file's blob id or SHA-256.

| | git blob id | SHA-256 |
|---|---|---|
| Original at `c5eb6529b352de27a7aa56068e9a9d4496d5088c` | `6bd55de5cb9f301873908eed18fd680610a30c63` | `4a9e33e2ed57b8e8dbc9087e9c5aeee9b7b16e0c1ea204c1c0a563380007c212` |
| Sanitised copy | `5f1f20e5beb9c7b3f5d8cc26f8ed5137ab30dd60` | `c49f48fd8f33323c7c8a08c5369ad921a501f01e5edf5b18744a44eaff7159aa` |

- Changed: 2 lines with the account's Linux home directory (`<home>`). Line count unchanged (163). No other byte changed.
- No residual; the branch-prefix rule finds nothing here.
- Command: the redaction function R of #711
  (`docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py <dir-with-this-file> c5eb6529b352de27a7aa56068e9a9d4496d5088c`,
  unchanged), then the branch-prefix rule: Branch-prefix rule (B answer to R, 2 December 2026, under the PR guard's branch-prefix addendum, https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347724180): a branch name in a code span whose prefix is the local account name keeps its suffix; the prefix becomes `<user>`. Only the bare public GitHub handle is exempt (#667 issuecomment-7346119685). The removed values are supplied privately and
  appear nowhere in the repository. On 2 December 2026, B re-ran both rules on the original blob
  from `main` and obtained this copy byte for byte.

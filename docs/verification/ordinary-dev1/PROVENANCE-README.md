# PROVENANCE — sanitised copy of `README.md`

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
| Original at `c5eb6529b352de27a7aa56068e9a9d4496d5088c` | `ddbadc2b1ce1693682328cb15b587d85c3b0f1b1` | `cd55d709263c7250759c1048c0d8ebb417ba533f13327b297f54d5a74344cf4e` |
| Sanitised copy | `7cf3b2896335fca4386749018bbc2fe41d9aa9f6` | `dd2c74d35330f02646601ee0004bd570e8d996e914320d1da002020b5ced9040` |

- Changed: 4 lines with the account's Linux home directory (`<home>`), of which 2 also carry the GitHub user name inside a local directory name followed by `/` (`<user>`); 1 branch name whose prefix was the account name (`<user>`). Line count unchanged (327). No other byte changed.
- Accepted residual: line 83 keeps the public GitHub handle at the end of a former local directory name whose home path is removed. B accepts it as a bare public handle with nothing identifying beside it (the #741 ruling). The file contains no SHA-256 of a file that R's change #742 alters, so the two can land in either order.
- Command: the redaction function R of #711
  (`docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py <dir-with-this-file> c5eb6529b352de27a7aa56068e9a9d4496d5088c`,
  unchanged), then the branch-prefix rule: Branch-prefix rule (B answer to R, 2 December 2026, under the PR guard's branch-prefix addendum, https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347724180): a branch name in a code span whose prefix is the local account name keeps its suffix; the prefix becomes `<user>`. Only the bare public GitHub handle is exempt (#667 issuecomment-7346119685). The removed values are supplied privately and
  appear nowhere in the repository. On 2 December 2026, B re-ran both rules on the original blob
  from `main` and obtained this copy byte for byte.

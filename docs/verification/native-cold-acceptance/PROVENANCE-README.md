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
| Original at `c5eb6529b352de27a7aa56068e9a9d4496d5088c` | `57e61998dc1c442e67d7cfe296f051cda111a92b` | `61435acea3c25a74860ab36ff0e7fa4d6dd052d5a595a5fbadf13e60f1a390b0` |
| Sanitised copy | `ad75a678bba8a0cacc855327e6fc676dd2f76c53` | `e7a5d8e4e20f6d00dc8e3e83f6cc0f647c3eabe243ade834937f7f14719ea7c9` |

- Changed: 1 branch name whose prefix was the account name (`<user>`); R itself changes nothing in this file. Line count unchanged (159). No other byte changed.
- No residual. The file contains no SHA-256 of a file that R's change #742 alters, so the two can land in either order.
- Command: the redaction function R of #711
  (`docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py <dir-with-this-file> c5eb6529b352de27a7aa56068e9a9d4496d5088c`,
  unchanged), then the branch-prefix rule: Branch-prefix rule (B answer to R, 2 December 2026, under the PR guard's branch-prefix addendum, https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347724180): a branch name in a code span whose prefix is the local account name keeps its suffix; the prefix becomes `<user>`. Only the bare public GitHub handle is exempt (#667 issuecomment-7346119685). The removed values are supplied privately and
  appear nowhere in the repository. On 2 December 2026, B re-ran both rules on the original blob
  from `main` and obtained this copy byte for byte.

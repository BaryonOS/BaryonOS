# PROVENANCE — sanitised copy of `README.md`

**Sanitised copy, not the original.** Removal-only sanitisation of local account paths under the
project-owner decision on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and B's ruling,
refinement and amendment (issuecomment-7342698131, -7342769609, -7342935040). Specialist R
delivers this copy to Specialist B, which rebinds the five `issue274-*` inventories that record
this file's blob id or SHA-256 in one protected-route change with the PR guard's chain check
(agreement on #530, 2 December 2026, 13:56–13:57Z). R changes no inventory.

| | git blob id | SHA-256 |
|---|---|---|
| Original at `c5eb6529b352de27a7aa56068e9a9d4496d5088c` | `ddbadc2b1ce1693682328cb15b587d85c3b0f1b1` | `cd55d709263c7250759c1048c0d8ebb417ba533f13327b297f54d5a74344cf4e` |
| Sanitised copy | `867685413b518aeaebc1b25cf4053d58b9f4a0c5` | `ed1145f6a7e432d59990be7095fe9a1bd65691fce608b8d86b6b28df4568f18b` |

- Changed: 4 lines with the account's Linux home directory (`<home>`), of which 2 also carry the GitHub user name inside a local directory name followed by `/` (`<user>`). Line count unchanged (327). No other byte changed.
- Two residuals are left by R and declared here: line 10 names a git branch whose prefix is the account name (the PR guard's assignment classes branch prefixes separately, #667 issuecomment-7347632249), and line 83 keeps the public GitHub handle in a local directory name at the end of the line, which R's `<user>` rule does not match because it requires a following `/`. The home path before it is removed. B decides whether a further rule applies before rebinding.
- Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py <dir-with-this-file> c5eb6529b352de27a7aa56068e9a9d4496d5088c`
  (redaction function R of #711, unchanged). The removed values are supplied privately and appear
  nowhere in the repository. The chain check re-runs R on the original blob and compares SHA-256.
- The file contains no SHA-256 of a file that R's own sanitisation change for this group alters,
  so it does not depend on that change and the two can land in either order.

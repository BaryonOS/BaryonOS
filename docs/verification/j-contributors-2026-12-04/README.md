# J-10 contributor-history evidence

**Recorded:** 2026-12-04T08:54:13Z UTC. **Source:**
`7c42143e63d06b5487a0a48542f97f59f6082bb0`, profile
`native-system-materiaal`. The input is the 302 candidate files in
[`j10-project-license-scope.json`](../../legal/j10-project-license-scope.json).
The generated [record](../../legal/j10-contributor-history.json) contains no
Git names or addresses. A verifier can re-run its script against a clean
checkout of the selected source commit.

The source history contains four distinct Git author identities across those
302 paths. Three identities other than the source-commit author touched 58
paths in history, and Git blame still attributes at least one current line in
each of those 58 paths to one of them. The 58 paths and per-path line counts
are enumerated in the record. No candidate path lacked Git history. These
are repository metadata facts, not an assignment, consent record or proof
that the same people wrote every line ascribed to their identity.

Commands (replace `SOURCE_CHECKOUT` with a tracked-clean checkout at the
selected source commit):

```text
python3 -B docs/verification/j-contributors-2026-12-04/audit_history.py SOURCE_CHECKOUT --write
python3 -B docs/verification/j-contributors-2026-12-04/audit_history.py SOURCE_CHECKOUT --check
```

The first command returned exit 0 and generated 302 paths, 4 history
identities and 58 other-identity current-line paths. The second command
returned exit 0 and rechecked the committed record against the same source
history. Passing a checkout at the PR head instead returned exit 1 as the
expected negative control. The script refuses a checkout at another commit
or with tracked changes. The owner or a
rights custodian needs to provide a contribution-authorisation basis for the
58 listed paths or replace any material whose origin cannot be supported.

**Evidence limit:** Git author metadata can be set by the committer and can
reflect a bot or delegated agent. Blame is line-history attribution, not legal
authorship; it does not detect copied text, AI-assisted origin or changes
outside the 302 candidate paths. Cargo reachability can include code absent
from the final binaries, so this is not a shipped-component count.

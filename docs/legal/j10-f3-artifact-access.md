# J-10/F3 — access to the CI bundle artifact

**Recorded:** 2026-12-03 UTC. **Question:** which recipients may obtain the
Windows QEMU CI artifact from a public repository? The earlier J test of an
anonymous request to artifact `15768601508` returned HTTP 401
([observation](https://github.com/BaryonOS/BaryonOS/issues/849#issuecomment-7391110542)).

GitHub's [Actions artifact REST documentation](https://docs.github.com/en/rest/actions/artifacts)
distinguishes metadata from archive download. Public-resource metadata may be
read without authentication, but the **Download an artifact** endpoint lists
an OAuth/PAT `repo` scope or fine-grained **Actions: read** permission and
returns a one-minute redirect URL for an authorised request (documentation
retrieved 2026-12-03). The earlier anonymous HTTP 401 is consistent with
this rule. The earlier authenticated download by J demonstrates that at least
one permitted account could obtain the archive; this record does not enumerate
all accounts with Actions read permission.

**Verdict for the proposition that the artifact is owner-private: not yet
determinable.** Public repository status alone and anonymous HTTP 401 do not
establish that no other authorised account can download it. The smallest
evidence step is a permission-scoped test using a distinct authorised
read-only account, or an owner-confirmed access-policy record. The legal
distribution assessment therefore continues to treat a transfer to another
party as possible. D1 already directs CI to pause per-push upload; execution
belongs to CI and remains parked under GOLF. This finding does not change
that decision.

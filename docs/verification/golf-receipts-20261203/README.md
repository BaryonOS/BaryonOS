# GOLF evidence receipts (3 December 2026)

Durable text record of the hosted evidence for each GOLF task (#667). Hosted
artifacts expire (`retention-days` 3 for compact reports, 1 for full evidence and
bundles in `.github/actions/preserve-evidence`), so the facts needed to identify,
re-check and reproduce a landed result are kept here.

## Decision on raw images and retention

Project-owner decision of 3 December 2026 (relayed by the PR guard, 19:00 UTC;
it replaces the guard's message of 18:58 UTC):

- Raw GOLF disk and boot images keep the default retention. No `retention-days`
  change is made and no storage cost is added without the owner's consent.
- The owner's own computer, home server or NAS is never used as alternative
  storage for evidence.
- Raw images are kept longer only when (a) an independent security review
  requires it, (b) a complex failure or regression needs further investigation,
  (c) the evidence cannot be reliably regenerated, or (d) an existing acceptance
  criterion requires it. Such an exception goes to the PR guard before the
  artifacts expire; longer retention that costs money still needs the owner's
  consent.

## Content of a receipt

One JSON file per GOLF task, `<task>.json`, valid against
[`receipt.schema.json`](receipt.schema.json). It is filled after the task's pull
request lands, from the `merge_group` run of the queue commit that landed it
(push runs on `main` are cancelled and are not the landing evidence). It holds:

1. **Source:** the landed commit on `main`, the merge-group commit, both tree
   hashes, the check that they are equal and who verified that link, when and
   how (`link_verified`), and the pull request head SHA.
2. **Hashes:** SHA-256 of the generated kernel, loader, disk and boot images and
   of every retained artifact (the server-side artifact digest).
3. **Run and configuration:** run ID and attempt, job IDs, `workflow#job` and
   matrix leg, kernel feature and case profile, and the toolchain: Rust, QEMU,
   OVMF and the runner image.
4. **Results:** per case the raw QEMU exit, the required markers observed, case
   counts and the job conclusion, and the acceptance outcome as stated by the
   owning specialist and the PR guard (a receipt alone accepts nothing).
5. **Diagnostics:** short serial excerpts needed to read the result, within the
   publication privacy allowlist.
6. **Reproduction:** the commands that rebuild and re-run the case from the
   landed source, and `bit_reproducible` (`verified`, `unverified` or
   `not-expected`) with a note. Reproducible builds (CI-3) are still open, so a
   rebuild is not assumed to give the recorded hashes unless a receipt says
   `verified`; the results in item 4 are what a re-run is compared with.
7. **Retention:** when the run's artifacts expire, the exception (`none` or
   a to d above) and when it was signalled to the PR guard.
8. **Attestation:** recorded as not available: the current evidence pipeline
   creates no artifact attestations (no `attest` step and no `id-token: write`
   permission). The server-side artifact digests in item 2 are recorded instead.
   No attestation step or `id-token` permission is added without the owner's
   request.

Receipts contain no binaries and no personal paths, user names, host names,
e-mail addresses or hardware identifiers.

# ADR-CI-PAGES-PUBLISH-20261222 — Publishing the visitor site from a workflow, prepared but not switched on

**Status:** preparation accepted by the project owner on 22 December 2026 (20:49 UTC). Publishing to production
is not switched on. That needs a second, explicit step of the project owner.

**Update, 23 December 2026:** switched on. The project owner made both settings below. One publication (run
51339057080), one rollback to `73d08122c` (run 51340868627) and the return to the newest version (run 51341338161)
were started by hand, and each time every live file equalled the commit. A merge into `main` that changes
`docs/pages` now publishes by itself, and the copy by hand to a separate branch has ended. The paragraphs below
describe the preparation.

**Context:** the site is a copy of `docs/pages` on a separate branch, made by hand after a merge. The checks of
the site run apart from that copy, and nothing compares the result with the source.

**Decision:** `.github/workflows/pages-publish.yml`, in three jobs.

- `package` has read rights only. It takes `docs/pages` of one commit, refuses anything that is not a plain file
  or directory, looks for private data, runs the site's own checks (pages equal to their sources, links,
  languages) and packs the files. Nothing is built, so the same commit always gives the same files.
- `deploy` is the only job with `pages: write` and `id-token: write`. It runs for `main` only, checks nothing out
  and runs no code of the repository. It publishes the package of the same run.
- `verify` compares every live file with the commit and fails when one differs.

**Protection:** the workflow starts by hand only, and every published commit must be on `main`. A changed copy of
the workflow on another branch cannot publish either: the `github-pages` environment admits only the branch that
the project owner sets. A contract test keeps the rights, the trigger and the order.

**Rollback of a publication:** start the workflow on `main` with the full SHA of an earlier commit of `main`.
A commit from before 27 November 2026 (`bbf4df389`) has no `build_docs.py --check` and stops at the checks.

**Preview:** a run from another branch packs that branch's site as a download, kept for seven days. GitHub Pages
offers no separate address for a pull request, so there is no public preview.

**Switching on, one action of the project owner.** Only after the new pages, the five site languages and the
relevant design changes have been validated:

1. Settings, Pages, Source: from the publishing branch to "GitHub Actions".
2. Settings, Environments, `github-pages`: admit `main` instead of the publishing branch.

Then one publication and one rollback are run by hand and verified. Only after both pass does a separate change
add the automatic start after a merge into `main`, and copying by hand ends at that moment.

**Not covered:** external links are not checked. The first real run is the first evidence that GitHub accepts the
deployment; until then only the preparation has been tested.

**Rollback:** set both settings back and remove the workflow.

# ADR-GITHUB-APP-TOKENS-20261210 — Working method for the private GitHub App "BaryonOS Monitor"

**Status:** proposed. Records the project owner's assignment of 10 December 2026, 12:40Z, relayed by the PR guard and recorded on #503 (comment 7586358175), the owner's final decision of 12:47Z on the installation scope (#503 comment 7586512725), and CI's token design of the same day (#494 comment 7586387655, the canonical design text). It becomes accepted when it lands after B's security review. The first real token request waits for the owner's explicit consent in CI's session. No helper code exists yet. CI delivers it in a separate pull request after B's GO and the owner's approval.

**Context:** the shared personal GitHub account ran out of REST quota on 10 December 2026: exhausted until 12:15:01Z, and 2052 of 5000 used again by 12:40:32Z. The project owner set up a private GitHub App, "BaryonOS Monitor", so that automated reads use their own App quota. Separate Apps for other projects are outside this record.

## Decision

**Decision:** AI sessions and scripts use the App only through one repository helper, under these rules.

1. **Roles.**
   - CI owns the technical integration and the helper (`tools/github_app_token.py`).
   - B reviews the security architecture.
   - The PR guard remains the only central PR monitor and queue coordinator. Using the App changes no other role's mandate.
   - G maintains this working method.
2. **Token roles.** The helper has a fixed role table, and unknown role names are refused. Each role is a separate installation-token request with explicit `permissions` and `repositories: ["BaryonOS"]`.
   - The first role, `monitor`, is read-only: metadata, contents, pull_requests, checks, actions and statuses.
   - Regular monitoring uses read-only tokens. Authorised operational actions use separately restricted write roles from an allowlist of permitted mutations, enforced in the helper's code. A role inside that allowlist needs a design and B's GO, but no separate owner approval (#503 comment 7586512725: no new manual approval steps for regular work within this mandate).
   - Outside the allowlist, and forbidden unless the owner decides otherwise (#503 comment 7586512725; concrete paths from B's review, #1089 comment 7587133409, R3):
     - deleting logs, artifacts or evidence, including any `DELETE` under `/actions/`;
     - force-cancel; workflow enable and disable; `workflow_dispatch`; run and deployment approvals;
     - reviews on behalf of reviewers: review submission, dismissal or requests; thread resolution or unresolution;
     - `PATCH` or `DELETE` of comments, issues and pull requests (body, title, state, base);
     - label changes outside a fixed allowlist, and never `acceptance-pending` or `pipeline:*` labels;
     - comments containing `acceptance-released:` or bot commands (`@codex`, `@coderabbitai`, `@copilot`, or a leading `/`);
     - enqueue and auto-merge; changes to merge holds; bypassing rulesets or quality conditions;
     - Project v2 write access or any further App permission. `verify` fails when the installation gains permissions beyond the recorded set (for example contents, checks, statuses, workflows or administration write).
3. **Per-process token only.**
   - Read-only roles only: `exec --role R -- <cmd>` sets `GH_TOKEN`, and an empty private `GH_CONFIG_DIR`, only in that child process.
   - Write roles never use `exec` or a token cache that sessions can read. The helper performs each allowlisted mutation itself, with a fixed method, a path template under `/repos/BaryonOS/BaryonOS/`, and validated parameters and body. These calls use REST only, with no GraphQL under a write token (B, #1089 comment 7587133409, R1).
   - Nobody changes the global `gh` login.
   - No command prints a token; there is no `print-token`.
   - Tokens, JWTs and keys never appear in argv.
4. **No silent fallback.** Any failure exits non-zero with a reason code, and the work stops or waits. Failures include key permissions, signing, the token request, a permission mismatch, and 401 or 403 bad credentials. The helper never falls back to the personal account or its quota. A mismatch, 401 or 403 (bad credentials) deletes the cached token first.
5. **Secrets stay local.**
   - The private key exists only on the project owner's PC, in a user-private directory (0700, key file 0600, owned by the user, not a symlink). The helper refuses to run otherwise.
   - Only an `openssl` subprocess reads the key. There is no new dependency and no project-written cryptography.
   - The cached token lives only in the per-user runtime tmpfs. If that tmpfs is missing, the helper fails closed.
   - While AI sessions run as the operating user that owns the key file, the 0600 key is a policy barrier, not a technical one. No write role is implemented before the key and write-token minting sit under a separate OS user or service that sessions cannot read. The owner sets this up; the alternative is a read-only installation (B, #1089 comment 7587133409, R2).
   - Keys, JWTs and tokens never enter AI context, prompts, logs, handoffs, issues, pull requests or any cloud session. Logs carry only the role, expiry, rate-limit budget and reason codes.
6. **No bypass.** The App is not on any ruleset bypass list, which `verify` checks. Its use does not bypass merge-hold, branch protection, required checks or reviews, and cannot mark a check green. Merge-queue entry keeps its existing rules; it moves to an App role only under item 2.
7. **Consent boundary.** New costs, endpoints, runners, tunnels or App permissions need the owner's consent; roles follow item 2. GitHub Actions use of the App needs a separate pull request with D2 review. The first token request had the owner's explicit approval in CI's own session (#494 comment 7586387655).
8. **Budget visibility.** `status --role R` reports the token expiry, the granted permissions and the REST and GraphQL budget, so the guard can include them in its monitoring.

**Verified state (CI, 10 December 2026; first check about 12:44Z with the owner's approval in CI's session, test token revoked afterwards, #494 comment 7586474226; re-checked after the owner accepted the App's permission update, #494 comment 7586517669).**
- The installation grants write access to actions, issues and pull_requests, and read access to the other repository scopes including repository_projects. It grants no write access to contents, checks or statuses, and no organization_projects.
- The `monitor` role still requests and receives read-only scopes.
- No ruleset lists a bypass actor.
- The App has its own budget: 15,000 REST and 10,000 GraphQL requests per hour.

Accepting the installation update does not create a role. New write roles follow item 2.

## Rollback

**Rollback:** revoke the installation or delete the App key in GitHub, and remove the helper. Sessions then use their existing `gh` login under the old quota limits. Nothing in the repository depends on the App, and no data or format changes.

## Consequences

- Automated reads move off the personal REST quota.
- An App outage stops App-based monitoring visibly; it never shifts silently to the personal account.
- A root `AGENTS.md` line pointing to this record needs the owner's direct instruction to G, because `AGENTS.md` is loaded as session instructions.
- Score 46/100 unchanged; no criterion.

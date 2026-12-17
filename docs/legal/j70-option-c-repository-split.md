# J-70 option C — private development repository: preparation

> **DRAFT — preparation only, not legal or financial advice.** Prepared by
> Specialist J (AI-assisted) on the project owner's instruction of 16 December
> 2026 to prepare option C "without introducing additional costs or changing
> repository visibility without my approval". Nothing here has been executed:
> no repository was created, no visibility changed and no service bought.

**Recorded:** 2026-12-16.

> **Status: not pursued.** On 16 December 2026 the project owner chose to keep
> the public repository and free standard runners, with source-available terms
> in a single transition commit (#1200). This document is kept as the record
> of the cost analysis. Keeping selected future components private is studied
> separately in the [hybrid study](j70-hybrid-private-components.md).

## 1. Measured CI volume (`run-report`, read-only, from Specialist CI)

Source: organisation billing usage API, BaryonOS repository only, read by
Specialist CI on 16 December 2026. All net charges are USD 0 today because the
repository is public.

| Period | Standard Linux minutes | Linux Slim minutes | 16-core minutes | Gross list value |
| --- | --- | --- | --- | --- |
| 1–16 Dec 2026 (16 days) | 515,130 | 22,733 | 0 | about USD 3,136 |
| 25–30 Nov 2026 (6 days) | 84,424 | 4,105 | 14 | not reported |

At the December rate the repository uses about 1.0 million standard minutes a
month. The Enterprise Cloud allowance of about USD 300 of compute a month
(about 50,000 Linux minutes) is shared across the organisation, which also runs
other repositories (*to verify* against GitHub's current plan documentation).

**Consequence:** a private repository with the current CI would exhaust the
allowance in about two days a month. Under the USD 0 budget hard stop, CI would
then stop, and every merge would block. A full private move is therefore not
possible without owner-approved spending or a CI reduction of roughly
twentyfold.

## 2. Further cost and capability changes for private repositories

| Capability | Public repository today | Private repository | Evidence |
| --- | --- | --- | --- |
| Hosted Actions minutes | free | billed beyond the allowance | section 1 |
| CodeQL code scanning | free | GitHub Code Security, about USD 30 per active committer a month | [register G](j70-legal-requirements-register.md) |
| Secret scanning push protection | free | GitHub Secret Protection, about USD 19 per active committer a month | register G |
| Dependabot alerts and updates | free | free | register G |
| Merge queue and rulesets | available | available with Enterprise Cloud | register G |
| CodeRabbit | free PR reviews; the vendor's bar is a public repository, not an OSI licence | paid plan | coderabbit.ai/pricing and /oss, checked 2026-12-17 (product pages; terms not reviewed) |
| Self-hosted runners | personal hardware excluded by owner decision | same; GitHub's self-hosted runner pricing for private repositories *to verify* | owner decision of 2 Dec 2026 |

Dropping CodeQL or secret scanning to avoid cost would weaken security
controls. Under the Security Floor, that needs an explicit owner decision; J
does not recommend it.

## 3. Variants

| Variant | What moves | Cost at current usage | Protection gained | Effort |
| --- | --- | --- | --- | --- |
| **C1** Existing repository private, new public repository for releases, notices and documentation | everything (issues, PRs, project, rulesets, apps stay) | high (sections 1–2) | all future source confidential | low: one visibility change plus a new small public repository |
| **C2** New private development repository; current repository stays public and frozen | development moves; history and issues stay public | high, as C1 | all future source confidential | high: migrate rulesets, secrets, apps, project, open PRs |
| **C3** Current repository stays public under option A; only new components with distinct commercial value are developed in a small private repository | selected new components, for example commercial licence verification, installer branding and unreleased commercial features | within the allowance if its CI stays small (*to verify* with CI) | only those components confidential | medium: build and release integration across two repositories |

Code already published stays public in every variant. Git history is not
rewritten (owner mandate).

## 4. J recommendation (`judgement`)

1. Keep option A as the interim measure (#1200).
2. Prepare **C3** now at no cost. Before creating anything, CI confirms the
   integration design and its minute budget, and the owner approves creating
   the private repository. Keep security-critical code (the Security Floor) in
   the repository that has CodeQL, unless the owner buys Code Security.
3. Decide **C1** before the first official Public Preview, together with a CI
   minute-reduction plan or an approved budget. C1 is preferred over C2,
   because it keeps issues, rulesets and integrations.

## 5. Preconditions before any variant is executed

- Owner approval of the variant, its spending (if any) and the visibility
  change (D-14).
- CI: minute forecast for the chosen layout and a test of the release export
  path.
- Builder: list of components for C3 and their build dependencies.
- J: a public-repository notice and release-notice set (licence texts, third-
  party notices, Public Preview licence) that contains no proprietary source.

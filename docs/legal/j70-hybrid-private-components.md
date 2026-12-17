# J-70 hybrid study — private components built by the public repository

> **DRAFT — study only, not legal advice.** Prepared by Specialist J
> (AI-assisted) on the project owner's instruction of 16 December 2026. This is
> an optional future improvement, not a prerequisite for the licensing
> transition in #1200. Nothing was created or changed: no repository, no
> visibility change, no secret, no workflow and no spending.

**Question:** can selected future proprietary components be kept in a private
repository and still be built and tested by the public repository's workflows
on free standard GitHub-hosted runners, within GitHub's terms and billing
policy, with zero recurring cost?

**Short answer (`judgement`):** probably yes for build and test. The private
code then passes through public logs, caches, artifacts and code scanning,
however, so it stays confidential only with strict controls. Free CodeQL does
not cover the private code. J recommends no hybrid now. If the owner wants one
later, a pilot with one non-security component is the cheapest test.

## 1. GitHub terms and billing (`upstream`, fetched 16 Dec 2026)

| Source | Relevant text | Consequence |
|---|---|---|
| GitHub Terms for Additional Products and Features, Actions (effective 27 Aug 2026) | GitHub-hosted runners may not be used for "any other activity unrelated to the production, testing, deployment, or publication of the software project associated with the repository"; "You may only access and use GitHub Actions to develop and test your application(s)"; excessive usage in public repositories "may result in the restriction of access to GitHub-hosted runners" | Building Baryon OS with its own private components is related to the project. Heavy extra load risks restriction. |
| GitHub Actions billing | "The use of standard GitHub-hosted runners is free: In public repositories"; usage "is charged to the repository owner" | A job in the public repository is free, whatever it checks out. No text addresses access to another private repository (*to confirm with GitHub Support; free*). |
| Using secrets in GitHub Actions | secrets other than `GITHUB_TOKEN` "are not passed to the runner when a workflow is triggered from a forked repository" | Fork pull requests cannot fetch private code. Same-repository branches and the merge queue can. |
| GITHUB_TOKEN docs | for permissions it lacks, "create a GitHub App and generate an installation access token within your workflow" | Cross-repository read needs a GitHub App (free) whose key is stored as a secret. |
| Dependency caching | "Anyone who can open a pull request against your repository can read the contents of caches in the base branch" | Caches that contain private source or build output leak it. |
| CodeQL Terms and Conditions | free automated analysis only for an "Open Source Codebase"; otherwise a paid GitHub Advanced Security licence | CodeQL may not analyse private components for free. |

Not found in the fetched pages. Specialist CI reports from practice
(`run-report`, 16 Dec 2026; *to verify against the docs*):

- workflow logs, step summaries and pull-request check annotations in a public
  repository are readable by anyone; compiler problem matchers put source
  snippets into annotations;
- artifacts can be downloaded by any signed-in GitHub user;
- Dependabot-triggered runs receive only Dependabot secrets, not Actions
  secrets;
- `merge_group` and same-repository pull-request runs receive repository and
  environment secrets, unless an environment's deployment-branch rule
  restricts them.

Who can see code scanning alerts is still *to verify*.

## 2. Mechanisms

| Mechanism | How it works | Assessment |
|---|---|---|
| **H1 Private Git submodule** | The public repository records the private repository's URL and commit; CI checks it out with a GitHub App token | Simplest working option. The URL and commit IDs are public; the content is not. Two-repository changes need a pointer bump. |
| **H2 Private Cargo git dependency** | `Cargo.toml` points to the private repository at a pinned revision | As H1 for confidentiality, but CI's locked-dependency fetch reads every lockfile entry: one private git dependency in a public `Cargo.lock` breaks every fork and Dependabot job at fetch. The private crate must sit outside all public manifests and lockfiles, which removes most of H2's advantage over H1. |
| **H3 Prebuilt binary package** | The private repository publishes compiled libraries; the public build links them | Rust has no stable ABI. A `no_std` kernel component would need one binary per exact toolchain and target. Complex and fragile; not recommended. |
| **H4 Private CI in the private repository** | The private repository tests itself | Uses the shared included minutes (about 50,000 a month for the organisation). Zero extra cost only while small; any overrun stops under the USD 0 budget. |

## 3. Confidentiality controls a hybrid would need

1. Build private code only on `push`, `merge_group` and same-repository
   `pull_request` runs. Never use `pull_request_target`.
2. No caches at all for jobs that touch private paths, with a separate
   `CARGO_HOME` and `CARGO_TARGET_DIR`, so that no shared cache key can capture
   them. Base-branch caches can be restored by any pull-request run, fork
   pull requests included, which can then print or upload them. The repository
   already caches `~/.cargo/git` and `target/` in several workflows.
3. No artifacts that contain private source, debug symbols or unstripped test
   binaries. Release binaries only.
4. Quiet logs cannot be guaranteed by policy: compile errors print the
   failing source lines, panics print file and line, and assertions print
   values. The only reliable control is to run private crates with their
   output suppressed. CI then cannot diagnose their failures, which is a real
   cost.
5. CodeQL `paths-ignore` for private paths; local Clippy, cargo-audit and
   cargo-deny instead, with no upload.
6. GitHub App with read-only access to the one private repository, its key in
   an environment secret, rotated, its minted token masked, and the Security
   Floor's no-secrets-in-logs rule applied. **Trade-off:** the environment
   protects the key only with a deployment-branch rule (for example `main` and
   the merge-queue branches). With that rule, pull-request checks cannot build
   private code before the queue; without it, every branch with write access
   gets the key. Dependabot runs would need the key as a second, Dependabot
   secret, or skip private code.
7. H1 only: keep `persist-credentials: false` and `submodules: false` on every
   job, and pass the App token only to the gated submodule fetch, or fork pull
   requests fail at checkout.
8. Write access stays limited. Anyone with write access to the public
   repository can change a workflow and read the secret; that is an insider
   risk, not a technical boundary.

## 4. Intellectual property effects (`judgement`, counsel questions Q-11, Q-12)

- **Copyright** protects public and private code alike; secrecy adds nothing to
  it. AI-generated parts may lack protection under the EU originality standard.
- **Trade secrets** (Directive (EU) 2016/943, Article 2(1); Dutch Wet
  bescherming bedrijfsgeheimen) require information that is secret, has value
  because it is secret, and is protected by reasonable steps. Public code can
  never qualify; a well-controlled private component can.
- **Patents:** anything made available to the public before the filing date is
  prior art (EPC Article 54(2)); Europe has no general grace period. A novel
  technical mechanism pushed to the public repository can no longer be
  patented. Programs "as such" are excluded (EPC Article 52(2)(c) and (3)), but
  computer-implemented inventions with a further technical effect can be
  patented. The same risk exists today for every public commit; it is
  independent of the hybrid.
- **Licensing:** private components fall under the same proprietary terms.
  Their third-party dependencies still need notices in releases; GPL code must
  not be linked into them without its source duty.
- **Product rules:** keeping security-critical code private removes it from
  public review and from CodeQL. J recommends private parts only for
  commercial, non-security functions (for example licence verification UI,
  premium applications, branding), not kernel or Security Floor code.

## 5. Effect on existing infrastructure

| Item | Effect |
|---|---|
| Runner cost | none: standard runners are free in public repositories, whatever the job checks out. The open point is the terms question in section 1, not billing. |
| `ci-impact` and merge hold | a submodule gitlink or private manifest path must be classified in `.github/ci-impact.toml`, or the strict coverage check fails. Private-code jobs become a merge-queue dependency: if the App or its key breaks, the whole queue blocks. These are protected `.github/**` changes and a new trust boundary, so they need review and owner approval. |
| Fork contributors | cannot build or test anything that touches private code; their pull requests depend on queue or post-merge runs |
| Merge queue and required checks | pointer bumps add a two-step change; private-code jobs must stay green without leaking |
| CodeQL | private paths excluded, or paid Code Security |
| CodeRabbit, Copilot review | free tier is for public repositories; private code would not be reviewed for free |
| Graphify | indexes the public repository; private coverage *to verify* (possible cost) |
| Public preview releases | unaffected; built from both repositories and published as binaries with notices |
| Developer and agent setup | every checkout needs credentials for the private repository |

## 6. Candidate components (Builder assessment, 16 Dec 2026, `run-report`)

Builder named these candidates from the criterion register and current code,
read-only:

| Candidate | Build dependencies | Boundary |
|---|---|---|
| Premium SDK applications (for example additional assistant or document tools) | public `sdk/` crates and `tools/build.py` packaging only | Cleanest: ring-3 apps under the same per-app permissions; the public build needs at most an optional packaged ELF at image-build time. |
| Brand asset pack (wallpapers, icons, premium typefaces, logo marks) | compositor and `ui-core` read assets; `tools/build.py` hashes them into the image manifest | Public CI and native gates need a public placeholder set, so that no gate depends on private bytes. |
| Commercial entitlement client (licence or subscription status in Settings or the app store) | `sdk`, read-only `app-package-core` manifests | Userspace only. It must not touch update signature checking, capability enforcement, the keyring or the boot chain. Gating installation or updates on entitlement needs its own design and ADR. |

**Not suitable for a private repository:** `kernel/`, `boot/`, `drivers/`,
`services/` (volume, keyring, network and TLS), `crates/*-core`, update and
signing tooling, and all test and evidence harnesses. Native acceptance needs
reproducible public gates, and the Security Floor parts must stay auditable.

## 7. Recommendation

1. Now: no hybrid. Finish #1200. Add a **pre-push novelty check**: anything
   that might be patented is decided before it lands in the public repository.
   This is free and gives the largest IP gain per unit of complexity.
2. Later, if the owner approves (D-16): one pilot component (first choice: a
   premium SDK application, section 6) under H1 or H2 with
   all controls in section 3, after CI reviews the workflow design and Builder
   names the component. First ask GitHub Support (free) to confirm sections 1
   and 2.
3. Every pilot step that creates a repository, a GitHub App or a secret needs
   explicit owner approval.

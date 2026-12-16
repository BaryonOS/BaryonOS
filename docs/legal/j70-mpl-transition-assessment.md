# J-70 MPL-2.0 transition and relicensing-authority assessment

> **DRAFT — internal assessment, not legal advice.** Prepared by Specialist J
> (AI-assisted). It is not a legally approved document and changes nothing by
> itself. The project owner decides every licensing step. Questions that need
> qualified Dutch counsel are collected in [the owner decision list](j70-owner-decisions.md).

**Recorded:** 2026-12-16 (Europe/Amsterdam). **Source:** `origin/main` at
`c56e3b70e`. **Evidence labels** follow the [J roadmap](../handoffs/J/ROADMAP.md):
`j-observed` (J examined bytes or a source-bound record), `upstream` (a cited
primary text), `judgement` (J's application of the rule).

## 1. Owner decision being prepared

The project owner decided on 2026-12-16 that Baryon OS is to become a paid
proprietary operating system. Designated testing, evaluation and Public
Preview releases may be free of charge. The final commercial product requires a
paid licence unless the owner grants an exception. Free evaluation creates no
entitlement to later commercial versions, permanent free use or unrestricted
redistribution.

This document establishes what the current MPL-2.0 application already
granted, what the owner can still decide, and which steps the transition needs.
It does not apply the transition.

## 2. Current licensing state

| Fact | Evidence |
| --- | --- |
| The repository `BaryonOS/BaryonOS` is public and was created on 2026-10-27. Its visibility history was not verified; this assessment assumes it has been public since creation (owner to confirm). | `j-observed` (GitHub API, 2026-12-16) for current visibility and creation date |
| `LICENSE` was added new in `2ed4c0877`; no earlier licence file was renamed into it or deleted. | `j-observed` (`git show -M`, `git log --diff-filter=D`) |
| MPL-2.0 was first applied on 2026-11-09 by commit `2ed4c0877` (#273). That commit added `LICENSE`, `LICENSING.md` and `MPL-2.0-FILES.txt`. | `j-observed` (`git log --diff-filter=A`) |
| The register listed 868 files at `2ed4c0877` and lists 971 files at `c56e3b70e`. | `j-observed` |
| Only 17 project files carry an `SPDX-License-Identifier: MPL-2.0` line. The register and `LICENSING.md` designate the rest. | `j-observed` |
| `LICENSING.md` excludes third-party material, documentation, research sources, historical evidence, names and logos from the MPL scope. | `j-observed` |
| No project Cargo manifest declares a `license` field. The seven `license` fields present belong to vendored third-party crates (MIT/Apache-2.0/Zlib). | `j-observed` |
| GitHub reports 0 forks. It reports 218,267 clones by 2,856 unique cloners in the 14 days to 2026-12-16. CI checkouts count as clones, so the figure overstates human recipients. It still shows that MPL-licensed copies were widely obtained. | `j-observed` (traffic API) |
| Two public GitHub pre-releases exist (`ci-qemu-apt-20261111`, `-r2`). Both contain third-party QEMU/OVMF packages only, not Baryon OS software. | `j-observed` |

## 3. What the MPL-2.0 application already granted

**Rule (`upstream`, MPL-2.0 in `LICENSE`).** Each Contributor grants a
world-wide, royalty-free, non-exclusive licence (§2.1). The grant becomes
effective for each Contribution when the Contributor first distributes it
(§2.2). The rights terminate automatically only on non-compliance (§5.1).
Recipients may keep distributing under the version they received (§10.2). A
Larger Work may combine Covered Software with other terms, provided the MPL
duties for the Covered Software are met (§3.3). The licence grants no
trademark rights (§2.3).

**Application (`judgement`).**

1. Every registered file, in the form published on the public `main` branch
   between 2026-11-09 and the date the owner changes the licence, is licensed
   under MPL-2.0 to every recipient. Changing `LICENSE` later does not revoke
   those grants. Anyone may fork, modify, use commercially and redistribute
   those versions, subject to MPL-2.0. MPL-2.0 contains no unilateral
   revocation clause; whether Dutch law would allow ending a free,
   indefinite licence is an open question for counsel (Q-1), and this
   assessment does not rely on such termination.
2. The owner is the licensor, not a licensee, of the owner's own code. The
   owner is therefore free to distribute **later** versions under any terms,
   including proprietary terms, insofar as the owner holds all rights in that
   code (section 4).
3. Assuming the repository was public from creation (owner to confirm),
   files published between 2026-10-27 and 2026-11-09 carried no open licence.
   For those versions, other users received only the rights in the GitHub
   Terms of Service for public content (see [the legal register](j70-legal-requirements-register.md)).
   Most of those files later entered the register, so their later public
   versions are MPL-licensed anyway.
4. Material outside the register (documentation, logos, the Orbital v2 visual
   identity, research text, evidence) was not licensed under MPL-2.0. It
   remains "all rights reserved", apart from the GitHub Terms of Service grant
   for public content and third-party terms.
5. The register plus `LICENSING.md` plausibly serves as the MPL Exhibit A
   notice "in a location where a recipient would be likely to look". J does
   **not** treat the missing per-file SPDX lines as limiting the grant. Counsel
   should confirm this (Q-2).

**Practical consequence (`judgement`).** The last MPL-licensed public version
stays available to everyone. A competitor could continue it under MPL-2.0 and
must then keep those files open. The commercial product's protection must
therefore rest on later development, on components never published under
MPL-2.0, on the Baryon OS trademark, and on the commercial licence and support
terms. It cannot rest on withdrawing the earlier grant.

**Interim exposure (`judgement`, blocker B-1).** As long as `LICENSING.md`
stays unchanged, every push of a registered or newly registered file to the
public repository extends the MPL-2.0 grant to that new code. This continues
today. Section 6 lists the options. J changes none of these files without the
owner's approval.

## 4. Relicensing authority by category of material

The owner can relicense or restrict only material in which the owner holds the
rights. Git authorship does not prove copyright ownership
(`judgement`; see also [the contributor-history audit](j10-contributor-history.json)).

| Category | Observation | Authority for proprietary terms (`judgement`) | Action |
| --- | --- | --- | --- |
| Human-authored project code and text | All human commit authors on `main` are identities of the project owner (`j-observed`, `git log` author names and addresses). | The owner, as a natural person. A later transfer to a company needs a written deed (Auteurswet art. 2(3)). | Owner confirms that no other person wrote, co-wrote or commissioned material (D-3). |
| AI-assisted material | 629 commits carry a Claude co-author trailer, 38 a `Copilot` trailer and 26 a `copilot-swe-agent[bot]` trailer (`j-observed`, trailer count on `main`). 168 merged pull requests came from `codex/*` branches; their commits carry no AI trailer (`j-observed`, `gh pr list --search head:codex`). | Copyright under EU law needs the author's own intellectual creation reflecting free and creative choices (CJEU C-5/08 *Infopaq*, C-145/10 *Painer*, C-683/17 *Cofemel*). Where the owner directed, selected, reviewed and revised the output, protection is plausible but unproven per file. | Do not claim exclusive copyright over material without human creative input. Rely on the licence contract (accepted at download and installation) for every distributed copy. Counsel question Q-3. |
| Entirely AI-generated material | Git cannot distinguish it from AI-assisted material. Trailers record assistance, not the share of human creation. | May be unprotected by copyright. The owner may still distribute it under contract terms, but cannot stop independent reuse by someone who obtained it outside that contract. | Owner statement of working method (D-3). Keep confidential future code private so that contract and trade-secret protection apply (section 6). |
| AI provider terms | Not yet verified per provider and plan. | Provider terms usually allocate output rights to the user as between the parties. They cannot create copyright where the law grants none. | Record the plans and terms in force for Anthropic, GitHub Copilot, OpenAI Codex and CodeRabbit (D-4). |
| Bot contributions | `dependabot[bot]`: 23 commits, version and lock updates. `coderabbitai[bot]`: 12 commits, about 2,400 inserted lines, mostly documentation. `code-coverage-agent[bot]`: one commit, 884 lines (`j-observed`). | Version bumps are unlikely to be original works. CodeRabbit and coverage-agent text needs the provider's terms. | Review the 13 non-Dependabot bot commits; rewrite any material whose terms are unclear before the commercial release (D-4). |
| External human contributions | None observed in author fields or co-author trailers (`j-observed`). Copied material cannot be detected from Git metadata. | Not applicable so far. | Before accepting any external contribution, adopt contributor terms (later J-70 document). |
| Third-party libraries (Cargo registry crates) | 21 registry archives in the candidate graph; licences are permissive (MIT, Apache-2.0, Zlib) ([J-10 candidates](j10-cargo-candidates.json)). | Not relicensable. Permissive terms allow proprietary distribution with notices; Apache-2.0 also needs NOTICE handling. | Keep notices in the release package; generate a release SBOM. |
| Vendored source | zune-jpeg 0.5.16-rc3, hkdf/hmac 0.13.0, Hayro 0.10.0 fork, LLM Project Docs linter ([THIRD-PARTY.md](../../THIRD-PARTY.md)) | Upstream parts keep MIT/Apache-2.0/Zlib. The owner's own modifications may be licensed on proprietary terms, provided upstream notices stay. | Preserve upstream licence texts; mark the owner's modifications per file. |
| Fonts and visual assets | Open Sans (Apache-2.0), Noto Sans Mono (OFL-1.1), Inter (OFL-1.1, PR #1188). Logos and the Orbital v2 identity are outside the MPL scope. | Fonts are not relicensable; OFL forbids selling the font on its own but allows bundling. Logos and identity: the owner, if the owner created them; tool provenance unknown. | Owner states how logos and Orbital v2 assets were made (D-5). |
| Firmware | SeaBIOS (LGPL-3.0/GPL-3.0), OVMF (BSD-2-Clause-Patent, OpenSSL Apache-2.0) and QEMU (GPL-2.0) appear only in QEMU test bundles ([J-40](j40-distribution-scenarios.md)). | Not relicensable. Mere aggregation does not change the OS licence, but GPL/LGPL source and notice duties apply to every bundle. | D1 pause remains in force until the SeaBIOS duties are met. |
| Documentation | Outside the MPL register, except third-party texts such as the Contributor Covenant adaptation (CC BY-SA 4.0). | The owner, except third-party texts. | Mark documentation "all rights reserved" in the transition. |
| Previously licensed versions | Every registered file version published on public `main` since 2026-11-09. | Irrevocable for recipients (section 3). | Preserve history; record the last MPL commit in a public notice. Do not rewrite Git history. |

## 5. File-by-file transition proposal

The transition applies to **future** versions only. Proposed changes, each
needing owner approval before a lead or CI-owned PR makes it:

| Path | Proposed change | Owner of the edit |
| --- | --- | --- |
| `LICENSE` | Replace the MPL-2.0 text with the Baryon OS proprietary source-available notice (or the Public Preview licence for preview releases). Keep the MPL-2.0 text as `LICENSES/MPL-2.0.txt` for the historical grant and for any third-party MPL files. | Lead, after D-1 |
| `LICENSING.md` | State the cut-off: versions of registered files published up to commit *X* remain available under MPL-2.0; from commit *X+1*, project-owned material is proprietary; third-party terms are unchanged. | Lead, after D-1 |
| `MPL-2.0-FILES.txt` | Freeze it as a historical register with the cut-off commit; stop adding files. | Lead, after D-1 |
| `CONTRIBUTING.md` | Replace the MPL inbound rule with the contributor terms (later J-70 draft); until then, accept no external contributions. | Lead, after D-1 and D-6 |
| SPDX lines (17 files) | Replace `MPL-2.0` with `LicenseRef-BaryonOS-Proprietary` in project-owned files changed after the cut-off. | Builder, after D-1 |
| Cargo manifests | Add `license-file` or `license = "LicenseRef-BaryonOS-Proprietary"` to project crates so SBOMs stop showing NOASSERTION. | Builder/CI, after D-1 |
| `README.md`, `AGENTS.md`, `CLAUDE.md` | Replace "MPL-2.0" statements with the proprietary position and the historical MPL note. These are protected files. | Lead, separate `docs(agents):` commit for AGENTS.md |
| `THIRD-PARTY.md` and component registers | No licence change; add release-package notice references. | J proposes, R/CI package |

No change is made in this PR to any of these paths.

## 6. Interim publication strategy (blocker B-1)

The facts on GitHub plans, runners, CodeQL, Dependabot and merge queue are in
[the legal register](j70-legal-requirements-register.md), section G.

| Option | Effect on licence exposure | Effect on development infrastructure | J assessment |
| --- | --- | --- | --- |
| **A. Freeze now, stay public.** One atomic change: move the MPL-2.0 text from `LICENSE` to `LICENSES/MPL-2.0.txt` and replace `LICENSE` with an "all rights reserved, source visible" notice; state the cut-off commit in `LICENSING.md` and freeze `MPL-2.0-FILES.txt`; replace the 17 MPL SPDX lines. Changing `LICENSING.md` alone would leave new versions declaring MPL-2.0. New code is then visible but not licensed. | Stops new MPL grants from the cut-off commit. Visible code still receives the GitHub Terms of Service grant (view and fork within GitHub), loses trade-secret status and becomes prior art against the owner's own patent filings. | Unchanged: public-repository runner, CodeQL and merge-queue terms continue. | Fastest effective step. Recommended as the immediate measure, with confidential work kept out of the public repository. |
| **B. Make the repository private.** | Stops new grants and new visibility. Earlier MPL grants remain. | Private-repository terms apply: Actions minutes are metered against the Enterprise allowance, and CodeQL code scanning requires a paid GitHub product. | Strongest protection of new work, with recurring cost. Needs owner approval of cost. |
| **C. Split repositories.** Private development repository; public repository with selected components, documentation and preview binaries. | New proprietary work stays confidential; published parts carry explicit terms. | Two sets of CI terms; the public part keeps public-repository benefits. | Recommended target state. It needs a migration plan from CI and Builder. |

**J recommendation (`judgement`):** approve option A immediately as a
stop-gap, then plan option C. Keep any patentable or confidential future work
outside the public repository from today. Europe has no general grace period
for patent novelty, so an invention published in the public repository is
prior art against a later application.

## 7. Evidence limits

- Git metadata cannot detect copied third-party material or establish the
  human share of AI-assisted work.
- The clone count includes CI checkouts and does not identify recipients.
- The legal conclusions are J's judgement and need confirmation by qualified
  Dutch counsel where listed.

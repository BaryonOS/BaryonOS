# J-70 owner decisions and questions for counsel

> **DRAFT — decision list prepared by Specialist J (AI-assisted); not legal
> advice.** Each item names what J needs from the project owner. Nothing below
> is decided until the owner answers on [issue #849](https://github.com/BaryonOS/BaryonOS/issues/849).
> Commercially sensitive answers (prices, trademark filing intent, the
> licensor's private details) belong in a private channel, not in this public
> repository.

Background: [MPL transition assessment](j70-mpl-transition-assessment.md),
[Public Preview licence draft](j70-public-preview-licence-draft.md) and
[legal requirements register](j70-legal-requirements-register.md).

## Decisions needed now

| ID | Decision | J recommendation | Why now |
| --- | --- | --- | --- |
| **D-1** | Interim stop of new MPL-2.0 grants (blocker B-1): option A (freeze the MPL register at a cut-off commit, repository stays public), B (make the repository private) or C (split private development and public repositories). | A immediately, then C before the first official preview. A binary-only preview protects no source while the repository stays public ([binary preview assessment](j70-binary-preview-distribution.md)). | **Decided 16 Dec 2026:** prepare option A (draft #1200) and prepare option C in parallel without costs or a visibility change ([option C preparation](j70-option-c-repository-split.md)). |
| **D-2** | Licensor identity for the licence texts. | Recorded privately by the owner; not part of this public repository. No registration, transfer, binding contract or cost without separate owner approval. | The licence texts and any trademark application name the licensor. |
| **D-3** | Owner statement on authorship and on the working method with AI tools (direction, review, revision). | A private declaration, kept outside the public repository. | It supports relicensing authority and copyright in AI-assisted material. Verified in the repository: all human commit authors on `main` are identities of the project owner. The extent of protection for AI-assisted code is a counsel question (Q-3, Q-11). |
| **D-4** | AI and bot tool terms: record the output-rights terms of the AI services and local models used in development. | J inventories the services used and checks their terms against the providers' own pages; plan details stay private. | Needed for the category table in the transition assessment. Provider terms differ on output assignment and on commercial use; a contractual assignment of output does not by itself create copyright (Q-10, Q-11). |
| **D-5** | Origin of logos and the Orbital v2 visual identity (hand-made, commissioned, or generated with which tool). | Owner states origin privately. **Decided 16 Dec 2026 (owner):** J documents the provenance and usage rights of logos, the Orbital identity, icons, illustrations, typography and AI-assisted or external design elements. The owner supplies missing facts only; confidential evidence stays private. | Trademark filing and asset ownership depend on it. **Owner declaration received 16 Dec 2026:** the name, the logo concept and the Orbital direction come from the owner. AI turned them into SVG and a design system under the owner's direction. Verified in the repository: the icons are original geometry and all six typefaces are OFL-1.1. The logo and name are best protected as trademarks (D-7, owner approval before filing). |
| **D-6** | External contributions: pause acceptance of all external contributions until contributor terms exist. | Yes. **Decided 16 Dec 2026 (owner):** Yes. External code contributions are paused until contribution terms exist; bug reports, feedback, suggestions and vulnerability reports stay welcome. J prepares proportionate, non-retroactive contribution terms ([draft](j70-contributor-terms-draft.md)). | No external human contribution exists yet; keeping it that way preserves sole authority. |

## Decisions needed before the first official Public Preview

| ID | Decision | Options |
| --- | --- | --- |
| **D-7** | Product name used in the licence texts. | "Baryon OS" (current owner rule). A name-clearance search was run on 2026-12-16; its results are given to the owner outside this repository. | **Decided 16 Dec 2026 (owner):** The name stays "Baryon OS". J prepares a preliminary search assessment (BOIP, EUIPO, international databases, Nice classes, domains) and an EU protection strategy. A database search is not clearance; paid searches, counsel and filings need owner approval.
| **D-8** | Preview expiry policy. | Fixed calendar end date per release; fixed period (for example 180 days) from the release date; or "until the next preview plus N days". J recommends a stated calendar end date per release, without technical enforcement. | **Decided 16 Dec 2026 (owner):** Each Public Preview states an evaluation and support end date. No technical time bomb, forced shutdown, destructive expiry, data lockout, artificial hardware restriction or forced paid conversion; users keep access to their data.
| **D-9** | Whether the preview collects any personal data (crash reports, accounts, newsletter). | None by default (recommended). Any collection changes the consumer-law and GDPR analysis. | **Decided 16 Dec 2026 (owner):** Privacy by design and by default are binding. No mandatory accounts, telemetry, advertising identifiers, behavioural tracking, automatic crash uploads, unnecessary device identification or continuous online licence verification. Optional diagnostics only when transparent, proportionate, authorised and minimised.
| **D-10** | Language of the licence for consumers. | English only, or English plus Dutch. J recommends adding a Dutch version for Dutch consumers. | **Decided 16 Dec 2026 (owner):** English and Dutch versions of the consumer-facing licence terms.
| **D-11** | Distribution channel and audience: EU only or worldwide; own website or GitHub Releases. | Determines VAT, export and jurisdiction work. Earlier open item D4 (Dutch establishment) is part of this decision. | **Decided 16 Dec 2026 (owner):** International availability where legally permitted, with EU availability first. baryonos.org is the official product platform; GitHub Releases carries free preview downloads. No paid release where material obligations are unresolved.
| **D-13** | Commercial base model and licence verification ([comparison](j70-commercial-licensing-models.md)). | J recommends a major-version licence with paid upgrades and a published support calendar, and an offline-verified signed licence file (subject to B review). No prices are proposed. | **Decided 16 Dec 2026 (owner):** Supersedes the major-version recommendation: a one-time purchase licence per device with a permanent right of use. All compatible future generations, major upgrades, feature and security updates, bug fixes, reinstallation and recovery are included for the supported lifetime of that device. No subscription, paid upgrade, mandatory account or continuous online activation. Offline, privacy-preserving licence verification; ordinary repairs and component changes need no new licence; fair recovery after motherboard replacement; transfer as consumer law requires. A licensing failure never destroys data, blocks recovery or withholds required security updates. Prices need separate owner approval. Joint design with Builder for owner review: [device licence design](j70-device-licence-design.md). Refined by O-1 to O-4 (third round).
| **D-14** | Option C variant, any spending and the visibility change ([option C preparation](j70-option-c-repository-split.md)). At current CI volume (about 1.0 M minutes a month) a full private move exceeds the included allowance within days. | **Decided 16 Dec 2026:** not pursued. The public repository and free runners stay; source-available terms in #1200. |
| **D-15** | CodeQL after the transition. The CodeQL CLI terms allow free automated CI analysis only for codebases under an OSI-approved licence, unless a paid GitHub Advanced Security licence applies; GitHub's docs enable code scanning on public repositories without a licence condition. | J recommends asking GitHub Support in writing (no cost) before or soon after #1200 merges; alternatives are paid Code Security or replacing CodeQL. Not a required check; merges are unaffected. | **Decided 16 Dec 2026 (owner):** J drafts a written GitHub Support inquiry on free hosted runners, CodeQL, Advanced Security features, secret scanning and push protection, supply-chain features and Enterprise entitlements, and checks CodeRabbit eligibility separately. Security features stay on; free or local alternatives are prepared only if needed. No paid services.
| **D-16** | Optional hybrid architecture: keep selected future components in a private repository built by the public repository's workflows ([hybrid study](j70-hybrid-private-components.md)). | J recommends no hybrid now; if wanted, a pilot with one non-security component under the controls in the study, after CI review. Not a prerequisite for #1200. | **Decided 16 Dec 2026 (owner):** No split or migration now. Private components remain an optional future step, only for a demonstrable IP, confidentiality or patent benefit and after the checks in the hybrid study.
| **D-17** | Media formats for FR-A06 and FR-A07 ([codec patent assessment](j70-media-codec-patents.md)). | **Decided 17 December 2026:** pursue multimedia independence (no proprietary codec binaries, licensing servers, cloud services or vendor runtime components). H.264 and AAC stay in the intended product scope. Builder investigates independent, memory-safe native Rust decoders (playback before encoding) in a modular multimedia engine; CI covers conformance, malformed-file testing, fuzzing, performance and native playback acceptance. J runs a profile- and jurisdiction-specific freedom-to-operate assessment (H.264 Baseline, Main and High; AAC-LC; decoder only; expired European patents, remaining claims, design-around options, EU versus worldwide distribution). Independent implementation is not assumed to remove patent obligations. No licence agreement, cost or distribution with unresolved patent obligations without explicit owner approval. |
| **D-12** | Engaging qualified Dutch counsel to review the Q-list below before the first official preview. | No external service is engaged without owner approval and cost acceptance. | **Decided 16 Dec 2026 (owner):** J prepares a focused review package for a Dutch lawyer (software licensing, IP, consumer protection, technology regulation) after all independent research. Legal fees need explicit owner approval. Package: [counsel review package](j70-counsel-review-package.md).

## Security, support and accessibility decisions (16 December 2026)

| ID | Decision (owner, 16 Dec 2026) |
|---|---|
| S-1 | Security and privacy addresses on the project domain, which may share one monitored mailbox. CI sets up delivery on the existing domain infrastructure without recurring costs. The addresses are not published until delivery, access control, monitoring, spam protection and retention are verified. |
| S-2 | J prepares CRA reporting procedures (ENISA single reporting platform, Dutch CSIRT) after verifying applicability, registration and dates. A free preview is not assumed exempt. |
| S-3 | Internal targets: acknowledgement within 2 business days, triage within 5 business days, critical vulnerabilities and severe incidents immediately. Statutory deadlines prevail; no public guarantee that cannot be kept. |
| S-4 | Device-lifetime software support replaces a fixed period per version: licensed hardware is supported as long as reasonably, technically and securely possible, with objective end-of-support criteria. No arbitrary five-year maximum. No enforceable lifetime promise is published before review and approval ([update policy](j70-update-and-support-policy-draft.md)). |
| S-5 | No paid OS upgrades: all compatible major versions are included in the device licence, with one current OS generation and free upgrade paths. |
| S-6 | Accessibility by design from the first Public Preview, as product acceptance criteria verified natively, not only with web checks ([assessment](j70-accessibility-and-export-assessment.md)). |

## Owner decisions of 16 December 2026 (second round)

Recorded by J. Personal data, amounts and private assessments stay outside
the repository. "Release blocker" means it must be settled before the
named release; nothing here blocks development.

| ID | Owner decision | J status and next step |
|---|---|---|
| D-5 (logo) | The original logo was made with the help of Claude (Anthropic); the exact model version and method are not confirmed. Keep the existing brand identity; no replacement without a reason. | Terms, authorship and human contribution assessed privately. Trademark protection does not depend on copyright and goes through D-7. |
| D-4 (local AI) | Local development uses Qwen4-35B-A3B; local AI-assisted development stays allowed. | Verified on 16 Dec 2026 from the local configuration and logs. Variants: Qwen4-35B-A3B (Ollama q4_K_M, a GGUF quantisation and a derivative of it), Qwen3.6-35B-A3B, Qwen3-Coder-30B, Qwen3.8-27B and Qwen3.5-9B. All carry Apache-2.0. Apache-2.0 sets no conditions on generated output; its notice duties apply only when the model itself is redistributed. Five merged pull requests (#1118 to #1122) were published by the local supervisor after lead review and may contain local-model output. |
| D-4 (Copilot) | The public-code filter must be set to Block. | Recorded; configuration is outside the repository. The filter does not cover every Copilot surface (cloud agent, CLI, code review). |
| #1188 | Content approved. | Marked ready; follows the regular checks and merge queue. |
| D-8 | Provisionally 180 days of support per Public Preview, where lawful; each release states its end date; statutory duties prevail. | Preview licence clause 9 to carry the per-release date. |
| S-1 | Prepare `security@` and `privacy@` on the project domain; the CI test mail is allowed once they work. | Owner step: create the addresses. CI sends the test mail afterwards. |
| S-2 | Prepare CRA compliance and the reporting procedure; check applicability to the current phase. | See the [security and privacy notices draft](j70-security-and-privacy-notices-draft.md). Recital 15 counts "an intention to monetise" as commercial activity, so J does not treat the current phase as exempt (Q-4). |
| D-15 | Present the GitHub Support draft for sending. | Draft kept privately; sent only by the owner. |
| D-12 | Select a specialist ICT and IP lawyer; no commitment without approval. | Prepared privately. |
| D-7 | Prepare a search for the word mark and the figurative mark; EUIPO is preferred over BOIP alone; costs before any filing. | Official fees and a preliminary register search prepared privately. |
| Pricing | One-time purchase. No mandatory subscription for normal use, no mandatory cloud account, no advertising, no sale of user data. The price is a separate decision. | Consistent with D-9, D-13 and S-5. |
| S-4, Q-15 | A sustainable support model in line with the law; no unlimited lifetime promise before counsel review. | [Update and support policy draft](j70-update-and-support-policy-draft.md) keeps the lifetime wording bracketed. |
| D-6 | Prepare contributor terms without opening external contributions early. | [Contributor terms draft](j70-contributor-terms-draft.md); contributions stay closed. |

## Owner decisions of 16 December 2026 (third round)

Recorded by J. Personal matters stay outside the repository.

| ID | Owner decision | J status and next step |
|---|---|---|
| O-1 to O-4 | One device, one purchase, lifetime updates. The production installer requires a valid licence bound to the motherboard; notice-only is rejected. Signed perpetual licences verified offline; component changes and TPM resets keep the licence; the licence follows the device on resale; no migration to another computer. Preview, development and test builds are licensed separately. | Recorded in the [device licence design](j70-device-licence-design.md) section 4 and in ADR-DEVICE-LICENCE-20261216 (proposed). The EU assessment found that *UsedSoft* and Dir. (EU) 2019/770 may require a resale reissue and a conformity reissue; counsel questions CQ-1 to CQ-7. No licence code before owner review of the ADR. |
| #283 | Temporarily exclude the five pages with specific licence obligations from proprietary distribution until verified; keep the twelve quotation pages only where the licence or the quotation exception allows; remove the 637 obsolete pages from active distributed resources while keeping provenance; continue the class-B review. | J executes in a scoped pull request. |
| Privacy scan | CI extends the privacy scanner in report-only mode; existing blocking gates stay; detection quality is measured before any new blocking. | CI owns the change. |
| #1196 | Rewrite this branch into one clean commit with a private recovery point; update outdated licensing assumptions. No repository split is authorised. | Done in this pull request. |
| #1232, #1233 | Proceed through the protected merge queue after reviews, checks, privacy verification and CI's independent verification. | Verified by CI and queued on 16 December 2026. |

## Owner decisions of 17 December 2026

Recorded by J.

| ID | Owner decision | J status and next step |
|---|---|---|
| A-MAP | Add the *new* checks of the [legal acceptance mapping](j70-legal-acceptance-mapping.md) as sub-checks of the named FR criteria, with no new criteria or weights. | CI and Builder track them per FR criterion; the binding matrix is edited by its owners. |
| A-GATE | The release-image gate for R-1, R-2 and R-4 (`tools/release_image_gate.py`) becomes blocking for the release image. | CI owns the change; ordinary pull-request checks are not affected. |
| A-R6 | The non-public SBOM and build record of each preview build (R-6) are kept in private local storage outside the public repository. | No new service and no cost. CI produces them; the owner keeps them. |
| T-1 | Four licence states: VALID, TEMPORARILY_UNVERIFIABLE, INVALID and UNLICENSED. A previously verified licence keeps its entitlements during a temporary verification failure, with controlled continuity and recovery based on trustworthy evidence of prior validity on the same device, bounded so that it cannot become an indefinite bypass. A demonstrably invalid, forged, missing or hardware-mismatched licence does not grant unrestricted use of the paid production environment: the installation is limited to a recovery environment that keeps access to and export of personal data, licence acquisition, recovery, accessibility and necessary security functions. New unlicensed installations do not complete. Legitimate perpetual licences get no expiry date. Builder and CI distinguish technical failures from demonstrably invalid licences and test both independently. | Decided 17 December 2026; supersedes the two options first offered. J verifies the enforcement boundaries against mandatory EU law and consumer rights (Q-20, Q-16, Q-17); Builder revises ADR item 4. |
| T-1b (open) | The two bounds of TEMPORARILY_UNVERIFIABLE in the device-licence ADR: the number of boots and the time since the last VALID check, whichever comes first, before a device with a technical verification failure enters the recovery environment. | J's legal starting point (`judgement`): the bound must leave a legitimate buyer enough time to complete the free repair or re-binding route without losing entitlements, and the repair route must not depend on the licensor being reachable at that moment; J suggests no shorter than 30 days. The values themselves are a policy choice for the owner. |

## Questions for qualified legal review

| ID | Question |
| --- | --- |
| Q-1 | Can a licensor under Dutch law terminate the MPL-2.0 grant for already-published versions (for example on a reasonable notice period)? J's working assumption is no, and the strategy does not rely on it. |
| Q-2 | Does `LICENSING.md` plus the explicit register validly place the 971 listed files under MPL-2.0 despite the missing per-file notices, and does the register's scope limit the grant to those files? |
| Q-3 | To what extent is code written with AI assistance under the owner's direction protected by copyright under Dutch and EU law, and how should the commercial EULA be framed for material that may be unprotected? |
| Q-4 | Is a free Public Preview, where a later release may be offered for a price, a supply "in the course of a commercial activity" under Regulation (EU) 2024/2847 and Directive (EU) 2024/2853, and does the unfinished-software rule cover it? |
| Q-5 | Are the preview restrictions (no production use, no redistribution, no derivative works) and the liability cap enforceable against consumers under articles 6:233 and 6:236–6:237 of the Dutch Civil Code? |
| Q-6 | Which consumer pre-contractual information and withdrawal-right steps apply to a paid download of the commercial release, and to a free preview? |
| Q-8 | Is the owner, as sole licensor, free of the MPL-2.0 §3.2 source duty when distributing binaries built from files whose earlier versions were published under MPL-2.0? |
| Q-9 | How far does the *UsedSoft* exhaustion rule (C-128/11) limit transfer restrictions in a perpetual per-major-version consumer licence? |
| Q-10 | If AI services under consumer terms with a "non-commercial use only" clause were used for project code, does that clause affect the output assignment or the rights in that code? |
| Q-11 | How far is AI-assisted code protected by copyright under the EU originality standard (human intellectual creation), and what records of human direction strengthen it? |
| Q-12 | For a private component: which secrecy measures meet the "reasonable steps" test of Directive (EU) 2016/943 Article 2(1)(c), and is a pre-push patent-novelty check worth its cost? |
| Q-13 | Is a free, time-limited Public Preview "placed on the market" under the European Accessibility Act (Directive (EU) 2019/882) and the Dutch implementing law? |
| Q-14 | How is Baryon OS classified under Regulation (EU) 2021/821 Annex I Category 5 Part 2, is a free Public Preview download from outside the EU released by the General Software Note or the Cryptography Note, and do US export rules apply to the publicly hosted source and binaries? |
| Q-7 | Does a source-available publication of new code under "all rights reserved" create any implied licence beyond the GitHub Terms of Service grant? |
| Q-15 | How can a "supported for the lifetime of the device" promise be worded so that it is enforceable and not misleading (Dir. 2005/29/EC, Dir. (EU) 2019/770 Art. 8(2)), while meeting the CRA duty to state a support end date (Reg. (EU) 2024/2847 Annex II(7))? |
| Q-16 | Under the *UsedSoft* rule (C-128/11), may a perpetual per-device licence restrict moving the licence to another device or person, and which repair and replacement rules are fair? |
| Q-17 | Which device-binding designs for offline licence verification comply with GDPR Art. 25 and the ePrivacy Directive (2002/58/EC) Art. 5(3) without consent? |
| Q-19 | Do the Dutch author-contract rules (Auteurswet art. 25b–25h) apply to free inbound contributor licences, and how do they affect the [contributor terms draft](j70-contributor-terms-draft.md)? |
| Q-20 | May a consumer device licence that promises lifetime compatible updates withhold non-security feature updates after a failed licence check, including a wrongful one, without a lack of conformity under Dir. (EU) 2019/770 Art. 8 and its Dutch implementation in Book 7, Title 1A of the Civil Code (open owner decision T-1)? |
| Q-21 | Does distribution of an independently written H.264 (Baseline, Main, High) and AAC-LC decoder in the EU infringe any European patent still in force that is listed in the Via LA AVC and AAC pools, and can any such claim be avoided by a profile restriction or a standard-conformant design-around (owner decision D-17; [codec assessment](j70-media-codec-patents.md))? |

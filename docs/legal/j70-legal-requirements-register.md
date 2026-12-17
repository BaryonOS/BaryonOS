# J-70 legal requirements register (Netherlands and EU)

> **DRAFT — internal register, not legal advice.** Prepared by Specialist J
> (AI-assisted). It records which rules apply to Baryon OS at each stage and
> where the primary text is. Conclusions marked `judgement` need confirmation
> by qualified Dutch counsel ([questions Q-1 to Q-7](j70-owner-decisions.md)).

**Recorded:** 2026-12-16. **Verification status:** rows marked *checked* were
compared with the primary text on 2026-12-16. Because EUR-Lex and
wetten.overheid.nl block scripted fetches, the same texts were read through
the Publications Office cellar and the official BWB repository. Rows marked
*to verify* cite well-known provisions that were not re-read this round.

**Stages.** **S** = public source repository (now); **P** = free Public
Preview release; **C** = paid commercial release.

## A. Copyright, software and licences

| ID | Rule | Primary source | Status | Applies | Consequence (`judgement`) |
| --- | --- | --- | --- | --- | --- |
| A-1 | Computer programs are protected as literary works; originality is the author's own intellectual creation. | Dir. 2009/24/EC Art. 1; CJEU C-5/08 *Infopaq*, C-145/10 *Painer*, C-683/17 *Cofemel* | to verify | S, P, C | AI-assisted material is protected only to the extent of human creative choices ([assessment §4](j70-mpl-transition-assessment.md)). |
| A-2 | Contract terms contrary to Art. 5(2) (back-up copy), 5(3) (observe, study, test) and 6 (decompilation for interoperability) are void. Art. 5(1) (use and error correction) applies only "in the absence of specific contractual provisions". | Dir. 2009/24/EC Art. 8, second paragraph | checked | P, C | The EULAs must not contradict these rights; [preview draft clause 6](j70-public-preview-licence-draft.md) preserves them. |
| A-3 | Dutch implementation: 45i (loading and running is reproduction), 45j (use by the lawful acquirer; loading, display and error correction cannot be prohibited by contract, second sentence), 45k (back-up copy), 45l (observe, study, test), 45m (decompilation). | Auteurswet arts. 45i–45m (BWBR0001886, version 2026-01-01) | checked | P, C | As A-2. |
| A-4 | Transfer of copyright and exclusive licences require a written instrument; a transfer is delivered by deed. | Auteurswet art. 2(3); BW 3:95 | checked | S, P, C | If a company becomes licensor, the owner transfers the rights by deed first (D-2). |
| A-5 | Public content on GitHub grants other users a non-exclusive licence to use, display, perform and reproduce it through the service, including forking. Further rights need a separate licence. | GitHub Terms of Service D.5 (effective 2026-04-27) | checked | S | Public visibility alone grants view and fork rights on GitHub, but no right to use the code elsewhere. |
| A-6 | MPL-2.0 grants already made stay with recipients. | MPL-2.0 §§2.1, 2.2, 5.1, 10.2 | checked (repository `LICENSE`) | S | See the [transition assessment](j70-mpl-transition-assessment.md). |

## B. Contract and consumer law

| ID | Rule | Primary source | Status | Applies | Consequence (`judgement`) |
| --- | --- | --- | --- | --- | --- |
| B-1 | Dutch law may be chosen, but a consumer keeps the protection of the mandatory law of the country of habitual residence; consumers may sue at home. | Reg. (EC) 593/2008 (Rome I) Art. 6(2); Reg. (EU) 1215/2012 (Brussels Ia) Art. 18 | to verify | P, C | [Preview draft clause 16.3](j70-public-preview-licence-draft.md). |
| B-2 | Digital-content rules apply where the consumer pays a price **or** provides personal data used beyond supplying the content. A free supply without such data is outside scope. | Dir. (EU) 2019/770 Art. 3(1); NL: BW arts. 7:50aa–7:50ap, scope 7:50ab | checked | P (only if personal data is collected), C | A free preview without data collection (D-9) falls outside these rules; the commercial release falls inside. |
| B-3 | Updates, including security updates, are owed for the contract period (continuous supply) or the period the consumer can reasonably expect (single supply). | Dir. (EU) 2019/770 Art. 8(2); BW 7:50ae(4) | checked | C | The commercial licence needs a stated security-update period; this links to the CRA support period (C-4). |
| B-4 | Withdrawal right for non-tangible digital content is lost after performance starts only with prior express consent, acknowledgement of the loss and the trader's confirmation. | Dir. 2011/83/EU Art. 16(m) as amended by Dir. (EU) 2019/2161; BW 6:230p sub g | checked | C | The paid download flow must collect consent and acknowledgement and send a confirmation. |
| B-5 | Unfair-terms control for consumer general terms (grey and black lists). | BW 6:233(a), 6:236, 6:237 | to verify | P, C | Liability caps and restrictions need counsel review (Q-5). |
| B-6 | Pre-contractual information for distance contracts and general provider information for online services. | Dir. 2011/83/EU Art. 6; BW 6:230m; Dir. 2000/31/EC Art. 5; BW 3:15d | to verify | C (and P for provider identity on the website) | Licensor identity and contact details must be published (D-2). |

## C. Product and cybersecurity law

| ID | Rule | Primary source | Status | Applies | Consequence (`judgement`) |
| --- | --- | --- | --- | --- | --- |
| C-1 | The Cyber Resilience Act applies generally from 11 December 2027. Chapter IV applies from 11 June 2026. Art. 14 reporting of actively exploited vulnerabilities and severe incidents applies from **11 September 2026**. | Reg. (EU) 2024/2847 Art. 71(2) | checked | P, C | Reporting duties are already live for products made available in a commercial activity. |
| C-2 | Art. 14 reporting also covers products placed on the market before 11 December 2027; other requirements reach them only after substantial modification. | Reg. (EU) 2024/2847 Art. 69(2)–(3) | checked | P, C | A vulnerability-handling and reporting process is needed now if any preview counts as commercial (Q-4). |
| C-3 | Member States may not prevent unfinished software that does not comply from being made available, if it is available only for a limited period required for testing, carries a visible sign of non-conformity and is not offered for any other purpose. Safety components are excluded. | Reg. (EU) 2024/2847 Art. 4(3)–(4), recital 37 | checked | P | The preview needs a fixed testing period (D-8) and a visible non-conformity marking. Clause 11.1 and Annex A of the preview draft carry it. |
| C-4 | "Operating systems" are important products in Annex III, Class I (point 11). Conformity assessment for Class I needs harmonised standards or third-party assessment. | Reg. (EU) 2024/2847 Annex III Class I point 11; Art. 32(2) | checked (Annex III; Art. 32(2), 16 Dec 2026: without full harmonised standards, common specifications or a certification scheme at level "substantial", module B+C or module H applies) | C | The commercial release needs a CRA conformity route; plan it with Builder and CI well before 11 December 2027. |
| C-5 | Commercial activity includes charging a price or intending to monetise; free open-source software not monetised by its manufacturer is not commercial. | Reg. (EU) 2024/2847 recitals 15–19 | checked | S, P | Because Baryon OS is intended to be sold, the open-source exclusions are unlikely to help; the preview's status depends on C-3 and Q-4. |
| C-6 | Software is a product under the new Product Liability Directive. It covers products placed on the market or put into service after **9 December 2026** (transposition deadline 9 December 2026). | Dir. (EU) 2024/2853 Arts. 2(1), 4(1), 22(1) | checked | P (if commercial), C | Releases placed on the market after 9 December 2026 fall within the Directive's temporal scope. Whether and how Dutch law has transposed it is not yet verified, so the exact national rules remain open. |
| C-7 | Free and open-source software developed or supplied outside a commercial activity is excluded. | Dir. (EU) 2024/2853 Art. 2(2) | checked | S, P | Not reliable for a product intended for sale. |
| C-8 | Liability towards the injured person cannot be limited or excluded by contract. | Dir. (EU) 2024/2853 Art. 15 | checked | P, C | Preview draft clause 12.2 carves this out. |
| C-9 | Operating systems for consumer general-purpose computers placed on the market after 28 June 2025 must meet the accessibility requirements of Annex I; supply free of charge in a commercial activity counts; no microenterprise exemption for products. | Dir. (EU) 2019/882 Arts. 2(1)(a), 3, 4, 7, 14 | checked | P, C | See the [assessment](j70-accessibility-and-export-assessment.md), Part A; S-6, Q-13. Netherlands: Implementatiewet toegankelijkheidsvoorschriften producten en diensten (Stb. 2024, 87), in force 28 June 2025; Warenwetbesluit toegankelijkheidsvoorschriften 2024 (Stb. 2024, 123) art. 2(1)(a) names operating systems for consumer computers (research report; designation of the supervisor to verify). |
| C-10 | Export of Category 5 Part 2 (information security) software outside the EU needs an authorisation unless the General Software Note ("in the public domain") or the Cryptography Note applies. | Reg. (EU) 2021/821 Art. 3, Annex I GSN and Cat. 5 Part 2 Note 3 | checked (notes); classification to verify | P, C | See the [assessment](j70-accessibility-and-export-assessment.md), Part B; Q-14, D-11. |
| C-11 | Software is a product under the new product liability rules: no-fault liability for damage caused by defective software, including updates and missing security updates. Applies to products placed on the market after 9 December 2026; free and open-source software outside a commercial activity is excluded. | Dir. (EU) 2024/2853 Arts. 2, 4, transposition 9 Dec 2026 | checked (dates, scope); Dutch implementation: Implementatiewet richtlijn herziening productaansprakelijkheid (Stb. 2026, 422), in force 9 Dec 2026 (research report from primary sources; text not re-read by J) | P, C | Previews from a business are probably in scope (with Q-4). Insurance is an owner cost decision. |
| C-12 | AI systems (Art. 3(1)) that interact directly with people must tell users they are interacting with AI unless obvious (Art. 50(1)). The Regulation applies from 2 August 2026; prohibitions and AI literacy from 2 February 2025. Reg. (EU) 2026/1744 (Digital Omnibus on AI, OJ 24.7.2026) moves high-risk rules to 2 December 2027 (Annex III) and 2 August 2028 (Annex I), and sets 2 December 2026 for Art. 50(2) marking by generative systems already on the market. | Reg. (EU) 2024/1689 Arts. 3(1), 50, 113, as amended by Reg. (EU) 2026/1744 | checked (text); checked, including Reg. (EU) 2026/1744; classification of Baryon OS features to verify | P, C | Local AI features: disclosure as an acceptance criterion; high-risk use is not expected. |
| C-13 | Connected products placed on the market after 12 September 2026 must be designed so users can access product data (Art. 3(1)); the Regulation applies from 12 September 2025. | Reg. (EU) 2023/2854 Arts. 2(5), 3, 50 | checked (dates, definition); whether a general-purpose OS or NAS role is a connected product or related service to verify | C | Local-first design and export (D-9) point the same way; counsel with Q-17. |
| C-14 | Repair obligations apply to goods listed in Annex II (for example phones, tablets, servers, displays), from 31 July 2026. An operating system sold on its own is not listed. | Dir. (EU) 2024/1799 Art. 19, Annex II | checked | OEM only | Relevant if Baryon OS ships preinstalled on listed hardware. |
| C-15 | Ecodesign requirements, including on software updates and premature obsolescence, apply only through product-group delegated acts; Reg. (EU) 2023/1670 already sets operating-system update duties for phones and tablets. | Reg. (EU) 2024/1781 Arts. 2, 5 | checked (framework); no act for PC operating systems found | monitor | Monitor the Commission working plan; S-4 already exceeds the phone and tablet floor. |
| C-16 | A Digital Fairness Act is a proposal, not law. The Commission adopted the proposal on 11 November 2026, jointly with a Simplification Directive (Commission Digital Fairness Act page, read 17 December 2026). The COM number, the procedure number and the directives it amends are not yet confirmed from the proposal text; its preparatory Fitness Check covered Dir. 2005/29/EC, 2011/83/EU and 93/13/EEC. | Commission proposal of 11 November 2026 | proposal; monitor the legislative procedure | monitor | D-9 and the owner principles already exclude dark patterns and forced subscriptions. |
| C-17 | Dutch CRA implementation: bill "Uitvoeringswet verordening cyberweerbaarheid" (kamerstuk 36875) makes the Minister of Economic Affairs the notifying and market surveillance authority; adopted by the Tweede Kamer on 10 Sep 2026, pending in the Eerste Kamer. | Kamerstuk 36875 | bill, not law (research report from primary sources) | P, C | Monitor; the reporting route (S-2) follows the designated authority and CSIRT. |

Open point: EUR-Lex lists corrigenda to Reg. (EU) 2024/2847 and a pending
amendment proposal COM(2026) 590. J has not yet checked whether they alter
Arts. 4, 14, 69, 71 or Annex III.

## D. Data protection

| ID | Rule | Primary source | Status | Applies | Consequence (`judgement`) |
| --- | --- | --- | --- | --- | --- |
| D-1 | Information to data subjects, lawful basis, data protection by design. | Reg. (EU) 2016/679 (GDPR) Arts. 6, 13, 25 | to verify | S (issues, discussions), P, C | A privacy notice is needed for downloads, bug reports, support and sales, even if the OS sends no telemetry. |

## E. Tax and commerce

| ID | Rule | Primary source | Status | Applies | Consequence (`judgement`) |
| --- | --- | --- | --- | --- | --- |
| E-1 | Software downloads, including updates, are electronically supplied services. | Impl. Reg. (EU) 282/2011 Art. 7(1), 7(2)(a), Annex I point 2(a) | checked | C | VAT treatment follows the rules for electronic services. |
| E-2 | Cross-border B2C electronic services are taxed in the customer's Member State above an EU-wide threshold of EUR 10,000 per year (current and preceding year). | Dir. 2006/112/EC Art. 59c(1)(c); Wet OB 1968 art. 6k | checked | C | Plan for the One-Stop-Shop scheme once paid sales start; tax advice is an owner decision. |

## F. Trademarks, patents and know-how

| ID | Rule | Primary source | Status | Applies | Consequence (`judgement`) |
| --- | --- | --- | --- | --- | --- |
| F-1 | Benelux and EU trademarks are obtained by registration (BOIP, EUIPO). Protection of an unregistered name is limited. | Benelux Convention on Intellectual Property (BCIP); Reg. (EU) 2017/1001 | to verify | S, P, C | A name-clearance search was run on 2026-12-16; its results are given to the owner outside this repository. A professional clearance opinion is advised before any further step (D-7, D-12). |
| F-2 | Programs for computers "as such" are excluded from patentability; inventions with technical character may be patented. Novelty is destroyed by any prior public disclosure; Europe has no general grace period. | European Patent Convention Arts. 52(2)(c), 52(3), 54, 55 | to verify | S | Material already published in the public repository is prior art against the owner's own later applications. Keep potentially patentable work private until a filing decision. |
| F-3 | Trade-secret protection requires reasonable steps to keep the information secret. | Dir. (EU) 2016/943 Art. 2(1); Wet bescherming bedrijfsgeheimen art. 1 | to verify | S, C | Code in a public repository cannot be a trade secret. The owner kept the repository public (16 Dec 2026); confidential future work would need the [hybrid study](j70-hybrid-private-components.md) route (D-16). |

## G. GitHub infrastructure by repository visibility

| ID | Item | Public repository | Private repository (organisation on GitHub Enterprise Cloud) | Primary source | Status |
| --- | --- | --- | --- | --- | --- |
| G-1 | Standard GitHub-hosted Actions runners | Free | Billed against an included USD 300 per month compute allowance (about 50,000 standard Linux minutes), plus 50 GB artifact storage | docs.github.com, GitHub Actions billing | checked |
| G-2 | CodeQL code scanning | Free | Requires the GitHub Code Security add-on, listed at USD 30 per active committer per month | docs.github.com, About code scanning; github.com/security/plans | checked |
| G-3 | Secret scanning push protection | Free | Requires GitHub Secret Protection, listed at USD 19 per active committer per month | github.com/security/plans; About push protection | checked |
| G-4 | Dependabot alerts and security updates | Available | Available; no add-on named | docs.github.com, About Dependabot alerts / security updates | checked |
| G-5 | Merge queue | Available (organisation-owned) | Available on Enterprise Cloud | docs.github.com, Managing a merge queue | checked |
| G-6 | Rights of other users | View and fork through GitHub (A-5) | None beyond invited collaborators | GitHub Terms of Service D.5 | checked |
| G-7 | CodeRabbit PR reviews | Free; the stated condition is a public repository, not an OSI-approved licence, so a source-available licence keeps it. Free reviews are rate-limited | No free PR reviews stated | coderabbit.ai/pricing and coderabbit.ai/oss (product pages; terms and rate limits not reviewed) | checked 2026-12-17 |

The project's current Actions consumption on public runners has not been
measured against the private allowance. CI should estimate it before the
owner decides between options B and C (D-1); J authorises no paid service.

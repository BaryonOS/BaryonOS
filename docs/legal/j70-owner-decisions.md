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
| **D-1** | Interim stop of new MPL-2.0 grants (blocker B-1): option A (freeze the MPL register at a cut-off commit, repository stays public), B (make the repository private) or C (split private development and public repositories). | A immediately, then plan C. | Every push of registered files to the public repository currently extends the MPL grant to new code. |
| **D-2** | Licensor identity: the owner as a natural person (sole trader, *eenmanszaak*) or a company (for example a *BV*). | Decide before any licence text is published. If a company is used, transfer the owner's copyrights to it by written deed. | The licence, the trademark applicant and the commercial-activity facts under EU product law depend on it. |
| **D-3** | Owner statement on authorship: confirm that no other person wrote, co-wrote, commissioned or paid for any Baryon OS material, and describe the working method with AI tools (direction, review, revision). | Provide a short signed statement for the legal file (kept private). | It establishes relicensing authority and supports copyright in AI-assisted material. |
| **D-4** | AI and bot tool terms: identify the plans used for Anthropic Claude, GitHub Copilot, OpenAI Codex, CodeRabbit and the code-coverage agent, so J can record each provider's output-rights terms. | Owner lists plans; J records the terms. | Needed for the category table in the transition assessment. |
| **D-5** | Origin of logos and the Orbital v2 visual identity (hand-made, commissioned, or generated with which tool). | Owner states origin privately. | Trademark filing and asset ownership depend on it. |
| **D-6** | External contributions: pause acceptance of all external contributions until contributor terms exist. | Yes. | No external human contribution exists yet; keeping it that way preserves sole authority. |

## Decisions needed before the first official Public Preview

| ID | Decision | Options |
| --- | --- | --- |
| **D-7** | Product name used in legal texts and trademark filings. | "Baryon OS" (current owner rule) as the word mark; also consider "BARYON" alone. J ran an availability check and reports it privately. |
| **D-8** | Preview expiry policy. | Fixed calendar end date per release; fixed period (for example 180 days) from the release date; or "until the next preview plus N days". J recommends a stated calendar end date per release, without technical enforcement. |
| **D-9** | Whether the preview collects any personal data (crash reports, accounts, newsletter). | None by default (recommended). Any collection changes the consumer-law and GDPR analysis. |
| **D-10** | Language of the licence for consumers. | English only, or English plus Dutch. J recommends adding a Dutch version for Dutch consumers. |
| **D-11** | Distribution channel and audience: EU only or worldwide; own website or GitHub Releases. | Determines VAT, export and jurisdiction work. Earlier open item D4 (Dutch establishment) is part of this decision. |
| **D-12** | Engaging qualified Dutch counsel to review the Q-list below before the first official preview. | No external service is engaged without owner approval and cost acceptance. |

## Questions for qualified legal review

| ID | Question |
| --- | --- |
| Q-1 | Can a licensor under Dutch law terminate the MPL-2.0 grant for already-published versions (for example on a reasonable notice period)? J's working assumption is no, and the strategy does not rely on it. |
| Q-2 | Does `LICENSING.md` plus the explicit register validly place the 971 listed files under MPL-2.0 despite the missing per-file notices, and does the register's scope limit the grant to those files? |
| Q-3 | To what extent is code written with AI assistance under the owner's direction protected by copyright under Dutch and EU law, and how should the commercial EULA be framed for material that may be unprotected? |
| Q-4 | Is a free Public Preview, offered by a business that intends to sell the final product, a supply "in the course of a commercial activity" under Regulation (EU) 2024/2847 and Directive (EU) 2024/2853, and does the unfinished-software rule cover it? |
| Q-5 | Are the preview restrictions (no production use, no redistribution, no derivative works) and the liability cap enforceable against consumers under articles 6:233 and 6:236–6:237 of the Dutch Civil Code? |
| Q-6 | Which consumer pre-contractual information and withdrawal-right steps apply to a paid download of the commercial release, and to a free preview? |
| Q-7 | Does a source-available publication of new code under "all rights reserved" create any implied licence beyond the GitHub Terms of Service grant? |

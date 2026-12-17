# J-70 vulnerability disclosure and privacy notice — draft

> **DRAFT — not in force and not legal advice.** Prepared by Specialist J
> (AI-assisted) as J-70 step 4. Nothing here changes `SECURITY.md` or
> publishes a notice; both need owner approval. Status labels follow the
> [requirements register](j70-legal-requirements-register.md).

## Part A. Vulnerability handling against the Cyber Resilience Act

### A.1 When the duties bite

- No Baryon OS release has been made available yet. Until a Public Preview is
  published, the CRA imposes nothing on the repository itself (register C-1, C-2).
- A Public Preview is unfinished software. Member States may not block it if it
  is offered only for testing, for a limited period, with a visible
  non-conformity sign (register C-3). Recital 37 still expects manufacturers to
  implement the vulnerability-handling requirements "to the extent possible".
- Because Baryon OS is intended to be sold, a preview is likely made available
  in the course of a commercial activity (register C-5). Whether the Art. 14
  reporting duty applies to a preview is **unresolved** (Q-4). The safe course
  is to be able to meet Art. 14 from the first preview.

### A.2 Requirements and current state (`j-observed` against `SECURITY.md` on `main`)

| CRA source (`checked`, Reg. (EU) 2024/2847) | Requirement | Current state | Gap |
|---|---|---|---|
| Art. 13(17) | Single point of contact, easily identifiable, listed in the user information; users choose their means of communication, "not limit such means to automated tools" | GitHub Private Vulnerability Reporting only; needs a GitHub account | Add a non-GitHub route, for example a project security e-mail address (owner decision S-1) |
| Annex I Part II (5) | Put in place and enforce a coordinated vulnerability disclosure policy | `SECURITY.md` describes private reporting; "no acknowledgement, assessment or remediation deadline is guaranteed" | Add target response times and a disclosure rule (A.3) |
| Annex I Part II (6) | Contact address for reporting vulnerabilities, also in third-party components | Same route | Covered once S-1 exists; say that third-party component reports are welcome |
| Annex I Part II (4) | After a fix, publicly disclose fixed vulnerabilities (description, affected versions, impact, severity, remediation); may delay until users could patch | No advisory practice yet | Use GitHub Security Advisories for published releases |
| Annex I Part II (1) | SBOM covering at least top-level dependencies | `tools/sbom.py` exists; first-party licence metadata pending ([inventory](j70-dependency-licence-inventory.md)) | Release SBOM per image (requirement R-6) |
| Annex I Part II (7), (8) | Secure update distribution; security updates without delay and free of charge, with advisories | Signed-update design exists; no release channel yet | Part of the update and support policy (J-70 step 4, next) |
| Art. 14(1)–(2) | Actively exploited vulnerability: early warning within 24 h, notification within 72 h, final report within 14 days after a fix, via the ENISA single reporting platform | No procedure | Internal runbook (A.4); not public |
| Art. 14(3)–(4) | Severe incident: early warning within 24 h, notification within 72 h, final report within one month | No procedure | Same runbook |

### A.3 Proposed additions to `SECURITY.md` (for the path owner; not applied)

1. **Second contact route:** "You can also report by e-mail to
   `<security address>`." (S-1, no personal address in the repository.)
2. **Target times, stated as targets:** acknowledgement within 2 business days;
   first assessment within 5 business days; critical reports at once. These are planning values for the
   owner to confirm, not legal requirements.
3. **Disclosure:** the project publishes an advisory once a fix is available
   for a published release. Reporters are asked not to disclose before then or
   before 90 days, whichever comes first, unless agreed otherwise.
4. **Scope:** reports about third-party components shipped with Baryon OS are
   welcome; the project forwards them upstream.
5. **Supported versions:** once a Public Preview exists, list it with its end
   date (the preview licence limits the test period).

### A.4 Internal Art. 14 runbook (outline; keep outside the public repository)

Art. 14 applies since 11 September 2026 (register C-1). The full runbook,
with deadlines, report contents and a case log, is kept privately by J
(16 December 2026); this outline lists only its structure.

1. Who decides that a vulnerability is "actively exploited" or an incident
   "severe": the project owner, advised by Builder (product) and CI (build
   and release chain).
2. Account on the ENISA single reporting platform (Art. 16) and the CSIRT
   designated as coordinator for the Netherlands; set up before the first
   preview (S-2).
3. Templates for the 24-hour, 72-hour and final reports with the fields listed
   in Art. 14(2) and 14(4).
4. A dated log of awareness time, so the 24-hour clock can be shown.

## Part B. Privacy notice for the project and the Public Preview

### B.1 What personal data the project actually handles (`j-observed`)

| Activity | Data | Who processes it |
|---|---|---|
| Baryon OS itself | None sent to the project: no telemetry, no account, AI only on the device ([privacy contract](../LOCAL-PRIVACY-CONTRACT.md)) | — |
| Downloads from GitHub Releases | IP address and request data | GitHub, as its own controller |
| Issues, discussions, pull requests, private vulnerability reports | GitHub account name, report content, any data the reporter includes | GitHub hosts; the project owner reads and acts on it |
| E-mail to a future security or support address (S-1) | Address, message content | Project owner and the mail provider |
| Future paid licences | Identity, billing, VAT data | Owner and payment provider (not yet chosen) |
| Future device licences ([ADR](../decisions/ADR-DEVICE-LICENCE-20261216.md)) | Licence number, the public part of the device licence key, release statements at resale or reissue; the board evidence (E1/E2) never leaves the device | Owner as licensor |

### B.2 Draft notice (GDPR Arts. 13, 15–22, 77; status *to verify*)

> **Privacy notice — Baryon OS project**
>
> **Controller:** `<licensor name and address>` (owner decision D-2).
> Contact: `<privacy address>`.
>
> **The operating system** sends no personal data to us. It has no telemetry
> and no mandatory account. Network access is controlled per app on your device.
>
> **When you contact us** (an issue, a discussion, a vulnerability report or an
> e-mail) we use what you send to answer you, fix problems and, for security
> reports, meet our legal duties under the EU Cyber Resilience Act. The legal
> bases are our legitimate interest in maintaining a secure product
> (GDPR Art. 6(1)(f)) and, where it applies, a legal obligation (Art. 6(1)(c)).
>
> **Recipients:** GitHub hosts the repository, releases and reports as its own
> controller under the GitHub Privacy Statement; data may be processed in the
> United States. E-mail is handled by our mail provider `<provider; location
> and adequacy decision or safeguards>`. We do not sell or share your data
> with anyone else.
>
> **Retention:** correspondence is kept as long as the matter is open and for
> `<period>` afterwards; security reports as long as needed for the product's
> support period and legal record-keeping.
>
> **You do not have to give us personal data.** Without a way to contact you,
> we cannot reply to your report. We make no automated decisions about you
> and do no profiling.
>
> **Your rights:** access, rectification, erasure, restriction, objection and
> data portability (Arts. 15–22). You may complain to the Dutch Data Protection
> Authority (Autoriteit Persoonsgegevens) or the authority where you live
> (Art. 77).

Checked by J against the GDPR text (16 December 2026): the notice now covers
every item of Art. 13(1) and 13(2) that applies. Art. 13(1)(b) (a data
protection officer) and 13(2)(c) (withdrawal of consent) do not apply,
because there is no DPO and no consent-based processing. Open points:

- **Controller (D-2).** The controller must be named with contact details
  (Art. 13(1)(a)). Which contact details are required is settled privately
  with counsel before publication.
- **Mail provider.** Name the provider and its location before publication,
  after S-1 is set up.

Before paid licences, the notice needs a section on billing, the payment
provider, VAT records and the statutory retention period for tax records
(counsel question). It also needs a section on device licences: the licence
number and licence public key are pseudonymous personal data once linked to
a buyer. `judgement`: the revocation data shipped in public signed updates
should carry only salted or unlinkable digests of revoked licence keys, never
licence numbers (GDPR Art. 25); counsel question Q-17 covers the binding
design.

## Part C. Owner decisions added

| ID | Decision | J recommendation |
|---|---|---|
| S-1 | A non-GitHub security and privacy contact address (needs a domain or mailbox; may cost money) | One project address for security and privacy before the first Public Preview |
| S-2 | Register with the ENISA single reporting platform and the Dutch coordinating CSIRT | Before the first Public Preview, together with the runbook |
| S-3 | Confirm the target response times in A.3 | **Decided 16 Dec 2026:** 2 and 5 business days as internal targets; statutory deadlines prevail |

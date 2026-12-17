# J-70 product and consumer information — template

> **DRAFT — not in force and not legal advice.** Prepared by Specialist J
> (AI-assisted). One sheet that meets three overlapping duties, so release
> pages are written once. Placeholders in `<angle brackets>` need owner
> decisions. Sources marked `checked` were read in the Official Journal text.

## 1. Sources combined

| Source | Applies to | Status |
|---|---|---|
| CRA Annex II (Reg. (EU) 2024/2847) — information and instructions to the user | Every release placed on the EU market; best effort for a Public Preview | `checked` |
| EAA Annex I Section I point 1(b) and Section II (Dir. (EU) 2019/882) — accessible instructions and accessibility description | Same (register C-9) | `checked` |
| Consumer Rights Directive Art. 6(1) (Dir. 2011/83/EU) and BW 6:230m — pre-contractual information for distance contracts | Paid consumer licences only (register B-6) | `checked` against the 2011 text; amendments by Dir. (EU) 2019/2161 *to verify* |

## 2. The sheet

| # | Item | Content for Baryon OS | Source |
|---|---|---|---|
| 1 | Manufacturer / trader | `<licensor name, postal address, e-mail, website>` (D-2) | CRA II.1; CRD 6(1)(b)–(d) |
| 2 | Security contact and disclosure policy | `<security address>` and GitHub Private Vulnerability Reporting; link to `SECURITY.md` (S-1) | CRA II.2 |
| 3 | Product identification | "Baryon OS `<edition>` `<version>`", build identifier and SBOM link | CRA II.3, II.9 |
| 4 | Intended purpose and main features | General-purpose operating system for x86-64 PCs with UEFI; `<supported hardware list>`; security model summary with link to the security documentation | CRA II.4; CRD 6(1)(a) |
| 5 | Known security risks and limits | For a Public Preview: unfinished software, not for sensitive data, with the CRA non-conformity notice (register C-3) | CRA II.5; Art. 4(3) |
| 6 | Declaration of conformity | `<URL>`, commercial release only | CRA II.6; EAA Art. 7 |
| 7 | Security support and end date | "Updates and upgrades for this device at least until `<date>` for its hardware class" (S-4); preview: end of test period | CRA II.7 |
| 8 | Secure use, updates, decommissioning | Links to: first setup, installing updates, turning automatic security updates off, how changes affect data, securely erasing user data; while no non-TPM update path exists (owner B03 decision, 17 December 2026): "Without a working TPM, verified security updates are downloaded and held but not installed" | CRA II.8(a)–(e) |
| 9 | Accessibility | Accessibility features, how to turn them on, assistive technology supported; the instructions themselves in an accessible text format | EAA Annex I I.1(b), II |
| 10 | Compatibility and interoperability | Hardware and file formats supported; technical protection measures (state "none" if no licence-key enforcement is used) | CRD 6(1)(r), (s) |
| 11 | Price and payment | Total price including VAT; for subscriptions, cost per billing period (paid licences only, owner decision) | CRD 6(1)(e), (g) |
| 12 | Right of withdrawal | 14-day right, lost when the download starts only with the consumer's express consent and acknowledgement (register B-4); model withdrawal form | CRD 6(1)(h), (k) |
| 13 | Legal guarantee and support | Statutory conformity rights for digital content (register B-3); any commercial support | CRD 6(1)(l), (m) |
| 14 | Licence terms | Public Preview licence or commercial EULA, shown before download (requirement R-5) | Contract formation |
| 15 | Third-party notices | `THIRD-PARTY-NOTICES` with the image (requirement R-3) | Licence conditions |

## 3. Notes

- Items 11–13 are not needed for a free Public Preview without personal data as
  payment (register B-2). Items 1–10 and 14–15 are.
- No personal address goes into public material; item 1 waits for D-2 and a
  business address.

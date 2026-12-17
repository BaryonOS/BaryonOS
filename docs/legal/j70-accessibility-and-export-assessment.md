# J-70 accessibility and export control assessment

> **DRAFT — not legal advice.** Prepared by Specialist J (AI-assisted). Rules
> marked `checked` were read in the Official Journal text (EU Publications
> Office). Everything else is `judgement` or *to verify*.

## Part A. European Accessibility Act (Directive (EU) 2019/882)

### A.1 Applicability (`checked`)

- **Scope:** Art. 2(1)(a) covers "consumer general purpose computer hardware
  systems and operating systems for those hardware systems" placed on the
  market after 28 June 2025. Baryon OS is such an operating system.
- **Free releases count:** "making available on the market" is any supply "in
  the course of a commercial activity, whether in return for payment or free of
  charge" (Art. 3). A free Public Preview from a business that intends to sell
  the product may therefore be "placed on the market" — the same open question
  as Q-4 for the CRA. Unlike the CRA, the Directive has no rule for unfinished
  software (*to verify* in the Dutch implementing law).
- **No size exemption for products:** the microenterprise exemption in
  Art. 4(5) covers services only. Microenterprises (fewer than 10 persons and
  turnover or balance sheet up to EUR 2 million) are exempt for **services**
  such as an online shop selling licences, not for the operating system itself.
- **Limits:** requirements apply only as far as they do not fundamentally
  alter the product or impose a disproportionate burden; that assessment must
  be documented and kept for five years (Art. 14, Annex VI).
- **Manufacturer duties:** technical documentation and conformity assessment
  under Annex IV, an EU declaration of conformity and CE marking, kept for five
  years (Art. 7). Harmonised standards give a presumption of conformity
  (Art. 15); which standard is cited for operating systems is *to verify*.

### A.2 Product requirements against the current design (`j-observed`)

Annex I Section I point 2 lists the user-interface requirements. The
[U04 accessibility broker design](../implementation/U04-ACCESSIBILITY-BROKER.md)
already covers several of them:

| Annex I, Section I, point 2 | Requirement (short) | Design coverage |
|---|---|---|
| (a), (b) | More than one sensory channel; alternatives to speech input | Screen reader with offline speech and braille (U04 §10) |
| (n) | Software and hardware interfaces for assistive technology | Semantic tree and event channel (U04 §§5–7); third-party AT later (§8.4) |
| (k) | Protect privacy when accessibility features are used | U04 §9 treats AT use as health-related data |
| (c), (f) | Flexible magnification, brightness and contrast | Magnifier rendering out of U04 scope: **gap** |
| (d), (e) | Alternatives to colour and to audible signals | Not yet specified: **gap** |
| (h), (m) | Sequential control instead of simultaneous keys; enough, flexible time | Not yet specified: **gap** (for example sticky keys, adjustable timeouts) |
| (j) | Avoid triggering photosensitive seizures | Not yet specified: **gap** |
| (l) | Alternative to biometric identification | Not yet specified: **gap** for sign-in |
| Section I point 1, Section II | Accessible instructions and product information, in more than one sensory channel and in formats usable for assistive output | Documentation work before release |

### A.2.1 Pointer (cursor) classification (`j-observed`, 17 December 2026)

An AI legal assessment, not qualified counsel, for the native pointer
(`docs/design/CURSOR-SYSTEM.md`):

- **EAA:** Annex I Section I point 2 (c), (f) and (j) applies to the operating
  system as a whole. The Directive prescribes no pointer size, contrast ratio or
  shape. Adjustable pointer size and contrast help close the (c)/(f) gap in A.2;
  pointer animation must respect (j).
- **EN 301 549 v3.2.1 clause 11:** guidance. It is the harmonised standard under
  Directive (EU) 2016/2102; whether it or a successor is cited under the EAA is
  *to verify* (A.1). Clause 11.1.4.11 is a design target for pointer contrast;
  clause 11.5.2 reaches the pointer only through the U04 broker (position and
  role changes).
- **WCAG 2.2:** guidance, applied by analogy (WCAG2ICT). SC 1.4.11 fits the
  pointer outline and contrast; SC 2.5.8 concerns hit targets and hotspots, not
  pointer size, and is not in EN 301 549 v3.2.1 (based on WCAG 2.1); SC 2.3.3
  is Level AAA.
- **Not checked:** the current Official Journal list of EAA harmonised
  standards, and the Dutch implementing act. Q-13 stays open.

### A.3 Proposed actions

1. Owner decision **S-6:** treat the EAA as applying from the first Public
   Preview, like the CRA.
2. Hand the gap rows to the UI/UX owner as acceptance criteria; no design is
   changed by this document.
3. Before a commercial release: Annex IV documentation, the Art. 14
   assessment where a requirement is not met, and the declaration of conformity.
4. Counsel question **Q-13:** does a free, time-limited Public Preview count as
   placing on the market under the Directive and the Dutch implementing law?

## Part B. Export control of cryptography (Regulation (EU) 2021/821)

### B.1 Rules (`checked` unless marked)

- Baryon OS contains cryptography (TLS, key management, post-quantum
  algorithms), so Category 5 Part 2 ("Information Security") of Annex I is
  relevant (*to verify*: exact entry, likely 5D002).
- **Within the EU:** an authorisation is needed only for items in Annex IV
  (Art. 11(1)). Whether any Baryon OS item is in Annex IV is *to verify*; mass
  software is not expected to be.
- **Leaving the EU:** the General Software Note releases software "in the public
  domain", but its retail entry (a) and installation entry (c) do **not**
  release Category 5 Part 2 software. The Cryptography Note releases
  software that is generally available by sale from stock, whose cryptography
  the user cannot easily change, and that installs without substantial
  supplier support.
- **Effect of the licensing transition** (`judgement`, *to verify*): while
  files were MPL-2.0, public-domain status was arguable. Proprietary terms
  restrict further dissemination, so that route becomes doubtful. A paid
  commercial release would rely on the Cryptography Note. A **free** Public
  Preview is not "sold", so neither release is certain for downloads from
  outside the EU.
- US export rules may also matter because the repository is hosted in the
  United States (*to verify*; not assessed).

### B.2 Proposed actions

1. Link to owner decision D-11 (EU only or worldwide). If previews are offered
   only within the EU, the main export question does not arise yet.
2. Counsel question **Q-14:** export classification of Baryon OS under
   Category 5 Part 2, the status of a free preview download from outside the EU,
   and any US rules for publicly hosted source and binaries.

## Part C. Register and decision additions

| ID | Item | J recommendation |
|---|---|---|
| S-6 | Treat the EAA as applying from the first Public Preview | Yes; accessibility gaps become acceptance criteria |
| Q-13 | EAA status of a free Public Preview | Counsel, with Q-4 |
| Q-14 | Export classification and free preview downloads outside the EU | Counsel, after D-11 |

# J-70 update and support policy — draft

> **DRAFT — not in force and not legal advice.** Prepared by Specialist J
> (AI-assisted) as part of J-70 step 4. Support periods, prices and upgrade
> terms are owner decisions; nothing here commits to them.

## 1. Legal requirements (`checked` against Reg. (EU) 2024/2847, Official Journal text)

| Source | Rule | Effect on Baryon OS (`judgement`) |
|---|---|---|
| CRA Art. 13(8) | The support period reflects expected use time and "shall be at least five years", unless the product is expected to be used for less | A general-purpose OS is used for years: plan for at least five years per commercial version |
| CRA Art. 13(9) | Each security update stays available for at least 10 years after issue, or the rest of the support period if longer | Keep signed update archives available; budget hosting for 10 years |
| CRA Art. 13(10) | Only the latest version needs ongoing vulnerability remediation, **if** users of earlier versions get the latest version free of charge and without extra hardware or software costs | **Paid major upgrades are a design choice with a cost:** if version 2 is sold separately, version 1 must keep receiving security fixes for its own support period |
| CRA Art. 13(11) | Public archives of old versions must warn about the risks of unsupported software | Release pages mark versions past their end date |
| CRA Annex I Part I (2)(c) | Security updates install automatically by default within an appropriate time, with a clear opt-out, update notifications and temporary postponement | A product requirement for the update service (Builder, B) |
| CRA Annex I Part II (7), (8) | Secure update distribution; security updates without delay, free of charge, with advisories | Security fixes cannot be put behind a paid tier |
| CRA Annex II (7), (8)(c), (8)(e) | User information states the kind of security support, the support end date, how to install updates and how to turn automatic updates off | Belongs in the product information and the EULA |
| Dir. (EU) 2019/770 Art. 8(2); BW 7:50ae(4) (register B-3) | Consumers get the updates, including security updates, needed to keep paid digital content conforming, for the contract period or the period they can reasonably expect | Applies to paid consumer licences, alongside the CRA |

The CRA's main obligations apply from 11 December 2027 (register C-1). A Public
Preview released earlier is unfinished software (register C-3; recital 37);
it should still receive fixes while its test period runs.

## 2. Policy decided by the owner (16 December 2026: D-8, D-13, S-4, S-5)

Five layers are kept apart, so that no promise is read as more than it is:

| Layer | Commitment | Legal floor |
|---|---|---|
| 1. Right of use | Permanent right to use Baryon OS on the licensed device | Licence terms; transfer limits under *UsedSoft* (Q-9, Q-16) |
| 2. Software maintenance | Security updates, bug fixes, feature updates and all compatible upgrades for the supported lifetime of the device, free of charge | CRA Art. 13(8)–(10); Dir. (EU) 2019/770 Art. 8(2) |
| 3. Hardware compatibility | Published list of supported hardware classes; ordinary component changes need no new licence | Contract; conformity rules |
| 4. Personal assistance | Not unlimited; optional paid professional support | Contract only |
| 5. Statutory duties | Vulnerability handling, update archive, user information | CRA Arts. 13–14, Annexes I–II |

### 2.1 How device-lifetime support meets the CRA (`judgement`)

1. **A date is still required.** Annex II (7) requires the user information
   to state "the end-date of the support period". An open-ended promise does
   not meet that rule. Proposal: publish a guaranteed minimum end date per
   hardware class, never less than five years (Art. 13(8)); extend it while
   secure operation remains feasible; never shorten a published date.
2. **Free upgrades reduce parallel maintenance.** Under Art. 13(10), only the
   newest generation needs ongoing remediation, provided users of earlier
   versions get it free of charge and without extra hardware or software
   costs. S-5 meets the first condition.
3. **Dropping hardware breaks that condition.** If a new generation no
   longer runs on a hardware class, those users cannot upgrade without new
   hardware. The last generation that runs on that class must then keep
   receiving security updates until the class's published end date.
   Engineering rule for Builder: removing a hardware class from a new
   generation is a support-calendar decision, not only a build decision.
4. **End-of-support criteria (S-4):** security capability of the hardware,
   availability of firmware updates and technical specifications, driver and
   firmware dependencies, the technical feasibility of secure operation,
   statutory floors and reasonable consumer expectations. Licence sales are
   not a criterion.
5. **After support ends:** the right of use, existing functionality, access
   to user data, export and recovery remain; archives carry the Art. 13(11)
   warning.
6. **Marketing:** "lifetime" is used only together with its definition, so
   that it is not misleading under consumer law (Q-15, *to verify*).

### 2.2 Other rules

1. **Public Preview:** security fixes during the stated test period only, as
   new preview builds; a stated end date (D-8), no time bomb or data lockout.
2. **Security updates:** free, automatic by default, with opt-out,
   notification and postponement; advisories for each fix; separate from
   feature updates where technically feasible (Annex I Part II (2)).
3. **Archive:** signed security updates stay downloadable for at least
   10 years (Art. 13(9)).

## 3. Decisions and open questions

| ID | Status |
|---|---|
| S-4 | **Decided 16 Dec 2026:** device-lifetime support with objective end-of-support criteria; no public promise before review and approval |
| S-5 | **Decided 16 Dec 2026:** no paid OS upgrades; one current generation with free upgrade paths |
| Q-15 | Counsel: enforceable, non-misleading wording of the lifetime promise |
| Q-16 | Counsel: per-device licence transfer and repair rules under *UsedSoft* |

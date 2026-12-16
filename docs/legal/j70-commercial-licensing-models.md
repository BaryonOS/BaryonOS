# J-70 commercial licensing models — comparison

> **DRAFT — internal comparison, not legal or tax advice.** Prepared by
> Specialist J (AI-assisted). It sets out options; it fixes no price, model,
> activation policy or commitment. The project owner decides (D-13 in
> [the owner decision list](j70-owner-decisions.md)).

**Recorded:** 2026-12-16. Legal references point to the
[legal requirements register](j70-legal-requirements-register.md); rows
marked *to verify* there or here were not re-read this round.

## 1. Fixed constraints for every model

1. **Security updates are owed regardless of the price model.** Consumer law
   requires updates for the contract period or the reasonably expected
   period (register B-3). The CRA requires the manufacturer to set a support
   period, in principle at least five years unless the product's expected use
   is shorter (Reg. (EU) 2024/2847 Art. 13(8); checked against the OJ text on
   16 December 2026). A one-off sale
   therefore still carries a multi-year security-update cost.
2. **Resale of perpetual licences cannot be fully prohibited in the EU.** The
   CJEU held that the distribution right in a downloaded copy sold with a
   perpetual licence for a fee is exhausted; the first acquirer must make
   its own copy unusable (C-128/11 *UsedSoft*; *to verify*). Time-limited
   subscriptions are not a sale in that sense.
3. **Withdrawal right.** A paid consumer download keeps a 14-day withdrawal
   right unless the three conditions of register B-4 are met in the checkout
   flow.
4. **Privacy and offline principles.** No model may require telemetry,
   continuous online checks or a mandatory vendor account to keep a licensed
   system working (owner principles in `docs/LOCAL-PRIVACY-CONTRACT.md`).
5. **VAT.** Downloads are electronically supplied services; cross-border B2C
   sales above EUR 10,000 per year are taxed in the customer's Member State
   (register E-1, E-2).

## 2. Comparison of base models

Scale: ++ strong, + adequate, − weak, −− poor (`judgement`).

| Model | Revenue predictability | Fit with update and CRA duties | Consumer-law simplicity | Privacy/offline fit | Admin burden | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| **Perpetual licence, one version line** (pay once; security updates for the support period) | − | − (updates unfunded after sale) | + | ++ | + | Familiar to consumers; resale exhaustion applies. |
| **Major-version licence with paid upgrades** (perpetual use of version N; security updates for N during its support period; feature upgrades to N+1 paid) | + | + (support period per major version is explicit) | + | ++ | + | Common for desktop OS and professional software; needs a published support calendar. |
| **Subscription** (time-limited right to use plus updates) | ++ | ++ (continuous-supply update duty matches revenue) | − (renewal, cancellation and price-change rules) | − to + (depends on renewal checks; can use signed offline licence files) | − | Expiry must not lock users out of their own data. |
| **Optional subscription on top of a perpetual base** (base OS perpetual; paid add-ons such as extended support, NAS sync services, priority support) | + | + | + | ++ | − | Keeps the core purchase simple; add-ons carry their own terms. |

## 3. Licence categories (orthogonal to the base model)

| Category | Typical terms to define | Points of attention |
| --- | --- | --- |
| Individual / personal | Devices per licence, household use | Consumer law applies in full. |
| Professional | Commercial use by one person | Mostly B2B; consumer rules may not apply. |
| Business and enterprise | Per device or per user; volume tiers; deployment tools; support SLA | B2B contract; negotiated liability and audit clauses. |
| OEM | Pre-installation on new hardware; licence tied to the device | Supply contract with the OEM; CRA duties of manufacturer versus integrator need allocation. |
| Education | Discounted or site licences for schools and students | Eligibility verification without excessive personal data. |
| Government and public sector | Framework agreements; tender conditions; source escrow requests | Public procurement rules of the contracting authority; escrow is a separate owner decision. |
| Volume licensing | Tiered pricing, central licence management | Offline licence files suit air-gapped deployments. |
| Commercial support agreements | Response times, update channels, extended security support | Separate service contract; CRA support period stays a statutory minimum. |

## 4. Activation and licence verification options

| Option | Privacy | Offline | Portability | Abuse resistance | Assessment |
| --- | --- | --- | --- | --- | --- |
| Honour system (licence key shown, not checked) | ++ | ++ | ++ | −− | Simplest; weak protection. |
| **Signed licence file verified offline** (vendor-signed record; OS checks the signature locally; no network contact) | ++ | ++ | + | + | **Recommended direction** (`judgement`): fits the privacy contract and the existing signed-update infrastructure. |
| Online activation once, then offline | + | − | − | + | Requires a vendor service at install; needs a fallback when the service ends. |
| Periodic online checks | −− | −− | − | ++ | Conflicts with the offline principle; not recommended. |
| Hardware-bound activation | − | + | −− | + | Hinders reinstallation and portability; avoid for consumers. |

Any activation mechanism is a product change: it needs an owner decision,
a B security review, a privacy assessment and Builder implementation. J
implements none.

## 5. Refunds and consumer protection

- Withdrawal: either honour 14 days, or obtain express consent and
  acknowledgement before the download starts and send a confirmation
  (register B-4).
- Conformity: digital content must conform to the contract and to objective
  requirements, including updates (Dir. (EU) 2019/770 Arts. 7–8; BW
  7:50aa–7:50ap). Remedies include bringing into conformity, price reduction
  and termination.
- A voluntary refund policy (for example 30 days) can simplify withdrawal
  handling; it is a commercial decision.

## 6. J recommendation for the owner's decision (`judgement`)

> **Superseded on 16 December 2026 by owner decision D-13:** a one-time
> licence per device with all compatible upgrades included (S-5) and
> device-lifetime support (S-4), refined the same day by owner decisions O-1 to
> O-4: the licence is bound to the motherboard and required to install the
> production edition (ADR-DEVICE-LICENCE-20261216). Item 1 below is kept as
> history; items 2–4 still apply.

1. Base model: **major-version licence with paid upgrades**, with a
   published support calendar per major version. It ties the statutory
   security-update duty to a defined product line and keeps the purchase
   simple and offline.
2. Optional paid services (extended support, business support) as separate
   agreements.
3. Licence verification: **signed licence file verified offline**, subject
   to B review.
4. Start with individual and business licences; add OEM, education and
   public-sector terms when there is demand.

No price, discount, trial length or activation policy is proposed here.

# ADR-HAVEN-STORE-20261222 — Haven becomes a complete app store and distribution environment

**Status:** Accepted. The project owner approved payments, store accounts, family roles and reviews on 22 December 2026. The order of work and the reuse of components are Builder decisions.

**Decision:** Haven grows into the app store and distribution environment of Baryon OS, for its own suite and for external developers. It extends the existing package, source, installation, permission and update design. It adds no second package format, store, permission system or update path.

## Scope

1. Free and paid apps, from the managed source and from sources that the user adds.
2. External developers: identity, signing keys, submission, updates, withdrawal and payouts.
3. Purchases: receipt or invoice, restore, refund, and a spending limit.
4. Family: roles, sharing of apps that allow it, and approval of a purchase by an adult.
5. Reviews that only a verified user of the app can write.

## Fixed conditions

- **No account for free apps.** Browsing, installing, updating and removing a free app works without a store account.
- **Local first.** Installed apps, their permissions and the proof of a purchase work without a connection. An app does not stop because the store is unreachable.
- **No commercial tracking, advertising or dark patterns.** The order of a list has a visible reason. A paid position does not exist. Refusing or cancelling takes no more steps than accepting.
- **Prices without advertising.** An ordinary price reduction is visible at the app. Price filters, a wish list and a price watch that the user turns on are allowed. There is no section for offers, no sponsored result, no commercial profile and no commercial message that the user did not ask for.
- **Installation grants nothing.** Source, signature, purchase and review never give an app access to files, devices or the network. Each permission stays a separate choice.
- **European principles.** Providers and data locations in the European Union have preference. Haven shares only the data that a purchase needs, with the parties that need it.
- **Payments stay off.** No build takes, reserves or pays out real money until a legal, a financial and a privacy review have passed and the project owner has activated payments. Before that, only test money in an isolated environment is allowed. The interface says that it is a test.
- **Native evidence.** A browser prototype shows the design. It is not acceptance evidence for any row below.

## Reuse

| Need | Existing part | Missing |
|---|---|---|
| Package and signature | `crates/app-package-core`, `NOSAPP01` with Ed25519 and ML-DSA-65 ([APP-PACKAGES](../implementation/APP-PACKAGES.md)) | Price, age and developer facts, in the signed catalogue and not in the package |
| Sources and developer keys | `SourceRegistry` with rotation and revocation | Durable registration, consent interface, more than eight sources |
| Installing and updating | `sdk/app-management` (catalogue, transaction, journal) and the [installer proposal](../implementation/A02-NATIVE-INSTALLER.md) | The native service and starting an installed app |
| Large files | [Artifact store contract](../implementation/ARTIFACT-STORE-CONTRACT.md) | The native store |
| Permissions | Kernel capabilities and the task grants of the SDK | Review and revocation per app in Settings |
| Users and family | [Profiles and users](../implementation/PROFILES-AND-USERS.md) | Roles, approval and limits |
| Connection | The network service and its permission per process and destination | A TLS service and a signed catalogue with a version floor |
| System updates | The signed update store (B03) | Nothing. System updates stay separate from Haven |

A purchase proof is a signed record that the device checks offline. Its format, the store server and the payment provider each need their own decision record before implementation.

## Order

1. **H1 — free apps without an account:** one managed source; install, start, update and remove. This is the open work of A02, FR-A11 and FR-A12.
2. **H2 — sources and developers:** more sources, developer identity, submission, withdrawal.
3. **H3 — reviews and family:** verified reviews, roles, sharing and approval, without money.
4. **H4 — purchases:** test money first. Real payments only after the reviews above.

Haven does not come before the bootable and installable system. H1 starts after native sign-in and the installer, because an installed app needs a signed-in user and durable storage. H2 to H4 are a release profile after the first professional release. They extend item 1 of [ADR-RELEASE-SCOPE-20261203](ADR-RELEASE-SCOPE-20261203.md) and do not change its 100-point scope.

## Acceptance

Each row needs the native release image, success and failure cases, and evidence for keyboard and screen reader use.

| Row | Required outcome | Failure cases |
|---|---|---|
| HV-01 | A person without an account finds, installs, starts, updates and removes a free app. | Invalid package, full disk, power cut, no connection, withdrawn source |
| HV-02 | A developer submits, updates and withdraws an app with their own key. | Stolen or rotated key, older version, altered catalogue |
| HV-03 | A new app has no access until the user gives it, also after an update or a purchase. | An update that asks for more, a revoked permission |
| HV-04 | A bought app is restored on a second device and works offline. | Refunded purchase, unreachable store, copied proof |
| HV-05 | A child asks, an adult approves or refuses, and the limit holds. | Limit reached, approval used twice, changed role, no connection |
| HV-06 | A purchase gives a receipt or invoice, and a refund ends the right to use the app. The documents of the user stay. | Interrupted payment, double payment, refused refund |
| HV-07 | Only a verified user can review, and can change or remove the review. | Copied proof, repeated review, identity shown without consent |
| HV-08 | A developer sees sales and payouts without data that identifies buyers. | Refund after a payout, closed developer account |
| HV-09 | Network evidence shows no tracking, and no connection outside the action of the user and the signed catalogue. | Third-party content in a description or image |
| HV-10 | A price watch that the user turned on reports a lower price. Without it, no message about prices appears. | Watch turned off, no connection, app withdrawn |

HV-04, HV-06 and HV-08 use test money until payments are active.

**Rollback:** This record can be withdrawn without a change to the system: no code depends on it. If the reviews fail, Haven continues with H1 to H3 and without paid apps.

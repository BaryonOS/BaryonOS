# S09 catalog v2: activation of the upgrade commit (W2)

Status: design note, 9 December 2026. It works out the activation point of
slice W2 in the S09 catalog v2 wiring plan (proposed on #950) and the
precondition of [S09-CATALOG-V2.md](S09-CATALOG-V2.md) 3.3. No code, ADR,
criterion or score changes with this text.

"Activation" here means turning on the v1-to-v2 catalog upgrade. It is
separate from the per-user activation consent of S09 itself
([S09-ACTIVATION-CONSENT.md](S09-ACTIVATION-CONSENT.md), owner decision
S09-R8), which still applies and remains owner-only for production.

## 1. The trade-off

Under 3.3, a v2 service commits a content-neutral upgrade before its first
content commit on a v1 catalog. SEAL is the most common content commit, so
with W2 active **every** destination that receives a backup becomes v2 at its
next SEAL.

| Window | v1-only build with the I1 guard | v1-only build without the guard |
|---|---|---|
| U2 to U3 (one v2 copy, one v1 copy) | `Corrupt`, writes nothing | may mount the v1 copy and overwrite the v2 slot (breaks I2) |
| After U3 (two v2 copies) | `Corrupt`, writes nothing: availability lost, data kept (V2) | no valid v1 copy left; does not mount |

The guarded case is the accepted cost of owner answer V2. The unguarded case
is a data hazard; it is the reason 3.3 makes rollback compatibility an
activation precondition.

## 2. Definitions

- **Supported rollback build:** any signed release that the update path can
  start on the device after the activating release: the other A/B slot, and
  any release at or above the anti-rollback floor (ADR-049 point 2; the
  health-confirmed floor of
  [B03-REL05-FLOOR-POLICY-PROPOSAL.md](B03-REL05-FLOOR-POLICY-PROPOSAL.md)
  is still a proposal).
- **Guard build:** the first release whose destination service contains the
  I1 future-version guard (v1 mount: destination magic with a version above
  1 is `Corrupt`, no write).
- **Activation:** the first release in which the upgrade commit runs outside
  the test profile.

## 3. Proposal

1. **Land W2 inactive.** W2 carries the upgrade commit, SEAL v2 and the owner
   rule B-2, with host tests N-V7, N-V14 and the SEAL rows of N-V20. Outside
   the test profile the upgrade is disabled at build time, so SEAL on a v1
   catalog keeps writing v1 as on `main`, and a v2-mounted catalog still
   refuses content commits (W1). The gate is read in one place, before the
   transition check; no runtime switch exists that an app, portal or wire
   field can reach.
2. **Activate in a later release than the guard build.** Activation is
   allowed only when A1 to A5 all hold.

| ID | Activation precondition | Evidence | Owner |
|---|---|---|---|
| A1 | Device state, checked at runtime before the first upgrade commit on that device: the upgrade runs only when the device's effective anti-rollback floor is at or above the guard build. Invariant 3 then refuses every lower slot or release, so the check also covers the fallback slot; under the REL-05 proposal the upgrade waits until the floor has been raised after health confirmation of a release at or above the guard build. The floor reaches the service only through the trusted boot path (loader handoff, kernel, service), never from a writable store record, wire field or app. An unknown or unreadable floor disables the upgrade, and SEAL keeps writing v1 (fail closed) | host test of the gate (floor below the guard build, unknown floor, floor at the guard build); native case once the floor handoff exists; the guard build's version number, recorded once | B (update policy), S (guard) |
| A2 | The upgrade is crash-safe at U2 and U3 on the native target | native N-V3 and N-V7 (W6, after the CI owner's pins) | S, CI |
| A3 | A v1 service that meets a v2 catalog tells the user that a newer OS version is required; it offers no repair, format or retry | U copy review; host test that a future-version `Corrupt` is not presented as damage | U |
| A4 | SEAL records a real owner ID outside the test profile: the 32-byte BIND carries the ID from the trusted session service ([S09-OWNER-BINDING.md](S09-OWNER-BINDING.md) 3); a 16-byte BIND yields owner zero and is accepted only in the test profile | host N-V14 owner rows; U and A03 session-service path | S (service), U (dialog), A (session) |
| A5 | Recovery after device loss restores the same owner ID and never a tombstoned one (P03, owner decision D(1), #667) | P03 recovery contract that references S09-OWNER-BINDING.md and the consent store | P (lead), B |

A1 alone protects data; A2 to A5 protect correctness and meaning. If A1 cannot
be shown, activation waits. A user warning never replaces it.

## 4. Owner source for SEAL (input to the P and B alignment on #958)

W2 needs no new P or B decision for its service code. The service takes the
owner only from the lane binding, and the binding takes it only from BIND on
the control lane. Where a product owner ID comes from after recovery is A5: a
precondition of activation, not of landing W2. The constraints S posted on
#958 stand: the same owner ID is restored on recovery, tombstoned IDs stay
tombstoned, and revoked consent stays revoked.

## 5. Alternatives considered

- **Upgrade at mount.** Rejected: a mount writes nothing (2.6), and it would
  convert destinations that never receive a backup.
- **Upgrade only for v2-only operations (DELETE, META, RECORD-VERIFY); SEAL
  stays v1.** Keeps more destinations usable by v1 builds, but new entries
  would lack backup time (O5) and owner (O12), and the same catalog needs the
  upgrade later anyway. It postpones A1 without removing it.
- **Activate in the guard build itself.** Rejected: its fallback slot runs the
  previous release, which may lack the guard, so A1 fails by construction.

## 6. Evidence limits

This note is a plan. A1 depends on the B03 floor mechanism, whose
health-confirmed form is still an owner proposal, and on a floor handoff
from the loader to the service that does not exist yet. No native, physical or
migration evidence exists for the upgrade commit. Physical tests remain
deferred (owner decision of 9 December 2026).

Open items from the B review of this note (B-965-2, B-965-3):

- **Recovery images.** REL-05 allows authorised recovery above the floor, and
  P03 and U13 recovery paths may mount destinations. Any recovery or installer
  image that can mount a destination catalog for writing must contain the I1
  guard, or must mount destinations read-only. Owners: B (release policy),
  P (recovery), S (guard).
- **Other devices of the same owner.** A1 bounds the builds of the device that
  performs the upgrade. A destination that a second device can mount for
  writing (a moved external disk, a shared NAS destination) may meet a build
  without the guard. Before activation, either the destination binding must be
  shown to prevent a write mount from another device, or A1 must cover every
  build that can mount the destination for writing. Owner: S, with N for NAS
  destinations.

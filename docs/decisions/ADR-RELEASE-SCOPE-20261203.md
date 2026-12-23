# ADR-RELEASE-SCOPE-20261203 — Scope of the first professional release

**Status:** accepted (category A, decided by the project owner). This ADR
records the project owner's directives of 3 December 2026 (about 16:46Z,
16:52Z, 16:58Z, 17:02Z, 17:20Z and 17:22Z, relayed by the PR guard session at
17:24Z) and the owner's scope decision in item 5. G records them under
ADR-GOVERNANCE-AUTONOMY-20261127, item 6. The points and criterion text follow
in the rubric-v3 proposal; this ADR changes no score.

**Problem:** the 100-point scale omits mandatory functions that the owner's
directives now require, and several functions have no recorded scope. Without
one record, tracks cannot tell what must work before 100%, and the support
boundaries are invisible.

**Decision:**

1. **Meaning of the first professional release.** The release ships the own
   native Orbitaal shell and the own bundled suite through BaryonOS-managed,
   signed distribution. General third-party installation is a later, separate
   release profile. The requirement to install from multiple sources stays
   visible as an open criterion while it applies; it is not removed. FR-A11,
   FR-A12 and A02 are aligned in the rubric-v3 proposal.
2. **Mandatory before 100%** (in addition to the existing FR, UC and suite
   criteria): multilingual input; reliable time, including time zone and
   daylight saving time; notifications and background jobs under the
   notification and quota contract; multiple displays; removable media; print
   and scan; camera and microphone; video calling; network controls, including
   IPv6 and captive-portal detection; everyday desktop actions; native mail,
   calendar and contacts with offline-queue recovery; migration of a
   representative work folder, contacts and calendar from a supported disk or
   export; restore from an independent copy without the original NAS; recovery
   of unsaved work after a crash; a task manager in the native shell; the own
   creative route and video+audio timeline; a native browser with a maintained
   engine; exact reference hardware that includes a laptop, with touchpad and
   Wi-Fi on that configuration; the accessibility requirements of U04,
   including braille.
3. **Decisions left to the named specialist** (category B): the concrete
   targets, formats, devices, script sets and routes behind item 2 are decided
   by the owning track within its mandate, as listed in the scope table of the
   pull request that adds this ADR.
4. **Support boundaries (outside the current 100%, shown visibly):** managed
   deployment; the developer profile, including the COMP03 compatibility
   environment; conditional hardware and media unless a task or hardware
   profile requires them; other architectures, CHERI, full formal verification
   and physical QPU control. Same-disk dual boot only for a proven combination.
   The native quantum simulator keeps its final regression proof.
5. **Owner decision on the remaining scope items** (project owner, 3 December
   2026, given directly to the PR guard and relayed by the PR guard session at
   about 17:34Z; all seven G recommendations accepted for the current 100%
   roadmap):
   - SMB network shares: outside the current 100%, with no existing acceptance
     criterion lowered. SMB3 client support has high priority for later
     consumer releases (common NAS systems, Windows network drives, home
     networks).
   - 802.1X: outside the current scope; a future requirement for education
     and business users, including European education networks such as
     eduroam.
   - Phone hotspot via Wi-Fi: in scope on the laptop reference configuration;
     no architecture choice that needlessly ties support to one phone model or
     manufacturer.
   - Window sharing in UC03: in scope for one window, with a trusted picker,
     explicit consent, a visible indicator and immediate stop; access is
     scoped and revocable with no silent expansion. Remote control stays
     outside the current scope. The design stays extensible to multiple
     windows and full-screen sharing.
   - UC06: a small bundled game with local multiplayer and controller support,
     as functional validation of the graphics, input, audio, scheduling and
     performance architecture. A passing UC06 test is not evidence of general
     gaming compatibility. External games, modern GPUs, hardware acceleration,
     high refresh rates, 4K/8K, gaming APIs, DRM and anti-cheat stay part of
     the long-term ambition where technically and legally feasible.
   - Bluetooth: the agreed FR-H03 device scope; H names the concrete reference
     devices and chipsets. Later expansion prioritises keyboards, mice,
     controllers, headphones and headsets.
   - VPN and proxy: outside the current 100%; VPN stays important future
     functionality for privacy, security and the European positioning, with
     common proven protocols such as WireGuard to be investigated later.
6. **Four distinct claims.** BaryonOS is a globally usable consumer operating
   system with Europe as the primary strategic audience. The project keeps
   apart: (a) completion of the current weighted roadmap, (b) technical
   release readiness, (c) broad consumer suitability and (d) future product
   functionality and compatibility. 100% on the current roadmap does not mean
   that BaryonOS fully replaces existing consumer operating systems. "Outside
   the current scope" means deferred, not rejected; deferred functionality is
   listed in `docs/ROADMAP.md` without widening the current scope. No existing
   acceptance criterion is removed or relaxed to reach 100% sooner, and no
   claim about supported functionality may mislead.

**Consequences:** tracks plan the item-2 functions as mandatory. Rubric v3
assigns each one owner, a concrete proof and points within exactly 100. No
score changes until that proposal has unanimous consent and its own decision.

**Rollback:** a later owner decision may move an item between items 2 and 4;
it amends this ADR in place with its date and relay.

**Amendment of 10 December 2026 (item 3):** binding project-owner decision of
10 December 2026 (about 10:1xZ, `date -u`), item 6, relayed by the PR guard in
[issue 503, comment 7582382848](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7582382848).
The per-track rubric-v3 rows are the canonical replacement for the missing
scope table named in item 3. Specialists decide the concrete targets, formats,
devices and implementation routes within their mandate. This is not an
automatic approval of new weights, scores or changed acceptance criteria. All
mandatory functionality from this ADR is kept.

**Amendment of 23 December 2026 (item 4):** project-owner decision of
23 December 2026, given in the project chat: touch and the on-screen keyboard
must be available in the operating system on laptops and desktops with a
touchscreen. On a supported device with a touchscreen, touch input therefore
is no longer conditional hardware, and
[product case 344](../implementation/PRODUCT-TASKS.md#touch-pointer-and-file-selection)
is Base there. It is not applicable to a device without a touchscreen. The
complete release requires it on those devices. Separately from the owner
decision, the project's order of work makes it no condition for the first
installable image, which keeps priority on installation, sign-in and start. This
adds no reference device, weight or score and records no implementation or test.

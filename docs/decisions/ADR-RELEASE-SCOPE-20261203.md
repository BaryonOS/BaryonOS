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

<a id="amendment-20261223-functions"></a>
**Amendment of 23 December 2026 (item 5, order of delivery):** two
project-owner decisions of 23 December 2026, given in the project chat.
The later one prevails where they differ.

- **First decision.** The four functions that item 5 deferred belong in the
  first complete version: network shares, VPN, remote control of a person's
  own PC, and third-party games. The PC serves private life and leisure as
  well as work.
- **Second decision.** The NAS functions are left out for now. The target is a
  bootable operating system with all functions for the PC and one for mobile
  devices.

The combined scope is:

| Function | First complete PC version | Cases |
|---|---|---|
| VPN | In scope | [404](../implementation/PRODUCT-TASKS.md#network-games-and-remote-control) |
| Third-party games | In scope, for named titles and hardware; order and steps replaced by the [amendment of 1 January 2027](#amendment-20270101-games) | 406, 407 (405 is Later) |
| Remote control of an own PC | In scope, last in order | 408 |
| Network shares | Later version; follows the second decision | 403 |
| Personal and shared NAS (FR-P01 to FR-P04) | Later version | Existing rows |

The decisions name the functions and the two target systems. The following is
the coordinator's reading, not a decision by the project owner, who can correct
it here:

- "the NAS functions" means pairing with a NAS and opening network shares;
- the order of the functions, the three steps for games and the limit to named
  titles and hardware;
- the PC version comes before the mobile version.

*Order (also a reading, not an owner decision).* Installation, sign-in and start stay first. The first installable
image waits for none of these functions. The mobile version follows the first
installable PC version and gets its own scope record. This amendment sets no
mobile requirements; the phone and tablet cases stay in Later until then.

*Unchanged in item 5.* 802.1X, the phone hotspot, window sharing in UC03
(except full-screen capture for case 408), Bluetooth and a separate proxy function keep their earlier decision. The small
bundled game of UC06 stays the first functional check. It is no evidence for
third-party games, and the reverse also holds.

*Unchanged in items 1 and 4.* General third-party installation stays a later
release profile. The closed environment of case 407 is a signed system
component; a title inside it receives no package rights outside it. The
developer profile stays outside the current 100%. Only the part of COMP03 that
case 407 needs is in scope.

*Limits.* No game, store, copy protection or anti-cheat system is promised in
general. The project does not circumvent copy protection or anti-cheat, does
not distribute a store client without the consent of its maker and does not
imitate a private store protocol. A title counts only under a COMP01 record.

*Score and existing criteria.* No criterion, FR row, weight or accepted result
changes, so the score is the same before and after this record.

- The current 100-point register holds no points for cases 404 to 408. A score
  of 100 on it therefore does not mean that the first complete PC version is
  finished. The [release condition](../FULL-TEST-RELEASE.md#owner-decision-20261223-functions)
  covers that difference. When a later rubric version gives these functions
  points within 100, the reported percentage can fall although no work was lost.
- Criteria P01 to P04 (5 points) and rows FR-P01 to FR-P06 stay open and keep
  their text and evidence levels. Moving NAS work later in the order does not
  waive them. The first complete PC version and 100 on the current register are
  therefore different moments. Whether these points and rows leave the first
  version needs a versioned decision on the rubric and the acceptance
  matrix. FR-P05 and FR-P06 also cover key recovery and optional external
  storage, which are not NAS functions as such.

*Rollback.* A later owner decision amends this record in place. Cases 403 to
408 then return to Later. No code or stored data depends on this text.

<a id="amendment-20270101-games"></a>
**Amendment of 1 January 2027 (games run on Baryon OS itself):** the project
owner decided in the project chat on 1 January 2027: "Nee, ik wil dat gamen wel
echt native veilig wordt ondersteund" ("No, I want gaming to be supported truly
natively and safely"). That games belong in the first complete PC version stays
as decided on 23 December 2026. On the same day the project owner also decided,
in answer to a direct question, that playing from another PC (case 405) may come
after the first complete PC version. The rest of this amendment is the reading
of the Builder, not a decision by the project owner, who can correct it here.

- **Order.** First a base for native games, then one graphics driver, then a
  closed environment for named titles made for another system. Playing from
  another PC is a later addition.
- **Case 405** moves from Base to Later, by that decision. A picture of a game that runs on
  another computer is not a native game.
- **Case 406** keeps its outcome. It also needs interrupt remapping, and a fault
  of one device that does not stop another device.
- **Case 407** keeps its outcome. It needs threads, scalable memory and package
  loading, shared with the browser, and an enforced process boundary with its
  own isolation review. Running the title in a virtual machine is no longer a
  route. Case 406 is needed only for a title that uses a graphics device.
- **Permissions.** This amendment grants no new kernel right. Each one that
  games need gets its own design, an independent reading and a decision by the
  project owner.

Nothing here is built, and the first installable image waits for none of it.
The limits of the amendment of 23 December 2026 stay: named titles only, no
promise for games in general. No criterion, FR row, weight or score changes.

*Rollback.* A later owner decision amends this record in place. Case 405 then
returns to Base. No code or stored data depends on this text.

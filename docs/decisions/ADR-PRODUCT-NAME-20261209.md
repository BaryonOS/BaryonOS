# ADR-PRODUCT-NAME-20261209 — Visible product name "Baryon OS" and the 9 December scope correction

**Status:** accepted (category A, decided by the project owner). This ADR
records the project owner's binding correction of 9 December 2026 (about
13:35Z, `date -u`), relayed by the PR guard in
[issue 503, comment 7552679020](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7552679020).
G records it under ADR-GOVERNANCE-AUTONOMY-20261127, item 6. It changes no
score, criterion, weight or acceptance requirement.

**Problem:** user-visible text and active documentation used three names for
the product: "Nieuw OS", "NieuwOS" and "BaryonOS". The Friday delivery plan of
11 December 2026 also risked treating open physical or human review as an
explanation for missing functions, and treating "not available" screens as
accepted exclusions.

**Decision:**

1. **Product name.** The visible product name is exactly **"Baryon OS"**,
   with a space. "Nieuw OS", "NieuwOS" and "BaryonOS" (without a space) are
   not permitted as a screen label, window or dialog title, installer or boot
   text, user manual text or product name in active public documentation.
2. **What stays** (superseded for the former product name by the amendment of
   22 December 2026 below). Technical identifiers are not screen labels: package and
   crate names (for example `nieuw-os-graphics`), paths, environment
   variables, the repository slug `BaryonOS/BaryonOS`, session names, branch
   names and code symbols keep their current spelling. A technical rename is a
   separate, controlled change with its own owner, tests and rollback.
   Historical evidence under `docs/verification/**` and `docs/history/**`,
   earlier ADR text and verbatim quotations of the project owner stay
   unchanged; where a quotation keeps the old name, one editorial line above
   it notes that the current product name is "Baryon OS".
3. **Full functional VM scope.** Friday 11 December 2026 remains the delivery
   target for the full agreed functional VM test scope. The deferral of
   physical tests and human or external review is not permission to defer user
   functions, native couplings or parts of the chosen UI/UX. No owner reduces
   the scope unilaterally; if the full scope is infeasible, the owner reports
   the remaining work, its cause and a recovery plan.
4. **Four separate registrations.** Every acceptance row records separately:
   missing implementation, missing integration, missing executed evidence, and
   deferred physical (H) or human (A) review. Open H/A evidence never explains
   a missing app or service. A design, a test fixture or a "not available"
   message does not replace an agreed user function; the AI product coupling
   (FR-L01–FR-L03) is open implementation and integration, not an exclusion.
5. **Orbitaal covers the whole system.** Shell, Orbit, launcher and system
   screens; window chrome and controls; own apps and their full workspaces;
   dialogs, forms, menus, notifications and component states; icons,
   typography, colours, materials, layout, animation, transitions and the
   intended accessibility settings. App owners are tracked on this as well as
   the shell owner.
6. **Row mapping by the owner.** Each owner maps its own matrix rows to the
   existing code, branch or PR, the work that is actually missing, the next
   verifiable result and the current blocker. Existing branches,
   implementations and builds are resumed, not recreated. Not every row needs
   its own PR.

**Consequences:** `docs/FULL-TEST-RELEASE.md` records items 3–6 in its
registration text, and every role contract in `.agents/roles/` carries one
binding line for items 1, 3 and 6. The documentation name sweep follows in
separate pull requests per owner; this ADR does not itself rename text.

**Rollback:** only by a new decision of the project owner. Reverting this file
does not restore an older product name.

**Amendment of 22 December 2026 (project owner): the former name also leaves
the code.** The owner wrote in the project chat, in Dutch:

> In de code moet nieuw-os echt weg

(English: "In the code, nieuw-os really has to go.") Two minutes earlier the
owner wrote "Alle referenties naar nieuw os en xnieuw os moet weg. Het is Baryon OS"
("All references to nieuw os and xnieuw os must go. It is Baryon OS"). The
owner decided the goal. The points below are how the project carries it out;
the Builder workstream decided point 3 on the same day.

1. **Spelling.** `nieuw-os` becomes `baryon-os`, `nieuw_os` becomes
   `baryon_os`, and the written name becomes "Baryon OS". This covers crates,
   packages, paths, symbols, environment variables (`NOS_*`), comments, tests,
   tools, workflows and active documentation.
2. **What stays.** Evidence under `docs/verification/**`, `docs/history/**` and
   other stored verification records, because their hashes bind them to their
   moment. Vendored sources and licence texts. The git history. Verbatim
   quotations, earlier ADR text and references to the former repository name.
3. **Fixed values.** Labels in key derivation and authenticated data, UEFI
   variable names, `fw_cfg` names and the eight-byte marks that start with
   `NOS` change once, without reading the old values. No product version has
   been released, and every runner creates its test disks and variable stores
   for each run. Labels keep `v1`, the vendor GUIDs stay the same, and the marks
   keep their length, so no layout changes. Known-answer tests are recalculated
   from the new labels. No test is removed or weakened for this.
4. **Order.** Text on native screens first, then the fixed values, then one
   mechanical rename with a repeatable script. The Builder workstream chooses
   the moment of the last two, so that open branches can be converted with the
   same script. Until then existing identifiers stay as they are.
5. **Guard.** `tools/check_orbital_integrity.py` refuses new written mentions.
   It covers the other spellings after the mechanical rename.

**Rollback of this amendment:** a new decision of the project owner. Each step
is a separate change that can be reverted until a version with it is released.
After a release, the fixed values need a migration.

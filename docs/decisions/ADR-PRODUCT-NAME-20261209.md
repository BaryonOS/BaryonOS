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
2. **What stays.** Technical identifiers are not screen labels: package and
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
   the remaining work, its cause and a recovery plan, and never calls an
   incomplete version the agreed delivery.
4. **Four separate registrations.** Every acceptance row records separately:
   missing implementation, missing integration, missing executed evidence, and
   deferred physical (H) or human (A) review. Open H/A evidence never explains
   a missing app or service. A design, a test fixture or a "not available"
   message does not replace an agreed user function; the AI product coupling
   (FR-L01–FR-L03) is open implementation and integration, not an exclusion.
   The VM delivery actually runs the applicable native, storage, interaction,
   network and performance proofs, and includes the verifiable delivery
   package and a reproducible start procedure.
5. **Orbitaal covers the whole system.** Shell, Orbit, launcher and system
   screens; window chrome and controls; own apps and their full workspaces;
   dialogs, forms, menus, notifications and component states; icons,
   typography, colours, materials, layout, animation, transitions and the
   intended accessibility settings. A wallpaper, Inter and Frost around
   otherwise unchanged old apps do not qualify. Owners use the existing design
   system, user routes and app references, reuse functional code and integrate
   the full intended visible and interactive execution. App owners are tracked
   on this as well as the shell owner.
6. **Row mapping by the owner.** Candidate 2 (R, #995) and U's #992 are
   folded into the existing registration. A passing build is not a working
   user route; #992 is a shared base and changes no pixels yet. Each owner maps its own matrix rows to the
   existing code, branch or PR, the work that is actually missing, the next
   verifiable result and the current blocker. Existing branches,
   implementations and builds are resumed, not recreated. Not every row needs
   its own PR.
7. **Escalation, accountability and evidence.** Necessary parts without a
   concrete execution route are reported immediately, not on Thursday evening.
   Every reassignment states who delivers the code and integration and who
   stays accountable for the result; duplicate work and new handoff delay are
   avoided. R updates the candidate continuously; U reviews the actual native
   execution; evidence claims use the same source version and candidate.
8. **Recording.** These corrections are recorded in the existing handoffs.
   No new planning or approval layer is introduced.

**Consequences:** `docs/FULL-TEST-RELEASE.md` records items 3–8 in its
registration text, and every role contract in `.agents/roles/` carries one
binding line for items 1, 3 and 6. The documentation name sweep follows in
separate pull requests per owner; this ADR does not itself rename text.

**Rollback:** only by a new decision of the project owner. Reverting this file
does not restore an older product name.

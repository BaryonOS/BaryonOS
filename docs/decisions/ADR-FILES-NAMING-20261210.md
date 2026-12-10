# ADR-FILES-NAMING-20261210 — "Bestanden / Files" instead of "Materiaal"; no new user-visible "Materiaal"

**Status:** accepted (category A, decided by the project owner). This ADR
records in canon the project owner's choice of 3 December 2026 (about
17:25Z, `date -u`), relayed by the PR guard and documented in
[`docs/design/FILES-AND-PROJECTS-NAMING.md`](../design/FILES-AND-PROJECTS-NAMING.md),
and the owner's enforcement instruction of 10 December 2026 (about 09:4xZ),
relayed by the PR guard in
[issue 503, comment 7581719186](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7581719186)
after the old name was found again in recent pull requests. G records both under ADR-GOVERNANCE-AUTONOMY-20261127, item 6. It
changes no score, criterion, weight or acceptance requirement.

**Problem:** the working name "Materiaal" was introduced by an AI and never
chosen by the owner. After the 3 December choice it still appears as a visible
label on `main` (for example the "Materiaal" label in
`ui/native/src/render.rs`) and in lines added by recent pull requests.

**Decision:**

1. **Visible name.** The place for the user's files is called
   **"Bestanden" / "Files"**, with no brand name. **"Projecten" / "Projects"**
   exist inside it and are optional. Each language uses its natural local
   translation; the familiar file and folder structure stays the basis.
   Moving from collections to projects loses no grouping capability.
2. **No new user-visible "Materiaal".** No change may add "Materiaal" to
   user-visible text: UI strings, titles, accessibility labels, search,
   onboarding, help and current documentation.
3. **What may keep the old name.** Internal identifiers and stored contracts
   are not user-visible text: for example `sdk/examples/materiaal`,
   `nieuw_os_materiaal`, `Page::Material`, stored formats, APIs, version
   history and permission records. Historical documents and evidence under
   `docs/verification/**` and `docs/history/**` keep their wording. A technical
   rename of these is a separate, controlled change with its own owner, tests
   and rollback.
4. **Sweep ownership.** U owns the sweep of existing visible "Materiaal"
   strings on `main`, starting with the label in `ui/native/src/render.rs`.
   Owners of open pull requests that add the old name to visible text remove
   it from their own pull requests; added internal identifiers need no change.
   This replaces the "parked under GOLF" scope of section 7 of the design
   document for the sweep.

**Consequences:** G derivation, not owner text: the PR guard's relay of
10 December asked that reviewers block new visible "Materiaal", and the root
`AGENTS.md` code-review rules let reviewers block a change that breaks a
recorded decision; reviewers therefore treat a breach of item 2 as a
blocking finding. The design rationale and the Collecties-to-Projecten
mapping stay in `docs/design/FILES-AND-PROJECTS-NAMING.md`.

**Rollback:** only by a new decision of the project owner.

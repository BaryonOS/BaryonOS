# Files and projects in BaryonOS: name and shape

Status: **decided by the project owner**, 3 December 2026 (see "Owner decision"
below); the analysis that follows was the proposal (specialist U). Evidence
level: desk analysis, an in-use design sketch and web desk research on collisions. No
participants were tested; under ADR-USER-RESEARCH-END-20261203 human judgement
belongs to the final OS study. This is not a trademark or legal opinion.

Owner directive of 3 December 2026 (relayed by the PR guard): replace the working name
"Materiaal", which was introduced by an AI and never chosen by the owner. Until the
owner chooses, active work says "files and projects in BaryonOS".

## Owner decision (3 December 2026)

The project owner chose "Bestanden + Projecten" on 3 December 2026, about 17:25 UTC,
relayed by the PR guard. The owner's points:

1. The place is called **Bestanden / Files**, with no brand name.
2. **Projecten / Projects** exist inside Bestanden and are **optional**.
3. Moving from Collecties to Projecten must **lose no grouping capability**.
4. Each language uses its **natural local translation**.
5. The **familiar file and folder structure** stays the basis.

The mapping and the optional-project path below are U's design under these points,
not owner text.

**Collecties → Projecten mapping (U design).** Every capability of a collection today
(PRODUCT-SPEC P2: an object belongs to a collection through `collectionId`, the user
browses a collection, search matches it, and an empty collection has its own state)
carries over unchanged:

| Collecties today | Projecten |
|---|---|
| A named group of objects | A named project with the same members |
| `collectionId` on an object | The same identifier, shown as the project |
| Browse one collection | Open one project in Bestanden |
| Search by collection | Search by project name, plus the word "project" |
| Empty-collection state | Empty-project state |
| Fixtures "Vandaag", "Huis", "Archief" | Projects with the same names and members |

Projects add a shared working set for several of the user's own tools (section 1).
They grant no access on their own. An app still reaches a project only through an
explicit permission the user gave, which the user can revoke, as the Security Floor
requires.

**Optional-project path (U design).** A user who never makes a project works only with files and
folders: save, find, version history and per-app access all work without a project.
"Projecten" appears in the Bestanden sidebar as a section with an empty state that
offers "Nieuw project". It is never a required step in save, open or onboarding.

**Scope.** This decision covers the name and shape. Replacing the visible "Materiaal"
strings and adding Projects (section 7) is a separate rollout, parked under the GOLF
order of 3 December 2026. Internal identifiers keep their names (section 2).

## 1. What deserves its own name

Four jobs, one place. Finding files, organising projects, restoring versions and
managing access are four views on the same items in the same place, not four products.

| Job | Where | Name |
|---|---|---|
| Find a file or project | the place, plus Search | the place's name (this decision) |
| Organise work across own tools | **projects** inside the place | Projecten / Projects (proposed; replaces "Collecties") |
| Restore a version | inspector and in-app "Versies" | Versies, Terugzetten (decided, NAMING-AND-IA §6) |
| Manage access | inspector "Toegang" and Instellingen › Privacy en beveiliging › Appmachtigingen | Toegang, Intrekken (decided) |

Only the place needs a naming decision. What is specific to BaryonOS (local first,
end-to-end encrypted on a paired NAS, every version kept, per-app access the user can
revoke) is a property of that place. Users do not look for it as a separate thing.

**Project.** A project is a set of files and folders that several of the user's own
tools can open. Each item keeps one version history, and access is granted per app and
per project. This replaces "Collecties", which says "grouped" but not "worked on
together".

## 2. Inputs and constraints

- ADR-P-NAMES-1-20261119 (accepted on 19 November 2026) already named this place
  **Files / Bestanden** and kept Materiaal as the internal object and permission
  model. This proposal stays inside that decision unless the owner prefers a brand.
- NAMING-AND-IA.md §2: places users must find get functional, translated names. A
  brand name is reserved for something specific to BaryonOS and always appears with
  a descriptor.
- Unchanged by any choice: stored projects, version history, rights, APIs, file
  formats and internal identifiers (`sdk/examples/materiaal`, `nieuw_os_materiaal`,
  `Page::Material`), which form a separate track. Historical documents keep the old
  name.

## 3. Inventory: "Materiaal" still visible on main

About 20 user-visible strings on main at `6fd4c5d4` (ui/native, the window-session
shell, ui/prototype). Among them are the dock label "Materiaal", "Mijn materiaal",
"Je materiaal wordt geladen.", "Zoek apps, materiaal of acties", "Toegang tot
materiaal" and "Programma: Materiaal" on the permission page. The dock and app-name
uses already contradict ADR-P-NAMES-1. The U04 S2 semantic producers carry the same
labels to assistive technology. These strings are replaced only after the owner
chooses, from one source of visible terms (section 7).

## 4. Candidates in use

The design sketch
[ui/design/concepts/files-naming/index.html](../../ui/design/concepts/files-naming/index.html)
shows each candidate in the BaryonOS menu, search, the save dialog, version restore and
a permission question, with the same data and the existing design system. Every
visible term comes from one table in the file. Open it over HTTP, for example
`python3 -m http.server --directory ui`, then `/design/concepts/files-naming/`.
Candidate 5 from the short list (Werkmap / Workspace) was dropped before rendering
because it collides with Google Workspace and with "Werkruimte", which already means a
virtual desktop in BaryonOS.

| | 1 Bestanden / Files | 2 Bestanden en projecten / Files and projects | 3 Dossier | 4 Bibliotheek / Library |
|---|---|---|---|---|
| Fit with BaryonOS and P-NAMES-1 | already accepted; functional, ADR-058 | functional; needs the short form "Bestanden" in the dock and menu, so two names | brand-style; needs the descriptor "bestanden en projecten" everywhere | functional-ish; suggests media |
| Found by search | very high ("bestanden", "files") | high, if search matches single words | low; search must also match "bestanden" | low to medium |
| Pronunciation NL / EN | buh-STAN-duh / faɪlz | adds pro-YEK-tuh / PROJ-ects | do-SHAY / DOSS-ee-ay: differs | bee-blee-yo-TAKE / LIE-bruh-ree: unrelated words |
| NL/EN confusion | none | none; long in narrow places | a file kept *about* a person (case, personnel, intelligence file); clashes with the privacy promise | public library, media collections; Windows "Libraries" means another file concept |
| Collisions (desk check, 3 Dec 2026) | generic: GNOME Files (NL "Bestanden"), Apple Files (NL "Bestanden"), Files by Google. A shared convention, not a brand. **Low** | no product found. **Low** | Strategy (MicroStrategy) Dossier, Interfolio Dossier, a Dynamics 365 "Dossier" document add-on, Belgian government "Mijn DOSSIER". **Medium to high** | Windows Libraries, Apple Music and Photos libraries. **Medium** |

Collision sources (retrieved 3 December 2026): apps.gnome.org/Nautilus;
apps.apple.com/nl/app/bestanden/id1232058109; support.google.com/files/answer/9848742;
www2.microstrategy.com/producthelp/2021/Library/en-us/Content/Intro_to_Dossiers.htm;
diplomatie.belgium.be/nl/voor-belgen-het-buitenland/mijn-dossier;
www.merriam-webster.com/dictionary/Dossier;
learn.microsoft.com/en-us/windows/client-management/client-tools/windows-libraries.
Trademark registers (EUIPO, BOIP, USPTO) were not searched.

## 5. Recommendation

**Preferred: keep the place functional, "Bestanden" / "Files", with "Projecten" /
"Projects" as a first-class section inside it, and no brand name.**

- It is the word people type, in Dutch and English. It needs no learning and no
  descriptor, and it matches the convention users know from other desktops (ADR-058).
- It is already the owner's accepted name (ADR-P-NAMES-1), so the owner confirms a
  decision rather than reverses one. The real change is removing the leftover
  "Materiaal" strings and adding Projects.
- The permission question reads plainly: "Tekenen wil project Tuin uit Bestanden
  openen".

**Main trade-off:** a functional name does not make the BaryonOS file experience
distinctive or carry the professional suite's identity. Distinctiveness then has to
come from behaviour and visual identity (versions, revocable access and the place
labels), not from the name. The only brand-style candidate, Dossier, fails on
connotation, pronunciation and collisions.

## 6. Questions for the owner (answered)

1. Confirm **Bestanden / Files** for the place, or choose another candidate.
   **Answered:** Bestanden / Files, no brand name.
2. Confirm **Projecten / Projects** replaces "Collecties" as the unit that several own
   tools open together. **Answered:** yes, as an optional section with no loss of
   grouping capability (see "Owner decision").

## 7. After the choice (not started; parked under GOLF)

- One source of visible terms: the native string tables in ui/native and the
  window-session shell, the prototype's single string table, search keywords and
  accessibility labels, as far as the current architecture allows. Where a second
  copy is unavoidable, a test asserts that it is equal to the source.
- Carried through the native desktop, bundled apps, accessibility labels (U04 SEM1
  labels included), search terms, onboarding and current product documentation.
- Integrated-image proof: find a project, open it in two own tools, restore a version,
  revoke access, with the same terms throughout. This needs native evidence; a design
  sketch is not proof.

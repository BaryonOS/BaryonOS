# OSDev corpus: owner decision of 16 December 2026 (#283)

Date: 16 December 2026 (Europe/Amsterdam). This record is the provenance
reference for the exclusions it names in
`.agents/skills/os-dev/references/exclusions.json`. Excluded records keep their
revision, hash and source URL there; Git history keeps their former text.
Exclusion removes a record from the active knowledge resource only; it is not a
finding that the page is unlawful.

## Decision

The project owner decided on 16 December 2026:

1. The five records that carry material from a named upstream source with
   notice, attribution or share-alike obligations are excluded from the active
   corpus until those obligations are verified. GPL, BSD and CC BY-SA material
   is not treated as prohibited in itself; a record may return with the
   upstream licence and notice, or after independent replacement.
2. The twelve records that quote specifications or manuals stay only where the
   licence or the quotation exception permits (reviewed below).
3. The 637 records whose every revision predates the OSDev CC0 start date
   (6 June 2011) are removed from the active corpus as obsolete; provenance is
   kept here and in the exclusion register.
4. The individual review of the class B records continues; independently
   written explanations are preferred over retained text.
5. Class B, second decision of the same day: the unresolved class B records
   are excluded from distributed documentation, production knowledge resources
   and active AI retrieval or training corpora until their reuse rights are
   established. They are not rewritten wholesale. Where Baryon OS needs specific
   technical knowledge, the engineering requirement is identified first and an
   independent explanation or implementation is written from primary sources
   (hardware specifications, official standards), with the source licence,
   attribution and review recorded. A record returns only once its reuse rights
   are established. The unavailable full-history export does not block other
   work, and the wiki's access controls are not bypassed.

## Applied in this change

| Group | Records | Source of the list | Action |
|---|---|---|---|
| Upstream obligations | 5: W004323, W004744, W002279, W001545, W004920 | [FLAGGED-REVIEW.md](../osdev-corpus-rights-20261119/FLAGGED-REVIEW.md) category 2; evidence in [osdev-licence-obligations-20261119](../osdev-licence-obligations-20261119/README.md) | Excluded with `scripts/exclude_sources.py` |
| Pre-CC0 only (class C) | 637 | `C-pre-cc0-only` in [classification.json](../osdev-corpus-rights-20261119/classification.json) | Excluded with `scripts/exclude_sources.py` |
| Quotations | 12: W001852, W002246, W002603, W002803, W003231, W003378, W004215, W004362, W004461, W004520, W004615, W004993 | FLAGGED-REVIEW.md category 3 | Reviewed below: 11 retained, W002246 excluded |
| Class B (mixed history) | 568 still active before item 5 (574 in total; 5 excluded earlier as explicit imports, W002246 above) | `B-mixed-history` in classification.json | Excluded with `scripts/exclude_sources.py` under item 5 |

After this change the active corpus holds 1810 wiki records; the exclusion
register holds 1244 records. The skill validator and its tests now count
excluded records toward the original corpus size, so only an unexplained loss
of records fails.

## Quotation review (Specialist J, 16 December 2026)

Test applied: the quotation is short, supports the page's own explanation,
names its source, and comes from a lawfully published work (Auteurswet
Article 15a; Directive 2001/29/EC Article 5(3)(d)). This is J's assessment,
not counsel's opinion. Every quotation was measured in the record text at the
recorded revision.

| Record | Quoted source | Length (characters, share of page) | Outcome |
|---|---|---|---|
| W001852 Introduction | none: the block only emphasises the page's own definition | 152 (1%) | Retained; no third-party text |
| W002246 ATAPI | a third-party web guide to ATA/ATAPI documentation | 833 (4%) | **Excluded.** The quotation forms a whole section with no own explanation around it |
| W002603 Getting to Ring 3 | Intel SDM Vol. 3, section 7.2.2 | 316 (2%) | Retained |
| W002803 GRUB | GRUB 2 manual | 104 (<1%) | Retained |
| W003231 Ada Bare Bones | GNAT High Integrity Edition documentation | 196 (<1%) | Retained |
| W003378 HPET | HPET specification (two passages, each discussed) | 436 (3%) | Retained |
| W004215 User:Schol-r-lea/GRUB | GRUB 2 manual | 104 (<1%) | Retained |
| W004362 SWAPGS | AMD manual, revision 3.30, section 4.5.3 | 418 (6%) | Retained |
| W004461 User:Ajxs/ada bare bones | GNAT High Integrity Edition documentation | 187 (<1%) | Retained |
| W004520 User:Ajxs/Ada Bare Bones | GNAT High Integrity Edition documentation | 196 (<1%) | Retained |
| W004615 User:Demindiro/RISC-V Notes | Devicetree Specification v0.3 | 452 (7%) | Retained |
| W004993 Talk:AMD-Vi IOMMU | AMD IOMMU specification | 350 (11%) | Retained |

The retained records keep their class status from the rights assessment;
this table covers only the quotations. Three retained records, W001852,
W002603 and W002803, are class B and are therefore excluded under item 5. Their
quotation outcome stands and applies again if they return.

## Open items

- **Upstream obligations.** The five excluded records return only with a
  verified licence and notice, or as independent replacements.
- **Class B.** A class B record returns only when its reuse rights are
  established: either the full revision history shows that no pre-CC0 text
  survives in the recorded revision, or the surviving text is cleared by its
  authors. Restoring a record means removing its entry from the exclusion
  register and re-running the corpus build, with the evidence recorded in a new
  verification directory. The build takes the newest revision in the supplied
  dump, so the dump must end at the cleared revision (its revision ID and text
  hash must match the register entry); a newer revision needs its own clearance
  before it is admitted. The restoring change also re-adds the record to
  `pagina-index.md` and refreshes the line ranges of the affected entries.
- **Development impact.** The excluded records were reference material for AI
  sessions; no OS build or shipped file reads the skill corpus (only the
  skill's own validator and tests do). Design
  documents that cite an OSDev page by revision (for example the CMOS page in
  `docs/implementation/RTC-WALLTIME.md`) keep the citation; a citation copies no
  text.

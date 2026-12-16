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
   licence or the quotation exception permits.
3. The 637 records whose every revision predates the OSDev CC0 start date
   (6 June 2011) are removed from the active corpus as obsolete; provenance is
   kept here and in the exclusion register.
4. The individual review of the class B records continues; independently
   written explanations are preferred over retained text.

## Applied in this change

| Group | Records | Source of the list | Action |
|---|---|---|---|
| Upstream obligations | 5: W004323, W004744, W002279, W001545, W004920 | [FLAGGED-REVIEW.md](../osdev-corpus-rights-20261119/FLAGGED-REVIEW.md) category 2; evidence in [osdev-licence-obligations-20261119](../osdev-licence-obligations-20261119/README.md) | Excluded with `scripts/exclude_sources.py` |
| Pre-CC0 only (class C) | 637 | `C-pre-cc0-only` in [classification.json](../osdev-corpus-rights-20261119/classification.json) | Excluded with `scripts/exclude_sources.py` |
| Quotations | 12: W001852, W002246, W002603, W002803, W003231, W003378, W004215, W004362, W004461, W004520, W004615, W004993 | FLAGGED-REVIEW.md category 3 | Retained, pending the individual quotation review below |
| Class B (mixed history) | 569 still active | `B-mixed-history` in classification.json | Unchanged; review continues |

After this change the active corpus holds 2379 wiki records; the exclusion
register holds 675 records. The skill validator and its tests now count
excluded records toward the original corpus size, so only an unexplained loss
of records fails.

## Open items

- **Quotation review (J).** For each of the twelve records, check that the
  quoted text is short, serves the explanation, names its source and comes from
  a lawfully published work (Auteurswet Article 15a; Directive 2001/29/EC
  Article 5(3)(d)), or that the source licence allows reuse. A record that does
  not meet this is excluded or rewritten. Until then the records stay active,
  as decided.
- **Upstream obligations.** The five excluded records return only with a
  verified licence and notice, or as independent replacements.
- **Class B.** Individual review of the remaining class B records.

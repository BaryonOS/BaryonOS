# OSDev corpus: the last class A records (#283)

Date: 31 December 2026 (Europe/Amsterdam). This is the provenance reference for the 51 exclusions of this date in
`.agents/skills/os-dev/references/exclusions.json`. It completes condition 3 of the
[rights assessment](../osdev-corpus-rights-20261119/README.md). An AI read the records; this is no legal assessment
and no finding that a page is unlawful.

The rule is the one of the [owner decision of 16 December 2026](../osdev-owner-decision-20261216/README.md), item 5:
a record stays out of the active corpus until its reuse right is established. Git history keeps the text.

## Excluded (51)

| Group | Records | Why |
|---|---|---|
| Between the two licence dates | 14: the list `cc0_statement_window` in [classification.json](../osdev-corpus-rights-20261119/classification.json) | Their first revision is from 6 June to 2 July 2011. One page of the wiki names 6 June as the first day of CC0, another names 3 July. In addition, the first author of W002998, W003000, W003001 and W003003 confirms on W003004 that Wikipedia was a source for pages of those weeks |
| Repeats excluded text | 34 | At least 10 % of the 12-word sequences of the record also occur in a record that was excluded earlier. Values per record: [overlap.txt](overlap.txt), made with [overlap.py](overlap.py). W003001 is above the limit too and is counted in the first group |
| Names a source under other terms | 3: W004320, W004718, W005069 | The talk page W004909 says that the code of W004320 is under the MIT licence and copyrighted. W004718 says that its sequence comes from U-Boot (GPL). W005069 says that it is derived from an IBM manual |

The overlap does not say who copied from whom. A page that only shares a standard notice of the wiki with an excluded
page is excluded as well; one limit for all records was chosen above a judgement per page.

## Flagged records (68)

Six are excluded above: W004215, W004277, W004538, W004677, W004718 and W005069. The other 62 stay:

- **Quotations (7):** W003231, W003378, W004362, W004461, W004520, W004615, W004993. Retained by the review of
  16 December, which measured each quotation.
- **Read now (55).** For each record, every match of the words for licences, copyright, copying and quotation was read
  with its surroundings, not only the first two as in November. The matches are:
  - the licence of the wiki itself, and talk about licences: W003004, W003005, W003007, W003009, W003093, W003281,
    W003670, W003708, W004420, W004909;
  - the licence of a program or project that the page describes: W003018, W003157, W003180, W003192, W003405, W003444,
    W003457, W003639, W003923, W003962, W004033, W004225, W004233, W004435, W004541, W004607, W004951, W004973,
    W005091;
  - work or notices of the author of the page: W003328, W003484, W003581, W003583, W003805;
  - output of a program or of firmware: W003150, W003807, W003833, W004395;
  - ordinary use of the words, such as "a trap is taken from": W003459, W004006, W004285, W004287;
  - a template without text, and a remark that a wiki page copied another wiki page: W003349, W003868;
  - the description of an image that is not in the corpus: W004443, W004446 to W004454, W004679.

## Limits

- The words find only text that names its source. The overlap finds only text that also stood in an excluded record.
  Other copied text can still be present.
- The overlap was measured against the records excluded before this review. Measured with these 51 included, four more
  records come above 10 %: W004606, W003875, W003316 and W003678. They stay active: the measure was applied once,
  not repeated on its own result.
- 1,759 wiki records remain active. They rest on the statement of the wiki that content since June 2011 is CC0.
  Individual grants were not checked.
- Text that was removed here is still in Git history and in the revisions of the wiki.

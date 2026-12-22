# Professional application tasks

These open checks form part of the [product tasks](PRODUCT-TASKS.md#execution).
Use the existing task, result owner and evidence record. The 401 references
identify user outcomes across 32 applications. Keep the 299 numbered product
cases and their totals separate. Neither count measures implementation.

- **Reuse** runs an existing check against the named fixture. Record its result
  once. **Refine** adds an observable condition to related work. **Add** assigns
  an outcome missing from the reviewed scope to the closest integration point.
  The reference after Add identifies where to attach it. It does not imply
  that the reference already specifies that outcome.
- Lowercase IDs identify these checks. Uppercase codes such as PR10 refer to
  [S1 functions](../design/suite/CAPABILITY-MATRIX.md). Prefixes such as
  S2.D10.L2 identify a [maturity example](../design/suite/MATURITY-MODEL.md).
  Both studies guide implementation and do not certify behaviour.
- Three digits refer to [product cases](PRODUCT-TASKS.md#cases).
  D and R codes use the [route inventory](../handoffs/G/RUBRIC-V3-PROPOSAL.md).
  FR and TASK references use the [release matrix](../FULL-TEST-RELEASE.md#acceptance-matrix)
  and its [work packages](../FULL-TEST-RELEASE.md#release-tasks-20261220).
  App headings identify integration points, not additional release rows.

The [application control study](app-controls/README.md) maps tasks to
interaction paths, control locations, privacy choices and recovery cases.
Use its task IDs to extend the existing scenario in place.

## Delivery and evidence

Keep the [agreed release scope](../decisions/ADR-RELEASE-SCOPE-20261203.md)
and [profile rules](../decisions/ADR-PRODUCT-TASKS-20261220.md).
Use the existing mandatory workflow where it applies. Exercise additional
functions in the relevant professional profile. An individual extra check
does not by itself become a base release gate. **Choice** marks an explicit
opt-in in the comparison. All existing permission and support boundaries also
apply to unmarked checks. Code and Terminal developer features remain in the
later developer profile. Keep the entire optional generation workflow local.
Do not enable it, remote services, scripts, cameras or plugins during setup.

1. Start with the [existing suite workflow](https://github.com/BaryonOS/BaryonOS/issues/541#issuecomment-7406424119)
   and [integrated product record](https://github.com/BaryonOS/BaryonOS/issues/1209).
   Inspect the current implementation and reuse any equivalent case and source-bound
   evidence. Assign only the remaining difference. A shared cross-app test may
   cite several IDs. Do not fork the same engine, import path or permission prompt.
2. Follow the [common test procedure](PRODUCT-TASKS.md#execution) and
   [privacy checks](PRODUCT-TASKS.md#privacy-checks-for-every-case) for every row.
   Use synthetic local inputs with a unique private marker. Start offline with
   no vendor account. Test refusal, withdrawal during work, a different profile
   and restart. Inspect caches, history, logs, exported bytes and the recipient
   view. No telemetry, unselected context, remote inference or hidden fallback.
3. Reuse the [app grant task](https://github.com/BaryonOS/BaryonOS/issues/536)
   for helpers and extensions, [destination enforcement](https://github.com/BaryonOS/BaryonOS/issues/529)
   for network access and [local inference controls](https://github.com/BaryonOS/BaryonOS/issues/534)
   for AI. Keep the original unchanged on cancellation or failure. Never
   launch embedded content on open. Show loss before confirmation and retain
   a recoverable original. Stop unsupported operations without granting access.
4. For each affected row record input revision, native build, profile, expected
   and actual result including a negative case, recovery and an independent
   readback. Verify keyboard, focus and [accessible output](https://github.com/BaryonOS/BaryonOS/issues/630).
   Preserve separate physical, human and independent review requirements.
   A source reference, interface demonstration or host example cannot close a task.

## Shared fixtures

| Existing work | One result to reuse |
|---|---|
| D03, D06 and TASK-DOCUMENT-FIDELITY | Edit a linked amount, recalculate and compare the document, sheet, presentation and accessible PDF. Use x44 for deferred updates, p26 for declared losses and w38 for private fields. |
| R61 and R78 | Use one synthetic contact, recurring event and message. Reuse ma15 for uncertain dispatch, co11 for migration recovery and ca12 for offline conflicts. |
| D04 and R64 | Retain one capture identity through Photo Library, Develop, Layers, Draw and Layout. Compare the working master with print and sharing copies. Use li13 and dv15 for missing sources. |
| D05 and R71 | Share a time base, clip and independent decoder across Cut, Sound, Motion, Puppet and Convert. Cancel and restart qu02 once per affected queue implementation. |
| D07 and TASK-APP-RIGHTS | Revoke a linked source after preview and before commit. Recover the draft without silently reauthorising the source. Share the result only where the same authority and recovery paths run. |
| R26 and product case 190 | Use the same developer session for cd13, tr13 and tr17. Confirm that opening a project or link never executes its contents. |

## Writer

FR-A02 · D03 · D06

Send a copy to a second reader. Compare revision scope, hidden text and author fields with the approved selection.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| w17 | Refine | 009, WP19 | Insert the same address block into three letters. Editing the saved block must not silently alter issued letters. |
| w20 | Refine | WP11, WP13 | Generate a separate table of authorities with sorted page references. Repaginate and verify each marked occurrence. |
| w21 | Add | WP06, WP16 | Restrict edits to answer fields, including pasted changes. Distinguish editing restrictions from permission to read the document. |
| w28 | Refine | 299, 079 | Follow read-aloud highlighting. Adjust line focus and spacing without changing saved typography or document state. |
| w29 | Refine | 055, FR-A02 | Dictate punctuation locally and compare a translation with its source. Explain missing language data without uploading speech or text. |
| w30 | Refine | WP06 | Apply columns to one section and a watermark only to the proof copy. Reopen both outputs to check scope. |
| w31 | Refine | PD07, 048 | Show the exact version and scope before signing. After an edit, distinguish an earlier valid signature from an unsigned revision and a visual mark. |
| w35 | Refine · Choice | 063, FR-L02 | Summarise or rewrite only selected text locally. Accept changes paragraph by paragraph. Exclude neighbouring text from context. |
| w38 | Refine | PD08, WP24 | Inspect authors, revision history, embedded objects and hidden text. Clean only a sharing copy and inspect it again after reopening. |

## Sheets

FR-A14 · D03 · D06

Use independently calculated amounts. Exercise stale inputs and exclude private sheets from printouts and linked objects.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| x24 | Refine | SS03, SS06 | Compare year-to-date totals over equivalent days across two non-calendar fiscal years, including a leap day. |
| x27 | Refine | SS09 | Freeze headers and account identifiers. Reach the final row and return by keyboard with the correct cell announced. |
| x28 | Refine | 278, 102 | Print selected tables with repeated headings and page numbers. Exclude a private rates sheet from preview and output. |
| x31 | Add | SS06 | Fill quarterly dates and working days across a year boundary. Preserve the seed date and locale. |
| x32 | Refine | SS10 | Collapse and expand groups. Reconcile nested subtotals to source entries without counting summary rows twice. |
| x36 | Add | SS01 | Split a composite field by example. Preview ambiguous rows and allow cancellation before overwriting values. |
| x40 | Refine · Choice | SS12 | Keep each rate's source, date and last confirmed value. Never refresh on open without a grant. Mark stale values offline. |
| x43 | Refine · Choice | SS18 | Explain a formula and its approved precedents locally. Verify amounts with the calculation engine and require confirmation before changing cells. |
| x44 | Refine | D03, D07 | Link a value to Writer and Slides. Accept one update, defer the other, change the source again and resume each at its chosen revision. |
| x45 | Refine | SS03 | Price a synthetic bond per 100 face value using coupon frequency and day basis. Check a partial coupon period against an independent fixture. |
| x46 | Refine | SS10 | Consolidate three differently ordered monthly sheets by cost centre. Change one entry and trace the resulting difference. |
| x47 | Refine | SS02, SS04 | Report circular references by default. For deliberate iteration set a workbook tolerance and limit. Distinguish convergence from exhaustion. |

## Slides

FR-A15 · D03 · D06

Inspect both the presenter and audience outputs after display loss. Keep rehearsal media and notes private.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| p16 | Refine | WP15, EM11 | Reply on one slide object while another author edits another slide. Preserve attribution, anchor and version after merging. |
| p17 | Refine | GR20 | Subtract overlapping shapes using Draw's geometry operations. Edit the resulting scalable contours after reopening. |
| p18 | Add | PR01 | Loop an unattended presentation. Reset abandoned visitor choices and isolate each session without giving device administration rights. |
| p19 | Refine | PR03, PR04 | Import four slides. Choose source or destination styling per group and check master references after reopening. |
| p20 | Refine | PR08 | Assess pace, pauses and timing locally. Do not retain or transmit rehearsal recordings without a separate choice. |
| p21 | Refine | PR08 | Point and highlight during delivery. Save annotations only by explicit choice and discard transient marks when ending the show. |
| p23 | Refine | 066, 055 | Display live captions in the chosen language with microphone status. Offer local alternatives when a language pack is missing. |
| p24 | Refine · Choice | R63, 208 | Share only the audience view with approved viewers. Check the receiver during reconnect and stop. Exclude speaker notes and source sheets. |
| p26 | Refine | PR11, D06 | Target an older reader. Identify flattened objects and unsupported media before export and verify predicted losses in the copy. |
| p27 | Add | PR03 | Adapt a slide to a poster and a narrow announcement. Retain editable text and flag overflow before clipping. |
| p29 | Refine | PR10, D03 | Create editable Writer handouts with writing space. Change a slide and compare linked handouts with snapshots using x44. |

## Layers

FR-A03 · D04

Compare decoded pixels and layer structure. Keep scratch layers, profile identifiers and original metadata out of unrelated exports.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| ps19 | Refine | GR08 | Warp part of an image while protecting a marked region. Reopen and change the deformation without rewriting source pixels. |
| ps20 | Add | GR04 | Align overlapping views with different perspectives. Correct panorama seams while retaining source layers. Share registration with dv13. |
| ps21 | Refine | GR18, GR38 | Assign output names to layers and regenerate only changed derivatives on save. Reject naming collisions before replacement. |
| ps22 | Add | GR26, GR21 | Place a vanishing point and paint equally spaced elements that diminish in perspective. Exclude guides from output. |
| ps25 | Refine | VI02 | Change one image in a sequence. Verify adjacent frames, frame rate and duration after rendering. |
| ps26 | Add | GR04 | Combine aligned exposures with a chosen stacking method. Exclude one bad exposure later and recompute from retained originals. |
| ps27 | Refine | GR38 | Export an indexed palette. Compare dithering modes and verify the chosen transparent entry after decoding. |
| ps30 | Refine | GR02, GR04 | Use one photo twice in an editable grid. Swap cells while preserving independent cropping and placement. |
| ps31 | Refine | GR26 | Blend wet paint and adjust flow and drying. Keep a separate vector outline editable after saving. |
| ps32 | Add | GR10 | Compare two colour-vision simulations. Correct a legend using text and shapes and verify that output excludes the simulation. |

## Notebooks

FR-A02 · FR-O07 · D02

Revoke one linked item. Verify that cached notebook pages, search hits and exports respect its independent grant.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| no04 | Refine | NK02, PD03 | Place a multipage PDF behind a notebook page. Reopen annotations on their own source pages without modifying the PDF. |
| no05 | Refine | NK02, GR32 | Compare a copied attachment with a linked one after the source changes, disappears or loses its grant. |
| no07 | Refine | NK01, NK11 | Collect outstanding actions with one tag across three sections. Navigate back to each original item after moving a note. |
| no10 | Reuse | 023, PD09 | Copy one sentence from a photographed page using local recognition. Expose uncertain characters for correction. |
| no11 | Refine | NK02, 051 | Bind a line of notes to a recording time. Resume at that point and report a missing or revoked recording. |
| no12 | Refine | 024, NK05 | Capture only a selected area with a permitted source reference. Check protected windows and private overlays are absent. |
| no14 | Refine | S2.D10.L2 | Restore a deleted section and its attachments alongside a new section with the same name without overwriting either. |
| no17 | Refine | NK05 | Clip only a selected passage or image with date and sanitised provenance. Exclude page scripts, session details and unrelated content. |
| no19 | Refine · Choice | XC08 | Distribute an empty assignment page and collect separate replies. A learner cannot read another learner's draft or history. |
| no20 | Refine | NK08, WP14 | Convert handwritten mathematics to editable notation. Correct one misread symbol while retaining the original ink. |
| no21 | Add | SS02 | Recalculate an inline sum or simple equation after editing one operand. Use the existing evaluator and surface errors in place. |
| no22 | Add | NK05, EM08 | Assemble chosen minutes, action points and a local transcript. Preserve meeting references and send only selected actions to Tasks. |
| no25 | Refine | 036, NK01 | Save section-specific page templates. Create pages in two sections and verify that private answers never enter the templates. |

## Forms

FR-A14 · FR-A13 · D02

Use a respondent, editor and reviewer with different rights. Verify hidden answers never reach a template or another respondent.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| fo02 | Refine | DB02 | Distinguish missing, zero and out-of-range values. Focus the first invalid question and retain other answers. |
| fo04 | Refine | DB02 | Return to an earlier section and resume an interrupted draft at the saved question without submitting twice. |
| fo05 | Add | DB02, XC08 | Score multiple correct choices and manual text corrections together. Explain each error without exposing other responses. |
| fo06 | Refine | XC08, DB02 | Display the closing time and zone. Recover a draft after interruption and distinguish expiry from successful submission. |
| fo07 | Add | DB02 | Change question language mid-form. Aggregate answers by stable question and choice identifiers across translations. |
| fo08 | Refine | DB02 | Limit attachments per question by type, count and size. Refuse oversize files without reading adjacent files. |
| fo09 | Add | DB02 | Shuffle eligible questions while respecting branches. Preserve the presented order for review. |
| fo10 | Refine · Choice | DB02, EM10 | Distinguish offline responses from invited submissions. Collect identity only by explicit selection and show the recipient. |
| fo11 | Refine · Choice | EM10 | Give a collaborator permission to edit form structure without access to responses, reports or response exports. |
| fo12 | Refine | DB02 | Preview the exact outgoing fields. After changing a branch, omit previously answered hidden fields from the submission. |
| fo13 | Refine | DB03 | Reconcile each choice count to authorised responses. Restrict drill-down independently of aggregate access. |
| fo14 | Refine | DB02, SS01 | Export submission time, form version and question IDs to Sheets. Reimport twice without duplicate responses. |
| fo15 | Add | PD09, WP22 | Import a questionnaire from a supported document or PDF. Flag uncertain types, answer choices and scores for confirmation. |
| fo16 | Refine | 036 | Share structure and branching as a blank template. Exclude names, answers, reviewer notes and hidden defaults containing private data. |
| fo17 | Refine · Choice | EM10 | Offer a local file or a chosen invitation. Close submissions and explain the fate of previous responses and independent copies. |
| fo18 | Add | DB02 | Give each participant a dated receipt for the exact submitted answers and edition. Exclude all other entries. |
| fo19 | Add | R74 | Print a blank survey with writing space and a separate marking guide. Verify that solutions are absent even from hidden fields. |

## Records

FR-A14 · FR-O01 · D02

Interrupt a multi-record change. Check keys, counts, isolation of views and recovery against an untouched fixture.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| db02 | Refine | DB01 | Split repeated fixture data into customers and invoices. Rejoin it and verify counts, address identity and no duplicate customers. |
| db05 | Refine | DB01 | Bind amount and period as typed parameters. Reject invalid values before executing the query or changing data. |
| db06 | Refine | DB01, DB03 | Group joined invoices and lines. Reconcile totals with an independent sum that counts each invoice once. |
| db07 | Refine | DB01 | Preview the affected rows before bulk correction or deletion. Inject a mid-operation failure and verify complete rollback. |
| db08 | Refine | DB01, DB02 | Edit a parent, orders and line items in one form. Check key propagation and cancellation across all related records. |
| db10 | Refine | SS01, DB01 | Map workbook columns explicitly on import. Return only selected fields to Sheets and preserve identifiers with leading zeros. |
| db12 | Refine | DB01, DB02 | Reject an end date before a start date. Preserve the rejected row privately for correction without committing it. |
| db13 | Refine | DB06 | Recalculate and generate a report after confirmed input. Replay the trigger and verify one committed result. |
| db14 | Refine · Choice | EM11, DB04 | Keep private views separate from shared data. Preserve both edits when concurrent changes to one record conflict. |
| db15 | Refine | DB01, R34 | Restore a damaged database from an independent copy. Compare keys, relationships and row counts with the known revision. |
| db16 | Refine | DB01 | Test a compound unique index with duplicates. Measure a representative lookup before and after indexing on a declared dataset. |
| db18 | Refine | EM10 | Trace a field change to its authorised editor. Restore only that field without losing later changes to other fields. |
| db20 | Refine | DB01 | Locate records without matching orders and duplicate compound keys through read-only queries. Verify unchanged inputs. |
| db21 | Refine | DB03, SS10 | Build a two-axis cross-tabulation. Feed a report from it and reconcile row, column and grand totals. |
| db22 | Refine | DB01 | Combine compatible results with and without duplicates. Report incompatible column types before execution. |

## Mail

FR-A13 · FR-N04 · R61

Use a controlled mailbox pair. Inspect the received message, queued retries and identity after withdrawal. Block remote tracking by default.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| ma05 | Refine | EM03 | Attach an independent copy. Change the source and verify the attachment name and bytes after reopening the draft. |
| ma08 | Refine | EM08, EM02 | Flag a message for follow-up. Resolve the same conversation after a folder move. Share the task identity with ta15. |
| ma09 | Refine | EM03 | Select a sender-specific signature, template and reply style. Switch accounts and remove the previous identity's defaults. |
| ma11 | Refine · Choice | EM01, EM02 | Separate internal and external automatic replies. Suppress loops and repeated replies and exclude private calendar details. |
| ma12 | Refine · Choice | EM01, EM02, EM10 | Show delegated sender, mailbox and sent-copy destination. Withdraw delegation with an open draft and block pending dispatch. |
| ma15 | Reuse | R61 | Interrupt delivery before acknowledgement. Show uncertain state and prove duplicate-safe offline queue recovery before retry. |
| ma16 | Refine | EM01, R78 | Preview unsupported parts of a selected mail archive. Preserve folder structure and attachment bytes without contacting senders. |
| ma19 | Refine · Choice | EM05 | Turn a conversation into a meeting for selected recipients. Exclude prior messages and attachments unless explicitly selected. |
| ma20 | Refine | EM02, S2.D10.L2 | Restore a deleted conversation to its original folders. Identify unavailable attachments without fetching remote resources automatically. |
| ma21 | Refine | EM01 | Estimate space and select headers, full messages or chosen attachments per folder. Confirm the offline boundary after disconnecting. |
| ma23 | Add | EM02 | Preview messages fully quoted in later replies. Keep unique attachments and exceptions and support reversing cleanup. |
| ma24 | Add · Choice | R61 | Cancel locally before delivery. After delivery report confirmed, refused, unsupported or unknown recall per recipient. Never promise remote erasure. |

## Contacts

FR-O06 · R61 · R78

Place a unique marker in an unselected address field. Check drafts, exports, suggestions and rollback for leakage.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| co02 | Refine | EM07, EM03 | Transfer only the chosen work address to a draft. Exclude personal notes, home addresses and alternatives. |
| co03 | Refine | EM07 | Update a contact in two groups. Resolve the new address in both and deduplicate recipients before sending. |
| co04 | Refine | EM07 | Link two source cards reversibly without merging their data. Display each field's origin and restore both cards on unlink. |
| co07 | Refine | R78, EM07 | Map alternate headings and encodings. Preserve empty fields, show failed rows and retain the original file. |
| co08 | Refine | EM07 | Find surname, organisation, nickname and normalised phone number while preserving the original spelling and number format. |
| co09 | Refine | WP19, EM07 | Print labels for an authorised group. Flag incomplete addresses and exclude unselected fields from previews and output. |
| co10 | Refine · Choice | EM07, EM10 | Distinguish personal and shared cards. After revocation remove the shared reference while preserving the separate personal card. |
| co11 | Reuse | R78, TASK-MIGRATION-UNDO | Use the existing contact migration and undo trial across devices. Preserve changes made after import. |
| co12 | Refine | R78, TASK-MIGRATION-UNDO | Report added, updated and rejected records by row. Correct and retry only the failed subset. |
| co13 | Add | EM07 | Distinguish a suggested recipient from a saved address. Remove an incorrect suggestion without deleting its card. |
| co14 | Refine | R78 | Export saved contacts separately from suggestion history. Leave suggestions behind by default and verify the destination. |
| co15 | Refine | EM07 | Order selected fields on a business card. Compare its visible and machine-readable forms for private fields. |

## Calendar

FR-O06 · FR-P03 · R61 · R78

Compare two controlled calendars after disconnected edits. Check invitation recipients, notification privacy and recurrence identity.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| ca02 | Refine | EM05, EM08 | Change a linked deadline from either view. Verify both displays and a single reminder. |
| ca04 | Refine | EM05 | Schedule in the venue's zone. Verify recipient times on both sides of daylight saving and resolve ambiguous local times. |
| ca07 | Refine | EM05 | Compare private and work calendars side by side and overlaid. Move one event only after previewing any new audience. |
| ca09 | Refine | EM05, R78 | In the ICS profile import a recurring series, change one occurrence and apply an update with the same identity without duplication. |
| ca11 | Refine · Choice | EM06 | Show the organiser when a delegate reschedules. Revoke authority before dispatch and verify subsequent edits fail. |
| ca12 | Refine | EM05, R61 | Reconcile an offline cancellation with an organiser's reschedule. Keep one intelligible outcome and no duplicate replies. |
| ca15 | Refine | EM05, 208 | Categorise by subject. Check the agreed private indicator on shared and locked screens without revealing titles or attendees. |
| ca16 | Add · Choice | EM05 | Distinguish a one-off import from a subscription. Refresh a removed event and disconnect without deleting local events. |

## Tasks

FR-O03 · R71 · D02

Edit the same task through two views. Check identifiers, reminder counts and which changes reach another participant.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| ta02 | Refine | DB04 | Move a card with labels intact. Sort by urgency without rewriting stored project order. |
| ta03 | Refine | EM08 | Track subtask progress independently. Reopen an incomplete parent and preserve completed checkpoints. |
| ta05 | Add | EM08 | Select today's work across projects. Move unfinished items to tomorrow deliberately without changing contractual deadlines. |
| ta08 | Refine | DB05 | Detect weekly overload and redistribute work. Show all affected deadlines before accepting the change. |
| ta09 | Add | DB05 | Link work to an iteration and goal. Return unfinished items to the backlog while preserving closed periods. |
| ta10 | Refine | DB03, DB04 | Filter by person and period. Reconcile open and completed counts with the underlying authorised cards. |
| ta11 | Refine | EM10, DB05 | Attribute date and status changes. Compare against the saved baseline from ta13. |
| ta12 | Refine · Choice | EM08, EM10 | Share a task with selected attachments and discussion. Deny navigation into the enclosing private project. |
| ta13 | Refine | DB05 | Save intended start and finish dates. Compare with actual dates and identify work carried forward. |
| ta14 | Refine · Choice | DB04 | Add an assigned item to a private view. Reorder it without changing the team board or revealing personal priorities. |
| ta15 | Refine | EM08 | Use the link from ma08. Complete and reopen the same follow-up from either side without a second task. |

## Review

FR-O03 · D06 · D07

Review a stale edition, withdraw access and inspect the released copy independently of internal history.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| re01 | Refine | WP15, WP16 | Attach a suggestion to a selected passage and compare the quoted version with current text before applying it. |
| re03 | Refine | WP15 | Refuse an ambiguous anchor after editing the source. Permit explicit reattachment without overwriting newer text. |
| re04 | Refine | WP16 | Compare versions side by side. Distinguish changed content from identical text moved by pagination. |
| re05 | Refine | WP15, S2.D07.L3 | Reply, resolve and reopen a thread. Preserve prior decisions, order and attribution. |
| re06 | Refine | PD03 | Place a stamp, highlight, arrow and freehand mark. Rotate and reopen the page and check each source coordinate. |
| re07 | Refine | WP15 | Filter outstanding questions by author, status and version. Exclude resolved threads from the unanswered count. |
| re08 | Add | VI04 | Comment on one frame and one range. After a cut, flag removed targets instead of attaching comments to unrelated frames. |
| re11 | Refine | PD08 | Publish a reading copy without hidden comments using w38. Preserve the full editorial history only in the working version. |
| re12 | Refine | VI07 | Compare two clip revisions at the same time position. Keep re08 annotations bound to their actual revision across replacement. |
| re13 | Refine · Choice | EM10 | Restrict a review link to one edition. Withdraw it during viewing, refuse further retrieval and explain limits on downloaded copies. |
| re14 | Refine | WP15 | Export open and resolved items by reviewer and version. Omit internal notes even from report metadata. |
| re15 | Add | GR29 | Check out a single article for editing. Return it to the matching layout revision and flag overflow in its frame. |

## Workflows

FR-A13 · FR-K03 · R71

Dry-run on a synthetic selection. Revoke a grant between steps. Check that completed effects stay single and unapproved actions never run.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| fl01 | Refine | 018 | Preview affected rows and destination changes for a threshold rule. Compare with the result on the same input revision. |
| fl03 | Add | DB06 | Pass numbers, dates, text, lists and tables between steps. Reject incompatible types before any side effect. |
| fl04 | Refine | DB06 | Select an action or a stop branch by field value. Treat invalid input as an explicit error. |
| fl05 | Refine | 018, 185, S2.D05.L5 | Iterate over a granted folder. Skip a failed item with a reason and exclude generated output from the next iteration. |
| fl06 | Add | DB06 | Call a subroutine with declared parameters only. Validate its result and deny access to unrelated caller state. |
| fl08 | Refine · Choice | 018, S2.D05.L4 | Record actions on named controls only within the chosen app. Omit secret fields and unrelated windows from recordings and playback. |
| fl09 | Add · Choice | 018 | Wait for a specific control in the authorised window. Stop on timeout, replacement or missing target without activating another window. |
| fl10 | Refine | DB06 | Bound retries per step. Distinguish transient read failures from denied writes and never retry a denial as a stronger principal. |
| fl11 | Add | DB06 | Pause before output, inspect a permitted intermediate result and resume at that point after revalidating access. |
| fl12 | Refine | 184 | Interrupt after three completed actions. Check recorded outputs before resuming so completed effects occur only once. |
| fl13 | Reuse | 225, 018 | Apply the existing changed-script and revoked-source tests. Verify pending work stops and the next run gains no authority. |
| fl15 | Refine | S2.D13.L5, DB07 | Diagnose by field name and type. Mask sensitive values across logs, step previews, failures and run history. |
| fl16 | Add | DB06 | Roll back an edited routine. Do not upgrade active jobs in place. Continue a pinned version only while authorised. Apply fl13 on withdrawal or invalidation. |
| fl17 | Add | DB06 | Set expected results on a trial run. Abort before the next write if the actual record count differs. |
| fl18 | Add · Choice | DB07 | Read only the chosen table or form at an authorised site. Stop on changed structure or origin. Require confirmation for submission. |
| fl19 | Refine | SS14 | Update a named range. Preserve neighbouring formulas and leave no partial workbook after a failed export. |
| fl20 | Add | R71 | Reserve separate input items for two workers. Return only the failed job with a reason and prevent a second committed result. |

## Draw

FR-A03 · D04

Compare path topology and object identity after reimport. Omit hidden boards and unauthorised linked assets.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| ve02 | Refine | GR20 | Edit a clipped shape without distorting titles, text, descriptions or sibling layers. |
| ve04 | Refine | GR24 | Trace a scan with limited colours. Simplify nodes without closing holes in letters or losing editable outlines. |
| ve06 | Refine | GR25 | Create print and screen artboards of different sizes. Export only chosen boards and verify dimensions. |
| ve09 | Add | GR24 | Fill intersecting paths. Close a small gap without changing adjacent filled regions. |
| ve12 | Refine | GR04 | Isolate a nested group and lock the background. Locate hidden objects in the list while preserving visibility and lock state. |
| ve15 | Refine | GR25 | Export selected icons at several resolutions with stable size-specific names. Use ps21 collision handling. |
| ve16 | Refine | GR23 | Edit a repeated detail across boards. Exclude one intentional exception and verify it after reopening. |
| ve17 | Refine | GR34 | Remap an illustration to another palette. Lock chosen colours and compare them before and after export. |
| ve18 | Refine | GR24 | Move a colour node in a gradient mesh. Keep local interpolation editable without rasterising the illustration. |
| ve19 | Add | GR20 | Fit artwork and text to an envelope. Edit original letters and corner points after deformation. |
| ve20 | Refine | GR34 | Derive an editable palette and contour from one chosen photo using ve04. Do not embed the original or leak its path by default. |
| ve21 | Refine | GR28 | Mirror a stroke about multiple axes. Expand the copies into independently editable paths. |
| ve22 | Add | GR20 | Interpolate ten editable steps between shapes. Move the path and recompute positions, orientations and colours. |
| ve23 | Refine | GR24 | Stagger a repeating motif across a surface. Verify seamless edges and propagate a change to the source tile. |

## Develop

FR-A03 · R64 · D04

Check an original against multiple derivatives with an independent decoder. Do not retain location or private recipe history in public copies.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| dv01 | Refine | GR19, GR15 | Adjust exposure and black and white points. Inspect clipping at both ends and reset one control independently. |
| dv02 | Refine | GR15, GR19 | Sample a neutral patch and change colour temperature. Compare with the original white balance and tint. |
| dv04 | Refine | GR08 | Keep two independent recipes for one capture. Reset one parameter in one variant without affecting the other. |
| dv07 | Refine | GR05 | Combine brushed, linear and radial masks. Subtract a colour or luminance range and verify the resulting coverage. |
| dv08 | Refine | GR05 | Refine a subject or sky boundary manually. Keep the mask registered to source pixels after cropping. |
| dv09 | Refine | GR15 | Compare chroma noise, luminance noise and sharpening at actual size. Inspect fine texture in the exported image. |
| dv10 | Refine | GR15 | Apply a lens profile to a grid. Measure distortion, corner falloff and colour fringes and identify a mismatched lens. |
| dv11 | Refine | GR11, GR18 | Mark recurring dust, change the repair source and preview the correction on each chosen frame before batch application. |
| dv13 | Refine | GR15 | Register overlapping or bracketed captures with ps20. Correct a moving subject and compare seams and ghosting to the originals. |
| dv15 | Refine | GR32 | Distinguish previews from originals. Refuse an unrelated same-name file and recover adjustments when the correct source returns. |
| dv16 | Refine | GR15 | Keep editable settings beside an unchanged original. Create a separate rendered copy for software that cannot replay the recipe. |
| dv17 | Add | GR15 | Produce a higher-resolution derivative. Compare fine detail to the unchanged source at pixel level and label synthetic detail. |
| dv18 | Refine | GR10, R74 | Select paper, resolution, output sharpening and printer profile. Verify that only one stage performs colour conversion. |
| dv19 | Refine | GR32 | Transfer a chosen revision to Layers as an independent copy. Retain the RAW source association without transferring unrelated rights. |
| dv20 | Refine | GR09 | Use the exposure set from dv13. Check moving edges and retain high-depth image data beyond the display preview. |

## Layout

FR-A13 · D04 · R74

Use separate working, screen and print copies. Check font permissions, excluded editions, overflow and accessible reading order.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| la03 | Refine | GR29 | Flow an article across six pages. Jump directly to an overset frame and verify that no text disappears. |
| la06 | Refine | WP07 | Repeat a table header across columns. Resize a cell style and locate overflow after reflow. |
| la07 | Refine | WP20 | Combine chapter files, synchronise styles and renumber chapters while retaining an independent page sequence. |
| la08 | Refine | WP11 | Insert a chapter. Regenerate a linked contents page and resolve every changed page reference. |
| la09 | Refine | WP19 | Merge 500 synthetic cards with variable photos. Identify missing images and long names before producing any output. |
| la13 | Refine | GR32, GR35 | Package the publication, selected linked assets and permitted fonts only. Report individual exclusions and test reopening elsewhere. |
| la18 | Refine | GR29 | Align text across columns on a common baseline grid. Check figure and footnote positions after reflow. |
| la19 | Refine | GR30 | Apply a character style to matching article numbers. Preview exceptions and undo the batch as a unit. |
| la21 | Refine | GR33 | Arrange sidebars and figures in semantic reading order without changing physical page layout. |
| la22 | Add | D06 | Preserve the supplied legacy `.pub` file. Check a readable print copy and extracted text separately. Identify missing editable frames and unsupported inputs. |
| la23 | Refine | WP12 | Move text between frames and change footnotes into endnotes. Check references, sequence and breaks across columns and pages. |
| la24 | Add | GR29 | Generate teacher and learner editions from one conditional source. Check pagination independently and verify solutions are absent from learner output. |

## Reader

FR-A04 · D06 · R74

Reopen with an independent reader and inspect structure and extracted content. Never execute embedded files or silently remove protection.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| pd02 | Refine | PD01 | Read table headings, captions and two figure descriptions in order at enlarged text size. Verify focus after zoom. |
| pd14 | Refine | PD10 | Repair heading levels, table tags, language and reading order. Verify the saved structure with an independent reader. |
| pd17 | Refine | PD04 | Repair an internal bookmark after moving its destination page. Inspect attachment metadata without launching embedded files. |
| pd18 | Add | PD04 | Number multiple documents continuously with a prefix. Preserve each original and detect duplicate output names. |
| pd19 | Refine | NK11 | Search within a selected collection and jump to a page and passage. Drop results and snippets when access is revoked. |
| pd20 | Refine | PD09 | Run recognition and watermarking on copies via fl05. List failures per document and keep successful outputs distinct. |
| pd21 | Refine | PD05 | Place revision date and status on a page range. Detect overlap with existing text or form fields before saving. |
| pd22 | Refine | PD10 | Export for an older PDF reader. Report transparency and interaction losses before confirmation and compare the reopened copy. |
| pd25 | Add | PD10 | Optimise a copy toward a size limit. Preview image degradation and check searchable text, bookmarks and forms. Report an unmet limit. |
| pd26 | Refine | PD01 | Open with the correct credential. Preserve protection on save and suppress readable thumbnails after lock or failed authorisation. |

## Board

FR-U02 · FR-A13 · D02

Inspect the participant and exported views separately. Keep unrevealed work private even in thumbnails and accessible summaries.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| bo01 | Refine | NK07 | Add, group and reorder sticky notes. Move the group while preserving relative distances. |
| bo05 | Refine | NK07, 036 | Reuse an empty board template with participant slots. Leave previous notes, identities and votes behind. |
| bo06 | Refine | NK07 | Lock the background independently of movable notes. Identify the authorised unlock role and reject unauthorised changes. |
| bo07 | Refine | NK06 | Collapse and move a mind-map branch. Expand it with all descendants and connections retained. |
| bo08 | Refine | NK07 | Create an ordered frame tour. Export one frame and verify that surrounding board content is absent. |
| bo10 | Add | NK07 | Keep contributions private until an agreed reveal. Test early access from another participant and cancellation before reveal. |
| bo11 | Refine | NK07 | Enforce a time limit and vote cap. Exclude ineligible cards and reject repeated or late votes. |
| bo12 | Refine | NK07, XC06 | Supply an ordered list of cards and relationships alongside the board printout. Verify the route without vision. |
| bo13 | Add | NK07 | Allow participants to follow a facilitator to a frame. Restore individual navigation on exit or disconnection. |
| bo14 | Refine | EM08 | Turn selected cards into tasks. Preserve origin and ownership across a board change without duplicating tasks. |
| bo15 | Refine | PR09 | Add a table of editable values. Transfer an explicit snapshot to Slides and verify later board edits do not propagate. |
| bo16 | Refine | NK06 | Model decisions and parallel steps in responsibility lanes. Move a phase without disconnecting or obscuring labels. |

## Cut

FR-A07 · D05

Measure frame positions and sound alignment after independent decode. Retain the source timeline on interruption and check private tracks.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| vi03 | Refine | VI04 | Set in, out and chapter markers. Trim a clip and verify that a source marker stays with its frame. |
| vi05 | Refine | VI02 | Compare insertion, overwrite and ripple deletion. Verify downstream timing and unchanged locked tracks. |
| vi08 | Refine | VI04, D05 | Align separate sound using timecode and a clap. Measure initial offset and drift after one hour against the source time base. |
| vi10 | Add | VI02 | Reuse a nested sequence twice, propagate one change and detach one occurrence for independent editing. |
| vi11 | Refine | VI06 | Keyframe position, scale, opacity and effect strength. Check intermediate frames and unchanged source bytes. |
| vi14 | Add | VI02 | Preview which frames a transcript edit would remove. Keep a reversible cut and support manual editing without transcription. |
| vi20 | Add | VI04 | Ramp speed and freeze a frame. Check recalculated timeline length and the chosen audio treatment at each transition. |
| vi21 | Refine | VI04 | Build a selection list from a long take. Insert all ranges in the chosen order and verify each boundary. |
| vi22 | Refine | VI08 | Follow a moving subject with a local grade. Correct a temporarily obscured mask using the tracker from mo08. |
| vi23 | Refine · Choice | EM11, VI07 | Edit a shared scene and independent cuts concurrently. Expose conflicting changes and recover an earlier cut without erasing others. |
| vi26 | Refine | 022, R63 | Combine one chosen window with camera and sound tracks. Exclude private windows and stop the affected capture on revocation. |
| vi27 | Add | VI11 | Search a local transcript and seek to the matching frame. Export chapters separately and preserve timing after text corrections. |
| vi28 | Refine | VI13 | Key a chosen screen colour. Refine fine edges and spill and check matte stability over consecutive frames. |
| vi29 | Add | VI02 | Propose cut points from a flattened video. Remove a false cut caused by a flash without discarding frames. |
| vi30 | Add | VI07 | Reserve one of two linked projects for editing. Recover a stale reservation after interruption without blocking the other edit. |
| vi31 | Add | VI20 | Rearrange musical sections to fit a shorter sequence. Listen to each join and restore the original ending. |

## Sound

FR-A06 · D05

Compare timing and levels with known signals. Keep alternate takes local and stop capture promptly when permission ends.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| au10 | Refine | AU11 | Repair hum or a click, compare the affected interval with the source and flag remaining damage. |
| au11 | Refine | AU09 | Test a stereo and mono fold-down with a known phase reversal. Compare peak and average levels for one interval. |
| au13 | Add | AU10 | Follow a changing tempo and shorten music. Check duration and pitch against reference tones and listen to the transitions. |
| au22 | Refine | AU03 | Assemble bars or phrases from alternate takes. Preserve unused takes and listen to each crossfade for clicks. |
| au24 | Add | AU03 | Launch three loops on the next bar, switch scenes and record the performance as editable tracks. |
| au25 | Add | AU10 | Anchor an unmetered performance. Correct one early beat without moving adjacent anchors and restore original timing. |

## Motion

FR-A07 · D05

Inspect rendered frames independently. Keep temporary guides out of delivered images and run expressions without ambient file or network rights.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| mo03 | Refine | VI06 | Vary acceleration, deceleration, hold and spatial path independently. Inspect the result frame by frame. |
| mo07 | Refine | VI13 | Isolate a moving subject from a local recording. Correct difficult edges on selected frames and inspect neighbouring frames. |
| mo08 | Refine | VI13 | Attach a title to a moving point. Recover tracking after occlusion and adjust motion blur and stabilisation. |
| mo09 | Refine | VI12 | Bind a number, bar and colour to one control. Identify cyclic expressions without losing the composition or running arbitrary code. |
| mo12 | Refine | VI12 | Publish a Cut template exposing only title, colour and duration. Verify that other properties remain protected. |
| mo14 | Refine | VI10, VI13 | Export a sequence or supported video with alpha. Compare edge colours on light and dark backgrounds in a second editor. |
| mo15 | Refine | VI15 | Draw using translucent adjacent poses. Preserve held poses after a frame-rate change and omit guides from render. |
| mo16 | Refine | VI15 | Edit one reusable symbol. Start its instances at different frames of the same cycle and check repeat boundaries. |
| mo17 | Add | VI18 | Export a sprite sheet with coordinates. Reconstruct the sequence and verify dimensions and stable pivots. |
| mo18 | Refine | VI16 | Recover camera motion from chosen footage. Attach a virtual title to a fixed plane and check perspective across frames. |

## Objects

FR-A13 · D02

Reopen the scene with a missing linked asset. Check units, original geometry and reproducibility without fetching external resources.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| td01 | Refine | TD02 | Set rotation, scale, position and pivot numerically. Verify unit conversions and reset defaults independently. |
| td04 | Refine | TD01 | Reorder mirror, array, cut and subdivision modifiers. Disable each and verify unchanged base geometry. |
| td13 | Add | TD09 | Simulate a falling object and collision. Cache the selected result and reproduce its timing on a subsequent render. |
| td19 | Refine | TD04, TD14 | Replace a linked model across scenes. Preserve local overrides and recover from a missing source using the original reference. |

## Sites

FR-A05 · FR-A13 · D02

Preview in isolation with network off. Test the exported tree in a clean location before any authorised publication. Keep private drafts outside the tree.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| si01 | Add | GR16 | Set a cover and reorder gallery items. Exclude hidden images even by direct access to files in the exported folder. |
| si03 | Add | D02 | Move a site with styles and images. Resolve relative paths and report dependencies outside the approved project. |
| si04 | Add | D02 | Edit the same element in source and preview. Preserve its identity through reordering and avoid unrelated rewrites. |
| si05 | Add | D02 | Complete HTML and CSS, locate an overriding declaration and verify the computed result at a custom width. |
| si06 | Add | D02 | Update navigation and footer from one template without replacing page-specific editable content. |
| si07 | Add | D02 | Rename a page and check menus, anchors, back navigation and missing files across the project. |
| si08 | Refine | DB02 | Connect labels and errors to fields. Exercise incomplete submissions against local fixtures with no external transmission. |
| si09 | Refine | XC06 | Verify enlargement, language, focus order and image descriptions on exported pages in a second browser. |
| si10 | Refine | GR36 | Insert a reusable HTML fragment with variable placeholders. Check the resulting structure and literal treatment of supplied text. |
| si11 | Add | D02 | Open a published copy offline in an empty directory. Find missing assets and reject references to private machine paths. |
| si12 | Add · Choice | D02 | Preview a destination diff and publish only selected files. Recover the previous complete edition after a partial transfer. |
| si13 | Add | D02 | Check HTML, CSS and browser script syntax (ECMA-262) without running project scripts. Navigate from a diagnostic to its source line. |
| si14 | Add | D02 | Use cd12 to select only the relevant pages and assets for version control. Exclude machine preferences and credentials. |
| si15 | Refine | GR32 | Find pages that reference an image or style. Replace one resource and preview unused files before any removal. |
| si16 | Refine | R64 | Export selected projects as a portable portfolio through si01 and si11. Exclude private work and require neither social account nor hosting. |

## Photo Library

FR-A03 · FR-O07 · R64

Move a collection and revoke a source. Inspect previews, exports and search for removed location and identity information.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| li02 | Refine · Choice | 296, R64 | Capture from an authorised tethered camera into a chosen collection with visible device status. Verify unplug and refusal. |
| li03 | Refine | GR16 | Combine favourites, ratings and colour labels. Reject a photo without deleting it and restore its previous classification. |
| li05 | Add | GR16 | Stack a burst, change its cover and unstack it. Preserve per-photo metadata and source identities. |
| li07 | Refine | GR16, GR17 | Nest keywords, synonyms and translations. Export only terms selected for publication, including parent terms. |
| li08 | Refine | 029, GR16 | Save a combined date, lens, rating and text filter. Explain empty results without exposing inaccessible sources. |
| li10 | Refine | GR16, GR15 | Transfer selected photos to Develop. Retain the versions from dv04 without duplicating original files. |
| li13 | Refine | GR32, GR16 | Browse offline previews. Relink a moved folder with dv15 checks and verify that no duplicate catalogue entries appear. |
| li14 | Refine | R34 | Recover the catalogue and originals from an independent disk. Verify references, collections and variants without the original disk. |
| li15 | Refine | GR18, GR38 | Produce previews and print files for a selection. Check names, profiles and chosen metadata separately for each output. |
| li16 | Refine | 027, 214 | Rename by date and sequence. Resolve collisions and undo partial work while retaining catalogue links. |
| li17 | Add | R74 | Export a paginated contact sheet with selected captions. Exclude rejected images and private keywords from PDF content and metadata. |
| li18 | Refine | 357, 058 | View capture positions locally and correct a misplaced photo. Verify the shared copy has no location, including embedded previews. |
| li19 | Add | GR29 | Create a book or slideshow from an ordered selection. Propagate a later correction only to the selected edition via x44. |
| li20 | Add · Choice | GR16 | Group people only after separate local opt-in. Correct a false match and delete derived data without deleting photos or enabling identification for login. |
| li21 | Refine | GR17, GR32 | Track source and permitted uses for acquired and original media. Replace a preview only in chosen dependent projects. |

## Code

FR-A02 · FR-K02 · R26

Use the developer profile. Open untrusted files inertly. Keep build, test, debug and extension grants distinct from permission to read source.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| cd01 | Refine | FR-A02, 202 | Edit several files in a folder. Restore positions against confirmed file revisions and warn when content changed outside the editor. |
| cd02 | Add | R26 | Search two projects with separate settings. Keep roots, output paths and grants distinct, including identically named files. |
| cd03 | Refine | WP28 | Preview a cross-file pattern replacement against saved versions. Exclude individual changes and reject stale edits. |
| cd04 | Add | FR-A02 | Edit matching selections together. Save a reusable snippet with ordered fields and navigate the placeholders by keyboard. |
| cd05 | Add | R26 | Complete symbols with type and documentation from the local project. Work offline without running project hooks on open. |
| cd06 | Add | R26 | Navigate from a use to its definition and callers. Return to the original edit location after crossing files. |
| cd07 | Add | R26 | Preview a symbol rename by file. Exclude comments on request and undo the operation consistently across the selection. |
| cd08 | Refine | FR-A02 | Preserve encoding, line separators, final newline and local formatting rules. Report any lossy conversion before writing. |
| cd09 | Add | R26 | Open a diagnostic at the correct line. Bind build results to tested source and flag an earlier success after edits. |
| cd10 | Add | R26 | Run one test, a group and the suite. Navigate to a failure, rerun it and identify which revision the coverage describes. |
| cd11 | Add | R26 | In an authorised local debug session, stop on a condition and inspect thread-specific frames and variables without logging their values. |
| cd12 | Add | R26 | Select individual change hunks, change branches with unfinished work and compare both sides of a merge conflict without discarding changes. |
| cd13 | Refine | 190 | Switch between editor and terminal in the same project. Running tests must leave a partially typed command intact. |
| cd14 | Refine · Choice | S2.D14.L2, TASK-APP-RIGHTS | Inspect a language extension's origin and requested access. Disable it and reopen the project without loading it. |
| cd15 | Refine | TASK-APP-RIGHTS | Read an unfamiliar project without launching build steps, scripts or suggested extensions. Inspect effective grants by project. |
| cd17 | Refine | XC03, XC04 | Change theme, bindings and formatter per project. Keep personal settings outside shared sources by default. |
| cd18 | Add | R26 | Combine prose, runnable cells and results. Mark dependent output stale after an edit and never execute cells on open. |
| cd19 | Refine | XC06 | Navigate warnings, edits and test results by keyboard and screen reader. Convey failure and location without colour. |
| cd20 | Add | R26 | Step two explicitly authorised local test processes with independent stop conditions. Refuse an unrelated process. |
| cd21 | Refine · Choice | 176, 191 | Transfer only chosen themes, bindings and extension references. Exclude history, private paths and grants. Recheck extensions on arrival. |
| cd22 | Refine | S2.D10.L3, FR-O03 | Restore a pre-commit revision of one file. Compare before replacement and verify expiry of temporary history. |
| cd23 | Add | R26 | Preview a rendered `.md` document alongside its source, follow a heading and edit a local image. Keep scripts inert and external resources blocked by default. |

## Terminal

FR-U01 · FR-K02 · R26

Use the developer profile. Separate profiles, grants and environment. Test cancellation, secret exclusion and status across real local processes.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| tr03 | Refine | 190 | Search backwards through bounded scrollback. Keep selection stable as new output arrives and signal eviction. |
| tr04 | Refine | 190 | Replay one command. Exclude private arguments from persisted history and suggestions, including after switching profiles. |
| tr05 | Add | 190 | Preview multiline paste before execution. Insert a selected path containing spaces as one literal argument. |
| tr06 | Refine | R68 | Check wide characters, combining marks, emoji, cursor alignment and selection after resizing. |
| tr07 | Refine | XC06 | Select contrast, font and cursor per profile. Distinguish prompt from output without colour. |
| tr08 | Reuse | XC04, 010 | Use the shared command search and keybinding conflict test with the active terminal profile. |
| tr09 | Refine | 190 | Run a real local interactive process. Verify resize notification, input and prompt recovery after exit. |
| tr10 | Add | 190 | Preserve quotes, empty arguments and non-ASCII paths. Do not copy private environment values across sessions. |
| tr11 | Add | 190 | Pipe three processes and report standard output, errors and exit status separately for each stage. |
| tr12 | Refine | 190 | Stop or pause one foreground process while an independent job continues. Explain pending work on close. |
| tr13 | Refine | 190 | Reuse cd13 to follow a diagnostic into the correct file and line in the correct project without restarting the shell. |
| tr15 | Refine | 190, 202 | Restore chosen tabs, panes and directories. Skip missing profiles with an explanation and never replay commands implicitly. |
| tr16 | Add | 190 | Jump between command boundaries. Copy only one result without its prompt or unrelated output. |
| tr17 | Refine | 190, 017 | Open a pane from an approved project folder. Use tr05 argument handling and execute no folder contents automatically. |
| tr18 | Add | 190 | Expand an alias for inspection and show parameter help without execution or network access. |

## Puppet

FR-A07 · D05

Reopen a rig with one missing input. Check manual controls without camera access and exclude raw tracking data from exports.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| pu03 | Refine | VI15 | Separate fixed and flexible regions. Bend an arm without distorting the remaining artwork. |
| pu04 | Refine | VI15 | Duplicate a pose, adjust one joint and retrieve the saved variant without changing its source. |
| pu05 | Refine | VI15, XC04 | Bind a gesture to a key. Switch poses and identify a conflicting binding before saving. |
| pu06 | Refine | VI15 | Display one hand or eye state per group. Restore the default on trigger release or focus loss. |
| pu07 | Add · Choice | VI15 | Calibrate selected camera tracking with visible status. On revocation stop capture, clear tracking data and retain manual pose control. |
| pu08 | Add | VI15 | Map mouth shapes to a local audio clip. Correct one position without retiming unrelated speech. |
| pu09 | Add | VI15 | Change speed and direction mid-walk. Verify step timing and secondary motion of attached artwork. |
| pu10 | Refine | VI15 | Replace only a voice or head-motion take. Preserve earlier takes and exact timing of untouched tracks. |
| pu11 | Refine | VI15 | Switch control between two characters. Verify separate tracks, inactive character state and previously recorded movement. |
| pu12 | Add · Choice | VI15 | Send only the selected scene to one approved output. Stop delivery immediately on revocation and check for buffered frames. |
| pu13 | Refine | VI15, VI18 | Transfer a reusable character and a transparent scene to Motion. Verify editable controls and alpha via mo14. |
| pu14 | Refine | TD10, VI15 | Move a hand target with a chosen elbow direction. Keep the feet planted and flag unreachable targets. |
| pu15 | Refine | VI15 | Sequence hand-drawn expressions. Verify timed stopping and looping with the playback rules from mo15. |
| pu16 | Refine | VI15 | Move character and set together. Reframe the view and undo one camera movement without retaking the performance. |

## Convert

FR-O06 · FR-A07 · R71

Decode each output, including failed retries. Prevent silent overwrite and remove incomplete derivatives without deleting inputs.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| qu02 | Refine | VI19 | Recover a queue after restart. Revalidate each source revision and grant. Pause changed jobs instead of silently resuming. |
| qu04 | Refine | VI17 | Produce a master and preview for distinct destinations. Retry only the failed output without overwriting the successful one. |
| qu05 | Refine · Choice | VI19, 185 | Monitor only a selected folder. Wait for complete input and reuse fl05 to prevent output feedback. |
| qu06 | Refine | VI17 | Select a time range and crop. Preview and verify aspect ratio for padding, stretching and cropping. |
| qu07 | Refine | VI17 | Compare fixed and variable bit rates, keyframe intervals, frame rates and field order using a decoded output sample. |
| qu09 | Refine | AU15, AU17 | Convert sample rate, format, channels and target level. Verify duration and channel order against a known signal. |
| qu10 | Refine | VI11 | Compare sidecar, embedded and burnt-in captions. Identify lost styles and languages before encoding. |
| qu11 | Add | VI10 | Add visible timecode only to a review copy. Check corresponding master frames for unintended marks. |
| qu12 | Refine | VI10 | Keep permitted creator credits and deterministic names. Exclude private fields and paths from public derivatives. |
| qu13 | Refine | VI05 | Generate a lightweight proxy with matching timecode. Relink it to the full-resolution original and check frame identity. |
| qu14 | Refine | VI19, R71 | Limit concurrent jobs and expose per-output progress. Recover safely from full storage or device loss. |
| qu15 | Add | VI17 | Share a conversion preset stripped of paths and grants. Detect unsupported formats on the receiving device before starting. |

## Spectrum

FR-L01 · FR-L02 · FR-L03

Run only when opted in. Prove inference has no network access. Remove the model or revoke context mid-job and check cancellation and local disposal.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| ge02 | Refine · Choice | 322, FR-L01 | Show local availability, memory requirements and supported output. Refuse unsupported jobs without substituting a model. |
| ge03 | Refine | 322 | Change one parameter and compare variants. Separate working inputs from the selected output and persist only by choice. |
| ge04 | Add | 322 | Use a chosen composition reference. Vary and remove its influence without extending access to the surrounding collection. |
| ge05 | Add | 322 | Vary the strength of a permitted style reference independently of subject content. Remove the reference and its derived state. |
| ge06 | Refine | 322 | Compare portrait and landscape with identical inputs. Preview perspective and out-of-frame regions. |
| ge07 | Add | 322 | Insert an element inside a selected mask. Verify untouched source pixels outside the mask on a lossless fixture. |
| ge08 | Add | 322 | Remove a selected object and preview the reconstructed background. Undo that change alone. |
| ge09 | Add | 322 | Extend a canvas for a cover. Preserve the original image as a separately editable layer. |
| ge10 | Add | 322 | Edit one attribute of a variant from a description. Compare beside the source and retain earlier working revisions. |
| ge11 | Refine | 322 | Save a series only on request, mark favourites and remove associated inputs and derivatives on request. |
| ge12 | Refine | GR36 | Transfer a chosen variant to Stage or Layers. Identify editable and rendered content and disclose the generated contribution. |
| ge13 | Refine | GR17 | Show the provenance included on export. Identify generated regions and omit private prompts, references and local paths. |
| ge14 | Add | 322 | Produce editable vector paths locally. Open in Draw and change a colour and one group independently. |
| ge15 | Add · Choice | FR-L02 | Offer local text-to-video as a distinct option. Disclose resource requirements, cancel mid-run and remove incomplete output. |
| ge16 | Add · Choice | FR-L02 | Generate a sound effect of specified duration for a scene. Require a separate choice for local voice input and discard it after use. |
| ge17 | Add · Choice | FR-L02 | Produce two local 30-second musical variants with deliberate endings. Transfer only chosen material and provenance to Sound. |
| ge18 | Add · Choice | 055, FR-L02 | Create an editable translation and timecodes for a chosen clip. Keep music and original speech separate. No voice imitation without specific consent. |

## Prototype

FR-U05 · FR-A13 · D02

Exercise keyboard, focus, reduced motion and offline reopening. Keep test variables and private design notes out of shared copies.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| pr04 | Refine | UX04 | Combine enabled, selected, loading and error states. Expose invalid combinations before publication. |
| pr09 | Refine | UX05 | Record dialog entry and return routes. Restore keyboard focus to the invoker after dismissal. |
| pr10 | Refine | UX03 | Keep the toolbar fixed while content scrolls. Restore the correct scroll position after returning. |
| pr11 | Refine | UX05 | Compare immediate and animated state changes. Verify identical interaction and focus with reduced motion. |
| pr12 | Refine | UX05 | Route valid, invalid and empty inputs using a local variable. Clear test data between independent runs. |
| pr15 | Refine | UX12 | Export screens and editable structure. Reopen offline without an associated service and report any lost interactions. |
| pr19 | Refine · Choice | S2.D14.L2, TASK-APP-RIGHTS | Give an extension only selected screens. Preview the diff, reject changes and check unchanged unselected components. |
| pr21 | Add | UX05 | Embed a working prototype in Slides. Reset to the initial state and exclude private notes and unshared screens from the audience copy. |

## Stage

FR-A13 · D02

Use the same model and material identities as Objects. Compare all variants with camera and lighting references and preserve missing-link state.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| st01 | Refine | TD15 | Import model parts, units and textures. Identify invalid or missing references without silently following external links. |
| st02 | Refine | TD04 | Name and group objects, lock the background and isolate one part. Restore the previous selection and visibility. |
| st03 | Refine | TD02 | Use td01 to position, rotate and resize a product at a known scale relative to the set. |
| st04 | Refine | TD02 | Snap an object to a shelf. Check contact against the surface and prevent penetration after resizing. |
| st05 | Refine | TD06 | Override material on one face without modifying other instances of a shared material. |
| st06 | Add | TD08 | Match horizon, projection, scale and lighting to a chosen background photograph and check alignment at two depths. |
| st07 | Refine | TD08 | Rotate environment lighting. Compare reflections and shadows under two recorded setups. |
| st08 | Refine | TD08 | Set colour, strength and softness on multiple lights. Save and restore lighting independently of geometry. |
| st09 | Refine | TD08 | Preserve camera positions, lenses and depth of field. Retain a different output crop per view. |
| st10 | Refine | TD11 | Compare quick preview and final render. Disclose residual noise and effects omitted from the preview. |
| st11 | Refine | TD11, VI19 | Use qu02 to render two angles and three material variants. Verify six distinct outputs and transparent backgrounds. |
| st13 | Refine | TD05, TD13 | Project a label on curved packaging. Correct distortion and retain the original artwork independently. |
| st14 | Refine | TD12 | Adjust a primitive's dimensions and curvature. Preserve the material and label mapping from st13. |
| st15 | Refine | TD09 | Render a turntable at chosen duration and frame rate. Verify the loop boundary and shadows without a duplicate endpoint. |
| st16 | Refine | TD15 | Import an existing spatial export. List retained objects, transforms and interactions and preserve a readable fallback for losses. |

## Fonts

FR-S03 · R68 · R72

Test per-user activation, fallback and portability offline. No background font lookup, automatic licence assumption or silent installation.

| ID | Work | Reference | Observable result |
|---|---|---|---|
| ft01 | Refine | GR35 | Compare families at equal size on the same accented text and digits. Disclose substitution. |
| ft06 | Refine | WP04, GR22 | Set supported weight, width and optical size axes. Check limits and reopen exact values. |
| ft08 | Refine | GR35 | Disable and reactivate a family. Notify open documents of the change and avoid silently committing fallback typography. |
| ft09 | Refine | R68 | Report missing glyphs for a chosen language. Compare fallback for symbols, numbers and diacritics after export. |
| ft10 | Add · Choice | GR35 | Package only selected permitted styles for a site. Test local fallback without external requests on open. |
| ft11 | Refine | GR35, GR32 | Inventory required variants and distinguish local use, embedding and redistribution. Flag unknown rights and withhold unverified files. |
| ft12 | Refine | GR35, 057, 176 | Transfer collections and preferences. Match existing fonts on the destination without installing or activating missing families. |
| ft13 | Refine | GR35 | Record origin and permitted use per family. Locate dependent projects when availability changes and reuse ft11 for output. |
| ft14 | Add | GR35 | Print selected family specimens at several sizes with special characters. Compare printed coverage to ft09. |
| ft15 | Refine | 057 | Restore the system set. Retain disabled user fonts separately so the reset is reversible. |

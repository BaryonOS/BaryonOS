# U06 study privacy procedure — draft

**Date:** 2 December 2026. **Status: DRAFT**, not approved by the project owner. This
procedure implements protocol §8 and owner decisions §12.4–§12.5 of
[U06-USABILITY-PROTOCOL.md](../U06-USABILITY-PROTOCOL.md) and
[ADR-U-OWNER-20261127](../../DECISIONS.md), consistent with
[LOCAL-PRIVACY-CONTRACT.md](../../LOCAL-PRIVACY-CONTRACT.md). It applies to the pilot and to
every counted round. It does not assert compliance with any law; the applicable
requirements are checked by the project owner before recruitment (§6).

## 1. Roles

- **Project owner:** arranges participants and the observer, holds the raw records and
  the pseudonym key, records the analysis-complete date and carries out deletion.
- **Observer:** a designated human arranged by the project owner. Takes notes, runs the
  session script and hands all raw records to the owner's storage on the session day.
- **AI agents:** prepare materials and process only committed, aggregated data. They
  receive no raw record, no pseudonym key, no consent form and no recording.

## 2. Data collected (minimum set)

| Item | Collected | Where it lives |
|---|---|---|
| Name and signature | Consent form only | Paper or local file, stored apart from the notes |
| Contact detail for invitation | Only as long as needed for scheduling | Owner's local records; deleted with the raw data |
| Observer notes, timings, assists, errors, comprehension answers | Yes, under pseudonym | Local raw records |
| SEQ and SUS answers | Yes, under pseudonym, on paper or an offline local form | Local raw records |
| QMP screendumps of the VM display | Optional, only with the consent item ticked | Local raw records |
| Host-window recording of the VM window | Only with the separate consent item ticked; default off | Local raw records |
| Assistive configuration (for example keyboard only, larger scale) | Only the configuration | Local raw records |
| Camera image, microphone or audio, face, diagnosis or medical information | **Never** | — |

Participants type only study-provided text. No personal document, account or password is
entered into the VM (protocol §8).

## 3. Storage and pseudonym key

1. Raw records are stored only on an owner-controlled local disk outside the repository,
   in one study directory per round. The location is never inside a git checkout, a
   synchronised folder (for example OneDrive, iCloud Drive, Dropbox or Google Drive) or a
   shared network drive.
2. Each participant receives a pseudonym (`P01`, `P02`, … per round; pilot `X01`, `X02`, …
   so pilot and counted records cannot be confused).
3. The **pseudonym key** (pseudonym ↔ name and contact detail) is one file or one paper
   sheet, stored apart from the notes. Only the project owner and the observer have
   access. It is never committed, never sent by e-mail or chat, never uploaded, and never
   given to an AI agent.
4. Because the key exists, pseudonymised notes remain personal data (protocol §8) and are
   never committed.
5. Signed consent forms are stored with the key, not with the notes.
6. Screendumps and recordings are named by pseudonym and session date only.

## 4. Retention and deletion

1. When the analysis of a round is complete, the project owner records the
   **analysis-complete date** in the local study log and, as a date only, in the round's
   evidence README.
2. The deletion deadline is that date plus **at most 90 days** (§12.4). The owner sets a
   local reminder for it.
3. On or before the deadline, the owner deletes, for that round: observer notes,
   questionnaire answers, screendumps, recordings, the pseudonym key and contact details.
   Paper is shredded. Files are deleted and removed from any trash or recycle bin; any
   local backup copy is deleted too.
4. The owner records "raw data deleted on <date>" in the local study log and in the
   evidence README. No participant detail is written in either record.
5. OPEN (owner decision): whether signed consent forms are kept after the deadline as a
   record of consent, and for how long. Until decided, they follow step 3.

### Withdrawal and deletion on request

- A participant may stop at any time without a reason. The session ends at once.
- On a deletion request, the owner looks up the pseudonym in the key and deletes every raw
  record of that pseudonym within a short period. The request itself needs no reason.
- If the request comes before the aggregates are computed, the participant is excluded
  from the analysis, and the deviations log records "one participant withdrawn" without a
  pseudonym or reason.
- Aggregated results already committed contain no participant field (protocol §5) and are
  not linked to a person; they cannot be changed per participant. The consent text states
  this.

## 5. What may be committed

Only the committed §5 format of the protocol (no participant field, counts and paraphrased
observations), per-task aggregates, the SUS summary, the frozen preregistration and the
deviations log. Before any commit:

- quotes are paraphrased and checked for identifying content;
- no screendump or recording frame is committed unless it shows only study-provided text
  and has been checked by the owner;
- `python3 -B tools/privacy_diff_scan.py --base <merge-base>` passes on the change.

## 6. Checklist before recruitment

Each item is checked and dated by the project owner. An unchecked item blocks recruitment.
Items are things to verify; none is asserted here.

- [ ] Applicable privacy requirements identified (for example whether and how the EU
      General Data Protection Regulation applies to this study) and the legal basis for
      processing decided.
- [ ] Whether an ethics or research review is needed decided and, if so, obtained.
- [ ] Consent texts ([TOESTEMMING.md](TOESTEMMING.md) and [CONSENT-EN.md](CONSENT-EN.md))
      approved and identical in content; contact placeholders filled in on the printed
      copy only.
- [ ] Each participant can receive the form in a language they understand (README,
      "Consent language"); any further translation checked and approved before use.
- [ ] Observer designated, briefed on this procedure and the session script.
- [ ] Local storage location chosen, outside any repository and any synchronised or shared
      folder; disk or volume encryption status recorded.
- [ ] Access to the pseudonym key limited to owner and observer.
- [ ] Screendump and optional recording tools confirmed to write only to the local study
      directory and to capture only the VM window; no camera or microphone device enabled
      in those tools.
- [ ] Study image confirmed unmodified (no added logging, analytics or event reporting;
      protocol §8) and its network setting recorded.
- [ ] Questionnaires prepared on paper or as an offline local form; no third-party survey
      platform, tracking link or public advertisement (protocol §7).
- [ ] Recruitment by direct invitation only; participants are adults and not system
      administrators or BaryonOS contributors (protocol §7).
- [ ] No compensation offered and no new cost incurred without separate approval (§12.8).
- [ ] Retention reminder process in place (§4 above).
- [ ] Validated Dutch SUS source confirmed and its item wording frozen (README, open item 1).

## 7. Incidents

If raw data is stored, sent or committed outside this procedure, the owner stops the
round, removes the data where possible, records the incident in the local study log and
decides on further steps. A committed leak is handled as a privacy finding under the
publication rules; the matched value is never repeated in an issue or pull request.

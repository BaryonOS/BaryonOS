# U06 pilot plan — draft

**Date:** 2 December 2026. **Status: DRAFT**, not approved by the project owner. No pilot
session has been held. This plan follows protocol §10 step 3 of
[U06-USABILITY-PROTOCOL.md](../U06-USABILITY-PROTOCOL.md) and owner decision §12.3
([ADR-U-OWNER-20261127](../../DECISIONS.md)): a pilot of about five participants before
the first formal round of 12–16 participants.

## 1. Purpose and status of pilot data

The pilot runs **before the preregistration freeze** and is **not counted** toward U06.
Its purpose is to:

- check the session script, task wording, order and timing (45–60 minutes);
- confirm the pilot-derived keys that protocol §10 step 4 freezes: the CT01 Materiaal
  status text, the CT04 non-overlap end state with "Ordenen" at 1280 × 720, the CT10 start
  state with both app windows minimised, and the CT12 powered-off end state;
- confirm at runtime each CT07–CT09 and CT12 route that the pre-freeze source inspection
  (§10 step 2) found, and record the testability decision for each;
- obtain the pilot expert median time per task that the §6 time budget refers to;
- try out the consent conversation, the Dutch SUS administration and the privacy
  procedure ([PRIVACY-PROCEDURE.md](PRIVACY-PROCEDURE.md)) end to end.

Pilot results are not reported as U06 results and are never pooled with counted rounds.

OPEN (owner): protocol §10 step 3 describes a pilot of "one or two people", while §12.3 and
the ADR set about five. This plan follows the later owner decision (about five) and keeps
the binding constraints of step 3 and step 4: the pilot runs on the candidate bundle, the
bundle is not rebuilt between pilot and freeze, and the pilot-derived keys are frozen
before the first counted session. The protocol text is not changed here.

## 2. Preconditions

1. Owner approval of this kit, the consent text and the privacy procedure.
2. Every item of the pre-recruitment checklist ([PRIVACY-PROCEDURE.md](PRIVACY-PROCEDURE.md)
   §6) checked and dated.
3. Pre-freeze checks of protocol §10 step 2 done on the candidate bundle: source
   fingerprint of a clean checkout of `source_commit` equals the manifest's
   `source_sha256` (§1), shell routes re-audited, start page confirmed.
4. One reference profile recorded before the first pilot session (§12.7). OPEN: no
   interactive KVM profile exists on `main` yet (README, open item 2). The accelerator
   used is recorded per session; results from different accelerators are never mixed.
5. Validated Dutch SUS source confirmed and its item wording fixed (README, open item 1).
6. Observer designated by the project owner.

## 3. Participants

- About five adults, invited directly by the project owner; inclusion as protocol §7
  (weekly users of Windows, macOS or Linux; not system administrators; not BaryonOS
  contributors). Sessions are held in Dutch (§12.6).
- Proposal: at least one pilot participant uses the keyboard-only or larger-scale
  configuration, to try the accessibility-subgroup session flow. Only the configuration
  is recorded.
- Proposal: pilot participants do not take part in the formal round, so that familiarity
  with the tasks does not bias counted results.
- Participation is voluntary and unpaid (§12.8). The same consent text
  ([TOESTEMMING.md](TOESTEMMING.md) or [CONSENT-EN.md](CONSENT-EN.md), in a language the
  participant understands) is used as in the formal round.
- In addition, one pilot expert (a person familiar with the system) runs the tasks on the
  same host and accelerator to provide the §6 time-budget baseline. The expert's data is
  kept separate from participant data.

## 4. Session outline

| Step | Content | Minutes (estimate) |
|---|---|---|
| 1 | Welcome, purpose, consent form (separate recording choice, default no) | 5–10 |
| 2 | Start state set and recorded by the observer on the frozen candidate bundle | 2 |
| 3 | Tasks in a fixed order, CT05 last (§10 step 5): CT01, CT02, CT03, CT04, CT06, CT10, CT11, the conditional CT07–CT09 and CT12 where their route exists, then CT05; SEQ after each task; one comprehension question per task | 25–35 |
| 4 | Dutch SUS | 5 |
| 5 | Short debrief: what was unclear in the tasks, questions or instructions | 5 |

The observer records per task: completion (unaided, assisted, failed), time, errors,
assist level, decisions/prompts and the answer to the comprehension question (§3).
Findings use the §5 record format; the working copy stays local.

## 5. Outputs

- **Local only:** all raw records, under the privacy procedure.
- **For the preregistration (committed at freeze):** the pilot-derived keys, the
  testability decision per conditional task, any corrected task wording, the session
  timing, the expert median times, and a short list of script changes with reasons.
  No participant data.
- **Pilot findings** about the product may be filed as ordinary issues, marked as pilot
  observations; they are not U06 evidence.

## 6. Exit criteria (pilot to freeze)

- The full script ran at least once without the observer improvising instructions.
- Every pilot-derived key is confirmed or the affected task is reclassified (for example
  CT04 requires dragging, or CT12 becomes NOT YET TESTABLE).
- Sessions fit within 60 minutes.
- No privacy-procedure step failed; any failure is fixed and re-tried before the freeze.
- If the bundle had to be rebuilt, the pilot is repeated on the new candidate bundle
  (§10 step 3).

## 7. Roles and evidence limits

- The project owner arranges the participants, the pilot expert and the observer.
- AI agents prepare materials only. AI-agent review of screenshots, scripts or this plan
  never replaces a human user test, and no AI output counts as a pilot or U06 result.
- A pilot of about five people supports script and key validation only; it supports no
  usability claim and no statistical generalisation (protocol §11).

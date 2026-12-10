# U06 study kit — draft

**Date:** 2 December 2026. **Status: DRAFT.** This kit prepares the first U06 study
under [ADR-U-OWNER-20261127](../../DECISIONS.md) and the binding protocol
[U06-USABILITY-PROTOCOL.md](../U06-USABILITY-PROTOCOL.md) (§6–§12). It is not approved
by the project owner, no session has been held, no participant has been recruited and
no result exists. U06 remains **open**; this kit changes no criterion and no score.

## Contents

| File | Purpose | Language |
|---|---|---|
| [TOESTEMMING.md](TOESTEMMING.md) | Participant information and consent form (protocol §7, §12.4–§12.5) | Dutch (participant-facing, plain language at about B1 level) |
| [CONSENT-EN.md](CONSENT-EN.md) | The same form in English: reviewer reference and participant form | English (participant-facing, plain language) |
| [PRIVACY-PROCEDURE.md](PRIVACY-PROCEDURE.md) | Local raw-data handling, pseudonym key, retention and deletion, and the checklist to complete before recruitment (protocol §8, §12.4) | English |
| [PILOT-PLAN.md](PILOT-PLAN.md) | Pilot of about five participants before the preregistration freeze (protocol §10 step 3, §12.3) | English |

The Dutch consent form is the only Dutch file in this kit, because the first round is
held in Dutch (protocol §12.6). Everything else follows the English documentation rule.

## Consent language

BaryonOS is meant for users worldwide, with Europe as the primary audience. Every
participant therefore receives the information and consent form in a language they
understand *[owner decision, 2 December 2026]*:

- Two versions exist: Dutch ([TOESTEMMING.md](TOESTEMMING.md)) and English
  ([CONSENT-EN.md](CONSENT-EN.md)). They carry the same content and the same consent
  items; a change to one is made in the other in the same commit.
- The participant chooses the version before the session; the observer records the
  language next to the pseudonym. Consent is valid only on a form in a language the
  participant states they understand.
- A participant who understands neither version is not enrolled until a translation
  exists that has been checked against the English version by a fluent reader and
  approved like the other versions. A translation made during the session, oral or
  written, does not replace the form.
- The questionnaires follow the same rule: a session uses a SUS version validated in
  the session language (protocol §12.6; see "Dutch SUS source" below for Dutch).
- Language check: `TOESTEMMING.md` is exempt from the English-docs check
  (`tools/check_english_docs.py`, `EXCLUDED_FILES`) by its exact path only; every other
  check still applies to it. A further localised form needs its own exact-path entry,
  authorised by G (owner decision, 2 December 2026).

## Dutch SUS source

OPEN: validated Dutch SUS source to be confirmed.

Protocol §12.6 requires a validated Dutch SUS. One published candidate was found:

| Candidate | What was verified | What was not verified |
|---|---|---|
| Ensink, C. J., Keijsers, N. L. W., & Groen, B. E. Translation and validation of the System Usability Scale to a Dutch version: D-SUS. *Disability and Rehabilitation*, 46(2), 395–400 (issue January 2024; published online 27 December 2022). <https://doi.org/10.1080/09638288.2022.2160837> (PMID 36573399) | Title, authors, journal, volume, issue, pages, DOI and abstract, checked on 2 December 2026 against the PubMed record and OpenAlex (W4312212020). The abstract reports translation per WHO recommendations, n = 54, Cronbach's alpha 0.74, test-retest PCC 0.75, repeatability coefficient 18.4 and construct validity against D-QUEST (PCC 0.49); trial register ID NL9169 | The full text was not read (publisher page returned HTTP 403). The exact Dutch item wording, the scoring instructions and the terms for reusing the items are therefore unverified |
| Registry entry NL-OMON27796 (onderzoekmetmensen.nl), found by web search | Only that the entry exists and describes a rehabilitation-care study with test-retest reliability and construct validity outcomes | Whether it is the same project as the D-SUS paper (the paper cites NL9169) is not confirmed |

Points for the project owner before the freeze:

- The D-SUS was validated with rehabilitation technologies, not with a desktop
  operating system. Whether that validation is sufficient for this study is an owner
  decision.
- The reported repeatability coefficient (18.4 points) is large relative to the gap
  between the floor of 68 and the target of 75–80; the protocol's use of the mean SUS
  (§6) rather than individual scores is consistent with that.
- No Dutch SUS item is written in this kit. The items are copied only from the
  published source after the full text and reuse terms have been checked, and the exact
  wording is then frozen in the preregistration.
- The protocol's SUS interpretation references (Brooke, 1996; Bangor et al., 2008;
  Lewis, 2018) concern the English SUS. Comparing D-SUS means with the floor of 68 and
  the target of 75–80 assumes comparable scaling; the D-SUS paper's position on that is
  unverified.

## Reference profile

OPEN: no recorded reference profile for interactive participant sessions exists on `main`.

Protocol §12.7 asks for one reproducible, recorded reference profile, preferably
hardware-accelerated (for example Linux/KVM). The nearest recorded profile on `main` is
the frozen KVM cell table in
[r02-u02-protocol-20261202/PROTOCOL.md §3](../../verification/r02-u02-protocol-20261202/PROTOCOL.md)
(`NOS_QEMU_ACCEL=kvm`, `NOS_QEMU_MACHINE=pc-q35-8.2`, 1280 × 720 and 1920 × 1080, per-run
host record). It cannot serve as the U06 profile without an owner decision, because:

- it uses the automatic probe build `native-window-session-probe` with scripted input,
  not the interactive `native-window-session` bundle that protocol §1 requires;
- its runner, [`tools/run_window_session.py`](../../../tools/run_window_session.py),
  starts QEMU with `-display none`, so a participant cannot see or operate the session;
- it is itself a frozen preregistration, not evidence.

The only interactive launcher found on `main` is the Windows script
[`tools/windows-qemu/Start-NieuwOS.ps1`](../../../tools/windows-qemu/Start-NieuwOS.ps1)
(SDL display; WHPX where available, otherwise TCG). A Linux/KVM interactive launch of the
packaged bundle, with its cells recorded before the pilot, is still to be defined.

## Open items

1. Validated Dutch SUS: full text, item wording, reuse terms and domain fit (above).
2. Interactive KVM reference profile for participant sessions (above).
3. Pilot size: protocol §10 step 3 (one or two people) against §12.3 and the ADR (about
   five); see [PILOT-PLAN.md](PILOT-PLAN.md).
4. Legal basis, applicability of privacy rules and any ethics review: owner checks before
   recruitment ([PRIVACY-PROCEDURE.md](PRIVACY-PROCEDURE.md) §6). This kit asserts no
   legal compliance.
5. Contact details and the name of the responsible person in the consent text are
   placeholders, filled in only on the printed copy, never in the repository.
6. Whether signed consent forms are kept beyond the 90-day raw-data limit as a record of
   consent: owner decision ([PRIVACY-PROCEDURE.md](PRIVACY-PROCEDURE.md) §4).
7. Observer: designated and arranged by the project owner (ADR-U-OWNER-20261127).

## Inconsistencies found in the protocol (not edited here)

- The header still says **Status: PROPOSAL** and that gate `U06-T1` stays blocked until
  owner approval, while §12 and the ADR record the owner's approval of a first study.
- §6 still labels the column "Proposed value" and says a higher SUS target "can be set",
  while the same section records acceptance and a 75–80 target.
- §7 still names participant numbers, consent text and compensation as owner questions;
  §12.3, §12.4 and §12.8 answer them.
- §8 says raw records are deleted "at the retention date agreed by the owner"; §12.4 sets
  it to at most 90 days after the analysis is complete.
- §9 names `tools/run_window_session.py` as the Linux runner for the study profile, while
  §4 (CT12) states correctly that this runner drives QEMU headless with scripted input and
  offers no participant session.
- §10 step 3 describes a pilot with one or two people; §12.3 and the ADR set about five.
- §12.7 prefers Linux/KVM, while §1 defines testable bundles through the Windows packager
  and §9 documents only the Windows launcher as an interactive route.
- §8 and §5 use optional QMP screendumps (`screen_ref`) that §7's consent list does not
  name; the consent text in this kit names them explicitly.

## Evidence limits

- This kit is preparation. It proves no usability, no consent, no privacy compliance and
  no runtime route.
- AI-agent drafting or review of this kit is not a user test and not a privacy or legal
  review. AI-agent reviews never replace human user tests (ADR-U-OWNER-20261127).
- Any U06 finding or claim cites human sessions only, recorded under the frozen
  preregistration in a new `docs/verification/u06-usability-<YYYYMMDD>/` directory
  (protocol §10).

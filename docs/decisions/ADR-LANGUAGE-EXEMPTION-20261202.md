# ADR-LANGUAGE-EXEMPTION-20261202 — Exact-path exemptions from the English documentation check

**Status:** accepted. This ADR records the project owner's decision of
2 December 2026, about 17:05Z, given in the UI/UX specialist chat for the U06
study kit. G records it under ADR-GOVERNANCE-AUTONOMY-20261127, item 6.

**Context:** active repository documentation is English (AGENTS.md), enforced by
`tools/check_english_docs.py`. Participant-facing study material, such as a
consent form, must be available in a language the participant understands. That
is a localisation, not repository documentation.

**Decision:**

1. The first exemption is `docs/implementation/u06-study-kit/TOESTEMMING.md`,
   for the English documentation check only. G authorises it; it lands in the
   U06 study-kit pull request itself.
2. A further language exemption needs no new owner approval when G approves it
   and it meets all of these conditions:
   - one exact file path: no wildcard, prefix or directory;
   - it exempts only the English documentation check; every privacy, security,
     quality and other CI check still applies to the file;
   - the file is participant- or user-facing localised material, not
     repository documentation.
3. An exemption is never widened afterwards to a prefix or directory.

**Rollback:** remove the path from the exclusions in
`tools/check_english_docs.py` in a reviewed pull request, or a newer owner
decision.

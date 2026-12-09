# J-10 targeted XChaCha20-Poly1305 patent screen

- Goal: screen the selected image's keyring AEAD technique against identifiable US, EP and Netherlands patent publications and record claim-level dispositions.
- Invariant: a search hit or its absence is not a freedom-to-operate opinion; distinguish source/profile reachability, actual binary inclusion, claim language and territorial status.
- Write set: `docs/legal/j10-patents-xchacha.md`, this new verification directory, `docs/handoffs/J/CURRENT.md`, and `docs/progress/assessments/2026-12-04-j10-patents-xchacha.json`.
- Acceptance commands: exact source/archive hash and code-path inspection; primary publication and RFC comparison; `python3 -B tools/progress.py --check`; `git diff --check`; privacy scan after commit.
- Evidence limit: this is a targeted screen of one risky technique and selected patent hits. It does not search every classification or jurisdiction, establish current register status, prove every crate was linked into the published image, or replace a professional claims analysis.

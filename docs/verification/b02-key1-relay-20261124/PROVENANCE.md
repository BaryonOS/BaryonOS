# PROVENANCE — sanitised copy of `b02-key1-relay-20261124`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and B's ruling, refinement and
amendment on the same issue. The original bytes remain in the repository history at `e80f424413bbb70bef48c966209664a5d4f51a5d`.

## Classification

- Hash-bound inside the group only (B amendment of 2 December 2026, conditions a-e): every binder is
  inside the group and was recomputed to a fixpoint (`sha256sum -c` exit 0); no file outside the group
  records the original SHA-256 or git blob id of a changed file (full-hash search, case-insensitive);
  nothing is signed; no accepted criterion cites the group.
- Regeneration is not used: the runs were made on a local development machine that
  ADR-HW-PRIVACY-ISOLATION-20261202 excludes from new evidence runs, and no criterion depends on them.

## What changed

- Local account paths: the account's home directory became `<home>`; the GitHub user name inside a local
  directory name became `<user>`. No other byte, line or field changed (token-level check: every removed
  token is a local path or an original hash, every added token a placeholder or a sanitised hash; line
  counts unchanged).
- Dependent SHA-256 values: every value equal to the original hash of a changed file was replaced by its
  sanitised hash, repeated until stable.

Command (redaction function R, identical rules to `docs/verification/gui-idle-20261102/sanitise_paths.py`):
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/b02-key1-relay-20261124 e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (8)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-relay/result.json` | paths | `51ab04f468ffd95eb12cfd19e87ae5a37e3ea89a174fdf3abce816662b6186ef` | `9fe4898be4059b75191914c3be369cb6c72a5196a0187c4fa6a8e5c30ef65417` |
| `1-relay-not-committed/result.json` | paths | `481ea8c755ac2c1f3cad32d259b56bd57754c8041ea8dbec4878017649e33b51` | `8f9bda70ef59bab5faa507d0770d5cdb29dd28756a335d60212cd5c184bf370e` |
| `2-relay-timeout/result.json` | paths | `78e0e73ccd4c6d928610a617ac0acdad2230610531f05f112ecf8fea63b80869` | `216b5fe928261f2c8ad0952cef9dcc531459392114727315b95cbf612a346feb` |
| `3-red-relay-leak/result.json` | paths | `0307b7e6dbc26d6b68989aa680e3a7a7fc31e56850e7d8d29002f999a7316a18` | `b7f4fad4ddb9c04adf7c30a7c8001c087c12fb528a2571f6ccbc66146fa1cb7a` |
| `5-gate/system-gate.json` | paths | `f4eed2c153f0a3894e6ed3413313ce5a90f2f2e72dfefdecaf3af220049180b5` | `2eb129ad5f04dc524470cf4228be53b8048898db92765bb60a9185fe463c270c` |
| `6-b01/keyring-gate.json` | paths | `0c67f8464225834f1e43d4032a7c8f2e4c0390e44800f47dcb382b32d5eda8ef` | `531b016e2436ce241c90b99fcf4a653c0ad6fa4209a5f8c831aafc6b7c833f1b` |
| `7-regression-normal/result.json` | paths | `c32ba76a589394ede2c8759a05c1cfde70c01a50aec3648dbfbb90bf6614ed1f` | `fbc811539c9bfc4e434b0ae395aa514f853720082de4a8c61614acf5123a961b` |
| `SHA256SUMS` | re-hashed binder | `8a5242f678aad1bb55100ebd77fac7f636cbe72bd5dd64e00fa96fc2e6a03d4e` | `fa76e51a3e56d6a076a563b5f518318eb8dd6e9af2d5c7a4b4f856d06b30380a` |

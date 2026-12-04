# PROVENANCE — sanitised copy of `b01-requester-crash-20261123`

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
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/b01-requester-crash-20261123 e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (9)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `626d2634087f251a604ab6618d3c6ffc5e5605d8b35e6d16e0e9a80ebf26a2cf` | `e7942b0d69cb53868d17a4797f0806879759315b9e9741ea5492d32cef250406` |
| `1-no-device/result.json` | paths | `a861b8426cff654ff7fc3e213eb6c3b137e98da75fce2545fcb014741bf665ac` | `50089e78feaa5414d590c2b6de4f74470c7642e1f2eb23865e732522e6034375` |
| `2-stuck/result.json` | paths | `6028d2d4ef66305d3e41f3e080d631b36e5e9f0cb8805845fb8ea4c42588cb9c` | `376d5d5f2fad7efcb2f867a942c06ca6e92db127acaad16fbf8979e9b3000c5a` |
| `3-timeout/result.json` | paths | `9312ac263fe413eb0af5246c7471caee8a0073ad9dc84a36263ac2a531e48091` | `43607582aaaaa0986d1af69d0f807fc45e82cb8a9c0e2c67bd63bbcdcd689a43` |
| `4-restart/result.json` | paths | `3600f6db1fdd2e934ebe521af94067b4f6a23fa89132bc0e93b2a026df801d81` | `308f03c9a924e91324647ec2584c28a25a0488fe9998a3de5867f5a7e96966f1` |
| `5-requester-crash/result.json` | paths | `213af7b9c5506b58c9600b96b398b393121f5580ff4f350e21cbc539fa16d14f` | `019dba933dbb3c66370d80db1eca0cec49587c82fb1ecc5b03bac2e4f8044cb6` |
| `6-no-reset-ack/result.json` | paths | `1ff0b34261654fadcbe9fb5f4808809b734c9f4dee9fd56d617a0ce712e1664e` | `c4607c5a8c173df516f6bf0d3ed7a70a44f2b74bc66870a73f1460f0c844e689` |
| `SHA256SUMS` | re-hashed binder | `d298ab866f7a007b4d5c227d5f6c5cfa1dc52247177951413ea1701d6bae64f5` | `6bc7df507a51bf2ac0a404442e8e889735f23cbfb29ba549b620753137c7a053` |
| `keyring-gate.json` | paths | `9b74c54e0d0c1b9fd940c4c2b787602af3803981f9928ecdc96165167bbb2973` | `42e3fa073172437d82a2579dec01310866b9d119e206fca4c781b83bfde324fd` |

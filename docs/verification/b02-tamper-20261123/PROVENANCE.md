# PROVENANCE — sanitised copy of `b02-tamper-20261123`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and B's ruling, refinement and
amendment on the same issue. The original bytes remain in the repository history at `e80f424413bbb70bef48c966209664a5d4f51a5d`.

## Classification

- Hash-bound inside the group only (B amendment of 2 December 2026, conditions a-e): every binder is
  inside the group and was recomputed to a fixpoint (`sha256sum -c` passes for every changed file;
  the nine `*/serial.txt` entries already fail on main at `e80f4244`, where the committed blobs do not
  match the manifest; this change leaves those files and entries untouched); no file outside the group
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
`SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I docs/verification/b-privacy-sanitise-20261202/sanitise_paths.py docs/verification/b02-tamper-20261123 e80f424413bbb70bef48c966209664a5d4f51a5d`.
The two values are supplied privately and appear nowhere in the repository. Re-running R on the original
blobs at `e80f424413bbb70bef48c966209664a5d4f51a5d` reproduces the sanitised files byte for byte. `provenance.json` is the machine-readable
form of this record.

## Files (14)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `0-normal/result.json` | paths | `94c251a7286d37b340a48081ee1ab19cf07d52849c72d72ba6bb04878cd8570d` | `ce0f2e015e28fc6a7fe0c3f5f8411f729ea599918b8e5335e624474f51068b6f` |
| `1-cold-keystate/result.json` | paths | `e6b76bb43b6ad93df4d762a41deb25f2d71c8cce6c3016053723631e45224780` | `fb921103c671e18aab89391b75764606c5fc5e5d3ae6046574253f7929a23410` |
| `2-cold-record-tag/result.json` | paths | `f8d5171faedc97cf56e117d3888c1270397be584dd2d01bcb64a85815082f9e3` | `f9da57df138b6071b5367c055a6ba27cc294c103d4333128a3c561109cff9eec` |
| `3-cold-swapped-blocks/result.json` | paths | `0d44a52ae5da053e35d71c1ecd55ac222386c17ed2673b780057b954deed5340` | `2c2c6c9b3df3652b78827bcb8752205bf2b52e6840a2e16c52c27cb3d1faf7f1` |
| `4-cold-withheld-secret/result.json` | paths | `0c28bc318c579c578024204ff48dcd2d315ea451f0c437ddfe1531697ad78745` | `50d8c7847c9ff67626c3006401c0bd0db0c75489ab7d7a42d729675f86a13899` |
| `5-control-wrong-case/result.json` | paths | `f7edba4cc6d7f1f9fc050f1907979b98140715df513886d782ce4c018a709b15` | `eb38a036d999bcb4dbf90efe81857a9bc801f02c5a9af7f22c1e0e1cb0ad1dbc` |
| `6-recover/result.json` | paths | `b5bb0423b121d33eede60e56ab2baeedab4d30a23a1a49e8e47ca9ceba039723` | `c81e0a4d83e621eac019601c8bcd189c8b7f1f9171dcf1dc89c76e27b19f6a31` |
| `7-gate-normal/result.json` | paths | `a984e7af5631833f332ecc69d0b610702eac97c3aafaf7d8f4b0891bfc4f8151` | `cf9f9b17550db68ec86ccf03fc92447dac8014e8a5d716e93750e2ab197e6cf8` |
| `8-gate-recover/result.json` | paths | `4a460732a78a9f4dca30804471699e043849fa5ae7a427c3925bc640aa2bc9f0` | `0dab13fc862df0452cb36e7d95af962e48a123c0ca39f5fd26afd10f3ceef1ef` |
| `SHA256SUMS` | re-hashed binder | `a54e9b1ed820a003a3490e65f4bbb383d77386213745c3d538df06fb1fd29f81` | `cfd0f4c0647e2f744ced675de71ae6a13e24f76c696348a2976868b9265525a2` |
| `host/1.stderr.txt` | paths | `2e2900607de01a9297a3082e70bf500042adc1485cccf5463e6301b855100986` | `304c802fbefb7af9ae54b257494db8e58d4107295ef8f4bba138a8b7609e0a2d` |
| `runs.json` | paths | `449ab6512d4588b3d7f6e5524f230a20a6fbb2fbb130d872d9e645e32b60a296` | `16ed857d8ebd27be30f4a4e33f97b21ad9bf576e715b04727cc1d5c31a7b5bee` |
| `steps.tsv` | paths | `7abdd469e87dda38bbd314d091171879aaa005481b8d4fe710323baba55ce409` | `4c6e6b9b670db9248ca1bd44c3290be4e12726504b83b3790b7d81b7fc036b7b` |
| `system-gate.json` | paths | `2e006ca490e4e09419a7e4bc9a548753280856a52fd27eddb4017d134ec9805b` | `c26a4f8e576e7a87ebe5127d0e6387afcd82557922f9d383ff2415a5ec11e5b8` |

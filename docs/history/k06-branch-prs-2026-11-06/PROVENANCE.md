# PROVENANCE — sanitised copy of `docs/history/k06-branch-prs-2026-11-06`

**Sanitised copy, not the original.** On 3 December 2026 this evidence group was sanitised in place under
the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and the
in-place exception of ADR-SANITISATION-PROCEDURE-20261202, following K's batch 2a plan
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7354051356), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7375355275)
and the guard's sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain
in the repository history at base commit `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`; the group is byte-identical on `main`
from that commit through `05c282d3baf6cc6c59963bfcfa1f668ba5283e79`, the commit this branch was cut from.

## Classification

- Binders inside the group: `verification/k06-f8-swapgs/red/SHA256SUMS` binds `gs-user-result.json` and was
  re-hashed (1 entry); check it in its directory with `sha256sum -c SHA256SUMS`. The other nine
  `SHA256SUMS` files bind no changed file and are unchanged. Two of them list repository-root paths of the
  time; they verify from their directory with, for example,
  `sed 's#docs/verification/k06-5d2a-ring3-smp/##' SHA256SUMS | sha256sum -c -`.
- `disposition.json` records the git blob IDs of all 11 changed files as they were on the branch-PR heads,
  which remain in git history. It is a dated statement about those heads, not a manifest of the current
  tree, so it stays byte-identical (B's answer Q2). The old → new blob IDs are in the table below.
- References outside the group: five issue274 inventories dated 18 November 2026 (`coverage.json` and `collector.json` under `docs/verification/issue274-*-20261118/`) record the git blob IDs of the nine `k06-steps` files changed here
  and of the archive `README.md` at their own commits. They are dated historical records under lesson 4 of
  the ADR and keep the original values. Verification route:
  `git rev-parse 14b7a2f1:docs/history/k06-branch-prs-2026-11-06/<file>` equals the recorded blob ID. A search of `main` for the full
  SHA-256 and the git blob ID of every changed file found nothing else.
- No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- Not signed. Regeneration is not possible: this is an archive of branch pull requests of November 2026.

## What changed

- Local account paths: the Linux home directory of the account became `<home>` (10, one in each of the ten
  path files). No other byte changed in those files.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a changed file was replaced by its final hash, repeated until stable; a self-check before any write fails the run unless every binder entry holds the final hash and no earlier hash remains. No other byte changed.
- Not changed, by decision: the public GitHub user name on its own in GitHub URLs. Under the project-owner decision of 2 December 2026 (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346119685) and B's answer Q4 the bare public handle is not a finding; no home path, account name or host name remains beside it.
- `README.md` is not sanitised. On 3 December 2026 line 30 received only a dated note: the byte identity it
  states holds for the originals at `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`, not for the eleven changed copies.
  No other line changed. Its original bytes (SHA-256
  `fa200b874aa4766ff8ce44eff75fb310b433677d0ba9d5dc74fd5accd0f7db8b`, git blob `a2bcf086ae986ba3c1d0e4b9192acdb0a5de56eb`)
  remain verifiable at the base commit; the new bytes have SHA-256
  `850634b451b80d11239156cd7e51bd6f63fce097a6e494bef7a82a193437fb26` and git blob `7d7a5d398b06130135ac28073550222d555567f4`.
- `docs/PROJECT-STATE.md` (lead-owned) also calls this archive byte-identical; it is not changed here.

## Tool

Tool R is `docs/verification/gui-idle-20261102/sanitise_paths.py` on `main` (git blob `1ea611420602895d76519dddaba3f90485a579c8`, reviewed on #699). It works recursively on its own
directory, so a byte-identical copy was written from that blob with `git show`, checked with
`git hash-object`, run once in this group root and removed before staging; this group holds no copy of it.
It refuses to run when `provenance.json` exists, so a rerun cannot replace this record.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I -B sanitise_paths.py <base-commit>`, run once on
the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. `provenance.json` is the machine-readable form of this record, including every binder entry with
its old and new value.

## Files (11)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `k06-steps/01-5b-2-kernel-lock-scratch.md` | paths | `19d199c7e5e29dd69485d9942f45be00db7998e0dbc9cc4cb962a565aec57676` | `b320fe96271a3fa48f11f617780ec27532cb24a8ab743b0e63adbdf89066c7d1` |
| `k06-steps/02-F3-F4-lockdep-context.md` | paths | `406b3997ad76a125945d2bca7505e6b8331727df01294c5ac17d34d34ffce423` | `a177f9c151c0fcf1e16ac328d853095c82da5616bedfdc974f74e6a02fe20c74` |
| `k06-steps/03-F5-F7-stuck-serial.md` | paths | `9b2a2814cfd939770b59a09390d4e4dd08e9bc28f4f822db64d08ce4b1a44efb` | `f476fcf99e657201b422c6e9928822bebbaf491549b3a43791e7b068396162ad` |
| `k06-steps/04-F16-F17-block-wake-kill.md` | paths | `48bfed8e1ceff9f76222e1dade566cea2521d5305e60688496a3757f1f8dbdfd` | `18764c3e64c2748baaf084f3113c1b73d6a1eba74ddf784ce164e90992955102` |
| `k06-steps/05-F19-F15-icr-quarantine.md` | paths | `36d3b0bb767cfab8b8ba0b47897bd0147932e4f7cf48c3e075232ddc6773a073` | `451c4a2f7109ecac379e897295d87ed2a7cc6fc941f3eb2c030ee612aac927a4` |
| `k06-steps/06-5c-2-bsp-timer-idle.md` | paths | `7ab70a3d9f2ab7c9cb9d88d1b0a1d0a06e07c5d3d1db518bab14fcabfe173e6e` | `62b5135c7b1fa0416d8b5b58aa68ee907fb1e1c42542b628a00315316cee8444` |
| `k06-steps/07-5e-process-shootdown.md` | paths | `c3c140441f7ccdc4e33eba3e2cba24f47b1c4da9534513e0a4207c2885e934ac` | `65616848539ca9ec96059f8de2d76cd964727ff0ebeeeb89cdabd0054c28f0d6` |
| `k06-steps/08-5d-2-ring3-on-aps.md` | paths | `f1335944546f59d3a7de213d350daecca23df29dc1bcb50b68df92efa95fdc7c` | `8067b2e09278125b7f3d731387d1c71bfb2104da292bac6b2706d9faa728abf9` |
| `k06-steps/09-5f-acceptance.md` | paths | `8f8e477ec0ffa0348282a51e4b5566ffb248e7501b1c7733a8affd91377911ba` | `543079d5e5d6c4b7dfb29fca3e93d1efc982e57d67e2846badbc0bc965d14308` |
| `verification/k06-f8-swapgs/red/SHA256SUMS` | re-hashed binder | `f48b4b2ace8a520f3a9f7775ec2c35bc16461070dc78dcd6c47bfd0f5f4a8c17` | `6f615c742031ff7537cfff3d9a5c5b5b19e4193de8391dcdbee9fbfe13f98095` |
| `verification/k06-f8-swapgs/red/gs-user-result.json` | paths | `a97eee84308119df3870b9e3b58c3a1e44ddf33ea11a40fd2d6087ac8f37ee13` | `58e0c53ada632681d4bfe6afb882ce953e1913f2a1735336682dce5a76c98644` |

## Git blob IDs (`disposition.json`)

| File | Git blob of original | Git blob of sanitised copy |
|---|---|---|
| `k06-steps/01-5b-2-kernel-lock-scratch.md` | `2ecdd6c239642667d6490240174336a2502db5ed` | `4388f331fd90c7a3f9916d88feabf529c3dbf97e` |
| `k06-steps/02-F3-F4-lockdep-context.md` | `27004cccc8aee3fb57c876c171217c7da63178ed` | `1b7338c589115f217527d92c8529cff085c11cf6` |
| `k06-steps/03-F5-F7-stuck-serial.md` | `363db84b89449afc6de21cf9d3149a9495d7dc4a` | `d61ba875a13acab01652e83e9db0500f437d8cc4` |
| `k06-steps/04-F16-F17-block-wake-kill.md` | `cda4e6cb1f0aed2cdf6bcc34506ea1cc90aa98f3` | `99e7a9876cbbfdcf7e166559bbe38f0c058cfc93` |
| `k06-steps/05-F19-F15-icr-quarantine.md` | `69dce9e568af3a1442ce075ff640914cc6f85bd7` | `af6e8fefe2d6747422b0fd2afcd18dcd08c9fbca` |
| `k06-steps/06-5c-2-bsp-timer-idle.md` | `2975dfa41835a718f1f80aee664df2f9cf57a302` | `75f43229a5e4838f267d5c1445d01fd738f23691` |
| `k06-steps/07-5e-process-shootdown.md` | `7dbcac54ff1853549af8cee3f7318a602acdbee9` | `1425405d8e7293f28d67bf8f5045465e3843ed5a` |
| `k06-steps/08-5d-2-ring3-on-aps.md` | `4849efa930a69bd81492b34562b41f7eaefbf323` | `2aecd3217d3774e2ec3ef4bee0a247356ef8b3a2` |
| `k06-steps/09-5f-acceptance.md` | `e7a6e34a0f5c8a9377c95f49dae520a009fa970e` | `7c63a35f99a6212c3f2293ea1fe9c6662b5a39d6` |
| `verification/k06-f8-swapgs/red/SHA256SUMS` | `12a18703bef4572d145e5f15f4b0a66a57178d03` | `3cbf2836bf8f634cb6a7b3d9dbd42a67b03cebb4` |
| `verification/k06-f8-swapgs/red/gs-user-result.json` | `4d23713ba9c87e6277a58654ad28791a4548591f` | `9e5b4b09ff4b7a20fb83d2233489527a4be5291b` |

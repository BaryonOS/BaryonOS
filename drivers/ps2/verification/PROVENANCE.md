# PROVENANCE — sanitised copy of `drivers/ps2/verification`

**Sanitised copy, not the original.** On 3 December 2026 this evidence group was sanitised in place under
the project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293) and the
in-place exception of ADR-SANITISATION-PROCEDURE-20261202, following K's batch 2a plan
(https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7354051356), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7375355275)
and the guard's sanitisation assignment (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7347632249). The original bytes remain
in the repository history at base commit `14b7a2f1211879a2b7d1925ac7d1ad3055bda9b8`; the group is byte-identical on `main`
from that commit through `05c282d3baf6cc6c59963bfcfa1f668ba5283e79`, the commit this branch was cut from.

## Classification

- Not bound inside the group. `SHA256SUMS` binds source files and other verification files, none of them
  changed here; check it from the repository root with `sha256sum -c drivers/ps2/verification/SHA256SUMS`. Two of its
  entries (`drivers/ps2/src/lib.rs` and `drivers/ps2/tests/controller.rs`) already fail at the base commit: the manifest dates from 30 October 2026 (`6d3bbf0a`) and those files
  changed later (`c7a61d11`); they are unchanged here.
- References outside the group: five issue274 inventories dated 18 November 2026 (`coverage.json` and `collector.json` under `docs/verification/issue274-*-20261118/`) record the git blob ID of each changed file at their own commits. They are
  dated historical records under lesson 4 of the ADR and keep the original values. Verification route:
  `git rev-parse 14b7a2f1:drivers/ps2/verification/<file>` equals the blob ID recorded there (table below). A search of
  `main` for the full SHA-256 and the git blob ID of every changed file found nothing else.
- No criterion in `docs/progress.json` cites the group, directly or through an accepted criterion's chain.
- Not signed. Regeneration was not used: the group is bound to its historical sources and run environment, so a rerun on current `main` would be new evidence, not a replacement.

## What changed

- Local account paths: the Linux home directory of the account became `<home>` (3).
- No binder inside the group records a hash of a changed file, so no hash was re-hashed. No other byte changed.

## Tool

Tool R is `docs/verification/gui-idle-20261102/sanitise_paths.py` on `main` (git blob `1ea611420602895d76519dddaba3f90485a579c8`, reviewed on #699). It works recursively on its own
directory, so a byte-identical copy was written from that blob with `git show`, checked with
`git hash-object`, run once in this group root and removed before staging; this group holds no copy of it.
It refuses to run when `provenance.json` exists, so a rerun cannot replace this record.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I -B sanitise_paths.py <base-commit>`, run once on
the unsanitised group of the base commit; the two values are supplied privately and appear nowhere in the
repository. `provenance.json` is the machine-readable form of this record, including every binder entry with
its old and new value.

## Files (2)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `controller-health.md` | paths | `0bae31275e8cbb27897814b5dc32043d0b14779b24822aee838ed4720e3c14f7` | `1b08fcdc86e26f254e16d8165bbfb0b72b185102598bdc330405b0f1f425e893` |
| `failure-recovery/README.md` | paths | `76c873d1ee8a860731b7ce634a6b876b8e80a5c14a1dd976bebcd0370f18dbb3` | `d70b8f40c0420c95d2627be84aedad9b84e878c8f4eb5a2ca3299bad635caa8c` |

## Git blob IDs

| File | Git blob of original | Git blob of sanitised copy |
|---|---|---|
| `controller-health.md` | `7ff1621f3b481cac0c0215045ee9de4c3aef2a16` | `e699b17c90254eea0b0e826b28c3056c1c7d807f` |
| `failure-recovery/README.md` | `1f662ce6fc6e5b1f4e1ef917e285895f4b78630e` | `c6daec0ab7d171482eee8e5b2560acac6f909a3f` |

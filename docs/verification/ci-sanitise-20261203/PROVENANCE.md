# CI evidence sanitisation of 3 December 2026 (redaction record)

This directory records the in-place redaction (route C1) of nine CI evidence files.
It follows the project-owner decision of 2 December 2026
([#667 issuecomment-7342729293](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293)),
B's route ruling ([issuecomment-7349586059](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7349586059))
and B's pre-review ([issuecomment-7375806165](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7375806165)).
Only local account path forms changed; no evidence result, verdict or hash binder changed.

- **Base commit:** `39d7056e2565104921db3da4971fc6f7fc0e8c4a`.
- **Rule R'':** [`sanitise_paths.py`](sanitise_paths.py), git blob `f51cc55d2596776838b033deec87fde5a6d8a229`.
  It is R' (blob `6cf51721`) plus three rules: X1 (WSL UNC form of the Linux home), X2 (`/mnt/<drive>/Users`
  form of the Windows profile) and X3 (GitHub user name in a backslash-separated path segment).
  The rule list was loaded from that blob and applied once per file to the base bytes; the tool was not run in the target directories.
- **Per file:** original and new git blob and SHA-256 are in [`redaction.json`](redaction.json).

| File (`docs/verification/…`) | R1 | R2 | R3 | R4 | X1 | X2 | X3 | Blob |
|---|---|---|---|---|---|---|---|---|
| `host-test-linker-preflight/README.md` | 1 | 0 | 0 | 0 | 0 | 0 | 0 | `9c9eba9d3c4a` → `a9de73c61907` |
| `native-test-version/windows-bundle-review.md` | 1 | 0 | 0 | 0 | 1 | 0 | 1 | `cef53c1a4434` → `0156a64ef6ee` |
| `windows-qemu-interactive-1/README.md` | 1 | 3 | 2 | 2 | 0 | 1 | 0 | `aa2332f16196` → `cd50a8d1c8b5` |
| `windows-qemu-interactive-1/build-binding.json` | 2 | 0 | 2 | 0 | 0 | 0 | 0 | `d71b5d82836c` → `7bdf8c6fe1b3` |
| `windows-qemu-interactive-1/package.json` | 1 | 2 | 1 | 0 | 0 | 1 | 0 | `3271df678830` → `ce5ec751a7a3` |
| `windows-qemu-interactive-1/windows-result-summary.json` | 2 | 1 | 2 | 0 | 0 | 0 | 0 | `ef3558ff07da` → `b12ad1b2eeca` |
| `windows-qemu-interactive-1/delivery.txt` | 0 | 2 | 0 | 0 | 0 | 0 | 0 | `5b4d89563ae8` → `4d8768b95223` |
| `windows-qemu-preview/failed-result.json` | 2 | 0 | 2 | 0 | 0 | 0 | 0 | `40f80d759d25` → `9e83e05d9b43` |
| `windows-qemu-preview/passed-result.json` | 3 | 0 | 3 | 0 | 0 | 0 | 0 | `34ea106ff0aa` → `262564083370` |

Total: 39 substitutions.

## Outside references

- **issue274 lists.** For `host-test-linker-preflight/README.md`, `native-test-version/windows-bundle-review.md` and
  `windows-qemu-interactive-1/README.md`, the five issue274 snapshot lists name the pre-sanitisation git blob under
  `protected_exclusions[].blob` only. Those lists stay unchanged; each entry verifies at the list's pinned source commit.
- **Style record.** `wetenschappelijke-schrijfstijl-20261109.json` `edited_files[54].sha256` names the pre-sanitisation
  SHA-256 of `windows-qemu-interactive-1/README.md`, which is the output of #265 (`f24cac3b`). Verify it with
  `git show 39d7056e:docs/verification/windows-qemu-interactive-1/README.md | sha256sum`. Its `base_git_blob` names the
  blob at `1d5bc01e`. The record is a dated receipt and stays unchanged.
- **Verification.** Re-run R'' on `git show 39d7056e:<path>` and compare with the file at HEAD.

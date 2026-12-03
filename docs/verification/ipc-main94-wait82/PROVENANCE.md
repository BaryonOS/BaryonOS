# PROVENANCE — sanitised copy of `ipc-main94-wait82`

**Sanitised copy, not the original.** On 2 December 2026 this evidence group was sanitised under the
project-owner decision on protected files and historical evidence (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293),
following the plan (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344592845), B's pre-review GO with conditions (https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7344643671) and B's protected-path review on the pull request
that introduced this file. The original bytes remain in the repository history at `07443c79371eb2d5b028a43840e84167c8e88114`.

## Classification

- Hash-bound inside the group: `SHA256SUMS` records the SHA-256 of files here.
- Not signed. Not cited in `docs/progress.json`, directly or through an accepted criterion's chain.
- References outside the group (search of `main` for the full original SHA-256 and git blob id of every
  changed file). None is changed here; each keeps citing the original, which stays verifiable at the
  commit above through the table below:
  - none.
- Identical-byte copies elsewhere (the 104-byte QEMU `stderr.txt` hashed in several shared summaries) are unchanged here and are independent copies, not binders.
- Regeneration was not used: every run is bound to its October 2026 source fingerprint (`source_sha256`), so a rerun on a later tree would be new evidence, not a replacement, and no criterion depends on a rerun verdict.

## What changed

- Local account paths: the Linux home directory and the Windows profile directory of the account
  became `<home>`; the GitHub user name inside a local directory name became `<user>`.
- Dependent SHA-256 values: every value equal to an earlier hash (original or intermediate) of a
  changed file was replaced by its final hash, repeated until stable; a self-check before any write
  fails the run unless every binder entry holds the final hash and no earlier hash remains. No other
  byte changed.

Command: `SANITISE_ACCOUNT=… SANITISE_GH_USER=… python3 -I sanitise_paths.py <base-commit>`, run once
on the unsanitised group of the base commit; the two values are supplied privately and appear nowhere
in the repository. The tool is identified by its git blob id `1ea611420602895d76519dddaba3f90485a579c8`: the tool reviewed on #699 and kept on `main` at `docs/verification/gui-idle-20261102/sanitise_paths.py` (landing commit `9439971750f082bde212e44d686974b0db8d2f36`). It works on its own directory, so a byte-identical copy was placed in each group root for its single run and removed afterwards; no copy is kept in this group.
It refuses to run when `provenance.json` exists. `provenance.json` is the machine-readable form of this record.

## Files (6)

| File | Reason | SHA-256 of original | SHA-256 of sanitised copy |
|---|---|---|---|
| `SHA256SUMS` | re-hashed binder | `ebed8fdca2e29e1dc2d7063c06d32cf306a05346c53873845c81428c8897718f` | `f5e59a6fbc10f51d59bbe3ab26c30b2210043e4731defc0f07850beca9546479` |
| `build-system-random-probe.stderr.txt` | paths | `850111327f97e64342b824ce52221b34079e171b1d64ab034fcf0c637c29ba01` | `c505cf0f557f6c8964b66fabfcaba5533154fb95de005a46fc7cae141c0bfcf0` |
| `ipc-wait-report.json` | paths | `047599898eb96dd78700ef087902ddfde6cebfa559385a14f19f4a58062fa68a` | `d4a198e387ef9efebe77da32d34cd42492e2018d7d433cbc0a407b7a65f11d9c` |
| `nieuw-os-security-ipc-random-raw-build-final.log` | paths | `96ef39d3d6ed1f041fe81ebbc42432b12bf95958d24b829ca634b0999003afe8` | `420881f4d534a42fe40d3898f3b65ba4caf936511e22a766d09438576b8e48d3` |
| `nieuw-os-security-ipc-wait-final.log` | paths | `3b075d88b2e0cfe6857960c9c11aaa7f31411923cbb57cfd07206a643d5ee802` | `4203bb42c5f280b958912db0e879eabc2c7fb21512ee697de8b55dde804315e7` |
| `result.json` | paths | `c117a83d67be8171ddb5e6f37e5cc9257f989b7ec7aff7ff3907eacfcd26c5df` | `5cd45d6153915b895026620c5d9047d41059f5c1fc5dcb5b1e2bc68149bc8e0c` |

## Binder entries re-hashed (5)

| Binder | Binds | Hash of | Entries | Old SHA-256 | New SHA-256 |
|---|---|---|---|---|---|
| `SHA256SUMS` | `build-system-random-probe.stderr.txt` | file | 1 | `850111327f97e64342b824ce52221b34079e171b1d64ab034fcf0c637c29ba01` | `c505cf0f557f6c8964b66fabfcaba5533154fb95de005a46fc7cae141c0bfcf0` |
| `SHA256SUMS` | `ipc-wait-report.json` | file | 1 | `047599898eb96dd78700ef087902ddfde6cebfa559385a14f19f4a58062fa68a` | `d4a198e387ef9efebe77da32d34cd42492e2018d7d433cbc0a407b7a65f11d9c` |
| `SHA256SUMS` | `nieuw-os-security-ipc-random-raw-build-final.log` | file | 1 | `96ef39d3d6ed1f041fe81ebbc42432b12bf95958d24b829ca634b0999003afe8` | `420881f4d534a42fe40d3898f3b65ba4caf936511e22a766d09438576b8e48d3` |
| `SHA256SUMS` | `nieuw-os-security-ipc-wait-final.log` | file | 1 | `3b075d88b2e0cfe6857960c9c11aaa7f31411923cbb57cfd07206a643d5ee802` | `4203bb42c5f280b958912db0e879eabc2c7fb21512ee697de8b55dde804315e7` |
| `SHA256SUMS` | `result.json` | file | 1 | `c117a83d67be8171ddb5e6f37e5cc9257f989b7ec7aff7ff3907eacfcd26c5df` | `5cd45d6153915b895026620c5d9047d41059f5c1fc5dcb5b1e2bc68149bc8e0c` |

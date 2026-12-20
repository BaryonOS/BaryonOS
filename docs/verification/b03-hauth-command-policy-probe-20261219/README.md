# B03 `HAUTH` command-policy probe (19 December 2026)

This follow-up bundle preserves the 19 December `HAUTH` policy-order rerun.
The original 9 December evidence remains unchanged in
[`b03-pcr13-revival-probe-20261209`](../b03-pcr13-revival-probe-20261209/README.md).

**This is a feasibility probe, not acceptance evidence.** It runs slice 1
("Probe") of
[B03-PCR13-REVIVAL-BOOT-PATH-BINDING.md](../../implementation/B03-PCR13-REVIVAL-BOOT-PATH-BINDING.md)
(section 6, item 1; open item O-1 in section 5) against one pinned OVMF image
and a disposable software TPM. It changes no product code, ADR, criterion or
score.

Part 2 was rerun after aligning the test index with the
design-note policy order: `PolicyAuthorize` followed by the index-fixed
`PolicyCommandCode(NV_Read)`. Part 1 and its PCR 4 evidence are unchanged.

## Baseline and tools

- Source baseline: branch `b/pcr13-revival-design`, head `701567e8`. The probe
  files were uncommitted when it ran.
- Loader A is the real loader `BOOTX64.EFI`, built by `python3 -B tools/build.py`
  in that checkout (exit status 0, default profile without `signed-boot-test`).
  The build used Rust 1.100.0, the version that `rust-toolchain.toml` and
  `tools/build.py` pin. The image is 29 696 bytes, PE32+, file SHA-256
  `0065fdf6899b18282f517e265d33db97743126f744f0e0bc9accf2c09e274625`, and
  unsigned: its Certificate Table entry is (0, 0).
- swtpm 0.10.1 (Ubuntu package `0.10.1+ds-1ubuntu3`) and libtpms
  `0.10.2-2ubuntu1`.
- QEMU 10.2.1 (`1:10.2.1+ds-1ubuntu3.4`), machine `pc-q35-10.0`, TCG,
  `-cpu qemu64`.
- OVMF: `/usr/share/OVMF/OVMF_CODE_4M.fd` with `OVMF_VARS_4M.fd`, both selected
  by `tools/common.firmware()` from the Ubuntu package `ovmf`
  `2025.11-3ubuntu7.4`. This is a newer package revision than the one in the
  25 November probe.
  - CODE SHA-256 `0d362a7daf354c9b16cf6b257f6853a3e4e10b274de414060652b33d4e8f3730`.
  - VARS template SHA-256 `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e`.
  - This is the non-secure-boot image with a template VARS store, so Secure
    Boot is not enforced.
- Python 3.14.4 and `cryptography` 46.0.5. tpm2-tools are not used.
- Raw logs, swtpm state, sockets and ESP copies were kept in the ignored
  `build/run/pcr13-probe/` directory. Only extracts and their hashes are
  committed.

## Method

### Part 1: PCR 4 prediction (O-1), `pcr4_boot.py`

Each run boots OVMF with a fresh copy of the VARS template. A fresh swtpm runs
behind `tpm-crb` with `--log level=20`. The guest has no network
(`-nic none -no-reboot`). An `isa-debug-exit` device makes the loader's failure
path end QEMU, as in `tools/run.py`. Each loader image sits as
`EFI/BOOT/BOOTX64.EFI` on its own read-only vvfat disk, attached as
`virtio-blk-pci` with an explicit `bootindex`. No kernel is supplied, so every
loader stops with `M1:FAIL:KERNEL_OPEN` (QEMU exit status 35) after the
firmware has measured it.

The script decodes every `TPM2_PCR_Extend` from the swtpm log. OVMF used no
`PCR_Event` or hash sequences. For PCR 4, the script compares each extend, in
all four active banks, with a host-side prediction:

- `EV_EFI_ACTION` "Calling EFI Application from Boot Option": the hash of the
  ASCII string without its terminating NUL.
- `EV_EFI_ACTION` "Returning from EFI Application from Boot Option": computed
  the same way.
- `EV_SEPARATOR`: the hash of `00000000`.
- `EV_EFI_BOOT_SERVICES_APPLICATION`: the Authenticode image digest of the
  loader file. The script computes this digest itself, following the PE/COFF
  rules:
  1. Hash the headers, skipping the `CheckSum` field and the Certificate Table
     data-directory entry.
  2. Hash the sections in `PointerToRawData` order.
  3. Hash any trailing data, excluding the attribute certificate table.

The final predicted value is the extend fold of the predicted sequence. The
script compares it with the fold of the observed digests.

Images:

- **A**: the built loader.
- **B**: A with one byte changed inside `.rdata` (file offset `0x6A98`,
  `'C'` → `'X'` in the string `LOADER_PANIC`).
- **B_RET**: A with the 11 bytes at its entry point (file offset `0x2F80`,
  `.text`) replaced by `movabs rax, EFI_NOT_FOUND; ret`. This image returns to
  the firmware, which then starts the next boot option.

Runs:

- **A1** and **A2**: A twice, to check determinism.
- **B**: B alone.
- **BRA**: B_RET on disk 1, then A on disk 2. This models an image that runs
  first and then lets the genuine loader start.

### Part 2: `HAUTH` read through `PolicyAuthorize`, `hauth_policy.py`

This part sends raw TPM 2.0 commands to a fresh standalone swtpm, without
QEMU. Its helpers are copied from
[b03-rel05-probe-20261125/probe.py](../b03-rel05-probe-20261125/probe.py).

**Test index.** The test `HAUTH` index uses handle `0x0100B3A0`. It has the
product attributes `ATTR_HAUTH = OWNERWRITE | POLICYREAD | WRITEALL | NO_DA`
(`0x02081002`, without `AUTHREAD` or `OWNERREAD`), 64 bytes, `nameAlg`
SHA-256, and
`authPolicy = PolicyAuthorize(name(K_hauth), empty policyRef) →
PolicyCommandCode(NV_Read)`. The probe
writes a fixed, public test pattern into it through `OWNERWRITE` with an empty
ownerAuth.

**Keys.** `K_hauth` and `K_other` are disposable ECC P-256 TEST keys,
generated in memory for each run. Their private parts are never written. The
transcript lists only their public areas and Names.

**Approvals.** An approval is a `K_hauth` ECDSA/SHA-256 signature over
`aHash = H(approvedPolicy ‖ policyRef)`, where
`approvedPolicy = PolicyPCR({SHA-256: 4, 13}, H(P4 ‖ 0³²))`.
The script computes every policy value with `hashlib`. As a self-check, the
same code reproduces the repository constant `POLICY_LOADER_READ`
(`339de543…ad82ae82`).

**One case is one simulated boot:**

1. Reboot: `TPM2_Shutdown(CLEAR)`, then swtpm `CMD_INIT` (a power cycle), then
   `TPM2_Startup(CLEAR)`. The script checks that PCR 4 and PCR 13 read zero.
2. Replay the observed PCR 4 extends from part 1 in all four banks, and read
   PCR 4 back.
3. Run the read flow:
   1. `LoadExternal` of the signer's public key into the owner hierarchy; the
      script checks the returned Name against the host-computed Name.
   2. `VerifySignature` of the approval, which returns a ticket.
   3. `StartAuthSession` for an unbound, unsalted policy session.
   4. `PolicyPCR(4, 13)` with an empty `pcrDigest`.
   5. `PolicyAuthorize`.
   6. `PolicyCommandCode(NV_Read)`.
   7. `NV_Read` with that session, using an empty nonce and an empty HMAC.

Failed sessions and loaded keys are flushed. A final `GetCapability` confirms
that no session or transient handle is left.

Each refused case is preceded by its positive twin: case (a), run by the same
function in the same TPM instance.

## Results

### Part 1: observed versus predicted PCR 4

Predicted digests, SHA-256 bank (the other three banks are in
`pcr4-events.json`):

| Event | SHA-256 digest |
|---|---|
| Calling EFI Application | `3d6772b4f84ed47595d72a2c4c5ffd15f5bb72c7507fe26f2aaee2c69d5633ba` |
| Returning from EFI Application | `7044f06303e54fa96c3fcd1a0f11047c03d209074470b1fd60460c9f007e28a6` |
| Separator | `df3f619804a92fdb4057192dc43dd748ea778adc52bc498ce80524c014b81119` |
| Authenticode(A) | `9fa4aeef0ffb114f44ed283c283c76eefc07c3e7fb74f2d3828de29064f88689` |
| Authenticode(B) | `8d50dd91fc5c28fff90e42eb51f04cd9dfea701b56a36f0da8941e94a804643f` |
| Authenticode(B_RET) | `662919f5a2a8ea74fd78f523e8a613c4a8273b4af89e4bd71423e8a4b776d1d8` |

| Run | Boot order | Observed PCR 4 extends, in order | Each extend equals its prediction (4 banks) | Final PCR 4 (SHA-256 fold) | Verdict |
|---|---|---|---|---|---|
| A1 | A | Calling, Separator, App(A) | yes | `00edee3f1bf7ba46ef9e47651beacb9fa130729497a03728923486a5f6bd0fd6` = P4(A) | PASS |
| A2 | A | Calling, Separator, App(A) | yes | `00edee3f…6bd0fd6`, identical to A1 | PASS |
| B | B | Calling, Separator, App(B) | yes | `f232f4c4670737bc297cdbf6be844b63c706a373ea22dfedc07cf425ca6fbf0b` | PASS |
| BRA | B_RET, A | Calling, Separator, App(B_RET), Returning, Calling, App(A) | yes | `b9f11c8faf2865a21e719c05352cf12204f59209fd422854d8edbe0d68819273` | PASS |

- **Prediction.** No PCR 4 extend was unpredicted. The firmware's
  boot-application digest equals the host-computed Authenticode digest of the
  file in all four banks.
- **Determinism.** A1 and A2 have identical PCR 4 sequences. Their complete
  `PCR_Extend` streams over PCRs 0–7 are also identical.
- **B_RET then A.** The BRA serial log shows that Boot0002 (B_RET) failed with
  "Not Found" and that the firmware then started Boot0003 (A).
- **Final value.** The firmware's final PCR 4 was not read during the boot. The
  observed final value is the fold of the observed extends. In part 2, a
  `PCR_Read` after replay returned the same value for A, B and BRA.

### Part 2: `HAUTH` read cases

| Case | Description | Expected | `PolicyAuthorize` | `NV_Read` | Verdict |
|---|---|---|---|---|---|
| a | A replay, PCR 13 = 0, `K_hauth` approval for A | read | `0x000` | `0x000`, pattern returned | PASS |
| b | B replay, approval for A | refused | `0x1C4` `TPM_RC_VALUE` (parameter 1) | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| c | B_RET-then-A replay, approval for A | refused | `0x1C4` `TPM_RC_VALUE` (parameter 1) | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| d | A replay plus one PCR 13 extend, approval for A | refused | `0x1C4` `TPM_RC_VALUE` (parameter 1) | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| e | A replay, approval for A signed by `K_other` (`K_other` loaded, own ticket) | refused | `0x000` | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| f1 | B replay, `approvedPolicy` altered to policy(B), A's ticket | refused | `0x4C4` `TPM_RC_VALUE` (parameter 4, ticket) | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| f2 | A replay, `policyRef` altered to `"x"`, A's ticket | refused | `0x4C4` `TPM_RC_VALUE` (parameter 4, ticket) | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| f3 | A replay, valid `K_hauth` approval with `policyRef` `"BARYON-LOADER-TEST-R1"` | refused | `0x000` | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| f4 | A replay, loader omits `PolicyCommandCode(NV_Read)` | refused | `0x000` | `0x99D` `TPM_RC_POLICY_FAIL` | PASS |
| g1 | `NV_Read` with the index password | refused | none | `0x12F` `TPM_RC_AUTH_UNAVAILABLE` | PASS |
| g2 | `NV_Read` with the owner password | refused | none | `0x149` `TPM_RC_NV_AUTHORIZATION` | PASS |

- **Positive twins.** All eight twins returned `0x000` / `0x000` together with
  the test pattern.
- **Altered signatures.** In (e), checking the `K_other` signature under
  `K_hauth` returned `0x2DB` `TPM_RC_SIGNATURE` (parameter 2). In (f1) and
  (f2), checking the altered `aHash` against the original signature returned
  `0x2DB` as well.
- **Name and policy checks.**
  - Every `LoadExternal` Name equals the host-computed Name.
  - `NV_ReadPublic` returned exactly the host-computed attributes and
    `authPolicy`.
  - In every case, the session digest after `PolicyAuthorize` and the
    define-time `PolicyCommandCode` equals the index `authPolicy` only when
    the case is expected to succeed.
- **Leaks.** No loaded session or transient object remained at the end.

## Findings

1. **O-1 holds for this image.** On this pinned OVMF image with swtpm, PCR 4
   at the loader's start is predictable from the loader file alone:
   `P4 = fold(Calling, Separator, Authenticode(loader))`. The firmware's only
   other inputs are fixed strings. The sequence was identical across two boots.
2. **Other code before or instead of A changes PCR 4.** A replaced image (B) or
   an image that runs before A (B_RET then A) yields a different PCR 4, and the
   replay refuses the read in both cases. An approval is public, so an attacker
   can always obtain a valid ticket for it. The refusal therefore rests on the
   PCR-bound `approvedPolicy`, not on the secrecy of the approval.
3. **`policyRef` naming a release conflicts with the define-time policy
   (case f3).** Design note section 3, item 2, proposes a `policyRef` that
   names the release. `PolicyAuthorize` folds `policyRef` into the session
   digest, so every approval must carry the `policyRef` that was fixed when the
   index was defined. A validly signed approval with a release-specific
   `policyRef` was refused. A release name must therefore sit inside the
   approved policy or the signed release metadata, or `policyRef` must be a
   constant.
4. **The design-note `authPolicy` shape is exercised (case f4).** The index
   fixes `PolicyAuthorize(K_hauth) ‖ PolicyCommandCode(NV_Read)`, while the
   signed approval covers the PCR policy. Omitting the command restriction
   still lets `PolicyAuthorize` succeed, but `NV_Read` returns
   `TPM_RC_POLICY_FAIL`; the signer cannot remove the index's command bound.

## Deviations from the brief

- **Toolchain.** The brief names Rust 1.90.0. The checkout pins 1.100.0
  (`rust-toolchain.toml`), and `tools/build.py` calls `cargo +1.100.0`, so the
  build used 1.100.0.
- **ESP disks.** The probe used read-only `fat:` disks on `virtio-blk-pci`
  with `bootindex`, as `tools/run.py` does, instead of `fat:rw:`:
  - The loader writes nothing.
  - A writable vvfat disk keeps a temporary overlay in the system temporary
    directory.
  - Two ordered disks were needed for the B-then-A run.
- **B-then-A.** Image B never returns to the firmware: its failure path exits
  through `isa-debug-exit`, or halts. The B-then-A run therefore uses a
  separate image, B_RET, which returns `EFI_NOT_FOUND`. B_RET differs from B.
- **Extra cases.** Cases f1–f4, g1, g2 and the leak check go beyond the brief.
  The brief's case (f) is covered by f1 (altered approval digest) and f2
  (altered `policyRef`).

## Evidence limits

- This is feasibility evidence only. No criterion is accepted, no score
  changes, and no loader code exists for this mechanism.
- One pinned OVMF build ran under TCG with Secure Boot not enforced.
  - Real firmware PCR 4 sequences vary: vendor boot managers, shim,
    additional `EV_EFI_ACTION` events, and firmware updates (O-4).
  - Loader A is unsigned, so excluding an attached attribute certificate
    table (for example a B04 signature) was not exercised against the firmware.
- swtpm is not a physical TPM. Part 2 replays digests into a standalone
  swtpm; no booted code read `HAUTH`.
- Not tested:
  - `LoadExternal`/`VerifySignature` after `HierarchyChangeAuth` has set
    ownerAuth.
  - Approval rollback (O-3).
  - Bank coverage beyond the SHA-256 policy bank.
- `K_hauth` is a disposable TEST key. It demonstrates the mechanism, not key
  secrecy. A production key is a project-owner decision (O-2) and was not
  created.
- Physical tests remain deferred (owner decision of 9 December 2026).

## Files

| File | Content |
|---|---|
| `pcr4_boot.py` | Part 1: QEMU/OVMF/swtpm boots, swtpm log decoder, Authenticode implementation and prediction |
| `hauth_policy.py` | Part 2: raw-command replay and `PolicyAuthorize` read cases |
| `test_probe.py` | Failure-path regressions for socket startup, TPM disconnect, refused PCR extends and evidence-directory restoration |
| `pcr4-events.json` | Extract: image digests, patches, PCR 4 extends per run in all banks, predicted and observed final values |
| `transcript-pcr4.txt` | Part 1 output: QEMU command, exit status, boot-manager serial lines, PCR 4 extends, checks, and SHA-256 of each raw swtpm log |
| `transcript-hauth.txt` | Part 2 output: every command and response in hex (positive twins as response codes only), checks and case table |
| `SHA256SUMS` | Hashes of the files above |

The committed transcripts remain the recorded feasibility outputs. After the
run, file-read hygiene and fail-closed guards were added without changing the
successful policy path: the scripts now bound swtpm socket startup, refuse a
TPM disconnect or failed PCR extend, and make full-stream determinism a real
check. The PCR 4 command also restores the evidence directory and records its
partial transcript as `transcript-pcr4-failed.txt` when a boot fails, without
replacing a prior successful transcript. Each invocation starts a fresh
in-memory transcript, and a failure-transcript write error cannot replace the
original probe exception. `test_probe.py` covers those failure paths. The current HAUTH
script was re-executed against the committed PCR input with exit status 0.
The current PCR 4 script also passed all four cases against a newly built loader; those
new-loader values are intentionally not substituted for the unchanged Part 1
historical input in this follow-up bundle.

The raw swtpm logs are not committed. They contain the platform authorization
value that OVMF set for each disposable TPM (`HierarchyChangeAuth` is present
in the decoded stream).

## Reproduce

Run from this directory after `python3 -B tools/build.py` at the repository
root:

```
python3 -B pcr4_boot.py ../../../build/run/pcr13-probe/p1 ../../.. ../../../build/esp/EFI/BOOT/BOOTX64.EFI
python3 -B hauth_policy.py ../../../build/run/pcr13-probe/p2 pcr4-events.json
```

Both commands exited with status 0. Each run generates new TEST keys, so key
Names, signatures, tickets and `authPolicy` differ between runs. PCR values
and response codes stay the same.

Provenance of the committed outputs:

1. `pcr4_boot.py` ran, then `hauth_policy.py` ran on the resulting
   `pcr4-events.json`.
2. One transcript label then changed: the console-line prefix, because the
   repository privacy scan read the old prefix as a serial-number field.
3. `pcr4_boot.py` ran again (four more boots). It reproduced
   `pcr4-events.json` byte for byte.

The committed `transcript-pcr4.txt` comes from that second run. The committed
`transcript-hauth.txt` comes from the unchanged input. An earlier development
run also produced the same PCR 4 values.

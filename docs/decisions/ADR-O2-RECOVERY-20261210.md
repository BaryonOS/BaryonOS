# ADR-O2-RECOVERY-20261210 — O2 recovery key and signed, epoch-bounded re-sealing

**Status:** proposed. B decides the security architecture under the project
owner's binding decision of 10 December 2026, relayed by the PR guard in
[#503 issuecomment-7581977801](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7581977801).
Owner decision 10 of the same day ([#503 issuecomment-7582382848](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7582382848))
confirms TPM 2.0 as the intended production backend; item 8 applies it.
The interfaces need a boundary GO from K (kernel), R (update and recovery
process), S (storage), U (recovery interface) and H (TPM codec). J reviews the
record only. Scope: QEMU with swtpm. No change to any physical TPM, firmware
or Secure Boot setting. This ADR is not part of the C6 candidate (see
"Execution").

It amends B's O2 binding decision
([#564 issuecomment-7581921528](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7581921528)).
Item 3 (policy) and item 5 (record) are replaced as stated below. Items 1, 2,
4, 6, 7, 8 and 10 stay in force. Item 9 stays in force as amended by
[#564 issuecomment-7582087080](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7582087080).

## Context

O2 binds the Key Service unwrap secret `U` (32 bytes) to the TPM, the trusted
boot chain (PCR 7 and PCR 13) and the user secret. A sealed object with a fixed
PCR policy has two problems. First, a legitimate change of PCR 7 (a Secure
Boot `db`/`dbx` update or a rotation of Baryon's signing certificate) locks the
user out. Second, a TPM or motherboard replacement locks the user out. The
owner requires a recovery key, automatic re-sealing to approved trust states,
fail-closed behaviour and no escrow.

## Decision

**Decision:** two protectors of `U` (TPM and recovery key). Re-sealing goes
through `PolicyAuthorize` with a device-local policy authority key that only a
holder of `U` can use. Approvals are bounded by a TPM NV epoch counter and are
given only to trust states that pass the verification of item 3. Items 1–8
set out the details.

**1. Two protectors of the same `U`.** `U` is generated once at enrolment from
KEY1 `RANDOM`. It has exactly two protectors:

- **TPM protector** (normal unlock): bound to the TPM, an approved trust state
  and the user secret.
- **Recovery protector** (recovery only): bound to a high-entropy recovery key
  `RK`, independent of the TPM, so it survives TPM or motherboard replacement.

Nothing else can produce `U`. Neither Baryon, any provider nor an
administrator holds a protector (no escrow).

**2. TPM protector: `PolicyAuthorize` with a device-local policy authority.**

- **Policy authority key (PAK).** A loadable ECC NIST P-256 signing key
  (ECDSA with SHA-256; `sign` set, `restricted` and `decrypt` clear;
  `fixedTPM | fixedParent | userWithAuth | sensitiveDataOrigin`; `noDA` set
  because its authValue has 256 bits of entropy) created under the SRK of
  item 4 of the O2 decision. It is not made persistent: `TPM2_EvictControl`
  needs ownerAuth, which the OS never holds. `O2STATE01` carries its public
  area, name and `TPM2B_PRIVATE` (wrapped under the SRK, not secret), and it
  is loaded per use like `O2SEAL02` (K condition C1). On hardware, every use
  of the PAK authValue (`Sign`, `PolicySecret`) runs in a salted session, as
  the unseal does (item 8 of the O2 decision): in a password session the
  authValue crosses the TPM bus in clear and would let a bus observer sign
  approvals. A password session is allowed only on a vTPM, labelled TEST. Its authValue is
  `HKDF-SHA256(salt = enrolment salt, IKM = U, info = "baryon-o2-pak-v1" ||
  account id u64 LE)`. Only a holder of `U` can sign. An attacker who knows
  the user secret but boots an unapproved state never obtains `U` and cannot
  approve that state.
- **Sealed object.** As in item 2 of the O2 decision (keyedHash, `fixedTPM |
  fixedParent | adminWithPolicy`, `userWithAuth` clear, `noDA` clear,
  `sensitive.data = U`). Its `authPolicy` is `PolicyAuthorize(keySign =
  PAK name, policyRef = "baryon-o2-u" || blob generation u32 LE)` followed by
  `PolicyAuthValue`. The authValue is the HKDF value of item 6 of the O2
  decision, so normal unlock still needs the user secret under
  dictionary-attack protection.
- **Approved policy.** For each approved trust state the PAK signs
  `aHash = SHA-256(approvedPolicy || policyRef)`, where `approvedPolicy` is
  `PolicyPCR(SHA-256 bank, {7, 13})` with the approved values, followed by
  `PolicyNV(epoch index, operandB = k, TPM_EO_UNSIGNED_LE)`. One approval
  exists for PCR 13 = `P_CLOSED` and one for `P_OPEN`, as in branch A and
  branch B of the O2 decision. Unseal runs `PolicyPCR`, `PolicyNV`,
  `VerifySignature`, `PolicyAuthorize`, `PolicyAuthValue` and then `Unseal`.
- **Epoch counter.** An NV counter index (`TPM_NT_COUNTER`), readable with an
  empty authValue (`AUTHREAD`) and exempt from dictionary-attack lockout
  (`NO_DA`), incremented only under the policy
  `PolicySecret(PAK) ∘ PolicyCommandCode(NV_Increment)` (`POLICYWRITE`). An
  approval bounded by `k` is valid while the counter is at most `k`.
  Incrementing the counter past `k` revokes that approval permanently. This is
  the anti-rollback mechanism: an approval for an old trust state, an old blob
  generation or a revoked configuration stops working once the counter moves
  on. It also closes residual R-O2-1 (blob rollback after a secret change)
  without the separate S7 anchor domain. An NV name covers `TPMA_NV_WRITTEN`,
  which the first `NV_Increment` sets, and reading an unwritten counter
  fails. Enrolment therefore increments once after defining the counter and
  before signing the first approval, and approvals use the written name
  (K note N1). A redefined index gets a different name and starts at the
  highest value any counter has held, so it cannot roll the epoch back; it
  can only revoke, which recovery handles.

**3. What may be approved (trust-state verification).** The PAK signs only
after all of the following checks pass. Any failure means no approval.

1. A **trust-state statement (TSS)** is present and verified. A TSS is a
   section of the signed update manifest, signed under a dedicated
   `trust-state` role of the update-core `TrustPolicy` (threshold), separate
   from the package-signing role. It lists the permitted PCR 7 variable event
   digests (`SecureBoot` = 1, `PK`, `KEK`, `db`, `dbx`), the permitted
   authority certificate digest, and the anti-rollback floor (minimum loader,
   kernel and recovery-image versions). A valid update or package signature
   alone never approves a trust state.
2. **Local prediction.** The device replays its own TCG event log for PCR 7.
   The replay must equal the current PCR 7, otherwise the log is untrusted
   (fail closed). The predicted value replaces only the variable events that
   the TSS names, using the TSS digests. Every other event is kept, so
   device-specific firmware events stay correct. For a staged variable update,
   the update payload digests must equal the TSS digests.
3. **Monotonicity.** `SecureBoot` = 1; the new `dbx` contains the current
   `dbx` (it never shrinks); the installed versions meet the floor. No
   approval exists for Secure Boot off, a shrunken `dbx` or a version below
   the floor.
4. **Possession of `U`.** This is only possible after a successful unseal in
   the current approved state plus the user secret, or in the trusted recovery
   environment after a valid `RK` (item 5).

Regular signed updates under the same `db` certificate do not change PCR 7
or PCR 13. They need no re-sealing.

**4. Power-loss-safe transition.** Domain-2 generation commits (S option A)
provide atomic multi-record writes. A transition from approved state `S_k` to
`S_k+1` runs in this order:

1. At an unlock in `S_k`, while it holds `U` and before `SUPPLY_SECRET`, the
   auth service verifies the staged TSS. It signs `A_k+1` = (`S_k+1`, counter
   at most `k+1`) and hands the record to init, which commits a generation
   that holds `A_k` and `A_k+1` (item 6). A crash before the commit leaves
   `S_k` unchanged.
2. R applies the firmware variable update only after that commit is durable.
3. The first successful unseal in `S_k+1` increments the counter to `k+1`.
   This revokes `A_k`. A later commit removes `A_k`. A crash between the
   increment and the commit leaves only a dead record, which is removed at the
   next boot.
4. If the update fails and `S_k` boots again, `A_k` still works. Abandoning
   the transition re-signs the current state as `A'_k` with bound `k+2`,
   commits `A_k` and `A'_k` in place of `A_k+1`, and then increments twice.
   The counter at `k+1` revokes `A_k`; at `k+2` it revokes `A_k+1`, whose
   bound is `k+1`. A bound of `k+1` for `A'_k` would leave `A_k+1` valid. A
   crash at any point leaves `A_k` or `A'_k` usable in `S_k`.

After every successful unseal, the auth service moves the counter up to the
highest bound among the live approvals for the booted state and the current
blob generation, then commits the removal of every approval whose bound is
below the counter. This single rule finishes step 3, step 4, a secret change
and the cleanup after a crash between an increment and its commit (host core,
`o2::transition`).

A secret change uses the same order: new blob generation, new approvals with
bound `k+1`, commit, increment, removal of the old blob. Encryption protection
is never switched off. At every point at least one approved path or the
recovery path opens `U`.

**5. Recovery key and recovery environment.**

- **`RK`.** 128 bits from KEY1 `RANDOM`, plus a 32-bit check value for typing
  errors only (the first four bytes of `SHA-256("baryon-rk-check-v1" || RK)`).
  It is shown as 32 Crockford base32 characters in 8 groups of 4, with a
  separate random 64-bit public recovery-key ID. The installer commits the
  recovery protector only after the user has re-entered the complete key. A
  mismatch commits nothing.
- **Presentation (U conditions, accepted).** `RK` is shown only on a trusted
  compositor surface: no copy button and no clipboard, excluded from capture
  (FR-A09) and from the switcher preview, and wiped after the commit. The
  public recovery-key ID is shown at installation and again in the recovery
  environment. In v1 the user writes the key on a recovery card; this step
  cannot be skipped. Re-entry uses eight group fields or one field that
  ignores separators, with Crockford normalisation; a mismatch names the
  group, locally only, so it is no oracle. Screen-reader output is available
  on demand only, through the assist broker, and is never logged. Unlock
  failure and recovery screens show visible waiting and a plain-language
  rollback refusal; NAS re-pairing is shown as the next step and never done
  automatically.
- **Recovery protector `O2RCV01`.** `key = HKDF-SHA256(salt = 32 random
  bytes, IKM = RK, info = "baryon-o2-recovery-v1" || account id u64 LE ||
  recovery-key ID)`. `U` is sealed with XChaCha20-Poly1305
  (`chacha20poly1305 =0.11.0`) under that key, with the record header as AAD.
  It is offline-checkable by design. This is acceptable only because `RK` has
  128 bits of entropy. The load-bearing rule of item 6 of the O2 decision
  (no offline verifier) applies to the low-entropy user secret and stays
  unchanged.
- **Trusted recovery environment.** This is the signed Baryon recovery image
  started by the Baryon loader. The loader extends PCR 13 with a distinct
  constant `P_RECOVERY`, which is never approved. The environment does
  nothing unless Secure Boot is enforcing and its own image verifies against
  the pinned anchors and the anti-rollback floor. In TEST profiles it runs
  with the label TEST. Only the local console accepts `RK`; there is no
  remote or network entry, and every failed attempt waits two seconds.
- **What recovery may do.** Recovery may re-approve the current PCR 7 for
  `P_CLOSED`/`P_OPEN`, only through the full check of item 3, and then move
  the counter forward. It may set a new user secret, which creates a new blob
  generation. It may re-enrol on a new TPM: a new SRK, PAK, counter, blob and
  approvals, using the same `U`. It may replace `RK`: a new protector, full
  re-entry, commit, then removal of the old protector.
- **What recovery never does.** It never approves a state only because `RK`
  was correct. It never restores an older key state or revocation list. It
  never restores NAS sessions or pairing: after a TPM or motherboard
  replacement the device identity is new, and the NAS decides about
  re-pairing. It never approves a version below the floor. When the counter
  of the same TPM is above the bound of every approval in the domain-2
  records, those records are stale (rolled back). Recovery then refuses and
  reports a rollback. A counter above the recorded epoch alone is not a
  rollback: a crash between the increment of item 4 step 3 and its commit
  leaves exactly that, with `A_k+1` still live.
- **Revoking `RK`** (suspected compromise) rotates `U`. The Key Service
  re-exports its persistent state under a new `U'`, and every protector is
  created again through the enrolment path. Copies of an old protector then
  open only a dead `U`. Bound: this holds against an attacker who reads the
  raw disk after the rotation only because the volume overwrites freed
  chunks (S-ADR #1056 item 6, scrub on free), and only on media where an
  overwrite removes the data (plain virtual disks; SSD wear levelling needs
  separate hardware evidence). Re-export keeps the existing key material:
  revocation protects keys created after the rotation, not data that was
  already exposed together with the old `RK`.

**6. Storage (S, domain 2, option A).** Records in domain 2: `O2STATE01`
(account id, PAK public area, name and `TPM2B_PRIVATE`, counter index and the
last committed epoch, blob generation, recovery-key ID, PAK salt, and the
domain-1 key-state revision `d1_revision` this protector set opens); `O2SEAL02` (the replacement for
`O2SEAL01`: SRK name, blob public and private, salt, generation);
`O2APPR01` (up to four approvals: `P_CLOSED`/`P_OPEN` × current/next, each
with its approved policy digest, policyRef and signature); `O2RCV01`. The
quota counts the current and the pending copy of each, so 8 records. Each
record is at most 1 KiB. Before UNLOCK, auth and recovery may only read.
Writes come only from the enrolment, approval, secret-change and recovery
paths.

S conditions (S-ADR [#1056](https://github.com/BaryonOS/BaryonOS/pull/1056),
accepted): domain 2 keeps no history, because the current and pending copies
already hold the previous generation. It has a reserved pool of 12 chunks (8
committed plus 4 for the copy-on-write replacements of one commit), so
`CHUNKS` grows from 64 to 76 and there is no spare record (`PER_DOMAIN = 8`).
Init is the only writer, after T5f-2; the auth service and the recovery
image hand finished records to init. Before UNLOCK, T5f-1 widens read-only to
domains 1 and 2. Every generation commit holds at most `TRANSACT_MAX = 4`
records:

| Step | Records in one domain-2 commit |
|---|---|
| Item 4, step 1 (approval of `S_k+1`) | `O2APPR01` (1) |
| Item 4, step 3 (removal of `A_k`, epoch `k+1`) | `O2APPR01`, `O2STATE01` (2) |
| Item 4, step 4 (abandoned transition) | `O2APPR01`, `O2STATE01` (2) |
| Secret change | `O2SEAL02`, `O2APPR01`, `O2STATE01` (3); the old blob is removed in a later commit (at most 2) |
| Recovery re-enrolment on a new TPM | `O2STATE01`, `O2SEAL02`, `O2APPR01` (3); `O2RCV01` unchanged |
| `RK` replacement | new `O2RCV01`, `O2STATE01` (2); the old protector is removed in a later commit (at most 2) |
| `RK` revocation (rotation of `U`) | all four records (4) |

The rotation of `U` also re-exports the domain-1 state, which is a separate
one-domain commit. The records live in two slot sets A and B without a fixed
role. The order (agreed with S, #1056 at `303d042949`) keeps one committed
protector set that opens the committed domain-1 state at every point:

1. One domain-2 commit writes the four new records, sealing `U'`, into the
   free slot set; their `O2STATE01.d1_revision` is the current domain-1
   revision `r` plus one.
2. One domain-1 COMMIT of the export under `U'` with expected revision
   `r+1`. `Stale` aborts the rotation, and the new set is deleted.
3. A PURGE of the domain-1 key-state history.
4. Promotion: one domain-2 commit of four `SUB_DELETE`s of the old set.

A resumed step 4 first runs the PURGE if the domain-1 history is not empty.
While two sets exist, the only domain-1 key-state COMMIT accepted is the
rotation's own `r+1` export (anything else: `Busy`), and a boot that finds two
sets resumes or aborts the rotation before any other domain-1 write.
Selection: with one set present, that set is current; with two, the newer set
is current only if its `d1_revision` equals the current domain-1 revision,
otherwise the older. AEAD stays the authenticity check; a failure goes to
recovery and the other set is never tried. Freed chunks are scrubbed (S-ADR
item 6).

**7. Kernel capability (K).** The kernel-composed O2 capability of the AUTH
slot gains `APPROVE` (`Sign` with the PAK over a 32-byte digest, using an
authValue derived from `U`), `EPOCH_READ` and `EPOCH_ADVANCE`. The ENROL right
additionally covers creating the PAK and defining the counter. `UNSEAL` uses
the `PolicyAuthorize` sequence of item 2. The recovery principal gets the same
capability with ENROL. No other principal gets any part of it. There is no
hierarchy change, no clear, no PCR extend and no NV write other than the
epoch increment.

K conditions ([#1060 issuecomment-7583097673](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7583097673), accepted; C2–C9 are the
acceptance criteria of the kernel side):

- **C2** Typed requests only: APPROVE → `Sign`; EPOCH_READ → counter read;
  EPOCH_ADVANCE → `PolicySecret`, `PolicyCommandCode(NV_Increment)`,
  `NV_Increment`; UNSEAL adds `PolicyNV`, `VerifySignature` and
  `PolicyAuthorize`. The principal never chooses a command code.
- **C3** `Sign` and `VerifySignature` only on a handle the same principal
  loaded from the PAK template in this boot; a digest of exactly 32 bytes,
  ECDSA with SHA-256 and a NULL `TPM_ST_CHECKHASH` ticket.
- **C4** Two fixed `Create` templates under ENROL (the sealed object and the
  PAK). The principal supplies only the authValue and the sensitive data.
- **C5** One constant epoch index in the owner range. Its definition is a
  separate typed variant with exactly `TPM_NT_COUNTER | AUTHREAD |
  POLICYWRITE | NO_DA`; the existing `NvDefineCounter` template is not
  exposed. The kernel forwards only an empty owner password, never a
  principal-supplied ownerAuth. `NO_DA` amends K's original template after H's
  swtpm 0.10.1 measurement ([#1060 issuecomment-7584021704](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7584021704)):
  during lockout, an empty-auth `NV_Read` of a `NO_DA`-clear index returns
  `TPM_RC_LOCKOUT`, and the same index with `NO_DA` stays readable. Without
  it, a lockout caused by wrong user secrets would also block the epoch read
  and every `PolicyNV`, so recovery could not run its rollback check. The
  index authValue is empty, so dictionary-attack protection adds nothing
  there. `PolicyNV` itself was not measured; that it behaves the same is an
  inference. This needs K's GO, as for the rest of C5.
- **C6** The deny list is unchanged except for the increment: no hierarchy,
  clear, dictionary-attack reset, PCR, `EvictControl`, `ObjectChangeAuth`,
  `Duplicate`, `Import` or other NV commands. No OS path extends PCR 13;
  only the loader does, including `P_RECOVERY`.
- **C7** One holder per boot: the AUTH slot in a normal boot; only the
  recovery principal, with ENROL, in the boot the loader marked with
  `P_RECOVERY`. No boot has both.
- **C8** The PAK authValue is never logged or printed, and the kernel
  zeroises command and response buffers after each transaction.
- **C9** Kernel-core negatives without TPM traffic: `Sign` on the SRK, the
  sealed object or an unloaded handle; a 31- or 33-byte digest or another
  scheme; any other NV index; every C6 command; any O2 request from a
  principal other than the boot's holder. All are refused.

**8. TPM 2.0 as the production backend (owner decision 10).** The project
owner confirmed TPM 2.0 as the intended production backend of the TPM
protector ([#503 issuecomment-7582382848](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7582382848)). This answers U20 of
B03-REL05-TRIAL-BOOT-TPM.md. The decision covers the recovery mechanism of
items 1 and 5 and the automatic re-sealing on authorized updates of items
2–4. It binds the following:

- **No software fallback.** Without a working TPM 2.0 there is no TPM
  protector and no substitute for one. `U` is never derived from the user
  secret alone, never stored under a key held outside the TPM, and never
  sealed in firmware variables, a file or a software TPM on the device. A
  TPM is unavailable when it is absent, does not complete `TPM2_Startup` and
  `TPM2_SelfTest`, reports failure mode (`TPM_RC_FAILURE`), times out at its
  interface, or returns responses that fail the codec's checks.
- **Behaviour when unavailable.** Enrolment halts before any protector is
  committed and reports that the device has no supported TPM 2.0. On an
  enrolled device, unlock returns UNAVAILABLE, counts no user failure and
  offers recovery. Recovery keeps the options of item 5: a valid `RK` in the
  trusted recovery environment re-enrols on a working TPM 2.0. It never
  creates a protector without one.
- **Hardware security conditions stay.** Secure Boot enforcing, the binding
  to PCR 7 and PCR 13, a monotonic `dbx` and version floor,
  dictionary-attack protection of the user secret, and salted sessions on
  hardware (item 8 of the O2 decision) are not relaxed for any device,
  backend or profile.
- **Session composition (H and B, 10 December).** On the vTPM path (C6 and
  swtpm evidence) the unseal and the PAK uses run in a password session
  (`PolicyPassword`, which gives the same policy digest as
  `PolicyAuthValue`), labelled TEST. This is the interim path of H's O2 codec
  ([#1070](https://github.com/BaryonOS/BaryonOS/pull/1070)). Before U13b the
  hardware path uses a real salted HMAC session. The auth service (ring 3)
  computes the command HMAC and checks the response HMAC; the kernel supplies
  cpHash, the rpHash inputs and the nonces (B01 rule 8), so the authValue
  stays in the auth service. The codec then needs a salted
  `TPM2_StartAuthSession` (tpmKey = SRK, encryptedSalt), HMAC-authorised
  command variants with a caller-supplied nonce and HMAC, and a response-HMAC
  check that returns nonceTPM and the rpHash inputs. This is final once K
  agrees the kernel–auth-service interface. A hardware profile refuses a
  password session for any use of `U`'s authValue or the PAK authValue.
- **Test scope.** Native evidence stays QEMU with swtpm. The decision permits
  no test on the project owner's physical TPM. Physical-TPM evidence needs a
  separately approved hardware package.

## Verification (QEMU and swtpm; owner item 4)

| Case | Expected |
|---|---|
| Regular signed update, same `db` certificate | PCR 7 unchanged; unlock works; no re-seal |
| `db`/`dbx` update with a valid TSS | Pre-approval, reboot, unlock in the new state; counter moves; old state then fails |
| Key revocation in `dbx` | As above; booting the revoked loader is refused by firmware; rollback of `dbx` fails closed |
| Unexpected PCR 7 change, no TSS | Policy failure → UNAVAILABLE, no user failure counted; recovery offered |
| Secure Boot disabled | No approval; recovery refuses until Secure Boot is enforcing |
| Invalid or revoked update/TSS signature | No approval; state unchanged |
| Rollback (old VARS, old blob, old approvals, old domain-2 generation) | Policy failure through the counter; recovery reports a rollback |
| Power loss after each transition step (1–4 of item 4) | One of the two states still unlocks; never neither, except through recovery |
| TPM replacement (new swtpm state) and motherboard replacement (new swtpm and VARS) | `Load` fails; recovery with `RK` re-enrols; unlock works afterwards |
| Valid, invalid (check value), wrong (AEAD) and revoked `RK` | Only a valid, current `RK` opens `U`; no oracle beyond pass/fail; 2-second delay |
| Password session for the unseal or a PAK use in a hardware (non-TEST) profile | Refused before any TPM command; on the vTPM path the evidence carries the TEST label |
| No TPM 2.0 at enrolment (no swtpm device) | Enrolment halts before any commit; no protector; no software-derived `U` |
| TPM unavailable on an enrolled device (swtpm stopped; failure-mode or malformed responses injected through the TPM trait) | UNAVAILABLE, no user failure counted, no fallback; recovery offered; re-enrolment only on a working TPM |
| Dictionary-attack lockout after wrong user secrets | Unseal fails with `TPM_RC_LOCKOUT`; the epoch read and `PolicyNV` still work (`NO_DA`), so recovery can run its rollback check |
| Abandoned transition (item 4 step 4), power loss after each step | `A_k` or `A'_k` unlocks `S_k`; after both increments `A_k+1` fails in `S_k+1` |
| Crash between the step-3 increment and its commit | Next unlock in `S_k+1` succeeds with `A_k+1`; cleanup removes `A_k`; no rollback is reported |
| Rotation of `U`, power loss after each step (1–4) | One protector set opens the committed domain-1 state; selection by `d1_revision`; no AEAD trial of the other set |
| Domain-1 key-state write other than the rotation's `r+1` export while two sets exist | `Busy`, no state change |
| Raw image read after promotion, PURGE or a secret change | Freed chunks, including the old `O2RCV01`, `O2SEAL02` and domain-1 exports, read as zeros |
| Canary | `U`, `RK` and the user secret never appear in serial output, logs or evidence |

Cases that need Secure Boot enforcing run on the B04-pinned secboot OVMF pair.
The window-session runner currently has neither SMM nor secure pflash (H, item
5 of addendum 5 of the B handoff). Until that is fixed, those cases run in a
separate runner profile or are reported as not established.

## Execution and estimated delivery

- **B:** this ADR (draft PR, 10 Dec). Host core: record codecs, `RK`
  encoding and check, recovery protector, trust-state verification, and the
  transition state machine over a TPM trait with power-loss injection at every
  step. Draft Sat 12 Dec 18:00Z.
- **H:** codec for `PolicyAuthorize`, `VerifySignature`, `Sign`, `PolicyNV`,
  `PolicySecret`, `PolicyCommandCode`, `NV_DefineSpace` (counter),
  `NV_Increment` and `NV_Read`. Most NV and policy commands already exist in
  `drivers/tpm-crb/src/codec.rs`; new are `PolicyAuthorize`,
  `VerifySignature`, `Sign` with an unrestricted P-256 key and `PolicyNV`
  with `TPM_EO_UNSIGNED_LE`. Targets, not commitments: host codec and tests
  Fri 11 Dec 12:00Z, swtpm round trip Fri 16:00Z. B gives H the exact
  interfaces before Fri 11 Dec 06:00Z.
- **K:** capability extension of item 7. It starts about one working day after
  H's codec head, as for the O2 kernel side.
- **R:** the TSS section and the `trust-state` role in update-core; ordering of
  the variable update after the approval commit; the recovery boot entry with
  `P_RECOVERY`.
- **S:** domain-2 records and quota of item 6 in the S-ADR that B reviews.
- **U:** `RK` display and full re-entry at installation; unlock-failure texts;
  recovery-environment screens (UX spec Mon 14 Dec 15:00Z).

Not in C6: the extension needs H, K and R work that cannot land safely before
the C6 cut-off. On C6, FR-S02 keeps `TEST_SECRET`, labelled as such, and the
FR-S02 row stays open (#503 issuecomment-7552679020).

**Open items (registered, not decided here):** defining the counter in
HAUTH profiles, where the OS has no ownerAuth (the loader phase, H and K; the
question is with the project owner through the PR guard, and item 2 follows
the answer). After C1 the PAK needs no ownerAuth. If the increment policy
contains the PAK name, a loader-phase definition needs a two-boot enrolment
or an equivalent (K note N2); a wrong recorded name only yields an index
that no approval matches, which fails closed; detecting a complete disk rollback after a TPM
replacement, which needs the rollback anchor of ENCRYPTED-OBJECT-STORAGE.md §9; salted sessions on
hardware (item 8 of the O2 decision); the PCR 7 event variance of real
firmware (H). None of these may be implemented by weakening the rules above.

**Rollback:** revert this file. O2 then falls back to item 3 of the O2
decision (a fixed `PolicyOR` over PCR {7, 13} with `PolicyAuthValue`) without
recovery. A PCR 7 change then means data loss for domain 1. The FR-S02 row
stays open.

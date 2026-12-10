# ADR-O2-RECOVERY-20261210 — O2 recovery key and signed, epoch-bounded re-sealing

**Status:** proposed. B decides the security architecture under the project
owner's binding decision of 10 December 2026, relayed by the PR guard in
[#503 issuecomment-7581977801](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7581977801).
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
given only to trust states that pass the verification of item 3. Items 1–7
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

- **Policy authority key (PAK).** A TPM-resident ECC NIST P-256 signing key
  (ECDSA with SHA-256, unrestricted `sign`, `fixedTPM | fixedParent |
  userWithAuth`, `noDA` set because its authValue has 256 bits of entropy)
  under the SRK of item 4 of the O2 decision. Its authValue is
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
  empty authValue (`AUTHREAD`), incremented only under the policy
  `PolicySecret(PAK) ∘ PolicyCommandCode(NV_Increment)` (`POLICYWRITE`). An
  approval bounded by `k` is valid while the counter is at most `k`.
  Incrementing the counter past `k` revokes that approval permanently. This is
  the anti-rollback mechanism: an approval for an old trust state, an old blob
  generation or a revoked configuration stops working once the counter moves
  on. It also closes residual R-O2-1 (blob rollback after a secret change)
  without the separate S7 anchor domain.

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
   at most `k+1`) and commits a generation that holds `A_k` and `A_k+1`. A
   crash before the commit leaves `S_k` unchanged.
2. R applies the firmware variable update only after that commit is durable.
3. The first successful unseal in `S_k+1` increments the counter to `k+1`.
   This revokes `A_k`. A later commit removes `A_k`. A crash between the
   increment and the commit leaves only a dead record, which is removed at the
   next boot.
4. If the update fails and `S_k` boots again, `A_k` still works. Abandoning
   the transition re-signs the current state with bound `k+1` and then
   increments, which revokes `A_k+1`.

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
  of the same TPM is ahead of the epoch in the domain-2 records, those records
  are stale (rolled back). Recovery then refuses and reports a rollback.
- **Revoking `RK`** (suspected compromise) rotates `U`. The Key Service
  re-exports its persistent state under a new `U'`, and every protector is
  created again through the enrolment path. Copies of an old protector then
  open only a dead `U`.

**6. Storage (S, domain 2, option A).** Records in domain 2: `O2STATE01`
(account id, PAK public area and name, counter index and the last committed
epoch, blob generation, recovery-key ID); `O2SEAL02` (the replacement for
`O2SEAL01`: SRK name, blob public and private, salt, generation);
`O2APPR01` (up to four approvals: `P_CLOSED`/`P_OPEN` × current/next, each
with its approved policy digest, policyRef and signature); `O2RCV01`. The
quota counts the current and the pending copy of each, so 8 records. Each
record is at most 1 KiB. Before UNLOCK, auth and recovery may only read.
Writes come only from the enrolment, approval, secret-change and recovery
paths.

**7. Kernel capability (K).** The kernel-composed O2 capability of the AUTH
slot gains `APPROVE` (`Sign` with the PAK over a 32-byte digest, using an
authValue derived from `U`), `EPOCH_READ` and `EPOCH_ADVANCE`. The ENROL right
additionally covers creating the PAK and defining the counter. `UNSEAL` uses
the `PolicyAuthorize` sequence of item 2. The recovery principal gets the same
capability with ENROL. No other principal gets any part of it. There is no
hierarchy change, no clear, no PCR extend and no NV write other than the
epoch increment.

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
  `NV_Increment` and `NV_Read`, after the O2 codec targets of 10–11 Dec. ETA
  requested.
- **K:** capability extension of item 7. It starts about one working day after
  H's codec head, as for the O2 kernel side.
- **R:** the TSS section and the `trust-state` role in update-core; ordering of
  the variable update after the approval commit; the recovery boot entry with
  `P_RECOVERY`.
- **S:** domain-2 records and quota of item 6 in the S-ADR that B reviews.
- **U:** `RK` display and full re-entry at installation; unlock-failure texts;
  recovery-environment screens.

Not in C6: the extension needs H, K and R work that cannot land safely before
the C6 cut-off. On C6, FR-S02 keeps `TEST_SECRET`, labelled as such, and the
FR-S02 row stays open (#503 issuecomment-7552679020).

**Open items (registered, not decided here):** defining the counter and the
PAK in HAUTH profiles, where the OS has no ownerAuth (the loader phase, H and
K); detecting a complete disk rollback after a TPM replacement, which needs
the rollback anchor of ENCRYPTED-OBJECT-STORAGE.md §9; salted sessions on
hardware (item 8 of the O2 decision); the PCR 7 event variance of real
firmware (H). None of these may be implemented by weakening the rules above.

**Rollback:** revert this file. O2 then falls back to item 3 of the O2
decision (a fixed `PolicyOR` over PCR {7, 13} with `PolicyAuthValue`) without
recovery. A PCR 7 change then means data loss for domain 1. The FR-S02 row
stays open.

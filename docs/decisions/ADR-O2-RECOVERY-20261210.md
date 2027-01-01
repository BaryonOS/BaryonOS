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
  of the PAK or EAO authValue (`Sign`, `PolicySecret`) runs in a salted
  session, as the unseal does (item 8 of the O2 decision): in a password
  session the authValue crosses the TPM bus in clear and would let a bus
  observer sign approvals or advance the counter. A password session is
  allowed only on a vTPM, labelled TEST. The PAK authValue is
  `HKDF-SHA256(salt = enrolment salt, IKM = U, info = "baryon-o2-pak-v1" ||
  account id u64 LE)`, computed with `hkdf` 0.13.0 (vendored) over
  `sha2 =0.11.1`. Only a holder of `U` can sign. An attacker who knows
  the user secret but boots an unapproved state never obtains `U` and cannot
  approve that state. Every rotation of `U` creates a new PAK under `U'`
  (item 6), so a holder of a retired `U` cannot approve states for the new
  sealed object.
- **Epoch authority object (EAO; decision on J's B2, [#1060 issuecomment-7585800032](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7585800032)).**
  The counter's write policy cannot name the PAK: a rotation of `U` needs a
  new PAK with a new name, and C6 forbids both `ObjectChangeAuth` and a
  redefinition of the index. The write authority is therefore a separate
  object that survives the rotation. At enrolment the auth service draws a
  32-byte epoch secret `E` from KEY1 `RANDOM`. The EAO is a keyedHash data
  object under the SRK with a fixed template (`fixedTPM | fixedParent |
  userWithAuth | noDA`; `sign`, `decrypt` and `sensitiveDataOrigin` clear;
  one fixed, non-secret data byte `0x00`, because libtpms refuses a keyedHash
  data object with empty sensitive data: H measured `TPM_RC_ATTRIBUTES` on
  swtpm 0.10.1, while the same template with 1 byte passes `Create` and
  `Load`) and the authValue
  `HKDF-SHA256(salt = enrolment salt, IKM = E, info = "baryon-o2-epoch-v1" ||
  account id u64 LE)`. `O2SEAL02` carries the EAO public and private area and
  `E`, sealed with XChaCha20-Poly1305 under `HKDF-SHA256(salt = enrolment
  salt, IKM = U, info = "baryon-o2-epoch-wrap-v1" || account id u64 LE)`. A
  rotation of `U` re-seals `E` under `U'` and keeps the EAO, so its name and
  the counter stay valid. The EAO serves only as the `PolicySecret`
  authorization of EPOCH_ADVANCE. Consequence: a holder of a retired `U` also
  knows `E` and can still advance the counter. Advancing only revokes
  approvals, so this is a denial of service that ends in recovery, never an
  approval or an unseal. The alternative, a counter re-enrolment at every
  rotation, was rejected: it needs an NV definition with owner authorization
  at every rotation, and the old index keeps old approvals valid unless it is
  first advanced past every old bound.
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
  The auth service computes `approvedPolicy` and `aHash` on the host with
  `sha2 =0.11.1` (answer to H's question in [#1060 issuecomment-7584751990](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7584751990): host
  hash, in production as well). The PAK is unrestricted, so `Sign` takes no
  hash ticket, and a wrong digest makes `PolicyAuthorize` fail, which fails
  closed. No `TPM2_Hash` command enters the capability.
- **Epoch counter.** An NV counter index (`TPM_NT_COUNTER`), readable with an
  empty authValue (`AUTHREAD`) and exempt from dictionary-attack lockout
  (`NO_DA`), incremented only under the policy
  `PolicySecret(EAO) ∘ PolicyCommandCode(NV_Increment)` (`POLICYWRITE`). An
  approval bounded by `k` is valid while the counter is at most `k`:
  `PolicyNV` takes `operandB` = `k` as 8 bytes big-endian, offset 0 and
  `TPM_EO_UNSIGNED_LE`. Incrementing the counter past `k` revokes that
  approval permanently. This is the anti-rollback mechanism: an approval for
  an old trust state, an old blob generation, a retired `U` or a revoked
  configuration stops working once the counter moves on. It also closes
  residual R-O2-1 (blob rollback after a secret change) without the separate
  S7 anchor domain. An NV name covers `TPMA_NV_WRITTEN`, which the first
  `NV_Increment` sets, and reading an unwritten counter fails. Enrolment
  therefore increments once after defining the counter and before signing
  the first approval, and approvals use the written name (K note N1). After
  an undefinition, rollback safety comes only from the TPM rule that a new
  counter index starts no lower than any counter that has existed on the TPM
  (B03-REL05 assumption U6, unverified until the swtpm redefinition case);
  a redefined index can therefore
  only revoke. Its name is not guaranteed to differ: an identical definition
  has the same name after its first increment. Recovery compares the name
  from `NV_ReadPublic` with the recorded one (item 5, "same TPM").

**3. What may be approved (trust-state verification).** The PAK signs only
after all of the following checks pass. Any failure means no approval.

1. A **trust-state statement (TSS)** is present and verified. A TSS is a
   section of the signed update manifest, signed under a dedicated
   `trust-state` role of the update-core `TrustPolicy` (threshold), separate
   from the package-signing role. It lists the permitted PCR 7 variable event
   digests (`SecureBoot` = 1, `PK`, `KEK`, `db`, `dbx`), the `dbx` entries
   themselves (so that containment is checked against a signed list, item
   3.3), the permitted authority certificate digest, the anti-rollback floor
   (minimum loader, kernel and recovery-image versions) and a sequence number
   `tss_seq` that only increases (R). A valid update or package signature
   alone never approves a trust state.
2. **Local prediction.** The device replays its own TCG event log for PCR 7.
   The replay must equal the current PCR 7, otherwise the log is untrusted
   (fail closed). The predicted value replaces only the variable events that
   the TSS names, using the TSS digests. Every other event is kept, so
   device-specific firmware events stay correct. For a staged variable update,
   the update payload digests must equal the TSS digests.
3. **Monotonicity.** `SecureBoot` = 1; the new `dbx` contains the reference
   `dbx` (it never shrinks); the installed versions meet the reference floor.
   The reference is the TSS at the high-water mark (item 3.5), never the
   firmware variables, which an attacker with physical access can restore.
   No approval exists for Secure Boot off, a shrunken `dbx` or a version
   below the floor.
4. **Possession of `U`.** This is only possible after a successful unseal in
   the current approved state plus the user secret, or in the trusted recovery
   environment after a valid `RK` (item 5).
5. **High-water mark (decision on J's B3, [#1060 issuecomment-7585800032](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7585800032)).**
   `O2STATE01` records the `tss_seq` and the SHA-256 of the TSS of the newest
   completed transition (item 4 step 3); enrolment sets it to the TSS it
   approved. The PAK never signs for a TSS below
   that mark, also not in recovery. A pending transition does not move the
   mark, so abandoning it (item 4 step 4) re-approves the state at the mark,
   under the conditions stated there.
   The mark is bound to the TPM counter, which a restored or crafted disk
   cannot move back (decision on J's B3', [#1060 issuecomment-7586823193](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7586823193)).
   It carries the counter value `c_m` at which the operation that wrote it
   ends, and a PAK signature over `SHA-256("baryon-o2-mark-v1" || account id
   u64 LE || tss_seq u64 LE || TSS digest || c_m u64 LE)`, computed on the
   host like `aHash` and signed with the same `Sign` (item 7). The prefix
   keeps the statement apart from every `aHash`, which the TPM computes
   itself from `approvedPolicy || policyRef`. The mark is **current** only
   when its signature verifies under the set's PAK and `c_m` equals the
   counter. In a normal session the `authPolicy` of the blob that unsealed must
   recompute from that PAK's name; in recovery the auth service first proves the PAK
   with a `Sign` under the authValue derived from `U`. The signature is
   verified by a typed `MARK_VERIFY` kernel request: `VerifySignature` only
   on this boot's PAK handle, a 32-byte digest and ECDSA-SHA256. The kernel
   returns only pass or fail and never the ticket, so there is no host P-256
   dependency (K, [#1060 issuecomment-7587163986](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7587163986)). Every approval
   decision (a normal-session approval, an abandonment, a recovery
   re-approval or new secret) needs a current mark, whose TSS is the
   reference. With `c_m` below the counter the records lag the TPM: if a
   live approval unseals the booted state, the cleanup rule of item 4 writes
   a current mark first (the crash after step 3); otherwise no PAK
   signature is made, and recovery reports records older than the TPM state
   and offers the choices after a rollback report. With `c_m` above the
   counter an operation is unfinished, and the resume rule of item 6 runs
   first.

Regular signed updates under the same `db` certificate do not change PCR 7
or PCR 13. They need no re-sealing.

**4. Power-loss-safe transition.** The volume has no atomic multi-record
write (S-ADR #1056 item 3). Every change to domain 2 is therefore a **set
write** (item 6): the records of a complete new slot set are committed one by
one into the free slots, `O2STATE01` last as the publication marker, and the
old set is then deleted by one promotion. Records that do not change are
copied byte for byte. A transition from approved state `S_k` to `S_k+1` runs
in this order:

1. At an unlock in `S_k`, while it holds `U` and before `SUPPLY_SECRET`, the
   auth service verifies the staged TSS. It signs `A_k+1` = (`S_k+1`, counter
   at most `k+1`) and hands the records to init, which writes a set whose
   `O2APPR01` holds `A_k` and `A_k+1`. A crash before that set is complete
   leaves `S_k` unchanged.
2. R applies the firmware variable update only after that set write is
   complete. Before the reboot, R records durably whether the firmware
   accepted or rejected the update.
3. The first successful unseal in `S_k+1` increments the counter to `k+1`.
   This revokes `A_k`. A later set write removes `A_k` and moves the
   high-water mark to the TSS of `S_k+1`. A crash between the increment and
   that set write leaves only a dead record, which the cleanup rule below
   removes.
4. If `S_k` boots again, `A_k` still works and nothing is re-signed
   automatically. Abandonment, in a normal session or in recovery, is
   allowed only while the TPM counter still equals `k`, the bound of `A_k`,
   that is while `S_k+1` has never been unsealed (decision on J's B3'). A
   restored disk state cannot move the counter back. Within that limit,
   abandoning the transition is allowed only if R recorded
   before the reboot that the firmware rejected the update, and the pending
   TSS is not stricter than `S_k`: it adds no `dbx` entry and raises no
   floor. A boot in `S_k` without that record is reported as "update not in
   effect" (for example after a restore of the firmware variables), and both
   approvals stay. A pending TSS that adds `dbx` entries or raises a floor is
   never abandoned in a normal session; only the user, in the trusted
   recovery environment after a valid `RK`, may abandon it, and the
   interface states that the device then keeps the older revocation list.
   An abandonment re-signs the current state as `A'_k` with bound `k+2`,
   writes a set with `A_k` and `A'_k` in place of `A_k+1`, and then
   increments twice. The counter at `k+1` revokes `A_k`; at `k+2` it revokes
   `A_k+1`, whose bound is `k+1`. A bound of `k+1` for `A'_k` would leave
   `A_k+1` valid. A crash at any point leaves `A_k` or `A'_k` usable in
   `S_k`.

After every successful unseal, the auth service moves the counter up to the
highest bound among the live approvals for the booted state and the current
blob generation. A cleanup set write, after any resume or abort of item 6,
then drops every approval whose bound is below the counter. This single rule
finishes step 3, step 4, a secret change, a rotation of `U` (item 6) and the
cleanup after a crash between an increment and its set write (host core,
`o2::transition`).

A secret change, in a normal session or in recovery, and a rotation of `U`
(item 6) start only when every approval in the current set has a bound equal
to the counter: no transition is pending and the cleanup is done (decision
on J's B5, [#1060 issuecomment-7586823193](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7586823193)). Otherwise the auth service first
finishes the cleanup, or, while a transition is pending, returns `Busy`, and
the interface says that the update must complete or be abandoned first.
Without this precondition the old blob's `A_k+1` (or an `A'_k` with bound
`k+2`) would survive the increment, and the old blob with the old secret
would still open `U` in `S_k+1`.
The approval of a next state (step 1) has the same precondition, so a second
`A_k+1` is never added while one is pending (both would survive the
increment), and every approval of `S_k+1` names the blob generation that all
current approvals share; an approval for an older generation is refused,
because it would survive the increment and open `U` in `S_k+1` from a
restored image with the older blob (J, [#1105 issuecomment-7593627263](https://github.com/BaryonOS/BaryonOS/pull/1105#issuecomment-7593627263)).
A secret change uses the same order: a set write that stages the new blob
generation with approvals bounded `k+1`; once that set is complete, the
increment, which revokes the old blob's approvals; then the promotion, which
removes the old blob. Encryption protection is never switched off. At every
point at least one approved path or the recovery path opens `U`.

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
  `P_CLOSED`/`P_OPEN`, only through the full check of item 3 (with the
  high-water reference of a current mark), and then move the counter forward. It may set a new
  user secret, which creates a new blob generation. It may re-enrol on a new
  TPM: a new SRK, PAK, EAO, counter, blob and approvals, using the same `U`.
  It may abandon a pending transition (item 4 step 4), only while the
  counter is still `k`. Every approval decision needs a current mark (item
  3.5). It may replace `RK`:
  `RK'` is shown and re-entered in full, and a set write commits the new
  protector and removes the old one. **Replacing is not revoking:** `U`
  stays the same, so a retained copy of the old `O2RCV01` (a disk image or a
  backup) still opens `U` with the old `RK`. A suspected compromise of `RK`
  is routed to revocation only, and U's interface says so.
- **What recovery never does.** It never approves a state only because `RK`
  was correct. It never restores an older key state or revocation list. It
  never restores NAS sessions or pairing: after a TPM or motherboard
  replacement the device identity is new, and the NAS decides about
  re-pairing. It never approves a version below the floor or a TSS below the
  high-water mark.
- **Same TPM, TPM changed and rollback.** The TPM is the enrolled one when
  the SRK name equals `O2SEAL02.srk_name` and `NV_ReadPublic` of the epoch
  index returns the name recorded in `O2STATE01`. Otherwise the TPM state has
  changed (replacement, `TPM2_Clear`, an undefined or differently defined
  index): recovery reports "TPM changed" and offers re-enrolment with `RK`,
  never a rollback report. On the same TPM, when the counter is above the
  bound of every approval in the current set, the records are stale (rolled
  back): recovery refuses and reports a rollback. A counter above the
  recorded epoch alone is not a rollback: a crash between the increment of
  item 4 step 3 and its set write leaves exactly that, with `A_k+1` still
  live. After a rollback report the user can restore the newest disk state
  or reinstall. Recovery never re-enrols over rolled-back records; reading
  them with `RK` for an export is a separate U and S item, not decided here.
- **Recovery during dictionary-attack lockout.** The recovery session uses
  the `U` it opened with `RK` and never needs the sealed object. Everything
  else it uses is exempt from lockout: the SRK from the TCG provisioning
  template, the PAK and the EAO have `noDA` set, and the index has `NO_DA`.
  A new user secret set during lockout therefore completes (`Create`,
  `Sign`, `PolicySecret`, `NV_Increment`). The new sealed object (`noDA`
  clear) unseals only after the lockout ends, and the interface says so.
- **Revoking `RK`** (suspected compromise) rotates `U` (item 6): a new `U'`,
  PAK, sealed object and `RK'`, a re-export of the Key Service state under
  `U'`, and a counter advance that revokes every approval of the old set
  (decision on J's B1). The old `U` is then **retired**: a restored
  pre-rotation disk image fails the policy, and recovery reports a rollback.
  The bounds of this claim:
  - It holds only for approvals the auth service signed under these rules.
    The PAK has `userWithAuth` with an authValue from `U` and no policy, so
    any holder of the old `U` (for example through the old `RK`) who can run
    TPM commands under any OS that Secure Boot allows can sign approvals with
    an arbitrarily high bound. A rotation advances the counter by one and
    does not outrun them: the pre-rotation image then still unlocks once the
    user types the old secret. This is open item O2-STAGED (J, [#1060 issuecomment-7587167536](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7587167536)).
  - Re-export keeps the existing key material. Whoever learned the old `U`
    through the old `RK` keeps every key that existed before the rotation
    (given a copy of the old export), and so any data written later under
    those keys. Revocation protects keys created after the rotation.
  - A holder of the old `U` also knows `E` and can advance the counter: a
    denial of service that ends in recovery (item 2).
  - Old copies on disk stay unreadable to a later raw-disk reader only
    through the scrub of S-ADR #1056 item 6. This is a dependency and stays
    conditional until S has native evidence. Freed chunks of a request that
    power loss interrupted stay readable until the first writable mount after
    UNLOCK finishes the listed scrub. The claim covers the guest-visible
    image only: host files, qcow2 snapshots, backing files and backups are
    not covered, and SSD wear levelling needs separate hardware evidence.

**6. Storage (S, domain 2).** Domain 2 holds two slot sets, A and B, without
a fixed role. A set has four records, each at most 1 KiB:

- `O2STATE01`: account id, `set_seq`, `d1_revision`, PAK public area, name
  and `TPM2B_PRIVATE`, enrolment salt, counter index and its recorded name,
  last committed epoch, blob generation, recovery-key ID, the high-water
  mark (`tss_seq`, TSS digest, `c_m` and its PAK signature, item 3.5), and SHA-256 over the exact encoded
  `O2SEAL02`, `O2APPR01` and `O2RCV01` of the same set (3 × 32 bytes).
- `O2SEAL02` (the replacement for `O2SEAL01`): SRK name, blob public and
  private, salt, generation, EAO public and private, and the sealed `E`.
- `O2APPR01`: up to four approvals (`P_CLOSED`/`P_OPEN` × current/next), each
  with its approved policy digest, policyRef and signature.
- `O2RCV01`.

Before UNLOCK, auth and recovery may only read. Writes come only from the
enrolment, approval, secret-change, rotation and recovery paths.

S conditions (S-ADR [#1056](https://github.com/BaryonOS/BaryonOS/pull/1056),
pinned at `d5ac57d991`): domain 2 keeps no history; it has a reserved pool of
12 chunks (8 committed plus 4 spare), so `CHUNKS` grows from 64 to 76, and
`PER_DOMAIN = 8` leaves no spare record. Init is the only writer, after
T5f-2; the auth service and the recovery image hand finished records to
init. Before UNLOCK, T5f-1 widens read-only to domains 1 and 2. The domain-2
layout exists only on a newly provisioned keystate volume with a new layout
version. An existing two-domain volume mounts as before and O2 stays
unavailable on it (fail closed); this ADR claims O2 for no existing volume.
Their migration is a separate S item.

- **Set write.** Each record of a new set is one COMMIT of a new object into
  a free slot; `O2STATE01` is written last and publishes the set. A set is
  complete only if its `O2STATE01` exists and the three digests match its
  other records. The digests give integrity and completeness only;
  authenticity stays with AEAD and the TPM policy. `set_seq` is one above
  the current set's. Promotion is one TRANSACT of four `SUB_DELETE`s of the
  old set (no copy-on-write chunk, within `TRANSACT_MAX = 4`).
- **`d1_revision`** is the content revision of the domain-1 key-state export
  the set opens (`Version.revision`; PURGE and META leave it unchanged). Init
  reads it after the first record of the set is staged, when domain 1 is
  frozen. A rotation writes `r+1`, where `r` is the revision of the
  domain-1 key-state object at that point; its COMMIT expects `r` and yields
  content revision `r+1`.
- **Selection** (pre-UNLOCK, read-only). Incomplete sets are ignored. With
  one complete set, it is current. With two, the newer one (higher
  `set_seq`) is current only if its `d1_revision` equals the current content
  revision; otherwise the older one is. AEAD and the TPM policy stay the
  authenticity check: a failure goes to recovery, and the other set is never
  tried.
- **Resume or abort** (on the first writable mount after UNLOCK, before any
  other domain-1 or domain-2 write; the pre-UNLOCK mount does neither). An
  incomplete set is deleted. With two complete sets, a current newer set is
  resumed (the PURGE if the domain-1 history is not empty, then the
  promotion); a newer set that is not current is deleted.
- **Freeze.** While two sets exist, complete or being staged, every other
  write is refused with `Busy` and no state change: in domain 1 every
  key-state write except a rotation's own export, and in domain 2 every
  write except the staging, promotion or deletion of the set in progress.
  The cleanup set write of item 4 therefore waits for the resume or abort.

| Change | Records that differ in the new set |
|---|---|
| Item 4 step 1 (approval of `S_k+1`) | `O2APPR01`, `O2STATE01` |
| Item 4 cleanup and abandonment | `O2APPR01`, `O2STATE01` |
| Secret change | `O2SEAL02`, `O2APPR01`, `O2STATE01` |
| Recovery re-enrolment on a new TPM | `O2SEAL02`, `O2APPR01`, `O2STATE01` |
| `RK` replacement | `O2RCV01`, `O2STATE01` |
| Rotation of `U` | all four |

Every set write is four COMMITs (8 of 12 chunks in use while two sets exist)
and one promotion.

**Rotation of `U`** (revocation of `RK`, item 5). It starts only under the
precondition of item 4 for a secret change (every approval bound equals the
counter). Before the first write, `RK'` is shown and
re-entered in full; a mismatch writes nothing. The order (agreed with S on
#1056) keeps one current set that opens the committed domain-1 state at every
point:

1. Stage the new set: a new PAK and sealed object under `U'`, approvals of
   the current trust state signed by the new PAK with bound `k+1`, `O2RCV01`
   under `RK'`, the EAO kept and `E` re-sealed under `U'`, and
   `d1_revision = r+1`; `O2STATE01` last.
2. One domain-1 COMMIT of the export under `U'` with expected revision `r`;
   the committed version has content revision `r+1`. `Stale` aborts the
   rotation, and the new set is deleted.
3. EPOCH_ADVANCE to `k+1`, which revokes every approval of the old set
   (bound `k`). A boot that later finds only the old set fails the policy,
   and recovery reports a rollback.
4. A PURGE of the domain-1 key-state history.
5. Promotion.

After a power loss following step 2, the new set is current: the next unseal
advances the counter (rule of item 4) and the first writable mount after
UNLOCK runs steps 4 and 5. Residual: until that unseal, a restored
pre-rotation image still unlocks.

Residual for approvals signed outside the rules (open item O2-STAGED; J,
[#1060 issuecomment-7587167536](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7587167536)): any holder of `U` with TPM access can sign
approvals with any bound, because the PAK needs only its authValue from `U`.
One instance found while fixing J's B3': an `RK` holder
who starts a recovery operation that signs ahead (an abandonment, bound
`k+2`, or a new secret, bound `k+1`), saves the disk image before its
increments and then restores the earlier image, keeps approvals and a mark
for that bound. If a later operation brings the counter to the same value,
the saved image with the matching firmware variables unlocks the older state.
It needs `RK`, a power cut at the right moment, a saved image and later
physical access; `RK` alone already opens `U`. Revoking `RK` (rotation of
`U`) retires that `U`. A one-counter design cannot tell branches apart;
closing this fully is open item O2-STAGED for J and K.
The auth service refuses what it can detect: after an unseal, a live
approval for the booted state with a bound more than two above the counter
is refused (`Format`). The counter is not raised, no cleanup set write
follows, and the error is reported to the interface or to recovery; the
session never continues with an un-raised counter, because `A_k` stays
live (J N1, [#1105 issuecomment-7593627263](https://github.com/BaryonOS/BaryonOS/pull/1105#issuecomment-7593627263)).

**7. Kernel capability (K).** The kernel-composed O2 capability of the AUTH
slot gains `APPROVE` (`Sign` with the PAK over a 32-byte digest, using an
authValue derived from `U`), `EPOCH_READ`, `EPOCH_ADVANCE` (with the EAO
as the `PolicySecret` authorization) and `MARK_VERIFY` (item 5). The ENROL right additionally covers
creating the PAK and the EAO and defining the counter. `UNSEAL` uses the
`PolicyAuthorize` sequence of item 2. The recovery principal gets the same
capability with ENROL. No other principal gets any part of it. There is no
hierarchy change, no clear, no PCR extend and no NV write other than the
epoch increment.

K conditions ([#1060 issuecomment-7583097673](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7583097673), accepted; C2–C9 are the
acceptance criteria of the kernel side; the deltas marked *EAO* follow J's B2
and need K's GO):

- **C2** Typed requests only: APPROVE → `Sign`; EPOCH_READ → counter read;
  EPOCH_ADVANCE → `PolicySecret` (EAO), `PolicyCommandCode(NV_Increment)`,
  `NV_Increment`; UNSEAL adds `PolicyNV`, `VerifySignature` and
  `PolicyAuthorize`; MARK_VERIFY → `VerifySignature`, which returns pass or
  fail only. The principal never chooses a command code. *(EAO)*
- **C3** `Sign` and `VerifySignature` only on a handle the same principal
  loaded from the PAK template in this boot; a digest of exactly 32 bytes,
  ECDSA with SHA-256 and a NULL `TPM_ST_HASHCHECK` ticket. The EAO handle is
  accepted only as the `PolicySecret` authorization inside EPOCH_ADVANCE;
  `Sign`, `Unseal` or any other use of it is refused. Outside UNSEAL,
  `VerifySignature` is allowed only for MARK_VERIFY, and the
  `TPMT_TK_VERIFIED` ticket is never returned to the principal. *(EAO)*
- **C4** Three fixed `Create` templates under ENROL (the sealed object, the
  PAK and the EAO). The principal supplies only the authValue and the
  sensitive data. *(EAO)*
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
  there. H measured `PolicyNV` during lockout as well ([#1060 issuecomment-7584751990](https://github.com/BaryonOS/BaryonOS/pull/1060#issuecomment-7584751990),
  #1080): with `NO_DA` set it succeeds, without it the TPM returns
  `TPM_RC_LOCKOUT`. This needs K's GO, as for the rest of C5.
- **C6** The deny list is unchanged except for the increment: no hierarchy,
  clear, dictionary-attack reset, PCR, `EvictControl`, `ObjectChangeAuth`,
  `Duplicate`, `Import` or other NV commands. No OS path extends PCR 13;
  only the loader does, including `P_RECOVERY`.
- **C7** One holder per boot: the AUTH slot in a normal boot; only the
  recovery principal, with ENROL, in the boot the loader marked with
  `P_RECOVERY`. No boot has both.
- **C8** The PAK and EAO authValues and `E` are never logged or printed, and
  the kernel zeroises command and response buffers after each transaction.
  *(EAO)*
- **C9** Kernel-core negatives without TPM traffic: `Sign` on the SRK, the
  sealed object, the EAO or an unloaded handle; `PolicySecret` on the EAO
  outside EPOCH_ADVANCE; a 31- or 33-byte digest or another scheme; any other
  NV index; every C6 command; MARK_VERIFY on another handle (the EAO, the
  SRK or an unloaded handle), with a 31- or 33-byte digest or with another
  scheme; any O2 request from a principal other than the boot's holder. All
  are refused. *(EAO)*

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
  swtpm evidence) the unseal and the PAK and EAO uses run in a password session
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
  password session for any use of `U`'s authValue, the PAK authValue or the EAO
  authValue.
- **Test scope.** Native evidence stays QEMU with swtpm. The decision permits
  no test on the project owner's physical TPM. Physical-TPM evidence needs a
  separately approved hardware package.

## Amendment of 22 December 2026: one object per side

Source: Builder workstream, with the record store of the sign-in service
(`sdk/examples/settings-volume/src/records.rs`, issue #564). It replaces the
storage form in item 6. The records, the digests, `set_seq`, `d1_revision`, the
selection, the steps of a resume or abort and everything about domain 1 stay as
they are.

- **One object per side.** The four records of a set are one object of at most
  4,096 bytes: object 19 for side A and object 20 for side B. A set write is one
  COMMIT, and the promotion deletes one object. This replaces the four objects,
  the four COMMITs and the four `SUB_DELETE`s. A set can no longer be stored in
  part, and two sets take two of the eight chunks of the system domain.
- **Writer.** The settings service is the only client of domain 2. It reads,
  writes and deletes a side only for the sign-in service, which the kernel names
  to it as the sender. Init writes no record. The sign-in service gets no access
  to the volume.
- **Freeze and order.** In domain 2 the freeze, and the rule that a resume or
  abort comes before any other write, cover the two sides only. The settings and
  the incident log are other objects and stay writable, also before the first
  unlock. This holds while they leave room: two settings records and the log
  take at most four chunks (the log at most two of 4,096 bytes), the two sides
  two, and a write in progress one or two.
- **What a read means.** Only an absent object is an empty side. A damaged side
  counts as an incomplete set and can be replaced at its revision. A side that
  cannot be read now, that a newer release wrote, or that is longer than this
  release allows is neither empty nor damaged: the sign-in service then selects
  no set and writes and deletes nothing.
- **First start.** Two empty or damaged sides do not prove a first start, because
  anyone who can write to the disk can make them. An enrolment also needs proof
  from the TPM that none exists. The change that connects the sign-in service
  must enforce this.
- **Trial start of an update.** Until its trial is confirmed, a new release does
  not write a longer side or a newer version of the records. Otherwise the
  previous release cannot sign in after a fallback.

**Rollback of this amendment:** no release has stored sign-in records, so a
return to four objects needs no migration.

## Verification (QEMU and swtpm; owner item 4)

| Case | Expected |
|---|---|
| Regular signed update, same `db` certificate | PCR 7 unchanged; unlock works; no re-seal |
| `db`/`dbx` update with a valid TSS | Pre-approval, reboot, unlock in the new state; counter moves; old state then fails |
| Key revocation in `dbx` | As above; booting the revoked loader is refused by firmware; the old `dbx` is never re-approved (high-water mark; see the firmware-variable restore case) |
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
| Rotation of `U`, power loss after each step (1–5) | One set opens the committed domain-1 state; selection by `set_seq` and `d1_revision`; no AEAD trial of the other set |
| Domain-1 key-state write other than the rotation's `r+1` export while two sets exist | `Busy`, no state change |
| Raw image read after promotion, PURGE or a secret change | Freed chunks, including the old `O2RCV01`, `O2SEAL02` and domain-1 exports, read as zeros (conditional on S's scrub evidence) |
| Rotation of `U`, then the pre-rotation disk image restored | Policy failure (counter `k+1` above every old bound); recovery reports a rollback. Conditional: no approval signed outside the rules by a holder of the old `U` (O2-STAGED) |
| Firmware variables restored before the first unlock in `S_k+1` | `A_k` unlocks `S_k`, reported as "update not in effect"; no abandonment; `A_k+1` stays; once `S_k+1` has completed, neither a normal session nor recovery re-approves the old `dbx` |
| Abandonment without an R-recorded rejection, or of a TSS that adds `dbx` entries | Refused in a normal session; a stricter TSS is abandoned only in recovery |
| TSS below the high-water mark | No approval, also in recovery |
| Pre-cleanup set and firmware variables restored after `S_k+1` completed (J's B3') | No live approval for `S_k`; mark `c_m` = `k` below the counter `k+1`: recovery refuses abandonment and re-approval and reports records older than the TPM state |
| Crafted `O2STATE01`: lower mark with recomputed set digests, or a mark signed by another key | Mark signature fails under the PAK proven by `U` (or by the unsealing blob's `authPolicy`): no approval decision |
| Secret change or rotation of `U` while a transition is pending (J's B5) | `Busy`, or cleanup first; no state change. After a completed change the old blob with the old secret fails in `S_k` and in `S_k+1` |
| Counter advanced by a holder of a retired `U` (old `E`) | Approvals revoked, recovery offered; no approval and no unseal |
| Dictionary-attack lockout, then a new user secret in recovery | `Create`, `Sign`, `PolicySecret` and `NV_Increment` succeed; the new blob unseals after the lockout ends |
| `TPM2_Clear` | `Load` fails; "TPM changed"; re-enrolment with `RK`; no rollback report |
| Epoch index undefined, then redefined identically or differently (empty ownerAuth) | Identical: the counter starts no lower, no rollback; different: name mismatch, "TPM changed", re-enrolment |
| `RK` replaced, raw image read | The old `O2RCV01` chunk reads as zeros (scrub dependency) |
| Power loss between a free and its scrub | The pre-UNLOCK mount keeps the listed chunks reserved; the first writable mount after UNLOCK scrubs them before any write |
| Crash while staging a set; a digest mismatch in a set | Set ignored before UNLOCK, deleted on the first writable mount; the previous set stays current |
| Domain-2 write other than the set in progress while two sets exist | `Busy`, no state change |
| Existing two-domain volume | O2 unavailable, fail closed |
| Canary | `U`, `RK` and the user secret never appear in serial output, logs or evidence |

Cases that need Secure Boot enforcing run on the B04-pinned secboot OVMF pair.
The window-session runner currently has neither SMM nor secure pflash (H, item
5 of addendum 5 of the B handoff). Until that is fixed, those cases run in a
separate runner profile or are reported as not established.

## Execution and estimated delivery

- **B:** this ADR (draft PR, 10 Dec). Host core: record codecs, `RK`
  encoding and check, recovery protector, trust-state verification, and the
  transition state machine over a TPM trait with power-loss injection at every
  step. The first slice ([#1085](https://github.com/BaryonOS/BaryonOS/pull/1085))
  takes this head's record changes: `set_seq`, the three set digests, the
  index name and the signed high-water mark (with `c_m`) in `O2STATE01`; the EAO and the sealed
  `E` in `O2SEAL02`; the session rule for the EAO. Draft Sat 12 Dec 18:00Z.
- **H:** codec for `PolicyAuthorize`, `VerifySignature`, `Sign`, `PolicyNV`,
  `PolicySecret`, `PolicyCommandCode`, `NV_DefineSpace` (counter),
  `NV_Increment` and `NV_Read`, and the EAO `Create` template. Most NV and
  policy commands already exist in `drivers/tpm-crb/src/codec.rs`; new are
  `PolicyAuthorize`, `VerifySignature`, `Sign` with an unrestricted P-256
  key and `PolicyNV` with `TPM_EO_UNSIGNED_LE`. No `TPM2_Hash`: the hashes
  are computed on the host (item 2). Targets, not commitments: host codec
  and tests Fri 11 Dec 12:00Z, swtpm round trip Fri 16:00Z. B gives H the
  exact interfaces before Fri 11 Dec 06:00Z.
- **K:** capability extension of item 7, including the EAO deltas. The mark
  signature uses the existing `APPROVE` (`Sign` over a 32-byte digest). The
  new typed `MARK_VERIFY` request (item 3.5) is a small delta to C2, C3 and
  C9. It starts
  about one working day after H's codec head, as for the O2 kernel side.
- **R:** the TSS section (with `tss_seq` and the `dbx` entry list) and the
  `trust-state` role in update-core; ordering of the variable update after
  the approval set write, and a durable record, before the reboot, of
  whether the firmware accepted it; the recovery boot entry with
  `P_RECOVERY`.
- **S:** domain-2 records and quota of item 6 in the S-ADR that B reviews.
- **U:** `RK` display and full re-entry at installation; unlock-failure texts;
  recovery-environment screens (UX spec Mon 14 Dec 15:00Z).

Not in C6: the extension needs H, K and R work that cannot land safely before
the C6 cut-off. On C6, FR-S02 keeps `TEST_SECRET`, labelled as such, and the
FR-S02 row stays open (#503 issuecomment-7552679020).

**Open items (registered, not decided here):** O2-STAGED, approvals
signed outside the rules by any holder of `U` with TPM access, including
ahead-signed approvals kept from a saved image (residual after item 6). The
candidate mechanisms are a PAK `authPolicy` limited to the Baryon boot,
counter re-enrolment, a `TPM_NT_EXTEND` index with `PolicyNV` equality
(K), or never signing ahead (J and K).
Defining the counter in
HAUTH profiles, where the OS has no ownerAuth (the loader phase, H and K; the
question is with the project owner through the PR guard, and item 2 follows
the answer). After C1 the PAK and the EAO need no ownerAuth. The increment
policy contains the EAO name, so a loader-phase definition needs a two-boot enrolment
or an equivalent (K note N2); a wrong recorded name only yields an index
that no approval matches, which fails closed; detecting a complete disk rollback after a TPM
replacement, which needs the rollback anchor of ENCRYPTED-OBJECT-STORAGE.md §9; salted sessions on
hardware (item 8 of the O2 decision); the PCR 7 event variance of real
firmware (H). None of these may be implemented by weakening the rules above.

**Amendment of 23 December 2026: one epoch index per account.** Decided by the
integrator in [#1741](https://github.com/BaryonOS/BaryonOS/issues/1741).

- **C5** reads "eight constant epoch indices in the owner range, `0x0100_B320` to
  `0x0100_B327`, one per account". The template does not change. The principal
  names an index only by a number from 0 to 7, which the kernel checks.
- `O2STATE02` replaces `O2STATE01`: the account number is followed by the account
  name as `name_len u8 | name[32]`, 1 to 32 bytes of UTF-8 and zeros after it, and
  `epoch_index` must be one of the eight. Version 01 was never released: it is
  refused and not converted. Where this file and the storage ADR write `O2STATE01`,
  read `O2STATE02`.
- An enrolment uses only a number that no stored set names, and must not start
  while a stored side cannot be read. An interrupted enrolment left no set, so its
  number is still free and its index is replaced.
- A name holds no control characters, no line or paragraph separators (U+2028,
  U+2029) and no characters that change the direction of the text (U+061C, U+200E,
  U+200F, U+202A to U+202E, U+2066 to U+2069), at enrolment and when a record is
  read. After the first release a narrower rule would refuse an existing account.
- The name is not authenticated, like the other fields of this record. Whoever can
  write the disk can change it. It is shown and decides nothing.
- `epoch_index` is not authenticated either. After a change of it on the disk, the
  real index of that account looks free and the next enrolment can remove it. The
  account then opens only with its recovery key, also after its record is restored.
  Nothing is disclosed: the index name and the TPM policy still fail closed.
- **C6** stays open: it excludes `NV_UndefineSpace`, which an enrolment uses.
- No role is stored. A record without one stands for an ordinary user, so a later
  record that an administrator's key or the TPM vouches for can add it.
- The TPM has one lockout counter for all accounts. Wrong secrets for one account
  can lock the others out for a time; that limit does not change here.

**Amendment of 23 December 2026: three approvals for each PCR 7 value.** Decided by the
integrator in [#1741](https://github.com/BaryonOS/BaryonOS/issues/1741). After a
healthy trial the kernel extends `SEAL` into PCR 13
(ADR-B03-KERNEL-TRIAL-CONFIRM-20261222, item 5). With approvals for `P_CLOSED` and
`P_OPEN` alone the right secret is refused for the rest of that start.

- **Item 2** reads: one approval exists for `P_CLOSED`, one for `P_OPEN` and one for
  `P_SEALED = SHA-256(P_OPEN || SHA-256("BARYON-TRIAL-SEAL-V1"))`. The three are
  constants. They are signed together, with the same PCR 7, bound, index name and blob
  generation, and stored and replaced in one set write. The re-approval in item 5
  covers the same three.
- The third value opens nothing new. A TPM reaches it only from `P_OPEN`, where the
  approval for `P_OPEN` already serves whoever has the secret. `SEAL` after `P_CLOSED`,
  a second `SEAL`, `P_RECOVERY` and the value of an installer start give other values,
  which are never approved.
- `P_SEALED` says that the window for `CONFIRM` is closed. This is no proof of a
  confirmed release: the kernel also extends `SEAL` after a failed write of
  `CONFIRM` and before the reset of an unhealthy trial.
- **Item 6:** `O2APPR01` holds up to six approvals (three values, current and next),
  855 bytes. A record with the limit of four was never stored by a release, so its
  version stays.
- The sign-in service chooses the approval by the value of PCR 13 at that moment. When
  the kernel confirms the trial during an unlock, there is one more attempt, only if
  PCR 13 went from `P_OPEN` to `P_SEALED` and no lock came in between.
- An enrolment runs only at `P_CLOSED`. A trial start makes no account, also after its
  confirmation.

**Amendment of 23 December 2026: the kernel computes what the PAK signs.** Decided by the
integrator in [#1741](https://github.com/BaryonOS/BaryonOS/issues/1741).

- **Items 2 and 7:** the kernel, not the auth service, computes `approvedPolicy`, `aHash`
  and the digest of the mark, with `sha2 =0.10.9` (the version and software backend that
  the kernel already contains). No operation of the capability signs a digest of its caller.
- `Approve` signs for the three constants above, only while PCR 13 is `P_CLOSED`, with
  the PCR 7, the index name and the counter that the kernel read in the same operation.
  The service supplies the generation. A separate operation `Mark` signs the mark, with
  the counter that the kernel read.
- This protects against a faulty or compromised auth service that asks for an approval of
  another system state. It does not protect against a compromised kernel or against raw
  access to the TPM by someone who has the secret of the PAK.
- An approval for the next epoch or for a later PCR 7 (items 4 and 5) cannot be made with
  `Approve`. The change that builds those transitions needs its own bounded operation.

**Amendment of 30 December 2026: a new password in a recovery start.** Decided by the
Builder workstream in [#1832](https://github.com/BaryonOS/BaryonOS/issues/1832#issuecomment-8232662055)
(D1 to D4). Built are the loader part of D1, D2, D3, and of D4 the check of the key, the
storing of the new set, the pages and the request from the sign-in page. It carries out items 4, 5 and 7
for one case: the same TPM, an unchanged PCR 7, no operation pending, and a forgotten
password.

- **Request (D1).** The sign-in service asks the kernel (`0x95 ASK_RECOVERY`), and the
  kernel writes one request in the update store: a magic, the store generation and a digest, in a block of 4 KiB of its
  own. The loader uses it only with a Verified TPM. It first finds a recovery image that
  qualifies, then erases the request, flushes, reads back that it is gone, and starts
  recovery. When a step fails or no image qualifies, the ordinary start continues. During
  a trial, a held trial or an unfinished raise of the floor, and without a Verified TPM,
  the request is erased and ignored, so it never starts recovery at a later moment. It changes
  no floor, counter, trial or slot. The block comes with layout version 4 of the store
  (amendment of 31 December 2026 in ADR-B03-RECOVERY-SLOTS-20261222), before the first
  installable image, because no conversion between versions exists.
- **Who may ask (D1).** Decided by the Builder workstream in
  [#1832](https://github.com/BaryonOS/BaryonOS/issues/1832#issuecomment-8245122206). The
  update service is not the writer: its grant ends before the block, so a fault there cannot
  ask again and again. The call has no arguments, so the sign-in service chooses no place and
  no byte. The kernel accepts it from the process that it launched as the sign-in service, in
  an ordinary start of the confirmed release by PCR 13 and the record of the loader, while
  nobody is signed in, and on the disk that the loader recorded. It writes at most once in a start
  of the computer. A request is no secret and no right: whoever could write it anyway gets a
  start that asks for the recovery key.
- **Holder (D2, C7).** In a recovery profile of the kernel the sign-in service is the one
  holder of the TPM operations, and only when the kernel itself read `P_RECOVERY` in PCR
  13. That profile has no network, no apps and no session. It makes no account and removes
  no index.
- **The old state is proven first (D3, C2, item 3).** In an ordinary start the unseal
  proves the stored approval. In a recovery start nothing does, and a record on the disk
  proves nothing. `Approve` therefore takes the stored approval for `P_CLOSED`. The kernel
  computes its digest from the PCR 7, the index name and the counter that it read and the
  old blob generation, and the TPM verifies the signature against the loaded PAK. Only
  then the kernel signs the three approvals of the new generation, bounded by the counter
  plus one. `Mark` verifies the stored mark with the counter of now in the same way and
  signs the same `tss_seq` and TSS digest with the counter plus one. The service learns
  pass or fail. The bound is fixed by the profile and is never an argument.
- **Exception to item 5.** Item 5 allows a new approval in recovery only through the full
  check of item 3. For an unchanged PCR 7 this check replaces it, without a trust-state
  statement and without a replay of the event log: the verified old approval already
  covers the same PCR 7 at the same counter. For every other PCR 7 item 5 stays.
- **The PAK is proven first (item 5).** The PAK also comes from the disk, and a foreign one
  verifies an approval of its own. `Approve` and `Mark` therefore each begin with a `Sign`
  under the authValue derived from `U`, over a fixed digest that the kernel chooses and
  that is neither an approval nor a mark. The signature is discarded. Only when it
  succeeds are the stored approval and mark verified, and only then is anything signed
  that can be stored.
- **One operation (D3, 31 December 2026).** The kernel has these steps as one operation of
  their own, `Renew`, instead of a second form of `Approve` and of `Mark`: one reading of
  PCR 7, PCR 13, the index name and the counter, one proof of the PAK, both
  verifications, and then the four signatures. The generation goes up by one there too, so the
  caller names neither the next generation nor the next bound. Only the recovery profile
  offers it. That profile offers no `Approve` and no `Mark`, because a `Mark` for the
  counter of now would give the caller the very signature that `Renew` has to verify.
- **Check before the write (D4).** A real unseal is impossible, because `P_RECOVERY` is
  never approved. The service checks that the new records decode, that what the recovery
  key opened also opens the epoch secret in them, and that their recovery record is byte for
  byte the one that the key opened. The TPM loads the new sealed object under the SRK and verifies the new
  approvals. The first real unseal is the first sign-in, and the interface says so. The
  recovery key keeps working when that fails. The TPM part is the operation `Check`.
- **Forgotten again before the first sign-in (D4).** Then there are two complete sides and
  the counter has not moved. The newer side gives no renewal, but the older one does,
  because its approval and mark are of the counter of now. The older side therefore stays
  until the first sign-in, and the second renewal starts from it and replaces the newer one.
  Residual: a copy of the disk from between the two renewals opens with the first new
  password, also after the first sign-in, because both sets have the same generation and
  bound. It needs that copy, this TPM and a password that nobody ever signed in with.
  When the second write fails halfway and damages its place, neither new password counts;
  the original one and the recovery key do.
- A changed PCR 7, another TPM, or a counter above the stored bounds gives no
  renewal. Two complete sides give one only as described above. Those states need the full check of item 3 or the resume rule of item 6.
- Required tests: an unsigned approval for another PCR 7, one of an older generation and
  one below the counter are refused before anything is signed; a stored PAK that is not
  the one of this account, with a valid approval of its own, is refused before that too; a request with a TPM that is not Verified; a cut after each step of the
  request and of the renewal; a request without a recovery image that qualifies.

**Amendment of 31 December 2026: the PAK is an HMAC key, not a P-256 key.** Source:
[ADR-ECC-TRANSITION-20261231](ADR-ECC-TRANSITION-20261231.md).

- **Item 2:** the PAK is a keyedHash object with the scheme HMAC-SHA-256. Its attributes
  stay `sign | fixedTPM | fixedParent | sensitiveDataOrigin | userWithAuth | noDA`, with
  `restricted` and `decrypt` clear. Its authValue and its place under the SRK do not
  change. `PolicyAuthorize` accepts the ticket of such a key like that of a P-256 key.
- **Who can approve.** The TPM draws the key and never gives it out. The record on disk
  holds only the copy that the TPM wrapped. `Sign` needs the authValue, so only a holder of
  `U` can approve. `VerifySignature` needs no authValue and only answers whether the MAC is
  right. That the same key makes and checks a MAC therefore gives a checker nothing.
- **Releases** do not depend on this key. A signed update changes neither PCR 7 nor the
  approved values of PCR 13, and its authenticity stays with Ed25519 and ML-DSA-65
  together. No image contains a secret for approvals.
- **C3** reads HMAC with SHA-256 where it says ECDSA with SHA-256. The kernel offers no
  `TPM2_HMAC`, no general verification and no template of the caller.
- **Item 6:** a signature takes 32 bytes instead of 64. `O2STATE03` replaces `O2STATE02`,
  `O2APPR02` (at most 663 bytes) replaces `O2APPR01`, and the stored side gets version 2.
  Earlier versions were never released: they are refused and not converted, and such an
  account is reported as unreadable, never as absent. Where this file and the storage ADR
  write the earlier names, read these.
- **Still on a curve** (P-256 when this was written, P-384 since #2351)**:** the salted session. It is salted to the endorsement key, not to the SRK
  as the text above says. Someone who can break that curve and record the traffic between the
  processor and a separate TPM chip can derive the session key. From an enrolment they
  could read the authValues of the PAK, the EAO and the sealed object, and from an enrolment or an
  unlock they could test guesses of the user secret without the limit of the TPM. The HMAC key does not repair this. A virtual TPM has
  no such bus. Sign-in must not be called free of elliptic curves or quantum-safe.

**Second amendment of 31 December 2026: the TPM seals `U` under a mask.** Source:
[ADR-ECC-TRANSITION-20261231](ADR-ECC-TRANSITION-20261231.md), item 5.

- The sealed value is `U` XOR `HKDF-SHA-256(salt, IKM = user secret, info =
  "baryon-o2-seal-pad-v1" ‖ account id u64 LE)`, with the salt of the sealed object's
  authValue. Every sealed object has a new salt, so no pad is used twice. A secret change
  and a new enrolment on another TPM, both not built yet, must draw a new salt too.
- `U` stays the same random value. The recovery key, the PAK, the EAO and the data keys do
  not change, and the TPM still limits guesses for someone who has only the disk.
- **Limit.** Someone who broke the session and has the disk can test guesses of the user
  secret at the speed of HKDF. A weak user secret falls. A slow derivation is a separate
  decision: [ADR-PASSWORD-DERIVATION-20261231](ADR-PASSWORD-DERIVATION-20261231.md), which replaces the user
  secret here and in the authValue by a key from Argon2id, and `O2SEAL03` by `O2SEAL04`.
- `O2SEAL03` replaces `O2SEAL02`, with the same layout. The earlier version was never
  released: it is refused and not converted. The stored side gets version 3.

**Third amendment of 31 December 2026: C2, C6 and C7 before a physical TPM.** Source:
[ADR-TRIAL-INSTALLATION-20261231](ADR-TRIAL-INSTALLATION-20261231.md), items 1 to 3.

- **C2:** `MARK_VERIFY` is not a separate operation yet. `Renew` verifies the mark. The
  separate operation comes with the full check after a changed PCR 7.
- **C6:** `NV_UndefineSpace` is allowed inside `DefineEpoch` only, as described there.
- **C7:** in an ordinary start the kernel takes the enrolment right back at the first
  successful `Unseal`, for the rest of that start. Built on 31 December 2026.
- **Item 8** does not change. Item 5 of that file is an exception for one trial computer,
  approved by the project owner on 31 December 2026. Every other device keeps item 8.

**Amendment of 1 January 2027: a start whose PCR 7 changed.** Decided by the Builder
workstream. A firmware update that changes the Secure Boot lists gives another PCR 7. No
stored approval names it, and `Renew` refuses it, so until now nothing opened the account again.

- **A local check in the place of item 3.** Item 3 asks for a signed list with the PK, KEK
  and `db` of a system. No such list will exist for every maker of computers. For this
  case, and for a later enrolment of existing data on another TPM, the loader establishes:
  1. the event log of the firmware replays exactly to the PCR 7 of now, and the data of every
     event that the loader interprets has the digest in the log. The replay alone proves
     digests and not the names in the data;
  2. Secure Boot is on, and not in setup or audit mode;
  3. every certificate or hash that admitted something in this start is one that the loader has
     compiled in, or was already in the last approved state. When another one is there, the
     page names it and the person decides. It is never a silent yes. This includes drivers and
     the firmware of cards, which often have another certificate. Looking only at what
     admitted our loader says too little: someone at the computer can add a certificate of their
     own and have a program of their own load our loader, or sign our loader with it. After one
     approval that program can reach the same PCR 7 by itself, with PCR 13 still zero.
     The certificate of the loader must sign nothing but our loaders, for the same reason;
  4. whether the list of revoked programs lost entries since the last approved state. When
     it did, or that cannot be told, the page says so and the person decides, as item 4
     allows in recovery. It is never a silent yes.
  The minimum versions of item 3.3 are not part of it. They stay with the version
  rules of the loader for a release and a recovery image, and this operation lowers none.
- **Open, before the loader makes this check:** where the last approved state is stored. The mark
  has zeros in its place today and `Reapprove` copies them. So the answers to 3 and 4 would
  always be "cannot be told", and a question that always comes protects nobody. When the mark gets
  that state, the request of `Reapprove` changes with it.
- **Who signs.** The loader gives the kernel the PCR 7 that it checked. The kernel compares
  it with its own reading and signs nothing without it. The sign-in service has no say in it.
- **One operation, `Reapprove`.** It is `Renew` with the stored PCR 7 in the request. The
  PAK is proven first, and then the TPM verifies the stored approval and mark at the counter
  of now, for that stored PCR 7. A false one has no signature that verifies, so the
  argument gives the caller nothing. Then the kernel signs for the PCR 7 of now and the
  counter plus one.
- **The password stays.** The caller chooses between the same sealed object with its
  generation, and a new password with the next generation. Nothing else. The recovery key is
  needed in both cases.
- **Another try before the first sign-in** starts from the older side, as with `Renew`, with the
  PCR 7 that it names. The older side also still opens when the firmware goes back.
  Residual: both results count one epoch further than the counter. A copy of the disk from
  between two tries therefore opens with the password of the first try, also after the first
  sign-in. When the second try changed a forgotten password, that is the old password.
  It needs that copy, this TPM and a start with the PCR 7 of the first try.
- **A password that was just replaced does not come back.** After a `Renew` without a sign-in
  the newer side has the new password, and a change of PCR 7 then makes the older side the
  start of the next try. Keeping its password would bring the old one back. So
  the service asks for a password when the other side has a later generation. The caller that
  cannot read the other side because of a disk error also asks for one, or stops. Someone who
  writes the disk can remove that side, as after `Renew`; the recovery key is still needed.
- **Security keys** do not exist in the product yet. When they do, a start with a changed PCR 7
  must not end them: this operation then also verifies and signs the approval of their share.
- **State.** The operation exists in the driver and in the sign-in library, with tests on a
  simulated TPM. No loader makes the check, and no kernel offers the operation:
  `Op::from_raw` does not know its number. The change that adds it there also adds it to
  `kernel_core::auth_tpm::renews`, so that only a recovery environment offers it. Which certificate the loader has compiled in waits
  for the decision on who signs the loader.

**Second amendment of 1 January 2027: the disk in a computer with another TPM.** Decided by the
Builder workstream. The computer broke, or its TPM was cleared. The disk and the
recovery key are left, and nothing in the new TPM knows the account.

- **What stays and what is new.** `U` stays, and with it everything that it opens, the account
  number, the name and the recovery record. The PAK, the EAO, `E`, the epoch index, the
  sealed object, its salts and the password are new. Blob generation and set number go up by one.
- **One operation, `Adopt`.** `Renew` and `Reapprove` start from a stored approval that this TPM
  verifies. Here there is none. So the kernel signs only with a PAK that it saw made in the same
  start, for the epoch number that it saw defined after it, and only for the PCR 7
  that the loader checked (first amendment of this date). `Approve`, `Mark`, `Unseal` and
  everything for an ordinary start stay closed in the recovery environment.
- **Not on the same TPM.** When the index that the set names is in this TPM, the
  service refuses. A counter above every bound then means an old copy of the disk, and
  accepting it here would make that copy count again. This stops a mistake, and someone who
  only puts an old copy on the disk of an owner who then types the recovery key. It does not
  stop someone who can also send commands to the TPM or answer for it: the owner
  password of the TPM is empty, so that person can remove the index first. Nor does it stop
  someone who has the recovery key, because the copy can go through another TPM and back. A
  record cannot lie about the index, for this reason:
- **`O2SEAL05` replaces `O2SEAL04`**, with the same layout. `E` is now sealed with the Name of the
  epoch index as additional data, and that Name has the number in it. Without `U` nobody can make a
  set name another counter. The earlier version was never released: it is refused and not
  converted. The stored side gets version 5.
- **The trust state is not copied.** No TPM here can verify the old mark. A set whose mark has
  anything but zeros for that state is refused. When the mark gets that state, this operation
  takes it from what the loader verified and never from the record.
- **Another disk in the same computer.** A number with an index is never taken, also when the
  disk does not know it, because that index can hold the account of another disk. The kernel
  sees to it: in a recovery start `DefineEpoch` removes nothing (`Exchange::only_new`).
  When this TPM is not registered and `FLOOR` is gone, a recovery start first removes all eight,
  after the check whether this disk belongs to this TPM and after the person confirmed it. With
  an intact `FLOOR` it removes none: then only the variables of the firmware were lost, and the
  indices can belong to accounts that still work. Gone means that the TPM says that `FLOOR` is
  not there; one that is damaged, never written or not readable removes none (changed by the third
  amendment of this date). That is a step of
  the kernel of its own, not built yet; the change that builds it also amends C6, which now has
  one place that removes an index.
  The cost: after every failure between the making of the index and the storing of the set, such
  as a power cut, that number stays in use. So the kernel that offers this refuses `CreatePak` in a
  recovery start without a checked PCR 7. There are eight. When none is free the service makes nothing and says so;
  the page then names what it costs to free one, and the person decides.
- **Limits.** The old computer, when its TPM still works, opens its own copy of the disk with
  the old password. New keys for the files protect what is written later; that is another
  change. The recovery key without the disk gives nothing: it is no backup. On a TPM that never
  had the account nobody can see whether the disk is an old copy. And each try has its own
  counter, so the sign-in after the last try does not end an earlier try that was also stored.
  A copy of the disk from between the two still opens on this TPM with the password of that
  try. Removing the index of that earlier try ends it, and no code does that yet.
- **State.** In the driver and in the sign-in library, with tests on simulated TPMs. No loader
  makes the check and no kernel offers the operation. The change that adds its number to
  `Op::from_raw` also adds it to `kernel_core::auth_tpm::renews`, and lets the recovery
  environment offer `CreatePak`, `CreateEao`, `DefineEpoch` and `EpochAdvance` for this only.
  How a loader lets an installed disk start on a TPM that it does not know is decided in
  ADR-TPM-RECOVERY-PROOF-20270101, and not built.

**Third amendment of 1 January 2027: a damaged `FLOOR` or policy record counts as gone.** Decided by
the Builder workstream after an independent AI reading. The second amendment removes no epoch index
when `FLOOR` is damaged or never written. That left such a computer without a way back, and it
protected nobody, because whoever can damage `FLOOR` can also remove it. The policy record
`0x0100B306` gets the same rule as `FLOOR`: without it somebody could bring back an older policy
beside an account that still opens. Item 4 of ADR-TPM-RECOVERY-PROOF-20270101 now says what missing
and damaged mean. The recovery start removes the eight indices when one of the two is missing or
damaged, still only after the person confirmed it. A TPM that gives an error or does not answer
removes none. Not built.

**Fourth amendment of 1 January 2027: C6 for the kernel step.** `NV_UndefineSpace` is now allowed in three
places, all on fixed indices: `DefineEpoch` in an ordinary start, on the one number it makes again;
`MakeRoom`, on the eight epoch indices under the condition of the third amendment; and `Prove`, on
`0x0100B307` only. `NV_Write` is allowed in `Prove` only, and `NV_Read` there and in `MakeRoom`. The
kernel step of the second and third amendment and the proof of ADR-TPM-RECOVERY-PROOF-20270101 are built
and tested on simulated TPMs. They wait for a record of the loader that no loader writes yet, so no start
offers them. `Reapprove` and `Adopt` wait for the same record. Where the earlier amendments say that
`Op::from_raw` does not know a number, or that this step is not built, this one replaces them.

`Adopt`, `MakeRoom` and `Prove` need the enrolment right of C7. For their limit see limit 7 of
ADR-TPM-RECOVERY-PROOF-20270101.

**Rollback:** revert this file. O2 then falls back to item 3 of the O2
decision (a fixed `PolicyOR` over PCR {7, 13} with `PolicyAuthValue`) without
recovery. A PCR 7 change then means data loss for domain 1. The FR-S02 row
stays open.

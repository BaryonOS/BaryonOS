# S09 external security review scope (part B of the combined package)

**Status: PREPARED, NOT SENT. Orientation only; the audit itself waits for a
frozen baseline (see below).** Prepared under owner decision S09-R8 of
2 December 2026 (#610, recorded by the PR guard; formalised by G in
ADR-S09-R8). The scope text comes from Specialist S; Specialist B assembled
the package. Nothing here is an acceptance, an activation or a commitment.

[Technical AI review](../decisions/ADR-SECURITY-REVIEW-PHASES-20261219.md)
may proceed on individual changes. The independent human review of the
frozen implementation remains open and is required before production activation.

## Relation to B05 (part A)

The combined external review package has two parts with separate scopes and
separate conclusions:

| Part | Subject | Brief | Baseline |
|---|---|---|---|
| A | B05 kernel and service trust boundaries | [B05-EXTERNAL-REVIEW-PACKAGE.md](B05-EXTERNAL-REVIEW-PACKAGE.md), [scope.json](scope.json) | main `6d1cfe01`, or the commit the reviewer pins |
| B | S09 backup, recovery and data export | this file | a frozen commit named by S and B when the precondition below holds |

- A reviewer may quote, perform and report either part alone. A finding in
  one part never closes or blocks the other part's conclusion, unless the
  reviewer shows that it crosses the boundary between them.
- B05 is not delayed for S09. When part A is ready first, it is reviewed
  first.
- Specialist B stays responsible for the internal per-PR security review.
  Internal and AI reviews never count as the independent review.

## Subject

S09 "Backup, recovery and data export": a user creates, verifies, restores and
exports independent recovery copies on a separately selected destination
disk, with explicit, scoped and revocable per-user consent.

Canonical specification:
[S09-DESTINATION-SERVICE.md](../implementation/S09-DESTINATION-SERVICE.md)
(staged route R1–R8 in section 8.2, negative test matrix N1–N37 in section 6,
owner items O1–O18 in section 8.1), with
[S09-ARCHIVE-V2.md](../implementation/S09-ARCHIVE-V2.md),
[S09-CATALOG-V2.md](../implementation/S09-CATALOG-V2.md),
[S09-RESTORE-FIDELITY.md](../implementation/S09-RESTORE-FIDELITY.md) and
[S09-L2-PROVENANCE.md](../implementation/S09-L2-PROVENANCE.md).

## In scope

1. **Destination service core** (`services/destination/`): catalog codec,
   mount rule, state machine, wire codec and write path, including crash and
   cache-loss ordering (N11, N12, N25).
2. **Volume-service endpoint bindings**: read-only and create-only bindings
   (R4, N19 and N20) and the archive verification link
   (`volume_core::archive::verify`).
3. **Binding lifecycle**: binding, UNBIND, revocation and rebinding of
   destinations and their live lanes (R5, R6); foreign, full, replayed,
   corrupt and out-of-scope destinations.
4. **Trusted dialog and remembered permission** (R7): opt-in consent,
   revocation of live lanes and volume-side bindings, label isolation against
   bidirectional-text spoofing, and the O17 (b) portal trailer comparison
   across a reboot (N37 (c)).
5. **Owner binding per backup registration** (O12) against the profile, key
   and encryption contracts. An owner field is not evidence of encryption.
6. **FORMAT entropy route and kernel write latch** with the once-per-boot rule
   (O13, N32), together with the kernel evidence from Specialist K.
7. **Independent oracle** `tools/destination_disk.py` and its differential
   against the core (R3), as a check on the checks.

## Out of scope for part B

- Key hierarchy and cryptographic primitives: part A and the B track.
- Kernel isolation in general: Specialist K, and part A boundaries.
- Physical-hardware evidence: Specialist H, later.
- User-interface visual design beyond the trust properties in item 4.
- Production activation. The review informs the owner's decision; it does not
  authorise activation.

## Audit baseline and precondition

- Reviewer orientation on the public specification may start now.
- The audit itself runs only on a frozen commit at which R4–R7 and O12 are
  implemented and the native QEMU evidence of R8 passes. S and B name that
  commit together; the guard verifies it on `main`. Work that lands after the
  freeze is outside the reviewed baseline until a delta review covers it.
- A machine-readable inventory like [scope.json](scope.json) is added for
  part B at the freeze, when the file set is stable. Until then this file is
  the scope.

## Deliverables (part B)

The deliverables, disclosure route and independence rules of part A
(sections 6 and 7 of the B05 brief) apply unchanged, with a separate
conclusion for part B. In addition, part B asks for:

- the reviewer's judgement whether consent is understandable, explicit,
  scoped and revocable as implemented, not only as specified;
- any path by which a destination is written, bound or exported without a
  current consent record.

## Constraints

- Public repository material only. No private data, confidential evidence or
  information about the owner's private infrastructure is shared
  (ADR-HW-PRIVACY-ISOLATION-20261202).
- Every grant stays test-only until the owner's written GO, recorded as an
  ADR. Production activation is never performed autonomously.
- S09 is accepted only when the user functionality is available and verified
  and every acceptance condition is met. A merge, a test-only implementation
  or an AI review is not sufficient.

# ADR-TPM-RECOVERY-PROOF-20270101 — The recovery key is enough on a new or cleared TPM

**Status:** accepted, 1 January 2027. The project owner decided the question in "Owner
decision". The Builder role decided the form below, with AI readings and no human audit.
**Nothing here is built or tried.** It is required before the first installation that is kept,
and no part of it belongs in a trial image.

## Owner decision

On 1 January 2027 the project owner was asked whether a person may recover a computer with a new or
cleared TPM with the recovery key, without a signature of the project. The answer was: "Ja,
herstelsleutel is genoeg" (yes, the recovery key is enough). The consequences under "Limits that
stay" were part of the question.

This changes one condition of 26 November 2026 (REL-05 section 7.9): that recovery is
"independently authorised" when every record of freshness is lost. The rest of that decision
stays: no automatic registration, a matching endorsement key alone proves nothing, the highest
version floor that is left is kept, and user data is untouched.

## Context

After a new TPM, a cleared one or lost firmware variables the loader knows no registration, and it
starts only the recovery environment. The recovery key opens the account there
(ADR-O2-RECOVERY-20261210), but the loader cannot see that it did. REL-05 section 10.5 wanted a
record that the project signs for each such computer. Then somebody must be able to sign at any
time, every person needs a second device, and nobody can recover when the service ends.

**Decision:** The kernel of a recovery start writes a proof in one index of the TPM after the
recovery key opened an account. At the next start the loader registers the TPM from that proof.
It replaces the signed recovery record, its serial numbers and its staging on the disk for the
product.

**1. The order on the screen.** The recovery environment says what changed before it asks for the
recovery key, and never starts this by itself.

- Another TPM, or a cleared one: "The security chip of this computer was replaced or cleared. Go on
  only if you did this, or had it done." The first question is whether that is so. "No" and "I do
  not know" are as easy to choose as "Yes". They write nothing, and the screen says that the files
  are still there and that somebody may have changed the computer.
- The same TPM without its records: the screen says that, and that it cannot see whether this disk is
  an old copy. It asks the same way whether the person knows the cause.
- Was the old computer stolen? Then this does not lock it, and the screen says so.

**2. The proof.** An ordinary index at `0x0100B307`, without protection against wrong attempts and
without a write lock. Its write policy names PCR 7 of now, PCR 13 of a recovery start and
`PolicyCommandCode(NV_Write)`. The kernel fills in everything and the sign-in service nothing:

- the format and the Name of the endorsement key;
- the version of the running recovery image;
- the root number, version and digest of the policy of this start;
- the number and the Name of the epoch index of the account.

The kernel writes it once in a start, in one command, only after `Adopt` and `Check` succeeded in
that start. When only the firmware variables were lost, no keys are made: then it writes only after
the TPM verified the stored approval and mark of the account, and names the index that it verified.
A counter above every bound is refused there, as in ADR-O2-RECOVERY-20261210.

**3. PCR 7 first.** The kernel and the loader use the proof only for a PCR 7 that passed the check of
the first amendment of 1 January 2027 in ADR-O2-RECOVERY-20261210.

**4. When the loader uses it.** Only when this TPM has no complete registration. It reads the Name,
the content and PCR 7 in one proven session and computes the expected Name itself. An index with
another policy, never written, or for another TPM registers nothing. On a registered TPM the loader
removes a proof and uses nothing of it. An installation medium refuses a TPM that holds one.

Records that are there but damaged, or behind the UEFI variable, are not a missing registration. This
route does not apply to them and removes nothing. **Open:** how a person gets such a computer back.
That needs its own text here before the first installation that is kept.

**5. Nothing that is left goes down.**

- The floor becomes the highest of the UEFI variable, `FLOOR` in the TPM and the minimum in the
  loader. A refused version stays refused.
- Only when the variable and `FLOOR` are both gone, the version of the recovery image in the proof
  counts as well. A slot must then hold a verified release of at least that version. Otherwise the
  loader writes nothing and says what is missing.
- The policy is the highest of what is left and the one in the proof, compared as in item 3 of
  ADR-B03-PRODUCT-POLICY-20261231. The loader must find it with that digest.

**6. Epoch indices.** With `FLOOR` in the TPM nothing is removed, because the indices can belong to
other accounts. When this TPM is not registered and the TPM says that `FLOOR` is not there, the
recovery start first removes `0x0100B320` to `0x0100B327`, as the second amendment of ADR-O2-RECOVERY
says. The loader then registers only when the one epoch index in the TPM is the one in the proof and
no other index of ours is there, apart from the proof and what this registration wrote itself. Every
other account then needs its own recovery key once. Without this rule somebody could remove `FLOOR`,
make an account of their own with an older recovery image and get a lower floor, while the account
of the owner still opens.

**7. The end.** The loader writes the registration, the floor and the policy records, then removes the
proof and reads back that it is gone. Only then is the registration finished. Each step can be
repeated after a power cut. A proof that stays would be a stored permission to lower the floor.

**8. A disk in a computer that is already registered** needs no proof. The registration, floor and
policy are those of that computer and do not change. When the release on the disk is below that
floor, nothing starts. The screen says that a newer installation medium is needed and that the files
are still there.

**9. Without the recovery key** nobody can open the files on a new or cleared TPM. The page that shows
the key says so, and also that the key is no copy of the files.

## Limits that stay

The first two come from this decision. A signature of the project would stop them for as long as its
key is safe. The others hold with such a signature too.

1. Somebody who can enter the firmware setup or reach the TPM itself can make a false proof. That
   registers the computer. It opens no files. Such a person can already write the registration and
   the floor directly.
2. When every record of the version is gone, an older genuine release with known faults can start
   again. The minimum in the loader and the minimum of the policy that the loader finds still hold.
3. A false TPM, or a device between the TPM and the board during this start, gets what is sealed. With
   a copy of the disk somebody can then try to guess the new password, slowed only by the password
   derivation. The question of item 1 is the only defence.
4. An old copy of the disk cannot be recognised on a new TPM.
5. An old computer that still works opens its copy of the disk with the old password.
6. PCR 7 says which certificate admitted the loader. When programs of others have the same signer,
   it says less. Who signs the loader is still open for the project owner.

## Rejected

- **A record signed by the project for each computer:** see Context.
- **A token on the disk with its hash in the firmware:** every program that starts on the computer can
  write both.
- **Only an installation medium:** it needs a second computer, and it does not prove the recovery key.

## Order

1. The decision of the loader and the proof as a host model, with every power cut.
2. The kernel step of item 6, the proof and the check of PCR 7.
3. The loader, together with the policy records of
   [#1344](https://github.com/BaryonOS/BaryonOS/issues/1344).
4. The pages, and trials in a virtual machine.

The Builder and the independent reader read every part. A physical TPM needs a separate approval of
the project owner.

## Required tests

- A new TPM, a cleared one, and lost variables on the same TPM, each alone and together with a changed
  PCR 7: one recovery key is enough, and every file still opens.
- "No", "I do not know" and a wrong recovery key: nothing is written.
- Refused, and nothing registered: a proof with another policy, never written, written in an ordinary
  start, or for another TPM; a PCR 7 that did not pass the check; an old disk on its own TPM.
- A proof left behind on a registered TPM, and one that cannot be removed: never used.
- A higher floor or a refused version in the variable or in the TPM: it stays. A newer recovery image
  than the confirmed release: that release still starts, or nothing is written.
- `FLOOR` removed with the index of an owner left in place: no lower floor, and the owner then needs the
  recovery key. With `FLOOR` intact: no index is removed.
- Two accounts one after the other, and a disk in a registered computer.
- A cut at every TPM command, every write to the disk and every write of the loader.

**Rollback:** before the first kept installation: revert this file and its references. The signed record
of REL-05 section 10.5 then applies again, which needs an owner decision on who signs. After it, only
a new decision can change this, because people rely on the recovery key.

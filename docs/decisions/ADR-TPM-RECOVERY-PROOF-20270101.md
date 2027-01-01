# ADR-TPM-RECOVERY-PROOF-20270101 — The recovery key is enough on a new or cleared TPM

**Status:** accepted, 1 January 2027. The project owner decided the question in "Owner
decision". The Builder role decided the form below, with AI readings and no human audit.
The loader model of items 4 to 7 exists, and so does the kernel part of items 2 and 6, both only tried on
simulated TPMs. **No loader uses any of it yet.** It is required before the first installation that is kept,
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
- The same TPM with records that are missing, damaged or behind: the screen says that, and that it cannot
  see whether this disk is an old copy. It asks the same way whether the person knows the cause.
- Was the old computer stolen? Then this does not lock it, and the screen says so.

**2. The proof.** An ordinary index at `0x0100B307`, without protection against wrong attempts and
without a write lock. Its write policy names PCR 7 of now, PCR 13 of a recovery start and
`PolicyCommandCode(NV_Write)`. The kernel fills in everything and the sign-in service nothing:

- the format and the Name of the endorsement key;
- the version of the running recovery image;
- the root number, version and digest of the policy of this start;
- the number and the Name of the epoch index of the account.

The kernel writes it once in a start, in one command, only after `Adopt` and `Check` succeeded in
that start. When the epoch index of the account is still there, as after the loss of only the firmware
variables, no keys are made: then it writes only after the recovery key opened the account and the TPM
verified its stored approval and mark, and names the index that it verified. The password is not enough:
in a recovery start it opens nothing, so only the recovery key gives the secret that uses the key of the
account.
A counter above every bound is refused there, as in ADR-O2-RECOVERY-20261210.

The value of PCR 13 in a recovery start comes from a public text. So every program that starts with the
same PCR 7 and PCR 13 still at zero can write a proof. The policy keeps an ordinary start and another
PCR 7 out, and nothing more (limits 1 and 6).

**3. PCR 7 first.** The kernel and the loader use the proof only for a PCR 7 that passed the check of
the first amendment of 1 January 2027 in ADR-O2-RECOVERY-20261210.

**4. When the loader uses it.** Only when this TPM has no complete registration. It reads the Name,
the content and PCR 7 in one proven session and computes the expected Name itself. An index with
another policy, never written, or for another TPM registers nothing. On a registered TPM the loader
removes a proof and uses nothing of it.

A registration is **complete** when all of these are there: the UEFI record `REGISTERED` with the
endorsement key of this TPM, the UEFI floor, and `TRIAL`, `CONFIRM`, `FLOOR`, `GEN` and the policy
record `0x0100B306`, each with its own public area and, except `CONFIRM`, with valid content. No record in the TPM is
behind, and no record `PENDING` of an installation medium is left. In a registration that is not
complete a record can be:

- **Missing:** the TPM says that the index is not there, or the variable is not there. After a clear every
  index is missing, also when the variables still name them.
- **Damaged:** the TPM answers in a proven session, but the index has another public area, was never
  written although it must be, or its content is no valid record. A damaged variable too. It counts as
  missing. Whoever can damage a record can also remove it, so it deserves no more trust.
- **Behind:** a valid record in the TPM that is lower than its UEFI copy, and not the unfinished raise of
  the floor that REL-05 section 7.3 finishes by itself, nor the repair of item 3 of
  ADR-B03-PRODUCT-POLICY-20261231. It counts as a record, and it only goes up.

A TPM that does not answer, gives an error or cannot prove its identity belongs to none of these. It is
a fault, and nothing is written. Nothing is repaired or removed without a genuine proof, so never
automatically.

`FLOOR` and the policy record together are the **base**. It is intact only when both are valid.

A recovery image must be able to start before there is a proof, also beside a damaged `REGISTERED` or a
`PENDING` that is damaged or belongs to another medium. Today the loader stops there. It then starts no
release and writes nothing. An unfinished installation of this disk, with the token of its own medium,
still goes first.

**5. Nothing that is left goes down.**

- The floor becomes the highest of the UEFI variable, `FLOOR` in the TPM and the minimum in the
  loader. When the base is not intact, the version of the recovery image in the proof counts as well,
  also when the variable is there: a false low variable must not help.
- A refused version stays refused. A trial that used all its attempts without a confirmation counts as
  refused too. The floor never becomes such a version, unless `FLOOR` confirms it, or the variable when
  there is no valid `FLOOR`. Otherwise the lowest release above it that is on the disk becomes the floor.
- The policy is the highest of what is left and the one in the proof, compared as in item 3 of
  ADR-B03-PRODUCT-POLICY-20261231. The loader must find it with that digest.
- Before the first write two things must be on the disk, both verified under that policy: a release that
  the loader would start at that floor, and a recovery image at or above the version of that release, because
  a release above the floor starts as a trial, and that waits for such an image. Beside an open trial whose
  release is gone, a lower release does not count: the next start would refuse it. The recovery image may still
  be in its inbox. Then the loader first puts it in a recovery slot, as at a first registration, and
  reads it back. When one of the two is missing, the loader writes nothing and says which version is
  needed. Without this check a registration could end complete on a computer where nothing starts.
- The UEFI variable is not authenticated, and the floor in the TPM never goes down. So a false high value
  in the variable must not reach the TPM. Clearing the variable ends it. Then the registration is no
  longer complete, and the person needs the recovery key once.

**Open:** how an installation medium puts a missing version on a disk that already has an installation.
That is the repair from a medium, a design of its own. Until it exists, such a person can
only get the files out through the recovery environment (ADR-B03-PRODUCT-TPM-20261217).

**6. Indices that are left.** With an intact base every valid index stays, because it can belong to
other accounts; there can be more than one epoch index. Only what is missing or damaged is made
again, and what is behind is raised.

Without an intact base the indices of this system are made new, in two steps:

- The recovery start first removes `0x0100B320` to `0x0100B327`, after the person confirmed it, and only
  then opens the account (second amendment of ADR-O2-RECOVERY-20261210). Every other account then needs
  its own recovery key once.
- The loader continues only when the one epoch index in the TPM is the one in the proof. It first writes a
  valid `TRIAL` again as a new one that keeps only the highest refused version, so that a cut does not
  lose it. Then it removes `CONFIRM`, `FLOOR`, the policy record, `LREC`, the anchor domains and everything
  that is damaged. `GEN` stays when its public area is right, because its value says nothing. The anchor
  domains start again from the beginning, and network permissions are not restored (REL-05 section 10.5).
  Every removal comes before the first index is made. An index whose public area is right can also be
  written over, and one that already has exactly the content of a new one stays. Otherwise a start after
  the new policy record, with `FLOOR` still to come, would remove that record again without end.

Without this rule somebody could remove `FLOOR`, make an account of their own with an older recovery
image and get a lower floor, while the account of the owner still opens. The same holds for the policy
record: with an older policy a release key counts again that was revoked since.

**7. The order of the writes.** After the check of item 5 the loader:

1. removes `REGISTERED`, and then a `PENDING` that is left, when there is one. In the other order an
   unfinished registration would look finished;
2. writes the policy and then the floor in the UEFI variables and reads them back, so that a cut after it
   loses no value;
3. does item 6, and makes and writes every index that is missing, damaged or behind, with the policy
   record before `FLOOR` and `FLOOR` last;
4. reads everything back in a proven session;
5. writes `REGISTERED`. This makes the registration complete;
6. removes the proof and reads back that it is gone.

The loader looks again at everything before each write and does the one write that comes next. So a start
after a cut needs no memory of what was done, and ends like a run without a cut. The number of writes in
one start has a fixed limit, for a TPM or firmware that does not keep what it gets.

While a proof is there and the registration is not complete, no release starts. A proof that stays would
be a stored permission to lower the floor, so a registered computer starts no release before it is gone.

An installation medium does not install while a proof is there. It says what the proof is, and removes it
when the person chooses that. Then it judges the computer as without one. The removal lowers nothing. A
person who still wants the disk starts that disk instead.

**8. A disk in a computer that is already registered** needs no proof. The registration, floor and
policy are those of that computer and do not change. When the release on the disk is below that
floor, nothing starts. The screen says that a newer installation medium is needed and that the files
are still there.

**9. Without the recovery key** nobody can open the files on a new or cleared TPM. The page that shows
the key says so, and also that the key is no copy of the files.

## Limits that stay

Limits 1, 2 and 7 come from this decision. A signature of the project would stop them for as long as its
key is safe. The others hold with such a signature too.

1. Somebody who can enter the firmware setup or reach the TPM itself can make a false proof. That
   registers the computer. It opens no files. Such a person can already write the registration and
   the floor directly.
2. When `FLOOR` or the policy record is gone and its variable is gone or falsely low, an older genuine
   release with known faults can start again, together with a recovery image and a policy of that age. The
   accounts that were in the TPM then need their recovery key. The minimum in the loader and the minimum
   of the policy that the loader finds still hold. A refused version is forgotten when `TRIAL` is gone.
3. A false TPM, or a device between the TPM and the board during this start, gets what is sealed. With
   a copy of the disk somebody can then try to guess the new password, slowed only by the password
   derivation. The question of item 1 is the only defence.
4. An old copy of the disk cannot be recognised on a new TPM.
5. An old computer that still works opens its copy of the disk with the old password.
6. PCR 7 says which certificate admitted the loader. When programs of others have the same signer,
   it says less. Who signs the loader is still open for the project owner.
7. The kernel cannot see the recovery key or the answer of the person. After new keys it has the word of the
   sign-in service for both. A sign-in service that is taken over in a recovery start can therefore prove an
   account of its own, and without an intact base remove the counters of the other accounts. That registers
   the computer and opens no files. With limit 2, an older release can then start. Every other account needs
   its own recovery key once.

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
- A proof left behind on a registered TPM: never used, and no release starts before it is gone. An
  installation medium with a proof there: no installation before the person had it removed.
- Each record missing, damaged and behind, alone and in pairs, with and without a proof: without one
  nothing is written. A TPM that gives an error: nothing is written, also with a proof.
- A higher floor or a refused version in the variable or in the TPM: it stays. A false high variable with
  no release at that version: the TPM stays unchanged. A false low one without an intact base: the version
  in the proof counts. A newer recovery image than the release, without an intact base: nothing is written.
- `FLOOR`, and separately the policy record with its variable, removed or damaged with every other index
  left in place: the account of the owner does not open without the recovery key, no older policy or
  floor counts beside an account that still opens, and the registration then ends complete. With an
  intact base and two epoch indices: both accounts still open, and no valid index is removed.
- No recovery image at the final floor, in a slot or in the inbox: nothing is written. One in the inbox
  only: it is in a slot before the first other write.
- A disk from another computer, beside a `PENDING` of another medium and a damaged `REGISTERED`: the
  recovery image starts, and no release does.
- Two accounts one after the other, and a disk in a registered computer.
- A cut at every TPM command, every write to the disk and every write of the loader.

**Rollback:** before the first kept installation: revert this file and its references. The signed record
of REL-05 section 10.5 then applies again, which needs an owner decision on who signs. After it, only
a new decision can change this, because people rely on the recovery key.

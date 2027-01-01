# ADR-B03-PRODUCT-POLICY-20261231 — A signed policy decides which release keys count

**Status:** Proposed, 31 December 2026, by the Builder role, after an independent AI security
reading. Nothing here is built. It is required before the first public release. The trial
installation does not need it. Source: [#1344](https://github.com/BaryonOS/BaryonOS/issues/1344#issuecomment-8253037727)
and its [readings](https://github.com/BaryonOS/BaryonOS/issues/1344#issuecomment-8253054985).

## Context

The product loader trusts release keys that are compiled in. An installed computer cannot learn that
such a key was lost or stolen. A TEST loader already reads a signed policy with the allowed keys, the
versions that each key may sign, and a minimum version. It takes that policy and one binding for each
image from files. A new policy would need a new binding for each installed image, and a binding is
signed by the same key as the image, so it stops nobody whom the policy does not stop.

**Decision:** The product loader checks every signed image under a policy that the root key signed. It
contains the root key and no release keys. Image bindings are not used in the product.

**1. Rules that replace the bindings.**

- A release is withdrawn by raising the minimum in the policy. The lowest accepted version is the
  highest of the UEFI floor, the minimum compiled into the loader and the minimum of the policy. It
  counts for release, recovery and installer images.
- A version number is never signed for two different images of one role. The release version registry
  of ADR-B03-PRODUCT-TPM-20261217 (owner decision 1) enforces it, for each role.
- A policy never lowers the minimum of the policy in force.
- The first public release supports one line of versions at a time (ADR-AUTOMATIC-UPDATES-20261231), so
  one minimum is enough. The policy format keeps a reserved area for rules for each line. It must be
  zero, and a loader refuses anything else. Such rules can come only after a loader that reads them
  (#2418).

**2. Places.** The update store has one inbox for a policy, which the update service writes, and two
places that only the loader writes. They exist from the first installable format that is kept; the
store is never converted.

**3. Two records.** The version and digest of the policy in force are kept in a UEFI variable, with
the attributes of the version floor, and in the TPM. The policy and both records also carry the number of
the root that signed it. It only rises and is compared before the version, so "higher" below means first a
higher root number and then a higher version. The first root has number 1. The loader takes the root number
only from a policy that the root with that number signed. How a new root arrives is in
ADR-LOADER-REPLACEMENT-20261231, item 10. A record only
selects: before it is used, and before the other record is repaired, the loader must have found a
policy with valid root signatures and exactly that digest.

| Found | The loader |
|---|---|
| A record without its policy | starts no image and changes no record. A medium with that policy can help |
| Both equal, policy found | uses it |
| One higher, policy found | uses it and, with a verified TPM, repairs the lower one. The TPM record goes up only under the checks of item 8 of ADR-LOADER-REPLACEMENT-20261231 |
| UEFI variable missing, TPM verified, policy found | uses it and repairs the variable |
| TPM verified and registered, its policy record missing | as `ANCHOR_LOST`; repairs nothing |
| Same root number and version, different digest | starts no image and changes no record |
| TPM absent, faulty, replaced or not proven; variable and policy present | uses it and starts what the class of ADR-B03-PRODUCT-TPM-20261217 allows. Absent or faulty: accepts a policy only as in item 7 of ADR-LOADER-REPLACEMENT-20261231. Replaced or not proven: accepts none |
| The same, variable missing | starts no release. A recovery image may start under the highest valid policy that the loader finds, at or above the minimum of item 4; the loader writes nothing. A first registration follows item 7 |

The UEFI variable is not authenticated. A false high version in it stops the start, but never reaches
the TPM record; clearing the variable ends it.

After a replaced TPM or motherboard, no running system can write these records: the variable is closed
after the start of the kernel, and PCR 13 closes the TPM records of the loader. The loader writes them at
the first start after the authenticated enrolment in the recovery environment, under the policy that the
recovery start used and never with a lower version than a record that is still there. Until then the
registration is unfinished, and not `ANCHOR_LOST`. Only an authenticated enrolment can make this state,
and the loader accepts it only with proof of that enrolment. A missing record, a cleared variable or a
changed disk never makes it; then it is `ANCHOR_LOST`. The form of that proof is in
ADR-TPM-RECOVERY-PROOF-20270101 (amendment of 1 January 2027).

The separate route for security updates without a working TPM, which the project owner required on
17 December 2026, is in ADR-LOADER-REPLACEMENT-20261231. Until it is built such a computer receives no new
policy.

**4. A lowest policy version in the loader.** Each loader carries the lowest policy version that it
accepts, as it does for images.

**5. Accepting a policy.** Only with a verified TPM, when no trial runs and no raise of the floor is
unfinished:

1. check the root signatures, a higher version, a minimum that is not lower, and that every key
   revoked in the policy in force is still revoked. A direct predecessor is not required, so a
   computer that missed policies takes the newest;
2. check that under the new policy the confirmed release in the slot at the floor and a recovery image
   may both start. An image on trial does not count;
3. write it to a free place, flush, read back and check;
4. write the UEFI variable and read it back. From here on the new policy counts;
5. write the TPM record and read it back in a proven session;
6. choose an image under the new policy. When no release passes, start recovery.

A refusal in step 1 or 2 changes nothing, is shown as a postponed security update with its reason, and
is tried again at every start. On a disk whose firmware does not pass a flush on, step 4 waits for a
start after a flush by the kernel (ADR-B03-RECOVERY-SLOTS-20261222, item 11).

**6. Two good copies.** At the first start after acceptance the loader writes the policy in force to
the second place, with a flush and a check. A copy with valid root signatures and the digest of the
record is accepted from either place, the inbox or an installation medium.

**7. Installation and registration.** An installation medium carries its own policy.

- On a computer with a record, a lower version is refused with the request to make a new medium. An
  equal version must have the same digest. A higher one counts for that start; only the installation
  or registration records it.
- On a computer without a record, the highest valid policy on the medium and the disk counts, at or above
  the minimum of item 4.
- The images and the policy used during a registration are checked. The policy record must exist
  before the registration counts as finished. A finished registration is not ended by revoking a key
  later.

**8. Keys.** The first policy names two release keys. The second is kept offline, apart from the first.

- The ranges of versions are whole lines (ADR-AUTOMATIC-UPDATES-20261231), do not overlap, and each
  has an end. The loader refuses a policy in which the ranges of two keys that are not revoked overlap. The range of a reserve starts above every end that any earlier policy gave, so no computer
  can have a floor above its first release.
- After a theft: a release and a recovery image signed by the reserve key install as an ordinary
  update; then a policy marks the stolen key as **revoked** and names a new reserve. Ending a range is
  never a revocation.
- A policy holds at most 14 keys and a revoked key keeps its place, in every later policy too
  (ADR-KEPT-DISK-FORMAT-20261231).

**9. No earlier loader.** A loader without these checks ignores them all. No loader with a production
signature is published before this is built. Replacing a published loader is
[#2418](https://github.com/BaryonOS/BaryonOS/issues/2418).

**10. A start without a verified TPM is not a normal sign-in.** An ordinary start then shows no field
for a password, a PIN or a recovery key, and says why. The recovery environment keeps the rules of
ADR-O2-RECOVERY-20261210: it accepts the recovery key on a working TPM, also a replaced one.

## Limit that stays

Somebody who can start their own code before the loader, or clear the UEFI variables, can put an old
record back. With the TPM off and an old disk, a **release** under the old policy then starts, not only
a recovery image. After a theft of a key it can be an image that the thief made. The TPM releases no
keys to it, but such an image can ignore item 10 and ask a person for a password or a recovery key.
This takes a stolen key and access to the computer. Items 4 and 10 make it smaller. No full remedy
without a TPM is known here.

An old medium can install an old release on a computer without a record, within item 4, until that
computer receives a newer policy.

## Open for the project owner, before the first public release

How the root key and the two release keys are kept, and how often a policy and a release list are
signed. A lost root key means that no policy can be made again without a new loader.

## Required tests

- A cut at every write and flush, before and after each record, and during a registration before and
  after the policy record.
- Each row of the table. A false high version in the variable leaves the TPM record unchanged. An old
  record written back with the TPM off starts at most what "Limit that stays" says.
- Refused: an older policy, the same version with another digest, a wrong root, one missing signature,
  a lower minimum, a revoked key that returns, a policy during a trial, and a policy that leaves no
  confirmed release or no recovery image.
- A computer several policies behind; revocation from the first policy; the last version of each key,
  followed by a release of the next key.
- A release, a recovery image and an installer signed by a revoked key, and a withdrawn image above the
  floor: refused.
- A replaced TPM, and a replaced motherboard without any record: the recovery key still works, and the
  loader writes both records at the next start. A cut before and between them starts that step again.
- Only the policy index removed from the TPM, an old disk put back and the variable cleared: no record is
  written.
- A medium with a lower, an equal and a higher policy; one unreadable place; both releases damaged
  directly after a new policy.

**Rollback:** Before a first public release: revert the change. After it, the loader cannot go back to
compiled-in release keys without giving up revocation; only a new decision may do that.

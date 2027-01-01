# ADR-SECURITY-KEY-RECORDS-20270101 — How security keys are stored beside the password

**Status:** Proposed, 1 January 2027 ([#2406](https://github.com/BaryonOS/BaryonOS/issues/2406)). The format is
host code with tests. No service reads or writes it, and no account has keys.

**Decision:** An account with security keys gets one more record for each of its two sides, `O2KEYS01`. The four
records of ADR-O2-RECOVERY-20261210 do not change, and an account without keys keeps the bytes that it has.

1. **Two layers.** The TPM holds one random secret for all keys of the account, the share. It opens the outer
   layer of each key's slot; the answer of the key itself, which needs its PIN and a touch, opens the inner layer
   and gives the secret of the account. Neither the computer nor the key opens anything alone.
2. **Ending a key** makes a new share and seals the outer layer of the other keys again. They do not have to be
   present, so the inner layer names the account, the slot and the credential, but not the share.
3. **A share has a random id**, not a number. It is part of what the TPM has to see approved.
4. **No slow derivation.** What a key returns is 256 random bits. The derivation of
   ADR-PASSWORD-DERIVATION-20261231 is for what a person can remember.
5. **Place.** Objects 22 and 23, which ADR-VOLUME-PARTITION-20261227 reserves. The record has 2,676 bytes and fits one
   block. All four slots are always sealed, so the disk does not show how many keys there are.
6. **The side names it.** Version 6 of a side is version 5 with a flag and the digest of the record of the keys.
   An older release calls it newer and writes nothing. The flag says that the account has no password. It stands in
   the side, so that damage to the record of the keys never leads to a password field that nothing opens.
7. **Order.** The record of the keys is stored before the side. When it is damaged, the keys cannot be read and the
   password and the recovery key go on; the choice between the two sides does not depend on it.
8. **One operation for every change.** Adding the first key, ending a key, and a new password or none all go through
   `Change` of the TPM driver. It approves the password object and the share again for the next value of the epoch
   counter, so what was left out ends when the counter moves. Every write that changes `O2APPR02` also writes the
   record of the keys, because the signatures of the share follow the order of its entries.
9. **Who may change.** Only the sign-in service, in an ordinary start, with the secret of the account from an opening
   that the person just did for it. It never uses the one that an open session holds. A new object is opened once
   before anything is stored, and the TPM verifies every new signature of the password object, also when it stays.
   A change that would leave neither a password nor a key is refused.
10. **An account without a password** keeps the same four records. Its password object has a random key that nobody
    keeps.
11. **Full renewal.** `Replace` and `protector::keys::replace` make the whole next set for a new root secret: a new
    PAK, password object, share, slots and recovery record. The epoch index and its authority object stay, as item 6 of
    ADR-O2-RECOVERY-20261210 says. It stays within that item and adds no second mechanism.
    Who still holds the old root secret can move the epoch counter until the next set is stored and settled. That
    closes the account and opens nothing. A new root secret or paper key that is the old one is refused.
12. **Keys go on after an update of the firmware.** `Reapprove` also approves the share for the new PCR 7, after the TPM
    verified its stored approval. It never makes a share. When a later change was stored that nobody signed in with yet,
    the keys of before do not come back. In another TPM (`Adopt`) no key can go on, because the share is lost with the
    old one: the password and the paper key go on, and keys are added again.
13. **The kernel lets an account change in a confirmed ordinary start, without the enrolment right.** That right ends at
    the first sign-in, and a change comes after it. So the operations that make the new objects and the two that sign
    a change are open to the sign-in service once the kernel read `P_CLOSED` itself, and never in a trial start. What
    makes an account keeps the right. A full renewal signs only with the last PAK that the kernel saw made in this
    start, for one use and by the same process without a lock between (`docs/contracts/TPM2-CRB.md`). This is in the
    kernel feature `security-key` only.

Before an account can have keys: the sign-in service, also for the full renewal of an account, and the rule
of two keys before a password goes away.

**Rollback:** Revert. Nothing stored uses it.

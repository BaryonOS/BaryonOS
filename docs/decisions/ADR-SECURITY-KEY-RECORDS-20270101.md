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
6. **The side names it.** Version 5 of a side is version 4 with a flag and the digest of the record of the keys.
   An older release calls it newer and writes nothing. The flag says that the account has no password. It stands in
   the side, so that damage to the record of the keys never leads to a password field that nothing opens.
7. **Order.** The record of the keys is stored before the side. When it is damaged, the keys cannot be read and the
   password and the recovery key go on; the choice between the two sides does not depend on it.

Before an account can have keys: the two TPM operations for the share, the sign-in service, the full renewal of an
account, and the rule of two keys before a password goes away.

**Rollback:** Revert. Nothing stored uses it.

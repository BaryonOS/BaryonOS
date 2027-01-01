//! The record of the security keys (`O2KEYS01`): its two layers and its one encoding. Keys,
//! answers and salts come from the DRBG, as in `o2.rs`.
use keyring_core::o2::keys::*;
use keyring_core::o2::records::{Blob, Name, APPROVALS_MAX};
use keyring_core::o2::{self, O2Error};
use keyring_core::Drbg;

const ACCOUNT: u64 = 42;

fn drbg() -> Drbg {
    Drbg::from_entropy(&[0x5a; 64])
}

fn random<const N: usize>(d: &mut Drbg) -> [u8; N] {
    let mut b: [u8; N] = core::array::from_fn(|i| i as u8);
    d.fill(&mut b);
    b
}

struct Key {
    answer: [u8; 32],
    slot: Slot,
}

fn key(d: &mut Drbg, number: u8, u: &[u8; 32], id: usize) -> Key {
    let (answer, id) = (random(d), &random::<CREDENTIAL_MAX>(d)[..id]);
    let slot = Slot {
        credential: Blob::new(id).unwrap(),
        point: random(d),
        salt: random(d),
        name: Name::new("Reservesleutel".as_bytes()).unwrap(),
        opened: opened(u, ACCOUNT, number, id),
        inner: wrap(&answer, ACCOUNT, number, id, u, d),
    };
    Key { answer, slot }
}

fn keys(d: &mut Drbg, t: &[u8; 32], share: ShareId, slots: [Option<&Slot>; SLOTS]) -> Keys {
    Keys {
        account: ACCOUNT,
        share,
        public: random(d),
        private: Blob::new(&random::<200>(d)).unwrap(),
        macs: core::array::from_fn(|_| random(d)),
        slots: core::array::from_fn(|i| seal_slot(t, &share, ACCOUNT, i as u8, slots[i], d)),
    }
}

fn encoded(keys: &Keys) -> [u8; KEYS_BYTES] {
    let mut out = [0xEE; KEYS_BYTES];
    keys.encode(&mut out);
    out
}

#[test]
fn a_record_gives_its_keys_back_and_each_opens_u_with_its_own_answer() {
    let d = &mut drbg();
    let (t, u, share) = (random(d), random(d), random(d));
    // The longest and the shortest credential id.
    let (first, second) = (key(d, 0, &u, CREDENTIAL_MAX), key(d, 2, &u, 1));
    let stored = keys(
        d,
        &t,
        share,
        [Some(&first.slot), None, Some(&second.slot), None],
    );
    let bytes = encoded(&stored);
    assert_eq!(KEYS_BYTES, 2676);
    let read = Keys::decode(&bytes, ACCOUNT, &digest(&bytes)).unwrap();
    assert_eq!(read, stored);
    assert_eq!(encoded(&read), bytes);
    let open = |i: usize| open_slot(&read.slots[i], &t, &share, ACCOUNT, i as u8);
    assert_eq!((open(1), open(3)), (Ok(None), Ok(None)));
    for (i, own, other) in [(0, &first, &second), (2, &second, &first)] {
        let slot = open(i).unwrap().unwrap();
        assert_eq!(slot, own.slot);
        let (id, number) = (slot.credential.as_slice(), i as u8);
        let with = |answer| unwrap(&slot.inner, answer, ACCOUNT, number, id);
        assert_eq!(*with(&own.answer).unwrap(), u);
        assert_eq!(with(&other.answer), Err(O2Error::Auth));
        assert_eq!(with(&t), Err(O2Error::Auth));
        assert_eq!(slot.opened, opened(&u, ACCOUNT, number, id));
        assert_ne!(slot.opened, opened(&t, ACCOUNT, number, id));
    }
}

#[test]
fn a_slot_opens_only_for_its_share_account_and_number() {
    let d = &mut drbg();
    let (t, u, share) = (random(d), random(d), random(d));
    let own = key(d, 1, &u, 64);
    for slot in [None, Some(&own.slot)] {
        let sealed = seal_slot(&t, &share, ACCOUNT, 1, slot, d);
        let refused = |opened| assert_eq!(opened, Err(O2Error::Auth));
        refused(open_slot(&sealed, &random(d), &share, ACCOUNT, 1));
        refused(open_slot(&sealed, &t, &random(d), ACCOUNT, 1));
        refused(open_slot(&sealed, &t, &share, ACCOUNT + 1, 1));
        refused(open_slot(&sealed, &t, &share, ACCOUNT, 0));
        for at in 0..SLOT {
            let mut altered = sealed;
            altered[at] ^= 1;
            refused(open_slot(&altered, &t, &share, ACCOUNT, 1));
        }
        // The same slot sealed twice looks different, and an empty one is as long as a full one.
        assert_ne!(sealed, seal_slot(&t, &share, ACCOUNT, 1, slot, d));
    }
}

#[test]
fn the_inner_layer_opens_only_for_its_account_slot_and_credential() {
    let d = &mut drbg();
    let (answer, u) = (random(d), random(d));
    let (id, other): ([u8; 32], [u8; 32]) = (random(d), random(d));
    let sealed = wrap(&answer, ACCOUNT, 1, &id, &u, d);
    for (account, number, id) in [
        (ACCOUNT + 1, 1, &id[..]),
        (ACCOUNT, 2, &id[..]),
        (ACCOUNT, 1, &other[..]),
        (ACCOUNT, 1, &id[..31]),
    ] {
        let opened = unwrap(&sealed, &answer, account, number, id);
        assert_eq!(opened, Err(O2Error::Auth));
    }
    for at in 0..INNER {
        let mut altered = sealed;
        altered[at] ^= 1;
        let opened = unwrap(&altered, &answer, ACCOUNT, 1, &id);
        assert_eq!(opened, Err(O2Error::Auth));
    }
}

/// Ending a key: a new share, and the other key goes on although it is not there.
#[test]
fn a_new_share_keeps_a_key_that_is_absent_and_leaves_the_ended_one_out() {
    let d = &mut drbg();
    let (t, u, share) = (random(d), random(d), random(d));
    let (lost, spare) = (key(d, 0, &u, 64), key(d, 1, &u, 64));
    let old = keys(
        d,
        &t,
        share,
        [Some(&lost.slot), Some(&spare.slot), None, None],
    );
    let (next_t, next_share) = (random(d), random(d));
    let kept = open_slot(&old.slots[1], &t, &share, ACCOUNT, 1).unwrap();
    let new = keys(d, &next_t, next_share, [None, kept.as_ref(), None, None]);
    let open = |sealed, i| open_slot(sealed, &next_t, &next_share, ACCOUNT, i);
    assert_eq!(open(&new.slots[0], 0), Ok(None));
    let slot = open(&new.slots[1], 1).unwrap().unwrap();
    let id = slot.credential.as_slice();
    let opened = unwrap(&slot.inner, &spare.answer, ACCOUNT, 1, id);
    assert_eq!(*opened.unwrap(), u);
    // The old slot of the lost key does not open under the new share.
    assert_eq!(open(&old.slots[0], 0), Err(O2Error::Auth));
}

#[test]
fn a_record_refuses_other_bytes_another_length_and_another_account() {
    let d = &mut drbg();
    let (t, share) = (random(d), random(d));
    let stored = keys(d, &t, share, [None; SLOTS]);
    let bytes = encoded(&stored);
    let named = digest(&bytes);
    let refused = |data: &[u8], digest: [u8; 32]| {
        assert_eq!(Keys::decode(data, ACCOUNT, &digest), Err(O2Error::Format));
    };
    let other = Keys::decode(&bytes, ACCOUNT + 1, &named);
    assert_eq!(other, Err(O2Error::Account));
    for length in [0, 1, KEYS_BYTES - 1] {
        refused(&bytes[..length], named);
    }
    refused(&[&bytes[..], &[0]].concat(), named);
    for at in 0..KEYS_BYTES {
        let mut altered = bytes;
        altered[at] ^= 1;
        refused(&altered, named);
    }
    // With a right digest: the magic, a length of the private area that is zero or too long,
    // and bytes behind it.
    let private = 8 + 8 + SHARE_ID + SHARE_PUBLIC;
    for (at, value) in [
        (0, 0),
        (private, 0),
        (private + 1, 2),
        (private + 2 + 200, 1),
    ] {
        let mut altered = bytes;
        assert_ne!(altered[at], value);
        altered[at] = value;
        refused(&altered, digest(&altered));
    }
}

#[test]
fn a_share_has_a_policy_of_its_own() {
    let d = &mut drbg();
    let (share, policy): (ShareId, [u8; 32]) = (random(d), random(d));
    assert_eq!(policy_ref(&share), *[&b"baryon-o2-k"[..], &share].concat());
    assert_ne!(a_hash(&policy, &share), a_hash(&policy, &random(d)));
    let number = u32::from_le_bytes(share[..4].try_into().unwrap());
    assert_ne!(a_hash(&policy, &share), o2::a_hash(&policy, number));
    assert_eq!(APPROVALS_MAX, 6);
}

//! Opening an account with a security key, and every change of its keys or of its password in
//! an ordinary start (ADR-SECURITY-KEY-RECORDS-20270101).
//!
//! The share `T` comes from the TPM before anybody proved anything. Nothing follows from it:
//! no step of the counter, no sign-in and no word to the kernel. That is for [`finish`], with
//! the `U` that the key gave.
use super::*;
pub use keyring_core::o2::keys::Keys;
use keyring_core::o2::keys::{a_hash, seal_slot, ShareId, Slot, SHARE_PUBLIC, SLOT, SLOTS};

const _: () = assert!(SHARE_PUBLIC == SEALED_PUBLIC);

/// The share of an approved start.
pub struct Released {
    /// Opens the slots. The caller erases it as soon as it knows which key is there.
    pub t: Secret,
    approval: Approval,
}

/// Asks the TPM for the share of `keys`, which belongs to the set in `slots`. It counts no
/// attempt and needs no person. When a trial is confirmed meanwhile, the answer is
/// `NotApproved` and a second call opens.
pub fn release(tpm: &mut impl Tpm, slots: &Slots, keys: &Keys) -> Result<Released, Error> {
    let [Some(state), Some(_), Some(approvals), Some(_)] = *slots else {
        return Err(O2Error::NoSet.into());
    };
    let (state, approvals) = (State::decode(state)?, Approvals::decode(approvals)?);
    if keys.account != state.account || state.pak_public.as_slice().len() != PAK_PUBLIC {
        return Err(O2Error::Format.into());
    }
    let now = pcrs(tpm)?;
    let (number, at, approval) = live(tpm, &state, &approvals, now)?;
    let mut request = Request::new();
    request
        // No authValue.
        .put(&[0; 32])
        .put(&approval.approved_policy)
        .put(&a_hash(&approval.approved_policy, &keys.share))
        .put(&keys.macs[at])
        .put(&approval.bound.to_le_bytes())
        .put(&keys.share)
        .wrapped(state.pak_public.as_slice(), state.pak_private.as_slice())
        .wrapped(&keys.public, keys.private.as_slice())
        .put(&[number]);
    let mut t = Secret::default();
    tpm.run(Op::Share, &request.bytes[..request.at], &mut t[..])
        .map_err(not_opened)?;
    Ok(Released { t, approval })
}

/// The end of an opening with the `u` that a key gave, as at the end of [`unlock`]. Nobody
/// is signed in before this succeeds.
pub fn finish(
    tpm: &mut impl Tpm,
    slots: &Slots,
    released: &Released,
    u: &Secret,
) -> Result<(), Error> {
    let [Some(state), Some(seal), ..] = *slots else {
        return Err(O2Error::NoSet.into());
    };
    let (state, seal) = (State::decode(state)?, Seal::decode(seal)?);
    raise(tpm, &state, &seal, &released.approval, u)
}

/// A new share with the keys that go on.
pub struct Fresh {
    id: ShareId,
    t: Secret,
    slots: [[u8; SLOT]; SLOTS],
    empty: bool,
}
impl Fresh {
    pub fn new(drbg: &mut Drbg, account: u64, kept: [Option<&Slot>; SLOTS]) -> Self {
        let mut id = ShareId::default();
        drbg.fill(&mut id);
        let t = random(drbg);
        let slots =
            core::array::from_fn(|at| seal_slot(&t, &id, account, at as u8, kept[at], drbg));
        let empty = kept.iter().all(Option::is_none);
        Self {
            id,
            t,
            slots,
            empty,
        }
    }
    /// The share as the TPM holds it under this PAK. Nothing approves it yet.
    fn seal(
        &self,
        tpm: &mut impl Tpm,
        pak: &[u8; NAME_BYTES],
        account: u64,
    ) -> Result<Keys, Error> {
        let mut request = Request::new();
        request.put(&policy::share(pak, &self.id)).put(&self.t[..]);
        let reply = run(tpm, Op::SealShare, &request)?;
        let (public, private) = area::<SEALED_PUBLIC, PUBLIC_MAX>(&reply)?;
        Ok(Keys {
            account,
            share: self.id,
            public: array(public.as_slice()),
            private,
            macs: Default::default(),
            slots: self.slots,
        })
    }
}

/// The password after a [`change`].
pub enum Password<'a> {
    Kept,
    New(&'a [u8]),
    /// There is none: the object of the password gets a random key that nobody keeps. Only with
    /// a share; the caller makes sure that two keys have opened this account.
    None,
}

/// The keys after a [`change`].
pub enum Ring<'a> {
    None,
    Kept(&'a Keys),
    New(&'a Fresh),
}

/// The next set for the other side, and the record of its keys, which the caller stores
/// first. Nothing is stored here. Only in an ordinary start.
///
/// `u` is of an opening that the person just did for this, with the old password or a key;
/// never the one that an open session holds. As with [`renew`] the new set counts one epoch
/// further, so what it leaves out ends when the counter moves. Both the password and
/// the keys are approved again each time. What is new was opened once by the TPM before
/// this returns: a bound of the next epoch also holds in this one.
///
/// `no_password` is the mark of the side that holds `slots`. A change that leaves neither a
/// password nor a key is refused: only the recovery key would open the account.
///
/// After the caller stored both: [`settle`].
pub fn change(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    slots: &Slots,
    u: &Secret,
    no_password: bool,
    password: Password,
    ring: Ring,
) -> Result<(Set, Option<Keys>), Error> {
    let no_password = match password {
        Password::Kept => no_password,
        Password::New([]) => return Err(O2Error::EmptySecret.into()),
        Password::New(_) => false,
        Password::None => true,
    };
    match ring {
        Ring::None if no_password => return Err(O2Error::Format.into()),
        // No keys is `Ring::None`, so a record of keys always has one.
        Ring::New(fresh) if fresh.empty => return Err(O2Error::Format.into()),
        _ => {}
    }
    let proven = proven(tpm, slots, Branch::Closed.pcr13(), Op::Change)?;
    let (state, number) = (&proven.state, proven.number);
    if matches!(ring, Ring::Kept(keys) if keys.account != state.account) {
        return Err(O2Error::Account.into());
    }
    let salt = random(drbg);
    let key = match password {
        Password::Kept => None,
        Password::New(secret) => Some(tpm.derive(secret, &salt)?),
        Password::None => Some(random(drbg)),
    };
    let what = Change {
        password: key.is_some(),
        share: match ring {
            Ring::None => Share::None,
            Ring::Kept(_) => Share::Kept,
            Ring::New(_) => Share::New,
        },
    };
    let (id, mac) = match ring {
        Ring::None => ([0; 16], [0; 32]),
        Ring::Kept(keys) => (keys.share, keys.macs[proven.stored.0]),
        Ring::New(fresh) => (fresh.id, [0; 32]),
    };
    let mut request = Request::new();
    proven
        .head(&mut request, u)
        .put(&[what.raw()])
        .put(&id)
        .put(&mac)
        .wrapped(state.pak_public.as_slice(), state.pak_private.as_slice())
        .put(&[number]);
    let signed = run(tpm, Op::Change, &request).map_err(not_signed)?;

    let seal = match &key {
        None => proven.seal,
        Some(key) => {
            let generation = next(state.generation)?;
            let account = state.account;
            let (blob_public, blob_private, srk_name) =
                seal_secret(tpm, &state.pak_name, generation, &salt, u, key, account)?;
            Seal {
                generation,
                salt: *salt,
                srk_name,
                blob_public,
                blob_private,
                ..proven.seal
            }
        }
    };
    let keys = match ring {
        Ring::None => None,
        Ring::Kept(keys) => Some(*keys),
        Ring::New(fresh) => Some(fresh.seal(tpm, &state.pak_name, state.account)?),
    };
    let keys = keys.map(|mut keys| {
        approved(&mut keys, &signed[..]);
        keys
    });
    let set = proven.next_set(seal, &signed[..])?;

    let fresh = match ring {
        Ring::New(fresh) => Some(fresh),
        _ => None,
    };
    tried(tpm, &set, keys.as_ref(), fresh, key, u, number)?;
    Ok((set, keys))
}

/// Puts the signatures that the TPM just made in the record.
pub(super) fn approved(keys: &mut Keys, signed: &[u8]) {
    // In the order of `O2APPR02`, which has an entry for each branch now.
    let macs = signed[32 * (Branch::ALL.len() + 1)..].as_chunks::<32>().0;
    keys.macs = Default::default();
    let places = keys.macs.iter_mut().take(Branch::ALL.len());
    places.zip(macs).for_each(|(to, mac)| *to = *mac);
}

/// No failure may come after the old set is gone, so what is new is opened once before anything
/// is stored. A password that stays is not typed here: `check` is all that tries its new
/// signatures.
fn tried(
    tpm: &mut (impl Tpm + Derive),
    set: &Set,
    keys: Option<&Keys>,
    fresh: Option<&Fresh>,
    mut key: Option<Secret>,
    u: &Secret,
    number: u8,
) -> Result<(), Error> {
    check(tpm, set, u, number)?;
    if let Some(keys) = keys {
        let released = release(tpm, &set.slots(), keys)?;
        if fresh.is_some_and(|fresh| *fresh.t != *released.t) {
            return Err(O2Error::Auth.into());
        }
    }
    if key.is_some() {
        let [state, seal, approvals, _] = set.slots().map(|slot| slot.expect("encoded"));
        let (state, seal) = (State::decode(state)?, Seal::decode(seal)?);
        let (approvals, now) = (Approvals::decode(approvals)?, pcrs(tpm)?);
        let (_, opened) = unseal(tpm, &state, &seal, &approvals, &[], &mut key, now)?;
        if *opened != **u {
            return Err(O2Error::Auth.into());
        }
    }
    Ok(())
}

/// The next set under a new root secret, so that nothing that the old one opened, and no old
/// password, key or recovery key, opens the account (ADR-O2-RECOVERY-20261210 item 6).
/// `next_u` is new and random, and the slots of `fresh` are made with it.
///
/// Conditions as for [`change`], and the same end: the caller stores both, then [`settle`] with
/// `next_u`. Then it erases the old records at once: their recovery record opens `u` without
/// the TPM. `password`: `None` when there is none; the caller makes sure that two keys have
/// opened this account.
#[allow(clippy::too_many_arguments)]
pub fn replace(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    slots: &Slots,
    u: &Secret,
    next_u: &Secret,
    password: Option<&[u8]>,
    paper: &RecoveryKey,
    fresh: Option<&Fresh>,
) -> Result<(Set, Option<Keys>), Error> {
    match (password, fresh) {
        (Some([]), _) => return Err(O2Error::EmptySecret.into()),
        (None, None) => return Err(O2Error::Format.into()),
        (_, Some(fresh)) if fresh.empty => return Err(O2Error::Format.into()),
        _ => {}
    }
    let mut proven = proven(tpm, slots, Branch::Closed.pcr13(), Op::Change)?;
    let (number, old) = (proven.number, proven.state);
    // Mistakes of a caller that would leave an old way in.
    let same_paper = recovery::open(proven.rcv, old.account, paper).is_ok();
    if *u == *next_u || same_paper {
        return Err(O2Error::Format.into());
    }
    let (account, generation) = (old.account, next(old.generation)?);
    let e = opens(&old, &proven.seal, u)?;
    let salt = random(drbg);
    let key = match password {
        Some(secret) => tpm.derive(secret, &salt)?,
        None => random(drbg),
    };

    let pak_auth = o2::pak_auth(&old.enrol_salt, next_u, account);
    let reply = run(tpm, Op::CreatePak, Request::new().put(&pak_auth[..]))?;
    let (pak_public, pak_private) = area::<PAK_PUBLIC, _>(&reply)?;
    let what = Change {
        password: true,
        share: fresh.map_or(Share::None, |_| Share::New),
    };
    let mut request = Request::new();
    proven
        .head(&mut request, u)
        .put(&[what.raw()])
        .put(&fresh.map_or([0; 16], |fresh| fresh.id))
        // No share stays.
        .put(&[0; 32])
        .wrapped(old.pak_public.as_slice(), old.pak_private.as_slice())
        .wrapped(pak_public.as_slice(), pak_private.as_slice())
        .put(&[number])
        .put(&pak_auth[..]);
    let signed = run(tpm, Op::Replace, &request).map_err(not_signed)?;

    let pak_name = policy::name(pak_public.as_slice());
    let (blob_public, blob_private, srk_name) =
        seal_secret(tpm, &pak_name, generation, &salt, next_u, &key, account)?;
    let seal = Seal {
        generation,
        salt: *salt,
        srk_name,
        blob_public,
        blob_private,
        sealed_e: epoch::seal(&old.enrol_salt, next_u, account, &old.epoch_name, &e, drbg),
        ..proven.seal
    };
    let keys = match fresh {
        None => None,
        Some(fresh) => {
            let mut keys = fresh.seal(tpm, &pak_name, account)?;
            approved(&mut keys, &signed[..]);
            Some(keys)
        }
    };
    let rk_id = next(old.rk_id)?;
    let rcv = recovery::seal(account, rk_id, paper, next_u, drbg);
    proven.rcv = &rcv;
    proven.state = State {
        rk_id,
        pak_name,
        pak_public,
        pak_private,
        ..old
    };
    let set = proven.next_set(seal, &signed[..])?;
    tried(tpm, &set, keys.as_ref(), fresh, Some(key), next_u, number)?;
    Ok((set, keys))
}

/// Ends what a [`change`] or a [`replace`] left out, once its result is stored: moves the counter to `set`, the
/// one that it returned, because the TPM just verified that. Until this succeeds the
/// old ways in still work. After a restart the next opening does it.
pub fn settle(tpm: &mut impl Tpm, set: &Set, u: &Secret) -> Result<(), Error> {
    let [state, seal, approvals, _] = set.slots().map(|slot| slot.expect("encoded"));
    let (state, seal) = (State::decode(state)?, Seal::decode(seal)?);
    let approvals = Approvals::decode(approvals)?;
    let now = pcrs(tpm)?;
    let (_, _, approval) = live(tpm, &state, &approvals, now)?;
    raise(tpm, &state, &seal, &approval, u)
}

/// As [`reapprove`](super::reapprove), and the keys go on: after an update of the firmware they
/// open as before. `side`: the set of the last sign-in with its keys. `other`: the other side as
/// it is stored, with its keys if they can be read.
///
/// When `other` is a later change that nobody signed in with yet, `side` can still hold a key
/// that it ended. Then the keys cannot stay, and the outcome is `Busy`: the caller renews the
/// password without them. In another TPM no key can stay: the share is gone with the old one.
///
/// That new password is not optional: without keys and without one, an account that has no
/// password would have only its paper key left.
pub fn reapprove(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    side: (&Slots, &Keys),
    other: (&Slots, Option<&Keys>),
    u: &Secret,
    secret: Option<&[u8]>,
) -> Result<(Set, Keys), Error> {
    let (slots, mut keys) = (side.0, *side.1);
    let [Some(state), ..] = *slots else {
        return Err(O2Error::NoSet.into());
    };
    let state = State::decode(state)?;
    if keys.account != state.account {
        return Err(O2Error::Account.into());
    }
    if let [Some(later), ..] = *other.0 {
        // As in `super::reapprove`, an unreadable side counts for nothing.
        let later = State::decode(later)
            .is_ok_and(|later| later.account == state.account && later.set_seq > state.set_seq);
        if later && other.1.map(|keys| keys.share) != Some(keys.share) {
            return Err(O2Error::Busy.into());
        }
    }
    let set = reapproved(tpm, drbg, slots, other.0, u, secret, Some(&mut keys))?;
    Ok((set, keys))
}

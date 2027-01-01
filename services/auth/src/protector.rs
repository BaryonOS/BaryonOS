//! Sign-in keys: the first enrolment of an account and its unlock through the
//! TPM protector (ADR-O2-RECOVERY-20261210 items 1, 2, 4 and 6).
//!
//! The user secret never decides anything here. It becomes the authValue of a
//! sealed object, and the TPM compares it, counts failures and locks out. What
//! comes back is `U`, the secret of this account's keys, or nothing.
//!
//! TEST limits: a password session on a virtual TPM (item 8), and enrolment
//! approves the PCR 7 of the running boot, for every [`Branch`]. A
//! trust-state statement (item 3) does not exist yet, so the mark carries sequence 0
//! and no approval of another PCR 7 can be signed.
use keyring_core::o2::records::{
    set_digests, Approval, Approvals, Blob, Branch, Mark, Name, Seal, State, EPOCH_INDICES,
    NAME_BYTES, PRIVATE_MAX, PUBLIC_MAX, RECORD_MAX,
};
use keyring_core::o2::rk::{RecoveryKey, RK_BYTES};
use keyring_core::o2::sets::Slots;
use keyring_core::o2::transition::{raise_counter, settled, Booted, EpochCounter};
use keyring_core::o2::{self, epoch, policy, recovery, O2Error};
use keyring_core::{Drbg, KEY_BYTES};
pub use nieuw_os_tpm_crb::codec::{refusal, Refusal};
use nieuw_os_tpm_crb::codec::{EAO_PUBLIC, MAX_PRIVATE, PAK_PUBLIC, SEALED_PUBLIC};
pub use nieuw_os_tpm_crb::o2::Op;
use nieuw_os_tpm_crb::o2::{
    wrapped, Change, Share, EPOCHS, EPOCH_FIRST, PHASES, RECOVERY, REPLY_MAX, REQUEST_MAX,
};
use zeroize::Zeroizing;

pub mod keys;

const _: () = assert!(
    *EPOCH_INDICES.start() == EPOCH_FIRST
        && *EPOCH_INDICES.end() == EPOCH_FIRST + EPOCHS as u32 - 1
        && EPOCHS as usize == crate::wire::MAX_ACCOUNTS
);
/// The kernel signs for exactly the branches of the records, in their order.
const _: () = {
    assert!(PHASES.len() == Branch::ALL.len());
    let (mut at, mut byte) = (0, 0);
    while at < PHASES.len() {
        assert!(PHASES[at][byte] == Branch::ALL[at].pcr13()[byte]);
        (at, byte) = (at + (byte + 1) / 32, (byte + 1) % 32);
    }
};

/// `U`, the 32-byte secret of an account's keys.
pub type Secret = Zeroizing<[u8; KEY_BYTES]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The TPM refused with this response code; nothing is left loaded.
    Refused(u32),
    /// No answer that can be trusted.
    Unavailable,
    /// This computer has no TPM. Nothing was sent.
    Absent,
    /// The kernel refuses the call: it is the recovery environment in another start, or
    /// another kernel in a recovery start.
    OtherStart,
    /// An account was opened since the start. The kernel makes no other one before the next.
    SignedIn,
    /// This service has no random numbers for the session with the TPM. Nothing was sent.
    NoRandom,
    /// The computer has too little memory to derive a key. The TPM was not asked.
    LittleMemory,
}

/// The kernel's O2 capability. `reply` has exactly [`Op::reply_len`] bytes.
/// `request`, `reply`, and the TPM commands and responses made from them hold
/// authValues and `U`: an implementation erases every copy that it makes.
pub trait Tpm {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault>;
}

/// [`crate::derive::key`] in the memory of this service. It is as slow as an operation of the
/// TPM: a caller that was withdrawn meanwhile gets a fault, and then the TPM is not asked.
pub trait Derive {
    fn derive(&mut self, secret: &[u8], salt: &[u8; KEY_BYTES]) -> Result<Secret, Fault>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The TPM compared the secret, refused it and counted the failure.
    WrongSecret,
    /// Dictionary-attack lockout of the TPM.
    Lockout,
    /// Intact records, but no approval for the running state: recovery. At an
    /// enrolment: this is not an ordinary start.
    NotApproved,
    /// The epoch index is not the one of this enrolment: recovery.
    TpmChanged,
    /// Damaged or foreign records: recovery.
    Records(O2Error),
    /// Every epoch index belongs to an account. The TPM was not asked.
    Full,
    /// Only with a new password, see [`reapprove`]. The TPM was not asked.
    NeedsPassword,
    /// No usable answer from the TPM. The caller offers recovery when it stays.
    Tpm(Fault),
}
impl From<O2Error> for Error {
    fn from(error: O2Error) -> Self {
        Self::Records(error)
    }
}
impl From<Fault> for Error {
    fn from(fault: Fault) -> Self {
        Self::Tpm(fault)
    }
}

/// The four encoded records of a set, in slot order.
pub struct Set {
    records: [[u8; RECORD_MAX]; 4],
    lengths: [usize; 4],
}
impl Set {
    pub fn slots(&self) -> Slots<'_> {
        core::array::from_fn(|i| Some(&self.records[i][..self.lengths[i]]))
    }
    fn put(&mut self, slot: usize, encode: impl FnOnce(&mut [u8; RECORD_MAX]) -> usize) {
        self.lengths[slot] = encode(&mut self.records[slot]);
    }
}

/// One request, filled in place because a move would leave a copy; wiped on drop.
struct Buffer<const N: usize> {
    bytes: Zeroizing<[u8; N]>,
    at: usize,
}
impl<const N: usize> Buffer<N> {
    fn new() -> Self {
        Self {
            bytes: Zeroizing::new([0; N]),
            at: 0,
        }
    }
    fn put(&mut self, part: &[u8]) -> &mut Self {
        self.bytes[self.at..self.at + part.len()].copy_from_slice(part);
        self.at += part.len();
        self
    }
    fn wrapped(&mut self, public: &[u8], private: &[u8]) -> &mut Self {
        let mut padded = [0; MAX_PRIVATE];
        padded[..private.len()].copy_from_slice(private);
        self.put(public)
            .put(&(private.len() as u16).to_le_bytes())
            .put(&padded)
    }
}
type Request = Buffer<REQUEST_MAX>;

/// Not for [`Op::Unseal`]: the returned reply moves, which would leave a copy of `U`.
fn run(tpm: &mut impl Tpm, op: Op, request: &Request) -> Result<Zeroizing<[u8; REPLY_MAX]>, Fault> {
    let mut reply = Zeroizing::new([0; REPLY_MAX]);
    tpm.run(
        op,
        &request.bytes[..request.at],
        &mut reply[..op.reply_len()],
    )?;
    Ok(reply)
}

/// A wrapped area of a reply that starts with one.
fn area<const P: usize, const M: usize>(
    reply: &[u8; REPLY_MAX],
) -> Result<(Blob<M>, Blob<MAX_PRIVATE>), Error> {
    let length = usize::from(u16::from_le_bytes([reply[P], reply[P + 1]]));
    let private = reply[P + 2..wrapped(P)]
        .get(..length)
        .ok_or(O2Error::Format)?;
    Ok((Blob::new(&reply[..P])?, Blob::new(private)?))
}

fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    bytes[..N].try_into().expect("fixed layout")
}

struct Epoch<'a, T> {
    tpm: &'a mut T,
    eao: (&'a [u8], &'a [u8]),
    auth: &'a Secret,
    number: u8,
    fault: Option<Fault>,
}
fn read_epoch(tpm: &mut impl Tpm, number: u8) -> Result<(u64, [u8; NAME_BYTES]), Fault> {
    let reply = run(tpm, Op::EpochRead, Request::new().put(&[number]))?;
    Ok((u64::from_le_bytes(array(&reply[..])), array(&reply[8..])))
}
impl<T: Tpm> EpochCounter for Epoch<'_, T> {
    fn read(&mut self) -> Result<u64, O2Error> {
        read_epoch(self.tpm, self.number)
            .map(|(value, _)| value)
            .map_err(|fault| {
                self.fault = Some(fault);
                O2Error::Busy
            })
    }
    fn advance(&mut self) -> Result<(), O2Error> {
        let mut request = Request::new();
        request
            .put(&self.auth[..])
            .wrapped(self.eao.0, self.eao.1)
            .put(&[self.number]);
        run(self.tpm, Op::EpochAdvance, &request)
            .map(drop)
            .map_err(|fault| {
                self.fault = Some(fault);
                O2Error::Busy
            })
    }
}

/// PCR 7 and PCR 13.
fn pcrs(tpm: &mut impl Tpm) -> Result<([u8; 32], [u8; 32]), Fault> {
    let reply = run(tpm, Op::Pcrs, &Request::new())?;
    Ok((array(&reply[..]), array(&reply[32..])))
}

/// Whether this start can make an account. A TPM that is locked out also says yes: only
/// the first use of a secret shows that.
pub fn admits(tpm: &mut impl Tpm) -> Result<(), Error> {
    let (_, phase) = pcrs(tpm)?;
    let ordinary = phase == Branch::Closed.pcr13();
    ordinary.then_some(()).ok_or(Error::NotApproved)
}

/// Whether the TPM answers, and with a start for which an account can have an approval.
pub fn answers(tpm: &mut impl Tpm) -> bool {
    pcrs(tpm).is_ok_and(|(_, phase)| PHASES.contains(&phase))
}

/// The same for the recovery environment.
pub fn answers_in_recovery(tpm: &mut impl Tpm) -> bool {
    pcrs(tpm).is_ok_and(|(_, phase)| phase == RECOVERY)
}

/// A new account.
pub struct Account<'a> {
    pub number: u64,
    pub name: Name,
    /// The `epoch_index` of every stored set, complete or not. An account whose
    /// index is missing here can lose it, and then opens only with its recovery
    /// key, so the caller refuses an enrolment while it cannot read a set.
    pub taken: &'a [u32],
}

fn random(drbg: &mut Drbg) -> Secret {
    let mut bytes = Zeroizing::new([0; KEY_BYTES]);
    drbg.fill(&mut bytes[..]);
    bytes
}

/// The lowest number that no stored set names: an interrupted enrolment left no
/// set, so the next one takes the same index again.
fn free_epoch(taken: &[u32]) -> Option<u8> {
    (0..EPOCHS).find(|number| !taken.contains(&(EPOCH_FIRST + u32::from(*number))))
}

/// Enrolment of one account. The caller has shown `rk` and compared the copy that
/// the user typed (item 5). The account gets an epoch index of its own, so the
/// others keep opening with their own secrets. Nothing is stored: the caller commits the
/// returned set, and until then the account does not exist. It opens in an ordinary and
/// in a trial start, before and after the confirmation, but is only made in an ordinary one: a release that is not
/// confirmed yet makes no lasting records. The new set is not
/// tried here: the caller unlocks once with it before it reports the account
/// as created.
pub fn enrol(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    new: &Account,
    secret: &[u8],
    rk: (u64, &RecoveryKey),
) -> Result<(Set, Secret), Error> {
    const CLOSED: [u8; 32] = Branch::Closed.pcr13();
    if secret.is_empty() {
        return Err(O2Error::EmptySecret.into());
    }
    let number = free_epoch(new.taken).ok_or(Error::Full)?;
    // Any other start, such as a trial, makes nothing in the TPM.
    if pcrs(tpm)?.1 != CLOSED {
        return Err(Error::NotApproved);
    }
    let u = random(drbg);
    let base = Base {
        account: new.number,
        name: new.name,
        set_seq: 1,
        generation: 1,
        rk_id: rk.0,
        d1_revision: 0,
        tss: NO_TRUST_STATE,
        rcv: &recovery::seal(new.number, rk.0, rk.1, &u, drbg),
    };
    let set = make(tpm, drbg, &base, number, CLOSED, &u, secret)?;
    Ok((set, u))
}

/// The trust state in a mark before the kernel supplies one.
const NO_TRUST_STATE: (u64, [u8; 32]) = (0, [0; 32]);

/// What the records of an account have before anything of it is in this TPM.
struct Base<'a> {
    account: u64,
    name: Name,
    set_seq: u64,
    generation: u32,
    rk_id: u64,
    d1_revision: u64,
    /// The sequence number and the digest of the trust state.
    tss: (u64, [u8; 32]),
    rcv: &'a [u8],
}

/// New keys, a new epoch index and a new sealed object for `u`, and the set that names them.
/// `start` is the PCR 13 of now: of an ordinary start for an enrolment, or [`RECOVERY`] for
/// [`adopt`].
fn make(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    base: &Base,
    number: u8,
    start: [u8; 32],
    u: &Secret,
    secret: &[u8],
) -> Result<Set, Error> {
    let (account, generation) = (base.account, base.generation);
    let mut random = || random(drbg);
    let (e, enrol_salt, salt) = (random(), random(), random());
    // Before anything is made in the TPM: this is where a person or a lock can still stop it.
    let key = tpm.derive(secret, &salt)?;
    let pak_auth = o2::pak_auth(&enrol_salt, u, account);
    let eao_auth = o2::eao_auth(&enrol_salt, &e, account);

    let reply = run(tpm, Op::CreatePak, Request::new().put(&pak_auth[..]))?;
    let (pak_public, pak_private) = area::<PAK_PUBLIC, _>(&reply)?;
    let pak_name = policy::name(pak_public.as_slice());
    let reply = run(tpm, Op::CreateEao, Request::new().put(&eao_auth[..]))?;
    let (eao_public, eao_private) = area::<EAO_PUBLIC, _>(&reply)?;

    // The first increment sets the written name, which approvals must use.
    let write = policy::epoch_write(&policy::name(eao_public.as_slice()));
    run(
        tpm,
        Op::DefineEpoch,
        Request::new().put(&write).put(&[number]),
    )?;
    let mut epoch = Epoch {
        tpm,
        eao: (eao_public.as_slice(), eao_private.as_slice()),
        auth: &eao_auth,
        number,
        fault: None,
    };
    if let Err(error) = epoch.advance() {
        return Err(epoch.fault.map_or(error.into(), Error::Tpm));
    }
    let (bound, epoch_name) = read_epoch(tpm, number)?;
    // Whoever reaches the TPM besides us can have put another index at this number.
    if epoch_name != policy::epoch_name(EPOCH_FIRST + u32::from(number), &write) {
        return Err(Error::TpmChanged);
    }

    let (blob_public, blob_private, srk_name) =
        seal_secret(tpm, &pak_name, generation, &salt, u, &key, account)?;

    // The kernel computes what the PAK signs, from the counter and PCR 7 of now.
    let (tss_seq, tss_digest) = base.tss;
    let trust = |request: &mut Request| {
        request
            .put(&account.to_le_bytes())
            .put(&tss_seq.to_le_bytes())
            .put(&tss_digest)
            .wrapped(pak_public.as_slice(), pak_private.as_slice())
            .put(&[number]);
    };
    let adopts = start == RECOVERY;
    let mark = if adopts {
        None
    } else {
        let mut request = Request::new();
        trust(request.put(&pak_auth[..]));
        Some(run(tpm, Op::Mark, &request)?)
    };
    // The state is read last, so the approvals name the state after all of the
    // enrolment.
    let (pcr7, pcr13) = pcrs(tpm)?;
    if pcr13 != start {
        return Err(Error::NotApproved);
    }
    // Always all (item 2): after an update the first start is a trial.
    let mut request = Request::new();
    request.put(&pak_auth[..]).put(&generation.to_le_bytes());
    let (signed, bound) = if adopts {
        trust(&mut request);
        let bound = bound.checked_add(1).ok_or(O2Error::Format)?;
        (run(tpm, Op::Adopt, &request)?, bound)
    } else {
        request
            .wrapped(pak_public.as_slice(), pak_private.as_slice())
            .put(&[number]);
        (run(tpm, Op::Approve, &request)?, bound)
    };
    let mark = match &mark {
        Some(mark) => array(&mark[..]),
        None => array(&signed[32 * Branch::ALL.len()..]),
    };
    let approvals = Approvals::new(&Branch::ALL.map(|branch| Approval {
        branch,
        generation,
        bound,
        pcr7,
        approved_policy: policy::approved(&pcr7, &branch.pcr13(), &epoch_name, bound),
        mac: array(&signed[32 * branch as usize..]),
    }))?;

    let mut set = Set {
        records: [[0; RECORD_MAX]; 4],
        lengths: [0; 4],
    };
    let seal = Seal::new(Seal {
        generation,
        salt: *salt,
        srk_name,
        blob_public,
        blob_private,
        eao_public,
        eao_private,
        sealed_e: epoch::seal(&enrol_salt, u, account, &epoch_name, &e, drbg),
    })?;
    set.put(1, |out| seal.encode(out));
    set.put(2, |out| approvals.encode(out));
    set.put(3, |out| {
        out[..base.rcv.len()].copy_from_slice(base.rcv);
        base.rcv.len()
    });
    let [_, seal, approvals, rcv] = set.slots().map(|slot| slot.expect("encoded"));
    let digests = set_digests(seal, approvals, rcv);
    let state = State::new(State {
        account,
        name: base.name,
        set_seq: base.set_seq,
        epoch_index: EPOCH_FIRST + u32::from(number),
        epoch_name,
        last_epoch: bound,
        generation,
        rk_id: base.rk_id,
        d1_revision: base.d1_revision,
        enrol_salt: *enrol_salt,
        pak_name,
        pak_public,
        pak_private,
        mark: Mark {
            tss_seq,
            tss_digest,
            c_m: bound,
            mac: mark,
        },
        set_digests: digests,
    })?;
    set.put(0, |out| state.encode(out));
    Ok(set)
}

/// `U` with the recovery key, without the TPM. The epoch secret must open with it too:
/// a recovery record that someone else made for a `U` of their own is refused as long
/// as the password still opens this set.
pub fn recover(slots: &Slots, key: &RecoveryKey) -> Result<Secret, Error> {
    let [Some(state), Some(seal), Some(_), Some(record)] = *slots else {
        return Err(O2Error::NoSet.into());
    };
    let (state, seal) = (State::decode(state)?, Seal::decode(seal)?);
    let u = recovery::open(record, state.account, key)?;
    epoch::open(
        &seal.sealed_e,
        &state.enrol_salt,
        &u,
        state.account,
        &state.epoch_name,
    )?;
    Ok(u)
}

/// `TPM_RC_SIGNATURE` for parameter 2 of `VerifySignature`, and `TPM_RC_BAD_AUTH` for
/// session 1 of a key that counts no failures.
const NOT_SIGNED: [u32; 2] = [0x2DB, 0x9A2];

/// A set for the other side in which `secret` opens the same `U` (ADR item 7, amendment of
/// 30 December 2026, D3). `slots` is the set of the last sign-in and `u` came out of it with
/// [`recover`]. Only in a recovery start, on the same TPM and with an unchanged PCR 7.
///
/// The TPM proves the stored approval and mark before it signs new ones, so nothing is
/// sealed or returned for a system state that no sign-in has proved. The new set counts
/// one epoch further than the counter: the first sign-in with it moves the counter, and
/// from then on the old password is refused, also in a restored copy of the old set.
/// The recovery key, `U`, the PAK, the EAO and the index stay the same. Nothing is stored here.
pub fn renew(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    slots: &Slots,
    u: &Secret,
    secret: &[u8],
) -> Result<Set, Error> {
    again(tpm, drbg, slots, u, Some(secret), Op::Renew, None)
}

/// As [`renew`], for a start with another PCR 7 than that of the last sign-in: the firmware or
/// its lists of keys changed. Without `secret` the password stays, and with it the sealed
/// object and its generation. The TPM still proves the stored approval and mark, for the PCR 7
/// that they name. Whether the one of now may be approved is not for this service: the kernel
/// signs only for a PCR 7 that the loader checked, see [`Op::Reapprove`].
///
/// Until the first sign-in with the result, `slots` opens as before in a start with the old PCR
/// 7, and only `slots` can be used for another try. `other` is the other side as it is stored,
/// if there is one: when it holds a later password that nobody signed in with yet, `slots` has
/// the one that it replaced, so without `secret` this is [`Error::NeedsPassword`].
pub fn reapprove(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    slots: &Slots,
    other: &Slots,
    u: &Secret,
    secret: Option<&[u8]>,
) -> Result<Set, Error> {
    reapproved(tpm, drbg, slots, other, u, secret, None)
}

fn reapproved(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    slots: &Slots,
    other: &Slots,
    u: &Secret,
    secret: Option<&[u8]>,
    keys: Option<&mut keys::Keys>,
) -> Result<Set, Error> {
    if let ([Some(state), ..], [Some(other), ..], None) = (slots, other, secret) {
        let state = State::decode(state)?;
        // An unreadable side holds no password that counts.
        let later = State::decode(other)
            .is_ok_and(|o| o.account == state.account && o.generation > state.generation);
        if later {
            return Err(Error::NeedsPassword);
        }
    }
    again(tpm, drbg, slots, u, secret, Op::Reapprove, keys)
}

/// An existing account in another TPM than the one that `slots` belongs to, or in the same one
/// after it was cleared: only the disk and the recovery key are left. `u` came out of `slots`
/// with [`recover`]. It stays, and so do the recovery record and everything that `u` opens.
/// The PAK, the EAO, the epoch index, the sealed object and the password are new.
///
/// Only in a recovery start, and only when the index that `slots` names is not in this TPM. When
/// it is, this is the same TPM, and a counter above every bound means that the disk is an
/// old copy. Accepting that here would make the old copy count again.
///
/// `taken` as in [`Account`], for the accounts that open with this TPM. A number with an index that
/// is not named there is not used either: it can be of an account on another disk. Without a
/// free number the outcome is [`Error::Full`], and nothing was changed.
/// As with [`renew`], the first sign-in moves the counter. Nothing is stored here.
pub fn adopt(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    slots: &Slots,
    u: &Secret,
    secret: &[u8],
    taken: &[u32],
) -> Result<Set, Error> {
    let [Some(state), Some(seal), Some(approvals), Some(rcv)] = *slots else {
        return Err(O2Error::NoSet.into());
    };
    if secret.is_empty() {
        return Err(O2Error::EmptySecret.into());
    }
    let (state, sealed) = (State::decode(state)?, Seal::decode(seal)?);
    // No TPM here can verify the old mark, so a trust state in it is not signed again. Every
    // mark has zeros until the kernel supplies that state.
    let bare = (state.mark.tss_seq, state.mark.tss_digest) == NO_TRUST_STATE;
    if !state.completes(seal, approvals, rcv) || rcv.len() > RECORD_MAX || !bare {
        return Err(O2Error::Format.into());
    }
    epoch::open(
        &sealed.sealed_e,
        &state.enrol_salt,
        u,
        state.account,
        &state.epoch_name,
    )?;
    if pcrs(tpm)?.1 != RECOVERY {
        return Err(Error::NotApproved);
    }
    let mut free = None;
    for number in (0..EPOCHS).rev() {
        match epoch_at(tpm, number)? {
            // The Name has the number in it and [`recover`] proved it.
            Some(name) if name == state.epoch_name => return Err(Error::NotApproved),
            Some(_) => {}
            None if taken.contains(&(EPOCH_FIRST + u32::from(number))) => {}
            None => free = Some(number),
        }
    }
    let number = free.ok_or(Error::Full)?;
    let base = Base {
        account: state.account,
        name: state.name,
        set_seq: state.set_seq.checked_add(1).ok_or(O2Error::Format)?,
        generation: state.generation.checked_add(1).ok_or(O2Error::Format)?,
        rk_id: state.rk_id,
        d1_revision: state.d1_revision,
        tss: NO_TRUST_STATE,
        rcv,
    };
    let set = make(tpm, drbg, &base, number, RECOVERY, u, secret)?;
    check(tpm, &set, u, number)?;
    Ok(set)
}

/// Before [`adopt`] on a TPM without a registration, after the person confirmed that the other
/// accounts on it may go: the kernel removes every epoch index, unless it finds that the records of
/// the loader are in place. Then it removes none and this succeeds too.
pub fn make_room(tpm: &mut impl Tpm) -> Result<(), Error> {
    Ok(tpm.run(Op::MakeRoom, &[], &mut [])?)
}

/// The proof for the loader that the recovery key opened an account (ADR-TPM-RECOVERY-PROOF-20270101):
/// after [`adopt`], [`renew`] or [`reapprove`] in this start, and only after its set is stored.
/// Which account that was the kernel knows by itself.
pub fn prove(tpm: &mut impl Tpm) -> Result<(), Error> {
    Ok(tpm.run(Op::Prove, &[], &mut [])?)
}

/// `TPM_RC_HANDLE` for handle 1: no index.
const NO_INDEX: u32 = 0x18B;
/// `TPM_RC_NV_UNINITIALIZED`: one that an interrupted enrolment never wrote.
const NEVER_WRITTEN: u32 = 0x14A;

/// The Name of the epoch index with this number, if one is there. One that was never written
/// has no Name that a set can have, so here it is zeros. Nobody signs these two refusals. A
/// false one for another disk's index makes [`Op::DefineEpoch`] fail, which removes nothing in a
/// recovery start. One for the account's own index hides that this is its TPM, but whoever can
/// answer for the TPM can also remove that index: its owner password is empty.
fn epoch_at(tpm: &mut impl Tpm, number: u8) -> Result<Option<[u8; NAME_BYTES]>, Error> {
    match read_epoch(tpm, number) {
        Ok((_, name)) => Ok(Some(name)),
        Err(Fault::Refused(NEVER_WRITTEN)) => Ok(Some([0; NAME_BYTES])),
        Err(Fault::Refused(NO_INDEX)) => Ok(None),
        Err(fault) => Err(fault.into()),
    }
}

/// [`Op::Renew`] or [`Op::Reapprove`], and the set for the other side.
#[allow(clippy::too_many_arguments)]
fn again(
    tpm: &mut (impl Tpm + Derive),
    drbg: &mut Drbg,
    slots: &Slots,
    u: &Secret,
    secret: Option<&[u8]>,
    op: Op,
    // The keys that stay; they get the new signatures.
    keys: Option<&mut keys::Keys>,
) -> Result<Set, Error> {
    if secret.is_some_and(<[u8]>::is_empty) {
        return Err(O2Error::EmptySecret.into());
    }
    let proven = proven(tpm, slots, RECOVERY, op)?;
    let (state, number) = (&proven.state, proven.number);
    let secret = match secret {
        Some(secret) => {
            let salt = random(drbg);
            let key = tpm.derive(secret, &salt)?;
            Some((next(state.generation)?, salt, key))
        }
        None => None,
    };

    let mut request = Request::new();
    proven.head(&mut request, u);
    if op == Op::Reapprove {
        let what = Change {
            password: secret.is_some(),
            share: keys.as_ref().map_or(Share::None, |_| Share::Kept),
        };
        let (id, mac) = match &keys {
            Some(keys) => (keys.share, keys.macs[proven.stored.0]),
            None => ([0; 16], [0; 32]),
        };
        request.put(&[what.raw()]).put(&id).put(&mac);
        request.put(&proven.stored.1.pcr7);
    }
    request
        .wrapped(state.pak_public.as_slice(), state.pak_private.as_slice())
        .put(&[number]);
    let signed = run(tpm, op, &request).map_err(not_signed)?;
    if let Some(keys) = keys {
        keys::approved(keys, &signed[..]);
    }
    let seal = match secret {
        None => proven.seal,
        Some((generation, salt, key)) => {
            let (blob_public, blob_private, srk_name) = seal_secret(
                tpm,
                &state.pak_name,
                generation,
                &salt,
                u,
                &key,
                state.account,
            )?;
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
    // Not taken out of its result: a second copy of 4 KiB would stay on the stack.
    let set = proven.next_set(seal, &signed[..]);
    if let Ok(set) = &set {
        check(tpm, set, u, number)?;
    }
    set
}

fn next<N: TryFrom<u64> + Into<u64>>(value: N) -> Result<N, O2Error> {
    let next = value.into().checked_add(1).ok_or(O2Error::Format)?;
    N::try_from(next).map_err(|_| O2Error::Format)
}

fn not_signed(fault: Fault) -> Error {
    match fault {
        Fault::Refused(rc) if NOT_SIGNED.contains(&rc) => Error::NotApproved,
        // The PAK belongs to another TPM or was altered.
        Fault::Refused(rc) if refusal(rc) == Refusal::Integrity => Error::TpmChanged,
        fault => fault.into(),
    }
}

/// A whole stored set from which a next one can be made, and what the TPM says of now.
struct Proven<'a> {
    state: State,
    seal: Seal,
    rcv: &'a [u8],
    pcr7: [u8; 32],
    /// The epoch counter.
    counter: u64,
    number: u8,
    /// The stored approval that the TPM has to verify, and its place in the record.
    stored: (usize, Approval),
}

/// Refuses a set that is not whole, a start other than `phase`, and a transition that is
/// not over. The TPM decides about the signatures later; this only finds them. For
/// [`Op::Reapprove`] they may name another PCR 7.
#[inline(never)] // Its copies leave the stack before the TPM is asked again.
fn proven<'a>(
    tpm: &mut impl Tpm,
    slots: &Slots<'a>,
    phase: [u8; 32],
    op: Op,
) -> Result<Proven<'a>, Error> {
    let [Some(state), Some(seal), Some(approvals), Some(rcv)] = *slots else {
        return Err(O2Error::NoSet.into());
    };
    let (state, seal) = (State::decode(state)?, Seal::decode(seal)?);
    let approvals = Approvals::decode(approvals)?;
    // The new record names the digests of the new set, so a mixed set would become a whole one.
    let whole = state.completes(slots[1].unwrap_or(&[]), slots[2].unwrap_or(&[]), rcv)
        && state.pak_public.as_slice().len() == PAK_PUBLIC
        && rcv.len() <= RECORD_MAX;
    if seal.generation != state.generation || !whole {
        return Err(O2Error::Format.into());
    }
    let (pcr7, pcr13) = pcrs(tpm)?;
    if pcr13 != phase {
        return Err(Error::NotApproved);
    }
    let (number, counter) = counter(tpm, &state)?;
    // Item 4: an approval of a later epoch would outlive the first new sign-in.
    settled(&approvals, counter).map_err(|_| Error::NotApproved)?;
    let mut entries = approvals.entries().iter().enumerate();
    let (at, stored) = entries
        .find(|(_, a)| {
            a.branch == Branch::Closed
                && a.generation == state.generation
                && (a.pcr7 == pcr7 || op == Op::Reapprove)
                && a.bound == counter
                && state.mark.c_m == counter
        })
        .ok_or(Error::NotApproved)?;
    Ok(Proven {
        state,
        seal,
        rcv,
        pcr7,
        counter,
        number,
        stored: (at, *stored),
    })
}

impl Proven<'_> {
    /// The fields that [`Op::Renew`] and [`Op::Change`] start with.
    fn head<'r>(&self, request: &'r mut Request, u: &Secret) -> &'r mut Request {
        let state = &self.state;
        request
            .put(&o2::pak_auth(&state.enrol_salt, u, state.account)[..])
            .put(&state.generation.to_le_bytes())
            .put(&state.account.to_le_bytes())
            .put(&state.mark.tss_seq.to_le_bytes())
            .put(&state.mark.tss_digest)
            .put(&self.stored.1.mac)
            .put(&state.mark.mac)
    }

    /// The set with this seal record, for the next epoch. `signed`: the approvals of its
    /// password object and the mark, as the TPM signed them.
    #[inline(never)] // Its copies leave the stack before the TPM is asked again.
    fn next_set(&self, seal: Seal, signed: &[u8]) -> Result<Set, Error> {
        let (pcr7, generation, bound) = (self.pcr7, seal.generation, next(self.counter)?);
        let epoch_name = &self.state.epoch_name;
        let approvals = Approvals::new(&Branch::ALL.map(|branch| Approval {
            branch,
            generation,
            bound,
            pcr7,
            approved_policy: policy::approved(&pcr7, &branch.pcr13(), epoch_name, bound),
            mac: array(&signed[32 * branch as usize..]),
        }))?;
        let seal = Seal::new(seal)?;
        let mut set = Set {
            records: [[0; RECORD_MAX]; 4],
            lengths: [0; 4],
        };
        set.put(1, |out| seal.encode(out));
        set.put(2, |out| approvals.encode(out));
        set.put(3, |out| {
            out[..self.rcv.len()].copy_from_slice(self.rcv);
            self.rcv.len()
        });
        let [_, seal, approvals, rcv] = set.slots().map(|slot| slot.expect("encoded"));
        let state = State::new(State {
            set_seq: next(self.state.set_seq)?,
            last_epoch: bound,
            generation,
            mark: Mark {
                c_m: bound,
                mac: array(&signed[32 * Branch::ALL.len()..]),
                ..self.state.mark
            },
            set_digests: set_digests(seal, approvals, rcv),
            ..self.state
        })?;
        set.put(0, |out| state.encode(out));
        Ok(set)
    }
}

/// The next set as it will be stored, before it is. This tries what no opening of now can: it
/// is whole, `u` opens the epoch secret in it, and the TPM loads the sealed object and finds
/// its own signatures right.
fn check(tpm: &mut impl Tpm, set: &Set, u: &Secret, number: u8) -> Result<(), Error> {
    let [state, seal, approvals, rcv] = set.slots().map(|slot| slot.expect("encoded"));
    let (state, whole) = (State::decode(state)?, (seal, approvals, rcv));
    if !state.completes(whole.0, whole.1, whole.2) {
        return Err(O2Error::Format.into());
    }
    let (seal, approvals) = (Seal::decode(seal)?, Approvals::decode(approvals)?);
    epoch::open(
        &seal.sealed_e,
        &state.enrol_salt,
        u,
        state.account,
        &state.epoch_name,
    )?;
    let mut request = Request::new();
    request.put(&state.generation.to_le_bytes());
    for branch in Branch::ALL {
        let mut entries = approvals.entries().iter();
        let approval = entries
            .find(|a| a.branch == branch)
            .ok_or(O2Error::Format)?;
        request.put(&approval.mac);
    }
    request
        .wrapped(state.pak_public.as_slice(), state.pak_private.as_slice())
        .wrapped(seal.blob_public.as_slice(), seal.blob_private.as_slice())
        .put(&[number]);
    run(tpm, Op::Check, &request)?;
    Ok(())
}

/// `U` when `typed` is the recovery key of these records. Every other outcome is
/// `WrongSecret`, after the same work with the key: also without records, with records that
/// cannot be read, and for text that is no key at all.
pub fn check_key(slots: Option<&Slots>, typed: &[u8]) -> Result<Secret, Error> {
    let key = RecoveryKey::decode(typed);
    let known = key.is_ok();
    let key = key.unwrap_or_else(|_| RecoveryKey::from_bytes([0; RK_BYTES]));
    let found = slots.map(|slots| recover(slots, &key));
    // Without a record that a key can be tried on, one that no key opens.
    if !matches!(found, Some(Ok(_) | Err(Error::Records(O2Error::Auth)))) {
        let mut decoy = [0; recovery::RCV_BYTES];
        decoy[..recovery::MAGIC.len()].copy_from_slice(recovery::MAGIC);
        let _ = recovery::open(&decoy, 0, &key);
    }
    match found {
        Some(Ok(u)) if known => Ok(u),
        _ => Err(Error::WrongSecret),
    }
}

/// `U` under the `key` of a password in a new sealed object of this blob generation, and the name of the
/// storage root key.
#[allow(clippy::type_complexity)]
#[inline(never)]
fn seal_secret(
    tpm: &mut impl Tpm,
    pak_name: &[u8; NAME_BYTES],
    generation: u32,
    salt: &[u8; KEY_BYTES],
    u: &Secret,
    key: &Secret,
    account: u64,
) -> Result<(Blob<PUBLIC_MAX>, Blob<PRIVATE_MAX>, [u8; NAME_BYTES]), Error> {
    let auth = o2::seal_auth(salt, key, account);
    let mut masked = u.clone();
    o2::mask(&mut masked, salt, key, account);
    let mut request = Request::new();
    request
        .put(&auth[..])
        .put(&policy::sealed(pak_name, generation))
        .put(&masked[..]);
    let reply = run(tpm, Op::Seal, &request)?;
    let (public, private) = area::<SEALED_PUBLIC, _>(&reply)?;
    Ok((public, private, array(&reply[wrapped(SEALED_PUBLIC)..])))
}

/// Unlock with the set that `sets::select` chose. A wrong secret costs one of
/// the TPM's attempts, or two when a trial is confirmed while the TPM stops answering or
/// the operation runs out of time; a state without an approval costs none. The number of attempts is
/// whatever the TPM has: nothing here sets or checks it.
///
/// The kernel confirms a trial at a moment of its own, also during an unlock. It then
/// ends the running operation, unless the TPM already gave its verdict on the secret, or the TPM refuses the approval. So after such an
/// answer PCR 13 is read again, and only when it went from [`Branch::Open`] to
/// [`Branch::Sealed`] there is one more attempt. The caller lets `tpm` answer nothing after a lock, which rules that attempt out.
pub fn unlock(
    tpm: &mut (impl Tpm + Derive),
    slots: &Slots,
    secret: &[u8],
) -> Result<Secret, Error> {
    let [Some(state), Some(seal), Some(approvals), Some(_)] = *slots else {
        return Err(O2Error::NoSet.into());
    };
    let (state, seal) = (State::decode(state)?, Seal::decode(seal)?);
    let approvals = Approvals::decode(approvals)?;
    let lengths = [
        state.pak_public.as_slice().len(),
        seal.blob_public.as_slice().len(),
        seal.eao_public.as_slice().len(),
    ];
    // A record admits any length up to its maximum; a request has a fixed layout.
    if seal.generation != state.generation || lengths != [PAK_PUBLIC, SEALED_PUBLIC, EAO_PUBLIC] {
        return Err(O2Error::Format.into());
    }
    if secret.is_empty() {
        return Err(O2Error::EmptySecret.into());
    }
    let mut key = None;
    let first = pcrs(tpm)?;
    let error = match attempt(tpm, &state, &seal, &approvals, secret, &mut key, first) {
        Err(error @ (Error::NotApproved | Error::Tpm(Fault::Unavailable))) => error,
        done => return done,
    };
    match pcrs(tpm) {
        Ok(now) if (first.1, now.1) == (Branch::Open.pcr13(), Branch::Sealed.pcr13()) => {
            attempt(tpm, &state, &seal, &approvals, secret, &mut key, now)
        }
        // Without that reading nobody knows whether the start is approved.
        Err(fault) => Err(fault.into()),
        Ok(_) => Err(error),
    }
}

/// `TPM_RC_VALUE` for parameter 1. `PolicyAuthorize` gives it when the policy of the
/// session is not the approved one: PCR 13 changed after it was read.
const ANOTHER_POLICY: u32 = 0x1C4;

fn attempt(
    tpm: &mut (impl Tpm + Derive),
    state: &State,
    seal: &Seal,
    approvals: &Approvals,
    secret: &[u8],
    key: &mut Option<Secret>,
    now: ([u8; 32], [u8; 32]),
) -> Result<Secret, Error> {
    let (approval, u) = unseal(tpm, state, seal, approvals, secret, key, now)?;
    raise(tpm, state, seal, &approval, &u)?;
    Ok(u)
}

fn unseal(
    tpm: &mut (impl Tpm + Derive),
    state: &State,
    seal: &Seal,
    approvals: &Approvals,
    secret: &[u8],
    // Made once, and only when everything else is right.
    key: &mut Option<Secret>,
    now: ([u8; 32], [u8; 32]),
) -> Result<(Approval, Secret), Error> {
    let (number, _, approval) = live(tpm, state, approvals, now)?;
    let key = match key {
        Some(key) => &*key,
        None => &*key.insert(tpm.derive(secret, &seal.salt)?),
    };
    let auth = o2::seal_auth(&seal.salt, key, state.account);
    let mut request = Request::new();
    request
        .put(&auth[..])
        .put(&approval.approved_policy)
        .put(&o2::a_hash(&approval.approved_policy, state.generation))
        .put(&approval.mac)
        .put(&approval.bound.to_le_bytes())
        .put(&o2::policy_ref(state.generation))
        .wrapped(state.pak_public.as_slice(), state.pak_private.as_slice())
        .wrapped(seal.blob_public.as_slice(), seal.blob_private.as_slice())
        .put(&[number]);
    let mut u: Secret = Zeroizing::new([0; KEY_BYTES]);
    let request = &request.bytes[..request.at];
    tpm.run(Op::Unseal, request, &mut u[..])
        .map_err(not_opened)?;
    o2::mask(&mut u, &seal.salt, key, state.account);
    Ok((approval, u))
}

/// What a refused `Unseal` says.
fn not_opened(fault: Fault) -> Error {
    match fault {
        Fault::Refused(rc) => match refusal(rc) {
            Refusal::AuthFail => Error::WrongSecret,
            Refusal::Lockout => Error::Lockout,
            Refusal::PolicyFail => Error::NotApproved,
            // The private areas belong to another TPM or were altered.
            Refusal::Integrity => Error::TpmChanged,
            Refusal::Other if rc == ANOTHER_POLICY => Error::NotApproved,
            Refusal::Other => fault.into(),
        },
        fault => fault.into(),
    }
}

/// The number of the epoch index of this account and its value.
fn counter(tpm: &mut impl Tpm, state: &State) -> Result<(u8, u64), Error> {
    // `State::decode` refused every index out of the range.
    let number = (state.epoch_index - EPOCH_FIRST) as u8;
    let (counter, name) = read_epoch(tpm, number).map_err(|fault| match fault {
        // The index is gone, or was never written.
        Fault::Refused(_) => Error::TpmChanged,
        fault => fault.into(),
    })?;
    if name != state.epoch_name {
        return Err(Error::TpmChanged);
    }
    Ok((number, counter))
}

/// The approval of this set for the running state with its place in the record, and the
/// number of the epoch index.
fn live(
    tpm: &mut impl Tpm,
    state: &State,
    approvals: &Approvals,
    (pcr7, pcr13): ([u8; 32], [u8; 32]),
) -> Result<(u8, usize, Approval), Error> {
    let (number, counter) = counter(tpm, state)?;
    let name = &state.epoch_name;
    let (at, approval) = approvals
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.generation == state.generation && a.pcr7 == pcr7 && a.bound >= counter)
        // The digest alone would admit any value that the PAK once signed.
        .filter(|(_, a)| a.branch.pcr13() == pcr13)
        .filter(|(_, a)| a.approved_policy == policy::approved(&pcr7, &pcr13, name, a.bound))
        .max_by_key(|(_, a)| a.bound)
        .ok_or(Error::NotApproved)?;
    Ok((number, at, *approval))
}

/// The epoch secret, when `u` is of this account.
fn opens(state: &State, seal: &Seal, u: &Secret) -> Result<Secret, O2Error> {
    let (salt, name) = (&state.enrol_salt, &state.epoch_name);
    epoch::open(&seal.sealed_e, salt, u, state.account, name)
}

/// The end of every opening: `u` has to open the epoch secret, and the counter goes up to the
/// bound of `approval`, which the TPM just verified.
fn raise(
    tpm: &mut impl Tpm,
    state: &State,
    seal: &Seal,
    approval: &Approval,
    u: &Secret,
) -> Result<(), Error> {
    let number = (state.epoch_index - EPOCH_FIRST) as u8;
    let e = opens(state, seal, u)?;
    let eao_auth = o2::eao_auth(&state.enrol_salt, &e, state.account);
    let mut epoch = Epoch {
        tpm,
        eao: (seal.eao_public.as_slice(), seal.eao_private.as_slice()),
        auth: &eao_auth,
        number,
        fault: None,
    };
    let booted = Booted {
        branch: approval.branch,
        pcr7: approval.pcr7,
        generation: state.generation,
    };
    // An un-raised counter leaves a revoked approval live: no session (item 4).
    // Only the approval that the TPM just verified may move the counter.
    match raise_counter(&mut epoch, &Approvals::new(&[*approval])?, &booted) {
        Ok(_) => Ok(()),
        // Without a fault: the TPM reported an increment that it did not make.
        Err(O2Error::Busy) => Err(epoch.fault.unwrap_or(Fault::Unavailable).into()),
        Err(error) => Err(error.into()),
    }
}

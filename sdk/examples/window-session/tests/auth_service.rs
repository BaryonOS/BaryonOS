//! The authentication service with a screen, a disk, an init and a TPM that exist only
//! here. [`Model`] stands for the TPM, so that every test can run in CI;
//! `the_same_with_a_software_tpm` repeats the course of a sign-in and the power cuts
//! with the real commands against a disposable swtpm. Public TEST secrets only.
#[path = "../src/auth_service.rs"]
mod auth_service;
#[path = "../../../../services/auth/examples/swtpm/mod.rs"]
mod swtpm;

use auth_core::protector::{Derive, Fault, Op, Secret, Tpm};
use auth_core::wire::{self, Cause, Method, Snapshot, SIZE};
use auth_core::{delay_secs, State, MAX_DELAY_SECS, OFFER_SECS};
use auth_service::{AuthService, Machine, Place, Presence, Records, Screen, Session, StoreError};
use auth_service::{Turn, PLACE_MAX};
use keyring_core::o2::records::Branch;
use keyring_core::o2::{self, policy};
use nieuw_os_tpm_crb::codec::{EAO_PUBLIC, MAX_PRIVATE, PAK_PUBLIC, SEALED_PUBLIC};
use nieuw_os_tpm_crb::o2::{wrapped, PHASES, RECOVERY};
use nieuw_os_window_session::session::AUTH_TIMEOUT_MS;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::rc::Rc;

const HZ: u64 = 100;
const SCREEN: u32 = 7;
const PASSWORD: &[u8] = b"public TEST passphrase";
const NAME: &[u8] = "Zoë".as_bytes();

/// What a test does while a task runs, at the start of an operation of the TPM.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    /// The screen sends LOCK, or CANCEL.
    Lock,
    Cancel,
    /// Init locks by itself.
    InitLocks,
    /// The kernel starts another process as the screen.
    NewScreen,
}

/// How the disk takes the next write.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Write {
    Normal,
    /// Certainly not stored.
    Refused,
    /// The answer is lost: the record is stored, or not.
    Lost(bool),
    /// No answer ever comes, and reading fails too. The record is stored.
    Silent,
    /// No answer yet. Reading finds nothing, because the record comes later.
    Later,
    /// The answer is a failure, but the record is stored.
    Untrue,
    /// Other bytes than those that were sent are stored.
    Altered,
}

/// How init takes a request that it read.
#[derive(Clone, Copy, Debug, PartialEq)]
enum InitMood {
    Normal,
    /// It binds no session, and says so.
    Refuses,
    /// It does nothing and says nothing.
    Deaf,
    /// As before, but a lock works.
    OpensNothing,
}

/// The revision and the bytes of both places.
type Stored = [Option<(u64, Vec<u8>)>; 2];

struct World {
    recovery_calls: usize,
    recovery_answers: VecDeque<Option<bool>>,
    now: u64,
    epoch: u64,
    screen: u32,
    to_service: VecDeque<(u32, [u8; SIZE])>,
    to_screen: Vec<[u8; SIZE]>,
    /// Turns in which the queue to the screen, or to init, is full.
    screen_full: u64,
    init_full: u64,
    /// The sessions that init bound, and its answer.
    opened: Vec<(u64, u64)>,
    bound: Option<(u64, bool)>,
    init: InitMood,
    lock_asked: bool,
    disk: Stored,
    /// The revision of a place that is empty now.
    deleted: [u64; 2],
    damaged: [bool; 2],
    /// The disk does not answer, or only with a failure.
    silent: bool,
    /// A genuine initial storage publication is still pending until this tick.
    pending_until: u64,
    /// The first answer after a silence: what the disk had when that began.
    late: Option<Stored>,
    failing: bool,
    /// A newer version wrote the whole disk.
    newer: bool,
    write: Write,
    answer: Option<Result<(), StoreError>>,
    writes: usize,
    /// The save that the disk still has to carry out.
    outstanding: Option<(usize, u64, Vec<u8>)>,
    entropy: Option<u64>,
    branch: Option<Branch>,
    recovery_copy: bool,
    recovery: bool,
    /// The computer has too little memory to derive a key.
    small: bool,
    /// What comes while a key is derived, and how often that was done.
    deriving: Option<Event>,
    derived: usize,
    /// Operations of the TPM since the start, and what happens at one of them.
    operations: usize,
    event: Option<(usize, Event)>,
    /// Steps of the machine, and the one at which the power fails.
    steps: usize,
    cut: Option<usize>,
    /// So many reads fail, and so many after the next save.
    unread: [usize; 2],
    /// These messages come at these ticks, and the late save at this one.
    coming: VecDeque<(u64, Option<[u8; SIZE]>)>,
    lands: Option<u64>,
}
type Shared = Rc<RefCell<World>>;

/// The power failed.
struct Cut;

impl World {
    fn step(&mut self) {
        self.steps += 1;
        if self.cut == Some(self.steps) {
            self.cut = None;
            resume_unwind(Box::new(Cut));
        }
    }
    fn happens(&mut self, event: Event) {
        match event {
            Event::Lock => self.send(lock()),
            Event::Cancel => self.send(cancel()),
            Event::InitLocks => self.lock_asked = true,
            Event::NewScreen => self.screen += 1,
        }
    }
    fn send(&mut self, message: Option<[u8; SIZE]>) {
        self.to_service.push_back((self.screen, message.unwrap()));
    }
    /// The late save is carried out now.
    fn land(&mut self) {
        let (place, revision, record) = self.outstanding.take().expect("a late save");
        let current = self.disk[place].as_ref().map_or(0, |(at, _)| *at) == revision;
        if current {
            self.disk[place] = (!record.is_empty()).then_some((revision + 1, record));
            self.deleted[place] = revision + 1;
            self.writes += 1;
        }
        self.answer = Some(current.then_some(()).ok_or(StoreError::Failed));
    }
}

struct Front(Shared);
impl Screen for Front {
    fn receive(&mut self) -> Option<(u32, [u8; SIZE])> {
        self.0.borrow_mut().to_service.pop_front()
    }
    fn reply(&mut self, screen: u32, message: &[u8; SIZE]) -> bool {
        let mut world = self.0.borrow_mut();
        if screen != world.screen {
            // That process is gone, and its messages with it.
            return true;
        }
        if world.now < world.screen_full {
            return false;
        }
        world.to_screen.push(*message);
        true
    }
}
struct Disk(Shared);
impl Records for Disk {
    fn load(&mut self, places: &mut [Place; 2]) -> Option<Result<(), StoreError>> {
        let mut world = self.0.borrow_mut();
        if world.silent {
            if world.late.is_none() {
                world.late = Some(world.disk.clone());
            }
            return None;
        }
        if world.failing || world.unread[0] > 0 {
            world.unread[0] = world.unread[0].saturating_sub(1);
            return Some(Err(StoreError::Failed));
        }
        if world.newer {
            return Some(Err(StoreError::Newer));
        }
        if world.now < world.pending_until {
            return Some(Err(StoreError::Pending));
        }
        let disk = world.late.take().unwrap_or_else(|| world.disk.clone());
        for (i, place) in places.iter_mut().enumerate() {
            place.bytes = [0; PLACE_MAX];
            (place.presence, place.revision) = match &disk[i] {
                None => (Presence::Absent, world.deleted[i]),
                Some((revision, _)) if world.damaged[i] => (Presence::Damaged, *revision),
                Some((revision, bytes)) => {
                    place.bytes[..bytes.len()].copy_from_slice(bytes);
                    (Presence::Present(bytes.len()), *revision)
                }
            };
        }
        Some(Ok(()))
    }
    fn save(&mut self, place: usize, revision: u64, record: &[u8]) {
        let mut world = self.0.borrow_mut();
        // The power can fail before the commit and after it.
        world.step();
        world.unread = [world.unread[1], 0];
        let deleted = world.deleted[place];
        let stored = world.disk[place].as_ref().map_or(deleted, |(at, _)| *at);
        let write = world.write;
        let current = revision == stored;
        let fails = matches!(write, Write::Refused | Write::Lost(false) | Write::Later);
        if current && !fails {
            let mut record = record.to_vec();
            world.disk[place] = record.last_mut().is_some().then(|| {
                *record.last_mut().unwrap() ^= u8::from(write == Write::Altered);
                (revision + 1, record)
            });
            world.deleted[place] = revision + 1;
            world.writes += 1;
        }
        if write == Write::Later {
            world.outstanding = Some((place, revision, record.to_vec()));
        }
        world.step();
        world.answer = match write {
            Write::Normal | Write::Altered if current => Some(Ok(())),
            Write::Normal | Write::Altered | Write::Refused | Write::Untrue => {
                Some(Err(StoreError::Failed))
            }
            Write::Lost(_) => Some(Err(StoreError::Unknown)),
            Write::Silent | Write::Later => None,
        };
        if write == Write::Silent {
            world.silent = true;
        }
    }
    fn saved(&mut self) -> Option<Result<(), StoreError>> {
        self.0.borrow_mut().answer.take()
    }
}
struct Init(Shared);
impl Session for Init {
    fn open(&mut self, account: u64, epoch: u64) -> bool {
        let mut world = self.0.borrow_mut();
        if world.now < world.init_full {
            return false;
        }
        let binds = world.init == InitMood::Normal && epoch == world.epoch;
        if binds {
            world.opened.push((account, epoch));
        }
        if binds || world.init == InitMood::Refuses {
            world.bound = Some((epoch, binds));
        }
        true
    }
    fn opened(&mut self) -> Option<(u64, bool)> {
        self.0.borrow_mut().bound.take()
    }
    fn lock(&mut self, epoch: u64) -> bool {
        let mut world = self.0.borrow_mut();
        if world.now < world.init_full {
            return false;
        }
        assert_eq!(epoch, world.epoch);
        world.lock_asked = world.init != InitMood::Deaf;
        true
    }
}
struct Clock(Shared);
impl keyring_core::EntropySource for Clock {
    fn read(&mut self, out: &mut [u8]) -> Result<(), keyring_core::Status> {
        let mut world = self.0.borrow_mut();
        let seed = world
            .entropy
            .as_mut()
            .ok_or(keyring_core::Status::Entropy)?;
        *seed += 1;
        let mut word = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for byte in out {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            *byte = (word >> 24) as u8;
        }
        Ok(())
    }
}
impl Machine for Clock {
    fn wait(&mut self) -> Turn {
        let mut world = self.0.borrow_mut();
        world.now += 1;
        if world.coming.front().is_some_and(|(at, _)| world.now >= *at) {
            let (_, message) = world.coming.pop_front().unwrap();
            world.send(message);
        }
        if world.lands.is_some_and(|at| world.now >= at) {
            world.lands = None;
            world.land();
        }
        if core::mem::take(&mut world.lock_asked) {
            world.epoch += 1;
        }
        Turn {
            now: world.now,
            epoch: world.epoch,
            screen: world.screen,
        }
    }
    fn branch(&mut self) -> Option<Branch> {
        self.0.borrow().branch
    }
    fn recovery_copy(&mut self) -> bool {
        self.0.borrow().recovery_copy
    }
    fn older_chip(&mut self) -> bool {
        false
    }
    fn roomy(&mut self) -> bool {
        !self.0.borrow().small
    }
    fn recovery(&mut self) -> bool {
        self.0.borrow().recovery
    }
    fn ask_recovery(&mut self) -> Option<bool> {
        let mut world = self.0.borrow_mut();
        world.recovery_calls += 1;
        world.recovery_answers.pop_front().unwrap_or(Some(false))
    }
}

/// A TPM that a test can restart.
trait Chip: Tpm {
    fn power_cut(&mut self);
}
/// The rules of `protector` that a TPM keeps, and nothing of its cryptography: a
/// private area is readable here.
#[derive(Default)]
struct Model {
    made: u8,
    highest: u64,
    /// Not an ordinary start: PCR 13 has another value.
    phase: Option<[u8; 32]>,
    /// The kernel confirms the trial after this number of operations. `true`: it ends
    /// the operation that runs then.
    confirms: Option<(usize, bool)>,
    /// What arrives instead of the answer to `Unseal`.
    lost: Option<Fault>,
    /// The seconds of a lockout, when the TPM tells them.
    interval: Option<u32>,
    /// The same for `Pcrs`.
    unread: Option<Fault>,
    /// Value and write policy.
    counters: [Option<(u64, [u8; 32])>; 8],
}
const BAD_AUTH: Fault = Fault::Refused(0x9A2);
const REFUSED: Fault = Fault::Refused(0x18B);
const AUTH_FAIL: Fault = Fault::Refused(0x98E);
/// Of `PolicyAuthorize`, as a software TPM gives it.
const POLICY_FAIL: Fault = Fault::Refused(0x1C4);
/// What the PAK with this authValue signs, in place of its secret key.
fn approval(
    auth: &[u8],
    pcr13: &[u8; 32],
    name: &[u8; 34],
    bound: u64,
    generation: u32,
) -> [u8; 32] {
    let policy = policy::approved(&[0; 32], pcr13, name, bound);
    digest(&[auth, &o2::a_hash(&policy, generation)])
}
fn mark(auth: &[u8], state: &[u8], counter: u64) -> [u8; 32] {
    digest(&[auth, b"mark", state, &counter.to_le_bytes()])
}
fn digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut out = [0; 32];
    for (i, bytes) in out.chunks_mut(8).enumerate() {
        let mut hasher = DefaultHasher::new();
        (i, parts).hash(&mut hasher);
        bytes.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    out
}
impl Model {
    fn pcr13(&self) -> [u8; 32] {
        self.phase.unwrap_or(Branch::Closed.pcr13())
    }
    /// The value of an epoch index and its name.
    fn epoch(&self, number: usize) -> Result<(u64, [u8; 34]), Fault> {
        let (value, policy) = self.counters[number].ok_or(REFUSED)?;
        let index = nieuw_os_tpm_crb::o2::EPOCH_FIRST + number as u32;
        Ok((value, policy::epoch_name(index, &policy)))
    }
    fn wrap(&mut self, reply: &mut [u8], public: usize, private: &[&[u8]]) {
        self.made += 1;
        reply[..public].fill(self.made);
        let private = private.concat();
        reply[public..][..2].copy_from_slice(&(private.len() as u16).to_le_bytes());
        reply[public + 2..][..private.len()].copy_from_slice(&private);
    }
}
impl Derive for Model {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        Ok(Secret::new(digest(&[salt, secret])))
    }
}
impl Tpm for Model {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        assert_eq!(
            (request.len(), reply.len()),
            (op.request_len(), op.reply_len())
        );
        if let Some((left, stops)) = &mut self.confirms {
            if *left == 0 {
                let stops = *stops;
                (self.phase, self.confirms) = (Some(Branch::Sealed.pcr13()), None);
                if stops {
                    return Err(Fault::Unavailable);
                }
            } else {
                *left -= 1;
            }
        }
        let auth = request.get(..32).unwrap_or_default();
        let number = usize::from(request.last().copied().unwrap_or(0));
        match op {
            Op::Pcrs => {
                if let Some(fault) = self.unread {
                    return Err(fault);
                }
                reply[32..].copy_from_slice(&self.pcr13());
            }
            Op::CreatePak => self.wrap(reply, PAK_PUBLIC, &[auth]),
            Op::CreateEao => self.wrap(reply, EAO_PUBLIC, &[auth]),
            Op::DefineEpoch => self.counters[number] = Some((0, auth.try_into().unwrap())),
            Op::EpochAdvance => {
                if request[32 + EAO_PUBLIC + 2..][..32] != *auth {
                    return Err(AUTH_FAIL);
                }
                let counter = self.counters[number].as_mut().ok_or(REFUSED)?;
                self.highest += 1;
                counter.0 = self.highest;
            }
            Op::EpochRead => {
                let (value, name) = self.epoch(number)?;
                reply[..8].copy_from_slice(&value.to_le_bytes());
                reply[8..].copy_from_slice(&name);
            }
            Op::Seal => {
                self.wrap(
                    reply,
                    SEALED_PUBLIC,
                    &[auth, &request[32..64], &request[64..]],
                );
                reply[wrapped(SEALED_PUBLIC) + 1] = 0x0B;
            }
            Op::Reapprove | Op::Adopt | Op::MakeRoom | Op::Prove => {
                unreachable!("only after a check that no loader makes yet")
            }
            Op::Renew => {
                if request[148 + PAK_PUBLIC + 2..][..32] != *auth {
                    return Err(BAD_AUTH);
                }
                let (counter, name) = self.epoch(number)?;
                if self.pcr13() != RECOVERY {
                    return Err(Fault::Unavailable);
                }
                let generation = u32::from_le_bytes(request[32..36].try_into().unwrap());
                let state = &request[36..84];
                if request[84..116] != approval(auth, &PHASES[0], &name, counter, generation)
                    || request[116..148] != mark(auth, state, counter)
                {
                    return Err(REFUSED);
                }
                for (signature, pcr13) in reply.chunks_mut(32).zip(PHASES) {
                    let signed = approval(auth, &pcr13, &name, counter + 1, generation + 1);
                    signature.copy_from_slice(&signed);
                }
                reply[96..].copy_from_slice(&mark(auth, state, counter + 1));
            }
            Op::Check => {
                let (counter, name) = self.epoch(number)?;
                if self.pcr13() != RECOVERY {
                    return Err(Fault::Unavailable);
                }
                let generation = u32::from_le_bytes(request[..4].try_into().unwrap());
                let pak = &request[100 + PAK_PUBLIC + 2..][..32];
                for (signature, pcr13) in request[4..100].chunks(32).zip(PHASES) {
                    if *signature != approval(pak, &pcr13, &name, counter + 1, generation) {
                        return Err(REFUSED);
                    }
                }
            }
            Op::SealShare | Op::Share | Op::Change | Op::Replace => {
                panic!("this service has no security keys")
            }
            Op::Interval => reply.copy_from_slice(&self.interval.ok_or(REFUSED)?.to_le_bytes()),
            Op::Mark => {
                let (counter, _) = self.epoch(number)?;
                reply.copy_from_slice(&mark(auth, &request[32..80], counter));
            }
            Op::Approve => {
                let pak = request.len() - 1 - MAX_PRIVATE;
                if request[pak..][..32] != *auth {
                    return Err(AUTH_FAIL);
                }
                let (counter, name) = self.epoch(number)?;
                if self.pcr13() != PHASES[0] {
                    return Err(Fault::Unavailable);
                }
                let generation = u32::from_le_bytes(request[32..36].try_into().unwrap());
                for (signature, pcr13) in reply.chunks_mut(32).zip(PHASES) {
                    signature.copy_from_slice(&approval(auth, &pcr13, &name, counter, generation));
                }
            }
            Op::Unseal => {
                let sealed = request.len() - 1 - wrapped(SEALED_PUBLIC);
                let private = &request[sealed + SEALED_PUBLIC + 2..][..MAX_PRIVATE];
                let pak = &request[sealed - MAX_PRIVATE..][..32];
                let bound = u64::from_le_bytes(request[128..136].try_into().unwrap());
                let (value, name) = self.epoch(number)?;
                if let Some(fault) = self.lost {
                    return Err(fault);
                }
                if value > bound || request[96..128] != digest(&[pak, &request[64..96]]) {
                    return Err(REFUSED);
                }
                if request[32..64] != policy::approved(&[0; 32], &self.pcr13(), &name, bound) {
                    return Err(POLICY_FAIL);
                }
                if private[..32] != *auth {
                    return Err(AUTH_FAIL);
                }
                reply.copy_from_slice(&private[64..96]);
            }
        }
        Ok(())
    }
}
impl Chip for Model {
    fn power_cut(&mut self) {}
}
impl Chip for swtpm::Swtpm {
    fn power_cut(&mut self) {
        self.rest_and_cut();
    }
}

/// The TPM of the service: every operation is a step, and a moment for an event.
struct Wired<'a, T>(&'a mut T, &'a Shared);
impl<T: Tpm> Derive for Wired<'_, T> {
    /// Argon2id itself has its own tests; here only when it runs counts.
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        let mut world = self.1.borrow_mut();
        world.derived += 1;
        if let Some(event) = world.deriving.take() {
            world.happens(event);
        }
        if world.small {
            return Err(Fault::LittleMemory);
        }
        Ok(Secret::new(digest(&[salt, secret])))
    }
}
impl<T: Tpm> Tpm for Wired<'_, T> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        let mut world = self.1.borrow_mut();
        world.step();
        world.operations += 1;
        let operation = world.operations;
        if let Some((_, event)) = world.event.take_if(|(at, _)| *at == operation) {
            world.happens(event);
        }
        drop(world);
        self.0.run(op, request, reply)
    }
}

const LOCK_ID: u64 = 4;
fn lock() -> Option<[u8; SIZE]> {
    wire::request(wire::LOCK, LOCK_ID, &[1, 0, 0, 0, 0, 0, 0, 0])
}
fn cancel() -> Option<[u8; SIZE]> {
    wire::request(wire::CANCEL, LOCK_ID, &[])
}

type Service = AuthService<Disk, Front, Init, Clock>;
struct Computer<T> {
    world: Shared,
    service: Service,
    tpm: T,
    id: u64,
}
#[derive(Clone, Debug, PartialEq)]
struct Answer {
    id: u64,
    status: i32,
    seen: Snapshot,
    extra: Vec<u8>,
}
fn start(world: &Shared) -> Service {
    let on = || world.clone();
    AuthService::new(HZ, Disk(on()), Front(on()), Init(on()), Clock(on()))
}
fn new<T: Chip>(tpm: T) -> Computer<T> {
    let world = Rc::new(RefCell::new(World {
        // Long after the start of the kernel.
        now: 1_000_000,
        epoch: 1,
        screen: SCREEN,
        to_service: VecDeque::new(),
        to_screen: Vec::new(),
        screen_full: 0,
        init_full: 0,
        opened: Vec::new(),
        bound: None,
        init: InitMood::Normal,
        lock_asked: false,
        disk: [None, None],
        deleted: [0; 2],
        damaged: [false; 2],
        silent: false,
        pending_until: 0,
        late: None,
        failing: false,
        newer: false,
        write: Write::Normal,
        answer: None,
        writes: 0,
        outstanding: None,
        entropy: Some(0),
        branch: Some(Branch::Closed),
        recovery_copy: false,
        recovery: false,
        small: false,
        deriving: None,
        derived: 0,
        operations: 0,
        event: None,
        steps: 0,
        recovery_calls: 0,
        recovery_answers: VecDeque::new(),
        cut: None,
        unread: [0; 2],
        coming: VecDeque::new(),
        lands: None,
    }));
    Computer {
        service: start(&world),
        world,
        tpm,
        id: 100,
    }
}
impl<T: Chip> Computer<T> {
    /// The power goes off and on: only the disk and the TPM keep something.
    fn restart(&mut self) {
        self.tpm.power_cut();
        {
            let mut world = self.world.borrow_mut();
            world.to_service.clear();
            world.to_screen.clear();
            (world.answer, world.event, world.cut) = (None, None, None);
            (world.epoch, world.lock_asked) = (1, false);
            (world.bound, world.outstanding) = (None, None);
        }
        self.service = start(&self.world);
    }
    fn turns(&mut self, count: u64) {
        for _ in 0..count {
            self.service.turn(&mut Wired(&mut self.tpm, &self.world));
        }
    }
    /// Everything that the screen got since the last call.
    fn answers(&mut self) -> Vec<Answer> {
        let replies = core::mem::take(&mut self.world.borrow_mut().to_screen);
        let decoded = replies.iter().map(|reply| {
            let (_, id, status, seen, extra) = wire::decode_reply(reply).expect("a reply");
            // This service has no Key Service and no public secret.
            assert_eq!(
                seen.flags & !(wire::UPDATE_TRIAL | wire::RECOVERY_COPY | wire::RECOVERY_START),
                0
            );
            let extra = extra.to_vec();
            Answer {
                id,
                status,
                seen,
                extra,
            }
        });
        decoded.collect()
    }
    fn next_id(&mut self) -> u64 {
        self.id += 1;
        self.id
    }
    /// Sends one request and waits for its answer.
    fn ask(&mut self, message: Option<[u8; SIZE]>) -> Answer {
        let id = wire::ids(&message.unwrap()).1;
        self.world.borrow_mut().send(message);
        for _ in 0..10 * WAIT {
            self.turns(1);
            if let Some(answer) = self.answers().into_iter().find(|answer| answer.id == id) {
                return answer;
            }
        }
        panic!("no answer");
    }
    fn list(&mut self) -> Result<Vec<(u64, Vec<u8>)>, i32> {
        loop {
            let id = self.next_id();
            let Answer { status, extra, .. } = self.ask(wire::request(wire::LIST, id, &[0; 8]));
            match status {
                wire::GRANTED => {
                    let entries = extra[8..].chunks(wire::ENTRY).map(|entry| {
                        let account = u64::from_le_bytes(entry[..8].try_into().unwrap());
                        (account, entry[9..9 + usize::from(entry[8])].to_vec())
                    });
                    return Ok(entries.collect());
                }
                wire::BUSY => {}
                status => return Err(status),
            }
        }
    }
    fn enrol(&mut self) -> Answer {
        let id = self.next_id();
        self.ask(wire::enrol(id, NAME, PASSWORD))
    }
    fn confirm(&mut self, copy: &[u8]) -> Answer {
        let id = self.next_id();
        self.ask(wire::confirm(id, copy))
    }
    /// First use without a mistake: the account and the symbols of its recovery key.
    fn first_use(&mut self) -> (u64, Vec<u8>) {
        assert_eq!(self.list(), Ok(vec![]));
        let key = self.enrol();
        assert_eq!((key.status, key.extra.len()), (wire::GRANTED, 39));
        let made = self.confirm(&key.extra);
        assert_eq!(made.status, wire::GRANTED);
        let account = u64::from_le_bytes(made.extra.try_into().unwrap());
        assert_ne!(account, 0);
        let mut key = key.extra;
        key.retain(|symbol| *symbol != b'-');
        (account, key)
    }
    fn verify(&mut self, account: u64, method: Method, secret: &[u8]) -> Answer {
        let id = self.next_id();
        self.ask(wire::verify(id, account, method, secret))
    }
    fn activate(&mut self, ticket: &[u8]) -> Answer {
        let id = self.next_id();
        self.ask(wire::request(wire::ACTIVATE, id, ticket))
    }
    /// A sign-in as far as the session; checks what init was told.
    fn sign_in(&mut self, account: u64, method: Method, secret: &[u8]) {
        self.world.borrow_mut().opened.clear();
        let ticket = self.verify(account, method, secret);
        assert_eq!(ticket.status, wire::GRANTED);
        assert!(self.world.borrow().opened.is_empty());
        assert_eq!(self.activate(&ticket.extra).status, wire::GRANTED);
        let world = self.world.borrow();
        assert_eq!(world.opened, [(account, world.epoch)]);
    }
    fn lock(&mut self) {
        let epoch = self.world.borrow().epoch;
        let answer = self.ask(lock());
        assert_eq!(
            (answer.status, answer.seen.state),
            (wire::GRANTED, State::Locked as u8)
        );
        // Init really locked, and not only the service.
        assert_eq!(self.world.borrow().epoch, epoch + 1);
    }
    /// The one account, which signs in; or none, and then first use works. Whether
    /// there was one.
    fn is_whole(&mut self) -> bool {
        let accounts = self.list().expect("a list");
        match accounts[..] {
            [] => {
                let (account, _) = self.first_use();
                self.sign_in(account, Method::Password, PASSWORD);
                false
            }
            [(account, ref name)] => {
                assert_eq!(name, NAME);
                self.sign_in(account, Method::Password, PASSWORD);
                true
            }
            _ => panic!("more than one account"),
        }
    }
}
const WAIT: u64 = 30 * HZ;
const NEW: &[u8] = b"a new passphrase";

/// A forgotten password.
impl Computer<Model> {
    fn start_as(&mut self, recovery: bool) {
        self.restart();
        let phase = if recovery {
            RECOVERY
        } else {
            Branch::Closed.pcr13()
        };
        self.tpm.phase = Some(phase);
        {
            let mut world = self.world.borrow_mut();
            (world.recovery, world.branch) = (recovery, (!recovery).then_some(Branch::Closed));
            (world.write, world.silent, world.late) = (Write::Normal, false, None);
        }
        self.service = start(&self.world);
        self.list().expect("a list");
    }
    fn ticket(&mut self, account: u64, key: &[u8]) -> [u8; wire::TICKET] {
        let answer = self.verify(account, Method::Recovery, key);
        assert_eq!(answer.status, wire::GRANTED);
        answer.extra.try_into().unwrap()
    }
    fn renew(&mut self, account: u64, key: &[u8], secret: &[u8]) -> Answer {
        let ticket = self.ticket(account, key);
        let id = self.next_id();
        self.ask(wire::renew(id, &ticket, secret))
    }
    /// Which of these passwords open the account in an ordinary start.
    fn opening<const N: usize>(&mut self, account: u64, secrets: [&[u8]; N]) -> [bool; N] {
        secrets.map(|secret| {
            self.start_as(false);
            let answer = self.verify(account, Method::Password, secret);
            // The older records are deleted after the answer.
            self.turns(2);
            answer.status == wire::GRANTED
        })
    }
    fn sides(&self) -> [bool; 2] {
        let world = self.world.borrow();
        [0, 1].map(|i| world.disk[i].is_some())
    }
}

#[test]
fn a_new_password_replaces_a_forgotten_one_for_good() {
    let mut computer = new(Model::default());
    let (account, key) = computer.first_use();
    computer.sign_in(account, Method::Password, PASSWORD);
    let mut old = PASSWORD;
    // Twice, so that each side was once the new one.
    for (round, new) in [NEW, b"the third passphrase"].into_iter().enumerate() {
        computer.start_as(true);
        let opened = computer.world.borrow().opened.len();
        assert_eq!(computer.renew(account, &key, new).status, wire::GRANTED);
        assert_eq!(computer.world.borrow().opened.len(), opened, "no session");
        assert_eq!(computer.sides(), [true; 2]);
        let before = computer.world.borrow().disk.clone();
        // One use: the ticket is gone, and no password opens anything in this start.
        let answer = computer.verify(account, Method::Password, new);
        assert_eq!(answer.status, wire::INVALID);
        assert_eq!(
            computer.opening(account, [old, new, old]),
            [false, true, false]
        );
        assert_eq!(
            computer.sides(),
            [round == 1, round == 0],
            "the older side is gone"
        );
        // The disk from before the first sign-in comes back: the TPM moved on.
        let after = core::mem::replace(&mut computer.world.borrow_mut().disk, before);
        computer.world.borrow_mut().disk[usize::from(round == 0)] = None;
        assert_eq!(computer.opening(account, [old]), [false]);
        computer.world.borrow_mut().disk = after;
        computer.start_as(false);
        computer.sign_in(account, Method::Password, new);
        old = new;
    }
}

/// The person forgets the new one too, before it was ever used.
#[test]
fn a_password_that_was_never_used_can_be_replaced_as_well() {
    let mut computer = new(Model::default());
    let (account, key) = computer.first_use();
    computer.start_as(true);
    assert_eq!(computer.renew(account, &key, NEW).status, wire::GRANTED);
    let third = b"the third passphrase";
    // In the same start, and in a later one.
    assert_eq!(
        computer.renew(account, &key, b"mistyped").status,
        wire::GRANTED
    );
    computer.start_as(true);
    assert_eq!(computer.renew(account, &key, third).status, wire::GRANTED);
    assert_eq!(computer.sides(), [true; 2]);
    let secrets = [PASSWORD, NEW, b"mistyped", third];
    assert_eq!(
        computer.opening(account, secrets),
        [false, false, false, true]
    );
    computer.start_as(true);
    computer.ticket(account, &key);
}

/// A wrong key, an account that does not exist, a computer without an account and records
/// that nobody can read: one answer.
#[test]
fn a_recovery_key_that_opens_nothing_says_nothing_about_the_computer() {
    let mut full = new(Model::default());
    let (account, key) = full.first_use();
    let mut wrong = key.clone();
    wrong.swap(0, 31);
    let mut other = new(Model::default());
    other.world.borrow_mut().entropy = Some(77);
    let (_, foreign) = other.first_use();
    assert_ne!(foreign, key);
    let mut damaged = new(Model::default());
    let (number, right) = damaged.first_use();
    damaged.world.borrow_mut().damaged = [true; 2];
    let mut computers = [full, damaged, new(Model::default())];
    for (label, at, account, key) in [
        ("no key", 0, account, &wrong),
        ("another key", 0, account, &foreign),
        ("another account", 0, account ^ 1, &key),
        ("damaged", 1, number, &right),
        ("empty", 2, account, &key),
    ] {
        let computer = &mut computers[at];
        computer.restart();
        computer.tpm.phase = Some(RECOVERY);
        {
            let mut world = computer.world.borrow_mut();
            (world.recovery, world.branch) = (true, None);
        }
        computer.service = start(&computer.world);
        computer.turns(3 * HZ);
        let (operations, writes) = {
            let world = computer.world.borrow();
            (world.operations, world.writes)
        };
        let answer = computer.verify(account, Method::Recovery, key);
        let told = (answer.status, answer.extra.len(), answer.seen.failures);
        assert_eq!(told, (wire::DENIED, 0, 1), "{label}");
        let world = computer.world.borrow();
        assert_eq!(
            (world.operations, world.writes),
            (operations, writes),
            "{label}"
        );
    }
}

/// Runs a renewal of a fresh account after `before`; `None` when the power failed.
fn renewal(
    before: impl FnOnce(&mut World),
) -> (Computer<Model>, u64, Vec<u8>, Option<Vec<Answer>>) {
    let mut computer = new(Model::default());
    let (account, key) = computer.first_use();
    computer.start_as(true);
    let ticket = computer.ticket(account, &key);
    before(&mut computer.world.borrow_mut());
    computer
        .world
        .borrow_mut()
        .send(wire::renew(RENEWAL, &ticket, NEW));
    let ran = catch_unwind(AssertUnwindSafe(|| computer.turns(100)));
    let answers = ran.is_ok().then(|| computer.answers());
    (computer, account, key, answers)
}
const RENEWAL: u64 = 7777;

#[test]
fn a_power_cut_at_every_step_of_a_renewal_leaves_one_password() {
    let mut new_ones = 0;
    for cut in 1.. {
        let (mut computer, account, key, answers) =
            renewal(|world| world.cut = Some(world.steps + cut));
        let [old, new] = computer.opening(account, [PASSWORD, NEW]);
        assert!(old != new, "cut {cut}");
        new_ones += usize::from(new);
        computer.start_as(true);
        computer.ticket(account, &key);
        if let Some(answers) = answers {
            assert!(new && answers[0].status == wire::GRANTED);
            assert_eq!(new_ones, 2, "one cut came after the commit");
            assert!(cut > 6);
            break;
        }
    }
}

#[test]
fn a_lock_at_every_step_of_a_renewal_tells_the_truth() {
    for event in [
        Event::Lock,
        Event::Cancel,
        Event::InitLocks,
        Event::NewScreen,
    ] {
        for at in 1.. {
            let (mut computer, account, key, answers) =
                renewal(|world| world.event = Some((world.operations + at, event)));
            let answers = answers.expect("no power cut");
            let finished = computer.world.borrow().event.is_some();
            let [old, new] = computer.opening(account, [PASSWORD, NEW]);
            assert!(old != new);
            for answer in answers.iter().filter(|answer| answer.id == RENEWAL) {
                assert_eq!(answer.status == wire::GRANTED, new, "{event:?} {at}");
            }
            computer.start_as(true);
            computer.ticket(account, &key);
            if finished {
                assert!(new && at > 5);
                break;
            }
            assert!(old, "nothing is stored after {event:?} at {at}");
        }
    }
}

/// `BUSY` until the disk tells which password counts.
#[test]
fn a_renewal_is_answered_only_when_the_disk_tells_what_it_has() {
    for (write, stored) in [
        (Write::Refused, false),
        (Write::Lost(true), true),
        (Write::Lost(false), false),
        (Write::Untrue, true),
        (Write::Altered, false),
        // The write is carried out long after its time.
        (Write::Later, true),
    ] {
        // The disk also fails to answer the first reads after it.
        for unread in [0, 1, 3] {
            let (mut computer, account, _, answers) = renewal(|world| {
                (world.write, world.unread) = (write, [0, unread]);
                world.lands = (write == Write::Later).then_some(world.now + 400 * HZ);
            });
            let answer = &answers.unwrap()[0];
            let expected = if stored {
                wire::GRANTED
            } else {
                wire::UNAVAILABLE
            };
            assert_eq!((answer.id, answer.status), (RENEWAL, expected), "{write:?}");
            let opened = computer.opening(account, [PASSWORD, NEW]);
            assert_eq!(opened, [!stored, stored], "{write:?} {unread}");
        }
    }
}

/// Nothing is tried while the older records are deleted or the disk is read, so the right
/// secret is not counted as a wrong one.
#[test]
fn a_right_secret_that_comes_at_a_bad_moment_is_not_a_failure() {
    let (mut computer, account, key, _) = renewal(|_| ());
    computer.start_as(false);
    {
        let mut world = computer.world.borrow_mut();
        world.write = Write::Later;
        world.send(wire::verify(1, account, Method::Password, NEW));
        let now = world.now;
        world.lands = Some(now + 20 * HZ);
        world
            .coming
            .push_back((now + 5 * HZ, wire::request(wire::CANCEL, 2, &[])));
        world.coming.push_back((
            now + 6 * HZ,
            wire::verify(3, account, Method::Password, NEW),
        ));
    }
    computer.turns(100);
    let answers = computer.answers();
    let third = answers.iter().find(|answer| answer.id == 3).unwrap();
    assert_eq!((third.status, third.seen.failures), (wire::LOCKED, 0));
    assert_eq!(computer.sides(), [false, true]);

    computer.start_as(true);
    computer.world.borrow_mut().silent = true;
    let answer = computer.verify(account, Method::Recovery, &key);
    assert_eq!(answer.status, wire::LOCKED);
    {
        let mut world = computer.world.borrow_mut();
        let at = world.now + 5 * HZ;
        world
            .coming
            .push_back((at, wire::verify(9, account, Method::Recovery, &key)));
    }
    computer.turns(3 * HZ);
    let answers = computer.answers();
    assert_eq!((answers[0].id, answers[0].status), (9, wire::LOCKED));
    assert_eq!(answers[0].seen.failures, 0);
}

/// A side that is no side hides nothing; one of a newer version does.
#[test]
fn a_malformed_side_does_not_hide_the_good_one() {
    let mut computer = new(Model::default());
    let (account, key) = computer.first_use();
    computer.world.borrow_mut().disk[1] = Some((1, vec![0; 300]));
    assert_eq!(computer.opening(account, [PASSWORD]), [true]);
    computer.start_as(true);
    assert_eq!(computer.renew(account, &key, NEW).status, wire::GRANTED);
    assert_eq!(computer.opening(account, [PASSWORD, NEW]), [false, true]);
}

/// The disk changes after the key was checked: another recovery record, and a newer version.
#[test]
fn a_renewal_takes_only_the_recovery_record_that_the_key_opened() {
    let mut other = new(Model::default());
    other.world.borrow_mut().entropy = Some(77);
    let (_, foreign) = other.first_use();
    assert_ne!(foreign, Vec::<u8>::new());
    let theirs = other.world.borrow().disk[0].clone().unwrap().1;
    for newer in [false, true] {
        let (computer, _, _, answers) = renewal(|world| {
            let (_, side) = world.disk[0].as_mut().unwrap();
            if newer {
                side[6] = 6;
            } else {
                *side = with_recovery_of(side, &theirs);
            }
        });
        let answer = &answers.unwrap()[0];
        let cause = if newer { Cause::Newer } else { Cause::Records };
        let told = (answer.status, &answer.extra[..]);
        assert_eq!(told, (wire::UNAVAILABLE, &[cause as u8][..]));
        assert_eq!(computer.sides(), [true, false], "nothing is written");
    }
}

/// `side` with the recovery record of `other`, and a digest in its state that fits.
fn with_recovery_of(side: &[u8], other: &[u8]) -> Vec<u8> {
    use keyring_core::o2::records::{set_digests, State, RECORD_MAX};
    use keyring_core::o2::side::{pack, unpack, SIDE_MAX};
    let (mut slots, theirs) = (unpack(side).unwrap(), unpack(other).unwrap());
    slots[3] = theirs[3];
    let [state, seal, approvals, rcv] = slots.map(Option::unwrap);
    let state = State::new(State {
        set_digests: set_digests(seal, approvals, rcv),
        ..State::decode(state).unwrap()
    })
    .unwrap();
    let mut encoded = [0; RECORD_MAX];
    let length = state.encode(&mut encoded);
    slots[0] = Some(&encoded[..length]);
    let mut record = [0; SIDE_MAX];
    let length = pack(&slots, &mut record).unwrap();
    record[..length].to_vec()
}

/// A trial of an update deletes nothing: the version before it may have to go on.
#[test]
fn the_older_side_stays_in_the_trial_of_an_update() {
    let (mut computer, account, _, _) = renewal(|_| ());
    computer.start_as(false);
    computer.tpm.phase = Some(Branch::Open.pcr13());
    computer.world.borrow_mut().branch = Some(Branch::Open);
    computer.service = start(&computer.world);
    computer.turns(3 * HZ);
    let answer = computer.verify(account, Method::Password, NEW);
    assert_eq!(answer.status, wire::GRANTED);
    computer.turns(2);
    assert_eq!(computer.sides(), [true; 2]);
}

/// First use, restarts, sign-in, wrong secrets, the recovery key and the locks.
fn the_course_of_a_sign_in<T: Chip>(tpm: T) -> Computer<T> {
    let mut computer = new(tpm);
    let (account, key) = computer.first_use();
    assert_eq!(computer.list(), Ok(vec![(account, NAME.to_vec())]));
    // First use opens no session.
    assert!(computer.world.borrow().opened.is_empty());
    computer.sign_in(account, Method::Password, PASSWORD);
    computer.lock();
    computer.sign_in(account, Method::Password, PASSWORD);

    computer.restart();
    assert_eq!(computer.list(), Ok(vec![(account, NAME.to_vec())]));
    for (account, method, secret) in [
        (account, Method::Password, &b"another passphrase"[..]),
        (account, Method::LocalPin, PASSWORD),
        // The right secret for an account that does not exist.
        (account ^ 1, Method::Password, PASSWORD),
    ] {
        let answer = computer.verify(account, method, secret);
        assert_eq!((answer.status, answer.extra.len()), (wire::DENIED, 0));
    }
    assert_eq!(computer.world.borrow().opened.len(), 1);
    computer.sign_in(account, Method::Password, PASSWORD);
    computer.lock();

    let before = computer.world.borrow().operations;
    // The right recovery key signs nobody in here, and nothing is done with it.
    let answer = computer.verify(account, Method::Recovery, &key);
    assert_eq!((answer.status, answer.seen.failures), (wire::INVALID, 0));
    assert_eq!(computer.world.borrow().operations, before);
    computer
}

/// The power fails at every step of a first use, and the next start is whole.
fn power_cuts<T: Chip>(tpm: T) -> usize {
    let mut computer = new(tpm);
    let mut accounts = 0;
    for cut in 1.. {
        computer.world.borrow_mut().disk = [None, None];
        computer.restart();
        assert_eq!(computer.list(), Ok(vec![]));
        let key = computer.enrol().extra;
        let steps = {
            let mut world = computer.world.borrow_mut();
            world.cut = Some(world.steps + cut);
            world.steps
        };
        // Nothing touched the TPM or the disk before the typed copy.
        let finished = catch_unwind(AssertUnwindSafe(|| computer.confirm(&key)));
        if let Ok(answer) = finished {
            assert_eq!(answer.status, wire::GRANTED);
            assert_eq!(computer.world.borrow().steps - steps, cut - 1);
            assert_eq!(accounts, 1, "only a cut after the commit left an account");
            return cut - 1;
        }
        computer.restart();
        accounts += usize::from(computer.is_whole());
    }
    unreachable!()
}

#[test]
fn an_account_signs_in_after_a_restart_and_only_with_its_own_tpm() {
    let mut computer = the_course_of_a_sign_in(Model::default());
    // The TPM was replaced: only the recovery environment helps.
    computer.tpm = Model::default();
    let (account, _) = computer.list().unwrap()[0];
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
    assert_eq!(answer.extra, [Cause::Records as u8]);
}

/// The first start after an update opens the account, and makes none.
#[test]
fn a_trial_start_signs_in_and_makes_no_account() {
    let mut computer = new(Model::default());
    assert_eq!(computer.list(), Ok(vec![]));
    // Init may go on calling the start a trial, or follow the confirmation.
    for (branch, phase) in [
        (Branch::Open, Branch::Open),
        (Branch::Open, Branch::Sealed),
        (Branch::Sealed, Branch::Sealed),
    ] {
        computer.world.borrow_mut().branch = Some(branch);
        computer.tpm.phase = Some(phase.pcr13());
        let answer = computer.enrol();
        assert_eq!(
            (answer.status, &answer.extra[..]),
            (wire::UNAVAILABLE, &[1][..])
        );
    }
    assert_eq!(computer.world.borrow().operations, 0);
    // Init is wrong about the start: the TPM is not.
    computer.world.borrow_mut().branch = Some(Branch::Closed);
    let answer = computer.enrol();
    let refused = (wire::UNAVAILABLE, vec![Cause::NotApproved as u8]);
    assert_eq!((answer.status, answer.extra), refused);
    let operations = computer.world.borrow().operations;
    assert_eq!(
        operations, 1,
        "only the PCRs were read, and no key was shown"
    );
    assert_eq!(computer.list(), Ok(vec![]));

    computer.tpm.phase = None;
    let (account, _) = computer.first_use();
    for phase in [Branch::Open, Branch::Sealed, Branch::Closed] {
        computer.world.borrow_mut().branch = Some(phase);
        computer.restart();
        computer.tpm.phase = Some(phase.pcr13());
        assert_eq!(computer.list(), Ok(vec![(account, NAME.to_vec())]));
        let answer = computer.verify(account, Method::Password, b"wrong");
        assert_eq!((answer.status, answer.seen.failures), (wire::DENIED, 1));
        // The screen tells that an update is tried.
        let told = answer.seen.flags & wire::UPDATE_TRIAL != 0;
        assert_eq!(told, phase == Branch::Open);
        computer.world.borrow_mut().now += 100 * HZ;
        computer.sign_in(account, Method::Password, PASSWORD);
    }
}

/// The value for the page permits nothing: whatever the kernel says, the TPM of a start
/// of the recovery copy gives no key.
#[test]
fn the_recovery_copy_signs_nobody_in_whatever_the_kernel_says() {
    let mut computer = new(Model::default());
    let (account, key) = computer.first_use();
    for (branch, recovery_copy) in [
        (None, true),
        (None, false),
        (Some(Branch::Closed), false),
        (Some(Branch::Closed), true),
        (Some(Branch::Open), true),
    ] {
        {
            let mut world = computer.world.borrow_mut();
            (world.branch, world.recovery_copy) = (branch, recovery_copy);
        }
        computer.restart();
        computer.tpm.phase = Some([0x5A; 32]);
        assert_eq!(computer.list(), Ok(vec![(account, NAME.to_vec())]));
        for (method, secret, refused) in [
            // The TPM says this, not the value of the kernel.
            (
                Method::Password,
                PASSWORD,
                (wire::LOCKED, vec![Cause::NotApproved as u8]),
            ),
            (Method::Recovery, &key[..], (wire::INVALID, vec![])),
        ] {
            let answer = computer.verify(account, method, secret);
            let got = (answer.status, answer.extra);
            assert_eq!(got, refused, "{branch:?} {recovery_copy}");
            let told = answer.seen.flags & wire::RECOVERY_COPY != 0;
            assert_eq!(told, recovery_copy);
            computer.world.borrow_mut().now += 1000 * HZ;
        }
    }
    // The account still works in an ordinary start.
    {
        let mut world = computer.world.borrow_mut();
        (world.branch, world.recovery_copy) = (Some(Branch::Closed), false);
    }
    computer.restart();
    computer.tpm.phase = None;
    assert!(computer.is_whole());
}

/// The kernel of the recovery environment, or another kernel that a recovery start refuses the
/// TPM: neither opens a session, and no password is called wrong.
#[test]
fn neither_kernel_signs_anybody_in_during_a_recovery_start() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    for (recovery, refused) in [
        (true, (wire::INVALID, vec![])),
        (false, (wire::LOCKED, vec![Cause::NotApproved as u8])),
    ] {
        {
            let mut world = computer.world.borrow_mut();
            (world.branch, world.recovery) = (None, recovery);
        }
        computer.restart();
        computer.tpm.unread = Some(Fault::OtherStart);
        assert_eq!(computer.list(), Ok(vec![(account, NAME.to_vec())]));
        let answer = computer.verify(account, Method::Password, PASSWORD);
        assert_eq!((answer.status, answer.extra), refused);
        assert_eq!(answer.seen.failures, 0);
        let enrol = computer.enrol().status;
        assert!(enrol != wire::GRANTED, "{enrol}");
    }
}

/// Only with a TPM in which this is a recovery start.
#[test]
fn the_recovery_environment_works_only_in_a_recovery_start() {
    for (phase, works) in [(RECOVERY, 1), (Branch::Closed.pcr13(), 0), ([0; 32], 0)] {
        let mut computer = new(Model::default());
        computer.first_use();
        (computer.world.borrow_mut().branch, computer.tpm.phase) = (None, Some(phase));
        computer.world.borrow_mut().recovery = true;
        computer.restart();
        computer.turns(3 * HZ);
        assert_eq!(computer.service.works(), works, "{phase:x?}");
    }
}

/// The request for a recovery start needs no secret, so it opens nothing and waits for
/// nothing here: only the kernel knows whether this start may ask.
#[test]
fn a_recovery_start_is_asked_only_while_nobody_is_signed_in() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let recover = |computer: &mut Computer<Model>| {
        let id = computer.next_id();
        computer.ask(wire::request(wire::RECOVER, id, &[])).status
    };
    let calls = |computer: &Computer<Model>| computer.world.borrow().recovery_calls;
    computer.world.borrow_mut().recovery_answers =
        VecDeque::from([None, None, Some(true), Some(false)]);
    assert_eq!(recover(&mut computer), wire::BUSY);
    // Between two questions a lock and a wrong password get their own answer.
    let id = computer.next_id();
    assert_eq!(
        computer.ask(wire::request(wire::CANCEL, id, &[])).status,
        wire::GRANTED
    );
    let wrong = computer.verify(account, Method::Password, b"not this one");
    assert_eq!(wrong.status, wire::DENIED);
    assert_eq!(recover(&mut computer), wire::BUSY);
    assert_eq!(recover(&mut computer), wire::GRANTED);
    assert_eq!(recover(&mut computer), wire::UNAVAILABLE);
    assert_eq!(calls(&computer), 4);
    // With bytes behind it the message is no request.
    let id = computer.next_id();
    let long = computer.ask(wire::request(wire::RECOVER, id, &[1]));
    assert_eq!((long.status, calls(&computer)), (wire::INVALID, 4));

    // An open session, and a ticket that waits for one.
    computer.turns(40 * HZ);
    let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
    assert_eq!(recover(&mut computer), wire::INVALID);
    assert_eq!(computer.activate(&ticket).status, wire::GRANTED);
    assert_eq!(recover(&mut computer), wire::INVALID);
    assert_eq!(calls(&computer), 4);

    // The recovery environment does not ask for itself.
    computer.world.borrow_mut().recovery = true;
    computer.restart();
    computer.turns(3 * HZ);
    assert_eq!(recover(&mut computer), wire::INVALID);
    assert_eq!(calls(&computer), 4);
}

/// The kernel confirms an update only while this holds.
#[test]
fn an_update_works_once_the_accounts_are_read_and_the_tpm_answers() {
    let trial = || {
        let mut computer = new(Model::default());
        computer.world.borrow_mut().branch = Some(Branch::Open);
        computer.tpm.phase = Some(Branch::Open.pcr13());
        assert_eq!(computer.service.works(), 0);
        computer
    };
    // No account yet is a good answer.
    let mut computer = trial();
    computer.turns(3);
    assert_eq!(computer.service.works(), 2);
    assert_eq!(computer.world.borrow().operations, 1);

    // No answer of the TPM, and then one for a start that has no approval.
    let mut computer = trial();
    computer.tpm.confirms = Some((0, true));
    computer.turns(3);
    assert_eq!(computer.world.borrow().operations, 1);
    computer.tpm.phase = Some([7; 32]);
    computer.world.borrow_mut().now += HZ;
    computer.turns(3);
    assert_eq!(computer.world.borrow().operations, 2);
    assert_eq!(computer.service.works(), 0);
    computer.tpm.phase = Some(Branch::Sealed.pcr13());
    computer.world.borrow_mut().now += HZ;
    computer.turns(3);
    assert_eq!(computer.service.works(), 2);

    // The disk does not tell the accounts.
    let mut computer = trial();
    computer.world.borrow_mut().failing = true;
    computer.turns(3);
    assert_eq!(computer.service.works(), 0);

    // No random numbers: no password can be checked.
    let mut computer = trial();
    computer.world.borrow_mut().entropy = None;
    computer.turns(3);
    assert_eq!(computer.service.works(), 0);

    // What failed at a password after a good answer counts until the next good answer.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.restart();
    computer.world.borrow_mut().branch = Some(Branch::Open);
    computer.tpm.phase = Some(Branch::Open.pcr13());
    computer.turns(3);
    assert_eq!(computer.service.works(), 1);
    computer.verify(account, Method::Password, b"wrong");
    assert_eq!(computer.service.works(), 1);
    for disk in [false, true] {
        computer.world.borrow_mut().now += 100 * HZ;
        computer.world.borrow_mut().failing = disk;
        computer.tpm.lost = (!disk).then_some(Fault::Unavailable);
        let answer = computer.verify(account, Method::Password, PASSWORD);
        assert_eq!(answer.status, wire::LOCKED);
        computer.turns(3);
        assert_eq!(computer.service.works(), 0);
        computer.world.borrow_mut().failing = false;
        computer.tpm.lost = None;
        computer.world.borrow_mut().now += HZ;
        computer.turns(3);
        assert_eq!(computer.service.works(), 1);
    }

    // An ordinary start has nothing to confirm.
    let mut computer = new(Model::default());
    computer.turns(3);
    assert_eq!(computer.service.works(), 0);
    assert_eq!(computer.world.borrow().operations, 0);
}

/// An account, and a trial start that the kernel confirms after `after` operations.
fn in_a_trial(after: usize, stops: bool) -> (Computer<Model>, u64) {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.restart();
    computer.tpm.phase = Some(Branch::Open.pcr13());
    computer.world.borrow_mut().branch = Some(Branch::Open);
    assert_eq!(computer.list(), Ok(vec![(account, NAME.to_vec())]));
    computer.tpm.confirms = Some((after, stops));
    (computer, account)
}

/// The person does not see the confirmation, whenever it comes.
#[test]
fn a_confirmation_at_every_step_of_a_check_refuses_no_right_password() {
    // PCR 13, epoch, unseal, epoch, epoch.
    const STEPS: usize = 5;
    for (after, stops) in (0..=STEPS).flat_map(|after| [(after, false), (after, true)]) {
        let (mut computer, account) = in_a_trial(after, stops);
        if (after, stops) == (0, true) {
            // Nobody knows what PCR 13 was: the person tries again.
            let answer = computer.verify(account, Method::Password, PASSWORD);
            assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
            computer.world.borrow_mut().now += 2 * HZ;
        }
        computer.sign_in(account, Method::Password, PASSWORD);
        assert_eq!(computer.tpm.confirms.is_some(), after == STEPS);
        // The rest of that start: a lock and an unlock.
        computer.tpm.confirms = Some((0, false));
        computer.lock();
        computer.sign_in(account, Method::Password, PASSWORD);

        if after != 0 && after < 3 {
            let (mut computer, account) = in_a_trial(after, stops);
            let answer = computer.verify(account, Method::Password, b"wrong");
            assert_eq!((answer.status, answer.seen.failures), (wire::DENIED, 1));
        }
    }
}

#[test]
fn a_check_is_repeated_only_after_a_confirmation_and_not_after_a_lock() {
    // The unseal is stopped for another reason: PCR 13 is read once more, no attempt.
    let (mut computer, account) = in_a_trial(100, false);
    computer.tpm.lost = Some(Fault::Unavailable);
    let before = computer.world.borrow().operations;
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
    assert_eq!(computer.world.borrow().operations, before + 4);

    // The second attempt fails as well: there is no third one.
    let (mut computer, account) = in_a_trial(2, true);
    computer.tpm.lost = Some(Fault::Unavailable);
    let before = computer.world.borrow().operations;
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
    assert_eq!(computer.world.borrow().operations, before + 6);

    // The confirmation and a lock at the same operation.
    for event in [
        Event::Lock,
        Event::Cancel,
        Event::InitLocks,
        Event::NewScreen,
    ] {
        for (stops, secret) in [
            (false, PASSWORD),
            (true, PASSWORD),
            (false, b"wrong"),
            (true, b"wrong"),
        ] {
            let (mut computer, account) = in_a_trial(2, stops);
            let before = computer.world.borrow().operations;
            computer.world.borrow_mut().event = Some((before + 3, event));
            let id = computer.next_id();
            let verify = wire::verify(id, account, Method::Password, secret);
            computer.world.borrow_mut().send(verify);
            computer.turns(100);
            let world = computer.world.borrow();
            assert_eq!(world.operations, before + 3, "{event:?}");
            assert!(world.event.is_none() && world.opened.is_empty());
        }
    }
}

/// The TPM did not compare the password, so nobody guessed wrong.
#[test]
fn another_start_refuses_the_password_without_counting_it() {
    let mut computer = new(Model::default());
    assert_eq!(computer.list(), Ok(vec![]));
    let key = computer.enrol().extra;
    assert_eq!(computer.confirm(&key).status, wire::GRANTED);
    let (account, _) = computer.list().unwrap()[0];
    for phase in [[0; 32], [0x5A; 32]] {
        computer.tpm.phase = Some(phase);
        for secret in [PASSWORD, &b"wrong"[..]] {
            computer.world.borrow_mut().now += 100 * HZ;
            let answer = computer.verify(account, Method::Password, secret);
            assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
            assert_eq!(answer.extra, [Cause::NotApproved as u8]);
        }
    }
    computer.tpm.phase = None;
    computer.world.borrow_mut().now += 100 * HZ;
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!(answer.status, wire::GRANTED);
}

/// Only the right password gets that far, so the screen must not see that it did: the reply
/// is that of a TPM which is silent before its verdict.
#[test]
fn a_failure_after_the_tpm_accepted_the_password_looks_like_one_before_it() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    // PCR 13, epoch, unseal; then the TPM is silent.
    computer.tpm.confirms = Some((3, true));
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert!(computer.tpm.confirms.is_none());
    assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
    assert_eq!(answer.extra, [Cause::TpmSilent as u8]);
    computer.world.borrow_mut().now += 2 * HZ;
    computer.tpm.lost = Some(Fault::Unavailable);
    let before = computer.verify(account, Method::Password, b"wrong");
    assert_eq!((before.status, before.extra), (answer.status, answer.extra));
    // The check after it can tell its own failure again.
    computer.tpm.phase = Some([0x5A; 32]);
    computer.world.borrow_mut().now += 2 * HZ;
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!(answer.extra, [Cause::NotApproved as u8]);
}

/// A lockout, and an answer that does not arrive or was changed on the way: the
/// service cannot tell a wrong guess, but still slows the next one down.
#[test]
fn a_check_without_a_verdict_counts_nothing_and_slows_the_next_one() {
    let mut computer = new(Model::default());
    assert_eq!(computer.list(), Ok(vec![]));
    let key = computer.enrol().extra;
    assert_eq!(computer.confirm(&key).status, wire::GRANTED);
    let (account, _) = computer.list().unwrap()[0];
    for (fault, cause) in [
        (Fault::Refused(0x921), Cause::TpmLockout),
        (Fault::Refused(0x922), Cause::TpmSilent),
        (Fault::Unavailable, Cause::TpmSilent),
        (Fault::Absent, Cause::NoTpm),
    ] {
        computer.tpm.lost = Some(fault);
        for secret in [PASSWORD, &b"wrong"[..]] {
            computer.world.borrow_mut().now += 2 * HZ;
            let answer = computer.verify(account, Method::Password, secret);
            assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
            let told = match cause {
                Cause::TpmLockout => vec![5, 0, 0],
                _ => vec![cause as u8],
            };
            assert_eq!(answer.extra, told);
            let next = computer.verify(account, Method::Password, secret);
            assert_eq!(next.status, wire::THROTTLED);
        }
    }
    // A TPM that is locked out says when it takes one attempt again. The minutes are only
    // for the screen: the wait of the service stays the same.
    computer.tpm.lost = Some(Fault::Refused(0x921));
    for (interval, minutes) in [
        (Some(0), 0),
        (Some(1), 1),
        (Some(600), 10),
        (Some(7201), 121),
        (Some(u32::MAX), u16::MAX),
        (None, 0),
    ] {
        computer.tpm.interval = interval;
        computer.world.borrow_mut().now += 2 * HZ;
        let answer = computer.verify(account, Method::Password, PASSWORD);
        assert_eq!(answer.extra[0], Cause::TpmLockout as u8);
        assert_eq!(answer.extra[1..], minutes.to_le_bytes());
        assert_eq!(answer.seen.failures, 0);
    }
    computer.tpm.lost = Some(Fault::Absent);
    // Withdrawn during the first operation of the TPM.
    computer.world.borrow_mut().now += 2 * HZ;
    let operation = computer.world.borrow().operations + 1;
    computer.world.borrow_mut().event = Some((operation, Event::Cancel));
    let id = computer.next_id();
    let message = wire::verify(id, account, Method::Password, PASSWORD);
    computer.world.borrow_mut().send(message);
    computer.turns(20);
    assert!(computer.answers().iter().all(|answer| answer.id != id));
    let next = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((next.status, next.seen.failures), (wire::THROTTLED, 0));

    computer.tpm.lost = None;
    computer.world.borrow_mut().now += 2 * HZ;
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((answer.status, answer.seen.failures), (wire::GRANTED, 0));
}

#[test]
fn a_power_cut_at_every_step_leaves_a_whole_account_or_none() {
    assert!(power_cuts(Model::default()) > 15);
}

#[test]
#[ignore = "needs swtpm: SWTPM=/usr/bin/swtpm cargo test --test auth_service -- --ignored"]
fn the_same_with_a_software_tpm() {
    let binary = std::env::var("SWTPM").expect("the path of swtpm");
    for (name, course) in [("course", true), ("cuts", false)] {
        let dir = std::env::temp_dir().join(format!("auth-service-{}-{name}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let tpm = swtpm::Swtpm::start(&binary, &dir);
        if course {
            the_course_of_a_sign_in(tpm);
        } else {
            power_cuts(tpm);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_wrong_password_waits_longer_each_time_also_for_the_right_one() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    for failures in 1..=6 {
        let answer = computer.verify(account, Method::Password, &[b'x'; 32]);
        assert_eq!(
            (answer.status, answer.seen.failures),
            (wire::DENIED, failures)
        );
        let wait = delay_secs(failures);
        assert_eq!(answer.seen.retry_after_ms, wait * 1000);
        if wait != 0 {
            let before = computer.world.borrow().operations;
            let early = computer.verify(account, Method::Password, PASSWORD);
            assert_eq!(early.status, wire::THROTTLED);
            assert_eq!(computer.world.borrow().operations, before);
            computer.world.borrow_mut().now += wait * HZ;
        }
    }
    computer.sign_in(account, Method::Password, PASSWORD);
}

#[test]
fn a_typing_error_names_its_group_and_nothing_is_stored_yet() {
    let mut computer = new(Model::default());
    computer.list().unwrap();
    let key = computer.enrol().extra;
    let mut typed = key.clone();
    typed[10] = if key[10] == b'0' { b'1' } else { b'0' };
    let answer = computer.confirm(&typed);
    assert_eq!(
        (answer.status, &answer.extra[..]),
        (wire::INVALID, &[3][..])
    );
    assert_eq!(answer.seen.failures, 0);
    let world = computer.world.borrow();
    // The read before the key.
    assert_eq!((world.steps, world.writes), (1, 0));
    drop(world);
    let loose = String::from_utf8(key).unwrap().to_lowercase();
    let answer = computer.confirm(loose.replace('-', "  ").as_bytes());
    assert_eq!(answer.status, wire::GRANTED);
}

#[test]
fn a_lock_at_every_step_of_first_use_ends_it() {
    for event in [
        Event::Lock,
        Event::Cancel,
        Event::InitLocks,
        Event::NewScreen,
    ] {
        // The first operation is the read before the key.
        for at in 2.. {
            let mut computer = new(Model::default());
            computer.list().unwrap();
            let key = computer.enrol().extra;
            computer.world.borrow_mut().event = Some((at, event));
            let id = computer.next_id();
            computer.world.borrow_mut().send(wire::confirm(id, &key));
            computer.turns(100);
            let answers = computer.answers();
            if computer.world.borrow().event.is_some() {
                // The enrolment had fewer operations.
                assert!(at > 10);
                assert_eq!(answers[0].status, wire::GRANTED);
                break;
            }
            // Not one operation more, and nothing stored.
            let world = computer.world.borrow();
            assert_eq!((world.operations, world.writes), (at, 0), "{event:?}");
            drop(world);
            let answers: Vec<_> = answers.iter().map(|a| (a.id, a.status)).collect();
            let expected = match event {
                Event::Lock | Event::Cancel => vec![(LOCK_ID, wire::GRANTED)],
                Event::InitLocks => vec![(id, wire::LOCKED)],
                Event::NewScreen => vec![],
            };
            assert_eq!(answers, expected, "{event:?}");
            // The key of the ended attempt is gone.
            assert_eq!(computer.confirm(&key).status, wire::LOCKED);
            assert!(!computer.is_whole());
        }
    }
}

#[test]
fn a_lock_at_every_step_of_a_check_opens_nothing() {
    for event in [
        Event::Lock,
        Event::Cancel,
        Event::InitLocks,
        Event::NewScreen,
    ] {
        for (at, secret) in (1..=3).flat_map(|at| [(at, PASSWORD), (at, b"wrong")]) {
            let mut computer = new(Model::default());
            let (account, _) = computer.first_use();
            {
                let mut world = computer.world.borrow_mut();
                world.event = Some((world.operations + at, event));
            }
            let id = computer.next_id();
            let verify = wire::verify(id, account, Method::Password, secret);
            computer.world.borrow_mut().send(verify);
            computer.turns(100);
            assert_eq!(computer.world.borrow().event, None);
            let answers: Vec<_> = computer
                .answers()
                .iter()
                .map(|a| (a.id, a.status))
                .collect();
            let expected = match event {
                Event::Lock | Event::Cancel => vec![(LOCK_ID, wire::GRANTED)],
                Event::InitLocks => vec![(id, wire::LOCKED)],
                Event::NewScreen => vec![],
            };
            assert_eq!(answers, expected, "{event:?} at {at}");
            assert!(computer.world.borrow().opened.is_empty());
            computer.sign_in(account, Method::Password, PASSWORD);
        }
    }
}

#[test]
fn a_lock_while_a_key_is_derived_ends_the_attempt_before_the_tpm() {
    for event in [
        Event::Lock,
        Event::Cancel,
        Event::InitLocks,
        Event::NewScreen,
    ] {
        let expected = |id| match event {
            Event::Lock | Event::Cancel => vec![(LOCK_ID, wire::GRANTED)],
            Event::InitLocks => vec![(id, wire::LOCKED)],
            Event::NewScreen => vec![],
        };
        let told = |computer: &mut Computer<Model>| -> Vec<_> {
            let answers = computer.answers();
            answers.iter().map(|a| (a.id, a.status)).collect()
        };
        // At first use, where the first operation is the read before the key.
        let mut computer = new(Model::default());
        computer.list().unwrap();
        let key = computer.enrol().extra;
        let before = computer.world.borrow().operations;
        computer.world.borrow_mut().deriving = Some(event);
        let id = computer.next_id();
        computer.world.borrow_mut().send(wire::confirm(id, &key));
        computer.turns(100);
        assert_eq!(told(&mut computer), expected(id), "{event:?}");
        let world = computer.world.borrow();
        assert_eq!((world.derived, world.writes), (1, 0));
        // At most the look at the PCRs that comes before every key.
        assert!(world.operations <= before + 1, "{event:?}");
        drop(world);
        // At a sign-in, with a right and a wrong password.
        for secret in [PASSWORD, b"wrong"] {
            let mut computer = new(Model::default());
            let (account, _) = computer.first_use();
            let before = {
                let mut world = computer.world.borrow_mut();
                world.deriving = Some(event);
                (world.derived, world.operations)
            };
            let id = computer.next_id();
            let verify = wire::verify(id, account, Method::Password, secret);
            computer.world.borrow_mut().send(verify);
            computer.turns(100);
            assert_eq!(told(&mut computer), expected(id), "{event:?}");
            let world = computer.world.borrow();
            assert_eq!(world.derived, before.0 + 1);
            // The PCRs and the epoch, which need no password.
            assert_eq!(world.operations, before.1 + 2, "{event:?}");
            assert!(world.opened.is_empty());
            drop(world);
            computer.sign_in(account, Method::Password, PASSWORD);
        }
    }
}

#[test]
fn a_computer_with_too_little_memory_says_so_and_asks_the_tpm_nothing() {
    let mut whole = new(Model::default());
    let (account, key) = whole.first_use();
    let disk = whole.world.borrow().disk.clone();
    for (stored, recovery) in [(false, false), (true, false), (true, true)] {
        let mut computer = new(Model::default());
        let (method, secret) = if recovery {
            (Method::Recovery, &key[..])
        } else {
            (Method::Password, PASSWORD)
        };
        if stored {
            computer.world.borrow_mut().disk = disk.clone();
        }
        computer.start_as(recovery);
        computer.world.borrow_mut().small = true;
        computer.service = start(&computer.world);
        let before = computer.world.borrow().operations;
        assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
        let mut answers = vec![(wire::LOCKED, computer.verify(account, method, secret))];
        if !recovery {
            answers.push((wire::UNAVAILABLE, computer.enrol()));
        }
        for (status, answer) in answers {
            assert_eq!(answer.status, status);
            assert_eq!(answer.extra, [Cause::LittleMemory as u8]);
            assert_eq!(answer.seen.failures, 0);
        }
        let world = computer.world.borrow();
        assert_eq!((world.derived, world.writes), (0, 0));
        assert_eq!(world.operations, before);
    }
    // An update that starts here is never confirmed, so the release before it comes back.
    let mut computer = new(Model::default());
    computer.world.borrow_mut().disk = disk;
    computer.restart();
    computer.tpm.phase = Some(Branch::Open.pcr13());
    computer.world.borrow_mut().branch = Some(Branch::Open);
    computer.world.borrow_mut().small = true;
    computer.service = start(&computer.world);
    assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!(answer.status, wire::LOCKED);
    assert_eq!(computer.service.works(), 0);
}

#[test]
fn a_full_queue_loses_no_reply_no_session_and_no_lock() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let full = |computer: &Computer<_>, screen, init| {
        let mut world = computer.world.borrow_mut();
        (world.screen_full, world.init_full) = (world.now + screen, world.now + init);
    };
    full(&computer, 500, 0);
    let ticket = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!(ticket.status, wire::GRANTED);
    full(&computer, 0, 500);
    assert_eq!(computer.activate(&ticket.extra).status, wire::GRANTED);
    assert_eq!(computer.world.borrow().opened, [(account, 1)]);
    full(&computer, 0, 500);
    computer.lock();

    // Both at once, with a question during the check: three answers, in order.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    full(&computer, 500, 0);
    let ids = [(); 3].map(|()| computer.next_id());
    let status = |id| wire::request(wire::STATUS, id, &[]);
    {
        let mut world = computer.world.borrow_mut();
        world.send(wire::verify(ids[0], account, Method::Password, PASSWORD));
        world.send(status(ids[1]));
        world.send(status(ids[2]));
    }
    computer.turns(600);
    let answers: Vec<_> = computer
        .answers()
        .iter()
        .map(|a| (a.id, a.status))
        .collect();
    assert_eq!(
        answers,
        [
            (ids[1], wire::BUSY),
            (ids[0], wire::GRANTED),
            (ids[2], wire::GRANTED)
        ]
    );

    // Init never takes the session: the attempt ends, and through a lock.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
    full(&computer, 0, WAIT + 100);
    let epoch = computer.world.borrow().epoch;
    assert_eq!(computer.activate(&ticket).status, wire::LOCKED);
    let world = computer.world.borrow();
    assert!(world.opened.is_empty() && world.epoch == epoch + 1);
    drop(world);

    // Init locks by itself while the request of the service still waits: once is enough,
    // because the late one would end the next session.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.sign_in(account, Method::Password, PASSWORD);
    full(&computer, 0, 100);
    computer.world.borrow_mut().send(lock());
    computer.turns(10);
    computer.world.borrow_mut().epoch += 1;
    computer.turns(10);
    assert_eq!(computer.answers()[0].status, wire::GRANTED);
    computer.turns(200);
    assert_eq!(computer.world.borrow().epoch, 2);
}

#[test]
fn extra_copy_time_needs_an_answer_and_does_not_store_an_account() {
    let mut computer = new(Model::default());
    assert_eq!(computer.list(), Ok(vec![]));
    let key = computer.enrol();
    let steps = computer.world.borrow().steps;
    computer.world.borrow_mut().now += (OFFER_SECS - 30) * HZ;
    let id = computer.next_id();
    let answer = computer.ask(wire::request(wire::EXTEND, id, &key.id.to_le_bytes()));
    assert_eq!(answer.status, wire::GRANTED);
    assert_eq!(answer.extra[0], 1);
    let until = u64::from_le_bytes(answer.extra[1..].try_into().unwrap());
    assert_eq!(computer.world.borrow().steps, steps);
    assert_eq!(computer.list(), Ok(vec![]));
    computer.world.borrow_mut().now = until - HZ;
    assert_eq!(computer.confirm(&key.extra).status, wire::GRANTED);
    assert_eq!(computer.list().unwrap().len(), 1);
}

#[test]
fn a_queued_extension_is_checked_at_the_new_deadline() {
    for ticks_left in [1, 0] {
        let mut computer = new(Model::default());
        assert_eq!(computer.list(), Ok(vec![]));
        let key = computer.enrol();
        let id = computer.next_id();
        // The time runs from the request; the TPM took one tick before the key came.
        let until = computer.world.borrow().now - 1 + 2 * OFFER_SECS * HZ;
        {
            let mut world = computer.world.borrow_mut();
            world.now += (OFFER_SECS - 30) * HZ;
            world.screen_full = until - ticks_left;
            world.send(wire::request(wire::EXTEND, id, &key.id.to_le_bytes()));
        }
        computer.turns(1);
        assert!(computer.world.borrow().to_service.is_empty());
        assert!(computer.answers().is_empty());

        // Clock::wait advances one tick before the queued reply is retried.
        computer.world.borrow_mut().now = until - ticks_left - 1;
        computer.turns(1);
        let answers = computer.answers();
        assert_eq!(answers.len(), 1);
        let answer = &answers[0];
        assert_eq!(answer.id, id);
        if ticks_left == 1 {
            assert_eq!(answer.status, wire::GRANTED);
            assert_eq!(answer.extra[0], 1);
            assert_eq!(answer.extra[1..], until.to_le_bytes());
        } else {
            assert_eq!(answer.status, wire::LOCKED);
            assert!(answer.extra.is_empty());
        }
        assert_eq!(computer.confirm(&key.extra).status, wire::LOCKED);
        assert_eq!(computer.world.borrow().writes, 0);
        assert!(computer.world.borrow().opened.is_empty());
    }
}

#[test]
fn a_recovery_key_never_reaches_the_screen_after_its_first_use_ended() {
    let mut computer = new(Model::default());
    computer.list().unwrap();
    {
        let mut world = computer.world.borrow_mut();
        world.screen_full = world.now + 50;
        world.send(wire::enrol(1, NAME, PASSWORD));
    }
    computer.turns(20);
    computer.world.borrow_mut().lock_asked = true;
    computer.turns(50);
    let answers = computer.answers();
    assert_eq!((answers.len(), answers[0].status), (1, wire::LOCKED));
    assert!(answers[0].extra.is_empty());

    let key = computer.enrol().extra;
    computer.world.borrow_mut().now += OFFER_SECS * HZ;
    assert_eq!(computer.confirm(&key).status, wire::LOCKED);
    assert!(!computer.is_whole());
}

#[test]
fn only_an_empty_disk_leads_to_first_use() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let good = computer.world.borrow().disk[0].clone();
    let (_, record) = good.clone().unwrap();
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut record = record.clone();
        change(&mut record);
        Some((1, record))
    };
    let unusable = [
        // A side of a newer and of an older release, a damaged header, no records, and
        // half a set.
        with(&|record| record[6] = 6),
        with(&|record| record[6] = 3),
        with(&|record| record[0] ^= 1),
        with(&|record| record.clear()),
        with(&|record| record.truncate(record.len() / 2)),
        // One byte of the state, and one of the recovery record.
        with(&|record| record[17] ^= 1),
        with(&|record| *record.last_mut().unwrap() ^= 1),
    ];
    let mut refused = |disk: Stored, damaged| {
        {
            let mut world = computer.world.borrow_mut();
            (world.disk, world.damaged) = (disk, damaged);
        }
        computer.restart();
        assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
        assert_eq!(computer.enrol().status, wire::UNAVAILABLE);
        assert_eq!(computer.world.borrow().writes, 1);
    };
    for record in unusable {
        refused([record.clone(), None], [false; 2]);
        refused([None, record], [false; 2]);
    }
    refused([good.clone(), None], [true, false]);
    refused([None, good.clone()], [false, true]);
    // The good side beside a damaged one still signs in.
    computer.world.borrow_mut().disk = [good.clone(), good.clone()];
    computer.world.borrow_mut().damaged = [false, true];
    computer.restart();
    computer.list().unwrap();
    computer.sign_in(account, Method::Password, PASSWORD);

    // A disk that does not answer yet, and one that fails: the next question reads again.
    let mut computer = new(Model::default());
    computer.world.borrow_mut().disk = [good, None];
    computer.world.borrow_mut().failing = true;
    assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
    computer.world.borrow_mut().failing = false;
    assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
    assert_eq!(computer.list().unwrap().len(), 1);
}

/// Nothing is damaged after the return to an older version, so nothing is offered either.
#[test]
fn records_of_a_newer_version_are_named_and_stay_as_they_are() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let good = computer.world.borrow().disk[0].clone();
    let (_, mut record) = good.clone().unwrap();
    record[6] += 1;
    let newer = Some((2, record.clone()));
    // Longer or shorter: another version has other lengths.
    record.truncate(40);
    let short = Some((2, record));
    let mut broken = good.clone();
    broken.as_mut().unwrap().1[0] ^= 1;
    let mut check = |disk: Stored, damaged, whole_disk, cause: Cause| {
        // The list was read before: the sign-in itself meets the records.
        {
            let mut world = computer.world.borrow_mut();
            (world.disk, world.damaged) = ([good.clone(), None], [false; 2]);
            world.newer = false;
        }
        computer.restart();
        computer.list().unwrap();
        {
            let mut world = computer.world.borrow_mut();
            (world.disk, world.damaged) = (disk.clone(), damaged);
            world.newer = whole_disk;
        }
        let answer = computer.verify(account, Method::Password, PASSWORD);
        assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
        assert_eq!(answer.extra, [cause as u8]);
        // And after a start with them there is no list and no first use.
        computer.restart();
        let answer = loop {
            let id = computer.next_id();
            let answer = computer.ask(wire::request(wire::LIST, id, &[0; 8]));
            if answer.status != wire::BUSY {
                break answer;
            }
        };
        assert_eq!(answer.status, wire::UNAVAILABLE);
        assert_eq!(answer.extra, [cause as u8]);
        assert_eq!(computer.enrol().status, wire::UNAVAILABLE);
        let world = computer.world.borrow();
        assert_eq!((world.writes, &world.disk), (1, &disk));
    };
    for side in [&newer, &short] {
        for other in [&None, &good, &broken] {
            check(
                [side.clone(), other.clone()],
                [false; 2],
                false,
                Cause::Newer,
            );
            check(
                [other.clone(), side.clone()],
                [false; 2],
                false,
                Cause::Newer,
            );
        }
        check(
            [good.clone(), side.clone()],
            [true, false],
            false,
            Cause::Newer,
        );
    }
    check([good.clone(), None], [false; 2], true, Cause::Newer);
    // Damage stays damage.
    check([broken.clone(), None], [false; 2], false, Cause::Records);
    check([good.clone(), None], [true, false], false, Cause::Records);
}

#[test]
fn an_account_exists_only_when_its_record_was_read_back() {
    for (write, stored) in [
        (Write::Refused, false),
        (Write::Lost(false), false),
        (Write::Lost(true), true),
        // Only reading tells what happened.
        (Write::Untrue, true),
    ] {
        let mut computer = new(Model::default());
        computer.list().unwrap();
        let key = computer.enrol().extra;
        computer.world.borrow_mut().write = write;
        let status = computer.confirm(&key).status;
        assert_eq!(status == wire::GRANTED, stored, "{write:?}");
        // Never a second write by itself.
        assert_eq!(computer.world.borrow().writes, usize::from(stored));
        computer.world.borrow_mut().write = Write::Normal;
        assert_eq!(computer.is_whole(), stored);
    }
    // No answer to the write, then none to the read: nobody can tell.
    let mut computer = new(Model::default());
    computer.list().unwrap();
    let key = computer.enrol().extra;
    computer.world.borrow_mut().write = Write::Silent;
    assert_eq!(computer.confirm(&key).status, wire::UNAVAILABLE);
    assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
    computer.world.borrow_mut().silent = false;
    while computer.list().is_err() {}
    assert!(computer.is_whole());
    assert_eq!(computer.world.borrow().writes, 1);
    // Other bytes than those of the account.
    let mut computer = new(Model::default());
    computer.list().unwrap();
    let key = computer.enrol().extra;
    computer.world.borrow_mut().write = Write::Altered;
    assert_eq!(computer.confirm(&key).status, wire::UNAVAILABLE);
    assert_eq!(computer.enrol().status, wire::UNAVAILABLE);
}

/// A second first use would replace the counter that the first record needs.
#[test]
fn a_save_without_an_answer_allows_no_second_first_use() {
    for lands in [true, false] {
        let mut computer = new(Model::default());
        computer.list().unwrap();
        let key = computer.enrol().extra;
        computer.world.borrow_mut().write = Write::Later;
        assert_eq!(computer.confirm(&key).status, wire::UNAVAILABLE);
        // However often the empty disk is read.
        for _ in 0..4 {
            assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
            assert_eq!(computer.enrol().status, wire::UNAVAILABLE);
        }
        {
            let mut world = computer.world.borrow_mut();
            world.write = Write::Normal;
            if lands {
                world.land();
            } else {
                world.answer = Some(Err(StoreError::Failed));
            }
        }
        while computer.list().is_err() {}
        assert_eq!(computer.is_whole(), lands);
    }
}

#[test]
fn a_lock_during_a_silent_disk_is_answered_at_once() {
    for event in [lock(), cancel()] {
        // During a check, and during first use.
        for first_use in [false, true] {
            let mut computer = new(Model::default());
            let id = computer.next_id();
            let message = if first_use {
                computer.list().unwrap();
                let key = computer.enrol().extra;
                wire::confirm(id, &key)
            } else {
                let (account, _) = computer.first_use();
                wire::verify(id, account, Method::Password, PASSWORD)
            };
            {
                let mut world = computer.world.borrow_mut();
                world.silent = true;
                world.send(message);
                world.send(event);
            }
            let before = computer.world.borrow().now;
            computer.turns(5);
            assert!(computer.world.borrow().now < before + 20, "it waited");
            let answers = computer.answers();
            assert_eq!((answers[0].id, answers[0].status), (LOCK_ID, wire::GRANTED));
            assert_eq!(answers.len(), 1);
            // Nothing was compared, so nothing counts as a wrong password.
            let status = computer.ask(wire::request(wire::STATUS, 9, &[]));
            assert_eq!(status.seen.failures, 0);
            computer.world.borrow_mut().silent = false;
            computer.world.borrow_mut().now += HZ;
            assert_eq!(computer.is_whole(), !first_use);
        }
    }
}

#[test]
fn a_full_init_queue_cannot_bind_at_the_activation_deadline() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
    {
        let mut world = computer.world.borrow_mut();
        // ACTIVATE arrives on the next turn. Init first has room exactly at expiry.
        world.init_full = world.now + 1 + WAIT;
    }
    assert_eq!(computer.activate(&ticket).status, wire::LOCKED);
    assert!(computer.world.borrow().opened.is_empty());
    assert_eq!(computer.world.borrow().epoch, 2);
    computer.sign_in(account, Method::Password, PASSWORD);
}

#[test]
fn only_a_session_that_init_bound_is_open() {
    for mood in [InitMood::Refuses, InitMood::OpensNothing] {
        let mut computer = new(Model::default());
        let (account, _) = computer.first_use();
        let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
        computer.world.borrow_mut().init = mood;
        // The attempt ends through a lock, because init can still bind it.
        assert_eq!(computer.activate(&ticket).status, wire::LOCKED, "{mood:?}");
        assert_eq!(computer.world.borrow().epoch, 2);
        computer.world.borrow_mut().init = InitMood::Normal;
        computer.sign_in(account, Method::Password, PASSWORD);
    }

    // Neither does an answer after 30 seconds open a session.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
    let id = computer.next_id();
    {
        let mut world = computer.world.borrow_mut();
        world.init = InitMood::OpensNothing;
        world.send(wire::request(wire::ACTIVATE, id, &ticket));
    }
    computer.turns(3);
    {
        let mut world = computer.world.borrow_mut();
        world.now += WAIT;
        world.bound = Some((world.epoch, true));
    }
    computer.turns(10);
    let answers = computer.answers();
    assert_eq!((answers[0].id, answers[0].status), (id, wire::LOCKED));

    // The answer to an earlier sign-in confirms nothing.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.sign_in(account, Method::Password, PASSWORD);
    computer.lock();
    let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
    let id = computer.next_id();
    {
        let mut world = computer.world.borrow_mut();
        world.init = InitMood::OpensNothing;
        world.send(wire::request(wire::ACTIVATE, id, &ticket));
    }
    computer.turns(3);
    computer.world.borrow_mut().bound = Some((1, true));
    computer.turns(10);
    assert!(computer.answers().is_empty());
}

#[test]
fn a_lock_that_init_loses_is_never_reported_as_done() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.sign_in(account, Method::Password, PASSWORD);
    computer.world.borrow_mut().init = InitMood::Deaf;
    let answer = computer.ask(lock());
    let unavailable = State::Unavailable as u8;
    assert_eq!(
        (answer.status, answer.seen.state),
        (wire::UNAVAILABLE, unavailable)
    );
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!(answer.status, wire::UNAVAILABLE);
    // The service still asks for it, so the session ends as soon as init works again.
    computer.world.borrow_mut().init = InitMood::Normal;
    computer.turns(2 * HZ);
    assert_eq!(computer.world.borrow().epoch, 2);
    computer.turns(10 * HZ);
    assert_eq!(computer.world.borrow().epoch, 2);

    // The same when the queue to init was full all the time.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.sign_in(account, Method::Password, PASSWORD);
    {
        let mut world = computer.world.borrow_mut();
        world.init_full = world.now + 2 * WAIT;
    }
    assert_eq!(computer.ask(lock()).status, wire::UNAVAILABLE);
    assert_eq!(computer.world.borrow().epoch, 1);
    computer.turns(2 * WAIT);
    assert_eq!(computer.world.borrow().epoch, 2);

    // The time that init has begins when it takes the request.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.sign_in(account, Method::Password, PASSWORD);
    {
        let mut world = computer.world.borrow_mut();
        world.init_full = world.now + 10;
        world.send(lock());
    }
    computer.turns(2);
    computer.world.borrow_mut().now += WAIT;
    computer.turns(5);
    assert_eq!(computer.answers()[0].status, wire::GRANTED);
}

#[test]
fn a_reply_that_waited_grants_only_what_still_holds() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
    let id = computer.next_id();
    {
        let mut world = computer.world.borrow_mut();
        world.screen_full = world.now + 100;
        world.send(wire::request(wire::ACTIVATE, id, &ticket));
    }
    computer.turns(20);
    computer.world.borrow_mut().lock_asked = true;
    computer.turns(100);
    let answers = computer.answers();
    assert_eq!((answers.len(), answers[0].status), (1, wire::LOCKED));

    // The state in it is that of the moment at which it leaves.
    computer.sign_in(account, Method::Password, PASSWORD);
    {
        let mut world = computer.world.borrow_mut();
        world.screen_full = world.now + 100;
        world.send(wire::request(wire::STATUS, id, &[]));
    }
    computer.turns(20);
    computer.world.borrow_mut().lock_asked = true;
    computer.turns(100);
    let answers = computer.answers();
    assert_eq!((answers.len(), answers[0].status), (1, wire::GRANTED));
    assert_eq!(answers[0].seen.state, State::Locked as u8);

    // A ticket that expired in the queue, without a message in the meantime.
    {
        let mut world = computer.world.borrow_mut();
        world.screen_full = world.now + 200 * HZ;
        world.send(wire::verify(id, account, Method::Password, PASSWORD));
    }
    computer.turns(20);
    computer.world.borrow_mut().now += 200 * HZ;
    computer.turns(2);
    let answers = computer.answers();
    assert_eq!((answers.len(), answers[0].status), (1, wire::LOCKED));
    assert!(answers[0].extra.is_empty());
}

#[test]
fn a_new_screen_never_takes_over_an_unlock() {
    // Init took the request, or not yet.
    for init_full in [0, 50] {
        let mut computer = new(Model::default());
        let (account, _) = computer.first_use();
        let ticket = computer.verify(account, Method::Password, PASSWORD).extra;
        let id = computer.next_id();
        {
            let mut world = computer.world.borrow_mut();
            world.init_full = world.now + init_full;
            world.send(wire::request(wire::ACTIVATE, id, &ticket));
        }
        computer.turns(1);
        assert!(computer.answers().is_empty());
        computer.world.borrow_mut().screen += 1;
        computer.turns(100);
        assert!(computer.answers().is_empty());
        // Whatever init bound, a lock ended it.
        assert_eq!(computer.world.borrow().epoch, 2);
        computer.sign_in(account, Method::Password, PASSWORD);
    }
}

#[test]
fn a_new_screen_after_an_open_session_signs_in_at_once() {
    // The new screen is there at once, or after a time without any.
    for gone in [0, 20] {
        let mut computer = new(Model::default());
        let (account, _) = computer.first_use();
        computer.sign_in(account, Method::Password, PASSWORD);
        let (old, epoch) = {
            let world = computer.world.borrow();
            (world.screen, world.epoch)
        };
        if gone != 0 {
            computer.world.borrow_mut().screen = 0;
            computer.turns(gone);
        }
        computer.world.borrow_mut().screen = old + 1;
        computer.turns(100);
        assert!(computer.answers().is_empty());
        // One lock, and the session is closed.
        assert_eq!(computer.world.borrow().epoch, epoch + 1);
        let answer = computer.verify(account, Method::Password, PASSWORD);
        assert_eq!((answer.status, answer.seen.failures), (wire::GRANTED, 0));
        assert_eq!(computer.activate(&answer.extra).status, wire::GRANTED);
    }
}

#[test]
fn a_waiting_reply_dies_with_its_screen() {
    let mut computer = new(Model::default());
    computer.first_use();
    let id = computer.next_id();
    {
        let mut world = computer.world.borrow_mut();
        world.screen_full = world.now + 50;
        world.send(wire::request(wire::LIST, id, &[0; 8]));
    }
    computer.turns(10);
    computer.world.borrow_mut().screen += 1;
    computer.turns(100);
    assert!(computer.answers().is_empty());
}

/// Whoever writes the disk can make a recovery record for a key and a `U` of their own.
#[test]
fn a_foreign_recovery_record_beside_the_password_opens_nothing() {
    use keyring_core::o2::{records, recovery, rk::RecoveryKey, side};
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let record = computer.world.borrow().disk[0].clone().unwrap().1;
    let mut slots = side::unpack(&record).unwrap();
    let mut drbg = keyring_core::Drbg::from_entropy(&[9; 32]);
    let key = RecoveryKey::from_bytes([1; 16]);
    let foreign = recovery::seal(account, 5, &key, &[0x55; 32], &mut drbg);
    let mut state = records::State::decode(slots[0].unwrap()).unwrap();
    state.set_digests = records::set_digests(slots[1].unwrap(), slots[2].unwrap(), &foreign);
    let mut bytes = [0; records::RECORD_MAX];
    let length = state.encode(&mut bytes);
    (slots[0], slots[3]) = (Some(&bytes[..length]), Some(&foreign[..]));
    let mut forged = [0; side::SIDE_MAX];
    let length = side::pack(&slots, &mut forged).unwrap();
    computer.world.borrow_mut().disk[0] = Some((1, forged[..length].to_vec()));
    computer.restart();
    assert_eq!(computer.list().unwrap().len(), 1);
    let mut text = key.encode().to_vec();
    text.retain(|symbol| *symbol != b'-');
    let answer = computer.verify(account, Method::Recovery, &text);
    assert_eq!(answer.status, wire::INVALID);
    computer.sign_in(account, Method::Password, PASSWORD);
}

#[test]
fn a_silent_disk_ends_a_check_and_its_late_answer_is_not_used() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let before = computer.world.borrow().operations;
    computer.world.borrow_mut().silent = true;
    let asked = computer.world.borrow().now;
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
    assert_eq!(answer.extra, [Cause::Disk as u8]);
    let waited = (computer.world.borrow().now - asked) * 1000 / HZ;
    assert!(
        waited < AUTH_TIMEOUT_MS,
        "the screen still waits for the reason"
    );
    assert_eq!(computer.world.borrow().operations, before);
    // The records are gone when the disk works again; its late answer still has them.
    {
        let mut world = computer.world.borrow_mut();
        (world.silent, world.disk) = (false, [None, None]);
        world.now += HZ;
    }
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
    assert_eq!(answer.extra, [Cause::Records as u8]);
    assert_eq!(computer.world.borrow().operations, before);
}

#[test]
fn a_disk_that_changes_between_two_readings_opens_and_replaces_nothing() {
    // Another account in the place of the listed one, also with its right password.
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.world.borrow_mut().disk = [None, None];
    computer.restart();
    let (other, _) = computer.first_use();
    {
        // The service still lists `other`, and the disk gets the records of a third one.
        let mut third = new(Model::default());
        third.world.borrow_mut().entropy = Some(1000);
        third.first_use();
        computer.world.borrow_mut().disk = third.world.borrow().disk.clone();
        computer.tpm = third.tpm;
    }
    assert_ne!(account, other);
    let answer = computer.verify(other, Method::Password, PASSWORD);
    assert_eq!(answer.status, wire::DENIED);

    // Records that appear while the recovery key is on the screen are not replaced.
    let mut computer = new(Model::default());
    computer.first_use();
    let disk = core::mem::take(&mut computer.world.borrow_mut().disk);
    computer.restart();
    computer.list().unwrap();
    let key = computer.enrol().extra;
    let before = computer.world.borrow().operations;
    computer.world.borrow_mut().disk = disk;
    assert_eq!(computer.confirm(&key).status, wire::UNAVAILABLE);
    assert_eq!(computer.world.borrow().operations, before);
    assert_eq!(computer.world.borrow().writes, 1);
    while computer.list().is_err() {}
    assert!(computer.is_whole());
}

#[test]
fn a_tpm_that_cannot_make_the_account_shows_no_recovery_key() {
    let mut computer = new(Model::default());
    computer.list().unwrap();
    for (fault, cause) in [
        (Fault::Refused(0x922), Cause::TpmSilent),
        (Fault::Unavailable, Cause::TpmSilent),
        (Fault::Absent, Cause::NoTpm),
        (Fault::SignedIn, Cause::SignedIn),
    ] {
        computer.tpm.unread = Some(fault);
        let answer = computer.enrol();
        let refused = (wire::UNAVAILABLE, vec![cause as u8]);
        assert_eq!((answer.status, answer.extra), refused);
    }
    computer.tpm.unread = None;
    computer.first_use();
}

#[test]
fn a_lock_during_the_read_before_the_key_shows_no_recovery_key() {
    for event in [
        Event::Lock,
        Event::Cancel,
        Event::InitLocks,
        Event::NewScreen,
    ] {
        let mut computer = new(Model::default());
        computer.list().unwrap();
        computer.world.borrow_mut().event = Some((1, event));
        let id = computer.next_id();
        let world = computer.world.clone();
        world.borrow_mut().send(wire::enrol(id, NAME, PASSWORD));
        computer.turns(100);
        assert!(world.borrow().event.is_none());
        let answers: Vec<_> = computer
            .answers()
            .into_iter()
            .map(|a| (a.id, a.status, a.extra))
            .collect();
        let expected = match event {
            Event::Lock | Event::Cancel => vec![(LOCK_ID, wire::GRANTED, vec![])],
            Event::InitLocks => vec![(id, wire::LOCKED, vec![])],
            Event::NewScreen => vec![],
        };
        assert_eq!(answers, expected, "{event:?}");
        computer.first_use();
    }
}

#[test]
fn no_random_device_or_no_known_boot_makes_no_account() {
    let mut computer = new(Model::default());
    computer.list().unwrap();
    computer.world.borrow_mut().entropy = None;
    let answer = computer.enrol();
    let no_random = vec![Cause::NoRandom as u8];
    assert_eq!(
        (answer.status, &answer.extra),
        (wire::UNAVAILABLE, &no_random)
    );
    computer.world.borrow_mut().entropy = Some(9);
    computer.world.borrow_mut().branch = None;
    let answer = computer.enrol();
    let refused = (wire::UNAVAILABLE, vec![Cause::NotApproved as u8]);
    assert_eq!((answer.status, answer.extra), refused);
    computer.world.borrow_mut().branch = Some(Branch::Closed);
    let key = computer.enrol().extra;
    computer.world.borrow_mut().entropy = None;
    let answer = computer.confirm(&key);
    assert_eq!(
        (answer.status, &answer.extra),
        (wire::UNAVAILABLE, &no_random)
    );
    // The read before the key, of the first and the third.
    assert_eq!(computer.world.borrow().steps, 2);
    computer.world.borrow_mut().entropy = Some(20);
    let (account, _) = computer.first_use();

    // Without a random ticket no session opens either.
    computer.restart();
    computer.world.borrow_mut().entropy = None;
    computer.list().unwrap();
    let answer = computer.verify(account, Method::Password, PASSWORD);
    assert_eq!((answer.status, answer.seen.failures), (wire::LOCKED, 0));
    assert_eq!(answer.extra, no_random);
    computer.world.borrow_mut().entropy = Some(40);
    computer.world.borrow_mut().now += HZ;
    computer.sign_in(account, Method::Password, PASSWORD);
}

#[test]
fn another_process_gets_no_answer_and_changes_nothing() {
    let mut computer = new(Model::default());
    computer.list().unwrap();
    let key = computer.enrol().extra;
    {
        let mut world = computer.world.borrow_mut();
        for message in [
            lock(),
            wire::confirm(2, &key),
            wire::request(wire::LIST, 3, &[0; 8]),
        ] {
            world.to_service.push_back((SCREEN + 1, message.unwrap()));
        }
    }
    computer.turns(10);
    assert!(computer.answers().is_empty());
    assert_eq!(computer.confirm(&key).status, wire::GRANTED);
}

#[test]
fn guesses_run_out_and_then_only_a_restart_helps() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    let mut last = wire::DENIED;
    for _ in 0..auth_core::MAX_FAILURES + 1 {
        computer.world.borrow_mut().now += MAX_DELAY_SECS * HZ;
        last = computer.verify(account, Method::Password, b"wrong").status;
    }
    assert_eq!(last, wire::UNAVAILABLE);
    computer.restart();
    computer.list().unwrap();
    computer.sign_in(account, Method::Password, PASSWORD);
}

/// Any order of requests, locks, screens, full queues and time, also malformed ones.
#[test]
fn no_order_of_events_opens_without_the_right_secret_or_loses_the_account() {
    let mut accounts = 0;
    let mut sessions = 0;
    for seed in 1..=1000_u64 {
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut pick = |below: u64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random % below
        };
        let mut computer = new(Model::default());
        let (mut key, mut ticket, mut account) = (vec![b'0'; 39], [0; 32], 0);
        let (mut offers, mut right) = (Vec::new(), 0);
        for _ in 0..80 {
            let id = computer.next_id();
            let choice = pick(24);
            let mut world = computer.world.borrow_mut();
            // A wrong request costs a delay, which must be able to pass.
            world.now += pick(4 * HZ);
            match choice {
                0 | 1 => {
                    offers.push(id);
                    world.send(wire::enrol(id, NAME, PASSWORD));
                }
                2..=5 => world.send(wire::confirm(id, &key)),
                6..=9 => {
                    right += 1;
                    world.send(wire::verify(id, account, Method::Password, PASSWORD));
                }
                10 => world.send(wire::verify(id, account, Method::Recovery, &[b'0'; 32])),
                11..=16 => world.send(wire::request(wire::ACTIVATE, id, &ticket)),
                17 => world.send(if id % 2 == 0 { lock() } else { cancel() }),
                18 => world.lock_asked = true,
                19 => {
                    world.screen += 1;
                    world.to_service.clear();
                    world.to_screen.clear();
                }
                20 => world.screen_full = world.now + pick(60),
                21 => world.init_full = world.now + pick(60),
                22 => world.now += pick(40 * HZ),
                _ => {
                    let mut message = wire::request(wire::LIST, id, &[0; 8]).unwrap();
                    message[pick(SIZE as u64) as usize] ^= 1 << pick(8);
                    world.send(Some(message));
                }
            }
            if pick(12) == 0 {
                let operation = world.operations + 1 + pick(12) as usize;
                let events = [
                    Event::Lock,
                    Event::Cancel,
                    Event::InitLocks,
                    Event::NewScreen,
                ];
                world.event = Some((operation, events[pick(4) as usize]));
            }
            drop(world);
            computer.turns(pick(30));
            for answer in computer.answers() {
                match answer.extra.len() {
                    39 => {
                        assert!(offers.contains(&answer.id));
                        key = answer.extra;
                    }
                    32 => ticket.copy_from_slice(&answer.extra),
                    _ => {}
                }
            }
            let world = computer.world.borrow();
            assert!(world.writes <= 1 && world.opened.len() <= right);
            if world.writes == 1 && account == 0 {
                let record = &world.disk[0].as_ref().unwrap().1;
                // `O2SIDE`, then `O2STATE03` and the account number.
                account = u64::from_le_bytes(record[25..33].try_into().unwrap());
            }
            assert!(world.opened.iter().all(|(opened, _)| *opened == account));
        }
        sessions += computer.world.borrow().opened.len();
        {
            let mut world = computer.world.borrow_mut();
            (world.screen_full, world.init_full) = (0, 0);
        }
        computer.restart();
        let whole = computer.is_whole();
        assert_eq!(whole, account != 0, "{seed}");
        accounts += usize::from(whole);
    }
    // The walk reaches what it is about.
    assert!(accounts > 50 && sessions > 50);
}

#[test]
fn initial_pending_outlives_one_reply_budget_without_another_list() {
    for branch in [Branch::Closed, Branch::Open] {
        let mut computer = new(Model::default());
        let until = computer.world.borrow().now + 3 * nieuw_os_sdk_runtime::SYSTEM_REPLY_TICKS;
        {
            let mut world = computer.world.borrow_mut();
            world.pending_until = until;
            world.branch = Some(branch);
        }
        let id = computer.next_id();
        assert_eq!(
            computer.ask(wire::request(wire::LIST, id, &[0; 8])).status,
            wire::BUSY
        );
        let before = computer.world.borrow().now;
        computer.turns(until - before - HZ);
        assert_eq!(computer.enrol().status, wire::BUSY);
        assert_eq!(computer.world.borrow().writes, 0);
        computer.turns(2 * HZ);
        // No further LIST: normal readiness completed the original initial read.
        let answer = computer.enrol();
        if branch == Branch::Closed {
            assert_eq!(answer.status, wire::GRANTED);
        } else {
            assert_eq!(
                (answer.status, answer.extra),
                (wire::UNAVAILABLE, vec![wire::Cause::TrialStart as u8])
            );
        }
        assert_eq!(computer.world.borrow().writes, 0);
    }
}

#[test]
fn an_existing_account_wins_when_initial_publication_finishes() {
    let mut computer = new(Model::default());
    let (account, _) = computer.first_use();
    computer.restart();
    let until = computer.world.borrow().now + 5 * HZ;
    computer.world.borrow_mut().pending_until = until;
    let id = computer.next_id();
    assert_eq!(
        computer.ask(wire::request(wire::LIST, id, &[0; 8])).status,
        wire::BUSY
    );
    computer.turns(7 * HZ);
    // No LIST since publication: the existing account is already registered.
    assert_ne!(computer.enrol().status, wire::GRANTED);
    computer.sign_in(account, Method::Password, PASSWORD);
    assert_eq!(computer.world.borrow().writes, 1);
}

#[test]
fn an_initial_transport_timeout_is_retried_without_another_list() {
    let mut computer = new(Model::default());
    let before = computer.world.borrow().now;
    computer.world.borrow_mut().silent = true;
    let id = computer.next_id();
    assert_eq!(
        computer.ask(wire::request(wire::LIST, id, &[0; 8])).status,
        wire::BUSY
    );
    assert!(computer.world.borrow().now >= before + nieuw_os_sdk_runtime::SYSTEM_REPLY_TICKS);
    computer.world.borrow_mut().silent = false;
    computer.turns(2 * HZ);
    assert_eq!(computer.enrol().status, wire::GRANTED);
}

#[test]
fn definitive_initial_read_faults_are_not_automatically_reclassified_as_empty() {
    for fault in 0..3 {
        let mut computer = new(Model::default());
        {
            let mut world = computer.world.borrow_mut();
            world.failing = fault == 0;
            if fault != 0 {
                world.disk[0] = Some((1, vec![1, 2, 3]));
                world.damaged[0] = fault == 1;
            }
        }
        assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
        {
            let mut world = computer.world.borrow_mut();
            world.failing = false;
            world.damaged = [false; 2];
            world.disk = [None, None];
        }
        computer.turns(3 * HZ);
        assert_eq!(computer.enrol().status, wire::UNAVAILABLE);
        assert_eq!(computer.world.borrow().writes, 0);
    }
}

#[test]
fn lock_during_initial_pending_never_creates_or_opens_an_account() {
    let mut computer = new(Model::default());
    let until = computer.world.borrow().now + 5 * HZ;
    computer.world.borrow_mut().pending_until = until;
    let id = computer.next_id();
    assert_eq!(
        computer.ask(wire::request(wire::LIST, id, &[0; 8])).status,
        wire::BUSY
    );
    assert_eq!(computer.ask(lock()).status, wire::GRANTED);
    assert_eq!(computer.enrol().status, wire::BUSY);
    computer.turns(7 * HZ);
    let world = computer.world.borrow();
    assert!(world.opened.is_empty());
    assert_eq!(world.writes, 0);
    assert!(world.disk.iter().all(Option::is_none));
}

/// Also when nobody signed in with the last password yet: then the older side goes on.
#[test]
fn an_older_side_with_another_recovery_record_is_not_renewed() {
    let mut other = new(Model::default());
    other.world.borrow_mut().entropy = Some(77);
    other.first_use();
    let theirs = other.world.borrow().disk[0].clone().unwrap().1;
    let (mut computer, account, key, _) = renewal(|_| ());
    computer.start_as(true);
    {
        let mut world = computer.world.borrow_mut();
        let side = &mut world.disk[0].as_mut().unwrap().1;
        *side = with_recovery_of(side, &theirs);
    }
    let before = computer.world.borrow().disk.clone();
    let answer = computer.renew(account, &key, b"the third passphrase");
    let told = (answer.status, &answer.extra[..]);
    assert_eq!(told, (wire::UNAVAILABLE, &[Cause::Records as u8][..]));
    assert_eq!(computer.world.borrow().disk, before);
}

#[test]
fn a_disk_with_malformed_sides_is_never_offered_for_a_first_use() {
    for disk in [[true, false], [false, true], [true, true]] {
        let mut computer = new(Model::default());
        let sides = disk.map(|on| on.then(|| (1, vec![0; 300])));
        computer.world.borrow_mut().disk = sides;
        assert_eq!(computer.list(), Err(wire::UNAVAILABLE));
        assert_eq!(computer.enrol().status, wire::UNAVAILABLE);
    }
}

#[test]
fn a_newer_side_beside_a_good_one_stops_a_recovery_key() {
    let mut computer = new(Model::default());
    let (account, key) = computer.first_use();
    let mut newer = computer.world.borrow().disk[0].clone().unwrap().1;
    newer[6] = 6;
    computer.start_as(true);
    computer.world.borrow_mut().disk[1] = Some((1, newer));
    let answer = computer.verify(account, Method::Recovery, &key);
    let told = (answer.status, &answer.extra[..]);
    assert_eq!(told, (wire::LOCKED, &[Cause::Newer as u8][..]));
}

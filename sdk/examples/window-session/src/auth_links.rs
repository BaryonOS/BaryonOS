//! The authentication service in its process: its links with the screen, init and the
//! settings service, the clock, the random device and the TPM.
//!
//! The startup words are those of `kernel/src/m2/m3/window_sign_in.rs`.
use crate::auth_tpm::{self, Entropy, Line};
use crate::support;
use auth_core::keyed::Keyed;
use auth_core::protector::{self, Derive, Fault, Op, Secret, Tpm};
use auth_core::wire::{self, Cause};
use keyring_core::o2::records::Branch;
use keyring_core::{Drbg, Status, SECOND_ENTROPY};
use nieuw_os_sdk_runtime::{native, EntropySource, Error, Handle, Outgoing, ReceiveEndpoint};
use nieuw_os_sdk_runtime::{peer::Peer, SendEndpoint};
use nieuw_os_settings_volume_example::records;
use nieuw_os_window_session::{
    auth_service::{AuthService, Machine, Screen, Session, Turn},
    auth_store::{Queue, Store},
    sign_in::{self, AUTH_TAG},
};

/// How many times something happened, and in the word after it the status of the last time.
#[derive(Clone, Copy)]
struct Count(u64);

/// Every word of this process is in this one list, so that no two uses can share a word:
/// that does not compile.
macro_rules! words {
    ($($(#[$text:meta])* $name:ident: $size:tt = $at:literal;)*) => {
        $($(#[$text])* const $name: words!(@type $size) = words!(@value $size $at);)*
        const _: () = assert!(apart(&[$(($at, $size)),*]), "two uses of one word");
    };
    (@type 2) => { Count };
    (@type $size:tt) => { u64 };
    (@value 2 $at:literal) => { Count($at) };
    (@value $size:tt $at:literal) => { $at };
}
/// Whether each of these uses, a place and a number of words, has its words for itself.
const fn apart(uses: &[(u64, u64)]) -> bool {
    let mut i = 0;
    while i < uses.len() {
        let mut j = 0;
        while j < i {
            if uses[i].0 < uses[j].0 + 8 * uses[j].1 && uses[j].0 < uses[i].0 + 8 * uses[i].1 {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}
words! {
    /// 1 when the service runs.
    RUNS: 1 = 40;
    ENTROPY: 1 = 48;
    BRANCH: 1 = 56;
    FROM_SCREEN: 1 = 64;
    /// The place of the screen: change number, process and send handle.
    SCREEN: 3 = 72;
    FROM_INIT: 1 = 96;
    TO_INIT: 1 = 104;
    INIT_PID: 1 = 112;
    FROM_STORE: 1 = 120;
    TO_STORE: 1 = 128;
    STORE_PID: 1 = 136;
    /// The number of this link to the settings service.
    STORE_LINK: 1 = 144;
    /// 1 when the TPM is one without P-384.
    OLDER_CHIP: 1 = 152;
    /// `auth_tpm::BLOCK`.
    #[allow(dead_code)]
    MEMORY: 1 = 160;
    REPLIES: 2 = 480;
    STORE_ANSWERS: 2 = 496;
    REQUESTS: 2 = 512;
    STORE_REQUESTS: 2 = 528;
    TPM_ANSWERS: 2 = 544;
    /// The kernel of a TEST image reads it as the answers to the one above, and expects 0.
    #[allow(dead_code)]
    NEVER: 1 = 560;
    /// 1 while the service waits between two turns, not in the middle of one. The kernel of a
    /// TEST image then looks at the stack (`window_erased_stacks.rs`).
    BETWEEN: 1 = 976;
    /// Not 0 while an update on trial can sign people in: 1 with an account, 2 without one.
    WORKS: 1 = 984;
}
/// Ticks of the kernel's clock in a second.
const HZ: u64 = 100;
/// How long another program may keep the source of random bytes busy, in ticks: two
/// requests of the longest kind. The kernel bounds the request itself.
const ENTROPY_BUSY: u64 = 1_024;

fn handle(at: u64) -> Option<Handle> {
    Handle::from_raw(support::word(at)).ok()
}

/// A message with exactly `SIZE` bytes and no handles from `peer` on the endpoint at `from`.
fn take<const SIZE: usize>(from: u64, tag: u64, peer: u64) -> Option<[u8; SIZE]> {
    let endpoint = ReceiveEndpoint::from_handle(handle(from)?);
    // Bounded: a sender that nobody asked for anything cannot hold the turn.
    for _ in 0..16 {
        let message = native::receive(endpoint).ok()?;
        if message.cap_count() != 0 {
            let _ = native::close_received_caps(&message);
            continue;
        }
        if peer != 0 && message.sender() == peer && message.tag() == tag {
            if let Ok(bytes) = message.payload().try_into() {
                return Some(bytes);
            }
        }
    }
    None
}

/// `Ok(false)`: the queue is full.
fn give(to: SendEndpoint, tag: u64, bytes: &[u8]) -> Result<bool, Error> {
    match native::send(to, &Outgoing::new(tag, bytes)?) {
        Ok(()) => Ok(true),
        Err(error) if error.is_again() => Ok(false),
        Err(error) => Err(error),
    }
}

/// For the kernel's report.
fn count(Count(at): Count, status: u64) {
    support::put(at, support::word(at) + 1);
    support::put(at + 8, status);
}

/// The screen that the kernel names now.
fn screen() -> Peer {
    Peer::read(|word| support::word(SCREEN + word - 1000))
}

pub struct ScreenLink;
impl Screen for ScreenLink {
    fn receive(&mut self) -> Option<(u32, [u8; auth_core::wire::SIZE])> {
        let pid = screen().pid();
        let message: [u8; auth_core::wire::SIZE] = take(FROM_SCREEN, AUTH_TAG, pid)?;
        count(REQUESTS, u64::from(message[0]));
        Some((u32::try_from(pid).ok()?, message))
    }
    fn reply(&mut self, to: u32, message: &[u8; auth_core::wire::SIZE]) -> bool {
        let peer = screen();
        let (status, cause) = auth_core::wire::decode_reply(message)
            .map_or((0, None), |(_, _, status, _, extra)| {
                (status, Cause::read(extra))
            });
        // Only these have a cause; the extra bytes of other replies are not for a report.
        let cause = cause.filter(|_| matches!(status, wire::LOCKED | wire::UNAVAILABLE));
        let cause = cause.map_or(0, |cause| cause as u64);
        // 256 * the operation that it answers added, and 65536 * the cause.
        let op = u64::from(message[0] & !wire::REPLY);
        count(
            REPLIES,
            u64::from(status.unsigned_abs()) + 256 * op + 65536 * cause,
        );
        // Each screen has its own endpoint, so no later one can read what is sent here.
        match peer.send() {
            Some(send) if peer.pid() == u64::from(to) => {
                !matches!(give(send, AUTH_TAG, message), Ok(false))
            }
            _ => true,
        }
    }
}

pub struct InitLink;
impl InitLink {
    fn send(message: sign_in::Message) -> bool {
        handle(TO_INIT).is_some_and(|to| {
            give(
                SendEndpoint::from_handle(to),
                sign_in::TAG,
                &message.encode(),
            ) == Ok(true)
        })
    }
}
impl Session for InitLink {
    fn open(&mut self, account: u64, epoch: u64) -> bool {
        Self::send(sign_in::Message::Open { account, epoch })
    }
    fn opened(&mut self) -> Option<(u64, bool)> {
        let bytes: [u8; sign_in::SIZE] = take(FROM_INIT, sign_in::TAG, support::word(INIT_PID))?;
        match sign_in::Message::decode(&bytes)? {
            sign_in::Message::Opened { epoch, bound } => Some((epoch, bound)),
            _ => None,
        }
    }
    fn lock(&mut self, epoch: u64) -> bool {
        Self::send(sign_in::Message::Lock { epoch })
    }
}

pub struct StoreLink;
impl Queue for StoreLink {
    fn send(&mut self, message: &[u8; records::SIZE]) -> Result<bool, ()> {
        let to = handle(TO_STORE).ok_or(())?;
        let sent = give(SendEndpoint::from_handle(to), records::TAG, message).map_err(|_| ())?;
        if sent {
            // 256 more: a write that has everything with this part.
            let whole = records::parse_request(message).is_some_and(|part| {
                part.op == records::OP_WRITE && part.offset + part.data.len() == part.total
            });
            count(
                STORE_REQUESTS,
                u64::from(message[6]) + 256 * u64::from(whole),
            );
        }
        Ok(sent)
    }
    fn receive(&mut self) -> Option<[u8; records::SIZE]> {
        let answer: [u8; records::SIZE] = take(FROM_STORE, records::TAG, support::word(STORE_PID))?;
        count(STORE_ANSWERS, u64::from(answer[24]));
        Some(answer)
    }
}

#[derive(Default)]
pub struct Kernel {
    /// The TPM gave the kernel the kind of this start.
    start_read: bool,
}
impl Kernel {
    fn source() -> Result<EntropySource, Status> {
        let source = handle(ENTROPY).map(EntropySource::from_handle);
        source.ok_or(Status::Entropy)
    }
}
impl keyring_core::EntropySource for Kernel {
    fn read(&mut self, out: &mut [u8]) -> Result<(), Status> {
        native::seed_first(Self::source()?, out, ENTROPY_BUSY).map_err(|_| Status::Entropy)
    }
    fn second(&mut self, out: &mut [u8; SECOND_ENTROPY]) -> Result<bool, Status> {
        native::seed_second(Self::source()?, out, ENTROPY_BUSY).map_err(|_| Status::Entropy)
    }
}
impl Machine for Kernel {
    fn wait(&mut self) -> Turn {
        let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
        let _ = native::ipc_wait(&[], now.saturating_add(1));
        support::put(BETWEEN, 0);
        loop {
            // The reading is of one moment: a lock or another screen in between repeats it.
            let epoch = native::auth_lock_epoch().unwrap_or_else(|_| native::exit(3));
            let peer = screen();
            let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
            if native::auth_lock_epoch() == Ok(epoch) && screen() == peer {
                return Turn {
                    now,
                    epoch,
                    screen: u32::try_from(peer.pid()).unwrap_or(0),
                };
            }
        }
    }
    /// Without a default: a value that this service does not know opens nothing.
    fn branch(&mut self) -> Option<Branch> {
        match support::word(BRANCH) {
            1 => Some(Branch::Closed),
            2 => Some(Branch::Open),
            _ => None,
        }
    }
    /// Such a start has no branch of the kernel, so it makes no account either.
    fn recovery_copy(&mut self) -> bool {
        support::word(BRANCH) == 3
    }
    fn roomy(&mut self) -> bool {
        auth_tpm::roomy()
    }
    fn older_chip(&mut self) -> bool {
        support::word(OLDER_CHIP) == 1
    }
    fn recovery(&mut self) -> bool {
        support::word(BRANCH) == 4
    }
    fn ask_recovery(&mut self) -> Option<bool> {
        // Before a first password nothing else asks the TPM, and the kernel refuses while it
        // does not know from the TPM that this start is an ordinary one.
        self.start_read = self.start_read || protector::answers(&mut O2);
        match native::ask_recovery() {
            Ok(()) => Some(true),
            Err(error) if error.is_again() => None,
            Err(_) => Some(false),
        }
    }
}

pub struct O2;
impl Derive for O2 {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        auth_tpm::derive(secret, salt)
    }
}
impl Tpm for O2 {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        let result = Keyed(Line::new(entropy)).run(op, request, reply);
        if matches!(result, Ok(()) | Err(Fault::Refused(_))) {
            count(TPM_ANSWERS, op as u64);
        }
        result
    }
}

/// The generator for the sessions with the TPM.
struct Sessions {
    drbg: Option<Drbg>,
    /// The source failed its test, so nothing more of it is used until the next start.
    stuck: bool,
}
static mut SESSIONS: Sessions = Sessions {
    drbg: None,
    stuck: false,
};

/// One seed is enough: every draw replaces the state of the generator.
fn entropy() -> Result<Entropy, Fault> {
    use keyring_core::HealthFailure::{Proportion, Repetition, SecondRepetition};
    // SAFETY: the only access, in a process with one thread, and it ends with this call.
    let sessions = unsafe { &mut *core::ptr::addr_of_mut!(SESSIONS) };
    if sessions.drbg.is_none() && !sessions.stuck {
        let seeded = keyring_core::seed(&mut Kernel::default(), &mut sessions.drbg);
        sessions.stuck = matches!(seeded, Err(Repetition | Proportion | SecondRepetition));
    }
    let drbg = sessions.drbg.as_mut().ok_or(Fault::NoRandom)?;
    let mut out = Entropy::new([0; auth_core::keyed::ENTROPY]);
    drbg.fill(&mut out[..]);
    Ok(out)
}

type Service = AuthService<Store<StoreLink>, ScreenLink, InitLink, Kernel>;
/// Two places of 4 KiB and the copy of a save do not fit on the stack.
static mut SERVICE: core::mem::MaybeUninit<Service> = core::mem::MaybeUninit::uninit();

/// Not in the frame of `run`, which `native::erase_stack` leaves alone.
#[inline(never)]
fn turn(service: &mut Service) {
    service.turn(&mut O2);
}

/// Not in the frame of `run` either, which stays below that of every turn.
#[inline(never)]
fn service() -> &'static mut Service {
    // SAFETY: the only access, once, in a process with one thread.
    unsafe { &mut *core::ptr::addr_of_mut!(SERVICE) }.write(AuthService::new(
        HZ,
        Store::new(StoreLink, support::word(STORE_LINK)),
        ScreenLink,
        InitLink,
        Kernel::default(),
    ))
}

pub fn run() -> ! {
    let service = service();
    // For the kernel's report: the service runs.
    support::put(RUNS, 1);
    loop {
        turn(service);
        support::put(WORKS, service.works());
        native::erase_stack();
        support::put(BETWEEN, 1);
    }
}

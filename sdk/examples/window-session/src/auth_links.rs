//! The authentication service in its process: its links with the screen, init and the
//! settings service, the clock, the random device and the TPM.
//!
//! The startup words are those of `kernel/src/m2/m3/window_sign_in.rs`.
use crate::support;
use auth_core::protector::{Fault, Op, Tpm};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use keyring_core::o2::records::Branch;
use nieuw_os_sdk_runtime::{native, EntropySource, Error, Handle, Outgoing, ReceiveEndpoint};
use nieuw_os_sdk_runtime::{peer::Peer, SendEndpoint};
use nieuw_os_settings_volume_example::records;
use nieuw_os_window_session::{
    auth_service::{AuthService, Machine, Screen, Session, Turn},
    auth_store::{Queue, Store},
    sign_in::{self, AUTH_TAG},
};

const ENTROPY: u64 = 48;
const BRANCH: u64 = 56;
const FROM_SCREEN: u64 = 64;
/// The place of the screen: change number, process and send handle.
const SCREEN: u64 = 72;
const FROM_INIT: u64 = 96;
const TO_INIT: u64 = 104;
const INIT_PID: u64 = 112;
const FROM_STORE: u64 = 120;
const TO_STORE: u64 = 128;
const STORE_PID: u64 = 136;
/// The number of this link to the settings service.
const STORE_LINK: u64 = 144;
/// The lowest address of the stack (`STACK` in `kernel/src/m2/m3.rs`).
const STACK: u64 = 0x7ffef << 12;
/// Ticks of the kernel's clock in a second.
const HZ: u64 = 100;
/// Polls of the random device before it counts as absent.
const ENTROPY_POLLS: usize = 100_000;

/// A message came or went since the stack was erased, also one that nobody took.
static MESSAGE: AtomicBool = AtomicBool::new(false);

fn handle(at: u64) -> Option<Handle> {
    Handle::from_raw(support::word(at)).ok()
}

/// A message with exactly `SIZE` bytes and no handles from `peer` on the endpoint at `from`.
fn take<const SIZE: usize>(from: u64, tag: u64, peer: u64) -> Option<[u8; SIZE]> {
    let endpoint = ReceiveEndpoint::from_handle(handle(from)?);
    // Bounded: a sender that nobody asked for anything cannot hold the turn.
    for _ in 0..16 {
        let message = native::receive(endpoint).ok()?;
        MESSAGE.store(true, Relaxed);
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
    MESSAGE.store(true, Relaxed);
    match native::send(to, &Outgoing::new(tag, bytes)?) {
        Ok(()) => Ok(true),
        Err(error) if error.is_again() => Ok(false),
        Err(error) => Err(error),
    }
}

/// For the kernel's report: how many messages passed, and the status of the last one.
fn count(at: u64, status: u64) {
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
        count(512, u64::from(message[0]));
        Some((u32::try_from(pid).ok()?, message))
    }
    fn reply(&mut self, to: u32, message: &[u8; auth_core::wire::SIZE]) -> bool {
        let peer = screen();
        let status = i32::from_le_bytes([message[12], message[13], message[14], message[15]]);
        // 256 * the operation that it answers added.
        let op = u64::from(message[0] & !auth_core::wire::REPLY);
        count(480, u64::from(status.unsigned_abs()) + 256 * op);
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
            count(528, u64::from(message[6]) + 256 * u64::from(whole));
        }
        Ok(sent)
    }
    fn receive(&mut self) -> Option<[u8; records::SIZE]> {
        let answer: [u8; records::SIZE] = take(FROM_STORE, records::TAG, support::word(STORE_PID))?;
        count(496, u64::from(answer[24]));
        Some(answer)
    }
}

pub struct Kernel;
impl Machine for Kernel {
    fn wait(&mut self) -> Turn {
        let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
        let _ = native::ipc_wait(&[], now.saturating_add(1));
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
    fn entropy(&mut self, out: &mut [u8; 32]) -> bool {
        let Some(source) = handle(ENTROPY).map(EntropySource::from_handle) else {
            return false;
        };
        native::entropy_request(source, out.len())
            .and_then(|ticket| native::entropy_wait(source, ticket, out, ENTROPY_POLLS))
            .is_ok()
    }
    /// Without a default: a value that this service does not know opens nothing.
    fn branch(&mut self) -> Option<Branch> {
        match support::word(BRANCH) {
            1 => Some(Branch::Closed),
            2 => Some(Branch::Open),
            _ => None,
        }
    }
}

pub struct O2;
impl Tpm for O2 {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        // After a lock the keys of the lost operation are still being flushed.
        while native::auth_tpm_submit(op as u64, request) == Err(Error::Kernel(-7)) {
            native::yield_now().map_err(|_| Fault::Unavailable)?;
        }
        loop {
            match native::auth_tpm_collect(op as u64, reply) {
                Ok(result) => {
                    count(544, op as u64);
                    return result.map_err(Fault::Refused);
                }
                Err(error) if error.is_again() => {
                    let now = native::monotonic_ticks().map_err(|_| Fault::Unavailable)?;
                    let _ = native::ipc_wait(&[], now + 1);
                }
                Err(_) => return Err(Fault::Unavailable),
            }
        }
    }
}

/// Overwrites what the calls before it left on the stack, which can be a password: a value
/// that moves leaves its bytes behind, and what is dropped afterwards is only the new copy.
#[inline(always)]
fn erase_stack() {
    // SAFETY: from the lowest address of this process's only stack to the stack pointer, where
    // nothing is in use: the code has no red zone, and the kernel saves no context there. The
    // instructions themselves use registers only.
    unsafe {
        core::arch::asm!(
            // Words that are still zero were never used. They stay, for the kernel's report of
            // how deep the stack went; the others become ones.
            "mov rcx, rsp",
            "sub rcx, rdi",
            "shr rcx, 3",
            "xor eax, eax",
            "repe scasq",
            "sub rdi, 8",
            "mov rcx, rsp",
            "sub rcx, rdi",
            "shr rcx, 3",
            "dec rax",
            "rep stosq",
            inout("rdi") STACK => _,
            out("rax") _,
            out("rcx") _,
        );
    }
}

type Service = AuthService<Store<StoreLink>, ScreenLink, InitLink, Kernel>;
/// Two places of 4 KiB and the copy of a save do not fit on the stack.
static mut SERVICE: core::mem::MaybeUninit<Service> = core::mem::MaybeUninit::uninit();

/// Not in the frame of `run`, which `erase_stack` leaves alone.
#[inline(never)]
fn turn(service: &mut Service) {
    service.turn(&mut O2);
}

/// Not in the frame of `run`, which stays under every turn.
#[inline(never)]
fn start() -> &'static mut Service {
    // SAFETY: the only access, in a process with one thread; `run` calls this once.
    unsafe { &mut *core::ptr::addr_of_mut!(SERVICE) }.write(AuthService::new(
        HZ,
        Store::new(StoreLink, support::word(STORE_LINK)),
        ScreenLink,
        InitLink,
        Kernel,
    ))
}

pub fn run() -> ! {
    let service = start();
    // For the kernel's report: the service runs.
    support::put(40, 1);
    loop {
        turn(service);
        if MESSAGE.swap(false, Relaxed) {
            erase_stack();
        }
    }
}

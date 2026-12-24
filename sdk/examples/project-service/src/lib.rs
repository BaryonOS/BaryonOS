#![no_std]
#![forbid(unsafe_code)]
//! Startup words, init control and refusal of the native BYUF project service
//! process, and the script of its TEST client. The request handling itself is
//! `byuf-service`.
extern crate alloc;
pub mod probe;

use byuf_service::wire::{Header, Status, HEADER, TAG};
use nieuw_os_sdk_runtime::{Error, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint};

/// Tag of the one-byte messages between init and a service.
pub const CONTROL: u64 = 0x5359_5354_454d_0001;
/// Service to init: the three keys exist with indexes 0, 1 and 2.
pub const KEYS_READY: u8 = 1;

/// Startup words that the processes write.
pub mod report {
    pub const STATE: u64 = 40;
    pub const STEP: u64 = 240;
    pub const ANSWERED: u64 = 480;
    pub const DROPPED: u64 = 488;
    /// The number of the question that waits for the user, or 0.
    pub const ASKING: u64 = 496;
    /// The operation of the last request that was answered.
    pub const LAST: u64 = 504;
    /// Values of `STATE`.
    pub const SERVING: u64 = 1;
    pub const REFUSED: u64 = 2;
}

/// The peer has closed its endpoint, or has ended and the kernel revoked it.
pub fn peer_gone(error: Error) -> bool {
    matches!(error, Error::Kernel(-9 | -10))
}

#[derive(Clone, Copy, Debug)]
pub struct Channel {
    pub receive: ReceiveEndpoint,
    pub send: SendEndpoint,
    pub peer: u64,
}
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Key domain of this user's projects.
    pub key_domain: u8,
    pub volume_epoch: u64,
    pub epoch: u32,
    pub files: Channel,
    /// The trusted shell writes to the same endpoint as Files. Absent in a
    /// profile without one. Nobody can allow anything then.
    pub shell: Option<(SendEndpoint, u64)>,
    pub init: Channel,
    pub volume: Channel,
    pub keys: Channel,
    /// A separate endpoint pair of the key service.
    pub random: Channel,
}
/// The kernel replaces these words together with the shell, and changes word
/// `SHELL_LINK` after that.
pub fn shell(word: impl Fn(u64) -> u64) -> Option<(SendEndpoint, u64)> {
    let peer = word(160);
    let send = Handle::from_raw(word(80)).ok().filter(|_| peer != 0)?;
    Some((SendEndpoint::from_handle(send), peer))
}
pub const SHELL_LINK: u64 = 200;
impl Config {
    /// `None` for a missing, partial or contradictory set of startup words.
    pub fn read(word: impl Fn(u64) -> u64) -> Option<Self> {
        let channel = |receive, send, peer| {
            let (receive, send, peer) = (word(receive), word(send), word(peer));
            if peer == 0 {
                return None;
            }
            Some(Channel {
                receive: ReceiveEndpoint::from_handle(Handle::from_raw(receive).ok()?),
                send: SendEndpoint::from_handle(Handle::from_raw(send).ok()?),
                peer,
            })
        };
        let shell = match shell(&word) {
            None if (word(80), word(160)) != (0, 0) => return None,
            shell => shell,
        };
        let handles = [56, 64, 80, 88, 96, 104, 112, 120, 128, 136, 144].map(&word);
        let peers = [152, 160, 168, 176, 184].map(&word);
        let repeated =
            |all: &[u64]| (1..all.len()).any(|i| all[i] != 0 && all[..i].contains(&all[i]));
        if repeated(&handles) || repeated(&peers) {
            return None;
        }
        // Key domain 2 holds the projects of the first user. A second user
        // needs a volume domain of their own, which does not exist yet.
        let key_domain = u8::try_from(word(0)).ok().filter(|d| *d == 2)?;
        Some(Self {
            key_domain,
            volume_epoch: Some(word(32)).filter(|e| *e != 0)?,
            epoch: u32::try_from(word(192)).ok().filter(|e| *e != 0)?,
            files: channel(56, 64, 152)?,
            shell,
            init: channel(136, 144, 168)?,
            volume: channel(96, 88, 176)?,
            keys: channel(112, 104, 184)?,
            random: channel(128, 120, 184)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Generate,
    Serve,
    /// The key state is damaged, wrong or not stored.
    Refuse,
}
/// A valid command from init. Generating is possible once, before serving.
pub fn command(message: &Received, init: u64, generated: bool) -> Option<Command> {
    if message.sender() != init || message.tag() != CONTROL || message.cap_count() != 0 {
        return None;
    }
    match message.payload() {
        [1] if !generated => Some(Command::Generate),
        [2] => Some(Command::Serve),
        [3] => Some(Command::Refuse),
        _ => None,
    }
}

/// The answer when the service has no usable keys. `None` drops the message.
pub fn refuse(message: &Received, peer: u64) -> Option<Outgoing> {
    if message.sender() != peer || message.tag() != TAG || message.cap_count() != 0 {
        return None;
    }
    let (request, _) = Header::decode(message.payload())?;
    let reply: [u8; HEADER] = Header {
        op: request.op,
        request: request.request,
        status: Status::Unavailable as u8,
        ..Header::default()
    }
    .encode();
    Outgoing::new(TAG, &reply).ok()
}

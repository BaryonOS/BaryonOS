//! Init's link with the authentication service. The startup words are those of
//! `kernel/src/m2/m3/window_sign_in.rs`.
use super::{handle, support};
use nieuw_os_sdk_runtime::{
    native,
    peer::Peer,
    process::{ChildProcess, LaunchImage, ProcessStatus},
    Outgoing, ReceiveEndpoint,
};
use nieuw_os_window_session::{
    principal::native::Kernel,
    sign_in::{self, TAG},
};

const PROCESS: u64 = system_journal::ServiceIdentity::Authentication
    .init_process_word()
    .unwrap();
/// The place of the service: change number, process and send handle.
const SERVICE: u64 = 776;
const RECEIVE: u64 = 800;
const ISSUE: u64 = 808;
/// The lock epoch, which the kernel writes.
const EPOCH: u64 = 816;
const POWER: u64 = 160;

pub struct SignIn {
    core: sign_in::SignIn<Kernel>,
    process: Option<ChildProcess>,
    /// The service ended, and the lock that comes before a new one was asked for.
    ended: bool,
}
impl SignIn {
    pub fn start() -> Self {
        Self {
            core: sign_in::SignIn::new(Kernel {
                issue: support::word(ISSUE),
                epoch: 0,
            }),
            process: Some(ChildProcess::from_handle(handle(PROCESS))),
            ended: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.core.is_open()
    }

    pub fn account(&self) -> u64 {
        self.core.account()
    }

    /// A lock, an answer or a notice waits for its next try.
    pub fn is_busy(&self) -> bool {
        self.core.is_busy()
    }

    pub fn messages() -> ReceiveEndpoint {
        ReceiveEndpoint::from_handle(handle(RECEIVE))
    }

    pub fn screen_replaced(&mut self) {
        self.core.screen_replaced();
    }

    /// `restart`: whether init may replace a service that ended.
    pub fn turn(&mut self, launch: LaunchImage, restart: bool, screen: impl FnMut(&[u8]) -> bool) {
        let service = Peer::read(|word| support::word(SERVICE + word - 1000));
        self.core.service(service.pid());
        // Bounded: the service cannot hold init.
        for _ in 0..4 {
            let Ok(message) = native::receive(Self::messages()) else {
                break;
            };
            if message.cap_count() != 0 {
                let _ = native::close_received_caps(&message);
            } else if message.tag() == TAG {
                self.core
                    .message(message.sender(), message.payload(), support::word(EPOCH));
            }
        }
        let gone = |old: &ChildProcess| !matches!(native::status(*old), Ok(ProcessStatus::Running));
        let old = self.process.filter(gone);
        if old.is_some() && !self.ended {
            self.ended = true;
            self.core.ask_lock();
        }
        let locked = self
            .core
            .lock_turn(|| native::lock_keyring(handle(POWER)).is_ok());
        // A new service never finds the session or the epoch of the one before it.
        if let Some(old) = old.filter(|_| locked && restart) {
            match native::restart_service(launch, old) {
                Ok(process) => (self.process, self.ended) = (Some(process), false),
                Err(error) if error.is_again() => {}
                // Past the limit nobody signs in before the next start.
                Err(_) => self.process = None,
            }
        }
        self.core.send(
            |answer| {
                service.send().is_some_and(|to| {
                    Outgoing::new(TAG, answer).is_ok_and(|m| native::send(to, &m).is_ok())
                })
            },
            screen,
        );
    }
}

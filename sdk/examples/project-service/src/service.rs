#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! The confined BYUF project service. Init decides when the keys may be used;
//! requests are answered by `byuf_service::Service`.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("project-service is only for the Baryon OS x86_64-unknown-none target");

extern crate alloc;
#[path = "native.rs"]
mod process;

use alloc::vec;
use byuf_project::{fill, Broker};
use byuf_service::Service;
use nieuw_os_document_session::{
    volume::{Buffers, DocumentSession, VolumeSession},
    EditMode,
};
use nieuw_os_keyring_client::{HealthFailure, KeyIndex, Operation, Reply, Session, State};
use nieuw_os_keyring_random_client as random;
use nieuw_os_project_service::{
    command, peer_gone, refuse, report, shell, Command, Config, CONTROL, KEYS_READY, SHELL_LINK,
};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use nieuw_os_sdk_runtime::{
    native, Error, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint, Transport,
    WaitCondition, STORAGE_REPLY_TICKS,
};
use process::{fail, receive, send, support, wait};

/// Measured on the host for the largest project: 0.85 MiB, and 192 KiB for the
/// three volume buffers. The rest is room for fragmentation.
const ARENA_BYTES: usize = 3 << 19;
/// One turn of a wait for the volume, the keys or random data, in ticks.
const TURN: u64 = 10;
/// The sessions count their turns, so this is the time of one wait: 70 s, longer than the
/// two flushes of a save. It is shorter than `STORAGE_REPLY_TICKS`, so that Files still
/// hears why its request failed.
const TURNS: usize = ((STORAGE_REPLY_TICKS - 500) / TURN) as usize;
const KEYS: u16 = 3;
/// Between two looks at a Key Service whose source was late.
const LATE_TICKS: u64 = 200;
/// After this time the shell hears a question again. When it has not confirmed
/// the last message by then, the question ends and nothing is allowed.
const SHELL_SECONDS: u64 = 10;

/// A connection that sleeps between two looks for the answer, instead of looking
/// again at once. An answer ends a turn early.
struct Patient(ReceiveEndpoint);
impl Transport for Patient {
    fn send(&mut self, to: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
        native::send(to, message)
    }
    fn receive(&mut self, from: ReceiveEndpoint) -> Result<Received, Error> {
        native::receive(from)
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        let end = native::monotonic_ticks()?.saturating_add(TURN);
        native::ipc_wait(&[WaitCondition::receive(self.0)], end).map(drop)
    }
    fn close(&mut self, handle: Handle) -> Result<(), Error> {
        native::close(handle)
    }
}

fn count(word: u64) {
    support::put(word, support::word(word).wrapping_add(1));
}

/// `Some(true)`: a source of the keys was too slow so far, and the Key Service tries again.
/// `None`: it has no keys and gets none.
fn late(keys: &mut Session<Patient>) -> Option<bool> {
    match keys.exchange(Operation::Status) {
        Ok(Reply::Status(status)) if status.state == State::Ready => Some(false),
        Ok(Reply::Status(status)) if status.reason == HealthFailure::Late => Some(true),
        _ => None,
    }
}

/// Wait for init. `false` when the projects are unavailable.
fn unlock(config: &Config, keys: &mut Session<Patient>) -> bool {
    let mut generated = false;
    let Some(mut waits) = late(keys) else {
        return false;
    };
    // From a late start on, Files hears at once that there are no projects yet.
    let refusing = waits;
    let conditions = [config.init.receive, config.files.receive].map(WaitCondition::receive);
    loop {
        if waits {
            wait(&conditions[1..], LATE_TICKS);
        } else {
            wait(&conditions[..1 + usize::from(refusing)], 1000);
        }
        if refusing {
            while let Some(message) = receive(config.files.receive) {
                if refuse(&message, config.files.peer)
                    .is_some_and(|reply| send(config.files.send, &reply))
                {
                    count(report::ANSWERED);
                } else {
                    count(report::DROPPED);
                }
            }
        }
        // What init says stays in its queue until the keys can be made.
        if waits {
            match late(keys) {
                Some(true) => continue,
                Some(false) => waits = false,
                None => return false,
            }
        }
        while let Some(message) = receive(config.init.receive) {
            match command(&message, config.init.peer, generated) {
                Some(Command::Generate) => {
                    for expected in 0..KEYS as u8 {
                        match keys.exchange(Operation::Generate) {
                            Ok(Reply::Generated(key)) if Some(key) == index(expected) => {}
                            _ => return false,
                        }
                    }
                    generated = true;
                    let ready = Outgoing::new(CONTROL, &[KEYS_READY]).unwrap_or_else(|_| fail(17));
                    if !send(config.init.send, &ready) {
                        return false;
                    }
                }
                Some(Command::Refuse) => return false,
                Some(Command::Serve) => {
                    // Exactly the three keys of this library, no more and no fewer.
                    return matches!(
                        keys.exchange(Operation::Status),
                        Ok(Reply::Status(s))
                            if s.state == State::Ready
                                && s.keys_created[usize::from(config.key_domain)] == KEYS
                    );
                }
                None => count(report::DROPPED),
            }
        }
    }
}
fn index(i: u8) -> Option<KeyIndex> {
    KeyIndex::new(i).ok()
}

fn main() -> ! {
    // Before the words that it covers, so that a later change is always seen.
    let mut link = support::word(SHELL_LINK);
    let mut config = Config::read(support::word).unwrap_or_else(|| fail(10));
    let mut keys = Session::new(
        Patient(config.keys.receive),
        config.keys.peer,
        config.key_domain.into(),
        config.keys.send,
        config.keys.receive,
        TURNS,
    )
    .unwrap_or_else(|_| fail(11));
    let mut entropy = random::Session::new(
        Patient(config.random.receive),
        config.random.send,
        config.random.receive,
        config.random.peer,
        TURNS,
    )
    .unwrap_or_else(|_| fail(12))
    .in_epoch(config.epoch);
    let mut rng = |out: &mut [u8]| fill(&mut entropy, out);
    let [mut draft, mut original, mut staging] = [(); 3].map(|()| vec![0; volume_core::MAX_LENGTH]);

    let mut service = unlock(&config, &mut keys).then(|| {
        let volume = VolumeSession::new(
            Patient(config.volume.receive),
            config.volume_epoch,
            config.volume.peer,
            volume_core::PROJECT_DOMAIN,
            config.volume.send,
            config.volume.receive,
            TURNS,
        )
        .unwrap_or_else(|_| fail(13));
        let buffers = Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        };
        let doc =
            DocumentSession::new(volume, EditMode::ReadWrite, buffers).unwrap_or_else(|_| fail(14));
        let metadata = index(1).unwrap_or_else(|| fail(15));
        // `select` binds the object of every request before the keys are used.
        let broker = Broker::new(keys, config.key_domain, 0, metadata, index(0), index(2))
            .unwrap_or_else(|_| fail(16));
        // No process has PID 0, so nobody can answer without a shell.
        let shell = config.shell.map_or(0, |(_, peer)| peer);
        Service::new(config.files.peer, shell, config.epoch, true, broker, doc)
    });

    let conditions = [
        WaitCondition::receive(config.init.receive),
        WaitCondition::receive(config.files.receive),
    ];
    let (mut reminded, mut pending) = (0, false);
    loop {
        let serving = service.as_ref().is_some_and(|s| !s.is_spent());
        support::put(
            report::STATE,
            if serving {
                report::SERVING
            } else {
                report::REFUSED
            },
        );
        let asking = service.as_ref().map_or(0, |s| s.asking());
        support::put(report::ASKING, asking.into());
        wait(&conditions, if pending { 10 } else { 1000 });
        // After the wait, so that no message is taken under the old link.
        if support::word(SHELL_LINK) != link {
            link = support::word(SHELL_LINK);
            config.shell = shell(support::word);
            if let Some(service) = &mut service {
                service.replace_shell(config.shell.map_or(0, |(_, peer)| peer));
            }
        }
        // Init has nothing more to say in this version.
        while receive(config.init.receive).is_some() {
            count(report::DROPPED);
        }
        if let Some(message) = receive(config.files.receive) {
            let reply = match &mut service {
                Some(service) => service.handle(&message, &mut rng),
                None => refuse(&message, config.files.peer),
            };
            match reply {
                Some(reply) if send(config.files.send, &reply) => {
                    let operation = message.payload().first().copied();
                    support::put(report::LAST, operation.unwrap_or(0).into());
                    count(report::ANSWERED);
                }
                Some(_) => {
                    count(report::DROPPED);
                    if let Some(service) = &mut service {
                        service.undelivered(config.files.peer);
                    }
                }
                // An answer of the shell.
                None if config.shell.is_some_and(|(_, p)| p == message.sender()) => {}
                None => count(report::DROPPED),
            }
        }
        if let (Some(service), Some((to, peer))) = (&mut service, config.shell) {
            // Whatever Files sends in the meantime.
            let now = native::monotonic_ticks().unwrap_or_else(|_| fail(18));
            if now.saturating_sub(reminded) >= SHELL_SECONDS * MONOTONIC_HZ {
                reminded = now;
                service.remind();
            }
            // One attempt. The others are served while the shell is busy.
            let sent = service.question().map(|q| native::send(to, &q));
            pending = matches!(&sent, Some(Err(e)) if e.is_again());
            match sent {
                Some(Ok(())) => {
                    reminded = now;
                    service.told();
                }
                Some(Err(e)) if peer_gone(e) => {
                    count(report::DROPPED);
                    service.undelivered(peer);
                }
                // The kernel closed this handle after the check above.
                Some(Err(_)) if support::word(SHELL_LINK) != link => pending = true,
                Some(Err(e)) if !e.is_again() => fail(19),
                _ => {}
            }
        }
    }
}

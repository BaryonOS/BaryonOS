//! Init's link to another service (`src/init_link.rs`) over a stand-in kernel.
#[path = "../src/init_link.rs"]
mod link;

use link::{Link, Volume};
use nieuw_os_sdk_runtime::Handle;
use std::{cell::RefCell, collections::VecDeque};
use volume_core::{
    client::Client,
    wire::{self, Header},
    Status, PER_DOMAIN,
};

const SERVICE: u64 = 9;
const TICKS: u64 = 20;
/// First object of the domain of init.
const OWN: u64 = PER_DOMAIN as u64;

#[derive(Default)]
struct Kernel {
    now: u64,
    /// The service answers only while it is awake.
    awake: bool,
    waiting: VecDeque<Header>,
    answers: VecDeque<Header>,
}
thread_local!(static KERNEL: RefCell<Kernel> = RefCell::default());
fn kernel<T>(run: impl FnOnce(&mut Kernel) -> T) -> T {
    KERNEL.with_borrow_mut(run)
}

fn handle(at: u64) -> Handle {
    Handle::from_raw(1 << 32 | at).unwrap()
}
fn tick() -> u64 {
    kernel(|k| {
        k.now += 1;
        k.now
    })
}
mod support {
    pub fn word(_: u64) -> u64 {
        super::SERVICE
    }
}
mod native {
    use super::{kernel, wire, Status, SERVICE};
    use nieuw_os_sdk_runtime::{
        Error, Outgoing, ReceiveEndpoint, Received, SendEndpoint, MESSAGE_SIZE,
    };

    pub fn send(_: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
        let body = message.as_bytes()[64..64 + wire::SIZE].try_into().unwrap();
        kernel(|k| k.waiting.push_back(wire::header(&body)));
        Ok(())
    }
    pub fn receive(_: ReceiveEndpoint) -> Result<Received, Error> {
        let request = kernel(|k| k.answers.pop_front()).ok_or(Error::Kernel(-8))?;
        let mut bytes = [0; MESSAGE_SIZE];
        bytes[..8].copy_from_slice(&SERVICE.to_le_bytes());
        bytes[8..16].copy_from_slice(&wire::TAG.to_le_bytes());
        bytes[16..20].copy_from_slice(&(wire::SIZE as u32).to_le_bytes());
        bytes[64..64 + wire::SIZE].copy_from_slice(&wire::error_reply(&request, 1, Status::Ok, 0));
        Received::from_bytes(bytes, wire::SIZE as u64)
    }
    /// The other processes run: the service answers what waits, in order.
    pub fn yield_now() -> Result<(), Error> {
        kernel(|k| {
            if k.awake {
                k.answers.append(&mut k.waiting);
            }
        });
        Ok(())
    }
    pub fn close_received_caps(_: &Received) -> Result<(), Error> {
        Ok(())
    }
}

fn volume() -> Client<Volume> {
    Client::new(Volume(Link::read(8, wire::TAG, TICKS)), 1, 1)
}

#[test]
fn a_late_answer_does_not_spoil_the_next_exchange() {
    let mut volume = volume();
    assert_eq!(volume.end_grant(OWN, 0), Err(Status::Unknown));
    // The answer to it comes only after the next request was sent.
    kernel(|k| k.awake = true);
    assert_eq!(volume.shutdown(OWN), Ok(()));
}

#[test]
fn answers_to_other_requests_do_not_extend_the_wait() {
    let mut volume = volume();
    let other = Header::new(wire::SHUTDOWN, 99, 1, OWN);
    kernel(|k| k.waiting.extend([other; 1000]));
    kernel(|k| k.awake = true);
    // The one that counts stands behind all of them.
    assert_eq!(volume.shutdown(OWN), Err(Status::Unknown));
    assert!(kernel(|k| k.now) < 2 * TICKS);
}

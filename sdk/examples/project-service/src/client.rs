#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! TEST client of the project service, in place of Files. Never in a product.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("project-probe is only for the Baryon OS x86_64-unknown-none target");

extern crate alloc;
#[path = "native.rs"]
mod process;

use alloc::vec::Vec;
use byuf_service::wire::TAG;
use nieuw_os_project_service::probe::{run, Link};
use nieuw_os_sdk_runtime::{
    native, Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition,
};
use process::{fail, receive, send, support, wait};

const ARENA_BYTES: usize = 1 << 16;
const STATUS: u64 = 496;

struct Service {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    pid: u64,
}
impl Link for Service {
    fn call(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        if !send(self.send, &Outgoing::new(TAG, frame).ok()?) {
            return None;
        }
        // A reply after 60 seconds fails; the first one also waits for init and the keys. Without
        // any reply the gate stops the computer: an exit here would hide what failed before it.
        let mut waited = 0;
        while !wait(&[WaitCondition::receive(self.receive)], 1000) {
            waited += 1;
        }
        if waited >= 6 {
            return None;
        }
        let reply = receive(self.receive)?;
        let genuine = reply.sender() == self.pid && reply.tag() == TAG && reply.cap_count() == 0;
        genuine.then(|| reply.payload().to_vec())
    }
    fn report(&mut self, word: u64, value: u64) {
        support::put(word, value);
    }
}

fn main() -> ! {
    let handle = |at| Handle::from_raw(support::word(at)).unwrap_or_else(|_| fail(8));
    let mut service = Service {
        receive: ReceiveEndpoint::from_handle(handle(56)),
        send: SendEndpoint::from_handle(handle(1016)),
        pid: support::word(1008),
    };
    let status = run(&mut service).unwrap_or_else(|step| fail(step));
    support::put(STATUS, status);
    native::exit(0)
}

#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! The key service and its client, see README.md. Words of the startup page:
//! 32 role, 40 number of this service process, 48 `after`, 56 own endpoint, 64 endpoint of the
//! other side, 72 process number, 80 the client asks for the next key, 400 the failure,
//! 480 `after` for the next process, 488 answers of call 0x96 to the client, 496 number of
//! reports, 512 the last 32 reports.

mod support;

use core::arch::{asm, global_asm};
use ctap_core::message::PinProtocol;
use nieuw_os_sdk_runtime::{
    native, Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition,
};
use security_key_core::ask::{Ask, MAX};
use security_key_core::service::{Gone, Port, Service};
use security_key_core::wire::{self, Frame, State, View};
use support::{put, word};

global_asm!(
    r#"
.section .text.entry,"ax",@progbits
.global _start
_start:
    cld
    jmp key_probe_main
"#
);

const TAG: u64 = u32::from_be_bytes(*b"KEY1") as u64;
const PACKET: usize = 64;
const AGAIN: i64 = -8;

fn fail(code: u64) -> ! {
    put(400, code);
    native::exit(code)
}
fn must<T, E>(value: Result<T, E>, code: u64) -> T {
    value.unwrap_or_else(|_| fail(code))
}
fn now() -> u64 {
    must(native::monotonic_ticks(), 90)
}

/// Call 0x96. `packet` is read or written by the kernel.
fn call(op: u64, number: u64, packet: Option<&mut [u8; PACKET]>) -> Result<u64, i64> {
    let (pointer, length) = packet.map_or((0, 0), |packet| (packet.as_mut_ptr() as u64, 64));
    let mut status = 0x96u64;
    let mut value = pointer;
    // SAFETY: The int80 contract of the SDK; the kernel checks the range, which is one live
    // exclusive buffer of this process or nothing.
    unsafe {
        asm!("int 0x80", inout("rax") status, in("rdi") op, in("rsi") number,
            inout("rdx") value, in("r10") length, in("r8") 0u64, in("r9") 0u64,
            options(nostack));
    }
    match status as i64 {
        0 => Ok(value),
        error => Err(error),
    }
}

struct Usb;
impl Port for Usb {
    fn open(&mut self, after: u64) -> Option<u64> {
        match call(0, after, None) {
            Ok(key) => Some(key),
            Err(AGAIN) => None,
            Err(_) => fail(20),
        }
    }
    fn send(&mut self, key: u64, packet: &[u8; PACKET]) -> Result<bool, Gone> {
        match call(1, key, Some(&mut { *packet })) {
            Ok(_) => Ok(true),
            Err(AGAIN) => Ok(false),
            Err(-14) => Err(Gone),
            Err(_) => fail(21),
        }
    }
    fn receive(&mut self, key: u64) -> Result<Option<[u8; PACKET]>, Gone> {
        let mut packet = [0; PACKET];
        match call(2, key, Some(&mut packet)) {
            Ok(_) => Ok(Some(packet)),
            Err(AGAIN) => Ok(None),
            Err(-14) => Err(Gone),
            Err(_) => fail(22),
        }
    }
}

fn own() -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(must(Handle::from_raw(word(56)), 35))
}
fn peer() -> SendEndpoint {
    SendEndpoint::from_handle(must(Handle::from_raw(word(64)), 36))
}
/// Nothing when no message waits.
fn receive() -> Option<Frame> {
    match native::receive(own()) {
        Ok(message) => Some(must(message.payload().try_into(), 30)),
        Err(error) if error.is_again() => None,
        Err(_) => fail(31),
    }
}
/// A tick, or a message before it.
fn rest() {
    must(
        native::ipc_wait(&[WaitCondition::receive(own())], now() + 1),
        32,
    );
}

fn serve() -> ! {
    let to = peer();
    let mut service = Service::new(word(48));
    let mut last = 0;
    loop {
        while let Some(frame) = receive() {
            if let Some(reply) = service.handle(&frame, now()) {
                must(native::send(to, &must(Outgoing::new(TAG, &reply), 33)), 34);
            }
        }
        if now() != last {
            last = now();
            if let Err(end) = service.step(last, &mut Usb) {
                put(480, end.after);
                native::exit(0)
            }
        }
        rest();
    }
}

fn report(value: u64) {
    let count = word(496);
    put(512 + count % 32 * 8, value);
    put(496, count + 1);
}

struct Client {
    process: u64,
    request: u64,
}
impl Client {
    /// Nothing when the service ended.
    fn ask(&mut self, op: u8, parts: &[&[u8]]) -> Option<Frame> {
        self.request += 1;
        let frame = wire::write(op, self.request, 0, parts).unwrap_or_else(|| fail(40));
        let outgoing = must(Outgoing::new(TAG, &frame), 41);
        native::send(peer(), &outgoing).ok()?;
        while word(40) == self.process {
            if let Some(reply) = receive() {
                let message = wire::read(&reply).unwrap_or_else(|| fail(42));
                if (message.op, message.request) == (op | wire::REPLY, self.request) {
                    return Some(reply);
                }
            }
            rest();
        }
        None
    }
    fn view(&mut self) -> Option<View> {
        let reply = self.ask(wire::POLL, &[&[0; 2]])?;
        let body = wire::read(&reply)?.body;
        View::read(body.first_chunk()?)
    }
    fn put(&mut self, key: u64, ask: &Ask<'_>) -> Option<()> {
        let mut bytes = [0; MAX];
        let total = ask.write(&mut bytes).unwrap_or_else(|| fail(43));
        for (n, part) in bytes[..total].chunks(wire::PART).enumerate() {
            let offset = ((n * wire::PART) as u16).to_le_bytes();
            let total = (total as u16).to_le_bytes();
            let reply = self.ask(wire::PUT, &[&key.to_le_bytes(), &offset, &total, part])?;
            if wire::read(&reply)?.status != wire::OK {
                fail(44);
            }
        }
        Some(())
    }
}

fn client() -> ! {
    // Only the key service has the call, whatever the arguments are.
    let mut packet = [0; PACKET];
    let answers = [
        call(0, 0, None),
        call(1, 1, Some(&mut packet)),
        call(2, 1, Some(&mut packet)),
        call(3, 1, None),
    ];
    let denied = answers.iter().filter(|answer| **answer == Err(-5)).count();
    put(488, 1 + denied as u64);
    let mut client = Client {
        process: 0,
        request: 0,
    };
    let (mut last, mut key, mut step) = (0, 0, 0);
    loop {
        if client.process != word(40) {
            client.process = word(40);
            // TEST: this image has no random source. A number that differs is enough for it.
            let seed = now() << 32 | client.process;
            let _ = client.ask(wire::SEED, &[&seed.to_le_bytes()]);
        }
        rest();
        let Some(view) = client.view() else {
            // The endpoint of the ended service is of no use any more.
            while word(40) == client.process {
                rest();
            }
            continue;
        };
        let seen = view.key << 32 | (view.total as u64) << 16;
        let seen = seen | u64::from(view.code) << 8 | view.state as u64;
        if seen != last {
            last = seen;
            report(seen);
        }
        if view.key != key {
            (key, step) = (view.key, 0);
        }
        if word(80) != 0 && key != 0 && !matches!(view.state, State::Working) {
            put(80, 0);
            let _ = client.ask(wire::NEXT, &[&key.to_le_bytes()]);
            continue;
        }
        if !matches!(view.state, State::Ready | State::Done | State::Refused) {
            continue;
        }
        // One packet each way, an answer of two packets, and a question of several packets.
        let question = match step {
            0 => Ask::Retries,
            1 => Ask::Agree {
                protocol: PinProtocol::Two,
            },
            2 => Ask::Recognise {
                hash: &[7; 32],
                credential: &[9; 200],
            },
            _ => continue,
        };
        step += 1;
        let _ = client.put(key, &question);
    }
}

#[no_mangle]
extern "C" fn key_probe_main() -> ! {
    if word(32) == 0 {
        serve()
    } else {
        client()
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}

#![no_main]
//! Fuzz target: packets of a key, and everything that reads a complete message.

use ctap_core::{cbor, hid::*, message::*};
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

static NONCE: LazyLock<[u8; 8]> = LazyLock::new(|| RandomState::new().hash_one(0).to_be_bytes());

fn walk(mut reader: cbor::Reader<'_>) {
    // Checked bytes give an item each time, until they end.
    loop {
        match reader.item() {
            Ok(_) => {}
            Err(cbor::Error::Truncated) => break,
            Err(error) => panic!("checked bytes gave {error:?}"),
        }
    }
}

fn message(bytes: &[u8]) {
    let _ = Info::read(bytes);
    if let Ok(retries) = PinRetries::read(bytes) {
        assert!(retries.left <= 8);
    }
    let _ = read_key_agreement(bytes);
    for protocol in [PinProtocol::One, PinProtocol::Two] {
        if let Ok(token) = read_pin_token(bytes, protocol) {
            assert!(token.len() <= 48);
        }
    }
    if let Ok(made) = Made::read(bytes) {
        assert!((1..=MAX_CREDENTIAL_ID).contains(&made.credential.len()));
    }
    let id: Vec<u8> = (0..100).collect();
    for salts in [None, Some(32), Some(48), Some(64), Some(80)] {
        if let Ok(asserted) = Asserted::read(bytes, &id, salts) {
            assert_eq!(asserted.secret.map(<[u8]>::len), salts);
            assert!((1..=MAX_SIGNATURE).contains(&asserted.signature.len()));
        }
    }
    if let Some(Ok(reader)) = bytes.get(1..).map(cbor::single) {
        walk(reader);
    }
}

fn channel() -> Channel {
    let mut packet = [0; PACKET];
    packet[..7].copy_from_slice(&[255, 255, 255, 255, 0x86, 0, 17]);
    packet[7..15].copy_from_slice(&*NONCE);
    packet[15..19].copy_from_slice(&[1, 1, 1, 1]);
    packet[23] = 4;
    let mut receiver = Receiver::opening();
    receiver.push(&packet).unwrap();
    receiver.channel(&NONCE).unwrap().unwrap()
}

fn packets(receiver: &mut Receiver, bytes: &[u8]) -> bool {
    for part in bytes.chunks_exact(PACKET) {
        match receiver.push(part.try_into().unwrap()) {
            Ok(Progress::Complete) => return true,
            Ok(_) => assert_eq!(receiver.message(), None),
            Err(_) => return false,
        }
    }
    false
}

#[no_mangle]
pub extern "C" fn LLVMFuzzerTestOneInput(data: *const u8, size: usize) -> i32 {
    // SAFETY: libFuzzer gives `size` readable bytes that live during this call.
    let input = if size == 0 { &[] } else { unsafe { std::slice::from_raw_parts(data, size) } };
    let Some((kind, bytes)) = input.split_first() else { return 0 };
    match kind % 5 {
        0 => message(bytes),
        1 => {
            let mut receiver = Receiver::answer(channel());
            if packets(&mut receiver, bytes) {
                message(receiver.message().unwrap());
            }
        }
        // Packets in the right order with any length, which random bytes rarely are.
        2 => {
            let (length, data) = bytes.split_at(bytes.len().min(2));
            let mut receiver = Receiver::answer(channel());
            let mut packet = [1; PACKET];
            packet[4] = 0x90;
            packet[5..5 + length.len()].copy_from_slice(length);
            let mut result = receiver.push(&packet);
            for (sequence, byte) in (0..128).zip(data.iter().cycle()) {
                if result != Ok(Progress::More) {
                    break;
                }
                packet[4] = sequence;
                packet[5..].fill(*byte);
                result = receiver.push(&packet);
            }
            if let Some(whole) = receiver.message() {
                assert!(whole.len() <= MAX_RECEIVE);
            }
        }
        // Authenticator data of any kind inside a sound answer.
        3 => {
            let mut answer = vec![0; bytes.len() + 16];
            let mut writer = cbor::Writer::new(&mut answer[1..]);
            writer.map(2).unsigned(2).bytes(bytes).unsigned(3).bytes(&[7]);
            let length = writer.finish().unwrap();
            message(&answer[..=length]);
        }
        _ => {
            let mut receiver = Receiver::opening();
            if packets(&mut receiver, bytes) {
                // The first eight bytes of the answer, so that the rest is read too.
                let nonce = receiver.message().unwrap().first_chunk();
                let _ = receiver.channel(nonce.unwrap_or(&NONCE));
            }
        }
    }
    0
}

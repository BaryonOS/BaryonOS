//! A key on standard input and output, in packets of 64 bytes, for a client in another language.
//! It is touched as soon as it asks. The PIN is the first argument.
use security_key_simulator::{Faults, SecurityKey};
use sha2::{Digest, Sha256};
use std::hash::{BuildHasher, RandomState};
use std::io::{Read, Write};

fn main() {
    let pin = std::env::args().nth(1);
    let seed = Sha256::digest(RandomState::new().hash_one(0).to_be_bytes()).into();
    let mut key = SecurityKey::new(seed, pin.as_deref(), Faults::default());
    let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut packet = [0; 64];
    while input.read_exact(&mut packet).is_ok() {
        key.push(&packet);
        key.touch();
        while let Some(packet) = key.receive() {
            output.write_all(&packet).expect("the client listens");
        }
        output.flush().expect("the client listens");
    }
}

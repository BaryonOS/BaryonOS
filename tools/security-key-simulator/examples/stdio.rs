//! A key on standard input and output, in packets of 64 bytes, for a client in another language.
//! It is touched as soon as it asks. The PIN is the first argument.
use security_key_simulator::{Faults, SecurityKey};
use std::io::{Read, Write};

fn main() {
    let pin = std::env::args().nth(1);
    let mut key = SecurityKey::new([7; 32], pin.as_deref(), Faults::default());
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

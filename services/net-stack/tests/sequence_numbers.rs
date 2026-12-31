//! Issue 2304: who sees sequence numbers must not be able to work out the next one.
use nieuw_os_net_stack::{Config, SocketStorage, Stack};

const PEER: [u8; 4] = [192, 0, 2, 1];
/// The first number goes to the interface itself, so these are words 2 to 7 of the ChaCha20 keystream for a key and nonce of zeros (RFC 8439, A.1, vector 1).
const KEYSTREAM: [u32; 6] = [
    0x903d_f1a0,
    0xe56a_5d40,
    0x28bd_8653,
    0xb819_d2bd,
    0x1aed_8da0,
    0xccef_36a8,
];

/// The sequence number of a first SYN, after `skipped` other numbers of the same generator.
fn first_sequence(seed: [u8; 32], skipped: usize) -> u32 {
    let mut storage = [SocketStorage::EMPTY];
    let (mut rx, mut tx) = ([0; 1514], [0; 1514]);
    let (mut rxb, mut txb) = ([0; 4096], [0; 4096]);
    let mac = [2, 0, 0, 0, 0, 2];
    let config = Config {
        mac,
        ipv4: [192, 0, 2, 2],
        prefix_len: 24,
        random_seed: seed,
    };
    let mut stack = Stack::new(config, &mut storage, &mut rx, &mut tx, 0).unwrap();
    let client = stack.add_client(&mut rxb, &mut txb).unwrap();
    for number in &KEYSTREAM[..skipped] {
        let drawn = stack.random_u32();
        assert!(seed != [0; 32] || drawn == *number);
    }
    stack.connect(client, PEER, 8080, 40000, 300).unwrap();
    stack.poll(0).unwrap();
    let arp = stack.transmission().unwrap().id;
    stack.complete_transmission(arp).unwrap();
    let mut reply = [0; 42];
    reply[..6].copy_from_slice(&mac);
    reply[6..12].copy_from_slice(&[2, 0, 0, 0, 0, 1]);
    reply[12..22].copy_from_slice(&[8, 6, 0, 1, 8, 0, 6, 4, 0, 2]);
    reply[22..28].copy_from_slice(&[2, 0, 0, 0, 0, 1]);
    reply[28..32].copy_from_slice(&PEER);
    reply[32..38].copy_from_slice(&mac);
    reply[38..].copy_from_slice(&[192, 0, 2, 2]);
    stack.push_frame(&reply).unwrap();
    stack.poll(1).unwrap();
    let syn = stack.transmission().unwrap().bytes;
    assert_eq!(syn[47], 2, "SYN");
    u32::from_be_bytes(syn[38..42].try_into().unwrap())
}

#[test]
fn sequence_numbers_are_the_chacha20_keystream_of_the_whole_seed() {
    for (skipped, expected) in KEYSTREAM.iter().enumerate() {
        assert_eq!(first_sequence([0; 32], skipped), *expected);
    }
    for byte in 0..32 {
        let mut seed = [0; 32];
        seed[byte] = 1;
        assert_ne!(first_sequence(seed, 0), KEYSTREAM[0], "seed byte {byte}");
    }
}

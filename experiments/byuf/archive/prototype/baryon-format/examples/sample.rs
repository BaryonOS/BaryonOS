//! Emit original lab samples to a new, empty destination.
use baryon_format::*;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Nonce,
};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
};
fn main() {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("supply a new directory"));
    fs::create_dir(&dir).unwrap();
    let mut store = [0; MAX_BYTES];
    let mut output = |name: &str, profile: Profile, schema: u32, parts: &[Part<'_>]| {
        let bytes = Writer::write(&mut store, profile, schema, parts).unwrap();
        let path = dir.join(name);
        let mut f = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .unwrap();
        f.write_all(bytes).unwrap();
        f.sync_all().unwrap();
        let back = fs::read(path).unwrap();
        assert_eq!(back, bytes);
        let r = Reader::open(&back).unwrap();
        if profile == Profile::PublicBase {
            assert_eq!(r.base(), Ok("Count: 26 units.\n"))
        } else {
            assert_eq!(r.base(), Err(Error::Locked))
        }
        println!(
            "{name} {} bytes {} entries {:?}",
            bytes.len(),
            r.count(),
            r.profile()
        );
        *blake3::hash(bytes).as_bytes()
    };
    let base = b"Count: 26 units.\n";
    let target = output(
        "count.byuf",
        Profile::PublicBase,
        1,
        &[Part::new(ChunkType::BasePayload, base)],
    );
    let mut random = fs::File::open("/dev/urandom").unwrap();
    let mut key = Zeroizing::new([0u8; 32]);
    random.read_exact(&mut *key).unwrap();
    let cipher = ChaCha20Poly1305::new_from_slice(&key[..]).unwrap();
    let seal = || {
        let mut nonce = [0u8; 12];
        fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut nonce)
            .unwrap();
        let mut data = nonce.to_vec();
        data.extend(
            cipher
                .encrypt(&Nonce::from(nonce), b"Synthetic internal comment".as_ref())
                .unwrap(),
        );
        data
    };
    let protected = seal();
    let table = b"0012001400260002";
    let mut parity = [0u8; 4];
    for (i, v) in table.iter().enumerate() {
        parity[i % 4] ^= *v;
    }
    let parts = [
        Part::new(ChunkType::BasePayload, base),
        Part::new(ChunkType::CdcHistory, b"proposal\t26\t30\n"),
        Part::new(ChunkType::ZeroTrustCrypto, &protected),
        Part::new(ChunkType::HolographicParity, &parity),
        Part::new(ChunkType::SemanticIndex, &[1, 0, 2, 0, 3, 0, 4, 0]),
        Part::new(ChunkType::MetabolicHints, b"sequential"),
        Part::new(ChunkType::LivePointer, &target),
        Part::new(ChunkType::Dataset, table),
        Part::new(ChunkType::Layout, b"briefing\t1\n"),
    ];
    output("briefing.byuf", Profile::PublicBase, 3, &parts);
    output(
        "locked.byuf",
        Profile::Locked,
        0,
        &[Part::new(ChunkType::ZeroTrustCrypto, &seal())],
    );
}

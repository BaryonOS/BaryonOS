//! Host-only test adapter. Handles synthetic sealed bytes only.
use baryon_format::{ChunkType, Error, Part, Profile, Reader, Writer};
use std::io::{self, Read, Write};

fn main() {
    let mut input = Vec::new();
    io::stdin().take(513).read_to_end(&mut input).unwrap();
    assert!(input.len() <= 512);
    let mut buf = [0; 512];
    let write = std::env::args().nth(1).unwrap() == "write";
    let bytes = if write {
        Writer::write(
            &mut buf,
            Profile::Locked,
            0,
            &[Part::new(ChunkType::ZeroTrustCrypto, &input)],
        )
        .unwrap()
    } else {
        &input
    };
    let view = Reader::open(bytes).unwrap();
    assert_eq!(view.count(), 1);
    assert_eq!(view.base(), Err(Error::Locked));
    let payload = view.part(0).unwrap().data;
    if write {
        assert_eq!(payload, input);
    }
    io::stdout()
        .write_all(if write { bytes } else { payload })
        .unwrap();
}

//! Host-only test adapter. Standard input contains a synthetic digest and optional edition.
use baryon_format::{ChunkType, Part, Profile, Reader, Writer};
use std::io::{self, Read, Write};

fn main() {
    let title = std::env::args().nth(1).unwrap();
    let mut digest = [0; 32];
    let mut input = io::stdin().lock();
    input.read_exact(&mut digest).unwrap();
    let mut buf = [0; 512];
    let mut data = Vec::new();
    input.take(513).read_to_end(&mut data).unwrap();
    let bytes = if data.is_empty() {
        Writer::write(
            &mut buf,
            Profile::PublicBase,
            0,
            &[
                Part::new(ChunkType::BasePayload, title.as_bytes()),
                Part::new(ChunkType::Dataset, &digest),
            ],
        )
        .unwrap()
    } else {
        assert!(data.len() <= buf.len());
        &data
    };
    let view = Reader::open(bytes).unwrap();
    assert_eq!(view.count(), 2);
    assert_eq!(view.schema(), 0);
    assert_eq!(view.base().unwrap(), title);
    let link = view.part(1).unwrap();
    assert_eq!(link.id, ChunkType::Dataset as u16);
    assert_eq!(link.data, digest);
    io::stdout().write_all(bytes).unwrap();
}

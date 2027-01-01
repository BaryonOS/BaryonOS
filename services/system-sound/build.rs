use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=generate.py");
    for path in ["events.json", "pcm"] {
        println!("cargo:rerun-if-changed=../../ui/sounds/2.0.0/{path}");
    }
    let status = Command::new("python3")
        .args(["-I", "-B", "generate.py"])
        .status()
        .expect("use Python 3 to validate the sound release");
    assert!(status.success(), "invalid system sound release");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for file in std::fs::read_dir("../../ui/sounds/2.0.0/pcm").unwrap() {
        let path = file.unwrap().path();
        let pcm = std::fs::read(&path).unwrap();
        std::fs::write(out.join(path.file_name().unwrap()), pack(&pcm)).unwrap();
    }
}

/// Lossless. Every period of 480 frames stands alone: the left channel, then
/// right minus left. Each channel is one byte (order of the prediction in the
/// high half, `k` in the low half) and 480 Rice codes of the prediction error.
/// `unpack` in `src/lib.rs` is the reverse; its tests compare every sample.
fn pack(pcm: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    for period in pcm.as_chunks::<1920>().0 {
        let frames = period.as_chunks::<4>().0.iter().map(|f| {
            (
                i32::from(i16::from_le_bytes([f[0], f[1]])),
                i32::from(i16::from_le_bytes([f[2], f[3]])),
            )
        });
        let mut bits = Vec::new();
        for channel in [
            frames.clone().map(|(l, _)| l).collect::<Vec<_>>(),
            frames.map(|(l, r)| r - l).collect(),
        ] {
            let mut errors = channel;
            let mut best: Option<(usize, u32, u32, Vec<u32>)> = None;
            for order in 0..4 {
                let codes: Vec<u32> = errors.iter().map(|&e| (e << 1 ^ e >> 31) as u32).collect();
                for k in 0..16 {
                    let size = codes
                        .iter()
                        .map(|c| {
                            if c >> k < 24 {
                                (c >> k) as usize + 1 + k as usize
                            } else {
                                44
                            }
                        })
                        .sum();
                    if best.as_ref().is_none_or(|b| size < b.0) {
                        best = Some((size, order, k, codes.clone()));
                    }
                }
                let mut before = 0;
                for e in &mut errors {
                    (*e, before) = (*e - before, *e);
                }
            }
            let (_, order, k, codes) = best.unwrap();
            let mut put =
                |value: u32, count: u32| bits.extend((0..count).rev().map(|b| value >> b & 1));
            put(order << 4 | k, 8);
            for code in codes {
                if code >> k < 24 {
                    put(u32::MAX, code >> k);
                    put(0, 1);
                    put(code, k);
                } else {
                    put(u32::MAX, 24);
                    put(code, 20);
                }
            }
        }
        packed.extend(bits.chunks(8).map(|byte| {
            byte.iter()
                .enumerate()
                .fold(0, |sum, (at, bit)| sum | (*bit as u8) << (7 - at))
        }));
    }
    packed
}

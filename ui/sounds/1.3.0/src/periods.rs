//! Offline format probe only. No broker dependency, device access or playback.
use std::{fs, path::Path};
const PERIOD: usize = 480 * 4;
fn valid(raw: &[u8], wav: &[u8]) -> bool {
    if wav.len() <= 44
        || &wav[..4] != b"RIFF"
        || &wav[8..16] != b"WAVEfmt "
        || &wav[36..40] != b"data"
        || wav[20..24] != [1, 0, 2, 0]
        || wav[24..28] != 48000u32.to_le_bytes()
        || wav[32..36] != [6, 0, 24, 0]
        || wav[40..44] != ((wav.len() - 44) as u32).to_le_bytes()
    {
        return false;
    }
    let packed = &wav[44..];
    if packed.len() % 6 != 0 || raw.len() != (packed.len() / 6).div_ceil(480) * PERIOD {
        return false;
    }
    let last = packed.len() / 6 * 4;
    if raw[last..].iter().any(|&v| v != 0) {
        return false;
    }
    for (x, y) in packed.chunks_exact(3).zip(raw[..last].chunks_exact(2)) {
        let signed = i32::from_le_bytes([0, x[0], x[1], x[2]]) >> 8;
        let s = i16::from_le_bytes([y[0], y[1]]) as i32;
        if (signed - s * 256).abs() > 384 {
            return false;
        }
    }
    raw.chunks_exact(PERIOD)
        .all(|p| p.chunks_exact(240).len() == 8)
}
fn main() {
    let mut total = 0;
    for file in fs::read_dir("masters").unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|x| x != "wav") {
            continue;
        }
        let pcm = Path::new("native/pcm")
            .join(path.file_name().unwrap())
            .with_extension("s16le");
        let raw = fs::read(pcm).unwrap();
        let wav = fs::read(&path).unwrap();
        assert!(valid(&raw, &wav), "{}", path.display());
        assert!(!valid(&raw[..raw.len() - 1], &wav));
        assert!(!valid(&raw, &wav[1..]));
        let mut bad = raw.clone();
        bad[1] ^= 128;
        assert!(!valid(&bad, &wav));
        if raw.len() > (wav.len() - 44) / 6 * 4 {
            let mut bad = raw.clone();
            *bad.last_mut().unwrap() = 1;
            assert!(!valid(&bad, &wav));
        }
        total += 1;
    }
    assert_eq!(total, 59);
    println!("PASS {total} stereo PCM pairs, all samples, 480-frame staging, bad lengths, headers, samples and nonzero padding");
}

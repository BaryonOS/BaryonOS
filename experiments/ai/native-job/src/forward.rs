//! R5a: the `reference-forward` Qwen2-style forward pass over a small synthetic
//! model (2 layers, hidden 32, 4 heads, 2 KV heads, vocabulary 256) on fixed
//! byte tokens. The native job and the host oracle run this same code; the
//! weights are generated, not loaded, and prove nothing about Qwen or quality.
//! The BF16 weights (53,824 bytes) fit the 64 KiB heap every process is spawned
//! with, because the 4 KiB report page and the 64 KiB stack cannot hold them.
use super::{
    decode, layer, layer_elements, layer_shapes, tensor, Budget, Error, KvCache, LayerConfig, Model,
};
use baryon_ai_reference_forward::NoCancel;

pub const CONFIG: LayerConfig = LayerConfig {
    hidden: 32,
    heads: 4,
    kv_heads: 2,
    head_dim: 8,
    intermediate: 64,
    rms_epsilon: 1e-6,
    rope_theta: 10_000.,
};
pub const VOCAB: usize = 256;
pub const LAYERS: usize = 2;
/// "Hello!" as byte-level token ids.
pub const TOKENS: [u32; 6] = [72, 101, 108, 108, 111, 33];
pub const STEPS: usize = TOKENS.len();
pub const OUTPUT: usize = STEPS * VOCAB;

const H: usize = CONFIG.hidden;
const KV: usize = CONFIG.kv_heads * CONFIG.head_dim;
const ELEMENTS: usize = LAYERS * layer_elements(CONFIG) + VOCAB * H + H;
pub const BYTES: usize = 2 * ELEMENTS;
const SCRATCH: usize = 8 * H + 3 * KV + 2 * CONFIG.intermediate + STEPS;
/// The BF16 element `corrupt` flips: one weight of layer 1's gate projection.
const CORRUPT_ELEMENT: usize = layer_elements(CONFIG) + gate_offset() + 1234;
const _: () = assert!(1234 < CONFIG.intermediate * H);

/// Elements before the gate projection within one layer.
const fn gate_offset() -> usize {
    let shapes = layer_shapes(CONFIG);
    let (mut total, mut i) = (0, 0);
    while i < 9 {
        total += shapes[i].0 * shapes[i].1;
        i += 1;
    }
    total
}
const _: () = assert!(
    BYTES <= 16 * 4096,
    "weights must fit the 16 initial heap pages"
);
const _: () = assert!(STEPS <= 8, "argmax ids are packed into one u64");

/// Deterministic BF16 weights: xorshift32 values k/64 with k in -32..=32,
/// all exact in BF16.
pub fn fill(bytes: &mut [u8; BYTES]) {
    let mut state = 0x2545_f491u32;
    for pair in bytes.as_chunks_mut::<2>().0 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let value = ((state % 65) as i32 - 32) as f32 / 64.0;
        pair.copy_from_slice(&((value.to_bits() >> 16) as u16).to_le_bytes());
    }
}

/// Negative case: flip the sign of one weight, as a corrupted artifact would.
pub fn corrupt(bytes: &mut [u8; BYTES]) {
    bytes[2 * CORRUPT_ELEMENT + 1] ^= 0x80;
}

/// Logits after every prompt token and the work charged, from empty caches.
pub fn run(bytes: &[u8; BYTES], logits: &mut [f32; OUTPUT]) -> Result<u64, Error> {
    let mut rest: &[u8] = bytes;
    let layers = [layer(CONFIG, &mut rest)?, layer(CONFIG, &mut rest)?];
    let embedding = tensor(&mut rest, VOCAB, H)?;
    let norm = tensor(&mut rest, 1, H)?;
    let model = Model {
        embedding,
        layers: &layers,
        norm,
    };
    let (mut k0, mut v0, mut k1, mut v1) = (
        [0.; STEPS * KV],
        [0.; STEPS * KV],
        [0.; STEPS * KV],
        [0.; STEPS * KV],
    );
    let mut caches = [
        KvCache::new(CONFIG.kv_heads, CONFIG.head_dim, &mut k0, &mut v0)?,
        KvCache::new(CONFIG.kv_heads, CONFIG.head_dim, &mut k1, &mut v1)?,
    ];
    let mut scratch = [0f32; SCRATCH];
    let mut budget = Budget::new(u64::MAX, &NoCancel);
    decode::<H, VOCAB>(
        &model,
        &CONFIG,
        &TOKENS,
        &mut caches,
        &mut scratch,
        logits,
        &mut budget,
    )?;
    Ok(u64::MAX - budget.remaining())
}

/// Greedy next-token id after each prompt position, packed little-endian.
pub fn argmax(logits: &[f32; OUTPUT]) -> u64 {
    let mut packed = [0u8; 8];
    for (slot, row) in packed.iter_mut().zip(logits.as_chunks::<VOCAB>().0) {
        let mut best = 0;
        for (i, v) in row.iter().enumerate() {
            if *v > row[best] {
                best = i;
            }
        }
        *slot = best as u8;
    }
    u64::from_le_bytes(packed)
}

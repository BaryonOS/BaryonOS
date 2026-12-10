//! Deterministic decoder fixture shared by the native SSE2 job and the host.
//! Both run the same code; the native report must match the host bit for bit.
#![no_std]
#![forbid(unsafe_code)]

use baryon_ai_reference_forward::{Bf16, Budget, DecoderLayer, KvCache, LayerConfig, Model};

pub mod forward;
pub use baryon_ai_reference_forward::{Cancel, Error, NoCancel};

pub const CONFIG: LayerConfig = LayerConfig {
    hidden: 8,
    heads: 2,
    kv_heads: 1,
    head_dim: 4,
    intermediate: 12,
    rms_epsilon: 1e-6,
    rope_theta: 10_000.,
};
pub const VOCAB: usize = 16;
pub const LAYERS: usize = 2;
pub const TOKENS: [u32; 4] = [3, 1, 4, 1];
pub const STEPS: usize = TOKENS.len();
/// Fixed KV-cache capacity in tokens; a longer request is refused, never truncated.
pub const CONTEXT: usize = STEPS;
/// f32 output words: logits after every prompt token.
pub const OUTPUT: usize = STEPS * VOCAB;

const H: usize = CONFIG.hidden;
const KV: usize = CONFIG.kv_heads * CONFIG.head_dim;
const I: usize = CONFIG.intermediate;
const LAYER_ELEMENTS: usize = layer_elements(CONFIG);
const ELEMENTS: usize = LAYERS * LAYER_ELEMENTS + VOCAB * H + H;
const SCRATCH: usize = 8 * H + 3 * KV + 2 * I + STEPS;

/// (rows, columns) of one layer: input norm, q, q bias, k, k bias, v, v bias,
/// o, post norm, gate, up, down.
const fn layer_shapes(c: LayerConfig) -> [(usize, usize); 12] {
    let (h, kv, i) = (c.hidden, c.kv_heads * c.head_dim, c.intermediate);
    [
        (1, h),
        (h, h),
        (1, h),
        (kv, h),
        (1, kv),
        (kv, h),
        (1, kv),
        (h, h),
        (1, h),
        (i, h),
        (i, h),
        (h, i),
    ]
}

/// BF16 elements of one layer.
const fn layer_elements(c: LayerConfig) -> usize {
    let shapes = layer_shapes(c);
    let (mut total, mut i) = (0, 0);
    while i < shapes.len() {
        total += shapes[i].0 * shapes[i].1;
        i += 1;
    }
    total
}

/// BF16 weights, exact multiples of 1/16 in [-1, 1].
pub struct Weights([u8; 2 * ELEMENTS]);

impl Weights {
    pub fn new() -> Self {
        let mut bytes = [0u8; 2 * ELEMENTS];
        for (i, pair) in bytes.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let value = ((i * 7 + 13) % 33) as f32 / 16.0 - 1.0;
            pair.copy_from_slice(&((value.to_bits() >> 16) as u16).to_le_bytes());
        }
        Self(bytes)
    }
}

impl Default for Weights {
    fn default() -> Self {
        Self::new()
    }
}

fn tensor<'a>(rest: &mut &'a [u8], rows: usize, columns: usize) -> Result<Bf16<'a>, Error> {
    let (head, tail) = rest.split_at(2 * rows * columns);
    *rest = tail;
    Bf16::new(rows, columns, head)
}

/// Borrow the next layer's twelve tensors from `rest` in `layer_shapes` order.
fn layer<'a>(config: LayerConfig, rest: &mut &'a [u8]) -> Result<DecoderLayer<'a>, Error> {
    let mut t = [None; 12];
    for (slot, &(r, c)) in t.iter_mut().zip(layer_shapes(config).iter()) {
        *slot = Some(tensor(rest, r, c)?);
    }
    let t = t.map(|x| x.ok_or(Error::Shape));
    Ok(DecoderLayer {
        config,
        input_norm: t[0]?,
        q: t[1]?,
        q_bias: t[2]?,
        k: t[3]?,
        k_bias: t[4]?,
        v: t[5]?,
        v_bias: t[6]?,
        o: t[7]?,
        post_norm: t[8]?,
        gate: t[9]?,
        up: t[10]?,
        down: t[11]?,
    })
}

/// Decode `tokens` from position 0, writing one `V`-logit row per token into
/// `rows`. Shared by the fixture and the forward model so both run the same loop.
#[allow(clippy::too_many_arguments)]
fn decode<const H_: usize, const V: usize>(
    model: &Model<'_, '_>,
    config: &LayerConfig,
    tokens: &[u32],
    caches: &mut [KvCache<'_>],
    scratch: &mut [f32],
    rows: &mut [f32],
    budget: &mut Budget<'_>,
) -> Result<(), Error> {
    let (mut hidden, mut normed, mut staging) = ([0f32; H_], [0f32; H_], [0f32; V]);
    for (position, (&id, out)) in tokens.iter().zip(rows.as_chunks_mut::<V>().0).enumerate() {
        let len = config.scratch_len(position + 1).ok_or(Error::Shape)?;
        model.step(
            id,
            position as u32,
            caches,
            &mut hidden,
            scratch.get_mut(..len).ok_or(Error::Shape)?,
            budget,
        )?;
        model.logits(
            &hidden,
            config.rms_epsilon,
            &mut normed,
            &mut staging,
            out,
            budget,
        )?;
    }
    Ok(())
}

/// Run the fixture prompt through the model and return the logits after each
/// token and the work charged. Every call starts from empty caches.
pub fn run(weights: &Weights, logits: &mut [f32; OUTPUT]) -> Result<u64, Error> {
    request(weights, &TOKENS, &NoCancel, logits)
}

/// Decode `tokens` with cooperative cancellation. A request longer than the
/// KV capacity is refused with `ContextLimit` before any decoding; a cancel
/// observed by the budget stops it with `Cancelled`. On any error `logits` is
/// unchanged, so no partial result can be published. `logits` receives
/// `tokens.len()` rows.
pub fn request(
    weights: &Weights,
    tokens: &[u32],
    cancel: &dyn Cancel,
    logits: &mut [f32],
) -> Result<u64, Error> {
    let mut rest: &[u8] = &weights.0;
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
    if tokens.len() > caches[0].capacity() {
        return Err(Error::ContextLimit);
    }
    if logits.len() != tokens.len() * VOCAB {
        return Err(Error::Shape);
    }
    let mut rows = [0f32; OUTPUT];
    let mut budget = Budget::new(u64::MAX, cancel);
    decode::<H, VOCAB>(
        &model,
        &CONFIG,
        tokens,
        &mut caches,
        &mut scratch,
        &mut rows,
        &mut budget,
    )?;
    // Checked slicing keeps a panic path (and its int3 padding) out of the gated ELF.
    logits.copy_from_slice(rows.get(..logits.len()).ok_or(Error::Shape)?);
    Ok(u64::MAX - budget.remaining())
}

/// Greedy token after each prompt position.
pub fn argmax(logits: &[f32; OUTPUT]) -> [u8; STEPS] {
    core::array::from_fn(|step| {
        let row = &logits[step * VOCAB..(step + 1) * VOCAB];
        let mut best = 0;
        for (i, v) in row.iter().enumerate() {
            if *v > row[best] {
                best = i;
            }
        }
        best as u8
    })
}

/// FNV-1a over the little-endian bit patterns of `logits`.
pub fn digest(logits: &[f32]) -> u64 {
    logits
        .iter()
        .flat_map(|v| v.to_bits().to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// Counts budget polls and reports cancellation from poll `at` (1-based) on.
    struct TripAt {
        polls: Cell<u32>,
        at: u32,
    }

    impl Cancel for TripAt {
        fn cancelled(&self) -> bool {
            self.polls.set(self.polls.get() + 1);
            self.polls.get() >= self.at
        }
    }

    fn polls_of_full_request(w: &Weights) -> u32 {
        let never = TripAt {
            polls: Cell::new(0),
            at: u32::MAX,
        };
        request(w, &TOKENS, &never, &mut [0.; OUTPUT]).unwrap();
        never.polls.get()
    }

    #[test]
    fn happy_path_is_pinned_to_the_host_oracle() {
        // Values of the pre-R9 oracle: the refusal paths must not change them.
        let mut logits = [0.; OUTPUT];
        assert_eq!(run(&Weights::new(), &mut logits), Ok(4992));
        assert_eq!(digest(&logits), 17_951_869_293_258_106_953);
        assert_eq!(argmax(&logits), [6; STEPS]);
    }

    #[test]
    fn over_context_request_is_refused_before_any_decoding() {
        let w = Weights::new();
        let never = TripAt {
            polls: Cell::new(0),
            at: u32::MAX,
        };
        let tokens = [3, 1, 4, 1, 5];
        let mut out = [7.0f32; (CONTEXT + 1) * VOCAB];
        assert_eq!(
            request(&w, &tokens, &never, &mut out),
            Err(Error::ContextLimit)
        );
        assert_eq!(never.polls.get(), 0, "no work before the refusal");
        assert!(out.iter().all(|v| *v == 7.0), "no partial output");
        assert_eq!(
            request(&w, &TOKENS[..CONTEXT], &never, &mut [0.; OUTPUT]),
            Ok(4992)
        );
    }

    #[test]
    fn mid_decode_cancel_publishes_nothing_and_is_not_success() {
        let w = Weights::new();
        let total = polls_of_full_request(&w);
        // One cancel point per token boundary region, the first and the last poll.
        for at in [1, total / STEPS as u32 + 1, total / 2, total] {
            let cancel = TripAt {
                polls: Cell::new(0),
                at,
            };
            let mut out = [7.0f32; OUTPUT];
            assert_eq!(
                request(&w, &TOKENS, &cancel, &mut out),
                Err(Error::Cancelled),
                "cancel at poll {at} of {total}"
            );
            assert_eq!(cancel.polls.get(), at, "stops at the first cancelled poll");
            assert!(out.iter().all(|v| *v == 7.0), "no partial output");
        }
        // Decoding continues normally after a cancelled request.
        let mut logits = [0.; OUTPUT];
        assert_eq!(run(&w, &mut logits), Ok(4992));
        assert_eq!(digest(&logits), 17_951_869_293_258_106_953);
    }

    #[test]
    fn forward_model_is_pinned_and_a_flipped_weight_is_detected() {
        // The R5a host oracle values the native job must reproduce bit for bit.
        let mut w = [0u8; forward::BYTES];
        forward::fill(&mut w);
        let mut logits = [0.; forward::OUTPUT];
        assert_eq!(forward::run(&w, &mut logits), Ok(164_352));
        assert_eq!(digest(&logits), 13_890_032_472_379_265_390);
        assert_eq!(
            forward::argmax(&logits).to_le_bytes()[..forward::STEPS],
            [139, 133, 22, 22, 22, 22]
        );
        forward::corrupt(&mut w);
        assert_eq!(forward::run(&w, &mut logits), Ok(164_352));
        assert_eq!(digest(&logits), 3_823_736_197_571_620_700);
    }

    #[test]
    fn fixture_is_deterministic_finite_and_nontrivial() {
        let w = Weights::new();
        let (mut a, mut b) = ([0.; OUTPUT], [0.; OUTPUT]);
        let macs = run(&w, &mut a).unwrap();
        assert_eq!(run(&w, &mut b).unwrap(), macs);
        assert_eq!(digest(&a), digest(&b));
        assert!(a.iter().all(|v| v.is_finite()));
        // Rows differ by position: the cache and RoPE are actually used.
        assert_ne!(a[..VOCAB], a[VOCAB..2 * VOCAB]);
        assert!(macs > 0);
    }
}

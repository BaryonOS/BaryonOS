//! R5a host checks of the synthetic forward model the native job runs:
//! bit-exact against `reference-forward` driven directly, and within a stated
//! tolerance of an independent f64 implementation of the same graph.
use baryon_ai_native_job::digest;
use baryon_ai_native_job::forward::{
    argmax, corrupt, fill, run, BYTES, CONFIG, LAYERS, OUTPUT, STEPS, TOKENS, VOCAB,
};
use baryon_ai_reference_forward::{Bf16, Budget, DecoderLayer, KvCache, Model, NoCancel};

const H: usize = CONFIG.hidden;
const KV: usize = CONFIG.kv_heads * CONFIG.head_dim;
const I: usize = CONFIG.intermediate;
/// Layer tensor shapes in storage order: input norm, q, q bias, k, k bias,
/// v, v bias, o, post norm, gate, up, down. Restated here, not imported.
const SHAPES: [(usize, usize); 12] = [
    (1, H),
    (H, H),
    (1, H),
    (KV, H),
    (1, KV),
    (KV, H),
    (1, KV),
    (H, H),
    (1, H),
    (I, H),
    (I, H),
    (H, I),
];

fn weights(corrupted: bool) -> Box<[u8; BYTES]> {
    let mut bytes: Box<[u8; BYTES]> = vec![0u8; BYTES].try_into().unwrap();
    fill(&mut bytes);
    if corrupted {
        corrupt(&mut bytes);
    }
    bytes
}

fn forward(bytes: &[u8; BYTES]) -> (Vec<f32>, u64) {
    let mut logits = vec![0f32; OUTPUT];
    let macs = run(bytes, (&mut logits[..]).try_into().unwrap()).unwrap();
    (logits, macs)
}

/// Split the blob into tensors as (offset, rows, columns), in storage order.
fn layout() -> Vec<(usize, usize, usize)> {
    let mut shapes: Vec<(usize, usize)> = (0..LAYERS).flat_map(|_| SHAPES).collect();
    shapes.extend([(VOCAB, H), (1, H)]);
    let mut offset = 0;
    let tensors = shapes
        .into_iter()
        .map(|(r, c)| {
            offset += r * c;
            (offset - r * c, r, c)
        })
        .collect();
    assert_eq!(2 * offset, BYTES);
    tensors
}

#[test]
fn native_wrapper_equals_reference_forward_driven_directly() {
    let bytes = weights(false);
    let (logits, macs) = forward(&bytes);
    let t: Vec<Bf16> = layout()
        .into_iter()
        .map(|(o, r, c)| Bf16::new(r, c, &bytes[2 * o..2 * (o + r * c)]).unwrap())
        .collect();
    let layers: Vec<DecoderLayer> = t[..12 * LAYERS]
        .chunks(12)
        .map(|l| DecoderLayer {
            config: CONFIG,
            input_norm: l[0],
            q: l[1],
            q_bias: l[2],
            k: l[3],
            k_bias: l[4],
            v: l[5],
            v_bias: l[6],
            o: l[7],
            post_norm: l[8],
            gate: l[9],
            up: l[10],
            down: l[11],
        })
        .collect();
    let model = Model {
        embedding: t[12 * LAYERS],
        layers: &layers,
        norm: t[12 * LAYERS + 1],
    };
    let mut storage = vec![[vec![0f32; STEPS * KV], vec![0f32; STEPS * KV]]; LAYERS];
    let mut caches: Vec<KvCache> = storage
        .iter_mut()
        .map(|[k, v]| KvCache::new(CONFIG.kv_heads, CONFIG.head_dim, k, v).unwrap())
        .collect();
    let mut budget = Budget::new(u64::MAX, &NoCancel);
    let (mut hidden, mut normed, mut staging) = (vec![0f32; H], vec![0f32; H], vec![0f32; VOCAB]);
    let mut direct = vec![0f32; OUTPUT];
    for (position, (&id, out)) in TOKENS.iter().zip(direct.chunks_mut(VOCAB)).enumerate() {
        let mut scratch = vec![0f32; CONFIG.scratch_len(position + 1).unwrap()];
        model
            .step(
                id,
                position as u32,
                &mut caches,
                &mut hidden,
                &mut scratch,
                &mut budget,
            )
            .unwrap();
        model
            .logits(
                &hidden,
                CONFIG.rms_epsilon,
                &mut normed,
                &mut staging,
                out,
                &mut budget,
            )
            .unwrap();
    }
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&logits), bits(&direct));
    assert_eq!(macs, u64::MAX - budget.remaining());
}

// ---- independent f64 implementation of the same Qwen2-style graph ----

fn tensor(bytes: &[u8], (offset, rows, columns): (usize, usize, usize)) -> Vec<f64> {
    (0..rows * columns)
        .map(|i| {
            let b = 2 * (offset + i);
            f32::from_bits(u32::from(u16::from_le_bytes([bytes[b], bytes[b + 1]])) << 16) as f64
        })
        .collect()
}

fn matvec(w: &[f64], rows: usize, x: &[f64], bias: Option<&[f64]>) -> Vec<f64> {
    (0..rows)
        .map(|r| {
            let dot: f64 = (0..x.len()).map(|c| w[r * x.len() + c] * x[c]).sum();
            dot + bias.map_or(0.0, |b| b[r])
        })
        .collect()
}

fn norm(x: &[f64], w: &[f64]) -> Vec<f64> {
    let rms = (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64 + 1e-6).sqrt();
    x.iter().zip(w).map(|(v, g)| v / rms * g).collect()
}

fn rope(x: &[f64], position: usize, d: usize) -> Vec<f64> {
    let mut out = x.to_vec();
    for (index, v) in x.chunks(d).enumerate() {
        for i in 0..d / 2 {
            let angle = position as f64 / 10_000f64.powf(2.0 * i as f64 / d as f64);
            let (a, b) = (v[i], v[i + d / 2]);
            out[index * d + i] = a * angle.cos() - b * angle.sin();
            out[index * d + i + d / 2] = b * angle.cos() + a * angle.sin();
        }
    }
    out
}

fn add(a: &[f64], b: &[f64]) -> Vec<f64> {
    a.iter().zip(b).map(|(x, y)| x + y).collect()
}

/// Per-token key or value rows of one layer's cache.
type Rows = Vec<Vec<f64>>;

fn reference(bytes: &[u8]) -> Vec<f64> {
    let tensors: Vec<Vec<f64>> = layout().into_iter().map(|t| tensor(bytes, t)).collect();
    let (d, group) = (CONFIG.head_dim, CONFIG.heads / CONFIG.kv_heads);
    let mut cache: Vec<(Rows, Rows)> = vec![(vec![], vec![]); LAYERS];
    let mut logits = vec![];
    for (position, &id) in TOKENS.iter().enumerate() {
        let embedding = &tensors[12 * LAYERS];
        let mut x = embedding[id as usize * H..(id as usize + 1) * H].to_vec();
        for (w, (keys, values)) in tensors.chunks(12).zip(cache.iter_mut()) {
            let n = norm(&x, &w[0]);
            let q = rope(&matvec(&w[1], H, &n, Some(&w[2])), position, d);
            keys.push(rope(&matvec(&w[3], KV, &n, Some(&w[4])), position, d));
            values.push(matvec(&w[5], KV, &n, Some(&w[6])));
            let mut attn = vec![0.0; H];
            for head in 0..CONFIG.heads {
                let kvh = head / group;
                let scores: Vec<f64> = keys
                    .iter()
                    .map(|k| {
                        (0..d)
                            .map(|i| q[head * d + i] * k[kvh * d + i])
                            .sum::<f64>()
                            / (d as f64).sqrt()
                    })
                    .collect();
                let max = scores.iter().cloned().fold(f64::MIN, f64::max);
                let exps: Vec<f64> = scores.iter().map(|s| (s - max).exp()).collect();
                let total: f64 = exps.iter().sum();
                for (e, v) in exps.iter().zip(values.iter()) {
                    for i in 0..d {
                        attn[head * d + i] += e / total * v[kvh * d + i];
                    }
                }
            }
            let residual = add(&matvec(&w[7], H, &attn, None), &x);
            let n2 = norm(&residual, &w[8]);
            let gate = matvec(&w[9], I, &n2, None);
            let up = matvec(&w[10], I, &n2, None);
            let act: Vec<f64> = gate
                .iter()
                .zip(&up)
                .map(|(g, u)| g / (1.0 + (-g).exp()) * u)
                .collect();
            x = add(&matvec(&w[11], H, &act, None), &residual);
        }
        let n = norm(&x, &tensors[12 * LAYERS + 1]);
        logits.extend(matvec(embedding, VOCAB, &n, None));
    }
    logits
}

/// Largest |native - f64| relative to max(1, |f64|), and the greedy ids of both.
fn compare(bytes: &[u8; BYTES]) -> (f64, Vec<usize>, Vec<usize>) {
    let (got, _) = forward(bytes);
    let want = reference(&bytes[..]);
    let error = got
        .iter()
        .zip(&want)
        .map(|(g, w)| (*g as f64 - w).abs() / w.abs().max(1.0))
        .fold(0.0, f64::max);
    let greedy = |v: Vec<f64>| -> Vec<usize> {
        v.chunks(VOCAB)
            .map(|row| (0..VOCAB).fold(0, |b, i| if row[i] > row[b] { i } else { b }))
            .collect()
    };
    let native = greedy(got.iter().map(|v| *v as f64).collect());
    (error, native, greedy(want))
}

/// The native path accumulates in f32 (dot products of at most 64 terms) and
/// uses libm's soft-float exp/sqrt; the reference is f64. They differ by
/// rounding only: measured 5.1e-7 relative on the host, so 1e-5 leaves a 20x
/// margin while a wrong rotation, head mapping or tensor order is far above it.
const TOLERANCE: f64 = 1e-5;

#[test]
fn forward_matches_an_independent_f64_model() {
    let (error, native, reference) = compare(&weights(false));
    assert!(error <= TOLERANCE, "max relative error {error}");
    assert_eq!(native, reference);
}

#[test]
fn corrupted_weight_changes_the_output_and_still_matches_f64() {
    let (clean, corrupted) = (weights(false), weights(true));
    let (a, b) = (forward(&clean).0, forward(&corrupted).0);
    assert_ne!(
        digest(&a),
        digest(&b),
        "one flipped weight must change the logits"
    );
    let (error, native, reference) = compare(&corrupted);
    assert!(error <= TOLERANCE, "max relative error {error}");
    assert_eq!(native, reference);
}

#[test]
fn argmax_packs_one_id_per_position() {
    let (logits, _) = forward(&weights(false));
    let packed = argmax((&logits[..]).try_into().unwrap()).to_le_bytes();
    let (_, native, _) = compare(&weights(false));
    for (i, id) in native.iter().enumerate() {
        assert_eq!(usize::from(packed[i]), *id);
    }
    assert!(packed[STEPS..].iter().all(|b| *b == 0));
}

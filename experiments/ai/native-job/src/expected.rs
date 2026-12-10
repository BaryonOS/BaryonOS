//! Host oracle: print the fixture's and the R5a forward model's expected report as JSON.
use baryon_ai_native_job::{argmax, digest, forward, run, Weights, OUTPUT};

fn main() {
    let mut logits = [0f32; OUTPUT];
    let macs = run(&Weights::new(), &mut logits).expect("fixture runs on the host");
    let bits: Vec<String> = logits.iter().map(|v| v.to_bits().to_string()).collect();

    let mut weights: Box<[u8; forward::BYTES]> = vec![0u8; forward::BYTES].try_into().unwrap();
    forward::fill(&mut weights);
    let mut clean: Box<[f32; forward::OUTPUT]> = vec![0f32; forward::OUTPUT].try_into().unwrap();
    let forward_macs = forward::run(&weights, &mut clean).expect("forward runs on the host");
    forward::corrupt(&mut weights);
    let mut corrupt: Box<[f32; forward::OUTPUT]> = vec![0f32; forward::OUTPUT].try_into().unwrap();
    forward::run(&weights, &mut corrupt).expect("corrupted forward runs on the host");
    println!(
        "{{\"macs\":{macs},\"digest\":{},\"argmax\":{:?},\"bits\":[{}],\
         \"forward\":{{\"tokens\":{:?},\"macs\":{forward_macs},\"digest\":{},\"argmax\":{:?},\
         \"corrupt_digest\":{}}}}}",
        digest(&logits),
        argmax(&logits),
        bits.join(","),
        forward::TOKENS,
        digest(&clean[..]),
        &forward::argmax(&clean).to_le_bytes()[..forward::STEPS],
        digest(&corrupt[..]),
    );
}

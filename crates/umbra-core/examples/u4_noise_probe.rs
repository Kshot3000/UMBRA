//! U4 evidence probe: measured key-switch noise vs the prediction in
//! `GadgetParams`' docs (added-noise std ~ 1.05e5, budget q/4 ~ 2.5e8).
//! Prints fresh vs switched noise over seeded trials. Run:
//!   cargo run --release -p umbra-core --example u4_noise_probe

use umbra_core::{
    key_switch, key_switch_keygen, lwe_encrypt, lwe_keygen, lwe_noise_estimate, GadgetParams,
    LweParams, Rng,
};

fn main() {
    let mut rng = Rng::from_seed(0x00DB_1ADE_0000_0002 ^ 0x5717);
    let src_params = LweParams::new(1024);
    let src_sk = lwe_keygen(&src_params, &mut rng);
    let tgt_params = LweParams::new(512);
    let tgt_sk = lwe_keygen(&tgt_params, &mut rng);
    let ksk = key_switch_keygen(&src_params, &src_sk, &tgt_params, &tgt_sk, &GadgetParams::default(), &mut rng);

    let trials = 200;
    let mut fresh: Vec<u64> = Vec::new();
    let mut switched: Vec<u64> = Vec::new();
    for _ in 0..trials {
        let bit = rng.next_below(2) as u8;
        let ct = lwe_encrypt(&src_params, &src_sk, bit, &mut rng);
        fresh.push(lwe_noise_estimate(&src_params, &src_sk, &ct, bit));
        let out = key_switch(&tgt_params, &ksk, &ct);
        switched.push(lwe_noise_estimate(&tgt_params, &tgt_sk, &out, bit));
    }
    let stats = |v: &mut Vec<u64>| {
        v.sort_unstable();
        let mean = v.iter().sum::<u64>() as f64 / v.len() as f64;
        (v[v.len() / 2], mean, *v.last().unwrap())
    };
    let (f_med, f_mean, f_max) = stats(&mut fresh);
    let (s_med, s_mean, s_max) = stats(&mut switched);
    println!("trials: {trials} (seeded), switch 1024 -> 512, gadget B=1024 l=3");
    println!("fresh noise:    median {f_med}  mean {f_mean:.1}  max {f_max}");
    println!("switched noise: median {s_med}  mean {s_mean:.1}  max {s_max}");
    println!("decoding budget q/4: {}", tgt_params.q() / 4);
    println!(
        "switched median as share of budget: {:.4}%",
        100.0 * s_med as f64 / (tgt_params.q() / 4) as f64
    );
}

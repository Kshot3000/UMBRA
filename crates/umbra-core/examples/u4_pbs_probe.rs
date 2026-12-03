//! U4 step-2 probe: measured noise for the external product and for
//! the full PBS chain (blind rotation → extraction → key switch), on
//! seeded inputs. Prints only — the assertions live in the test suite.
//! Run: cargo run --release --example u4_pbs_probe

use std::time::Instant;
use umbra_core::lwe::{lwe_decrypt, lwe_keygen, lwe_noise_estimate};
use umbra_core::ntt::CpuNtt;
use umbra_core::params::{LatticeParams, RlweParams};
use umbra_core::pbs::{
    external_product, lut_identity, lut_not, lwe_encrypt_pbs_bit, pbs_keygen, programmable_bootstrap,
    rgsw_encrypt_scalar,
};
use umbra_core::rlwe;
use umbra_core::{GadgetParams, LweParams, Rng};

fn main() {
    let rlwe_params = RlweParams::new(1024);
    let backend = CpuNtt;
    let gadget = GadgetParams::default();
    let mut rng = Rng::from_seed(0x00DB_1ADE_0000_0004 ^ 0x9B5);
    let ring_sk = rlwe::keygen(&rlwe_params, &mut rng);
    let in_params = LweParams::new(512);
    let in_sk = lwe_keygen(&in_params, &mut rng);
    let tgt_params = LweParams::new(512);
    let tgt_sk = lwe_keygen(&tgt_params, &mut rng);

    // --- external product noise (µ = 1), 10 trials ---
    let mut ep_noise: Vec<u64> = Vec::new();
    for _ in 0..10 {
        let msg: Vec<u8> = (0..32).map(|_| rng.next_below(2) as u8).collect();
        let ct = rlwe::encrypt(&rlwe_params, &backend, &ring_sk, &msg, &mut rng);
        let rgsw = rgsw_encrypt_scalar(&rlwe_params, &backend, &ring_sk, 1, &gadget, &mut rng);
        let prod = external_product(&rlwe_params, &backend, &ct, &rgsw);
        ep_noise.push(rlwe::noise_estimate(
            &rlwe_params,
            &backend,
            &ring_sk,
            &prod,
            &msg,
        ));
    }
    ep_noise.sort_unstable();
    println!(
        "external product (mu=1) noise: median {} max {} (budget {})",
        ep_noise[ep_noise.len() / 2],
        ep_noise[ep_noise.len() - 1],
        rlwe_params.q() / 4
    );

    // --- full PBS chain ---
    let t0 = Instant::now();
    let (bsk, ksk) = pbs_keygen(
        &rlwe_params,
        &backend,
        &ring_sk,
        &in_sk,
        &tgt_params,
        &tgt_sk,
        &gadget,
        &mut rng,
    );
    println!("pbs keygen: {:?}", t0.elapsed());

    for (lut, name, f) in [
        (lut_identity(1024), "identity", [0u8, 1u8]),
        (lut_not(1024), "NOT", [1u8, 0u8]),
    ] {
        for bit in [0u8, 1u8] {
            let ct = lwe_encrypt_pbs_bit(&in_params, &in_sk, bit, &mut rng);
            let t = Instant::now();
            let out = programmable_bootstrap(
                &rlwe_params,
                &backend,
                &ct,
                &bsk,
                &ksk,
                &tgt_params,
                &lut,
            );
            let dt = t.elapsed();
            let expected = f[bit as usize];
            let got = lwe_decrypt(&tgt_params, &tgt_sk, &out);
            let noise = lwe_noise_estimate(&tgt_params, &tgt_sk, &out, expected);
            println!(
                "pbs {name}({bit}) -> {got} (expected {expected}), final noise {noise} \
                 ({:.4}% of q/4 budget), wall {dt:?}",
                100.0 * noise as f64 / (tgt_params.q / 4) as f64
            );
            assert_eq!(got, expected);
        }
    }
    println!("u4_pbs_probe: all outputs correct");
}

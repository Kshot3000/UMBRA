//! U4R bench + correctness gates: resident external-product API and
//! the end-to-end GPU programmable bootstrap built on it.
//!
//! Gates first, before any timing line is believed:
//!   * resident EP == CPU external product BIT-FOR-BIT for RGSW(1),
//!     RGSW(X^7), and a second ciphertext against the same resident key;
//!   * resident GPU PBS == CPU `programmable_bootstrap` BIT-FOR-BIT
//!     for identity and NOT on both bits (extraction + key switching
//!     are deterministic exact arithmetic, so equality must hold).
//!
//! Timing then reports: per-call EP, resident EP, batched E=512 EP,
//! key-upload cost, and single-request end-to-end PBS wall latency
//! (GPU resident rotation + CPU extract/key-switch), plus the traffic
//! counters read from the CUDA handle.
//!
//! Run on a CUDA machine:
//!   cargo run --release -p umbra-cuda --features cuda --example u4r_bench

#[cfg(not(feature = "cuda"))]
fn main() {
    println!("u4r_bench requires --features cuda (no device path in this build)");
}

#[cfg(feature = "cuda")]
fn main() {
    use std::time::Instant;
    use umbra_core::lwe::{lwe_decrypt, lwe_keygen, LweParams};
    use umbra_core::ntt::CpuNtt;
    use umbra_core::params::RlweParams;
    use umbra_core::pbs::{
        lut_identity, lut_not, lwe_encrypt_pbs_bit, pbs_keygen, programmable_bootstrap,
    };
    use umbra_core::rgsw::{constant_poly, monomial};
    use umbra_core::{external_product, rgsw_encrypt, GadgetParams, Rng};
    use umbra_cuda::{
        gpu_external_product, gpu_programmable_bootstrap_resident, ResidentKey,
    };

    let params = RlweParams::new(1024);
    let backend = CpuNtt;
    let gadget = GadgetParams::default();
    let mut rng = Rng::from_seed(0x00DB_1ADE_0000_0007);
    let sk = umbra_core::rlwe::keygen(&params, &mut rng);

    let msg: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
    let ct = umbra_core::rlwe::encrypt(&params, &backend, &sk, &msg, &mut rng);
    let ct2 = umbra_core::rlwe::encrypt(&params, &backend, &sk, &msg, &mut rng);
    let rgsw_one = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
    let rgsw_rot = rgsw_encrypt(&params, &backend, &sk, &monomial(&params, 7), &gadget, &mut rng);

    // ---- gate: resident EP bit-for-bit vs CPU
    let resident_one = ResidentKey::from_rgsw(&params, &rgsw_one).expect("resident create");
    for (name, rg, res) in [
        ("mu=1", &rgsw_one, &resident_one),
        ("mu=X^7", &rgsw_rot, &ResidentKey::from_rgsw(&params, &rgsw_rot).expect("resident create")),
    ] {
        let _ = rg;
        let gpu = res.external_product(&params, &ct).expect("resident ep");
        let cpu = external_product(&params, &backend, &ct, if name == "mu=1" { &rgsw_one } else { &rgsw_rot });
        assert!(gpu == cpu, "GATE FAIL ({name}): resident EP != CPU");
        println!("gate {name}: resident EP == CPU external product, bit-for-bit");
    }
    let gpu2 = resident_one.external_product(&params, &ct2).expect("resident ep 2");
    let cpu2 = external_product(&params, &backend, &ct2, &rgsw_one);
    assert!(gpu2 == cpu2, "GATE FAIL (second ct): resident EP != CPU");
    println!("gate second ciphertext, same resident key: bit-for-bit");

    // ---- EP timings
    let reps = 50;
    let t0 = Instant::now();
    for _ in 0..reps {
        let _ = gpu_external_product(&params, &ct, &rgsw_one).expect("gpu ep");
    }
    let per_call_us = t0.elapsed().as_secs_f64() * 1e6 / reps as f64;
    println!("per-call EP: {per_call_us:.1} us/EP ({:.1} EP/s)", 1e6 / per_call_us);

    let h2d_before = resident_one.h2d_bytes();
    let t0 = Instant::now();
    for _ in 0..reps {
        let _ = resident_one.external_product(&params, &ct).expect("resident ep");
    }
    let resident_us = t0.elapsed().as_secs_f64() * 1e6 / reps as f64;
    println!(
        "resident EP: {resident_us:.1} us/EP ({:.1} EP/s), allocations={}, h2d={} B total, d2h={} B total",
        1e6 / resident_us,
        resident_one.device_allocations(),
        resident_one.h2d_bytes(),
        resident_one.d2h_bytes()
    );
    let _ = h2d_before;

    // ---- PBS setup (CPU keygen, timed separately — not part of PBS wall)
    let in_params = LweParams::new(512);
    let in_sk = lwe_keygen(&in_params, &mut rng);
    let tgt_params = LweParams::new(512);
    let tgt_sk = lwe_keygen(&tgt_params, &mut rng);
    let t0 = Instant::now();
    let (bsk, ksk) = pbs_keygen(&params, &backend, &sk, &in_sk, &tgt_params, &tgt_sk, &gadget, &mut rng);
    println!("pbs keygen (CPU, excluded from PBS wall): {:.2} s", t0.elapsed().as_secs_f64());

    let t0 = Instant::now();
    let resident_bsk = ResidentKey::from_bootstrapping_key(&params, &bsk).expect("resident bsk");
    let upload_s = t0.elapsed().as_secs_f64();
    println!(
        "resident BSK upload: {:.3} s one-time, {} RGSWs resident, h2d={} B, allocations={}",
        upload_s,
        resident_bsk.rgsw_count(),
        resident_bsk.h2d_bytes(),
        resident_bsk.device_allocations()
    );

    // ---- gate + timing: end-to-end GPU PBS vs CPU PBS, bit-for-bit
    for (lut, name, f) in [
        (lut_identity(1024), "identity", [0u8, 1u8]),
        (lut_not(1024), "NOT", [1u8, 0u8]),
    ] {
        for bit in [0u8, 1u8] {
            let lwe_ct = lwe_encrypt_pbs_bit(&in_params, &in_sk, bit, &mut rng);
            let gpu = gpu_programmable_bootstrap_resident(&params, &resident_bsk, &lwe_ct, &ksk, &tgt_params, &lut)
                .expect("gpu pbs");
            let cpu = programmable_bootstrap(&params, &backend, &lwe_ct, &bsk, &ksk, &tgt_params, &lut);
            assert!(gpu == cpu, "GATE FAIL ({name}({bit})): GPU PBS != CPU PBS bit-for-bit");
            assert_eq!(lwe_decrypt(&tgt_params, &tgt_sk, &gpu), f[bit as usize], "{name}({bit}) decrypt");
            println!("gate {name}({bit}): GPU PBS == CPU PBS bit-for-bit, decrypts to {}", f[bit as usize]);
        }
    }

    // Single-request end-to-end PBS wall latency (warm, resident key).
    let lut = lut_identity(1024);
    let lwe_ct = lwe_encrypt_pbs_bit(&in_params, &in_sk, 1, &mut rng);
    let h2d_before = resident_bsk.h2d_bytes();
    let d2h_before = resident_bsk.d2h_bytes();
    let reps = 3;
    let t0 = Instant::now();
    for _ in 0..reps {
        let _ = gpu_programmable_bootstrap_resident(&params, &resident_bsk, &lwe_ct, &ksk, &tgt_params, &lut)
            .expect("gpu pbs");
    }
    let pbs_ms = t0.elapsed().as_secs_f64() * 1e3 / reps as f64;
    println!(
        "end-to-end GPU PBS (resident rotation + CPU extract/key-switch): {pbs_ms:.1} ms/PBS ({:.2} PBS/s) over {reps} reps",
        1e3 / pbs_ms
    );
    println!(
        "bootstrap traffic over {reps} PBS: h2d +{} B, d2h +{} B (per PBS: h2d {} B, d2h {} B)",
        resident_bsk.h2d_bytes() - h2d_before,
        resident_bsk.d2h_bytes() - d2h_before,
        (resident_bsk.h2d_bytes() - h2d_before) / reps,
        (resident_bsk.d2h_bytes() - d2h_before) / reps
    );
    println!("U4R_BENCH_DONE");
}

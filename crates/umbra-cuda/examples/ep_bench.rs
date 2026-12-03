//! U4 step 3 bench + correctness gate: GPU external product vs the
//! CPU reference (`umbra_core::rgsw::external_product`).
//!
//! Gate first: the GPU result must equal the CPU external product
//! BIT-FOR-BIT (exact modular arithmetic) for RGSW(1) and RGSW(X^7)
//! before any timing line is printed. Timing then reports:
//!   * single external product per call (batch of 4*l products),
//!   * batched external products against one shared RGSW (the
//!     coprocessor shape) — amortised us/EP and EP/s,
//!   * the RGSW key bytes moved per external product in each shape.
//!
//! Run on a CUDA machine:
//!   cargo run --release -p umbra-cuda --features cuda --example ep_bench

#[cfg(not(feature = "cuda"))]
fn main() {
    println!("ep_bench requires --features cuda (no device path in this build)");
}

#[cfg(feature = "cuda")]
fn main() {
    use std::time::Instant;
    use umbra_core::ntt::CpuNtt;
    use umbra_core::params::{LatticeParams, RlweParams};
    use umbra_core::rgsw::{constant_poly, monomial};
    use umbra_core::{external_product, rgsw_encrypt, GadgetParams, Rng};
    use umbra_cuda::{gpu_external_product, gpu_external_product_batch};

    let params = RlweParams::new(1024);
    let backend = CpuNtt;
    let gadget = GadgetParams::default();
    let mut rng = Rng::from_seed(0x00DB_1ADE_0000_0005);
    let sk = umbra_core::rlwe::keygen(&params, &mut rng);

    let msg: Vec<u8> = (0..128).map(|_| rng.next_below(2) as u8).collect();
    let ct = umbra_core::rlwe::encrypt(&params, &backend, &sk, &msg, &mut rng);
    let rgsw_one = rgsw_encrypt(&params, &backend, &sk, &constant_poly(&params, 1), &gadget, &mut rng);
    let rgsw_rot = rgsw_encrypt(&params, &backend, &sk, &monomial(&params, 7), &gadget, &mut rng);

    // ---- correctness gate: bit-for-bit vs the CPU external product
    for (name, rg) in [("mu=1", &rgsw_one), ("mu=X^7", &rgsw_rot)] {
        let gpu = gpu_external_product(&params, &ct, rg).expect("gpu external product");
        let cpu = external_product(&params, &backend, &ct, rg);
        assert!(gpu == cpu, "GATE FAIL ({name}): GPU external product != CPU");
        println!("gate {name}: GPU == CPU external product, bit-for-bit");
    }

    // ---- key-traffic accounting
    let key_polys = 4 * gadget.levels(); // 2 rows x 2 components x levels
    let key_bytes_device = key_polys * params.n() * 4;
    println!(
        "RGSW key material: {key_polys} polys = {key_bytes_device} device bytes (u32) per external product (per-call shape re-uploads it; batched shape amortises one upload across the batch)"
    );

    // ---- single-EP timing (one call = one external product)
    let reps = 20;
    let t0 = Instant::now();
    for _ in 0..reps {
        let _ = gpu_external_product(&params, &ct, &rgsw_one).expect("gpu ep");
    }
    let single_us = t0.elapsed().as_secs_f64() * 1e6 / reps as f64;
    println!("single EP per call: {single_us:.1} us/EP ({:.1} EP/s)", 1e6 / single_us);

    // ---- batched EPs against one shared key
    for e in [64usize, 512] {
        let cts: Vec<_> = (0..e)
            .map(|_| umbra_core::rlwe::encrypt(&params, &backend, &sk, &msg, &mut rng))
            .collect();
        // Gate the batch shape too, on the first element.
        let out = gpu_external_product_batch(&params, &cts, &rgsw_one).expect("gpu ep batch");
        let cpu0 = external_product(&params, &backend, &cts[0], &rgsw_one);
        assert!(out[0] == cpu0, "GATE FAIL (batch): element 0 != CPU");
        let reps = 5;
        let t0 = Instant::now();
        for _ in 0..reps {
            let _ = gpu_external_product_batch(&params, &cts, &rgsw_one).expect("gpu ep batch");
        }
        let per_ep = t0.elapsed().as_secs_f64() * 1e6 / (reps * e) as f64;
        println!(
            "batched E={e}: {per_ep:.2} us/EP amortised ({:.0} EP/s), gate element 0 bit-for-bit",
            1e6 / per_ep
        );
    }
    println!("EP_BENCH_DONE");
}

// HERMES-U2: TFHE-rs backend benchmark, shared source for the gpu/ and cpu/
// variant crates. Measured numbers only: every run prints one JSON record and
// runs correctness gates (decrypt-and-compare) before any timing is reported.
// See README.md for runner instructions.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use tfhe::{ClientKey, CompressedServerKey, ConfigBuilder, FheBool, FheUint8, set_server_key};
use tfhe::prelude::*;

const TARGET_OP_SECONDS: f64 = 8.0; // per-op timed-loop budget
const MAX_ITERS: usize = 4000;
const MIN_ITERS: usize = 50;

struct Stats {
    iters: usize,
    mean_us: f64,
    p50_us: f64,
    p95_us: f64,
}

impl Stats {
    fn json(&self) -> String {
        format!(
            "{{\"iters\":{},\"mean_us\":{:.3},\"p50_us\":{:.3},\"p95_us\":{:.3}}}",
            self.iters, self.mean_us, self.p50_us, self.p95_us
        )
    }
}

fn percentile(sorted: &mut [u128], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p / 100.0).round() as usize;
    sorted[idx.min(sorted.len() - 1)] as f64
}

fn measure<T>(n: usize, op: &mut impl FnMut() -> T) -> Stats {
    for _ in 0..3 {
        op(); // warmup (first GPU ops also do lazy device setup)
    }
    let mut ts: Vec<u128> = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        op();
        ts.push(t.elapsed().as_micros());
    }
    ts.sort_unstable();
    let sum: u128 = ts.iter().sum();
    Stats {
        iters: n,
        mean_us: sum as f64 / n as f64,
        p50_us: percentile(&mut ts, 50.0),
        p95_us: percentile(&mut ts, 95.0),
    }
}

fn estimate<T>(op: &mut impl FnMut() -> T) -> usize {
    let mut ts: Vec<u128> = Vec::with_capacity(10);
    for _ in 0..10 {
        let t = Instant::now();
        op();
        ts.push(t.elapsed().as_micros());
    }
    ts.sort_unstable();
    let est = ts[5].max(1) as f64; // median of the estimate samples
    let n = (TARGET_OP_SECONDS * 1e6 / est) as usize;
    n.clamp(MIN_ITERS, MAX_ITERS)
}

fn vram_used_mib() -> Option<u64> {
    let out = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

struct PeakSampler {
    stop: Arc<AtomicBool>,
    peak: Arc<AtomicU64>,
}

impl PeakSampler {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let peak = Arc::new(AtomicU64::new(0));
        let (s2, p2) = (stop.clone(), peak.clone());
        std::thread::spawn(move || loop {
            if s2.load(Ordering::Relaxed) {
                break;
            }
            if let Some(v) = vram_used_mib() {
                p2.fetch_max(v, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        });
        Self { stop, peak }
    }

    fn stop(&self) -> u64 {
        self.stop.store(true, Ordering::Relaxed);
        self.peak.load(Ordering::Relaxed)
    }
}

fn is_gpu() -> bool {
    #[cfg(feature = "gpu")]
    {
        true
    }
    #[cfg(not(feature = "gpu"))]
    {
        false
    }
}

// Parameter ladder for the GPU variant (U2 follow-up, VRAM sweep on RTX 3090).
// UMBRA_EVAL_PARAMS selects a named tfhe 1.8.2 GPU parameter set (all
// 2^-128, multi-bit group-4, t-uniform). The default keeps the shipped U2
// config exactly:
//   "default": ConfigBuilder::default() ==
//              PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_2_CARRY_2_KS_PBS_TUNIFORM_2M128
//              (lwe 920, poly 2048, msg/carry 4/4, algorithmic cost ~100)
//   "m3c3":    PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_3_CARRY_3_KS_PBS_TUNIFORM_2M128
//              (lwe 1040, poly 8192, msg/carry 8/8, algorithmic cost ~810)
//   "m4c4":    PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_4_CARRY_4_KS_PBS_TUNIFORM_2M128
//              (lwe 1160, poly 32768, msg/carry 16/16, algorithmic cost ~7147)
// The CPU variant ignores UMBRA_EVAL_PARAMS.
#[cfg(feature = "gpu")]
fn ladder_params() -> &'static str {
    match std::env::var("UMBRA_EVAL_PARAMS").as_deref() {
        Ok("m3c3") => "m3c3",
        Ok("m4c4") => "m4c4",
        _ => "default",
    }
}

#[cfg(not(feature = "gpu"))]
fn ladder_params() -> &'static str {
    "default"
}

pub fn run() {
    let gpu = is_gpu();

    // Crypto params: ConfigBuilder::default() in both variants (identical
    // params => fair CPU-vs-GPU comparison); the GPU variant adds a dedicated
    // OPRF key, mirroring the upstream GPU quickstart setup. Non-default
    // ladder steps (UMBRA_EVAL_PARAMS) apply to the GPU variant only.
    let ladder = ladder_params();
    let config = if gpu {
        let mut builder = ConfigBuilder::default();
        if ladder == "m3c3" {
            builder = builder.use_custom_parameters(
                tfhe::shortint::parameters::PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_3_CARRY_3_KS_PBS_TUNIFORM_2M128,
            );
        } else if ladder == "m4c4" {
            // tfhe 1.8.2 defines M4C4 (lwe 1160, poly 32768, msg/carry 16/16) in
            // the v1_8 layer but does NOT re-export it as a public alias in
            // shortint::parameters (only M1C1/M2C2/M3C3 are aliased). Reference
            // it by its full public path instead of the absent alias.
            builder = builder.use_custom_parameters(
                tfhe::shortint::parameters::v1_8::multi_bit::tuniform::p_fail_2_minus_128::ks_pbs_gpu::V1_8_PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_4_CARRY_4_KS_PBS_TUNIFORM_2M128,
            );
        }
        builder.use_dedicated_oprf_key(true).build()
    } else {
        ConfigBuilder::default().build()
    };
    let ck = ClientKey::generate(config);
    // Key sizes: bincode wire size (ClientKey / CompressedServerKey both
    // implement serde::Serialize in tfhe 1.8.2).
    let ck_bytes = bincode::serialize(&ck).expect("serialize client key").len();
    let csk = CompressedServerKey::new(&ck);
    let csk_bytes = bincode::serialize(&csk).expect("serialize compressed server key").len();

    let vram_at_start = vram_used_mib();
    // GPU: CudaServerKey (decompressed to device); CPU: ServerKey. The GPU
    // arm is cfg-gated because tfhe's decompress_to_gpu is behind its `gpu`
    // feature, which the cpu variant crate does not enable.
    let gpu_key_vram_delta: Option<u64> = {
        #[cfg(feature = "gpu")]
        {
            let before = vram_used_mib();
            let gk = csk.decompress_to_gpu();
            set_server_key(gk);
            let after = vram_used_mib();
            match (before, after) {
                (Some(b), Some(a)) => Some(a.saturating_sub(b)),
                _ => None,
            }
        }
        #[cfg(not(feature = "gpu"))]
        {
            set_server_key(csk.decompress()); // CPU server key
            None
        }
    };

    // Plaintexts + ciphertexts (encryption is CPU-side in both variants).
    let a = FheBool::encrypt(true, &ck);
    let b = FheBool::encrypt(false, &ck);
    let x = FheUint8::encrypt(27u8, &ck);
    let y = FheUint8::encrypt(3u8, &ck);
    // Ciphertext sizes: in-memory size (no stable serde wire format in 1.8.2).
    let fhebool_bytes = std::mem::size_of_val(&a);
    let fheuint8_bytes = std::mem::size_of_val(&x);

    // ---- correctness gates BEFORE any timing --------------------------------
    // xor(true,false)=true; 27+3=30; 27*3=81.
    let c_xor = a.clone() ^ b.clone();
    let ok_xor = FheDecrypt::<bool>::decrypt(&c_xor, &ck) == true;
    let c_add = x.clone() + y.clone();
    let ok_add = FheDecrypt::<u8>::decrypt(&c_add, &ck) == 30u8;
    let c_mul = x.clone() * y.clone();
    let ok_mul = FheDecrypt::<u8>::decrypt(&c_mul, &ck) == 81u8;
    if !(ok_xor && ok_add && ok_mul) {
        eprintln!(
            "CORRECTNESS FAILED: xor={} add={} mul={}",
            ok_xor, ok_add, ok_mul
        );
        std::process::exit(1);
    }
    drop(c_xor);
    drop(c_add);
    drop(c_mul);

    // ---- timed loops ----------------------------------------------------------
    let mut sampler = if gpu { Some(PeakSampler::start()) } else { None };

    // Timed loops: each iteration operates on clones of the base ciphertexts
    // (operators take operands by value); clone cost is constant and negligible
    // vs. the PBS-backed op being measured.
    let n1 = estimate(&mut || a.clone() ^ b.clone());
    let xor_stats = measure(n1, &mut || a.clone() ^ b.clone());

    let n2 = estimate(&mut || x.clone() + y.clone());
    let add_stats = measure(n2, &mut || x.clone() + y.clone());

    let n3 = estimate(&mut || x.clone() * y.clone());
    let mul_stats = measure(n3, &mut || x.clone() * y.clone());

    let peak = sampler.map(|s| s.stop());

    let variant = if gpu { "gpu" } else { "cpu" };
    let params = if gpu {
        match ladder {
            "m3c3" => "tfhe 1.8.2 PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_3_CARRY_3_KS_PBS_TUNIFORM_2M128 (lwe 1040, poly 8192, msg/carry 8/8) + use_dedicated_oprf_key(true), CudaServerKey on GPU",
            "m4c4" => "tfhe 1.8.2 PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_4_CARRY_4_KS_PBS_TUNIFORM_2M128 (lwe 1160, poly 32768, msg/carry 16/16) + use_dedicated_oprf_key(true), CudaServerKey on GPU",
            _ => "tfhe 1.8.2 ConfigBuilder::default() + use_dedicated_oprf_key(true), CudaServerKey on GPU",
        }
    } else {
        "tfhe 1.8.2 ConfigBuilder::default(), CPU server key"
    };

    let out = format!(
        r#"{{"backend":"tfhe-rs","variant":"{}","tfhe_version":"1.8.2","params":"{}","correctness":"passed","ops":{{"fhebool_xor":{},"fheuint8_add":{},"fheuint8_mul":{}}},"keys":{{"client_key_bytes":{},"compressed_server_key_bytes":{},"gpu_key_vram_delta_mib":{}}},"ciphertexts":{{"fhebool_bytes":{},"fheuint8_bytes":{}}},"vram":{{"used_at_start_mib":{},"peak_used_mib":{}}}}}"#,
        variant,
        params,
        xor_stats.json(),
        add_stats.json(),
        mul_stats.json(),
        ck_bytes,
        csk_bytes,
        gpu_key_vram_delta
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".into()),
        fhebool_bytes,
        fheuint8_bytes,
        vram_at_start
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".into()),
        peak
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".into()),
    );
    println!("{}", out);
}

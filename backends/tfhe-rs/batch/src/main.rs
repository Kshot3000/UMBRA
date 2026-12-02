// U2B: batched-throughput benchmark for FheBool XOR on the GPU backend, plus a CPU
// comparison. Companion to the U2 harness (../common.rs); self-contained on purpose.
//
// Design (documented in docs/evidence/hermes-u2.md §5):
// - ONE GPU key decompression for the entire GPU sweep: CompressedServerKey::
//   decompress_to_specific_gpu with CudaGpuChoice::Custom(CustomMultiGpuIndexes)
//   holding MAX_STREAMS streams on GPU 0. The ~1.47 GB VRAM delta must appear
//   exactly once (resident-key check).
// - "streams" in the stream sweep = concurrently active worker threads sharing the
//   one resident key. Each FheBool op dispatches to the key's CudaStreams; the
//   backend selects a stream per kernel launch. The measured plateau answers
//   "where does throughput stop scaling".
// - Correctness gate before every timed config: every op's result is decrypted and
//   compared against the plaintext XOR (decrypt-and-compare, as in U2).
// - Deterministic plaintexts: SplitMix64 with a per-config seed (logged in JSON).

use std::cmp::Ordering as CmpOrdering;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use tfhe::prelude::*;
use tfhe::{
    set_server_key, ClientKey, CompressedServerKey, ConfigBuilder, CudaGpuChoice, CudaServerKey,
    CustomMultiGpuIndexes, FheBool, GpuIndex,
};

const MAX_STREAMS: usize = 16;
const BATCH_SIZES: [usize; 5] = [1, 32, 128, 512, 2048];
const STREAM_SWEEP_BATCHES: [usize; 2] = [512, 2048];
const STREAM_SWEEP_S: [usize; 4] = [1, 4, 8, 16];
const CPU_BATCHES: [usize; 2] = [512, 2048];
const TARGET_SECONDS: f64 = 8.0; // target wall per timed config (as in U2)
const MAX_BATCHES: usize = 4000;
const MAX_STREAM_BATCHES: usize = 50;
const SEED: u64 = 0x54_42_51_54_5F_42_30_30; // "U2B-BS" tag + date, logged in JSON
const GPU_INDEX: u32 = 0;

// ---------------------------------------------------------------- rng

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn bit(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }
}

fn seed_for(batch: usize, s: usize, phase: u64) -> u64 {
    SEED ^ (batch as u64).wrapping_mul(1_000_003).wrapping_add((s as u64).wrapping_mul(7919)).wrapping_add(phase)
}

// ---------------------------------------------------------------- vram

fn vram_now() -> (u64, u32) {
    let out = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used,utilization.gpu", "--format=csv,noheader,nounits"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            let mut it = s.split(',');
            let m = it.next()?.trim().parse::<u64>().ok()?;
            let u = it.next()?.trim().parse::<u32>().ok()?;
            Some((m, u))
        })
        .unwrap_or((0, 0));
    out
}

struct PeakSampler {
    peak_mib: Arc<AtomicU64>,
    util_max: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
}

impl PeakSampler {
    fn start() -> Self {
        let peak_mib = Arc::new(AtomicU64::new(0));
        let util_max = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let pk = peak_mib.clone();
        let um = util_max.clone();
        let st = stop.clone();
        std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                let (m, u) = vram_now();
                // max, no CAS loop needed for monotonic max at this rate
                if m > pk.load(Ordering::Relaxed) {
                    pk.store(m, Ordering::Relaxed);
                }
                if u > um.load(Ordering::Relaxed) {
                    um.store(u, Ordering::Relaxed);
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        Self {
            peak_mib,
            util_max,
            stop,
        }
    }
    fn stop(self) -> (u64, u32) {
        self.stop.store(true, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(250));
        (self.peak_mib.load(Ordering::Relaxed), self.util_max.load(Ordering::Relaxed))
    }
}

// ---------------------------------------------------------------- helpers

fn make_batch(ck: &ClientKey, n: usize, seed: u64) -> (Vec<FheBool>, Vec<FheBool>, Vec<bool>) {
    let mut rng = Rng(seed);
    let mut a = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    let mut exp = Vec::with_capacity(n);
    for _ in 0..n {
        let x = rng.bit();
        let y = rng.bit();
        a.push(FheBool::encrypt(x, ck));
        b.push(FheBool::encrypt(y, ck));
        exp.push(x ^ y);
    }
    (a, b, exp)
}

fn batch_op(a: &[FheBool], b: &[FheBool]) {
    let mut res = Vec::with_capacity(a.len());
    for i in 0..a.len() {
        res.push(a[i].clone() ^ b[i].clone());
    }
    drop(res);
}

fn timed_batch_op(a: &[FheBool], b: &[FheBool]) -> f64 {
    let t = Instant::now();
    batch_op(a, b);
    t.elapsed().as_micros() as f64
}

fn verify_batch(ck: &ClientKey, a: &[FheBool], b: &[FheBool], exp: &[bool], lo: usize, hi: usize) -> usize {
    let mut res = Vec::with_capacity(hi - lo);
    for i in lo..hi {
        res.push(a[i].clone() ^ b[i].clone());
    }
    let mut bad = 0usize;
    for (r, e) in res.iter().zip(exp[lo..hi].iter()) {
        if FheDecrypt::<bool>::decrypt(r, ck) != *e {
            bad += 1;
        }
    }
    drop(res);
    bad
}

fn fail(msg: &str, json: &str) -> ! {
    eprintln!("[u2b] ERROR: {msg}");
    println!("{json}");
    std::process::exit(1);
}

fn pct(vals: &mut Vec<f64>, p: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|x, y| x.partial_cmp(y).unwrap_or(CmpOrdering::Equal));
    let idx = (p * (vals.len() - 1) as f64).round() as usize;
    vals[idx]
}

fn mean(vals: &[f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.iter().sum::<f64>() / vals.len() as f64
}

fn clamp_us(v: f64, lo: u32, hi: u32) -> usize {
    let n = v.round() as u32;
    n.clamp(lo, hi) as usize
}

// ---------------------------------------------------------------- config runners

struct BatchRec {
    batch: usize,
    gate: bool,
    gate_ops: usize,
    warm_batch_us: f64,
    n_batches: usize,
    batch_us: Vec<f64>,
    wall_s: f64,
    ops_per_sec: f64,
    ms_per_op: f64,
    peak_mib: u64,
    util_max: u32,
}

fn run_single_config(batch: usize, ck: &ClientKey, seed: u64) -> BatchRec {
    eprintln!("[u2b] batch={batch} single-thread: encrypting {batch} ciphertexts");
    let (a, b, exp) = make_batch(ck, batch, seed);
    let sampler = PeakSampler::start();

    let bad = verify_batch(ck, &a, &b, &exp, 0, batch);
    let gate_ok = bad == 0;
    eprintln!(
        "[u2b] batch={batch} single-thread: gate {} ({batch}/{batch} ops verified)",
        if gate_ok { "PASSED" } else { "FAILED" }
    );

    for _ in 0..3 {
        batch_op(&a, &b);
    }
    let warm_batch_us = timed_batch_op(&a, &b);
    let tw = warm_batch_us / 1e6;
    let n_batches = clamp_us(TARGET_SECONDS / tw.max(1e-9), 1, MAX_BATCHES as u32);
    eprintln!(
        "[u2b] batch={batch} single-thread: warm batch {:.3} ms, n_batches={n_batches} (~{} s)",
        tw * 1e3,
        n_batches as f64 * tw
    );

    let mut batch_us = Vec::with_capacity(n_batches);
    let t0 = Instant::now();
    for _ in 0..n_batches {
        batch_us.push(timed_batch_op(&a, &b));
    }
    let wall_s = t0.elapsed().as_secs_f64();
    let (peak_mib, util_max) = sampler.stop();

    let total_ops = (batch * n_batches) as f64;
    BatchRec {
        batch,
        gate: gate_ok,
        gate_ops: batch,
        warm_batch_us,
        n_batches,
        batch_us,
        wall_s,
        ops_per_sec: total_ops / wall_s.max(1e-9),
        ms_per_op: wall_s * 1e3 / total_ops.max(1e-9),
        peak_mib,
        util_max,
    }
}

struct StreamRec {
    batch: usize,
    streams: usize,
    gate: bool,
    gate_ops: usize,
    ops_per_thread: usize,
    warm_slice_us: Vec<f64>,
    n_batches_per_thread: usize,
    total_ops: usize,
    wall_s: f64,
    ops_per_sec: f64,
    ms_per_op: f64,
    batch_us: Vec<f64>,
    peak_mib: u64,
    util_max: u32,
}

fn run_stream_config(key: &CudaServerKey, ck: &ClientKey, batch: usize, s: usize, seed: u64) -> StreamRec {
    let chunk = batch / s;
    eprintln!(
        "[u2b] stream-sweep batch={batch} streams={s}: encrypting {batch} ciphertexts (chunk={chunk})"
    );
    let (a, b, exp) = make_batch(ck, batch, seed);
    let sampler = PeakSampler::start();

    // Phase 1: per-thread gate (decrypt-and-compare) + warm + one timed slice.
    let (gate_ok, warm_slice_us): (bool, Vec<f64>) = std::thread::scope(|sc| {
        // Copy-able slice refs: each move-closure captures a copy of the pointer,
        // never the Vec itself (FheBool Vecs are shared read-only across threads).
        let a_ref: &[FheBool] = &a;
        let b_ref: &[FheBool] = &b;
        let exp_ref: &[bool] = &exp;
        let handles: Vec<_> = (0..s)
            .map(|t| {
                let lo = t * chunk;
                let hi = lo + chunk;
                let k = key.clone();
                sc.spawn(move || -> (bool, f64) {
                    set_server_key(k);
                    let bad = verify_batch(ck, a_ref, b_ref, exp_ref, lo, hi);
                    for _ in 0..3 {
                        batch_op(&a_ref[lo..hi], &b_ref[lo..hi]);
                    }
                    let tw = timed_batch_op(&a_ref[lo..hi], &b_ref[lo..hi]);
                    (bad == 0, tw)
                })
            })
            .collect();
        let mut ok = true;
        let mut ws = Vec::with_capacity(s);
        for h in handles {
            let (o, w) = h.join().expect("worker thread panicked");
            ok &= o;
            ws.push(w);
        }
        (ok, ws)
    });

    if !gate_ok {
        fail(
            "stream-sweep gate failed",
            &format!(
                "{{\"task\":\"u2b-batch-throughput\",\"correctness\":\"failed\",\"phase\":\"stream-sweep\",\"batch\":{batch},\"streams\":{s}}}"
            ),
        );
    }

    let mut ws_sorted = warm_slice_us.clone();
    ws_sorted.sort_by(|x, y| x.partial_cmp(y).unwrap_or(CmpOrdering::Equal));
    let med = ws_sorted[ws_sorted.len() / 2] / 1e6;
    let n_batches = clamp_us(TARGET_SECONDS / med.max(1e-9), 1, MAX_STREAM_BATCHES as u32);
    eprintln!(
        "[u2b] stream-sweep batch={batch} streams={s}: gate PASSED ({batch}/{batch}), median warm slice {:.3} ms, n_batches/thread={n_batches} (~{} s wall)",
        med * 1e3,
        n_batches as f64 * med
    );

    // Phase 2: timed n_batches slice-batches per thread, all threads concurrently.
    let (wall_s, batch_us): (f64, Vec<f64>) = std::thread::scope(|sc| {
        let a_ref: &[FheBool] = &a;
        let b_ref: &[FheBool] = &b;
        let handles: Vec<_> = (0..s)
            .map(|t| {
                let lo = t * chunk;
                let hi = lo + chunk;
                let k = key.clone();
                sc.spawn(move || {
                    set_server_key(k);
                    let mut ds = Vec::with_capacity(n_batches);
                    for _ in 0..n_batches {
                        ds.push(timed_batch_op(&a_ref[lo..hi], &b_ref[lo..hi]));
                    }
                    ds
                })
            })
            .collect();
        let t0 = Instant::now();
        let mut all = Vec::new();
        for h in handles {
            all.extend(h.join().expect("worker thread panicked"));
        }
        (t0.elapsed().as_secs_f64(), all)
    });

    let (peak_mib, util_max) = sampler.stop();
    let total_ops = batch * n_batches;
    StreamRec {
        batch,
        streams: s,
        gate: true,
        gate_ops: batch,
        ops_per_thread: chunk,
        warm_slice_us,
        n_batches_per_thread: n_batches,
        total_ops,
        wall_s,
        ops_per_sec: total_ops as f64 / wall_s.max(1e-9),
        ms_per_op: wall_s * 1e3 / total_ops.max(1) as f64,
        batch_us,
        peak_mib,
        util_max,
    }
}

// ---------------------------------------------------------------- json emission

fn batch_rec_json(r: &BatchRec) -> String {
    let mut bu = r.batch_us.clone();
    let b_mean = mean(&r.batch_us);
    let b_p50 = pct(&mut bu.clone(), 0.5);
    let b_p95 = pct(&mut bu, 0.95);
    format!(
        "{{\"batch\":{},\"gate\":\"{}\",\"gate_ops\":{},\"warm_batch_us\":{:.1},\"n_batches\":{},\"batch_us_mean\":{:.1},\"batch_us_p50\":{:.1},\"batch_us_p95\":{:.1},\"wall_s\":{:.3},\"ops_per_sec\":{:.3},\"ms_per_op\":{:.4},\"peak_mib\":{},\"util_max_pct\":{}}}",
        r.batch,
        if r.gate { "passed" } else { "FAILED" },
        r.gate_ops,
        r.warm_batch_us,
        r.n_batches,
        b_mean,
        b_p50,
        b_p95,
        r.wall_s,
        r.ops_per_sec,
        r.ms_per_op,
        r.peak_mib,
        r.util_max
    )
}

fn stream_rec_json(r: &StreamRec) -> String {
    let mut w = r.warm_slice_us.clone();
    let mut bu = r.batch_us.clone();
    let w_mean = mean(&r.warm_slice_us);
    let b_mean = mean(&r.batch_us);
    let b_p50 = pct(&mut bu.clone(), 0.5);
    let b_p95 = pct(&mut bu, 0.95);
    let _ = pct(&mut w, 0.95); // p95 of per-thread warm slices (kept for completeness)
    format!(
        "{{\"batch\":{},\"streams\":{},\"threads\":{},\"gate\":\"passed\",\"gate_ops\":{},\"ops_per_thread\":{},\"warm_slice_us_mean\":{:.1},\"n_batches_per_thread\":{},\"total_ops\":{},\"wall_s\":{:.3},\"ops_per_sec\":{:.3},\"ms_per_op\":{:.4},\"slice_batch_us_mean\":{:.1},\"slice_batch_us_p50\":{:.1},\"slice_batch_us_p95\":{:.1},\"peak_mib\":{},\"util_max_pct\":{}}}",
        r.batch,
        r.streams,
        r.streams,
        r.gate_ops,
        r.ops_per_thread,
        w_mean,
        r.n_batches_per_thread,
        r.total_ops,
        r.wall_s,
        r.ops_per_sec,
        r.ms_per_op,
        b_mean,
        b_p50,
        b_p95,
        r.peak_mib,
        r.util_max
    )
}

fn cpu_rec_json(r: &BatchRec) -> String {
    let mut bu = r.batch_us.clone();
    let b_mean = mean(&r.batch_us);
    let b_p50 = pct(&mut bu.clone(), 0.5);
    let b_p95 = pct(&mut bu, 0.95);
    format!(
        "{{\"batch\":{},\"gate\":\"{}\",\"gate_ops\":{},\"warm_batch_us\":{:.1},\"n_batches\":{},\"batch_us_mean\":{:.1},\"batch_us_p50\":{:.1},\"batch_us_p95\":{:.1},\"wall_s\":{:.3},\"ops_per_sec\":{:.3},\"ms_per_op\":{:.4}}}",
        r.batch,
        if r.gate { "passed" } else { "FAILED" },
        r.gate_ops,
        r.warm_batch_us,
        r.n_batches,
        b_mean,
        b_p50,
        b_p95,
        r.wall_s,
        r.ops_per_sec,
        r.ms_per_op
    )
}

// ---------------------------------------------------------------- main

fn main() {
    let t_start = Instant::now();
    let (mem_start, util_start) = vram_now();
    eprintln!("[u2b] start: vram_used={mem_start} MiB, gpu_util={util_start}%");
    if util_start > 0 {
        eprintln!("[u2b] WARNING: GPU utilization non-zero at start");
    }

    // ---- GPU key: generated once, decompressed exactly once (resident-key check)
    let cfg_gpu = ConfigBuilder::default().use_dedicated_oprf_key(true).build();
    eprintln!("[u2b] generating GPU ClientKey (ConfigBuilder::default + dedicated opRF)");
    let t = Instant::now();
    let ck = ClientKey::generate(cfg_gpu);
    let ck_bytes = bincode::serialize(&ck).expect("ClientKey serialize").len();
    let csk = CompressedServerKey::new(&ck);
    let csk_bytes = bincode::serialize(&csk).expect("CompressedServerKey serialize").len();
    eprintln!(
        "[u2b] keys ready in {:.1}s (ck={ck_bytes} B, csk={csk_bytes} B)",
        t.elapsed().as_secs_f64()
    );

    let mem_before_key = vram_now().0;
    eprintln!(
        "[u2b] decompressing CudaServerKey: choice=Custom(CustomMultiGpuIndexes x{MAX_STREAMS} on GPU {GPU_INDEX})"
    );
    let t = Instant::now();
    // Note: decompress_to_specific_gpu takes `impl Into<CudaGpuChoice>` by value and
    // returns the key directly (panics on failure; no Result).
    let gpu_key: CudaServerKey = csk
        .decompress_to_specific_gpu(CudaGpuChoice::Custom(CustomMultiGpuIndexes::new(
            vec![GpuIndex::new(GPU_INDEX); MAX_STREAMS],
        )));
    let decompress_s = t.elapsed().as_secs_f64();
    let mem_after_key = vram_now().0;
    let key_delta = mem_after_key.saturating_sub(mem_before_key);
    eprintln!(
        "[u2b] decompressed in {:.1}s; vram {} -> {} MiB (delta {key_delta} MiB)",
        decompress_s, mem_before_key, mem_after_key
    );

    set_server_key(gpu_key.clone());
    eprintln!("[u2b] main thread server key set; starting batch sweep (single thread)");

    // ---- Phase A: batch sweep, single thread
    let mut batch_recs = Vec::new();
    for (i, &b) in BATCH_SIZES.iter().enumerate() {
        let r = run_single_config(b, &ck, seed_for(b, 0, i as u64));
        if !r.gate {
            fail("batch sweep gate failed", &format!("{{\"task\":\"u2b-batch-throughput\",\"correctness\":\"failed\",\"phase\":\"batch-sweep\",\"batch\":{b}}}"));
        }
        batch_recs.push(r);
    }

    // ---- Phase B: stream sweep (1/4/8/16 threads) at batch 512 and 2048
    let mut stream_recs = Vec::new();
    for &b in &STREAM_SWEEP_BATCHES {
        for (j, &s) in STREAM_SWEEP_S.iter().enumerate() {
            let r = run_stream_config(&gpu_key, &ck, b, s, seed_for(b, s, 100 + j as u64));
            stream_recs.push(r);
        }
    }
    let mem_after_gpu_phases = vram_now().0;

    // ---- Phase C: CPU comparison (separate plain config, as in the U2 CPU variant)
    eprintln!("[u2b] generating CPU keys (ConfigBuilder::default, plain)");
    let cfg_cpu = ConfigBuilder::default().build();
    let ck2 = ClientKey::generate(cfg_cpu);
    let csk2 = CompressedServerKey::new(&ck2);
    set_server_key(csk2.decompress());
    let mut cpu_recs = Vec::new();
    for (i, &b) in CPU_BATCHES.iter().enumerate() {
        let r = run_single_config(b, &ck2, seed_for(b, 0, 200 + i as u64));
        if !r.gate {
            fail("cpu comparison gate failed", &format!("{{\"task\":\"u2b-batch-throughput\",\"correctness\":\"failed\",\"phase\":\"cpu-comparison\",\"batch\":{b}}}"));
        }
        cpu_recs.push(r);
    }

    let mem_end = vram_now().0;
    let elapsed = t_start.elapsed().as_secs_f64();

    // Resident-key check: the key delta must appear exactly once — vram at the end
    // (GPU key still resident in the main-thread local + our local Arc) must stay at
    // the post-decompress level, not double it.
    let resident_ok = (mem_end.saturating_sub(mem_after_key)) < 128;
    eprintln!(
        "[u2b] vram end={mem_end} MiB (post-decompress {mem_after_key} MiB, after-gpu-phases {mem_after_gpu_phases} MiB); resident check: {}",
        if resident_ok { "OK (single 1x decompress)" } else { "SUSPECT" }
    );

    let batch_json = batch_recs.iter().map(batch_rec_json).collect::<Vec<_>>().join(",");
    let stream_json = stream_recs.iter().map(stream_rec_json).collect::<Vec<_>>().join(",");
    let cpu_json = cpu_recs.iter().map(cpu_rec_json).collect::<Vec<_>>().join(",");
    let peak_all = batch_recs
        .iter()
        .map(|r| r.peak_mib)
        .chain(stream_recs.iter().map(|r| r.peak_mib))
        .max()
        .unwrap_or(0);

    let json = format!(
        "{{\"task\":\"u2b-batch-throughput\",\"variant\":\"gpu+cpu\",\"tfhe_version\":\"1.8.2\",\"correctness\":\"passed\",\"params_gpu\":\"tfhe 1.8.2 ConfigBuilder::default() + use_dedicated_oprf_key(true); CudaServerKey on GPU {GPU_INDEX} built with {MAX_STREAMS} streams via CudaGpuChoice::Custom(CustomMultiGpuIndexes) — ONE decompress for the whole GPU sweep (resident key); batch sweep = single thread; stream sweep = S concurrent worker threads sharing the one resident key\",\"params_cpu\":\"tfhe 1.8.2 ConfigBuilder::default(), CPU CompressedServerKey::decompress, single thread\",\"key\":{{\"client_key_bytes\":{ck_bytes},\"compressed_server_key_bytes\":{csk_bytes},\"decompress_streams\":{MAX_STREAMS},\"decompress_gpu\":{GPU_INDEX},\"decompress_choice\":\"CustomMultiGpuIndexes\",\"decompress_seconds\":{decompress_s:.3},\"gpu_key_vram_delta_mib\":{key_delta}}},\"batch_sweep_single_thread\":[{batch_json}],\"stream_sweep\":[{stream_json}],\"cpu_comparison\":[{cpu_json}],\"vram\":{{\"used_at_start_mib\":{mem_start},\"util_at_start_pct\":{util_start},\"before_decompress_mib\":{mem_before_key},\"after_decompress_mib\":{mem_after_key},\"after_gpu_phases_mib\":{mem_after_gpu_phases},\"peak_used_mib\":{peak_all},\"used_at_end_mib\":{mem_end},\"resident_check\":\"{}\"}},\"seed\":\"0x{SEED:x}\",\"seed_rule\":\"SEED ^ batch*1000003 ^ streams*7919 ^ phase_id\",\"elapsed_s\":{elapsed:.1}}}",
        if resident_ok { "passed" } else { "SUSPECT" }
    );
    println!("{json}");
    eprintln!("[u2b] done in {elapsed:.1}s");
}

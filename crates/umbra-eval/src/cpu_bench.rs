//! HERMES-U2 CPU baseline micro-bench for umbra-core NTT primitives.
//!
//! Every GPU backend number in the U2 benchmark record is paired against the
//! numbers this binary produces on the same machine. Single-threaded, release,
//! deterministic (seeded inputs), no rayon.
//!
//! Workloads (per N in {1024, 2048, 4096}):
//!   fwd  — ntt_forward over R_q = Z_q[X]/(X^N+1), q = 998244353 (standard)
//!   inv  — ntt_inverse (exact inverse of fwd, verified by roundtrip)
//!   mul  — mul_ntt_negacyclic (2 fwd + pointwise + 1 inv + negacyclic twist);
//!          this is the primitive the U3 fused GPU kernel will replace.
//!
//! Correctness gates (run before any timing; a failure aborts with non-zero):
//!   1. fwd -> inv roundtrip restores the input, for every N.
//!   2. mul_ntt_negacyclic == mul_naive_negacyclic coefficient-wise, for every N.

use std::time::Instant;

use umbra_core::ntt::{mul_ntt_negacyclic, ntt_forward, ntt_inverse};
use umbra_core::params::RlweParams;
use umbra_core::poly::{mul_naive_negacyclic, Poly};
use umbra_core::rng::Rng;

const SEED: u64 = 0x5542_4d52_4100_5f55; // "UMBRA__U2"
const NS_PER_US: f64 = 1e-3;

struct BenchArgs {
    ns: Vec<usize>,
    iters: usize,
    json_out: Option<String>,
}

fn parse_args() -> BenchArgs {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ns = vec![1024usize, 2048, 4096];
    let mut iters = 0;
    let mut json_out = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--n" => {
                i += 1;
                ns = args[i]
                    .split(',')
                    .map(|s| s.parse().expect("bad --n value"))
                    .collect();
            }
            "--iters" => {
                i += 1;
                iters = args[i].parse().expect("bad --iters value");
            }
            "--json" => {
                i += 1;
                json_out = Some(args[i].clone());
            }
            other => {
                eprintln!("unknown arg: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    BenchArgs { ns, iters, json_out }
}

fn percentile(sorted: &mut [u64], p: f64) -> u64 {
    assert!(sorted.len() > 1 && (0.0..=1.0).contains(&p));
    let rank = (p * (sorted.len() - 1) as f64).round() as usize;
    sorted[rank]
}

struct SampleSet {
    ns: Vec<u64>,
}

impl SampleSet {
    fn new() -> Self {
        Self { ns: Vec::new() }
    }
    fn record(&mut self, t: std::time::Duration) {
        self.ns.push(t.as_nanos() as u64);
    }
    fn stats(&self) -> (u64, u64, u64, usize) {
        let mut s = self.ns.clone();
        s.sort_unstable();
        let mean = s.iter().sum::<u64>() / s.len() as u64;
        let p50 = percentile(&mut s, 0.50);
        let p95 = percentile(&mut s, 0.95);
        (mean, p50, p95, s.len())
    }
}

fn run_workload(
    name: &str,
    n: usize,
    iters: usize,
    mut f: impl FnMut(),
) -> (u64, u64, u64, usize) {
    // Warmup (also keeps branch predictors/cache warm; excluded from stats).
    for _ in 0..50 {
        f();
    }
    let mut samples = SampleSet::new();
    for _ in 0..iters {
        let t0 = Instant::now();
        f();
        samples.record(t0.elapsed());
    }
    let (mean_ns, p50_ns, p95_ns, count) = samples.stats();
    println!(
        "  {name:<4} N={n:<5} mean={:.3} us  p50={:.3} us  p95={:.3} us  (iters={count})",
        mean_ns as f64 * NS_PER_US,
        p50_ns as f64 * NS_PER_US,
        p95_ns as f64 * NS_PER_US,
    );
    (mean_ns, p50_ns, p95_ns, count)
}

fn main() {
    let args = parse_args();

    let mut out = String::new();
    let mut json_rows: Vec<String> = Vec::new();

    for &n in &args.ns {
        let params = RlweParams::new(n);
        let iters = if args.iters > 0 {
            args.iters
        } else {
            (2_000_000 / n).max(200)
        };

        // Deterministic inputs.
        let mut rng = Rng::from_seed(SEED ^ n as u64);
        let base: Vec<u64> = (0..n).map(|_| rng.next_u64() % params.q()).collect();
        let a = Poly::new(base.clone(), params.q());
        let b = Poly::new(base.iter().map(|c| (c * 7 + 13) % params.q()).collect(), params.q());

        // --- correctness gates (before any timing) ---
        {
            let mut rt = base.clone();
            ntt_forward(&mut rt, &params);
            ntt_inverse(&mut rt, &params);
            assert_eq!(rt, base, "fwd->inv roundtrip failed at N={n}");
        }
        {
            let got = mul_ntt_negacyclic(&params, &a, &b);
            let want = mul_naive_negacyclic(&a, &b);
            assert_eq!(
                got.as_slice(),
                want.as_slice(),
                "mul_ntt_negacyclic != naive oracle at N={n}"
            );
        }

        out.push_str(&format!("\nN = {n}  (q = {}, primitive root = {}, iters = {iters})\n", params.q(), params.primitive_root()));
        out.push_str("  ---- umbra-core CPU reference (single-threaded, release) ----\n");

        // --- timing ---
        let mut work = base.clone();
        let fwd = run_workload("fwd", n, iters, || {
            work.copy_from_slice(&base);
            ntt_forward(&mut work, &params);
        });
        // inv operates on a fixed pre-transformed input (computed once,
        // outside the timed region); the per-iteration copy is ~8N bytes,
        // negligible against the O(N log N) transform it precedes.
        let mut tfwd = base.clone();
        ntt_forward(&mut tfwd, &params);
        let inv = run_workload("inv", n, iters, || {
            work.copy_from_slice(&tfwd);
            ntt_inverse(&mut work, &params);
        });
        let mul = run_workload("mul", n, iters, || {
            let _ = mul_ntt_negacyclic(&params, &a, &b);
        });

        // Correctness gates passed (printed once per N).
        out.push_str("  correctness: fwd->inv roundtrip OK; mul == naive oracle OK\n");

        json_rows.push(format!(
            "    {{\"n\": {n}, \"q\": {q}, \"iters\": {iters}, \
             \"fwd_mean_ns\": {fm}, \"fwd_p50_ns\": {f5}, \"fwd_p95_ns\": {f9}, \
             \"inv_mean_ns\": {im}, \"inv_p50_ns\": {i5}, \"inv_p95_ns\": {i9}, \
             \"mul_mean_ns\": {mm}, \"mul_p50_ns\": {m5}, \"mul_p95_ns\": {m9}}}",
            q = params.q(),
            iters = iters,
            fm = fwd.0, f5 = fwd.1, f9 = fwd.2,
            im = inv.0, i5 = inv.1, i9 = inv.2,
            mm = mul.0, m5 = mul.1, m9 = mul.2,
        ));
    }

    let json = format!(
        "{{\n  \"harness\": \"umbra-eval/umbra-cpu-bench\",\n  \"crate\": \"umbra-core\", \
         \"crate_version\": \"0.1.0\",\n  \"arch\": \"{}\", \"os\": \"{}\",\n  \"workload\": \
         \"ntt fwd/inv + negacyclic mul (q=998244353, primitive root 3)\", \
         \"single_threaded\": true, \"correctness\": \"fwd-inv roundtrip + naive mul oracle, \
         per N, before timing\",\n  \"rows\": [\n{}\n  ]\n}}\n",
        std::env::consts::ARCH,
        std::env::consts::OS,
        json_rows.join(",\n"),
    );

    print!("{out}");
    println!("\nCPU baseline complete (all correctness gates passed).");

    if let Some(path) = &args.json_out {
        std::fs::write(path, &json).expect("write json");
        println!("json written: {path}");
    } else {
        println!("{json}");
    }
}

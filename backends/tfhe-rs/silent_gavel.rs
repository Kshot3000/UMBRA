//! Offline Silent Gavel workload for the locked CPU and CUDA TFHE-rs builds.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tfhe::prelude::*;
use tfhe::shortint::parameters::v1_8::V1_8_PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_2_CARRY_2_KS_PBS_TUNIFORM_2M128;
use tfhe::{set_server_key, ClientKey, CompressedServerKey, ConfigBuilder, FheUint64};

#[cfg(not(feature = "gpu"))]
use tfhe::ServerKey as EvaluationKey;
#[cfg(feature = "gpu")]
use tfhe::{CudaServerKey as EvaluationKey, Device, GpuIndex};

const SLOTS: usize = 8;
const SLOT_BITS: u32 = 3;
const MAX_WORKERS: usize = 32;
const MAX_JOBS: usize = 256;

struct Auction {
    // Zero represents an empty or unopened slot. Admitted bids are positive.
    bids: [u32; SLOTS],
    reserve: u32,
    winner: Option<(usize, u32)>,
}

const FIXTURES: [Auction; 6] = [
    Auction {
        bids: [76, 92, 0, 0, 0, 0, 0, 0],
        reserve: 70,
        winner: Some((1, 92)),
    },
    Auction {
        bids: [75, 0, 92, 0, 0, 92, 0, 0],
        reserve: 92,
        winner: Some((2, 92)),
    },
    Auction {
        bids: [70, 0, 91, 0, 0, 90, 0, 0],
        reserve: 92,
        winner: None,
    },
    Auction {
        bids: [0; SLOTS],
        reserve: 0,
        winner: None,
    },
    Auction {
        bids: [7, 12, 40, 42, 12, 77, 25, u32::MAX],
        reserve: u32::MAX,
        winner: Some((7, u32::MAX)),
    },
    Auction {
        bids: [1, 0, 0, 0, 0, 0, 0, 0],
        reserve: 0,
        winner: Some((0, 1)),
    },
];

struct EncryptedAuction {
    bids: [FheUint64; SLOTS],
    threshold: FheUint64,
    no_winner: FheUint64,
}

impl EncryptedAuction {
    fn encrypt(auction: &Auction, client_key: &ClientKey) -> Self {
        let bids = std::array::from_fn(|slot| {
            let amount = u64::from(auction.bids[slot]);
            // One encrypted comparison compares amount first and then prefers
            // the earlier accepted slot. Zero ranks below every admitted bid.
            let priority = (SLOTS - 1 - slot) as u64;
            let score = if amount == 0 {
                0
            } else {
                (amount << SLOT_BITS) | priority
            };
            FheUint64::encrypt(score, client_key)
        });
        // An empty auction still has no winner when its reserve is zero.
        let threshold = u64::from(auction.reserve.max(1)) << SLOT_BITS;
        Self {
            bids,
            threshold: FheUint64::encrypt(threshold, client_key),
            no_winner: FheUint64::encrypt(0u64, client_key),
        }
    }

    fn evaluate(&self) -> FheUint64 {
        let [a, b, c, d, e, f, g, h] = &self.bids;
        let left = a.max(b).max(&c.max(d));
        let right = e.max(f).max(&g.max(h));
        let best = left.max(&right);
        best.ge(&self.threshold)
            .if_then_else(&best, &self.no_winner)
    }
}

struct Completed {
    index: usize,
    output: FheUint64,
    service_time: Duration,
}

fn evaluate_batch(
    jobs: &[EncryptedAuction],
    workers: usize,
    key: &EvaluationKey,
) -> Vec<Completed> {
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    // TFHE-rs 1.8.2 clones share the key via Arc. On CUDA,
                    // cloning also creates a separate stream for this worker.
                    set_server_key(key.clone());
                    let mut completed = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(index) else {
                            break;
                        };
                        let start = Instant::now();
                        let output = job.evaluate();
                        #[cfg(feature = "gpu")]
                        let output = {
                            assert_eq!(output.current_device(), Device::CudaGpu);
                            // Count a completed job after copying the encrypted
                            // result back. into_raw_parts brings it to the CPU.
                            let (ciphertext, id, tag, metadata) = output.into_raw_parts();
                            FheUint64::from_raw_parts(ciphertext, id, tag, metadata)
                        };
                        completed.push(Completed {
                            index,
                            output,
                            service_time: start.elapsed(),
                        });
                    }
                    completed
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("evaluation worker failed"))
            .collect()
    })
}

fn verify(results: &[Completed], expected_jobs: usize, client_key: &ClientKey) {
    assert_eq!(results.len(), expected_jobs, "completed job count");
    for result in results {
        let score: u64 = result.output.decrypt(client_key);
        let actual = (score != 0).then(|| {
            let priority = score as usize & (SLOTS - 1);
            (SLOTS - 1 - priority, score >> SLOT_BITS)
        });
        let expected = FIXTURES[result.index % FIXTURES.len()]
            .winner
            .map(|(slot, amount)| (slot, u64::from(amount)));
        assert_eq!(actual, expected, "auction {} correctness", result.index);
    }
}

#[cfg(feature = "gpu")]
fn evaluation_key(compressed_key: &CompressedServerKey) -> EvaluationKey {
    compressed_key.decompress_to_specific_gpu(GpuIndex::new(0))
}

#[cfg(not(feature = "gpu"))]
fn evaluation_key(compressed_key: &CompressedServerKey) -> EvaluationKey {
    compressed_key.decompress()
}

fn stage_inputs(
    auctions: &mut [EncryptedAuction],
    key: &EvaluationKey,
    resident_inputs: bool,
) -> Duration {
    #[cfg(feature = "gpu")]
    if resident_inputs {
        let start = Instant::now();
        set_server_key(key.clone());
        for auction in auctions {
            for input in auction
                .bids
                .iter_mut()
                .chain([&mut auction.threshold, &mut auction.no_winner])
            {
                input.move_to_device(Device::CudaGpu);
                assert_eq!(input.current_device(), Device::CudaGpu);
            }
        }
        tfhe::unset_server_key();
        return start.elapsed();
    }
    #[cfg(not(feature = "gpu"))]
    let _ = (auctions, key, resident_inputs);
    Duration::ZERO
}

fn unix_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock precedes Unix epoch")
        .as_nanos()
}

fn percentile_ms(sorted: &[Duration], percent: usize) -> f64 {
    sorted[(sorted.len() * percent).div_ceil(100) - 1].as_secs_f64() * 1000.0
}

fn run(workers: usize, count: usize, resident_inputs: bool) {
    let config = ConfigBuilder::with_custom_parameters(
        V1_8_PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_2_CARRY_2_KS_PBS_TUNIFORM_2M128,
    )
    .build();
    let client_key = ClientKey::generate(config);
    let key = evaluation_key(&CompressedServerKey::new(&client_key));
    let mut fixtures: Vec<_> = FIXTURES
        .iter()
        .map(|auction| EncryptedAuction::encrypt(auction, &client_key))
        .collect();
    stage_inputs(&mut fixtures, &key, resident_inputs);
    let checked = evaluate_batch(&fixtures, workers.min(fixtures.len()), &key);
    verify(&checked, fixtures.len(), &client_key);
    drop(checked);
    drop(fixtures);

    let mut jobs: Vec<_> = FIXTURES
        .iter()
        .cycle()
        .take(count)
        .map(|auction| EncryptedAuction::encrypt(auction, &client_key))
        .collect();
    let staging_started_ns = unix_ns();
    let staging = stage_inputs(&mut jobs, &key, resident_inputs);
    let started_ns = unix_ns();
    let start = Instant::now();
    let completed = evaluate_batch(&jobs, workers, &key);
    let elapsed = start.elapsed();
    let ended_ns = unix_ns();
    verify(&completed, count, &client_key);

    let mut durations: Vec<_> = completed.iter().map(|job| job.service_time).collect();
    durations.sort_unstable();
    let backend = if cfg!(feature = "gpu") { "gpu" } else { "cpu" };
    let placement = if resident_inputs { "resident" } else { "host" };
    let seconds = elapsed.as_secs_f64();
    println!(
        concat!(
            r#"{{"workload":"silent-gavel-v1","backend":"{}","tfhe":"1.8.2","#,
            r#""parameters":"V1_8_PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_2_CARRY_2_KS_PBS_TUNIFORM_2M128","#,
            r#""correctness":"passed","workers":{},"jobs":{},"input_placement":"{}","#,
            r#""input_staging_seconds":{:.6},"elapsed_seconds":{:.6},"#,
            r#""jobs_per_second":{:.6},"jobs_per_second_including_staging":{:.6},"#,
            r#""service_p50_ms":{:.3},"service_p95_ms":{:.3},"#,
            r#""staging_started_unix_ns":{},"started_unix_ns":{},"ended_unix_ns":{}}}"#,
        ),
        backend,
        workers,
        count,
        placement,
        staging.as_secs_f64(),
        seconds,
        count as f64 / seconds,
        count as f64 / (elapsed + staging).as_secs_f64(),
        percentile_ms(&durations, 50),
        percentile_ms(&durations, 95),
        staging_started_ns,
        started_ns,
        ended_ns,
    );
}

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (counts, resident_inputs) = match args.split_last() {
        Some((flag, counts)) if flag == "--resident-inputs" => (counts, true),
        _ => (args.as_slice(), false),
    };
    if resident_inputs && !cfg!(feature = "gpu") {
        eprintln!("--resident-inputs requires the CUDA build");
        return std::process::ExitCode::from(2);
    }
    if let [workers, jobs] = counts {
        if let (Ok(workers), Ok(jobs)) = (workers.parse::<usize>(), jobs.parse::<usize>()) {
            if (1..=MAX_WORKERS).contains(&workers) && (workers..=MAX_JOBS).contains(&jobs) {
                run(workers, jobs, resident_inputs);
                return std::process::ExitCode::SUCCESS;
            }
        }
    }
    eprintln!(
        "Usage: umbra-silent-gavel <workers: 1..={MAX_WORKERS}> <jobs: workers..={MAX_JOBS}> [--resident-inputs]"
    );
    std::process::ExitCode::from(2)
}

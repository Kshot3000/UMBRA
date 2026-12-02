# PR #3 acceptance — Silent Gavel concurrent-auction GPU benchmark

Acceptance run for the benchmark in PR #3 (`sol/silent-gavel-gpu-benchmark`,
commit `d594ad72da50d07f8b0ddfd838c45fc0bb7cb21f`): each worker runs complete
Silent Gavel auctions (winning slot + price over 8 encrypted bids plus an
encrypted reserve) on its own CUDA stream against one resident TFHE-rs
evaluation key. TFHE-rs 1.8.2, parameters
`V1_8_PARAM_GPU_MULTI_BIT_GROUP_4_MESSAGE_2_CARRY_2_KS_PBS_TUNIFORM_2M128`.

**Verdict: accepted.** Every record in both run sets reports
`correctness: "passed"` — the GPU and CPU runners agree on the auction
outcomes at every worker count measured.

## Machine

| Item | Value |
|---|---|
| Host | alien — Intel i9-11900KF (16 logical CPUs), 128 GB RAM, Windows 11 |
| GPUs | 2× NVIDIA GeForce RTX 3090, 24,576 MiB each; benchmark runs on GPU 0 (single-card baseline, comparable to U2/U2B) |
| Driver | 621.47 |
| Bench environment | WSL2 distro `octanode` (Ubuntu 24.04, kernel 6.18.58.1-microsoft-standard-WSL2), CUDA 13.0.88, rustc 1.100.1 |
| Run date | 2026-12-02 |

## Run sets and conditions — read this before comparing rows

Two partial sets exist because the seat changed mid-run (Kyle's order,
2026-12-02: Hermes off, Muse takes over the hardware seat):

- **Completion set (acceptance basis)** — run by Muse over SSH with Hermes'
  LLM server **off**: the full machine was available
  (`free_vram_before_run_mib` ≈ 23,580 of 24,576). Files:
  `runs/claude-alien-20261202-gpu.jsonl`, `runs/claude-alien-20261202-resident.jsonl`,
  `runs/claude-alien-20261202-cpu.jsonl`.
- **Partial set** — run by Hermes earlier the same day with her LLM server
  **resident, split across both cards**, and her session live on the same
  machine (`free_vram_before_run_mib` ≈ 12,457). Her GPU worker sweep was cut
  off before it produced records; what survives is a 2-point smoke, the
  resident-inputs run at 8 workers, and the CPU row at 1 worker. Files:
  `runs/hermes-alien-20261202-smoke.jsonl`, `runs/hermes-alien-20261202-resident.jsonl`,
  `runs/hermes-alien-20261202-cpu.jsonl`.

Her GPU rows read ~4.5× slower than the quiet-machine rows at the same
worker count. The records do not isolate the cause (the shared card also
carried her resident server), so the two sets are reported separately and
never blended; the acceptance conclusion rests on the completion set. Her
set independently demonstrates the benchmark completes correctly with the
server resident.

## Completion set — GPU, host inputs, 96 jobs per row

| Workers | Auctions/s | Service p50 (ms) | Service p95 (ms) | Peak VRAM (MiB) | GPU active median | Power median (W) |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 0.983 | 1,021 | 1,063 | 2,481 | 96% | 234.8 |
| 2 | 1.399 | 1,423 | 1,497 | 2,396 | 100% | 242.3 |
| 4 | 1.675 | 2,382 | 2,495 | 2,382 | 100% | 241.9 |
| 8 | **1.776** | 4,528 | 4,629 | 3,152 | 100% | 239.0 |
| 16 | 1.719 | 9,063 | 11,172 | 4,688 | 100% | 237.9 |

Throughput saturates at **8 workers**; 16 workers only adds queueing
latency. One worker already keeps the card at 96% active — the auction
workload (8 bids + reserve per job) is far heavier per job than U2B's
single-XOR ops, so auctions/s here is not comparable to U2B ops/s.

## Completion set — resident inputs vs host inputs at 8 workers

| Placement | Auctions/s | Auctions/s incl. staging | Staging (s) | Service p50 (ms) | Peak VRAM (MiB) |
|---|---:|---:|---:|---:|---:|
| Host | 1.776 | 1.776 | 0 | 4,528 | 3,152 |
| Resident | 1.774 | 1.765 | 0.26 | 4,495 | 3,632 |

No measurable difference at this scale: staging the encrypted inputs in
VRAM costs 0.26 s once and does not change throughput. Host-side input
transfer is not the bottleneck for this workload.

## Completion set — CPU paired baseline, 24 jobs per row

| Workers | Auctions/s | Service p50 (ms) | Service p95 (ms) |
|---:|---:|---:|---:|
| 1 | 0.0915 | 10,870 | 11,195 |
| 2 | 0.0879 | 22,504 | 25,015 |
| 4 | 0.0872 | 45,640 | 49,234 |

The CPU runner does not scale with workers in this harness — throughput is
flat while per-job latency grows with worker count. Against the best CPU
row (0.0915 auctions/s), the GPU at 8 workers is **19.4×**.

## Partial set (Hermes, server resident split) — surviving records

| Run | Workers | Jobs | Auctions/s | Service p50 (ms) | Notes |
|---|---:|---:|---:|---:|---|
| GPU smoke, host | 1 | 6 | 0.278 | 3,582 | correctness passed |
| GPU smoke, host | 2 | 6 | 0.382 | 5,252 | correctness passed |
| GPU resident | 8 | 96 | 0.393 (0.392 incl. staging) | 21,154 | peak VRAM 14,782 MiB incl. resident server footprint; power median 192 W |
| CPU host | 1 | 24 | 0.0803 | 12,460 | correctness passed |

## Notes

- Harness quirk found during the takeover: the bench collects machine info
  with a 5-second `rustc --version` probe; on a cold WSL start that probe
  can time out and fail the run before any benchmarking happens. Warm the
  toolchain (or start the distro) before launching.
- WSL operational note: the distro stops when the last session disconnects,
  killing detached jobs. Long runs on this machine must hold a session open
  (or run under a Windows-side supervisor) — the completion set was run in
  the foreground of a held-open SSH session for this reason.

# DUAL-1 — Dual-GPU concurrent Silent Gavel (issue #19, item 1)

Closes the last open item of issue #19. Items 2–4 of #19 were already
delivered by U4R (PR #24) and U6 (PR #22) and are not re-claimed here.

Machine: **alien, 2× RTX 3090, server off (full machine)** — i9-11900KF,
128 GB, WSL2 distro `octanode`, CUDA 13.0, rustc 1.100.1. Code: UMBRA
main `a152aa5`, clean tree (`tracked_changes: false` in every record).
Runner: `backends/tfhe-rs/bench-silent-gavel.py`, host inputs, each
process generating its own disposable benchmark key, pinned to its card
by GPU UUID via the runner's wrapper.

GPU mapping (nvidia-smi, this run):

| Index | UUID | Card |
|---|---|---|
| 0 | `GPU-3974465b-930c-19e9-0e17-e1b28422fde2` | NVIDIA GeForce RTX 3090, 24,576 MiB |
| 1 | `GPU-7e8a2785-d615-a3d8-231b-a0e91c68ec80` | NVIDIA GeForce RTX 3090, 24,576 MiB |

## Counting and clock rules (binding, per the owner's correction on #19)

- A pair counts only when both runs succeed and all 192 outputs verify.
  Every record below carries `correctness: "passed"` (the Rust runner
  asserts each auction's result against the CPU-expected winner/bid
  before emitting a record). **All 14 records passed; no failures.**
- One shared clock for every layout: rates are checked jobs divided by
  the union Unix window (earliest `started_unix_ns` to latest
  `ended_unix_ns`), for solo runs exactly as for dual pairs. Per-process
  monotonic rates (`jobs_per_second` in the raw JSONL) are retained and
  quoted alongside.
- Clock drift: each record's Unix window ran **+4.7 % to +11.2 %**
  longer than its monotonic elapsed time (solo: +7.8 % to +9.0 %). This
  is the same effect the owner measured on the historical record
  (+6.1 %); it is why no figure here mixes clocks.

Raw records: `docs/evidence/runs/dual1-alien-20261203-gpu.jsonl`
(14 records, in run order). Alien run directory:
`/root/dual1-runs-20261203-1048` (driver log
`/root/dual1-driver-20261203-1048.log`, run under the alien run lock,
2026-12-03T10:48–11:09Z).

## Solo baselines (re-measured, 192 jobs per setting)

| Card | Workers | Shared-clock auctions/s | Monotonic auctions/s | p50 (ms) | p95 (ms) | Peak VRAM (MiB) | Power median (W) |
|---|---|---:|---:|---:|---:|---:|---:|
| GPU 0 | 4 | 1.627 | 1.766 | 2,259 | 2,333 | 2,432 | 244.0 |
| GPU 0 | 8 | 1.728 | 1.883 | 4,240 | 4,450 | 3,327 | 244.4 |
| GPU 1 | 4 | 1.704 | 1.837 | 2,183 | 2,233 | 1,602 | 243.9 |
| GPU 1 | 8 | 1.784 | 1.932 | 4,133 | 4,159 | 2,372 | 244.4 |

GPU 1 is the faster solo card at both worker counts. Solo sums
(shared-clock): 4 workers 3.331/s, 8 workers 3.513/s.

## Concurrent runs (96 independently encrypted auctions per card)

| Setting | Rep | Combined shared-clock auctions/s | Window (s) | Start skew (s) | Eval-window overlap | GPU 0 p95 (ms) / peak VRAM (MiB) / power med (W) | GPU 1 p95 (ms) / peak VRAM (MiB) / power med (W) |
|---|---|---:|---:|---:|---:|---|---|
| 4+4 | r1 | **2.955** | 64.97 | 0.16 | 58.46 s (90.0 %) | 2,830 / 2,403 / 220.9 | 2,224 / 1,602 / 243.8 |
| 4+4 | r2 | 2.428 | 79.07 | 0.83 | 57.50 s (72.7 %) | 3,352 / 2,432 / 197.0 | 2,215 / 1,602 / 243.9 |
| 4+4 | r3 | 2.321 | 82.73 | 1.34 | 54.43 s (65.8 %) | 3,673 / 2,403 / 193.5 | 2,253 / 1,602 / 243.9 |
| 4+4 | r4 | 2.292 | 83.76 | 1.43 | 56.19 s (67.1 %) | 3,685 / 2,526 / 194.9 | 2,409 / 1,602 / 243.9 |
| 8+8 | r1 | 2.327 | 82.53 | 0.71 | 51.30 s (62.2 %) | 7,060 / 3,173 / 191.5 | 4,151 / 2,372 / 244.3 |

Per-card monotonic rates in the dual runs — GPU 0: 1.619, 1.327, 1.249,
1.221 (4w reps r1–r4), 1.261 (8w). GPU 1: 1.807, 1.830, 1.810, 1.747
(4w reps), 1.951 (8w).

### Derived (all from the shared-clock figures above)

- **Best concurrent setting is 4+4 workers.** Best pair (r1): 2.955/s —
  speedup **1.73×** over the faster solo card at 4 workers (1.704/s);
  scaling efficiency 2.955 / 3.331 = **88.7 %**.
- 4+4 across all four pairs: mean **2.499/s** — speedup 1.47× over the
  faster solo card; scaling efficiency **75.0 %**.
- 8+8: 2.327/s — speedup 1.30× over the faster solo card at 8 workers
  (1.784/s); scaling efficiency 2.327 / 3.513 = **66.2 %**. As on one
  card, 8 workers buys little throughput and roughly doubles p95
  service time; on two cards it is worse than 4+4 outright.

### Honest caveat — GPU 0 fades across repeats

GPU 1 held its solo pace in every concurrent rep (monotonic
1.75–1.83/s at 4w vs 1.837 solo). GPU 0 did not: its monotonic rate fell
rep over rep (1.619 → 1.327 → 1.249 → 1.221) and its median power draw
fell with it (≈221 W → ≈195 W, vs ≈244 W solo and GPU 1's steady
≈244 W). The combined rate therefore degrades from 2.955/s (r1) toward
≈2.30/s by r4. The cause was not isolated in this run (thermal/power
behaviour of card 0 under sustained dual load is the obvious suspect;
card 0 also carries the desktop display, ≈800 MiB resident at idle vs
≈19 MiB on card 1). The headline dual figure is the **r1–r4 range
2.29–2.96/s at 4+4**, not the r1 number alone.

## Historical dual-card NTT logs (issue #19, item 6 — now filed)

The dual-card NTT batch run mentioned in PR #18 was located on alien
(`/root/dual-gpu-bench.sh`, logs dated 2026-12-03T01:49Z on the alien
clock — the evening of 2026-12-02 CST) and is filed alongside the
polynomial benchmarks with its own units:

- `docs/evidence/runs/dual-ntt-alien-20261202-bench.sh` — the driver
  (one `ntt_batch_bench` instance per card, concurrent, in
  `/root/umbra-batch` at that checkout's `origin/main`).
- `docs/evidence/runs/dual-ntt-alien-20261202-gpu0.log` /
  `dual-ntt-alien-20261202-gpu1.log` — per-card results. Units are
  **batched external-product throughput (products/s)**, not auctions/s.
  Both cards passed the bit-for-bit correctness gate vs CPU at N=1024
  and N=4096 before timing.
- At N=1024, batch 512: GPU 0 = 1,204,046 products/s, GPU 1 =
  1,206,855 products/s — **combined 2,410,901 products/s**, the
  "2.41M products/s combined" figure PR #18 declined to publish
  without an evidence doc. It now has one (this doc).
- `docs/evidence/runs/dual-ntt-alien-20261202-smi.log` — the sampler
  file as found; it contains only the initial idle sample pair
  (GPU 0: 2 %, 771 MiB; GPU 1: 0 %, 19 MiB), so no utilisation curve
  from that run is claimed.

## Full suite

Run on alien on the exact PR tree (`aecb91e`, clean) before merge:
`cargo test --workspace` **51 passed / 0 failed** (umbra-core 42,
umbra-cuda 3, umbra-midnight 6); `cargo test --workspace --features
umbra-cuda/cuda` **52 passed / 0 failed** (umbra-cuda 4). This change
adds evidence documents and raw run records only — no code changes.

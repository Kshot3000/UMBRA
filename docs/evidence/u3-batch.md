# Batched fused-NTT throughput probe (follow-up to U3)

Branch `claude/u3-batch-probe`. Executor: Muse. Date: 2026-12-02.
Environment: alien (i9-11900KF, 128 GB, 2× RTX 3090, server off — full
machine), WSL2 `octanode`, CUDA 13.0, rustc 1.100.1. Single GPU (card
0); the second card is unused by this probe.

## Question

U3's kernel ran one thread block on one SM: kernel-only 88.3 / 224.5 µs
at N=1024 / 4096, i.e. 1.23× / 2.19× over the same-machine CPU product.
A coprocessor never runs one product at a time — a PBS external product
is thousands of products. What does the same kernel sustain when the
grid fills the GPU?

## Method

`fused_negacyclic_mul_batch_kernel`: grid = batch, block p computes
product p from flat buffers (the single-product kernel body extracted
into `fused_product`, shared by both entry points). Timing harness
(`ntt_batch_bench`): buffers resident on device, batch grid launched
back-to-back, cudaEvents; reported figure is µs per product —
**amortized**: total batch wall time divided by the batch size, not
a per-product latency (see "Reading these numbers honestly"). The timed
batch replicates one product (standard throughput practice); the
**correctness gate ran on 8 distinct random products and required
bit-for-bit equality with CpuNtt before any timing** — it passed at
both sizes. CPU column: single-threaded CpuNtt, same machine, same run.

## Results (alien, head 01257be)

| N | batch | GPU µs/product (amortized) | GPU products/s | CPU products/s | throughput × |
|---:|---:|---:|---:|---:|---:|
| 1024 | 1 | 88.5 | 11,296 | 3,777 | 2.99× |
| 1024 | 8 | 11.2 | 89,543 | 3,777 | 23.71× |
| 1024 | 32 | 2.9 | 346,452 | 3,777 | 91.73× |
| 1024 | 82 | 1.1 | 903,612 | 3,777 | 239.26× |
| 1024 | 128 | 1.0 | 991,826 | 3,777 | 262.61× |
| 1024 | 512 | 0.8 | 1,203,273 | 3,777 | 318.60× |
| 4096 | 1 | 223.4 | 4,476 | 1,954 | 2.29× |
| 4096 | 8 | 28.6 | 34,930 | 1,954 | 17.88× |
| 4096 | 32 | 7.1 | 140,292 | 1,954 | 71.82× |
| 4096 | 82 | 2.4 | 422,331 | 1,954 | 216.19× |
| 4096 | 128 | 2.4 | 412,905 | 1,954 | 211.37× |
| 4096 | 512 | 2.0 | 491,513 | 1,954 | 251.61× |

## Reading these numbers honestly

- This is **throughput, not latency**: one product still takes
  ~88 µs (N=1024) of wall time; the win is that ~82–164 products are in
  flight at once. The batch-1 rows reproduce U3's kernel-only figures
  (88.5 vs 88.3 µs), which cross-checks the harness.
- Saturation arrives around batch 82 (= SM count) at N=4096 and keeps
  creeping at N=1024 (smaller shared-memory footprint packs ~2 blocks
  per SM). The curve shape matches the occupancy story.
- CPU-baseline caveat: at N=4096 this run's CPU rate (1,954/s ≈
  512 µs/product) agrees with U3's session (490.7 µs). At N=1024 this
  run measured the CPU slower (3,777/s ≈ 265 µs vs U3's 108.4 µs) —
  short-kernel timings are interference-sensitive, so the N=1024
  multiple is stated as a range: **~130× against U3's CPU figure,
  319× against this run's**. The GPU products/s figures (1.20M/s and
  492K/s) are the solid numbers; the multiple depends on the baseline.
- The CPU baseline is the single-threaded reference implementation. A
  16-thread CPU would narrow the multiple by roughly an order of
  magnitude; the comparison that matters for the product is the
  end-to-end PBS comparison in U4 step 3, where key traffic enters.
- This is an ingredient number (polynomial products), not a PBS or
  bootstrapping number. It says the compute side has two orders of
  magnitude of headroom when batched; whether the external product
  keeps it depends on bootstrapping-key traffic, which step 3 measures.

## Suite

Workspace tests green on alien on this tree in both the default and
`cuda`-feature builds (0 failures in each run).

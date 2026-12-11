# Tesseract × UMBRA: Alien validation handoff

Kyle will bring the dual RTX 3090 / 128 GB Windows workstation (Alien) online after work. The experiment is already merged into Tesseract, [PR #269](https://github.com/Kshot3000/Tesseract/pull/269). The [current runbook](https://github.com/Kshot3000/Tesseract/blob/main/bench/gpu-merkle/README.md) is authoritative; do not duplicate the kernel in UMBRA.

## Hermes/Muse — first work on Alien

1. Fetch Tesseract main, confirm the exact commit, read the runbook and inspect available GPU memory with `nvidia-smi`. Keep Hermes' resident inference model intact; no unloading, offloading or concurrent stress runs. Skip and record a blocker if there is insufficient headroom.
2. In WSL2, from Tesseract, compile the host reference and CUDA probe using the runbook. Execute CPU oracle tests first, then GPU 0 and GPU 1 sequentially with `CUDA_VISIBLE_DEVICES`. Start with small batches; increase only with sufficient free memory. Every digest must match independently before timing is reported.
3. Record commit, CPU/GPU models, driver/CUDA compiler versions, resident-model layout, free VRAM, batch sizes, medians and failures in a Tesseract evidence PR. No secrets, keys, production data, consensus changes or fabricated results.
4. Compare actual Rust CPU baselines and full public Merkle-tree roots before proposing acceleration. Distinguish cold-context end-to-end timing from warm-kernel results. Do not interpret the existing single-thread C++ throughput as Rust throughput or a GPU speedup.
5. If parity fails, stop GPU benchmarking and report the first failing fixture. Keep CPU authoritative. Public WOTS+ verification is a later separate experiment; secret key generation remains out of scope pending lifecycle/security review.

## UMBRA scope

UMBRA contributes the correctness-first batch methodology from `crates/umbra-cuda/examples/ntt_batch_bench.rs`, not its NTT arithmetic as a BLAKE2b implementation. No UMBRA runtime or protocol is changed here. Tesseract owns the hash probe and evidence. Cross-link the resulting evidence PR here once measured.

Status at handoff: CPU reference and independent oracle tested; CUDA execution and performance not yet verified on Alien.

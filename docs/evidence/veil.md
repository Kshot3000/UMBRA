# UMBRA Veil: the measurements (2027-01-01)

What was measured, with what, and where the output is. The design and its
limits are in [`../VEIL.md`](../VEIL.md).

| What | Machine | Command, in `veil/` | Output |
|---|---|---|---|
| A prover's own work with and without help, one thread in WebAssembly | shared 4-thread cloud VM, Node 22 | `cargo build --release --no-default-features --target wasm32-wasip1 --example measure`, run with `13 24` | [`runs/veil-wasm-20270101.log`](runs/veil-wasm-20270101.log) |
| The same, native on 4 threads, two sizes | the same VM | `cargo run --release --example measure -- 13 24`, and `-- 15 700` | [`runs/veil-native-20270101.log`](runs/veil-native-20270101.log) |
| A helper's answer on an RTX 3090 and a CPU, and whether they agree | alien, one of 2× RTX 3090 | `cargo run --release --features cuda --example helper_bench -- 13 15 17`, three times | [`runs/veil-gpu-alien-20270101.log`](runs/veil-gpu-alien-20270101.log) |
| Honest, lying, leaving and snooping helpers, and two helpers over TLS | both | `cargo test --release` | CI |

Notes:

- `own_work_s` is the time to prove and check the proof, without the time spent
  waiting for helpers. Upload, round trips and the helpers' time come on top.
  **No proof has been timed end to end across a real network to a GPU.** The
  page and the design doc add these parts up and say so.
- The circuit is a SHA-256 preimage built with Midnight's standard library:
  24 bytes at k = 13 and 700 bytes at k = 15. The public points were made on
  the spot, which changes nothing about speed.
- The GPU test compares the card's answer with Midnight's CPU code for all
  zeros, all ones, five numbers and random numbers, in both bases. All agree.
- The card was not idle, and short calls vary: 5.6 to 14.4 ms at k = 13.
- A first WebAssembly run pinned to one core is not used. It starved V8's
  compiler and made working alone look nearly twice as slow. Node's own WASI
  layer also crashed in a longer run, so the log comes from a small substitute
  for it, like the one in `docs/veil/worker.js`.

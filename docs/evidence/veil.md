# UMBRA Veil: the measurements (2027-01-01)

What was measured, with what, and where the output is. The design and its
limits are in [`../VEIL.md`](../VEIL.md).

| What | Machine | Command, in `veil/` | Output |
|---|---|---|---|
| A prover's own work with and without help, one thread in WebAssembly | shared 4-thread cloud VM, Node 22 | `cargo build --release --no-default-features --target wasm32-wasip1 --example measure`, run with `13 24` | [`runs/veil-wasm-20270101.log`](runs/veil-wasm-20270101.log) |
| The same, native on 4 threads, two sizes | the same VM | `cargo run --release --example measure -- 13 24`, and `-- 15 700` | [`runs/veil-native-20270101.log`](runs/veil-native-20270101.log) |
| A helper's answer on an RTX 3090 and a CPU, and whether they agree | alien, one of 2× RTX 3090 | `cargo run --release --features cuda --example helper_bench -- 13 15 17`, three times | [`runs/veil-gpu-alien-20270101.log`](runs/veil-gpu-alien-20270101.log) |
| Whole proofs over a simulated home connection, WebAssembly and native | alien, one helper on each of 2× RTX 3090, Node 20 | `end_to_end <umbra-helper> 50 40 node ../scripts/run_wasi.mjs <remote_prover.wasm> 13 24 3`, again at 20 Mbit/s, and with the native `remote_prover` | [`runs/veil-end-to-end-alien-20270101.log`](runs/veil-end-to-end-alien-20270101.log) |
| Whole proofs in a real browser with remote helpers, and a wrong certificate, liars and a dying helper | alien, one helper on each of 2× RTX 3090, Chromium 153 | `scripts/test_veil_browser.mjs`, as in `VEIL.md` | [`runs/veil-browser-alien-20270101.log`](runs/veil-browser-alien-20270101.log), and CI with Chrome and CPU helpers |
| Midnight's circuit for spending a private coin, in a real browser with remote helpers | alien, one helper on each of 2× RTX 3090, Chromium 153, commit `9124d5d` | `scripts/test_veil_browser.mjs` with `50 40 3 spend`, and the prover built in `veil/wallet` | [`runs/veil-wallet-alien-20270102.log`](runs/veil-wallet-alien-20270102.log) |
| Honest, lying, leaving and snooping helpers, and two helpers over TLS | both | `cargo test --release` | CI |

Notes:

- `own_work_s` is the time to prove and check the proof, without the time spent
  waiting for helpers. Upload, round trips and the helpers' time come on top.
  `total_s` in the end-to-end log includes all of it.
- In the end-to-end runs the prover, both helpers and the simulated connection
  shared one PC. The link limits and delays real TLS traffic between processes.
  **No proof has been timed across a real network (Gap).** One
  helped run at 20 Mbit/s took 8.7 s against 6.7 and 6.8 s for the others.
- The browser runs at 20 Mbit/s are in the log and are not used: proofs made
  alone, which do not touch the link, took 14 to 40 s because other programs
  kept the processor busy. The 50 Mbit/s run was disturbed too, in its first pair.
- The page's slider calculates other speeds from the 50 Mbit/s run. For
  20 Mbit/s it gives 2.10 s of waiting, and the run measured 2.06 s.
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
- The wallet run on 2027-01-02 had other programs using 90 to 100 % of the
  processor, so its seconds are far too high. Proofs alone and with help took
  turns, so both suffered. In it 14 of 29 commitments were handed out and the
  prover waited 4.3 to 8.1 s for them.
- A first try the evening before is in the same log and is not used. The PC was
  less busy, but in the second pair 4 of 14 steps fell back to the browser, which
  ends the test. Helpers then hung up on a prover that was silent for 20 s, which
  a busy or slow device can be between two steps. That is the likely cause, not a
  proven one. Helpers now wait 5 minutes there, and the browser test holds the
  prover up for 35 s to check it. No step fell back in the run after the fix.

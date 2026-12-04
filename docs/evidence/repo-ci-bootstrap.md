# Repository CI bootstrap — local verification

Base main: `6d8e1c0cf8a95cb2a30bfe5d89da5a959c7d11e6`.
This change adds a read-only GitHub Actions workflow, offline synthetic
product regression, and contributor instructions. No Rust/CUDA/Compact
implementation, deployed contract, public benchmark row, or security
claim was changed. Scope: CPU-only root workspace and static site.

## Observed locally

Environment: Linux x86_64 CPU development host, rustc 1.100.1
(20ddd0171 2026-11-25). Not a GPU hardware acceptance or hosted CI run.

| Command | Observed result |
|---|---|
| `cargo check --workspace --all-targets --locked` | PASS |
| `cargo test --workspace --locked` | 55 passed, 0 failed (46 core, 3 non-CUDA CUDA-crate tests, 6 bridge) |
| `cargo test --workspace --locked --release` | 55 passed, 0 failed (same counts) |
| `python3 scripts/test_local_product.py` | Two independent process runs, each five inputs and exact 397; same-host manifests matched; 22 negative product/parser scenarios refused |
| `node --check docs/lab-data.js` / `node --check docs/umbra.js` | PASS |
| `node scripts/test_website.cjs docs` | PASS: 57 unique IDs, 84 anchor/asset references, local assets, auction cases, benchmark math, CSV exports, no default bid submission |
| `actionlint .github/workflows/cpu-correctness.yml` | PASS (actionlint 1.7.7) |

The product gate checks exact fixture semantics and independently
recomputes the job-label SHA-256 and attestation-text SHA-256, as well as
checking the ciphertext digest fields' format and uniqueness. The
manifest does not carry ciphertext bodies, so this test does not
independently verify those digests against the bodies or claim an
on-chain computation proof. The historical Preview evidence remains
unchanged. No wallet, seed for a real deployment, chain call, or
transaction was used.

The workflow requests Linux debug and release jobs, native Windows
release, and static website regression, using a pinned checkout action,
read-only token permissions, no persisted Git credentials and locked
Cargo dependencies. Native Windows and hosted GitHub Actions results
are **not verified by this local run**. Independent CUDA/alien and
console acceptance remain their own gates. No branch protection or
repository settings are changed by this PR.

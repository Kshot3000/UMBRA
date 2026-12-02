#!/usr/bin/env bash
# U2B batched-throughput run (GPU + CPU in one binary):
#   1) build the batch variant (release)
#   2) run it (stdout = single-line JSON result, stderr = progress)
#   3) merge machine metadata into the final JSON (same convention as run-gpu.sh)
#
# The harness decompresses the GPU key EXACTLY ONCE for the whole sweep
# (resident-key check, see docs/evidence/hermes-u2.md §5).
# GPU must be idle at start (553 MiB system baseline on bedrrom).
set -euo pipefail

export PATH="$PATH:/root/.cargo/bin:/usr/local/cuda-13.0/bin"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT/batch"

BIN="target/release/umbra-eval-tfhe-batch"

echo "== U2B batch build =="
cargo build --release 2>&1

echo "== U2B batch run =="
"$BIN" > /tmp/u2b-batch-result.json

python3 - <<'EOF'
import json, platform, subprocess

machine = {
    "platform": platform.platform(),
    "python": platform.python_version(),
    "rustc": subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip(),
}
try:
    smi = subprocess.run(
        ["nvidia-smi",
         "--query-gpu=name,memory.total,driver_version",
         "--format=csv,noheader,nounits"],
        capture_output=True, text=True,
    ).stdout.strip().split(", ")
    machine["gpu"] = {
        "name": smi[0],
        "total_mib": int(smi[1]),
        "driver": smi[2],
    }
except Exception:
    machine["gpu"] = "n/a"

result = json.load(open("/tmp/u2b-batch-result.json"))
result["machine"] = machine
print(json.dumps(result))
EOF

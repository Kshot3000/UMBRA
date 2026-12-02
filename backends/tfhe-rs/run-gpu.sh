#!/usr/bin/env bash
# HERMES-U2: TFHE-rs GPU variant runner. Runs on a Linux host with a CUDA
# toolkit and rustup (this machine: Ubuntu 24.04 inside WSL2, CUDA 13.0).
# Usage: ./run-gpu.sh /absolute/path/out.json
# Emits one JSON record (bench numbers + merged machine metadata).
set -euo pipefail

OUT="${1:?usage: run-gpu.sh <out.json>}"
HERE="$(cd "$(dirname "$0")" && pwd)"
export PATH="/usr/local/cuda-13.0/bin:$HOME/.cargo/bin:$PATH"

cd "$HERE/gpu"

python3 - "$OUT.mach.json" <<'EOF'
import json, platform, subprocess, sys
def q(args):
    return subprocess.run(["nvidia-smi", *args], capture_output=True, text=True).stdout.strip()
mach = {
    "gpu": q(["--query-gpu=name", "--format=csv,noheader,nounits"]),
    "driver": q(["--query-gpu=driver_version", "--format=csv,noheader,nounits"]),
    "memory_free_mib_at_run_start": int(q(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])),
    "cuda_toolkit": "13.0 (/usr/local/cuda-13.0, WSL2 Linux)",
    "os": platform.platform(),
    "rustc": subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip(),
}
json.dump(mach, open(sys.argv[1], "w"), indent=2)
EOF

cargo build --release
"$HERE/gpu/target/release/umbra-eval-tfhe-gpu" > "$OUT.raw"

python3 - "$OUT" "$OUT.mach.json" "$OUT.raw" <<'EOF'
import json, sys
out, mach, raw = sys.argv[1], sys.argv[2], sys.argv[3]
rec = json.loads(open(raw).read())
rec["machine"] = json.load(open(mach))
json.dump(rec, open(out, "w"), indent=2)
print("WROTE", out)
EOF

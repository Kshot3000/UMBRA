#!/usr/bin/env bash
# Dual-3090 batched-NTT run: one bench instance per card, concurrent,
# with nvidia-smi utilisation sampled throughout.
set -u
export PATH=/root/.cargo/bin:$PATH
cd /root/umbra-batch || exit 1
git fetch -q origin && git reset -q --hard origin/main >/dev/null 2>&1
echo "HEAD: $(git rev-parse --short HEAD)"
cargo build --release -p umbra-cuda --features cuda --example ntt_batch_bench 2>&1 | tail -1
BIN=$(ls target/release/examples/ntt_batch_bench)
nvidia-smi --query-gpu=index,utilization.gpu,memory.used --format=csv,noheader
( for i in $(seq 1 40); do nvidia-smi --query-gpu=index,utilization.gpu,memory.used --format=csv,noheader; sleep 3; done > /root/smi-dual.log 2>&1 ) &
SMI_PID=$!
CUDA_VISIBLE_DEVICES=0 $BIN > /root/dual-gpu0.log 2>&1 &
P0=$!
CUDA_VISIBLE_DEVICES=1 $BIN > /root/dual-gpu1.log 2>&1 &
P1=$!
wait $P0; wait $P1
kill $SMI_PID 2>/dev/null
echo "== GPU0 log"; cat /root/dual-gpu0.log
echo "== GPU1 log"; cat /root/dual-gpu1.log
echo "== peak utilisation sampled"
sort /root/smi-dual.log | uniq -c | sort -rn | head -6
awk -F', ' '{gsub(/ %/,"",$2); if($2+0>max[$1]) max[$1]=$2+0} END {for (g in max) print "GPU " g " peak util " max[g] "%"}' /root/smi-dual.log
echo "DUAL_GPU_DONE $(date -u +%Y-%m-%dT%H:%M:%SZ)"

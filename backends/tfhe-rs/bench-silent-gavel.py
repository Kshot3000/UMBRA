#!/usr/bin/env python3
"""Run the Silent Gavel load sweep and emit one JSON record per worker count."""

import argparse
import csv
import json
import os
import platform
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
GPU_FIELDS = ("memory.used", "utilization.gpu", "utilization.memory", "power.draw")


def capture(*command, timeout=5):
    result = subprocess.run(
        command, check=True, capture_output=True, text=True, timeout=timeout
    )
    return result.stdout.strip()


def query_gpu(device, fields):
    line = capture(
        "nvidia-smi", "-i", device, "--query-gpu=" + ",".join(fields),
        "--format=csv,noheader,nounits",
    )
    row, = csv.reader(line.splitlines(), skipinitialspace=True)
    if len(row) != len(fields):
        raise ValueError("unexpected nvidia-smi result")
    return [value.strip() for value in row]


def number(value):
    try:
        return float(value)
    except ValueError:
        return None


def sample_gpu(device, stop, samples):
    while not stop.is_set():
        try:
            values = query_gpu(device, GPU_FIELDS)
        except (OSError, ValueError, subprocess.SubprocessError):
            pass
        else:
            samples.append((time.time_ns(), [number(value) for value in values]))
        stop.wait(0.2)


def summarize_gpu(samples, start_ns, end_ns):
    timed = [row for timestamp, row in samples if start_ns <= timestamp <= end_ns]
    metrics = {
        "peak_vram_mib": (0, max),
        "gpu_active_median_pct": (1, statistics.median),
        "memory_active_median_pct": (2, statistics.median),
        "power_median_w": (3, statistics.median),
    }
    summary = {"samples": len(timed)}
    for name, (column, reducer) in metrics.items():
        values = [row[column] for row in timed if row[column] is not None]
        summary[name] = reducer(values) if values else None
    return summary


def machine_metadata():
    cpu_model = platform.processor() or platform.machine()
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.is_file():
        for line in cpuinfo.read_text().splitlines():
            field, _, value = line.partition(":")
            if field.strip() == "model name":
                cpu_model = value.strip()
                break
    return {
        "cpu": cpu_model,
        "logical_cpus": os.cpu_count(),
        "os": platform.platform(),
        "rustc": capture("rustc", "--version"),
        "git_commit": capture("git", "-C", str(ROOT), "rev-parse", "HEAD"),
        "tracked_changes": bool(
            capture("git", "-C", str(ROOT), "status", "--porcelain", "-uno")
        ),
        "rayon_num_threads": os.environ.get("RAYON_NUM_THREADS"),
        "cuda_module_loading": os.environ.get("CUDA_MODULE_LOADING"),
    }


def run_point(executable, workers, jobs, machine, gpu_uuid, resident_inputs):
    samples = []
    stop = threading.Event()
    sampler = None
    environment = os.environ.copy()
    if gpu_uuid:
        environment["CUDA_VISIBLE_DEVICES"] = gpu_uuid
        free_mib, = query_gpu(gpu_uuid, ("memory.free",))
        machine = {**machine, "free_vram_before_run_mib": number(free_mib)}
        sampler = threading.Thread(target=sample_gpu, args=(gpu_uuid, stop, samples))
        sampler.start()

    command = [str(executable), str(workers), str(jobs)]
    if resident_inputs:
        command.append("--resident-inputs")
    try:
        result = subprocess.run(command, env=environment, stdout=subprocess.PIPE, text=True)
    finally:
        if sampler is not None:
            stop.set()
            sampler.join()

    if result.returncode:
        print(json.dumps({
            "workload": "silent-gavel-v1",
            "backend": "gpu" if gpu_uuid else "cpu",
            "workers": workers,
            "jobs": jobs,
            "input_placement": "resident" if resident_inputs else "host",
            "status": "failed",
            "returncode": result.returncode,
            "machine": machine,
        }), flush=True)
        return False

    record = json.loads(result.stdout)
    record["machine"] = machine
    if gpu_uuid:
        record["gpu_metrics"] = summarize_gpu(
            samples, record["started_unix_ns"], record["ended_unix_ns"]
        )
        if resident_inputs:
            record["gpu_staging_metrics"] = summarize_gpu(
                samples, record["staging_started_unix_ns"], record["started_unix_ns"]
            )
    print(json.dumps(record), flush=True)
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend", choices=("cpu", "gpu"))
    parser.add_argument("--gpu", default="0", help="nvidia-smi GPU index or UUID")
    parser.add_argument("--workers", help="comma-separated workers per run (1–32)")
    parser.add_argument("--jobs", type=int, default=96, help="encrypted auctions per run")
    parser.add_argument(
        "--resident-inputs", action="store_true",
        help="stage encrypted inputs in VRAM before evaluation (GPU only)",
    )
    args = parser.parse_args()
    if args.resident_inputs and args.backend != "gpu":
        parser.error("--resident-inputs requires the GPU backend")
    worker_list = args.workers or ("1,2,4,8,16" if args.backend == "gpu" else "1")
    try:
        workers = [int(value) for value in worker_list.split(",")]
    except ValueError:
        parser.error("--workers must be a comma-separated list of integers")
    if min(workers) < 1 or max(workers) > 32 or not max(workers) <= args.jobs <= 256:
        parser.error("workers must be 1–32 and jobs must be between the worker count and 256")

    try:
        machine = machine_metadata()
        gpu_uuid = None
        if args.backend == "gpu":
            gpu_uuid, name, driver, total_mib = query_gpu(
                args.gpu, ("uuid", "name", "driver_version", "memory.total")
            )
            if not gpu_uuid.startswith("GPU-"):
                raise ValueError("nvidia-smi did not report a usable GPU UUID")
            machine.update({
                "gpu": name,
                "driver": driver,
                "total_vram_mib": number(total_mib),
                "nvcc": capture("nvcc", "--version"),
            })

        backend_dir = HERE / args.backend
        target = backend_dir / "target"
        subprocess.run(
            [
                "cargo", "build", "--release", "--locked", "--bin", "umbra-silent-gavel",
                "--manifest-path", str(backend_dir / "Cargo.toml"), "--target-dir", str(target),
            ],
            check=True,
        )
        executable = target / "release" / "umbra-silent-gavel"
        for count in workers:
            print(f"Benchmarking {args.jobs} jobs at {count} workers", file=sys.stderr)
            if not run_point(executable, count, args.jobs, machine, gpu_uuid, args.resident_inputs):
                return 1
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Silent Gavel benchmark failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

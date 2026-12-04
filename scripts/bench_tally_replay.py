#!/usr/bin/env python3
"""Linux-only, correctness-gated comparison of two offline tally_verify binaries.

Build both binaries in release mode on the same host, then pass their paths.
Synthetic canonical coefficients only: this measures the verifier and local
file I/O, NOT encryption, PBS, GPU use, network settlement, or security.
"""
import argparse
import hashlib
import os
import platform
import statistics
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def generate_bundle(path):
    n, q, count = 4096, 998_244_353, 255
    u32 = lambda x: struct.pack("<I", x)
    u64 = lambda x: struct.pack("<Q", x)
    domain = lambda name: b"UMBRA/offline-tally-v2/" + name + b"\x00"
    h = lambda *parts: hashlib.sha256(b"".join(parts)).digest()
    profile = h(domain(b"profile/rlwe-single-limb-ternary-boxmuller-v1"),
                u32(1), u32(n), u32(1), u64(q), u64(3),
                struct.pack("<d", 3.2), u64(4096))
    jid, kid, epoch = b"\x11" * 32, b"\x22" * 32, u64(7)
    context = h(domain(b"context/add"), profile, jid, kid, epoch)
    commitments = []
    a = u64(q - 1) * n
    tail = u64(q - 1) * (n - 1)
    for i in range(count):
        raw = a + u64(q - 1 - i) + tail
        (path / f"input-{i:03}.bin").write_bytes(raw)
        commitments.append(h(domain(b"input"), context, u32(i), raw))
    root = h(domain(b"manifest"), context, u32(count), *commitments)
    manifest = (b"UMBRA-TALLY-REPLAY-V2\x00" + u32(1) + u32(n) +
                jid + kid + epoch + u32(count) + b"".join(commitments))
    (path / "manifest.bin").write_bytes(manifest)
    # Independently derived exact coefficient sums, reduced modulo q.
    a = u64(q - count) * n
    b = u64(q - count * (count + 1) // 2) + u64(q - count) * (n - 1)
    output = a + b
    (path / "output.bin").write_bytes(output)
    return root.hex(), h(domain(b"output"), root, output).hex()


def timed(binary, args):
    # wait4 gives each child process's own peak resident set size (KiB on
    # Linux). Spawn the compiled binary directly, not cargo or a shell.
    start = time.perf_counter()
    pid = os.posix_spawn(
        str(binary), [str(binary), *args], os.environ,
        file_actions=[
            (os.POSIX_SPAWN_OPEN, 1, "/dev/null", os.O_WRONLY, 0),
            (os.POSIX_SPAWN_OPEN, 2, "/dev/null", os.O_WRONLY, 0),
        ],
    )
    _, status, usage = os.wait4(pid, 0)
    elapsed = time.perf_counter() - start
    if os.waitstatus_to_exitcode(status) != 0:
        raise RuntimeError(f"verifier failed during timing: {binary}")
    return elapsed * 1000, usage.ru_maxrss


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--repeats", type=int, default=7)
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("ru_maxrss units and posix_spawn measurements here are Linux-specific")
    if not 1 <= args.repeats <= 50:
        parser.error("--repeats must be in 1..50")
    binaries = [args.baseline.resolve(strict=True), args.candidate.resolve(strict=True)]
    print(f"host: {platform.platform()}")
    for name, binary in zip(("baseline", "candidate"), binaries):
        print(f"{name}: sha256={hashlib.sha256(binary.read_bytes()).hexdigest()}")
    with tempfile.TemporaryDirectory(prefix="umbra-replay-bench-") as tmp:
        root, output = generate_bundle(Path(tmp))
        verify_args = [tmp, root, output]
        print(f"fixture: 255 inputs, N=4096, v1, root={root}, output={output}")
        # Both versions must accept the independently generated correct result
        # and reject a wrong digest before any timing. These passes also warm
        # the filesystem cache.
        for binary in binaries:
            run = subprocess.run([str(binary), *verify_args], capture_output=True, text=True, timeout=30)
            if run.returncode != 0 or "PASS: 255 committed inputs" not in run.stdout:
                raise RuntimeError(f"correctness gate failed: {binary}: {run.stderr}")
            run = subprocess.run([str(binary), tmp, root, "00" * 32], capture_output=True, timeout=30)
            if run.returncode == 0:
                raise RuntimeError(f"negative correctness gate failed: {binary}")
        print("correctness gate: both accepted exact sum and refused false digest")
        samples = [[], []]
        for i in range(args.repeats):
            for k in ([0, 1] if i % 2 == 0 else [1, 0]):
                samples[k].append(timed(binaries[k], verify_args))
        for name, rows in zip(("baseline", "candidate"), samples):
            print(f"{name} raw (ms, peak RSS KiB): {rows}")
            print(f"{name} median: {statistics.median(x[0] for x in rows):.3f} ms, "
                  f"{statistics.median(x[1] for x in rows):.0f} KiB RSS")


if __name__ == "__main__":
    main()

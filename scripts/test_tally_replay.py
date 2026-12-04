#!/usr/bin/env python3
"""End-to-end tests of the offline demo/export and independent replay CLI."""
import hashlib
import os
import re
import struct
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(example, *args, ok=True):
    proc = subprocess.run(
        ["cargo", "run", "--locked", "--release", "-q", "-p", "umbra-midnight",
         "--example", example, "--", *map(str, args)],
        cwd=ROOT, capture_output=True, text=True, timeout=120,
    )
    if (proc.returncode == 0) != ok:
        raise AssertionError(f"unexpected exit {proc.returncode}: {proc.stdout}\n{proc.stderr}")
    return proc.stdout + proc.stderr


def verify_interop_vector():
    """An independent encoder (not calling Rust) for the fixed Rust test vector."""
    domain = lambda name: b"UMBRA/offline-tally-v2/" + name + b"\x00"
    h = lambda *parts: hashlib.sha256(b"".join(parts)).digest()
    u32 = lambda n: struct.pack("<I", n)
    u64 = lambda n: struct.pack("<Q", n)
    q, n = 998_244_353, 1024
    profile = h(domain(b"profile/rlwe-single-limb-ternary-boxmuller-v1"),
                u32(1), u32(n), u32(1), u64(q), u64(3),
                struct.pack("<d", 3.2), u64(4096))
    context = h(domain(b"context/add"), profile, b"\x11" * 32, b"\x22" * 32, u64(7))

    def ct(a, b):
        return u64(a) + u64(0) * (n - 1) + u64(b) + u64(0) * (n - 1)

    first = h(domain(b"input"), context, u32(0), ct(q - 1, 17))
    second = h(domain(b"input"), context, u32(1), ct(2, 23))
    manifest = h(domain(b"manifest"), context, u32(2), first, second)
    output = h(domain(b"output"), manifest, ct(1, 40))
    expected = [
        "a8e1db563da1fbfe12d9fcf4133af30718c0f27d9772a98df5e310176422db46",
        "0c44c6d41db7695fe3186996671269471b3bb056c866ff6fd20fb60e0dfac239",
        "9fd341dd012f2b5e535164bbf62eed021bd14056cfeb66b104995a22d167ff74",
        "677e32170db6d2f1606aa7ae122a0194e5dec68257f7fd6bc3d5b5db86c98521",
        "8980d8e7169546d33f45f8e16444e7707a8a5ca109bc67cad69c01252a00b230",
        "1d400ca8c52d16507ed70c93d55ef1b7b1e95ef222bc677f5910b1ecf26c44db",
    ]
    assert [d.hex() for d in (profile, context, first, second, manifest, output)] == expected
    print("PASS independent Python SHA-256 interoperability vector (6 digests)")


def main():
    verify_interop_vector()
    with tempfile.TemporaryDirectory(prefix="umbra-replay-") as temp:
        fixture = Path(temp) / "fixture"
        text = run("tally_replay", fixture)
        assert "5 inputs; public synthetic total 397" in text
        assert "offline-replay-not-a-proof" in text
        root = re.search(r"^manifest: ([0-9a-f]{64})$", text, re.M).group(1)
        output = re.search(r"^output: ([0-9a-f]{64})$", text, re.M).group(1)
        print(f"manifest: {root}")
        print(f"output: {output}")
        assert "PASS: 5 committed inputs" in run("tally_verify", fixture, root, output)
        print("PASS separate-process replay and demo total")

        assert "manifest digest differs" in run("tally_verify", fixture, "00"*32, output, ok=False)
        print("PASS rejects untrusted expected manifest digest")

        assert "OutputCommitmentMismatch" in run("tally_verify", fixture, root, "00"*32, ok=False)
        print("PASS rejects wrong output digest")

        # Fresh copies isolate each adversarial case; original fixture remains intact.
        altered = Path(temp) / "altered"
        shutil.copytree(fixture, altered)
        data = bytearray((altered / "output.bin").read_bytes())
        q = 998_244_353
        value = int.from_bytes(data[:8], "little")
        data[:8] = ((value + 1) % q).to_bytes(8, "little")
        (altered / "output.bin").write_bytes(data)
        assert "OutputMismatch" in run("tally_verify", altered, root, output, ok=False)
        print("PASS rejects false ciphertext output")

        altered = Path(temp) / "reordered"
        shutil.copytree(fixture, altered)
        first, second = altered / "input-000.bin", altered / "input-001.bin"
        a, b = first.read_bytes(), second.read_bytes()
        first.write_bytes(b)
        second.write_bytes(a)
        assert "InputCommitmentMismatch" in run("tally_verify", altered, root, output, ok=False)
        print("PASS rejects reordered inputs")

        altered = Path(temp) / "trailing"
        shutil.copytree(fixture, altered)
        path = altered / "input-002.bin"
        path.write_bytes(path.read_bytes() + b"\x00")
        assert "exceeds maximum length" in run("tally_verify", altered, root, output, ok=False)
        print("PASS rejects trailing ciphertext bytes")

        altered = Path(temp) / "missing"
        shutil.copytree(fixture, altered)
        (altered / "input-004.bin").unlink()
        run("tally_verify", altered, root, output, ok=False)
        print("PASS rejects missing input")

        altered = Path(temp) / "manifest"
        shutil.copytree(fixture, altered)
        path = altered / "manifest.bin"
        data = bytearray(path.read_bytes())
        data[len(b"UMBRA-TALLY-REPLAY-V2\x00") + 8] ^= 1
        path.write_bytes(data)
        assert "manifest digest differs" in run("tally_verify", altered, root, output, ok=False)
        print("PASS rejects substituted job context")

        # The digest gate runs before even attempting to read missing inputs.
        assert "manifest digest differs" in run("tally_verify", Path(temp) / "missing", "00"*32, output, ok=False)
        print("PASS refuses unanchored manifest before accessing missing input")

        altered = Path(temp) / "directory"
        shutil.copytree(fixture, altered)
        path = altered / "input-000.bin"
        path.unlink()
        path.mkdir()
        assert "not a regular file" in run("tally_verify", altered, root, output, ok=False)
        print("PASS rejects a directory in place of a ciphertext")

        extra = 0
        if os.name == "posix":
            altered = Path(temp) / "symlink"
            shutil.copytree(fixture, altered)
            path = altered / "input-000.bin"
            path.unlink()
            path.symlink_to(fixture / "input-000.bin")
            assert "not a regular file" in run("tally_verify", altered, root, output, ok=False)
            print("PASS rejects symlinked ciphertext")
            extra += 1
            if hasattr(os, "mkfifo"):
                altered = Path(temp) / "fifo"
                shutil.copytree(fixture, altered)
                path = altered / "input-000.bin"
                path.unlink()
                os.mkfifo(path)
                assert "not a regular file" in run("tally_verify", altered, root, output, ok=False)
                print("PASS refuses FIFO before opening it")
                extra += 1

        run("tally_replay", fixture, ok=False)
        assert "PASS: 5 committed inputs" in run("tally_verify", fixture, root, output)
        print("PASS refuses overwrite; original remains valid")
    print(f"{11 + extra} CLI scenarios passed")


if __name__ == "__main__":
    main()

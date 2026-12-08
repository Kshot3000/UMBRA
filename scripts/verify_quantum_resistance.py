#!/usr/bin/env python3
"""Verify UMBRA's quantum-resistance claims against the raw estimator logs.

The claims live in docs/evidence/u5.md and docs/evidence/quantum-resistance.md.
The evidence lives in two raw logs produced by malb/lattice-estimator
@ 67e4e7d (SageMath, alien, 2026-12-02/03):

  docs/evidence/runs/u5-estimator.log          (classical cost model)
  docs/evidence/runs/u5-estimator-quantum.log  (quantum cost model:
                                                BDGL16 sieve exponent
                                                0.2570*beta vs 0.292*beta)

For each of the 9 instances (v1, v2, two-limb RNS at N = 1024/2048/4096)
this script extracts every attack's rop exponent from the raw log, takes
the cheapest attack, and checks it against the published table (tolerance
0.75 bits, the logs' own rounding). It then asserts the threshold claims:

  * the two-limb configuration at N=4096 clears 2^128 under BOTH models
    (the production direction, E1);
  * the single-limb sets clear 2^128 under both models at N >= 2048;
  * the two-limb configuration at N <= 2048 and every set at N=1024
    does NOT clear 2^128 under the quantum model (the honest limit).

Exit 0 = every published number reproduces from the raw logs and every
threshold claim holds. This verifies the recorded evidence; it is not
itself a security proof (an estimator prices known attacks, it does not
prove security). Run: python3 scripts/verify_quantum_resistance.py
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOL = 0.75
TARGET = 128.0

EXPECTED = {
    "classical": {
        ("v1", 1024): 114.2, ("v1", 2048): 235.3, ("v1", 4096): 504.8,
        ("v2", 1024): 114.8, ("v2", 2048): 236.4, ("v2", 4096): 507.5,
        ("two-limb", 1024): 58.2, ("two-limb", 2048): 113.8,
        ("two-limb", 4096): 240.6,
    },
    "quantum": {
        ("v1", 1024): 105.1, ("v1", 2048): 217.6, ("v1", 4096): 465.0,
        ("v2", 1024): 105.7, ("v2", 2048): 218.8, ("v2", 4096): 467.2,
        ("two-limb", 1024): 53.2, ("two-limb", 2048): 105.0,
        ("two-limb", 4096): 222.1,
    },
}

LOGS = {
    "classical": ROOT / "docs/evidence/runs/u5-estimator.log",
    "quantum": ROOT / "docs/evidence/runs/u5-estimator-quantum.log",
}

HEADER = re.compile(r"^=== (\S+) N=(\d+) log2q=[\d.]+(?: QUANTUM)? ===$", re.M)
ROP = re.compile(r"rop: ≈2\^([0-9]+(?:\.[0-9]+)?)")


def cheapest_per_instance(text):
    """Map (config, N) -> cheapest rop exponent found in the raw log."""
    out = {}
    parts = HEADER.split(text)
    # split yields [pre, config, N, body, config, N, body, ...]
    for i in range(1, len(parts), 3):
        config, n, body = parts[i], int(parts[i + 1]), parts[i + 2]
        key = ("two-limb" if "two-limb" in config else config, n)
        rops = [float(x) for x in ROP.findall(body)]
        if not rops:
            raise SystemExit(f"no attack rop found for {key}")
        out[key] = min(rops)
    return out


def main():
    failures = []
    measured = {}
    for model, path in LOGS.items():
        got = cheapest_per_instance(path.read_text())
        measured[model] = got
        for key, want in EXPECTED[model].items():
            actual = got.get(key)
            if actual is None:
                failures.append(f"{model} {key}: instance missing from log")
            elif abs(actual - want) > TOL:
                failures.append(
                    f"{model} {key}: published 2^{want}, raw log cheapest "
                    f"2^{actual} (outside tolerance {TOL})"
                )
            else:
                print(f"OK  {model:9s} {key[0]:9s} N={key[1]:5d} "
                      f"cheapest attack 2^{actual} (published 2^{want})")

    def clears(model, key):
        return measured[model][key] >= TARGET

    claims = [
        ("two-limb N=4096 clears 2^128 classical", clears("classical", ("two-limb", 4096))),
        ("two-limb N=4096 clears 2^128 quantum", clears("quantum", ("two-limb", 4096))),
        ("v1 N=2048 clears 2^128 quantum", clears("quantum", ("v1", 2048))),
        ("v2 N=2048 clears 2^128 quantum", clears("quantum", ("v2", 2048))),
        ("v1 N=4096 clears 2^128 quantum", clears("quantum", ("v1", 4096))),
        ("v2 N=4096 clears 2^128 quantum", clears("quantum", ("v2", 4096))),
        ("two-limb N=1024 does NOT clear 2^128 quantum", not clears("quantum", ("two-limb", 1024))),
        ("two-limb N=2048 does NOT clear 2^128 quantum", not clears("quantum", ("two-limb", 2048))),
        ("v1 N=1024 does NOT clear 2^128 quantum", not clears("quantum", ("v1", 1024))),
        ("v2 N=1024 does NOT clear 2^128 quantum", not clears("quantum", ("v2", 1024))),
    ]
    for name, ok in claims:
        print(("OK  " if ok else "FAIL") + " claim: " + name)
        if not ok:
            failures.append("claim failed: " + name)

    if failures:
        print("\nFAILURES:")
        for f in failures:
            print(" -", f)
        return 1
    print("\nPASS: all published estimator numbers reproduce from the raw "
          "logs, and every threshold claim (including the limits) holds.")
    return 0


if __name__ == "__main__":
    sys.exit(main())

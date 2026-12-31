#!/usr/bin/env python3
"""Offline regression gate for UMBRA's public synthetic U6 tally.

Runs the local Rust manifest producer twice in separate processes. Checks
the manifest contract, its publicly documented inputs and output total,
self-consistency of SHA-256 fields, backend and attestation labels, and
same-host determinism. Also runs negative tests against the checker.

No chain client, proof server, wallet, CUDA, or credentials are used.
This does not authenticate a deployed job or prove cryptographic security.
"""
import copy
import hashlib
import json
import re
import subprocess
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
CONTRIBUTIONS = [76, 92, 41, 130, 58]
JOB_LABEL = "umbra-live-preview-tally-1"
RING_DEGREE = 1024
# Existing U6 format: two degree-N u64 coefficient vectors + u64 params ID.
# Changes to this format must be reviewed explicitly, rather than silently
# making old and new manifests interchangeable.
CIPHERTEXT_BYTES = 16 * RING_DEGREE + 8


class GateError(ValueError):
    """A failure of the local product gate."""


def require(condition, message):
    # Do not use Python assert: -O must not disable a correctness gate.
    if not condition:
        raise GateError(message)


def strict_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON field {key!r}")
        result[key] = value
    return result


def reject_constant(value):
    raise GateError(f"non-JSON numeric constant {value}")


def decode_manifest(raw):
    try:
        return json.loads(
            raw.decode("utf-8"),
            object_pairs_hook=strict_object,
            parse_constant=reject_constant,
        )
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise GateError(f"invalid manifest JSON: {exc}") from exc


def require_fields(value, fields, label):
    require(type(value) is dict, f"{label}: expected JSON object")
    require(set(value) == set(fields), f"{label}: incorrect field set")


def require_int(value, expected, label):
    require(type(value) is int and value == expected, f"{label}: expected integer {expected}")


def digest_hex(value, label):
    require(
        isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None,
        f"{label}: expected 64 lowercase hexadecimal characters",
    )
    return value


def legacy_hex(value, label):
    require(
        isinstance(value, str) and re.fullmatch(r"0x[0-9a-f]{16}", value) is not None,
        f"{label}: expected 0x + 16 lowercase hexadecimal characters",
    )
    return value


def sha256_text(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def validate_manifest(manifest):
    """Validate current-tree fixture semantics; do not replace chain evidence.

    No hardcoded historical parameter ID or ciphertext digests: accepted
    parameter-binding revisions may deliberately change those bytes.
    Determinism is checked only between runs of the same tree/toolchain/host.
    """
    require_fields(
        manifest,
        (
            "jobLabel", "jobIdSha256", "paramsId", "paramsIdHex", "ringDegree",
            "inputCap", "contributions", "expectedTotal", "decryptedTotal", "commits",
            "output", "attestation", "attestationSha256",
        ),
        "manifest",
    )
    require(manifest["jobLabel"] == JOB_LABEL, "wrong synthetic job label")
    require(
        digest_hex(manifest["jobIdSha256"], "jobIdSha256") == sha256_text(JOB_LABEL),
        "job ID digest does not match the job label",
    )
    require_int(manifest["ringDegree"], RING_DEGREE, "ringDegree")
    # The v2 contract fixes the input cap at openJob; the job closes
    # itself when the last contribution lands, so cap == input count.
    require_int(manifest["inputCap"], len(CONTRIBUTIONS), "inputCap")
    params = manifest["paramsId"]
    require(type(params) is int and 0 <= params < 2**64, "paramsId must be a u64")
    params_hex = legacy_hex(manifest["paramsIdHex"], "paramsIdHex")
    require(int(params_hex, 16) == params, "parameter ID representations disagree")
    require(
        type(manifest["contributions"]) is list
        and all(type(v) is int for v in manifest["contributions"])
        and manifest["contributions"] == CONTRIBUTIONS,
        "wrong synthetic contributions",
    )
    total = sum(CONTRIBUTIONS)
    require_int(manifest["expectedTotal"], total, "expectedTotal")
    require_int(manifest["decryptedTotal"], total, "decryptedTotal")

    commits = manifest["commits"]
    require(type(commits) is list and len(commits) == len(CONTRIBUTIONS), "incorrect input count")
    input_digests = []
    for i, (commit, contribution) in enumerate(zip(commits, CONTRIBUTIONS)):
        label = f"commit[{i}]"
        require_fields(
            commit,
            ("index", "value", "ciphertextBytesLen", "ciphertextBytesSha256"),
            label,
        )
        require_int(commit["index"], i, f"{label}.index")
        require_int(commit["value"], contribution, f"{label}.value")
        require_int(commit["ciphertextBytesLen"], CIPHERTEXT_BYTES, f"{label}.ciphertextBytesLen")
        input_digests.append(digest_hex(commit["ciphertextBytesSha256"], f"{label}.ciphertextBytesSha256"))

    output = manifest["output"]
    require_fields(output, ("ciphertextBytesLen", "ciphertextBytesSha256"), "output")
    require_int(output["ciphertextBytesLen"], CIPHERTEXT_BYTES, "output.ciphertextBytesLen")
    output_digest = digest_hex(output["ciphertextBytesSha256"], "output.ciphertextBytesSha256")
    require(len(set(input_digests + [output_digest])) == len(commits) + 1, "duplicate fixture ciphertext digest")

    attestation = manifest["attestation"]
    require(type(attestation) is str, "attestation must be text")
    segments = attestation.split("; ")
    require(segments[0] == "worker umbra-preview-worker", "wrong fixture worker label")
    require(len(segments) == len(set(segments)), "duplicate attestation segment")
    # Use complete semicolon-delimited fields, never substring matches:
    # e.g. 'backend=cpu-reference-ntt-other' is not the CPU label.
    required = {
        "op=add",
        # The bridge commitment is the on-chain SHA-256 digest itself.
        "inputs=[" + ",".join(input_digests) + "]",
        "params_id=" + params_hex,
        "backend=cpu-reference-ntt",
        "commitment=sha256-ciphertext-bytes",
        "attestation-not-a-proof",
    }
    require(required.issubset(segments[1:]), "attestation fields or not-a-proof labels disagree")
    # Refuse duplicate/conflicting named metadata, even if the expected
    # value is also present. Future additional unique fields are allowed.
    keys = [segment.split("=", 1)[0] for segment in segments[1:] if "=" in segment]
    require(len(keys) == len(set(keys)), "conflicting attestation metadata")
    require(
        digest_hex(manifest["attestationSha256"], "attestationSha256") == sha256_text(attestation),
        "attestation SHA-256 does not match its text",
    )


def run_fixture(path):
    command = [
        "cargo", "run", "--locked", "--release", "-q",
        "-p", "umbra-node", "--bin", "umbra-tally-live", "--", str(path),
    ]
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, timeout=180)
    require(result.returncode == 0, f"local tally producer failed:\n{result.stdout}\n{result.stderr}")
    require(path.is_file(), "producer did not emit its temporary manifest")
    return decode_manifest(path.read_bytes())


def check_rejection(name, fixture, change):
    altered = copy.deepcopy(fixture)
    change(altered)
    try:
        validate_manifest(altered)
    except GateError:
        print(f"PASS rejects {name}")
        return
    raise GateError(f"negative case unexpectedly accepted: {name}")


def main():
    with tempfile.TemporaryDirectory(prefix="umbra-local-product-") as temp:
        first = run_fixture(Path(temp) / "first.json")
        second = run_fixture(Path(temp) / "second.json")
        validate_manifest(first)
        validate_manifest(second)
        require(first == second, "same-host fixture run is not deterministic")
        print("PASS two independent local fixture runs: 5 inputs, exact total 397, CPU reference")
        print("PASS same-host manifest determinism and SHA-256/attestation consistency")

        def bad_attestation(m, replacement):
            m["attestation"] = replacement
            m["attestationSha256"] = sha256_text(replacement)

        cases = [
            ("wrong total", lambda m: m.update(decryptedTotal=398)),
            ("boolean total", lambda m: m.update(decryptedTotal=True)),
            ("missing input", lambda m: m["commits"].pop()),
            ("reordered inputs", lambda m: m["commits"].reverse()),
            ("wrong contribution", lambda m: m["commits"][0].update(value=75)),
            ("incorrect job SHA-256", lambda m: m.update(jobIdSha256="0"*64)),
            ("inconsistent parameter identity", lambda m: m.update(paramsId=m["paramsId"] ^ 1)),
            ("parameter ID outside u64", lambda m: m.update(paramsId=2**64)),
            ("incorrect ring degree", lambda m: m.update(ringDegree=2048)),
            ("malformed ciphertext digest", lambda m: m["output"].update(ciphertextBytesSha256="x"*64)),
            ("truncated ciphertext length", lambda m: m["output"].update(ciphertextBytesLen=CIPHERTEXT_BYTES - 1)),
            ("duplicated ciphertext digest", lambda m: m["output"].update(ciphertextBytesSha256=m["commits"][0]["ciphertextBytesSha256"])),
            ("wrong input cap", lambda m: m.update(inputCap=6)),
            ("reintroduced 64-bit placeholder field", lambda m: m["commits"][0].update(bridgeCommitment="0x0000000000000000")),
            ("input digest not named by the attestation", lambda m: m["commits"][0].update(ciphertextBytesSha256="0"*64)),
            ("placeholder commitment label even after rehash", lambda m: bad_attestation(m, m["attestation"].replace("commitment=sha256-ciphertext-bytes", "commitment=placeholder-hash-not-a-proof"))),
            ("incorrect attestation digest", lambda m: m.update(attestationSha256="0"*64)),
            ("removed not-a-proof label even after rehash", lambda m: bad_attestation(m, m["attestation"].replace("; attestation-not-a-proof", ""))),
            ("false backend label even after rehash", lambda m: bad_attestation(m, m["attestation"].replace("backend=cpu-reference-ntt", "backend=cuda"))),
            ("conflicting backend fields even after rehash", lambda m: bad_attestation(m, m["attestation"] + "; backend=cuda")),
        ]
        for name, change in cases:
            check_rejection(name, first, change)
        malformed_cases = [
            ("duplicate JSON keys", b'{"jobLabel":"one","jobLabel":"two"}'),
            ("non-JSON numeric constant", b'{"n":NaN}'),
            ("invalid UTF-8", b'{"n":"\xff"}'),
            ("non-UTF-8 encoding", '{"n":1}'.encode("utf-16")),
        ]
        for name, raw in malformed_cases:
            try:
                decode_manifest(raw)
            except GateError:
                print(f"PASS rejects {name}")
            else:
                raise GateError(f"negative parser case unexpectedly accepted: {name}")

        print(f"PASS {len(cases) + len(malformed_cases)} negative product/parser scenarios")
    print("LOCAL CPU fixture only; teaching parameters; attestation-not-a-proof; no chain activity")


if __name__ == "__main__":
    main()

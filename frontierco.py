"""Fetch and benchmark the four pinned FrontierCO independent-set instances."""

import argparse
import hashlib
import json
import platform
import ssl
import subprocess
import warnings
from pathlib import Path
from time import perf_counter
from urllib.request import urlopen

import numpy as np
import pyscipopt
import scipy
import truststore
from pyscipopt import Model
from scipy.optimize import Bounds, LinearConstraint, milp
from scipy.sparse import coo_array

from benchmark import sha256

ROOT = Path(__file__).resolve().parent
LIMIT_SECONDS = 5.0
LIMIT_NODES = 1_000_000


def read_graph(data):
    """Read the FrontierCO DIMACS graph into zero-based labels."""
    n = m = 0
    edges = set()
    for line in data.splitlines():
        match line.split():
            case [] | ["c", *_]:
                continue
            case ["p", "edge", vertices, count] if not n:
                n, m = int(vertices), int(count)
                if n < 1 or m < 0:
                    raise ValueError("invalid DIMACS graph dimensions")
            case ["e", u, v] if n:
                a, b = sorted((int(u) - 1, int(v) - 1))
                if not 0 <= a < b < n or (a, b) in edges:
                    raise ValueError(f"invalid or duplicate edge: {line}")
                edges.add((a, b))
            case _:
                raise ValueError(f"invalid DIMACS record: {line}")
    if not n or len(edges) != m:
        raise ValueError("DIMACS edge count disagrees with graph")
    return n, sorted(edges)


def rust(engine, path):
    start = perf_counter()
    output = subprocess.check_output(
        [engine, "--mis", path, str(LIMIT_NODES)], text=True
    )
    seconds = perf_counter() - start
    summary, witness = output.splitlines()
    lower, upper, nodes = map(int, summary.split(","))
    solution = [int(v) - 1 for v in witness.split(",")]
    if len(solution) != lower or not 0 <= nodes <= LIMIT_NODES:
        raise ValueError("invalid Rust witness or node count")
    return (
        solution,
        upper,
        nodes,
        seconds,
        "optimal" if lower == upper else "node_limit",
    )


def highs(n, edges):
    start = perf_counter()
    row = np.repeat(np.arange(len(edges)), 2)
    col = np.asarray(edges, dtype=int).reshape(-1)
    a = coo_array((np.ones(row.size), (row, col)), shape=(len(edges), n)).tocsc()
    with warnings.catch_warnings():
        warnings.filterwarnings(
            "ignore", message="Unrecognized options detected: .*threads"
        )
        result = milp(
            -np.ones(n),
            integrality=np.ones(n),
            bounds=Bounds(0, 1),
            constraints=LinearConstraint(a, -np.inf, 1),
            options={"time_limit": LIMIT_SECONDS, "threads": 1, "mip_rel_gap": 0.0},
        )
    seconds = perf_counter() - start
    if result.status not in (0, 1):
        raise RuntimeError(f"HiGHS status {result.status}: {result.message}")
    x = [] if result.x is None else np.flatnonzero(result.x > 0.5).tolist()
    bound = result.get("mip_dual_bound")
    return (
        x,
        n if bound is None else -bound,
        result.get("mip_node_count"),
        seconds,
        "optimal" if result.status == 0 else "time_limit",
    )


def scip(n, edges, start, shared_budget=False):
    model = Model()
    model.hideOutput()
    model.setIntParam("parallel/maxnthreads", 1)
    model.setIntParam("lp/threads", 1)
    x = [model.addVar(vtype="B", obj=1) for _ in range(n)]
    model.setMaximize()
    for u, v in edges:
        model.addCons(x[u] + x[v] <= 1)
    used = perf_counter() - start if shared_budget else 0.0
    limit = max(0.0, LIMIT_SECONDS - used)
    model.setRealParam("limits/time", limit)
    model.optimize()
    seconds = perf_counter() - start
    status = model.getStatus()
    if status not in ("optimal", "timelimit"):
        raise RuntimeError(f"SCIP status {status}")
    best = model.getBestSol()
    selected = [] if best is None else [v for v, bit in enumerate(x) if best[bit] > 0.5]
    upper = min(n, model.getDualbound())
    nodes = model.getNNodes()
    version = ".".join(
        str(v)
        for v in (
            model.getMajorVersion(),
            model.getMinorVersion(),
            model.getTechVersion(),
        )
    )
    model.freeProb()
    return (
        selected,
        upper,
        nodes,
        seconds,
        "optimal" if status == "optimal" else "time_limit",
    ), version


def validate(result, n, edges, published):
    vertices, upper, nodes, seconds, status = result
    selected = set(vertices)
    if len(selected) != len(vertices) or not selected <= set(range(n)):
        raise ValueError("solver returned invalid vertex labels")
    if any(u in selected and v in selected for u, v in edges):
        raise ValueError("solver returned a conflicting pair")
    lower = len(vertices)
    upper = float(upper)
    if lower > published or not published - 1e-7 <= upper <= n + 1e-7:
        raise ValueError(
            f"solver interval [{lower}, {upper}] contradicts the reference"
        )
    if status == "optimal" and (lower != published or abs(upper - lower) > 1e-7):
        raise ValueError(
            "solver claimed optimality without a matching witness and bound"
        )
    return {
        "status": status,
        "lower_bound": lower,
        "upper_bound": upper,
        "witness": [v + 1 for v in sorted(vertices)],
        "nodes": nodes,
        "wall_seconds": seconds,
        "certified_within_budget": status == "optimal" and seconds <= LIMIT_SECONDS,
    }


def run(engine, inputs, hybrid):
    manifest = json.loads(
        (ROOT / "benchmarks/frontierco.json").read_text(encoding="utf-8")
    )
    revision = manifest["revision"]
    base = f"https://huggingface.co/datasets/CO-Bench/FrontierCO/resolve/{revision}/MIS/easy_test_instances"
    inputs.mkdir(parents=True, exist_ok=True)
    records = []
    scip_version = None
    tls = truststore.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    for name, (digest, optimum) in manifest["instances"].items():
        path = inputs / f"{name}.mis"
        url = f"{base}/{path.name}"
        if not path.exists():
            with urlopen(url, context=tls, timeout=30) as downloaded:
                data = downloaded.read(128_001)
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError(f"Hugging Face download hash mismatch: {url}")
            path.write_bytes(data)
        if sha256(path) != digest:
            raise ValueError(f"Hugging Face input hash mismatch: {path}")
        n, edges = read_graph(path.read_text(encoding="ascii"))
        start = perf_counter()
        rust_result = rust(engine, path)
        rust_record = validate(rust_result, n, edges, optimum)
        if hybrid:
            fallback = (
                rust_record["status"] != "optimal"
                and rust_record["wall_seconds"] < LIMIT_SECONDS
            )
            if fallback:
                scip_result, scip_version = scip(n, edges, start, shared_budget=True)
                scip_record = validate(scip_result, n, edges, optimum)
                best = max(
                    (scip_record, rust_record), key=lambda row: row["lower_bound"]
                )
                hybrid_record = {
                    **scip_record,
                    "lower_bound": best["lower_bound"],
                    "witness": best["witness"],
                    "upper_bound": min(
                        scip_record["upper_bound"], rust_record["upper_bound"]
                    ),
                }
            else:
                hybrid_record = rust_record
            measured = {
                "hybrid": {
                    **hybrid_record,
                    "used_scip": fallback,
                    "rust_stage": rust_record,
                }
            }
        else:
            highs_result = highs(n, edges)
            scip_result, scip_version = scip(n, edges, perf_counter())
            measured = {
                "rust": rust_record,
                "highs": validate(highs_result, n, edges, optimum),
                "scip": validate(scip_result, n, edges, optimum),
            }
        records.append(
            {
                "instance": name,
                "source": url,
                "sha256": digest,
                "vertices": n,
                "edges": len(edges),
                "published_objective": optimum,
                **measured,
            }
        )
    return {
        "dataset": "CO-Bench/FrontierCO",
        "revision": revision,
        "wall_budget_seconds": LIMIT_SECONDS,
        "rust_node_budget": LIMIT_NODES,
        "protocol": "post_hoc_hybrid" if hybrid else "standalone",
        "software": {
            "python": platform.python_version(),
            "platform": platform.platform(),
            "scipy": scipy.__version__,
            "pyscipopt": pyscipopt.__version__,
            "scip": scip_version,
            "engine_sha256": sha256(engine),
            "runner_sha256": sha256(Path(__file__)),
        },
        "instances": records,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", required=True, type=Path)
    parser.add_argument("--inputs", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument(
        "--hybrid", action="store_true", help="run the post hoc Rust-to-SCIP fallback"
    )
    args = parser.parse_args()
    result = run(args.engine.resolve(strict=True), args.inputs, args.hybrid)
    args.output.write_text(
        json.dumps(result, indent=2, allow_nan=False) + "\n", encoding="utf-8"
    )

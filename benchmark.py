"""Run the pinned QOBLIB independent-set experiment and emit a JSON result."""

import argparse
import hashlib
import io
import json
import platform
import subprocess
from pathlib import Path

import numpy as np
import scipy
from scipy.optimize import Bounds, LinearConstraint, milp

from qaoa import grid_search

ROOT = Path(__file__).resolve().parent
FIXTURE = ROOT / "benchmarks"
INSTANCE = "mammalia-kangaroo-interactions"
PENALTY = 2
GRID_STEPS = 8
SHOTS = 4096
SEED = 20261208


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def highs_reference(n, edges):
    """Solve the original binary linear model and return mask, cardinality and bound."""
    rows = np.zeros((len(edges), n))
    for row, (u, v) in enumerate(edges):
        rows[row, [u - 1, v - 1]] = 1
    result = milp(
        -np.ones(n),
        integrality=np.ones(n),
        bounds=Bounds(0, 1),
        constraints=LinearConstraint(rows, -np.inf, 1),
        options={"mip_rel_gap": 0.0},
    )
    if not result.success or result.status != 0:
        raise RuntimeError(f"HiGHS status {result.status}: {result.message}")
    x = np.rint(result.x).astype(int)
    if (
        not np.allclose(result.x, x, rtol=0, atol=1e-7)
        or not np.all((x == 0) | (x == 1))
        or np.any(rows @ x > 1)
        or not np.isclose(-result.fun, x.sum(), atol=1e-7, rtol=0)
        or not np.isclose(-result.mip_dual_bound, x.sum(), atol=1e-7, rtol=0)
    ):
        raise ValueError("HiGHS solution and bound failed independent checks")
    return {
        "status": "optimal",
        "mask": sum(1 << i for i in np.flatnonzero(x).tolist()),
        "objective": int(x.sum()),
        "upper_bound": float(-result.mip_dual_bound),
    }


def summarize(p, size, feasible, optimum, rng):
    """Use the same shot budget for a distribution and retain its raw mask counts."""
    sample = rng.choice(p.size, size=SHOTS, p=p)
    masks, counts = np.unique(sample, return_counts=True)
    accepted = sample[feasible[sample]]
    best_mask = int(accepted[np.argmax(size[accepted])]) if accepted.size else None
    best_size = int(size[best_mask]) if best_mask is not None else None
    feasible_mass = float(p[feasible].sum())
    return {
        "exact_feasible_probability": feasible_mass,
        "exact_optimum_probability": float(p[feasible & (size == optimum)].sum()),
        "exact_mean_size_given_feasible": (
            float(p[feasible] @ size[feasible] / feasible_mass)
            if feasible_mass
            else None
        ),
        "feasible_shots": int(accepted.size),
        "optimal_shots": int(np.count_nonzero(size[accepted] == optimum)),
        "best_feasible_mask": best_mask,
        "best_feasible_size": best_size,
        "absolute_gap": optimum - best_size if best_size is not None else None,
        "histogram": dict(zip(masks.tolist(), counts.tolist(), strict=True)),
    }


def run(engine):
    graph = FIXTURE / f"{INSTANCE}.gph"
    witness = FIXTURE / f"{INSTANCE}.opt.sol"
    source = json.loads((FIXTURE / "kangaroo.json").read_text(encoding="utf-8"))
    for path, key in [(graph, "graph_sha256"), (witness, "witness_sha256")]:
        if sha256(path) != source[key]:
            raise ValueError(f"pinned input changed: {path.name}")

    output = subprocess.check_output([engine.resolve(), graph, str(PENALTY)])
    header, _, scores = output.partition(b"\n")
    mask, best, visited, pruned = map(int, header.split(b","))
    size, conflicts, energy = np.loadtxt(
        io.BytesIO(scores), delimiter=",", dtype=np.int64, unpack=True
    )
    n = size.size.bit_length() - 1
    masks = np.arange(size.size, dtype=np.uint32)
    edges = []
    for line in graph.read_text(encoding="utf-8").splitlines():
        kind, *fields = line.split()
        if kind == "p":
            _, vertex_count, edge_count = fields
        elif kind == "e":
            u, v = map(int, fields)
            edges.append((u, v))
    if n != int(vertex_count) or size.size != 1 << n or len(edges) != int(edge_count):
        raise ValueError("Rust enumeration dimensions disagree with the graph")

    # Reconstruct the original binary rows independently of Rust's edge masks.
    selected = ((masks[:, None] >> np.arange(n, dtype=np.uint32)) & 1).astype(bool)
    row_conflicts = np.zeros(size.shape, dtype=np.int64)
    for u, v in edges:
        row_conflicts += selected[:, u - 1] & selected[:, v - 1]
    if not np.array_equal(size, selected.sum(axis=1)) or not np.array_equal(
        conflicts, row_conflicts
    ):
        raise ValueError("Rust scores disagree with the original binary rows")

    feasible = conflicts == 0
    optimum = int(size[feasible].max())
    reference = highs_reference(n, edges)
    lines = witness.read_text(encoding="utf-8").splitlines()
    published = int(
        next(s.split("=")[1] for s in lines if s.startswith("# Objective value ="))
    )
    vertices = [int(s) for s in lines if s and not s.startswith("#")]
    if (
        len(vertices) != published
        or len(set(vertices)) != published
        or not all(1 <= u <= n for u in vertices)
    ):
        raise ValueError("published witness has invalid cardinality or labels")
    witness_mask = sum(1 << (u - 1) for u in vertices)
    if (
        not feasible[witness_mask]
        or optimum != reference["objective"]
        or optimum != published
    ):
        raise ValueError("classical optimum and published witness disagree")

    if not np.array_equal(energy, -size + PENALTY * row_conflicts):
        raise ValueError("Rust QUBO energies disagree with the stated formulation")
    if not 0 <= mask < size.size or energy[mask] != best or best != int(energy.min()):
        raise ValueError(
            "branch-and-bound witness disagrees with exhaustive QUBO enumeration"
        )
    minimizers = energy == energy.min()
    if np.any(minimizers & ~feasible) or np.any(size[minimizers] != optimum):
        raise ValueError(
            "QUBO minimizers disagree with the exact independent set optimum"
        )
    mean, gamma, beta, p = grid_search(energy, GRID_STEPS)
    rng_uniform, rng_qaoa = np.random.SeedSequence(SEED).spawn(2)
    uniform = np.full(size.size, 1.0 / size.size)
    return {
        "schema_version": 1,
        "instance": {"id": INSTANCE, "vertices": n, "edges": len(edges), **source},
        "software": {
            "python": platform.python_version(),
            "numpy": np.__version__,
            "scipy": scipy.__version__,
            "engine_sha256": sha256(engine),
            "runner_sha256": sha256(Path(__file__)),
            "simulator_sha256": sha256(ROOT / "qaoa.py"),
        },
        "protocol": {
            "penalty": PENALTY,
            "backend": "noiseless statevector",
            "depth": 1,
            "grid_points_per_angle": GRID_STEPS,
            "shots_per_method": SHOTS,
            "seed": SEED,
            "rng": "PCG64 (uniform child 0, QAOA child 1)",
        },
        "exact": {
            "status": "optimal",
            "assignments_checked": size.size,
            "objective": optimum,
            "optimal_assignments": int(np.count_nonzero(feasible & (size == optimum))),
            "published_witness_mask": witness_mask,
        },
        "highs": reference,
        "qubo_branch_and_bound": {
            "status": "optimal",
            "mask": mask,
            "energy": best,
            "visited_nodes": visited,
            "pruned_nodes": pruned,
        },
        "uniform": summarize(
            uniform, size, feasible, optimum, np.random.default_rng(rng_uniform)
        ),
        "qaoa": {
            "gamma": gamma,
            "beta": beta,
            "expected_energy": mean,
            **summarize(p, size, feasible, optimum, np.random.default_rng(rng_qaoa)),
        },
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--engine", required=True, type=Path, help="compiled Rust executable"
    )
    parser.add_argument(
        "--output", type=Path, help="result path, or stdout when omitted"
    )
    args = parser.parse_args()
    report = json.dumps(run(args.engine), indent=2, allow_nan=False) + "\n"
    if args.output is None:
        print(report, end="")
    else:
        args.output.write_text(report, encoding="utf-8", newline="\n")

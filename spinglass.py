"""Certified 3D Edwards–Anderson ground states: data, competitors and checks.

Problem and protocol: docs/SPINGLASS.md. Legend: L lattice side, N = L³ spins, m = 3N
edges (i, j) with coupling J; w = −round(10⁶ J), divided by its gcd, are the Max-Cut
weights every solver receives; a run reports (lower, upper) on the maximum cut and a witness side vector.

Commands
  fetch DATA            download the pinned QQA4CO ea3d files, check hashes, check the
                        generator reproduces them, write development and held-out instances
  run DATA SOLVER SET   run one solver on a set and append JSON lines to DATA/runs.jsonl;
                        instances already there at the same budget are skipped (resume)
  check DATA            recompute every witness from the .npz and cross-check bounds
"""

import argparse
import hashlib
import itertools
import json
import pathlib
import sys
import urllib.request

import numpy as np

import solvers

REV = "88c7301a90eb428e9e992b1b35e616dd9946686a"
HF = f"https://huggingface.co/datasets/Yuma-Ichikawa/qqa4co-bench/resolve/{REV}/ea3d/"
GENERATOR = "https://github.com/Yuma-Ichikawa/QQA4CO/blob/7fb7df2e9ccf7e51a94bfb6a088646ec91cdad12/scripts/generate_ea3d_instances.py"
SCALE = 10**6
CELLS = [(d, L) for d in ("gaussian", "bimodal") for L in (4, 6, 8)]
SETS = {
    "dev": [1, 1001, 1002, 1003, 1004, 1005],
    "heldout": [2, 3, 4, 5, 6, 7, 8, 9, 10],
}
SOURCES = pathlib.Path(__file__).with_name("benchmarks") / "ea3d_sources.json"


def lattice(L):
    """Edges (i < j) of the periodic L³ lattice in the upstream generator's order."""
    out = []
    for x, y, z in itertools.product(range(L), repeat=3):
        a = (x * L + y) * L + z
        for dx, dy, dz in ((1, 0, 0), (0, 1, 0), (0, 0, 1)):
            b = (((x + dx) % L) * L + (y + dy) % L) * L + (z + dz) % L
            out.append((min(a, b), max(a, b)))
    return out


def couplings(L, dist, seed):
    """J for one instance, drawn exactly as the upstream generator draws it."""
    rng = np.random.default_rng(seed)
    m = 3 * L**3
    if dist == "gaussian":
        return rng.standard_normal(m).astype(np.float64)
    return rng.choice([-1.0, 1.0], size=m).astype(np.float64)


def name(dist, L, seed):
    return f"{dist}-L{L}-s{seed:04d}"


def instances(data, which):
    return [
        data / "instances" / f"{name(d, L, s)}.npz"
        for d, L in CELLS
        for s in SETS[which]
    ]


def weights(J):
    """w = −round(10⁶ J) / g, g = gcd of the rounded weights.

    Every cut is a multiple of g, so dividing by it lets each solver close the last
    gap by integrality: bimodal weights become ±1 (g = 10⁶), Gaussian ones keep g = 1."""
    w = -np.rint(J * SCALE).astype(np.int64)
    return w // np.gcd.reduce(np.abs(w))


def load(path):
    z = np.load(path)
    i, j, J = z["i"].astype(np.int64), z["j"].astype(np.int64), z["J"]
    return int(z["L"]), i, j, J, weights(J)


def fetch(data):
    """Download, verify and write instances; the generator must reproduce seeds 1–5."""
    import truststore

    truststore.inject_into_ssl()
    sources = json.loads(SOURCES.read_text())
    (data / "instances").mkdir(parents=True, exist_ok=True)
    for rel, sha in sources["files"].items():
        dest = data / "hf" / rel
        if not dest.exists() or hashlib.sha256(dest.read_bytes()).hexdigest() != sha:
            dest.parent.mkdir(parents=True, exist_ok=True)
            with urllib.request.urlopen(HF + rel) as r:
                dest.write_bytes(r.read())
        got = hashlib.sha256(dest.read_bytes()).hexdigest()
        if got != sha:
            sys.exit(f"{rel}: sha256 {got} != pinned {sha}")
    for dist, L in CELLS:
        edges = np.array(lattice(L), dtype=np.int32)
        for seed in sorted({s for v in SETS.values() for s in v}):
            J = couplings(L, dist, seed)
            if seed <= 5:
                z = np.load(data / "hf" / dist / f"L{L}" / f"{seed:04d}.npz")
                same = (
                    np.array_equal(z["i"], edges[:, 0])
                    and np.array_equal(z["j"], edges[:, 1])
                    and np.array_equal(z["J"], J)
                    and int(z["L"]) == L
                    and str(z["dist"]) == dist
                )
                if not same:
                    sys.exit(f"generator does not reproduce {dist} L{L} seed {seed}")
            path = data / "instances" / f"{name(dist, L, seed)}.npz"
            np.savez_compressed(
                path, i=edges[:, 0], j=edges[:, 1], J=J, L=np.int32(L), dist=dist
            )
            w = weights(J)
            rows = [f"{L**3} {len(w)}"] + [
                f"{a + 1} {b + 1} {c}" for (a, b), c in zip(edges, w)
            ]
            path.with_suffix(".txt").write_text("\n".join(rows) + "\n")
    print(
        f"verified {len(sources['files'])} files; generator reproduces published seeds 1-5"
    )


def targets(data):
    """Certified optimum per instance from any exact run (lower = upper)."""
    if not (data / "runs.jsonl").exists():
        return {}
    rows, _ = check(data)
    return {r["instance"]: r["lower"] for r in rows if solvers.certified(r)}


def run(data, solver, which, seconds, engine, only=None, jobs=1):
    """solvers.run on the set's instances; certified optima of earlier runs are the
    heuristics' targets."""
    paths = [
        p.with_suffix(".txt")
        for p in instances(data, which)
        if not only or only in p.stem
    ]
    solvers.run(
        data / "runs.jsonl",
        solver,
        paths,
        seconds,
        engine,
        targets(data),
        {"set": which},
        jobs,
    )


def check(data):
    """Recompute every witness on the integer and real couplings; cross-check bounds."""
    runs = [json.loads(line) for line in (data / "runs.jsonl").read_text().splitlines()]
    best = {}
    graphs = {}
    for r in runs:
        if not solvers.has_witness(r):
            continue
        name = r["instance"]
        if name not in graphs:
            graphs[name] = load(data / "instances" / f"{name}.npz")
        L, i, j, J, w = graphs[name]
        solvers.validate_witness(L**3, r["sides"])
        s = np.array([c == "1" for c in r["sides"]])
        cut = s[i] != s[j]
        if int(w[cut].sum()) != r["lower"]:
            sys.exit(
                f"{r['solver']} {r['instance']}: witness value {int(w[cut].sum())} != {r['lower']}"
            )
        r["energy"] = float(-(J * np.where(cut, -1.0, 1.0)).sum())
        b = best.setdefault(r["instance"], [None, None])
        b[0] = r["lower"] if b[0] is None else max(b[0], r["lower"])
        if r.get("upper") is not None:
            b[1] = r["upper"] if b[1] is None else min(b[1], r["upper"])
    bad = [k for k, (lo, up) in best.items() if up is not None and lo > up]
    if bad:
        sys.exit(f"a witness exceeds a proven bound on {bad}")
    print(
        f"{len(runs)} runs: every witness recomputes; no witness exceeds any proven bound"
    )
    return runs, best


def main():
    p = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    p.add_argument("command", choices=["fetch", "run", "check"])
    p.add_argument("data", type=pathlib.Path)
    p.add_argument("solver", nargs="?")
    p.add_argument("set", nargs="?", choices=list(SETS))
    p.add_argument("--seconds", type=float, default=300)
    p.add_argument("--engine", default="target/release/quantum-optimization-factory")
    p.add_argument("--only", help="substring filter on instance names")
    p.add_argument(
        "--jobs",
        type=int,
        default=1,
        help="instances solved at once (one-core solvers)",
    )
    a = p.parse_args()
    if a.command == "fetch":
        fetch(a.data)
    elif a.command == "run":
        run(a.data, a.solver, a.set, a.seconds, a.engine, a.only, a.jobs)
    else:
        check(a.data)


if __name__ == "__main__":
    main()

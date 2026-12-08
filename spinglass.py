"""Certified 3D Edwards–Anderson ground states: data, competitors and checks.

Problem and protocol: docs/SPINGLASS.md. Legend: L lattice side, N = L³ spins, m = 3N
edges (i, j) with coupling J; w = −round(10⁶ J) are the Max-Cut weights every solver
receives; a run reports (lower, upper) on the maximum cut and a witness side vector.

Commands
  fetch DATA            download the pinned QQA4CO ea3d files, check hashes, check the
                        generator reproduces them, write development and held-out instances
  run DATA SOLVER SET   run one solver on a set and append JSON lines to DATA/runs.jsonl
  check DATA            recompute every witness from the .npz and cross-check bounds
"""

import argparse
import hashlib
import itertools
import json
import os
import pathlib
import platform
import subprocess
import sys
import time
import urllib.request

import numpy as np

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


def load(path):
    z = np.load(path)
    i, j, J = z["i"].astype(np.int64), z["j"].astype(np.int64), z["J"]
    return int(z["L"]), i, j, J, -np.rint(J * SCALE).astype(np.int64)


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
            w = -np.rint(J * SCALE).astype(np.int64)
            rows = [f"{L**3} {len(w)}"] + [
                f"{a + 1} {b + 1} {c}" for (a, b), c in zip(edges, w)
            ]
            path.with_suffix(".txt").write_text("\n".join(rows) + "\n")
    print(
        f"verified {len(sources['files'])} files; generator reproduces published seeds 1-5"
    )


def edge_model(i, j, w):
    """Rows of the edge formulation: x_e ≤ y_u + y_v, x_e ≤ 2 − y_u − y_v for w > 0,
    x_e ≥ y_u − y_v, x_e ≥ y_v − y_u for w ≤ 0; y_0 = 0 removes the mirror symmetry."""
    return [
        (k, a, b, c)
        for k, (a, b, c) in enumerate(zip(i.tolist(), j.tolist(), w.tolist()))
    ]


def run_scip(path, seconds):
    from pyscipopt import Model

    L, i, j, _, w = load(path)
    n = L**3
    m = Model()
    m.hideOutput()
    y = [m.addVar(vtype="B", ub=0 if v == 0 else 1) for v in range(n)]
    x = []
    for _, a, b, c in edge_model(i, j, w):
        e = m.addVar(vtype="B", obj=c)
        if c > 0:
            m.addCons(e <= y[a] + y[b])
            m.addCons(e <= 2 - y[a] - y[b])
        else:
            m.addCons(e >= y[a] - y[b])
            m.addCons(e >= y[b] - y[a])
        x.append(e)
    m.setMaximize()
    for key, value in {
        "limits/time": seconds,
        "limits/gap": 0.0,
        "limits/absgap": 0.5,
        "parallel/maxnthreads": 1,
        "randomization/randomseedshift": 0,
    }.items():
        m.setParam(key, value)
    t = time.perf_counter()
    m.optimize()
    wall = time.perf_counter() - t
    sols = sorted(m.getSols(), key=m.getSolTime)
    trace, best = [], None
    for s in sols:
        v = round(m.getSolObjVal(s))
        if best is None or v > best:
            best = v
            trace.append((round(m.getSolTime(s), 3), v))
    sol = m.getBestSol()
    sides = "".join("1" if m.getSolVal(sol, v) > 0.5 else "0" for v in y)
    upper = int(np.floor(m.getDualbound() + 1e-6))
    return {
        "lower": round(m.getObjVal()),
        "upper": upper,
        "seconds": wall,
        "trace": trace,
        "sides": sides,
        "status": m.getStatus(),
        "nodes": m.getNNodes(),
        "version": f"SCIP {m.version()}",
    }


def run_highs(path, seconds):
    import highspy

    L, i, j, _, w = load(path)
    n, mm = L**3, len(w)
    h = highspy.Highs()
    for k, v in {
        "output_flag": False,
        "time_limit": float(seconds),
        "mip_rel_gap": 0.0,
        "mip_abs_gap": 0.5,
        "threads": 1,
        "random_seed": 0,
    }.items():
        h.setOptionValue(k, v)
    inf = highspy.kHighsInf
    for v in range(n):
        h.addVar(0, 0 if v == 0 else 1)
    for c in w.tolist():
        h.addVar(0, 1)
    h.changeColsIntegrality(
        n + mm, np.arange(n + mm, dtype=np.int32), np.ones(n + mm, dtype=np.uint8)
    )
    for k, a, b, c in edge_model(i, j, w):
        h.changeColCost(n + k, c)
        idx = np.array([n + k, a, b], dtype=np.int32)
        if c > 0:
            h.addRow(-inf, 0, 3, idx, np.array([1.0, -1, -1]))
            h.addRow(-inf, 2, 3, idx, np.array([1.0, 1, 1]))
        else:
            h.addRow(0, inf, 3, idx, np.array([1.0, -1, 1]))
            h.addRow(0, inf, 3, idx, np.array([1.0, 1, -1]))
    h.changeObjectiveSense(highspy.ObjSense.kMaximize)
    trace = []
    t = time.perf_counter()

    def improved(e):
        trace.append(
            (
                round(time.perf_counter() - t, 3),
                round(e.data_out.objective_function_value),
            )
        )

    h.cbMipImprovingSolution.subscribe(improved)
    h.run()
    wall = time.perf_counter() - t
    info, col = h.getInfo(), h.getSolution().col_value
    sides = "".join("1" if col[v] > 0.5 else "0" for v in range(n))
    return {
        "lower": round(info.objective_function_value),
        "upper": int(np.floor(info.mip_dual_bound + 1e-6)),
        "seconds": wall,
        "trace": trace,
        "sides": sides,
        "status": str(h.getModelStatus()),
        "nodes": int(info.mip_node_count),
        "version": f"HiGHS {h.version()}",
    }


def run_qof(path, seconds, engine, shrink=16, anneal=0):
    t = time.perf_counter()
    out = subprocess.run(
        [
            engine,
            "--maxcut",
            str(path.with_suffix(".txt")),
            str(seconds),
            str(shrink),
            str(anneal),
            str(2**62),
        ],
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split("\n")
    wall = time.perf_counter() - t
    head = out[0].split(",")
    lower, upper, nodes, rounds, cuts = map(int, head[:5])
    split = dict(zip(("lp", "heuristic", "separation"), map(float, head[6:9])))
    trace = [(float(a), int(b)) for a, b in (p.split(":") for p in out[1].split(";"))]
    return {
        "lower": lower,
        "upper": upper,
        "seconds": wall,
        "trace": trace,
        "sides": out[2].strip(),
        "nodes": nodes,
        "rounds": rounds,
        "cuts": cuts,
        "split": split,
        "status": "optimal" if lower == upper else "limit",
        "version": f"qof {engine_version(engine)}",
        "config": {"shrink": shrink, "anneal": anneal},
    }


def run_dwave(path, seconds):
    """D-Wave's simulated annealing with default schedule; reads double while time remains."""
    import dwave.samplers

    L, i, j, _, w = load(path)
    Jp = {
        (int(a), int(b)): -int(c) for a, b, c in zip(i, j, w)
    }  # J′ = −w, H′ = −Σ J′ s s
    ising = {k: -v for k, v in Jp.items()}  # dimod minimises Σ J s s
    sampler, t, trace, best, reads, seed = (
        dwave.samplers.SimulatedAnnealingSampler(),
        time.perf_counter(),
        [],
        None,
        1,
        0,
    )
    s = {v: -1 for v in range(L**3)}
    W = int(w.sum())
    while time.perf_counter() - t < seconds:
        ss = sampler.sample_ising({}, ising, num_reads=reads, seed=seed)
        e = round(ss.first.energy)  # H′(s) = W − 2C
        cut = (W - e) // 2
        if best is None or cut > best:
            best, s = cut, ss.first.sample
            trace.append((round(time.perf_counter() - t, 3), cut))
        reads, seed = min(2 * reads, 1024), seed + 1
    sides = "".join("1" if s[v] > 0 else "0" for v in range(L**3))
    return {
        "lower": best,
        "upper": None,
        "seconds": time.perf_counter() - t,
        "trace": trace,
        "sides": sides,
        "status": "heuristic",
        "version": f"dwave-samplers {dwave.samplers.__version__}",
    }


def engine_version(engine):
    return hashlib.sha256(pathlib.Path(engine).read_bytes()).hexdigest()[:12]


def run(data, solver, which, seconds, engine, only=None):
    rows = []
    for path in instances(data, which):
        if only and only not in path.stem:
            continue
        if solver == "scip":
            r = run_scip(path, seconds)
        elif solver == "highs":
            r = run_highs(path, seconds)
        elif solver == "dwave-sa":
            r = run_dwave(path, seconds)
        else:
            shrink, anneal = {
                "qof": (16, 0),
                "qof-tree": (1, 0),
                "qof-noheur": (0, 0),
                "qof-anneal": (16, 200),
            }[solver]
            r = run_qof(path, seconds, engine, shrink, anneal)
        r.update(
            instance=path.stem,
            solver=solver,
            set=which,
            budget=seconds,
            host=f"{platform.system()} {platform.machine()} {platform.processor()} cpus={os.cpu_count()}",
        )
        print(
            json.dumps(
                {k: r[k] for k in ("instance", "solver", "lower", "upper", "seconds")}
            ),
            flush=True,
        )
        rows.append(r)
        with open(data / "runs.jsonl", "a") as f:
            f.write(json.dumps(r) + "\n")
    return rows


def check(data):
    """Recompute every witness on the integer and real couplings; cross-check bounds."""
    runs = [json.loads(line) for line in (data / "runs.jsonl").read_text().splitlines()]
    best = {}
    for r in runs:
        _, i, j, J, w = load(data / "instances" / f"{r['instance']}.npz")
        s = np.array([c == "1" for c in r["sides"]])
        cut = s[i] != s[j]
        if int(w[cut].sum()) != r["lower"]:
            sys.exit(
                f"{r['solver']} {r['instance']}: witness value {int(w[cut].sum())} != {r['lower']}"
            )
        r["energy"] = float(-(J * np.where(cut, -1.0, 1.0)).sum())
        b = best.setdefault(r["instance"], [None, None])
        b[0] = max(b[0] or r["lower"], r["lower"])
        if r.get("upper") is not None:
            b[1] = min(b[1] or r["upper"], r["upper"])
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
    a = p.parse_args()
    if a.command == "fetch":
        fetch(a.data)
    elif a.command == "run":
        run(a.data, a.solver, a.set, a.seconds, a.engine, a.only)
    else:
        check(a.data)


if __name__ == "__main__":
    main()

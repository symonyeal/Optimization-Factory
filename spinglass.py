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
import concurrent.futures
import hashlib
import itertools
import json
import os
import pathlib
import platform
import re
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


def cut(i, j, w, sides):
    """Weight of the cut that a 0/1 side string defines.

    The MIP runners report this rather than the MIP objective. Under a time limit the
    incumbent's x_e can sit below the cut indicator (for w > 0, x_e is only bounded
    above), so the sides can give a larger, equally valid, lower bound."""
    s = np.array([c == "1" for c in sides])
    return int(w[s[i] != s[j]].sum())


def edge_model(i, j, w):
    """Rows of the edge formulation: x_e ≤ y_u + y_v, x_e ≤ 2 − y_u − y_v for w > 0,
    x_e ≥ y_u − y_v, x_e ≥ y_v − y_u for w ≤ 0; y_0 = 0 removes the mirror symmetry."""
    return [
        (k, a, b, c)
        for k, (a, b, c) in enumerate(zip(i.tolist(), j.tolist(), w.tolist()))
    ]


def run_scip(path, seconds, threads=1):
    """SCIP on the edge model; threads > 1 races that many settings (concurrent solve)."""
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
        "parallel/maxnthreads": threads,
        "randomization/randomseedshift": 0,
    }.items():
        m.setParam(key, value)
    t = time.perf_counter()
    if threads == 1:
        m.optimize()
    else:
        m.solveConcurrent()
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
        "lower": cut(i, j, w, sides),
        "upper": upper,
        "seconds": wall,
        "trace": trace,
        "sides": sides,
        "status": m.getStatus(),
        "nodes": m.getNNodes(),
        "version": f"SCIP {m.version()}",
    }


def run_highs(path, seconds, threads=1):
    import highspy

    L, i, j, _, w = load(path)
    n, mm = L**3, len(w)
    h = highspy.Highs()
    for k, v in {
        "output_flag": False,
        "time_limit": float(seconds),
        "mip_rel_gap": 0.0,
        "mip_abs_gap": 0.5,
        "threads": threads,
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
        "lower": cut(i, j, w, sides),
        "upper": int(np.floor(info.mip_dual_bound + 1e-6)),
        "seconds": wall,
        "trace": trace,
        "sides": sides,
        "status": str(h.getModelStatus()),
        "nodes": int(info.mip_node_count),
        "version": f"HiGHS {h.version()}",
    }


def run_qof(path, seconds, engine, shrink=16, anneal=0, threads=1):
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
            str(threads),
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
        "retries": int(head[9]),
        "threads": int(head[10]),
        "split": split,
        "status": "optimal" if lower == upper else "limit",
        "version": f"qof {engine_version(engine)}",
        "config": {"shrink": shrink, "anneal": anneal},
    }


def run_biqbin(path, seconds, engine, procs=3):
    """BiqBin (SDP branch-and-bound, Gusmeroli et al. 2022) through its C executable.

    It needs ≥ 3 MPI processes (one master, the rest workers); the one-core protocol
    gives it 3, so it has two working cores where every other solver has one. It checks
    its time limit between nodes only: a run still in its root bound at 3·budget + 60 s
    is killed. Killed and failed runs are recorded with no bound."""
    work = pathlib.Path(engine).parent / "runs"
    work.mkdir(exist_ok=True)
    graph = work / path.with_suffix(".txt").name
    graph.write_bytes(path.with_suffix(".txt").read_bytes())
    for old in work.glob(graph.name + ".output*"):
        old.unlink()
    params = pathlib.Path(engine).parent / "params"
    text = re.sub(
        r"time_limit\s*=\s*\d+", f"time_limit = {int(seconds)}", params.read_text()
    )
    (work / "params").write_text(text)
    env = dict(
        os.environ,
        OPENBLAS_NUM_THREADS="1",
        GOTO_NUM_THREADS="1",
        OMP_NUM_THREADS="1",
        OMPI_MCA_rmaps_base_oversubscribe="1",  # Open MPI: cores + 1 processes on the runner
    )
    t = time.perf_counter()
    failed = {"lower": None, "upper": None, "sides": None, "version": "BiqBin ceec5f2e"}
    try:
        done = subprocess.run(
            [
                "mpirun",
                "-n",
                str(procs),
                engine,
                str(graph),
                str(work / "params"),
            ],
            capture_output=True,
            text=True,
            env=env,
            timeout=3 * seconds + 60,
            check=False,
        )
    except subprocess.TimeoutExpired:
        return failed | {"seconds": time.perf_counter() - t, "status": "killed"}
    if done.returncode != 0:  # recorded as a failed run, with its evidence
        report = graph.with_name(graph.name + ".output")
        tail = report.read_text()[-600:] if report.exists() else ""
        print(done.stdout[-800:], done.stderr[-800:], tail, file=sys.stderr)
        return failed | {
            "seconds": time.perf_counter() - t,
            "status": f"exit {done.returncode}",
            "stderr": done.stderr[-800:],
            "report": tail,
        }
    wall = time.perf_counter() - t
    out = dict(
        line.split(" = ", 1)
        for line in graph.with_name(graph.name + ".output").read_text().splitlines()
        if " = " in line
    )
    L, *_ = load(path)
    chosen = {int(v) - 1 for v in out["Solution"].strip("( )").split()}
    sides = "".join("1" if v in chosen else "0" for v in range(L**3))
    solved = "Maximum value" in out
    return {
        "lower": round(float(out["Maximum value" if solved else "Best value"])),
        "upper": round(float(out["Maximum value"]))
        if solved
        else int(np.floor(float(out["Root node bound"]) + 1e-6)),
        "seconds": wall,
        "sides": sides,
        "status": "optimal" if solved else "limit",
        "nodes": int(out["Nodes"]),
        "version": "BiqBin ceec5f2e",
    }


def run_dwave(path, seconds, target):
    """D-Wave's simulated annealing with default schedule; reads double until the cut
    reaches target or time runs out."""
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
    while (best is None or best < target) and time.perf_counter() - t < seconds:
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


def run_sa(path, seconds, engine, target, threads=1):
    """The factory's annealing restarts (--anneal) until the cut reaches target."""
    out = subprocess.run(
        [
            engine,
            "--anneal",
            str(path.with_suffix(".txt")),
            str(seconds),
            str(target),
            str(threads),
        ],
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split("\n")
    best, wall, restarts = out[0].split(",")
    return {
        "lower": int(best),
        "upper": None,
        "seconds": float(wall),
        "trace": [
            (float(a), int(b)) for a, b in (p.split(":") for p in out[1].split(";"))
        ],
        "sides": out[2].strip(),
        "restarts": int(restarts),
        "status": "heuristic",
        "version": f"qof {engine_version(engine)}",
    }


def targets(data):
    """Certified optimum per instance from any exact run (lower = upper)."""
    runs = data / "runs.jsonl"
    rows = (
        [json.loads(x) for x in runs.read_text().splitlines()] if runs.exists() else []
    )
    return {
        r["instance"]: r["lower"]
        for r in rows
        if r["upper"] is not None and r["lower"] == r["upper"]
    }


def engine_version(engine):
    return hashlib.sha256(pathlib.Path(engine).read_bytes()).hexdigest()[:12]


def run(data, solver, which, seconds, engine, only=None, jobs=1):
    """Run solver on every instance of the set not yet in DATA/runs.jsonl at this budget.

    A row is appended as each instance finishes, so an interrupted run resumes where it
    stopped. jobs > 1 solves that many instances at once; it is meant for one-core
    solvers, records jobs in each row, and shares memory bandwidth between them."""
    runs = data / "runs.jsonl"
    done = {
        (r["instance"], r["solver"], r["budget"])
        for r in map(json.loads, runs.read_text().splitlines() if runs.exists() else [])
    }
    goal = targets(data)
    todo = [
        p
        for p in instances(data, which)
        if (not only or only in p.stem) and (p.stem, solver, seconds) not in done
    ]
    with concurrent.futures.ProcessPoolExecutor(jobs) as pool:
        futures = [
            pool.submit(solve, p, solver, seconds, engine, goal.get(p.stem))
            for p in todo
        ]
        for f in concurrent.futures.as_completed(futures):
            r = f.result() | {"set": which, "jobs": jobs}
            print(
                json.dumps(
                    {
                        k: r[k]
                        for k in ("instance", "solver", "lower", "upper", "seconds")
                    }
                ),
                flush=True,
            )
            with open(runs, "a") as out:
                out.write(json.dumps(r) + "\n")


def solve(path, solver, seconds, engine, target):
    """One run of solver on one instance, as a row of runs.jsonl."""
    cores = os.cpu_count() or 1
    goal = 2**62 if target is None else target
    if solver in ("scip", "scip-par"):
        r = run_scip(path, seconds, 1 if solver == "scip" else cores)
    elif solver in ("highs", "highs-par"):
        r = run_highs(path, seconds, 1 if solver == "highs" else cores)
    elif solver == "dwave-sa":
        r = run_dwave(path, seconds, goal)
    elif solver in ("sa", "sa-par"):
        r = run_sa(path, seconds, engine, goal, 1 if solver == "sa" else 0)
    elif solver in ("biqbin", "biqbin-par"):
        r = run_biqbin(path, seconds, engine, 3 if solver == "biqbin" else cores + 1)
    else:
        shrink, anneal = {
            "qof": (16, 0),
            "qof-tree": (1, 0),
            "qof-noheur": (0, 0),
            "qof-anneal": (16, 200),
            "qof-par": (16, 0),
        }[solver]
        r = run_qof(
            path, seconds, engine, shrink, anneal, 0 if solver == "qof-par" else 1
        )  # threads 0: every core
    return r | {
        "instance": path.stem,
        "solver": solver,
        "budget": seconds,
        "target": target,
        "host": f"{platform.system()} {platform.machine()} {platform.processor()} cpus={cores}",
    }


def check(data):
    """Recompute every witness on the integer and real couplings; cross-check bounds."""
    runs = [json.loads(line) for line in (data / "runs.jsonl").read_text().splitlines()]
    best = {}
    for r in runs:
        if r["sides"] is None:
            continue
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

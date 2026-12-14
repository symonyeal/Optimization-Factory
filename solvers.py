"""Exact and heuristic Max-Cut solvers run on one instance file, and the resumable runner.

Every solver reads the same rudy file: `n m`, then m lines `u v w` (one-based vertices,
integer weights). Legend: n vertices, edges (i, j) zero-based with weight w; a run reports
(lower, upper) on the maximum cut, a witness side string over the n vertices, and its
incumbent trace [(seconds, value)]. Benchmarks (spinglass.py, biqmac.py) own their data,
instance names and checks; they call `run`.
"""

import concurrent.futures
import hashlib
import json
import os
import pathlib
import platform
import re
import subprocess
import sys
import time

import numpy as np


def read(path):
    """n, i, j, w of a rudy file."""
    t = np.array(pathlib.Path(path).read_text().split(), dtype=np.int64)
    n, m = t[:2]
    i, j, w = t[2:].reshape(-1, 3).T
    if n < 0 or len(w) != m:
        raise ValueError(f"{path}: invalid header {n} {m} for {len(w)} edges")
    if np.any((i < 1) | (i > n) | (j < 1) | (j > n) | (i == j)):
        raise ValueError(f"{path}: invalid edge endpoints")
    return int(n), i - 1, j - 1, w


def has_witness(row):
    """Failed runs may omit both the incumbent and its witness."""
    if (row["lower"] is None) != (row["sides"] is None):
        raise ValueError("incumbent and witness must be present together")
    return row["sides"] is not None


def certified(row):
    """Matching bounds on a run with an incumbent. Check the model separately."""
    return has_witness(row) and row["lower"] == row["upper"]


def validate_witness(n, sides):
    """Check the complete assignment, including isolated vertices."""
    if not isinstance(sides, str) or len(sides) != n or set(sides) - {"0", "1"}:
        raise ValueError(f"expected a binary witness of length {n}")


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

    n, i, j, w = read(path)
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

    n, i, j, w = read(path)
    mm = len(w)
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


# Default SDP parts, chosen on the Biq Mac dev set (docs/BIQMAC.md, 2026-12-11).
SDP_PARTS = "warm"


def dense(path):
    """The SDP bound's domain: edge density 2m/(n(n-1)) >= 1/4 and n <= 1000.

    Chosen on the Biq Mac dev set (docs/BIQMAC.md, 2026-12-11): every threshold from 0.15
    to 0.35 certifies the same number of instances there.
    """
    n, m = map(int, pathlib.Path(path).read_text().split(None, 2)[:2])
    return 4 * 2 * m >= n * (n - 1) and n <= 1000


def run_qof(path, seconds, engine, shrink=16, anneal=0, threads=1, sdp=None):
    """The factory engine; `sdp` None runs the LP bound, else the SDP bound with these parts."""
    t = time.perf_counter()
    args = (
        ["--sdp", str(path), str(seconds), str(2**62), str(threads), sdp]
        if sdp is not None
        else [
            "--maxcut",
            str(path),
            str(seconds),
            str(shrink),
            str(anneal),
            str(2**62),
            str(threads),
        ]
    )
    out = subprocess.run(
        [engine, *args],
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
        "config": {"bound": "sdp", "parts": sdp}
        if sdp is not None
        else {"shrink": shrink, "anneal": anneal},
    }


def run_biqbin(path, seconds, engine, procs=3):
    """BiqBin (SDP branch-and-bound, Gusmeroli et al. 2022) through its C executable.

    It needs ≥ 3 MPI processes (one master, the rest workers); the one-core protocol
    gives it 3, so it has two working cores where every other solver has one. It checks
    its time limit between nodes only: a run still in its root bound at 3·budget + 60 s
    is killed. Killed and failed runs are recorded with no bound."""
    work = pathlib.Path(engine).parent / "runs"
    work.mkdir(exist_ok=True)
    graph = work / path.name
    graph.write_bytes(path.read_bytes())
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
    n, *_ = read(path)
    chosen = {int(v) - 1 for v in out["Solution"].strip("( )").split()}
    sides = "".join("1" if v in chosen else "0" for v in range(n))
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

    n, i, j, w = read(path)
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
    s = {v: -1 for v in range(n)}
    W = int(w.sum())
    while (best is None or best < target) and time.perf_counter() - t < seconds:
        ss = sampler.sample_ising({}, ising, num_reads=reads, seed=seed)
        e = round(ss.first.energy)  # H′(s) = W − 2C
        value = (W - e) // 2
        if best is None or value > best:
            best, s = value, ss.first.sample
            trace.append((round(time.perf_counter() - t, 3), value))
        reads, seed = min(2 * reads, 1024), seed + 1
    if best is None:
        best = 0
        trace.append((0.0, 0))
    sides = "".join("1" if s.get(v, -1) > 0 else "0" for v in range(n))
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
            str(path),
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


def sha256(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def engine_version(engine):
    return sha256(engine)[:12]


def run(runs, solver, paths, seconds, engine, goal, tags, jobs=1):
    """Run solver on every rudy file in paths not yet in the runs file at this budget.

    A row is appended as each instance finishes, so an interrupted run resumes where it
    stopped. goal maps an instance name to the cut a heuristic stops at; tags are added
    to every row. jobs > 1 solves that many instances at once; it is meant for one-core
    solvers, records jobs in each row, and shares memory bandwidth between them."""
    if jobs > 1 and solver.endswith("-par"):
        raise ValueError("use one job for an all-core solver")
    done = {
        (r["instance"], r["solver"], r["budget"])
        for r in map(json.loads, runs.read_text().splitlines() if runs.exists() else [])
    }
    todo = [p for p in paths if (p.stem, solver, seconds) not in done]
    with concurrent.futures.ProcessPoolExecutor(jobs) as pool:
        futures = [
            pool.submit(solve, p, solver, seconds, engine, goal.get(p.stem))
            for p in todo
        ]
        for f in concurrent.futures.as_completed(futures):
            r = f.result() | tags | {"jobs": jobs}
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
    """One run of solver on one rudy file, as a row of a runs file."""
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
        base = solver.removesuffix("-par")
        lp = {
            "qof": (16, 0),
            "qof-tree": (1, 0),
            "qof-noheur": (0, 0),
            "qof-anneal": (16, 200),
            "qof-auto": (16, 0),
        }.get(base, (16, 0) if base.startswith("qof-sdp") else None)
        if lp is None:
            raise ValueError(f"unknown solver {solver}")
        shrink, anneal = lp
        # qof-sdp[-PART+PART...]: SDP bound with those parts (sdp::Options); qof-auto: the
        # SDP bound with the default parts on dense graphs, the LP bound otherwise.
        if base.startswith("qof-sdp"):
            sdp = base.removeprefix("qof-sdp").removeprefix("-").replace("+", ",")
        elif base == "qof-auto" and dense(path):
            sdp = SDP_PARTS
        else:
            sdp = None
        r = run_qof(
            path,
            seconds,
            engine,
            shrink,
            anneal,
            0 if solver.endswith("-par") else 1,
            sdp,
        )  # threads 0: every core
    return r | {
        "instance": path.stem,
        "solver": solver,
        "budget": seconds,
        "target": target,
        "host": f"{platform.system()} {platform.machine()} {platform.processor()} cpus={cores}",
    }

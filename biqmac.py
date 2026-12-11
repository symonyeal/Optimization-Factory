"""Biq Mac library (Wiegele 2007): Max-Cut and 0-1 QUBO instances with known optima.

Legend. A Mac instance is a rudy graph; the task is its maximum cut. A Biq instance is
min yᵀQy over y ∈ {0,1}ⁿ, Q symmetric, filed as `n m` and lines `i j q` (one-based,
i ≤ j, q = Q_ij). With vertex 0 added and y_i = 1 when i is cut from 0,
2 Q_ij y_i y_j = Q_ij (y_i + y_j − δ_ij), so

    yᵀQy = Σ_i c_i δ_0i − Σ_{i<j} Q_ij δ_ij,   c_i = Σ_j Q_ij (row sum),

and min yᵀQy = −(maximum cut) for the weights w_ij = Q_ij, w_0i = −c_i (Barahona,
Jünger and Reinelt 1989). Every solver receives that graph; `check` maps each witness
back to y and evaluates yᵀQy on the original file.

The library's table (biqmaclib.tex) gives the optimum, or bounds where it is open, in the
original sense: a cut value for Mac, yᵀQy for Biq. Bounds are never given to a solver.

Commands
  fetch DATA                 download and verify the archive and table, write DATA/instances
  run DATA SOLVER SET        solve every instance of SET (dev, heldout or allcore; resumable)
  summary DATA _ SET         certified counts and times per solver and class
  check DATA                 recompute every witness on the original files, compare with the table
"""

import argparse
import hashlib
import json
import pathlib
import re
import sys
import tarfile
import urllib.request

import numpy as np

import solvers

SITE = "https://biqmac.aau.at/"
SOURCES = pathlib.Path(__file__).with_name("benchmarks") / "biqmac_sources.json"


def qubo(path):
    """n and the symmetric integer Q of a Biq `.sparse` file."""
    t = np.array(path.read_text().split(), dtype=np.int64)
    n = int(t[0])
    Q = np.zeros((n, n), dtype=np.int64)
    for a, b, q in t[2:].reshape(-1, 3):
        Q[a - 1, b - 1] = Q[b - 1, a - 1] = q
    return n, Q


def graph(Q):
    """Rudy rows of the Max-Cut graph whose maximum is −min yᵀQy (vertex 1 is vertex 0)."""
    n = len(Q)
    c = Q.sum(axis=1)
    rows = [(1, i + 2, -c[i]) for i in range(n) if c[i]]
    rows += [
        (i + 2, j + 2, Q[i, j]) for i in range(n) for j in range(i + 1, n) if Q[i, j]
    ]
    return n + 1, rows


def table(tex):
    """name → (low, high) in the original sense, from the library's LaTeX tables.

    A row `name & value` is an optimum (low = high); `name & $\\le$ a & b` gives a
    solution and a bound. The gka tables put n and the density first; they are dropped."""
    known = {}
    for line in tex.splitlines():
        m = re.match(r"\s*([A-Za-z][\w.\-\\]*?)\s*&(.*)\\\\", line)
        if not m:
            continue
        name = m.group(1).replace("\\_", "_")
        cells = m.group(2).split("&")
        cells = cells[2:] if len(cells) >= 3 else cells
        nums = [
            round(float(x)) for x in re.findall(r"-?\d+(?:\.\d+)?", "&".join(cells))
        ]
        if nums and not name.lower().startswith(("problem", "name")):
            known[name] = (min(nums), max(nums))
    return known


def fetch(data):
    """Download and verify the archive, unpack it, write one rudy file per instance."""
    import truststore

    truststore.inject_into_ssl()
    pins = json.loads(SOURCES.read_text())
    raw = data / "raw"
    raw.mkdir(parents=True, exist_ok=True)
    for rel, sha in pins["files"].items():
        dest = raw / pathlib.Path(rel).name
        if not dest.exists():
            with urllib.request.urlopen(SITE + rel) as r:
                dest.write_bytes(r.read())
        got = hashlib.sha256(dest.read_bytes()).hexdigest()
        if got != sha:
            sys.exit(f"{rel}: sha256 {got} != pinned {sha}")
    with tarfile.open(raw / "biqmac_all.tar.gz") as t:
        t.extractall(raw / "x", filter="data")
    out = data / "instances"
    out.mkdir(exist_ok=True)
    for f in sorted((raw / "x" / "mac").rglob("*")):
        if f.is_file():
            (out / f"{f.name}.txt").write_bytes(f.read_bytes())
    for f in sorted((raw / "x" / "biq").rglob("*.sparse")):
        n, rows = graph(qubo(f)[1])
        text = [f"{n} {len(rows)}"] + [f"{a} {b} {w}" for a, b, w in rows]
        (out / f"{f.stem}.txt").write_text("\n".join(text) + "\n")
    known = table((raw / "biqmaclib.tex").read_text(encoding="latin-1"))
    (data / "known.json").write_text(json.dumps(known, indent=1))
    names = {p.stem for p in out.glob("*.txt")}
    print(f"{len(names)} instances; table covers {len(names & known.keys())}")


def original(data, name):
    """Source file of an instance and whether it is a Biq (QUBO) instance."""
    raw = data / "raw" / "x"
    biq = list((raw / "biq").rglob(f"{name}.sparse"))
    return (biq[0], True) if biq else (next((raw / "mac").rglob(name)), False)


def part(name):
    """dev when the name's SHA-256 is divisible by 4 (docs/BIQMAC.md), else heldout."""
    return (
        "dev"
        if int(hashlib.sha256(name.encode()).hexdigest(), 16) % 4 == 0
        else "heldout"
    )


def sparse(path):
    """Average degree 2m/n ≤ 12 in the graph the solvers receive."""
    n, m = map(int, path.read_text().split(None, 2)[:2])
    return 2 * m <= 12 * n


def allcore(data):
    """Held-out instances no one-core run certified, and every open instance (docs/BIQMAC.md)."""
    rows = map(json.loads, (data / "runs.jsonl").read_text().splitlines())
    held, done = set(), set()
    for r in rows:
        if r["set"] == "heldout":
            held.add(r["instance"])
            if r["upper"] is not None and r["lower"] == r["upper"]:
                done.add(r["instance"])
    known = json.loads((data / "known.json").read_text())
    return (held - done) | {k for k, (a, b) in known.items() if a != b}


def run(data, solver, which, seconds, engine, only=None, jobs=1):
    names = allcore(data) if which == "allcore" else None
    paths = sorted(
        p
        for p in (data / "instances").glob("*.txt")
        if (p.stem in names if names is not None else part(p.stem) == which)
        and (not only or only in p.stem)
    )
    solvers.run(
        data / "runs.jsonl", solver, paths, seconds, engine, {}, {"set": which}, jobs
    )


def summary(data, which):
    """Per solver and class: certified count and shifted geometric mean time (shift 1 s,
    uncertified runs at the budget), as registered in docs/BIQMAC.md."""
    rows = [
        r
        for r in map(json.loads, (data / "runs.jsonl").read_text().splitlines())
        if r["set"] == which
    ]
    cls = {
        r["instance"]: "sparse"
        if sparse(data / "instances" / f"{r['instance']}.txt")
        else "dense"
        for r in rows
    }
    print(f"{'solver':10} {'class':6} {'jobs':>4} {'certified':>10} {'sgm s':>7}")
    keys = sorted({(r["solver"], cls[r["instance"]], r["jobs"]) for r in rows})
    for s, c, jobs in keys:
        rs = [
            r
            for r in rows
            if (r["solver"], cls[r["instance"]], r["jobs"]) == (s, c, jobs)
        ]
        ok = [r["upper"] is not None and r["lower"] == r["upper"] for r in rs]
        t = [
            min(r["seconds"], r["budget"]) if k else r["budget"] for r, k in zip(rs, ok)
        ]
        sgm = np.exp(np.mean(np.log(np.array(t) + 1))) - 1
        print(f"{s:10} {c:6} {jobs:4} {sum(ok):4}/{len(rs):<5} {sgm:7.2f}")


def check(data):
    """Recompute every witness on the original file and compare with the table.

    Fails if a witness does not reproduce its reported value, beats a proven optimum, or
    if a certified value disagrees with a tabled optimum."""
    known = json.loads((data / "known.json").read_text())
    runs = [json.loads(x) for x in (data / "runs.jsonl").read_text().splitlines()]
    bad = []
    for r in runs:
        if r["sides"] is None:
            continue
        name = r["instance"]
        _, i, j, w = solvers.read(data / "instances" / f"{name}.txt")
        if solvers.cut(i, j, w, r["sides"]) != r["lower"]:
            bad.append(f"{r['solver']} {name}: witness != lower")
        f, biq = original(data, name)
        s = np.array([c == "1" for c in r["sides"]])
        if biq:
            y = (s[1:] != s[0]).astype(np.int64)
            value = -int(y @ qubo(f)[1] @ y)  # as a cut value
        else:
            value = solvers.cut(*solvers.read(f)[1:], r["sides"])
        if value != r["lower"]:
            bad.append(f"{r['solver']} {name}: original value {value} != {r['lower']}")
        if name in known:
            lo, hi = known[name]
            opt = (-hi, -lo) if biq else (lo, hi)  # as cut values: [best known, bound]
            if lo == hi and r["lower"] > opt[1]:
                bad.append(f"{r['solver']} {name}: witness beats the optimum")
            if r["upper"] is not None and r["upper"] < opt[0]:
                bad.append(f"{r['solver']} {name}: bound below a known solution")
            if r["upper"] == r["lower"] and lo == hi and r["lower"] != opt[0]:
                bad.append(f"{r['solver']} {name}: certified {r['lower']} != table")
    if bad:
        sys.exit("\n".join(bad))
    print(
        f"{len(runs)} runs: every witness recomputes on the original files; table agrees"
    )


def main():
    p = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    p.add_argument("command", choices=["fetch", "run", "check", "summary"])
    p.add_argument("data", type=pathlib.Path)
    p.add_argument("solver", nargs="?")
    p.add_argument("set", nargs="?", choices=["dev", "heldout", "allcore"])
    p.add_argument("--seconds", type=float, default=60)
    p.add_argument("--engine", default="target/release/quantum-optimization-factory")
    p.add_argument("--only", help="substring filter on instance names")
    p.add_argument("--jobs", type=int, default=1)
    a = p.parse_args()
    if a.command == "fetch":
        fetch(a.data)
    elif a.command == "run":
        run(a.data, a.solver, a.set, a.seconds, a.engine, a.only, a.jobs)
    elif a.command == "summary":
        summary(a.data, a.set)
    else:
        check(a.data)


if __name__ == "__main__":
    main()

"""POLIP sched instances (ZIB): sparse ±1 Max-Cut from break minimisation in sports
scheduling, sched-N-4711 for N = 6, 8, ..., 50 teams.

Legend. The ZIMPL model maximises Σ_{ij ∈ E} W_ij [x_i ≠ x_j] over x ∈ {0,1}^nodes, with
E and W listed in the file; a pair listed twice has its weights added. POLIP's table
gives the best primal and dual values where known; from sched-28 on it gives none.

Commands
  fetch DATA            download every sched model, pin its SHA-256 on first fetch
                        (benchmarks/polip_sources.json), write DATA/instances and DATA/known.json
  run DATA SOLVER       solve every instance (resumable; see solvers.run)
  check DATA            recompute every witness on the ZIMPL model; compare with the table
"""

import argparse
import gzip
import hashlib
import json
import pathlib
import re
import sys
import urllib.request

import solvers

SITE = "https://polip.zib.de/maxcut/"
NAMES = [f"sched-{t}-4711" for t in range(6, 51, 2)]
SOURCES = pathlib.Path(__file__).with_name("benchmarks") / "polip_sources.json"


def model(text):
    """nodes and {(i, j): W} (zero-based, i < j) of a sched ZIMPL model."""
    nodes = int(re.search(r"param nodes\s*:=\s*(\d+)", text).group(1))
    body = text[text.index("param W[E]") : text.index(";", text.index("param W[E]"))]
    w = {}
    for a, b, c in re.findall(r"<(\d+),(\d+)>\s*(-?\s*\d+)", body):
        a, b = sorted((int(a) - 1, int(b) - 1))
        w[a, b] = w.get((a, b), 0) + int("".join(c.split()))
    return nodes, {k: c for k, c in w.items() if c}


def table(html):
    """name → (best primal, best dual) from POLIP's index; None where blank."""
    text = re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", html).replace("&nbsp;", " "))
    out = {}
    for name in NAMES:
        m = re.search(rf"{name} maxcut \S+ (?:\d+ ){{6}}max\s+(\d+)?\s*(\d+)?", text)
        out[name] = (
            (int(m.group(1)), int(m.group(2))) if m and m.group(2) else (None, None)
        )
    return out


def fetch(data):
    import truststore

    truststore.inject_into_ssl()
    pins = json.loads(SOURCES.read_text()) if SOURCES.exists() else {"files": {}}
    raw, out = data / "raw", data / "instances"
    raw.mkdir(parents=True, exist_ok=True)
    out.mkdir(exist_ok=True)
    for name in NAMES:
        dest = raw / f"{name}.zpl.gz"
        if not dest.exists():
            with urllib.request.urlopen(f"{SITE}{name}.zpl.gz") as r:
                dest.write_bytes(r.read())
        got = hashlib.sha256(dest.read_bytes()).hexdigest()
        if pins["files"].setdefault(dest.name, got) != got:
            sys.exit(f"{dest.name}: sha256 {got} != pinned {pins['files'][dest.name]}")
        n, w = model(gzip.decompress(dest.read_bytes()).decode())
        rows = [f"{n} {len(w)}"] + [
            f"{a + 1} {b + 1} {c}" for (a, b), c in sorted(w.items())
        ]
        (out / f"{name}.txt").write_text("\n".join(rows) + "\n")
    SOURCES.write_text(json.dumps(pins, indent=1) + "\n")
    with urllib.request.urlopen(SITE) as r:
        known = table(r.read().decode())
    (data / "known.json").write_text(json.dumps(known, indent=1))
    print(
        f"{len(NAMES)} instances; {sum(v[0] is not None for v in known.values())} with values"
    )


def run(data, solver, seconds, engine, only=None, jobs=1):
    paths = [data / "instances" / f"{n}.txt" for n in NAMES if not only or only in n]
    solvers.run(
        data / "runs.jsonl", solver, paths, seconds, engine, {}, {"set": "sched"}, jobs
    )


def check(data):
    """Every witness recomputes on the ZIMPL model; no witness beats a known dual
    bound, no proven bound is below a known primal value."""
    known = json.loads((data / "known.json").read_text())
    runs = [json.loads(x) for x in (data / "runs.jsonl").read_text().splitlines()]
    bad = []
    for r in runs:
        if not solvers.has_witness(r):
            continue
        name = r["instance"]
        n, w = model(
            gzip.decompress((data / "raw" / f"{name}.zpl.gz").read_bytes()).decode()
        )
        s = r["sides"]
        solvers.validate_witness(n, s)
        value = sum(c for (a, b), c in w.items() if s[a] != s[b])
        if value != r["lower"]:
            bad.append(f"{r['solver']} {name}: model value {value} != {r['lower']}")
        primal, dual = known[name]
        if dual is not None and r["lower"] > dual:
            bad.append(f"{r['solver']} {name}: witness beats the dual bound")
        if primal is not None and r["upper"] is not None and r["upper"] < primal:
            bad.append(f"{r['solver']} {name}: bound below a known solution")
    if bad:
        sys.exit("\n".join(bad))
    print(
        f"{len(runs)} runs: every witness recomputes on the ZIMPL model; table agrees"
    )


def main():
    p = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    p.add_argument("command", choices=["fetch", "run", "check"])
    p.add_argument("data", type=pathlib.Path)
    p.add_argument("solver", nargs="?")
    p.add_argument("--seconds", type=float, default=60)
    p.add_argument("--engine", default="target/release/quantum-optimization-factory")
    p.add_argument("--only", help="substring filter on instance names")
    p.add_argument("--jobs", type=int, default=1)
    a = p.parse_args()
    if a.command == "fetch":
        fetch(a.data)
    elif a.command == "run":
        run(a.data, a.solver, a.seconds, a.engine, a.only, a.jobs)
    else:
        check(a.data)


if __name__ == "__main__":
    main()

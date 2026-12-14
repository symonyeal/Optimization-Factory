"""Large sparse spin glasses from the SecureFinAI Lab Ising collection on Hugging Face
(SecureFinAI-Lab/Ising_Model_Instances, OpenMDW-1.0), pinned to one revision.

Legend. A file lists n, m and couplings (i, j, J_ij), J real. Energy E(s) = âˆ’Î£ J_ij s_i s_j
over s âˆˆ {Â±1}â¿ (the Edwardsâ€“Anderson sign). Since s_i s_j = 1 âˆ’ 2[s_i â‰  s_j],
E(s) = âˆ’Î£J âˆ’ 2Â·cut(s; w) with w = âˆ’J, so a ground state is a maximum cut of w. The solvers
receive the integer weights w_ij = round(âˆ’SÂ·J_ij), S = 10âµ; a cut's integer value differs
from S times its real value by at most m/2, so an integer certificate pins the real ground
energy to within m/S. No ground energies ship with the data: comparisons are between the
solvers' own witnesses and proven bounds (docs/ISING.md).

Commands
  fetch DATA            download the registered files at the pinned revision, pin each
                        SHA-256 on first fetch (benchmarks/ising_sources.json), write DATA/instances
  run DATA SOLVER       solve every instance (resumable; see solvers.run)
  check DATA            recompute every witness's energy on the real file; no witness beats
                        any solver's proven bound
  summary DATA          per group and solver: certified, median relative gap, best witness count
"""

import argparse
import hashlib
import json
import pathlib
import sys
import urllib.request

import numpy as np

import solvers

REPO = "SecureFinAI-Lab/Ising_Model_Instances"
REVISION = "cc015e0015a72534b9a8d62616e8e82ab243151d"
S = 10**5
SOURCES = pathlib.Path(__file__).with_name("benchmarks") / "ising_sources.json"
DWAVE = {3558: 263, 3920: 678, 4101: 958, 4312: 1312, 4644: 2084, 5730: 5627}

# group â†’ files under data/, as registered in docs/ISING.md: the first ten of each size.
GROUPS = {
    "2d-ea40": [
        f"2D/Spin_Glass/VNA/EA/1600/40x40_uniform_seed{k}.txt" for k in range(1, 11)
    ],
    "2d-drl35": [f"2D/Spin_Glass/DRL/1225/DRL_35_ID{k}.txt" for k in range(10)],
    **{
        f"3d-drl{L}": [f"3D/Spin_Glass/DRL/{L**3}/DRL_{L}_ID{k}.txt" for k in range(10)]
        for L in (10, 15, 20)
    },
    "3d-dwave": [f"3D/Spin_Glass/DWAVE/{n}/J_{k}.txt" for n, k in DWAVE.items()],
    **{
        f"4d-drl{L}": [f"4D/Spin_Glass/DRL/{L**4}/DRL_{L}_ID{k}.txt" for k in range(10)]
        for L in (6, 7, 8)
    },
}


def name(f):
    return f.replace("/", "_").removesuffix(".txt")


def couplings(text):
    """n and {(a, b): J} (zero-based, a < b, pairs listed twice added, zeros dropped).
    Labels are zero-based when 0 occurs, else one-based."""
    t = text.split()
    n = int(t[0])
    e = [(int(a), int(b), float(c)) for a, b, c in zip(t[2::3], t[3::3], t[4::3])]
    labels = [x for a, b, _ in e for x in (a, b)]
    base = 0 if 0 in labels else 1
    assert all(0 <= x - base < n for x in labels), "label outside 0..n-1"
    J = {}
    for a, b, c in ((a - base, b - base, c) for a, b, c in e):
        if a != b:
            k = (min(a, b), max(a, b))
            J[k] = J.get(k, 0.0) + c
    return n, {k: c for k, c in J.items() if c}


def energy(J, s):
    """E(s) = âˆ’Î£ J_ab s_a s_b for a 0/1 side string s."""
    return -sum(c * (1 if s[a] == s[b] else -1) for (a, b), c in J.items())


def rudy(n, J):
    """The integer Max-Cut instance w = round(âˆ’SÂ·J), as rudy text."""
    w = {k: round(-S * c) for k, c in J.items()}
    w = {k: c for k, c in w.items() if c}
    return (
        "\n".join(
            [f"{n} {len(w)}"]
            + [f"{a + 1} {b + 1} {c}" for (a, b), c in sorted(w.items())]
        )
        + "\n"
    )


def fetch(data):
    import truststore

    truststore.inject_into_ssl()
    pins = (
        json.loads(SOURCES.read_text())
        if SOURCES.exists()
        else {"revision": REVISION, "files": {}}
    )
    assert pins["revision"] == REVISION
    raw, out = data / "raw", data / "instances"
    raw.mkdir(parents=True, exist_ok=True)
    out.mkdir(exist_ok=True)
    for f in (f for fs in GROUPS.values() for f in fs):
        dest = raw / f"{name(f)}.txt"
        if not dest.exists():
            u = f"https://huggingface.co/datasets/{REPO}/resolve/{REVISION}/data/{f}"
            with urllib.request.urlopen(u) as r:
                dest.write_bytes(r.read())
        got = hashlib.sha256(dest.read_bytes()).hexdigest()
        if pins["files"].setdefault(f, got) != got:
            sys.exit(f"{f}: sha256 {got} != pinned {pins['files'][f]}")
        (out / dest.name).write_text(rudy(*couplings(dest.read_text())))
    SOURCES.write_text(json.dumps(pins, indent=1) + "\n")
    print(f"{len(pins['files'])} files at {REVISION[:8]}")


def group(instance):
    return next(g for g, fs in GROUPS.items() if instance in map(name, fs))


def rows(data):
    return [json.loads(x) for x in (data / "runs.jsonl").read_text().splitlines()]


def run(data, solver, seconds, engine, only=None, jobs=1):
    paths = [
        data / "instances" / f"{name(f)}.txt"
        for g, fs in GROUPS.items()
        if not only or only in g
        for f in fs
    ]
    solvers.run(
        data / "runs.jsonl", solver, paths, seconds, engine, {}, {"set": "ising"}, jobs
    )


def check(data):
    """Each witness's integer cut equals its reported lower bound, its real energy is
    within m/S of âˆ’Î£J âˆ’ 2Â·cut/S (legend), and it does not exceed any solver's proven
    upper bound on the same instance."""
    rs = rows(data)
    bad, upper = [], {}
    for r in rs:
        if r["upper"] is not None:
            upper[r["instance"]] = min(upper.get(r["instance"], r["upper"]), r["upper"])
    for r in rs:
        if not solvers.has_witness(r):
            continue
        n, i, j, w = solvers.read(data / "instances" / f"{r['instance']}.txt")
        solvers.validate_witness(n, r["sides"])
        s = r["sides"]
        value = solvers.cut(i, j, w, s)
        if value != r["lower"]:
            bad.append(
                f"{r['solver']} {r['instance']}: cut {value} != lower {r['lower']}"
            )
        _, J = couplings((data / "raw" / f"{r['instance']}.txt").read_text())
        real = -sum(J.values()) - 2 * value / S
        if abs(energy(J, s) - real) > len(J) / S:
            bad.append(f"{r['solver']} {r['instance']}: energy off the scaled cut")
        if r["lower"] > upper.get(r["instance"], r["lower"]):
            bad.append(f"{r['solver']} {r['instance']}: witness beats a proven bound")
    if bad:
        sys.exit("\n".join(bad))
    print(
        f"{len(rs)} runs: witnesses recompute on the real files; no witness beats a bound"
    )


def summary(data):
    """Per group and solver: certified count, median relative gap (upper âˆ’ lower)/|lower|
    with a missing bound counted as âˆž, and how often the solver's witness is the best."""
    rs = rows(data)
    best = {}
    for r in rs:
        if solvers.has_witness(r):
            best[r["instance"]] = max(best.get(r["instance"], r["lower"]), r["lower"])
    print(
        f"{'group':10} {'solver':7} {'certified':>10} {'median gap':>11} {'best cut':>9}"
    )
    for g in GROUPS:
        for s in sorted({r["solver"] for r in rs}):
            x = [r for r in rs if r["solver"] == s and group(r["instance"]) == g]
            if not x:
                continue
            gap = [
                np.inf
                if r["upper"] is None or r["lower"] is None
                else (r["upper"] - r["lower"]) / max(abs(r["lower"]), 1)
                for r in x
            ]
            ok = sum(solvers.certified(r) for r in x)
            top = sum(
                r["lower"] is not None and r["lower"] == best[r["instance"]] for r in x
            )
            print(
                f"{g:10} {s:7} {ok:4}/{len(x):<5} {np.median(gap):11.2e} {top:4}/{len(x)}"
            )


def main():
    p = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    p.add_argument("command", choices=["fetch", "run", "check", "summary"])
    p.add_argument("data", type=pathlib.Path)
    p.add_argument("solver", nargs="?")
    p.add_argument("--seconds", type=float, default=300)
    p.add_argument("--engine", default="target/release/quantum-optimization-factory")
    p.add_argument("--only", help="substring filter on group names")
    p.add_argument("--jobs", type=int, default=1)
    a = p.parse_args()
    if a.command == "fetch":
        fetch(a.data)
    elif a.command == "run":
        run(a.data, a.solver, a.seconds, a.engine, a.only, a.jobs)
    elif a.command == "check":
        check(a.data)
    else:
        summary(a.data)


if __name__ == "__main__":
    main()

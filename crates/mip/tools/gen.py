"""Generated MIPs with a provable structure, written as free MPS with explicit bounds on every column, fixed seeds.

  transport-N   N sources and N sinks, integral supplies and demands, integer flows: a network matrix
  shifts-H      cover H hours with shifts of 4..12 consecutive hours, integer staff counts: an interval matrix
  twins-B       B identical multidimensional knapsacks (60 items, 5 rows, weights correlated with values)
  mixed-B       B different such knapsacks (no twins), the control for twins-B

Usage: python crates/mip/tools/gen.py DIR
"""

import pathlib
import random
import sys


def mps(path, name, cols, rows, sense="MIN"):
    """cols: [(name, cost, lo, hi, integer)]; rows: [(name, kind 'L'|'G'|'E', rhs, {col: a})]."""
    by = {c[0]: [] for c in cols}
    for r, _, _, t in rows:
        for c, a in t.items():
            by[c].append((r, a))
    out = [f"NAME {name}", "OBJSENSE", f"    {sense}", "ROWS", " N obj"]
    out += [f" {k} {r}" for r, k, _, _ in rows]
    out.append("COLUMNS")
    on = False
    for c, cost, _, _, integer in cols:
        if integer != on:
            out.append(f" M{len(out)} 'MARKER' '{'INTORG' if integer else 'INTEND'}'")
            on = integer
        out.append(f" {c} obj {cost:g}")
        out += [f" {c} {r} {a:g}" for r, a in by[c]]
    if on:
        out.append(f" M{len(out)} 'MARKER' 'INTEND'")
    out.append("RHS")
    out += [f" rhs {r} {b:g}" for r, _, b, _ in rows]
    out.append("BOUNDS")
    for c, _, lo, hi, _ in cols:
        out.append(f" LO bnd {c} {lo:g}")
        out.append(f" UP bnd {c} {hi:g}" if hi != float("inf") else f" PL bnd {c}")
    out.append("ENDATA")
    pathlib.Path(path).write_text("\n".join(out) + "\n")


def transport(d, n):
    g = random.Random(n)
    s = [g.randint(10, 30) for _ in range(n)]
    t = [g.randint(5, 25) for _ in range(n)]
    t[-1] += sum(s) - sum(t) if sum(s) > sum(t) else 0
    s[-1] += sum(t) - sum(s) if sum(t) > sum(s) else 0
    cols = [(f"x{i}_{j}", g.randint(1, 100), 0, float("inf"), True) for i in range(n) for j in range(n)]
    rows = [(f"s{i}", "L", s[i], {f"x{i}_{j}": 1 for j in range(n)}) for i in range(n)]
    rows += [(f"t{j}", "G", t[j], {f"x{i}_{j}": 1 for i in range(n)}) for j in range(n)]
    mps(d / f"transport-{n}.mps", f"transport-{n}", cols, rows)


def shifts(d, h):
    g = random.Random(h)
    need = [g.randint(5, 40) for _ in range(h)]
    cols, cover = [], {k: {} for k in range(h)}
    for s in range(h):
        for length in (4, 6, 8, 10, 12):
            if s + length <= h:
                c = f"y{s}_{length}"
                cols.append((c, length * 10 + g.randint(0, 9), 0, 1000, True))
                for k in range(s, s + length):
                    cover[k][c] = 1
    rows = [(f"h{k}", "G", need[k], cover[k]) for k in range(h)]
    mps(d / f"shifts-{h}.mps", f"shifts-{h}", cols, rows)


def knapsacks(d, b, twin):
    cols, rows = [], []
    for k in range(b):
        g = random.Random(7 if twin else 7 + k)
        w = [[g.randint(10, 100) for _ in range(60)] for _ in range(5)]
        v = [sum(w[i][j] for i in range(5)) // 5 + g.randint(0, 10) for j in range(60)]
        cols += [(f"b{k}_{j}", v[j], 0, 1, True) for j in range(60)]
        rows += [(f"b{k}_r{i}", "L", sum(w[i]) // 2, {f"b{k}_{j}": w[i][j] for j in range(60)}) for i in range(5)]
    name = f"{'twins' if twin else 'mixed'}-{b}"
    mps(d / f"{name}.mps", name, cols, rows, "MAX")


d = pathlib.Path(sys.argv[1])
d.mkdir(exist_ok=True)
for n in (100, 300):
    transport(d, n)
for h in (500, 2000):
    shifts(d, h)
for twin in (True, False):
    knapsacks(d, 8, twin)

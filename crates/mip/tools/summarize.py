"""Summarize ablate.py rows: per instance and config the median time over reps (an unsolved run counts as the time
limit), proofs, and any disagreement between proofs (an objective differing by more than 1e-6 relative, or an
infeasibility proof against a point). Speedup is off / on of the median times, with the geometric mean over the
instances shifted by 1 s.

Usage: python crates/mip/tools/summarize.py OUT.jsonl...
"""

import json
import math
import pathlib
import statistics
import sys
from collections import defaultdict

runs = defaultdict(list)
for f in sys.argv[1:]:
    for s in pathlib.Path(f).read_text().splitlines():
        r = json.loads(s)
        runs[r["name"], r["cfg"]].append(r)


def time(r):
    return r["secs"] if r["st"] in ("optimal", "infeasible", "unbounded") else r["t"]


names = sorted({n for n, _ in runs})
wrong, ratios = [], []
print(f"{'instance':24} {'cfg':12} {'proofs':>6} {'median s':>9} {'rule'}")
for n in names:
    proof = {}
    for (m, cfg), rs in sorted(runs.items()):
        if m != n:
            continue
        ok = [r for r in rs if r["st"] in ("optimal", "infeasible", "unbounded")]
        med = statistics.median(time(r) for r in rs)
        rule = rs[0].get("rule")
        print(f"{n:24} {cfg:12} {len(ok):>3}/{len(rs):<2} {med:9.3f} {rule}")
        for r in ok:
            proof.setdefault(r["st"], []).append(r.get("z"))
        if cfg in ("on", "off"):
            proof[cfg] = med
    zs = [z for z in proof.get("optimal", []) if z is not None]
    if zs and max(zs) - min(zs) > 1e-6 * max(1.0, abs(min(zs))):
        wrong.append((n, min(zs), max(zs)))
    if "optimal" in proof and "infeasible" in proof:
        wrong.append((n, "optimal and infeasible"))
    if "on" in proof and "off" in proof:
        ratios.append((n, (proof["off"] + 1) / (proof["on"] + 1), proof["off"] / max(proof["on"], 1e-9)))

print()
for n, s, raw in ratios:
    print(f"{n:24} off/on {raw:7.2f} (shifted {s:5.2f})")
g = math.exp(sum(math.log(s) for _, s, _ in ratios) / len(ratios)) if ratios else float("nan")
print(f"shifted geometric mean off/on over {len(ratios)} instances: {g:.3f}")
print(f"disagreements: {wrong if wrong else 'none'}")

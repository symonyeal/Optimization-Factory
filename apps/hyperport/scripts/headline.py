"""Stage 5 report: the pre-registered headline (plain/msl/0.25 against plain/mom/0.25 and vw) and a
secondary held-out selection over every series of the file. Usage: py -3.14 apps/hyperport/scripts/headline.py OUT/n100.json"""

import json
import math
import sys

import numpy as np
from sweep import SPLIT, dsr, lw, managed, series, sr

with open(sys.argv[1]) as fh:
    d = json.load(fh)
ms = d["months"]
s = series(ms)
ym = np.array([m["ym"] for m in ms])
rf = np.array([m["rf"] for m in ms])
tr, te = ym <= SPLIT, ym > SPLIT
print(f"Configuration {d['cfg']}. Months {ym[0]}-{ym[-1]} ({len(ym)}).\n")
st = {}
for k, v in s.items():
    for x in v["st"]:
        st[(k.split("/")[0], x)] = st.get((k.split("/")[0], x), 0) + 1
print(f"Solve statuses: {st}\n")
print(
    "| Series | Net mean | Vol | Net Sharpe | Train | Test | Max DD (net) | Turnover |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
)
for k in [
    "vw",
    "ew",
    "plain/min",
    "hyper/min",
    "plain/mom/0.25",
    "hyper/mom/0.25",
    "plain/msl/0.25",
    "hyper/msl/0.25",
    "plain/msl/0.5",
    "plain/msl/1",
]:
    v = s[k]
    r = v["net"]
    w = np.cumprod(1 + r + rf)
    dd = (1 - w / np.maximum.accumulate(w)).max()
    print(
        f"| {k} | {12 * r.mean():.2%} | {math.sqrt(12) * r.std(ddof=1):.2%} | {sr(r):.2f} | {sr(r[tr]):.2f} | {sr(r[te]):.2f} | {dd:.1%} | {v['turn'].mean():.1%} |"
    )
print("\nHeadline comparisons (net, Ledoit-Wolf HAC t):\n")
print("| Comparison | Full ΔSharpe | t | Test ΔSharpe | t |\n| --- | ---: | ---: | ---: | ---: |")
for a, b in [
    ("plain/msl/0.25", "plain/mom/0.25"),
    ("plain/msl/0.25", "vw"),
    ("plain/msl/0.25", "plain/min"),
    ("hyper/msl/0.25", "plain/msl/0.25"),
    ("plain/mom/0.25", "vw"),
]:
    x, y = s[a]["net"], s[b]["net"]
    f, tf = lw(x, y)
    g, tg = lw(x[te], y[te])
    print(f"| {a} − {b} | {f:.2f} | {tf:.2f} | {g:.2f} | {tg:.2f} |")
cand = {}
for k, v in s.items():
    cand[k] = v["net"]
    cand[k + "+vm"], _ = managed(v, tr)
trs = {k: sr(r[tr]) for k, r in cand.items()}
best = max(trs, key=trs.get)
r = cand[best]
mo = r[tr] / 1.0
skew = float(((mo - mo.mean()) ** 3).mean() / mo.std() ** 3)
kurt = float(((mo - mo.mean()) ** 4).mean() / mo.std() ** 4)
var = np.var([trs[k] / math.sqrt(12) for k in cand])
print(
    f"\nSecondary: {len(cand)} series; selected on training net Sharpe: {best} (train {trs[best]:.2f}, test {sr(r[te]):.2f}, full {sr(r):.2f}); "
    f"test vw {sr(cand['vw'][te]):.2f}; deflated Sharpe {dsr(trs[best] / math.sqrt(12), tr.sum(), len(cand), skew, kurt, var):.3f}."
)
dt, tt = lw(r[te], cand["vw"][te])
print(f"Selection minus vw over 2013-2024: {dt:.2f} (Ledoit-Wolf t {tt:.2f}).")
top = sorted(cand, key=lambda k: -sr(cand[k][te]))[:5]
print("Best five by test Sharpe (hindsight, not a selection): " + ", ".join(f"{k} {sr(cand[k][te]):.2f}" for k in top))

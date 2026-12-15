"""Held-out analysis of the sweep (hp sweep).

Usage: py -3.14 apps/hyperport/scripts/sweep.py n100.json [n100-cut.json n100-fhs.json] > n100.md

Further files add their holdings by month (hp sweep with only=[...], or scen="fhs"); their vw and ew are skipped.
Set PYTHONIOENCODING=utf-8 when the console code page is not UTF-8.

Every holding named structure/objective is a monthly excess return series. Net returns charge
C = 10 bps per dollar traded on both sides (as stats.rs). Each series also gets the volatility-managed
overlay (Moreira and Muir 2017, in the volatility-target form of Barroso and Santa-Clara 2015):
exposure e_t = min(1, c / s21_t), c the series' median s21 over the training months, the rest in
T-bills; the overlay trades e_t·turnover plus the change in exposure.

Selection uses the training months 2001-2012 only: the series with the largest net Sharpe ratio. Its
2013-2024 result is the held-out estimate. The deflated Sharpe ratio (Bailey and Lopez de Prado 2014)
of the selected training Sharpe accounts for the number of series tried. Paired Sharpe differences
use the HAC delta method of Ledoit and Wolf (2008) with Bartlett L = 6, as stats.rs.
"""

import json
import math
import sys
from statistics import NormalDist

import numpy as np

C = 0.001
SPLIT = 201212
N = NormalDist()


def series(months):
    """name -> dict of arrays: excess, net, s21, by month."""
    names = [h["rule"] for h in months[0]["h"]]
    out = {}
    for j, name in enumerate(names):
        ex, net, s, tv, st = [], [], [], [], []
        prev = {}
        for m in months:
            h = m["h"][j]
            assert h["rule"] == name
            w = dict(h["w"])
            keys = set(w) | set(prev)
            turn = 0.5 * sum(abs(w.get(k, 0.0) - prev.get(k, 0.0)) for k in keys) if prev else 0.0
            prev = dict(h["d"])
            e = h["ret"] - m["rf"]
            ex.append(e)
            tv.append(turn)
            net.append(e - 2 * C * turn)
            s.append(m["s21"][j])
            st.append(h["st"])
        out[name] = {"ex": np.array(ex), "net": np.array(net), "s21": np.array(s), "turn": np.array(tv), "st": st}
    return out


def managed(d, train):
    """The overlay's net excess returns, with c from the training months."""
    c = float(np.median(d["s21"][train]))
    e = np.minimum(1.0, c / np.maximum(d["s21"], 1e-12))
    de = np.abs(np.diff(np.concatenate([[0.0], e])))
    de[0] = 0.0
    return e * d["ex"] - 2 * C * (e * d["turn"] + 0.5 * de), e


def sr(r):
    return math.sqrt(12) * r.mean() / r.std(ddof=1)


def hac(v, lags=6):
    v = v - v.mean(0)
    t = len(v)
    s = v.T @ v / t
    for l in range(1, lags + 1):
        g = v[l:].T @ v[:-l] / t
        s += (1 - l / (lags + 1)) * (g + g.T)
    return s


def lw(a, b):
    """Annualised Sharpe difference a - b and its Ledoit-Wolf HAC t statistic."""
    v = np.column_stack([a, b, a * a, b * b])
    mu = v.mean(0)
    f = lambda m: m[0] / math.sqrt(m[2] - m[0] ** 2) - m[1] / math.sqrt(m[3] - m[1] ** 2)
    g = np.array(
        [
            mu[2] / (mu[2] - mu[0] ** 2) ** 1.5,
            -mu[3] / (mu[3] - mu[1] ** 2) ** 1.5,
            -0.5 * mu[0] / (mu[2] - mu[0] ** 2) ** 1.5,
            0.5 * mu[1] / (mu[3] - mu[1] ** 2) ** 1.5,
        ]
    )
    se = math.sqrt(g @ hac(v) @ g / len(a))
    return math.sqrt(12) * f(mu), f(mu) / se


def dsr(sr_m, n_obs, trials, skew, kurt, var_sr):
    """Deflated Sharpe ratio: P(true SR > expected max of `trials` null SRs), monthly units."""
    g = 0.5772156649
    e_max = math.sqrt(var_sr) * ((1 - g) * N.inv_cdf(1 - 1 / trials) + g * N.inv_cdf(1 - 1 / (trials * math.e)))
    z = (sr_m - e_max) * math.sqrt(n_obs - 1) / math.sqrt(1 - skew * sr_m + (kurt - 1) / 4 * sr_m**2)
    return N.cdf(z)


def load(path):
    with open(path) as f:
        return json.load(f)


def merge(paths):
    """The first file's sweep with the holdings of the others added by month (their vw and ew skipped)."""
    d = load(paths[0])
    months = d["months"]
    for q in paths[1:]:
        by = {m["ym"]: m for m in load(q)["months"]}
        assert set(by) == {m["ym"] for m in months}, "month sets differ"
        for m in months:
            o = by[m["ym"]]
            keep = [j for j, h in enumerate(o["h"]) if h["rule"] not in ("vw", "ew")]
            m["h"] += [o["h"][j] for j in keep]
            m["s21"] += [o["s21"][j] for j in keep]
            m["ncut"], m["rand"] = o["ncut"], o["rand"]
    return d


def main(paths):
    d = merge(paths)
    months = d["months"]
    ym = np.array([m["ym"] for m in months])
    train, test = ym <= SPLIT, ym > SPLIT
    s = series(months)
    cand = {}
    for name, v in s.items():
        cand[name] = v["net"]
        cand[name + "+vm"], _ = managed(v, train)
    p = print
    p(f"Months {ym[0]}-{ym[-1]} ({len(ym)}); training to {SPLIT} ({train.sum()}), test after ({test.sum()}).")
    p(f"Configuration {d['cfg']}.\n")
    st = {}
    for v in s.values():
        for x in v["st"]:
            st[x] = st.get(x, 0) + 1
    p(f"Solve statuses over all holdings: {st}.\n")
    tr = {k: sr(r[train]) for k, r in cand.items()}
    te = {k: sr(r[test]) for k, r in cand.items()}
    full = {k: sr(r) for k, r in cand.items()}
    best = max(tr, key=tr.get)
    rs = cand[best][train]
    z = (rs - rs.mean()) / rs.std()
    srs = np.array([v / math.sqrt(12) for v in tr.values()])
    p("## Held-out selection\n")
    p(f"{len(cand)} series tried. Selected on training net Sharpe: **{best}**.\n")
    p("| Series | Training Sharpe | Test Sharpe | Full Sharpe |\n| --- | ---: | ---: | ---: |")
    for k in [best, "vw", "vw+vm", "ew", "plain/min", "hyper/min"]:
        p(f"| {k} | {tr[k]:.2f} | {te[k]:.2f} | {full[k]:.2f} |")
    a, t = lw(cand[best][test], cand["vw"][test])
    p(f"\nTest-period Sharpe difference {best} − vw: {a:.2f} (Ledoit–Wolf t {t:.2f}).")
    a, t = lw(cand[best][test], cand["plain/min"][test])
    p(f"Test-period Sharpe difference {best} − plain/min: {a:.2f} (Ledoit–Wolf t {t:.2f}).")
    p(
        f"Deflated Sharpe ratio of the training selection: "
        f"{dsr(tr[best] / math.sqrt(12), int(train.sum()), len(cand), float((z**3).mean()), float((z**4).mean()), float(srs.var())):.3f}.\n"
    )
    rank = sorted(te, key=te.get, reverse=True)
    p(
        f"Rank of the selected series among all {len(te)} by test Sharpe: {rank.index(best) + 1}. "
        f"Spearman correlation of training and test Sharpe across series: "
        f"{np.corrcoef(np.argsort(np.argsort([tr[k] for k in te])), np.argsort(np.argsort([te[k] for k in te])))[0, 1]:.2f}.\n"
    )
    p("Top 10 by training Sharpe, with their test Sharpe:\n\n| Series | Training | Test |\n| --- | ---: | ---: |")
    for k in sorted(tr, key=tr.get, reverse=True)[:10]:
        p(f"| {k} | {tr[k]:.2f} | {te[k]:.2f} |")
    p("\n## Full-sample net Sharpe by structure and objective (no overlay)\n")
    objs = [n.split("/", 1)[1] for n in s if n.startswith("plain/")]
    structs = [x for x in ["plain", "hyper", "pair", "clique", "zls", "aon", "fplain", "fhyper"] if f"{x}/min" in s]
    p("| Objective | " + " | ".join(structs) + " |\n| --- |" + " ---: |" * len(structs))
    for o in objs:
        p(f"| {o} | " + " | ".join(f"{full[f'{st_}/{o}']:.2f}" for st_ in structs) + " |")
    p(f"| vw | {full['vw']:.2f} | | | |")
    p("\n## Higher-order necessity: hyperedge rows against their pairwise reductions\n")
    p("Full sample, net returns. Months where a structure held 1/n (too many cliques) are dropped from its pairs.\n")
    p(
        "| Objective | hyper − pair | t | hyper − clique | t | hyper − plain | t |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: |"
    )
    wins = {"pair": [], "clique": [], "plain": []}
    for o in objs:
        row = []
        for other in ["pair", "clique", "plain"]:
            ok = np.array([a != "None" and b != "None" for a, b in zip(s[f"hyper/{o}"]["st"], s[f"{other}/{o}"]["st"])])
            dlt, t = lw(cand[f"hyper/{o}"][ok], cand[f"{other}/{o}"][ok])
            wins[other].append(dlt)
            row += [f"{dlt:.2f}", f"{t:.2f}"]
        p(f"| {o} | " + " | ".join(row) + " |")
    for k, v in wins.items():
        v = np.array(v)
        p(f"\nhyper beats {k} on {int((v > 0).sum())} of {len(v)} objectives (mean Sharpe difference {v.mean():.3f}).")
    p("\nRobustness: only months where both MILPs were solved to optimality (time-limit incumbents dropped too).\n")
    p(
        "| Objective | months | hyper − pair | t | months | hyper − clique | t |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: |"
    )
    opt = {"pair": [], "clique": []}
    for o in objs:
        row = []
        for other in ["pair", "clique"]:
            ok = np.array(
                [a == "Optimal" and b == "Optimal" for a, b in zip(s[f"hyper/{o}"]["st"], s[f"{other}/{o}"]["st"])]
            )
            dlt, t = lw(cand[f"hyper/{o}"][ok], cand[f"{other}/{o}"][ok])
            opt[other].append(dlt)
            row += [f"{ok.sum()}", f"{dlt:.2f}", f"{t:.2f}"]
        p(f"| {o} | " + " | ".join(row) + " |")
    for k, v in opt.items():
        v = np.array(v)
        p(
            f"\nBoth optimal: hyper beats {k} on {int((v > 0).sum())} of {len(v)} objectives (mean Sharpe difference {v.mean():.3f})."
        )
    if "aon/min" in s:
        p("\n## Higher-order clusters: all-or-nothing cut against its graph-reducible control\n")
        p("Both refine the same spectral start by the same local search; only the splitting function differs.\n")
        p(
            "| Objective | aon − zls | t | aon − hyper | t | zls − hyper | t |\n| --- | ---: | ---: | ---: | ---: | ---: | ---: |"
        )
        dd = []
        for o in objs:
            row = []
            for a_, b_ in [("aon", "zls"), ("aon", "hyper"), ("zls", "hyper")]:
                dlt, t = lw(cand[f"{a_}/{o}"], cand[f"{b_}/{o}"])
                if (a_, b_) == ("aon", "zls"):
                    dd.append(dlt)
                row += [f"{dlt:.2f}", f"{t:.2f}"]
            p(f"| {o} | " + " | ".join(row) + " |")
        dd = np.array(dd)
        p(f"\naon beats zls on {int((dd > 0).sum())} of {len(dd)} objectives (mean Sharpe difference {dd.mean():.3f}).")
        nc = np.array([m["ncut"] for m in months])
        p(
            f"Mean Ncut: Zhou's of the spectral clusters {nc[:, 0].mean():.3f}, of zls {nc[:, 1].mean():.3f}; "
            f"all-or-nothing of the spectral clusters {nc[:, 2].mean():.3f}, of aon {nc[:, 3].mean():.3f}, "
            f"of zls {nc[:, 4].mean():.3f}. Mean Rand distance zls to aon {np.mean([m['rand'] for m in months]):.3f}."
        )
    if "fplain/min" in s:
        p("\n## Volatility-filtered scenarios (GARCH(1,1) filtered historical simulation) against the window\n")
        p("| Objective | fplain − plain | t | fhyper − hyper | t |\n| --- | ---: | ---: | ---: | ---: |")
        dd = []
        for o in objs:
            row = []
            for a_, b_ in [("fplain", "plain"), ("fhyper", "hyper")]:
                dlt, t = lw(cand[f"{a_}/{o}"], cand[f"{b_}/{o}"])
                dd.append(dlt)
                row += [f"{dlt:.2f}", f"{t:.2f}"]
            p(f"| {o} | " + " | ".join(row) + " |")
        dd = np.array(dd)
        p(
            f"\nFiltered scenarios raise the Sharpe ratio in {int((dd > 0).sum())} of {len(dd)} pairs (mean {dd.mean():.3f})."
        )
    cf = np.array([m["conformal"] for m in months])
    cq = [m["cliques"] for m in months]
    p(
        f"\nTail families conformal in {cf.sum()} of {len(cf)} months; α-acyclic in {sum(m['alpha'] for m in months)}; "
        f"clique count above the limit in {sum(c is None for c in cq)} months; median cliques "
        f"{np.median([c for c in cq if c is not None]):.0f}, median 2-section edges {np.median([m['pairs'] for m in months]):.0f}."
    )


if __name__ == "__main__":
    main(sys.argv[1:])

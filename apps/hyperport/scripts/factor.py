"""Factor-adjusted returns and Romano-Wolf step-down tests for hp sweep outputs.

Usage: py -3.14 apps/hyperport/scripts/factor.py FF OUT/n100.json [more.json ...] > report.md

FF holds the Kenneth French monthly files F-F_Research_Data_5_Factors_2x3.csv and F-F_Momentum_Factor.csv.
Further sweep files add their holdings, as in sweep.py. Series are the net excess returns of sweep.py,
each with and without the volatility-managed overlay.

Alpha. OLS of each series on [1, Mkt-RF, SMB, HML, RMW, CMA, Mom] (Fama and French 2015; Carhart 1997):
alpha = first coefficient, se by Newey-West with Bartlett L = 6, so var(alpha) = (1/T^2) S(psi),
psi_t = (q . z_t) e_t, q = first row of (Z'Z/T)^-1, S the Bartlett-weighted sum of autocovariances.

Romano-Wolf. For K hypotheses theta_k = 0 (two-sided) or theta_k <= 0 (one-sided), with studentised
statistics t_k = theta_k / se_k, draw B circular block bootstrap samples of the months (Politis and
Romano 1992; block b) and form t*_k = (theta*_k - theta_k) / se*_k. Step-down (Romano and Wolf 2005):
with t sorted in decreasing order (absolute values if two-sided), the adjusted p-value of the j-th
is max(p_{j-1}, P*(max over the remaining k of t*_k >= t_j)). This controls the familywise error rate.
theta is a Sharpe difference (Ledoit and Wolf 2008, HAC delta method, as sweep.lw) or an alpha.
"""

import csv
import math
import os
import sys

import numpy as np
from sweep import SPLIT, managed, merge, series, sr

L = 6
B = 2000
F = ["Mkt-RF", "SMB", "HML", "RMW", "CMA", "Mom"]


def factors(path, ym):
    """Monthly factor returns (decimal) for months ym, columns F."""
    out = {}
    for name in ["F-F_Research_Data_5_Factors_2x3.csv", "F-F_Momentum_Factor.csv"]:
        with open(os.path.join(path, name)) as fh:
            rows = list(csv.reader(fh))
        head = next(i for i, r in enumerate(rows) if r and r[0] == "" and len(r) > 1)
        cols = [c.strip() for c in rows[head]]
        for r in rows[head + 1 :]:
            if not r or not r[0].strip().isdigit() or len(r[0].strip()) != 6:
                break
            out.setdefault(int(r[0]), {}).update({c: float(v) / 100 for c, v in zip(cols[1:], r[1:])})
    return np.array([[out[m][c] for c in F] for m in ym])


def nw(psi, n):
    """Bartlett HAC variance of a mean from its influence terms psi (T x K, zero where masked) over n terms."""
    v = (psi * psi).sum(0)
    for l in range(1, L + 1):
        v += 2 * (1 - l / (L + 1)) * (psi[l:] * psi[:-l]).sum(0)
    return v / n**2


def sharpe(a, b, m):
    """Monthly Sharpe difference a - b over mask m (T x K) and its HAC delta-method standard error."""
    n = m.sum(0)
    v = [a, b, a * a, b * b]
    mu = [(m * x).sum(0) / n for x in v]
    va, vb = mu[2] - mu[0] ** 2, mu[3] - mu[1] ** 2
    g = [mu[2] / va**1.5, -mu[3] / vb**1.5, -0.5 * mu[0] / va**1.5, 0.5 * mu[1] / vb**1.5]
    psi = m * sum(gi * (x - mi) for gi, x, mi in zip(g, v, mu))
    return mu[0] / np.sqrt(va) - mu[1] / np.sqrt(vb), np.sqrt(nw(psi, n))


def ols(X, Y):
    """Coefficients of each column of Y on [1, X], the Newey-West se of the intercept, and R^2."""
    Z = np.column_stack([np.ones(len(X)), X])
    Q = np.linalg.inv(Z.T @ Z / len(Z))
    beta = Q @ Z.T @ Y / len(Z)
    e = Y - Z @ beta
    with np.errstate(invalid="ignore"):
        r2 = 1 - (e * e).sum(0) / ((Y - Y.mean(0)) ** 2).sum(0)
    return beta, np.sqrt(nw((Z @ Q[0])[:, None] * e, len(Z))), r2


def blocks(T, b, rng):
    """B circular block bootstrap index rows of length T."""
    s = rng.integers(0, T, (B, -(-T // b)))
    return ((s[:, :, None] + np.arange(b)) % T).reshape(B, -1)[:, :T]


def romano_wolf(stat, T, b, two_sided):
    """Statistics t_k and step-down adjusted p-values; stat(rows) -> (theta, se) over K hypotheses."""
    th, se = stat(np.arange(T))
    t = th / se
    tb = np.array([(x - th) / s for x, s in (stat(i) for i in blocks(T, b, np.random.default_rng(b)))])
    u, ub = (np.abs(t), np.abs(tb)) if two_sided else (t, tb)
    order = np.argsort(-u)
    p, prev = np.empty(len(t)), 0.0
    for j, k in enumerate(order):
        prev = max(prev, float((np.nanmax(ub[:, order[j:]], 1) >= u[k]).mean()))
        p[k] = prev
    return t, p


def family(title, names, stat, T, two_sided, show=10):
    """Print one family at block lengths 6 and 12."""
    t, p = romano_wolf(stat, T, 6, two_sided)
    _, p12 = romano_wolf(stat, T, 12, two_sided)
    u = np.abs(t) if two_sided else t
    side = "two-sided" if two_sided else "one-sided, H1: positive"
    print(f"\n### {title}\n\n{len(names)} hypotheses, {side}, B = {B}, months {T}.")
    print(
        f"Rejected at 5% familywise: {int((p < 0.05).sum())} (block 6), {int((p12 < 0.05).sum())} (block 12). "
        f"Unadjusted {'|t|' if two_sided else 't'} > 1.96: {int((u > 1.96).sum())}.\n"
    )
    print("| Hypothesis | t | Adjusted p (b = 6) | (b = 12) |\n| --- | ---: | ---: | ---: |")
    for k in np.argsort(p)[:show]:
        print(f"| {names[k]} | {t[k]:.2f} | {p[k]:.3f} | {p12[k]:.3f} |")


def pairs(cmp, cand, s):
    """Arrays for paired Sharpe tests: A, Bm, mask, names; months where either side held 1/n are masked."""
    ok = lambda k: np.array([x != "None" for x in s[k]["st"]])
    A = np.column_stack([cand[a] for a, _ in cmp])
    Bm = np.column_stack([cand[b] for _, b in cmp])
    M = np.column_stack([ok(a) & ok(b) for a, b in cmp]).astype(float)
    return A, Bm, M, [f"{a} − {b}" for a, b in cmp]


def main(ff, paths):
    d = merge(paths)
    months = d["months"]
    ym = np.array([m["ym"] for m in months])
    train, test = ym <= SPLIT, ym > SPLIT
    s = series(months)
    cand = {}
    for k, v in s.items():
        cand[k] = v["net"]
        cand[k + "+vm"], _ = managed(v, train)
    X = factors(ff, ym)
    T = len(ym)
    names = list(cand)
    R = np.column_stack([cand[k] for k in names])
    vw = cand["vw"][:, None]
    best = max(names, key=lambda k: sr(cand[k][train]))
    print(f"Files {', '.join(os.path.basename(q) for q in paths)}. Configuration {d['cfg']}.")
    print(f"Months {ym[0]}-{ym[-1]} ({T}); {len(names)} series. Training selection: {best}.\n")

    print("## Factor-adjusted returns\n")
    print("Net excess returns on Mkt-RF, SMB, HML, RMW, CMA and Mom. Alphas are annual; t from Newey-West, L = 6.\n")
    print(
        "| Series | α | t | α 2013–24 | t | α − α_vw | t | CAPM α | t | Mkt | SMB | HML | RMW | CMA | Mom | R² |\n"
        "| --- |" + " ---: |" * 16
    )
    show = ["vw", "ew", "plain/min", "hyper/min", "plain/mom/0.25", "plain/msl/0.25", "hyper/msl/0.25", best]
    show = list(dict.fromkeys(k for k in show if k in cand))
    Y = np.column_stack([cand[k] for k in show])
    b6, se6, r2 = ols(X, Y)
    bt, set_, _ = ols(X[test], Y[test])
    bd, sed, _ = ols(X, Y - vw)
    b1, se1, _ = ols(X[:, :1], Y)
    for j, k in enumerate(show):
        print(
            f"| {k} | {12 * b6[0, j]:.2%} | {b6[0, j] / se6[j]:.2f} | {12 * bt[0, j]:.2%} | {bt[0, j] / set_[j]:.2f} | "
            + (f"{12 * bd[0, j]:.2%} | {bd[0, j] / sed[j]:.2f} | " if k != "vw" else "— | — | ")
            + f"{12 * b1[0, j]:.2%} | {b1[0, j] / se1[j]:.2f} | "
            + " | ".join(f"{b6[i, j]:.2f}" for i in range(1, 7))
            + f" | {r2[j]:.2f} |"
        )
    a1, se, _ = ols(X, R)
    ta = a1[0] / se
    print(
        f"\nAcross all {len(names)} series: FF6 alpha t > 1.96 for {int((ta > 1.96).sum())}, "
        f"median alpha {12 * np.median(a1[0]):.2%}, median t {np.median(ta):.2f}."
    )

    print("\n## Romano–Wolf step-down")
    # The lw check: the vectorised statistic equals sweep.lw on one pair.
    from sweep import lw

    others = [j for j, k in enumerate(names) if k != "vw"]
    th, s1 = sharpe(R[:, others[:1]], vw, np.ones((T, 1)))
    dl, tl = lw(R[:, others[0]], vw[:, 0])
    assert abs(math.sqrt(12) * th[0] - dl) < 1e-9 and abs(th[0] / s1[0] - tl) < 1e-9
    Ro, nm = R[:, others], [f"{names[j]} − vw" for j in others]
    one = np.ones_like(Ro)
    family(
        "Every series against vw, full sample (net Sharpe)",
        nm,
        lambda i: sharpe(Ro[i], vw[i], one),
        T,
        False,
    )
    Rt, vt = Ro[test], vw[test]
    family(
        "Every series against vw, 2013–2024 (net Sharpe; a hindsight family)",
        nm,
        lambda i: sharpe(Rt[i], vt[i], one[: len(Rt)]),
        int(test.sum()),
        False,
    )

    def alphas(i):
        b, e, _ = ols(X[i], R[i])
        return b[0], e

    family("FF6 alpha of every series, full sample", names, alphas, T, False)

    def alphas_vw(i):
        b, e, _ = ols(X[i], Ro[i] - vw[i])
        return b[0], e

    family("FF6 alpha of every series minus vw, full sample", nm, alphas_vw, T, False)

    objs = [k.split("/", 1)[1] for k in s if k.startswith("plain/")]
    cmp = []
    if "pair/min" in s:
        cmp += [(f"hyper/{o}", f"{x}/{o}") for o in objs for x in ["pair", "clique", "plain"]]
    if "aon/min" in s:
        cmp += [(f"{a}/{o}", f"{b}/{o}") for o in objs for a, b in [("aon", "zls"), ("aon", "hyper"), ("zls", "hyper")]]
    if "fplain/min" in s:
        cmp += [(f"{a}/{o}", f"{b}/{o}") for o in objs for a, b in [("fplain", "plain"), ("fhyper", "hyper")]]
    if "plain/msl/0.25" in s:
        cmp += [
            ("plain/msl/0.25", "plain/mom/0.25"),
            ("plain/msl/0.25", "vw"),
            ("plain/msl/0.25", "plain/min"),
            ("hyper/msl/0.25", "plain/msl/0.25"),
            ("plain/mom/0.25", "vw"),
        ]
    if cmp:
        A, Bm, M, nm2 = pairs(cmp, cand, s)
        family(
            "The pre-specified comparisons of the README, full sample (net Sharpe)",
            nm2,
            lambda i: sharpe(A[i], Bm[i], M[i]),
            T,
            True,
            show=15,
        )


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2:])

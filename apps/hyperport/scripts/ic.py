"""Rank information coefficients (ICs) of price and volume signals among the N largest US common stocks.

Usage: py -3.14 apps/hyperport/scripts/ic.py DATA   (the DATA folder of parquet.py)

At each month end t, from 2000-12 to 2024-11, the universe is the N largest stocks by capitalisation at t
(SHRCD 10, 11; NYSE, AMEX, Nasdaq) with 12-1 momentum defined. Nothing about t + 1 enters the universe. The
forward return is the next calendar month's compounded daily return times one plus that month's DLRET. A stock
with neither is dropped from that month, and the share dropped is reported. Signals use calendar months:

  mom .... sum of log returns over months t-11..t-1, all 11 present (Jegadeesh and Titman 1993)
  hi52 ... price at t over the highest daily price of months t-11..t (George and Hwang 2004)
  str .... minus the return of month t (Jegadeesh 1990)
  seas ... mean return of the forecast month's calendar month in the previous 5 years, t+1-12k,
           k = 1..5, at least 3 present (Heston and Sadka 2008)
  lowvol . minus the root mean square daily return over months t-2..t (Ang et al. 2006)
  liq .... minus the mean Amihud illiquidity over months t-11..t (liquid stocks score high)
  indmom . the mean mom of the stock's industry group at t (industry.parquet, when present)
  msl .... the z-score of the mean of z(mom), z(str) and z(lowvol): a calendar-month, unclipped analogue
           of the sweep's msl score, computed as one score

hi52 uses unadjusted CRSP prices, so a split inside the year lowers it. A month with an undefined IC
counts as 0. IC-IR is the mean IC over its standard deviation, times sqrt(12). It is the annual Sharpe ratio of the
signal's IC series, which approximates the information ratio of a costless, unconstrained long-short
rank portfolio when cross-sectional dispersion is stable. "Fitted" combines the single-signal IC series
with weights S^-1 mu fitted on 2001-2012 (a portfolio of single-signal strategies, not one score). The
split is by forecast month: forecasts for 2001-2012 against 2013-2024. Aggregates only.
"""

import os
import sys

import duckdb
import numpy as np

D = sys.argv[1].replace(chr(92), "/").rstrip("/") + "/"
q = f"""
with d as (select permno, date, abs(prc) p, coalesce(ret, 0) r, abs(prc) * shrout cap, vol * abs(prc) dv
           from '{D}daily.parquet'
           where shrcd in (10, 11) and exchcd in (1, 2, 3) and date >= '1994-01-01')
select permno, year(date) * 12 + month(date) - 1 mi, exp(sum(ln(1 + greatest(r, -0.99)))) - 1 ret,
       last(cap order by date) cap, last(p order by date) p, max(p) hi, sum(r * r) ss, count(*) nd,
       avg(abs(r) / nullif(dv, 0)) illiq
from d group by 1, 2"""
m = duckdb.sql(q).df()
ids = np.sort(m["permno"].unique())
m0 = int(m["mi"].min())
T = int(m["mi"].max()) - m0 + 1
col = np.searchsorted(ids, m["permno"].to_numpy())
row = m["mi"].to_numpy() - m0


def wide(name, src=m, r=row, c=col):
    a = np.full((T, len(ids)), np.nan)
    a[r, c] = src[name].to_numpy()
    return a


ret, cap, p, hi, ss, nd, illiq = (wide(k) for k in ["ret", "cap", "p", "hi", "ss", "nd", "illiq"])
dl = duckdb.sql(
    f"select permno, year(date) * 12 + month(date) - 1 mi, dlret from '{D}monthly.parquet' "
    f"where dlret is not null and date >= '1994-01-01'"
).df()
dl = dl[dl["permno"].isin(ids)]
dlret = np.full((T, len(ids)), np.nan)
dlret[dl["mi"].to_numpy() - m0, np.searchsorted(ids, dl["permno"].to_numpy())] = dl["dlret"].to_numpy()


def lag(a, k):
    """a shifted down k months (row t holds a[t-k]); k < 0 looks ahead."""
    b = np.full_like(a, np.nan)
    if k >= 0:
        b[k:] = a[: T - k]
    else:
        b[:k] = a[-k:]
    return b


lr = np.log1p(ret)
sig = {
    "mom": sum(lag(lr, k) for k in range(1, 12)),
    "hi52": p / np.fmax.reduce([lag(hi, k) for k in range(12)]),
    "str": -ret,
    "seas": None,
    "lowvol": -np.sqrt(sum(lag(ss, k) for k in range(3)) / sum(lag(nd, k) for k in range(3))),
    "liq": -np.nanmean(np.stack([lag(illiq, k) for k in range(12)]), 0),
}
sv = np.stack([lag(ret, 12 * k - 1) for k in range(1, 6)])
sig["seas"] = np.where((~np.isnan(sv)).sum(0) >= 3, np.nanmean(sv, 0), np.nan)
if os.path.exists(D + "industry.parquet"):
    ind = duckdb.sql(f"select permno, (ym // 100) * 12 + ym % 100 - 1 mi, grp from '{D}industry.parquet'").df()
    ind = ind[ind["permno"].isin(ids) & (ind["mi"] >= m0) & (ind["mi"] < m0 + T)]
    grp = wide("grp", ind, ind["mi"].to_numpy() - m0, np.searchsorted(ids, ind["permno"].to_numpy()))
    im = np.full_like(grp, np.nan)
    for t in range(T):
        g, mo = grp[t], sig["mom"][t]
        ok = ~np.isnan(g) & ~np.isnan(mo)
        for v in np.unique(g[ok]):
            s = ok & (g == v)
            im[t, s] = mo[s].mean()
    sig["indmom"] = im
r1, d1 = lag(ret, -1), lag(dlret, -1)
fwd = np.where(np.isnan(r1) & np.isnan(d1), np.nan, (1 + np.nan_to_num(r1)) * (1 + np.nan_to_num(d1)) - 1)
S = list(sig) + ["msl"]


def rank(v):
    out = np.full(len(v), np.nan)
    ok = ~np.isnan(v)
    out[ok] = np.argsort(np.argsort(v[ok]))
    return out


def corr(a, b):
    ok = ~np.isnan(a) & ~np.isnan(b)
    return np.corrcoef(a[ok], b[ok])[0, 1] if ok.sum() > 2 else np.nan


def z(v):
    return (v - np.nanmean(v)) / np.nanstd(v)


def icir(c):
    return c.mean() / c.std(ddof=1) * np.sqrt(12)


ts = [t for t in range(T) if 2000 * 12 + 11 <= m0 + t <= 2024 * 12 + 10]
for n in (100, 200, 500):
    ic, fy, drop = [], [], []
    for t in ts:
        ok = ~np.isnan(cap[t]) & ~np.isnan(sig["mom"][t])
        u = np.flatnonzero(ok)[np.argsort(-cap[t, ok])[:n]]
        live = ~np.isnan(fwd[t, u])
        drop.append(1 - live.mean())
        u = u[live]
        f = rank(fwd[t, u])
        msl = z(np.nanmean([z(sig[k][t, u]) for k in ("mom", "str", "lowvol")], 0))
        ic.append([corr(rank(sig[k][t, u]), f) for k in sig] + [corr(rank(msl), f)])
        fy.append((m0 + t + 1) // 12)
    ic = np.nan_to_num(np.array(ic))
    fy = np.array(fy)
    tr, te = fy <= 2012, fy > 2012
    print(
        f"\nN={n}, months {len(ic)} (forecasts 2001-2012 {tr.sum()}, 2013-2024 {te.sum()}); "
        f"mean share dropped for no forward return {np.mean(drop):.4f}"
    )
    print("| Signal | mean IC | t | IC-IR | IC 2001-2012 | IC 2013-2024 | t of the change |")
    print("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
    for j, s in enumerate(S):
        c = ic[:, j]
        a, b = c[tr], c[te]
        tchg = (b.mean() - a.mean()) / np.sqrt(a.var(ddof=1) / len(a) + b.var(ddof=1) / len(b))
        print(
            f"| {s} | {c.mean():.4f} | {c.mean() / c.std(ddof=1) * np.sqrt(len(c)):.2f} | {icir(c):.2f} "
            f"| {a.mean():.4f} | {b.mean():.4f} | {tchg:.2f} |"
        )
    single = ic[:, : len(sig)]
    print("IC correlation matrix (single signals):")
    print(np.round(np.corrcoef(single.T), 2))
    mu, sg = single[tr].mean(0), np.cov(single[tr].T)
    w = np.linalg.solve(sg, mu)
    comb = single @ w
    print(f"fitted weights (2001-2012) {dict(zip(sig, np.round(w / np.abs(w).sum(), 2)))}")
    print(f"fitted combination IC-IR: 2001-2012 {icir(comb[tr]):.2f}, 2013-2024 {icir(comb[te]):.2f}")
    k = S.index("msl")
    print(f"msl IC-IR: 2001-2012 {icir(ic[tr, k]):.2f}, 2013-2024 {icir(ic[te, k]):.2f}, full {icir(ic[:, k]):.2f}")

//! The monthly backtest.
//!
//! At each month end τ the universe is the n largest stocks by capitalisation whose series covers
//! the last T trading days with at least 90% of the returns present. Every rule sees only the window
//! X of those T days (a missing return is 0) and holds its weights, buy-and-hold, to the next month
//! end τ'. A stock whose series ends before τ' earns its compounded daily returns and then its CRSP
//! delisting return, when one is recorded for its last month or the month after; otherwise nothing
//! more, and the month counts it in `nodl`.
//!
//! Rules (the first three are the traditional process, the rest use the hypergraph G of `hg::build`):
//!   ew ..... 1/n                                vw ..... capitalisation weights
//!   cvar ... min CVaR, Σ z ≤ K                  hcvar .. cvar with the cluster and tail rows
//!   herc ... hypergraph-cluster HERC            mom .... cvar over the top half by momentum
//!   hmom ... cvar over the top half by momentum smoothed on G by Zhou's ranking
//! Momentum is the window's compound return without its last 21 days (12-1 momentum when T = 252).

use crate::model::{Spec, herc, solve};
use crate::panel::Panel;
use crate::{Win, hg, spec};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// n, T, K, β, ū; kn neighbours per co-movement hyperedge; tail hyperedges of at most s·n stocks;
/// nc clusters with at most m names each; tail exposure θ; ranking α; seconds per MILP.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cfg {
    pub n: usize,
    pub t: usize,
    pub k: usize,
    pub b: f64,
    pub ub: f64,
    pub kn: usize,
    pub s: f64,
    pub nc: usize,
    pub m: usize,
    pub th: f64,
    pub alpha: f64,
    pub time: f64,
}

impl Default for Cfg {
    fn default() -> Cfg {
        Cfg { n: 100, t: 252, k: 20, b: 0.95, ub: 0.10, kn: 5, s: 0.2, nc: 10, m: 3, th: 0.3, alpha: 0.5, time: 30.0 }
    }
}

pub const RULES: [&str; 7] = ["ew", "vw", "cvar", "hcvar", "herc", "mom", "hmom"];

/// One rule's month: weights at τ and drifted to τ' (PERMNO, weight; nonzero only), the holding
/// return, and for a MILP its status, objective, bound, gap, nodes, replayed CVaR, violation, seconds.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hold {
    pub rule: String,
    pub w: Vec<(u32, f64)>,
    pub d: Vec<(u32, f64)>,
    pub ret: f64,
    pub st: Option<String>,
    pub obj: f64,
    pub bound: f64,
    pub gap: f64,
    pub nodes: i64,
    pub cvar: f64,
    pub viol: f64,
    pub secs: f64,
}

/// A holding month ym (yyyymm) with its T-bill return and the hypergraph of its formation window:
/// edge and tail-edge counts, Ncut and cut-net of the clusters.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Month {
    pub ym: u32,
    pub rf: f64,
    pub edges: usize,
    pub tails: usize,
    pub ncut: f64,
    pub cutnet: f64,
    pub nodl: usize,
    pub h: Vec<Hold>,
}

/// The index of the last trading day of each month.
pub fn ends(day: &[u32]) -> Vec<usize> {
    (0..day.len()).filter(|&i| i + 1 == day.len() || day[i + 1] / 100 != day[i] / 100).collect()
}

fn z(v: &[f64]) -> Vec<f64> {
    let n = v.len() as f64;
    let m = v.iter().sum::<f64>() / n;
    let s = (v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / n).sqrt();
    v.iter().map(|x| if s > 0.0 { (x - m) / s } else { 0.0 }).collect()
}

/// The top half of v, as a mask.
fn top(v: &[f64]) -> Vec<bool> {
    let mut o: Vec<usize> = (0..v.len()).collect();
    o.sort_by(|&a, &b| v[b].total_cmp(&v[a]).then(a.cmp(&b)));
    let mut a = vec![false; v.len()];
    o[..v.len() / 2].iter().for_each(|&i| a[i] = true);
    a
}

/// The month formed at τ and held to τ'; None when fewer than n stocks qualify.
pub fn step(p: &Panel, c: &Cfg, tau: usize, tau1: usize) -> Option<Month> {
    let t0 = (tau + 1).checked_sub(c.t)?;
    let at = |k: usize, d: usize| -> f32 { if d >= p.s0[k] && d < p.end(k) { p.r[k][d - p.s0[k]] } else { f32::NAN } };
    let mut u: Vec<(usize, f32)> = (0..p.id.len())
        .filter(|&k| p.s0[k] <= t0 && p.end(k) > tau)
        .filter_map(|k| {
            let cap = p.cap[k][tau - p.s0[k]];
            let ok = (t0..=tau).filter(|&d| at(k, d).is_finite()).count() as f64 >= 0.9 * c.t as f64;
            (cap.is_finite() && ok).then_some((k, cap))
        })
        .collect();
    if u.len() < c.n {
        return None;
    }
    u.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    u.truncate(c.n);
    let n = c.n;
    let ks: Vec<usize> = u.iter().map(|x| x.0).collect();
    let x = Win {
        t: c.t,
        n,
        x: (t0..=tau)
            .flat_map(|d| ks.iter().map(move |&k| at(k, d)))
            .map(|r| if r.is_finite() { r as f64 } else { 0.0 })
            .collect(),
    };
    // Holding growth g_i over (τ, τ'] with the delisting rule.
    let ym = |d: usize| p.day[d] / 100;
    let next = |m: u32| if m % 100 == 12 { m + 89 } else { m + 1 };
    let mut nodl = 0;
    let g: Vec<f64> = ks
        .iter()
        .map(|&k| {
            let mut g: f64 =
                (tau + 1..=tau1).map(|d| at(k, d)).filter(|r| r.is_finite()).map(|r| 1.0 + r as f64).product();
            // The series ends within (τ, τ'] (its last day may be τ' itself), and not at the
            // end of the calendar, where every surviving series stops.
            if p.end(k) <= tau1 + 1 && p.end(k) < p.day.len() {
                let m = ym(p.end(k) - 1);
                match p.dl[k] {
                    Some((dm, v)) if dm == m || dm == next(m) => g *= 1.0 + v as f64,
                    _ => nodl += 1,
                }
            }
            g
        })
        .collect();
    let (gh, e) = hg::build(&x, c.kn, c.b, ((c.s * n as f64) as usize).max(2));
    let cl = spec::part(&gh, c.nc, p.day[tau] as u64);
    let mo: Vec<f64> = (0..n).map(|i| (0..c.t - 21).map(|t| 1.0 + x.at(t, i)).product::<f64>() - 1.0).collect();
    let sm = gh.rank(&z(&mo), c.alpha);
    let hold = |rule: &str, w: Vec<f64>, o: Option<crate::model::Out>, secs: f64| -> Hold {
        let ret: f64 = (0..n).map(|i| w[i] * (g[i] - 1.0)).sum();
        let pick = |v: &dyn Fn(usize) -> f64| (0..n).filter(|&i| w[i] > 1e-9).map(|i| (p.id[ks[i]], v(i))).collect();
        let (st, obj, bound, gap, nodes, cvar, viol) = o.map_or((None, 0.0, 0.0, 0.0, -1, 0.0, 0.0), |o| {
            (Some(format!("{:?}", o.st)), o.obj, o.bound, o.gap, o.nodes, o.cvar, o.viol)
        });
        Hold {
            rule: rule.into(),
            w: pick(&|i| w[i]),
            d: pick(&|i| w[i] * g[i] / (1.0 + ret)),
            ret,
            st,
            obj,
            bound,
            gap,
            nodes,
            cvar,
            viol,
            secs,
        }
    };
    let ew = vec![1.0 / n as f64; n];
    let milp = |rule: &str, s: Spec| -> Hold {
        let t = Instant::now();
        let o = solve(&x, &s);
        let secs = t.elapsed().as_secs_f64();
        match o {
            Some(o) => hold(rule, o.w.clone(), Some(o), secs),
            // No feasible point within the limit: hold 1/n and record it.
            None => Hold { st: Some("None".into()), ..hold(rule, ew.clone(), None, secs) },
        }
    };
    let f = u.iter().map(|x| x.1 as f64).sum::<f64>();
    let base = Spec { b: c.b, k: c.k, ub: c.ub, cand: None, c: None, e: None, time: c.time };
    let (am, ah) = (top(&mo), top(&sm));
    let h = vec![
        hold("ew", ew.clone(), None, 0.0),
        hold("vw", u.iter().map(|x| x.1 as f64 / f).collect(), None, 0.0),
        milp("cvar", Spec { ..base }),
        milp("hcvar", Spec { c: Some((&cl, c.m)), e: Some((&e, c.th)), ..base }),
        hold("herc", herc(&x, &cl, c.b), None, 0.0),
        milp("mom", Spec { cand: Some(&am), ..base }),
        milp("hmom", Spec { cand: Some(&ah), ..base }),
    ];
    Some(Month {
        ym: ym(tau1),
        rf: p.rf.get(&ym(tau1)).copied().unwrap_or(f64::NAN),
        edges: gh.e.len(),
        tails: e.len(),
        ncut: spec::ncut(&gh, &cl),
        cutnet: spec::cutnet(&gh, &cl),
        nodl,
        h,
    })
}

/// Every holding month in from..=to (yyyymm), formed in parallel; `done` is called per month.
pub fn run(p: &Panel, c: &Cfg, from: u32, to: u32, done: impl Fn(&Month) + Sync) -> Vec<Month> {
    let e = ends(&p.day);
    let mut v: Vec<Month> = e
        .windows(2)
        .filter(|w| (from..=to).contains(&(p.day[w[1]] / 100)))
        .collect::<Vec<_>>()
        .par_iter()
        .filter_map(|w| {
            let m = step(p, c, w[0], w[1])?;
            done(&m);
            Some(m)
        })
        .collect();
    v.sort_by_key(|m| m.ym);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use base::rng::Rng;
    use std::collections::HashMap;

    /// 30 stocks over 400 trading days (20 per month); stock 0 delists on day 370 with −50%.
    fn panel() -> Panel {
        let (nd, ns) = (400, 30);
        let day: Vec<u32> = (0..nd)
            .map(|d| 20000101 + (d / 20) as u32 / 12 * 10000 + (d / 20) as u32 % 12 * 100 + (d % 20) as u32)
            .collect();
        let mut r = Rng::new(11);
        let mut rr = vec![vec![0f32; nd]; ns];
        for d in 0..nd {
            let f = r.unit() - 0.5;
            for k in 0..ns {
                rr[k][d] = (0.01 * f * (1 + k % 3) as f64 + 0.01 * (r.unit() - 0.5) + 0.0003) as f32;
            }
        }
        rr[0].truncate(371);
        let cap = (0..ns).map(|k| vec![(100 + k) as f32; rr[k].len()]).collect();
        let dm = day[370] / 100;
        let mut dl = vec![None; ns];
        dl[0] = Some((dm, -0.5));
        Panel { day, id: (1..=ns as u32).collect(), s0: vec![0; ns], r: rr, cap, dl, rf: HashMap::new() }
    }

    #[test]
    fn ends_are_month_boundaries() {
        assert_eq!(ends(&[20000103, 20000131, 20000201, 20000229, 20000301]), vec![1, 3, 4]);
    }

    #[test]
    fn month_applies_the_delisting_return_and_replays_solves() {
        let p = panel();
        let c = Cfg { n: 20, t: 200, k: 5, ub: 0.3, nc: 4, m: 2, th: 0.6, time: 30.0, ..Cfg::default() };
        let e = ends(&p.day);
        // Hold over month 18 (days 360..380) where stock 0 delists; stock 0 has the smallest cap
        // among the top 20 only if included: caps rise with k, so the universe is stocks 10..30.
        let m = step(&p, &c, e[17], e[18]).unwrap();
        assert_eq!(m.nodl, 0);
        assert_eq!(m.h.len(), RULES.len());
        for h in &m.h {
            let s: f64 = h.w.iter().map(|x| x.1).sum();
            assert!((s - 1.0).abs() < 1e-9, "{} sums to {s}", h.rule);
            let s: f64 = h.d.iter().map(|x| x.1).sum();
            assert!((s - 1.0).abs() < 1e-9, "{} drifts to {s}", h.rule);
            if let Some(st) = &h.st {
                assert_eq!(st, "Optimal", "{}", h.rule);
                assert!(h.viol < 1e-6 && (h.cvar - h.obj).abs() < 1e-6, "{} replay", h.rule);
                assert!(h.w.len() <= c.k);
            }
        }
        // The equal-weight return is the mean of the compounded returns.
        let ks: Vec<usize> = (10..30).collect();
        let g: f64 =
            ks.iter().map(|&k| (e[17] + 1..=e[18]).map(|d| 1.0 + p.r[k][d] as f64).product::<f64>() - 1.0).sum::<f64>()
                / 20.0;
        assert!((m.h[0].ret - g).abs() < 1e-12);
    }

    #[test]
    fn delisted_stock_earns_its_delisting_return() {
        // All 30 stocks: stock 0 (smallest cap) is in the universe and delists inside the month.
        let p = panel();
        let c = Cfg { n: 30, t: 200, k: 5, ub: 0.3, nc: 4, m: 2, th: 0.6, time: 30.0, ..Cfg::default() };
        let e = ends(&p.day);
        let m = step(&p, &c, e[17], e[18]).unwrap();
        let g0 = (e[17] + 1..=370).map(|d| 1.0 + p.r[0][d] as f64).product::<f64>() * 0.5;
        let rest: f64 = (1..30).map(|k| (e[17] + 1..=e[18]).map(|d| 1.0 + p.r[k][d] as f64).product::<f64>()).sum();
        assert!((m.h[0].ret - ((g0 + rest) / 30.0 - 1.0)).abs() < 1e-12);
    }

    #[test]
    fn delisting_on_the_last_day_of_the_month_counts() {
        // Stock 0 trades through τ' itself and delists there.
        let mut p = panel();
        let e = ends(&p.day);
        let mut r = p.r[0].clone();
        r.resize(e[18] + 1, 0.001);
        p.r[0] = r;
        p.cap[0] = vec![100.0; e[18] + 1];
        p.dl[0] = Some((p.day[e[18]] / 100, -0.5));
        let c = Cfg { n: 30, t: 200, k: 5, ub: 0.3, nc: 4, m: 2, th: 0.6, time: 30.0, ..Cfg::default() };
        let m = step(&p, &c, e[17], e[18]).unwrap();
        let g = |k: usize| (e[17] + 1..=e[18]).map(|d| 1.0 + p.r[k][d] as f64).product::<f64>();
        let rest: f64 = (1..30).map(g).sum();
        assert!((m.h[0].ret - ((g(0) * 0.5 + rest) / 30.0 - 1.0)).abs() < 1e-12);
        // At the end of the calendar no series is a delisting.
        assert_eq!(m.nodl, 0);
    }
}

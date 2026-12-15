//! The portfolio rules. `solve` states one MILP over (w, z) and sends it to HiGHS through `lp`:
//!
//! ```text
//!   min  α + 1/((1 − β) T) Σ_t u_t                  Rockafellar and Uryasev (2000), eq. (17)
//!   s.t. u_t ≥ −X_t w − α,  u_t ≥ 0
//!        Σ w = 1,  0 ≤ w_i ≤ ū z_i,  Σ z ≤ K,  z ∈ {0, 1}ⁿ,  z_i = 0 off the candidates
//!        Σ_{i ∈ C} z_i ≤ m          for each cluster C     (category cardinality)
//!        Σ_{i ∈ e} w_i ≤ θ          for each tail hyperedge e   (co-crash exposure)
//! ```
//!
//! The last two row families are the hypergraph's: clusters from `spec::part`, tail hyperedges
//! from `hg::tail`. Every answer is replayed: its CVaR recomputed from the sorted losses at w
//! (`pf::cv::cvar`, the sorting route of the same theorem) and its largest violation of a bound,
//! row or integrality (`lp::Model::viol`).
//!
//! `herc` is the hierarchical equal-risk rule of Raffinot (2018) with the hypergraph's clusters in
//! place of a correlation dendrogram and CVaR as the risk: within a cluster w_i ∝ 1/CVaR_i, and
//! across clusters each cluster portfolio is weighted ∝ 1/CVaR of that portfolio.

use crate::Win;
use lp::{Model, Options, Status};
use pf::cv::cvar;

/// The data of one program; `c` = (cluster of each stock, m), `e` = (tail hyperedges, θ).
pub struct Spec<'a> {
    pub b: f64,
    pub k: usize,
    pub ub: f64,
    pub cand: Option<&'a [bool]>,
    pub c: Option<(&'a [usize], usize)>,
    pub e: Option<(&'a [Vec<usize>], f64)>,
    pub time: f64,
}

/// A solve and its replay: w (cleaned to Σ w = 1), the solver's objective, bound, gap and nodes,
/// the CVaR recomputed at w and the largest violation of the raw solution.
#[derive(Clone, Debug)]
pub struct Out {
    pub w: Vec<f64>,
    pub st: Status,
    pub obj: f64,
    pub bound: f64,
    pub gap: f64,
    pub nodes: i64,
    pub cvar: f64,
    pub viol: f64,
}

/// OUTPUT None when HiGHS returns no feasible point (infeasible, or the limit hit first).
pub fn solve(x: &Win, s: &Spec) -> Option<Out> {
    let (t, n) = (x.t, x.n);
    let mut m = Model::new(false);
    let w: Vec<usize> = (0..n).map(|_| m.var(0.0, s.ub, 0.0)).collect();
    let z: Vec<usize> = (0..n).map(|i| m.int(0.0, if s.cand.is_none_or(|a| a[i]) { 1.0 } else { 0.0 }, 0.0)).collect();
    let al = m.var(-lp::INF, lp::INF, 1.0);
    for k in 0..t {
        let u = m.var(0.0, lp::INF, 1.0 / ((1.0 - s.b) * t as f64));
        // X_t w + α + u_t ≥ 0
        m.ge((0..n).map(|i| (w[i], x.at(k, i))).chain([(al, 1.0), (u, 1.0)]), 0.0);
    }
    m.eq(w.iter().map(|&j| (j, 1.0)), 1.0);
    for i in 0..n {
        m.le([(w[i], 1.0), (z[i], -s.ub)], 0.0);
    }
    m.le(z.iter().map(|&j| (j, 1.0)), s.k as f64);
    if let Some((c, cap)) = s.c {
        for g in 0..=c.iter().copied().max().unwrap_or(0) {
            m.le((0..n).filter(|&i| c[i] == g).map(|i| (z[i], 1.0)), cap as f64);
        }
    }
    if let Some((e, th)) = s.e {
        for h in e {
            m.le(h.iter().map(|&i| (w[i], 1.0)), th);
        }
    }
    let r = m.highs(&Options { time: s.time, gap: 1e-4, ..Options::default() });
    if !r.feasible {
        return None;
    }
    let v = m.viol(&r.sol.x);
    let mut wv: Vec<f64> = w.iter().map(|&j| r.sol.x[j].max(0.0)).collect();
    let f: f64 = wv.iter().sum();
    wv.iter_mut().for_each(|a| *a /= f);
    Some(Out {
        cvar: cvar(&x.loss(&wv), s.b),
        w: wv,
        st: r.sol.st,
        obj: r.sol.obj,
        bound: r.sol.bound,
        gap: r.gap,
        nodes: r.nodes.unwrap_or(-1),
        viol: v,
    })
}

/// The hypergraph-cluster HERC weights over all n stocks.
pub fn herc(x: &Win, c: &[usize], b: f64) -> Vec<f64> {
    let n = x.n;
    // A stock with no loss in its tail (CVaR ≤ 0) gets the smallest positive risk of the window.
    let rk: Vec<f64> = (0..n).map(|i| cvar(&x.col(i).iter().map(|r| -r).collect::<Vec<_>>(), b)).collect();
    let lo = rk.iter().copied().filter(|&r| r > 0.0).fold(f64::INFINITY, f64::min);
    let rk: Vec<f64> = rk.iter().map(|&r| if r > 0.0 { r } else { lo }).collect();
    let k = c.iter().copied().max().map_or(0, |m| m + 1);
    let mut w = vec![0.0; n];
    let mut a = vec![0.0; k];
    for g in 0..k {
        let s: Vec<usize> = (0..n).filter(|&i| c[i] == g).collect();
        if s.is_empty() {
            continue;
        }
        let f: f64 = s.iter().map(|&i| 1.0 / rk[i]).sum();
        let mut v = vec![0.0; n];
        for &i in &s {
            v[i] = 1.0 / rk[i] / f;
        }
        let r = cvar(&x.loss(&v), b);
        a[g] = 1.0 / if r > 0.0 { r } else { lo };
        for &i in &s {
            w[i] = v[i] * a[g];
        }
    }
    let f: f64 = w.iter().sum();
    w.iter().map(|v| v / f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base::rng::Rng;

    /// T = 120 days of n = 12 stocks: three blocks of four sharing a factor, block 2 more volatile.
    fn win() -> Win {
        let (t, n) = (120, 12);
        let mut r = Rng::new(3);
        let mut g = || r.unit() - 0.5;
        let mut x = vec![0.0; t * n];
        for k in 0..t {
            let f = [g(), g(), g()];
            for i in 0..n {
                let s = [0.01, 0.015, 0.03][i / 4];
                x[k * n + i] = s * (f[i / 4] + 0.5 * g()) + 0.0005;
            }
        }
        Win { t, n, x }
    }

    #[test]
    fn milp_replays_and_respects_its_rows() {
        let x = win();
        let s = Spec { b: 0.9, k: 4, ub: 0.4, cand: None, c: None, e: None, time: 60.0 };
        let o = solve(&x, &s).unwrap();
        assert_eq!(o.st, Status::Optimal);
        assert!(o.viol < 1e-6);
        assert!((o.cvar - o.obj).abs() < 1e-6, "replayed CVaR {} against objective {}", o.cvar, o.obj);
        assert!(o.w.iter().filter(|&&v| v > 1e-9).count() <= 4);
        assert!(o.w.iter().all(|&v| v <= 0.4 + 1e-9));
        // The volatile block carries less weight than the calm one.
        assert!(o.w[8..].iter().sum::<f64>() < o.w[..4].iter().sum::<f64>());
    }

    #[test]
    fn hypergraph_rows_bind_and_cost_risk() {
        let x = win();
        let free = solve(&x, &Spec { b: 0.9, k: 4, ub: 0.4, cand: None, c: None, e: None, time: 60.0 }).unwrap();
        let c: Vec<usize> = (0..12).map(|i| i / 4).collect();
        let e = vec![(0..6).collect::<Vec<_>>()];
        let s = Spec { b: 0.9, k: 4, ub: 0.4, cand: None, c: Some((&c, 1)), e: Some((&e, 0.5)), time: 60.0 };
        let o = solve(&x, &s).unwrap();
        assert!(o.viol < 1e-6 && (o.cvar - o.obj).abs() < 1e-6);
        for g in 0..3 {
            assert!((0..12).filter(|&i| c[i] == g && o.w[i] > 1e-9).count() <= 1);
        }
        assert!(o.w[..6].iter().sum::<f64>() <= 0.5 + 1e-9);
        assert!(o.obj >= free.obj - 1e-9);
        // Candidates exclude stocks 0..4.
        let a: Vec<bool> = (0..12).map(|i| i >= 4).collect();
        let s = Spec { b: 0.9, k: 4, ub: 0.4, cand: Some(&a), c: None, e: None, time: 60.0 };
        assert!(solve(&x, &s).unwrap().w[..4].iter().all(|&v| v < 1e-9));
    }

    #[test]
    fn herc_sums_to_one_and_underweights_risk() {
        let x = win();
        let c: Vec<usize> = (0..12).map(|i| i / 4).collect();
        let w = herc(&x, &c, 0.9);
        assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-12 && w.iter().all(|&v| v > 0.0));
        assert!(w[8..].iter().sum::<f64>() < w[..4].iter().sum::<f64>());
    }
}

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
//! from `hg::tail`. Four optional terms extend the program:
//!
//! - Benchmark w_B (index tracking): the losses become the active losses −X_t(w − w_B), so the
//!   rows read X_t w + α + u_t ≥ X_t w_B.
//! - Rebalancing cost (Cornuéjols, Peña, Tütüncü 2018, §6.4): + κ Σ_i τ_i with τ_i ≥ ±(w_i − w⁰_i),
//!   w⁰ the drifted holdings and κ the cost per unit traded spread over the holding days.
//! - Robust hyperedge term. The mean returns may be wrong by δ_i ζ_e for every stock i of tail
//!   hyperedge e, one shock per hyperedge (its stocks fall together), with 0 ≤ ζ_e ≤ 1 and
//!   Σ_e ζ_e ≤ Γ (the budget of Bertsimas and Sim 2004, taken over hyperedges rather than stocks).
//!   The worst case adds max_ζ Σ_e ζ_e a_e, a_e = Σ_{i∈e} δ_i w_i, to the loss of every scenario,
//!   so to CVaR. By LP duality (Nemirovski, Lectures on LP, §3.3.6 and Exercise 3.11) it equals
//!   min Γλ + Σ_e v_e over v_e ≥ a_e − λ, v ≥ 0, λ ≥ 0: linear rows, and the MILP stays a MILP.
//!   Its value is the sum of the ⌊Γ⌋ largest a_e plus (Γ − ⌊Γ⌋) times the next.
//! - Return scores μ with a CVaR budget c (the mean–CVaR frontier in its risk-constrained form,
//!   Krokhmal, Palmquist and Uryasev 2002, Theorem 3): the objective becomes min −μᵀw and the
//!   CVaR expression becomes the row α + 1/((1 − β) T) Σ_t u_t ≤ c. The row holds exactly when
//!   CVaR_β(w) ≤ c, since CVaR is the minimum of that expression over α.
//!
//! Every answer is replayed: its CVaR recomputed from the sorted losses at w (`finance::risk::cvar`, the
//! sorting route of the same theorem), the extra terms recomputed directly at w (the robust term
//! by sorting, the primal side of the duality) and compared with the solver's objective, and its
//! largest violation of a bound, row or integrality (`lp::Model::viol`). The replayed objective is
//! CVaR + `pen`, or `pen` alone (= −μᵀw plus any other terms) when μ is given.
//!
//! `herc` is the hierarchical equal-risk rule of Raffinot (2018) with the hypergraph's clusters in
//! place of a correlation dendrogram and CVaR as the risk: within a cluster w_i ∝ 1/CVaR_i, and
//! across clusters each cluster portfolio is weighted ∝ 1/CVaR of that portfolio.

use crate::Win;
use finance::risk::{ConfidenceLevel, LossSeries, cvar};
use lp::{Model, Options, Status};

/// The robust term's data: hyperedges, δ, Γ.
pub type Rob<'a> = (&'a [Vec<usize>], &'a [f64], f64);

/// The data of one program; `c` = (cluster of each stock, m), `e` = (tail hyperedges, θ),
/// `bench` = w_B, `w0` = (w⁰, κ), `rob` = (hyperedges, δ, Γ), `mu` = (μ, CVaR budget c).
#[derive(Clone, Copy)]
pub struct Spec<'a> {
    pub b: f64,
    pub k: usize,
    pub ub: f64,
    /// Selection packing rows (e, b): at most b names in e.
    pub zp: Option<&'a [(Vec<usize>, usize)]>,
    pub cand: Option<&'a [bool]>,
    pub c: Option<(&'a [usize], usize)>,
    pub e: Option<(&'a [Vec<usize>], f64)>,
    pub bench: Option<&'a [f64]>,
    pub w0: Option<(&'a [f64], f64)>,
    pub rob: Option<Rob<'a>>,
    pub mu: Option<(&'a [f64], f64)>,
    pub time: f64,
}

impl Spec<'_> {
    /// The base program: CVaR at level b, at most k names of weight at most ub.
    pub fn new(b: f64, k: usize, ub: f64, time: f64) -> Spec<'static> {
        Spec { b, k, ub, zp: None, cand: None, c: None, e: None, bench: None, w0: None, rob: None, mu: None, time }
    }
}

/// The robust term at w: the sum of the ⌊Γ⌋ largest a_e plus (Γ − ⌊Γ⌋) times the next.
pub fn worst(e: &[Vec<usize>], d: &[f64], g: f64, w: &[f64]) -> f64 {
    let mut a: Vec<f64> = e.iter().map(|h| h.iter().map(|&i| d[i] * w[i]).sum()).collect();
    a.sort_by(|x, y| y.total_cmp(x));
    let k = (g.floor() as usize).min(a.len());
    a[..k].iter().sum::<f64>() + a.get(k).map_or(0.0, |x| (g - g.floor()) * x)
}

/// A solve and its replay: w (cleaned to Σ w = 1), the solver's objective, bound, gap and nodes,
/// the CVaR recomputed at w, the extra terms recomputed at w (`pen`; the objective is cvar + pen)
/// and the largest violation of the raw solution.
#[derive(Clone, Debug)]
pub struct Out {
    pub w: Vec<f64>,
    pub st: Status,
    pub obj: f64,
    pub bound: f64,
    pub gap: f64,
    pub nodes: i64,
    pub cvar: f64,
    pub pen: f64,
    pub viol: f64,
}

/// None for invalid tail inputs, no feasible point or a nonfinite replay.
pub fn solve(x: &Win, s: &Spec) -> Option<Out> {
    let (t, n) = (x.t, x.n);
    let level = ConfidenceLevel::new(s.b).ok()?;
    let q = level.excess_weight(t).ok()?;
    let mut m = Model::new(false);
    let w: Vec<usize> = (0..n).map(|i| m.var(0.0, s.ub, s.mu.map_or(0.0, |(mu, _)| -mu[i]))).collect();
    // CVaR's weight in the objective: 1, or 0 when it is the budget row instead.
    let r = if s.mu.is_some() { 0.0 } else { 1.0 };
    let z: Vec<usize> = (0..n).map(|i| m.int(0.0, if s.cand.is_none_or(|a| a[i]) { 1.0 } else { 0.0 }, 0.0)).collect();
    let al = m.var(-lp::INF, lp::INF, r);
    let mut us = Vec::with_capacity(t);
    for k in 0..t {
        let u = m.var(0.0, lp::INF, r * q);
        us.push(u);
        // X_t w + α + u_t ≥ X_t w_B (w_B = 0 without a benchmark)
        let rhs = s.bench.map_or(0.0, |wb| (0..n).map(|i| x.at(k, i) * wb[i]).sum());
        m.ge((0..n).map(|i| (w[i], x.at(k, i))).chain([(al, 1.0), (u, 1.0)]), rhs);
    }
    if let Some((_, c)) = s.mu {
        m.le([(al, 1.0)].into_iter().chain(us.iter().map(|&u| (u, q))), c);
    }
    if let Some((w0, kap)) = s.w0 {
        for i in 0..n {
            let tau = m.var(0.0, lp::INF, kap);
            m.ge([(tau, 1.0), (w[i], -1.0)], -w0[i]);
            m.ge([(tau, 1.0), (w[i], 1.0)], w0[i]);
        }
    }
    if let Some((e, d, g)) = s.rob {
        let lam = m.var(0.0, lp::INF, g);
        for h in e {
            let v = m.var(0.0, lp::INF, 1.0);
            m.ge([(v, 1.0), (lam, 1.0)].into_iter().chain(h.iter().map(|&i| (w[i], -d[i]))), 0.0);
        }
    }
    m.eq(w.iter().map(|&j| (j, 1.0)), 1.0);
    for i in 0..n {
        m.le([(w[i], 1.0), (z[i], -s.ub)], 0.0);
    }
    m.le(z.iter().map(|&j| (j, 1.0)), s.k as f64);
    for (e, b) in s.zp.unwrap_or_default() {
        m.le(e.iter().map(|&i| (z[i], 1.0)), *b as f64);
    }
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
    let loss = match s.bench {
        Some(wb) => x.loss(&wv).iter().zip(x.loss(wb)).map(|(a, b)| a - b).collect(),
        None => x.loss(&wv),
    };
    let pen = s.w0.map_or(0.0, |(w0, kap)| kap * wv.iter().zip(w0).map(|(a, b)| (a - b).abs()).sum::<f64>())
        + s.rob.map_or(0.0, |(e, d, g)| worst(e, d, g, &wv))
        - s.mu.map_or(0.0, |(mu, _)| mu.iter().zip(&wv).map(|(a, b)| a * b).sum::<f64>());
    Some(Out {
        cvar: LossSeries::new(loss).ok()?.cvar(level),
        pen,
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

    /// Milp replays and respects its rows.
    #[test]
    fn milp_replay() {
        let x = win();
        let s = Spec::new(0.9, 4, 0.4, 60.0);
        let o = solve(&x, &s).unwrap();
        assert_eq!(o.st, Status::Optimal);
        assert!(o.viol < 1e-6);
        assert!((o.cvar - o.obj).abs() < 1e-6, "replayed CVaR {} against objective {}", o.cvar, o.obj);
        assert!(o.w.iter().filter(|&&v| v > 1e-9).count() <= 4);
        assert!(o.w.iter().all(|&v| v <= 0.4 + 1e-9));
        // The volatile block carries less weight than the calm one.
        assert!(o.w[8..].iter().sum::<f64>() < o.w[..4].iter().sum::<f64>());
    }

    /// Packing limits selection even when weights are small.
    #[test]
    fn packing_limit() {
        let x = win();
        let base = Spec::new(0.9, 4, 0.4, 60.0);
        assert!(solve(&x, &base).is_some());
        let rows = vec![((0..x.n).collect(), 2)];
        assert!(solve(&x, &Spec { zp: Some(&rows), ..base }).is_none());
    }

    /// Hypergraph rows bind and cost risk.
    #[test]
    fn hypergraph_rows() {
        let x = win();
        let free = solve(&x, &Spec::new(0.9, 4, 0.4, 60.0)).unwrap();
        let c: Vec<usize> = (0..12).map(|i| i / 4).collect();
        let e = vec![(0..6).collect::<Vec<_>>()];
        let s = Spec { c: Some((&c, 1)), e: Some((&e, 0.5)), ..Spec::new(0.9, 4, 0.4, 60.0) };
        let o = solve(&x, &s).unwrap();
        assert!(o.viol < 1e-6 && (o.cvar - o.obj).abs() < 1e-6);
        for g in 0..3 {
            assert!((0..12).filter(|&i| c[i] == g && o.w[i] > 1e-9).count() <= 1);
        }
        assert!(o.w[..6].iter().sum::<f64>() <= 0.5 + 1e-9);
        assert!(o.obj >= free.obj - 1e-9);
        // Candidates exclude stocks 0..4.
        let a: Vec<bool> = (0..12).map(|i| i >= 4).collect();
        let s = Spec { cand: Some(&a), ..Spec::new(0.9, 4, 0.4, 60.0) };
        assert!(solve(&x, &s).unwrap().w[..4].iter().all(|&v| v < 1e-9));
    }

    /// Extra terms replay and act.
    #[test]
    fn extra_terms() {
        let x = win();
        let base = Spec::new(0.9, 4, 0.4, 60.0);
        let free = solve(&x, &base).unwrap();
        // Rebalancing cost: from holdings w⁰ = free, a positive κ keeps w⁰; the replay matches.
        let o = solve(&x, &Spec { w0: Some((&free.w, 0.05)), ..base }).unwrap();
        assert!((o.cvar + o.pen - o.obj).abs() < 1e-6 && o.viol < 1e-6);
        assert!(o.w.iter().zip(&free.w).all(|(a, b)| (a - b).abs() < 1e-6));
        // Robust term with Γ = 1.5 over two hyperedges: the replayed (sorted) value equals the dual's.
        let e = vec![(0..4).collect::<Vec<_>>(), (4..12).collect()];
        let d = vec![0.002; 12];
        let o = solve(&x, &Spec { rob: Some((&e, &d, 1.5)), ..base }).unwrap();
        assert!((o.cvar + o.pen - o.obj).abs() < 1e-6 && o.viol < 1e-6, "{} + {} vs {}", o.cvar, o.pen, o.obj);
        assert!(o.obj >= free.obj - 1e-9);
        assert!(
            (worst(&e, &d, 1.5, &[1.0 / 12.0; 12]) - (0.002 * 8.0 / 12.0 + 0.5 * 0.002 * 4.0 / 12.0)).abs() < 1e-15
        );
        // Tracking 1/n: the active CVaR replays, and the benchmark itself is feasible, so the optimum is at most 0.
        let wb = vec![1.0 / 12.0; 12];
        let o = solve(&x, &Spec { bench: Some(&wb), k: 12, ub: 1.0, ..base }).unwrap();
        assert!((o.cvar - o.obj).abs() < 1e-6 && o.obj <= 1e-6);
        let o = solve(&x, &Spec { bench: Some(&wb), ..base }).unwrap();
        assert!((o.cvar - o.obj).abs() < 1e-6 && o.obj > 0.0);
    }

    /// Scores fill the cvar budget.
    #[test]
    fn score_budget() {
        let x = win();
        let base = Spec::new(0.9, 4, 0.4, 60.0);
        let free = solve(&x, &base).unwrap();
        let mu: Vec<f64> = (0..12).map(|i| i as f64 / 11.0).collect();
        let score = |w: &[f64]| mu.iter().zip(w).map(|(a, b)| a * b).sum::<f64>();
        // A budget 25% above the minimum: the replay is −μᵀw, the budget holds, and the minimum-CVaR
        // point is feasible, so the score is at least its score.
        let c = 1.25 * free.cvar;
        let o = solve(&x, &Spec { mu: Some((&mu, c)), ..base }).unwrap();
        assert!((o.pen - o.obj).abs() < 1e-6 && (o.pen + score(&o.w)).abs() < 1e-12 && o.viol < 1e-6);
        assert!(o.cvar <= c + 1e-6 && score(&o.w) >= score(&free.w) - 1e-6);
        // No binding budget: the K = 4 names of weight at most 0.4 with the highest scores.
        let o = solve(&x, &Spec { mu: Some((&mu, 1.0)), ..base }).unwrap();
        assert!((score(&o.w) - (0.4 * (11.0 + 10.0) + 0.2 * 9.0) / 11.0).abs() < 1e-6);
    }

    /// Herc sums to one and underweights risk.
    #[test]
    fn herc_weights() {
        let x = win();
        let c: Vec<usize> = (0..12).map(|i| i / 4).collect();
        let w = herc(&x, &c, 0.9);
        assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-12 && w.iter().all(|&v| v > 0.0));
        assert!(w[8..].iter().sum::<f64>() < w[..4].iter().sum::<f64>());
    }
}

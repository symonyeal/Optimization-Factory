//! The sweep: constraint structure × objective, for the held-out Sharpe search and the test of
//! higher-order necessity.
//!
//! Structures (each with the clusters C of `spec::part`, except plain):
//!   plain .. no hypergraph rows
//!   hyper .. Σ_{i∈e} w_i ≤ θ on each tail hyperedge e (hcvar's rows)
//!   pair ... w_i + w_j ≤ 2θ/s̄ on each edge ij of the 2-section of E, s̄ the mean |e|: the pairwise
//!            reduction with the same weight per name as an average hyperedge cap
//!   clique . Σ_{i∈q} w_i ≤ θ on each maximal clique q of the 2-section: the sets a pairwise
//!            observer can name. They equal E's maximal hyperedges iff E is conformal
//!            (`hyper::acyclic`), so hyper and clique differ only in non-conformal months.
//!   zls .... hyper's rows with C refined by single-vertex moves under Zhou's Ncut (`spec::refine`,
//!            splitting function `clique`)
//!   aon .... hyper's rows with C refined the same way under the all-or-nothing Ncut (`aon`)
//! hyper, pair and clique share C because Zhou's normalized hypergraph Laplacian is the Laplacian
//! of a weighted clique expansion (Agarwal, Branson and Belongie, ICML 2006): spectral clusters
//! carry no information a pairwise graph lacks, and those three test the rows of E. zls and aon
//! share E and the start C and differ only in the splitting function, graph-reducible against
//! not (Ihler, Wagner and Wagner 1993): they test the clusters. Cfg `only` restricts the structures.
//! With Cfg scen = "fhs" every MILP sees the volatility-filtered scenarios of `garch` and each
//! structure's name gains the prefix f (fplain, fhyper, ...).
//!
//! Objectives: min CVaR ("min"), and for each score s and budget ρ the max sᵀw with CVaR at most
//! (1 + ρ) times the structure's own minimum (`model`). Scores are cross-sectional z-scores
//! clipped to [−3, 3], from the window only:
//!   mom .. 12-1 momentum (Jegadeesh and Titman 1993)
//!   hi52 . last price over the window's highest (George and Hwang 2004)
//!   seas . the return of the window's first 21 days, the calendar month of the holding month a
//!          year before (Heston and Sadka 2008)
//!   comp . the z-score of the mean of the three
//!   msl .. the z-score of the mean of z(mom), z(str) and z(lowvol): str minus the return of the
//!          window's last 21 days (Jegadeesh 1990), lowvol minus the volatility of its last 63 days
//!          (Ang et al. 2006). Signs from those sources and equal weights, fixed before any run:
//!          weights fitted to the ICs did not survive 2013-2024 (README, Stage 5).
//! Cfg `scores` restricts the scores.
//! Each holding also records s21, the volatility of its daily returns over the window's last 21
//! days, for the volatility-managed overlay of Moreira and Muir (2017), applied in the analysis.

use crate::bt::{Cfg, Form, Hold, form, z};
use crate::model::Spec;
use crate::panel::Panel;
use crate::{Win, kg, spec};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::Instant;

pub const STRUCTS: [&str; 6] = ["plain", "hyper", "pair", "clique", "zls", "aon"];
pub const SCORES: [&str; 5] = ["mom", "hi52", "seas", "comp", "msl"];
pub const RHOS: [f64; 3] = [0.25, 0.5, 1.0];
/// Most maximal cliques enumerated in a month; past it the clique structure holds 1/n.
const CLIQUES: usize = 5000;
/// Most refinement moves.
const MOVES: usize = 10_000;

/// A family of rows Σ_{i∈e} w_i ≤ θ.
type Rows<'a> = Option<(&'a [Vec<usize>], f64)>;

/// One month: the tail family's structure (conformal, α-acyclic, maximal cliques when within the
/// limit, 2-section edges), the partitions' Ncuts (Zhou's of C and of zls's clusters, all-or-nothing
/// of C and of aon's and zls's clusters) and the Rand distance between zls's and aon's clusters, every
/// holding named structure/objective, and s21 per holding.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Month {
    pub ym: u32,
    pub rf: f64,
    pub tails: usize,
    pub conformal: bool,
    pub alpha: bool,
    pub cliques: Option<usize>,
    pub pairs: usize,
    #[serde(default)]
    pub ncut: [f64; 5],
    #[serde(default)]
    pub rand: f64,
    pub h: Vec<Hold>,
    pub s21: Vec<f64>,
}

/// The scores of the window x by name, in SCORES order.
pub fn scores(x: &Win) -> Vec<Vec<f64>> {
    let clip = |v: Vec<f64>| v.into_iter().map(|a| a.clamp(-3.0, 3.0)).collect::<Vec<_>>();
    let mom = z(&kg::momentum(x));
    let hi = z(&(0..x.n)
        .map(|i| {
            let mut p = 1.0;
            let mut top: f64 = 1.0;
            for t in 0..x.t {
                p *= 1.0 + x.at(t, i);
                top = top.max(p);
            }
            p / top
        })
        .collect::<Vec<_>>());
    let seas =
        z(&(0..x.n).map(|i| (0..21.min(x.t)).map(|t| 1.0 + x.at(t, i)).product::<f64>() - 1.0).collect::<Vec<_>>());
    let comp = z(&(0..x.n).map(|i| (mom[i] + hi[i] + seas[i]) / 3.0).collect::<Vec<_>>());
    let last = |d: usize| x.t.saturating_sub(d)..x.t;
    let st = z(&(0..x.n).map(|i| 1.0 - last(21).map(|t| 1.0 + x.at(t, i)).product::<f64>()).collect::<Vec<_>>());
    let lv = z(&(0..x.n).map(|i| -last(63).map(|t| x.at(t, i).powi(2)).sum::<f64>().sqrt()).collect::<Vec<_>>());
    let msl = z(&(0..x.n).map(|i| (mom[i] + st[i] + lv[i]) / 3.0).collect::<Vec<_>>());
    vec![clip(mom), clip(hi), clip(seas), clip(comp), clip(msl)]
}

/// The volatility of w's daily returns over the last 21 days of x.
fn s21(x: &Win, w: &[(u32, f64)], id: &[u32]) -> f64 {
    let r: Vec<f64> = (x.t.saturating_sub(21)..x.t)
        .map(|t| w.iter().map(|&(k, a)| a * x.at(t, id.iter().position(|&j| j == k).unwrap())).sum())
        .collect();
    let m = r.iter().sum::<f64>() / r.len() as f64;
    (r.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / (r.len() - 1) as f64).sqrt()
}

/// The pairs of the 2-section of e, each once.
fn pairs(e: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let s: BTreeSet<(usize, usize)> = e
        .iter()
        .flat_map(|h| h.iter().flat_map(|&u| h.iter().filter(move |&&v| u < v).map(move |&v| (u, v))))
        .collect();
    s.into_iter().map(|(u, v)| vec![u, v]).collect()
}

/// The fraction of vertex pairs that a and b treat differently (together in one, apart in the other).
fn rand(a: &[usize], b: &[usize]) -> f64 {
    let n = a.len();
    let d =
        (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).filter(|&(i, j)| (a[i] == a[j]) != (b[i] == b[j])).count();
    d as f64 / (n * (n - 1) / 2).max(1) as f64
}

/// The month formed at τ and held to τ'.
pub fn step(p: &Panel, c: &Cfg, tau: usize, tau1: usize) -> Option<Month> {
    let f: Form = form(p, c, tau, tau1)?;
    let hist = &f.history;
    let n = hist.x.n;
    let base = Spec::new(c.b, c.k, c.ub, c.time);
    let pr = pairs(&hist.e);
    let sbar = hist.e.iter().map(Vec::len).sum::<usize>() as f64 / hist.e.len().max(1) as f64;
    let cq = hyper::acyclic::cliques(&hist.e, CLIQUES);
    let zls = spec::refine(&hist.gh, &hist.cl, spec::clique, MOVES);
    let aon = spec::refine(&hist.gh, &hist.cl, spec::aon, MOVES);
    let tails = Some((&hist.e[..], c.th));
    // Each structure's clusters and rows; None when its rows could not be built.
    let structs: [(Option<&[usize]>, Option<Rows>); 6] = [
        (None, Some(None)),
        (Some(&hist.cl), Some(tails)),
        (Some(&hist.cl), Some(Some((&pr, 2.0 * c.th / sbar.max(2.0))))),
        (Some(&hist.cl), cq.as_deref().map(|q| Some((q, c.th)))),
        (Some(&zls), Some(tails)),
        (Some(&aon), Some(tails)),
    ];
    let sc = scores(&hist.x);
    let mut h = vec![f.hold("vw", hist.vw.clone(), None, 0.0), f.hold("ew", vec![1.0 / n as f64; n], None, 0.0)];
    for (s, (cl, rows)) in STRUCTS.iter().zip(structs) {
        if !c.only.is_empty() && !c.only.iter().any(|o| o == s) {
            continue;
        }
        let name = if c.scen == crate::formation::Scenarios::Filtered { format!("f{s}") } else { s.to_string() };
        let s = name.as_str();
        let names = std::iter::once(format!("{s}/min")).chain(
            SCORES
                .iter()
                .filter(|k| c.scores.is_empty() || c.scores.iter().any(|o| o == *k))
                .flat_map(|k| RHOS.iter().map(move |r| format!("{s}/{k}/{r}"))),
        );
        let Some(rows) = rows else {
            // Too many cliques: hold 1/n under every objective of the structure.
            h.extend(names.map(|r| f.none(&r, 0.0)));
            continue;
        };
        let spec = Spec { c: cl.map(|a| (a, c.m)), e: rows, ..base };
        let m = f.milp(&format!("{s}/min"), spec, Instant::now());
        let min = if m.st.as_deref() == Some("None") { 0.0 } else { m.cvar };
        h.push(m);
        for (k, mu) in sc.iter().enumerate() {
            if !c.scores.is_empty() && !c.scores.iter().any(|o| o == SCORES[k]) {
                continue;
            }
            for rho in RHOS {
                h.push(f.scored(&format!("{s}/{}/{rho}", SCORES[k]), spec, mu, (1.0 + rho) * min));
            }
        }
    }
    let s21 = h.iter().map(|g| s21(&hist.x, &g.w, &hist.id)).collect();
    Some(Month {
        ym: f.ym,
        rf: f.rf,
        tails: hist.e.len(),
        conformal: hyper::acyclic::conformal(&hist.e),
        alpha: hyper::acyclic::alpha(&hist.e),
        cliques: cq.as_ref().map(Vec::len),
        pairs: pr.len(),
        ncut: [
            spec::ncut(&hist.gh, &hist.cl),
            spec::ncut(&hist.gh, &zls),
            spec::ncut_by(&hist.gh, &hist.cl, spec::aon),
            spec::ncut_by(&hist.gh, &aon, spec::aon),
            spec::ncut_by(&hist.gh, &zls, spec::aon),
        ],
        rand: rand(&zls, &aon),
        h,
        s21,
    })
}

/// Every holding month in from..=to (yyyymm), formed in parallel.
pub fn run(p: &Panel, c: &Cfg, from: u32, to: u32, done: impl Fn(u32) + Sync) -> Vec<Month> {
    let e = crate::bt::ends(&p.day);
    let mut v: Vec<Month> = e
        .par_windows(2)
        .filter(|w| (from..=to).contains(&(p.day[w[1]] / 100)))
        .filter_map(|w| {
            let m = step(p, c, w[0], w[1])?;
            done(m.ym);
            Some(m)
        })
        .collect();
    v.sort_by_key(|m| m.ym);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_and_pairs() {
        // Stock 0 rises steadily, stock 1 falls, stock 2 rises then falls back to half its peak.
        let t = 60;
        let x: Vec<f64> = (0..t).flat_map(|d| [0.01, -0.01, if d < 30 { 0.03 } else { -0.03 }]).collect();
        let s = scores(&Win { t, n: 3, x });
        // Only stock 0 ends at its high, so its hi52 score is the largest.
        assert!(s[1][0] > s[1][1] && s[1][0] > s[1][2]);
        assert!(s.iter().flatten().all(|v| v.abs() <= 3.0));
        // msl is a z-score, so it sums to zero.
        assert!((s[4].iter().sum::<f64>()).abs() < 1e-9);
        let x2: Vec<f64> = (0..t)
            .flat_map(|d| [0.0, if d % 2 == 0 { -0.02 } else { 0.02 }, if d >= t - 21 { -0.01 } else { 0.0 }])
            .collect();
        let s2 = scores(&Win { t, n: 3, x: x2 });
        // Stock 0 is flat. Stock 1 alternates: it lost over the momentum days, gained over the last 21
        // (reversal sells it) and is the most volatile, so it is worst on all three and lowest on msl.
        assert!(s2[4][1] < s2[4][0] && s2[4][1] < s2[4][2], "{s2:?}");
        assert_eq!(pairs(&[vec![0, 1, 2], vec![1, 2]]), vec![vec![0, 1], vec![0, 2], vec![1, 2]]);
        assert_eq!(rand(&[0, 0, 1], &[0, 0, 1]), 0.0);
        assert!((rand(&[0, 0, 1], &[0, 1, 1]) - 2.0 / 3.0).abs() < 1e-12);
    }
}

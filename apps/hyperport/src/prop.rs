//! Per-family tests of structure, future outcomes and holding-period co-movement.
//!
//! For an edge family E on n stocks, Moran's I uses clique weight 1/(|e|-1),
//! S0 = sum_e |e|, and I = n/S0 times the weighted cross-product divided by
//! sum_i (y_i-ybar)^2. `p` is a one-sided node-permutation p-value. Triple
//! excess compares observed 111 cells with the no-three-way-interaction fit
//! to all pair margins; random triples are a control. The gate combines only
//! prior-month residual-outcome p-values.

use crate::formation::Form;
use crate::kg::Family;
use base::rng::Rng;
use hyper::acyclic;
use std::collections::BTreeSet;

const PERMUTATIONS: usize = 999;
const TRIPLES: usize = 200;

/// One family in one formation month.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Prop {
    pub name: String,
    pub edges: usize,
    pub crossings: usize,
    pub alpha: bool,
    pub beta: bool,
    /// Moran's I for growth, market-residual growth and bottom-decile crash.
    pub i: [Option<f64>; 3],
    /// One-sided node-permutation p-values for the three outcomes.
    pub p: [Option<f64>; 3],
    /// Pooled (O111-E111)/E111 and share of sampled triples with G^2 > 3.84.
    pub excess: Option<f64>,
    pub frac: Option<f64>,
    /// The same triple diagnostics on uniformly sampled random triples.
    pub random_excess: Option<f64>,
    pub random_frac: Option<f64>,
    /// Mean within-edge pair correlation minus mean over all stock pairs.
    pub lift: Option<f64>,
}

/// Measure each family's properties in formation `f`.
///
/// The three outcomes are next-month simple growth, its beta residual against
/// the value-weighted market, and an exact bottom-decile crash rank. Random
/// streams are seeded from the month and family position so the tests repeat.
pub fn measure(f: &Form, families: &[Family]) -> Vec<Prop> {
    let n = f.history.id.len();
    assert_eq!(f.g.len(), n);
    assert_eq!(f.xh.n, n);
    assert_eq!(f.xh.x.len(), f.xh.t * n);
    let growth: Vec<f64> = f.g.iter().map(|g| g - 1.0).collect();
    let residual = residual(f);
    let crash = bottom(&growth, n.div_ceil(10));
    let outcomes = [&growth[..], &residual[..], &crash[..]];
    families
        .iter()
        .enumerate()
        .map(|(k, family)| {
            let mut rng = Rng::new((f.ym as u64).wrapping_mul(0x9E37_79B9).wrapping_add(k as u64 + 1));
            let i = outcomes.map(|y| moran(&family.e, y));
            let p = std::array::from_fn(|j| i[j].map(|obs| permutation_p(&family.e, outcomes[j], obs, &mut rng)));
            let (excess, frac) = triple_test(&f.history.x, &family.e, &mut rng);
            let (random_excess, random_frac) = random_control(&f.history.x, &mut rng);
            Prop {
                name: family.name.to_owned(),
                edges: family.e.len(),
                crossings: acyclic::crossings(&family.e),
                alpha: acyclic::alpha(&family.e),
                beta: acyclic::beta(&family.e),
                i,
                p,
                excess,
                frac,
                random_excess,
                random_frac,
                lift: lift(&f.xh, &family.e),
            }
        })
        .collect()
}

/// Market-model residual from window betas and the holding-period value-weighted market return.
fn residual(f: &Form) -> Vec<f64> {
    let (t, n) = (f.history.x.t, f.history.id.len());
    let market: Vec<f64> = (0..t).map(|d| (0..n).map(|i| f.history.x.at(d, i) * f.history.vw[i]).sum()).collect();
    let mean = market.iter().sum::<f64>() / t as f64;
    let var = market.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
    let market_next: f64 = (0..n).map(|i| f.history.vw[i] * (f.g[i] - 1.0)).sum();
    (0..n)
        .map(|i| {
            let mi = (0..t).map(|d| f.history.x.at(d, i)).sum::<f64>() / t as f64;
            let beta = if var > 0.0 {
                (0..t).map(|d| (f.history.x.at(d, i) - mi) * (market[d] - mean)).sum::<f64>() / var
            } else {
                0.0
            };
            f.g[i] - 1.0 - beta * market_next
        })
        .collect()
}

/// A zero-one vector with exactly `k` low-ranked entries, breaking ties by index.
fn bottom(x: &[f64], k: usize) -> Vec<f64> {
    let mut rank: Vec<usize> = (0..x.len()).collect();
    rank.sort_by(|&a, &b| x[a].total_cmp(&x[b]).then(a.cmp(&b)));
    let mut y = vec![0.0; x.len()];
    for &i in rank.iter().take(k.min(x.len())) {
        y[i] = 1.0;
    }
    y
}

/// Moran statistic, or None for an empty graph or constant outcome.
fn moran(edges: &[Vec<usize>], y: &[f64]) -> Option<f64> {
    let n = y.len();
    let s0: usize = edges.iter().filter(|e| e.len() > 1).map(Vec::len).sum();
    let mean = y.iter().sum::<f64>() / n as f64;
    let ss = y.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
    if s0 == 0 || ss == 0.0 {
        return None;
    }
    let cross: f64 = edges
        .iter()
        .filter(|e| e.len() > 1)
        .map(|e| {
            let z: f64 = e.iter().map(|&i| y[i] - mean).sum();
            (z * z - e.iter().map(|&i| (y[i] - mean).powi(2)).sum::<f64>()) / (e.len() - 1) as f64
        })
        .sum();
    Some(n as f64 / s0 as f64 * cross / ss)
}

/// Plus-one upper-tail Monte Carlo p-value from 999 permutations of node labels.
fn permutation_p(edges: &[Vec<usize>], y: &[f64], observed: f64, rng: &mut Rng) -> f64 {
    let mut perm = y.to_vec();
    let mut at_least = 0;
    for _ in 0..PERMUTATIONS {
        for i in (1..perm.len()).rev() {
            let j = rng.below((i + 1) as u64) as usize;
            perm.swap(i, j);
        }
        if moran(edges, &perm).is_some_and(|v| v >= observed - 1e-12) {
            at_least += 1;
        }
    }
    (at_least + 1) as f64 / (PERMUTATIONS + 1) as f64
}

/// Distinct triples contained in at least one hyperedge.
fn edge_triples(edges: &[Vec<usize>]) -> Vec<[usize; 3]> {
    let mut out = BTreeSet::new();
    for e in edges {
        for a in 0..e.len() {
            for b in a + 1..e.len() {
                for c in b + 1..e.len() {
                    let mut t = [e[a], e[b], e[c]];
                    t.sort_unstable();
                    out.insert(t);
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Exact per-stock lower-decile daily indicators, with deterministic tie breaking.
fn tails(x: &crate::Win) -> Vec<Vec<bool>> {
    (0..x.n)
        .map(|i| {
            let mut order: Vec<usize> = (0..x.t).collect();
            order.sort_by(|&a, &b| x.at(a, i).total_cmp(&x.at(b, i)).then(a.cmp(&b)));
            let mut low = vec![false; x.t];
            for &d in order.iter().take((x.t / 10).max(1)) {
                low[d] = true;
            }
            low
        })
        .collect()
}

/// Pairwise-margin fit and likelihood-ratio statistic for the model with no three-way interaction.
fn triple_score(low: &[Vec<bool>], t: [usize; 3], days: usize) -> (f64, f64, f64) {
    let mut obs = [0.0; 8];
    for d in 0..days {
        let q = (low[t[0]][d] as usize) * 4 + (low[t[1]][d] as usize) * 2 + low[t[2]][d] as usize;
        obs[q] += 1.0;
    }
    let mut fit = [days as f64 / 8.0; 8];
    for _ in 0..500 {
        let mut err: f64 = 0.0;
        // Each fixed pair margin sums the two cells differing in the third bit.
        for bit in [1, 2, 4] {
            for q in (0..8).filter(|q| q & bit == 0) {
                let r = q | bit;
                let target = obs[q] + obs[r];
                let got = fit[q] + fit[r];
                err = err.max((got - target).abs() / days.max(1) as f64);
                if got > 0.0 {
                    let scale = target / got;
                    fit[q] *= scale;
                    fit[r] *= scale;
                }
            }
        }
        if err < 1e-10 {
            break;
        }
    }
    let expected = fit[7];
    let g2 =
        2.0 * (0..8).filter(|&q| obs[q] > 0.0 && fit[q] > 0.0).map(|q| obs[q] * (obs[q] / fit[q]).ln()).sum::<f64>();
    (obs[7], expected, g2)
}

/// Sample no more than 200 distinct within-family triples and pool O111 and E111.
fn triple_test(x: &crate::Win, edges: &[Vec<usize>], rng: &mut Rng) -> (Option<f64>, Option<f64>) {
    let mut triples = edge_triples(edges);
    if triples.is_empty() {
        return (None, None);
    }
    shuffle(&mut triples, rng);
    triples.truncate(TRIPLES);
    triple_metrics(x, &triples)
}

fn triple_metrics(x: &crate::Win, triples: &[[usize; 3]]) -> (Option<f64>, Option<f64>) {
    if triples.is_empty() || x.t == 0 {
        return (None, None);
    }
    let low = tails(x);
    let (mut observed, mut expected, mut sig) = (0.0, 0.0, 0usize);
    for &triple in triples {
        let (o, e, g2) = triple_score(&low, triple, x.t);
        observed += o;
        expected += e;
        sig += usize::from(g2 > 3.84);
    }
    ((expected > 0.0).then_some((observed - expected) / expected), Some(sig as f64 / triples.len() as f64))
}

/// Uniform control triples, sampled without replacement from all stock triples.
fn random_control(x: &crate::Win, rng: &mut Rng) -> (Option<f64>, Option<f64>) {
    let n = x.n;
    if n < 3 {
        return (None, None);
    }
    let mut triples = Vec::with_capacity(TRIPLES.min(n.saturating_mul(n - 1).saturating_mul(n - 2) / 6));
    let mut seen = BTreeSet::new();
    while triples.len() < TRIPLES.min(n.saturating_mul(n - 1).saturating_mul(n - 2) / 6) {
        let mut triple = [rng.below(n as u64) as usize, rng.below(n as u64) as usize, rng.below(n as u64) as usize];
        triple.sort_unstable();
        if triple[0] < triple[1] && triple[1] < triple[2] && seen.insert(triple) {
            triples.push(triple);
        }
    }
    triple_metrics(x, &triples)
}

fn shuffle<T>(v: &mut [T], rng: &mut Rng) {
    for i in (1..v.len()).rev() {
        v.swap(i, rng.below((i + 1) as u64) as usize);
    }
}

/// Mean pairwise daily correlation inside edges less the all-pair mean.
fn lift(x: &crate::Win, edges: &[Vec<usize>]) -> Option<f64> {
    if x.n < 2 || x.t < 2 {
        return None;
    }
    let corr = &crate::hg::corr(x);
    let mut inside = Vec::new();
    for e in edges {
        for a in 0..e.len() {
            for b in a + 1..e.len() {
                if e[a] != e[b] {
                    inside.push(corr[e[a] * x.n + e[b]]);
                }
            }
        }
    }
    let all: Vec<f64> = (0..x.n).flat_map(|i| (i + 1..x.n).map(move |j| corr[i * x.n + j])).collect();
    (!inside.is_empty())
        .then(|| inside.iter().sum::<f64>() / inside.len() as f64 - all.iter().sum::<f64>() / all.len() as f64)
}

/// Fisher combination for the prior 36 residual-outcome p-values, then Holm at 5%.
pub fn admit(history: &[&[Prop]]) -> Vec<String> {
    let months = &history[history.len().saturating_sub(36)..];
    if months.len() < 36 {
        return Vec::new();
    }
    let mut names: BTreeSet<String> = BTreeSet::new();
    for month in months {
        names.extend(month.iter().filter(|p| p.edges > 0).map(|p| p.name.clone()));
    }
    let mut tests: Vec<(String, f64)> = names
        .into_iter()
        .filter_map(|name| {
            let ps: Option<Vec<f64>> =
                months.iter().map(|m| m.iter().find(|p| p.name == name && p.edges > 0).and_then(|p| p.p[1])).collect();
            ps.filter(|v| v.len() == 36 && v.iter().all(|p| p.is_finite() && *p > 0.0 && *p <= 1.0))
                .map(|p| (name, fisher_p(&p)))
        })
        .collect();
    tests.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    let m = tests.len();
    let mut admitted = Vec::new();
    for (rank, (name, p)) in tests.into_iter().enumerate() {
        if p <= 0.05 / (m - rank) as f64 {
            admitted.push(name);
        } else {
            break;
        }
    }
    admitted
}

/// Wilson-Hilferty approximation to P(chi-square_72 >= -2 sum log p).
fn fisher_p(p: &[f64]) -> f64 {
    let x = -2.0 * p.iter().map(|v| v.ln()).sum::<f64>();
    let df = 2.0 * p.len() as f64;
    let z = ((x / df).cbrt() - (1.0 - 2.0 / (9.0 * df))) / (2.0 / (9.0 * df)).sqrt();
    normal_sf(z)
}

/// Standard normal survival using the the five-term rational polynomial approximation.
fn normal_sf(z: f64) -> f64 {
    let x = z.abs();
    let t = 1.0 / (1.0 + 0.231_641_9 * x);
    let d = 0.398_942_280_401_432_7 * (-0.5 * x * x).exp();
    let q =
        d * t * (0.319_381_530 + t * (-0.356_563_782 + t * (1.781_477_937 + t * (-1.821_255_978 + 1.330_274_429 * t))));
    if z >= 0.0 { q } else { 1.0 - q }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moran and permutation detect assortative signal deterministically.
    #[test]
    fn moran_permutation() {
        let edges = vec![vec![0, 1, 2], vec![3, 4, 5]];
        let y = [1.0, 1.1, 0.9, -1.0, -1.1, -0.9];
        let i = moran(&edges, &y).unwrap();
        assert!(i > 0.8, "{i}");
        let mut a = Rng::new(9);
        let mut b = Rng::new(9);
        let pa = permutation_p(&edges, &y, i, &mut a);
        let pb = permutation_p(&edges, &y, i, &mut b);
        assert_eq!(pa, pb);
        // Two of the 20 equally likely 3/3 partitions separate the signs.
        assert!((pa - 0.1).abs() < 0.035, "{pa}");
    }

    /// Pairwise ipf removes triple excess under pair model.
    #[test]
    fn pairwise_ipf() {
        // All eight binary patterns occur equally, so the pairwise-margin model fits exactly.
        let low: Vec<Vec<bool>> = (0..3).map(|i| (0..8).map(|q| q >> (2 - i) & 1 == 1).collect()).collect();
        let (observed, expected, g2) = triple_score(&low, [0, 1, 2], 8);
        assert_eq!((observed, expected), (1.0, 1.0));
        assert!(g2.abs() < 1e-9, "{g2}");
    }

    fn p(name: &str, value: f64) -> Prop {
        Prop {
            name: name.into(),
            edges: 1,
            crossings: 0,
            alpha: true,
            beta: true,
            i: [None; 3],
            p: [None, Some(value), None],
            excess: None,
            frac: None,
            random_excess: None,
            random_frac: None,
            lift: None,
        }
    }

    /// Gate uses only past months and holm corrects families.
    #[test]
    fn gate_history() {
        let strong: Vec<Vec<Prop>> = (0..37).map(|_| vec![p("a", 0.001), p("b", 0.5)]).collect();
        let refs: Vec<&[Prop]> = strong[..36].iter().map(Vec::as_slice).collect();
        assert_eq!(admit(&refs), vec!["a"]);
        let all: Vec<&[Prop]> = strong.iter().map(Vec::as_slice).collect();
        assert_eq!(admit(&all), vec!["a"]);
        assert!(admit(&all[..35]).is_empty());
    }
}

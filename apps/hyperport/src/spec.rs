//! Hypergraph spectral clustering, Zhou, Huang and Schölkopf, "Learning with hypergraphs:
//! clustering, classification, and embedding", NIPS 2006, §4.
//!
//! The normalized hypergraph cut of a partition S_1..S_k is
//!   Ncut = Σ_j vol ∂S_j / vol S_j,   vol S = Σ_{v∈S} d(v),   vol ∂S = Σ_e w(e) |e ∩ S| |e ∖ S| / δ(e),
//! and its real relaxation is solved by the k eigenvectors of Θ of largest eigenvalue (the smallest
//! of Δ = I − Θ). Their rows, scaled to unit length, are clustered by k-means (Lloyd's iteration,
//! k-means++ seeding of Arthur and Vassilvitskii 2007, best of r starts).
//!
//! The cut term is one splitting function f(a, s) of a hyperedge of size s with a vertices in S
//! (Veldt, Benson and Kleinberg, "Hypergraph cuts with general splitting functions", SIAM Review 2022):
//! Zhou's is `clique`, f = a(s − a)/s, the cut of a weighted clique expansion, so his Ncut and its
//! spectral relaxation are graph methods (Agarwal, Branson and Belongie, ICML 2006). `aon`, the
//! all-or-nothing f = [0 < a < s], is not: no graph on the same vertices has the same cuts once
//! s ≥ 4 (Ihler, Wagner and Wagner 1993). `refine` lowers Ncut under either f by single-vertex
//! moves, so the two can be compared from the same start with only f changed.
//!
//! `cutnet` is the partitioning objective of the TILOS benchmark evaluator: the weight of the
//! hyperedges that meet more than one part.

use base::rng::Rng;
use faer::{Mat, Side};
use hyper::Hg;

/// Θ as a dense n × n matrix: Θ(u, v) = Σ_{e ∋ u, v} w(e) / (δ(e) √(d(u) d(v))).
pub fn theta(g: &Hg) -> Mat<f64> {
    let s: Vec<f64> = g.d().iter().map(|&d| if d > 0.0 { d.powf(-0.5) } else { 0.0 }).collect();
    let mut m = Mat::zeros(g.n, g.n);
    for (e, &w) in g.e.iter().zip(&g.w) {
        let f = w / e.len() as f64;
        for &u in e {
            for &v in e {
                m[(u, v)] += f * s[u] * s[v];
            }
        }
    }
    m
}

/// The partition c of 0..n into at most k clusters (k ≤ n).
pub fn part(g: &Hg, k: usize, seed: u64) -> Vec<usize> {
    let n = g.n;
    let eig = theta(g).self_adjoint_eigen(Side::Lower).expect("eigendecomposition");
    // faer orders eigenvalues ascending: the last k columns span the relaxed cut.
    let q = eig.U();
    let y: Vec<Vec<f64>> = (0..n)
        .map(|v| {
            let r: Vec<f64> = (n - k..n).map(|j| q[(v, j)]).collect();
            let l = r.iter().map(|a| a * a).sum::<f64>().sqrt();
            r.iter().map(|a| if l > 0.0 { a / l } else { 0.0 }).collect()
        })
        .collect();
    kmeans(&y, k, 10, seed)
}

/// k-means of the points y: the assignment of least within-cluster squared distance over r
/// k-means++ starts, each iterated until no point moves.
pub fn kmeans(y: &[Vec<f64>], k: usize, r: usize, seed: u64) -> Vec<usize> {
    let n = y.len();
    let d2 = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(p, q)| (p - q) * (p - q)).sum::<f64>();
    let mut rng = Rng::new(seed);
    let mut best = (f64::INFINITY, vec![0; n]);
    for _ in 0..r {
        let mut mu = vec![y[rng.below(n as u64) as usize].clone()];
        while mu.len() < k {
            let d: Vec<f64> = y.iter().map(|p| mu.iter().map(|m| d2(p, m)).fold(f64::INFINITY, f64::min)).collect();
            let mut u = rng.unit() * d.iter().sum::<f64>();
            let i = d.iter().position(|&x| {
                u -= x;
                u < 0.0
            });
            mu.push(y[i.unwrap_or(n - 1)].clone());
        }
        let mut c = vec![usize::MAX; n];
        loop {
            let a: Vec<usize> =
                y.iter().map(|p| (0..k).min_by(|&i, &j| d2(p, &mu[i]).total_cmp(&d2(p, &mu[j]))).unwrap()).collect();
            if a == c {
                break;
            }
            c = a;
            for (j, m) in mu.iter_mut().enumerate() {
                let s: Vec<&Vec<f64>> = (0..n).filter(|&v| c[v] == j).map(|v| &y[v]).collect();
                if !s.is_empty() {
                    *m = (0..m.len()).map(|q| s.iter().map(|p| p[q]).sum::<f64>() / s.len() as f64).collect();
                }
            }
        }
        let f: f64 = (0..n).map(|v| d2(&y[v], &mu[c[v]])).sum();
        if f < best.0 {
            best = (f, c);
        }
    }
    best.1
}

/// Zhou's splitting function, the clique expansion's.
pub fn clique(a: usize, s: usize) -> f64 {
    (a * (s - a)) as f64 / s as f64
}

/// The all-or-nothing splitting function.
pub fn aon(a: usize, s: usize) -> f64 {
    if 0 < a && a < s { 1.0 } else { 0.0 }
}

/// Zhou's Ncut of the partition c (clusters 0..=max c; an empty cluster adds nothing).
pub fn ncut(g: &Hg, c: &[usize]) -> f64 {
    ncut_by(g, c, clique)
}

/// Ncut under the splitting function f.
pub fn ncut_by(g: &Hg, c: &[usize], f: fn(usize, usize) -> f64) -> f64 {
    let k = c.iter().max().map_or(0, |m| m + 1);
    let d = g.d();
    let mut vol = vec![0.0; k];
    for v in 0..g.n {
        vol[c[v]] += d[v];
    }
    let mut b = vec![0.0; k];
    for (e, &w) in g.e.iter().zip(&g.w) {
        let mut h = vec![0usize; k];
        for &v in e {
            h[c[v]] += 1;
        }
        for j in 0..k {
            b[j] += w * f(h[j], e.len());
        }
    }
    (0..k).filter(|&j| vol[j] > 0.0).map(|j| b[j] / vol[j]).sum()
}

/// The partition c improved by best single-vertex moves under f until none lowers Ncut by more than
/// 10⁻¹², keeping every cluster nonempty; at most `moves` moves. Each move is scored in O(deg v)
/// from the counts |e ∩ S_j|.
pub fn refine(g: &Hg, c: &[usize], f: fn(usize, usize) -> f64, moves: usize) -> Vec<usize> {
    let mut c = c.to_vec();
    let k = c.iter().max().map_or(0, |m| m + 1);
    let d = g.d();
    let inc = g.nbr_e();
    let mut size = vec![0usize; k];
    let mut vol = vec![0.0; k];
    let mut cnt = vec![vec![0usize; k]; g.e.len()];
    for v in 0..g.n {
        size[c[v]] += 1;
        vol[c[v]] += d[v];
    }
    for (q, e) in g.e.iter().enumerate() {
        for &v in e {
            cnt[q][c[v]] += 1;
        }
    }
    let mut cut: Vec<f64> =
        (0..k).map(|j| g.e.iter().enumerate().map(|(q, e)| g.w[q] * f(cnt[q][j], e.len())).sum()).collect();
    let term = |cut: f64, vol: f64| if vol > 0.0 { cut / vol } else { 0.0 };
    for _ in 0..moves {
        let mut best = (-1e-12, usize::MAX, 0, 0.0, 0.0);
        for v in 0..g.n {
            let a = c[v];
            if size[a] == 1 {
                continue;
            }
            for b in (0..k).filter(|&b| b != a) {
                let (mut ca, mut cb) = (cut[a], cut[b]);
                for &q in &inc[v] {
                    let s = g.e[q].len();
                    let w = g.w[q];
                    ca += w * (f(cnt[q][a] - 1, s) - f(cnt[q][a], s));
                    cb += w * (f(cnt[q][b] + 1, s) - f(cnt[q][b], s));
                }
                let delta =
                    term(ca, vol[a] - d[v]) + term(cb, vol[b] + d[v]) - term(cut[a], vol[a]) - term(cut[b], vol[b]);
                if delta < best.0 {
                    best = (delta, v, b, ca, cb);
                }
            }
        }
        let (_, v, b, ca, cb) = best;
        if v == usize::MAX {
            break;
        }
        let a = c[v];
        for &q in &inc[v] {
            cnt[q][a] -= 1;
            cnt[q][b] += 1;
        }
        (cut[a], cut[b]) = (ca, cb);
        (vol[a], vol[b]) = (vol[a] - d[v], vol[b] + d[v]);
        (size[a], size[b]) = (size[a] - 1, size[b] + 1);
        c[v] = b;
    }
    c
}

/// The weight of the hyperedges meeting more than one part of c.
pub fn cutnet(g: &Hg, c: &[usize]) -> f64 {
    g.e.iter().zip(&g.w).filter(|(e, _)| e.iter().any(|&v| c[v] != c[e[0]])).map(|(_, &w)| w).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three planted blocks of 6 vertices: dense hyperedges inside, one hyperedge across.
    fn planted() -> Hg {
        let mut e = Vec::new();
        for b in 0..3 {
            let v: Vec<usize> = (6 * b..6 * b + 6).collect();
            for i in 0..6 {
                e.push(vec![v[i], v[(i + 1) % 6], v[(i + 2) % 6]]);
            }
        }
        e.push(vec![0, 6, 12]);
        Hg::new(18, e)
    }

    /// Theta matches the operator.
    #[test]
    fn theta_operator() {
        let g = planted();
        let m = theta(&g);
        let f: Vec<f64> = (0..18).map(|v| (v as f64).sin()).collect();
        let t = g.theta(&f);
        for u in 0..18 {
            let x: f64 = (0..18).map(|v| m[(u, v)] * f[v]).sum();
            assert!((x - t[u]).abs() < 1e-12);
        }
    }

    // Part recovers planted blocks.
    #[test]
    fn planted_blocks() {
        let g = planted();
        let c = part(&g, 3, 7);
        for b in 0..3 {
            assert!((6 * b..6 * b + 6).all(|v| c[v] == c[6 * b]));
        }
        assert!(c[0] != c[6] && c[6] != c[12] && c[0] != c[12]);
        assert_eq!(cutnet(&g, &c), 1.0);
        // Only {0, 6, 12} is cut: each block loses w |e ∩ S| |e ∖ S| / δ = 2/3 of volume 19.
        assert!((ncut(&g, &c) - 3.0 * (2.0 / 3.0) / 19.0).abs() < 1e-12);
        // Under all-or-nothing the cut hyperedge counts 1 in each block.
        assert!((ncut_by(&g, &c, aon) - 3.0 / 19.0).abs() < 1e-12);
    }

    /// Refinement never raises its own Ncut, keeps clusters nonempty, and moves a planted vertex home.
    #[test]
    fn refine_lowers_ncut() {
        let g = planted();
        let mut c: Vec<usize> = (0..18).map(|v| v / 6).collect();
        c[0] = 1;
        for f in [clique as fn(usize, usize) -> f64, aon] {
            let r = refine(&g, &c, f, 1000);
            assert!(ncut_by(&g, &r, f) <= ncut_by(&g, &c, f) + 1e-12);
            assert!((0..3).all(|j| r.contains(&j)));
            assert_eq!(r[0], r[1]);
        }
        let mut s = 99u64;
        for _ in 0..50 {
            let c: Vec<usize> = (0..18)
                .map(|v| {
                    s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    if v < 3 { v } else { (s >> 33) as usize % 3 }
                })
                .collect();
            for f in [clique as fn(usize, usize) -> f64, aon] {
                let r = refine(&g, &c, f, 1000);
                assert!(ncut_by(&g, &r, f) <= ncut_by(&g, &c, f) + 1e-12);
            }
        }
    }
}
